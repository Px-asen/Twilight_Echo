//! Exercise the migrated Genre page in a hidden native window with the original
//! renderer's tracks, cover fixtures, saved workshop projects and viewport cases.
use super::*;
use appearance_controller::Event;
use serde_json::Value;
use twilight_core::twilight_db::{library, personal};
use twilight_theme::WorkshopProject;
use twilight_ui::{audit::NativeUiAudit, native_style_scope::NativeStyleAudit};
use twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand;

const CUSTOM: &str = "twilight-echo:user-custom-genres:v1";

async fn draw(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..4 {
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            let audit = cx.global_mut::<NativeUiAudit>();
            audit.elements.clear();
            audit.values.clear();
            cx.global::<NativeStyleAudit>().0.lock().clear();
            w.simulate_next_frame(cx);
            w.refresh();
            w.draw(cx).clear(cx);
            Ok::<_, anyhow::Error>(())
        })??;
        cx.background_executor().timer(Duration::from_millis(60)).await;
    }
    Ok(())
}

fn seed(rt: &TwilightRuntime, tracks: &[Value], out: &Path) -> anyhow::Result<()> {
    let db = rt.app().db();
    let ids = db.read(|c| {
        let mut q = c.prepare("SELECT id FROM tracks")?;
        Ok(q.query_map([], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?)
    })?;
    rt.app().playback().clear_queue()?;
    library::remove_tracks(db, &ids)?;
    let music = out.join("Music");
    fs::create_dir(&music)?;
    let rows = tracks.iter().map(|t| {
        Ok(library::TrackInput {
            id: field(t, "id")?.into(),
            title: field(t, "title")?.into(),
            artist: field(t, "artist")?.into(),
            album: field(t, "album")?.into(),
            album_id: Some(field(t, "albumId")?.into()),
            genre: field(t, "genre")?.into(),
            source: "local".into(),
            file_path: music.join(field(t, "fileName")?).to_string_lossy().into_owned(),
            duration: t["duration"].as_f64().unwrap_or_default(),
            added_at: t["addedAt"].as_i64().unwrap_or_default(),
            // Keep references identical across editions of the fixture. Direct
            // collection covers deduplicate by URL; recent tracks keep their slots.
            cover_ref: t["cover"].as_str().map(str::to_owned),
            sample_rate: Some(48_000),
            bits_per_sample: Some(16),
            codec: "WAV".into(),
            ..Default::default()
        })
    }).collect::<anyhow::Result<Vec<_>>>()?;
    let cue = rows.first().ok_or_else(|| anyhow::anyhow!("missing Genre playback fixture"))?;
    write_silent_wave(Path::new(&cue.file_path), 48_000, 16, cue.duration)?;
    library::upsert_tracks(db, &rows)?;
    rt.app().update_settings(|s| {
        s.library_folders = vec![music.to_string_lossy().into_owned()];
        s.genre_separators = ";".into();
        s.player_bar = Some(json!({"mode":"standard","modeSource":"user","visibility":"visible"}));
    })?;
    let queue = rows.iter().map(|t| twilight_core::twilight_db::queue::QueueInsertItem {
        track_id: t.id.clone(), snapshot_json: None,
    }).collect::<Vec<_>>();
    let playback = rt.app().playback();
    playback.set_volume(0.)?;
    let transport = playback.load_tracks(&queue, 0, twilight_core::PlaybackOrderMode::ListLoop, "library", false)?;
    anyhow::ensure!(transport.clock.track_id == cue.id
        && transport.clock.state == twilight_core::PlaybackTransportState::Paused,
        "Genre fixture did not cue its first track paused: {:?}", transport.clock);
    super::library_css_probe::safe(rt)
}

fn field<'a>(object: &'a Value, key: &str) -> anyhow::Result<&'a str> {
    object[key].as_str().ok_or_else(|| anyhow::anyhow!("Genre fixture is missing {key}"))
}

fn rect(audit: &NativeUiAudit, id: &str) -> anyhow::Result<[f32; 4]> {
    audit.elements.get(id).and_then(|v| v.first()).copied()
        .ok_or_else(|| anyhow::anyhow!("missing native Genre control {id}"))
}

