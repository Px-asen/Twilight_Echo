//! `twilight-personal-data` v1 & v2 backup codec, JSON redactor, validator
//! (including the 38 `MusicBackupRecords` collections and acyclic genre DAG
//! check), path root extraction/remapping, preview, and `keep-local` /
//! `use-backup` domain + `[origin, kind, seq]` history union merger.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::{MediaError, Result};

pub const PERSONAL_BACKUP_FORMAT: &str = "twilight-personal-data";
pub const PERSONAL_BACKUP_LIMIT: usize = 180 * 1024 * 1024;
pub const MUSIC_BACKUP_MAX_BYTES: usize = 180 * 1024 * 1024;
pub const MUSIC_BACKUP_MAX_RECORDS: usize = 1_000_000;
pub const MAX_PATH_ROOTS: usize = 100;

pub const PERSONAL_V1_DOMAINS: [&str; 10] = [
    "library",
    "playlists",
    "queue",
    "playback",
    "lyrics",
    "bookmarks",
    "radio",
    "podcasts",
    "statistics",
    "versions",
];

pub const PERSONAL_DOMAINS: [&str; 11] = [
    "library",
    "playlists",
    "queue",
    "playback",
    "lyrics",
    "bookmarks",
    "radio",
    "podcasts",
    "statistics",
    "versions",
    "music",
];

pub const MUSIC_REQUIRED_RECORD_KEYS: [&str; 36] = [
    "entities",
    "sourceAliases",
    "sources",
    "identities",
    "identityRefs",
    "explorationRefs",
    "subjects",
    "links",
    "suppressions",
    "identityHistory",
    "linkHistory",
    "overrides",
    "ratings",
    "ratingHistory",
    "preferences",
    "preferenceHistory",
    "favorites",
    "preferenceRestores",
    "tags",
    "tagMembers",
    "focus",
    "genres",
    "genreAliases",
    "genreOverrides",
    "genreImportOverrides",
    "genreImportNodes",
    "genreAliasBridges",
    "performances",
    "performanceRelations",
    "legacyBindings",
    "legacyDocuments",
    "legacyAlbums",
    "legacyInputs",
    "legacyHistory",
    "historyWatermarks",
    "membershipAdded",
];

