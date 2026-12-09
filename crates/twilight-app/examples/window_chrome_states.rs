fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    twilight_app::app_controller::chrome_probe::run(
        args.next()
            .ok_or_else(|| anyhow::anyhow!("expected isolated output directory"))?
            .into(),
        args.next().as_deref().and_then(|v| v.to_str()),
    )
}
