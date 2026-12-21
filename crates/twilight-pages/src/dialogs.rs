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
    CommandPaletteAction, CommandPaletteContext, CommandPaletteRegistry, NavigationPageDefinition,
    filter_command_palette_actions,
};
use twilight_shell::hub_pages::zone_dialogs::{
    ZONE_DOWNSTREAM_DELAY_MAX_MS, ZONE_DOWNSTREAM_DELAY_MIN_MS, ZONE_GROUP_MAX_MEMBERS,
    ZONE_GROUP_MIN_MEMBERS, ZONE_MAX_LIMIT, ZONE_NAME_MAX_CHARS, clamp_downstream_delay_ms,
    default_group_name, format_downstream_delay_for, handoff_needs_replace,
    handoff_resume_issue_for, handoff_source_issue_for, handoff_target_issue_for,
    invalid_bridge_invitation_msg, parse_bridge_invitation_preview,
    parse_bridge_invitation_preview_for, validate_zone_name_for, zone_connect_blocked_reason_for,
    zone_create_blocked_reason_for, zone_name_suggestions_for, zone_remove_blocked_reason_for,
};
use twilight_shell::hub_pages::{
    DeclarativeExperienceRenderer, ExperienceUiActions, ExperienceUiEvent,
};
use twilight_theme::ThemeIconSlot;
use twilight_ui::{
    ActiveLocaleState, ActiveThemeState, BohrButton, BohrButtonSize, BohrButtonVariant, BohrInput,
    BohrPalette, BohrSlider, BohrSwitch, ModalDialogShell, ThemeIcon, UiLocale, l, ui_svg_icon,
    ui_svgs,
};

mod experience_flyout;
mod external_import;
mod host;
mod modal_shell;
mod model;
mod ncm_playlist;
mod notices;
mod playlist_action;
mod playlist_models;
mod sync_groups;
mod zone_draft;
mod zone_handoff;
mod zone_setup;

#[cfg(test)]
mod tests;

pub use experience_flyout::{ExperienceFlyoutContent, ExperienceFlyoutState};
pub use model::{
    DialogsAction, DialogsActions, DialogsViewModel, LoginDisclaimerModel, NoticeTaskItem,
    TrackTagEditorModel, WorkshopDeleteModel,
};
pub use playlist_models::{
    NcmOwnedPlaylistItem, NcmPlaylistAction, NcmPlaylistDialogModel, NcmPlaylistMode,
    PlaylistDialogMode, QueueAddToPlaylistAction, QueueAddToPlaylistModel,
    QueueAddToPlaylistProviderView, QueueLocalPlaylistRow, QueueProviderPlaylistRow,
};
pub(crate) use zone_draft::zone_member_readiness_for;
pub use zone_draft::{
    ZoneDialogAction, ZoneModalDraft, ZoneModalGroupItem, ZoneModalGroupMemberSummary,
    ZoneModalZoneItem,
};

pub mod analytics_clear;
pub mod file_tags;
pub mod import_dialog;
pub mod inbox_files;
pub mod maintenance;
#[path = "metadata_consent.rs"]
pub mod metadata_consent;
pub mod metadata_setup;
#[path = "onboarding/mod.rs"]
pub mod onboarding;
mod queue_playlist;
mod queue_save;
#[path = "task_archive.rs"]
pub mod task_archive;
pub mod track_info;

mod task_center_motion;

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
            Self::LibraryLoudness => l(
                locale,
                "ReplayGain 响度分析",
                "ReplayGain Loudness Analysis",
            ),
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
            Self::SyncGroupComposer => {
                l(locale, "建立多房间同步组", "Create Multi-Room Sync Group")
            }
            Self::SyncGroupDissolve => l(locale, "解散同步组", "Dissolve Sync Group"),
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

pub(crate) fn persistent_focus(
    key: &'static str,
    win: &mut Window,
    ctx: &mut Context<DialogsHostView>,
) -> FocusHandle {
    win.use_keyed_state(key, ctx, |_, app| app.focus_handle())
        .read(ctx)
        .clone()
}

/// Hosts any open modal (`DialogKind`), `TaskCenter`, or `ExperienceFlyout`.
pub struct DialogsHostView {
    /// A GPUI renderer selected by the manifest’s explicit panel contract.
    pub experience_body: Option<gpui::AnyView>,
    pub center_motion: twilight_ui::presence_motion::Presence,
    pub center_origin: Option<f32>,
    center_opener: Option<FocusHandle>,
    center_pointer_opened: bool,
    center_was_open: bool,
    pub motion: twilight_ui::dialog_motion::DialogTransition,
    pub flyout_motion: twilight_shell::drawer_motion::ExperienceFlyoutMotion,
    pub motion_tier: u32,
    pub motion_focus_fallback: Option<FocusHandle>,
    pub track_exploration: Option<gpui::Entity<crate::local_pages::people_search::Panel>>,
    pub queue_playlist_return_focus: Option<FocusHandle>,
    pub track_info_return_focus: Option<FocusHandle>,
    track_info_focus_generation: u64,
    pub track_info_resume_versions: bool,
    pub genre_workspace: Option<gpui::Entity<crate::genre_workspace::Workspace>>,
    pub external_import: Option<gpui::AnyView>,
    pub library_health: Option<gpui::Entity<crate::library_health::Panel>>,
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
            experience_body: None,
            flyout_motion: Default::default(),
            center_motion: twilight_ui::presence_motion::Presence::closed(),
            center_origin: None,
            center_opener: None,
            center_pointer_opened: true,
            center_was_open: false,
            motion: Default::default(),
            motion_tier: 280,
            motion_focus_fallback: None,
            queue_playlist_return_focus: None,
            track_info_return_focus: None,
            track_info_focus_generation: 0,
            track_info_resume_versions: false,
            track_exploration: None,
            genre_workspace: None,
            external_import: None,
            library_health: None,
            command_scroll: gpui::UniformListScrollHandle::new(),
            command_was_open: false,
            command_opener: None,
            model,
            actions,
            palette_pages,
            palette_context,
        }
    }

    pub fn native_dialog_above_notices(&self) -> bool {
        match self.model.active_dialog {
            Some(
                DialogKind::TrackInfo
                | DialogKind::QueueWorkspace
                | DialogKind::LibraryLoudness
                | DialogKind::ZoneCreate
                | DialogKind::ZoneConnect
                | DialogKind::ZoneHandoff
                | DialogKind::ZoneRemove
                | DialogKind::SyncGroupComposer
                | DialogKind::SyncGroupDissolve,
            ) => true,
            Some(DialogKind::PlaylistAction) => matches!(
                self.model.playlist_dialog_mode,
                PlaylistDialogMode::Move | PlaylistDialogMode::Copy | PlaylistDialogMode::Rename
            ),
            None => self.motion.holds_native_top_layer(),
            _ => false,
        }
    }

    /// Keep the host mounted for the frame that restores the palette opener.
    pub fn command_palette_mounted(&self) -> bool {
        self.command_was_open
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
}
