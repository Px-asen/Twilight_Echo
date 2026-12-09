//! Isolated real native inputs for the pinned About content and metadata contracts.
use super::*;
use serde_json::{Value, json};
type H = WindowHandle<RhineView>;
fn state(h: H, cx: &mut AsyncApp) -> Result<Value> {
    h.update(cx, |v, _, cx| {
        let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let mut result: Value = serde_json::from_str(
            audit
                .values
                .get("rhine-album-content-state")
                .map(String::as_str)
                .unwrap_or("{}"),
        )?;
        result["scroll"] = json!(
            audit
                .values
                .get("rhine-album-scroll")
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(0.)
        );
        result["focus"] = serde_json::from_str(
            audit
                .values
                .get("rhine-album-focused")
                .map(String::as_str)
                .unwrap_or("[]"),
        )?;
        result["elements"] = serde_json::to_value(&audit.elements)?;
        result["mode"] = json!(format!("{:?}", v.mode));
        result["about"] = json!(
            audit
                .values
                .get("rhine-album-about")
                .is_some_and(|s| s == "true")
        );
        Ok(result)
    })?
}
async fn shot(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    name: &str,
    records: &mut Vec<Value>,
) -> Result<()> {
    frame(h, cx).await?;
    cx.update_window(h.into(), |_, w, _| {
        hidden(w)?;
        w.render_to_image()?;
        Ok::<_, anyhow::Error>(())
    })??;
    cx.background_executor()
        .timer(Duration::from_millis(300))
        .await;
    frame(h, cx).await?;
    snap(h, cx, out, name)?;
    let mut s = state(h, cx)?;
    s["name"] = json!(name);
    records.push(s);
    Ok(())
}
async fn scroll_to(h: H, cx: &mut AsyncApp, target: f64) -> Result<()> {
    let current = state(h, cx)?["scroll"].as_f64().unwrap();
    let b = state(h, cx)?["elements"]["rhine-album-viewport"][0].clone();
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: point(
                    px(b[0].as_f64().unwrap() as f32 + 60.),
                    px(b[1].as_f64().unwrap() as f32 + 80.),
                ),
                delta: ScrollDelta::Pixels(point(px(0.), px((current - target) as f32))),
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await
}
async fn press(h: H, cx: &mut AsyncApp, id: &str) -> Result<()> {
    for _ in 0..5 {
        let s = state(h, cx)?;
        let b = &s["elements"][id][0];
        let v = &s["elements"]["rhine-album-viewport"][0];
        let y = b[1].as_f64().with_context(|| format!("Missing {id}"))?;
        let top = v[1].as_f64().unwrap() + 55.;
        let bottom = v[1].as_f64().unwrap() + v[3].as_f64().unwrap() - 30.;
        if y >= top && y + b[3].as_f64().unwrap() < bottom {
            break;
        }
        scroll_to(h, cx, s["scroll"].as_f64().unwrap() + y - top).await?;
    }
    click(h, cx, id)?;
    frame(h, cx).await
}
async fn replace(h: H, cx: &mut AsyncApp, patch: Value) -> Result<()> {
    h.update(cx, |v, _, cx| {
        let mut albums = v.albums.clone();
        let mut a = serde_json::to_value(&albums[0]).unwrap();
        for (k, value) in patch.as_object().unwrap() {
            a[k] = value.clone();
        }
        albums[0] = serde_json::from_value(a).unwrap();
        v.replace_catalog(albums, v.revision + 1, cx);
    })?;
    frame(h, cx).await
}
fn mock_host(h: H, cx: &mut AsyncApp) -> Result<(Arc<Mutex<Value>>, Subscription)> {
    let host = Arc::new(Mutex::new(json!({"calls":[],"hold":false,"fail":false})));
    let peer = host.clone();
    let entity = h.update(cx, |_, _, cx| cx.entity())?;
    let subscription = cx.update(|cx| {
        cx.subscribe(&entity, move |entity, event: &RhineAction, cx| {
            if let RhineAction::Host {
                method,
                params,
                request,
            } = event
            {
                let mut state = peer.lock().unwrap();
                state["calls"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"method":method,"params":params,"request":request}));
                if state["hold"] == true && params["operation"] == "introductions" {
                    state["held"] = json!(request);
                    return;
                }
                if state["holdCredits"] == true && params["operation"] == "credits" {
                    state["heldCredits"] = json!(request);
                    return;
                }
                let result = if state["fail"] == true && params["operation"] == "credits" {
                    Err("受控提交失败".into())
                } else if method == "music.metadata.read" {
                    Ok(json!({"revision":1,"value":{"config":{"onlineEnabled":false}}}))
                } else if method == "audio.read" {
                    Ok(json!({"output":"controlled-host","devices":[]}))
                } else {
                    Ok(json!({}))
                };
                let method = method.clone();
                let request = *request;
                drop(state);
                let entity = entity.clone();
                cx.defer(move |cx| {
                    entity.update(cx, |v, cx| {
                        v.finish_host_request(&method, request, result, cx)
                    })
                });
            }
        })
    });
    Ok((host, subscription))
}
pub(super) async fn run(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    events: &Arc<Mutex<Vec<String>>>,
) -> Result<()> {
    let (host, subscription) = mock_host(h, cx)?;
    let raw = h.update(cx, |_, w, _| {
        twilight_app::capture::extract_window_hwnd(w).unwrap().0 as usize
    })?;
    cx.background_executor()
        .spawn(async move { resize_hidden(raw, 390, 844) })
        .await?;
    frame(h, cx).await?;
    click(h, cx, "rhine-open-album")?;
    frame(h, cx).await?;
    click(h, cx, "rhine-tab-about")?;
    let mut records = vec![];
    shot(h, cx, out, "portrait-day-about", &mut records).await?;
    anyhow::ensure!(
        state(h, cx)?["references"].as_array().unwrap().len() == 2,
        "Secure source filtering"
    );
    anyhow::ensure!(
        state(h, cx)?["groups"].as_array().unwrap().len() == 4,
        "Credit grouping"
    );
    anyhow::ensure!(
        state(h, cx)?["overview"] == "3 位参与人员 · 涉及 3 首曲目",
        "Credit overview"
    );
    scroll_to(h, cx, 546.).await?;
    shot(h, cx, out, "portrait-day-sources", &mut records).await?;
    scroll_to(h, cx, 875.).await?;
    shot(h, cx, out, "portrait-day-credits", &mut records).await?;
    press(h, cx, "rhine-credit-group-0").await?;
    shot(h, cx, out, "portrait-day-credits-expanded", &mut records).await?;
    anyhow::ensure!(
        state(h, cx)?["expanded"].as_array().unwrap().len() == 1,
        "Credit details didn't open"
    );
    click(h, cx, "rhine-tone-Night")?;
    shot(h, cx, out, "portrait-night-credits-expanded", &mut records).await?;
    // Focus and keyboard activation use the live native focus tree.
    cx.update_window(h.into(), |_, w, cx| {
        w.dispatch_keystroke(Keystroke::parse("tab").unwrap(), cx);
    })?;
    // A click restores the summary's focus without changing its disclosure state twice.
    press(h, cx, "rhine-credit-group-0").await?;
    press(h, cx, "rhine-credit-group-0").await?;
    let before = state(h, cx)?;
    anyhow::ensure!(
        before["focus"] == json!(["rhine-credit-group-0"]),
        "Summary not focused: {}",
        before["focus"]
    );
    replace(
        h,
        cx,
        json!({"creditsLookup":{"status":"matched","matchedTracks":3,"totalTracks":3}}),
    )
    .await?;
    let refreshed = state(h, cx)?;
    anyhow::ensure!(
        refreshed["expanded"] == before["expanded"],
        "Refresh lost expansion"
    );
    anyhow::ensure!(
        (refreshed["scroll"].as_f64().unwrap() - before["scroll"].as_f64().unwrap()).abs() < 2.,
        "Refresh lost scroll"
    );
    anyhow::ensure!(refreshed["focus"] == before["focus"], "Refresh lost focus");
    shot(h, cx, out, "portrait-night-credits-refreshed", &mut records).await?;
    click(h, cx, "rhine-open-lyrics")?;
    frame(h, cx).await?;
    click(h, cx, "rhine-back")?;
    shot(h, cx, out, "portrait-night-about-return", &mut records).await?;
    let returned = state(h, cx)?;
    anyhow::ensure!(
        (returned["scroll"].as_f64().unwrap() - refreshed["scroll"].as_f64().unwrap()).abs() < 2.,
        "Lyrics return lost scroll"
    );
    anyhow::ensure!(
        returned["expanded"].as_array().unwrap().is_empty(),
        "Source closes details after Lyrics"
    );
    cx.background_executor()
        .spawn(async move { resize_hidden(raw, 1440, 960) })
        .await?;
    frame(h, cx).await?;
    scroll_to(h, cx, 0.).await?;
    shot(h, cx, out, "desktop-night-about", &mut records).await?;
    scroll_to(h, cx, 685.).await?;
    shot(h, cx, out, "desktop-night-credits", &mut records).await?;
    replace(h,cx,json!({"creditsLookup":{"status":"error","error":"受控资料暂不可用","retryAt":"2099-01-02T03:04:05Z"}})).await?;
    shot(h, cx, out, "desktop-night-cooldown", &mut records).await?;
    anyhow::ensure!(
        state(h, cx)?["creditsEnabled"] == false,
        "Cooldown didn't disable query"
    );
    replace(h,cx,json!({"description":null,"descriptionSource":null,"introduction":{"status":"not-found"},"producers":[],"creditsLookup":{"status":"unqueried"}})).await?;
    scroll_to(h, cx, 0.).await?;
    shot(h, cx, out, "desktop-night-empty", &mut records).await?;
    host.lock().unwrap()["hold"] = json!(true);
    press(h, cx, "rhine-introduction-query").await?;
    anyhow::ensure!(
        state(h, cx)?["introductionEnabled"] == false,
        "Busy intro query"
    );
    let request = host.lock().unwrap()["held"]
        .as_u64()
        .context("Missing scoped introduction request")?;
    host.lock().unwrap()["hold"] = json!(false);
    h.update(cx, |v, _, cx| {
        v.finish_host_request("music.metadata.operate", request, Ok(json!({})), cx)
    })?;
    frame(h, cx).await?;
    host.lock().unwrap()["fail"] = json!(true);
    press(h, cx, "rhine-credits-query").await?;
    scroll_to(h, cx, 160.).await?;
    shot(h, cx, out, "desktop-night-query-failure", &mut records).await?;
    anyhow::ensure!(
        state(h, cx)?["creditsFeedback"] == "无法开始查询：受控提交失败。已有制作信息仍然保留。",
        "Query error feedback"
    );
    host.lock().unwrap()["fail"] = json!(false);
    press(h, cx, "rhine-introduction-ai").await?;
    frame(h, cx).await?;
    let settings: Value = h.update(cx, |_, _, cx| {
        serde_json::from_str(
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .values
                .get("rhine-settings")
                .unwrap(),
        )
    })??;
    anyhow::ensure!(
        settings["introScope"] == "selected"
            && settings["introAiOpen"] == true
            && settings["introScopeFocused"] == true,
        "AI selected entry: {settings}"
    );
    anyhow::ensure!(
        settings["scroll"][0].as_f64().unwrap() < 0.,
        "AI entry did not scroll into view"
    );
    let calls = host.lock().unwrap()["calls"].clone();
    for (op, force) in [("introductions", true), ("credits", false)] {
        anyhow::ensure!(
            calls
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["params"]["operation"] == op
                    && c["params"]["body"] == json!({"albumIds":["album-0000"],"force":force})),
            "Wrong {op} scope: {calls}"
        );
    }
    anyhow::ensure!(
        !events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.starts_with("PlayAlbum") || e.starts_with("TogglePlayback")),
        "Probe played audio"
    );
    std::fs::write(
        out.join("album-content-receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"hidden":true,"noAudioPlayback":true,"records":records,"calls":calls,"checks":{"secureReferences":true,"groupedCredits":true,"expandedRefresh":true,"scrollRefresh":true,"summaryFocusRefresh":true,"lyricsScrollReturn":true,"lyricsDetailsClosed":true,"cooldown":true,"scopedRequests":true,"busy":true,"failedSubmission":true},"events":events.lock().unwrap().clone()}),
        )?,
    )?;
    drop(subscription);
    Ok(())
}

