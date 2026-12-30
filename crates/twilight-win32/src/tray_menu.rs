use crate::locale::Win32Locale;
use serde::{Serialize,Deserialize};
pub const TRAY_LABEL_MAX_WIDTH: usize = 18;

// Native HMENU command IDs
pub(crate) const CMD_AFTERGLOW_TOGGLE: u32 = 1001;
pub(crate) const CMD_TRACK_HEADER: u32 = 1002;
pub(crate) const CMD_PREVIOUS: u32 = 1003;
pub(crate) const CMD_TOGGLE_PLAY: u32 = 1004;
pub(crate) const CMD_NEXT: u32 = 1005;
pub(crate) const CMD_TOGGLE_FAVORITE: u32 = 1006;
pub(crate) const CMD_MODE_SEQUENTIAL: u32 = 1010;
pub(crate) const CMD_MODE_LIST_LOOP: u32 = 1011;
pub(crate) const CMD_MODE_REPEAT: u32 = 1012;
pub(crate) const CMD_MODE_SHUFFLE: u32 = 1013;
pub(crate) const CMD_MODE_HEART: u32 = 1014;
pub(crate) const CMD_TOGGLE_DESKTOP_LYRICS: u32 = 1020;
pub(crate) const CMD_TOGGLE_DESKTOP_LYRICS_LOCK: u32 = 1021;
pub(crate) const CMD_OPEN_MINI_PLAYER: u32 = 1030;
pub(crate) const CMD_OPEN_SETTINGS: u32 = 1031;
pub(crate) const CMD_QUIT: u32 = 1099;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum TrayPlayMode {
    #[default]
    Sequential,
    ListLoop,
    Repeat,
    Shuffle,
    Heart,
}

impl TrayPlayMode {
    pub const ALL: [(Self, &'static str, u32); 5] = [
        (Self::Sequential, "顺序播放", CMD_MODE_SEQUENTIAL),
        (Self::ListLoop, "列表循环", CMD_MODE_LIST_LOOP),
        (Self::Repeat, "单曲循环", CMD_MODE_REPEAT),
        (Self::Shuffle, "随机播放", CMD_MODE_SHUFFLE),
        (Self::Heart, "心动模式", CMD_MODE_HEART),
    ];

    pub fn label(self) -> &'static str {
        self.localized_label(Win32Locale::ZhCn)
    }

