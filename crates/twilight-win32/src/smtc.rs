//! Windows System Media Transport Controls (SMTC) service running on a dedicated WinRT STA thread.
//!
//! Mirrors `audio-engine/smtc/twilight_smtc_node.cpp` and `src/main/integrations/windowsSmtc.ts`:
//! - Binds `ISystemMediaTransportControlsInterop::GetForWindow` to a caller `HWND` (or hidden STA HWND)
//! - Writes `PKEY_AppUserModel_ID` on the bound window before creating SMTC
//! - Enforces `MediaPlaybackType::Music` prior to `MusicProperties()` (Windows 11 requirement)
//! - Throttles metadata updates via `windows_smtc_update_signature` and timeline via `0.25s` epsilon
//! - Delivers button/seek/shuffle/repeat callbacks over a non-blocking `crossbeam_channel`
//! - Supports live `rebind_hwnd` for Afterglow transitions without process restart

use std::ffi::c_void;
use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, unbounded};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use windows::Foundation::{TimeSpan, TypedEventHandler, Uri};
use windows::Media::{
    AutoRepeatModeChangeRequestedEventArgs, MediaPlaybackAutoRepeatMode, MediaPlaybackStatus,
    MediaPlaybackType, MusicDisplayProperties, PlaybackPositionChangeRequestedEventArgs,
    ShuffleEnabledChangeRequestedEventArgs, SystemMediaTransportControls,
    SystemMediaTransportControlsButton, SystemMediaTransportControlsButtonPressedEventArgs,
    SystemMediaTransportControlsDisplayUpdater, SystemMediaTransportControlsTimelineProperties,
};
use windows::Storage::Streams::{IRandomAccessStream, RandomAccessStreamReference};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::{
    BSOS_DEFAULT, CreateRandomAccessStreamOverStream, ISystemMediaTransportControlsInterop,
    RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize,
};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    IsWindow, MSG, PostMessageW, PostQuitMessage, RegisterClassW, TranslateMessage,
    UnregisterClassW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_DESTROY, WNDCLASSW,
};
use windows_core::{HSTRING, PCWSTR, factory};

use crate::app_identity::{WINDOWS_APP_USER_MODEL_ID, set_window_aumid};
use crate::error::{Win32Error, Win32Result, to_wide_null};

const SMTC_WINDOW_CLASS: &str = "TwilightEchoRustSmtcWindow";
const SMTC_WINDOW_TITLE: &str = "Twilight Echo SMTC";
const WM_SMTC_UPDATE: u32 = WM_APP + 1;
const WM_SMTC_SHUTDOWN: u32 = WM_APP + 2;
pub const SMTC_TIMELINE_EPSILON_SECONDS: f64 = 0.25;

