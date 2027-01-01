//! The rack edits a complete engine snapshot; visual rows never become replacement DSP graphs.
use super::*;
use twilight_core::tae::{
    dsp::RackState,
    types::{DspGraphConfig, DspGraphStatus, DspNode, DspNodeType},
};
use twilight_ui::workspaces::dsp_workspace::{DSP_NODE_CATALOG, EqFilterType};

pub(super) struct Draft {
    pub(super) base: RackState,
    pub(super) next: RackState,
    pub(super) ack: DspGraphStatus,
}
impl Draft {
    pub(super) fn dirty(&self) -> bool {
        self.base != self.next
    }
}
pub(super) fn projected_band(b: &TaeEqBand) -> EqBandModel {
    EqBandModel {
        channel_mask: b.channel_mask,
        frequency: b.frequency,
        gain: b.gain,
        q: b.q,
        filter_type: EqFilterType::from_str_id(&b.filter_type).unwrap_or(EqFilterType::Peak),
        enabled: b.enabled,
    }
}
fn project(d: &Draft, m: &mut DspWorkspaceModel) {
    let p = &d.next.processing;
    m.direct_mode = p.direct_mode;
    m.dsp_enabled = p.dsp_enabled;
    m.clip_guard = p.clip_guard;
    let output = &d.next.graph.output_stage;
    let out = &mut m.output_stage;
    if let twilight_core::tae::TargetSampleRate::Hz(hz) = output.target_sample_rate {
        out.fixed_sample_rate_hz = hz;
    }
    out.target_rate_mode =
        serde_json::from_value(serde_json::json!(output.target_sample_rate_mode))
            .expect("target rate mode");
    out.resampler_quality = serde_json::from_value(serde_json::json!(output.resampler_quality))
        .expect("resampler quality");
    out.resampler_phase =
        serde_json::from_value(serde_json::json!(output.resampler_phase)).expect("resample filter");
    out.dither = serde_json::from_value(serde_json::json!(output.dither)).expect("dither mode");
    out.headroom_enabled = output.headroom_enabled;
    out.headroom_gain_db = output.headroom_gain_db;
    out.safety_clamp = output.safety_clamp;
    let eq = d
        .next
        .graph
        .nodes
        .iter()
        .find(|n| n.node_type == DspNodeType::Equalizer);
    m.eq_enabled = eq.is_some_and(|n| n.enabled && !n.bypassed);
    let params = eq.map(|n| &n.params);
    let mode = params
        .and_then(|v| v.get("mode"))
        .and_then(|v| v.as_str())
        .unwrap_or(&p.eq_mode);
    m.eq_mode = if mode == "parametric" {
        EqMode::Parametric
    } else {
        EqMode::Graphic
    };
    m.eq_preamp_db = params
        .and_then(|v| v.get("preampDb"))
        .and_then(|v| v.as_f64())
        .unwrap_or(p.eq_preamp);
    m.eq_bands = params
        .and_then(|v| v.get("bands"))
        .and_then(|v| serde_json::from_value::<Vec<TaeEqBand>>(v.clone()).ok())
        .unwrap_or_else(|| p.eq_bands.clone())
        .iter()
        .map(projected_band)
        .collect();
    let prev_open_ids: Vec<String> = m
        .nodes
        .iter()
        .filter(|n| n.vst3_editor_open)
        .map(|n| n.id.clone())
        .collect();
    m.nodes = d
        .next
        .graph
        .nodes
        .iter()
        .map(|n| {
            let kind = DSP_NODE_CATALOG
                .iter()
                .find(|v| v.id == n.node_type.as_str())
                .expect("all native node types have a UI descriptor")
                .kind;
            let mut v = DspNodeView::new(n.id.clone(), kind);
            v.params = n.params.clone();
            v.enabled = n.enabled;
            v.bypassed = n.bypassed;
            if let Some(s) = d.ack.nodes.iter().find(|s| s.id == n.id) {
                v.active = s.active;
                v.bypass_reason = s.bypass_reason.clone();
                v.latency_frames = s.latency_frames as u32;
            } else {
                v.active = false;
            }
            let number =
                |key: &str, def: f64| n.params.get(key).and_then(|v| v.as_f64()).unwrap_or(def);
            v.convolver.wet = number("wet", 1.);
            v.convolver.dry = number("dry", 0.);
            v.convolver.gain_db = number("gainDb", 0.);
            v.convolver.delay_ms = number("delayMs", 0.);
            v.convolver.polarity_inverted = n
                .params
                .get("polarityInverted")
                .and_then(|val| val.as_bool())
                .unwrap_or(false);
            v.convolver.partition_size = n
                .params
                .get("partitionSize")
                .and_then(|val| val.as_u64())
                .unwrap_or(1024) as u32;
            v.convolver.routing_mode = match n
                .params
                .get("routingMode")
                .and_then(|val| val.as_str())
                .unwrap_or("diagonal")
            {
                "monoToMany" => twilight_ui::workspaces::ConvolverRoutingMode::MonoToMany,
                "matrix" => twilight_ui::workspaces::ConvolverRoutingMode::Matrix,
                _ => twilight_ui::workspaces::ConvolverRoutingMode::Diagonal,
            };
            v.convolver.layout = n
                .params
                .get("layout")
                .and_then(|val| val.as_str())
                .unwrap_or("stereo")
                .into();
            if let Some(mat) = n.params.get("matrix").and_then(|val| val.as_array()) {
                let parsed: Vec<Vec<f64>> = mat
                    .iter()
                    .filter_map(|row| {
                        row.as_array()
                            .map(|r| r.iter().filter_map(|x| x.as_f64()).collect())
                    })
                    .collect();
                if !parsed.is_empty() {
                    v.convolver.matrix = parsed;
                }
            }
            v.convolver.impulse_asset_id = n
                .params
                .get("impulseResponseAssetId")
                .or_else(|| n.params.get("impulseAssetId"))
                .and_then(|val| val.as_str())
                .unwrap_or("")
                .into();
            v.convolver.impulse_path = n
                .params
                .get("impulseResponsePath")
                .and_then(|val| val.as_str())
                .unwrap_or("")
                .into();
            v.stereo_field.width = number("width", 1.);
            v.stereo_field.balance = number("balance", 0.);
            v.stereo_field.mid_gain_db = number("midGainDb", 0.);
            v.stereo_field.side_gain_db = number("sideGainDb", 0.);

            let vst3_obj = n.extra.get("vst3").and_then(|x| x.as_object());
            v.vst3_catalog_id = n
                .params
                .get("vst3CatalogId")
                .or_else(|| n.params.get("vst3ClassId"))
                .or_else(|| n.params.get("catalogId"))
                .or_else(|| n.params.get("classId"))
                .and_then(|x| x.as_str())
                .or_else(|| vst3_obj.and_then(|o| o.get("catalogId")).and_then(|x| x.as_str()))
                .or_else(|| vst3_obj.and_then(|o| o.get("classId")).and_then(|x| x.as_str()))
                .map(str::to_owned);
            v.vst3_state_asset_id = n
                .params
                .get("vst3StateAssetId")
                .or_else(|| n.params.get("stateAssetId"))
                .and_then(|x| x.as_str())
                .map(str::to_owned);
            let extra_has_editor = vst3_obj
                .and_then(|o| o.get("hasEditor").or_else(|| o.get("has_editor")))
                .and_then(|x| x.as_bool())
                .unwrap_or(false);
            let catalog_has_editor = v.vst3_catalog_id.as_deref().is_some_and(|cid| {
                m.vst3_catalog
                    .iter()
                    .any(|e| e.catalog_id == cid && e.has_editor)
            });
            v.vst3_has_editor = extra_has_editor || catalog_has_editor;
            v.vst3_editor_open = prev_open_ids.iter().any(|id| id == &v.id);
            if let Some(raw_params) = vst3_obj
                .and_then(|o| o.get("parameters"))
                .and_then(|x| x.as_array())
            {
                let param_values = n.params.get("parameters").and_then(|x| x.as_object());
                v.vst3_params = raw_params
                    .iter()
                    .filter_map(|item| {
                        let id = item.get("id")?.as_u64()? as u32;
                        let name = item
                            .get("title")
                            .and_then(|x| x.as_str())
                            .unwrap_or("Param")
                            .to_string();
                        let unit = item
                            .get("units")
                            .or_else(|| item.get("unit"))
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .to_string();
                        let default_val = item
                            .get("defaultNormalizedValue")
                            .and_then(|x| x.as_f64())
                            .unwrap_or(0.0);
                        let norm = param_values
                            .and_then(|pv| pv.get(&id.to_string()))
                            .and_then(|x| x.as_f64())
                            .unwrap_or(default_val);
                        Some(twilight_ui::workspaces::Vst3ParameterView {
                            id,
                            name,
                            unit,
                            normalized_value: norm,
                            default_normalized_value: default_val,
                            step_count: item
                                .get("stepCount")
                                .and_then(|x| x.as_u64())
                                .unwrap_or(0) as u32,
                            read_only: item
                                .get("isReadOnly")
                                .and_then(|x| x.as_bool())
                                .unwrap_or(false),
                            hidden: false,
                        })
                    })
                    .collect();
            }
            v
        })
        .collect();
    if !m
        .nodes
        .iter()
        .any(|n| Some(&n.id) == m.selected_node_id.as_ref())
    {
        m.selected_node_id = m.nodes.first().map(|n| n.id.clone());
    }
    m.dirty = d.dirty();
    m.ack_revision = Some(d.ack.revision);
}
/// Factory parameters from nodeCatalog + normalizeNodeEditorParams (dspNodeParams.ts).
pub(super) fn node_factory_params(t: DspNodeType) -> serde_json::Map<String, serde_json::Value> {
    static CATALOG: std::sync::OnceLock<
        std::collections::BTreeMap<String, serde_json::Map<String, serde_json::Value>>,
    > = std::sync::OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("dsp_node_defaults.json")).expect("built-in DSP defaults")
    })[t.as_str()]
    .clone()
}

