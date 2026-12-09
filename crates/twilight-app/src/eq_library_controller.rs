use super::*;
use twilight_core::tae;
use twilight_core::{
    CoreError,
    eq_settings::{EqPreset, clipped_name},
    settings::AppSettings,
};
use twilight_ui::workspaces::dsp_workspace::DspEqOp;
use twilight_ui::workspaces::{EqPresetModel, builtin_eq_presets};

fn snapshot(m: &DspWorkspaceModel) -> EqPreset {
    convert("", "", m.eq_mode, m.eq_preamp_db, &m.eq_bands)
}
fn convert(id: &str, name: &str, mode: EqMode, pre: f64, bands: &[EqBandModel]) -> EqPreset {
    EqPreset {
        id: id.into(),
        name: name.into(),
        eq_mode: if mode == EqMode::Parametric {
            "parametric"
        } else {
            "graphic"
        }
        .into(),
        eq_preamp: pre,
        eq_bands: bands
            .iter()
            .map(|b| TaeEqBand {
                frequency: b.frequency,
                gain: b.gain,
                q: b.q,
                enabled: b.enabled,
                filter_type: b.filter_type.as_str().into(),
                channel_mask: b.channel_mask,
            })
            .collect(),
    }
}
fn factory() -> Vec<EqPreset> {
    builtin_eq_presets()
        .iter()
        .map(|p| convert(&p.id, &p.name, p.mode, p.preamp_db, &p.bands))
        .collect()
}
pub(super) fn project_library(s: &AppSettings, m: &mut DspWorkspaceModel) {
    let factory;
    let builtin = if let Some(b) = s.audio_eq_built_in_presets.as_ref() {
        b
    } else {
        factory = self::factory();
        &factory
    };
    m.active_opra_id = s
        .headphone_compensation
        .enabled
        .then(|| s.headphone_compensation.eq_id.clone());
    m.opra_active_name = if s.headphone_compensation.enabled {
        format!(
            "{} {}",
            s.headphone_compensation.vendor_name, s.headphone_compensation.product_name
        )
        .trim()
        .to_owned()
    } else {
        String::new()
    };
    m.eq_builtin_modified = s.audio_eq_built_in_presets.is_some();
    m.eq_auto_preamp = s.audio_eq_auto_preamp.as_ref().is_some_and(|a| a.enabled);
    m.eq_presets = [
        ("builtin", builtin.as_slice()),
        ("custom", s.audio_eq_presets.as_slice()),
    ]
    .into_iter()
    .flat_map(|(scope, list)| {
        list.iter().map(move |p| EqPresetModel {
            id: format!("{scope}:{}", p.id),
            name: p.name.clone(),
            mode: if p.eq_mode == "parametric" {
                EqMode::Parametric
            } else {
                EqMode::Graphic
            },
            preamp_db: p.eq_preamp,
            bands: p
                .eq_bands
                .iter()
                .map(super::dsp_rack_controller::projected_band)
                .collect(),
        })
    })
    .collect();
    if !m.eq_presets.iter().any(|p| p.id == m.active_eq_preset_id) {
        let scoped = format!("builtin:{}", m.active_eq_preset_id);
        m.active_eq_preset_id = if m.eq_presets.iter().any(|p| p.id == scoped) {
            scoped
        } else {
            String::new()
        };
    }
}
fn edit_library(
    s: &mut AppSettings,
    op: &DspEqOp,
    curve: &EqPreset,
    timestamp: i64,
    default_name: &str,
) -> Result<(), String> {
    if let DspEqOp::SavePreset(name) = op {
        let mut next = curve.clone();
        next.normalize_curve();
        let base = format!("custom-{timestamp}");
        let mut id = base.clone();
        let mut suffix = 1;
        while s.audio_eq_presets.iter().any(|v| v.id == id) {
            id = format!("{base}-{suffix}");
            suffix += 1;
        }
        if s.audio_eq_presets.len() >= 64 {
            return Err("自定义预设已达 64 个，请先删除一个预设".into());
        }
        next.name = clipped_name(name);
        if next.name.is_empty() {
            next.name = default_name.into();
        }
        next.id = id;
        s.audio_eq_presets.push(next);
        return Ok(());
    }
    if matches!(op, DspEqOp::RestoreBuiltinPresets) {
        s.audio_eq_built_in_presets = None;
        return Ok(());
    }
    let key = match op {
        DspEqOp::RenamePreset(k, _) | DspEqOp::UpdatePreset(k, _) | DspEqOp::DeletePreset(k) => k,
        _ => return Err("未知预设操作".into()),
    };
    let (scope, id) = key.split_once(':').ok_or("预设来源无效")?;
    let list = match scope {
        "builtin" => s.audio_eq_built_in_presets.get_or_insert_with(factory),
        "custom" => &mut s.audio_eq_presets,
        _ => return Err("预设来源无效".into()),
    };
    let i = list.iter().position(|p| p.id == id).ok_or("该预设不可用")?;
    match op {
        DspEqOp::DeletePreset(_) => {
            list.remove(i);
        }
        DspEqOp::RenamePreset(_, n) => {
            let name = clipped_name(n);
            if name.is_empty() {
                return Err("预设名称不能为空".into());
            }
            list[i].name = name;
        }
        DspEqOp::UpdatePreset(_, n) => {
            let name = clipped_name(n);
            let mut next = curve.clone();
            next.normalize_curve();
            next.id = id.into();
            next.name = if name.is_empty() {
                list[i].name.clone()
            } else {
                name
            };
            list[i] = next;
        }
        _ => unreachable!(),
    }
    Ok(())
}
impl TwilightDesktopApp {
    pub(super) fn eq_library_action(&mut self, op: DspEqOp, cx: &mut Context<Self>) {
        let curve = {
            let s = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            snapshot(&s.dsp_workspace)
        };
        let now = chrono::Local::now();
        let default_name = format!("自定义 {}", now.format("%H:%M"));
        let result = self
            .runtime
            .as_ref()
            .ok_or_else(|| "未连接曲库设置".to_string())
            .and_then(|rt| {
                rt.app()
                    .settings()
                    .try_update(|s| {
                        edit_library(s, &op, &curve, now.timestamp_millis(), &default_name)
                            .map_err(CoreError::invalid_arg)
                    })
                    .map_err(|e| e.to_string())
            });
        let mut state = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        let m = &mut state.dsp_workspace;
        match result {
            Ok(s) => {
                if matches!(&op, DspEqOp::SavePreset(_)) {
                    m.eq_last_created_id = s
                        .audio_eq_presets
                        .last()
                        .map(|p| p.id.clone())
                        .unwrap_or_default();
                }
                project_library(&s, m);
                m.eq_preset_error.clear();
                m.status_message.clear();
            }
            Err(e) => {
                m.eq_preset_error = e.clone();
                m.status_message = e;
            }
        }
        m.open_dropdown = Some(
            if m.eq_mode == EqMode::Parametric {
                "peq-preset"
            } else {
                "eq-preset"
            }
            .into(),
        );
        drop(state);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use twilight_core::settings::SettingsStore;
    #[test]
    fn preset_catalog_restarts_scoped_and_remembers_deleted_builtin_defaults() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("settings.json");
        let cache = tmp.path().join("cache");
        let store = SettingsStore::new_default(&file, &cache);
        let baseline = store.snapshot();
        assert!(
            baseline.audio_eq_built_in_presets.is_none() && baseline.audio_eq_presets.is_empty()
        );
        let mut m = DspWorkspaceModel::default();
        project_library(&baseline, &mut m);
        let mut curve = snapshot(&m);
        curve.eq_mode = "parametric".into();
        curve.eq_preamp = -4.25;
        curve.eq_bands.truncate(2);
        curve.eq_bands[0].channel_mask = Some(1);
        curve.eq_bands[1].channel_mask = Some(0);
        let run = |op| {
            store.try_update(|s| {
                edit_library(s, &op, &curve, 17, "自定义 12:05").map_err(CoreError::invalid_arg)
            })
        };
        run(DspEqOp::SavePreset("  ".into())).unwrap();
        run(DspEqOp::SavePreset("第二条".into())).unwrap();
        run(DspEqOp::RenamePreset("builtin:flat".into(), "参考".into())).unwrap();
        run(DspEqOp::UpdatePreset(
            "builtin:flat".into(),
            "编辑后".into(),
        ))
        .unwrap();
        let saved = SettingsStore::load_or_default(&file, &cache)
            .unwrap()
            .snapshot();
        assert_eq!(saved.audio_eq_presets[1].id, "custom-17-1");
        assert_eq!(saved.audio_eq_presets[0].name, "自定义 12:05");
        project_library(&saved, &mut m);
        let p = m
            .eq_presets
            .iter()
            .find(|p| p.id == "builtin:flat")
            .unwrap();
        assert_eq!(p.name, "编辑后");
        assert_eq!(p.mode, EqMode::Parametric);
        assert_eq!(p.bands[0].channel_mask, Some(1));
        assert_eq!(p.bands[1].channel_mask, Some(0));
        assert_eq!(p.preamp_db, -4.25);
        let bytes = std::fs::read(&file).unwrap();
        assert!(
            run(DspEqOp::RenamePreset(
                "custom:custom-17".into(),
                "   ".into()
            ))
            .is_err()
        );
        assert_eq!(std::fs::read(&file).unwrap(), bytes);
        for p in factory() {
            run(DspEqOp::DeletePreset(format!("builtin:{}", p.id))).unwrap();
        }
        assert_eq!(
            SettingsStore::load_or_default(&file, &cache)
                .unwrap()
                .snapshot()
                .audio_eq_built_in_presets,
            Some(vec![])
        );
        run(DspEqOp::RestoreBuiltinPresets).unwrap();
        run(DspEqOp::DeletePreset("custom:custom-17".into())).unwrap();
        let s = SettingsStore::load_or_default(&file, &cache)
            .unwrap()
            .snapshot();
        assert!(s.audio_eq_built_in_presets.is_none());
        assert_eq!(s.audio_eq_presets.len(), 1);
    }
}

