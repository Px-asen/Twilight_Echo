#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    let out = std::env::args_os()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("expected output directory"))?;
    // Building the whole application window does not fit the default 1 MiB of a main thread.
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || twilight_app::app_controller::playing_layout_probe::run(out.into()))?
        .join()
        .map_err(|_| anyhow::anyhow!("the probe panicked"))?
}
#[cfg(not(windows))]
fn main() {
    eprintln!("requires Windows desktop capture");
}