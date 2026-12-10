//! Shared, transactional desktop-lyric preferences for the main view and detached window.
use serde_json::{Value, json};
use twilight_core::{AppCore, AppSettings, CoreError, CoreResult};
use twilight_windows::desktop_lyrics::{DesktopLyricsReceipt, DesktopLyricsSettingsV3};

pub(crate) fn open_window(
    runtime: Option<std::sync::Arc<twilight_core::TwilightRuntime>>,
    events: crate::app_controller::SharedEventQueue,
    session: twilight_windows::desktop_lyrics::DesktopLyricsSession,
    clock: twilight_windows::desktop_lyrics::DesktopLyricsClockSnapshot,
    cx: &mut gpui::App,
) -> anyhow::Result<gpui::WindowHandle<twilight_windows::desktop_lyrics::DesktopLyricsWindow>> {
    use gpui::AppContext;
    use std::sync::Arc;
    use twilight_windows::{common::LogicalRect, desktop_lyrics::*};
    let settings = match &runtime {
        Some(rt) => presentation(&rt.app().settings().snapshot())?,
        None => DesktopLyricsSettingsV3::default(),
    };
    let display = cx
        .primary_display()
        .ok_or_else(|| anyhow::anyhow!("显示器不可用"))?;
    let rect = |b: gpui::Bounds<gpui::Pixels>| {
        LogicalRect::new(
            f32::from(b.origin.x).round() as i32,
            f32::from(b.origin.y).round() as i32,
            f32::from(b.size.width).round() as i32,
            f32::from(b.size.height).round() as i32,
        )
    };
    let bounds = rect(display.bounds());
    let work = rect(display.visible_bounds());
    let mut options = DesktopLyricsWindow::window_options(&settings, bounds, work);
    options.display_id = Some(display.id());
    // The physical-test host exercises this real companion without activating the desktop.
    #[cfg(feature="visual-tests")]
    if cx.try_global::<crate::app_controller::compact_bar_probe::HiddenLyricsCompanion>().is_some(){
        options.show=false;options.focus=false;
    }
    let context = cx
        .try_global::<crate::desktop_session::SessionContext>()
        .cloned();
    let close_runtime = runtime.clone();
    let close_context = context.clone();
    let callbacks = DesktopLyricsCallbacks {
        on_transport: Some(Arc::new(move |act| {
            events
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(crate::app_controller::AppEvent::LyricsTransport(act))
        })),
        persist: runtime.map(|rt| {
            Arc::new(
                move |base: &DesktopLyricsSettingsV3, next: &DesktopLyricsSettingsV3| {
                    let mut result = commit(rt.app(), base, next);
                    if let Ok(current) = presentation(&rt.app().settings().snapshot()) {
                        result.current = current;
                    }
                    if let Some(context) = &context {
                        context.send(crate::desktop_session::SessionCommand::DesktopLyricsChanged);
                    }
                    result
                },
            )
                as Arc<
                    dyn Fn(
                            &DesktopLyricsSettingsV3,
                            &DesktopLyricsSettingsV3,
                        ) -> DesktopLyricsReceipt
                        + Send
                        + Sync,
                >
        }),
        ..Default::default()
    };
    cx.open_window_sync(options, move |window, cx| {
        if let Some(runtime) = close_runtime {
            window.on_window_should_close(cx, move |_, _| {
                let result = patch(runtime.app(), json!({"enabled":false}));
                if let Some(context) = &close_context {
                    context.send(match result {
                        Ok(()) => crate::desktop_session::SessionCommand::DesktopLyricsChanged,
                        Err(e) => crate::desktop_session::SessionCommand::Error(e.to_string()),
                    });
                }
                false
            });
        }
        window.set_window_title("Twilight Echo Desktop Lyrics");
        cx.new(|_| {
            let mut view = DesktopLyricsWindow::new(settings, bounds, work, callbacks);
            view.set_session(session);
            view.push_clock(clock);
            view
        })
    })
}

pub fn clock(
    snapshot: &twilight_core::playback::PlaybackClockSnapshot,
    now: u64,
) -> twilight_windows::desktop_lyrics::DesktopLyricsClockSnapshot {
    use twilight_core::PlaybackTransportState as P;
    use twilight_windows::desktop_lyrics::DesktopLyricsTransportState as L;
    twilight_windows::desktop_lyrics::DesktopLyricsClockSnapshot {
        sequence: snapshot.revision,
        epoch: snapshot.epoch,
        position_ms: snapshot.position * 1000.,
        duration_ms: snapshot.duration * 1000.,
        rate: snapshot.rate,
        state: match snapshot.state {
            P::Playing if !snapshot.needs_resync => L::Playing,
            P::Loading => L::Loading,
            P::Idle => L::Idle,
            _ => L::Paused,
        },
        captured_at_ms: now,
    }
}

pub fn parsed(settings: &AppSettings) -> CoreResult<DesktopLyricsSettingsV3> {
    Ok(serde_json::from_value::<DesktopLyricsSettingsV3>(
        settings.desktop_lyrics.clone().unwrap_or_else(|| json!({})),
    )?
    .normalized())
}

