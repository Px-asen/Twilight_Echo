//! Paired lyrics CSS acceptance through the real parser, Workshop and transport.
use super::*;
use super::home_shortcuts_probe::resize;
use super::playing_css_probe::{apply, event, frames, move_to, tone};
use appearance_controller::Event;
use serde_json::Value;

#[path="playing_interlude_probe.rs"] mod interlude;
async fn settle_lyrics(h: H, rows: usize, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..32 {
        frame(h, cx).await?;
        if h.update(cx, |app, _, cx| app.playing_music.read(cx).model.lines.len() == rows)? {
            frames(h, cx).await?;
            return Ok(());
        }
    }
    anyhow::bail!("lyrics did not resolve to {rows} rows")
}

fn capture(h: H, out: &Path, name: &str, key: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    cx.update_window(h.into(), |_, window, cx| {
        hidden(window)?;
        // Only this draw may contribute lyric evidence; culled rows and the
        // previous song must not leave values in the persistent audit maps.
        let lyric_key = |key: &str| key.starts_with("pm-lrc") || key.starts_with("pm-song") || key.starts_with("pm-voice") || key.starts_with("pm-lyrics");
        let audit = cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
        audit.elements.retain(|key, _| !lyric_key(key));
        audit.values.retain(|key, _| !lyric_key(key));
        let prefix = format!("window:{:?}:", window.window_handle().window_id());
        cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>().0.lock()
            .retain(|key, _| !key.strip_prefix(&prefix).is_some_and(|key| key.contains("lyric")));
        window.refresh(); window.draw(cx).clear(cx);
        window.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    let value = h.update(cx, |app, window, cx| {
        let page = app.playing_music.read(cx);
        let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let playback = app.runtime.as_ref().unwrap().app().playback();
        let snapshot = playback.snapshot();
        let styles = cx.global::<twilight_ui::native_style_scope::NativeStyleAudit>().0.lock();
        let prefix = format!("window:{:?}:", window.window_handle().window_id());
        json!({"name":name,"projectKey":key,"viewport":[window.viewport_size().width.as_f32(),window.viewport_size().height.as_f32()],"theme":cx.global::<ActiveThemeState>().tone,
            "styles":styles.iter().filter_map(|(k,v)|k.strip_prefix(&prefix).filter(|s|s.contains("lyric")).map(|k|(k.to_owned(),json!({"properties":v.properties,"fontPx":v.font_px,"unsupported":v.patch.unsupported_values})))).collect::<std::collections::BTreeMap<_,_>>(),
            "marks":audit.elements.iter().filter(|(k,_)|k.starts_with("pm-lrc")||k.starts_with("pm-song")||k.starts_with("pm-voice")||k.starts_with("pm-lyrics")).collect::<std::collections::BTreeMap<_,_>>(),
            "values":audit.values.iter().filter(|(k,_)|k.starts_with("pm-lrc")||k.starts_with("pm-song")||k.starts_with("pm-lyrics")).collect::<std::collections::BTreeMap<_,_>>(),
            "playingPage":app.shared.lock().unwrap().playing_page_open,"clock":snapshot.clock,"occurrence":snapshot.window.as_ref().and_then(|v|v.current.as_ref()).map(|v|&v.entry_id),"track":snapshot.window.as_ref().and_then(|v|v.current.as_ref()).map(|v|&v.track_id),
            "modelClock":page.model.position_sec,"title":page.model.track_title,"lines":page.model.lines,"hot":page.controller.playhead.hot,"anchor":page.model.lines.iter().any(|line|line.timed).then_some(page.controller.playhead.scroll_to_index),
            "backend":playback.native().unwrap().router.committed_config().output.as_str()})
    })?;
    anyhow::ensure!(value["playingPage"] == true && value["backend"] == "bridge-pcm", "invalid lyrics capture environment");
    anyhow::ensure!((value["clock"]["position"].as_f64().unwrap() - value["modelClock"].as_f64().unwrap()).abs() < 0.01, "lyrics clock is stale");
    if matches!(name, "duet-baseline" | "duet-authored" | "duet-support-ended") {
        let height = value["marks"]["pm-voice-0-1"][0][3].as_f64().ok_or_else(|| anyhow::anyhow!("supporting voice did not draw"))?;
        anyhow::ensure!(if name == "duet-support-ended" { height == 0. } else { height > 0. }, "supporting voice visibility disagrees with the lyric clock");
    }
    fs::write(out.join(format!("{name}.json")), serde_json::to_vec_pretty(&value)?)?;
    Ok(value)
}

fn wheel(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, window, cx| {
        hidden(window)?;
        let b = cx.global::<twilight_ui::audit::NativeUiAudit>().elements["pm-lyrics-list"][0];
        window.dispatch_event(gpui::PlatformInput::Scroll(gpui::ScrollEvent {
            position: gpui::point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.)),
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-250.))),
            ..Default::default()
        }), cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}

