fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    twilight_app::app_controller::rhine_services_probe::run(
        args.next()
            .ok_or_else(|| anyhow::anyhow!("expected installed Rhine package"))?
            .into(),
        args.next()
            .ok_or_else(|| anyhow::anyhow!("expected new evidence directory"))?
            .into(),
    )
}
