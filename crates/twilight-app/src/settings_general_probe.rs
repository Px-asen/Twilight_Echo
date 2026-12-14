//! Operate the General settings buttons with native Tab/Shift+Tab, Enter and Space.
use super::*;
use twilight_core::settings::{HomePageMode, SettingsStore, TrackActivationMode};
pub(super) async fn run(
    h: WindowHandle<TwilightDesktopApp>,
    rt: &Arc<TwilightRuntime>,
    out: &std::path::Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    click(h, "settings-nav-general", cx)?;
    frame(h, cx).await?;
    super::super::lyrics_settings_probe::anchor(h, "track-activation", cx).await?;
    click(h, "settings-activation-single", cx)?;
    frame(h, cx).await?;
    press(h, "tab", cx)?;
    press(h, "enter", cx)?;
    frame(h, cx).await?;
    let store = rt.app().settings();
    anyhow::ensure!(
        store.snapshot().track_activation_mode == TrackActivationMode::DoubleClick,
        "Tab + Enter did not select double-click"
    );
    press(h, "tab", cx)?;
    press(h, "tab", cx)?;
    press(h, "space", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        store.snapshot().home_page_mode == HomePageMode::Local,
        "Space did not select local home"
    );
    press(h, "shift-tab", cx)?;
    press(h, "enter", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        store.snapshot().home_page_mode == HomePageMode::Auto,
        "Shift+Tab did not return to Auto"
    );
    press(h, "tab", cx)?;
    press(h, "space", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(store.snapshot().home_page_mode == HomePageMode::Local);
    snap(h, "general-modes", out, SettingsSectionKey::General, cx)?;
    let restored =
        SettingsStore::load_or_default(store.file_path(), out.join("readback-cache"))?.snapshot();
    anyhow::ensure!(
        restored.track_activation_mode == TrackActivationMode::DoubleClick
            && restored.home_page_mode == HomePageMode::Local
    );
    // Streaming, launch at login, close policy, then the single welcome tour.
    // Visit launch-at-login without activating it; the real user's OS startup setting is untouched.
    super::super::lyrics_settings_probe::anchor(h, "onboarding", cx).await?;
    for _ in 0..4 {
        press(h, "tab", cx)?;
    }
    frame(h, cx).await?;
    snap(h, "general-actions", out, SettingsSectionKey::General, cx)?;
    press(h, "enter", cx)?;
    frame(h, cx).await?;
    let setup = h.update(cx, |v, w, cx| {
        hidden(w)?;
        anyhow::ensure!(v.welcome_active(), "keyboard did not open the welcome screen");
        let with_setup = v.welcome_setup().is_some_and(|view| view.read(cx).setup().is_some());
        anyhow::ensure!(with_setup, "welcome replay is missing its setup chapters");
        w.render_to_image()?
            .save(out.join("gpui-general-welcome.png"))?;
        Ok::<_, anyhow::Error>(with_setup)
    })??;
    fs::write(
        out.join("general-readback.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"hidden":true,"trackActivationMode":restored.track_activation_mode,"homePageMode":restored.home_page_mode,"welcomeOpened":true,"setup":setup}),
        )?,
    )?;
    Ok(())
}
