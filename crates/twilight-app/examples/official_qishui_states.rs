fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let Some(package) = args.next() else {
        anyhow::bail!("expected fixed Qishui package directory and fresh output")
    };
    let Some(out) = args.next() else {
        anyhow::bail!("expected fresh output")
    };
    let run = match args.next().and_then(|s| s.into_string().ok()).as_deref() {
        None => twilight_app::app_controller::official_qishui_probe::run,
        Some("qr") => twilight_app::app_controller::official_qishui_probe::probe_native_qr,
        _ => anyhow::bail!("expected optional mode qr"),
    };
    run(
        std::path::PathBuf::from(package),
        std::path::PathBuf::from(out),
    )
}
