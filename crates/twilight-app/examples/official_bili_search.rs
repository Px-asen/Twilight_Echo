fn main() -> anyhow::Result<()> {
    let out = std::env::args_os()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("new output directory required"))?;
    twilight_app::app_controller::official_bili_probe::run(
        out.into(),
        std::env::args().nth(2).unwrap_or_else(|| "bili".into()),
    )
}
