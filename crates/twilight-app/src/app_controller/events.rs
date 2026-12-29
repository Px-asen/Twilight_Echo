use super::*;

#[derive(Debug, Clone)]
pub enum AppEvent {
    HomeSignalRead(Result<serde_json::Value, String>),
    CoverColorReady(String, Option<u32>),
    PlayingLyricsReady(
        u64,
        String,
        usize,
        Result<Box<twilight_core::ResolvedTrackLyricsSession>, String>,
    ),
    PlayingLyricsLoading(u64, String, usize),
    LyricEditor(crate::lyric_editor::Signal),
    LyricDeck(crate::lyric_deck::Signal),
    ArtistProfile(crate::artist_profile_controller::Signal),
    ProviderLibrary(crate::provider_library::Signal),
    ProviderAccounts(crate::provider_accounts::Signal),
    DiscoveryPage(crate::discovery_pages::Signal),
    CloudLibrary(crate::cloud_library::Signal),
    SavedPlaylistPlaybackFinished(u64, Result<(), String>),
    AggregateLabels(String, std::collections::BTreeMap<String, String>),
    StreamingSearchFinished(u64, Result<crate::search_page::Page, String>),
    LocalSearchPlaybackFinished(u64, Result<(), String>),
    StreamingCommandFinished(u64, bool, Result<String, String>),
    SearchRemovalFinished(u64, search_removal::Outcome),
    StreamingDetailFinished(
        u64,
        Result<
            (
                twilight_core::CollectionDetail,
                Vec<twilight_shell::hub_pages::StreamingTrackItem>,
                crate::search_page::MetadataLinks,
            ),
            String,
        >,
    ),
    PaletteSearchFinished(u64, Result<crate::command_palette::SearchPage, String>),
    PalettePlaylistsFinished(
        u64,
        Result<Vec<twilight_pages::command_palette::Row>, String>,
    ),
    PaletteCommandFinished(u64, Result<(), String>),
    RuntimeError(String),
    ReceiverTransportChanged(Result<(), String>),
    AudioCommandFinished(audio_commands::Receipt),
    RuntimeRecovered,
    ProviderRegistryReady,
    OpenAssociatedFiles(Vec<twilight_win32::window_ops::AssociatedFileEntry>),
    AssociatedAudioEnqueued(Result<(), String>),
    EnsureActiveTool(TitleBarTool),
    ProfileRouteChanged,
    ExternalImport(crate::external_import::Signal),
    RetryRuntime,
    Shell(ShellAction),
    RhineWindow(rhine_window::Command),
    SdkCollection(sdk_collection::Command),
    RhineConsole(rhine_console::Command),
    Local(LocalPagesAction),
    TrackContextReady(
        u64,
        f32,
        f32,
        Result<Arc<crate::library_context::TrackContext>, String>,
    ),
    TrackContextFinished {
        command: String,
        selection_lease: u64,
        result: Result<(), String>,
    },
    PlaylistCreated(u64, Result<String, String>),
    ShelfPinFinished(Result<bool, String>),
    SignalAvailability(Result<bool, String>),
    OutputDeckReady(Box<Result<(twilight_shell::hifi_output::Deck, bool), String>>),
    SignalSwitched(Result<(), String>),
    DspDeckSaved(Result<(), String>),
    PlaylistMutationFinished(
        u64,
        twilight_core::twilight_db::playlist_lifecycle::PlaylistMutation,
        Result<String, String>,
    ),
    PlaylistPlaybackFinished(Result<(), String>),
    AlbumAction(album_actions::AlbumEvent),
    AlbumRating(bool, Box<album_rating_controller::RatingEvent>),
    AlbumPreference(bool, Box<album_rating_controller::PreferenceEvent>),
    AlbumTags(Box<album_rating_controller::TagEvent>),
    Versions(Box<versions_controller::Event>),
    Release(Box<release_controller::Event>),
    Archive(Box<task_archive_controller::Event>),
    ArchiveIdentity(Box<release_controller::Event>),
    QueueUndoFinished {
        queue_id: String,
        revision: u64,
        result: Result<(), String>,
    },
    QueueRowEdited {
        queue_id: String,
        result: Result<(), String>,
    },
    WorkspaceFinished {
        request: u64,
        result: Result<
            (
                twilight_core::twilight_db::queue_workspace::Snapshot,
                Option<twilight_core::playback::WorkspaceRestoreResult>,
                String,
            ),
            String,
        >,
    },
    PlaylistMigrationFinished(Result<(), String>),
    ArtistIdentityLoaded {
        artist_id: String,
        request: u64,
        result: Result<twilight_pages::artist_identity::ArtistIdentityModel, String>,
    },
    NavigationSaved(Result<twilight_core::navigation::NavigationPagePreferences, String>),
    Playing(PlayingMusicAction),
    Dialogs(DialogsAction),
    Streaming(StreamingAction),
    Login(LoginAction),
    RadioPodcast(RadioPodcastAction),
    RadioResult(
        Box<RadioPodcastPageModel>,
        Option<String>,
        Option<network_controller::PodcastNoticeEvent>,
        Option<network_controller::RadioDraft>,
    ),
    RadioDirectory(
        u64,
        Result<Vec<twilight_shell::hub_pages::RadioBrowserResult>, String>,
    ),
    Network(NetworkSourcesAction),
    NetworkResult(Box<network_controller::NetworkResultView>),
    ZoneResult(u64, Box<ZonesPageModel>),
    Zones(ZonesAction),
    Plugin(PluginAction),
    Rhine(RhineLabAction),
    RhineHostUi(rhine_host_services::UiRequest),
    MiniCommand(MiniPlayerCommand),
    MiniPreferencesChanged,
    BarEdited(bool),
    BarDiscard,
    LyricsTransport(DesktopLyricsTransportAction),
    DspSelectTab(AudioWorkspaceTab),
    DspToggleEnabled(bool),
    DspToggleEq(bool),
    DspSetEqMode(EqMode),
    DspSetEqPreamp(f64),
    DspSelectBand(usize),
    DspUpdateEqBand(usize, EqBandModel),
    DspApplyPreset(String),
    DspSelectNode(String),
    DspToggleNode(String, bool),
    DspMoveNode(usize, usize),
    DspAddNode(DspNodeKind),
    DspRemoveNode(String),
    DspSearchOpra(String),
    DspApplyOpra(String),
    DspApply,
    DspRevert,
    DspDropdown(Option<String>),
    DspParams(String, Vec<(String, f64)>),
    AppearanceTab(AppearanceWorkspaceTab),
    AppearanceTone(ThemeTone),
    AppearancePreset(String),
    AppearancePart(AppearancePartId),
    AppearanceDomain(twilight_ui::workspaces::ThemeStudioDomain),
    AppearanceCoverAccent(bool),
    AppearanceCamera(AppearanceCameraPose),
    AppearanceUndo,
    AppearanceRedo,
    AppearanceSave,
    SettingsSection(SettingsSectionKey),
    SettingsTarget(SettingsSectionKey, Option<String>),
    SettingsSearchKey(String),
    SettingsSearchHover(usize),
    SettingsSearch(String),
    GeneralSettings(GeneralSettingsCommand),
    WindowLifecycle(WindowLifecycleCommand),
    SettingsToggleBool(&'static str, bool),
    AddLibraryFolder,
    SetLibraryFolders(Vec<String>),
    RemoveLibraryFolder(String),
    ScanLibrary,
    SetGenreSeparators(String),
    SetSleepDefault(usize, String),
    RequestBpmClear,
    ConfirmBpmClear,
    BpmClearFinished(Result<(), String>),
    RequestLibraryReset(i64),
    ConfirmLibraryReset(i64),
    LibraryResetFinished(Result<twilight_core::twilight_db::library::LibraryResetResult, String>),
    ControlLibraryScan(LibraryScanCommand),
    MusicMetadata(MusicMetadataCommand),
    MetadataPolicy(u64, Result<serde_json::Value, String>),
    MetadataConsent(metadata_consent_controller::Event),
    MetadataLegacyRead(Result<(), String>),
    MetadataLegacyCompleted(
        Result<twilight_core::twilight_db::legacy_offline::OfflineCatalogReport, String>,
    ),
    OnboardingOpen,
    AudioRouteSaved(Result<(), String>),
    OnboardingResult(onboarding_controller::Reply),
    ToggleLibraryDiagnostics,
    OpenDspTool,
    ShowDesktopLyrics(bool),
    ShowMiniPlayer(bool),
    LocalDomainEvent(local_actions_controller::Event),
    WindowDomainEvent(window_integrations_controller::Event),
    DspDomainEvent(dsp_workspace_controller::Event),
    SettingsDomainEvent(settings_controller::Event),
    AppearanceDomainEvent(appearance_controller::Event),
    PluginsDomainEvent(plugins_controller::Event),
    ShellNotices(shell_notices::Event),
    QueuePlaylistSaved {
        epoch: u64,
        result: Result<String, String>,
    },
    QueuePlaylist(queue_playlist_controller::Event),
    NcmPlaylistSubmitted {
        is_create: bool,
        result: Result<(), String>,
    },
}

pub type SharedEventQueue = Arc<AppEventQueue>;

#[derive(Default)]
pub struct AppEventQueue {
    pending: Mutex<Vec<AppEvent>>,
    ready: tokio::sync::Notify,
}

impl AppEventQueue {
    pub(crate) fn lock(&self) -> std::sync::LockResult<std::sync::MutexGuard<'_, Vec<AppEvent>>> {
        self.pending.lock()
    }

