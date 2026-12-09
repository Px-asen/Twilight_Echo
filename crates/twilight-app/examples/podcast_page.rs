fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let first = args.next().ok_or_else(|| anyhow::anyhow!("expected [--progress] new evidence folder"))?;
    if first == "--progress" {
        twilight_app::app_controller::podcast_page_probe::run_progress(
            args.next().ok_or_else(|| anyhow::anyhow!("expected new evidence folder"))?.into())
    } else {
        twilight_app::app_controller::podcast_page_probe::run(first.into())
    }
}
