use serde_json::json;
use twilight_theme::{
    ThemeShellGridArea, ThemeShellSlotId, ThemeTone, WORKSHOP_LAYER_LIMIT, WORKSHOP_SURFACES,
    WORKSHOP_TEMPLATE_IDS, WorkshopLayerKind, WorkshopSurface,
};
use twilight_ui::workspaces::{
    ALL_APPEARANCE_PARTS, ALL_SETTINGS_SECTIONS, ALL_STUDIO_DOMAINS, APPEARANCE_CAMERA_PITCH_MAX,
    APPEARANCE_CAMERA_PITCH_MIN, APPEARANCE_CAMERA_YAW_MAX, APPEARANCE_CAMERA_YAW_MIN,
    APPEARANCE_CAMERA_ZOOM_MAX, APPEARANCE_CAMERA_ZOOM_MIN, AppearanceCameraPose, AppearancePartId,
    AudioWorkspaceTab, AuditionBranchView, BRIDGE_HOST_SAMPLE_RATES, DSP_NODE_CATALOG,
    DspAuditionViewState, DspDitherMode, DspNodeKind, DspOutputStageModel, DspOutputTargetRateMode,
    DspResamplerPhase, DspResamplerQuality, EQ_MAX_BANDS, EqBandModel, EqFilterType, EqMode,
    LEGACY_SETTINGS_TARGETS, MAX_PLUGIN_SETTINGS_FIELDS, MAX_PLUGIN_SETTINGS_OPTIONS,
    OpraProfileItem, PluginFieldKind, SettingsSectionKey, ThemeWorkshopPageState,
    WORKSHOP_SIMPLE_GROUPS, builtin_eq_presets, compute_band_response, compute_biquad_coefficients,
    compute_composite_response, default_eq_bands_10, default_eq_bands_32, filter_opra_profiles,
    freq_to_log_ratio, gain_to_unit_ratio, is_simple_workshop_token, log_ratio_to_freq,
    magnitude_db_at_frequency, move_dsp_node, normalize_plugin_settings_form,
    normalize_settings_section, project_appearance_layers_2d, search_settings_items,
    unit_ratio_to_gain,
};

#[test]
fn dsp_node_catalog_covers_all_17_processors_and_reorders() {
    assert_eq!(DSP_NODE_CATALOG.len(), 17);
    for entry in DSP_NODE_CATALOG {
        assert_eq!(DspNodeKind::from_str_id(entry.id), Some(entry.kind));
        assert_eq!(entry.kind.as_str(), entry.id);
    }

    let mut nodes = vec![
        DspNodeKind::ReplayGain,
        DspNodeKind::Equalizer,
        DspNodeKind::Convolver,
        DspNodeKind::TruePeakLimiter,
    ];
    assert!(move_dsp_node(&mut nodes, 2, 0));
    assert_eq!(
        nodes,
        vec![
            DspNodeKind::Convolver,
            DspNodeKind::ReplayGain,
            DspNodeKind::Equalizer,
            DspNodeKind::TruePeakLimiter,
        ]
    );
    assert!(!move_dsp_node(&mut nodes, 1, 1));
    assert!(!move_dsp_node(&mut nodes, 9, 0));
}

