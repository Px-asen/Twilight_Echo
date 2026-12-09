fn main() -> anyhow::Result<()> {
    let a = std::env::args().skip(1).collect::<Vec<_>>();
    anyhow::ensure!(a.len() == 3, "phase, shared output, fixture port");
    twilight_app::app_controller::nas_workflow_probe::run(&a[0], a[1].clone().into(), a[2].parse()?)
}