pub(super) fn auto_target(m: &DspWorkspaceModel) -> f64 {
    target_for(&m.eq_bands, m.eq_mode, m.eq_sample_rate_hz)
}
fn target_for(bands: &[EqBandModel], mode: EqMode, hz: f64) -> f64 {
    let points = twilight_ui::workspaces::compute_composite_response(bands, 0., mode, hz, 256);
    let peak = points.iter().map(|p| p.db).fold(0.0, f64::max);
    if peak <= 0. {
        0.
    } else {
        ((-(peak + 0.5) * 10. + 0.5).floor() / 10.).max(-24.)
    }
}
pub(super) fn set_preamp(s: &mut tae::dsp::RackState, db: f64) {
    s.processing.eq_preamp = db;
    if let Some(n) = s
        .graph
        .nodes
        .iter_mut()
        .find(|n| n.node_type == tae::types::DspNodeType::Equalizer)
    {
        n.params.insert("preampDb".into(), db.into());
    }
}
impl TwilightDesktopApp {
    pub(super) fn toggle_eq_auto(&mut self, on: bool, cx: &mut Context<Self>) {
        let run = (|| -> anyhow::Result<_> {
            let rt = self
                .runtime
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("音频引擎不可用"))?;
            anyhow::ensure!(
                !self.dsp_draft.as_ref().is_some_and(|d| d.dirty()),
                "请先应用或还原当前效果链草稿"
            );
            let native = rt
                .app()
                .playback()
                .native()
                .ok_or_else(|| anyhow::anyhow!("音频引擎不可用"))?;
            let settings = rt.app().settings().snapshot();
            let old = settings.audio_eq_auto_preamp.unwrap_or_default();
            let base = native.dsp.rack_state();
            let mut next = base.clone();
            let model = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            let m = &model.dsp_workspace;
            let pre = m.eq_preamp_db;
            let db = if on {
                auto_target(m)
            } else {
                old.manual_db.unwrap_or(pre)
            };
            drop(model);
            set_preamp(&mut next, db);
            Ok(rt.app().save_eq_rack(
                &base,
                next,
                Some(twilight_core::eq_settings::AutoPreamp {
                    enabled: on,
                    manual_db: if on {
                        old.manual_db.or(Some(pre))
                    } else {
                        None
                    },
                }),
                None,
            )?)
        })();
        match run {
            Ok((state, ack)) => self.load_confirmed_rack(state, ack),
            Err(err) => {
                self.shared
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .dsp_workspace
                    .status_message = err.to_string()
            }
        };
        cx.notify();
    }
}

