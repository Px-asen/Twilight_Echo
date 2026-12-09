fn main() -> anyhow::Result<()> {
    let out = std::env::args_os()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("expected evidence directory"))?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_HISTORY_DISCLOSURE", "1");
    }
    // This Windows probe owns a UI thread. The unoptimized full-app fixture also
    // retains multi-step capture state; give it stack space without changing the player.
    std::thread::Builder::new()
        .name("motion-fixture-ui".into())
        .stack_size(16 * 1024 * 1024)
        .spawn(move || twilight_app::app_controller::manual_members_probe::run(out.into()))?
        .join()
        .map_err(|_| anyhow::anyhow!("motion fixture panicked"))?
}
