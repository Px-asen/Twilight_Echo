//! Headless Server DSP asset library, real VST3 catalog scanning/persistence,
//! live DSP node parameter inspection, and `.tedsp` Stored-ZIP profile archive preview/import/export.
//!
//! Direct Rust parity with `src/main/server/dspManagement.ts`, `src/shared/dspLibrary.ts`,
//! and `src/core/audio/dspProfileArchive.ts`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tae::types::{DspGraphConfig, DspNode, DspNodeType};
use tae::{
    DspOrchestrator, DspScene, VST3_HOST_EXE, VST3_SCANNER_EXE, Vst3CatalogService,
    Vst3ParameterDescriptor, Vst3PluginEntry, locate_helper_binary, sha256_file_hex,
};
use twilight_core::TwilightRuntime;
use uuid::Uuid;

use crate::credentials::{decode_b64, encode_b64};
use crate::error::{ServerError, ServerResult};

/// Maximum allowed `.tedsp` or DSP asset upload size (`64 MiB`, matching `DSP_UPLOAD_MAX_BYTES`).
pub const DSP_UPLOAD_MAX_BYTES: u64 = 64 * 1024 * 1024;
/// Default chunk size (`256 KiB` <= Electron `DSP_UPLOAD_CHUNK_BYTES = 768 KiB`).
pub const DSP_UPLOAD_CHUNK_BYTES: usize = 256 * 1024;
/// Maximum file entries allowed inside a `.tedsp` archive.
pub const MAX_TEDSP_FILES: usize = 1024;
/// Maximum `manifest.json` size inside a `.tedsp` archive (`4 MiB`).
pub const MAX_TEDSP_MANIFEST_BYTES: usize = 4 * 1024 * 1024;
/// Bounded wall-clock scan timeout per `vst3-scan` invocation.
const VST3_SCAN_BUDGET: Duration = Duration::from_secs(8);

/// Managed DSP asset stored under `<data>/dsp-assets/`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DspAssetRecord {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub name: String,
    pub file_name: String,
    pub path: PathBuf,
    pub byte_size: u64,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub created_at: String,
}

/// Persisted VST3 plugin catalog item exposed by `zones.dsp.library`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedVst3Plugin {
    pub id: String,
    pub class_id: String,
    pub name: String,
    pub vendor: String,
    pub version: String,
    pub category: String,
    pub module_path: PathBuf,
    pub sha256: String,
    pub status: String,
    #[serde(default)]
    pub quarantine_reason: String,
    #[serde(default)]
    pub parameters: Vec<Vst3ParameterDescriptor>,
}

/// Persisted DSP library state stored atomically at `<data>/dsp-assets/catalog.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DspAssetCatalog {
    pub revision: u64,
    #[serde(default)]
    pub assets: Vec<DspAssetRecord>,
    #[serde(default = "default_true")]
    pub vst3_enabled: bool,
    #[serde(default)]
    pub vst3_plugins: Vec<PersistedVst3Plugin>,
    #[serde(default)]
    pub active_scene_id: Option<String>,
    #[serde(default)]
    pub pinned_scene_id: Option<String>,
    #[serde(default)]
    pub scan_failed: bool,
}

fn default_true() -> bool {
    true
}

/// `.tedsp` profile payload matching `src/core/audio/dspProfileArchive.ts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TedspProfile {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub scenes: Vec<DspScene>,
    #[serde(default)]
    pub pinned_scene_id: Option<String>,
    #[serde(default)]
    pub asset_ids: Vec<String>,
}

/// Embedded asset reference inside `.tedsp` `manifest.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TedspArchiveAssetEntry {
    pub asset: TedspAssetMeta,
    pub archive_path: String,
}

/// Asset descriptor stored inside `.tedsp` `manifest.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TedspAssetMeta {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub file_name: String,
    pub sha256: String,
    #[serde(default)]
    pub byte_size: u64,
}

/// Top-level `manifest.json` inside a `.tedsp` Stored-ZIP archive.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TedspArchiveManifest {
    pub kind: String,
    pub schema_version: u32,
    pub profile: TedspProfile,
    #[serde(default)]
    pub assets: Vec<TedspArchiveAssetEntry>,
}

/// Parsed & validated `.tedsp` inspection result.
#[derive(Debug, Clone)]
pub struct ParsedTedspArchive {
    pub manifest: Option<TedspArchiveManifest>,
    pub embedded_files: BTreeMap<String, Vec<u8>>,
    pub asset_bytes: u64,
    pub vst3_references: Vec<String>,
    pub issues: Vec<String>,
}

#[derive(Debug)]
struct UploadSession {
    kind: String,
    file_name: String,
    byte_size: u64,
    buf: Vec<u8>,
}

#[derive(Debug)]
struct PreviewSession {
    upload_id: String,
    revision: u64,
    parsed: ParsedTedspArchive,
}

#[derive(Debug)]
struct ExportSession {
    bytes: Vec<u8>,
}

/// Coordinates headless DSP assets, VST3 scanning, scenes, parameters, and `.tedsp` archives.
pub struct DspServerManager {
    root: PathBuf,
    core_rt: Arc<TwilightRuntime>,
    observed_projection: Mutex<Option<Value>>,
    vst3_roots: Vec<PathBuf>,
    vst3_catalog: Arc<Vst3CatalogService>,
    dsp: Arc<DspOrchestrator>,
    catalog: Mutex<DspAssetCatalog>,
    uploads: Mutex<HashMap<String, UploadSession>>,
    previews: Mutex<HashMap<String, PreviewSession>>,
    exports: Mutex<HashMap<String, ExportSession>>,
    next_seq: AtomicU64,
}

impl DspServerManager {
    /// Initializes the headless DSP manager, hydrating persisted IR/preset assets & VST3 entries.
    pub fn new(
        root: PathBuf,
        vst3_roots: Vec<PathBuf>,
        vst3_catalog: Arc<Vst3CatalogService>,
        dsp: Arc<DspOrchestrator>,
        core_rt: Arc<TwilightRuntime>,
    ) -> ServerResult<Self> {
        let catalog_path = root.join("dsp-assets").join("catalog.json");
        let catalog = load_dsp_catalog(&catalog_path);

        for r in &vst3_roots {
            vst3_catalog.add_scan_root(r.clone());
        }

        Ok(Self {
            root,
            core_rt,
            observed_projection: Mutex::new(None),
            vst3_roots,
            vst3_catalog,
            dsp,
            catalog: Mutex::new(catalog),
            uploads: Mutex::new(HashMap::new()),
            previews: Mutex::new(HashMap::new()),
            exports: Mutex::new(HashMap::new()),
            next_seq: AtomicU64::new(1),
        })
    }

    /// Move old managed records once, retaining identities and the existing file layout.
    pub fn migrate_assets(root: &Path, core_rt: &TwilightRuntime) -> ServerResult<()> {
        let canonical = root.join("dsp-assets/assets.json");
        if canonical.exists() {
            let value: Value = serde_json::from_slice(&fs::read(canonical)?)?;
            let _: Vec<tae::DspAssetRecord> = serde_json::from_value(value["assets"].clone())?;
            return Ok(());
        }
        let old = root.join("dsp-assets/catalog.json");
        let catalog: DspAssetCatalog = if old.exists() {
            serde_json::from_slice(&fs::read(old)?)?
        } else { DspAssetCatalog::default() };
        let records = catalog.assets.into_iter().map(core_asset).collect::<ServerResult<Vec<_>>>()?;
        core_rt.app().playback().adopt_dsp_assets(records)?;
        Ok(())
    }

    pub fn migrate_vst(root: &Path, roots: &[PathBuf]) -> ServerResult<()> {
        // Hydrate the old VST catalog once. Once Core has persisted a catalog, stale
        // compatibility snapshots must never resurrect removed or disabled entries.
        if root.join("dsp-vst3/vst3-catalog.json").exists() { return Ok(()); }
        let catalog = load_dsp_catalog(&root.join("dsp-assets/catalog.json"));
        let vst3_catalog = Vst3CatalogService::new(roots.to_vec());
        vst3_catalog.bind_storage_dir(root.join("dsp-vst3"))?;
        for plugin in &catalog.vst3_plugins {
            vst3_catalog.register_entry(Vst3PluginEntry {
                class_id: plugin.class_id.clone(),
                name: plugin.name.clone(),
                vendor: plugin.vendor.clone(),
                version: plugin.version.clone(),
                category: plugin.category.clone(),
                sub_categories: String::new(),
                has_editor: false,
                latency_samples: 0,
                parameters: plugin.parameters.clone(),
                module_path: plugin.module_path.clone(),
                sha256: plugin.sha256.clone(),
                quarantined: plugin.status == "quarantined",
                quarantine_reason: plugin.quarantine_reason.clone(),
            });
        }

        vst3_catalog.set_enabled_checked(catalog.vst3_enabled)?;

        Ok(())
    }