fn move_to(h: H, id: Option<&str>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let position = if let Some(id) = id {
            let [x,y,width,height] = rect(cx.global::<NativeUiAudit>(), id)?;
            gpui::point(px(x + width / 2.), px(y + height / 2.))
        } else {
            gpui::point(px(15.), px(42.))
        };
        w.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
            position, ..Default::default()
        }), cx);
        Ok::<_, anyhow::Error>(())
    })?
}

async fn focus_first(h: H, first: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    move_to(h, None, cx)?;
    cx.update_window(h.into(), |_, w, cx| w.blur(cx))?;
    for _ in 0..45 {
        super::super::lyrics_settings_probe::key(h, "tab", cx)?;
        draw(h, cx).await?;
        if h.update(cx, |_, w, cx| {
            w.last_input_was_keyboard() && cx.global::<NativeUiAudit>().elements
                .contains_key(&format!("collection-focused:{first}"))
        })? {
            return Ok(());
        }
    }
    anyhow::bail!("Tab did not reach the first Genre card");
}

async fn type_text(h: H, id: &str, text: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    click(h, id, cx)?;
    draw(h, cx).await?;
    super::super::lyrics_settings_probe::key(h, "ctrl-a", cx)?;
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        for ch in text.chars() {
            let stroke = gpui::Keystroke {
                key: if ch == ' ' { "space".into() } else { ch.to_string() },
                key_char: Some(ch.to_string()),
                modifiers: Default::default(),
            };
            w.dispatch_keystroke(stroke.clone(), cx);
            w.dispatch_event(gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke: stroke }), cx);
        }
        Ok::<_, anyhow::Error>(())
    })??;
    draw(h, cx).await
}

fn stored(rt: &TwilightRuntime) -> anyhow::Result<Vec<String>> {
    Ok(personal::get_app_kv_domain(rt.app().db(), CUSTOM)?
        .map(|(_, value)| serde_json::from_str(&value)).transpose()?.unwrap_or_default())
}

async fn wait_custom(h: H, name: &str, present: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..40 {
        draw(h, cx).await?;
        if h.update(cx, |app, _, cx| {
            let p = app.local_pages.read(cx);
            !p.genre_custom_busy && p.custom_genres.iter().any(|v| v == name) == present
        })? {
            return Ok(());
        }
    }
    anyhow::bail!("Genre mutation for {name} did not settle; wanted present={present}")
}

async fn set_top(h: H, top: f32, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, cx| app.local_pages.read(cx).genre_scroll
        .set_offset(gpui::point(px(0.), px(-top))))?;
    draw(h, cx).await
}

fn cover_comparison(source: &Value, audit: &NativeUiAudit) -> anyhow::Result<Vec<Value>> {
    let nodes = &source["nodes"];
    let array = |key: &str| nodes[key].as_array().map(Vec::as_slice).unwrap_or_default();
    let cards = array(".genre-card");
    let titles = array(".genre-card-title");
    anyhow::ensure!(cards.len() == titles.len(), "Electron Genre cards are missing titles");
    let mut expected = vec![None; cards.len()];
    for cover in array(".genre-card-bg") {
        let r = &cover["rect"];
        let (x, y) = (r[0].as_f64().unwrap_or_default() + r[2].as_f64().unwrap_or_default() / 2.,
            r[1].as_f64().unwrap_or_default() + r[3].as_f64().unwrap_or_default() / 2.);
        // Source scales around the card center on hover/focus. Pair by center
        // rather than by position in the list, which omits cards without art.
        let mut matches = cards.iter().enumerate().filter(|(_, card)| {
            let r = &card["rect"];
            let at = |i: usize| r[i].as_f64().unwrap_or_default();
            x >= at(0) && x < at(0) + at(2) && y >= at(1) && y < at(1) + at(3)
        });
        let (index, _) = matches.next().ok_or_else(|| anyhow::anyhow!("Electron Genre cover has no parent card"))?;
        anyhow::ensure!(matches.next().is_none() && expected[index].is_none(), "Ambiguous Electron Genre cover");
        anyhow::ensure!(cover["imageLoaded"][0].as_u64().unwrap_or_default() > 0,
            "Electron Genre fixture cover did not load for {}", titles[index]["text"]);
        expected[index] = Some(field(cover, "source")?);
    }
    titles.iter().zip(expected).map(|(title, original)| {
        let title = field(title, "text")?;
        let native = audit.values.get(&format!("genre-cover-loaded:{title}")).map(String::as_str);
        Ok(json!({"card":title, "sourceLoaded":original.is_some(),
            "nativeLoaded":native.is_some(), "match":original == native}))
    }).collect()
}

