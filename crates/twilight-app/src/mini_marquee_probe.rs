use super::*;
use twilight_core::MotionPreference::{Full, Off, Reduced};
use twilight_windows::MarqueeCaptureTime;
const TITLE: &str =
    "长夜电台 · Northern Observatory — live at the eastern waterfront, second movement";
const ARTIST: &str =
    "Sofia Lin / North Pier Chamber Ensemble & the Midnight Broadcasting Orchestra";
pub(super) async fn exercise(
    h: WindowHandle<MiniPlayerWindow>,
    out: &Path,
    base: MiniPlayerStateSnapshot,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let mut cases = serde_json::Map::new();
    for (name, mode, phase, width, height, long) in [
        ("reading", Full, 0.25, 440., 184., true),
        ("travelling", Full, 0.70, 440., 184., true),
        ("tail", Full, 0.94, 440., 184., true),
        ("loop", Full, 1.0, 440., 184., true),
        ("reduced", Reduced, 0.70, 440., 184., true),
        ("off", Off, 0.70, 440., 184., true),
        ("wide", Full, 0.70, 640., 260., true),
        ("compact", Full, 0.70, 360., 88., true),
        ("short", Full, 0.70, 440., 184., false),
    ] {
        resize(h, width, height, cx).await?;
        h.update(cx, |a, _, cx| {
            let mut s = base.clone();
            let track = s.track.as_mut().unwrap();
            track.title = if long { TITLE } else { "Home" }.into();
            track.artist = if long { ARTIST } else { "Sofia" }.into();
            s.is_playing = false;
            a.set_state(s, 0);
            a.set_motion_preference(mode, false);
            cx.set_global(MarqueeCaptureTime(phase));
            cx.notify();
        })?;
        cx.background_executor()
            .timer(Duration::from_millis(140))
            .await;
        let (state,png)=cx.update_window(h.into(),|_,w,cx|{
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.remove("mini-title");
            w.refresh();w.draw(cx).clear(cx);
            let v=&cx.global::<twilight_ui::audit::NativeUiAudit>().values;
            let get=|id:&str|v.get(id).and_then(|v|serde_json::from_str::<serde_json::Value>(v).ok());
            let title=get("mini-title");let artist=get("mini-artist").ok_or_else(||anyhow::anyhow!("artist was not painted: {name}"))?;
            anyhow::ensure!(artist["overflow"]==long && title.is_some()==(name!="wide"),"unexpected responsive state {name} {artist} {title:?}");
            anyhow::ensure!(if ["reading","loop","short","off"].contains(&name){artist["x"].as_f64()==Some(0.)}else{artist["x"].as_f64().is_some_and(|v|v < -1.)},"wrong motion {name} {artist}");
            Ok::<_,anyhow::Error>((json!({"title":title,"artist":artist,"scale":w.scale_factor(),"width":width,"height":height}),w.render_to_image()?))
        })??;
        cases.insert(name.into(), state);
        png.save(out.join(format!("{name}.png")))?;
    }
    // No capture clock and no forced draws in this section: the paused player
    // must wake itself after the reading pause, then stop when the text fits.
    resize(h, 360., 88., cx).await?;
    h.update(cx, |a, _, cx| {
        cx.remove_global::<MarqueeCaptureTime>();
        let mut live = base.clone();
        live.is_playing = false;
        let t = live.track.as_mut().unwrap();
        t.id = "marquee-live".into();
        t.title = "Meridian Radio — Night Broadcast".into();
        t.artist = "Sofia".into();
        a.set_state(live, 0);
        a.set_motion_preference(Full, false);
        cx.notify();
    })?;
    let mut live = Vec::new();
    for _ in 0..52 {
        cx.background_executor()
            .timer(Duration::from_millis(250))
            .await;
        let seen = cx.update(|cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .values
                .get("mini-title")
                .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
        });
        if let Some(v) = seen.filter(|v| v["text"] == "Meridian Radio — Night Broadcast") {
            let x = v["x"].as_f64().unwrap();
            if live.is_empty() || x < -1. {
                live.push(x);
            }
            if live.len() == 3 {
                break;
            }
        }
    }
    anyhow::ensure!(
        live.len() == 3 && live[0] == 0. && live[1] < -1. && live[2] < live[1],
        "paused marquee did not wake itself and advance: {live:?}"
    );
    cases.insert("live".into(), json!(live));
    fs::write(out.join("marquee.json"), serde_json::to_vec_pretty(&cases)?)?;
    Ok(())
}
pub(super) async fn switch_tracks(
    h: WindowHandle<MiniPlayerWindow>,
    out: &Path,
    base: MiniPlayerStateSnapshot,
    commands: Arc<std::sync::atomic::AtomicUsize>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    use std::sync::atomic::Ordering;
    use twilight_windows::MetaCaptureTime;

    if std::env::var_os("TWILIGHT_GPUI_MINI_META_LIVE_ONLY").is_some() {
        for (key, mode) in [("before", Off), ("after", Full)] {
            h.update(cx, |v, _, cx| {
                let mut s = base.clone();
                s.is_playing = false;
                let tr = s.track.as_mut().unwrap();
                tr.id = key.into();
                tr.title = key.into();
                v.set_state(s, 0);
                v.set_motion_preference(mode, false);
                cx.notify();
            })?;
            if key == "before" {
                cx.background_executor()
                    .timer(Duration::from_millis(180))
                    .await;
            }
        }
        let mut frames = Vec::new();
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_millis(1600) {
            cx.background_executor()
                .timer(Duration::from_millis(9))
                .await;
            let v = cx.update(|cx| {
                cx.global::<twilight_ui::audit::NativeUiAudit>()
                    .values
                    .get("mini-meta-swap")
                    .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
            });
            if let Some(v) = v {
                if frames.last() != Some(&v) {
                    frames.push(v.clone());
                }
                if v["key"] == "after" && v["dy"] == 0. && v["alpha"] == 1. {
                    break;
                }
            }
        }
        fs::write(
            out.join("free-running.json"),
            serde_json::to_vec_pretty(&frames)?,
        )?;
        for key in ["before", "after"] {
            anyhow::ensure!(
                frames.iter().any(|v| v["key"] == key
                    && v["alpha"].as_f64().is_some_and(|a| a > 0.01 && a < 0.99)),
                "no natural intermediate for {key}: {frames:?}"
            );
        }
        anyhow::ensure!(
            frames
                .last()
                .is_some_and(|v| v["key"] == "after" && v["alpha"] == 1. && v["dy"] == 0.),
            "never settled"
        );
        return Ok(());
    }
    let mut result = serde_json::Map::new();
    let state = |key: &str, label: &str, mode, t: f64, cx: &mut AsyncApp| {
        h.update(cx, |v, _, cx| {
            let mut s = base.clone();
            let track = s.track.as_mut().unwrap();
            track.id = key.into();
            track.title = label.into();
            track.artist = format!("{label} ensemble");
            s.is_playing = false;
            v.set_state(s, 0);
            v.set_motion_preference(mode, false);
            cx.set_global(MetaCaptureTime(t));
            cx.notify();
        })
    };
    let snap = |name: &str, t: f64, cx: &mut AsyncApp| -> anyhow::Result<serde_json::Value> {
        let (value, image) = cx.update_window(h.into(), |_, w, cx| {
            cx.set_global(MetaCaptureTime(t));
            w.refresh();
            w.draw(cx).clear(cx);
            let a = &cx.global::<twilight_ui::audit::NativeUiAudit>().values;
            let mut v: serde_json::Value = serde_json::from_str(&a["mini-meta-swap"])?;
            let line: serde_json::Value = serde_json::from_str(&a["mini-title"])?;
            v["text"] = line["text"].clone();
            v["rect"] = line["rect"].clone();
            Ok::<_, anyhow::Error>((v, w.render_to_image()?))
        })??;
        image.save(out.join(format!("{name}.png")))?;
        Ok(value)
    };
    for (mode, label, duration) in [
        (Full, "full", 140.),
        (Reduced, "reduced", 120.),
        (Off, "off", 0.),
    ] {
        state("A", "Old Signal", Off, 0., cx)?;
        let _ = snap(&format!("{label}-rest"), 0., cx)?;
        state("A", "Old Signal", mode, 1000., cx)?;
        if label == "full" {
            cx.update_window(h.into(), |_, w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
                let b = cx.global::<twilight_ui::audit::NativeUiAudit>().elements["mp-next"][0];
                let p = gpui::point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.));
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
                        button: gpui::MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
                w.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        position: p,
                        button: gpui::MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
            })?;
            anyhow::ensure!(
                commands.load(Ordering::Relaxed) == 1,
                "next button did not submit one command"
            );
        }
        state("B", "New Horizon", mode, 1000., cx)?;
        let start = snap(&format!("{label}-start"), 1000., cx)?;
        anyhow::ensure!(start["key"] == if duration == 0. { "B" } else { "A" });
        let mut poses = Vec::new();
        for (phase, t) in [
            ("leave", duration / 2.),
            ("enter", duration + 55.),
            ("settled", duration + 400.),
        ] {
            let r = snap(&format!("{label}-{phase}"), 1000. + t, cx)?;
            anyhow::ensure!(
                r["text"]
                    == if phase == "leave" && duration > 0. {
                        "Old Signal"
                    } else {
                        "New Horizon"
                    }
            );
            if mode != Full {
                anyhow::ensure!(r["dy"] == 0.);
            }
            if phase == "settled" {
                anyhow::ensure!(r["alpha"] == 1. && r["dy"] == 0.);
            }
            poses.push(r);
        }
        result.insert(label.into(), json!(poses));
    }
    fs::write(
        out.join("meta.json"),
        serde_json::to_vec_pretty(
            &json!({"poses":result,"next":commands.load(Ordering::Relaxed)}),
        )?,
    )?;
    Ok(())
}
