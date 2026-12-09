//! Headless Server runtime backed by real [`TwilightRuntime`] / [`AppCore`],
//! native `tae` DSP/VST3 orchestrator, `twilight-bridge` Remote HTTP/TLS server
//! (with static web app, command, browse, and Core RPC handlers), real `PluginManager`
//! headless policy, and clean graceful/`--force` lifecycle shutdown.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tae::Engine;
use twilight_bridge::{
    BridgeAudioFormat, BridgeReceiverServer, BridgeWireFormat, NativeReceiverSink,
    PlayerRemoteCommand, RemoteBrowseRequest, RemoteBrowseView,
    RemoteHttpServerConfig, RemoteServerMode, RemoteTlsIdentity, generate_bridge_token,
};
use twilight_core::hub::{
    ZoneDspPatch, ZoneHandoffRequest, ZoneTransportCommand, build_remote_urls,
    resolve_default_remote_static_root,
};
use twilight_core::hub::hub_zones::{
    GroupAutoMixMode, LOCAL_ZONE_ID, SyncGroupCreateMember, SyncGroupCreateRequest,
};
use twilight_core::{
    ActiveAudioZone, AppCorePaths, AppSettings, PlaybackOrderMode, PlaybackTransportState,
    ScanMode, SettingsStore, TwilightRuntime, TwilightRuntimeConfig, UnifiedSearchOptions,
};
use twilight_db::library::{
    LibraryPagedReader, LibraryQuery, SortDirection, get_track_by_id, query_window_snapshot,
};
use twilight_db::personal::{get_playlist_items, list_playlists};
use twilight_db::queue::{QueueEntryView, read_queue_page};
use uuid::Uuid;

use crate::dsp::DspServerManager;
use crate::error::{ServerError, ServerResult};
use crate::plugins::ServerPluginManager;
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
    pub remote_static_root: Option<PathBuf>,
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
            remote_static_root: None,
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
    pub payload: Value,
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

/// Resolves the `resources/remote` static web asset directory for `twilight-server.exe`.
#[must_use]
pub fn resolve_server_remote_static_root() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("resources").join("remote"));
        if let Some(parent) = dir.parent() {
            candidates.push(parent.join("resources").join("remote"));
            if let Some(grand) = parent.parent() {
                candidates.push(grand.join("resources").join("remote"));
            }
        }
    }
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/remote"));
    candidates.push(PathBuf::from("resources/remote"));
    candidates
        .into_iter()
        .find(|dir| dir.join("index.html").is_file())
        .or_else(resolve_default_remote_static_root)
}

/// Live headless runtime coordinating [`TwilightRuntime`] / [`AppCore`], native `tae` DSP/VST3,
/// Remote HTTP/TLS server, real `PluginManager`, and clean profile lock shutdown.
pub struct ServerRuntime {
    root: PathBuf,
    profile: ServerProfile,
    epoch: String,
    bridge_only: bool,
    phase: RwLock<String>,
    last_error: RwLock<Option<String>>,
    _lock: Mutex<Option<ServerProfileLock>>,
    core_rt: Arc<TwilightRuntime>,
    _win32_cfg: twilight_win32::Win32IntegrationConfig,
    dsp_mgr: Arc<DspServerManager>,
    plugin_mgr: Arc<ServerPluginManager>,
    remote_enabled: AtomicBool,
    pump: Mutex<Option<tokio::task::JoinHandle<()>>>,
    remote_port: Option<u16>,
    bridge_server: tokio::sync::Mutex<Option<BridgeReceiverServer>>,
    bridge_port: Option<u16>,
    bridge_selection_selected: AtomicBool,
}