fn factory_params(t: DspNodeType) -> serde_json::Map<String, serde_json::Value> {
    node_factory_params(t)
}

pub(super) fn edit(
    state: &mut RackState,
    m: &DspWorkspaceModel,
    e: AppEvent,
) -> Result<Option<String>, String> {
    let p = &mut state.processing;
    let g = &mut state.graph;
    let locate = |id: &str| {
        g.nodes
            .iter()
            .position(|n| n.id == id)
            .ok_or("处理器已不在当前草稿中")
    };
    match e {
        AppEvent::DspToggleEnabled(on) => {
            p.dsp_enabled = on;
            p.direct_mode = !on;
            g.enabled = on;
            g.bypass_all = !on;
        }
        AppEvent::DspAddNode(kind) => {
            let t: DspNodeType = serde_json::from_value(serde_json::to_value(kind).unwrap())
                .map_err(|e| e.to_string())?;
            if !t.allows_multiple() && g.nodes.iter().any(|n| n.node_type == t) {
                return Err("信号链中已有此处理器".into());
            }
            let mut serial = 1;
            let id = loop {
                let id = format!("{}-{serial}", t.as_str());
                if !g.nodes.iter().any(|n| n.id == id) {
                    break id;
                }
                serial += 1;
            };
            let index = g
                .nodes
                .iter()
                .position(|n| {
                    n.node_type == DspNodeType::NativePlugin
                        && n.extra.get("pluginAbiVersion").and_then(|v| v.as_u64()) == Some(1)
                })
                .unwrap_or(g.nodes.len());
            g.nodes.insert(
                index,
                DspNode {
                    id: id.clone(),
                    node_type: t,
                    enabled: t == DspNodeType::LoudnessMeter,
                    bypassed: false,
                    params: factory_params(t),
                    label: None,
                    extra: Default::default(),
                },
            );
            return Ok(Some(id));
        }
        AppEvent::DspToggleNode(id, on) => {
            let i = locate(&id)?;
            g.nodes[i].enabled = on;
            if g.nodes[i].node_type == DspNodeType::Equalizer {
                p.eq_enabled = on;
            }
        }
        AppEvent::DspRemoveNode(id) => {
            let i = locate(&id)?;
            if g.nodes.remove(i).node_type == DspNodeType::Equalizer {
                p.eq_enabled = false;
            }
        }
        AppEvent::DspMoveNode(from, to) => {
            if from >= g.nodes.len() || to >= g.nodes.len() {
                return Err("节点顺序已变化".into());
            }
            if [from, to].into_iter().any(|i| {
                g.nodes[i].node_type == DspNodeType::NativePlugin
                    && g.nodes[i]
                        .extra
                        .get("pluginAbiVersion")
                        .and_then(|v| v.as_u64())
                        == Some(1)
            }) {
                return Err("此 ABI v1 插件固定在信号链末端".into());
            }
            let n = g.nodes.remove(from);
            g.nodes.insert(to, n);
        }
        AppEvent::DspParams(id, changes) => {
            let i = locate(&id)?;
            let node = &mut g.nodes[i];
            let node_type = node.node_type;
            let _ = m;
            for (k, v) in changes {
                if !v.is_finite() {
                    return Err("参数数值无效".into());
                }
                let changed = node
                    .params
                    .get(&k)
                    .and_then(|cur| cur.as_f64())
                    .is_none_or(|cur| (cur - v).abs() > f64::EPSILON);
                if changed {
                    node.params.insert(k.clone(), v.into());
                }
                if node_type == DspNodeType::Equalizer && k == "preampDb" {
                    p.eq_preamp = v.clamp(-24., 24.);
                } else if node_type == DspNodeType::Crossfeed && k == "strength" {
                    p.crossfeed_strength = v.clamp(0., 1.);
                } else if node_type == DspNodeType::Convolver && k == "wet" {
                    p.convolver_wet = v.clamp(0., 1.);
                }
            }
        }
        AppEvent::DspToggleEq(true) => {
            state.enable_equalizer();
        }
        AppEvent::DspToggleEq(false) => {
            p.eq_enabled = false;
            if let Some(n) = g
                .nodes
                .iter_mut()
                .find(|n| n.node_type == DspNodeType::Equalizer)
            {
                n.enabled = false;
            }
        }
        AppEvent::DspSetEqMode(mode) => {
            p.eq_mode = match mode {
                EqMode::Graphic => "graphic",
                EqMode::Parametric => "parametric",
            }
            .into();
            if let Some(n) = g
                .nodes
                .iter_mut()
                .find(|n| n.node_type == DspNodeType::Equalizer)
            {
                n.params.insert("mode".into(), p.eq_mode.clone().into());
            }
        }
        AppEvent::DspSetEqPreamp(v) => {
            p.eq_preamp = v.clamp(-24., 24.);
            if let Some(n) = g
                .nodes
                .iter_mut()
                .find(|n| n.node_type == DspNodeType::Equalizer)
            {
                n.params.insert("preampDb".into(), p.eq_preamp.into());
            }
        }
        AppEvent::DspUpdateEqBand(i, b) => {
            let nj = g
                .nodes
                .iter()
                .position(|n| n.node_type == DspNodeType::Equalizer);
            let old = m.eq_bands.get(i).ok_or("均衡器频段已变化")?;
            let mut values = if let Some(raw) = nj.and_then(|j| g.nodes[j].params.get("bands")) {
                raw.as_array().cloned().ok_or("无法解析均衡器频段")?
            } else {
                p.eq_bands
                    .iter()
                    .map(|x| serde_json::to_value(x).expect("EQ band"))
                    .collect()
            };
            let entry = values
                .get_mut(i)
                .and_then(|v| v.as_object_mut())
                .ok_or("均衡器频段已变化")?;
            if b.frequency != old.frequency {
                entry.insert("frequency".into(), b.frequency.into());
            }
            if b.gain != old.gain {
                entry.remove("gainDb");
                entry.insert("gain".into(), b.gain.into());
            }
            if b.q != old.q {
                entry.insert("q".into(), b.q.into());
            }
            if b.filter_type != old.filter_type {
                entry.insert("filterType".into(), b.filter_type.as_str().into());
            }
            if b.enabled != old.enabled {
                entry.insert("enabled".into(), b.enabled.into());
            }
            let value = serde_json::Value::Array(values);
            p.eq_bands = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
            if let Some(j) = nj {
                g.nodes[j].params.insert("bands".into(), value);
            }
        }
        AppEvent::DspApplyPreset(id) => {
            let preset = m
                .eq_presets
                .iter()
                .find(|v| v.id == id || v.id.strip_prefix("builtin:") == Some(id.as_str()))
                .ok_or("该预设不可用")?;
            p.eq_bands = preset
                .bands
                .iter()
                .map(|b| TaeEqBand {
                    frequency: b.frequency,
                    gain: b.gain,
                    q: b.q,
                    enabled: b.enabled,
                    filter_type: b.filter_type.as_str().into(),
                    channel_mask: b.channel_mask,
                })
                .collect();
            p.eq_mode = if preset.mode == EqMode::Parametric { "parametric" } else { "graphic" }.into();
            p.eq_preamp = preset.preamp_db;
            state.apply_equalizer_curve(None);
        }
        _ => return Err("未知 DSP 操作".into()),
    }
    Ok(None)
}
pub(super) fn project_scenes_from_settings(
    settings: &twilight_core::settings::AppSettings,
    m: &mut DspWorkspaceModel,
) {
    use twilight_ui::workspaces::{DspSceneRuleSummary, DspSceneSummary};
    super::eq_library_controller::project_library(settings,m);
    m.pinned_scene_id = settings.dsp_pinned_scene_id.clone();
    m.scenes = settings
        .dsp_scenes
        .iter()
        .map(|scene| {
            let r = scene.rules();
            DspSceneSummary {
                id: scene.id.clone(),
                name: scene.name.clone(),
                priority: scene.priority,
                enabled: scene.is_enabled(),
                pinned: Some(&scene.id) == settings.dsp_pinned_scene_id.as_ref(),
                rules: DspSceneRuleSummary {
                    device_match: r.device_ids.first().cloned().or_else(|| scene.device_match.clone()),
                    device_ids: if r.device_ids.is_empty() {
                        scene.device_match.iter().cloned().collect()
                    } else {
                        r.device_ids.clone()
                    },
                    backend_match: r.backends.first().cloned(),
                    backends: r.backends.clone(),
                    layout_match: r.channel_layouts.first().cloned(),
                    channel_layouts: r.channel_layouts.clone(),
                    source_kind: r.source_kinds.first().cloned(),
                    source_kinds: r.source_kinds.clone(),
                    min_sample_rate_hz: r.min_sample_rate,
                    max_sample_rate_hz: r.max_sample_rate,
                },
            }
        })
        .collect();
}

