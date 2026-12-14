//! Capture the real caption, its hover bubbles, and the Appearance dock in a hidden Windows HWND.
use super::lyrics_settings_probe::{anchor, click, frame, hidden, key};
use super::*;
use gpui::{AsyncApp, PlatformInput, WindowHandle};
use serde_json::json;
use std::path::Path;
type H = WindowHandle<TwilightDesktopApp>;

fn pointer(h: H, id: &str, activate: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |_, w, cx| {
        hidden(w)?;
        let b = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get(id)
            .and_then(|r| r.first())
            .copied()
            .ok_or_else(|| anyhow::anyhow!("no rendered control {id}"))?;
        let pos = gpui::point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.));
        w.dispatch_event(
            PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: pos,
                ..Default::default()
            }),
            cx,
        );
        if activate {
            w.dispatch_event(
                PlatformInput::MouseDown(gpui::MouseDownEvent {
                    position: pos,
                    button: gpui::MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
            w.dispatch_event(
                PlatformInput::MouseUp(gpui::MouseUpEvent {
                    position: pos,
                    button: gpui::MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        }
        Ok::<_, anyhow::Error>(())
    })?
}
async fn shot(h: H, name: &str, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    frame(h, cx).await?;
    h.update(cx,|v,w,cx|{
        hidden(w)?;w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        let model=&v.shell.read(cx).model;
        let locale = model.locale;
        anyhow::ensure!(v.runtime.as_ref().unwrap().app().resolved_locale() == locale, "{name}: shell language mismatch");
        let ui = twilight_ui::ActiveLocaleState::current(cx);
        anyhow::ensure!(ui.code() == locale.tag(), "{name}: GPUI language did not follow the shell");
        anyhow::ensure!(twilight_win32::locale::active_locale().code() == locale.tag(), "{name}: Windows language mismatch");
        let songs = model.pages.iter().find(|p| p.id == "allSongs").unwrap();
        anyhow::ensure!(songs.title == twilight_ui::l(ui, "所有歌曲", "All Songs"));
        anyhow::ensure!(songs.group_title.as_deref() == Some(twilight_ui::l(ui, "音乐库", "Music Library")));
        let host = v.dialogs_host.read(cx);
        anyhow::ensure!(host.palette_context.translator.map(|t| t.locale) == Some(locale));
        anyhow::ensure!(host.palette_pages.iter().any(|p| p.id == "allSongs" && p.title == songs.title));
        let a=&cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
        fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&json!({
            "locale":model.locale,"uiLocale":ui.code(),"menuOpen":model.menu_open,"width":w.viewport_size().width.as_f32(),
            "dock":model.title_center_pills,"settings":v.shared.lock().unwrap().settings_workspace.language_ui,
            "dockBounds":a.iter().filter(|(k,_)|k.starts_with("tb-cpill-")).collect::<std::collections::BTreeMap<_,_>>()
        }))?)?;
        Ok::<_,anyhow::Error>(())
    })?
}
/// Exercise Windows app-command and GPUI XBUTTONUP against one actual HWND.
async fn history(h: H, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    use twilight_win32::taskbar::{TaskbarEvent, TaskbarWindowHook};
    use windows::Win32::{
        Foundation::{LPARAM, WPARAM},
        UI::WindowsAndMessaging::{SendMessageW, WM_APPCOMMAND},
    };
    let (hook, hwnd) = h.update(cx, |v, w, cx| {
        hidden(w)?;
        v.set_active_tool(None, cx);
        v.navigate_page_root("genres", true, cx);
        v.history_back = vec![
            HistoryEntry::Page("albums".into()),
            HistoryEntry::Page("folders".into()),
        ];
        v.history_forward.clear();
        v.sync_shell_chrome(cx);
        let hwnd = crate::capture::extract_window_hwnd(w).unwrap();
        Ok::<_, anyhow::Error>((TaskbarWindowHook::install(hwnd)?, hwnd))
    })??;
    frame(h, cx).await?;
    let command = |code: u16| -> anyhow::Result<_> {
        let ack = unsafe {
            SendMessageW(
                hwnd,
                WM_APPCOMMAND,
                Some(WPARAM(hwnd.0 as usize)),
                Some(LPARAM(i32::from(code | 0x8000).wrapping_shl(16) as isize)),
            )
        };
        anyhow::ensure!(ack.0 == 1, "unhandled Windows browser command");
        hook.events()
            .try_iter()
            .find_map(|e| {
                if let TaskbarEvent::BrowserHistory { forward, at } = e {
                    Some((forward, at))
                } else {
                    None
                }
            })
            .ok_or_else(|| anyhow::anyhow!("no native browser command"))
    };
    // Deliver both Windows forms to the same private HWND. There is no global SendInput.
    let (forward, at) = command(1)?;
    let pos = LPARAM(100 | (70 << 16));
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{WM_MOUSEMOVE, WM_XBUTTONDOWN, WM_XBUTTONUP};
        SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(0)), Some(pos));
        SendMessageW(
            hwnd,
            WM_XBUTTONDOWN,
            Some(WPARAM((1 << 16) | 32)),
            Some(pos),
        );
        SendMessageW(hwnd, WM_XBUTTONUP, Some(WPARAM(1 << 16)), Some(pos));
    }
    let (other, t2) = hook
        .events()
        .try_iter()
        .find_map(|e| {
            if let TaskbarEvent::BrowserHistory { forward, at } = e {
                Some((forward, at))
            } else {
                None
            }
        })
        .ok_or_else(|| anyhow::anyhow!("XBUTTON did not reach the main-window hook"))?;
    h.update(cx, |v, w, cx| {
        v.handle_browser_history(forward, at, w, cx);
        let second = v.handle_browser_history(other, t2, w, cx);
        let shared = v.shared.lock().unwrap();
        anyhow::ensure!(
            !second && shared.active_page_id == "folders",
            "double delivery: page={}, tool={:?}, back={:?}, forward={:?}, dialog={:?}, canBack={}",
            shared.active_page_id,
            shared.active_tool,
            v.history_back,
            v.history_forward,
            v.dialogs_host.read(cx).model.active_dialog,
            v.shell.read(cx).model.can_go_back
        );
        drop(shared);
        v.set_active_tool(Some(TitleBarTool::Settings), cx);
        Ok::<_, anyhow::Error>(())
    })??;
    let (f, t) = command(2)?;
    h.update(cx, |v, w, cx| {
        anyhow::ensure!(
            !v.handle_browser_history(f, t, w, cx)
                && v.shared.lock().unwrap().active_page_id == "folders",
            "forward moved the page behind Settings"
        );
        v.set_active_tool(None, cx);
        Ok::<_, anyhow::Error>(())
    })??;
    let (f, t) = command(2)?;
    h.update(cx, |v, w, cx| {
        anyhow::ensure!(
            v.handle_browser_history(f, t, w, cx)
                && v.shared.lock().unwrap().active_page_id == "genres",
            "forward failed after closing Settings"
        );
        Ok::<_, anyhow::Error>(())
    })??;
    shot(h, "08-browser-forward", out, cx).await?;
    fs::write(
        out.join("browser-history.json"),
        serde_json::to_vec_pretty(
            &json!({"hidden":true,"source":"WM_APPCOMMAND + XBUTTONUP","sequence":["genres","folders","folders","folders","genres"]}),
        )?,
    )?;
    Ok(())
}

