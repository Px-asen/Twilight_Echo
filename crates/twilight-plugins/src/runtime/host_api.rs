//! `@twilight-echo/plugin-api` v4 host bridge injection inside `rquickjs`:
//! settings, scoped plugin storage, commands, events, player/library/UI/clipboard/appSettings
//! delegates, mediaProvider v4 registration, `internal.ncm`, and `internal.qishuiAuth`.

use crate::error::{PluginError, Result, redact_sensitive_text};
use crate::experience::ExperienceUiSchema;
use crate::ncm::cache::NcmSongCache;
use crate::ncm::crypto::render_qr_png_data_uri;
use crate::ncm::gateway::PureRustNcmGateway;
use crate::package::PluginSettingsRepository;
use crate::runtime::polyfills::SandboxHostShared;
use crate::runtime::qishui::QishuiAuthBridge;
use crate::types::{
    INTERNAL_NCM_PLUGIN_ID, OverlayNotification, QISHUI_PLUGIN_ID, QQMUSIC_PLUGIN_ID,
    TWILIGHT_MEDIA_PROVIDER_METHODS, TWILIGHT_PLUGIN_API_VERSION, TwilightMediaProviderCapability,
    TwilightMediaProviderRegistration, TwilightPluginManifest, TwilightPluginPermission,
    TwilightPluginType, TwilightProviderUiMetadata,
};
use async_trait_shim::HostServices;
use rquickjs::promise::Promised;
use rquickjs::{Ctx, Function};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Mutex;

pub mod async_trait_shim {
    use crate::error::Result;
    use crate::experience::ExperienceUiSchema;
    use crate::types::OverlayNotification;
    use serde_json::{Value, json};
    use std::future::Future;
    use std::pin::Pin;

    pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

    /// Host callbacks implemented by the application shell (`twilight-core` / `twilight-shell`)
    /// so plugins can observe/control playback, query the library, update themes, and emit UI overlays.
    pub trait HostServices: Send + Sync {
        fn player_get_state(&self) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Ok(json!({ "isPlaying": false, "position": 0 })) })
        }
        fn player_play(&self, _track: Option<Value>) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Ok(json!({ "ok": true })) })
        }
        fn player_pause(&self) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Ok(json!({ "ok": true })) })
        }
        fn player_next(&self) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Ok(json!({ "ok": true })) })
        }
        fn player_previous(&self) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Ok(json!({ "ok": true })) })
        }
        fn player_seek(&self, _position_ms: u64) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Ok(json!({ "ok": true })) })
        }
        fn player_set_volume(&self, _volume: f64) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Ok(json!({ "ok": true })) })
        }
        fn library_get_tracks(&self, _query: Option<Value>) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Ok(json!([])) })
        }
        fn library_search(
            &self,
            _keyword: String,
            _limit: Option<usize>,
        ) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Ok(json!([])) })
        }
        fn library_get_playlists(&self) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Ok(json!([])) })
        }
        fn clipboard_read_text(&self) -> BoxFuture<'_, Result<String>> {
            Box::pin(async { Ok(String::new()) })
        }
        fn clipboard_write_text(&self, _text: String) -> BoxFuture<'_, Result<()>> {
            Box::pin(async { Ok(()) })
        }
        fn register_overlay_notification(
            &self,
            _notif: OverlayNotification,
        ) -> BoxFuture<'_, Result<()>> {
            Box::pin(async { Ok(()) })
        }
        fn push_experience_schema(
            &self,
            _plugin_id: &str,
            _experience_id: &str,
            _schema: ExperienceUiSchema,
        ) -> BoxFuture<'_, Result<()>> {
            Box::pin(async { Ok(()) })
        }
        fn emit_host_event(
            &self,
            _plugin_id: &str,
            _event: &str,
            _payload: Value,
        ) -> BoxFuture<'_, Result<()>> {
            Box::pin(async { Ok(()) })
        }
    }

    #[derive(Debug, Default)]
    pub struct NoopHostServices;

    impl HostServices for NoopHostServices {}
}

/// Captured runtime registrations emitted by a plugin during `activate(context)`.
#[derive(Debug, Clone, Default)]
pub struct PluginRuntimeRegistrations {
    pub providers: BTreeMap<String, TwilightMediaProviderRegistration>,
    pub commands: BTreeMap<String, Value>,
    pub overlay_notifications: Vec<OverlayNotification>,
    pub experience_schemas: BTreeMap<String, ExperienceUiSchema>,
    pub emitted_events: Vec<(String, Value)>,
}

/// Dependencies supplied into `install_twilight_host_api` for a single sandboxed plugin context.
#[derive(Clone)]
pub struct HostApiDeps {
    pub manifest: TwilightPluginManifest,
    pub data_dir: PathBuf,
    pub settings_repo: PluginSettingsRepository,
    pub ncm_gateway: Option<PureRustNcmGateway>,
    pub official_ncm_login_available: bool,
    pub qishui_auth: QishuiAuthBridge,
    pub host_services: Arc<dyn HostServices>,
    pub registrations: Arc<Mutex<PluginRuntimeRegistrations>>,
}

