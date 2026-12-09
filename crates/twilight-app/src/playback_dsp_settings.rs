//! The settings panel commits the same complete, acknowledged rack used by the DSP workbench.
use serde_json::json;
use twilight_core::{
    AppCore, CoreError, CoreResult,
    tae::{self, DspNode, DspNodeType as T, PlaybackInfo},
};
use twilight_ui::workspaces::settings_workspace::{
    DspSetting as D, PlaybackDspSettingsModel as M, PlaybackSettingsCommand as C,
};
pub(super) fn catalog(app: &AppCore, m: &mut M) {
    let pb = app.playback();
    let Some(n) = pb.native() else { return };
    m.vst_enabled = n.vst3.is_enabled();
    m.vst_helpers = n.vst3.helpers_present();
    m.vst_roots = pb
        .vst3_scan_roots()
        .iter()
        .map(|p| p.display().to_string())
        .collect();
    let entries = pb.vst3_entries();
    m.vst_entries = entries.len();
    m.vst_quarantined = entries.iter().filter(|e| e.quarantined).count();
}
pub(super) fn telemetry(i: &PlaybackInfo, m: &mut M) {
    m.input = {
        let mut parts = vec![if i.codec.is_empty() {
            "PCM".into()
        } else {
            i.codec.clone()
        }];
        if i.source_bit_depth > 0 {
            parts.push(format!("{}bit", i.source_bit_depth));
        }
        if i.source_sample_rate > 0 {
            parts.push(format!(
                "{}kHz",
                (i.source_sample_rate as f64 / 100.).round() / 10.
            ));
        }
        parts.join(" ")
    };
    m.processing_active = i.dsp_active;
    let o = &i.output_info;
    let backend = if o.actual_backend.is_empty() {
        &i.actual_backend
    } else {
        &o.actual_backend
    };
    m.output = if o.access_mode.is_empty() {
        backend.clone()
    } else {
        format!("{backend} · {}", o.access_mode)
    };
    let mut parts = Vec::new();
    if !o.actual_output_format.is_empty() {
        parts.push(o.actual_output_format.clone());
    }
    let first = |vals: [u32; 3]| vals.into_iter().find(|v| *v > 0);
    if let Some(rate) = first([
        o.actual_sample_rate,
        o.output_sample_rate,
        i.actual_sample_rate,
    ]) {
        parts.push(format!("{rate} Hz"));
    }
    if let Some(bits) = first([o.actual_bit_depth, o.output_bit_depth, i.actual_bit_depth]) {
        parts.push(format!("{bits} bit"));
    }
    if let Some(ch) = first([o.actual_channels, i.actual_channels, 0]) {
        parts.push(format!("{ch} ch"));
    }
    m.output_format = if parts.is_empty() {
        "未开始播放".into()
    } else {
        parts.join(" · ")
    };
}
fn invalid() -> CoreError {
    CoreError::invalid_arg("无效的 DSP 设置")
}
fn master(r: &mut tae::dsp::RackState, on: bool) {
    r.processing.dsp_enabled = on;
    r.processing.direct_mode = !on;
    r.graph.bypass_all = !on;
    r.graph.enabled = on;
}
fn classic(
    r: &mut tae::dsp::RackState,
    kind: T,
    on: bool,
    params: serde_json::Value,
) -> CoreResult<()> {
    let pos = r.graph.nodes.iter().position(|n| n.node_type == kind);
    let n = if let Some(pos) = pos {
        &mut r.graph.nodes[pos]
    } else {
        if !on {
            return Ok(());
        }
        let id = match kind {
            T::Equalizer => "equalizer",
            T::Crossfeed => "crossfeed",
            T::ReplayGain => "replay-gain",
            T::Convolver => "convolver",
            T::LoudnessMeter => "meter",
            _ => return Err(invalid()),
        };
        let mut new_id = id.to_owned();
        let mut number = 1;
        while r.graph.nodes.iter().any(|n| n.id == new_id) {
            number += 1;
            new_id = format!("{id}-{number}");
        }
        let node: DspNode =
            serde_json::from_value(json!({"id":new_id,"type":kind,"enabled":on,"params":{}}))?;
        r.graph.nodes.push(node);
        r.graph.nodes.last_mut().unwrap()
    };
    n.enabled = on;
    n.bypassed = !on;
    if let Some(obj) = params.as_object() {
        for (k, v) in obj {
            n.params.insert(k.clone(), v.clone());
        }
    }
    Ok(())
}
pub(super) fn apply(app: &AppCore, command: &C) -> CoreResult<()> {
    let pb = app.playback();
    let n = pb
        .native()
        .ok_or_else(|| CoreError::NotFound("音频引擎尚未就绪".into()))?;
    if let C::Dsp(d) = command {
        match d {
            D::VstEnabled(on) => {
                let previous = n.vst3.is_enabled();
                n.vst3.set_enabled_checked(*on)?;
                let rack = n.dsp.rack_state();
                if rack
                    .graph
                    .nodes
                    .iter()
                    .any(|node| node.node_type == T::Vst3Plugin)
                {
                    let mut graph = rack.graph.clone();
                    // Restore authored bypass flags when re-enabling. The runtime projection
                    // may have marked a node bypassed because the VST3 host was disabled.
                    if *on && let Some(stored) = app.settings().snapshot().dsp_rack_graph {
                        for node in &mut graph.nodes {
                            if node.node_type == T::Vst3Plugin
                                && node.params.contains_key("vst3BypassReason")
                                && let Some(saved) = stored.nodes.iter().find(|x| x.id == node.id)
                            {
                                node.bypassed = saved.bypassed;
                                node.params.remove("vst3BypassReason");
                            }
                        }
                    }
                    if let Err(e) = n.dsp.apply_state(rack.processing.clone(), graph, true) {
                        n.vst3.set_enabled_checked(previous)?;
                        n.dsp.apply_state(rack.processing, rack.graph, true)?;
                        return Err(e.into());
                    }
                }
                return Ok(());
            }
            D::AddVstRoot(p) => {
                if !p.is_dir() {
                    return Err(CoreError::invalid_arg("VST3 搜索目录不存在"));
                }
                n.vst3.edit_root_checked(p, true)?;
                return Ok(());
            }
            D::RemoveVstRoot(p) => {
                n.vst3.edit_root_checked(p, false)?;
                return Ok(());
            }
            D::RescanVst => {
                if !n.vst3.helpers_present() {
                    return Err(CoreError::NotFound("缺少 VST3 扫描或宿主组件".into()));
                }
                if !n.vst3.is_enabled() {
                    return Err(invalid());
                }
                let errors = n
                    .vst3
                    .scan_all_discovered()
                    .into_iter()
                    .filter_map(|(p, r)| r.err().map(|e| format!("{}: {e}", p.display())))
                    .collect::<Vec<_>>();
                if !errors.is_empty() {
                    return Err(CoreError::Conflict(errors.join("；")));
                }
                return Ok(());
            }
            _ => {}
        }
    }
    let base = n.dsp.rack_state();
    let mut r = base.clone();
    let mut eq = false;
    let mut cross = false;
    let mut rg = false;
    let mut ir = false;
    let mut fft = false;
    match command {
        C::Dsp(D::Master(on)) => master(&mut r, *on),
        C::Dsp(D::Bypass) => master(&mut r, false),
        C::Dsp(D::HeadphonePreset) => {
            master(&mut r, true);
            r.processing.eq_enabled = false;
            r.processing.crossfeed_enabled = true;
            r.processing.crossfeed_strength = 0.4;
            eq = true;
            cross = true;
        }
        C::Dsp(D::DynamicPreset) => {
            master(&mut r, true);
            r.processing.eq_enabled = true;
            r.processing.crossfeed_enabled = false;
            eq = true;
            cross = true;
        }
        C::Dsp(D::Eq(on)) => {
            master(&mut r, true);
            r.processing.eq_enabled = *on;
            eq = true;
        }
        C::Dsp(D::Crossfeed(on)) => {
            master(&mut r, true);
            r.processing.crossfeed_enabled = *on;
            cross = true;
        }
        C::Dsp(D::Convolver(on)) => {
            master(&mut r, true);
            r.processing.convolver_enabled = *on;
            ir = true;
        }
        C::Dsp(D::SetIr(path)) => {
            if !path
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|ext| {
                    ["wav", "flac", "aiff", "aif"]
                        .iter()
                        .any(|ok| ext.eq_ignore_ascii_case(ok))
                })
            {
                return Err(CoreError::invalid_arg(
                    "请选择 WAV、FLAC 或 AIFF 脉冲响应文件",
                ));
            }
            if !path.is_file() {
                return Err(CoreError::NotFound("找不到所选的脉冲响应文件".into()));
            }
            master(&mut r, true);
            r.processing.convolver_enabled = true;
            r.processing.convolver_ir_path = path.display().to_string();
            ir = true;
        }
        C::Dsp(D::ResetIr) => {
            r.processing.convolver_enabled = false;
            r.processing.convolver_ir_path.clear();
            ir = true;
        }
        C::Dsp(D::Fft(on)) => {
            r.processing.fft_enabled = *on;
            fft = true;
        }
        C::Dsp(D::ReplayClip(on)) => {
            master(&mut r, true);
            r.processing.replay_gain_clip = *on;
            rg = true;
        }
        C::Select(k, v) => match k.as_str() {
            "dsp.replay" => {
                r.processing.volume_normalization = serde_json::from_value(json!(v))?;
                rg = true;
            }
            "dsp.dsd-rate" if matches!(v.as_str(), "pcm-fallback" | "exact" | "downrate") => {
                r.processing.dsd_rate_policy = v.clone()
            }
            "dsp.sacd" if matches!(v.as_str(), "auto" | "stereo" | "multichannel") => {
                r.processing.sacd_program_mode = v.clone()
            }
            "dsp.fft"
                if matches!(
                    v.as_str(),
                    "64" | "128" | "256" | "512" | "1024" | "2048" | "4096" | "8192"
                ) =>
            {
                r.processing.fft_resolution = v.parse().map_err(|_| invalid())?
            }
            _ => return Err(invalid()),
        },
        C::Number(k, v) if v.is_finite() => match k.as_str() {
            "dsp.strength" => {
                r.processing.crossfeed_strength = v.clamp(0., 100.) / 100.;
                cross = true;
            }
            "dsp.delay" => {
                r.processing.crossfeed_delay_ms = v.clamp(0.05, 2.);
                cross = true;
            }
            "dsp.cutoff" => {
                r.processing.crossfeed_cutoff_hz = v.clamp(80., 4000.);
                cross = true;
            }
            "dsp.preamp" => {
                r.processing.replay_gain_preamp = v.clamp(-12., 12.);
                rg = true;
            }
            "dsp.fallback" => {
                r.processing.replay_gain_fallback = v.clamp(-12., 12.);
                rg = true;
            }
            _ => return Err(invalid()),
        },
        _ => return Err(invalid()),
    }
    let p = r.processing.clone();
    if eq {
        let params = if r.graph.nodes.iter().any(|n| n.node_type == T::Equalizer) {
            json!({})
        } else {
            json!({"mode":p.eq_mode,"preampDb":p.eq_preamp,"bands":p.eq_bands})
        };
        classic(&mut r, T::Equalizer, p.eq_enabled, params)?;
    }
    if cross {
        classic(
            &mut r,
            T::Crossfeed,
            p.crossfeed_enabled,
            json!({"strength":p.crossfeed_strength,"delayMs":p.crossfeed_delay_ms,"cutoffHz":p.crossfeed_cutoff_hz,"algorithm":p.crossfeed_algorithm}),
        )?;
    }
    if rg {
        classic(
            &mut r,
            T::ReplayGain,
            p.volume_normalization != tae::ReplayGainMode::Off,
            json!({"mode":p.volume_normalization,"preampDb":p.replay_gain_preamp,"fallbackDb":p.replay_gain_fallback,"clip":p.replay_gain_clip}),
        )?;
    }
    if ir {
        if matches!(command, C::Dsp(D::SetIr(_) | D::ResetIr))
            && let Some(node) = r
                .graph
                .nodes
                .iter_mut()
                .find(|n| n.node_type == T::Convolver)
        {
            node.params.remove("impulseAssetId");
            node.params.remove("impulseResponseAssetId");
        }
        classic(
            &mut r,
            T::Convolver,
            p.convolver_enabled,
            json!({"impulseResponsePath":p.convolver_ir_path,"wet":p.convolver_wet,"dry":p.convolver_dry}),
        )?;
    }
    if fft
        && let Some(node) = r
            .graph
            .nodes
            .iter_mut()
            .find(|n| n.node_type == T::LoudnessMeter)
    {
        node.enabled = p.fft_enabled;
    }
    app.save_dsp_rack(&base, r)?;
    Ok(())
}
