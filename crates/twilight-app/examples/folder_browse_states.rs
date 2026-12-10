fn main() -> anyhow::Result<()> {
    let output = std::env::args_os()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("expected output directory"))?;
    twilight_app::app_controller::folder_browse_probe::run(std::path::PathBuf::from(output))
}