#[test]
fn biquad_math_and_32_band_eq_match_engine_contract() {
    assert_eq!(default_eq_bands_10().len(), 10);
    let bands_32 = default_eq_bands_32();
    assert_eq!(bands_32.len(), EQ_MAX_BANDS);
    assert_eq!(builtin_eq_presets().len(), 4);

    // +6 dB peaking filter at 1000 Hz should measure very close to +6 dB at 1000 Hz.
    let coeffs = compute_biquad_coefficients(EqFilterType::Peak, 1000.0, 6.0, 1.4, 48_000.0);
    let gain_1k = magnitude_db_at_frequency(coeffs, 1000.0, 48_000.0);
    assert!(
        (gain_1k - 6.0).abs() < 0.05,
        "expected ~6.0dB got {gain_1k}"
    );

    // Low-pass filter attenuates 16 kHz strongly while passing 100 Hz cleanly.
    let lpf_band = EqBandModel {
        channel_mask: Some(u32::MAX),
        frequency: 1000.0,
        gain: 0.0,
        q: std::f64::consts::FRAC_1_SQRT_2,
        filter_type: EqFilterType::LowPass,
        enabled: true,
    };
    let single = compute_band_response(&lpf_band, EqMode::Parametric, 48_000.0, 64);
    assert_eq!(single.len(), 64);
    assert!(single.first().unwrap().db.abs() < 0.2);
    assert!(single.last().unwrap().db < -20.0);

    // Graphic mode forces all bands to Peak so an enabled Notch with gain=0 becomes flat.
    let notch_zero = EqBandModel {
        channel_mask: Some(u32::MAX),
        frequency: 1000.0,
        gain: 0.0,
        q: 2.0,
        filter_type: EqFilterType::Notch,
        enabled: true,
    };
    let graphic_comp =
        compute_composite_response(&[notch_zero], -2.0, EqMode::Graphic, 48_000.0, 32);
    assert!(graphic_comp.iter().all(|p| (p.db + 2.0).abs() < 1e-6));

    // All 8 filter types compute finite coefficients cleanly.
    for &ft in EqFilterType::ALL {
        let c = compute_biquad_coefficients(ft, 800.0, 3.5, 1.2, 48_000.0);
        let mag = magnitude_db_at_frequency(c, 800.0, 48_000.0);
        assert!(mag.is_finite());
    }

    // Viewport log-freq & gain round-trips.
    let f = 1250.0;
    let f_rt = log_ratio_to_freq(freq_to_log_ratio(f));
    assert!((f_rt - f).abs() < 0.01);
    let g_rt = unit_ratio_to_gain(gain_to_unit_ratio(-7.5, -18.0, 18.0), -18.0, 18.0);
    assert!((g_rt + 7.5).abs() < 1e-9);
}

#[test]
fn opra_filter_audition_tolerance_and_output_stage_bounds() {
    let profiles = vec![
        OpraProfileItem {
            applicable:true,
            id: "sen-hd600".into(),
            vendor: "Sennheiser".into(),
            model: "HD 600".into(),
            target: "Harman Over-Ear 2018".into(),
            source: "oratory1990".into(),
            band_count: 10,
            notes: String::new(),
        },
        OpraProfileItem {
            applicable:true,
            id: "moondrop-aria".into(),
            vendor: "Moondrop".into(),
            model: "Aria".into(),
            target: "Diffuse Field".into(),
            source: "crinacle".into(),
            band_count: 8,
            notes: String::new(),
        },
    ];
    assert_eq!(filter_opra_profiles(&profiles, "").len(), 2);
    assert_eq!(filter_opra_profiles(&profiles, "harman").len(), 1);
    assert_eq!(filter_opra_profiles(&profiles, "ARIA").len(), 1);

    let mut audition = DspAuditionViewState {
        active: true,
        branch: AuditionBranchView::ProcessedB,
        branch_a_lufs: Some(-16.0),
        branch_b_lufs: Some(-16.08),
        branch_a_true_peak_db: Some(-1.4),
        branch_b_true_peak_db: Some(-1.1),
        ..Default::default()
    };
    assert!(audition.is_within_tolerance());
    audition.branch_b_true_peak_db = Some(-0.5);
    assert!(!audition.is_within_tolerance());
    audition.branch_b_true_peak_db = Some(-1.2);
    audition.branch_b_lufs = Some(-16.25);
    assert!(!audition.is_within_tolerance());

    let out = DspOutputStageModel::default();
    assert_eq!(out.headroom_gain_db, -3.0);
    assert!(out.safety_clamp);
    assert_eq!(DspOutputTargetRateMode::ALL.len(), 4);
    assert_eq!(DspResamplerQuality::ALL.len(), 5);
    assert_eq!(DspResamplerPhase::ALL.len(), 4);
    assert_eq!(DspDitherMode::ALL.len(), 4);
    assert_eq!(AudioWorkspaceTab::default(), AudioWorkspaceTab::DspRack);
}

