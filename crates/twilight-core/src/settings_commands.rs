//! Settings mutations shared by native views. UI keys keep the Electron camelCase contract.
use crate::{AppSettings, CloseWindowBehavior, CoreError, CoreResult};

/// Daily playback preferences retain the Electron wire values and update the live coordinator
/// through AppCore::try_update_settings. Output routes use their acknowledged engine transaction.
pub fn set_playback_choice(settings: &mut AppSettings, key: &str, value: &str) -> CoreResult<()> {
    set_playback_choice_for(settings, key, value, crate::i18n::AppLocale::ZhCn)
}

pub fn set_playback_choice_for(
    settings: &mut AppSettings,
    key: &str,
    value: &str,
    locale: crate::i18n::AppLocale,
) -> CoreResult<()> {
    let value = serde_json::Value::String(value.into());
    match key {
        "playbackResumeMode" => settings.playback_resume_mode = serde_json::from_value(value)?,
        "previousButtonAction" => settings.previous_button_action = serde_json::from_value(value)?,
        "ncmPlaybackQuality" => settings.ncm_playback_quality = serde_json::from_value(value)?,
        _ => {
            return Err(CoreError::invalid_arg(match locale {
                crate::i18n::AppLocale::ZhCn => format!("未知播放设置：{key}"),
                crate::i18n::AppLocale::EnUs => format!("Unknown playback setting: {key}"),
            }));
        }
    }
    Ok(())
}

pub fn set_boolean(settings: &mut AppSettings, key: &str, value: bool) -> CoreResult<()> {
    set_boolean_for(settings, key, value, crate::i18n::AppLocale::ZhCn)
}

pub fn set_boolean_for(
    settings: &mut AppSettings,
    key: &str,
    value: bool,
    locale: crate::i18n::AppLocale,
) -> CoreResult<()> {
    match key {
        "onlineLyricsFallback" => settings.online_lyrics_fallback = value,
        "autoAnalyzeBpm" => settings.auto_analyze_bpm = value,
        "launchAtLogin" | "launch_at_login" => {
            settings.launch_at_login = value;
            settings.auto_launch = value;
        }
        "closeToTray" | "close_to_tray" => {
            settings.close_to_tray = value;
            settings.close_window_behavior = if value {
                CloseWindowBehavior::Tray
            } else {
                CloseWindowBehavior::Quit
            };
        }
        "useCoverTheme" | "use_cover_theme" => settings.use_cover_theme = value,
        "windowTransparency" | "window_transparency" => settings.window_transparency = value,
        "watchLibrary" => settings.watch_library = value,
        "unloadHiddenMainWindow" => settings.unload_hidden_main_window = value,
        "metadataNewImports" => settings.music_identification.set_scope(false, value),
        "metadataHistory" => settings.music_identification.set_scope(true, value),
        "metadataNcmFallback" => settings.music_identification.set_ncm_fallback_for(value, locale)?,
        "metadataAcoustid" => settings.music_identification.acoustid = Some(value),
        "metadataFanart" => settings.music_identification.fanart = Some(value),
        "smtcEnabled" | "smtc_enabled" => settings.smtc_enabled = value,
        "hardwareAcceleration" => settings.hardware_acceleration = value,
        "wasapiExclusive" | "wasapi_exclusive" => {
            settings.audio_exclusive_mode = value;
            settings.audio_output_config.exclusive = value;
        }
        "dspEnabled" => {
            settings.audio_processing.dsp_enabled = value;
            settings.audio_processing.direct_mode = !value;
        }
        "desktopLyrics" | "desktop_lyrics_enabled" => {
            let object = settings
                .desktop_lyrics
                .get_or_insert_with(|| serde_json::json!({}));
            let object = object
                .as_object_mut()
                .ok_or_else(|| {
                    CoreError::Conflict(
                        crate::i18n::pick(
                            locale,
                            "桌面歌词设置格式无效",
                            "Invalid desktop lyrics settings format",
                        )
                        .into(),
                    )
                })?;
            object.insert("enabled".into(), value.into());
        }
        _ => {
            return Err(CoreError::Conflict(match locale {
                crate::i18n::AppLocale::ZhCn => format!("未知设置：{key}"),
                crate::i18n::AppLocale::EnUs => format!("Unknown setting: {key}"),
            }));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_use_ui_keys_and_preserve_nested_preferences() {
        let mut settings = AppSettings::default();
        settings.desktop_lyrics = Some(serde_json::json!({"fontSize":27}));
        set_boolean(&mut settings, "desktopLyrics", true).unwrap();
        assert_eq!(settings.desktop_lyrics.as_ref().unwrap()["fontSize"], 27);
        assert_eq!(settings.desktop_lyrics.as_ref().unwrap()["enabled"], true);
        set_boolean(&mut settings, "watchLibrary", false).unwrap();
        assert!(!settings.watch_library);
        assert!(set_boolean(&mut settings, "misspelledSetting", true).is_err());
    }
}
