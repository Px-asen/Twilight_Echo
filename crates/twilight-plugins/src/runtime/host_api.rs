//! `@twilight-echo/plugin-api` v4 host bridge injection inside `rquickjs`:
//! settings, scoped plugin storage, commands, events, player/library/UI/clipboard/appSettings
//! delegates, mediaProvider v4 registration, `internal.ncm`, and `internal.qishuiAuth`.

use crate::error::{PluginError, Result, redact_sensitive_text};
use crate::experience::{ExperienceUiSchema, PluginSettingFieldType, extract_settings_schema};
use crate::ncm::cache::NcmSongCache;
use crate::ncm::crypto::render_qr_png_data_uri;
use crate::ncm::gateway::PureRustNcmGateway;
use crate::package::PluginSettingsRepository;
use crate::runtime::polyfills::SandboxHostShared;
use crate::runtime::qishui::QishuiAuthBridge;
use crate::types::{
    INTERNAL_NCM_PLUGIN_ID, OverlayNotification, QISHUI_PLUGIN_ID, QQMUSIC_PLUGIN_ID,
    TWILIGHT_MEDIA_PROVIDER_METHODS, TWILIGHT_PLUGIN_API_VERSION, TwilightMediaProviderCapability,
    TwilightDecoderRegistration, TwilightMediaProviderRegistration, TwilightPluginManifest, TwilightPluginPermission,
    TwilightPluginType, TwilightProviderUiMetadata, TwilightUiContribution,
    normalize_overlay_config,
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
    use crate::types::{OverlayNotification, TwilightUiContribution, normalize_overlay_config};
    use serde_json::{Value, json};
    use std::future::Future;
    use std::pin::Pin;

    pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

    /// Host callbacks implemented by the application shell (`twilight-core` / `twilight-shell`)
    /// so plugins can observe/control playback, query the library, update themes, and emit UI overlays.
    pub trait HostServices: Send + Sync {
        /// Read at the time of each request, including during a library import.
        fn decoder_library_roots(&self) -> Vec<std::path::PathBuf> {
            Vec::new()
        }

        fn official_ncm_login(&self, _cancel: tokio::sync::oneshot::Receiver<()>) -> BoxFuture<'_, Result<String>> {
            Box::pin(async { Err(crate::PluginError::Runtime("此宿主不支持官方网页登录，请使用二维码".into())) })
        }
        fn official_qqmusic_login_available(&self) -> bool {
            false
        }
        fn official_qqmusic_login(&self, _cancel: tokio::sync::oneshot::Receiver<()>) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Err(crate::PluginError::Runtime("此宿主不支持 QQ 音乐官方网页登录".into())) })
        }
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
        fn player_toggle_pause(&self) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Ok(json!({ "ok": true })) })
        }
        fn player_stop(&self) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Ok(json!({ "ok": true })) })
        }
        fn player_play_tracks(
            &self,
            _ids: Vec<String>,
            _start_index: Option<usize>,
        ) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Ok(json!({ "ok": true })) })
        }
        fn player_set_play_mode(&self, _mode: String) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Ok(json!({ "ok": true })) })
        }
        fn library_get_tracks(&self, _query: Option<Value>) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Ok(json!([])) })
        }
        fn library_get_tracks_by_ids(&self, _ids: Vec<String>) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Ok(json!([])) })
        }
        fn library_patch_tracks(&self, _patches: Value) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Ok(json!({ "updated": 0 })) })
        }
        fn library_get_cover(&self, _track_id: String) -> BoxFuture<'_, Result<Option<String>>> {
            Box::pin(async { Ok(None) })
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
        fn library_create_playlist(&self, name: String) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async move { Ok(json!({ "id": format!("pl-{name}"), "name": name })) })
        }
        fn library_add_tracks_to_playlist(
            &self,
            _playlist_id: String,
            _track_ids: Vec<String>,
        ) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Ok(json!({ "ok": true })) })
        }
        fn library_remove_tracks_from_playlist(
            &self,
            _playlist_id: String,
            _track_ids: Vec<String>,
        ) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Ok(json!({ "ok": true })) })
        }
        fn library_import_playlists(&self, _request: Value) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Ok(json!({ "imported": 0 })) })
        }
        fn app_settings_get(&self, _key: Option<String>) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Ok(json!({})) })
        }
        fn app_settings_update(&self, _patch: Value) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async { Ok(json!({})) })
        }
        fn host_capture_screenshot(&self) -> BoxFuture<'_, Result<Option<String>>> {
            Box::pin(async { Ok(None) })
        }
        fn clipboard_read_text(&self) -> BoxFuture<'_, Result<String>> {
            Box::pin(async { Ok(String::new()) })
        }
        fn clipboard_write_text(&self, _text: String) -> BoxFuture<'_, Result<()>> {
            Box::pin(async { Ok(()) })
        }
        fn register_ui_contribution(
            &self,
            _plugin_id: &str,
            _contribution: TwilightUiContribution,
        ) -> BoxFuture<'_, Result<()>> {
            Box::pin(async { Ok(()) })
        }
        fn overlay_show(
            &self,
            _plugin_id: &str,
            _opts: Option<Value>,
        ) -> BoxFuture<'_, Result<()>> {
            Box::pin(async { Ok(()) })
        }
        fn overlay_hide(&self, _plugin_id: &str) -> BoxFuture<'_, Result<()>> {
            Box::pin(async { Ok(()) })
        }
        fn overlay_configure(
            &self,
            _plugin_id: &str,
            config: Value,
        ) -> BoxFuture<'_, Result<Value>> {
            Box::pin(async move { Ok(normalize_overlay_config(&config)) })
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
    pub decoders: BTreeMap<String, TwilightDecoderRegistration>,
    pub provider_order: Vec<String>,
    pub commands: BTreeMap<String, Value>,
    pub ui_contributions: Vec<TwilightUiContribution>,
    pub overlay_visible: bool,
    pub overlay_config: Option<Value>,
    pub overlay_notifications: Vec<OverlayNotification>,
    pub experience_schemas: BTreeMap<String, ExperienceUiSchema>,
    pub experience_events: Vec<(String, Value)>,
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

    crate::powerpulse::install(ctx, &shared.plugin_root, &deps.manifest, deps.settings_repo.clone())?;
    // Settings API (`settings` permission)
    {
        let sh = shared.clone();
        let repo = deps.settings_repo.clone();
        let plugin_id = deps.manifest.id.clone();
        let declared_secret_keys: Arc<HashSet<String>> = Arc::new(
            extract_settings_schema(deps.manifest.contributes.as_ref())
                .unwrap_or_default()
                .into_iter()
                .filter(|f| f.field_type == PluginSettingFieldType::Secret)
                .map(|f| f.key)
                .collect(),
        );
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
                                match repo.set_from_plugin(&plugin_id, &k, v, declared_secret_keys.contains(&k)) {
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

    {
        let manifest = deps.manifest.clone();
        let regs = deps.registrations.clone();
        globals
            .set(
                "__twilight_host_register_decoder",
                Function::new(ctx.clone(), move |meta_json: String| {
                    let manifest = manifest.clone();
                    let regs = regs.clone();
                    Promised(async move {
                        let result = register_decoder_metadata(&manifest, &regs, &meta_json).await;
                        match result {
                            Ok(()) => json!({ "ok": true }).to_string(),
                            Err(error) => json!({ "error": error.to_string() }).to_string(),
                        }
                    })
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
    }

    // Bounded local file bridge used by decoder plugins. The actual path check is
    // repeated for every operation so a settings change immediately revokes access.
    {
        let sh = shared.clone();
        let services = deps.host_services.clone();
        let manifest = Arc::new(deps.manifest.clone());
        globals
            .set(
                "__twilight_host_files_call",
                Function::new(
                    ctx.clone(),
                    move |op: String, path: String, offset: Option<u64>, length: Option<usize>| {
                        let sh = sh.clone();
                        let services = services.clone();
                        let manifest = manifest.clone();
                        Promised(async move {
                            if let Err(err) = sh.require_permission(TwilightPluginPermission::FilesystemRead) {
                                return json!({ "error": err }).to_string();
                            }
                            match crate::runtime::filesystem::call_filesystem_async(
                                services, manifest, op, path, offset, length,
                            )
                            .await
                            {
                                Ok(value) => json!({ "ok": value }).to_string(),
                                Err(error) => json!({ "error": redact_sensitive_text(&error.to_string()) }).to_string(),
                            }
                        })
                    },
                )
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

        let aborts = crate::runtime::abort::AbortRegistry::default();
        let login_aborts=aborts.clone();
        let service=deps.host_services.clone();
        let allowed=deps.manifest.id==INTERNAL_NCM_PLUGIN_ID && deps.official_ncm_login_available;
        globals.set("__twilight_host_ncm_official_login",Function::new(ctx.clone(),move |id:u32|{
            let (ticket,rx)=login_aborts.register(id);
            let service=service.clone();
            Promised(async move{
                let _keep=ticket;
                if !allowed {return json!({"error":"此音源不支持官方网页登录"}).to_string()}
                match service.official_ncm_login(rx).await {
                    Ok(session)=>json!({"ok":session}).to_string(),
                    Err(error)=>json!({"error":redact_sensitive_text(&error.to_string())}).to_string(),
                }
            })
        }).map_err(|e|PluginError::Runtime(e.to_string()))?).map_err(|e|PluginError::Runtime(e.to_string()))?;
        let cancel = aborts.clone();
        globals
            .set(
                "__twilight_cancel_ncm_request",
                Function::new(ctx.clone(), move |id: u32| cancel.cancel(id))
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
                    move |path_with_query: String, cookie_opt: Option<String>,id:u32| {
                        let (ticket,rx)=aborts.register(id);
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
                            let params=Value::Object(params);let _ticket=ticket;
                            let response=tokio::select!{biased; _=rx=>return json!({"error":"Metadata request cancelled"}).to_string(),r=gw.invoke(&route,&params)=>r};
                            match response {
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

        let gw_cache = deps.ncm_gateway.clone();
        let song_cache = gw_cache.as_ref().and_then(|gw| gw.song_cache.clone()).unwrap_or_else(|| {
            NcmSongCache::new(deps.data_dir.join("song-cache"))
                .with_allow_loopback_http(shared.allow_loopback_http)
        });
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

    // External Provider Auth Bridge (`qishuiAuth` & `qqmusicAuth`)
    {
        let auth = deps.qishui_auth.clone();
        let pid = deps.manifest.id.clone();
        let plugin_root = shared.plugin_root.clone();
        globals
            .set(
                "__twilight_host_qishui_auth",
                Function::new(ctx.clone(), move |op: String, args_json: String| {
                    let auth = auth.clone();
                    let pid = pid.clone();
                    let plugin_root = plugin_root.clone();
                    Promised(async move {
                        if pid != QISHUI_PLUGIN_ID && pid != QQMUSIC_PLUGIN_ID && pid != INTERNAL_NCM_PLUGIN_ID {
                            return json!({ "error": format!("plugin `{pid}` is not permitted to access qishuiAuth") })
                                .to_string();
                        }
                        let args: Value = serde_json::from_str(&args_json).unwrap_or_else(|_| json!({}));
                        let out = match op.as_str() {
                            "getQrLogin" => match auth.get_qr_login(&plugin_root).await {
                                Ok(login) => json!({ "ok": login }),
                                Err(e) => json!({ "error": redact_sensitive_text(&e.to_string()) }),
                            },
                            "checkQrLogin" => {
                                let key = args.get("key").and_then(Value::as_str).unwrap_or("");
                                match auth.check_qr_login(&plugin_root, key).await {
                                    Ok(res) => json!({ "ok": res }),
                                    Err(e) => json!({ "error": redact_sensitive_text(&e.to_string()) }),
                                }
                            }
                            "clear" => match auth.clear(Some(&plugin_root)).await {
                                Ok(()) => json!({ "ok": true }),
                                Err(e) => json!({ "error": redact_sensitive_text(&e.to_string()) }),
                            },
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

        let qq_aborts = crate::runtime::abort::AbortRegistry::default();
        let qq_login_aborts = qq_aborts.clone();
        let qq_auth = deps.qishui_auth.clone();
        let qq_service = deps.host_services.clone();
        let qq_allowed = deps.manifest.id == QQMUSIC_PLUGIN_ID
            && (deps.qishui_auth.has_qqmusic_official_sign_in()
                || deps.host_services.official_qqmusic_login_available());
        globals
            .set(
                "__twilight_host_qqmusic_official_login",
                Function::new(ctx.clone(), move |id: u32| {
                    let (ticket, rx) = qq_login_aborts.register(id);
                    let qq_auth = qq_auth.clone();
                    let qq_service = qq_service.clone();
                    Promised(async move {
                        let _keep = ticket;
                        if !qq_allowed {
                            return json!({ "error": "此音源不支持 QQ 音乐官方网页登录" }).to_string();
                        }
                        let res = if qq_auth.has_qqmusic_official_sign_in() {
                            qq_auth.invoke_qqmusic_official_login(rx).await
                        } else {
                            qq_service.official_qqmusic_login(rx).await
                        };
                        match res {
                            Ok(cred) => json!({ "ok": cred }).to_string(),
                            Err(error) => {
                                json!({ "error": redact_sensitive_text(&error.to_string()) })
                                    .to_string()
                            }
                        }
                    })
                })
                .map_err(|e| PluginError::Runtime(e.to_string()))?,
            )
            .map_err(|e| PluginError::Runtime(e.to_string()))?;
        globals
            .set(
                "__twilight_cancel_qqmusic_login",
                Function::new(ctx.clone(), move |id: u32| qq_aborts.cancel(id))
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
            TwilightPluginType::Decoder => "decoder",
        })
        .collect();

    // The v6 companion and its browser assets require Node and Electron across
    // provider versions. Omit both QR methods up front to select Passport unless
    // the host supplies a compatible backend. Never retry a denied challenge.
    let browser_qr_companion = deps.manifest.id == QISHUI_PLUGIN_ID
        && deps.manifest.runtime_files.as_ref().is_some_and(|files| {
            files.iter().any(|p| p == "qishui-auth-v6.cjs")
                && files.iter().any(|p| p == "qishui-auth-v6")
        });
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
        "enableQishuiQr": !browser_qr_companion || deps.qishui_auth.has_external_qr_backend(),
        "enableQishuiAuth": matches!(deps.manifest.id.as_str(), QISHUI_PLUGIN_ID | QQMUSIC_PLUGIN_ID),
        "enableQqmusicAuth": deps.manifest.id == QQMUSIC_PLUGIN_ID
            && (deps.qishui_auth.has_qqmusic_official_sign_in()
                || deps.host_services.official_qqmusic_login_available()),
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
        ("player", "getState" | "getPlaybackInfo") => {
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
        ("player", "togglePause") => {
            shared.require_permission(TwilightPluginPermission::PlayerControl)?;
            svc.player_toggle_pause().await.map_err(|e| e.to_string())
        }
        ("player", "stop") => {
            shared.require_permission(TwilightPluginPermission::PlayerControl)?;
            svc.player_stop().await.map_err(|e| e.to_string())
        }
        ("player", "next") => {
            shared.require_permission(TwilightPluginPermission::PlayerControl)?;
            svc.player_next().await.map_err(|e| e.to_string())
        }
        ("player", "previous") => {
            shared.require_permission(TwilightPluginPermission::PlayerControl)?;
            svc.player_previous().await.map_err(|e| e.to_string())
        }
        ("player", "playTracks") => {
            shared.require_permission(TwilightPluginPermission::PlayerControl)?;
            let ids: Vec<String> = args
                .first()
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(ToString::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let start_index = args.get(1).and_then(Value::as_u64).map(|n| n as usize);
            svc.player_play_tracks(ids, start_index)
                .await
                .map_err(|e| e.to_string())
        }
        ("player", "seek") => {
            shared.require_permission(TwilightPluginPermission::PlayerControl)?;
            let pos = args.first().and_then(Value::as_f64).unwrap_or(0.0);
            let pos_ms = if pos.is_finite() && pos > 0.0 {
                pos.round() as u64
            } else {
                0
            };
            svc.player_seek(pos_ms).await.map_err(|e| e.to_string())
        }
        ("player", "setVolume") => {
            shared.require_permission(TwilightPluginPermission::PlayerControl)?;
            let vol = args.first().and_then(Value::as_f64).unwrap_or(1.0);
            svc.player_set_volume(vol).await.map_err(|e| e.to_string())
        }
        ("player", "setPlayMode") => {
            shared.require_permission(TwilightPluginPermission::PlayerControl)?;
            let mode = args
                .first()
                .and_then(Value::as_str)
                .unwrap_or("sequential")
                .to_string();
            svc.player_set_play_mode(mode)
                .await
                .map_err(|e| e.to_string())
        }
        ("library", "getTracks" | "queryTracks") => {
            shared.require_permission(TwilightPluginPermission::LibraryRead)?;
            svc.library_get_tracks(args.first().cloned())
                .await
                .map_err(|e| e.to_string())
        }
        ("library", "getTracksByIds") => {
            shared.require_permission(TwilightPluginPermission::LibraryRead)?;
            let ids: Vec<String> = args
                .first()
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(ToString::to_string)
                        .collect()
                })
                .unwrap_or_default();
            svc.library_get_tracks_by_ids(ids)
                .await
                .map_err(|e| e.to_string())
        }
        ("library", "patchTracks") => {
            shared.require_permission(TwilightPluginPermission::LibraryWrite)?;
            svc.library_patch_tracks(args.first().cloned().unwrap_or_else(|| json!([])))
                .await
                .map_err(|e| e.to_string())
        }
        ("library", "getCover") => {
            shared.require_permission(TwilightPluginPermission::LibraryRead)?;
            let track_id = args
                .first()
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let cover = svc
                .library_get_cover(track_id)
                .await
                .map_err(|e| e.to_string())?;
            Ok(cover.map(Value::String).unwrap_or(Value::Null))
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
        ("library", "getPlaylists" | "listPlaylists") => {
            shared.require_permission(TwilightPluginPermission::LibraryRead)?;
            svc.library_get_playlists().await.map_err(|e| e.to_string())
        }
        ("library", "createPlaylist") => {
            shared.require_permission(TwilightPluginPermission::LibraryWrite)?;
            let name = args
                .first()
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if name.is_empty() {
                return Err("playlist name must not be empty".into());
            }
            svc.library_create_playlist(name)
                .await
                .map_err(|e| e.to_string())
        }
        ("library", "addTracksToPlaylist") => {
            shared.require_permission(TwilightPluginPermission::LibraryWrite)?;
            let pid = args
                .first()
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let ids: Vec<String> = args
                .get(1)
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(ToString::to_string)
                        .collect()
                })
                .unwrap_or_default();
            svc.library_add_tracks_to_playlist(pid, ids)
                .await
                .map_err(|e| e.to_string())
        }
        ("library", "removeTracksFromPlaylist") => {
            shared.require_permission(TwilightPluginPermission::LibraryWrite)?;
            let pid = args
                .first()
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let ids: Vec<String> = args
                .get(1)
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(ToString::to_string)
                        .collect()
                })
                .unwrap_or_default();
            svc.library_remove_tracks_from_playlist(pid, ids)
                .await
                .map_err(|e| e.to_string())
        }
        ("library", "importPlaylists") => {
            shared.require_permission(TwilightPluginPermission::LibraryWrite)?;
            svc.library_import_playlists(args.first().cloned().unwrap_or_else(|| json!({})))
                .await
                .map(|_| Value::Null)
                .map_err(|e| e.to_string())
        }
        ("appSettings", "get") => {
            shared.require_permission(TwilightPluginPermission::AppSettings)?;
            let key = args
                .first()
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            svc.app_settings_get(key).await.map_err(|e| e.to_string())
        }
        ("appSettings", "update") => {
            shared.require_permission(TwilightPluginPermission::AppSettings)?;
            let patch = args.first().cloned().unwrap_or_else(|| json!({}));
            svc.app_settings_update(patch)
                .await
                .map_err(|e| e.to_string())
        }
        ("host", "captureScreenshot") => {
            shared.require_permission(TwilightPluginPermission::AppSettings)?;
            let shot = svc
                .host_capture_screenshot()
                .await
                .map_err(|e| e.to_string())?;
            Ok(shot.map(Value::String).unwrap_or(Value::Null))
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
        ("ui", "register") => {
            shared.require_permission(TwilightPluginPermission::UiInject)?;
            let mut raw = args
                .first()
                .and_then(Value::as_object)
                .cloned()
                .ok_or_else(|| "ui.register expects an object contribution".to_string())?;
            raw.insert("pluginId".into(), Value::String(plugin_id.to_string()));
            if raw.get("title").and_then(Value::as_str).is_none_or(|s| s.trim().is_empty()) {
                let fallback = raw
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("extension")
                    .to_string();
                raw.insert("title".into(), Value::String(fallback));
            }
            let contrib: TwilightUiContribution = serde_json::from_value(Value::Object(raw))
                .map_err(|e| format!("invalid UI contribution: {e}"))?;
            {
                let mut guard = regs.lock().await;
                guard.ui_contributions.retain(|c| c.id != contrib.id);
                guard.ui_contributions.push(contrib.clone());
            }
            svc.register_ui_contribution(plugin_id, contrib)
                .await
                .map_err(|e| e.to_string())?;
            Ok(Value::Bool(true))
        }
        ("ui", "notify" | "registerOverlayNotification") => {
            shared.require_permission(TwilightPluginPermission::UiInject)?;
            let raw_arg = args.first().cloned().unwrap_or_else(|| json!({}));
            let notif = if let Some(msg) = raw_arg.as_str() {
                OverlayNotification {
                    kind: "info".into(),
                    message: msg.chars().take(400).collect(),
                    duration_ms: Some(4_000),
                }
            } else {
                let obj = raw_arg.as_object();
                let kind = match obj
                    .and_then(|o| o.get("kind").or_else(|| o.get("severity")))
                    .and_then(Value::as_str)
                {
                    Some(k @ ("info" | "success" | "warning" | "error")) => k.to_string(),
                    Some("warn") => "warning".to_string(),
                    _ => "info".to_string(),
                };
                let message = obj
                    .and_then(|o| o.get("message"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .chars()
                    .take(400)
                    .collect::<String>();
                let duration_ms = obj
                    .and_then(|o| o.get("durationMs"))
                    .and_then(Value::as_u64)
                    .map(|ms| ms.clamp(2_500, 30_000));
                OverlayNotification {
                    kind,
                    message,
                    duration_ms,
                }
            };
            regs.lock().await.overlay_notifications.push(notif.clone());
            svc.register_overlay_notification(notif)
                .await
                .map_err(|e| e.to_string())?;
            Ok(Value::Bool(true))
        }
        ("overlay", "show") => {
            shared.require_permission(TwilightPluginPermission::UiInject)?;
            let opts = args.first().cloned().filter(|v| !v.is_null());
            svc.overlay_show(plugin_id, opts.clone()).await.map_err(|e| e.to_string())?;
            let mut reg = regs.lock().await;
            if let Some(cfg)=opts { reg.overlay_config=Some(normalize_overlay_config(&cfg)); }
            reg.overlay_visible=true;
            Ok(Value::Bool(true))
        }
        ("overlay", "hide") => {
            shared.require_permission(TwilightPluginPermission::UiInject)?;
            regs.lock().await.overlay_visible = false;
            svc.overlay_hide(plugin_id)
                .await
                .map_err(|e| e.to_string())?;
            Ok(Value::Bool(true))
        }
        ("overlay", "configure") => {
            shared.require_permission(TwilightPluginPermission::UiInject)?;
            let raw = args.first().cloned().unwrap_or_else(|| json!({}));
            let normalized = svc
                .overlay_configure(plugin_id, raw)
                .await
                .map_err(|e| e.to_string())?;
            regs.lock().await.overlay_config = Some(normalized.clone());
            Ok(normalized)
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
        ("experience", "emit") => {
            shared.require_permission(TwilightPluginPermission::UiInject)?;
            let ev = args
                .first()
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if ev.is_empty() || ev.len() > 128 {
                return Err("experience event name must be 1..=128 chars".into());
            }
            let payload = args.get(1).cloned().unwrap_or(Value::Null);
            regs.lock()
                .await
                .experience_events
                .push((ev.clone(), payload.clone()));
            svc.emit_host_event(plugin_id, &format!("experience:{ev}"), payload)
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
    if !manifest.permissions.contains(&TwilightPluginPermission::Network) {
        return Err(format!("plugin {} requires network for providers.register",manifest.id));
    }
    let val: Value = serde_json::from_str(meta_json).map_err(|e| e.to_string())?;
    let id = val
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "mediaProvider missing non-empty `id`".to_string())?
        .to_string();
    if id == "local" || (id == "ncm" && manifest.id != INTERNAL_NCM_PLUGIN_ID) {
        return Err(format!("provider id {id} is reserved"));
    }
    let name = val
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("mediaProvider `{id}` missing non-empty `name`"))?
        .to_string();

    let supported_set: HashSet<&str> = TWILIGHT_MEDIA_PROVIDER_METHODS.iter().copied().collect();
    let mut supported_methods = Vec::new();
    if let Some(arr) = val.get("methods").and_then(Value::as_array) {
        for m in arr {
            if let Some(ms) = m.as_str()
                && supported_set.contains(ms)
            {
                supported_methods.push(ms.to_string());
            }
        }
    }

    let mut capabilities = Vec::new();
    if let Some(declared) = val.get("capabilities") {
        if let Some(items) = declared.as_array() {
            for value in items {
                if let Ok(cap) =
                    serde_json::from_value::<TwilightMediaProviderCapability>(value.clone())
                    && !capabilities.contains(&cap)
                {
                    capabilities.push(cap);
                }
            }
        }
        if capabilities.is_empty() {
            return Err(format!(
                "mediaProvider `{id}` must declare at least one supported capability"
            ));
        }
    } else {
        // Older native providers did not have to declare capabilities. Preserve their contract
        // without inventing capabilities for a provider that explicitly chose a narrower set.
        for method in &supported_methods {
            if let Some(cap) = infer_capability_for_method(method)
                && !capabilities.contains(&cap)
            {
                capabilities.push(cap);
            }
        }
    }
    if capabilities.contains(&TwilightMediaProviderCapability::Library)
        && !manifest.permissions.contains(&TwilightPluginPermission::LibraryRead) {
        return Err("注册 library Provider 能力需要 library:read 权限".into());
    }

    let ui: Option<TwilightProviderUiMetadata> = val
        .get("ui")
        .filter(|v| !v.is_null())
        .and_then(|v| serde_json::from_value(v.clone()).ok());

    let reg = TwilightMediaProviderRegistration {
        id: id.clone(),
        name,
        plugin_id: manifest.id.clone(),
        capabilities,
        supported_methods,
        ui,
        health: None,
    };

    let mut registrations = regs.lock().await;
    if !registrations.providers.contains_key(&id) {
        registrations.provider_order.push(id.clone());
    }
    registrations.providers.insert(id, reg);
    Ok(())
}

async fn register_decoder_metadata(
    manifest: &TwilightPluginManifest,
    regs: &Arc<Mutex<PluginRuntimeRegistrations>>,
    meta_json: &str,
) -> Result<()> {
    let raw: Value = serde_json::from_str(meta_json)?;
    let id = raw["id"].as_str().unwrap_or_default();
    let mut registration = declared_decoder(manifest, id)?;
    let extensions: Vec<String> = serde_json::from_value(raw["extensions"].clone())?;
    if registration.extensions != extensions
        || raw.get("priority").is_some_and(|n| n != registration.priority)
        || raw.get("magic").is_some_and(|m| m != &json!(registration.magic))
    {
        return Err(PluginError::InvalidInput("decoder must match contributes.decoders".into()));
    }
    if let Some(name) = raw["name"].as_str() {
        registration.name = name.to_owned();
    }
    let mut regs = regs.lock().await;
    if regs.decoders.contains_key(id) {
        return Err(PluginError::InvalidInput("duplicate decoder registration".into()));
    }
    regs.decoders.insert(id.to_owned(), registration);
    Ok(())
}

pub(crate) fn declared_decoder(manifest: &TwilightPluginManifest, id: &str) -> Result<TwilightDecoderRegistration> {
    if !manifest.plugin_type.contains(&TwilightPluginType::Decoder)
        || !manifest.permissions.contains(&TwilightPluginPermission::FilesystemRead)
    {
        return Err(PluginError::PermissionDenied("decoder requires type decoder and filesystem:read".into()));
    }
    let item = manifest.contributes.as_ref().and_then(|c| c["decoders"].as_array())
        .and_then(|items| items.iter().find(|entry| entry["id"] == id))
        .ok_or_else(|| PluginError::InvalidInput(format!("undeclared decoder: {id}")))?;
    let mut extensions: Vec<String> = serde_json::from_value(item["extensions"].clone())?;
    extensions.iter_mut().for_each(|s| s.make_ascii_lowercase());
    Ok(TwilightDecoderRegistration {
        id: id.to_owned(),
        name: item["name"].as_str().unwrap_or(id).to_owned(),
        plugin_id: manifest.id.clone(),
        extensions,
        magic: item.get("magic").cloned().map(serde_json::from_value).transpose()?.unwrap_or_default(),
        priority: item["priority"].as_i64().unwrap_or_default() as i32,
        supported_methods: ["probe", "open", "readAt", "close"].map(String::from).to_vec(),
    })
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
    internal.decoders = new Map();
    internal.commands = new Map();
    internal.eventListeners = new Map();
    internal.experienceActionHandlers = new Map();
    internal.experienceRequestHandlers = new Set();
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
                if (key === undefined || key === null || key === "") {
                    return unwrapHost(global.__twilight_host_settings_call("getAll", null, null));
                }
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
            async getPlaybackInfo() { return unwrapHost(await global.__twilight_host_service_call("player", "getPlaybackInfo", "[]")); },
            async play(track) { return unwrapHost(await global.__twilight_host_service_call("player", "play", JSON.stringify([track ?? null]))); },
            async pause() { return unwrapHost(await global.__twilight_host_service_call("player", "pause", "[]")); },
            async togglePause() { return unwrapHost(await global.__twilight_host_service_call("player", "togglePause", "[]")); },
            async stop() { return unwrapHost(await global.__twilight_host_service_call("player", "stop", "[]")); },
            async next() { return unwrapHost(await global.__twilight_host_service_call("player", "next", "[]")); },
            async previous() { return unwrapHost(await global.__twilight_host_service_call("player", "previous", "[]")); },
            async playTracks(ids, startIndex) { return unwrapHost(await global.__twilight_host_service_call("player", "playTracks", JSON.stringify([Array.isArray(ids) ? ids : [], startIndex ?? null]))); },
            async seek(positionMs) { return unwrapHost(await global.__twilight_host_service_call("player", "seek", JSON.stringify([Number(positionMs) || 0]))); },
            async setVolume(volume) { return unwrapHost(await global.__twilight_host_service_call("player", "setVolume", JSON.stringify([Number(volume) || 0]))); },
            async setPlayMode(mode) { return unwrapHost(await global.__twilight_host_service_call("player", "setPlayMode", JSON.stringify([String(mode || "sequential")]))); },
            onStateChange(fn) { return twilight.events.on("player:stateChange", fn); },
        },
        library: {
            async getTracks(query) { return unwrapHost(await global.__twilight_host_service_call("library", "getTracks", JSON.stringify([query ?? null]))); },
            async queryTracks(query) { return unwrapHost(await global.__twilight_host_service_call("library", "queryTracks", JSON.stringify([query ?? null]))); },
            async getTracksByIds(ids) { return unwrapHost(await global.__twilight_host_service_call("library", "getTracksByIds", JSON.stringify([Array.isArray(ids) ? ids : []]))); },
            async patchTracks(patches) { return unwrapHost(await global.__twilight_host_service_call("library", "patchTracks", JSON.stringify([Array.isArray(patches) ? patches : []]))); },
            async getCover(trackId) { return unwrapHost(await global.__twilight_host_service_call("library", "getCover", JSON.stringify([String(trackId || "")]))); },
            async search(keyword, limit) { return unwrapHost(await global.__twilight_host_service_call("library", "search", JSON.stringify([String(keyword || ""), limit ?? null]))); },
            async getPlaylists() { return unwrapHost(await global.__twilight_host_service_call("library", "getPlaylists", "[]")); },
            async listPlaylists() { return unwrapHost(await global.__twilight_host_service_call("library", "listPlaylists", "[]")); },
            async createPlaylist(name) { return unwrapHost(await global.__twilight_host_service_call("library", "createPlaylist", JSON.stringify([String(name || "")]))); },
            async addTracksToPlaylist(playlistId, trackIds) { return unwrapHost(await global.__twilight_host_service_call("library", "addTracksToPlaylist", JSON.stringify([String(playlistId || ""), Array.isArray(trackIds) ? trackIds : []]))); },
            async removeTracksFromPlaylist(playlistId, trackIds) { return unwrapHost(await global.__twilight_host_service_call("library", "removeTracksFromPlaylist", JSON.stringify([String(playlistId || ""), Array.isArray(trackIds) ? trackIds : []]))); },
            async importPlaylists(request) { return unwrapHost(await global.__twilight_host_service_call("library", "importPlaylists", JSON.stringify([request ?? { playlists: [] }]))); },
        },
        appSettings: {
            async get(key) { return unwrapHost(await global.__twilight_host_service_call("appSettings", "get", JSON.stringify([key ?? null]))); },
            async update(patch) { return unwrapHost(await global.__twilight_host_service_call("appSettings", "update", JSON.stringify([patch ?? {}]))); },
        },
        host: {
            async captureScreenshot() { return unwrapHost(await global.__twilight_host_service_call("host", "captureScreenshot", "[]")); },
        },
        clipboard: {
            async readText() { return unwrapHost(await global.__twilight_host_service_call("clipboard", "readText", "[]")); },
            async writeText(text) { return unwrapHost(await global.__twilight_host_service_call("clipboard", "writeText", JSON.stringify([String(text ?? "")]))); },
        },
        commands: {
            register(id, handler, meta = {}) {
                const cmdId = String(id).trim();
                if (!cmdId) throw new Error("command id is required");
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
            async register(contribution) {
                return unwrapHost(await global.__twilight_host_service_call("ui", "register", JSON.stringify([contribution ?? {}])));
            },
            onCommand(command, handler) {
                const cmdId = String(command || "").trim();
                if (!cmdId) throw new Error("UI command is required");
                if (typeof handler !== "function") throw new TypeError("UI command handler must be a function");
                internal.commands.set(cmdId, handler);
                global.__twilight_host_service_call("commands", "register", JSON.stringify([cmdId, { source: "ui" }]));
                return () => internal.commands.delete(cmdId);
            },
            async notify(notice) {
                return unwrapHost(await global.__twilight_host_service_call("ui", "notify", JSON.stringify([notice ?? {}])));
            },
            async registerOverlayNotification(notification) {
                return unwrapHost(await global.__twilight_host_service_call("ui", "registerOverlayNotification", JSON.stringify([notification ?? {}])));
            },
            async pushExperienceSchema(experienceId, uiSchema) {
                return unwrapHost(await global.__twilight_host_service_call("ui", "pushExperienceSchema", JSON.stringify([String(experienceId), uiSchema ?? {}])));
            },
            onExperienceAction(experienceId, handler) {
                if (typeof experienceId === "function") {
                    internal.experienceActionHandlers.set("*", experienceId);
                    return () => internal.experienceActionHandlers.delete("*");
                }
                const id = String(experienceId);
                if (typeof handler === "function") internal.experienceActionHandlers.set(id, handler);
                return () => internal.experienceActionHandlers.delete(id);
            },
        },
        overlay: {
            async show(opts) {
                return unwrapHost(await global.__twilight_host_service_call("overlay", "show", JSON.stringify([opts ?? null])));
            },
            async hide() {
                return unwrapHost(await global.__twilight_host_service_call("overlay", "hide", "[]"));
            },
            async configure(config) {
                return unwrapHost(await global.__twilight_host_service_call("overlay", "configure", JSON.stringify([config ?? {}])));
            },
        },
        experience: {
            onRequest(handler) {
                if (typeof handler !== "function") throw new TypeError("experience request handler must be a function");
                internal.experienceRequestHandlers.add(handler);
                return () => internal.experienceRequestHandlers.delete(handler);
            },
            emit(event, value) {
                const ev = String(event || "").trim();
                if (!ev || ev.length > 128) return;
                global.__twilight_host_service_call("experience", "emit", JSON.stringify([ev, value ?? null]));
            },
        },
        themes: {
            async register() {
                throw new Error("Themes must be declared in plugin.json contributes.themes");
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
                    capabilities: providerObj.capabilities,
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
        decoders: {
            async register(decoderObj) {
                if (!decoderObj || typeof decoderObj !== "object") throw new TypeError("decoders.register expects an object");
                const id = String(decoderObj.id || "").trim();
                const name = String(decoderObj.name || id).trim();
                if (!id || !name) throw new Error("decoder must specify non-empty id and name");
                const methods = ["probe", "open", "readAt", "close"].filter((m) => typeof decoderObj[m] === "function");
                if (methods.length !== 4) throw new Error("decoder must implement probe, open, readAt and close");
                const extensions = Array.isArray(decoderObj.extensions) ? decoderObj.extensions.map((v) => String(v).trim().toLowerCase()) : [];
                const meta = { id, name, extensions, magic: decoderObj.magic, priority: decoderObj.priority };
                unwrapHost(await global.__twilight_host_register_decoder(JSON.stringify(meta)));
                internal.decoders.set(id, decoderObj);
            },
        },
        files: {
            async stat(path) {
                return unwrapHost(await global.__twilight_host_files_call("stat", String(path), null, null));
            },
            async readRange(path, offset, length) {
                if (!Number.isSafeInteger(offset) || offset < 0 || !Number.isSafeInteger(length) || length < 0 || length > 8388608)
                    throw new RangeError("Invalid decoder file range");
                const encoded = unwrapHost(await global.__twilight_host_files_call("readRange", String(path), offset, length));
                const bytes = global.__twilight_bytes_decode(encoded, "base64");
                return bytes;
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
        let sequence=0;
        async function songCache(op, trackId, url, fileName, metadata) {
            // Older providers passed (trackId, quality, url).
            if (/^https?:\/\//i.test(fileName) && !/^https?:\/\//i.test(url)) {
                [url, fileName] = [fileName, url];
                if (op === "get") op = "resolve";
            }
            const quality = metadata?.quality || fileName || "standard";
            return unwrapHost(await global.__twilight_host_ncm_cache(op, String(trackId || ""), String(quality), String(url || "")));
        }
        twilight.internal.ncm = {
            officialLoginAvailable: Boolean(cfg.officialNcmLoginAvailable),
            async officialLogin(options = {}) {
                const signal=options?.signal;signal?.throwIfAborted();const id=++sequence;
                const pending=global.__twilight_host_ncm_official_login(id);
                const abort=()=>global.__twilight_cancel_ncm_request(id);
                signal?.addEventListener("abort",abort,{once:true});
                try{return unwrapHost(await pending)}finally{signal?.removeEventListener("abort",abort)}
            },
            async request(pathWithQuery, cookie = "", options = {}) {
                const signal=options?.signal;signal?.throwIfAborted();const id=++sequence;
                const pending=global.__twilight_host_ncm_request(String(pathWithQuery || "/"),cookie?String(cookie):null,id);
                const abort=()=>global.__twilight_cancel_ncm_request(id);
                signal?.addEventListener("abort",abort,{once:true});
                try{return unwrapHost(await pending)}finally{signal?.removeEventListener("abort",abort)}
            },
            async invoke(route, params = {}) {
                return unwrapHost(await global.__twilight_host_ncm_invoke(String(route), JSON.stringify(params || {})));
            },
            async getCachedSong(trackId, quality = "standard", url = "") {
                return unwrapHost(await global.__twilight_host_ncm_cache("get", String(trackId || ""), String(quality || "standard"), String(url || "")));
            },
            async cacheSong(trackId, url = "", fileName = "standard", metadata = {}) {
                return songCache("resolve", trackId, url, fileName, metadata);
            },
            async resolveCachedSong(trackId, url = "", fileName = "standard", metadata = {}) {
                return songCache("get", trackId, url, fileName, metadata);
            },
            async prepareAutoMixSong(trackId, url = "", fileName = "standard", metadata = {}) {
                return songCache("prepareAutoMix", trackId, url, fileName, metadata);
            },
        };
    }

    if (cfg.enableQishuiAuth) {
        const qishuiApi = {
            ...(cfg.enableQishuiQr ? {
                async getQrLogin() { return unwrapHost(await global.__twilight_host_qishui_auth("getQrLogin", "{}")); },
                async checkQrLogin(key) {
                    return unwrapHost(await global.__twilight_host_qishui_auth("checkQrLogin", JSON.stringify({ key: String(key ?? "") })));
                },
            } : {}),
            async clear() {
                unwrapHost(await global.__twilight_host_qishui_auth("clear", "{}"));
                return undefined;
            },
            async getStatus() { return unwrapHost(await global.__twilight_host_qishui_auth("getStatus", "{}")); },
            async completeCookieLogin(cookie, accountName = null) {
                return unwrapHost(await global.__twilight_host_qishui_auth("completeLogin", JSON.stringify({ cookie, accountName })));
            },
            async logout() { return unwrapHost(await global.__twilight_host_qishui_auth("logout", "{}")); },
        };
        twilight.internal.qishuiAuth = qishuiApi;
        twilight.qishuiAuth = qishuiApi;
    }

    if (cfg.enableQqmusicAuth) {
        let qqSequence = 0;
        const qqmusicApi = {
            async officialLogin(options = {}) {
                const signal = options?.signal;
                signal?.throwIfAborted();
                const id = ++qqSequence;
                const pending = global.__twilight_host_qqmusic_official_login(id);
                const abort = () => global.__twilight_cancel_qqmusic_login(id);
                signal?.addEventListener("abort", abort, { once: true });
                try { return unwrapHost(await pending); }
                finally { signal?.removeEventListener("abort", abort); }
            },
        };
        twilight.internal.qqmusicAuth = qqmusicApi;
        twilight.qqmusicAuth = qqmusicApi;
    }

    global.twilight = twilight;

    internal.context = {
        apiVersion: cfg.apiVersion,
        storagePath: cfg.plugin.dataDir,
        plugin: cfg.plugin,
        twilight,
        logger: twilight.log,
        log: twilight.log,
        settings: twilight.settings,
        storage: twilight.storage,
        player: twilight.player,
        library: twilight.library,
        appSettings: twilight.appSettings,
        host: twilight.host,
        commands: twilight.commands,
        events: twilight.events,
        ui: twilight.ui,
        overlay: twilight.overlay,
        experience: twilight.experience,
        themes: twilight.themes,
        clipboard: twilight.clipboard,
        providers: twilight.providers,
        mediaProviders: twilight.mediaProviders,
        decoders: twilight.decoders,
        files: twilight.files,
    };

    const fmtErr = (err) => {
        if (!err || typeof err !== "object") return String(err);
        const head = String(err);
        return err.stack ? head + "\n" + err.stack : head;
    };

    const metadataControllers=new Map();
    internal.__cancelMetadataProvider=id=>metadataControllers.get(id)?.abort(new Error("Metadata demand cancelled"));
    internal.__invokeMetadataProvider=async function(rpcId,providerId,method,argsJson,idempotencyKey){
        const controller=new AbortController();metadataControllers.set(rpcId,controller);
        try{const p=internal.providers.get(providerId);if(!p || typeof p[method]!=="function")throw Error("Provider method unavailable");
            const value=await p[method](...JSON.parse(argsJson),{signal:controller.signal,idempotencyKey:idempotencyKey??undefined});
            if(!controller.signal.aborted)global.__twilight_rpc_resolve(rpcId,JSON.stringify({value:value??null}));
        }catch(e){if(!controller.signal.aborted)global.__twilight_rpc_reject(rpcId,fmtErr(e));}
        finally{metadataControllers.delete(rpcId);}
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
            global.__twilight_rpc_reject(rpcId, fmtErr(err), String(err?.name || "Error"));
        }
    };

    internal.__invokeDecoder = async function (rpcId, decoderId, method, argsJson) {
        try {
            const decoder = internal.decoders.get(decoderId);
            if (!decoder) throw new Error("registered decoder not found: " + decoderId);
            const fn = decoder[method];
            if (typeof fn !== "function") throw new Error("decoder " + decoderId + " does not implement method " + method);
            const args = JSON.parse(argsJson || "[]");
            const out = await fn.apply(decoder, args);
            const value = method === "readAt" && out instanceof Uint8Array
                ? global.__twilight_bytes_encode(out, "base64") : out;
            global.__twilight_rpc_resolve(rpcId, JSON.stringify({ value: value ?? null }));
        } catch (err) {
            global.__twilight_rpc_reject(rpcId, fmtErr(err), String(err?.name || "Error"));
        }
    };

    internal.__invokeCommand = async function (rpcId, cmdId, argsJson) {
        try {
            const fn = internal.commands.get(cmdId);
            if (typeof fn !== "function") throw new Error("registered command not found: " + cmdId);
            const args = JSON.parse(argsJson || "[]");
            const ctrl = new AbortController();
            const out = await fn.apply(null, [...args, { signal: ctrl.signal }]);
            global.__twilight_rpc_resolve(rpcId, JSON.stringify({ value: out === undefined ? null : out }));
        } catch (err) {
            global.__twilight_rpc_reject(rpcId, fmtErr(err), String(err?.name || "Error"));
        }
    };

    internal.__invokeExperienceRequest = async function (rpcId, _unused, requestJson) {
        try {
            const handlers = Array.from(internal.experienceRequestHandlers);
            if (handlers.length === 0) throw new Error("no experience request handler registered");
            const req = JSON.parse(requestJson || "{}");
            const ctrl = new AbortController();
            let lastOut = null;
            for (const fn of handlers) {
                lastOut = await fn(req, { signal: ctrl.signal });
            }
            global.__twilight_rpc_resolve(rpcId, JSON.stringify({ value: lastOut === undefined ? null : lastOut }));
        } catch (err) {
            global.__twilight_rpc_reject(rpcId, fmtErr(err));
        }
    };

    internal.__invokeExperienceAction = async function (rpcId, expId, eventJson) {
        try {
            const fn = internal.experienceActionHandlers.get(expId) || internal.experienceActionHandlers.get("*");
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
                await internal.pluginExport.deactivate(internal.context);
            }
            global.__twilight_rpc_resolve(rpcId, JSON.stringify({ deactivated: true }));
        } catch (err) {
            global.__twilight_rpc_reject(rpcId, fmtErr(err));
        }
    };
})(globalThis);
"#;

#[cfg(test)]
mod library_registration_permissions {
    use super::*;
    #[tokio::test]
    async fn library_data_requires_the_manifest_grant_also_when_inferred() {
        let mut manifest:TwilightPluginManifest=serde_json::from_value(serde_json::json!({"id":"com.example.library","name":"Library","version":"1.0.0","main":"index.mjs","type":["provider"],"description":"test","engines":{"twilightEcho":">=0.20.0"},"author":"test","license":"MIT","apiVersion":4,"permissions":[]})).unwrap();
        let registrations=Arc::new(Mutex::new(PluginRuntimeRegistrations::default()));
        let metadata=r#"{"id":"harbor","name":"Harbor","methods":["fetchUserLibrary"]}"#;
        assert!(register_provider_metadata(&manifest,&registrations,metadata).await.unwrap_err().contains("network"));
        assert!(registrations.lock().await.providers.is_empty());
        manifest.permissions.push(TwilightPluginPermission::Network);
        assert!(register_provider_metadata(&manifest,&registrations,metadata).await.unwrap_err().contains("library:read"));
        assert!(registrations.lock().await.providers.is_empty());
        manifest.permissions.push(TwilightPluginPermission::LibraryRead);
        register_provider_metadata(&manifest,&registrations,metadata).await.unwrap();
        assert!(registrations.lock().await.providers["harbor"].capabilities.contains(&TwilightMediaProviderCapability::Library));
    }

    #[tokio::test]
    async fn qishui_and_qqmusic_auth_js_bridges_work_inside_quickjs() {
        use crate::proxy::{ProxyAwareHttpClient, ProxyConfig, ProxyMode};
        use crate::runtime::manager::{SandboxLaunchConfig, SandboxedPluginInstance};
        use crate::runtime::qishui::{QishuiQrBackend, QishuiQrCheckResult, QishuiQrLogin};
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::time::Duration;

        struct FakeQishuiQr {
            cleared: Arc<AtomicUsize>,
        }
        impl QishuiQrBackend for FakeQishuiQr {
            fn get_qr_login(
                &self,
                _root: PathBuf,
            ) -> std::pin::Pin<
                Box<dyn std::future::Future<Output = Result<QishuiQrLogin>> + Send + '_>,
            > {
                Box::pin(async {
                    Ok(QishuiQrLogin {
                        key: "qs-key-1".into(),
                        qr_content: Some("https://qishui.test/qr/qs-key-1".into()),
                        image_data_url: None,
                        expires_in_seconds: Some(90),
                    })
                })
            }
            fn check_qr_login(
                &self,
                _root: PathBuf,
                key: String,
            ) -> std::pin::Pin<
                Box<dyn std::future::Future<Output = Result<QishuiQrCheckResult>> + Send + '_>,
            > {
                Box::pin(async move {
                    Ok(QishuiQrCheckResult {
                        json: json!({ "status": "confirmed", "key": key }),
                        cookie: Some("sessionid=qs_cookie_from_qr".into()),
                    })
                })
            }
            fn clear(
                &self,
            ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + '_>>
            {
                let c = Arc::clone(&self.cleared);
                Box::pin(async move {
                    c.fetch_add(1, Ordering::AcqRel);
                    Ok(())
                })
            }
        }

        let tmp = tempfile::tempdir().unwrap();
        let http = ProxyAwareHttpClient::new(ProxyConfig {
            mode: ProxyMode::Off,
            ..Default::default()
        })
        .unwrap();

        // 1. Qishui plugin testing twilight.qishuiAuth.{getQrLogin, checkQrLogin, clear, getStatus, completeCookieLogin, logout}
        let qs_dir = tmp.path().join("qishui");
        fs::create_dir_all(&qs_dir).unwrap();
        fs::write(
            qs_dir.join("index.mjs"),
            r#"
export default {
  async activate(ctx) {
    await ctx.twilight.mediaProviders.register({
      id: "qishui-test",
      name: "Qishui Test",
      capabilities: ["login"],
      async checkLogin() {
        const auth = ctx.twilight.qishuiAuth;
        if (auth.getQrLogin === undefined && auth.checkQrLogin === undefined) {
          await auth.clear();
          return { passport: true, status: await auth.getStatus() };
        }
        const qr = await auth.getQrLogin();
        const checked = await auth.checkQrLogin(qr.key);
        const statusAfterQr = await ctx.twilight.qishuiAuth.getStatus();
        await ctx.twilight.qishuiAuth.clear();
        const completed = await ctx.twilight.qishuiAuth.completeCookieLogin("sessionid=manual_99", "Listener");
        const statusManual = await ctx.twilight.qishuiAuth.getStatus();
        await ctx.twilight.qishuiAuth.logout();
        const statusAfterLogout = await ctx.twilight.qishuiAuth.getStatus();
        return { qr, checked, statusAfterQr, completed, statusManual, statusAfterLogout };
      }
    });
  }
};
"#,
        )
        .unwrap();
        let qs_manifest: TwilightPluginManifest = serde_json::from_value(json!({
            "id": QISHUI_PLUGIN_ID,
            "name": "Qishui",
            "version": "0.4.6",
            "runtimeFiles": ["qishui-auth-v6.cjs","qishui-auth-v6"],
            "main": "index.mjs",
            "type": ["provider"],
            "description": "test",
            "engines": { "twilightEcho": ">=0.20.0" },
            "author": "test",
            "license": "MIT",
            "apiVersion": 4,
            "permissions": ["network"]
        }))
        .unwrap();
        let bridge = QishuiAuthBridge::new();
        let mut qs_config = SandboxLaunchConfig {
            manifest: qs_manifest,
            plugin_root: qs_dir,
            data_dir: tmp.path().join("qs-data"),
            settings_repo: PluginSettingsRepository::new(tmp.path().join("qs-settings")),
            http: http.clone(),
            ncm_gateway: None,
            official_ncm_login_available: false,
            qishui_auth: bridge.clone(),
            host_services: Arc::new(async_trait_shim::NoopHostServices),
            allow_loopback_http: true,
            memory_limit_bytes: 64 * 1024 * 1024,
            max_stack_size_bytes: 1024 * 1024,
            activation_timeout: Duration::from_secs(5),
            rpc_timeout: Duration::from_secs(5),
        };
        for version in ["0.4.6", "0.5.1"] {
            qs_config.manifest.version = version.into();
            let instance = SandboxedPluginInstance::start_and_activate(qs_config.clone())
                .await
                .unwrap();
            let out = instance
                .invoke_provider_method("qishui-test", "checkLogin", &[], None)
                .await
                .unwrap();
            assert_eq!(out["passport"], true, "Qishui {version}");
            assert_eq!(out["status"]["loggedIn"], false);
            instance.shutdown().await;
        }

        // An explicitly supplied backend can handle the same browser companion.
        let cleared = Arc::new(AtomicUsize::new(0));
        bridge
            .set_qr_backend(Some(Arc::new(FakeQishuiQr {
                cleared: Arc::clone(&cleared),
            })))
            .await;
        let qs_inst = SandboxedPluginInstance::start_and_activate(qs_config)
            .await
            .unwrap();
        let qs_out = qs_inst
            .invoke_provider_method("qishui-test", "checkLogin", &[], None)
            .await
            .unwrap();
        assert_eq!(qs_out["qr"]["key"], "qs-key-1");
        assert_eq!(qs_out["checked"]["cookie"], "sessionid=qs_cookie_from_qr");
        assert_eq!(qs_out["statusAfterQr"]["loggedIn"], true);
        assert_eq!(qs_out["statusManual"]["accountName"], "Listener");
        assert_eq!(qs_out["statusAfterLogout"]["loggedIn"], false);
        assert_eq!(cleared.load(Ordering::Acquire), 1);
        qs_inst.shutdown().await;

        // 2. QQ Music plugin testing twilight.qqmusicAuth.officialLogin + AbortSignal
        let qq_dir = tmp.path().join("qqmusic");
        fs::create_dir_all(&qq_dir).unwrap();
        fs::write(
            qq_dir.join("index.mjs"),
            r#"
export default {
  async activate(ctx) {
    await ctx.twilight.mediaProviders.register({
      id: "qqmusic-test",
      name: "QQMusic Test",
      capabilities: ["login"],
      async openOfficialLogin() {
        return await ctx.twilight.qqmusicAuth.officialLogin();
      },
      async checkLogin() {
        const ctrl = new AbortController();
        const p = ctx.twilight.qqmusicAuth.officialLogin({ signal: ctrl.signal });
        setTimeout(() => ctrl.abort(new Error("user cancelled")), 40);
        try {
          await p;
          return { cancelled: false };
        } catch (err) {
          return { cancelled: true, message: String(err) };
        }
      }
    });
  }
};
"#,
        )
        .unwrap();
        let qq_manifest: TwilightPluginManifest = serde_json::from_value(json!({
            "id": QQMUSIC_PLUGIN_ID,
            "name": "QQMusic",
            "version": "1.0.0",
            "main": "index.mjs",
            "type": ["provider"],
            "description": "test",
            "engines": { "twilightEcho": ">=0.20.0" },
            "author": "test",
            "license": "MIT",
            "apiVersion": 4,
            "permissions": ["network"]
        }))
        .unwrap();

        let call_n = Arc::new(AtomicUsize::new(0));
        let cancel_observed = Arc::new(AtomicBool::new(false));
        let call_n_cl = Arc::clone(&call_n);
        let cancel_obs_cl = Arc::clone(&cancel_observed);
        bridge.set_qqmusic_official_sign_in(Some(Arc::new(move |cancel| {
            let n = call_n_cl.fetch_add(1, Ordering::AcqRel);
            let obs = Arc::clone(&cancel_obs_cl);
            Box::pin(async move {
                if n == 0 {
                    Ok(json!({
                        "musicid": "555666",
                        "str_musicid": "555666",
                        "musickey": "qm_live_key",
                        "loginType": 1
                    })
                    .to_string())
                } else {
                    let _ = cancel.await;
                    obs.store(true, Ordering::Release);
                    Err("已取消 QQ 音乐官方登录".into())
                }
            })
        })));

        let qq_inst = SandboxedPluginInstance::start_and_activate(SandboxLaunchConfig {
            manifest: qq_manifest,
            plugin_root: qq_dir,
            data_dir: tmp.path().join("qq-data"),
            settings_repo: PluginSettingsRepository::new(tmp.path().join("qq-settings")),
            http,
            ncm_gateway: None,
            official_ncm_login_available: false,
            qishui_auth: bridge,
            host_services: Arc::new(async_trait_shim::NoopHostServices),
            allow_loopback_http: true,
            memory_limit_bytes: 64 * 1024 * 1024,
            max_stack_size_bytes: 1024 * 1024,
            activation_timeout: Duration::from_secs(5),
            rpc_timeout: Duration::from_secs(5),
        })
        .await
        .unwrap();

        let cred = qq_inst
            .invoke_provider_method("qqmusic-test", "openOfficialLogin", &[], None)
            .await
            .unwrap();
        assert_eq!(cred["musicid"], "555666");
        assert_eq!(cred["musickey"], "qm_live_key");
        assert_eq!(cred["loginType"], 1);

        let abort_res = qq_inst
            .invoke_provider_method("qqmusic-test", "checkLogin", &[], None)
            .await
            .unwrap();
        assert_eq!(abort_res["cancelled"], true);
        assert!(cancel_observed.load(Ordering::Acquire));
        qq_inst.shutdown().await;
    }
}
