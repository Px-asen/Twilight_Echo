//! Write a short original MP4 for paired player checks. Its warm first half,
//! cool second half, moving white bar and quiet 440 Hz soundtrack make seeking,
//! framing, frozen frames and the original-audio switch independently observable.
use anyhow::{Context, Result, ensure};
use std::path::Path;
use windows::{
    Win32::Media::MediaFoundation::*,
    core::{GUID, HSTRING},
};

const W: u32 = 320;
const H: u32 = 192;
const FPS: u32 = 24;
const RATE: u32 = 48000;
const SECONDS: u32 = 8;
fn ratio(a: u32, b: u32) -> u64 {
    (u64::from(a) << 32) | u64::from(b)
}
fn video(format: &GUID, w: u32, h: u32) -> Result<IMFMediaType> {
    // SAFETY: Media Foundation has started; the attribute keys take the indicated types.
    unsafe {
        let m = MFCreateMediaType()?;
        m.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        m.SetGUID(&MF_MT_SUBTYPE, format)?;
        m.SetUINT64(&MF_MT_FRAME_SIZE, ratio(w, h))?;
        m.SetUINT64(&MF_MT_FRAME_RATE, ratio(FPS, 1))?;
        m.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, ratio(1, 1))?;
        m.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        Ok(m)
    }
}
fn audio(encoded: bool) -> Result<IMFMediaType> {
    unsafe {
        let m = MFCreateMediaType()?;
        m.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        m.SetGUID(
            &MF_MT_SUBTYPE,
            if encoded {
                &MFAudioFormat_AAC
            } else {
                &MFAudioFormat_PCM
            },
        )?;
        m.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        m.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
        m.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        if encoded {
            m.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 16000)?
        } else {
            m.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
            m.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * 4)?
        }
        Ok(m)
    }
}
fn write(
    writer: &IMFSinkWriter,
    stream: u32,
    start: i64,
    duration: i64,
    bytes: &[u8],
) -> Result<()> {
    // SAFETY: Copy at most the allocated length while the buffer is locked;
    // the encoder owns its sample after WriteSample returns.
    unsafe {
        let buffer = MFCreateMemoryBuffer(bytes.len().try_into()?)?;
        let mut ptr = std::ptr::null_mut();
        buffer.Lock(&mut ptr, None, None)?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        buffer.Unlock()?;
        buffer.SetCurrentLength(bytes.len() as u32)?;
        let s = MFCreateSample()?;
        s.AddBuffer(&buffer)?;
        s.SetSampleTime(start)?;
        s.SetSampleDuration(duration)?;
        writer.WriteSample(stream, &s)?;
    }
    Ok(())
}
pub fn clip(path: &Path) -> Result<()> {
    clip_sized(path, W, H)
}
/// H.264 stores whole 16-pixel blocks, so a height such as 180 is decoded with padding rows.
pub fn clip_sized(path: &Path, w: u32, h: u32) -> Result<()> {
    twilight_gpu_fx::ensure_media_foundation_started()?;
    ensure!(!path.exists(), "choose a new MP4 path");
    let t = HSTRING::from(path.to_str().context("path")?);
    let writer = unsafe { MFCreateSinkWriterFromURL(&t, None, None)? };
    let vout = video(&MFVideoFormat_H264, w, h)?;
    unsafe { vout.SetUINT32(&MF_MT_AVG_BITRATE, 350_000)? };
    let vi = unsafe { writer.AddStream(&vout)? };
    let ai = unsafe { writer.AddStream(&audio(true)?)? };
    unsafe {
        writer.SetInputMediaType(vi, &video(&MFVideoFormat_NV12, w, h)?, None)?;
        writer.SetInputMediaType(ai, &audio(false)?, None)?;
        writer.BeginWriting()?;
    }
    let mut frame = vec![0; (w * h * 3 / 2) as usize];
    let samples = RATE / FPS;
    let mut sound = vec![0u8; (samples * 4) as usize];
    for n in 0..FPS * SECONDS {
        let xbar = w * n / (FPS * SECONDS);
        let warm = n < FPS * SECONDS / 2;
        for y in 0..h {
            for x in 0..w {
                let yv = if x.abs_diff(xbar) < 4 {
                    225
                } else if y < 12 || y > h - 12 {
                    45
                } else {
                    (if warm { 109 } else { 126 }) + (x * 15 / w) as u8
                };
                frame[(y * w + x) as usize] = yv;
            }
        }
        for uv in frame[(w * h) as usize..].chunks_exact_mut(2) {
            uv.copy_from_slice(if warm { &[87, 195] } else { &[170, 72] })
        }
        for (j, stereo) in sound.chunks_exact_mut(4).enumerate() {
            let i = u64::from(n * samples) + j as u64;
            let pcm = (175. * (i as f64 * std::f64::consts::TAU * 440. / RATE as f64).sin()).round()
                as i16;
            let b = pcm.to_le_bytes();
            stereo.copy_from_slice(&[b[0], b[1], b[0], b[1]]);
        }
        let pts = |k: u32| i64::from(k) * 10_000_000 / i64::from(FPS);
        write(&writer, vi, pts(n), pts(n + 1) - pts(n), &frame)?;
        write(&writer, ai, pts(n), pts(n + 1) - pts(n), &sound)?;
    }
    unsafe { writer.Finalize()? }
    Ok(())
}