    fn take_into(&self, events: &mut Vec<AppEvent>) {
        if let Ok(mut pending) = self.lock()
            && !pending.is_empty()
        {
            std::mem::swap(&mut *pending, events);
        }
    }
}

pub(crate) fn push_event(queue: &SharedEventQueue, event: AppEvent) {
    let should_wake = if let Ok(mut guard) = queue.lock() {
        let was_empty = guard.is_empty();
        guard.push(event);
        was_empty
    } else {
        false
    };
    if should_wake {
        queue.ready.notify_one();
    }
}

// Always dispatch polls: handlers clear pending flags, and the inbox independently
// notifies its view on scan progress. Skip only the redundant root invalidation.
fn batch_needs_redraw(events: &[AppEvent], domain: &local_actions_controller::DomainState) -> bool {
    events.iter().any(|event| match event {
        AppEvent::LocalDomainEvent(e) => !domain.unchanged_poll(e),
        AppEvent::Archive(e) => {
            !matches!(**e, task_archive_controller::Event::Badge(Ok((_, None, None))))
        }
        _ => true,
    })
}

impl TwilightDesktopApp {
    pub(super) fn spawn_background_ticker(&self, window: &mut Window, cx: &mut Context<Self>) {
        let eq = self.event_queue.clone();
        cx.spawn_in(window, async move |weak_app, cx| {
            let interval = Duration::from_millis(50);
            let mut next_tick = cx.background_executor().timer(interval);
            let mut events = Vec::new();
            loop {
                let tick = tokio::select! {
                    () = &mut next_tick => true,
                    () = eq.ready.notified() => false,
                };
                eq.take_into(&mut events);
                let keep_going = weak_app
                    .update_in(cx, |app, win, cx| {
                        let redraw = batch_needs_redraw(&events, &app.local_domain);
                        for ev in events.drain(..) {
                            app.dispatch_app_event(ev, win, cx);
                        }
                        if tick {
                            app.tick_live_state(win, cx);
                        }
                        if redraw {
                            cx.notify();
                        }
                    })
                    .is_ok();

                if !keep_going {
                    break;
                }
                if tick {
                    next_tick = cx.background_executor().timer(interval);
                } else {
                    // Dispatch may enqueue more work. Give GPUI a turn before
                    // draining it, even when the next wake is already pending.
                    tokio::task::yield_now().await;
                }
            }
        })
        .detach();
    }
}

