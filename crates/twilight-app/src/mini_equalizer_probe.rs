#[path="mini_art_probe.rs"] mod art;
#[path="mini_marquee_probe.rs"]
mod marquee;
use super::*;
use twilight_windows::{
    EqualizerCaptureTime, LogicalRect, MiniPlayerSettings, MiniPlayerStateSnapshot,
    MiniPlayerWindow,
};
pub(super) async fn exercise(out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let heart = std::env::var_os("TWILIGHT_GPUI_MINI_FAVORITE").is_some();
    let track: MiniPlayerStateSnapshot = serde_json::from_value(
        json!({"track":{"id":"tide-eq","title":"夜间调频","artist":"Tide Radio","album":"Meridian"},"isPlaying":true,"duration":200,"currentTime":20,"queueLength":1,"queueIndex":0}),
    )?;
    let swap=std::env::var_os("TWILIGHT_GPUI_MINI_META_SWAP").is_some();
    let art=std::env::var_os("TWILIGHT_GPUI_MINI_ART_SWAP").is_some();
    let initial=track.clone();
    let commands = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let hits = commands.clone();
    let returned=commands.clone();
    let mini = cx.update(|cx| {
        let settings = MiniPlayerSettings::default();
        let area = LogicalRect::new(0, 0, 1200, 850);
        let mut opt = MiniPlayerWindow::window_options(&settings, area);
        opt.show = false;
        opt.focus = false;
        cx.open_window_sync(opt, |_, cx| {
            cx.new(|_| {
                let mut player=MiniPlayerWindow::new(
                    settings,
                    area,
                    twilight_windows::MiniPlayerCallbacks {
                        on_return_to_main:art.then(||Arc::new(move||{returned.fetch_add(1,std::sync::atomic::Ordering::Relaxed);}) as Arc<dyn Fn()+Send+Sync>),
                        on_command: (heart || swap).then(|| {
                            Arc::new(move |c| {
                                if (heart && c == twilight_windows::MiniPlayerCommand::ToggleFavorite) || (swap && c == twilight_windows::MiniPlayerCommand::Next) {
                                    hits.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                }
                            })
                                as twilight_windows::MiniPlayerCommandCallback
                        }),
                        ..Default::default()
                    },
                );player.set_state(initial,0);player
            })
        })
    })?;
    mini.update(cx, |_, w, _| {
        crate::capture::present_motion_fixture(w, 440., 184.)
    })??;
    resize(mini, 440., 184., cx).await?;
    if art {return art::exercise(mini,out,track,commands,cx).await;}
    if swap {return marquee::switch_tracks(mini,out,track,commands,cx).await;}
    if std::env::var_os("TWILIGHT_GPUI_MINI_MARQUEE").is_some() { return marquee::exercise(mini,out,track,cx).await; }
    if heart {
        return favorite(mini, out, track, commands, cx).await;
    }
    use twilight_core::MotionPreference::*;
    let mut receipts = serde_json::Map::new();
    for (name, playing, mode, t) in [
        ("playing-0", true, Full, 0.),
        ("playing-330", true, Full, 330.),
        ("playing-720", true, Full, 720.),
        ("paused", false, Full, 0.),
        ("reduced", true, Reduced, 0.),
        ("off", true, Off, 0.),
    ] {
        mini.update(cx, |v, _, cx| {
            let mut s = track.clone();
            s.is_playing = playing;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as u64;
            v.set_state(s, now);
            v.set_motion_preference(mode, false);
            cx.set_global(EqualizerCaptureTime(t));
            cx.notify();
        })?;
        cx.background_executor()
            .timer(Duration::from_millis(350))
            .await;
        let (r,img)=cx.update_window(mini.into(),|_,w,cx|{
            w.refresh();w.draw(cx).clear(cx);let a=cx.global::<twilight_ui::audit::NativeUiAudit>();
            let b:Vec<_>=(0..3).filter_map(|i|a.elements.get(&format!("mini-eq-ink-{i}")).and_then(|v|v.first()).copied()).collect();anyhow::ensure!(b.len()==3,"mini did not paint all three LEDs");
            Ok::<_,anyhow::Error>((json!({"bars":b,"scale":w.scale_factor(),"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()]}),w.render_to_image()?))
        })??;
        img.save(out.join(format!("{name}.png")))?;
        receipts.insert(name.into(), r);
    }
    fs::write(
        out.join("mini-equalizer.json"),
        serde_json::to_vec_pretty(&receipts)?,
    )?;
    Ok(())
}

async fn favorite(
    mini: gpui::WindowHandle<MiniPlayerWindow>,
    out: &Path,
    base: MiniPlayerStateSnapshot,
    commands: Arc<std::sync::atomic::AtomicUsize>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
    use std::sync::atomic::Ordering;
    use twilight_core::MotionPreference::*;
    use twilight_windows::mini_player::FavoriteCaptureClock;
    type Mini = gpui::WindowHandle<MiniPlayerWindow>;
    fn draw(h: Mini, t: f64, cx: &mut AsyncApp) -> anyhow::Result<()> {
        cx.update_window(h.into(), |_, w, cx| {
            cx.set_global(FavoriteCaptureClock(t));
            w.refresh();
            w.draw(cx).clear(cx);
        })?;
        Ok(())
    }
    fn sample(
        h: Mini,
        path: &Path,
        label: &str,
        t: f64,
        results: &mut serde_json::Map<String, serde_json::Value>,
        cx: &mut AsyncApp,
    ) -> anyhow::Result<serde_json::Value> {
        draw(h, t, cx)?;
        let (v, img) = cx.update_window(h.into(), |_, w, cx| {
            let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
            let mut state: serde_json::Value = serde_json::from_str(&a.values["mini-favorite"])?;
            state["button"] = json!(a.elements["mini-favorite-hit"][0]);
            state["dpi"] = json!(w.scale_factor());
            Ok::<_, anyhow::Error>((state, w.render_to_image()?))
        })??;
        img.save(path.join(format!("{label}.png")))?;
        results.insert(label.into(), v.clone());
        Ok(v)
    }
    fn input(h: Mini, down: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
        physical(h, down, None, cx)
    }
    fn physical(
        h: Mini,
        down: bool,
        right_offset: Option<f32>,
        cx: &mut AsyncApp,
    ) -> anyhow::Result<()> {
        cx.update_window(h.into(), |_, w, cx| {
            let r =
                cx.global::<twilight_ui::audit::NativeUiAudit>().elements["mini-favorite-hit"][0];
            let p = gpui::point(
                px(r[0] + right_offset.map_or(r[2] * 0.5, |o| r[2] + o)),
                px(r[1] + r[3] * 0.5),
            );
            if down {
                w.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: p,
                        ..Default::default()
                    }),
                    cx,
                );
                w.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        position: p,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
            } else {
                w.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        position: p,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
            }
        })?;
        Ok(())
    }
    let mut results = serde_json::Map::new();
    let state = |liked: bool, busy: bool, mode, cx: &mut AsyncApp| {
        mini.update(cx, |v, _, cx| {
            let mut s = base.clone();
            s.favorite_available = true;
            s.favorite_loading = busy;
            s.favorite_liked = liked;
            v.set_state(s, 0);
            v.set_motion_preference(mode, false);
            cx.notify();
        })
    };
    state(false, false, Full, cx)?;
    draw(mini, 1000., cx)?;
    let ready = sample(mini, out, "ready", 1100., &mut results, cx)?;
    if std::env::var_os("TWILIGHT_GPUI_MINI_FAVORITE_EDGE").is_some() {
        physical(mini, true, Some(1.), cx)?;
        physical(mini, false, Some(1.), cx)?;
        draw(mini, 1200., cx)?;
        anyhow::ensure!(
            commands.load(Ordering::Relaxed) == 0,
            "point outside the hit target submitted"
        );
        physical(mini, true, Some(-1.), cx)?;
        draw(mini, 1200., cx)?;
        let held = sample(mini, out, "held", 1500., &mut results, cx)?;
        anyhow::ensure!(
            held["press"].as_f64().unwrap() < 0.901 && held["button"] == ready["button"],
            "clipped press near the right edge: {held}"
        );
        physical(mini, false, Some(-1.), cx)?;
        draw(mini, 1500., cx)?;
        let liked = sample(mini, out, "edge-liked", 2000., &mut results, cx)?;
        anyhow::ensure!(
            liked["liked"] == true && commands.load(Ordering::Relaxed) == 1,
            "edge failed to emit precisely one favorite"
        );
        results.insert("edgeCommands".into(), json!({"outsideBy1":0,"insideBy1":1}));
        fs::write(
            out.join("favorite.json"),
            serde_json::to_vec_pretty(&results)?,
        )?;
        return Ok(());
    }
    input(mini, true, cx)?;
    draw(mini, 1100., cx)?;
    let held = sample(mini, out, "held", 1400., &mut results, cx)?;
    anyhow::ensure!(
        held["press"].as_f64().unwrap() < 0.901
            && (held["alpha"].as_f64().unwrap() - 0.8).abs() < 0.001
            && ready["button"] == held["button"],
        "press moved its hit target or failed to dim: {held}"
    );
    input(mini, false, cx)?;
    draw(mini, 1400., cx)?;
    for t in [0, 80, 160, 252, 340, 420] {
        let t = t as f64;
        if t == 160. {
            state(true, false, Full, cx)?;
        }
        let r = sample(
            mini,
            out,
            &format!("pop-{}", t as u32),
            1400. + t,
            &mut results,
            cx,
        )?;
        anyhow::ensure!(
            r["liked"] == true && (r["elapsed"].as_f64().unwrap() - t).abs() < 0.01,
            "restarted or did not like: {r}"
        );
    }
    anyhow::ensure!(
        commands.load(Ordering::Relaxed) == 1,
        "enabled mouse click not routed"
    );
    input(mini, true, cx)?;
    input(mini, false, cx)?;
    draw(mini, 2000., cx)?;
    anyhow::ensure!(
        commands.load(Ordering::Relaxed) == 2
            && !mini.update(cx, |v, _, _| v.state.favorite_liked)?
    );
    state(false, true, Full, cx)?;
    draw(mini, 2000., cx)?;
    input(mini, true, cx)?;
    let d = sample(mini, out, "disabled-held", 2300., &mut results, cx)?;
    input(mini, false, cx)?;
    anyhow::ensure!(
        d["busy"] == true
            && d["press"] == 1.
            && (d["alpha"].as_f64().unwrap() - 0.34).abs() < 0.001
            && !mini.update(cx, |v, _, _| v.state.favorite_liked)?
            && commands.load(Ordering::Relaxed) == 2,
        "disabled control submitted: {d}"
    );
    state(true, false, Full, cx)?;
    draw(mini, 2400., cx)?;
    let host = sample(mini, out, "host-liked-80", 2480., &mut results, cx)?;
    anyhow::ensure!(host["pop"] == true);
    sample(mini, out, "host-liked", 2900., &mut results, cx)?;
    for (i, (name, mode)) in [("reduced", Reduced), ("off", Off)].into_iter().enumerate() {
        let t = 3000. + 500. * (i as f64);
        state(false, false, mode, cx)?;
        draw(mini, t, cx)?;
        input(mini, true, cx)?;
        input(mini, false, cx)?;
        let r = sample(mini, out, name, t + 60., &mut results, cx)?;
        anyhow::ensure!(
            r["liked"] == true && r["pulse"] == 1. && r["pop"] == false,
            "reduced/off pulse: {r}"
        );
    }
    anyhow::ensure!(commands.load(Ordering::Relaxed) == 4);
    fs::write(
        out.join("favorite.json"),
        serde_json::to_vec_pretty(&results)?,
    )?;
    Ok(())
}
