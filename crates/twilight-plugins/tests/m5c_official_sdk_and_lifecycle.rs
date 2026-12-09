use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use tempfile::TempDir;
use tokio::sync::Mutex;
use twilight_plugins::experience::{
    ExperienceActionEvent, ExperienceUiSchema, normalize_experiences,
};
use twilight_plugins::manifest::validate_plugin_manifest;
use twilight_plugins::ncm::gateway::{NcmGatewayConfig, PureRustNcmGateway};
use twilight_plugins::package::is_sensitive_storage_key;
use twilight_plugins::proxy::{ProxyAwareHttpClient, ProxyConfig, ProxyMode};
use twilight_plugins::runtime::host_api::async_trait_shim::{BoxFuture, HostServices};
use twilight_plugins::runtime::manager::{PluginManager, PluginManagerConfig};
use twilight_plugins::runtime::polyfills::{
    PLUGIN_LOG_MAX_BYTES, append_rotating_plugin_log, clear_plugin_log, read_plugin_log_tail,
};
use twilight_plugins::trust::{PluginIndexService, TrustedPluginPublisherRegistry};
use twilight_plugins::types::{
    OverlayNotification, OverlayRuntimeState, TwilightUiContribution,
    inspect_official_plugin_compatibility, normalize_overlay_config,
};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[derive(Default)]
struct FullSdkRecordingHost {
    ui_contribs: Mutex<Vec<TwilightUiContribution>>,
    overlay_notifications: Mutex<Vec<OverlayNotification>>,
    overlay_state: Mutex<OverlayRuntimeState>,
    pushed_schemas: Mutex<Vec<(String, String, ExperienceUiSchema)>>,
    player_calls: Mutex<Vec<String>>,
    library_calls: Mutex<Vec<String>>,
    app_settings: Mutex<serde_json::Map<String, Value>>,
    clipboard: Mutex<String>,
    host_events: Mutex<Vec<(String, Value)>>,
}

