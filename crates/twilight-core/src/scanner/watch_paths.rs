//! Read the final state of a debounced batch. Any uncertain scope uses root reconciliation.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use rusqlite::Connection;

use super::{DiscoveredFile, ScanObserver, is_cue_sheet_path, LibraryScanner, scan_path};
use crate::watcher::{LibraryWatchChange, MAX_BATCHED_WATCH_EVENTS_PER_ROOT, WatchChangeKind};

pub(super) struct WatchedFiles {
    pub paths: HashSet<String>,
    pub audio: Vec<DiscoveredFile>,
}

impl WatchedFiles {
    pub fn has_indexed_descendants(&self, conn: &Connection) -> twilight_db::DbResult<bool> {
        let present: HashSet<_> = self.audio.iter().map(|file| &file.portable_path).collect();
        let mut missing = self
            .paths
            .iter()
            .filter(|path| !present.contains(path))
            .peekable();
        if missing.peek().is_none() {
            return Ok(false);
        }
        // Windows may report Remove(Any) for a directory with an audio extension.
        // Descendants of that portable path fall between the '/' and '0' suffixes.
        let collation = if cfg!(windows) { "NOCASE" } else { "BINARY" };
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT 1 FROM physical_files WHERE portable_path COLLATE {collation} >= ?1
             AND portable_path COLLATE {collation} < ?2 LIMIT 1"
        ))?;
        for path in missing {
            if stmt.exists([format!("{path}/"), format!("{path}0")])? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

pub(super) fn discover(
    scanner: &LibraryScanner,
    changes: &[LibraryWatchChange],
    observer: &dyn ScanObserver,
) -> Option<WatchedFiles> {
    let mut requested = HashSet::new();
    let mut directories = HashMap::<&Path, HashSet<String>>::new();
    // Several settled batches may have accumulated while another job held the worker.
    let mut paths_per_root = HashMap::<&Path, usize>::new();
    let mut checked_dirs = HashSet::new();
    for change in changes {
        if !observer.checkpoint()
            || change.kind == WatchChangeKind::Reconcile
            || !scanner.is_supported_audio_path(&change.path)
        {
            return None;
        }
        let path = scan_path(change.path.to_str()?);
        // SQLite NOCASE implements ASCII case folding, while scan_path uses Unicode.
        if cfg!(windows) && path.chars().any(|ch| !ch.is_ascii() && ch.is_lowercase()) {
            return None;
        }
        let root = scan_path(change.root.to_str()?);
        let parent = change.path.parent()?;
        let mut ancestors = parent.ancestors();
        loop {
            let dir = ancestors.next()?;
            if checked_dirs.insert(dir) && !fs::symlink_metadata(dir).ok()?.is_dir() {
                return None;
            }
            if scan_path(dir.to_str()?) == root {
                break;
            }
        }
        if requested.insert(path.clone()) {
            let count = paths_per_root.entry(change.root.as_path()).or_default();
            *count += 1;
            if *count > MAX_BATCHED_WATCH_EVENTS_PER_ROOT {
                return None;
            }
            directories.entry(parent).or_default().insert(path);
        }
    }

    let mut audio = Vec::new();
    for (directory, paths) in directories {
        // A sidecar can govern any backing file in its own directory, even with a
        // different basename. Successful enumeration also distinguishes absence
        // from inability to read the parent before allowing an exact-path removal.
        for entry in fs::read_dir(directory).ok()? {
            if !observer.checkpoint() {
                return None;
            }
            let entry = entry.ok()?;
            let path = entry.path();
            if is_cue_sheet_path(&path) && entry.file_type().ok()?.is_file() {
                return None;
            }
            if !scanner.is_supported_audio_path(&path) {
                continue;
            }
            let portable = scan_path(&path.to_string_lossy());
            if paths.contains(&portable) {
                let metadata = entry.metadata().ok()?;
                if !metadata.is_file() {
                    return None;
                }
                audio.push(DiscoveredFile::new(path, portable, &metadata));
            }
        }
    }
    Some(WatchedFiles {
        paths: requested,
        audio,
    })
}
