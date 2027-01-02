//! In-process desktop navigation on a real, never-shown window. Route visits go through
//! the controls rendered by the shipping shell, not the screenshot-tour state machine.
use super::lyrics_settings_probe::{frame, hidden};
use super::*;
use gpui::AsyncApp;
use serde_json::{Value, json};
use std::path::Path;
use twilight_core::twilight_db as db;

type H = WindowHandle<TwilightDesktopApp>;
const PLUGIN: &str = "com.example.routes-offline";
pub(super) fn init(profile: &Path, io: &tokio::runtime::Runtime) -> anyhow::Result<Arc<TwilightRuntime>> {
    let plugins = profile.join("plugins");
    let plugin = plugins.join(PLUGIN);
    fs::create_dir_all(&plugin)?;
    fs::write(plugin.join("plugin.json"),json!({"id":PLUGIN,"name":"离线试听目录","version":"1.0.0","description":"本地验收音源","author":"QA","license":"MIT","main":"index.mjs","type":["provider"],"permissions":["network","library:read"],"engines":{"twilightEcho":">=0.20.0"},"apiVersion":4}).to_string())?;
    fs::write(
        plugin.join("index.mjs"),
        r#"
const songs=['远山','黎明前','归航','夏夜电台'].map((title,i)=>({id:'offline-'+i,title,artist:'暮色四重奏',album:'山与海',source:'route-catalog',duration:180+i*12}));
const cards=['河畔散步','午后爵士','雨停之后','键盘与弦乐'].map((name,i)=>({id:'collection-'+i,name,title:name,trackCount:4,description:'4 首离线目录曲目',creator:{nickname:'暮色工作室'}}));
export async function activate(ctx){await ctx.twilight.providers.register({id:'route-catalog',name:'离线试听目录',capabilities:['library','playlist','search'],ui:{streamingHome:{requiresLogin:false},streamingSections:[{id:'offline-picks',title:'离线试听',icon:'music-notes',method:'fetchRecommendSongs',requiresLogin:false}]},
 async fetchRecommendSongs(){return songs},async fetchRecommendPlaylists(){return cards},
 async fetchPlaylistCategories(){return {hotTags:['爵士','古典'],groups:[]}},async fetchDiscoveryPlaylists(){return {items:cards,hasMore:false,total:4}},
 async fetchUserLibrary(){return {created:cards,subscribed:[],playlists:cards}},async fetchPlaylistTracks(){return {items:songs,total:4}},
 async searchTracks(){return {tracks:songs,total:songs.length}}});}
"#,
    )?;
    let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(profile, None);
    cfg.bundled_plugins_dir = Some(profile.join("no-bundled-plugins"));
    cfg.auto_activate_bundled_providers = false;
    cfg.plugins_dir = Some(plugins);
    let rt = TwilightRuntime::new(cfg)?;
    io.block_on(async {
        rt.choose_metadata_setup(false).await?;
        rt.plugin_manager().discover_plugins().await?;
        rt.set_plugin_enabled(PLUGIN, true).await?;
        rt.plugin_manager().ensure_plugin_active(PLUGIN).await?;
        Ok::<_, anyhow::Error>(())
    })?;
    rt.app().update_settings(|s| {
        s.onboarding_completed = true;
        s.smtc_enabled = false;
        s.watch_library = false;
        s.online_lyrics_fallback = false;
        s.theme = ThemeMode::Light;
        s.navigation_pages.order = twilight_core::navigation::builtin_navigation_pages()
            .into_iter()
            .map(|p| p.id)
            .collect();
        s.navigation_pages.hidden.clear();
        s.audio_output = twilight_core::tae::OutputBackend::from_wire("bridge-pcm");
        s.audio_device = "48000/2".into();
        s.software_volume = 0.;
    })?;
    let data = [
        ("暮色四重奏", "山与海", "远山", "室内乐"),
        ("暮色四重奏", "山与海", "黎明前", "室内乐"),
        ("岛屿列车", "夜行线", "潮汐", "爵士"),
        ("岛屿列车", "夜行线", "最后一班车", "爵士"),
        ("夏川", "晚安电台", "夏夜电台", "电子"),
        ("夏川", "晚安电台", "归航", "电子"),
    ];
    let mut tracks = Vec::new();
    for (i, (artist, album, title, genre)) in data.iter().enumerate() {
        let file = profile
            .join("music")
            .join(artist)
            .join(album)
            .join(format!("{title}.wav"));
        fs::create_dir_all(file.parent().unwrap())?;
        let pcm = 48_000u32 * 2;
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + pcm).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(48_000u32.to_le_bytes());
        wav.extend(96_000u32.to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(pcm.to_le_bytes());
        wav.resize(44 + pcm as usize, 0);
        fs::write(&file, wav)?;
        tracks.push(db::library::TrackInput {
            id: format!("catalog-local-{i}"),
            artist: artist.to_string(),
            album: album.to_string(),
            title: title.to_string(),
            genre: genre.to_string(),
            duration: 1.,
            codec: "WAV".into(),
            source: "local".into(),
            file_path: file.to_string_lossy().into_owned(),
            sample_rate: Some(48000),
            bits_per_sample: Some(16),
            ..Default::default()
        });
    }
    db::library::upsert_tracks(rt.app().db(), &tracks)?;
    let members = tracks
        .iter()
        .take(3)
        .map(|t| db::personal::PlaylistItemInput {
            entry_id: None,
            track_id: t.id.clone(),
            source: "local".into(),
            file_path: t.file_path.clone(),
            snapshot_json: None,
            added_at: 1,
        })
        .collect::<Vec<_>>();
    db::personal::upsert_playlist(
        rt.app().db(),
        "route-playlist",
        "归途三曲",
        "manual",
        "本地试听选曲",
        None,
        false,
        None,
        None,
        &members,
    )?;
    for t in &tracks[1..3] {
        let dto = json!({"id":t.id,"source":"local","title":t.title,"artist":t.artist,"album":t.album,"duration":1.,"format":"WAV"});
        rt.app().stats().record_playback_event(
            &twilight_core::ListeningEventInput {
                stat_key: t.id.clone(),
                title: t.title.clone(),
                artist: t.artist.clone(),
                day_key: None,
                delta_seconds: 1.,
                delta_plays: 1,
                delta_skips: 0,
                delta_completions: 1,
                played_at_ms: None,
                cover: None,
                cover_source: None,
            },
            "local",
            &t.id,
            Some(&dto.to_string()),
        )?;
    }
    let engine = Arc::new(twilight_core::tae::Engine::new()?);
    rt.app().attach_native_engine(engine.clone())?;
    let out = twilight_core::tae::OutputConfig {
        output: twilight_core::tae::OutputBackend::from_wire("bridge-pcm"),
        device_id: "48000/2".into(),
        ..Default::default()
    };
    engine.set_output_backend(&out.output)?;
    engine.set_output_device(&out.device_id)?;
    engine.set_output_config(&out)?;
    rt.app().playback().apply_output_config(out)?;
    anyhow::ensure!(
        engine.playback_info()?.output_info.actual_backend == "bridge-pcm"
            && rt
                .app()
                .playback()
                .native()
                .unwrap()
                .router
                .committed_config()
                .output
                .as_str()
                == "bridge-pcm"
    );
    let items=tracks.iter().map(|t|db::queue::QueueInsertItem{track_id:t.id.clone(),snapshot_json:None}).collect::<Vec<_>>();
    let paused=rt.app().playback().load_tracks(&items,1,twilight_core::PlaybackOrderMode::ListLoop,"library",false)?;
    anyhow::ensure!(paused.window.as_ref().is_some_and(|w|w.queue.total==6));
    Ok(rt)
}
fn bounds(cx: &mut AsyncApp, id: &str) -> Option<[f32; 4]> {
    cx.update(|cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get(id)
            .and_then(|v| v.iter().copied().find(|b| b[2] > 0. && b[3] > 0.))
    })
}
fn point_click(h: H, p: gpui::Point<gpui::Pixels>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        anyhow::ensure!(
            p.x >= px(0.)
                && p.y >= px(0.)
                && p.x < w.viewport_size().width
                && p.y < w.viewport_size().height,
            "control outside window"
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: p,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                button: gpui::MouseButton::Left,
                position: p,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                button: gpui::MouseButton::Left,
                position: p,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })?
}
pub(super) async fn press(h: H, key: &str, rail: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for attempt in 0..14 {
        let b = bounds(cx, key);
        let y = b.map(|r| r[1] + r[3] / 2.);
        if let (Some(b), Some(y)) = (b, y) {
            if !rail || (54.0..505.).contains(&y) {
                point_click(h, gpui::point(px(b[0] + b[2] / 2.), px(y)), cx)?;
                frame(h, cx).await?;
                return Ok(());
            }
        }
        anyhow::ensure!(rail, "control not rendered: {key}");
        let dir = if y.is_some_and(|n| n < 54.) || y.is_none() && attempt == 0 {
            400.
        } else {
            -240.
        };
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            w.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: gpui::point(px(90.), px(340.)),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(dir))),
                    ..Default::default()
                }),
                cx,
            );
            Ok::<_, anyhow::Error>(())
        })??;
        frame(h, cx).await?;
    }
    anyhow::bail!("control not reachable: {key} {:?}", bounds(cx, key))
}
pub(super) async fn sidebar(h: H, route: &str, cx: &mut AsyncApp) -> anyhow::Result<Vec<String>> {
    let mut actions = Vec::new();
    if !h.update(cx, |v, _, cx| v.shell.read(cx).model.menu_open)? {
        press(h, "tb-menu", false, cx).await?;
        actions.push("tb-menu".into());
    }
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v.shell.read(cx).model.menu_open)?,
        "sidebar did not open"
    );
    let entry = h
        .update(cx, |v, _, cx| {
            v.shell
                .read(cx)
                .model
                .pages
                .iter()
                .find(|e| e.id == route && e.visible)
                .cloned()
        })?
        .ok_or_else(|| anyhow::anyhow!("route is not in the visible sidebar: {route}"))?;
    let target = if let Some(group) = entry.group_id {
        if !h.update(cx, |v, _, cx| {
            v.shell.read(cx).model.expanded_groups.contains(&group)
        })? {
            let key = format!("nav-group-{group}");
            press(h, &key, true, cx).await?;
            actions.push(key);
        }
        format!("nav-child-{route}")
    } else {
        format!("nav-item-{route}")
    };
    press(h, &target, true, cx).await?;
    actions.push(target);
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v.shell.read(cx).model.active_page_id
            == route)?,
        "activation did not select {route}"
    );
    if h.update(cx, |v, _, cx| v.shell.read(cx).model.menu_open)? {
        press(h, "tb-menu", false, cx).await?;
        actions.push("tb-menu".into());
    }
    Ok(actions)
}
fn observation(h: H, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    Ok(h.update(cx,|v,w,cx|{let shell=&v.shell.read(cx).model; let pages=&v.local_pages.read(cx).model;let audit=&cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
        let status=match shell.active_page_id.as_str(){"recent"|"library"=>v.provider_library.read(cx).observed(),"cloud"=>v.cloud_library.read(cx).observed(),"discover"|"streaming-home"=>v.discovery_pages.read(cx).observed(),_=>Value::Null};
        json!({"page":shell.active_page_id,"menuOpen":shell.menu_open,"playingPage":v.shared.lock().unwrap().playing_page_open,"queueOpen":shell.queue.open,"hifiOpen":shell.hifi.open,"taskCenter":v.dialogs_host.read(cx).model.task_center_open,"tool":format!("{:?}",shell.active_tool),"layout":format!("{:?}",pages.route),"section":format!("{:?}",pages.detail_section),"libraryCounts":{"albums":pages.albums.len(),"artists":pages.artists.len(),"playlists":pages.playlists.len()},"domain":status,"runtimeError":v.runtime_error,"dialog":format!("{:?}",v.dialogs_host.read(cx).model.active_dialog),"consent":v.dialogs_host.read(cx).model.metadata_consent.visible,"controls":audit.keys().collect::<Vec<_>>(),"size":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()]})
    })?)
}
fn snap(h: H, out: &Path, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |_, w, _| {
        hidden(w)?;
        w.render_to_image()?.save(out.join(format!("{id}.png")))?;
        Ok::<_, anyhow::Error>(())
    })?
}
/// `live_route_survey <dir> --nova-layouts`: exercise the actual saved-profile and edition paths.
async fn check_nova_layouts(h: H, rt: &TwilightRuntime, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    use twilight_core::FrontendEdition;
    use twilight_theme::{ThemeLibraryDocument, ThemeSelection, ThemeProfileSource};

    let preset = BuiltInThemePresetId::TwilightEchoDefault;
    let mut profile = twilight_theme::get_built_in_theme_preset(preset.as_str()).unwrap().clone();
    profile.id = "user-nova-layout".into();
    profile.source = Some(ThemeProfileSource { kind: "builtin-preset".into(), preset_id: preset });
    profile.overrides.pure_white.insert("color.primary.500".into(), "#10765c".into());
    let user = ThemeSelection::User { id: profile.id.clone() };
    let mut library = ThemeLibraryDocument { profiles: vec![profile], ..Default::default() };
    for (label, selection, edition) in [
        ("default", ThemeSelection::default(), FrontendEdition::Nova),
        ("custom", user.clone(), FrontendEdition::Nova),
        ("classic", user, FrontendEdition::Classic),
    ] {
        library.active_theme = selection.clone();
        twilight_core::settings_backup::save_theme_document(&rt.app().paths().data_dir, &library)?;
        rt.app().update_settings(|s| {
            s.active_theme = selection.clone();
            s.frontend_edition = edition;
        })?;
        h.update(cx, |v, _, cx| {
            v.set_active_tool(None, cx);
            v.hydrate_appearance_from_runtime(cx);
            v.sync_frontend_edition(cx);
            v.sync_shell_chrome(cx);
        })?;
        frame(h, cx).await?;
        anyhow::ensure!(cx.update(|cx| ActiveThemeState::global(cx).selection == selection));
        sidebar(h, "search", cx).await?;
        for (page, marker) in [
            ("search", "search-echo-submit"),
            ("tb-dsp", "dsp-workspace-nova-hero"),
            ("tb-settings", "settings-echo-hero"),
        ] {
            if page != "search" {
                press(h, page, false, cx).await?;
            }
            frame(h, cx).await?;
            snap(h, out, &format!("{label}-{page}"), cx)?;
            let state = observation(h, cx)?;
            let opened = match page {
                "tb-dsp" => state["tool"] == "Some(Dsp)",
                "tb-settings" => state["tool"] == "Some(Settings)",
                _ => state["page"] == "search" && state["tool"] == "None",
            };
            anyhow::ensure!(opened, "{label}: failed to open {page}");
            anyhow::ensure!(bounds(cx, marker).is_some() == (edition == FrontendEdition::Nova),
                "{label}: unexpected layout on {page} ({marker})");
        }
        press(h, "tb-appearance", false, cx).await?;
        frame(h, cx).await?;
        snap(h, out, &format!("{label}-appearance"), cx)?;
        anyhow::ensure!(bounds(cx, "appearance-page-title").is_some());
        anyhow::ensure!(bounds(cx, "appearance-nova-scope").is_some() == (edition == FrontendEdition::Nova),
            "{label}: incorrect Workshop notice");
    }
    check_workshop_scope(h, rt, out, cx).await
}

