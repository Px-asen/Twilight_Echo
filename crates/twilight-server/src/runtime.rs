//! Headless Server runtime managing profile lock, native `tae` audio/DSP stack,
//! `twilight-bridge` Remote HTTP/TLS server, plugin/DSP management RPCs, and lifecycle shutdown.

use std::collections::HashMap;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use tae::{DspOrchestrator, Engine, Vst3CatalogService};
use twilight_bridge::{
    BridgeAudioFormat, BridgeReceiverServer, BridgeWireFormat, NativeReceiverSink,
    RemoteHttpServer, RemoteHttpServerConfig, RemoteServerMode, RemoteTlsIdentity,
    generate_bridge_token,
};
use twilight_core::SettingsStore;
use twilight_plugins::{PluginDescriptor, extract_tep_package};
use uuid::Uuid;

use crate::error::{ServerError, ServerResult};
use crate::profile::{ServerProfile, ServerProfileLock, lock_server_profile, read_server_profile};

/// Startup options for [`ServerRuntime`].
#[derive(Debug, Clone)]
pub struct ServerRuntimeOptions {
    pub root: PathBuf,
    pub bridge_only: bool,
    pub remote_port: u16,
    pub bridge_port: u16,
    pub initial_pin: Option<String>,
    pub enable_remote: bool,
    pub enable_bridge_receiver: bool,
}

impl ServerRuntimeOptions {
    /// Creates standard headless daemon options for profile `root`.
    #[must_use]
    pub fn for_profile(root: PathBuf, bridge_only: bool) -> Self {
        Self {
            root,
            bridge_only,
            remote_port: 0,
            bridge_port: 0,
            initial_pin: None,
            enable_remote: true,
            enable_bridge_receiver: false,
        }
    }
}

/// Core JSON-RPC request envelope (`src/shared/coreProtocol.ts` & `entry.ts`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreRequestEnvelope {
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub payload: serde_json::Value,
    #[serde(default)]
    pub epoch: String,
    #[serde(default)]
    pub request_id: String,
}

