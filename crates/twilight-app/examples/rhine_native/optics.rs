//! Fixed camera, album and quality evidence for source physical-shell equations.
use super::*;
use serde_json::{Value, json};
type H = WindowHandle<RhineView>;

fn read(h: H, cx: &mut AsyncApp) -> Result<Value> {
    h.update(cx, |v, w, _| {
        let f = v.scene.frame(f32::from(w.viewport_size().width), f32::from(w.viewport_size().height), 0.);
        let day = f.tone == twilight_gpu_fx::rhine::ArchiveTone::Day;
        let materials = json!({
            "provenance":"twilight-gpu-fx/rhine/renderer.rs material upload contract, derived from the same frame tone/detail; not GPU readback",
            "ior":1.46,"attenuationColor":if day{"#f3e9db"}else{"#dceafd"},"diffuserAttenuationColor":"#f3e9db","thinLidPaperLodFactor":0.16,
            "Frosted_Polymer":{"roughness":if day{0.40-0.06*f.detail}else{0.34-0.07*f.detail},"transmission":if day{0.94}else{0.96},"thickness":if day{0.022}else{0.018},"attenuationDistance":if day{3.8}else{5.},"color":if day{"#fffdf8"}else{"#f6fbff"},"clearcoat":0.08,"clearcoatRoughness":0.38},
            "Ivory_Edges":{"roughness":if day{0.52}else{0.25},"transmission":if day{0.64}else{0.88},"thickness":if day{0.10}else{0.06},"attenuationDistance":if day{2.}else{4.5},"color":if day{"#e7e1d8"}else{"#f6fbff"},"clearcoat":0.16,"clearcoatRoughness":0.2},
            "Optical_Diffuser":{"roughness":if day{0.46}else{0.38},"transmission":if day{0.70}else{0.80},"thickness":if day{0.05}else{0.038},"attenuationDistance":if day{2.}else{4.5},"color":if day{"#ece6dc"}else{"#c6d6e5"},"clearcoat":0.08,"clearcoatRoughness":0.38}
        });
        json!({"selected":v.selected_album().map(|a|a.id.clone()),"cell":v.scene.selected,"mode":format!("{:?}",v.mode),"camera":f.camera,"cameraNear":5.,"cameraFar":300.,"viewport":f.logical_size,"detail":f.detail,"theme":f.tone,"lighting":f.lighting,"quality":f.quality,"preferences":v.preferences,"materials":materials})
    })
}
async fn shot(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    name: &str,
    mode: &str,
    detail: bool,
    records: &mut Vec<Value>,
) -> Result<()> {
    frame(h, cx).await?;
    cx.update_window(h.into(), |_, w, _| {
        hidden(w)?;
        w.render_to_image()?;
        Ok::<_, anyhow::Error>(())
    })??;
    cx.background_executor()
        .timer(Duration::from_millis(350))
        .await;
    frame(h, cx).await?;
    let mut s = read(h, cx)?;
    anyhow::ensure!(
        s["selected"] == "album-0000",
        "optics selected album changed: {s}"
    );
    anyhow::ensure!(
        s["lighting"]["mode"] == mode,
        "unexpected optical light mode: {s}"
    );
    anyhow::ensure!(
        s["mode"] == if detail { "Album" } else { "Shelf" },
        "unexpected optical page: {s}"
    );
    anyhow::ensure!(
        (s["detail"].as_f64().unwrap() - if detail { 1. } else { 0. }).abs() < 0.001,
        "unsettled optical camera: {s}"
    );
    anyhow::ensure!(
        s["preferences"]["quality"] == "original" && s["preferences"]["reduced"] == true,
        "quality changed"
    );
    snap(h, cx, out, name)?;
    s["name"] = json!(name);
    records.push(s);
    Ok(())
}
fn bounds(cx: &mut AsyncApp, id: &str) -> Result<[f32; 4]> {
    cx.update(|cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get(id)
            .and_then(|v| v.first())
            .copied()
            .with_context(|| format!("missing {id}"))
    })
}
async fn reveal(h: H, cx: &mut AsyncApp, id: &str, settings: bool) -> Result<()> {
    for _ in 0..10 {
        let b = bounds(cx, id)?;
        let page = if settings {
            bounds(cx, "rhine-settings-page")?
        } else {
            [33., 160., 290., 700.]
        };
        if b[1] >= page[1] && b[1] + b[3] <= page[1] + page[3] {
            return Ok(());
        }
        let dy = if b[1] < page[1] {
            page[1] - b[1] + 20.
        } else {
            page[1] + page[3] - b[1] - b[3] - 20.
        };
        cx.update_window(h.into(), |_, w, cx| {
            w.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position: point(px(page[0] + page[2] * 0.75), px(page[1] + 20.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                    ..Default::default()
                }),
                cx,
            )
        })?;
        frame(h, cx).await?;
    }
    anyhow::bail!("unreachable {id}")
}
async fn lighting(h: H, cx: &mut AsyncApp, mode: &str) -> Result<()> {
    click(h, cx, "rhine-settings")?;
    frame(h, cx).await?;
    reveal(h, cx, "rhine-settings-fold-developer", true).await?;
    click(h, cx, "rhine-settings-fold-developer")?;
    frame(h, cx).await?;
    reveal(h, cx, "rhine-settings-developerMode", true).await?;
    click(h, cx, "rhine-settings-developerMode")?;
    frame(h, cx).await?;
    click(h, cx, "rhine-settings-close")?;
    frame(h, cx).await?;
    let id = format!("rhine-dev-mode-{mode}");
    reveal(h, cx, &id, false).await?;
    click(h, cx, &id)?;
    frame(h, cx).await?;
    reveal(h, cx, "rhine-dev-lighting-close", false).await?;
    click(h, cx, "rhine-dev-lighting-close")?;
    frame(h, cx).await?;
    Ok(())
}
pub(super) async fn run(
    h: H,
    cx: &mut AsyncApp,
    out: &Path,
    events: &Arc<Mutex<Vec<String>>>,
) -> Result<()> {
    let entity = h.update(cx, |_, _, cx| cx.entity())?;
    let subscription = cx.update(|cx| {
        cx.subscribe(&entity, |view, event: &RhineAction, cx| {
            let RhineAction::Host {
                method,
                params,
                request,
            } = event
            else {
                return;
            };
            let value = match method.as_str() {
                "music.metadata.read" => json!({"revision":1,"value":{"config":{}}}),
                "music.metadata.operate" => {
                    assert_eq!(params["operation"], "status");
                    json!({})
                }
                "audio.read" => json!({"devices":[]}),
                _ => json!({}),
            };
            let view = view.clone();
            let method = method.clone();
            let request = *request;
            cx.defer(move |cx| {
                view.update(cx, |v, cx| {
                    v.finish_host_request(&method, request, Ok(value), cx)
                })
            });
        })
    });
    let mut records = vec![];
    shot(h, cx, out, "day-shelf", "guided", false, &mut records).await?;
    click(h, cx, "rhine-open-album")?;
    shot(h, cx, out, "day-detail", "guided", true, &mut records).await?;
    lighting(h, cx, "baseline").await?;
    shot(
        h,
        cx,
        out,
        "day-detail-baseline",
        "baseline",
        true,
        &mut records,
    )
    .await?;
    click(h, cx, "rhine-tone-Night")?;
    shot(
        h,
        cx,
        out,
        "night-detail-baseline",
        "baseline",
        true,
        &mut records,
    )
    .await?;
    lighting(h, cx, "guided").await?;
    shot(h, cx, out, "night-detail", "guided", true, &mut records).await?;
    click(h, cx, "rhine-back")?;
    shot(h, cx, out, "night-shelf", "guided", false, &mut records).await?;
    let raw = h.update(cx, |_, w, _| {
        twilight_app::capture::extract_window_hwnd(w).unwrap().0 as usize
    })?;
    cx.background_executor()
        .spawn(async move { resize_hidden(raw, 390, 844) })
        .await?;
    shot(
        h,
        cx,
        out,
        "night-shelf-portrait",
        "guided",
        false,
        &mut records,
    )
    .await?;
    click(h, cx, "rhine-open-album")?;
    shot(
        h,
        cx,
        out,
        "night-detail-portrait",
        "guided",
        true,
        &mut records,
    )
    .await?;
    anyhow::ensure!(
        !events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.starts_with("PlayAlbum") || e.starts_with("TogglePlayback")),
        "optical probe played music"
    );
    std::fs::write(
        out.join("optics-receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":true,"hidden":true,"noAudioPlayback":true,"records":records,"events":events.lock().unwrap().clone()}),
        )?,
    )?;
    drop(subscription);
    Ok(())
}
