//! Actual hidden Dynamic Island HWND, recorded host commands and adversarial state pushes.
use anyhow::{Context as _, ensure};
use gpui::{AppContext as _, AsyncApp, MouseButton, PlatformInput, WindowHandle, point, px};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use twilight_windows::{
    DynamicIslandCallbacks, DynamicIslandCollapsedContent, DynamicIslandConfig,
    DynamicIslandExpandTrigger, DynamicIslandLyricLine, DynamicIslandLyricsPayload,
    DynamicIslandMotion, DynamicIslandWindow, LogicalRect, MiniPlayerCommand,
    MiniPlayerStateSnapshot, MiniPlayerTrackSnapshot,
};

type Handle = WindowHandle<DynamicIslandWindow>;
type Commands = Arc<Mutex<Vec<MiniPlayerCommand>>>;
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

fn hidden(window: &gpui::Window) -> anyhow::Result<()> {
    let hwnd = twilight_app::capture::extract_window_hwnd(window).context("missing HWND")?;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsWindowVisible};
    ensure!(
        !unsafe { IsWindowVisible(hwnd) }.as_bool(),
        "probe window became visible"
    );
    ensure!(
        unsafe { GetForegroundWindow() } != hwnd,
        "probe window stole focus"
    );
    Ok(())
}
async fn frame(h: Handle, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..4 {
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .clear();
            w.simulate_next_frame(cx);
            w.refresh();
            w.draw(cx).clear(cx);
            Ok::<_, anyhow::Error>(())
        })??;
        cx.background_executor()
            .timer(Duration::from_millis(35))
            .await;
    }
    Ok(())
}
async fn snap(
    h: Handle,
    commands: &Commands,
    out: &Path,
    name: &str,
    cx: &mut AsyncApp,
) -> anyhow::Result<Value> {
    frame(h, cx).await?;
    let state = h.update(
        cx,
        |v, _, _| json!({"state":v.state,"expanded":v.expanded,"volumeOpen":v.volume_menu_open}),
    )?;
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let image = w.render_to_image()?;
        ensure!(image.dimensions() == (372, 176), "wrong island viewport: {:?}", image.dimensions());
        image.save(out.join(format!("gpui-{name}.png")))?;
        let record=json!({"name":name,"state":state["state"],"expanded":state["expanded"],"volumeOpen":state["volumeOpen"],
            "commands":*commands.lock().unwrap(),"geometry":cx.global::<twilight_ui::audit::NativeUiAudit>().elements});
        fs::write(out.join(format!("{name}.json")),serde_json::to_vec_pretty(&record)?)?;
        Ok(record)
    })?
}
fn bounds(id: &str, cx: &AsyncApp) -> anyhow::Result<[f32; 4]> {
    cx.update(|cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get(id)
            .and_then(|v| v.first())
            .copied()
            .with_context(|| format!("missing input target {id}"))
    })
}
fn pointer(
    h: Handle,
    position: gpui::Point<gpui::Pixels>,
    kind: &str,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let event = match kind {
            "down" => PlatformInput::MouseDown(gpui::MouseDownEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            "up" => PlatformInput::MouseUp(gpui::MouseUpEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            _ => PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position,
                pressed_button: if kind == "drag" {
                    Some(MouseButton::Left)
                } else {
                    None
                },
                ..Default::default()
            }),
        };
        w.dispatch_event(event, cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn click(h: Handle, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let b = bounds(id, cx)?;
    let p = point(px(b[0] + b[2] * 0.5), px(b[1] + b[3] * 0.5));
    pointer(h, p, "move", cx)?;
    pointer(h, p, "down", cx)?;
    pointer(h, p, "up", cx)?;
    frame(h, cx).await
}
fn push(
    h: Handle,
    cx: &mut AsyncApp,
    change: impl FnOnce(&mut MiniPlayerStateSnapshot),
) -> anyhow::Result<()> {
    h.update(cx, |v, _, cx| {
        let mut state = v.state.clone();
        change(&mut state);
        v.set_state(state, now_ms());
        cx.notify();
    })?;
    Ok(())
}
fn key(h: Handle, name: &'static str, down: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let keystroke = gpui::Keystroke::parse(name)?;
        w.dispatch_event(
            if down {
                PlatformInput::KeyDown(gpui::KeyDownEvent {
                    keystroke,
                    is_held: false,
                    prefer_character_input: false,
                })
            } else {
                PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke })
            },
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}

async fn motion_phase(
    h: Handle,
    commands: &Commands,
    out: &Path,
    name: &str,
    now: std::time::Instant,
    cx: &mut AsyncApp,
) -> anyhow::Result<Value> {
    let pose = h.update(cx, |v, _, cx| {
        let pose = v.capture_motion_at(now);
        cx.notify();
        pose
    })?;
    let mut record = snap(h, commands, out, name, cx).await?;
    record["motion"] = pose;
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&record)?,
    )?;
    Ok(record)
}

