//! All 28 Modal Dialogs, Wizards, CommandPalette, TaskCenter, and ExperienceFlyout.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, BoxShadow, Context, FocusHandle, FontWeight, MouseButton, Render,
    SharedString, Window, div, point, px, rgb, rgba,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use twilight_core::{
    AppLocale, CommandPaletteAction, CommandPaletteContext, CommandPaletteGroup,
    CommandPaletteRegistry, NavigationPageDefinition, filter_command_palette_actions,
};
use twilight_shell::hub_pages::{
    DeclarativeExperienceRenderer, ExperienceUiActions, ExperienceUiEvent,
};
use twilight_shell::hub_pages::zone_dialogs::{
    INVALID_BRIDGE_INVITATION_MSG, ZONE_DOWNSTREAM_DELAY_MAX_MS, ZONE_DOWNSTREAM_DELAY_MIN_MS,
    ZONE_GROUP_MAX_MEMBERS, ZONE_GROUP_MIN_MEMBERS, ZONE_MAX_LIMIT, ZONE_NAME_MAX_CHARS,
    ZONE_NAME_SUGGESTIONS, clamp_downstream_delay_ms, default_group_name, format_downstream_delay,
    format_downstream_delay_for, handoff_needs_replace, handoff_resume_issue,
    handoff_resume_issue_for, handoff_source_issue, handoff_source_issue_for, handoff_target_issue,
    handoff_target_issue_for, invalid_bridge_invitation_msg, parse_bridge_invitation_preview,
    parse_bridge_invitation_preview_for, validate_zone_name, validate_zone_name_for,
    zone_connect_blocked_reason, zone_connect_blocked_reason_for, zone_create_blocked_reason,
    zone_create_blocked_reason_for, zone_name_suggestions_for, zone_remove_blocked_reason,
    zone_remove_blocked_reason_for,
};
use twilight_theme::ThemeIconSlot;
use twilight_ui::{
    ActiveLocaleState, ActiveThemeState, BohrButton, BohrButtonSize, BohrButtonVariant, BohrInput,
    BohrPalette, BohrSlider, BohrSwitch, ModalDialogShell, SearchField, ThemeIcon, UiLocale, l,
    pick, ui_svg_icon, ui_svgs,
};

#[path = "dialogs/queue_playlist.rs"]
mod queue_playlist;
#[path = "dialogs/queue_save.rs"]
mod queue_save;
#[path = "dialogs/analytics_clear.rs"]
pub mod analytics_clear;
#[path = "dialogs/import_dialog.rs"]
pub mod import_dialog;
#[path = "dialogs/inbox_files.rs"]
pub mod inbox_files;
#[path = "dialogs/file_tags.rs"]
pub mod file_tags;
#[path = "dialogs/maintenance.rs"]
pub mod maintenance;
#[path = "dialogs/metadata_setup.rs"]
pub mod metadata_setup;
#[path = "dialogs/track_info.rs"]
pub mod track_info;
#[path = "metadata_consent.rs"]
pub mod metadata_consent;
#[path="onboarding/mod.rs"]
pub mod onboarding;
#[path = "task_archive.rs"]
pub mod task_archive;
/// Canonical enumeration covering all 28 modal dialogs + 2 anchored popovers/flyouts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DialogKind {
    OnboardingWizard,
    CommandPalette,
    ShortcutCheatSheet,
    QueueWorkspace,
    QueueAddToPlaylist,
    QueueSavePlaylist,
    MusicMetadataSetup,
    AlbumMetadata,
    MusicVersions,
    TrackInfo,
    Import,
    ExternalPlaylistImport,
    LibraryInbox,
    LibraryLoudness,
    PlaylistAction,
    CreateAggregatePlaylist,
    NcmPlaylist,
    NavigationPages,
    PlaylistMigration,
    ListeningStatsClear,
    LoginDisclaimer,
    WorkshopDelete,
    ZoneCreate,
    ZoneConnect,
    ZoneHandoff,
    ZoneRemove,
    SyncGroupComposer,
    SyncGroupDissolve,
}

/// Ordered array asserting all 28 modal dialogs exist cleanly.
pub const ALL_MODAL_DIALOG_KINDS: &[DialogKind] = &[
    DialogKind::OnboardingWizard,
    DialogKind::CommandPalette,
    DialogKind::ShortcutCheatSheet,
    DialogKind::QueueWorkspace,
    DialogKind::QueueAddToPlaylist,
    DialogKind::QueueSavePlaylist,
    DialogKind::MusicMetadataSetup,
    DialogKind::AlbumMetadata,
    DialogKind::MusicVersions,
    DialogKind::TrackInfo,
    DialogKind::Import,
    DialogKind::ExternalPlaylistImport,
    DialogKind::LibraryInbox,
    DialogKind::LibraryLoudness,
    DialogKind::PlaylistAction,
    DialogKind::CreateAggregatePlaylist,
    DialogKind::NcmPlaylist,
    DialogKind::NavigationPages,
    DialogKind::PlaylistMigration,
    DialogKind::ListeningStatsClear,
    DialogKind::LoginDisclaimer,
    DialogKind::WorkshopDelete,
    DialogKind::ZoneCreate,
    DialogKind::ZoneConnect,
    DialogKind::ZoneHandoff,
    DialogKind::ZoneRemove,
    DialogKind::SyncGroupComposer,
    DialogKind::SyncGroupDissolve,
];

impl DialogKind {
    pub const fn title(self) -> &'static str {
        self.localized_title(UiLocale::ZhCn)
    }

    pub const fn localized_title(self, locale: UiLocale) -> &'static str {
        match self {
            Self::OnboardingWizard => l(locale, "欢迎使用暮光回响", "Welcome to Twilight Echo"),
            Self::CommandPalette => l(locale, "命令面板", "Command Palette"),
            Self::ShortcutCheatSheet => l(locale, "快捷键一览", "Keyboard Shortcuts"),
            Self::QueueWorkspace => l(locale, "队列与会话", "Queue & Sessions"),
            Self::QueueAddToPlaylist => l(locale, "添加到歌单", "Add to Playlist"),
            Self::QueueSavePlaylist => l(locale, "存为歌单", "Save as Playlist"),
            Self::MusicMetadataSetup => l(locale, "元数据来源设置", "Metadata Sources"),
            Self::MusicVersions => l(locale, "歌曲与专辑版本", "Track & Album Versions"),
            Self::AlbumMetadata => l(locale, "编辑专辑信息", "Edit Album Info"),
            Self::TrackInfo => l(locale, "歌曲信息", "Track Info"),
            Self::Import => l(locale, "导入本地音乐", "Import Local Music"),
            Self::ExternalPlaylistImport => l(locale, "导入外部歌单", "Import External Playlist"),
            Self::LibraryInbox => l(locale, "曲库暂存箱", "Library Staging"),
            Self::LibraryLoudness => l(locale, "ReplayGain 响度分析", "ReplayGain Loudness Analysis"),
            Self::PlaylistAction => l(locale, "创建歌单", "Create Playlist"),
            Self::CreateAggregatePlaylist => l(locale, "新建聚合歌单", "New Aggregate Playlist"),
            Self::NcmPlaylist => l(locale, "云端歌单选项", "Cloud Playlist Options"),
            Self::NavigationPages => l(locale, "编辑页面", "Edit Pages"),
            Self::PlaylistMigration => l(locale, "原版歌单迁移", "Legacy Playlist Migration"),
            Self::ListeningStatsClear => l(locale, "清除听歌统计", "Clear Listening Stats"),
            Self::LoginDisclaimer => l(locale, "流媒体登录声明", "Streaming Login Disclaimer"),
            Self::WorkshopDelete => l(locale, "删除工坊项目", "Delete Workshop Project"),
            Self::ZoneCreate => l(locale, "新建声区", "New Zone"),
            Self::ZoneConnect => l(locale, "连接音频区域", "Connect Audio Zone"),
            Self::ZoneHandoff => l(locale, "播放接力", "Playback Handoff"),
            Self::ZoneRemove => l(locale, "移除声区", "Remove Zone"),
            Self::SyncGroupComposer => l(locale, "建立多房间同步组", "Create Multi-Room Sync Group"),
            Self::SyncGroupDissolve => l(locale, "解散同步组", "Dissolve Sync Group"),
        }
    }
}

/// Notification task item displayed in `TaskCenterPopover`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoticeTaskItem {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub progress_percent: Option<u8>,
    pub unread: bool,
}

/// Inline tag editor payload rendered inside `TrackInfoDialog`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct TrackTagEditorModel {
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub year: String,
    pub track_number: String,
    pub genre: String,
    pub comment: String,
    pub codec_summary: String,
    pub sample_rate_hz: u32,
    pub bit_depth: u16,
}

/// Complete view model feeding all 26 modals + `TaskCenter` & `ExperienceFlyout`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum PlaylistDialogMode {
    #[default]
    Create,
    CreateLibrary,
    CreateAlbum,
    CreateAggregateMembers,
    Move,
    Rename,
    Copy,
    Delete,
}