    pub const fn localized_label(self, locale: Win32Locale) -> &'static str {
        match (locale, self) {
            (Win32Locale::ZhCn, Self::Sequential) => "顺序播放",
            (Win32Locale::ZhCn, Self::ListLoop) => "列表循环",
            (Win32Locale::ZhCn, Self::Repeat) => "单曲循环",
            (Win32Locale::ZhCn, Self::Shuffle) => "随机播放",
            (Win32Locale::ZhCn, Self::Heart) => "心动模式",
            (Win32Locale::EnUs, Self::Sequential) => "Sequential",
            (Win32Locale::EnUs, Self::ListLoop) => "Repeat All",
            (Win32Locale::EnUs, Self::Repeat) => "Repeat One",
            (Win32Locale::EnUs, Self::Shuffle) => "Shuffle",
            (Win32Locale::EnUs, Self::Heart) => "Heart Mode",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrayMenuState {
    pub track_id: Option<String>,
    pub track_title: Option<String>,
    pub track_artist: Option<String>,
    pub is_playing: bool,
    pub play_mode: TrayPlayMode,
    pub favorite_available: bool,
    pub favorite_liked: bool,
    pub favorite_loading: bool,
    pub desktop_lyrics_enabled: bool,
    pub desktop_lyrics_locked: bool,
    pub afterglow_active: bool,
    pub afterglow_restore_accelerator: String,
    pub core_system_player_active: bool,
    #[serde(default)]
    pub locale: Win32Locale,
}

impl Default for TrayMenuState {
    fn default() -> Self {
        Self {
            track_id: None,
            track_title: None,
            track_artist: None,
            is_playing: false,
            play_mode: TrayPlayMode::Sequential,
            favorite_available: false,
            favorite_liked: false,
            favorite_loading: false,
            desktop_lyrics_enabled: false,
            desktop_lyrics_locked: false,
            afterglow_active: false,
            afterglow_restore_accelerator: "Ctrl+Shift+E".to_string(),
            core_system_player_active: true,
            locale: Win32Locale::ZhCn,
        }
    }
}

impl TrayMenuState {
    pub fn has_track(&self) -> bool {
        self.track_id.is_some() || self.track_title.as_deref().is_some_and(|t| !t.is_empty())
    }

    pub fn can_set_mode(&self, mode: TrayPlayMode) -> bool {
        self.core_system_player_active
            || !self.afterglow_active
            || !matches!(mode, TrayPlayMode::Shuffle | TrayPlayMode::Heart)
    }

    pub fn signature(&self) -> String {
        format!(
            "{}|{}|{}|{}|{:?}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.track_id.as_deref().unwrap_or(""),
            self.track_title.as_deref().unwrap_or(""),
            self.track_artist.as_deref().unwrap_or(""),
            self.is_playing,
            self.play_mode,
            self.favorite_available,
            self.favorite_liked,
            self.favorite_loading,
            self.desktop_lyrics_enabled,
            self.desktop_lyrics_locked,
            self.afterglow_active,
            self.afterglow_restore_accelerator,
            self.locale.code(),
        )
    }

    pub fn tooltip(&self) -> String {
        let Some(title) = self.track_title.as_deref().filter(|s| !s.is_empty()) else {
            return "Twilight Echo".to_string();
        };
        if let Some(artist) = self.track_artist.as_deref().filter(|s| !s.is_empty()) {
            format!("{title} - {artist}")
        } else {
            title.to_string()
        }
    }

    pub fn truncated_track_label(&self) -> String {
        let Some(title) = self.track_title.as_deref().filter(|s| !s.is_empty()) else {
            return self.locale.l("暂无播放", "Nothing Playing").to_string();
        };
        let full = if let Some(artist) = self.track_artist.as_deref().filter(|s| !s.is_empty()) {
            format!("{title} - {artist}")
        } else {
            title.to_string()
        };
        truncate_tray_label(&full, TRAY_LABEL_MAX_WIDTH)
    }
}

/// Truncates a label using 2-column width for non-ASCII / CJK characters and 1-column width for ASCII,
/// appending `…` when exceeding `max_width` (matching `shortcutsTray.ts` `truncateTrayLabel`).
pub fn truncate_tray_label(label: &str, max_width: usize) -> String {
    let mut width = 0usize;
    let mut result = String::new();
    let limit = max_width.saturating_sub(2);
    for ch in label.chars() {
        let char_width = if (ch as u32) > 0x7f { 2 } else { 1 };
        if width + char_width > limit {
            result.push('…');
            return result;
        }
        result.push(ch);
        width += char_width;
    }
    result
}

pub fn format_restore_accelerator_label(accelerator: &str) -> String {
    accelerator.replace("CommandOrControl", "Ctrl")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayMenuEntryKind {
    Normal,
    Separator,
    Checkbox { checked: bool },
    Radio { checked: bool },
    Submenu(Vec<TrayMenuEntry>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayMenuEntry {
    pub id: u32,
    pub label: String,
    pub enabled: bool,
    pub kind: TrayMenuEntryKind,
}

/// Builds the full structured tray context menu template from `TrayMenuState`.
pub fn build_tray_menu_entries(state: &TrayMenuState) -> Vec<TrayMenuEntry> {
    let locale = state.locale;
    let has_track = state.has_track();
    let favorite_enabled = has_track && state.favorite_available && !state.favorite_loading;
    let afterglow = state.afterglow_active;

    let afterglow_entry = if afterglow {
        let accel = format_restore_accelerator_label(&state.afterglow_restore_accelerator);
        TrayMenuEntry {
            id: CMD_AFTERGLOW_TOGGLE,
            label: if locale.is_en() {
                format!("Restore Window ({accel})")
            } else {
                format!("恢复界面（{accel}）")
            },
            enabled: true,
            kind: TrayMenuEntryKind::Normal,
        }
    } else {
        TrayMenuEntry {
            id: CMD_AFTERGLOW_TOGGLE,
            label: locale
                .l(
                    "进入余晖模式（后台播放）",
                    "Enter Afterglow Mode (Background Playback)",
                )
                .to_string(),
            enabled: has_track,
            kind: TrayMenuEntryKind::Normal,
        }
    };

    let play_mode_items = TrayPlayMode::ALL
        .iter()
        .map(|&(mode, _, id)| TrayMenuEntry {
            id,
            label: mode.localized_label(locale).to_string(),
            enabled: state.can_set_mode(mode),
            kind: TrayMenuEntryKind::Radio {
                checked: mode == state.play_mode,
            },
        })
        .collect();

    vec![
        afterglow_entry,
        TrayMenuEntry {
            id: 0,
            label: String::new(),
            enabled: false,
            kind: TrayMenuEntryKind::Separator,
        },
        TrayMenuEntry {
            id: CMD_TRACK_HEADER,
            label: state.truncated_track_label(),
            enabled: has_track,
            kind: TrayMenuEntryKind::Normal,
        },
        TrayMenuEntry {
            id: 0,
            label: String::new(),
            enabled: false,
            kind: TrayMenuEntryKind::Separator,
        },
        TrayMenuEntry {
            id: CMD_PREVIOUS,
            label: locale.l("上一首", "Previous").to_string(),
            enabled: has_track,
            kind: TrayMenuEntryKind::Normal,
        },
        TrayMenuEntry {
            id: CMD_TOGGLE_PLAY,
            label: if state.is_playing {
                locale.l("暂停", "Pause")
            } else {
                locale.l("播放", "Play")
            }
            .to_string(),
            enabled: has_track,
            kind: TrayMenuEntryKind::Normal,
        },
        TrayMenuEntry {
            id: CMD_NEXT,
            label: locale.l("下一首", "Next").to_string(),
            enabled: has_track,
            kind: TrayMenuEntryKind::Normal,
        },
        TrayMenuEntry {
            id: CMD_TOGGLE_FAVORITE,
            label: if state.favorite_liked {
                locale.l("取消喜欢", "Remove Favorite")
            } else {
                locale.l("喜欢", "Favorite")
            }
            .to_string(),
            enabled: favorite_enabled,
            kind: TrayMenuEntryKind::Normal,
        },
        TrayMenuEntry {
            id: 0,
            label: String::new(),
            enabled: false,
            kind: TrayMenuEntryKind::Separator,
        },
        TrayMenuEntry {
            id: 0,
            label: locale.l("播放模式", "Play Mode").to_string(),
            enabled: true,
            kind: TrayMenuEntryKind::Submenu(play_mode_items),
        },
        TrayMenuEntry {
            id: 0,
            label: String::new(),
            enabled: false,
            kind: TrayMenuEntryKind::Separator,
        },
        TrayMenuEntry {
            id: CMD_TOGGLE_DESKTOP_LYRICS,
            label: locale.l("桌面歌词", "Desktop Lyrics").to_string(),
            enabled: !afterglow,
            kind: TrayMenuEntryKind::Checkbox {
                checked: state.desktop_lyrics_enabled,
            },
        },
        TrayMenuEntry {
            id: CMD_TOGGLE_DESKTOP_LYRICS_LOCK,
            label: locale.l("锁定桌面歌词", "Lock Desktop Lyrics").to_string(),
            enabled: !afterglow && state.desktop_lyrics_enabled,
            kind: TrayMenuEntryKind::Checkbox {
                checked: state.desktop_lyrics_locked,
            },
        },
        TrayMenuEntry {
            id: 0,
            label: String::new(),
            enabled: false,
            kind: TrayMenuEntryKind::Separator,
        },
        TrayMenuEntry {
            id: CMD_OPEN_MINI_PLAYER,
            label: locale.l("迷你播放器", "Mini Player").to_string(),
            enabled: !afterglow,
            kind: TrayMenuEntryKind::Normal,
        },
        TrayMenuEntry {
            id: 0,
            label: String::new(),
            enabled: false,
            kind: TrayMenuEntryKind::Separator,
        },
        TrayMenuEntry {
            id: CMD_OPEN_SETTINGS,
            label: locale.l("设置", "Settings").to_string(),
            enabled: true,
            kind: TrayMenuEntryKind::Normal,
        },
        TrayMenuEntry {
            id: 0,
            label: String::new(),
            enabled: false,
            kind: TrayMenuEntryKind::Separator,
        },
        TrayMenuEntry {
            id: CMD_QUIT,
            label: locale.l("退出", "Quit").to_string(),
            enabled: true,
            kind: TrayMenuEntryKind::Normal,
        },
    ]
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayEvent {
    #[cfg(windows)]
    PlaybackPanel,
    ToggleAfterglow,
    RestoreMainWindow,
    Previous,
    TogglePlay,
    Next,
    ToggleFavorite,
    SetPlayMode(TrayPlayMode),
    ToggleDesktopLyrics,
    ToggleDesktopLyricsLock,
    OpenMiniPlayer,
    OpenSettings,
    Quit,
}

pub(crate) fn command_id_to_event(cmd_id: u32) -> Option<TrayEvent> {
    match cmd_id {
        CMD_AFTERGLOW_TOGGLE => Some(TrayEvent::ToggleAfterglow),
        CMD_TRACK_HEADER => Some(TrayEvent::RestoreMainWindow),
        CMD_PREVIOUS => Some(TrayEvent::Previous),
        CMD_TOGGLE_PLAY => Some(TrayEvent::TogglePlay),
        CMD_NEXT => Some(TrayEvent::Next),
        CMD_TOGGLE_FAVORITE => Some(TrayEvent::ToggleFavorite),
        CMD_MODE_SEQUENTIAL => Some(TrayEvent::SetPlayMode(TrayPlayMode::Sequential)),
        CMD_MODE_LIST_LOOP => Some(TrayEvent::SetPlayMode(TrayPlayMode::ListLoop)),
        CMD_MODE_REPEAT => Some(TrayEvent::SetPlayMode(TrayPlayMode::Repeat)),
        CMD_MODE_SHUFFLE => Some(TrayEvent::SetPlayMode(TrayPlayMode::Shuffle)),
        CMD_MODE_HEART => Some(TrayEvent::SetPlayMode(TrayPlayMode::Heart)),
        CMD_TOGGLE_DESKTOP_LYRICS => Some(TrayEvent::ToggleDesktopLyrics),
        CMD_TOGGLE_DESKTOP_LYRICS_LOCK => Some(TrayEvent::ToggleDesktopLyricsLock),
        CMD_OPEN_MINI_PLAYER => Some(TrayEvent::OpenMiniPlayer),
        CMD_OPEN_SETTINGS => Some(TrayEvent::OpenSettings),
        CMD_QUIT => Some(TrayEvent::Quit),
        _ => None,
    }
}
