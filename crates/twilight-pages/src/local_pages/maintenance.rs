//! M1c Library Maintenance Workspace (Inbox, Health, Loudness, Duplicates, Batch Tag Writer &
//! Rollback Journal, Playlist Repair, F9 Identity Review Inbox & Auto-Enrichment controls) plus
//! reusable maintenance strips for `allSongs` and `playlists`.

use super::LocalPagesView;
use super::types::*;
use gpui::prelude::*;
use gpui::{
    AnyElement, Context, Div, FontWeight, MouseButton, SharedString, Window, div, px, relative,
    rgb, rgba,
};
use serde::{Deserialize, Serialize};
use twilight_ui::{
    ActiveLocaleState, ActiveThemeState, BohrButton, BohrButtonSize, BohrButtonVariant, BohrInput,
    UiLocale, icons::prime_icon, l,
};

pub const HEALTH_PAGE_SIZE: usize = 20;
pub const IDENTITY_INBOX_PAGE_SIZE: usize = 10;

fn default_all() -> String {
    "all".to_string()
}

fn default_pending() -> String {
    "pending".to_string()
}

fn default_track_mode() -> String {
    "track".to_string()
}

fn default_m3u8() -> String {
    "m3u8".to_string()
}

fn default_true() -> bool {
    true
}

/// Active inline tool panel inside `LibraryDetailSection::LibraryMaintenance`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum MaintenanceTool {
    #[default]
    Inbox,
    Health,
    Loudness,
    Duplicates,
    TagWriter,
    PlaylistRepair,
    IdentityInbox,
}

impl MaintenanceTool {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Inbox => "inbox",
            Self::Health => "health",
            Self::Loudness => "loudness",
            Self::Duplicates => "duplicates",
            Self::TagWriter => "tagWriter",
            Self::PlaylistRepair => "playlistRepair",
            Self::IdentityInbox => "identityInbox",
        }
    }

    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match self {
            Self::Inbox => l(locale, "曲库暂存箱", "Library Inbox"),
            Self::Health => l(locale, "曲库体检", "Library Health"),
            Self::Loudness => l(locale, "响度分析", "Loudness Analysis"),
            Self::Duplicates => l(locale, "重复检查", "Duplicate Check"),
            Self::TagWriter => l(locale, "批量标签与回滚", "Batch Tags & Rollback"),
            Self::PlaylistRepair => l(locale, "失效歌单修复", "Playlist Repair"),
            Self::IdentityInbox => l(locale, "身份复核收件箱", "Identity Review Inbox"),
        }
    }
}

/// Single issue row rendered in Library Inbox (`local_pages/maintenance.rs` & `dialogs/maintenance.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceInboxRow {
    #[serde(default)]
    pub issue_key: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub fingerprint: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub entity_id: String,
    #[serde(default)]
    pub detail: String,
}

/// Single health finding row rendered in `LibraryHealthPanel`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceHealthRow {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub entity_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub file_path: Option<String>,
}

/// Per-track EBU R128 loudness scan result row (`LibraryLoudnessDialog` & workspace panel).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceLoudnessRow {
    #[serde(default)]
    pub track_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub integrated_lufs: Option<f64>,
    #[serde(default)]
    pub true_peak_dbtp: Option<f64>,
    #[serde(default)]
    pub replaygain_track_db: Option<f64>,
    #[serde(default)]
    pub replaygain_album_db: Option<f64>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Single candidate track inside a duplicate detection group.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceDuplicateMember {
    #[serde(default)]
    pub track_id: String,
    #[serde(default)]
    pub file_path: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub duration_sec: f64,
}

/// One detected duplicate group from the 5-pass waterfall engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceDuplicateGroup {
    #[serde(default)]
    pub group_id: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub confidence: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub fingerprint: String,
    #[serde(default)]
    pub items: Vec<MaintenanceDuplicateMember>,
}

/// Selectable local track row in Batch Audio Tag Writer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceTagTrackRow {
    #[serde(default)]
    pub track_id: String,
    #[serde(default)]
    pub file_path: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub album_artist: String,
    #[serde(default)]
    pub genre: String,
    #[serde(default)]
    pub year: String,
    #[serde(default)]
    pub comment: String,
}

/// Per-file outcome reported after batch tag writing or rollback recovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceTagResultRow {
    #[serde(default)]
    pub file_path: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub message: String,
}

/// Playlist candidate summary eligible for `playlists.repair` folder relocation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RepairablePlaylistItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub revision: i64,
    #[serde(default)]
    pub missing_count: usize,
}

/// Single proposed file relocation inside a playlist repair preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistRepairRelocationRow {
    #[serde(default)]
    pub entry_id: String,
    #[serde(default)]
    pub old_track_id: String,
    #[serde(default)]
    pub from_path: String,
    #[serde(default)]
    pub to_path: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub match_reason: String,
}

/// Display preview DTO for `playlists.repair` prior to atomic SQLite commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistRepairPreviewModel {
    #[serde(default)]
    pub playlist_id: String,
    #[serde(default)]
    pub playlist_name: String,
    #[serde(default)]
    pub playlist_kind: String,
    #[serde(default)]
    pub folder_path: String,
    #[serde(default)]
    pub scanned_files: usize,
    #[serde(default)]
    pub missing_count: usize,
    #[serde(default)]
    pub relocations: Vec<PlaylistRepairRelocationRow>,
    #[serde(default)]
    pub ambiguous_count: usize,
    #[serde(default)]
    pub unresolved_count: usize,
    #[serde(default)]
    pub ambiguous_items: Vec<String>,
    #[serde(default)]
    pub unresolved_items: Vec<String>,
}

/// Single cross-entity row inside F9 `IdentityReviewInbox`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct IdentityInboxRowModel {
    #[serde(default)]
    pub entity_id: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub link_state: Option<String>,
    #[serde(default)]
    pub candidate_count: usize,
    #[serde(default)]
    pub sample_provider: String,
    #[serde(default)]
    pub sample_title: String,
    #[serde(default)]
    pub sample_album: String,
}

/// Extensible M1c Maintenance domain view model (Inbox, Health, Loudness, Duplicates, Tag Writer,
/// Playlist Repair, F9 Identity Review Inbox, and F11 Recent Playback filter state).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceModel {
    // Existing M1a fields (preserved)
    #[serde(default)]
    pub inbox_pending_count: usize,
    #[serde(default)]
    pub duplicate_group_count: usize,
    #[serde(default)]
    pub health_issue_count: usize,
    #[serde(default)]
    pub loudness_running: bool,
    #[serde(default)]
    pub status_notice: Option<String>,

    // Active tool selection
    #[serde(default)]
    pub active_tool: MaintenanceTool,

    // Inbox state
    #[serde(default = "default_all")]
    pub inbox_tab: String,
    #[serde(default = "default_pending")]
    pub inbox_status_filter: String,
    #[serde(default)]
    pub inbox_revision: i64,
    #[serde(default)]
    pub inbox_ignored_count: usize,
    #[serde(default)]
    pub inbox_done_count: usize,
    #[serde(default)]
    pub inbox_items: Vec<MaintenanceInboxRow>,
    #[serde(default)]
    pub inbox_loading: bool,

    // Health state
    #[serde(default = "default_all")]
    pub health_category_filter: String,
    #[serde(default = "default_all")]
    pub health_state_filter: String,
    #[serde(default)]
    pub health_page: usize,
    #[serde(default)]
    pub health_total_tracks: usize,
    #[serde(default)]
    pub health_missing_count: usize,
    #[serde(default)]
    pub health_tag_gap_count: usize,
    #[serde(default)]
    pub health_cover_gap_count: usize,
    #[serde(default)]
    pub health_genre_gap_count: usize,
    #[serde(default)]
    pub health_metadata_gap_count: usize,
    #[serde(default)]
    pub health_exclusion_count: usize,
    #[serde(default)]
    pub health_findings: Vec<MaintenanceHealthRow>,
    #[serde(default)]
    pub health_loading: bool,

    // Loudness state
    #[serde(default = "default_track_mode")]
    pub loudness_mode: String,
    #[serde(default)]
    pub loudness_write_tags: bool,
    #[serde(default)]
    pub loudness_completed: usize,
    #[serde(default)]
    pub loudness_total: usize,
    #[serde(default)]
    pub loudness_measured: usize,
    #[serde(default)]
    pub loudness_cached: usize,
    #[serde(default)]
    pub loudness_skipped: usize,
    #[serde(default)]
    pub loudness_failed: usize,
    #[serde(default)]
    pub loudness_current_title: String,
    #[serde(default)]
    pub loudness_items: Vec<MaintenanceLoudnessRow>,

    // Duplicates state
    #[serde(default)]
    pub duplicate_track_count: usize,
    #[serde(default)]
    pub duplicate_groups: Vec<MaintenanceDuplicateGroup>,
    #[serde(default)]
    pub duplicate_loading: bool,

    // Batch Tag Writer & Rollback Journal state
    #[serde(default)]
    pub tag_writer_tracks: Vec<MaintenanceTagTrackRow>,
    #[serde(default)]
    pub tag_writer_selected_ids: Vec<String>,
    #[serde(default)]
    pub tag_draft_artist: String,
    #[serde(default)]
    pub tag_draft_album: String,
    #[serde(default)]
    pub tag_draft_album_artist: String,
    #[serde(default)]
    pub tag_draft_genre: String,
    #[serde(default)]
    pub tag_draft_year: String,
    #[serde(default)]
    pub tag_draft_comment: String,
    #[serde(default)]
    pub tag_writer_busy: bool,
    #[serde(default)]
    pub tag_writer_results: Vec<MaintenanceTagResultRow>,
    #[serde(default)]
    pub tag_journal_available: bool,
    #[serde(default)]
    pub tag_journal_entry_count: usize,
    #[serde(default)]
    pub tag_journal_interrupted: bool,
    #[serde(default)]
    pub tag_journal_paths: Vec<String>,

    // Playlist Repair & Export state
    #[serde(default = "default_m3u8")]
    pub playlist_export_format: String,
    #[serde(default)]
    pub playlist_repair_open: bool,
    #[serde(default)]
    pub playlist_repair_busy: bool,
    pub playlist_repair_picker_pending: bool,
    #[serde(default)]
    pub playlist_repair_target_id: Option<String>,
    #[serde(default)]
    pub playlist_repair_folder: String,
    #[serde(default)]
    pub playlist_repair_candidates: Vec<RepairablePlaylistItem>,
    #[serde(default)]
    pub playlist_repair_preview: Option<PlaylistRepairPreviewModel>,
    #[serde(default)]
    pub playlist_action_notice: Option<String>,

    // F9 Identity Review Inbox & Auto-Enrichment status
    #[serde(default)]
    pub auto_new_imports: bool,
    #[serde(default)]
    pub auto_history: bool,
    #[serde(default)]
    pub active_enrichment_jobs: usize,
    #[serde(default)]
    pub enrichment_stopping: bool,
    #[serde(default = "default_all")]
    pub identity_inbox_kind: String,
    #[serde(default = "default_true")]
    pub identity_inbox_unresolved_only: bool,
    #[serde(default)]
    pub identity_inbox_offset: usize,
    #[serde(default)]
    pub identity_inbox_total: usize,
    #[serde(default)]
    pub identity_inbox_items: Vec<IdentityInboxRowModel>,
    #[serde(default)]
    pub identity_inbox_loading: bool,

    // F11 Recent Playback filter state
    #[serde(default)]
    pub recent_search_query: String,
    #[serde(default = "default_all")]
    pub recent_provider_filter: String,
    #[serde(default = "default_all")]
    pub recent_format_filter: String,

    #[serde(default)]
    pub error: Option<String>,
}

impl Default for MaintenanceModel {
    fn default() -> Self {
        Self {
            inbox_pending_count: 0,
            duplicate_group_count: 0,
            health_issue_count: 0,
            loudness_running: false,
            status_notice: None,
            active_tool: MaintenanceTool::Inbox,
            inbox_tab: default_all(),
            inbox_status_filter: default_pending(),
            inbox_revision: 0,
            inbox_ignored_count: 0,
            inbox_done_count: 0,
            inbox_items: Vec::new(),
            inbox_loading: false,
            health_category_filter: default_all(),
            health_state_filter: default_all(),
            health_page: 0,
            health_total_tracks: 0,
            health_missing_count: 0,
            health_tag_gap_count: 0,
            health_cover_gap_count: 0,
            health_genre_gap_count: 0,
            health_metadata_gap_count: 0,
            health_exclusion_count: 0,
            health_findings: Vec::new(),
            health_loading: false,
            loudness_mode: default_track_mode(),
            loudness_write_tags: false,
            loudness_completed: 0,
            loudness_total: 0,
            loudness_measured: 0,
            loudness_cached: 0,
            loudness_skipped: 0,
            loudness_failed: 0,
            loudness_current_title: String::new(),
            loudness_items: Vec::new(),
            duplicate_track_count: 0,
            duplicate_groups: Vec::new(),
            duplicate_loading: false,
            tag_writer_tracks: Vec::new(),
            tag_writer_selected_ids: Vec::new(),
            tag_draft_artist: String::new(),
            tag_draft_album: String::new(),
            tag_draft_album_artist: String::new(),
            tag_draft_genre: String::new(),
            tag_draft_year: String::new(),
            tag_draft_comment: String::new(),
            tag_writer_busy: false,
            tag_writer_results: Vec::new(),
            tag_journal_available: false,
            tag_journal_entry_count: 0,
            tag_journal_interrupted: false,
            tag_journal_paths: Vec::new(),
            playlist_export_format: default_m3u8(),
            playlist_repair_open: false,
            playlist_repair_busy: false,
            playlist_repair_picker_pending: false,
            playlist_repair_target_id: None,
            playlist_repair_folder: String::new(),
            playlist_repair_candidates: Vec::new(),
            playlist_repair_preview: None,
            playlist_action_notice: None,
            auto_new_imports: false,
            auto_history: false,
            active_enrichment_jobs: 0,
            enrichment_stopping: false,
            identity_inbox_kind: default_all(),
            identity_inbox_unresolved_only: true,
            identity_inbox_offset: 0,
            identity_inbox_total: 0,
            identity_inbox_items: Vec::new(),
            identity_inbox_loading: false,
            recent_search_query: String::new(),
            recent_provider_filter: default_all(),
            recent_format_filter: default_all(),
            error: None,
        }
    }
}