async fn check_workshop_scope(h: H, rt: &TwilightRuntime, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    use appearance_controller::Event;
    use twilight_core::FrontendEdition;
    use twilight_core::twilight_media::lyrics::{LyricSourcePreference, LyricTrackOverride};
    use twilight_ui::native_style_scope::NativeStyleAudit;

    rt.app().update_settings(|s| s.frontend_edition = FrontendEdition::Nova)?;
    rt.app().lyrics().set_track_override("catalog-local-1", LyricTrackOverride {
        source: LyricSourcePreference::Manual,
        original: Some("[00:00.00]黎明前的天空\n[00:00.40]远山渐渐亮起来\n[00:00.80]又是新的一天".into()),
        ..Default::default()
    })?;
    let mut project = twilight_theme::WorkshopProject::new("ws-scope", "Scope", None);
    project.css = ":root { --te-app-bg: #cff0d0 !important; }
        .app-shell .playing-music { --scope-test: playing; }
        .playing-music .lyric-row { --scope-test: lyric; }
        .player-bar-shell { --scope-test: bar; }".into();
    h.update(cx, |v, _, cx| {
        cx.set_global(NativeStyleAudit::default());
        v.sync_shell_chrome(cx);
        v.handle_appearance_domain_event(Event::WorkshopImported(Ok(project)), cx);
    })?;
    frame(h, cx).await?;
    snap(h, out, "nova-workshop", cx)?;
    anyhow::ensure!(bounds(cx, "appearance-nova-scope").is_some());
    h.update(cx, |v, _, cx| v.handle_appearance_domain_event(Event::WorkshopApply, cx))?;
    for _ in 0..40 {
        frame(h, cx).await?;
        if !h.update(cx, |v, _, _| v.workshop_package_pending())? { break; }
    }
    let error = h.update(cx, |v, _, _| v.shared.lock().unwrap().appearance_workspace.source_error.clone())?;
    let installed = rt.app().settings().snapshot().active_theme;
    anyhow::ensure!(appearance_controller::load_selected_workshop(&rt.app().paths().data_dir, &installed).is_some(),
        "Workshop application failed: {error} ({installed:?})");
    anyhow::ensure!(cx.update(|cx| {
        let theme = ActiveThemeState::global(cx);
        theme.selection == installed && theme.supports_nova_layout() && theme.playback_theme().workshop_runtime.is_some()
    }), "Workshop scope incorrect immediately after Apply");
    h.update(cx, |v, _, cx| {
        v.set_active_tool(None, cx);
        v.hydrate_appearance_from_runtime(cx);
        let current = rt.app().playback().snapshot().window.and_then(|w| w.current);
        v.sync_live_lyrics(current.as_ref(), cx);
        cx.global::<NativeStyleAudit>().0.lock().clear();
    })?;
    frame(h, cx).await?;
    sidebar(h, "search", cx).await?;
    frame(h, cx).await?;
    snap(h, out, "workshop-search", cx)?;
    anyhow::ensure!(bounds(cx, "search-echo-submit").is_some(), "Workshop replaced Nova Search");
    let bar = h.update(cx, |_, w, cx| cx.global::<NativeStyleAudit>().for_window(w, "player-bar-shell"))?;
    anyhow::ensure!(bar.as_ref().and_then(|s| s.variables.get("--scope-test")).is_some_and(|v| v.trim() == "bar"), "missing shared bar CSS");
    press(h, "pb-cover", false, cx).await?;
    frame(h, cx).await?;
    snap(h, out, "workshop-playing", cx)?;
    for (selector, expected) in [("playing-music.", "playing"), ("lyric-row", "lyric")] {
        anyhow::ensure!(cx.update(|cx| cx.global::<NativeStyleAudit>().0.lock().iter().any(|(key, style)| {
            key.starts_with(selector) && style.variables.get("--scope-test").is_some_and(|v| v.trim() == expected)
        })), "missing shared {expected} CSS");
    }
    h.update(cx, |v, _, cx| v.set_playing_page_open(false, cx))?;
    for (edition, name) in [(FrontendEdition::Classic, "classic"), (FrontendEdition::Nova, "nova")] {
        rt.app().update_settings(|s| s.frontend_edition = edition)?;
        h.update(cx, |v, _, cx| v.sync_shell_chrome(cx))?;
        frame(h, cx).await?;
        let classic = edition == FrontendEdition::Classic;
        anyhow::ensure!(cx.update(|cx| {
            let t = ActiveThemeState::global(cx);
            t.selection == installed && t.workshop_runtime.is_some() == classic
                && t.playback_theme().workshop_runtime.is_some()
                && (t.runtime.tokens["surface.app"] == "#cff0d0") == classic
        }), "{name}: wrong workshop scope after edition switch");
        press(h, "tb-dsp", false, cx).await?;
        frame(h, cx).await?;
        snap(h, out, &format!("workshop-{name}-dsp"), cx)?;
        anyhow::ensure!(bounds(cx, "dsp-workspace-nova-hero").is_some() != classic, "{name}: wrong DSP layout");
        h.update(cx, |v, _, cx| v.set_active_tool(None, cx))?;
        frame(h, cx).await?;
    }
    Ok(())
}

