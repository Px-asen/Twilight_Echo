//! Original DSP library protocol over the desktop's actual zone racks and asset libraries.
use super::*;
use crate::hub::hub_zones::ZoneDspConfig;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{
    collections::HashMap,
    path::PathBuf,
    time::{Duration, Instant},
};
use tae::{DspAssetKind, DspAssetRecord, DspScene};

#[path = "remote_protocol_dsp_controls.rs"]
mod controls;
#[path = "remote_protocol_dsp_edits.rs"]
mod edits;
#[path = "remote_protocol_dsp_profiles.rs"]
mod profiles;
pub(super) const QUERIES: &[&str] = &[
    "zones.dsp.library",
    "zones.dsp.parameters",
    "zones.dsp.profile.chunk",
    "zones.dsp",
    "audio.dsp",
    "audio.dsp.status",
];
pub(super) const COMMANDS: &[&str] = &[
    "zones.dsp.library.edit",
    "zones.dsp.upload.begin",
    "zones.dsp.upload.chunk",
    "zones.dsp.upload.commit",
    "zones.dsp.upload.cancel",
    "zones.dsp.profile.preview",
    "zones.dsp.profile.import",
    "zones.dsp.profile.export",
    "zones.dsp.profile.release",
    "zones.dsp.edit",
    "audio.dsp.edit",
];
pub(super) fn scoped(name: &str) -> bool {
    COMMANDS.contains(&name) && !matches!(name, "zones.dsp.edit" | "audio.dsp.edit")
}
const MAX_BYTES: u64 = 64 * 1024 * 1024;
struct Revision {
    value: Value,
    number: u64,
}
struct Preview {
    owner: String,
    zone: String,
    upload: String,
    revision: u64,
    scenes: Vec<DspScene>,
    assets: Vec<DspAssetRecord>,
    issues: Vec<String>,
    expires: Instant,
    _root: tempfile::TempDir,
}
struct Download {
    owner: String,
    zone: String,
    bytes: Vec<u8>,
    expires: Instant,
}
#[derive(Default)]
pub(crate) struct State {
    uploads: transfers::Uploads,
    revisions: HashMap<String, Revision>,
    previews: HashMap<String, Preview>,
    downloads: HashMap<String, Download>,
    scanning: bool,
    scan_failed: bool,
}
impl State {
    pub(crate) fn clear(&mut self) {
        self.uploads.clear();
        self.previews.clear();
        self.downloads.clear();
    }
    pub(crate) fn disconnect(&mut self, owner: &str) {
        self.uploads.disconnect(owner);
        self.previews.retain(|_, v| v.owner != owner);
        self.downloads.retain(|_, v| v.owner != owner);
    }
    pub(crate) fn expire(&mut self) {
        self.uploads.expire();
        let now = Instant::now();
        self.previews.retain(|_, v| v.expires > now);
        self.downloads.retain(|_, v| v.expires > now);
    }
    fn revision(&mut self, zone: &str, value: Value) -> u64 {
        let r = self
            .revisions
            .entry(zone.into())
            .or_insert_with(|| Revision {
                value: value.clone(),
                number: 1,
            });
        if r.value != value {
            r.number += 1;
            r.value = value;
        }
        r.number
    }
}

