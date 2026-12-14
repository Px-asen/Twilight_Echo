//! Native settings use the same acknowledged output route and DSP transactions as the HiFi drawer.
use twilight_core::{
    AppCore, AppLocale, CoreError, CoreResult, pick, playback::OutputChange, tae::types::OutputBackend,
};
use twilight_ui::workspaces::settings_workspace::{
    PlaybackSettingsCommand as Command, PlaybackSettingsModel as Model,
};
#[path="playback_dsd.rs"]
mod dsd;
#[path="playback_engine_settings.rs"]
mod engine;
#[path="playback_dsp_settings.rs"]
mod dsp_settings;

pub fn project(app: &AppCore, m: &mut Model) {
    let s = app.settings().snapshot();
    dsd::project(&s, &mut m.dsd);
    engine::project(&s, &mut m.engine);
    m.dsp.processing=serde_json::to_value(&s.audio_processing).unwrap_or_default();
    m.dsp.loudnorm=app.playback().loudnorm_status().into();
    let recovery=app.playback().audio_recovery_state();
    m.recovery.phase=serde_json::to_value(recovery.phase).unwrap().as_str().unwrap().into();
    m.recovery.kind=recovery.kind.and_then(|v|serde_json::to_value(v).ok()).and_then(|v|v.as_str().map(str::to_owned)).unwrap_or_default();
    m.recovery.busy=recovery.busy();m.recovery.available=recovery.engine_available;m.recovery.windows=recovery.windows_services_available;m.recovery.error=recovery.error.unwrap_or_default();
    for key in ["title","guide","unavailable","engine.title","engine.description","engine.action","windows.title","windows.description","windows.action","windows.confirm","windows.impact","cancel","diagnostics.description","diagnostics.action","phase.idle","phase.confirming","phase.restarting-engine","phase.restarting-services","phase.succeeded","phase.cancelled","phase.failed"] {
        m.recovery.copy.insert(key.into(),app.t(&format!("audioRecovery.{key}")));
    }
    for key in ["diagnostics.export.savedNotice","action.openFolder"] {
        m.recovery.copy.insert(key.into(),app.t(key));
    }
    m.recovery.copy.insert("diag.locale".into(), app.resolved_locale().tag().into());
    m.resume = serde_json::to_value(s.playback_resume_mode)
        .unwrap()
        .as_str()
        .unwrap()
        .into();
    m.previous = serde_json::to_value(s.previous_button_action)
        .unwrap()
        .as_str()
        .unwrap()
        .into();
    m.quality = serde_json::to_value(s.ncm_playback_quality)
        .unwrap()
        .as_str()
        .unwrap()
        .into();
    m.engine_available = app.playback().native().is_some();
    m.backend = match s.audio_output {
        OutputBackend::WasapiExclusive | OutputBackend::WasapiShared => "wasapi",
        ref b => b.as_str(),
    }
    .into();
    m.device = if twilight_core::tae::router::is_default_device_alias(&s.audio_device) {
        "auto".into()
    } else {
        s.audio_device
    };
    m.exclusive = s.audio_exclusive_mode;
    m.auto_release = s.audio_exclusive_auto_release;
    if let Some(snapshot)=app.playback().try_snapshot(){m.volume=snapshot.volume;}
    m.clip_guard = s.audio_processing.clip_guard;
    let t = &mut m.transitions;
    t.gapless = s.audio_processing.gapless;
    t.crossfade_seconds = s.audio_processing.crossfade_seconds;
    t.crossfade_curve = s.audio_processing.crossfade_curve;
    t.crossfade_content = s.audio_processing.crossfade_content;
    t.playback_policy = s
        .audio_output_config
        .device_parameters
        .get("playbackPolicy")
        .and_then(|v| v.as_str())
        .unwrap_or("bit-perfect-first")
        .into();
    t.continuity_sample_rate = s
        .audio_output_config
        .device_parameters
        .get("continuitySampleRate")
        .and_then(|v| v.as_u64())
        .unwrap_or(48000) as u32;
    project_automix(app, None, m);
}

