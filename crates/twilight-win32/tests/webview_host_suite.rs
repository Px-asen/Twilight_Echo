use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use twilight_win32::wallpaper_engine::{
    ClampedWallpaperLayout, WALLPAPER_FAILURE_OFFLINE_THRESHOLD, WallpaperEngineBridge,
    WallpaperEngineState, WallpaperFit, WallpaperKind, WallpaperQuality, WallpaperServiceTracker,
    clamp_mini_player_quality, clamp_mini_scene_fps,
};
use twilight_win32::webview_host::{
    resolve_experience_cover,
    EXPERIENCE_CSP, ExperienceResourceConfig, MAX_EXPERIENCE_IN_FLIGHT,
    authorize_bridge_request, build_bridge_bootstrap_script, build_wallpaper_layout_script,
    compute_scene_cover_rect, default_wallpaper_sandbox_policy, experience_entry_url,
    experience_origin, mime_for_experience_path, parse_guest_bridge_version, request_byte_limit,
    required_permission_for_method, resolve_experience_resource, resolve_wallpaper_offscreen_size,
    scale_logical_bounds_for_dpi, validate_experience_entry_rel, validate_external_https_url,
    validate_wallpaper_navigation, wallpaper_scene_raster_size,
};

#[test]
fn experience_cover_cache_keeps_origin_path_and_image_boundaries() {
    let tmp=tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("album.png"),b"fixture-png").unwrap();
    std::fs::write(tmp.path().join("settings.json"),b"private").unwrap();
    let roots=vec![tmp.path().to_owned()];let base="https://com.example.cover.plugin-ui.twilight.local/_covers/";
    let image=resolve_experience_cover("com.example.cover",&roots,&format!("{base}album.png?rev=2"),"GET").unwrap();
    assert_eq!(image.body,b"fixture-png");assert_eq!(image.content_type,"image/png");
    for url in [format!("{base}settings.json"),format!("{base}%2e%2e/settings.json"),"https://other.plugin-ui.twilight.local/_covers/album.png".into()] {
        assert!(resolve_experience_cover("com.example.cover",&roots,&url,"GET").is_err());
    }
    assert!(resolve_experience_cover("com.example.cover",&roots,&format!("{base}album.png"),"POST").is_err());
    let mut dto=serde_json::json!({"albums":[{"coverUrl":"cover://album.png?rev=2","id":"album-1"}]});
    twilight_win32::webview_host::map_cover_urls(&mut dto,"https://com.example.cover.plugin-ui.twilight.local");
    assert_eq!(dto["albums"][0]["coverUrl"],format!("{base}album.png?rev=2"));
}

fn make_temp_plugin_tree() -> (tempfile::TempDir, ExperienceResourceConfig) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let vroot = tmp.path().join("1.2.0");
    let ui_dir = vroot.join("ui");
    let sub_dir = ui_dir.join("assets");
    std::fs::create_dir_all(&sub_dir).unwrap();
    std::fs::write(ui_dir.join("index.html"), "<html><body>ok</body></html>").unwrap();
    std::fs::write(sub_dir.join("app.js"), "console.log('ok');").unwrap();
    std::fs::write(sub_dir.join("mod.mjs"), "export default 1;").unwrap();
    std::fs::write(sub_dir.join("style.css"), "body{}").unwrap();
    std::fs::write(sub_dir.join("bad.exe"), b"MZ").unwrap();
    std::fs::write(sub_dir.join("bad.wasm"), b"\0asm").unwrap();
    std::fs::write(vroot.join("secret.json"), "{\"secret\":true}").unwrap();

    let cfg = ExperienceResourceConfig {
        plugin_id: "com.example.TestPlugin".into(),
        version: "1.2.0".into(),
        version_root: vroot,
        entry_rel: "ui/index.html".into(),
    };
    (tmp, cfg)
}

