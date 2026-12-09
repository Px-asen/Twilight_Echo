fn main() -> anyhow::Result<()> {
    let dir = std::env::args_os()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("expected output directory"))?;
    twilight_app::app_controller::catalog_table_probe::run_removal(dir.into())
}
