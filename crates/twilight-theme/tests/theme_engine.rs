use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use indexmap::IndexMap;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Write};
use twilight_theme::*;
use zip::CompressionMethod;
use zip::write::SimpleFileOptions;

fn minimal_png_bytes() -> Vec<u8> {
    // Valid PNG magic + minimal IHDR-like bytes (passes binary magic header verification).
    b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89".to_vec()
}

fn minimal_jpg_bytes() -> Vec<u8> {
    b"\xff\xd8\xff\xe0\x00\x10JFIF\x00\x01\x01\x00\x00\x01\x00\x01\x00\x00\xff\xd9".to_vec()
}

fn minimal_webp_bytes() -> Vec<u8> {
    b"RIFF\x24\x00\x00\x00WEBP\x56\x50\x38\x20\x18\x00\x00\x00\x30\x01\x00\x9d\x01\x2a".to_vec()
}

fn minimal_woff2_bytes() -> Vec<u8> {
    let mut data = vec![0u8; 64];
    let total_len = data.len() as u32;
    data[0..4].copy_from_slice(b"wOF2");
    data[4..8].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    data[8..12].copy_from_slice(&total_len.to_be_bytes());
    data[12..14].copy_from_slice(&3u16.to_be_bytes());
    data
}

fn png_data_url() -> String {
    format!(
        "data:image/png;base64,{}",
        BASE64.encode(minimal_png_bytes())
    )
}

fn woff2_data_url() -> String {
    format!(
        "data:font/woff2;base64,{}",
        BASE64.encode(minimal_woff2_bytes())
    )
}

fn build_zip(entries: &[(&str, &[u8], Option<u32>)]) -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        for &(name, bytes, mode) in entries {
            let mut opts =
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            if let Some(m) = mode {
                opts = opts.unix_permissions(m);
            }
            writer.start_file(name, opts).expect("start zip entry");
            writer.write_all(bytes).expect("write zip entry");
        }
        writer.finish().expect("finish zip");
    }
    cursor.into_inner()
}

#[test]
fn token_definitions_match_exact_counts_and_defaults() {
    assert_eq!(THEME_TOKEN_DEFINITIONS.len(), 168);

    let mut ids = BTreeSet::new();
    let mut css_vars = BTreeSet::new();
    let mut surfaces = BTreeSet::new();
    let mut groups: BTreeMap<&str, usize> = BTreeMap::new();
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    let mut adaptive_ids = Vec::new();

    for def in THEME_TOKEN_DEFINITIONS {
        assert!(ids.insert(def.id), "duplicate token id {}", def.id);
        assert!(
            css_vars.insert(def.css_variable),
            "duplicate css var {}",
            def.css_variable
        );
        assert!(def.css_variable.starts_with("--te-"));
        surfaces.insert(def.surface);

        let gk = match def.group {
            ThemeTokenGroup::Colors => "colors",
            ThemeTokenGroup::Typography => "typography",
            ThemeTokenGroup::Materials => "materials",
            ThemeTokenGroup::Shape => "shape",
            ThemeTokenGroup::Layout => "layout",
            ThemeTokenGroup::Motion => "motion",
            ThemeTokenGroup::Playback => "playback",
        };
        *groups.entry(gk).or_default() += 1;

        let kk = match def.kind {
            ThemeTokenKind::Color => "color",
            ThemeTokenKind::Length => "length",
            ThemeTokenKind::Number => "number",
            ThemeTokenKind::Font => "font",
            ThemeTokenKind::Shadow => "shadow",
            ThemeTokenKind::Filter => "filter",
            ThemeTokenKind::Gradient => "gradient",
            ThemeTokenKind::Easing => "easing",
            ThemeTokenKind::Enum => "enum",
            ThemeTokenKind::Raw => "raw",
        };
        *kinds.entry(kk).or_default() += 1;

        if def.adaptive == Some(ThemeTokenAdaptive::CoverAccent) {
            adaptive_ids.push(def.id);
        }

        assert!(
            normalize_theme_token_value(def.id, def.default_pure_white).is_some(),
            "pureWhite default failed normalization for {}: {}",
            def.id,
            def.default_pure_white
        );
        assert!(
            normalize_theme_token_value(def.id, def.default_dark).is_some(),
            "dark default failed normalization for {}: {}",
            def.id,
            def.default_dark
        );
    }

    assert_eq!(surfaces.len(), 32);
    assert_eq!(groups["colors"], 35);
    assert_eq!(groups["materials"], 40);
    assert_eq!(groups["shape"], 13);
    assert_eq!(groups["typography"], 8);
    assert_eq!(groups["layout"], 2);
    assert_eq!(groups["playback"], 68);
    assert_eq!(groups["motion"], 2);

    assert_eq!(kinds["color"], 97);
    assert_eq!(kinds["length"], 36);
    assert_eq!(kinds["number"], 17);
    assert_eq!(kinds["shadow"], 6);
    assert_eq!(kinds["gradient"], 5);
    assert_eq!(kinds["font"], 3);
    assert_eq!(kinds["easing"], 2);
    assert_eq!(kinds["raw"], 1);
    assert_eq!(kinds["filter"], 1);

    assert_eq!(
        adaptive_ids,
        vec![
            "color.primary.500",
            "color.primary.400",
            "color.primary.300",
            "color.primary.rgb",
            "material.glowMain",
            "playback.accent",
        ]
    );

    let defaults_dark = twilight_default_tokens(ThemeTone::Dark);
    assert_eq!(defaults_dark.len(), 168);
    let css_vars_map = theme_tokens_to_css_variables(&defaults_dark);
    assert_eq!(
        css_vars_map["--te-accent"],
        css_vars_map["--te-primary-500"]
    );
    assert_eq!(
        css_vars_map["--brand-400"],
        css_vars_map["--te-primary-400"]
    );
    assert_eq!(
        css_vars_map["--brand-700"],
        css_vars_map["--te-primary-500"]
    );
    assert_eq!(
        css_vars_map["--te-accent-soft"],
        css_vars_map["--te-active-bg"]
    );

    // Rejection tests
    assert!(normalize_theme_token_value("color.primary.500", "red; background: url(x)").is_none());
    assert!(normalize_theme_token_value("color.primary.500", "not-a-color").is_none());
    assert!(normalize_theme_token_value("layout.menuWidth", "url(https://evil)").is_none());
    assert!(normalize_theme_token_value("motion.duration.fast", "999s").is_none());
    assert!(normalize_theme_token_value("shape.radius.sm", "-5px").is_none());
}

