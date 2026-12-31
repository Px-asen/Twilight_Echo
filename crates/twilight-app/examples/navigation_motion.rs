fn main() -> anyhow::Result<()> {
    let out = std::env::args_os()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("expected evidence directory"))?;
    if std::env::args_os().nth(2).is_some_and(|arg| arg == "--library") {
        return twilight_app::app_controller::navigation_motion_probe::run_library(out.into());
    }
    twilight_app::app_controller::navigation_motion_probe::run(out.into())
}
