//! Hardware/software MV Video Backdrop:
//! - Windows Media Foundation `IMFSourceReader` decoder (supports local paths & HTTP/HTTPS URLs,
//!   D3D11VA `IMFDXGIDeviceManager` acceleration with automatic NV12/RGB32 software fallback)
//! - Exact `PlayingMvBackdrop.vue` presentation modes (`ambient`, `lyrics`, `cinema`) & AV clock sync
//! - DX11 HLSL GPU YUV (`NV12` BT.709/BT.601) -> RGB conversion, mode scrim & SDF corner clipping

use crate::dx11::{
    CommonPipelineObjects, OffscreenTarget, UploadedTexture, clone_borrowed_com, compiled_shaders,
    content_mask_to_scissor, create_constant_buffer, create_pixel_shader, create_vertex_shader,
    draw_quad_pass, same_com_device, unbind_ps_srvs, update_constant_buffer,
};
use anyhow::{Context, Result};
use bytemuck::{Pod, Zeroable};
use gpui::{
    CustomGpuSurface, Dx11SurfaceContext, SurfaceColorSpace, SurfaceNv12Frame, SurfaceRgbaFrame,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11PixelShader,
    ID3D11RenderTargetView, ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_UNORM,
    DXGI_FORMAT_R8G8B8A8_UNORM,
};
use windows::Win32::Media::MediaFoundation::{
    IMF2DBuffer, IMFDXGIDeviceManager, IMFSourceReader, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE,
    MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_PD_DURATION, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
    MF_SOURCE_READER_D3D_MANAGER, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    MF_SOURCE_READER_MEDIASOURCE, MF_SOURCE_READERF_ENDOFSTREAM, MF_VERSION, MFCreateAttributes,
    MFCreateDXGIDeviceManager, MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Video,
    MFSTARTUP_NOSOCKET, MFStartup, MFVideoFormat_NV12, MFVideoFormat_RGB32,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::{GUID, HSTRING, Interface};

/// Display layout mode for Playing MV Backdrop (`PlayingMvBackdrop.vue`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MvDisplayMode {
    /// Subtle ambient motion behind cover & lyrics (`opacity: 0.24`, cover crop).
    #[default]
    Ambient,
    /// Vivid MV canvas behind centered lyrics stage (`opacity: 0.72`, cover crop).
    Lyrics,
    /// Fullscreen cinema stage (`opacity: 1.0`, contain letterbox, floating subtitles).
    Cinema,
}

impl MvDisplayMode {
    pub fn video_opacity(self) -> f32 {
        match self {
            Self::Ambient => 0.24,
            Self::Lyrics => 0.72,
            Self::Cinema => 1.0,
        }
    }

