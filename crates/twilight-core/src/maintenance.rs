//! Library maintenance, safe audio tag-writer with watcher suppression and rollback journal,
//! Library Inbox, Library Health, 5-pass Duplicate Detection, offline EBU R128 Library Loudness,
//! and scratch-DB Playlist Repair orchestration.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tae::analysis::{AnalysisOutput, AnalysisPoolConfig, AnalysisPriority, AnalysisTask, AudioAnalysisPool};
use tae::types::{
    LIBRARY_LOUDNESS_ALGORITHM_VERSION, LoudnessAnalysisOptions, MAX_LOUDNESS_ALBUM_TRACKS,
    MAX_LOUDNESS_BATCH_TRACKS, R128_REFERENCE_LUFS, REPLAYGAIN2_REFERENCE_LUFS,
};
use twilight_db::identity::normalize_portable_library_path;
use twilight_db::inbox_store::{
    self, IdentityInboxQuery, InboxDecisionUpsert, InboxKind, InboxRevisionState, InboxStatus,
};
use twilight_db::library::{
    self, DuplicateCandidateRow, LoudnessTrackRow, TrackLoudnessUpdate,
};
pub use twilight_db::manual_documents::{
    MissingPlaylistEntry, PlaylistRepairIssue, PlaylistRepairPlan, PlaylistRepairRelocation,
    RepairMatchReason, RepairablePlaylistSummary,
};
use twilight_media::cue::CueRange;
use twilight_media::duplicates::{
    DuplicateActionPlan, DuplicateCandidate, DuplicateDetectionOptions, DuplicateDetectionResult,
    DuplicateEvidenceKind, DuplicateGroup, create_duplicate_action_plans, detect_duplicates,
};
use twilight_media::tag_writer::{
    MAX_TAG_MUTATION_ITEMS, ReplayGainTagWriteInput, ReplayGainTagWriteItem, TagFieldUpdate,
    TagOperationResult, TagOperationStatus, TagWriteBatchResult, TagWriteInput, TagWriteItem,
    TagWriteJournalSummary, clear_tag_write_journal as media_clear_tag_write_journal,
    read_tag_write_journal, recover_interrupted_tag_writes, restore_last_batch_from_journal,
    restore_tags_from_backup as media_restore_tags_from_backup,
    write_replaygain_tags_batch_with_rollback, write_tags_batch_with_rollback,
};

use crate::watcher::LibraryWatcherService;
use crate::{AppCore, CoreError, CoreResult};

#[derive(Debug, Clone)]
pub struct TrackTagWriteRequest {
    pub track_id: String,
    pub file_path: PathBuf,
    pub tags: TagWriteInput,
}

#[derive(Debug, Clone)]
pub struct TrackTagWriteReceipt {
    pub track_id: String,
    pub batch: TagWriteBatchResult,
    pub library_resynced: bool,
}

struct WatcherSuppressionGuard<'a> {
    watcher: &'a LibraryWatcherService,
    paths: Vec<PathBuf>,
}

impl<'a> WatcherSuppressionGuard<'a> {
    fn new(watcher: &'a LibraryWatcherService, paths: Vec<PathBuf>) -> Self {
        for path in &paths {
            watcher.suppress_path(path);
        }
        Self { watcher, paths }
    }
}

impl Drop for WatcherSuppressionGuard<'_> {
    fn drop(&mut self) {
        for path in &self.paths {
            self.watcher.unsuppress_path(path);
        }
    }
}

pub fn tag_backup_root(core: &AppCore) -> PathBuf {
    core.paths().data_dir.join("tag-backups")
}

pub fn write_track_tags(
    core: &AppCore,
    req: TrackTagWriteRequest,
) -> CoreResult<TrackTagWriteReceipt> {
    if req.track_id.trim().is_empty() {
        return Err(CoreError::invalid_arg("track_id cannot be empty"));
    }
    let item = TagWriteItem {
        file_path: req.file_path.clone(),
        tags: req.tags,
    };
    let batch = batch_write_tags(core, &[item])?;
    let mut library_resynced = false;
    if !batch.rolled_back
        && let Some(parent) = req.file_path.parent()
    {
        invalidate_physical_files_for_resync(core, std::slice::from_ref(&req.file_path));
        let _ = core.scan_directory(vec![parent.to_path_buf()], crate::ScanMode::Incremental);
        library_resynced = true;
    }
    Ok(TrackTagWriteReceipt {
        track_id: req.track_id,
        batch,
        library_resynced,
    })
}

pub fn batch_write_tags(
    core: &AppCore,
    items: &[TagWriteItem],
) -> CoreResult<TagWriteBatchResult> {
    batch_write_tags_with_backup_root(core.watcher(), &tag_backup_root(core), items)
}

pub fn batch_write_tags_with_backup_root(
    watcher: &LibraryWatcherService,
    backup_root: &Path,
    items: &[TagWriteItem],
) -> CoreResult<TagWriteBatchResult> {
    let paths: Vec<PathBuf> = items.iter().map(|i| i.file_path.clone()).collect();
    let _guard = WatcherSuppressionGuard::new(watcher, paths);
    Ok(write_tags_batch_with_rollback(backup_root, items)?)
}

pub fn restore_tag_journal(core: &AppCore) -> CoreResult<Option<TagWriteBatchResult>> {
    restore_tag_journal_at(&tag_backup_root(core))
}

pub fn restore_tag_journal_at(backup_root: &Path) -> CoreResult<Option<TagWriteBatchResult>> {
    Ok(recover_interrupted_tag_writes(backup_root)?)
}

pub fn restore_tags_from_backup(
    core: &AppCore,
    file_paths: &[PathBuf],
) -> CoreResult<Vec<TagOperationResult>> {
    let _guard = WatcherSuppressionGuard::new(core.watcher(), file_paths.to_vec());
    Ok(media_restore_tags_from_backup(&tag_backup_root(core), file_paths)?)
}

// =========================================================================
// F9 Metadata Enrichment Stop & Auto-Scheduler DTOs
// =========================================================================

/// Summary returned by [`crate::TwilightRuntime::stop_all_metadata_enrichment`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StopEnrichmentReport {
    pub cancelled_demands: usize,
    pub failed_demands: usize,
    pub paused_automatic: bool,
}

/// Snapshot of automatic metadata enrichment settings and live job count.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoEnrichmentStatus {
    pub new_imports: bool,
    pub history: bool,
    pub ncm_local_fallback: bool,
    pub setup: Option<String>,
    pub active_jobs: usize,
}

// =========================================================================
// Shared Maintenance Helpers
// =========================================================================

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn is_missing_tag_value(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "unknown" | "unknown artist" | "unknown album" | "未知" | "未知歌手" | "未知艺术家" | "未知专辑"
    )
}

fn sha256_hex_parts(prefix: &str, parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(prefix.as_bytes());
    for part in parts {
        hasher.update(b"\x1f");
        hasher.update(part.as_bytes());
    }
    let digest = hasher.finalize();
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn is_valid_sha256_hex(raw: &str) -> bool {
    raw.len() == 64 && raw.bytes().all(|b| b.is_ascii_hexdigit())
}

fn stream_file_sha256(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    Ok(out)
}

fn display_track_title(title: &str, file_path: &str, locale: crate::i18n::AppLocale) -> String {
    let trimmed = title.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    Path::new(file_path)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| crate::i18n::pick(locale, "未命名曲目", "Untitled Track"))
        .to_string()
}