fn thumbnail_reference(value: &str) -> Option<RandomAccessStreamReference> {
    const MAX_BASE64_LEN: usize = 35 * 1024 * 1024;
    const MAX_IMAGE_LEN: usize = MAX_BASE64_LEN / 4 * 3;

    let bytes = if value.starts_with("data:image/") {
        use base64::Engine as _;

        let (header, encoded) = value.split_once(',')?;
        if !header.ends_with(";base64") || encoded.len() > MAX_BASE64_LEN {
            return None;
        }
        base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .ok()?
    } else {
        let url = url::Url::parse(value).ok()?;
        match url.scheme() {
            // CreateFromUri cannot open file: URLs. Snapshot the broker's temporary image on
            // this worker: Windows may not open the thumbnail until after the cache evicts it.
            "file" => {
                let file = std::fs::File::open(url.to_file_path().ok()?).ok()?;
                let mut bytes = Vec::new();
                file.take(MAX_IMAGE_LEN as u64 + 1)
                    .read_to_end(&mut bytes)
                    .ok()?;
                if bytes.len() > MAX_IMAGE_LEN {
                    return None;
                }
                bytes
            }
            "http" | "https" | "ms-appx" | "ms-appdata" => {
                let uri = Uri::CreateUri(&HSTRING::from(value)).ok()?;
                return RandomAccessStreamReference::CreateFromUri(&uri).ok();
            }
            _ => return None,
        }
    };
    if bytes.is_empty() {
        return None;
    }
    // SHCreateMemStream owns a copy; no file handle or private image URL crosses into SMTC.
    let input = unsafe { SHCreateMemStream(Some(&bytes)) }?;
    let stream: IRandomAccessStream =
        unsafe { CreateRandomAccessStreamOverStream(&input, BSOS_DEFAULT) }.ok()?;
    RandomAccessStreamReference::CreateFromStream(&stream).ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[repr(i32)]
pub enum SmtcRepeatMode {
    #[default]
    None = 0,
    Track = 1,
    List = 2,
}

impl SmtcRepeatMode {
    pub fn from_raw(value: i32) -> Self {
        match value {
            1 => Self::Track,
            2 => Self::List,
            _ => Self::None,
        }
    }

    pub fn from_play_mode(mode: &str) -> Self {
        match mode {
            "repeat" => Self::Track,
            "listLoop" | "list-loop" => Self::List,
            _ => Self::None,
        }
    }

    pub fn to_play_mode(self) -> &'static str {
        match self {
            Self::None => "sequential",
            Self::Track => "repeat",
            Self::List => "listLoop",
        }
    }

    fn to_winrt(self) -> MediaPlaybackAutoRepeatMode {
        match self {
            Self::None => MediaPlaybackAutoRepeatMode::None,
            Self::Track => MediaPlaybackAutoRepeatMode::Track,
            Self::List => MediaPlaybackAutoRepeatMode::List,
        }
    }

    fn from_winrt(mode: MediaPlaybackAutoRepeatMode) -> Self {
        if mode == MediaPlaybackAutoRepeatMode::Track {
            Self::Track
        } else if mode == MediaPlaybackAutoRepeatMode::List {
            Self::List
        } else {
            Self::None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SmtcButton {
    Play,
    Pause,
    Next,
    Previous,
    Stop,
    FastForward,
    Rewind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SmtcEvent {
    Button { button: SmtcButton },
    Position { position_seconds: f64 },
    Shuffle { shuffle: bool },
    Repeat { auto_repeat_mode: SmtcRepeatMode },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmtcUpdate {
    pub enabled: bool,
    pub has_track: bool,
    pub is_playing: bool,
    pub is_loading: bool,
    pub can_next: bool,
    pub can_previous: bool,
    pub shuffle: bool,
    pub auto_repeat_mode: SmtcRepeatMode,
    pub position_seconds: f64,
    pub duration_seconds: f64,
    pub playback_rate: f64,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub track_number: u32,
    pub cover_uri: String,
}

impl Default for SmtcUpdate {
    fn default() -> Self {
        Self {
            enabled: true,
            has_track: false,
            is_playing: false,
            is_loading: false,
            can_next: false,
            can_previous: false,
            shuffle: false,
            auto_repeat_mode: SmtcRepeatMode::None,
            position_seconds: 0.0,
            duration_seconds: 0.0,
            playback_rate: 1.0,
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            album_artist: String::new(),
            track_number: 0,
            cover_uri: String::new(),
        }
    }
}

impl SmtcUpdate {
    /// Whole-second signature mirroring `windowsSmtcUpdateSignature` so high-frequency sub-second
    /// progress ticks that don't move the whole-second SMTC timeline avoid crossing to the STA thread.
    pub fn dedup_signature(&self, play_mode: &str, queue_len: usize, track_id: &str) -> String {
        let pos = if self.position_seconds.is_finite() {
            self.position_seconds.max(0.0).floor() as u64
        } else {
            0
        };
        let dur = if self.duration_seconds.is_finite() {
            self.duration_seconds.max(0.0).floor() as u64
        } else {
            0
        };
        format!(
            "{}\x01{track_id}\x01{}\x01{}\x01{}\x01{}\x01{}\x01{}\x01{}\x01{}\x01{play_mode}\x01{:.3}\x01{queue_len}\x01{pos}\x01{dur}",
            if self.enabled { 1 } else { 0 },
            self.title,
            self.artist,
            self.album,
            self.album_artist,
            self.track_number,
            self.cover_uri,
            if self.is_playing { 1 } else { 0 },
            if self.is_loading { 1 } else { 0 },
            self.playback_rate,
        )
    }

    fn metadata_key(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}",
            self.title,
            self.artist,
            self.album,
            self.album_artist,
            self.track_number,
            self.cover_uri
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemMediaNativeStatus {
    pub supported: bool,
    pub active: bool,
    pub last_error: Option<String>,
}

/// Converts seconds to WinRT `TimeSpan` (100-nanosecond ticks), clamping safely to avoid overflow.
pub fn seconds_to_winrt_timespan(seconds: f64) -> TimeSpan {
    const MAX_MICROSECONDS: f64 = (i64::MAX / 10) as f64;
    let mut microseconds = seconds * 1e6;
    if !microseconds.is_finite() || microseconds < 0.0 {
        microseconds = 0.0;
    }
    if microseconds > MAX_MICROSECONDS {
        microseconds = MAX_MICROSECONDS;
    }
    TimeSpan {
        Duration: (microseconds * 10.0) as i64,
    }
}

/// Converts a WinRT `TimeSpan` (100ns ticks) to seconds.
pub fn winrt_timespan_to_seconds(span: TimeSpan) -> f64 {
    (span.Duration as f64) / 1e7
}

pub fn can_navigate_system_media_queue(has_track: bool, queue_length: usize) -> bool {
    has_track && queue_length > 0
}

struct WorkerComState {
    controls: SystemMediaTransportControls,
    display: SystemMediaTransportControlsDisplayUpdater,
    music_properties: Option<MusicDisplayProperties>,
    button_token: i64,
    position_token: i64,
    shuffle_token: i64,
    repeat_token: i64,
    last_metadata_key: String,
    last_position_seconds: f64,
    last_duration_seconds: f64,
}

impl WorkerComState {
    fn init(
        smtc_hwnd: HWND,
        attach_aumid_to_target: bool,
        aumid: &str,
        event_tx: &Sender<SmtcEvent>,
    ) -> Win32Result<Self> {
        if attach_aumid_to_target && !aumid.is_empty() {
            let _ = set_window_aumid(smtc_hwnd, aumid);
        }
        let interop: ISystemMediaTransportControlsInterop =
            factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        let controls: SystemMediaTransportControls = unsafe { interop.GetForWindow(smtc_hwnd) }?;
        let display = controls.DisplayUpdater()?;
        // MusicProperties requires MediaPlaybackType::Music to be set first on Windows 11.
        display.SetType(MediaPlaybackType::Music)?;
        let music_properties = display.MusicProperties().ok();

        let tx_btn = event_tx.clone();
        let button_token =
            controls.ButtonPressed(&TypedEventHandler::new(
                move |_,
                      args: windows_core::Ref<
                    SystemMediaTransportControlsButtonPressedEventArgs,
                >| {
                    if let Some(args) = args.as_ref()
                        && let Ok(btn) = args.Button()
                    {
                        let mapped = match btn {
                            SystemMediaTransportControlsButton::Play => Some(SmtcButton::Play),
                            SystemMediaTransportControlsButton::Pause => Some(SmtcButton::Pause),
                            SystemMediaTransportControlsButton::Next => Some(SmtcButton::Next),
                            SystemMediaTransportControlsButton::Previous => {
                                Some(SmtcButton::Previous)
                            }
                            SystemMediaTransportControlsButton::Stop => Some(SmtcButton::Stop),
                            SystemMediaTransportControlsButton::FastForward => {
                                Some(SmtcButton::FastForward)
                            }
                            SystemMediaTransportControlsButton::Rewind => Some(SmtcButton::Rewind),
                            _ => None,
                        };
                        if let Some(button) = mapped {
                            let _ = tx_btn.send(SmtcEvent::Button { button });
                        }
                    }
                    Ok(())
                },
            ))?;

        let tx_pos = event_tx.clone();
        let position_token = controls.PlaybackPositionChangeRequested(&TypedEventHandler::new(
            move |_, args: windows_core::Ref<PlaybackPositionChangeRequestedEventArgs>| {
                if let Some(args) = args.as_ref()
                    && let Ok(ts) = args.RequestedPlaybackPosition()
                {
                    let _ = tx_pos.send(SmtcEvent::Position {
                        position_seconds: winrt_timespan_to_seconds(ts).max(0.0),
                    });
                }
                Ok(())
            },
        ))?;

        let tx_shuf = event_tx.clone();
        let shuffle_token = controls.ShuffleEnabledChangeRequested(&TypedEventHandler::new(
            move |_, args: windows_core::Ref<ShuffleEnabledChangeRequestedEventArgs>| {
                if let Some(args) = args.as_ref()
                    && let Ok(shuffle) = args.RequestedShuffleEnabled()
                {
                    let _ = tx_shuf.send(SmtcEvent::Shuffle { shuffle });
                }
                Ok(())
            },
        ))?;

        let tx_rep = event_tx.clone();
        let repeat_token = controls.AutoRepeatModeChangeRequested(&TypedEventHandler::new(
            move |_, args: windows_core::Ref<AutoRepeatModeChangeRequestedEventArgs>| {
                if let Some(args) = args.as_ref()
                    && let Ok(mode) = args.RequestedAutoRepeatMode()
                {
                    let _ = tx_rep.send(SmtcEvent::Repeat {
                        auto_repeat_mode: SmtcRepeatMode::from_winrt(mode),
                    });
                }
                Ok(())
            },
        ))?;

        Ok(Self {
            controls,
            display,
            music_properties,
            button_token,
            position_token,
            shuffle_token,
            repeat_token,
            last_metadata_key: String::new(),
            last_position_seconds: -1.0,
            last_duration_seconds: -1.0,
        })
    }

    fn apply_update(&mut self, update: &SmtcUpdate) {
        let active = update.enabled && update.has_track;
        if !active {
            let _ = self.display.ClearAll();
            let _ = self.display.Update();
            let _ = self.controls.SetPlaybackStatus(MediaPlaybackStatus::Closed);
            let _ = self.controls.SetIsEnabled(false);
            self.last_metadata_key.clear();
            self.last_position_seconds = -1.0;
            self.last_duration_seconds = -1.0;
            return;
        }

        let _ = self.controls.SetIsEnabled(true);
        let status = if update.is_loading {
            MediaPlaybackStatus::Changing
        } else if update.is_playing {
            MediaPlaybackStatus::Playing
        } else {
            MediaPlaybackStatus::Paused
        };
        let _ = self.controls.SetPlaybackStatus(status);
        let _ = self.controls.SetIsPlayEnabled(true);
        let _ = self.controls.SetIsPauseEnabled(true);
        let _ = self.controls.SetIsNextEnabled(update.can_next);
        let _ = self.controls.SetIsPreviousEnabled(update.can_previous);
        let _ = self.controls.SetIsStopEnabled(false);
        let _ = self.controls.SetIsFastForwardEnabled(false);
        let _ = self.controls.SetIsRewindEnabled(false);
        let _ = self.controls.SetIsRecordEnabled(false);
        let _ = self.controls.SetIsChannelUpEnabled(false);
        let _ = self.controls.SetIsChannelDownEnabled(false);

        let _ = self.controls.SetShuffleEnabled(update.shuffle);
        let _ = self
            .controls
            .SetAutoRepeatMode(update.auto_repeat_mode.to_winrt());
        let rate = if update.playback_rate.is_finite() && update.playback_rate > 0.0 {
            update.playback_rate.clamp(0.25, 4.0)
        } else {
            1.0
        };
        let _ = self.controls.SetPlaybackRate(rate);

        self.update_metadata(update);
        self.update_timeline(update);
    }

    fn update_metadata(&mut self, update: &SmtcUpdate) {
        let key = update.metadata_key();
        if key == self.last_metadata_key {
            return;
        }
        self.last_metadata_key = key;

        let _ = self.display.ClearAll();
        if self.display.SetType(MediaPlaybackType::Music).is_err() {
            return;
        }
        self.music_properties = self.display.MusicProperties().ok();
        if let Some(ref props) = self.music_properties {
            if !update.title.is_empty() {
                let _ = props.SetTitle(&HSTRING::from(&update.title));
            }
            if !update.artist.is_empty() {
                let _ = props.SetArtist(&HSTRING::from(&update.artist));
            }
            if !update.album_artist.is_empty() {
                let _ = props.SetAlbumArtist(&HSTRING::from(&update.album_artist));
            }
            if !update.album.is_empty() {
                let _ = props.SetAlbumTitle(&HSTRING::from(&update.album));
            }
            if update.track_number > 0 {
                let _ = props.SetTrackNumber(update.track_number);
            }
        }
        let thumbnail = thumbnail_reference(&update.cover_uri);
        let _ = self.display.SetThumbnail(thumbnail.as_ref());
        let _ = self.display.Update();
    }

    fn update_timeline(&mut self, update: &SmtcUpdate) {
        if !update.duration_seconds.is_finite() || update.duration_seconds <= 0.0 {
            return;
        }
        if (update.position_seconds - self.last_position_seconds).abs()
            < SMTC_TIMELINE_EPSILON_SECONDS
            && (update.duration_seconds - self.last_duration_seconds).abs()
                < SMTC_TIMELINE_EPSILON_SECONDS
        {
            return;
        }
        self.last_position_seconds = update.position_seconds;
        self.last_duration_seconds = update.duration_seconds;

        if let Ok(tl) = SystemMediaTransportControlsTimelineProperties::new() {
            let end_time = seconds_to_winrt_timespan(update.duration_seconds);
            let pos_time = seconds_to_winrt_timespan(update.position_seconds);
            let _ = tl.SetStartTime(TimeSpan { Duration: 0 });
            let _ = tl.SetMinSeekTime(TimeSpan { Duration: 0 });
            let _ = tl.SetEndTime(end_time);
            let _ = tl.SetMaxSeekTime(end_time);
            let _ = tl.SetPosition(pos_time);
            let _ = self.controls.UpdateTimelineProperties(&tl);
        }
    }

    fn teardown(mut self) {
        let _ = self.display.ClearAll();
        let _ = self.display.Update();
        let _ = self.controls.SetPlaybackStatus(MediaPlaybackStatus::Closed);
        let _ = self.controls.SetIsEnabled(false);
        if self.button_token != 0 {
            let _ = self.controls.RemoveButtonPressed(self.button_token);
            self.button_token = 0;
        }
        if self.position_token != 0 {
            let _ = self
                .controls
                .RemovePlaybackPositionChangeRequested(self.position_token);
            self.position_token = 0;
        }
        if self.shuffle_token != 0 {
            let _ = self
                .controls
                .RemoveShuffleEnabledChangeRequested(self.shuffle_token);
            self.shuffle_token = 0;
        }
        if self.repeat_token != 0 {
            let _ = self
                .controls
                .RemoveAutoRepeatModeChangeRequested(self.repeat_token);
            self.repeat_token = 0;
        }
    }
}

struct WorkerWindowUserData {
    state: WorkerComState,
}

unsafe extern "system" fn smtc_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_SMTC_UPDATE => {
            if lparam.0 != 0 {
                let update = unsafe { Box::from_raw(lparam.0 as *mut SmtcUpdate) };
                let ptr = unsafe {
                    windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
                        hwnd,
                        windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
                    )
                } as *mut WorkerWindowUserData;
                if !ptr.is_null() {
                    let data = unsafe { &mut *ptr };
                    data.state.apply_update(&update);
                }
            }
            LRESULT(0)
        }
        WM_SMTC_SHUTDOWN | WM_CLOSE => {
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

struct ActiveWorker {
    message_hwnd_raw: isize,
    alive: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl ActiveWorker {
    fn post_update(&self, update: SmtcUpdate) -> bool {
        if !self.alive.load(Ordering::Acquire) {
            return false;
        }
        let hwnd = HWND(self.message_hwnd_raw as *mut c_void);
        if hwnd.is_invalid() {
            return false;
        }
        let boxed = Box::new(update);
        let raw = Box::into_raw(boxed);
        let ok =
            unsafe { PostMessageW(Some(hwnd), WM_SMTC_UPDATE, WPARAM(0), LPARAM(raw as isize)) };
        if ok.is_err() {
            unsafe {
                drop(Box::from_raw(raw));
            }
            return false;
        }
        true
    }

    fn shutdown(&mut self) {
        self.alive.store(false, Ordering::Release);
        let hwnd = HWND(self.message_hwnd_raw as *mut c_void);
        if !hwnd.is_invalid() {
            let _ = unsafe { PostMessageW(Some(hwnd), WM_SMTC_SHUTDOWN, WPARAM(0), LPARAM(0)) };
        }
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for ActiveWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Thread-safe controller for the Windows System Media Transport Controls session.
pub struct WindowsSmtcService {
    aumid: String,
    event_tx: Sender<SmtcEvent>,
    event_rx: Receiver<SmtcEvent>,
    worker: Mutex<Option<ActiveWorker>>,
    last_error: Mutex<Option<String>>,
    last_update: Mutex<Option<SmtcUpdate>>,
}

impl WindowsSmtcService {
    /// Creates an inactive SMTC controller. Call [`Self::start`] to spawn the STA WinRT thread.
    pub fn new(aumid: impl Into<String>) -> Self {
        let (event_tx, event_rx) = unbounded();
        Self {
            aumid: aumid.into(),
            event_tx,
            event_rx,
            worker: Mutex::new(None),
            last_error: Mutex::new(None),
            last_update: Mutex::new(None),
        }
    }

    /// Creates a controller with the default `com.TwilightEcho.gpui` AUMID.
    pub fn with_default_identity() -> Self {
        Self::new(WINDOWS_APP_USER_MODEL_ID)
    }

    /// Starts the dedicated WinRT STA thread and binds SMTC to `target_hwnd` (or the STA worker's
    /// hidden top-level HWND when `None` is supplied).
    pub fn start(&self, target_hwnd: Option<HWND>) -> Win32Result<()> {
        let mut guard = self.worker.lock();
        if let Some(existing) = guard.as_ref()
            && existing.alive.load(Ordering::Acquire)
        {
            return Ok(());
        }
        *guard = None;

        let target_raw = target_hwnd.map(|h| h.0 as isize).unwrap_or(0);
        let aumid = self.aumid.clone();
        let event_tx = self.event_tx.clone();
        let alive = Arc::new(AtomicBool::new(true));
        let alive_worker = alive.clone();

        let (ready_tx, ready_rx) = crossbeam_channel::bounded::<Win32Result<isize>>(1);

        let join = thread::Builder::new()
            .name("twilight-smtc-sta".into())
            .spawn(move || {
                run_smtc_sta_thread(target_raw, &aumid, event_tx, alive_worker, ready_tx);
            })
            .map_err(Win32Error::Io)?;

        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(hwnd_raw)) => {
                *self.last_error.lock() = None;
                *guard = Some(ActiveWorker {
                    message_hwnd_raw: hwnd_raw,
                    alive,
                    join: Some(join),
                });
                if let Some(prev) = self.last_update.lock().clone()
                    && let Some(w) = guard.as_ref()
                {
                    let _ = w.post_update(prev);
                }
                Ok(())
            }
            Ok(Err(err)) => {
                alive.store(false, Ordering::Release);
                let _ = join.join();
                *self.last_error.lock() = Some(err.to_string());
                Err(err)
            }
            Err(_) => {
                alive.store(false, Ordering::Release);
                let _ = join.join();
                let err = Win32Error::Timeout("SMTC STA worker init timed out after 5s".into());
                *self.last_error.lock() = Some(err.to_string());
                Err(err)
            }
        }
    }

    /// Rebinds the SMTC session against a new `HWND` (used when entering or leaving Afterglow mode).
    pub fn rebind_hwnd(&self, new_hwnd: Option<HWND>) -> Win32Result<()> {
        self.stop();
        self.start(new_hwnd)
    }

    /// Pushes metadata, playback status, and timeline updates onto the STA thread.
    pub fn update(&self, update: SmtcUpdate) -> bool {
        *self.last_update.lock() = Some(update.clone());
        let guard = self.worker.lock();
        if let Some(worker) = guard.as_ref() {
            worker.post_update(update)
        } else {
            false
        }
    }

    /// Non-blocking receiver for incoming SMTC transport / seek / shuffle / repeat requests.
    pub fn events(&self) -> &Receiver<SmtcEvent> {
        &self.event_rx
    }

    pub fn status(&self) -> SystemMediaNativeStatus {
        let guard = self.worker.lock();
        let active = guard
            .as_ref()
            .is_some_and(|w| w.alive.load(Ordering::Acquire));
        SystemMediaNativeStatus {
            supported: true,
            active,
            last_error: self.last_error.lock().clone(),
        }
    }

    pub fn stop(&self) {
        let mut worker = self.worker.lock().take();
        if let Some(ref mut w) = worker {
            w.shutdown();
        }
    }
}

impl Drop for WindowsSmtcService {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_smtc_sta_thread(
    target_raw: isize,
    aumid: &str,
    event_tx: Sender<SmtcEvent>,
    alive: Arc<AtomicBool>,
    ready_tx: Sender<Win32Result<isize>>,
) {
    if let Err(err) = unsafe { RoInitialize(RO_INIT_SINGLETHREADED) } {
        let _ = ready_tx.send(Err(Win32Error::Windows(err)));
        return;
    }

    let class_w = to_wide_null(SMTC_WINDOW_CLASS);
    let title_w = to_wide_null(SMTC_WINDOW_TITLE);
    let hmod = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
    let hinstance: HINSTANCE = hmod.into();

    let wc = WNDCLASSW {
        lpfnWndProc: Some(smtc_wnd_proc),
        hInstance: hinstance,
        lpszClassName: PCWSTR(class_w.as_ptr()),
        ..Default::default()
    };
    let atom = unsafe { RegisterClassW(&wc) };
    if atom == 0 {
        let last_err = windows_core::Error::from_thread();
        // ERROR_CLASS_ALREADY_EXISTS = 1410
        if last_err.code().0 as u32 != 0x8007_0582 {
            let _ = ready_tx.send(Err(Win32Error::Windows(last_err)));
            unsafe { RoUninitialize() };
            return;
        }
    }

    let message_hwnd = match unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WINDOW_STYLE(0),
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            0,
            0,
            None,
            None,
            Some(hinstance),
            None,
        )
    } {
        Ok(hwnd) => hwnd,
        Err(err) => {
            let _ = ready_tx.send(Err(Win32Error::Windows(err)));
            unsafe { RoUninitialize() };
            return;
        }
    };

    let candidate = HWND(target_raw as *mut c_void);
    let use_target = !candidate.is_invalid() && unsafe { IsWindow(Some(candidate)) }.as_bool();
    let smtc_hwnd = if use_target { candidate } else { message_hwnd };

    let com_state = match WorkerComState::init(smtc_hwnd, use_target, aumid, &event_tx) {
        Ok(s) => s,
        Err(err) => {
            let _ = unsafe { DestroyWindow(message_hwnd) };
            let _ = unsafe { UnregisterClassW(PCWSTR(class_w.as_ptr()), Some(hinstance)) };
            let _ = ready_tx.send(Err(err));
            unsafe { RoUninitialize() };
            return;
        }
    };

    let boxed_data = Box::new(WorkerWindowUserData { state: com_state });
    let data_ptr = Box::into_raw(boxed_data);
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(
            message_hwnd,
            windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
            data_ptr as isize,
        );
    }

    let _ = ready_tx.send(Ok(message_hwnd.0 as isize));

    let mut msg = MSG::default();
    while alive.load(Ordering::Acquire) {
        let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if ret.0 <= 0 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    alive.store(false, Ordering::Release);
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(
            message_hwnd,
            windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
            0,
        );
        let data = Box::from_raw(data_ptr);
        data.state.teardown();
        if IsWindow(Some(message_hwnd)).as_bool() {
            let _ = DestroyWindow(message_hwnd);
        }
        let _ = UnregisterClassW(PCWSTR(class_w.as_ptr()), Some(hinstance));
        RoUninitialize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_and_inline_artwork_open_as_image_streams() {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        use windows::Storage::Streams::DataReader;

        let png = include_bytes!("../../../resources/icon.png");
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("封面 #1% cover.png");
        std::fs::write(&path, png).unwrap();
        let file = url::Url::from_file_path(&path).unwrap().to_string();
        let inline = format!("data:image/png;base64,{}", STANDARD.encode(png));
        for source in [&file, &inline] {
            let reference = thumbnail_reference(source).expect("SMTC artwork reference");
            if source == &file {
                // The artwork broker owns a TempPath and may evict it after publication.
                std::fs::remove_file(&path).expect("the media session must not pin the cache file");
            }
            let stream = reference
                .OpenReadAsync()
                .unwrap()
                .join()
                .expect("readable SMTC cover");
            assert_eq!(stream.Size().unwrap(), png.len() as u64);
            let reader =
                DataReader::CreateDataReader(&stream.GetInputStreamAt(0).unwrap()).unwrap();
            let mut bytes = vec![0; png.len()];
            assert_eq!(
                reader
                    .LoadAsync(bytes.len() as u32)
                    .unwrap()
                    .join()
                    .unwrap() as usize,
                bytes.len()
            );
            reader.ReadBytes(&mut bytes).unwrap();
            assert!(
                bytes == png.as_slice(),
                "SMTC should publish the complete source image"
            );
        }
        assert!(thumbnail_reference("https://example.invalid/cover.jpg").is_some());
        assert!(thumbnail_reference("twilight-media://image/native-private").is_none());
    }

    #[test]
    fn timespan_and_signature_follow_exact_math() {
        let span = seconds_to_winrt_timespan(12.5);
        assert_eq!(span.Duration, 125_000_000);
        assert!((winrt_timespan_to_seconds(span) - 12.5).abs() < 1e-6);

        assert_eq!(seconds_to_winrt_timespan(-5.0).Duration, 0);
        assert_eq!(seconds_to_winrt_timespan(f64::NAN).Duration, 0);

        let mut update = SmtcUpdate {
            has_track: true,
            is_playing: true,
            title: "Nightfall".into(),
            artist: "Twilight".into(),
            position_seconds: 10.2,
            duration_seconds: 245.9,
            ..Default::default()
        };
        let s1 = update.dedup_signature("sequential", 5, "trk-1");
        update.position_seconds = 10.9;
        let s2 = update.dedup_signature("sequential", 5, "trk-1");
        // Whole-second floor keeps sub-second progress ticks identical.
        assert_eq!(s1, s2);
        update.position_seconds = 11.0;
        let s3 = update.dedup_signature("sequential", 5, "trk-1");
        assert_ne!(s1, s3);
    }

    #[test]
    fn smtc_service_starts_updates_rebinds_and_stops_cleanly() {
        let smtc = WindowsSmtcService::with_default_identity();
        smtc.start(None).expect("SMTC STA worker should initialize");
        assert!(smtc.status().active);

        let ok = smtc.update(SmtcUpdate {
            enabled: true,
            has_track: true,
            is_playing: true,
            can_next: true,
            can_previous: true,
            title: "Aurora".into(),
            artist: "Echo".into(),
            album: "Midnight".into(),
            album_artist: "Echo".into(),
            track_number: 1,
            position_seconds: 4.5,
            duration_seconds: 180.0,
            playback_rate: 1.0,
            ..Default::default()
        });
        assert!(ok);

        smtc.rebind_hwnd(None)
            .expect("live SMTC rebind should succeed");
        assert!(smtc.status().active);

        smtc.stop();
        assert!(!smtc.status().active);
    }
}
