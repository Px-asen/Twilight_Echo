//! Hardware/software MV Video Backdrop:
//! - Windows Media Foundation `IMFSourceReader` decoder (supports local paths & HTTP/HTTPS URLs,
//!   D3D11VA `IMFDXGIDeviceManager` acceleration with automatic NV12/RGB32 software fallback)
//! - Exact `PlayingMvBackdrop.vue` presentation modes (`ambient`, `lyrics`, `cinema`) & AV clock sync
//! - DX11 HLSL GPU YUV (`NV12` BT.709/BT.601) -> RGB conversion, mode scrim & SDF corner clipping

#[cfg(windows)]
use crate::dx11::{
    CommonPipelineObjects, OffscreenTarget, UploadedTexture, clone_borrowed_com, compiled_shaders,
    content_mask_to_scissor, create_constant_buffer, create_pixel_shader, create_vertex_shader,
    draw_quad_pass, same_com_device, unbind_ps_srvs, update_constant_buffer,
};
#[cfg(windows)]
use anyhow::Context;
use anyhow::{Result, ensure};
#[cfg(windows)]
use bytemuck::{Pod, Zeroable};
use gpui::{CustomGpuSurface, SurfaceColorSpace, SurfaceNv12Frame, SurfaceRgbaFrame};
#[cfg(windows)]
use gpui::Dx11SurfaceContext;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
#[cfg(windows)]
use std::sync::OnceLock;
#[cfg(not(windows))]
mod portable;
#[cfg(unix)]
mod decoder;
#[cfg(unix)]
pub use decoder::MvVideoDecoder;

/// Random-access byte source used by the platform video decoders.
pub trait MvReadAt: Send + Sync + 'static {
    fn byte_len(&self) -> u64;
    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> std::io::Result<usize>;
}
#[cfg(windows)]
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
#[cfg(windows)]
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11PixelShader,
    ID3D11RenderTargetView, ID3D11Texture2D, ID3D11VertexShader,
};
#[cfg(windows)]
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_UNORM,
    DXGI_FORMAT_R8G8B8A8_UNORM,
};
#[cfg(windows)]
use windows::Win32::Media::MediaFoundation::{
    IMF2DBuffer, IMFDXGIDeviceManager, IMFMediaBuffer, IMFSourceReader, MF_MT_DEFAULT_STRIDE,
    MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_MT_YUV_MATRIX, MF_PD_DURATION,
    MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SOURCE_READER_ALL_STREAMS,
    MF_SOURCE_READER_D3D_MANAGER, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    MF_SOURCE_READER_MEDIASOURCE, MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READERF_ERROR, MF_VERSION, MFCreateAttributes,
    MFCreateDXGIDeviceManager, MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Video,
    MFSTARTUP_NOSOCKET, MFStartup, MFVideoFormat_NV12, MFVideoFormat_RGB32,
    MFVideoTransferMatrix_BT601,
};
#[cfg(windows)]
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
#[cfg(windows)]
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
#[cfg(windows)]
use windows::core::{GUID, HSTRING, Interface};

/// Display layout mode for Playing MV Backdrop (`PlayingMvBackdrop.vue`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MvDisplayMode {
    /// Subtle ambient motion behind cover & lyrics (`opacity: 0.24`, cover crop).
    #[default]
    Ambient,
    /// Ambient projection while reading lyrics; the source uses the same video and scrim.
    Lyrics,
    /// Muted looping background inside the application (cover crop, 20% darkening).
    Wallpaper,
    /// Fullscreen cinema stage (`opacity: 1.0`, contain letterbox, floating subtitles).
    Cinema,
}

impl MvDisplayMode {
    pub fn video_opacity(self) -> f32 {
        match self {
            Self::Ambient | Self::Lyrics => 0.24,
            Self::Wallpaper | Self::Cinema => 1.0,
        }
    }

    pub fn scrim_rgba(self, dark_player_text_tone: bool) -> [f32; 4] {
        match self {
            Self::Ambient | Self::Lyrics => {
                if dark_player_text_tone {
                    [1.0, 1.0, 1.0, 0.16]
                } else {
                    [0.0, 0.0, 0.0, 0.16]
                }
            }
            Self::Wallpaper => [0.0,0.0,0.0,0.2],
            Self::Cinema => [0.0, 0.0, 0.0, 0.0],
        }
    }
}

/// Action emitted by [`MvSyncController::step`] to keep video frames locked to Hi-Fi audio clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MvSyncDecision {
    pub seek_to_sec: Option<f64>,
    pub target_video_rate: f64,
    pub companion_seek_to_sec: Option<f64>,
    pub target_audio_rate: f64,
    pub pause_media: bool,
}

/// Clock-locked AV drift controller matching `PlayingMvBackdrop.vue` (`syncMediaPlayback`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MvSyncController {
    pub sync_interval_ms: u32,
}

impl Default for MvSyncController {
    fn default() -> Self {
        Self {
            sync_interval_ms: 600,
        }
    }
}

impl MvSyncController {
    #[inline]
    pub fn clamp_rate(rate: f64) -> f64 {
        if !rate.is_finite() || rate <= 0.0 {
            1.0
        } else {
            rate.clamp(0.25, 4.0)
        }
    }

