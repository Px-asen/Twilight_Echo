//! Personal backup / Desktop bundle migration (`migrate`) & offline desktop export (`export-migration`).
//!
//! Full Rust parity with `src/main/server/migration.ts`, `desktopMigration.ts`, and `configuration.ts`.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use twilight_core::{AppSettings, SettingsStore};
use twilight_db::identity::{compute_stable_hex_id, normalize_portable_library_path};
use twilight_db::library::{
    PhysicalFileInput, TrackInput, add_library_exclusion, rebuild_all_collections,
    upsert_library_root, upsert_physical_files, upsert_tracks,
};
use twilight_db::personal::{
    PlaylistItemInput, PreferenceState, assign_tag, build_target_key, create_or_get_tag,
    ensure_default_favorites_playlist, set_preference, set_rating, upsert_playlist,
};
use twilight_db::{CheckpointMode, TwilightDb};
use uuid::Uuid;

use crate::dsp::{
    DspAssetCatalog, DspAssetRecord, build_tedsp_archive_bytes, now_rfc3339_utc,
    parse_tedsp_archive_bytes,
};
use crate::error::{ServerError, ServerResult};
use crate::maintenance::{new_destination, publish_staged_dir};
use crate::profile::{
    initialize_server_profile, lock_server_profile, read_server_profile, require_absolute_path,
};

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

/// Path prefix remapping entry (`shared/personalBackup.ts:35-38`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PathMapping {
    pub from: String,
    pub to: String,
}

/// Restore options accepted by `migrate --options <JSON|FILE>`.
/// Supports both Electron `{ conflict, mappings, domains }` and boolean shorthand flags
/// (`includeSettings`, `includeLibrary`, `includePlaylists`, `includeRatings`, etc.).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrateRestoreOptions {
    #[serde(default = "default_conflict")]
    pub conflict: String,
    #[serde(default)]
    pub mappings: Vec<PathMapping>,
    #[serde(default)]
    pub domains: Vec<String>,
    #[serde(default)]
    pub include_settings: Option<bool>,
    #[serde(default)]
    pub include_library: Option<bool>,
    #[serde(default)]
    pub include_playlists: Option<bool>,
    #[serde(default)]
    pub include_ratings: Option<bool>,
    #[serde(default)]
    pub include_preferences: Option<bool>,
    #[serde(default)]
    pub include_tags: Option<bool>,
    #[serde(default)]
    pub include_playback: Option<bool>,
    #[serde(default)]
    pub include_queue: Option<bool>,
    #[serde(default)]
    pub include_lyrics: Option<bool>,
    #[serde(default)]
    pub include_bookmarks: Option<bool>,
    #[serde(default)]
    pub include_radio: Option<bool>,
    #[serde(default)]
    pub include_podcasts: Option<bool>,
    #[serde(default)]
    pub include_statistics: Option<bool>,
    #[serde(default)]
    pub include_versions: Option<bool>,
}

fn default_conflict() -> String {
    "use-backup".into()
}

impl MigrateRestoreOptions {
    /// Parses `--options` accepting either raw inline JSON or an absolute/relative JSON file path.
    pub fn parse_json_or_file(raw: &str) -> ServerResult<Self> {
        let trimmed = raw.trim();
        let text = if trimmed.starts_with('{') {
            trimmed.to_string()
        } else {
            fs::read_to_string(Path::new(trimmed)).map_err(|e| {
                ServerError::InvalidArgument(format!("failed reading --options `{trimmed}`: {e}"))
            })?
        };
        let opts: Self = serde_json::from_str(&text)
            .map_err(|e| ServerError::InvalidArgument(format!("invalid --options JSON: {e}")))?;
        if !matches!(opts.conflict.as_str(), "use-backup" | "keep-local") {
            return Err(ServerError::InvalidArgument(format!(
                "invalid restore conflict mode `{}`",
                opts.conflict
            )));
        }
        Ok(opts)
    }

    fn wants(&self, domain: &str, flag: Option<bool>) -> bool {
        if let Some(explicit) = flag {
            return explicit;
        }
        if !self.domains.is_empty() {
            return self.domains.iter().any(|d| d == domain);
        }
        true
    }

    #[must_use]
    pub fn wants_settings(&self) -> bool {
        self.wants("settings", self.include_settings)
    }
    #[must_use]
    pub fn wants_library(&self) -> bool {
        self.wants("library", self.include_library)
    }
    #[must_use]
    pub fn wants_playlists(&self) -> bool {
        self.wants("playlists", self.include_playlists)
    }
    #[must_use]
    pub fn wants_ratings(&self) -> bool {
        self.wants("music", self.include_ratings)
            || self.domains.iter().any(|d| d == "ratings")
    }
    #[must_use]
    pub fn wants_preferences(&self) -> bool {
        self.wants("music", self.include_preferences)
            || self.domains.iter().any(|d| d == "preferences")
    }
    #[must_use]
    pub fn wants_tags(&self) -> bool {
        self.wants("music", self.include_tags) || self.domains.iter().any(|d| d == "tags")
    }
    #[must_use]
    pub fn wants_playback(&self) -> bool {
        self.wants("playback", self.include_playback)
    }
    #[must_use]
    pub fn wants_queue(&self) -> bool {
        self.wants("queue", self.include_queue)
    }
    #[must_use]
    pub fn wants_lyrics(&self) -> bool {
        self.wants("lyrics", self.include_lyrics)
    }
    #[must_use]
    pub fn wants_bookmarks(&self) -> bool {
        self.wants("bookmarks", self.include_bookmarks)
    }
    #[must_use]
    pub fn wants_radio(&self) -> bool {
        self.wants("radio", self.include_radio)
    }
    #[must_use]
    pub fn wants_podcasts(&self) -> bool {
        self.wants("podcasts", self.include_podcasts)
    }
    #[must_use]
    pub fn wants_statistics(&self) -> bool {
        self.wants("statistics", self.include_statistics)
    }
    #[must_use]
    pub fn wants_versions(&self) -> bool {
        self.wants("versions", self.include_versions)
    }
}

/// Counts of SQLite & configuration records imported during `migrate`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationCounts {
    pub tracks: usize,
    pub playlists: usize,
    pub ratings: usize,
    pub preferences: usize,
    pub tags: usize,
    pub statistics: usize,
    pub versions: usize,
    pub dsp_scenes: usize,
    pub dsp_assets: usize,
    pub zones: usize,
    pub groups: usize,
}