fn snapshot(
    h: H, out: &Path, name: &str, source: Option<&Value>, cx: &mut AsyncApp,
) -> anyhow::Result<Value> {
    h.update(cx, |app, w, cx| {
        hidden(w)?;
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        let a = cx.global::<NativeUiAudit>();
        let p = app.local_pages.read(cx);
        let order: Vec<String> = a.values.get("genre-card-order")
            .map(|v| serde_json::from_str(v)).transpose()?.unwrap_or_default();
        let bounds = order.iter().map(|v| rect(a, &format!("genre-card-{v}")))
            .collect::<anyhow::Result<Vec<_>>>()?;
        let style_prefix = format!("window:{:?}:", w.window_handle().window_id());
        let lock = cx.global::<NativeStyleAudit>().0.lock();
        let styles = lock.iter().filter_map(|(k,s)| {
            let k = k.strip_prefix(&style_prefix)?;
            ["song-list", "genre-", "title-", "header-right", "search-", "card-grid",
                "empty-", "select", "input"].iter().any(|prefix| k.starts_with(prefix))
                .then(|| (k, json!({"properties":s.properties,"fontPx":s.font_px,
                    "contentSize":s.content_size.map(|v|[v.width,v.height])})))
        }).collect::<std::collections::BTreeMap<_,_>>();
        let marks = a.elements.iter().filter(|(k,_)| k.contains("genre-") || k.starts_with("collection-focused:"))
            .collect::<std::collections::BTreeMap<_,_>>();
        let covers = source.map(|s| cover_comparison(s, a)).transpose()?;
        let result = json!({
            "name":name, "hidden":true,
            "native":{
                "viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],
                "scrollTop":-p.genre_scroll.offset().y.as_f32(), "sort":p.model.genre_sort.key(),
                "order":order, "bounds":bounds, "custom":p.custom_genres, "search":p.model.search_query,
                "activeGenre":p.model.active_genre, "marks":marks, "styles":styles,
                "controls":a.values.iter().filter(|(k,_)|k.contains("genre-")
                    && k.as_str() != "genre-card-order" && !k.starts_with("genre-cover-loaded:"))
                    .collect::<std::collections::BTreeMap<_,_>>()
            },
            "verifiedCovers":covers,
            "source":source.map(|s| json!({
                "viewport":s["viewport"], "queryWidth":s["queryWidth"], "scrollTop":s["scrollTop"], "sort":s["sort"],
                "order":s["nodes"][".genre-card-title"].as_array().into_iter().flatten().map(|v| &v["text"]).collect::<Vec<_>>(),
                "bounds":s["nodes"][".genre-card"].as_array().into_iter().flatten().map(|v| &v["rect"]).collect::<Vec<_>>()
            }))
        });
        fs::write(out.join(format!("{name}.json")), serde_json::to_vec_pretty(&result)?)?;
        Ok(result)
    })?
}

fn verify(record: &Value, differences: &mut Vec<String>) {
    let name = record["name"].as_str().unwrap_or_default();
    let source = &record["source"];
    let native = &record["native"];
    for key in ["sort", "order"] {
        if source[key] != native[key] {
            differences.push(format!("{name}: {key} source={} native={}", source[key], native[key]));
        }
    }
    for cover in record["verifiedCovers"].as_array().into_iter().flatten() {
        if cover["match"] != true {
            differences.push(format!("{name}: decoded cover differs for {}", cover["card"]));
        }
    }
    let (Some(orig), Some(new)) = (source["bounds"].as_array(), native["bounds"].as_array()) else { return };
    // Keep strict geometry evidence on the first row, the responsive layout
    // breakpoint cases, and the last tile (to detect cumulative row drift).
    for i in (0..orig.len().min(new.len())).filter(|i| *i < 3 || *i + 1 == orig.len()) {
        if (0..4).any(|d| (orig[i][d].as_f64().unwrap_or_default()
            - new[i][d].as_f64().unwrap_or_default()).abs() > 5.) {
            differences.push(format!("{name}: card {i} source={} native={}", orig[i], new[i]));
        }
    }
}

