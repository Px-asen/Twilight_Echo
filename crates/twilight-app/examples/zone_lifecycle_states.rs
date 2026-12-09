fn main() -> anyhow::Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("expected new evidence directory"))?;
    twilight_app::app_controller::zone_lifecycle_probe::run(
        path.into(),
        std::env::args().nth(2).as_deref().unwrap_or(""),
    )
}