#[test]
fn appearance_studio_11_parts_camera_bounds_and_workshop_7x8_4x4() {
    assert_eq!(ALL_APPEARANCE_PARTS.len(), 11);
    assert_eq!(ALL_STUDIO_DOMAINS.len(), 10);
    for meta in ALL_APPEARANCE_PARTS {
        assert_eq!(AppearancePartId::from_key(meta.key), Some(meta.id));
    }

    let clamped = AppearanceCameraPose {
        pitch_deg: 90.0,
        yaw_deg: -180.0,
        zoom: 12.0,
        exploded_3d: true,
        spacing_px: 200.0,
    }
    .clamp();
    assert_eq!(clamped.pitch_deg, APPEARANCE_CAMERA_PITCH_MAX);
    assert_eq!(clamped.yaw_deg, APPEARANCE_CAMERA_YAW_MIN);
    assert_eq!(clamped.zoom, APPEARANCE_CAMERA_ZOOM_MAX);
    let min_clamped = AppearanceCameraPose {
        pitch_deg: -99.0,
        yaw_deg: 99.0,
        zoom: 0.01,
        exploded_3d: false,
        spacing_px: -5.0,
    }
    .clamp();
    assert_eq!(min_clamped.pitch_deg, APPEARANCE_CAMERA_PITCH_MIN);
    assert_eq!(min_clamped.yaw_deg, APPEARANCE_CAMERA_YAW_MAX);
    assert_eq!(min_clamped.zoom, APPEARANCE_CAMERA_ZOOM_MIN);

    let proj = project_appearance_layers_2d(clamped, AppearancePartId::Background);
    assert_eq!(proj.len(), 6);
    assert!(proj[2].opacity < 0.5);

    assert_eq!(WORKSHOP_SIMPLE_GROUPS.len(), 11);
    assert!(is_simple_workshop_token("color.primary.500"));
    assert!(is_simple_workshop_token("playback.barBg"));

    // All 6 starter templates instantiate cleanly.
    for &tmpl in WORKSHOP_TEMPLATE_IDS {
        let ws = ThemeWorkshopPageState::from_template("ws-test", tmpl)
            .expect("starter template should build");
        assert!(!ws.project.name.is_empty());
    }

    // Enforce 7x8 decoration layer cap & 4x4 grid non-rectangular validation.
    let mut ws = ThemeWorkshopPageState::default();
    ws.active_surface = WorkshopSurface::Player;
    for _ in 0..WORKSHOP_LAYER_LIMIT {
        assert!(ws.add_layer(ThemeTone::Dark, WorkshopLayerKind::Gradient));
    }
    assert!(!ws.add_layer(ThemeTone::Dark, WorkshopLayerKind::Image));
    assert_eq!(WORKSHOP_SURFACES.len(), 7);

    ws.ensure_layout_mut();
    ws.grid_brush = ThemeShellGridArea::Empty;
    assert!(ws.paint_shell_cell(0, 0)); // clears half of TitleBar -> Wait: clearing (0,0) leaves (0,1) TitleBar which IS still rectangular!
    // Paint Navigation over (1,1) to keep non-empty, or clear TitleBar (0,1) too so TitleBar is missing -> invalid!
    assert!(ws.paint_shell_cell(0, 1));
    assert!(!ws.ensure_layout_mut().desktop.is_valid());
    let _ = ThemeShellSlotId::Content;
}