impl HostServices for FullSdkRecordingHost {
    fn player_get_state(&self) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async {
            self.player_calls.lock().await.push("getState".into());
            Ok(json!({ "isPlaying": true, "playing": true, "volume": 0.0, "position": 12.5 }))
        })
    }
    fn player_play(&self, _track: Option<Value>) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async {
            self.player_calls.lock().await.push("play".into());
            Ok(json!({ "ok": true }))
        })
    }
    fn player_pause(&self) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async {
            self.player_calls.lock().await.push("pause".into());
            Ok(json!({ "ok": true }))
        })
    }
    fn player_toggle_pause(&self) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async {
            self.player_calls.lock().await.push("togglePause".into());
            Ok(json!({ "ok": true }))
        })
    }
    fn player_stop(&self) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async {
            self.player_calls.lock().await.push("stop".into());
            Ok(json!({ "ok": true }))
        })
    }
    fn player_next(&self) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async {
            self.player_calls.lock().await.push("next".into());
            Ok(json!({ "ok": true }))
        })
    }
    fn player_previous(&self) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async {
            self.player_calls.lock().await.push("previous".into());
            Ok(json!({ "ok": true }))
        })
    }
    fn player_play_tracks(
        &self,
        ids: Vec<String>,
        _start_index: Option<usize>,
    ) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            self.player_calls
                .lock()
                .await
                .push(format!("playTracks:{}", ids.len()));
            Ok(json!({ "ok": true }))
        })
    }
    fn player_set_play_mode(&self, mode: String) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            self.player_calls
                .lock()
                .await
                .push(format!("setPlayMode:{mode}"));
            Ok(json!({ "ok": true }))
        })
    }
    fn player_seek(&self, position_ms: u64) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            self.player_calls
                .lock()
                .await
                .push(format!("seek:{position_ms}"));
            Ok(json!({ "ok": true }))
        })
    }
    fn player_set_volume(&self, volume: f64) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            self.player_calls
                .lock()
                .await
                .push(format!("setVolume:{volume:.2}"));
            Ok(json!({ "ok": true }))
        })
    }
    fn library_get_tracks(
        &self,
        _query: Option<Value>,
    ) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async {
            self.library_calls.lock().await.push("queryTracks".into());
            Ok(json!({ "tracks": [{ "id": "t-1", "title": "Silent Track" }], "total": 1 }))
        })
    }
    fn library_get_tracks_by_ids(
        &self,
        ids: Vec<String>,
    ) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            self.library_calls
                .lock()
                .await
                .push(format!("getTracksByIds:{}", ids.len()));
            Ok(json!([{ "id": "t-1", "title": "Silent Track" }]))
        })
    }
    fn library_patch_tracks(
        &self,
        _patches: Value,
    ) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async {
            self.library_calls.lock().await.push("patchTracks".into());
            Ok(json!({ "updated": 1 }))
        })
    }
    fn library_get_cover(
        &self,
        track_id: String,
    ) -> BoxFuture<'_, twilight_plugins::Result<Option<String>>> {
        Box::pin(async move {
            self.library_calls
                .lock()
                .await
                .push(format!("getCover:{track_id}"));
            Ok(None)
        })
    }
    fn library_create_playlist(
        &self,
        name: String,
    ) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            self.library_calls
                .lock()
                .await
                .push(format!("createPlaylist:{name}"));
            Ok(json!({ "id": "pl-new", "name": name }))
        })
    }
    fn library_add_tracks_to_playlist(
        &self,
        playlist_id: String,
        _track_ids: Vec<String>,
    ) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            self.library_calls
                .lock()
                .await
                .push(format!("addTracksToPlaylist:{playlist_id}"));
            Ok(json!({ "ok": true }))
        })
    }
    fn library_remove_tracks_from_playlist(
        &self,
        playlist_id: String,
        _track_ids: Vec<String>,
    ) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            self.library_calls
                .lock()
                .await
                .push(format!("removeTracksFromPlaylist:{playlist_id}"));
            Ok(json!({ "ok": true }))
        })
    }
    fn library_import_playlists(
        &self,
        _payload: Value,
    ) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async {
            self.library_calls
                .lock()
                .await
                .push("importPlaylists".into());
            Ok(json!({ "imported": 1 }))
        })
    }
    fn register_ui_contribution(
        &self,
        _plugin_id: &str,
        contribution: TwilightUiContribution,
    ) -> BoxFuture<'_, twilight_plugins::Result<()>> {
        Box::pin(async move {
            self.ui_contribs.lock().await.push(contribution);
            Ok(())
        })
    }
    fn register_overlay_notification(
        &self,
        notification: OverlayNotification,
    ) -> BoxFuture<'_, twilight_plugins::Result<()>> {
        Box::pin(async move {
            self.overlay_notifications.lock().await.push(notification);
            Ok(())
        })
    }
    fn overlay_show(
        &self,
        plugin_id: &str,
        options: Option<Value>,
    ) -> BoxFuture<'_, twilight_plugins::Result<()>> {
        let pid = plugin_id.to_string();
        Box::pin(async move {
            let mut st = self.overlay_state.lock().await;
            st.owner_plugin_id = Some(pid);
            st.visible = true;
            if let Some(opts) = options {
                st.config = normalize_overlay_config(&opts);
            }
            Ok(())
        })
    }
    fn overlay_hide(&self, _plugin_id: &str) -> BoxFuture<'_, twilight_plugins::Result<()>> {
        Box::pin(async move {
            let mut st = self.overlay_state.lock().await;
            st.visible = false;
            Ok(())
        })
    }
    fn overlay_configure(
        &self,
        plugin_id: &str,
        options: Value,
    ) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        let pid = plugin_id.to_string();
        Box::pin(async move {
            let mut st = self.overlay_state.lock().await;
            st.owner_plugin_id = Some(pid);
            st.config = normalize_overlay_config(&options);
            Ok(st.config.clone())
        })
    }
    fn app_settings_get(
        &self,
        key: Option<String>,
    ) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let map = self.app_settings.lock().await;
            Ok(match key {
                Some(k) => map.get(&k).cloned().unwrap_or(Value::Null),
                None => Value::Object(map.clone()),
            })
        })
    }
    fn app_settings_update(&self, patch: Value) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let mut map = self.app_settings.lock().await;
            if let Some(obj) = patch.as_object() {
                for (k, v) in obj {
                    map.insert(k.clone(), v.clone());
                }
            }
            Ok(Value::Object(map.clone()))
        })
    }
    fn clipboard_read_text(&self) -> BoxFuture<'_, twilight_plugins::Result<String>> {
        Box::pin(async { Ok(self.clipboard.lock().await.clone()) })
    }
    fn clipboard_write_text(&self, text: String) -> BoxFuture<'_, twilight_plugins::Result<()>> {
        Box::pin(async move {
            *self.clipboard.lock().await = text;
            Ok(())
        })
    }
    fn push_experience_schema(
        &self,
        plugin_id: &str,
        experience_id: &str,
        schema: ExperienceUiSchema,
    ) -> BoxFuture<'_, twilight_plugins::Result<()>> {
        let pid = plugin_id.to_string();
        let eid = experience_id.to_string();
        Box::pin(async move {
            self.pushed_schemas.lock().await.push((pid, eid, schema));
            Ok(())
        })
    }
    fn emit_host_event(
        &self,
        _plugin_id: &str,
        event: &str,
        payload: Value,
    ) -> BoxFuture<'_, twilight_plugins::Result<()>> {
        let ev = event.to_string();
        Box::pin(async move {
            self.host_events.lock().await.push((ev, payload));
            Ok(())
        })
    }
}

