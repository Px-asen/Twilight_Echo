//! Unified domain state, playback/queue/DSP orchestrator, and library services.

pub mod analytics;
pub mod app_core;
pub mod error;
pub mod hub;
pub mod i18n;
pub mod navigation;
pub mod playback;
pub mod scanner;
pub mod settings;
pub mod watcher;

pub use analytics::{
    ListeningAnalyticsSummary, ListeningArtistStatRecord, ListeningDayTotal, ListeningEventInput,
    ListeningStatsService, ListeningTrackStatRecord, LyricsSessionController, LyricsSyncFrame,
    PeriodTrendDirection, ResolvedTrackLyricsSession, TrackLyricsRequest, epoch_days_from_day_key,
    is_listening_stats_day, utc_day_key_from_epoch_ms,
};
pub use app_core::{AppCore, AppCorePaths};
pub use error::{CoreError, CoreResult};
pub use hub::{
    ActiveAudioZone, CoreNetworkInputProvider, DeclarativeExperienceHost, RecordedHostEvent,
    RecordedOverlayNotification, StoredExperienceSchema, TWILIGHT_NETWORK_URI_SCHEME,
    TwilightRuntime, TwilightRuntimeConfig, UnifiedPodcastSearchHit, UnifiedProviderSearchHit,
    UnifiedSearchOptions, UnifiedSearchResults, ZoneRuntimeManager, build_network_entry_uri,
    parse_network_entry_uri,
};
pub use i18n::{
    AppLocale, LanguagePreference, MessageArg, Translator, format_message, has_message,
    match_system_locale, message_keys, resolve_locale, translate, translate_or_default,
    translate_with,
};
pub use navigation::{
    AppearanceWorkspaceTab, BackHandlerEntry, BackStack, CommandPaletteAction,
    CommandPaletteContext, CommandPaletteGroup, CommandPaletteRegistry, CommandPaletteTarget,
    HISTORY_DEDUPE_WINDOW_MS, HistoryCommandRouter, HistoryDirection, MAX_NAVIGATION_HISTORY,
    NavigationController, NavigationOverlay, NavigationPageDefinition, NavigationPageKind,
    NavigationPagePreferences, NavigationPageTarget, NavigationSessionDocument,
    PageMotionDirection, PluginPageContribution, RecentScope, SettingsSearchEntry, SettingsSection,
    SidebarEntry, SidebarGroupId, StreamingPageTab, ThemeStudioDomain,
    all_canonical_navigation_targets, build_navigation_pages, build_sidebar_entries,
    builtin_navigation_pages, builtin_settings_search_index, create_navigation_page_draft,
    filter_command_palette_actions, is_navigation_page_visible, move_navigation_page,
    normalize_settings_section, order_navigation_pages, sidebar_group_id,
};
pub use playback::{
    LibraryPlaybackQueueReference, MAX_PLAYBACK_JSON_BYTES, MAX_PLAYBACK_ORDER_ENTRIES,
    MAX_QUEUE_SESSIONS, NamedQueueSession, NativeAudioStack, PREVIOUS_RESTART_THRESHOLD_SECONDS,
    PlaybackClockIngestResult, PlaybackClockRejectReason, PlaybackClockSample,
    PlaybackClockSnapshot, PlaybackClockTransition, PlaybackCoordinator, PlaybackCoordinatorState,
    PlaybackOrderEntry, PlaybackSampleSource, PlaybackSessionClock, PlaybackSessionDocument,
    PlaybackTransportState, PlaybackWorkspacePersistence, QueueWorkspaceDocument, SleepTimerAction,
    SleepTimerClockKind, SleepTimerController, SleepTimerMode, SleepTimerSchedule, SleepTimerState,
    build_tae_queue_item,
};
pub use scanner::{
    LibraryScanner, SUPPORTED_AUDIO_EXTENSIONS, SacdIsoProbe, SacdIsoSubTrack, ScanMode,
    ScanOptions, ScanSummary, TaeSacdIsoProbe, is_cue_sheet_path, is_supported_audio_path,
    parse_sacd_iso_metadata_json,
};
pub use settings::{
    AfterglowAutoEntry, AppSettings, AudioDeviceProfileSettings, CloseWindowBehavior,
    DEFAULT_SOFTWARE_VOLUME, GlobalShortcutSettings, HomePageMode, MAX_SETTINGS_FILE_BYTES,
    MotionPreference, MusicCachePolicySettings, NcmPlaybackQuality, NowPlayingBackground,
    NowPlayingFluidSettings, PlaybackOrderMode, PlaybackResumeMode, PreviousButtonAction,
    ProxyMode, SettingsStore, SleepTimerSettings, StartupHomePage, StreamingAudioCachePolicy,
    TrackActivationMode, UiDensity, WindowTransparencyEffectSettings,
};
pub use watcher::{
    DEFAULT_WATCH_DEBOUNCE, FolderWatchStatus, LibraryWatchChange, LibraryWatcherService,
    MAX_BATCHED_WATCH_EVENTS_PER_ROOT, WatchChangeKind, is_watchable_library_path,
    looks_like_directory_event,
};

pub use tae;
pub use twilight_bridge;
pub use twilight_db;
pub use twilight_media;
pub use twilight_network;
pub use twilight_plugins;

#[derive(Debug, Clone)]
pub struct CoreRuntimeInfo {
    pub app_version: &'static str,
    pub audio_engine_version: &'static str,
}

impl Default for CoreRuntimeInfo {
    fn default() -> Self {
        Self {
            app_version: env!("CARGO_PKG_VERSION"),
            audio_engine_version: tae::engine_version(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_info_reads_audio_engine_version() {
        let info = CoreRuntimeInfo::default();
        assert!(!info.audio_engine_version.is_empty());
        assert_ne!(info.audio_engine_version, "unknown");
    }
}
