fn main() -> anyhow::Result<()> {
    let out = std::env::args_os()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("expected capture directory"))?;
    twilight_app::app_controller::host_panel_motion_probe::run(out.into())
}
