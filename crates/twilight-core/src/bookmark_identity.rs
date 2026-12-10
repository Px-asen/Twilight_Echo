//! Source-key contract shared with core/bookmarks/controller.ts. A streaming URL is
//! transport, not identity. A document grant is transport too, when the scanner
//! supplied a logical SAF document track ID.
use crate::error::CoreResult;
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;
use twilight_db::{TwilightDb, identity::normalize_portable_library_path, queue::QueueEntryView};

static SAF_TRACK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(local:(?:saf|cue):[a-f0-9]{24}|local:sacd:[a-f0-9]{24}:(?:stereo|multichannel):[1-9][0-9]*)(?:@(.+))?$").unwrap()
});
static DOCUMENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^content://([^/?#]+)/(?:tree/[^/?#]+/)?document/([^/?#]+)(?:[?#].*)?$").unwrap()
});

fn js_number(n: f64) -> String {
    if n == 0. {
        return "0".into();
    }
    if (1e-6..1e21).contains(&n.abs()) {
        return n.to_string();
    }
    let s = format!("{n:e}");
    let (m, e) = s.split_once('e').unwrap();
    let exp = e.parse::<i32>().unwrap();
    format!("{m}e{exp:+}")
}
fn str_field<'a>(v: &'a Value, n: &str) -> Option<&'a str> {
    v.get(n).and_then(Value::as_str)
}
fn path_of(v: &Value) -> Option<&str> {
    str_field(v, "filePath").or_else(|| str_field(v, "portablePath"))
}
pub(super) fn source_key(id: &str, t: &Value) -> String {
    let source = str_field(t, "source").unwrap_or("local");
    let path = path_of(t).unwrap_or("");
    if source != "local" || path.is_empty() {
        return format!("{source}:{id}");
    }
    if let (Some(track), Some(doc)) = (SAF_TRACK.captures(id), DOCUMENT.captures(path)) {
        let authority = &doc[1];
        return if track.get(2).is_some() || authority == "com.android.externalstorage.documents" {
            format!("saf:{id}")
        } else {
            format!("saf:{id}@{authority}")
        };
    }
    if let Some(sub) = str_field(t, "subTrack").filter(|s| !s.is_empty()) {
        return format!("local:{path}#{sub}");
    }
    if let Some(cue) = t.get("cueRange").filter(|v| !v.is_null()) {
        let start = cue
            .get("startSeconds")
            .map(|v| match v {
                Value::Number(n) => js_number(n.as_f64().unwrap()),
                Value::String(s) => s.clone(),
                v => v.to_string(),
            })
            .unwrap_or_else(|| "undefined".into());
        return format!("local:{path}#cue:{start}");
    }
    format!("local:{path}")
}

const NO_DISC_SELECTOR: &str = "缺少 SACD 区域与分轨标识；重新扫描光盘镜像后可使用此轨书签";
const NO_DISC_SELECTOR_EN: &str =
    "Missing SACD area and track selector; rescan the disc image to use bookmarks for this track";