#[test]
fn experience_origin_and_entry_url_isolation() {
    let origin = experience_origin("com.example.TestPlugin").unwrap();
    assert_eq!(origin, "https://com.example.testplugin.plugin-ui.twilight.local");

    let url = experience_entry_url("com.example.TestPlugin", "1.2.0", "ui/index.html").unwrap();
    assert_eq!(
        url,
        "https://com.example.testplugin.plugin-ui.twilight.local/1.2.0/ui/index.html"
    );

    assert!(experience_origin("bad/plugin").is_err());
    assert!(experience_origin("../escape").is_err());
    assert!(experience_entry_url("good.plugin", "1.0.0", "../index.html").is_err());
    assert!(experience_entry_url("good.plugin", "1.0.0", "ui/script.js").is_err());

    // Electron `/^[a-zA-Z0-9_/-]+\.html$/` parity: reject `.html`, `..html`, `ui/.html`, `ui/..html`
    assert!(!validate_experience_entry_rel(".html"));
    assert!(!validate_experience_entry_rel("..html"));
    assert!(!validate_experience_entry_rel("ui/.html"));
    assert!(!validate_experience_entry_rel("ui/..html"));
    assert!(!validate_experience_entry_rel("ui/a.b.html"));
    assert!(!validate_experience_entry_rel("ui//index.html"));
    assert!(validate_experience_entry_rel("index.html"));
    assert!(validate_experience_entry_rel("ui/sub-dir/main_2.html"));
}

#[test]
fn resolve_resource_enforces_containment_headers_and_methods() {
    let (_tmp, cfg) = make_temp_plugin_tree();
    let ok_url =
        "https://com.example.testplugin.plugin-ui.twilight.local/1.2.0/ui/index.html";

    let get_res = resolve_experience_resource(&cfg, ok_url, "GET").expect("GET html");
    assert_eq!(get_res.content_type, "text/html; charset=utf-8");
    assert!(!get_res.body.is_empty());
    assert!(get_res
        .headers
        .iter()
        .any(|(k, v)| *k == "X-Content-Type-Options" && v == "nosniff"));
    assert!(get_res
        .headers
        .iter()
        .any(|(k, v)| *k == "Cache-Control" && v == "no-store"));
    assert!(get_res
        .headers
        .iter()
        .any(|(k, v)| *k == "Content-Security-Policy" && v == EXPERIENCE_CSP));

    let head_res = resolve_experience_resource(&cfg, ok_url, "HEAD").expect("HEAD html");
    assert!(head_res.body.is_empty());
    assert_eq!(head_res.content_type, "text/html; charset=utf-8");

    let post_rej = resolve_experience_resource(&cfg, ok_url, "POST").unwrap_err();
    assert_eq!(post_rej.status, 405);

    // Traversal & outside dirname(entry_rel)
    for bad in [
        "http://com.example.testplugin.plugin-ui.twilight.local/1.2.0/ui/index.html",
        "https://other.plugin-ui.twilight.local/1.2.0/ui/index.html",
        "https://user@com.example.testplugin.plugin-ui.twilight.local/1.2.0/ui/index.html",
        "https://com.example.testplugin.plugin-ui.twilight.local:8443/1.2.0/ui/index.html",
        "https://com.example.testplugin.plugin-ui.twilight.local/1.2.0/ui/../secret.json",
        "https://com.example.testplugin.plugin-ui.twilight.local/1.2.0/secret.json",
        "https://com.example.testplugin.plugin-ui.twilight.local/1.2.0/ui/%2e%2e/secret.json",
        "https://com.example.testplugin.plugin-ui.twilight.local/1.2.0/ui/assets%5capp.js",
        "https://com.example.testplugin.plugin-ui.twilight.local/1.2.0/ui/assets%2fapp.js",
        "https://com.example.testplugin.plugin-ui.twilight.local/1.2.0/ui/assets/app.js%00.html",
    ] {
        let err = resolve_experience_resource(&cfg, bad, "GET").unwrap_err();
        assert_eq!(err.status, 403, "expected 403 for {bad}, got {err:?}");
    }

    // Disallowed MIME types
    for bad_mime in [
        "https://com.example.testplugin.plugin-ui.twilight.local/1.2.0/ui/assets/bad.exe",
        "https://com.example.testplugin.plugin-ui.twilight.local/1.2.0/ui/assets/bad.wasm",
    ] {
        let err = resolve_experience_resource(&cfg, bad_mime, "GET").unwrap_err();
        assert_eq!(err.status, 403);
    }

    // Missing file inside dirname(entry_rel) returns 404 (not 403)
    for missing_url in [
        "https://com.example.testplugin.plugin-ui.twilight.local/1.2.0/ui/does-not-exist.html",
        "https://com.example.testplugin.plugin-ui.twilight.local/1.2.0/ui/assets/missing.js",
        "https://com.example.testplugin.plugin-ui.twilight.local/1.2.0/ui/missing_dir/sub.html",
    ] {
        let err = resolve_experience_resource(&cfg, missing_url, "GET").unwrap_err();
        assert_eq!(err.status, 404, "expected 404 for {missing_url}, got {err:?}");
    }

    // Missing file outside dirname(entry_rel) still returns 403
    let outside_missing =
        "https://com.example.testplugin.plugin-ui.twilight.local/1.2.0/other/missing.html";
    assert_eq!(
        resolve_experience_resource(&cfg, outside_missing, "GET")
            .unwrap_err()
            .status,
        403
    );

    // Allowed MIME types
    for ext in [
        "html", "js", "mjs", "css", "json", "glb", "woff2", "png", "jpg", "jpeg", "webp", "svg",
        "ogg", "txt", "pdf",
    ] {
        assert!(
            mime_for_experience_path(&PathBuf::from(format!("file.{ext}"))).is_some(),
            "missing mime for .{ext}"
        );
    }
    assert!(mime_for_experience_path(&PathBuf::from("file.exe")).is_none());
    assert!(mime_for_experience_path(&PathBuf::from("file.bat")).is_none());
    assert!(mime_for_experience_path(&PathBuf::from("file.wasm")).is_none());
}

