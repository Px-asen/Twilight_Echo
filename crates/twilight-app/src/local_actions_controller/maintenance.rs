use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::Event;
use crate::app_controller::*;
use twilight_core::CoreError;
use twilight_core::external_import::ExternalImports;
use twilight_core::maintenance::{
    AutoEnrichmentStatus, BatchTagWriteReceipt, DuplicateScanReport, LibraryHealthReport,
    LibraryInboxSnapshot, LoudnessItemReport, LoudnessItemStatus, LoudnessPlan, LoudnessScanMode,
    LoudnessScanProgress, LoudnessScanSummary, PlaylistRepairPlan, RepairMatchReason,
    RepairablePlaylistSummary, StopEnrichmentReport, batch_write_tags_with_resync,
    build_inbox_snapshot, clear_ignored_inbox, clear_loudness_cache, clear_tag_write_journal,
    commit_playlist_repair_plan, duplicate_group_inbox_fingerprint,
    duplicate_group_inbox_issue_key, exclude_duplicate_track, inspect_tag_write_journal,
    list_repairable_playlists, prepare_loudness_plan, preview_playlist_repair_folder,
    repair_health_missing_files, run_loudness_scan, scan_duplicates, scan_library_health,
    set_inbox_decision, undo_last_tag_write_batch,
};
use twilight_core::twilight_db::identity::normalize_portable_library_path;
use twilight_core::twilight_db::inbox_store::{
    self, IdentityInboxItem, IdentityInboxPage, IdentityInboxQuery, InboxKind, InboxStatus,
};
use twilight_core::twilight_db::library::{get_track_by_id, list_tracks_for_batch_tags};
use twilight_core::twilight_db::playlist_shelf::aggregate_source_summary;
use twilight_core::twilight_db::queue::QueueInsertItem;
use twilight_core::twilight_media::duplicates::{
    DuplicateConfidence, DuplicateDetectionOptions, DuplicateEvidenceKind,
};
use twilight_core::twilight_media::playlists::{
    PlaylistExportFormat, manual_playlist_document_filename, sanitize_playlist_filename,
};
use twilight_core::twilight_media::tag_writer::{
    TagFieldUpdate, TagOperationResult, TagOperationStatus, TagWriteInput, TagWriteItem,
    TagWriteJournalSummary,
};
use twilight_pages::dialogs::maintenance::{
    MaintenanceDialogAction, MaintenanceDialogModel, inbox_section_to_maintenance_tool,
};
use twilight_pages::local_pages::LocalPagesViewModel;
use twilight_pages::local_pages::maintenance::{
    IDENTITY_INBOX_PAGE_SIZE, IdentityInboxRowModel, MaintenanceAction, MaintenanceDuplicateGroup,
    MaintenanceDuplicateMember, MaintenanceHealthRow, MaintenanceInboxRow, MaintenanceLoudnessRow,
    MaintenanceModel, MaintenanceTagResultRow, MaintenanceTagTrackRow, MaintenanceTool,
    PlaylistRepairPreviewModel, PlaylistRepairRelocationRow, RepairablePlaylistItem,
};

#[derive(Debug, Clone)]
pub enum InboxMutationOutcome {
    Updated {
        snapshot: LibraryInboxSnapshot,
        notice: String,
    },
    StaleRevision,
}

/// Async/background domain events owned by M1c Maintenance (`Inbox`, `Health`, `Loudness`,
/// `Duplicates`, `TagWriter`, `PlaylistRepair`, `IdentityInbox`, `AutoEnrichment`).
#[derive(Debug, Clone)]
pub enum MaintenanceEvent {
    Files(super::inbox_files_controller::Event),
    InboxLoaded {
        seq: u64,
        result: Result<LibraryInboxSnapshot, String>,
    },
    InboxMutated(Result<InboxMutationOutcome, String>),
    HealthScanned {
        seq: u64,
        result: Result<LibraryHealthReport, String>,
    },
    HealthRepaired(Result<usize, String>),
    LoudnessPlanReady(u64,Result<LoudnessPlan, String>),
    LoudnessProgress(LoudnessScanProgress),
    LoudnessFinished(Result<LoudnessScanSummary, String>),
    LoudnessCacheCleared(Result<usize, String>),
    DuplicatesScanned {
        seq: u64,
        result: Result<(DuplicateScanReport, HashMap<String, String>), String>,
    },
    DuplicateExcluded(Result<String, String>),
    DuplicateGroupIgnored(Result<(String, i64), String>),
    BatchTagTracksLoaded(Result<(Vec<MaintenanceTagTrackRow>, Option<TagWriteJournalSummary>), String>),
    BatchTagWriteFinished(Result<BatchTagWriteReceipt, String>),
    TagJournalInspected(Result<Option<TagWriteJournalSummary>, String>),
    TagBatchUndone(Result<(Vec<TagOperationResult>, Option<TagWriteJournalSummary>), String>),
    TagJournalCleared(Result<(), String>),
    RepairablePlaylistsLoaded(Result<Vec<RepairablePlaylistSummary>, String>),
    RepairFolderPicked {
        playlist_id: String,
        folder: PathBuf,
    },
    RepairFolderPickerFinished(Result<(), String>),
    RepairPreviewReady(Result<PlaylistRepairPlan, String>),
    RepairCommitted(Result<(usize, usize, usize), String>),
    PlaylistActionFinished {
        refresh: bool,
        result: Result<String, String>,
    },
    ManualPlaylistExportFinished {
        playlist_id: String,
        result: Result<Option<String>, String>,
    },
    IdentityInboxLoaded {
        seq: u64,
        result: Result<IdentityInboxPage, String>,
    },
    EnrichmentStopped(Result<StopEnrichmentReport, String>),
    AutoEnrichmentUpdated(Result<AutoEnrichmentStatus, String>),
}

/// Controller-local state owned by M1c Maintenance (loudness cancel tokens, repair plans,
/// inbox optimistic revision guards, and async request generation counters).
#[derive(Default)]
pub(super) struct MaintenanceState {
    pub(super) files: super::inbox_files_controller::State,
    pub(super) file_tags: super::file_tags_controller::State,
    loudness_files: Option<Vec<String>>,
    loudness_preview_version: u64,
    manual_export_pending: bool,
    #[cfg(feature="visual-tests")]
    manual_export_probe_choice: Option<Option<PathBuf>>,
    #[cfg(feature="visual-tests")]
    capture_release: Option<std::sync::mpsc::Receiver<()>>,
    pub(super) loudness_cancel: Option<Arc<AtomicBool>>,
    pub(super) pending_repair_plan: Option<PlaylistRepairPlan>,
    pub(super) inbox_revision: i64,
    pub(super) inbox_revision_loaded: bool,
    pub(super) inbox_seq: u64,
    pub(super) health_seq: u64,
    pub(super) dup_seq: u64,
    pub(super) identity_seq: u64,
    pub(super) loudness_started_at: Option<std::time::Instant>,
}

// =========================================================================
// Pure Projection, Sanitization, Sync & Recent-Playback Helpers
// =========================================================================

fn finite_opt(val: Option<f64>) -> Option<f64> {
    val.filter(|v| v.is_finite())
}

fn inbox_kind_str(kind: InboxKind) -> &'static str {
    match kind {
        InboxKind::Cover => "cover",
        InboxKind::Tags => "tags",
        InboxKind::Enrichment => "enrichment",
        InboxKind::Duplicate => "duplicate",
    }
}

fn inbox_status_str(status: InboxStatus) -> &'static str {
    match status {
        InboxStatus::Pending => "pending",
        InboxStatus::Ignored => "ignored",
        InboxStatus::Done => "done",
    }
}

fn duplicate_kind_key(kind: DuplicateEvidenceKind) -> &'static str {
    match kind {
        DuplicateEvidenceKind::Path => "path",
        DuplicateEvidenceKind::ContentHash => "contentHash",
        DuplicateEvidenceKind::AudioFingerprint => "audioFingerprint",
        DuplicateEvidenceKind::MetadataCandidate => "metadataCandidate",
        DuplicateEvidenceKind::LogicalTrack => "logicalTrack",
    }
}

fn duplicate_kind_label(kind: DuplicateEvidenceKind) -> &'static str {
    match kind {
        DuplicateEvidenceKind::Path => "路径重复",
        DuplicateEvidenceKind::ContentHash => "文件内容完全相同",
        DuplicateEvidenceKind::AudioFingerprint => "声学指纹高度一致",
        DuplicateEvidenceKind::MetadataCandidate => "技术规格疑似重复",
        DuplicateEvidenceKind::LogicalTrack => "逻辑曲目疑似重复",
    }
}

fn duplicate_confidence_label(conf: DuplicateConfidence) -> &'static str {
    match conf {
        DuplicateConfidence::Exact => "确认为重复",
        DuplicateConfidence::Probable => "高度疑似",
        DuplicateConfidence::Possible => "可能重复",
    }
}

fn loudness_status_str(status: LoudnessItemStatus) -> &'static str {
    match status {
        LoudnessItemStatus::Measured => "measured",
        LoudnessItemStatus::Cached => "cached",
        LoudnessItemStatus::Skipped => "skipped",
        LoudnessItemStatus::Failed => "failed",
    }
}

fn tag_status_str(status: TagOperationStatus) -> &'static str {
    match status {
        TagOperationStatus::Success => "success",
        TagOperationStatus::NotAttempted => "notAttempted",
        TagOperationStatus::Failed => "failed",
        TagOperationStatus::RolledBack => "rolledBack",
    }
}

fn repair_match_reason_label(reason: RepairMatchReason) -> &'static str {
    match reason {
        RepairMatchReason::ExactFilename => "文件名精确匹配",
        RepairMatchReason::TitleArtistDuration => "标题 + 歌手 + 时长匹配",
        RepairMatchReason::FileStemDuration => "文件名主干 + 时长匹配",
        RepairMatchReason::FuzzyMetadata => "元数据模糊匹配",
    }
}

fn project_inbox_rows(snap: &LibraryInboxSnapshot) -> Vec<MaintenanceInboxRow> {
    snap.items
        .iter()
        .map(|item| MaintenanceInboxRow {
            issue_key: item.issue_key.clone(),
            kind: inbox_kind_str(item.kind).to_string(),
            fingerprint: item.fingerprint.clone(),
            status: inbox_status_str(item.status).to_string(),
            title: item.title.clone(),
            subtitle: item.subtitle.clone(),
            entity_id: item.entity_id.clone(),
            detail: item.detail.clone(),
        })
        .collect()
}

fn project_health_rows(report: &LibraryHealthReport) -> Vec<MaintenanceHealthRow> {
    report
        .findings
        .iter()
        .map(|f| MaintenanceHealthRow {
            id: f.id.clone(),
            category: f.category.as_str().to_string(),
            state: f.state.as_str().to_string(),
            entity_id: f.entity_id.clone(),
            title: f.title.clone(),
            subtitle: f.subtitle.clone(),
            detail: f.detail.clone(),
            file_path: f.file_path.clone(),
        })
        .collect()
}

fn project_loudness_row(item: &LoudnessItemReport) -> MaintenanceLoudnessRow {
    MaintenanceLoudnessRow {
        track_id: item.track_id.clone(),
        title: item.title.clone(),
        artist: item.artist.clone(),
        album: item.album.clone(),
        status: loudness_status_str(item.status).to_string(),
        integrated_lufs: finite_opt(item.integrated_lufs),
        true_peak_dbtp: finite_opt(item.true_peak_dbtp),
        replaygain_track_db: finite_opt(item.replaygain_track_db),
        replaygain_album_db: finite_opt(item.replaygain_album_db),
        reason: item.reason.clone(),
    }
}

fn project_duplicate_groups(
    report: &DuplicateScanReport,
    ignored_fingerprints: &HashMap<String, String>,
) -> Vec<MaintenanceDuplicateGroup> {
    report
        .result
        .groups
        .iter()
        .filter_map(|g| {
            let kind_key = duplicate_kind_key(g.kind);
            let group_id = duplicate_group_inbox_issue_key(&format!("{kind_key}:{}", g.key));
            let fingerprint = duplicate_group_inbox_fingerprint(g);
            if ignored_fingerprints
                .get(&group_id)
                .is_some_and(|stored_fp| stored_fp == &fingerprint)
            {
                return None;
            }
            let items = g
                .items
                .iter()
                .map(|item| MaintenanceDuplicateMember {
                    track_id: item.id.clone(),
                    file_path: item.file_path.clone(),
                    title: item.title.clone(),
                    artist: item.artist.clone(),
                    album: item.album.clone(),
                    format: item.format.clone().unwrap_or_default(),
                    size_bytes: item.size,
                    duration_sec: if item.duration.is_finite() && item.duration >= 0.0 {
                        item.duration
                    } else {
                        0.0
                    },
                })
                .collect();
            Some(MaintenanceDuplicateGroup {
                group_id,
                kind: kind_key.to_string(),
                confidence: duplicate_confidence_label(g.confidence).to_string(),
                label: duplicate_kind_label(g.kind).to_string(),
                fingerprint,
                items,
            })
        })
        .collect()
}

fn normalize_tag_write_path_key(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    normalize_portable_library_path(trimmed).to_ascii_lowercase()
}

fn load_batch_tag_track_rows(
    db: &twilight_core::twilight_db::TwilightDb,
    preselected_ids: &[String],
    limit: usize,
) -> twilight_core::twilight_db::DbResult<Vec<MaintenanceTagTrackRow>> {
    let base_rows = list_tracks_for_batch_tags(db, None, limit)?;
    let base_ids: HashSet<&str> = base_rows.iter().map(|r| r.id.as_str()).collect();
    let missing_ids: Vec<String> = preselected_ids
        .iter()
        .filter(|id| !id.trim().is_empty() && !base_ids.contains(id.as_str()))
        .cloned()
        .collect();
    let extra_rows = if missing_ids.is_empty() {
        Vec::new()
    } else {
        list_tracks_for_batch_tags(db, Some(&missing_ids), missing_ids.len())?
    };

    // Prepend out-of-window preselected rows so track #201+ selections are preserved and visible.
    let mut combined = Vec::with_capacity(extra_rows.len() + base_rows.len());
    let mut seen_ids = HashSet::with_capacity(extra_rows.len() + base_rows.len());
    for row in extra_rows.into_iter().chain(base_rows) {
        if seen_ids.insert(row.id.clone()) {
            combined.push(row);
        }
    }

    // Exclude CUE sub-tracks (`cue_start_sec IS NOT NULL`) since they share one backing image.
    let cue_ids: HashSet<String> = if combined.is_empty() {
        HashSet::new()
    } else {
        let candidate_ids: Vec<&str> = combined.iter().map(|r| r.id.as_str()).collect();
        let ids_json = serde_json::to_string(&candidate_ids)?;
        db.read(|conn| {
            let mut stmt = conn.prepare_cached(
                "SELECT id FROM tracks
                 WHERE id IN (SELECT value FROM json_each(?1))
                   AND cue_start_sec IS NOT NULL",
            )?;
            let rows = stmt
                .query_map([ids_json.as_str()], |r| r.get::<_, String>(0))?
                .collect::<Result<HashSet<_>, _>>()?;
            Ok(rows)
        })?
    };

    // Deduplicate by normalized lowercase physical `file_path`.
    let mut seen_paths = HashSet::with_capacity(combined.len());
    let tracks = combined
        .into_iter()
        .filter(|tr| !cue_ids.contains(&tr.id))
        .filter(|tr| {
            let norm = normalize_tag_write_path_key(&tr.file_path);
            !norm.is_empty() && seen_paths.insert(norm)
        })
        .map(|tr| MaintenanceTagTrackRow {
            track_id: tr.id,
            file_path: tr.file_path,
            title: tr.title,
            artist: tr.artist,
            album: tr.album,
            album_artist: tr.album_artist,
            genre: tr.genre,
            year: tr.year.map(|y| y.to_string()).unwrap_or_default(),
            comment: String::new(),
        })
        .collect();
    Ok(tracks)
}

