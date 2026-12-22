use std::time::{Duration, Instant};
use serde::{Deserialize, Serialize};
use crate::{Win32Error, Win32Result, locale::{active_locale, Win32Locale}, hotkeys::{GlobalHotkeyManager, ShortcutDefinition, PlayerShortcutAction}};
pub const AFTERGLOW_WINDOWED_AUTO_RESTORE_DELAY_MS: u64 = 6_000;
pub const AFTERGLOW_RESTORE_READY_TIMEOUT_MS: u64 = 15_000;

pub const AFTERGLOW_RESTORE_ACCELERATORS: [&str; 3] = [
    "CommandOrControl+Shift+E",
    "CommandOrControl+Shift+Alt+E",
    "CommandOrControl+Alt+Shift+Backspace",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AfterglowEntryMode {
    Manual,
    Minimize,
    Hide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AfterglowModePhase {
    #[default]
    Inactive,
    Entering,
    Active,
    Restoring,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum AfterglowTransportCommand {
    Play,
    Pause,
    TogglePlay,
    Stop,
    Next,
    Previous,
    Seek {
        #[serde(rename = "positionSeconds")]
        position_seconds: f64,
    },
    SeekBy {
        #[serde(rename = "deltaSeconds")]
        delta_seconds: f64,
    },
    SetVolume {
        volume: f64,
    },
    VolumeStep {
        delta: f64,
    },
    ToggleMute,
    SetPlaybackRate {
        #[serde(rename = "playbackRate")]
        playback_rate: f64,
    },
    RateStep {
        delta: f64,
    },
    CyclePlayMode,
    SetPlayMode {
        mode: String,
    },
}

/// Maps a global shortcut action string onto a renderer-free Afterglow transport command.
/// `None` means the action needs the GPUI shell and must trigger UI restore first.
pub fn afterglow_transport_command_for_action(action: &str) -> Option<AfterglowTransportCommand> {
    match action {
        "playPause" => Some(AfterglowTransportCommand::TogglePlay),
        "play" => Some(AfterglowTransportCommand::Play),
        "pause" => Some(AfterglowTransportCommand::Pause),
        "previous" => Some(AfterglowTransportCommand::Previous),
        "next" => Some(AfterglowTransportCommand::Next),
        "stop" => Some(AfterglowTransportCommand::Stop),
        "volumeUp" => Some(AfterglowTransportCommand::VolumeStep { delta: 0.05 }),
        "volumeDown" => Some(AfterglowTransportCommand::VolumeStep { delta: -0.05 }),
        "toggleMute" | "bossKey" => Some(AfterglowTransportCommand::ToggleMute),
        "seekBackward" => Some(AfterglowTransportCommand::SeekBy {
            delta_seconds: -10.0,
        }),
        "seekForward" => Some(AfterglowTransportCommand::SeekBy {
            delta_seconds: 10.0,
        }),
        "speedUp" => Some(AfterglowTransportCommand::RateStep { delta: 0.1 }),
        "speedDown" => Some(AfterglowTransportCommand::RateStep { delta: -0.1 }),
        "cycleRepeatMode" => Some(AfterglowTransportCommand::CyclePlayMode),
        _ => None,
    }
}

/// Registers the first available fallback restore shortcut from [`AFTERGLOW_RESTORE_ACCELERATORS`].
pub fn register_afterglow_restore_fallback_hotkey(
    hotkey_mgr: &GlobalHotkeyManager,
    candidates: &[&str],
) -> Win32Result<String> {
    register_afterglow_restore_fallback_hotkey_with_locale(hotkey_mgr, candidates, active_locale())
}

/// Registers the first available fallback restore shortcut using an explicit `locale` label.
pub fn register_afterglow_restore_fallback_hotkey_with_locale(
    hotkey_mgr: &GlobalHotkeyManager,
    candidates: &[&str],
    locale: Win32Locale,
) -> Win32Result<String> {
    for &accel in candidates {
        let statuses = hotkey_mgr.register_shortcuts(
            vec![ShortcutDefinition {
                id: "afterglowRestore".into(),
                accelerator: accel.to_string(),
                action: PlayerShortcutAction::RestoreAfterglow,
                label: locale.l("恢复界面", "Restore Window").into(),
                enabled: true,
            }],
            true,
        )?;
        if statuses.first().is_some_and(|s| s.registered) {
            return Ok(accel.to_string());
        }
    }
    Err(Win32Error::Message(
        "afterglow_restore_shortcut_unavailable".into(),
    ))
}

/// Tracks the `6,000 ms` windowed-playback auto-restore deadline after playback stops in Afterglow.
#[derive(Debug, Default)]
pub struct AfterglowAutoRestoreGuard {
    pending_deadline: Option<Instant>,
}

impl AfterglowAutoRestoreGuard {
    pub fn on_playback_stopped(&mut self, delay: Duration) {
        if self.pending_deadline.is_none() {
            self.pending_deadline = Some(Instant::now() + delay);
        }
    }

    pub fn on_playback_active(&mut self) {
        self.pending_deadline = None;
    }

    pub fn poll_should_restore(&mut self) -> bool {
        if let Some(deadline) = self.pending_deadline
            && Instant::now() >= deadline
        {
            self.pending_deadline = None;
            return true;
        }
        false
    }
}
