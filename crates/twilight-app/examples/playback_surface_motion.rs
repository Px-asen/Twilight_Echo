fn main() -> anyhow::Result<()> {
    let out = std::env::args_os()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("expected evidence directory"))?;
    twilight_app::app_controller::playback_surface_probe::run(out.into())
}