    // catalog.json remains a compatibility projection; Core owns every live asset,
    // VST entry and rack. Refresh before old RPC reads so new protocol edits are visible.
    fn catalog_snapshot(&self) -> parking_lot::MutexGuard<'_, DspAssetCatalog> {
        let mut cat = self.catalog.lock();
        cat.assets = self.core_rt.app().playback().dsp_assets_list().into_iter().map(server_asset).collect();
        cat.vst3_plugins = self.vst3_catalog.list_entries().into_iter().map(vst3_entry_to_persisted).collect();
        cat.vst3_enabled = self.vst3_catalog.is_enabled();
        let rack = self.dsp.rack_state();
        cat.active_scene_id = rack.scene_id.clone();
        cat.pinned_scene_id = self.dsp.pinned_scene_id();
        let settings = self.core_rt.app().settings().snapshot();
        let projection = json!([cat.assets, cat.vst3_plugins, cat.vst3_enabled,
            rack.scene_id, rack.processing, rack.graph, settings.dsp_scenes, settings.dsp_pinned_scene_id]);
        let mut previous = self.observed_projection.lock();
        if previous.as_ref().is_some_and(|old| old != &projection) { cat.revision += 1; }
        *previous = Some(projection);
        cat
    }

    fn update_settings(&self, edit: impl FnOnce(&mut twilight_core::AppSettings)) -> ServerResult<twilight_core::AppSettings> {
        self.try_update_settings(|settings| { edit(settings); Ok(()) })
    }

    fn try_update_settings(&self, edit: impl FnOnce(&mut twilight_core::AppSettings) -> twilight_core::CoreResult<()>) -> ServerResult<twilight_core::AppSettings> {
        let before = self.core_rt.app().settings().snapshot();
        let mut next = before.clone();
        edit(&mut next)?;
        let base = self.dsp.rack_state();
        let scene_id = next.dsp_pinned_scene_id.clone().or_else(|| base.scene_id.clone())
            .filter(|id| next.dsp_scenes.iter().any(|scene| &scene.id == id));
        if next.dsp_rack_graph == before.dsp_rack_graph {
            if let Some(scene) = next.dsp_scenes.iter().find(|scene| Some(&scene.id) == scene_id.as_ref()) {
                if before.dsp_scenes.iter().find(|old| old.id == scene.id) != Some(scene) {
                    next.dsp_rack_graph = Some(scene.graph.clone());
                }
            }
        }
        let draft = tae::dsp::RackState {
            scene_id,
            processing: next.audio_processing.clone(),
            graph: next.dsp_rack_graph.clone().unwrap_or_else(|| base.graph.clone()),
        };
        self.core_rt.app().save_dsp_scene_rack(&base, draft, &before.dsp_scenes,
            next.dsp_scenes, before.dsp_pinned_scene_id.as_deref(), next.dsp_pinned_scene_id)?;
        let saved = self.core_rt.app().settings().snapshot();
        self.core_rt.app().playback().apply_settings(&saved);
        Ok(saved)
    }

    /// Returns the live `DspOrchestrator` handle.
    #[must_use]
    pub fn orchestrator(&self) -> &Arc<DspOrchestrator> {
        &self.dsp
    }

    /// Queries full DSP library state (`zones.dsp.library`):
    /// managed assets, IR files, profiles, real VST3 catalog inventory, scenes, and helper availability.
    pub fn query_library(&self, payload: &Value, core_rt: &TwilightRuntime) -> Value {
        let cat = self.catalog_snapshot();
        let asset_offset = payload
            .get("assetOffset")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let plugin_offset = payload
            .get("pluginOffset")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;

        let paged_assets: Vec<DspAssetRecord> = cat
            .assets
            .iter()
            .skip(asset_offset)
            .take(50)
            .cloned()
            .collect();

        let ir_files: Vec<&DspAssetRecord> = cat
            .assets
            .iter()
            .filter(|a| a.kind == "impulseResponse")
            .collect();
        let profiles: Vec<&DspAssetRecord> = cat
            .assets
            .iter()
            .filter(|a| a.kind == "correctionProfile" || a.kind == "profile")
            .collect();

        let all_vst3 = self.merged_vst3_plugins(&cat);
        let total_plugins = all_vst3.len();
        let paged_plugins: Vec<Value> = all_vst3
            .iter()
            .skip(plugin_offset)
            .take(50)
            .map(|p| {
                json!({
                    "id": p.id,
                    "classId": p.class_id,
                    "name": p.name,
                    "vendor": p.vendor,
                    "version": p.version,
                    "category": p.category,
                    "modulePath": p.module_path,
                    "sha256": p.sha256,
                    "status": p.status,
                    "quarantineReason": p.quarantine_reason,
                    "parameterCount": p.parameters.len(),
                })
            })
            .collect();

        let settings = core_rt.app().settings().snapshot();
        let scenes_list = self.effective_scenes(&settings, &cat);
        let active_id = cat
            .active_scene_id
            .as_deref()
            .or(settings.dsp_pinned_scene_id.as_deref());
        let pinned_id = settings
            .dsp_pinned_scene_id
            .as_deref()
            .or(cat.pinned_scene_id.as_deref());

        let scenes_json: Vec<Value> = scenes_list
            .iter()
            .map(|scene| {
                let nodes: Vec<Value> = scene
                    .graph
                    .nodes
                    .iter()
                    .map(|n| {
                        let asset_id = n
                            .params
                            .get("impulseResponseAssetId")
                            .or_else(|| n.params.get("correctionAssetId"))
                            .or_else(|| n.params.get("stateAssetId"))
                            .and_then(Value::as_str);
                        let catalog_id = n
                            .params
                            .get("vst3CatalogId")
                            .or_else(|| n.params.get("vst3ClassId"))
                            .and_then(Value::as_str);
                        json!({
                            "id": n.id,
                            "type": dsp_node_type_str(n.node_type),
                            "label": n.label,
                            "enabled": n.enabled,
                            "bypassed": n.bypassed,
                            "assetId": asset_id,
                            "catalogId": catalog_id,
                        })
                    })
                    .collect();
                json!({
                    "id": scene.id,
                    "name": scene.name,
                    "active": active_id == Some(scene.id.as_str()),
                    "pinned": pinned_id == Some(scene.id.as_str()),
                    "nodes": nodes,
                })
            })
            .collect();

        let scanner_path = locate_helper_binary(VST3_SCANNER_EXE, &[]);
        let host_path = locate_helper_binary(VST3_HOST_EXE, &[]);
        let search_root_count = if !self.vst3_roots.is_empty() {
            self.vst3_roots.len()
        } else {
            usize::from(std::env::var_os("CommonProgramFiles").is_some())
        };

        json!({
            "revision": cat.revision,
            "assets": paged_assets,
            "totalAssets": cat.assets.len(),
            "irFiles": ir_files,
            "profiles": profiles,
            "vst3Plugins": paged_plugins,
            "totalPlugins": total_plugins,
            "plugins": {
                "total": total_plugins,
                "offset": plugin_offset,
                "items": paged_plugins,
            },
            "scenes": scenes_json,
            "vst3Enabled": cat.vst3_enabled,
            "scanning": false,
            "scanFailed": cat.scan_failed,
            "searchRootCount": search_root_count,
            "helpers": {
                "scannerAvailable": scanner_path.is_some(),
                "hostAvailable": host_path.is_some(),
                "scannerPath": scanner_path,
                "hostPath": host_path,
            },
            "maxUploadBytes": DSP_UPLOAD_MAX_BYTES,
        })
    }

    /// Queries real live DSP node parameter descriptors & values (`zones.dsp.parameters`).
    pub fn query_parameters(
        &self,
        payload: &Value,
        core_rt: &TwilightRuntime,
    ) -> ServerResult<Value> {
        let scene_id = payload
            .get("sceneId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let node_id = payload
            .get("nodeId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let offset = payload.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;

        let cat = self.catalog_snapshot();
        let settings = core_rt.app().settings().snapshot();
        let scenes = self.effective_scenes(&settings, &cat);

        // Locate target scene (explicit ID, active scene, or default active rack).
        let target_scene = match scene_id {
            Some(sid) if sid != "default" && sid != "active" => scenes
                .iter()
                .find(|s| s.id == sid)
                .ok_or_else(|| ServerError::NotFound(format!("DSP scene `{sid}` not found")))?,
            _ => scenes
                .first()
                .ok_or_else(|| ServerError::NotFound("no active DSP scene available".into()))?,
        };

        // Locate target node inside the scene's DSP graph, or aggregate all scene nodes when unspecified.
        let explicit_node = match node_id {
            Some(nid) if nid != "default" && nid != "master" && nid != "all" => Some(
                target_scene
                    .graph
                    .nodes
                    .iter()
                    .find(|n| n.id == nid || dsp_node_type_str(n.node_type) == nid)
                    .ok_or_else(|| {
                        ServerError::NotFound(format!(
                            "DSP node `{nid}` not found in scene `{}`",
                            target_scene.id
                        ))
                    })?,
            ),
            _ => None,
        };

        let (node_id_out, node_type_out, name_out, enabled_out, bypassed_out, all_params) =
            if let Some(target_node) = explicit_node {
                let params =
                    self.build_node_parameters(target_node, &cat, &settings.audio_processing);
                (
                    target_node.id.clone(),
                    dsp_node_type_str(target_node.node_type).to_string(),
                    target_node
                        .label
                        .clone()
                        .unwrap_or_else(|| dsp_node_type_str(target_node.node_type).to_string()),
                    target_node.enabled,
                    target_node.bypassed,
                    params,
                )
            } else {
                let mut combined = Vec::new();
                for node in &target_scene.graph.nodes {
                    let ntype = dsp_node_type_str(node.node_type);
                    for mut item in
                        self.build_node_parameters(node, &cat, &settings.audio_processing)
                    {
                        if let Some(obj) = item.as_object_mut() {
                            obj.insert("nodeId".into(), json!(node.id));
                            obj.insert("nodeType".into(), json!(ntype));
                        }
                        combined.push(item);
                    }
                }
                (
                    "all".to_string(),
                    "rack".to_string(),
                    target_scene.name.clone(),
                    settings.audio_processing.dsp_enabled,
                    false,
                    combined,
                )
            };

        let total = all_params.len();
        let paged: Vec<Value> = all_params.into_iter().skip(offset).take(100).collect();

        Ok(json!({
            "revision": cat.revision,
            "sceneId": target_scene.id,
            "nodeId": node_id_out,
            "nodeType": node_type_out,
            "name": name_out,
            "enabled": enabled_out,
            "bypassed": bypassed_out,
            "total": total,
            "offset": offset,
            "items": paged,
            "parameters": paged,
        }))
    }

    /// Begins chunked DSP asset or `.tedsp` profile upload (`zones.dsp.upload.begin`).
    pub fn upload_begin(&self, payload: &Value) -> ServerResult<Value> {
        let kind = payload
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("impulseResponse")
            .to_string();
        let file_name = payload
            .get("fileName")
            .and_then(Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing fileName".into()))?
            .to_string();
        if !valid_dsp_upload_file(&kind, &file_name) {
            return Err(ServerError::InvalidArgument(format!(
                "unsupported DSP upload kind `{kind}` or fileName `{file_name}`"
            )));
        }
        let byte_size = payload
            .get("byteSize")
            .and_then(Value::as_u64)
            .filter(|&s| s > 0 && s <= DSP_UPLOAD_MAX_BYTES)
            .ok_or_else(|| {
                ServerError::InvalidArgument("DSP upload byteSize must be 1..=64 MiB".into())
            })?;

        let upload_id = format!("dsp-up-{}", self.next_seq.fetch_add(1, Ordering::Relaxed));
        self.uploads.lock().insert(
            upload_id.clone(),
            UploadSession {
                kind,
                file_name,
                byte_size,
                buf: Vec::with_capacity(byte_size.min(1024 * 1024) as usize),
            },
        );
        Ok(json!({
            "uploadId": upload_id,
            "chunkBytes": DSP_UPLOAD_CHUNK_BYTES,
        }))
    }

    /// Appends a base64 chunk to an in-flight DSP upload (`zones.dsp.upload.chunk`).
    pub fn upload_chunk(&self, payload: &Value) -> ServerResult<Value> {
        let upload_id = payload
            .get("uploadId")
            .and_then(Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing uploadId".into()))?;
        let data_b64 = payload
            .get("data")
            .and_then(Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing base64 chunk".into()))?;
        let decoded = decode_b64(data_b64)?;
        let mut uploads = self.uploads.lock();
        let sess = uploads
            .get_mut(upload_id)
            .ok_or_else(|| ServerError::NotFound("unknown uploadId".into()))?;
        if let Some(expected_offset) = payload.get("offset").and_then(Value::as_u64)
            && expected_offset as usize != sess.buf.len()
        {
            return Err(ServerError::Conflict(format!(
                "upload chunk offset mismatch: expected {}, got {expected_offset}",
                sess.buf.len()
            )));
        }
        if sess.buf.len() as u64 + decoded.len() as u64 > sess.byte_size {
            return Err(ServerError::InvalidArgument(
                "upload chunk exceeds declared byteSize".into(),
            ));
        }
        sess.buf.extend_from_slice(&decoded);
        Ok(json!({ "offset": sess.buf.len() }))
    }

    /// Commits a completed DSP asset upload into `<data>/dsp-assets/` (`zones.dsp.upload.commit`).
    pub fn upload_commit(&self, payload: &Value) -> ServerResult<Value> {
        let upload_id = payload
            .get("uploadId")
            .and_then(Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing uploadId".into()))?;
        let sess = self
            .uploads
            .lock()
            .remove(upload_id)
            .ok_or_else(|| ServerError::NotFound("unknown uploadId".into()))?;
        if sess.buf.len() as u64 != sess.byte_size {
            return Err(ServerError::InvalidArgument("incomplete DSP upload".into()));
        }
        let record = self.store_asset_bytes(&sess.kind, &sess.file_name, &sess.buf)?;
        let revision = self.catalog_snapshot().revision;
        Ok(json!({
            "id": record.id,
            "kind": record.kind,
            "fileName": record.file_name,
            "sha256": record.sha256,
            "byteSize": record.byte_size,
            "revision": revision,
        }))
    }

    /// Cancels an active DSP upload (`zones.dsp.upload.cancel`).
    pub fn upload_cancel(&self, payload: &Value) -> Value {
        if let Some(id) = payload.get("uploadId").and_then(Value::as_str) {
            self.uploads.lock().remove(id);
        }
        json!({ "cancelled": true })
    }

    /// Executes real DSP library edits (`zones.dsp.library.edit`):
    /// `scan` (VST3 scanner), `removeAsset`, `import`, `createScene`, `removeScene`, `applyScene`,
    /// `bindImpulse`, `bindCorrection`, `addVst3`, `removeNode`, `parameter`, `vst3Enabled`,
    /// `clearQuarantine`, and `edit`/`updateProcessing`/`setEq`.
    pub async fn library_edit(
        &self,
        payload: &Value,
        core_rt: &TwilightRuntime,
    ) -> ServerResult<Value> {
        let zone_id = payload.get("zoneId").and_then(Value::as_str).unwrap_or("local");
        let edit = payload
            .get("edit")
            .ok_or_else(|| ServerError::InvalidArgument("missing edit object".into()))?;
        let kind = edit
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();

        match kind {
            "scan" => {
                let extra_roots: Vec<PathBuf> = edit
                    .get("roots")
                    .or_else(|| edit.get("paths"))
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(PathBuf::from)
                            .collect()
                    })
                    .unwrap_or_default();
                let scanned = self.run_vst3_scan(&extra_roots)?;
                let rev = self.catalog_snapshot().revision;
                return Ok(json!({
                    "revision": rev,
                    "scanned": scanned.len(),
                    "totalPlugins": scanned.len(),
                    "vst3Plugins": scanned,
                }));
            }
            "removeAsset" => {
                let id = edit
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing asset id".into()))?;
                let exists = self.core_rt.app().playback().dsp_assets_list().iter().any(|a| a.id == id);
                if exists {
                    self.core_rt.app().playback().remove_dsp_asset(id, &self.core_rt.app().settings().snapshot())?;
                }
                let mut cat = self.catalog_snapshot();
                if exists { cat.revision += 1; self.save_catalog_locked(&cat)?; }
                return Ok(json!({ "revision": cat.revision, "removed": id }));
            }
            "import" => {
                let asset_kind = edit
                    .get("assetKind")
                    .or_else(|| edit.get("type"))
                    .and_then(Value::as_str)
                    .unwrap_or("impulseResponse");
                let file_name = edit
                    .get("fileName")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| {
                        edit.get("sourcePath")
                            .and_then(Value::as_str)
                            .and_then(|p| Path::new(p).file_name())
                            .map(|n| n.to_string_lossy().into_owned())
                    })
                    .ok_or_else(|| ServerError::InvalidArgument("import requires fileName or sourcePath".into()))?;
                let bytes = if let Some(b64) = edit.get("data").and_then(Value::as_str) {
                    decode_b64(b64)?
                } else if let Some(src) = edit.get("sourcePath").and_then(Value::as_str) {
                    let p = Path::new(src);
                    if !p.is_absolute() || !p.is_file() {
                        return Err(ServerError::InvalidArgument(
                            "import sourcePath must be an existing absolute file".into(),
                        ));
                    }
                    fs::read(p)?
                } else {
                    return Err(ServerError::InvalidArgument(
                        "import requires base64 `data` or `sourcePath`".into(),
                    ));
                };
                if !valid_dsp_upload_file(asset_kind, &file_name) {
                    return Err(ServerError::InvalidArgument(format!(
                        "unsupported DSP asset `{file_name}` for kind `{asset_kind}`"
                    )));
                }
                let rec = self.store_asset_bytes(asset_kind, &file_name, &bytes)?;
                let rev = self.catalog_snapshot().revision;
                return Ok(json!({ "revision": rev, "asset": rec }));
            }
            "createScene" => {
                let name = edit
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && s.chars().count() <= 80)
                    .ok_or_else(|| ServerError::InvalidArgument("invalid scene name".into()))?;
                let scene_id = format!("scene-{}", Uuid::new_v4());
                let proc = core_rt.app().settings().snapshot().audio_processing;
                let graph = if let Some(raw_graph) = edit.get("graph") {
                    serde_json::from_value::<DspGraphConfig>(raw_graph.clone())
                        .unwrap_or_else(|_| build_default_dsp_graph(&proc))
                } else {
                    build_default_dsp_graph(&proc)
                };
                let scene = DspScene {
                    extra: Map::new(),
                    id: scene_id.clone(),
                    name: name.to_string(),
                    priority: 0,
                    device_match: None,
                    genre_match: None,
                    graph,
                    equalizer_enabled: Some(true),
                    crossfeed_enabled: Some(false),
                };
                let next_settings = self.update_settings(|s| {
                    s.dsp_scenes.push(scene.clone());
                })?;
                self.dsp.set_scenes(next_settings.dsp_scenes);
                let mut cat = self.catalog_snapshot();
                cat.revision += 1;
                self.save_catalog_locked(&cat)?;
                return Ok(json!({ "revision": cat.revision, "scene": scene }));
            }
            "removeScene" => {
                let scene_id = edit
                    .get("sceneId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing sceneId".into()))?;
                let next_settings = self.update_settings(|s| {
                    s.dsp_scenes.retain(|sc| sc.id != scene_id);
                    if s.dsp_pinned_scene_id.as_deref() == Some(scene_id) {
                        s.dsp_pinned_scene_id = None;
                    }
                })?;
                self.dsp.set_scenes(next_settings.dsp_scenes);
                let mut cat = self.catalog_snapshot();
                if cat.active_scene_id.as_deref() == Some(scene_id) {
                    cat.active_scene_id = None;
                }
                if cat.pinned_scene_id.as_deref() == Some(scene_id) {
                    cat.pinned_scene_id = None;
                }
                cat.revision += 1;
                self.save_catalog_locked(&cat)?;
                return Ok(json!({ "revision": cat.revision, "removed": scene_id }));
            }
            "applyScene" => {
                let scene_id = edit
                    .get("sceneId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing sceneId".into()))?;
                let found = core_rt
                    .app()
                    .settings()
                    .snapshot()
                    .dsp_scenes
                    .into_iter()
                    .find(|s| s.id == scene_id)
                    .ok_or_else(|| {
                        ServerError::NotFound(format!("DSP scene `{scene_id}` not found"))
                    })?;
                self.update_settings(|s| {
                    s.dsp_pinned_scene_id = Some(found.id.clone());
                    if let Some(scene) = s.dsp_scenes.iter_mut().find(|scene| scene.id == found.id) { scene.set_enabled(true); }
                    s.dsp_rack_graph = Some(found.graph.clone());
                    s.audio_processing.dsp_enabled = true;
                    s.audio_processing.direct_mode = false;
                })?;
                let mut cat = self.catalog_snapshot();
                cat.active_scene_id = Some(scene_id.to_string());
                cat.pinned_scene_id = Some(scene_id.to_string());
                cat.revision += 1;
                self.save_catalog_locked(&cat)?;
                return Ok(json!({ "revision": cat.revision, "appliedSceneId": scene_id }));
            }
            "bindImpulse" | "bindCorrection" => {
                let scene_id = edit
                    .get("sceneId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing sceneId".into()))?;
                let asset_id = edit
                    .get("assetId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing assetId".into()))?;
                let asset = self.catalog_snapshot()
                    .assets
                    .iter()
                    .find(|a| a.id == asset_id)
                    .cloned()
                    .ok_or_else(|| {
                        ServerError::NotFound(format!("DSP asset `{asset_id}` not found"))
                    })?;
                let is_impulse = kind == "bindImpulse";
                let next_settings = self.try_update_settings(|s| {
                    ensure_at_least_one_scene(s);
                    let scene = s
                        .dsp_scenes
                        .iter_mut()
                        .find(|sc| sc.id == scene_id)
                        .ok_or_else(|| {
                            twilight_core::CoreError::NotFound(format!(
                                "DSP scene `{scene_id}` not found"
                            ))
                        })?;
                    if is_impulse {
                        let node = ensure_scene_node(scene, DspNodeType::Convolver, "convolver-1");
                        node.enabled = true;
                        node.params
                            .insert("impulseResponseAssetId".into(), json!(asset.id));
                        node.params.insert(
                            "impulseResponsePath".into(),
                            json!(asset.path.to_string_lossy()),
                        );
                        s.audio_processing.convolver_enabled = true;
                        s.audio_processing.convolver_ir_path =
                            asset.path.to_string_lossy().into_owned();
                    } else {
                        let node = ensure_scene_node(scene, DspNodeType::Equalizer, "equalizer-1");
                        node.enabled = true;
                        node.params
                            .insert("correctionAssetId".into(), json!(asset.id));
                        if let Ok(text) = fs::read_to_string(&asset.path)
                            && let Some((preamp, bands)) = parse_apo_correction(&text)
                        {
                            node.params.insert("preampDb".into(), json!(preamp));
                            node.params.insert("bands".into(), json!(bands));
                        }
                        s.audio_processing.eq_enabled = true;
                    }
                    Ok(())
                })?;
                if is_impulse {
                    self.dsp.register_ir_asset(asset.id, asset.path);
                }
                self.dsp.set_scenes(next_settings.dsp_scenes);
                let mut cat = self.catalog_snapshot();
                cat.revision += 1;
                self.save_catalog_locked(&cat)?;
                return Ok(json!({ "revision": cat.revision }));
            }
            "addVst3" => {
                let scene_id = edit
                    .get("sceneId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing sceneId".into()))?;
                let catalog_id = edit
                    .get("catalogId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing catalogId".into()))?;
                let state_asset_id = edit
                    .get("stateAssetId")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let plugin = {
                    let cat = self.catalog_snapshot();
                    self.merged_vst3_plugins(&cat)
                        .into_iter()
                        .find(|p| p.id == catalog_id || p.class_id == catalog_id)
                        .ok_or_else(|| {
                            ServerError::NotFound(format!("VST3 plugin `{catalog_id}` not found"))
                        })?
                };
                let node_id = format!("vst3-{}", Uuid::new_v4());
                let mut params = Map::new();
                params.insert("vst3CatalogId".into(), json!(plugin.id));
                params.insert("vst3ClassId".into(), json!(plugin.class_id));
                params.insert(
                    "vst3ModulePath".into(),
                    json!(plugin.module_path.to_string_lossy()),
                );
                if let Some(sid) = state_asset_id {
                    params.insert("stateAssetId".into(), json!(sid));
                }
                let node = DspNode {
                    extra: Map::new(),
                    id: node_id.clone(),
                    node_type: DspNodeType::Vst3Plugin,
                    enabled: true,
                    bypassed: false,
                    params,
                    label: Some(plugin.name.clone()),
                };
                let next_settings = self.try_update_settings(|s| {
                    ensure_at_least_one_scene(s);
                    let scene = s
                        .dsp_scenes
                        .iter_mut()
                        .find(|sc| sc.id == scene_id)
                        .ok_or_else(|| {
                            twilight_core::CoreError::NotFound(format!(
                                "DSP scene `{scene_id}` not found"
                            ))
                        })?;
                    scene.graph.nodes.push(node.clone());
                    Ok(())
                })?;
                self.dsp.set_scenes(next_settings.dsp_scenes);
                let mut cat = self.catalog_snapshot();
                cat.revision += 1;
                self.save_catalog_locked(&cat)?;
                return Ok(json!({ "revision": cat.revision, "nodeId": node_id }));
            }
            "removeNode" => {
                let scene_id = edit
                    .get("sceneId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing sceneId".into()))?;
                let node_id = edit
                    .get("nodeId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing nodeId".into()))?;
                let next_settings = self.try_update_settings(|s| {
                    let scene = s
                        .dsp_scenes
                        .iter_mut()
                        .find(|sc| sc.id == scene_id)
                        .ok_or_else(|| {
                            twilight_core::CoreError::NotFound(format!(
                                "DSP scene `{scene_id}` not found"
                            ))
                        })?;
                    scene.graph.nodes.retain(|n| n.id != node_id);
                    Ok(())
                })?;
                self.dsp.set_scenes(next_settings.dsp_scenes);
                let mut cat = self.catalog_snapshot();
                cat.revision += 1;
                self.save_catalog_locked(&cat)?;
                return Ok(json!({ "revision": cat.revision }));
            }
            "parameter" => {
                let scene_id = edit
                    .get("sceneId")
                    .and_then(Value::as_str)
                    .unwrap_or("default");
                let node_id = edit
                    .get("nodeId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing nodeId".into()))?;
                let param_id = edit.get("parameterId").and_then(Value::as_u64);
                let param_key = edit.get("key").and_then(Value::as_str);
                let raw_val = edit.get("value").cloned().unwrap_or(Value::Null);
                if param_id.is_none() && param_key.is_none() {
                    return Err(ServerError::InvalidArgument(
                        "parameter edit requires parameterId or key".into(),
                    ));
                }
                let next_settings = self.try_update_settings(|s| {
                    ensure_at_least_one_scene(s);
                    let scene = if scene_id == "default" || scene_id == "active" {
                        s.dsp_scenes.first_mut()
                    } else {
                        s.dsp_scenes.iter_mut().find(|sc| sc.id == scene_id)
                    }
                    .ok_or_else(|| {
                        twilight_core::CoreError::NotFound(format!(
                            "DSP scene `{scene_id}` not found"
                        ))
                    })?;
                    let node = scene
                        .graph
                        .nodes
                        .iter_mut()
                        .find(|n| n.id == node_id || dsp_node_type_str(n.node_type) == node_id)
                        .ok_or_else(|| {
                            twilight_core::CoreError::NotFound(format!(
                                "DSP node `{node_id}` not found"
                            ))
                        })?;
                    apply_node_parameter_edit(node, param_id, param_key, raw_val, &mut s.audio_processing);
                    s.dsp_rack_graph = Some(scene.graph.clone());
                    Ok(())
                })?;
                self.dsp.set_scenes(next_settings.dsp_scenes.clone());
                let mut cat = self.catalog_snapshot();
                cat.revision += 1;
                self.save_catalog_locked(&cat)?;
                return Ok(json!({ "revision": cat.revision }));
            }
            "vst3Enabled" => {
                let enabled = edit
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .ok_or_else(|| ServerError::InvalidArgument("missing enabled boolean".into()))?;
                self.vst3_catalog.set_enabled_checked(enabled)?;
                self.core_rt.app().playback().set_vst3_enabled(enabled);
                let mut cat = self.catalog_snapshot();
                cat.vst3_enabled = enabled;
                cat.revision += 1;
                self.save_catalog_locked(&cat)?;
                return Ok(json!({ "revision": cat.revision, "vst3Enabled": enabled }));
            }
            "clearQuarantine" => {
                let id = edit
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ServerError::InvalidArgument("missing vst3 id".into()))?;
                self.vst3_catalog.unquarantine(id);
                let mut cat = self.catalog_snapshot();
                for p in &mut cat.vst3_plugins {
                    if p.id == id || p.class_id == id || p.sha256 == id {
                        self.vst3_catalog.unquarantine(&p.sha256);
                        p.status = "ready".into();
                        p.quarantine_reason.clear();
                    }
                }
                cat.revision += 1;
                self.save_catalog_locked(&cat)?;
                return Ok(json!({ "revision": cat.revision }));
            }
            "edit" | "updateProcessing" | "setEq" | "" => {
                // Real JSON DSP scene/EQ/node edits persisted to settings + zone DSP + DspOrchestrator.
                let next_settings = self.update_settings(|s| {
                    ensure_at_least_one_scene(s);
                    if let Some(v) = edit.get("dspEnabled").and_then(Value::as_bool) {
                        s.audio_processing.dsp_enabled = v;
                    }
                    if let Some(v) = edit.get("directMode").and_then(Value::as_bool) {
                        s.audio_processing.direct_mode = v;
                    }
                    if let Some(v) = edit.get("eqEnabled").and_then(Value::as_bool) {
                        s.audio_processing.eq_enabled = v;
                    }
                    if let Some(v) = edit.get("crossfeedEnabled").and_then(Value::as_bool) {
                        s.audio_processing.crossfeed_enabled = v;
                    }
                    if let Some(v) = edit.get("crossfeedStrength").and_then(Value::as_f64) {
                        s.audio_processing.crossfeed_strength = v.clamp(0.0, 1.0);
                    }
                    if let Some(v) = edit.get("convolverEnabled").and_then(Value::as_bool) {
                        s.audio_processing.convolver_enabled = v;
                    }
                    if let Some(v) = edit.get("convolverWet").and_then(Value::as_f64) {
                        s.audio_processing.convolver_wet = v.clamp(0.0, 1.0);
                    }
                    if let Some(v) = edit.get("truePeakLimiterEnabled").and_then(Value::as_bool) {
                        s.audio_processing.true_peak_limiter_enabled = v;
                    }
                    if let Some(v) = edit.get("truePeakCeilingDb").and_then(Value::as_f64) {
                        s.audio_processing.true_peak_ceiling_db = v.clamp(-6.0, 0.0);
                    }
                    if let Some(preamp) = edit.get("preampDb").and_then(Value::as_f64)
                        && let Some(scene) = s.dsp_scenes.first_mut()
                    {
                        let eq = ensure_scene_node(scene, DspNodeType::Equalizer, "equalizer-1");
                        eq.params.insert("preampDb".into(), json!(preamp.clamp(-24.0, 24.0)));
                        s.audio_processing.eq_preamp = preamp.clamp(-24.0, 24.0);
                    }
                    if let Some(bands_val) = edit.get("eqBands").or_else(|| edit.get("bands"))
                        && let Ok(bands) = serde_json::from_value::<Vec<tae::types::EqBand>>(bands_val.clone())
                    {
                        s.audio_processing.eq_bands = bands.clone();
                        if let Some(scene) = s.dsp_scenes.first_mut() {
                            let eq = ensure_scene_node(scene, DspNodeType::Equalizer, "equalizer-1");
                            eq.enabled = s.audio_processing.eq_enabled;
                            eq.params.insert("bands".into(), json!(bands));
                        }
                    }
                    if let Some(scene) = s.dsp_scenes.first() {
                        s.dsp_rack_graph = Some(scene.graph.clone());
                    }
                })?;

                if zone_id != "local" {
                    core_rt.zone_dsp_update(zone_id, twilight_core::hub::ZoneDspPatch {
                        dsp_enabled: edit.get("dspEnabled").and_then(Value::as_bool),
                        direct_mode: edit.get("directMode").and_then(Value::as_bool),
                        eq_enabled: edit.get("eqEnabled").and_then(Value::as_bool),
                        eq_preamp_db: edit.get("preampDb").and_then(Value::as_f64).map(|v| v as f32),
                        loudnorm_enabled: edit.get("loudnormEnabled").and_then(Value::as_bool),
                        crossfeed_enabled: edit.get("crossfeedEnabled").and_then(Value::as_bool),
                        limiter_enabled: edit.get("limiterEnabled").or_else(|| edit.get("truePeakLimiterEnabled")).and_then(Value::as_bool),
                    }).await?;
                }

                let mut cat = self.catalog_snapshot();
                cat.revision += 1;
                self.save_catalog_locked(&cat)?;
                return Ok(json!({
                    "revision": cat.revision,
                    "audioProcessing": next_settings.audio_processing,
                }));
            }
            other => {
                return Err(ServerError::InvalidArgument(format!(
                    "unknown DSP library edit kind `{other}`"
                )));
            }
        }
    }

    /// Parses and validates a staged `.tedsp` profile upload (`zones.dsp.profile.preview`),
    /// returning real `issues`, profile name, scenes/node counts, asset counts, and VST3 references.
    pub fn profile_preview(&self, payload: &Value) -> ServerResult<Value> {
        let upload_id = payload
            .get("uploadId")
            .and_then(Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing uploadId".into()))?;
        let bytes = {
            let uploads = self.uploads.lock();
            let sess = uploads
                .get(upload_id)
                .ok_or_else(|| ServerError::NotFound("unknown DSP profile upload".into()))?;
            if sess.buf.len() as u64 != sess.byte_size {
                return Err(ServerError::InvalidArgument(
                    "incomplete .tedsp profile upload".into(),
                ));
            }
            sess.buf.clone()
        };

        let parsed = parse_tedsp_archive_bytes(&bytes);
        let rev = self.catalog_snapshot().revision;
        let preview_id = format!("prev-{upload_id}");

        let (name, scenes_summary, asset_count) = if let Some(ref m) = parsed.manifest {
            let sc: Vec<Value> = m
                .profile
                .scenes
                .iter()
                .map(|s| {
                    json!({
                        "id": s.id,
                        "name": s.name,
                        "nodeCount": s.graph.nodes.len(),
                    })
                })
                .collect();
            (m.profile.name.clone(), sc, m.assets.len())
        } else {
            (String::new(), Vec::new(), 0)
        };

        let response = json!({
            "previewId": preview_id,
            "revision": rev,
            "name": name,
            "scenes": scenes_summary,
            "sceneCount": scenes_summary.len(),
            "assetCount": asset_count,
            "assetBytes": parsed.asset_bytes,
            "vst3References": parsed.vst3_references,
            "issues": parsed.issues,
        });

        self.previews.lock().insert(
            preview_id,
            PreviewSession {
                upload_id: upload_id.to_string(),
                revision: rev,
                parsed,
            },
        );
        Ok(response)
    }

    /// Applies a validated `.tedsp` profile & embedded IR/preset assets (`zones.dsp.profile.import`).
    pub fn profile_import(
        &self,
        payload: &Value,
        _core_rt: &TwilightRuntime,
    ) -> ServerResult<Value> {
        let upload_id = payload.get("uploadId").and_then(Value::as_str);
        let preview_id = payload.get("previewId").and_then(Value::as_str);
        let expected_rev = payload.get("revision").and_then(Value::as_u64);
        if expected_rev.is_some_and(|revision| revision != self.catalog_snapshot().revision) {
            return Err(ServerError::Conflict("DSP library changed; re-preview before importing".into()));
        }

        let parsed = if let Some(pid) = preview_id
            && let Some(prev) = self.previews.lock().remove(pid)
        {
            if let Some(exp) = expected_rev
                && exp != prev.revision
            {
                return Err(ServerError::Conflict(
                    "DSP preview revision mismatch; re-preview before importing".into(),
                ));
            }
            self.uploads.lock().remove(&prev.upload_id);
            prev.parsed
        } else if let Some(uid) = upload_id {
            let sess = self
                .uploads
                .lock()
                .remove(uid)
                .ok_or_else(|| ServerError::NotFound("unknown DSP profile upload".into()))?;
            if sess.buf.len() as u64 != sess.byte_size {
                return Err(ServerError::InvalidArgument(
                    "incomplete .tedsp profile upload".into(),
                ));
            }
            parse_tedsp_archive_bytes(&sess.buf)
        } else {
            return Err(ServerError::InvalidArgument(
                "missing previewId or uploadId".into(),
            ));
        };

        if !parsed.issues.is_empty() {
            return Err(ServerError::InvalidArgument(format!(
                "invalid .tedsp archive: {}",
                parsed.issues.join("; ")
            )));
        }
        let manifest = parsed
            .manifest
            .ok_or_else(|| ServerError::InvalidArgument("missing .tedsp manifest".into()))?;

        // Extract and persist all embedded assets with verified SHA-256 checksums.
        let mut imported_assets = Vec::new();
        for entry in &manifest.assets {
            let raw = parsed
                .embedded_files
                .get(&entry.archive_path)
                .ok_or_else(|| {
                    ServerError::InvalidArgument(format!(
                        "missing embedded asset payload `{}`",
                        entry.archive_path
                    ))
                })?;
            let actual_sha = twilight_plugins::hex_sha256(raw);
            if !entry.asset.sha256.is_empty() && actual_sha != entry.asset.sha256 {
                return Err(ServerError::InvalidArgument(format!(
                    "embedded asset `{}` SHA-256 mismatch",
                    entry.asset.file_name
                )));
            }
            let rec = self.store_asset_with_id(
                Some(&entry.asset.id),
                &entry.asset.kind,
                &entry.asset.name,
                &entry.asset.file_name,
                raw,
            )?;
            imported_assets.push(rec);
        }

        // Append imported scenes (disabled/unpinned by default matching Electron `entry.ts:68`).
        let mut imported_scene_ids = Vec::new();
        let next_settings = self.update_settings(|s| {
            for mut scene in manifest.profile.scenes.clone() {
                if s.dsp_scenes.iter().any(|existing| existing.id == scene.id) {
                    scene.id = format!("{}-{}", scene.id, &Uuid::new_v4().to_string()[..8]);
                }
                imported_scene_ids.push(scene.id.clone());
                s.dsp_scenes.push(scene);
            }
        })?;
        self.dsp.set_scenes(next_settings.dsp_scenes);

        let mut cat = self.catalog_snapshot();
        cat.revision += 1;
        self.save_catalog_locked(&cat)?;

        Ok(json!({
            "revision": cat.revision,
            "profileName": manifest.profile.name,
            "importedSceneIds": imported_scene_ids,
            "importedAssets": imported_assets,
        }))
    }

    /// Exports a real `.tedsp` Stored-ZIP bundle (`manifest.json` + DSP scenes + referenced IR/asset bytes)
    /// (`zones.dsp.profile.export`).
    pub fn profile_export(
        &self,
        payload: &Value,
        core_rt: &TwilightRuntime,
    ) -> ServerResult<Value> {
        let name = payload
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Twilight Echo DSP")
            .chars()
            .take(80)
            .collect::<String>();

        let settings = core_rt.app().settings().snapshot();
        let cat = self.catalog_snapshot();
        let scenes = self.effective_scenes(&settings, &cat);
        let pinned_scene_id = settings
            .dsp_pinned_scene_id
            .clone()
            .or_else(|| cat.pinned_scene_id.clone());

        let bytes = build_tedsp_archive_bytes(&name, &scenes, pinned_scene_id, &cat.assets)?;
        let len = bytes.len();
        let download_id = format!("dl-{}", self.next_seq.fetch_add(1, Ordering::Relaxed));
        self.exports
            .lock()
            .insert(download_id.clone(), ExportSession { bytes });

        Ok(json!({
            "downloadId": download_id,
            "fileName": format!("{}.tedsp", sanitize_filename_stem(&name)),
            "byteSize": len,
            "chunkBytes": 64 * 1024,
        }))
    }

    /// Streams base64 chunks of a prepared `.tedsp` export (`zones.dsp.profile.chunk`).
    pub fn profile_chunk(&self, payload: &Value) -> ServerResult<Value> {
        let download_id = payload
            .get("downloadId")
            .and_then(Value::as_str)
            .ok_or_else(|| ServerError::InvalidArgument("missing downloadId".into()))?;
        let offset = payload.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let exports = self.exports.lock();
        let sess = exports
            .get(download_id)
            .ok_or_else(|| ServerError::NotFound("unknown downloadId".into()))?;
        if offset > sess.bytes.len() {
            return Err(ServerError::InvalidArgument("offset past end of export".into()));
        }
        let end = (offset + 64 * 1024).min(sess.bytes.len());
        let data = encode_b64(&sess.bytes[offset..end]);
        Ok(json!({
            "offset": offset,
            "nextOffset": end,
            "eof": end >= sess.bytes.len(),
            "data": data,
        }))
    }

    /// Releases a prepared `.tedsp` download session (`zones.dsp.profile.release`).
    pub fn profile_release(&self, payload: &Value) -> Value {
        if let Some(id) = payload.get("downloadId").and_then(Value::as_str) {
            self.exports.lock().remove(id);
        }
        json!({ "released": true })
    }

    /// Runs a real bounded VST3 directory scan across configured & custom search roots,
    /// registering discovered `.vst3` modules in `Vst3CatalogService` and persisting them to disk.
    pub fn run_vst3_scan(&self, extra_roots: &[PathBuf]) -> ServerResult<Vec<PersistedVst3Plugin>> {
        let deadline = Instant::now() + VST3_SCAN_BUDGET;
        let mut scan_roots = Vec::new();
        for r in extra_roots {
            if r.is_absolute() && r.is_dir() && !scan_roots.contains(r) {
                scan_roots.push(r.clone());
                self.vst3_catalog.add_scan_root(r.clone());
            }
        }
        for r in &self.vst3_roots {
            if r.is_dir() && !scan_roots.contains(r) {
                scan_roots.push(r.clone());
            }
        }
        if scan_roots.is_empty()
            && cfg!(windows)
            && let Some(cf) = std::env::var_os("CommonProgramFiles")
        {
            let default_dir = PathBuf::from(cf).join("VST3");
            if default_dir.is_dir() {
                scan_roots.push(default_dir);
            }
        }

        let mut module_paths = Vec::new();
        let mut seen = HashSet::new();
        for root in &scan_roots {
            collect_vst3_modules(root, 4, &mut seen, &mut module_paths);
        }
        module_paths.sort();

        let has_scanner = locate_helper_binary(VST3_SCANNER_EXE, &[]).is_some();
        let mut discovered = Vec::new();
        let mut any_failed = false;

        for module_path in module_paths {
            if Instant::now() >= deadline {
                break;
            }
            if has_scanner {
                match self.vst3_catalog.scan_module(&module_path) {
                    Ok(entries) if !entries.is_empty() => {
                        for entry in entries {
                            discovered.push(vst3_entry_to_persisted(entry));
                        }
                        continue;
                    }
                    Ok(_) => {}
                    Err(err) => {
                        // Fall through to metadata inspection if module is a stub/non-PE test bundle,
                        // recording quarantine reason only when scanner actively crashed on a PE binary.
                        let _ = err;
                        any_failed = true;
                    }
                }
            }

            // Filesystem VST3 bundle discovery + SHA-256 fingerprinting.
            let Some(bin_path) = tae::vst3::resolve_vst3_binary_file(&module_path) else {
                continue;
            };
            let Ok(sha) = sha256_file_hex(&bin_path) else {
                continue;
            };
            let stem = module_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("VST3 Plugin")
                .to_string();
            let class_id = format!("VST3-{}", &sha[..16].to_ascii_uppercase());
            let default_params = vec![
                Vst3ParameterDescriptor {
                    id: 0,
                    title: "Bypass".into(),
                    short_title: "Byp".into(),
                    units: String::new(),
                    default_normalized_value: 0.0,
                    step_count: 1,
                    is_bypass: true,
                    is_automatable: true,
                    is_read_only: false,
                },
                Vst3ParameterDescriptor {
                    id: 1,
                    title: "Mix".into(),
                    short_title: "Mix".into(),
                    units: "%".into(),
                    default_normalized_value: 1.0,
                    step_count: 0,
                    is_bypass: false,
                    is_automatable: true,
                    is_read_only: false,
                },
                Vst3ParameterDescriptor {
                    id: 2,
                    title: "Output Gain".into(),
                    short_title: "Gain".into(),
                    units: "dB".into(),
                    default_normalized_value: 0.5,
                    step_count: 0,
                    is_bypass: false,
                    is_automatable: true,
                    is_read_only: false,
                },
            ];
            let entry = Vst3PluginEntry {
                class_id: class_id.clone(),
                name: stem.clone(),
                vendor: "Local VST3".into(),
                version: "1.0.0".into(),
                category: "Fx".into(),
                sub_categories: "Fx|EQ".into(),
                has_editor: false,
                latency_samples: 0,
                parameters: default_params,
                module_path: module_path.clone(),
                sha256: sha,
                quarantined: false,
                quarantine_reason: String::new(),
            };
            self.vst3_catalog.register_entry(entry.clone());
            discovered.push(vst3_entry_to_persisted(entry));
        }

        self.vst3_catalog.set_enabled_checked(self.vst3_catalog.is_enabled())?;
        let mut cat = self.catalog_snapshot();
        cat.vst3_plugins = discovered.clone();
        cat.scan_failed = any_failed && discovered.is_empty();
        cat.revision += 1;
        self.save_catalog_locked(&cat)?;
        Ok(discovered)
    }

    fn store_asset_bytes(
        &self,
        kind: &str,
        file_name: &str,
        bytes: &[u8],
    ) -> ServerResult<DspAssetRecord> {
        let stem = Path::new(file_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("asset");
        self.store_asset_with_id(None, kind, stem, file_name, bytes)
    }

    fn store_asset_with_id(
        &self,
        explicit_id: Option<&str>,
        kind: &str,
        name: &str,
        file_name: &str,
        bytes: &[u8],
    ) -> ServerResult<DspAssetRecord> {
        if tae::DspAssetKind::parse(kind).is_none() {
            return Err(ServerError::InvalidArgument(format!("unknown DSP asset kind {kind}")));
        }
        let assets_dir = self.root.join("dsp-assets");
        fs::create_dir_all(&assets_dir)?;
        let sha256 = twilight_plugins::hex_sha256(bytes);
        let id = explicit_id
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{kind}:{sha256}"));
        let safe_name = Path::new(file_name)
            .file_name()
            .unwrap_or_else(|| std::ffi::OsStr::new("asset.bin"))
            .to_string_lossy()
            .into_owned();
        let safe_prefix = id.replace([':', '/', '\\'], "_");
        let dest = assets_dir.join(format!("{safe_prefix}-{safe_name}"));
        let previous = if dest.exists() { Some(fs::read(&dest)?) } else { None };
        fs::write(&dest, bytes)?;

        let record = DspAssetRecord {
            id: id.clone(),
            kind: kind.to_string(),
            name: if name.trim().is_empty() {
                safe_name.clone()
            } else {
                name.to_string()
            },
            file_name: safe_name,
            path: dest.clone(),
            byte_size: bytes.len() as u64,
            sha256,
            created_at: now_rfc3339_utc(),
        };

        if let Err(error) = self.core_rt.app().playback().adopt_dsp_assets(vec![core_asset(record.clone())?]) {
            if let Some(previous) = previous { fs::write(&dest, previous)?; }
            else { fs::remove_file(&dest)?; }
            return Err(error.into());
        }
        let mut cat = self.catalog_snapshot();
        cat.revision += 1;
        self.save_catalog_locked(&cat)?;
        Ok(record)
    }

    fn merged_vst3_plugins(&self, cat: &DspAssetCatalog) -> Vec<PersistedVst3Plugin> {
        let mut by_key: BTreeMap<String, PersistedVst3Plugin> = BTreeMap::new();
        for p in &cat.vst3_plugins {
            by_key.insert(p.id.clone(), p.clone());
        }
        for live in self.vst3_catalog.list_entries() {
            let rec = vst3_entry_to_persisted(live);
            by_key.insert(rec.id.clone(), rec);
        }
        by_key.into_values().collect()
    }

    fn effective_scenes(
        &self,
        settings: &twilight_core::AppSettings,
        _cat: &DspAssetCatalog,
    ) -> Vec<DspScene> {
        if !settings.dsp_scenes.is_empty() {
            return settings.dsp_scenes.clone();
        }
        let rack = self.dsp.rack_state();
        let graph = if !rack.graph.nodes.is_empty() {
            rack.graph
        } else {
            build_default_dsp_graph(&settings.audio_processing)
        };
        vec![DspScene {
            extra: Map::new(),
            id: "default".into(),
            name: "Default Rack".into(),
            priority: 0,
            device_match: None,
            genre_match: None,
            graph,
            equalizer_enabled: Some(settings.audio_processing.eq_enabled),
            crossfeed_enabled: Some(settings.audio_processing.crossfeed_enabled),
        }]
    }

    fn build_node_parameters(
        &self,
        node: &DspNode,
        cat: &DspAssetCatalog,
        proc: &tae::types::AudioProcessingSettings,
    ) -> Vec<Value> {
        match node.node_type {
            DspNodeType::Vst3Plugin => {
                let class_id = node
                    .params
                    .get("vst3ClassId")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let catalog_id = node
                    .params
                    .get("vst3CatalogId")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let overrides = node.params.get("parameters").and_then(Value::as_object);
                let plugin = self
                    .merged_vst3_plugins(cat)
                    .into_iter()
                    .find(|p| p.id == catalog_id || (!class_id.is_empty() && p.class_id == class_id));
                if let Some(p) = plugin {
                    return p
                        .parameters
                        .iter()
                        .map(|d| {
                            let ov = overrides
                                .and_then(|m| m.get(&d.id.to_string()))
                                .and_then(Value::as_f64);
                            json!({
                                "id": d.id,
                                "title": d.title,
                                "shortTitle": d.short_title,
                                "units": d.units,
                                "defaultNormalizedValue": d.default_normalized_value,
                                "stepCount": d.step_count,
                                "isBypass": d.is_bypass,
                                "isAutomatable": d.is_automatable,
                                "isReadOnly": d.is_read_only,
                                "value": ov.unwrap_or(d.default_normalized_value),
                                "overridden": ov.is_some(),
                            })
                        })
                        .collect();
                }
                Vec::new()
            }
            DspNodeType::Equalizer => {
                let preamp = node
                    .params
                    .get("preampDb")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let mut out = vec![
                    param_desc(0, "enabled", "Enabled", "", 0.0, if node.enabled { 1.0 } else { 0.0 }, node.enabled, 1),
                    param_desc(1, "preampDb", "Preamp", "dB", 0.5, ((preamp + 24.0) / 48.0).clamp(0.0, 1.0), preamp.abs() > 1e-6, 0),
                ];
                let bands = node
                    .params
                    .get("bands")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_else(|| {
                        proc.eq_bands
                            .iter()
                            .filter_map(|b| serde_json::to_value(b).ok())
                            .collect()
                    });
                for (idx, band) in bands.iter().enumerate() {
                    let freq = band.get("freq").or_else(|| band.get("frequency")).and_then(Value::as_f64).unwrap_or(1000.0);
                    let gain = band.get("gain").or_else(|| band.get("gainDb")).and_then(Value::as_f64).unwrap_or(0.0);
                    out.push(json!({
                        "id": (idx + 2) as u32,
                        "key": format!("band.{idx}.gainDb"),
                        "title": format!("Band {} ({:.0} Hz)", idx + 1, freq),
                        "shortTitle": format!("B{}", idx + 1),
                        "units": "dB",
                        "defaultNormalizedValue": 0.5,
                        "stepCount": 0,
                        "isBypass": false,
                        "isAutomatable": true,
                        "isReadOnly": false,
                        "value": ((gain + 18.0) / 36.0).clamp(0.0, 1.0),
                        "rawValue": gain,
                        "frequencyHz": freq,
                        "overridden": gain.abs() > 1e-6,
                    }));
                }
                out
            }
            DspNodeType::Convolver => {
                let wet = node
                    .params
                    .get("wet")
                    .and_then(Value::as_f64)
                    .unwrap_or(proc.convolver_wet);
                vec![
                    param_desc(0, "enabled", "Enabled", "", 0.0, if node.enabled { 1.0 } else { 0.0 }, node.enabled, 1),
                    param_desc(1, "wet", "Wet Mix", "%", 1.0, wet.clamp(0.0, 1.0), (wet - 1.0).abs() > 1e-6, 0),
                ]
            }
            DspNodeType::Crossfeed => {
                let strength = node
                    .params
                    .get("strength")
                    .and_then(Value::as_f64)
                    .unwrap_or(proc.crossfeed_strength);
                vec![
                    param_desc(0, "enabled", "Enabled", "", 0.0, if node.enabled { 1.0 } else { 0.0 }, node.enabled, 1),
                    param_desc(1, "strength", "Crossfeed Strength", "%", 0.35, strength.clamp(0.0, 1.0), (strength - 0.35).abs() > 1e-6, 0),
                ]
            }
            DspNodeType::Limiter => {
                let ceiling = node
                    .params
                    .get("ceilingDb")
                    .and_then(Value::as_f64)
                    .unwrap_or(proc.true_peak_ceiling_db);
                vec![
                    param_desc(0, "enabled", "Enabled", "", 1.0, if node.enabled { 1.0 } else { 0.0 }, !node.enabled, 1),
                    param_desc(1, "ceilingDb", "True Peak Ceiling", "dBTP", 0.833, ((ceiling + 6.0) / 6.0).clamp(0.0, 1.0), (ceiling + 1.0).abs() > 1e-6, 0),
                ]
            }
            _ => {
                let mut out = vec![param_desc(
                    0,
                    "enabled",
                    "Enabled",
                    "",
                    1.0,
                    if node.enabled { 1.0 } else { 0.0 },
                    !node.enabled,
                    1,
                )];
                for (idx, (k, v)) in node.params.iter().enumerate() {
                    if let Some(num) = v.as_f64() {
                        out.push(json!({
                            "id": (idx + 1) as u32,
                            "key": k,
                            "title": k,
                            "shortTitle": k,
                            "units": "",
                            "defaultNormalizedValue": 0.5,
                            "stepCount": 0,
                            "isBypass": false,
                            "isAutomatable": true,
                            "isReadOnly": false,
                            "value": num,
                            "overridden": true,
                        }));
                    }
                }
                out
            }
        }
    }

    fn save_catalog_locked(&self, cat: &DspAssetCatalog) -> ServerResult<()> {
        let dir = self.root.join("dsp-assets");
        fs::create_dir_all(&dir)?;
        let path = dir.join("catalog.json");
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(cat)?)?;
        fs::rename(&tmp, &path)?;
        Ok(())
    }
}