#[test]
fn modes_visibility_and_icon_slots_match_registry() {
    assert_eq!(THEME_MODE_DEFINITIONS.len(), 33);
    assert_eq!(THEME_VISIBILITY_SLOT_IDS.len(), 13);
    assert_eq!(THEME_ICON_SLOT_REGISTRY.len(), 62);
    assert_eq!(BUILT_IN_THEME_FONTS.len(), 6);
    assert_eq!(theme_accent_palettes(ThemeTone::PureWhite).len(), 16);
    assert_eq!(theme_accent_palettes(ThemeTone::Dark).len(), 16);
    assert_eq!(theme_background_palettes(ThemeTone::PureWhite).len(), 16);
    assert_eq!(theme_background_palettes(ThemeTone::Dark).len(), 16);

    let mut attrs = BTreeSet::new();
    for def in THEME_MODE_DEFINITIONS {
        assert!(def.data_attribute.starts_with("data-te-"));
        assert!(
            attrs.insert(def.data_attribute),
            "duplicate {}",
            def.data_attribute
        );
        assert!(def.options.contains(&def.default_value));
    }

    for (idx, info) in THEME_ICON_SLOT_REGISTRY.iter().enumerate() {
        assert_eq!(info.slot as usize, idx);
        assert_eq!(ThemeIconSlot::from_str_id(info.id), Some(info.slot));
        assert!(
            resolve_theme_icon_classes(info.slot, ThemeIconFamily::Outline).starts_with("ph ph-")
        );
        assert!(
            resolve_theme_icon_classes(info.slot, ThemeIconFamily::Rounded)
                .starts_with("ph-bold ph-")
        );
        assert!(
            resolve_theme_icon_classes(info.slot, ThemeIconFamily::Filled)
                .starts_with("ph-fill ph-")
        );
    }

    let defaults = default_theme_modes();
    let default_attrs = theme_modes_to_data_attributes(&defaults);
    assert_eq!(default_attrs.len(), 33 + 13);
    assert_eq!(default_attrs["data-te-visible-player-waveform"], "true");

    let bad_modes = serde_json::json!({
        "navigation": { "style": "rail", "bogus": "x" },
        "unknownDomain": { "a": "b" },
        "visibility": { "playerArtwork": false, "fakeSlot": true }
    });
    let unsupported = find_unsupported_theme_mode_ids(&bad_modes);
    assert!(unsupported.contains(&"navigation.bogus".to_string()));
    assert!(unsupported.contains(&"unknownDomain".to_string()));
    assert!(unsupported.contains(&"visibility.fakeSlot".to_string()));

    let overnight = ThemeToneSchedule {
        light_start_minutes: 20 * 60,
        dark_start_minutes: 6 * 60,
    };
    assert_eq!(
        resolve_scheduled_theme_tone(22, 0, Some(overnight)),
        ThemeTone::PureWhite
    );
    assert_eq!(
        resolve_scheduled_theme_tone(12, 0, Some(overnight)),
        ThemeTone::Dark
    );
    assert!(
        normalize_theme_tone_schedule(ThemeToneSchedule {
            light_start_minutes: 600,
            dark_start_minutes: 600,
        })
        .is_none()
    );

    let fonts_vars = app_font_css_variables(Some("local:Inter"));
    assert!(fonts_vars["--te-font-sans"].contains("\"Inter\""));
    assert!(app_font_css_variables(Some("system")).is_empty());
}