    #[inline]
    pub fn compute_target_time(
        estimated_position_sec: f64,
        offset_sec: f64,
        media_duration_sec: Option<f64>,
    ) -> (f64, bool) {
        let raw = (estimated_position_sec + offset_sec).max(0.0);
        if let Some(dur) = media_duration_sec
            && dur.is_finite()
            && dur > 0.25
            && raw >= dur - 0.08
        {
            return ((dur - 0.1).max(0.0), true);
        }
        (raw, false)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn evaluate(
        &self,
        should_run: bool,
        original_audio: bool,
        base_playback_rate: f64,
        target_time_sec: f64,
        past_end: bool,
        video_time_sec: f64,
        companion_audio_time_sec: Option<f64>,
        force_seek: bool,
    ) -> MvSyncDecision {
        let base_rate = Self::clamp_rate(base_playback_rate);
        if past_end {
            let seek_to_sec = if (video_time_sec - target_time_sec).abs() > 0.25 {
                Some(target_time_sec)
            } else {
                None
            };
            return MvSyncDecision {
                seek_to_sec,
                target_video_rate: base_rate,
                companion_seek_to_sec: None,
                target_audio_rate: base_rate,
                pause_media: true,
            };
        }

        if original_audio {
            if let Some(audio_time) = companion_audio_time_sec {
                let audio_drift = target_time_sec - audio_time;
                let companion_seek = if force_seek || audio_drift.abs() > 1.35 {
                    Some(target_time_sec)
                } else {
                    None
                };
                let effective_audio_time = companion_seek.unwrap_or(audio_time);
                let av_drift = effective_audio_time - video_time_sec;
                let (video_seek, video_rate) = if force_seek || av_drift.abs() > 0.45 {
                    (Some(effective_audio_time), base_rate)
                } else if should_run && av_drift.abs() > 0.08 {
                    let nudged =
                        (base_rate + av_drift * 0.22).clamp(base_rate * 0.94, base_rate * 1.06);
                    (None, (nudged * 1000.0).round() / 1000.0)
                } else {
                    (None, base_rate)
                };
                return MvSyncDecision {
                    seek_to_sec: video_seek,
                    target_video_rate: video_rate,
                    companion_seek_to_sec: companion_seek,
                    target_audio_rate: base_rate,
                    pause_media: !should_run,
                };
            }

            let drift = target_time_sec - video_time_sec;
            let seek = if force_seek || drift.abs() > 1.35 {
                Some(target_time_sec)
            } else {
                None
            };
            return MvSyncDecision {
                seek_to_sec: seek,
                target_video_rate: base_rate,
                companion_seek_to_sec: None,
                target_audio_rate: base_rate,
                pause_media: !should_run,
            };
        }

        let drift = target_time_sec - video_time_sec;
        let (seek, video_rate) = if force_seek || drift.abs() > 0.45 {
            (Some(target_time_sec), base_rate)
        } else if should_run && drift.abs() > 0.09 {
            let nudged = (base_rate + drift * 0.25).clamp(base_rate * 0.92, base_rate * 1.08);
            (None, (nudged * 1000.0).round() / 1000.0)
        } else {
            (None, base_rate)
        };
        MvSyncDecision {
            seek_to_sec: seek,
            target_video_rate: video_rate,
            companion_seek_to_sec: None,
            target_audio_rate: base_rate,
            pause_media: !should_run,
        }
    }
}

/// Decoded video frame emitted by [`MvVideoDecoder`].
#[derive(Debug, Clone)]
pub enum MvDecodedPixels {
    Nv12(SurfaceNv12Frame),
    ProfiledNv12(SurfaceNv12Frame, MvColorProfile),
    Rgba(SurfaceRgbaFrame),
}

/// The matrix that decodes YCbCr and the display primaries are independent tags.
#[derive(Debug, Clone, Copy, Default)]
pub struct MvColorProfile {
    matrix: SurfaceColorSpace,
    gamut: u8,
    full_range: bool,
}
impl MvDecodedPixels {
    fn same_upload(&self, other: &Self) -> bool {
        if let (Some(a), Some(b)) = (self.nv12(), other.nv12()) {
            return a.width == b.width
                && a.height == b.height
                && a.y_stride == b.y_stride
                && a.uv_stride == b.uv_stride
                && Arc::ptr_eq(&a.y_plane, &b.y_plane)
                && Arc::ptr_eq(&a.uv_plane, &b.uv_plane);
        }
        matches!((self,other),(Self::Rgba(a),Self::Rgba(b)) if a.width==b.width&&a.height==b.height&&a.is_bgra==b.is_bgra&&Arc::ptr_eq(&a.pixels,&b.pixels))
    }
    pub fn nv12(&self) -> Option<&SurfaceNv12Frame> {
        match self {
            Self::Nv12(f) | Self::ProfiledNv12(f, _) => Some(f),
            _ => None,
        }
    }
}
#[derive(Debug, Clone)]
pub struct MvDecodedFrame {
    pub pts_seconds: f64,
    pub duration_seconds: f64,
    pub pixels: MvDecodedPixels,
}

#[cfg(windows)]
static MF_STARTED: OnceLock<Result<(), String>> = OnceLock::new();

// COM apartments are per thread, whereas the Media Foundation platform is process-wide.
// Keep a balanced per-thread reference; GPUI's UI thread may already belong to an STA.
#[cfg(windows)]
struct DecoderApartment(bool);
#[cfg(windows)]
impl Drop for DecoderApartment {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances this thread's successful CoInitializeEx (including S_FALSE).
            unsafe { CoUninitialize() }
        }
    }
}
#[cfg(windows)]
thread_local! {
    static APARTMENT: Result<DecoderApartment, windows::core::HRESULT> = {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr == RPC_E_CHANGED_MODE { Ok(DecoderApartment(false)) }
        else { hr.ok().map(|()| DecoderApartment(true)).map_err(|e| e.code()) }
    };
}
#[cfg(windows)]
pub fn ensure_media_foundation_started() -> Result<()> {
    APARTMENT.with(|a| {
        a.as_ref()
            .map(|_| ())
            .map_err(|hr| windows::core::Error::from(*hr))
    })?;
    let init = MF_STARTED.get_or_init(|| unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).map_err(|e| e.to_string())
    });
    match init {
        Ok(()) => Ok(()),
        Err(msg) => Err(anyhow::anyhow!("MediaFoundation MFStartup failed: {msg}")),
    }
}

