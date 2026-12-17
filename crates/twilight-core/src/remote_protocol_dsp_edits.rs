use super::*;
use tae::types::DspNodeType;

pub(super) fn entry_for_node<'a>(
    catalog: &'a [tae::Vst3PluginEntry],
    node: &tae::types::DspNode,
) -> Option<&'a tae::Vst3PluginEntry> {
    let reference = node.extra.get("vst3");
    let class = reference
        .and_then(|v| v["classId"].as_str())
        .or_else(|| node.params.get("vst3ClassId").and_then(Value::as_str))?;
    let public = reference.and_then(|v| v["catalogId"].as_str());
    let module = node.params.get("vst3ModulePath").and_then(Value::as_str);
    let mut matching = catalog.iter().filter(|e| {
        e.class_id == class
            && match public {
                Some(id) => catalog_id(e) == id,
                None => module.is_none_or(|path| e.module_path == PathBuf::from(path)),
            }
    });
    let first = matching.next()?;
    matching.next().is_none().then_some(first)
}

pub(super) fn parameters(
    rt: &TwilightRuntime,
    revision: u64,
    cfg: &ZoneDspConfig,
    p: &Value,
) -> Result<Value> {
    let scene = string(p, "sceneId", 160)?;
    let node_id = string(p, "nodeId", 160)?;
    let node = cfg
        .scenes
        .iter()
        .find(|s| s.id == scene)
        .and_then(|s| {
            s.graph
                .nodes
                .iter()
                .find(|n| n.id == node_id && n.node_type == DspNodeType::Vst3Plugin)
        })
        .ok_or(Failure("NOT_FOUND"))?;
    let catalog = rt.app.playback().vst3_entries();
    let entry = entry_for_node(&catalog, node)
        .filter(|e| !e.quarantined)
        .ok_or(Failure("NOT_FOUND"))?;
    let offset = p.get("offset").map(uint).transpose()?.unwrap_or(0) as usize;
    let items=entry.parameters.iter().skip(offset).take(100).map(|v|{
        let n=node.params.get("parameters").and_then(|m|m.get(v.id.to_string())).and_then(Value::as_f64);
        let saved=node.extra.get("vst3").is_some_and(|r|r["stateAssetId"].is_string());
        json!({"id":v.id,"title":v.title,"shortTitle":v.short_title,"units":v.units,"defaultNormalizedValue":v.default_normalized_value,"stepCount":v.step_count,
            "flags":u32::from(v.is_automatable)|(if v.is_read_only{2}else{0})|(if v.is_bypass{8}else{0}),"value":n.or_else(||(!saved).then_some(v.default_normalized_value)),"overridden":n.is_some()})
    }).collect::<Vec<_>>();
    Ok(
        json!({"revision":revision,"sceneId":scene,"nodeId":node_id,"name":entry.name,"total":entry.parameters.len(),"offset":offset,"items":items}),
    )
}

pub(super) async fn edit(
    rt: &TwilightRuntime,
    state: &mut State,
    zone: &str,
    cfg: ZoneDspConfig,
    assets: &[DspAssetRecord],
    e: &Value,
) -> Result<()> {
    let kind = string(e, "kind", 32)?;
    if state.scanning {
        return Err(Failure("BUSY"));
    }
    match kind {
        "removeAsset" => {
            only(e, &["kind", "id"])?;
            let a = find_asset(assets, string(e, "id", 160)?).ok_or(Failure("NOT_FOUND"))?;
            return remove_asset(rt, zone, &a.id, &cfg);
        }
        "vst3Enabled" => {
            only(e, &["kind", "enabled"])?;
            let enabled = boolean(&e["enabled"])?;
            let native = rt.app.playback().native().ok_or(Failure("NOT_FOUND"))?;
            native.vst3.set_enabled_checked(enabled).map_err(fail)?;
            rt.app.playback().set_vst3_enabled(enabled);
            return Ok(());
        }
        "scan" | "clearQuarantine" => {
            only(
                e,
                if kind == "scan" {
                    &["kind"]
                } else {
                    &["kind", "id"]
                },
            )?;
            if kind == "clearQuarantine" {
                let id = string(e, "id", 160)?;
                let catalog = rt.app.playback().vst3_entries();
                let entry = catalog
                    .iter()
                    .find(|e| catalog_id(e) == id)
                    .ok_or(Failure("NOT_FOUND"))?;
                rt.app.playback().unquarantine_vst3(&entry.class_id);
                rt.app
                    .playback()
                    .unquarantine_vst3(&entry.module_path.to_string_lossy());
                if !entry.sha256.is_empty() {
                    rt.app.playback().unquarantine_vst3(&entry.sha256);
                }
            }
            state.scanning = true;
            state.scan_failed = false;
            let copy = rt.weak.upgrade().ok_or(Failure("FAILED"))?;
            tokio::spawn(async move {
                let playback = copy.app.playback().clone();
                let result =
                    tokio::task::spawn_blocking(move || playback.scan_vst3_plugins()).await;
                let mut state = copy.remote_dsp.lock().await;
                state.scanning = false;
                state.scan_failed = !matches!(result, Ok(Ok(_)));
            });
            return Ok(());
        }
        _ => {}
    }
    // Archive/asset reads, native format checks and graph construction are
    // synchronous. Keep them off the TLS reactor's nested poll stack.
    let runtime = rt.weak.upgrade().ok_or(Failure("FAILED"))?;
    let draft = cfg.clone();
    let zone_owned = zone.to_owned();
    let assets = assets.to_vec();
    let edit = e.clone();
    let next =
        tokio::task::spawn_blocking(move || prepare(&runtime, &zone_owned, draft, &assets, &edit))
            .await
            .map_err(fail)??;
    rt.zone_dsp_replace_checked(zone, cfg, next).await?;
    Ok(())
}