fn display_track_subtitle(artist: &str, album: &str) -> String {
    match (artist.trim(), album.trim()) {
        ("", "") => String::new(),
        (a, "") => a.to_string(),
        ("", b) => b.to_string(),
        (a, b) => format!("{a} · {b}"),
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

fn duplicate_kind_label(
    kind: DuplicateEvidenceKind,
    locale: crate::i18n::AppLocale,
) -> &'static str {
    match kind {
        DuplicateEvidenceKind::Path => crate::i18n::pick(locale, "路径重复", "Duplicate path"),
        DuplicateEvidenceKind::ContentHash => crate::i18n::pick(
            locale,
            "文件内容完全相同",
            "Identical file contents",
        ),
        DuplicateEvidenceKind::AudioFingerprint => crate::i18n::pick(
            locale,
            "声学指纹高度一致",
            "Highly similar audio fingerprint",
        ),
        DuplicateEvidenceKind::MetadataCandidate => crate::i18n::pick(
            locale,
            "技术规格疑似重复",
            "Suspected technical duplicate",
        ),
        DuplicateEvidenceKind::LogicalTrack => crate::i18n::pick(
            locale,
            "逻辑曲目疑似重复",
            "Suspected logical track duplicate",
        ),
    }
}

/// Clears cached `mtime_ms` and `content_hash` for modified/restored paths so an incremental
/// directory rescan is guaranteed to re-read tags even when file size & millisecond mtime match.
fn invalidate_physical_files_for_resync(core: &AppCore, paths: &[PathBuf]) {
    if paths.is_empty() {
        return;
    }
    let pairs: Vec<(String, String)> = paths
        .iter()
        .map(|p| {
            let raw = p.to_string_lossy().to_string();
            let norm = normalize_portable_library_path(&raw);
            (norm, raw)
        })
        .collect();
    let _ = core.db().write(|tx| {
        let mut stmt = tx.prepare_cached(
            "UPDATE physical_files
             SET mtime_ms = 0, content_hash = NULL
             WHERE portable_path = ?1 OR abs_path = ?2",
        )?;
        for (norm, raw) in &pairs {
            stmt.execute(rusqlite::params![norm, raw])?;
        }
        Ok(())
    });
}

pub(crate) fn resync_modified_tag_paths(core: &AppCore, paths: &[PathBuf]) -> usize {
    if paths.is_empty() {
        return 0;
    }
    invalidate_physical_files_for_resync(core, paths);
    let mut dirs = BTreeSet::new();
    for path in paths {
        if let Some(parent) = path.parent()
            && parent.is_dir()
        {
            dirs.insert(parent.to_path_buf());
        }
    }
    if dirs.is_empty() {
        return 0;
    }
    let roots: Vec<PathBuf> = dirs.into_iter().collect();
    let count = roots.len();
    if core
        .scan_directory(roots, crate::ScanMode::Incremental)
        .is_ok()
    {
        count
    } else {
        0
    }
}

// =========================================================================
// 1. Library Inbox Service
// =========================================================================

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxKindCounts {
    pub all: usize,
    pub cover: usize,
    pub tags: usize,
    pub enrichment: usize,
    pub duplicate: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxIssueItem {
    pub issue_key: String,
    pub kind: InboxKind,
    pub fingerprint: String,
    pub status: InboxStatus,
    pub title: String,
    pub subtitle: String,
    pub entity_id: String,
    pub detail: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryInboxSnapshot {
    pub revision: i64,
    pub pending_total: usize,
    pub ignored_total: usize,
    pub done_total: usize,
    pub counts_by_kind: InboxKindCounts,
    pub items: Vec<InboxIssueItem>,
}

/// Canonical inbox `issue_key` for a duplicate group (idempotent if already prefixed).
pub fn duplicate_group_inbox_issue_key(group_id: &str) -> String {
    let trimmed = group_id.trim();
    if trimmed.starts_with("duplicate:") {
        trimmed.to_string()
    } else {
        format!("duplicate:{trimmed}")
    }
}

/// Canonical 64-char SHA-256 inbox fingerprint for a [`DuplicateGroup`] so inbox snapshots
/// and app controllers share one single source of truth.
pub fn duplicate_group_inbox_fingerprint(group: &DuplicateGroup) -> String {
    let mut member_parts: Vec<String> = group
        .items
        .iter()
        .map(|item| {
            format!(
                "{}|{}|{}|{}|{}|{}",
                item.id, item.file_path, item.size, item.title, item.artist, item.album
            )
        })
        .collect();
    member_parts.sort();
    let membership = member_parts.join("\n");
    let kind_key = duplicate_kind_key(group.kind);
    let len_str = group.items.len().to_string();
    sha256_hex_parts(
        "duplicate",
        &[&group.key, kind_key, &len_str, &membership],
    )
}

/// Aggregates all 4 Library Inbox categories (`Cover`, `Tags`, `Enrichment`, `Duplicate`),
/// merges persisted user decisions, and resets items whose content fingerprint changed back
/// to [`InboxStatus::Pending`].
pub fn build_inbox_snapshot(core: &AppCore) -> CoreResult<LibraryInboxSnapshot> {
    let locale = core.resolved_locale();
    let raw_health = library::query_library_health_rows(core.db())?;
    let decision_state = inbox_store::load_decisions(core.db())?;
    let mut items = Vec::new();

    // 1 & 2. Cover and Tags issues across local tracks.
    for track in &raw_health.tracks {
        let title = display_track_title(&track.title, &track.file_path, locale);
        let subtitle = display_track_subtitle(&track.artist, &track.album);
        let has_cover = track
            .cover_ref
            .as_deref()
            .is_some_and(|c| !c.trim().is_empty());

        if !has_cover {
            let issue_key = format!("cover:{}", track.id);
            let fingerprint = sha256_hex_parts(
                "cover",
                &[
                    &track.id,
                    &track.file_path,
                    &track.title,
                    &track.artist,
                    &track.album,
                    "missing",
                ],
            );
            items.push(InboxIssueItem {
                issue_key,
                kind: InboxKind::Cover,
                fingerprint,
                status: InboxStatus::Pending,
                title: title.clone(),
                subtitle: subtitle.clone(),
                entity_id: track.id.clone(),
                detail: crate::i18n::pick(
                    locale,
                    "当前曲库没有可用封面",
                    "No cover available in library",
                )
                .to_string(),
            });
        }

        let mut missing_fields = Vec::new();
        if is_missing_tag_value(&track.title) {
            missing_fields.push(crate::i18n::pick(locale, "标题缺失", "Missing title"));
        }
        if is_missing_tag_value(&track.artist) {
            missing_fields.push(crate::i18n::pick(locale, "歌手缺失", "Missing artist"));
        }
        if is_missing_tag_value(&track.album) {
            missing_fields.push(crate::i18n::pick(locale, "专辑缺失", "Missing album"));
        }
        if track.genre.trim().is_empty() {
            missing_fields.push(crate::i18n::pick(locale, "流派缺失", "Missing genre"));
        }
        if !missing_fields.is_empty() {
            let issue_key = format!("tags:{}", track.id);
            let fingerprint = sha256_hex_parts(
                "tags",
                &[
                    &track.id,
                    &track.file_path,
                    &track.title,
                    &track.artist,
                    &track.album,
                    &track.genre,
                ],
            );
            items.push(InboxIssueItem {
                issue_key,
                kind: InboxKind::Tags,
                fingerprint,
                status: InboxStatus::Pending,
                title,
                subtitle,
                entity_id: track.id.clone(),
                detail: missing_fields.join(crate::i18n::pick(locale, "；", "; ")),
            });
        }
    }

    // 3. Enrichment: unresolved identity candidates from `query_identity_inbox`.
    let mut offset = 0usize;
    const ENRICHMENT_PAGE_SIZE: usize = 100;
    const ENRICHMENT_MAX_ITEMS: usize = 500;
    loop {
        let page = inbox_store::query_identity_inbox(
            core.db(),
            &IdentityInboxQuery {
                kind: None,
                state: Some("candidate".to_string()),
                unresolved_only: true,
                offset,
                limit: ENRICHMENT_PAGE_SIZE,
            },
        )?;
        let fetched = page.items.len();
        for entry in page.items {
            let count_str = entry.candidate_count.to_string();
            let link_state = entry.link_state.as_deref().unwrap_or("");
            let issue_key = format!("enrichment:{}", entry.entity_id);
            let fingerprint = sha256_hex_parts(
                "enrichment",
                &[
                    &entry.entity_id,
                    &entry.kind,
                    &entry.name,
                    &entry.subtitle,
                    link_state,
                    &count_str,
                ],
            );
            let detail = match &entry.sample {
                Some(sample) if !sample.provider.trim().is_empty() => match locale {
                    crate::i18n::AppLocale::ZhCn => format!(
                        "{} 个待复核身份候选（{} · {}）",
                        entry.candidate_count, entry.kind, sample.provider
                    ),
                    crate::i18n::AppLocale::EnUs => format!(
                        "{} identity candidates to review ({} · {})",
                        entry.candidate_count, entry.kind, sample.provider
                    ),
                },
                _ => match locale {
                    crate::i18n::AppLocale::ZhCn => {
                        format!("{} 个待复核身份候选（{}）", entry.candidate_count, entry.kind)
                    }
                    crate::i18n::AppLocale::EnUs => {
                        format!(
                            "{} identity candidates to review ({})",
                            entry.candidate_count, entry.kind
                        )
                    }
                },
            };
            items.push(InboxIssueItem {
                issue_key,
                kind: InboxKind::Enrichment,
                fingerprint,
                status: InboxStatus::Pending,
                title: if entry.name.trim().is_empty() {
                    entry.entity_id.clone()
                } else {
                    entry.name
                },
                subtitle: entry.subtitle,
                entity_id: entry.entity_id,
                detail,
            });
        }
        offset += fetched;
        if fetched == 0 || offset >= page.total || offset >= ENRICHMENT_MAX_ITEMS {
            break;
        }
    }

    // 4. Duplicate: quick non-hashing scan (uses cached hashes + path/metadata/logical passes).
    let dup_report = scan_duplicates(
        core,
        DuplicateDetectionOptions {
            hash_concurrency: 2,
            compute_missing_hashes: false,
        },
    )?;
    for (idx, group) in dup_report.result.groups.iter().enumerate() {
        let kind_key = duplicate_kind_key(group.kind);
        let issue_key = duplicate_group_inbox_issue_key(&format!("{kind_key}:{}", group.key));
        let fingerprint = duplicate_group_inbox_fingerprint(group);
        let first = group.items.first();
        let title = first
            .map(|item| match locale {
                crate::i18n::AppLocale::ZhCn => format!(
                    "{}（{} 个候选）",
                    display_track_title(&item.title, &item.file_path, locale),
                    group.items.len()
                ),
                crate::i18n::AppLocale::EnUs => format!(
                    "{} ({} candidates)",
                    display_track_title(&item.title, &item.file_path, locale),
                    group.items.len()
                ),
            })
            .unwrap_or_else(|| match locale {
                crate::i18n::AppLocale::ZhCn => format!("重复组 #{}", idx + 1),
                crate::i18n::AppLocale::EnUs => format!("Duplicate group #{}", idx + 1),
            });
        let subtitle = first
            .map(|item| display_track_subtitle(&item.artist, &item.album))
            .unwrap_or_default();
        let entity_id = first.map(|item| item.id.clone()).unwrap_or_default();
        let detail = match locale {
            crate::i18n::AppLocale::ZhCn => format!(
                "第 {} 组 · {} · {} 个候选；仅供复核",
                idx + 1,
                duplicate_kind_label(group.kind, locale),
                group.items.len()
            ),
            crate::i18n::AppLocale::EnUs => format!(
                "Group {} · {} · {} candidates; review only",
                idx + 1,
                duplicate_kind_label(group.kind, locale),
                group.items.len()
            ),
        };
        items.push(InboxIssueItem {
            issue_key,
            kind: InboxKind::Duplicate,
            fingerprint,
            status: InboxStatus::Pending,
            title,
            subtitle,
            entity_id,
            detail,
        });
    }

    // Merge stored decisions (fingerprint mismatch automatically resets status to Pending).
    let mut pending_total = 0usize;
    let mut ignored_total = 0usize;
    let mut done_total = 0usize;
    let mut counts_by_kind = InboxKindCounts::default();

    for item in &mut items {
        if let Some(decision) = decision_state.decisions.get(&item.issue_key)
            && decision.fingerprint == item.fingerprint
        {
            item.status = decision.status;
        } else {
            item.status = InboxStatus::Pending;
        }
        match item.status {
            InboxStatus::Pending => {
                pending_total += 1;
                counts_by_kind.all += 1;
                match item.kind {
                    InboxKind::Cover => counts_by_kind.cover += 1,
                    InboxKind::Tags => counts_by_kind.tags += 1,
                    InboxKind::Enrichment => counts_by_kind.enrichment += 1,
                    InboxKind::Duplicate => counts_by_kind.duplicate += 1,
                }
            }
            InboxStatus::Ignored => ignored_total += 1,
            InboxStatus::Done => done_total += 1,
        }
    }

    Ok(LibraryInboxSnapshot {
        revision: decision_state.revision,
        pending_total,
        ignored_total,
        done_total,
        counts_by_kind,
        items,
    })
}

pub fn set_inbox_decision(
    core: &AppCore,
    expected_revision: Option<i64>,
    issue_key: String,
    fingerprint: String,
    status: InboxStatus,
) -> CoreResult<InboxRevisionState> {
    let now = now_epoch_ms();
    let current = inbox_store::load_decisions(core.db())?;
    let next_order = current
        .decisions
        .values()
        .map(|row| row.order_seq)
        .max()
        .unwrap_or(0)
        .saturating_add(1)
        .max(now);
    let upsert = InboxDecisionUpsert {
        issue_key,
        fingerprint,
        status,
        order_seq: next_order,
    };
    Ok(inbox_store::write_decisions(
        core.db(),
        expected_revision,
        &[upsert],
        &[],
        now,
    )?)
}

pub fn batch_set_inbox_decisions(
    core: &AppCore,
    expected_revision: Option<i64>,
    updates: &[InboxDecisionUpsert],
) -> CoreResult<InboxRevisionState> {
    let now = now_epoch_ms();
    Ok(inbox_store::write_decisions(
        core.db(),
        expected_revision,
        updates,
        &[],
        now,
    )?)
}

pub fn clear_ignored_inbox(
    core: &AppCore,
    expected_revision: Option<i64>,
) -> CoreResult<InboxRevisionState> {
    let now = now_epoch_ms();
    Ok(inbox_store::clear_ignored_decisions(
        core.db(),
        expected_revision,
        now,
    )?)
}

// =========================================================================
// 2. Library Health Service
// =========================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthCategory {
    MissingFile,
    TrackTags,
    TrackCover,
    TrackGenre,
    ArtistIdentity,
    ArtistName,
    ArtistImage,
    ArtistIntro,
    AlbumIdentity,
    AlbumIntro,
    ReleaseIdentity,
}

impl HealthCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MissingFile => "missing_file",
            Self::TrackTags => "track_tags",
            Self::TrackCover => "track_cover",
            Self::TrackGenre => "track_genre",
            Self::ArtistIdentity => "artist_identity",
            Self::ArtistName => "artist_name",
            Self::ArtistImage => "artist_image",
            Self::ArtistIntro => "artist_intro",
            Self::AlbumIdentity => "album_identity",
            Self::AlbumIntro => "album_intro",
            Self::ReleaseIdentity => "release_identity",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HealthIssueState {
    Ready,
    Processing,
    Review,
    Unavailable,
    Blocked,
    Failed,
    Manual,
}

impl HealthIssueState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Processing => "processing",
            Self::Review => "review",
            Self::Unavailable => "unavailable",
            Self::Blocked => "blocked",
            Self::Failed => "failed",
            Self::Manual => "manual",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthFinding {
    pub id: String,
    pub category: HealthCategory,
    pub state: HealthIssueState,
    pub entity_id: String,
    pub title: String,
    pub subtitle: String,
    pub detail: String,
    pub file_path: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryHealthReport {
    pub total_tracks: usize,
    pub total_issues: usize,
    pub missing_file_count: usize,
    pub tag_gap_count: usize,
    pub cover_gap_count: usize,
    pub genre_gap_count: usize,
    pub metadata_gap_count: usize,
    pub exclusion_count: usize,
    pub counts_by_category: BTreeMap<String, usize>,
    pub counts_by_state: BTreeMap<String, usize>,
    pub findings: Vec<HealthFinding>,
}

pub fn scan_library_health(core: &AppCore) -> CoreResult<LibraryHealthReport> {
    let locale = core.resolved_locale();
    let raw = library::query_library_health_rows(core.db())?;
    let mut findings = Vec::new();
    let mut missing_file_count = 0usize;
    let mut tag_gap_count = 0usize;
    let mut cover_gap_count = 0usize;
    let mut genre_gap_count = 0usize;
    let mut metadata_gap_count = 0usize;

    for track in &raw.tracks {
        let title = display_track_title(&track.title, &track.file_path, locale);
        let subtitle = display_track_subtitle(&track.artist, &track.album);
        let file_path_opt = (!track.file_path.trim().is_empty()).then(|| track.file_path.clone());

        let disk_missing = track.missing_since.is_some()
            || (!track.file_path.trim().is_empty() && !Path::new(&track.file_path).is_file());
        if disk_missing {
            missing_file_count += 1;
            findings.push(HealthFinding {
                id: format!("missing_file:{}", track.id),
                category: HealthCategory::MissingFile,
                state: HealthIssueState::Manual,
                entity_id: track.id.clone(),
                title: title.clone(),
                subtitle: subtitle.clone(),
                detail: match locale {
                    crate::i18n::AppLocale::ZhCn => {
                        format!("音频文件不存在或已被移动：{}", track.file_path)
                    }
                    crate::i18n::AppLocale::EnUs => {
                        format!("Audio file missing or moved: {}", track.file_path)
                    }
                },
                file_path: file_path_opt.clone(),
            });
        }

        let mut missing_tags = Vec::new();
        if is_missing_tag_value(&track.title) {
            missing_tags.push(crate::i18n::pick(locale, "标题", "Title"));
        }
        if is_missing_tag_value(&track.artist) {
            missing_tags.push(crate::i18n::pick(locale, "歌手", "Artist"));
        }
        if is_missing_tag_value(&track.album) {
            missing_tags.push(crate::i18n::pick(locale, "专辑", "Album"));
        }
        if !missing_tags.is_empty() {
            tag_gap_count += 1;
            findings.push(HealthFinding {
                id: format!("track_tags:{}", track.id),
                category: HealthCategory::TrackTags,
                state: HealthIssueState::Manual,
                entity_id: track.id.clone(),
                title: title.clone(),
                subtitle: subtitle.clone(),
                detail: match locale {
                    crate::i18n::AppLocale::ZhCn => {
                        format!("缺少基础标签：{}", missing_tags.join(" / "))
                    }
                    crate::i18n::AppLocale::EnUs => {
                        format!("Missing basic tags: {}", missing_tags.join(" / "))
                    }
                },
                file_path: file_path_opt.clone(),
            });
        }

        if track
            .cover_ref
            .as_deref()
            .is_none_or(|c| c.trim().is_empty())
        {
            cover_gap_count += 1;
            findings.push(HealthFinding {
                id: format!("track_cover:{}", track.id),
                category: HealthCategory::TrackCover,
                state: HealthIssueState::Manual,
                entity_id: track.id.clone(),
                title: title.clone(),
                subtitle: subtitle.clone(),
                detail: crate::i18n::pick(
                    locale,
                    "缺少内嵌或本地缓存封面",
                    "Missing embedded or locally cached cover",
                )
                .to_string(),
                file_path: file_path_opt.clone(),
            });
        }

        if track.genre.trim().is_empty() {
            genre_gap_count += 1;
            findings.push(HealthFinding {
                id: format!("track_genre:{}", track.id),
                category: HealthCategory::TrackGenre,
                state: HealthIssueState::Manual,
                entity_id: track.id.clone(),
                title,
                subtitle,
                detail: crate::i18n::pick(locale, "缺少流派标签", "Missing genre tag")
                    .to_string(),
                file_path: file_path_opt,
            });
        }
    }

    for entity in &raw.entities {
        let state = if entity.active_jobs > 0 {
            HealthIssueState::Processing
        } else if entity.pending_candidates > 0 {
            HealthIssueState::Review
        } else {
            HealthIssueState::Ready
        };
        let title = if entity.title.trim().is_empty() {
            entity.entity_id.clone()
        } else {
            entity.title.clone()
        };
        let subtitle = entity.artist.clone();

        let mut push_entity = |category: HealthCategory, detail: &str| {
            metadata_gap_count += 1;
            findings.push(HealthFinding {
                id: format!("{}:{}", category.as_str(), entity.entity_id),
                category,
                state,
                entity_id: entity.entity_id.clone(),
                title: title.clone(),
                subtitle: subtitle.clone(),
                detail: detail.to_string(),
                file_path: None,
            });
        };

        match entity.kind.as_str() {
            "artist" => {
                if !entity.has_confirmed_identity {
                    push_entity(
                        HealthCategory::ArtistIdentity,
                        crate::i18n::pick(
                            locale,
                            "艺术家尚未确认资料身份",
                            "Artist metadata identity not confirmed",
                        ),
                    );
                }
                if is_missing_tag_value(&entity.title) {
                    push_entity(
                        HealthCategory::ArtistName,
                        crate::i18n::pick(
                            locale,
                            "艺术家名称缺失或为占位值",
                            "Artist name is missing or a placeholder",
                        ),
                    );
                }
                if !entity.has_image {
                    push_entity(
                        HealthCategory::ArtistImage,
                        crate::i18n::pick(
                            locale,
                            "缺少艺术家头像/图片",
                            "Missing artist avatar/image",
                        ),
                    );
                }
                if !entity.has_intro {
                    push_entity(
                        HealthCategory::ArtistIntro,
                        crate::i18n::pick(locale, "缺少艺术家简介", "Missing artist biography"),
                    );
                }
            }
            "album_project" => {
                if !entity.has_confirmed_identity {
                    push_entity(
                        HealthCategory::AlbumIdentity,
                        crate::i18n::pick(
                            locale,
                            "专辑尚未确认资料身份",
                            "Album metadata identity not confirmed",
                        ),
                    );
                }
                if !entity.has_intro {
                    push_entity(
                        HealthCategory::AlbumIntro,
                        crate::i18n::pick(locale, "缺少专辑简介", "Missing album description"),
                    );
                }
            }
            "release" => {
                if !entity.has_confirmed_identity {
                    push_entity(
                        HealthCategory::ReleaseIdentity,
                        crate::i18n::pick(
                            locale,
                            "发行版尚未确认资料身份",
                            "Release metadata identity not confirmed",
                        ),
                    );
                }
            }
            _ => {}
        }
    }

    let mut counts_by_category = BTreeMap::new();
    let mut counts_by_state = BTreeMap::new();
    for finding in &findings {
        *counts_by_category
            .entry(finding.category.as_str().to_string())
            .or_insert(0) += 1;
        *counts_by_state
            .entry(finding.state.as_str().to_string())
            .or_insert(0) += 1;
    }

    Ok(LibraryHealthReport {
        total_tracks: raw.tracks.len(),
        total_issues: findings.len(),
        missing_file_count,
        tag_gap_count,
        cover_gap_count,
        genre_gap_count,
        metadata_gap_count,
        exclusion_count: raw.exclusion_count,
        counts_by_category,
        counts_by_state,
        findings,
    })
}

pub fn repair_health_missing_files(core: &AppCore, track_ids: &[String]) -> CoreResult<usize> {
    Ok(library::remove_missing_tracks(core.db(), track_ids)?)
}

// =========================================================================
// 3. Duplicate Detection Service
// =========================================================================

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateScanReport {
    pub total_tracks: usize,
    pub group_count: usize,
    pub duplicate_track_count: usize,
    pub hashed_count: usize,
    pub result: DuplicateDetectionResult,
    pub plans: Vec<DuplicateActionPlan>,
}

fn candidate_from_row(row: &DuplicateCandidateRow) -> DuplicateCandidate {
    let cue_range = row.cue_start_sec.map(|start_seconds| CueRange {
        start_seconds,
        end_seconds: row.cue_end_sec,
        pregap_seconds: 0.0,
        source_pregap_seconds: 0.0,
        virtual_pregap_seconds: 0.0,
    });
    DuplicateCandidate {
        id: row.id.clone(),
        file_path: row.file_path.clone(),
        sub_track: row.sub_track.map(|n| n.to_string()),
        cue_range,
        title: row.title.clone(),
        artist: row.artist.clone(),
        album: row.album.clone(),
        duration: row.duration,
        size: row.size.max(0) as u64,
        sample_rate: (row.sample_rate > 0).then(|| row.sample_rate as u32),
        bitrate: (row.bitrate > 0).then(|| row.bitrate as u32),
        format: (!row.format.trim().is_empty()).then(|| row.format.clone()),
        content_hash: row
            .content_hash
            .as_deref()
            .filter(|h| is_valid_sha256_hex(h))
            .map(|h| h.to_ascii_lowercase()),
        audio_fingerprint: None,
    }
}

fn cue_segment_bucket_key(sub_track: Option<&str>, cue_range: Option<CueRange>) -> String {
    let sub = sub_track.map(str::trim).unwrap_or("");
    let range = match cue_range {
        Some(r) => {
            let start_ms = (r.start_seconds * 1000.0).round() as i64;
            let end_ms = r
                .end_seconds
                .map(|e| (e * 1000.0).round() as i64)
                .unwrap_or(-1);
            format!("{start_ms}:{end_ms}")
        }
        None => String::new(),
    };
    if sub.is_empty() && range.is_empty() {
        String::new()
    } else {
        format!("\0{sub}\0{range}")
    }
}

fn compute_missing_collision_hashes(
    paths: &[String],
    concurrency: usize,
) -> HashMap<String, Option<String>> {
    if paths.is_empty() {
        return HashMap::new();
    }
    let workers = concurrency.clamp(1, 8).min(paths.len());
    if workers == 1 || paths.len() == 1 {
        return paths
            .iter()
            .map(|p| (p.clone(), stream_file_sha256(Path::new(p)).ok()))
            .collect();
    }
    let chunk_size = paths.len().div_ceil(workers);
    thread::scope(|scope| {
        let handles: Vec<_> = paths
            .chunks(chunk_size)
            .map(|slice| {
                scope.spawn(move || {
                    slice
                        .iter()
                        .map(|p| (p.clone(), stream_file_sha256(Path::new(p)).ok()))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut merged = HashMap::with_capacity(paths.len());
        for handle in handles {
            if let Ok(items) = handle.join() {
                for (path, hash) in items {
                    merged.insert(path, hash);
                }
            }
        }
        merged
    })
}

pub fn scan_duplicates(
    core: &AppCore,
    options: DuplicateDetectionOptions,
) -> CoreResult<DuplicateScanReport> {
    let rows = library::list_duplicate_candidates(core.db())?;
    let total_tracks = rows.len();
    let mut candidates: Vec<DuplicateCandidate> = rows.iter().map(candidate_from_row).collect();
    let mut hashed_count = 0usize;

    if options.compute_missing_hashes {
        // Pre-hash only size-colliding physical files missing a valid SHA-256 hash so we can
        // persist newly computed hashes back into `physical_files.content_hash` without hashing twice.
        let mut size_buckets: HashMap<(u64, String), Vec<usize>> = HashMap::new();
        for (idx, cand) in candidates.iter().enumerate() {
            if cand.size == 0 || cand.file_path.trim().is_empty() {
                continue;
            }
            let seg = cue_segment_bucket_key(cand.sub_track.as_deref(), cand.cue_range);
            size_buckets.entry((cand.size, seg)).or_default().push(idx);
        }

        let mut to_hash_paths = Vec::new();
        let mut seen_norm_paths = HashSet::new();
        let mut colliding_indices = Vec::new();
        for idxs in size_buckets.values() {
            if idxs.len() < 2 {
                continue;
            }
            for &idx in idxs {
                let cand = &candidates[idx];
                if cand.content_hash.is_none() {
                    let norm = normalize_portable_library_path(&cand.file_path);
                    if seen_norm_paths.insert(norm) {
                        to_hash_paths.push(cand.file_path.clone());
                    }
                    colliding_indices.push(idx);
                }
            }
        }

        if !to_hash_paths.is_empty() {
            let computed = compute_missing_collision_hashes(&to_hash_paths, options.hash_concurrency);
            let mut db_hash_updates: Vec<(String, String)> = Vec::new();
            let mut seen_file_keys = HashSet::new();

            for idx in colliding_indices {
                let path = &candidates[idx].file_path;
                if let Some(Some(hash)) = computed.get(path) {
                    candidates[idx].content_hash = Some(hash.clone());
                    let file_key = &rows[idx].file_key;
                    if !file_key.trim().is_empty() && seen_file_keys.insert(file_key.clone()) {
                        db_hash_updates.push((file_key.clone(), hash.clone()));
                    }
                }
            }

            if !db_hash_updates.is_empty() {
                hashed_count = db_hash_updates.len();
                library::update_physical_file_hashes(core.db(), &db_hash_updates)?;
            }
        }
    }

    let mut result = detect_duplicates(&candidates, options);
    // Guard against Pass 4 `meta-tech:` false positives where distinct CUE/SACD sub-tracks
    // of the SAME single physical audio image share file size + duration + codec.
    let before_len = result.groups.len();
    result.groups.retain(|group| {
        if group.kind != DuplicateEvidenceKind::MetadataCandidate
            || !group.key.starts_with("meta-tech:")
        {
            return true;
        }
        let has_cue_members = group
            .items
            .iter()
            .any(|item| item.sub_track.is_some() || item.cue_range.is_some());
        if !has_cue_members {
            return true;
        }
        let distinct_paths: HashSet<String> = group
            .items
            .iter()
            .map(|item| normalize_portable_library_path(&item.file_path).to_lowercase())
            .collect();
        distinct_paths.len() > 1
    });
    if result.groups.len() != before_len {
        result.suggestions = create_duplicate_action_plans(&result.groups);
    }
    let plans = result.suggestions.clone();
    let group_count = result.groups.len();
    let duplicate_track_count = result.groups.iter().map(|g| g.items.len()).sum();

    Ok(DuplicateScanReport {
        total_tracks,
        group_count,
        duplicate_track_count,
        hashed_count,
        result,
        plans,
    })
}

/// Non-destructive duplicate exclusion: records the path in `library_exclusions`, updates watcher
/// exclusions, and removes the DB track row WITHOUT deleting the audio file on disk.
pub fn exclude_duplicate_track(
    core: &AppCore,
    track_id: &str,
    file_path: &str,
) -> CoreResult<()> {
    if track_id.trim().is_empty() {
        return Err(CoreError::invalid_arg("track_id cannot be empty"));
    }
    if file_path.trim().is_empty() {
        return Err(CoreError::invalid_arg("file_path cannot be empty"));
    }
    library::add_library_exclusion(core.db(), file_path, "duplicate-excluded")?;
    let extra = core.settings().snapshot().library_exclusions;
    let _ = core.watcher().sync_exclusions_from_db(core.db(), &extra);
    library::remove_missing_tracks(core.db(), &[track_id.to_string()])?;
    Ok(())
}

// =========================================================================
// 4. EBU R128 Library Loudness Service (OFFLINE ONLY — ZERO AUDIO OUTPUT!)
// =========================================================================

const MIN_EBU_R128_GATING_SECONDS: f64 = 0.4;
const MIN_VALID_LUFS: f64 = -70.0;
const MAX_VALID_LUFS: f64 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LoudnessScanMode {
    #[default]
    Track,
    Album,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessPlanTrack {
    pub track_id: String,
    pub file_key: String,
    pub file_path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_key: String,
    pub duration: f64,
    pub cue_start_sec: Option<f64>,
    pub cue_end_sec: Option<f64>,
    pub cached_lufs: Option<f64>,
    pub cached_true_peak_db: Option<f64>,
    pub cached_rg_track_db: Option<f64>,
    pub cached_rg_album_db: Option<f64>,
    pub cached_dynamic_range: Option<f64>,
    pub is_cached: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessPlanGroup {
    pub group_id: String,
    pub title: String,
    pub tracks: Vec<LoudnessPlanTrack>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessPlan {
    pub mode: LoudnessScanMode,
    pub total_tracks: usize,
    pub cached_tracks: usize,
    pub pending_tracks: usize,
    pub groups: Vec<LoudnessPlanGroup>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LoudnessItemStatus {
    Measured,
    Cached,
    Skipped,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessItemReport {
    pub track_id: String,
    pub file_key: String,
    pub file_path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub status: LoudnessItemStatus,
    pub integrated_lufs: Option<f64>,
    pub true_peak_dbtp: Option<f64>,
    pub replaygain_track_db: Option<f64>,
    pub replaygain_album_db: Option<f64>,
    pub dynamic_range: Option<f64>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessScanProgress {
    pub completed: usize,
    pub total: usize,
    pub measured: usize,
    pub cached: usize,
    pub skipped: usize,
    pub failed: usize,
    pub current_title: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessScanSummary {
    pub mode: LoudnessScanMode,
    pub total: usize,
    pub measured: usize,
    pub cached: usize,
    pub skipped: usize,
    pub failed: usize,
    pub cancelled: bool,
    pub tags_written: usize,
    pub tag_write_error: Option<String>,
    pub items: Vec<LoudnessItemReport>,
}

fn is_valid_lufs(val: f64) -> bool {
    val.is_finite() && val > MIN_VALID_LUFS && val <= MAX_VALID_LUFS
}

fn is_valid_peak_db(val: f64) -> bool {
    val.is_finite() && (-144.0..=36.0).contains(&val)
}

fn row_has_valid_cached_loudness(row: &LoudnessTrackRow, mode: LoudnessScanMode) -> bool {
    let base_ok = row.lufs_integrated.is_some_and(is_valid_lufs)
        && row.true_peak_db.is_some_and(is_valid_peak_db)
        && row.replaygain_track_db.is_some_and(f64::is_finite);
    match mode {
        LoudnessScanMode::Track => base_ok,
        LoudnessScanMode::Album => base_ok && row.replaygain_album_db.is_some_and(f64::is_finite),
    }
}

pub fn prepare_loudness_plan(
    core: &AppCore,
    track_ids: Option<&[String]>,
    mode: LoudnessScanMode,
) -> CoreResult<LoudnessPlan> {
    let locale = core.resolved_locale();
    let rows = library::list_tracks_for_loudness(core.db(), track_ids)?;
    if rows.len() > MAX_LOUDNESS_BATCH_TRACKS {
        return Err(CoreError::invalid_arg(match locale {
            crate::i18n::AppLocale::ZhCn => format!(
                "单次响度分析最多支持 {MAX_LOUDNESS_BATCH_TRACKS} 首曲目（当前 {} 首）",
                rows.len()
            ),
            crate::i18n::AppLocale::EnUs => format!(
                "A single loudness scan supports at most {MAX_LOUDNESS_BATCH_TRACKS} tracks (current {})",
                rows.len()
            ),
        }));
    }

    let mut cached_tracks = 0usize;
    let mut plan_tracks = Vec::with_capacity(rows.len());
    for row in rows {
        let is_cached = row_has_valid_cached_loudness(&row, mode);
        if is_cached {
            cached_tracks += 1;
        }
        plan_tracks.push(LoudnessPlanTrack {
            track_id: row.track_id,
            file_key: row.file_key,
            file_path: row.file_path,
            title: row.title,
            artist: row.artist,
            album: row.album,
            album_key: row.album_key,
            duration: row.duration,
            cue_start_sec: row.cue_start_sec,
            cue_end_sec: row.cue_end_sec,
            cached_lufs: row.lufs_integrated.filter(|&v| is_valid_lufs(v)),
            cached_true_peak_db: row.true_peak_db.filter(|&v| is_valid_peak_db(v)),
            cached_rg_track_db: row.replaygain_track_db.filter(|v| v.is_finite()),
            cached_rg_album_db: row.replaygain_album_db.filter(|v| v.is_finite()),
            cached_dynamic_range: row
                .dynamic_range
                .filter(|v| v.is_finite() && *v >= 0.0),
            is_cached,
        });
    }

    let total_tracks = plan_tracks.len();
    let pending_tracks = total_tracks.saturating_sub(cached_tracks);
    let mut groups = Vec::new();

    match mode {
        LoudnessScanMode::Track => {
            for track in plan_tracks {
                let title = display_track_title(&track.title, &track.file_path, locale);
                groups.push(LoudnessPlanGroup {
                    group_id: track.track_id.clone(),
                    title,
                    tracks: vec![track],
                });
            }
        }
        LoudnessScanMode::Album => {
            let mut order: Vec<String> = Vec::new();
            let mut buckets: HashMap<String, Vec<LoudnessPlanTrack>> = HashMap::new();
            for track in plan_tracks {
                let key = if track.album_key.trim().is_empty() {
                    format!("single:{}", track.track_id)
                } else {
                    track.album_key.clone()
                };
                if !buckets.contains_key(&key) {
                    order.push(key.clone());
                }
                buckets.entry(key).or_default().push(track);
            }
            for key in order {
                let Some(tracks) = buckets.remove(&key) else {
                    continue;
                };
                for (chunk_idx, chunk) in tracks.chunks(MAX_LOUDNESS_ALBUM_TRACKS).enumerate() {
                    let group_title = chunk
                        .first()
                        .map(|t| {
                            if t.album.trim().is_empty() {
                                display_track_title(&t.title, &t.file_path, locale)
                            } else {
                                t.album.clone()
                            }
                        })
                        .unwrap_or_else(|| key.clone());
                    let group_id = if chunk_idx == 0 {
                        key.clone()
                    } else {
                        format!("{key}#{}", chunk_idx + 1)
                    };
                    groups.push(LoudnessPlanGroup {
                        group_id,
                        title: group_title,
                        tracks: chunk.to_vec(),
                    });
                }
            }
        }
    }

    Ok(LoudnessPlan {
        mode,
        total_tracks,
        cached_tracks,
        pending_tracks,
        groups,
    })
}

#[derive(Debug, Clone)]
struct OfflineLoudnessMeasurement {
    integrated_lufs: f64,
    true_peak_dbtp: f64,
    dynamic_range: Option<f64>,
    waveform_peaks: Option<String>,
}

#[derive(Debug)]
enum OfflineLoudnessOutcome {
    Measured(OfflineLoudnessMeasurement),
    Skipped(String),
    Failed(String),
}

#[derive(Clone, Copy)]
struct BiquadFilter {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl BiquadFilter {
    fn k_weighting_stage1(sample_rate: f64) -> Self {
        // ITU-R BS.1770-4 Stage 1 high-shelf acoustic head model (+4 dB above ~1.68 kHz).
        let db = 3.999_843_853_973_347_f64;
        let f0 = 1_681.974_450_955_533_f64;
        let q = 0.707_175_236_955_419_6_f64;
        let k = (std::f64::consts::PI * f0 / sample_rate).tan();
        let vh = 10.0_f64.powf(db / 20.0);
        let vb = vh.powf(0.499_666_774_154_541_6);
        let a0 = 1.0 + k / q + k * k;
        Self {
            b0: (vh + vb * k / q + k * k) / a0,
            b1: 2.0 * (k * k - vh) / a0,
            b2: (vh - vb * k / q + k * k) / a0,
            a1: 2.0 * (k * k - 1.0) / a0,
            a2: (1.0 - k / q + k * k) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn k_weighting_stage2(sample_rate: f64) -> Self {
        // ITU-R BS.1770-4 Stage 2 RLB high-pass filter (~38.135 Hz).
        let f0 = 38.135_470_876_024_44_f64;
        let q = 0.500_327_037_323_877_3_f64;
        let k = (std::f64::consts::PI * f0 / sample_rate).tan();
        let a0 = 1.0 + k / q + k * k;
        Self {
            b0: 1.0 / a0,
            b1: -2.0 / a0,
            b2: 1.0 / a0,
            a1: 2.0 * (k * k - 1.0) / a0,
            a2: (1.0 - k / q + k * k) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

#[derive(Debug, Clone, Copy)]
struct WavPcmLayout {
    audio_format: u16,
    channels: usize,
    sample_rate: u32,
    bits_per_sample: u16,
    data_offset: u64,
    data_len: u64,
    total_frames: u64,
}

fn inspect_wav_pcm_layout(
    path: &Path,
    locale: crate::i18n::AppLocale,
) -> Result<WavPcmLayout, String> {
    let mut file = File::open(path).map_err(|e| match locale {
        crate::i18n::AppLocale::ZhCn => format!("无法打开 WAV 文件：{e}"),
        crate::i18n::AppLocale::EnUs => format!("Failed to open WAV file: {e}"),
    })?;
    let file_len = file
        .metadata()
        .map_err(|e| match locale {
            crate::i18n::AppLocale::ZhCn => format!("读取 WAV 文件信息失败：{e}"),
            crate::i18n::AppLocale::EnUs => format!("Failed to read WAV file metadata: {e}"),
        })?
        .len();
    let mut header = [0u8; 12];
    file.read_exact(&mut header).map_err(|_| {
        crate::i18n::pick(locale, "WAV 文件头不完整", "Incomplete WAV header").to_string()
    })?;
    if &header[0..4] != b"RIFF" || &header[8..12] != b"WAVE" {
        return Err(crate::i18n::pick(
            locale,
            "不是有效的 RIFF/WAVE 文件",
            "Not a valid RIFF/WAVE file",
        )
        .to_string());
    }

    let mut fmt_audio_format: Option<u16> = None;
    let mut fmt_channels: usize = 0;
    let mut fmt_sample_rate: u32 = 0;
    let mut fmt_bits: u16 = 0;
    let mut data_span: Option<(u64, u64)> = None;

    let mut pos: u64 = 12;
    while pos + 8 <= file_len {
        file.seek(SeekFrom::Start(pos)).map_err(|e| match locale {
            crate::i18n::AppLocale::ZhCn => format!("定位 WAV 块失败：{e}"),
            crate::i18n::AppLocale::EnUs => format!("Failed to seek WAV chunk: {e}"),
        })?;
        let mut chunk_hdr = [0u8; 8];
        if file.read_exact(&mut chunk_hdr).is_err() {
            break;
        }
        let chunk_id = &chunk_hdr[0..4];
        let chunk_size = u32::from_le_bytes([
            chunk_hdr[4],
            chunk_hdr[5],
            chunk_hdr[6],
            chunk_hdr[7],
        ]) as u64;
        let payload_start = pos + 8;
        let available = file_len.saturating_sub(payload_start);
        let actual_size = chunk_size.min(available);

        if chunk_id == b"fmt " && actual_size >= 16 {
            let read_len = actual_size.min(64) as usize;
            let mut fmt_buf = vec![0u8; read_len];
            file.read_exact(&mut fmt_buf).map_err(|e| match locale {
                crate::i18n::AppLocale::ZhCn => format!("读取 WAV fmt 块失败：{e}"),
                crate::i18n::AppLocale::EnUs => format!("Failed to read WAV fmt chunk: {e}"),
            })?;
            let mut code = u16::from_le_bytes([fmt_buf[0], fmt_buf[1]]);
            let channels = u16::from_le_bytes([fmt_buf[2], fmt_buf[3]]) as usize;
            let sample_rate = u32::from_le_bytes([fmt_buf[4], fmt_buf[5], fmt_buf[6], fmt_buf[7]]);
            let bits = u16::from_le_bytes([fmt_buf[14], fmt_buf[15]]);
            if code == 0xFFFE && fmt_buf.len() >= 26 {
                code = u16::from_le_bytes([fmt_buf[24], fmt_buf[25]]);
            }
            fmt_audio_format = Some(code);
            fmt_channels = channels;
            fmt_sample_rate = sample_rate;
            fmt_bits = bits;
        } else if chunk_id == b"data" {
            data_span = Some((payload_start, actual_size));
        }

        if fmt_audio_format.is_some() && data_span.is_some() {
            break;
        }
        let padded = chunk_size.saturating_add(chunk_size & 1);
        pos = payload_start.saturating_add(padded);
    }

    let audio_format = fmt_audio_format.ok_or_else(|| {
        crate::i18n::pick(locale, "WAV 缺少 fmt 块", "WAV is missing fmt chunk").to_string()
    })?;
    let (data_offset, data_len) = data_span.ok_or_else(|| {
        crate::i18n::pick(locale, "WAV 缺少 data 块", "WAV is missing data chunk").to_string()
    })?;
    if fmt_channels == 0 || fmt_channels > 8 || fmt_sample_rate == 0 {
        return Err(crate::i18n::pick(
            locale,
            "WAV 声道数或采样率无效",
            "Invalid WAV channel count or sample rate",
        )
        .to_string());
    }
    let supported = match (audio_format, fmt_bits) {
        (1, 8 | 16 | 24 | 32) => true,
        (3, 32) => true,
        _ => false,
    };
    if !supported {
        return Err(match locale {
            crate::i18n::AppLocale::ZhCn => format!(
                "不支持的 WAV PCM 编码（format={audio_format}, bits={fmt_bits}）"
            ),
            crate::i18n::AppLocale::EnUs => format!(
                "Unsupported WAV PCM encoding (format={audio_format}, bits={fmt_bits})"
            ),
        });
    }
    let bytes_per_sample = (fmt_bits / 8) as u64;
    let frame_bytes = bytes_per_sample * fmt_channels as u64;
    let total_frames = if frame_bytes > 0 {
        data_len / frame_bytes
    } else {
        0
    };
    Ok(WavPcmLayout {
        audio_format,
        channels: fmt_channels,
        sample_rate: fmt_sample_rate,
        bits_per_sample: fmt_bits,
        data_offset,
        data_len,
        total_frames,
    })
}

fn wav_channel_weight(channels: usize, ch: usize) -> f64 {
    if channels == 6 && ch == 3 {
        // 5.1 LFE channel excluded per ITU-R BS.1770-4.
        0.0
    } else if channels >= 4 && ch >= 3 {
        1.41
    } else {
        1.0
    }
}

/// Pure-Rust offline ITU-R BS.1770-4 K-weighted EBU R128 loudness & peak analyzer for PCM/float WAV.
/// Streams audio bytes directly from disk with zero audio-device usage and strict NaN/Inf guards.
fn analyze_wav_ebur128_offline(
    path: &Path,
    cue_start_sec: Option<f64>,
    cue_end_sec: Option<f64>,
) -> OfflineLoudnessOutcome {
    analyze_wav_ebur128_offline_for(path, cue_start_sec, cue_end_sec, crate::i18n::AppLocale::ZhCn)
}

fn analyze_wav_ebur128_offline_for(
    path: &Path,
    cue_start_sec: Option<f64>,
    cue_end_sec: Option<f64>,
    locale: crate::i18n::AppLocale,
) -> OfflineLoudnessOutcome {
    let layout = match inspect_wav_pcm_layout(path, locale) {
        Ok(l) => l,
        Err(e) => return OfflineLoudnessOutcome::Failed(e),
    };

    let sr = f64::from(layout.sample_rate);
    let start_frame = cue_start_sec
        .filter(|s| s.is_finite() && *s > 0.0)
        .map(|s| ((s * sr).round() as u64).min(layout.total_frames))
        .unwrap_or(0);
    let end_frame = cue_end_sec
        .filter(|e| e.is_finite() && *e > 0.0)
        .map(|e| ((e * sr).round() as u64).min(layout.total_frames))
        .unwrap_or(layout.total_frames);

    let frames_to_analyze = end_frame.saturating_sub(start_frame);
    let sub_frames = (sr * 0.1).round().max(1.0) as usize;
    let min_block_frames = (sub_frames * 4) as u64;
    if frames_to_analyze < min_block_frames {
        return OfflineLoudnessOutcome::Skipped(
            crate::i18n::pick(
                locale,
                "音频时长不足 (<0.4s)，无法计算 EBU R128 响度",
                "Audio duration too short (<0.4s) to compute EBU R128 loudness",
            )
            .to_string(),
        );
    }

    let bytes_per_sample = (layout.bits_per_sample / 8) as usize;
    let frame_bytes = bytes_per_sample * layout.channels;
    let mut reader = match File::open(path) {
        Ok(mut f) => {
            let start_byte = layout
                .data_offset
                .saturating_add(start_frame.saturating_mul(frame_bytes as u64));
            if let Err(e) = f.seek(SeekFrom::Start(start_byte)) {
                return OfflineLoudnessOutcome::Failed(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("定位 WAV 数据区失败：{e}"),
                    crate::i18n::AppLocale::EnUs => format!("Failed to seek WAV data section: {e}"),
                });
            }
            BufReader::with_capacity(64 * 1024, f)
        }
        Err(e) => {
            return OfflineLoudnessOutcome::Failed(match locale {
                crate::i18n::AppLocale::ZhCn => format!("无法打开 WAV 文件：{e}"),
                crate::i18n::AppLocale::EnUs => format!("Failed to open WAV file: {e}"),
            });
        }
    };

    let mut stage1: Vec<BiquadFilter> = (0..layout.channels)
        .map(|_| BiquadFilter::k_weighting_stage1(sr))
        .collect();
    let mut stage2: Vec<BiquadFilter> = (0..layout.channels)
        .map(|_| BiquadFilter::k_weighting_stage2(sr))
        .collect();
    let weights: Vec<f64> = (0..layout.channels)
        .map(|ch| wav_channel_weight(layout.channels, ch))
        .collect();

    let mut max_abs = 0.0_f64;
    let mut sub_energies: Vec<f64> = Vec::with_capacity((frames_to_analyze as usize / sub_frames) + 1);
    let mut current_sub_energy = 0.0_f64;
    let mut current_sub_frames = 0usize;

    let frames_per_buf = (65_536 / frame_bytes).max(1);
    let mut buf = vec![0u8; frames_per_buf * frame_bytes];
    let mut remaining_frames = frames_to_analyze as usize;
    let mut remaining_bytes = layout
        .data_len
        .saturating_sub(start_frame.saturating_mul(frame_bytes as u64)) as usize;

    while remaining_frames > 0 && remaining_bytes >= frame_bytes {
        let want_frames = remaining_frames
            .min(frames_per_buf)
            .min(remaining_bytes / frame_bytes);
        let want_bytes = want_frames * frame_bytes;
        let mut filled = 0usize;
        while filled < want_bytes {
            match reader.read(&mut buf[filled..want_bytes]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(e) => {
                    return OfflineLoudnessOutcome::Failed(match locale {
                        crate::i18n::AppLocale::ZhCn => format!("读取 WAV 音频样本失败：{e}"),
                        crate::i18n::AppLocale::EnUs => {
                            format!("Failed to read WAV audio samples: {e}")
                        }
                    });
                }
            }
        }
        let read_frames = filled / frame_bytes;
        if read_frames == 0 {
            break;
        }
        remaining_frames -= read_frames;
        remaining_bytes = remaining_bytes.saturating_sub(read_frames * frame_bytes);

        for frame_idx in 0..read_frames {
            let frame_base = frame_idx * frame_bytes;
            let mut frame_weighted_sq = 0.0_f64;
            for ch in 0..layout.channels {
                let s_off = frame_base + ch * bytes_per_sample;
                let sample = match (layout.audio_format, layout.bits_per_sample) {
                    (1, 8) => (f64::from(buf[s_off]) - 128.0) / 128.0,
                    (1, 16) => f64::from(i16::from_le_bytes([buf[s_off], buf[s_off + 1]])) / 32_768.0,
                    (1, 24) => {
                        let b0 = buf[s_off] as i32;
                        let b1 = (buf[s_off + 1] as i32) << 8;
                        let b2 = (buf[s_off + 2] as i8 as i32) << 16;
                        f64::from(b0 | b1 | b2) / 8_388_608.0
                    }
                    (1, 32) => {
                        let v = i32::from_le_bytes([
                            buf[s_off],
                            buf[s_off + 1],
                            buf[s_off + 2],
                            buf[s_off + 3],
                        ]);
                        f64::from(v) / 2_147_483_648.0
                    }
                    (3, 32) => {
                        let v = f32::from_le_bytes([
                            buf[s_off],
                            buf[s_off + 1],
                            buf[s_off + 2],
                            buf[s_off + 3],
                        ]);
                        if v.is_finite() { f64::from(v) } else { 0.0 }
                    }
                    _ => 0.0,
                };
                let abs_s = sample.abs();
                if abs_s > max_abs {
                    max_abs = abs_s;
                }
                let k1 = stage1[ch].process(sample);
                let k2 = stage2[ch].process(k1);
                frame_weighted_sq += weights[ch] * k2 * k2;
            }

            current_sub_energy += frame_weighted_sq;
            current_sub_frames += 1;
            if current_sub_frames == sub_frames {
                sub_energies.push(current_sub_energy);
                current_sub_energy = 0.0;
                current_sub_frames = 0;
            }
        }
    }

    if sub_energies.len() < 4 {
        return OfflineLoudnessOutcome::Skipped(
            crate::i18n::pick(
                locale,
                "音频时长不足 (<0.4s)，无法计算 EBU R128 响度",
                "Audio duration too short (<0.4s) to compute EBU R128 loudness",
            )
            .to_string(),
        );
    }
    if max_abs <= 1e-12 || !max_abs.is_finite() {
        return OfflineLoudnessOutcome::Skipped(
            crate::i18n::pick(
                locale,
                "音频为静音，无法计算 EBU R128 响度",
                "Audio is silent; unable to compute EBU R128 loudness",
            )
            .to_string(),
        );
    }

    let block_denom = (sub_frames * 4) as f64;
    let mut abs_gated: Vec<(f64, f64)> = Vec::new();
    for i in 0..=(sub_energies.len() - 4) {
        let mean_sq =
            (sub_energies[i] + sub_energies[i + 1] + sub_energies[i + 2] + sub_energies[i + 3])
                / block_denom;
        if mean_sq.is_finite() && mean_sq > 0.0 {
            let l_j = -0.691 + 10.0 * mean_sq.log10();
            if l_j.is_finite() && l_j > MIN_VALID_LUFS {
                abs_gated.push((mean_sq, l_j));
            }
        }
    }

    if abs_gated.is_empty() {
        return OfflineLoudnessOutcome::Skipped(
            crate::i18n::pick(
                locale,
                "音频响度低于 EBU R128 门限 (-70 LUFS)",
                "Audio loudness is below EBU R128 threshold (-70 LUFS)",
            )
            .to_string(),
        );
    }

    let mean_abs = abs_gated.iter().map(|(z, _)| *z).sum::<f64>() / abs_gated.len() as f64;
    if !mean_abs.is_finite() || mean_abs <= 0.0 {
        return OfflineLoudnessOutcome::Skipped(
            crate::i18n::pick(
                locale,
                "音频响度低于 EBU R128 门限 (-70 LUFS)",
                "Audio loudness is below EBU R128 threshold (-70 LUFS)",
            )
            .to_string(),
        );
    }
    let relative_gate = -0.691 + 10.0 * mean_abs.log10() - 10.0;

    let mut rel_z_sum = 0.0_f64;
    let mut rel_lufs: Vec<f64> = Vec::new();
    for &(z, l_j) in &abs_gated {
        if l_j > relative_gate {
            rel_z_sum += z;
            rel_lufs.push(l_j);
        }
    }

    if rel_lufs.is_empty() {
        return OfflineLoudnessOutcome::Skipped(
            crate::i18n::pick(
                locale,
                "音频有效门控帧不足，无法计算 EBU R128 响度",
                "Insufficient valid gated frames to compute EBU R128 loudness",
            )
            .to_string(),
        );
    }

    let mean_rel = rel_z_sum / rel_lufs.len() as f64;
    let integrated_lufs = -0.691 + 10.0 * mean_rel.log10();
    let true_peak_dbtp = 20.0 * max_abs.log10();
    if !is_valid_lufs(integrated_lufs) || !is_valid_peak_db(true_peak_dbtp) {
        return OfflineLoudnessOutcome::Skipped(
            crate::i18n::pick(
                locale,
                "音频响度超出有效范围，已跳过",
                "Audio loudness out of valid range, skipped",
            )
            .to_string(),
        );
    }

    let dynamic_range = if rel_lufs.len() >= 2 {
        rel_lufs.sort_by(|a, b| a.total_cmp(b));
        let lo_idx = ((rel_lufs.len() - 1) as f64 * 0.10).round() as usize;
        let hi_idx = ((rel_lufs.len() - 1) as f64 * 0.95).round() as usize;
        let lra = (rel_lufs[hi_idx] - rel_lufs[lo_idx]).max(0.0);
        lra.is_finite().then_some(lra)
    } else {
        None
    };

    OfflineLoudnessOutcome::Measured(OfflineLoudnessMeasurement {
        integrated_lufs,
        true_peak_dbtp,
        dynamic_range,
        waveform_peaks: None,
    })
}

fn is_wav_path(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav") || e.eq_ignore_ascii_case("wave"))
}

fn is_opus_path(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("opus"))
}

fn looks_like_silent_or_short_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("decode")
        || lower.contains("corrupt")
        || lower.contains("invalid")
        || lower.contains("unsupported")
        || lower.contains("failed to open")
        || lower.contains("header")
    {
        return false;
    }
    lower.contains("silent")
        || lower.contains("silence")
        || lower.contains("too short")
        || lower.contains("insufficient")
        || lower.contains("gating")
        || lower.contains("-inf")
        || lower.contains("below threshold")
}

fn analyze_track_loudness_offline(
    track: &LoudnessPlanTrack,
    pool: &AudioAnalysisPool,
    locale: crate::i18n::AppLocale,
) -> OfflineLoudnessOutcome {
    let path = Path::new(&track.file_path);
    if track.file_path.trim().is_empty() || !path.is_file() {
        return OfflineLoudnessOutcome::Failed(
            crate::i18n::pick(
                locale,
                "音频文件不存在或无法访问",
                "Audio file does not exist or is inaccessible",
            )
            .to_string(),
        );
    }

    // Enforce ITU-R BS.1770-4 minimum 0.4s gating window upfront for CUE segments and WAV files.
    if let (Some(start), Some(end)) = (track.cue_start_sec, track.cue_end_sec)
        && start.is_finite()
        && end.is_finite()
        && (end - start) < MIN_EBU_R128_GATING_SECONDS
    {
        return OfflineLoudnessOutcome::Skipped(
            crate::i18n::pick(
                locale,
                "音轨分段时长不足 (<0.4s)，无法计算 EBU R128 响度",
                "Track segment duration too short (<0.4s) to compute EBU R128 loudness",
            )
            .to_string(),
        );
    }
    if is_wav_path(path)
        && let Ok(layout) = inspect_wav_pcm_layout(path, locale)
    {
        let sr = f64::from(layout.sample_rate);
        let start_f = track
            .cue_start_sec
            .filter(|s| s.is_finite() && *s > 0.0)
            .map(|s| ((s * sr).round() as u64).min(layout.total_frames))
            .unwrap_or(0);
        let end_f = track
            .cue_end_sec
            .filter(|e| e.is_finite() && *e > 0.0)
            .map(|e| ((e * sr).round() as u64).min(layout.total_frames))
            .unwrap_or(layout.total_frames);
        let dur = end_f.saturating_sub(start_f) as f64 / sr;
        if dur < MIN_EBU_R128_GATING_SECONDS {
            return OfflineLoudnessOutcome::Skipped(
                crate::i18n::pick(
                    locale,
                    "音频时长不足 (<0.4s)，无法计算 EBU R128 响度",
                    "Audio duration too short (<0.4s) to compute EBU R128 loudness",
                )
                .to_string(),
            );
        }
    }

    let opts = LoudnessAnalysisOptions {
        start_seconds: track.cue_start_sec,
        end_seconds: track.cue_end_sec,
        ..Default::default()
    };

    match pool.run_blocking(
        AnalysisPriority::Background,
        AnalysisTask::Loudness {
            source: track.file_path.clone(),
            options: opts,
        },
        None,
    ) {
        Ok(AnalysisOutput::Loudness(m)) => {
            let null_default_sentinel = m.integrated_lufs == 0.0 && m.true_peak_db == 0.0;
            let err_msg = m
                .error
                .as_deref()
                .map(str::trim)
                .filter(|e| !e.is_empty());
            let clearly_valid = m.available
                && err_msg.is_none()
                && !null_default_sentinel
                && is_valid_lufs(m.integrated_lufs)
                && is_valid_peak_db(m.true_peak_db)
                && m.true_peak_db > -96.0;

            // For WAV files, verify borderline/silent-like native results offline in pure Rust
            // so JSON `null -> 0.0` or clamped silence values are never mistaken for real audio.
            if clearly_valid
                && !(is_wav_path(path) && (m.integrated_lufs <= -65.0 || m.true_peak_db <= -65.0))
            {
                let dr = m
                    .loudness_range_lu
                    .filter(|v| v.is_finite() && *v >= 0.0);
                let waveform_peaks = m
                    .waveform_peaks
                    .as_deref()
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(str::to_string);
                OfflineLoudnessOutcome::Measured(OfflineLoudnessMeasurement {
                    integrated_lufs: m.integrated_lufs,
                    true_peak_dbtp: m.true_peak_db,
                    dynamic_range: dr,
                    waveform_peaks,
                })
            } else if is_wav_path(path) {
                analyze_wav_ebur128_offline_for(path, track.cue_start_sec, track.cue_end_sec, locale)
            } else if let Some(msg) = err_msg {
                if looks_like_silent_or_short_error(msg) {
                    OfflineLoudnessOutcome::Skipped(
                        crate::i18n::pick(
                            locale,
                            "音频静音或时长不足 (<0.4s)，无法计算 EBU R128 响度",
                            "Audio is silent or too short (<0.4s) to compute EBU R128 loudness",
                        )
                        .to_string(),
                    )
                } else {
                    OfflineLoudnessOutcome::Failed(msg.to_string())
                }
            } else if !m.available {
                OfflineLoudnessOutcome::Failed(
                    crate::i18n::pick(
                        locale,
                        "无法解码音频文件，响度分析失败",
                        "Unable to decode audio file; loudness analysis failed",
                    )
                    .to_string(),
                )
            } else {
                OfflineLoudnessOutcome::Skipped(
                    crate::i18n::pick(
                        locale,
                        "音频静音或时长不足 (<0.4s)，无法计算 EBU R128 响度",
                        "Audio is silent or too short (<0.4s) to compute EBU R128 loudness",
                    )
                    .to_string(),
                )
            }
        }
        Ok(_) => {
            if is_wav_path(path) {
                analyze_wav_ebur128_offline_for(path, track.cue_start_sec, track.cue_end_sec, locale)
            } else {
                OfflineLoudnessOutcome::Failed(
                    crate::i18n::pick(
                        locale,
                        "分析引擎返回了意外的响度结果",
                        "Analysis engine returned an unexpected loudness result",
                    )
                    .to_string(),
                )
            }
        }
        Err(err) => {
            if is_wav_path(path) {
                analyze_wav_ebur128_offline_for(path, track.cue_start_sec, track.cue_end_sec, locale)
            } else {
                let msg = err.to_string();
                if looks_like_silent_or_short_error(&msg) {
                    OfflineLoudnessOutcome::Skipped(
                        crate::i18n::pick(
                            locale,
                            "音频静音或时长不足 (<0.4s)，无法计算 EBU R128 响度",
                            "Audio is silent or too short (<0.4s) to compute EBU R128 loudness",
                        )
                        .to_string(),
                    )
                } else {
                    OfflineLoudnessOutcome::Failed(msg)
                }
            }
        }
    }
}

fn compute_album_loudness(tracks: &[(f64, f64, f64)]) -> Option<(f64, f64)> {
    // Each entry: (integrated_lufs, duration_sec, true_peak_dbtp)
    let mut weight_sum = 0.0_f64;
    let mut energy_sum = 0.0_f64;
    let mut max_peak = f64::NEG_INFINITY;

    for &(lufs, dur, peak_db) in tracks {
        if !is_valid_lufs(lufs) || !is_valid_peak_db(peak_db) {
            continue;
        }
        let weight = if dur.is_finite() && dur >= MIN_EBU_R128_GATING_SECONDS {
            dur
        } else {
            1.0
        };
        let power = 10.0_f64.powf((lufs + 0.691) / 10.0);
        if !power.is_finite() || power <= 0.0 {
            continue;
        }
        weight_sum += weight;
        energy_sum += power * weight;
        if peak_db > max_peak {
            max_peak = peak_db;
        }
    }

    if weight_sum <= 0.0 || energy_sum <= 0.0 {
        return None;
    }
    let album_lufs = -0.691 + 10.0 * (energy_sum / weight_sum).log10();
    if is_valid_lufs(album_lufs) && is_valid_peak_db(max_peak) {
        Some((album_lufs, max_peak))
    } else {
        None
    }
}

fn compute_rg_peak_linear(true_peak_dbtp: f64) -> Option<f64> {
    if !is_valid_peak_db(true_peak_dbtp) {
        return None;
    }
    let peak = 10.0_f64.powf(true_peak_dbtp / 20.0);
    (peak.is_finite() && (0.0..=100.0).contains(&peak)).then_some(peak)
}

fn compute_r128_q78(lufs: f64) -> Option<i16> {
    if !is_valid_lufs(lufs) {
        return None;
    }
    let r128_db = R128_REFERENCE_LUFS - lufs;
    let scaled = (r128_db * 256.0).round();
    if !scaled.is_finite() {
        return None;
    }
    let clamped = scaled.clamp(f64::from(i16::MIN), f64::from(i16::MAX));
    Some(clamped as i16)
}

/// Runs offline EBU R128 loudness analysis over `plan` without opening any audio output device.
/// Persists finite measurements to SQLite and optionally writes ReplayGain/R128 tags atomically.
pub fn run_loudness_scan(
    core: &AppCore,
    plan: &LoudnessPlan,
    write_tags: bool,
    cancel: Arc<AtomicBool>,
    on_progress: impl Fn(LoudnessScanProgress) + Send + Sync,
) -> CoreResult<LoudnessScanSummary> {
    let locale = core.resolved_locale();
    let owned_pool = if core.playback().analysis_pool().is_none() && plan.pending_tracks > 0 {
        Some(Arc::new(AudioAnalysisPool::new(AnalysisPoolConfig {
            max_workers: 1,
            ..Default::default()
        })))
    } else {
        None
    };
    let pool_ref: Option<&Arc<AudioAnalysisPool>> = core
        .playback()
        .analysis_pool()
        .or(owned_pool.as_ref());

    let total = plan.total_tracks;
    let mut completed = 0usize;
    let mut measured = 0usize;
    let mut cached = 0usize;
    let mut skipped = 0usize;
    let mut failed = 0usize;
    let mut cancelled = false;
    let mut items: Vec<LoudnessItemReport> = Vec::with_capacity(total);
    let mut db_updates: Vec<TrackLoudnessUpdate> = Vec::new();
    let mut rg_tag_items: Vec<ReplayGainTagWriteItem> = Vec::new();
    let mut seen_tag_paths: HashSet<String> = HashSet::new();

    for group in &plan.groups {
        if cancel.load(Ordering::Acquire) {
            cancelled = true;
            break;
        }

        let group_start_idx = items.len();
        let mut group_lufs_samples: Vec<(f64, f64, f64)> = Vec::new();
        let mut group_valid_entries: Vec<(usize, &LoudnessPlanTrack, bool, Option<String>)> =
            Vec::new();
        let mut group_has_new_measurement = false;

        for track in &group.tracks {
            if cancel.load(Ordering::Acquire) {
                cancelled = true;
                break;
            }
            let title = display_track_title(&track.title, &track.file_path, locale);

            if track.is_cached
                && let (Some(lufs), Some(peak_db), Some(rg_track)) = (
                    track.cached_lufs,
                    track.cached_true_peak_db,
                    track.cached_rg_track_db,
                )
            {
                cached += 1;
                completed += 1;
                group_lufs_samples.push((lufs, track.duration, peak_db));
                let item_idx = items.len();
                group_valid_entries.push((item_idx, track, false, None));
                items.push(LoudnessItemReport {
                    track_id: track.track_id.clone(),
                    file_key: track.file_key.clone(),
                    file_path: track.file_path.clone(),
                    title: title.clone(),
                    artist: track.artist.clone(),
                    album: track.album.clone(),
                    status: LoudnessItemStatus::Cached,
                    integrated_lufs: Some(lufs),
                    true_peak_dbtp: Some(peak_db),
                    replaygain_track_db: Some(rg_track),
                    replaygain_album_db: track.cached_rg_album_db,
                    dynamic_range: track.cached_dynamic_range,
                    reason: None,
                });
            } else {
                let outcome = match pool_ref {
                    Some(pool) => analyze_track_loudness_offline(track, pool, locale),
                    None => OfflineLoudnessOutcome::Failed(
                        crate::i18n::pick(
                            locale,
                            "离线分析池未初始化",
                            "Offline analysis pool is not initialized",
                        )
                        .to_string(),
                    ),
                };

                match outcome {
                    OfflineLoudnessOutcome::Measured(m) => {
                        let rg_track = REPLAYGAIN2_REFERENCE_LUFS - m.integrated_lufs;
                        if !rg_track.is_finite() || compute_rg_peak_linear(m.true_peak_dbtp).is_none() {
                            skipped += 1;
                            completed += 1;
                            items.push(LoudnessItemReport {
                                track_id: track.track_id.clone(),
                                file_key: track.file_key.clone(),
                                file_path: track.file_path.clone(),
                                title: title.clone(),
                                artist: track.artist.clone(),
                                album: track.album.clone(),
                                status: LoudnessItemStatus::Skipped,
                                integrated_lufs: None,
                                true_peak_dbtp: None,
                                replaygain_track_db: None,
                                replaygain_album_db: None,
                                dynamic_range: None,
                                reason: Some(
                                    crate::i18n::pick(
                                        locale,
                                        "响度计算结果非有限数值，已跳过",
                                        "Computed loudness is non-finite, skipped",
                                    )
                                    .to_string(),
                                ),
                            });
                        } else {
                            measured += 1;
                            completed += 1;
                            group_has_new_measurement = true;
                            group_lufs_samples.push((
                                m.integrated_lufs,
                                track.duration,
                                m.true_peak_dbtp,
                            ));
                            let item_idx = items.len();
                            group_valid_entries.push((
                                item_idx,
                                track,
                                true,
                                m.waveform_peaks.clone(),
                            ));
                            items.push(LoudnessItemReport {
                                track_id: track.track_id.clone(),
                                file_key: track.file_key.clone(),
                                file_path: track.file_path.clone(),
                                title: title.clone(),
                                artist: track.artist.clone(),
                                album: track.album.clone(),
                                status: LoudnessItemStatus::Measured,
                                integrated_lufs: Some(m.integrated_lufs),
                                true_peak_dbtp: Some(m.true_peak_dbtp),
                                replaygain_track_db: Some(rg_track),
                                replaygain_album_db: None,
                                dynamic_range: m.dynamic_range,
                                reason: None,
                            });
                        }
                    }
                    OfflineLoudnessOutcome::Skipped(reason) => {
                        skipped += 1;
                        completed += 1;
                        items.push(LoudnessItemReport {
                            track_id: track.track_id.clone(),
                            file_key: track.file_key.clone(),
                            file_path: track.file_path.clone(),
                            title: title.clone(),
                            artist: track.artist.clone(),
                            album: track.album.clone(),
                            status: LoudnessItemStatus::Skipped,
                            integrated_lufs: None,
                            true_peak_dbtp: None,
                            replaygain_track_db: None,
                            replaygain_album_db: None,
                            dynamic_range: None,
                            reason: Some(reason),
                        });
                    }
                    OfflineLoudnessOutcome::Failed(reason) => {
                        failed += 1;
                        completed += 1;
                        items.push(LoudnessItemReport {
                            track_id: track.track_id.clone(),
                            file_key: track.file_key.clone(),
                            file_path: track.file_path.clone(),
                            title: title.clone(),
                            artist: track.artist.clone(),
                            album: track.album.clone(),
                            status: LoudnessItemStatus::Failed,
                            integrated_lufs: None,
                            true_peak_dbtp: None,
                            replaygain_track_db: None,
                            replaygain_album_db: None,
                            dynamic_range: None,
                            reason: Some(reason),
                        });
                    }
                }
            }

            on_progress(LoudnessScanProgress {
                completed,
                total,
                measured,
                cached,
                skipped,
                failed,
                current_title: title,
            });
        }

        // Compute album integrated gain when in Album mode and not cancelled mid-group.
        let album_stats = if plan.mode == LoudnessScanMode::Album && !cancelled {
            compute_album_loudness(&group_lufs_samples).and_then(|(album_lufs, album_peak_db)| {
                let album_rg_db = REPLAYGAIN2_REFERENCE_LUFS - album_lufs;
                let album_peak_linear = compute_rg_peak_linear(album_peak_db)?;
                let album_r128_q78 = compute_r128_q78(album_lufs);
                album_rg_db
                    .is_finite()
                    .then_some((album_lufs, album_rg_db, album_peak_linear, album_r128_q78))
            })
        } else {
            None
        };

        if let Some((_, album_rg_db, _, _)) = album_stats {
            for item in &mut items[group_start_idx..] {
                if matches!(
                    item.status,
                    LoudnessItemStatus::Measured | LoudnessItemStatus::Cached
                ) {
                    item.replaygain_album_db = Some(album_rg_db);
                }
            }
        }

        // Collect DB updates (newly measured tracks + Album-mode cached siblings with updated album gain)
        // and optional ReplayGain file tag writes for ALL finite-measured non-CUE tracks (measured + cached).
        for (item_idx, track, is_newly_measured, waveform_peaks) in group_valid_entries {
            let item = &items[item_idx];
            let (Some(lufs), Some(peak_db), Some(rg_track_db)) = (
                item.integrated_lufs,
                item.true_peak_dbtp,
                item.replaygain_track_db,
            ) else {
                continue;
            };
            let Some(track_peak_linear) = compute_rg_peak_linear(peak_db) else {
                continue;
            };
            let album_rg_db = item.replaygain_album_db.filter(|v| v.is_finite());
            let album_peak_linear = album_stats.map(|(_, _, p, _)| p);
            let album_lufs = album_stats.map(|(l, _, _, _)| l);
            let dynamic_range = item.dynamic_range.filter(|v| v.is_finite() && *v >= 0.0);

            let album_sibling_needs_update = !is_newly_measured
                && plan.mode == LoudnessScanMode::Album
                && album_stats.is_some()
                && (group_has_new_measurement
                    || album_rg_db.is_some_and(|new_ag| {
                        track
                            .cached_rg_album_db
                            .is_none_or(|old| (old - new_ag).abs() > 1e-6)
                    }));

            if is_newly_measured || album_sibling_needs_update {
                let preserved_waveform_peaks = if waveform_peaks.is_some() {
                    waveform_peaks
                } else {
                    twilight_db::library::get_track_replaygain_json(core.db(), &track.track_id)
                        .ok()
                        .flatten()
                        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
                        .and_then(|val| {
                            val.get("waveformPeaks")
                                .and_then(|v| v.as_str())
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string)
                        })
                };
                let mut rg_obj = serde_json::json!({
                    "trackGainDb": rg_track_db,
                    "trackPeak": track_peak_linear,
                    "albumGainDb": album_rg_db,
                    "albumPeak": album_peak_linear,
                    "trackLufs": lufs,
                    "albumLufs": album_lufs,
                    "truePeakDb": peak_db,
                    "dynamicRange": dynamic_range,
                    "algorithmVersion": LIBRARY_LOUDNESS_ALGORITHM_VERSION,
                });
                if let Some(ref wf) = preserved_waveform_peaks {
                    rg_obj["waveformPeaks"] = serde_json::Value::String(wf.clone());
                }
                let rg_json = rg_obj.to_string();

                db_updates.push(TrackLoudnessUpdate {
                    file_key: track.file_key.clone(),
                    track_id: track.track_id.clone(),
                    replaygain_track_db: Some(rg_track_db),
                    replaygain_album_db: album_rg_db,
                    lufs_integrated: Some(lufs),
                    true_peak_db: Some(peak_db),
                    dynamic_range,
                    replaygain_json: Some(rg_json),
                });
            }

            if write_tags && !cancelled && track.cue_start_sec.is_none() {
                let path = PathBuf::from(&track.file_path);
                let norm_key = normalize_portable_library_path(&track.file_path).to_lowercase();
                if path.is_file() && seen_tag_paths.insert(norm_key) {
                    let mut rg_input = ReplayGainTagWriteInput {
                        replaygain_track_gain: TagFieldUpdate::Set(format!("{rg_track_db:+.2} dB")),
                        replaygain_track_peak: TagFieldUpdate::Set(format!(
                            "{track_peak_linear:.6}"
                        )),
                        ..Default::default()
                    };
                    if let Some(ag) = album_rg_db {
                        rg_input.replaygain_album_gain =
                            TagFieldUpdate::Set(format!("{ag:+.2} dB"));
                    }
                    if let Some(ap) = album_peak_linear {
                        rg_input.replaygain_album_peak = TagFieldUpdate::Set(format!("{ap:.6}"));
                    }
                    if is_opus_path(&path) {
                        if let Some(q78) = compute_r128_q78(lufs) {
                            rg_input.r128_track_gain = TagFieldUpdate::Set(q78.to_string());
                        }
                        if let Some((_, _, _, Some(aq78))) = album_stats {
                            rg_input.r128_album_gain = TagFieldUpdate::Set(aq78.to_string());
                        }
                    }
                    rg_tag_items.push(ReplayGainTagWriteItem {
                        file_path: path,
                        tags: rg_input,
                    });
                }
            }
        }
    }

    if let Some(pool) = owned_pool {
        pool.shutdown();
    }

    if !db_updates.is_empty() {
        library::update_track_loudness(core.db(), &db_updates)?;
    }

    let mut tags_written = 0usize;
    let mut tag_write_error = None;
    if write_tags && !cancelled && !rg_tag_items.is_empty() {
        let backup_root = tag_backup_root(core);
        for chunk in rg_tag_items.chunks(MAX_TAG_MUTATION_ITEMS) {
            if cancel.load(Ordering::Acquire) {
                cancelled = true;
                break;
            }
            let paths: Vec<PathBuf> = chunk.iter().map(|i| i.file_path.clone()).collect();
            let _guard = WatcherSuppressionGuard::new(core.watcher(), paths);
            match write_replaygain_tags_batch_with_rollback(&backup_root, chunk) {
                Ok(batch) if !batch.rolled_back => {
                    tags_written += batch
                        .results
                        .iter()
                        .filter(|r| r.status == TagOperationStatus::Success)
                        .count();
                }
                Ok(batch) => {
                    tag_write_error = batch
                        .results
                        .iter()
                        .find_map(|r| r.message.clone())
                        .or_else(|| {
                            Some(
                                crate::i18n::pick(
                                    locale,
                                    "ReplayGain 标签写入已回滚",
                                    "ReplayGain tag write rolled back",
                                )
                                .to_string(),
                            )
                        });
                    break;
                }
                Err(err) => {
                    tag_write_error = Some(err.to_string());
                    break;
                }
            }
        }
    }

    Ok(LoudnessScanSummary {
        mode: plan.mode,
        total,
        measured,
        cached,
        skipped,
        failed,
        cancelled,
        tags_written,
        tag_write_error,
        items,
    })
}

pub fn clear_loudness_cache(core: &AppCore, track_ids: Option<&[String]>) -> CoreResult<usize> {
    Ok(library::clear_loudness_measurements(core.db(), track_ids)?)
}

// =========================================================================
// 5. Batch Tag Write + DB Resync + Rollback Journal Service
// =========================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchTagWriteReceipt {
    pub batch: TagWriteBatchResult,
    pub resynced_dirs: usize,
    pub journal: Option<TagWriteJournalSummary>,
}

pub fn batch_write_tags_with_resync(
    core: &AppCore,
    items: &[TagWriteItem],
) -> CoreResult<BatchTagWriteReceipt> {
    let batch = batch_write_tags(core, items)?;
    let resynced_dirs = if !batch.rolled_back {
        let written_paths: Vec<PathBuf> = batch
            .results
            .iter()
            .filter(|r| r.status == TagOperationStatus::Success)
            .map(|r| r.file_path.clone())
            .collect();
        resync_modified_tag_paths(core, &written_paths)
    } else {
        0
    };
    let journal = read_tag_write_journal(&tag_backup_root(core))?;
    Ok(BatchTagWriteReceipt {
        batch,
        resynced_dirs,
        journal,
    })
}

pub fn inspect_tag_write_journal(core: &AppCore) -> CoreResult<Option<TagWriteJournalSummary>> {
    Ok(read_tag_write_journal(&tag_backup_root(core))?)
}

pub fn undo_last_tag_write_batch(core: &AppCore) -> CoreResult<Vec<TagOperationResult>> {
    let backup_root = tag_backup_root(core);
    let summary = read_tag_write_journal(&backup_root)?;
    if let Some(ref s) = summary
        && s.interrupted
    {
        let _guard = WatcherSuppressionGuard::new(core.watcher(), s.written_paths.clone());
        let results = restore_tag_journal(core)?
            .map(|batch| batch.results)
            .unwrap_or_default();
        let restored_paths: Vec<PathBuf> = results
            .iter()
            .filter(|r| r.status == TagOperationStatus::RolledBack)
            .map(|r| r.file_path.clone())
            .collect();
        if !restored_paths.is_empty() {
            let _ = resync_modified_tag_paths(core, &restored_paths);
        }
        return Ok(results);
    }

    let written_paths = summary.map(|s| s.written_paths).unwrap_or_default();
    let _guard = WatcherSuppressionGuard::new(core.watcher(), written_paths);
    let results = restore_last_batch_from_journal(&backup_root)?;
    let restored_paths: Vec<PathBuf> = results
        .iter()
        .filter(|r| r.status == TagOperationStatus::RolledBack)
        .map(|r| r.file_path.clone())
        .collect();
    if !restored_paths.is_empty() {
        let _ = resync_modified_tag_paths(core, &restored_paths);
    }
    Ok(results)
}

pub fn clear_tag_write_journal(core: &AppCore) -> CoreResult<()> {
    Ok(media_clear_tag_write_journal(&tag_backup_root(core))?)
}

// =========================================================================
// 6. Standalone Playlist Repair Service (Scratch-DB Folder Scan)
// =========================================================================

pub fn list_repairable_playlists(core: &AppCore) -> CoreResult<Vec<RepairablePlaylistSummary>> {
    Ok(twilight_db::manual_documents::list_playlists_with_missing_entries(core.db(), true)?)
}

/// Inspects missing local/imported entries for `playlist_id` and scans `folder` inside an
/// isolated disposable scratch SQLite database (NEVER mutating `core.db()`).
/// If `folder` does not exist on disk, returns a non-destructive plan with `scanned_files == 0`
/// and all missing entries preserved in `unresolved`.
pub fn preview_playlist_repair_folder(
    core: &AppCore,
    playlist_id: &str,
    folder: &Path,
) -> CoreResult<PlaylistRepairPlan> {
    let (name, kind, revision, missing) =
        twilight_db::manual_documents::collect_missing_entries(core.db(), playlist_id, true)?;
    let folder_str = normalize_portable_library_path(&folder.to_string_lossy());

    if missing.is_empty() {
        return Ok(PlaylistRepairPlan {
            playlist_id: playlist_id.to_string(),
            playlist_name: name,
            playlist_kind: kind,
            playlist_revision: revision,
            folder_path: folder_str,
            scanned_files: 0,
            missing_count: 0,
            relocations: Vec::new(),
            ambiguous: Vec::new(),
            unresolved: Vec::new(),
        });
    }

    if !folder.is_dir() {
        let unresolved = missing
            .iter()
            .map(|m| PlaylistRepairIssue {
                entry_id: m.entry_id.clone(),
                old_track_id: m.track_id.clone(),
                from_path: m.portable_path.clone(),
                title: m.title.clone(),
                artist: m.artist.clone(),
                candidate_count: 0,
            })
            .collect();
        return Ok(PlaylistRepairPlan {
            playlist_id: playlist_id.to_string(),
            playlist_name: name,
            playlist_kind: kind,
            playlist_revision: revision,
            folder_path: folder_str,
            scanned_files: 0,
            missing_count: missing.len(),
            relocations: Vec::new(),
            ambiguous: Vec::new(),
            unresolved,
        });
    }

    let scratch_dir = tempfile::tempdir()?;
    let scratch_db = twilight_db::TwilightDb::open(&scratch_dir.path().join("repair-scratch.sqlite"))?;
    let scanner = crate::scanner::LibraryScanner::new(scratch_db.clone());
    scanner.scan(&crate::scanner::ScanOptions {
        roots: vec![folder.to_path_buf()],
        mode: crate::ScanMode::Full,
        cover_cache_dir: None,
        reconcile_removals: false,
        legacy_userdata_dir: None,
    })?;

    Ok(twilight_db::manual_documents::resolve_repair_plan(
        &scratch_db,
        playlist_id,
        &name,
        &kind,
        revision,
        &folder_str,
        &missing,
    )?)
}

pub fn commit_playlist_repair_plan(
    core: &AppCore,
    plan: &PlaylistRepairPlan,
) -> CoreResult<usize> {
    Ok(twilight_db::manual_documents::commit_repair_plan(core.db(), plan)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use twilight_media::tag_writer::{TagFieldUpdate, TagOperationStatus};

    fn build_minimal_flac_bytes() -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"fLaC");
        out.push(0x80);
        out.extend_from_slice(&[0x00, 0x00, 0x22]);
        let mut streaminfo = [0u8; 34];
        streaminfo[0..2].copy_from_slice(&4096u16.to_be_bytes());
        streaminfo[2..4].copy_from_slice(&4096u16.to_be_bytes());
        let sr_ch_bps: u32 = (44_100u32 << 12) | ((2 - 1) << 9) | ((16 - 1) << 4);
        streaminfo[10..14].copy_from_slice(&sr_ch_bps.to_be_bytes());
        out.extend_from_slice(&streaminfo);
        out.extend_from_slice(&[0xFF, 0xF8, 0x00, 0x00]);
        out
    }

    #[test]
    fn batch_write_tags_suppresses_watcher_and_rolls_back_missing_files() {
        let dir = tempfile::tempdir().unwrap();
        let flac_path = dir.path().join("sample.flac");
        fs::write(&flac_path, build_minimal_flac_bytes()).unwrap();
        let backup_root = dir.path().join("backups");

        let watcher = LibraryWatcherService::start(
            crate::watcher::DEFAULT_WATCH_DEBOUNCE,
            None,
        )
        .unwrap();

        let ok_res = batch_write_tags_with_backup_root(
            &watcher,
            &backup_root,
            &[TagWriteItem {
                file_path: flac_path.clone(),
                tags: TagWriteInput {
                    title: TagFieldUpdate::Set("Test Title".into()),
                    ..Default::default()
                },
            }],
        )
        .unwrap();
        assert!(!ok_res.rolled_back);
        assert_eq!(ok_res.results[0].status, TagOperationStatus::Success);

        // Missing file path fails validation cleanly without leaving path suppressed.
        let missing_path = dir.path().join("does-not-exist.flac");
        let err = batch_write_tags_with_backup_root(
            &watcher,
            &backup_root,
            &[TagWriteItem {
                file_path: missing_path,
                tags: TagWriteInput::default(),
            }],
        );
        assert!(err.is_err());

        // Restore from backup and recover journal should succeed cleanly.
        assert!(restore_tag_journal_at(&backup_root).unwrap().is_none());
        let restored = media_restore_tags_from_backup(&backup_root, &[flac_path]).unwrap();
        assert_eq!(restored[0].status, TagOperationStatus::RolledBack);
    }

    fn build_pcm16_wav_bytes(
        sample_rate: u32,
        channels: u16,
        duration_sec: f64,
        freq_hz: f64,
        amplitude: f64,
    ) -> Vec<u8> {
        let total_frames = (f64::from(sample_rate) * duration_sec).round() as usize;
        let data_bytes = total_frames * usize::from(channels) * 2;
        let riff_size = (36 + data_bytes) as u32;
        let byte_rate = sample_rate * u32::from(channels) * 2;
        let block_align = channels * 2;

        let mut out = Vec::with_capacity(44 + data_bytes);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&riff_size.to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&sample_rate.to_le_bytes());
        out.extend_from_slice(&byte_rate.to_le_bytes());
        out.extend_from_slice(&block_align.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data_bytes as u32).to_le_bytes());

        for frame in 0..total_frames {
            let sample = if amplitude <= 0.0 {
                0i16
            } else {
                let t = frame as f64 / f64::from(sample_rate);
                let val = (2.0 * std::f64::consts::PI * freq_hz * t).sin() * amplitude;
                (val.clamp(-1.0, 1.0) * 32_767.0).round() as i16
            };
            for _ in 0..channels {
                out.extend_from_slice(&sample.to_le_bytes());
            }
        }
        out
    }

    #[test]
    fn pure_rust_wav_ebur128_handles_tone_silence_and_ultrashort_offline() {
        let dir = tempfile::tempdir().unwrap();
        let offline_dir = dir.path().join("offline-loudness");
        fs::create_dir_all(&offline_dir).unwrap();

        // Isolated non-zero 1.5s 440Hz WAV — strictly offline analysis only, never played!
        let loud_path = offline_dir.join("loud.wav");
        fs::write(
            &loud_path,
            build_pcm16_wav_bytes(44_100, 2, 1.5, 440.0, 0.5),
        )
        .unwrap();

        match analyze_wav_ebur128_offline(&loud_path, None, None) {
            OfflineLoudnessOutcome::Measured(m) => {
                assert!(m.integrated_lufs.is_finite());
                assert!(
                    (-10.0..=-3.0).contains(&m.integrated_lufs),
                    "expected stereo 0.5-amp 440Hz tone in -10..-3 LUFS, got {}",
                    m.integrated_lufs
                );
                assert!(m.true_peak_dbtp.is_finite());
                assert!(
                    (-7.0..=-5.0).contains(&m.true_peak_dbtp),
                    "expected ~ -6.02 dBTP, got {}",
                    m.true_peak_dbtp
                );
            }
            other => panic!("expected Measured for 1.5s 440Hz WAV, got {other:?}"),
        }

        // Silent 1.0s WAV -> Skipped (no NaN/Inf).
        let silent_path = offline_dir.join("silent.wav");
        fs::write(&silent_path, build_pcm16_wav_bytes(44_100, 2, 1.0, 440.0, 0.0)).unwrap();
        assert!(matches!(
            analyze_wav_ebur128_offline(&silent_path, None, None),
            OfflineLoudnessOutcome::Skipped(_)
        ));

        // Ultra-short 0.15s WAV -> Skipped (<0.4s gating window, no NaN/Inf).
        let short_path = offline_dir.join("ultrashort.wav");
        fs::write(&short_path, build_pcm16_wav_bytes(44_100, 2, 0.15, 440.0, 0.2)).unwrap();
        assert!(matches!(
            analyze_wav_ebur128_offline(&short_path, None, None),
            OfflineLoudnessOutcome::Skipped(_)
        ));
    }
}