#[test]
fn authorize_bridge_request_enforces_permissions_limits_and_inflight_cap() {
    let perms = vec!["ui:inject".to_string(), "player:observe".to_string()];

    assert_eq!(required_permission_for_method("player.state"), Some("player:observe"));
    assert_eq!(required_permission_for_method("plugin.request"), Some("network"));
    assert_eq!(required_permission_for_method("unknown.method"), None);

    assert_eq!(request_byte_limit("player.state"), 256 * 1024);
    assert_eq!(request_byte_limit("music.metadata.operate"), 5 * 1024 * 1024);
    assert_eq!(request_byte_limit("files.export"), 5 * 1024 * 1024);
    assert_eq!(request_byte_limit("music.metadata.write"), 17 * 1024 * 1024);

    assert_eq!(
        authorize_bridge_request("player.state", 128, &perms, 0).unwrap(),
        "player:observe"
    );
    assert_eq!(
        authorize_bridge_request("host.capabilities", 64, &perms, 15).unwrap(),
        "ui:inject"
    );

    let cap_err =
        authorize_bridge_request("player.state", 128, &perms, MAX_EXPERIENCE_IN_FLIGHT).unwrap_err();
    assert_eq!(cap_err.message, "Too many requests");

    let size_err = authorize_bridge_request("player.state", 256 * 1024 + 1, &perms, 0).unwrap_err();
    assert_eq!(size_err.message, "Request too large");

    let perm_err = authorize_bridge_request("player.play", 64, &perms, 0).unwrap_err();
    assert!(perm_err.message.contains("Experience operation denied"));

    let unknown_err = authorize_bridge_request("evil.eval", 64, &perms, 0).unwrap_err();
    assert!(unknown_err.message.contains("Experience operation denied"));
}

#[test]
fn validate_external_https_url_blocks_unsafe_schemes_and_userinfo() {
    assert!(validate_external_https_url("https://example.com/docs?q=1"));
    assert!(!validate_external_https_url("http://example.com/"));
    assert!(!validate_external_https_url("file:///C:/Windows/win.ini"));
    assert!(!validate_external_https_url("javascript:alert(1)"));
    assert!(!validate_external_https_url("https://user@example.com/"));
    assert!(!validate_external_https_url("https://user:pass@example.com/"));
    assert!(!validate_external_https_url("https://example.com/\r\nInjected"));
}

#[test]
fn bridge_bootstrap_script_preserves_sandbox_and_message_channel() {
    let origin = "https://demo.plugin-ui.twilight.local";
    let script = build_bridge_bootstrap_script(origin);
    assert!(script.contains("twilight-experience-ready"));
    assert!(script.contains("twilight-experience-connect"));
    assert!(script.contains("twilight-experience-tone"));
    assert!(script.contains("MessageChannel"));
    assert!(script.contains("window.chrome && window.chrome.webview"));
    assert!(script.contains("nativePostMessage.apply(this, arguments)"));
    assert!(!script.contains("nativePostMessage(data, targetOriginOrOptions, transfer)"));
    assert!(!script.contains("window.api"));
    assert!(!script.contains("window.require"));
}

