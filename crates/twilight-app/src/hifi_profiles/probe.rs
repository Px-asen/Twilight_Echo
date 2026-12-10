//! Hidden production profile editor and durable store. Device inventory is a
//! fixed display fixture; no engine, sound device, global input or OS integration.
use super::*;
use anyhow::{Context as _, ensure};
use gpui::{
    AsyncApp, Bounds, Entity, Render, Window, WindowBounds, WindowHandle, WindowOptions, div,
    point, px, size,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Instant,
};
use twilight_core::playback::output_profiles::unavailable_reason;
use twilight_core::tae::types::{
    AudioDeviceOption, BackendCapability, DsdRouteSettings, OutputBackend,
};
use twilight_core::{TwilightRuntimeConfig, i18n::AppLocale};
use twilight_ui::{ActiveThemeState, audit::NativeUiAudit};

struct Host {
    panel: Entity<OutputExtras>,
}
impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.global::<ActiveThemeState>().palette.clone();
        div()
            .id("profile-probe-scroll")
            .size_full()
            .overflow_y_scroll()
            .bg(p.app_bg)
            .text_color(p.fg)
            .child(div().p(px(24.)).child(self.panel.clone()))
    }
}
type H = WindowHandle<Host>;

fn hidden(window: &Window) -> anyhow::Result<()> {
    let hwnd = crate::capture::extract_window_hwnd(window).context("missing HWND")?;
    ensure!(
        !unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd) }.as_bool(),
        "probe became visible"
    );
    ensure!(
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() } != hwnd,
        "probe became foreground"
    );
    Ok(())
}

fn inventory(include_dsd: bool) -> Vec<AudioDeviceOption> {
    let mut devices = vec![AudioDeviceOption {
        id: "fixture:main".into(),
        platform_stable_id: "fixture:main-stable".into(),
        backend: "wasapi".into(),
        label: "Reference PCM DAC".into(),
        active: true,
        ..Default::default()
    }];
    if include_dsd {
        devices.push(AudioDeviceOption {
            id: "asio:fixture-dsd".into(),
            platform_stable_id: "fixture:dsd-stable".into(),
            backend: "asio".into(),
            label: "Reference DSD DAC".into(),
            active: true,
            ..Default::default()
        });
    }
    devices
}

fn projection(rt: &TwilightRuntime, include_dsd: bool) -> ProfileSnapshot {
    let mut state = rt.app().playback().output_profiles(rt.app().settings());
    state.current.backend = OutputBackend::Wasapi;
    state.current.stable_device_id = "fixture:main-stable".into();
    state.current.name = "DSD Reference".into();
    state.devices = inventory(include_dsd);
    state.warning.clear();
    let caps = vec![
        BackendCapability {
            id: "wasapi".into(),
            ..Default::default()
        },
        BackendCapability {
            id: "asio".into(),
            ..Default::default()
        },
    ];
    let settings = rt.app().settings().snapshot();
    state.unavailable = state
        .state
        .named
        .iter()
        .filter_map(|profile| {
            unavailable_reason(profile, &state.devices, &caps, &settings, AppLocale::ZhCn)
                .map(|reason| (profile.id.clone(), reason))
        })
        .collect();
    state
}

fn wire(state: &ProfileSnapshot) -> Value {
    let mut value = serde_json::to_value(&state.state).unwrap();
    value["current"] = json!(state.current);
    value["devices"] = json!(state.devices);
    value["scenes"] = json!([]);
    value["unavailable"] = json!(state.unavailable);
    value["phase"] = json!("idle");
    value["error"] = json!("");
    value
}

fn runtime(root: &Path, initialize: bool) -> anyhow::Result<Arc<TwilightRuntime>> {
    let mut config = TwilightRuntimeConfig::isolated(root, None);
    config.auto_activate_bundled_providers = false;
    config.bundled_plugins_dir = Some(root.join("absent-providers"));
    let rt = TwilightRuntime::new(config)?;
    if initialize {
        rt.app().update_settings(|s| {
            s.onboarding_completed = true;
            s.watch_library = false;
            s.smtc_enabled = false;
            s.audio_output = OutputBackend::Null;
            s.audio_device_profiles.volume_ceiling = 0.31;
            s.audio_processing.dsd_route = DsdRouteSettings {
                enabled: true,
                backend: "asio".into(),
                device: "asio:fixture-dsd".into(),
                apply_to_pcm_to_dsd: false,
                strict_passthrough: true,
            };
            // Prove profile capture uses the canonical processing route even if
            // the legacy output projection has not been updated.
            s.audio_output_config.dsd_route_enabled = false;
            s.audio_output_config.dsd_route_device_id = "old-device".into();
        })?;
    }
    ensure!(
        rt.app().playback().native().is_none(),
        "probe must not attach audio"
    );
    Ok(rt)
}

