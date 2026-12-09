//! Real hidden native inputs for the pinned Settings dialog and isolated host replies.
use super::*;
use serde_json::{Value, json};
type H = WindowHandle<RhineView>;
fn read(h: H, cx: &mut AsyncApp) -> Result<Value> {
    h.update(cx, |v, _, cx| {
        let mut state: Value = serde_json::from_str(
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .values
                .get("rhine-settings")
                .map(String::as_str)
                .unwrap_or("{}"),
        )?;
        state["preferences"] = serde_json::to_value(&v.preferences)?;
        state["elements"] =
            serde_json::to_value(&cx.global::<twilight_ui::audit::NativeUiAudit>().elements)?;
        Ok(state)
    })?
}
fn key(h: H, cx: &mut AsyncApp, value: &'static str) -> Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        w.dispatch_keystroke(Keystroke::parse(value).unwrap(), cx);
    })?;
    Ok(())
}
async fn supplement(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    state: &Arc<Mutex<Value>>,
) -> Result<Value> {
    let raw = h.update(cx, |_, w, _| {
        twilight_app::capture::extract_window_hwnd(w).unwrap().0 as usize
    })?;
    cx.background_executor()
        .spawn(async move { resize_hidden(raw, 1440, 960) })
        .await?;
    frame(h, cx).await?;
    click(h, cx, "rhine-settings")?;
    frame(h, cx).await?;
    click(h, cx, "rhine-settings-tab-library")?;
    frame(h, cx).await?;
    press(h, cx, "rhine-settings-fold-musicbrainz").await?;
    input(
        h,
        cx,
        "rhine-settings-input-metadata-contact",
        "https://example.org/contact",
    )
    .await?;
    press(h, cx, "rhine-settings-metadata-online").await?;
    let rules = state.lock().unwrap()["metadata"]["value"]["rules"].clone();
    press(h, cx, "rhine-settings-save-config").await?;
    anyhow::ensure!(
        state.lock().unwrap()["metadata"]["value"]["rules"] == rules,
        "config write lost genre rules"
    );
    anyhow::ensure!(
        state.lock().unwrap()["metadata"]["value"]["config"]["musicBrainzContact"]
            == "https://example.org/contact",
        "config contact not saved"
    );
    press(h, cx, "rhine-settings-edit-genres").await?;
    frame(h, cx).await?;
    anyhow::ensure!(read(h, cx)?["genreFocused"] == true, "genre reopen focus");
    press(h, cx, "rhine-settings-back-genres").await?;
    frame(h, cx).await?;
    anyhow::ensure!(
        read(h, cx)?["editGenresFocused"] == true,
        "genre cancel focus restoration"
    );
    press(h, cx, "rhine-settings-fold-intro-ai").await?;
    press(h, cx, "rhine-settings-preview-result").await?;
    anyhow::ensure!(
        h.update(cx, |v, _, _| v
            .host_results
            .contains_key("music.metadata.preview"))?,
        "preview absent"
    );
    press(h, cx, "rhine-settings-metadata-replace").await?;
    anyhow::ensure!(
        !h.update(cx, |v, _, _| v
            .host_results
            .contains_key("music.metadata.preview"))?,
        "replace did not invalidate preview"
    );
    input(
        h,
        cx,
        "rhine-settings-input-metadata-json",
        r#"{"version":1,"albums":[],"revision":"old"}"#,
    )
    .await?;
    state.lock().unwrap()["conflict"] = json!(true);
    press(h, cx, "rhine-settings-preview-result").await?;
    anyhow::ensure!(
        h.update(
            cx,
            |v, _, _| v.host_results["music.metadata.preview"]["counts"]["conflict"] == 1
        )?,
        "conflict absent"
    );
    press(h, cx, "rhine-settings-preview-entry-0").await?;
    snap(h, cx, out, "supplement-conflict")?;
    press(h, cx, "rhine-settings-reconcile-result").await?;
    frame(h, cx).await?;
    let expected = h
        .update(cx, |v, _, _| {
            v.host_results.get("music.metadata.previewInput").cloned()
        })?
        .context("reconciled preview missing")?;
    anyhow::ensure!(
        expected["result"]["reconciled"] == true && expected["allowReplace"] == true,
        "reconcile did not preview latest result {expected}"
    );
    anyhow::ensure!(
        read(h, cx)?["notice"]
            .as_str()
            .is_some_and(|s| s.contains("已核对并更新 1 项")),
        "reconcile outcome lost"
    );
    press(h, cx, "rhine-settings-import-result").await?;
    anyhow::ensure!(
        state.lock().unwrap()["calls"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["params"]["operation"] == "import" && c["params"]["body"] == expected),
        "import did not use preview input"
    );
    anyhow::ensure!(
        !h.update(cx, |v, _, _| v
            .host_results
            .contains_key("music.metadata.preview"))?,
        "import retained preview"
    );
    snap(h, cx, out, "supplement-imported")?;
    press(h, cx, "rhine-settings-preview-result").await?;
    input(
        h,
        cx,
        "rhine-settings-input-metadata-json",
        r#"{"version":1,"albums":[],"revision":"changed"}"#,
    )
    .await?;
    anyhow::ensure!(
        !h.update(cx, |v, _, _| v
            .host_results
            .contains_key("music.metadata.preview"))?,
        "draft did not invalidate preview"
    );
    press(h, cx, "rhine-settings-preview-result").await?;
    h.update(cx, |v, _, cx| {
        let mut albums = v.albums.clone();
        albums[0].description = Some("Updated catalog fixture".into());
        v.replace_catalog(albums, 99, cx);
    })?;
    frame(h, cx).await?;
    anyhow::ensure!(
        !h.update(cx, |v, _, _| v
            .host_results
            .contains_key("music.metadata.preview"))?,
        "catalog did not invalidate preview"
    );
    snap(h, cx, out, "supplement-catalog-changed")?;
    state.lock().unwrap()["holdPreview"] = json!(true);
    press(h, cx, "rhine-settings-preview-result").await?;
    h.update(cx, |v, _, cx| {
        let mut albums = v.albums.clone();
        albums[0].description = Some("Changed while preview was pending".into());
        v.replace_catalog(albums, 100, cx);
    })?;
    let held = state.lock().unwrap()["heldPreview"].clone();
    anyhow::ensure!(held.is_object(), "deferred preview absent");
    h.update(cx, |v, _, cx| {
        v.finish_host_request(
            "music.metadata.operate",
            held["request"].as_u64().unwrap(),
            Ok(held["value"].clone()),
            cx,
        )
    })?;
    frame(h, cx).await?;
    anyhow::ensure!(
        !h.update(cx, |v, _, _| v
            .host_results
            .contains_key("music.metadata.preview"))?,
        "late response revived invalid preview"
    );
    press(h, cx, "rhine-settings-preview-result").await?;
    let failed = state.lock().unwrap()["heldPreview"].clone();
    h.update(cx, |v, _, cx| {
        v.finish_host_request(
            "music.metadata.operate",
            failed["request"].as_u64().unwrap(),
            Err("Fixture preview failure".into()),
            cx,
        )
    })?;
    frame(h, cx).await?;
    anyhow::ensure!(
        read(h, cx)?["notice"] == "Fixture preview failure",
        "settings failure feedback absent"
    );
    state.lock().unwrap()["holdPreview"] = json!(false);
    key(h, cx, "escape")?;
    frame(h, cx).await?;
    h.update(cx,|v,_,cx|v.host("music.metadata.operate",json!({"operation":"preview","body":{"result":{"origin":"workbench"},"allowReplace":false}}),cx))?;
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, _| v
            .host_results
            .get("music.metadata.previewInput")
            .is_some_and(|b| b["result"]["origin"] == "workbench")
            && v.host_results
                .get("music.metadata.preview")
                .is_some_and(|p| p["canApply"] == true))?,
        "settings failure altered independent workbench preview"
    );
    h.update(cx, |v, _, cx| {
        v.preferences.reduced = false;
        v.preferences.motion_speed = 1.;
        cx.notify();
    })?;
    click(h, cx, "rhine-settings")?;
    draw_once(h, cx)?;
    let opening = read(h, cx)?;
    anyhow::ensure!(
        opening["transitioning"] == true && opening["alpha"].as_f64().unwrap() < 1.,
        "entrance animation absent"
    );
    frame(h, cx).await?;
    frame(h, cx).await?;
    frame(h, cx).await?;
    anyhow::ensure!(read(h, cx)?["alpha"] == 1., "entrance did not settle");
    click(h, cx, "rhine-settings-tab-display")?;
    draw_once(h, cx)?;
    anyhow::ensure!(read(h, cx)?["tabAnimating"] == true, "tab animation absent");
    frame(h, cx).await?;
    frame(h, cx).await?;
    frame(h, cx).await?;
    key(h, cx, "escape")?;
    draw_once(h, cx)?;
    anyhow::ensure!(
        h.update(cx, |v, _, _| v.workspace.is_some())?,
        "exit skipped animation"
    );
    frame(h, cx).await?;
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, _| v.workspace.is_none())?,
        "exit did not settle"
    );
    click(h, cx, "rhine-settings")?;
    draw_once(h, cx)?;
    h.update(cx, |v, _, cx| {
        v.preferences.reduced = true;
        cx.notify();
    })?;
    draw_once(h, cx)?;
    anyhow::ensure!(
        read(h, cx)?["alpha"] == 1. && read(h, cx)?["transitioning"] == false,
        "reduced motion failed to finish transition"
    );
    key(h, cx, "escape")?;
    draw_once(h, cx)?;
    anyhow::ensure!(
        h.update(cx, |v, _, _| v.workspace.is_none())?,
        "reduced close not immediate"
    );
    Ok(
        json!({"configPreservesRules":true,"genreEntryAndReturnFocus":true,"replaceDraftCatalogInvalidate":true,"latePreviewCannotRevive":true,"failedRequestCannotAffectWorkbench":true,"conflictReconcilePreviewImport":true,"importUsesExactPreviewInput":true,"modalAndTabAnimation":true,"reducedMotionCompletesTransition":true}),
    )
}
fn draw_once(h: H, cx: &mut AsyncApp) -> Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.simulate_next_frame(cx);
        w.refresh();
        w.draw(cx).clear(cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn wheel(h: H, cx: &mut AsyncApp, delta: f32) -> Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        let b = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get("rhine-settings-page")
            .and_then(|b| b.first())
            .copied()
            .unwrap();
        w.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: point(px(b[0] + b[2] * 0.8), px(b[1] + b[3] * 0.5)),
                delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
                ..Default::default()
            }),
            cx,
        );
    })?;
    Ok(())
}
async fn reveal(h: H, cx: &mut AsyncApp, id: &str) -> Result<()> {
    for _ in 0..20 {
        let s = read(h, cx)?;
        let b = s["elements"][id][0]
            .as_array()
            .with_context(|| format!("missing {id}"))?;
        let top = s["pageBounds"][1].as_f64().unwrap_or(220.);
        let bottom = top + s["pageBounds"][3].as_f64().unwrap_or(600.);
        let y = b[1].as_f64().unwrap();
        let height = b[3].as_f64().unwrap();
        if y >= top + 3. && y + height <= bottom - 3. {
            return Ok(());
        }
        wheel(
            h,
            cx,
            if y < top {
                (top - y + 24.) as f32
            } else {
                (bottom - y - height - 24.) as f32
            },
        )?;
        frame(h, cx).await?;
    }
    anyhow::bail!("unreachable {id}")
}
async fn press(h: H, cx: &mut AsyncApp, id: &str) -> Result<()> {
    reveal(h, cx, id).await?;
    click(h, cx, id)?;
    frame(h, cx).await
}
async fn input(h: H, cx: &mut AsyncApp, id: &str, value: &str) -> Result<()> {
    press(h, cx, id).await?;
    key(h, cx, "ctrl-a")?;
    cx.update_window(h.into(), |_, w, cx| {
        w.dispatch_keystroke(
            Keystroke {
                key: "text".into(),
                key_char: Some(value.into()),
                modifiers: Default::default(),
            },
            cx,
        );
    })?;
    frame(h, cx).await
}
async fn shot(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    name: &str,
    records: &mut Vec<Value>,
) -> Result<()> {
    frame(h, cx).await?;
    let target = match name {
        "quality-expanded" | "quality-custom" => 475.,
        "sound-output" => 526.,
        "advanced" => 1319.,
        "about" => 1479.,
        "library-arrangement" => 363.,
        "introduction-export" => 879.,
        "introduction-preview" => 1878.,
        "introduction-status" => 789.,
        "metadata-config" | "genre-saved" => 1461.,
        _ => 0.,
    };
    let before = read(h, cx)?;
    let index = usize::from(before["tab"] == "display");
    let current = before["scroll"][index].as_f64().unwrap_or(0.) as f32;
    wheel(h, cx, -target - current)?;
    frame(h, cx).await?;
    snap(h, cx, out, name)?;
    let mut s = read(h, cx)?;
    s["name"] = json!(name);
    records.push(s);
    Ok(())
}
pub(super) async fn run(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    events: &Arc<Mutex<Vec<String>>>,
) -> Result<()> {
    let state = Arc::new(Mutex::new(
        json!({"metadata":{"revision":1,"value":{"config":{"onlineEnabled":false,"musicBrainzContact":""}}},"calls":[],"export":null,"conflict":false}),
    ));
    let shared = state.clone();
    let entity = h.update(cx, |_, _, cx| cx.entity())?;
    let subscription=cx.update(|cx|cx.subscribe(&entity,move|view,event:&RhineAction,cx|{
        match event {
            RhineAction::ExportIntroductionTask(content)=>{shared.lock().unwrap()["export"]=json!(content);let view=view.clone();cx.defer(move|cx|view.update(cx,|v,cx|v.introduction_export_result(Ok(true),cx)));return;},
            RhineAction::ChooseIntroductionResult=>{let view=view.clone();cx.defer(move|cx|view.update(cx,|v,cx|v.introduction_file_result(Ok(Some(("fixture.json".into(),"{\"version\":1,\"albums\":[]}".into()))),cx)));return;},
            RhineAction::SetVolume(volume)=>{let volume=*volume;let view=view.clone();cx.defer(move|cx|view.update(cx,|v,cx|{let mut p=v.playback.clone();p.volume=volume;v.set_playback(p,cx);}));return;},
            RhineAction::SetTransition(mode)=>{let mode=mode.clone();let view=view.clone();cx.defer(move|cx|view.update(cx,|v,cx|{let mut p=v.playback.clone();p.transition=mode;v.set_playback(p,cx);}));return;},_=>{}
        }
        let RhineAction::Host{method,params,request}=event else{return};let mut s=shared.lock().unwrap();s["calls"].as_array_mut().unwrap().push(json!({"method":method,"params":params}));
        let value=match method.as_str(){"music.metadata.read"=>s["metadata"].clone(),"music.metadata.write"=>{assert_eq!(s["metadata"]["revision"],params["revision"]);s["metadata"]=json!({"revision":params["revision"].as_u64().unwrap()+1,"value":params["value"]});s["metadata"].clone()},"audio.read"=>json!({"output":"controlled-host","device":"bridge","devices":[]}),
            "music.metadata.operate"=>match params["operation"].as_str().unwrap_or(""){"status"=>json!({}),"task"=>json!({"version":1,"albums":[{"id":"album-0000","title":"回声档案 0001","artist":"SYNTHETIC ENSEMBLE 1","expectedRevision":"fixture-1"}]}),"preview"=>json!({"canApply":s["conflict"]!=true,"counts":{"add":if s["conflict"]==true{0}else{1},"replace":0,"skip":0,"conflict":if s["conflict"]==true{1}else{0}},"entries":[{"id":"album-0000","title":"回声档案 0001","artist":"SYNTHETIC ENSEMBLE 1","action":if s["conflict"]==true{"conflict"}else{"add"},"reason":if s["conflict"]==true{"本机介绍修订已更新，需要核对旧版本记录。"}else{"已核对专辑身份与来源。"},"description":"这是隔离测试提供的专辑介绍，用于核验正文与来源的展示。","sources":[{"name":"受控资料来源","url":"https://example.org/album","kind":"editorial","author":"Fixture Author","license":"用户提供"}]}]}),"reconcile"=>{s["conflict"]=json!(false);let mut result=params["body"]["result"].clone();result["reconciled"]=json!(true);json!({"result":result,"rebound":1,"unresolved":[]})},"import"=>json!({"imported":1,"backup":"fixture-backup"}),_=>json!({})},_=>json!({})};if method=="music.metadata.operate"&&params["operation"]=="preview"&&s["holdPreview"]==true{s["heldPreview"]=json!({"request":request,"value":value});return;}drop(s);let method=method.clone();let request=*request;let view=view.clone();cx.defer(move|cx|view.update(cx,|v,cx|v.finish_host_request(&method,request,Ok(value),cx)));
    }));
    let mut records = vec![];
    click(h, cx, "rhine-settings")?;
    frame(h, cx).await?;
    shot(h, cx, out, "display-top", &mut records).await?;
    let initial = read(h, cx)?;
    anyhow::ensure!(
        initial["tab"] == "display" && initial["closeFocused"] == true,
        "initial focus/tab {initial}"
    );
    key(h, cx, "shift-tab")?;
    frame(h, cx).await?;
    anyhow::ensure!(
        read(h, cx)?["focusInside"] == true,
        "focus escaped backwards"
    );
    click(h, cx, "rhine-settings-close")?;
    frame(h, cx).await?;
    click(h, cx, "rhine-settings")?;
    frame(h, cx).await?;
    press(h, cx, "rhine-settings-fold-quality").await?;
    shot(h, cx, out, "quality-expanded", &mut records).await?;
    press(h, cx, "rhine-settings-quality-preset").await?;
    click(h, cx, "rhine-settings-option-quality-preset-high")?;
    frame(h, cx).await?;
    press(h, cx, "rhine-settings-scale").await?;
    key(h, cx, "home")?;
    key(h, cx, "right")?;
    frame(h, cx).await?;
    anyhow::ensure!(
        read(h, cx)?["preferences"]["renderQuality"]["scale"] == 55.,
        "scale step"
    );
    for _ in 0..16 {
        key(h, cx, "right")?;
        frame(h, cx).await?;
    }
    anyhow::ensure!(
        read(h, cx)?["preferences"]["renderQuality"]["scale"] == 135.,
        "scale screenshot alignment"
    );
    shot(h, cx, out, "quality-custom", &mut records).await?;
    press(h, cx, "rhine-settings-quality-preset").await?;
    click(h, cx, "rhine-settings-option-quality-preset-original")?;
    frame(h, cx).await?;
    press(h, cx, "rhine-settings-fold-quality").await?;
    press(h, cx, "rhine-settings-volume").await?;
    key(h, cx, "home")?;
    key(h, cx, "right")?;
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, _| v.playback.volume)? == 0.01,
        "volume fine step"
    );
    for _ in 0..65 {
        key(h, cx, "right")?;
        frame(h, cx).await?;
    }
    press(h, cx, "rhine-settings-song-transition").await?;
    click(h, cx, "rhine-settings-option-song-transition-fade-in-out")?;
    frame(h, cx).await?;
    shot(h, cx, out, "sound-output", &mut records).await?;
    press(h, cx, "rhine-settings-fold-developer").await?;
    press(h, cx, "rhine-settings-developerMode").await?;
    press(h, cx, "rhine-settings-motionDebug").await?;
    shot(h, cx, out, "advanced", &mut records).await?;
    press(h, cx, "rhine-settings-fold-about").await?;
    wheel(h, cx, -10000.)?;
    shot(h, cx, out, "about", &mut records).await?;
    let display_scroll = read(h, cx)?["scroll"][1].clone();
    click(h, cx, "rhine-settings-tab-library")?;
    frame(h, cx).await?;
    shot(h, cx, out, "library-top", &mut records).await?;
    input(
        h,
        cx,
        "rhine-settings-input-roots",
        "D:/Fixture/Music\nD:/Fixture/Archive",
    )
    .await?;
    press(h, cx, "rhine-settings-scan").await?;
    std::fs::write(
        out.join("scan-check.json"),
        serde_json::to_vec_pretty(&state.lock().unwrap().clone())?,
    )?;
    anyhow::ensure!(
        state.lock().unwrap()["calls"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["method"] == "music.scan"
                && c["params"]["roots"] == json!(["D:/Fixture/Music", "D:/Fixture/Archive"])),
        "scan roots request"
    );
    press(h, cx, "rhine-settings-array").await?;
    click(h, cx, "rhine-settings-option-array-realistic")?;
    frame(h, cx).await?;
    shot(h, cx, out, "library-arrangement", &mut records).await?;
    press(h, cx, "rhine-settings-fold-intro-ai").await?;
    press(h, cx, "rhine-settings-intro-batch").await?;
    shot(h, cx, out, "introduction-export", &mut records).await?;
    press(h, cx, "rhine-settings-export-task").await?;
    anyhow::ensure!(
        state.lock().unwrap()["export"]
            .as_str()
            .is_some_and(|s| s.contains("RHINE_ALBUM_TASK")),
        "export task"
    );
    press(h, cx, "rhine-settings-choose-result").await?;
    press(h, cx, "rhine-settings-preview-result").await?;
    press(h, cx, "rhine-settings-preview-entry-0").await?;
    shot(h, cx, out, "introduction-preview", &mut records).await?;
    press(h, cx, "rhine-settings-fold-intro-ai").await?;
    press(h, cx, "rhine-settings-fold-intro-public").await?;
    shot(h, cx, out, "introduction-status", &mut records).await?;
    press(h, cx, "rhine-settings-fold-musicbrainz").await?;
    press(h, cx, "rhine-settings-input-metadata-contact").await?;
    shot(h, cx, out, "metadata-config", &mut records).await?;
    press(h, cx, "rhine-settings-edit-genres").await?;
    shot(h, cx, out, "genre-editor", &mut records).await?;
    anyhow::ensure!(read(h, cx)?["genreFocused"] == true, "genre editor focus");
    input(h, cx, "rhine-settings-input-genres", "{invalid").await?;
    press(h, cx, "rhine-settings-save-genres").await?;
    anyhow::ensure!(read(h, cx)?["genreEditor"] == true, "invalid genre closed");
    shot(h, cx, out, "genre-error", &mut records).await?;
    input(
        h,
        cx,
        "rhine-settings-input-genres",
        r#"{"version":1,"genres":[{"id":"g0","name":"Ambient","aliases":[]}],"albumOverrides":{}}"#,
    )
    .await?;
    press(h, cx, "rhine-settings-save-genres").await?;
    anyhow::ensure!(
        read(h, cx)?["genreEditor"] == false,
        "genre save remained editor"
    );
    shot(h, cx, out, "genre-saved", &mut records).await?;
    anyhow::ensure!(
        read(h, cx)?["editGenresFocused"] == true,
        "genre save focus restoration"
    );
    click(h, cx, "rhine-settings-tab-display")?;
    frame(h, cx).await?;
    anyhow::ensure!(
        read(h, cx)?["scroll"][1] == display_scroll,
        "tab scroll was lost"
    );
    wheel(h, cx, 10000.)?;
    frame(h, cx).await?;
    press(h, cx, "rhine-settings-theme-night").await?;
    shot(h, cx, out, "display-night", &mut records).await?;
    let raw = h.update(cx, |_, w, _| {
        twilight_app::capture::extract_window_hwnd(w).unwrap().0 as usize
    })?;
    cx.background_executor()
        .spawn(async move { resize_hidden(raw, 390, 844) })
        .await?;
    shot(h, cx, out, "display-night-portrait", &mut records).await?;
    click(h, cx, "rhine-settings-tab-library")?;
    frame(h, cx).await?;
    wheel(h, cx, 10000.)?;
    shot(h, cx, out, "library-night-portrait", &mut records).await?;
    cx.background_executor()
        .spawn(async move { resize_hidden(raw, 900, 460) })
        .await?;
    frame(h, cx).await?;
    click(h, cx, "rhine-settings-tab-display")?;
    frame(h, cx).await?;
    wheel(h, cx, 10000.)?;
    shot(h, cx, out, "display-short", &mut records).await?;
    key(h, cx, "escape")?;
    frame(h, cx).await?;
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, _| v.workspace.is_none())?,
        "escape did not close"
    );
    let supplement = supplement(h, cx, out, &state).await?;
    std::fs::write(
        out.join("settings-receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"hidden":true,"noAudioPlayback":true,"sourceVersion":"0.2.9","supplement":supplement,"records":records,"host":state.lock().unwrap().clone(),"events":events.lock().unwrap().clone()}),
        )?,
    )?;
    drop(subscription);
    Ok(())
}
