//! Write an original audio/video fixture for both desktop players.
use anyhow::{Context, Result, ensure};
use std::path::Path;
use twilight_gpu_fx::{MvFrameCursor, MvVideoDecoder};
#[path = "../tests/support/mv_fixture.rs"]
mod mv_fixture;
fn main() -> Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .context("usage: mv_fixture <new-output.mp4>")?;
    if path == "--inspect" {
        use windows::{Win32::Media::MediaFoundation::*, core::HSTRING};
        twilight_gpu_fx::ensure_media_foundation_started()?;
        let f = std::env::args()
            .nth(2)
            .context("specify an existing film")?;
        let reader = unsafe { MFCreateSourceReaderFromURL(&HSTRING::from(f.as_str()), None)? };
        let ty =
            unsafe { reader.GetNativeMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0)? };
        println!(
            "matrix {:?}, primaries {:?}, transfer {:?}, range {:?}",
            unsafe { ty.GetUINT32(&MF_MT_YUV_MATRIX) }.ok(),
            unsafe { ty.GetUINT32(&MF_MT_VIDEO_PRIMARIES) }.ok(),
            unsafe { ty.GetUINT32(&MF_MT_TRANSFER_FUNCTION) }.ok(),
            unsafe { ty.GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE) }.ok()
        );
        return Ok(());
    }
    let path = Path::new(&path);
    mv_fixture::clip(path)?;
    let mut clock = MvFrameCursor::new(MvVideoDecoder::open(path.to_str().context("path")?, None)?);
    ensure!(
        (clock.duration_seconds() - 8.).abs() < 0.15,
        "wrong duration"
    );
    for seconds in [0., 5., 1.] {
        let frame = clock.frame_at(seconds)?.context("missing frame")?;
        ensure!(
            (frame.pts_seconds - seconds).abs() < 0.045,
            "seek missed {seconds}s"
        );
        println!("clock {seconds:.3} s, picture {:.3} s", frame.pts_seconds);
    }
    Ok(())
}