#[test]
fn rotating_plugin_logs_rotate_at_1mib_and_read_utf8_tail_and_clear() {
    let tmp = TempDir::new().unwrap();
    let log_path = tmp.path().join("logs").join("plugins").join("com.test.rot.log");

    append_rotating_plugin_log(&log_path, "info", "first-boot-entry").unwrap();
    let content = read_plugin_log_tail(&log_path, 4096).unwrap();
    assert!(content.contains("first-boot-entry"));

    // Write > 1 MiB to trigger `.log` -> `.log.1` rotation.
    let big_chunk = "中".repeat(120_000); // ~360 KiB UTF-8
    for _ in 0..4 {
        append_rotating_plugin_log(&log_path, "warn", &big_chunk).unwrap();
    }
    let rotated = log_path.with_extension("log.1");
    assert!(rotated.is_file(), "expected rotated .log.1 when exceeding 1 MiB");
    let current_len = fs::metadata(&log_path).unwrap().len();
    assert!(current_len <= PLUGIN_LOG_MAX_BYTES + 400_000);

    // Tail read must never panic on multi-byte UTF-8 boundary.
    let tail = read_plugin_log_tail(&log_path, 1024).unwrap();
    assert!(!tail.is_empty());

    clear_plugin_log(&log_path).unwrap();
    assert!(read_plugin_log_tail(&log_path, 4096).unwrap().is_empty());
    assert!(!rotated.exists());
}

