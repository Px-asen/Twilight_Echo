//! A ranking entry's statistics key identifies the recording. A bare provider track ID
//! cannot: a local file and several providers can all use the same ID.
use super::*;
use crate::library_view::LibraryView;
use rusqlite::OptionalExtension;
use twilight_db::library::{LibraryQuery, LibrarySort};

fn displayed_track(conn: &Connection, key: &str) -> twilight_db::DbResult<Option<Value>> {
    let row=conn.query_row("SELECT track_snapshot_json, coalesce(json_extract(track_snapshot_json,'$.id'),json_extract(source_ids_json,'$[0].trackId')),coalesce(json_extract(track_snapshot_json,'$.source'),json_extract(source_ids_json,'$[0].source'),'local') FROM listening_track_stats WHERE stat_key=?1",[key],|r|Ok((r.get::<_,Option<String>>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,String>(2)?))).optional()?;
    let Some((raw, id, src)) = row else {
        return Ok(None);
    };
    if src == "local" {
        let id = if let Some(id) = id {
            conn.query_row(
                "SELECT id FROM tracks WHERE id=?1 AND source IN ('','local')",
                [id],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        } else {
            conn.query_row("SELECT id FROM tracks WHERE logical_track_key=?1 AND source IN ('','local') ORDER BY rowid_seq LIMIT 1",[key],|r|r.get::<_,String>(0)).optional()?
        };
        return Ok(id.map(|id| json!({"id":id,"source":"local"})));
    }
    let Some(id) = id else {
        return Ok(None);
    };
    let Some(mut dto) = raw
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .filter(Value::is_object)
    else {
        return Ok(None);
    };
    dto["id"] = id.into();
    dto["source"] = src.into();
    Ok(Some(dto))
}

impl TwilightRuntime {
    pub async fn play_listening_selection(
        self: &Arc<Self>,
        keys: Vec<String>,
        single: bool,
        expected: PlaybackCoordinatorState,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let rows = self.app.db().read(|c| {
            let tx = c.unchecked_transaction()?;
            let rows = keys
                .iter()
                .map(|key| displayed_track(&tx, key))
                .collect::<twilight_db::DbResult<Vec<_>>>()?;
            tx.commit()?;
            Ok(rows.into_iter().flatten().collect::<Vec<_>>())
        })?;
        let locale = self.app.resolved_locale();
        let first = rows
            .first()
            .ok_or_else(|| CoreError::NotFound(crate::i18n::pick(locale, "没有可播放的记录", "No playable records found").into()))?;
        let mode = if expected.play_mode == PlaybackOrderMode::Heart {
            PlaybackOrderMode::Sequential
        } else {
            expected.play_mode
        };
        let order = if mode == PlaybackOrderMode::Shuffle {
            QueueOrder::Shuffle
        } else {
            QueueOrder::Original
        };
        let cancel = AtomicBool::new(false);
        let (items, index, kind) = if single && first["source"] == "local" {
            let mut view = LibraryView::open(
                self.app.db().clone(),
                &LibraryQuery {
                    sort: LibrarySort::RowOrder,
                    ..Default::default()
                },
            )?;
            let index = view
                .index_of_track(first["id"].as_str().unwrap_or(""))?
                .ok_or_else(|| CoreError::NotFound(crate::i18n::pick(locale, "本地曲目已移除", "Local track was removed").into()))?;
            (view.queue_items()?, index, "library")
        } else {
            let mut items = Vec::with_capacity(rows.len());
            let mut sources = Sources {
                live: Default::default(),
                network: None,
                identities: Default::default(),
                quality: super::super::ncm_quality_str(
                    self.app.settings().snapshot().ncm_playback_quality,
                ),
            };
            for (i, row) in rows.iter().enumerate() {
                let (item, granted) = self
                    .history_member_queue_item(row, &mut sources, i == 0)
                    .await?;
                if i == 0 && granted {
                    self.network_input_provider
                        .provider_audio
                        .get()
                        .ok_or_else(|| CoreError::NotFound(crate::i18n::pick(locale, "音频服务未就绪", "Audio service is not ready").into()))?
                        .prime(&item)
                        .await?;
                }
                items.push(item);
            }
            (items, 0, "analytics")
        };
        self.app
            .playback()
            .play_prepared_list(&expected, &cancel, mode, |db| {
                twilight_db::queue::create_library_queue(
                    db,
                    None,
                    &items,
                    order,
                    Some(crate::playback::to_queue_play_mode(mode)),
                    Some(index),
                    kind,
                    None,
                )
            })
    }
}