#[test]
fn idle_polls_do_not_mask_badge_changes_or_other_events() {
    use task_archive_controller::Event::Badge;
    let domain = local_actions_controller::DomainState::default();
    let poll = AppEvent::LocalDomainEvent(local_actions_controller::Event::RequestWatcherTick);
    let badge = |result| AppEvent::Archive(Box::new(Badge(result)));
    let mut batch = vec![poll, badge(Ok((1, None, None)))];
    assert!(!batch_needs_redraw(&batch, &domain));
    batch.push(AppEvent::Shell(ShellAction::OpenPlayingPage));
    assert!(batch_needs_redraw(&batch, &domain));
    for changed in [
        Ok((2, Some(0), None)),
        Ok((2, None, Some(false))),
        Err("read failed".to_string()),
    ] {
        assert!(batch_needs_redraw(&[badge(changed)], &domain));
    }
}

#[tokio::test]
async fn events_queued_during_dispatch_wake_the_next_batch() {
    let queue = SharedEventQueue::default();
    let mut batch = Vec::new();
    push_event(&queue, AppEvent::RuntimeRecovered);
    push_event(&queue, AppEvent::ProfileRouteChanged);
    tokio::time::timeout(Duration::from_secs(1), queue.ready.notified())
        .await
        .expect("first event wakes the ticker");
    queue.take_into(&mut batch);

    push_event(&queue, AppEvent::RetryRuntime);
    assert!(matches!(
        batch.as_slice(),
        [AppEvent::RuntimeRecovered, AppEvent::ProfileRouteChanged]
    ));
    batch.clear();
    tokio::time::timeout(Duration::from_secs(1), queue.ready.notified())
        .await
        .expect("a new event wakes the ticker after a drain");
    queue.take_into(&mut batch);
    assert!(matches!(batch.as_slice(), [AppEvent::RetryRuntime]));
}