#[test]
fn parse_guest_bridge_version_rejects_fractional_strings_and_u64_truncation() {
    assert_eq!(parse_guest_bridge_version(&serde_json::json!({})).unwrap(), 1);
    assert_eq!(
        parse_guest_bridge_version(&serde_json::json!({ "bridgeVersion": null })).unwrap(),
        1
    );
    assert_eq!(
        parse_guest_bridge_version(&serde_json::json!({ "bridgeVersion": 2 })).unwrap(),
        2
    );
    assert!(parse_guest_bridge_version(&serde_json::json!({ "bridgeVersion": 1.5 })).is_err());
    assert!(parse_guest_bridge_version(&serde_json::json!({ "bridgeVersion": "2" })).is_err());
    assert!(parse_guest_bridge_version(&serde_json::json!({ "bridgeVersion": -1 })).is_err());
    assert!(
        parse_guest_bridge_version(&serde_json::json!({ "bridgeVersion": 4294967298u64 })).is_err()
    );
}

#[test]
fn wallpaper_sandbox_policy_and_16_9_scene_geometry() {
    let policy =
        default_wallpaper_sandbox_policy("http://127.0.0.1:3100", true, false).unwrap();
    assert!(policy.muted);
    assert!(policy.interactive);
    assert!(validate_wallpaper_navigation(
        &policy,
        "http://127.0.0.1:3100/web/demo/index.html"
    ));
    assert!(!validate_wallpaper_navigation(&policy, "https://evil.example/"));
    assert!(!validate_wallpaper_navigation(&policy, "file:///C:/test.html"));
    assert!(!validate_wallpaper_navigation(
        &policy,
        "http://user@127.0.0.1:3100/web/demo/index.html"
    ));
    assert!(!validate_wallpaper_navigation(
        &policy,
        "http://127.0.0.1:3100/web/../secret"
    ));
    assert!(!validate_wallpaper_navigation(
        &policy,
        "http://127.0.0.1:3100/web/%252e%252e/secret"
    ));
    assert!(!validate_wallpaper_navigation(
        &policy,
        "http://127.0.0.1:3100/web/%25%32%65%25%32%65/secret"
    ));

    // Scene offscreen size remains locked to 16:9 regardless of non-16:9 window resizes
    let scene_p720 = wallpaper_scene_raster_size(WallpaperQuality::P720);
    assert_eq!(scene_p720, (1280, 720));
    assert_eq!(
        resolve_wallpaper_offscreen_size(900, 900, true, scene_p720),
        (1280, 720)
    );
    assert_eq!(
        resolve_wallpaper_offscreen_size(600, 1400, true, (1600, 900)),
        (1600, 900)
    );
    assert_eq!(
        resolve_wallpaper_offscreen_size(1600, 900, true, (1280, 720)),
        (1600, 900)
    );
    assert_eq!(
        resolve_wallpaper_offscreen_size(900, 900, false, (1280, 720)),
        (900, 900)
    );

    // HiDPI scaling for interactive WS_CHILD bounds
    assert_eq!(
        scale_logical_bounds_for_dpi((100, 50, 800, 600), 96),
        (100, 50, 800, 600)
    );
    assert_eq!(
        scale_logical_bounds_for_dpi((100, 50, 800, 600), 144),
        (150, 75, 1200, 900)
    );
    assert_eq!(
        scale_logical_bounds_for_dpi((100, 50, 800, 600), 192),
        (200, 100, 1600, 1200)
    );

    let scene_policy =
        default_wallpaper_sandbox_policy("http://127.0.0.1:3100", true, true).unwrap();
    assert!(!scene_policy.interactive);
    assert!(scene_policy.muted);
    assert!(default_wallpaper_sandbox_policy("https://example.com:3100", false, false).is_err());

    // 16:9 cover on 1000x1000 square viewport expands width to ~1777.78
    let (x, y, w, h) = compute_scene_cover_rect(1000.0, 1000.0, WallpaperFit::Cover);
    assert!((h - 1000.0).abs() < 0.01);
    assert!((w - 1777.7778).abs() < 0.1);
    assert!((x - (1000.0 - w) * 0.5).abs() < 0.01);
    assert!(y.abs() < 0.01);

    let layout = ClampedWallpaperLayout {
        fit: WallpaperFit::Cover,
        scrim: 28.0,
        offset_x: 10.0,
        offset_y: -5.0,
        offset_z: 100.0,
        zoom: 120.0,
    };
    let js = build_wallpaper_layout_script(&layout, true);
    assert!(js.contains("perspective(1200px)"));
    assert!(js.contains("m.muted = true"));
}