/// Summary emitted by `migrate` in preview or apply mode and written to `server-migration.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationReport {
    pub format: String,
    pub version: u32,
    pub applied: bool,
    pub mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    pub source: PathBuf,
    pub destination: PathBuf,
    pub imported_files: Vec<String>,
    pub imported_settings: Vec<String>,
    pub library_roots: Vec<PathBuf>,
    pub counts: MigrationCounts,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<MigrateRestoreOptions>,
}

/// Primary configuration pointers inside `migration.json` (`desktopMigration.ts:60-66`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BundleConfigFiles {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dsp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impulse: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
}

/// Offline desktop migration bundle manifest (`desktopMigration.ts:75-83`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopMigrationBundle {
    pub format: String,
    pub version: u32,
    pub created_at: String,
    #[serde(default)]
    pub personal: Option<String>,
    #[serde(default)]
    pub primary: BundleConfigFiles,
    #[serde(default)]
    pub zones: Vec<Value>,
    #[serde(default)]
    pub groups: Vec<Value>,
    #[serde(default)]
    pub stores: Vec<String>,
    #[serde(default)]
    pub library_roots: Vec<PathBuf>,
    #[serde(default)]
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
    pub restore_options: Option<MigrateRestoreOptions>,
    pub asset_roots: Vec<PathBuf>,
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
    for root in &opts.asset_roots {
        require_absolute_path(root, "--asset-root")?;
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

    let restore = opts.restore_options.clone().unwrap_or_default();
    let is_bundle = opts.from.is_dir();
    let mode = if is_bundle {
        "desktop-bundle"
    } else {
        "personal-backup"
    };

    let mut imported_files = Vec::new();
    let mut imported_settings = Vec::new();
    let mut counts = MigrationCounts::default();

    let mut bundle_manifest: Option<DesktopMigrationBundle> = None;
    let mut personal_doc: Option<Value> = None;
    let mut effective_settings_file = opts.settings_file.clone();
    let mut effective_dsp_file = opts.dsp_profile.clone();
    let mut effective_impulse_file = opts.impulse_file.clone();

    if is_bundle {
        let bundle_raw = fs::read_to_string(opts.from.join("migration.json"))?;
        let bundle: DesktopMigrationBundle = serde_json::from_str(&bundle_raw)?;
        if bundle.format != "twilight-server-migration" || bundle.version != 1 {
            return Err(ServerError::InvalidArgument(
                "invalid desktop migration bundle format".into(),
            ));
        }
        imported_files.extend(bundle.stores.clone());
        if let Some(ref rel_personal) = bundle.personal {
            let p_path = safe_bundle_path(&opts.from, rel_personal)?;
            if p_path.is_file() {
                let raw = fs::read_to_string(&p_path)?;
                personal_doc = Some(serde_json::from_str(&raw)?);
                imported_files.push(rel_personal.clone());
            }
        }
        if effective_settings_file.is_none()
            && let Some(ref rel_s) = bundle.primary.settings
        {
            let p = safe_bundle_path(&opts.from, rel_s)?;
            if p.is_file() {
                effective_settings_file = Some(p);
            }
        }
        if effective_dsp_file.is_none()
            && let Some(ref rel_d) = bundle.primary.dsp
        {
            let p = safe_bundle_path(&opts.from, rel_d)?;
            if p.is_file() {
                effective_dsp_file = Some(p);
            }
        }
        if effective_impulse_file.is_none()
            && let Some(ref rel_i) = bundle.primary.impulse
        {
            let p = safe_bundle_path(&opts.from, rel_i)?;
            if p.is_file() {
                effective_impulse_file = Some(p);
            }
        }
        counts.zones = bundle.zones.len();
        counts.groups = bundle.groups.len();
        bundle_manifest = Some(bundle);
    } else {
        let raw = fs::read_to_string(&opts.from)?;
        let parsed: Value = serde_json::from_str(&raw)?;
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
        personal_doc = Some(parsed);
    }

    // Preview counts from personal backup JSON.
    if let Some(ref doc) = personal_doc {
        let data = doc.get("data").unwrap_or(doc);
        if restore.wants_library() {
            validate_mapped_library_folders(data, &restore.mappings, &opts.library_roots)?;
        }
        if restore.wants_settings()
            && let Some(obj) = data
                .get("settings")
                .or_else(|| doc.get("settings"))
                .and_then(Value::as_object)
        {
            imported_settings.extend(obj.keys().cloned());
        }
        if restore.wants_library() {
            counts.tracks = extract_backup_tracks(data).len();
        }
        if restore.wants_playlists() {
            counts.playlists = extract_backup_playlists(data).len();
        }
        if restore.wants_ratings() {
            counts.ratings = extract_backup_ratings(data).len();
        }
        if restore.wants_preferences() {
            counts.preferences = extract_backup_preferences(data).len();
        }
        if restore.wants_tags() {
            counts.tags = extract_backup_tags(data).len();
        }
        if restore.wants_statistics() && data.get("statistics").is_some() {
            counts.statistics = data
                .pointer("/statistics/tracks")
                .and_then(Value::as_object)
                .map_or(0, |m| m.len());
        }
        if restore.wants_versions() && data.get("versions").is_some() {
            counts.versions = ["/versions/tracks/versions", "/versions/tracks/families",
                "/versions/albums/versions", "/versions/albums/families"]
                .iter()
                .map(|p| data.pointer(p).and_then(Value::as_array).map_or(0, Vec::len))
                .sum();
        }
    }

    // Preview optional `--settings`, `--dsp`, `--impulse`.
    if let Some(ref s_path) = effective_settings_file {
        let raw = fs::read_to_string(s_path)?;
        let parsed: Value = serde_json::from_str(&raw)?;
        if let Some(obj) = parsed
            .get("settings")
            .and_then(Value::as_object)
            .or_else(|| parsed.as_object())
        {
            for k in obj.keys() {
                if !imported_settings.contains(k) {
                    imported_settings.push(k.clone());
                }
            }
        }
    }
    if let Some(ref dsp_path) = effective_dsp_file {
        let bytes = fs::read(dsp_path)?;
        let parsed = parse_tedsp_archive_bytes(&bytes);
        if !parsed.issues.is_empty() {
            return Err(ServerError::InvalidArgument(format!(
                "invalid --dsp archive {}: {}",
                dsp_path.display(),
                parsed.issues.join("; ")
            )));
        }
        if let Some(m) = parsed.manifest {
            counts.dsp_scenes += m.profile.scenes.len();
            counts.dsp_assets += m.assets.len();
        }
    }
    if let Some(ref imp_path) = effective_impulse_file {
        if !imp_path.is_file() {
            return Err(ServerError::NotFound(format!(
                "impulse file missing: {}",
                imp_path.display()
            )));
        }
        counts.dsp_assets += 1;
    }

    if !opts.apply {
        return Ok(MigrationReport {
            format: "twilight-server-personal-migration".into(),
            version: 1,
            applied: false,
            mode: mode.into(),
            profile_id: None,
            source: opts.from.clone(),
            destination: opts.destination.clone(),
            imported_files,
            imported_settings,
            library_roots: opts.library_roots.clone(),
            counts,
            options: opts.restore_options.clone(),
        });
    }

    // Apply atomically into fresh `--data` profile.
    if opts.destination.exists() && fs::read_dir(&opts.destination)?.next().is_some() {
        return Err(ServerError::InvalidArgument(
            "migration --data target must not already contain files".into(),
        ));
    }

    let profile = initialize_server_profile(&opts.destination, &opts.library_roots)?;
    let _lock = lock_server_profile(&opts.destination)?;

    // 1. Copy bundle stores, zones, groups, and managed dsp-assets if migrating a desktop bundle.
    if is_bundle {
        for store in EXPORTABLE_STORES {
            let src = opts.from.join(store);
            if src.is_file() {
                fs::copy(src, opts.destination.join(store))?;
            }
        }
        for name in ["zones-sessions.json", "audio-sync-groups.json", "audio-zones.json"] {
            let src = opts.from.join(name);
            if src.is_file() {
                fs::copy(src, opts.destination.join(name))?;
                if !imported_files.iter().any(|f| f == name) {
                    imported_files.push(name.to_string());
                }
            }
        }
        for sub in ["zones", "groups", "dsp-assets", "dsp-vst3"] {
            let src_dir = opts.from.join(sub);
            if src_dir.is_dir() {
                copy_dir_recursive(&src_dir, &opts.destination.join(sub))?;
            }
        }
    }

    // 2. Open real SQLite database (`music-library.sqlite`) and apply personal backup data.
    let db_path = opts.destination.join("music-library.sqlite");
    let db = TwilightDb::open(&db_path)?;
    ensure_default_favorites_playlist(&db)?;

    // Persist authorized library roots into SQLite `library_roots`.
    for root in &opts.library_roots {
        let raw = root.to_string_lossy();
        let norm = normalize_portable_library_path(&raw);
        let root_id = compute_stable_hex_id("root", &norm);
        let label = root
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&raw);
        let _ = upsert_library_root(&db, &root_id, &raw, label, true, "incremental", None);
    }

    let mut applied_counts = MigrationCounts {
        zones: counts.zones,
        groups: counts.groups,
        ..Default::default()
    };

    if let Some(ref doc) = personal_doc {
        let data = doc.get("data").unwrap_or(doc);

        // 2a. Import embedded settings if included.
        if restore.wants_settings()
            && let Some(raw_settings) = data.get("settings").or_else(|| doc.get("settings"))
            && raw_settings.is_object()
        {
            let mut remapped = raw_settings.clone();
            remap_personal_paths(&mut remapped, &restore.mappings, "");
            merge_settings_value(&opts.destination, &remapped)?;
        }

        // 2b. Import library tracks, folders & exclusions into SQLite.
        if restore.wants_library() {
            if let Some(folders) = data.pointer("/library/folders").and_then(Value::as_array) {
                for f in folders.iter().filter_map(Value::as_str) {
                    let mapped = apply_path_mappings(f, &restore.mappings);
                    let norm = normalize_portable_library_path(&mapped);
                    let root_id = compute_stable_hex_id("root", &norm);
                    let label = Path::new(&mapped)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&mapped);
                    let _ = upsert_library_root(
                        &db,
                        &root_id,
                        &mapped,
                        label,
                        true,
                        "incremental",
                        None,
                    );
                }
            }
            if let Some(exclusions) = data.pointer("/library/exclusions").and_then(Value::as_array) {
                for ex in exclusions {
                    if let Some(p) = ex
                        .as_str()
                        .or_else(|| ex.get("path").and_then(Value::as_str))
                    {
                        let mapped = apply_path_mappings(p, &restore.mappings);
                        let reason = ex
                            .get("reason")
                            .and_then(Value::as_str)
                            .unwrap_or("migrated");
                        let _ = add_library_exclusion(&db, &mapped, reason);
                    }
                }
            }
            let raw_tracks = extract_backup_tracks(data);
            if !raw_tracks.is_empty() {
                let mut phys_inputs = Vec::with_capacity(raw_tracks.len());
                let mut track_inputs = Vec::with_capacity(raw_tracks.len());
                for (idx, tr) in raw_tracks.iter().enumerate() {
                    let raw_path = tr
                        .get("filePath")
                        .or_else(|| tr.get("portablePath"))
                        .or_else(|| tr.get("path"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let mapped_path = apply_path_mappings(raw_path, &restore.mappings);
                    let id = tr
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("local:migrated-{idx}"));
                    let file_key = tr
                        .get("fileKey")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("fk-{}", twilight_plugins::hex_sha256(mapped_path.as_bytes())));
                    phys_inputs.push(PhysicalFileInput {
                        file_key: file_key.clone(),
                        abs_path: mapped_path.clone(),
                        size: tr.get("size").and_then(Value::as_i64).unwrap_or(0),
                        mtime_ms: tr.get("mtimeMs").and_then(Value::as_i64).unwrap_or(0),
                        ..Default::default()
                    });
                    track_inputs.push(TrackInput {
                        id,
                        file_key,
                        source: tr
                            .get("source")
                            .and_then(Value::as_str)
                            .unwrap_or("local")
                            .to_string(),
                        title: tr
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or("Untitled")
                            .to_string(),
                        artist: tr
                            .get("artist")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        album: tr
                            .get("album")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        album_artist: tr
                            .get("albumArtist")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        genre: tr
                            .get("genre")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        composer: tr
                            .get("composer")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        year: tr.get("year").and_then(Value::as_i64),
                        track_number: tr.get("trackNumber").and_then(Value::as_i64),
                        disc_number: tr.get("discNumber").and_then(Value::as_i64),
                        duration: tr.get("duration").and_then(Value::as_f64).unwrap_or(0.0),
                        sample_rate: tr.get("sampleRate").and_then(Value::as_i64),
                        bits_per_sample: tr.get("bitsPerSample").and_then(Value::as_i64),
                        channels: tr.get("channels").and_then(Value::as_i64),
                        bitrate: tr.get("bitrate").and_then(Value::as_i64),
                        codec: tr
                            .get("codec")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        is_lossless: tr.get("isLossless").and_then(Value::as_bool).unwrap_or(false),
                        is_hi_res: tr.get("isHiRes").and_then(Value::as_bool).unwrap_or(false),
                        file_path: mapped_path,
                        cover_ref: tr
                            .get("coverRef")
                            .or_else(|| tr.get("cover"))
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        added_at: tr.get("addedAt").and_then(Value::as_i64).unwrap_or(0),
                        play_count: tr.get("playCount").and_then(Value::as_i64).unwrap_or(0),
                        last_played_at: tr.get("lastPlayedAt").and_then(Value::as_i64).unwrap_or(0),
                        is_favorite: tr.get("isFavorite").and_then(Value::as_bool).unwrap_or(false),
                        rating_steps: tr.get("ratingSteps").and_then(Value::as_i64),
                        ..Default::default()
                    });
                }
                upsert_physical_files(&db, &phys_inputs)?;
                upsert_tracks(&db, &track_inputs)?;
                let _ = rebuild_all_collections(&db);
                applied_counts.tracks = track_inputs.len();
            }
        }

        // 2c. Import playlists into SQLite.
        if restore.wants_playlists() {
            for pl in extract_backup_playlists(data) {
                let id = pl
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("pl-{}", Uuid::new_v4()));
                let name = pl
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("Imported Playlist");
                let kind = pl.get("kind").and_then(Value::as_str).unwrap_or("manual");
                let description = pl.get("description").and_then(Value::as_str).unwrap_or("");
                let is_fav = pl
                    .get("isDefault")
                    .or_else(|| pl.get("isFavoritesBacking"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if is_fav && id == "pl_favorites" {
                    // Default favorites playlist is managed via preferences; preserve items if supplied.
                }
                let mut items = Vec::new();
                if let Some(arr) = pl.get("items").and_then(Value::as_array) {
                    for it in arr {
                        let tid = it
                            .get("trackId")
                            .or_else(|| it.get("id"))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        if tid.is_empty() {
                            continue;
                        }
                        let fp = apply_path_mappings(
                            it.get("filePath")
                                .or_else(|| it.get("portablePath"))
                                .and_then(Value::as_str)
                                .unwrap_or(""),
                            &restore.mappings,
                        );
                        items.push(PlaylistItemInput {
                            entry_id: it.get("entryId").and_then(Value::as_str).map(str::to_string),
                            track_id: tid.to_string(),
                            source: it
                                .get("source")
                                .and_then(Value::as_str)
                                .unwrap_or("local")
                                .to_string(),
                            file_path: fp,
                            snapshot_json: it
                                .get("snapshotJson")
                                .and_then(Value::as_str)
                                .map(str::to_string)
                                .or_else(|| Some(it.to_string())),
                            added_at: it.get("addedAt").and_then(Value::as_i64).unwrap_or(0),
                        });
                    }
                } else if let Some(arr) = pl.get("trackIds").and_then(Value::as_array) {
                    for tid in arr.iter().filter_map(Value::as_str) {
                        items.push(PlaylistItemInput {
                            entry_id: None,
                            track_id: tid.to_string(),
                            source: "local".into(),
                            file_path: String::new(),
                            snapshot_json: None,
                            added_at: 0,
                        });
                    }
                }
                upsert_playlist(
                    &db,
                    &id,
                    name,
                    kind,
                    description,
                    pl.get("coverRef").and_then(Value::as_str),
                    is_fav,
                    pl.get("aggregateRuleJson").and_then(Value::as_str),
                    pl.get("externalSourcePath").and_then(Value::as_str),
                    &items,
                )?;
                applied_counts.playlists += 1;
            }
        }

        // 2d. Import ratings into SQLite.
        if restore.wants_ratings() {
            for (target_key, steps) in extract_backup_ratings(data) {
                set_rating(&db, &target_key, steps, "migration")?;
                applied_counts.ratings += 1;
            }
        }

        // 2e. Import preferences (favorite / ban / none) into SQLite.
        if restore.wants_preferences() {
            for (target_key, state) in extract_backup_preferences(data) {
                set_preference(&db, &target_key, state, "migration")?;
                applied_counts.preferences += 1;
            }
        }

        // 2f. Import personal tags & assignments into SQLite.
        if restore.wants_tags() {
            for (name, color, targets) in extract_backup_tags(data) {
                let tag_id = create_or_get_tag(&db, &name, color.as_deref())?;
                for tk in targets {
                    assign_tag(&db, &tag_id, &tk)?;
                }
                applied_counts.tags += 1;
            }
        }

        let (stats, versions) = twilight_db::personal_backup::import_selected_domains(
            &db,
            data,
            restore.wants_statistics(),
            restore.wants_versions(),
        )?;
        applied_counts.statistics = stats;
        applied_counts.versions = versions;

        // 2g. Write JSON domain sidecars when included in backup.
        let json_domains: &[(&str, &str, bool)] = &[
            ("playback", "playback-session.json", restore.wants_playback()),
            ("queue", "queue-workspace.json", restore.wants_queue()),
            ("lyrics", "lyrics-management.json", restore.wants_lyrics()),
            ("bookmarks", "playback-bookmarks.json", restore.wants_bookmarks()),
            ("radio", "radio-stations.json", restore.wants_radio()),
            ("podcasts", "podcast-subscriptions.json", restore.wants_podcasts()),
        ];
        for &(domain, file_name, enabled) in json_domains {
            if enabled
                && let Some(val) = data.get(domain)
                && !val.is_null()
            {
                let dst = opts.destination.join(file_name);
                if !dst.exists() {
                    let mut remapped = val.clone();
                    remap_personal_paths(&mut remapped, &restore.mappings, "");
                    fs::write(&dst, serde_json::to_vec_pretty(&remapped)?)?;
                    if !imported_files.iter().any(|f| f == file_name) {
                        imported_files.push(file_name.to_string());
                    }
                }
            }
        }
    }

    // 3. Apply explicit `--settings` override file cleanly.
    if let Some(ref s_path) = effective_settings_file {
        let raw = fs::read_to_string(s_path)?;
        let mut val: Value = serde_json::from_str(&raw)?;
        remap_personal_paths(&mut val, &restore.mappings, "");
        let payload = val.get("settings").cloned().unwrap_or(val);
        merge_settings_value(&opts.destination, &payload)?;
    }

    // 4. Import `--dsp` `.tedsp` profile archive & embedded IR assets cleanly.
    let mut catalog = load_or_empty_dsp_catalog(&opts.destination)?;
    if let Some(ref dsp_path) = effective_dsp_file {
        let bytes = fs::read(dsp_path)?;
        let parsed = parse_tedsp_archive_bytes(&bytes);
        if !parsed.issues.is_empty() {
            return Err(ServerError::InvalidArgument(format!(
                "invalid .tedsp archive: {}",
                parsed.issues.join("; ")
            )));
        }
        if let Some(manifest) = parsed.manifest {
            let assets_dir = opts.destination.join("dsp-assets");
            fs::create_dir_all(&assets_dir)?;
            for entry in &manifest.assets {
                if let Some(data) = parsed.embedded_files.get(&entry.archive_path) {
                    let safe_id = entry.asset.id.replace([':', '/', '\\'], "_");
                    let dest = assets_dir.join(format!("{safe_id}-{}", entry.asset.file_name));
                    fs::write(&dest, data)?;
                    catalog.assets.retain(|a| a.id != entry.asset.id);
                    catalog.assets.push(DspAssetRecord {
                        id: entry.asset.id.clone(),
                        kind: entry.asset.kind.clone(),
                        name: entry.asset.name.clone(),
                        file_name: entry.asset.file_name.clone(),
                        path: dest,
                        byte_size: data.len() as u64,
                        sha256: twilight_plugins::hex_sha256(data),
                        created_at: now_rfc3339_utc(),
                    });
                    applied_counts.dsp_assets += 1;
                }
            }
            let store = SettingsStore::load_or_default(
                opts.destination.join("settings.json"),
                opts.destination.join("music-cache"),
            )?;
            let scenes_len = manifest.profile.scenes.len();
            store.update(|s| {
                s.dsp_scenes = manifest.profile.scenes.clone();
                s.dsp_pinned_scene_id = manifest.profile.pinned_scene_id.clone();
            })?;
            applied_counts.dsp_scenes += scenes_len;
            catalog.pinned_scene_id = manifest.profile.pinned_scene_id;
            catalog.revision += 1;
            imported_files.push(
                dsp_path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }

    // 5. Import `--impulse` legacy IR file cleanly into `dsp-assets` and wire `convolverIrPath`.
    if let Some(ref imp_path) = effective_impulse_file {
        let assets_dir = opts.destination.join("dsp-assets");
        fs::create_dir_all(&assets_dir)?;
        let data = fs::read(imp_path)?;
        let sha = twilight_plugins::hex_sha256(&data);
        let orig_name = imp_path
            .file_name()
            .unwrap_or_else(|| std::ffi::OsStr::new("impulse.wav"))
            .to_string_lossy()
            .into_owned();
        let file_name = format!("legacy-{}-{orig_name}", &sha[..12]);
        let dest = assets_dir.join(&file_name);
        fs::write(&dest, &data)?;
        let asset_id = format!("impulseResponse:{sha}");
        catalog.assets.retain(|a| a.id != asset_id);
        catalog.assets.push(DspAssetRecord {
            id: asset_id,
            kind: "impulseResponse".into(),
            name: orig_name,
            file_name: file_name.clone(),
            path: dest.clone(),
            byte_size: data.len() as u64,
            sha256: sha,
            created_at: now_rfc3339_utc(),
        });
        catalog.revision += 1;
        let store = SettingsStore::load_or_default(
            opts.destination.join("settings.json"),
            opts.destination.join("music-cache"),
        )?;
        store.update(|s| {
            s.audio_processing.convolver_ir_path = dest.to_string_lossy().into_owned();
        })?;
        applied_counts.dsp_assets += 1;
        imported_files.push(file_name);
    }

    if !catalog.assets.is_empty() || catalog.revision > 0 {
        save_dsp_catalog(&opts.destination, &catalog)?;
    }

    if is_bundle {
        crate::upgrade::rebase_upgraded_settings(&opts.from, &opts.destination)?;
    }

    // Ensure SQLite integrity via PRAGMA quick_check + WAL truncate checkpoint.
    db.checkpoint_wal(CheckpointMode::Truncate)?;
    drop(db);
    let check_conn = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let quick: String = check_conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
    if quick != "ok" {
        return Err(ServerError::Runtime(format!(
            "migrated SQLite quick_check failed: {quick}"
        )));
    }
    drop(check_conn);

    // Migrated queue stays disconnected until a Bridge peer is explicitly authorized (`migration.ts:157`).
    let bridge_sel = opts.destination.join("bridge-output-selection.json");
    if !bridge_sel.exists() {
        fs::write(bridge_sel, r#"{"version":1,"selected":true}"#)?;
    }

    let _ = bundle_manifest;
    let report = MigrationReport {
        format: "twilight-server-personal-migration".into(),
        version: 1,
        applied: true,
        mode: mode.into(),
        profile_id: Some(profile.id),
        source: opts.from.clone(),
        destination: opts.destination.clone(),
        imported_files,
        imported_settings,
        library_roots: opts.library_roots.clone(),
        counts: applied_counts,
        options: opts.restore_options.clone(),
    };
    fs::write(
        opts.destination.join("server-migration.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;

    Ok(report)
}

/// Exports an offline desktop or server data directory into a self-contained migration bundle
/// (`export-migration`) including `personal.json` (exported from SQLite), `local/settings.json`,
/// `local/profile.tedsp`, and `zones/` & `groups/` playback context/order snapshots.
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

    let mut canonical_asset_roots = Vec::new();
    for root in asset_roots {
        require_absolute_path(root, "--asset-root")?;
        canonical_asset_roots.push(fs::canonicalize(root)?);
    }

    // If exporting a server profile, acquire exclusive profile lock briefly to guarantee offline state.
    let _profile_lock = if canonical_src.join("server.json").is_file() {
        let _ = read_server_profile(&canonical_src)?;
        Some(lock_server_profile(&canonical_src)?)
    } else {
        None
    };

    let mut manifest_out: Option<DesktopMigrationBundle> = None;

    publish_staged_dir(&target, |staged| {
        let mut copied_stores = Vec::new();
        for store in EXPORTABLE_STORES {
            let src_file = canonical_src.join(store);
            if src_file.is_file() {
                fs::copy(&src_file, staged.join(store))?;
                copied_stores.push((*store).to_string());
            }
        }

        // Copy managed `dsp-assets/` directory if present.
        let dsp_src = canonical_src.join("dsp-assets");
        let mut has_dsp = false;
        let mut export_assets: Vec<DspAssetRecord> = Vec::new();
        if dsp_src.is_dir() {
            has_dsp = true;
            let dsp_dst = staged.join("dsp-assets");
            copy_dir_recursive(&dsp_src, &dsp_dst)?;
            let cat = load_or_empty_dsp_catalog(&canonical_src)?;
            export_assets.extend(cat.assets);
        }

        // Prepare `local/` configuration directory (`settings.json` + `profile.tedsp` + optional legacy IR).
        let local_dir = staged.join("local");
        fs::create_dir_all(&local_dir)?;
        let settings_store = SettingsStore::load_or_default(
            canonical_src.join("settings.json"),
            canonical_src.join("music-cache"),
        )?;
        let settings = settings_store.snapshot();
        fs::write(
            local_dir.join("settings.json"),
            serde_json::to_vec_pretty(&settings)?,
        )?;

        // Check external convolver IR path authorization against `dsp-assets` and `--asset-root`.
        let mut legacy_impulse_rel: Option<String> = None;
        let ir_path_str = settings.audio_processing.convolver_ir_path.trim();
        if !ir_path_str.is_empty() {
            let ir_path = PathBuf::from(ir_path_str);
            if ir_path.is_file() {
                let canon_ir = fs::canonicalize(&ir_path)?;
                let inside_dsp_assets = dsp_src.is_dir()
                    && fs::canonicalize(&dsp_src)
                        .is_ok_and(|d| canon_ir.starts_with(&d));
                let inside_grant = canonical_asset_roots
                    .iter()
                    .any(|r| canon_ir.starts_with(r));
                if !inside_dsp_assets && !inside_grant {
                    return Err(ServerError::InvalidArgument(format!(
                        "external impulse response `{}` is not authorized; pass --asset-root",
                        ir_path.display()
                    )));
                }
                let ext = canon_ir
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("wav");
                let rel = format!("local/legacy.{ext}");
                fs::copy(&canon_ir, staged.join(&rel))?;
                let bytes = fs::read(&canon_ir)?;
                let sha = twilight_plugins::hex_sha256(&bytes);
                export_assets.push(DspAssetRecord {
                    id: format!("impulseResponse:{sha}"),
                    kind: "impulseResponse".into(),
                    name: canon_ir
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    file_name: format!("legacy.{ext}"),
                    path: staged.join(&rel),
                    byte_size: bytes.len() as u64,
                    sha256: sha,
                    created_at: now_rfc3339_utc(),
                });
                legacy_impulse_rel = Some(rel);
                has_dsp = true;
            }
        }

        // Emit real Stored-ZIP `local/profile.tedsp`.
        let tedsp_bytes = build_tedsp_archive_bytes(
            "local",
            &settings.dsp_scenes,
            settings.dsp_pinned_scene_id.clone(),
            &export_assets,
        )?;
        fs::write(local_dir.join("profile.tedsp"), tedsp_bytes)?;

        // Export `personal.json` from SQLite (`music-library.sqlite` or `twilight.sqlite`) + JSON stores.
        let sqlite_src = [
            canonical_src.join("music-library.sqlite"),
            canonical_src.join("twilight.sqlite"),
        ]
        .into_iter()
        .find(|p| p.is_file());
        let personal_json = build_personal_backup_from_source(&canonical_src, sqlite_src.as_deref(), &settings)?;
        fs::write(
            staged.join("personal.json"),
            serde_json::to_vec_pretty(&personal_json)?,
        )?;

        // Export `zones/` & `groups/` snapshots (`zones-sessions.json`, `audio-sync-groups.json`, contexts).
        fs::create_dir_all(staged.join("zones"))?;
        fs::create_dir_all(staged.join("groups"))?;
        let mut exported_zones = Vec::new();
        let mut exported_groups = Vec::new();
        let zones_file = canonical_src.join("zones-sessions.json");
        if zones_file.is_file() {
            fs::copy(&zones_file, staged.join("zones-sessions.json"))?;
            if let Ok(raw) = fs::read_to_string(&zones_file)
                && let Ok(val) = serde_json::from_str::<Value>(&raw)
                && let Some(arr) = val.get("zones").and_then(Value::as_array)
            {
                for z in arr {
                    if let Some(zid) = z.get("id").and_then(Value::as_str) {
                        let z_dir = staged.join("zones").join(zid);
                        fs::create_dir_all(&z_dir)?;
                        let ctx_rel = format!("zones/{zid}/context.json");
                        fs::write(
                            staged.join(&ctx_rel),
                            serde_json::to_vec_pretty(&json!({
                                "zoneId": zid,
                                "name": z.get("name"),
                                "queue": z.get("queue"),
                                "queueIndex": z.get("queueIndex"),
                                "positionSecs": z.get("positionSecs"),
                                "dsp": z.get("dsp"),
                            }))?,
                        )?;
                        exported_zones.push(json!({
                            "id": zid,
                            "name": z.get("name").and_then(Value::as_str).unwrap_or(zid),
                            "context": ctx_rel,
                        }));
                    }
                }
            }
        }
        let groups_file = canonical_src.join("audio-sync-groups.json");
        if groups_file.is_file() {
            fs::copy(&groups_file, staged.join("audio-sync-groups.json"))?;
            if let Ok(raw) = fs::read_to_string(&groups_file)
                && let Ok(val) = serde_json::from_str::<Value>(&raw)
                && let Some(arr) = val.get("groups").and_then(Value::as_array)
            {
                for g in arr {
                    if let Some(gid) = g.get("id").and_then(Value::as_str) {
                        let g_dir = staged.join("groups").join(gid);
                        fs::create_dir_all(&g_dir)?;
                        let ctx_rel = format!("groups/{gid}/context.json");
                        fs::write(staged.join(&ctx_rel), serde_json::to_vec_pretty(g)?)?;
                        exported_groups.push(json!({
                            "id": gid,
                            "name": g.get("name").and_then(Value::as_str).unwrap_or(gid),
                            "members": g.get("members").cloned().unwrap_or_else(|| json!([])),
                            "context": ctx_rel,
                        }));
                    }
                }
            }
        }
        if canonical_src.join("playback-session.json").is_file() {
            fs::copy(
                canonical_src.join("playback-session.json"),
                local_dir.join("context.json"),
            )?;
        }

        let bundle = DesktopMigrationBundle {
            format: "twilight-server-migration".into(),
            version: 1,
            created_at: now_rfc3339_utc(),
            personal: Some("personal.json".into()),
            primary: BundleConfigFiles {
                settings: Some("local/settings.json".into()),
                dsp: Some("local/profile.tedsp".into()),
                impulse: legacy_impulse_rel,
                order: None,
                context: local_dir
                    .join("context.json")
                    .is_file()
                    .then(|| "local/context.json".into()),
            },
            zones: exported_zones,
            groups: exported_groups,
            stores: copied_stores,
            library_roots: canonical_asset_roots.clone(),
            has_dsp_assets: has_dsp,
        };
        fs::write(
            staged.join("migration.json"),
            serde_json::to_vec_pretty(&bundle)?,
        )?;
        if canonical_src.join("dsp-vst3").is_dir() {
            copy_dir_recursive(&canonical_src.join("dsp-vst3"), &staged.join("dsp-vst3"))?;
        }
        crate::upgrade::rebase_upgraded_settings_at(&canonical_src, &target, staged)?;
        manifest_out = Some(bundle);
        Ok(())
    })?;

    manifest_out.ok_or_else(|| ServerError::Runtime("missing migration bundle manifest".into()))
}

fn build_personal_backup_from_source(
    source_dir: &Path,
    sqlite_path: Option<&Path>,
    _settings: &AppSettings,
) -> ServerResult<Value> {
    let temp = tempfile::tempdir()?;
    for name in EXPORTABLE_STORES.iter().chain(["statistics.json", "versions.json"].iter()) {
        let src = source_dir.join(name);
        if src.is_file() {
            fs::copy(&src, temp.path().join(name))?;
        }
    }

    let db_path = temp.path().join("music-library.sqlite");
    let db = if let Some(path) = sqlite_path {
        let source_version = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?
            .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))?;
        if source_version <= 22 {
            fs::copy(path, &db_path)?;
            TwilightDb::open(&db_path)?
        } else {
            let native = TwilightDb::open(&db_path)?;
            twilight_db::legacy_sync::sync_from_legacy_userdata(&native, Some(source_dir))?;
            native
        }
    } else {
        TwilightDb::open(&db_path)?
    };

    let service = twilight_core::personal_backup::Service::new(temp.path(), db);
    let domains = twilight_db::personal_backup::DOMAINS.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
    let out = temp.path().join("personal.json");
    service.export(&out, &domains).map_err(|e| {
        ServerError::InvalidArgument(format!("source personal backup export failed: {e}"))
    })?;
    let bytes = fs::read(&out)?;
    if bytes.len() > twilight_db::personal_backup::LIMIT {
        return Err(ServerError::InvalidArgument("personal backup exceeds the supported 180 MiB format limit".into()));
    }
    Ok(serde_json::from_slice(&bytes)?)
}

fn extract_backup_tracks(data: &Value) -> Vec<Value> {
    data.pointer("/library/tracks")
        .or_else(|| data.get("tracks"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn extract_backup_playlists(data: &Value) -> Vec<Value> {
    data.get("playlists")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn extract_backup_ratings(data: &Value) -> Vec<(String, Option<i64>)> {
    let mut out = Vec::new();
    if let Some(obj) = data.get("ratings").and_then(Value::as_object) {
        for (k, v) in obj {
            let tk = normalize_target_key(k);
            let steps = v.as_i64().or_else(|| v.get("steps").and_then(Value::as_i64));
            out.push((tk, steps));
        }
    } else if let Some(arr) = data
        .get("ratings")
        .or_else(|| data.pointer("/music/records/ratings"))
        .or_else(|| data.pointer("/music/ratings"))
        .and_then(Value::as_array)
    {
        for item in arr {
            if let Some(tk) = item
                .get("targetKey")
                .or_else(|| item.get("target_key"))
                .or_else(|| item.get("targetId"))
                .or_else(|| item.get("trackId"))
                .and_then(Value::as_str)
            {
                let steps = item.get("steps").or_else(|| item.get("rating")).and_then(Value::as_i64);
                out.push((normalize_target_key(tk), steps));
            }
        }
    }
    out
}

fn extract_backup_preferences(data: &Value) -> Vec<(String, PreferenceState)> {
    let mut out = Vec::new();
    if let Some(obj) = data.get("preferences").and_then(Value::as_object) {
        for (k, v) in obj {
            let state_str = v
                .as_str()
                .or_else(|| v.get("state").and_then(Value::as_str))
                .unwrap_or("none");
            out.push((normalize_target_key(k), PreferenceState::parse(state_str)));
        }
    } else if let Some(arr) = data
        .get("preferences")
        .or_else(|| data.pointer("/music/records/preferences"))
        .or_else(|| data.pointer("/music/preferences"))
        .and_then(Value::as_array)
    {
        for item in arr {
            if let Some(tk) = item
                .get("targetKey")
                .or_else(|| item.get("target_key"))
                .or_else(|| item.get("targetId"))
                .or_else(|| item.get("trackId"))
                .and_then(Value::as_str)
            {
                let st = item.get("state").and_then(Value::as_str).unwrap_or("none");
                out.push((normalize_target_key(tk), PreferenceState::parse(st)));
            }
        }
    }
    out
}

fn extract_backup_tags(data: &Value) -> Vec<(String, Option<String>, Vec<String>)> {
    let mut out = Vec::new();
    let mut tag_names: HashMap<String, (String, Option<String>)> = HashMap::new();
    if let Some(arr) = data
        .get("tags")
        .or_else(|| data.pointer("/music/records/tags"))
        .or_else(|| data.pointer("/music/tags/items"))
        .or_else(|| data.pointer("/music/tags"))
        .and_then(Value::as_array)
    {
        for item in arr {
            let Some(name) = item
                .get("name")
                .or_else(|| item.get("displayName"))
                .or_else(|| item.get("display_name"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let color = item.get("color").and_then(Value::as_str).map(str::to_string);
            let targets: Vec<String> = item
                .get("targets")
                .or_else(|| item.get("trackIds"))
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(normalize_target_key)
                        .collect()
                })
                .unwrap_or_default();
            if let Some(id) = item.get("id").and_then(Value::as_str) {
                tag_names.insert(id.to_string(), (name.to_string(), color.clone()));
            }
            out.push((name.to_string(), color, targets));
        }
    }
    if let Some(assigns) = data
        .pointer("/music/records/tagAssignments")
        .or_else(|| data.pointer("/music/tags/assignments"))
        .and_then(Value::as_array)
    {
        for a in assigns {
            if let (Some(tid), Some(tk)) = (
                a.get("tagId").or_else(|| a.get("tag_id")).and_then(Value::as_str),
                a.get("targetKey")
                    .or_else(|| a.get("target_key"))
                    .or_else(|| a.get("targetId"))
                    .and_then(Value::as_str),
            ) && let Some((name, color)) = tag_names.get(tid)
            {
                out.push((name.clone(), color.clone(), vec![normalize_target_key(tk)]));
            }
        }
    }
    out
}

fn normalize_target_key(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('[') && trimmed.ends_with(']') {
        trimmed.to_string()
    } else {
        build_target_key("entity", "track", trimmed)
    }
}

fn apply_path_mappings(raw: &str, mappings: &[PathMapping]) -> String {
    if mappings.is_empty() || raw.is_empty() {
        return raw.to_string();
    }
    let prefix = raw.strip_prefix("local:").map(|_| "local:").unwrap_or("");
    let normalized = raw
        .strip_prefix(prefix)
        .unwrap_or(raw)
        .replace('\\', "/");
    let mut sorted = mappings.to_vec();
    sorted.sort_by(|a, b| b.from.len().cmp(&a.from.len()));
    for m in sorted {
        let from = m.from.replace('\\', "/").trim_end_matches('/').to_string();
        let to = m.to.replace('\\', "/").trim_end_matches('/').to_string();
        if from.is_empty() {
            continue;
        }
        let windows_path = from.as_bytes().get(1) == Some(&b':') || from.starts_with("//");
        let (path_key, from_key) = if windows_path {
            (normalized.to_ascii_lowercase(), from.to_ascii_lowercase())
        } else {
            (normalized.clone(), from.clone())
        };
        if path_key == from_key || path_key.starts_with(&format!("{from_key}/")) {
            return format!("{prefix}{to}{}", &normalized[from.len()..]);
        }
    }
    raw.to_string()
}

fn remap_personal_paths(value: &mut Value, mappings: &[PathMapping], field: &str) {
    const PATH_FIELDS: &[&str] = &[
        "filePath", "dir", "cueSheetPath", "folders", "trackKey", "sources",
        "preferredSource", "path", "modulePath", "impulseResponsePath",
        "convolverIrPath", "vst3StatePath", "vst3ModulePath",
    ];
    match value {
        Value::String(text) if PATH_FIELDS.contains(&field) => {
            *text = apply_path_mappings(text, mappings);
        }
        Value::Array(items) => {
            for item in items {
                remap_personal_paths(item, mappings, field);
            }
        }
        Value::Object(fields) => {
            for (key, child) in fields {
                remap_personal_paths(child, mappings, key);
            }
        }
        _ => {}
    }
}

fn path_is_within(path: &Path, roots: &[PathBuf]) -> bool {
    let normalize = |p: &Path| {
        fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
    };
    let candidate = normalize(path);
    roots.iter().map(|root| normalize(root)).any(|root| {
        candidate == root || candidate.starts_with(root.join(Path::new("")))
    })
}

fn validate_mapped_library_folders(
    data: &Value,
    mappings: &[PathMapping],
    authorized: &[PathBuf],
) -> ServerResult<()> {
    let Some(folders) = data.pointer("/library/folders").and_then(Value::as_array) else {
        return Ok(());
    };
    if authorized.is_empty() {
        if mappings.is_empty() {
            return Ok(());
        }
        return Err(ServerError::InvalidArgument(
            "personal backup contains library folders but no --library authorization was provided".into(),
        ));
    }
    for folder in folders.iter().filter_map(Value::as_str) {
        let mapped = PathBuf::from(apply_path_mappings(folder, mappings));
        if !path_is_within(&mapped, authorized) {
            return Err(ServerError::Forbidden(format!(
                "mapped library folder is outside the authorized --library roots: {}",
                mapped.display()
            )));
        }
    }
    Ok(())
}

fn merge_settings_value(dest_dir: &Path, incoming: &Value) -> ServerResult<()> {
    let store = SettingsStore::load_or_default(
        dest_dir.join("settings.json"),
        dest_dir.join("music-cache"),
    )?;
    let mut merged = serde_json::to_value(store.snapshot())?
        .as_object()
        .cloned()
        .unwrap_or_default();
    if let Some(obj) = incoming.as_object() {
        for (k, v) in obj {
            merged.insert(k.clone(), v.clone());
        }
    }
    let parsed: AppSettings = serde_json::from_value(Value::Object(merged)).unwrap_or_default();
    store.update(|s| *s = parsed)?;
    Ok(())
}

fn load_or_empty_dsp_catalog(root: &Path) -> ServerResult<DspAssetCatalog> {
    let legacy = root.join("dsp-assets/catalog.json");
    let mut catalog: DspAssetCatalog = if legacy.exists() { serde_json::from_slice(&fs::read(legacy)?)? }
        else { DspAssetCatalog::default() };
    let canonical = root.join("dsp-assets/assets.json");
    if canonical.exists() {
        let value: Value = serde_json::from_slice(&fs::read(canonical)?)?;
        let assets: Vec<tae::DspAssetRecord> = serde_json::from_value(value["assets"].clone())?;
        catalog.assets = assets.into_iter().map(crate::dsp::server_asset).collect();
    }
    Ok(catalog)
}

fn save_dsp_catalog(root: &Path, cat: &DspAssetCatalog) -> ServerResult<()> {
    let dir = root.join("dsp-assets");
    let records = cat.assets.iter().cloned().map(crate::dsp::core_asset).collect::<ServerResult<Vec<_>>>()?;
    tae::DspAssetLibrary::load(&dir)?.adopt(records)?;
    fs::create_dir_all(&dir)?;
    let path = dir.join("catalog.json");
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(cat)?)?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

fn safe_bundle_path(bundle_root: &Path, rel: &str) -> ServerResult<PathBuf> {
    if !crate::dsp::is_safe_archive_entry_path(rel) {
        return Err(ServerError::InvalidArgument(format!(
            "migration bundle path escapes root: {rel}"
        )));
    }
    Ok(bundle_root.join(rel))
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> ServerResult<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let meta = fs::symlink_metadata(entry.path())?;
        if meta.file_type().is_symlink() {
            return Err(ServerError::InvalidArgument(format!(
                "migration source must not contain symlinks: {}",
                entry.path().display()
            )));
        }
        let target = dst.join(entry.file_name());
        if meta.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else if meta.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}