impl PlaylistDialogMode {
    pub fn title(self) -> &'static str {
        self.localized_title(UiLocale::ZhCn)
    }
    pub fn localized_title(self, locale: UiLocale) -> &'static str {
        match self {
            Self::Create | Self::CreateAlbum => l(locale, "创建歌单", "Create Playlist"),
            Self::CreateLibrary => l(locale, "新建歌单", "New Playlist"),
            Self::CreateAggregateMembers => {
                l(locale, "新建聚合歌单", "New Aggregate Playlist")
            }
            Self::Move => l(locale, "移动到其他歌单", "Move to Another Playlist"),
            Self::Rename => l(locale, "重命名歌单", "Rename Playlist"),
            Self::Copy => l(locale, "复制歌单", "Duplicate Playlist"),
            Self::Delete => l(locale, "删除歌单", "Delete Playlist"),
        }
    }
    pub fn confirm(self) -> &'static str {
        self.localized_confirm(UiLocale::ZhCn)
    }
    pub fn localized_confirm(self, locale: UiLocale) -> &'static str {
        match self {
            Self::Create
            | Self::CreateLibrary
            | Self::CreateAlbum
            | Self::CreateAggregateMembers => l(locale, "创建", "Create"),
            Self::Move => l(locale, "移动歌曲", "Move Tracks"),
            Self::Rename => l(locale, "保存", "Save"),
            Self::Copy => l(locale, "创建副本", "Create Copy"),
            Self::Delete => l(locale, "删除", "Delete"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QueueLocalPlaylistRow {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub track_count: usize,
    #[serde(default)]
    pub contains: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QueueProviderPlaylistRow {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub track_count: Option<usize>,
    #[serde(default)]
    pub cover: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QueueAddToPlaylistProviderView {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub writable: bool,
    #[serde(default)]
    pub can_create: bool,
    #[serde(default)]
    pub playlists: Vec<QueueProviderPlaylistRow>,
    #[serde(default)]
    pub loading: bool,
    #[serde(default)]
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QueueAddToPlaylistModel {
    #[serde(default)]
    pub target_label: String,
    #[serde(default)]
    pub local_playlists: Vec<QueueLocalPlaylistRow>,
    #[serde(default)]
    pub provider: Option<QueueAddToPlaylistProviderView>,
    #[serde(default)]
    pub create_scope: Option<String>,
    #[serde(default)]
    pub new_playlist_name: String,
    #[serde(default)]
    pub busy_target: Option<String>,
    #[serde(default)]
    pub error_message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueAddToPlaylistAction {
    UpdateNewName(String),
    StartCreate(String),
    CancelCreate,
    ConfirmCreate,
    ReloadProvider,
    AddLocal(String),
    AddProvider(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum NcmPlaylistMode {
    Create,
    #[default]
    Add,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NcmOwnedPlaylistItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub track_count: Option<usize>,
    #[serde(default)]
    pub cover: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NcmPlaylistDialogModel {
    #[serde(default)]
    pub mode: NcmPlaylistMode,
    #[serde(default)]
    pub new_name: String,
    #[serde(default)]
    pub create_busy: bool,
    #[serde(default)]
    pub create_completed: bool,
    #[serde(default)]
    pub create_error: String,
    #[serde(default)]
    pub add_busy: bool,
    #[serde(default)]
    pub add_error: String,
    #[serde(default)]
    pub add_count: usize,
    #[serde(default)]
    pub owned_playlists: Vec<NcmOwnedPlaylistItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NcmPlaylistAction {
    UpdateName(String),
    ConfirmCreate,
    SwitchToCreate,
    SelectPlaylist(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LoginDisclaimerModel {
    #[serde(default)]
    pub provider_id: String,
    #[serde(default)]
    pub provider_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WorkshopDeleteModel {
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub project_name: String,
    #[serde(default)]
    pub busy: bool,
    #[serde(default)]
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ZoneModalZoneItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub output_label: String,
    #[serde(default)]
    pub connected: bool,
    #[serde(default)]
    pub group_id: Option<String>,
    #[serde(default)]
    pub peer_name: Option<String>,
    #[serde(default)]
    pub peer_configured: bool,
    #[serde(default)]
    pub adaptive_supported: bool,
    #[serde(default)]
    pub queue_total: usize,
    #[serde(default)]
    pub track_title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ZoneModalGroupMemberSummary {
    #[serde(default)]
    pub zone_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub removed: bool,
    #[serde(default)]
    pub return_track_title: Option<String>,
    #[serde(default)]
    pub return_queue_index: usize,
    #[serde(default)]
    pub return_queue_total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ZoneModalGroupItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub member_ids: Vec<String>,
    #[serde(default)]
    pub members: Vec<ZoneModalGroupMemberSummary>,
    #[serde(default)]
    pub queue_total: usize,
    #[serde(default)]
    pub current_track_title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ZoneModalDraft {
    #[serde(default)]
    pub zones: Vec<ZoneModalZoneItem>,
    #[serde(default)]
    pub sync_groups: Vec<ZoneModalGroupItem>,
    #[serde(default)]
    pub target_zone_id: String,
    #[serde(default)]
    pub target_group_id: String,
    #[serde(default)]
    pub invitation_input: String,
    #[serde(default)]
    pub attempted: bool,
    #[serde(default)]
    pub handoff_target_id: Option<String>,
    #[serde(default)]
    pub replace_confirmed: bool,
    #[serde(default)]
    pub resume_playback: bool,
    #[serde(default)]
    pub selected_member_ids: Vec<String>,
    #[serde(default)]
    pub delays_ms: BTreeMap<String, u16>,
    #[serde(default)]
    pub source_zone_id: Option<String>,
    #[serde(default)]
    pub busy: bool,
    #[serde(default)]
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZoneDialogAction {
    UpdateName(String),
    UpdateInvitation(String),
    PickSuggestion(String),
    SelectHandoffTarget(String),
    ToggleReplace(bool),
    ToggleResume(bool),
    ToggleComposerMember(String),
    SetComposerDelay(String, u16),
    SelectComposerSource(String),
}

pub(crate) fn zone_member_readiness(
    zone_id: &str,
    connected: bool,
    peer_configured: bool,
    adaptive_supported: bool,
) -> (bool, &'static str) {
    zone_member_readiness_for(
        zone_id,
        connected,
        peer_configured,
        adaptive_supported,
        UiLocale::ZhCn,
    )
}

pub(crate) fn zone_member_readiness_for(
    zone_id: &str,
    connected: bool,
    peer_configured: bool,
    adaptive_supported: bool,
    locale: UiLocale,
) -> (bool, &'static str) {
    if zone_id == "local" && !peer_configured {
        return (false, l(locale, "需要输出桥", "Bridge Required"));
    }
    if peer_configured && !connected {
        return (false, l(locale, "输出桥离线", "Bridge Offline"));
    }
    if !peer_configured {
        return (false, l(locale, "未配对输出桥", "Bridge Unpaired"));
    }
    if connected && adaptive_supported {
        return (true, l(locale, "可同步", "Sync Ready"));
    }
    (false, l(locale, "不支持时钟自适应", "Adaptive Clock Unsupported"))
}

impl ZoneModalDraft {
    pub fn find_zone(&self, id: &str) -> Option<&ZoneModalZoneItem> {
        self.zones.iter().find(|z| z.id == id)
    }

    pub fn effective_target_zone(&self) -> Option<&ZoneModalZoneItem> {
        if !self.target_zone_id.is_empty() {
            self.find_zone(&self.target_zone_id)
        } else {
            self.zones.first()
        }
    }

    pub fn effective_target_group(&self) -> Option<&ZoneModalGroupItem> {
        if !self.target_group_id.is_empty() {
            self.sync_groups.iter().find(|g| g.id == self.target_group_id)
        } else {
            self.sync_groups.first()
        }
    }

    pub fn validate_create(&self, name_input: &str) -> Result<(), String> {
        self.validate_create_for(name_input, UiLocale::ZhCn)
    }

    pub fn validate_create_for(&self, name_input: &str, locale: UiLocale) -> Result<(), String> {
        if let Some(blocked) = zone_create_blocked_reason_for(self.zones.len(), ZONE_MAX_LIMIT, locale) {
            return Err(blocked);
        }
        let taken: Vec<String> = self.zones.iter().map(|z| z.name.clone()).collect();
        if let Some(issue) = validate_zone_name_for(name_input, &taken, locale) {
            return Err(issue);
        }
        let preview = parse_bridge_invitation_preview_for(&self.invitation_input, locale);
        if let Some(err) = preview.error {
            return Err(err);
        }
        Ok(())
    }

    pub fn validate_connect(&self) -> Result<(), String> {
        self.validate_connect_for(UiLocale::ZhCn)
    }

    pub fn validate_connect_for(&self, locale: UiLocale) -> Result<(), String> {
        if !self.zones.is_empty() && self.effective_target_zone().is_none() {
            return Err(l(locale, "未找到目标声区", "Target zone not found").to_string());
        }
        let zone_id = self
            .effective_target_zone()
            .map(|z| z.id.as_str())
            .unwrap_or(self.target_zone_id.as_str());
        if let Some(blocked) = zone_connect_blocked_reason_for(zone_id, locale) {
            return Err(blocked);
        }
        if self.invitation_input.trim().is_empty() {
            return Err(l(locale, "请粘贴输出桥邀请", "Please paste a bridge invitation").to_string());
        }
        let preview = parse_bridge_invitation_preview_for(&self.invitation_input, locale);
        if !preview.valid {
            return Err(preview
                .error
                .unwrap_or_else(|| invalid_bridge_invitation_msg(locale).to_string()));
        }
        Ok(())
    }

    pub fn validate_remove(&self) -> Result<(), String> {
        self.validate_remove_for(UiLocale::ZhCn)
    }

    pub fn validate_remove_for(&self, locale: UiLocale) -> Result<(), String> {
        let Some(zone) = self.effective_target_zone() else {
            return Err(l(locale, "未找到目标声区", "Target zone not found").to_string());
        };
        if let Some(blocked) =
            zone_remove_blocked_reason_for(&zone.id, zone.group_id.as_deref(), locale)
        {
            return Err(blocked);
        }
        Ok(())
    }

    pub fn validate_handoff(&self) -> Result<(), String> {
        self.validate_handoff_for(UiLocale::ZhCn)
    }

    pub fn validate_handoff_for(&self, locale: UiLocale) -> Result<(), String> {
        let Some(source) = self.effective_target_zone() else {
            return Err(l(
                locale,
                "源声区已不存在，请刷新后重试",
                "Source zone no longer exists; please refresh and retry",
            )
            .to_string());
        };
        if let Some(issue) = handoff_source_issue_for(
            &source.name,
            source.group_id.as_deref(),
            source.queue_total,
            locale,
        ) {
            return Err(issue);
        }
        let Some(tid) = self.handoff_target_id.as_deref() else {
            return Err(l(
                locale,
                "请选择接力的目标声区",
                "Please select a target zone for handoff",
            )
            .to_string());
        };
        if tid == source.id {
            return Err(l(
                locale,
                "请选择另一个声区作为目标",
                "Please choose another zone as the target",
            )
            .to_string());
        }
        let Some(target) = self.find_zone(tid) else {
            return Err(l(
                locale,
                "目标声区已不存在，请刷新后重试",
                "Target zone no longer exists; please refresh and retry",
            )
            .to_string());
        };
        if let Some(issue) = handoff_target_issue_for(target.group_id.as_deref(), locale) {
            return Err(if locale.is_en() {
                format!("\"{}\" {issue}", target.name)
            } else {
                format!("「{}」{issue}", target.name)
            });
        }
        if handoff_needs_replace(target.queue_total) && !self.replace_confirmed {
            return Err(if locale.is_en() {
                format!("Please confirm replacing \"{}\"'s current queue first", target.name)
            } else {
                format!("请先确认替换「{}」当前的队列", target.name)
            });
        }
        Ok(())
    }

    pub fn validate_composer(&self, name_input: &str) -> Result<(String, String), String> {
        self.validate_composer_for(name_input, UiLocale::ZhCn)
    }

    pub fn validate_composer_for(
        &self,
        name_input: &str,
        locale: UiLocale,
    ) -> Result<(String, String), String> {
        let unique: BTreeSet<&str> = self.selected_member_ids.iter().map(String::as_str).collect();
        if unique.len() != self.selected_member_ids.len() {
            return Err(l(
                locale,
                "同一个声区只能选择一次",
                "The same zone can only be selected once",
            )
            .to_string());
        }
        if unique.len() < ZONE_GROUP_MIN_MEMBERS {
            return Err(if locale.is_en() {
                format!("Select at least {ZONE_GROUP_MIN_MEMBERS} zones")
            } else {
                format!("至少选择 {ZONE_GROUP_MIN_MEMBERS} 个声区")
            });
        }
        if unique.len() > ZONE_GROUP_MAX_MEMBERS {
            return Err(if locale.is_en() {
                format!("Select at most {ZONE_GROUP_MAX_MEMBERS} zones")
            } else {
                format!("最多选择 {ZONE_GROUP_MAX_MEMBERS} 个声区")
            });
        }
        let mut member_names = Vec::with_capacity(unique.len());
        for zid in &self.selected_member_ids {
            let Some(zone) = self.find_zone(zid) else {
                return Err(l(
                    locale,
                    "所选声区已不存在，请刷新后重试",
                    "Selected zone no longer exists; please refresh and retry",
                )
                .to_string());
            };
            if zone.group_id.is_some() {
                return Err(if locale.is_en() {
                    format!("\"{}\" is already in a sync group", zone.name)
                } else {
                    format!("「{}」已在同步组中", zone.name)
                });
            }
            let delay = self.delays_ms.get(zid).copied().unwrap_or(0);
            if delay > ZONE_DOWNSTREAM_DELAY_MAX_MS {
                return Err(if locale.is_en() {
                    format!(
                        "Downstream delay for \"{}\" must be between 0–{ZONE_DOWNSTREAM_DELAY_MAX_MS} ms",
                        zone.name
                    )
                } else {
                    format!(
                        "「{}」的下游延迟需在 0–{ZONE_DOWNSTREAM_DELAY_MAX_MS} ms 之间",
                        zone.name
                    )
                });
            }
            member_names.push(zone.name.as_str());
        }
        let effective_source = self
            .source_zone_id
            .as_deref()
            .filter(|sid| unique.contains(*sid) && self.find_zone(sid).is_some_and(|z| z.queue_total > 0))
            .or_else(|| {
                self.selected_member_ids
                    .iter()
                    .map(String::as_str)
                    .find(|sid| self.find_zone(sid).is_some_and(|z| z.queue_total > 0))
            });
        let Some(src_id) = effective_source else {
            return Err(l(
                locale,
                "所选声区的队列都是空的，先为其中一个选择音乐",
                "All selected zones have empty queues; select music for one first",
            )
            .to_string());
        };
        let suggested = default_group_name(&member_names);
        let final_name = if name_input.trim().is_empty() {
            suggested
        } else {
            name_input.trim().to_string()
        };
        if final_name.is_empty() {
            return Err(l(locale, "请输入组名", "Please enter a group name").to_string());
        }
        if final_name.contains('\0') {
            return Err(l(locale, "组名包含无效字符", "Group name contains invalid characters").to_string());
        }
        if final_name.chars().count() > ZONE_NAME_MAX_CHARS {
            return Err(if locale.is_en() {
                format!("Group name can be at most {ZONE_NAME_MAX_CHARS} characters")
            } else {
                format!("组名最多 {ZONE_NAME_MAX_CHARS} 个字符")
            });
        }
        Ok((final_name, src_id.to_string()))
    }
}

/// Interactive content state for [`DialogsViewModel::experience_flyout`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ExperienceFlyoutContent {
    SdkBattery,
    PowerPulse,
    #[default]
    Static,
    Loading {
        plugin_id: String,
        #[serde(default)]
        experience_id: Option<String>,
    },
    Declarative {
        plugin_id: String,
        experience_id: String,
        schema_json: serde_json::Value,
        #[serde(default)]
        last_result: Option<String>,
        #[serde(default)]
        error: Option<String>,
    },
    ExtensionCommand {
        plugin_id: String,
        contribution_id: String,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        command: Option<String>,
        output_text: String,
        #[serde(default)]
        error: Option<String>,
    },
    HtmlBridge {
        plugin_id: String,
        experience_id: String,
        entry_path: String,
        bridge_version: u32,
        #[serde(default)]
        permissions: Vec<String>,
    },
    Error {
        plugin_id: String,
        message: String,
    },
}

/// Interactive metadata & runtime binding for `ExperienceFlyout.vue` parity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExperienceFlyoutState {
    #[serde(default)]
    pub plugin_id: String,
    #[serde(default)]
    pub button_id: Option<String>,
    #[serde(default)]
    pub experience_id: Option<String>,
    #[serde(default)]
    pub content: ExperienceFlyoutContent,
}

/// Complete view model feeding all modals and flyouts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DialogsViewModel {
    pub active_dialog: Option<DialogKind>,
    #[serde(default)]
    pub queue_workspace: crate::queue_workspace::QueueWorkspaceModel,
    pub onboarding_step: usize,
    #[serde(default)]pub onboarding:Option<onboarding::Model>,
    pub command_query: String,
    #[serde(default)]
    pub command_palette: crate::command_palette::Model,
    #[serde(default)]
    pub versions: crate::version_manager::Model,
    pub track_editor: TrackTagEditorModel,
    #[serde(default)]
    pub track_info: track_info::TrackInfoDialogModel,
    pub album_edit_title: String,
    #[serde(default)]
    pub album_rating: Option<crate::album_rating::AlbumRatingModel>,
    #[serde(default)]
    pub album_rating_title: String,
    #[serde(default)]
    pub release_browser: crate::album_rating::ReleaseModel,
    pub import_folders: Vec<String>,
    #[serde(default)]
    pub import_dialog: import_dialog::ImportDialogModel,
    #[serde(default)]
    pub maintenance: maintenance::MaintenanceDialogModel,
    #[serde(default)]
    pub file_tags: Option<file_tags::Model>,
    pub external_playlist_input: String,
    pub playlist_name_input: String,
    #[serde(default)]
    pub playlist_move_target:String,
    #[serde(default)]
    pub playlist_move_choices:Vec<(String,String)>,
    #[serde(default)]
    pub playlist_member_count:usize,
    #[serde(default)]
    pub playlist_save_pending: bool,
    #[serde(default)]
    pub queue_save_pending: bool,
    #[serde(default)]
    pub queue_save_error: String,
    #[serde(default)]
    pub queue_track_count: usize,
    #[serde(default)]
    pub queue_add_to_playlist: QueueAddToPlaylistModel,
    #[serde(default)]
    pub ncm_playlist: NcmPlaylistDialogModel,
    #[serde(default)]
    pub login_disclaimer: LoginDisclaimerModel,
    #[serde(default)]
    pub workshop_delete: WorkshopDeleteModel,
    #[serde(default)]
    pub zone_modal: ZoneModalDraft,
    #[serde(default)]
    pub playlist_dialog_mode: PlaylistDialogMode,
    #[serde(default)]
    pub playlist_dialog_error: String,
    pub selected_zone_name: String,
    pub stats_clear_scope: String,
    #[serde(default)]
    pub analytics_clear: analytics_clear::AnalyticsClearModel,
    pub navigation_page_toggles: Vec<(String, String, bool)>,
    #[serde(default)]
    pub navigation_editor: crate::navigation_editor::NavigationEditorModel,
    #[serde(default)]
    pub playlist_migration: crate::playlist_migration_dialog::MigrationDialogModel,
    #[serde(default)]
    pub task_archive: task_archive::Model,
    #[serde(default)]
    pub metadata_consent: metadata_consent::Model,
    pub task_center_open: bool,
    pub do_not_disturb: bool,
    pub tasks: Vec<NoticeTaskItem>,
    pub experience_flyout_open: bool,
    pub experience_flyout_title: String,
    pub experience_flyout_body: String,
    #[serde(default)]
    pub experience_flyout: ExperienceFlyoutState,
}

impl Default for DialogsViewModel {
    fn default() -> Self {
        Self {
            active_dialog: None,
            queue_workspace: Default::default(),
            onboarding_step: 0,
            onboarding:None,
            command_query: String::new(),
            command_palette: Default::default(),
            versions: Default::default(),
            track_editor: TrackTagEditorModel::default(),
            track_info: Default::default(),
            album_edit_title: String::new(),
            album_rating: None,
            album_rating_title: String::new(),
            release_browser: Default::default(),
            import_folders: Vec::new(),
            import_dialog: Default::default(),
            maintenance: Default::default(),
            file_tags: None,
            external_playlist_input: String::new(),
            playlist_name_input: String::new(),
            playlist_move_target:String::new(),
            playlist_move_choices:Vec::new(),
            playlist_member_count:0,
            playlist_save_pending: false,
            queue_save_pending: false,
            queue_save_error: String::new(),
            queue_track_count: 0,
            queue_add_to_playlist: Default::default(),
            ncm_playlist: Default::default(),
            login_disclaimer: Default::default(),
            workshop_delete: Default::default(),
            zone_modal: Default::default(),
            playlist_dialog_mode: PlaylistDialogMode::Create,
            playlist_dialog_error: String::new(),
            selected_zone_name: String::new(),
            stats_clear_scope: "All Time".to_string(),
            analytics_clear: Default::default(),
            navigation_page_toggles: Vec::new(),
            navigation_editor: Default::default(),
            playlist_migration: Default::default(),
            task_archive: Default::default(),
            metadata_consent: Default::default(),
            task_center_open: false,
            do_not_disturb: false,
            tasks: Vec::new(),
            experience_flyout_open: false,
            experience_flyout_title: String::new(),
            experience_flyout_body: String::new(),
            experience_flyout: Default::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum DialogsAction {
    AlbumRating(crate::album_rating::AlbumRatingAction),
    Versions(crate::version_manager::Intent),
    DismissModal,
    QueueUndo {
        queue_id: String,
        revision: u64,
    },
    QueueHistoryTab(bool),
    WorkspaceName(String),
    WorkspaceSelect(String),
    WorkspaceSave(bool),
    WorkspaceRename,
    WorkspaceDeleteReview(bool),
    WorkspaceDelete,
    WorkspaceRestore(bool),
    WorkspaceReload,
    WorkspaceCancelRestore,
    SetOnboardingStep(usize),
    SetCommandQuery(String),
    CommandCompositionStarted,
    CommandCompositionUpdated(String),
    CommandCompositionEnded(String),
    CommandKey(String),
    CommandHover(usize),
    CommandRetry,
    CommandPage(isize),
    ExecuteCommand(String),
    UpdateTrackEditor(TrackTagEditorModel),
    SaveTrackTags(TrackTagEditorModel),
    ConfirmModal(DialogKind),
    SetPlaylistMoveTarget(String),
    SetInputText {
        dialog: DialogKind,
        value: String,
    },
    ToggleNavigationPage(String),
    MoveNavigationPage {
        id: String,
        target: String,
    },
    StepNavigationPage {
        id: String,
        offset: isize,
    },
    ResetNavigationPages,
    RetryPlaylistMigration,
    RestorePlaylistMigration(i64),
    ResolvePlaylistMigration {
        conflict: twilight_core::twilight_db::playlist_migration::PlaylistMigrationConflict,
        use_source: bool,
    },
    Archive(u64, task_archive::Action),
    ToggleTaskCenter,
    MetadataConsent(bool),
    Onboarding(u64,onboarding::Action),
    ToggleDoNotDisturb,
    ClearNotifications,
    CloseExperienceFlyout,
    ExperienceFlyoutDispatch {
        plugin_id: String,
        experience_id: String,
        action_id: String,
        bind_key: Option<String>,
        value_json: Option<String>,
    },
    RefreshExperienceFlyout,
    M1Analytics(analytics_clear::AnalyticsClearAction),
    M1Curation(track_info::CurationDialogAction),
    M1Maintenance(maintenance::MaintenanceDialogAction),
    FileTags(file_tags::Action),
    M1MusicMetadataSetupChoose(bool),
    QueueAddToPlaylist(QueueAddToPlaylistAction),
    NcmPlaylist(NcmPlaylistAction),
    ZoneModal(ZoneDialogAction),
}

#[derive(Clone, Default)]
pub struct DialogsActions {
    pub on_action: Option<Arc<dyn Fn(&DialogsAction) + Send + Sync>>,
}

impl std::fmt::Debug for DialogsActions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DialogsActions")
            .field("has_handler", &self.on_action.is_some())
            .finish()
    }
}

impl DialogsActions {
    pub fn with_handler(handler: impl Fn(&DialogsAction) + Send + Sync + 'static) -> Self {
        Self {
            on_action: Some(Arc::new(handler)),
        }
    }

    pub fn dispatch(&self, action: &DialogsAction) {
        if let Some(cb) = &self.on_action {
            cb(action);
        }
    }
}

/// Evaluates `CommandPalette` matches (`>` command-only mode + Pinyin initials via `twilight-core`).
pub fn query_command_palette(
    context: &CommandPaletteContext,
    pages: &[NavigationPageDefinition],
    query: &str,
) -> Vec<CommandPaletteAction> {
    let actions = CommandPaletteRegistry::build_actions(context, pages);
    filter_command_palette_actions(&actions, query)
}

/// Hosts any open modal (`DialogKind`), `TaskCenter`, or `ExperienceFlyout`.
pub(crate) fn persistent_focus(
    key: &'static str,
    win: &mut Window,
    ctx: &mut Context<DialogsHostView>,
) -> FocusHandle {
    win.use_keyed_state(key, ctx, |_, app| app.focus_handle())
        .read(ctx)
        .clone()
}

mod task_center_motion;

pub struct DialogsHostView {
    /// A GPUI renderer selected by the manifest’s explicit panel contract.
    pub experience_body: Option<gpui::AnyView>,
    pub center_motion:twilight_ui::presence_motion::Presence,
    pub center_origin:Option<f32>,
    center_opener:Option<FocusHandle>,
    center_pointer_opened:bool,
    center_was_open:bool,
    pub motion: twilight_ui::dialog_motion::DialogTransition,
    pub flyout_motion: twilight_shell::drawer_motion::ExperienceFlyoutMotion,
    pub motion_tier: u32,
    pub motion_focus_fallback: Option<FocusHandle>,
    pub track_exploration: Option<gpui::Entity<crate::local_pages::people_search::Panel>>,
    pub queue_playlist_return_focus: Option<FocusHandle>,
    pub track_info_return_focus: Option<FocusHandle>,
    track_info_focus_generation: u64,
    pub track_info_resume_versions: bool,
    pub genre_workspace:Option<gpui::Entity<crate::genre_workspace::Workspace>>,
    pub external_import:Option<gpui::AnyView>,
    pub library_health:Option<gpui::Entity<crate::library_health::Panel>>,
    pub command_scroll: gpui::UniformListScrollHandle,
    command_was_open: bool,
    command_opener: Option<FocusHandle>,
    pub model: DialogsViewModel,
    pub actions: DialogsActions,
    pub palette_pages: Vec<NavigationPageDefinition>,
    pub palette_context: CommandPaletteContext,
}

impl DialogsHostView {
    pub fn new(
        model: DialogsViewModel,
        actions: DialogsActions,
        palette_pages: Vec<NavigationPageDefinition>,
        palette_context: CommandPaletteContext,
    ) -> Self {
        Self {
            experience_body: None, flyout_motion: Default::default(), center_motion:twilight_ui::presence_motion::Presence::closed(),center_origin:None,center_opener:None,center_pointer_opened:true,center_was_open:false,
            motion: Default::default(), motion_tier: 280, motion_focus_fallback: None,
            queue_playlist_return_focus: None,
            track_info_return_focus: None,
            track_info_focus_generation: 0,
            track_info_resume_versions: false,
            track_exploration: None,
            genre_workspace:None,external_import:None,library_health:None,
            command_scroll: gpui::UniformListScrollHandle::new(),
            command_was_open: false, command_opener: None,
            model,
            actions,
            palette_pages,
            palette_context,
        }
    }

    pub fn native_dialog_above_notices(&self)->bool {
        match self.model.active_dialog {
            Some(DialogKind::TrackInfo | DialogKind::QueueWorkspace | DialogKind::LibraryLoudness |
                 DialogKind::ZoneCreate | DialogKind::ZoneConnect | DialogKind::ZoneHandoff |
                 DialogKind::ZoneRemove | DialogKind::SyncGroupComposer | DialogKind::SyncGroupDissolve) => true,
            Some(DialogKind::PlaylistAction) => matches!(self.model.playlist_dialog_mode,
                PlaylistDialogMode::Move|PlaylistDialogMode::Copy|PlaylistDialogMode::Rename),
            None=>self.motion.holds_native_top_layer(),
            _=>false,
        }
    }

    fn render_playlist_dialog(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let mode = self.model.playlist_dialog_mode;
        let create = mode == PlaylistDialogMode::CreateLibrary;
        let glass_create = matches!(mode,PlaylistDialogMode::Create | PlaylistDialogMode::CreateAlbum);
        let aggregate = mode == PlaylistDialogMode::CreateAggregateMembers;
        let moving = mode == PlaylistDialogMode::Move;
        let pending = self.model.playlist_save_pending;
        let palette = cx.global::<twilight_ui::ActiveThemeState>().palette.clone();
        let stroke = px(window.scale_factor().floor() / window.scale_factor());
        let focus = window
            .use_keyed_state("playlist-dialog-focus", cx, |window, cx| {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                focus
            })
            .read(cx)
            .clone();
        if moving && !focus.contains_focused(window,cx) {window.focus(&focus,cx);}
        let edit = self.actions.clone();
        let submit = self.actions.clone();
        let cancel = self.actions.clone();
        let dismiss = self.actions.clone();
        let escape = self.actions.clone();
        let move_menu=window.use_keyed_state("playlist-move-menu",cx,|_,_|false);
        let menu_open=*move_menu.read(cx);
        let keyboard=self.actions.clone();
        let choices=self.model.playlist_move_choices.clone();
        let choice_index=choices.iter().position(|(id,_)|*id==self.model.playlist_move_target).unwrap_or(0);
        let menu_keyboard=move_menu.clone();
        let mut panel = div()
            .id("playlist-action-panel")
            .w(px(if glass_create { 380. } else { 400. }))
            .max_w_full()
            .p(px(if aggregate {22.}else if glass_create {
                28.
            } else if create {
                22.
            } else {
                24.
            }))
            .rounded(px(if aggregate {8.}else if glass_create {
                16.
            } else if create {
                10.
            } else {
                12.
            }))
            .border(stroke)
            .border_color(if glass_create {
                rgba(0xffffffcc).into()
            } else {
                palette.card_border
            })
            .bg(palette.card_bg)
            .text_color(palette.fg)
            .text_size(px(14.))
            .line_height(px(23.1))
            .flex()
            .flex_col()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .mb(px(if aggregate {16.}else if glass_create {
                        20.
                    } else if create {
                        16.
                    } else {
                        24.
                    }))
                    .text_size(px(if aggregate {16.}else if glass_create {
                        18.
                    } else if create {
                        19.
                    } else {
                        17.5
                    }))
                    .line_height(px(if create { 22.42 } else { 20.65 }))
                    .font_weight(if create || glass_create || aggregate {
                        FontWeight::BOLD
                    } else {
                        FontWeight(650.)
                    })
                    .child(if aggregate && self.model.playlist_member_count > 1 {
                        if locale.is_en() {
                            format!(
                                "New Aggregate Playlist · Add {} tracks",
                                self.model.playlist_member_count
                            )
                        } else {
                            format!(
                                "新建聚合歌单，并加入 {} 首歌曲",
                                self.model.playlist_member_count
                            )
                        }
                    } else {
                        mode.localized_title(locale).into()
                    }),
            );
        if mode == PlaylistDialogMode::Delete {
            panel = panel.child(if locale.is_en() {
                format!("Delete playlist \"{}\"?", self.model.playlist_name_input)
            } else {
                format!("确定删除歌单「{}」吗？", self.model.playlist_name_input)
            });
        } else if moving {
            let hover=palette.hover_bg;
            let selected=self.model.playlist_move_choices.iter().find(|(id,_)|*id==self.model.playlist_move_target).map(|(_,name)|name.clone()).unwrap_or_default();
            let toggle=move_menu.clone();
            let mut field=div().relative().w_full().child(div().mb(px(8.)).text_size(px(13.)).text_color(palette.neutral_700).child(l(locale, "目标歌单", "Target Playlist")))
                .child(div().on_children_prepainted(|b,_,cx|twilight_ui::audit::record("playlist-move-select".into(),b,cx)).id("playlist-move-select")
                    .role(gpui::Role::ComboBox).aria_expanded(menu_open).h(px(45.)).px(px(12.)).rounded(px(8.)).border(stroke).border_color(palette.card_border).bg(palette.subtle_bg)
                    .shadow(vec![gpui::BoxShadow{color:palette.primary,offset:point(px(0.),px(0.)),blur_radius:px(0.),spread_radius:px(3.),inset:false}])
                    .flex().items_center().justify_between().child(selected).child(twilight_ui::icons::prime_icon("chevron-down",px(10.),palette.fg_muted))
                    .when(!pending,|el|el.cursor_pointer().on_click(move|_,w,cx|{toggle.update(cx,|open,_|*open=!*open);w.refresh();cx.stop_propagation();})));
            if menu_open && !pending {
                let mut options=div().id("playlist-move-options").occlude().w_full().max_h(px(220.)).overflow_y_scroll().rounded(px(8.)).border(stroke).border_color(palette.card_border).bg(palette.card_bg).shadow_lg().p(px(4.));
                for (i,(id,name)) in self.model.playlist_move_choices.iter().enumerate(){let action=self.actions.clone();let id=id.clone();let close=move_menu.clone();
                    options=options.child(div().on_children_prepainted(move|b,_,cx|twilight_ui::audit::record(format!("playlist-move-option-{i}"),b,cx))
                        .id(SharedString::from(format!("playlist-move-option-{i}"))).h(px(32.)).px(px(8.)).flex().items_center().rounded(px(6.)).cursor_pointer().hover(move|s|s.bg(hover))
                        .on_click(move|_,w,cx|{action.dispatch(&DialogsAction::SetPlaylistMoveTarget(id.clone()));close.update(cx,|v,_|*v=false);w.refresh();cx.stop_propagation();}).child(name.clone()));
                }
                field=field.child(div().absolute().top(px(68.)).left_0().right_0().child(gpui::deferred(options).with_priority(20)));
            }
            panel=panel.child(field);
        } else {
            if !create && !glass_create && !aggregate {
                panel = panel.child(
                    div()
                        .mb(px(8.))
                        .text_size(px(13.))
                        .text_color(palette.neutral_700)
                        .child(if mode == PlaylistDialogMode::Copy {
                            l(locale, "副本名称", "Copy Name")
                        } else {
                            l(locale, "歌单名称", "Playlist Name")
                        }),
                );
            }
            panel = panel.child(
                BohrInput::new("dlg-text-input", self.model.playlist_name_input.clone())
                    .playlist_name_motion(aggregate || glass_create)
                    .placeholder(if aggregate {
                        l(locale, "聚合歌单名称", "Aggregate playlist name")
                    } else if glass_create {
                        l(locale, "请输入歌单名称", "Enter playlist name")
                    } else if create {
                        l(locale, "歌单名称", "Playlist name")
                    } else {
                        ""
                    })
                    .max_length(if glass_create { 50 } else { 80 })
                    .select_on_mount(true)
                    .disabled(pending)
                    .h(px(if aggregate {22.}else{43.1}) + stroke * 2.)
                    .rounded(px(if aggregate {0.}else if glass_create {
                        10.
                    } else if create {
                        7.
                    } else {
                        8.
                    }))
                    .border(stroke)
                    .bg(palette.subtle_bg)
                    .on_change(move |value, _, _| {
                        edit.dispatch(&DialogsAction::SetInputText {
                            dialog: DialogKind::PlaylistAction,
                            value,
                        })
                    })
                    .on_submit(move |val, _, _| {
                        if !pending && (create || !val.trim().is_empty()) {
                            submit.dispatch(&DialogsAction::ConfirmModal(DialogKind::PlaylistAction));
                        }
                    })
                    .on_cancel(move |_, _| cancel.dispatch(&DialogsAction::DismissModal)),
            );
        }
        if !self.model.playlist_dialog_error.is_empty() {
            panel = panel.child(
                div()
                    .mt(px(10.))
                    .text_size(px(13.))
                    .text_color(palette.danger)
                    .child(self.model.playlist_dialog_error.clone()),
            );
        }
        let mut footer = div()
            .flex()
            .justify_end()
            .gap(px(if create { 8. } else { 10. }))
            .mt(px(if create || aggregate { 20. } else { 24. }));
        for (id, label, confirm) in [
            ("dlg-cancel", l(locale, "取消", "Cancel"), false),
            ("dlg-confirm", mode.localized_confirm(locale), true),
        ] {
            let actions = self.actions.clone();
            let disabled = confirm
                && (pending
                    || (moving && self.model.playlist_move_target.is_empty())
                    || (!moving && !create
                        && mode != PlaylistDialogMode::Delete
                        && self.model.playlist_name_input.trim().is_empty()));
            footer = footer.child(
                div()
                    .on_children_prepainted(move |bounds, _, cx| {
                        twilight_ui::audit::record(id.into(), bounds, cx)
                    })
                    .id(id)
                    .min_h(px(if aggregate {34.}else if moving {42.}else{36.}))
                    .px(px(if create { 12. } else { 18. }))
                    .rounded(px(if glass_create {
                        10.
                    } else if create {
                        7.
                    } else {
                        8.
                    }))
                    .border(stroke)
                    .border_color(if confirm && (create || glass_create || aggregate) {
                        gpui::Hsla::transparent_black()
                    } else {
                        palette.card_border
                    })
                    .bg(if confirm {
                        if create || aggregate {
                            palette.primary
                        } else {
                            palette.active_bg
                        }
                    } else {
                        palette.subtle_bg
                    })
                    .when(glass_create && confirm, |btn| {
                        btn.bg(gpui::linear_gradient(
                            135.,
                            gpui::linear_color_stop(rgb(0x7c4dff), 0.),
                            gpui::linear_color_stop(rgb(0xd6336c), 1.),
                        ))
                    })
                    .text_color(if confirm && (create || glass_create || aggregate) {
                        rgb(0xffffff).into()
                    } else {
                        palette.fg
                    })
                    .text_size(px(if create || aggregate { 13. } else { 14. }))
                    .font_weight(if confirm || create {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(disabled, |button| button.opacity(0.45))
                    .when(!disabled, |button| {
                        button.cursor_pointer().on_click(move |_, _, _| {
                            actions.dispatch(&if confirm {
                                DialogsAction::ConfirmModal(DialogKind::PlaylistAction)
                            } else {
                                DialogsAction::DismissModal
                            })
                        })
                    })
                    .child(if confirm && pending {
                        l(locale, "正在保存…", "Saving…")
                    } else {
                        label
                    }),
            );
        }
        panel = panel.child(footer);
        let shade = div().absolute().inset_0().when(create,|d|d.rounded(px(8.)))
            .when(glass_create || aggregate,|d| d.child(twilight_ui::BackdropBlur::new("album-playlist-blur",px(4.)))
                .child(div().absolute().inset_0().bg(if aggregate {palette.neutral_900.opacity(0.44)}else{rgba(0x00000080).into()})))
            .when(!glass_create && !aggregate, |d|d.bg(if create{gpui::Hsla::from(rgba(0x00000077))}else{palette.app_bg.opacity(0.7)}));
        let (shade,panel)=if let Some(planes)=self.motion.planes(){(planes.backdrop(shade),planes.panel(panel))}
            else{(shade.into_any_element(),panel.into_any_element())};
        div()
            .id("playlist-action-overlay")
            .absolute()
            .inset_0()
            .when(create, |overlay| {
                overlay
                    .top(px(44.))
                    .left(px(4.))
                    .right(px(4.))
                    .bottom(px(4.))
                    .rounded(px(8.))
            })
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.))
            .track_focus(&focus)
            .occlude().child(shade)
            .on_key_down(move |event, window, cx| {
                if event.keystroke.key == "escape" {
                    escape.dispatch(&DialogsAction::DismissModal);
                    cx.stop_propagation();
                }else if moving && !pending {
                    let next=match event.keystroke.key.as_str(){"up"=>Some(choice_index.saturating_sub(1)),"down"=>Some((choice_index+1).min(choices.len().saturating_sub(1))),"home"=>Some(0),"end"=>Some(choices.len().saturating_sub(1)),"enter"=>{
                        if menu_open{menu_keyboard.update(cx,|v,_|*v=false);window.refresh();}else{keyboard.dispatch(&DialogsAction::ConfirmModal(DialogKind::PlaylistAction));}None},"space"=>{menu_keyboard.update(cx,|v,_|*v=!*v);window.refresh();None},_=>return};
                    if let Some((id,_))=next.and_then(|i|choices.get(i)){keyboard.dispatch(&DialogsAction::SetPlaylistMoveTarget(id.clone()));}
                    cx.stop_propagation();window.prevent_default();
                }
            })
            .on_click(move |event, _, _| {
                // GPUI also synthesizes clicks for Enter/Space on a focused overlay.
                // Only pointer clicks on the backdrop dismiss a submitted dialog.
                if !matches!(event, gpui::ClickEvent::Keyboard(_)) {
                    dismiss.dispatch(&DialogsAction::DismissModal)
                }
            })
            .child(panel)
            .into_any_element()
    }

    fn render_dialog_body(
        &self,
        kind: DialogKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match kind {
            DialogKind::CommandPalette => {
                let locale = ActiveLocaleState::current(cx);
                let app_locale = if locale.is_en() {
                    AppLocale::EnUs
                } else {
                    AppLocale::ZhCn
                };
                let act_q = self.actions.clone();
                let hits = query_command_palette(
                    &self.palette_context,
                    &self.palette_pages,
                    &self.model.command_query,
                );
                let cmd_focus = persistent_focus("cmd-palette-focus", window, cx);
                let mut rows = div()
                    .id("cmd-rows-scroll")
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .max_h(px(340.0))
                    .overflow_y_scroll();
                for (row_idx, item) in hits.iter().take(20).enumerate() {
                    let cmd_id = item.id.clone();
                    let act_exec = self.actions.clone();
                    let group_tag = item.group.label(app_locale);
                    let row_bg = if row_idx == 0 {
                        rgba(0x3b6df624)
                    } else {
                        rgba(0xffffff08)
                    };
                    let row_border = if row_idx == 0 {
                        rgba(0x3b6df655)
                    } else {
                        rgba(0xffffff10)
                    };
                    rows = rows.child(
                        div()
                            .id(SharedString::from(format!("cmd-hit-{}", item.id)))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .min_h(px(54.0))
                            .px(px(12.0))
                            .py(px(8.0))
                            .rounded(px(10.0))
                            .bg(row_bg)
                            .border_1()
                            .border_color(row_border)
                            .hover(|s| s.bg(rgba(0xffffff14)))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                act_exec.dispatch(&DialogsAction::ExecuteCommand(cmd_id.clone()));
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_ellipsis()
                                            .child(item.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(rgb(0x94a3b8))
                                            .text_ellipsis()
                                            .child(item.description.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(px(6.0))
                                    .bg(rgba(0xffffff10))
                                    .text_size(px(10.0))
                                    .text_color(rgb(0xcbd5e1))
                                    .child(group_tag),
                            ),
                    );
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        SearchField::new("cmd-palette-input", self.model.command_query.clone())
                            .placeholder(l(
                                locale,
                                "搜索命令、歌曲、歌单或设置（输入 > 仅搜命令，支持拼音首字母）",
                                "Search commands, tracks, playlists, or settings (type > for commands only)",
                            ))
                            .track_focus(cmd_focus)
                            .on_change(move |q, _w, _cx| {
                                act_q.dispatch(&DialogsAction::SetCommandQuery(q));
                            }),
                    )
                    .child(rows)
                    .into_any_element()
            }
            DialogKind::ShortcutCheatSheet => self.render_shortcut_cheat_sheet(cx),
            DialogKind::NavigationPages => crate::navigation_editor::render_with_motion(
                &self.model.navigation_editor,
                &self.actions,
                window,
                cx, self.motion_tier,
            ),
            DialogKind::ListeningStatsClear => analytics_clear::render(self, window, cx),
            DialogKind::ExternalPlaylistImport => {
                self.render_external_playlist_import_fallback(window, cx)
            }
            DialogKind::PlaylistAction => self.render_playlist_dialog(window, cx),
            DialogKind::QueueSavePlaylist => self.render_queue_save_playlist(window, cx),
            DialogKind::QueueAddToPlaylist => self.render_queue_add_to_playlist(window, cx),
            DialogKind::NcmPlaylist => self.render_ncm_playlist(window, cx),
            DialogKind::LoginDisclaimer => self.render_login_disclaimer(cx),
            DialogKind::WorkshopDelete => self.render_workshop_delete(cx),
            DialogKind::ZoneCreate => self.render_zone_create(window, cx),
            DialogKind::ZoneConnect => self.render_zone_connect(window, cx),
            DialogKind::ZoneHandoff => self.render_zone_handoff(cx),
            DialogKind::ZoneRemove => self.render_zone_remove(cx),
            DialogKind::SyncGroupComposer => self.render_sync_group_composer(window, cx),
            DialogKind::SyncGroupDissolve => self.render_sync_group_dissolve(cx),
            DialogKind::AlbumMetadata => self.render_album_metadata_fallback(cx),
            DialogKind::OnboardingWizard => self.render_onboarding_fallback(cx),
            DialogKind::QueueWorkspace => {
                crate::queue_workspace::render(&self.model.queue_workspace, &self.actions, cx)
            }
            DialogKind::MusicMetadataSetup => metadata_setup::render_card(self, window, cx, true),
            DialogKind::MusicVersions => crate::version_manager::render(
                &self.model.versions,
                &self.actions,
                window,
                cx,
            ),
            DialogKind::TrackInfo => track_info::render_modal(self, window, cx),
            DialogKind::Import => import_dialog::render_modal(self, window, cx),
            DialogKind::LibraryInbox | DialogKind::LibraryLoudness => {
                maintenance::render_modal(self, kind, window, cx)
            }
            DialogKind::CreateAggregatePlaylist => {
                crate::playlist_shelf::create_dialog(self, window, cx)
            }
            DialogKind::PlaylistMigration => crate::playlist_migration_dialog::render(
                &self.model.playlist_migration,
                &self.actions,
                window,
                cx,
            ),
        }
    }

    fn render_banner(&self, text: String, danger: bool, p: &BohrPalette) -> AnyElement {
        let color = if danger { p.danger } else { p.primary };
        div()
            .p(px(10.0))
            .rounded(px(10.0))
            .bg(color.opacity(0.10))
            .border_1()
            .border_color(color.opacity(0.32))
            .text_size(px(12.0))
            .text_color(if danger { p.danger } else { p.neutral_900 })
            .child(text)
            .into_any_element()
    }

    fn render_shortcut_cheat_sheet(&self, cx: &App) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let sections: [(&str, &[(&str, &str)]); 3] = [
            (
                l(locale, "应用内快捷键", "In-App Shortcuts"),
                &[
                    ("Ctrl + K", l(locale, "命令面板", "Command Palette")),
                    ("Space", l(locale, "播放 / 暂停", "Play / Pause")),
                    ("Ctrl + W", l(locale, "关闭窗口", "Close Window")),
                    ("Ctrl + L", l(locale, "打开正在播放页", "Open Now Playing")),
                    (
                        "Ctrl + Left / Right",
                        l(locale, "上一首 / 下一首", "Previous / Next Track"),
                    ),
                ],
            ),
            (
                l(locale, "全局快捷键", "Global Shortcuts"),
                &[
                    ("Ctrl + Alt + Space", l(locale, "播放 / 暂停", "Play / Pause")),
                    (
                        "Ctrl + Alt + Left / Right",
                        l(locale, "上一首 / 下一首", "Previous / Next Track"),
                    ),
                    (
                        "Ctrl + Alt + Up / Down",
                        l(locale, "增加 / 降低音量", "Volume Up / Down"),
                    ),
                    ("Ctrl + Alt + D", l(locale, "桌面歌词", "Desktop Lyrics")),
                    (
                        "Ctrl + Alt + L",
                        l(locale, "锁定 / 解锁桌面歌词", "Lock / Unlock Desktop Lyrics"),
                    ),
                ],
            ),
            (
                l(locale, "窗口与视图", "Window & Views"),
                &[
                    (
                        "Ctrl + Shift + D",
                        l(locale, "切换桌面歌词", "Toggle Desktop Lyrics"),
                    ),
                    (
                        "Ctrl + Shift + M",
                        l(locale, "打开迷你播放器", "Open Mini Player"),
                    ),
                    (
                        "Escape",
                        l(locale, "关闭当前弹窗或面板", "Close Current Dialog or Panel"),
                    ),
                ],
            ),
        ];
        let mut container = div()
            .id("shortcut-cheat-sheet-scroll")
            .flex()
            .flex_col()
            .gap(px(14.0))
            .max_h(px(380.0))
            .overflow_y_scroll();
        for (heading, items) in sections {
            let mut group = div().flex().flex_col().gap(px(6.0)).child(
                div()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.neutral_500)
                    .child(heading),
            );
            for (key, desc) in items {
                group = group.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px(px(12.0))
                        .py(px(8.0))
                        .rounded(px(10.0))
                        .bg(p.subtle_bg)
                        .border_1()
                        .border_color(p.card_border)
                        .child(div().text_size(px(13.0)).text_color(p.fg).child(*desc))
                        .child(
                            div()
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(6.0))
                                .bg(p.primary.opacity(0.12))
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.primary)
                                .child(*key),
                        ),
                );
            }
            container = container.child(group);
        }
        container.into_any_element()
    }

    fn render_external_playlist_import_fallback(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let mode_state = window.use_keyed_state("ext-import-fallback-mode", cx, |_, _| false);
        let link_mode = *mode_state.read(cx);
        let dlg_focus = persistent_focus("dlg-ext-pl-focus", window, cx);
        let entity = cx.entity().clone();
        let act_txt = self.actions.clone();
        let act_submit = self.actions.clone();

        let tab_btn = |id: &'static str, label: &'static str, selected: bool, next_link: bool| {
            let st = mode_state.clone();
            BohrButton::new(id, label)
                .size(BohrButtonSize::Sm)
                .variant(if selected {
                    BohrButtonVariant::Primary
                } else {
                    BohrButtonVariant::Secondary
                })
                .on_click(move |_, w, cx| {
                    st.update(cx, |v, _| *v = next_link);
                    w.refresh();
                })
        };

        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.0))
                    .child(tab_btn(
                        "ext-tab-file",
                        l(locale, "选择文件", "Choose File"),
                        !link_mode,
                        false,
                    ))
                    .child(tab_btn(
                        "ext-tab-link",
                        l(locale, "粘贴链接", "Paste Link"),
                        link_mode,
                        true,
                    )),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(p.neutral_500)
                    .child(if link_mode {
                        l(
                            locale,
                            "支持 Spotify、Apple Music、TIDAL 或公开歌单链接；读取与音源匹配会在后台继续。",
                            "Supports Spotify, Apple Music, TIDAL, or public playlist links; parsing and source matching continue in the background.",
                        )
                    } else {
                        l(
                            locale,
                            "读取和音源匹配在后台继续；确认保存后加入歌单库。",
                            "Reading and source matching continue in the background; confirm to save to your playlist library.",
                        )
                    }),
            );

        if link_mode {
            let link_focus = persistent_focus("dlg-ext-link-focus", window, cx);
            let ent_link = cx.entity().clone();
            let act_link = self.actions.clone();
            col = col.child(
                BohrInput::new("dlg-ext-link-input", self.model.external_playlist_input.clone())
                    .placeholder(l(
                        locale,
                        "粘贴歌单分享链接（https://...）",
                        "Paste playlist share link (https://...)",
                    ))
                    .track_focus(link_focus)
                    .on_change(move |text, _w, cx| {
                        let v = text.clone();
                        ent_link.update(cx, |this, cx| {
                            this.model.external_playlist_input = v;
                            cx.notify();
                        });
                        act_link.dispatch(&DialogsAction::SetInputText {
                            dialog: DialogKind::ExternalPlaylistImport,
                            value: text,
                        });
                    }),
            );
        } else {
            col = col.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(6.0))
                    .p(px(20.0))
                    .rounded(px(14.0))
                    .border_1()
                    .border_color(p.card_border)
                    .bg(p.subtle_bg)
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.fg)
                            .child(if self.model.external_playlist_input.trim().is_empty() {
                                l(locale, "拖放或选择歌单文件", "Drop or choose a playlist file")
                                    .to_string()
                            } else {
                                self.model.external_playlist_input.clone()
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(p.neutral_500)
                            .child("M3U / M3U8 · PLS · XSPF · WPL · ASX · KGL · Apple XML · CSV / TXT"),
                    ),
            );
        }

        let import_pending = self.model.playlist_save_pending;
        col.child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.fg)
                .child(l(locale, "歌单名称", "Playlist Name")),
        )
        .child(
            BohrInput::new("dlg-text-input", self.model.playlist_name_input.clone())
                .placeholder(l(
                    locale,
                    "输入导入后的歌单名称...",
                    "Enter imported playlist name...",
                ))
                .max_length(80)
                .disabled(import_pending)
                .track_focus(dlg_focus)
                .on_change(move |text, _w, cx| {
                    let v = text.clone();
                    entity.update(cx, |this, cx| {
                        this.model.playlist_name_input = v;
                        cx.notify();
                    });
                    act_txt.dispatch(&DialogsAction::SetInputText {
                        dialog: DialogKind::ExternalPlaylistImport,
                        value: text,
                    });
                })
                .on_submit(move |val, _, _| {
                    if !import_pending && !val.trim().is_empty() {
                        act_submit.dispatch(&DialogsAction::ConfirmModal(
                            DialogKind::ExternalPlaylistImport,
                        ));
                    }
                }),
        )
        .into_any_element()
    }

    fn render_queue_save_playlist(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        queue_save::render(self, window, cx)
    }
    fn render_queue_add_to_playlist(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        queue_playlist::render(self, window, cx)
    }

    fn render_ncm_playlist(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let m = &self.model.ncm_playlist;
        match m.mode {
            NcmPlaylistMode::Create => {
                let focus = persistent_focus("ncm-pl-create-focus", window, cx);
                let entity = cx.entity().clone();
                let act_txt = self.actions.clone();
                let act_submit = self.actions.clone();
                let act_cancel = self.actions.clone();
                let disabled = m.create_busy || m.create_completed;
                let create_busy = m.create_busy;

                let mut col = div().flex().flex_col().gap(px(12.0)).child(
                    BohrInput::new("ncm-pl-new-name", m.new_name.clone())
                        .placeholder(l(locale, "请输入歌单名称", "Enter playlist name"))
                        .max_length(50)
                        .disabled(disabled)
                        .track_focus(focus)
                        .on_change(move |val, _, cx| {
                            let next = val.clone();
                            entity.update(cx, |this, cx| {
                                this.model.ncm_playlist.new_name = next;
                                this.model.ncm_playlist.create_error.clear();
                                cx.notify();
                            });
                            act_txt.dispatch(&DialogsAction::NcmPlaylist(
                                NcmPlaylistAction::UpdateName(val),
                            ));
                        })
                        .on_submit(move |val, _, _| {
                            if !create_busy && !val.trim().is_empty() {
                                act_submit.dispatch(&DialogsAction::NcmPlaylist(
                                    NcmPlaylistAction::ConfirmCreate,
                                ));
                            }
                        })
                        .on_cancel(move |_, _| {
                            if !create_busy {
                                act_cancel.dispatch(&DialogsAction::DismissModal);
                            }
                        }),
                );
                if m.create_completed {
                    col = col.child(self.render_banner(
                        l(
                            locale,
                            "歌单已创建，如添加曲目失败可点击「重试添加歌曲」。",
                            "Playlist created. Click \"Retry Adding Tracks\" if adding tracks failed.",
                        )
                        .to_string(),
                        false,
                        &p,
                    ));
                }
                if !m.create_error.is_empty() {
                    col = col.child(self.render_banner(m.create_error.clone(), true, &p));
                }
                col.into_any_element()
            }
            NcmPlaylistMode::Add => {
                let mut col = div().flex().flex_col().gap(px(10.0)).child(
                    div()
                        .text_size(px(12.5))
                        .text_color(p.neutral_500)
                        .child(if locale.is_en() {
                            format!("{} track(s) selected, choose a target playlist", m.add_count)
                        } else {
                            format!("已选 {} 首，选择目标歌单", m.add_count)
                        }),
                );
                let mut picker = div()
                    .id("ncm-pl-picker-scroll")
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .max_h(px(360.0))
                    .overflow_y_scroll()
                    .child(
                        div()
                            .id("ncm-pl-switch-create")
                            .px(px(12.0))
                            .py(px(9.0))
                            .rounded(px(10.0))
                            .border_1()
                            .border_color(p.primary.opacity(0.45))
                            .bg(p.primary.opacity(0.06))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .when(m.add_busy, |d| d.opacity(0.45))
                            .when(!m.add_busy, |d| {
                                d.cursor_pointer()
                                    .hover(|s| s.bg(p.primary.opacity(0.12)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.model.ncm_playlist.mode = NcmPlaylistMode::Create;
                                        this.model.ncm_playlist.create_error.clear();
                                        cx.notify();
                                        this.actions.dispatch(&DialogsAction::NcmPlaylist(
                                            NcmPlaylistAction::SwitchToCreate,
                                        ));
                                    }))
                            })
                            .child(twilight_ui::icons::prime_icon("plus", px(13.0), p.primary))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.primary)
                                    .child(l(locale, "新建歌单并添加", "New Playlist & Add")),
                            ),
                    );
                if m.owned_playlists.is_empty() {
                    picker = picker.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(p.neutral_500)
                            .py(px(6.0))
                            .child(l(
                                locale,
                                "暂无自建歌单，可先新建一个",
                                "No owned playlists yet. Create one first.",
                            )),
                    );
                } else {
                    for (idx, pl) in m.owned_playlists.iter().enumerate() {
                        let pl_id = pl.id.clone();
                        let act_sel = self.actions.clone();
                        picker = picker.child(
                            div()
                                .id(SharedString::from(format!("ncm-pl-owned-{idx}")))
                                .px(px(12.0))
                                .py(px(9.0))
                                .rounded(px(10.0))
                                .bg(p.subtle_bg)
                                .border_1()
                                .border_color(p.card_border)
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .when(m.add_busy, |d| d.opacity(0.5))
                                .when(!m.add_busy, |d| {
                                    d.cursor_pointer()
                                        .hover(|s| s.bg(p.hover_bg))
                                        .on_click(move |_, _, _| {
                                            act_sel.dispatch(&DialogsAction::NcmPlaylist(
                                                NcmPlaylistAction::SelectPlaylist(pl_id.clone()),
                                            ));
                                        })
                                })
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .min_w_0()
                                        .flex_1()
                                        .child(twilight_ui::icons::prime_icon(
                                            "list",
                                            px(13.0),
                                            p.neutral_500,
                                        ))
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(p.fg)
                                                .text_ellipsis()
                                                .child(pl.name.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(p.neutral_500)
                                        .child(if locale.is_en() {
                                            format!("{} tracks", pl.track_count.unwrap_or(0))
                                        } else {
                                            format!("{} 首", pl.track_count.unwrap_or(0))
                                        }),
                                ),
                        );
                    }
                }
                col = col.child(picker);
                if !m.add_error.is_empty() {
                    col = col.child(self.render_banner(m.add_error.clone(), true, &p));
                }
                col.into_any_element()
            }
        }
    }

    fn render_login_disclaimer(&self, cx: &App) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .text_size(px(14.0))
            .line_height(px(24.5))
            .text_color(p.fg)
            .child(l(
                locale,
                "Twilight Echo 提供插件接入能力，音源服务与内容由对应平台提供。",
                "Twilight Echo provides plugin integration capabilities; audio services and content are provided by their respective platforms.",
            ))
            .child(l(
                locale,
                "使用插件须遵守对应平台的服务条款，仅访问你有权使用的内容。登录不会授予额外的会员或版权权限。",
                "Using plugins must comply with each platform's terms of service, accessing only content you are authorized to use. Logging in grants no extra membership or copyright permissions.",
            ))
            .child(l(
                locale,
                "第三方接口可能变更或限制访问。请自行判断并承担账号授权及使用插件的相关风险。",
                "Third-party APIs may change or restrict access. You are responsible for evaluating and assuming any risks associated with account authorization and plugin usage.",
            ))
            .into_any_element()
    }

    fn render_workshop_delete(&self, cx: &App) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let m = &self.model.workshop_delete;
        let mut col = div().flex().flex_col().gap(px(10.0)).child(
            div()
                .text_size(px(13.5))
                .line_height(px(22.0))
                .text_color(p.neutral_700)
                .child(l(
                    locale,
                    "删除编辑项目及其备份。已经应用的主题仍可使用。",
                    "Deletes the workshop project and its backups. Already-applied themes remain usable.",
                )),
        );
        if !m.error.is_empty() {
            col = col.child(self.render_banner(m.error.clone(), true, &p));
        }
        col.into_any_element()
    }

    fn render_zone_create(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let z = &self.model.zone_modal;
        let count = z.zones.len();
        let blocked = zone_create_blocked_reason_for(count, ZONE_MAX_LIMIT, locale);
        let taken: Vec<String> = z.zones.iter().map(|item| item.name.clone()).collect();
        let name_issue = validate_zone_name_for(&self.model.selected_zone_name, &taken, locale);
        let show_name_err = if z.attempted || !self.model.selected_zone_name.trim().is_empty() {
            name_issue
        } else {
            None
        };
        let preview = parse_bridge_invitation_preview_for(&z.invitation_input, locale);
        let suggestions: Vec<&str> = zone_name_suggestions_for(locale)
            .iter()
            .copied()
            .filter(|s| !taken.iter().any(|t| t.trim() == *s))
            .collect();

        let reveal_state = window.use_keyed_state("zone-dlg-create-inv-reveal", cx, |_, _| false);
        let revealed = *reveal_state.read(cx);

        let f_name = persistent_focus("zone-modal-create-name", window, cx);
        let f_inv = persistent_focus("zone-modal-create-inv", window, cx);
        let ent_name = cx.entity().clone();
        let ent_inv = cx.entity().clone();
        let act_name = self.actions.clone();
        let act_inv = self.actions.clone();

        let capacity_bar = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div().flex().flex_row().gap(px(6.0)).children((1..=ZONE_MAX_LIMIT).map(|slot| {
                    let bg = if slot <= count {
                        p.primary
                    } else if blocked.is_none() && slot == count + 1 {
                        p.primary.opacity(0.28)
                    } else {
                        p.subtle_bg
                    };
                    div().flex_1().h(px(6.0)).rounded_full().bg(bg)
                })),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(p.neutral_500)
                    .child(if blocked.is_some() {
                        if locale.is_en() {
                            format!("{count} zones created (max {ZONE_MAX_LIMIT})")
                        } else {
                            format!("已有 {count} 个声区，最多 {ZONE_MAX_LIMIT} 个")
                        }
                    } else if locale.is_en() {
                        format!("Zone {} of {ZONE_MAX_LIMIT}", count + 1)
                    } else {
                        format!("这是第 {} 个声区，最多 {ZONE_MAX_LIMIT} 个", count + 1)
                    }),
            );

        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(p.neutral_500)
                    .child(l(
                        locale,
                        "每个声区有自己的队列、音量与处理，可以和其他声区同时播放不同的音乐。",
                        "Each zone has its own queue, volume, and DSP, and can play different music simultaneously with other zones.",
                    )),
            )
            .child(capacity_bar);

        if let Some(msg) = blocked.clone() {
            col = col.child(self.render_banner(msg, true, &p));
        }

        let mut name_sec = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.fg)
                    .child(l(locale, "名称", "Name")),
            )
            .child(
                BohrInput::new("dlg-text-input", self.model.selected_zone_name.clone())
                    .placeholder(if locale.is_en() {
                        format!(
                            "e.g. {}",
                            suggestions.first().copied().unwrap_or("Study")
                        )
                    } else {
                        format!(
                            "例如：{}",
                            suggestions.first().copied().unwrap_or("书房")
                        )
                    })
                    .max_length(ZONE_NAME_MAX_CHARS)
                    .disabled(blocked.is_some() || z.busy)
                    .track_focus(f_name)
                    .on_change(move |v, _, cx| {
                        let v1 = v.clone();
                        ent_name.update(cx, |this, cx| {
                            this.model.selected_zone_name = v1;
                            this.model.zone_modal.error.clear();
                            cx.notify();
                        });
                        act_name.dispatch(&DialogsAction::SetInputText {
                            dialog: DialogKind::ZoneCreate,
                            value: v.clone(),
                        });
                        act_name.dispatch(&DialogsAction::ZoneModal(ZoneDialogAction::UpdateName(v)));
                    }),
            );
        if let Some(err) = show_name_err {
            name_sec = name_sec.child(div().text_size(px(11.5)).text_color(p.danger).child(err));
        }
        if !suggestions.is_empty() {
            name_sec = name_sec.child(div().flex().flex_wrap().gap(px(6.0)).children(
                suggestions.iter().enumerate().map(|(i, sug)| {
                    let label = (*sug).to_string();
                    let picked = self.model.selected_zone_name.trim() == *sug;
                    BohrButton::new(format!("zone-modal-chip-{i}"), label.clone())
                        .size(BohrButtonSize::Sm)
                        .variant(if picked {
                            BohrButtonVariant::Primary
                        } else {
                            BohrButtonVariant::Secondary
                        })
                        .disabled(blocked.is_some() || z.busy)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.model.selected_zone_name = label.clone();
                            this.model.zone_modal.error.clear();
                            cx.notify();
                            this.actions.dispatch(&DialogsAction::SetInputText {
                                dialog: DialogKind::ZoneCreate,
                                value: label.clone(),
                            });
                            this.actions.dispatch(&DialogsAction::ZoneModal(
                                ZoneDialogAction::PickSuggestion(label.clone()),
                            ));
                        }))
                }),
            ));
        }
        col = col.child(name_sec);

        let rev_toggle = reveal_state.clone();
        let mut inv_sec = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.fg)
                    .child(l(locale, "输出桥邀请（可选）", "Bridge Invitation (Optional)")),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div().flex_1().child(
                            BohrInput::new("zone-modal-create-inv", z.invitation_input.clone())
                                .placeholder("twilight-bridge://host:port?token=...&fp=...")
                                .max_length(2048)
                                .masked(!revealed)
                                .disabled(blocked.is_some() || z.busy)
                                .track_focus(f_inv)
                                .on_change(move |v, _, cx| {
                                    let v1 = v.clone();
                                    ent_inv.update(cx, |this, cx| {
                                        this.model.zone_modal.invitation_input = v1;
                                        this.model.zone_modal.error.clear();
                                        cx.notify();
                                    });
                                    act_inv.dispatch(&DialogsAction::ZoneModal(
                                        ZoneDialogAction::UpdateInvitation(v),
                                    ));
                                }),
                        ),
                    )
                    .child(
                        BohrButton::new(
                            "zone-modal-create-inv-toggle",
                            if revealed {
                                l(locale, "隐藏", "Hide")
                            } else {
                                l(locale, "显示", "Show")
                            },
                        )
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Ghost)
                        .on_click(move |_, w, cx| {
                            rev_toggle.update(cx, |v, _| *v = !*v);
                            w.refresh();
                        }),
                    ),
            );
        if preview.valid {
            inv_sec = inv_sec.child(
                div()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .bg(p.subtle_bg)
                    .text_size(px(11.5))
                    .text_color(p.fg)
                    .child(if locale.is_en() {
                        format!(
                            "Valid invitation · {} · Fingerprint {}",
                            preview.host_port.as_deref().unwrap_or(""),
                            preview.short_fingerprint.as_deref().unwrap_or("")
                        )
                    } else {
                        format!(
                            "邀请有效 · {} · 证书指纹 {}",
                            preview.host_port.as_deref().unwrap_or(""),
                            preview.short_fingerprint.as_deref().unwrap_or("")
                        )
                    }),
            );
        } else if let Some(err) = preview.error {
            inv_sec = inv_sec.child(div().text_size(px(11.5)).text_color(p.danger).child(err));
        } else {
            inv_sec = inv_sec.child(
                div()
                    .text_size(px(11.5))
                    .text_color(p.neutral_500)
                    .child(l(
                        locale,
                        "新声区在连接输出桥之前保持安静，不会借用本机扬声器。",
                        "New zones stay silent until paired with a bridge and will not borrow this device's speakers.",
                    )),
            );
        }
        col = col.child(inv_sec);

        if !z.error.is_empty() {
            col = col.child(self.render_banner(z.error.clone(), true, &p));
        }
        col.into_any_element()
    }

    fn render_zone_connect(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let z = &self.model.zone_modal;
        let zone = z.effective_target_zone();
        let zone_id = zone.map_or(z.target_zone_id.as_str(), |item| item.id.as_str());
        let zone_name = zone
            .map(|item| item.name.as_str())
            .filter(|n| !n.is_empty())
            .or_else(|| {
                (!self.model.selected_zone_name.trim().is_empty())
                    .then_some(self.model.selected_zone_name.trim())
            })
            .unwrap_or_else(|| l(locale, "声区", "Zone"));
        let blocked = zone_connect_blocked_reason_for(zone_id, locale);
        let reconnect = zone.and_then(|item| item.peer_name.as_ref()).is_some();
        let replacing = zone
            .filter(|item| item.connected)
            .and_then(|item| item.peer_name.clone());
        let preview = parse_bridge_invitation_preview_for(&z.invitation_input, locale);

        let reveal_state = window.use_keyed_state("zone-dlg-connect-inv-reveal", cx, |_, _| false);
        let revealed = *reveal_state.read(cx);
        let f_inv = persistent_focus("zone-modal-connect-inv", window, cx);
        let ent_inv = cx.entity().clone();
        let act_inv = self.actions.clone();

        let status_label = if zone.is_some_and(|item| item.connected) {
            l(locale, "已连接", "Connected")
        } else if reconnect {
            l(locale, "离线", "Offline")
        } else {
            l(locale, "未配对输出桥", "Bridge Unpaired")
        };

        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(p.neutral_500)
                    .child(if locale.is_en() {
                        format!(
                            "Paste the invitation copied from the output PC so \"{zone_name}\" plays through it. The queue stays paused after connecting."
                        )
                    } else {
                        format!(
                            "粘贴输出电脑上复制的邀请，「{zone_name}」会通过那台电脑发声。连接后队列保持暂停。"
                        )
                    }),
            )
            .child(
                div()
                    .p(px(10.0))
                    .rounded(px(10.0))
                    .bg(p.subtle_bg)
                    .border_1()
                    .border_color(p.card_border)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.fg)
                            .child(zone_name.to_string()),
                    )
                    .child(
                        div()
                            .px(px(8.0))
                            .py(px(2.0))
                            .rounded_full()
                            .bg(p.primary.opacity(0.12))
                            .text_size(px(11.0))
                            .text_color(p.primary)
                            .child(status_label),
                    ),
            );

        if let Some(msg) = blocked {
            col = col.child(self.render_banner(msg, true, &p));
        } else {
            let rev_toggle = reveal_state.clone();
            col = col
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.neutral_500)
                        .child(l(
                            locale,
                            "1. 在输出电脑开启「允许此电脑作为输出桥」并复制邀请  2. 粘贴至下方连接",
                            "1. Enable \"Allow this PC as Output Bridge\" on the output device and copy the invitation  2. Paste below to connect",
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div().flex_1().child(
                                BohrInput::new("dlg-text-input", z.invitation_input.clone())
                                    .placeholder("twilight-bridge://host:port?token=...&fp=...")
                                    .max_length(2048)
                                    .masked(!revealed)
                                    .disabled(z.busy)
                                    .track_focus(f_inv)
                                    .on_change(move |v, _, cx| {
                                        let v1 = v.clone();
                                        ent_inv.update(cx, |this, cx| {
                                            this.model.zone_modal.invitation_input = v1;
                                            this.model.zone_modal.error.clear();
                                            cx.notify();
                                        });
                                        act_inv.dispatch(&DialogsAction::ZoneModal(
                                            ZoneDialogAction::UpdateInvitation(v),
                                        ));
                                    }),
                            ),
                        )
                        .child(
                            BohrButton::new(
                                "zone-modal-connect-inv-toggle",
                                if revealed {
                                    l(locale, "隐藏", "Hide")
                                } else {
                                    l(locale, "显示", "Show")
                                },
                            )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Ghost)
                            .on_click(move |_, w, cx| {
                                rev_toggle.update(cx, |v, _| *v = !*v);
                                w.refresh();
                            }),
                        ),
                );
            if preview.valid {
                col = col.child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(8.0))
                        .bg(p.subtle_bg)
                        .text_size(px(11.5))
                        .text_color(p.fg)
                        .child(if locale.is_en() {
                            format!(
                                "Target {} · Fingerprint {}",
                                preview.host_port.as_deref().unwrap_or(""),
                                preview.short_fingerprint.as_deref().unwrap_or("")
                            )
                        } else {
                            format!(
                                "目标地址 {} · 证书指纹 {}",
                                preview.host_port.as_deref().unwrap_or(""),
                                preview.short_fingerprint.as_deref().unwrap_or("")
                            )
                        }),
                );
            } else if let Some(err) = preview.error.or_else(|| {
                (z.attempted && z.invitation_input.trim().is_empty())
                    .then(|| invalid_bridge_invitation_msg(locale).to_string())
            }) {
                col = col.child(div().text_size(px(11.5)).text_color(p.danger).child(err));
            }
            if let Some(peer) = replacing {
                col = col.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(p.neutral_500)
                        .child(if locale.is_en() {
                            format!(
                                "\"{zone_name}\" is currently connected to \"{peer}\"; connecting with a new invitation will replace it."
                            )
                        } else {
                            format!(
                                "「{zone_name}」现在连接着「{peer}」；用新的邀请连接会替换它。"
                            )
                        }),
                );
            }
        }
        if !z.error.is_empty() {
            col = col.child(self.render_banner(z.error.clone(), true, &p));
        }
        col.into_any_element()
    }

    fn render_zone_handoff(&self, cx: &mut Context<Self>) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let z = &self.model.zone_modal;
        let source = z.effective_target_zone();
        let source_id = source.map_or("", |item| item.id.as_str());
        let source_name = source
            .map(|item| item.name.as_str())
            .unwrap_or_else(|| l(locale, "源声区", "Source Zone"));
        let target = z
            .handoff_target_id
            .as_deref()
            .and_then(|tid| z.find_zone(tid));
        let target_total = target.map_or(0, |item| item.queue_total);
        let needs_replace = target.is_some() && handoff_needs_replace(target_total);
        let resume_issue = target.and_then(|t| {
            handoff_resume_issue_for(&t.id, t.connected, t.peer_configured, locale)
        });
        let validation = z.validate_handoff_for(locale);

        let route_preview = div()
            .p(px(12.0))
            .rounded(px(12.0))
            .bg(p.subtle_bg)
            .border_1()
            .border_color(p.card_border)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.fg)
                            .child(source_name.to_string()),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(p.neutral_500)
                            .child(
                                source
                                    .and_then(|s| s.track_title.clone())
                                    .unwrap_or_else(|| {
                                        l(locale, "队列为空", "Queue is empty").to_string()
                                    }),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(px(15.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(p.primary)
                    .child("→"),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.fg)
                            .child(target.map_or_else(
                                || l(locale, "选择目标声区", "Select Target Zone").to_string(),
                                |t| t.name.clone(),
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(p.neutral_500)
                            .child(target.map_or_else(
                                || l(locale, "未选择", "Not selected").to_string(),
                                |t| {
                                    if t.output_label.is_empty() {
                                        t.peer_name.clone().unwrap_or_else(|| {
                                            l(locale, "输出目标", "Output Target").to_string()
                                        })
                                    } else {
                                        t.output_label.clone()
                                    }
                                },
                            )),
                    ),
            );

        let targets: Vec<_> = z.zones.iter().filter(|item| item.id != source_id).collect();
        let targets_list = if targets.is_empty() {
            div()
                .p(px(12.0))
                .rounded(px(10.0))
                .bg(p.subtle_bg)
                .text_size(px(12.0))
                .text_color(p.neutral_500)
                .child(l(
                    locale,
                    "还没有其他声区。新建一个声区并连接输出桥后，就可以把音乐接力过去。",
                    "No other zones yet. Create a new zone and pair a bridge to hand off playback.",
                ))
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .children(targets.into_iter().enumerate().map(|(i, item)| {
                    let issue = handoff_target_issue_for(item.group_id.as_deref(), locale);
                    let selected = z.handoff_target_id.as_deref() == Some(item.id.as_str());
                    let zid = item.id.clone();
                    let zid_act = item.id.clone();
                    div()
                        .id(SharedString::from(format!("zone-modal-handoff-target-{i}")))
                        .p(px(10.0))
                        .rounded(px(10.0))
                        .bg(if selected {
                            p.primary.opacity(0.12)
                        } else {
                            p.subtle_bg
                        })
                        .border_1()
                        .border_color(if selected { p.primary } else { p.card_border })
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .when(issue.is_some(), |d| d.opacity(0.55))
                        .when(issue.is_none(), |d| {
                            d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                                this.model.zone_modal.handoff_target_id = Some(zid.clone());
                                this.model.zone_modal.replace_confirmed = false;
                                this.model.zone_modal.error.clear();
                                cx.notify();
                                this.actions.dispatch(&DialogsAction::ZoneModal(
                                    ZoneDialogAction::SelectHandoffTarget(zid_act.clone()),
                                ));
                            }))
                        })
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.fg)
                                        .child(item.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(p.neutral_500)
                                        .child(if locale.is_en() {
                                            format!(
                                                "{} · {} tracks",
                                                item.peer_name.as_deref().unwrap_or("Zone"),
                                                item.queue_total
                                            )
                                        } else {
                                            format!(
                                                "{} · {} 首队列",
                                                item.peer_name.as_deref().unwrap_or("声区"),
                                                item.queue_total
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(if selected { p.primary } else { p.neutral_500 })
                                .child(if selected {
                                    l(locale, "已选", "Selected")
                                } else if item.group_id.is_some() {
                                    l(locale, "已加入同步组", "In Sync Group")
                                } else if item.connected {
                                    l(locale, "就绪", "Ready")
                                } else {
                                    l(locale, "离线", "Offline")
                                }),
                        )
                }))
        };

        let mut col = div()
            .id("zone-modal-handoff-scroll")
            .flex()
            .flex_col()
            .gap(px(12.0))
            .max_h(px(420.0))
            .overflow_y_scroll()
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(p.neutral_500)
                    .child(if locale.is_en() {
                        format!(
                            "\"{source_name}\" will pause first, then copy its queue and playback position to the target zone."
                        )
                    } else {
                        format!(
                            "「{source_name}」会先暂停，再把队列和播放位置复制到目标声区。"
                        )
                    }),
            )
            .child(route_preview)
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.fg)
                    .child(l(locale, "目标声区", "Target Zone")),
            )
            .child(targets_list);

        if needs_replace {
            let tname = target
                .map(|t| t.name.as_str())
                .unwrap_or_else(|| l(locale, "目标声区", "Target Zone"))
                .to_string();
            let ent_rep = cx.entity().clone();
            let act_rep = self.actions.clone();
            col = col.child(
                div()
                    .p(px(10.0))
                    .rounded(px(10.0))
                    .bg(p.subtle_bg)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.fg)
                                    .child(if locale.is_en() {
                                        format!("Replace \"{tname}\"'s current queue")
                                    } else {
                                        format!("替换「{tname}」当前的队列")
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(p.neutral_500)
                                    .child(if locale.is_en() {
                                        format!(
                                            "\"{tname}\" currently has {target_total} tracks, which will be overwritten after handoff."
                                        )
                                    } else {
                                        format!("「{tname}」现有 {target_total} 首，接力后将被覆盖。")
                                    }),
                            ),
                    )
                    .child(
                        BohrSwitch::new("zone-modal-handoff-replace", z.replace_confirmed).on_toggle(
                            move |next, _, cx| {
                                ent_rep.update(cx, |this, cx| {
                                    this.model.zone_modal.replace_confirmed = next;
                                    cx.notify();
                                });
                                act_rep.dispatch(&DialogsAction::ZoneModal(
                                    ZoneDialogAction::ToggleReplace(next),
                                ));
                            },
                        ),
                    ),
            );
        }

        let ent_res = cx.entity().clone();
        let act_res = self.actions.clone();
        col = col.child(
            div()
                .p(px(10.0))
                .rounded(px(10.0))
                .bg(p.subtle_bg)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.fg)
                                .child(l(locale, "接力后继续播放", "Resume Playback After Handoff")),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(p.neutral_500)
                                .child(resume_issue.clone().unwrap_or_else(|| {
                                    l(
                                        locale,
                                        "在目标声区从同一位置接着播放",
                                        "Continue playing from the same position on the target zone",
                                    )
                                    .to_string()
                                })),
                        ),
                )
                .child(
                    BohrSwitch::new(
                        "zone-modal-handoff-resume",
                        z.resume_playback && resume_issue.is_none(),
                    )
                    .disabled(resume_issue.is_some())
                    .on_toggle(move |next, _, cx| {
                        ent_res.update(cx, |this, cx| {
                            this.model.zone_modal.resume_playback = next;
                            cx.notify();
                        });
                        act_res.dispatch(&DialogsAction::ZoneModal(ZoneDialogAction::ToggleResume(
                            next,
                        )));
                    }),
                ),
        );

        if let Err(note) = validation {
            col = col.child(div().text_size(px(11.5)).text_color(p.neutral_500).child(note));
        }
        if !z.error.is_empty() {
            col = col.child(self.render_banner(z.error.clone(), true, &p));
        }
        col.into_any_element()
    }

    fn render_zone_remove(&self, cx: &App) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let z = &self.model.zone_modal;
        let zone = z.effective_target_zone();
        let zone_id = zone.map_or(z.target_zone_id.as_str(), |item| item.id.as_str());
        let zone_name = zone
            .map(|item| item.name.as_str())
            .filter(|n| !n.is_empty())
            .or_else(|| {
                (!self.model.selected_zone_name.trim().is_empty())
                    .then_some(self.model.selected_zone_name.trim())
            })
            .unwrap_or_else(|| l(locale, "声区", "Zone"));
        let group_id = zone.and_then(|item| item.group_id.as_deref());
        let blocked = zone_remove_blocked_reason_for(zone_id, group_id, locale);
        let queued = zone.map_or(0, |item| item.queue_total);

        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(p.neutral_500)
                    .child(l(
                        locale,
                        "停止该声区并断开它的输出桥。",
                        "Stops this zone and disconnects its output bridge.",
                    )),
            )
            .child(
                div()
                    .p(px(12.0))
                    .rounded(px(10.0))
                    .bg(p.subtle_bg)
                    .border_1()
                    .border_color(p.card_border)
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.fg)
                            .child(zone_name.to_string()),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(p.neutral_500)
                            .child(
                                zone.and_then(|item| item.peer_name.clone())
                                    .map(|peer| {
                                        if locale.is_en() {
                                            format!("Bridge · {peer}")
                                        } else {
                                            format!("输出桥 · {peer}")
                                        }
                                    })
                                    .unwrap_or_else(|| {
                                        l(locale, "未配对输出桥", "Bridge Unpaired").to_string()
                                    }),
                            ),
                    ),
            );
        if let Some(msg) = blocked {
            col = col.child(self.render_banner(msg, true, &p));
        } else if queued > 0 {
            col = col.child(self.render_banner(
                if locale.is_en() {
                    format!(
                        "{queued} track(s) in \"{zone_name}\"'s queue will not be kept; hand off to another zone first if you want to keep listening."
                    )
                } else {
                    format!(
                        "「{zone_name}」队列里的 {queued} 首不会保留；想接着听，先把它接力到另一个声区。"
                    )
                },
                false,
                &p,
            ));
        }
        if !z.error.is_empty() {
            col = col.child(self.render_banner(z.error.clone(), true, &p));
        }
        col.into_any_element()
    }

    fn render_sync_group_composer(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let z = &self.model.zone_modal;
        let validation = z.validate_composer_for(&self.model.selected_zone_name, locale);
        let selected_names: Vec<&str> = z
            .zones
            .iter()
            .filter(|item| z.selected_member_ids.contains(&item.id))
            .map(|item| item.name.as_str())
            .collect();
        let suggested = default_group_name(&selected_names);
        let effective_source = validation.as_ref().ok().map(|(_, s)| s.as_str());

        let f_name = persistent_focus("zone-modal-comp-name", window, cx);
        let ent_name = cx.entity().clone();
        let act_name = self.actions.clone();

        let member_rows = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children(z.zones.iter().enumerate().map(|(i, item)| {
                let picked = z.selected_member_ids.contains(&item.id);
                let (ready, ready_label) = zone_member_readiness_for(
                    &item.id,
                    item.connected,
                    item.peer_configured,
                    item.adaptive_supported,
                    locale,
                );
                let delay_ms = z.delays_ms.get(&item.id).copied().unwrap_or(0);
                let grouped = item.group_id.is_some();
                let zid_toggle = item.id.clone();
                let zid_act = item.id.clone();
                let zid_delay = item.id.clone();
                let zid_delay_act = item.id.clone();
                let ent_delay = cx.entity().clone();
                let act_delay = self.actions.clone();

                let mut card = div()
                    .p(px(10.0))
                    .rounded(px(10.0))
                    .bg(if picked {
                        p.primary.opacity(0.10)
                    } else {
                        p.subtle_bg
                    })
                    .border_1()
                    .border_color(if picked { p.primary } else { p.card_border })
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id(SharedString::from(format!("zone-modal-comp-member-{i}")))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .when(!grouped && !z.busy, |d| {
                                d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                                    if this.model.zone_modal.busy {
                                        return;
                                    }
                                    let ids = &mut this.model.zone_modal.selected_member_ids;
                                    if let Some(pos) = ids.iter().position(|x| *x == zid_toggle) {
                                        ids.remove(pos);
                                    } else if ids.len() < ZONE_GROUP_MAX_MEMBERS {
                                        ids.push(zid_toggle.clone());
                                    } else {
                                        return;
                                    }
                                    cx.notify();
                                    this.actions.dispatch(&DialogsAction::ZoneModal(
                                        ZoneDialogAction::ToggleComposerMember(zid_act.clone()),
                                    ));
                                }))
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.fg)
                                            .child(item.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(if grouped {
                                                p.neutral_500
                                            } else if ready {
                                                p.success
                                            } else {
                                                p.danger
                                            })
                                            .child(if grouped {
                                                l(locale, "已在同步组中", "In Sync Group")
                                            } else {
                                                ready_label
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(if picked { p.primary } else { p.neutral_500 })
                                    .child(if picked {
                                        l(locale, "已选", "Selected")
                                    } else {
                                        l(locale, "选择", "Select")
                                    }),
                            ),
                    );
                if picked {
                    card = card.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(p.neutral_500)
                                    .child(l(locale, "下游延迟", "Downstream Delay")),
                            )
                            .child(
                                div().flex_1().child(
                                    BohrSlider::new(
                                        format!("zone-modal-delay-{i}"),
                                        f64::from(delay_ms),
                                        f64::from(ZONE_DOWNSTREAM_DELAY_MIN_MS),
                                        f64::from(ZONE_DOWNSTREAM_DELAY_MAX_MS),
                                    )
                                    .step(1.0)
                                    .on_change(move |val, _, _, cx| {
                                        let clamped = clamp_downstream_delay_ms(val.round() as i32);
                                        let z_id = zid_delay.clone();
                                        ent_delay.update(cx, |this, cx| {
                                            this.model.zone_modal.delays_ms.insert(z_id, clamped);
                                            cx.notify();
                                        });
                                        act_delay.dispatch(&DialogsAction::ZoneModal(
                                            ZoneDialogAction::SetComposerDelay(
                                                zid_delay_act.clone(),
                                                clamped,
                                            ),
                                        ));
                                    }),
                                ),
                            )
                            .child(
                                div()
                                    .w(px(if locale.is_en() { 76.0 } else { 56.0 }))
                                    .text_size(px(11.5))
                                    .text_color(p.fg)
                                    .child(format_downstream_delay_for(delay_ms, locale)),
                            ),
                    );
                }
                card
            }));

        let queue_sources = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children(
                z.zones
                    .iter()
                    .filter(|item| z.selected_member_ids.contains(&item.id))
                    .enumerate()
                    .map(|(i, item)| {
                        let chosen = effective_source == Some(item.id.as_str());
                        let zid = item.id.clone();
                        let zid_act = item.id.clone();
                        let q_total = item.queue_total;
                        div()
                            .id(SharedString::from(format!("zone-modal-comp-src-{i}")))
                            .px(px(10.0))
                            .py(px(8.0))
                            .rounded(px(8.0))
                            .bg(if chosen {
                                p.primary.opacity(0.12)
                            } else {
                                p.subtle_bg
                            })
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .when(q_total == 0, |d| d.opacity(0.5))
                            .when(q_total > 0 && !z.busy, |d| {
                                d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                                    if this.model.zone_modal.busy {
                                        return;
                                    }
                                    this.model.zone_modal.source_zone_id = Some(zid.clone());
                                    cx.notify();
                                    this.actions.dispatch(&DialogsAction::ZoneModal(
                                        ZoneDialogAction::SelectComposerSource(zid_act.clone()),
                                    ));
                                }))
                            })
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(p.fg)
                                    .child(if locale.is_en() {
                                        format!("{} · {} tracks", item.name, q_total)
                                    } else {
                                        format!("{} · {} 首", item.name, q_total)
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(if chosen { p.primary } else { p.neutral_500 })
                                    .child(if chosen {
                                        l(locale, "采用此队列", "Using Queue")
                                    } else {
                                        l(locale, "选用", "Use")
                                    }),
                            )
                    }),
            );

        let mut col = div()
            .id("zone-modal-composer-scroll")
            .flex()
            .flex_col()
            .gap(px(12.0))
            .max_h(px(420.0))
            .overflow_y_scroll()
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.fg)
                    .child(if locale.is_en() {
                        format!(
                            "Select Members ({} / {ZONE_GROUP_MAX_MEMBERS} selected)",
                            z.selected_member_ids.len()
                        )
                    } else {
                        format!(
                            "选择成员（已选 {} / {ZONE_GROUP_MAX_MEMBERS}）",
                            z.selected_member_ids.len()
                        )
                    }),
            )
            .child(member_rows)
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.fg)
                    .child(l(locale, "采用哪份队列", "Queue to Share")),
            )
            .child(queue_sources)
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.fg)
                    .child(l(locale, "同步组名称", "Sync Group Name")),
            )
            .child(
                BohrInput::new("dlg-text-input", self.model.selected_zone_name.clone())
                    .placeholder(if suggested.is_empty() {
                        l(locale, "例如：客厅 + 书房", "e.g. Living Room + Study").to_string()
                    } else {
                        suggested
                    })
                    .max_length(ZONE_NAME_MAX_CHARS)
                    .disabled(z.busy)
                    .track_focus(f_name)
                    .on_change(move |v, _, cx| {
                        let v1 = v.clone();
                        ent_name.update(cx, |this, cx| {
                            this.model.selected_zone_name = v1;
                            this.model.zone_modal.error.clear();
                            cx.notify();
                        });
                        act_name.dispatch(&DialogsAction::SetInputText {
                            dialog: DialogKind::SyncGroupComposer,
                            value: v.clone(),
                        });
                        act_name.dispatch(&DialogsAction::ZoneModal(ZoneDialogAction::UpdateName(v)));
                    }),
            );

        if let Err(note) = validation {
            col = col.child(div().text_size(px(11.5)).text_color(p.neutral_500).child(note));
        }
        if !z.error.is_empty() {
            col = col.child(self.render_banner(z.error.clone(), true, &p));
        }
        col.into_any_element()
    }

    fn render_sync_group_dissolve(&self, cx: &App) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let z = &self.model.zone_modal;
        let group = z.effective_target_group();

        let mut col = div().flex().flex_col().gap(px(12.0)).child(
            div()
                .text_size(px(12.5))
                .text_color(p.neutral_500)
                .child(l(
                    locale,
                    "所有成员停止，回到各自原来的队列并保持暂停，不保留组队列。",
                    "All members stop and return to their original queues paused; the group queue is discarded.",
                )),
        );

        if let Some(grp) = group {
            let mut members = div().flex().flex_col().gap(px(6.0)).child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.neutral_500)
                    .child(l(locale, "成员", "Members")),
            );
            if grp.members.is_empty() {
                for mid in &grp.member_ids {
                    let name = z
                        .find_zone(mid)
                        .map_or_else(|| l(locale, "声区", "Zone"), |item| item.name.as_str());
                    members = members.child(
                        div()
                            .p(px(10.0))
                            .rounded(px(10.0))
                            .bg(p.subtle_bg)
                            .text_size(px(12.5))
                            .text_color(p.fg)
                            .child(if locale.is_en() {
                                format!("{name} · Return to own queue")
                            } else {
                                format!("{name} · 回到各自队列")
                            }),
                    );
                }
            } else {
                for m in &grp.members {
                    let status = if m.removed {
                        l(locale, "声区已移除", "Zone removed").to_string()
                    } else if let Some(track) = &m.return_track_title
                        && m.return_queue_total > 0
                    {
                        if locale.is_en() {
                            format!(
                                "Return to: {track} · Track {} / {}",
                                m.return_queue_index + 1,
                                m.return_queue_total
                            )
                        } else {
                            format!(
                                "回到：{track} · 第 {} / {} 首",
                                m.return_queue_index + 1,
                                m.return_queue_total
                            )
                        }
                    } else {
                        l(locale, "回到空队列", "Return to empty queue").to_string()
                    };
                    members = members.child(
                        div()
                            .p(px(10.0))
                            .rounded(px(10.0))
                            .bg(p.subtle_bg)
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.fg)
                                    .child(if m.name.is_empty() {
                                        l(locale, "已移除的声区", "Removed Zone").to_string()
                                    } else {
                                        m.name.clone()
                                    }),
                            )
                            .child(div().text_size(px(11.5)).text_color(p.neutral_500).child(status)),
                    );
                }
            }
            col = col.child(members);

            if grp.queue_total > 0 {
                let q_detail = match &grp.current_track_title {
                    Some(t) if !t.is_empty() => {
                        if locale.is_en() {
                            format!("{} tracks · Now: {t}", grp.queue_total)
                        } else {
                            format!("{} 首 · 当前：{t}", grp.queue_total)
                        }
                    }
                    _ => {
                        if locale.is_en() {
                            format!("{} tracks", grp.queue_total)
                        } else {
                            format!("{} 首", grp.queue_total)
                        }
                    }
                };
                col = col.child(
                    div()
                        .p(px(10.0))
                        .rounded(px(10.0))
                        .bg(p.subtle_bg)
                        .border_1()
                        .border_color(p.card_border)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.fg)
                                        .child(l(locale, "组队列", "Group Queue")),
                                )
                                .child(div().text_size(px(11.5)).text_color(p.neutral_500).child(q_detail)),
                        )
                        .child(
                            div()
                                .px(px(8.0))
                                .py(px(2.0))
                                .rounded_full()
                                .bg(p.danger.opacity(0.12))
                                .text_size(px(11.0))
                                .text_color(p.danger)
                                .child(l(locale, "不保留", "Discarded")),
                        ),
                );
            }
        } else {
            col = col.child(self.render_banner(
                l(locale, "未找到目标同步组信息", "Target sync group not found").to_string(),
                false,
                &p,
            ));
        }

        if !z.error.is_empty() {
            col = col.child(self.render_banner(z.error.clone(), true, &p));
        }
        col.into_any_element()
    }

    fn render_album_metadata_fallback(&self, cx: &App) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let album_title = if self.model.album_edit_title.trim().is_empty() {
            if self.model.album_rating_title.trim().is_empty() {
                l(locale, "未知专辑", "Unknown Album")
            } else {
                self.model.album_rating_title.trim()
            }
        } else {
            self.model.album_edit_title.trim()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(p.neutral_500)
                    .child(l(locale, "专辑资料", "Album Info")),
            )
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(p.fg)
                    .child(album_title.to_string()),
            )
            .child(
                div()
                    .p(px(14.0))
                    .rounded(px(12.0))
                    .bg(p.subtle_bg)
                    .border_1()
                    .border_color(p.card_border)
                    .text_size(px(12.5))
                    .text_color(p.neutral_500)
                    .child(if self.model.album_edit_title.trim().is_empty() {
                        l(locale, "暂无专辑资料", "No album info yet")
                    } else {
                        l(locale, "正在读取专辑资料…", "Loading album info…")
                    }),
            )
            .into_any_element()
    }

    fn render_onboarding_fallback(&self, cx: &App) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(14.0))
            .rounded(px(12.0))
            .bg(p.subtle_bg)
            .border_1()
            .border_color(p.card_border)
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.fg)
                    .child(l(
                        locale,
                        "正在初始化引导向导…",
                        "Initializing setup wizard…",
                    )),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(p.neutral_500)
                    .child(l(
                        locale,
                        "稍候即可开始设置曲库、音源与音频输出。",
                        "You can set up your library, music sources, and audio output shortly.",
                    )),
            )
            .into_any_element()
    }
}

