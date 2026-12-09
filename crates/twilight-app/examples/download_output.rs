fn main() -> anyhow::Result<()> {
    let a: Vec<_> = std::env::args_os()
        .skip(1)
        .map(std::path::PathBuf::from)
        .collect();
    anyhow::ensure!(
        a.len() == 2,
        "expected fixture package and fresh output directory"
    );
    twilight_app::app_controller::download_output_probe::run(a[0].clone(), a[1].clone())
}