async fn motion_suite(
    h: Handle,
    commands: &Commands,
    out: &Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let start = std::time::Instant::now();
    let mut records = Vec::new();
    h.update(cx, |v, _, cx| {
        v.config.components.collapsed_content = DynamicIslandCollapsedContent::Track;
        v.config.behavior.motion = DynamicIslandMotion::Normal;
        v.capture_motion_at(start);
        v.set_expanded(true, start);
        cx.notify();
    })?;
    for ms in [0, 80, 160, 240, 320, 460, 520] {
        records.push(
            motion_phase(
                h,
                commands,
                out,
                &format!("expand-{ms}"),
                start + Duration::from_millis(ms),
                cx,
            )
            .await?,
        );
    }
    let close = start + Duration::from_secs(2);
    h.update(cx, |v, _, cx| {
        v.set_expanded(false, close);
        cx.notify();
    })?;
    // Closing fades the panel (160 ms), shrinks the shell (440 ms), then fades in the pill (220 ms).
    for ms in [0, 80, 160, 300, 440, 520, 700, 820] {
        records.push(
            motion_phase(
                h,
                commands,
                out,
                &format!("collapse-{ms}"),
                close + Duration::from_millis(ms),
                cx,
            )
            .await?,
        );
    }
    ensure!(bounds("island-summary-title", cx)?[2] > 0., "missing title after collapse");
    let reopen = start + Duration::from_secs(4);
    h.update(cx, |v, _, cx| {
        v.set_expanded(true, reopen);
        cx.notify();
    })?;
    records.push(
        motion_phase(
            h,
            commands,
            out,
            "interrupt-open-160",
            reopen + Duration::from_millis(160),
            cx,
        )
        .await?,
    );
    let reverse = reopen + Duration::from_millis(160);
    h.update(cx, |v, _, cx| {
        v.set_expanded(false, reverse);
        cx.notify();
    })?;
    for (name, ms) in [
        ("interrupt-close-0", 0),
        ("interrupt-close-80", 80),
        ("interrupt-close-finished", 820),
    ] {
        records.push(
            motion_phase(
                h,
                commands,
                out,
                name,
                reverse + Duration::from_millis(ms),
                cx,
            )
            .await?,
        );
    }
    ensure!(bounds("island-summary-title", cx)?[2] > 0., "missing title after reversal");
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(&json!({
            "hidden":true,"audioEngine":false,"scope":"Real GPUI HWND; production motion clocks pinned to original CSS elapsed times in the visual-tests build.","records":records
        }))?,
    )?;
    Ok(())
}
fn main() -> anyhow::Result<()> {
    let out = std::path::PathBuf::from(
        std::env::args_os()
            .nth(1)
            .context("expected new output directory")?,
    );
    fs::create_dir(&out)?;
    unsafe {
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let result = Arc::new(Mutex::new(None));
    let done = result.clone();
    gpui_platform::application().run(move|cx| {
        gpui_tokio::init(cx);cx.set_quit_mode(gpui::QuitMode::Explicit);
        cx.spawn(async move|cx| {
            let run=async {
                cx.update(|cx| {
                    twilight_app::fonts::register_bundled_fonts(cx)?;
                    twilight_ui::ActiveThemeState::init_global(cx);
                    cx.set_global(twilight_ui::audit::NativeUiAudit::default());Ok::<_,anyhow::Error>(())
                })?;
                let commands:Commands=Arc::new(Mutex::new(Vec::new()));let sink=commands.clone();
                let h=cx.update(|cx| {
                    let mut config=DynamicIslandConfig::default();
                    config.behavior.motion=DynamicIslandMotion::Off;
                    config.behavior.expand_trigger=DynamicIslandExpandTrigger::Click;
                    let display=LogicalRect::new(0,0,1280,800);
                    let mut options=DynamicIslandWindow::window_options(&config,display);options.show=false;options.focus=false;
                    cx.open_window_sync(options,|_,cx| cx.new(|_| {
                        let mut v=DynamicIslandWindow::new(config,display,DynamicIslandCallbacks {
                            on_command:Some(Arc::new(move|c|sink.lock().unwrap().push(c))),..Default::default()
                        });
                        v.set_state(MiniPlayerStateSnapshot {
                            track:Some(MiniPlayerTrackSnapshot{id:"island-track".into(),title:"Night Listening".into(),artist:"Echo Quartet".into(),album:"Sessions".into(),..Default::default()}),
                            current_time:30.,duration:180.,volume:0.72,favorite_available:true,dominant_color:"#8fa8b5".into(),..Default::default()
                        },now_ms());
                        v.lyrics=DynamicIslandLyricsPayload{track_id:Some("island-track".into()),lines:vec![
                            DynamicIslandLyricLine{time:Some(0.),original:"Opening".into(),translation:None,romanization:None},
                            DynamicIslandLyricLine{time:Some(20.),original:"The city is quiet".into(),translation:Some("城市已经安静".into()),romanization:None},
                            DynamicIslandLyricLine{time:Some(60.),original:"Across the water".into(),translation:Some("越过水面".into()),romanization:None},
                        ]};v
                    }))
                })?;
                let hwnd=h.update(cx,|_,w,_|twilight_app::capture::extract_window_hwnd(w).unwrap().0 as usize)?;
                for (width,height) in [(373,177),(372,176)] {
                    cx.background_executor().spawn(async move {
                        twilight_app::app_controller::settings_navigation_probe::size_hidden(hwnd,width,height)
                    }).await?;
                    cx.background_executor().timer(Duration::from_millis(60)).await;
                }
                if std::env::var_os("TWILIGHT_ISLAND_MOTION_PROBE").is_some() {
                    return motion_suite(h,&commands,&out,cx).await;
                }
                let mut records=Vec::new();
                for (name,content) in [("collapsed-artwork",DynamicIslandCollapsedContent::Artwork),("collapsed-track",DynamicIslandCollapsedContent::Track),("collapsed-lyric",DynamicIslandCollapsedContent::Lyric)] {
                    h.update(cx,|v,_,cx|{v.config.components.collapsed_content=content;cx.notify();})?;
                    records.push(snap(h,&commands,&out,name,cx).await?);
                    ensure!(bounds("island-summary-title",cx).is_ok()==(content!=DynamicIslandCollapsedContent::Artwork),"wrong compact copy for {name}");
                }
                h.update(cx,|v,_,cx|{v.config.components.cover=false;v.config.components.collapsed_content=DynamicIslandCollapsedContent::Artwork;cx.notify();})?;
                records.push(snap(h,&commands,&out,"collapsed-without-cover",cx).await?);
                ensure!(bounds("island-summary-title",cx)?[2]>0.,"empty pill without artwork");
                h.update(cx,|v,_,cx|{v.config.components.cover=true;cx.notify();})?;
                click(h,"island-summary",cx).await?;
                ensure!(h.update(cx,|v,_,_|v.expanded)?,"summary click did not expand");
                records.push(snap(h,&commands,&out,"expanded-timed",cx).await?);
                let title_height=bounds("island-title",cx)?[3];
                h.update(cx,|v,_,cx|{v.config.appearance.font_scale=130;cx.notify();})?;
                records.push(snap(h,&commands,&out,"expanded-large-text",cx).await?);
                ensure!(bounds("island-title",cx)?[3]>title_height,"font scale did not resize the title");
                let lyric=bounds("island-lyric",cx)?;
                ensure!(lyric[1]+lyric[3]<=bounds("island-seek",cx)?[1],"enlarged text overlaps the timeline");
                h.update(cx,|v,_,cx|{v.config.appearance.font_scale=100;cx.notify();})?;
                h.update(cx,|v,_,cx|{v.lyrics.lines=vec![DynamicIslandLyricLine{time:None,original:"Untimed text".into(),translation:None,romanization:None}];cx.notify();})?;
                records.push(snap(h,&commands,&out,"expanded-untimed",cx).await?);
                push(h,cx,|s|s.is_loading=true)?;frame(h,cx).await?;
                commands.lock().unwrap().clear();click(h,"island-play",cx).await?;
                ensure!(commands.lock().unwrap().is_empty(),"loading play accepted input");
                records.push(snap(h,&commands,&out,"loading",cx).await?);
                push(h,cx,|s|{s.is_loading=false;s.current_time=30.;})?;frame(h,cx).await?;
                commands.lock().unwrap().clear();
                let b=bounds("island-seek",cx)?;
                let thumb_half=0.8 * 372. / 100. * 0.5;
                // Same range values in each renderer's actual track geometry, including the thumb.
                let p=|ratio:f32|point(px(b[0]+thumb_half+(b[2]-2.*thumb_half)*ratio),px(b[1]+b[3]*0.5));
                pointer(h,p(44.5/180.),"down",cx)?;frame(h,cx).await?;
                pointer(h,p(0.6),"drag",cx)?;frame(h,cx).await?;
                let held_seek=h.update(cx,|v,_,_|v.state.current_time)?;
                let held_count=commands.lock().unwrap().len();
                ensure!(held_count>=2,"drag did not dispatch before release");
                ensure!((held_seek-108.).abs()<0.001,"unexpected held position {held_seek}");
                push(h,cx,|s|s.current_time=1.)?;
                ensure!(h.update(cx,|v,_,_|v.state.current_time)?==held_seek,"seek snapped to stale host push");
                records.push(snap(h,&commands,&out,"seek-held-stale-push",cx).await?);
                pointer(h,p(0.6),"up",cx)?;
                ensure!(commands.lock().unwrap().len()==held_count,"release duplicated seek");
                push(h,cx,|s|s.current_time=62.)?;
                ensure!(h.update(cx,|v,_,_|v.state.current_time)?==62.,"release did not resume host updates");
                records.push(snap(h,&commands,&out,"seek-released",cx).await?);
                commands.lock().unwrap().clear();
                click(h,"island-prev",cx).await?;
                ensure!(commands.lock().unwrap().clone()==vec![MiniPlayerCommand::Previous],"previous command mismatch");
                records.push(snap(h,&commands,&out,"previous",cx).await?);
                commands.lock().unwrap().clear();
                click(h,"island-next",cx).await?;
                ensure!(commands.lock().unwrap().clone()==vec![MiniPlayerCommand::Next],"next command mismatch");
                records.push(snap(h,&commands,&out,"next",cx).await?);
                commands.lock().unwrap().clear();
                click(h,"island-fav",cx).await?;
                ensure!(*commands.lock().unwrap()==[MiniPlayerCommand::ToggleFavorite],"favorite command mismatch");
                click(h,"island-vol",cx).await?;
                records.push(snap(h,&commands,&out,"volume-open",cx).await?);
                commands.lock().unwrap().clear();
                let b=bounds("island-volume-slider",cx)?;
                let vp=point(px(b[0]+5.5+(b[2]-11.)*0.38),px(b[1]+b[3]*0.5));
                ensure!(vp.x>=px(b[0]) && vp.x<=px(b[0]+b[2]) && vp.y>=px(b[1]) && vp.y<=px(b[1]+b[3]),"reference volume input misses native control");
                pointer(h,vp,"down",cx)?;frame(h,cx).await?;
                let held_volume=h.update(cx,|v,_,_|v.state.volume)?;let volume_count=commands.lock().unwrap().len();
                ensure!((held_volume-0.38).abs()<0.00001 && volume_count==1,
                    "unexpected volume input {held_volume} for actual rounded rail {b:?}");
                push(h,cx,|s|s.volume=0.9)?;
                ensure!(h.update(cx,|v,_,_|v.state.volume)?==held_volume,"volume snapped to stale host push");
                records.push(snap(h,&commands,&out,"volume-held-stale-push",cx).await?);
                pointer(h,vp,"up",cx)?;
                ensure!(commands.lock().unwrap().len()==volume_count,"release duplicated volume");
                push(h,cx,|s|s.volume=0.72)?;frame(h,cx).await?;
                click(h,"island-mute",cx).await?;
                ensure!(h.update(cx,|v,_,_|v.state.volume)?==0.,"mute failed");
                records.push(snap(h,&commands,&out,"muted",cx).await?);
                click(h,"island-mute",cx).await?;
                ensure!(h.update(cx,|v,_,_|v.state.volume)?==0.72,"unmute failed");
                key(h,"escape",true,cx)?;key(h,"escape",false,cx)?;
                ensure!(!h.update(cx,|v,_,_|v.volume_menu_open)?,"Escape did not close volume");
                records.push(snap(h,&commands,&out,"volume-closed",cx).await?);
                // Chromium range emits change on keydown, ending its optimistic drag immediately.
                let b=bounds("island-seek",cx)?;let p=point(px(b[0]+b[2]*0.5),px(b[1]+b[3]*0.5));
                pointer(h,p,"down",cx)?;pointer(h,p,"up",cx)?;frame(h,cx).await?;
                push(h,cx,|s|s.current_time=62.)?;frame(h,cx).await?;
                commands.lock().unwrap().clear();key(h,"right",true,cx)?;frame(h,cx).await?;
                ensure!((h.update(cx,|v,_,_|v.state.current_time)?-62.1).abs()<1e-6,"focused keyboard step mismatch");
                push(h,cx,|s|s.current_time=2.)?;
                ensure!(h.update(cx,|v,_,_|v.state.current_time)?==2.,"keyboard change incorrectly kept the host update blocked");
                key(h,"right",false,cx)?;push(h,cx,|s|s.current_time=64.)?;
                ensure!(h.update(cx,|v,_,_|v.state.current_time)?==64.,"key release did not resume pushes");
                let keyboard_commands=commands.lock().unwrap().clone();
                push(h,cx,|s|s.current_time=62.)?;
                let baseline_play=bounds("island-play",cx)?;
                for (name,components) in [
                    ("only-play-control", twilight_windows::DynamicIslandComponentsConfig {favorite:false,skip:false,volume:false,..Default::default()}),
                    ("without-cover",twilight_windows::DynamicIslandComponentsConfig {cover:false,..Default::default()}),
                    ("without-visualizer",twilight_windows::DynamicIslandComponentsConfig {visualizer:false,..Default::default()}),
                ] {
                    h.update(cx,|v,_,cx|{v.config.components=components;cx.notify();})?;
                    records.push(snap(h,&commands,&out,name,cx).await?);
                    let play=bounds("island-play",cx)?;
                    ensure!((play[0]-baseline_play[0]).abs()<0.1,"hidden component moved play control");
                }
                fs::write(out.join("receipt.json"),serde_json::to_vec_pretty(&json!({
                    "hidden":true,"audioEngine":false,"scope":"Real GPUI HWND and process-local input; commands recorded at the production companion callback.",
                    "heldSeek":held_seek,"heldVolume":held_volume,"volumePointer":[vp.x.as_f32(),vp.y.as_f32()],
                    "inputMapping":"Pointers target the original accepted range values within each renderer's actual track minus thumb travel; GPUI logical coordinates retain fractions.",
                    "keyboardCommands":keyboard_commands,"records":records
                }))?)?;
                Ok::<_,anyhow::Error>(())
            }.await;
            *done.lock().unwrap()=Some(run);cx.update(|cx|cx.quit());
        }).detach();
    });
    result
        .lock()
        .unwrap()
        .take()
        .context("island probe did not complete")?
}