#[test]
fn built_in_presets_and_player_bar_mode_resolve_accurately() {
    assert_eq!(BUILT_IN_THEME_PRESET_IDS.len(), 7);
    assert_eq!(BUILT_IN_THEME_PRESETS.len(), 7);

    let expected_compact = [
        BuiltInThemePresetId::AuroraReference,
        BuiltInThemePresetId::ObsidianGlass,
        BuiltInThemePresetId::PaperLight,
    ];

    for &preset_id in BUILT_IN_THEME_PRESET_IDS {
        let preset = get_built_in_theme_preset(preset_id.as_str()).expect("preset exists");
        for tone in [ThemeTone::PureWhite, ThemeTone::Dark] {
            for (k, v) in preset.overrides.for_tone(tone) {
                // `builtin:aurora-reference` explicitly declares pill search radius `"999px"`
                // directly in `themePresets.ts` while `themeTokens.ts` caps editor input at 24px.
                if preset_id == BuiltInThemePresetId::AuroraReference
                    && k == "shape.searchRadius"
                    && v == "999px"
                {
                    continue;
                }
                assert!(
                    normalize_theme_token_value(k, v).is_some(),
                    "preset {} token {} invalid: {}",
                    preset.id,
                    k,
                    v
                );
            }
            let resolved = resolve_theme_profile_tokens(Some(preset), tone);
            assert_eq!(resolved.len(), 168);
        }
        let wd = resolve_theme_profile_window_defaults(Some(preset));
        assert!(wd.mini_player.is_some());
        assert!(wd.desktop_lyrics.is_some());

        let selection = ThemeSelection::Builtin { id: preset_id };
        let bar_mode = resolve_theme_player_bar_mode(Some(&selection), Some(preset));
        let want = if expected_compact.contains(&preset_id) {
            PlayerBarMode::Compact
        } else {
            PlayerBarMode::Standard
        };
        assert_eq!(
            bar_mode,
            Some(want),
            "playerBar mode mismatch for {:?}",
            preset_id
        );
    }

    assert_eq!(
        resolve_theme_player_bar_mode(
            Some(&ThemeSelection::Plugin {
                plugin_id: "com.example.theme".into(),
                theme_id: "custom".into(),
            }),
            None,
        ),
        None
    );

    let aurora = get_built_in_theme_preset("builtin:aurora-reference").unwrap();
    let aurora_modes = resolve_theme_profile_modes(Some(aurora));
    assert_eq!(
        aurora_modes
            .visibility
            .as_ref()
            .and_then(|v| v.get(&ThemeVisibilitySlotId::PlayerWaveform)),
        Some(&false)
    );

    let mut derived = aurora.clone();
    derived.id = "user:custom-aurora".into();
    derived.base_theme_id = "builtin:aurora-reference".into();
    derived
        .overrides
        .dark
        .insert("playback.accent".into(), "#ff0055".into());
    derived
        .overrides
        .dark
        .insert("playback.progress.fill".into(), "#123456".into());
    let pb_vars = explicit_playback_color_variables(ThemeTone::Dark, Some(&derived));
    assert_eq!(pb_vars["--te-player-bar-progress-fill"], "#123456");
    let stylesheet = shared_player_bar_stylesheet(ThemeTone::Dark, Some(&derived));
    assert!(stylesheet.contains(".player-bar-shell"));
    assert!(stylesheet.contains("--te-player-bar-progress-fill: #123456;"));
}

#[test]
fn shell_layout_validation_and_responsive_fallback() {
    let valid_json = serde_json::json!({
        "desktop": {
            "columns": ["wide", "fill"],
            "rows": ["auto", "fill", "content"],
            "areas": [
                ["titleBar", "titleBar"],
                ["navigation", "content"],
                ["playerBar", "playerBar"]
            ]
        },
        "compact": {
            "columns": ["fill"],
            "rows": ["auto", "fill", "content"],
            "areas": [
                ["titleBar"],
                ["content"],
                ["playerBar"]
            ]
        },
        "navigation": "persistent"
    });
    assert!(find_invalid_theme_shell_layout_fields(&valid_json).is_empty());
    let layout = normalize_theme_shell_layout_json(&valid_json).expect("valid shell layout");
    let vars = theme_shell_layout_to_css_variables(Some(&layout));
    assert_eq!(
        vars["--te-shell-template-columns"],
        "minmax(240px, 1.5fr) minmax(0, 1fr)"
    );
    assert_eq!(vars["--te-shell-compact-navigation-display"], "none");
    let attrs = theme_shell_layout_to_data_attributes(Some(&layout));
    assert_eq!(attrs["data-te-shell-layout"], "custom");
    assert_eq!(attrs["data-te-shell-navigation"], "persistent");

    let resolved_desktop = layout.resolve_for_breakpoint(false).unwrap();
    assert!(resolved_desktop.show_navigation);
    assert_eq!(resolved_desktop.content.row_start, 1);

    // Non-rectangular (L-shaped) content region must be rejected
    let l_shaped = serde_json::json!({
        "desktop": {
            "columns": ["standard", "fill"],
            "rows": ["auto", "fill", "fill"],
            "areas": [
                ["titleBar", "titleBar"],
                ["navigation", "content"],
                ["content", "content"]
            ]
        }
    });
    let issues = find_invalid_theme_shell_layout_fields(&l_shaped);
    assert!(issues.contains(&"layout.desktop.areas.content".to_string()));
    assert!(normalize_theme_shell_layout_json(&l_shaped).is_none());

    // Missing required `titleBar` or `>4` tracks must be rejected
    let too_many_tracks = serde_json::json!({
        "desktop": {
            "columns": ["auto", "fill", "fill", "fill", "fill"],
            "rows": ["auto"],
            "areas": [["content", "content", "content", "content", "content"]]
        }
    });
    let issues2 = find_invalid_theme_shell_layout_fields(&too_many_tracks);
    assert!(issues2.contains(&"layout.desktop.columns".to_string()));
    assert!(issues2.contains(&"layout.desktop.areas.titleBar".to_string()));
}