fn project_automix(
    app: &AppCore,
    live_info: Option<&twilight_core::tae::PlaybackInfo>,
    m: &mut Model,
) {
    let s = app.settings().snapshot();
    let snap = app.playback().automix_snapshot(&s, live_info);
    let keys =
        twilight_core::tae::auto_mix_status_keys(&snap.phase, &snap.reason, &snap.strategy);
    let mut parts = Vec::new();
    let phase_str = app.t(&keys.phase);
    if !phase_str.is_empty() {
        parts.push(phase_str);
    }
    if let Some(ref strat_key) = keys.strategy {
        let strat_str = app.t(strat_key);
        if !strat_str.is_empty() {
            parts.push(strat_str);
        }
    }
    if snap.duration_seconds > 0.0 {
        parts.push(format!("{:.1}s", snap.duration_seconds));
    }
    if snap.stem_enhanced {
        let active = app.t("automix.stems.active");
        if !active.is_empty() {
            parts.push(active);
        }
    }
    if !keys.reason.is_empty() {
        let reason_str = app.t(&keys.reason);
        if !reason_str.is_empty() {
            parts.push(reason_str);
        }
    }
    m.recovery.copy.insert(
        "automix.snapshot".into(),
        serde_json::to_string(&snap).unwrap_or_default(),
    );
    m.recovery
        .copy
        .insert("automix.statusText".into(), parts.join(" · "));
    for key in [
        "automix.phase.off",
        "automix.phase.preparing",
        "automix.phase.ready",
        "automix.phase.mixing",
        "automix.phase.completed",
        "automix.phase.degraded",
        "automix.strategy.beat-aligned",
        "automix.strategy.content-boundary",
        "automix.strategy.release-boundary",
        "automix.strategy.tail-overlap",
        "automix.reason.waiting",
        "automix.reason.beats",
        "automix.reason.tempo",
        "automix.reason.boundary",
        "automix.reason.gapless",
        "automix.reason.transport",
        "automix.reason.range",
        "automix.reason.timeout",
        "automix.reason.source",
        "automix.reason.retrying",
        "automix.reason.cache",
        "automix.reason.decode",
        "automix.reason.model",
        "automix.reason.service",
        "automix.reason.unsuitable",
        "automix.reason.analysis",
        "automix.reason.failed",
        "automix.stems.active",
        "automix.stems.title",
        "automix.stems.description",
        "automix.stems.device",
        "automix.stems.deviceDescription",
        "automix.stems.deviceAuto",
        "automix.stems.checking",
        "automix.stems.missing",
        "automix.stems.cpuReady",
        "automix.stems.gpuReady",
        "automix.stems.deviceUnavailable",
        "automix.stems.pack_invalid",
        "automix.stems.runtime_unavailable",
        "automix.stems.probe_timeout",
        "automix.stems.resourceNotice",
        "automix.stems.refresh",
        "automix.stems.off",
        "automix.stems.cache.title",
        "automix.stems.cache.description",
        "automix.stems.install.button",
        "automix.stems.install.enableAfter",
        "automix.stems.install.enableDescription",
        "automix.stems.install.choose",
        "automix.stems.install.cancel",
        "automix.stems.install.pick",
        "automix.stems.install.selecting",
        "automix.stems.install.checking",
        "automix.stems.install.extracting",
        "automix.stems.install.verifying",
        "automix.stems.install.ready",
        "automix.stems.install.cancelled",
        "automix.stems.install.error.invalid_archive",
        "automix.stems.install.error.invalid_pack",
        "automix.stems.install.error.integrity",
        "automix.stems.install.error.disk_space",
        "automix.stems.install.error.runtime",
        "automix.stems.install.error.io",
        "automix.notice.cancel",
        "automix.djNotice.title",
        "automix.djNotice.description",
        "automix.djNotice.confirm",
    ] {
        m.recovery.copy.insert(key.into(), app.t(key));
    }
}
pub fn read(app: &AppCore) -> CoreResult<Model> {
    let mut model = Model::default();
    project(app, &mut model);
    model.loaded = true;
    if !model.engine_available {
        return Ok(model);
    }
    dsp_settings::catalog(app,&mut model.dsp);
    let c = app.playback().output_choices(app.settings())?;
    dsd::inventory(&c,&mut model.dsd);
    model.warning = c.warning.unwrap_or_default();
    model.exclusive_available = c.exclusive_available;
    model.devices = c.console_devices.iter().map(device_card_model).collect::<Result<_, _>>()?;
    model.backends = c
        .backends
        .into_iter()
        .filter(|b| b.available && matches!(b.id.as_str(), "wasapi" | "asio"))
        .map(|b| (b.id, b.label))
        .collect();
    if let Some(n) = app.playback().native() {
        let info = n.engine.playback_info()?;
        project_runtime(&info, &mut model);
        project_automix(app, Some(&info), &mut model);
    }
    Ok(model)
}