#[tokio::test]
async fn wallpaper_engine_loopback_bridge_handles_modes_and_toggles() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let state = Arc::new(Mutex::new(serde_json::json!({
        "active": true,
        "id": "scene-1",
        "type": "web",
        "scene": true,
        "url": "/scene-live/index.html?type=scene&src=scene-1&sceneFps=60",
        "paused": false,
        "interactive": false,
        "fit": "cover",
        "scrim": 24,
        "quality": "original",
        "miniCover": true,
        "playbackBg": true,
        "offsetX": 0,
        "offsetY": 0,
        "offsetZ": 0,
        "zoom": 100
    })));
    let state_srv = state.clone();

    let server_handle = std::thread::spawn(move || {
        for _ in 0..3 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let first_line = req.lines().next().unwrap_or("");
            let body_pos = req.find("\r\n\r\n").map(|i| i + 4).unwrap_or(req.len());
            let req_body = &req[body_pos..];

            let resp_body = if first_line.starts_with("GET /api/state") {
                state_srv.lock().unwrap().to_string()
            } else if first_line.starts_with("POST /api/control") {
                let parsed: serde_json::Value =
                    serde_json::from_str(req_body).unwrap_or_default();
                let action = parsed["action"].as_str().unwrap_or("");
                let value = parsed["value"].as_bool().unwrap_or(true);
                if action == "playback-bg" && !value {
                    serde_json::json!({
                        "ok": false,
                        "error": "simulated control failure"
                    })
                    .to_string()
                } else {
                    let mut g = state_srv.lock().unwrap();
                    if action == "mini-cover" {
                        g["miniCover"] = serde_json::json!(value);
                    }
                    serde_json::json!({
                        "ok": true,
                        "state": g.clone()
                    })
                    .to_string()
                }
            } else {
                "{}".to_string()
            };

            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                resp_body.len(),
                resp_body
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });

    let bridge = WallpaperEngineBridge::new(format!("http://{addr}")).unwrap();
    let st = bridge.get_state().await.unwrap();
    assert!(st.active);
    assert!(st.scene);
    assert_eq!(st.kind, Some(WallpaperKind::Web));
    assert!(st.mini_cover);
    assert!(st.playback_bg);
    assert_eq!(
        bridge.resolve_relative_url(&st.url),
        format!("http://{addr}/scene-live/index.html?type=scene&src=scene-1&sceneFps=60")
    );
    assert_eq!(clamp_mini_player_quality(st.quality), WallpaperQuality::P720);
    assert_eq!(clamp_mini_scene_fps(Some(60)), 30);

    let ok_res = bridge.control("mini-cover", Some(false)).await.unwrap();
    assert!(ok_res.ok);
    assert!(!ok_res.state.unwrap().mini_cover);

    let fail_res = bridge.control("playback-bg", Some(false)).await.unwrap();
    assert!(!fail_res.ok);
    assert_eq!(fail_res.error.as_deref(), Some("simulated control failure"));

    // Legacy JSON defaults miniCover & playbackBg to true when omitted
    let legacy: WallpaperEngineState =
        serde_json::from_str(r#"{"active":false}"#).unwrap();
    assert!(legacy.mini_cover);
    assert!(legacy.playback_bg);

    let mut tracker = WallpaperServiceTracker::default();
    tracker.record_success();
    assert!(tracker.is_available());
    for i in 1..WALLPAPER_FAILURE_OFFLINE_THRESHOLD {
        assert!(!tracker.record_failure(), "unexpected offline at failure {i}");
    }
    assert!(tracker.record_failure());
    assert!(!tracker.is_available());

    let _ = server_handle.join();
}
