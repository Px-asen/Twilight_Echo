use super::*;
use crate::music_ratings::RecordingSelection;

/// The library/catalog pair is separate from the preference receipt: refreshing a rating must
/// not silently authorize a queued preference write.
pub fn recording_preference(
    db: &TwilightDb,
    scope: &RecordingSelection,
) -> DbResult<(PreferenceDetail, (i64, i64))> {
    db.read(|c| {
        let tx = c.unchecked_transaction()?;
        let id = scope.verify_member(&tx)?;
        let result = (read_kind(&tx, id, "recording")?, revisions(&tx)?);
        tx.commit()?;
        Ok(result)
    })
}
pub fn set_recording_preference(
    db: &TwilightDb,
    scope: &RecordingSelection,
    token: &PreferenceToken,
    versions: (i64, i64),
    state: PreferenceState,
    now: i64,
) -> DbResult<()> {
    if !(0..=9_007_199_254_740_991).contains(&now) {
        return Err(DbError::invalid_arg("偏好写入时间无效"));
    }
    db.write(|tx| {
        let id = scope.verify_member(tx)?;
        let current = read_kind(tx, id, "recording")?;
        let rev = revisions(tx)?;
        check_revision(versions.0, rev.0)?;
        check_revision(versions.1, rev.1)?;
        verify(token, &current.token)?;
        store_value(
            tx,
            &current.token.target_key,
            state,
            if state == PreferenceState::None {
                "clear"
            } else {
                "set"
            },
            now,
        )?;
        sync_recording_favorites(
            tx,
            scope,
            id,
            &current.token.target_key,
            state == PreferenceState::Favorite,
            now,
        )?;
        Ok(())
    })
}
fn sync_recording_favorites(
    tx: &Transaction<'_>,
    scope: &RecordingSelection,
    entity: &str,
    key: &str,
    favorite: bool,
    now: i64,
) -> DbResult<()> {
    use crate::{
        library::{bump_browse_revision_tx, get_track_by_id_conn},
        music_search::{favorite_key, favorite_members, track_data},
    };
    let mut backing: Option<String> = tx
        .query_row(
            "SELECT id FROM playlists WHERE is_favorites_backing=1 LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    if backing.is_none() && favorite {
        let mut id = "pl_favorites".to_owned();
        let mut suffix = 0;
        while tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM playlists WHERE id=?)",
            [&id],
            |r| r.get::<_, bool>(0),
        )? {
            suffix += 1;
            id = format!("pl_favorites_{suffix}");
        }
        tx.execute("INSERT INTO playlists(id,name,kind,description,is_favorites_backing,revision,created_at,updated_at) VALUES(?1,'我收藏的音乐','manual','',1,1,?2,?2)",params![id,now])?;
        backing = Some(id);
    }
    let mut changes = 0;
    if let Some(pl) = backing {
        let mut keys = std::collections::HashSet::new();
        let mut occupied = std::collections::HashSet::new();
        let mut available_ids = std::collections::BTreeSet::new();
        for (entry, member) in favorite_members(tx)? {
            let member_key = favorite_key(tx, &member, false)?;
            if !favorite && member_key.as_deref() == Some(key) {
                changes += tx.execute(
                    "DELETE FROM playlist_items WHERE playlist_id=? AND entry_id=?",
                    params![pl, entry],
                )?;
                if let Some(id) = member["id"].as_str() {
                    available_ids.insert(id.to_owned());
                }
            } else {
                if let Some(id) = member["id"].as_str() {
                    occupied.insert(id.to_owned());
                }
                if let Some(k) = member_key {
                    keys.insert(k);
                }
            }
        }
        if favorite {
            available_ids.insert(scope.track.clone());
        }
        // Electron's default playlist retains the existing representative and cannot
        // encode two snapshots under one bare track ID. Both preferences still persist.
        for track in available_ids {
            if occupied.contains(&track) {
                continue;
            }
            let mut stmt=tx.prepare("SELECT recording_id,provider,source_key,payload FROM catalog_sources WHERE track_id=?1 ORDER BY (recording_id=?2 AND provider=?3) DESC,id")?;
            let rows = stmt
                .query_map(params![track, entity, scope.provider], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            drop(stmt);
            for (recording, provider, src_key, raw) in rows {
                let d = read_kind(tx, &recording, "recording")?;
                if !d
                    .value
                    .as_ref()
                    .is_some_and(|v| v.state == PreferenceState::Favorite)
                    || keys.contains(&d.token.target_key)
                {
                    continue;
                }
                let mut snap: serde_json::Value = serde_json::from_str(&raw)?;
                if provider == "local" {
                    if let Some(t) = get_track_by_id_conn(tx, &track)? {
                        let current = track_data(tx, &t)?;
                        if crate::playlist_migration::source_key(&current)? == src_key {
                            snap = current;
                        }
                    }
                    if crate::playlist_migration::source_key(&snap).ok().as_ref() != Some(&src_key)
                    {
                        let key: serde_json::Value = serde_json::from_str(&src_key)?;
                        snap["filePath"] = key[1].clone();
                        for (field, n) in [("subTrack", 2usize), ("cueRange", 3)] {
                            if !key[n].is_null() {
                                snap[field] = key[n].clone();
                            }
                        }
                    }
                }
                snap["source"] = provider.clone().into();
                snap["id"] = track.clone().into();
                if crate::playlist_migration::source_key(&snap)? != src_key {
                    return Err(DbError::invalid_arg("收藏来源已变化，请重新核对录音"));
                }
                let path = snap["filePath"].as_str().unwrap_or("");
                let pos: i64 = tx.query_row(
                    "SELECT COALESCE(MAX(position),-1)+1 FROM playlist_items WHERE playlist_id=?",
                    [&pl],
                    |r| r.get(0),
                )?;
                changes+=tx.execute("INSERT INTO playlist_items(playlist_id,position,entry_id,track_id,source,portable_path,portable_path_rev,snapshot_json,added_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",params![pl,pos,uuid::Uuid::new_v4().to_string(),track,provider,path,crate::identity::reverse_playlist_path(path),snap.to_string(),now])?;
                keys.insert(d.token.target_key);
                break;
            }
        }
        if changes > 0 {
            let mut st = tx.prepare(
                "SELECT entry_id FROM playlist_items WHERE playlist_id=? ORDER BY position",
            )?;
            let entries = st
                .query_map([&pl], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            drop(st);
            for (i, id) in entries.iter().enumerate() {
                tx.execute(
                    "UPDATE playlist_items SET position=?2 WHERE entry_id=?1 AND position<>?2",
                    params![id, i as i64],
                )?;
            }
            tx.execute(
                "UPDATE playlists SET revision=revision+1,updated_at=?2 WHERE id=?1",
                params![pl, now],
            )?;
            bump_browse_revision_tx(tx, "playlists", now)?;
        }
    }
    let changed=tx.execute("UPDATE tracks SET is_favorite=?1 WHERE is_favorite<>?1 AND EXISTS(
        SELECT 1 FROM catalog_sources s LEFT JOIN metadata_identity_links l ON l.entity_id=s.recording_id AND l.kind='recording' AND l.state='confirmed'
        WHERE s.track_id=tracks.id AND s.provider=tracks.source AND CASE WHEN l.target_id IS NOT NULL THEN json_array('identity','recording',l.target_id) ELSE json_array('entity','recording',s.recording_id) END=?2)",params![i64::from(favorite),key])?;
    if changed > 0 {
        bump_browse_revision_tx(tx, "library", now)?;
    }
    Ok(())
}

pub(crate) fn sync_remote_favorite(tx:&Transaction<'_>,entity:&str,key:&str,favorite:bool,now:i64)->DbResult<()> {
    let source:Option<(String,String)>=tx.query_row("SELECT provider,track_id FROM catalog_sources WHERE recording_id=? ORDER BY id LIMIT 1",[entity],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
    let (provider,track)=source.unwrap_or_default();
    sync_recording_favorites(tx,&RecordingSelection{provider,track,..Default::default()},entity,key,favorite,now)
}