pub fn project_runtime(info: &twilight_core::tae::PlaybackInfo, m: &mut Model) {
    let locale = match m.recovery.copy.get("diag.locale").map(String::as_str) {
        Some("en-US") => AppLocale::EnUs,
        _ => AppLocale::ZhCn,
    };
    m.output_released = info.output_info.output_released;
    dsd::project_runtime(info,&mut m.dsd);
    dsp_settings::telemetry(info,&mut m.dsp);
    let t = &mut m.transitions;
    let reason = match info.crossfade_blocked_reason.as_str() {
        "disabled" => pick(locale, "未开启", "Off"),
        "dsd_path" => pick(locale, "DSD 不参与交叉淡化", "Crossfade is unavailable for DSD"),
        "playback_rate" => pick(locale, "变速播放时暂停交叉淡化", "Crossfade pauses at nonstandard playback speeds"),
        "no_preload" => pick(locale, "等待兼容的下一首", "Waiting for a compatible track"),
        "buffering" => pick(locale, "下一首正在缓冲", "Buffering the next track"),
        "cue" => pick(locale, "CUE 保留原始曲间边界和 pregap", "CUE playback preserves track boundaries and pregaps"),
        "live" => pick(locale, "现场内容保留原始曲间边界", "Live recordings preserve track boundaries"),
        "unknown_duration" => pick(locale, "时长未知，不进行交叉淡化", "Crossfade requires a known track duration"),
        "album" => pick(locale, "同专辑保留原始曲间边界", "Tracks on the same album play without crossfade"),
        "short_track" => pick(locale, "短曲保留原始曲间边界", "Short tracks play without crossfade"),
        v => v,
    };
    t.crossfade_status = if t.crossfade_seconds > 0. {
        let curve = if info.crossfade_curve == "equal-power" {
            pick(locale, "等功率", "Equal power")
        } else {
            pick(locale, "线性", "Linear")
        };
        let state = if info.crossfade_mix_active {
            pick(locale, "正在混合", "Mixing")
        } else {
            pick(locale, "等待交接", "Waiting for transition")
        };
        let seconds = info.crossfade_effective_seconds;
        match locale {
            AppLocale::EnUs => format!("{curve} · {state} · Available overlap: {seconds} s. {reason}").trim_end().into(),
            AppLocale::ZhCn => format!("{curve} · {state} · 可用重叠 {seconds} 秒。{reason}"),
        }
    } else {
        String::new()
    };
    let gapless: String = if !t.gapless || info.gapless_blocked_reason == "disabled" {
        pick(locale, "Gapless 已关闭", "Gapless playback is off").into()
    } else {
        match info.gapless_blocked_reason.as_str() {
            "dsd_path" => pick(locale, "DSD / DoP 路径不支持 gapless preload", "DSD / DoP does not support gapless preloading").into(),
            "typed_passthrough" => pick(locale, "Typed PCM passthrough 路径关闭 gapless", "Typed PCM passthrough disables gapless playback").into(),
            "crossfade" => pick(locale, "Crossfade 关闭 true gapless", "Crossfade disables true gapless playback").into(),
            "format_mismatch" => pick(locale, "相邻曲目格式不匹配，无法 promote", "Gapless playback requires matching track formats").into(),
            "" if info.gapless_active && info.preload_ready => {
                pick(locale, "Preload Ready：下一首已预解码", "Preload ready: next track decoded").into()
            }
            "" if info.gapless_active => pick(locale, "Gapless Active：预加载路径已就绪", "Gapless active: ready to preload").into(),
            "" => pick(locale, "Gapless 意图已开启", "Gapless playback enabled").into(),
            v => format!("{}{v}", pick(locale, "Gapless Blocked：", "Gapless blocked: ")),
        }
    };
    t.continuity_status = if info.source.is_empty() {
        String::new()
    } else if locale == AppLocale::EnUs {
        format!("Source: {} Hz / {} bit / {} ch · Output: {} Hz / {} bit / {} ch. {gapless}",
            info.source_sample_rate, info.source_bit_depth, info.source_channels,
            info.actual_sample_rate, info.actual_bit_depth, info.actual_channels)
    } else {
        format!(
            "来源：{} Hz / {} bit / {} 声道；实际：{} Hz / {} bit / {} 声道。{}",
            info.source_sample_rate,
            info.source_bit_depth,
            info.source_channels,
            info.actual_sample_rate,
            info.actual_bit_depth,
            info.actual_channels,
            gapless
        )
    };
    if let Some(raw) = m.recovery.copy.get("automix.snapshot").cloned()
        && let Ok(mut snap) =
            serde_json::from_str::<twilight_core::playback::AutoMixUiSnapshot>(&raw)
        && snap.mode != twilight_core::tae::types::AutoMixMode::Off
        && !info.auto_mix_state.is_empty()
    {
        if matches!(
            info.auto_mix_state.as_str(),
            "ready" | "mixing" | "completed"
        ) || (info.auto_mix_state == "preparing" && snap.phase != "ready")
            || (info.auto_mix_state == "degraded"
                && !info.auto_mix_reason.is_empty()
                && snap.phase != "preparing")
        {
            snap.phase = info.auto_mix_state.clone();
            snap.reason = info.auto_mix_reason.clone();
        }
        snap.strategy = info.auto_mix_strategy.clone();
        snap.duration_seconds = info.auto_mix_duration_seconds;
        snap.stem_enhanced = info.auto_mix_stem_enhanced;
        let keys =
            twilight_core::tae::auto_mix_status_keys(&snap.phase, &snap.reason, &snap.strategy);
        let mut parts = Vec::new();
        if let Some(p) = m.recovery.copy.get(&keys.phase).filter(|s| !s.is_empty()) {
            parts.push(p.clone());
        }
        if let Some(ref sk) = keys.strategy
            && let Some(s) = m.recovery.copy.get(sk).filter(|s| !s.is_empty())
        {
            parts.push(s.clone());
        }
        if snap.duration_seconds > 0.0 {
            parts.push(format!("{:.1}s", snap.duration_seconds));
        }
        if snap.stem_enhanced
            && let Some(a) = m
                .recovery
                .copy
                .get("automix.stems.active")
                .filter(|s| !s.is_empty())
        {
            parts.push(a.clone());
        }
        if !keys.reason.is_empty()
            && let Some(r) = m.recovery.copy.get(&keys.reason).filter(|s| !s.is_empty())
        {
            parts.push(r.clone());
        }
        if let Ok(json) = serde_json::to_string(&snap) {
            m.recovery.copy.insert("automix.snapshot".into(), json);
        }
        m.recovery
            .copy
            .insert("automix.statusText".into(), parts.join(" · "));
    }
    project_output_diagnostics(info, m, locale);
}

