fn main() -> anyhow::Result<()> {
    let out = std::env::args_os()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("expected output directory"))?;
    twilight_app::app_controller::task_archive_loudness_probe::run(out.into())
}