#[test]
fn appearance_layers_liquid_glass_and_backgrounds_work() {
    let default_layers = default_appearance_layers();
    assert_eq!(default_layers.scopes.len(), 7);
    assert_eq!(default_layers.inner_radius, 8.0);

    // Legacy effect.image -> skin migration + frame clamping to 45
    let png = png_data_url();
    let legacy_json = serde_json::json!({
        "innerRadius": 999,
        "scopes": {
            "player-bar": {
                "dark": {
                    "effect": {
                        "enabled": true,
                        "image": png,
                        "opacity": 88,
                        "imageScale": 150,
                        "imageX": -10,
                        "imageY": 20,
                        "placement": "inside"
                    }
                },
                "light": {
                    "skin": {
                        "enabled": true,
                        "image": png,
                        "frame": { "top": 80, "right": 12, "bottom": -5, "left": 45 }
                    }
                }
            }
        }
    });
    let normalized = normalize_appearance_layers_json(&legacy_json);
    assert_eq!(normalized.inner_radius, 48.0);
    let pb_dark = &normalized.scopes[&AppearanceLayerScope::PlayerBar].dark;
    assert!(pb_dark.skin.enabled);
    assert!(!pb_dark.effect.enabled);
    assert_eq!(pb_dark.skin.scale, 150.0);
    assert_eq!(pb_dark.skin.fit, SkinFitMode::Contain);
    let pb_light = &normalized.scopes[&AppearanceLayerScope::PlayerBar].light;
    assert_eq!(pb_light.skin.frame.top, 45.0);
    assert_eq!(pb_light.skin.frame.bottom, 0.0);

    // Liquid glass optical math & transmit tables
    assert_eq!(
        resolve_liquid_glass_tone(AppearanceLayerTone::Light, false, true, Some("dark")),
        AppearanceLayerTone::Dark
    );
    let expanded = resolve_expanded_liquid_glass_theme(DEFAULT_LIQUID_GLASS_DARK);
    assert_eq!(expanded.displacement_scale, 35.0);
    assert_eq!(expanded.elasticity, 0.0);
    let scales = resolve_channel_scales(20.0, 2.0);
    assert!((scales.red - 20.0).abs() < 1e-9);
    assert!((scales.green - 18.0).abs() < 1e-9);
    assert!((scales.blue - 16.0).abs() < 1e-9);
    assert!(
        (resolve_specular_map_strength(100.0) - LIQUID_GLASS_SPECULAR_MAP_CEILING).abs() < 1e-9
    );
    assert_eq!(resolve_specular_map_strength(f64::NAN), 0.0);
    assert_eq!(
        liquid_glass_transmission(AppearanceLayerTone::Light).transmit,
        0.5
    );
    assert_eq!(
        liquid_glass_transmission(AppearanceLayerTone::Light).luma,
        1.4
    );
    assert_eq!(
        liquid_glass_transmission(AppearanceLayerTone::Dark).transmit_sat,
        1.0
    );
    assert_eq!(
        liquid_glass_transmission(AppearanceLayerTone::Dark).luma,
        0.66
    );

    assert_eq!(
        resolve_material_mode(
            MaterialRole::Transport,
            MaterialContext {
                mode: SurfaceMaterial::LiquidGlass,
                reduced_effects: true,
                ..Default::default()
            }
        ),
        SurfaceMaterial::Standard
    );
    assert_eq!(
        reading_material_treatment("transparent").1,
        MIN_READING_FADE
    );
}

#[test]
fn cover_accent_adaptation_and_wcag_contrast_guard() {
    let overrides =
        create_theme_accent_token_overrides("#ff0000", ThemeTone::PureWhite, "#f4f4f7", true);
    assert_eq!(overrides.len(), 10);
    assert_ne!(overrides["color.primary.500"], "#ff0000"); // mixed 10% gray
    // Unreadable white accent on light background must fall back to #2563eb
    let fallback_light =
        create_theme_accent_token_overrides("#ffffff", ThemeTone::PureWhite, "#f4f4f7", true);
    assert_eq!(fallback_light["color.primary.500"], "#2563eb");

    let mut custom = get_built_in_theme_preset("builtin:twilight-echo-default")
        .unwrap()
        .clone();
    custom.id = "user:low-contrast".into();
    custom
        .overrides
        .pure_white
        .insert("surface.app".into(), "#ffffff".into());
    custom
        .overrides
        .pure_white
        .insert("color.neutral.900".into(), "#cccccc".into());
    custom.modes.appearance = Some(AppearanceModeSettings {
        contrast_guard: Some(ContrastGuardMode::Enforce),
        accent_source: Some(ThemeAppearanceAccentSource::Cover),
        ..Default::default()
    });

    let rt = resolve_theme_runtime(
        &ThemeSelection::User {
            id: custom.id.clone(),
        },
        Some(&custom),
        ThemeTone::PureWhite,
        Some("#1e40af"),
        &LiquidGlassSettings::default(),
    );
    assert!(!rt.contrast_diagnostics.is_empty());
    let enforced_ratio = theme_contrast_ratio(
        &rt.tokens["color.neutral.900"],
        &rt.tokens["surface.app"],
        "#ffffff",
    )
    .unwrap();
    assert!(enforced_ratio >= 4.5);
}