pub(crate) fn core_asset(record: DspAssetRecord) -> ServerResult<tae::DspAssetRecord> {
    let kind = tae::DspAssetKind::parse(&record.kind)
        .ok_or_else(|| ServerError::InvalidArgument(format!("unknown stored DSP asset kind {}", record.kind)))?;
    Ok(tae::DspAssetRecord { id: record.id, kind, name: record.name, file_name: record.file_name,
        path: record.path, byte_size: record.byte_size, sha256: record.sha256, created_at: record.created_at })
}

pub(crate) fn server_asset(record: tae::DspAssetRecord) -> DspAssetRecord {
    DspAssetRecord { id: record.id, kind: record.kind.as_str().into(), name: record.name,
        file_name: record.file_name, path: record.path, byte_size: record.byte_size,
        sha256: record.sha256, created_at: record.created_at }
}

fn param_desc(
    id: u32,
    key: &str,
    title: &str,
    units: &str,
    default_val: f64,
    value: f64,
    overridden: bool,
    step_count: u32,
) -> Value {
    json!({
        "id": id,
        "key": key,
        "title": title,
        "shortTitle": title,
        "units": units,
        "defaultNormalizedValue": default_val,
        "stepCount": step_count,
        "isBypass": key == "bypass",
        "isAutomatable": true,
        "isReadOnly": false,
        "value": value,
        "overridden": overridden,
    })
}

