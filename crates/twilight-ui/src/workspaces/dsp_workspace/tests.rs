use super::*;

#[test]
fn sample_frequency_curve_at_interpolates_in_log_space_and_rejects_out_of_range() {
    let curve = vec![
        EqResponsePoint {
            frequency: 100.0,
            db: 0.0,
        },
        EqResponsePoint {
            frequency: 1000.0,
            db: 6.0,
        },
    ];
    assert_eq!(sample_frequency_curve_at(&curve, 50.0), None);
    assert_eq!(sample_frequency_curve_at(&curve, 2000.0), None);
    assert_eq!(sample_frequency_curve_at(&curve, 100.0), Some(0.0));
    assert_eq!(sample_frequency_curve_at(&curve, 1000.0), Some(6.0));
    // Geometric midpoint (10^2.5 ≈ 316.227766 Hz) must interpolate linearly to +3.0 dB.
    let mid = (100.0_f64 * 1000.0_f64).sqrt();
    let sampled = sample_frequency_curve_at(&curve, mid).unwrap();
    assert!((sampled - 3.0).abs() < 1e-9, "got {sampled}");
}

#[test]
fn compute_frequency_response_comparison_computes_r_eq_m_plus_h_without_preamp() {
    let imported = ImportedFrequencyResponseView {
        source_name: "HD650".into(),
        source_column: AutoEqSourceColumn::Smoothed,
        source_curve: vec![
            EqResponsePoint {
                frequency: 100.0,
                db: -2.0,
            },
            EqResponsePoint {
                frequency: 1000.0,
                db: 1.5,
            },
            EqResponsePoint {
                frequency: 10_000.0,
                db: -4.0,
            },
        ],
        target_curve: vec![
            EqResponsePoint {
                frequency: 100.0,
                db: 2.0,
            },
            EqResponsePoint {
                frequency: 1000.0,
                db: 0.0,
            },
            EqResponsePoint {
                frequency: 10_000.0,
                db: -2.0,
            },
        ],
    };
    // Preamp excluded (0.0 dB) even if model preamp is non-zero.
    let acoustic_bands = vec![EqBandModel {
        channel_mask: Some(u32::MAX),
        frequency: 1000.0,
        gain: 3.0,
        q: 1.4,
        filter_type: EqFilterType::Peak,
        enabled: true,
    }];
    let filter_response = compute_composite_response(
        &acoustic_bands,
        0.0,
        EqMode::Parametric,
        48_000.0,
        EQ_DEFAULT_POINT_COUNT,
    );
    let freqs = [20.0, 100.0, 1000.0, 10_000.0, 20_000.0];
    let cmp = compute_frequency_response_comparison(&imported, &filter_response, &freqs);
    // 20 Hz & 20 kHz are outside imported [100, 10_000] span and must be excluded.
    assert_eq!(cmp.source.len(), 3);
    assert_eq!(cmp.corrected.len(), 3);
    for i in 0..3 {
        let expected = cmp.source[i].db + cmp.combined_filter[i].db;
        assert!((cmp.corrected[i].db - expected).abs() < 1e-12);
    }
    assert!((cmp.combined_filter[1].db - 3.0).abs() < 0.05);
}

#[test]
fn eq_ui_local_state_and_dsp_workspace_model_defaults_are_coherent() {
    let model = DspWorkspaceModel::default();
    assert_eq!(model.eq_response_view, EqResponseView::Dsp);
    assert!(model.headphone_fr.is_none());
    assert!(model.fr_import_error.is_none());
    assert!(model.vst3_enabled);

    let local = EqUiLocalState::default();
    assert!(local.show_measured_source);
    assert!(local.show_target_response);
    assert!(local.show_individual_filters);
    assert!(local.show_combined_filter);
    assert!(local.show_corrected_response);
}

#[test]
fn empty_nodes_rack_inspector_keeps_rules_tab_reachable_and_gates_reset_button() {
    let mut model = DspWorkspaceModel {
        nodes: Vec::new(),
        selected_node_id: None,
        rack_inspector_tab: DspRackInspectorTab::Params,
        ..DspWorkspaceModel::default()
    };
    let (is_rules, show_reset) = AudioWorkspaceView::inspector_header_layout(&model, false);
    assert!(!is_rules);
    assert!(!show_reset);

    model.rack_inspector_tab = DspRackInspectorTab::SceneRules;
    let (is_rules_2, show_reset_2) =
        AudioWorkspaceView::inspector_header_layout(&model, false);
    assert!(is_rules_2);
    assert!(!show_reset_2);

    let (is_rules_with_node, show_reset_with_node) =
        AudioWorkspaceView::inspector_header_layout(&model, true);
    assert!(is_rules_with_node);
    assert!(!show_reset_with_node);

    model.rack_inspector_tab = DspRackInspectorTab::Params;
    let (is_rules_params_node, show_reset_params_node) =
        AudioWorkspaceView::inspector_header_layout(&model, true);
    assert!(!is_rules_params_node);
    assert!(show_reset_params_node);
}