pub(super) fn unavailable(error: &crate::error::CoreError) -> bool {
    matches!(
        error,
        crate::error::CoreError::Db(twilight_db::DbError::InvalidArgument(s))
            if s == NO_DISC_SELECTOR || s == NO_DISC_SELECTOR_EN
    )
}
fn no_disc_selector_msg(locale: crate::i18n::AppLocale) -> &'static str {
    crate::i18n::pick(locale, NO_DISC_SELECTOR, NO_DISC_SELECTOR_EN)
}
fn checked_source_key(
    id: &str,
    value: &Value,
    disc_index_only: bool,
    locale: crate::i18n::AppLocale,
) -> twilight_db::DbResult<String> {
    let key = source_key(id, value);
    // A numeric track index has no area. The playback engine may synthesize a
    // stereo URI to try playback, but it is not evidence of bookmark ownership.
    if disc_index_only
        && key.starts_with("local:")
        && str_field(value, "subTrack").is_none_or(str::is_empty)
    {
        return Err(twilight_db::DbError::invalid_arg(no_disc_selector_msg(
            locale,
        )));
    }
    Ok(key)
}
fn resolve_source(
    db: &TwilightDb,
    entry: &QueueEntryView,
    locale: crate::i18n::AppLocale,
) -> CoreResult<String> {
    resolve_track_source(db,&entry.track_id,entry.track.as_ref(),entry.snapshot_json.as_deref(),locale)
}
pub(super) fn library_key(db:&TwilightDb,track:&twilight_db::library::TrackRecord,locale:crate::i18n::AppLocale)->CoreResult<String>{
    resolve_track_source(db,&track.id,Some(track),None,locale)
}
fn resolve_track_source(db:&TwilightDb,id:&str,track:Option<&twilight_db::library::TrackRecord>,snapshot:Option<&str>,locale:crate::i18n::AppLocale)->CoreResult<String>{
    let mut snap:Value=snapshot.map(serde_json::from_str).transpose()?.unwrap_or(Value::Null);
    if snap["cueRange"].is_null()
        && let Some(start) = snap["cueStartSec"].as_f64()
    {
        snap["cueRange"] = json!({"startSeconds":start});
    }
    let Some(tr) = track else {
        return Ok(checked_source_key(
            id,
            &snap,
            snap["sacdIsoTrack"].is_number(),
            locale,
        )?);
    };
    // A saved queue can carry an explicit provider/segment with an ID also used by
    // a library row. The stored source still owns that occurrence.
    if str_field(&snap, "source").is_some_and(|s| s != tr.source)
        || path_of(&snap).is_some_and(|s| {
            !s.is_empty() && normalize_portable_library_path(s) != tr.portable_path
        })
        || snap["playlistSourceSnapshot"] == true
    {
        return Ok(checked_source_key(
            id,
            &snap,
            snap["sacdIsoTrack"].is_number(),
            locale,
        )?);
    }
    if tr.source != "local" {
        return Ok(format!("{}:{id}", tr.source));
    }
    let key=db.read(|c|{
        let (payload,physical):(Option<String>,Option<String>)=c.query_row("SELECT (SELECT source_payload_json FROM track_ext WHERE track_id=?1),(SELECT abs_path FROM physical_files WHERE file_key=?2)",(&tr.id,&tr.file_key),|r|Ok((r.get(0)?,r.get(1)?)))?;
        let raw:Value=payload.as_deref().map(serde_json::from_str).transpose()?.unwrap_or(Value::Null);
        let mut track=twilight_db::music_search::track_data_with_payload(tr,payload.as_deref())?;
        // track_data intentionally normalizes filePath for the playback engine.
        // Bookmarks retain the original JS string, including Windows separators.
        let path=path_of(&raw).into_iter().chain(physical.as_deref()).chain(path_of(&snap)).find(|s|normalize_portable_library_path(s)==tr.portable_path).unwrap_or(&tr.portable_path);
        track["filePath"]=json!(path);
        if let Some(sub)=str_field(&snap,"subTrack").filter(|s|!s.is_empty()){track["subTrack"]=json!(sub)}
        if let Some(cue)=snap.get("cueRange").filter(|c|!c.is_null()){track["cueRange"]=cue.clone();}
        checked_source_key(id,&track,tr.sacd_iso_track.is_some(),locale)
    })?;
    Ok(key)
}

/// Old local-id keys encode the ID without rounding or discarding a selector. Other
/// native spelling changes require matching stored trackId metadata. A path-only
/// streaming URL or selector-less CUE snapshot is never an ownership proof.
pub(super) fn resolve(db: &TwilightDb, entry: &QueueEntryView) -> CoreResult<String> {
    resolve_for(db, entry, crate::i18n::AppLocale::ZhCn)
}

