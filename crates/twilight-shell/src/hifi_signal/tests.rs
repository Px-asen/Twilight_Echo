use super::*;
use twilight_core::tae::types::*;

#[test]
fn sdm_reports_the_wire_format_separately_from_the_pcm_decoder() {
    let mut deck = HifiPanelState::default();
    let mut info: PlaybackInfo = serde_json::from_value(serde_json::json!({
        "codec":"flac", "sourceSampleRate":44100, "sourceBitDepth":24,
        "decodedSampleFormat":"float32", "decodedChannels":2,
        "outputInfo":{"dsdMode":"dop", "isDsd":true, "actualDsdRate":128,
            "dsdConversion":"pcm-to-dsd", "actualOutputFormat":"int24", "actualChannels":2}
    })).unwrap();
    let processing = AudioProcessingSettings::default();
    deck.project_signal(&info, "flac", &processing, true, AppLocale::ZhCn, None, "native");
    assert!(deck.output_chain_summary.contains("float32 2ch -> SDM DSD128 (DoP)"));
    assert!(deck.chips.iter().any(|chip| chip.label == "SDM · DSD128 · DoP"));
    assert!(!deck.signal.dsd_passthrough);
    info.output_info = serde_json::from_value(serde_json::json!({
        "dsdMode":"pcm", "dsdConversion":"pcm-fallback",
        "dsdConversionReason":"pcm_to_dsd_transport_unavailable"
    })).unwrap();
    deck.project_signal(&info, "flac", &processing, false, AppLocale::ZhCn, None, "native");
    assert!(deck.chips.iter().any(|chip| chip.label == "SDM · 已回退 PCM"));
    assert!(deck.signal.dsd.contains("Native DSD 或 DoP"));
    assert!(!deck.output_chain_summary.contains("DSD128"));
}

#[test]
fn peq_status_follows_processing_not_the_switch_or_other_effects() {
    let mut deck = HifiPanelState::default();
    let p = AudioProcessingSettings { eq_enabled: true, ..Default::default() };
    let mut info = PlaybackInfo {
        is_dsd: true,
        dsd_mode: "pcm".into(),
        dsp_active: true,
        ..Default::default()
    };
    deck.project_signal(&info, "dsf", &p, false, AppLocale::ZhCn, None, "native");
    assert!(deck.signal.engaged && !deck.signal.eq_active);
    info.eq_active = true;
    deck.project_signal(&info, "dsf", &p, false, AppLocale::ZhCn, None, "native");
    assert!(deck.signal.eq_active && !deck.signal.dsd_passthrough);
    for mode in ["native", "dop"] {
        info.dsd_mode = mode.into();
        deck.project_signal(&info, "dsf", &p, false, AppLocale::ZhCn, None, "native");
        assert!(deck.signal.dsd_passthrough && !deck.signal.engaged && !deck.signal.eq_active);
        assert!(!deck.chips.iter().any(|chip| chip.label == "DSP"));
    }
    info.source_bit_depth = 24;
    deck.project_signal(&info, "flac", &p, false, AppLocale::ZhCn, None, "native");
    assert!(deck.signal.eq_active && !deck.signal.dsd_passthrough);
}

