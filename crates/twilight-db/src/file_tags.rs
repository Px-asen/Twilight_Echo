//! Explicit physical-file selection and row-incarnation fences for the tag preview.
use crate::{DbError, DbResult, TwilightDb, library, music_search};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct File {
    pub id: String,
    pub path: String,
    pub before: Value,
    instance: i64,
    version: i64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Selection {
    pub local_tracks: usize,
    pub files: Vec<File>,
    guards: Vec<File>,
}

pub fn capture(db: &TwilightDb, ids: &[String], expected_revision: i64) -> DbResult<Selection> {
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        let actual = library::get_browse_revision_conn(&tx, "library")?;
        if actual != expected_revision {
            return Err(DbError::StaleRevision {
                expected: expected_revision,
                actual,
            });
        }
        let mut files = vec![];
        let mut guards = vec![];
        let mut local_tracks = 0;
        let mut seen = HashSet::new();
        let mut seen_ids = HashSet::new();
        for id in ids {
            if !seen_ids.insert(id) {
                continue;
            }
            let track = library::get_track_by_id_conn(&tx, id)?
                .ok_or_else(|| DbError::invalid_arg("歌曲已变化，请重新选择"))?;
            if track.source != "local" {
                continue;
            }
            local_tracks += 1;
            let mut before = music_search::track_data(&tx, &track)?;
            if track.cue_start_sec.is_some()
                || track.sacd_iso_track.is_some()
                || !before["cueRange"].is_null()
                || !before["mediaPart"].is_null()
            {
                return Err(DbError::invalid_arg(
                    "CUE 或容器子曲目共享源文件，请编辑原文件标签后重新扫描。",
                ));
            }
            if track.portable_path.is_empty() {
                continue;
            }
            for (key, value) in [
                ("albumArtist", serde_json::json!(track.album_artist)),
                ("trackNumber", serde_json::json!(track.track_number)),
                ("discNumber", serde_json::json!(track.disc_number)),
                ("year", serde_json::json!(track.year)),
            ] {
                before[key] = value
            }
            let file = File {
                id: track.id,
                path: track.portable_path,
                before,
                instance: track.rowid_seq,
                version: track.version,
            };
            guards.push(file.clone());
            let path_key =
                crate::identity::normalize_portable_library_path(&file.path).to_lowercase();
            if seen.insert(path_key) {
                if files.len() >= 1000 {
                    return Err(DbError::invalid_arg(
                        "每次最多编辑 1000 个文件，请缩小选择范围。",
                    ));
                }
                files.push(file);
            }
        }
        tx.commit()?;
        Ok(Selection {
            local_tracks,
            files,
            guards,
        })
    })
}
pub fn validate(db: &TwilightDb, selection: &Selection) -> DbResult<()> {
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        for file in &selection.guards {
            let track = library::get_track_by_id_conn(&tx, &file.id)?
                .ok_or_else(|| DbError::invalid_arg("选中的歌曲已变化，请重新预览"))?;
            if track.rowid_seq != file.instance
                || track.version != file.version
                || track.source != "local"
                || track.portable_path != file.path
            {
                return Err(DbError::invalid_arg("选中的歌曲已变化，请重新预览"));
            }
        }
        tx.commit()?;
        Ok(())
    })
}
