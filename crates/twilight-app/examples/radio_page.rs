fn main() -> anyhow::Result<()> {
    twilight_app::app_controller::radio_page_probe::run(
        std::env::args_os()
            .nth(1)
            .ok_or_else(|| anyhow::anyhow!("expected new evidence folder"))?
            .into(),
    )
}