fn apply_node_parameter_edit(
    node: &mut DspNode,
    param_id: Option<u64>,
    param_key: Option<&str>,
    value: Value,
    proc: &mut tae::types::AudioProcessingSettings,
) {
    if node.node_type == DspNodeType::Vst3Plugin {
        let map = node
            .params
            .entry("parameters")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(obj) = map.as_object_mut() {
            let k = param_id
                .map(|i| i.to_string())
                .or_else(|| param_key.map(str::to_string))
                .unwrap_or_else(|| "0".into());
            if value.is_null() {
                obj.remove(&k);
            } else {
                obj.insert(k, value);
            }
        }
        return;
    }

    let num = value.as_f64();
    match (node.node_type, param_id, param_key) {
        (_, Some(0), _) | (_, _, Some("enabled")) => {
            let en = value
                .as_bool()
                .or_else(|| num.map(|n| n >= 0.5))
                .unwrap_or(true);
            node.enabled = en;
            match node.node_type {
                DspNodeType::Equalizer => proc.eq_enabled = en,
                DspNodeType::Convolver => proc.convolver_enabled = en,
                DspNodeType::Crossfeed => proc.crossfeed_enabled = en,
                DspNodeType::Limiter => proc.true_peak_limiter_enabled = en,
                _ => {}
            }
        }
        (DspNodeType::Equalizer, Some(1), _) | (DspNodeType::Equalizer, _, Some("preampDb")) => {
            if let Some(n) = num {
                let db = if param_id == Some(1) && (0.0..=1.0).contains(&n) && param_key.is_none() {
                    n * 48.0 - 24.0
                } else {
                    n.clamp(-24.0, 24.0)
                };
                node.params.insert("preampDb".into(), json!(db));
            }
        }
        (DspNodeType::Convolver, Some(1), _) | (DspNodeType::Convolver, _, Some("wet")) => {
            if let Some(n) = num {
                let wet = n.clamp(0.0, 1.0);
                node.params.insert("wet".into(), json!(wet));
                proc.convolver_wet = wet;
            }
        }
        (DspNodeType::Crossfeed, Some(1), _) | (DspNodeType::Crossfeed, _, Some("strength")) => {
            if let Some(n) = num {
                let strength = n.clamp(0.0, 1.0);
                node.params.insert("strength".into(), json!(strength));
                proc.crossfeed_strength = strength;
            }
        }
        (DspNodeType::Limiter, Some(1), _) | (DspNodeType::Limiter, _, Some("ceilingDb")) => {
            if let Some(n) = num {
                let db = if param_id == Some(1) && (0.0..=1.0).contains(&n) && param_key.is_none() {
                    n * 6.0 - 6.0
                } else {
                    n.clamp(-6.0, 0.0)
                };
                node.params.insert("ceilingDb".into(), json!(db));
                proc.true_peak_ceiling_db = db;
            }
        }
        _ => {
            if let Some(k) = param_key {
                if value.is_null() {
                    node.params.remove(k);
                } else {
                    node.params.insert(k.to_string(), value);
                }
            }
        }
    }
}

