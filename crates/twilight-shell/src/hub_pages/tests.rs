use super::*;
use serde_json::json;
use std::sync::Mutex;

#[test]
fn streaming_filter_sort_and_duration_formatting_work() {
    assert_eq!(format_duration_mmss(0.0), "--:--");
    assert_eq!(format_duration_mmss(125.9), "2:05");
    assert_eq!(format_duration_mmss(3665.0), "1:01:05");
    assert_eq!(format_byte_size(512), "512 B");
    assert_eq!(format_byte_size(1536), "1.5 KB");
    assert_eq!(format_byte_size(120 * 1024 * 1024), "120 MB");

    let detail = StreamingDetailState {
        kind: StreamingDetailKind::Playlist,
        item_id: "pl-1".into(),
        title: "Daily".into(),
        subtitle: "30".into(),
        cover_url: None,
        description: None,
        tracks: vec![
            StreamingTrackItem {
                id: "1".into(),
                title: "Zebra".into(),
                artist: "Beta".into(),
                artist_id: None,
                album: "Alb1".into(),
                album_id: None,
                duration_sec: 200.0,
                cover_url: None,
                explicit: false,
                liked: false,
                downloadable: true,
                mv_id: None,
                source_label: None,
                cloud_song_id: None,
                bitrate_kbps: None,
                file_size_bytes: None,
            },
            StreamingTrackItem {
                id: "2".into(),
                title: "Alpha".into(),
                artist: "Gamma".into(),
                artist_id: None,
                album: "Alb2".into(),
                album_id: None,
                duration_sec: 120.0,
                cover_url: None,
                explicit: true,
                liked: true,
                downloadable: false,
                mv_id: None,
                source_label: None,
                cloud_song_id: None,
                bitrate_kbps: None,
                file_size_bytes: None,
            },
        ],
        artist_albums: vec![],
        sort: StreamingSortField::Title,
        ascending: true,
        filter_query: "".into(),
        loading: false,
    };
    let sorted = filtered_sorted_detail_tracks(&detail);
    assert_eq!(sorted.len(), 2);
    assert_eq!(sorted[0].id, "2");
    assert_eq!(sorted[1].id, "1");
}

#[test]
fn login_qr_codes_and_action_bus_dispatch() {
    assert_eq!(QrLoginStatus::from_ncm_code(801), QrLoginStatus::Ready);
    assert_eq!(QrLoginStatus::from_ncm_code(802), QrLoginStatus::Scanned);
    assert_eq!(QrLoginStatus::from_ncm_code(800), QrLoginStatus::Expired);
    assert_eq!(QrLoginStatus::from_ncm_code(803), QrLoginStatus::Success);
    assert_eq!(QrLoginStatus::from_ncm_code(500), QrLoginStatus::Error);

    let log = Arc::new(Mutex::new(Vec::new()));
    let log_c = log.clone();
    let bus = LoginActions::with_handler(move |a| {
        log_c.lock().unwrap().push(a.clone());
    });
    bus.emit(&LoginAction::SelectMethod(LoginMethod::PhoneCaptcha));
    bus.emit(&LoginAction::PollQrStatus);
    assert_eq!(
        log.lock().unwrap().as_slice(),
        &[
            LoginAction::SelectMethod(LoginMethod::PhoneCaptcha),
            LoginAction::PollQrStatus
        ]
    );
}

#[test]
fn radio_m3u_pls_and_podcast_progress_helpers() {
    let m3u = "#EXTM3U\n#EXTINF:-1,Jazz FM\nhttps://stream.example.com/jazz\n#EXTINF:-1,BBC\nhttp://stream.example.com/bbc";
    assert_eq!(parse_m3u_pls_preview_count(m3u), 2);
    let pls = "[playlist]\nFile1=https://stream.example.com/1\nTitle1=One\nFile2=http://stream.example.com/2";
    assert_eq!(parse_m3u_pls_preview_count(pls), 2);

    let ep = PodcastEpisodeItem {
        guid: "g1".into(),
        title: "Ep 1".into(),
        duration_sec: 1000.0,
        progress_sec: 250.0,
        playback_rate: 1.5,
        published_at: None,
        completed: false,
        summary: None,
        audio_url: "https://example.com/1.mp3".into(),
    };
    let (pct, label) = format_episode_progress(&ep);
    assert!((pct - 25.0).abs() < 1e-6);
    assert_eq!(label, "剩余 12:30");
}

