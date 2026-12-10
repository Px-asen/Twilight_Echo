//! Preferences on a physical release are independent of a recording's favorite and its playlist.
use crate::{
    DbError, DbResult, PreferenceState, TwilightDb,
    library::get_browse_revision_conn,
    music_ratings::{check_revision, revisions},
    personal_target::resolve,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
mod eligibility;
pub use eligibility::{automatic_eligibility, automatic_eligibility_for_local_ids};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreferenceToken {
    pub preferences_revision: i64,
    pub link_revision: i64,
    pub target_key: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreferenceValue {
    pub state: PreferenceState,
    pub revision: i64,
    pub updated_at: i64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreferenceDetail {
    pub entity_id: String,
    pub kind: String,
    pub scope: String,
    pub value: Option<PreferenceValue>,
    pub token: PreferenceToken,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreferenceHistoryItem {
    pub seq: i64,
    pub state: PreferenceState,
    pub revision: Option<i64>,
    pub updated_at: i64,
    pub reason: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreferenceHistoryPage {
    pub entity_id: String,
    pub kind: String,
    pub scope: String,
    pub offset: usize,
    pub total: usize,
    pub items: Vec<PreferenceHistoryItem>,
}

pub mod exploration;
#[path = "artist_profile_preferences.rs"]
pub mod artist_profile;
#[path = "recording_preferences.rs"]
mod recording_preferences;
pub use recording_preferences::{recording_preference, set_recording_preference};
pub(crate) use recording_preferences::sync_remote_favorite;
fn read(db: &Connection, id: &str) -> DbResult<PreferenceDetail> {
    read_kind(db, id, "release")
}
fn read_kind(db: &Connection, id: &str, kind: &str) -> DbResult<PreferenceDetail> {
    let target = resolve(db, id, kind)?;
    let value = db
        .query_row(
            "SELECT state,revision,updated_at FROM personal_preference_values WHERE target_key=?1",
            [&target.key],
            |r| {
                Ok(PreferenceValue {
                    state: PreferenceState::parse(&r.get::<_, String>(0)?),
                    revision: r.get(1)?,
                    updated_at: r.get(2)?,
                })
            },
        )
        .optional()?;
    Ok(PreferenceDetail {
        entity_id: id.into(),
        kind: kind.into(),
        scope: target.scope.into(),
        value,
        token: PreferenceToken {
            preferences_revision: get_browse_revision_conn(db, "preferences")?,
            link_revision: target.link_revision,
            target_key: target.key,
        },
    })
}
pub fn detail(db: &TwilightDb, entity_id: &str) -> DbResult<PreferenceDetail> {
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let detail = read(&tx, entity_id)?;
        tx.commit()?;
        Ok(detail)
    })
}
fn verify(token: &PreferenceToken, current: &PreferenceToken) -> DbResult<()> {
    check_revision(token.preferences_revision, current.preferences_revision)?;
    check_revision(token.link_revision, current.link_revision)?;
    if token.target_key != current.target_key {
        return Err(DbError::invalid_arg("偏好对象已变化，请重新读取后再操作"));
    }
    Ok(())
}
fn write(
    tx: &Transaction<'_>,
    id: &str,
    token: &PreferenceToken,
    state: PreferenceState,
    now: i64,
) -> DbResult<PreferenceDetail> {
    if !(0..=9_007_199_254_740_991).contains(&now) {
        return Err(DbError::invalid_arg("偏好写入时间无效"));
    }
    let current = read(tx, id)?;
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
    read(tx, id)
}
pub(crate) fn store_value(
    tx: &Connection,
    key: &str,
    state: PreferenceState,
    reason: &str,
    now: i64,
) -> DbResult<()> {
    let rev=tx.query_row("INSERT INTO personal_preference_values(target_key,state,updated_at,revision) VALUES(?1,?2,?3,1)
        ON CONFLICT(target_key) DO UPDATE SET state=excluded.state,updated_at=excluded.updated_at,
        revision=personal_preference_values.revision+1 RETURNING revision",params![key,state.as_str(),now],|r|r.get::<_,i64>(0))?;
    tx.execute("INSERT INTO personal_preference_history(target_key,state,changed_at,source,revision,reason)
        VALUES(?1,?2,?3,'gpui',?4,?5)",params![key,state.as_str(),now,rev,reason])?;
    Ok(())
}
pub fn set(
    db: &TwilightDb,
    entity_id: &str,
    token: &PreferenceToken,
    state: PreferenceState,
    now: i64,
) -> DbResult<PreferenceDetail> {
    db.write(|tx| write(tx, entity_id, token, state, now))
}
pub fn set_for_album(
    db: &TwilightDb,
    entity_id: &str,
    token: &PreferenceToken,
    state: PreferenceState,
    now: i64,
    expected_library_revision: i64,
    expected_catalog_revision: i64,
) -> DbResult<PreferenceDetail> {
    db.write(|tx| {
        let (lib, cat) = revisions(tx)?;
        check_revision(expected_library_revision, lib)?;
        check_revision(expected_catalog_revision, cat)?;
        write(tx, entity_id, token, state, now)
    })
}
fn history_page(
    db: &TwilightDb,
    id: &str,
    token: Option<&PreferenceToken>,
    offset: usize,
    limit: usize,
) -> DbResult<PreferenceHistoryPage> {
    if !(1..=100).contains(&limit) || offset > i64::MAX as usize {
        return Err(DbError::invalid_arg("偏好历史分页无效"));
    }
    db.read(|conn|{
        let tx=conn.unchecked_transaction()?;let d=read(&tx,id)?;
        if let Some(t)=token {verify(t,&d.token)?;}
        let key=&d.token.target_key;
        let total=tx.query_row("SELECT count(*) FROM personal_preference_history WHERE target_key=?1",[key],|r|r.get::<_,usize>(0))?;
        let mut st=tx.prepare("SELECT id,state,revision,changed_at,reason FROM personal_preference_history WHERE target_key=?1
            ORDER BY (source='electron-v9-backfill'),id DESC LIMIT ?2 OFFSET ?3")?;
        let rows=st.query_map(params![key,limit,offset],|r|Ok(PreferenceHistoryItem{seq:r.get(0)?,state:PreferenceState::parse(&r.get::<_,String>(1)?),revision:r.get(2)?,updated_at:r.get(3)?,reason:r.get(4)?}))?;
        let items=rows.collect::<Result<Vec<_>,_>>()?;drop(st);tx.commit()?;
        Ok(PreferenceHistoryPage{entity_id:id.into(),kind:d.kind,scope:d.scope,offset,total,items})
    })
}
pub fn history(
    db: &TwilightDb,
    entity_id: &str,
    offset: usize,
    limit: usize,
) -> DbResult<PreferenceHistoryPage> {
    history_page(db, entity_id, None, offset, limit)
}
pub fn history_at(
    db: &TwilightDb,
    entity_id: &str,
    token: &PreferenceToken,
    offset: usize,
    limit: usize,
) -> DbResult<PreferenceHistoryPage> {
    history_page(db, entity_id, Some(token), offset, limit)
}

/// Browse item for the Personal Preferences panel across tracks, recordings, releases, artists, and works.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonalPreferenceItem {
    pub target_key: String,
    pub entity_id: String,
    pub track_id: Option<String>,
    pub kind: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover_url: Option<String>,
    pub state: PreferenceState,
    pub updated_at: i64,
    pub revision: i64,
}

/// Sets a mutually exclusive track preference (`none | favorite | ban`) and atomically mirrors
/// `tracks.is_favorite` and the favorites-backing playlist (`pl_favorites`).
pub fn set_track_preference(
    db: &TwilightDb,
    track_id: &str,
    state: PreferenceState,
    now_ms: i64,
) -> DbResult<PreferenceValue> {
    if track_id.trim().is_empty()
        || track_id.encode_utf16().count() > 128
        || track_id.contains('\0')
    {
        return Err(DbError::invalid_arg("无效的曲目 ID"));
    }
    if !(0..=9_007_199_254_740_991).contains(&now_ms) {
        return Err(DbError::invalid_arg("偏好写入时间无效"));
    }
    let key = crate::personal::build_target_key("entity", "track", track_id);
    let reason = if state == PreferenceState::None {
        "clear"
    } else {
        "set"
    };
    let is_fav = state == PreferenceState::Favorite;

    db.write(|tx| {
        let track = crate::library::get_track_by_id_conn(tx, track_id)?
            .ok_or_else(|| DbError::NotFound(format!("曲目 {track_id} 不存在")))?;

        let rev = tx.query_row(
            "INSERT INTO personal_preference_values(target_key, state, updated_at, revision)
             VALUES(?1, ?2, ?3, 1)
             ON CONFLICT(target_key) DO UPDATE SET
                 state = excluded.state,
                 updated_at = excluded.updated_at,
                 revision = personal_preference_values.revision + 1
             RETURNING revision",
            params![key, state.as_str(), now_ms],
            |r| r.get::<_, i64>(0),
        )?;
        tx.execute(
            "INSERT INTO personal_preference_history(target_key, state, changed_at, source, revision, reason)
             VALUES(?1, ?2, ?3, 'gpui', ?4, ?5)",
            params![key, state.as_str(), now_ms, rev, reason],
        )?;

        // Reconcile the track's catalog recording preference key inside the same transaction so
        // frozen `eligibility.rs` and `focus_store.rs` see track-level Ban / Favorite / None
        // consistently without Favorite+Ban conflicts.
        let catalog_rec_id: Option<String> = tx
            .query_row(
                "SELECT s.recording_id
                 FROM catalog_sources s
                 WHERE s.track_id = ?1
                   AND s.provider = ?2
                   AND s.availability <> 'missing'
                   AND s.recording_id <> ''
                 LIMIT 1",
                params![track_id, track.source],
                |r| r.get(0),
            )
            .optional()?;
        let rec_id = match catalog_rec_id {
            Some(id) => Some(id),
            None if !track.recording_key.is_empty() => tx
                .query_row(
                    "SELECT id FROM catalog_entities WHERE id = ?1 AND kind = 'recording' LIMIT 1",
                    params![track.recording_key],
                    |r| r.get::<_, String>(0),
                )
                .optional()?,
            None => None,
        };
        if let Some(rec_id) = rec_id {
            let rec_key = resolve(tx, &rec_id, "recording")
                .map(|target| target.key)
                .unwrap_or_else(|_| {
                    crate::personal::build_target_key("entity", "recording", &rec_id)
                });
            if rec_key != key {
                store_value(tx, &rec_key, state, reason, now_ms)?;
            }
        }

        let fav_changed = tx.execute(
            "UPDATE tracks SET is_favorite = ?1 WHERE id = ?2 AND is_favorite <> ?1",
            params![i64::from(is_fav), track_id],
        )?;
        if fav_changed > 0 {
            crate::library::bump_browse_revision_tx(tx, "library", now_ms)?;
        }

        // Keep favorites-backing playlist (`pl_favorites`) atomically synchronized.
        let mut fav_pl: Option<String> = tx
            .query_row(
                "SELECT id FROM playlists WHERE is_favorites_backing = 1 LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if fav_pl.is_none() && is_fav {
            let collision: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM playlists WHERE id = 'pl_favorites')",
                [],
                |r| r.get(0),
            )?;
            if !collision {
                tx.execute(
                    "INSERT INTO playlists(id, name, kind, description, is_favorites_backing, revision, created_at, updated_at)
                     VALUES('pl_favorites', '我收藏的音乐', 'manual', '', 1, 1, ?1, ?1)",
                    [now_ms],
                )?;
                fav_pl = Some("pl_favorites".to_string());
                crate::library::bump_browse_revision_tx(tx, "playlists", now_ms)?;
            }
        }

        if let Some(pl_id) = fav_pl {
            let changed = if is_fav {
                let exists: Option<i64> = tx
                    .query_row(
                        "SELECT 1 FROM playlist_items WHERE playlist_id = ?1 AND track_id = ?2 LIMIT 1",
                        params![pl_id, track_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if exists.is_none() {
                    let next_pos: i64 = tx.query_row(
                        "SELECT COALESCE(MAX(position), -1) + 1 FROM playlist_items WHERE playlist_id = ?1",
                        params![pl_id],
                        |r| r.get(0),
                    )?;
                    let snapshot = serde_json::json!({
                        "id": track.id,
                        "title": track.title,
                        "artist": track.artist,
                        "album": track.album,
                        "source": track.source,
                        "filePath": track.portable_path,
                        "duration": track.duration,
                        "cover": track.cover_ref,
                    })
                    .to_string();
                    tx.execute(
                        "INSERT INTO playlist_items(playlist_id, position, entry_id, track_id, source, portable_path, portable_path_rev, added_at, snapshot_json)
                         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                        params![
                            pl_id,
                            next_pos,
                            uuid::Uuid::new_v4().to_string(),
                            track.id,
                            track.source,
                            track.portable_path,
                            crate::identity::reverse_playlist_path(&track.portable_path),
                            now_ms,
                            snapshot,
                        ],
                    )?
                } else {
                    0
                }
            } else {
                let deleted = tx.execute(
                    "DELETE FROM playlist_items WHERE playlist_id = ?1 AND track_id = ?2",
                    params![pl_id, track_id],
                )?;
                if deleted > 0 {
                    let remaining: Vec<String> = {
                        let mut stmt = tx.prepare_cached(
                            "SELECT entry_id FROM playlist_items WHERE playlist_id = ?1 ORDER BY position ASC",
                        )?;
                        stmt.query_map([&pl_id], |r| r.get(0))?
                            .collect::<Result<Vec<_>, _>>()?
                    };
                    for (idx, entry_id) in remaining.iter().enumerate() {
                        tx.execute(
                            "UPDATE playlist_items SET position = ?1 WHERE playlist_id = ?2 AND entry_id = ?3",
                            params![idx as i64, pl_id, entry_id],
                        )?;
                    }
                }
                deleted
            };
            if changed > 0 {
                tx.execute(
                    "UPDATE playlists SET revision = revision + 1, updated_at = ?2 WHERE id = ?1",
                    params![pl_id, now_ms],
                )?;
                crate::library::bump_browse_revision_tx(tx, "playlists", now_ms)?;
            }
        }

        crate::library::bump_browse_revision_tx(tx, "metadata", now_ms)?;
        Ok(PreferenceValue {
            state,
            revision: rev,
            updated_at: now_ms,
        })
    })
}

/// Reads the effective preference state for `track_id` (`none | favorite | ban`).
pub fn get_track_preference(db: &TwilightDb, track_id: &str) -> DbResult<PreferenceState> {
    if track_id.trim().is_empty()
        || track_id.encode_utf16().count() > 128
        || track_id.contains('\0')
    {
        return Err(DbError::invalid_arg("无效的曲目 ID"));
    }
    let track_key = crate::personal::build_target_key("entity", "track", track_id);
    db.read(|conn| {
        // The dialog and playback resolve the physical recording, including confirmed identity.
        // Use an older direct track value only when this source has no unambiguous recording preference.
        let rec_id: Option<String> = conn
            .query_row(
                "SELECT MIN(s.recording_id)
                 FROM catalog_sources s
                 JOIN tracks t ON t.id = ?1
                 WHERE s.track_id = t.id
                   AND s.provider = t.source
                   AND s.availability <> 'missing'
                   AND s.recording_id <> ''
                 HAVING COUNT(DISTINCT s.recording_id)=1",
                [track_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(rec) = rec_id
            && let Ok(target) = resolve(conn, &rec, "recording")
            && let Some(state_str) = conn
                .query_row(
                    "SELECT state FROM personal_preference_values WHERE target_key = ?1",
                    [&target.key],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
        {
            return Ok(PreferenceState::parse(&state_str));
        }

        if let Some(state_str) = conn
            .query_row(
                "SELECT state FROM personal_preference_values WHERE target_key = ?1",
                [&track_key],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        {
            return Ok(PreferenceState::parse(&state_str));
        }

        let is_fav: Option<i64> = conn
            .query_row(
                "SELECT is_favorite FROM tracks WHERE id = ?1",
                [track_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(if is_fav == Some(1) {
            PreferenceState::Favorite
        } else {
            PreferenceState::None
        })
    })
}

/// Lists active (`favorite` / `ban`, excluding `none`) personal preferences across entities,
/// supporting optional state and entity-kind filters and pagination (empty-DB safe).
pub fn list_preference_items(
    db: &TwilightDb,
    state_filter: Option<PreferenceState>,
    kind_filter: Option<&str>,
    offset: usize,
    limit: usize,
) -> DbResult<(usize, Vec<PersonalPreferenceItem>)> {
    if state_filter == Some(PreferenceState::None) {
        return Ok((0, Vec::new()));
    }
    let kf = kind_filter
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty() && s != "all");

    db.read(|conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT target_key, state, updated_at, revision
             FROM personal_preference_values
             WHERE state <> 'none'
             ORDER BY updated_at DESC, target_key ASC",
        )?;
        let raw_rows: Vec<(String, String, i64, i64)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut deduped: Vec<PersonalPreferenceItem> = Vec::with_capacity(raw_rows.len());
        let mut index_by_track_id: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        for (target_key, state_str, updated_at, revision) in raw_rows {
            let state = PreferenceState::parse(&state_str);
            if state == PreferenceState::None {
                continue;
            }
            let meta = crate::music_ratings::resolve_target_display(conn, &target_key)?;
            if let Some(ref wanted) = kf
                && !crate::music_ratings::matches_kind_filter(wanted, &meta.kind)
            {
                continue;
            }
            let item = PersonalPreferenceItem {
                target_key,
                entity_id: meta.entity_id,
                track_id: meta.track_id,
                kind: meta.kind,
                title: meta.title,
                artist: meta.artist,
                album: meta.album,
                cover_url: meta.cover_url,
                state,
                updated_at,
                revision,
            };
            if let Some(ref tid) = item.track_id
                && matches!(item.kind.as_str(), "track" | "recording")
            {
                if let Some(&existing_idx) = index_by_track_id.get(tid) {
                    if deduped[existing_idx].updated_at == item.updated_at
                        && deduped[existing_idx].kind != "recording"
                        && item.kind == "recording"
                    {
                        deduped[existing_idx] = item;
                    }
                    continue;
                }
                index_by_track_id.insert(tid.clone(), deduped.len());
            }
            deduped.push(item);
        }

        let items: Vec<PersonalPreferenceItem> = if let Some(wanted_state) = state_filter {
            deduped
                .into_iter()
                .filter(|item| item.state == wanted_state)
                .collect()
        } else {
            deduped
        };

        let total = items.len();
        if limit == 0 || offset >= total {
            return Ok((total, Vec::new()));
        }
        let end = offset.saturating_add(limit).min(total);
        Ok((total, items[offset..end].to_vec()))
    })
}

/// Library exclusion list CRUD and transactional local track removal coordinator (F5).
pub mod exclusions {
    use std::collections::HashSet;

    use rusqlite::{OptionalExtension, params};
    use serde::{Deserialize, Serialize};

    use crate::{
        DbError, DbResult, TwilightDb,
        identity::normalize_portable_library_path,
        library::{bump_browse_revision_tx, now_epoch_ms},
    };

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct LibraryExclusionRecord {
        pub path: String,
        pub reason: String,
        pub created_at: i64,
        #[serde(default)]
        pub title: String,
        #[serde(default)]
        pub artist: String,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
    #[serde(rename_all = "camelCase")]
    pub struct RemoveTracksResult {
        pub removed_track_ids: Vec<String>,
        pub excluded_paths: Vec<String>,
        pub removed_count: usize,
    }

    /// Lists all `library_exclusions` ordered by `created_at DESC, path ASC`.
    pub fn list_exclusions(db: &TwilightDb) -> DbResult<Vec<LibraryExclusionRecord>> {
        db.read(|conn| {
            let mut stmt = conn.prepare_cached(
                "SELECT path, reason, created_at, title, artist
                 FROM library_exclusions
                 ORDER BY created_at DESC, path ASC",
            )?;
            let rows = stmt
                .query_map([], |r| {
                    Ok(LibraryExclusionRecord {
                        path: r.get(0)?,
                        reason: r.get(1)?,
                        created_at: r.get(2)?,
                        title: r.get(3)?,
                        artist: r.get(4)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
    }

    /// Normalizes and upserts `path` into `library_exclusions`, bumping the `library` browse revision.
    pub fn add_exclusion(
        db: &TwilightDb,
        path: &str,
        reason: &str,
    ) -> DbResult<LibraryExclusionRecord> {
        let norm = normalize_portable_library_path(path);
        if norm.is_empty() {
            return Err(DbError::invalid_arg("排除路径不能为空"));
        }
        let clean_reason = {
            let trimmed = reason.trim();
            if trimmed.is_empty() {
                "user".to_string()
            } else {
                trimmed.to_string()
            }
        };
        let now = now_epoch_ms();
        db.write(|tx| {
            tx.execute(
                "DELETE FROM library_exclusions WHERE lower(path) = lower(?1) AND path <> ?1",
                [&norm],
            )?;
            tx.execute(
                "INSERT INTO library_exclusions(path, reason, created_at)
                 VALUES(?1, ?2, ?3)
                 ON CONFLICT(path) DO UPDATE SET
                     reason = excluded.reason,
                     created_at = excluded.created_at",
                params![norm, clean_reason, now],
            )?;
            bump_browse_revision_tx(tx, "library", now)?;
            Ok(LibraryExclusionRecord {
                path: norm,
                reason: clean_reason,
                created_at: now,
                title: String::new(),
                artist: String::new(),
            })
        })
    }

    /// Explicit user re-import restores exclusions only below the chosen roots.
    pub fn restore_import_roots(db:&TwilightDb, roots:&[std::path::PathBuf])->DbResult<usize> {
        let roots:Vec<_>=roots.iter().map(|p|crate::folder_browse::key(&p.to_string_lossy())).filter(|s|!s.is_empty()).collect();
        db.write(|tx|{
            let matched={
                let mut stmt=tx.prepare("SELECT path FROM library_exclusions")?;
                let paths=stmt.query_map([],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?;
                paths.into_iter().filter(|path|{let k=crate::folder_browse::key(path); roots.iter().any(|r| k==*r || k.strip_prefix(r).is_some_and(|tail|tail.starts_with('/')))}).collect::<Vec<_>>()
            };
            if !matched.is_empty(){
                let mut stmt=tx.prepare_cached("DELETE FROM library_exclusions WHERE path=?1")?;
                for path in &matched{stmt.execute([path])?;}
                bump_browse_revision_tx(tx,"library",now_epoch_ms())?;
            }
            Ok(matched.len())
        })
    }

    /// Removes an exclusion entry matching exact or case-insensitive normalized `path`.
    pub fn remove_exclusion(db: &TwilightDb, path: &str) -> DbResult<bool> {
        let raw_trimmed = path.trim();
        let norm = normalize_portable_library_path(raw_trimmed);
        if norm.is_empty() && raw_trimmed.is_empty() {
            return Ok(false);
        }
        let now = now_epoch_ms();
        db.write(|tx| {
            let deleted = tx.execute(
                "DELETE FROM library_exclusions
                 WHERE path = ?1 OR lower(path) = lower(?1) OR path = ?2",
                params![norm, raw_trimmed],
            )?;
            if deleted > 0 {
                bump_browse_revision_tx(tx, "library", now)?;
            }
            Ok(deleted > 0)
        })
    }

    /// Clears all rows from `library_exclusions`, bumping `library` browse revision if any were removed.
    pub fn clear_exclusions(db: &TwilightDb) -> DbResult<usize> {
        let now = now_epoch_ms();
        db.write(|tx| {
            let deleted = tx.execute("DELETE FROM library_exclusions", [])?;
            if deleted > 0 {
                bump_browse_revision_tx(tx, "library", now)?;
            }
            Ok(deleted)
        })
    }

    /// Transactionally removes `track_ids` from the local library database without touching files on disk.
    ///
    /// Optionally records each removed track's normalized `portable_path` in `library_exclusions`,
    /// cleans up orphaned `physical_files`, updates/prunes `albums` and `artists` aggregates,
    /// cleans up `catalog_sources` for removed tracks, and bumps browse revisions.
    pub fn remove_tracks_from_library(
        db: &TwilightDb,
        track_ids: &[String],
        add_to_exclusions: bool,
        reason: &str,
    ) -> DbResult<RemoveTracksResult> {
        db.write(|tx| remove_tracks_tx(tx, track_ids, add_to_exclusions, reason, None))
    }

    pub(crate) fn remove_tracks_tx(
        tx: &rusqlite::Transaction<'_>,
        track_ids: &[String],
        add_to_exclusions: bool,
        reason: &str,
        provider: Option<&str>,
    ) -> DbResult<RemoveTracksResult> {
        if track_ids.is_empty() {
            return Ok(RemoveTracksResult::default());
        }
        let clean_reason = {
            let trimmed = reason.trim();
            if trimmed.is_empty() { "user" } else { trimmed }
        };
        let now = now_epoch_ms();

        let mut seen_ids = HashSet::new();
        let mut found_rows: Vec<(String, String, String, String)> = Vec::new();
        let mut touched_albums = HashSet::new();
        let mut touched_artists = HashSet::new();
        let mut touched_files = HashSet::new();

        {
            let mut find_track = tx.prepare_cached(
                "SELECT id, portable_path, file_key, album_key FROM tracks WHERE id = ?1",
            )?;
            let mut find_artists = tx.prepare_cached(
                "SELECT artist_key FROM track_artist_credits WHERE track_id = ?1",
            )?;

            for raw_id in track_ids {
                if !seen_ids.insert(raw_id.as_str()) {
                    continue;
                }
                if let Some((id, portable_path, file_key, album_key)) = find_track
                    .query_row([raw_id], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, String>(3)?,
                        ))
                    })
                    .optional()?
                {
                    if !album_key.is_empty() {
                        touched_albums.insert(album_key.clone());
                    }
                    if !file_key.is_empty() {
                        touched_files.insert(file_key.clone());
                    }
                    for art_row in find_artists.query_map([&id], |r| r.get::<_, String>(0))? {
                        let art_key = art_row?;
                        if !art_key.is_empty() {
                            touched_artists.insert(art_key);
                        }
                    }
                    found_rows.push((id, portable_path, file_key, album_key));
                }
            }
        }

        if found_rows.is_empty() {
            return Ok(RemoveTracksResult::default());
        }

        let mut excluded_paths = Vec::new();
        if add_to_exclusions {
            let mut seen_excl = HashSet::new();
            for (_, portable_path, _, _) in &found_rows {
                let norm = normalize_portable_library_path(portable_path);
                if norm.is_empty() {
                    continue;
                }
                let lower = norm.to_lowercase();
                if seen_excl.insert(lower) {
                    tx.execute(
                        "DELETE FROM library_exclusions WHERE lower(path) = lower(?1) AND path <> ?1",
                        [&norm],
                    )?;
                    tx.execute(
                        "INSERT INTO library_exclusions(path, reason, created_at)
                         VALUES(?1, ?2, ?3)
                         ON CONFLICT(path) DO UPDATE SET
                             reason = excluded.reason,
                             created_at = excluded.created_at",
                        params![norm, clean_reason, now],
                    )?;
                    excluded_paths.push(norm);
                }
            }
        }

        let mut removed_track_ids = Vec::with_capacity(found_rows.len());
        let mut removed_count = 0usize;
        let mut catalog_changed = 0usize;

        {
            let mut del_track = tx.prepare_cached("DELETE FROM tracks WHERE id = ?1")?;
            let mut del_memberships = tx.prepare_cached(
                "DELETE FROM catalog_memberships WHERE source_id IN (SELECT id FROM catalog_sources WHERE track_id = ?1 AND (?2 IS NULL OR provider=?2))",
            )?;
            let mut del_source_artists = tx.prepare_cached(
                "DELETE FROM catalog_source_artists WHERE source_id IN (SELECT id FROM catalog_sources WHERE track_id = ?1 AND (?2 IS NULL OR provider=?2))",
            )?;
            let mut del_facts = tx.prepare_cached(
                "DELETE FROM catalog_facts WHERE source_id IN (SELECT id FROM catalog_sources WHERE track_id = ?1 AND (?2 IS NULL OR provider=?2))",
            )?;
            let mut del_pending =
                tx.prepare_cached("DELETE FROM catalog_pending WHERE track_id = ?1")?;
            let mut del_sources = tx.prepare_cached(
                "DELETE FROM catalog_sources WHERE track_id = ?1 AND (?2 IS NULL OR provider=?2)",
            )?;

            for (id, _, _, _) in &found_rows {
                let deleted = del_track.execute([id])?;
                if deleted > 0 {
                    removed_count += deleted;
                    removed_track_ids.push(id.clone());
                }
                catalog_changed += del_memberships.execute(params![id, provider])?;
                catalog_changed += del_source_artists.execute(params![id, provider])?;
                catalog_changed += del_facts.execute(params![id, provider])?;
                catalog_changed += del_pending.execute([id])?;
                catalog_changed += del_sources.execute(params![id, provider])?;
            }
        }

        // Clean up orphaned cue_sheets and physical_files with no remaining tracks.
        {
            let mut del_cue = tx.prepare_cached(
                "DELETE FROM cue_sheets
                 WHERE audio_file_key = ?1
                   AND NOT EXISTS (SELECT 1 FROM tracks WHERE file_key = ?1)",
            )?;
            let mut del_file = tx.prepare_cached(
                "DELETE FROM physical_files
                 WHERE file_key = ?1
                   AND NOT EXISTS (SELECT 1 FROM tracks WHERE file_key = ?1)",
            )?;
            for fk in &touched_files {
                del_cue.execute([fk])?;
                del_file.execute([fk])?;
            }
        }

        // Recompute or prune touched album summaries.
        {
            let mut agg_album = tx.prepare_cached(
                "SELECT COUNT(*), COALESCE(SUM(duration), 0.0), MAX(cover_ref)
                 FROM tracks WHERE album_key = ?1",
            )?;
            let mut del_album = tx.prepare_cached("DELETE FROM albums WHERE album_key = ?1")?;
            let mut upd_album = tx.prepare_cached(
                "UPDATE albums
                 SET track_count = ?2,
                     total_duration = ?3,
                     cover_ref = COALESCE(?4, cover_ref),
                     updated_at = ?5
                 WHERE album_key = ?1",
            )?;
            for akey in &touched_albums {
                let (count, total_dur, cover): (i64, f64, Option<String>) =
                    agg_album.query_row([akey], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
                if count == 0 {
                    del_album.execute([akey])?;
                } else {
                    upd_album.execute(params![akey, count, total_dur, cover, now])?;
                }
            }
        }

        // Recompute or prune touched artist summaries.
        {
            let mut agg_artist = tx.prepare_cached(
                "SELECT COUNT(DISTINCT c.track_id), COUNT(DISTINCT t.album_key), MAX(t.cover_ref)
                 FROM track_artist_credits c
                 JOIN tracks t ON t.id = c.track_id
                 WHERE c.artist_key = ?1",
            )?;
            let mut del_artist = tx.prepare_cached("DELETE FROM artists WHERE artist_key = ?1")?;
            let mut upd_artist = tx.prepare_cached(
                "UPDATE artists
                 SET track_count = ?2,
                     album_count = ?3,
                     cover_ref = COALESCE(?4, cover_ref),
                     updated_at = ?5
                 WHERE artist_key = ?1",
            )?;
            for art_key in &touched_artists {
                let (track_count, album_count, cover): (i64, i64, Option<String>) =
                    agg_artist.query_row([art_key], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
                if track_count == 0 {
                    del_artist.execute([art_key])?;
                } else {
                    upd_artist.execute(params![art_key, track_count, album_count, cover, now])?;
                }
            }
        }

        bump_browse_revision_tx(tx, "library", now)?;
        if catalog_changed > 0 {
            bump_browse_revision_tx(tx, "catalog", now)?;
        }

        Ok(RemoveTracksResult {
            removed_track_ids,
            excluded_paths,
            removed_count,
        })
    }
}
