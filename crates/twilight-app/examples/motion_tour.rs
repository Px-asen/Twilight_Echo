//! Run with `cargo run --features frame-metrics --example motion_tour -- <new-directory>`.
//! Append `--file-covers` to use the same six PNGs via file URIs instead of embedded data.
//! Compare `--glass` and `--plain` in two fresh directories for just the idle and scrolling
//! home page with the standard player. Add `visual-tests` for Windows GPU timings.
//! On Windows add `,visual-tests` to the features and append `--audio` for native bridge playback.
//! Use `--audio-focus` instead to exercise focus and DWM cloaking during continuous playback.
//! Use `--audio-open` for the first and repeated player transitions via the shell event queue.
//! Use `--audio-hint` to check first-run hint timing with playback paused.
//! TWILIGHT_GPUI_SOAK_SECONDS extends the resumed phase of `--audio` to at most 3600 s.
//! With the same features, `--hidden-lyrics` measures synchronous layout without activation or audio.
//! Set TWILIGHT_LYRIC_SOAK_SECONDS to also exercise the hidden page with a simulated clock.
fn main() -> anyhow::Result<()> {
    let dir = std::env::args_os()
        .nth(1)
        .filter(|path| !path.is_empty())
        .ok_or_else(|| anyhow::anyhow!("motion_tour requires a new output directory"))?;
    twilight_app::app_controller::run_motion_tour(dir.into())
}
