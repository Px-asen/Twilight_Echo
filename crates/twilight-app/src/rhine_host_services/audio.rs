use super::*;
use twilight_core::tae::{self, DspNode, DspNodeType as Kind, dsp::RackState};

fn factory() -> &'static Value {
    static FACTORY: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    FACTORY.get_or_init(|| {
        serde_json::from_str(include_str!("dsp_factory.json")).expect("source DSP catalog")
    })
}
pub(super) fn scene_state(rt: &TwilightRuntime) -> Result<Value, String> {
    let s = rt.app().settings().snapshot();
    let native = rt.app().playback().native().ok_or("音频引擎不可用")?;
    let (rack, status) = native.dsp.confirmed_rack().map_err(err)?;
    let info = native.engine.playback_info().map_err(err)?;
    let scene = rack
        .scene_id
        .as_ref()
        .and_then(|id| s.dsp_scenes.iter().find(|s| &s.id == id));
    let (effective_graph, requires, applied) =
        tae::dsp::project_scene_graph(&rack.processing, &rack.graph, scene, info.is_dsd);
    let reason = if rack.processing.direct_mode {
        "Direct mode bypasses the DSP graph and output stage"
    } else if !rack.processing.dsp_enabled {
        "DSP master bypass is active"
    } else if requires {
        "DSD Direct requires explicit PCM fallback before DSP can run"
    } else {
        ""
    };
    Ok(
        json!({"scenes":s.dsp_scenes,"pinnedSceneId":s.dsp_pinned_scene_id,"activeSceneId":rack.scene_id,"graph":rack.graph,"effectiveGraph":effective_graph,"effectiveBypassReason":reason,"directMode":rack.processing.direct_mode,"requiresPcmFallback":requires,"dsdPcmFallbackApplied":applied,"status":status}),
    )
}
pub(super) fn dispatch(rt: &TwilightRuntime, method: &str, args: &Value) -> Result<Value, String> {
    let app = rt.app();
    let pb = app.playback();
    if method == "audio.read" {
        let s = app.settings().snapshot();
        let options = pb.output_choices(app.settings()).map_err(err)?;
        return Ok(
            json!({"processing":s.audio_processing,"output":s.audio_output,"device":s.audio_device,"outputs":options.backends.iter().filter(|b|b.available).map(|b|json!({"id":b.id,"label":b.label,"description":"","platform":"win32","supportsExclusive":b.supports_exclusive})).collect::<Vec<_>>(),"devices":options.all_devices}),
        );
    }
    if method == "audio.output" {
        if let Some(output) = args.get("output").and_then(Value::as_str) {
            let backend = serde_json::from_value(json!(output)).map_err(err)?;
            pb.edit_output_parameter(
                app.settings(),
                twilight_core::playback::OutputChange::Backend(backend),
            )
            .map_err(err)?;
        }
        if let Some(device) = args.get("device").and_then(Value::as_str) {
            pb.edit_output(app.settings(), Some(device), None)
                .map_err(err)?;
        }
        return Ok(Value::Null);
    }
    if method == "dsp.read" {
        let mut state = scene_state(rt)?;
        let status = state
            .as_object_mut()
            .unwrap()
            .remove("status")
            .unwrap_or_default();
        return Ok(
            json!({"state":state,"status":status,"catalog":factory()["catalog"],"templates":factory()["templates"]}),
        );
    }
    let native = pb.native().ok_or("音频引擎不可用")?;
    let base = native.dsp.rack_state();
    let mut draft = base.clone();
    if method == "audio.processing" {
        let patch = args["patch"].as_object().ok_or("无效的音频处理参数")?;
        let mut next = value(&base.processing)?;
        let object = next.as_object_mut().unwrap();
        for (k, v) in patch {
            if !object.contains_key(k) {
                return Err(format!("未知的音频处理参数：{k}"));
            }
            object.insert(k.clone(), v.clone());
        }
        draft.processing = serde_json::from_value(next).map_err(err)?;
        mirror_processing(&mut draft, patch);
        app.save_dsp_rack(&base, draft).map_err(err)?;
        return Ok(Value::Null);
    }
    let s = app.settings().snapshot();
    let mut scenes = s.dsp_scenes.clone();
    let mut pin = s.dsp_pinned_scene_id.clone();
    match method {
        "dsp.create" => {
            let template = text(args, "template", 100)?;
            let raw = factory()["scenes"].get(template).ok_or("未知的场景模板")?;
            let mut scene: tae::DspScene = serde_json::from_value(raw.clone()).map_err(err)?;
            scene.id = uuid::Uuid::new_v4().to_string();
            if let Some(name) = args["name"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                scene.name = name.chars().take(120).collect();
            }
            scenes.push(scene);
        }
        "dsp.node" => {
            let id = text(args, "sceneId", 4096)?;
            let scene = scenes
                .iter_mut()
                .find(|s| s.id == id)
                .ok_or("DSP 场景已失效")?;
            edit_node(scene, args)?;
            if base.scene_id.as_deref() == Some(id) {
                draft.graph = scene.graph.clone();
            }
        }
        "dsp.apply" => {
            let id = if args["id"].is_null() {
                None
            } else {
                Some(text(args, "id", 4096)?.to_string())
            };
            pin = id.clone();
            let scene = if let Some(id) = id {
                Some(
                    scenes
                        .iter()
                        .find(|s| s.id == id)
                        .cloned()
                        .ok_or("DSP 场景已失效")?,
                )
            } else {
                let info = native.engine.playback_info().map_err(err)?;
                let config = native.router.committed_config();
                let source = if info.output_info.is_dsd {
                    "dsd"
                } else {
                    "pcm"
                };
                let layout = match info.source_channels {
                    1 => "mono",
                    6 => "5.1",
                    8 => "7.1",
                    _ => "stereo",
                };
                // Resolving automatic selection must not mutate the live pin before its transaction.
                let candidates = scenes.iter().filter(|s| s.is_enabled()).filter(|s| {
                    let rules = s.rules();
                    let list = |xs: &[String], v: &str| {
                        xs.is_empty()
                            || xs
                                .iter()
                                .any(|x| v.to_ascii_lowercase().contains(&x.to_ascii_lowercase()))
                    };
                    list(&rules.device_ids, &config.device_id)
                        && list(&rules.backends, config.output.as_str())
                        && list(&rules.channel_layouts, layout)
                        && list(&rules.source_kinds, source)
                        && rules
                            .min_sample_rate
                            .is_none_or(|x| info.source_sample_rate >= x)
                        && rules
                            .max_sample_rate
                            .is_none_or(|x| info.source_sample_rate <= x)
                });
                candidates.max_by_key(|s| s.priority).cloned()
            };
            if let Some(scene) = scene {
                draft.scene_id = Some(scene.id);
                draft.graph = scene.graph;
            } else {
                draft.scene_id = None;
            }
            if args["confirmDsdPcmFallback"] == true
                && native.engine.playback_info().map_err(err)?.is_dsd
                && let Some(id) = &draft.scene_id
                && let Some(scene) = scenes.iter_mut().find(|s| &s.id == id)
            {
                scene
                    .extra
                    .insert("allowDsdPcmFallback".into(), true.into());
                draft.processing.dsd_output_mode = tae::DsdMode::Pcm;
            }
        }
        _ => return Err("未知音频服务操作".into()),
    }
    app.save_dsp_scene_rack(
        &base,
        draft,
        &s.dsp_scenes,
        scenes,
        s.dsp_pinned_scene_id.as_deref(),
        pin,
    )
    .map_err(err)?;
    let mut state = scene_state(rt)?;
    state.as_object_mut().unwrap().remove("status");
    Ok(state)
}