#[test]
fn network_protocols_breadcrumbs_and_cache_ratio() {
    assert_eq!(NetworkProtocolKind::all().len(), 8);
    assert_eq!(NetworkProtocolKind::Smb.default_port(), 445);
    assert_eq!(NetworkProtocolKind::Nfs.default_port(), 2049);
    assert_eq!(NetworkProtocolKind::Dlna.default_port(), 1900);

    let crumbs = normalize_breadcrumbs("/music/lossless/flac/");
    assert_eq!(
        crumbs,
        vec![
            ("/".into(), "/".into()),
            ("music".into(), "/music".into()),
            ("lossless".into(), "/music/lossless".into()),
            ("flac".into(), "/music/lossless/flac".into()),
        ]
    );
    let util = network_cache_utilization(&NetworkCacheStatus {
        total_bytes: 512,
        entry_count: 4,
        max_bytes: 1024,
    });
    assert!((util - 0.5).abs() < 1e-6);
}

#[test]
fn zones_alignment_metrics_and_bridge_rates() {
    let grp = SyncGroupCard {
        id: "g1".into(),
        name: "Studio".into(),
        revision: 3,
        mix_state:"off".into(),mix_reason:String::new(),
        phase: SyncPhaseKind::Playing,
        skew_ms: Some(3.2),
        range_ms: Some(4.0),
        tolerance_ms: 8.0,
        transport_clock:None,
        playing: true,
        volume: 0.9,
        track_title: None,
        cover_url:None,
        format_line:None,
        track_artist: None,
        automix_enabled: true,
        members: vec![],
        error: None,
    };
    let m = compute_sync_alignment_metrics(&grp);
    assert!(m.measured);
    assert!(m.aligned);
    assert!((m.skew_percent - 16.0).abs() < 1e-5);
    assert!(allowed_bridge_sample_rates("dop-int24-le").contains(&352_800));
    assert!(allowed_bridge_sample_rates("dsd-int8-lsb1").contains(&2_822_400));
    assert!(allowed_bridge_sample_rates("float32-le").contains(&48_000));
}

#[test]
fn plugin_market_filters_and_declarative_experience_schema_21_widgets() {
    let model = PluginPageModel {
        active_tab: PluginTab::Market,
        search_query: "lyric".into(),
        category_filter: PluginCategoryFilter::Ui,
        author_filter: String::new(),
        market: vec![
            MarketPluginItem {
                id: "p1".into(),
                name: "AMLL Lyric Lab".into(),
                version: "1.2.0".into(),
                author: "Echo".into(),
                description: "Spring physics".into(),
                types: vec!["ui".into()],
                tags: vec![],
                repository: None,
                install_state: "update-available".into(),
                signature_status: "verified".into(),
                key_fingerprint_sha256: Some("abcdef1234567890".into()),
                trust_tone: PluginTrustTone::Verified,
                permissions: vec![],
            },
            MarketPluginItem {
                id: "p2".into(),
                name: "QQ Audio".into(),
                version: "1.0.0".into(),
                author: "Echo".into(),
                description: "Provider".into(),
                types: vec!["provider".into()],
                tags: vec![],
                repository: None,
                install_state: "installed".into(),
                signature_status: "verified".into(),
                key_fingerprint_sha256: None,
                trust_tone: PluginTrustTone::Pinned,
                permissions: vec![],
            },
        ],
        ..Default::default()
    };
    let filtered = filter_market_plugins(&model);
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].id, "p1");
    assert_eq!(plugin_updates(&model).len(), 1);

    let schema = json!({
        "version": 1,
        "title": "Demo Panel",
        "state": {
            "enabled": true,
            "gain": 3.5,
            "tab": "t1",
            "mode": "a",
            "query": "hello",
            "items": [
                { "title": "Track One" },
                { "title": "Track Two" }
            ]
        },
        "root": {
            "kind": "column",
            "gap": 8,
            "children": [
                {
                    "kind": "row",
                    "wrap": true,
                    "children": [
                        { "kind": "text", "value": "Header", "bold": true, "tone": "accent" },
                        { "kind": "icon", "name": "music" },
                        { "kind": "badge", "label": "Hi-Res", "tone": "success" },
                        { "kind": "spacer", "flex": true },
                        { "kind": "divider", "vertical": true },
                        { "kind": "button", "label": "Run", "actionId": "run" }
                    ]
                },
                {
                    "kind": "grid",
                    "columns": 2,
                    "children": [
                        { "kind": "card", "title": "Controls", "children": [
                            { "kind": "toggle", "label": "Active", "bindKey": "enabled" },
                            { "kind": "slider", "label": "Gain", "bindKey": "gain", "min": -12.0, "max": 12.0, "value": 0.0 },
                            { "kind": "textInput", "placeholder": "Search", "bindKey": "query" },
                            { "kind": "select", "bindKey": "mode", "options": [{"label": "A", "value": "a"}, {"label": "B", "value": "b"}] },
                            { "kind": "progress", "value": 40.0, "max": 100.0 }
                        ]},
                        { "kind": "stack", "children": [
                            { "kind": "shaderSlot", "effectId": "liquid-glass" },
                            { "kind": "coverImage", "width": 48, "height": 48 }
                        ]}
                    ]
                },
                {
                    "kind": "tabs",
                    "bindKey": "tab",
                    "tabs": [
                        {
                            "id": "t1",
                            "label": "Queue",
                            "content": {
                                "kind": "scrollView",
                                "maxHeight": 200,
                                "child": {
                                    "kind": "virtualList",
                                    "bindItems": "items",
                                    "itemTemplate": { "kind": "text", "value": "fallback", "bindKey": "$item.title" }
                                }
                            }
                        }
                    ]
                }
            ]
        }
    });
    let doc = ExperienceUiDocument::from_json(&schema).unwrap();
    let list_items = resolve_virtual_list_items(&doc.state, "items", None);
    assert_eq!(list_items.len(), 2);

    let snake_schema = json!({
        "version": 1,
        "state": { "items": [{ "title": "A" }] },
        "root": {
            "kind": "scrollView",
            "max_height": 180,
            "child": {
                "kind": "virtualList",
                "bind_items": "items",
                "item_template": {
                    "kind": "button",
                    "label": "Go",
                    "action_id": "go"
                }
            }
        }
    });
    assert!(ExperienceUiDocument::from_json(&snake_schema).is_ok());

    let renderer = DeclarativeExperienceRenderer::from_document(
        "com.example.demo",
        doc,
        ExperienceUiActions::default(),
    );
    assert_eq!(renderer.plugin_id, "com.example.demo");
}