#[test]
fn css_extraction_and_workshop_compiler_work() {
    let img = png_data_url();
    let woff = woff2_data_url();
    let css = format!(
        r#"
        :root {{
            --te-primary-500: #1d4ed8;
            --te-app-bg-image: url('{img}');
        }}
        html[data-theme='dark'] {{
            --te-primary-500: #60a5fa;
        }}
        @font-face {{
            font-family: 'TestFont';
            src: url('{woff}') format('woff2');
        }}
        "#
    );
    let extracted = extract_theme_css(&css);
    assert!(
        extracted.diagnostics.is_empty(),
        "{:?}",
        extracted.diagnostics
    );
    assert_eq!(extracted.te_tokens_global["color.primary.500"], "#1d4ed8");
    assert_eq!(extracted.te_tokens_dark["color.primary.500"], "#60a5fa");
    assert_eq!(extracted.inline_data_uris.len(), 2);
    assert!(
        extracted
            .inline_data_uris
            .iter()
            .all(|d| d.valid_magic_bytes)
    );

    let bad_css = "@import 'https://evil.example/foo.css'; .x { background: url(rel.png); }";
    let diags = diagnose_workshop_css(bad_css, CssDiagnosticSource::Draft);
    assert!(diags.iter().any(|d| d.code == "css.import"));
    assert!(diags.iter().any(|d| d.code == "css.resource"));

    for &tmpl in WORKSHOP_TEMPLATE_IDS {
        let mut proj =
            create_workshop_template("12345678-1234-1234-1234-123456789abc", tmpl).unwrap();
        let report = diagnose_workshop_project(&proj);
        assert_eq!(
            report.errors, 0,
            "template {tmpl} diagnostics: {:?}",
            report.diagnostics
        );
        let compiled = compile_workshop_theme(&proj).expect("compile template");
        assert!(!compiled.css.is_empty());

        let json_bytes = serde_json::to_vec(&proj).unwrap();
        let reparsed = parse_teworkshop_bytes(&json_bytes).expect("reparse .teworkshop");
        assert_eq!(reparsed.id, proj.id);

        // Export .tep from Workshop project & roundtrip through `.tep` security parser
        proj.author = "Theme Author".into();
        let tep_bytes = write_workshop_tep_archive(&proj).expect("export .tep");
        let parsed_tep = parse_tep_theme_package(&tep_bytes).expect("parse exported .tep");
        assert_eq!(parsed_tep.manifest.api_version, 3);
        assert_eq!(parsed_tep.themes.len(), 1);
        assert!(parsed_tep.themes[0].stylesheet_css.is_some());
    }
}

