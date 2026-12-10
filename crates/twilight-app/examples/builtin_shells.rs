fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let out = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("expected evidence directory"))?;
    let id = args
        .next()
        .and_then(|s| s.into_string().ok())
        .ok_or_else(|| anyhow::anyhow!("expected built-in preset id"))?;
    twilight_app::app_controller::builtins_probe::run(
        out.into(),
        &id,
        args.next().is_some_and(|s| s == "--restart"),
    )
}