/// Observable server health snapshot returned by `status` / `health` admin commands.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerHealthStatus {
    pub phase: String,
    pub ready: bool,
    pub epoch: String,
    pub profile_id: String,
    pub bridge_only: bool,
    pub remote_port: Option<u16>,
    pub bridge_port: Option<u16>,
    pub remote_enabled: bool,
    pub audio_engine_version: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DspAssetRecord {
    id: String,
    kind: String,
    file_name: String,
    path: PathBuf,
    byte_size: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DspAssetCatalog {
    revision: u64,
    assets: Vec<DspAssetRecord>,
}

#[derive(Debug)]
struct UploadSession {
    kind: String,
    file_name: String,
    byte_size: u64,
    buf: Vec<u8>,
}

#[derive(Debug)]
struct ExportSession {
    bytes: Vec<u8>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ServerPluginCatalog {
    plugins: Vec<PluginDescriptor>,
}

/// Live headless runtime coordinating native `tae` engine, Remote HTTP/TLS server,
/// DSP library / uploads, plugin staging, and clean profile lock shutdown.
pub struct ServerRuntime {
    root: PathBuf,
    profile: ServerProfile,
    epoch: String,
    bridge_only: bool,
    phase: RwLock<String>,
    last_error: RwLock<Option<String>>,
    _lock: Mutex<Option<ServerProfileLock>>,
    db: twilight_db::TwilightDb,
    _win32_cfg: twilight_win32::Win32IntegrationConfig,
    _engine: Engine,
    vst3_catalog: Arc<Vst3CatalogService>,
    _dsp: Arc<DspOrchestrator>,
    _settings: SettingsStore,
    remote_enabled: AtomicBool,
    remote_server: tokio::sync::Mutex<Option<RemoteHttpServer>>,
    remote_port: Option<u16>,
    bridge_server: tokio::sync::Mutex<Option<BridgeReceiverServer>>,
    bridge_port: Option<u16>,
    dsp_catalog: Mutex<DspAssetCatalog>,
    dsp_uploads: Mutex<HashMap<String, UploadSession>>,
    dsp_exports: Mutex<HashMap<String, ExportSession>>,
    plugin_catalog: Mutex<ServerPluginCatalog>,
    plugin_uploads: Mutex<HashMap<String, UploadSession>>,
    plugin_previews: Mutex<HashMap<String, (String, PathBuf, PluginDescriptor)>>,
    next_seq: AtomicU64,
}

impl ServerRuntime {
    /// Initializes SQLite, native `tae::Engine`, DSP orchestrator, optional Remote TLS server,
    /// and acquires `<data>/server.lock`.
    pub async fn start(opts: ServerRuntimeOptions) -> ServerResult<Arc<Self>> {
        let profile = read_server_profile(&opts.root)?;
        let lock = lock_server_profile(&opts.root)?;

        // Ensure SQLite music database exists & passes quick schema initialization.
        let sqlite_path = opts.root.join("music-library.sqlite");
        let db = twilight_db::TwilightDb::open(&sqlite_path)
            .map_err(|e| ServerError::Runtime(format!("failed opening server sqlite: {e}")))?;

        let settings = SettingsStore::load_or_default(
            opts.root.join("settings.json"),
            opts.root.join("music-cache"),
        )?;
        let win32_cfg = twilight_win32::Win32IntegrationConfig {
            smtc_enabled: false,
            global_shortcuts_enabled: false,
            prevent_display_sleep_while_playing: true,
        };
        let engine = Engine::new()?;
        let vst3_catalog = Arc::new(Vst3CatalogService::new(Vec::new()));
        if !profile.vst3_roots.is_empty() {
            vst3_catalog.set_allowed_roots(profile.vst3_roots.clone());
        }
        let dsp = Arc::new(DspOrchestrator::new(
            engine.clone(),
            Arc::clone(&vst3_catalog),
        ));

        let dsp_catalog = load_dsp_catalog(&opts.root.join("dsp-assets").join("catalog.json"));
        let plugin_catalog = load_plugin_catalog(&opts.root.join("plugins").join("state.json"));

        let mut remote_server = None;
        let mut remote_port = None;
        if opts.enable_remote {
            let tls_id = RemoteTlsIdentity::load_or_generate(
                &opts.root.join("remote-tls.json"),
                "Twilight Echo Server",
            )?;
            let srv = RemoteHttpServer::start(RemoteHttpServerConfig {
                bind_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), opts.remote_port),
                server_name: "Twilight Echo Server".into(),
                mode: if opts.bridge_only {
                    RemoteServerMode::MediaOnly
                } else {
                    RemoteServerMode::Full
                },
                tls: Some(tls_id),
                trust_store_path: Some(opts.root.join("trusted-devices.json")),
                static_root: None,
                initial_pin: opts.initial_pin,
            })
            .await?;
            remote_port = Some(srv.local_addr().port());
            remote_server = Some(srv);
        }

        let mut bridge_server = None;
        let mut bridge_port = None;
        if opts.enable_bridge_receiver {
            let tls_id = RemoteTlsIdentity::load_or_generate(
                &opts.root.join("bridge-tls.json"),
                "Twilight Bridge Host",
            )?;
            let token = generate_bridge_token()?;
            let default_fmt = BridgeAudioFormat::new(48_000, 2, BridgeWireFormat::Float32Le, 0)?;
            let sink = Arc::new(NativeReceiverSink::new(
                "wasapi",
                "default",
                default_fmt,
                8192,
            ));
            let br = BridgeReceiverServer::start(
                SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), opts.bridge_port),
                tls_id,
                "Twilight Server Bridge",
                token,
                sink,
            )
            .await?;
            bridge_port = Some(br.local_addr().port());
            bridge_server = Some(br);
        }

        let rt = Arc::new(Self {
            root: opts.root,
            profile,
            epoch: Uuid::new_v4().to_string(),
            bridge_only: opts.bridge_only,
            phase: RwLock::new("ready".into()),
            last_error: RwLock::new(None),
            _lock: Mutex::new(Some(lock)),
            db,
            _win32_cfg: win32_cfg,
            _engine: engine,
            vst3_catalog,
            _dsp: dsp,
            _settings: settings,
            remote_enabled: AtomicBool::new(!opts.bridge_only && remote_server.is_some()),
            remote_server: tokio::sync::Mutex::new(remote_server),
            remote_port,
            bridge_server: tokio::sync::Mutex::new(bridge_server),
            bridge_port,
            dsp_catalog: Mutex::new(dsp_catalog),
            dsp_uploads: Mutex::new(HashMap::new()),
            dsp_exports: Mutex::new(HashMap::new()),
            plugin_catalog: Mutex::new(plugin_catalog),
            plugin_uploads: Mutex::new(HashMap::new()),
            plugin_previews: Mutex::new(HashMap::new()),
            next_seq: AtomicU64::new(1),
        });

        // Wire remote Core RPC requests straight into `ServerRuntime::handle_rpc`.
        if let Some(srv) = rt.remote_server.lock().await.as_ref() {
            let weak = Arc::downgrade(&rt);
            srv.set_core_rpc_handler(Arc::new(move |env, _principal, _enc| {
                let weak_c = weak.clone();
                Box::pin(async move {
                    let Some(strong) = weak_c.upgrade() else {
                        return Ok(serde_json::json!({ "error": "server_stopping" }));
                    };
                    let req: CoreRequestEnvelope =
                        serde_json::from_value(env).unwrap_or_else(|_| CoreRequestEnvelope {
                            kind: "query".into(),
                            name: "state.snapshot".into(),
                            payload: serde_json::Value::Null,
                            epoch: strong.epoch.clone(),
                            request_id: String::new(),
                        });
                    strong
                        .handle_rpc(&req)
                        .await
                        .map_err(|e| twilight_bridge::BridgeError::Protocol(e.to_string()))
                })
            }));
        }

        Ok(rt)
    }

    /// Returns current server health status (`status` / `health`).
    #[must_use]
    pub fn health(&self) -> ServerHealthStatus {
        let phase = self.phase.read().clone();
        ServerHealthStatus {
            ready: phase == "ready",
            phase,
            epoch: self.epoch.clone(),
            profile_id: self.profile.id.clone(),
            bridge_only: self.bridge_only,
            remote_port: self.remote_port,
            bridge_port: self.bridge_port,
            remote_enabled: self.remote_enabled.load(Ordering::Acquire),
            audio_engine_version: tae::engine_version().to_string(),
            error: self.last_error.read().clone(),
        }
    }

    #[must_use]
    pub fn epoch(&self) -> &str {
        &self.epoch
    }

    #[must_use]
    pub fn remote_port(&self) -> Option<u16> {
        self.remote_port
    }

    /// Handles an authenticated Core RPC request from either Named-Pipe admin CLI or TLS Remote.
    pub async fn handle_rpc(&self, req: &CoreRequestEnvelope) -> ServerResult<serde_json::Value> {
        if !req.epoch.is_empty() && req.epoch != self.epoch {
            return Err(ServerError::InvalidArgument(format!(
                "stale server epoch '{}' (expected '{}')",
                req.epoch, self.epoch
            )));
        }

        match req.name.as_str() {
            "state.snapshot" => Ok(serde_json::json!({
                "phase": self.phase.read().clone(),
                "epoch": self.epoch,
                "migrationRequired": false,
                "bridgeOnly": self.bridge_only
            })),
            "remote.status" => Ok(self.remote_status_json().await),
            "remote.setEnabled" => {
                let enabled = req
                    .payload
                    .get("enabled")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false);
                if let Some(srv) = self.remote_server.lock().await.as_ref() {
                    srv.apply_mode(if enabled {
                        RemoteServerMode::Full
                    } else {
                        RemoteServerMode::MediaOnly
                    });
                    self.remote_enabled.store(enabled, Ordering::Release);
                }
                Ok(self.remote_status_json().await)
            }
            "remote.decidePairing" => {
                let id = req
                    .payload
                    .get("requestId")
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing requestId".into()))?;
                let allow = req
                    .payload
                    .get("allow")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false);
                let ok = self
                    .remote_server
                    .lock()
                    .await
                    .as_ref()
                    .is_some_and(|srv| srv.decide_pairing(id, allow));
                if !ok {
                    return Err(ServerError::NotFound("pair_request_expired".into()));
                }
                Ok(self.remote_status_json().await)
            }
            "zones.dsp.library" => Ok(self.query_dsp_library(&req.payload)),
            "zones.dsp.parameters" => Ok(serde_json::json!({
                "parameters": [],
                "total": 0
            })),
            "zones.dsp.upload.begin" => self.dsp_upload_begin(&req.payload),
            "zones.dsp.upload.chunk" => self.dsp_upload_chunk(&req.payload),
            "zones.dsp.upload.commit" => self.dsp_upload_commit(&req.payload),
            "zones.dsp.upload.cancel" => {
                if let Some(id) = req
                    .payload
                    .get("uploadId")
                    .and_then(serde_json::Value::as_str)
                {
                    self.dsp_uploads.lock().remove(id);
                }
                Ok(serde_json::json!({ "cancelled": true }))
            }
            "zones.dsp.library.edit" => self.dsp_library_edit(&req.payload),
            "zones.dsp.profile.preview" => self.dsp_profile_preview(&req.payload),
            "zones.dsp.profile.import" => self.dsp_profile_import(&req.payload),
            "zones.dsp.profile.export" => self.dsp_profile_export(&req.payload),
            "zones.dsp.profile.chunk" => self.dsp_profile_chunk(&req.payload),
            "zones.dsp.profile.release" => {
                if let Some(id) = req
                    .payload
                    .get("downloadId")
                    .and_then(serde_json::Value::as_str)
                {
                    self.dsp_exports.lock().remove(id);
                }
                Ok(serde_json::json!({ "released": true }))
            }
            "plugins.management.list" => Ok(self.list_plugins(&req.payload)),
            "plugins.management.upload.begin" => self.plugin_upload_begin(&req.payload),
            "plugins.management.upload.chunk" => self.plugin_upload_chunk(&req.payload),
            "plugins.management.upload.cancel" => {
                if let Some(id) = req
                    .payload
                    .get("uploadId")
                    .and_then(serde_json::Value::as_str)
                {
                    self.plugin_uploads.lock().remove(id);
                }
                Ok(serde_json::json!({ "cancelled": true }))
            }
            "plugins.management.preview" => self.plugin_preview(&req.payload),
            "plugins.management.install" => self.plugin_install(&req.payload),
            "plugins.management.cancel" => {
                if let Some(id) = req
                    .payload
                    .get("previewId")
                    .and_then(serde_json::Value::as_str)
                {
                    self.plugin_previews.lock().remove(id);
                }
                Ok(serde_json::json!({ "cancelled": true }))
            }
            "plugins.management.edit" => self.plugin_edit(&req.payload),
            "credentials.protect" => {
                let scope = req
                    .payload
                    .get("scope")
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| {
                        ServerError::InvalidArgument("missing credential scope".into())
                    })?;
                let val = req
                    .payload
                    .get("value")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                let env = crate::credentials::protect_server_secret(&self.root, scope, &val)?;
                serde_json::to_value(env).map_err(ServerError::from)
            }
            "credentials.unprotect" => {
                let scope = req
                    .payload
                    .get("scope")
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| {
                        ServerError::InvalidArgument("missing credential scope".into())
                    })?;
                let raw_env = req.payload.get("value").cloned().ok_or_else(|| {
                    ServerError::InvalidArgument("missing credential value".into())
                })?;
                let env: crate::credentials::ServerCredentialEnvelope =
                    serde_json::from_value(raw_env)?;
                crate::credentials::unprotect_server_secret(&self.root, scope, &env)
            }
            other => Err(ServerError::NotFound(format!(
                "unknown RPC method: {other}"
            ))),
        }
    }

    async fn remote_status_json(&self) -> serde_json::Value {
        let guard = self.remote_server.lock().await;
        if let Some(srv) = guard.as_ref() {
            let pairing = srv.pairing();
            serde_json::json!({
                "enabled": self.remote_enabled.load(Ordering::Acquire),
                "running": true,
                "serverId": srv.server_id(),
                "port": srv.local_addr().port(),
                "pin": srv.pin(),
                "pairingRequests": pairing.pending_requests(),
                "trustedDevices": pairing.trusted_devices(),
                "tlsFingerprint": srv.tls_fingerprint()
            })
        } else {
            serde_json::json!({
                "enabled": false,
                "running": false,
                "port": null,
                "pairingRequests": [],
                "trustedDevices": []
            })
        }
    }

    fn query_dsp_library(&self, payload: &serde_json::Value) -> serde_json::Value {
        let cat = self.dsp_catalog.lock();
        let asset_offset = payload
            .get("assetOffset")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as usize;
        let assets: Vec<_> = cat
            .assets
            .iter()
            .skip(asset_offset)
            .take(50)
            .cloned()
            .collect();
        serde_json::json!({
            "revision": cat.revision,
            "assets": assets,
            "totalAssets": cat.assets.len(),
            "vst3Plugins": Vec::<serde_json::Value>::new(),
            "totalPlugins": 0
        })
    }

    fn dsp_upload_begin(&self, payload: &serde_json::Value) -> ServerResult<serde_json::Value> {
        let kind = payload
            .get("kind")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("impulseResponse")
            .to_string();
        let file_name = payload
            .get("fileName")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing fileName".into()))?
            .to_string();
        let byte_size = payload
            .get("byteSize")
            .and_then(serde_json::Value::as_u64)
            .filter(|&s| s > 0 && s <= 64 * 1024 * 1024)
            .ok_or_else(|| ServerError::InvalidArgument("invalid DSP byteSize".into()))?;
        let upload_id = format!("dsp-up-{}", self.next_seq.fetch_add(1, Ordering::Relaxed));
        self.dsp_uploads.lock().insert(
            upload_id.clone(),
            UploadSession {
                kind,
                file_name,
                byte_size,
                buf: Vec::new(),
            },
        );
        Ok(serde_json::json!({
            "uploadId": upload_id,
            "chunkBytes": 256 * 1024
        }))
    }

    fn dsp_upload_chunk(&self, payload: &serde_json::Value) -> ServerResult<serde_json::Value> {
        let upload_id = payload
            .get("uploadId")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing uploadId".into()))?;
        let data_b64 = payload
            .get("data")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing base64 chunk".into()))?;
        let decoded = decode_base64_bytes(data_b64)?;
        let mut uploads = self.dsp_uploads.lock();
        let sess = uploads
            .get_mut(upload_id)
            .ok_or_else(|| ServerError::NotFound("unknown uploadId".into()))?;
        if sess.buf.len() as u64 + decoded.len() as u64 > sess.byte_size {
            return Err(ServerError::InvalidArgument(
                "upload chunk exceeds declared byteSize".into(),
            ));
        }
        sess.buf.extend_from_slice(&decoded);
        Ok(serde_json::json!({ "offset": sess.buf.len() }))
    }

    fn dsp_upload_commit(&self, payload: &serde_json::Value) -> ServerResult<serde_json::Value> {
        let upload_id = payload
            .get("uploadId")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing uploadId".into()))?;
        let sess = self
            .dsp_uploads
            .lock()
            .remove(upload_id)
            .ok_or_else(|| ServerError::NotFound("unknown uploadId".into()))?;
        if sess.buf.len() as u64 != sess.byte_size {
            return Err(ServerError::InvalidArgument("incomplete DSP upload".into()));
        }
        let assets_dir = self.root.join("dsp-assets");
        fs::create_dir_all(&assets_dir)?;
        let id = format!("asset-{}", Uuid::new_v4());
        let safe_name = Path::new(&sess.file_name)
            .file_name()
            .unwrap_or_else(|| std::ffi::OsStr::new("asset.bin"))
            .to_string_lossy()
            .into_owned();
        let dest = assets_dir.join(format!("{id}-{safe_name}"));
        fs::write(&dest, &sess.buf)?;

        let mut cat = self.dsp_catalog.lock();
        cat.revision += 1;
        cat.assets.push(DspAssetRecord {
            id: id.clone(),
            kind: sess.kind,
            file_name: safe_name,
            path: dest,
            byte_size: sess.byte_size,
        });
        save_json_atomic(&assets_dir.join("catalog.json"), &*cat)?;
        Ok(serde_json::json!({ "id": id, "revision": cat.revision }))
    }

    fn dsp_library_edit(&self, payload: &serde_json::Value) -> ServerResult<serde_json::Value> {
        let kind = payload
            .pointer("/edit/kind")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let mut cat = self.dsp_catalog.lock();
        match kind {
            "removeAsset" => {
                let id = payload
                    .pointer("/edit/id")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                if let Some(pos) = cat.assets.iter().position(|a| a.id == id) {
                    let removed = cat.assets.remove(pos);
                    let _ = fs::remove_file(removed.path);
                    cat.revision += 1;
                }
            }
            "scan" => {
                let _ = &self.vst3_catalog;
                cat.revision += 1;
            }
            _ => {
                cat.revision += 1;
            }
        }
        let assets_dir = self.root.join("dsp-assets");
        fs::create_dir_all(&assets_dir)?;
        save_json_atomic(&assets_dir.join("catalog.json"), &*cat)?;
        Ok(serde_json::json!({ "revision": cat.revision }))
    }

    fn dsp_profile_preview(&self, payload: &serde_json::Value) -> ServerResult<serde_json::Value> {
        let upload_id = payload
            .get("uploadId")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing uploadId".into()))?;
        let exists = self.dsp_uploads.lock().contains_key(upload_id);
        if !exists {
            return Err(ServerError::NotFound("unknown DSP profile upload".into()));
        }
        let rev = self.dsp_catalog.lock().revision;
        Ok(serde_json::json!({
            "previewId": format!("prev-{upload_id}"),
            "revision": rev,
            "issues": []
        }))
    }

    fn dsp_profile_import(&self, payload: &serde_json::Value) -> ServerResult<serde_json::Value> {
        self.dsp_upload_commit(payload)
    }

    fn dsp_profile_export(&self, _payload: &serde_json::Value) -> ServerResult<serde_json::Value> {
        let bytes = serde_json::to_vec_pretty(&*self.dsp_catalog.lock())?;
        let download_id = format!("dl-{}", self.next_seq.fetch_add(1, Ordering::Relaxed));
        let len = bytes.len();
        self.dsp_exports
            .lock()
            .insert(download_id.clone(), ExportSession { bytes });
        Ok(serde_json::json!({
            "downloadId": download_id,
            "byteSize": len
        }))
    }

    fn dsp_profile_chunk(&self, payload: &serde_json::Value) -> ServerResult<serde_json::Value> {
        let download_id = payload
            .get("downloadId")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing downloadId".into()))?;
        let offset = payload
            .get("offset")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as usize;
        let exports = self.dsp_exports.lock();
        let sess = exports
            .get(download_id)
            .ok_or_else(|| ServerError::NotFound("unknown downloadId".into()))?;
        let end = (offset + 64 * 1024).min(sess.bytes.len());
        let data = encode_base64_bytes(&sess.bytes[offset..end]);
        Ok(serde_json::json!({
            "offset": offset,
            "nextOffset": end,
            "data": data
        }))
    }

    fn list_plugins(&self, payload: &serde_json::Value) -> serde_json::Value {
        let cat = self.plugin_catalog.lock();
        let offset = payload
            .get("offset")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as usize;
        let items: Vec<_> = cat
            .plugins
            .iter()
            .skip(offset)
            .take(50)
            .map(|p| {
                serde_json::json!({
                    "id": p.id,
                    "name": p.name,
                    "version": p.version,
                    "enabled": p.enabled,
                    "token": p.id
                })
            })
            .collect();
        serde_json::json!({
            "items": items,
            "total": cat.plugins.len()
        })
    }

    fn plugin_upload_begin(&self, payload: &serde_json::Value) -> ServerResult<serde_json::Value> {
        let file_name = payload
            .get("fileName")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing fileName".into()))?
            .to_string();
        let byte_size = payload
            .get("byteSize")
            .and_then(serde_json::Value::as_u64)
            .filter(|&s| s > 0 && s <= 50 * 1024 * 1024)
            .ok_or_else(|| ServerError::InvalidArgument("invalid .tep byteSize".into()))?;
        let upload_id = format!("plg-up-{}", self.next_seq.fetch_add(1, Ordering::Relaxed));
        self.plugin_uploads.lock().insert(
            upload_id.clone(),
            UploadSession {
                kind: "tep".into(),
                file_name,
                byte_size,
                buf: Vec::new(),
            },
        );
        Ok(serde_json::json!({
            "uploadId": upload_id,
            "chunkBytes": 256 * 1024
        }))
    }

    fn plugin_upload_chunk(&self, payload: &serde_json::Value) -> ServerResult<serde_json::Value> {
        let upload_id = payload
            .get("uploadId")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing uploadId".into()))?;
        let data_b64 = payload
            .get("data")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing chunk".into()))?;
        let decoded = decode_base64_bytes(data_b64)?;
        let mut uploads = self.plugin_uploads.lock();
        let sess = uploads
            .get_mut(upload_id)
            .ok_or_else(|| ServerError::NotFound("unknown plugin uploadId".into()))?;
        sess.buf.extend_from_slice(&decoded);
        Ok(serde_json::json!({ "offset": sess.buf.len() }))
    }

    fn plugin_preview(&self, payload: &serde_json::Value) -> ServerResult<serde_json::Value> {
        let upload_id = payload
            .get("uploadId")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing uploadId".into()))?;
        let sess = self
            .plugin_uploads
            .lock()
            .remove(upload_id)
            .ok_or_else(|| ServerError::NotFound("unknown plugin uploadId".into()))?;

        let stage_dir = self.root.join("plugins").join("staging").join(upload_id);
        fs::create_dir_all(&stage_dir)?;
        let tep_path = stage_dir.join(&sess.file_name);
        fs::write(&tep_path, &sess.buf)?;

        let extract_dir = stage_dir.join("extracted");
        let extracted = extract_tep_package(&tep_path, &extract_dir)?;
        let desc = PluginDescriptor {
            id: extracted.manifest.id.clone(),
            name: extracted.manifest.name,
            version: extracted.manifest.version,
            enabled: false,
        };
        let preview_id = format!("plg-prev-{}", Uuid::new_v4());
        self.plugin_previews.lock().insert(
            preview_id.clone(),
            (extracted.manifest.id.clone(), extract_dir, desc.clone()),
        );
        Ok(serde_json::json!({
            "previewId": preview_id,
            "plugin": desc,
            "issues": []
        }))
    }

    fn plugin_install(&self, payload: &serde_json::Value) -> ServerResult<serde_json::Value> {
        let preview_id = payload
            .get("previewId")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing previewId".into()))?;
        let (id, extract_dir, mut desc) = self
            .plugin_previews
            .lock()
            .remove(preview_id)
            .ok_or_else(|| ServerError::NotFound("unknown previewId".into()))?;
        desc.enabled = true;

        let installed_dir = self.root.join("plugins").join("installed").join(&id);
        if installed_dir.exists() {
            fs::remove_dir_all(&installed_dir)?;
        }
        if let Some(p) = installed_dir.parent() {
            fs::create_dir_all(p)?;
        }
        fs::rename(extract_dir, installed_dir)?;

        let mut cat = self.plugin_catalog.lock();
        cat.plugins.retain(|p| p.id != id);
        cat.plugins.push(desc.clone());
        save_json_atomic(&self.root.join("plugins").join("state.json"), &*cat)?;
        Ok(serde_json::json!({ "installed": desc }))
    }

    fn plugin_edit(&self, payload: &serde_json::Value) -> ServerResult<serde_json::Value> {
        let id = payload
            .get("id")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing plugin id".into()))?;
        let action = payload
            .get("action")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing plugin action".into()))?;
        let remove_data = payload
            .get("removeData")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);

        let mut cat = self.plugin_catalog.lock();
        match action {
            "enable" | "disable" => {
                let p = cat
                    .plugins
                    .iter_mut()
                    .find(|p| p.id == id)
                    .ok_or_else(|| ServerError::NotFound("plugin not found".into()))?;
                p.enabled = action == "enable";
            }
            "uninstall" => {
                cat.plugins.retain(|p| p.id != id);
                let dir = self.root.join("plugins").join("installed").join(id);
                if dir.exists() {
                    let _ = fs::remove_dir_all(dir);
                }
                if remove_data {
                    let data_dir = self.root.join("plugins").join("data").join(id);
                    if data_dir.exists() {
                        let _ = fs::remove_dir_all(data_dir);
                    }
                }
            }
            other => {
                return Err(ServerError::InvalidArgument(format!(
                    "unknown plugin action: {other}"
                )));
            }
        }
        save_json_atomic(&self.root.join("plugins").join("state.json"), &*cat)?;
        Ok(serde_json::json!({ "ok": true, "id": id, "action": action }))
    }

    /// Gracefully stops Bridge/Remote HTTP servers and releases `<data>/server.lock`.
    pub async fn stop(&self, _force: bool) -> ServerResult<()> {
        *self.phase.write() = "stopping".into();
        if let Some(mut srv) = self.remote_server.lock().await.take() {
            srv.shutdown().await;
        }
        if let Some(mut br) = self.bridge_server.lock().await.take() {
            br.shutdown().await;
        }
        let _ = self
            .db
            .checkpoint_wal(twilight_db::CheckpointMode::Truncate);
        *self.phase.write() = "stopped".into();
        drop(self._lock.lock().take());
        Ok(())
    }
}

fn load_dsp_catalog(path: &Path) -> DspAssetCatalog {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn load_plugin_catalog(path: &Path) -> ServerPluginCatalog {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_json_atomic<T: Serialize>(path: &Path, val: &T) -> ServerResult<()> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p)?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(val)?)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

fn encode_base64_bytes(bytes: &[u8]) -> String {
    crate::credentials::encode_b64(bytes)
}

fn decode_base64_bytes(input: &str) -> ServerResult<Vec<u8>> {
    crate::credentials::decode_b64(input)
}