fn open(rt: Arc<TwilightRuntime>, cx: &mut gpui::App) -> anyhow::Result<H> {
    let snapshot = projection(&rt, true);
    let options = WindowOptions {
        show: false,
        focus: false,
        titlebar: None,
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(0.), px(0.)),
            size(px(1060.), px(900.)),
        ))),
        ..Default::default()
    };
    Ok(cx.open_window_sync(options, |_, cx| {
        cx.new(|cx| {
            let panel = cx.new(|_| {
                let mut view = OutputExtras::presets(Some(rt), Arc::new(|| {}));
                view.state = Some(snapshot);
                view
            });
            Host { panel }
        })
    })?)
}

async fn frame(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..3 {
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            cx.update_global::<NativeUiAudit, _>(|audit, _| audit.elements.clear());
            w.simulate_next_frame(cx);
            w.refresh();
            w.draw(cx).clear(cx);
            Ok::<_, anyhow::Error>(())
        })??;
        cx.background_executor()
            .timer(Duration::from_millis(40))
            .await;
    }
    Ok(())
}

async fn visible(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<[f32; 4]> {
    for _ in 0..15 {
        let bounds = h
            .update(cx, |_, _, cx| {
                cx.global::<NativeUiAudit>()
                    .elements
                    .get(id)
                    .and_then(|b| b.first())
                    .copied()
            })?
            .with_context(|| format!("missing control {id}"))?;
        let center = bounds[1] + bounds[3] / 2.;
        if (35.0..865.0).contains(&center) {
            return Ok(bounds);
        }
        let delta = (450. - center).clamp(-500., 500.);
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            w.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: point(px(12.), px(450.)),
                    delta: gpui::ScrollDelta::Pixels(point(px(0.), px(delta))),
                    ..Default::default()
                }),
                cx,
            );
            Ok::<_, anyhow::Error>(())
        })??;
        frame(h, cx).await?;
    }
    anyhow::bail!("could not scroll to {id}")
}

async fn click(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let b = visible(h, id, cx).await?;
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let p = point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.));
        w.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: p,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                button: gpui::MouseButton::Left,
                position: p,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                button: gpui::MouseButton::Left,
                position: p,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await
}

fn snap(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(cx, |v,w,cx| {
        hidden(w)?;
        w.render_to_image()?.save(out.join(format!("gpui-{name}.png")))?;
        let panel = v.panel.read(cx);
        let receipt = json!({"name":name,"hidden":true,"audioEngineAttached":false,
            "inventoryFixture":true,"view":panel.observed(),"snapshot":panel.state.as_ref().map(wire),
            "elements":cx.global::<NativeUiAudit>().elements});
        fs::write(out.join(format!("native-{name}.json")),serde_json::to_vec_pretty(&receipt)?)?;
        Ok::<_,anyhow::Error>(receipt)
    })?
}

fn install_projection(
    h: H,
    rt: &TwilightRuntime,
    include_dsd: bool,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let snapshot = projection(rt, include_dsd);
    h.update(cx, |host, _, cx| {
        host.panel.update(cx, |panel, cx| {
            panel.state = Some(snapshot);
            cx.notify();
        })
    })?;
    Ok(())
}

async fn saved(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(10) {
        frame(h, cx).await?;
        if h.update(cx, |host, _, cx| {
            let p = host.panel.read(cx);
            !p.busy && p.draft.is_none() && p.error.is_empty()
        })? {
            return Ok(());
        }
    }
    let state = h.update(cx, |host, _, cx| host.panel.read(cx).observed())?;
    anyhow::bail!("save did not settle: {state}")
}

async fn close(h: H, rt: Arc<TwilightRuntime>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |host, w, cx| {
        host.panel.update(cx, |p, _| p.rt = None);
        w.remove_window();
    })?;
    let task =
        cx.update(|cx| gpui_tokio::Tokio::spawn(cx, async move { rt.shutdown_async().await }));
    task.await??;
    Ok(())
}

