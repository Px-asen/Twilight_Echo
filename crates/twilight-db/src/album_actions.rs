//! Mutations of an entire filtered album query. The UI leases ordered IDs, not widget rows.
use crate::{
    DbError, DbResult, TwilightDb,
    library::{TrackRecord, get_browse_revision_conn, get_track_by_id_conn},
    music_search::{VersionStamp, favorite_states_tx, read_versions, set_favorites_tx, track_data},
};
use rusqlite::Connection;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Debug, Clone)]
pub struct AlbumMembers {
    pub ids: Arc<[String]>,
    pub library_revision: i64,
    pub versions: VersionStamp,
    pub history_revision: Option<i64>,
}

#[derive(Debug, Clone, Copy)]
pub struct FavoriteSummary {
    /// None when all sampled rows are liked but not all rows have been inspected.
    pub all: Option<bool>,
    pub playlists_revision: i64,
}

impl AlbumMembers {
    fn validate(
        &self,
        c: &Connection,
        playlists: Option<i64>,
        cancel: &AtomicBool,
    ) -> DbResult<i64> {
        check_cancel(cancel)?;
        let current = get_browse_revision_conn(c, "library")?;
        if current != self.library_revision {
            return Err(DbError::StaleRevision {
                expected: self.library_revision,
                actual: current,
            });
        }
        if read_versions(c)?.0 != self.versions {
            return Err(DbError::invalid_arg("版本偏好已变化，请刷新专辑"));
        }
        if let Some(expected) = self.history_revision {
            let actual = get_browse_revision_conn(c, "albumHistory")?;
            if expected != actual {
                return Err(DbError::StaleRevision { expected, actual });
            }
        }
        let revision = get_browse_revision_conn(c, "playlists")?;
        if let Some(expected) = playlists
            && expected != revision
        {
            return Err(DbError::invalid_arg("歌单已变化，请重新操作"));
        }
        Ok(revision)
    }

    fn records<'a>(
        &'a self,
        c: &'a Connection,
        cancel: &'a AtomicBool,
    ) -> impl Iterator<Item = DbResult<TrackRecord>> + 'a {
        self.ids.iter().map(move |id| {
            check_cancel(cancel)?;
            get_track_by_id_conn(c, id)?
                .ok_or_else(|| DbError::NotFound(format!("歌曲已移除：{id}")))
        })
    }

    fn tracks<'a>(
        &'a self,
        c: &'a Connection,
        cancel: &'a AtomicBool,
    ) -> impl Iterator<Item = DbResult<serde_json::Value>> + 'a {
        self.records(c, cancel).map(move |r| track_data(c, &r?))
    }

    pub fn summarize(&self, db: &TwilightDb, cancel: &AtomicBool) -> DbResult<FavoriteSummary> {
        db.read(|conn| {
            let tx = conn.unchecked_transaction()?;
            let revision = self.validate(&tx, None, cancel)?;
            let states = favorite_states_tx(&tx, self.tracks(&tx, cancel).take(200))?;
            let all = if states.is_empty() || states.contains(&false) {
                Some(false)
            } else if states.len() == self.ids.len() {
                Some(true)
            } else {
                None
            };
            tx.commit()?;
            Ok(FavoriteSummary {
                all,
                playlists_revision: revision,
            })
        })
    }

    pub fn toggle_favorites(
        &self,
        db: &TwilightDb,
        revision: i64,
        cancel: &AtomicBool,
    ) -> DbResult<(bool, usize)> {
        db.write(|tx| {
            self.validate(tx, Some(revision), cancel)?;
            if self.ids.is_empty() {
                return Err(DbError::invalid_arg("没有可收藏的歌曲"));
            }
            let states = favorite_states_tx(tx, self.tracks(tx, cancel))?;
            let favorite = states.contains(&false);
            let count = states.iter().filter(|s| **s != favorite).count();
            set_favorites_tx(
                tx,
                self.tracks(tx, cancel),
                self.library_revision,
                &self.versions,
                favorite,
                cancel,
            )?;
            let confirmed = favorite_states_tx(tx, self.tracks(tx, cancel))?;
            if confirmed.iter().any(|v| *v != favorite) {
                return Err(DbError::invalid_arg("收藏状态未能确认，已取消此次修改"));
            }
            check_cancel(cancel)?;
            Ok((favorite, count))
        })
    }

    pub fn create_playlist(
        &self,
        db: &TwilightDb,
        name: &str,
        revision: i64,
        cancel: &AtomicBool,
    ) -> DbResult<(String, usize)> {
        db.write(|tx| {
            self.validate(tx, Some(revision), cancel)?;
            if self.ids.is_empty() {
                return Err(DbError::invalid_arg("专辑当前筛选没有歌曲"));
            }
            let result = crate::personal::append_manual_tx(
                tx,
                None,
                name,
                self.records(tx, cancel),
                Some(cancel),
            )?;
            check_cancel(cancel)?;
            Ok(result)
        })
    }
}

fn check_cancel(cancel: &AtomicBool) -> DbResult<()> {
    if cancel.load(Ordering::Acquire) {
        Err(DbError::invalid_arg("专辑操作已取消"))
    } else {
        Ok(())
    }
}
