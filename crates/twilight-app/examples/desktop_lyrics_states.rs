//! Render production lyric views in invisible windows. No audio, desktop input or activation.
use gpui::{App, AppContext};
use serde::Deserialize;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use twilight_windows::{common::LogicalRect, desktop_lyrics::*};

struct SettingsPreview(
    twilight_ui::workspaces::SettingsPageModel,
    Vec<serde_json::Value>,
);
impl gpui::Render for SettingsPreview {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::prelude::*;
        let weak = cx.entity().downgrade();
        gpui::div()
            .id("settings-keyboard-host")
            .on_key_down(|event, w, cx| {
                if event.keystroke.key == "tab" {
                    let backwards = event.keystroke.modifiers.shift;
                    w.on_next_frame(move |w, cx| {
                        if backwards {
                            w.focus_prev(cx)
                        } else {
                            w.focus_next(cx)
                        }
                    });
                    w.prevent_default();
                    cx.stop_propagation();
                }
            })
            .child(
                twilight_ui::workspaces::SettingsPageView::new(
                    "desktop-lyrics-preview",
                    self.0.clone(),
                )
                .available_width(1280.)
                .actions(twilight_ui::workspaces::SettingsPageActions {
                    on_desktop_lyrics: Some(std::rc::Rc::new(move |command, _, cx| {
                        let _ = weak.update(cx, |s, cx| {
                        use twilight_ui::workspaces::settings_workspace::DesktopLyricsCommand as C;
                        match command {
                            C::Patch(p) => {
                                for (k, v) in p.as_object().unwrap() {
                                    s.0.desktop_lyrics[k] = v.clone();
                                }
                                s.1.push(p);
                                s.0.desktop_lyrics_menu = None;
                            }
                            C::Menu(key, open) => s.0.desktop_lyrics_menu = open.then_some(key),
                            C::Advanced(open) => s.0.desktop_lyrics_advanced = open,
                            C::Color(_) => {
                                panic!("native dialogs must not open in the background fixture")
                            }
                        }
                        cx.notify();
                    });
                    })),
                    ..Default::default()
                }),
            )
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Scene {
    name: String,
    settings: DesktopLyricsSettingsV3,
    session: DesktopLyricsSession,
    clock: DesktopLyricsClockSnapshot,
    #[serde(default)]
    hover: bool,
}

async fn key<T: 'static>(
    handle: gpui::WindowHandle<T>,
    key: &'static str,
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<()> {
    cx.update_window(handle.into(), |_, w, cx| {
        w.simulate_next_frame(cx);
        w.refresh();
        let _ = w.draw(cx);
        let stroke = gpui::Keystroke::parse(key)?;
        w.dispatch_event(
            gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                keystroke: stroke.clone(),
                is_held: false,
                prefer_character_input: false,
            }),
            cx,
        );
        w.dispatch_event(
            gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke: stroke }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    for _ in 0..3 {
        cx.update_window(handle.into(), |_, w, cx| {
            w.simulate_next_frame(cx);
            w.refresh();
            let _ = w.draw(cx);
        })?;
        cx.background_executor()
            .timer(Duration::from_millis(25))
            .await;
    }
    Ok(())
}
fn main() -> anyhow::Result<()> {
    // Test-thread DPI only; never change the display or another application's DPI.
    unsafe {
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let mut args = std::env::args_os().skip(1);
    let input = PathBuf::from(
        args.next()
            .ok_or_else(|| anyhow::anyhow!("expected scene JSON"))?,
    );
    let output = PathBuf::from(
        args.next()
            .ok_or_else(|| anyhow::anyhow!("expected output directory"))?,
    );
    let scenes: Vec<Scene> = serde_json::from_slice(&std::fs::read(input)?)?;
    let settings_preview = serde_json::to_value(
        &scenes
            .first()
            .ok_or_else(|| anyhow::anyhow!("no scenes"))?
            .settings,
    )?;
    std::fs::create_dir_all(&output)?;
    let result = Arc::new(Mutex::new(None));
    let finished = result.clone();
    gpui_platform::application().run(move |cx: &mut App| {
        twilight_app::fonts::register_bundled_fonts(cx).expect("packaged fonts");
        twilight_ui::ActiveThemeState::init_global(cx);
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        cx.spawn(async move |cx| {
            let run = async {
                let mut records = Vec::new();
                for scene in scenes {
                    let name = scene.name.clone();
                    let hover = scene.hover;
                    let profile = output.join(format!("native-profile-{name}"));
                    let paths = twilight_core::AppCorePaths::isolated(&profile);
                    let core = Arc::new(twilight_core::AppCore::bootstrap(paths.clone(),None,false)?);
                    core.update_settings(|s|s.desktop_lyrics=Some(serde_json::to_value(&scene.settings).unwrap()))?;
                    let persistence=core.clone();
                    let writes = Arc::new(Mutex::new(Vec::new()));
                    let committed = writes.clone();
                    let handle = cx.update(|cx| {
                        let display = cx.primary_display().expect("display");
                        let rect = |b: gpui::Bounds<gpui::Pixels>| {
                            LogicalRect::new(
                                f32::from(b.origin.x).round() as i32,
                                f32::from(b.origin.y).round() as i32,
                                f32::from(b.size.width).round() as i32,
                                f32::from(b.size.height).round() as i32,
                            )
                        };
                        let bounds = rect(display.bounds());
                        let work = rect(display.visible_bounds());
                        let mut opts =
                            DesktopLyricsWindow::window_options(&scene.settings, bounds, work);
                        opts.show = false;
                        opts.focus = false;
                        cx.open_window_sync(opts, move |_, cx| {
                            cx.new(|_| {
                                let mut v = DesktopLyricsWindow::new(
                                    scene.settings,
                                    bounds,
                                    work,
                                    DesktopLyricsCallbacks {
                                        persist: Some(Arc::new(move |base, next| {
                                            committed
                                                .lock()
                                                .unwrap()
                                                .push(serde_json::to_value(next).unwrap());
                                            twilight_app::desktop_lyrics_preferences::commit(&persistence,base,next)
                                        })),
                                        ..Default::default()
                                    },
                                );
                                v.set_session(scene.session);
                                v.push_clock(scene.clock);
                                if scene.hover {
                                    v.set_hovering(true, Instant::now() - Duration::from_secs(1));
                                    v.toolbar_visible = true;
                                }
                                if scene.name == "palette" { v.palette_menu_open = true; }
                                v
                            })
                        })
                    })?;
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    let mut receipt = serde_json::json!({"scene":name});
                    for _ in 0..2 {
                        cx.update_window(handle.into(), |_, window, cx| {
                            window.refresh();
                            let _ = window.draw(cx);
                            Ok::<_, anyhow::Error>(())
                        })??;
                        cx.background_executor()
                            .timer(Duration::from_millis(50))
                            .await;
                    }
                    cx.update(|cx| {
                        handle.entity(cx).map(|v| {
                            v.update(cx, |v, cx| {
                                if hover {
                                    v.set_hovering(true, Instant::now() - Duration::from_secs(1));
                                    v.toolbar_visible = true;
                                }
                                if name == "palette" { v.palette_menu_open = true; }
                                cx.notify();
                            })
                        })
                    })?;
                    if name == "keyboard" {
                        cx.update_window(handle.into(), |_,w,cx| w.blur(cx))?;
                        for _ in 0..5 { key(handle,"tab",cx).await?; }
                        key(handle,"enter",cx).await?;
                        key(handle,"tab",cx).await?;
                        key(handle,"space",cx).await?;
                        for _ in 0..3 { key(handle,"tab",cx).await?; }
                        key(handle,"enter",cx).await?;
                        key(handle,"tab",cx).await?;
                        key(handle,"space",cx).await?;
                        let saved=core.settings().snapshot();
                        let prefs=saved.desktop_lyrics.as_ref().unwrap();
                        anyhow::ensure!(prefs["fontSize"]==38. && prefs["palette"]=="twilight" && prefs["translationVisible"]==true,
                            "keyboard controls did not persist their values: {prefs}");
                        receipt["keyboardWrites"]=serde_json::to_value(&*writes.lock().unwrap())?;
                    }
                    cx.update_window(handle.into(), |_, window, cx| {
                        window.refresh();
                        let _ = window.draw(cx);
                        let hwnd =
                            twilight_app::capture::extract_window_hwnd(window).expect("HWND");
                        anyhow::ensure!(
                            !unsafe {
                                windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd)
                            }
                            .as_bool(),
                            "visual probe must stay hidden"
                        );
                        twilight_app::capture::ensure_frameless_popup(window)?;
                        let mut image = window.render_to_image()?;
                        receipt["visible"] = false.into();
                        receipt["width"] = image.width().into();
                        receipt["height"] = image.height().into();
                        receipt["scale"] = window.scale_factor().into();
                        image.save(output.join(format!("gpui-{name}-premultiplied.png")))?;
                        // DX11 readback is premultiplied; PNG uses straight alpha. Keep both.
                        for pixel in image.pixels_mut() {
                            let alpha = u32::from(pixel[3]);
                            if alpha > 0 && alpha < 255 {
                                for channel in &mut pixel.0[..3] {
                                    *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha)
                                        .min(255)
                                        as u8;
                                }
                            }
                        }
                        image.save(output.join(format!("gpui-{name}.png")))?;
                        if hover && name != "keyboard" && name != "palette" {
                            let b = cx
                                .global::<twilight_ui::audit::NativeUiAudit>()
                                .elements
                                .get("dl-font-plus")
                                .and_then(|a| a.first())
                                .copied()
                                .ok_or_else(|| anyhow::anyhow!("font control missing"))?;
                            let position =
                                gpui::point(gpui::px(b[0] + b[2] / 2.), gpui::px(b[1] + b[3] / 2.));
                            window.dispatch_event(
                                gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                                    position,
                                    ..Default::default()
                                }),
                                cx,
                            );
                            window.dispatch_event(
                                gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                                    button: gpui::MouseButton::Left,
                                    position,
                                    click_count: 1,
                                    ..Default::default()
                                }),
                                cx,
                            );
                            window.dispatch_event(
                                gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                                    button: gpui::MouseButton::Left,
                                    position,
                                    click_count: 1,
                                    ..Default::default()
                                }),
                                cx,
                            );
                            let writes = writes.lock().unwrap();
                            anyhow::ensure!(
                                writes.len() == 1 && writes[0]["fontSize"] == 38.,
                                "font button did not deliver its saved value: {writes:?}"
                            );
                            receipt["toolbarWrites"] = serde_json::to_value(&*writes)?;
                            anyhow::ensure!(!unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd) }.as_bool()
                                && unsafe {windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow()} != hwnd,
                                "synthetic input must not show or focus the hidden window");
                        }
                        window.remove_window();
                        Ok::<_, anyhow::Error>(())
                    })??;
                    if hover && name != "keyboard" && name != "palette" {
                        let persisted:serde_json::Value=serde_json::from_slice(&std::fs::read(&paths.settings_path)?)?;
                        anyhow::ensure!(persisted["desktopLyrics"]["fontSize"]==38.,"toolbar edit did not reach settings.json");
                        receipt["persistedFontSize"]=persisted["desktopLyrics"]["fontSize"].clone();
                    }
                    records.push(receipt);
                }
                let settings_window = cx.update(|cx| {
                    let mut options = twilight_app::app_controller::main_window_options(cx);
                    options.show = false;
                    options.focus = false;
                    options.window_bounds = Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(
                        gpui::point(gpui::px(0.), gpui::px(0.)),
                        gpui::size(gpui::px(1280.), gpui::px(900.)),
                    )));
                    cx.open_window_sync(options, |_, cx| {
                        cx.new(|_| {
                            SettingsPreview(twilight_ui::workspaces::SettingsPageModel {
                                active_section: twilight_ui::workspaces::SettingsSectionKey::Lyrics,
                                active_anchor: Some("desktopLyrics".into()),
                                anchor_revision: 1,
                                desktop_lyrics: settings_preview,
                                desktop_lyrics_enabled: true,
                                ..Default::default()
                            },Vec::new())
                        })
                    })
                })?;
                for _ in 0..5 {
                    cx.update_window(settings_window.into(), |_, w, cx| {
                        w.simulate_next_frame(cx);
                        w.refresh();
                        let _ = w.draw(cx);
                    })?;
                    cx.background_executor()
                        .timer(Duration::from_millis(40))
                        .await;
                }
                cx.update_window(settings_window.into(), |_, w, cx| {
                    let hwnd = twilight_app::capture::extract_window_hwnd(w).expect("HWND");
                    anyhow::ensure!(
                        !unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd) }
                            .as_bool(),
                        "settings probe must stay hidden"
                    );
                    w.render_to_image()?
                        .save(output.join("gpui-desktop-settings.png"))?;
                    let b=cx.global::<twilight_ui::audit::NativeUiAudit>().elements.get("desktop-translationVisible").and_then(|a|a.first()).copied().ok_or_else(||anyhow::anyhow!("translation control missing"))?;
                    let position=gpui::point(gpui::px(b[0]+b[2]*0.5),gpui::px(b[1]+b[3]*0.5));
                    w.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent{position,..Default::default()}),cx);
                    w.dispatch_event(gpui::PlatformInput::MouseDown(gpui::MouseDownEvent{button:gpui::MouseButton::Left,position,click_count:1,..Default::default()}),cx);
                    w.dispatch_event(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent{button:gpui::MouseButton::Left,position,click_count:1,..Default::default()}),cx);
                    Ok::<_, anyhow::Error>(())
                })??;
                key(settings_window,"space",cx).await?;
                key(settings_window,"shift-tab",cx).await?;
                key(settings_window,"enter",cx).await?;
                let writes=cx.update(|cx|settings_window.entity(cx).map(|e|e.read(cx).1.clone()))?;
                anyhow::ensure!(writes==vec![serde_json::json!({"translationVisible":true}),serde_json::json!({"translationVisible":false}),serde_json::json!({"alwaysOnTop":false})],"desktop settings keyboard controls did not dispatch: {writes:?}");
                std::fs::write(output.join("settings-receipt.json"),serde_json::to_vec_pretty(&writes)?)?;
                cx.update_window(settings_window.into(), |_, w, _| {
                    w.remove_window();
                    Ok::<_, anyhow::Error>(())
                })??;
                std::fs::write(
                    output.join("native-render.json"),
                    serde_json::to_vec_pretty(&records)?,
                )?;
                // Companion playback controls use the same production window and command callbacks.
                // A click-trigger island must stay expanded when a transport button is activated.
                use twilight_windows::{DynamicIslandWindow,DynamicIslandConfig,DynamicIslandCallbacks,DynamicIslandMotion,DynamicIslandExpandTrigger};
                let commands=Arc::new(Mutex::new(Vec::new()));
                let sent=commands.clone();
                let island=cx.update(|cx| {
                    let bounds=LogicalRect::new(0,0,1920,1080);
                    let mut config=DynamicIslandConfig::default();
                    config.behavior.motion=DynamicIslandMotion::Off;
                    config.behavior.expand_trigger=DynamicIslandExpandTrigger::Click;
                    let mut options=DynamicIslandWindow::window_options(&config,bounds);
                    options.show=false; options.focus=false;
                    cx.open_window_sync(options,|_,cx|cx.new(|_| {
                        let mut v=DynamicIslandWindow::new(config,bounds,DynamicIslandCallbacks {
                            on_command:Some(Arc::new(move|c|sent.lock().unwrap().push(c))),
                            ..Default::default()
                        });
                        let state=serde_json::from_value(serde_json::json!({
                            "track":{"id":"island-fixture","title":"Night Bloom","artist":"Echo Quartet"},
                            "duration":120.,"currentTime":12.,"volume":0.7,"queueLength":2,"queueIndex":0
                        })).unwrap();
                        v.set_state(state,0);
                        v.set_expanded(true,Instant::now());
                        v
                    }))
                })?;
                cx.update_window(island.into(), |_,w,cx| {
                    w.simulate_next_frame(cx);
                    w.refresh();
                    let _=w.draw(cx);
                })?;
                key(island,"tab",cx).await?; // timeline
                key(island,"right",cx).await?;
                key(island,"tab",cx).await?; // previous
                key(island,"tab",cx).await?; // play
                key(island,"space",cx).await?;
                key(island,"tab",cx).await?; // next
                key(island,"enter",cx).await?;
                key(island,"tab",cx).await?; // volume
                key(island,"space",cx).await?;
                key(island,"tab",cx).await?; // mute
                key(island,"enter",cx).await?;
                key(island,"enter",cx).await?; // restore 70%
                key(island,"tab",cx).await?; // volume slider
                key(island,"right",cx).await?;
                let result=cx.update(|cx|island.entity(cx).map(|e| {
                    let v=e.read(cx);
                    serde_json::json!({"expanded":v.expanded,"menu":v.volume_menu_open,"volume":v.state.volume,"position":v.state.current_time})
                }))?;
                anyhow::ensure!(result["expanded"]==true && result["menu"]==true && (result["volume"].as_f64().unwrap()-0.71).abs()<1e-6,
                    "island keys lost focus or collapsed the deck: {result}");
                anyhow::ensure!((result["position"].as_f64().unwrap()-12.1).abs()<1e-6,"island Right key must seek by 0.1 seconds: {result}");
                let emitted=commands.lock().unwrap().clone();
                anyhow::ensure!(emitted.len()==6,"expected seek, play, next, mute, restore, volume commands: {emitted:?}");
                cx.update_window(island.into(),|_,w,_| {
                    let hwnd=twilight_app::capture::extract_window_hwnd(w).unwrap();
                    anyhow::ensure!(!unsafe {windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd)}.as_bool(),"island must stay hidden");
                    w.render_to_image()?.save(output.join("gpui-island-keyboard.png"))?;
                    Ok::<_,anyhow::Error>(())
                })??;
                std::fs::write(output.join("island-keyboard.json"),serde_json::to_vec_pretty(&serde_json::json!({"state":result,"commands":emitted}))?)?;
                key(island,"escape",cx).await?;
                key(island,"escape",cx).await?;
                cx.update_window(island.into(),|_,w,_|w.remove_window())?;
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
        .ok_or_else(|| anyhow::anyhow!("render did not complete"))?
}
