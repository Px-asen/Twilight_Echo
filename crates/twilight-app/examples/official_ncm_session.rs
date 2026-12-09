fn main() -> anyhow::Result<()> {
    let mut a = std::env::args_os().skip(1);
    twilight_app::app_controller::official_ncm_probe::run(
        a.next()
            .ok_or_else(|| anyhow::anyhow!("fresh evidence folder required"))?
            .into(),
        a.next()
            .ok_or_else(|| anyhow::anyhow!("local fixture address required"))?
            .to_string_lossy()
            .into(),
    )
}