#[test]
fn settings_search_preserves_source_ranking_disclosures_and_relocations() {
    use twilight_ui::workspaces::settings_workspace::DEFAULT_SETTINGS_SEARCH_ITEMS;
    let ids: std::collections::HashSet<_> = DEFAULT_SETTINGS_SEARCH_ITEMS.iter().map(|s| s.id).collect();
    assert_eq!(ids.len(), DEFAULT_SETTINGS_SEARCH_ITEMS.len(), "duplicate settings target");
    assert_eq!(ids.len(), 190);
    assert!(search_settings_items("   ").is_empty());
    let genre = search_settings_items("  流派分隔符  ");
    assert_eq!(genre[0].id, "genre-separators");
    assert_eq!(genre[0].section, SettingsSectionKey::Library);
    assert_eq!(genre[0].disclosure_ids, &["scan-diagnostics"]);
    let metadata = search_settings_items("资料源");
    assert_eq!(metadata[0].id, "metadata-sources");
    assert_eq!(metadata[0].disclosure_ids, &["music-metadata"]);
    let smtc = search_settings_items("SMTC");
    assert!(
        smtc.iter().any(
            |item| item.id == "system-media" && item.section == SettingsSectionKey::Connections
        )
    );
    let windows = search_settings_items("重启 Windows 音频服务");
    assert_eq!(windows[0].fallback_id, Some("audio-restart"));
    assert!(windows[0].fallback_reason.is_some());
    assert_eq!(
        search_settings_items("通用")[0].section,
        SettingsSectionKey::General
    );
    assert!(search_settings_items("NoSuchSetting_451").is_empty());
}

#[test]
fn settings_welcome_search_resolves_to_one_tour() {
    for query in [
        "欢迎页", "欢迎向导", "重新观看欢迎页", "重新打开欢迎向导",
        "Welcome Screen", "Welcome Tour", "Welcome Guide",
    ] {
        let hits = search_settings_items(query);
        assert_eq!(hits.len(), 1, "{query}");
        assert_eq!((hits[0].section, hits[0].id), (SettingsSectionKey::General, "onboarding"), "{query}");
    }
}

#[test]
fn settings_search_follows_groups_and_keeps_related_targets_together() {
    use SettingsSectionKey::*;
    for section in ALL_SETTINGS_SECTIONS {
        for locale in [twilight_ui::UiLocale::ZhCn, twilight_ui::UiLocale::EnUs] {
            let results = search_settings_items(section.localized_label(locale));
            assert_eq!((results[0].id, results[0].section), ("", section.key));
        }
    }
    for (query, expected) in [
        ("日常操作", vec![General, Hotkeys]),
        ("Listening", vec![Playback, Lyrics]),
        ("系统与服务", vec![Connections, System, Updates]),
    ] {
        let sections: Vec<_> = search_settings_items(query).into_iter()
            .filter(|item| item.id.is_empty()).map(|item| item.section).collect();
        assert_eq!(sections, expected);
    }
    for (query, excluded) in [("快捷键", Connections), ("代理", Hotkeys), ("备份", Updates), ("缓存", Library)] {
        assert!(!search_settings_items(query).iter().any(|item| item.section == excluded));
    }
    for (query, target) in [("本机字体", "local-font"), ("余晖", "afterglow"), ("日志", "diagnostics"), ("previous", "previous-action")] {
        assert_eq!(search_settings_items(query)[0].id, target);
    }
}