async fn seek(h: H, seconds: f64, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let duration = h.update(cx, |app, _, cx| app.playing_music.read(cx).model.duration_sec)?;
    super::standard_player_probe::seek_input(h, (seconds / duration) as f32, true, cx)?;
    super::standard_player_probe::seek_input(h, (seconds / duration) as f32, false, cx)?;
    frames(h, cx).await
}

async fn track(h: H, id: &str, rows: usize, cx: &mut AsyncApp) -> anyhow::Result<()> {
    click(h, id, cx)?;
    frames(h, cx).await?;
    // Native Next requests playback; the paired source fixture retains pause.
    // Pause through the visible transport before comparing a fixed lyric clock.
    if h.update(cx, |app, _, cx| app.playing_music.read(cx).model.is_playing)? {
        click(h, "pb-play-pause", cx)?;
    }
    settle_lyrics(h, rows, cx).await
}

pub(super) fn start(h: H, rt: Arc<TwilightRuntime>, out: PathBuf, done: Arc<Mutex<Option<anyhow::Result<()>>>>, cx: &mut App) {
    cx.set_global(twilight_ui::native_style_scope::NativeStyleAudit::default());
    cx.spawn(async move |cx| {
        let result = async {
            use twilight_core::twilight_media::lyrics::{LyricTrackOverride, LyricSourcePreference};
            let fixture: Value = serde_json::from_slice(&fs::read(std::env::var("TWILIGHT_GPUI_PLAYING_LYRICS_CSS_CASES")?)?)?;
            let mask_only = std::env::var("TWILIGHT_GPUI_PLAYING_LYRICS_CSS_SUBSET").is_ok_and(|v| v == "mask");
            for (id, key) in [("a1", "lrc"), ("a2", "duet"), ("a3", "plain")] {
                let seed = &fixture["seed"][key];
                rt.app().lyrics().set_track_override(id, LyricTrackOverride {
                    source: LyricSourcePreference::Manual,
                    original: seed["original"].as_str().map(str::to_owned),
                    translation: seed["translation"].as_str().map(str::to_owned),
                    romanization: seed["romanization"].as_str().map(str::to_owned),
                    ..Default::default()
                })?;
            }
            rt.app().lyrics().set_display_layers(true, true, true)?;
            rt.app().update_settings(|s| {
                s.online_lyrics_fallback = false;
                s.lyrics_appearance = Some(serde_json::to_value(twilight_pages::playing_music::LyricsAppearanceSettings::default()).unwrap());
            })?;
            let settings = rt.app().settings().snapshot().lyrics_appearance;
            rt.app().playback().set_play_mode(twilight_core::PlaybackOrderMode::Sequential)?;
            rt.app().playback().pause()?; rt.app().playback().set_volume(0.)?; rt.app().playback().seek(12.75)?;
            h.update(cx, |app, _, cx| {
                let entry = rt.app().playback().snapshot().window.and_then(|v| v.current);
                app.sync_live_lyrics(entry.as_ref(), cx);
            })?;
            resize(h, 1264, 727, cx).await?; tone(h, "pureWhite", cx).await?;
            if std::env::var("TWILIGHT_GPUI_PLAYING_LYRICS_CSS_SUBSET").is_ok_and(|s|s=="interlude"){
                return interlude::exercise(h,&rt,&out,cx).await;
            }
            settle_lyrics(h, 10, cx).await?;
            let mut current = String::new(); let mut records: Vec<Value> = Vec::new();
            for source in fixture["records"].as_array().unwrap() {
                let name = source["name"].as_str().unwrap(); let key = source["projectKey"].as_str().unwrap();
                if mask_only && !matches!(name,"baseline"|"authored"|"authored-600"|"restored"|"duet-baseline"|"duet-authored"|"duet-support-ended"|"untimed") { continue; }
                if current != key {
                    apply(h, &rt, serde_json::from_value(fixture["projects"][key].clone())?, cx).await?;
                    current = key.into();
                }
                match name {
                    "row-hover" => move_to(h, Some("pm-lrc-row-3"), cx)?,
                    "seek-18" => { click(h, "pm-lrc-row-3", cx)?; frames(h, cx).await?; anyhow::ensure!((rt.app().playback().snapshot().clock.position - 18.).abs() < 0.01, "lyric click did not seek"); },
                    "browse-away" => wheel(h, cx)?,
                    "browse-returned" => { for _ in 0..22 { frame(h, cx).await?; } },
                    "authored-dark" => tone(h, "dark", cx).await?,
                    "authored-600" => {
                        if mask_only {
                            click(h,"pm-lrc-row-3",cx)?;
                            frames(h,cx).await?;
                            anyhow::ensure!(rt.app().playback().snapshot().clock.position == 18., "mask supplement row click did not reach exact 18");
                        }
                        resize(h, 600, 900, cx).await?; tone(h, "pureWhite", cx).await?;
                    },
                    "restored" => { resize(h, 1264, 727, cx).await?; tone(h, "dark", cx).await?; tone(h, "pureWhite", cx).await?; },
                    "duet-baseline" => { track(h, "pb-next", source["computed"]["selectors"][".lyric-row"].as_array().unwrap().len(), cx).await?; seek(h, source["playback"]["position"].as_f64().unwrap(), cx).await?; },
                    "duet-support-ended" => seek(h, source["playback"]["position"].as_f64().unwrap(), cx).await?,
                    "untimed" => { track(h, "pb-next", 3, cx).await?; },
                    "untimed-no-seek" => { let old = rt.app().playback().snapshot().clock.position; click(h, "pm-lrc-row-0", cx)?; frames(h, cx).await?; anyhow::ensure!((rt.app().playback().snapshot().clock.position - old).abs() < 0.01, "untimed text sought playback"); },
                    "returned-lrc" => { track(h, "pb-prev", 3, cx).await?; track(h, "pb-prev", 10, cx).await?; seek(h, source["playback"]["position"].as_f64().unwrap(), cx).await?; },
                    _ => {}
                }
                if name != "row-hover" { move_to(h, None, cx)?; }
                frames(h, cx).await?;
                let record = capture(h, &out, name, key, cx)?;
                if mask_only { anyhow::ensure!(record["values"]["pm-lyrics-viewport-mask"].is_string(), "viewport mask did not paint"); }
                if mask_only && matches!(name,"authored-600"|"restored") { anyhow::ensure!(record["anchor"]==3,"mask supplement must retain lyric row 3 at 18 seconds"); }
                if matches!(name, "browse-away" | "browse-returned") { anyhow::ensure!((record["clock"]["position"].as_f64().unwrap() - 18.).abs() < 0.01, "wheel changed playback"); }
                records.push(record);
            }
            let row_y = |name: &str| -> anyhow::Result<f64> { let record = records.iter().find(|v| v["name"] == name).unwrap(); let id = format!("pm-lrc-row-{}", record["anchor"]); record["marks"][id][0][1].as_f64().ok_or_else(|| anyhow::anyhow!("missing active row in {name}")) };
            let (anchor,away,returned) = if mask_only { (None,None,None) } else {
                let anchor = row_y("seek-18")?; let away = row_y("browse-away")?; let returned = row_y("browse-returned")?;
                anyhow::ensure!((anchor-away).abs()>10. && (returned-anchor).abs()<2., "browse/recovery failed: {anchor}, {away}, {returned}");
                (Some(anchor),Some(away),Some(returned))
            };
            anyhow::ensure!(rt.app().settings().snapshot().lyrics_appearance == settings, "CSS changed lyric settings");
            h.update(cx, |app, _, cx| app.set_active_tool(Some(TitleBarTool::Appearance), cx))?; frames(h, cx).await?;
            anyhow::ensure!(h.update(cx, |app, _, _| app.shared.lock().unwrap().appearance_workspace.workshop.project.css.clone())? == fixture["projects"]["baseline"]["css"].as_str().unwrap(), "reopen did not retain baseline");
            event(h, Event::WorkshopUninstall, cx).await?;
            h.update(cx, |app, _, cx| app.set_active_tool(None, cx))?; frames(h, cx).await?;
            anyhow::ensure!(cx.update(|cx|cx.global::<ActiveThemeState>().workshop_runtime.is_none()), "uninstall retained lyrics CSS");
            fs::write(out.join("receipt.json"), serde_json::to_vec_pretty(&json!({"completed":true,"hidden":true,"physicalAudio":false,"subset":if mask_only{"mask"}else{"all"},"records":records,"checks":{"stateCount":records.len(),"savedReadback":true,"applied":true,"reopened":true,"uninstalled":true,"timedSeek":if mask_only{None}else{Some(18)},"browseAway":away,"browseAnchor":anchor,"browseReturned":returned,"untimedNoSeek":!mask_only,"settingsUnchanged":true}}))?)?;
            cx.update_window(h.into(), |_, window, _| window.remove_window())?; rt.app().prepare_shutdown()?;
            Ok::<_, anyhow::Error>(())
        }.await;
        if result.is_err() { let _ = capture(h, &out, "failure-playing-lyrics-css", "failure", cx); }
        *done.lock().unwrap() = Some(result); cx.update(|cx| cx.quit());
    }).detach();
}