fn mirror_processing(r: &mut RackState, patch: &serde_json::Map<String, Value>) {
    let p = &r.processing;
    let mirrors = [
        (
            Kind::Equalizer,
            p.eq_enabled,
            json!({"mode":p.eq_mode,"preampDb":p.eq_preamp,"bands":p.eq_bands}),
            vec!["eqEnabled", "eqMode", "eqPreamp", "eqBands"],
        ),
        (
            Kind::Crossfeed,
            p.crossfeed_enabled,
            json!({"algorithm":p.crossfeed_algorithm,"strength":p.crossfeed_strength,"delayMs":p.crossfeed_delay_ms,"cutoffHz":p.crossfeed_cutoff_hz}),
            vec![
                "crossfeedEnabled",
                "crossfeedAlgorithm",
                "crossfeedStrength",
                "crossfeedDelayMs",
                "crossfeedCutoffHz",
            ],
        ),
        (
            Kind::Convolver,
            p.convolver_enabled,
            json!({"impulseResponsePath":p.convolver_ir_path,"wet":p.convolver_wet,"dry":p.convolver_dry,"gainDb":p.convolver_gain_db,"delayMs":p.convolver_delay_ms,"polarityInverted":p.convolver_polarity_inverted}),
            vec![
                "convolverEnabled",
                "convolverIrPath",
                "convolverWet",
                "convolverDry",
                "convolverGainDb",
                "convolverDelayMs",
                "convolverPolarityInverted",
            ],
        ),
        (
            Kind::ReplayGain,
            p.volume_normalization != tae::ReplayGainMode::Off,
            json!({"mode":p.volume_normalization,"preampDb":p.replay_gain_preamp,"fallbackDb":p.replay_gain_fallback,"clip":p.replay_gain_clip,"targetLufs":p.loudnorm_target_lufs,"truePeakCeilingDb":p.loudnorm_true_peak_ceiling_db}),
            vec![
                "volumeNormalization",
                "replayGainPreamp",
                "replayGainFallback",
                "replayGainClip",
                "loudnormTargetLufs",
                "loudnormTruePeakCeilingDb",
            ],
        ),
        (
            Kind::Limiter,
            p.true_peak_limiter_enabled,
            json!({"ceilingDb":p.true_peak_ceiling_db,"attackMs":p.true_peak_attack_ms,"releaseMs":p.true_peak_release_ms,"lookaheadMs":p.true_peak_lookahead_ms}),
            vec![
                "truePeakLimiterEnabled",
                "truePeakCeilingDb",
                "truePeakAttackMs",
                "truePeakReleaseMs",
                "truePeakLookaheadMs",
            ],
        ),
    ];
    for (kind, enabled, params, keys) in mirrors {
        if !keys.iter().any(|k| patch.contains_key(*k)) {
            continue;
        }
        let i = if let Some(i) = r.graph.nodes.iter().position(|n| n.node_type == kind) {
            i
        } else {
            r.graph.nodes.push(DspNode {
                id: uuid::Uuid::new_v4().to_string(),
                node_type: kind,
                enabled,
                bypassed: false,
                label: None,
                params: Default::default(),
                extra: Default::default(),
            });
            r.graph.nodes.len() - 1
        };
        let n = &mut r.graph.nodes[i];
        n.enabled = enabled;
        if enabled {
            n.bypassed = false;
        }
        n.params.extend(params.as_object().unwrap().clone());
    }
    if patch.contains_key("directMode") || patch.contains_key("dspEnabled") {
        r.graph.bypass_all = r.processing.direct_mode || !r.processing.dsp_enabled;
        r.graph.enabled = !r.graph.bypass_all;
    }
    let o = &mut r.graph.output_stage;
    if patch.contains_key("headroomEnabled") {
        o.headroom_enabled = p.headroom_enabled;
    }
    if patch.contains_key("headroomGainDb") {
        o.headroom_gain_db = p.headroom_gain_db;
    }
    if patch.contains_key("outputTargetSampleRate") {
        o.target_sample_rate = if p.output_target_sample_rate > 0 {
            tae::TargetSampleRate::Hz(p.output_target_sample_rate as u32)
        } else {
            tae::TargetSampleRate::Device
        };
    }
    if patch.contains_key("targetSampleRateMode") {
        o.target_sample_rate_mode = p.target_sample_rate_mode;
    }
    if patch.contains_key("resamplerQuality") {
        o.resampler_quality = p.resampler_quality;
    }
    if patch.contains_key("resamplerPhase") {
        o.resampler_phase = p.resampler_phase;
    }
    if patch.contains_key("dither") {
        o.dither = p.dither;
    }
    if patch.contains_key("outputSafetyClamp") {
        o.safety_clamp = p.output_safety_clamp;
    }
}
fn edit_node(scene: &mut tae::DspScene, args: &Value) -> Result<(), String> {
    let action = text(args, "action", 30)?;
    if action == "add" {
        let name = text(args, "type", 100)?;
        let catalog = factory()["catalog"].as_array().unwrap();
        let template = catalog
            .iter()
            .find(|n| n["type"] == name)
            .ok_or("不支持的节点类型")?;
        let kind: Kind = serde_json::from_value(json!(name)).map_err(err)?;
        if matches!(kind, Kind::NativePlugin | Kind::Vst3Plugin) {
            return Err("请在原生 DSP 工作台添加插件节点".into());
        }
        if !kind.allows_multiple() && scene.graph.nodes.iter().any(|n| n.node_type == kind) {
            return Err("该模块已存在".into());
        }
        let mut node: DspNode=serde_json::from_value(json!({"id":uuid::Uuid::new_v4().to_string(),"type":name,"enabled":true,"params":template["params"]})).map_err(err)?;
        normalize_node(&mut node);
        scene.graph.nodes.push(node);
        return Ok(());
    }
    let id = text(args, "nodeId", 4096)?;
    let i = scene
        .graph
        .nodes
        .iter()
        .position(|n| n.id == id)
        .ok_or("DSP 节点已失效")?;
    match action {
        "remove" => {
            scene.graph.nodes.remove(i);
        }
        "move" => {
            let to = args["to"]
                .as_f64()
                .filter(|n| n.is_finite() && *n >= 0. && *n < scene.graph.nodes.len() as f64)
                .ok_or("节点位置超出范围")? as usize;
            let node = scene.graph.nodes.remove(i);
            scene.graph.nodes.insert(to, node);
        }
        "update" => {
            let node = &mut scene.graph.nodes[i];
            if let Some(on) = args["enabled"].as_bool() {
                node.enabled = on;
            }
            if let Some(p) = args["params"].as_object() {
                node.params.extend(p.clone());
            }
            normalize_node(node);
        }
        _ => return Err("无效的 DSP 操作".into()),
    }
    Ok(())
}
fn normalize_node(n: &mut DspNode) {
    let p = &mut n.params;
    if matches!(
        n.node_type,
        Kind::ChannelMatrix | Kind::ChannelStrip | Kind::Convolver
    ) {
        let count = match p.get("layout").and_then(Value::as_str) {
            Some("mono") => 1,
            Some("5.1") => 6,
            Some("7.1") => 8,
            Some("stereo") => 2,
            _ => {
                p.insert("layout".into(), "stereo".into());
                2
            }
        };
        if n.node_type == Kind::ChannelStrip {
            let mut rows = p
                .get("channels")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter(|v| v.is_object())
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            rows.resize_with(
                count,
                || json!({"gainDb":0,"delayMs":0,"polarityInverted":false,"muted":false}),
            );
            p.insert("channels".into(), json!(rows));
        } else {
            let old = p.get("matrix").and_then(Value::as_array);
            let mode = if n.node_type == Kind::ChannelMatrix {
                "matrix"
            } else {
                match p.get("routingMode").and_then(Value::as_str) {
                    Some("monoToMany") => "monoToMany",
                    Some("matrix") => "matrix",
                    Some("diagonal") => "diagonal",
                    _ => match old.map(Vec::len) {
                        Some(n) if n == count => "monoToMany",
                        Some(n) if n == count * count => "matrix",
                        _ => "diagonal",
                    },
                }
            };
            if mode != "diagonal" {
                let length = if mode == "monoToMany" {
                    count
                } else {
                    count * count
                };
                if old.is_none_or(|a| {
                    a.len() != length || a.iter().any(|v| v.as_f64().is_none_or(|n| !n.is_finite()))
                }) {
                    p.insert(
                        "matrix".into(),
                        json!(
                            (0..length)
                                .map(|i| if mode == "monoToMany" || i % (count + 1) == 0 {
                                    1.
                                } else {
                                    0.
                                })
                                .collect::<Vec<_>>()
                        ),
                    );
                }
            }
        }
    } else if n.node_type == Kind::MultibandCompressor {
        let bands = p
            .get("bands")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter(|x| x.is_object())
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let count = bands.len();
        p.insert("bands".into(), json!(bands));
        let source = p
            .get("crossoversHz")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_f64)
                    .filter(|v| v.is_finite())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let mut previous = 20f64;
        let values = (0..count.saturating_sub(1))
            .map(|i| {
                let x = source.get(i).copied().unwrap_or_else(|| {
                    [240., 1800., 6000.]
                        .get(i)
                        .copied()
                        .unwrap_or(previous * 2.)
                });
                previous = (previous + 1.).max(x.min(24_000.));
                previous
            })
            .collect::<Vec<_>>();
        p.insert("crossoversHz".into(), json!(values));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn factory_scenes_and_node_edits_preserve_contract() {
        for template in factory()["templates"].as_array().unwrap() {
            let key = template["id"].as_str().unwrap();
            let _: tae::DspScene =
                serde_json::from_value(factory()["scenes"][key].clone()).unwrap();
        }
        let mut s: tae::DspScene =
            serde_json::from_value(factory()["scenes"]["transparent"].clone()).unwrap();
        edit_node(&mut s, &json!({"action":"add","type":"channelMatrix"})).unwrap();
        assert_eq!(
            s.graph.nodes.last().unwrap().params["matrix"],
            json!([1., 0., 0., 1.])
        );
        assert!(edit_node(&mut s, &json!({"action":"add","type":"channelMatrix"})).is_err());
        assert!(edit_node(&mut s, &json!({"action":"add","type":"vst3Plugin"})).is_err());
    }
    #[test]
    fn processing_patch_preserves_unrelated_graph_nodes() {
        let mut r = RackState {
            scene_id: None,
            processing: Default::default(),
            graph: Default::default(),
        };
        r.graph.nodes.push(
            serde_json::from_value(
                json!({"id":"stereo","type":"stereoField","enabled":true,"params":{"width":0.7}}),
            )
            .unwrap(),
        );
        r.processing.eq_enabled = true;
        r.processing.eq_preamp = -3.;
        mirror_processing(
            &mut r,
            json!({"eqEnabled":true,"eqPreamp":-3}).as_object().unwrap(),
        );
        assert_eq!(r.graph.nodes[0].params["width"], 0.7);
        assert_eq!(r.graph.nodes[1].params["preampDb"], -3.);
    }
}
