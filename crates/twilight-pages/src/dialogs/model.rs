use super::*;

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

/// Complete view model feeding all modals and flyouts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DialogsViewModel {
    pub active_dialog: Option<DialogKind>,
    #[serde(default)]
    pub queue_workspace: crate::queue_workspace::QueueWorkspaceModel,
    pub onboarding_step: usize,
    #[serde(default)]
    pub onboarding: Option<onboarding::Model>,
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
    pub playlist_move_target: String,
    #[serde(default)]
    pub playlist_move_choices: Vec<(String, String)>,
    #[serde(default)]
    pub playlist_member_count: usize,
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
            onboarding: None,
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
            playlist_move_target: String::new(),
            playlist_move_choices: Vec::new(),
            playlist_member_count: 0,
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
    Onboarding(u64, onboarding::Action),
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