/// Supplements the accepted twelve-state capture without repeating it.
pub(super) async fn behavior(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    events: &Arc<Mutex<Vec<String>>>,
) -> Result<()> {
    let (host, subscription) = mock_host(h, cx)?;
    click(h, cx, "rhine-open-album")?;
    frame(h, cx).await?;
    click(h, cx, "rhine-tab-about")?;
    frame(h, cx).await?;
    press(h, cx, "rhine-credit-group-0").await?;
    let expanded = state(h, cx)?["expanded"].clone();
    anyhow::ensure!(expanded.as_array().unwrap().len() == 1, "Mouse disclosure");
    cx.update_window(h.into(), |_, w, cx| {
        w.dispatch_keystroke(Keystroke::parse("space").unwrap(), cx)
    })?;
    frame(h, cx).await?;
    anyhow::ensure!(
        state(h, cx)?["expanded"].as_array().unwrap().is_empty(),
        "Space did not close disclosure"
    );
    cx.update_window(h.into(), |_, w, cx| {
        w.dispatch_keystroke(Keystroke::parse("enter").unwrap(), cx)
    })?;
    frame(h, cx).await?;
    anyhow::ensure!(
        state(h, cx)?["expanded"] == expanded,
        "Enter did not open disclosure"
    );
    click(h, cx, "rhine-tab-tracks")?;
    frame(h, cx).await?;
    click(h, cx, "rhine-tab-about")?;
    frame(h, cx).await?;
    anyhow::ensure!(
        state(h, cx)?["expanded"].as_array().unwrap().is_empty(),
        "Tab change retained disclosure"
    );
    click(h, cx, "rhine-tab-about")?;
    frame(h, cx).await?;
    for (key, about) in [
        ("home", false),
        ("end", true),
        ("left", false),
        ("right", true),
    ] {
        cx.update_window(h.into(), |_, w, cx| {
            w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx)
        })?;
        frame(h, cx).await?;
        anyhow::ensure!(
            state(h, cx)?["about"] == about,
            "Album tab key {key} changed the wrong content"
        );
        anyhow::ensure!(
            h.update(cx, |v, _, _| v.selected_album().map(|a| a.id.clone()))?
                == Some("album-0000".into()),
            "Tab key navigated album"
        );
    }
    press(h, cx, "rhine-credits-query").await?;
    let calls = host.lock().unwrap()["calls"].clone();
    anyhow::ensure!(
        calls
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["params"]["operation"] == "credits"
                && c["params"]["body"] == json!({"albumIds":["album-0000"],"force":true})),
        "Retry must force selected album"
    );
    replace(
        h,
        cx,
        json!({"creditsLookup":{"status":"error","retryAt":"2099-01-02T03:04:05Z"}}),
    )
    .await?;
    let count = host.lock().unwrap()["calls"].as_array().unwrap().len();
    press(h, cx, "rhine-credits-query").await?;
    anyhow::ensure!(
        host.lock().unwrap()["calls"].as_array().unwrap().len() == count,
        "Disabled query emitted a request"
    );
    replace(h, cx, json!({"creditsLookup":{"status":"unqueried"}})).await?;
    host.lock().unwrap()["fail"] = json!(true);
    click(h, cx, "rhine-tone-Night")?;
    frame(h, cx).await?;
    press(h, cx, "rhine-credits-query").await?;
    let mut records = vec![];
    shot(h, cx, out, "night-query-failure-toast", &mut records).await?;
    anyhow::ensure!(
        state(h, cx)?["creditsFeedback"] == "无法开始查询：受控提交失败。已有制作信息仍然保留。",
        "Failed submission feedback"
    );
    host.lock().unwrap()["fail"] = json!(false);
    press(h, cx, "rhine-introduction-ai").await?;
    frame(h, cx).await?;
    let ai: Value = h.update(cx, |_, _, cx| {
        serde_json::from_str(
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .values
                .get("rhine-settings")
                .unwrap(),
        )
    })??;
    anyhow::ensure!(
        ai["introScope"] == "selected"
            && ai["introAiOpen"] == true
            && ai["introScopeFocused"] == true,
        "AI selected entry"
    );
    anyhow::ensure!(
        ai["scroll"][0].as_f64().unwrap() < 0.,
        "AI content not visible"
    );
    anyhow::ensure!(
        !events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.starts_with("PlayAlbum") || e.starts_with("TogglePlayback")),
        "Behavior probe played audio"
    );
    std::fs::write(
        out.join("album-content-behavior-receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"hidden":true,"noAudioPlayback":true,"checks":{"spaceCloses":true,"enterOpens":true,"tabClearsDetails":true,"tabHomeEndArrows":true,"retrySelectedForce":true,"disabledNoRequest":true,"failureToast":true,"aiSelectedEntry":true},"calls":host.lock().unwrap()["calls"],"ai":ai,"records":records}),
        )?,
    )?;
    drop(subscription);
    Ok(())
}

