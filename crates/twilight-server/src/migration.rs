//! Personal backup / Desktop bundle migration (`migrate`) & offline desktop export (`export-migration`).
//!
//! Mirrors `src/main/server/migration.ts`, `desktopMigration.ts`, and `configuration.ts`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use twilight_core::{AppSettings, SettingsStore};
use uuid::Uuid;

use crate::error::{ServerError, ServerResult};
use crate::maintenance::{new_destination, publish_staged_dir};
use crate::profile::{initialize_server_profile, lock_server_profile, require_absolute_path};

/// Migrated desktop store file basenames copied cleanly in `export-migration`.
const EXPORTABLE_STORES: &[&str] = &[
    "settings.json",
    "playback-session.json",
    "playback-queue.json",
    "playlists.json",
    "queue-workspace.json",
    "lyrics-management.json",
    "playback-bookmarks.json",
    "radio-stations.json",
    "podcast-subscriptions.json",
];

/// Summary emitted by `migrate` in preview or apply mode.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationReport {
    pub applied: bool,
    pub mode: String,
    pub source: PathBuf,
    pub destination: PathBuf,
    pub imported_files: Vec<String>,
    pub imported_settings: Vec<String>,
    pub library_roots: Vec<PathBuf>,
}

/// Offline desktop migration bundle manifest (`desktopMigration.ts:75-83`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopMigrationBundle {
    pub format: String,
    pub version: u32,
    pub created_at: String,
    pub stores: Vec<String>,
    pub library_roots: Vec<PathBuf>,
    pub has_dsp_assets: bool,
}

/// Input options for `twilight-server migrate`.
pub struct MigrateOptions {
    pub from: PathBuf,
    pub destination: PathBuf,
    pub library_roots: Vec<PathBuf>,
    pub settings_file: Option<PathBuf>,
    pub dsp_profile: Option<PathBuf>,
    pub impulse_file: Option<PathBuf>,
    pub apply: bool,
}

/// Previews (`apply = false`) or applies (`apply = true`) migrating a personal JSON backup
/// or exported desktop migration bundle into a brand-new server `--data` profile.
pub fn run_migrate(opts: &MigrateOptions) -> ServerResult<MigrationReport> {
    require_absolute_path(&opts.from, "--from")?;
    require_absolute_path(&opts.destination, "--data")?;
    for lib in &opts.library_roots {
        require_absolute_path(lib, "--library")?;
    }
    if let Some(s) = &opts.settings_file {
        require_absolute_path(s, "--settings")?;
    }
    if let Some(d) = &opts.dsp_profile {
        require_absolute_path(d, "--dsp")?;
    }
    if let Some(i) = &opts.impulse_file {
        require_absolute_path(i, "--impulse")?;
    }

    if !opts.from.exists() {
        return Err(ServerError::NotFound(format!(
            "migration source missing: {}",
            opts.from.display()
        )));
    }

    let is_bundle = opts.from.is_dir();
    let mode = if is_bundle {
        "desktop-bundle"
    } else {
        "personal-backup"
    };

    let mut imported_files = Vec::new();
    let mut imported_settings = Vec::new();

    if is_bundle {
        let bundle_raw = fs::read_to_string(opts.from.join("migration.json"))?;
        let bundle: DesktopMigrationBundle = serde_json::from_str(&bundle_raw)?;
        if bundle.format != "twilight-server-migration" || bundle.version != 1 {
            return Err(ServerError::InvalidArgument(
                "invalid desktop migration bundle format".into(),
            ));
        }
        imported_files.extend(bundle.stores);
    } else {
        let raw = fs::read_to_string(&opts.from)?;
        let parsed: serde_json::Value = serde_json::from_str(&raw)?;
        if !parsed.is_object() {
            return Err(ServerError::InvalidArgument(
                "personal backup must be a JSON object".into(),
            ));
        }
        imported_files.push(
            opts.from
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        );
    }

    if let Some(s_path) = &opts.settings_file {
        let raw = fs::read_to_string(s_path)?;
        let parsed: serde_json::Value = serde_json::from_str(&raw)?;
        if let Some(obj) = parsed
            .get("settings")
            .and_then(serde_json::Value::as_object)
            .or_else(|| parsed.as_object())
        {
            imported_settings.extend(obj.keys().cloned());
        }
    }

    if !opts.apply {
        return Ok(MigrationReport {
            applied: false,
            mode: mode.into(),
            source: opts.from.clone(),
            destination: opts.destination.clone(),
            imported_files,
            imported_settings,
            library_roots: opts.library_roots.clone(),
        });
    }

    // Apply atomically into fresh `--data` profile.
    if opts.destination.exists() && fs::read_dir(&opts.destination)?.next().is_some() {
        return Err(ServerError::InvalidArgument(
            "migration --data target must not already contain files".into(),
        ));
    }

    initialize_server_profile(&opts.destination, &opts.library_roots)?;
    let _lock = lock_server_profile(&opts.destination)?;

    if is_bundle {
        for store in EXPORTABLE_STORES {
            let src = opts.from.join(store);
            if src.is_file() {
                fs::copy(src, opts.destination.join(store))?;
            }
        }
        let dsp_dir = opts.from.join("dsp-assets");
        if dsp_dir.is_dir() {
            let dst_dsp = opts.destination.join("dsp-assets");
            fs::create_dir_all(&dst_dsp)?;
            for entry in fs::read_dir(dsp_dir)? {
                let entry = entry?;
                if entry.path().is_file() {
                    fs::copy(entry.path(), dst_dsp.join(entry.file_name()))?;
                }
            }
        }
    }

    if let Some(s_path) = &opts.settings_file {
        let store = SettingsStore::load_or_default(
            opts.destination.join("settings.json"),
            opts.destination.join("music-cache"),
        )?;
        let raw = fs::read_to_string(s_path)?;
        let val: serde_json::Value = serde_json::from_str(&raw)?;
        let payload = val.get("settings").cloned().unwrap_or(val);
        let parsed: AppSettings = serde_json::from_value(payload).unwrap_or_default();
        store.update(|s| *s = parsed)?;
    }

    if let Some(dsp_path) = &opts.dsp_profile {
        let dst_dsp = opts.destination.join("dsp-assets");
        fs::create_dir_all(&dst_dsp)?;
        let name = dsp_path
            .file_name()
            .unwrap_or_else(|| std::ffi::OsStr::new("imported.tedsp"));
        fs::copy(dsp_path, dst_dsp.join(name))?;
        imported_files.push(name.to_string_lossy().into_owned());
    }

    if let Some(imp_path) = &opts.impulse_file {
        let dst_dsp = opts.destination.join("dsp-assets");
        fs::create_dir_all(&dst_dsp)?;
        let name = format!(
            "legacy-{}-{}",
            Uuid::new_v4(),
            imp_path.file_name().unwrap_or_default().to_string_lossy()
        );
        fs::copy(imp_path, dst_dsp.join(&name))?;
        imported_files.push(name);
    }

    Ok(MigrationReport {
        applied: true,
        mode: mode.into(),
        source: opts.from.clone(),
        destination: opts.destination.clone(),
        imported_files,
        imported_settings,
        library_roots: opts.library_roots.clone(),
    })
}

