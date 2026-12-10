//! Operate the live shortcuts form without registering system-wide keys.
//! The component and settings store are production objects; only the profile and HWND are isolated.
#[path = "settings_switch_probe.rs"]
mod switches;
use super::*;
use gpui::{prelude::*, *};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
type H = WindowHandle<TwilightDesktopApp>;

fn audit(h: H, c: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(c, |app, w, cx| {
        let win = crate::capture::extract_window_hwnd(w).unwrap();
        use windows::Win32::{Foundation::RECT, UI::WindowsAndMessaging::*};
        let mut rect = RECT::default();
        unsafe {
            GetWindowRect(win, &mut rect)?;
            anyhow::ensure!(
                IsWindowVisible(win).as_bool() && GetForegroundWindow() != win && rect.right < 0
            );
        }
        let observed = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let raw = observed
            .values
            .get("hotkey-recorder")
            .ok_or_else(|| anyhow::anyhow!("shortcut form not rendered"))?;
        let mut state: Value = serde_json::from_str(raw)?;
        let set = app.runtime.as_ref().unwrap().app().settings().snapshot();
        state["bindings"] = serde_json::to_value(set.global_shortcut_bindings)?;
        state["palette"] = json!(
            app.dialogs_host.read(cx).model.active_dialog == Some(DialogKind::CommandPalette)
        );
        state["rects"] = json!(
            observed
                .elements
                .iter()
                .filter(|(k, _)| k.starts_with("hotkey-") || k.ends_with("hk-reset-all"))
                .collect::<std::collections::BTreeMap<_, _>>()
        );
        state["osGlobalKeys"] = json!(set.global_shortcuts);
        Ok::<_, anyhow::Error>(state)
    })?
}
fn draw(h: H, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    })?;
    Ok(())
}
async fn settle(h: H, c: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..3 {
        c.background_executor()
            .timer(Duration::from_millis(45))
            .await;
        draw(h, c)?;
    }
    Ok(())
}
fn click(h: H, id: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        let list = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get(id)
            .ok_or_else(|| anyhow::anyhow!("no button {id}"))?;
        let b = list
            .first()
            .ok_or_else(|| anyhow::anyhow!("empty button {id}"))?;
        let at = point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.));
        anyhow::ensure!(
            at.y > px(0.) && at.y < w.viewport_size().height,
            "{id} is not in the viewport {b:?}"
        );
        for e in [
            PlatformInput::MouseMove(MouseMoveEvent {
                position: at,
                ..Default::default()
            }),
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: at,
                click_count: 1,
                ..Default::default()
            }),
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: at,
                click_count: 1,
                ..Default::default()
            }),
        ] {
            w.dispatch_event(e, cx);
        }
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn stroke(h: H, name: &'static str, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        let k = Keystroke::parse(name)?;
        w.dispatch_event(
            PlatformInput::KeyDown(KeyDownEvent {
                keystroke: k.clone(),
                is_held: false,
                prefer_character_input: false,
            }),
            cx,
        );
        w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke: k }), cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn photo(h: H, c: &mut AsyncApp, out: &Path, name: &str) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, _| {
        w.render_to_image()?
            .save(out.join(format!("{name}.png")))
            .map_err(anyhow::Error::from)
    })??;
    Ok(())
}
async fn jump(h: H, id: &str, c: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(c, |v, _, cx| {
        let mut s = v.shared.lock().unwrap();
        s.settings_workspace.active_anchor = Some(id.into());
        s.settings_workspace.anchor_revision += 1;
        cx.notify();
    })?;
    settle(h, c).await
}

