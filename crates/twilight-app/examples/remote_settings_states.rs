fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let output = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("expected new evidence directory"))?;
    twilight_app::app_controller::remote_settings_probe::run(
        output.into(),
        args.next().is_some_and(|s| s == "--busy-only"),
    )
}
