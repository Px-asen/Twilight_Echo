fn main() -> anyhow::Result<()> {
    let output = std::env::args_os()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("expected a new evidence directory"))?;
    twilight_app::hifi_profiles::probe::run(output.into())
}