pub fn run(out: PathBuf) -> anyhow::Result<()> {
    ensure!(!out.exists(), "use a new evidence directory");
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
        gpui_tokio::init(cx);
        crate::fonts::register_bundled_fonts(cx).expect("bundled fonts");
        ActiveThemeState::init_global(cx);
        ActiveThemeState::update_global(cx, |theme| {
            theme.set_mode(twilight_theme::ThemeMode::Dark, true);
            // The isolated original stylesheet uses its amber default accent.
            theme.set_preference_accents(Some(["amber".into(), "amber".into()]));
        });
        cx.set_global(NativeUiAudit::default());
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        cx.spawn(async move |cx| {
            let run = async {
                let mut records = Vec::new();
                let rt = runtime(&out.join("profile"), true)?;
                fs::write(
                    out.join("fixture.json"),
                    serde_json::to_vec_pretty(&wire(&projection(&rt, true)))?,
                )?;
                let h = cx.update(|cx| open(rt.clone(), cx))?;
                frame(h, cx).await?;
                records.push(snap(h, &out, "initial", cx)?);
                click(h, "hifi-profile-create", cx).await?;
                click(h, "hifi-profile-processing.dspEnabled", cx).await?;
                ensure!(
                    h.update(cx, |host, _, cx| {
                        let draft = host.panel.read(cx).draft.as_ref().unwrap();
                        draft.processing.direct_mode && !draft.processing.dsp_enabled
                    })?,
                    "direct mode did not disable DSP checkbox"
                );
                click(h, "hifi-profile-processing.directMode", cx).await?;
                cx.update_window(h.into(), |_, w, cx| {
                    w.dispatch_event(
                        gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                            keystroke: gpui::Keystroke::parse("space").unwrap(),
                            is_held: false,
                            prefer_character_input: false,
                        }),
                        cx,
                    );
                })?;
                frame(h, cx).await?;
                ensure!(
                    h.update(cx, |host, _, cx| host
                        .panel
                        .read(cx)
                        .draft
                        .as_ref()
                        .unwrap()
                        .processing
                        .direct_mode)?,
                    "Space did not toggle focused checkbox"
                );
                cx.update_window(h.into(), |_, w, cx| {
                    for key in ["space", "space", "ctrl-space", "alt-space"] {
                        w.dispatch_event(
                            gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                                keystroke: gpui::Keystroke::parse(key).unwrap(),
                                is_held: key == "space",
                                prefer_character_input: false,
                            }),
                            cx,
                        );
                    }
                })?;
                frame(h, cx).await?;
                ensure!(
                    h.update(cx, |host, _, cx| host
                        .panel
                        .read(cx)
                        .draft
                        .as_ref()
                        .unwrap()
                        .processing
                        .direct_mode)?,
                    "held or modified Space toggled checkbox"
                );
                click(h, "hifi-profile-processing.directMode", cx).await?;
                click(h, "hifi-profile-processing.dspEnabled", cx).await?;
                ensure!(
                    h.update(cx, |host, _, cx| {
                        let draft = host.panel.read(cx).draft.as_ref().unwrap();
                        !draft.processing.direct_mode && draft.processing.dsp_enabled
                    })?,
                    "DSP checkbox did not update draft"
                );
                click(h, "hifi-profile-processing.directMode", cx).await?;
                visible(h, "hifi-profile-dsd-route", cx).await?;
                records.push(snap(h, &out, "create-route", cx)?);
                let draft = h
                    .update(cx, |host, _, cx| host.panel.read(cx).draft.clone())?
                    .context("create did not open draft")?;
                ensure!(
                    draft.processing.dsd_route["strictPassthrough"] == true
                        && draft.processing.dsd_route["applyToPcmToDsd"] == false,
                    "route policies lost on create"
                );
                let id = draft.id;
                click(h, "hifi-profile-save", cx).await?;
                saved(h, cx).await?;
                install_projection(h, &rt, true, cx)?;
                frame(h, cx).await?;
                visible(h, &format!("hifi-profile-edit-{id}"), cx).await?;
                records.push(snap(h, &out, "saved", cx)?);
                click(h, &format!("hifi-profile-edit-{id}"), cx).await?;
                click(h, "hifi-profile-name", cx).await?;
                cx.update_window(h.into(), |_, w, cx| {
                    for key in ["ctrl-a", "d", "s", "d", "2"] {
                        w.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx);
                    }
                })?;
                frame(h, cx).await?;
                let edited = h
                    .update(cx, |host, _, cx| host.panel.read(cx).draft.clone())?
                    .context("edit draft disappeared")?;
                ensure!(
                    edited.name == "dsd2",
                    "name input did not edit: {}",
                    edited.name
                );
                ensure!(
                    edited.processing.dsd_route == draft.processing.dsd_route,
                    "editing name lost DSD route"
                );
                visible(h, "hifi-profile-dsd-route", cx).await?;
                records.push(snap(h, &out, "edit-route", cx)?);
                click(h, "hifi-profile-save", cx).await?;
                saved(h, cx).await?;
                let persisted = rt.app().settings().snapshot().audio_device_profiles.named;
                ensure!(
                    persisted.len() == 1
                        && persisted[0].name == "dsd2"
                        && persisted[0].processing.dsd_route == draft.processing.dsd_route,
                    "saved profile differs from edit"
                );
                close(h, rt, cx).await?;

                let rt = runtime(&out.join("profile"), false)?;
                ensure!(
                    rt.app().settings().snapshot().audio_device_profiles.named == persisted,
                    "reopen lost profile"
                );
                let h = cx.update(|cx| open(rt.clone(), cx))?;
                frame(h, cx).await?;
                records.push(snap(h, &out, "reopened", cx)?);
                click(h, &format!("hifi-profile-edit-{id}"), cx).await?;
                visible(h, "hifi-profile-dsd-route", cx).await?;
                records.push(snap(h, &out, "reopened-route", cx)?);
                click(h, "hifi-profile-cancel", cx).await?;
                install_projection(h, &rt, false, cx)?;
                frame(h, cx).await?;
                visible(h, &format!("hifi-profile-apply-{id}"), cx).await?;
                let unavailable = h.update(cx, |host, _, cx| {
                    host.panel
                        .read(cx)
                        .state
                        .as_ref()
                        .unwrap()
                        .unavailable
                        .clone()
                })?;
                ensure!(
                    unavailable[&id].contains("DSD 独立路由设备未连接"),
                    "wrong unavailable reason"
                );
                click(h, &format!("hifi-profile-apply-{id}"), cx).await?;
                ensure!(
                    rt.app().settings().snapshot().audio_device_profiles.named == persisted,
                    "disabled apply changed profile"
                );
                ensure!(
                    h.update(cx, |host, _, cx| {
                        let p = host.panel.read(cx);
                        !p.busy && p.error.is_empty()
                    })?,
                    "disabled apply dispatched"
                );
                records.push(snap(h, &out, "dsd-disconnected", cx)?);
                rt.app().update_settings(|s| {
                    s.audio_processing.dsd_route.backend.clear();
                    s.audio_processing.dsd_route.device.clear();
                })?;
                install_projection(h, &rt, true, cx)?;
                frame(h, cx).await?;
                click(h, "hifi-profile-create", cx).await?;
                visible(h, "hifi-profile-dsd-route", cx).await?;
                records.push(snap(h, &out, "inherited-route", cx)?);
                click(h, "hifi-profile-cancel", cx).await?;
                click(h, &format!("hifi-profile-edit-{id}"), cx).await?;
                click(h, &format!("hifi-profile-delete-{id}"), cx).await?;
                ensure!(h.update(cx, |host, _, cx| {
                    let p = host.panel.read(cx);
                    p.delete_target.as_deref() == Some(id.as_str()) && p.draft.as_ref().is_some_and(|d| d.id == id)
                })?, "delete was disabled while editing");
                visible(h, "hifi-profile-delete-confirm", cx).await?;
                records.push(snap(h, &out, "delete-confirm", cx)?);
                click(h, "hifi-profile-delete-cancel", cx).await?;
                ensure!(h.update(cx, |host, _, cx| {
                    let p = host.panel.read(cx);
                    p.delete_target.is_none() && p.draft.as_ref().is_some_and(|d| d.id == id)
                })? && rt.app().settings().snapshot().audio_device_profiles.named == persisted,
                    "cancelling deletion changed draft or saved profiles");
                click(h, &format!("hifi-profile-delete-{id}"), cx).await?;
                click(h, "hifi-profile-delete-confirm", cx).await?;
                let started = Instant::now();
                loop {
                    frame(h, cx).await?;
                    if h.update(cx, |host, _, cx| {
                        let p = host.panel.read(cx);
                        !p.busy && p.error.is_empty() && p.state.as_ref().is_some_and(|s| s.state.named.is_empty())
                    })? { break; }
                    ensure!(started.elapsed() < Duration::from_secs(10), "delete did not finish");
                }
                ensure!(rt.app().settings().snapshot().audio_device_profiles.named.is_empty()
                    && h.update(cx, |host, _, cx| host.panel.read(cx).draft.as_ref().is_some_and(|d| d.id == id))?,
                    "delete must remove the saved profile and retain the active draft");
                visible(h, "hifi-profile-dsd-route", cx).await?;
                records.push(snap(h, &out, "deleted-draft", cx)?);
                click(h, "hifi-profile-save", cx).await?;
                saved(h, cx).await?;
                ensure!(rt.app().settings().snapshot().audio_device_profiles.named == persisted,
                    "retained draft could not restore the deleted profile");
                fs::write(
                    out.join("receipt.json"),
                    serde_json::to_vec_pretty(&json!({
                        "hidden":true,"audioEngineAttached":false,"inventoryFixture":true,
                        "persistence":"actual SettingsStore and runtime close/reopen",
                        "saved":persisted,"deleteDuringDraft":{"cancelPreserved":true,"removedSavedProfile":true,"retainedDraft":true,"draftResaved":true},"records":records
                    }))?,
                )?;
                close(h, rt, cx).await?;
                Ok::<_, anyhow::Error>(())
            }
            .await;
            *finished.lock().unwrap() = Some(run);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    let final_result = result.lock().unwrap().take();
    final_result.unwrap_or_else(|| Err(anyhow::anyhow!("probe exited before completion")))
}