impl ServerRuntime {
    /// Initializes headless `TwilightRuntime` (`AppCore` + SQLite + `PluginManager` + Zones),
    /// native `tae::Engine` + `DspOrchestrator`, Remote HTTP/TLS server (with full static web app,
    /// command, browse, and Core RPC handlers), and acquires `<data>/server.lock`.
    pub async fn start(opts: ServerRuntimeOptions) -> ServerResult<Arc<Self>> {
        let profile = read_server_profile(&opts.root)?;
        let lock = lock_server_profile(&opts.root)?;

        // Seed silent default settings when booting a fresh headless profile so speaker audio
        // is never emitted unexpectedly.
        let settings_path = opts.root.join("settings.json");
        let cache_dir = opts.root.join("music-cache");
        if !settings_path.exists() {
            let store = SettingsStore::load_or_default(&settings_path, &cache_dir)?;
            let roots: Vec<String> = profile
                .library_roots
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            let _ = store.update(|s| {
                s.software_volume = 0.0;
                s.audio_device_profiles.volume_ceiling = 1.0;
                s.library_folders = roots;
                s.watch_library = false;
                s.smtc_enabled = false;
                s.discord_rpc_enabled = false;
                s.global_shortcuts = false;
                s.remote_control_enabled = false;
                s.remote_control_native_opt_in = false;
                s.music_identification.setup = Some("declined".into());
            });
        }

        let app_paths = AppCorePaths {
            data_dir: opts.root.clone(),
            cache_dir: cache_dir.clone(),
            cover_cache_dir: cache_dir.join("cover-cache"),
            db_path: opts.root.join("music-library.sqlite"),
            settings_path,
            playback_session_path: opts.root.join("playback-session.json"),
            queue_workspace_path: opts.root.join("queue-workspace.json"),
            lyrics_management_path: opts.root.join("lyrics-management.json"),
            legacy_userdata_dir: None,
        };

        let static_root = opts
            .remote_static_root
            .clone()
            .or_else(resolve_server_remote_static_root);

        // Attach the sole native stack to Core using a runtime-only memory output.
        let mut rt_cfg = TwilightRuntimeConfig::new(app_paths, None);
        rt_cfg.legacy_sync_on_boot = false;
        rt_cfg.auto_activate_bundled_providers = true;
        rt_cfg.headless = true;
        rt_cfg.remote_plugin_management = profile.remote_plugin_management;
        rt_cfg.official_ncm_login_available = false;
        rt_cfg.official_sign_in = None;
        rt_cfg.plugins_dir = Some(opts.root.join("plugins"));
        rt_cfg.plugin_data_root = Some(opts.root.join("plugin-data"));
        rt_cfg.sync_groups_catalog_path = Some(opts.root.join("audio-sync-groups.json"));
        rt_cfg.remote_trust_store_path = Some(opts.root.join("trusted-devices.json"));
        rt_cfg.remote_static_root = static_root.clone();
        rt_cfg.remote_server_name = "Twilight Echo Server".into();
        rt_cfg.desktop_remote_bind_ip = IpAddr::V4(Ipv4Addr::LOCALHOST);

        let core_rt = TwilightRuntime::new(rt_cfg)?;
        DspServerManager::migrate_assets(&opts.root, &core_rt)?;
        DspServerManager::migrate_vst(&opts.root, &profile.vst3_roots)?;
        core_rt.app().attach_headless_engine(Arc::new(Engine::new()?))?;
        let native = core_rt.app().playback().native()
            .ok_or_else(|| ServerError::Runtime("headless audio stack unavailable".into()))?;
        let vst3_catalog = native.vst3.clone();
        let dsp = native.dsp.clone();
        if !profile.vst3_roots.is_empty() {
            vst3_catalog.set_allowed_roots(profile.vst3_roots.clone());
        }
        core_rt.initialize_async().await?;

        // If profile defines library roots and database is currently empty, run a fast incremental scan
        // so `/api/browse?view=library` and `library.query` immediately reflect the configured library.
        if !profile.library_roots.is_empty() {
            let total_tracks = query_window_snapshot(core_rt.app().db(), &LibraryQuery::default())
                .map(|s| s.total)
                .unwrap_or(0);
            if total_tracks == 0 {
                let roots: Vec<PathBuf> = profile
                    .library_roots
                    .iter()
                    .filter(|p| p.is_dir())
                    .cloned()
                    .collect();
                if !roots.is_empty() {
                    let _ = core_rt.app().scan_directory(roots, ScanMode::Incremental);
                }
            }
        }

        let win32_cfg = twilight_win32::Win32IntegrationConfig {
            smtc_enabled: false,
            global_shortcuts_enabled: false,
            prevent_display_sleep_while_playing: true,
        };

        let dsp_mgr = Arc::new(DspServerManager::new(
            opts.root.clone(),
            profile.vst3_roots.clone(),
            Arc::clone(&vst3_catalog),
            Arc::clone(&dsp),
            Arc::clone(&core_rt),
        )?);
        let plugin_mgr = Arc::new(ServerPluginManager::new(
            opts.root.clone(),
            profile.remote_plugin_management,
        ));

        // Detect persisted bridge output selection (`migration.ts:157-161`).
        let bridge_selected_file = opts.root.join("bridge-output-selection.json");
        let bridge_selected = opts.bridge_only
            || std::fs::read_to_string(&bridge_selected_file)
                .ok()
                .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
                .and_then(|v| v.get("selected").and_then(Value::as_bool))
                .unwrap_or(false);

        let mut remote_port = None;
        if opts.enable_remote {
            let tls_id = RemoteTlsIdentity::load_or_generate(
                &opts.root.join("remote-tls.json"),
                "Twilight Echo Server",
            )?;
            let address = core_rt.start_remote_server(RemoteHttpServerConfig {
                bind_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), opts.remote_port),
                server_name: "Twilight Echo Server".into(),
                mode: if opts.bridge_only {
                    RemoteServerMode::MediaOnly
                } else {
                    RemoteServerMode::Full
                },
                tls: Some(tls_id),
                trust_store_path: Some(opts.root.join("trusted-devices.json")),
                static_root,
                initial_pin: opts.initial_pin,
            })
            .await?;
            remote_port = Some(address.port());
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
            core_rt,
            _win32_cfg: win32_cfg,
            dsp_mgr,
            plugin_mgr,
            remote_enabled: AtomicBool::new(!opts.bridge_only && remote_port.is_some()),
            pump: Mutex::new(None),
            remote_port,
            bridge_server: tokio::sync::Mutex::new(bridge_server),
            bridge_port,
            bridge_selection_selected: AtomicBool::new(bridge_selected),
        });

        // Fix E2E-M4 P4 (T4-04): wire ALL THREE RemoteHttpServer handlers
        // (`set_command_handler`, `set_browse_handler`, AND `set_core_rpc_handler`) + push initial snapshot.
        rt.core_rt.control_remote_listener(|srv| {
            let weak_cmd = Arc::downgrade(&rt);
            srv.set_command_handler(Arc::new(move |cmd| {
                let weak_c = weak_cmd.clone();
                Box::pin(async move {
                    let Some(strong) = weak_c.upgrade() else {
                        return Err(twilight_bridge::BridgeError::Protocol(
                            "server_stopping".into(),
                        ));
                    };
                    strong
                        .execute_remote_command(cmd)
                        .await
                        .map_err(ServerError::into_bridge_error)
                })
            }));

            let weak_browse = Arc::downgrade(&rt);
            srv.set_browse_handler(Arc::new(move |req| {
                let weak_c = weak_browse.clone();
                Box::pin(async move {
                    let Some(strong) = weak_c.upgrade() else {
                        return Err(twilight_bridge::BridgeError::Protocol(
                            "server_stopping".into(),
                        ));
                    };
                    strong
                        .handle_remote_browse(req)
                        .map_err(ServerError::into_bridge_error)
                })
            }));

            let weak_rpc = Arc::downgrade(&rt);
            srv.set_core_rpc_handler(Arc::new(move |body, principal, encrypted| {
                let weak_c = weak_rpc.clone();
                Box::pin(async move {
                    let Some(strong) = weak_c.upgrade() else {
                        return Ok(json!({ "ok": false, "error": "server_stopping" }));
                    };
                    strong
                        .handle_remote_http_rpc(body, principal, encrypted)
                        .await
                        .map_err(ServerError::into_bridge_error)
                })
            }));
        }).await;

        rt.push_remote_snapshot().await;
        let weak = Arc::downgrade(&rt);
        *rt.pump.lock() = Some(tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(20));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut previous = tokio::time::Instant::now();
            let mut published = previous;
            let mut remainder = 0.0;
            loop {
                interval.tick().await;
                let Some(server) = weak.upgrade() else { break };
                if server.phase.read().as_str() != "ready" { break }
                let now = tokio::time::Instant::now();
                let budget = now.duration_since(previous).as_secs_f64().min(0.1) * 48_000.0 + remainder;
                let frames = budget.floor() as usize;
                remainder = budget - frames as f64;
                previous = now;
                if let Err(error) = server.core_rt.tick_headless_playback(frames, now_epoch_ms() as i64).await {
                    *server.last_error.write() = Some(error.to_string());
                }
                if now.duration_since(published) >= Duration::from_millis(250) {
                    published = now;
                    let _ = server.core_rt.tick_active_sync_group(now_epoch_ms() as f64).await;
                    server.push_remote_snapshot().await;
                }
            }
        }));
        Ok(rt)
    }

    /// Returns underlying `TwilightRuntime` handle.
    #[must_use]
    pub fn core(&self) -> &Arc<TwilightRuntime> {
        &self.core_rt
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

    /// Executes a LAN Remote [`PlayerRemoteCommand`] on [`TwilightRuntime`] and broadcasts SSE state.
    pub async fn execute_remote_command(&self, cmd: PlayerRemoteCommand) -> ServerResult<()> {
        self.core_rt.execute_remote_command(cmd).await?;
        self.push_remote_snapshot().await;
        Ok(())
    }

    /// Pushes live playback & active zone state into `RemoteHttpServer` SSE subscribers.
    pub async fn push_remote_snapshot(&self) {
        self.core_rt.refresh_remote_snapshot().await;
    }

    /// Handles `/api/browse` (`library`, `playlists`, `queue`) matching `resources/remote/remote.js`.
    pub fn handle_remote_browse(&self, req: RemoteBrowseRequest) -> ServerResult<Value> {
        let limit = req.limit.clamp(1, 100);
        let search = (!req.query.trim().is_empty()).then(|| req.query.trim().to_string());
        let db = self.core_rt.app().db();
        match req.view {
            RemoteBrowseView::Library => {
                let q = LibraryQuery {
                    search,
                    direction: SortDirection::Asc,
                    ..Default::default()
                };
                let snap = query_window_snapshot(db, &q)?;
                let page =
                    LibraryPagedReader::default().hydrate_window(db, &snap, req.offset, limit)?;
                let items: Vec<Value> = page
                    .items
                    .into_iter()
                    .map(|tr| {
                        json!({
                            "id": tr.id,
                            "title": tr.title,
                            "artist": tr.artist,
                            "album": tr.album,
                            "duration": tr.duration,
                        })
                    })
                    .collect();
                Ok(json!({
                    "offset": page.offset,
                    "limit": limit,
                    "total": page.total,
                    "libraryRevision": page.library_revision,
                    "items": items,
                }))
            }
            RemoteBrowseView::Playlists => {
                let mut pls = list_playlists(db)?;
                if let Some(pid) = req
                    .playlist_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    if !pls.iter().any(|p| p.id == pid) {
                        return Err(ServerError::NotFound("playlist_not_found".into()));
                    }
                    let raw_items = get_playlist_items(db, pid)?;
                    let lower_search = search.as_ref().map(|s| s.to_lowercase());
                    let mut mapped = Vec::with_capacity(raw_items.len());
                    for item in raw_items {
                        let (title, artist, album, duration) =
                            if let Ok(Some(tr)) = get_track_by_id(db, &item.track_id) {
                                (tr.title, tr.artist, tr.album, tr.duration)
                            } else if let Some(val) = item
                                .snapshot_json
                                .as_deref()
                                .and_then(|s| serde_json::from_str::<Value>(s).ok())
                            {
                                (
                                    val["title"].as_str().unwrap_or(&item.track_id).to_string(),
                                    val["artist"].as_str().unwrap_or("").to_string(),
                                    val["album"].as_str().unwrap_or("").to_string(),
                                    val["duration"].as_f64().unwrap_or(0.0),
                                )
                            } else {
                                (item.track_id.clone(), String::new(), String::new(), 0.0)
                            };
                        if let Some(ref needle) = lower_search
                            && !title.to_lowercase().contains(needle)
                            && !artist.to_lowercase().contains(needle)
                            && !album.to_lowercase().contains(needle)
                        {
                            continue;
                        }
                        mapped.push(json!({
                            "id": item.track_id,
                            "title": title,
                            "artist": artist,
                            "album": album,
                            "duration": duration,
                        }));
                    }
                    let total = mapped.len();
                    let start = req.offset.min(total);
                    let end = (start + limit).min(total);
                    Ok(json!({
                        "offset": start,
                        "limit": limit,
                        "total": total,
                        "playlistId": pid,
                        "items": mapped[start..end],
                    }))
                } else {
                    if let Some(ref s) = search {
                        let lower = s.to_lowercase();
                        pls.retain(|p| p.name.to_lowercase().contains(&lower));
                    }
                    let total = pls.len();
                    let start = req.offset.min(total);
                    let end = (start + limit).min(total);
                    let items: Vec<Value> = pls[start..end]
                        .iter()
                        .map(|p| {
                            json!({
                                "id": p.id,
                                "title": p.name,
                                "trackCount": p.item_count.max(0),
                            })
                        })
                        .collect();
                    Ok(json!({
                        "offset": start,
                        "limit": limit,
                        "total": total,
                        "items": items,
                    }))
                }
            }
            RemoteBrowseView::Queue => {
                let Some(win) = self.core_rt.app().playback().snapshot().window else {
                    return Ok(json!({
                        "offset": 0,
                        "limit": limit,
                        "total": 0,
                        "revision": 0,
                        "index": -1,
                        "items": [],
                    }));
                };
                if let Some(ref needle_raw) = search {
                    let needle = needle_raw.to_lowercase();
                    let full_total = win.queue.total.max(0) as usize;
                    let page = read_queue_page(db, &win.queue.id, 0, full_total.min(2000).max(1))?;
                    let mut filtered = Vec::new();
                    for entry in page.items {
                        let (title, artist, album, duration) = extract_queue_entry_meta(&entry);
                        if title.to_lowercase().contains(&needle)
                            || artist.to_lowercase().contains(&needle)
                            || album.to_lowercase().contains(&needle)
                        {
                            filtered.push(json!({
                                "index": entry.position,
                                "id": entry.track_id,
                                "title": title,
                                "artist": artist,
                                "album": album,
                                "duration": duration,
                            }));
                        }
                    }
                    let total = filtered.len();
                    let start = req.offset.min(total);
                    let end = (start + limit).min(total);
                    return Ok(json!({
                        "offset": start,
                        "limit": limit,
                        "total": total,
                        "revision": page.queue.revision,
                        "index": page.queue.index,
                        "items": filtered[start..end],
                    }));
                }

                let page = read_queue_page(db, &win.queue.id, req.offset, limit)?;
                let items: Vec<Value> = page
                    .items
                    .into_iter()
                    .map(|entry| {
                        let (title, artist, album, duration) = extract_queue_entry_meta(&entry);
                        json!({
                            "index": entry.position,
                            "id": entry.track_id,
                            "title": title,
                            "artist": artist,
                            "album": album,
                            "duration": duration,
                        })
                    })
                    .collect();
                Ok(json!({
                    "offset": page.offset,
                    "limit": limit,
                    "total": page.queue.total,
                    "revision": page.queue.revision,
                    "index": page.queue.index,
                    "items": items,
                }))
            }
        }
    }

    /// Handles `/api/core/rpc` coming from paired LAN Remote clients (`is_admin = false`).
    async fn handle_remote_http_rpc(&self, body: Value, principal: Option<String>, encrypted: bool) -> ServerResult<Value> {
        // Legacy Admin-era envelopes use the server epoch (or omit it). Original clients
        // bootstrap with another epoch, then retain the Core epoch; explicit v1 fields
        // always select the Core contract, including its stale-epoch and dedupe checks.
        let original = ["protocolVersion", "targetId", "zoneId", "commandId", "expectedRevision"]
            .iter().any(|key| body.get(key).is_some())
            || body.get("epoch").and_then(Value::as_str).is_some_and(|epoch|
                !epoch.is_empty() && epoch != self.epoch && Uuid::parse_str(epoch).is_err());
        if original {
            return Ok(self.core_rt.handle_remote_core_rpc_v2(body, principal, encrypted).await?);
        }
        let request_id = body
            .get("requestId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let method = body
            .get("name")
            .or_else(|| body.get("method"))
            .or_else(|| body.get("action"))
            .and_then(Value::as_str)
            .unwrap_or("state.snapshot")
            .trim()
            .to_string();
        let payload = body
            .get("payload")
            .or_else(|| body.get("params"))
            .cloned()
            .unwrap_or(Value::Null);
        let epoch = body
            .get("epoch")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let kind = body
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("query")
            .to_string();

        if method == "providers.session" && !encrypted {
            return Err(ServerError::Unauthorized("tls_required".into()));
        }

        let req = CoreRequestEnvelope {
            kind,
            name: method,
            payload,
            epoch,
            request_id: request_id.clone(),
        };
        let result = self.handle_rpc_with_context(&req, false, encrypted).await?;
        Ok(json!({
            "ok": true,
            "requestId": request_id,
            "result": result,
        }))
    }

    /// Handles an authenticated Core RPC request from the local Admin Named Pipe (`is_admin = true`).
    pub async fn handle_rpc(&self, req: &CoreRequestEnvelope) -> ServerResult<Value> {
        self.handle_rpc_with_context(req, true, true).await
    }

    /// Core RPC dispatcher enforcing `epoch`, admin vs remote authorization, and full Electron parity.
    pub async fn handle_rpc_with_context(
        &self,
        req: &CoreRequestEnvelope,
        is_admin: bool,
        encrypted: bool,
    ) -> ServerResult<Value> {
        if !req.epoch.is_empty() && req.epoch != self.epoch {
            return Err(ServerError::InvalidArgument(format!(
                "stale server epoch '{}' (expected '{}')",
                req.epoch, self.epoch
            )));
        }

        let p = &req.payload;
        match req.name.as_str() {
            // =========================================================================
            // State & Health
            // =========================================================================
            "state.snapshot" | "core.getSnapshot" => {
                let playback = self.build_player_state_json();
                let zones = self.build_zones_list_json().await;
                let groups = self.build_groups_list_json().await;
                let remote = self.remote_status_json().await;
                let queue = self.handle_remote_browse(RemoteBrowseRequest {
                    view: RemoteBrowseView::Queue,
                    query: String::new(),
                    offset: 0,
                    limit: 40,
                    playlist_id: None,
                })?;
                Ok(json!({
                    "phase": self.phase.read().clone(),
                    "ready": self.phase.read().as_str() == "ready",
                    "epoch": self.epoch,
                    "profileId": self.profile.id,
                    "migrationRequired": false,
                    "bridgeOnly": self.bridge_only,
                    "processes": [{ "service": "twilight-server", "pid": std::process::id() }],
                    "remote": remote,
                    "playback": playback,
                    "queue": queue,
                    "zones": zones,
                    "groups": groups,
                }))
            }

            // =========================================================================
            // Remote Control & Pairing
            // =========================================================================
            "remote.status" => Ok(self.remote_status_json().await),
            "remote.setEnabled" => {
                if !is_admin {
                    return Err(ServerError::Forbidden(
                        "only local administrator can toggle remote listener".into(),
                    ));
                }
                let enabled = p.get("enabled").and_then(Value::as_bool).unwrap_or(false);
                self.core_rt.control_remote_listener(|srv| {
                    srv.apply_mode(if enabled {
                        RemoteServerMode::Full
                    } else {
                        RemoteServerMode::MediaOnly
                    });
                    self.remote_enabled.store(enabled, Ordering::Release);
                }).await;
                Ok(self.remote_status_json().await)
            }
            "remote.decidePairing" => {
                if !is_admin {
                    return Err(ServerError::Forbidden(
                        "only local administrator can approve pairing requests".into(),
                    ));
                }
                let id = p
                    .get("requestId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing requestId".into()))?;
                let allow = p.get("allow").and_then(Value::as_bool).unwrap_or(false);
                let ok = self.core_rt.control_remote_listener(|srv| srv.decide_pairing(id, allow)).await.unwrap_or(false);
                if !ok {
                    return Err(ServerError::NotFound("pair_request_expired".into()));
                }
                Ok(self.remote_status_json().await)
            }
            "remote.rotatePin" => {
                if !is_admin {
                    return Err(ServerError::Forbidden(
                        "only local administrator can rotate PIN".into(),
                    ));
                }
                let pin = self.core_rt.control_remote_listener(|srv| srv.rotate_pin()).await
                    .ok_or_else(|| ServerError::NotFound("remote server not running".into()))??;
                let mut status = self.remote_status_json().await;
                if let Some(obj) = status.as_object_mut() {
                    obj.insert("pin".into(), json!(pin));
                }
                Ok(status)
            }
            "remote.revokeDevice" => {
                if !is_admin {
                    return Err(ServerError::Forbidden(
                        "only local administrator can revoke trusted devices".into(),
                    ));
                }
                let device_id = p.get("deviceId").or_else(|| p.get("id")).and_then(Value::as_str);
                self.core_rt.control_remote_listener(|srv| srv.revoke_device(device_id)).await
                    .ok_or_else(|| ServerError::NotFound("remote server not running".into()))?;
                Ok(self.remote_status_json().await)
            }

            // =========================================================================
            // Zones & Sync Groups
            // =========================================================================
            "zones.state" => {
                let mut snap = serde_json::to_value(self.core_rt.bridge_host_snapshot().await)?;
                let bridge_active = snap["mainOutputId"].as_str() == Some("bridge");
                let use_bridge = self.bridge_only
                    || self.bridge_selection_selected.load(Ordering::Acquire)
                    || bridge_active;
                let connected = if use_bridge {
                    bridge_active && snap["mainOutputConnected"].as_bool().unwrap_or(false)
                } else {
                    snap["mainOutputConnected"].as_bool().unwrap_or(false)
                };
                if let Some(obj) = snap.as_object_mut() {
                    if use_bridge {
                        obj.insert("mainOutputId".into(), json!("bridge"));
                        obj.insert("mainOutputConnected".into(), json!(connected));
                    }
                    obj.insert(
                        "selectedOutputId".into(),
                        json!(if use_bridge { "bridge" } else { "local" }),
                    );
                    obj.insert("connected".into(), json!(connected));
                }
                Ok(snap)
            }
            "zones.list" => Ok(self.build_zones_list_json().await),
            "zones.create" => {
                let name = p
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing zone name".into()))?;
                let uri = p.get("uri").or_else(|| p.get("invitation")).and_then(Value::as_str);
                let created = self.core_rt.create_zone(name, uri).await?;
                Ok(serde_json::to_value(created)?)
            }
            "zones.connect" => {
                let zone_id = p
                    .get("zoneId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing zoneId".into()))?;
                let uri = p
                    .get("uri")
                    .or_else(|| p.get("invitation"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing uri".into()))?;
                self.core_rt.connect_zone(zone_id, uri).await?;
                Ok(json!({ "connected": true, "zoneId": zone_id }))
            }
            "zones.remove" => {
                let zone_id = p
                    .get("zoneId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing zoneId".into()))?;
                self.core_rt.remove_zone(zone_id).await?;
                Ok(json!({ "removed": true, "zoneId": zone_id }))
            }
            "zones.select" => {
                if let Some(output_id) = p.get("outputId").and_then(Value::as_str) {
                    let use_bridge = output_id == "bridge";
                    let st = self.core_rt.select_main_session_output(use_bridge).await?;
                    self.bridge_selection_selected.store(use_bridge, Ordering::Release);
                    Ok(serde_json::to_value(st)?)
                } else {
                    let zone_id = p
                        .get("zoneId")
                        .and_then(Value::as_str)
                        .unwrap_or(LOCAL_ZONE_ID);
                    self.core_rt.select_zone(zone_id).await?;
                    Ok(json!({ "selected": zone_id }))
                }
            }
            "zones.transport" => {
                let zone_id = p
                    .get("zoneId")
                    .and_then(Value::as_str)
                    .unwrap_or(LOCAL_ZONE_ID);
                let cmd = parse_zone_transport_cmd(p)?;
                self.core_rt.zone_transport(zone_id, cmd).await?;
                self.push_remote_snapshot().await;
                Ok(json!({ "ok": true }))
            }
            "zones.handoff" => {
                let source_zone_id = p
                    .get("sourceZoneId")
                    .or_else(|| p.pointer("/source/zoneId"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing sourceZoneId".into()))?
                    .to_string();
                let target_zone_id = p
                    .get("targetZoneId")
                    .or_else(|| p.pointer("/target/zoneId"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing targetZoneId".into()))?
                    .to_string();
                let replace_existing = p
                    .get("replace")
                    .or_else(|| p.get("replaceExisting"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let resume_playback = p
                    .get("resume")
                    .or_else(|| p.get("resumePlayback"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.core_rt
                    .handoff_zone(ZoneHandoffRequest {
                        source_zone_id,
                        target_zone_id,
                        replace_existing,
                        resume_playback,
                    })
                    .await?;
                self.push_remote_snapshot().await;
                Ok(json!({ "ok": true }))
            }
            "zones.signalPath" | "audio.signalPath" => {
                let zone_id = p
                    .get("zoneId")
                    .and_then(Value::as_str)
                    .unwrap_or(LOCAL_ZONE_ID);
                Ok(serde_json::to_value(self.core_rt.zone_signal_path(zone_id).await?)?)
            }
            "zones.queue.page" => {
                let zone_id = p
                    .get("zoneId")
                    .and_then(Value::as_str)
                    .unwrap_or(LOCAL_ZONE_ID);
                let offset = p.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
                let limit = p
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(40)
                    .clamp(1, 100) as usize;
                if zone_id == LOCAL_ZONE_ID {
                    let mut page = self.handle_remote_browse(RemoteBrowseRequest {
                        view: RemoteBrowseView::Queue,
                        query: String::new(),
                        offset,
                        limit,
                        playlist_id: None,
                    })?;
                    if let Some(obj) = page.as_object_mut() {
                        obj.insert("zoneId".into(), json!(LOCAL_ZONE_ID));
                    }
                    Ok(page)
                } else {
                    Ok(self.core_rt.zone_queue_page(zone_id, offset, limit)?)
                }
            }
            "zones.queue.load" => {
                let zone_id = p
                    .get("zoneId")
                    .and_then(Value::as_str)
                    .unwrap_or(LOCAL_ZONE_ID);
                let query = p.get("query").and_then(Value::as_str).unwrap_or("");
                let count = self.core_rt.zone_load_queue_from_query(zone_id, query).await?;
                self.push_remote_snapshot().await;
                Ok(json!({ "loaded": count }))
            }
            "zones.dsp" | "audio.dsp" => {
                let zone_id = p
                    .get("zoneId")
                    .and_then(Value::as_str)
                    .unwrap_or(LOCAL_ZONE_ID);
                Ok(self.core_rt.zone_dsp_snapshot(zone_id)?.remote_view())
            }
            "zones.dsp.edit" | "audio.dsp.edit" => {
                let zone_id = p
                    .get("zoneId")
                    .and_then(Value::as_str)
                    .unwrap_or(LOCAL_ZONE_ID);
                let patch: ZoneDspPatch =
                    serde_json::from_value(p.get("settings").cloned().unwrap_or_else(|| p.clone()))
                        .unwrap_or_default();
                Ok(self.core_rt.zone_dsp_update(zone_id, patch).await?.remote_view())
            }
            "groups.list" => Ok(self.build_groups_list_json().await),
            "groups.create" => {
                let name = p.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                let source_zone_id = p
                    .get("sourceZoneId")
                    .or_else(|| p.pointer("/source/zoneId"))
                    .and_then(Value::as_str)
                    .unwrap_or(LOCAL_ZONE_ID)
                    .to_string();
                let members: Vec<SyncGroupCreateMember> = p
                    .get("members")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|m| {
                                let zid = m
                                    .get("zoneId")
                                    .and_then(Value::as_str)
                                    .or_else(|| m.as_str())?
                                    .to_string();
                                let delay = m
                                    .get("downstreamDelayMs")
                                    .and_then(Value::as_f64)
                                    .unwrap_or(0.0);
                                Some(SyncGroupCreateMember {
                                    zone_id: zid,
                                    downstream_delay_ms: delay,
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let created = self
                    .core_rt
                    .create_sync_group(SyncGroupCreateRequest {
                        name,
                        members,
                        source_zone_id,
                    })
                    .await?;
                Ok(serde_json::to_value(created)?)
            }
            "groups.remove" => {
                let group_id = p
                    .get("groupId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing groupId".into()))?;
                self.core_rt.dissolve_sync_group(group_id).await?;
                Ok(json!({ "removed": true, "groupId": group_id }))
            }
            "groups.transport" => {
                let group_id = p
                    .get("groupId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing groupId".into()))?;
                let cmd = parse_zone_transport_cmd(p)?;
                self.core_rt.group_transport(group_id, cmd).await?;
                Ok(json!({ "ok": true }))
            }
            "groups.signalPath" => {
                let group_id = p
                    .get("groupId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing groupId".into()))?;
                let member_id = p
                    .get("memberZoneId")
                    .or_else(|| p.get("zoneId"))
                    .and_then(Value::as_str);
                Ok(serde_json::to_value(
                    self.core_rt.group_signal_path(group_id, member_id).await?,
                )?)
            }
            "groups.settings.edit" => {
                let group_id = p
                    .get("groupId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing groupId".into()))?;
                let mode_str = p
                    .get("autoMixMode")
                    .or_else(|| p.get("mode"))
                    .and_then(Value::as_str)
                    .unwrap_or("off");
                let mode = GroupAutoMixMode::parse_wire(mode_str)?;
                Ok(serde_json::to_value(
                    self.core_rt.set_group_automix(group_id, mode).await?,
                )?)
            }

            // =========================================================================
            // Library, Playback, Queue, Playlists, Settings
            // =========================================================================
            "library.query" => {
                let query = p.get("query").and_then(Value::as_str).unwrap_or("").to_string();
                let offset = p.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
                let limit = p
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(50)
                    .clamp(1, 200) as usize;
                self.handle_remote_browse(RemoteBrowseRequest {
                    view: RemoteBrowseView::Library,
                    query,
                    offset,
                    limit,
                    playlist_id: None,
                })
            }
            "library.search" => {
                let query = p.get("query").and_then(Value::as_str).unwrap_or("").to_string();
                let limit = p
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(50)
                    .clamp(1, 200) as usize;
                let res = self
                    .core_rt
                    .search_unified(&UnifiedSearchOptions {
                        query,
                        local_limit: limit,
                        network_limit: limit,
                        radio_limit: 20,
                        podcast_limit: 20,
                        provider_limit: 20,
                        include_radio_browser: false,
                        provider_ids: None,
                    })
                    .await?;
                Ok(serde_json::to_value(res)?)
            }
            "library.stats" => {
                let db = self.core_rt.app().db();
                let tracks_snap = query_window_snapshot(db, &LibraryQuery::default())?;
                let playlists = list_playlists(db)?;
                Ok(json!({
                    "totalTracks": tracks_snap.total,
                    "libraryRevision": tracks_snap.library_revision,
                    "totalPlaylists": playlists.len(),
                    "libraryRoots": self.profile.library_roots,
                }))
            }
            "library.scan" => {
                let roots: Vec<PathBuf> = p
                    .get("roots")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(PathBuf::from)
                            .filter(|r| r.is_absolute() && r.is_dir())
                            .collect()
                    })
                    .filter(|v: &Vec<PathBuf>| !v.is_empty())
                    .unwrap_or_else(|| self.profile.library_roots.clone());
                let full = p.get("full").and_then(Value::as_bool).unwrap_or(false);
                let mode = if full {
                    ScanMode::Full
                } else {
                    ScanMode::Incremental
                };
                let app = Arc::clone(self.core_rt.app());
                let summary =
                    tokio::task::spawn_blocking(move || app.scan_directory(roots, mode))
                        .await
                        .map_err(|e| ServerError::Runtime(format!("scan join error: {e}")))??;
                Ok(json!({
                    "cancelled": summary.cancelled,
                    "discoveredFiles": summary.discovered_files,
                    "parsedFiles": summary.parsed_files,
                    "skippedUnchanged": summary.skipped_unchanged,
                    "skippedExcluded": summary.skipped_excluded,
                    "cueSheetsParsed": summary.cue_sheets_parsed,
                    "tracksUpserted": summary.tracks_upserted,
                    "tracksRemoved": summary.tracks_removed,
                    "coversCached": summary.covers_cached,
                    "errors": summary.errors,
                }))
            }
            "playback.state" | "player.getState" => Ok(self.build_player_state_json()),
            "playback.playPause" => {
                self.execute_remote_command(PlayerRemoteCommand::PlayPause)
                    .await?;
                Ok(self.build_player_state_json())
            }
            "playback.play" | "player.play" => {
                self.execute_remote_command(PlayerRemoteCommand::Play).await?;
                Ok(self.build_player_state_json())
            }
            "playback.pause" | "player.pause" => {
                self.execute_remote_command(PlayerRemoteCommand::Pause)
                    .await?;
                Ok(self.build_player_state_json())
            }
            "playback.stop" => {
                self.core_rt.app().playback().stop()?;
                self.push_remote_snapshot().await;
                Ok(self.build_player_state_json())
            }
            "playback.next" | "player.next" => {
                self.execute_remote_command(PlayerRemoteCommand::Next).await?;
                Ok(self.build_player_state_json())
            }
            "playback.previous" | "player.previous" => {
                self.execute_remote_command(PlayerRemoteCommand::Previous)
                    .await?;
                Ok(self.build_player_state_json())
            }
            "playback.seek" | "player.seek" => {
                let sec = p
                    .get("positionSeconds")
                    .or_else(|| p.get("seconds"))
                    .or_else(|| p.get("position"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                self.execute_remote_command(PlayerRemoteCommand::Seek {
                    position_seconds: sec,
                })
                .await?;
                Ok(self.build_player_state_json())
            }
            "playback.setVolume" => {
                let vol = p.get("volume").and_then(Value::as_f64).unwrap_or(0.0);
                self.execute_remote_command(PlayerRemoteCommand::SetVolume { volume: vol })
                    .await?;
                Ok(self.build_player_state_json())
            }
            "playback.setPlayMode" => {
                let mode = p
                    .get("mode")
                    .or_else(|| p.get("playMode"))
                    .and_then(Value::as_str)
                    .unwrap_or("sequence")
                    .to_string();
                self.execute_remote_command(PlayerRemoteCommand::SetPlayMode { mode })
                    .await?;
                Ok(self.build_player_state_json())
            }
            "playback.selectQueueIndex" | "queue.jump" => {
                let index = p.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                let revision = p
                    .get("revision")
                    .and_then(Value::as_u64)
                    .unwrap_or_else(|| {
                        self.core_rt
                            .app()
                            .playback()
                            .snapshot()
                            .window
                            .map_or(0, |w| w.queue.revision.max(0) as u64)
                    });
                self.execute_remote_command(PlayerRemoteCommand::JumpQueue { index, revision })
                    .await?;
                Ok(self.build_player_state_json())
            }
            "queue.page" | "playback.getQueueWindow" => {
                let offset = p.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
                let limit = p
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(40)
                    .clamp(1, 100) as usize;
                self.handle_remote_browse(RemoteBrowseRequest {
                    view: RemoteBrowseView::Queue,
                    query: String::new(),
                    offset,
                    limit,
                    playlist_id: None,
                })
            }
            "queue.clear" => {
                self.core_rt.app().playback().clear_queue()?;
                self.push_remote_snapshot().await;
                Ok(json!({ "cleared": true }))
            }
            "playlists.list" => {
                let offset = p.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
                let limit = p
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(50)
                    .clamp(1, 100) as usize;
                self.handle_remote_browse(RemoteBrowseRequest {
                    view: RemoteBrowseView::Playlists,
                    query: p.get("query").and_then(Value::as_str).unwrap_or("").to_string(),
                    offset,
                    limit,
                    playlist_id: p
                        .get("playlistId")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                })
            }
            "playlists.tracks" => {
                let playlist_id = p
                    .get("playlistId")
                    .or_else(|| p.get("id"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing playlistId".into()))?
                    .to_string();
                let offset = p.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
                let limit = p
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(100)
                    .clamp(1, 100) as usize;
                self.handle_remote_browse(RemoteBrowseRequest {
                    view: RemoteBrowseView::Playlists,
                    query: p.get("query").and_then(Value::as_str).unwrap_or("").to_string(),
                    offset,
                    limit,
                    playlist_id: Some(playlist_id),
                })
            }
            "settings.get" => {
                let val = serde_json::to_value(self.core_rt.app().settings().snapshot())?;
                if let Some(key) = p.get("key").and_then(Value::as_str) {
                    Ok(val.get(key).cloned().unwrap_or(Value::Null))
                } else {
                    Ok(val)
                }
            }
            "settings.update" => {
                let patch = p
                    .get("patch")
                    .or_else(|| p.get("settings"))
                    .unwrap_or(p)
                    .as_object()
                    .ok_or_else(|| {
                        ServerError::InvalidArgument("settings.update requires object patch".into())
                    })?;
                let mut merged = serde_json::to_value(self.core_rt.app().settings().snapshot())?
                    .as_object()
                    .cloned()
                    .unwrap_or_default();
                for (k, v) in patch {
                    merged.insert(k.clone(), v.clone());
                }
                let next: AppSettings = serde_json::from_value(Value::Object(merged))
                    .map_err(|e| ServerError::InvalidArgument(format!("invalid settings: {e}")))?;
                let saved = self.core_rt.app().update_settings(|s| *s = next)?;
                self.push_remote_snapshot().await;
                Ok(serde_json::to_value(saved)?)
            }

            // =========================================================================
            // Bridge Host RPCs
            // =========================================================================
            "bridge.invitation" => {
                let host = self.core_rt.bridge_host_snapshot().await;
                Ok(json!({ "invitation": host.invitation_uri }))
            }
            "bridge.host" => {
                let enabled = p.get("enabled").and_then(Value::as_bool).unwrap_or(false);
                if enabled {
                    if let Some(fmt) = p.get("wireFormat").and_then(Value::as_str) {
                        let _ = self.core_rt.set_bridge_host_format(fmt).await;
                    }
                    if let Some(ch) = p.get("channels").and_then(Value::as_u64) {
                        let _ = self.core_rt.set_bridge_host_channels(ch as u8).await;
                    }
                    if let Some(sr) = p.get("sampleRate").and_then(Value::as_u64) {
                        let _ = self.core_rt.set_bridge_host_rate(sr as u32).await;
                    }
                }
                Ok(serde_json::to_value(
                    self.core_rt.toggle_bridge_host(enabled).await?,
                )?)
            }
            "bridge.connect" => {
                let uri = p
                    .get("invitation")
                    .or_else(|| p.get("uri"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing invitation".into()))?;
                let st = self.core_rt.connect_main_session_bridge(uri).await?;
                self.bridge_selection_selected.store(true, Ordering::Release);
                Ok(serde_json::to_value(st)?)
            }

            // =========================================================================
            // Headless DSP, VST3 & `.tedsp` Profile Management
            // =========================================================================
            "zones.dsp.library" => Ok(self.dsp_mgr.query_library(p, &self.core_rt)),
            "zones.dsp.parameters" => self.dsp_mgr.query_parameters(p, &self.core_rt),
            "zones.dsp.upload.begin" => self.dsp_mgr.upload_begin(p),
            "zones.dsp.upload.chunk" => self.dsp_mgr.upload_chunk(p),
            "zones.dsp.upload.commit" => self.dsp_mgr.upload_commit(p),
            "zones.dsp.upload.cancel" => Ok(self.dsp_mgr.upload_cancel(p)),
            "zones.dsp.library.edit" => self.dsp_mgr.library_edit(p, &self.core_rt).await,
            "zones.dsp.profile.preview" => self.dsp_mgr.profile_preview(p),
            "zones.dsp.profile.import" => self.dsp_mgr.profile_import(p, &self.core_rt),
            "zones.dsp.profile.export" => self.dsp_mgr.profile_export(p, &self.core_rt),
            "zones.dsp.profile.chunk" => self.dsp_mgr.profile_chunk(p),
            "zones.dsp.profile.release" => Ok(self.dsp_mgr.profile_release(p)),

            // =========================================================================
            // Headless Plugin Management (`PluginManager` + CAS + Headless Policy)
            // =========================================================================
            "plugins.list" => Ok(serde_json::to_value(self.core_rt.list_plugins().await)?),
            "plugins.management.list" => {
                Ok(self.plugin_mgr.list(is_admin, p, &self.core_rt).await)
            }
            "plugins.management.upload.begin" => self.plugin_mgr.upload_begin(is_admin, p),
            "plugins.management.upload.chunk" => self.plugin_mgr.upload_chunk(is_admin, p),
            "plugins.management.upload.cancel" => Ok(self.plugin_mgr.upload_cancel(p)),
            "plugins.management.preview" => {
                self.plugin_mgr.preview(is_admin, p, &self.core_rt).await
            }
            "plugins.management.install" => {
                self.plugin_mgr.install(is_admin, p, &self.core_rt).await
            }
            "plugins.management.cancel" => Ok(self.plugin_mgr.cancel_preview(p)),
            "plugins.management.edit" => {
                self.plugin_mgr.edit(is_admin, p, &self.core_rt).await
            }

            // =========================================================================
            // Provider Session (TLS-only sanitized) & DPAPI Credentials
            // =========================================================================
            "providers.session" => {
                if !encrypted {
                    return Err(ServerError::Unauthorized("tls_required".into()));
                }
                let providers = self.core_rt.list_providers().await;
                let sanitized: Vec<Value> = providers
                    .into_iter()
                    .map(|pr| json!({ "id": pr.id, "name": pr.name, "loggedIn": false }))
                    .collect();
                Ok(json!({ "providers": sanitized }))
            }
            "credentials.protect" => {
                if !is_admin {
                    return Err(ServerError::Forbidden(
                        "credentials.protect is restricted to local administration".into(),
                    ));
                }
                let scope = p
                    .get("scope")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        ServerError::InvalidArgument("missing credential scope".into())
                    })?;
                let val = p.get("value").cloned().unwrap_or(Value::Null);
                let env = crate::credentials::protect_server_secret(&self.root, scope, &val)?;
                serde_json::to_value(env).map_err(ServerError::from)
            }
            "credentials.unprotect" => {
                if !is_admin {
                    return Err(ServerError::Forbidden(
                        "credentials.unprotect is restricted to local administration".into(),
                    ));
                }
                let scope = p
                    .get("scope")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        ServerError::InvalidArgument("missing credential scope".into())
                    })?;
                let raw_env = p.get("value").cloned().ok_or_else(|| {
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

    async fn build_zones_list_json(&self) -> Value {
        let reg = self.core_rt.list_zones().await;
        let bridge_only = self.bridge_only;
        let zones: Vec<Value> = reg
            .zones
            .into_iter()
            .map(|z| {
                let mut val = serde_json::to_value(&z).unwrap_or(Value::Null);
                let state_str = if z.playing { "playing" } else { "paused" };
                let output_selected = if z.is_local {
                    true
                } else {
                    z.peer_uri_configured || bridge_only
                };
                let output_connected = if z.is_local && bridge_only {
                    false
                } else {
                    z.connected
                };
                if let Some(obj) = val.as_object_mut() {
                    obj.insert(
                        "playback".into(),
                        json!({
                            "state": state_str,
                            "position": z.position_secs,
                            "duration": z.duration_secs,
                            "volume": z.volume,
                        }),
                    );
                    obj.insert(
                        "output".into(),
                        json!({
                            "selected": output_selected,
                            "connected": output_connected,
                        }),
                    );
                }
                val
            })
            .collect();
        json!({
            "revision": reg.revision,
            "limit": reg.limit,
            "selectedZoneId": reg.selected_zone_id,
            "selectedGroupId": reg.selected_group_id,
            "zones": zones,
            "error": Value::Null,
        })
    }

    async fn build_groups_list_json(&self) -> Value {
        let groups = self.core_rt.list_sync_groups_detailed().await;
        json!({
            "groups": groups,
            "error": Value::Null,
        })
    }

    fn build_player_state_json(&self) -> Value {
        let state = self.core_rt.app().playback().snapshot();
        let active_zone = ActiveAudioZone::Local;
        let cur = state.window.as_ref().and_then(|w| w.current.as_ref());
        let (track_id, title, artist, album, cover_url) = match cur {
            Some(entry) => {
                if let Some(ref tr) = entry.track {
                    (
                        entry.track_id.clone(),
                        tr.title.clone(),
                        tr.artist.clone(),
                        tr.album.clone(),
                        None::<String>,
                    )
                } else if let Some(val) = entry
                    .snapshot_json
                    .as_deref()
                    .and_then(|s| serde_json::from_str::<Value>(s).ok())
                {
                    let cov = val
                        .get("coverDataUrl")
                        .or_else(|| val.get("coverUrl"))
                        .and_then(Value::as_str)
                        .filter(|s| s.starts_with("data:image/"))
                        .map(ToString::to_string);
                    (
                        entry.track_id.clone(),
                        val.get("title").and_then(Value::as_str).unwrap_or("").to_string(),
                        val.get("artist").and_then(Value::as_str).unwrap_or("").to_string(),
                        val.get("album").and_then(Value::as_str).unwrap_or("").to_string(),
                        cov,
                    )
                } else {
                    (
                        entry.track_id.clone(),
                        String::new(),
                        String::new(),
                        String::new(),
                        None,
                    )
                }
            }
            None => (
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                None,
            ),
        };

        let (queue_index, queue_length, queue_revision) = state
            .window
            .as_ref()
            .map(|w| (w.queue.index, w.queue.total, w.queue.revision))
            .unwrap_or((-1, 0, 0));

        let state_str = match state.clock.state {
            PlaybackTransportState::Playing => "playing",
            PlaybackTransportState::Paused => "paused",
            PlaybackTransportState::Loading => "loading",
            PlaybackTransportState::Stalled => "stalled",
            PlaybackTransportState::Ended | PlaybackTransportState::Idle => "stopped",
        };
        let play_mode_str = match state.play_mode {
            PlaybackOrderMode::Sequential => "sequence",
            PlaybackOrderMode::ListLoop => "loop",
            PlaybackOrderMode::Repeat => "single",
            PlaybackOrderMode::Shuffle => "shuffle",
            PlaybackOrderMode::Heart => "heart",
        };

        json!({
            "isPlaying": state.clock.state == PlaybackTransportState::Playing,
            "state": state_str,
            "trackId": track_id,
            "title": title,
            "artist": artist,
            "album": album,
            "position": state.clock.position,
            "duration": state.clock.duration,
            "volume": state.volume,
            "muted": state.volume <= 0.0,
            "queueIndex": queue_index,
            "queueLength": queue_length,
            "queueRevision": queue_revision,
            "coverUrl": cover_url,
            "isLive": false,
            "castTarget": Value::Null,
            "playMode": play_mode_str,
            "updatedAt": now_epoch_ms(),
            "activeZone": active_zone,
        })
    }

    async fn remote_status_json(&self) -> Value {
        self.core_rt.control_remote_listener(|srv| {
            let pairing = srv.pairing();
            let addr = srv.local_addr();
            let enabled = self.remote_enabled.load(Ordering::Acquire);
            let urls = if enabled {
                build_remote_urls(addr)
            } else {
                Vec::new()
            };
            json!({
                "enabled": enabled,
                "running": true,
                "serverId": srv.server_id(),
                "port": addr.port(),
                "urls": urls,
                "pin": srv.pin(),
                "pairingRequests": pairing.pending_requests(),
                "trustedDevices": pairing.trusted_devices(),
                "tlsFingerprint": srv.tls_fingerprint(),
            })
        }).await.unwrap_or_else(|| {
            json!({
                "enabled": false,
                "running": false,
                "port": Value::Null,
                "urls": [],
                "pairingRequests": [],
                "trustedDevices": [],
            })
        })
    }

    /// Stops Remote/Bridge servers, `TwilightRuntime`, plugins, and releases `<data>/server.lock`.
    /// Honors `force`: `false` performs full graceful drain & persistence flush; `true` performs
    /// immediate bounded abort/teardown.
    pub async fn stop(&self, force: bool) -> ServerResult<()> {
        if self.phase.read().as_str() == "stopped" {
            return Ok(());
        }
        *self.phase.write() = "stopping".into();
        self.plugin_mgr.shutdown();
        let pump = self.pump.lock().take();
        if let Some(pump) = pump { pump.abort(); let _ = pump.await; }

        if force {
            // Immediate teardown: short bounded timeouts, skip slow graceful drain.
            let _ = tokio::time::timeout(Duration::from_millis(250), self.core_rt.stop_remote_server()).await;
            if let Some(mut br) = self.bridge_server.lock().await.take() {
                let _ = tokio::time::timeout(Duration::from_millis(250), br.shutdown()).await;
            }
            let _ = tokio::time::timeout(
                Duration::from_millis(500),
                self.core_rt.shutdown_async(),
            )
            .await;
            let _ = self
                .core_rt
                .app()
                .db()
                .checkpoint_wal(twilight_db::CheckpointMode::Passive);
        } else {
            self.core_rt.stop_remote_server().await;
            if let Some(mut br) = self.bridge_server.lock().await.take() {
                br.shutdown().await;
            }
            if let Err(error) = self.core_rt.shutdown_async().await {
                *self.last_error.write() = Some(error.to_string());
                return Err(error.into());
            }
            let _ = self
                .core_rt
                .app()
                .db()
                .checkpoint_wal(twilight_db::CheckpointMode::Truncate);
        }

        *self.phase.write() = "stopped".into();
        drop(self._lock.lock().take());
        Ok(())
    }
}

fn parse_zone_transport_cmd(params: &Value) -> ServerResult<ZoneTransportCommand> {
    let action = params
        .get("action")
        .or_else(|| params.get("command"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    match action {
        "playPause" => Ok(ZoneTransportCommand::PlayPause),
        "play" => Ok(ZoneTransportCommand::Play),
        "pause" | "stop" => Ok(ZoneTransportCommand::Pause),
        "previous" | "prev" => Ok(ZoneTransportCommand::Previous),
        "next" => Ok(ZoneTransportCommand::Next),
        "setVolume" | "volume" => {
            let v = params.get("volume").and_then(Value::as_f64).unwrap_or(0.0) as f32;
            Ok(ZoneTransportCommand::SetVolume(v))
        }
        "seek" => {
            let sec = params
                .get("positionSeconds")
                .or_else(|| params.get("position"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            Ok(ZoneTransportCommand::Seek(sec))
        }
        other => Err(ServerError::InvalidArgument(format!(
            "unsupported zone transport action `{other}`"
        ))),
    }
}

fn extract_queue_entry_meta(entry: &QueueEntryView) -> (String, String, String, f64) {
    if let Some(ref tr) = entry.track {
        (
            tr.title.clone(),
            tr.artist.clone(),
            tr.album.clone(),
            tr.duration,
        )
    } else if let Some(val) = entry
        .snapshot_json
        .as_deref()
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
    {
        (
            val["title"].as_str().unwrap_or(&entry.track_id).to_string(),
            val["artist"].as_str().unwrap_or("").to_string(),
            val["album"].as_str().unwrap_or("").to_string(),
            val["duration"].as_f64().unwrap_or(0.0),
        )
    } else {
        (entry.track_id.clone(), String::new(), String::new(), 0.0)
    }
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
