//! Per-zone racks use the same native orchestrator as the main playback session.
use super::*;
use tae::types::{AudioProcessingSettings, DspGraphConfig, DspNodeType};
use tae::{DspOrchestrator, DspScene};

#[derive(Clone)]
pub(super) struct Environment {
    catalog: Arc<tae::Vst3CatalogService>,
    assets: std::collections::BTreeMap<String, std::path::PathBuf>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zone_master_resolution_matches_processing_edit_rules() {
        let mut cfg = ZoneDspConfig {
            dsp_enabled: false,
            direct_mode: true,
            ..Default::default()
        };
        patch(
            &mut cfg,
            &ZoneDspPatch {
                direct_mode: Some(false),
                ..Default::default()
            },
        );
        assert!(!cfg.dsp_enabled && !cfg.direct_mode);
        patch(
            &mut cfg,
            &ZoneDspPatch {
                eq_enabled: Some(true),
                ..Default::default()
            },
        );
        assert!(cfg.dsp_enabled && !cfg.direct_mode);
        patch(
            &mut cfg,
            &ZoneDspPatch {
                direct_mode: Some(true),
                ..Default::default()
            },
        );
        assert!(
            cfg.dsp_enabled && !cfg.direct_mode,
            "active modules retain processing"
        );
        patch(
            &mut cfg,
            &ZoneDspPatch {
                dsp_enabled: Some(false),
                ..Default::default()
            },
        );
        assert!(
            !cfg.dsp_enabled && cfg.direct_mode,
            "explicit master off wins"
        );
    }
    #[test]
    fn narrow_zone_edits_keep_replaygain_and_independent_clip_guard() {
        for mode in [ReplayGainMode::Track, ReplayGainMode::Album] {
            let settings = crate::settings::AppSettings {
                audio_processing: AudioProcessingSettings {
                    volume_normalization: mode,
                    clip_guard: true,
                    true_peak_limiter_enabled: false,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut cfg = read_local_dsp_config(&settings);
            patch(
                &mut cfg,
                &ZoneDspPatch {
                    eq_enabled: Some(true),
                    eq_preamp_db: Some(-6.),
                    dsp_enabled: Some(true),
                    ..Default::default()
                },
            );
            let p = processing(&cfg);
            assert_eq!(p.volume_normalization, mode);
            assert!(p.clip_guard);
            assert!(!p.true_peak_limiter_enabled);
            patch(
                &mut cfg,
                &ZoneDspPatch {
                    loudnorm_enabled: Some(true),
                    ..Default::default()
                },
            );
            assert_eq!(
                processing(&cfg).volume_normalization,
                ReplayGainMode::Loudnorm
            );
        }
    }
    #[test]
    fn zone_scene_keeps_full_graph_and_master_reenables_native_rack() {
        let scene:DspScene=serde_json::from_value(json!({"id":"room","name":"Room","graph":{"version":1,"enabled":true,"nodes":[{"id":"eq","type":"equalizer","enabled":true,"params":{"mode":"parametric","preampDb":-8.5,"bands":[{"frequency":500,"gain":2,"q":1.2,"filterType":"peak","enabled":true}]}},{"id":"stereo","type":"stereoField","enabled":true,"params":{"width":0.8}}]}})).unwrap();
        let mut cfg = ZoneDspConfig::default();
        cfg.scenes = vec![scene.clone()];
        select(&mut cfg, Some("room")).unwrap();
        assert_eq!(cfg.eq_preamp_db, -8.5);
        assert_eq!(processing(&cfg).eq_bands.len(), 1);
        assert_eq!(graph(&cfg).nodes, scene.graph.nodes);
        let engine = tae::Engine::new().unwrap();
        engine
            .set_output_backend(&tae::OutputBackend::from_wire("bridge-pcm"))
            .unwrap();
        let env = Environment {
            catalog: Arc::new(tae::Vst3CatalogService::new(Vec::new())),
            assets: Default::default(),
        };
        let dsp = env.bind(&engine, &cfg).unwrap();
        let (rack, ack) = dsp.confirmed_rack().unwrap();
        assert_eq!(rack.scene_id.as_deref(), Some("room"));
        assert_eq!(ack.active_scene_id.as_deref(), Some("room"));
        assert_eq!(rack.graph.nodes.len(), 2);
        assert_eq!(rack.processing.eq_bands.len(), 1);
        patch(
            &mut cfg,
            &ZoneDspPatch {
                dsp_enabled: Some(false),
                ..Default::default()
            },
        );
        apply(&dsp, &cfg).unwrap();
        assert!(!dsp.confirmed_rack().unwrap().0.processing.dsp_enabled);
        patch(
            &mut cfg,
            &ZoneDspPatch {
                dsp_enabled: Some(true),
                eq_preamp_db: Some(-20.),
                ..Default::default()
            },
        );
        apply(&dsp, &cfg).unwrap();
        let (rack, _) = dsp.confirmed_rack().unwrap();
        assert!(rack.processing.dsp_enabled);
        assert_eq!(rack.processing.eq_preamp, -20.);
        assert_eq!(rack.graph.nodes[1].id, "stereo");
        select(&mut cfg, None).unwrap();
        assert!(cfg.active_scene_id.is_none());
        assert!(cfg.graph.is_none());
        assert_eq!(cfg.scenes.len(), 1);
        assert_eq!(cfg.scenes[0].id, scene.id);
        assert_eq!(cfg.scenes[0].graph.nodes[0].params["preampDb"], json!(-20.));
    }
    #[test]
    fn legacy_zone_dsp_still_supports_all_processing_controls() {
        let mut cfg:ZoneDspConfig=serde_json::from_value(json!({"dspEnabled":true,"directMode":false,"eqEnabled":false,"eqPreampDb":0,"loudnormEnabled":false,"crossfeedEnabled":false,"limiterEnabled":true})).unwrap();
        patch(
            &mut cfg,
            &ZoneDspPatch {
                eq_enabled: Some(true),
                eq_preamp_db: Some(-24.),
                crossfeed_enabled: Some(true),
                loudnorm_enabled: Some(true),
                ..Default::default()
            },
        );
        let p = processing(&cfg);
        assert!(p.eq_enabled && p.crossfeed_enabled && p.true_peak_limiter_enabled);
        assert_eq!(p.eq_preamp, -24.);
        assert_eq!(p.volume_normalization, ReplayGainMode::Loudnorm);
        assert!(cfg.scenes.is_empty());
    }
}
impl Environment {
    pub(super) fn for_zone(rt: &TwilightRuntime, id: &str) -> CoreResult<Self> {
        let catalog = rt
            .app
            .playback()
            .native()
            .map(|n| n.vst3.clone())
            .unwrap_or_else(|| Arc::new(tae::Vst3CatalogService::new(Vec::new())));
        let assets = if id == LOCAL_ZONE_ID {
            rt.app
                .playback()
                .dsp_assets_list()
                .into_iter()
                .map(|a| (a.id, a.path))
                .collect()
        } else {
            tae::DspAssetLibrary::load(
                rt.app
                    .paths()
                    .data_dir
                    .join("zones")
                    .join(id)
                    .join("dsp-assets"),
            )?
            .ir_map()
        };
        Ok(Self { catalog, assets })
    }
    pub(super) fn bind(
        &self,
        engine: &tae::Engine,
        cfg: &ZoneDspConfig,
    ) -> CoreResult<DspOrchestrator> {
        let dsp = DspOrchestrator::new(engine.clone(), self.catalog.clone());
        for (id, path) in &self.assets {
            dsp.register_ir_asset(id.clone(), path.clone());
        }
        apply(&dsp, cfg)?;
        Ok(dsp)
    }
}

pub(crate) fn processing(cfg: &ZoneDspConfig) -> AudioProcessingSettings {
    let mut p = cfg.processing.clone().unwrap_or_default();
    p.dsp_enabled = cfg.dsp_enabled;
    p.direct_mode = cfg.direct_mode;
    p.eq_enabled = cfg.eq_enabled;
    p.eq_preamp = f64::from(cfg.eq_preamp_db);
    p.crossfeed_enabled = cfg.crossfeed_enabled;
    p.true_peak_limiter_enabled = cfg.limiter_enabled;
    if cfg.processing.is_none() {
        p.clip_guard = cfg.limiter_enabled;
        p.volume_normalization = if cfg.loudnorm_enabled {
            ReplayGainMode::Loudnorm
        } else {
            ReplayGainMode::Off
        };
    }
    p
}
pub(super) fn graph(cfg: &ZoneDspConfig) -> DspGraphConfig {
    let mut g = cfg.graph.clone().unwrap_or_default();
    g.bypass_all = !cfg.dsp_enabled || cfg.direct_mode;
    g
}
pub(super) fn apply(dsp: &DspOrchestrator, cfg: &ZoneDspConfig) -> CoreResult<()> {
    dsp.set_scenes(cfg.scenes.clone());
    dsp.pin_scene(cfg.pinned_scene_id.clone());
    dsp.set_active_scene_id(cfg.active_scene_id.clone());
    dsp.apply_state(processing(cfg), graph(cfg), true)?;
    Ok(())
}

pub(crate) fn patch(cfg: &mut ZoneDspConfig, p: &ZoneDspPatch) {
    if let Some(v) = p.eq_enabled {
        cfg.eq_enabled = v;
    }
    if let Some(v) = p.eq_preamp_db {
        cfg.eq_preamp_db = v.clamp(-24., 12.);
    }
    if let Some(v) = p.loudnorm_enabled {
        cfg.loudnorm_enabled = v;
        if let Some(full) = cfg.processing.as_mut() {
            full.volume_normalization = if v {
                ReplayGainMode::Loudnorm
            } else {
                ReplayGainMode::Off
            };
        }
    }
    if let Some(v) = p.crossfeed_enabled {
        cfg.crossfeed_enabled = v;
    }
    if let Some(v) = p.limiter_enabled {
        cfg.limiter_enabled = v;
    }
    let effective = processing(cfg);
    let module = effective.eq_enabled
        || effective.volume_normalization != ReplayGainMode::Off
        || effective.convolver_enabled
        || !effective.convolver_ir_path.is_empty()
        || (effective.crossfeed_enabled && effective.crossfeed_strength > 0.)
        || effective.eq_preamp.abs() > 0.001;
    if p.dsp_enabled == Some(false) {
        cfg.dsp_enabled = false;
        cfg.direct_mode = true;
    } else if p.dsp_enabled == Some(true) || module {
        cfg.dsp_enabled = true;
        cfg.direct_mode = false;
    } else if p.direct_mode == Some(true) {
        cfg.dsp_enabled = false;
        cfg.direct_mode = true;
    } else if p.direct_mode == Some(false) {
        cfg.direct_mode = false;
    }
    if let Some(g) = cfg.graph.as_mut() {
        g.bypass_all = !cfg.dsp_enabled || cfg.direct_mode;
        for n in &mut g.nodes {
            match n.node_type {
                DspNodeType::Equalizer => {
                    if p.eq_enabled.is_some() {
                        n.enabled = cfg.eq_enabled;
                    }
                    if p.eq_preamp_db.is_some() {
                        n.params.insert("preampDb".into(), json!(cfg.eq_preamp_db));
                    }
                }
                DspNodeType::Crossfeed => {
                    if p.crossfeed_enabled.is_some() {
                        n.enabled = cfg.crossfeed_enabled;
                    }
                }
                DspNodeType::Limiter => {
                    if p.limiter_enabled.is_some() {
                        n.enabled = cfg.limiter_enabled;
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(id) = &cfg.active_scene_id
        && let Some(scene) = cfg.scenes.iter_mut().find(|s| &s.id == id)
        && let Some(graph) = &cfg.graph
    {
        scene.graph = graph.clone();
    }
    cfg.processing = Some(processing(cfg));
}

pub(crate) fn select(cfg: &mut ZoneDspConfig, id: Option<&str>) -> CoreResult<()> {
    let scene = id
        .map(|id| {
            cfg.scenes
                .iter()
                .find(|s| s.id == id && s.is_enabled())
                .cloned()
                .ok_or_else(|| CoreError::invalid_arg("DSP 场景不存在或已停用"))
        })
        .transpose()?;
    cfg.active_scene_id = scene.as_ref().map(|s| s.id.clone());
    cfg.pinned_scene_id = cfg.active_scene_id.clone();
    cfg.graph = scene.as_ref().map(|s| s.graph.clone());
    if let Some(s) = scene {
        if let Some(v) = s.equalizer_enabled {
            cfg.eq_enabled = v;
        }
        if let Some(v) = s.crossfeed_enabled {
            cfg.crossfeed_enabled = v;
        }
        if let Some(eq) = s
            .graph
            .nodes
            .iter()
            .find(|n| n.node_type == DspNodeType::Equalizer)
        {
            cfg.eq_enabled = eq.enabled;
            let mut p = processing(cfg);
            if let Some(v) = eq.params.get("preampDb").and_then(Value::as_f64) {
                cfg.eq_preamp_db = v as f32;
                p.eq_preamp = v;
            }
            if let Some(v) = eq.params.get("bands") {
                p.eq_bands = serde_json::from_value(v.clone())?;
            }
            if let Some(v) = eq.params.get("mode").and_then(Value::as_str) {
                p.eq_mode = v.into();
            }
            cfg.processing = Some(p);
        }
    }
    Ok(())
}

enum Edit {
    Patch(ZoneDspPatch),
    Scene(Option<String>),
    Scenes(Vec<DspScene>, Option<String>),
    Checked(ZoneDspConfig, ZoneDspConfig),
}
impl TwilightRuntime {
    pub(crate) async fn zone_dsp_replace_checked(&self,id:&str,expected:ZoneDspConfig,next:ZoneDspConfig)->CoreResult<ZoneDspConfig>{
        self.edit_zone_dsp(id,Edit::Checked(expected,next)).await
    }
    pub async fn zone_dsp_update(&self, id: &str, p: ZoneDspPatch) -> CoreResult<ZoneDspConfig> {
        self.edit_zone_dsp(id, Edit::Patch(p)).await
    }
    pub async fn zone_dsp_apply_scene(
        &self,
        id: &str,
        scene: Option<String>,
    ) -> CoreResult<ZoneDspConfig> {
        self.edit_zone_dsp(id, Edit::Scene(scene)).await
    }
    pub async fn zone_dsp_set_scenes(
        &self,
        id: &str,
        scenes: Vec<DspScene>,
        pin: Option<String>,
    ) -> CoreResult<ZoneDspConfig> {
        self.edit_zone_dsp(id, Edit::Scenes(scenes, pin)).await
    }
    async fn edit_zone_dsp(&self, id: &str, edit: Edit) -> CoreResult<ZoneDspConfig> {
        let mut next = self.zone_dsp_snapshot(id)?;
        let expected=if let Edit::Checked(base,_) = &edit {Some(base.clone())}else{None};
        match edit {
            Edit::Patch(p) => patch(&mut next, &p),
            Edit::Scene(s) => select(&mut next, s.as_deref())?,
            Edit::Scenes(s, p) => {
                next.scenes = s;
                select(&mut next, p.as_deref())?;
            }
            Edit::Checked(base,draft)=>{
                if next!=base{return Err(CoreError::Conflict("DSP 已变化，请重新读取".into()));}
                next=draft;
            }
        }
        let group = self
            .zones
            .list_sync_groups()
            .into_iter()
            .find(|g| g.members.iter().any(|m| m.zone_id == id))
            .map(|g| g.id);
        let playing = group.as_ref().is_some_and(|g| {
            self.zones
                .sync_group_runtime
                .read()
                .get(g)
                .is_some_and(|m| m.playing)
        });
        if let Some(g) = &group {
            if playing {
                Box::pin(self.group_transport(g, ZoneTransportCommand::Pause)).await?;
            } else {
                let _lane = self.zones.group_lane.lock().await;
                let mut engines = self.zones.sync_group_engines.lock().await;
                if let Some(e) = engines.get_mut(g) {
                    e.pause().await?;
                }
                engines.remove(g);
            }
        }
        if id == LOCAL_ZONE_ID {
            if let Some(base)=&expected && self.zone_dsp_snapshot(id)?!=*base{return Err(CoreError::Conflict("DSP 已变化，请重新读取".into()));}
            let app=self.app.clone();let draft_config=next.clone();
            tokio::task::spawn_blocking(move || -> CoreResult<()> {
            let next=draft_config;
            let settings=app.settings().snapshot();
            if let Some(n) = app.playback().native() {
                let base = n.dsp.rack_state();
                if let Some(expected)=&expected {
                    let mut current=read_local_dsp_config(&settings);current.active_scene_id=base.scene_id.clone();
                    if &current!=expected{return Err(CoreError::Conflict("DSP 已变化，请重新读取".into()));}
                }
                let draft = tae::dsp::RackState {
                    scene_id: next.active_scene_id.clone(),
                    processing: processing(&next),
                    graph: graph(&next),
                };
                app.save_dsp_scene_rack(
                    &base,
                    draft,
                    &settings.dsp_scenes,
                    next.scenes.clone(),
                    settings.dsp_pinned_scene_id.as_deref(),
                    next.pinned_scene_id.clone(),
                )?;
            } else {
                app.settings().try_update(|s| {
                    if let Some(base)=&expected && read_local_dsp_config(s)!=*base{return Err(CoreError::Conflict("DSP 已变化，请重新读取".into()));}
                    s.audio_processing = processing(&next);
                    s.dsp_rack_graph = next.graph.clone();
                    s.dsp_scenes = next.scenes.clone();
                    s.dsp_pinned_scene_id = next.pinned_scene_id.clone();
                    Ok(())
                })?;
            }
            Ok(())
            }).await.map_err(|e|CoreError::Conflict(format!("DSP 提交任务未完成：{e}")))??;
            next = self.zone_dsp_snapshot(id)?;
        } else {
            let _lane = self.zones.independent_lane.lock().await;
            let mut current = self.zones.zone_sessions.write();
            let mut store = current.clone();
            let record = store
                .zones
                .iter_mut()
                .find(|z| z.id == id)
                .ok_or_else(|| CoreError::NotFound(id.into()))?;
            let old = record.dsp.clone();
            if let Some(base)=&expected && &old!=base{return Err(CoreError::Conflict("DSP 已变化，请重新读取".into()));}
            let decks = self.zones.independent_decks.lock();
            let live = decks.get(id);
            if let Some(d) = live {
                d.set_dsp(&next)?;
            }
            record.dsp = next.clone();
            record.revision = record.revision.saturating_add(1);
            if let Err(e) = store.save_atomic(&self.zones.zones_store_path) {
                if let Some(d) = live {
                    d.set_dsp(&old)?;
                }
                return Err(e);
            }
            *current = store;
        }
        if let Some(g) = &group
            && playing
        {
            Box::pin(self.group_transport(g, ZoneTransportCommand::Play)).await?;
        }
        Box::pin(self.broadcast_core_state()).await;
        Ok(next)
    }
}

impl ZoneDspConfig {
    pub fn remote_view(&self) -> Value {
        let dsp = self;
        let p = processing(dsp);
        json!({
            "dspEnabled":dsp.dsp_enabled,"directMode":dsp.direct_mode,"eqEnabled":dsp.eq_enabled,
            "eqPreampDb":dsp.eq_preamp_db,"loudnormEnabled":dsp.loudnorm_enabled,
            "crossfeedEnabled":dsp.crossfeed_enabled,"limiterEnabled":dsp.limiter_enabled,
            "processing":{"dspEnabled":p.dsp_enabled,"directMode":p.direct_mode,"eqEnabled":p.eq_enabled,
                "eqMode":p.eq_mode,"eqPreamp":p.eq_preamp,"eqBands":p.eq_bands,
                "crossfeedEnabled":p.crossfeed_enabled,"crossfeedStrength":p.crossfeed_strength,
                "convolverEnabled":p.convolver_enabled},
            "scenes":dsp.scenes.iter().map(|s|json!({"id":s.id,"name":s.name,"enabled":s.is_enabled()})).collect::<Vec<_>>(),
            "activeSceneId":dsp.active_scene_id,"pinnedSceneId":dsp.pinned_scene_id
        })
    }
}

pub(super) fn serialize_public<S: serde::Serializer>(
    dsp: &ZoneDspConfig,
    s: S,
) -> Result<S::Ok, S::Error> {
    dsp.remote_view().serialize(s)
}