fn dedup_batch_tag_write_items(
    tracks: &[MaintenanceTagTrackRow],
    selected_ids: &[String],
    input: &TagWriteInput,
) -> Vec<TagWriteItem> {
    let selected_set: HashSet<&str> = selected_ids.iter().map(String::as_str).collect();
    let mut seen_paths = HashSet::with_capacity(selected_set.len());
    tracks
        .iter()
        .filter(|t| selected_set.contains(t.track_id.as_str()))
        .filter(|t| {
            let norm = normalize_tag_write_path_key(&t.file_path);
            !norm.is_empty() && seen_paths.insert(norm)
        })
        .map(|t| TagWriteItem {
            file_path: PathBuf::from(&t.file_path),
            tags: input.clone(),
        })
        .collect()
}

fn project_tag_results(results: &[TagOperationResult]) -> Vec<MaintenanceTagResultRow> {
    results
        .iter()
        .map(|r| MaintenanceTagResultRow {
            file_path: r.file_path.to_string_lossy().into_owned(),
            status: tag_status_str(r.status).to_string(),
            message: r.message.clone().unwrap_or_else(|| match r.status {
                TagOperationStatus::Success => "写入成功".to_string(),
                TagOperationStatus::NotAttempted => "未执行".to_string(),
                TagOperationStatus::RolledBack => "已回滚恢复".to_string(),
                TagOperationStatus::Failed => "写入失败".to_string(),
            }),
        })
        .collect()
}

fn apply_journal_summary(m: &mut MaintenanceModel, journal: Option<TagWriteJournalSummary>) {
    match journal {
        Some(j) => {
            m.tag_journal_available = j.backup_available && j.entry_count > 0;
            m.tag_journal_entry_count = j.entry_count;
            m.tag_journal_interrupted = j.interrupted;
            m.tag_journal_paths = j
                .written_paths
                .into_iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
        }
        None => {
            m.tag_journal_available = false;
            m.tag_journal_entry_count = 0;
            m.tag_journal_interrupted = false;
            m.tag_journal_paths.clear();
        }
    }
}

fn project_repairable_playlist(s: RepairablePlaylistSummary) -> RepairablePlaylistItem {
    RepairablePlaylistItem {
        id: s.id,
        name: s.name,
        kind: s.kind,
        revision: s.revision,
        missing_count: s.missing_count,
    }
}

fn project_repair_preview(plan: &PlaylistRepairPlan) -> PlaylistRepairPreviewModel {
    let relocations = plan
        .relocations
        .iter()
        .map(|r| PlaylistRepairRelocationRow {
            entry_id: r.entry_id.clone(),
            old_track_id: r.old_track_id.clone(),
            from_path: r.from_path.clone(),
            to_path: r.to_path.clone(),
            title: r.title.clone(),
            artist: r.artist.clone(),
            match_reason: repair_match_reason_label(r.match_reason).to_string(),
        })
        .collect();
    let format_issue = |title: &str, artist: &str, path: &str| {
        if !title.trim().is_empty() && !artist.trim().is_empty() {
            format!("{title} — {artist}")
        } else if !title.trim().is_empty() {
            title.to_string()
        } else {
            path.to_string()
        }
    };
    let ambiguous_items = plan
        .ambiguous
        .iter()
        .map(|i| format_issue(&i.title, &i.artist, &i.from_path))
        .collect();
    let unresolved_items = plan
        .unresolved
        .iter()
        .map(|i| format_issue(&i.title, &i.artist, &i.from_path))
        .collect();
    PlaylistRepairPreviewModel {
        playlist_id: plan.playlist_id.clone(),
        playlist_name: plan.playlist_name.clone(),
        playlist_kind: plan.playlist_kind.clone(),
        folder_path: plan.folder_path.clone(),
        scanned_files: plan.scanned_files,
        missing_count: plan.missing_count,
        relocations,
        ambiguous_count: plan.ambiguous.len(),
        unresolved_count: plan.unresolved.len(),
        ambiguous_items,
        unresolved_items,
    }
}

fn project_identity_row(item: IdentityInboxItem) -> IdentityInboxRowModel {
    IdentityInboxRowModel {
        entity_id: item.entity_id,
        kind: item.kind,
        name: item.name,
        subtitle: item.subtitle,
        link_state: item.link_state,
        candidate_count: item.candidate_count,
        sample_provider: item
            .sample
            .as_ref()
            .map(|s| s.provider.clone())
            .unwrap_or_default(),
        sample_title: item
            .sample
            .as_ref()
            .map(|s| s.title.clone())
            .unwrap_or_default(),
        sample_album: item
            .sample
            .as_ref()
            .map(|s| s.album.clone())
            .unwrap_or_default(),
    }
}

/// Keeps `MaintenanceDialogModel` synchronized with workspace `MaintenanceModel` without
/// disturbing the dialog's active tab (`active_section`).
pub(crate) fn sync_dialog_from_workspace(src: &MaintenanceModel, dst: &mut MaintenanceDialogModel) {
    dst.inbox_pending_count = src.inbox_pending_count;
    dst.inbox_kind_filter = src.inbox_tab.clone();
    dst.inbox_status_filter = src.inbox_status_filter.clone();
    dst.inbox_revision = src.inbox_revision;
    dst.inbox_ignored_count = src.inbox_ignored_count;
    dst.inbox_done_count = src.inbox_done_count;
    dst.inbox_loading = src.inbox_loading;
    dst.inbox_items = src.inbox_items.clone();

    dst.health_issue_count = src.health_issue_count;
    dst.health_missing_count = src.health_missing_count;
    dst.health_tag_gap_count = src.health_tag_gap_count;
    dst.health_cover_gap_count = src.health_cover_gap_count;
    dst.health_loading = src.health_loading;
    dst.health_findings = src.health_findings.clone();

    dst.duplicate_group_count = src.duplicate_group_count;
    dst.duplicate_loading = src.duplicate_loading;
    dst.duplicate_groups = src.duplicate_groups.clone();

    dst.identity_inbox_kind = src.identity_inbox_kind.clone();
    dst.identity_inbox_unresolved_only = src.identity_inbox_unresolved_only;
    dst.identity_inbox_total = src.identity_inbox_total;
    dst.identity_inbox_loading = src.identity_inbox_loading;
    dst.identity_inbox_items = src.identity_inbox_items.clone();

    dst.loudness_running = src.loudness_running;
    dst.loudness_mode = src.loudness_mode.clone();
    dst.loudness_write_tags = src.loudness_write_tags;
    dst.loudness_completed = src.loudness_completed;
    dst.loudness_total = src.loudness_total;
    dst.loudness_measured = src.loudness_measured;
    dst.loudness_cached = src.loudness_cached;
    dst.loudness_skipped = src.loudness_skipped;
    dst.loudness_failed = src.loudness_failed;
    dst.loudness_current_title = src.loudness_current_title.clone();
    dst.loudness_items = src.loudness_items.clone();

    dst.status_notice = src.status_notice.clone();
    dst.error = src.error.clone().unwrap_or_default();
}

/// Resolves F11 Recent Playback track IDs into playable `QueueInsertItem`s by checking the
/// local library first and falling back to `recent_tracks_projected(200)` snapshots for
/// streaming / non-local entries.
pub(crate) fn resolve_recent_queue_items(
    runtime: &TwilightRuntime,
    track_ids: &[String],
) -> Vec<QueueInsertItem> {
    let db = runtime.app().db();
    let projected = runtime
        .app()
        .stats()
        .recent_tracks_projected(200)
        .unwrap_or_default();

    let mut by_key: HashMap<&str, &twilight_core::ListeningTrackProjection> =
        HashMap::with_capacity(projected.len() * 2);
    for proj in &projected {
        by_key.insert(proj.record.stat_key.as_str(), proj);
        if let Some(ref resolved) = proj.resolved_track_id {
            by_key.insert(resolved.as_str(), proj);
        }
    }

    let mut items = Vec::with_capacity(track_ids.len());
    for raw_id in track_ids {
        let tid = raw_id.trim();
        if tid.is_empty() {
            continue;
        }
        if let Ok(Some(local_track)) = get_track_by_id(db, tid) {
            items.push(QueueInsertItem {
                track_id: local_track.id,
                snapshot_json: None,
            });
            continue;
        }
        if let Some(proj) = by_key.get(tid) {
            let queue_track_id = proj
                .resolved_track_id
                .clone()
                .unwrap_or_else(|| tid.to_string());
            let snapshot_json = proj.snapshot_json.clone().or_else(|| {
                Some(
                    serde_json::json!({
                        "id": queue_track_id,
                        "title": proj.record.title,
                        "artist": proj.record.artist,
                        "source": proj.source,
                        "duration": if proj.duration_sec.is_finite() { proj.duration_sec } else { 0.0 },
                        "format": proj.format,
                        "cover": proj.record.cover,
                        "coverSource": proj.record.cover_source,
                    })
                    .to_string(),
                )
            });
            items.push(QueueInsertItem {
                track_id: queue_track_id,
                snapshot_json,
            });
        }
    }
    items
}

/// Projects lightweight M1c maintenance summaries into `LocalPagesViewModel` during
/// `library_projection::populate_library`. Runs fast SQLite/JSON checks only — never blocks on
/// audio hashing or loudness DSP.
pub(crate) fn populate_maintenance(
    runtime: &TwilightRuntime,
    model: &mut LocalPagesViewModel,
) -> anyhow::Result<()> {
    let db = runtime.app().db();

    // 1. Auto-enrichment flags & active job count
    if let Ok(status) = runtime.auto_enrichment_status() {
        model.maintenance.auto_new_imports = status.new_imports;
        model.maintenance.auto_history = status.history;
        model.maintenance.active_enrichment_jobs = status.active_jobs;
    }

    // 2. Tag write rollback journal summary
    if let Ok(journal) = inspect_tag_write_journal(runtime.app()) {
        apply_journal_summary(&mut model.maintenance, journal);
    }

    // 3. Lightweight Library Inbox & Identity Review Inbox counts
    if let Ok(decisions) = inbox_store::load_decisions(db) {
        let ignored_total = decisions
            .decisions
            .values()
            .filter(|r| r.status == InboxStatus::Ignored)
            .count();
        let done_total = decisions
            .decisions
            .values()
            .filter(|r| r.status == InboxStatus::Done)
            .count();

        let id_total = inbox_store::query_identity_inbox(
            db,
            &IdentityInboxQuery {
                kind: None,
                state: Some("candidate".to_string()),
                unresolved_only: true,
                offset: 0,
                limit: 1,
            },
        )
        .map(|p| p.total)
        .unwrap_or(0);
        model.maintenance.identity_inbox_total = id_total;

        if model.maintenance.inbox_items.is_empty()
            || model.maintenance.inbox_revision != decisions.revision
        {
            let (missing_covers, missing_tags): (usize, usize) = db
                .read(|conn| {
                    let covers: i64 = conn.query_row(
                        "SELECT COUNT(*) FROM tracks
                         WHERE source = 'local'
                           AND (cover_ref IS NULL OR trim(cover_ref) = '')",
                        [],
                        |r| r.get(0),
                    )?;
                    let tags: i64 = conn.query_row(
                        "SELECT COUNT(*) FROM tracks
                         WHERE source = 'local'
                           AND (
                               trim(title) = '' OR lower(trim(title)) IN ('unknown', '未知')
                               OR trim(artist) = '' OR lower(trim(artist)) IN ('unknown', 'unknown artist', '未知', '未知歌手', '未知艺术家')
                               OR trim(album) = '' OR lower(trim(album)) IN ('unknown', 'unknown album', '未知', '未知专辑')
                               OR trim(genre) = ''
                           )",
                        [],
                        |r| r.get(0),
                    )?;
                    Ok((covers.max(0) as usize, tags.max(0) as usize))
                })
                .unwrap_or((0, 0));
            let resolved_decisions = ignored_total + done_total;
            let raw_pending = missing_covers
                .saturating_add(missing_tags)
                .saturating_add(id_total);
            model.maintenance.inbox_revision = decisions.revision;
            model.maintenance.inbox_pending_count = raw_pending.saturating_sub(resolved_decisions);
            model.maintenance.inbox_ignored_count = ignored_total;
            model.maintenance.inbox_done_count = done_total;
        }
    }

    // 4. Repairable playlist candidates
    if let Ok(candidates) = list_repairable_playlists(runtime.app()) {
        model.maintenance.playlist_repair_candidates = candidates
            .into_iter()
            .map(project_repairable_playlist)
            .collect();
    }

    // 5. Aggregate playlist card source breakdown summaries (`本地 N · 网易云 M`)
    for pl in &mut model.playlists {
        if pl.is_aggregate
            && let Ok(Some(summary)) = aggregate_source_summary(db, &pl.id)
        {
            pl.rule_summary = Some(summary);
        }
    }

    Ok(())
}

// =========================================================================
// TwilightDesktopApp Maintenance Controller Methods
// =========================================================================

impl TwilightDesktopApp {
    pub(super) fn tick_maintenance_domain(&mut self) {
        let _ = &mut self.local_domain.maintenance;
    }

    fn sync_maintenance_to_dialog(&mut self, cx: &mut Context<Self>) {
        let snap = self.local_pages.read(cx).model.maintenance.clone();
        self.dialogs_host.update(cx, |dh, cx| {
            sync_dialog_from_workspace(&snap, &mut dh.model.maintenance);
            cx.notify();
        });
    }

    fn external_imports_service(&self, cx: &Context<Self>) -> Option<Arc<ExternalImports>> {
        self.external_import
            .read(cx)
            .service()
            .or_else(|| self.runtime.as_ref().map(ExternalImports::new))
    }

    fn resolve_playlist_title(&self, playlist_id: &str, cx: &Context<Self>) -> String {
        let lp = &self.local_pages.read(cx).model;
        lp.playlists
            .iter()
            .find(|p| p.id == playlist_id)
            .map(|p| p.title.clone())
            .or_else(|| {
                lp.selected_playlist
                    .as_ref()
                    .filter(|p| p.id == playlist_id)
                    .map(|p| p.title.clone())
            })
            .unwrap_or_else(|| "playlist".to_string())
    }

    fn open_maintenance_tool(&mut self, tool: MaintenanceTool, cx: &mut Context<Self>) {
        if tool == MaintenanceTool::Loudness {self.local_domain.maintenance.loudness_files=None;}

        self.close_imported_detail(cx);
        self.search_library_target = None;
        self.playlist_view = None;
        if let Ok(mut guard) = self.shared.lock() {
            guard.active_tool = None;
            guard.playing_page_open = false;
            if !matches!(
                guard.active_page_id.as_str(),
                "allSongs" | "albums" | "artists" | "playlists" | "folders" | "genres" | "recent"
            ) {
                guard.active_page_id = "allSongs".into();
            }
        }
        self.shell.update(cx, |sh, _| {
            sh.model.active_tool = None;
            sh.model.window.immersive = false;
        });
        self.local_pages.update(cx, |lp, cx| {
            lp.model.route = LocalPageRoute::SongList;
            lp.model.detail_section = LibraryDetailSection::LibraryMaintenance;
            lp.model.maintenance.active_tool = tool;
            lp.model.maintenance.error = None;
            cx.notify();
        });
        self.sync_shell_chrome(cx);
        self.kick_initial_tool_load(tool, cx);
    }

    fn kick_initial_tool_load(&mut self, tool: MaintenanceTool, cx: &mut Context<Self>) {
        match tool {
            MaintenanceTool::Inbox => self.load_inbox_async(cx),
            MaintenanceTool::Health => self.scan_health_async(cx),
            MaintenanceTool::Loudness => self.preview_loudness_plan_async(cx),
            MaintenanceTool::Duplicates => self.scan_duplicates_async(cx),
            MaintenanceTool::TagWriter => self.load_batch_tag_tracks_async(cx),
            MaintenanceTool::PlaylistRepair => self.load_repairable_playlists_async(cx),
            MaintenanceTool::IdentityInbox => self.load_identity_inbox_async(cx),
        }
    }