#[test]
fn detached_window_open_serde_defaults_false_and_selects_placeholder_or_dock_header() {
    let mut legacy = serde_json::to_value(DspWorkspaceModel::default()).unwrap();
    legacy
        .as_object_mut()
        .unwrap()
        .remove("detachedWindowOpen");
    let parsed: DspWorkspaceModel = serde_json::from_value(legacy).unwrap();
    assert!(!parsed.detached_window_open);

    let mut model = DspWorkspaceModel::default();
    assert_eq!(
        AudioWorkspaceView::detached_view_layout(&model, false),
        (false, "❐  弹出窗口")
    );

    model.detached_window_open = true;
    model.dirty = true;
    model.audition.active = true;
    // Main host switches to detached placeholder while model keeps draft/audition state.
    assert_eq!(
        AudioWorkspaceView::detached_view_layout(&model, false),
        (true, "❐  弹出窗口")
    );
    // Detached host renders full workspace with dock action in header.
    assert_eq!(
        AudioWorkspaceView::detached_view_layout(&model, true),
        (false, "❐  收回")
    );
    assert!(model.dirty);
    assert!(model.audition.active);
}

#[test]
fn vst3_editor_button_state_matrix_and_serde_defaults() {
    let legacy_slot: Vst3PluginSlotSummary = serde_json::from_value(serde_json::json!({
        "catalogId": "cid-1",
        "name": "ProEQ",
        "vendor": "Fab",
        "status": "ready",
        "path": "C:/VST3/ProEQ.vst3",
        "enabled": true,
        "quarantined": false
    }))
    .unwrap();
    assert!(!legacy_slot.has_editor);

    let mut legacy_node_val = serde_json::to_value(DspNodeView::new("vst-1", DspNodeKind::Vst3Plugin)).unwrap();
    let obj = legacy_node_val.as_object_mut().unwrap();
    obj.remove("vst3HasEditor");
    obj.remove("vst3EditorOpen");
    let parsed_node: DspNodeView = serde_json::from_value(legacy_node_val).unwrap();
    assert!(!parsed_node.vst3_has_editor);
    assert!(!parsed_node.vst3_editor_open);

    let mut model = DspWorkspaceModel::default();
    let eq_node = DspNodeView::new("eq-1", DspNodeKind::Equalizer);
    assert!(!vst3_editor_button_state(&model, &eq_node).visible);

    // 1. Unassigned node -> disabled with prompt hint.
    let mut node = DspNodeView::new("vst-1", DspNodeKind::Vst3Plugin);
    let st_unassigned = vst3_editor_button_state(&model, &node);
    assert!(st_unassigned.visible);
    assert!(!st_unassigned.enabled);
    assert_eq!(st_unassigned.label, "打开插件界面");
    assert!(st_unassigned.hint.is_some());

    // 2. Assigned without has_editor -> disabled with no-editor hint.
    node.vst3_catalog_id = Some("cid-no-gui".into());
    model.vst3_catalog.push(Vst3PluginSlotSummary {
        catalog_id: "cid-no-gui".into(),
        name: "ADelay".into(),
        vendor: "Steinberg".into(),
        status: "ready".into(),
        path: "adelay.vst3".into(),
        enabled: true,
        quarantined: false,
        has_editor: false,
    });
    let st_no_gui = vst3_editor_button_state(&model, &node);
    assert!(!st_no_gui.enabled);
    assert_eq!(
        st_no_gui.hint,
        Some("该插件未提供原生 GUI 编辑器")
    );

    // 3. Assigned with has_editor -> enabled, closed label.
    node.vst3_catalog_id = Some("cid-gui".into());
    model.vst3_catalog.push(Vst3PluginSlotSummary {
        catalog_id: "cid-gui".into(),
        name: "ProEQ".into(),
        vendor: "Fab".into(),
        status: "ready".into(),
        path: "proeq.vst3".into(),
        enabled: true,
        quarantined: false,
        has_editor: true,
    });
    let st_ready = vst3_editor_button_state(&model, &node);
    assert!(st_ready.enabled);
    assert!(!st_ready.is_open);
    assert_eq!(st_ready.label, "打开插件界面");
    assert_eq!(st_ready.hint, None);

    // 4. Open state -> "显示插件界面".
    node.vst3_editor_open = true;
    let st_open = vst3_editor_button_state(&model, &node);
    assert!(st_open.enabled);
    assert!(st_open.is_open);
    assert_eq!(st_open.label, "显示插件界面");

    // 5. Quarantined / disabled / global disabled / bypassed -> disabled.
    model.vst3_catalog[1].quarantined = true;
    assert!(!vst3_editor_button_state(&model, &node).enabled);
    model.vst3_catalog[1].quarantined = false;

    model.vst3_catalog[1].enabled = false;
    assert!(!vst3_editor_button_state(&model, &node).enabled);
    model.vst3_catalog[1].enabled = true;

    model.vst3_enabled = false;
    assert!(!vst3_editor_button_state(&model, &node).enabled);
    model.vst3_enabled = true;

    node.bypassed = true;
    assert!(!vst3_editor_button_state(&model, &node).enabled);
}