#[test]
fn archive_security_rejects_malicious_tep_and_user_theme_zips() {
    let valid_plugin_json = serde_json::json!({
        "id": "com.test.theme",
        "name": "Test Theme",
        "version": "1.0.0",
        "description": "Valid test theme",
        "author": "Tester",
        "license": "MIT",
        "type": ["theme"],
        "apiVersion": 3,
        "engines": { "twilightEcho": ">=1.2.0" },
        "permissions": [],
        "contributes": {
            "themes": [{
                "id": "main",
                "name": "Main",
                "stylesheet": "theme.css"
            }]
        }
    });
    let manifest_bytes = serde_json::to_vec(&valid_plugin_json).unwrap();
    let css_bytes = b":root { --te-primary-500: #e11d48; }";

    // Reject path traversal in .tep
    let bad_traversal = build_zip(&[
        ("plugin.json", &manifest_bytes, None),
        ("theme.css", css_bytes, None),
        ("../escape.txt", b"oops", None),
    ]);
    assert!(matches!(
        parse_tep_theme_package(&bad_traversal),
        Err(ThemeError::ArchiveSecurity(_))
    ));

    // Reject unix symlink inside .tep (`add_symlink` sets 0o120000 in external attributes)
    let bad_symlink = {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            writer.start_file("plugin.json", opts).unwrap();
            writer.write_all(&manifest_bytes).unwrap();
            writer
                .add_symlink("theme.css", "/etc/passwd", opts)
                .unwrap();
            writer.finish().unwrap();
        }
        cursor.into_inner()
    };
    assert!(matches!(
        parse_tep_theme_package(&bad_symlink),
        Err(ThemeError::ArchiveSecurity(_))
    ));

    // Reject >2000 files inside .tep (`MAX_PLUGIN_PACKAGE_FILES = 2000`)
    let too_many_tep_files = {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            writer.start_file("plugin.json", opts).unwrap();
            writer.write_all(&manifest_bytes).unwrap();
            for i in 0..2001 {
                writer.start_file(format!("f{i}.txt"), opts).unwrap();
                writer.write_all(b"a").unwrap();
            }
            writer.finish().unwrap();
        }
        cursor.into_inner()
    };
    assert!(matches!(
        inspect_tep_archive_bytes(&too_many_tep_files),
        Err(ThemeError::ArchiveSecurity(_))
    ));

    // Reject pure theme plugin with main script or schemaVersion 3 on apiVersion 2
    let mut bad_api = valid_plugin_json.clone();
    bad_api["apiVersion"] = serde_json::json!(2);
    bad_api["contributes"]["themes"][0]["structured"] = serde_json::json!({
        "schemaVersion": 3,
        "variants": { "dark": { "tokens": { "color.primary.500": "#112233" } } }
    });
    let bad_api_zip = build_zip(&[
        ("plugin.json", &serde_json::to_vec(&bad_api).unwrap(), None),
        ("theme.css", css_bytes, None),
    ]);
    assert!(matches!(
        parse_tep_theme_package(&bad_api_zip),
        Err(ThemeError::InvalidPluginContribution(_))
    ));

    // User Theme Archive roundtrip with PNG, JPG, WEBP, WOFF2
    let base_preset = get_built_in_theme_preset("builtin:obsidian-glass").unwrap();
    let mut user_profile = base_preset.clone();
    user_profile.id = "user:archive-test".into();
    user_profile.base_theme_id = "builtin:obsidian-glass".into();
    user_profile.assets = Some(vec![
        ThemeAssetReference {
            id: "bg-png".into(),
            path: "bg.png".into(),
            r#type: ThemeAssetType::Image,
        },
        ThemeAssetReference {
            id: "bg-jpg".into(),
            path: "cover.jpg".into(),
            r#type: ThemeAssetType::Image,
        },
        ThemeAssetReference {
            id: "bg-webp".into(),
            path: "deco.webp".into(),
            r#type: ThemeAssetType::Image,
        },
        ThemeAssetReference {
            id: "font-sans".into(),
            path: "sans.woff2".into(),
            r#type: ThemeAssetType::Font,
        },
    ]);
    let mut icon_bindings = IndexMap::new();
    icon_bindings.insert(ThemeIconSlot::NavigationHome, "bg-png".into());
    user_profile.icon_bindings = Some(icon_bindings);

    let mut asset_payloads = IndexMap::new();
    asset_payloads.insert("bg.png".into(), minimal_png_bytes());
    asset_payloads.insert("cover.jpg".into(), minimal_jpg_bytes());
    asset_payloads.insert("deco.webp".into(), minimal_webp_bytes());
    asset_payloads.insert("sans.woff2".into(), minimal_woff2_bytes());

    let theme_zip =
        write_theme_archive_bytes(&user_profile, &asset_payloads).expect("write user theme zip");
    let parsed_zip = parse_theme_archive_bytes(&theme_zip).expect("parse user theme zip");
    assert_eq!(parsed_zip.asset_bytes.len(), 4);
    assert_eq!(
        resolve_theme_icon_url(Some(&parsed_zip.profile), ThemeIconSlot::NavigationHome),
        "theme-asset://asset/user%3Aarchive-test/bg.png"
    );

    // Reject spoofed magic bytes inside user theme archive (`assets/bg.png` contains JPEG bytes)
    let spoofed_doc = serde_json::json!({
        "schemaVersion": 2,
        "profile": user_profile,
        "assets": [{ "id": "bg-png", "path": "assets/bg.png", "type": "image" }]
    });
    let spoofed_zip = build_zip(&[
        (
            "theme.json",
            &serde_json::to_vec(&spoofed_doc).unwrap(),
            None,
        ),
        ("assets/bg.png", &minimal_jpg_bytes(), None),
    ]);
    assert!(matches!(
        parse_theme_archive_bytes(&spoofed_zip),
        Err(ThemeError::InvalidAsset(_))
    ));

    // Reject non-asset file in user theme archive
    let rogue_zip = build_zip(&[
        (
            "theme.json",
            &serde_json::to_vec(&spoofed_doc).unwrap(),
            None,
        ),
        ("assets/bg.png", &minimal_png_bytes(), None),
        ("rogue.txt", b"nope", None),
    ]);
    assert!(matches!(
        preflight_theme_archive_bytes(&rogue_zip),
        Err(ThemeError::ArchiveSecurity(_))
    ));
}