async fn style(h: H, value: Event, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, _| push_event(&app.event_queue, AppEvent::AppearanceDomainEvent(value)))?;
    draw(h, cx).await
}

fn write_receipt(
    out: &Path, input: &Path, completed: bool, records: &[Value],
    installed: &[Value], differences: &[String], checks: &Value,
) -> anyhow::Result<()> {
    fs::write(out.join("receipt.json"), serde_json::to_vec_pretty(&json!({
        "completed":completed, "hidden":true, "originalCases":input,
        "records":records, "installed":installed, "differences":differences,
        "checks":checks
    }))?)?;
    Ok(())
}

async fn exercise(h: H, rt: &Arc<TwilightRuntime>, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let input = PathBuf::from(std::env::var("TWILIGHT_GPUI_GENRE_CSS_CASES")?);
    let fixture: Value = serde_json::from_slice(&fs::read(&input)?)?;
    let tracks = fixture["tracks"].as_array().ok_or_else(|| anyhow::anyhow!("missing Genre tracks"))?;
    seed(rt, tracks, out)?;
    let hwnd = h.update(cx, |_, w, _| {
        hidden(w)?;
        Ok::<_, anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)
    })??;
    h.update(cx, |app, _, cx| {
        app.navigate_to_page("genres", cx);
        app.refresh_library(cx);
    })?;
    let mut ready = false;
    for _ in 0..50 {
        draw(h, cx).await?;
        ready = h.update(cx, |app, _, cx| {
            let model = &app.local_pages.read(cx).model;
            model.total_library_tracks == tracks.len() && model.genres.len() == 13
        })?;
        if ready { break; }
    }
    anyhow::ensure!(ready, "Genre route did not load 13 aggregates and {} fixture tracks", tracks.len());
    let mut applied = String::new();
    let mut tone = "";
    let mut records: Vec<Value> = Vec::new();
    let mut installed = Vec::new();
    let mut differences = Vec::new();
    let mut checks = json!({"trackCount":tracks.len(),"separators":rt.app().settings().snapshot().genre_separators});

    for case in fixture["records"].as_array().ok_or_else(|| anyhow::anyhow!("missing Genre cases"))? {
        let name = field(case, "name")?;
        let key = field(case, "projectKey")?;
        if applied != key {
            h.update(cx, |app, _, cx| app.set_active_tool(Some(TitleBarTool::Appearance),cx))?;
            draw(h, cx).await?;
            let project = serde_json::from_value::<WorkshopProject>(fixture["projects"][key].clone())?;
            style(h, Event::WorkshopImported(Ok(project)), cx).await?;
            installed.push(super::home_shelves_css_probe::apply_workshop(h, rt, cx).await?);
            h.update(cx, |app, _, cx| app.set_active_tool(None, cx))?;
            applied = key.into();
        }
        let c = &case["computed"];
        let size = [c["viewport"][0].as_i64().unwrap_or_default() as i32,
            c["viewport"][1].as_i64().unwrap_or_default() as i32];
        super::resize_viewport(h, hwnd, size, cx).await?;
        let next_tone = field(c, "tone")?;
        if tone != next_tone {
            style(h, Event::SettingsCommand(AppearanceSettingsCommand::SetThemeMode(next_tone.into())), cx).await?;
            tone = next_tone;
        }
        cx.update_window(h.into(), |_, w, cx| w.blur(cx))?;
        move_to(h, None, cx)?;
        set_top(h, c["scrollTop"].as_f64().unwrap_or_default() as f32, cx).await?;
        match name {
            "genre-hover" => move_to(h, Some("collection-card-0"), cx)?,
            "genre-focus" => focus_first(h, field(&c["nodes"][".genre-card-title"][0], "text")?, cx).await?,
            "genre-add-open" => click(h, "genres-new-btn", cx)?,
            "genre-custom-added" => {
                type_text(h, "genre-custom-input", "  Night Shelf  ", cx).await?;
                click(h, "genre-custom-add", cx)?;
                wait_custom(h, "Night Shelf", true, cx).await?;
                let saved = stored(rt)?;
                anyhow::ensure!(saved == ["Night Shelf"], "Genre add did not persist its trimmed label: {saved:?}");
                checks["addedReadback"] = json!(saved);
            }
            "genre-custom-remove-ready" => {
                move_to(h, Some("genre-remove-13"), cx)?;
            }
            "genre-custom-removed" => {
                // Keep the center-scrolled card from the last shot while
                // sending native down/up; resetting scroll would hide Remove.
                let previous = records.last().ok_or_else(|| anyhow::anyhow!("missing Remove shot"))?;
                let top = previous["native"]["scrollTop"].as_f64().unwrap_or_default() as f32;
                set_top(h, top, cx).await?;
                move_to(h, Some("genre-remove-13"), cx)?;
                draw(h, cx).await?;
                click(h, "genre-remove-13", cx)?;
                wait_custom(h, "Night Shelf", false, cx).await?;
                anyhow::ensure!(stored(rt)?.is_empty(), "removed genre survived readback");
                anyhow::ensure!(h.update(cx, |app, _, cx| app.local_pages.read(cx).model.active_genre.is_none())?,
                    "clicking Remove also opened Genre detail");
                checks["removedReadback"] = json!([]);
                set_top(h, 0., cx).await?;
            }
            "genre-search-empty" => type_text(h, "genre-search-input", "no-matching-genre", cx).await?,
            "genre-restored" => click(h, "genre-search-clear", cx)?,
            _ if name.starts_with("genre-sort-") => {
                let mode = field(c, "sort")?;
                let index = ["trackCount-desc", "name-asc", "name-desc", "added-newest"].iter()
                    .position(|v| *v == mode).ok_or_else(|| anyhow::anyhow!("invalid Genre sort {mode}"))?;
                click(h, "genre-sort-trigger", cx)?;
                draw(h, cx).await?;
                click(h, &format!("genre-sort-opt-{index}"), cx)?;
            }
            _ => {}
        }
        draw(h, cx).await?;
        let record = snapshot(h, out, name, Some(c), cx)?;
        verify(&record, &mut differences);
        records.push(record);
        write_receipt(out, &input, false, &records, &installed, &differences, &checks)?;
    }

    click(h, "genres-new-btn", cx)?;
    draw(h, cx).await?;
    click(h, "genre-quick-Pop/Rock", cx)?;
    wait_custom(h, "Pop/Rock", true, cx).await?;
    let saved = stored(rt)?;
    anyhow::ensure!(saved == ["Pop/Rock"], "quick add did not persist: {saved:?}");
    checks["quickAddReadback"] = json!(saved);
    click(h, "genre-custom-close", cx)?;
    draw(h, cx).await?;
    records.push(snapshot(h, out, "genre-quick-add", None, cx)?);

    focus_first(h, "Jazz", cx).await?;
    super::super::lyrics_settings_probe::key(h, "enter", cx)?;
    draw(h, cx).await?;
    anyhow::ensure!(h.update(cx, |app, _, cx| app.local_pages.read(cx).model.active_genre.as_deref() == Some("Jazz"))?,
        "keyboard activation did not open Jazz detail");
    checks["keyboardOpened"] = json!("Jazz");
    records.push(snapshot(h, out, "genre-keyboard-detail", None, cx)?);
    write_receipt(out, &input, differences.is_empty(), &records, &installed, &differences, &checks)?;
    anyhow::ensure!(differences.is_empty(), "Genre comparison failed: {}", differences.join("; "));
    Ok(())
}

pub(super) fn start(
    h: H, rt: Arc<TwilightRuntime>, out: PathBuf,
    done: Arc<Mutex<Option<anyhow::Result<()>>>>, cx: &mut App,
) {
    cx.set_global(NativeStyleAudit::default());
    cx.spawn(async move |cx| {
        let result = async {
            exercise(h, &rt, &out, cx).await?;
            h.update(cx, |_, w, _| w.remove_window())?;
            rt.app().prepare_shutdown()?;
            Ok::<_, anyhow::Error>(())
        }.await;
        if let Err(e) = &result {
            let _ = fs::write(out.join("failure.txt"), format!("{e:#}"));
            let _ = snapshot(h, &out, "failure", None, cx);
        }
        *done.lock().unwrap() = Some(result);
        cx.update(|cx| cx.quit());
    }).detach();
}