/// Generates a synthetic BT.709 color-bar `NV12` frame for offline decoder/shader tests.
pub fn synthesize_test_nv12_frame(width: u32, height: u32, frame_index: u32) -> SurfaceNv12Frame {
    let w = width.max(4) & !1;
    let h = height.max(4) & !1;
    let mut y_plane = vec![16u8; (w * h) as usize];
    let uv_w = w / 2;
    let uv_h = h / 2;
    let mut uv_plane = vec![128u8; (uv_w * 2 * uv_h) as usize];

    for y in 0..h {
        for x in 0..w {
            let band = ((x + frame_index * 8) * 4 / w) % 4;
            let (yv, _, _) = match band {
                0 => (235u8, 128u8, 128u8), // White
                1 => (173u8, 42u8, 138u8),  // Yellow
                2 => (63u8, 102u8, 240u8),  // Red
                _ => (32u8, 240u8, 118u8),  // Blue
            };
            y_plane[(y * w + x) as usize] = yv;
        }
    }
    for cy in 0..uv_h {
        for cx in 0..uv_w {
            let x = cx * 2;
            let band = ((x + frame_index * 8) * 4 / w) % 4;
            let (_, cb, cr) = match band {
                0 => (235u8, 128u8, 128u8),
                1 => (173u8, 42u8, 138u8),
                2 => (63u8, 102u8, 240u8),
                _ => (32u8, 240u8, 118u8),
            };
            let idx = (cy * uv_w * 2 + cx * 2) as usize;
            uv_plane[idx] = cb;
            uv_plane[idx + 1] = cr;
        }
    }

    SurfaceNv12Frame {
        width: w,
        height: h,
        y_stride: w,
        uv_stride: w,
        y_plane: y_plane.into(),
        uv_plane: uv_plane.into(),
        opacity: 1.0,
        color_space: SurfaceColorSpace::Bt709,
        uv_origin: [0.0, 0.0],
        uv_size: [1.0, 1.0],
    }
}

#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NegotiatedFormat {
    Nv12,
    Rgb32,
}

#[cfg(windows)]
#[derive(Clone, Copy)]
struct CodedFrame {
    width: u32,
    height: u32,
    left: u32,
    top: u32,
}

/// Hardware/software Media Foundation video decoder backed by `IMFSourceReader`.
#[cfg(windows)]
pub struct MvVideoDecoder {
    reader: IMFSourceReader,
    _dxgi_manager: Option<IMFDXGIDeviceManager>,
    coded: CodedFrame,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub duration_seconds: f64,
    pub is_hardware_accelerated: bool,
    format: NegotiatedFormat,
    bottom_up: bool,
    color_space: MvColorProfile,
}

#[cfg(windows)]
impl std::fmt::Debug for MvVideoDecoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MvVideoDecoder")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("duration_seconds", &self.duration_seconds)
            .field("is_hardware_accelerated", &self.is_hardware_accelerated)
            .finish()
    }
}

#[cfg(windows)]
enum VideoInput<'a> {
    Address(&'a str),
    Bytes(Arc<dyn MvReadAt>),
}
#[cfg(windows)]
impl MvVideoDecoder {
    /// Open a host-granted byte stream without passing any URL or headers to Media Foundation.
    pub fn open_stream(
        stream: Arc<dyn crate::MvReadAt>,
        device: Option<&ID3D11Device>,
    ) -> Result<Self> {
        Self::open_input(VideoInput::Bytes(stream), device)
    }
    /// Opens a local file path or HTTP/HTTPS stream URL via Media Foundation `IMFSourceReader`.
    pub fn open(url_or_path: &str, d3d11_device: Option<&ID3D11Device>) -> Result<Self> {
        Self::open_input(VideoInput::Address(url_or_path), d3d11_device)
    }
    fn open_input(input: VideoInput<'_>, d3d11_device: Option<&ID3D11Device>) -> Result<Self> {
        ensure_media_foundation_started()?;

        let mut attrs = None;
        // SAFETY: Allocates an IMFAttributes bag for SourceReader configuration.
        unsafe { MFCreateAttributes(&mut attrs, 4)? };
        let attrs = attrs.context("missing IMFAttributes")?;

        let mut dxgi_manager: Option<IMFDXGIDeviceManager> = None;
        let mut is_hardware_accelerated = false;

        if let Some(device) = d3d11_device {
            if let Ok(multithread) = device.cast::<ID3D11Multithread>() {
                // SAFETY: Enabling multithread protection as required for D3D11VA + MF sharing.
                unsafe {
                    let _ = multithread.SetMultithreadProtected(true);
                }
            }
            let mut reset_token = 0u32;
            let mut manager = None;
            // SAFETY: Creates DXGI device manager bound to caller's D3D11 device.
            unsafe {
                if MFCreateDXGIDeviceManager(&mut reset_token, &mut manager).is_ok()
                    && let Some(mgr) = manager
                    && mgr.ResetDevice(device, reset_token).is_ok()
                {
                    let _ = attrs.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &mgr);
                    let _ = attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1);
                    dxgi_manager = Some(mgr);
                    is_hardware_accelerated = true;
                }
            }
        }

        let reader = match input {
            VideoInput::Address(address) => unsafe {
                MFCreateSourceReaderFromURL(&HSTRING::from(address), &attrs)?
            },
            VideoInput::Bytes(source) => {
                let bytes = crate::mv_stream::mf_stream(source)?;
                unsafe {
                    windows::Win32::Media::MediaFoundation::MFCreateSourceReaderFromByteStream(
                        &bytes, &attrs,
                    )?
                }
            }
        };

        // This reader never consumes audio. Leave it deselected so Media Foundation
        // does not retain unused samples while the HiFi transport owns audio.
        unsafe {
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, true)?;
        }
        if configure_stream_subtype(&reader, MFVideoFormat_NV12).is_err() {
            configure_stream_subtype(&reader, MFVideoFormat_RGB32)
                .context("negotiating NV12 or RGB32 video output from IMFSourceReader")?;
        }
        let (coded, width, height, stride, bottom_up, format, color_space) = video_layout(&reader)?;

        let duration_seconds = unsafe {
            reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
        }
        .ok()
        .and_then(|pv| u64::try_from(&pv).ok())
        .map_or(0.0, |hns| hns as f64 / 10_000_000.0);

        Ok(Self {
            reader,
            _dxgi_manager: dxgi_manager,
            coded,
            width,
            height,
            stride,
            bottom_up,
            color_space,
            duration_seconds,
            is_hardware_accelerated,
            format,
        })
    }

    /// Seeks the video stream to `seconds`.
    pub fn seek_seconds(&mut self, seconds: f64) -> Result<()> {
        let hns = (seconds.max(0.0) * 10_000_000.0).round() as i64;
        let prop = PROPVARIANT::from(hns);
        // SAFETY: Valid `GUID_NULL` time format (100ns units) and initialized `PROPVARIANT`.
        unsafe { self.reader.SetCurrentPosition(&GUID::zeroed(), &prop)? };
        Ok(())
    }

    /// Reads the next decoded video frame, returning `Ok(None)` cleanly at end-of-stream.
    pub fn decode_next_frame(&mut self) -> Result<Option<MvDecodedFrame>> {
        let (sample, timestamp_hns) = loop {
            let (mut flags, mut timestamp, mut sample) = (0u32, 0i64, None);
            // SAFETY: synchronous reader; outputs refer to live stack variables.
            unsafe {
                self.reader.ReadSample(
                    MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut timestamp),
                    Some(&mut sample),
                )?;
            }
            ensure!(
                flags & MF_SOURCE_READERF_ERROR.0 as u32 == 0,
                "Media Foundation video stream error"
            );
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                (
                    self.coded,
                    self.width,
                    self.height,
                    self.stride,
                    self.bottom_up,
                    self.format,
                    self.color_space,
                ) = video_layout(&self.reader)?;
            }
            if let Some(s) = sample {
                break (s, timestamp);
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(None);
            }
            // A stream tick or format-change notification has no sample; it is not EOF.
        };
        let duration_hns = unsafe { sample.GetSampleDuration().unwrap_or(0) };
        let pts_seconds = (timestamp_hns.max(0) as f64) / 10_000_000.0;
        let duration_seconds = (duration_hns.max(0) as f64) / 10_000_000.0;

        let buffer = unsafe { sample.ConvertToContiguousBuffer()? };
        let w = self.width;
        let h = self.height;
        let CodedFrame { width: cw, height: ch, left, top } = self.coded;

        match self.format {
            NegotiatedFormat::Nv12 => {
                let uv_pitch = cw.div_ceil(2) * 2;
                let uv_width = w.div_ceil(2) * 2;
                let mut contiguous = packed_frame(
                    &buffer,
                    &[(cw, ch), (uv_pitch, ch.div_ceil(2))],
                    self.stride,
                    false,
                )?;

                // UV starts after the entire coded luma plane, including padded rows.
                let (y, uv) = contiguous.split_at_mut((cw * ch) as usize);
                let y_plane = Arc::from(visible_plane(y, cw, left, top, w, h));
                let uv_plane = Arc::from(visible_plane(
                    uv, uv_pitch, left, top / 2, uv_width, h.div_ceil(2),
                ));
                Ok(Some(MvDecodedFrame {
                    pts_seconds,
                    duration_seconds,
                    pixels: MvDecodedPixels::ProfiledNv12(
                        SurfaceNv12Frame {
                            width: w,
                            height: h,
                            y_stride: w,
                            uv_stride: uv_width,
                            y_plane,
                            uv_plane,
                            opacity: 1.0,
                            color_space: self.color_space.matrix,
                            uv_origin: [0.0, 0.0],
                            uv_size: [1.0, 1.0],
                        },
                        self.color_space,
                    ),
                }))
            }
            NegotiatedFormat::Rgb32 => {
                let mut bgra = packed_frame(&buffer, &[(cw * 4, ch)], self.stride, self.bottom_up)?;
                for px in bgra.chunks_exact_mut(4) {
                    px[3] = 255;
                }
                let bgra = visible_plane(&mut bgra, cw * 4, left * 4, top, w * 4, h);
                Ok(Some(MvDecodedFrame {
                    pts_seconds,
                    duration_seconds,
                    pixels: MvDecodedPixels::Rgba(SurfaceRgbaFrame {
                        width: w,
                        height: h,
                        pixels: Arc::from(bgra),
                        is_bgra: true,
                        opacity: 1.0,
                        uv_origin: [0.0, 0.0],
                        uv_size: [1.0, 1.0],
                    }),
                }))
            }
        }
    }
}