#[cfg(test)]
#[path = "remote_protocol_dsp_tests.rs"]
mod tests;
fn fail(_: impl std::fmt::Display) -> Failure {
    Failure("FAILED")
}
fn string<'a>(p: &'a Value, key: &str, max: usize) -> Result<&'a str> {
    let s = text(&p[key], max)?;
    if s.trim().is_empty() || s.contains(['\r', '\n']) {
        Err(Failure("INVALID_REQUEST"))
    } else {
        Ok(s)
    }
}
fn asset_id(a: &DspAssetRecord) -> String {
    format!("{}:{}", a.kind.as_str(), a.sha256)
}
fn find_asset<'a>(assets: &'a [DspAssetRecord], id: &str) -> Option<&'a DspAssetRecord> {
    assets.iter().find(|a| a.id == id || asset_id(a) == id)
}
fn asset_view(a: &DspAssetRecord) -> Value {
    json!({"id":asset_id(a),"kind":a.kind,"name":a.name,"fileName":a.file_name,"byteSize":a.byte_size,"sha256":a.sha256,"createdAt":a.created_at})
}
fn catalog_id(e: &tae::Vst3PluginEntry) -> String {
    // Stable public identity must distinguish classes in one module without exporting its path.
    use sha2::{Digest, Sha256};
    let bytes = serde_json::to_vec(&(&e.module_path, &e.class_id)).unwrap();
    format!("vst3:{:x}", Sha256::digest(bytes))
}
fn asset_root(rt: &TwilightRuntime, zone: &str) -> PathBuf {
    rt.app
        .paths()
        .data_dir
        .join("zones")
        .join(zone)
        .join("dsp-assets")
}
fn assets(rt: &TwilightRuntime, zone: &str) -> Result<Vec<DspAssetRecord>> {
    if zone == "local" {
        Ok(rt.app.playback().dsp_assets_list())
    } else {
        Ok(tae::DspAssetLibrary::load(asset_root(rt, zone))
            .map_err(fail)?
            .list()
            .to_vec())
    }
}
fn import_asset(
    rt: &TwilightRuntime,
    zone: &str,
    kind: DspAssetKind,
    name: &str,
    bytes: &[u8],
) -> Result<DspAssetRecord> {
    if zone == "local" {
        Ok(rt
            .app
            .playback()
            .import_dsp_asset_bytes(kind, name, bytes)?)
    } else {
        tae::DspAssetLibrary::load(asset_root(rt, zone))
            .map_err(fail)?
            .import_bytes(kind, name, name, bytes)
            .map_err(fail)
    }
}
fn remove_asset(rt: &TwilightRuntime, zone: &str, id: &str, cfg: &ZoneDspConfig) -> Result<()> {
    if zone == "local" {
        rt.app
            .playback()
            .remove_dsp_asset(id, &rt.app.settings().snapshot())?;
    } else {
        tae::DspAssetLibrary::load(asset_root(rt, zone))
            .map_err(fail)?
            .remove(id, &cfg.scenes, cfg.graph.as_ref())
            .map_err(fail)?;
    }
    Ok(())
}
fn observe(
    rt: &TwilightRuntime,
    state: &mut State,
    zone: &str,
) -> Result<(u64, ZoneDspConfig, Vec<DspAssetRecord>)> {
    let cfg = rt.zone_dsp_snapshot(zone)?;
    let assets = assets(rt, zone)?;
    let value = json!({"config":cfg,"assets":assets.iter().map(asset_view).collect::<Vec<_>>(),"plugins":rt.app.playback().vst3_entries(),"enabled":rt.app.playback().vst3_enabled(),"scanning":state.scanning,"scanFailed":state.scan_failed});
    Ok((state.revision(zone, value), cfg, assets))
}
fn require_revision(p: &Value, revision: u64) -> Result<()> {
    if uint(&p["revision"])? != revision {
        Err(Failure("STALE_REVISION"))
    } else {
        Ok(())
    }
}
fn valid_upload(kind: &str, name: &str) -> bool {
    let extension = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    transfers::safe_name(name)
        && match kind {
            "impulseResponse" => ["wav", "flac", "aiff", "aif"].contains(&extension.as_str()),
            "correctionProfile" => ["txt", "apo"].contains(&extension.as_str()),
            "vst3Preset" => extension == "vstpreset",
            "vst3State" => ["vststate", "bin"].contains(&extension.as_str()),
            "profile" => extension == "tedsp",
            _ => false,
        }
}
impl TwilightRuntime {
    pub(super) async fn remote_protocol_dsp(&self, env: &Envelope, owner: &str) -> Result<Value> {
        let p = &env.payload;
        let zone = if env.name.starts_with("audio.") {
            "local"
        } else {
            string(p, "zoneId", 128)?
        };
        // Validate the destination before any temporary file or mutable service is created.
        if zone != "local"
            && !zone.strip_prefix("zone-").is_some_and(|v| {
                v.len() == 36
                    && v.bytes()
                        .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f' | b'-'))
            })
        {
            return Err(Failure("INVALID_REQUEST"));
        }
        self.zone_dsp_snapshot(zone)?;
        let scope = format!("dsp:{zone}");
        let mut state = self.remote_dsp.lock().await;
        state.expire();
        let (revision, cfg, assets) = observe(self, &mut state, zone)?;
        match env.name.as_str() {
            "audio.dsp" | "zones.dsp" => {
                only(
                    p,
                    if env.name == "audio.dsp" {
                        &[]
                    } else {
                        &["zoneId"]
                    },
                )?;
                Ok(controls::public_state(revision, &cfg))
            }
            "audio.dsp.status" => {
                only(p, &[])?;
                controls::public_status(self)
            }
            "audio.dsp.edit" | "zones.dsp.edit" => {
                only(
                    p,
                    if env.name == "audio.dsp.edit" {
                        &["revision", "edit"]
                    } else {
                        &["zoneId", "revision", "edit"]
                    },
                )?;
                require_revision(p, revision)?;
                controls::edit(self, &mut state, zone, cfg, &assets, &env.name, p).await?;
                Ok(Value::Null)
            }
            "zones.dsp.library" => {
                only(p, &["zoneId", "assetOffset", "pluginOffset", "revision"])?;
                if p.get("revision").is_some() {
                    require_revision(p, revision)?;
                }
                let ao = p.get("assetOffset").map(uint).transpose()?.unwrap_or(0) as usize;
                let po = p.get("pluginOffset").map(uint).transpose()?.unwrap_or(0) as usize;
                let catalog = self.app.playback().vst3_entries();
                let helper = self
                    .app
                    .playback()
                    .native()
                    .is_some_and(|n| n.vst3.helpers_present());
                let scenes=cfg.scenes.iter().map(|s|json!({"id":s.id,"name":s.name,"active":cfg.active_scene_id.as_ref()==Some(&s.id),"pinned":cfg.pinned_scene_id.as_ref()==Some(&s.id),"nodes":s.graph.nodes.iter().map(|n|{
                    let reference=n.extra.get("vst3");
                    let aid=n.params.get("impulseResponseAssetId").or_else(||n.params.get("correctionAssetId")).or_else(||reference.and_then(|r|r.get("stateAssetId"))).and_then(Value::as_str);
                    json!({"id":n.id,"type":n.node_type,"enabled":n.enabled,"assetId":aid.and_then(|id|find_asset(&assets,id)).map(asset_id),"catalogId":edits::entry_for_node(&catalog,n).map(catalog_id)})
                }).collect::<Vec<_>>()})).collect::<Vec<_>>();
                Ok(
                    json!({"revision":revision,"assets":{"total":assets.len(),"offset":ao,"items":assets.iter().skip(ao).take(100).map(asset_view).collect::<Vec<_>>()},"plugins":{"total":catalog.len(),"offset":po,"items":catalog.iter().skip(po).take(100).map(|e|json!({"id":catalog_id(e),"name":e.name,"vendor":e.vendor,"version":e.version,"status":if e.quarantined{"quarantined"}else{"available"},"parameterCount":e.parameters.len()})).collect::<Vec<_>>()},"scenes":scenes,"vst3Enabled":self.app.playback().vst3_enabled(),"scanning":state.scanning,"scanFailed":state.scan_failed,"searchRootCount":self.app.playback().vst3_scan_roots().len(),"helpers":{"platformSupported":cfg!(windows),"scannerPresent":helper,"hostPresent":helper},"maxUploadBytes":MAX_BYTES}),
                )
            }
            "zones.dsp.upload.begin" => {
                only(p, &["zoneId", "kind", "fileName", "byteSize"])?;
                let kind = string(p, "kind", 32)?;
                let name = string(p, "fileName", 160)?;
                if !valid_upload(kind, name) {
                    return Err(Failure("INVALID_REQUEST"));
                }
                state
                    .uploads
                    .begin(owner, &scope, kind, name, uint(&p["byteSize"])?, MAX_BYTES)
            }
            "zones.dsp.upload.chunk" => {
                only(p, &["zoneId", "uploadId", "offset", "data"])?;
                state.uploads.chunk(
                    owner,
                    &scope,
                    string(p, "uploadId", 160)?,
                    uint(&p["offset"])?,
                    p["data"].as_str().ok_or(Failure("INVALID_REQUEST"))?,
                )
            }
            "zones.dsp.upload.cancel" => {
                only(p, &["zoneId", "uploadId"])?;
                let id = string(p, "uploadId", 160)?;
                state.uploads.cancel(owner, &scope, id)?;
                state
                    .previews
                    .retain(|_, v| !(v.owner == owner && v.zone == zone && v.upload == id));
                Ok(Value::Null)
            }
            "zones.dsp.upload.commit" => {
                only(p, &["zoneId", "uploadId", "revision"])?;
                let upload = state
                    .uploads
                    .take(owner, &scope, string(p, "uploadId", 160)?)?;
                require_revision(p, revision)?;
                let kind = DspAssetKind::parse(&upload.kind)
                    .filter(|kind| *kind != DspAssetKind::Profile)
                    .ok_or(Failure("INVALID_REQUEST"))?;
                let bytes = std::fs::read(&upload.path).map_err(fail)?;
                Ok(asset_view(&import_asset(
                    self,
                    zone,
                    kind,
                    &upload.file_name,
                    &bytes,
                )?))
            }
            "zones.dsp.library.edit" => {
                only(p, &["zoneId", "revision", "edit"])?;
                require_revision(p, revision)?;
                edits::edit(self, &mut state, zone, cfg, &assets, &p["edit"]).await?;
                Ok(Value::Null)
            }
            "zones.dsp.parameters" => {
                only(p, &["zoneId", "revision", "sceneId", "nodeId", "offset"])?;
                require_revision(p, revision)?;
                edits::parameters(self, revision, &cfg, p)
            }
            _ if env.name.starts_with("zones.dsp.profile.") => {
                profiles::dispatch(
                    self, &mut state, owner, zone, revision, cfg, &assets, &env.name, p,
                )
                .await
            }
            _ => Err(Failure("UNSUPPORTED_CAPABILITY")),
        }
    }
}