fn project_output_diagnostics(info: &twilight_core::tae::PlaybackInfo, m: &mut Model, locale: AppLocale) {
    use twilight_core::i18n::{has_message, translate, translate_with};
    let o = &info.output_info;
    fn first<'a>(a: &'a str, b: &'a str) -> &'a str {
        if !a.trim().is_empty() { a.trim() } else { b.trim() }
    }
    let code = first(&o.perfect_reason_code, &info.perfect_reason_code);
    let raw = first(&o.perfect_reason, &info.perfect_reason);
    let msg = |part: &str| -> String {
        if let Some(node) = code.strip_prefix("dsp_node_") {
            let name_key = format!("audio.dspNode.{node}");
            let name = if has_message(&name_key) {
                translate(locale, &name_key)
            } else {
                node.to_owned()
            };
            return translate_with(
                locale,
                &format!("audio.reason.dsp_node.{part}"),
                &[("node", twilight_core::i18n::MessageArg::from(name))]
                    .into_iter()
                    .collect(),
            );
        }
        if code.is_empty() {
            return String::new();
        }
        let k = format!("audio.reason.{code}.{part}");
        if has_message(&k) {
            translate(locale, &k)
        } else {
            String::new()
        }
    };

    let perfect = o.source_exact && o.output_perfect;
    let reason_label = if perfect {
        pick(locale, "已达成 Source Exact 与 Output Perfect 直通", "Source Exact and Output Perfect passthrough active").to_string()
    } else {
        let lbl = msg("label");
        first(&lbl, first(&o.capability_reason, raw)).to_string()
    };
    let reason_explain = if perfect {
        pick(locale, "输入音频未经重采样与混音器改写，以原生格式送达音频设备。",
            "Audio reaches your device in its original format without resampling or mixer changes.").to_string()
    } else {
        let exp = msg("explain");
        first(&exp, &o.capability_reason).to_string()
    };
    let reason_fix = if perfect {
        String::new()
    } else {
        msg("fix")
    };

    let active = !info.source.is_empty();
    let chain = if active {
        format!(
            "{} {} Hz / {} bit / {} ch → {} {} Hz / {} bit / {} ch{}",
            pick(locale, "输入", "Input"),
            info.source_sample_rate,
            info.source_bit_depth,
            info.source_channels,
            pick(locale, "输出", "Output"),
            info.actual_sample_rate,
            info.actual_bit_depth,
            info.actual_channels,
            if info.dsp_active { pick(locale, "（DSP 处理中）", " (DSP active)") } else { "" }
        )
    } else {
        pick(locale, "暂无活动播放会话，开始播放后显示实时信号链裁决。", "Start playback to see the live signal path.").to_string()
    };
    let buf_frames = if o.buffer_size_frames > 0 {
        o.buffer_size_frames
    } else {
        info.buffer_size_frames
    };
    let latency_ms = if o.latency_ms > 0.0 {
        o.latency_ms
    } else {
        info.latency_ms
    };
    let latency = match locale {
        AppLocale::ZhCn => format!("缓冲 {buf_frames} 帧 · 输出延迟 {latency_ms:.1} ms"),
        AppLocale::EnUs => format!("Buffer: {buf_frames} frames · Output latency: {latency_ms:.1} ms"),
    };
    let diag = &o.diagnostics;
    let underrun = if locale == AppLocale::EnUs {
        format!("Underruns: {} this session / {} total · Drops: {} · XRuns: {} · Recoveries: {}",
            diag.session_underrun_count, diag.lifetime_underrun_count, diag.session_buffer_drop_count,
            diag.driver_xrun_count, diag.session_recovery_count)
    } else { format!(
        "Underrun：本会话 {} / 累计 {} · 丢帧：{} · XRun：{} · 恢复：{}",
        diag.session_underrun_count,
        diag.lifetime_underrun_count,
        diag.session_buffer_drop_count,
        diag.driver_xrun_count,
        diag.session_recovery_count,
    ) };
    let perf = &o.render_performance;
    let telemetry = if locale == AppLocale::EnUs {
        format!("Callbacks: {} · Deadline load: {:.1}% · Missed deadlines: {}",
            perf.callback_count, perf.callback_deadline_load_percent, perf.deadline_miss_count)
    } else { format!(
        "回调 {} 次 · 截止负载 {:.1}% · 超时 {} 次",
        perf.callback_count, perf.callback_deadline_load_percent, perf.deadline_miss_count
    ) };
    let backend = first(&o.actual_backend, first(&o.backend, &info.actual_backend));
    let device = first(
        &o.actual_device_name,
        first(&o.device_name, &info.output_device),
    );
    let access = if o.access_mode.is_empty() {
        if o.exclusive { "exclusive" } else { "shared" }
    } else {
        o.access_mode.as_str()
    };
    let provider = format!(
        "{} {} · {} {} · {} {}{}",
        pick(locale, "后端", "Backend:"),
        if backend.is_empty() { "auto" } else { backend },
        pick(locale, "访问", "Access:"),
        access,
        pick(locale, "设备", "Device:"),
        if device.is_empty() { pick(locale, "默认设备", "Default device") } else { device },
        if o.provider_implementation.is_empty() {
            String::new()
        } else {
            format!(" · {} {}", pick(locale, "实现", "Implementation:"), o.provider_implementation)
        }
    );

    m.recovery.copy.insert("diag.active".into(), active.to_string());
    m.recovery.copy.insert("diag.perfect".into(), perfect.to_string());
    m.recovery.copy.insert("diag.outputReleased".into(), o.output_released.to_string());
    m.recovery.copy.insert("diag.reasonLabel".into(), reason_label);
    m.recovery.copy.insert("diag.reasonExplain".into(), reason_explain);
    m.recovery.copy.insert("diag.reasonFix".into(), reason_fix);
    m.recovery.copy.insert("diag.chainText".into(), chain);
    m.recovery.copy.insert("diag.latencyText".into(), latency);
    m.recovery.copy.insert("diag.underrunText".into(), underrun);
    m.recovery.copy.insert("diag.telemetryText".into(), telemetry);
    m.recovery.copy.insert("diag.providerText".into(), provider);
}
pub fn apply(app: &AppCore, command: &Command) -> CoreResult<()> {
    match command {
        Command::Select(key, value)
            if matches!(
                key.as_str(),
                "playbackResumeMode" | "previousButtonAction" | "ncmPlaybackQuality"
            ) =>
        {
            app.try_update_settings(|s| {
                twilight_core::settings_commands::set_playback_choice(s, key, value)
            })?;
        }
        Command::Select(key, value) if key == "device" => {
            app.playback()
                .edit_output(app.settings(), Some(value), None)?
        }
        Command::Select(key, value) if key == "backend" => {
            let b = match value.as_str() {
                "wasapi" => OutputBackend::Wasapi,
                "asio" => OutputBackend::Asio,
                _ => return Err(CoreError::invalid_arg("此平台没有该输出后端")),
            };
            app.playback()
                .edit_output_parameter(app.settings(), OutputChange::Backend(b))?;
        }
        Command::Exclusive(on) => app.playback().confirm_exclusive(app.settings(), *on)?,
        Command::AutoRelease(on) => app
            .playback()
            .edit_output_parameter(app.settings(), OutputChange::ExclusiveAutoRelease(*on))?,
        Command::Select(key, value) if key == "playbackPolicy" => app
            .playback()
            .edit_output_parameter(app.settings(), OutputChange::PlaybackPolicy(value.clone()))?,
        Command::Select(key, value) if key == "continuitySampleRate" => {
            app.playback().edit_output_parameter(
                app.settings(),
                OutputChange::ContinuitySampleRate(
                    value
                        .parse()
                        .map_err(|_| CoreError::invalid_arg("采样率必须是整数"))?,
                ),
            )?
        }
        Command::Gapless(_) | Command::CrossfadeSeconds(_) => apply_transition(app, command)?,
        Command::Number(k,_) | Command::Select(k,_) if k.starts_with("dsp.") => dsp_settings::apply(app,command)?,
        Command::Dsp(_)=>dsp_settings::apply(app,command)?,
        Command::Number(_,_) | Command::WasapiPushMode(_) => engine::apply(app,command)?,
        Command::Select(key,_) if matches!(key.as_str(),"preferredBufferSize"|"routingMode") => engine::apply(app,command)?,
        Command::DsdRouteEnabled(_) | Command::DsdRouteUpsampling(_) | Command::DsdRouteStrict(_) => dsd::apply(app,command)?,
        Command::Select(key,_) if matches!(key.as_str(),"dsdOutputMode"|"dsdRouteBackend"|"dsdRouteDevice"|"pcmToDsdMode") => dsd::apply(app,command)?,
        Command::Select(key, _)
            if matches!(key.as_str(), "crossfadeCurve" | "crossfadeContent") =>
        {
            apply_transition(app, command)?
        }
        Command::Select(key, value) if key == "autoMixMode" => {
            use twilight_core::tae::types::AutoMixMode;
            let mode = match value.as_str() {
                "off" => AutoMixMode::Off,
                "natural" => AutoMixMode::SmartTransition,
                "dj" => AutoMixMode::AiDJ,
                _ => return Err(CoreError::invalid_arg("无效的 AutoMix 模式")),
            };
            let prev_mode = app.settings().snapshot().auto_mix_mode;
            if let Some(n) = app.playback().native() {
                n.engine.set_automix_mode(mode.as_wire())?;
            }
            if let Err(err) = app.try_update_settings(|s| {
                s.auto_mix_mode = mode;
                Ok(())
            }) {
                if let Some(n) = app.playback().native() {
                    let _ = n.engine.set_automix_mode(prev_mode.as_wire());
                }
                return Err(err);
            }
        }
        Command::Select(key, value) if key == "autoMixStemMode" => {
            if !matches!(value.as_str(), "auto" | "off") {
                return Err(CoreError::invalid_arg("无效的分轨增强模式"));
            }
            app.try_update_settings(|s| {
                s.auto_mix_stem_mode = value.clone();
                Ok(())
            })?;
        }
        Command::Select(key, value) if key == "autoMixStemDevice" => {
            if !matches!(value.as_str(), "auto" | "gpu" | "cpu") {
                return Err(CoreError::invalid_arg("无效的分轨计算设备"));
            }
            app.try_update_settings(|s| {
                s.auto_mix_stem_device = value.clone();
                Ok(())
            })?;
        }
        Command::Select(key, value) if key == "autoMixStemCacheMiB" => {
            let mib: u32 = value
                .parse()
                .map_err(|_| CoreError::invalid_arg("无效的分轨缓存容量"))?;
            if !matches!(mib, 0 | 256 | 512 | 1024 | 2048) {
                return Err(CoreError::invalid_arg("无效的分轨缓存容量"));
            }
            app.try_update_settings(|s| {
                s.auto_mix_stem_cache_mib = mib;
                Ok(())
            })?;
        }
        Command::Select(key, _) if key == "autoMixStemProbe" => {
            let _ = app.playback().probe_automix_stems();
        }
        Command::Select(key, value) if key == "autoMixStemInstallStart" => {
            let payload: serde_json::Value = serde_json::from_str(value)
                .map_err(|_| CoreError::invalid_arg("无效的分轨包安装参数"))?;
            let path = payload["path"]
                .as_str()
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(std::path::PathBuf::from)
                .ok_or_else(|| CoreError::invalid_arg("请选择分轨包 ZIP 文件"))?;
            let enable_after = payload["enableAfter"].as_bool().unwrap_or(true);
            let _ = app.playback().start_automix_stem_install(
                path,
                std::sync::Arc::clone(app.settings()),
                enable_after,
            );
        }
        Command::Select(key, _) if key == "autoMixStemInstallCancel" => {
            let _ = app.playback().cancel_automix_stem_install();
        }
        Command::Select(key, _) if key == "autoMixStemInstallDismiss" => {
            app.playback().dismiss_automix_stem_install();
        }
        Command::Select(key, _) if key == "autoMixStemCacheClear" => {
            let _ = app.playback().clear_automix_stem_cache()?;
        }
        Command::ClipGuard(on) => {
            let n = app
                .playback()
                .native()
                .ok_or_else(|| CoreError::NotFound("音频引擎尚未就绪".into()))?;
            let base = n.dsp.rack_state();
            let mut next = base.clone();
            next.processing.clip_guard = *on;
            app.save_dsp_rack(&base, next)?;
        }
        Command::Volume(value) => {
            app.playback().set_volume(value.clamp(0., 1.))?;
        }
        Command::Refresh => {
            let _ = app.playback().ensure_automix_capabilities();
        }
        _ => return Err(CoreError::invalid_arg("未知播放设置操作")),
    }
    Ok(())
}

