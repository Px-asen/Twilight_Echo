use super::*;
use std::io::Read;

fn portable_at(value: &Value, key: &str) -> Result<()> {
    match value {
        Value::String(s)
            if !s.is_empty()
                && ["path", "paths", "url", "uri"]
                    .iter()
                    .any(|suffix| key.to_ascii_lowercase().ends_with(suffix)) =>
        {
            return Err(Failure("INVALID_REQUEST"));
        }
        Value::Object(m) => {
            for (k, v) in m {
                portable_at(v, k)?;
            }
        }
        Value::Array(a) => {
            for v in a {
                portable_at(v, key)?;
            }
        }
        _ => {}
    }
    Ok(())
}
fn scene_shape(scenes: &Value) -> Result<()> {
    let rows = scenes
        .as_array()
        .filter(|v| !v.is_empty() && v.len() <= 64)
        .ok_or(Failure("INVALID_REQUEST"))?;
    let mut ids = std::collections::HashSet::new();
    for s in rows {
        string(s, "name", 160)?;
        if !ids.insert(string(s, "id", 160)?) {
            return Err(Failure("INVALID_REQUEST"));
        }
        let nodes = s["graph"]["nodes"]
            .as_array()
            .filter(|v| v.len() <= 64)
            .ok_or(Failure("INVALID_REQUEST"))?;
        let mut ids = std::collections::HashSet::new();
        for n in nodes {
            if !ids.insert(string(n, "id", 160)?) {
                return Err(Failure("INVALID_REQUEST"));
            }
        }
    }
    portable_at(scenes, "")
}
fn refs(scene: &DspScene) -> Vec<(String, DspAssetKind)> {
    let mut out = Vec::new();
    for n in &scene.graph.nodes {
        for (key, kind) in [
            ("impulseResponseAssetId", DspAssetKind::ImpulseResponse),
            ("correctionAssetId", DspAssetKind::CorrectionProfile),
        ] {
            if let Some(id) = n.params.get(key).and_then(Value::as_str) {
                out.push((id.into(), kind));
            }
        }
        if let Some(id) = n
            .extra
            .get("vst3")
            .and_then(|v| v["stateAssetId"].as_str())
            .or_else(|| n.params.get("vst3StateAssetId").and_then(Value::as_str))
        {
            out.push((id.into(), DspAssetKind::Vst3State));
        }
    }
    out
}
fn sanitize(scene: &mut DspScene) {
    for n in &mut scene.graph.nodes {
        for key in [
            "impulseResponsePath",
            "vst3ModulePath",
            "vst3StatePath",
            "vst3ClassId",
            "vst3StateFormat",
            "vst3BypassReason",
        ] {
            n.params.remove(key);
        }
    }
}
fn remap(scenes: &mut [DspScene], mapping: &HashMap<String, DspAssetRecord>) {
    for s in scenes {
        for n in &mut s.graph.nodes {
            for key in [
                "impulseResponseAssetId",
                "correctionAssetId",
                "vst3StateAssetId",
                "stateAssetId",
            ] {
                if let Some(a) = n
                    .params
                    .get(key)
                    .and_then(Value::as_str)
                    .and_then(|id| mapping.get(id))
                {
                    n.params.insert(key.into(), json!(a.id));
                }
            }
            if let Some(a) = n
                .extra
                .get("vst3")
                .and_then(|r| r["stateAssetId"].as_str())
                .and_then(|id| mapping.get(id))
            {
                n.extra.get_mut("vst3").unwrap()["stateAssetId"] = json!(a.id);
                n.params.insert("vst3StateAssetId".into(), json!(a.id));
                n.params.insert("vst3StatePath".into(), json!(a.path));
            }
        }
    }
}
fn materialize_plugins(rt: &TwilightRuntime, scenes: &mut [DspScene]) -> Result<()> {
    let catalog = rt.app.playback().vst3_entries();
    for s in scenes {
        for n in &mut s.graph.nodes {
            if n.node_type == tae::types::DspNodeType::Vst3Plugin {
                let r = n.extra.get("vst3").ok_or(Failure("INVALID_REQUEST"))?;
                let class = r["classId"].as_str().ok_or(Failure("INVALID_REQUEST"))?;
                let e = catalog
                    .iter()
                    .find(|e| {
                        !e.quarantined
                            && e.class_id.eq_ignore_ascii_case(class)
                            && r["catalogId"] == catalog_id(e)
                    })
                    .ok_or(Failure("STALE_REVISION"))?;
                n.params
                    .insert("vst3ModulePath".into(), json!(e.module_path));
                n.params.insert("vst3ClassId".into(), json!(e.class_id));
            }
        }
    }
    Ok(())
}
pub(super) async fn dispatch(
    rt: &TwilightRuntime,
    state: &mut State,
    owner: &str,
    zone: &str,
    revision: u64,
    cfg: ZoneDspConfig,
    assets: &[DspAssetRecord],
    name: &str,
    p: &Value,
) -> Result<Value> {
    let scope = format!("dsp:{zone}");
    match name {
        "zones.dsp.profile.preview" => {
            only(p, &["zoneId", "uploadId", "revision"])?;
            require_revision(p, revision)?;
            let id = string(p, "uploadId", 160)?;
            state
                .previews
                .retain(|_, v| !(v.owner == owner && v.zone == zone && v.upload == id));
            if state.previews.len() >= 2 {
                return Err(Failure("BUSY"));
            }
            let upload = state.uploads.get(owner, &scope, id, true)?;
            if upload.kind != "profile" {
                return Err(Failure("INVALID_REQUEST"));
            }
            let bytes = std::fs::read(&upload.path).map_err(fail)?;
            // Inspect source paths before the archive importer materializes managed local paths.
            let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes))
                .map_err(|_| Failure("INVALID_REQUEST"))?;
            let mut manifest = zip
                .by_name("manifest.json")
                .map_err(|_| Failure("INVALID_REQUEST"))?;
            if manifest.size() > 4 * 1024 * 1024 {
                return Err(Failure("INVALID_REQUEST"));
            }
            let mut text = String::new();
            manifest
                .read_to_string(&mut text)
                .map_err(|_| Failure("INVALID_REQUEST"))?;
            let raw: Value = serde_json::from_str(&text)?;
            scene_shape(&raw["profile"]["scenes"])?;
            let root = tempfile::Builder::new()
                .prefix("twilight-dsp-preview-")
                .tempdir()
                .map_err(fail)?;
            let mut library =
                tae::DspAssetLibrary::load(root.path().join("assets")).map_err(fail)?;
            let mut imported = tae::import_tedsp_archive(&bytes, &mut library)
                .map_err(|_| Failure("INVALID_REQUEST"))?;
            let catalog = rt.app.playback().vst3_entries();
            let mut issues = Vec::new();
            for scene in &mut imported.scenes {
                sanitize(scene);
                for n in &mut scene.graph.nodes {
                    if n.node_type == tae::types::DspNodeType::NativePlugin {
                        issues.push(format!("「{}」包含需要桌面管理的原生扩展", scene.name));
                    }
                    if n.node_type == tae::types::DspNodeType::Vst3Plugin {
                        let reference = n.extra.get_mut("vst3");
                        if let Some(r) = reference {
                            let candidates = catalog
                                .iter()
                                .filter(|e| {
                                    !e.quarantined
                                        && r["classId"]
                                            .as_str()
                                            .is_some_and(|c| e.class_id.eq_ignore_ascii_case(c))
                                })
                                .collect::<Vec<_>>();
                            let found = candidates
                                .iter()
                                .find(|e| r["catalogId"] == catalog_id(e))
                                .copied()
                                .or_else(|| (candidates.len() == 1).then(|| candidates[0]));
                            if let Some(e) = found {
                                r["catalogId"] = catalog_id(e).into();
                                r["classId"] = e.class_id.clone().into();
                            } else {
                                issues.push(format!(
                                    "「{}」的 VST3 未安装、未通过扫描或存在重复版本",
                                    scene.name
                                ));
                            }
                        } else {
                            issues.push(format!("「{}」缺少 VST3 标识", scene.name));
                        }
                    }
                }
                for (id, kind) in refs(scene) {
                    if !imported.imported_assets.iter().any(|a| {
                        a.id == id
                            && (a.kind == kind
                                || kind == DspAssetKind::Vst3State
                                    && a.kind == DspAssetKind::Vst3Preset)
                    }) {
                        issues.push(format!("「{}」缺少匹配的资料", scene.name));
                    }
                }
            }
            issues.sort();
            issues.dedup();
            let preview_id = uuid::Uuid::new_v4().to_string();
            let view = json!({"previewId":preview_id,"revision":revision,"name":imported.profile_name,"scenes":imported.scenes.iter().map(|s|json!({"name":s.name,"nodeCount":s.graph.nodes.len()})).collect::<Vec<_>>(),"assetCount":imported.imported_assets.len(),"assetBytes":imported.imported_assets.iter().map(|a|a.byte_size).sum::<u64>(),"issues":issues});
            state.previews.insert(
                preview_id,
                Preview {
                    owner: owner.into(),
                    zone: zone.into(),
                    upload: id.into(),
                    revision,
                    scenes: imported.scenes,
                    assets: imported.imported_assets,
                    issues,
                    expires: Instant::now() + Duration::from_secs(600),
                    _root: root,
                },
            );
            Ok(view)
        }
        "zones.dsp.profile.import" => {
            only(p, &["zoneId", "uploadId", "previewId", "revision"])?;
            require_revision(p, revision)?;
            if state.scanning {
                return Err(Failure("BUSY"));
            }
            let upload_id = string(p, "uploadId", 160)?;
            let preview_id = string(p, "previewId", 160)?;
            let preview = state
                .previews
                .get(preview_id)
                .filter(|v| v.owner == owner && v.zone == zone && v.upload == upload_id)
                .ok_or(Failure("NOT_FOUND"))?;
            if preview.revision != revision {
                return Err(Failure("STALE_REVISION"));
            }
            if !preview.issues.is_empty() || cfg.scenes.len() + preview.scenes.len() > 64 {
                return Err(Failure("INVALID_REQUEST"));
            }
            let _upload = state.uploads.take(owner, &scope, upload_id)?;
            let mut preview = state.previews.remove(preview_id).unwrap();
            materialize_plugins(rt, &mut preview.scenes)?;
            let mut mapping = HashMap::new();
            let mut added = Vec::new();
            let mut next = cfg.clone();
            let result = async {
                for a in &preview.assets {
                    let data = std::fs::read(&a.path).map_err(fail)?;
                    let saved = import_asset(rt, zone, a.kind, &a.file_name, &data)?;
                    if !assets.iter().any(|a| a.id == saved.id) {
                        added.push(saved.id.clone());
                    }
                    mapping.insert(a.id.clone(), saved);
                }
                remap(&mut preview.scenes, &mapping);
                for scene in &mut preview.scenes {
                    scene.id = format!("imported-{}", uuid::Uuid::new_v4());
                    scene.set_enabled(false);
                    scene
                        .extra
                        .insert("allowDsdPcmFallback".into(), false.into());
                }
                let scene_ids = preview
                    .scenes
                    .iter()
                    .map(|s| s.id.clone())
                    .collect::<Vec<_>>();
                next.scenes.extend(preview.scenes.clone());
                rt.zone_dsp_replace_checked(zone, cfg.clone(), next).await?;
                Ok::<_, Failure>(json!({"sceneIds":scene_ids}))
            }
            .await;
            if result.is_err() {
                let current = rt.zone_dsp_snapshot(zone)?;
                for id in added {
                    if let Err(error) = remove_asset(rt, zone, &id, &current) {
                        tracing::warn!(
                            ?error,
                            "DSP imported asset rollback was blocked by a live reference"
                        );
                    }
                }
            }
            result
        }
        "zones.dsp.profile.export" => {
            only(p, &["zoneId", "revision", "name"])?;
            require_revision(p, revision)?;
            let name = string(p, "name", 80)?;
            if state.downloads.len() >= 2 {
                return Err(Failure("BUSY"));
            }
            let root = tempfile::tempdir().map_err(fail)?;
            let mut staged =
                tae::DspAssetLibrary::load(root.path().join("assets")).map_err(fail)?;
            let mut scenes = cfg.scenes.clone();
            for s in &mut scenes {
                for n in &mut s.graph.nodes {
                    if n.params.get("impulseResponseAssetId").is_none()
                        && let Some(path) = n
                            .params
                            .get("impulseResponsePath")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                    {
                        // This path comes only from the selected persisted desktop rack.
                        let a = staged
                            .import_file(
                                DspAssetKind::ImpulseResponse,
                                std::path::Path::new(path),
                                None,
                            )
                            .map_err(fail)?;
                        n.params
                            .insert("impulseResponseAssetId".into(), json!(a.id));
                    }
                }
                sanitize(s);
            }
            let mut available = assets.to_vec();
            available.extend_from_slice(staged.list());
            let mut mapping = HashMap::new();
            for s in &scenes {
                for (id, _) in refs(s) {
                    let a = find_asset(&available, &id).ok_or(Failure("NOT_FOUND"))?;
                    let mut public = a.clone();
                    public.id = asset_id(a);
                    mapping.insert(id, public);
                }
            }
            for s in &mut scenes {
                for n in &mut s.graph.nodes {
                    for key in [
                        "impulseResponseAssetId",
                        "correctionAssetId",
                        "vst3StateAssetId",
                    ] {
                        if let Some(a) = n
                            .params
                            .get(key)
                            .and_then(Value::as_str)
                            .and_then(|id| mapping.get(id))
                        {
                            n.params.insert(key.into(), json!(a.id));
                        }
                    }
                    if let Some(a) = n
                        .extra
                        .get("vst3")
                        .and_then(|r| r["stateAssetId"].as_str())
                        .and_then(|id| mapping.get(id))
                    {
                        n.extra.get_mut("vst3").unwrap()["stateAssetId"] = json!(a.id);
                    }
                }
            }
            scene_shape(&serde_json::to_value(&scenes)?)?;
            let unique = mapping
                .values()
                .map(|a| (a.id.clone(), a.clone()))
                .collect::<HashMap<_, _>>()
                .into_values()
                .collect::<Vec<_>>();
            if unique.iter().map(|a| a.byte_size).sum::<u64>() > MAX_BYTES {
                return Err(Failure("INVALID_REQUEST"));
            }
            let bytes = tae::export_tedsp_archive_bytes(
                name,
                &scenes,
                cfg.pinned_scene_id.clone(),
                &unique,
            )
            .map_err(fail)?;
            if bytes.len() as u64 > MAX_BYTES {
                return Err(Failure("INVALID_REQUEST"));
            }
            let id = uuid::Uuid::new_v4().to_string();
            let filename = name
                .chars()
                .map(|c| {
                    if "\\/:*?\"<>|\r\n\0".contains(c) {
                        '_'
                    } else {
                        c
                    }
                })
                .collect::<String>();
            let view = json!({"downloadId":id,"fileName":format!("{}.tedsp",filename.trim_end_matches(['.',' '])),"byteSize":bytes.len(),"chunkBytes":transfers::CHUNK_BYTES});
            state.downloads.insert(
                id,
                Download {
                    owner: owner.into(),
                    zone: zone.into(),
                    bytes,
                    expires: Instant::now() + Duration::from_secs(600),
                },
            );
            Ok(view)
        }
        "zones.dsp.profile.chunk" => {
            only(p, &["zoneId", "downloadId", "offset"])?;
            let id = string(p, "downloadId", 160)?;
            let offset = uint(&p["offset"])? as usize;
            let v = state
                .downloads
                .get_mut(id)
                .filter(|v| v.owner == owner && v.zone == zone)
                .ok_or(Failure("NOT_FOUND"))?;
            if offset >= v.bytes.len() {
                return Err(Failure("INVALID_REQUEST"));
            }
            let end = (offset + transfers::CHUNK_BYTES).min(v.bytes.len());
            v.expires = Instant::now() + Duration::from_secs(600);
            Ok(
                json!({"offset":offset,"nextOffset":end,"data":STANDARD.encode(&v.bytes[offset..end])}),
            )
        }
        "zones.dsp.profile.release" => {
            only(p, &["zoneId", "downloadId"])?;
            let id = string(p, "downloadId", 160)?;
            if !state
                .downloads
                .get(id)
                .is_some_and(|v| v.owner == owner && v.zone == zone)
            {
                return Err(Failure("NOT_FOUND"));
            }
            state.downloads.remove(id);
            Ok(Value::Null)
        }
        _ => Err(Failure("UNSUPPORTED_CAPABILITY")),
    }
}
