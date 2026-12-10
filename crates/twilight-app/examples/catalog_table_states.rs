fn main() -> anyhow::Result<()> {
    let dir = std::env::args_os()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("expected output directory"))?;
    if std::env::args().nth(2).as_deref() == Some("artist-credits") {
        return twilight_app::app_controller::catalog_table_probe::run_artist_credits(dir.into());
    }
    twilight_app::app_controller::catalog_table_probe::run(dir.into())
}