/// Once the desktop engine has restored the scene, reconcile stale imported headroom
/// before playback, using its actual output rate and without creating a UI workspace.
pub(crate) fn activate_eq_desktop(core: &twilight_core::AppCore) -> twilight_core::CoreResult<()> {
    if !core
        .settings()
        .snapshot()
        .audio_eq_auto_preamp
        .as_ref()
        .is_some_and(|p| p.enabled)
    {
        return Ok(());
    }
    let Some(n) = core.playback().native() else {
        return Ok(());
    };
    let base = n.dsp.rack_state();
    let p = &base.processing;
    let hz = n.engine.playback_info()?.output_info.actual_sample_rate;
    let mode = if p.eq_mode == "parametric" {
        EqMode::Parametric
    } else {
        EqMode::Graphic
    };
    let bands = p
        .eq_bands
        .iter()
        .map(super::dsp_rack_controller::projected_band)
        .collect::<Vec<_>>();
    let target = target_for(&bands, mode, if hz > 0 { hz as f64 } else { 48000. });
    if (p.eq_preamp - target).abs() >= 0.05 {
        let mut next = base.clone();
        set_preamp(&mut next, target);
        core.save_dsp_rack(&base, next)?;
    }
    Ok(())
}
#[cfg(test)]
mod activation_tests {
    use super::*;
    #[test]
    fn old_eq_preferences_import_only_when_modern_pair_is_absent() {
        let dir = tempfile::tempdir().unwrap();
        let app = twilight_core::AppCore::bootstrap(
            twilight_core::AppCorePaths::isolated(dir.path()),
            None,
            false,
        )
        .unwrap();
        app.db().write(|t|{t.execute("INSERT INTO app_kv_domains(domain,revision,payload_json,updated_at) VALUES ('eq-preferences',1,?1,0)",[r#"{"autoPreamp":true,"manualPreamp":-2.0}"#])?;Ok(())}).unwrap();
        drop(app);
        let app = twilight_core::AppCore::bootstrap(
            twilight_core::AppCorePaths::isolated(dir.path()),
            None,
            false,
        )
        .unwrap();
        assert_eq!(
            app.settings()
                .snapshot()
                .audio_eq_auto_preamp
                .unwrap()
                .manual_db,
            Some(-2.)
        );
        app.update_settings(|s| {
            s.audio_eq_auto_preamp = Some(twilight_core::eq_settings::AutoPreamp::default())
        })
        .unwrap();
        drop(app);
        let app = twilight_core::AppCore::bootstrap(
            twilight_core::AppCorePaths::isolated(dir.path()),
            None,
            false,
        )
        .unwrap();
        assert!(
            !app.settings()
                .snapshot()
                .audio_eq_auto_preamp
                .unwrap()
                .enabled
        );
    }
}