pub fn run(out: PathBuf, mode: Option<&str>) -> anyhow::Result<()> {
    let reopen = mode == Some("reopen");
    let history_only = mode == Some("history");
    fs::create_dir_all(&out)?;
    let profile = out.join("profile");
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let rt = TwilightRuntime::new(twilight_core::TwilightRuntimeConfig::isolated(
        profile, None,
    ))?;
    if !reopen {
        rt.app().update_settings(|s| {
            s.theme = ThemeMode::Light;
            s.onboarding_completed = true;
            s.watch_library = false;
            s.smtc_enabled = false;
            s.software_volume = 0.;
            s.online_lyrics_fallback = false;
            s.audio_output = twilight_core::tae::OutputBackend::from_wire("bridge-pcm");
            s.language = twilight_core::LanguagePreference::ZhCn;
        })?;
    }
    let result = Arc::new(Mutex::new(None));
    let finished = result.clone();
    gpui_platform::application().run(move |cx| {
        crate::fonts::register_bundled_fonts(cx).unwrap();
        gpui_tokio::init(cx);
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        SessionContext::new(Some(rt.clone()), None, Default::default()).publish(cx);
        let mut opt = main_window_options(cx);
        opt.show = false;
        opt.focus = false;
        let h = cx
            .open_window_sync(opt, |w, cx| {
                cx.new(|cx| TwilightDesktopApp::new(None, w, cx))
            })
            .unwrap();
        cx.spawn(async move |cx| {
            let run = async {
                let hwnd = h.update(cx, |_, w, _| {
                    hidden(w)?;
                    Ok::<_, anyhow::Error>(
                        crate::capture::extract_window_hwnd(w).unwrap().0 as usize,
                    )
                })??;
                cx.background_executor()
                        .spawn(async move {
                            super::settings_navigation_probe::size_hidden(hwnd, 1280, 800)
                        })
                        .await?;
                h.update(cx, |v, _, cx| {
                    v.refresh_settings_projection();
                    v.set_active_tool(Some(TitleBarTool::Settings), cx);
                    v.shared.lock().unwrap().settings_workspace.active_section =
                        SettingsSectionKey::General;
                })?;
                anchor(h, "language", cx).await?;
                if history_only {
                    history(h, &out, cx).await?;
                } else if reopen {
                    anyhow::ensure!(
                        rt.app().settings().snapshot().language
                            == twilight_core::LanguagePreference::EnUs,
                        "cold boot lost language"
                    );
                    pointer(h, "tb-settings", false, cx)?;
                    cx.background_executor()
                        .timer(Duration::from_millis(900))
                        .await;
                    shot(h, "07-reopen-en", &out, cx).await?;
                    click(h, "settings-language-trigger", cx)?;
                    frame(h, cx).await?;
                    click(h, "settings-language-opt-1", cx)?;
                    frame(h, cx).await?;
                    anyhow::ensure!(rt.app().resolved_locale() == twilight_core::AppLocale::ZhCn);
                    shot(h, "09-back-zh", &out, cx).await?;
                    click(h, "settings-language-trigger", cx)?;
                    frame(h, cx).await?;
                    click(h, "settings-language-opt-2", cx)?;
                    frame(h, cx).await?;
                    anyhow::ensure!(rt.app().resolved_locale() == twilight_core::AppLocale::EnUs);
                } else {
                    pointer(h, "tb-settings", false, cx)?;
                    cx.background_executor()
                        .timer(Duration::from_millis(900))
                        .await;
                    shot(h, "01-zh", &out, cx).await?;
                    click(h, "settings-language-trigger", cx)?;
                    frame(h, cx).await?;
                    click(h, "settings-language-opt-2", cx)?;
                    frame(h, cx).await?;
                    anyhow::ensure!(
                        h.update(cx, |v, _, cx| v.shell.read(cx).model.locale)?
                            == twilight_core::AppLocale::EnUs,
                        "live caption did not switch"
                    );
                    pointer(h, "tb-settings", false, cx)?;
                    cx.background_executor()
                        .timer(Duration::from_millis(900))
                        .await;
                    shot(h, "02-en", &out, cx).await?;
                    h.update(cx, |v, _, cx| {
                        v.dialogs_host.update(cx, |host, _| {
                            host.model.active_dialog = Some(DialogKind::CommandPalette);
                            host.model.command_query = ">".into();
                        });
                        v.refresh_palette(cx);
                        let rows = &v.dialogs_host.read(cx).model.command_palette.rows;
                        anyhow::ensure!(rows.iter().any(|r| r.title == "Open All Songs"));
                        anyhow::ensure!(rows.iter().any(|r| r.title == "Open Zones"));
                        Ok::<_, anyhow::Error>(())
                    })??;
                    shot(h, "02-palette-en", &out, cx).await?;
                    h.update(cx, |v, _, cx| {
                        v.dialogs_host.update(cx, |host, cx| {
                            host.model.active_dialog = None;
                            host.model.command_query.clear();
                            cx.notify();
                        });
                    })?;
                    frame(h, cx).await?;
                    pointer(h, "tb-appearance", true, cx)?;
                    frame(h, cx).await?;
                    shot(h, "03-dock-wide", &out, cx).await?;
                    pointer(h, "tb-cpill-toggle-3d-preview", true, cx)?;
                    frame(h, cx).await?;
                    anyhow::ensure!(
                        h.update(cx, |v, _, _| v
                            .shared
                            .lock()
                            .unwrap()
                            .appearance_workspace
                            .camera
                            .exploded_3d)?,
                        "3D button did not switch"
                    );
                    shot(h, "04-layered", &out, cx).await?;
                    pointer(h, "tb-cpill-reset-preview", true, cx)?;
                    frame(h, cx).await?;
                    anyhow::ensure!(
                        h.update(cx, |v, _, _| v
                            .shared
                            .lock()
                            .unwrap()
                            .appearance_workspace
                            .camera
                            .exploded_3d)?,
                        "reset flattened the layered view"
                    );
                    cx.background_executor()
                        .spawn(async move {
                            super::settings_navigation_probe::size_hidden(hwnd, 1020, 800)
                        })
                        .await?;
                    shot(h, "05-dock-compact", &out, cx).await?;
                    // Secondary pages expose Back, not the primary navigation menu.
                    h.update(cx, |v, _, cx| {
                        v.set_active_tool(None, cx);
                        v.navigate_page_root("genres", true, cx);
                        v.sync_shell_chrome(cx);
                    })?;
                    frame(h, cx).await?;
                    pointer(h, "tb-menu", true, cx)?;
                    frame(h, cx).await?;
                    let before = h.update(cx, |v, _, cx| v.shell.read(cx).model.menu_open)?;
                    key(h, "space", cx)?;
                    frame(h, cx).await?;
                    anyhow::ensure!(
                        h.update(cx, |v, _, cx| v.shell.read(cx).model.menu_open)? != before,
                        "Space did not activate the focused menu once"
                    );
                    shot(h, "06-keyboard", &out, cx).await?;
                    history(h, &out, cx).await?;
                }
                h.update(cx, |_, w, _| w.remove_window())?;
                Ok::<_, anyhow::Error>(())
            }
            .await;
            *finished.lock().unwrap() = Some(run);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("window probe did not finish"))?
}
