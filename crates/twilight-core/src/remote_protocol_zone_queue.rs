use super::*;
use std::sync::atomic::AtomicBool;
use twilight_db::queue::{
    LibraryQueueEdit, LibraryQueueSnapshot, QueueInsertItem, QueueOrder, QueuePlayMode,
};
pub(super) struct Binding {
    native_revision: u64,
    id: String,
}
pub(super) fn fence(
    current: Option<&LibraryQueueSnapshot>,
    expected: &Value,
    occurrence: bool,
) -> Result<()> {
    if expected.is_null() {
        return if current.is_none() {
            Ok(())
        } else {
            Err(Failure("STALE_REVISION"))
        };
    }
    let Some(q) = current else {
        return Err(Failure("STALE_REVISION"));
    };
    if expected["id"].as_str() != Some(&q.id)
        || expected["revision"].as_i64() != Some(q.revision)
        || occurrence && expected["occurrenceId"] != json!(q.selected_entry_id)
    {
        return Err(Failure("STALE_REVISION"));
    }
    Ok(())
}
impl TwilightRuntime {
    pub(super) async fn original_group_from_query(&self, p: &Value) -> Result<Value> {
        let target = json!({"kind":"group","id":p["groupId"],"revision":p["revision"]});
        self.original_target(&target)?;
        let db = self.app.db().clone();
        let query = p["query"].clone();
        let selected = p["selectedId"].as_str().map(str::to_owned);
        let (plan, index) = tokio::task::spawn_blocking(move || {
            twilight_db::remote_library::query_plan(&db, &query, selected.as_deref())
        })
        .await
        .map_err(|_| Failure("FAILED"))??;
        let items = plan
            .iter()
            .map(|(_, t)| QueueInsertItem {
                track_id: t["id"].as_str().unwrap_or("").into(),
                snapshot_json: Some(t.to_string()),
            })
            .collect::<Vec<_>>();
        self.original_target(&target)?;
        let q = queue::create_library_queue(
            self.app.db(),
            None,
            &items,
            QueueOrder::Original,
            Some(QueuePlayMode::Sequential),
            Some(index),
            "remote-group-query",
            None,
        )?;
        self.adopt_original_zone_queue(&target, &q, 0.).await?;
        Ok(Value::Null)
    }
    pub(super) fn original_target_queue(
        &self,
        kind: &str,
        id: &str,
    ) -> Result<Option<LibraryQueueSnapshot>> {
        if kind == "zone" && id == "local" {
            return Ok(self.app.playback().snapshot().window.map(|w| w.queue));
        }
        if kind == "group" {
            let state = self.zones.sync_group_runtime.read();
            let group = state.get(id).ok_or(Failure("NOT_FOUND"))?;
            return group
                .queue_id
                .as_ref()
                .map(|q| queue::get_queue_snapshot(self.app.db(), q).map_err(Into::into))
                .transpose();
        }
        let store = self.zones.zone_sessions.read();
        let rec = store
            .zones
            .iter()
            .find(|z| z.id == id)
            .ok_or(Failure("UNKNOWN_ZONE"))?;
        let live = self
            .zones
            .independent_decks
            .lock()
            .get(id)
            .map(|d| d.snapshot());
        let index = live.map(|s| s.index).or(rec.queue_index);
        let mut rpc = self.remote_rpc.lock();
        let state = &mut rpc.zones;
        if let Some(id) = &rec.queue_id {
            state.queues.insert(
                rec.id.clone(),
                Binding {
                    native_revision: rec.queue_revision,
                    id: id.clone(),
                },
            );
        }
        if rec.queue.is_empty() && !state.queues.contains_key(id) {
            return Ok(None);
        }
        if state
            .queues
            .get(id)
            .is_none_or(|q| q.native_revision != rec.queue_revision)
        {
            let items=rec.queue.iter().map(|t|Ok(QueueInsertItem{track_id:t.track_id.clone(),snapshot_json:Some(serde_json::to_string(&json!({"id":t.track_id,"source":"local","title":t.title,"artist":t.artist,"album":t.album,"duration":t.duration,"filePath":t.file_path,"sampleRate":t.sample_rate,"bitDepth":t.bit_depth,"format":t.codec,"coverRef":t.cover_ref}))?)})).collect::<Result<Vec<_>>>()?;
            let q = queue::create_library_queue(
                self.app.db(),
                None,
                &items,
                QueueOrder::Original,
                Some(QueuePlayMode::Sequential),
                index,
                "zone",
                None,
            )?;
            queue::set_queue_references(
                self.app.db(),
                &format!("gpui:remote-zone:{id}"),
                std::slice::from_ref(&q.id),
            )?;
            state.queues.insert(
                id.into(),
                Binding {
                    native_revision: rec.queue_revision,
                    id: q.id,
                },
            );
        }
        let qid = state.queues[id].id.clone();
        drop(rpc);
        drop(store);
        let mut q = queue::get_queue_snapshot(self.app.db(), &qid)?;
        if let Some(index) = index
            && q.index != index as i64
            && let Some(entry) = queue::read_queue_page(self.app.db(), &qid, index, 1)?
                .items
                .first()
        {
            q = queue::edit_library_queue(
                self.app.db(),
                &qid,
                q.revision,
                LibraryQueueEdit::Select {
                    entry_id: entry.entry_id.clone(),
                },
            )?
            .queue;
        }
        Ok(Some(q))
    }
    pub(super) async fn original_zone_queue(&self, env: &Envelope) -> Result<Value> {
        let p = &env.payload;
        let target = &p["target"];
        self.original_target(target)?;
        let kind = text(&target["kind"], 16)?;
        let id = text(&target["id"], 128)?;
        let q = self.original_target_queue(kind, id)?;
        fence(q.as_ref(), &p["queue"], env.name == "zones.queue.load")?;
        if env.name == "zones.queue.page" {
            let q = q.ok_or(Failure("NOT_FOUND"))?;
            let page = queue::read_queue_page(
                self.app.db(),
                &q.id,
                uint(&p["offset"])? as usize,
                p["limit"].as_u64().unwrap_or(200) as usize,
            )?;
            if page.queue.revision != q.revision {
                return Err(Failure("STALE_REVISION"));
            }
            let items=page.items.iter().map(|e|Ok(json!({"queueEntryId":e.entry_id,"position":e.position,"track":self.remote_protocol_track(e)?,"logicalQueueEnd":e.position+1==page.queue.total}))).collect::<Result<Vec<_>>>()?;
            self.original_target(target)?;
            return Ok(
                json!({"total":page.queue.total,"revision":page.queue.revision,"libraryRevision":twilight_db::library::get_browse_revision(self.app.db(),"library")?,"offset":page.offset,"items":items}),
            );
        }
        if env.name == "zones.queue.load" {
            let (plan, index) = self.original_zone_selection(&p["selection"]).await?;
            let mut items = Vec::with_capacity(plan.len());
            for (provider, track) in plan {
                let item = match self
                    .prepare_scoped_source(
                        &provider,
                        provider == "local",
                        track,
                        &AtomicBool::new(false),
                    )
                    .await?
                {
                    crate::hub::music_search::PreparedTrackSource::Recording(item) => item,
                    crate::hub::music_search::PreparedTrackSource::Locator { item, .. } => item,
                };
                items.push(item);
            }
            self.original_target(target)?;
            self.original_zone_selection(&p["selection"]).await?;
            fence(
                self.original_target_queue(kind, id)?.as_ref(),
                &p["queue"],
                true,
            )?;
            if kind == "zone" && id == "local" {
                let playback = self.app.playback().clone();
                let play = p["play"] == true;
                tokio::task::spawn_blocking(move || {
                    playback.replace_remote_queue(q.as_ref(), &items, index, play)
                })
                .await
                .map_err(|_| Failure("FAILED"))??;
            } else {
                let new = queue::create_library_queue(
                    self.app.db(),
                    None,
                    &items,
                    QueueOrder::Original,
                    Some(QueuePlayMode::Sequential),
                    Some(index),
                    "remote-zone",
                    None,
                )?;
                self.adopt_original_zone_queue(target, &new, 0.).await?;
                if p["play"] == true {
                    if kind == "zone" {
                        self.zone_transport(id, ZoneTransportCommand::Play).await?
                    } else {
                        self.group_transport(id, ZoneTransportCommand::Play).await?
                    }
                }
            }
            return Ok(Value::Null);
        }
        let q = q.ok_or(Failure("NOT_FOUND"))?;
        let edit = if env.name == "zones.queue.select" {
            let index = uint(&p["index"])? as usize;
            let occurrence = text(&p["occurrenceId"], 128)?;
            let page = queue::read_queue_page(self.app.db(), &q.id, index, 1)?;
            if !page.items.first().is_some_and(|e| e.entry_id == occurrence) {
                return Err(Failure("STALE_REVISION"));
            }
            if kind == "zone"
                && id != "local"
                && !self
                    .zones
                    .zone_senders
                    .lock()
                    .await
                    .get(id)
                    .is_some_and(|s| s.is_connected())
            {
                return Err(Failure("NOT_READY"));
            }
            if kind == "zone" && id == "local" {
                let playback = self.app.playback().clone();
                let owned = occurrence.to_owned();
                tokio::task::spawn_blocking(move || {
                    playback.select_remote_occurrence(&q.id, q.revision, index, &owned)
                })
                .await
                .map_err(|_| Failure("FAILED"))??;
                return Ok(Value::Null);
            }
            LibraryQueueEdit::Select {
                entry_id: occurrence.into(),
            }
        } else {
            let e = &p["edit"];
            match e["kind"].as_str() {
                Some("clear") => LibraryQueueEdit::Clear,
                Some("remove") => LibraryQueueEdit::Remove {
                    entry_ids: e["entryIds"]
                        .as_array()
                        .ok_or(Failure("INVALID_REQUEST"))?
                        .iter()
                        .map(|v| text(v, 128).map(str::to_owned))
                        .collect::<Result<Vec<_>>>()?,
                },
                Some("move") => LibraryQueueEdit::Move {
                    entry_id: text(&e["entryId"], 128)?.into(),
                    before_entry_id: e["beforeEntryId"].as_str().map(str::to_owned),
                },
                Some("order") => LibraryQueueEdit::Mode {
                    play_mode: None,
                    order: if e["order"] == "shuffle" {
                        QueueOrder::Shuffle
                    } else {
                        QueueOrder::Original
                    },
                },
                _ => return Err(Failure("INVALID_REQUEST")),
            }
        };
        if kind == "zone" && id == "local" {
            let playback = self.app.playback().clone();
            tokio::task::spawn_blocking(move || {
                playback.edit_remote_queue(&q.id, q.revision, edit)
            })
            .await
            .map_err(|_| Failure("FAILED"))??;
        } else {
            self.original_target(target)?;
            // Prepare on a private copy: failed native/persistence adoption leaves the
            // current durable queue and its occurrence order intact.
            let candidate = queue::clone_library_queue(self.app.db(), &q.id, None)?;
            let next =
                queue::edit_library_queue(self.app.db(), &candidate.id, candidate.revision, edit)?
                    .queue;
            let same = next.selected_entry_id == q.selected_entry_id;
            let (resume, position) = if same {
                if kind == "zone" {
                    self.zones
                        .independent_decks
                        .lock()
                        .get(id)
                        .map(|d| {
                            let s = d.snapshot();
                            (s.playing, s.position)
                        })
                        .unwrap_or((false, 0.))
                } else {
                    self.zones
                        .sync_group_runtime
                        .read()
                        .get(id)
                        .map(|g| (g.playing, g.position_secs))
                        .unwrap_or((false, 0.))
                }
            } else {
                (false, 0.)
            };
            self.adopt_original_zone_queue(target, &next, position)
                .await?;
            if resume || env.name == "zones.queue.select" {
                if kind == "zone" {
                    self.zone_transport(id, ZoneTransportCommand::Play).await?
                } else {
                    self.group_transport(id, ZoneTransportCommand::Play).await?
                }
            }
        }
        Ok(Value::Null)
    }
    async fn adopt_original_zone_queue(
        &self,
        target: &Value,
        q: &LibraryQueueSnapshot,
        position: f64,
    ) -> Result<()> {
        let kind = text(&target["kind"], 16)?;
        let id = text(&target["id"], 128)?;
        let mut entries = vec![];
        while entries.len() < q.total {
            let page = queue::read_queue_page(self.app.db(), &q.id, entries.len(), 200)?;
            if page.items.is_empty() {
                return Err(Failure("STALE_REVISION"));
            }
            for row in page.items {
                entries.push(crate::hub::hub_zones::zone_group_queue::restore_entry(row));
            }
        }
        if kind == "zone" {
            let _lane = self.zones.independent_lane.lock().await;
            self.original_target(target)?;
            self.stop_independent(id).await?;
            let mut guard = self.zones.zone_sessions.write();
            let mut next = guard.clone();
            let rec = next
                .zones
                .iter_mut()
                .find(|z| z.id == id)
                .ok_or(Failure("UNKNOWN_ZONE"))?;
            rec.queue = entries;
            rec.queue_id = Some(q.id.clone());
            rec.queue_index = (q.index >= 0).then_some(q.index as usize);
            rec.position_secs = position;
            rec.playing = false;
            rec.queue_revision += 1;
            rec.revision += 1;
            let native_revision = rec.queue_revision;
            next.save_atomic(&self.zones.zones_store_path)?;
            *guard = next;
            queue::set_queue_references(
                self.app.db(),
                &format!("gpui:remote-zone:{id}"),
                std::slice::from_ref(&q.id),
            )?;
            self.remote_rpc.lock().zones.queues.insert(
                id.into(),
                Binding {
                    native_revision,
                    id: q.id.clone(),
                },
            );
        } else {
            let _lane = self.zones.group_lane.lock().await;
            self.original_target(target)?;
            let previous = self.zones.sync_group_runtime.read().get(id).cloned();
            {
                let mut engines = self.zones.sync_group_engines.lock().await;
                if let Some(e) = engines.get_mut(id) {
                    e.pause().await.map_err(CoreError::from)?;
                }
                engines.remove(id);
            }
            {
                let mut states = self.zones.sync_group_runtime.write();
                let state = states.get_mut(id).ok_or(Failure("NOT_FOUND"))?;
                state.queue = Arc::new(entries);
                state.queue_id = Some(q.id.clone());
                state.queue_index = (q.index >= 0).then_some(q.index as usize);
                state.position_secs = position;
                state.playing = false;
                state.phase = twilight_bridge::SyncGroupPhase::Paused;
                state.run_id += 1;
                state.revision += 1;
            }
            if let Err(e) = self.persist_group_cursor(id) {
                if let Some(mut old) = previous {
                    old.playing = false;
                    old.phase = twilight_bridge::SyncGroupPhase::Paused;
                    old.run_id += 1;
                    self.zones.sync_group_runtime.write().insert(id.into(), old);
                }
                return Err(e.into());
            }
        }
        Ok(())
    }
    async fn original_zone_selection(&self, s: &Value) -> Result<(Vec<(String, Value)>, usize)> {
        let db = self.app.db();
        let cancel = AtomicBool::new(false);
        match s["kind"].as_str() {
            Some("catalog") => {
                let revision = s["revision"].as_i64().ok_or(Failure("INVALID_REQUEST"))?;
                let mut out = vec![];
                for id in s["sourceIds"]
                    .as_array()
                    .ok_or(Failure("INVALID_REQUEST"))?
                {
                    let track = twilight_db::catalog::resolve_source(db, text(id, 512)?, revision)?
                        .ok_or(Failure("NOT_FOUND"))?;
                    out.push((track["source"].as_str().unwrap_or("local").into(), track));
                }
                Ok((out, s["selectedIndex"].as_u64().unwrap_or(0) as usize))
            }
            Some("tag") => {
                let i = &s["input"];
                Ok(twilight_db::music_tags::playback_plan(
                    db,
                    text(&i["tagId"], 128)?,
                    &serde_json::from_value(i["token"].clone())?,
                    i["sourceId"].as_str(),
                    &cancel,
                )?)
            }
            Some("focus") => {
                let i = &s["input"];
                let mut out = vec![];
                let mut selected = None;
                loop {
                    let mut p = json!({"query":i["query"],"token":i["token"],"offset":out.len(),"limit":100});
                    if let Some(anchor) = i.get("sourceId") {
                        p["anchorSourceId"] = anchor.clone()
                    }
                    let page = self.remote_library_read("focus.playback", p).await?;
                    let total = page["total"].as_u64().ok_or(Failure("FAILED"))? as usize;
                    let rows = page["items"].as_array().ok_or(Failure("FAILED"))?;
                    if rows.is_empty() {
                        if out.len() != total {
                            return Err(Failure("STALE_REVISION"));
                        }
                        break;
                    }
                    for r in rows {
                        if i["sourceId"] == r["sourceId"] {
                            selected = Some(out.len())
                        }
                        let t = twilight_db::catalog::resolve_source(
                            db,
                            text(&r["sourceId"], 128)?,
                            i["token"]["catalogRevision"]
                                .as_i64()
                                .ok_or(Failure("INVALID_REQUEST"))?,
                        )?
                        .ok_or(Failure("STALE_REVISION"))?;
                        out.push((text(&r["provider"], 128)?.into(), t));
                    }
                    if out.len() == total {
                        break;
                    }
                }
                if out.is_empty() || i.get("sourceId").is_some() && selected.is_none() {
                    return Err(Failure("NOT_FOUND"));
                }
                Ok((out, selected.unwrap_or(0)))
            }
            Some("playlist") => {
                let expected = s["revision"].as_i64().ok_or(Failure("INVALID_REQUEST"))?;
                let v = db
                    .read(|c| twilight_db::music_search::read_versions(c))?
                    .0
                    .revision;
                if s["versionsRevision"].as_i64() != Some(v) {
                    return Err(Failure("STALE_REVISION"));
                }
                if twilight_db::library::get_browse_revision(db, "playlists")? != expected {
                    return Err(Failure("STALE_REVISION"));
                }
                let view = twilight_db::playlist_view::open_playlist(
                    db,
                    text(&s["id"], 128)?,
                    &Default::default(),
                )?;
                let mut out = vec![];
                let mut offset = 0;
                while offset < view.entry_ids.len() {
                    let rows = twilight_db::playlist_view::read_playlist_rows(
                        db,
                        &view,
                        offset..(offset + 200).min(view.entry_ids.len()),
                    )?;
                    for (_, r) in rows {
                        let item = r.queue_item()?;
                        let track: Value = serde_json::from_str(
                            item.snapshot_json.as_deref().ok_or(Failure("FAILED"))?,
                        )?;
                        out.push((track["source"].as_str().unwrap_or("local").into(), track));
                    }
                    offset += 200;
                }
                if out.is_empty() {
                    return Err(Failure("NOT_FOUND"));
                }
                Ok((out, 0))
            }
            _ => Err(Failure("INVALID_REQUEST")),
        }
    }
}
