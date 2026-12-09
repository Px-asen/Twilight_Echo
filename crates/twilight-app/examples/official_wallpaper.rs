fn main() -> anyhow::Result<()> {
    if std::env::var_os("TWILIGHT_PLAYLIST_BRIDGE_PROBE").is_some(){return twilight_app::app_controller::playlist_bridge_probe::run(std::env::args_os().nth(1).ok_or_else(||anyhow::anyhow!("expected new output folder"))?.into())}
    if let Some(phase)=std::env::args().nth(2){return twilight_app::app_controller::wallpaper_probe::pages_phase(std::env::args_os().nth(1).unwrap().into(),phase=="set")}
    twilight_app::app_controller::wallpaper_probe::run(
        std::env::args_os()
            .nth(1)
            .ok_or_else(|| anyhow::anyhow!("expected new output folder"))?
            .into(),
    )
}
