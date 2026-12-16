//! Real hidden main/companion windows across main-view removal; queue metadata remains in SQLite.
use super::lyrics_settings_probe::{frame, hidden};
use super::*;
use gpui::AsyncApp;
use serde_json::json;
use twilight_core::TwilightRuntimeConfig;
use twilight_core::twilight_db::queue::QueueInsertItem;

fn load(rt: &TwilightRuntime, radio: bool) -> anyhow::Result<()> {
    let data = if radio {
        json!({"title":"Coast Radio", "artist":"Network Radio", "album":"Radio",
            "source":"radio", "radioStationId":"coast", "duration":24.})
    } else {
        json!({"title":"Night Listening", "artist":"Echo Quartet", "album":"Sessions",
            "albumArtist":"Echo Quartet", "trackNumber":17, "duration":900.,
            "source":"podcast", "format":"FLAC", "sampleRate":96000, "bitDepth":24})
    };
    rt.app().playback().load_tracks(
        &[QueueInsertItem {
            track_id: if radio {
                "radio:coast"
            } else {
                "podcast:episode-17"
            }
            .into(),
            snapshot_json: Some(data.to_string()),
        }],
        0,
        PlaybackOrderMode::Sequential,
        if radio { "radio" } else { "podcast" },
        false,
    )?;
    Ok(())
}

async fn mini_frame(
    h: WindowHandle<MiniPlayerWindow>,
    out: &std::path::Path,
    name: &str,
    cx: &mut AsyncApp,
) -> anyhow::Result<MiniPlayerStateSnapshot> {
    h.update(cx, |_, w, _| crate::capture::ensure_frameless_popup(w))??;
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let background_ready = h.update(cx, |v, _, _| v.background_ready())?;
        let ready = cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            w.simulate_next_frame(cx);
            w.refresh();
            w.draw(cx).clear(cx);
            let image = w.render_to_image()?;
            let artwork = cx
                .global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get("mp-artwork")
                .and_then(|bounds| bounds.first())
                .copied();
            let ready = artwork.is_some_and(|bounds| {
                let x = ((bounds[0] + bounds[2] * 0.3) * w.scale_factor()).round() as u32;
                let y = ((bounds[1] + bounds[3] * 0.3) * w.scale_factor()).round() as u32;
                image
                    .get_pixel_checked(x, y)
                    .is_some_and(|p| p[0] > 150 && p[1] > 150 && p[2] > 150)
            });
            Ok::<_, anyhow::Error>(ready)
        })??;
        if ready && background_ready {
            break;
        }
        anyhow::ensure!(
            Instant::now() < deadline,
            "default artwork did not reach the actual frame"
        );
        cx.background_executor()
            .timer(Duration::from_millis(40))
            .await;
    }
    h.update(cx, |v, w, _| {
        hidden(w)?;
        w.render_to_image()?
            .save(out.join(format!("gpui-{name}.png")))?;
        Ok::<_, anyhow::Error>(v.state.clone())
    })?
}

pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir(&out)?;
    let profile = out.join("profile");
    fs::create_dir(&profile)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let mut config = TwilightRuntimeConfig::isolated(&profile, None);
    config.auto_activate_bundled_providers = false;
    config.bundled_plugins_dir = Some(profile.join("none"));
    let rt = TwilightRuntime::new(config)?;
    rt.app().update_settings(|s| {
        // mini_frame checks the light fallback artwork, regardless of the desktop theme.
        s.theme = twilight_theme::ThemeMode::Light;
        s.language = twilight_core::LanguagePreference::EnUs;
        s.motion_preference = twilight_core::MotionPreference::Off;
        s.onboarding_completed = true;
        s.watch_library = false;
    })?;
    load(&rt, false)?;
    let _io = tokio::runtime::Runtime::new()?;
    let done = Arc::new(Mutex::new(None));
    let returned = done.clone();
    gpui_platform::application().run(move|cx| {
        gpui_tokio::init(cx);cx.set_quit_mode(gpui::QuitMode::Explicit);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        twilight_ui::ActiveThemeState::init_global(cx);
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        SessionContext::new(Some(rt.clone()),None,Default::default()).publish(cx);
        cx.spawn(async move|cx| {
            let result=async {
                let main=cx.update(|cx| {
                    let mut o=main_window_options(cx);o.show=false;o.focus=false;
                    cx.open_window_sync(o,|w,cx|cx.new(|cx|TwilightDesktopApp::new(None,w,cx)))
                })?;
                frame(main,cx).await?;
                let attached=main.update(cx,|v,_,cx|v.current_mini_snapshot(cx))?;
                anyhow::ensure!(attached.track.as_ref().unwrap().title=="Night Listening");
                anyhow::ensure!(attached.track.as_ref().unwrap().track_number==17);
                let work=LogicalRect::new(0,0,1280,800);
                let commands=Arc::new(Mutex::new(Vec::new()));
                let dispatched=commands.clone();
                let mini=cx.update(|cx| {
                    let settings=MiniPlayerSettings { always_on_top:false,..Default::default() };
                    let mut o=MiniPlayerWindow::window_options(&settings,work);o.show=false;o.focus=false;
                    cx.open_window_sync(o,|_,cx|cx.new(|_| {
                        let mut v=MiniPlayerWindow::new(settings,work,MiniPlayerCallbacks {
                            on_command:Some(Arc::new(move |command|dispatched.lock().unwrap().push(command))),
                            ..Default::default()
                        });
                        v.set_motion_preference(twilight_core::MotionPreference::Off, false);
                        v.set_state(attached.clone(),now_epoch_ms() as u64);v
                    }))
                })?;
                let hwnd=mini.update(cx,|_,w,_|crate::capture::extract_window_hwnd(w).unwrap().0 as usize)?;
                cx.background_executor().spawn(async move {
                    super::settings_navigation_probe::size_hidden(hwnd,440,184)
                }).await?;
                let before=mini_frame(mini,&out,"attached-podcast",cx).await?;
                mini.update(cx,|v,_,cx| {
                    let mut snapshot=before.clone();snapshot.is_loading=true;
                    v.set_state(snapshot,now_epoch_ms() as u64);cx.notify();
                })?;
                let loading=mini_frame(mini,&out,"loading-podcast",cx).await?;
                cx.update_window(mini.into(),|_,w,cx| {
                    hidden(w)?;
                    let bounds=cx.global::<twilight_ui::audit::NativeUiAudit>().elements["mp-play"][0];
                    let position=gpui::point(px(bounds[0]+bounds[2]/2.),px(bounds[1]+bounds[3]/2.));
                    w.dispatch_event(gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                        button:gpui::MouseButton::Left,position,click_count:1,..Default::default()
                    }),cx);
                    w.dispatch_event(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                        button:gpui::MouseButton::Left,position,click_count:1,..Default::default()
                    }),cx);
                    w.dispatch_keystroke(gpui::Keystroke::parse("space")?,cx);
                    Ok::<_,anyhow::Error>(())
                })??;
                anyhow::ensure!(commands.lock().unwrap().is_empty(),"loading mini accepted playback input");
                let loading_commands=commands.lock().unwrap().len();
                mini.update(cx,|v,_,cx|{v.set_state(before.clone(),now_epoch_ms() as u64);cx.notify();})?;
                let companions=main.update(cx,|v,w,_| {
                    v.mini_player_win=Some(mini);
                    let companions=v.take_companions();w.remove_window();companions
                })?;
                cx.update(|cx|companions.sync(&rt,cx));
                let detached=mini_frame(mini,&out,"detached-podcast",cx).await?;
                anyhow::ensure!(before.track==detached.track && before.locale==detached.locale,
                    "removing main window changed companion metadata");
                load(&rt,true)?;
                cx.update(|cx|companions.sync(&rt,cx));
                let radio=mini_frame(mini,&out,"detached-radio",cx).await?;
                anyhow::ensure!(radio.is_live && radio.track.as_ref().unwrap().title=="Coast Radio");
                anyhow::ensure!(radio.track.as_ref().unwrap().artist=="Network Radio");
                cx.update_window(mini.into(),|_,w,cx| {
                    let bounds=cx.global::<twilight_ui::audit::NativeUiAudit>().elements["mp-seek"][0];
                    let position=gpui::point(px(bounds[0]+bounds[2]*0.25),px(bounds[1]+bounds[3]/2.));
                    w.dispatch_event(gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                        button:gpui::MouseButton::Left,position,click_count:1,..Default::default()
                    }),cx);
                    w.dispatch_event(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                        button:gpui::MouseButton::Left,position,click_count:1,..Default::default()
                    }),cx);
                })?;
                let mini_seek=commands.lock().unwrap().iter().find_map(|command| {
                    if let MiniPlayerCommand::Seek{value}=command {Some(*value)} else {None}
                }).ok_or_else(||anyhow::anyhow!("standalone mini did not dispatch its finite radio seek"))?;
                anyhow::ensure!((mini_seek-6.).abs()<0.3,"unexpected mini seek position: {mini_seek}");
                let restored=cx.update(|cx| {
                    let mut o=main_window_options(cx);o.show=false;o.focus=false;
                    cx.open_window_sync(o,|w,cx|cx.new(|cx|TwilightDesktopApp::new(None,w,cx)))
                })?;
                frame(restored,cx).await?;
                let after=restored.update(cx,|v,_,cx|v.current_mini_snapshot(cx))?;
                anyhow::ensure!(after.track==radio.track && after.is_live==radio.is_live,
                    "restoring main window changed companion metadata");
                restored.update(cx,|v,_,cx|v.handle_mini_command(MiniPlayerCommand::Seek{value:mini_seek},cx))?;
                // Seek runs on the session's audio worker, after the UI intent is projected.
                let deadline = Instant::now() + Duration::from_secs(3);
                let dispatched_position = loop {
                    let position = rt.app().playback().snapshot().clock.position;
                    if (position - mini_seek).abs() < 0.01 {
                        break position;
                    }
                    anyhow::ensure!(Instant::now() < deadline,
                        "mini seek did not reach {mini_seek}s; playback remained at {position}s");
                    cx.background_executor().timer(Duration::from_millis(10)).await;
                };
                restored.update(cx, |v, _, cx| {
                    let before = v.audio_lane.latest();
                    v.seek_ratio(0.75, cx);
                    anyhow::ensure!(v.audio_lane.latest() == before, "main LIVE rail queued a seek");
                    Ok::<_, anyhow::Error>(())
                })??;
                anyhow::ensure!((rt.app().playback().snapshot().clock.position-mini_seek).abs()<0.01,
                    "main LIVE rail accepted a seek");
                let mut focused_seek=Vec::new();
                for (duration, start, expected) in [
                    (24.,6.,[6.1,6.2,6.1]),
                    (0.,0.,[0.1,0.2,0.1]),
                ] {
                    mini.update(cx,|v,_,cx| {
                        let mut snapshot=radio.clone();snapshot.duration=duration;snapshot.current_time=start;
                        v.set_state(snapshot,now_epoch_ms() as u64);
                        // Keep a deliberately lagging visual rail to expose a keyboard baseline bug.
                        v.progress_smoother.snap_to(0.);cx.notify();
                    })?;
                    cx.update_window(mini.into(),|_,w,cx| {
                        hidden(w)?;w.simulate_next_frame(cx);w.refresh();w.draw(cx).clear(cx);
                        // Reacquire input focus after restoring the main window, via a real click.
                        let bounds=cx.global::<twilight_ui::audit::NativeUiAudit>().elements["mp-seek"][0];
                        let ratio=if duration>0. {start/duration} else {0.};
                        let position=gpui::point(px(bounds[0]+bounds[2]*ratio as f32),px(bounds[1]+bounds[3]/2.));
                        w.dispatch_event(gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                            button:gpui::MouseButton::Left,position,click_count:1,..Default::default()
                        }),cx);
                        w.dispatch_event(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                            button:gpui::MouseButton::Left,position,click_count:1,..Default::default()
                        }),cx);
                        w.simulate_next_frame(cx);w.refresh();w.draw(cx).clear(cx);
                        Ok::<_,anyhow::Error>(())
                    })??;
                    for (key, expected_position) in ["right","right","left"].into_iter().zip(expected) {
                        commands.lock().unwrap().clear();
                        cx.update_window(mini.into(),|_,w,cx| {
                            let stroke=gpui::Keystroke::parse(key)?;
                            w.dispatch_keystroke(stroke.clone(),cx);
                            w.dispatch_event(gpui::PlatformInput::KeyUp(gpui::KeyUpEvent{keystroke:stroke}),cx);
                            w.simulate_next_frame(cx);w.refresh();w.draw(cx).clear(cx);
                            Ok::<_,anyhow::Error>(())
                        })??;
                        let emitted=commands.lock().unwrap().clone();
                        anyhow::ensure!(emitted.len()==1 && matches!(emitted[0],MiniPlayerCommand::Seek{value} if (value-expected_position).abs()<0.001),
                            "focused mini range duration {duration}, {key}: expected {expected_position}, got {emitted:?}");
                        let (position,percent)=mini.update(cx,|v,_,_|(v.state.current_time,v.raw_progress_percent(now_epoch_ms() as u64)))?;
                        anyhow::ensure!((position-expected_position).abs()<0.001,
                            "focused mini range did not update actual time");
                        if duration==0. {anyhow::ensure!(percent==0.,"unknown-duration Mini must keep its source 0% visual rail");}
                        focused_seek.push(json!({"duration":duration,"key":key,"position":position,"visualPercent":percent}));
                    }
                }
                fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({
                    "hidden":true,"audioEngine":false,"queueStore":"SQLite",
                    "attached":before,"loading":loading,"loadingPlaybackCommands":loading_commands,
                    "detached":detached,"radio":radio,"restored":after,
                    "standaloneMiniSeek":mini_seek,"dispatchedPosition":dispatched_position,"mainLiveRailBlocked":true,
                    "focusedRangeSeeks":focused_seek,
                    "scope":"Production queue projection and real window lifecycle; audio transport is verified separately."
                }))?)?;
                restored.update(cx,|_,w,_|w.remove_window())?;
                let mut companions=companions;cx.update(|cx|companions.close(cx));
                rt.app().prepare_shutdown()?;
                Ok::<_,anyhow::Error>(())
            }.await;
            *done.lock().unwrap()=Some(result);cx.update(|cx|cx.quit());
        }).detach();
    });
    returned
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("no companion receipt"))?
}