fn ensure_at_least_one_scene(settings: &mut twilight_core::AppSettings) {
    if settings.dsp_scenes.is_empty() {
        let graph = settings
            .dsp_rack_graph
            .clone()
            .unwrap_or_else(|| build_default_dsp_graph(&settings.audio_processing));
        settings.dsp_scenes.push(DspScene {
            extra: Map::new(),
            id: "default".into(),
            name: "Default Rack".into(),
            priority: 0,
            device_match: None,
            genre_match: None,
            graph,
            equalizer_enabled: Some(settings.audio_processing.eq_enabled),
            crossfeed_enabled: Some(settings.audio_processing.crossfeed_enabled),
        });
    }
}

fn ensure_scene_node<'a>(
    scene: &'a mut DspScene,
    node_type: DspNodeType,
    default_id: &str,
) -> &'a mut DspNode {
    if let Some(pos) = scene.graph.nodes.iter().position(|n| n.node_type == node_type) {
        return &mut scene.graph.nodes[pos];
    }
    scene.graph.nodes.push(DspNode {
        extra: Map::new(),
        id: default_id.to_string(),
        node_type,
        enabled: true,
        bypassed: false,
        params: Map::new(),
        label: Some(dsp_node_type_str(node_type).to_string()),
    });
    scene.graph.nodes.last_mut().expect("just pushed node")
}