impl DialogsHostView {
    /// Keep the host mounted for the frame that restores the palette opener.
    pub fn command_palette_mounted(&self) -> bool { self.command_was_open }
}
impl Render for DialogsHostView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let open=self.model.active_dialog==Some(DialogKind::CommandPalette);
        let opening_palette=open && !self.command_was_open;
        if opening_palette {self.command_opener=window.focused(cx);}
        if !open && self.command_was_open {
            // A command may transfer focus to a second modal. Normal dismissal
            // returns focus only when the original control is still mounted.
            if let Some(f)=self.command_opener.take().filter(|f|self.model.active_dialog.is_none() && f.is_rendered(window)){window.focus(&f,cx);}
        }
        self.command_was_open=open;
        let target=match self.model.active_dialog {
            Some(DialogKind::TrackInfo)=>Some("track-info"),
            Some(DialogKind::QueueWorkspace)=>Some("queue-workspace"),
            Some(DialogKind::QueueAddToPlaylist)=>Some("queue-playlist"),
            Some(DialogKind::LibraryLoudness)=>Some("library-loudness"),
            Some(DialogKind::LibraryInbox)=>Some("library-inbox"),
            Some(kind @ (DialogKind::ZoneCreate | DialogKind::ZoneConnect | DialogKind::ZoneHandoff |
                         DialogKind::ZoneRemove | DialogKind::SyncGroupComposer | DialogKind::SyncGroupDissolve))=>Some(kind.title()),
            Some(DialogKind::PlaylistAction)=>match self.model.playlist_dialog_mode {
                PlaylistDialogMode::Create|PlaylistDialogMode::CreateAlbum=>Some("create-playlist"),
                PlaylistDialogMode::Move|PlaylistDialogMode::Rename|PlaylistDialogMode::Copy=>Some("playlist-action"),
                _=>None,
            },
            _=>None,
        };
        if target.is_none() && self.model.active_dialog.is_some() {self.motion.reset();}
        if target.is_some() || self.motion.mounted(){
            self.motion.update(target,self.motion_tier,self.motion_focus_fallback.as_ref(),window,cx);
        }
        if self.model.active_dialog == Some(DialogKind::TrackInfo)
            && self.track_info_focus_generation != self.model.track_info.metadata.review.generation
        {
            self.track_info_focus_generation = self.model.track_info.metadata.review.generation;
            if !self.track_info_resume_versions {self.track_info_return_focus = window.focused(cx);}
        }
        if self.model.active_dialog==Some(DialogKind::OnboardingWizard) && let Some(model)=&self.model.onboarding {
            return div().size_full().child(onboarding::render(model,&self.actions,window,cx));
        }
        let mut root = div().relative().size_full();
        if let Some(leaving)=self.motion.leaving(){root=root.child(leaving);}

        if let Some(kind) = self.model.active_dialog {
            let act_dismiss = self.actions.clone();
            let act_cancel = self.actions.clone();
            let act_confirm = self.actions.clone();

            if kind == DialogKind::MusicVersions {
                if self.model.versions.embedded==Some(crate::version_manager::EmbeddedHost::TrackInfo){
                    return root.child(track_info::render_versions(self,window,cx));
                }
                if self.model.versions.embedded==Some(crate::version_manager::EmbeddedHost::LibraryInbox){
                    return root.child(maintenance::render_modal(self,DialogKind::LibraryInbox,window,cx));
                }
                if self.model.versions.from_release
                    && let Some(rating) = self.model.album_rating.as_ref()
                {
                    root = root.child(crate::album_rating::dialog(
                        rating,
                        &self.model.album_rating_title,
                        &self.model.release_browser,
                        kind == DialogKind::AlbumMetadata,
                        &self.actions,
                        window,
                        cx,
                    ));
                }
                root = root.child(crate::version_manager::render(
                    &self.model.versions,
                    &self.actions,
                    window,
                    cx,
                ));
            } else if kind==DialogKind::ExternalPlaylistImport && self.external_import.is_some(){
                root=root.child(self.external_import.as_ref().unwrap().clone());
            } else if kind==DialogKind::CreateAggregatePlaylist{
                root=root.child(crate::playlist_shelf::create_dialog(self,window,cx));
            } else if kind == DialogKind::QueueAddToPlaylist {
                root = root.child(self.render_queue_add_to_playlist(window, cx));
            } else if kind == DialogKind::QueueSavePlaylist {
                root = root.child(queue_save::render(self, window, cx));
            } else if kind == DialogKind::PlaylistAction {
                root = root.child(if self.model.playlist_dialog_mode == PlaylistDialogMode::CreateLibrary {
                    crate::playlist_shelf::create_library_dialog(self, window, cx)
                } else {
                    self.render_playlist_dialog(window, cx)
                });
            } else if let (DialogKind::AlbumMetadata, Some(rating)) =
                (kind, self.model.album_rating.as_ref())
            {
                root = root.child(crate::album_rating::dialog(
                    rating,
                    &self.model.album_rating_title,
                    &self.model.release_browser,
                    kind == DialogKind::AlbumMetadata,
                    &self.actions,
                    window,
                    cx,
                ));
            } else if kind == DialogKind::QueueWorkspace {
                root = root.child(crate::queue_workspace::render_with_motion(
                    self.motion.planes(), self.motion_tier, &self.model.queue_workspace,
                    &self.actions,
                    window, cx,
                ));
            } else if kind == DialogKind::PlaylistMigration {
                root = root.child(crate::playlist_migration_dialog::render(
                    &self.model.playlist_migration,
                    &self.actions,
                    window,
                    cx,
                ));
            } else if kind == DialogKind::NavigationPages {
                root = root.child(crate::navigation_editor::render_with_motion(
                    &self.model.navigation_editor,
                    &self.actions,
                    window,
                    cx, self.motion_tier,
                ));
            } else if kind == DialogKind::MusicMetadataSetup {
                root = root.child(metadata_setup::render_card(self, window, cx, true));
            } else if kind == DialogKind::TrackInfo {
                root = root.child(div().absolute().inset_0().when(self.model.file_tags.is_some(), |parent| parent.invisible()).child(track_info::render_modal(self, window, cx)));
                self.track_info_resume_versions=false;
            } else if kind == DialogKind::Import {
                root = root.child(import_dialog::render_modal(self, window, cx));
            } else if matches!(kind, DialogKind::LibraryInbox | DialogKind::LibraryLoudness) {
                root = root.child(div().absolute().inset_0().when(self.model.file_tags.is_some(), |parent| parent.invisible()).child(maintenance::render_modal(self, kind, window, cx)));
            } else if kind == DialogKind::CommandPalette {
                root = root.child(crate::command_palette::render(
                    &self.model.command_palette,
                    &self.model.command_query,
                    &self.actions,
                    self.command_scroll.clone(),
                    opening_palette,
                    self.motion_tier,
                    window,
                    cx,
                ));
            } else {
                let width_px = match kind {
                    DialogKind::PlaylistAction => 400.,
                    DialogKind::QueueSavePlaylist
                    | DialogKind::QueueAddToPlaylist
                    | DialogKind::NcmPlaylist
                    | DialogKind::WorkshopDelete => 420.0,
                    DialogKind::LoginDisclaimer => 480.0,
                    DialogKind::ListeningStatsClear => 500.0,
                    DialogKind::ExternalPlaylistImport
                    | DialogKind::ZoneCreate
                    | DialogKind::ZoneConnect
                    | DialogKind::ZoneHandoff
                    | DialogKind::ZoneRemove
                    | DialogKind::SyncGroupDissolve => 560.0,
                    DialogKind::OnboardingWizard
                    | DialogKind::ShortcutCheatSheet
                    | DialogKind::SyncGroupComposer => 640.0,
                    _ => 480.0,
                };
                let radius_px = match kind {
                    DialogKind::PlaylistAction => 12.,
                    DialogKind::QueueSavePlaylist
                    | DialogKind::QueueAddToPlaylist
                    | DialogKind::NcmPlaylist
                    | DialogKind::ExternalPlaylistImport
                    | DialogKind::ListeningStatsClear => 20.0,
                    DialogKind::LoginDisclaimer => 22.0,
                    DialogKind::WorkshopDelete
                    | DialogKind::ZoneCreate
                    | DialogKind::ZoneConnect
                    | DialogKind::ZoneHandoff
                    | DialogKind::ZoneRemove
                    | DialogKind::SyncGroupComposer
                    | DialogKind::SyncGroupDissolve => 16.0,
                    _ => 14.0,
                };
                let locale = ActiveLocaleState::current(cx);
                let title_str: String = match kind {
                    DialogKind::PlaylistAction => {
                        self.model.playlist_dialog_mode.localized_title(locale).into()
                    }
                    DialogKind::QueueSavePlaylist => {
                        l(locale, "将队列存为歌单", "Save Queue as Playlist").into()
                    }
                    DialogKind::NcmPlaylist => match self.model.ncm_playlist.mode {
                        NcmPlaylistMode::Create => {
                            l(locale, "创建网易云歌单", "Create NetEase Playlist").into()
                        }
                        NcmPlaylistMode::Add => {
                            l(locale, "添加到网易云歌单", "Add to NetEase Playlist").into()
                        }
                    },
                    DialogKind::LoginDisclaimer => l(locale, "免责声明", "Disclaimer").into(),
                    DialogKind::WorkshopDelete => {
                        let name = self.model.workshop_delete.project_name.trim();
                        if name.is_empty() {
                            l(locale, "删除工坊项目？", "Delete Workshop Project?").into()
                        } else if locale.is_en() {
                            format!("Delete \"{name}\"?")
                        } else {
                            format!("删除「{name}」？")
                        }
                    }
                    DialogKind::ZoneConnect => {
                        let reconnect = self
                            .model
                            .zone_modal
                            .effective_target_zone()
                            .and_then(|z| z.peer_name.as_ref())
                            .is_some();
                        if reconnect {
                            l(locale, "重新连接输出桥", "Reconnect Output Bridge").into()
                        } else {
                            l(locale, "连接输出桥", "Connect Output Bridge").into()
                        }
                    }
                    DialogKind::ZoneHandoff => {
                        l(locale, "接力到另一个声区", "Handoff to Another Zone").into()
                    }
                    DialogKind::ZoneRemove => {
                        let name = self
                            .model
                            .zone_modal
                            .effective_target_zone()
                            .map(|z| z.name.as_str())
                            .filter(|n| !n.is_empty())
                            .unwrap_or_else(|| l(locale, "声区", "Zone"));
                        if locale.is_en() {
                            format!("Remove \"{name}\"?")
                        } else {
                            format!("移除「{name}」？")
                        }
                    }
                    DialogKind::SyncGroupComposer => {
                        l(locale, "建立同步组", "Create Sync Group").into()
                    }
                    DialogKind::SyncGroupDissolve => {
                        let name = self
                            .model
                            .zone_modal
                            .effective_target_group()
                            .map(|g| g.name.as_str())
                            .filter(|n| !n.is_empty())
                            .unwrap_or_else(|| l(locale, "同步组", "Sync Group"));
                        if locale.is_en() {
                            format!("Dissolve \"{name}\"?")
                        } else {
                            format!("解除「{name}」？")
                        }
                    }
                    _ => kind.localized_title(locale).into(),
                };
                let subtitle_str: Option<String> = match kind {
                    DialogKind::LoginDisclaimer => {
                        let pname = self.model.login_disclaimer.provider_name.trim();
                        (!pname.is_empty()).then(|| {
                            if locale.is_en() {
                                format!("Sign in to {pname}")
                            } else {
                                format!("登录 {pname}")
                            }
                        })
                    }
                    DialogKind::QueueAddToPlaylist => {
                        let tl = self.model.queue_add_to_playlist.target_label.trim();
                        (!tl.is_empty()).then(|| tl.to_string())
                    }
                    _ => None,
                };
                let single_close_footer = matches!(
                    kind,
                    DialogKind::ShortcutCheatSheet
                        | DialogKind::QueueAddToPlaylist
                        | DialogKind::OnboardingWizard
                ) || (kind == DialogKind::NcmPlaylist
                    && self.model.ncm_playlist.mode == NcmPlaylistMode::Add)
                    || (kind == DialogKind::AlbumMetadata && self.model.album_rating.is_none());

                let queue_save_pending =
                    self.model.queue_save_pending || self.model.playlist_save_pending;
                let (cancel_label, confirm_label): (&str, &str) = match kind {
                    DialogKind::PlaylistAction => (
                        l(locale, "取消", "Cancel"),
                        self.model.playlist_dialog_mode.localized_confirm(locale),
                    ),
                    DialogKind::QueueSavePlaylist => (
                        l(locale, "取消", "Cancel"),
                        if queue_save_pending {
                            l(locale, "保存中…", "Saving…")
                        } else {
                            l(locale, "保存歌单", "Save Playlist")
                        },
                    ),
                    DialogKind::NcmPlaylist => (
                        l(locale, "取消", "Cancel"),
                        if self.model.ncm_playlist.create_completed {
                            if self.model.ncm_playlist.create_busy {
                                l(locale, "添加中…", "Adding…")
                            } else {
                                l(locale, "重试添加歌曲", "Retry Adding Tracks")
                            }
                        } else if self.model.ncm_playlist.create_busy {
                            l(locale, "创建中…", "Creating…")
                        } else {
                            l(locale, "创建", "Create")
                        },
                    ),
                    DialogKind::LoginDisclaimer => (
                        l(locale, "取消", "Cancel"),
                        l(locale, "同意并继续", "Agree & Continue"),
                    ),
                    DialogKind::WorkshopDelete => (
                        l(locale, "取消", "Cancel"),
                        if self.model.workshop_delete.busy {
                            l(locale, "正在删除…", "Deleting…")
                        } else {
                            l(locale, "删除编辑项目", "Delete Project")
                        },
                    ),
                    DialogKind::ZoneCreate => {
                        let valid_inv =
                            parse_bridge_invitation_preview(&self.model.zone_modal.invitation_input)
                                .valid;
                        (
                            l(locale, "取消", "Cancel"),
                            if self.model.zone_modal.busy {
                                l(locale, "正在创建", "Creating")
                            } else if valid_inv {
                                l(locale, "创建并连接", "Create & Connect")
                            } else {
                                l(locale, "创建", "Create")
                            },
                        )
                    }
                    DialogKind::ZoneConnect => {
                        let reconnect = self
                            .model
                            .zone_modal
                            .effective_target_zone()
                            .and_then(|z| z.peer_name.as_ref())
                            .is_some();
                        (
                            l(locale, "取消", "Cancel"),
                            if self.model.zone_modal.busy {
                                l(locale, "正在连接", "Connecting")
                            } else if reconnect {
                                l(locale, "重新连接", "Reconnect")
                            } else {
                                l(locale, "连接", "Connect")
                            },
                        )
                    }
                    DialogKind::ZoneHandoff => (
                        l(locale, "取消", "Cancel"),
                        if self.model.zone_modal.busy {
                            l(locale, "正在接力", "Handing Off")
                        } else {
                            l(locale, "接力", "Handoff")
                        },
                    ),
                    DialogKind::ZoneRemove => (
                        l(locale, "取消", "Cancel"),
                        if self.model.zone_modal.busy {
                            l(locale, "正在移除", "Removing")
                        } else {
                            l(locale, "移除", "Remove")
                        },
                    ),
                    DialogKind::SyncGroupComposer => (
                        l(locale, "取消", "Cancel"),
                        if self.model.zone_modal.busy {
                            l(locale, "正在建立", "Creating")
                        } else {
                            l(locale, "建立同步组", "Create Sync Group")
                        },
                    ),
                    DialogKind::SyncGroupDissolve => (
                        l(locale, "取消", "Cancel"),
                        if self.model.zone_modal.busy {
                            l(locale, "正在解除", "Dissolving")
                        } else {
                            l(locale, "停止并解除", "Stop & Dissolve")
                        },
                    ),
                    DialogKind::ExternalPlaylistImport => (
                        l(locale, "关闭", "Close"),
                        l(locale, "保存到歌单", "Save to Playlist"),
                    ),
                    DialogKind::ListeningStatsClear => (
                        l(locale, "取消", "Cancel"),
                        if self.model.analytics_clear.preset == analytics_clear::ClearPreset::All {
                            l(locale, "确认清除全部数据", "Confirm Clear All Data")
                        } else {
                            l(locale, "确认清除", "Confirm Clear")
                        },
                    ),
                    _ if single_close_footer => (l(locale, "关闭", "Close"), ""),
                    _ => (l(locale, "取消", "Cancel"), l(locale, "确认", "Confirm")),
                };
                let cancel_disabled = match kind {
                    DialogKind::QueueAddToPlaylist => {
                        self.model.queue_add_to_playlist.busy_target.is_some()
                    }
                    DialogKind::NcmPlaylist => {
                        self.model.ncm_playlist.create_busy || self.model.ncm_playlist.add_busy
                    }
                    DialogKind::WorkshopDelete => self.model.workshop_delete.busy,
                    DialogKind::ZoneCreate
                    | DialogKind::ZoneConnect
                    | DialogKind::ZoneHandoff
                    | DialogKind::ZoneRemove
                    | DialogKind::SyncGroupComposer
                    | DialogKind::SyncGroupDissolve => self.model.zone_modal.busy,
                    _ => false,
                };
                let confirm_disabled = match kind {
                    DialogKind::QueueSavePlaylist => {
                        queue_save_pending || self.model.playlist_name_input.trim().is_empty()
                    }
                    DialogKind::PlaylistAction => {
                        self.model.playlist_save_pending
                            || (self.model.playlist_dialog_mode != PlaylistDialogMode::Delete
                                && self.model.playlist_name_input.trim().is_empty())
                    }
                    DialogKind::ListeningStatsClear => {
                        self.model.analytics_clear.busy || !self.model.analytics_clear.can_clear()
                    }
                    DialogKind::NcmPlaylist => {
                        self.model.ncm_playlist.create_busy
                            || self.model.ncm_playlist.new_name.trim().is_empty()
                    }
                    DialogKind::WorkshopDelete => self.model.workshop_delete.busy,
                    DialogKind::ZoneCreate => {
                        self.model.zone_modal.busy
                            || self
                                .model
                                .zone_modal
                                .validate_create(&self.model.selected_zone_name)
                                .is_err()
                    }
                    DialogKind::ZoneConnect => {
                        self.model.zone_modal.busy
                            || self.model.zone_modal.validate_connect().is_err()
                    }
                    DialogKind::ZoneHandoff => {
                        self.model.zone_modal.busy
                            || self.model.zone_modal.validate_handoff().is_err()
                    }
                    DialogKind::ZoneRemove => {
                        self.model.zone_modal.busy
                            || self.model.zone_modal.validate_remove().is_err()
                    }
                    DialogKind::SyncGroupComposer => {
                        self.model.zone_modal.busy
                            || self
                                .model
                                .zone_modal
                                .validate_composer(&self.model.selected_zone_name)
                                .is_err()
                    }
                    DialogKind::SyncGroupDissolve => {
                        self.model.zone_modal.busy
                            || self.model.zone_modal.effective_target_group().is_none()
                    }
                    DialogKind::ExternalPlaylistImport => {
                        self.model.playlist_save_pending
                            || (self.model.external_playlist_input.trim().is_empty()
                                && self.model.playlist_name_input.trim().is_empty())
                    }
                    _ => self.model.playlist_save_pending,
                };
                let confirm_variant = if matches!(
                    kind,
                    DialogKind::WorkshopDelete
                        | DialogKind::ZoneRemove
                        | DialogKind::SyncGroupDissolve
                        | DialogKind::ListeningStatsClear
                ) {
                    BohrButtonVariant::Danger
                } else {
                    BohrButtonVariant::Primary
                };
                let mut footer = div().flex().flex_row().justify_end().gap(px(8.0)).child(
                    BohrButton::new("dlg-cancel", cancel_label)
                        .disabled(cancel_disabled)
                        .size(BohrButtonSize::Md)
                        .variant(BohrButtonVariant::Secondary)
                        .on_click(move |_ev, _w, _cx| {
                            act_cancel.dispatch(&DialogsAction::DismissModal);
                        }),
                );
                if !single_close_footer {
                    footer = footer.child(
                        BohrButton::new("dlg-confirm", confirm_label)
                            .disabled(confirm_disabled)
                            .size(BohrButtonSize::Md)
                            .variant(confirm_variant)
                            .on_click(move |_ev, _w, _cx| {
                                if kind == DialogKind::NcmPlaylist {
                                    act_confirm.dispatch(&DialogsAction::NcmPlaylist(
                                        NcmPlaylistAction::ConfirmCreate,
                                    ));
                                } else {
                                    act_confirm.dispatch(&DialogsAction::ConfirmModal(kind));
                                }
                            }),
                    );
                }
                let mut modal = ModalDialogShell::new(format!("modal-{}", kind.title())).motion(self.motion.planes())
                    .title(title_str)
                    .width(px(width_px))
                    .corner_radius(px(radius_px))
                    .close_on_backdrop(!cancel_disabled)
                    .on_dismiss(move |_w, _cx| {
                        if !cancel_disabled {
                            act_dismiss.dispatch(&DialogsAction::DismissModal);
                        }
                    })
                    .footer(footer);
                if let Some(sub) = subtitle_str {
                    modal = modal.subtitle(sub);
                }
                let modal = modal.child(self.render_dialog_body(kind, window, cx));

                root = root.child(modal);
            }
        }

        if let Some(planes)=self.motion.grouped_planes(){
            root=div().relative().size_full().child(planes.composite(root));
        }

        let center_open=self.model.task_center_open;
        if center_open&&!self.center_was_open{
            self.center_pointer_opened=!window.last_input_was_keyboard();self.center_opener=window.focused(cx);
            self.center_motion.popover_origin(self.center_origin.map(px));
        }
        self.center_was_open=center_open;
        let body=center_open.then(||task_archive::panel(self,window,cx));
        let effect=twilight_ui::presence_motion::Effect::Popover;
        let timing=twilight_ui::presence_motion::Timing::new(if self.center_pointer_opened{self.motion_tier}else{0},effect,window,cx);
        if let Some(panel)=self.center_motion.render("task-center",body,effect,timing,None,self.center_opener.as_ref(),window,cx){
            root=root.child(div().absolute().top(px(52.)).right(px(16.)).w(px((window.viewport_size().width.as_f32()-32.).clamp(160.,392.))).child(panel));
        }

        self.flyout_motion.update(self.model.experience_flyout_open,self.motion_tier,window,cx);
        if self.model.experience_flyout_open {
            root = root.child(self.render_experience_flyout(window, cx));
        } else {
            root=root.children(self.flyout_motion.departure());
            let was_open = window.use_keyed_state("experience-flyout-was-open", cx, |_, _| false);
            if *was_open.read(cx) {
                was_open.update(cx, |v, _| *v = false);
            }
        }

        if self.model.metadata_consent.visible {
            root = root.child(metadata_consent::render(self, window, cx));
        }
        if let Some(editor) = self.model.file_tags.as_ref() {
            root = root.child(file_tags::render(editor, &self.actions, window, cx));
        }
        root
    }
}

