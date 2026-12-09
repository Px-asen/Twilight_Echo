//! Profile snapshot backup & restore with inventory verification and SQLite `PRAGMA quick_check`.
//!
//! Direct Rust port of `src/main/server/maintenance.ts`.

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{ServerError, ServerResult};
use crate::profile::{
    SERVER_LOCK_FILE, SERVER_RUN_FILE, SERVER_SERVICE_LOG_FILE, lock_server_profile,
    read_server_profile, require_absolute_path,
};

const TRANSIENT_FILES: &[&str] = &[SERVER_LOCK_FILE, SERVER_RUN_FILE, SERVER_SERVICE_LOG_FILE];

/// Single file entry recorded inside `snapshot.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryEntry {
    pub path: String,
    pub size: u64,
}

/// Manifest persisted alongside snapshot data (`maintenance.ts:31-39`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotManifest {
    pub format: String,
    pub version: u32,
    pub application_version: String,
    pub platform: String,
    pub created_at: String,
    pub profile_id: String,
    /// Original profile location, used only to rebind owned paths when restoring elsewhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_root: Option<PathBuf>,
    pub files: Vec<InventoryEntry>,
}

fn is_transient(rel_path: &str) -> bool {
    TRANSIENT_FILES.contains(&rel_path)
}

fn platform_tag() -> String {
    if cfg!(windows) {
        "win32".into()
    } else if cfg!(target_os = "macos") {
        "darwin".into()
    } else {
        "linux".into()
    }
}

fn iso8601_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format!("{secs}Z")
}

/// Validates and canonicalizes a brand-new destination directory that is NOT inside `source`.
pub fn new_destination(source: &Path, destination: &Path) -> ServerResult<PathBuf> {
    require_absolute_path(destination, "--to/--from destination")?;
    let parent = destination
        .parent()
        .ok_or_else(|| ServerError::InvalidArgument("destination missing parent".into()))?;
    fs::create_dir_all(parent)?;
    let canonical_parent = fs::canonicalize(parent)?;
    let name = destination
        .file_name()
        .ok_or_else(|| ServerError::InvalidArgument("destination missing name".into()))?;
    let canonical_dest = canonical_parent.join(name);

    let canonical_src = fs::canonicalize(source).unwrap_or_else(|_| source.to_path_buf());
    if canonical_dest == canonical_src || canonical_dest.starts_with(&canonical_src) {
        return Err(ServerError::InvalidArgument(
            "destination cannot be equal to or inside source directory".into(),
        ));
    }
    if fs::symlink_metadata(&canonical_dest).is_ok() {
        return Err(ServerError::InvalidArgument(
            "destination already exists; specify a new directory".into(),
        ));
    }
    Ok(canonical_dest)
}

/// Recursively walks `root` returning deterministically sorted relative file entries (`/` separated).
pub fn inventory_directory(root: &Path) -> ServerResult<Vec<InventoryEntry>> {
    let mut files = Vec::new();
    collect_inventory(root, Path::new(""), &mut files)?;
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

fn collect_inventory(
    root: &Path,
    prefix: &Path,
    out: &mut Vec<InventoryEntry>,
) -> ServerResult<()> {
    let cur = if prefix.as_os_str().is_empty() {
        root.to_path_buf()
    } else {
        root.join(prefix)
    };
    let mut entries: Vec<_> = fs::read_dir(&cur)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let name = entry.file_name();
        let rel = if prefix.as_os_str().is_empty() {
            PathBuf::from(&name)
        } else {
            prefix.join(&name)
        };
        let meta = fs::symlink_metadata(entry.path())?;
        if meta.file_type().is_symlink() {
            return Err(ServerError::InvalidArgument(format!(
                "backup directory must not contain symlinks: {}",
                rel.display()
            )));
        }
        if meta.is_dir() {
            collect_inventory(root, &rel, out)?;
        } else if meta.is_file() {
            let posix = rel.to_string_lossy().replace('\\', "/");
            out.push(InventoryEntry {
                path: posix,
                size: meta.len(),
            });
        } else {
            return Err(ServerError::InvalidArgument(format!(
                "unsupported file type in profile: {}",
                rel.display()
            )));
        }
    }
    Ok(())
}

fn copy_inventory(src: &Path, dst: &Path, files: &[InventoryEntry]) -> ServerResult<()> {
    for entry in files {
        let rel = safe_relative_path(&entry.path)?;
        let from = src.join(&rel);
        let to = dst.join(&rel);
        if let Some(p) = to.parent() {
            fs::create_dir_all(p)?;
        }
        if to.exists() {
            return Err(ServerError::InvalidArgument(format!(
                "destination file collision: {}",
                to.display()
            )));
        }
        fs::copy(from, to)?;
    }
    Ok(())
}

fn safe_relative_path(posix: &str) -> ServerResult<PathBuf> {
    let p = Path::new(posix);
    for comp in p.components() {
        if !matches!(comp, Component::Normal(_)) {
            return Err(ServerError::InvalidArgument(format!(
                "invalid relative inventory path: {posix}"
            )));
        }
    }
    Ok(p.to_path_buf())
}

