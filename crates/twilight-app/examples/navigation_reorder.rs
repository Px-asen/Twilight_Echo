fn main() -> anyhow::Result<()> {
    twilight_app::app_controller::navigation_motion_probe::run_reorder(
        std::env::args_os()
            .nth(1)
            .ok_or_else(|| anyhow::anyhow!("expected evidence directory"))?
            .into(),
    )
}