/// Pull video on the HiFi transport clock. Keeps at most the displayed picture and
/// one future picture (for variable frame durations); a frozen clock performs no reads.
pub struct MvFrameCursor {
    decoder: MvVideoDecoder,
    displayed: Option<MvDecodedFrame>,
    next: Option<MvDecodedFrame>,
    exhausted: bool,
    last_target: Option<f64>,
}

impl MvFrameCursor {
    pub fn new(decoder: MvVideoDecoder) -> Self {
        Self {
            decoder,
            displayed: None,
            next: None,
            exhausted: false,
            last_target: None,
        }
    }
    pub fn duration_seconds(&self) -> f64 {
        self.decoder.duration_seconds
    }
    pub fn next_picture_time(&self) -> Option<f64> {
        self.next.as_ref().map(|f| f.pts_seconds)
    }
    pub fn frame_at(&mut self, seconds: f64) -> Result<Option<&MvDecodedFrame>> {
        ensure!(seconds.is_finite(), "invalid MV clock");
        let (target, _) =
            MvSyncController::compute_target_time(seconds, 0., Some(self.duration_seconds()));
        if self.last_target == Some(target) {
            return Ok(self.displayed.as_ref());
        }
        // Both decoders seek to a preceding keyframe. Decode forward to the requested picture.
        if self
            .last_target
            .map_or(target > 0., |old| target < old || target - old > 1.35)
        {
            self.decoder.seek_seconds(target)?;
            self.displayed = None;
            self.next = None;
            self.exhausted = false;
        }
        while !self.exhausted {
            if self.next.is_none() {
                self.next = self.decoder.decode_next_frame()?;
                self.exhausted = self.next.is_none();
            }
            let Some(f) = &self.next else {
                break;
            };
            if f.pts_seconds > target + 0.000_001 {
                break;
            }
            self.displayed = self.next.take();
        }
        self.last_target = Some(target);
        Ok(self.displayed.as_ref())
    }
}

/// Coordinates are in bytes horizontally and rows vertically. Bottom padding
/// needs only a shorter slice; compact in place when the row itself is cropped.
#[cfg(windows)]
fn visible_plane(
    data: &mut [u8],
    pitch: u32,
    left: u32,
    top: u32,
    width: u32,
    height: u32,
) -> &[u8] {
    let rows = &mut data[(top * pitch) as usize..];
    if width != pitch {
        for row in 0..height {
            let start = row * pitch + left;
            rows.copy_within(start as usize..(start + width) as usize, (row * width) as usize);
        }
    }
    &rows[..(width * height) as usize]
}