pub fn run_nova_layouts(out: PathBuf) -> anyhow::Result<()> {
    survey(out, Scenario::Layouts)
}

pub fn run(out: PathBuf) -> anyhow::Result<()> {
    survey(out, Scenario::Routes)
}

pub fn run_playlist_origin(out: PathBuf) -> anyhow::Result<()> {
    survey(out, Scenario::PlaylistOrigin)
}

pub fn run_progress_caps(out: PathBuf) -> anyhow::Result<()> {
    survey(out, Scenario::ProgressCaps)
}

enum Scenario { Routes, Layouts, PlaylistOrigin, ProgressCaps }

async fn check_progress_caps(h: H, rt: &TwilightRuntime, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    super::navigation_motion_probe::resize(h, 1264., 900., cx).await?;
    let album: String = rt.app().db().read(|conn| {
        Ok(conn.query_row("SELECT album_key FROM tracks WHERE id='catalog-local-1'", [], |row| row.get(0))?)
    })?;
    h.update(cx, |app, _, cx| {
        app.navigate_to_page("albums", cx);
        app.handle_local_action(LocalPagesAction::OpenAlbum(album), cx);
    })?;
    let ready = |app: &TwilightDesktopApp, cx: &App| {
        let pages = app.local_pages.read(cx);
        pages.model.detail_section == LibraryDetailSection::AlbumDetail
            && pages.library_rows.as_ref().is_some_and(|r| r.total == 2)
    };
    for _ in 0..20 {
        frame(h, cx).await?;
        if h.update(cx, |app, _, cx| ready(app, cx))? { break; }
    }
    anyhow::ensure!(h.update(cx, |app, _, cx| ready(app, cx))?, "test album did not load");
    for _ in 0..8 { frame(h, cx).await?; }
    // The offline fixture has one-second tracks. Pause so the same few pixels
    // remain visible across the album ribbon, player bar and Apple layout.
    for page in ["album", "apple"] {
        if page == "apple" {
            h.update(cx, |app, _, cx| {
                app.set_playing_layout(twilight_core::NowPlayingLayout::AppleMusic, cx);
                app.set_playing_page_open(true, cx);
            })?;
        }
        for (label, pos) in [("start", 0.), ("short", 0.005), ("near-end", 0.995)] {
            rt.app().playback().seek(pos)?;
            h.update(cx, |app, _, cx| app.refresh_playback(rt, cx))?;
            for _ in 0..4 { frame(h, cx).await?; }
            snap(h, out, &format!("{page}-{label}"), cx)?;
        }
    }
    Ok(())
}