    pub(super) fn try_handle_maintenance_context_command(
        &mut self,
        command: &str,
        context: &crate::library_context::TrackContext,
        cx: &mut Context<Self>,
    ) -> bool {
        match command {
            "batch-tag-write" => {
                let preselected: Vec<String> = if context.tracks.is_empty() {
                    vec![context.clicked.id.clone()]
                } else {
                    context.tracks.iter().map(|t| t.id.clone()).collect()
                };
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.tag_writer_selected_ids = preselected;
                    lp.model.maintenance.tag_writer_results.clear();
                    cx.notify();
                });
                self.open_maintenance_tool(MaintenanceTool::TagWriter, cx);
                true
            }
            "analyze-loudness" => {
                self.open_loudness_dialog(cx);
                true
            }
            _ => false,
        }
    }

    pub(super) fn on_maintenance_library_refreshed(&mut self, cx: &mut Context<Self>) {
        self.refresh_inbox_files_if_changed(cx);
        let (active_tool, busy_tags, running_loudness) = {
            let m = &self.local_pages.read(cx).model.maintenance;
            (m.active_tool, m.tag_writer_busy, m.loudness_running)
        };
        if let Some(rt) = &self.runtime {
            if let Ok(status) = rt.auto_enrichment_status() {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.auto_new_imports = status.new_imports;
                    lp.model.maintenance.auto_history = status.history;
                    lp.model.maintenance.active_enrichment_jobs = status.active_jobs;
                    cx.notify();
                });
            }
            if let Ok(journal) = inspect_tag_write_journal(rt.app()) {
                self.local_pages.update(cx, |lp, cx| {
                    apply_journal_summary(&mut lp.model.maintenance, journal);
                    cx.notify();
                });
            }
        }
        match active_tool {
            MaintenanceTool::TagWriter if !busy_tags => self.load_batch_tag_tracks_async(cx),
            MaintenanceTool::PlaylistRepair => self.load_repairable_playlists_async(cx),
            MaintenanceTool::Loudness if !running_loudness => self.preview_loudness_plan_async(cx),
            _ => {}
        }
        self.sync_maintenance_to_dialog(cx);
    }

    pub(super) fn confirm_maintenance_modal(
        &mut self,
        kind: DialogKind,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.dialogs_host.read(cx).model.active_dialog != Some(kind) {
            return matches!(kind, DialogKind::LibraryInbox | DialogKind::LibraryLoudness);
        }
        match kind {
            DialogKind::LibraryInbox => {
                let section = self.dialogs_host.update(cx, |dh, cx| {
                    let sec = dh.model.maintenance.effective_section().to_string();
                    dh.model.active_dialog = None;
                    cx.notify();
                    sec
                });
                let tool = inbox_section_to_maintenance_tool(&section);
                self.open_maintenance_tool(tool, cx);
                true
            }
            DialogKind::LibraryLoudness => {
                let (running, completed_all) = {
                    let m = &self.local_pages.read(cx).model.maintenance;
                    (
                        self.local_domain.maintenance.loudness_cancel.is_some()
                            || m.loudness_running,
                        m.loudness_total > 0
                            && m.loudness_completed >= m.loudness_total
                            && !m.loudness_items.is_empty(),
                    )
                };
                if running {
                    // Debounce accidental double-click on `dlg-confirm` within the same 50ms tick
                    // window so starting a scan never auto-cancels itself immediately.
                    if self
                        .local_domain
                        .maintenance
                        .loudness_started_at
                        .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(250))
                    {
                        return true;
                    }
                    self.stop_loudness_scan(cx);
                } else if completed_all {
                    self.dialogs_host.update(cx, |dh, cx| {
                        dh.model.active_dialog = None;
                        cx.notify();
                    });
                } else {
                    self.start_loudness_scan_async(cx);
                }
                true
            }
            _ => false,
        }
    }

    fn reset_idle_loudness_results(&mut self, cx: &mut Context<Self>) {
        if self.local_domain.maintenance.loudness_cancel.is_some() {
            return;
        }
        self.local_pages.update(cx, |lp, cx| {
            let m = &mut lp.model.maintenance;
            if m.loudness_running {
                return;
            }
            m.loudness_completed = 0;
            m.loudness_measured = 0;
            m.loudness_cached = 0;
            m.loudness_skipped = 0;
            m.loudness_failed = 0;
            m.loudness_current_title.clear();
            m.loudness_items.clear();
            cx.notify();
        });
    }

    fn mount_library_health(&mut self, cx: &mut Context<Self>) {
        if let Some(rt)=self.runtime.clone(){
            let actions=self.dialogs_host.read(cx).actions.clone();
            let panel=cx.new(|cx|twilight_pages::library_health::Panel::new(rt,actions,cx));
            self.dialogs_host.update(cx,|h,_|h.library_health=Some(panel));
        }
    }

    fn open_inbox_dialog(&mut self, cx: &mut Context<Self>) {
        self.mount_library_health(cx);
        self.reset_inbox_files(cx);
        self.sync_maintenance_to_dialog(cx);
        let active_section = self.dialogs_host.update(cx, |dh, cx| {
            dh.model.maintenance.active_section = "health".into();
            dh.model.maintenance.tools_open = false;
            dh.model.active_dialog = Some(DialogKind::LibraryInbox);
            cx.notify();
            dh.model.maintenance.effective_section().to_string()
        });
        self.load_inbox_async(cx);
        match active_section.as_str() {
            "health" => {},
            "files" => self.ensure_inbox_files(cx),
            "metadata" => self.load_identity_inbox_async(cx),
            _ => {}
        }
    }

    fn open_loudness_dialog(&mut self, cx: &mut Context<Self>) {
        self.open_loudness_scope(None,cx);
    }
    pub(in crate::app_controller) fn open_loudness_scope(&mut self, files:Option<Vec<String>>, cx:&mut Context<Self>){
        if self.local_domain.maintenance.loudness_cancel.is_none(){self.local_domain.maintenance.loudness_files=files;}

        self.reset_idle_loudness_results(cx);
        self.sync_maintenance_to_dialog(cx);
        self.dialogs_host.update(cx, |dh, cx| {
            dh.model.active_dialog = Some(DialogKind::LibraryLoudness);
            cx.notify();
        });
        if self.local_domain.maintenance.loudness_cancel.is_none() {
            self.preview_loudness_plan_async(cx);
        }
    }

    // -------------------------------------------------------------------------
    // Async Task Launchers (ALL non-blocking via Tokio + spawn_blocking)
    // -------------------------------------------------------------------------

    fn load_inbox_async(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        self.local_domain.maintenance.inbox_seq =
            self.local_domain.maintenance.inbox_seq.wrapping_add(1);
        let seq = self.local_domain.maintenance.inbox_seq;
        self.local_pages.update(cx, |lp, cx| {
            lp.model.maintenance.inbox_loading = true;
            lp.model.maintenance.error = None;
            cx.notify();
        });
        self.sync_maintenance_to_dialog(cx);
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || build_inbox_snapshot(rt.app()))
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(MaintenanceEvent::InboxLoaded {
                    seq,
                    result,
                })),
            );
        })
        .detach();
    }

    fn set_inbox_decision_async(
        &mut self,
        issue_key: String,
        fingerprint: String,
        status_raw: String,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let status = InboxStatus::parse(&status_raw).unwrap_or(InboxStatus::Pending);
        let expected_rev = self
            .local_domain
            .maintenance
            .inbox_revision_loaded
            .then_some(self.local_domain.maintenance.inbox_revision);
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                match set_inbox_decision(rt.app(), expected_rev, issue_key, fingerprint, status) {
                    Ok(_) => {
                        let snapshot = build_inbox_snapshot(rt.app()).map_err(|e| e.to_string())?;
                        let notice = match status {
                            InboxStatus::Done => "已标记为完成".to_string(),
                            InboxStatus::Ignored => "已忽略该暂存箱条目".to_string(),
                            InboxStatus::Pending => "已恢复为待处理".to_string(),
                        };
                        Ok(InboxMutationOutcome::Updated { snapshot, notice })
                    }
                    Err(CoreError::Db(twilight_core::twilight_db::DbError::StaleRevision {
                        ..
                    })) => Ok(InboxMutationOutcome::StaleRevision),
                    Err(err) => Err(err.to_string()),
                }
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(MaintenanceEvent::InboxMutated(
                    result,
                ))),
            );
        })
        .detach();
    }

    fn clear_ignored_inbox_async(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let expected_rev = self
            .local_domain
            .maintenance
            .inbox_revision_loaded
            .then_some(self.local_domain.maintenance.inbox_revision);
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                match clear_ignored_inbox(rt.app(), expected_rev) {
                    Ok(_) => {
                        let snapshot = build_inbox_snapshot(rt.app()).map_err(|e| e.to_string())?;
                        Ok(InboxMutationOutcome::Updated {
                            snapshot,
                            notice: "已清空全部已忽略条目并恢复待处理".to_string(),
                        })
                    }
                    Err(CoreError::Db(twilight_core::twilight_db::DbError::StaleRevision {
                        ..
                    })) => Ok(InboxMutationOutcome::StaleRevision),
                    Err(err) => Err(err.to_string()),
                }
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(MaintenanceEvent::InboxMutated(
                    result,
                ))),
            );
        })
        .detach();
    }

    fn scan_health_async(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        self.local_domain.maintenance.health_seq =
            self.local_domain.maintenance.health_seq.wrapping_add(1);
        let seq = self.local_domain.maintenance.health_seq;
        self.local_pages.update(cx, |lp, cx| {
            lp.model.maintenance.health_loading = true;
            lp.model.maintenance.error = None;
            cx.notify();
        });
        self.sync_maintenance_to_dialog(cx);
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || scan_library_health(rt.app()))
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(MaintenanceEvent::HealthScanned {
                    seq,
                    result,
                })),
            );
        })
        .detach();
    }

    fn repair_health_missing_async(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let missing_ids: Vec<String> = self
            .local_pages
            .read(cx)
            .model
            .maintenance
            .health_findings
            .iter()
            .filter(|f| f.category == "missing_file")
            .map(|f| f.entity_id.clone())
            .collect();
        self.local_pages.update(cx, |lp, cx| {
            lp.model.maintenance.health_loading = true;
            lp.model.maintenance.error = None;
            cx.notify();
        });
        self.sync_maintenance_to_dialog(cx);
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                let ids = if missing_ids.is_empty() {
                    let report = scan_library_health(rt.app())?;
                    report
                        .findings
                        .into_iter()
                        .filter(|f| {
                            f.category == twilight_core::maintenance::HealthCategory::MissingFile
                        })
                        .map(|f| f.entity_id)
                        .collect()
                } else {
                    missing_ids
                };
                if ids.is_empty() {
                    Ok(0usize)
                } else {
                    repair_health_missing_files(rt.app(), &ids)
                }
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(MaintenanceEvent::HealthRepaired(
                    result,
                ))),
            );
        })
        .detach();
    }

    fn preview_loudness_plan_async(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        if self.local_domain.maintenance.loudness_cancel.is_some() {
            return;
        }
        let mode = match self
            .local_pages
            .read(cx)
            .model
            .maintenance
            .effective_loudness_mode()
        {
            "album" => LoudnessScanMode::Album,
            _ => LoudnessScanMode::Track,
        };
        let tracks=self.local_domain.maintenance.loudness_files.clone();
        self.local_domain.maintenance.loudness_preview_version=self.local_domain.maintenance.loudness_preview_version.wrapping_add(1);
        let version=self.local_domain.maintenance.loudness_preview_version;
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                prepare_loudness_plan(rt.app(), tracks.as_deref(), mode)
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(
                    MaintenanceEvent::LoudnessPlanReady(version,result),
                )),
            );
        })
        .detach();
    }

    #[cfg(feature="visual-tests")]
    pub(in crate::app_controller) fn hold_next_loudness_measurement(&mut self)->std::sync::mpsc::Sender<()>{
        let (tx,rx)=std::sync::mpsc::channel();self.local_domain.maintenance.capture_release=Some(rx);tx
    }
    fn start_loudness_scan_async(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        if self.local_domain.maintenance.loudness_cancel.is_some() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.begin_loudness_task();
        self.local_domain.maintenance.loudness_cancel = Some(cancel.clone());
        self.local_domain.maintenance.loudness_started_at = Some(std::time::Instant::now());
        let (mode, write_tags) = {
            let m = &self.local_pages.read(cx).model.maintenance;
            let mode = match m.effective_loudness_mode() {
                "album" => LoudnessScanMode::Album,
                _ => LoudnessScanMode::Track,
            };
            (mode, m.loudness_write_tags)
        };
        self.local_pages.update(cx, |lp, cx| {
            let m = &mut lp.model.maintenance;
            m.loudness_running = true;
            m.loudness_completed = 0;
            m.loudness_measured = 0;
            m.loudness_cached = 0;
            m.loudness_skipped = 0;
            m.loudness_failed = 0;
            m.loudness_current_title.clear();
            m.error = None;
            m.status_notice = Some("正在离线计算 EBU R128 响度（不会播放音频）…".to_string());
            cx.notify();
        });
        self.sync_maintenance_to_dialog(cx);
        #[cfg(feature="visual-tests")]
        let capture_release=self.local_domain.maintenance.capture_release.take();
        let tracks=self.local_domain.maintenance.loudness_files.clone();
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let progress_queue = queue.clone();
            let result = tokio::task::spawn_blocking(move || {
                let plan = prepare_loudness_plan(rt.app(), tracks.as_deref(), mode)?;
                push_event(
                    &progress_queue,
                    AppEvent::LocalDomainEvent(Event::Maintenance(
                        MaintenanceEvent::LoudnessProgress(LoudnessScanProgress {
                            completed: 0,
                            total: plan.total_tracks,
                            measured: 0,
                            cached: 0,
                            skipped: 0,
                            failed: 0,
                            current_title: String::new(),
                        }),
                    )),
                );
                #[cfg(feature="visual-tests")]
                if let Some(gate)=capture_release{
                    gate.recv_timeout(std::time::Duration::from_secs(20)).map_err(|_|twilight_core::CoreError::invalid_arg("后台响度截图未释放"))?;
                }
                let cb_queue = progress_queue.clone();
                run_loudness_scan(rt.app(), &plan, write_tags, cancel, move |progress| {
                    push_event(
                        &cb_queue,
                        AppEvent::LocalDomainEvent(Event::Maintenance(
                            MaintenanceEvent::LoudnessProgress(progress),
                        )),
                    );
                })
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(
                    MaintenanceEvent::LoudnessFinished(result),
                )),
            );
        })
        .detach();
    }

    fn stop_loudness_scan(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = &self.local_domain.maintenance.loudness_cancel {
            cancel.store(true, Ordering::Release);
            self.cancelling_loudness_task();
            self.local_pages.update(cx, |lp, cx| {
                lp.model.maintenance.status_notice = Some("正在取消离线响度扫描…".to_string());
                cx.notify();
            });
            self.sync_maintenance_to_dialog(cx);
        }
    }

    fn clear_loudness_cache_async(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        if self.local_domain.maintenance.loudness_cancel.is_some() {
            return;
        }
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || clear_loudness_cache(rt.app(), None))
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(
                    MaintenanceEvent::LoudnessCacheCleared(result),
                )),
            );
        })
        .detach();
    }

    fn scan_duplicates_async(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        self.local_domain.maintenance.dup_seq =
            self.local_domain.maintenance.dup_seq.wrapping_add(1);
        let seq = self.local_domain.maintenance.dup_seq;
        self.local_pages.update(cx, |lp, cx| {
            lp.model.maintenance.duplicate_loading = true;
            lp.model.maintenance.error = None;
            cx.notify();
        });
        self.sync_maintenance_to_dialog(cx);
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                let report = scan_duplicates(
                    rt.app(),
                    DuplicateDetectionOptions {
                        hash_concurrency: 4,
                        compute_missing_hashes: true,
                    },
                )?;
                let ignored: HashMap<String, String> = inbox_store::load_decisions(rt.app().db())
                    .map(|state| {
                        state
                            .decisions
                            .into_iter()
                            .filter(|(_, row)| row.status == InboxStatus::Ignored)
                            .map(|(k, row)| (k, row.fingerprint))
                            .collect()
                    })
                    .unwrap_or_default();
                Ok::<_, CoreError>((report, ignored))
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(
                    MaintenanceEvent::DuplicatesScanned { seq, result },
                )),
            );
        })
        .detach();
    }

    fn exclude_duplicate_async(
        &mut self,
        track_id: String,
        file_path: String,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        self.local_pages.update(cx, |lp, cx| {
            lp.model.maintenance.duplicate_loading = true;
            lp.model.maintenance.error = None;
            cx.notify();
        });
        self.sync_maintenance_to_dialog(cx);
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                exclude_duplicate_track(rt.app(), &track_id, &file_path)?;
                Ok::<_, CoreError>(file_path)
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(
                    MaintenanceEvent::DuplicateExcluded(result),
                )),
            );
        })
        .detach();
    }

    fn ignore_duplicate_group_async(
        &mut self,
        group_id: String,
        fingerprint: String,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                let issue_key = duplicate_group_inbox_issue_key(&group_id);
                let rev_state = set_inbox_decision(
                    rt.app(),
                    None,
                    issue_key,
                    fingerprint,
                    InboxStatus::Ignored,
                )?;
                Ok::<_, CoreError>((group_id, rev_state.revision))
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(
                    MaintenanceEvent::DuplicateGroupIgnored(result),
                )),
            );
        })
        .detach();
    }

    fn load_batch_tag_tracks_async(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let preselected_ids = self
            .local_pages
            .read(cx)
            .model
            .maintenance
            .tag_writer_selected_ids
            .clone();
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
                let tracks = load_batch_tag_track_rows(rt.app().db(), &preselected_ids, 200)?;
                let journal = inspect_tag_write_journal(rt.app())?;
                Ok((tracks, journal))
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(
                    MaintenanceEvent::BatchTagTracksLoaded(result),
                )),
            );
        })
        .detach();
    }

    fn apply_batch_tags_async(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let (items, validation_err) = {
            let m = &self.local_pages.read(cx).model.maintenance;
            if m.tag_writer_selected_ids.is_empty() {
                (Vec::new(), Some("请先勾选至少一首本地曲目".to_string()))
            } else {
                let mut input = TagWriteInput::default();
                if !m.tag_draft_artist.trim().is_empty() {
                    input.artists =
                        TagFieldUpdate::Set(vec![m.tag_draft_artist.trim().to_string()]);
                }
                if !m.tag_draft_album.trim().is_empty() {
                    input.album = TagFieldUpdate::Set(m.tag_draft_album.trim().to_string());
                }
                if !m.tag_draft_album_artist.trim().is_empty() {
                    input.album_artists =
                        TagFieldUpdate::Set(vec![m.tag_draft_album_artist.trim().to_string()]);
                }
                if !m.tag_draft_genre.trim().is_empty() {
                    input.genres = TagFieldUpdate::Set(vec![m.tag_draft_genre.trim().to_string()]);
                }
                let mut year_err = None;
                if !m.tag_draft_year.trim().is_empty() {
                    match m.tag_draft_year.trim().parse::<u32>() {
                        Ok(y) if (1..=9999).contains(&y) => {
                            input.year = TagFieldUpdate::Set(y);
                        }
                        _ => {
                            year_err = Some("年份格式无效，请输入 1–9999 的数字年份".to_string());
                        }
                    }
                }
                if !m.tag_draft_comment.trim().is_empty() {
                    input.comment = TagFieldUpdate::Set(m.tag_draft_comment.trim().to_string());
                }
                if let Some(err) = year_err {
                    (Vec::new(), Some(err))
                } else if !input.has_any_update() {
                    (
                        Vec::new(),
                        Some("请至少填写一个要写入的标签字段（留空字段不会覆盖原值）".to_string()),
                    )
                } else {
                    let items = dedup_batch_tag_write_items(
                        &m.tag_writer_tracks,
                        &m.tag_writer_selected_ids,
                        &input,
                    );
                    if items.is_empty() {
                        (
                            Vec::new(),
                            Some("所选曲目已不在当前列表中，请重新加载本地曲目".to_string()),
                        )
                    } else {
                        (items, None)
                    }
                }
            }
        };

        if let Some(err) = validation_err {
            self.local_pages.update(cx, |lp, cx| {
                lp.model.maintenance.error = Some(err);
                cx.notify();
            });
            self.sync_maintenance_to_dialog(cx);
            return;
        }

        self.local_pages.update(cx, |lp, cx| {
            lp.model.maintenance.tag_writer_busy = true;
            lp.model.maintenance.error = None;
            lp.model.maintenance.status_notice =
                Some(format!("正在安全写入 {} 个音频文件标签…", items.len()));
            cx.notify();
        });
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                batch_write_tags_with_resync(rt.app(), &items)
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(
                    MaintenanceEvent::BatchTagWriteFinished(result),
                )),
            );
        })
        .detach();
    }

    fn inspect_tag_journal_async(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result =
                tokio::task::spawn_blocking(move || inspect_tag_write_journal(rt.app()))
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(
                    MaintenanceEvent::TagJournalInspected(result),
                )),
            );
        })
        .detach();
    }

    fn undo_last_tag_batch_async(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        self.local_pages.update(cx, |lp, cx| {
            lp.model.maintenance.tag_writer_busy = true;
            lp.model.maintenance.error = None;
            lp.model.maintenance.status_notice = Some("正在从备份日志回滚上次批量写入…".to_string());
            cx.notify();
        });
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                let results = undo_last_tag_write_batch(rt.app())?;
                let journal = inspect_tag_write_journal(rt.app())?;
                Ok::<_, CoreError>((results, journal))
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(MaintenanceEvent::TagBatchUndone(
                    result,
                ))),
            );
        })
        .detach();
    }

    fn clear_tag_journal_async(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || clear_tag_write_journal(rt.app()))
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(
                    MaintenanceEvent::TagJournalCleared(result),
                )),
            );
        })
        .detach();
    }

    fn load_repairable_playlists_async(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result =
                tokio::task::spawn_blocking(move || list_repairable_playlists(rt.app()))
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(
                    MaintenanceEvent::RepairablePlaylistsLoaded(result),
                )),
            );
        })
        .detach();
    }

    fn pick_repair_folder_async(&mut self, playlist_id: String, cx: &mut Context<Self>) {
        let state = &self.local_pages.read(cx).model.maintenance;
        if playlist_id.trim().is_empty()
            || state.playlist_repair_picker_pending
            || state.playlist_repair_busy
        {
            return;
        }
        self.local_pages.update(cx, |lp, cx| {
            lp.model.maintenance.playlist_repair_picker_pending = true;
            cx.notify();
        });
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择音乐文件夹以修复缺失歌曲".into()),
        });
        let queue = self.event_queue.clone();
        cx.spawn(async move |_, _| {
            let result = match picker.await {
                Ok(Ok(paths)) => Ok(paths.and_then(|paths| paths.into_iter().next())),
                Ok(Err(err)) => Err(err.to_string()),
                Err(err) => Err(err.to_string()),
            };
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(
                    MaintenanceEvent::RepairFolderPickerFinished(
                        result.as_ref().map(|_| ()).map_err(Clone::clone),
                    ),
                )),
            );
            if let Ok(Some(folder)) = result {
                    push_event(
                        &queue,
                        AppEvent::LocalDomainEvent(Event::Maintenance(
                            MaintenanceEvent::RepairFolderPicked {
                                playlist_id,
                                folder,
                            },
                        )),
                    );
            }
        })
        .detach();
    }

    fn run_repair_preview_async(
        &mut self,
        playlist_id: String,
        folder: String,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        if playlist_id.trim().is_empty() || folder.trim().is_empty() {
            return;
        }
        self.local_domain.maintenance.pending_repair_plan = None;
        self.local_pages.update(cx, |lp, cx| {
            lp.model.maintenance.playlist_repair_busy = true;
            lp.model.maintenance.playlist_repair_target_id = Some(playlist_id.clone());
            lp.model.maintenance.playlist_repair_folder = folder.clone();
            lp.model.maintenance.playlist_action_notice = None;
            lp.model.maintenance.error = None;
            cx.notify();
        });
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                preview_playlist_repair_folder(rt.app(), &playlist_id, Path::new(&folder))
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(
                    MaintenanceEvent::RepairPreviewReady(result),
                )),
            );
        })
        .detach();
    }

    fn commit_playlist_repair_async(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let Some(plan) = self.local_domain.maintenance.pending_repair_plan.take() else {
            self.local_pages.update(cx, |lp, cx| {
                lp.model.maintenance.playlist_action_notice =
                    Some("当前没有待应用的修复预览，请先扫描文件夹。".to_string());
                cx.notify();
            });
            return;
        };
        let unresolved = plan.unresolved.len();
        let ambiguous = plan.ambiguous.len();
        self.local_pages.update(cx, |lp, cx| {
            lp.model.maintenance.playlist_repair_busy = true;
            lp.model.maintenance.error = None;
            cx.notify();
        });
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                let repaired = commit_playlist_repair_plan(rt.app(), &plan)?;
                Ok::<_, CoreError>((repaired, unresolved, ambiguous))
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(MaintenanceEvent::RepairCommitted(
                    result,
                ))),
            );
        })
        .detach();
    }

    fn export_playlist_async(&mut self, playlist_id: String, format: String, manual: bool, cx: &mut Context<Self>) {
        if manual && self.local_domain.maintenance.manual_export_pending {
            return;
        }
        let Some(service) = self.external_imports_service(cx) else {
            return;
        };
        let title = self.resolve_playlist_title(&playlist_id, cx);
        let fmt = PlaylistExportFormat::from_str_lossy(&format).unwrap_or(PlaylistExportFormat::M3u8);
        let default_name = if manual {
            manual_playlist_document_filename(&title, fmt)
        } else {
            sanitize_playlist_filename(&title, fmt)
        };
        let default_dir = self
            .runtime
            .as_ref()
            .map(|rt| rt.app().paths().data_dir.clone())
            .unwrap_or_else(std::env::temp_dir);
        let probe_choice: Option<Option<PathBuf>> = None;
        #[cfg(feature="visual-tests")]
        let probe_choice = if manual {
            let choice = self.local_domain.maintenance.manual_export_probe_choice.take();
            if choice.is_some() {
                cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(
                    "manual-export-suggested-filename".into(), default_name.clone(),
                );
            }
            choice
        } else {
            probe_choice
        };
        let picker = probe_choice.is_none().then(|| cx.prompt_for_new_path(&default_dir, Some(&default_name)));
        let queue = self.event_queue.clone();
        let ext = fmt.extension().to_string();
        if manual {
            self.local_domain.maintenance.manual_export_pending = true;
            cx.spawn(async move |_, cx| {
                let picked = match (probe_choice, picker) {
                    (Some(choice), _) => Ok(choice),
                    (None, Some(picker)) => picker.await
                        .map_err(|e| e.to_string()).and_then(|result| result.map_err(|e| e.to_string())),
                    _ => unreachable!("manual export always has a picker"),
                };
                let result = match picked {
                    Ok(Some(mut dest)) => {
                        if dest.extension().is_none() {
                            dest.set_extension(fmt.extension());
                        }
                        let id = playlist_id.clone();
                        let task = cx.update(|cx| gpui_tokio::Tokio::spawn(cx, async move {
                            service.export_manual_playlist_document(id, title, fmt, dest).await
                        }));
                        task.await.map_err(|e| e.to_string()).and_then(|value| value).map(Some)
                    }
                    Ok(None) => Ok(None),
                    Err(err) => Err(err),
                };
                push_event(&queue, AppEvent::LocalDomainEvent(Event::Maintenance(
                    MaintenanceEvent::ManualPlaylistExportFinished { playlist_id, result },
                )));
            }).detach();
            return;
        }
        let picker = picker.expect("non-manual export uses the native picker");
        cx.spawn(async move |_, cx| match picker.await {
            Ok(Ok(Some(mut dest))) => {
                if dest.extension().is_none() {
                    dest.set_extension(&ext);
                }
                let task = cx.update(|cx| {
                    gpui_tokio::Tokio::spawn(cx, async move {
                        service.export_playlist(playlist_id, ext, dest, false).await
                    })
                });
                let result = task.await.map_err(|e| e.to_string()).and_then(|r| r);
                push_event(
                    &queue,
                    AppEvent::LocalDomainEvent(Event::Maintenance(
                        MaintenanceEvent::PlaylistActionFinished {
                            refresh: false,
                            result,
                        },
                    )),
                );
            }
            Ok(Ok(None)) => {}
            Ok(Err(err)) => push_event(&queue, AppEvent::RuntimeError(err.to_string())),
            Err(err) => push_event(&queue, AppEvent::RuntimeError(err.to_string())),
        })
        .detach();
    }

    #[cfg(feature="visual-tests")]
    pub(crate) fn set_manual_export_probe_choice(&mut self, choice: Option<PathBuf>) {
        self.local_domain.maintenance.manual_export_probe_choice = Some(choice);
    }

    #[cfg(feature="visual-tests")]
    pub(crate) fn manual_export_probe_settled(&self) -> bool {
        let state = &self.local_domain.maintenance;
        state.manual_export_probe_choice.is_none() && !state.manual_export_pending
    }

    fn pick_playlist_cover_async(&mut self, playlist_id: String, cx: &mut Context<Self>) {
        let Some(service) = self.external_imports_service(cx) else {
            return;
        };
        let name = self.resolve_playlist_title(&playlist_id, cx);
        let picker = cx.prompt_for_filtered_paths(
            gpui::PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("选择歌单封面图片".into()),
            },
            ("图片文件 (PNG、JPEG、WebP)", "*.png;*.jpg;*.jpeg;*.webp"),
        );
        let queue = self.event_queue.clone();
        cx.spawn(async move |_, cx| match picker.await {
            Ok(Ok(Some(paths))) => {
                if let Some(path) = paths.into_iter().next() {
                    let task = cx.update(|cx| {
                        gpui_tokio::Tokio::spawn(cx, async move {
                            service.manual_cover(playlist_id, name, path).await
                        })
                    });
                    let result = task.await.map_err(|e| e.to_string()).and_then(|r| r);
                    push_event(
                        &queue,
                        AppEvent::LocalDomainEvent(Event::Maintenance(
                            MaintenanceEvent::PlaylistActionFinished {
                                refresh: true,
                                result,
                            },
                        )),
                    );
                }
            }
            Ok(Ok(None)) => {}
            Ok(Err(err)) => push_event(&queue, AppEvent::RuntimeError(err.to_string())),
            Err(err) => push_event(&queue, AppEvent::RuntimeError(err.to_string())),
        })
        .detach();
    }

    fn import_playlist_file_async(&mut self, playlist_id: String, cx: &mut Context<Self>) {
        let Some(service) = self.external_imports_service(cx) else {
            return;
        };
        let name = self.resolve_playlist_title(&playlist_id, cx);
        let picker = cx.prompt_for_filtered_paths(
            gpui::PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("选择要导入的歌单文件".into()),
            },
            (
                "歌单文件",
                "*.m3u;*.m3u8;*.pls;*.xspf;*.csv;*.tsv;*.wpl;*.asx;*.kgl;*.xml;*.txt",
            ),
        );
        let queue = self.event_queue.clone();
        cx.spawn(async move |_, cx| match picker.await {
            Ok(Ok(Some(paths))) => {
                if let Some(path) = paths.into_iter().next() {
                    let task = cx.update(|cx| {
                        gpui_tokio::Tokio::spawn(cx, async move {
                            service
                                .import_playlist_file_native(playlist_id, name, path)
                                .await
                        })
                    });
                    let result = task.await.map_err(|e| e.to_string()).and_then(|r| r);
                    push_event(
                        &queue,
                        AppEvent::LocalDomainEvent(Event::Maintenance(
                            MaintenanceEvent::PlaylistActionFinished {
                                refresh: true,
                                result,
                            },
                        )),
                    );
                }
            }
            Ok(Ok(None)) => {}
            Ok(Err(err)) => push_event(&queue, AppEvent::RuntimeError(err.to_string())),
            Err(err) => push_event(&queue, AppEvent::RuntimeError(err.to_string())),
        })
        .detach();
    }

    fn load_identity_inbox_async(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        self.local_domain.maintenance.identity_seq =
            self.local_domain.maintenance.identity_seq.wrapping_add(1);
        let seq = self.local_domain.maintenance.identity_seq;
        let (kind_raw, unresolved_only, offset) = {
            let m = &self.local_pages.read(cx).model.maintenance;
            (
                m.effective_identity_inbox_kind().to_string(),
                m.identity_inbox_unresolved_only,
                m.identity_inbox_offset,
            )
        };
        let kind = (kind_raw != "all").then_some(kind_raw);
        self.local_pages.update(cx, |lp, cx| {
            lp.model.maintenance.identity_inbox_loading = true;
            lp.model.maintenance.error = None;
            cx.notify();
        });
        self.sync_maintenance_to_dialog(cx);
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                inbox_store::query_identity_inbox(
                    rt.app().db(),
                    &IdentityInboxQuery {
                        kind,
                        state: Some("candidate".to_string()),
                        unresolved_only,
                        offset,
                        limit: IDENTITY_INBOX_PAGE_SIZE,
                    },
                )
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(
                    MaintenanceEvent::IdentityInboxLoaded { seq, result },
                )),
            );
        })
        .detach();
    }

    fn stop_all_enrichment_async(&mut self, pause_automatic: bool, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        self.local_pages.update(cx, |lp, cx| {
            lp.model.maintenance.enrichment_stopping = true;
            lp.model.maintenance.error = None;
            cx.notify();
        });
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = rt.stop_all_metadata_enrichment(pause_automatic).await;
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(
                    MaintenanceEvent::EnrichmentStopped(result),
                )),
            );
        })
        .detach();
    }

    fn set_auto_enrichment_async(
        &mut self,
        new_imports: Option<bool>,
        history: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = rt.set_auto_enrichment_flags(new_imports, history).await;
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::Maintenance(
                    MaintenanceEvent::AutoEnrichmentUpdated(result),
                )),
            );
        })
        .detach();
    }

    fn play_recent_tracks(
        &mut self,
        track_ids: &[String],
        target_track_id: Option<&str>,
        mode: PlaybackOrderMode,
        cx: &mut Context<Self>,
    ) {
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        if runtime.app().playback().native().is_none() {
            self.report_error("音频引擎不可用，无法开始播放".into(), cx);
            return;
        }
        let items = resolve_recent_queue_items(&runtime, track_ids);
        if items.is_empty() {
            self.report_error("当前最近播放列表没有可播放歌曲".into(), cx);
            return;
        }
        let start_index = target_track_id
            .and_then(|tid| items.iter().position(|item| item.track_id == tid))
            .unwrap_or(0);
        match runtime
            .app()
            .playback()
            .load_tracks(&items, start_index, mode, "recent", true)
        {
            Ok(state) => self.project_playback(&runtime, &state, cx),
            Err(err) => self.report_error(format!("播放失败：{err}"), cx),
        }
    }

    // -------------------------------------------------------------------------
    // Event Handler
    // -------------------------------------------------------------------------

    pub(super) fn handle_maintenance_event(
        &mut self,
        event: MaintenanceEvent,
        cx: &mut Context<Self>,
    ) {
        let section = match &event {
            MaintenanceEvent::HealthScanned { .. } | MaintenanceEvent::HealthRepaired(_) => Some("health"),
            MaintenanceEvent::InboxLoaded { .. } | MaintenanceEvent::InboxMutated(_) => Some("inbox"),
            MaintenanceEvent::IdentityInboxLoaded { .. } | MaintenanceEvent::EnrichmentStopped(_) | MaintenanceEvent::AutoEnrichmentUpdated(_) => Some("metadata"),
            _ => None,
        };
        let previous = {
            let m = &self.local_pages.read(cx).model.maintenance;
            (m.status_notice.clone(), m.error.clone())
        };
        match event {
            MaintenanceEvent::Files(event) => self.finish_inbox_files(event, cx),
            MaintenanceEvent::InboxLoaded { seq, result } => {
                if seq < self.local_domain.maintenance.inbox_seq {
                    return;
                }
                match result {
                    Ok(snap) => {
                        self.local_domain.maintenance.inbox_revision = snap.revision;
                        self.local_domain.maintenance.inbox_revision_loaded = true;
                        let rows = project_inbox_rows(&snap);
                        self.local_pages.update(cx, |lp, cx| {
                            let m = &mut lp.model.maintenance;
                            m.inbox_loading = false;
                            m.inbox_revision = snap.revision;
                            m.inbox_pending_count = snap.pending_total;
                            m.inbox_ignored_count = snap.ignored_total;
                            m.inbox_done_count = snap.done_total;
                            m.inbox_items = rows;
                            m.error = None;
                            cx.notify();
                        });
                    }
                    Err(err) => {
                        self.local_pages.update(cx, |lp, cx| {
                            lp.model.maintenance.inbox_loading = false;
                            lp.model.maintenance.error = Some(format!("加载暂存箱失败：{err}"));
                            cx.notify();
                        });
                    }
                }
                self.sync_maintenance_to_dialog(cx);
            }
            MaintenanceEvent::InboxMutated(result) => match result {
                Ok(InboxMutationOutcome::Updated { snapshot, notice }) => {
                    self.local_domain.maintenance.inbox_seq =
                        self.local_domain.maintenance.inbox_seq.wrapping_add(1);
                    self.local_domain.maintenance.inbox_revision = snapshot.revision;
                    self.local_domain.maintenance.inbox_revision_loaded = true;
                    let rows = project_inbox_rows(&snapshot);
                    self.local_pages.update(cx, |lp, cx| {
                        let m = &mut lp.model.maintenance;
                        m.inbox_loading = false;
                        m.inbox_revision = snapshot.revision;
                        m.inbox_pending_count = snapshot.pending_total;
                        m.inbox_ignored_count = snapshot.ignored_total;
                        m.inbox_done_count = snapshot.done_total;
                        m.inbox_items = rows;
                        m.status_notice = Some(notice);
                        m.error = None;
                        cx.notify();
                    });
                    self.sync_maintenance_to_dialog(cx);
                }
                Ok(InboxMutationOutcome::StaleRevision) => {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.maintenance.status_notice =
                            Some("暂存箱状态已在其他位置更新，已自动重新加载。".to_string());
                        lp.model.maintenance.error = None;
                        cx.notify();
                    });
                    self.sync_maintenance_to_dialog(cx);
                    self.load_inbox_async(cx);
                }
                Err(err) => {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.maintenance.error = Some(format!("更新暂存箱失败：{err}"));
                        cx.notify();
                    });
                    self.sync_maintenance_to_dialog(cx);
                }
            },
            MaintenanceEvent::HealthScanned { seq, result } => {
                if seq < self.local_domain.maintenance.health_seq {
                    return;
                }
                match result {
                    Ok(report) => {
                        let findings = project_health_rows(&report);
                        self.local_pages.update(cx, |lp, cx| {
                            let m = &mut lp.model.maintenance;
                            m.health_loading = false;
                            m.health_total_tracks = report.total_tracks;
                            m.health_issue_count = report.total_issues;
                            m.health_missing_count = report.missing_file_count;
                            m.health_tag_gap_count = report.tag_gap_count;
                            m.health_cover_gap_count = report.cover_gap_count;
                            m.health_genre_gap_count = report.genre_gap_count;
                            m.health_metadata_gap_count = report.metadata_gap_count;
                            m.health_exclusion_count = report.exclusion_count;
                            m.health_findings = findings;
                            m.health_page = 0;
                            m.status_notice = Some(format!(
                                "体检完成：扫描 {} 首曲目，发现 {} 项异常",
                                report.total_tracks, report.total_issues
                            ));
                            m.error = None;
                            cx.notify();
                        });
                    }
                    Err(err) => {
                        self.local_pages.update(cx, |lp, cx| {
                            lp.model.maintenance.health_loading = false;
                            lp.model.maintenance.error = Some(format!("曲库体检失败：{err}"));
                            cx.notify();
                        });
                    }
                }
                self.sync_maintenance_to_dialog(cx);
            }
            MaintenanceEvent::HealthRepaired(result) => match result {
                Ok(removed) => {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.maintenance.health_loading = false;
                        lp.model.maintenance.status_notice = Some(if removed > 0 {
                            format!("已清理 {removed} 条缺失文件曲库记录")
                        } else {
                            "没有需要清理的缺失文件记录".to_string()
                        });
                        lp.model.maintenance.error = None;
                        cx.notify();
                    });
                    self.sync_maintenance_to_dialog(cx);
                    if removed > 0 {
                        self.refresh_library(cx);
                    }
                    self.scan_health_async(cx);
                }
                Err(err) => {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.maintenance.health_loading = false;
                        lp.model.maintenance.error = Some(format!("清理缺失记录失败：{err}"));
                        cx.notify();
                    });
                    self.sync_maintenance_to_dialog(cx);
                }
            },
            MaintenanceEvent::LoudnessPlanReady(version,result) => {
                if version!=self.local_domain.maintenance.loudness_preview_version{return}

                if self.local_domain.maintenance.loudness_cancel.is_some() {
                    return;
                }
                match result {
                    Ok(plan) => {
                        self.local_pages.update(cx, |lp, cx| {
                            let m = &mut lp.model.maintenance;
                            m.loudness_total = plan.total_tracks;
                            m.loudness_cached = plan.cached_tracks;
                            m.error = None;
                            cx.notify();
                        });
                    }
                    Err(err) => {
                        self.local_pages.update(cx, |lp, cx| {
                            lp.model.maintenance.error = Some(format!("准备响度计划失败：{err}"));
                            cx.notify();
                        });
                    }
                }
                self.sync_maintenance_to_dialog(cx);
            }
            MaintenanceEvent::LoudnessProgress(progress) => {
                self.progress_loudness_task(&progress);
                self.local_pages.update(cx, |lp, cx| {
                    let m = &mut lp.model.maintenance;
                    m.loudness_completed = progress.completed;
                    m.loudness_total = progress.total;
                    m.loudness_measured = progress.measured;
                    m.loudness_cached = progress.cached;
                    m.loudness_skipped = progress.skipped;
                    m.loudness_failed = progress.failed;
                    m.loudness_current_title = progress.current_title;
                    cx.notify();
                });
                self.sync_maintenance_to_dialog(cx);
            }
            MaintenanceEvent::LoudnessFinished(result) => {
                self.finish_loudness_task(&result);
                self.local_domain.maintenance.loudness_cancel = None;
                match result {
                    Ok(summary) => {
                        let rows: Vec<MaintenanceLoudnessRow> =
                            summary.items.iter().map(project_loudness_row).collect();
                        let mut notice = if summary.cancelled {
                            format!(
                                "离线响度扫描已取消（完成 {}/{}，实测 {}，缓存 {}）",
                                summary.items.len(),
                                summary.total,
                                summary.measured,
                                summary.cached
                            )
                        } else {
                            format!(
                                "离线响度扫描完成：实测 {} · 缓存 {} · 跳过 {} · 失败 {}",
                                summary.measured, summary.cached, summary.skipped, summary.failed
                            )
                        };
                        if summary.tags_written > 0 {
                            notice.push_str(&format!(" · 已写入 {} 个文件标签", summary.tags_written));
                        }
                        let err_msg = summary.tag_write_error.map(|e| format!("标签写入异常：{e}"));
                        self.local_pages.update(cx, |lp, cx| {
                            let m = &mut lp.model.maintenance;
                            m.loudness_running = false;
                            m.loudness_total = summary.total;
                            m.loudness_completed = summary.items.len();
                            m.loudness_measured = summary.measured;
                            m.loudness_cached = summary.cached;
                            m.loudness_skipped = summary.skipped;
                            m.loudness_failed = summary.failed;
                            m.loudness_current_title.clear();
                            m.loudness_items = rows;
                            m.status_notice = Some(notice);
                            m.error = err_msg;
                            cx.notify();
                        });
                        self.sync_maintenance_to_dialog(cx);
                        if summary.measured > 0 || summary.tags_written > 0 {
                            self.refresh_library(cx);
                        }
                    }
                    Err(err) => {
                        self.local_pages.update(cx, |lp, cx| {
                            lp.model.maintenance.loudness_running = false;
                            lp.model.maintenance.loudness_current_title.clear();
                            lp.model.maintenance.error = Some(format!("响度分析失败：{err}"));
                            cx.notify();
                        });
                        self.sync_maintenance_to_dialog(cx);
                    }
                }
            }
            MaintenanceEvent::LoudnessCacheCleared(result) => {
                match result {
                    Ok(cleared) => {
                        self.local_pages.update(cx, |lp, cx| {
                            let m = &mut lp.model.maintenance;
                            m.loudness_completed = 0;
                            m.loudness_measured = 0;
                            m.loudness_cached = 0;
                            m.loudness_skipped = 0;
                            m.loudness_failed = 0;
                            m.loudness_current_title.clear();
                            m.loudness_items.clear();
                            m.status_notice = Some(format!("已清除 {cleared} 首曲目的响度缓存"));
                            m.error = None;
                            cx.notify();
                        });
                    }
                    Err(err) => {
                        self.local_pages.update(cx, |lp, cx| {
                            lp.model.maintenance.error = Some(format!("清除响度缓存失败：{err}"));
                            cx.notify();
                        });
                    }
                }
                self.sync_maintenance_to_dialog(cx);
            }
            MaintenanceEvent::DuplicatesScanned { seq, result } => {
                if seq < self.local_domain.maintenance.dup_seq {
                    return;
                }
                match result {
                    Ok((report, ignored_fingerprints)) => {
                        let groups = project_duplicate_groups(&report, &ignored_fingerprints);
                        let group_count = groups.len();
                        let track_count: usize = groups.iter().map(|g| g.items.len()).sum();
                        self.local_pages.update(cx, |lp, cx| {
                            let m = &mut lp.model.maintenance;
                            m.duplicate_loading = false;
                            m.duplicate_group_count = group_count;
                            m.duplicate_track_count = track_count;
                            m.duplicate_groups = groups;
                            m.status_notice = Some(format!(
                                "重复检查完成：发现 {group_count} 组（涉及 {track_count} 首，新增哈希 {} 个）",
                                report.hashed_count
                            ));
                            m.error = None;
                            cx.notify();
                        });
                    }
                    Err(err) => {
                        self.local_pages.update(cx, |lp, cx| {
                            lp.model.maintenance.duplicate_loading = false;
                            lp.model.maintenance.error = Some(format!("重复检查失败：{err}"));
                            cx.notify();
                        });
                    }
                }
                self.sync_maintenance_to_dialog(cx);
            }
            MaintenanceEvent::DuplicateExcluded(result) => match result {
                Ok(path) => {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.maintenance.duplicate_loading = false;
                        lp.model.maintenance.status_notice =
                            Some(format!("已将重复曲目移出曲库（磁盘原文件已保留）：{path}"));
                        lp.model.maintenance.error = None;
                        cx.notify();
                    });
                    self.sync_maintenance_to_dialog(cx);
                    self.refresh_library(cx);
                    self.scan_duplicates_async(cx);
                }
                Err(err) => {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.maintenance.duplicate_loading = false;
                        lp.model.maintenance.error = Some(format!("移出重复曲目失败：{err}"));
                        cx.notify();
                    });
                    self.sync_maintenance_to_dialog(cx);
                }
            },
            MaintenanceEvent::DuplicateGroupIgnored(result) => match result {
                Ok((group_id, new_revision)) => {
                    self.local_domain.maintenance.inbox_revision = new_revision;
                    self.local_domain.maintenance.inbox_revision_loaded = true;
                    self.local_pages.update(cx, |lp, cx| {
                        let m = &mut lp.model.maintenance;
                        m.inbox_revision = new_revision;
                        m.duplicate_groups.retain(|g| g.group_id != group_id);
                        m.duplicate_group_count = m.duplicate_groups.len();
                        m.duplicate_track_count =
                            m.duplicate_groups.iter().map(|g| g.items.len()).sum();
                        m.status_notice = Some("已忽略该重复分组".to_string());
                        m.error = None;
                        cx.notify();
                    });
                    self.sync_maintenance_to_dialog(cx);
                }
                Err(err) => {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.maintenance.error = Some(format!("忽略重复分组失败：{err}"));
                        cx.notify();
                    });
                    self.sync_maintenance_to_dialog(cx);
                }
            },
            MaintenanceEvent::BatchTagTracksLoaded(result) => match result {
                Ok((tracks, journal)) => {
                    self.local_pages.update(cx, |lp, cx| {
                        let m = &mut lp.model.maintenance;
                        let valid_ids: HashSet<&str> =
                            tracks.iter().map(|t| t.track_id.as_str()).collect();
                        m.tag_writer_selected_ids
                            .retain(|id| valid_ids.contains(id.as_str()));
                        m.tag_writer_tracks = tracks;
                        apply_journal_summary(m, journal);
                        m.error = None;
                        cx.notify();
                    });
                }
                Err(err) => {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.maintenance.error = Some(format!("加载本地曲目失败：{err}"));
                        cx.notify();
                    });
                }
            },
            MaintenanceEvent::BatchTagWriteFinished(result) => match result {
                Ok(receipt) => {
                    let rows = project_tag_results(&receipt.batch.results);
                    let ok_count = receipt
                        .batch
                        .results
                        .iter()
                        .filter(|r| r.status == TagOperationStatus::Success)
                        .count();
                    let rolled_back = receipt.batch.rolled_back;
                    let fail_msg = if rolled_back {
                        receipt
                            .batch
                            .results
                            .iter()
                            .find_map(|r| {
                                (r.status == TagOperationStatus::Failed)
                                    .then(|| r.message.clone())
                                    .flatten()
                            })
                            .or_else(|| Some("批量标签写入失败，已自动回滚全部文件".to_string()))
                    } else {
                        None
                    };
                    self.local_pages.update(cx, |lp, cx| {
                        let m = &mut lp.model.maintenance;
                        m.tag_writer_busy = false;
                        m.tag_writer_results = rows;
                        apply_journal_summary(m, receipt.journal);
                        if rolled_back {
                            m.error = fail_msg;
                            m.status_notice = None;
                        } else {
                            m.error = None;
                            m.status_notice = Some(format!(
                                "批量写入完成：{ok_count} 个文件成功，重新同步 {} 个目录",
                                receipt.resynced_dirs
                            ));
                        }
                        cx.notify();
                    });
                    if !rolled_back {
                        self.refresh_library(cx);
                        self.load_batch_tag_tracks_async(cx);
                    }
                }
                Err(err) => {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.maintenance.tag_writer_busy = false;
                        lp.model.maintenance.error = Some(format!("批量写入标签失败：{err}"));
                        cx.notify();
                    });
                }
            },
            MaintenanceEvent::TagJournalInspected(result) => match result {
                Ok(journal) => {
                    let msg = match &journal {
                        Some(j) if j.interrupted => {
                            if j.backup_available {
                                format!(
                                    "检测到未完成中断事务（{} 个文件，含可回滚快照），请点击“恢复中断事务”",
                                    j.entry_count
                                )
                            } else {
                                format!(
                                    "检测到未完成中断事务（{} 个文件），请点击“恢复中断事务”以解锁标签写入",
                                    j.entry_count
                                )
                            }
                        }
                        Some(j) if j.backup_available && j.entry_count > 0 => {
                            format!("检测到可回滚备份：{} 个文件", j.entry_count)
                        }
                        Some(j) if j.entry_count > 0 => {
                            format!(
                                "检测到过期备份日志（{} 个文件，快照文件缺失，可点击“清理备份”）",
                                j.entry_count
                            )
                        }
                        _ => "当前没有待恢复的标签写入备份日志".to_string(),
                    };
                    self.local_pages.update(cx, |lp, cx| {
                        apply_journal_summary(&mut lp.model.maintenance, journal);
                        lp.model.maintenance.status_notice = Some(msg);
                        lp.model.maintenance.error = None;
                        cx.notify();
                    });
                }
                Err(err) => {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.maintenance.error = Some(format!("检查备份日志失败：{err}"));
                        cx.notify();
                    });
                }
            },
            MaintenanceEvent::TagBatchUndone(result) => match result {
                Ok((results, journal)) => {
                    let rows = project_tag_results(&results);
                    let restored_count = results
                        .iter()
                        .filter(|r| r.status == TagOperationStatus::RolledBack)
                        .count();
                    let failed_count = results
                        .iter()
                        .filter(|r| r.status == TagOperationStatus::Failed)
                        .count();
                    let not_attempted_count = results
                        .iter()
                        .filter(|r| r.status == TagOperationStatus::NotAttempted)
                        .count();
                    let first_failure = results.iter().find_map(|r| {
                        (r.status == TagOperationStatus::Failed)
                            .then(|| r.message.as_deref())
                            .flatten()
                            .filter(|s| !s.trim().is_empty())
                            .map(str::to_string)
                    });
                    let only_not_attempted = failed_count == 0
                        && restored_count == 0
                        && !results.is_empty()
                        && not_attempted_count == results.len();
                    let has_failure = failed_count > 0
                        || (restored_count == 0 && !results.is_empty() && !only_not_attempted);
                    self.local_pages.update(cx, |lp, cx| {
                        let m = &mut lp.model.maintenance;
                        m.tag_writer_busy = false;
                        m.tag_writer_results = rows;
                        apply_journal_summary(m, journal);
                        if has_failure {
                            let detail = first_failure
                                .map(|msg| format!("：{msg}"))
                                .unwrap_or_default();
                            m.status_notice = None;
                            m.error = Some(if restored_count > 0 {
                                format!(
                                    "标签回滚部分失败：已恢复 {restored_count} 个，失败 {failed_count} 个{detail}"
                                )
                            } else {
                                format!(
                                    "标签回滚失败（{} 个文件未恢复）{detail}",
                                    failed_count.max(results.len())
                                )
                            });
                        } else if only_not_attempted {
                            m.status_notice = Some(
                                "已恢复未开始写入的中断事务，标签写入已解锁".to_string(),
                            );
                            m.error = None;
                        } else {
                            m.status_notice =
                                Some(format!("已从备份恢复 {restored_count} 个音频文件标签"));
                            m.error = None;
                        }
                        cx.notify();
                    });
                    if restored_count > 0 {
                        self.refresh_library(cx);
                    }
                    if !has_failure && (restored_count > 0 || only_not_attempted) {
                        self.load_batch_tag_tracks_async(cx);
                    }
                }
                Err(err) => {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.maintenance.tag_writer_busy = false;
                        lp.model.maintenance.error = Some(format!("撤销标签写入失败：{err}"));
                        cx.notify();
                    });
                }
            },
            MaintenanceEvent::TagJournalCleared(result) => match result {
                Ok(()) => {
                    self.local_pages.update(cx, |lp, cx| {
                        apply_journal_summary(&mut lp.model.maintenance, None);
                        lp.model.maintenance.status_notice = Some("已清理标签写入备份日志".to_string());
                        lp.model.maintenance.error = None;
                        cx.notify();
                    });
                }
                Err(err) => {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.maintenance.error = Some(format!("清理备份日志失败：{err}"));
                        cx.notify();
                    });
                }
            },
            MaintenanceEvent::RepairablePlaylistsLoaded(result) => match result {
                Ok(list) => {
                    let items: Vec<RepairablePlaylistItem> =
                        list.into_iter().map(project_repairable_playlist).collect();
                    self.local_pages.update(cx, |lp, cx| {
                        let m = &mut lp.model.maintenance;
                        if m.playlist_repair_target_id.is_none() {
                            m.playlist_repair_target_id = items.first().map(|i| i.id.clone());
                        }
                        m.playlist_repair_candidates = items;
                        cx.notify();
                    });
                }
                Err(err) => {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.maintenance.error = Some(format!("扫描待修复歌单失败：{err}"));
                        cx.notify();
                    });
                }
            },
            MaintenanceEvent::RepairFolderPickerFinished(result) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.playlist_repair_picker_pending = false;
                    if let Err(error) = &result {
                        lp.model.maintenance.playlist_action_notice = Some(error.clone());
                    }
                    cx.notify();
                });
                if let Err(error) = result {
                    push_event(&self.event_queue, AppEvent::RuntimeError(error));
                }
            }
            MaintenanceEvent::RepairFolderPicked {
                playlist_id,
                folder,
            } => {
                let folder_str = folder.to_string_lossy().into_owned();
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.playlist_repair_target_id = Some(playlist_id.clone());
                    lp.model.maintenance.playlist_repair_folder = folder_str.clone();
                    cx.notify();
                });
                self.run_repair_preview_async(playlist_id, folder_str, cx);
            }
            MaintenanceEvent::RepairPreviewReady(result) => match result {
                Ok(plan) => {
                    let preview = project_repair_preview(&plan);
                    let notice = format!(
                        "预览完成：可修复 {} 首 · 歧义 {} 首 · 未解决 {} 首",
                        preview.relocations.len(),
                        preview.ambiguous_count,
                        preview.unresolved_count
                    );
                    self.local_domain.maintenance.pending_repair_plan = Some(plan);
                    self.local_pages.update(cx, |lp, cx| {
                        let m = &mut lp.model.maintenance;
                        m.playlist_repair_busy = false;
                        m.playlist_repair_preview = Some(preview);
                        m.playlist_action_notice = Some(notice);
                        m.error = None;
                        cx.notify();
                    });
                }
                Err(err) => {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.maintenance.playlist_repair_busy = false;
                        lp.model.maintenance.error = Some(format!("生成修复预览失败：{err}"));
                        cx.notify();
                    });
                }
            },
            MaintenanceEvent::RepairCommitted(result) => match result {
                Ok((repaired, unresolved, ambiguous)) => {
                    let notice = format!(
                        "已修复 {repaired} 首，未解决 {unresolved} 首，存在歧义 {ambiguous} 首"
                    );
                    self.local_pages.update(cx, |lp, cx| {
                        let m = &mut lp.model.maintenance;
                        m.playlist_repair_busy = false;
                        m.playlist_repair_preview = None;
                        m.playlist_action_notice = Some(notice);
                        m.error = None;
                        cx.notify();
                    });
                    self.refresh_playlist_shelf(cx);
                    self.refresh_library_view(cx);
                    self.load_repairable_playlists_async(cx);
                }
                Err(err) => {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.maintenance.playlist_repair_busy = false;
                        lp.model.maintenance.error = Some(format!("应用歌单修复失败：{err}"));
                        cx.notify();
                    });
                }
            },
            MaintenanceEvent::PlaylistActionFinished { refresh, result } => {
                match result {
                    Ok(notice) => {
                        self.local_pages.update(cx, |lp, cx| {
                            lp.model.maintenance.playlist_action_notice = Some(notice);
                            lp.model.maintenance.error = None;
                            cx.notify();
                        });
                        if refresh {
                            self.refresh_playlist_shelf(cx);
                            self.refresh_library_view(cx);
                        }
                    }
                    Err(err) => {
                        self.report_error(err.clone(), cx);
                        self.local_pages.update(cx, |lp, cx| {
                            lp.model.maintenance.error = Some(err);
                            cx.notify();
                        });
                    }
                }
            }
            MaintenanceEvent::ManualPlaylistExportFinished { playlist_id, result } => {
                self.local_domain.maintenance.manual_export_pending = false;
                let active = self.local_pages.read(cx).model.selected_playlist.as_ref()
                    .is_some_and(|playlist| playlist.id == playlist_id);
                let notice = match result {
                    Ok(Some(notice)) if active => notice,
                    Err(error) if active => error,
                    Err(error) => {
                        self.report_error(error, cx);
                        return;
                    }
                    // Cancelling the save dialog does not claim success or
                    // replace the inline history from the preceding action.
                    _ => return,
                };
                self.local_pages.update(cx, |page, cx| {
                    page.model.maintenance.playlist_action_notice = Some(notice);
                    cx.notify();
                });
            }
            MaintenanceEvent::IdentityInboxLoaded { seq, result } => {
                if seq < self.local_domain.maintenance.identity_seq {
                    return;
                }
                match result {
                    Ok(page) => {
                        let rows: Vec<IdentityInboxRowModel> =
                            page.items.into_iter().map(project_identity_row).collect();
                        self.local_pages.update(cx, |lp, cx| {
                            let m = &mut lp.model.maintenance;
                            m.identity_inbox_loading = false;
                            m.identity_inbox_total = page.total;
                            m.identity_inbox_offset = page.offset;
                            m.identity_inbox_items = rows;
                            m.error = None;
                            cx.notify();
                        });
                    }
                    Err(err) => {
                        self.local_pages.update(cx, |lp, cx| {
                            lp.model.maintenance.identity_inbox_loading = false;
                            lp.model.maintenance.error = Some(format!("加载身份复核收件箱失败：{err}"));
                            cx.notify();
                        });
                    }
                }
                self.sync_maintenance_to_dialog(cx);
            }
            MaintenanceEvent::EnrichmentStopped(result) => {
                match result {
                    Ok(report) => {
                        let status = self
                            .runtime
                            .as_ref()
                            .and_then(|rt| rt.auto_enrichment_status().ok());
                        let notice = if report.paused_automatic {
                            format!(
                                "已停止全部补全任务（取消 {} 项需求）并暂停自动补全",
                                report.cancelled_demands
                            )
                        } else {
                            format!(
                                "已停止全部补全任务（取消 {} 项需求）",
                                report.cancelled_demands
                            )
                        };
                        self.local_pages.update(cx, |lp, cx| {
                            let m = &mut lp.model.maintenance;
                            m.enrichment_stopping = false;
                            if let Some(st) = &status {
                                m.auto_new_imports = st.new_imports;
                                m.auto_history = st.history;
                                m.active_enrichment_jobs = st.active_jobs;
                            }
                            m.status_notice = Some(notice);
                            m.error = None;
                            cx.notify();
                        });
                        self.refresh_settings_projection();
                    }
                    Err(err) => {
                        self.local_pages.update(cx, |lp, cx| {
                            lp.model.maintenance.enrichment_stopping = false;
                            lp.model.maintenance.error = Some(format!("停止补全任务失败：{err}"));
                            cx.notify();
                        });
                    }
                }
                self.sync_maintenance_to_dialog(cx);
            }
            MaintenanceEvent::AutoEnrichmentUpdated(result) => {
                match result {
                    Ok(status) => {
                        self.local_pages.update(cx, |lp, cx| {
                            let m = &mut lp.model.maintenance;
                            m.auto_new_imports = status.new_imports;
                            m.auto_history = status.history;
                            m.active_enrichment_jobs = status.active_jobs;
                            m.error = None;
                            cx.notify();
                        });
                        self.refresh_settings_projection();
                    }
                    Err(err) => {
                        if let Some(rt) = &self.runtime
                            && let Ok(status) = rt.auto_enrichment_status()
                        {
                            self.local_pages.update(cx, |lp, _| {
                                lp.model.maintenance.auto_new_imports = status.new_imports;
                                lp.model.maintenance.auto_history = status.history;
                                lp.model.maintenance.active_enrichment_jobs = status.active_jobs;
                            });
                        }
                        self.local_pages.update(cx, |lp, cx| {
                            lp.model.maintenance.error = Some(format!("更新自动补全开关失败：{err}"));
                            cx.notify();
                        });
                    }
                }
                self.sync_maintenance_to_dialog(cx);
            }
        }
        // A late health scan can complete while the user is editing a version.
        // Its feedback belongs to health, not whichever tab happens to be open.
        let current = &self.local_pages.read(cx).model.maintenance;
        let changed_notice = previous.0 != current.status_notice;
        let changed_error = previous.1 != current.error;
        if changed_notice || changed_error {
            self.dialogs_host.update(cx, |h, cx| {
                if changed_notice { h.model.maintenance.notice_section = section.map(str::to_owned); }
                if changed_error { h.model.maintenance.error_section = section.map(str::to_owned); }
                cx.notify();
            });
        }
    }

    // -------------------------------------------------------------------------
    // Exhaustive MaintenanceAction Handler (ZERO wildcards!)
    // -------------------------------------------------------------------------

    pub(super) fn handle_maintenance_action(
        &mut self,
        action: MaintenanceAction,
        cx: &mut Context<Self>,
    ) {
        match action {
            // Tool selection & navigation
            MaintenanceAction::OpenTool(tool) => self.open_maintenance_tool(tool, cx),
            MaintenanceAction::OpenInbox => self.open_inbox_dialog(cx),
            MaintenanceAction::OpenLoudness => self.open_loudness_dialog(cx),
            MaintenanceAction::AnalyzeSelected|MaintenanceAction::EditSelectedTags => {
                let ids=self.resolve_selected_tracks(cx).into_iter().filter(|r|r.source=="local"&&!r.portable_path.is_empty()).map(|r|r.id).collect::<Vec<_>>();
                if ids.is_empty(){return}
                if matches!(action,MaintenanceAction::AnalyzeSelected){self.open_loudness_scope(Some(ids),cx);}
                else{
                    self.local_pages.update(cx,|p,cx|{p.model.maintenance.tag_writer_selected_ids=ids;p.model.maintenance.tag_writer_results.clear();cx.notify();});
                    self.open_maintenance_tool(MaintenanceTool::TagWriter,cx);
                }
            }
            MaintenanceAction::Refresh => {
                self.refresh_library(cx);
                let tool = self.local_pages.read(cx).model.maintenance.active_tool;
                self.kick_initial_tool_load(tool, cx);
            }

            // Library Inbox
            MaintenanceAction::RefreshInbox => self.load_inbox_async(cx),
            MaintenanceAction::SetInboxTab(tab) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.inbox_tab = tab;
                    cx.notify();
                });
                self.sync_maintenance_to_dialog(cx);
            }
            MaintenanceAction::SetInboxStatusFilter(status) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.inbox_status_filter = status;
                    cx.notify();
                });
                self.sync_maintenance_to_dialog(cx);
            }
            MaintenanceAction::SetInboxDecision {
                issue_key,
                fingerprint,
                status,
            } => self.set_inbox_decision_async(issue_key, fingerprint, status, cx),
            MaintenanceAction::ClearIgnoredInbox => self.clear_ignored_inbox_async(cx),

            // Library Health
            MaintenanceAction::ScanHealth => self.scan_health_async(cx),
            MaintenanceAction::SetHealthCategory(cat) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.health_category_filter = cat;
                    lp.model.maintenance.health_page = 0;
                    cx.notify();
                });
            }
            MaintenanceAction::SetHealthState(state) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.health_state_filter = state;
                    lp.model.maintenance.health_page = 0;
                    cx.notify();
                });
            }
            MaintenanceAction::SetHealthPage(page) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.health_page = page;
                    cx.notify();
                });
            }
            MaintenanceAction::RepairHealthMissing => self.repair_health_missing_async(cx),
            MaintenanceAction::OpenHealthTrackTagWriter(track_id) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.tag_writer_selected_ids = vec![track_id];
                    lp.model.maintenance.tag_writer_results.clear();
                    cx.notify();
                });
                self.open_maintenance_tool(MaintenanceTool::TagWriter, cx);
            }

            // Offline Library Loudness
            MaintenanceAction::SetLoudnessMode(mode) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.loudness_mode = mode;
                    cx.notify();
                });
                self.sync_maintenance_to_dialog(cx);
                if self.local_domain.maintenance.loudness_cancel.is_none() {
                    self.preview_loudness_plan_async(cx);
                }
            }
            MaintenanceAction::ToggleLoudnessWriteTags => {
                // `local_pages/maintenance.rs` already flipped `loudness_write_tags` inside its
                // `cx.listener` before dispatching; mirror cleanly to `dialogs_host` without double-toggling.
                self.sync_maintenance_to_dialog(cx);
            }
            MaintenanceAction::StartLoudnessScan => self.start_loudness_scan_async(cx),
            MaintenanceAction::StopLoudnessScan => self.stop_loudness_scan(cx),
            MaintenanceAction::ClearLoudnessCache => self.clear_loudness_cache_async(cx),

            // Duplicate Detection
            MaintenanceAction::ScanDuplicates => self.scan_duplicates_async(cx),
            MaintenanceAction::ExcludeDuplicate {
                track_id,
                file_path,
            } => self.exclude_duplicate_async(track_id, file_path, cx),
            MaintenanceAction::IgnoreDuplicateGroup {
                group_id,
                fingerprint,
            } => self.ignore_duplicate_group_async(group_id, fingerprint, cx),

            // Batch Tag Writer & Rollback Journal
            MaintenanceAction::LoadBatchTagTracks => self.load_batch_tag_tracks_async(cx),
            MaintenanceAction::ToggleBatchTagTrack(_track_id) => {
                // `local_pages/maintenance.rs` already toggled the track ID inside its `cx.listener`.
                self.local_pages.update(cx, |_, cx| cx.notify());
            }
            MaintenanceAction::SelectAllBatchTagTracks(select_all) => {
                self.local_pages.update(cx, |lp, cx| {
                    let m = &mut lp.model.maintenance;
                    if select_all {
                        m.tag_writer_selected_ids =
                            m.tag_writer_tracks.iter().map(|t| t.track_id.clone()).collect();
                    } else {
                        m.tag_writer_selected_ids.clear();
                    }
                    cx.notify();
                });
            }
            MaintenanceAction::SetTagDraftField { field, value } => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.apply_tag_draft_field(&field, value);
                    cx.notify();
                });
            }
            MaintenanceAction::ApplyBatchTags => self.apply_batch_tags_async(cx),
            MaintenanceAction::InspectTagJournal => self.inspect_tag_journal_async(cx),
            MaintenanceAction::UndoLastTagBatch => self.undo_last_tag_batch_async(cx),
            MaintenanceAction::ClearTagJournal => self.clear_tag_journal_async(cx),

            // Playlist Repair, Export & Lifecycle
            MaintenanceAction::OpenPlaylistRepair { playlist_id } => {
                self.local_domain.maintenance.pending_repair_plan = None;
                self.local_pages.update(cx, |lp, cx| {
                    let m = &mut lp.model.maintenance;
                    m.playlist_repair_open = true;
                    m.playlist_repair_target_id = playlist_id.or_else(|| {
                        m.playlist_repair_candidates
                            .first()
                            .map(|c| c.id.clone())
                    });
                    m.playlist_repair_preview = None;
                    m.playlist_action_notice = None;
                    m.error = None;
                    cx.notify();
                });
                self.load_repairable_playlists_async(cx);
            }
            MaintenanceAction::ClosePlaylistRepair => {
                self.local_domain.maintenance.pending_repair_plan = None;
                self.local_pages.update(cx, |lp, cx| {
                    let m = &mut lp.model.maintenance;
                    m.playlist_repair_open = false;
                    m.playlist_repair_preview = None;
                    cx.notify();
                });
            }
            MaintenanceAction::SelectRepairPlaylist(id) => {
                self.local_domain.maintenance.pending_repair_plan = None;
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.playlist_repair_target_id = Some(id);
                    lp.model.maintenance.playlist_repair_preview = None;
                    cx.notify();
                });
            }
            MaintenanceAction::SetRepairFolderInput(folder) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.playlist_repair_folder = folder;
                    cx.notify();
                });
            }
            MaintenanceAction::PickRepairFolder { playlist_id } => {
                self.pick_repair_folder_async(playlist_id, cx);
            }
            MaintenanceAction::RunRepairPreview {
                playlist_id,
                folder,
            } => self.run_repair_preview_async(playlist_id, folder, cx),
            MaintenanceAction::CommitPlaylistRepair => self.commit_playlist_repair_async(cx),
            MaintenanceAction::SetPlaylistExportFormat(fmt) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.playlist_export_format = fmt;
                    cx.notify();
                });
            }
            MaintenanceAction::ExportPlaylist {
                playlist_id,
                format,
            } => self.export_playlist_async(playlist_id, format, false, cx),
            MaintenanceAction::ExportManualPlaylist {
                playlist_id,
                format,
            } => self.export_playlist_async(playlist_id, format, true, cx),
            MaintenanceAction::PickPlaylistCover { playlist_id } => {
                self.pick_playlist_cover_async(playlist_id, cx);
            }
            MaintenanceAction::ImportPlaylistFile { playlist_id } => {
                self.import_playlist_file_async(playlist_id, cx);
            }

            // F9 Identity Review Inbox & Auto-Enrichment Controls
            MaintenanceAction::RefreshIdentityInbox => self.load_identity_inbox_async(cx),
            MaintenanceAction::SetIdentityInboxKind(kind) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.identity_inbox_kind = kind;
                    lp.model.maintenance.identity_inbox_offset = 0;
                    cx.notify();
                });
                self.sync_maintenance_to_dialog(cx);
                self.load_identity_inbox_async(cx);
            }
            MaintenanceAction::ToggleIdentityInboxUnresolved => {
                // `local_pages/maintenance.rs` already toggled `identity_inbox_unresolved_only` in `cx.listener`.
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.identity_inbox_offset = 0;
                    cx.notify();
                });
                self.sync_maintenance_to_dialog(cx);
                self.load_identity_inbox_async(cx);
            }
            MaintenanceAction::SetIdentityInboxOffset(offset) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.identity_inbox_offset = offset;
                    cx.notify();
                });
                self.load_identity_inbox_async(cx);
            }
            MaintenanceAction::OpenIdentityInboxEntity(entity_id) => {
                self.open_archive_identity_entity(entity_id, cx);
            }
            MaintenanceAction::StopAllEnrichment { pause_automatic } => {
                self.stop_all_enrichment_async(pause_automatic, cx);
            }
            MaintenanceAction::ToggleAutoNewImports => {
                // `local_pages/maintenance.rs` already flipped `auto_new_imports` in `cx.listener`.
                let desired = self.local_pages.read(cx).model.maintenance.auto_new_imports;
                self.set_auto_enrichment_async(Some(desired), None, cx);
            }
            MaintenanceAction::ToggleAutoHistory => {
                // `local_pages/maintenance.rs` already flipped `auto_history` in `cx.listener`.
                let desired = self.local_pages.read(cx).model.maintenance.auto_history;
                self.set_auto_enrichment_async(None, Some(desired), cx);
            }

            // F11 Recent Playback
            MaintenanceAction::RecentPlayAll { track_ids } => {
                self.play_recent_tracks(&track_ids, None, PlaybackOrderMode::ListLoop, cx);
            }
            MaintenanceAction::RecentShuffle { track_ids } => {
                self.play_recent_tracks(&track_ids, None, PlaybackOrderMode::Shuffle, cx);
            }
            MaintenanceAction::RecentPlayTrack {
                track_id,
                track_ids,
            } => {
                self.play_recent_tracks(
                    &track_ids,
                    Some(&track_id),
                    PlaybackOrderMode::Sequential,
                    cx,
                );
            }
            MaintenanceAction::RecentSetSearch(query) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.recent_search_query = query;
                    cx.notify();
                });
            }
            MaintenanceAction::RecentSetProvider(provider) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.recent_provider_filter = provider;
                    cx.notify();
                });
            }
            MaintenanceAction::RecentSetFormatFilter(format) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.recent_format_filter = format;
                    cx.notify();
                });
            }
            MaintenanceAction::RecentClearFilters => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.recent_search_query.clear();
                    lp.model.maintenance.recent_provider_filter = "all".to_string();
                    lp.model.maintenance.recent_format_filter = "all".to_string();
                    cx.notify();
                });
            }
        }
    }

    // -------------------------------------------------------------------------
    // Exhaustive MaintenanceDialogAction Handler (ZERO wildcards!)
    // -------------------------------------------------------------------------

    pub(super) fn handle_maintenance_dialog_action(
        &mut self,
        action: MaintenanceDialogAction,
        cx: &mut Context<Self>,
    ) {
        match action {
            MaintenanceDialogAction::HealthIdentity(intent)=>{
                if let Some(panel)=self.dialogs_host.read(cx).library_health.clone(){panel.update(cx,|p,cx|p.identity_action(intent,cx));}
            },
            MaintenanceDialogAction::HealthArchive(action)=>{
                if let Some(panel)=self.dialogs_host.read(cx).library_health.clone(){panel.update(cx,|p,cx|p.archive_action(action,cx));}
            },
            MaintenanceDialogAction::HealthTrack(id,revision)=>self.open_health_file_tags(id,revision,cx),
            MaintenanceDialogAction::Files(action) => self.handle_inbox_files(action, cx),
            MaintenanceDialogAction::RefreshInbox => self.load_inbox_async(cx),
            MaintenanceDialogAction::SetInboxDecision { issue_key, status } => {
                let fingerprint = self
                    .local_pages
                    .read(cx)
                    .model
                    .maintenance
                    .inbox_items
                    .iter()
                    .find(|row| row.issue_key == issue_key)
                    .map(|row| row.fingerprint.clone())
                    .unwrap_or_default();
                self.set_inbox_decision_async(issue_key, fingerprint, status, cx);
            }
            MaintenanceDialogAction::SetInboxDecisionWithFingerprint {
                issue_key,
                fingerprint,
                status,
            } => self.set_inbox_decision_async(issue_key, fingerprint, status, cx),
            MaintenanceDialogAction::ClearIgnoredInbox => self.clear_ignored_inbox_async(cx),
            MaintenanceDialogAction::SetInboxSection(section) => {
                if section == self.dialogs_host.read(cx).model.maintenance.active_section { return; }
                if section == "health" { self.mount_library_health(cx); }
                else { self.dialogs_host.update(cx, |dh, _| dh.library_health = None); }
                if section=="versions" {self.open_inbox_versions(cx);return;}
                self.leave_inbox_versions_section(cx);
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.maintenance.active_section = section.clone();
                    cx.notify();
                });
                match section.as_str() {
                    "genres"=>{},
                    "health" => {},
                    "files" => self.ensure_inbox_files(cx),
                    "metadata" => self.load_identity_inbox_async(cx),
                    _ => {
                        if self
                            .local_pages
                            .read(cx)
                            .model
                            .maintenance
                            .inbox_items
                            .is_empty()
                        {
                            self.load_inbox_async(cx);
                        }
                    }
                }
            }
            MaintenanceDialogAction::SetInboxKindFilter(kind) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.inbox_tab = kind;
                    cx.notify();
                });
                self.sync_maintenance_to_dialog(cx);
            }
            MaintenanceDialogAction::SetInboxStatusFilter(status) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.inbox_status_filter = status;
                    cx.notify();
                });
                self.sync_maintenance_to_dialog(cx);
            }
            MaintenanceDialogAction::ScanHealth => self.scan_health_async(cx),
            MaintenanceDialogAction::RepairHealthMissing => self.repair_health_missing_async(cx),
            MaintenanceDialogAction::ScanDuplicates => self.scan_duplicates_async(cx),
            MaintenanceDialogAction::ExcludeDuplicate {
                track_id,
                file_path,
            } => self.exclude_duplicate_async(track_id, file_path, cx),
            MaintenanceDialogAction::RefreshIdentityInbox => self.load_identity_inbox_async(cx),
            MaintenanceDialogAction::SetIdentityInboxKind(kind) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.identity_inbox_kind = kind;
                    lp.model.maintenance.identity_inbox_offset = 0;
                    cx.notify();
                });
                self.sync_maintenance_to_dialog(cx);
                self.load_identity_inbox_async(cx);
            }
            MaintenanceDialogAction::ToggleIdentityInboxUnresolved => {
                // `dialogs/maintenance.rs` already flipped `identity_inbox_unresolved_only` in `cx.listener`.
                let desired = self
                    .dialogs_host
                    .read(cx)
                    .model
                    .maintenance
                    .identity_inbox_unresolved_only;
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.identity_inbox_unresolved_only = desired;
                    lp.model.maintenance.identity_inbox_offset = 0;
                    cx.notify();
                });
                self.sync_maintenance_to_dialog(cx);
                self.load_identity_inbox_async(cx);
            }
            MaintenanceDialogAction::OpenIdentityEntity(entity_id) => {
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.active_dialog = None;
                    cx.notify();
                });
                self.open_archive_identity_entity(entity_id, cx);
            }
            MaintenanceDialogAction::OpenMaintenanceWorkspace(tool) => {
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.active_dialog = None;
                    cx.notify();
                });
                self.open_maintenance_tool(tool, cx);
            }
            MaintenanceDialogAction::SetLoudnessMode(mode) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.loudness_mode = mode;
                    cx.notify();
                });
                self.reset_idle_loudness_results(cx);
                self.sync_maintenance_to_dialog(cx);
                if self.local_domain.maintenance.loudness_cancel.is_none() {
                    self.preview_loudness_plan_async(cx);
                }
            }
            MaintenanceDialogAction::ToggleLoudnessWriteTags => {
                // `dialogs/maintenance.rs` already flipped `loudness_write_tags` in `cx.listener`.
                let desired = self
                    .dialogs_host
                    .read(cx)
                    .model
                    .maintenance
                    .loudness_write_tags;
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.loudness_write_tags = desired;
                    cx.notify();
                });
                self.reset_idle_loudness_results(cx);
                self.sync_maintenance_to_dialog(cx);
            }
            MaintenanceDialogAction::ScanLoudness { write_tags } => {
                self.local_pages.update(cx, |lp, _| {
                    lp.model.maintenance.loudness_write_tags = write_tags;
                });
                self.start_loudness_scan_async(cx);
            }
            MaintenanceDialogAction::StopLoudnessScan => self.stop_loudness_scan(cx),
            MaintenanceDialogAction::ClearLoudnessCache => self.clear_loudness_cache_async(cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use twilight_core::{
        ListeningEventInput, TwilightRuntime, TwilightRuntimeConfig,
        twilight_db::library::{TrackInput, upsert_tracks},
    };

    #[test]
    fn finite_opt_strips_non_finite_loudness_values() {
        assert_eq!(finite_opt(Some(-14.2)), Some(-14.2));
        assert_eq!(finite_opt(Some(f64::NAN)), None);
        assert_eq!(finite_opt(Some(f64::INFINITY)), None);
        assert_eq!(finite_opt(Some(f64::NEG_INFINITY)), None);
        assert_eq!(finite_opt(None), None);

        let row = project_loudness_row(&LoudnessItemReport {
            track_id: "t-1".into(),
            file_key: "k-1".into(),
            file_path: "D:/music/silent.wav".into(),
            title: "Silent Track".into(),
            artist: "Silent Artist".into(),
            album: "Silent Album".into(),
            status: LoudnessItemStatus::Skipped,
            integrated_lufs: Some(f64::NEG_INFINITY),
            true_peak_dbtp: Some(f64::NAN),
            replaygain_track_db: Some(f64::INFINITY),
            replaygain_album_db: Some(-3.5),
            dynamic_range: None,
            reason: Some("silent".into()),
        });
        assert_eq!(row.integrated_lufs, None);
        assert_eq!(row.true_peak_dbtp, None);
        assert_eq!(row.replaygain_track_db, None);
        assert_eq!(row.replaygain_album_db, Some(-3.5));
    }

    #[test]
    fn sync_dialog_from_workspace_mirrors_all_domains_and_preserves_active_section() {
        let mut ws = MaintenanceModel::default();
        ws.inbox_pending_count = 7;
        ws.inbox_tab = "tags".into();
        ws.inbox_status_filter = "ignored".into();
        ws.inbox_revision = 42;
        ws.inbox_ignored_count = 3;
        ws.inbox_done_count = 5;
        ws.health_issue_count = 11;
        ws.health_missing_count = 2;
        ws.health_tag_gap_count = 4;
        ws.health_cover_gap_count = 5;
        ws.duplicate_group_count = 2;
        ws.identity_inbox_kind = "album_project".into();
        ws.identity_inbox_unresolved_only = false;
        ws.identity_inbox_total = 4;
        ws.loudness_running = true;
        ws.loudness_mode = "album".into();
        ws.loudness_write_tags = true;
        ws.loudness_completed = 3;
        ws.loudness_total = 10;
        ws.loudness_measured = 2;
        ws.loudness_cached = 1;
        ws.loudness_current_title = "Ambient Zero".into();
        ws.status_notice = Some("Scanning...".into());
        ws.error = Some("Sample error".into());

        let mut dlg = MaintenanceDialogModel::default();
        dlg.active_section = "files".into();

        sync_dialog_from_workspace(&ws, &mut dlg);

        assert_eq!(dlg.active_section, "files", "active_section must be preserved");
        assert_eq!(dlg.inbox_pending_count, 7);
        assert_eq!(dlg.inbox_kind_filter, "tags");
        assert_eq!(dlg.inbox_status_filter, "ignored");
        assert_eq!(dlg.inbox_revision, 42);
        assert_eq!(dlg.inbox_ignored_count, 3);
        assert_eq!(dlg.inbox_done_count, 5);
        assert_eq!(dlg.health_issue_count, 11);
        assert_eq!(dlg.health_missing_count, 2);
        assert_eq!(dlg.duplicate_group_count, 2);
        assert_eq!(dlg.identity_inbox_kind, "album_project");
        assert!(!dlg.identity_inbox_unresolved_only);
        assert_eq!(dlg.identity_inbox_total, 4);
        assert!(dlg.loudness_running);
        assert_eq!(dlg.loudness_mode, "album");
        assert!(dlg.loudness_write_tags);
        assert_eq!(dlg.loudness_completed, 3);
        assert_eq!(dlg.loudness_total, 10);
        assert_eq!(dlg.loudness_current_title, "Ambient Zero");
        assert_eq!(dlg.status_notice.as_deref(), Some("Scanning..."));
        assert_eq!(dlg.error, "Sample error");
    }

    #[test]
    fn resolve_recent_queue_items_resolves_local_and_streaming_snapshots() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = TwilightRuntimeConfig::isolated(dir.path(), None);
        let rt = TwilightRuntime::new(cfg).unwrap();

        upsert_tracks(
            rt.app().db(),
            &[TrackInput {
                id: "local-rec-1".into(),
                title: "Local Silent Track".into(),
                artist: "Local Artist".into(),
                album: "Local Album".into(),
                source: "local".into(),
                file_path: dir.path().join("silent.wav").to_string_lossy().into_owned(),
                duration: 180.0,
                ..Default::default()
            }],
        )
        .unwrap();

        let snap = serde_json::json!({
            "id": "ncm:998877",
            "title": "Streaming Echo",
            "artist": "Cloud Quartet",
            "album": "Online LP",
            "source": "ncm",
            "duration": 215.0,
            "format": "FLAC"
        })
        .to_string();
        rt.app()
            .stats()
            .record_playback_event(
                &ListeningEventInput {
                    stat_key: "ncm:998877".into(),
                    title: "Streaming Echo".into(),
                    artist: "Cloud Quartet".into(),
                    day_key: Some("2026-11-23".into()),
                    delta_seconds: 90.0,
                    delta_plays: 1,
                    delta_skips: 0,
                    delta_completions: 1,
                    played_at_ms: Some(1_795_000_000_000),
                    cover: None,
                    cover_source: None,
                },
                "ncm",
                "ncm:998877",
                Some(&snap),
            )
            .unwrap();

        let items = resolve_recent_queue_items(
            &rt,
            &[
                "local-rec-1".into(),
                "ncm:998877".into(),
                "nonexistent-id".into(),
                "   ".into(),
            ],
        );
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].track_id, "local-rec-1");
        assert!(items[0].snapshot_json.is_none());
        assert_eq!(items[1].track_id, "ncm:998877");
        let parsed: serde_json::Value =
            serde_json::from_str(items[1].snapshot_json.as_deref().unwrap()).unwrap();
        assert_eq!(parsed["title"], "Streaming Echo");
        assert_eq!(parsed["source"], "ncm");
    }

    #[test]
    fn batch_tag_rows_exclude_cue_dedup_paths_and_preserve_preselected_beyond_limit() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = TwilightRuntimeConfig::isolated(dir.path(), None);
        let rt = TwilightRuntime::new(cfg).unwrap();
        let db = rt.app().db();

        let mut inputs = Vec::new();
        for i in 1..=205 {
            inputs.push(TrackInput {
                id: format!("trk-{i:03}"),
                title: format!("Track {i}"),
                artist: "Artist".into(),
                album: "Album".into(),
                source: "local".into(),
                file_path: dir
                    .path()
                    .join(format!("track_{i:03}.wav"))
                    .to_string_lossy()
                    .into_owned(),
                duration: 10.0,
                ..Default::default()
            });
        }
        // Two CUE sub-tracks sharing one image + one duplicate physical path with different case/slashes.
        let cue_img = dir.path().join("album_image.flac").to_string_lossy().into_owned();
        inputs.push(TrackInput {
            id: "trk-cue-1".into(),
            title: "Cue 1".into(),
            source: "local".into(),
            file_path: cue_img.clone(),
            cue_start_sec: Some(0.0),
            cue_end_sec: Some(120.0),
            duration: 120.0,
            ..Default::default()
        });
        inputs.push(TrackInput {
            id: "trk-cue-2".into(),
            title: "Cue 2".into(),
            source: "local".into(),
            file_path: cue_img,
            cue_start_sec: Some(120.0),
            cue_end_sec: Some(240.0),
            duration: 120.0,
            ..Default::default()
        });
        let dup_path_upper = dir
            .path()
            .join("TRACK_001.WAV")
            .to_string_lossy()
            .replace('\\', "/");
        inputs.push(TrackInput {
            id: "trk-dup-path".into(),
            title: "Dup Path".into(),
            source: "local".into(),
            file_path: dup_path_upper,
            duration: 10.0,
            ..Default::default()
        });
        upsert_tracks(db, &inputs).unwrap();

        let rows = load_batch_tag_track_rows(
            db,
            &["trk-205".into(), "trk-cue-1".into(), "trk-dup-path".into()],
            200,
        )
        .unwrap();

        assert!(
            rows.iter().any(|r| r.track_id == "trk-205"),
            "preselected track #205 beyond 200-row window must be loaded"
        );
        assert!(
            !rows.iter().any(|r| r.track_id == "trk-cue-1" || r.track_id == "trk-cue-2"),
            "CUE sub-tracks must be excluded from batch tag writer list"
        );
        let track1_path_count = rows
            .iter()
            .filter(|r| normalize_tag_write_path_key(&r.file_path).ends_with("/track_001.wav"))
            .count();
        assert_eq!(
            track1_path_count, 1,
            "case-insensitive duplicate physical paths must be deduplicated"
        );

        // Also verify apply-time dedup helper collapses duplicate physical file paths.
        let mut tag_input = TagWriteInput::default();
        tag_input.album = TagFieldUpdate::Set("Normalized Album".into());
        let dup_ui_rows = vec![
            MaintenanceTagTrackRow {
                track_id: "a".into(),
                file_path: r"D:\Music\Same.flac".into(),
                ..Default::default()
            },
            MaintenanceTagTrackRow {
                track_id: "b".into(),
                file_path: "d:/music/same.FLAC".into(),
                ..Default::default()
            },
        ];
        let deduped = dedup_batch_tag_write_items(
            &dup_ui_rows,
            &["a".into(), "b".into()],
            &tag_input,
        );
        assert_eq!(deduped.len(), 1);
    }

    #[test]
    fn project_duplicate_groups_uses_ssot_fingerprint_and_resurfaces_on_member_change() {
        use twilight_core::twilight_media::duplicates::{
            DuplicateCandidate, DuplicateDetectionResult, DuplicateGroup,
        };

        let make_cand = |id: &str, path: &str| DuplicateCandidate {
            id: id.into(),
            file_path: path.into(),
            sub_track: None,
            cue_range: None,
            title: "Twin".into(),
            artist: "Duo".into(),
            album: "Mirror".into(),
            duration: 120.0,
            size: 1024,
            sample_rate: Some(44_100),
            bitrate: None,
            format: Some("WAV".into()),
            content_hash: Some("deadbeef".into()),
            audio_fingerprint: None,
        };

        let mut group = DuplicateGroup {
            key: "deadbeef".into(),
            kind: DuplicateEvidenceKind::ContentHash,
            confidence: DuplicateConfidence::Exact,
            items: vec![
                make_cand("t1", "D:/lib/a.wav"),
                make_cand("t2", "D:/lib/b.wav"),
            ],
        };
        let ssot_key = duplicate_group_inbox_issue_key(&format!("contentHash:{}", group.key));
        let ssot_fp = duplicate_group_inbox_fingerprint(&group);
        assert_eq!(ssot_fp.len(), 64);

        let report_two = DuplicateScanReport {
            total_tracks: 2,
            group_count: 1,
            duplicate_track_count: 2,
            hashed_count: 2,
            result: DuplicateDetectionResult {
                groups: vec![group.clone()],
                suggestions: Vec::new(),
                content_hash_unavailable_ids: Vec::new(),
            },
            plans: Vec::new(),
        };

        let mut ignored = HashMap::new();
        ignored.insert(ssot_key.clone(), ssot_fp.clone());
        assert!(
            project_duplicate_groups(&report_two, &ignored).is_empty(),
            "matching key + SSOT fingerprint must suppress ignored group"
        );

        // Adding a third member changes the fingerprint -> group must resurface!
        group.items.push(make_cand("t3", "D:/lib/c.wav"));
        let report_three = DuplicateScanReport {
            total_tracks: 3,
            group_count: 1,
            duplicate_track_count: 3,
            hashed_count: 3,
            result: DuplicateDetectionResult {
                groups: vec![group],
                suggestions: Vec::new(),
                content_hash_unavailable_ids: Vec::new(),
            },
            plans: Vec::new(),
        };
        let resurfaced = project_duplicate_groups(&report_three, &ignored);
        assert_eq!(resurfaced.len(), 1);
        assert_eq!(resurfaced[0].group_id, ssot_key);
        assert_ne!(resurfaced[0].fingerprint, ssot_fp);
        assert_eq!(resurfaced[0].fingerprint.len(), 64);
    }
}
