use super::*;
use twilight_core::scanner::ScanMode;
use twilight_core::{MotionPreference, ScanJobState};
async fn frame(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        w.refresh();
        w.draw(cx).clear(cx)
    })?;
    cx.background_executor()
        .timer(Duration::from_millis(35))
        .await;
    Ok(())
}
fn sample(h: H, cx: &mut AsyncApp, path: Option<&Path>) -> anyhow::Result<Value> {
    cx.update_window(h.into(),|_,w,cx|{
        let hwnd=crate::capture::extract_window_hwnd(w).unwrap();anyhow::ensure!(w.is_visible()&&unsafe{GetForegroundWindow()}!=hwnd);
        if let Some(path)=path{w.render_to_image()?.save(path)?;}
        let a=cx.global::<twilight_ui::audit::NativeUiAudit>();
        let read=|key:&str|a.values.get(key).map(|s|serde_json::from_str::<Value>(s)).transpose();
        let layout=read("onb-finish-eq-layout")?.ok_or_else(||anyhow::anyhow!("missing EQ layout; page={:?}",a.values.get("welcome-depth")))?;
        let notes=read("onb-finish-notes")?.ok_or_else(||anyhow::anyhow!("missing finish notes; page={:?}",a.values.get("welcome-depth")))?;
        let eq=if layout["height"].as_f64().is_some_and(|v|v==0.){json!({"height":0.,"parts":[]})}else{read("onb-finish-eq")?.ok_or_else(||anyhow::anyhow!("visible EQ did not paint: {layout}"))?};
        Ok(json!({"notes":notes,"eq":eq,"eqLayout":layout,"status":a.values.get("finish-scan-text")}))
    })?
}
pub(super) async fn exercise(
    h: H,
    out: &Path,
    rt: &TwilightRuntime,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    // Walk the actual draft, as a local-only user, without playing a tone or choosing any device.
    h.update(cx, |a, _, cx| a.open_onboarding(cx))?;
    frame(h, cx).await?;
    use twilight_core::onboarding::Scene;
    let feature = std::env::var_os("TWILIGHT_GPUI_WIZARD_FINISH_FEATURE").is_some();
    if feature {
        cx.update(|cx| {
            cx.set_global(crate::app_controller::compact_bar_probe::HiddenLyricsCompanion)
        });
    }
    let mut steps = vec![Scene::Usage, Scene::Local];
    if feature {
        steps.push(Scene::Streaming)
    }
    steps.extend([Scene::Player, Scene::Audio, Scene::System, Scene::Finish]);
    for (i, expected) in steps.into_iter().enumerate() {
        if i == 1 {
            click(
                h,
                if feature {
                    "onb-usage-both"
                } else {
                    "onb-usage-local"
                },
                cx,
            )?;
            for _ in 0..30 {
                frame(h, cx).await?;
                if h.update(cx, |a, _, cx| {
                    a.dialogs_host
                        .read(cx)
                        .model
                        .onboarding
                        .as_ref()
                        .is_some_and(|m| {
                            m.flow.draft["usage"] == if feature { "both" } else { "local" }
                        })
                })? {
                    break;
                }
            }
            anyhow::ensure!(
                h.update(cx, |a, _, cx| a
                    .dialogs_host
                    .read(cx)
                    .model
                    .onboarding
                    .as_ref()
                    .is_some_and(
                        |m| m.flow.draft["usage"] == if feature { "both" } else { "local" }
                    ))?,
                "local selection was not dispatched"
            );
        }
        click(h, "onb-primary", cx)?;
        let mut loaded = false;
        for _ in 0..60 {
            frame(h, cx).await?;
            loaded = h.update(cx, |a, _, cx| {
                a.dialogs_host
                    .read(cx)
                    .model
                    .onboarding
                    .as_ref()
                    .is_some_and(|m| m.flow.scene == expected)
            })? && cx.update_window(h.into(), |_, _, cx| {
                cx.global::<twilight_ui::audit::NativeUiAudit>()
                    .values
                    .get("welcome-depth")
                    .and_then(|v| serde_json::from_str::<Value>(v).ok())
                    .is_some_and(|v| {
                        v["phase"] == "Still" && v["scene"] == format!("Some({expected:?})")
                    })
            })?;
            if loaded {
                break;
            }
        }
        anyhow::ensure!(
            loaded,
            "wizard did not enter {expected:?}: {:?}",
            h.update(cx, |a, _, cx| a
                .dialogs_host
                .read(cx)
                .model
                .onboarding
                .as_ref()
                .map(|m| (m.flow.scene, m.flow.draft["usage"].clone())))?
        );
    }
    // The outer scene is already "Still", but its delayed child cards may still be clearing blur.
    for _ in 0..40 {
        frame(h, cx).await?;
        if cx.update_window(h.into(), |_, w, cx| {
            let r = super::rise_rows(cx.global::<twilight_ui::audit::NativeUiAudit>(), w);
            let p = r.as_object().unwrap();
            !p.is_empty() && p.values().all(|n| n["active"] == false)
        })? {
            break;
        }
    }
    if feature {
        resize(h, 1040., 1040., cx).await?;
        for _ in 0..6 {
            frame(h, cx).await?;
        }
        let mut states = vec![];
        for (name, expected) in [("off", false), ("on", true), ("restored", false)] {
            if name != "off" {
                click(h, "onb-lyrics", cx)?;
            }
            let mut receipt = Value::Null;
            for _ in 0..30 {
                frame(h, cx).await?;
                receipt=h.update(cx,|a,_,cx|{let doc=&a.dialogs_host.read(cx).model.onboarding.as_ref().unwrap();let audit=cx.global::<twilight_ui::audit::NativeUiAudit>();json!({"on":doc.live["lyrics"],"enabled":rt.app().settings().snapshot().desktop_lyrics.as_ref().and_then(|x|x["enabled"].as_bool()).unwrap_or(false),"companion":a.desktop_lyrics_win.is_some(),"status":doc.message,"lyrics":audit.elements.get("onb-lyrics"),"alternative":audit.elements.get("onb-other-home")})})?;
                if receipt["on"] == expected
                    && receipt["enabled"] == expected
                    && receipt["companion"] == expected
                {
                    break;
                }
            }
            anyhow::ensure!(
                receipt["on"] == expected
                    && receipt["enabled"] == expected
                    && receipt["companion"] == expected
                    && receipt["status"] == ""
                    && receipt["lyrics"].is_array()
                    && receipt["alternative"].is_array(),
                "feature {name}: {receipt}"
            );
            if name != "restored" {
                sample(h, cx, Some(&out.join(format!("finish-feature-{name}.png"))))?;
            }
            states.push(receipt);
        }
        fs::write(
            out.join("finish-features.json"),
            serde_json::to_vec_pretty(&states)?,
        )?;
        return Ok(());
    }
    let compact = sample(h, cx, Some(&out.join("finish-compact.png")))?;
    fs::write(
        out.join("finish-compact.json"),
        serde_json::to_vec_pretty(&compact)?,
    )?;
    resize(h, 1040., 1040., cx).await?;
    for _ in 0..20 {
        frame(h, cx).await?;
        if sample(h, cx, None)?["eqLayout"]["height"]
            .as_f64()
            .is_some_and(|v| v > 45.)
        {
            break;
        }
    }
    if std::env::var_os("TWILIGHT_GPUI_WIZARD_FINISH_LAYOUT_ONLY").is_some() {
        let visible = sample(h, cx, Some(&out.join("finish-normal.png")))?;
        fs::write(
            out.join("finish-normal.json"),
            serde_json::to_vec_pretty(&visible)?,
        )?;
        anyhow::ensure!(
            visible["eqLayout"]["height"]
                .as_f64()
                .is_some_and(|v| (v - 54.).abs() < 1.)
                && compact["eqLayout"]["height"] == 0.,
            "finish flex geometry changed"
        );
        return Ok(());
    }
    let mut frames = vec![];
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(8100) {
        frame(h, cx).await?;
        let s = sample(h, cx, None)?;
        if frames.is_empty() {
            anyhow::ensure!(
                s["notes"]["parts"].as_array().unwrap().len() == 6
                    && s["eq"]["parts"].as_array().unwrap().len() == 5
            );
        }
        if frames.len() == 1 {
            sample(h, cx, Some(&out.join("finish-normal.png")))?;
        }
        frames.push(s);
        cx.background_executor()
            .timer(Duration::from_millis(180))
            .await;
    }
    sample(h, cx, Some(&out.join("finish-float.png")))?;
    for i in 0..6 {
        anyhow::ensure!(
            frames.iter().any(|r| r["notes"]["parts"][i]["dy"]
                .as_f64()
                .is_some_and(|v| v < -9.)),
            "note {} never rose",
            i + 1
        );
    }
    anyhow::ensure!(
        frames.iter().all(|f| f["eq"]["parts"]
            .as_array()
            .unwrap()
            .iter()
            .all(|b| b["height"].as_f64().is_some_and(|h| h > 12.))),
        "expanded window did not expose the EQ bars"
    );
    for i in 0..5 {
        let vals: Vec<_> = frames
            .iter()
            .filter_map(|r| r["eq"]["parts"][i]["scaleY"].as_f64())
            .collect();
        anyhow::ensure!(
            vals.iter().any(|x| *x < 0.70) && vals.iter().any(|x| *x > 0.90),
            "bar {} stayed still",
            i + 1
        );
    }
    fs::write(
        out.join("finish-full.json"),
        serde_json::to_vec_pretty(&frames)?,
    )?;
    let folder = tempfile::tempdir()?;
    let mut wav = b"RIFF".to_vec();
    let data = 19200u32;
    wav.extend((data + 36).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(48000u32.to_le_bytes());
    wav.extend(192000u32.to_le_bytes());
    wav.extend(4u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(data.to_le_bytes());
    wav.resize(44 + data as usize, 0);
    for i in 0..11 {
        fs::write(folder.path().join(format!("Fixture {i:02}.wav")), &wav)?;
    }
    // Hold only the isolated writer. The service itself reports the worker phase, real discovered
    // files and real checked count; the wizard is refreshed by its ordinary subscription.
    let db = rt.app().db().clone();
    let (release, hold) = std::sync::mpsc::channel();
    let (started, ready) = std::sync::mpsc::channel();
    let blocker = std::thread::spawn(move || {
        db.write(move |_| {
            started.send(()).unwrap();
            let _ = hold.recv_timeout(Duration::from_secs(10));
            Ok(())
        })
    });
    ready.recv_timeout(Duration::from_secs(3))?;
    let id = rt
        .app()
        .scan_service()
        .scan_roots(vec![folder.path().to_path_buf()], ScanMode::Full)?;
    let mut seen = None;
    for _ in 0..50 {
        frame(h, cx).await?;
        let s = sample(h, cx, None)?;
        let job = rt.app().scan_service().snapshot();
        if s["status"]
            .as_str()
            .is_some_and(|t| t.starts_with("正在整理曲库"))
            && job.job_id == id
            && job.state.is_active()
        {
            seen = Some((s, job));
            break;
        }
    }
    let active = sample(h, cx, Some(&out.join("finish-scanning.png")))?;
    let _ = release.send(());
    let _ = blocker.join();
    let (screen, job) = seen.ok_or_else(|| anyhow::anyhow!("live scan did not reach wizard"))?;
    fs::write(
        out.join("finish-active-scan.json"),
        serde_json::to_vec_pretty(&json!({"job":job,"screen":screen,"capture":active}))?,
    )?;
    for _ in 0..100 {
        frame(h, cx).await?;
        if rt.app().scan_service().snapshot().state == ScanJobState::Completed
            && sample(h, cx, None)?["status"]
                .as_str()
                .is_some_and(|s| s.contains("11 首"))
        {
            break;
        }
    }
    anyhow::ensure!(
        rt.app().scan_service().snapshot().state == ScanJobState::Completed,
        "scan did not complete"
    );
    let ready = sample(h, cx, Some(&out.join("finish-library-ready.png")))?;
    anyhow::ensure!(
        ready["status"]
            .as_str()
            .is_some_and(|s| s.contains("11 首")),
        "ready count was not refreshed: {ready}"
    );
    for (name, mode) in [
        ("reduced", MotionPreference::Reduced),
        ("off", MotionPreference::Off),
    ] {
        rt.app().update_settings(|s| s.motion_preference = mode)?;
        let mut s = vec![];
        for _ in 0..18 {
            frame(h, cx).await?;
            let r = sample(h, cx, None)?;
            if r["notes"]["age"].is_null() && r["eq"]["age"].is_null() {
                s.push(r);
            }
            if s.len() >= 4 {
                break;
            }
        }
        anyhow::ensure!(
            s.len() == 4
                && s.iter().all(|q| q["notes"]["parts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|n| n["dy"] == 0.)
                    && q["eq"]["parts"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .all(|b| b["scaleY"] == 1.)),
            "{name} did not stop decorative motion"
        );
        fs::write(
            out.join(format!("finish-{name}.json")),
            serde_json::to_vec_pretty(&s)?,
        )?;
    }
    Ok(())
}
