//! Hidden production window: dispatch complete down/up sequences and inspect real Bridge state.
use super::lyrics_settings_probe::{frame, hidden};
use super::*;
use gpui::{AsyncApp, KeyUpEvent, Keystroke, PlatformInput};
use serde_json::{Value, json};
use std::path::Path;
type H = WindowHandle<TwilightDesktopApp>;

struct IconHarness {
    focus: gpui::FocusHandle,
    explicit: gpui::FocusHandle,
    clicks: [usize; 2],
    explicit_clicks: usize,
}
impl Render for IconHarness {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .track_focus(&self.focus)
            .on_key_down(|event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "tab" {
                    window.prevent_default();
                    cx.stop_propagation();
                    if event.keystroke.modifiers.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                }
            })
            .size_full()
            .p_4()
            .bg(gpui::rgb(0xf7f7f8))
            .flex()
            .gap_4()
            .items_center()
            .child(
                twilight_ui::BohrIconButton::new(
                    "keyboard-icon-first",
                    twilight_theme::ThemeIconSlot::PlaybackFavorite,
                )
                .on_click(cx.listener(|v, _, _, cx| {
                    v.clicks[0] += 1;
                    cx.notify();
                })),
            )
            .child(
                twilight_ui::BohrIconButton::new(
                    "keyboard-icon-disabled",
                    twilight_theme::ThemeIconSlot::LibraryAdd,
                )
                .disabled(true)
                .on_click(|_, _, _| panic!("disabled icon activated")),
            )
            .child(
                twilight_ui::BohrIconButton::new(
                    "keyboard-icon-last",
                    twilight_theme::ThemeIconSlot::NavigationRefresh,
                )
                .on_click(cx.listener(|v, _, _, cx| {
                    v.clicks[1] += 1;
                    cx.notify();
                })),
            )
            .child(format!("{} / {}", self.clicks[0], self.clicks[1]))
            .child(
                twilight_ui::BohrButton::new("keyboard-explicit-button", "确认")
                    .track_focus(self.explicit.clone())
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.explicit_clicks += 1;
                        cx.notify();
                    })),
            )
    }
}
async fn icons(out: &Path, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    let h = cx.update(|cx| {
        cx.open_window_sync(
            gpui::WindowOptions {
                show: false,
                focus: false,
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    gpui::point(px(0.), px(0.)),
                    size(px(400.), px(150.)),
                ))),
                ..Default::default()
            },
            |w, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(w, cx);
                    IconHarness {
                        focus,
                        explicit: cx.focus_handle(),
                        clicks: [0, 0],
                        explicit_clicks: 0,
                    }
                })
            },
        )
    })?;
    let draw = |cx: &mut AsyncApp| -> anyhow::Result<()> {
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            w.refresh();
            w.simulate_next_frame(cx);
            w.draw(cx).clear(cx);
            Ok::<_, anyhow::Error>(())
        })??;
        Ok(())
    };
    draw(cx)?;
    for key in [
        "tab",
        "space",
        "tab",
        "enter",
        "shift-tab",
        "enter",
        "tab",
        "tab",
        "enter",
    ] {
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            let keystroke = Keystroke::parse(key)?;
            w.dispatch_keystroke(keystroke.clone(), cx);
            w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
            Ok::<_, anyhow::Error>(())
        })??;
        draw(cx)?;
    }
    h.update(cx, |v, w, _| {
        anyhow::ensure!(
            v.clicks == [2, 1],
            "icon Tab/Space/Enter sequence produced {:?}",
            v.clicks
        );
        anyhow::ensure!(v.explicit_clicks == 1, "explicit button was skipped by Tab");
        w.render_to_image()?.save(out.join("icon-focus.png"))?;
        Ok::<_, anyhow::Error>(json!({"clicks":v.clicks,"explicitButtonClicks":v.explicit_clicks,"disabledSkipped":true,"hidden":true}))
    })?
}

fn state(rt: &TwilightRuntime) -> Value {
    let s = rt.app().playback().snapshot();
    json!({"playing":s.clock.state == PlaybackTransportState::Playing,
        "index":s.window.as_ref().map(|w|w.queue.index),
        "total":s.window.as_ref().map(|w|w.queue.total),
        "current":s.window.as_ref().and_then(|w|w.current.as_ref()).map(|t|&t.track_id),
        "backend":rt.app().playback().native().unwrap().router.committed_config().output.as_str()})
}
fn focus_root(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |v, w, cx| {
        v.focus_handle.focus(w, cx);
        cx.notify();
    })?;
    Ok(())
}
fn send(h: H, key: &'static str, repeat: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let keystroke = Keystroke::parse(key)?;
        w.dispatch_event(
            PlatformInput::KeyDown(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: repeat,
                prefer_character_input: false,
            }),
            cx,
        );
        w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn held_button(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let keystroke = Keystroke::parse("space")?;
        for is_held in [false, true, true, true] {
            w.dispatch_event(
                PlatformInput::KeyDown(KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held,
                    prefer_character_input: false,
                }),
                cx,
            );
        }
        w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn shot(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx,|v,w,cx| {
        hidden(w)?;
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&json!({
            "state":state(v.runtime.as_ref().unwrap()),"rootFocused":v.focus_handle.is_focused(w),
            "queueOpen":v.shell.read(cx).model.queue.open,"hidden":true,
            "controls":cx.global::<twilight_ui::audit::NativeUiAudit>().elements
        }))?)?;
        Ok::<_,anyhow::Error>(())
    })??;
    Ok(())
}

pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let profile = tempfile::Builder::new()
        .prefix("profile-")
        .tempdir_in(&out)?
        .keep();
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        std::env::set_var("TWILIGHT_GPUI_VISUAL_DATE", "2026-11-25T14:30:00+08:00");
        std::env::set_var("TWILIGHT_GPUI_VISUAL_FRAME_SECONDS", "0");
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let io = tokio::runtime::Runtime::new()?;
    let rt = super::builtins_probe::init(&profile, ThemeMode::Light, false, &io)?;
    rt.app().update_settings(|s| {
        s.player_bar = Some(json!({"mode":"compact","modeSource":"user","visibility":"visible"}));
    })?;
    let done = Arc::new(Mutex::new(None));
    let ret = done.clone();
    gpui_platform::application().run(move|cx| {
        gpui_tokio::init(cx);cx.set_quit_mode(gpui::QuitMode::Explicit);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        let session=SessionContext::new(Some(rt.clone()),None,Default::default());session.publish(cx);
        cx.spawn(async move|cx| {
            let job=async {
                let h=cx.update(|cx| {
                    let mut o=main_window_options(cx);o.show=false;o.focus=false;
                    o.window_bounds=Some(WindowBounds::Windowed(Bounds::new(gpui::point(px(0.),px(0.)),size(px(1264.),px(727.)))));
                    cx.open_window_sync(o,|w,cx|cx.new(|cx|TwilightDesktopApp::new(None,w,cx)))
                })?;
                frame(h,cx).await?;focus_root(h,cx)?;frame(h,cx).await?;
                let mut cases=Vec::new();
                rt.app().update_settings(|s|{s.shortcut_enabled.insert("playbackSpace".into(),false);})?;
                send(h,"space",false,cx)?;frame(h,cx).await?;
                anyhow::ensure!(state(&rt)["playing"]==false,"disabled Space played music");
                cases.push(json!({"case":"disabled-space","state":state(&rt)}));
                rt.app().update_settings(|s|{s.shortcut_enabled.remove("playbackSpace");})?;
                for (key,repeat) in [("shift-space",false),("ctrl-space",false),("alt-space",false),("cmd-space",false),("space",true)] {
                    send(h,key,repeat,cx)?;frame(h,cx).await?;
                    anyhow::ensure!(state(&rt)["playing"]==false,"{key} (repeat={repeat}) played music");
                    cases.push(json!({"case":key,"repeat":repeat,"state":state(&rt)}));
                }
                send(h,"space",false,cx)?;frame(h,cx).await?;
                anyhow::ensure!(state(&rt)["playing"]==true,"plain Space failed to play");
                shot(h,&out,"space-playing",cx)?;
                send(h,"space",true,cx)?;frame(h,cx).await?;
                anyhow::ensure!(state(&rt)["playing"]==true,"held Space toggled music");
                send(h,"space",false,cx)?;frame(h,cx).await?;
                anyhow::ensure!(state(&rt)["playing"]==false,"plain Space failed to pause");
                cases.push(json!({"case":"space-toggle-once","state":state(&rt)}));

                super::live_route_probe::press(h,"pb-next",false,cx).await?;
                frame(h,cx).await?;
                anyhow::ensure!(state(&rt)["index"]==1);
                for (key,repeat) in [("shift-space",false),("ctrl-enter",false)] {
                    send(h,key,repeat,cx)?;frame(h,cx).await?;
                    anyhow::ensure!(state(&rt)["index"]==1,"modified next advanced queue");
                }
                let playing=state(&rt)["playing"].clone();
                held_button(h,cx)?;frame(h,cx).await?;
                anyhow::ensure!(state(&rt)["index"]==1&&state(&rt)["playing"]!=playing,"Space after a click must play or pause once");
                cases.push(json!({"case":"clicked-next-space-plays","state":state(&rt)}));
                h.update(cx,|v,_,_|v.keyboard_focus=true)?;
                held_button(h,cx)?;frame(h,cx).await?;
                anyhow::ensure!(state(&rt)["index"]==2,"focused next did not advance once");
                cases.push(json!({"case":"focused-next","state":state(&rt)}));
                shot(h,&out,"next-focused",cx)?;
                rt.app().playback().pause()?;
                h.update(cx,|v,_,cx|v.project_playback(&rt,&rt.app().playback().snapshot(),cx))?;
                frame(h,cx).await?;

                // A focused queue control owns Space; it must not also start the song.
                super::live_route_probe::press(h,"pb-queue",false,cx).await?;
                frame(h,cx).await?;
                let before=h.update(cx,|v,_,cx|{v.keyboard_focus=true;v.shell.read(cx).model.queue.open})?;
                send(h,"space",false,cx)?;frame(h,cx).await?;
                anyhow::ensure!(h.update(cx,|v,_,cx|v.shell.read(cx).model.queue.open)?!=before);
                anyhow::ensure!(state(&rt)["playing"]==false,"queue activation also played song");
                send(h,"space",false,cx)?;frame(h,cx).await?;
                anyhow::ensure!(h.update(cx,|v,_,cx|v.shell.read(cx).model.queue.open)?);
                cases.push(json!({"case":"queue-space-isolated","state":state(&rt)}));
                shot(h,&out,"queue-keyboard",cx)?;

                // Observe the real close request without running the desktop session worker.
                send(h,"space",false,cx)?;frame(h,cx).await?;
                super::live_route_probe::press(h,"tb-settings",false,cx).await?;
                frame(h,cx).await?;
                super::live_route_probe::press(h,"settings-search-input",false,cx).await?;
                frame(h,cx).await?;
                anyhow::ensure!(h.update(cx,|_,w,cx|twilight_ui::settings_text_input::is_editing(w,cx))?,"settings editor did not focus");
                send(h,"space",false,cx)?;frame(h,cx).await?;
                anyhow::ensure!(state(&rt)["playing"]==false,"editor Space started playback");
                cases.push(json!({"case":"text-input-space-isolated","state":state(&rt)}));
                let editor_focus=h.update(cx,|_,w,cx|w.focused(cx))?;
                send(h,"tab",false,cx)?;frame(h,cx).await?;
                anyhow::ensure!(h.update(cx,|_,w,cx|w.focused(cx).is_some()&&w.focused(cx)!=editor_focus)?,"Tab did not leave editor for the next control");
                send(h,"shift-tab",false,cx)?;frame(h,cx).await?;
                anyhow::ensure!(h.update(cx,|_,w,cx|w.focused(cx)==editor_focus)?,"Shift+Tab did not return to editor");
                cases.push(json!({"case":"text-input-tab-roundtrip","nextControlFocused":true,"returned":true}));
                session.take_probe_commands();
                rt.app().update_settings(|s|{s.shortcut_enabled.insert("closeWindow".into(),false);})?;
                send(h,"ctrl-w",false,cx)?;
                anyhow::ensure!(session.take_probe_commands().is_empty());
                rt.app().update_settings(|s|{s.shortcut_enabled.remove("closeWindow");})?;
                for (key,repeat) in [("ctrl-w",true),("ctrl-shift-w",false),("ctrl-alt-w",false)] {
                    send(h,key,repeat,cx)?;
                    anyhow::ensure!(session.take_probe_commands().is_empty());
                }
                send(h,"ctrl-w",false,cx)?;
                anyhow::ensure!(matches!(session.take_probe_commands().as_slice(),[SessionCommand::CloseMain]),"Ctrl+W did not request normal window close");
                cases.push(json!({"case":"close-window","enabledRequests":1,"disabledRequests":0}));
                let before_mode=rt.app().playback().snapshot();
                for mode in [twilight_windows::common::MiniPlayerPlayMode::Heart,twilight_windows::common::MiniPlayerPlayMode::Heart,twilight_windows::common::MiniPlayerPlayMode::Sequential] {
                    h.update(cx,|v,_,cx|v.handle_mini_command(MiniPlayerCommand::SetPlayMode{value:mode},cx))?;
                    let expected=if mode==twilight_windows::common::MiniPlayerPlayMode::Heart{PlaybackOrderMode::Heart}else{PlaybackOrderMode::Sequential};
                    anyhow::ensure!(rt.app().playback().snapshot().play_mode==expected,"mini SetPlayMode cycled instead of setting requested mode");
                }
                let after_mode=rt.app().playback().snapshot();
                anyhow::ensure!(before_mode.window.as_ref().unwrap().queue.selected_entry_id==after_mode.window.as_ref().unwrap().queue.selected_entry_id&&before_mode.clock.state==after_mode.clock.state);
                cases.push(json!({"case":"mini-set-mode-idempotent","preservedOccurrence":true,"preservedTransport":true}));
                let icon_result=icons(&out,cx).await?;
                fs::write(out.join("keyboard-actions.json"),serde_json::to_vec_pretty(&json!({"cases":cases,"icons":icon_result,"hidden":true,"backend":"bridge-pcm","input":"native key-down plus key-up"}))?)?;
                rt.app().playback().pause()?;
                Ok::<_,anyhow::Error>(())
            }.await;
            *done.lock().unwrap()=Some(job);cx.update(|cx|cx.quit());
        }).detach();
    });
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("no keyboard receipt"))?
}