#[test]
fn workshop_repairs_background_palettes_and_profile_history() {
    // 1. Workshop contrast repair + layer CSS + asset decode checks
    let mut project =
        create_workshop_template("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa", "minimal").unwrap();
    project
        .tokens
        .pure_white
        .insert("surface.app".into(), "#ffffff".into());
    project
        .tokens
        .pure_white
        .insert("color.neutral.900".into(), "#d4d4d8".into());
    project.assets = Some(vec![WorkshopAsset {
        id: "img1".into(),
        name: "bad.png".into(),
        r#type: ThemeAssetType::Image,
        data_url: "data:image/png;base64,bm90LWEtcG5nLWZpbGUtYXQtYWxs".into(),
        license: "".into(),
        source: "".into(),
        original_data_url: None,
    }]);
    let mut layer = WorkshopLayer::new("hero", WorkshopLayerKind::Gradient);
    layer.condition = WorkshopLayerStateCondition::Listening;
    project.layers = Some(WorkshopToneLayers {
        pure_white: IndexMap::from([(WorkshopSurface::App, vec![layer])]),
        dark: IndexMap::new(),
    });
    let layer_css = compile_workshop_layers(&project);
    assert!(layer_css.contains("data-workshop-state='listening'"));

    let report = diagnose_workshop_project(&project);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "contrast.tokens")
    );
    assert!(report.diagnostics.iter().any(|d| d.code == "asset.decode"));
    let contrast_diag = report
        .diagnostics
        .iter()
        .find(|d| d.code == "contrast.tokens" && d.location.tone == Some(ThemeTone::PureWhite))
        .unwrap();
    let repaired = repair_workshop_diagnostic(&project, contrast_diag);
    let fixed_fg = &repaired.tokens.pure_white["color.neutral.900"];
    assert!(theme_contrast_ratio(fixed_fg, "#ffffff", "#ffffff").unwrap() >= 4.5);

    // 2. Background image palette + card CSS + presets
    let mut bg = AppBackgroundColorPair::default_for(None);
    bg.kind = AppBackgroundKind::Image;
    bg.image = png_data_url();
    bg.image_palette = Some(AppBackgroundImagePalette {
        image: bg.image.clone(),
        average: "#102030".into(),
        accent: "#3b82f6".into(),
        opacity: Some(1.0),
    });
    let palette =
        resolve_background_palette(&bg, AppearanceLayerTone::Dark).expect("resolved image palette");
    assert!(
        theme_contrast_ratio(
            &palette.reading_text,
            &palette.control_background,
            "#ffffff"
        )
        .unwrap()
            >= 4.5
    );
    assert_eq!(
        background_display_url("background://abc.png", 24.0),
        "background://abc.png?display=v1&blur=20"
    );

    let card_vars =
        card_css_variables(&CardAppearanceTheme::default_for(AppearanceLayerTone::Dark));
    assert_eq!(card_vars["--te-card-radius"], "16px");
    let frosted = apply_appearance_preset(&AppearanceDraft::default(), AppearancePreset::Frosted);
    assert!(frosted.card_appearance.enabled);
    assert_eq!(frosted.card_appearance.light.background_opacity, 60.0);

    // 3. History limit & M0 compatibility
    let base = get_built_in_theme_preset("builtin:obsidian-glass")
        .unwrap()
        .clone();
    assert!(theme_profiles_have_same_editable_state(&base, &base));
    let entries: Vec<ThemeProfileHistoryEntry> = (0..12)
        .map(|i| ThemeProfileHistoryEntry {
            saved_at: format!("2026-11-18T00:00:{i:02}Z"),
            profile: base.clone(),
        })
        .collect();
    assert_eq!(
        limit_theme_profile_history(&entries).len(),
        MAX_THEME_PROFILE_HISTORY_ENTRIES
    );

    assert_eq!(ThemeMode::System.resolve_tone(true), ThemeTone::Dark);
    let legacy = ThemeTokenOverrides {
        mode: ThemeMode::Light,
        tokens: IndexMap::from([("color.primary.500".into(), "#2563eb".into())]),
    };
    assert!(legacy.to_json_pretty().unwrap().contains("#2563eb"));
}