/// Captures the actual 5.5-second toast immediately after a deferred reply.
pub(super) async fn toast(h: H, cx: &mut AsyncApp, out: &Path) -> Result<()> {
    let (host, subscription) = mock_host(h, cx)?;
    click(h, cx, "rhine-open-album")?;
    frame(h, cx).await?;
    click(h, cx, "rhine-tab-about")?;
    frame(h, cx).await?;
    click(h, cx, "rhine-tone-Night")?;
    frame(h, cx).await?;
    host.lock().unwrap()["holdCredits"] = json!(true);
    press(h, cx, "rhine-credits-query").await?;
    let request = host.lock().unwrap()["heldCredits"]
        .as_u64()
        .context("Deferred credits request missing")?;
    h.update(cx, |v, _, cx| {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .remove("rhine-album-toast");
        v.finish_host_request(
            "music.metadata.operate",
            request,
            Err("受控提交失败".into()),
            cx,
        );
    })?;
    // Avoid the general multi-frame settle helper: the toast is intentionally transient.
    snap(h, cx, out, "night-query-failure-toast")?;
    let captured = state(h, cx)?;
    anyhow::ensure!(
        captured["elements"]["rhine-album-toast"]
            .as_array()
            .is_some_and(|b| !b.is_empty()),
        "Toast was not painted at capture"
    );
    anyhow::ensure!(
        captured["creditsFeedback"] == "无法开始查询：受控提交失败。已有制作信息仍然保留。",
        "Submission text"
    );
    std::fs::write(
        out.join("album-content-toast-receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"hidden":true,"toastPainted":true,"surfaceTextColor":"#162234","state":captured,"calls":host.lock().unwrap()["calls"]}),
        )?,
    )?;
    drop(subscription);
    Ok(())
}