impl TwilightDesktopApp {
    pub(super) fn refresh_dsp_library_projection(&self) {
        self.project_dsp_library(None);
    }

    fn project_dsp_library(&self, confirmed_graph: Option<&DspGraphConfig>) {
        let Some(rt) = &self.runtime else {
            return;
        };
        let settings = rt.app().settings().snapshot();
        let pb = rt.app().playback();
        let raw_assets = pb.dsp_assets_list();
        let vst3_entries = pb.vst3_entries();
        let scan_roots = pb.vst3_scan_roots();
        let native = pb.native();
        let live_graph = if confirmed_graph.is_none() {
            native.map(|s| s.dsp.graph())
        } else {
            None
        };
        let active_graph = confirmed_graph.or(live_graph.as_ref());

        if let Ok(mut g) = self.shared.lock() {
            let m = &mut g.dsp_workspace;
            project_scenes_from_settings(&settings, m);
            m.vst3_enabled = pb.vst3_enabled();
            m.vst3_scan_roots = scan_roots
                .into_iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            m.assets = raw_assets
                .into_iter()
                .map(|a| {
                    let kind_str = match a.kind {
                        twilight_core::tae::DspAssetKind::ImpulseResponse => "convolverIr",
                        twilight_core::tae::DspAssetKind::CorrectionProfile => "correctionProfile",
                        twilight_core::tae::DspAssetKind::Vst3Preset => "vst3Preset",
                        twilight_core::tae::DspAssetKind::Vst3State => "vst3State",
                        twilight_core::tae::DspAssetKind::Profile => "profile",
                    };
                    let mut refs = 0usize;
                    let check_graph = |graph: &twilight_core::tae::types::DspGraphConfig| -> usize {
                        graph
                            .nodes
                            .iter()
                            .filter(|n| {
                                n.params.get("impulseResponseAssetId").and_then(|v| v.as_str()) == Some(a.id.as_str())
                                    || n.params.get("impulseAssetId").and_then(|v| v.as_str()) == Some(a.id.as_str())
                                    || n.params.get("vst3StateAssetId").and_then(|v| v.as_str()) == Some(a.id.as_str())
                                    || n.params.get("stateAssetId").and_then(|v| v.as_str()) == Some(a.id.as_str())
                                    || n.params.get("correctionAssetId").and_then(|v| v.as_str()) == Some(a.id.as_str())
                                    || n.params.get("opraAssetId").and_then(|v| v.as_str()) == Some(a.id.as_str())
                            })
                            .count()
                    };
                    for sc in &settings.dsp_scenes {
                        refs += check_graph(&sc.graph);
                    }
                    if let Some(ag) = active_graph {
                        refs += check_graph(ag);
                    }
                    twilight_ui::workspaces::dsp_workspace::DspAssetSummary {
                        id: a.id,
                        kind: kind_str.into(),
                        name: a.name,
                        file_name: a.file_name,
                        stored_path: a.path.to_string_lossy().into_owned(),
                        source_path: String::new(),
                        sha256: a.sha256,
                        bytes: a.byte_size,
                        ref_count: refs,
                    }
                })
                .collect();
            m.vst3_catalog = vst3_entries
                .into_iter()
                .map(|e| {
                    let enabled = native.is_none_or(|n| n.vst3.is_plugin_enabled(&e.class_id, &e.sha256));
                    let status = if e.quarantined {
                        "quarantined".into()
                    } else if !enabled {
                        "disabled".into()
                    } else {
                        "ready".into()
                    };
                    twilight_ui::workspaces::Vst3PluginSlotSummary {
                        catalog_id: e.class_id,
                        name: e.name,
                        vendor: e.vendor,
                        status,
                        path: e.module_path.to_string_lossy().into_owned(),
                        enabled,
                        quarantined: e.quarantined,
                        has_editor: e.has_editor,
                    }
                })
                .collect();
            for node in &mut m.nodes {
                if let Some(cid) = node.vst3_catalog_id.as_deref()
                    && m.vst3_catalog
                        .iter()
                        .any(|e| e.catalog_id == cid && e.has_editor)
                {
                    node.vst3_has_editor = true;
                }
            }
        }
    }

