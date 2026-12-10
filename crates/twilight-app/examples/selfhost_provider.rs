fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    twilight_app::app_controller::selfhost_provider_probe::run(
        args.next().unwrap().into(),
        args.next().unwrap().into(),
    )
}
