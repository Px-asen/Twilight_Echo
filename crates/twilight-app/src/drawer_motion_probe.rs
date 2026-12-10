use super::*;
use gpui::{AsyncApp, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
use serde_json::{Value, json};
use std::path::Path;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

type H = WindowHandle<TwilightDesktopApp>;

pub(super) fn input(h: H, pos: gpui::Point<gpui::Pixels>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: pos,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position: pos,
                button: gpui::MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position: pos,
                button: gpui::MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
    })?;
    Ok(())
}
pub(super) fn click(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let b = cx
        .update(|cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|b| b.first())
                .copied()
        })
        .ok_or_else(|| anyhow::anyhow!("missing {id}"))?;
    input(
        h,
        gpui::point(px(b[0] + b[2] * 0.5), px(b[1] + b[3] * 0.5)),
        cx,
    )
}

async fn capture(
    h: H,
    kind: &str,
    phase: &str,
    reverse: bool,
    out: &Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<Vec<Value>> {
    let clock = Instant::now();
    let mut frames = Vec::new();
    let mut requested = false;
    let name = format!("motion-drawer-{kind}");
    loop {
        let (s,image)=cx.update_window(h.into(),|_,w,cx|{
            anyhow::ensure!(w.is_visible() && unsafe{GetForegroundWindow()}!=crate::capture::extract_window_hwnd(w).unwrap(),"fixture must stay away from foreground");
            w.refresh();w.draw(cx).clear(cx);
            let a=cx.global::<twilight_ui::audit::NativeUiAudit>();
            let state:Value=serde_json::from_str(a.values.get(&name).ok_or_else(||anyhow::anyhow!("missing {name}; {:?}",a.elements.keys().filter(|k|k.starts_with("pb-")).collect::<Vec<_>>()))?)?;
            let bars=a.elements.get("volume-drawer");
            let v=json!({"elapsed":clock.elapsed().as_secs_f64()*1000.,"state":state,"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],"scale":w.scale_factor(),"volumeBounds":bars,"queueBounds":a.elements.get("queue-drawer-panel"),"hifiBounds":a.elements.get("hifi-contents")});
            Ok::<_,anyhow::Error>((v,w.render_to_image()?))
        })??;
        let p = s["state"]["opacity"].as_f64().unwrap();
        if reverse && !requested && s["state"]["inert"] == true && p > 0.04 && p < 0.99 {
            click(h, &format!("pb-{kind}"), cx)?;
            requested = true;
        }
        frames.push((s, image));
        if clock.elapsed() > Duration::from_millis(750) {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(6))
            .await;
    }
    let mut records = Vec::new();
    for (i, (mut s, image)) in frames.into_iter().enumerate() {
        let f = format!("{kind}-{phase}-{i:02}.png");
        image.save(out.join(&f))?;
        s["file"] = f.into();
        records.push(s);
    }
    fs::write(
        out.join(format!("{kind}-{phase}.json")),
        serde_json::to_vec_pretty(&records)?,
    )?;
    Ok(records)
}
pub(super) async fn resize(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let (raw, scale) = cx.update_window(h.into(), |_, w, _| {
        (
            crate::capture::extract_window_hwnd(w).unwrap().0 as usize,
            w.scale_factor(),
        )
    })?;
    let (mut x, mut y) = (
        (1040. * scale).round() as i32,
        (720. * scale).round() as i32,
    );
    for _ in 0..3 {
        cx.background_executor()
            .spawn(async move { super::settings_navigation_probe::size_hidden(raw, x, y) })
            .await?;
        cx.update_window(h.into(), |_, w, cx| w.bounds_changed(cx))?;
        cx.background_executor()
            .timer(Duration::from_millis(70))
            .await;
        let sz = cx.update_window(h.into(), |_, w, _| w.viewport_size())?;
        let (dx, dy) = (1040. - sz.width.as_f32(), 720. - sz.height.as_f32());
        if dx.abs() < 1. && dy.abs() < 1. {
            return Ok(());
        }
        x += (dx * scale).round() as i32;
        y += (dy * scale).round() as i32;
    }
    anyhow::bail!("window did not reach 1040 x 720")
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let profile = tempfile::tempdir_in(&out)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", profile.path());
    }
    let result = Arc::new(Mutex::new(None));
    let receipt = result.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        cx.spawn(async move |cx| {
            let run = async {
                let h = cx.update(|cx| {
                    let mut o = main_window_options(cx);
                    o.show = false;
                    o.focus = false;
                    cx.open_window_sync(o, |w, cx| cx.new(|cx| TwilightDesktopApp::new(None, w, cx)))
                })?;
                h.update(cx, |v, w, cx| {
                    crate::capture::present_motion_fixture(w, 1040., 720.)?;
                    v.dialogs_host
                        .update(cx, |d, _| d.model.active_dialog = None);
                    v.shell.update(cx, |s, cx| {
                        let m = &mut s.model;
                        m.playback.track_id = Some("a1".into());
                        m.playback.title = "01 · Daybreak".into();
                        m.playback.artist = "Mira Chen".into();
                        m.playback.volume = 0.;
                        m.playback.muted = false;
                        m.playback.duration_sec = 183.;
                        m.playback.album = "Glass Hours".into();
                        m.hifi.sample_rate_hz = 48000;
                        m.hifi.bit_depth = 16;
                        m.queue.open = false;
                        m.hifi.open = false;
                        m.volume_drawer_open = false;
                        m.bar_motion_ms = 280;
                        let entries: Vec<(String,String,String,String,u32,u16,u32)> = serde_json::from_str(include_str!("../../../scripts/fixtures/catalog-table-tracks.json")).unwrap();
                        m.queue.current_index = Some(0);
                        m.queue.rows = entries.into_iter().enumerate().map(|(index,(id,title,artist,_,_,_,_))| twilight_shell::view_model::QueueRowViewModel {
                            unavailable:false,index,queue_entry_id:format!("occ-{id}"),track_id:id,title,artist,cover_url:None,
                        }).collect();
                        m.queue.total = m.queue.rows.len();
                        s.queue_rows = None;
                        cx.notify();
                    });
                    Ok::<_, anyhow::Error>(())
                })??;
                cx.background_executor()
                    .timer(Duration::from_millis(220))
                    .await;
                resize(h, cx).await?;
                cx.update_window(h.into(), |_, w, cx| {
                    w.refresh();
                    w.draw(cx).clear(cx);
                })?;
                let middle = |s: &Value| {
                    s["state"]["opacity"]
                        .as_f64()
                        .is_some_and(|a| a > 0.01 && a < 0.99)
                };
                let mut counts = serde_json::Map::new();
                for kind in ["volume", "queue", "hifi"] {
                    for opening in [true, false] {
                        if kind=="hifi" && !opening {
                            input(h,gpui::point(px(35.),px(420.)),cx)?;
                        } else { click(h, &format!("pb-{kind}"), cx)?; }
                        let phase = if opening { "enter" } else { "leave" };
                        let frames = capture(h, kind, phase, false, &out, cx).await?;
                        let mid = frames
                            .iter()
                            .filter(|f| {
                                middle(f)
                                    && f["state"]["open"] == opening
                                    && f["state"]["inert"] == !opening
                            })
                            .count();
                        anyhow::ensure!(
                            mid > 0,
                            "{kind} {phase} lacks an intermediate moving frame"
                        );
                        let last = &frames.last().unwrap()["state"];
                        anyhow::ensure!(
                            last["moving"] == false && last["open"] == opening,
                            "{kind} {phase} endpoint: {last}"
                        );
                        counts.insert(format!("{kind}-{phase}"), mid.into());
                    }
                }
                click(h, "pb-volume", cx)?;
                cx.background_executor()
                    .timer(Duration::from_millis(430))
                    .await;
                click(h, "pb-volume", cx)?;
                let rev = capture(h, "volume", "reverse", true, &out, cx).await?;
                anyhow::ensure!(
                    rev.iter().any(|s| middle(s) && s["state"]["inert"] == true)
                        && rev.last().unwrap()["state"]["open"] == true,
                    "reversal"
                );
                click(h, "pb-hifi", cx)?;
                cx.background_executor()
                    .timer(Duration::from_millis(380))
                    .await;
                let exclusive = h.update(cx, |v, _, cx| {
                    let m = &v.shell.read(cx).model;
                    m.hifi.open && !m.volume_drawer_open && !m.queue.open
                })?;
                anyhow::ensure!(exclusive, "panels overlap logically");
                h.update(cx, |v,w,cx|v.handle_shell_action(twilight_shell::view_model::ShellAction::ToggleVolumeDrawer,w,cx))?;
                cx.background_executor()
                    .timer(Duration::from_millis(390))
                    .await;
                let exclusive = h.update(cx, |v, _, cx| {
                    let m = &v.shell.read(cx).model;
                    !m.hifi.open && m.volume_drawer_open && !m.queue.open
                })?;
                anyhow::ensure!(exclusive, "speaker does not replace HiFi");
                let old_menu=h.update(cx,|v,_,cx|v.shell.read(cx).model.menu_open)?;
                click(h, "tb-menu", cx)?;
                cx.background_executor()
                    .timer(Duration::from_millis(320))
                    .await;
                anyhow::ensure!(
                    !h.update(cx, |v, _, cx| v.shell.read(cx).model.volume_drawer_open)?,
                    "outside pointer failed to dismiss volume"
                );
                anyhow::ensure!(old_menu != h.update(cx,|v,_,cx|v.shell.read(cx).model.menu_open)?, "volume dismissal swallowed the toolbar click");
                for (ms, phase) in [(120, "reduced"), (0, "off")] {
                    h.update(cx, |v, _, cx| {
                        v.shell.update(cx, |s, cx| {
                            s.model.bar_motion_ms = ms;
                            cx.notify();
                        })
                    })?;
                    click(h, "pb-queue", cx)?;
                    let r = capture(h, "queue", phase, false, &out, cx).await?;
                    anyhow::ensure!(
                        r.iter().all(|s| s["state"]["offset"] == 0.),
                        "policy leaked translation"
                    );
                    if ms == 120 {
                        anyhow::ensure!(r.iter().any(middle), "reduced needs opacity");
                    } else {
                        anyhow::ensure!(
                            r.iter().all(|s| s["state"]["moving"] == false),
                            "off animated"
                        );
                    }
                    click(h, "pb-queue", cx)?;
                    cx.background_executor()
                        .timer(Duration::from_millis(220))
                        .await;
                }
                fs::write(out.join("result.json"), serde_json::to_vec_pretty(&counts)?)?;
                Ok::<_, anyhow::Error>(())
            }
            .await;
            *result.lock().unwrap() = Some(run);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    receipt
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("probe did not finish"))?
}
