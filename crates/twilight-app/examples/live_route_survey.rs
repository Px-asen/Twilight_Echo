fn main() -> anyhow::Result<()> {
    use twilight_app::app_controller::live_route_probe;
    let mut args = std::env::args_os().skip(1);
    let out = args.next().ok_or_else(|| anyhow::anyhow!("expected output directory"))?.into();
    if args.next().is_some_and(|arg| arg == "--nova-layouts") {
        live_route_probe::run_nova_layouts(out)
    } else {
        live_route_probe::run(out)
    }
}
