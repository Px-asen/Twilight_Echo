//! Render and operate the real shell's settings navigation without activating a window.
use super::lyrics_settings_probe::{click, frame, hidden, key};
use super::*;
use gpui::{AsyncApp, WindowHandle};
use image::GenericImageView as _;
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowRect, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetWindowPos,
};

/// Resize an already hidden test HWND from a background thread; never activate or reorder it.
pub fn size_hidden(raw: usize, width: i32, height: i32) -> anyhow::Result<()> {
    let hwnd = windows::Win32::Foundation::HWND(raw as *mut _);
    let (mut client, mut outer) = (RECT::default(), RECT::default());
    unsafe {
        use windows::Win32::UI::HiDpi::{
            GetWindowDpiAwarenessContext, SetThreadDpiAwarenessContext,
        };
        let previous = SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(hwnd));
        let result = (|| -> anyhow::Result<()> {
            GetClientRect(hwnd, &mut client)?;
            GetWindowRect(hwnd, &mut outer)?;
            SetWindowPos(
                hwnd,
                None,
                0,
                0,
                width + (outer.right - outer.left) - (client.right - client.left),
                height + (outer.bottom - outer.top) - (client.bottom - client.top),
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOZORDER,
            )?;
            Ok(())
        })();
        SetThreadDpiAwarenessContext(previous);
        result
    }
}
// Native buttons activate on release, unlike arrow-key navigation which runs on keydown.
fn press(
    h: WindowHandle<TwilightDesktopApp>,
    key: &'static str,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let k = gpui::Keystroke::parse(key)?;
        w.dispatch_event(
            gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                keystroke: k.clone(),
                is_held: false,
                prefer_character_input: false,
            }),
            cx,
        );
        w.dispatch_event(
            gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke: k }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn snap(
    h: WindowHandle<TwilightDesktopApp>,
    label: &str,
    dir: &std::path::Path,
    expected: SettingsSectionKey,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    h.update(cx,|v,w,cx|{
        hidden(w)?;
        let section=v.shared.lock().unwrap().settings_workspace.active_section;
        anyhow::ensure!(section==expected,"{label}: expected {expected:?}, got {section:?}");
        let image=w.render_to_image()?;
        image.save(dir.join(format!("gpui-{label}.png")))?;
        let marks=&cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
        let nav=marks["settings-navigation"][0]; let content=marks["settings-content"][0];
        let screen=w.viewport_size();
        let evidence=serde_json::json!({"name":label,"hidden":true,"section":section,"viewport":[screen.width.as_f32(),screen.height.as_f32()],"nav":nav,"content":content,"active":marks.get(&format!("settings-nav-{}",section.info().id_str)).and_then(|children|children.last()),"select":marks.get("settings-category-trigger")});
        fs::write(dir.join(format!("native-{label}.json")),serde_json::to_vec_pretty(&evidence)?)?;
        Ok::<_,anyhow::Error>(())
    })?
}
async fn device_cards(
    h: WindowHandle<TwilightDesktopApp>,
    out: &std::path::Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    use super::lyrics_settings_probe::anchor;
    let fixtures: Vec<twilight_core::tae::AudioDeviceOption> =
        serde_json::from_str(include_str!("../tests/fixtures/device_cards.json"))?;
    let cards: Vec<_> = fixtures
        .iter()
        .map(crate::playback_settings::device_card_model)
        .collect::<serde_json::Result<_>>()?;
    // Advertisements only. No enumerated hardware is opened or selected by this fixture.
    h.update(cx, |v, _, cx| {
        let mut s = v.shared.lock().unwrap();
        let page = &mut s.settings_workspace;
        page.active_section = SettingsSectionKey::Playback;
        page.playback.devices = cards.clone();
        page.playback.device = "auto".into();
        page.playback.backend = "wasapi".into();
        page.playback.advanced = true;
        page.playback.devices_open = true;
        cx.notify();
    })?;
    frame(h, cx).await?;
    anchor(h, "audio-output-device-panel", cx).await?;
    h.update(cx,|_,w,cx|{
        hidden(w)?;
        let frame=w.render_to_image()?;
        let b=cx.global::<twilight_ui::audit::NativeUiAudit>().elements["settings-target-audio-output-device-panel"][0];
        // Target includes the panel margins; retain the entire untouched window alongside the detail.
        let (x,y,width,height)=(b[0].round() as u32,(b[1]+16.).round() as u32,b[2].round() as u32,(b[3]-48.).round() as u32);
        anyhow::ensure!(width>0 && height>0 && x+width<=frame.width() && y+height<=frame.height(),"device panel outside window: {b:?}");
        frame.save(out.join("gpui-device-panel-full.png"))?;
        image::imageops::crop_imm(&frame,x,y,width,height).to_image().save(out.join("gpui-device-panel.png"))?;
        fs::write(out.join("device-panel.json"),serde_json::to_vec_pretty(&serde_json::json!({"hidden":true,"panel":b,"devices":cards}))?)?;
        Ok::<_,anyhow::Error>(())
    })??;
    click(h, "settings-output-devices", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        !h.update(cx, |v, _, _| v
            .shared
            .lock()
            .unwrap()
            .settings_workspace
            .playback
            .devices_open)?,
        "device list did not close"
    );
    press(h, "space", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, _| v
            .shared
            .lock()
            .unwrap()
            .settings_workspace
            .playback
            .devices_open)?,
        "device list did not reopen from keyboard"
    );
    click(h, "settings-device-usb:dac", cx)?;
    frame(h, cx).await?;
    let rejected = h.update(cx, |v, _, _| {
        let app = v.runtime.as_ref().unwrap().app();
        anyhow::ensure!(
            app.playback().native().is_none(),
            "fixture unexpectedly attached an output"
        );
        let state = v.shared.lock().unwrap();
        let model = &state.settings_workspace.playback;
        anyhow::ensure!(
            !model.pending && !model.error.is_empty() && model.device == "auto",
            "unavailable output was silently accepted: {}",
            model.error
        );
        anyhow::ensure!(
            app.settings().snapshot().audio_device != "usb:dac",
            "failed selection persisted"
        );
        Ok::<_, anyhow::Error>(model.error.clone())
    })??;
    fs::write(
        out.join("device-action.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"disclosureMouse":true,"disclosureKeyboard":true,"requested":"usb:dac","failedSelection":rejected,"selectionAfter":"auto","hardwareOpened":false}),
        )?,
    )?;
    Ok(())
}
async fn about(
    h: WindowHandle<TwilightDesktopApp>,
    out: &std::path::Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    use super::lyrics_settings_probe::anchor;
    anchor(h, "project-support", cx).await?;
    click(h, "settings-updates-sponsor-list-btn", cx)?;
    frame(h, cx).await?;
    let focus = h.update(cx, |_, w, cx| {
        w.focused(cx)
            .ok_or_else(|| anyhow::anyhow!("dialog did not acquire focus"))
    })??;
    key(h, "tab", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |_, w, _| focus.is_focused(w))?,
        "Tab escaped the sponsor list"
    );
    snap(h, "desktop-sponsors", out, SettingsSectionKey::Updates, cx)?;
    key(h, "escape", cx)?;
    h.update(cx, |_, _, cx| {
        cx.update_global::<twilight_ui::audit::NativeUiAudit, _>(|a, _| {
            a.elements.remove("about-open-dialog");
        })
    })?;
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |_, w, cx| !focus.is_focused(w)
            && !cx
                .global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .contains_key("about-open-dialog"))?,
        "Escape did not dismiss sponsor list"
    );
    // Enter must reopen the very dialog whose trigger regained focus.
    press(h, "enter", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |_, _, cx| cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .contains_key("about-open-dialog"))?,
        "focus did not return to the sponsor list button"
    );
    key(h, "escape", cx)?;
    frame(h, cx).await?;
    for (anchor_id, button, scene) in [
        (
            "project-support",
            "settings-updates-sponsor-btn",
            "desktop-sponsor-options",
        ),
        ("project-links", "settings-updates-qq-btn", "desktop-qq"),
    ] {
        anchor(h, anchor_id, cx).await?;
        click(h, button, cx)?;
        frame(h, cx).await?;
        // The large bundled images decode asynchronously. Require their actual
        // coloured artwork in the GPU frame, not an empty layout of the right size.
        let mut visible = false;
        for _ in 0..24 {
            visible = h.update(cx, |_, w, _| {
                let image = w.render_to_image()?;
                let (x, y, dx, dy) = if scene == "desktop-qq" {
                    (450, 155, 335, 515)
                } else {
                    (305, 360, 290, 315)
                };
                let ink = image::imageops::crop_imm(&image, x, y, dx, dy)
                    .pixels()
                    .filter(|(_, _, p)| p[2] > 175 && p[1] > 65 && p[2].saturating_sub(p[0]) > 50)
                    .take(2200)
                    .count();
                Ok::<_, anyhow::Error>(ink >= 2200)
            })??;
            if visible {
                break;
            }
            frame(h, cx).await?;
        }
        anyhow::ensure!(visible, "The packaged artwork did not render in {scene}");
        snap(h, scene, out, SettingsSectionKey::Updates, cx)?;
        key(h, "escape", cx)?;
        frame(h, cx).await?;
    }
    // Drive the session snapshot used by periodic projection, not one transient view frame.
    cx.update(|cx| {
        crate::desktop_session::SessionContext::new(None, None, crate::portable::update_status())
            .publish(cx)
    });
    h.update(cx, |v, _, cx| {
        let mut s = v.shared.lock().unwrap();
        s.settings_workspace.active_anchor = None;
        s.settings_workspace.anchor_revision += 1;
        cx.notify();
    })?;
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v
            .shared
            .lock()
            .unwrap()
            .settings_workspace
            .updates
            .manual_update_instructions
            .is_some()
            && cx
                .global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .contains_key("updates-portable-release"))?,
        "portable release action not rendered"
    );
    snap(h, "desktop-portable", out, SettingsSectionKey::Updates, cx)?;
    cx.update(|cx| cx.remove_global::<crate::desktop_session::SessionContext>());
    Ok(())
}
#[path = "settings_search_capture.rs"]
mod search_capture;
#[path="settings_general_probe.rs"] mod general_capture;
pub fn run(out: PathBuf) -> anyhow::Result<()> { run_mode(out, false) }
pub fn run_search(out: PathBuf) -> anyhow::Result<()> { run_mode(out, true) }
fn run_mode(out: PathBuf, search_only: bool) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", out.join("profile"));
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let result = Arc::new(Mutex::new(None));
    let finished = result.clone();
    gpui_platform::application().run(move |cx| {
        crate::fonts::register_bundled_fonts(cx).expect("fonts");
        gpui_tokio::init(cx);
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        cx.spawn(async move |cx| {
            let run = async {
                let rt = TwilightRuntime::new(twilight_core::TwilightRuntimeConfig::isolated(
                    out.join("profile"),
                    None,
                ))?;
                rt.app().update_settings(|s| {
                    s.theme = twilight_theme::ThemeMode::Dark;
                    s.onboarding_completed = true;
                    s.watch_library = false;
                    s.smtc_enabled = false;
                })?;
                for (name, width, height) in [
                    ("compact", 820, 720),
                    ("desktop", 1264, 727),
                    ("wide", 1480, 820),
                ] {
                    let general = std::env::var_os("TWILIGHT_GPUI_GENERAL_KEYS").is_some();
                    if general && name!="desktop"{continue;}
                    let h = cx.update(|cx| {
                        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
                        let mut options = main_window_options(cx);
                        options.show = false;
                        options.focus = false;
                        cx.open_window_sync(options, |w, cx| {
                            cx.new(|cx| {
                                let mut v = TwilightDesktopApp::new(None, w, cx);
                                v.runtime = Some(rt.clone());
                                v.refresh_settings_projection();
                                v.set_active_tool(Some(TitleBarTool::Settings), cx);
                                v.shared.lock().unwrap().settings_workspace.active_section =
                                    SettingsSectionKey::Playback;
                                v
                            })
                        })
                    })?;
                    let hwnd = h.update(cx, |_, w, _| {
                        hidden(w)?;
                        Ok::<_, anyhow::Error>(
                            crate::capture::extract_window_hwnd(w).unwrap().0 as usize,
                        )
                    })??;
                    // SetWindowPos dispatches WM_SIZE synchronously. Deliver it with no GPUI
                    // window/entity lease held so the compositor receives the new client size.
                    cx.background_executor()
                        .spawn(async move { size_hidden(hwnd, width, height) })
                        .await?;

                    frame(h, cx).await?;
                    if std::env::var_os("TWILIGHT_SETTINGS_LAYOUT").is_some() {
                        for section in twilight_ui::workspaces::ALL_SETTINGS_SECTIONS {
                            h.update(cx, |v, _, cx| {
                                let mut s = v.shared.lock().unwrap();
                                let page = &mut s.settings_workspace;
                                page.active_section = section.key;
                                page.active_anchor = None;
                                page.anchor_revision += 1;
                                cx.notify();
                            })?;
                            frame(h, cx).await?;
                            snap(h, &format!("{name}-{}", section.id_str), &out, section.key, cx)?;
                            if section.key == SettingsSectionKey::Overview {
                                super::lyrics_settings_probe::anchor(h, "settings-directory", cx).await?;
                                snap(h, &format!("{name}-directory"), &out, section.key, cx)?;
                            }
                        }
                        h.update(cx, |_, w, _| w.remove_window())?;
                        continue;
                    }
                    if general { general_capture::run(h,&rt,&out,cx).await?; h.update(cx,|_,w,_|w.remove_window())?; break; }
                    if search_only {
                        search_capture::capture(h, name, &out, cx).await?;
                        h.update(cx, |_, w, _| w.remove_window())?;
                        if name == "desktop" { break; } else { continue; }
                    }
                    snap(h, name, &out, SettingsSectionKey::Playback, cx)?;
                    if name == "compact" {
                        cx.update_window(h.into(), |_, w, cx| {
                            let p = gpui::point(px(400.), px(420.));
                            w.dispatch_event(
                                gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                                    position: p,
                                    ..Default::default()
                                }),
                                cx,
                            );
                            w.dispatch_event(
                                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                                    position: p,
                                    delta: gpui::ScrollDelta::Pixels(gpui::point(
                                        px(0.),
                                        px(-180.),
                                    )),
                                    ..Default::default()
                                }),
                                cx,
                            );
                        })?;
                        frame(h, cx).await?;
                        snap(
                            h,
                            "compact-scrolled",
                            &out,
                            SettingsSectionKey::Playback,
                            cx,
                        )?;
                        click(h, "settings-category-trigger", cx)?;
                        frame(h, cx).await?;
                        click(h, "settings-category-opt-11", cx)?;
                        frame(h, cx).await?;
                    } else {
                        click(h, "settings-nav-playback", cx)?;
                        frame(h, cx).await?;
                        key(h, "end", cx)?;
                        frame(h, cx).await?;
                    }
                    snap(
                        h,
                        &format!("{name}-updates"),
                        &out,
                        SettingsSectionKey::Updates,
                        cx,
                    )?;
                    if name != "compact" {
                        key(h, "right", cx)?;
                        frame(h, cx).await?;
                        anyhow::ensure!(
                            h.update(cx, |v, _, _| v
                                .shared
                                .lock()
                                .unwrap()
                                .settings_workspace
                                .active_section
                                == SettingsSectionKey::Overview)?,
                            "right did not wrap"
                        );
                        key(h, "up", cx)?;
                        frame(h, cx).await?;
                        anyhow::ensure!(
                            h.update(cx, |v, _, _| v
                                .shared
                                .lock()
                                .unwrap()
                                .settings_workspace
                                .active_section
                                == SettingsSectionKey::Updates)?,
                            "up did not wrap"
                        );
                    }
                    if name == "desktop" {
                        about(h, &out, cx).await?;
                        device_cards(h, &out, cx).await?;
                    }
                    h.update(cx, |_, w, _| w.remove_window())?;
                }
                rt.app().prepare_shutdown()?;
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
        .ok_or_else(|| anyhow::anyhow!("native capture incomplete"))?
}