#[cfg(windows)]
fn video_layout(
    reader: &IMFSourceReader,
) -> Result<(CodedFrame, u32, u32, u32, bool, NegotiatedFormat, MvColorProfile)> {
    let media =
        unsafe { reader.GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)? };
    let packed = unsafe { media.GetUINT64(&MF_MT_FRAME_SIZE)? };
    let (w, h) = ((packed >> 32) as u32, packed as u32);
    ensure!(
        (1..=16384).contains(&w) && (1..=16384).contains(&h),
        "invalid MV frame dimensions {w}x{h}"
    );
    let kind = unsafe { media.GetGUID(&MF_MT_SUBTYPE)? };
    let fmt = if kind == MFVideoFormat_NV12 {
        NegotiatedFormat::Nv12
    } else {
        ensure!(kind == MFVideoFormat_RGB32, "unsupported MV output format");
        NegotiatedFormat::Rgb32
    };
    let packed_stride = if fmt == NegotiatedFormat::Rgb32 {
        4 * w
    } else {
        w.div_ceil(2) * 2
    };
    let stride = unsafe { media.GetUINT32(&MF_MT_DEFAULT_STRIDE) }.unwrap_or(packed_stride) as i32;
    use windows::Win32::Media::MediaFoundation::{
        MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_GEOMETRIC_APERTURE, MFVideoArea,
        MF_MT_VIDEO_NOMINAL_RANGE, MF_MT_VIDEO_PRIMARIES, MFNominalRange_0_255,
        MFVideoPrimaries_BT470_2_SysBG, MFVideoPrimaries_SMPTE170M, MFVideoTransferMatrix_BT709,
    };
    let native =
        unsafe { reader.GetNativeMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0) }.ok();
    // Media Foundation can switch from the display size to a macroblock-aligned
    // frame on the first sample. Only a valid display aperture trims that frame.
    let mut coded = CodedFrame { width: w, height: h, left: 0, top: 0 };
    let (mut w, mut h) = (w, h);
    for key in [MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_GEOMETRIC_APERTURE] {
        let mut bytes = [0u8; std::mem::size_of::<MFVideoArea>()];
        let mut len = 0;
        if unsafe { media.GetBlob(&key, &mut bytes, Some(&mut len)) }.is_err()
            || len as usize != bytes.len()
        {
            continue;
        }
        // SAFETY: MFVideoArea consists of integer fields; the exact byte count was checked.
        let area = unsafe { bytes.as_ptr().cast::<MFVideoArea>().read_unaligned() };
        let (x, y) = (area.OffsetX, area.OffsetY);
        let (aw, ah) = (area.Area.cx, area.Area.cy);
        if x.value < 0 || y.value < 0 || x.fract != 0 || y.fract != 0 || aw <= 0 || ah <= 0
            || x.value as u32 + aw as u32 > w || y.value as u32 + ah as u32 > h
            || (fmt == NegotiatedFormat::Nv12 && (x.value | y.value) & 1 != 0)
        {
            continue;
        }
        coded.left = x.value as u32;
        coded.top = y.value as u32;
        (w, h) = (aw as u32, ah as u32);
        break;
    }
    let attr = |k: &GUID| {
        unsafe { media.GetUINT32(k) }
            .ok()
            .filter(|v| *v != 0)
            .or_else(|| unsafe { native.as_ref()?.GetUINT32(k) }.ok())
    };
    let sd = h <= 576;
    let matrix = match attr(&MF_MT_YUV_MATRIX) {
        Some(v) if v == MFVideoTransferMatrix_BT601.0 as u32 => SurfaceColorSpace::Bt601,
        Some(v) if v == MFVideoTransferMatrix_BT709.0 as u32 => SurfaceColorSpace::Bt709,
        _ if sd => SurfaceColorSpace::Bt601,
        _ => SurfaceColorSpace::Bt709,
    };
    let gamut = match attr(&MF_MT_VIDEO_PRIMARIES) {
        Some(v) if v == MFVideoPrimaries_SMPTE170M.0 as u32 => 1,
        Some(v) if v == MFVideoPrimaries_BT470_2_SysBG.0 as u32 => 2,
        None | Some(0) if matrix == SurfaceColorSpace::Bt601 => 1,
        _ => 0,
    };
    let color = MvColorProfile {
        matrix,
        gamut,
        full_range: attr(&MF_MT_VIDEO_NOMINAL_RANGE) == Some(MFNominalRange_0_255.0 as u32),
    };
    Ok((
        coded,
        w,
        h,
        stride.unsigned_abs().max(packed_stride),
        stride < 0,
        fmt,
        color,
    ))
}

/// Strip storage padding from plane rows before uploading them. A short decoded
/// sample is a read error, not a frame with synthetic black pixels at its tail.
#[cfg(windows)]
fn packed_frame(
    buffer: &IMFMediaBuffer,
    planes: &[(u32, u32)],
    stride: u32,
    flip: bool,
) -> Result<Vec<u8>> {
    let bytes: usize = planes.iter().map(|&(w, h)| w as usize * h as usize).sum();
    if let Ok(buf2d) = buffer.cast::<IMF2DBuffer>() {
        ensure!(
            unsafe { buf2d.GetContiguousLength()? } as usize == bytes,
            "unexpected packed MV frame size"
        );
        let mut out = vec![0; bytes];
        // IMF2DBuffer's contiguous representation has no pitch padding; RGB can be bottom-up.
        unsafe { buf2d.ContiguousCopyTo(&mut out)? };
        if flip {
            flip_rows(&mut out, planes[0].0 as usize);
        }
        return Ok(out);
    }
    let mut ptr = std::ptr::null_mut();
    let mut len = 0;
    unsafe {
        buffer.Lock(&mut ptr, None, Some(&mut len))?;
    }
    let result = (|| -> Result<_> {
        ensure!(
            !ptr.is_null() && len as usize >= bytes,
            "truncated MV frame"
        );
        // SAFETY: the buffer remains locked for the entire borrow, and len is its current length.
        let data = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
        if data.len() == bytes {
            let mut out = data.to_vec();
            if flip {
                flip_rows(&mut out, planes[0].0 as usize);
            }
            return Ok(out);
        }
        let mut out = Vec::with_capacity(bytes);
        let mut offset = 0usize;
        for &(w, h) in planes {
            for y in 0..h {
                let row = if flip { h - 1 - y } else { y };
                let start = offset + row as usize * stride as usize;
                out.extend_from_slice(
                    data.get(start..start + w as usize)
                        .context("truncated pitched MV frame")?,
                );
            }
            offset += h as usize * stride as usize;
        }
        Ok(out)
    })();
    unsafe {
        buffer.Unlock()?;
    }
    result
}