#[test]
fn numbers_and_status_badges_require_measured_evidence() {
    let info:PlaybackInfo=serde_json::from_value(serde_json::json!({
      "codec":"flac","sourceSampleRate":96000,"sourceBitDepth":24,"decodedSampleFormat":"fltp","decodedChannels":2,
      "outputInfo":{"actualBackend":"wasapi","actualOutputFormat":"s24_3le","actualBitDepth":24,"actualChannels":2,
          "sourceExact":true,"supportsOutputPerfect":true,"outputPerfect":false,"accessMode":"shared","resampled":true,"perfectReasonCode":"volume_not_unity","perfectReason":"test driver detail",
          "latencyInfo":{"bufferLatencyMs":7.5,"outputLatencyMs":2.5,"totalLatencyMs":10},"bufferSizeFrames":720,
          "diagnostics":{"sessionUnderrunCount":13,"sessionBufferDropCount":4,"driverRestartCount":2,"deviceLostCount":1,"sessionRecoveryCount":3,"driverXrunCount":8}},
      "gaplessActive":true,"preloadReady":true,"dspActive":false})).unwrap();
    let mut deck = HifiPanelState::default();
    let p = AudioProcessingSettings {
        dsp_enabled: true,
        gapless: true,
        ..Default::default()
    };
    deck.project_signal(&info, "flac", &p, false, AppLocale::ZhCn, None, "soxrVhq");
    assert_eq!(
        deck.output_chain_summary,
        "flac 24bit 96kHz -> float32 2ch -> WASAPI Shared -> int24 2ch -> Not Bit Perfect (软件音量不是 100%)"
    );
    assert_eq!(
        deck.output_latency_text,
        "Buffer 7.5 ms · Driver 2.5 ms · Total 10 ms · 720 frames"
    );
    assert_eq!(
        deck.signal.diagnostics,
        "Underrun 13 · Drop 4 · Restart 2 · Lost 1 · Recovery 3 · Xrun 8 · 请求 SoX VHQ · 实际 SRC 未验证"
    );
    assert!(!deck.signal.engaged);
    assert_eq!(deck.signal.gapless_status, "Preload Ready：下一首已预解码");
    assert_eq!(
        deck.chips
            .iter()
            .map(|v| (&v.label, v.tone))
            .collect::<Vec<_>>()
            .len(),
        4
    );
    assert_eq!(deck.chips[0].tone, Tone::Success);
    assert_eq!(deck.chips[1].tone, Tone::Warning);
    assert!(deck.signal.fix.contains("100%"));
    assert_eq!(deck.signal.raw, "test driver detail");
    let mut released = info;
    released.output_info.output_released = true;
    released.output_info.source_exact = false;
    deck.project_signal(&released, "flac", &p, true, AppLocale::ZhCn, None, "native");
    assert_eq!(deck.chips.len(), 1);
    assert_eq!(deck.chips[0].label, "设备已释放");
    assert!(deck.output_latency_text.contains("设备释放期间"));
}
#[test]
fn native_dsd_needs_runtime_proof_and_src_recipe_is_not_a_measured_resampler() {
    let mut d = HifiPanelState::default();
    let p = AudioProcessingSettings::default();
    let mut info = PlaybackInfo::default();
    let o = &mut info.output_info;
    o.dsd_rate = 128;
    o.dsd_mode = "native".into();
    o.native_dsd_runtime_state = "candidate".into();
    o.native_dsd_requested_rate = 5_644_800;
    o.actual_backend = "asio".into();
    o.output_perfect = false;
    o.native_dsd_runtime_reason = "pending typed callback".into();
    let stage=serde_json::from_value(serde_json::json!({"resamplerQuality":"soxrHq","effectiveResampler":"swr","effectiveResamplerQuality":"high","effectiveResamplerFallback":true,"resampled":true})).unwrap();
    d.project_signal(
        &info,
        "dsf",
        &p,
        false,
        AppLocale::EnUs,
        Some(&stage),
        "native",
    );
    assert!(
        d.output_chain_summary
            .starts_with("DSF DSD128 -> Native DSD path -> ASIO")
    );
    assert!(
        d.chips
            .iter()
            .any(|c| c.label == "Native DSD Candidate 5644.8kHz" && c.tone == Tone::Warning)
    );
    assert!(
        d.signal
            .diagnostics
            .ends_with("Requested SoX HQ · Actual SWR High (SoX unavailable, fell back)")
    );
    let none =
        serde_json::from_value(serde_json::json!({"effectiveResampler":"none","resampled":false}))
            .unwrap();
    assert!(resampler("native", Some(&none)).contains("本引擎未重采样"));
    assert!(resampler("high", None).contains("未验证"));
}

#[test]
fn engine_evidence_and_actionable_copy_are_distinct() {
    let mut d = HifiPanelState::default();
    let mut i = PlaybackInfo::default();
    for (code, locale) in [
        ("pause_fade_active", AppLocale::ZhCn),
        ("pause_fade_active", AppLocale::EnUs),
        ("dsp_node_convolver", AppLocale::ZhCn),
        ("dsp_node_unlistedStage", AppLocale::EnUs),
        ("future_driver", AppLocale::ZhCn),
    ] {
        i.output_info.perfect_reason_code = code.into();
        i.output_info.perfect_reason = "actual device detail".into();
        d.project_signal(
            &i,
            "pcm",
            &AudioProcessingSettings::default(),
            false,
            locale,
            None,
            "native",
        );
        match code {
            "pause_fade_active" => {
                assert!(!d.signal.explanation.is_empty());
                assert!(d.signal.fix.is_empty());
            }
            "future_driver" => {
                assert!(d.signal.reason.contains("actual device detail"));
                assert!(d.signal.explanation.is_empty());
            }
            _ => {
                assert!(!d.signal.fix.is_empty());
                assert!(!d.signal.reason.contains("{node}"));
                assert!(d.signal.reason.contains(if locale == AppLocale::ZhCn {
                    "卷积"
                } else {
                    "unlistedStage"
                }));
            }
        }
    }
}