#[test]
fn settings_sections_12_legacy_6_and_plugin_form_validation() {
    assert_eq!(ALL_SETTINGS_SECTIONS.len(), 12);
    assert_eq!(LEGACY_SETTINGS_TARGETS.len(), 6);
    assert_eq!(BRIDGE_HOST_SAMPLE_RATES.len(), 6);

    assert_eq!(
        normalize_settings_section("dsp"),
        (SettingsSectionKey::Playback, Some("dsp"))
    );
    assert_eq!(
        normalize_settings_section("cache"),
        (SettingsSectionKey::Storage, Some("cache"))
    );
    assert_eq!(
        normalize_settings_section("performance"),
        (
            SettingsSectionKey::System,
            Some("setting-hardware-acceleration")
        )
    );
    assert_eq!(
        normalize_settings_section("desktopLyrics"),
        (SettingsSectionKey::Lyrics, Some("desktopLyrics"))
    );
    assert_eq!(
        normalize_settings_section("shortcuts"),
        (SettingsSectionKey::Hotkeys, Some("shortcuts"))
    );
    assert_eq!(
        normalize_settings_section("about"),
        (SettingsSectionKey::Updates, Some("about"))
    );
    assert_eq!(
        normalize_settings_section("unknown-section"),
        (SettingsSectionKey::Overview, None)
    );

    assert!(!search_settings_items("wasapi").is_empty());
    assert!(!search_settings_items("amll").is_empty());

    // Build 45 fields (exceeds 40 cap), including invalid range, empty select, password redaction, etc.
    let mut fields = vec![
        json!({"key": "secret_key", "label": "API Secret", "type": "password", "value": "never-echo"}),
        json!({"key": "bad_range", "label": "Invalid Range", "type": "range", "min": 10, "max": 5}),
        json!({"key": "good_range", "label": "Gain", "type": "range", "min": -12, "max": 12, "step": 0.5, "unit": "dB", "value": 99}),
        json!({"key": "empty_sel", "label": "Empty", "type": "select", "options": []}),
        json!({"key": "good_sel", "label": "Mode", "type": "select", "options": (0..35).map(|i| json!({"label": format!("Opt {i}"), "value": format!("{i}")})).collect::<Vec<_>>(), "value": "1"}),
        json!({"key": "accent", "label": "Color", "type": "color", "value": "not-hex"}),
        json!({"key": "enabled", "label": "Enable", "type": "toggle", "value": true}),
        json!({"key": "ping", "label": "Test", "type": "button", "command": "plugin.ping"}),
    ];
    for idx in 0..45 {
        fields.push(json!({"key": format!("extra_{idx}"), "label": format!("Extra {idx}"), "type": "text", "value": "hi"}));
    }

    let parsed = normalize_plugin_settings_form(&json!(fields));
    assert_eq!(parsed.len(), MAX_PLUGIN_SETTINGS_FIELDS - 2);

    let all_valid: Vec<_> = (0..45)
        .map(|idx| json!({"key": format!("k_{idx}"), "label": format!("L {idx}"), "type": "text", "value": "v"}))
        .collect();
    assert_eq!(
        normalize_plugin_settings_form(&json!(all_valid)).len(),
        MAX_PLUGIN_SETTINGS_FIELDS
    );

    let secret = parsed.iter().find(|f| f.key == "secret_key").unwrap();
    assert_eq!(secret.kind, PluginFieldKind::Password);
    assert_eq!(secret.value, "");

    assert!(parsed.iter().all(|f| f.key != "bad_range"));
    assert!(parsed.iter().all(|f| f.key != "empty_sel"));

    let clamped_range = parsed.iter().find(|f| f.key == "good_range").unwrap();
    assert_eq!(clamped_range.value, "12");
    assert_eq!(clamped_range.unit, "dB");

    let sel = parsed.iter().find(|f| f.key == "good_sel").unwrap();
    assert_eq!(sel.options.len(), MAX_PLUGIN_SETTINGS_OPTIONS);

    let col = parsed.iter().find(|f| f.key == "accent").unwrap();
    assert_eq!(col.value, "#000000");

    let tog = parsed.iter().find(|f| f.key == "enabled").unwrap();
    assert_eq!(tog.value, "true");

    let btn = parsed.iter().find(|f| f.key == "ping").unwrap();
    assert_eq!(btn.command, "plugin.ping");

    assert_eq!(
        twilight_ui::BohrInput::format_display_text("secret42", "enter key", true).as_ref(),
        "••••••••"
    );
    assert_eq!(
        twilight_ui::BohrInput::format_display_text("", "enter key", true).as_ref(),
        "enter key"
    );
    assert_eq!(
        twilight_ui::BohrInput::format_display_text("plain", "enter key", false).as_ref(),
        "plain"
    );
}