impl MaintenanceModel {
    pub fn effective_inbox_tab(&self) -> &str {
        if self.inbox_tab.trim().is_empty() {
            "all"
        } else {
            self.inbox_tab.as_str()
        }
    }

    pub fn effective_inbox_status_filter(&self) -> &str {
        if self.inbox_status_filter.trim().is_empty() {
            "pending"
        } else {
            self.inbox_status_filter.as_str()
        }
    }

    pub fn effective_health_category_filter(&self) -> &str {
        if self.health_category_filter.trim().is_empty() {
            "all"
        } else {
            self.health_category_filter.as_str()
        }
    }

    pub fn effective_health_state_filter(&self) -> &str {
        if self.health_state_filter.trim().is_empty() {
            "all"
        } else {
            self.health_state_filter.as_str()
        }
    }

    pub fn effective_loudness_mode(&self) -> &str {
        if self.loudness_mode.eq_ignore_ascii_case("album") {
            "album"
        } else {
            "track"
        }
    }

    pub fn effective_playlist_export_format(&self) -> &str {
        match self.playlist_export_format.trim().to_ascii_lowercase().as_str() {
            "m3u" => "m3u",
            "pls" => "pls",
            "xspf" => "xspf",
            "csv" => "csv",
            _ => "m3u8",
        }
    }

    pub fn effective_identity_inbox_kind(&self) -> &str {
        if self.identity_inbox_kind.trim().is_empty() {
            "all"
        } else {
            self.identity_inbox_kind.as_str()
        }
    }

    pub fn effective_recent_provider_filter(&self) -> &str {
        if self.recent_provider_filter.trim().is_empty() {
            "all"
        } else {
            self.recent_provider_filter.as_str()
        }
    }

    pub fn effective_recent_format_filter(&self) -> &str {
        match self.recent_format_filter.trim().to_ascii_lowercase().as_str() {
            "lossless" => "lossless",
            "hires" => "hires",
            _ => "all",
        }
    }

    pub fn filtered_inbox_items(&self) -> Vec<(usize, &MaintenanceInboxRow)> {
        let tab = self.effective_inbox_tab();
        let status = self.effective_inbox_status_filter();
        self.inbox_items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                let kind_ok = tab == "all" || item.kind.eq_ignore_ascii_case(tab);
                let status_ok = item.status.eq_ignore_ascii_case(status)
                    || (status == "pending" && item.status.trim().is_empty());
                kind_ok && status_ok
            })
            .collect()
    }

    pub fn filtered_health_findings(&self) -> Vec<(usize, &MaintenanceHealthRow)> {
        let cat = self.effective_health_category_filter();
        let state = self.effective_health_state_filter();
        self.health_findings
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                let cat_ok = cat == "all" || row.category == cat;
                let state_ok = state == "all" || row.state.eq_ignore_ascii_case(state);
                cat_ok && state_ok
            })
            .collect()
    }

    pub fn apply_tag_draft_field(&mut self, field: &str, value: String) {
        match field {
            "artist" => self.tag_draft_artist = value,
            "album" => self.tag_draft_album = value,
            "album_artist" | "albumArtist" => self.tag_draft_album_artist = value,
            "genre" => self.tag_draft_genre = value,
            "year" => self.tag_draft_year = value,
            "comment" => self.tag_draft_comment = value,
            _ => {}
        }
    }

    pub fn toggle_tag_writer_track(&mut self, track_id: &str) {
        if let Some(pos) = self
            .tag_writer_selected_ids
            .iter()
            .position(|id| id == track_id)
        {
            self.tag_writer_selected_ids.remove(pos);
        } else {
            self.tag_writer_selected_ids.push(track_id.to_string());
        }
    }
}

/// Extensible M1c Maintenance domain actions dispatched from `LocalPagesView`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MaintenanceAction {
    // Tool selection & navigation (preserving existing variants)
    OpenTool(MaintenanceTool),
    OpenInbox,
    OpenLoudness,
    AnalyzeSelected,
    EditSelectedTags,
    Refresh,

    // Inbox
    RefreshInbox,
    SetInboxTab(String),
    SetInboxStatusFilter(String),
    SetInboxDecision {
        issue_key: String,
        fingerprint: String,
        status: String,
    },
    ClearIgnoredInbox,

    // Health
    ScanHealth,
    SetHealthCategory(String),
    SetHealthState(String),
    SetHealthPage(usize),
    RepairHealthMissing,
    OpenHealthTrackTagWriter(String),

    // Loudness
    SetLoudnessMode(String),
    ToggleLoudnessWriteTags,
    StartLoudnessScan,
    StopLoudnessScan,
    ClearLoudnessCache,

    // Duplicates
    ScanDuplicates,
    ExcludeDuplicate {
        track_id: String,
        file_path: String,
    },
    IgnoreDuplicateGroup {
        group_id: String,
        fingerprint: String,
    },

    // Batch Tag Writer & Rollback Journal
    LoadBatchTagTracks,
    ToggleBatchTagTrack(String),
    SelectAllBatchTagTracks(bool),
    SetTagDraftField {
        field: String,
        value: String,
    },
    ApplyBatchTags,
    InspectTagJournal,
    UndoLastTagBatch,
    ClearTagJournal,

    // Playlist Repair, Export & Lifecycle
    OpenPlaylistRepair {
        playlist_id: Option<String>,
    },
    ClosePlaylistRepair,
    SelectRepairPlaylist(String),
    SetRepairFolderInput(String),
    PickRepairFolder {
        playlist_id: String,
    },
    RunRepairPreview {
        playlist_id: String,
        folder: String,
    },
    CommitPlaylistRepair,
    SetPlaylistExportFormat(String),
    ExportPlaylist {
        playlist_id: String,
        format: String,
    },
    ExportManualPlaylist {
        playlist_id: String,
        format: String,
    },
    PickPlaylistCover {
        playlist_id: String,
    },
    ImportPlaylistFile {
        playlist_id: String,
    },

    // F9 Identity Review Inbox & Auto-Enrichment Controls
    RefreshIdentityInbox,
    SetIdentityInboxKind(String),
    ToggleIdentityInboxUnresolved,
    SetIdentityInboxOffset(usize),
    OpenIdentityInboxEntity(String),
    StopAllEnrichment {
        pause_automatic: bool,
    },
    ToggleAutoNewImports,
    ToggleAutoHistory,

    // F11 Recent Playback
    RecentPlayAll {
        track_ids: Vec<String>,
    },
    RecentShuffle {
        track_ids: Vec<String>,
    },
    RecentPlayTrack {
        track_id: String,
        track_ids: Vec<String>,
    },
    RecentSetSearch(String),
    RecentSetProvider(String),
    RecentSetFormatFilter(String),
    RecentClearFilters,
}

// =========================================================================
// Shared Formatting & Labeling Helpers (NaN / -inf Safe)
// =========================================================================

pub fn format_finite_lufs(val: Option<f64>) -> String {
    match val {
        Some(v) if v.is_finite() => format!("{v:.1} LUFS"),
        _ => "—".to_string(),
    }
}

pub fn format_finite_db(val: Option<f64>, unit: &str) -> String {
    match val {
        Some(v) if v.is_finite() => format!("{v:+.2} {unit}"),
        _ => "—".to_string(),
    }
}

pub fn format_file_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

pub fn inbox_kind_label(kind: &str) -> &'static str {
    inbox_kind_label_for(kind, UiLocale::ZhCn)
}

pub fn inbox_kind_label_for(kind: &str, locale: UiLocale) -> &'static str {
    match kind {
        "cover" => l(locale, "封面缺失", "Missing Cover"),
        "tags" => l(locale, "标签缺口", "Missing Tags"),
        "enrichment" => l(locale, "资料审核", "Metadata Review"),
        "duplicate" => l(locale, "重复曲目", "Duplicates"),
        _ => l(locale, "全部", "All"),
    }
}

pub fn inbox_status_label(status: &str) -> &'static str {
    inbox_status_label_for(status, UiLocale::ZhCn)
}

pub fn inbox_status_label_for(status: &str, locale: UiLocale) -> &'static str {
    match status {
        "ignored" => l(locale, "已忽略", "Ignored"),
        "done" => l(locale, "已完成", "Done"),
        _ => l(locale, "待处理", "Pending"),
    }
}

pub fn health_category_label(cat: &str) -> &'static str {
    health_category_label_for(cat, UiLocale::ZhCn)
}

pub fn health_category_label_for(cat: &str, locale: UiLocale) -> &'static str {
    match cat {
        "missing_file" => l(locale, "缺失文件", "Missing File"),
        "track_tags" => l(locale, "基础标签", "Basic Tags"),
        "track_cover" => l(locale, "封面缺失", "Missing Cover"),
        "track_genre" => l(locale, "流派缺失", "Missing Genre"),
        "artist_identity" => l(locale, "艺术家身份", "Artist Identity"),
        "artist_name" => l(locale, "艺术家名称", "Artist Name"),
        "artist_image" => l(locale, "艺术家图片", "Artist Image"),
        "artist_intro" => l(locale, "艺术家简介", "Artist Bio"),
        "album_identity" => l(locale, "专辑身份", "Album Identity"),
        "album_intro" => l(locale, "专辑简介", "Album Notes"),
        "release_identity" => l(locale, "发行版身份", "Release Identity"),
        _ => l(locale, "全部类别", "All Categories"),
    }
}

pub fn health_state_label(state: &str) -> &'static str {
    health_state_label_for(state, UiLocale::ZhCn)
}

pub fn health_state_label_for(state: &str, locale: UiLocale) -> &'static str {
    match state {
        "ready" => l(locale, "可补全", "Ready"),
        "processing" => l(locale, "处理中", "Processing"),
        "review" => l(locale, "待复核", "Needs Review"),
        "unavailable" => l(locale, "暂不可用", "Unavailable"),
        "blocked" => l(locale, "资料源受阻", "Source Blocked"),
        "failed" => l(locale, "失败", "Failed"),
        "manual" => l(locale, "需手动处理", "Manual Action"),
        _ => l(locale, "全部状态", "All States"),
    }
}

pub fn identity_kind_label(kind: &str) -> &'static str {
    identity_kind_label_for(kind, UiLocale::ZhCn)
}

pub fn identity_kind_label_for(kind: &str, locale: UiLocale) -> &'static str {
    match kind {
        "album_project" => l(locale, "专辑", "Album"),
        "release" => l(locale, "发行版", "Release"),
        "artist" => l(locale, "艺术家", "Artist"),
        "recording" => l(locale, "录音", "Recording"),
        _ => l(locale, "全部类型", "All Types"),
    }
}

pub fn loudness_status_label(status: &str) -> &'static str {
    loudness_status_label_for(status, UiLocale::ZhCn)
}

pub fn loudness_status_label_for(status: &str, locale: UiLocale) -> &'static str {
    match status {
        "measured" => l(locale, "已测量", "Measured"),
        "cached" => l(locale, "命中缓存", "Cached"),
        "skipped" => l(locale, "已跳过", "Skipped"),
        "failed" => l(locale, "失败", "Failed"),
        _ => l(locale, "等待中", "Pending"),
    }
}

pub fn playlist_export_format_options() -> Vec<(&'static str, &'static str)> {
    vec![
        ("m3u8", "M3U8"),
        ("m3u", "M3U"),
        ("pls", "PLS"),
        ("xspf", "XSPF"),
        ("csv", "CSV"),
    ]
}

fn audited(id: impl Into<String>, child: impl IntoElement) -> Div {
    let key = id.into();
    div()
        .flex()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(key.clone(), bounds, cx);
        })
        .child(child)
}

fn audited_col(id: impl Into<String>, child: impl IntoElement) -> Div {
    let key = id.into();
    div()
        .w_full()
        .flex()
        .flex_col()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(key.clone(), bounds, cx);
        })
        .child(child)
}

/// Theme-aware playlist header strip button matching `playlists.rs` header action buttons pixel-for-pixel.

