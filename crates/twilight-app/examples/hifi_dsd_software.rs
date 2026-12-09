fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    twilight_app::app_controller::hifi_dsd_software_probe::run(
        args.next().expect("synthetic media folder").into(),
        args.next().expect("new capture folder").into(),
        args.next().as_deref() == Some("--reopen"),
    )
}