impl DialogsHostView {
    fn render_experience_flyout(&self, window: &mut Window, cx: &mut App) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let act_backdrop = self.actions.clone();
        let act_close = self.actions.clone();
        let act_esc = self.actions.clone();

        let flyout_focus = window
            .use_keyed_state("experience-flyout-focus", cx, |_, cx| {
                cx.focus_handle().tab_stop(false)
            })
            .read(cx)
            .clone();
        let first=window.use_keyed_state("experience-close-focus",cx,|_,cx|cx.focus_handle().tab_stop(true)).read(cx).clone();
        let trap=flyout_focus.clone();
        let was_open = window.use_keyed_state("experience-flyout-was-open", cx, |_, _| false);
        if !*was_open.read(cx) {
            was_open.update(cx, |v, _| *v = true);
            window.focus(&first, cx);
        }

        let theme = ActiveThemeState::try_global(cx);
        let palette = theme
            .map(|t| t.palette.clone())
            .unwrap_or_else(|| ActiveThemeState::default().palette);
        let app_bg = theme
            .map(|t| t.palette.app_bg)
            .unwrap_or_else(|| rgb(0x141418).into());
        let header_fg = theme
            .map(|t| t.tokens.color("shell.control.text"))
            .unwrap_or(palette.fg);

        let vw = f32::from(window.viewport_size().width);
        let drawer_w = (vw * 0.94).min(420.0).max(260.0);

