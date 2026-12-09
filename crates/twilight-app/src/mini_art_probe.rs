// Real companion window, offline cover files reused from the Vue capture.
use super::*;
use twilight_core::MotionPreference::{self, Full, Off, Reduced};
use twilight_windows::MetaCaptureTime;
type Mini = WindowHandle<MiniPlayerWindow>;
pub(super) async fn exercise(
    h: Mini,
    out: &Path,
    base: MiniPlayerStateSnapshot,
    returned: Arc<std::sync::atomic::AtomicUsize>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let src = std::path::PathBuf::from(std::env::var("TWILIGHT_GPUI_MINI_ART_SOURCE")?);
    let tracks: Vec<_> = (0..3)
        .map(|i| {
            src.join(format!("jacket-{i}.png"))
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    for p in &tracks {
        anyhow::ensure!(Path::new(p).is_file(), "missing source jacket {p}");
    }
    let push = |id: &str,
                cover: Option<&str>,
                mode: MotionPreference,
                t: f64,
                cx: &mut AsyncApp|
     -> anyhow::Result<()> {
        h.update(cx, |v, _, cx| {
            cx.set_global(MetaCaptureTime(t));
            let mut s = base.clone();
            let tr = s.track.as_mut().unwrap();
            tr.id = id.into();
            tr.title = format!("Signal {id}");
            tr.artist = "Meridian Radio".into();
            tr.cover = cover.map(str::to_owned);
            tr.cover_source = None;
            tr.album = "Form".into();
            s.dominant_color = "#484d68".into();
            s.is_playing = true;
            s.duration = 100.;
            s.current_time = 10.;
            // The transition clock is synthetic; the live transport clock is not.
            let received = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
            s.captured_at_ms = Some(received);
            v.set_state(s, received);
            v.set_motion_preference(mode, false);
            cx.notify()
        })?;
        Ok(())
    };
    async fn ready(h: Mini, cx: &mut AsyncApp) -> anyhow::Result<()> {
        for _ in 0..120 {
            cx.update_window(h.into(), |_, w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            })?;
            let done = h.update(cx, |s, _, _| s.background_ready())?;
            cx.background_executor()
                .timer(Duration::from_millis(20))
                .await;
            if done {
                return Ok(());
            }
        }
        anyhow::bail!("cover material did not settle")
    }
    let mut all = serde_json::Map::new();
    let take = |name: &str, t: f64, out: &Path, cx: &mut AsyncApp| -> anyhow::Result<Value> {
        let (v,image)=cx.update_window(h.into(),|_,w,cx|{cx.set_global(MetaCaptureTime(t));w.refresh();w.draw(cx).clear(cx);let u=cx.global::<twilight_ui::audit::NativeUiAudit>();let read=|k:&str|->anyhow::Result<Value>{Ok(serde_json::from_str(u.values.get(k).ok_or_else(||anyhow::anyhow!("missing {k}"))?)?)};Ok::<_,anyhow::Error>((json!({"art":read("mini-art-swap")?,"bg":read("mini-backdrop-swap")?,"dpi":w.scale_factor()}),w.render_to_image()?))})??;
        image.save(out.join(format!("{name}.png")))?;
        Ok(v)
    };
    let mut t = 1000.;
    for (mode, name, delta) in [
        (Full, "full", 120.),
        (Reduced, "reduced", 60.),
        (Off, "off", 60.),
    ] {
        push("A", Some(&tracks[0]), Off, t, cx)?;
        ready(h, cx).await?;
        t += 1000.;
        push("B", Some(&tracks[1]), mode, t, cx)?;
        ready(h, cx).await?;
        all.insert(name.into(), take(name, t + delta, out, cx)?);
        if name == "full" {
            t += 120.;
            push("C", Some(&tracks[2]), Full, t, cx)?;
            ready(h, cx).await?;
            all.insert("rapid".into(), take("rapid", t + 95., out, cx)?);
        }
        t += 1000.;
    }
    push("late", None, Off, t, cx)?;
    ready(h, cx).await?;
    all.insert("missing".into(), take("missing", t, out, cx)?);
    t += 1000.;
    push("late", Some(&tracks[2]), Full, t, cx)?;
    ready(h, cx).await?;
    all.insert("late".into(), take("late", t + 120., out, cx)?);
    t += 1000.;
    push(
        "broken",
        Some(&src.join("no-such-cover.png").to_string_lossy()),
        Off,
        t,
        cx,
    )?;
    ready(h, cx).await?;
    all.insert("broken".into(), take("broken", t, out, cx)?);
    t += 1000.;
    push("C", Some(&tracks[2]), Off, t, cx)?;
    ready(h, cx).await?;
    all.insert("settled".into(), take("settled", t, out, cx)?);
    // Remove the pinned screenshot clock. A real track change must advance
    // without input/tick injection, with the artwork control still clickable.
    cx.update(|cx| { cx.remove_global::<MetaCaptureTime>(); });
    h.update(cx, |v, _, cx| {
        let mut s = base.clone();
        let tr=s.track.as_mut().unwrap();
        tr.id="live-A".into();tr.cover=Some(tracks[0].clone());
        v.set_motion_preference(Full,false);v.set_state(s,0);cx.notify();
    })?;
    let mut live=Vec::new();
    for _ in 0..24 {
        cx.background_executor().timer(Duration::from_millis(16)).await;
        let latest=cx.update(|cx| {
            let log=cx.global::<twilight_ui::audit::NativeUiAudit>();
            let row:Value=serde_json::from_str(log.values.get("mini-art-swap")?).ok()?;
            let last=row["layers"].as_array()?.last()?;
            (last["id"]=="live-A").then(||last["alpha"].as_f64()).flatten()
        });
        if let Some(alpha)=latest.filter(|a|*a>0. && *a<1. && live.last()!=Some(a)){live.push(alpha);}
        if live.len()==2{break;}
    }
    cx.update_window(h.into(), |_, w, cx| {
        let p = gpui::point(px(85.), px(88.));
        for count in [1, 2] {
            for ev in [
                gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                    button: gpui::MouseButton::Left,
                    position: p,
                    click_count: count,
                    ..Default::default()
                }),
                gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                    button: gpui::MouseButton::Left,
                    position: p,
                    click_count: count,
                    ..Default::default()
                }),
            ] {
                w.dispatch_event(ev, cx);
            }
        }
    })?;
    all.insert("live".into(),json!(live));
    all.insert(
        "returnToMain".into(),
        json!(returned.load(std::sync::atomic::Ordering::Relaxed)),
    );
    fs::write(out.join("mini-art.json"), serde_json::to_vec_pretty(&all)?)?;
    anyhow::ensure!(all["returnToMain"] == 1, "double click failed");
    anyhow::ensure!(live.len()==2 && live[1]>live[0],"no independently presented artwork transition: {live:?}");
    Ok(())
}