#[test]
fn partial_json_deserialization_font_normalization_and_image_palette_recipe() {
    // 1. Partial/legacy JSON deserialization succeeds via #[serde(default)]
    let bg: AppBackgroundSettings = serde_json::from_str(r##"{"global":{"light":"#abcdef"}}"##)
        .expect("partial AppBackgroundSettings");
    assert_eq!(bg.global.light, "#abcdef");
    assert_eq!(bg.global.dark, "#17181a");
    let norm_bg = normalize_app_background_settings(&bg);
    assert_eq!(norm_bg.pages.len(), 4);
    assert!(norm_bg.pages[&AppBackgroundPage::Local].inherit);

    let card: CardAppearanceSettings =
        serde_json::from_str(r#"{"enabled":true,"light":{"blurRadius":99}}"#)
            .expect("partial CardAppearanceSettings");
    assert!(card.enabled);
    let norm_card = normalize_card_appearance_settings(&card);
    assert_eq!(norm_card.light.blur_radius, 40.0);
    assert_eq!(norm_card.dark.border_radius, 16.0);

    let lg: LiquidGlassSettings = serde_json::from_str(
        r#"{"coverage":"expanded","homeCards":{"enabled":true},"light":{"blurAmount":200}}"#,
    )
    .expect("partial LiquidGlassSettings");
    let clamped_lg = clamp_liquid_glass_settings(lg);
    assert_eq!(clamped_lg.coverage, LiquidGlassCoverage::Functional);
    assert!(!clamped_lg.home_cards.enabled);
    assert_eq!(clamped_lg.light.blur_amount, 40.0);

    let layers: AppearanceLayersSettings = serde_json::from_str(
        r#"{"innerRadius":12,"scopes":{"card":{"dark":{"body":{"enabled":true}}}}}"#,
    )
    .expect("partial AppearanceLayersSettings");
    let norm_layers = normalize_appearance_layers_settings(&layers);
    assert_eq!(norm_layers.scopes.len(), 7);
    assert!(
        norm_layers.scopes[&AppearanceLayerScope::Card]
            .dark
            .body
            .enabled
    );

    // 2. normalize_app_font_family & normalize_app_accent_color
    assert_eq!(normalize_app_font_family(Some("inter")), "inter");
    assert_eq!(
        normalize_app_font_family(Some("local:  LXGW WenKai  ")),
        "local:LXGW WenKai"
    );
    assert_eq!(normalize_app_font_family(Some("local:bad;css")), "system");
    assert_eq!(normalize_app_font_family(Some("unknown")), "system");
    assert_eq!(normalize_app_accent_color(Some("violet"), "blue"), "violet");
    assert_eq!(
        normalize_app_accent_color(Some("#ABCDEF"), "blue"),
        "#abcdef"
    );
    assert_eq!(normalize_app_accent_color(Some("invalid"), "blue"), "blue");

    // 3. extract_image_palette_from_rgba (vibrant blue + neutral gray fallback)
    let mut blue_pixels = Vec::with_capacity(4 * 4 * 4);
    for _ in 0..16 {
        blue_pixels.extend_from_slice(&[30, 120, 240, 255]);
    }
    let pal = extract_image_palette_from_rgba(&blue_pixels, 4, 4, "background://wall.png")
        .expect("palette extracted");
    assert_eq!(pal.image, "background://wall.png");
    assert_eq!(pal.average, "#1e78f0");
    assert_eq!(pal.accent, "#1e78f0");
    assert_eq!(pal.opacity, Some(1.0));

    let gray_pixels: Vec<u8> = [120, 120, 120, 128].repeat(4);
    let gray_pal = extract_image_palette_from_rgba(&gray_pixels, 2, 2, "background://gray.png")
        .expect("gray palette extracted");
    assert_eq!(gray_pal.average, "#787878");
    assert_eq!(gray_pal.accent, "#787878");

    // 4. recommend_transparent_appearance
    let bright_white = [250u8, 250, 250, 255].repeat(16);
    let bright_recipe = recommend_transparent_appearance(&bright_white, 4, 4);
    assert_eq!(bright_recipe.text_tone, BackgroundTextTone::Dark);
    assert_eq!(bright_recipe.dim, 0.0);

    let dark_navy = [15u8, 20, 30, 255].repeat(16);
    let dark_recipe = recommend_transparent_appearance(&dark_navy, 4, 4);
    assert_eq!(dark_recipe.text_tone, BackgroundTextTone::Light);
    assert_eq!(dark_recipe.dim, 0.0);

    // Patchy bright quadrant should force dim > 0 with Light text
    let mut patchy = vec![20u8; 64 * 4];
    for idx in 0..16 {
        patchy[idx * 4] = 240;
        patchy[idx * 4 + 1] = 240;
        patchy[idx * 4 + 2] = 240;
        patchy[idx * 4 + 3] = 255;
    }
    for idx in 16..64 {
        patchy[idx * 4 + 3] = 255;
    }
    let patchy_recipe = recommend_transparent_appearance(&patchy, 8, 8);
    assert_eq!(patchy_recipe.text_tone, BackgroundTextTone::Light);
    assert!(patchy_recipe.dim > 0.0);
}

#[test]
fn all_7_builtin_preset_ids_have_single_builtin_prefix_and_resolve() {
    assert_eq!(BUILT_IN_PRESET_SPECS.len(), 7);
    assert_eq!(BUILT_IN_THEME_PRESETS.len(), 7);
    assert_eq!(BUILT_IN_THEME_PRESET_IDS.len(), 7);

    for (spec, materialized) in BUILT_IN_PRESET_SPECS
        .iter()
        .zip(BUILT_IN_THEME_PRESETS.iter())
    {
        assert_eq!(spec.id, materialized.id);
        assert_eq!(spec.name, materialized.name);
        assert!(
            spec.id.starts_with("builtin:"),
            "preset id must start with `builtin:`: {}",
            spec.id
        );
        assert!(
            !spec.id.starts_with("builtin:builtin:"),
            "preset id must never double-prefix `builtin:`: {}",
            spec.id
        );
        assert!(is_built_in_theme_preset_id(spec.id));
        assert!(BuiltInThemePresetId::from_str_id(spec.id).is_some());

        let resolved = get_built_in_theme_preset(spec.id)
            .unwrap_or_else(|| panic!("get_built_in_theme_preset failed for {}", spec.id));
        assert_eq!(resolved.id, spec.id);
        assert_eq!(resolved.name, spec.name);

        let double_prefixed = format!("builtin:{}", spec.id);
        assert!(
            get_built_in_theme_preset(&double_prefixed).is_none(),
            "double-prefixed id `{double_prefixed}` must not resolve as a canonical built-in id"
        );
    }
}

#[cfg(windows)]
#[test]
fn workshop_css_is_independent_of_the_window_thread_stack() {
    std::thread::Builder::new().stack_size(256 * 1024).spawn(|| {
        let css = "html[data-theme='dark'] { --te-primary-500: #60a5fa; } .track { background: url(relative.png); }";
        let extracted = extract_theme_css(css);
        assert_eq!(extracted.te_tokens_dark["color.primary.500"], "#60a5fa");
        assert!(extracted.diagnostics.iter().any(|d|d.code=="css.resource"));
    }).unwrap().join().unwrap();
}


#[test]
fn workshop_locates_late_import_at_utf16_at_keyword() {
    use twilight_theme::{CssDiagnosticSource,diagnose_workshop_css};
    let css=".合法{}\n/* 😀 @ */ @IMPORT \"sheet.css\";";
    let expected=css.lines().nth(1).unwrap().split("@IMPORT").next().unwrap().encode_utf16().count() as u32+1;
    let issues=diagnose_workshop_css(css,CssDiagnosticSource::Base);
    assert!(issues.iter().any(|e|e.code=="css.import"&&e.line==2&&e.column==expected&&e.source==CssDiagnosticSource::Base),"{issues:?}");
}