#[cfg(windows)]
fn flip_rows(pixels: &mut [u8], width: usize) {
    let rows = pixels.len() / width;
    for y in 0..rows / 2 {
        let (top, bottom) = pixels.split_at_mut((rows - 1 - y) * width);
        top[y * width..(y + 1) * width].swap_with_slice(&mut bottom[..width]);
    }
}

#[cfg(windows)]
fn configure_stream_subtype(reader: &IMFSourceReader, subtype: GUID) -> Result<()> {
    // SAFETY: Creating partial IMFMediaType selecting uncompressed output video subtype.
    unsafe {
        let partial = MFCreateMediaType()?;
        partial.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        partial.SetGUID(&MF_MT_SUBTYPE, &subtype)?;
        reader.SetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, None, &partial)?;
    }
    Ok(())
}

/// Mirrors object-fit and CSS perspective:1200px in the signed Wallpaper Engine bridge.
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct WallpaperPresentation{pub fit:WallpaperFit,pub darkening:f32,pub x:f32,pub y:f32,pub z:f32,pub zoom:f32,pub raster_height:u32}
#[derive(Clone,Copy,Debug,PartialEq)]pub enum WallpaperFit{Cover,Contain,Fill}
impl Default for WallpaperPresentation{fn default()->Self{Self{fit:WallpaperFit::Cover,darkening:0.2,x:0.,y:0.,z:0.,zoom:1.,raster_height:0}}}

/// The fitted picture and transformed CSS element are separate clipping rectangles.
struct VideoLayout {
    video_box: [f32; 4],
    object_box: [f32; 4],
    raster: [f32; 4],
}

fn presentation_layout(dim: [f32; 2], video: [f32; 2], mode: MvDisplayMode, layout: Option<WallpaperPresentation>) -> VideoLayout {
    let ratios = [dim[0] / video[0], dim[1] / video[1]];
    let fit = layout.map(|d| d.fit).unwrap_or(if mode == MvDisplayMode::Cinema {
        WallpaperFit::Contain
    } else {
        WallpaperFit::Cover
    });
    let scale = if fit == WallpaperFit::Contain { ratios[0].min(ratios[1]) } else { ratios[0].max(ratios[1]) };
    let mut extent = if fit == WallpaperFit::Fill { [1., 1.] } else { [scale*video[0]/dim[0], scale*video[1]/dim[1]] };
    let mut center = [0.5, 0.5];
    let mut object_box = [0., 0., 1., 1.];
    let mut raster = [0.; 4];
    if let Some(d) = layout {
        let perspective = 1200. / (1200. - d.z.clamp(-1000., 1000.));
        let zoom = d.zoom.clamp(0.5, 2.) * perspective;
        center = [0.5 + d.x.clamp(-1., 1.) * perspective, 0.5 + d.y.clamp(-1., 1.) * perspective];
        object_box = [center[0] - zoom*0.5, center[1] - zoom*0.5, zoom, zoom];
        extent = [extent[0]*zoom, extent[1]*zoom];
        let h = d.raster_height as f32;
        if h > 0. { raster = [(h * video[0] / video[1]).round().max(1.), h, 0., 0.]; }
    }
    VideoLayout {
        video_box: [center[0]-extent[0]*0.5, center[1]-extent[1]*0.5, extent[0], extent[1]],
        object_box,
        raster,
    }
}

#[cfg(test)]
#[test]
fn layout_uses_the_cropped_aspect_before_wallpaper_transforms() {
    let fit = |mode, layout| presentation_layout([400.,400.], [800.,400.], mode, layout);
    assert_eq!(fit(MvDisplayMode::Cinema, None).video_box, [0.,0.25,1.,0.5]);
    assert_eq!(fit(MvDisplayMode::Ambient, None).video_box, [-0.5,0.,2.,1.]);
    let mut layout = WallpaperPresentation { fit: WallpaperFit::Fill, x: 0.125, y: -0.125, z: 600., zoom: 0.5, raster_height: 720, ..Default::default() };
    let fill = fit(MvDisplayMode::Wallpaper, Some(layout));
    assert_eq!(fill.video_box, [0.25,-0.25,1.,1.]);
    assert_eq!(fill.raster, [1440.,720.,0.,0.]);
    layout.fit = WallpaperFit::Cover;
    let cover = fit(MvDisplayMode::Wallpaper, Some(layout));
    assert_eq!(cover.object_box, fill.video_box);
    assert_eq!(cover.video_box, [-0.25,-0.25,2.,1.]);
}
#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct MvVideoCBuffer {
    rect_px: [f32; 4],
    clip_px: [f32; 4],
    corner_radii: [f32; 4],
    uv_rect: [f32; 4],
    video_box: [f32; 4],
    viewport_mode: [f32; 4],
    scrim_rgba: [f32; 4],
    color_info: [f32; 4],
    object_box:[f32;4],
    raster:[f32;4],
}

/// GPU DX11 MV video YUV (`NV12`) / `RGBA` compositor with mode scrim & rounded-rect AA.
#[cfg(windows)]
#[derive(Debug)]
pub struct Dx11MvRenderer {
    device: ID3D11Device,
    common: CommonPipelineObjects,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    cb: ID3D11Buffer,
    upload_y: Option<UploadedTexture>,
    upload_uv: Option<UploadedTexture>,
    test_output: Option<OffscreenTarget>,
    uploaded_frame: Option<MvDecodedPixels>,
}

#[cfg(windows)]
impl Dx11MvRenderer {
    pub fn new(device: &ID3D11Device) -> Result<Self> {
        Ok(Self {
            device: device.clone(),
            common: CommonPipelineObjects::new(device)?,
            vs: create_vertex_shader(device, compiled_shaders::MV_QUAD_VS)?,
            ps: create_pixel_shader(device, compiled_shaders::MV_PRESENT_PS)?,
            cb: create_constant_buffer::<MvVideoCBuffer>(device)?,
            upload_y: None,
            upload_uv: None,
            test_output: None,
            uploaded_frame: None,
        })
    }