async fn check_playlist_origin(h: H, rt: &TwilightRuntime, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    use db::queue::{QueueInsertItem, QueueOrder, create_library_queue};
    use twilight_core::{NowPlayingLayout, PlaybackOrderMode};
    let bind = |metadata: Option<&str>| {
        let queue = create_library_queue(
            rt.app().db(), None, &[QueueInsertItem { track_id: "catalog-local-0".into(), snapshot_json: None }],
            QueueOrder::Original, None, Some(0), if metadata.is_some() { "streaming" } else { "library" }, metadata,
        )?;
        rt.app().playback().bind_queue(&queue.id, PlaybackOrderMode::Sequential, false, 0.005)?;
        Ok::<_, anyhow::Error>(queue.id)
    };
    let queue = bind(Some(r#"{"providerId":"route-catalog","playlistId":"collection-2"}"#))?;
    for (layout, button) in [(NowPlayingLayout::Classic, "pm-source-playlist"), (NowPlayingLayout::AppleMusic, "apple-source-playlist")] {
        h.update(cx, |app, _, cx| {
            app.navigate_to_page("albums", cx);
            app.refresh_playback(rt, cx);
            app.set_playing_layout(layout, cx);
            app.set_playing_page_open(true, cx);
        })?;
        for _ in 0..8 { frame(h, cx).await?; }
        snap(h, out, button, cx)?;
        press(h, button, false, cx).await?;
        for _ in 0..50 {
            frame(h, cx).await?;
            let state = observation(h, cx)?;
            if state["domain"]["count"] == 4 && state["domain"]["busy"] == false { break; }
        }
        let state = observation(h, cx)?;
        anyhow::ensure!(state["page"] == "library" && state["playingPage"] == false
            && state["domain"]["provider"] == "route-catalog" && state["domain"]["detail"] == "collection-2"
            && state["domain"]["count"] == 4, "{button}: {state}");
        anyhow::ensure!(rt.app().playback().snapshot().window.unwrap().queue.id == queue);
        snap(h, out, "origin-detail", cx)?;
    }
    bind(None)?;
    h.update(cx, |app, _, cx| {
        app.refresh_playback(rt, cx);
        anyhow::ensure!(app.playing_music.read(cx).stage.playlist_origin.is_none());
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}

fn survey(out: PathBuf, scenario: Scenario) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let tmp = tempfile::tempdir()?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", tmp.path());
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let io = tokio::runtime::Runtime::new()?;
    let rt = init(tmp.path(), &io)?;
    let shutdown_runtime = rt.clone();
    let result = Arc::new(Mutex::new(None));
    let ret = result.clone();
    gpui_platform::application().run(move|cx|{
        gpui_tokio::init(cx);cx.set_quit_mode(gpui::QuitMode::Explicit);crate::fonts::register_bundled_fonts(cx).unwrap();cx.set_global(twilight_ui::audit::NativeUiAudit::default());SessionContext::new(Some(rt.clone()),None,Default::default()).publish_initialized_registry(cx);
        cx.spawn(async move|cx|{let done=async{
            let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;o.window_bounds=Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(gpui::point(px(0.),px(0.)),gpui::size(px(1264.),px(727.)))));cx.open_window_sync(o,|w,cx|cx.new(|cx|TwilightDesktopApp::new(None,w,cx)))})?;
            frame(h,cx).await?;
            if matches!(scenario, Scenario::ProgressCaps) {
                return check_progress_caps(h, &rt, &out, cx).await;
            }
            if matches!(scenario, Scenario::PlaylistOrigin) {
                return check_playlist_origin(h, &rt, &out, cx).await;
            }
            if matches!(scenario, Scenario::Layouts) {
                return check_nova_layouts(h, &rt, &out, cx).await;
            }
            let mut observations=Vec::new();
            for id in ["local-home","albums","artists","playlists","genres","recent","search","streaming-home","discover","library","cloud","radio","network","pb-queue","pb-hifi","tb-zones","pb-cover","tb-dsp","tb-appearance","tb-plugins","tb-settings","tb-notifications"] {
                let nav=if id.starts_with("tb-") || id.starts_with("pb-"){
                    match press(h,id,false,cx).await{Ok(())=>Ok(vec![id.into()]),Err(e)=>Err(e)}
                }else{sidebar(h,id,cx).await};
                for _ in 0..6 {frame(h,cx).await?;let o=observation(h,cx)?;if !o["domain"]["busy"].as_bool().unwrap_or(false){break}}
                let state=observation(h,cx)?;
                let check=match id {
                  "tb-zones"=>state["tool"]=="Some(Zones)"&&state["hifiOpen"]==false,"tb-dsp"=>state["tool"]=="Some(Dsp)","tb-appearance"=>state["tool"]=="Some(Appearance)","tb-plugins"=>state["tool"]=="Some(Plugins)","tb-settings"=>state["tool"]=="Some(Settings)",
                  "tb-notifications"=>state["taskCenter"]==true,"pb-queue"=>state["queueOpen"]==true,"pb-hifi"=>state["hifiOpen"]==true,"pb-cover"=>state["playingPage"]==true,_=>state["page"]==id,
                };
                let nav=if nav.is_ok()&&!check {Err(anyhow::anyhow!("rendered control did not reach {id}"))}else{nav};

                snap(h,&out,id,cx)?;
                observations.push(json!({"id":id,"input":nav.as_ref().ok(),"navigationError":nav.err().map(|e|e.to_string()),"state":state,"image":format!("{id}.png")}));
                fs::write(out.join("routes.json"),serde_json::to_vec_pretty(&observations)?)?;
                if id=="pb-cover" && state["playingPage"]==true {let _=press(h,"tb-back",false,cx).await;}
                if (id=="pb-queue"&&state["queueOpen"]==true){let _=press(h,id,false,cx).await;}

            }
            Ok::<_,anyhow::Error>(())
        }.await;let _=rt.app().prepare_shutdown();*result.lock().unwrap()=Some(done);cx.update(|c|c.quit());}).detach();
    });
    io.block_on(shutdown_runtime.shutdown_async())?;
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("route survey did not finish"))?
}