#[test]
fn official_bundled_plugin_index_and_rhine_lab_bridge_v2_validate() {
    let index_path = workspace_root().join("resources/plugin-index/plugins.json");
    let raw: Value = serde_json::from_str(&fs::read_to_string(&index_path).unwrap()).unwrap();
    let entries = raw
        .as_array()
        .or_else(|| raw.get("plugins").and_then(Value::as_array))
        .expect("plugins array in bundled index");
    assert!(entries.len() >= 11, "expected 11 official plugins, got {}", entries.len());

    let mut saw_rhine = false;
    for entry in entries {
        let manifest = validate_plugin_manifest(entry)
            .unwrap_or_else(|e| panic!("official plugin manifest failed validation: {e}: {entry}"));
        if manifest.id == "com.twilightecho.experience.rhine-lab" {
            saw_rhine = true;
            let exps = normalize_experiences(
                manifest.api_version,
                &manifest.plugin_type,
                &manifest.permissions,
                manifest.contributes.as_ref(),
            )
            .expect("rhine-lab bridgeVersion=2 experience must validate");
            assert_eq!(exps.len(), 1);
            assert_eq!(exps[0].bridge_version, 2);
        }
    }
    assert!(saw_rhine, "expected com.twilightecho.experience.rhine-lab in official index");

    assert!(inspect_official_plugin_compatibility("com.twilightecho.tool.wallpaper-engine").is_some());
    assert!(inspect_official_plugin_compatibility("com.twilightecho.provider.kugou").is_some());
    assert!(inspect_official_plugin_compatibility("com.twilightecho.experience.rhine-lab").is_some());
}