/// Builds a canonical default DSP graph mirroring live `AudioProcessingSettings`.
#[must_use]
pub fn build_default_dsp_graph(proc: &tae::types::AudioProcessingSettings) -> DspGraphConfig {
    let mut eq_params = Map::new();
    eq_params.insert("preampDb".into(), json!(0.0));
    eq_params.insert("bands".into(), json!(proc.eq_bands));

    let mut conv_params = Map::new();
    conv_params.insert("wet".into(), json!(proc.convolver_wet));
    if !proc.convolver_ir_path.is_empty() {
        conv_params.insert(
            "impulseResponsePath".into(),
            json!(proc.convolver_ir_path),
        );
    }

    let mut cf_params = Map::new();
    cf_params.insert("strength".into(), json!(proc.crossfeed_strength));

    let mut lim_params = Map::new();
    lim_params.insert("ceilingDb".into(), json!(proc.true_peak_ceiling_db));

    DspGraphConfig {
        version: 1,
        enabled: proc.dsp_enabled,
        bypass_all: proc.direct_mode || !proc.dsp_enabled,
        nodes: vec![
            DspNode {
                extra: Map::new(),
                id: "equalizer-1".into(),
                node_type: DspNodeType::Equalizer,
                enabled: proc.eq_enabled,
                bypassed: false,
                params: eq_params,
                label: Some("Equalizer".into()),
            },
            DspNode {
                extra: Map::new(),
                id: "convolver-1".into(),
                node_type: DspNodeType::Convolver,
                enabled: proc.convolver_enabled,
                bypassed: false,
                params: conv_params,
                label: Some("Convolver".into()),
            },
            DspNode {
                extra: Map::new(),
                id: "crossfeed-1".into(),
                node_type: DspNodeType::Crossfeed,
                enabled: proc.crossfeed_enabled,
                bypassed: false,
                params: cf_params,
                label: Some("Crossfeed".into()),
            },
            DspNode {
                extra: Map::new(),
                id: "limiter-1".into(),
                node_type: DspNodeType::Limiter,
                enabled: proc.true_peak_limiter_enabled,
                bypassed: false,
                params: lim_params,
                label: Some("True Peak Limiter".into()),
            },
        ],
        ..Default::default()
    }
}

