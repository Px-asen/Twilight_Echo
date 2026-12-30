//! One row per recording, in playlist order. Hidden sources and playlist-specific
//! pins are applied after recording identity and source priority, as in aggregatePlaylistView.ts.
use crate::{
    DbResult,
    library::{LibrarySort, SortDirection},
    logical_tracks::{Variant, build},
    music_search::{VersionStamp, read_versions},
    playlist_migration::source_key,
    playlist_view::{PlaylistQuery, PlaylistSnapshot, read_rows_conn},
};
use rusqlite::Connection;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};
#[derive(Debug, Clone)]
pub struct AggregateVariant {
    pub source: String,
    pub title: String,
    pub artist: String,
}
#[derive(Debug, Clone)]
pub struct AggregateRow {
    pub anchor: String,
    pub members: Vec<String>,
    pub choices: Vec<AggregateVariant>,
    pub selected_source: String,
    pub variants: Vec<String>,
    pub preference_unavailable: bool,
    pub pinned: bool,
}
#[derive(Debug, Clone)]
pub struct AggregateView {
    pub rows: Vec<AggregateRow>,
    pub counts: BTreeMap<String, usize>,
    pub hidden: HashSet<String>,
    pub version: VersionStamp,
}

pub(crate) fn project(
    conn: &Connection,
    view: &mut PlaylistSnapshot,
    query: &PlaylistQuery,
) -> DbResult<()> {
    let (stamp, versions) = read_versions(conn)?;
    let meta: Value = serde_json::from_str(&view.playlist.metadata_json)?;
    let hidden: HashSet<String> = meta["hiddenSources"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let mut inputs = Vec::with_capacity(view.entry_ids.len());
    let mut entries = HashMap::new();
    let mut counts = BTreeMap::new();
    for start in (0..view.entry_ids.len()).step_by(200) {
        for (_, r) in read_rows_conn(conn, view, start..start + 200)? {
            let item = r.queue_item()?;
            let mut dto: Value =
                serde_json::from_str(item.snapshot_json.as_deref().unwrap_or("{}"))?;
            if let Some(o) = dto.as_object_mut() {
                for k in [
                    "cover",
                    "coverSource",
                    "picUrl",
                    "lyrics",
                    "translatedLyrics",
                    "romanization",
                    "nativeProviderAudio",
                ] {
                    o.remove(k);
                }
            }
            let v = Variant::new(dto, Some(&r.item.source), None, true, 1.)?;
            *counts.entry(v.source.clone()).or_insert(0) += 1;
            entries
                .entry(source_key(&v.track)?)
                .or_insert(r.item.entry_id);
            inputs.push(v);
        }
    }
    for h in &hidden {
        counts.entry(h.clone()).or_insert(0);
    }
    let mut rows = Vec::new();
    let terms = query.search.trim().to_lowercase();
    let mut duration = 0.;
    for group in build(inputs, &versions)? {
        let anchor = group
            .variants
            .iter()
            .filter_map(|v| v.track["id"].as_str())
            .min_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()))
            .unwrap_or_default()
            .to_owned();
        let visible = group
            .variants
            .iter()
            .filter(|v| !hidden.contains(&v.source))
            .collect::<Vec<_>>();
        let Some(first) = visible.first().copied() else {
            continue;
        };
        let pin = meta["variantPreferences"][&anchor]
            .as_str()
            .and_then(|s| visible.iter().copied().find(|v| v.source == s));
        let selected = pin.unwrap_or(first);
        let track = &selected.track;
        let unavailable = pin.is_none()
            && versions
                .version(track)?
                .and_then(|v| v.preferred_source.as_ref())
                .filter(|s| !s.is_empty())
                .is_some_and(|s| {
                    !visible
                        .iter()
                        .any(|v| source_key(&v.track).is_ok_and(|key| &key == s))
                });
        let text = |k: &str| track[k].as_str().unwrap_or("");
        let (title, artist, album) = (text("title"), text("artist"), text("album"));
        let dur = track["duration"].as_f64().unwrap_or(0.);
        if !terms.is_empty() {
            let fields = crate::search::PreparedSearchFields::from_metadata(
                title,
                artist,
                album,
                text("fileName"),
                None,
                None,
                None,
                0,
                false,
            );
            let hay = format!(
                "{title} {artist} {album} {} {} {}",
                fields.title_initials, fields.artist_initials, fields.album_initials
            )
            .to_lowercase();
            if !terms.split_whitespace().all(|t| hay.contains(t)) {
                continue;
            }
        }
        let key = match query.sort {
            Some(LibrarySort::Title) => crate::pinyin::build_zh_sort_key(title),
            Some(LibrarySort::Artist) => {
                crate::pinyin::build_zh_sort_key(&format!("{artist}\0{album}\0{title}"))
            }
            _ => vec![],
        };
        let used = source_key(track)?;
        let entry = entries
            .get(&used)
            .ok_or_else(|| crate::DbError::NotFound("聚合音源条目已变化".into()))?
            .clone();
        rows.push((
            entry,
            key,
            dur,
            AggregateRow {
                anchor,
                members: group
                    .variants
                    .iter()
                    .filter_map(|v| {
                        source_key(&v.track)
                            .ok()
                            .and_then(|k| entries.get(&k).cloned())
                    })
                    .collect(),
                choices: visible
                    .iter()
                    .map(|v| AggregateVariant {
                        source: v.source.clone(),
                        title: v.track["title"].as_str().unwrap_or("").into(),
                        artist: v.track["artist"].as_str().unwrap_or("").into(),
                    })
                    .collect(),
                selected_source: selected.source.clone(),
                variants: visible.iter().map(|v| v.source.clone()).collect(),
                preference_unavailable: unavailable,
                pinned: pin.is_some(),
            },
        ));
        duration += dur;
    }
    if let Some(sort) = query.sort {
        rows.sort_by(|a, b| {
            let ord = if sort == LibrarySort::Duration {
                a.2.total_cmp(&b.2)
            } else {
                a.1.cmp(&b.1)
            };
            if query.direction == SortDirection::Desc {
                ord.reverse()
            } else {
                ord
            }
        });
    }
    view.entry_ids = rows.iter().map(|r| r.0.clone()).collect::<Vec<_>>().into();
    view.total_duration = duration;
    view.aggregate = Some(Arc::new(AggregateView {
        rows: rows.into_iter().map(|r| r.3).collect(),
        counts,
        hidden,
        version: stamp,
    }));
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AggregateEdit {
    ToggleSource(String),
    Choose { index: usize, source: String },
    RemoveRecording(usize),
    TogglePin,
}