#[test]
fn rhine_lab_3d_projection_and_tonearm_angles() {
    let proj_flat = project_3d_platter_ellipse(120.0, 0.0, 60.0);
    assert!((proj_flat.rx - 120.0).abs() < 1e-4);
    assert!((proj_flat.ry - 60.0).abs() < 1e-4);
    assert!(proj_flat.depth_offset_y > 5.0);

    assert!((resolve_tonearm_angle_rad(false, 0.5) - (-0.48)).abs() < 1e-6);
    assert!((resolve_tonearm_angle_rad(true, 0.0) - (-0.08)).abs() < 1e-6);
    assert!((resolve_tonearm_angle_rad(true, 1.0) - 0.26).abs() < 1e-6);
}

#[test]
fn secret_input_uses_masked_bohr_input_and_preserves_display_contract() {
    let pal = HubPalette {
        embedded:false,
        primary: gpui::white(),
        primary_soft: gpui::white(),
        primary_line: gpui::white(),
        card_bg: gpui::black(),
        card_border: gpui::white(),
        subtle_bg: gpui::black(),
        hover_bg: gpui::black(),
        active_bg: gpui::black(),
        fg: gpui::white(),
        fg_muted: gpui::white(),
        danger: gpui::white(),
        danger_soft: gpui::black(),
        success: gpui::white(),
        warning: gpui::white(),
        info: gpui::white(),
        radius_sm: px(6.0),
        radius_md: px(8.0),
        radius_lg: px(12.0),
    };
    let _input = build_secret_input(
        "net-in-pass",
        "s3cr3t!".to_string(),
        "密码",
        false,
        None,
        &pal,
        |_, _, _| {},
        Some(Arc::new(|_, _, _| {})),
    );
    assert_eq!(
        BohrInput::format_display_text("s3cr3t!", "密码", true),
        SharedString::from("•••••••")
    );
    assert_eq!(
        BohrInput::format_display_text("", "密码", true),
        SharedString::from("密码")
    );
    let _zone = build_secret_input(
        "zone-peer-in",
        "twilight-bridge://127.0.0.1:49321?token=abc".to_string(),
        "twilight-bridge://host:port?token=...&fp=...",
        false,
        None,
        &pal,
        |_, _, _| {},
        None,
    );
}
