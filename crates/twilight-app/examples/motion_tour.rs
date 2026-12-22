//! Run with `cargo run --features frame-metrics --example motion_tour -- <new-directory>`.
fn main() -> anyhow::Result<()> {
    let dir = std::env::args_os()
        .nth(1)
        .filter(|path| !path.is_empty())
        .ok_or_else(|| anyhow::anyhow!("motion_tour requires a new output directory"))?;
    twilight_app::app_controller::run_motion_tour(dir.into())
}