pub fn edit(db: &crate::TwilightDb, view: &PlaylistSnapshot, cmd: AggregateEdit) -> DbResult<()> {
    let data = view
        .aggregate
        .as_ref()
        .ok_or_else(|| crate::DbError::invalid_arg("请先开启同录音合并显示"))?;
    db.write(|tx|{
        crate::playlist_view::validate_snapshot(tx,view)?;
        let id=&view.playlist.id;let mut doc:Value=serde_json::from_str(&view.playlist.metadata_json)?;let now=crate::library::now_epoch_ms();
        match cmd{
            AggregateEdit::ToggleSource(source)=>{
                if !data.counts.contains_key(&source){return Err(crate::DbError::NotFound("音源已变化".into()))}
                let mut hidden=data.hidden.clone();if !hidden.remove(&source){
                    hidden.insert(source);
                    if data.counts.keys().all(|s|hidden.contains(s)){return Err(crate::DbError::invalid_arg("至少要保留一个显示的音源"))}
                }let mut list=hidden.into_iter().collect::<Vec<_>>();list.sort();doc["hiddenSources"]=serde_json::json!(list);
            }
            AggregateEdit::Choose{index,source}=>{
                let r=data.rows.get(index).filter(|r|r.variants.contains(&source)).ok_or_else(||crate::DbError::NotFound("所选版本已变化".into()))?;
                if !doc["variantPreferences"].is_object(){doc["variantPreferences"]=serde_json::json!({})}
                let prefs=doc["variantPreferences"].as_object_mut().unwrap();if r.pinned&&r.selected_source==source{prefs.remove(&r.anchor);}else{prefs.insert(r.anchor.clone(),source.into());}
            }
            AggregateEdit::TogglePin=>{if doc["pinnedAt"].as_str().is_some(){doc.as_object_mut().unwrap().remove("pinnedAt");}else{doc["pinnedAt"]=tx.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ','now')",[],|r|r.get::<_,String>(0))?.into();}}
            AggregateEdit::RemoveRecording(index)=>{
                let r=data.rows.get(index).ok_or_else(||crate::DbError::NotFound("所选录音已变化".into()))?;
                for entry in &r.members{tx.execute("DELETE FROM playlist_items WHERE playlist_id=?1 AND entry_id=?2",rusqlite::params![id,entry])?;}
                let ordered=tx.prepare("SELECT entry_id FROM playlist_items WHERE playlist_id=?1 ORDER BY position")?.query_map([id],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
                for(i,entry)in ordered.iter().enumerate(){tx.execute("UPDATE playlist_items SET position=?1 WHERE playlist_id=?2 AND entry_id=?3",rusqlite::params![i as i64,id,entry])?;}
                if let Some(p)=doc["variantPreferences"].as_object_mut(){p.remove(&r.anchor);}
            }
        }
        tx.execute("UPDATE playlists SET metadata_json=?1,revision=revision+1,updated_at=?2 WHERE id=?3",rusqlite::params![doc.to_string(),now,id])?;
        crate::library::bump_browse_revision_tx(tx,"playlists",now)?;Ok(())
    })
}