    pub(super) fn load_confirmed_rack(&mut self, state: RackState, ack: DspGraphStatus) {
        self.dsp_domain.manual_eq_preamp_edit=false;
        let draft = Draft {
            base: state.clone(),
            next: state,
            ack,
        };
        if let Ok(mut g) = self.shared.lock() {
            if let Some(rt) = &self.runtime {
                let settings = rt.app().settings().snapshot();
                project_scenes_from_settings(&settings, &mut g.dsp_workspace);
                if let Some(sid) = &draft.next.scene_id {
                    g.dsp_workspace.selected_scene_id = sid.clone();
                } else if let Some(first) = g.dsp_workspace.scenes.first()
                    && g.dsp_workspace.selected_scene_id.is_empty()
                {
                    g.dsp_workspace.selected_scene_id = first.id.clone();
                }
            }
            project(&draft, &mut g.dsp_workspace);
            g.dsp_workspace.can_undo = !self.dsp_domain.undo_stack.is_empty();
            g.dsp_workspace.can_redo = !self.dsp_domain.redo_stack.is_empty();
            g.dsp_workspace.status_message.clear();
        }
        self.project_dsp_library(Some(&draft.base.graph));
        self.dsp_draft = Some(draft);
        self.sync_vst3_editor_open_flags();
    }