#[tokio::test]
async fn official_sdk_v4_surface_dev_install_deactivate_and_uninstall_lifecycle() {
    let tmp = TempDir::new().unwrap();
    let dev_src = tmp.path().join("dev-sdk-plugin");
    fs::create_dir_all(&dev_src).unwrap();

    let manifest = json!({
        "id": "com.example.sdk.parity",
        "name": "SDK Parity Probe",
        "version": "1.0.0",
        "description": "Verifies Electron Plugin SDK v4 parity in QuickJS",
        "author": "M5c Suite",
        "license": "MIT",
        "type": ["ui", "tool"],
        "main": "index.js",
        "engines": { "twilightEcho": ">=0.1.0" },
        "apiVersion": 4,
        "permissions": [
            "ui:inject",
            "player:observe",
            "player:control",
            "library:read",
            "library:write",
            "app:settings",
            "clipboard",
            "settings"
        ],
        "contributes": {
            "settings": {
                "properties": {
                    "endpoint": {
                        "type": "string",
                        "title": "Endpoint",
                        "default": "https://default.local"
                    }
                }
            }
        }
    });
    fs::write(
        dev_src.join("plugin.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();

    let js = r#"
let counter = 0;

function makeSchema() {
  return {
    version: 1,
    title: "SDK Probe Experience",
    state: { count: counter },
    root: {
      kind: "column",
      children: [
        { kind: "text", value: "Counter: " + counter },
        { kind: "button", label: "Increment", actionId: "inc" }
      ]
    }
  };
}

export async function activate(context) {
  context.logger.info("sdk-probe-activated api=" + context.apiVersion);
  const allSettings = await context.settings.get();
  if (!allSettings || typeof allSettings !== "object") {
    throw new Error("settings.get() without key must return object");
  }

  // UI contributions (all official kinds)
  twilight.ui.register({ id: "page-main", kind: "sidebarPage", title: "SDK 页面", command: "sdk.summary" });
  twilight.ui.register({ id: "tb-btn", kind: "titleBarButton", title: "SDK 按钮", command: "sdk.summary" });
  twilight.ui.register({ id: "sp-panel", kind: "settingsPanel", title: "SDK 设置面板", submitCommand: "sdk.summary" });
  twilight.ui.notify({ message: "SDK probe mounted", severity: "warning" });

  // Dynamic Island overlay API
  await twilight.overlay.configure({ width: 320 });
  await twilight.overlay.show({ mode: "compact" });
  await twilight.overlay.hide();

  // Player API
  const pInfo = await twilight.player.getPlaybackInfo();
  if (!pInfo || typeof pInfo.playing !== "boolean") throw new Error("getPlaybackInfo failed");
  await twilight.player.togglePause();
  await twilight.player.setPlayMode("repeat");
  await twilight.player.seek(5.0);
  await twilight.player.setVolume(0.0);
  await twilight.player.next();
  await twilight.player.previous();
  await twilight.player.playTracks(["t-1"], 0);
  await twilight.player.stop();

  // Library API
  const q = await twilight.library.queryTracks({ search: "Silent" });
  if (!q || !Array.isArray(q.tracks)) throw new Error("queryTracks failed");
  await twilight.library.getTracksByIds(["t-1"]);
  await twilight.library.patchTracks([{ id: "t-1", title: "Patched" }]);
  await twilight.library.getCover("t-1");
  const pl = await twilight.library.createPlaylist("Bridge List");
  await twilight.library.addTracksToPlaylist(pl.id, ["t-1"]);
  await twilight.library.removeTracksFromPlaylist(pl.id, ["t-1"]);
  await twilight.library.importPlaylists([{ name: "Imported", tracks: [] }]);

  // AppSettings + Clipboard
  await twilight.appSettings.update({ developerMode: true });
  const devMode = await twilight.appSettings.get("developerMode");
  if (devMode !== true) throw new Error("appSettings roundtrip failed");
  await twilight.clipboard.writeText("m5c-clip-ok");
  const clip = await twilight.clipboard.readText();
  if (clip !== "m5c-clip-ok") throw new Error("clipboard roundtrip failed");

  // Declarative experience + RPC request + command handler
  await twilight.ui.pushExperienceSchema("main-exp", makeSchema());
  twilight.ui.onExperienceAction(async (ev) => {
    if (ev.actionId === "inc") {
      counter += 1;
      await twilight.ui.pushExperienceSchema("main-exp", makeSchema());
      return { count: counter };
    }
    return { ok: true };
  });
  twilight.ui.onCommand("sdk.summary", async (arg, ctx) => {
    return { count: counter, arg: arg || null, hasSignal: !!(ctx && ctx.signal) };
  });
  twilight.experience.onRequest(async (req) => {
    await twilight.experience.emit("probe:reply", { method: req.method });
    return { echoed: req.method, count: counter };
  });
}

export async function deactivate(context) {
  context.logger.info("sdk-probe-deactivated-cleanly");
}
"#;
    fs::write(dev_src.join("index.js"), js).unwrap();

    let host = Arc::new(FullSdkRecordingHost::default());
    let http = ProxyAwareHttpClient::new(ProxyConfig {
        mode: ProxyMode::Off,
        ..Default::default()
    })
    .unwrap();
    let ncm = PureRustNcmGateway::new(
        http.clone(),
        NcmGatewayConfig {
            allow_loopback_http: true,
            ..Default::default()
        },
    );
    let cfg = PluginManagerConfig {
        plugins_dir: tmp.path().join("plugins"),
        bundled_plugins_dir: Some(workspace_root().join("resources/plugins")),
        data_root: tmp.path().join("plugin-data"),
        state_file: tmp.path().join("plugin-states.json"),
        host_version: "0.2.0".into(),
        allow_loopback_http: true,
        idle_hibernate_ms: 60_000,
        official_ncm_login_available: false,
    };
    let manager = PluginManager::new(cfg.clone(), http.clone(), ncm.clone(), Some(host.clone()));
    manager.discover_plugins().await.unwrap();

    // Preview & install dev directory.
    let preview = manager.preview_dev_dir_install(&dev_src).await.unwrap();
    assert_eq!(preview.plugin_id, "com.example.sdk.parity");
    assert_eq!(preview.source_kind, "directory");
    assert!(!preview.built_in_blocked);

    let installed = manager.install_dev_directory(&dev_src, true).await.unwrap();
    assert_eq!(installed.id, "com.example.sdk.parity");
    let desc = manager
        .list_descriptors()
        .await
        .into_iter()
        .find(|d| d.manifest.id == "com.example.sdk.parity")
        .expect("installed descriptor");
    assert_eq!(desc.error, None, "activate() failed with error: {:?}", desc.error);

    // Verify all SDK calls executed cleanly during activate().
    assert!(host.ui_contribs.lock().await.len() >= 3);
    assert!(
        host.overlay_notifications
            .lock()
            .await
            .iter()
            .any(|n| n.message.contains("SDK probe mounted") && n.kind == "warning")
    );
    assert!(!host.overlay_state.lock().await.visible);
    assert!(host.player_calls.lock().await.iter().any(|c| c == "togglePause"));
    assert!(host.library_calls.lock().await.iter().any(|c| c == "queryTracks"));
    assert!(host.library_calls.lock().await.iter().any(|c| c == "importPlaylists"));
    assert_eq!(host.pushed_schemas.lock().await.len(), 1);

    // Invoke command (verifying trailing { signal } arg) & experience action & experience request.
    let cmd_res = manager
        .invoke_command("com.example.sdk.parity", "sdk.summary", &[json!("ping")])
        .await
        .unwrap();
    assert_eq!(cmd_res["arg"], "ping");
    assert_eq!(cmd_res["hasSignal"], true);

    let exp_res = manager
        .dispatch_experience_action(
            "com.example.sdk.parity",
            &ExperienceActionEvent {
                experience_id: "main-exp".into(),
                action_id: "inc".into(),
                bind_key: None,
                value: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(exp_res["count"], 1);
    assert_eq!(host.pushed_schemas.lock().await.len(), 2);

    let req_res = manager
        .invoke_experience_request(
            "com.example.sdk.parity",
            &json!({ "method": "probe.ping", "params": {} }),
        )
        .await
        .unwrap();
    assert_eq!(req_res["echoed"], "probe.ping");
    assert_eq!(req_res["count"], 1);
    assert!(
        host.host_events
            .lock()
            .await
            .iter()
            .any(|(ev, _)| ev == "experience:probe:reply")
    );

    // Disable -> must invoke JS deactivate() and flush log to disk!
    let updated = manager
        .set_plugin_enabled("com.example.sdk.parity", false)
        .await
        .unwrap();
    assert!(!updated.enabled);
    let (_log_path, log_text) = manager
        .read_plugin_logs("com.example.sdk.parity", None)
        .await
        .unwrap();
    assert!(
        log_text.contains("sdk-probe-activated"),
        "missing activate log: {log_text}"
    );
    assert!(
        log_text.contains("sdk-probe-deactivated-cleanly"),
        "missing deactivate log: {log_text}"
    );

    // Restart PluginManager and verify disabled state persisted in plugin-states.json!
    let manager2 = PluginManager::new(cfg, http, ncm, Some(host));
    manager2.discover_plugins().await.unwrap();
    let descs2 = manager2.list_descriptors().await;
    let persisted = descs2
        .iter()
        .find(|d| d.manifest.id == "com.example.sdk.parity")
        .expect("dev plugin must persist across restart");
    assert!(!persisted.enabled, "disabled state must persist across restart");

    // Bundled NCM uninstall must be blocked with clear Chinese message.
    let err = manager2
        .uninstall_plugin("com.twilightecho.provider.ncm", false)
        .await
        .expect_err("bundled NCM uninstall must fail");
    assert!(err.to_string().contains("内置") || err.to_string().contains("卸载"));

    // User plugin uninstall with remove_data=true removes both plugin dir & data dir.
    let plugin_data_dir = persisted.paths.data_dir.clone();
    fs::create_dir_all(&plugin_data_dir).unwrap();
    fs::write(plugin_data_dir.join("marker.txt"), "keep-me-deleted").unwrap();

    manager2
        .uninstall_plugin("com.example.sdk.parity", true)
        .await
        .unwrap();
    assert!(!plugin_data_dir.exists());
    let after = manager2.list_descriptors().await;
    assert!(!after.iter().any(|d| d.manifest.id == "com.example.sdk.parity"));
}

#[test]
fn sensitive_storage_key_classifier_matches_electron_and_camelcase_without_false_positives() {
    for k in [
        "cookie",
        "apiToken",
        "access_token",
        "refresh-token",
        "apiKey",
        "api_key",
        "apikey",
        "clientSecret",
        "secret",
        "password",
        "passwd",
        "credential",
        "session",
        "sessionId",
        "auth",
        "authorization",
        "privateKey",
        "private_key",
        "signingKey",
        "csrfToken",
        "MUSIC_U",
    ] {
        assert!(
            is_sensitive_storage_key(k),
            "expected `{k}` to be classified as sensitive"
        );
    }
    for k in ["author", "greeting", "autoSync", "endpoint", "label", "theme", "hotkey"] {
        assert!(
            !is_sensitive_storage_key(k),
            "expected `{k}` NOT to be classified as sensitive"
        );
    }
}

#[tokio::test]
async fn js_context_settings_set_encrypts_declared_secrets_and_sensitive_keys_via_dpapi() {
    let tmp = TempDir::new().unwrap();
    let dev_src = tmp.path().join("dev-secret-plugin");
    fs::create_dir_all(&dev_src).unwrap();

    let manifest = json!({
        "id": "com.example.m5c.secrets",
        "name": "M5c Secrets Guard Probe",
        "version": "1.0.0",
        "description": "Verifies JS context.settings.set never downgrades secrets to plaintext",
        "author": "M5c Verification",
        "license": "MIT",
        "type": ["tool"],
        "main": "index.js",
        "engines": { "twilightEcho": ">=0.1.0" },
        "apiVersion": 4,
        "permissions": ["settings", "ui:inject"],
        "contributes": {
            "settings": {
                "properties": {
                    "customVault": { "type": "secret", "title": "Declared Secret" },
                    "plainLabel": { "type": "string", "title": "Plain Label" }
                }
            }
        }
    });
    fs::write(
        dev_src.join("plugin.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    fs::write(
        dev_src.join("index.js"),
        r#"
export async function activate(context) {
  await context.settings.set("customVault", "DECLARED_SECRET_CANARY_101");
  await context.settings.set("cookie", "UNDECLARED_COOKIE_CANARY_202");
  await context.settings.set("apiToken", "UNDECLARED_TOKEN_CANARY_303");
  await context.settings.set("plainLabel", "hello-plaintext");
  await context.settings.set("author", "Public Author");
  twilight.ui.onCommand("secrets.read", async () => {
    return {
      customVault: await context.settings.get("customVault"),
      cookie: await context.settings.get("cookie"),
      apiToken: await context.settings.get("apiToken"),
      plainLabel: await context.settings.get("plainLabel"),
      author: await context.settings.get("author")
    };
  });
}
"#,
    )
    .unwrap();

    let host = Arc::new(FullSdkRecordingHost::default());
    let http = ProxyAwareHttpClient::new(ProxyConfig {
        mode: ProxyMode::Off,
        ..Default::default()
    })
    .unwrap();
    let ncm = PureRustNcmGateway::new(
        http.clone(),
        NcmGatewayConfig {
            allow_loopback_http: true,
            ..Default::default()
        },
    );
    let data_root = tmp.path().join("plugin-data");
    let cfg = PluginManagerConfig {
        plugins_dir: tmp.path().join("plugins"),
        bundled_plugins_dir: None,
        data_root: data_root.clone(),
        state_file: tmp.path().join("plugin-states.json"),
        host_version: "2.0.3".into(),
        allow_loopback_http: true,
        idle_hibernate_ms: 60_000,
        official_ncm_login_available: false,
    };
    let manager = PluginManager::new(cfg, http, ncm, Some(host));
    manager.discover_plugins().await.unwrap();
    manager.install_dev_directory(&dev_src, true).await.unwrap();

    // Roundtrip read via JS command proves decrypted values are intact.
    let read_back = manager
        .invoke_command("com.example.m5c.secrets", "secrets.read", &[])
        .await
        .unwrap();
    assert_eq!(read_back["customVault"], "DECLARED_SECRET_CANARY_101");
    assert_eq!(read_back["cookie"], "UNDECLARED_COOKIE_CANARY_202");
    assert_eq!(read_back["apiToken"], "UNDECLARED_TOKEN_CANARY_303");
    assert_eq!(read_back["plainLabel"], "hello-plaintext");
    assert_eq!(read_back["author"], "Public Author");

    // Inspect disk files directly: ALL 3 secrets MUST be encrypted in secrets.json and NEVER in settings.json!
    let plugin_settings_dir = data_root.join("settings").join("com.example.m5c.secrets");
    let secrets_raw = fs::read_to_string(plugin_settings_dir.join("secrets.json")).unwrap();
    let settings_raw = fs::read_to_string(plugin_settings_dir.join("settings.json")).unwrap();

    let secrets_json: Value = serde_json::from_str(&secrets_raw).unwrap();
    let settings_json: Value = serde_json::from_str(&settings_raw).unwrap();

    for (key, canary) in [
        ("customVault", "DECLARED_SECRET_CANARY_101"),
        ("cookie", "UNDECLARED_COOKIE_CANARY_202"),
        ("apiToken", "UNDECLARED_TOKEN_CANARY_303"),
    ] {
        assert!(
            secrets_json.get(key).is_some(),
            "expected `{key}` in DPAPI secrets.json: {secrets_raw}"
        );
        assert!(
            secrets_json[key]["ciphertext"]
                .as_str()
                .is_some_and(|s| !s.is_empty()),
            "expected non-empty ciphertext for `{key}` in secrets.json"
        );
        assert!(
            !secrets_raw.contains(canary),
            "secrets.json must not contain plaintext canary `{canary}`"
        );
        assert!(
            settings_json.get(key).is_none(),
            "plaintext settings.json must NOT contain secret key `{key}`: {settings_raw}"
        );
        assert!(
            !settings_raw.contains(canary),
            "plaintext settings.json must NOT contain canary `{canary}`"
        );
    }
    assert_eq!(settings_json["plainLabel"], "hello-plaintext");
    assert_eq!(settings_json["author"], "Public Author");
}

#[tokio::test]
async fn download_verified_package_rejects_empty_and_malformed_checksum_sha256() {
    let tmp = TempDir::new().unwrap();
    let svc = PluginIndexService::new(
        tmp.path().join("idx-cache.json"),
        None,
        TrustedPluginPublisherRegistry::empty(),
    )
    .with_allow_loopback_http(true);
    let http = ProxyAwareHttpClient::new(ProxyConfig {
        mode: ProxyMode::Off,
        ..Default::default()
    })
    .unwrap();

    for bad_checksum in ["", "   ", "deadbeef", &"z".repeat(64)] {
        let entry = json!({
            "id": "com.example.nochecksum",
            "name": "Missing Checksum",
            "version": "1.0.0",
            "description": "Should be rejected before download",
            "author": "Test",
            "license": "MIT",
            "type": ["tool"],
            "main": "index.js",
            "engines": { "twilightEcho": ">=0.1.0" },
            "apiVersion": 4,
            "permissions": [],
            "sourceUrl": "http://127.0.0.1:9/never-called.tep",
            "checksumSha256": bad_checksum
        });
        let dest = tmp.path().join("rejected.tep");
        let err = svc
            .download_verified_package(&http, &entry, "http://127.0.0.1:9", None, true, &dest)
            .await
            .expect_err("empty or malformed checksumSha256 MUST be rejected");
        assert!(
            err.to_string().contains("checksumSha256"),
            "unexpected error for `{bad_checksum}`: {err}"
        );
        assert!(!dest.exists(), "no file should be written on invalid checksum");
    }
}