fn apply_transition(app: &AppCore, command: &Command) -> CoreResult<()> {
    let n = app
        .playback()
        .native()
        .ok_or_else(|| CoreError::NotFound("音频引擎尚未就绪".into()))?;
    let base = n.dsp.rack_state();
    let mut draft = base.clone();
    match command {
        Command::Gapless(on) => draft.processing.gapless = *on,
        Command::CrossfadeSeconds(value) if value.is_finite() => {
            draft.processing.crossfade_seconds = value.clamp(0., 12.)
        }
        Command::Select(key, value)
            if key == "crossfadeCurve" && matches!(value.as_str(), "linear" | "equal-power") =>
        {
            draft.processing.crossfade_curve = value.clone()
        }
        Command::Select(key, value)
            if key == "crossfadeContent"
                && matches!(value.as_str(), "conservative" | "all" | "live") =>
        {
            draft.processing.crossfade_content = value.clone()
        }
        _ => return Err(CoreError::invalid_arg("无效的歌曲衔接设置")),
    }
    app.save_dsp_rack(&base, draft)?;
    Ok(())
}

#[cfg(test)]
mod diagnostic_tests {
    use super::*;

    #[test]
    fn project_runtime_populates_output_diagnostic_panel_copy_keys() {
        let mut model = Model::default();
        let mut info = twilight_core::tae::PlaybackInfo {
            source: "file:///music/test.flac".into(),
            source_sample_rate: 96_000,
            source_bit_depth: 24,
            source_channels: 2,
            actual_sample_rate: 96_000,
            actual_bit_depth: 24,
            actual_channels: 2,
            dsp_active: false,
            ..Default::default()
        };
        info.output_info.source_exact = true;
        info.output_info.output_perfect = true;
        info.output_info.buffer_size_frames = 512;
        info.output_info.latency_ms = 5.3;
        project_runtime(&info, &mut model);
        assert_eq!(model.recovery.copy.get("diag.active").map(String::as_str), Some("true"));
        assert_eq!(model.recovery.copy.get("diag.perfect").map(String::as_str), Some("true"));
        assert!(model.recovery.copy.get("diag.chainText").is_some_and(|s| s.contains("96000 Hz")));
        assert!(model.recovery.copy.get("diag.latencyText").is_some_and(|s| s.contains("512 帧")));

        model.recovery.copy.insert("diag.locale".into(), "en-US".into());
        model.transitions.crossfade_seconds = 2.;
        info.crossfade_blocked_reason = "buffering".into();
        project_runtime(&info, &mut model);
        assert_eq!(model.recovery.copy["diag.latencyText"], "Buffer: 512 frames · Output latency: 5.3 ms");
        assert!(model.recovery.copy["diag.chainText"].contains("Input 96000 Hz"));
        assert!(model.transitions.crossfade_status.contains("Buffering the next track"));
        assert!(model.transitions.continuity_status.contains("Output: 96000 Hz"));

        info.output_info.output_perfect = false;
        info.output_info.perfect_reason_code = "dsp_node_equalizer".into();
        project_runtime(&info, &mut model);
        assert_eq!(model.recovery.copy.get("diag.perfect").map(String::as_str), Some("false"));
        assert!(!model.recovery.copy.get("diag.reasonLabel").unwrap().is_empty());
    }
}

/// Project advertisements rather than the format of the currently playing track.
pub(super) fn device_card_model(device: &twilight_core::tae::types::AudioDeviceOption) -> serde_json::Result<serde_json::Value> {
    let (dop, native) = device.capability_states();
    let mut card=serde_json::to_value(device)?;
    card["dopSupportState"]=dop.into();
    card["nativeDsdSupportState"]=native.into();
    Ok(card)
}
