//! The native Rhine experience. UI events are commands to the existing host;
//! this entity never creates a second player, library or plugin session.
mod album;
mod album_content;
mod album_model;
mod chrome;
mod columns;
mod demo;
mod developer;
mod forms;
mod host_controls;
mod locate;
mod lyrics_rows;
mod lyrics_state;
mod lyrics_transport;
mod metadata;
mod navigation;
mod opening;
mod opening_film;
mod overview;
mod preferences;
mod redaction;
mod rolling;
mod rolling_model;
mod ruler;
mod settings;
mod shelf_layout;
mod text_paint;
mod title;
mod title_layout;
mod title_model;
mod view;
mod vignette;
mod workspace;

use crate::playing_music::LyricLineModel;
use gpui::{Context, EventEmitter, FocusHandle, ScrollHandle};
pub use preferences::{RhinePreferences, SortMode};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::Arc,
    time::Instant,
};
pub use twilight_core::twilight_db::rhine_library::{Album, Page, Track};
use twilight_core::{PlaybackClockSnapshot, PlaybackTransportState};
use twilight_gpu_fx::rhine::{
    ArchiveCell, ArchiveColumn, ArchiveGpuCache, ArchiveScene, CaseAsset, CoverBitmap,
};
pub use workspace::WorkspacePage;

