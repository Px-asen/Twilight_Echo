fn main() -> anyhow::Result<()> {
    let out = std::env::args_os()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("expected output directory"))?;
    if std::env::args().nth(2).as_deref() == Some("--eq"){return twilight_app::app_controller::playback_settings_probe::run_eq(out.into());}
    if std::env::args().nth(2).as_deref() == Some("--dsp") {
        return twilight_app::app_controller::playback_settings_probe::run_dsp(out.into());
    }
    twilight_app::app_controller::playback_settings_probe::run_selected(
        std::path::PathBuf::from(out),
        std::env::args().nth(2).as_deref() == Some("--recovery"),
    )
}