/// Injects `globalThis.__twilight_build_context()` implementing `@twilight-echo/plugin-api` v4.
pub fn install_twilight_host_api(
    ctx: &Ctx<'_>,
    shared: SandboxHostShared,
    deps: HostApiDeps,
) -> Result<()> {
    fs::create_dir_all(&deps.data_dir)?;
    let storage_file = deps.data_dir.join("storage.json");
    let globals = ctx.globals();

    // Settings API (`settings` permission)
    {
        let sh = shared.clone();
        let repo = deps.settings_repo.clone();
        let plugin_id = deps.manifest.id.clone();
        globals
            .set(
                "__twilight_host_settings_call",
                Function::new(
                    ctx.clone(),
                    move |op: String, key: Option<String>, val_json: Option<String>| -> String {
                        if let Err(e) = sh.require_permission(TwilightPluginPermission::Settings) {
                            return json!({ "error": e }).to_string();
                        }
                        match op.as_str() {
                            "get" => {
                                let k = key.unwrap_or_default();
                                match repo.get(&plugin_id, &k) {
                                    Ok(v) => json!({ "ok": v.unwrap_or(Value::Null) }).to_string(),
                                    Err(e) => json!({ "error": e.to_string() }).to_string(),
                                }
                            }
                            "getAll" => match repo.get_all(&plugin_id) {
                                Ok(map) => json!({ "ok": Value::Object(map) }).to_string(),
                                Err(e) => json!({ "error": e.to_string() }).to_string(),
                            },
                            "set" => {
                                let k = key.unwrap_or_default();
                                let v: Value = val_json
                                    .as_deref()
                                    .and_then(|s| serde_json::from_str(s).ok())
                                    .unwrap_or(Value::Null);
                                match repo.set(&plugin_id, &k, v, false) {
                                    Ok(()) => json!({ "ok": true }).to_string(),
                                    Err(e) => json!({ "error": e.to_string() }).to_string(),
                                }
                            }
                            "delete" => {
                                let k = key.unwrap_or_default();
                                match repo.delete(&plugin_id, &k) {
                                    Ok(()) => json!({ "ok": true }).to_string(),
                                    Err(e) => json!({ "error": e.to_string() }).to_string(),
                                }
                            }
                            other => json!({ "error": format!("unknown settings op `{other}`") })
                                .to_string(),
                        }
                    },
                )
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
    }

    // Scoped `dataDir/storage.json` persistent KV store
    {
        let st_path = storage_file;
        globals
            .set(
                "__twilight_host_storage_call",
                Function::new(
                    ctx.clone(),
                    move |op: String, key: Option<String>, val_json: Option<String>| -> String {
                        match execute_scoped_storage(
                            &st_path,
                            &op,
                            key.as_deref(),
                            val_json.as_deref(),
                        ) {
                            Ok(val) => json!({ "ok": val }).to_string(),
                            Err(e) => json!({ "error": e.to_string() }).to_string(),
                        }
                    },
                )
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
    }

    // Async HostServices bridge (player / library / clipboard / ui / events)
    {
        let sh = shared.clone();
        let svc = deps.host_services.clone();
        let regs = deps.registrations.clone();
        let plugin_id = deps.manifest.id.clone();
        globals
            .set(
                "__twilight_host_service_call",
                Function::new(
                    ctx.clone(),
                    move |domain: String, method: String, args_json: String| {
                        let sh = sh.clone();
                        let svc = svc.clone();
                        let regs = regs.clone();
                        let pid = plugin_id.clone();
                        Promised(async move {
                            let res = dispatch_host_service(
                                &sh, &svc, &regs, &pid, &domain, &method, &args_json,
                            )
                            .await;
                            match res {
                                Ok(v) => json!({ "ok": v }).to_string(),
                                Err(e) => json!({ "error": redact_sensitive_text(&e) }).to_string(),
                            }
                        })
                    },
                )
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
    }

    // Media Provider registration sink (`mediaProviders.register`)
    {
        let manifest = deps.manifest.clone();
        let regs = deps.registrations.clone();
        globals
            .set(
                "__twilight_host_register_provider",
                Function::new(ctx.clone(), move |meta_json: String| {
                    let manifest = manifest.clone();
                    let regs = regs.clone();
                    Promised(async move {
                        let res = register_provider_metadata(&manifest, &regs, &meta_json).await;
                        match res {
                            Ok(()) => json!({ "ok": true }).to_string(),
                            Err(e) => json!({ "error": e }).to_string(),
                        }
                    })
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
    }

    // Pure-Rust NCM Gateway (`context.twilight.internal.ncm`)
    {
        let gw_opt = deps.ncm_gateway.clone();
        let pid = deps.manifest.id.clone();
        globals
            .set(
                "__twilight_host_ncm_invoke",
                Function::new(ctx.clone(), move |route: String, params_json: String| {
                    let gw_opt = gw_opt.clone();
                    let pid = pid.clone();
                    Promised(async move {
                        if pid != INTERNAL_NCM_PLUGIN_ID {
                            return json!({ "error": format!("plugin `{pid}` is not permitted to invoke internal.ncm") })
                                .to_string();
                        }
                        let Some(gw) = gw_opt else {
                            return json!({ "error": "NCM gateway not initialized in plugin host" }).to_string();
                        };
                        let params: Value = serde_json::from_str(&params_json).unwrap_or_else(|_| json!({}));
                        match gw.invoke(&route, &params).await {
                            Ok(resp) => json!({ "ok": resp }).to_string(),
                            Err(e) => json!({ "error": redact_sensitive_text(&e.to_string()) }).to_string(),
                        }
                    })
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;

        let gw_req = deps.ncm_gateway.clone();
        let pid_req = deps.manifest.id.clone();
        globals
            .set(
                "__twilight_host_ncm_request",
                Function::new(
                    ctx.clone(),
                    move |path_with_query: String, cookie_opt: Option<String>| {
                        let gw_opt = gw_req.clone();
                        let pid = pid_req.clone();
                        Promised(async move {
                            if pid != INTERNAL_NCM_PLUGIN_ID {
                                return json!({ "error": format!("plugin `{pid}` is not permitted to call internal.ncm.request") })
                                    .to_string();
                            }
                            let Some(gw) = gw_opt else {
                                return json!({ "error": "NCM gateway not initialized in plugin host" })
                                    .to_string();
                            };
                            let (route, mut params) = parse_ncm_request_path(&path_with_query);
                            if let Some(cookie) = cookie_opt
                                && !cookie.trim().is_empty()
                            {
                                params.insert("cookie".into(), Value::String(cookie));
                            }
                            match gw.invoke(&route, &Value::Object(params)).await {
                                Ok(resp) => {
                                    let mut obj = resp.body.as_object().cloned().unwrap_or_else(|| {
                                        let mut m = Map::new();
                                        m.insert("body".into(), resp.body.clone());
                                        m
                                    });
                                    if !resp.cookie.is_empty() {
                                        let cookie_str: Vec<&str> = resp
                                            .cookie
                                            .iter()
                                            .filter_map(|raw| raw.split(';').next().map(str::trim))
                                            .filter(|kv| !kv.is_empty())
                                            .collect();
                                        if !cookie_str.is_empty() {
                                            obj.insert(
                                                "cookie".into(),
                                                Value::String(cookie_str.join("; ")),
                                            );
                                        }
                                    }
                                    json!({ "ok": Value::Object(obj) }).to_string()
                                }
                                Err(e) => {
                                    json!({ "error": redact_sensitive_text(&e.to_string()) }).to_string()
                                }
                            }
                        })
                    },
                )
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;

        let song_cache = NcmSongCache::new(deps.data_dir.join("song-cache"))
            .with_allow_loopback_http(shared.allow_loopback_http);
        let gw_cache = deps.ncm_gateway.clone();
        let pid_cache = deps.manifest.id.clone();
        globals
            .set(
                "__twilight_host_ncm_cache",
                Function::new(
                    ctx.clone(),
                    move |op: String, track_id: String, quality: String, url_str: String| {
                        let cache = song_cache.clone();
                        let gw_opt = gw_cache.clone();
                        let pid = pid_cache.clone();
                        Promised(async move {
                            if pid != INTERNAL_NCM_PLUGIN_ID {
                                return json!({ "error": "ncm song cache requires internal.ncm privilege" }).to_string();
                            }
                            match op.as_str() {
                                "get" => {
                                    let path = cache
                                        .get_cached(&track_id, &quality, &url_str)
                                        .await
                                        .map(|a| a.path.to_string_lossy().into_owned());
                                    json!({ "ok": path }).to_string()
                                }
                                "resolve" => {
                                    if let Some(existing) = cache.get_cached(&track_id, &quality, &url_str).await {
                                        return json!({ "ok": existing.path.to_string_lossy() }).to_string();
                                    }
                                    if let Some(gw) = gw_opt {
                                        cache
                                            .schedule_delayed_cache(
                                                gw.http_client().clone(),
                                                track_id,
                                                quality,
                                                url_str,
                                            )
                                            .await;
                                    }
                                    json!({ "ok": Value::Null }).to_string()
                                }
                                "prepareAutoMix" => {
                                    let Some(gw) = gw_opt else {
                                        return json!({ "error": "NCM gateway missing" }).to_string();
                                    };
                                    match cache
                                        .prepare_auto_mix_song(gw.http_client(), &track_id, &quality, &url_str)
                                        .await
                                    {
                                        Ok(art) => json!({ "ok": art.path.to_string_lossy() }).to_string(),
                                        Err(e) => json!({ "error": e.to_string() }).to_string(),
                                    }
                                }
                                _ => json!({ "ok": Value::Null }).to_string(),
                            }
                        })
                    },
                )
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;

        globals
            .set(
                "__twilight_host_qr_png",
                Function::new(ctx.clone(), |text: String| -> String {
                    match render_qr_png_data_uri(&text, 6) {
                        Ok(uri) => json!({ "ok": uri }).to_string(),
                        Err(e) => json!({ "error": e.to_string() }).to_string(),
                    }
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
    }

    // External Provider Auth Bridge (`qishuiAuth`)
    {
        let auth = deps.qishui_auth.clone();
        let pid = deps.manifest.id.clone();
        globals
            .set(
                "__twilight_host_qishui_auth",
                Function::new(ctx.clone(), move |op: String, args_json: String| {
                    let auth = auth.clone();
                    let pid = pid.clone();
                    Promised(async move {
                        if pid != QISHUI_PLUGIN_ID && pid != QQMUSIC_PLUGIN_ID && pid != INTERNAL_NCM_PLUGIN_ID {
                            return json!({ "error": format!("plugin `{pid}` is not permitted to access qishuiAuth") })
                                .to_string();
                        }
                        let args: Value = serde_json::from_str(&args_json).unwrap_or_else(|_| json!({}));
                        let out = match op.as_str() {
                            "getStatus" => json!({ "ok": auth.get_status(&pid).await }),
                            "completeLogin" => {
                                let cookie = args.get("cookie").and_then(Value::as_str).unwrap_or("");
                                let name = args.get("accountName").and_then(Value::as_str).map(ToString::to_string);
                                match auth.complete_cookie_login(&pid, cookie, name).await {
                                    Ok(sess) => json!({ "ok": sess }),
                                    Err(e) => json!({ "error": e.to_string() }),
                                }
                            }
                            "logout" => {
                                auth.logout(&pid).await;
                                json!({ "ok": true })
                            }
                            other => json!({ "error": format!("unknown qishuiAuth op `{other}`") }),
                        };
                        out.to_string()
                    })
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
    }

    // Build JS `context` constructor with declarative manifest metadata
    let perm_strings: Vec<&str> = deps
        .manifest
        .permissions
        .iter()
        .map(|p| p.as_str())
        .collect();
    let type_strings: Vec<&str> = deps
        .manifest
        .plugin_type
        .iter()
        .map(|t| match t {
            TwilightPluginType::Provider => "provider",
            TwilightPluginType::Tool => "tool",
            TwilightPluginType::Ui => "ui",
            TwilightPluginType::Theme => "theme",
            TwilightPluginType::Dsp => "dsp",
        })
        .collect();

    let meta_json = json!({
        "apiVersion": TWILIGHT_PLUGIN_API_VERSION,
        "plugin": {
            "id": deps.manifest.id,
            "name": deps.manifest.name,
            "version": deps.manifest.version,
            "type": type_strings,
            "permissions": perm_strings,
            "dataDir": deps.data_dir.to_string_lossy(),
        },
        "allProviderMethods": TWILIGHT_MEDIA_PROVIDER_METHODS.to_vec(),
        "enableInternalNcm": deps.manifest.id == INTERNAL_NCM_PLUGIN_ID,
        "officialNcmLoginAvailable": deps.official_ncm_login_available,
        "enableQishuiAuth": matches!(deps.manifest.id.as_str(), QISHUI_PLUGIN_ID | QQMUSIC_PLUGIN_ID),
    });

    let bootstrap_call = format!(
        "globalThis.__twilight_context_config = {};\n{}",
        meta_json, JS_HOST_API_BOOTSTRAP
    );
    ctx.eval::<(), _>(bootstrap_call).map_err(|e| {
        PluginError::Runtime(format!("failed installing Twilight context API: {e}"))
    })?;

    Ok(())
}

fn parse_ncm_request_path(path_with_query: &str) -> (String, Map<String, Value>) {
    let trimmed = path_with_query.trim();
    let synthetic = format!("http://ncm.internal/{}", trimmed.trim_start_matches('/'));
    if let Ok(parsed) = url::Url::parse(&synthetic) {
        let mut map = Map::new();
        for (k, v) in parsed.query_pairs() {
            map.insert(k.into_owned(), Value::String(v.into_owned()));
        }
        return (parsed.path().to_string(), map);
    }
    let route = trimmed.split('?').next().unwrap_or(trimmed).to_string();
    (route, Map::new())
}

fn execute_scoped_storage(
    path: &Path,
    op: &str,
    key: Option<&str>,
    val_json: Option<&str>,
) -> Result<Value> {
    let mut map: Map<String, Value> = if path.is_file() {
        let raw = fs::read_to_string(path)?;
        serde_json::from_str(&raw).unwrap_or_default()
    } else {
        Map::new()
    };

    match op {
        "get" => {
            let k = key.unwrap_or("");
            Ok(map.get(k).cloned().unwrap_or(Value::Null))
        }
        "set" => {
            let k = key.unwrap_or("").to_string();
            let v: Value = val_json
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or(Value::Null);
            map.insert(k, v);
            crate::package::atomic_write_text(path, &serde_json::to_string_pretty(&map)?)?;
            Ok(Value::Bool(true))
        }
        "delete" => {
            let k = key.unwrap_or("");
            map.remove(k);
            crate::package::atomic_write_text(path, &serde_json::to_string_pretty(&map)?)?;
            Ok(Value::Bool(true))
        }
        "keys" => {
            let keys: Vec<Value> = map.keys().cloned().map(Value::String).collect();
            Ok(Value::Array(keys))
        }
        "clear" => {
            map.clear();
            crate::package::atomic_write_text(path, "{}")?;
            Ok(Value::Bool(true))
        }
        other => Err(PluginError::InvalidInput(format!(
            "unknown storage operation `{other}`"
        ))),
    }
}

async fn dispatch_host_service(
    shared: &SandboxHostShared,
    svc: &Arc<dyn HostServices>,
    regs: &Arc<Mutex<PluginRuntimeRegistrations>>,
    plugin_id: &str,
    domain: &str,
    method: &str,
    args_json: &str,
) -> std::result::Result<Value, String> {
    let args: Vec<Value> = serde_json::from_str(args_json).unwrap_or_default();
    match (domain, method) {
        ("player", "getState") => {
            shared.require_permission(TwilightPluginPermission::PlayerObserve)?;
            svc.player_get_state().await.map_err(|e| e.to_string())
        }
        ("player", "play") => {
            shared.require_permission(TwilightPluginPermission::PlayerControl)?;
            svc.player_play(args.first().cloned())
                .await
                .map_err(|e| e.to_string())
        }
        ("player", "pause") => {
            shared.require_permission(TwilightPluginPermission::PlayerControl)?;
            svc.player_pause().await.map_err(|e| e.to_string())
        }
        ("player", "next") => {
            shared.require_permission(TwilightPluginPermission::PlayerControl)?;
            svc.player_next().await.map_err(|e| e.to_string())
        }
        ("player", "previous") => {
            shared.require_permission(TwilightPluginPermission::PlayerControl)?;
            svc.player_previous().await.map_err(|e| e.to_string())
        }
        ("player", "seek") => {
            shared.require_permission(TwilightPluginPermission::PlayerControl)?;
            let pos = args.first().and_then(Value::as_u64).unwrap_or(0);
            svc.player_seek(pos).await.map_err(|e| e.to_string())
        }
        ("player", "setVolume") => {
            shared.require_permission(TwilightPluginPermission::PlayerControl)?;
            let vol = args.first().and_then(Value::as_f64).unwrap_or(1.0);
            svc.player_set_volume(vol).await.map_err(|e| e.to_string())
        }
        ("library", "getTracks") => {
            shared.require_permission(TwilightPluginPermission::LibraryRead)?;
            svc.library_get_tracks(args.first().cloned())
                .await
                .map_err(|e| e.to_string())
        }
        ("library", "search") => {
            shared.require_permission(TwilightPluginPermission::LibraryRead)?;
            let kw = args
                .first()
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let limit = args.get(1).and_then(Value::as_u64).map(|n| n as usize);
            svc.library_search(kw, limit)
                .await
                .map_err(|e| e.to_string())
        }
        ("library", "getPlaylists") => {
            shared.require_permission(TwilightPluginPermission::LibraryRead)?;
            svc.library_get_playlists().await.map_err(|e| e.to_string())
        }
        ("clipboard", "readText") => {
            shared.require_permission(TwilightPluginPermission::Clipboard)?;
            let text = svc.clipboard_read_text().await.map_err(|e| e.to_string())?;
            Ok(Value::String(text))
        }
        ("clipboard", "writeText") => {
            shared.require_permission(TwilightPluginPermission::Clipboard)?;
            let text = args
                .first()
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            svc.clipboard_write_text(text)
                .await
                .map_err(|e| e.to_string())?;
            Ok(Value::Bool(true))
        }
        ("ui", "registerOverlayNotification") => {
            shared.require_permission(TwilightPluginPermission::UiInject)?;
            let notif: OverlayNotification =
                serde_json::from_value(args.first().cloned().unwrap_or_else(|| json!({})))
                    .map_err(|e| format!("invalid overlay notification: {e}"))?;
            regs.lock().await.overlay_notifications.push(notif.clone());
            svc.register_overlay_notification(notif)
                .await
                .map_err(|e| e.to_string())?;
            Ok(Value::Bool(true))
        }
        ("ui", "pushExperienceSchema") => {
            shared.require_permission(TwilightPluginPermission::UiInject)?;
            let exp_id = args
                .first()
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| "missing experienceId".to_string())?
                .to_string();
            let schema: ExperienceUiSchema =
                serde_json::from_value(args.get(1).cloned().unwrap_or_else(|| json!({})))
                    .map_err(|e| format!("invalid ExperienceUiSchema: {e}"))?;
            schema.validate().map_err(|e| e.to_string())?;
            regs.lock()
                .await
                .experience_schemas
                .insert(exp_id.clone(), schema.clone());
            svc.push_experience_schema(plugin_id, &exp_id, schema)
                .await
                .map_err(|e| e.to_string())?;
            Ok(Value::Bool(true))
        }
        ("commands", "register") => {
            let cmd_id = args
                .first()
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let meta = args.get(1).cloned().unwrap_or_else(|| json!({}));
            if !cmd_id.is_empty() {
                regs.lock().await.commands.insert(cmd_id, meta);
            }
            Ok(Value::Bool(true))
        }
        ("events", "emit") => {
            let ev = args
                .first()
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let payload = args.get(1).cloned().unwrap_or(Value::Null);
            regs.lock()
                .await
                .emitted_events
                .push((ev.clone(), payload.clone()));
            svc.emit_host_event(plugin_id, &ev, payload)
                .await
                .map_err(|e| e.to_string())?;
            Ok(Value::Bool(true))
        }
        _ => Err(format!("unsupported host service `{domain}.{method}`")),
    }
}

async fn register_provider_metadata(
    manifest: &TwilightPluginManifest,
    regs: &Arc<Mutex<PluginRuntimeRegistrations>>,
    meta_json: &str,
) -> std::result::Result<(), String> {
    if !manifest.plugin_type.contains(&TwilightPluginType::Provider) {
        return Err(format!(
            "plugin `{}` cannot register a mediaProvider without type \"provider\"",
            manifest.id
        ));
    }
    let val: Value = serde_json::from_str(meta_json).map_err(|e| e.to_string())?;
    let id = val
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "mediaProvider missing non-empty `id`".to_string())?
        .to_string();
    let name = val
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("mediaProvider `{id}` missing non-empty `name`"))?
        .to_string();

    let supported_set: HashSet<&str> = TWILIGHT_MEDIA_PROVIDER_METHODS.iter().copied().collect();
    let mut supported_methods = Vec::new();
    let mut cap_set = HashSet::new();
    if let Some(arr) = val.get("methods").and_then(Value::as_array) {
        for m in arr {
            if let Some(ms) = m.as_str()
                && supported_set.contains(ms)
            {
                supported_methods.push(ms.to_string());
                if let Some(cap) = infer_capability_for_method(ms) {
                    cap_set.insert(cap);
                }
            }
        }
    }

    let ui: Option<TwilightProviderUiMetadata> = val
        .get("ui")
        .filter(|v| !v.is_null())
        .and_then(|v| serde_json::from_value(v.clone()).ok());

    let reg = TwilightMediaProviderRegistration {
        id: id.clone(),
        name,
        plugin_id: manifest.id.clone(),
        capabilities: cap_set.into_iter().collect(),
        supported_methods,
        ui,
        health: None,
    };

    regs.lock().await.providers.insert(id, reg);
    Ok(())
}

fn infer_capability_for_method(method: &str) -> Option<TwilightMediaProviderCapability> {
    match method {
        "searchSongs"
        | "searchAlbums"
        | "searchPlaylists"
        | "searchArtists"
        | "searchRecordingIdentities" => Some(TwilightMediaProviderCapability::Search),
        "getPlaybackUrl" => Some(TwilightMediaProviderCapability::PlaybackUrl),
        "getTrackMv" => Some(TwilightMediaProviderCapability::Mv),
        "getLyrics" => Some(TwilightMediaProviderCapability::Lyrics),
        "fetchPlaylistTracks"
        | "fetchPlaylistTracksPage"
        | "readPlaylistImportPage"
        | "createPlaylist"
        | "deletePlaylist"
        | "addTracksToPlaylist"
        | "removeTracksFromPlaylist" => Some(TwilightMediaProviderCapability::Playlist),
        "fetchUserLibrary"
        | "fetchLikedTracks"
        | "fetchLikedTracksPage"
        | "fetchCloudSongsPage"
        | "fetchRecommendSongs"
        | "fetchRecommendPlaylists"
        | "fetchPlaylistCategories"
        | "fetchDiscoveryPlaylists"
        | "fetchHighQualityPlaylists"
        | "fetchToplists"
        | "fetchPersonalFm" => Some(TwilightMediaProviderCapability::Library),
        "checkLogin"
        | "getProfile"
        | "logout"
        | "getQrLogin"
        | "getQrKey"
        | "getQrImage"
        | "checkQrLogin"
        | "loginByPhonePassword"
        | "loginByPhoneCaptcha"
        | "loginByEmailPassword"
        | "loginWithServer" => Some(TwilightMediaProviderCapability::Login),
        "createDownload"
        | "getDownloadStatus"
        | "getDownloadFile"
        | "cancelDownload"
        | "getCloudDownloadUrl" => Some(TwilightMediaProviderCapability::Download),
        _ => None,
    }
}

const JS_HOST_API_BOOTSTRAP: &str = r#"
(function (global) {
    const cfg = global.__twilight_context_config;
    const internal = global.__twilight_internal || (global.__twilight_internal = {});
    internal.providers = new Map();
    internal.commands = new Map();
    internal.eventListeners = new Map();
    internal.experienceActionHandlers = new Map();
    internal.settingsListeners = new Set();

    const unwrapHost = (rawJson) => {
        const res = JSON.parse(rawJson);
        if (res && res.error) throw new Error(res.error);
        return res ? res.ok : undefined;
    };

    const emitLocalEvent = (event, payload) => {
        const listeners = internal.eventListeners.get(event);
        if (!listeners) return;
        for (const fn of Array.from(listeners)) {
            try { fn(payload); } catch (e) { global.console.error("event handler error:", e); }
        }
    };

    const twilight = {
        apiVersion: cfg.apiVersion,
        log: {
            info: (...a) => global.console.info(...a),
            warn: (...a) => global.console.warn(...a),
            error: (...a) => global.console.error(...a),
            debug: (...a) => global.console.debug(...a),
        },
        settings: {
            async get(key) {
                return unwrapHost(global.__twilight_host_settings_call("get", String(key), null));
            },
            async getAll() {
                return unwrapHost(global.__twilight_host_settings_call("getAll", null, null));
            },
            async set(key, value) {
                const res = unwrapHost(global.__twilight_host_settings_call("set", String(key), JSON.stringify(value === undefined ? null : value)));
                for (const fn of Array.from(internal.settingsListeners)) {
                    try { fn({ key: String(key), value }); } catch (_) {}
                }
                return res;
            },
            async delete(key) {
                return unwrapHost(global.__twilight_host_settings_call("delete", String(key), null));
            },
            onChange(fn) {
                if (typeof fn === "function") internal.settingsListeners.add(fn);
                return () => internal.settingsListeners.delete(fn);
            },
        },
        storage: {
            async get(key) { return unwrapHost(global.__twilight_host_storage_call("get", String(key), null)); },
            async set(key, value) { return unwrapHost(global.__twilight_host_storage_call("set", String(key), JSON.stringify(value === undefined ? null : value))); },
            async delete(key) { return unwrapHost(global.__twilight_host_storage_call("delete", String(key), null)); },
            async keys() { return unwrapHost(global.__twilight_host_storage_call("keys", null, null)); },
            async clear() { return unwrapHost(global.__twilight_host_storage_call("clear", null, null)); },
        },
        player: {
            async getState() { return unwrapHost(await global.__twilight_host_service_call("player", "getState", "[]")); },
            async play(track) { return unwrapHost(await global.__twilight_host_service_call("player", "play", JSON.stringify([track ?? null]))); },
            async pause() { return unwrapHost(await global.__twilight_host_service_call("player", "pause", "[]")); },
            async next() { return unwrapHost(await global.__twilight_host_service_call("player", "next", "[]")); },
            async previous() { return unwrapHost(await global.__twilight_host_service_call("player", "previous", "[]")); },
            async seek(positionMs) { return unwrapHost(await global.__twilight_host_service_call("player", "seek", JSON.stringify([Number(positionMs) || 0]))); },
            async setVolume(volume) { return unwrapHost(await global.__twilight_host_service_call("player", "setVolume", JSON.stringify([Number(volume) || 0]))); },
            onStateChange(fn) { return twilight.events.on("player:stateChange", fn); },
        },
        library: {
            async getTracks(query) { return unwrapHost(await global.__twilight_host_service_call("library", "getTracks", JSON.stringify([query ?? null]))); },
            async search(keyword, limit) { return unwrapHost(await global.__twilight_host_service_call("library", "search", JSON.stringify([String(keyword || ""), limit ?? null]))); },
            async getPlaylists() { return unwrapHost(await global.__twilight_host_service_call("library", "getPlaylists", "[]")); },
        },
        clipboard: {
            async readText() { return unwrapHost(await global.__twilight_host_service_call("clipboard", "readText", "[]")); },
            async writeText(text) { return unwrapHost(await global.__twilight_host_service_call("clipboard", "writeText", JSON.stringify([String(text ?? "")]))); },
        },
        commands: {
            register(id, handler, meta = {}) {
                const cmdId = String(id);
                if (typeof handler !== "function") throw new TypeError("command handler must be a function");
                internal.commands.set(cmdId, handler);
                global.__twilight_host_service_call("commands", "register", JSON.stringify([cmdId, meta]));
                return () => internal.commands.delete(cmdId);
            },
        },
        events: {
            on(event, fn) {
                const ev = String(event);
                if (!internal.eventListeners.has(ev)) internal.eventListeners.set(ev, new Set());
                if (typeof fn === "function") internal.eventListeners.get(ev).add(fn);
                return () => {
                    const set = internal.eventListeners.get(ev);
                    if (set) set.delete(fn);
                };
            },
            async emit(event, payload) {
                emitLocalEvent(String(event), payload);
                return unwrapHost(await global.__twilight_host_service_call("events", "emit", JSON.stringify([String(event), payload ?? null])));
            },
        },
        ui: {
            async registerOverlayNotification(notification) {
                return unwrapHost(await global.__twilight_host_service_call("ui", "registerOverlayNotification", JSON.stringify([notification ?? {}])));
            },
            async pushExperienceSchema(experienceId, uiSchema) {
                return unwrapHost(await global.__twilight_host_service_call("ui", "pushExperienceSchema", JSON.stringify([String(experienceId), uiSchema ?? {}])));
            },
            onExperienceAction(experienceId, handler) {
                const id = String(experienceId);
                if (typeof handler === "function") internal.experienceActionHandlers.set(id, handler);
                return () => internal.experienceActionHandlers.delete(id);
            },
        },
        mediaProviders: {
            async register(providerObj) {
                if (!providerObj || typeof providerObj !== "object") {
                    throw new TypeError("mediaProviders.register expects a provider object");
                }
                const id = String(providerObj.id || "").trim();
                const name = String(providerObj.name || "").trim();
                if (!id || !name) throw new Error("mediaProvider must specify non-empty id and name");
                const methods = (cfg.allProviderMethods || []).filter((m) => typeof providerObj[m] === "function");
                const meta = {
                    id,
                    name,
                    description: providerObj.description ?? null,
                    icon: providerObj.icon ?? null,
                    ui: providerObj.ui ?? null,
                    methods,
                };
                internal.providers.set(id, providerObj);
                return unwrapHost(await global.__twilight_host_register_provider(JSON.stringify(meta)));
            },
            unregister(id) {
                internal.providers.delete(String(id));
            },
        },
        internal: {
            generateQrDataUrl(text) {
                return unwrapHost(global.__twilight_host_qr_png(String(text || "")));
            },
        },
    };

    twilight.providers = twilight.mediaProviders;

    if (cfg.enableInternalNcm) {
        twilight.internal.ncm = {
            officialLoginAvailable: Boolean(cfg.officialNcmLoginAvailable),
            async officialLogin() {
                throw new Error("Official embedded browser login is disabled in pure-Rust GPUI host; please use QR login.");
            },
            async request(pathWithQuery, cookie = "", _options = {}) {
                return unwrapHost(await global.__twilight_host_ncm_request(String(pathWithQuery || "/"), cookie ? String(cookie) : null));
            },
            async invoke(route, params = {}) {
                return unwrapHost(await global.__twilight_host_ncm_invoke(String(route), JSON.stringify(params || {})));
            },
            async getCachedSong(trackId, quality = "standard", url = "") {
                return unwrapHost(await global.__twilight_host_ncm_cache("get", String(trackId || ""), String(quality || "standard"), String(url || "")));
            },
            async cacheSong(trackId, url = "", fileName = "standard") {
                return unwrapHost(await global.__twilight_host_ncm_cache("resolve", String(trackId || ""), String(fileName || "standard"), String(url || "")));
            },
            async resolveCachedSong(trackId, quality = "standard", url = "") {
                return unwrapHost(await global.__twilight_host_ncm_cache("resolve", String(trackId || ""), String(quality || "standard"), String(url || "")));
            },
            async prepareAutoMixSong(trackId, quality = "standard", url = "") {
                return unwrapHost(await global.__twilight_host_ncm_cache("prepareAutoMix", String(trackId || ""), String(quality || "standard"), String(url || "")));
            },
        };
    }

    if (cfg.enableQishuiAuth) {
        const qishuiApi = {
            async getStatus() { return unwrapHost(await global.__twilight_host_qishui_auth("getStatus", "{}")); },
            async completeCookieLogin(cookie, accountName = null) {
                return unwrapHost(await global.__twilight_host_qishui_auth("completeLogin", JSON.stringify({ cookie, accountName })));
            },
            async logout() { return unwrapHost(await global.__twilight_host_qishui_auth("logout", "{}")); },
        };
        twilight.internal.qishuiAuth = qishuiApi;
        twilight.qishuiAuth = qishuiApi;
    }

    internal.context = {
        plugin: cfg.plugin,
        twilight,
        logger: twilight.log,
        log: twilight.log,
        settings: twilight.settings,
        storage: twilight.storage,
        player: twilight.player,
        library: twilight.library,
        commands: twilight.commands,
        events: twilight.events,
        ui: twilight.ui,
        clipboard: twilight.clipboard,
        providers: twilight.providers,
        mediaProviders: twilight.mediaProviders,
    };

    const fmtErr = (err) => {
        if (!err || typeof err !== "object") return String(err);
        const head = String(err);
        return err.stack ? head + "\n" + err.stack : head;
    };

    internal.__invokeProvider = async function (rpcId, providerId, method, argsJson) {
        try {
            const p = internal.providers.get(providerId);
            if (!p) throw new Error("registered mediaProvider not found: " + providerId);
            const fn = p[method];
            if (typeof fn !== "function") throw new Error("provider " + providerId + " does not implement method " + method);
            const args = JSON.parse(argsJson || "[]");
            const out = await fn.apply(p, args);
            global.__twilight_rpc_resolve(rpcId, JSON.stringify({ value: out === undefined ? null : out }));
        } catch (err) {
            global.__twilight_rpc_reject(rpcId, fmtErr(err));
        }
    };

    internal.__invokeCommand = async function (rpcId, cmdId, argsJson) {
        try {
            const fn = internal.commands.get(cmdId);
            if (typeof fn !== "function") throw new Error("registered command not found: " + cmdId);
            const args = JSON.parse(argsJson || "[]");
            const out = await fn.apply(null, args);
            global.__twilight_rpc_resolve(rpcId, JSON.stringify({ value: out === undefined ? null : out }));
        } catch (err) {
            global.__twilight_rpc_reject(rpcId, fmtErr(err));
        }
    };

    internal.__invokeExperienceAction = async function (rpcId, expId, eventJson) {
        try {
            const fn = internal.experienceActionHandlers.get(expId);
            if (typeof fn !== "function") throw new Error("no experience action handler registered for: " + expId);
            const ev = JSON.parse(eventJson || "{}");
            const out = await fn(ev);
            global.__twilight_rpc_resolve(rpcId, JSON.stringify({ value: out === undefined ? null : out }));
        } catch (err) {
            global.__twilight_rpc_reject(rpcId, fmtErr(err));
        }
    };

    internal.__dispatchHostEvent = function (event, payloadJson) {
        try {
            emitLocalEvent(event, JSON.parse(payloadJson || "null"));
        } catch (_) {}
    };

    internal.__activatePlugin = async function (rpcId, pluginObj) {
        try {
            internal.pluginExport = pluginObj;
            if (pluginObj && typeof pluginObj.activate === "function") {
                await pluginObj.activate(internal.context);
            }
            global.__twilight_rpc_resolve(rpcId, JSON.stringify({ activated: true }));
        } catch (err) {
            global.__twilight_rpc_reject(rpcId, fmtErr(err));
        }
    };

    internal.__deactivatePlugin = async function (rpcId) {
        try {
            if (internal.pluginExport && typeof internal.pluginExport.deactivate === "function") {
                await internal.pluginExport.deactivate();
            }
            global.__twilight_rpc_resolve(rpcId, JSON.stringify({ deactivated: true }));
        } catch (err) {
            global.__twilight_rpc_reject(rpcId, fmtErr(err));
        }
    };
})(globalThis);
"#;