    pub fn render_to_rtv(
        &mut self,
        context: &ID3D11DeviceContext,
        target_rtv: &ID3D11RenderTargetView,
        ctx: &Dx11SurfaceContext,
        frame: &MvDecodedPixels,
        mode: MvDisplayMode,
        dark_player_text_tone: bool,
    ) -> Result<()> {
        self.render_with_layout(context,target_rtv,ctx,frame,mode,dark_player_text_tone,None,None)
    }
    fn render_with_layout(
        &mut self,
        context: &ID3D11DeviceContext,
        target_rtv: &ID3D11RenderTargetView,
        ctx: &Dx11SurfaceContext,
        frame: &MvDecodedPixels,
        mode: MvDisplayMode,
        dark_player_text_tone: bool,
        layout:Option<WallpaperPresentation>,
        player_alpha:Option<f32>,
    ) -> Result<()> {
        let vp_w = ctx.viewport_width.max(1);
        let vp_h = ctx.viewport_height.max(1);
        // A paint can be requested for captions, hover or window exposure even if the
        // film has not advanced. Keep its textures and only rebind them on those paints.
        let reuse = self
            .uploaded_frame
            .as_ref()
            .is_some_and(|f| f.same_upload(frame));
        if !reuse {
            self.uploaded_frame = None;
        }
        let (mode_id, opacity, uv_rect, srv_y, srv_uv) = match frame {
            MvDecodedPixels::Nv12(nv12) | MvDecodedPixels::ProfiledNv12(nv12, _) => {
                let y_srv = if reuse {
                    self.upload_y
                        .as_ref()
                        .context("missing previous MV texture")?
                        .srv
                        .clone()
                } else {
                    UploadedTexture::upload(
                        &mut self.upload_y,
                        &self.device,
                        context,
                        nv12.width,
                        nv12.height,
                        DXGI_FORMAT_R8_UNORM,
                        &nv12.y_plane,
                        nv12.y_stride.max(nv12.width),
                    )?
                };
                let uv_w = nv12.width.div_ceil(2);
                let uv_h = nv12.height.div_ceil(2);
                let uv_srv = if reuse {
                    self.upload_uv
                        .as_ref()
                        .context("missing previous MV texture")?
                        .srv
                        .clone()
                } else {
                    UploadedTexture::upload(
                        &mut self.upload_uv,
                        &self.device,
                        context,
                        uv_w,
                        uv_h,
                        DXGI_FORMAT_R8G8_UNORM,
                        &nv12.uv_plane,
                        nv12.uv_stride.max(uv_w * 2),
                    )?
                };
                let color_mode = match nv12.color_space {
                    SurfaceColorSpace::Bt709 => 1.0,
                    SurfaceColorSpace::Bt601 => 2.0,
                };
                (
                    color_mode,
                    nv12.opacity * player_alpha.unwrap_or_else(||mode.video_opacity()),
                    [
                        nv12.uv_origin[0],
                        nv12.uv_origin[1],
                        nv12.uv_size[0],
                        nv12.uv_size[1],
                    ],
                    y_srv,
                    Some(uv_srv),
                )
            }
            MvDecodedPixels::Rgba(rgba) => {
                let fmt = if rgba.is_bgra {
                    DXGI_FORMAT_B8G8R8A8_UNORM
                } else {
                    DXGI_FORMAT_R8G8B8A8_UNORM
                };
                let srv = if reuse {
                    self.upload_y
                        .as_ref()
                        .context("missing previous MV texture")?
                        .srv
                        .clone()
                } else {
                    UploadedTexture::upload(
                        &mut self.upload_y,
                        &self.device,
                        context,
                        rgba.width,
                        rgba.height,
                        fmt,
                        &rgba.pixels,
                        rgba.width * 4,
                    )?
                };
                (
                    0.0,
                    rgba.opacity * player_alpha.unwrap_or_else(||mode.video_opacity()),
                    [
                        rgba.uv_origin[0],
                        rgba.uv_origin[1],
                        rgba.uv_size[0],
                        rgba.uv_size[1],
                    ],
                    srv,
                    None,
                )
            }
        };

        if !reuse {
            self.uploaded_frame = Some(frame.clone());
        }
        let frame_size = match frame {
            MvDecodedPixels::Nv12(f) | MvDecodedPixels::ProfiledNv12(f, _) => (f.width, f.height),
            MvDecodedPixels::Rgba(f) => (f.width, f.height),
        };
        let bounds = ctx.bounds.size;
        let dim = [bounds.width.0.max(1.), bounds.height.0.max(1.)];
        let video = [
            (frame_size.0 as f32 * uv_rect[2]).max(1.),
            (frame_size.1 as f32 * uv_rect[3]).max(1.),
        ];
        let VideoLayout { video_box, object_box, raster } = presentation_layout(dim, video, mode, layout);
        let cb = MvVideoCBuffer {
            rect_px: [
                ctx.bounds.origin.x.0,
                ctx.bounds.origin.y.0,
                ctx.bounds.size.width.0.max(1.0),
                ctx.bounds.size.height.0.max(1.0),
            ],
            clip_px: [
                ctx.content_mask.bounds.origin.x.0,
                ctx.content_mask.bounds.origin.y.0,
                ctx.content_mask.bounds.size.width.0,
                ctx.content_mask.bounds.size.height.0,
            ],
            corner_radii: [
                ctx.corner_radii.top_left.0,
                ctx.corner_radii.top_right.0,
                ctx.corner_radii.bottom_right.0,
                ctx.corner_radii.bottom_left.0,
            ],
            uv_rect,
            video_box,
            viewport_mode: [vp_w as f32, vp_h as f32, mode_id, opacity],
            object_box,raster,
            scrim_rgba: if player_alpha.is_some(){[0.;4]}else{layout.map(|d|[0.,0.,0.,d.darkening.clamp(0.,0.8)]).unwrap_or_else(||mode.scrim_rgba(dark_player_text_tone))},
            color_info: if let MvDecodedPixels::ProfiledNv12(_, p) = frame {
                [p.gamut as f32, p.full_range as u8 as f32, 0., 0.]
            } else {
                [0.; 4]
            },
        };
        update_constant_buffer(context, &self.cb, &cb)?;
        unbind_ps_srvs(context);

        let scissor = content_mask_to_scissor(&ctx.content_mask, vp_w, vp_h);
        draw_quad_pass(
            context,
            &self.vs,
            &self.ps,
            &self.cb,
            &[Some(srv_y), srv_uv],
            &self.common.linear_clamp_sampler,
            target_rtv,
            vp_w,
            vp_h,
            &self.common.blend_alpha,
            &self.common.depth_disabled,
            &self.common.rasterizer_scissor,
            Some(scissor),
        );
        Ok(())
    }