/// Runs `PRAGMA quick_check` read-only on all `.sqlite` databases inside `root`.
pub fn verify_sqlite_databases(root: &Path, files: &[InventoryEntry]) -> ServerResult<()> {
    for entry in files.iter().filter(|f| f.path.ends_with(".sqlite")) {
        let db_path = root.join(safe_relative_path(&entry.path)?);
        let conn = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let res: String = conn.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
        if res != "ok" {
            return Err(ServerError::Runtime(format!(
                "SQLite quick_check failed for {}: {res}",
                entry.path
            )));
        }
    }
    Ok(())
}

/// Publishes a staged sibling directory atomically once callback validation completes.
pub fn publish_staged_dir<F>(destination: &Path, writer: F) -> ServerResult<()>
where
    F: FnOnce(&Path) -> ServerResult<()>,
{
    let staged = destination.with_file_name(format!(
        "{}.partial-{}",
        destination
            .file_name()
            .unwrap_or_default()
            .to_string_lossy(),
        Uuid::new_v4()
    ));
    fs::create_dir_all(&staged)?;
    if let Err(err) = writer(&staged) {
        let _ = fs::remove_dir_all(&staged);
        return Err(err);
    }
    if let Err(err) = fs::rename(&staged, destination) {
        let _ = fs::remove_dir_all(&staged);
        return Err(ServerError::Io(err));
    }
    Ok(())
}

/// Snapshots a stopped & locked profile directory after inventory & SQLite quick checks.
pub fn backup_server_profile(
    root: &Path,
    destination: &Path,
    application_version: &str,
) -> ServerResult<SnapshotManifest> {
    let source = fs::canonicalize(root)?;
    let target = new_destination(&source, destination)?;
    let _lock = lock_server_profile(&source)?;
    snapshot_locked_server_profile(&source, &target, application_version)
}

/// Snapshots a profile whose exclusive lock is already held by the caller (e.g. `upgrade`).
pub fn snapshot_locked_server_profile(
    source: &Path,
    target: &Path,
    application_version: &str,
) -> ServerResult<SnapshotManifest> {
    let profile = read_server_profile(source)?;
    let files: Vec<InventoryEntry> = inventory_directory(source)?
        .into_iter()
        .filter(|e| !is_transient(&e.path))
        .collect();

    let mut manifest_out: Option<SnapshotManifest> = None;
    publish_staged_dir(target, |staged| {
        let data_dir = staged.join("data");
        fs::create_dir_all(&data_dir)?;
        copy_inventory(source, &data_dir, &files)?;
        verify_sqlite_databases(&data_dir, &files)?;

        let manifest = SnapshotManifest {
            format: "twilight-server-snapshot".into(),
            version: 1,
            application_version: application_version.to_string(),
            platform: platform_tag(),
            created_at: iso8601_now(),
            profile_id: profile.id.clone(),
            source_root: Some(source.to_path_buf()),
            files: inventory_directory(&data_dir)?,
        };
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(staged.join("snapshot.json"))?;
        f.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
        f.sync_all()?;
        manifest_out = Some(manifest);
        Ok(())
    })?;

    manifest_out.ok_or_else(|| ServerError::Runtime("missing backup manifest".into()))
}

/// Verifies snapshot integrity, platform/version compatibility, and atomically restores into a new directory.
pub fn restore_server_profile(
    snapshot: &Path,
    destination: &Path,
    application_version: &str,
) -> ServerResult<SnapshotManifest> {
    let source = fs::canonicalize(snapshot)?;
    let target = new_destination(&source, destination)?;
    let raw = fs::read_to_string(source.join("snapshot.json"))?;
    let manifest: SnapshotManifest = serde_json::from_str(&raw)?;
    if manifest.format != "twilight-server-snapshot" || manifest.version != 1 {
        return Err(ServerError::InvalidArgument(
            "invalid backup snapshot manifest".into(),
        ));
    }
    if manifest.application_version != application_version || manifest.platform != platform_tag() {
        return Err(ServerError::InvalidArgument(format!(
            "snapshot requires appVersion={} platform={}",
            manifest.application_version, manifest.platform
        )));
    }
    let data_dir = source.join("data");
    let actual_files = inventory_directory(&data_dir)?;
    if actual_files != manifest.files {
        return Err(ServerError::InvalidArgument(
            "snapshot inventory mismatch; aborting restore".into(),
        ));
    }
    let transient: BTreeSet<&str> = TRANSIENT_FILES.iter().copied().collect();
    if actual_files
        .iter()
        .any(|f| transient.contains(f.path.as_str()))
    {
        return Err(ServerError::InvalidArgument(
            "snapshot contains forbidden transient lock or runtime file".into(),
        ));
    }

    publish_staged_dir(&target, |staged| {
        copy_inventory(&data_dir, staged, &actual_files)?;
        verify_sqlite_databases(staged, &actual_files)?;
        let restored = read_server_profile(staged)?;
        if restored.id != manifest.profile_id {
            return Err(ServerError::InvalidArgument(
                "restored profile id mismatch".into(),
            ));
        }
        if let Some(original) = manifest.source_root.as_deref() {
            crate::upgrade::rebase_upgraded_settings_at(original, &target, staged)?;
        }
        Ok(())
    })?;

    Ok(manifest)
}
