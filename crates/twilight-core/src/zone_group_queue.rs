//! Keep the group topology secret-free; only its separate SQLite queue and cursor are restored.
use super::*;
use twilight_db::{
    TwilightDb,
    queue::{
        QueueEntryView, QueueOrder, clone_library_queue, create_library_queue, set_queue_references,
    },
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupBookmark {
    pub queue_id: String,
    pub index: usize,
    pub position: f64,
    pub volume: f32,
}

pub(crate) fn restore_entry(row: QueueEntryView) -> ZoneQueueEntry {
    let provider_source=crate::hub::provider_audio::source(&row);
    if let Some(t) = row.track {
        return ZoneQueueEntry {
            track_id: t.id,
            title: t.title,
            artist: t.artist,
            album: t.album,
            cover_ref: t.cover_ref,
            duration: t.duration,
            file_path: t.portable_path,
            sample_rate: t.sample_rate.map(|v| v as _),
            bit_depth: t.bits_per_sample.map(|v| v as _),
            codec: (!t.codec.is_empty()).then_some(t.codec),
        };
    }
    if let Some(raw) = &row.snapshot_json
        && let Ok(snapshot) = serde_json::from_str::<ZoneQueueEntry>(raw)
    {
        return snapshot;
    }
    if let Some(raw) = &row.snapshot_json
        && let Ok(v) = serde_json::from_str::<serde_json::Value>(raw)
    {
        let text = |k: &str| v.get(k).and_then(|v| v.as_str()).map(str::to_owned);
        return ZoneQueueEntry {
            track_id: row.track_id.clone(),
            title: text("title").unwrap_or(row.track_id),
            artist: text("artist").unwrap_or_default(),
            album: text("album").unwrap_or_default(),
            cover_ref: text("coverRef"),
            duration: v["duration"].as_f64().unwrap_or(0.),
            file_path: provider_source.or_else(||text("streamUrl")).or_else(||text("filePath"))
                .or_else(|| text("source"))
                .unwrap_or_default(),
            sample_rate: v["sampleRate"].as_u64().and_then(|x| x.try_into().ok()),
            bit_depth: v["bitDepth"].as_u64().and_then(|x| x.try_into().ok()),
            codec: text("codec").or_else(|| text("format")),
        };
    }
    ZoneQueueEntry {
        track_id: row.track_id.clone(),
        title: row.track_id,
        artist: String::new(),
        album: String::new(),
        cover_ref: None,
        duration: 0.,
        file_path: String::new(),
        sample_rate: None,
        bit_depth: None,
        codec: None,
    }
}
pub(super) fn library_matches(db: &TwilightDb, query: &str) -> CoreResult<Vec<ZoneQueueEntry>> {
    library_matches_for(db, query, crate::i18n::AppLocale::ZhCn)
}
pub(super) fn library_matches_for(
    db: &TwilightDb,
    query: &str,
    locale: crate::i18n::AppLocale,
) -> CoreResult<Vec<ZoneQueueEntry>> {
    let q = LibraryQuery {
        search: (!query.trim().is_empty()).then(|| query.trim().to_owned()),
        direction: SortDirection::Asc,
        ..Default::default()
    };
    let snap = query_window_snapshot(db, &q)?;
    if snap.total == 0 {
        return Err(CoreError::NotFound(
            crate::i18n::pick(
                locale,
                "音乐库中没有匹配的曲目",
                "No matching tracks found in library",
            )
            .into(),
        ));
    }
    let reader = LibraryPagedReader::default();
    let mut entries = Vec::with_capacity(snap.total);
    while entries.len() < snap.total {
        let page = reader.hydrate_window(db, &snap, entries.len(), 256)?;
        if page.items.is_empty() {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "曲库在载入时发生变化，请重试",
                    "Library changed while loading; please try again",
                )
                .into(),
            ));
        }
        entries.extend(page.items.into_iter().map(|t| ZoneQueueEntry {
            track_id: t.id,
            title: t.title,
            artist: t.artist,
            album: t.album,
            cover_ref: t.cover_ref,
            duration: t.duration,
            file_path: t.portable_path,
            sample_rate: t.sample_rate.map(|v| v as _),
            bit_depth: t.bits_per_sample.map(|v| v as _),
            codec: (!t.codec.is_empty()).then_some(t.codec),
        }));
    }
    Ok(entries)
}
pub(super) fn read_queue(db: &TwilightDb, id: &str) -> CoreResult<Vec<ZoneQueueEntry>> {
    let mut rows = Vec::new();
    loop {
        let page = read_queue_page(db, id, rows.len(), 256)?;
        let count = page.items.len();
        let total = page.queue.total;
        rows.extend(page.items.into_iter().map(restore_entry));
        if rows.len() >= total || count == 0 {
            break;
        }
    }
    Ok(rows)
}
pub(crate) fn load(
    db: &TwilightDb,
    store: &ZoneSessionsStore,
    catalog: &twilight_bridge::GroupCatalog,
) -> HashMap<String, SyncGroupRuntimeMeta> {
    load_for(db, store, catalog, crate::i18n::AppLocale::ZhCn)
}
pub(crate) fn load_for(
    db: &TwilightDb,
    store: &ZoneSessionsStore,
    catalog: &twilight_bridge::GroupCatalog,
    locale: crate::i18n::AppLocale,
) -> HashMap<String, SyncGroupRuntimeMeta> {
    let mut groups = HashMap::new();
    for desc in &catalog.groups {
        let Some(mark) = store.group_bookmarks.get(&desc.id) else {
            continue;
        };
        let mut m = SyncGroupRuntimeMeta::default();
        match read_queue(db, &mark.queue_id) {
            Ok(entries) => {
                m.queue_index = (!entries.is_empty()).then(|| mark.index.min(entries.len() - 1));
                m.queue_id = Some(mark.queue_id.clone());
                m.queue = Arc::new(entries);
                m.position_secs = mark.position.max(0.);
                m.volume = mark.volume.clamp(0., 1.);
            }
            Err(e) => {
                m.phase = SyncGroupPhase::Failed;
                m.error = Some(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("无法恢复组队列：{e}"),
                    crate::i18n::AppLocale::EnUs => format!("Failed to restore group queue: {e}"),
                });
            }
        }
        groups.insert(desc.id.clone(), m);
    }
    groups
}
fn select_occurrence(
    db: &TwilightDb,
    qid: &str,
    index: usize,
    locale: crate::i18n::AppLocale,
) -> CoreResult<Option<String>> {
    let page = read_queue_page(db, qid, index, 1)?;
    if page.queue.index == index as i64 {
        return Ok(None);
    }
    let entry = page
        .items
        .first()
        .ok_or_else(|| {
            CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "组队列的选中曲目已变化",
                    "Selected track in group queue has changed",
                )
                .into(),
            )
        })?;
    twilight_db::queue::edit_library_queue(
        db,
        qid,
        page.queue.revision,
        twilight_db::queue::LibraryQueueEdit::Select {
            entry_id: entry.entry_id.clone(),
        },
    )?;
    Ok(page.queue.selected_entry_id)
}
impl TwilightRuntime {
    pub(super) fn new_group_queue(
        &self,
        entries: &[ZoneQueueEntry],
        index: usize,
        clone_from: Option<&str>,
    ) -> CoreResult<(String, Vec<ZoneQueueEntry>)> {
        let db = self.app().db();
        if let Some(from) = clone_from {
            let q = clone_library_queue(db, from, None)?;
            return Ok((q.id.clone(), read_queue(db, &q.id)?));
        }
        let items = entries
            .iter()
            .map(|t| {
                Ok(QueueInsertItem {
                    track_id: t.track_id.clone(),
                    snapshot_json: Some(serde_json::to_string(t)?),
                })
            })
            .collect::<CoreResult<Vec<_>>>()?;
        let q = create_library_queue(
            db,
            None,
            &items,
            QueueOrder::Original,
            None,
            Some(index),
            "sync-group",
            None,
        )?;
        Ok((q.id, entries.to_vec()))
    }
    pub(crate) fn persist_group_cursor(&self, id: &str) -> CoreResult<()> {
        let record = {
            let states = self.zones.sync_group_runtime.read();
            let Some(m) = states.get(id) else {
                return Ok(());
            };
            let Some(qid) = m.queue_id.clone() else {
                return Ok(());
            };
            GroupBookmark {
                queue_id: qid,
                index: m.queue_index.unwrap_or(0),
                position: m.position_secs,
                volume: m.volume,
            }
        };
        let db = self.app().db();
        let owner = format!("gpui:sync-group:{id}");
        let mut guard = self.zones.zone_sessions.write();
        let old = guard.group_bookmarks.get(id);
        if old == Some(&record) {
            return Ok(());
        }
        let refs_changed = old.is_none_or(|o| o.queue_id != record.queue_id);
        let old_q = old
            .map(|o| o.queue_id.clone())
            .into_iter()
            .collect::<Vec<_>>();
        if refs_changed {
            let mut both = old_q.clone();
            both.push(record.queue_id.clone());
            set_queue_references(db, &owner, &both)?;
        }
        let old_occurrence = if refs_changed || old.is_some_and(|o| o.index != record.index) {
            match select_occurrence(db, &record.queue_id, record.index, self.app().resolved_locale()) {
                Ok(prev) => prev,
                Err(e) => {
                    if refs_changed {
                        set_queue_references(db, &owner, &old_q)?;
                    }
                    return Err(e);
                }
            }
        } else {
            None
        };
        let mut next = guard.clone();
        next.group_bookmarks.insert(id.into(), record.clone());
        if let Err(e) = next.save_atomic(&self.zones.zones_store_path) {
            if let Some(entry_id) = old_occurrence {
                let q = twilight_db::queue::get_queue_snapshot(db, &record.queue_id)?;
                twilight_db::queue::edit_library_queue(
                    db,
                    &record.queue_id,
                    q.revision,
                    twilight_db::queue::LibraryQueueEdit::Select { entry_id },
                )?;
            }
            if refs_changed {
                set_queue_references(db, &owner, &old_q)?;
            }
            return Err(e);
        }
        *guard = next;
        if refs_changed {
            set_queue_references(db, &owner, &[record.queue_id])?;
        }
        Ok(())
    }
    pub(super) fn forget_group_cursor(&self, id: &str) -> CoreResult<()> {
        let mut guard = self.zones.zone_sessions.write();
        let mut next = guard.clone();
        next.group_bookmarks.remove(id);
        next.save_atomic(&self.zones.zones_store_path)?;
        *guard = next;
        set_queue_references(self.app().db(), &format!("gpui:sync-group:{id}"), &[])?;
        Ok(())
    }
}
