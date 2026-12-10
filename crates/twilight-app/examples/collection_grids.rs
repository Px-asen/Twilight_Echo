fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let output = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("expected output directory"))?;
    twilight_app::app_controller::collection_grids_probe::run(
        output.into(),
        args.next().is_some_and(|s| s == "--reopen"),
    )
}
