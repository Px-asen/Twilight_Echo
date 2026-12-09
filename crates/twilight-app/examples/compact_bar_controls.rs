fn main() -> anyhow::Result<()> {
    // Match the renderer fixture. This sets only the isolated example's presentation clock.
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_VISUAL_DATE", "2026-11-25T14:30:00+08:00");
        std::env::set_var("TWILIGHT_GPUI_VISUAL_FRAME_SECONDS", "0");
    }
    let mut args = std::env::args_os().skip(1);
    let output = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("expected output and original available.json"))?;
    let reference = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("expected original available.json"))?;
    twilight_app::app_controller::compact_bar_probe::run(output.into(), reference.into())
}