pub fn presentation(settings: &AppSettings) -> CoreResult<DesktopLyricsSettingsV3> {
    let mut lyrics = parsed(settings)?;
    let mut font = lyrics.font_family.as_str();
    if font == "follow" {
        let active = settings
            .lyrics_appearance
            .as_ref()
            .and_then(|s| s.get("styles"))
            .and_then(|s| s.get("active"));
        font = active
            .and_then(|s| s["fontFamily"].as_str())
            .unwrap_or("inherit");
        if font == "custom" {
            font = active
                .and_then(|s| s["customFontFamily"].as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("inherit");
        }
        if font == "inherit" {
            font = &settings.font_family;
        }
    }
    lyrics.resolved_font_family = Some(
        match font {
            "system" | "inherit" => "Segoe UI",
            "inter" => "Inter",
            "lxgw" => "LXGW WenKai",
            "sarasa" => "Sarasa Gothic SC",
            "comic" => "Comic Sans MS",
            other => other,
        }
        .to_owned(),
    );
    Ok(lyrics)
}

pub fn value(settings: &AppSettings) -> CoreResult<Value> {
    let mut result = settings
        .desktop_lyrics
        .clone()
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    let normalized = serde_json::to_value(parsed(settings)?)?;
    result
        .as_object_mut()
        .unwrap()
        .extend(normalized.as_object().unwrap().clone());
    result["version"] = json!(3);
    Ok(result)
}

fn equivalent(a: &Value, b: &Value) -> bool {
    a == b || a.as_f64().zip(b.as_f64()).is_some_and(|(a, b)| a == b)
}

fn merge(current: &mut Value, base: &Value, next: &Value) -> CoreResult<()> {
    for (key, next) in next
        .as_object()
        .ok_or_else(|| CoreError::Conflict("桌面歌词设置格式无效".into()))?
    {
        if equivalent(&base[key], next) {
            continue;
        }
        if !equivalent(&current[key], &base[key]) && !equivalent(&current[key], next) {
            return Err(CoreError::Conflict("桌面歌词设置已变化，请重新选择".into()));
        }
        current[key] = next.clone();
    }
    Ok(())
}

pub fn commit(
    core: &AppCore,
    base: &DesktopLyricsSettingsV3,
    next: &DesktopLyricsSettingsV3,
) -> DesktopLyricsReceipt {
    let write = core.try_update_settings(|settings| {
        let mut current = value(settings)?;
        merge(
            &mut current,
            &serde_json::to_value(base)?,
            &serde_json::to_value(next.clone().normalized())?,
        )?;
        settings.desktop_lyrics = Some(current);
        Ok(())
    });
    match write.and_then(|settings| parsed(&settings)) {
        Ok(current) => DesktopLyricsReceipt {
            current,
            error: None,
        },
        Err(error) => DesktopLyricsReceipt {
            current: parsed(&core.settings().snapshot()).unwrap_or_else(|_| base.clone()),
            error: Some(format!("未能保存：{error}")),
        },
    }
}

pub fn patch(core: &AppCore, patch: Value) -> CoreResult<()> {
    core.try_update_settings(|settings| {
        let mut current = value(settings)?;
        let patch = patch
            .as_object()
            .ok_or_else(|| CoreError::Conflict("桌面歌词设置格式无效".into()))?;
        for (key, v) in patch {
            current[key] = v.clone();
        }
        settings.desktop_lyrics = Some(current);
        settings.desktop_lyrics = Some(value(settings)?);
        Ok(())
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_legacy_settings_keep_saved_style_and_receive_source_defaults() {
        let mut s = AppSettings::default();
        s.desktop_lyrics = Some(json!({"enabled":true,"fontSize":52,"futureField":"kept"}));
        let v = value(&s).unwrap();
        assert_eq!(v["windowWidth"], 960);
        assert_eq!(v["windowHeight"], 196);
        assert_eq!(v["pauseHideDelaySeconds"], 5);
        assert_eq!(v["fontSize"], 52.);
        assert_eq!(v["futureField"], "kept");
        assert_eq!(v["version"], 3);
        assert_eq!(v["enabled"], true);
    }
    #[test]
    fn companion_patch_preserves_other_window_edits_and_rejects_same_field_conflict() {
        let b = json!({"fontSize":36.,"locked":false,"translationVisible":false});
        let n = json!({"fontSize":38.,"locked":false,"translationVisible":false});
        let mut c = json!({"fontSize":36,"locked":true,"translationVisible":true,"future":7});
        merge(&mut c, &b, &n).unwrap();
        assert_eq!(
            c,
            json!({"fontSize":38.,"locked":true,"translationVisible":true,"future":7})
        );
        let old = c.clone();
        assert!(merge(&mut c, &b, &json!({"fontSize":40.})).is_err());
        assert_eq!(c, old);
    }
}
