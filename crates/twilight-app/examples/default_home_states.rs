fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let out = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("expected output directory"))?;
    let stage = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("expected empty-local, empty-auto or library"))?;
    twilight_app::app_controller::default_home_probe::run(out.into(), &stage)
}