    pub(super) fn reload_rack(&mut self, cx: &mut Context<Self>) {
        let snapshot = self
            .runtime
            .as_ref()
            .and_then(|rt| rt.app().playback().native())
            .map(|n| n.dsp.confirmed_rack());
        self.finish_rack_reload(snapshot, cx);
    }

    /// Opening the workbench must not park the UI behind a native ACK: while a slow output device
    /// is opening, the engine and the rack lane can stay busy for tens of seconds. An already
    /// confirmed rack still loads synchronously; otherwise the wait moves off the UI thread.
    pub(super) fn reload_rack_on_entry(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return self.finish_rack_reload(None, cx);
        };
        match rt.app().playback().native().map(|n| n.dsp.try_confirmed_rack()) {
            None => self.finish_rack_reload(None, cx),
            Some(Some(snapshot)) => self.finish_rack_reload(Some(snapshot), cx),
            Some(None) => {
                let requested = self.rack_draft_token();
                let job = gpui_tokio::Tokio::spawn(cx, async move {
                    tokio::task::spawn_blocking(move || {
                        rt.app().playback().native().map(|n| n.dsp.confirmed_rack())
                    })
                    .await
                });
                cx.spawn(async move |this, cx| {
                    let snapshot = job.await.ok().and_then(Result::ok).flatten();
                    let _ = this.update(cx, |app, cx| {
                        // An edit, or a reload that landed first, supersedes this one.
                        if app.rack_draft_token() == requested {
                            app.finish_rack_reload(snapshot, cx);
                        }
                    });
                })
                .detach();
            }
        }
    }

    fn rack_draft_token(&self) -> Option<(bool, u64)> {
        self.dsp_draft.as_ref().map(|d| (d.dirty(), d.ack.revision))
    }

    fn finish_rack_reload(
        &mut self,
        snapshot: Option<twilight_core::tae::TaeResult<(RackState, DspGraphStatus)>>,
        cx: &mut Context<Self>,
    ) {
        match snapshot {
            Some(Ok((state, ack))) => {
                self.dsp_domain.undo_stack.clear();
                self.dsp_domain.redo_stack.clear();
                self.load_confirmed_rack(state, ack);
            }
            other => {
                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.status_message = match other {
                        Some(Err(e)) => e.to_string(),
                        _ => "音频引擎不可用".into(),
                    };
                }
            }
        }
        self.reconcile_vst3_editors_against_draft(cx);
        cx.notify();
    }

    pub(super) fn apply_rack_mutation<F>(&mut self, push_undo: bool, cx: &mut Context<Self>, mutator: F)
    where
        F: FnOnce(&mut RackState, &mut DspWorkspaceModel) -> Result<Option<String>, String>,
    {
        if self.dsp_draft.is_none() {
            self.reload_rack(cx);
        }
        let Some(d) = self.dsp_draft.as_mut() else {
            return;
        };
        let live;
        {
            let mut shared = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            let m = &mut shared.dsp_workspace;
            live = m.active_tab != AudioWorkspaceTab::DspRack && !d.dirty();
            let prev = d.next.clone();
            let mut next = prev.clone();
            match mutator(&mut next, m) {
                Ok(sel) => {
                    if next != prev && push_undo {
                        self.dsp_domain.undo_stack.push(prev);
                        if self.dsp_domain.undo_stack.len() > 64 {
                            self.dsp_domain.undo_stack.remove(0);
                        }
                        self.dsp_domain.redo_stack.clear();
                    }
                    d.next = next;
                    if sel.is_some() {
                        m.selected_node_id = sel;
                    }
                    project(d, m);
                    m.can_undo = !self.dsp_domain.undo_stack.is_empty();
                    m.can_redo = !self.dsp_domain.redo_stack.is_empty();
                    m.open_dropdown = None;
                    m.status_message.clear();
                }
                Err(err) => {
                    m.status_message = err;
                    cx.notify();
                    return;
                }
            }
        }
        if live {
            self.save_rack(cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn undo_rack(&mut self, cx: &mut Context<Self>) {
        let Some(prev) = self.dsp_domain.undo_stack.pop() else {
            return;
        };
        let Some(d) = self.dsp_draft.as_mut() else {
            return;
        };
        let live;
        {
            let mut shared = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            let m = &mut shared.dsp_workspace;
            live = m.active_tab != AudioWorkspaceTab::DspRack && !d.dirty();
            self.dsp_domain.redo_stack.push(d.next.clone());
            d.next = prev;
            project(d, m);
            m.can_undo = !self.dsp_domain.undo_stack.is_empty();
            m.can_redo = !self.dsp_domain.redo_stack.is_empty();
            m.status_message = "已撤销一步更改".into();
        }
        self.reconcile_vst3_editors_against_draft(cx);
        if live {
            self.save_rack(cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn redo_rack(&mut self, cx: &mut Context<Self>) {
        let Some(next) = self.dsp_domain.redo_stack.pop() else {
            return;
        };
        let Some(d) = self.dsp_draft.as_mut() else {
            return;
        };
        let live;
        {
            let mut shared = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            let m = &mut shared.dsp_workspace;
            live = m.active_tab != AudioWorkspaceTab::DspRack && !d.dirty();
            self.dsp_domain.undo_stack.push(d.next.clone());
            d.next = next;
            project(d, m);
            m.can_undo = !self.dsp_domain.undo_stack.is_empty();
            m.can_redo = !self.dsp_domain.redo_stack.is_empty();
            m.status_message = "已重做一步更改".into();
        }
        self.reconcile_vst3_editors_against_draft(cx);
        if live {
            self.save_rack(cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn edit_rack(&mut self, e: AppEvent, cx: &mut Context<Self>) {
        if self.dsp_draft.is_none() {
            self.reload_rack(cx);
        }
        let Some(d) = self.dsp_draft.as_mut() else {
            return;
        };
        let manual=matches!(e,AppEvent::DspApplyPreset(_)|AppEvent::DspSetEqPreamp(_));
        let live;
        {
            let mut shared = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            let m = &mut shared.dsp_workspace;
            live = !d.dirty() && (m.active_tab != AudioWorkspaceTab::DspRack
                || matches!(e, AppEvent::DspToggleEnabled(_)));
            let preset = if let AppEvent::DspApplyPreset(id) = &e {
                Some(id.clone())
            } else {
                None
            };
            let prev = d.next.clone();
            let mut next = prev.clone();
            match edit(&mut next, m, e) {
                Ok(sel) => {
                    self.dsp_domain.manual_eq_preamp_edit|=manual;
                    if next != prev {
                        self.dsp_domain.undo_stack.push(prev);
                        if self.dsp_domain.undo_stack.len() > 64 {
                            self.dsp_domain.undo_stack.remove(0);
                        }
                        self.dsp_domain.redo_stack.clear();
                    }
                    d.next = next;
                    if sel.is_some() {
                        m.selected_node_id = sel;
                    }
                    if let Some(id) = preset {
                        m.active_eq_preset_id = id;
                    }
                    project(d, m);
                    m.can_undo = !self.dsp_domain.undo_stack.is_empty();
                    m.can_redo = !self.dsp_domain.redo_stack.is_empty();
                    m.open_dropdown = None;
                    m.status_message.clear();
                }
                Err(err) => {
                    m.status_message = err;
                    cx.notify();
                    return;
                }
            }
        }
        if live {
            self.save_rack(cx);
        } else {
            cx.notify();
        }
    }
    pub(super) fn save_rack(&mut self, cx: &mut Context<Self>) {
        let Some(d) = &self.dsp_draft else {
            return;
        };
        if !d.dirty() && !self.dsp_domain.manual_eq_preamp_edit {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let mut next=d.next.clone();
        let manual=self.dsp_domain.manual_eq_preamp_edit || next.processing.eq_preamp!=d.base.processing.eq_preamp;
        let changed=next.processing.eq_mode!=d.base.processing.eq_mode || next.processing.eq_bands!=d.base.processing.eq_bands || next.processing.eq_enabled!=d.base.processing.eq_enabled;
        let pref=if manual {Some(twilight_core::eq_settings::AutoPreamp::default())}else{None};
        if !manual && changed && rt.app().settings().snapshot().audio_eq_auto_preamp.is_some_and(|a|a.enabled){
            let m=self.shared.lock().unwrap_or_else(|e|e.into_inner());let target=super::eq_library_controller::auto_target(&m.dsp_workspace);
            super::eq_library_controller::set_preamp(&mut next,target);
        }
        let saved=if next.scene_id!=d.base.scene_id {
            let settings=rt.app().settings().snapshot();
            let pinned=next.scene_id.clone();
            rt.app().save_dsp_scene_rack(&d.base,next,&settings.dsp_scenes,settings.dsp_scenes.clone(),settings.dsp_pinned_scene_id.as_deref(),pinned)
        } else { rt.app().save_eq_rack(&d.base,next,pref,None) };
        match saved {
            Ok((state, ack)) => {
                self.load_confirmed_rack(state, ack);
                self.refresh_settings_projection();
            }
            Err(e) => {
                let live_eq=self.shared.lock().is_ok_and(|g|g.dsp_workspace.active_tab==AudioWorkspaceTab::Equalizer);
                if live_eq {
                    if let Some(n)=rt.app().playback().native()
                        && let Ok(ack)=n.engine.dsp_graph_status() {
                        self.load_confirmed_rack(n.dsp.rack_state(),ack);
                    }
                }

                if let Ok(mut g) = self.shared.lock() {
                    g.dsp_workspace.status_message = e.to_string();
                    if live_eq {g.dsp_workspace.active_eq_preset_id.clear();g.dsp_workspace.eq_preset_error=e.to_string();}
                    else {g.dsp_workspace.dirty = true;}
                }
            }
        }
        self.reconcile_vst3_editors_against_draft(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn eq_from_empty_rack_uses_manual_curve_and_reuses_the_node() {
        let mut next = RackState {
            scene_id: None,
            processing: Default::default(),
            graph: Default::default(),
        };
        next.processing.direct_mode = true;
        next.graph.bypass_all = true;
        let model = DspWorkspaceModel::default();
        edit(&mut next, &model, AppEvent::DspSetEqPreamp(-18.)).unwrap();
        edit(&mut next, &model, AppEvent::DspToggleEq(true)).unwrap();
        assert!(next.processing.dsp_enabled && !next.processing.direct_mode);
        assert!(next.graph.enabled && !next.graph.bypass_all);
        let eq = &mut next.graph.nodes[0];
        assert_eq!(eq.params["preampDb"], -18.);
        assert_eq!(eq.params["bands"], serde_json::json!(next.processing.eq_bands));
        eq.bypassed = true;
        eq.label = Some("Reference".into());
        next.apply_equalizer_curve(Some("imported".into()));
        assert_eq!(next.graph.nodes.len(), 1);
        let eq = &next.graph.nodes[0];
        assert!(eq.enabled && !eq.bypassed);
        assert_eq!(eq.label.as_deref(), Some("Reference"));
        assert_eq!(eq.params["correctionAssetId"], "imported");
        let id = eq.id.clone();
        let preset = &model.eq_presets[0];
        edit(&mut next, &model, AppEvent::DspApplyPreset(preset.id.clone())).unwrap();
        assert_eq!(next.graph.nodes[0].id, id);
        assert!(!next.graph.nodes[0].params.contains_key("correctionAssetId"));
        assert_eq!(next.graph.nodes[0].params["preampDb"], preset.preamp_db);
        edit(&mut next, &model, AppEvent::DspToggleEq(false)).unwrap();
        assert!(!next.graph.nodes[0].enabled && !next.processing.eq_enabled);
        edit(&mut next, &model, AppEvent::DspToggleNode(id.clone(), true)).unwrap();
        assert!(next.processing.eq_enabled);
        edit(&mut next, &model, AppEvent::DspRemoveNode(id)).unwrap();
        assert!(next.graph.nodes.is_empty() && !next.processing.eq_enabled);
    }

    #[test]
    fn editing_one_band_does_not_rebuild_other_nodes_or_destroy_unexposed_band_fields() {
        let graph = serde_json::from_value(json!({"version":3,"enabled":true,"nodes":[
            {"id":"eq","type":"equalizer","params":{"bands":[{"frequency":600,"q":1.3,"gainDb":1.25,"channelMask":4,"custom":"x"}],"vendorFields":[1,2]}},
            {"id":"vst","type":"vst3Plugin","enabled":false,"vst3":{"catalogId":"stored","classId":"stored"},"params":{"opaque":"preserve"}}
        ],"outputStage":{"headroomEnabled":true,"headroomGainDb":-6}})).unwrap();
        let state = RackState {
            scene_id: None,
            processing: Default::default(),
            graph,
        };
        let draft = Draft {
            base: state.clone(),
            next: state.clone(),
            ack: Default::default(),
        };
        let mut m = DspWorkspaceModel::default();
        project(&draft, &mut m);
        let mut updated = m.eq_bands[0].clone();
        updated.frequency = 1250.;
        let mut next = state.clone();
        edit(&mut next, &m, AppEvent::DspUpdateEqBand(0, updated)).unwrap();
        let mut expected = state.graph.clone();
        expected.nodes[0].params["bands"][0]["frequency"] = 1250.0.into();
        assert_eq!(next.graph, expected);
        assert_eq!(next.processing.eq_bands[0].channel_mask, Some(4));
        edit(&mut next, &m, AppEvent::DspMoveNode(0, 1)).unwrap();
        assert_eq!(next.graph.nodes[0], state.graph.nodes[1]);
        assert!(edit(&mut next, &m, AppEvent::DspAddNode(DspNodeKind::Equalizer)).is_err());
    }

    #[test]
    fn dsp_params_accepts_all_node_parameter_keys_and_rejects_non_finite() {
        let mut nodes = Vec::new();
        for (idx, t) in [
            DspNodeType::BassManagement,
            DspNodeType::Gate,
            DspNodeType::Compressor,
            DspNodeType::LoudnessContour,
            DspNodeType::Limiter,
            DspNodeType::LoudnessMeter,
        ]
        .into_iter()
        .enumerate()
        {
            nodes.push(DspNode {
                id: format!("n-{idx}"),
                node_type: t,
                enabled: true,
                bypassed: false,
                params: factory_params(t),
                label: None,
                extra: Default::default(),
            });
        }
        let state = RackState {
            scene_id: None,
            processing: Default::default(),
            graph: twilight_core::tae::types::DspGraphConfig {
                nodes,
                ..Default::default()
            },
        };
        let draft = Draft {
            base: state.clone(),
            next: state.clone(),
            ack: Default::default(),
        };
        let mut m = DspWorkspaceModel::default();
        project(&draft, &mut m);
        let mut next = state;
        for (nid, key, val) in [
            ("n-0", "crossoverHz", 110.0),
            ("n-1", "thresholdDb", -48.0),
            ("n-2", "ratio", 4.5),
            ("n-3", "amount", 0.65),
            ("n-4", "ceilingDb", -1.2),
            ("n-5", "targetLufs", -16.0),
        ] {
            edit(
                &mut next,
                &m,
                AppEvent::DspParams(nid.into(), vec![(key.into(), val)]),
            )
            .expect("arbitrary finite node parameter must succeed");
        }
        assert!(
            edit(
                &mut next,
                &m,
                AppEvent::DspParams("n-0".into(), vec![("crossoverHz".into(), f64::NAN)]),
            )
            .is_err()
        );
    }

    #[test]
    fn project_scenes_and_convolver_extended_fields_roundtrip() {
        let mut settings = twilight_core::settings::AppSettings::default();
        let mut sc = twilight_core::tae::DspScene {
            extra: Default::default(),
            id: "studio-1".into(),
            name: "Studio".into(),
            priority: 12,
            device_match: None,
            genre_match: None,
            graph: Default::default(),
            equalizer_enabled: None,
            crossfeed_enabled: None,
        };
        sc.set_enabled(false);
        sc.set_rules(&twilight_core::tae::DspSceneRule {
            device_ids: vec!["dac-1".into()],
            backends: vec!["asio".into()],
            channel_layouts: vec!["stereo".into()],
            source_kinds: vec!["pcm".into()],
            min_sample_rate: Some(48_000),
            max_sample_rate: Some(192_000),
        });
        settings.dsp_scenes = vec![sc];
        settings.dsp_pinned_scene_id = Some("studio-1".into());
        let mut m = DspWorkspaceModel::default();
        project_scenes_from_settings(&settings, &mut m);
        assert_eq!(m.pinned_scene_id.as_deref(), Some("studio-1"));
        assert_eq!(m.scenes.len(), 1);
        assert!(!m.scenes[0].enabled);
        assert!(m.scenes[0].pinned);
        assert_eq!(m.scenes[0].rules.backend_match.as_deref(), Some("asio"));
        assert_eq!(m.scenes[0].rules.min_sample_rate_hz, Some(48_000));
        assert_eq!(m.scenes[0].rules.max_sample_rate_hz, Some(192_000));
    }

    #[test]
    fn project_populates_vst3_has_editor_from_extra_and_catalog_fallback() {
        let graph: twilight_core::tae::types::DspGraphConfig = serde_json::from_value(json!({
            "version": 3,
            "enabled": true,
            "nodes": [
                {
                    "id": "vst-extra",
                    "type": "vst3Plugin",
                    "params": { "vst3ClassId": "CID-EXTRA" },
                    "vst3": { "classId": "CID-EXTRA", "hasEditor": true }
                },
                {
                    "id": "vst-catalog",
                    "type": "vst3Plugin",
                    "params": { "vst3ClassId": "CID-CATALOG" }
                }
            ]
        }))
        .unwrap();
        let state = RackState {
            scene_id: None,
            processing: Default::default(),
            graph,
        };
        let draft = Draft {
            base: state.clone(),
            next: state,
            ack: Default::default(),
        };
        let mut m = DspWorkspaceModel::default();
        m.vst3_catalog
            .push(twilight_ui::workspaces::Vst3PluginSlotSummary {
                catalog_id: "CID-CATALOG".into(),
                name: "CatalogPlugin".into(),
                vendor: "Test".into(),
                status: "ready".into(),
                path: "test.vst3".into(),
                enabled: true,
                quarantined: false,
                has_editor: true,
            });
        project(&draft, &mut m);
        assert!(m.nodes[0].vst3_has_editor);
        assert!(m.nodes[1].vst3_has_editor);
        assert!(!m.nodes[0].vst3_editor_open);
    }
}
