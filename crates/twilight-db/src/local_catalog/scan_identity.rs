//! Reconcile scanner-generated keys with existing physical media and ordered selectors.
use super::{publishable_key, source_track};
use crate::{
    DbError, DbResult,
    library::{CueSheetInput, PhysicalFileInput, TrackInput, TrackRecord, get_track_by_id_conn},
    playlist_migration::source_key,
};
use rusqlite::{Connection, OptionalExtension, Transaction};
use serde_json::{Value, json};
use std::collections::HashMap;
/// A scanner may use a different deterministic ID from the prior Electron scanner.
/// Adopt an existing row only for the exact physical file/selector, never from title or position.
pub(crate) fn adopt_scanned_ids(
    tx: &Transaction<'_>,
    files: &mut [PhysicalFileInput],
    cues: &mut [CueSheetInput],
    tracks: &mut [TrackInput],
) -> DbResult<()> {
    let mut file_keys = HashMap::new();
    let mut cue_keys = HashMap::new();
    let mut unicode_files = None;
    let mut unicode_cues = None;
    for f in files {
        let path = crate::identity::normalize_portable_library_path(&f.abs_path);
        let mut old = one_string(
            tx,
            "SELECT file_key FROM physical_files WHERE portable_path=?1 COLLATE NOCASE",
            &path,
        )?;
        if old.is_none() {
            old = unicode_path(
                tx,
                &path,
                "SELECT portable_path,file_key FROM physical_files",
                &mut unicode_files,
            )?;
        }
        if let Some(old) = old.filter(|k| k != &f.file_key) {
            let occupied: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM physical_files WHERE file_key=?1)",
                [&f.file_key],
                |r| r.get(0),
            )?;
            if occupied {
                return Err(DbError::Sync("扫描文件标识已被另一文件占用".into()));
            }
            file_keys.insert(std::mem::replace(&mut f.file_key, old.clone()), old);
        } else if let Some(old_path) = tx
            .query_row(
                "SELECT portable_path FROM physical_files WHERE file_key=?1",
                [&f.file_key],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            && !same_path(&old_path, &path)
        {
            return Err(DbError::Sync("扫描文件标识已被另一文件占用".into()));
        }
    }
    for c in cues {
        if let Some(k) = c.audio_file_key.as_ref().and_then(|k| file_keys.get(k)) {
            c.audio_file_key = Some(k.clone());
        }
        let path = c.cue_path.replace('\\', "/");
        let mut old = one_string(
            tx,
            "SELECT cue_key FROM cue_sheets WHERE replace(cue_path,char(92),'/')=?1 COLLATE NOCASE",
            &path,
        )?;
        if old.is_none() {
            old = unicode_path(
                tx,
                &path,
                "SELECT cue_path,cue_key FROM cue_sheets",
                &mut unicode_cues,
            )?;
        }
        let named: Option<String> = tx
            .query_row(
                "SELECT cue_path FROM cue_sheets WHERE cue_key=?1",
                [&c.cue_key],
                |r| r.get(0),
            )
            .optional()?;
        if named.is_some_and(|p| !same_path(&p, &path)) {
            return Err(DbError::Sync(
                "扫描索引的 CUE 文件标识已被另一张表单占用".into(),
            ));
        }
        if let Some(old) = old.filter(|k| k != &c.cue_key) {
            cue_keys.insert(std::mem::replace(&mut c.cue_key, old.clone()), old);
        }
    }
    let mut claimed = std::collections::HashSet::new();
    let mut last_file: Option<(String, FileCandidates)> = None;
    for t in tracks {
        if let Some(k) = file_keys.get(&t.file_key) {
            t.file_key = k.clone();
        }
        if let Some(k) = t.cue_sheet_key.as_ref().and_then(|k| cue_keys.get(k)) {
            t.cue_sheet_key = Some(k.clone());
        }
        let mut raw = t
            .source_payload_json
            .as_deref()
            .map(serde_json::from_str::<Value>)
            .transpose()?
            .unwrap_or_else(|| json!({}));
        if !raw.is_object() {
            return Err(DbError::invalid_arg("本地扫描来源记录不是对象"));
        }
        let mut context = raw.clone();
        context["source"] = json!("local");
        context["filePath"] = json!(t.file_path);
        context["id"] = json!(t.id);
        let is_cue = t.cue_sheet_key.is_some() || t.cue_start_sec.is_some();
        let is_sacd = t.sacd_iso_track.is_some();
        let key = publishable_key(&context, is_cue, is_sacd)?;
        let slot = slot(
            tx,
            &context,
            t.cue_sheet_key.as_deref(),
            t.cue_track_no,
            is_cue,
            is_sacd,
        )?;
        let mut found = std::collections::HashSet::new();
        // The original Track ID in an offline catalog source also outlives a removed library row.
        if let Some(key) = &key
            && let Some(catalog_id) = tx
                .query_row(
                    "SELECT track_id FROM catalog_sources WHERE source_key=?1 AND provider='local'",
                    [key],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
        {
            found.insert(catalog_id);
        }
        if last_file
            .as_ref()
            .is_none_or(|(file, _)| file != &t.file_key)
        {
            last_file = Some((t.file_key.clone(), FileCandidates::load(tx, &t.file_key)?));
        }
        let candidates = &last_file.as_ref().unwrap().1;
        let path = t.file_path.replace('\\', "/").to_lowercase();
        if let Some(slot) = slot.as_ref()
            && let Some(ids) = candidates.slots.get(&(path, slot.clone()))
        {
            found.extend(ids.iter().cloned());
        }
        if let Some(key) = key.as_ref()
            && let Some(ids) = candidates.keys.get(key)
        {
            found.extend(ids.iter().cloned());
        }
        if found.len() > 1 {
            return Err(DbError::Sync(
                "同一物理选择器存在多个曲目身份，未合并".into(),
            ));
        }
        let resolved = found.into_iter().next().unwrap_or_else(|| t.id.clone());
        let named = get_track_by_id_conn(tx, &t.id)?;
        if named.is_some() && resolved != t.id {
            return Err(DbError::Sync("扫描曲目 ID 已被另一来源占用".into()));
        }
        if let Some(old) = get_track_by_id_conn(tx, &resolved)? {
            let data = source_track(tx, &old)?;
            let exact = key
                .as_ref()
                .is_some_and(|k| source_key(&data).ok().as_ref() == Some(k));
            let old_slot = slot_of_record(tx, &old, &data)?;
            if old.source != "local"
                || !same_path(&old.portable_path, &t.file_path)
                || !exact && (slot.is_none() || old_slot != slot)
            {
                return Err(DbError::Sync("原有曲目 ID 指向其他物理来源，未重绑".into()));
            }
            if t.album_id.as_ref().is_none_or(|s| s.trim().is_empty()) {
                t.album_id = old.album_key.strip_prefix("id:").map(str::to_owned);
            }
            if t.source_track_id.is_none() {
                t.source_track_id = old.source_track_id;
            }
            if old.added_at > 0 {
                t.added_at = old.added_at;
            }
        }
        if !claimed.insert(resolved.clone()) {
            return Err(DbError::Sync("扫描批次中存在重复的曲目选择器".into()));
        }
        t.id = resolved;
        let retained: Option<String> = tx
            .query_row(
                "SELECT source_payload_json FROM track_ext WHERE track_id=?1",
                [&t.id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        if let Some(old) = retained {
            let mut prior: Value = serde_json::from_str(&old)?;
            let object = prior
                .as_object_mut()
                .ok_or_else(|| DbError::invalid_arg("保留的来源记录不是对象"))?;
            if let Some(input) = raw.as_object_mut() {
                object.extend(std::mem::take(input));
            }
            // A whole-file rescan can supersede a former selector of the same Track ID.
            if t.cue_sheet_key.is_none() && t.cue_start_sec.is_none() {
                object.remove("cueRange");
            }
            if t.sacd_iso_track.is_none() {
                object.remove("subTrack");
                object.remove("sacdSource");
            }
            t.source_payload_json = Some(prior.to_string());
        }
    }
    Ok(())
}

fn same_path(a: &str, b: &str) -> bool {
    a.replace('\\', "/").to_lowercase() == b.replace('\\', "/").to_lowercase()
}

// SQLite NOCASE covers ASCII. On an indexed miss for a cased non-ASCII name,
// resolve Windows Unicode casing once per scan batch, without a custom on-disk collation.
fn unicode_path(
    conn: &Connection,
    path: &str,
    sql: &str,
    cache: &mut Option<HashMap<String, Option<String>>>,
) -> DbResult<Option<String>> {
    if !path
        .chars()
        .any(|c| !c.is_ascii() && (c.is_uppercase() || c.is_lowercase()))
    {
        return Ok(None);
    }
    if cache.is_none() {
        let mut map = HashMap::new();
        let mut st = conn.prepare(sql)?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (p, k) = row?;
            map.entry(p.replace('\\', "/").to_lowercase())
                .and_modify(|v| *v = None)
                .or_insert(Some(k));
        }
        *cache = Some(map);
    }
    match cache
        .as_ref()
        .unwrap()
        .get(&path.replace('\\', "/").to_lowercase())
    {
        Some(None) => Err(DbError::Sync("同一曲库路径对应多个历史标识，未覆盖".into())),
        Some(Some(key)) => Ok(Some(key.clone())),
        None => Ok(None),
    }
}
fn one_string(tx: &Connection, sql: &str, key: &str) -> DbResult<Option<String>> {
    let mut st = tx.prepare_cached(sql)?;
    let mut rows = st.query([key])?;
    let first = rows.next()?.map(|r| r.get(0)).transpose()?;
    if rows.next()?.is_some() {
        return Err(DbError::Sync("同一路径对应多个已有标识，未覆盖".into()));
    }
    Ok(first)
}
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) enum Slot {
    Plain,
    Cue(String, i64),
    Sacd(String, i64),
}
#[derive(Default)]
struct FileCandidates {
    slots: HashMap<(String, Slot), Vec<String>>,
    keys: HashMap<String, Vec<String>>,
}
impl FileCandidates {
    fn load(tx: &Transaction<'_>, file_key: &str) -> DbResult<Self> {
        let mut set = Self::default();
        let mut st =
            tx.prepare_cached("SELECT id FROM tracks WHERE source='local' AND file_key=?1")?;
        let ids = st
            .query_map([file_key], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        for id in ids {
            let row =
                get_track_by_id_conn(tx, &id)?.ok_or_else(|| DbError::NotFound(id.clone()))?;
            let raw = source_track(tx, &row)?;
            if let Some(slot) = slot_of_record(tx, &row, &raw)? {
                set.slots
                    .entry((row.portable_path.replace('\\', "/").to_lowercase(), slot))
                    .or_default()
                    .push(id.clone());
            }
            set.keys.entry(source_key(&raw)?).or_default().push(id);
        }
        Ok(set)
    }
}
pub(super) fn sacd_slot(v: &str) -> Option<Slot> {
    if let Some((_, q)) = v.rsplit_once('?') {
        let area = q.split('&').find_map(|p| p.strip_prefix("area="))?;
        let number = q
            .split('&')
            .find_map(|p| p.strip_prefix("track="))?
            .parse::<i64>()
            .ok()?;
        if !area.is_empty() && number > 0 {
            return Some(Slot::Sacd(area.to_lowercase(), number));
        }
    }
    let (area, i) = v.split_once(':')?;
    let n = i.parse::<i64>().ok()?;
    if !area.is_empty() && n > 0 {
        Some(Slot::Sacd(area.to_lowercase(), n))
    } else {
        None
    }
}
fn slot(
    tx: &Connection,
    raw: &Value,
    cue_key: Option<&str>,
    cue_no: Option<i64>,
    is_cue: bool,
    is_sacd: bool,
) -> DbResult<Option<Slot>> {
    if is_cue || raw["cueRange"].is_object() {
        let path = raw["cueSheetPath"]
            .as_str()
            .filter(|p| !p.is_empty())
            .map(str::to_owned);
        let path = if path.is_some() {
            path
        } else if let Some(key) = cue_key {
            tx.query_row(
                "SELECT cue_path FROM cue_sheets WHERE cue_key=?1",
                [key],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        } else {
            None
        };
        let key = path
            .map(|s| s.replace('\\', "/").to_lowercase())
            .or_else(|| cue_key.map(|s| format!("key:{s}")));
        return Ok(key
            .zip(cue_no.filter(|n| *n > 0))
            .map(|(p, n)| Slot::Cue(p, n)));
    }
    if is_sacd || !raw["subTrack"].is_null() || !raw["sacdSource"].is_null() {
        return Ok(raw["subTrack"]
            .as_str()
            .and_then(sacd_slot)
            .or_else(|| raw["sacdSource"].as_str().and_then(sacd_slot)));
    }
    Ok(Some(Slot::Plain))
}
fn slot_of_record(tx: &Connection, record: &TrackRecord, raw: &Value) -> DbResult<Option<Slot>> {
    slot(
        tx,
        raw,
        record.cue_sheet_key.as_deref(),
        record.cue_track_no.or(record.track_number),
        record.cue_start_sec.is_some() || record.cue_sheet_key.is_some(),
        record.sacd_iso_track.is_some(),
    )
}