pub const MUSIC_OPTIONAL_RECORD_KEYS: [&str; 2] = ["sourcePreferences", "artworkOverrides"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MergeConflictPolicy {
    KeepLocal,
    UseBackup,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PathMapping {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonalBackupExportOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domains: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonalBackupPathRoots {
    pub roots: Vec<String>,
    pub roots_truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonalDomainPreview {
    pub domain: String,
    pub incoming: usize,
    pub current: usize,
    pub conflicts: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonalBackupPreview {
    pub version: u8,
    pub domains: Vec<PersonalDomainPreview>,
    pub path_roots: PersonalBackupPathRoots,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonalBackup {
    pub format: String,
    pub version: u8,
    pub created_at: String,
    pub data: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MusicPersonalBackupRevision {
    pub library: u64,
    pub catalog: u64,
    pub metadata: u64,
    pub identity: u64,
    pub ratings: u64,
    pub preferences: u64,
    pub playlists: u64,
    pub tags: u64,
    pub focus: u64,
    pub genres: u64,
    pub exploration: u64,
}

pub fn personal_domain_label(domain: &str, version: u8) -> &'static str {
    match domain {
        "library" => "本地曲库",
        "playlists" => {
            if version == 1 {
                "歌单与收藏"
            } else {
                "歌单"
            }
        }
        "queue" => "播放队列",
        "playback" => "播放进度",
        "lyrics" => "歌词管理",
        "bookmarks" => "播放书签",
        "radio" => "收藏电台",
        "podcasts" => "播客订阅",
        "statistics" => "收听统计",
        "versions" => "版本归类",
        "music" => "收藏与音乐整理",
        _ => "未知域",
    }
}

pub fn valid_personal_export_options(value: &Value) -> bool {
    let Some(obj) = value.as_object() else {
        return false;
    };
    for k in obj.keys() {
        if k != "domains" {
            return false;
        }
    }
    let Some(domains_val) = obj.get("domains") else {
        return true;
    };
    let Some(arr) = domains_val.as_array() else {
        return false;
    };
    if arr.is_empty() || arr.len() > PERSONAL_DOMAINS.len() {
        return false;
    }
    let mut seen = HashSet::new();
    for item in arr {
        let Some(name) = item.as_str() else {
            return false;
        };
        if !PERSONAL_DOMAINS.contains(&name) || !seen.insert(name) {
            return false;
        }
    }
    true
}

pub fn empty_music_backup_records() -> Map<String, Value> {
    let mut map = Map::new();
    for key in MUSIC_REQUIRED_RECORD_KEYS {
        map.insert(key.to_string(), Value::Array(Vec::new()));
    }
    for key in MUSIC_OPTIONAL_RECORD_KEYS {
        map.insert(key.to_string(), Value::Array(Vec::new()));
    }
    map
}

fn is_allowed_music_record_key(key: &str) -> bool {
    MUSIC_REQUIRED_RECORD_KEYS.contains(&key) || MUSIC_OPTIONAL_RECORD_KEYS.contains(&key)
}

fn is_valid_history_event_id(row: &Map<String, Value>, expected_kind: &str) -> bool {
    let Some(raw) = row.get("event_id").and_then(Value::as_str) else {
        return false;
    };
    let Ok(parsed) = serde_json::from_str::<Vec<Value>>(raw) else {
        return false;
    };
    if parsed.len() != 3 {
        return false;
    }
    let origin_ok = parsed[0].as_str().is_some_and(|s| !s.trim().is_empty());
    let kind_ok = parsed[1].as_str() == Some(expected_kind);
    let seq_ok = parsed[2].as_i64().is_some_and(|n| n >= 0) || parsed[2].as_u64().is_some();
    origin_ok && kind_ok && seq_ok
}

fn check_genre_dag_acyclic(genres: &[Value]) -> bool {
    let mut parents: HashMap<&str, Option<&str>> = HashMap::new();
    for row in genres {
        let Some(obj) = row.as_object() else {
            return false;
        };
        let Some(id) = obj.get("id").and_then(Value::as_str) else {
            return false;
        };
        let parent_id = match obj.get("parent_id") {
            Some(Value::String(p)) => Some(p.as_str()),
            Some(Value::Null) | None => None,
            _ => return false,
        };
        parents.insert(id, parent_id);
    }

    let mut verified = HashSet::new();
    for &start in parents.keys() {
        let mut visiting = HashSet::new();
        let mut curr = Some(start);
        while let Some(node) = curr {
            if verified.contains(node) {
                break;
            }
            if !visiting.insert(node) {
                return false;
            }
            curr = parents.get(node).copied().flatten();
        }
        verified.extend(visiting);
    }
    true
}

pub fn validate_music_personal_backup(doc: &Value) -> bool {
    let Some(obj) = doc.as_object() else {
        return false;
    };
    if obj.get("version").and_then(Value::as_u64) != Some(1) {
        return false;
    }
    if obj
        .get("origin")
        .and_then(Value::as_str)
        .is_none_or(|s| s.trim().is_empty() || s.len() > 256)
    {
        return false;
    }
    if obj
        .get("dictionaryVersion")
        .and_then(Value::as_u64)
        .is_none_or(|v| v == 0)
    {
        return false;
    }
    let Some(records) = obj.get("records").and_then(Value::as_object) else {
        return false;
    };

    for req in MUSIC_REQUIRED_RECORD_KEYS {
        if !records.get(req).is_some_and(Value::is_array) {
            return false;
        }
    }
    for (k, v) in records {
        if !is_allowed_music_record_key(k) {
            return false;
        }
        if !v.is_array() {
            return false;
        }
    }

    let mut total_records = 0usize;
    for v in records.values() {
        let arr = v.as_array().expect("checked");
        total_records = total_records.saturating_add(arr.len());
        if total_records > MUSIC_BACKUP_MAX_RECORDS {
            return false;
        }
        if !arr.iter().all(Value::is_object) {
            return false;
        }
    }

    let Ok(bytes) = serde_json::to_vec(doc) else {
        return false;
    };
    if bytes.len() > MUSIC_BACKUP_MAX_BYTES {
        return false;
    }

    let empty_vec = Vec::new();
    let entity_ids: HashSet<&str> = records
        .get("entities")
        .and_then(Value::as_array)
        .unwrap_or(&empty_vec)
        .iter()
        .filter_map(|r| r.get("id").and_then(Value::as_str))
        .collect();
    let subject_ids: HashSet<&str> = records
        .get("subjects")
        .and_then(Value::as_array)
        .unwrap_or(&empty_vec)
        .iter()
        .filter_map(|r| r.get("id").and_then(Value::as_str))
        .collect();

    if let Some(artworks) = records.get("artworkOverrides").and_then(Value::as_array) {
        for row in artworks {
            let Some(ro) = row.as_object() else {
                return false;
            };
            let Some(eid) = ro.get("entity_id").and_then(Value::as_str) else {
                return false;
            };
            if !entity_ids.contains(eid) && !subject_ids.contains(eid) {
                return false;
            }
            let Some(payload_str) = ro.get("payload").and_then(Value::as_str) else {
                return false;
            };
            let Ok(payload) = serde_json::from_str::<Value>(payload_str) else {
                return false;
            };
            let Some(po) = payload.as_object() else {
                return false;
            };
            if po.contains_key("providerContext") || po.contains_key("streamUrl") {
                return false;
            }
            match po.get("mode").and_then(Value::as_str) {
                Some("clear") => {}
                Some("value") => {
                    if po
                        .get("dataUrl")
                        .and_then(Value::as_str)
                        .is_none_or(|u| !u.starts_with("data:image/"))
                    {
                        return false;
                    }
                }
                _ => return false,
            }
        }
    }

    if let Some(prefs) = records.get("sourcePreferences").and_then(Value::as_array) {
        for row in prefs {
            let Some(eid) = row.get("entity_id").and_then(Value::as_str) else {
                return false;
            };
            if !entity_ids.contains(eid) && !subject_ids.contains(eid) {
                return false;
            }
        }
    }

    for kind in [
        "ratingHistory",
        "preferenceHistory",
        "identityHistory",
        "linkHistory",
    ] {
        if let Some(rows) = records.get(kind).and_then(Value::as_array) {
            for row in rows {
                let Some(ro) = row.as_object() else {
                    return false;
                };
                if !is_valid_history_event_id(ro, kind) {
                    return false;
                }
            }
        }
    }

    if let Some(aliases) = records.get("genreAliases").and_then(Value::as_array) {
        for row in aliases {
            if row.get("normalization_version").and_then(Value::as_i64) != Some(1) {
                return false;
            }
        }
    }

    if let Some(genres) = records.get("genres").and_then(Value::as_array)
        && !check_genre_dag_acyclic(genres)
    {
        return false;
    }

    true
}

fn domain_limit_bytes(domain: &str) -> usize {
    let mb = match domain {
        "library" => 100,
        "playlists" => 20,
        "queue" => 32,
        "playback" => 34,
        "lyrics" => 8,
        "bookmarks" => 4,
        "radio" => 4,
        "podcasts" => 16,
        "statistics" => 16,
        "versions" => 8,
        "music" => 180,
        _ => 16,
    };
    let raw = mb * 1024 * 1024;
    if domain == "music" { raw } else { raw - 1024 }
}

pub fn validate_personal_backup(doc: &Value) -> bool {
    let Some(obj) = doc.as_object() else {
        return false;
    };
    if obj.get("format").and_then(Value::as_str) != Some(PERSONAL_BACKUP_FORMAT) {
        return false;
    }
    let Some(version) = obj.get("version").and_then(Value::as_u64) else {
        return false;
    };
    if version != 1 && version != 2 {
        return false;
    }
    if obj
        .get("createdAt")
        .and_then(Value::as_str)
        .is_none_or(|s| s.trim().is_empty())
    {
        return false;
    }
    let Some(data) = obj.get("data").and_then(Value::as_object) else {
        return false;
    };

    let allowed: &[&str] = if version == 1 {
        &PERSONAL_V1_DOMAINS
    } else {
        &PERSONAL_DOMAINS
    };

    for (domain, val) in data {
        if !allowed.contains(&domain.as_str()) {
            return false;
        }
        if domain == "playlists" {
            let Some(arr) = val.as_array() else {
                return false;
            };
            if version == 2 {
                for pl in arr {
                    let Some(po) = pl.as_object() else {
                        return false;
                    };
                    if po.get("isDefault").and_then(Value::as_bool) == Some(true) {
                        let has_ids = po
                            .get("trackIds")
                            .and_then(Value::as_array)
                            .is_some_and(|a| !a.is_empty());
                        let has_snaps = po.contains_key("trackSnapshots")
                            && po.get("trackSnapshots") != Some(&Value::Null);
                        if has_ids || has_snaps {
                            return false;
                        }
                    }
                }
            }
        } else if domain == "music" && !validate_music_personal_backup(val) {
            return false;
        }

        if let Ok(bytes) = serde_json::to_vec(val)
            && bytes.len() > domain_limit_bytes(domain)
        {
            return false;
        }
    }

    serde_json::to_vec(doc).is_ok_and(|bytes| bytes.len() <= PERSONAL_BACKUP_LIMIT)
}

fn is_secret_key(key: &str) -> bool {
    matches!(
        key,
        "cookie"
            | "cookies"
            | "token"
            | "accessToken"
            | "refreshToken"
            | "secret"
            | "password"
            | "credential"
            | "authorization"
            | "authHeader"
            | "headers"
            | "providerContext"
            | "streamUrl"
    )
}

pub fn redact_personal_backup_v1(value: &Value) -> Value {
    match value {
        Value::Array(arr) => Value::Array(arr.iter().map(redact_personal_backup_v1).collect()),
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                if is_secret_key(k) {
                    continue;
                }
                out.insert(k.clone(), redact_personal_backup_v1(v));
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

pub fn redact_personal_backup_v2(value: &Value) -> Value {
    match value {
        Value::Array(arr) => Value::Array(arr.iter().map(redact_personal_backup_v2).collect()),
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                if is_secret_key(k) || k == "coverSource" || k == "coverSmallSource" {
                    continue;
                }
                if (k == "cover" || k == "coverSmall")
                    && let Some(s) = v.as_str()
                {
                    if s.starts_with("data:image/") {
                        out.insert(k.clone(), Value::String(s.to_string()));
                    } else {
                        out.insert(k.clone(), Value::Null);
                    }
                    continue;
                }
                out.insert(k.clone(), redact_personal_backup_v2(v));
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

pub fn redact_music_backup_value(value: &Value) -> Value {
    redact_personal_backup_v2(value)
}

fn normalize_slash_path(raw: &str) -> String {
    raw.trim().replace('\\', "/")
}

fn path_root_for_local_file(file_path: &str) -> Option<String> {
    let norm = normalize_slash_path(file_path);
    if norm.is_empty() {
        return None;
    }
    if norm.starts_with("//") {
        let trimmed = norm.trim_start_matches('/');
        let mut parts = trimmed.split('/');
        let server = parts.next()?;
        let share = parts.next()?;
        if !server.is_empty() && !share.is_empty() {
            return Some(format!("//{server}/{share}"));
        }
        return None;
    }
    let bytes = norm.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let drive = (bytes[0] as char).to_ascii_uppercase();
        let rest = norm[2..].trim_start_matches('/');
        let first_dir = rest.split('/').next().unwrap_or("");
        if rest.contains('/') && !first_dir.is_empty() {
            return Some(format!("{drive}:/{first_dir}"));
        }
        return Some(format!("{drive}:/"));
    }
    if norm.starts_with('/') {
        return Some("/".into());
    }
    None
}

pub fn personal_backup_path_roots(doc: &Value) -> PersonalBackupPathRoots {
    let mut roots: Vec<String> = Vec::new();
    let mut seen_lower: HashSet<String> = HashSet::new();
    let mut truncated = false;

    let mut push_root = |raw: &str| {
        if roots.len() >= MAX_PATH_ROOTS {
            truncated = true;
            return;
        }
        let norm = normalize_slash_path(raw);
        if norm.is_empty() {
            return;
        }
        let key = if norm.as_bytes().get(1) == Some(&b':') {
            norm.to_ascii_lowercase()
        } else if norm.starts_with("//") {
            norm.to_ascii_lowercase()
        } else {
            norm.to_lowercase()
        };
        if seen_lower.insert(key) {
            roots.push(norm);
        }
    };

    if let Some(folders) = doc
        .pointer("/data/library/folders")
        .and_then(Value::as_array)
    {
        for f in folders {
            if let Some(s) = f.as_str() {
                push_root(s);
            }
        }
    } else if let Some(sources) = doc
        .pointer("/data/music/records/sources")
        .and_then(Value::as_array)
    {
        for row in sources {
            if let Some(sk) = row.get("source_key").and_then(Value::as_str)
                && let Ok(arr) = serde_json::from_str::<Vec<Value>>(sk)
                && arr.first().and_then(Value::as_str) == Some("local")
                && let Some(path) = arr.get(1).and_then(Value::as_str)
                && let Some(root) = path_root_for_local_file(path)
            {
                push_root(&root);
            }
        }
    }

    PersonalBackupPathRoots {
        roots,
        roots_truncated: truncated,
    }
}

fn apply_path_mappings(raw: &str, mappings: &[PathMapping]) -> String {
    let norm = normalize_slash_path(raw);
    for m in mappings {
        let from = normalize_slash_path(&m.from)
            .trim_end_matches('/')
            .to_string();
        let to = normalize_slash_path(&m.to)
            .trim_end_matches('/')
            .to_string();
        if from.is_empty() || to.is_empty() {
            continue;
        }
        let case_insensitive = from.as_bytes().get(1) == Some(&b':') || from.starts_with("//");
        let matches = if case_insensitive {
            norm.to_ascii_lowercase()
                .starts_with(&from.to_ascii_lowercase())
        } else {
            norm.starts_with(&from)
        };
        if matches && (norm.len() == from.len() || norm.as_bytes().get(from.len()) == Some(&b'/')) {
            return format!("{to}{}", &norm[from.len()..]);
        }
    }
    raw.to_string()
}

pub fn remap_personal_paths(value: &Value, mappings: &[PathMapping]) -> Value {
    if mappings.is_empty() {
        return value.clone();
    }
    match value {
        Value::Array(arr) => Value::Array(
            arr.iter()
                .map(|v| remap_personal_paths(v, mappings))
                .collect(),
        ),
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                match k.as_str() {
                    "filePath" | "cueSheetPath" | "dir" => {
                        if let Some(s) = v.as_str() {
                            out.insert(k.clone(), Value::String(apply_path_mappings(s, mappings)));
                            continue;
                        }
                    }
                    "folders" | "exclusions" => {
                        if let Some(arr) = v.as_array() {
                            let remapped = arr
                                .iter()
                                .map(|item| match item.as_str() {
                                    Some(s) => Value::String(apply_path_mappings(s, mappings)),
                                    None => remap_personal_paths(item, mappings),
                                })
                                .collect();
                            out.insert(k.clone(), Value::Array(remapped));
                            continue;
                        }
                    }
                    "source_key" => {
                        if let Some(s) = v.as_str()
                            && let Ok(mut arr) = serde_json::from_str::<Vec<Value>>(s)
                            && arr.first().and_then(Value::as_str) == Some("local")
                            && let Some(path) = arr.get(1).and_then(Value::as_str)
                        {
                            arr[1] = Value::String(apply_path_mappings(path, mappings));
                            if let Ok(re) = serde_json::to_string(&arr) {
                                out.insert(k.clone(), Value::String(re));
                                continue;
                            }
                        }
                    }
                    _ => {}
                }
                out.insert(k.clone(), remap_personal_paths(v, mappings));
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

pub fn remap_music_personal_backup_paths(music: &Value, mappings: &[PathMapping]) -> Value {
    remap_personal_paths(music, mappings)
}

fn merge_keyed_arrays_by_id(
    local: &[Value],
    incoming: &[Value],
    policy: MergeConflictPolicy,
    id_key: &str,
) -> Vec<Value> {
    let mut out = local.to_vec();
    let mut by_id: HashMap<String, usize> = HashMap::new();
    for (idx, item) in out.iter().enumerate() {
        if let Some(id) = item.get(id_key).and_then(Value::as_str) {
            by_id.insert(id.to_string(), idx);
        }
    }
    for item in incoming {
        if let Some(id) = item.get(id_key).and_then(Value::as_str) {
            if let Some(&idx) = by_id.get(id) {
                if policy == MergeConflictPolicy::UseBackup {
                    out[idx] = item.clone();
                }
            } else {
                by_id.insert(id.to_string(), out.len());
                out.push(item.clone());
            }
        }
    }
    out
}

pub fn merge_personal_domain(
    domain: &str,
    local: Option<&Value>,
    incoming: &Value,
    policy: MergeConflictPolicy,
) -> Result<Value> {
    let Some(local_val) = local else {
        return Ok(incoming.clone());
    };

    match domain {
        "playlists" => {
            let l_arr = local_val
                .as_array()
                .ok_or_else(|| MediaError::Backup("Invalid local playlists array".into()))?;
            let i_arr = incoming
                .as_array()
                .ok_or_else(|| MediaError::Backup("Invalid incoming playlists array".into()))?;
            Ok(Value::Array(merge_keyed_arrays_by_id(
                l_arr, i_arr, policy, "id",
            )))
        }
        "bookmarks" => {
            let mut merged = local_val.as_object().cloned().unwrap_or_default();
            let l_list = merged
                .get("bookmarks")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let i_list = incoming
                .get("bookmarks")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            merged.insert(
                "bookmarks".into(),
                Value::Array(merge_keyed_arrays_by_id(&l_list, &i_list, policy, "id")),
            );
            Ok(Value::Object(merged))
        }
        "radio" => {
            let mut merged = local_val.as_object().cloned().unwrap_or_default();
            let l_list = merged
                .get("stations")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let i_list = incoming
                .get("stations")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            merged.insert(
                "stations".into(),
                Value::Array(merge_keyed_arrays_by_id(&l_list, &i_list, policy, "id")),
            );
            Ok(Value::Object(merged))
        }
        "podcasts" => {
            let mut merged = local_val.as_object().cloned().unwrap_or_default();
            let l_list = merged
                .get("subscriptions")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let i_list = incoming
                .get("subscriptions")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            merged.insert(
                "subscriptions".into(),
                Value::Array(merge_keyed_arrays_by_id(&l_list, &i_list, policy, "id")),
            );
            Ok(Value::Object(merged))
        }
        "lyrics" => {
            let mut merged = local_val.as_object().cloned().unwrap_or_default();
            if policy == MergeConflictPolicy::UseBackup
                && let Some(inc_obj) = incoming.as_object()
            {
                for k in [
                    "globalOffsetMs",
                    "showOriginal",
                    "showTranslation",
                    "showRomanization",
                ] {
                    if let Some(v) = inc_obj.get(k) {
                        merged.insert(k.to_string(), v.clone());
                    }
                }
            }
            let mut l_tracks = merged
                .get("tracks")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            if let Some(i_tracks) = incoming.get("tracks").and_then(Value::as_object) {
                for (tid, entry) in i_tracks {
                    if !l_tracks.contains_key(tid) || policy == MergeConflictPolicy::UseBackup {
                        l_tracks.insert(tid.clone(), entry.clone());
                    }
                }
            }
            merged.insert("tracks".into(), Value::Object(l_tracks));
            Ok(Value::Object(merged))
        }
        "statistics" => {
            let mut merged = local_val.as_object().cloned().unwrap_or_default();
            let mut l_days = merged
                .get("days")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            if let Some(i_days) = incoming.get("days").and_then(Value::as_object) {
                for (day, sec) in i_days {
                    let existing = l_days.get(day).and_then(Value::as_u64).unwrap_or(0);
                    let inc_sec = sec.as_u64().unwrap_or(0);
                    let next = match policy {
                        MergeConflictPolicy::KeepLocal => existing.max(inc_sec),
                        MergeConflictPolicy::UseBackup => inc_sec.max(existing),
                    };
                    l_days.insert(day.clone(), Value::from(next));
                }
            }
            merged.insert("days".into(), Value::Object(l_days));

            let mut l_tracks = merged
                .get("tracks")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            if let Some(i_tracks) = incoming.get("tracks").and_then(Value::as_object) {
                for (tid, val) in i_tracks {
                    if !l_tracks.contains_key(tid) || policy == MergeConflictPolicy::UseBackup {
                        l_tracks.insert(tid.clone(), val.clone());
                    }
                }
            }
            merged.insert("tracks".into(), Value::Object(l_tracks));
            Ok(Value::Object(merged))
        }
        "queue" => {
            let mut merged = local_val.as_object().cloned().unwrap_or_default();
            let l_sessions = merged
                .get("sessions")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let i_sessions = incoming
                .get("sessions")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            merged.insert(
                "sessions".into(),
                Value::Array(merge_keyed_arrays_by_id(
                    &l_sessions,
                    &i_sessions,
                    policy,
                    "id",
                )),
            );
            let l_hist = merged
                .get("history")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let i_hist = incoming
                .get("history")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            merged.insert(
                "history".into(),
                Value::Array(merge_keyed_arrays_by_id(&l_hist, &i_hist, policy, "id")),
            );
            Ok(Value::Object(merged))
        }
        "library" => {
            let mut merged = local_val.as_object().cloned().unwrap_or_default();
            let l_tracks = merged
                .get("tracks")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let i_tracks = incoming
                .get("tracks")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            merged.insert(
                "tracks".into(),
                Value::Array(merge_keyed_arrays_by_id(&l_tracks, &i_tracks, policy, "id")),
            );

            let merge_str_set = |field: &str| -> Value {
                let mut set = BTreeSet::new();
                for src in [merged.get(field), incoming.get(field)] {
                    if let Some(arr) = src.and_then(Value::as_array) {
                        for item in arr {
                            if let Some(s) = item.as_str() {
                                set.insert(s.to_string());
                            }
                        }
                    }
                }
                Value::Array(set.into_iter().map(Value::String).collect())
            };
            let folders = merge_str_set("folders");
            let exclusions = merge_str_set("exclusions");
            merged.insert("folders".into(), folders);
            merged.insert("exclusions".into(), exclusions);
            Ok(Value::Object(merged))
        }
        _ => match policy {
            MergeConflictPolicy::KeepLocal => Ok(local_val.clone()),
            MergeConflictPolicy::UseBackup => Ok(incoming.clone()),
        },
    }
}

/// Computes the union of history event records keyed by canonical `[origin, kind, seq]` `event_id`.
pub fn merge_music_history_union(local_rows: &[Value], incoming_rows: &[Value]) -> Vec<Value> {
    let mut seen_events: HashSet<String> = HashSet::new();
    let mut out = Vec::with_capacity(local_rows.len() + incoming_rows.len());

    for row in local_rows.iter().chain(incoming_rows.iter()) {
        if let Some(eid) = row.get("event_id").and_then(Value::as_str) {
            if seen_events.insert(eid.to_string()) {
                out.push(row.clone());
            }
        } else {
            out.push(row.clone());
        }
    }
    out
}

fn domain_count_and_conflicts(
    domain: &str,
    local: Option<&Value>,
    incoming: &Value,
) -> (usize, usize, usize) {
    match domain {
        "playlists" => {
            let l_arr = local.and_then(Value::as_array);
            let i_arr = incoming.as_array();
            let l_ids: HashSet<&str> = l_arr
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.get("id").and_then(Value::as_str))
                        .collect()
                })
                .unwrap_or_default();
            let conflicts = i_arr
                .map(|a| {
                    a.iter()
                        .filter(|v| {
                            v.get("id")
                                .and_then(Value::as_str)
                                .is_some_and(|id| l_ids.contains(id))
                        })
                        .count()
                })
                .unwrap_or(0);
            (
                i_arr.map_or(0, Vec::len),
                l_arr.map_or(0, Vec::len),
                conflicts,
            )
        }
        "library" => {
            let l_n = local
                .and_then(|v| v.get("tracks"))
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            let i_n = incoming
                .get("tracks")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            let l_ids: HashSet<&str> = local
                .and_then(|v| v.get("tracks"))
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.get("id").and_then(Value::as_str))
                        .collect()
                })
                .unwrap_or_default();
            let conflicts = incoming
                .get("tracks")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter(|v| {
                            v.get("id")
                                .and_then(Value::as_str)
                                .is_some_and(|id| l_ids.contains(id))
                        })
                        .count()
                })
                .unwrap_or(0);
            (i_n, l_n, conflicts)
        }
        "music" => {
            let count_records = |v: &Value| -> usize {
                v.get("records")
                    .and_then(Value::as_object)
                    .map(|r| r.values().filter_map(Value::as_array).map(Vec::len).sum())
                    .unwrap_or(0)
            };
            let i_n = count_records(incoming);
            let l_n = local.map_or(0, count_records);
            (i_n, l_n, 0)
        }
        _ => {
            let i_n = if incoming.is_object() { 1 } else { 0 };
            let l_n = usize::from(local.is_some());
            let conflicts = usize::from(local.is_some() && local != Some(incoming));
            (i_n, l_n, conflicts)
        }
    }
}

pub fn preview_personal_backup(
    backup_doc: &Value,
    local_data: &Map<String, Value>,
) -> Result<PersonalBackupPreview> {
    if !validate_personal_backup(backup_doc) {
        return Err(MediaError::Backup(
            "Invalid twilight-personal-data backup".into(),
        ));
    }
    let version = backup_doc
        .get("version")
        .and_then(Value::as_u64)
        .unwrap_or(1) as u8;
    let data = backup_doc
        .get("data")
        .and_then(Value::as_object)
        .ok_or_else(|| MediaError::Backup("Backup missing data object".into()))?;

    let mut domains = Vec::new();
    for (domain, val) in data {
        let (incoming, current, conflicts) =
            domain_count_and_conflicts(domain, local_data.get(domain), val);
        domains.push(PersonalDomainPreview {
            domain: domain.clone(),
            incoming,
            current,
            conflicts,
        });
    }

    Ok(PersonalBackupPreview {
        version,
        domains,
        path_roots: personal_backup_path_roots(backup_doc),
    })
}