impl LocalPagesView {
    /// Reusable compact maintenance strip mounted at the top of `LibraryMaintenance` (and `allSongs`
    /// via M1d 1-line hook). Keeps stable single-row pill coordinates so `T3-02` can click
    /// `library-health-open` followed by `library-duplicates-open` with zero occlusion.
    pub(super) fn render_song_list_maintenance_strip(
        &self,
        dark: bool,
        locale: UiLocale,
    ) -> AnyElement {
        let m = &self.model.maintenance;
        let in_workspace = self.model.detail_section == LibraryDetailSection::LibraryMaintenance;
        let fg = if dark { rgb(0xf1f5f9) } else { rgb(0x0f172a) };
        let muted = if dark { rgb(0x94a3b8) } else { rgb(0x64748b) };
        let border = if dark {
            rgba(0xffffff18)
        } else {
            rgba(0x0f172a18)
        };
        let pill_bg = if dark {
            rgba(0xffffff0b)
        } else {
            rgba(0x0f172a08)
        };
        let active_bg = if dark {
            rgba(0x2563eb2c)
        } else {
            rgba(0x2563eb18)
        };
        let active_border = if dark {
            rgba(0x60a5fa68)
        } else {
            rgba(0x2563eb66)
        };
        let active_fg = if dark { rgb(0x93c5fd) } else { rgb(0x1d4ed8) };

        let pill = |id: &'static str,
                    label: String,
                    active: bool,
                    action: MaintenanceAction| {
            let act = self.actions.clone();
            div()
                .on_children_prepainted(move |bounds, _, cx| {
                    twilight_ui::audit::record(id.to_string(), bounds, cx);
                })
                .id(id)
                .role(gpui::Role::Button)
                .h(px(30.0))
                .px(px(11.0))
                .rounded(px(8.0))
                .bg(if active { active_bg } else { pill_bg })
                .border_1()
                .border_color(if active { active_border } else { border })
                .text_size(px(12.0))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if active { active_fg } else { fg })
                .flex()
                .items_center()
                .gap(px(5.0))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                    act.dispatch(&LocalPagesAction::Maintenance(action.clone()));
                })
                .child(label)
        };

        let inbox_base = l(locale, "暂存箱", "Inbox");
        let inbox_label = if m.inbox_pending_count > 0 {
            format!("{inbox_base} ({})", m.inbox_pending_count)
        } else {
            inbox_base.to_string()
        };
        let health_base = l(locale, "曲库体检", "Health");
        let health_label = if m.health_issue_count > 0 {
            format!("{health_base} ({})", m.health_issue_count)
        } else {
            health_base.to_string()
        };
        let dup_base = l(locale, "重复检查", "Duplicates");
        let dup_label = if m.duplicate_group_count > 0 {
            format!("{dup_base} ({})", m.duplicate_group_count)
        } else {
            dup_base.to_string()
        };
        let loudness_base = l(locale, "响度分析", "Loudness");
        let loudness_label = if m.loudness_running {
            format!("{loudness_base} ({}/{})", m.loudness_completed, m.loudness_total)
        } else {
            loudness_base.to_string()
        };
        let rollback_base = l(locale, "标签回滚", "Tag Rollback");
        let rollback_label = if m.tag_journal_available {
            format!("{rollback_base} ({})", m.tag_journal_entry_count)
        } else {
            rollback_base.to_string()
        };

        div()
            .id("library-maintenance-strip")
            .w_full()
            .min_h(px(36.0))
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(muted)
                    .child(l(locale, "曲库维护", "Maintenance")),
            )
            .child(pill(
                "library-inbox-open",
                inbox_label,
                in_workspace && m.active_tool == MaintenanceTool::Inbox,
                if in_workspace {
                    MaintenanceAction::OpenTool(MaintenanceTool::Inbox)
                } else {
                    MaintenanceAction::OpenInbox
                },
            ))
            .child(pill(
                "library-health-open",
                health_label,
                in_workspace && m.active_tool == MaintenanceTool::Health,
                MaintenanceAction::OpenTool(MaintenanceTool::Health),
            ))
            .child(pill(
                "library-loudness-open",
                loudness_label,
                in_workspace && m.active_tool == MaintenanceTool::Loudness,
                if in_workspace {
                    MaintenanceAction::OpenTool(MaintenanceTool::Loudness)
                } else {
                    MaintenanceAction::OpenLoudness
                },
            ))
            .child(pill(
                "library-duplicates-open",
                dup_label,
                in_workspace && m.active_tool == MaintenanceTool::Duplicates,
                MaintenanceAction::OpenTool(MaintenanceTool::Duplicates),
            ))
            .child(pill(
                "batch-tag-writer-open",
                l(locale, "批量标签", "Batch Tags").to_string(),
                in_workspace && m.active_tool == MaintenanceTool::TagWriter,
                MaintenanceAction::OpenTool(MaintenanceTool::TagWriter),
            ))
            .child(pill(
                "tag-writer-rollback-open",
                rollback_label,
                false,
                MaintenanceAction::OpenTool(MaintenanceTool::TagWriter),
            ))
            .into_any_element()
    }

    /// Collapsible inline Playlist Repair panel shared by `local_pages/playlists.rs` and the
    /// `LibraryMaintenance` PlaylistRepair tool.
    pub(super) fn render_playlist_repair_inline_panel(
        &self,
        dark: bool,
        locale: UiLocale,
    ) -> AnyElement {
        let m = &self.model.maintenance;
        let fg = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };
        let muted = if dark { rgb(0x94a3b8) } else { rgb(0x64748b) };
        let border = if dark {
            rgba(0xffffff18)
        } else {
            rgba(0x0f172a18)
        };
        let card_bg = if dark {
            rgba(0x161922cc)
        } else {
            rgba(0xffffffe8)
        };
        let subtle_bg = if dark {
            rgba(0xffffff0a)
        } else {
            rgba(0x0f172a07)
        };
        let primary_soft = if dark {
            rgba(0x2563eb2c)
        } else {
            rgba(0x2563eb16)
        };
        let primary_fg = if dark { rgb(0x93c5fd) } else { rgb(0x1d4ed8) };

        // Build selectable list: prefer scanned repair candidates, falling back to non-aggregate shelf playlists.
        let candidates: Vec<RepairablePlaylistItem> = if !m.playlist_repair_candidates.is_empty() {
            m.playlist_repair_candidates.clone()
        } else {
            self.model
                .playlists
                .iter()
                .filter(|p| !p.is_aggregate)
                .map(|p| RepairablePlaylistItem {
                    id: p.id.clone(),
                    name: p.title.clone(),
                    kind: if p.external_source_label.is_some() {
                        "imported".to_string()
                    } else {
                        "manual".to_string()
                    },
                    revision: 0,
                    missing_count: 0,
                })
                .collect()
        };

        let selected_id = m
            .playlist_repair_target_id
            .clone()
            .or_else(|| candidates.first().map(|c| c.id.clone()));

        let mut playlist_chips = div().flex().flex_row().flex_wrap().gap(px(6.0));
        if candidates.is_empty() {
            playlist_chips = playlist_chips.child(
                div()
                    .text_size(px(12.0))
                    .text_color(muted)
                    .child(l(
                        locale,
                        "暂无可检查的本地或外部导入歌单。",
                        "No local or imported playlists to check.",
                    )),
            );
        } else {
            for (idx, item) in candidates.iter().enumerate() {
                let is_sel = selected_id.as_deref() == Some(item.id.as_str());
                let pid = item.id.clone();
                let act = self.actions.clone();
                let label = if item.missing_count > 0 {
                    if locale.is_en() {
                        format!("{} ({} missing)", item.name, item.missing_count)
                    } else {
                        format!("{}（缺失 {} 首）", item.name, item.missing_count)
                    }
                } else {
                    item.name.clone()
                };
                playlist_chips = playlist_chips.child(audited(
                    format!("playlist-repair-select-playlist-{idx}"),
                    div()
                        .id(SharedString::from(format!(
                            "playlist-repair-select-playlist-{idx}"
                        )))
                        .px(px(10.0))
                        .py(px(5.0))
                        .rounded(px(7.0))
                        .bg(if is_sel { primary_soft } else { subtle_bg })
                        .border_1()
                        .border_color(if is_sel { primary_fg } else { border })
                        .text_size(px(12.0))
                        .text_color(if is_sel { primary_fg } else { fg })
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            act.dispatch(&LocalPagesAction::Maintenance(
                                MaintenanceAction::SelectRepairPlaylist(pid.clone()),
                            ));
                        })
                        .child(label),
                ));
            }
        }

        let act_folder_change = self.actions.clone();
        let act_pick = self.actions.clone();
        let act_run = self.actions.clone();
        let act_commit = self.actions.clone();
        let act_close = self.actions.clone();
        let pick_target = selected_id.clone().unwrap_or_default();
        let run_target = selected_id.clone().unwrap_or_default();
        let folder_val = m.playlist_repair_folder.clone();
        let busy = m.playlist_repair_busy;

        let mut panel = div()
            .id("playlist-repair-panel")
            .w_full()
            .p(px(16.0))
            .rounded(px(12.0))
            .bg(card_bg)
            .border_1()
            .border_color(border)
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(14.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(fg)
                                    .child(l(locale, "修复缺失歌单文件", "Repair Missing Playlist Files")),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child(l(
                                        locale,
                                        "在独立临时索引中扫描新文件夹并按文件名/元数据唯一匹配，绝不静默删除未解决条目。",
                                        "Scans the new folder in an isolated temporary index for unique filename/metadata matches without silently removing unresolved entries.",
                                    )),
                            ),
                    )
                    .child(audited(
                        "playlist-repair-close",
                        BohrButton::new("playlist-repair-close", l(locale, "关闭", "Close"))
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Ghost)
                            .on_click(move |_, _, _| {
                                act_close.dispatch(&LocalPagesAction::Maintenance(
                                    MaintenanceAction::ClosePlaylistRepair,
                                ));
                            }),
                    )),
            )
            .child(playlist_chips)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(220.0))
                            .on_children_prepainted(|bounds, _, cx| {
                                twilight_ui::audit::record(
                                    "playlist-repair-folder-input".to_string(),
                                    bounds,
                                    cx,
                                );
                            })
                            .child(
                                BohrInput::new(
                                    "playlist-repair-folder-input",
                                    m.playlist_repair_folder.clone(),
                                )
                                .placeholder(l(
                                    locale,
                                    "输入或选择包含移动后音频文件的目录路径…",
                                    "Enter or pick the folder containing moved audio files…",
                                ))
                                .disabled(busy)
                                .on_change(move |value, _, _| {
                                    act_folder_change.dispatch(&LocalPagesAction::Maintenance(
                                        MaintenanceAction::SetRepairFolderInput(value),
                                    ));
                                }),
                            ),
                    )
                    .child(audited(
                        "playlist-repair-pick-folder",
                        BohrButton::new(
                            "playlist-repair-pick-folder",
                            l(locale, "选择扫描文件夹", "Choose Folder"),
                        )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .disabled(busy || pick_target.is_empty())
                            .on_click(move |_, _, _| {
                                act_pick.dispatch(&LocalPagesAction::Maintenance(
                                    MaintenanceAction::PickRepairFolder {
                                        playlist_id: pick_target.clone(),
                                    },
                                ));
                            }),
                    ))
                    .child(audited(
                        "playlist-repair-run",
                        BohrButton::new(
                            "playlist-repair-run",
                            if busy {
                                l(locale, "扫描中…", "Scanning…")
                            } else {
                                l(locale, "开始扫描", "Scan")
                            },
                        )
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Primary)
                        .disabled(busy || run_target.is_empty() || folder_val.trim().is_empty())
                        .on_click(move |_, _, _| {
                            act_run.dispatch(&LocalPagesAction::Maintenance(
                                MaintenanceAction::RunRepairPreview {
                                    playlist_id: run_target.clone(),
                                    folder: folder_val.clone(),
                                },
                            ));
                        }),
                    )),
            );

        if let Some(notice) = &m.playlist_action_notice
            && !notice.trim().is_empty()
        {
            panel = panel.child(
                div()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(7.0))
                    .bg(primary_soft)
                    .text_size(px(12.0))
                    .text_color(primary_fg)
                    .child(notice.clone()),
            );
        }

        if let Some(preview) = &m.playlist_repair_preview {
            let reloc_count = preview.relocations.len();
            panel = panel.child(audited_col(
                "playlist-repair-status",
                div()
                    .id("playlist-repair-status")
                    .p(px(12.0))
                    .rounded(px(9.0))
                    .bg(subtle_bg)
                    .border_1()
                    .border_color(border)
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(if locale.is_en() {
                                        format!(
                                            "\"{}\" preview: {} scanned · {} missing · {} fixable · {} ambiguous · {} unresolved",
                                            preview.playlist_name,
                                            preview.scanned_files,
                                            preview.missing_count,
                                            reloc_count,
                                            preview.ambiguous_count,
                                            preview.unresolved_count
                                        )
                                    } else {
                                        format!(
                                            "「{}」预览：扫描 {} 个文件 · 缺失 {} 首 · 可修复 {} 首 · 歧义 {} 首 · 未解决 {} 首",
                                            preview.playlist_name,
                                            preview.scanned_files,
                                            preview.missing_count,
                                            reloc_count,
                                            preview.ambiguous_count,
                                            preview.unresolved_count
                                        )
                                    }),
                            )
                            .child(audited(
                                "playlist-repair-commit",
                                BohrButton::new(
                                    "playlist-repair-commit",
                                    if locale.is_en() {
                                        format!("Apply Fixes ({reloc_count})")
                                    } else {
                                        format!("应用修复 ({reloc_count})")
                                    },
                                )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Primary)
                                .disabled(busy || reloc_count == 0)
                                .on_click(move |_, _, _| {
                                    act_commit.dispatch(&LocalPagesAction::Maintenance(
                                        MaintenanceAction::CommitPlaylistRepair,
                                    ));
                                }),
                            )),
                    )
                    .children(preview.relocations.iter().take(20).enumerate().map(|(i, rel)| {
                        audited_col(
                            format!("playlist-repair-entry-{i}"),
                            div()
                                .id(SharedString::from(format!("playlist-repair-entry-{i}")))
                                .px(px(10.0))
                                .py(px(6.0))
                                .rounded(px(7.0))
                                .bg(card_bg)
                                .border_1()
                                .border_color(border)
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .justify_between()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(fg)
                                                .child(format!("{} — {}", rel.title, rel.artist)),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(primary_fg)
                                                .child(rel.match_reason.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(muted)
                                        .child(format!("{} → {}", rel.from_path, rel.to_path)),
                                ),
                        )
                    }))
                    .when(!preview.ambiguous_items.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(0xf59e0b))
                                .child({
                                    let joined = preview
                                        .ambiguous_items
                                        .iter()
                                        .take(5)
                                        .cloned()
                                        .collect::<Vec<_>>()
                                        .join("；");
                                    if locale.is_en() {
                                        format!("Ambiguous matches (skipped auto-replace): {joined}")
                                    } else {
                                        format!("存在多匹配歧义（已跳过自动替换）：{joined}")
                                    }
                                }),
                        )
                    })
                    .when(!preview.unresolved_items.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(11.5))
                                .text_color(muted)
                                .child({
                                    let joined = preview
                                        .unresolved_items
                                        .iter()
                                        .take(5)
                                        .cloned()
                                        .collect::<Vec<_>>()
                                        .join("；");
                                    if locale.is_en() {
                                        format!("Unresolved (kept unchanged): {joined}")
                                    } else {
                                        format!("未找到匹配项（将完整保留原条目）：{joined}")
                                    }
                                }),
                        )
                    }),
            ));
        }

        audited_col("playlist-repair-panel", panel).into_any_element()
    }

    pub(super) fn render_maintenance_page(
        &mut self,
        dark: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let fg = if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) };
        let muted = if dark { rgb(0x8e98ab) } else { rgb(0x64748b) };
        let border_subtle = if dark {
            rgba(0xffffff16)
        } else {
            rgba(0x0f172a16)
        };
        let card_bg = if dark {
            rgba(0x161922cc)
        } else {
            rgba(0xffffffe4)
        };
        let subtle_bg = if dark {
            rgba(0xffffff0a)
        } else {
            rgba(0x0f172a07)
        };
        let primary_soft = if dark {
            rgba(0x2563eb2c)
        } else {
            rgba(0x2563eb16)
        };
        let primary_fg = if dark { rgb(0x93c5fd) } else { rgb(0x1d4ed8) };
        let danger_fg = if dark { rgb(0xf87171) } else { rgb(0xdc2626) };
        let danger_soft = rgba(0xef444420);

        let m = self.model.maintenance.clone();
        let active_tool = m.active_tool;

        let act_back = self.actions.clone();
        let act_refresh = self.actions.clone();
        let act_auto_new = self.actions.clone();
        let act_auto_hist = self.actions.clone();
        let act_stop_enrich = self.actions.clone();
        let act_tool_repair = self.actions.clone();
        let act_tool_identity = self.actions.clone();

        let body_panel = match active_tool {
            MaintenanceTool::Inbox => self.render_maint_inbox_panel(
                &m,
                dark,
                fg,
                muted,
                border_subtle,
                card_bg,
                subtle_bg,
                primary_soft,
                primary_fg,
                cx,
            ),
            MaintenanceTool::Health => self.render_maint_health_panel(
                &m,
                dark,
                fg,
                muted,
                border_subtle,
                card_bg,
                subtle_bg,
                primary_soft,
                primary_fg,
                cx,
            ),
            MaintenanceTool::Loudness => self.render_maint_loudness_panel(
                &m,
                dark,
                fg,
                muted,
                border_subtle,
                card_bg,
                subtle_bg,
                primary_soft,
                primary_fg,
                cx,
            ),
            MaintenanceTool::Duplicates => self.render_maint_duplicates_panel(
                &m,
                dark,
                fg,
                muted,
                border_subtle,
                card_bg,
                subtle_bg,
                primary_soft,
                primary_fg,
                danger_fg,
                locale,
            ),
            MaintenanceTool::TagWriter => self.render_maint_tag_writer_panel(
                &m,
                dark,
                fg,
                muted,
                border_subtle,
                card_bg,
                subtle_bg,
                primary_soft,
                primary_fg,
                danger_fg,
                cx,
            ),
            MaintenanceTool::PlaylistRepair => self.render_playlist_repair_inline_panel(dark, locale),
            MaintenanceTool::IdentityInbox => self.render_maint_identity_inbox_panel(
                &m,
                dark,
                fg,
                muted,
                border_subtle,
                card_bg,
                subtle_bg,
                primary_soft,
                primary_fg,
                cx,
            ),
        };

        div()
            .id("library-maintenance-page")
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .px(px(48.0))
            .pt(px(20.0))
            .pb(px(96.0))
            // Keep the exact reusable maintenance strip at the top so T3-02 coordinates never drift!
            .child(self.render_song_list_maintenance_strip(dark, locale))
            // Workspace Header + Secondary Tool Switchers
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(22.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(fg)
                                    .child(format!(
                                        "{} · {}",
                                        l(locale, "曲库维护与体检", "Library Maintenance & Health"),
                                        active_tool.label_for(locale)
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child(if locale.is_en() {
                                        format!(
                                            "Inbox pending: {} · Health issues: {} · Duplicate groups: {} · Tag rollback log: {}",
                                            m.inbox_pending_count,
                                            m.health_issue_count,
                                            m.duplicate_group_count,
                                            if m.tag_journal_available { "Undoable" } else { "None" }
                                        )
                                    } else {
                                        format!(
                                            "暂存箱待审：{} · 健康异常：{} · 重复分组：{} · 标签回滚日志：{}",
                                            m.inbox_pending_count,
                                            m.health_issue_count,
                                            m.duplicate_group_count,
                                            if m.tag_journal_available { "可撤销" } else { "无" }
                                        )
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.0))
                            .child(audited(
                                "maint-tool-playlist-repair",
                                BohrButton::new(
                                    "maint-tool-playlist-repair",
                                    l(locale, "歌单修复", "Playlist Repair"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(if active_tool == MaintenanceTool::PlaylistRepair {
                                        BohrButtonVariant::Primary
                                    } else {
                                        BohrButtonVariant::Secondary
                                    })
                                    .on_click(move |_, _, _| {
                                        act_tool_repair.dispatch(&LocalPagesAction::Maintenance(
                                            MaintenanceAction::OpenTool(
                                                MaintenanceTool::PlaylistRepair,
                                            ),
                                        ));
                                    }),
                            ))
                            .child(audited(
                                "maint-tool-identity-inbox",
                                BohrButton::new(
                                    "maint-tool-identity-inbox",
                                    if m.identity_inbox_total > 0 {
                                        if locale.is_en() {
                                            format!("Identity Review ({})", m.identity_inbox_total)
                                        } else {
                                            format!("身份复核 ({})", m.identity_inbox_total)
                                        }
                                    } else {
                                        l(locale, "身份复核", "Identity Review").to_string()
                                    },
                                )
                                .size(BohrButtonSize::Sm)
                                .variant(if active_tool == MaintenanceTool::IdentityInbox {
                                    BohrButtonVariant::Primary
                                } else {
                                    BohrButtonVariant::Secondary
                                })
                                .on_click(move |_, _, _| {
                                    act_tool_identity.dispatch(&LocalPagesAction::Maintenance(
                                        MaintenanceAction::OpenTool(MaintenanceTool::IdentityInbox),
                                    ));
                                }),
                            ))
                            .child(audited(
                                "maint-refresh",
                                BohrButton::new("maint-refresh", l(locale, "刷新", "Refresh"))
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(move |_, _, _| {
                                        act_refresh.dispatch(&LocalPagesAction::Maintenance(
                                            MaintenanceAction::Refresh,
                                        ));
                                    }),
                            ))
                            .child(audited(
                                "maint-back-tracks",
                                BohrButton::new(
                                    "maint-back-tracks",
                                    l(locale, "返回歌曲列表", "Back to Tracks"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Ghost)
                                    .on_click(move |_, _, _| {
                                        act_back.dispatch(&LocalPagesAction::SetDetailSection(
                                            LibraryDetailSection::Tracks,
                                        ));
                                    }),
                            )),
                    ),
            )
            // F9 Auto-Enrichment Scheduler & Global Stop-All Bar
            .child(
                div()
                    .px(px(14.0))
                    .py(px(10.0))
                    .rounded(px(10.0))
                    .bg(card_bg)
                    .border_1()
                    .border_color(border_subtle)
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(l(locale, "自动资料补全调度", "Auto-Enrichment Scheduler")),
                            )
                            .child(audited(
                                "maint-auto-enrichment-new",
                                div()
                                    .id("maint-auto-enrichment-new")
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(px(7.0))
                                    .bg(if m.auto_new_imports {
                                        primary_soft
                                    } else {
                                        subtle_bg
                                    })
                                    .border_1()
                                    .border_color(if m.auto_new_imports {
                                        primary_fg
                                    } else {
                                        border_subtle
                                    })
                                    .text_size(px(11.5))
                                    .text_color(if m.auto_new_imports { primary_fg } else { muted })
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.model.maintenance.auto_new_imports =
                                                !this.model.maintenance.auto_new_imports;
                                            act_auto_new.dispatch(&LocalPagesAction::Maintenance(
                                                MaintenanceAction::ToggleAutoNewImports,
                                            ));
                                            cx.notify();
                                        }),
                                    )
                                    .child(if locale.is_en() {
                                        format!(
                                            "Auto-enrich new imports: {}",
                                            if m.auto_new_imports { "On" } else { "Off" }
                                        )
                                    } else {
                                        format!(
                                            "新入库自动补全：{}",
                                            if m.auto_new_imports { "开启" } else { "关闭" }
                                        )
                                    }),
                            ))
                            .child(audited(
                                "maint-auto-enrichment-history",
                                div()
                                    .id("maint-auto-enrichment-history")
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(px(7.0))
                                    .bg(if m.auto_history {
                                        primary_soft
                                    } else {
                                        subtle_bg
                                    })
                                    .border_1()
                                    .border_color(if m.auto_history {
                                        primary_fg
                                    } else {
                                        border_subtle
                                    })
                                    .text_size(px(11.5))
                                    .text_color(if m.auto_history { primary_fg } else { muted })
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.model.maintenance.auto_history =
                                                !this.model.maintenance.auto_history;
                                            act_auto_hist.dispatch(&LocalPagesAction::Maintenance(
                                                MaintenanceAction::ToggleAutoHistory,
                                            ));
                                            cx.notify();
                                        }),
                                    )
                                    .child(if locale.is_en() {
                                        format!(
                                            "Backfill existing library: {}",
                                            if m.auto_history { "On" } else { "Off" }
                                        )
                                    } else {
                                        format!(
                                            "历史曲库补全：{}",
                                            if m.auto_history { "开启" } else { "关闭" }
                                        )
                                    }),
                            ))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(if m.active_enrichment_jobs > 0 {
                                        if locale.is_en() {
                                            format!("Running jobs: {}", m.active_enrichment_jobs)
                                        } else {
                                            format!("运行中任务：{}", m.active_enrichment_jobs)
                                        }
                                    } else {
                                        l(locale, "后台补全空闲", "Background enrichment idle")
                                            .to_string()
                                    }),
                            ),
                    )
                    .child(audited(
                        "maint-stop-enrichment",
                        BohrButton::new(
                            "maint-stop-enrichment",
                            if m.enrichment_stopping {
                                l(locale, "正在停止补全…", "Stopping enrichment…")
                            } else {
                                l(locale, "停止全部补全", "Stop All Enrichment")
                            },
                        )
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Danger)
                        .disabled(m.enrichment_stopping)
                        .on_click(move |_, _, _| {
                            act_stop_enrich.dispatch(&LocalPagesAction::Maintenance(
                                MaintenanceAction::StopAllEnrichment {
                                    pause_automatic: false,
                                },
                            ));
                        }),
                    )),
            )
            // Status & Error Banners
            .when_some(m.status_notice.clone().filter(|s| !s.trim().is_empty()), |d, msg| {
                d.child(
                    div()
                        .px(px(12.0))
                        .py(px(8.0))
                        .rounded(px(9.0))
                        .bg(primary_soft)
                        .text_size(px(12.0))
                        .text_color(primary_fg)
                        .child(msg),
                )
            })
            .when_some(m.error.clone().filter(|s| !s.trim().is_empty()), |d, err| {
                d.child(
                    div()
                        .px(px(12.0))
                        .py(px(8.0))
                        .rounded(px(9.0))
                        .bg(danger_soft)
                        .text_size(px(12.0))
                        .text_color(danger_fg)
                        .child(err),
                )
            })
            // Active Scrollable Workspace Body
            .child(
                div()
                    .id("library-maintenance-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(body_panel),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_maint_inbox_panel(
        &self,
        m: &MaintenanceModel,
        _dark: bool,
        fg: gpui::Rgba,
        muted: gpui::Rgba,
        border: gpui::Rgba,
        card_bg: gpui::Rgba,
        subtle_bg: gpui::Rgba,
        primary_soft: gpui::Rgba,
        primary_fg: gpui::Rgba,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let active_tab = m.effective_inbox_tab().to_string();
        let active_status = m.effective_inbox_status_filter().to_string();
        let filtered = m.filtered_inbox_items();

        let mut kind_tabs = div().flex().flex_row().flex_wrap().gap(px(6.0));
        for (key, label) in [
            ("all", l(locale, "全部", "All")),
            ("cover", l(locale, "封面", "Covers")),
            ("tags", l(locale, "标签", "Tags")),
            ("enrichment", l(locale, "资料审核", "Metadata Review")),
            ("duplicate", l(locale, "重复", "Duplicates")),
        ] {
            let sel = active_tab == key;
            let k = key.to_string();
            let act = self.actions.clone();
            kind_tabs = kind_tabs.child(audited(
                format!("library-inbox-tab-{key}"),
                div()
                    .id(SharedString::from(format!("library-inbox-tab-{key}")))
                    .px(px(10.0))
                    .py(px(5.0))
                    .rounded(px(7.0))
                    .bg(if sel { primary_soft } else { subtle_bg })
                    .border_1()
                    .border_color(if sel { primary_fg } else { border })
                    .text_size(px(12.0))
                    .text_color(if sel { primary_fg } else { fg })
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.model.maintenance.inbox_tab = k.clone();
                            act.dispatch(&LocalPagesAction::Maintenance(
                                MaintenanceAction::SetInboxTab(k.clone()),
                            ));
                            cx.notify();
                        }),
                    )
                    .child(label),
            ));
        }

        let mut status_pills = div().flex().flex_row().flex_wrap().gap(px(6.0));
        for (key, label, count) in [
            ("pending", l(locale, "待处理", "Pending"), m.inbox_pending_count),
            ("ignored", l(locale, "已忽略", "Ignored"), m.inbox_ignored_count),
            ("done", l(locale, "已完成", "Done"), m.inbox_done_count),
        ] {
            let sel = active_status == key;
            let k = key.to_string();
            let act = self.actions.clone();
            status_pills = status_pills.child(audited(
                format!("library-inbox-filter-{key}"),
                div()
                    .id(SharedString::from(format!("library-inbox-filter-{key}")))
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded_full()
                    .bg(if sel { primary_soft } else { subtle_bg })
                    .border_1()
                    .border_color(if sel { primary_fg } else { border })
                    .text_size(px(11.5))
                    .text_color(if sel { primary_fg } else { muted })
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.model.maintenance.inbox_status_filter = k.clone();
                            act.dispatch(&LocalPagesAction::Maintenance(
                                MaintenanceAction::SetInboxStatusFilter(k.clone()),
                            ));
                            cx.notify();
                        }),
                    )
                    .child(format!("{label} ({count})")),
            ));
        }

        let act_refresh = self.actions.clone();
        let act_clear_ignored = self.actions.clone();
        let mut rows = div().flex().flex_col().gap(px(8.0));
        if m.inbox_loading {
            rows = rows.child(
                div()
                    .p(px(20.0))
                    .text_size(px(12.5))
                    .text_color(muted)
                    .child(l(locale, "正在汇总曲库暂存箱…", "Summarizing library inbox…")),
            );
        } else if filtered.is_empty() {
            rows = rows.child(
                div()
                    .p(px(24.0))
                    .rounded(px(10.0))
                    .bg(subtle_bg)
                    .text_size(px(13.0))
                    .text_color(muted)
                    .child(l(
                        locale,
                        "当前筛选条件下没有暂存箱条目。",
                        "No inbox items match the current filter.",
                    )),
            );
        } else {
            for (display_idx, (_, item)) in filtered.iter().take(60).enumerate() {
                let issue_key = item.issue_key.clone();
                let fp = item.fingerprint.clone();
                let is_pending = item.status.is_empty() || item.status == "pending";
                let act_done = self.actions.clone();
                let act_ignore = self.actions.clone();
                let act_restore = self.actions.clone();
                let key_done = issue_key.clone();
                let fp_done = fp.clone();
                let key_ign = issue_key.clone();
                let fp_ign = fp.clone();
                let key_res = issue_key.clone();
                let fp_res = fp.clone();

                let mut action_btns = div().flex().flex_row().gap(px(6.0));
                if is_pending {
                    action_btns = action_btns
                        .child(audited(
                            format!("library-inbox-done-{display_idx}"),
                            BohrButton::new(
                                format!("library-inbox-done-{display_idx}"),
                                l(locale, "标记完成", "Mark Done"),
                            )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Primary)
                                .on_click(move |_, _, _| {
                                    act_done.dispatch(&LocalPagesAction::Maintenance(
                                        MaintenanceAction::SetInboxDecision {
                                            issue_key: key_done.clone(),
                                            fingerprint: fp_done.clone(),
                                            status: "done".to_string(),
                                        },
                                    ));
                                }),
                        ))
                        .child(audited(
                            format!("library-inbox-ignore-{display_idx}"),
                            BohrButton::new(
                                format!("library-inbox-ignore-{display_idx}"),
                                l(locale, "忽略", "Ignore"),
                            )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Secondary)
                                .on_click(move |_, _, _| {
                                    act_ignore.dispatch(&LocalPagesAction::Maintenance(
                                        MaintenanceAction::SetInboxDecision {
                                            issue_key: key_ign.clone(),
                                            fingerprint: fp_ign.clone(),
                                            status: "ignored".to_string(),
                                        },
                                    ));
                                }),
                        ));
                } else {
                    action_btns = action_btns.child(audited(
                        format!("library-inbox-restore-{display_idx}"),
                        BohrButton::new(
                            format!("library-inbox-restore-{display_idx}"),
                            l(locale, "恢复待处理", "Restore to Pending"),
                        )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .on_click(move |_, _, _| {
                                act_restore.dispatch(&LocalPagesAction::Maintenance(
                                    MaintenanceAction::SetInboxDecision {
                                        issue_key: key_res.clone(),
                                        fingerprint: fp_res.clone(),
                                        status: "pending".to_string(),
                                    },
                                ));
                            }),
                    ));
                }

                rows = rows.child(audited_col(
                    format!("library-inbox-row-{display_idx}"),
                    div()
                        .id(SharedString::from(format!(
                            "library-inbox-row-{display_idx}"
                        )))
                        .p(px(12.0))
                        .rounded(px(10.0))
                        .bg(subtle_bg)
                        .border_1()
                        .border_color(border)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .px(px(6.0))
                                                .py(px(1.5))
                                                .rounded(px(5.0))
                                                .bg(primary_soft)
                                                .text_size(px(10.5))
                                                .text_color(primary_fg)
                                                .child(inbox_kind_label_for(&item.kind, locale)),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(fg)
                                                .text_ellipsis()
                                                .child(item.title.clone()),
                                        ),
                                )
                                .when(!item.subtitle.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .child(item.subtitle.clone()),
                                    )
                                })
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(muted)
                                        .child(item.detail.clone()),
                                ),
                        )
                        .child(action_btns),
                ));
            }
        }

        audited_col(
            "library-inbox-panel",
            div()
                .id("library-inbox-panel")
                .p(px(16.0))
                .rounded(px(12.0))
                .bg(card_bg)
                .border_1()
                .border_color(border)
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(kind_tabs)
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(px(8.0))
                                .child(audited(
                                    "library-inbox-refresh",
                                    BohrButton::new(
                                        "library-inbox-refresh",
                                        l(locale, "重新汇总", "Resummarize"),
                                    )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Secondary)
                                        .on_click(move |_, _, _| {
                                            act_refresh.dispatch(&LocalPagesAction::Maintenance(
                                                MaintenanceAction::RefreshInbox,
                                            ));
                                        }),
                                ))
                                .child(audited(
                                    "library-inbox-clear-ignored",
                                    BohrButton::new(
                                        "library-inbox-clear-ignored",
                                        l(locale, "清空已忽略", "Clear Ignored"),
                                    )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Ghost)
                                        .disabled(m.inbox_ignored_count == 0)
                                        .on_click(move |_, _, _| {
                                            act_clear_ignored.dispatch(
                                                &LocalPagesAction::Maintenance(
                                                    MaintenanceAction::ClearIgnoredInbox,
                                                ),
                                            );
                                        }),
                                )),
                        ),
                )
                .child(status_pills)
                .child(rows),
        )
        .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_maint_health_panel(
        &self,
        m: &MaintenanceModel,
        _dark: bool,
        fg: gpui::Rgba,
        muted: gpui::Rgba,
        border: gpui::Rgba,
        card_bg: gpui::Rgba,
        subtle_bg: gpui::Rgba,
        primary_soft: gpui::Rgba,
        primary_fg: gpui::Rgba,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let active_cat = m.effective_health_category_filter().to_string();
        let active_state = m.effective_health_state_filter().to_string();
        let filtered = m.filtered_health_findings();
        let total_pages = filtered.len().div_ceil(HEALTH_PAGE_SIZE).max(1);
        let page = m.health_page.min(total_pages.saturating_sub(1));
        let start = page * HEALTH_PAGE_SIZE;
        let page_slice = &filtered[start.min(filtered.len())..(start + HEALTH_PAGE_SIZE).min(filtered.len())];

        let act_scan = self.actions.clone();
        let act_repair = self.actions.clone();
        let act_cleanup = self.actions.clone();

        let metric = |label: &'static str, value: usize| {
            div()
                .px(px(12.0))
                .py(px(8.0))
                .rounded(px(9.0))
                .bg(subtle_bg)
                .border_1()
                .border_color(border)
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(div().text_size(px(11.0)).text_color(muted).child(label))
                .child(
                    div()
                        .text_size(px(16.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(fg)
                        .child(value.to_string()),
                )
        };

        let mut cat_chips = div().flex().flex_row().flex_wrap().gap(px(6.0));
        for cat in [
            "all",
            "missing_file",
            "track_tags",
            "track_cover",
            "track_genre",
            "artist_identity",
            "album_identity",
            "release_identity",
        ] {
            let sel = active_cat == cat;
            let c = cat.to_string();
            let act = self.actions.clone();
            cat_chips = cat_chips.child(audited(
                format!("library-health-category-{cat}"),
                div()
                    .id(SharedString::from(format!("library-health-category-{cat}")))
                    .px(px(9.0))
                    .py(px(4.0))
                    .rounded(px(7.0))
                    .bg(if sel { primary_soft } else { subtle_bg })
                    .border_1()
                    .border_color(if sel { primary_fg } else { border })
                    .text_size(px(11.5))
                    .text_color(if sel { primary_fg } else { fg })
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.model.maintenance.health_category_filter = c.clone();
                            this.model.maintenance.health_page = 0;
                            act.dispatch(&LocalPagesAction::Maintenance(
                                MaintenanceAction::SetHealthCategory(c.clone()),
                            ));
                            cx.notify();
                        }),
                    )
                    .child(health_category_label_for(cat, locale)),
            ));
        }

        let mut state_chips = div().flex().flex_row().flex_wrap().gap(px(6.0));
        for st in ["all", "ready", "processing", "review", "blocked", "failed", "manual"] {
            let sel = active_state == st;
            let s = st.to_string();
            let act = self.actions.clone();
            state_chips = state_chips.child(audited(
                format!("library-health-state-{st}"),
                div()
                    .id(SharedString::from(format!("library-health-state-{st}")))
                    .px(px(9.0))
                    .py(px(3.5))
                    .rounded_full()
                    .bg(if sel { primary_soft } else { subtle_bg })
                    .border_1()
                    .border_color(if sel { primary_fg } else { border })
                    .text_size(px(11.0))
                    .text_color(if sel { primary_fg } else { muted })
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.model.maintenance.health_state_filter = s.clone();
                            this.model.maintenance.health_page = 0;
                            act.dispatch(&LocalPagesAction::Maintenance(
                                MaintenanceAction::SetHealthState(s.clone()),
                            ));
                            cx.notify();
                        }),
                    )
                    .child(health_state_label_for(st, locale)),
            ));
        }

        let mut rows = div().flex().flex_col().gap(px(8.0));
        if m.health_loading {
            rows = rows.child(
                div()
                    .p(px(18.0))
                    .text_size(px(12.5))
                    .text_color(muted)
                    .child(l(
                        locale,
                        "正在扫描曲库文件与元数据健康状态…",
                        "Scanning library files and metadata health…",
                    )),
            );
        } else if page_slice.is_empty() {
            rows = rows.child(
                div()
                    .p(px(22.0))
                    .rounded(px(10.0))
                    .bg(subtle_bg)
                    .text_size(px(13.0))
                    .text_color(muted)
                    .child(l(
                        locale,
                        "未发现符合条件的曲库健康异常。",
                        "No library health issues match the current filter.",
                    )),
            );
        } else {
            for (display_idx, (_, row)) in page_slice.iter().enumerate() {
                let entity_id = row.entity_id.clone();
                let is_track_tag = matches!(
                    row.category.as_str(),
                    "track_tags" | "track_cover" | "track_genre"
                );
                let act_tag = self.actions.clone();
                rows = rows.child(audited_col(
                    format!("library-health-row-{display_idx}"),
                    div()
                        .id(SharedString::from(format!(
                            "library-health-row-{display_idx}"
                        )))
                        .p(px(11.0))
                        .rounded(px(9.0))
                        .bg(subtle_bg)
                        .border_1()
                        .border_color(border)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.5))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .px(px(6.0))
                                                .py(px(1.5))
                                                .rounded(px(5.0))
                                                .bg(primary_soft)
                                                .text_size(px(10.5))
                                                .text_color(primary_fg)
                                                .child(health_category_label_for(
                                                    &row.category,
                                                    locale,
                                                )),
                                        )
                                        .child(
                                            div()
                                                .px(px(6.0))
                                                .py(px(1.5))
                                                .rounded(px(5.0))
                                                .bg(card_bg)
                                                .text_size(px(10.5))
                                                .text_color(muted)
                                                .child(health_state_label_for(&row.state, locale)),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(fg)
                                                .text_ellipsis()
                                                .child(row.title.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(muted)
                                        .child(row.detail.clone()),
                                ),
                        )
                        .when(is_track_tag, |d| {
                            d.child(
                                BohrButton::new(
                                    format!("library-health-edit-{display_idx}"),
                                    l(locale, "编辑标签", "Edit Tags"),
                                )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Secondary)
                                .on_click(move |_, _, _| {
                                    act_tag.dispatch(&LocalPagesAction::Maintenance(
                                        MaintenanceAction::OpenHealthTrackTagWriter(
                                            entity_id.clone(),
                                        ),
                                    ));
                                }),
                            )
                        }),
                ));
            }
        }

        let act_prev = self.actions.clone();
        let act_next = self.actions.clone();
        let prev_page = page.saturating_sub(1);
        let next_page = (page + 1).min(total_pages.saturating_sub(1));

        audited_col(
            "library-health-panel",
            div()
                .id("library-health-panel")
                .p(px(16.0))
                .rounded(px(12.0))
                .bg(card_bg)
                .border_1()
                .border_color(border)
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .gap(px(8.0))
                                .child(metric(
                                    l(locale, "总曲目", "Total Tracks"),
                                    m.health_total_tracks,
                                ))
                                .child(metric(
                                    l(locale, "缺失文件", "Missing Files"),
                                    m.health_missing_count,
                                ))
                                .child(metric(
                                    l(locale, "标签缺口", "Tag Gaps"),
                                    m.health_tag_gap_count,
                                ))
                                .child(metric(
                                    l(locale, "封面缺失", "Missing Covers"),
                                    m.health_cover_gap_count,
                                ))
                                .child(metric(
                                    l(locale, "流派缺失", "Missing Genres"),
                                    m.health_genre_gap_count,
                                ))
                                .child(metric(
                                    l(locale, "资料缺口", "Metadata Gaps"),
                                    m.health_metadata_gap_count,
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .gap(px(8.0))
                                .child(audited(
                                    "library-health-scan",
                                    BohrButton::new(
                                        "library-health-scan",
                                        if m.health_loading {
                                            l(locale, "体检中…", "Scanning…")
                                        } else {
                                            l(locale, "立即体检", "Scan Now")
                                        },
                                    )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Primary)
                                    .disabled(m.health_loading)
                                    .on_click(move |_, _, _| {
                                        act_scan.dispatch(&LocalPagesAction::Maintenance(
                                            MaintenanceAction::ScanHealth,
                                        ));
                                    }),
                                ))
                                .child(audited(
                                    "library-health-repair-all",
                                    BohrButton::new(
                                        "library-health-repair-all",
                                        l(locale, "清理失效记录", "Prune Stale Records"),
                                    )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Secondary)
                                        .disabled(m.health_missing_count == 0)
                                        .on_click(move |_, _, _| {
                                            act_repair.dispatch(&LocalPagesAction::Maintenance(
                                                MaintenanceAction::RepairHealthMissing,
                                            ));
                                        }),
                                ))
                                .child(audited(
                                    "library-health-cleanup-missing",
                                    BohrButton::new(
                                        "library-health-cleanup-missing",
                                        l(locale, "清理缺失文件", "Clean Missing Files"),
                                    )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Ghost)
                                        .disabled(m.health_missing_count == 0)
                                        .on_click(move |_, _, _| {
                                            act_cleanup.dispatch(&LocalPagesAction::Maintenance(
                                                MaintenanceAction::RepairHealthMissing,
                                            ));
                                        }),
                                )),
                        ),
                )
                .child(cat_chips)
                .child(state_chips)
                .child(rows)
                .when(filtered.len() > HEALTH_PAGE_SIZE, |d| {
                    d.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(audited(
                                "library-health-page-prev",
                                BohrButton::new(
                                    "library-health-page-prev",
                                    l(locale, "上一页", "Previous"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .disabled(page == 0)
                                    .on_click(move |_, _, _| {
                                        act_prev.dispatch(&LocalPagesAction::Maintenance(
                                            MaintenanceAction::SetHealthPage(prev_page),
                                        ));
                                    }),
                            ))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child(if locale.is_en() {
                                        format!(
                                            "Page {} / {} ({} items)",
                                            page + 1,
                                            total_pages,
                                            filtered.len()
                                        )
                                    } else {
                                        format!(
                                            "第 {} / {} 页（共 {} 项）",
                                            page + 1,
                                            total_pages,
                                            filtered.len()
                                        )
                                    }),
                            )
                            .child(audited(
                                "library-health-page-next",
                                BohrButton::new(
                                    "library-health-page-next",
                                    l(locale, "下一页", "Next"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .disabled(page + 1 >= total_pages)
                                    .on_click(move |_, _, _| {
                                        act_next.dispatch(&LocalPagesAction::Maintenance(
                                            MaintenanceAction::SetHealthPage(next_page),
                                        ));
                                    }),
                            )),
                    )
                }),
        )
        .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_maint_loudness_panel(
        &self,
        m: &MaintenanceModel,
        _dark: bool,
        fg: gpui::Rgba,
        muted: gpui::Rgba,
        border: gpui::Rgba,
        card_bg: gpui::Rgba,
        subtle_bg: gpui::Rgba,
        primary_soft: gpui::Rgba,
        primary_fg: gpui::Rgba,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let mode = m.effective_loudness_mode().to_string();
        let write_tags = m.loudness_write_tags;
        let running = m.loudness_running;
        let pct = if m.loudness_total > 0 {
            (m.loudness_completed as f32 / m.loudness_total as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };

        let act_track = self.actions.clone();
        let act_album = self.actions.clone();
        let act_write = self.actions.clone();
        let act_start = self.actions.clone();
        let act_cancel = self.actions.clone();
        let act_clear = self.actions.clone();

        let mut rows = div().flex().flex_col().gap(px(6.0));
        if m.loudness_items.is_empty() {
            rows = rows.child(
                div()
                    .p(px(20.0))
                    .rounded(px(9.0))
                    .bg(subtle_bg)
                    .text_size(px(12.5))
                    .text_color(muted)
                    .child(l(
                        locale,
                        "尚未运行离线 EBU R128 响度分析。分析仅离线解码，不会占用扬声器输出。",
                        "Offline EBU R128 loudness analysis has not been run yet. Decoding runs offline without using audio output.",
                    )),
            );
        } else {
            for (idx, item) in m.loudness_items.iter().take(60).enumerate() {
                let rg_val = if mode == "album" {
                    item.replaygain_album_db.or(item.replaygain_track_db)
                } else {
                    item.replaygain_track_db
                };
                rows = rows.child(audited_col(
                    format!("library-loudness-row-{idx}"),
                    div()
                        .id(SharedString::from(format!("library-loudness-row-{idx}")))
                        .px(px(12.0))
                        .py(px(8.0))
                        .rounded(px(8.0))
                        .bg(subtle_bg)
                        .border_1()
                        .border_color(border)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(fg)
                                        .text_ellipsis()
                                        .child(item.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(muted)
                                        .child(
                                            item.reason
                                                .clone()
                                                .filter(|s| !s.trim().is_empty())
                                                .unwrap_or_else(|| {
                                                    format!("{} · {}", item.artist, item.album)
                                                }),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .text_size(px(11.5))
                                .text_color(muted)
                                .child(format_finite_lufs(item.integrated_lufs))
                                .child(format_finite_db(item.true_peak_dbtp, "dBTP"))
                                .child(format_finite_db(rg_val, "dB"))
                                .child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(5.0))
                                        .bg(primary_soft)
                                        .text_color(primary_fg)
                                        .child(loudness_status_label_for(&item.status, locale)),
                                ),
                        ),
                ));
            }
        }

        audited_col(
            "library-loudness-panel",
            div()
                .id("library-loudness-panel")
                .p(px(16.0))
                .rounded(px(12.0))
                .bg(card_bg)
                .border_1()
                .border_color(border)
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(audited(
                                    "library-loudness-mode-track",
                                    div()
                                        .id("library-loudness-mode-track")
                                        .px(px(10.0))
                                        .py(px(5.0))
                                        .rounded(px(7.0))
                                        .bg(if mode == "track" {
                                            primary_soft
                                        } else {
                                            subtle_bg
                                        })
                                        .border_1()
                                        .border_color(if mode == "track" {
                                            primary_fg
                                        } else {
                                            border
                                        })
                                        .text_size(px(12.0))
                                        .text_color(if mode == "track" { primary_fg } else { fg })
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.model.maintenance.loudness_mode =
                                                    "track".to_string();
                                                act_track.dispatch(&LocalPagesAction::Maintenance(
                                                    MaintenanceAction::SetLoudnessMode(
                                                        "track".to_string(),
                                                    ),
                                                ));
                                                cx.notify();
                                            }),
                                        )
                                        .child(l(locale, "按单曲分析 (Track)", "Analyze by Track")),
                                ))
                                .child(audited(
                                    "library-loudness-mode-album",
                                    div()
                                        .id("library-loudness-mode-album")
                                        .px(px(10.0))
                                        .py(px(5.0))
                                        .rounded(px(7.0))
                                        .bg(if mode == "album" {
                                            primary_soft
                                        } else {
                                            subtle_bg
                                        })
                                        .border_1()
                                        .border_color(if mode == "album" {
                                            primary_fg
                                        } else {
                                            border
                                        })
                                        .text_size(px(12.0))
                                        .text_color(if mode == "album" { primary_fg } else { fg })
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.model.maintenance.loudness_mode =
                                                    "album".to_string();
                                                act_album.dispatch(&LocalPagesAction::Maintenance(
                                                    MaintenanceAction::SetLoudnessMode(
                                                        "album".to_string(),
                                                    ),
                                                ));
                                                cx.notify();
                                            }),
                                        )
                                        .child(l(locale, "按专辑分析 (Album)", "Analyze by Album")),
                                ))
                                .child(audited(
                                    "library-loudness-write-tags-toggle",
                                    div()
                                        .id("library-loudness-write-tags-toggle")
                                        .px(px(10.0))
                                        .py(px(5.0))
                                        .rounded(px(7.0))
                                        .bg(if write_tags { primary_soft } else { subtle_bg })
                                        .border_1()
                                        .border_color(if write_tags { primary_fg } else { border })
                                        .text_size(px(12.0))
                                        .text_color(if write_tags { primary_fg } else { muted })
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.model.maintenance.loudness_write_tags =
                                                    !this.model.maintenance.loudness_write_tags;
                                                act_write.dispatch(&LocalPagesAction::Maintenance(
                                                    MaintenanceAction::ToggleLoudnessWriteTags,
                                                ));
                                                cx.notify();
                                            }),
                                        )
                                        .child(if write_tags {
                                            l(
                                                locale,
                                                "☑ 写入 ReplayGain / R128 标签",
                                                "☑ Write ReplayGain / R128 Tags",
                                            )
                                        } else {
                                            l(
                                                locale,
                                                "☐ 写入 ReplayGain / R128 标签",
                                                "☐ Write ReplayGain / R128 Tags",
                                            )
                                        }),
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(px(8.0))
                                .child(audited(
                                    "library-loudness-start",
                                    BohrButton::new(
                                        "library-loudness-start",
                                        if running {
                                            l(locale, "分析中…", "Analyzing…")
                                        } else {
                                            l(locale, "开始离线扫描", "Start Offline Scan")
                                        },
                                    )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Primary)
                                    .disabled(running)
                                    .on_click(move |_, _, _| {
                                        act_start.dispatch(&LocalPagesAction::Maintenance(
                                            MaintenanceAction::StartLoudnessScan,
                                        ));
                                    }),
                                ))
                                .child(audited(
                                    "library-loudness-cancel",
                                    BohrButton::new(
                                        "library-loudness-cancel",
                                        l(locale, "停止扫描", "Stop Scan"),
                                    )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Danger)
                                        .disabled(!running)
                                        .on_click(move |_, _, _| {
                                            act_cancel.dispatch(&LocalPagesAction::Maintenance(
                                                MaintenanceAction::StopLoudnessScan,
                                            ));
                                        }),
                                ))
                                .child(audited(
                                    "library-loudness-clear-cache",
                                    BohrButton::new(
                                        "library-loudness-clear-cache",
                                        l(locale, "清除缓存", "Clear Cache"),
                                    )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Ghost)
                                        .disabled(running)
                                        .on_click(move |_, _, _| {
                                            act_clear.dispatch(&LocalPagesAction::Maintenance(
                                                MaintenanceAction::ClearLoudnessCache,
                                            ));
                                        }),
                                )),
                        ),
                )
                .child(audited_col(
                    "library-loudness-progress",
                    div()
                        .id("library-loudness-progress")
                        .p(px(12.0))
                        .rounded(px(9.0))
                        .bg(subtle_bg)
                        .border_1()
                        .border_color(border)
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .justify_between()
                                .text_size(px(12.0))
                                .text_color(fg)
                                .child(if locale.is_en() {
                                    format!(
                                        "Progress: {} / {} · Measured {} · Cached {} · Skipped {} · Failed {}",
                                        m.loudness_completed,
                                        m.loudness_total,
                                        m.loudness_measured,
                                        m.loudness_cached,
                                        m.loudness_skipped,
                                        m.loudness_failed
                                    )
                                } else {
                                    format!(
                                        "进度：{} / {} · 已测 {} · 缓存 {} · 跳过 {} · 失败 {}",
                                        m.loudness_completed,
                                        m.loudness_total,
                                        m.loudness_measured,
                                        m.loudness_cached,
                                        m.loudness_skipped,
                                        m.loudness_failed
                                    )
                                })
                                .child(
                                    div()
                                        .text_color(muted)
                                        .child(m.loudness_current_title.clone()),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(6.0))
                                .rounded_full()
                                .bg(border)
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(pct))
                                        .rounded_full()
                                        .bg(rgb(0x3b82f6)),
                                ),
                        ),
                ))
                .child(rows),
        )
        .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_maint_duplicates_panel(
        &self,
        m: &MaintenanceModel,
        _dark: bool,
        fg: gpui::Rgba,
        muted: gpui::Rgba,
        border: gpui::Rgba,
        card_bg: gpui::Rgba,
        subtle_bg: gpui::Rgba,
        primary_soft: gpui::Rgba,
        primary_fg: gpui::Rgba,
        danger_fg: gpui::Rgba,
        locale: UiLocale,
    ) -> AnyElement {
        let act_scan = self.actions.clone();
        let mut groups_col = div().flex().flex_col().gap(px(10.0));
        if m.duplicate_loading {
            groups_col = groups_col.child(
                div()
                    .p(px(20.0))
                    .text_size(px(12.5))
                    .text_color(muted)
                    .child(l(
                        locale,
                        "正在执行 5 级重复歌曲检测（路径 / SHA-256 / 声学指纹 / 技术规格 / 逻辑曲目）…",
                        "Running 5-tier duplicate detection (Path / SHA-256 / Audio Fingerprint / Technical Specs / Logical Track)…",
                    )),
            );
        } else if m.duplicate_groups.is_empty() {
            groups_col = groups_col.child(
                div()
                    .p(px(24.0))
                    .rounded(px(10.0))
                    .bg(subtle_bg)
                    .text_size(px(13.0))
                    .text_color(muted)
                    .child(l(
                        locale,
                        "未发现重复歌曲。所有操作默认非破坏性，绝不会自动删除磁盘文件。",
                        "No duplicate tracks found. All actions are non-destructive by default and never automatically delete files from disk.",
                    )),
            );
        } else {
            for (g_idx, group) in m.duplicate_groups.iter().take(40).enumerate() {
                let act_ignore = self.actions.clone();
                let gid = group.group_id.clone();
                let gfp = group.fingerprint.clone();

                let mut member_rows = div().flex().flex_col().gap(px(6.0));
                for (i_idx, item) in group.items.iter().enumerate() {
                    let act_excl = self.actions.clone();
                    let tid = item.track_id.clone();
                    let fpath = item.file_path.clone();
                    member_rows = member_rows.child(
                        div()
                            .px(px(10.0))
                            .py(px(8.0))
                            .rounded(px(8.0))
                            .bg(card_bg)
                            .border_1()
                            .border_color(border)
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(fg)
                                            .text_ellipsis()
                                            .child(format!(
                                                "{} — {} ({}, {})",
                                                item.title,
                                                item.artist,
                                                if item.format.is_empty() {
                                                    "AUDIO"
                                                } else {
                                                    &item.format
                                                },
                                                format_file_size(item.size_bytes)
                                            )),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(muted)
                                            .text_ellipsis()
                                            .child(item.file_path.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(px(6.0))
                                    .child(audited(
                                        format!("library-duplicates-keep-{g_idx}-{i_idx}"),
                                        div()
                                            .id(SharedString::from(format!(
                                                "library-duplicates-keep-{g_idx}-{i_idx}"
                                            )))
                                            .px(px(8.0))
                                            .py(px(4.0))
                                            .rounded(px(6.0))
                                            .bg(subtle_bg)
                                            .text_size(px(11.0))
                                            .text_color(muted)
                                            .child(l(locale, "保留此项", "Keep")),
                                    ))
                                    .child(audited(
                                        format!("library-duplicates-exclude-{g_idx}-{i_idx}"),
                                        BohrButton::new(
                                            format!("library-duplicates-exclude-{g_idx}-{i_idx}"),
                                            l(
                                                locale,
                                                "移出曲库（保留文件）",
                                                "Remove from Library (Keep File)",
                                            ),
                                        )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Secondary)
                                        .on_click(move |_, _, _| {
                                            act_excl.dispatch(&LocalPagesAction::Maintenance(
                                                MaintenanceAction::ExcludeDuplicate {
                                                    track_id: tid.clone(),
                                                    file_path: fpath.clone(),
                                                },
                                            ));
                                        }),
                                    )),
                            ),
                    );
                }

                groups_col = groups_col.child(audited_col(
                    format!("library-duplicates-group-{g_idx}"),
                    div()
                        .id(SharedString::from(format!(
                            "library-duplicates-group-{g_idx}"
                        )))
                        .p(px(12.0))
                        .rounded(px(10.0))
                        .bg(subtle_bg)
                        .border_1()
                        .border_color(border)
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .px(px(7.0))
                                                .py(px(2.0))
                                                .rounded(px(5.0))
                                                .bg(primary_soft)
                                                .text_size(px(11.0))
                                                .text_color(primary_fg)
                                                .child(group.label.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(muted)
                                                .child(if locale.is_en() {
                                                    format!(
                                                        "Confidence: {} · {} candidates",
                                                        group.confidence,
                                                        group.items.len()
                                                    )
                                                } else {
                                                    format!(
                                                        "置信度：{} · {} 首候选",
                                                        group.confidence,
                                                        group.items.len()
                                                    )
                                                }),
                                        ),
                                )
                                .child(audited(
                                    format!("library-duplicates-ignore-{g_idx}"),
                                    BohrButton::new(
                                        format!("library-duplicates-ignore-{g_idx}"),
                                        l(locale, "忽略此分组", "Ignore Group"),
                                    )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Ghost)
                                    .on_click(move |_, _, _| {
                                        act_ignore.dispatch(&LocalPagesAction::Maintenance(
                                            MaintenanceAction::IgnoreDuplicateGroup {
                                                group_id: gid.clone(),
                                                fingerprint: gfp.clone(),
                                            },
                                        ));
                                    }),
                                )),
                        )
                        .child(member_rows),
                ));
            }
        }

        let _ = danger_fg;
        audited_col(
            "library-duplicates-panel",
            div()
                .id("library-duplicates-panel")
                .p(px(16.0))
                .rounded(px(12.0))
                .bg(card_bg)
                .border_1()
                .border_color(border)
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(fg)
                                .child(if locale.is_en() {
                                    format!(
                                        "Duplicate groups: {} · Tracks involved: {} (virtual CUE tracks exempt)",
                                        m.duplicate_group_count, m.duplicate_track_count
                                    )
                                } else {
                                    format!(
                                        "重复分组：{} 组 · 涉及曲目：{} 首（CUE 虚拟分轨已自动豁免）",
                                        m.duplicate_group_count, m.duplicate_track_count
                                    )
                                }),
                        )
                        .child(audited(
                            "library-duplicates-scan",
                            BohrButton::new(
                                "library-duplicates-scan",
                                if m.duplicate_loading {
                                    l(locale, "检测中…", "Scanning…")
                                } else {
                                    l(locale, "扫描重复歌曲", "Scan Duplicates")
                                },
                            )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Primary)
                            .disabled(m.duplicate_loading)
                            .on_click(move |_, _, _| {
                                act_scan.dispatch(&LocalPagesAction::Maintenance(
                                    MaintenanceAction::ScanDuplicates,
                                ));
                            }),
                        )),
                )
                .child(groups_col),
        )
        .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_maint_tag_writer_panel(
        &self,
        m: &MaintenanceModel,
        _dark: bool,
        fg: gpui::Rgba,
        muted: gpui::Rgba,
        border: gpui::Rgba,
        card_bg: gpui::Rgba,
        subtle_bg: gpui::Rgba,
        primary_soft: gpui::Rgba,
        primary_fg: gpui::Rgba,
        danger_fg: gpui::Rgba,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let busy = m.tag_writer_busy;
        let selected_count = m.tag_writer_selected_ids.len();
        let act_load = self.actions.clone();
        let act_sel_all = self.actions.clone();
        let act_sel_none = self.actions.clone();
        let act_apply = self.actions.clone();
        let act_inspect = self.actions.clone();
        let act_undo = self.actions.clone();
        let act_clear_j = self.actions.clone();

        let field_input = |audit_id: &'static str,
                           field_key: &'static str,
                           label: &'static str,
                           placeholder: &'static str,
                           value: String,
                           actions: LocalPagesActions,
                           weak: gpui::WeakEntity<LocalPagesView>| {
            div()
                .flex_1()
                .min_w(px(180.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(div().text_size(px(11.0)).text_color(muted).child(label))
                .child(audited_col(
                    audit_id,
                    BohrInput::new(audit_id, value)
                        .placeholder(placeholder)
                        .disabled(busy)
                        .on_change(move |val, _, cx| {
                            let _ = weak.update(cx, |view, cx| {
                                view.model.maintenance.apply_tag_draft_field(field_key, val.clone());
                                cx.notify();
                            });
                            actions.dispatch(&LocalPagesAction::Maintenance(
                                MaintenanceAction::SetTagDraftField {
                                    field: field_key.to_string(),
                                    value: val,
                                },
                            ));
                        }),
                ))
        };

        let weak = cx.entity().downgrade();
        let mut track_list = div().flex().flex_col().gap(px(5.0)).max_h(px(220.0)).id("batch-tag-writer-tracks-scroll").overflow_y_scroll();
        if m.tag_writer_tracks.is_empty() {
            track_list = track_list.child(
                div()
                    .p(px(14.0))
                    .rounded(px(8.0))
                    .bg(subtle_bg)
                    .text_size(px(12.0))
                    .text_color(muted)
                    .child(l(
                        locale,
                        "点击「加载本地曲目」选择要批量写入标签的音频文件。留空的字段不会覆盖原标签。",
                        "Click \"Load Local Tracks\" to select audio files for batch tag writing. Blank fields will keep existing tags unchanged.",
                    )),
            );
        } else {
            for (idx, tr) in m.tag_writer_tracks.iter().take(80).enumerate() {
                let checked = m.tag_writer_selected_ids.iter().any(|id| id == &tr.track_id);
                let tid = tr.track_id.clone();
                let act_tog = self.actions.clone();
                track_list = track_list.child(audited_col(
                    format!("batch-tag-writer-track-{idx}"),
                    div()
                        .id(SharedString::from(format!("batch-tag-writer-track-{idx}")))
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(7.0))
                        .bg(if checked { primary_soft } else { subtle_bg })
                        .border_1()
                        .border_color(if checked { primary_fg } else { border })
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.model.maintenance.toggle_tag_writer_track(&tid);
                                act_tog.dispatch(&LocalPagesAction::Maintenance(
                                    MaintenanceAction::ToggleBatchTagTrack(tid.clone()),
                                ));
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.0))
                                .text_color(fg)
                                .text_ellipsis()
                                .child(format!(
                                    "{} {} — {}",
                                    if checked { "☑" } else { "☐" },
                                    tr.title,
                                    tr.artist
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(muted)
                                .text_ellipsis()
                                .child(tr.album.clone()),
                        ),
                ));
            }
        }

        let mut results_col = div().flex().flex_col().gap(px(5.0));
        for (idx, res) in m.tag_writer_results.iter().take(30).enumerate() {
            let is_fail = res.status.eq_ignore_ascii_case("failed");
            results_col = results_col.child(audited_col(
                format!("batch-tag-writer-result-{idx}"),
                div()
                    .id(SharedString::from(format!(
                        "batch-tag-writer-result-{idx}"
                    )))
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(7.0))
                    .bg(subtle_bg)
                    .border_1()
                    .border_color(if is_fail { danger_fg } else { border })
                    .flex()
                    .flex_row()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(11.5))
                            .text_color(if is_fail { danger_fg } else { fg })
                            .text_ellipsis()
                            .child(res.file_path.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(if is_fail { danger_fg } else { muted })
                            .child(format!("{} · {}", res.status, res.message)),
                    ),
            ));
        }

        audited_col(
            "batch-tag-writer-panel",
            div()
                .id("batch-tag-writer-panel")
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .p(px(16.0))
                        .rounded(px(12.0))
                        .bg(card_bg)
                        .border_1()
                        .border_color(border)
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(fg)
                                        .child(if locale.is_en() {
                                            format!("Batch Audio Tag Writer ({selected_count} selected)")
                                        } else {
                                            format!("批量音频标签写入（已选 {selected_count} 首）")
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap(px(6.0))
                                        .child(audited(
                                            "batch-tag-writer-load",
                                            BohrButton::new(
                                                "batch-tag-writer-load",
                                                l(locale, "加载本地曲目", "Load Local Tracks"),
                                            )
                                                .size(BohrButtonSize::Sm)
                                                .variant(BohrButtonVariant::Secondary)
                                                .disabled(busy)
                                                .on_click(move |_, _, _| {
                                                    act_load.dispatch(&LocalPagesAction::Maintenance(
                                                        MaintenanceAction::LoadBatchTagTracks,
                                                    ));
                                                }),
                                        ))
                                        .child(audited(
                                            "batch-tag-writer-select-all",
                                            BohrButton::new(
                                                "batch-tag-writer-select-all",
                                                l(locale, "全选", "Select All"),
                                            )
                                                .size(BohrButtonSize::Sm)
                                                .variant(BohrButtonVariant::Ghost)
                                                .disabled(busy || m.tag_writer_tracks.is_empty())
                                                .on_click(move |_, _, _| {
                                                    act_sel_all.dispatch(
                                                        &LocalPagesAction::Maintenance(
                                                            MaintenanceAction::SelectAllBatchTagTracks(
                                                                true,
                                                            ),
                                                        ),
                                                    );
                                                }),
                                        ))
                                        .child(audited(
                                            "batch-tag-writer-select-none",
                                            BohrButton::new(
                                                "batch-tag-writer-select-none",
                                                l(locale, "取消全选", "Clear Selection"),
                                            )
                                                .size(BohrButtonSize::Sm)
                                                .variant(BohrButtonVariant::Ghost)
                                                .disabled(busy || selected_count == 0)
                                                .on_click(move |_, _, _| {
                                                    act_sel_none.dispatch(
                                                        &LocalPagesAction::Maintenance(
                                                            MaintenanceAction::SelectAllBatchTagTracks(
                                                                false,
                                                            ),
                                                        ),
                                                    );
                                                }),
                                        )),
                                ),
                        )
                        .child(track_list)
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .gap(px(10.0))
                                .child(field_input(
                                    "batch-tag-writer-field-artist",
                                    "artist",
                                    l(locale, "艺术家", "Artist"),
                                    l(locale, "留空则保持原值", "Leave blank to keep existing"),
                                    m.tag_draft_artist.clone(),
                                    self.actions.clone(),
                                    weak.clone(),
                                ))
                                .child(field_input(
                                    "batch-tag-writer-field-album",
                                    "album",
                                    l(locale, "专辑", "Album"),
                                    l(locale, "留空则保持原值", "Leave blank to keep existing"),
                                    m.tag_draft_album.clone(),
                                    self.actions.clone(),
                                    weak.clone(),
                                ))
                                .child(field_input(
                                    "batch-tag-writer-field-album_artist",
                                    "album_artist",
                                    l(locale, "专辑艺术家", "Album Artist"),
                                    l(locale, "留空则保持原值", "Leave blank to keep existing"),
                                    m.tag_draft_album_artist.clone(),
                                    self.actions.clone(),
                                    weak.clone(),
                                ))
                                .child(field_input(
                                    "batch-tag-writer-field-genre",
                                    "genre",
                                    l(locale, "流派", "Genre"),
                                    l(locale, "留空则保持原值", "Leave blank to keep existing"),
                                    m.tag_draft_genre.clone(),
                                    self.actions.clone(),
                                    weak.clone(),
                                ))
                                .child(field_input(
                                    "batch-tag-writer-field-year",
                                    "year",
                                    l(locale, "年份", "Year"),
                                    l(locale, "如 2024", "e.g. 2024"),
                                    m.tag_draft_year.clone(),
                                    self.actions.clone(),
                                    weak.clone(),
                                ))
                                .child(field_input(
                                    "batch-tag-writer-field-comment",
                                    "comment",
                                    l(locale, "备注", "Comment"),
                                    l(locale, "留空则保持原值", "Leave blank to keep existing"),
                                    m.tag_draft_comment.clone(),
                                    self.actions.clone(),
                                    weak,
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .justify_end()
                                .child(audited(
                                    "batch-tag-writer-apply",
                                    BohrButton::new(
                                        "batch-tag-writer-apply",
                                        if busy {
                                            l(locale, "正在安全写入…", "Writing safely…")
                                        } else {
                                            l(
                                                locale,
                                                "安全写入所选文件（含自动备份回滚）",
                                                "Write Selected Files Safely (with Auto-Backup Rollback)",
                                            )
                                        },
                                    )
                                    .size(BohrButtonSize::Md)
                                    .variant(BohrButtonVariant::Primary)
                                    .disabled(busy || selected_count == 0)
                                    .on_click(move |_, _, _| {
                                        act_apply.dispatch(&LocalPagesAction::Maintenance(
                                            MaintenanceAction::ApplyBatchTags,
                                        ));
                                    }),
                                )),
                        )
                        .when(!m.tag_writer_results.is_empty(), |d| d.child(results_col)),
                )
                // Rollback Journal Card
                .child(audited_col(
                    "tag-writer-journal-summary",
                    div()
                        .id("tag-writer-journal-summary")
                        .p(px(16.0))
                        .rounded(px(12.0))
                        .bg(card_bg)
                        .border_1()
                        .border_color(border)
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(13.5))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(fg)
                                                .child(l(
                                                    locale,
                                                    "标签写入备份日志与回滚",
                                                    "Tag Write Backup Journal & Rollback",
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(muted)
                                                .child(if m.tag_journal_interrupted {
                                                    if m.tag_journal_available {
                                                        if locale.is_en() {
                                                            format!(
                                                                "Interrupted transaction detected: {} file(s) with rollback snapshot. Restore it first to unlock tag writing.",
                                                                m.tag_journal_entry_count
                                                            )
                                                        } else {
                                                            format!(
                                                                "检测到未完成中断事务：{} 个文件（含可回滚快照），请先恢复事务以解锁后续标签写入。",
                                                                m.tag_journal_entry_count
                                                            )
                                                        }
                                                    } else if locale.is_en() {
                                                        format!(
                                                            "Interrupted transaction detected: {} file(s) (no snapshot available or write has not started). Click \"Restore Interrupted Transaction\" to unlock tag writing.",
                                                            m.tag_journal_entry_count
                                                        )
                                                    } else {
                                                        format!(
                                                            "检测到未完成中断事务：{} 个文件（无可用快照或写入尚未开始），请点击“恢复中断事务”解锁标签写入。",
                                                            m.tag_journal_entry_count
                                                        )
                                                    }
                                                } else if m.tag_journal_available {
                                                    if locale.is_en() {
                                                        format!(
                                                            "Rollback backup available: {} file(s) from the latest batch tag write.",
                                                            m.tag_journal_entry_count
                                                        )
                                                    } else {
                                                        format!(
                                                            "存在可回滚备份：{} 个文件（最近一次批量写入快照）",
                                                            m.tag_journal_entry_count
                                                        )
                                                    }
                                                } else if m.tag_journal_entry_count > 0 {
                                                    if locale.is_en() {
                                                        format!(
                                                            "Stale backup record found: {} file(s) (snapshot missing; click \"Clear Backup\" to remove).",
                                                            m.tag_journal_entry_count
                                                        )
                                                    } else {
                                                        format!(
                                                            "存在过期备份记录：{} 个文件（快照文件缺失，可点击“清理备份”移除）。",
                                                            m.tag_journal_entry_count
                                                        )
                                                    }
                                                } else {
                                                    l(
                                                        locale,
                                                        "当前没有待恢复的标签写入备份日志。",
                                                        "No tag write backup journal entries pending recovery.",
                                                    )
                                                    .to_string()
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap(px(8.0))
                                        .child(audited(
                                            "tag-writer-rollback-inspect",
                                            BohrButton::new(
                                                "tag-writer-rollback-inspect",
                                                l(locale, "检查日志", "Inspect Journal"),
                                            )
                                                .size(BohrButtonSize::Sm)
                                                .variant(BohrButtonVariant::Secondary)
                                                .disabled(busy)
                                                .on_click(move |_, _, _| {
                                                    act_inspect.dispatch(
                                                        &LocalPagesAction::Maintenance(
                                                            MaintenanceAction::InspectTagJournal,
                                                        ),
                                                    );
                                                }),
                                        ))
                                        .child(audited(
                                            "tag-writer-rollback-restore",
                                            BohrButton::new(
                                                "tag-writer-rollback-restore",
                                                if m.tag_journal_interrupted {
                                                    l(
                                                        locale,
                                                        "恢复中断事务",
                                                        "Restore Interrupted Transaction",
                                                    )
                                                } else {
                                                    l(
                                                        locale,
                                                        "撤销上次批量写入",
                                                        "Undo Last Batch Write",
                                                    )
                                                },
                                            )
                                            .size(BohrButtonSize::Sm)
                                            .variant(BohrButtonVariant::Danger)
                                            .disabled(
                                                busy
                                                    || !(m.tag_journal_available
                                                        || m.tag_journal_interrupted),
                                            )
                                            .on_click(move |_, _, _| {
                                                act_undo.dispatch(&LocalPagesAction::Maintenance(
                                                    MaintenanceAction::UndoLastTagBatch,
                                                ));
                                            }),
                                        ))
                                        .child(audited(
                                            "tag-writer-rollback-clear",
                                            BohrButton::new(
                                                "tag-writer-rollback-clear",
                                                l(locale, "清理备份", "Clear Backup"),
                                            )
                                                .size(BohrButtonSize::Sm)
                                                .variant(BohrButtonVariant::Ghost)
                                                .disabled(
                                                    busy
                                                        || m.tag_journal_interrupted
                                                        || !(m.tag_journal_available
                                                            || m.tag_journal_entry_count > 0),
                                                )
                                                .on_click(move |_, _, _| {
                                                    act_clear_j.dispatch(
                                                        &LocalPagesAction::Maintenance(
                                                            MaintenanceAction::ClearTagJournal,
                                                        ),
                                                    );
                                                }),
                                        )),
                                ),
                        )
                        .when(!m.tag_journal_paths.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(
                                        m.tag_journal_paths
                                            .iter()
                                            .take(6)
                                            .cloned()
                                            .collect::<Vec<_>>()
                                            .join(" · "),
                                    ),
                            )
                        }),
                )),
        )
        .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_maint_identity_inbox_panel(
        &self,
        m: &MaintenanceModel,
        _dark: bool,
        fg: gpui::Rgba,
        muted: gpui::Rgba,
        border: gpui::Rgba,
        card_bg: gpui::Rgba,
        subtle_bg: gpui::Rgba,
        primary_soft: gpui::Rgba,
        primary_fg: gpui::Rgba,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let active_kind = m.effective_identity_inbox_kind().to_string();
        let unresolved_only = m.identity_inbox_unresolved_only;
        let act_refresh = self.actions.clone();
        let act_unres = self.actions.clone();

        let mut kind_bar = div().flex().flex_row().flex_wrap().gap(px(6.0));
        for kind in ["all", "album_project", "release", "artist", "recording"] {
            let sel = active_kind == kind;
            let k = kind.to_string();
            let act = self.actions.clone();
            kind_bar = kind_bar.child(audited(
                format!("identity-review-inbox-kind-{kind}"),
                div()
                    .id(SharedString::from(format!(
                        "identity-review-inbox-kind-{kind}"
                    )))
                    .px(px(10.0))
                    .py(px(5.0))
                    .rounded(px(7.0))
                    .bg(if sel { primary_soft } else { subtle_bg })
                    .border_1()
                    .border_color(if sel { primary_fg } else { border })
                    .text_size(px(12.0))
                    .text_color(if sel { primary_fg } else { fg })
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.model.maintenance.identity_inbox_kind = k.clone();
                            this.model.maintenance.identity_inbox_offset = 0;
                            act.dispatch(&LocalPagesAction::Maintenance(
                                MaintenanceAction::SetIdentityInboxKind(k.clone()),
                            ));
                            cx.notify();
                        }),
                    )
                    .child(identity_kind_label_for(kind, locale)),
            ));
        }

        let mut rows = div().flex().flex_col().gap(px(8.0));
        if m.identity_inbox_loading {
            rows = rows.child(
                div()
                    .p(px(18.0))
                    .text_size(px(12.5))
                    .text_color(muted)
                    .child(l(
                        locale,
                        "正在加载待复核身份收件箱…",
                        "Loading pending identity review inbox…",
                    )),
            );
        } else if m.identity_inbox_items.is_empty() {
            rows = rows.child(
                div()
                    .p(px(22.0))
                    .rounded(px(9.0))
                    .bg(subtle_bg)
                    .text_size(px(13.0))
                    .text_color(muted)
                    .child(l(
                        locale,
                        "当前筛选条件下没有待复核的身份候选。",
                        "No identity candidates awaiting review match the current filter.",
                    )),
            );
        } else {
            for (idx, item) in m.identity_inbox_items.iter().enumerate() {
                let eid = item.entity_id.clone();
                let act_open = self.actions.clone();
                let sample = if !item.sample_provider.is_empty() || !item.sample_title.is_empty() {
                    let album_suffix = if item.sample_album.is_empty() {
                        String::new()
                    } else {
                        format!("({})", item.sample_album)
                    };
                    if locale.is_en() {
                        format!(
                            "Sample candidate: {} · {} {}",
                            item.sample_provider, item.sample_title, album_suffix
                        )
                    } else {
                        format!(
                            "候选示例：{} · {} {}",
                            item.sample_provider, item.sample_title, album_suffix
                        )
                    }
                } else {
                    String::new()
                };
                rows = rows.child(audited_col(
                    format!("identity-review-inbox-row-{idx}"),
                    div()
                        .id(SharedString::from(format!(
                            "identity-review-inbox-row-{idx}"
                        )))
                        .p(px(12.0))
                        .rounded(px(9.0))
                        .bg(subtle_bg)
                        .border_1()
                        .border_color(border)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            act_open.dispatch(&LocalPagesAction::Maintenance(
                                MaintenanceAction::OpenIdentityInboxEntity(eid.clone()),
                            ));
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.5))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .px(px(6.0))
                                                .py(px(1.5))
                                                .rounded(px(5.0))
                                                .bg(primary_soft)
                                                .text_size(px(10.5))
                                                .text_color(primary_fg)
                                                .child(identity_kind_label_for(&item.kind, locale)),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(fg)
                                                .text_ellipsis()
                                                .child(item.name.clone()),
                                        ),
                                )
                                .when(!item.subtitle.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .child(item.subtitle.clone()),
                                    )
                                })
                                .when(!sample.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(muted)
                                            .child(sample),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .px(px(8.0))
                                .py(px(4.0))
                                .rounded(px(6.0))
                                .bg(card_bg)
                                .text_size(px(11.5))
                                .text_color(primary_fg)
                                .child(if locale.is_en() {
                                    format!("{} candidates · Review", item.candidate_count)
                                } else {
                                    format!("{} 个候选 · 核对", item.candidate_count)
                                }),
                        ),
                ));
            }
        }

        let off = m.identity_inbox_offset;
        let tot = m.identity_inbox_total;
        let len = m.identity_inbox_items.len();
        let act_prev = self.actions.clone();
        let act_next = self.actions.clone();

        audited_col(
            "identity-review-inbox-panel",
            div()
                .id("identity-review-inbox-panel")
                .p(px(16.0))
                .rounded(px(12.0))
                .bg(card_bg)
                .border_1()
                .border_color(border)
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(kind_bar)
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(audited(
                                    "identity-review-inbox-unresolved",
                                    div()
                                        .id("identity-review-inbox-unresolved")
                                        .px(px(10.0))
                                        .py(px(5.0))
                                        .rounded(px(7.0))
                                        .bg(if unresolved_only {
                                            primary_soft
                                        } else {
                                            subtle_bg
                                        })
                                        .border_1()
                                        .border_color(if unresolved_only {
                                            primary_fg
                                        } else {
                                            border
                                        })
                                        .text_size(px(11.5))
                                        .text_color(if unresolved_only {
                                            primary_fg
                                        } else {
                                            muted
                                        })
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.model.maintenance.identity_inbox_unresolved_only =
                                                    !this.model.maintenance.identity_inbox_unresolved_only;
                                                act_unres.dispatch(&LocalPagesAction::Maintenance(
                                                    MaintenanceAction::ToggleIdentityInboxUnresolved,
                                                ));
                                                cx.notify();
                                            }),
                                        )
                                        .child(if unresolved_only {
                                            l(locale, "☑ 仅看未解决", "☑ Unresolved Only")
                                        } else {
                                            l(locale, "☐ 仅看未解决", "☐ Unresolved Only")
                                        }),
                                ))
                                .child(audited(
                                    "identity-review-inbox-refresh",
                                    BohrButton::new(
                                        "identity-review-inbox-refresh",
                                        l(locale, "刷新", "Refresh"),
                                    )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Secondary)
                                        .on_click(move |_, _, _| {
                                            act_refresh.dispatch(&LocalPagesAction::Maintenance(
                                                MaintenanceAction::RefreshIdentityInbox,
                                            ));
                                        }),
                                )),
                        ),
                )
                .child(rows)
                .when(tot > IDENTITY_INBOX_PAGE_SIZE, |d| {
                    d.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(audited(
                                "identity-review-inbox-prev",
                                BohrButton::new(
                                    "identity-review-inbox-prev",
                                    l(locale, "上一页", "Previous"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .disabled(off == 0)
                                    .on_click(move |_, _, _| {
                                        act_prev.dispatch(&LocalPagesAction::Maintenance(
                                            MaintenanceAction::SetIdentityInboxOffset(
                                                off.saturating_sub(IDENTITY_INBOX_PAGE_SIZE),
                                            ),
                                        ));
                                    }),
                            ))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child(format!("{}–{} / {}", off + 1, off + len, tot)),
                            )
                            .child(audited(
                                "identity-review-inbox-next",
                                BohrButton::new(
                                    "identity-review-inbox-next",
                                    l(locale, "下一页", "Next"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .disabled(off + len >= tot)
                                    .on_click(move |_, _, _| {
                                        act_next.dispatch(&LocalPagesAction::Maintenance(
                                            MaintenanceAction::SetIdentityInboxOffset(
                                                off + IDENTITY_INBOX_PAGE_SIZE,
                                            ),
                                        ));
                                    }),
                            )),
                    )
                }),
        )
        .into_any_element()
    }
}