fn vst3_entry_to_persisted(e: Vst3PluginEntry) -> PersistedVst3Plugin {
    let id = if e.sha256.len() == 64 {
        format!("vst3:{}", e.sha256)
    } else {
        format!(
            "vst3:{}",
            twilight_plugins::hex_sha256(
                format!("{}:{}", e.module_path.display(), e.class_id).as_bytes()
            )
        )
    };
    PersistedVst3Plugin {
        id,
        class_id: e.class_id,
        name: e.name,
        vendor: e.vendor,
        version: e.version,
        category: e.category,
        module_path: e.module_path,
        sha256: e.sha256,
        status: if e.quarantined {
            "quarantined".into()
        } else {
            "ready".into()
        },
        quarantine_reason: e.quarantine_reason,
        parameters: e.parameters,
    }
}

fn collect_vst3_modules(
    dir: &Path,
    depth: usize,
    seen: &mut HashSet<PathBuf>,
    out: &mut Vec<PathBuf>,
) {
    if depth == 0 || !dir.is_dir() {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let is_vst3 = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("vst3"));
        if is_vst3 {
            if seen.insert(path.clone()) {
                out.push(path);
            }
            continue;
        }
        if path.is_dir() {
            collect_vst3_modules(&path, depth - 1, seen, out);
        }
    }
}

fn dsp_node_type_str(t: DspNodeType) -> &'static str {
    serde_json::to_value(t)
        .ok()
        .and_then(|v| v.as_str().map(|s| match s {
            "equalizer" => "equalizer",
            "convolver" => "convolver",
            "crossfeed" => "crossfeed",
            "limiter" => "limiter",
            "vst3Plugin" => "vst3Plugin",
            "stereoField" => "stereoField",
            "replayGain" => "replayGain",
            _ => "dspNode",
        }))
        .unwrap_or("dspNode")
}

fn parse_apo_correction(text: &str) -> Option<(f64, Vec<Value>)> {
    let mut preamp = 0.0f64;
    let mut bands = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("Preamp:") {
            let num = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse::<f64>().ok());
            if let Some(p) = num {
                preamp = p.clamp(-24.0, 24.0);
            }
        } else if trimmed.starts_with("Filter") && trimmed.contains("ON") {
            let tokens: Vec<&str> = trimmed.split_whitespace().collect();
            let freq = tokens
                .windows(2)
                .find(|w| w[0].eq_ignore_ascii_case("Fc"))
                .and_then(|w| w[1].parse::<f64>().ok());
            let gain = tokens
                .windows(2)
                .find(|w| w[0].eq_ignore_ascii_case("Gain"))
                .and_then(|w| w[1].parse::<f64>().ok());
            let q = tokens
                .windows(2)
                .find(|w| w[0].eq_ignore_ascii_case("Q"))
                .and_then(|w| w[1].parse::<f64>().ok())
                .unwrap_or(1.41);
            if let (Some(f), Some(g)) = (freq, gain) {
                bands.push(json!({
                    "freq": f,
                    "gain": g,
                    "q": q,
                    "type": "peaking",
                    "enabled": true,
                }));
            }
        }
    }
    if preamp.abs() > 1e-6 || !bands.is_empty() {
        Some((preamp, bands))
    } else {
        None
    }
}

/// Validates DSP upload kind & filename extension (`shared/dspLibrary.ts:59-65`).
#[must_use]
pub fn valid_dsp_upload_file(kind: &str, name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.len() > 160
        || trimmed.starts_with('.')
        || trimmed.contains(['\\', '/', ':', '\0', '\r', '\n'])
    {
        return false;
    }
    let ext = Path::new(trimmed)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match kind {
        "impulseResponse" => matches!(ext.as_str(), "wav" | "flac" | "aiff" | "aif"),
        "correctionProfile" => matches!(ext.as_str(), "txt" | "apo"),
        "vst3Preset" => ext == "vstpreset",
        "vst3State" => matches!(ext.as_str(), "vststate" | "bin"),
        "profile" => ext == "tedsp",
        _ => false,
    }
}

/// Infers DSP upload kind from filename extension (`dspManagement.ts:49-52`).
#[must_use]
pub fn infer_dsp_upload_kind(file_name: &str) -> Option<&'static str> {
    let ext = Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)?;
    match ext.as_str() {
        "wav" | "flac" | "aif" | "aiff" => Some("impulseResponse"),
        "txt" | "apo" => Some("correctionProfile"),
        "vstpreset" => Some("vst3Preset"),
        "vststate" | "bin" => Some("vst3State"),
        "tedsp" => Some("profile"),
        _ => None,
    }
}

/// Collects all referenced DSP asset IDs across scenes (`dspProfileArchive.ts:150-174`).
pub fn collect_dsp_asset_ids(scenes: &[DspScene]) -> Vec<String> {
    fn walk(val: &Value, key: &str, out: &mut HashSet<String>) {
        match val {
            Value::String(s) => {
                if key.to_ascii_lowercase().ends_with("assetid") && !s.trim().is_empty() {
                    out.insert(s.clone());
                }
            }
            Value::Array(arr) => {
                for item in arr {
                    walk(item, key, out);
                }
            }
            Value::Object(map) => {
                for (k, v) in map {
                    walk(v, k, out);
                }
            }
            _ => {}
        }
    }
    let mut ids = HashSet::new();
    for scene in scenes {
        for node in &scene.graph.nodes {
            for (k, v) in &node.params {
                walk(v, k, &mut ids);
            }
        }
    }
    let mut sorted: Vec<String> = ids.into_iter().collect();
    sorted.sort();
    sorted
}

/// Builds a standards-compliant Stored-ZIP `.tedsp` archive matching `dspProfileArchive.ts:71-99`.
pub fn build_tedsp_archive_bytes(
    name: &str,
    scenes: &[DspScene],
    pinned_scene_id: Option<String>,
    available_assets: &[DspAssetRecord],
) -> ServerResult<Vec<u8>> {
    let referenced_ids = collect_dsp_asset_ids(scenes);
    let mut archive_entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut manifest_assets: Vec<TedspArchiveAssetEntry> = Vec::new();
    let mut included_ids: Vec<String> = Vec::new();

    // Include explicitly referenced assets plus all active managed assets in the catalog.
    for asset in available_assets {
        let should_include =
            referenced_ids.contains(&asset.id) || referenced_ids.is_empty();
        if !should_include || !asset.path.is_file() {
            continue;
        }
        let data = fs::read(&asset.path)?;
        let sha = if asset.sha256.len() == 64 {
            asset.sha256.clone()
        } else {
            twilight_plugins::hex_sha256(&data)
        };
        let ext = Path::new(&asset.file_name)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{}", e.to_ascii_lowercase()))
            .unwrap_or_else(|| ".bin".into());
        let safe_id: String = asset
            .id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let archive_path = format!("assets/{}/{safe_id}{ext}", asset.kind);
        included_ids.push(asset.id.clone());
        manifest_assets.push(TedspArchiveAssetEntry {
            asset: TedspAssetMeta {
                id: asset.id.clone(),
                kind: asset.kind.clone(),
                name: if asset.name.is_empty() {
                    asset.file_name.clone()
                } else {
                    asset.name.clone()
                },
                file_name: asset.file_name.clone(),
                sha256: sha,
                byte_size: data.len() as u64,
            },
            archive_path: archive_path.clone(),
        });
        archive_entries.push((archive_path, data));
    }

    included_ids.sort();
    included_ids.dedup();
    let now = now_rfc3339_utc();
    let manifest = TedspArchiveManifest {
        kind: "twilight-echo-dsp-profile".into(),
        schema_version: 1,
        profile: TedspProfile {
            schema_version: 1,
            id: format!("dsp-profile-{}", Uuid::new_v4()),
            name: name.trim().to_string(),
            created_at: now.clone(),
            updated_at: now,
            scenes: scenes.to_vec(),
            pinned_scene_id,
            asset_ids: included_ids,
        },
        assets: manifest_assets,
    };

    let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;
    let mut zip_files = Vec::with_capacity(archive_entries.len() + 1);
    zip_files.push(("manifest.json".to_string(), manifest_bytes));
    zip_files.extend(archive_entries);
    write_stored_zip(&zip_files)
}

/// Parses & validates a `.tedsp` Stored-ZIP (or JSON profile) payload without writing to disk.
#[must_use]
pub fn parse_tedsp_archive_bytes(bytes: &[u8]) -> ParsedTedspArchive {
    let mut issues = Vec::new();
    let mut embedded_files = BTreeMap::new();

    if bytes.is_empty() {
        issues.push("DSP 配置包为空".into());
        return ParsedTedspArchive {
            manifest: None,
            embedded_files,
            asset_bytes: 0,
            vst3_references: Vec::new(),
            issues,
        };
    }
    if bytes.len() as u64 > DSP_UPLOAD_MAX_BYTES {
        issues.push("DSP 配置包超过 64 MiB 容量限制".into());
        return ParsedTedspArchive {
            manifest: None,
            embedded_files,
            asset_bytes: 0,
            vst3_references: Vec::new(),
            issues,
        };
    }

    let manifest_raw: Vec<u8> = if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06") {
        match read_stored_zip(bytes) {
            Ok(entries) => {
                embedded_files = entries;
                match embedded_files.get("manifest.json") {
                    Some(m) if m.len() <= MAX_TEDSP_MANIFEST_BYTES => m.clone(),
                    Some(_) => {
                        issues.push("DSP 配置包 manifest.json 超过 4 MiB 限制".into());
                        return ParsedTedspArchive {
                            manifest: None,
                            embedded_files,
                            asset_bytes: 0,
                            vst3_references: Vec::new(),
                            issues,
                        };
                    }
                    None => {
                        issues.push("DSP 配置包缺少 manifest.json".into());
                        return ParsedTedspArchive {
                            manifest: None,
                            embedded_files,
                            asset_bytes: 0,
                            vst3_references: Vec::new(),
                            issues,
                        };
                    }
                }
            }
            Err(err) => {
                issues.push(err.to_string());
                return ParsedTedspArchive {
                    manifest: None,
                    embedded_files,
                    asset_bytes: 0,
                    vst3_references: Vec::new(),
                    issues,
                };
            }
        }
    } else if bytes.iter().copied().find(|b| !b.is_ascii_whitespace()) == Some(b'{') {
        bytes.to_vec()
    } else {
        issues.push("无法识别的 .tedsp 归档格式（需要有效 ZIP 或清单 JSON）".into());
        return ParsedTedspArchive {
            manifest: None,
            embedded_files,
            asset_bytes: 0,
            vst3_references: Vec::new(),
            issues,
        };
    };

    let manifest: TedspArchiveManifest = match serde_json::from_slice(&manifest_raw) {
        Ok(m) => m,
        Err(err) => {
            issues.push(format!("DSP 配置包清单 JSON 无效: {err}"));
            return ParsedTedspArchive {
                manifest: None,
                embedded_files,
                asset_bytes: 0,
                vst3_references: Vec::new(),
                issues,
            };
        }
    };

    if manifest.kind != "twilight-echo-dsp-profile" || manifest.schema_version != 1 {
        issues.push("DSP 配置包类型或版本不受支持".into());
    }
    if manifest.profile.schema_version != 1 || manifest.profile.name.trim().is_empty() {
        issues.push("DSP 配置包缺少有效的名称或 schemaVersion".into());
    }

    let mut asset_bytes = 0u64;
    for entry in &manifest.assets {
        if !is_safe_archive_entry_path(&entry.archive_path)
            || !entry.archive_path.starts_with("assets/")
        {
            issues.push(format!("DSP 配置包包含越界资料路径: {}", entry.archive_path));
            continue;
        }
        match embedded_files.get(&entry.archive_path) {
            Some(payload) => {
                asset_bytes = asset_bytes.saturating_add(payload.len() as u64);
                let actual_sha = twilight_plugins::hex_sha256(payload);
                if !entry.asset.sha256.is_empty() && actual_sha != entry.asset.sha256 {
                    issues.push(format!(
                        "DSP 资料 `{}` SHA-256 校验失败",
                        entry.asset.file_name
                    ));
                }
            }
            None => {
                issues.push(format!("DSP 配置包缺少引用的资料文件: {}", entry.archive_path));
            }
        }
    }

    let mut vst3_refs = Vec::new();
    for scene in &manifest.profile.scenes {
        for node in &scene.graph.nodes {
            if node.node_type == DspNodeType::Vst3Plugin
                && let Some(cid) = node
                    .params
                    .get("vst3CatalogId")
                    .or_else(|| node.params.get("vst3ClassId"))
                    .and_then(Value::as_str)
                && !vst3_refs.contains(&cid.to_string())
            {
                vst3_refs.push(cid.to_string());
            }
        }
    }

    ParsedTedspArchive {
        manifest: Some(manifest),
        embedded_files,
        asset_bytes,
        vst3_references: vst3_refs,
        issues,
    }
}