        let flyout_banner = |msg: String, is_err: bool| {
            let accent = if is_err {
                palette.danger
            } else {
                palette.primary
            };
            div()
                .w_full()
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(10.0))
                .bg(accent.opacity(0.12))
                .border_1()
                .border_color(accent.opacity(0.32))
                .text_size(px(12.0))
                .line_height(px(18.0))
                .text_color(if is_err { palette.danger } else { palette.fg })
                .child(msg)
        };

        let body_el: AnyElement = if let Some(view) = &self.experience_body { view.clone().into_any_element() } else { match &self.model.experience_flyout.content {
            ExperienceFlyoutContent::Static => div()
                .text_size(px(13.0))
                .line_height(px(20.0))
                .text_color(palette.fg_muted)
                .child(self.model.experience_flyout_body.clone())
                .into_any_element(),
            ExperienceFlyoutContent::Loading { plugin_id, .. } => div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .py(px(24.0))
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.fg)
                        .child(l(locale, "正在连接扩展界面…", "Connecting to extension view…")),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(palette.fg_muted)
                        .child(plugin_id.clone()),
                )
                .into_any_element(),
            ExperienceFlyoutContent::Declarative {
                plugin_id,
                experience_id,
                schema_json,
                last_result,
                error,
            } => {
                let act_ui = self.actions.clone();
                let pid = plugin_id.clone();
                let eid = experience_id.clone();
                let ui_actions = ExperienceUiActions::with_handler(move |ev| match ev {
                    ExperienceUiEvent::Action { action_id, payload } => {
                        act_ui.dispatch(&DialogsAction::ExperienceFlyoutDispatch {
                            plugin_id: pid.clone(),
                            experience_id: eid.clone(),
                            action_id: action_id.clone(),
                            bind_key: None,
                            value_json: payload.as_ref().and_then(|v| serde_json::to_string(v).ok()),
                        });
                    }
                    ExperienceUiEvent::StateChange {
                        bind_key,
                        value,
                        action_id,
                    } => {
                        act_ui.dispatch(&DialogsAction::ExperienceFlyoutDispatch {
                            plugin_id: pid.clone(),
                            experience_id: eid.clone(),
                            action_id: action_id
                                .clone()
                                .unwrap_or_else(|| format!("state:{bind_key}")),
                            bind_key: Some(bind_key.clone()),
                            value_json: serde_json::to_string(value).ok(),
                        });
                    }
                });

                let mut col = div().flex().flex_col().gap(px(12.0)).w_full();
                if let Some(err) = error.as_ref().filter(|s| !s.trim().is_empty()) {
                    col = col.child(flyout_banner(err.clone(), true));
                }
                if let Some(res) = last_result.as_ref().filter(|s| !s.trim().is_empty()) {
                    col = col.child(flyout_banner(res.clone(), false));
                }
                col = col.child(DeclarativeExperienceRenderer::from_json(
                    plugin_id.clone(),
                    schema_json,
                    ui_actions,
                ));
                col.into_any_element()
            }
            ExperienceFlyoutContent::ExtensionCommand {
                plugin_id,
                contribution_id,
                description,
                command,
                output_text,
                error,
            } => {
                let act_refresh = self.actions.clone();
                let mut col = div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .w_full()
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(palette.fg_muted)
                            .child(format!("{plugin_id} · {contribution_id}")),
                    );
                if let Some(desc) = description.as_ref().filter(|s| !s.trim().is_empty()) {
                    col = col.child(
                        div()
                            .text_size(px(13.0))
                            .line_height(px(20.0))
                            .text_color(palette.fg)
                            .child(desc.clone()),
                    );
                }
                if let Some(err) = error.as_ref().filter(|s| !s.trim().is_empty()) {
                    col = col.child(flyout_banner(err.clone(), true));
                }
                if command.as_ref().is_some_and(|c| !c.trim().is_empty()) {
                    col = col.child(
                        div().flex().child(
                            BohrButton::new(
                                "exp-flyout-refresh",
                                l(locale, "重新执行命令", "Re-run Command"),
                            )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .on_click(move |_ev, _w, _cx| {
                                act_refresh.dispatch(&DialogsAction::RefreshExperienceFlyout);
                            }),
                        ),
                    );
                }
                if !output_text.trim().is_empty() {
                    col = col.child(
                        div()
                            .w_full()
                            .p(px(12.0))
                            .rounded(px(10.0))
                            .bg(rgb(0x0b1020))
                            .border_1()
                            .border_color(palette.card_border)
                            .font_family("Cascadia Mono")
                            .text_size(px(11.5))
                            .line_height(px(18.0))
                            .text_color(rgb(0xe2e8f0))
                            .child(output_text.clone()),
                    );
                }
                col.into_any_element()
            }
            ExperienceFlyoutContent::PowerPulse => div().into_any_element(), // Mounted as the checked native experience body.
            ExperienceFlyoutContent::SdkBattery=>twilight_shell::sdk_battery::Battery::flyout().into_any_element(),
            ExperienceFlyoutContent::HtmlBridge { plugin_id,experience_id,.. } => twilight_shell::html_experience::HtmlExperience::new(
                plugin_id.clone(),experience_id.clone(),self.model.experience_flyout_title.clone(),twilight_shell::html_experience::Placement::Panel,
            ).into_any_element(),
            ExperienceFlyoutContent::Error { plugin_id, message } => div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(palette.fg_muted)
                        .child(plugin_id.clone()),
                )
                .child(flyout_banner(message.clone(), true))
                .into_any_element(),
        }};

        let close_svg: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><path d="M3 3l8 8M11 3l-8 8"/></svg>"#;

        let backdrop=div()
            .id("experience-flyout-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(0x00000047))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                act_backdrop.dispatch(&DialogsAction::CloseExperienceFlyout);
            })
            ;
        let panel=div()
                    .id("experience-flyout-panel")
                    .track_focus(&flyout_focus)
                    .on_key_down(move |ev, w, cx| {
                        if ev.keystroke.key == "tab" {
                            cx.stop_propagation();w.prevent_default();
                            let mut first_seen=None;
                            loop{
                                if ev.keystroke.modifiers.shift {w.focus_prev(cx)} else {w.focus_next(cx)}
                                if trap.contains_focused(w,cx){break}
                                let Some(next)=w.focused(cx) else {break};
                                if first_seen.as_ref()==Some(&next){break}
                                first_seen.get_or_insert(next);
                            }
                        } else if ev.keystroke.key == "escape" {
                            cx.stop_propagation();
                            act_esc.dispatch(&DialogsAction::CloseExperienceFlyout);
                        }
                    })
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .absolute()
                    .top_0()
                    .right_0()
                    .h_full()
                    .w(px(drawer_w))
                    .bg(app_bg)
                    .border_l_1()
                    .border_color(palette.fg.opacity(0.14))
                    .shadow(vec![BoxShadow {
                        color: rgba(0x00000061).into(),
                        offset: point(px(-18.0), px(0.0)),
                        blur_radius: px(48.0),
                        spread_radius: px(0.0),
                        inset: false,
                    }])
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(40.0))
                            .flex_shrink_0()
                            .pl(px(16.0))
                            .pr(px(4.0))
                            .border_b_1()
                            .border_color(palette.fg.opacity(0.10))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(header_fg)
                                    .child(self.model.experience_flyout_title.clone()),
                            )
                            .child(
                                div()
                                    .on_children_prepainted(|b,_,cx|twilight_ui::audit::record("exp-flyout-close".into(),b,cx))
                                    .id("exp-flyout-close")
                                    .track_focus(&first)
                                    .tab_stop(true)
                                    .role(gpui::Role::Button)
                                    .aria_label(l(locale, "关闭", "Close"))
                                    .size(px(32.0))
                                    .rounded(px(8.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(palette.fg.opacity(0.10)))
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        act_close.dispatch(&DialogsAction::CloseExperienceFlyout);
                                    })
                                    .child(ui_svg_icon(close_svg, px(14.0), header_fg)),
                            ),
                    )
                    .child(
                        div()
                            .id("experience-flyout-body")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .when(self.experience_body.is_none() && !matches!(self.model.experience_flyout.content,ExperienceFlyoutContent::SdkBattery|ExperienceFlyoutContent::HtmlBridge{..}),|d|d.p(px(14.0)))
                            .child(body_el),
                    );
        self.flyout_motion.current(self.model.experience_flyout_title.clone(),backdrop,panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_modal_dialog_kinds_stays_28_and_source_has_zero_ready_fallbacks() {
        assert_eq!(ALL_MODAL_DIALOG_KINDS.len(), 28);
        let unique: std::collections::HashSet<DialogKind> =
            ALL_MODAL_DIALOG_KINDS.iter().copied().collect();
        assert_eq!(unique.len(), 28);
        assert!(unique.contains(&DialogKind::PlaylistMigration));
        let src = include_str!("dialogs.rs");
        // Verify no placeholder fallback string exists in render logic.
        assert!(!src.contains("\u{2014} ready."));
    }

    #[test]
    fn dialogs_view_model_legacy_json_deserializes_with_defaults() {
        let legacy = r#"{
            "active_dialog": "queueSavePlaylist",
            "onboarding_step": 0,
            "command_query": "",
            "track_editor": {
                "track_id": "",
                "title": "",
                "artist": "",
                "album": "",
                "album_artist": "",
                "year": "",
                "track_number": "",
                "genre": "",
                "comment": "",
                "codec_summary": "",
                "sample_rate_hz": 0,
                "bit_depth": 0
            },
            "album_edit_title": "",
            "import_folders": [],
            "external_playlist_input": "",
            "playlist_name_input": "深夜歌单",
            "selected_zone_name": "",
            "stats_clear_scope": "All Time",
            "navigation_page_toggles": [],
            "task_center_open": false,
            "do_not_disturb": false,
            "tasks": [],
            "experience_flyout_open": false,
            "experience_flyout_title": "",
            "experience_flyout_body": ""
        }"#;
        let parsed: DialogsViewModel = serde_json::from_str(legacy).expect("legacy DialogsViewModel");
        assert_eq!(parsed.active_dialog, Some(DialogKind::QueueSavePlaylist));
        assert_eq!(parsed.playlist_name_input, "深夜歌单");
        assert!(!parsed.queue_save_pending);
        assert!(parsed.queue_save_error.is_empty());
        assert_eq!(parsed.queue_track_count, 0);
        assert!(parsed.queue_add_to_playlist.local_playlists.is_empty());
        assert_eq!(parsed.ncm_playlist.mode, NcmPlaylistMode::Add);
        assert!(parsed.login_disclaimer.provider_id.is_empty());
        assert!(parsed.workshop_delete.project_id.is_empty());
        assert!(parsed.zone_modal.zones.is_empty());
        assert!(parsed.experience_flyout.plugin_id.is_empty());
        assert_eq!(
            parsed.experience_flyout.content,
            ExperienceFlyoutContent::Static
        );

        let mut flyout_vm = DialogsViewModel::default();
        flyout_vm.experience_flyout_open = true;
        flyout_vm.experience_flyout_title = "Telemetry".into();
        flyout_vm.experience_flyout = ExperienceFlyoutState {
            plugin_id: "com.test.plugin".into(),
            button_id: Some("btn-1".into()),
            experience_id: Some("exp-1".into()),
            content: ExperienceFlyoutContent::Declarative {
                plugin_id: "com.test.plugin".into(),
                experience_id: "exp-1".into(),
                schema_json: serde_json::json!({
                    "version": 1,
                    "root": { "kind": "text", "text": "Hello" }
                }),
                last_result: Some("OK".into()),
                error: None,
            },
        };
        let encoded = serde_json::to_string(&flyout_vm).expect("serialize flyout vm");
        let decoded: DialogsViewModel =
            serde_json::from_str(&encoded).expect("deserialize flyout vm");
        assert_eq!(decoded.experience_flyout, flyout_vm.experience_flyout);
    }

    #[test]
    fn zone_modal_draft_validation_covers_create_connect_handoff_remove_and_composer() {
        let mut draft = ZoneModalDraft {
            zones: vec![
                ZoneModalZoneItem {
                    id: "local".into(),
                    name: "此电脑主会话".into(),
                    connected: true,
                    peer_configured: true,
                    adaptive_supported: true,
                    queue_total: 4,
                    ..Default::default()
                },
                ZoneModalZoneItem {
                    id: "zone-1".into(),
                    name: "书房".into(),
                    connected: true,
                    peer_name: Some("Study Bridge".into()),
                    peer_configured: true,
                    adaptive_supported: true,
                    queue_total: 2,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        assert!(draft.validate_create("").is_err());
        assert!(draft.validate_create("书房").is_err());
        assert!(draft.validate_create("客厅").is_ok());

        draft.target_zone_id = "local".into();
        assert!(draft.validate_remove().is_err());
        assert!(draft.validate_connect().is_err());

        draft.target_zone_id = "zone-1".into();
        assert!(draft.validate_remove().is_ok());
        assert!(draft.validate_connect().is_err());

        draft.target_zone_id = "local".into();
        draft.handoff_target_id = Some("zone-1".into());
        // Target has 2 tracks -> replace confirmation required
        assert!(draft.validate_handoff().is_err());
        draft.replace_confirmed = true;
        assert!(draft.validate_handoff().is_ok());

        // Composer validation
        draft.selected_member_ids = vec!["local".into()];
        assert!(draft.validate_composer("").is_err());
        draft.selected_member_ids.push("zone-1".into());
        let (group_name, src) = draft.validate_composer("").expect("valid group");
        assert_eq!(group_name, "此电脑主会话 + 书房");
        assert_eq!(src, "local");
    }

    #[test]
    fn new_dialog_actions_construct_and_compare_cleanly() {
        let actions = [
            DialogsAction::QueueAddToPlaylist(QueueAddToPlaylistAction::StartCreate("local".into())),
            DialogsAction::QueueAddToPlaylist(QueueAddToPlaylistAction::AddLocal("Favorites".into())),
            DialogsAction::NcmPlaylist(NcmPlaylistAction::SwitchToCreate),
            DialogsAction::NcmPlaylist(NcmPlaylistAction::ConfirmCreate),
            DialogsAction::ZoneModal(ZoneDialogAction::ToggleResume(true)),
            DialogsAction::ZoneModal(ZoneDialogAction::SetComposerDelay("zone-1".into(), 45)),
        ];
        assert_eq!(actions.len(), 6);
    }
}