#[derive(Clone, Debug)]
pub enum RhineSoundCue {
    Tick,
    Column,
    Open,
    Back,
    UiTick,
    PageOpen,
}
#[derive(Clone, Debug)]
pub enum RhineAction {
    AudioUnlock,
    UiSound {
        cue: RhineSoundCue,
        pan: f32,
        gain: f32,
    },
    RefreshCatalog,
    RequestSelectedCover {
        album_id: String,
    },
    PlayAlbum {
        album_id: String,
        track_id: String,
    },
    TogglePlayback,
    Pause,
    Stop,
    Next,
    Previous,
    Seek {
        occurrence: String,
        seconds: f64,
    },
    SetVolume(f32),
    SetRate(f64),
    SetTransition(String),
    ReadLyrics {
        occurrence: String,
        generation: u64,
        force: bool,
    },
    ToggleFavorite {
        track_id: String,
    },
    SavePreferences(RhinePreferences),
    ChooseIntroductionResult,
    ExportIntroductionTask(String),
    /// Same capability checked host method used by the original workspace.
    Host {
        method: String,
        params: Value,
        request: u64,
    },
    ExitExperience,
}
#[derive(Clone, Debug, Default)]
pub struct RhinePlayback {
    pub occurrence: Option<String>,
    pub current: Option<Track>,
    pub clock: Option<PlaybackClockSnapshot>,
    pub volume: f32,
    pub transition: String,
}
#[derive(Clone, Debug)]
pub enum LyricsStatus {
    Loading,
    Ready,
    Empty,
    Error(String),
}
#[derive(Clone, Debug)]
pub struct RhineLyrics {
    pub occurrence: String,
    pub generation: u64,
    pub status: LyricsStatus,
    pub lines: Arc<[LyricLineModel]>,
    pub format: String,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReadingMode {
    #[default]
    Shelf,
    Album,
    Lyrics,
}
#[derive(Clone)]
struct ReadingReturn {
    album: Option<String>,
    mode: ReadingMode,
    tab_about: bool,
    scroll: gpui::Point<gpui::Pixels>,
    overview: bool,
    expanded_lane: Option<i32>,
    cell: ArchiveCell,
}

/// Text exits once; new commands replace the destination, not the physical
/// progress of the album currently returning to its shelf cell.
struct DetailSwitch {
    pending: Option<ArchiveCell>,
    active: bool,
    opacity: f32,
}
impl Default for DetailSwitch {
    fn default() -> Self {
        Self {
            pending: None,
            active: false,
            opacity: 1.,
        }
    }
}
pub struct RhineView {
    pub preferences: RhinePreferences,
    pub playback: RhinePlayback,
    pub mode: ReadingMode,
    pub revision: i64,
    pub albums: Vec<Album>,
    pub genres: Vec<twilight_core::twilight_db::rhine_library::Genre>,
    pub workspace: Option<WorkspacePage>,
    pub host_results: HashMap<String, Value>,
    pub status: String,
    pub error: Option<String>,
    pub ready: bool,
    pub scene: ArchiveScene,
    asset: Option<Arc<CaseAsset>>,
    gpu_cache: ArchiveGpuCache,
    package_root: PathBuf,
    focus: FocusHandle,
    detail_scroll: ScrollHandle,
    detail_switch: DetailSwitch,
    workspace_scroll: ScrollHandle,
    tab_about: bool,
    return_snapshot: Option<ReadingReturn>,
    album_content: album_content::ContentState,
    lyrics: Option<RhineLyrics>,
    lyric_generation: u64,
    lyric_browse_until: Option<Instant>,
    lyric_follow: lyrics_state::Follow,
    lyric_timeline: lyrics_state::ReaderTimeline,
    lyric_measure_key: Option<(f32, bool, u64, bool)>,
    lyric_offsets: Vec<f32>,
    translated: bool,
    lyric_clock: lyrics_transport::Clock,
    previous_frame: Instant,
    frame_sample: (Instant, u32),
    sample_fps: Option<u32>,
    archive_version: Option<String>,
    catalog_track_count: usize,
    demo: demo::Demo,
    opening: opening::Opening,
    search: String,
    request: u64,
    pending_requests: HashMap<String, u64>,
    pub host_errors: HashMap<String, String>,
    expanded_lane: Option<i32>,
    overview_state: overview::OverviewState,
    ruler: ruler::Ruler,
    title_state: title_model::TitleState,
    title_cache: title_layout::Cache,
    title_tick: Instant,
    rolling: rolling::Fields,
    redaction: redaction::Redaction,
    ruler_focus: [FocusHandle; 16],
    overview_scroll: ScrollHandle,
    metadata_poll: Instant,
    lyric_seek: Option<lyrics_transport::Drag>,
    lyric_seek_bounds: std::rc::Rc<std::cell::Cell<[f32; 2]>>,
    lyric_seek_focus: FocusHandle,
    lyric_thumb: Option<(f32, f32, f32)>,
    reader_notice_until: Option<Instant>,
    locate: locate::Locate,
    locate_viewport: [f32; 2],
    default_covers: [Option<CoverBitmap>; 2],
    selected_cover_lru: std::collections::VecDeque<String>,
    drafts: HashMap<String, String>,
    request_params: HashMap<String, Value>,
    dsp_confirmation: Option<(Value, Value)>,
    dsp_previous_pin: Value,
    playing_display: Option<Album>,
    pointer_down: Option<(gpui::Point<gpui::Pixels>, f32)>,
    pointer_last: Option<gpui::Point<gpui::Pixels>>,
    wheel_remainder: f32,
    wheel_last: Option<(Instant, i32)>,
    online_result_method: String,
    current_playback_cover: Option<(String, CoverBitmap)>,
    queue_save: Option<(Option<String>, std::collections::VecDeque<Value>)>,
    queue_save_status: String,
    developer: developer::Developer,
    settings: settings::Settings,
}
impl EventEmitter<RhineAction> for RhineView {}
impl gpui::Focusable for RhineView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}
impl RhineView {
    pub fn new(
        package_root: PathBuf,
        preferences: RhinePreferences,
        cx: &mut Context<Self>,
    ) -> Self {
        let (asset, error) = match CaseAsset::load(&package_root) {
            Ok(a) => (Some(Arc::new(a)), None),
            Err(e) => (None, Some(e.to_string())),
        };
        let mut scene = ArchiveScene::default();
        preferences.apply(&mut scene);
        let default_covers = [
            CoverBitmap::load(
                &package_root.join("dist/demo-covers/square.png"),
                u64::MAX - 1,
            )
            .ok(),
            CoverBitmap::load(
                &package_root.join("dist/demo-covers/portrait.png"),
                u64::MAX,
            )
            .ok(),
        ];
        if preferences.use_default_covers {
            scene.default_cover = default_covers
                [usize::from(preferences.theme == twilight_gpu_fx::rhine::ArchiveTone::Night)]
            .clone();
        }
        let archive_version = std::fs::read(package_root.join("plugin.json"))
            .ok()
            .and_then(|json| serde_json::from_slice::<serde_json::Value>(&json).ok())
            .and_then(|manifest| manifest.get("version")?.as_str().map(str::to_owned));
        Self {
            preferences,
            playback: RhinePlayback::default(),
            mode: ReadingMode::Shelf,
            revision: 0,
            albums: Vec::new(),
            genres: Vec::new(),
            workspace: None,
            host_results: HashMap::new(),
            status: "正在读取本地音乐索引".into(),
            error,
            ready: false,
            scene,
            asset,
            gpu_cache: ArchiveGpuCache::default(),
            package_root,
            focus: cx.focus_handle().tab_stop(true),
            detail_scroll: ScrollHandle::new(),
            detail_switch: Default::default(),
            workspace_scroll: ScrollHandle::new(),
            tab_about: false,
            return_snapshot: None,
            lyrics: None,
            lyric_generation: 0,
            lyric_browse_until: None,
            lyric_follow: Default::default(),
            lyric_timeline: Default::default(),
            lyric_measure_key: None,
            lyric_offsets: Vec::new(),
            translated: true,
            lyric_clock: Default::default(),
            previous_frame: Instant::now(),
            frame_sample: (Instant::now(), 0),
            sample_fps: None,
            archive_version,
            catalog_track_count: 0,
            demo: Default::default(),
            opening: opening::Opening::default(),
            search: String::new(),
            request: 0,
            pending_requests: HashMap::new(),
            host_errors: HashMap::new(),
            expanded_lane: None,
            overview_state: overview::OverviewState::default(),
            ruler: ruler::Ruler::default(),
            title_state: Default::default(),
            title_cache: Default::default(),
            title_tick: Instant::now(),
            rolling: Default::default(),
            redaction: Default::default(),
            ruler_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            overview_scroll: ScrollHandle::new(),
            metadata_poll: Instant::now(),
            lyric_seek: None,
            lyric_seek_bounds: Default::default(),
            lyric_seek_focus: cx.focus_handle().tab_stop(true),
            lyric_thumb: None,
            reader_notice_until: None,
            locate: Default::default(),
            locate_viewport: [0., 0.],
            default_covers,
            selected_cover_lru: std::collections::VecDeque::new(),
            drafts: HashMap::new(),
            request_params: HashMap::new(),
            dsp_confirmation: None,
            dsp_previous_pin: Value::Null,
            playing_display: None,
            pointer_down: None,
            pointer_last: None,
            wheel_remainder: 0.,
            wheel_last: None,
            online_result_method: "online.search".into(),
            current_playback_cover: None,
            queue_save: None,
            queue_save_status: String::new(),
            developer: developer::Developer::new(cx),
            settings: settings::Settings::new(cx),
            album_content: Default::default(),
        }
    }
    pub fn replace_catalog(&mut self, albums: Vec<Album>, revision: i64, cx: &mut Context<Self>) {
        if self.demo.active && albums.is_empty() {
            self.revision = revision;
            self.ready = true;
            self.settings_catalog_changed();
            cx.notify();
            return;
        }
        if self.demo.active {
            self.clear_demonstration();
        }
        let selected = self.scene.album_at(self.scene.selected).map(str::to_owned);
        let external = self.mode == ReadingMode::Lyrics && self.playing_display.is_some();
        let changed = self
            .albums
            .iter()
            .filter(|old| {
                albums.iter().any(|new| {
                    new.id == old.id
                        && (new.title != old.title
                            || new.artist != old.artist
                            || new.cover_url != old.cover_url)
                })
            })
            .map(|a| a.id.clone())
            .collect::<Vec<_>>();
        for id in changed {
            Arc::make_mut(&mut self.scene.covers).remove(&id);
            Arc::make_mut(&mut self.scene.selected_covers).remove(&id);
        }
        self.albums = albums;
        self.revision = revision;
        self.settings_catalog_changed();
        self.ready = true;
        self.catalog_track_count = self.albums.iter().map(|a| a.track_count).sum();
        self.status.clear();
        self.rebuild_columns();
        if let Some(id) = selected {
            if !self.scene.select_album(&id) && !external {
                self.mode = ReadingMode::Shelf;
                self.scene.detail = false;
                self.return_snapshot = None;
            }
        } else if let Some(id) = self.preferences.selected_album.clone() {
            self.scene.select_album(&id);
            self.scene.overview = self.preferences.overview;
        }
        if external {
            self.follow_playing_album();
        }
        self.error = self
            .asset
            .is_none()
            .then(|| "莱茵 CD 模型不可用，请重新安装该体验包。".into());
        cx.notify();
    }
    pub fn set_genres(
        &mut self,
        genres: Vec<twilight_core::twilight_db::rhine_library::Genre>,
        cx: &mut Context<Self>,
    ) {
        if self.demo.active {
            self.demo.genres = genres;
        } else {
            self.genres = genres;
        }
        self.rebuild_columns();
        cx.notify();
    }
    pub fn set_catalog_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.error = Some(message);
        cx.notify();
    }
    pub fn set_cover(&mut self, album_id: String, cover: CoverBitmap, cx: &mut Context<Self>) {
        Arc::make_mut(&mut self.scene.covers).insert(album_id, cover);
        cx.notify();
    }
    /// The shelf owns 256 px sources; only six recent inspected covers retain
    /// 1024 px pixels. A 1000-album library therefore never pins 4 GB of covers.
    pub fn set_selected_cover(
        &mut self,
        album_id: String,
        cover: CoverBitmap,
        cx: &mut Context<Self>,
    ) {
        self.selected_cover_lru.retain(|id| id != &album_id);
        self.selected_cover_lru.push_back(album_id.clone());
        let covers = Arc::make_mut(&mut self.scene.selected_covers);
        covers.insert(album_id, cover);
        while self.selected_cover_lru.len() > 6 {
            if let Some(old) = self.selected_cover_lru.pop_front() {
                covers.remove(&old);
            }
        }
        cx.notify();
    }
    pub fn set_playback(&mut self, playback: RhinePlayback, cx: &mut Context<Self>) {
        let changed = self.playback.occurrence != playback.occurrence;
        self.lyric_clock.sample(
            playback.occurrence.as_deref(),
            playback.clock.as_ref(),
            Instant::now(),
        );
        self.playback = playback;
        if self
            .playback
            .clock
            .as_ref()
            .is_none_or(|c| c.duration <= 0.)
        {
            self.lyric_seek = None;
        }
        if changed {
            self.current_playback_cover = None;
            self.lyrics = None;
            self.reset_lyric_reader();
            if self.mode == ReadingMode::Lyrics {
                self.follow_playing_album();
                self.request_lyrics(false, cx);
            }
        }
        cx.notify();
    }
    pub fn set_playback_cover(
        &mut self,
        occurrence: &str,
        cover: CoverBitmap,
        cx: &mut Context<Self>,
    ) {
        if self.playback.occurrence.as_deref() != Some(occurrence) {
            return;
        }
        self.current_playback_cover = Some((occurrence.into(), cover.clone()));
        if let Some(album) = &self.playing_display {
            self.set_selected_cover(album.id.clone(), cover, cx);
        }
    }
    pub fn set_lyrics(&mut self, lyrics: RhineLyrics, cx: &mut Context<Self>) {
        if self.playback.occurrence.as_deref() != Some(&lyrics.occurrence)
            || lyrics.generation != self.lyric_generation
        {
            return;
        }
        self.reset_lyric_reader();
        self.lyric_timeline.replace(&lyrics.lines);
        self.lyrics = Some(lyrics);
        cx.notify();
    }
    pub fn set_host_result(&mut self, method: String, value: Value, cx: &mut Context<Self>) {
        self.prepare_host_result(&method, &value);
        self.host_results.insert(method, value);
        cx.notify();
    }
    /// Completion belongs to the request, including mutation responses. Older
    /// reads may finish later; they cannot overwrite a newer workspace result.
    pub fn finish_host_request(
        &mut self,
        method: &str,
        request: u64,
        result: Result<Value, String>,
        cx: &mut Context<Self>,
    ) {
        if self.pending_requests.get(method) != Some(&request) {
            return;
        }
        self.pending_requests.remove(method);
        if method.starts_with("online.")
            && method != "online.providers"
            && self
                .request_params
                .get(method)
                .and_then(|p| p["providerId"].as_str())
                != self.drafts.get("online-provider").map(String::as_str)
        {
            return;
        }
        match result {
            Ok(value) => {
                self.album_query_completed(method, &value);
                self.host_errors.remove(method);
                let settings_params = self
                    .request_params
                    .get(method)
                    .cloned()
                    .unwrap_or(Value::Null);
                let settings_value = value.clone();
                self.prepare_host_result(method, &value);
                self.host_results.insert(method.into(), value);
                if matches!(method, "library.createPlaylist" | "library.addToPlaylist") {
                    self.advance_queue_save(method, cx);
                }
                if method == "music.metadata.write"
                    || (method == "music.metadata.operate"
                        && self.request_params.get(method).is_some_and(|p| {
                            matches!(
                                p["operation"].as_str(),
                                Some("import" | "restore" | "provenance.review")
                            )
                        }))
                {
                    cx.emit(RhineAction::RefreshCatalog);
                }
                if method == "online.qrStatus" && self.online_qr_succeeded() {
                    if let Some(provider) = self
                        .request_params
                        .get(method)
                        .map(|v| v["providerId"].clone())
                    {
                        self.host(
                            "online.login",
                            serde_json::json!({"providerId":provider}),
                            cx,
                        );
                    }
                }
                if matches!(method, "themes.edit" | "themes.apply") {
                    if let Some(id) = self
                        .request_params
                        .get(method)
                        .and_then(|p| p.get("id"))
                        .cloned()
                    {
                        self.host("themes.read", serde_json::json!({"id":id}), cx);
                    }
                }
                if method == "online.providers"
                    && !self.host_results.contains_key("online.login")
                    && !self.pending_requests.contains_key("online.login")
                {
                    self.check_online_account(cx);
                }
                if method == "music.metadata.operate" {
                    let operation = self
                        .request_params
                        .get(method)
                        .and_then(|v| v["operation"].as_str())
                        .unwrap_or("")
                        .to_owned();
                    if matches!(
                        operation.as_str(),
                        "introductions" | "credits" | "enrich" | "cancel"
                    ) {
                        self.host(
                            "music.metadata.operate",
                            serde_json::json!({"operation":"status","body":{}}),
                            cx,
                        );
                    }
                    if operation == "restore" {
                        self.drafts.remove("metadata-restore-revision");
                    }
                }
                if let Some(page) = self.workspace {
                    if page.read_method() != Some(method) {
                        self.load_workspace(page, cx);
                    }
                }
                // A settings completion can enqueue another operation (reconcile → preview).
                // Finish the old response before allowing that request to replace its params.
                self.settings_host_result(method, request, &settings_params, &settings_value, cx);
            }
            Err(error) => {
                self.album_query_error(method, &error);
                self.settings_host_error(method, request, &error);
                if matches!(method, "library.createPlaylist" | "library.addToPlaylist")
                    && self.queue_save.take().is_some()
                {
                    self.queue_save_status =
                        "保存中断，已写入的歌单内容保留，可在收藏与歌单中继续编辑。".into();
                }
                self.host_errors.insert(method.into(), error);
            }
        }
        cx.notify();
    }
    fn prepare_host_result(&mut self, method: &str, value: &Value) {
        if method == "music.metadata.operate" {
            if let Some(params) = self.request_params.get(method) {
                if let Some(operation) = params["operation"].as_str() {
                    self.host_results
                        .insert(format!("music.metadata.{operation}"), value.clone());
                    self.host_results.insert(
                        format!("music.metadata.{operation}Input"),
                        params["body"].clone(),
                    );
                    if operation == "provenance.review" {
                        self.host_results
                            .insert("music.metadata.provenance.list".into(), value.clone());
                        self.host_results.remove("music.metadata.provenance.read");
                    }
                    if operation == "preview" {
                        self.host_results
                            .insert("music.metadata.previewInput".into(), params["body"].clone());
                    }
                }
            }
        }
        if method == "music.metadata.read" {
            if let Some(contact) = value["value"]["config"]["musicBrainzContact"].as_str() {
                self.drafts
                    .entry("metadata-contact".into())
                    .or_insert(contact.into());
            }
        }
        if method == "online.logout" || (method == "online.login" && value["loggedIn"] == true) {
            self.host_results.remove("online.login");
            self.host_results.remove("online.qr");
            self.host_results.remove("online.qrStatus");
        }
        if method == "network.create" {
            self.drafts.remove("network-password");
        }
        if method == "online.providers" {
            let rows = value.as_array().or_else(|| value["items"].as_array());
            let current = self
                .drafts
                .get("online-provider")
                .cloned()
                .unwrap_or_default();
            if let Some(rows) = rows {
                if !rows.iter().any(|r| r["id"] == current) {
                    self.clear_online_context();
                    if let Some(id) = rows.first().and_then(|r| r["id"].as_str()) {
                        self.drafts.insert("online-provider".into(), id.into());
                    } else {
                        self.drafts.remove("online-provider");
                    }
                }
            }
        }
        if method == "dsp.apply" && value["requiresPcmFallback"] == true {
            if let Some(args) = self.request_params.get(method) {
                if args["confirmDsdPcmFallback"] != true {
                    self.dsp_confirmation =
                        Some((args["id"].clone(), self.dsp_previous_pin.clone()));
                }
            }
        }
        if method == "themes.read" {
            let tone = self
                .drafts
                .get("theme-tone")
                .map_or("pureWhite", String::as_str);
            if let Some(values) = value["values"][tone].as_object() {
                for (id, v) in values {
                    if let Some(v) = v.as_str() {
                        self.drafts.insert(format!("theme-value-{id}"), v.into());
                    }
                }
            }
        }
    }
    fn save_queue(&mut self, cx: &mut Context<Self>) {
        if self.queue_save.is_some() {
            return;
        }
        let name = self
            .drafts
            .get("queue-save-name")
            .map(|s| s.trim())
            .unwrap_or_default()
            .to_owned();
        if name.is_empty() {
            self.queue_save_status = "请输入歌单名称".into();
            cx.notify();
            return;
        }
        let tracks = self
            .host_results
            .get("player.queue")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|t| t["id"].clone())
            .collect::<std::collections::VecDeque<_>>();
        self.queue_save_status = "正在保存歌单…".into();
        self.queue_save = Some((None, tracks));
        self.host(
            "library.createPlaylist",
            serde_json::json!({"name":name}),
            cx,
        );
    }
    fn advance_queue_save(&mut self, method: &str, cx: &mut Context<Self>) {
        let Some((mut id, mut tracks)) = self.queue_save.take() else {
            return;
        };
        if method == "library.createPlaylist" {
            id = self
                .host_results
                .get(method)
                .and_then(Value::as_str)
                .map(str::to_owned);
            if id.is_none() {
                self.queue_save_status = "歌单创建结果无效".into();
                return;
            }
        }
        if let Some(track) = tracks.pop_front() {
            let args = serde_json::json!({"playlistId":id,"id":track});
            self.queue_save = Some((id, tracks));
            self.host("library.addToPlaylist", args, cx);
        } else {
            self.queue_save_status = "歌单已保存".into();
            self.host("library.playlists", Value::Null, cx);
        }
    }
    fn clear_online_context(&mut self) {
        self.host_results
            .retain(|key, _| !key.starts_with("online.") || key == "online.providers");
        self.pending_requests
            .retain(|key, _| !key.starts_with("online.") || key == "online.providers");
        self.request_params
            .retain(|key, _| !key.starts_with("online.") || key == "online.providers");
        self.host_errors
            .retain(|key, _| !key.starts_with("online."));
        self.online_result_method = "online.search".into();
    }
    fn choose_online_provider(&mut self, id: String, cx: &mut Context<Self>) {
        if self.drafts.get("online-provider") == Some(&id) {
            return;
        }
        self.clear_online_context();
        self.drafts.insert("online-provider".into(), id);
        self.check_online_account(cx);
        cx.notify();
    }
    fn check_online_account(&mut self, cx: &mut Context<Self>) {
        let id = self
            .drafts
            .get("online-provider")
            .cloned()
            .unwrap_or_default();
        if self
            .host_results
            .get("online.providers")
            .and_then(Value::as_array)
            .is_some_and(|rows| {
                rows.iter().any(|row| {
                    row["id"] == id
                        && row["methods"]
                            .as_array()
                            .is_some_and(|m| m.iter().any(|m| m == "checkLogin"))
                })
            })
        {
            self.host("online.login", serde_json::json!({"providerId":id}), cx);
        }
    }
    fn online_qr_succeeded(&self) -> bool {
        let id = self
            .drafts
            .get("online-provider")
            .map(String::as_str)
            .unwrap_or_default();
        let success = self
            .host_results
            .get("online.providers")
            .and_then(Value::as_array)
            .and_then(|rows| rows.iter().find(|r| r["id"] == id))
            .map(|r| &r["qrStatusCodes"]["success"]);
        success.is_some_and(|code| {
            !code.is_null()
                && self
                    .host_results
                    .get("online.qrStatus")
                    .is_some_and(|status| &status["code"] == code)
        })
    }
    fn request_detail_step(&mut self, lane: i32, row: i32, cx: &mut Context<Self>) {
        let from = self.detail_switch.pending.unwrap_or(self.scene.selected);
        let mut to = ArchiveCell {
            lane: from.lane + lane,
            row: from.row + row,
        };
        if lane != 0 && self.preferences.remember_column_position && !self.scene.columns.is_empty()
        {
            let column =
                &self.scene.columns[to.lane.rem_euclid(self.scene.columns.len() as i32) as usize];
            if let Some(i) = self
                .preferences
                .column_positions
                .get(&column.id)
                .and_then(|id| column.albums.iter().position(|a| a == id))
            {
                let n = column.albums.len() as i32;
                let row = 12 + i as i32;
                to.row = if self.scene.array == twilight_gpu_fx::rhine::ArrayMode::Filled {
                    row + ((to.row - row) as f32 / n as f32 + 0.5).floor() as i32 * n
                } else {
                    row
                };
            }
        }
        if self.scene.album_at(to).is_none() {
            return;
        }
        self.detail_switch.pending = Some(to);
        self.detail_switch.active = true;
        cx.notify();
    }
    fn tick_detail_switch(&mut self, dt: f32, cx: &mut Context<Self>) {
        if !self.detail_switch.active || self.mode != ReadingMode::Album {
            return;
        }
        let dt = dt * self.preferences.motion_speed;
        if let Some(to) = self.detail_switch.pending {
            self.detail_switch.opacity = if self.preferences.reduced {
                0.
            } else {
                (self.detail_switch.opacity - dt / 0.24).max(0.)
            };
            if self.detail_switch.opacity == 0. {
                self.detail_switch.pending = None;
                if self.scene.album_at(to).is_some() {
                    self.scene.selected = to;
                    self.album_content.expanded.clear();
                    self.scene.inspection_rotation = 0.;
                    self.tab_about = false;
                    self.redaction.reset(self.preferences.reduced);
                    self.detail_scroll
                        .set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
                    self.remember_selection(cx);
                }
            }
        } else if self.scene.handoff_settled() {
            self.detail_switch.opacity = if self.preferences.reduced {
                1.
            } else {
                (self.detail_switch.opacity + dt / 0.36).min(1.)
            };
            self.detail_switch.active = self.detail_switch.opacity < 1.;
        }
    }
    pub fn selected_album(&self) -> Option<&Album> {
        if self.mode == ReadingMode::Lyrics && self.scene.display_album.is_some() {
            return self.playing_display.as_ref();
        }
        let id = self.scene.album_at(self.scene.selected)?;
        self.albums.iter().find(|a| a.id == id)
    }
    pub fn select_album(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.scene.select_album(id) {
            self.album_content.expanded.clear();
            self.tab_about = false;
            self.detail_scroll
                .set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
            self.remember_selection(cx);
            cx.notify();
        }
    }
    fn remember_selection(&mut self, cx: &mut Context<Self>) {
        if self.demo.active {
            return;
        }
        let Some(id) = self.selected_album().map(|a| a.id.clone()) else {
            return;
        };
        self.preferences.selected_album = Some(id.clone());
        self.preferences.overview = self.scene.overview;
        if let Some(column) = self.scene.columns.get(
            self.scene
                .selected
                .lane
                .rem_euclid(self.scene.columns.len() as i32) as usize,
        ) {
            self.preferences
                .column_positions
                .insert(column.id.clone(), id.clone());
        }
        cx.emit(RhineAction::SavePreferences(self.preferences.clone()));
        cx.emit(RhineAction::RequestSelectedCover { album_id: id });
    }
    pub fn open_album(&mut self, cx: &mut Context<Self>) {
        self.detail_switch = Default::default();
        if self.selected_album().is_none() {
            return;
        }
        self.mode = ReadingMode::Album;
        self.redaction.reset(self.preferences.reduced);
        self.scene.detail = true;
        self.scene.lyrics = false;
        self.scene.overview = false;
        self.scene.inspection_rotation = 0.;
        cx.notify();
    }
    pub fn open_lyrics(&mut self, cx: &mut Context<Self>) {
        self.detail_switch = Default::default();
        if self.playback.current.is_none() {
            return;
        }
        // The source rebuilds About after Lyrics, restoring its tab and scroll
        // but leaving native details closed. Metadata refreshes retain them.
        self.album_content.expanded.clear();
        if self.mode != ReadingMode::Lyrics {
            self.return_snapshot = Some(ReadingReturn {
                album: self.selected_album().map(|a| a.id.clone()),
                mode: self.mode,
                tab_about: self.tab_about,
                scroll: self.detail_scroll.offset(),
                overview: self.scene.overview,
                expanded_lane: self.expanded_lane,
                cell: self.scene.selected,
            });
        }
        self.workspace = None;
        self.mode = ReadingMode::Lyrics;
        self.scene.detail = true;
        self.scene.lyrics = true;
        self.scene.overview = false;
        self.follow_playing_album();
        self.request_lyrics(false, cx);
        cx.notify();
    }
    pub fn back(&mut self, cx: &mut Context<Self>) {
        if self.settings_active() {
            self.settings_action(settings::Action::Close, cx);
            return;
        }
        if self.workspace.take().is_some() {
            cx.notify();
            return;
        }
        self.detail_switch = Default::default();
        if self.mode == ReadingMode::Lyrics {
            if let Some(snapshot) = self.return_snapshot.take() {
                let retained = snapshot
                    .album
                    .as_ref()
                    .is_some_and(|id| self.scene.select_album(id));
                self.mode = if retained {
                    snapshot.mode
                } else {
                    ReadingMode::Shelf
                };
                self.tab_about = snapshot.tab_about;
                if retained {
                    self.scene.selected = snapshot.cell;
                    self.detail_scroll.set_offset(snapshot.scroll);
                }
                self.scene.overview = snapshot.overview;
                self.expanded_lane = snapshot.expanded_lane;
            } else {
                self.mode = ReadingMode::Shelf;
            }
        } else {
            self.mode = ReadingMode::Shelf;
            self.scene.overview = false;
        }
        self.scene.lyrics = false;
        self.scene.display_album = None;
        self.playing_display = None;
        self.scene.detail = self.mode == ReadingMode::Album;
        if self.mode == ReadingMode::Album {
            self.redaction.reset(self.preferences.reduced);
        }
        cx.notify();
    }
    pub fn skip_opening(&mut self, cx: &mut Context<Self>) {
        self.opening.skip();
        cx.notify();
    }
    pub fn show_workspace(&mut self, page: WorkspacePage, cx: &mut Context<Self>) {
        if page == WorkspacePage::Appearance {
            self.settings_open(None, cx);
            return;
        }
        self.workspace = Some(page);
        self.workspace_scroll
            .set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
        self.load_workspace(page, cx);
        if page == WorkspacePage::Metadata {
            self.host(
                "music.metadata.operate",
                serde_json::json!({"operation":"status","body":{}}),
                cx,
            );
            self.metadata_poll = Instant::now();
        }
        cx.notify();
    }
    pub fn host(&mut self, method: &str, params: Value, cx: &mut Context<Self>) {
        if method == "music.metadata.operate" {
            if self.pending_requests.contains_key(method) {
                return;
            }
            if self.metadata_running()
                && matches!(
                    params["operation"].as_str(),
                    Some("task" | "preview" | "import" | "reconcile" | "restore")
                )
            {
                self.host_errors
                    .insert(method.into(), "资料查询正在进行，请结束后重新操作。".into());
                cx.notify();
                return;
            }
        }
        if method.starts_with("online.") && method != "online.providers" {
            if let Some(id) = params["providerId"].as_str() {
                if self.drafts.get("online-provider").map(String::as_str) != Some(id) {
                    self.clear_online_context();
                    self.drafts.insert("online-provider".into(), id.into());
                }
            }
        }
        if method == "network.browse" {
            self.host_results.remove("network.library");
            self.pending_requests.remove("network.library");
        }
        if method == "network.library" {
            self.host_results.remove("network.browse");
            self.pending_requests.remove("network.browse");
        }
        if matches!(
            method,
            "settings.update"
                | "audio.processing"
                | "audio.output"
                | "dsp.node"
                | "dsp.apply"
                | "themes.edit"
                | "library.createPlaylist"
                | "library.addToPlaylist"
        ) && self.pending_requests.contains_key(method)
        {
            return;
        }
        if matches!(
            method,
            "online.search"
                | "online.recommendations"
                | "online.library"
                | "online.playlist"
                | "online.cloud"
        ) {
            self.online_result_method = method.into();
        }
        if method == "dsp.apply" && self.dsp_confirmation.is_none() {
            self.dsp_previous_pin = self
                .host_results
                .get("dsp.read")
                .map(|v| v["state"]["pinnedSceneId"].clone())
                .unwrap_or_default();
        }
        self.request = self.request.wrapping_add(1);
        self.pending_requests.insert(method.into(), self.request);
        self.request_params.insert(method.into(), params.clone());
        self.host_errors.remove(method);
        cx.emit(RhineAction::Host {
            method: method.into(),
            params,
            request: self.request,
        });
    }
    pub fn save_preferences(&mut self, cx: &mut Context<Self>) {
        self.preferences.normalize();
        self.preferences.apply(&mut self.scene);
        if self.developer.comparing {
            self.scene.lighting.mode = "baseline".into();
        }
        self.scene.default_cover = if self.preferences.use_default_covers {
            self.default_covers
                [usize::from(self.preferences.theme == twilight_gpu_fx::rhine::ArchiveTone::Night)]
            .clone()
        } else {
            None
        };
        self.rebuild_columns();
        cx.emit(RhineAction::SavePreferences(self.preferences.clone()));
        cx.notify();
    }
    fn browse_lyrics(&mut self, offset: f32) {
        self.lyric_follow
            .manual(offset.clamp(0., self.lyric_offsets.last().copied().unwrap_or_default()));
        if self.lyric_timeline.timed() {
            self.lyric_browse_until = Some(Instant::now() + std::time::Duration::from_secs(5));
        }
    }

    fn locate_lyric_track(&mut self, cx: &mut Context<Self>) {
        let Some((album, track)) = self.playback.current.as_ref().and_then(|track| {
            self.albums
                .iter()
                .find(|album| {
                    playback_belongs_to_album(track, album)
                        && album.tracks.iter().any(|item| item.id == track.id)
                })
                .map(|album| (album.id.clone(), track.id.clone()))
        }) else {
            self.reader_notice_until =
                Some(Instant::now() + std::time::Duration::from_millis(5500));
            cx.notify();
            return;
        };
        self.return_snapshot = None;
        self.scene.display_album = None;
        self.playing_display = None;
        if self.mode != ReadingMode::Album || self.selected_album().is_none_or(|a| a.id != album) {
            self.select_album(&album, cx);
            self.open_album(cx);
        }
        self.tab_about = false;
        self.locate.request(
            album,
            track,
            self.preferences.reduced,
            self.locate_viewport,
            cx,
        );
        cx.notify();
    }

    fn reset_lyric_reader(&mut self) {
        self.lyric_timeline = Default::default();
        self.lyric_follow.reset();
        self.lyric_browse_until = None;
        self.lyric_seek = None;
        self.lyric_thumb = None;
        self.reader_notice_until = None;
        self.lyric_measure_key = None;
        self.lyric_offsets.clear();
    }
    fn request_lyrics(&mut self, force: bool, cx: &mut Context<Self>) {
        if let Some(occurrence) = self.playback.occurrence.clone() {
            self.reset_lyric_reader();
            self.lyric_generation = self.lyric_generation.wrapping_add(1);
            self.lyrics = Some(RhineLyrics {
                occurrence: occurrence.clone(),
                generation: self.lyric_generation,
                status: LyricsStatus::Loading,
                lines: Arc::from([]),
                format: String::new(),
            });
            cx.emit(RhineAction::ReadLyrics {
                occurrence,
                generation: self.lyric_generation,
                force,
            });
        }
    }
    fn follow_playing_album(&mut self) {
        if let Some(track) = &self.playback.current {
            let catalog = self
                .albums
                .iter()
                .find(|album| playback_belongs_to_album(track, album))
                .map(|a| a.id.clone());
            if let Some(id) = catalog {
                self.scene.select_album(&id);
                self.scene.display_album = None;
                self.playing_display = None;
            } else {
                let id = format!(
                    "playback:{}:{}",
                    track.source,
                    if !track.album_id.is_empty() {
                        &track.album_id
                    } else {
                        &track.id
                    }
                );
                self.scene.display_album = Some(id.clone());
                self.playing_display = Some(Album {
                    id: id.clone(),
                    title: if track.album.is_empty() {
                        track.title.clone()
                    } else {
                        track.album.clone()
                    },
                    artist: track.artist.clone(),
                    tracks: vec![track.clone()],
                    track_count: 1,
                    total_duration: track.duration,
                    disc_count: 1,
                    ..Default::default()
                });
                if let Some((occurrence, cover)) = &self.current_playback_cover {
                    if Some(occurrence) == self.playback.occurrence.as_ref() {
                        Arc::make_mut(&mut self.scene.selected_covers)
                            .insert(id.clone(), cover.clone());
                        self.selected_cover_lru.retain(|key| key != &id);
                        self.selected_cover_lru.push_back(id);
                        while self.selected_cover_lru.len() > 6 {
                            if let Some(old) = self.selected_cover_lru.pop_front() {
                                Arc::make_mut(&mut self.scene.selected_covers).remove(&old);
                            }
                        }
                    }
                }
            }
            self.scene.inspection_rotation = 0.;
        }
    }
    fn position(&self) -> f64 {
        self.lyric_clock.at(Instant::now())
    }
    fn rebuild_columns(&mut self) {
        self.detail_switch = Default::default();
        self.scene.reset_returning_discs();
        let selected = self.selected_album().map(|a| a.id.clone());
        self.scene.reset_overview();
        self.overview_state = overview::OverviewState::default();
        self.scene.columns = columns::build(&self.albums, &self.genres, self.preferences.sort_mode);
        if let Some(id) = selected {
            self.scene.select_album(&id);
        }
    }
}

fn playback_belongs_to_album(track: &Track, album: &Album) -> bool {
    if !track.album_id.is_empty() && track.album_id != album.id {
        return false;
    }
    album
        .tracks
        .iter()
        .any(|candidate| candidate.id == track.id && candidate.source == track.source)
}

#[cfg(test)]
mod playback_identity_tests {
    use super::{Album, Track, playback_belongs_to_album};
    #[test]
    fn same_id_or_title_from_another_source_keeps_external_cd() {
        let local = Track {
            id: "123".into(),
            source: "local".into(),
            album_id: "album-local".into(),
            album: "Same Title".into(),
            ..Default::default()
        };
        let album = Album {
            id: "album-local".into(),
            title: "Same Title".into(),
            tracks: vec![local.clone()],
            ..Default::default()
        };
        let mut external = local.clone();
        external.source = "qq".into();
        external.album_id = String::new();
        assert!(!playback_belongs_to_album(&external, &album));
        external.source = "local".into();
        external.album_id = "other-edition".into();
        assert!(!playback_belongs_to_album(&external, &album));
        assert!(playback_belongs_to_album(&local, &album));
    }
}
