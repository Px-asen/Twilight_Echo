fn main() -> anyhow::Result<()> {
    let mut a = std::env::args_os().skip(1);
    twilight_app::app_controller::provider_collection_probe::run(
        a.next()
            .ok_or_else(|| anyhow::anyhow!("profile root"))?
            .into(),
        a.next()
            .ok_or_else(|| anyhow::anyhow!("stage"))?
            .to_string_lossy()
            .into(),
        a.next()
            .ok_or_else(|| anyhow::anyhow!("loopback fixture"))?
            .to_string_lossy()
            .into(),
    )
}