    pub fn scrim_rgba(self, dark_player_text_tone: bool) -> [f32; 4] {
        match self {
            Self::Ambient => {
                if dark_player_text_tone {
                    [1.0, 1.0, 1.0, 0.16]
                } else {
                    [0.0, 0.0, 0.0, 0.16]
                }
            }
            Self::Lyrics => [0.0, 0.0, 0.0, 0.26],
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
    Rgba(SurfaceRgbaFrame),
}

#[derive(Debug, Clone)]
pub struct MvDecodedFrame {
    pub pts_seconds: f64,
    pub duration_seconds: f64,
    pub pixels: MvDecodedPixels,
}

static MF_STARTED: OnceLock<Result<(), String>> = OnceLock::new();

/// Ensures COM (MTA) and Windows Media Foundation runtime are initialized cleanly once.
pub fn ensure_media_foundation_started() -> Result<()> {
    let init = MF_STARTED.get_or_init(|| {
        // SAFETY: Initializing COM on current thread and starting global Media Foundation platform.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).map_err(|e| e.to_string())
        }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NegotiatedFormat {
    Nv12,
    Rgb32,
}

/// Hardware/software Media Foundation video decoder backed by `IMFSourceReader`.
pub struct MvVideoDecoder {
    reader: IMFSourceReader,
    _dxgi_manager: Option<IMFDXGIDeviceManager>,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub duration_seconds: f64,
    pub is_hardware_accelerated: bool,
    format: NegotiatedFormat,
}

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

impl MvVideoDecoder {
    /// Opens a local file path or HTTP/HTTPS stream URL via Media Foundation `IMFSourceReader`.
    pub fn open(url_or_path: &str, d3d11_device: Option<&ID3D11Device>) -> Result<Self> {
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

        let wide_url = HSTRING::from(url_or_path);
        // SAFETY: Creates synchronous IMFSourceReader for URL/path with configured attributes.
        let reader = unsafe { MFCreateSourceReaderFromURL(&wide_url, &attrs)? };

        let mut format = NegotiatedFormat::Nv12;
        if configure_stream_subtype(&reader, MFVideoFormat_NV12).is_err() {
            configure_stream_subtype(&reader, MFVideoFormat_RGB32)
                .context("negotiating NV12 or RGB32 video output from IMFSourceReader")?;
            format = NegotiatedFormat::Rgb32;
        }

        let media_type =
            unsafe { reader.GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)? };
        // SAFETY: `MF_MT_FRAME_SIZE` packs `(width << 32) | height` in a UINT64 attribute.
        let packed_size = unsafe { media_type.GetUINT64(&MF_MT_FRAME_SIZE)? };
        let width = (packed_size >> 32) as u32;
        let height = (packed_size & 0xFFFF_FFFF) as u32;
        let stride = unsafe { media_type.GetUINT32(&MF_MT_DEFAULT_STRIDE) }
            .ok()
            .map_or(width, |raw| (raw as i32).unsigned_abs().max(width));

        let duration_seconds = unsafe {
            reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
        }
        .ok()
        .and_then(|pv| u64::try_from(&pv).ok())
        .map_or(0.0, |hns| hns as f64 / 10_000_000.0);

        Ok(Self {
            reader,
            _dxgi_manager: dxgi_manager,
            width: width.max(1),
            height: height.max(1),
            stride: stride.max(width.max(1)),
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
        let mut flags = 0u32;
        let mut timestamp_hns = 0i64;
        let mut sample = None;
        // SAFETY: Valid output stack pointers on synchronous IMFSourceReader.
        unsafe {
            self.reader.ReadSample(
                MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                0,
                None,
                Some(&mut flags),
                Some(&mut timestamp_hns),
                Some(&mut sample),
            )?;
        }
        if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
            return Ok(None);
        }
        let Some(sample) = sample else {
            return Ok(None);
        };
        let duration_hns = unsafe { sample.GetSampleDuration().unwrap_or(0) };
        let pts_seconds = (timestamp_hns.max(0) as f64) / 10_000_000.0;
        let duration_seconds = (duration_hns.max(0) as f64) / 10_000_000.0;

        let buffer = unsafe { sample.ConvertToContiguousBuffer()? };
        let w = self.width;
        let h = self.height;

        match self.format {
            NegotiatedFormat::Nv12 => {
                let y_len = (w * h) as usize;
                let uv_len = (w.div_ceil(2) * 2 * h.div_ceil(2)) as usize;
                let total_nv12 = y_len + uv_len;
                let mut contiguous = vec![0u8; total_nv12];

                if let Ok(buf2d) = buffer.cast::<IMF2DBuffer>() {
                    // SAFETY: Buffer fits `total_nv12` contiguous NV12 bytes.
                    unsafe { buf2d.ContiguousCopyTo(&mut contiguous)? };
                } else {
                    let mut ptr = std::ptr::null_mut();
                    let mut max_len = 0u32;
                    let mut cur_len = 0u32;
                    // SAFETY: Locking linear buffer synchronously before copying.
                    unsafe {
                        buffer.Lock(&mut ptr, Some(&mut max_len), Some(&mut cur_len))?;
                        let copy_len = (cur_len as usize).min(total_nv12);
                        std::ptr::copy_nonoverlapping(ptr, contiguous.as_mut_ptr(), copy_len);
                        buffer.Unlock()?;
                    }
                }

                let y_plane: Arc<[u8]> = Arc::from(&contiguous[..y_len]);
                let uv_plane: Arc<[u8]> = Arc::from(&contiguous[y_len..total_nv12]);
                Ok(Some(MvDecodedFrame {
                    pts_seconds,
                    duration_seconds,
                    pixels: MvDecodedPixels::Nv12(SurfaceNv12Frame {
                        width: w,
                        height: h,
                        y_stride: w,
                        uv_stride: w.div_ceil(2) * 2,
                        y_plane,
                        uv_plane,
                        opacity: 1.0,
                        color_space: SurfaceColorSpace::Bt709,
                        uv_origin: [0.0, 0.0],
                        uv_size: [1.0, 1.0],
                    }),
                }))
            }
            NegotiatedFormat::Rgb32 => {
                let expected = (w * h * 4) as usize;
                let mut bgra = vec![0u8; expected];
                if let Ok(buf2d) = buffer.cast::<IMF2DBuffer>() {
                    unsafe { buf2d.ContiguousCopyTo(&mut bgra)? };
                } else {
                    let mut ptr = std::ptr::null_mut();
                    let mut cur_len = 0u32;
                    unsafe {
                        buffer.Lock(&mut ptr, None, Some(&mut cur_len))?;
                        let copy_len = (cur_len as usize).min(expected);
                        std::ptr::copy_nonoverlapping(ptr, bgra.as_mut_ptr(), copy_len);
                        buffer.Unlock()?;
                    }
                }
                for px in bgra.chunks_exact_mut(4) {
                    px[3] = 255;
                }
                Ok(Some(MvDecodedFrame {
                    pts_seconds,
                    duration_seconds,
                    pixels: MvDecodedPixels::Rgba(SurfaceRgbaFrame {
                        width: w,
                        height: h,
                        pixels: bgra.into(),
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

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct MvVideoCBuffer {
    rect_px: [f32; 4],
    clip_px: [f32; 4],
    corner_radii: [f32; 4],
    uv_rect: [f32; 4],
    viewport_mode: [f32; 4],
    scrim_rgba: [f32; 4],
}

/// GPU DX11 MV video YUV (`NV12`) / `RGBA` compositor with mode scrim & rounded-rect AA.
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
}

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
        let vp_w = ctx.viewport_width.max(1);
        let vp_h = ctx.viewport_height.max(1);
        let (mode_id, opacity, uv_rect, srv_y, srv_uv) = match frame {
            MvDecodedPixels::Nv12(nv12) => {
                let y_srv = UploadedTexture::upload(
                    &mut self.upload_y,
                    &self.device,
                    context,
                    nv12.width,
                    nv12.height,
                    DXGI_FORMAT_R8_UNORM,
                    &nv12.y_plane,
                    nv12.y_stride.max(nv12.width),
                )?;
                let uv_w = nv12.width.div_ceil(2);
                let uv_h = nv12.height.div_ceil(2);
                let uv_srv = UploadedTexture::upload(
                    &mut self.upload_uv,
                    &self.device,
                    context,
                    uv_w,
                    uv_h,
                    DXGI_FORMAT_R8G8_UNORM,
                    &nv12.uv_plane,
                    nv12.uv_stride.max(uv_w * 2),
                )?;
                let color_mode = match nv12.color_space {
                    SurfaceColorSpace::Bt709 => 1.0,
                    SurfaceColorSpace::Bt601 => 2.0,
                };
                (
                    color_mode,
                    nv12.opacity * mode.video_opacity(),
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
                let srv = UploadedTexture::upload(
                    &mut self.upload_y,
                    &self.device,
                    context,
                    rgba.width,
                    rgba.height,
                    fmt,
                    &rgba.pixels,
                    rgba.width * 4,
                )?;
                (
                    0.0,
                    rgba.opacity * mode.video_opacity(),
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
            viewport_mode: [vp_w as f32, vp_h as f32, mode_id, opacity],
            scrim_rgba: mode.scrim_rgba(dark_player_text_tone),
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
    frame: Mutex<Option<MvDecodedPixels>>,
    mode: Mutex<MvDisplayMode>,
    dark_text_tone: Mutex<bool>,
    renderer: Mutex<Option<Dx11MvRenderer>>,
}

impl Default for MvVideoSurface {
    fn default() -> Self {
        Self::new(MvDisplayMode::Ambient)
    }
}

impl MvVideoSurface {
    pub fn new(mode: MvDisplayMode) -> Self {
        Self {
            frame: Mutex::new(None),
            mode: Mutex::new(mode),
            dark_text_tone: Mutex::new(false),
            renderer: Mutex::new(None),
        }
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

impl CustomGpuSurface for MvVideoSurface {
    fn needs_backdrop(&self) -> bool {
        false
    }

    fn paint_dx11(&self, ctx: &Dx11SurfaceContext) -> Result<()> {
        let Some(frame) = self.frame.lock().clone() else {
            return Ok(());
        };
        let mode = *self.mode.lock();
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
            .render_to_rtv(&context, &rtv, ctx, &frame, mode, dark_tone)
    }
}