/// Exports an offline desktop data directory into a self-contained migration bundle (`export-migration`).
pub fn export_desktop_migration(
    source: &Path,
    destination: &Path,
    stopped: bool,
    asset_roots: &[PathBuf],
) -> ServerResult<DesktopMigrationBundle> {
    require_absolute_path(source, "--from")?;
    require_absolute_path(destination, "--to")?;
    if !stopped {
        return Err(ServerError::InvalidArgument(
            "export-migration requires --stopped confirmation that desktop app is closed".into(),
        ));
    }
    let canonical_src = fs::canonicalize(source)?;
    let target = new_destination(&canonical_src, destination)?;

    for root in asset_roots {
        require_absolute_path(root, "--asset-root")?;
    }

    let mut copied_stores = Vec::new();
    let mut has_dsp = false;
    publish_staged_dir(&target, |staged| {
        for store in EXPORTABLE_STORES {
            let src_file = canonical_src.join(store);
            if src_file.is_file() {
                fs::copy(&src_file, staged.join(store))?;
                copied_stores.push((*store).to_string());
            }
        }
        let dsp_src = canonical_src.join("dsp-assets");
        if dsp_src.is_dir() {
            has_dsp = true;
            let dsp_dst = staged.join("dsp-assets");
            fs::create_dir_all(&dsp_dst)?;
            for entry in fs::read_dir(dsp_src)? {
                let entry = entry?;
                if entry.path().is_file() {
                    fs::copy(entry.path(), dsp_dst.join(entry.file_name()))?;
                }
            }
        }
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let bundle = DesktopMigrationBundle {
            format: "twilight-server-migration".into(),
            version: 1,
            created_at: format!("{secs}Z"),
            stores: copied_stores.clone(),
            library_roots: asset_roots.to_vec(),
            has_dsp_assets: has_dsp,
        };
        fs::write(
            staged.join("migration.json"),
            serde_json::to_vec_pretty(&bundle)?,
        )?;
        Ok(())
    })?;

    Ok(DesktopMigrationBundle {
        format: "twilight-server-migration".into(),
        version: 1,
        created_at: "exported".into(),
        stores: copied_stores,
        library_roots: asset_roots.to_vec(),
        has_dsp_assets: has_dsp,
    })
}