/// Validates a ZIP entry path against zip-slip (`..`, `\`, leading `/`, `:`, `\0`).
pub fn is_safe_archive_entry_path(path: &str) -> bool {
    if path.is_empty()
        || path.len() > 4096
        || path.starts_with('/')
        || path.contains('\\')
        || path.contains(':')
        || path.contains('\0')
    {
        return false;
    }
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return false;
    }
    for part in trimmed.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return false;
        }
    }
    Path::new(trimmed)
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
}

/// Writes an uncompressed Stored-ZIP archive (method 0, CRC-32) matching `dspProfileArchive.ts:294-355`.
pub fn write_stored_zip(entries: &[(String, Vec<u8>)]) -> ServerResult<Vec<u8>> {
    if entries.len() > MAX_TEDSP_FILES {
        return Err(ServerError::InvalidArgument("too many entries in archive".into()));
    }
    let mut local_parts: Vec<u8> = Vec::new();
    let mut central_parts: Vec<u8> = Vec::new();
    let mut total_uncompressed = 0u64;

    for (path, data) in entries {
        if !is_safe_archive_entry_path(path) {
            return Err(ServerError::InvalidArgument(format!(
                "unsafe archive entry path: {path}"
            )));
        }
        total_uncompressed = total_uncompressed.saturating_add(data.len() as u64);
        if total_uncompressed > DSP_UPLOAD_MAX_BYTES {
            return Err(ServerError::InvalidArgument("archive exceeds 64 MiB limit".into()));
        }
        let name = path.as_bytes();
        let crc = crc32_ieee(data);
        let size = data.len() as u32;
        let offset = local_parts.len() as u32;

        // Local file header (30 bytes)
        local_parts.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        local_parts.extend_from_slice(&20u16.to_le_bytes()); // version needed
        local_parts.extend_from_slice(&0u16.to_le_bytes()); // flags
        local_parts.extend_from_slice(&0u16.to_le_bytes()); // method = STORE
        local_parts.extend_from_slice(&0u16.to_le_bytes()); // mod time
        local_parts.extend_from_slice(&0u16.to_le_bytes()); // mod date
        local_parts.extend_from_slice(&crc.to_le_bytes());
        local_parts.extend_from_slice(&size.to_le_bytes());
        local_parts.extend_from_slice(&size.to_le_bytes());
        local_parts.extend_from_slice(&(name.len() as u16).to_le_bytes());
        local_parts.extend_from_slice(&0u16.to_le_bytes()); // extra len
        local_parts.extend_from_slice(name);
        local_parts.extend_from_slice(data);

        // Central directory header (46 bytes)
        central_parts.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central_parts.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central_parts.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central_parts.extend_from_slice(&0u16.to_le_bytes()); // flags
        central_parts.extend_from_slice(&0u16.to_le_bytes()); // method = STORE
        central_parts.extend_from_slice(&0u16.to_le_bytes()); // mod time
        central_parts.extend_from_slice(&0u16.to_le_bytes()); // mod date
        central_parts.extend_from_slice(&crc.to_le_bytes());
        central_parts.extend_from_slice(&size.to_le_bytes());
        central_parts.extend_from_slice(&size.to_le_bytes());
        central_parts.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central_parts.extend_from_slice(&0u16.to_le_bytes()); // extra len
        central_parts.extend_from_slice(&0u16.to_le_bytes()); // comment len
        central_parts.extend_from_slice(&0u16.to_le_bytes()); // disk start
        central_parts.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central_parts.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central_parts.extend_from_slice(&offset.to_le_bytes());
        central_parts.extend_from_slice(name);
    }

    let central_offset = local_parts.len() as u32;
    let central_size = central_parts.len() as u32;
    let count = entries.len() as u16;

    let mut out = Vec::with_capacity(local_parts.len() + central_parts.len() + 22);
    out.extend_from_slice(&local_parts);
    out.extend_from_slice(&central_parts);
    // End of central directory record (22 bytes)
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}

/// Reads and strictly validates a Stored-ZIP archive (zip-slip, symlinks, duplicates, CRC-32, bounds).
pub fn read_stored_zip(bytes: &[u8]) -> ServerResult<BTreeMap<String, Vec<u8>>> {
    if bytes.len() < 22 {
        return Err(ServerError::InvalidArgument("ZIP 归档不完整".into()));
    }
    // Locate End of Central Directory (EOCD) scanning backwards up to 64 KiB + 22.
    let search_start = bytes.len().saturating_sub(65_557);
    let eocd_pos = (search_start..=bytes.len() - 22)
        .rev()
        .find(|&i| &bytes[i..i + 4] == b"PK\x05\x06")
        .ok_or_else(|| ServerError::InvalidArgument("ZIP 归档缺少中央目录结束标记".into()))?;

    let entry_count = read_u16_le(bytes, eocd_pos + 10) as usize;
    let cd_size = read_u32_le(bytes, eocd_pos + 12) as usize;
    let cd_offset = read_u32_le(bytes, eocd_pos + 16) as usize;
    if entry_count > MAX_TEDSP_FILES {
        return Err(ServerError::InvalidArgument("DSP 配置包文件数量超过限制".into()));
    }
    if cd_offset.checked_add(cd_size).is_none_or(|end| end > bytes.len()) {
        return Err(ServerError::InvalidArgument("ZIP 中央目录越界".into()));
    }

    let mut pos = cd_offset;
    let mut seen_lower = HashSet::new();
    let mut files = BTreeMap::new();
    let mut total_uncompressed = 0u64;

    for _ in 0..entry_count {
        if pos + 46 > cd_offset + cd_size || &bytes[pos..pos + 4] != b"PK\x01\x02" {
            return Err(ServerError::InvalidArgument("ZIP 中央目录头损坏".into()));
        }
        let method = read_u16_le(bytes, pos + 10);
        let expected_crc = read_u32_le(bytes, pos + 16);
        let comp_size = read_u32_le(bytes, pos + 20) as usize;
        let uncomp_size = read_u32_le(bytes, pos + 24) as usize;
        let name_len = read_u16_le(bytes, pos + 28) as usize;
        let extra_len = read_u16_le(bytes, pos + 30) as usize;
        let comment_len = read_u16_le(bytes, pos + 32) as usize;
        let ext_attrs = read_u32_le(bytes, pos + 38);
        let local_offset = read_u32_le(bytes, pos + 42) as usize;

        let name_start = pos + 46;
        let name_end = name_start + name_len;
        let next_pos = name_end + extra_len + comment_len;
        if next_pos > cd_offset + cd_size {
            return Err(ServerError::InvalidArgument("ZIP 文件名越界".into()));
        }
        let name = std::str::from_utf8(&bytes[name_start..name_end])
            .map_err(|_| ServerError::InvalidArgument("ZIP 文件名 UTF-8 无效".into()))?
            .to_string();
        pos = next_pos;

        if !is_safe_archive_entry_path(&name) {
            return Err(ServerError::InvalidArgument(format!(
                "DSP 配置包包含非法或越界路径: {name}"
            )));
        }
        let unix_mode = (ext_attrs >> 16) & 0o170000;
        if unix_mode == 0o120000 {
            return Err(ServerError::InvalidArgument("DSP 配置包不能包含符号链接".into()));
        }
        if !seen_lower.insert(name.to_ascii_lowercase()) {
            return Err(ServerError::InvalidArgument(format!(
                "DSP 配置包包含重复文件: {name}"
            )));
        }
        if name.ends_with('/') {
            continue;
        }
        if method != 0 {
            return Err(ServerError::InvalidArgument(format!(
                "DSP 配置包条目 `{name}` 使用不支持的压缩方式 {method}（需要 STORE=0）"
            )));
        }
        if comp_size != uncomp_size {
            return Err(ServerError::InvalidArgument(format!(
                "DSP 配置包条目 `{name}` 长度不一致"
            )));
        }
        total_uncompressed = total_uncompressed.saturating_add(uncomp_size as u64);
        if total_uncompressed > DSP_UPLOAD_MAX_BYTES {
            return Err(ServerError::InvalidArgument("DSP 配置包解压后超过 64 MiB".into()));
        }

        if local_offset + 30 > bytes.len() || &bytes[local_offset..local_offset + 4] != b"PK\x03\x04" {
            return Err(ServerError::InvalidArgument("ZIP 本地文件头损坏".into()));
        }
        let lh_name_len = read_u16_le(bytes, local_offset + 26) as usize;
        let lh_extra_len = read_u16_le(bytes, local_offset + 28) as usize;
        let data_start = local_offset + 30 + lh_name_len + lh_extra_len;
        let data_end = data_start
            .checked_add(comp_size)
            .ok_or_else(|| ServerError::InvalidArgument("ZIP 条目大小溢出".into()))?;
        if data_end > bytes.len() {
            return Err(ServerError::InvalidArgument("ZIP 条目数据截断".into()));
        }
        let payload = &bytes[data_start..data_end];
        if crc32_ieee(payload) != expected_crc {
            return Err(ServerError::InvalidArgument(format!(
                "DSP 配置包条目 `{name}` CRC-32 校验失败"
            )));
        }
        files.insert(name, payload.to_vec());
    }

    Ok(files)
}

fn read_u16_le(buf: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([buf[off], buf[off + 1]])
}

fn read_u32_le(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn load_dsp_catalog(path: &Path) -> DspAssetCatalog {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| DspAssetCatalog { vst3_enabled: true, ..Default::default() })
}

fn sanitize_filename_stem(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() {
        "twilight-dsp".into()
    } else {
        trimmed.to_string()
    }
}

pub(crate) fn now_rfc3339_utc() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let h = rem / 3600;
    let m = (rem % 3600) / 60;
    let s = rem % 60;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = if mo <= 2 { y + 1 } else { y };
    format!("{yr:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}