fn prepare(
    rt: &TwilightRuntime,
    zone: &str,
    mut next: ZoneDspConfig,
    assets: &[DspAssetRecord],
    e: &Value,
) -> Result<ZoneDspConfig> {
    let kind = string(e, "kind", 32)?;
    if kind == "createScene" {
        only(e, &["kind", "name"])?;
        let name = string(e, "name", 80)?;
        if next.scenes.len() >= 64 {
            return Err(Failure("INVALID_REQUEST"));
        }
        next.scenes.push(serde_json::from_value(json!({"id":format!("managed-{}",uuid::Uuid::new_v4()),"name":name.trim(),"enabled":false,"priority":0,"rules":{},"graph":{"version":1,"enabled":true,"nodes":[{"id":"meter","type":"meter","enabled":true,"params":{}}]}}))?);
    } else {
        let id = string(e, "sceneId", 160)?;
        let index = next
            .scenes
            .iter()
            .position(|s| s.id == id)
            .ok_or(Failure("NOT_FOUND"))?;
        if id == "default" && kind != "parameter" {
            return Err(Failure("INVALID_REQUEST"));
        }
        match kind {
            "removeScene" => {
                only(e, &["kind", "sceneId"])?;
                next.scenes.remove(index);
                if next.pinned_scene_id.as_deref() == Some(id) {
                    next.pinned_scene_id = None;
                }
                if next.active_scene_id.as_deref() == Some(id) {
                    next.active_scene_id = None;
                    next.graph = None;
                }
            }
            "applyScene" => {
                only(e, &["kind", "sceneId", "confirmDsdPcmFallback"])?;
                let confirm = boolean(&e["confirmDsdPcmFallback"])?;
                next.scenes[index].set_enabled(true);
                let mut processing = crate::hub::hub_zones::zone_dsp::processing(&next);
                let needs_pcm = zone == "local"
                    && rt.app.playback().native_playback_info()?.is_some_and(|info| {
                        tae::dsp::needs_dsd_pcm_fallback(&info, processing.dsd_output_mode)
                    });
                if needs_pcm && !confirm {
                    return Err(Failure("INVALID_REQUEST"));
                }
                next.scenes[index]
                    .extra
                    .insert("allowDsdPcmFallback".into(), confirm.into());
                next.pinned_scene_id = Some(id.into());
                next.active_scene_id = Some(id.into());
                next.dsp_enabled = true;
                next.direct_mode = false;
                if needs_pcm {
                    processing.dsd_output_mode = tae::DsdMode::Pcm;
                }
                processing.dsp_enabled = true;
                processing.direct_mode = false;
                if next.scenes[index]
                    .graph
                    .nodes
                    .iter()
                    .any(|n| n.node_type == DspNodeType::Convolver && n.enabled)
                {
                    processing.convolver_enabled = true;
                }
                if next.scenes[index]
                    .graph
                    .nodes
                    .iter()
                    .any(|n| n.node_type == DspNodeType::Equalizer && n.enabled)
                {
                    processing.eq_enabled = true;
                    next.eq_enabled = true;
                }
                next.processing = Some(processing);
            }
            "removeNode" => {
                only(e, &["kind", "sceneId", "nodeId"])?;
                let node = string(e, "nodeId", 160)?;
                if !next.scenes[index].graph.nodes.iter().any(|n| n.id == node) {
                    return Err(Failure("NOT_FOUND"));
                }
                next.scenes[index].graph.nodes.retain(|n| n.id != node);
            }
            "parameter" => {
                only(e, &["kind", "sceneId", "nodeId", "parameterId", "value"])?;
                let id = uint(&e["parameterId"])?;
                if id > u32::MAX as u64 {
                    return Err(Failure("INVALID_REQUEST"));
                }
                let node = next.scenes[index]
                    .graph
                    .nodes
                    .iter_mut()
                    .find(|n| {
                        n.id == e["nodeId"].as_str().unwrap_or("")
                            && n.node_type == DspNodeType::Vst3Plugin
                    })
                    .ok_or(Failure("NOT_FOUND"))?;
                let catalog = rt.app.playback().vst3_entries();
                let entry = entry_for_node(&catalog, node)
                    .filter(|e| !e.quarantined)
                    .ok_or(Failure("NOT_FOUND"))?;
                let parameter = entry
                    .parameters
                    .iter()
                    .find(|v| v.id == id as u32 && !v.is_read_only)
                    .ok_or(Failure("INVALID_REQUEST"))?;
                let params = node
                    .params
                    .entry("parameters")
                    .or_insert_with(|| json!({}))
                    .as_object_mut()
                    .ok_or(Failure("INVALID_REQUEST"))?;
                if e["value"].is_null() {
                    params.remove(&id.to_string());
                } else {
                    let value = e["value"]
                        .as_f64()
                        .filter(|v| v.is_finite() && (0.0..=1.0).contains(v))
                        .ok_or(Failure("INVALID_REQUEST"))?;
                    let value = if parameter.step_count > 0 {
                        (value * parameter.step_count as f64).round() / parameter.step_count as f64
                    } else {
                        value
                    };
                    params.insert(id.to_string(), json!(value));
                }
            }
            "bindImpulse" | "bindCorrection" | "addVst3" => {
                let node = if kind == "addVst3" {
                    only(e, &["kind", "sceneId", "catalogId", "stateAssetId"])?;
                    let cid = string(e, "catalogId", 160)?;
                    let catalog = rt.app.playback().vst3_entries();
                    let entry = catalog
                        .iter()
                        .find(|x| catalog_id(x) == cid && !x.quarantined)
                        .ok_or(Failure("NOT_FOUND"))?;
                    let mut reference = json!({"catalogId":cid,"classId":entry.class_id});
                    let mut params = json!({"parameters":{},"vst3ModulePath":entry.module_path,"vst3ClassId":entry.class_id});
                    if !e["stateAssetId"].is_null() {
                        let aid = string(e, "stateAssetId", 160)?;
                        let a = find_asset(assets, aid)
                            .filter(|a| {
                                matches!(a.kind, DspAssetKind::Vst3Preset | DspAssetKind::Vst3State)
                            })
                            .ok_or(Failure("NOT_FOUND"))?;
                        reference["stateAssetId"] = json!(a.id);
                        params["vst3StatePath"] = json!(a.path);
                        params["vst3StateAssetId"] = json!(a.id);
                    }
                    json!({"id":format!("vst3-{}",uuid::Uuid::new_v4()),"type":"vst3Plugin","enabled":true,"vst3":reference,"params":params})
                } else {
                    only(e, &["kind", "sceneId", "assetId"])?;
                    let aid = string(e, "assetId", 160)?;
                    let expected = if kind == "bindImpulse" {
                        DspAssetKind::ImpulseResponse
                    } else {
                        DspAssetKind::CorrectionProfile
                    };
                    let a = find_asset(assets, aid)
                        .filter(|a| a.kind == expected)
                        .ok_or(Failure("NOT_FOUND"))?;
                    let aid = &a.id;
                    if kind == "bindImpulse" {
                        json!({"id":format!("ir-{}",uuid::Uuid::new_v4()),"type":"convolver","enabled":true,"params":{"impulseResponseAssetId":aid,"wet":1,"dry":0,"gainDb":0,"routingMode":"diagonal","layout":"stereo","matrix":[]}})
                    } else {
                        let profile = tae::parse_correction_profile_text(
                            &std::fs::read_to_string(&a.path).map_err(fail)?,
                        )
                        .map_err(fail)?;
                        json!({"id":format!("eq-{}",uuid::Uuid::new_v4()),"type":"equalizer","enabled":true,"params":{"correctionAssetId":aid,"mode":"parametric","preampDb":profile.preamp_db,"bands":profile.bands}})
                    }
                };
                let node: tae::types::DspNode = serde_json::from_value(node)?;
                let nodes = &mut next.scenes[index].graph.nodes;
                if node.node_type != DspNodeType::Vst3Plugin {
                    nodes.retain(|n| n.node_type != node.node_type);
                }
                if nodes.len() >= 64 {
                    return Err(Failure("INVALID_REQUEST"));
                }
                let tail = nodes
                    .iter()
                    .position(|n| {
                        n.node_type == DspNodeType::LoudnessMeter
                            || (n.node_type == DspNodeType::NativePlugin
                                && n.extra.get("pluginAbiVersion") == Some(&json!(1)))
                    })
                    .unwrap_or(nodes.len());
                nodes.insert(tail, node);
            }
            _ => return Err(Failure("INVALID_REQUEST")),
        }
    }
    if let Some(active) = next.active_scene_id.clone() {
        let pinned = next.pinned_scene_id.clone();
        crate::hub::hub_zones::zone_dsp::select(&mut next, Some(&active))?;
        next.pinned_scene_id = pinned;
    }
    Ok(next)
}
