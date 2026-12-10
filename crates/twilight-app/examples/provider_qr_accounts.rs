fn main() -> anyhow::Result<()> {
    let mut a = std::env::args().skip(1);
    twilight_app::app_controller::provider_qr_probe::run(
        a.next().unwrap().into(),
        a.next().unwrap(),
        a.next().unwrap(),
    )
}
