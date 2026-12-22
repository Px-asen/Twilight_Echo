use serde::{Serialize,Deserialize};
use crate::locale::{Win32Locale, active_locale};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlayerShortcutAction {
    VolumeUp,
    VolumeDown,
    Previous,
    Next,
    PlayPause,
    ToggleDesktopLyrics,
    ToggleDesktopLyricsLock,
    Pause,
    RestoreAfterglow,
    Custom(u32),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutDefinition {
    pub id: String,
    pub accelerator: String,
    pub action: PlayerShortcutAction,
    pub label: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutRegistrationStatus {
    pub id: String,
    pub accelerator: String,
    pub action: PlayerShortcutAction,
    pub label: String,
    pub enabled: bool,
    pub registered: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalShortcutBindings {
    pub volume_up: String,
    pub volume_down: String,
    pub previous: String,
    pub next: String,
    pub play_pause: String,
    pub toggle_desktop_lyrics: String,
    pub toggle_desktop_lyrics_lock: String,
}

impl Default for GlobalShortcutBindings {
    fn default() -> Self {
        Self {
            volume_up: "CommandOrControl+Alt+Up".into(),
            volume_down: "CommandOrControl+Alt+Down".into(),
            previous: "CommandOrControl+Alt+Left".into(),
            next: "CommandOrControl+Alt+Right".into(),
            play_pause: "CommandOrControl+Alt+Space".into(),
            toggle_desktop_lyrics: "CommandOrControl+Alt+D".into(),
            toggle_desktop_lyrics_lock: "CommandOrControl+Alt+L".into(),
        }
    }
}

pub fn build_player_shortcut_definitions(
    bindings: &GlobalShortcutBindings,
    disabled_ids: &[&str],
) -> Vec<ShortcutDefinition> {
    build_player_shortcut_definitions_with_locale(bindings, disabled_ids, active_locale())
}

pub fn build_player_shortcut_definitions_with_locale(
    bindings: &GlobalShortcutBindings,
    disabled_ids: &[&str],
    locale: Win32Locale,
) -> Vec<ShortcutDefinition> {
    let is_enabled = |id: &str| !disabled_ids.contains(&id);
    vec![
        ShortcutDefinition {
            id: "volumeUp".into(),
            accelerator: bindings.volume_up.clone(),
            action: PlayerShortcutAction::VolumeUp,
            label: locale.l("增加音量", "Volume Up").into(),
            enabled: is_enabled("volumeUp"),
        },
        ShortcutDefinition {
            id: "volumeDown".into(),
            accelerator: bindings.volume_down.clone(),
            action: PlayerShortcutAction::VolumeDown,
            label: locale.l("降低音量", "Volume Down").into(),
            enabled: is_enabled("volumeDown"),
        },
        ShortcutDefinition {
            id: "previous".into(),
            accelerator: bindings.previous.clone(),
            action: PlayerShortcutAction::Previous,
            label: locale.l("上一首", "Previous Track").into(),
            enabled: is_enabled("previous"),
        },
        ShortcutDefinition {
            id: "next".into(),
            accelerator: bindings.next.clone(),
            action: PlayerShortcutAction::Next,
            label: locale.l("下一首", "Next Track").into(),
            enabled: is_enabled("next"),
        },
        ShortcutDefinition {
            id: "playPause".into(),
            accelerator: bindings.play_pause.clone(),
            action: PlayerShortcutAction::PlayPause,
            label: locale.l("播放 / 暂停", "Play / Pause").into(),
            enabled: is_enabled("playPause"),
        },
        ShortcutDefinition {
            id: "toggleDesktopLyrics".into(),
            accelerator: bindings.toggle_desktop_lyrics.clone(),
            action: PlayerShortcutAction::ToggleDesktopLyrics,
            label: locale.l("桌面歌词", "Desktop Lyrics").into(),
            enabled: is_enabled("toggleDesktopLyrics"),
        },
        ShortcutDefinition {
            id: "toggleDesktopLyricsLock".into(),
            accelerator: bindings.toggle_desktop_lyrics_lock.clone(),
            action: PlayerShortcutAction::ToggleDesktopLyricsLock,
            label: locale
                .l("锁定 / 解锁桌面歌词", "Lock / Unlock Desktop Lyrics")
                .into(),
            enabled: is_enabled("toggleDesktopLyricsLock"),
        },
        ShortcutDefinition {
            id: "MediaPreviousTrack".into(),
            accelerator: "MediaPreviousTrack".into(),
            action: PlayerShortcutAction::Previous,
            label: locale
                .l("上一首（媒体键）", "Previous Track (Media Key)")
                .into(),
            enabled: is_enabled("MediaPreviousTrack"),
        },
        ShortcutDefinition {
            id: "MediaNextTrack".into(),
            accelerator: "MediaNextTrack".into(),
            action: PlayerShortcutAction::Next,
            label: locale
                .l("下一首（媒体键）", "Next Track (Media Key)")
                .into(),
            enabled: is_enabled("MediaNextTrack"),
        },
        ShortcutDefinition {
            id: "MediaPlayPause".into(),
            accelerator: "MediaPlayPause".into(),
            action: PlayerShortcutAction::PlayPause,
            label: locale
                .l("播放 / 暂停（媒体键）", "Play / Pause (Media Key)")
                .into(),
            enabled: is_enabled("MediaPlayPause"),
        },
        ShortcutDefinition {
            id: "MediaStop".into(),
            accelerator: "MediaStop".into(),
            action: PlayerShortcutAction::Pause,
            label: locale.l("停止（媒体键）", "Stop (Media Key)").into(),
            enabled: is_enabled("MediaStop"),
        },
    ]
}