pub(super) fn resolve_for(
    db: &TwilightDb,
    entry: &QueueEntryView,
    locale: crate::i18n::AppLocale,
) -> CoreResult<String> {
    let key = resolve_source(db, entry, locale)?;
    flag_collapsed_source(db, entry, &key)?;
    if let Some(tr) = &entry.track
        && tr.source == "local"
    {
        let (old, lossless_id) = if tr.portable_path.is_empty() {
            (format!("local-id:{}", tr.id), true)
        } else if let Some(i) = tr.sacd_iso_track {
            (format!("local:{}#sacd:{i}", tr.portable_path), false)
        } else if let Some(n) = tr.cue_start_sec {
            (format!("local:{}#cue:{n:.3}", tr.portable_path), false)
        } else {
            (format!("local:{}", tr.portable_path), false)
        };
        if old != key && (key.starts_with("local:") || key.starts_with("saf:")) {
            // Do not move a collision, an original Electron key or another
            // provider's row. Only an old GPUI key with positive evidence can move.
            let owned = "track_id=?1 AND ((?3 AND note IN ('manual','resume')) OR (json_valid(note) AND json_extract(CASE WHEN json_valid(note) THEN note END,'$.trackId')=?2 AND json_extract(CASE WHEN json_valid(note) THEN note END,'$.bookmarkKeyVersion') IS NULL AND json_extract(CASE WHEN json_valid(note) THEN note END,'$.createdAt') IS NULL))";
            let any = db.read(|c| {
                Ok(c.query_row(
                    &format!("SELECT EXISTS(SELECT 1 FROM bookmarks WHERE {owned})"),
                    rusqlite::params![old, tr.id, lossless_id],
                    |r| r.get::<_, bool>(0),
                )?)
            })?;
            if any {
                if entry.snapshot_json.is_some() {
                    let mut linked = entry.clone();
                    linked.snapshot_json = None;
                    if resolve_source(db, &linked, locale)? != key {
                        return Ok(key);
                    }
                }
                db.write(|tx|{
                tx.execute(&format!("UPDATE bookmarks SET track_id=?4,note=json_set(CASE WHEN json_valid(note) THEN note ELSE json_object('kind',note) END,'$.bookmarkKeyVersion',2,'$.trackId',?2,'$.legacyKey',?1) WHERE {owned}"),rusqlite::params![old,tr.id,lossless_id,key])?;
                Ok(())
            })?;
            }
        }

        if tr.sacd_iso_track.is_some() || tr.cue_start_sec.is_some() {
            // Older native rows rounded CUE starts and dropped the SACD area.
            // A matching tag/ID may already have adopted the row above; plain
            // records retain the original key and are explicitly recoverable.
            let legacy = "track_id=?1 AND note IN ('manual','resume','')";
            let unresolved=db.read(|c|{
                if !c.query_row(&format!("SELECT EXISTS(SELECT 1 FROM bookmarks WHERE {legacy})"),[&old],|r|r.get::<_,bool>(0))?{return Ok(false)}
                if old!=key{return Ok(true)}
                Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM tracks WHERE portable_path=?1 AND id!=?2 AND ((?3 IS NOT NULL AND sacd_iso_track=?3) OR (?4 IS NOT NULL AND cue_start_sec!=?4 AND printf('%.3f',cue_start_sec)=printf('%.3f',?4))))",rusqlite::params![tr.portable_path,tr.id,tr.sacd_iso_track,tr.cue_start_sec],|r|r.get::<_,bool>(0))?)
            })?;
            if unresolved {
                db.write(|tx|{tx.execute(&format!("UPDATE bookmarks SET note=json_object('kind',CASE WHEN note='resume' THEN 'resume' ELSE 'manual' END,'unresolvedSourceKey',track_id) WHERE {legacy}"),[&old])?;Ok(())})?;
            }
        }
    }
    Ok(key)
}

/// Unqualified legacy snapshots have no source or segment. Keep the original row
/// and remember the ambiguity if it could also denote the current whole file.
fn flag_collapsed_source(db: &TwilightDb, e: &QueueEntryView, key: &str) -> CoreResult<()> {
    let snap: Value = e
        .snapshot_json
        .as_deref()
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or(Value::Null);
    let path = path_of(&snap)
        .or_else(|| e.track.as_ref().map(|t| t.portable_path.as_str()))
        .unwrap_or("");
    if path.is_empty() {
        return Ok(());
    }
    let portable = normalize_portable_library_path(path);
    let raw_base = format!("local:{path}");
    let portable_base = format!("local:{portable}");
    // Indexed absence check; normal profiles pay no scan of the library or queue.
    let legacy_sql = "track_id IN (?1,?2) AND note IN ('manual','resume','')";
    let exists = db.read(|c| {
        Ok(c.query_row(
            &format!("SELECT EXISTS(SELECT 1 FROM bookmarks WHERE {legacy_sql})"),
            (&raw_base, &portable_base),
            |r| r.get::<_, bool>(0),
        )?)
    })?;
    if !exists {
        return Ok(());
    }
    let loss = key != raw_base && key != portable_base;
    let evidence=loss || db.read(|c|Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM tracks WHERE portable_path=?1 AND (cue_start_sec IS NOT NULL OR sacd_iso_track IS NOT NULL OR source!='local')) OR EXISTS(SELECT 1 FROM playlist_items WHERE portable_path=?1 AND (json_type(snapshot_json,'$.cueRange')='object' OR json_type(snapshot_json,'$.subTrack')='text' OR source!='local')) OR EXISTS(SELECT 1 FROM queue_snapshots WHERE json_extract(payload_json,'$.filePath') IN (?2,?3) AND (json_type(payload_json,'$.cueRange')='object' OR json_type(payload_json,'$.subTrack')='text' OR coalesce(json_extract(payload_json,'$.source'),'local')!='local'))",rusqlite::params![portable,path,e.track.as_ref().map(|t|t.portable_path.as_str())],|r|r.get::<_,bool>(0))?))?;
    if evidence {
        db.write(|tx|{tx.execute(&format!("UPDATE bookmarks SET note=json_object('kind',CASE WHEN note='resume' THEN 'resume' ELSE 'manual' END,'unresolvedSourceKey',track_id) WHERE {legacy_sql}"),(&raw_base,&portable_base))?;Ok(())})?;
    }
    Ok(())
}
