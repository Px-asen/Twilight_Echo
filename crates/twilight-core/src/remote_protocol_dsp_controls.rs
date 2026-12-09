use super::*;
pub(super) fn public_state(revision: u64, cfg: &ZoneDspConfig) -> Value {
    let raw =
        serde_json::to_value(crate::hub::hub_zones::zone_dsp::processing(cfg)).unwrap_or_default();
    let mut processing = serde_json::Map::new();
    for key in [
        "dspEnabled",
        "directMode",
        "eqEnabled",
        "eqMode",
        "eqPreamp",
        "eqBands",
        "crossfeedEnabled",
        "crossfeedStrength",
        "convolverEnabled",
    ] {
        processing.insert(key.into(), raw[key].clone());
    }
    json!({"revision":revision,"processing":processing,"scenes":cfg.scenes.iter().map(|s|json!({"id":s.id,"name":s.name,"enabled":s.is_enabled()})).collect::<Vec<_>>(),"activeSceneId":cfg.active_scene_id,"pinnedSceneId":cfg.pinned_scene_id})
}
pub(super) fn public_status(rt: &TwilightRuntime) -> Result<Value> {
    let n = rt.app.playback().native().ok_or(Failure("NOT_FOUND"))?;
    let raw = serde_json::to_value(n.engine.dsp_graph_status().map_err(fail)?)?;
    let mut out = serde_json::Map::new();
    for key in [
        "revision",
        "requestedRevision",
        "appliedRevision",
        "applyState",
        "activeSceneId",
        "compileState",
        "totalLatencyFrames",
        "latencySampleRate",
        "totalTailFrames",
    ] {
        out.insert(key.into(), raw[key].clone());
    }
    out.insert(
        "nodes".into(),
        json!(
            raw["nodes"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|n| {
                    let mut node = serde_json::Map::new();
                    for key in [
                        "id",
                        "type",
                        "enabled",
                        "active",
                        "bypassed",
                        "latencyFrames",
                        "format",
                    ] {
                        node.insert(key.into(), n[key].clone());
                    }
                    node
                })
                .collect::<Vec<_>>()
        ),
    );
    out.insert(
        "outputStage".into(),
        if raw["outputStage"].is_object() {
            let mut o = serde_json::Map::new();
            for key in [
                "actualSampleRate",
                "effectiveResampler",
                "resampled",
                "headroomGainDb",
                "active",
            ] {
                o.insert(key.into(), raw["outputStage"][key].clone());
            }
            Value::Object(o)
        } else {
            Value::Null
        },
    );
    Ok(Value::Object(out))
}
pub(super) async fn edit(
    rt: &TwilightRuntime,
    state: &mut State,
    zone: &str,
    cfg: ZoneDspConfig,
    assets: &[DspAssetRecord],
    name: &str,
    p: &Value,
) -> Result<()> {
    // The original shared validator owns the wire contract; desktop-only paths and graph injection stay unavailable.
    let validation = rt
        .remote_library_read("remote.dsp.validate", json!({"name":name,"payload":p}))
        .await?;
    if validation != true {
        return Err(Failure("INVALID_REQUEST"));
    }
    let e = &p["edit"];
    if e["kind"] == "apply" {
        if !e["id"].is_null() {
            return edits::edit(rt,state,zone,cfg,assets,&json!({"kind":"applyScene","sceneId":e["id"],"confirmDsdPcmFallback":e["confirmDsdPcmFallback"]==true})).await;
        }
        let mut next = cfg.clone();
        crate::hub::hub_zones::zone_dsp::select(&mut next, None)?;
        rt.zone_dsp_replace_checked(zone, cfg, next).await?;
        return Ok(());
    }
    let patch = &e["settings"];
    let mut raw = serde_json::to_value(crate::hub::hub_zones::zone_dsp::processing(&cfg))?;
    for (k, v) in patch.as_object().ok_or(Failure("INVALID_REQUEST"))? {
        raw[k] = v.clone();
    }
    let processing: tae::AudioProcessingSettings = serde_json::from_value(raw)?;
    let mut next = cfg.clone();
    next.processing = Some(processing.clone());
    next.eq_enabled = processing.eq_enabled;
    next.eq_preamp_db = processing.eq_preamp as f32;
    next.crossfeed_enabled = processing.crossfeed_enabled;
    crate::hub::hub_zones::zone_dsp::patch(
        &mut next,
        &crate::hub::hub_zones::ZoneDspPatch {
            dsp_enabled: patch.get("dspEnabled").and_then(Value::as_bool),
            direct_mode: patch.get("directMode").and_then(Value::as_bool),
            eq_enabled: patch.get("eqEnabled").and_then(Value::as_bool),
            eq_preamp_db: patch
                .get("eqPreamp")
                .and_then(Value::as_f64)
                .map(|v| v as f32),
            crossfeed_enabled: patch.get("crossfeedEnabled").and_then(Value::as_bool),
            ..Default::default()
        },
    );
    if let Some(graph) = next.graph.as_mut() {
        for node in &mut graph.nodes {
            match node.node_type {
                tae::types::DspNodeType::Equalizer => {
                    node.enabled = next.eq_enabled;
                    for (key, value) in [
                        ("mode", json!(processing.eq_mode)),
                        ("preampDb", json!(processing.eq_preamp)),
                        ("bands", json!(processing.eq_bands)),
                    ] {
                        node.params.insert(key.into(), value);
                    }
                }
                tae::types::DspNodeType::Crossfeed => {
                    node.enabled = next.crossfeed_enabled;
                    node.params
                        .insert("strength".into(), json!(processing.crossfeed_strength));
                }
                tae::types::DspNodeType::Convolver => {
                    if patch.get("convolverEnabled").is_some() {
                        node.enabled = processing.convolver_enabled;
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(id) = &next.active_scene_id
        && let Some(scene) = next.scenes.iter_mut().find(|s| &s.id == id)
        && let Some(graph) = &next.graph
    {
        scene.graph = graph.clone();
    }
    rt.zone_dsp_replace_checked(zone, cfg, next).await?;
    Ok(())
}