async fn exercise(
    h: H,
    rt: &Arc<TwilightRuntime>,
    c: &mut AsyncApp,
    out: &Path,
) -> anyhow::Result<()> {
    let mut series = vec![];
    macro_rules! observe{($n:expr)=>{{settle(h,c).await?;let x=audit(h,c)?;series.push(json!({"name":$n,"state":x}));fs::write(out.join("sequence.json"),serde_json::to_vec_pretty(&series)?)?;x}};}
    macro_rules! expect {
        ($n:expr,$key:expr,$val:expr) => {{
            let x = observe!($n);
            anyhow::ensure!(
                x[$key] == $val,
                "{}: {} = {} instead of {}",
                $n,
                $key,
                x[$key],
                $val
            );
            x
        }};
    }
    jump(h, "shortcut-details", c).await?;
    let s = observe!("initial");
    if s["open"] != true {
        click(h, "hotkey-details-trigger", c)?;
        let start = std::time::Instant::now();
        let mut frames = Vec::new();
        for _ in 0..16 {
            draw(h, c)?;
            let turn = c
                .update(|cx| {
                    cx.global::<twilight_ui::audit::NativeUiAudit>()
                        .values
                        .get("hotkey-chevron-turn")
                        .and_then(|value| value.parse::<f32>().ok())
                })
                .ok_or_else(|| anyhow::anyhow!("chevron was not painted"))?;
            frames.push((start.elapsed().as_millis(), turn));
            if turn >= 1. {
                break;
            }
            c.background_executor()
                .timer(Duration::from_millis(12))
                .await;
        }
        fs::write(
            out.join("disclosure-turn.json"),
            serde_json::to_vec_pretty(&frames)?,
        )?;
        anyhow::ensure!(
            frames.iter().any(|(_, value)| *value > 0. && *value < 1.)
                && frames.last().is_some_and(|(_, value)| *value >= 1.),
            "disclosure did not paint its intermediate and terminal angles: {frames:?}"
        );
        expect!("opened", "open", true);
    }
    jump(h, "shortcut-bindings", c).await?;
    click(h, "hotkey-recorder-volumeUp", c)?;
    expect!("pointer", "recording", "volumeUp");
    stroke(h, "ctrl-k", c)?;
    let x = expect!("reserved", "conflict", "volumeUp");
    anyhow::ensure!(
        x["recording"] == "volumeUp"
            && x["palette"] == false
            && x["bindings"]["volumeUp"] == "CommandOrControl+Alt+Up"
    );
    photo(h, c, out, "reserved")?;
    stroke(h, "ctrl-alt-down", c)?;
    let x = expect!("duplicate", "conflict", "volumeUp");
    anyhow::ensure!(
        x["note"].as_str().is_some_and(|s| s.contains("音量"))
            && x["bindings"]["volumeUp"] == "CommandOrControl+Alt+Up"
    );
    stroke(h, "ctrl-g", c)?;
    let x = expect!("corrected", "recording", "volumeUp");
    anyhow::ensure!(x["conflict"].is_null() && x["bindings"]["volumeUp"] == "CommandOrControl+G");
    let stamp = fs::metadata(rt.app().settings().file_path())?.modified()?;
    stroke(h, "ctrl-g", c)?;
    expect!("unchanged", "recording", "volumeUp");
    anyhow::ensure!(
        stamp == fs::metadata(rt.app().settings().file_path())?.modified()?,
        "same chord rewrote preferences"
    );
    stroke(h, "ctrl-h", c)?;
    let x = expect!("second-edit", "recording", "volumeUp");
    anyhow::ensure!(x["bindings"]["volumeUp"] == "CommandOrControl+H");
    stroke(h, "tab", c)?;
    let x = observe!("tab-toggle");
    anyhow::ensure!(x["recording"].is_null());
    stroke(h, "tab", c)?;
    expect!("next-recorder", "recording", "volumeDown");
    stroke(h, "f8", c)?;
    let x = expect!("function-key", "recording", "volumeDown");
    anyhow::ensure!(x["bindings"]["volumeDown"] == "F8");
    let restored = twilight_core::settings::SettingsStore::load_or_default(
        rt.app().settings().file_path(),
        out.join("readback-cache"),
    )?
    .snapshot();
    anyhow::ensure!(
        restored.global_shortcut_bindings.volume_up == "CommandOrControl+H"
            && restored.global_shortcut_bindings.volume_down == "F8"
            && !restored.global_shortcuts
    );
    stroke(h, "escape", c)?;
    let x = observe!("escape");
    anyhow::ensure!(x["recording"].is_null() && x["focus"].is_null());
    click(h, "hotkey-recorder-volumeDown", c)?;
    expect!("pointer-again", "recording", "volumeDown");
    stroke(h, "shift-tab", c)?;
    let x = observe!("focus-revert");
    anyhow::ensure!(x["recording"].is_null());
    stroke(h, "enter", c)?;
    let x = observe!("reverted-one");
    anyhow::ensure!(
        x["bindings"]["volumeDown"] == "CommandOrControl+Alt+Down"
            && x["bindings"]["volumeUp"] == "CommandOrControl+H"
    );
    jump(h, "shortcut-bindings", c).await?;
    click(h, "settings-workspace-hk-reset-all", c)?;
    let x = observe!("reset-all");
    anyhow::ensure!(
        x["bindings"]["volumeUp"] == "CommandOrControl+Alt+Up" && x["osGlobalKeys"] == false
    );
    photo(h, c, out, "defaults")?;
    fs::write(
        out.join("result.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"sameFocusCanRetry":true,"keyboardFocusStartsRecording":true,"resetSingleAndAll":true,"unchangedDidNotWrite":true,"persistent":true,"globalRegistrationDisabled":true,"sequence":series}),
        )?,
    )?;
    Ok(())
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    run_mode(out, false)
}
pub fn run_switch(out: PathBuf) -> anyhow::Result<()> {
    run_mode(out, true)
}
fn run_mode(out: PathBuf, switch: bool) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let profile = out.join("profile");
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
    }
    let result = Arc::new(Mutex::new(None));
    let done = result.clone();
    gpui_platform::application().run(move |cx| {
        crate::fonts::register_bundled_fonts(cx).unwrap();
        gpui_tokio::init(cx);
        cx.set_quit_mode(QuitMode::Explicit);
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        cx.spawn(async move |c| {
            let res = async {
                let rt = TwilightRuntime::new(twilight_core::TwilightRuntimeConfig::isolated(
                    profile, None,
                ))?;
                rt.app().update_settings(|s| {
                    s.theme = twilight_theme::ThemeMode::Light;
                    s.motion_preference = twilight_core::MotionPreference::Full;
                    s.onboarding_completed = true;
                    s.watch_library = false;
                    s.global_shortcuts = false;
                    s.smtc_enabled = false;
                })?;
                let h = c.update(|cx| {
                    let mut opt = main_window_options(cx);
                    opt.show = false;
                    opt.focus = false;
                    cx.open_window_sync(opt, |w, cx| {
                        cx.new(|cx| {
                            let mut v = TwilightDesktopApp::new(None, w, cx);
                            v.runtime = Some(rt.clone());
                            v.refresh_settings_projection();
                            v.apply_theme_and_menu(
                                twilight_theme::BuiltInThemePresetId::TwilightEchoDefault,
                                twilight_theme::ThemeMode::Light,
                                false,
                                cx,
                            );
                            v.set_active_tool(Some(TitleBarTool::Settings), cx);
                            v.shared.lock().unwrap().settings_workspace.active_section =
                                SettingsSectionKey::Hotkeys;
                            v
                        })
                    })
                })?;
                h.update(c, |_, w, _| {
                    crate::capture::present_motion_fixture(w, 1264., 727.)
                })??;
                super::navigation_motion_probe::resize(h, 1264., 727., c).await?;
                settle(h, c).await?;
                let result = if switch {
                    switches::run(h, &rt, c, &out).await
                } else {
                    exercise(h, &rt, c, &out).await
                };
                if let Err(e) = &result {
                    let _ = photo(h, c, &out, "failure");
                    let _ = fs::write(out.join("failure.txt"), format!("{e}"));
                }
                c.update_window(h.into(), |_, w, _| w.remove_window())?;
                result
            }
            .await;
            *done.lock().unwrap() = Some(res);
            c.update(|cx| cx.quit());
        })
        .detach();
    });
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("shortcut fixture interrupted"))?
}