    pub fn render_to_offscreen(
        &mut self,
        context: &ID3D11DeviceContext,
        ctx: &Dx11SurfaceContext,
        frame: &MvDecodedPixels,
        mode: MvDisplayMode,
    ) -> Result<ID3D11Texture2D> {
        let dst = OffscreenTarget::ensure(
            &mut self.test_output,
            &self.device,
            ctx.viewport_width,
            ctx.viewport_height,
            DXGI_FORMAT_B8G8R8A8_UNORM,
        )?
        .clone();
        let clear = [0.0f32, 0.0, 0.0, 1.0];
        // SAFETY: Valid RTV created on `self.device`.
        unsafe { context.ClearRenderTargetView(&dst.rtv, &clear) };
        self.render_to_rtv(context, &dst.rtv, ctx, frame, mode, false)?;
        Ok(dst.texture)
    }
}

/// GPUI [`CustomGpuSurface`] rendering decoded NV12/RGBA MV frames in scene order.
#[derive(Debug)]
pub struct MvVideoSurface {
    wallpaper:Mutex<Option<WallpaperPresentation>>,
    frame: Mutex<Option<MvDecodedPixels>>,
    mode: Mutex<MvDisplayMode>,
    dark_text_tone: Mutex<bool>,
    #[cfg(windows)]
    renderer: Mutex<Option<Dx11MvRenderer>>,
    #[cfg(not(windows))]
    texture: Mutex<Option<(MvDecodedPixels, u32, Arc<gpui::RenderImage>)>>,
}

impl Default for MvVideoSurface {
    fn default() -> Self {
        Self::new(MvDisplayMode::Ambient)
    }
}

impl MvVideoSurface {
    pub fn new(mode: MvDisplayMode) -> Self {
        Self {
            wallpaper:Mutex::new(None),
            frame: Mutex::new(None),
            mode: Mutex::new(mode),
            dark_text_tone: Mutex::new(false),
            #[cfg(not(windows))]
            texture: Mutex::default(),
            #[cfg(windows)]
            renderer: Mutex::new(None),
        }
    }

    pub fn set_wallpaper_layout(&self,value:WallpaperPresentation){*self.wallpaper.lock()=Some(value)}
    /// Share decoded pixels while keeping the mini player's display raster independent.
    pub fn mirror_wallpaper_for_mini(&self,source:&Self){
        *self.frame.lock()=source.frame.lock().clone();
        let mut layout=*source.wallpaper.lock();if let Some(l)=&mut layout{if l.raster_height==0{l.raster_height=720;}}
        *self.wallpaper.lock()=layout;
    }
    pub fn set_picture(&self, frame: Option<MvDecodedPixels>) {
        *self.frame.lock() = frame;
    }
    pub fn set_presentation(&self, mode: MvDisplayMode, dark_text_tone: bool) {
        *self.mode.lock() = mode;
        *self.dark_text_tone.lock() = dark_text_tone;
    }
    pub fn set_frame(
        &self,
        frame: Option<MvDecodedPixels>,
        mode: MvDisplayMode,
        dark_text_tone: bool,
    ) {
        *self.frame.lock() = frame;
        *self.mode.lock() = mode;
        *self.dark_text_tone.lock() = dark_text_tone;
    }
}

/// Cover and cinema share the decoder and its uploaded textures. The page owns
/// its CSS opacity and paints the scrim above this plane; wallpaper keeps its own compositor.
#[derive(Debug)]
struct PlayerVideoPlane {source:Arc<MvVideoSurface>,mode:MvDisplayMode,alpha:f32}
#[cfg(windows)]
impl CustomGpuSurface for PlayerVideoPlane {
    fn needs_backdrop(&self)->bool{false}
    fn paint_dx11(&self,ctx:&Dx11SurfaceContext)->Result<()>{self.source.paint_with(ctx,Some((self.mode,self.alpha)))}
}
#[cfg(windows)]
impl CustomGpuSurface for MvVideoSurface {
    fn needs_backdrop(&self)->bool{false}
    fn paint_dx11(&self,ctx:&Dx11SurfaceContext)->Result<()>{self.paint_with(ctx,None)}
}
impl MvVideoSurface {
    pub fn player_plane(self:&Arc<Self>,mode:MvDisplayMode,alpha:f32)->Arc<dyn CustomGpuSurface>{
        Arc::new(PlayerVideoPlane{source:self.clone(),mode,alpha})
    }
    #[cfg(windows)]
    fn paint_with(&self,ctx:&Dx11SurfaceContext,player:Option<(MvDisplayMode,f32)>)->Result<()> {
        let Some(frame) = self.frame.lock().clone() else {
            return Ok(());
        };
        let mode = player.map(|p|p.0).unwrap_or_else(||*self.mode.lock());
        let dark_tone = *self.dark_text_tone.lock();

        // SAFETY: Borrowed COM pointers provided synchronously by `DirectXRenderer`.
        let device: ID3D11Device = unsafe { clone_borrowed_com(ctx.device) }
            .context("MvVideoSurface requires ID3D11Device")?;
        // SAFETY: Valid borrowed ID3D11DeviceContext.
        let context: ID3D11DeviceContext = unsafe { clone_borrowed_com(ctx.device_context) }
            .context("MvVideoSurface requires ID3D11DeviceContext")?;
        // SAFETY: Valid borrowed ID3D11RenderTargetView.
        let rtv: ID3D11RenderTargetView = unsafe { clone_borrowed_com(ctx.render_target_view) }
            .context("MvVideoSurface requires active RTV")?;

        let mut renderer_guard = self.renderer.lock();
        let recreate = renderer_guard
            .as_ref()
            .is_none_or(|r| !same_com_device(&r.device, ctx.device));
        if recreate {
            *renderer_guard = Some(Dx11MvRenderer::new(&device)?);
        }
        renderer_guard
            .as_mut()
            .expect("mv renderer initialized")
            .render_with_layout(&context, &rtv, ctx, &frame, mode, dark_tone,if player.is_some(){None}else{*self.wallpaper.lock()},player.map(|p|p.1))
    }
}
