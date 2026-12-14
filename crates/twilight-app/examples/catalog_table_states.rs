fn main() -> anyhow::Result<()> {
    let dir = std::env::args_os()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("expected output directory"))?;
    if std::env::args().nth(2).as_deref() == Some("artist-credits") {
        return twilight_app::app_controller::catalog_table_probe::run_artist_credits(dir.into());
    }
    if std::env::args().nth(2).as_deref() == Some("cover-scroll") {
        // Match the native binary's stack reservation for debug GPUI layout.
        return std::thread::Builder::new()
            .name("cover-scroll-ui".into())
            .stack_size(32 * 1024 * 1024)
            .spawn(move || twilight_app::app_controller::catalog_table_probe::run_cover_scroll(dir.into()))?
            .join()
            .map_err(|_| anyhow::anyhow!("cover scroll UI panicked"))?;
    }
    twilight_app::app_controller::catalog_table_probe::run(dir.into())
}
