use super::*;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use twilight_core::{
    CoreError, CoreResult,
    onboarding::{Finish, Flow, Scene},
};
use twilight_pages::dialogs::onboarding::{Action, Model};
#[derive(Default)]
pub(super) struct State {
    pub(super) route_pending: bool,
    session: u64,
    cancel: Option<Arc<AtomicBool>>,
    request: u64,
}
#[derive(Debug, Clone)]
pub enum Reply {
    Devices(u64, u64, Result<Value, String>),
    Tone(u64, u64, Result<bool, String>),
    Applied(u64, u64, Result<(), String>),
    Saved(u64, Finish, Result<(), String>),
    Picture(u64, Result<Option<String>, String>),
}
use super::background_assets::{pref_path,import_picture};
fn live(rt: &TwilightRuntime, tracks: usize, lyrics: bool) -> Value {
    let s = rt.app().settings().snapshot();
    let scan = rt.app().scan_service().snapshot();
    let progress=scan.state.is_active().then(||json!({"phase":if scan.progress.phase==twilight_core::scanner::ScanPhase::Discovering{"enumerating"}else{"processing"},"current":scan.progress.checked_files,"total":scan.progress.total_files}));
    json!({"scanProgress":progress,"theme":s.theme,"uiDensity":s.ui_density,"lightAccentColor":s.light_accent_color,"darkAccentColor":s.dark_accent_color,"appBackground":s.app_background,"imagePath":pref_path(rt,&s.app_background.global.image),"folders":s.library_folders,"tracks":tracks,"lyrics":lyrics,"gain":!matches!(s.audio_processing.volume_normalization,twilight_core::tae::types::ReplayGainMode::Off),"volume":rt.app().playback().snapshot().volume,"device":s.audio_device,"proxyMode":s.proxy_mode,"proxyHost":s.proxy_host,"proxyPort":s.proxy_port,"blurEffect":s.blur_effect,"motionPreference":s.motion_preference,"reducedMotion":reduced_motion()})
}
#[cfg(windows)]
pub(crate) fn reduced_motion() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    let mut on = 1i32;
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut on as *mut i32).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
            && on == 0
    }
}
#[cfg(not(windows))]
pub(crate) fn reduced_motion() -> bool {
    false
}
impl TwilightDesktopApp {
    pub(super) fn open_onboarding(&mut self, cx: &mut Context<Self>) {
        if let Some(model) = self.new_wizard(cx) {
            self.publish_wizard(model, cx);
        }
    }
    /// Starts a fresh setup session. The welcome carries it when it opens for setup; the
    /// standalone wizard is the fallback.
    pub(super) fn new_wizard(&mut self, cx: &mut Context<Self>) -> Option<Model> {
        let rt = self.runtime.clone()?;
        self.set_active_tool(None, cx);
        self.wizard.session += 1;
        let mut flow = Flow::new(&rt.app().settings().snapshot());
        flow.serial = self.wizard.session * 1000000;
        let model = Model {
            flow,
            session: self.wizard.session,
            live: self.wizard_live(&rt, cx),
            playing: false,
            expanded: false,
            busy: false,
            tone: false,
            message: String::new(),
            devices: Value::Null,
            discover: false,
            audio_error: String::new(),
        };
        Some(model)
    }
    fn wizard_live(&self, rt: &TwilightRuntime, cx: &Context<Self>) -> Value {
        let tracks = self
            .local_pages
            .read(cx)
            .library_rows
            .as_ref()
            .map_or(self.local_pages.read(cx).model.tracks.len(), |r| r.total);
        live(rt, tracks, self.desktop_lyrics_win.is_some())
    }
    fn publish_wizard(&mut self, m: Model, cx: &mut Context<Self>) {
        if let Some(view) = self.welcome_setup() {
            view.update(cx, |v, cx| v.set_setup(m, cx));
            cx.notify();
            return;
        }
        self.dialogs_host.update(cx, |d, cx| {
            d.model.active_dialog = Some(DialogKind::OnboardingWizard);
            d.model.onboarding = Some(m);
            cx.notify()
        });
        cx.notify()
    }
    fn current_wizard(&self, cx: &Context<Self>) -> Option<Model> {
        if let Some(view) = self.welcome_setup() {
            return view.read(cx).setup().cloned();
        }
        let d = &self.dialogs_host.read(cx).model;
        if d.active_dialog != Some(DialogKind::OnboardingWizard) {
            return None;
        }
        d.onboarding.clone()
    }
    pub(super) fn observe_wizard(&mut self, cx: &mut Context<Self>) {
        let Some(mut m) = self.current_wizard(cx) else {
            return;
        };
        let Some(rt) = &self.runtime else { return };
        let v = self.wizard_live(rt, cx);
        if m.live != v {
            m.live = v;
            self.publish_wizard(m, cx)
        }
    }
    fn wizard_devices(&mut self, m: &mut Model, rt: Arc<TwilightRuntime>, cx: &mut Context<Self>) {
        m.discover = true;
        let q = self.event_queue.clone();
        let (id, seq) = (m.session, m.flow.serial);
        gpui_tokio::Tokio::spawn(cx, async move {
            let r = tokio::task::spawn_blocking(move || {
                rt.app()
                    .playback()
                    .output_choices(rt.app().settings())
                    .and_then(|v| Ok(serde_json::to_value(v)?))
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(&q, AppEvent::OnboardingResult(Reply::Devices(id, seq, r)))
        })
        .detach()
    }
    pub(super) fn end_wizard_tone(&mut self) {
        if let Some(cancel) = self.wizard.cancel.take() {
            cancel.store(true, Ordering::Release)
        }
    }
    pub(super) fn onboarding_action(
        &mut self,
        seq: u64,
        a: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut m) = self.current_wizard(cx) else {
            return;
        };
        if m.flow.serial != seq || m.busy {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let before = m.flow.scene;
        m.message.clear();
        match a {
            Action::Next => m.flow.next(),
            Action::Back => m.flow.back(),
            Action::Go(s) => m.flow.go(s),
            Action::Pick(k, v) => {
                if k == "audioExclusiveMode" && v == true && m.devices["exclusiveAvailable"] != true
                {
                    m.message = "当前输出后端不支持独占模式".into()
                } else {
                    m.flow.set(&k, v);
                }
            }
            Action::PlayerPage(v) => m.playing = v,
            Action::Expand => m.expanded = !m.expanded,
            Action::Folder => self.dispatch_app_event(AppEvent::AddLibraryFolder, w, cx),
            Action::Remove(path) => {
                self.dispatch_app_event(AppEvent::RemoveLibraryFolder(path), w, cx)
            }
            Action::Close => {
                self.end_wizard_tone();
                self.handle_shell_action(ShellAction::WindowClose, w, cx);
                return;
            }
            Action::Volume(v) => self.set_volume(v, cx),
            Action::Lyrics => {
                let on = self.desktop_lyrics_win.is_none();
                if on {
                    self.open_or_focus_desktop_lyrics(cx)
                } else {
                    self.close_desktop_lyrics(cx)
                }
                if self.desktop_lyrics_win.is_some() == on {
                    if let Err(e) = rt.app().update_settings(|s| {
                        let v = s.desktop_lyrics.get_or_insert_with(|| json!({}));
                        v["enabled"] = json!(on)
                    }) {
                        if on {
                            self.close_desktop_lyrics(cx)
                        } else {
                            self.open_or_focus_desktop_lyrics(cx)
                        }
                        m.message = e.to_string()
                    }
                } else {
                    m.message = "未能切换桌面歌词窗口".into()
                }
            }
            Action::Devices => self.wizard_devices(&mut m, rt.clone(), cx),
            Action::Device(id) => {
                m.busy = true;
                let q = self.event_queue.clone();
                let session = m.session;
                let r = rt.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let res = tokio::task::spawn_blocking(move || {
                        r.app()
                            .playback()
                            .edit_output(r.app().settings(), Some(&id), None)
                    })
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r.map_err(|e| e.to_string()));
                    push_event(
                        &q,
                        AppEvent::OnboardingResult(Reply::Applied(session, seq, res)),
                    )
                })
                .detach()
            }
            Action::Tone => {
                if m.tone {
                    self.end_wizard_tone();
                    m.tone = false
                } else {
                    let cancel = Arc::new(AtomicBool::new(false));
                    self.wizard.cancel = Some(cancel.clone());
                    self.wizard.request += 1;
                    let request = self.wizard.request;
                    let session = m.session;
                    let ex = m.flow.draft["audioExclusiveMode"] == true;
                    m.tone = true;
                    let q = self.event_queue.clone();
                    let r = rt.clone();
                    gpui_tokio::Tokio::spawn(cx, async move {
                        let res = tokio::task::spawn_blocking(move || {
                            r.app()
                                .playback()
                                .audition_output(r.app().settings(), ex, &cancel)
                        })
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r.map_err(|e| e.to_string()));
                        push_event(
                            &q,
                            AppEvent::OnboardingResult(Reply::Tone(session, request, res)),
                        )
                    })
                    .detach()
                }
            }
            Action::Gain => {
                if let Some(n) = rt.app().playback().native() {
                    let base = n.dsp.rack_state();
                    let mut draft = base.clone();
                    draft.processing.volume_normalization = if m.live["gain"] == true {
                        twilight_core::tae::types::ReplayGainMode::Off
                    } else {
                        twilight_core::tae::types::ReplayGainMode::Track
                    };
                    if let Err(e) = rt.app().save_dsp_rack(&base, draft) {
                        m.message = e.to_string()
                    }
                } else {
                    m.message = "音频引擎不可用，响度设置未更改".into()
                }
            }
            Action::Picture => {
                m.busy = true;
                let q = self.event_queue.clone();
                let id = m.session;
                let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("选择背景图片".into()),
                });
                let r = rt.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let res = match picker.await {
                        Ok(Ok(Some(paths))) if !paths.is_empty() => {
                            let path = paths[0].clone();
                            tokio::task::spawn_blocking(move || import_picture(&r, &path))
                                .await
                                .map_err(|e| e.to_string())
                                .and_then(|r| r.map(Some).map_err(|e| e.to_string()))
                        }
                        Ok(Ok(_)) => Ok(None),
                        Ok(Err(e)) => Err(e.to_string()),
                        Err(e) => Err(e.to_string()),
                    };
                    push_event(&q, AppEvent::OnboardingResult(Reply::Picture(id, res)))
                })
                .detach()
            }
            Action::Live(key, v) => {
                if let Err(e) = apply_live(
                    &rt,
                    &key,
                    &v,
                    cx.global::<ActiveThemeState>().system_is_dark,
                ) {
                    m.message = e.to_string()
                } else {
                    if matches!(key.as_str(), "theme" | "accent") {
                        let s = rt.app().settings().snapshot();
                        self.apply_theme_and_menu(
                            self.preset_id,
                            s.theme,
                            self.shell.read(cx).model.menu_open,
                            cx,
                        );
                    }
                    if matches!(key.as_str(), "bg" | "clearPicture" | "uiDensity") {
                        self.sync_shell_chrome(cx);
                        self.refresh_settings_projection();
                    }
                    if key.starts_with("proxy") {
                        let r = rt.clone();
                        gpui_tokio::Tokio::spawn(
                            cx,
                            async move { r.refresh_proxy_preferences().await },
                        )
                        .detach()
                    }
                }
            }
            Action::Finish(explicit) => {
                if explicit
                    .as_deref()
                    .is_some_and(|x| !matches!(x, "local" | "streaming"))
                {
                    return;
                }
                self.end_wizard_tone();
                let old = rt.app().settings().snapshot();
                let f = m.flow.finish(
                    if matches!(
                        old.startup_home_page,
                        twilight_core::settings::StartupHomePage::Streaming
                    ) {
                        "streaming"
                    } else {
                        "local"
                    },
                    explicit.as_deref(),
                );
                let q = self.event_queue.clone();
                let id = m.session;
                let r = rt.clone();
                m.busy = true;
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = f.clone();
                    let save = tokio::task::spawn_blocking(move || commit(&r, &result))
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r.map_err(|e| e.to_string()));
                    push_event(&q, AppEvent::OnboardingResult(Reply::Saved(id, f, save)))
                })
                .detach()
            }
        }
        if m.flow.scene != before {
            m.playing = false;
            m.expanded = false;
            m.tone = false;
            m.discover = false;
            m.message.clear();
            self.end_wizard_tone();
            if m.flow.scene == Scene::Audio {
                self.wizard_devices(&mut m, rt.clone(), cx)
            }
        }
        m.live = self.wizard_live(&rt, cx);
        self.publish_wizard(m, cx)
    }
    pub(super) fn onboarding_result(
        &mut self,
        reply: Reply,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut m) = self.current_wizard(cx) else {
            return;
        };
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        match reply {
            Reply::Devices(id, seq, r) if (id, seq) == (m.session, m.flow.serial) => {
                m.discover = false;
                match r {
                    Ok(v) => {
                        m.audio_error = v["warning"].as_str().unwrap_or("").to_owned();
                        m.devices = v
                    }
                    Err(e) => {
                        m.audio_error = e;
                        m.devices = Value::Null
                    }
                }
            }
            Reply::Applied(id, seq, r) if (id, seq) == (m.session, m.flow.serial) => {
                m.busy = false;
                if let Err(e) = r {
                    m.message = e
                }
                self.wizard_devices(&mut m, rt.clone(), cx)
            }
            Reply::Tone(id, request, r)
                if id == m.session
                    && request == self.wizard.request
                    && m.flow.scene == Scene::Audio =>
            {
                self.wizard.cancel = None;
                m.tone = false;
                m.message = match r {
                    Ok(true) => "试听完成".into(),
                    Ok(false) => String::new(),
                    Err(e) => e,
                }
            }
            Reply::Picture(id, r) if id == m.session => {
                m.busy = false;
                match r {
                    Ok(Some(name)) => {
                        if let Err(e) = apply_live(&rt, "picture", &json!(name), false) {
                            m.message = e.to_string()
                        } else {
                            self.sync_shell_chrome(cx)
                        }
                    }
                    Ok(None) => {}
                    Err(e) => m.message = e,
                }
            }
            Reply::Saved(id, f, r) if id == m.session => {
                m.busy = false;
                if let Err(e) = r {
                    m.message = format!("保存失败，请重试：{e}")
                } else {
                    // The welcome melts away over the page it lands on.
                    if let Some(view) = self.welcome_setup() {
                        view.update(cx, |v, cx| v.depart(cx));
                    } else {
                        self.dialogs_host.update(cx, |d, cx| {
                            d.model.active_dialog = None;
                            d.model.onboarding = None;
                            cx.notify()
                        });
                    }
                    self.refresh_settings_projection();
                    if let Some(prefs) = f.preferences.get("miniPlayer")
                        && let Some(handle) = self.mini_player_win
                    {
                        let _ = handle.update(cx, |mini, _, cx| {
                            if let Some(v) = prefs["alwaysOnTop"].as_bool() {
                                mini.settings.always_on_top = v
                            }
                            if let Some(v) = prefs["showInTaskbar"].as_bool() {
                                mini.settings.show_in_taskbar = v
                            }
                            cx.notify();
                        });
                    }
                    self.navigate_to_page(
                        if f.destination == "streaming" || f.destination == "streaming-login" {
                            "streaming-home"
                        } else {
                            "local-home"
                        },
                        cx,
                    );
                    if f.destination == "streaming-login" {
                        self.navigate_to_page("login", cx)
                    } else if f.market {
                        self.set_active_tool(Some(TitleBarTool::Plugins), cx)
                    } else if f.mini {
                        crate::desktop_session::request(cx, SessionCommand::EnterMiniPlayer);
                    }
                    cx.notify();
                    return;
                }
            }
            _ => return,
        };
        m.live = self.wizard_live(&rt, cx);
        self.publish_wizard(m, cx)
    }
}
fn commit(rt: &TwilightRuntime, f: &Finish) -> CoreResult<()> {
    use twilight_core::tae::types::AutoMixMode;
    let app = rt.app();
    let s = app.settings().snapshot();
    let mix = f.preferences["autoMixMode"]
        .as_str()
        .and_then(|v| serde_json::from_value::<AutoMixMode>(json!(v)).ok())
        .filter(|m| *m != s.auto_mix_mode);
    if let Some(mode) = mix
        && let Some(n) = app.playback().native()
    {
        n.engine.set_automix_mode(mode.as_wire())?;
    }
    if let Some(ex) = f.exclusive {
        app.playback().confirm_exclusive(app.settings(), ex)?;
    }
    let launch = f.preferences["launchAtLogin"]
        .as_bool()
        .filter(|v| *v != s.launch_at_login);
    if let Some(on) = launch {
        twilight_win32::hotkeys::apply_auto_launch(on, None).map_err(CoreError::invalid_arg)?;
    }
    if let Err(e) = app.try_update_settings(|s| f.apply(s)) {
        if launch.is_some() {
            twilight_win32::hotkeys::apply_auto_launch(s.launch_at_login, None)
                .map_err(CoreError::invalid_arg)?;
        }
        if mix.is_some()
            && let Some(n) = app.playback().native()
        {
            let _ = n.engine.set_automix_mode(s.auto_mix_mode.as_wire());
        }
        return Err(e);
    }
    if let Some(on) = f.preferences["ncmListeningSyncEnabled"]
        .as_bool()
        .filter(|v| *v != s.ncm_listening_sync_enabled)
    {
        rt.set_ncm_listening_sync_enabled(on)?;
    }
    Ok(())
}
fn apply_live(rt: &TwilightRuntime, key: &str, value: &Value, system_dark: bool) -> CoreResult<()> {
    rt.app().try_update_settings(|s| {
        let v = value.as_str().unwrap_or("");
        let dark = s.theme == ThemeMode::Dark || s.theme == ThemeMode::System && system_dark;
        match key {
            "theme" => {
                s.theme = match v {
                    "system" => ThemeMode::System,
                    "pureWhite" => ThemeMode::Light,
                    "dark" => ThemeMode::Dark,
                    _ => return Err(CoreError::invalid_arg("未知主题")),
                }
            }
            "accent"
                if matches!(
                    v,
                    "blue" | "violet" | "emerald" | "amber" | "rose" | "slate"
                ) =>
            {
                if dark {
                    s.dark_accent_color = v.into()
                } else {
                    s.light_accent_color = v.into()
                }
                // Portable Core normalizes the legacy accentColor alias to the light accent.
                s.accent_color.clone_from(&s.light_accent_color);
            }
            "uiDensity" => s.ui_density = serde_json::from_value(value.clone())?,
            "motionPreference" => s.motion_preference = serde_json::from_value(value.clone())?,
            "bg" if v.len() == 7
                && v.starts_with('#')
                && v[1..].bytes().all(|b| b.is_ascii_hexdigit()) =>
            {
                s.app_background.global.kind = twilight_theme::AppBackgroundKind::Color;
                if dark {
                    s.app_background.global.dark = v.into()
                } else {
                    s.app_background.global.light = v.into()
                }
                let b = &mut s.app_background.global;
                if b.light != "#f4f4f7" || b.dark != "#17181a" {
                    b.customized = Some(true)
                }
            }
            "picture" => {
                s.app_background.global.image = v.into();
                s.app_background.global.kind = twilight_theme::AppBackgroundKind::Image;
            }
            "clearPicture" => {
                s.app_background.global.kind = twilight_theme::AppBackgroundKind::Color;
                s.app_background.global.image.clear()
            }
            "proxyMode" => s.proxy_mode = serde_json::from_value(value.clone())?,
            "proxyHost" => s.proxy_host = v.trim().into(),
            "proxyPort" => s.proxy_port = v.parse().unwrap_or(0),
            _ => return Err(CoreError::invalid_arg("未知引导设置")),
        };
        Ok(())
    })?;
    Ok(())
}
