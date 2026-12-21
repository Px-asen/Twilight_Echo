#[path = "home_echo_probe.rs"]
mod echo_probe;
#[path = "home_transport_probe.rs"]
mod hero_probe;
#[path = "online_dashboard_probe.rs"]
mod online_probe;
#[path = "local_record_probe.rs"]
mod record_probe;
#[path = "home_shelves_probe.rs"]
mod shelves_probe;
#[path = "song_echo_probe.rs"]
mod songs_probe;
#[path = "stream_echo_probe.rs"]
mod stream_probe;
use super::lyrics_settings_probe::{frame, hidden, key};
use super::*;
use gpui::AsyncApp;
use serde_json::{Value, json};
use std::path::Path;
use twilight_core::HomePageMode;
type H = WindowHandle<TwilightDesktopApp>;
fn snapshot(h: H, out: &Path, n: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    cx.update_window(h.into(), |_, window, cx| {
        hidden(window)?;
        window.refresh();
        window.draw(cx).clear(cx);
        Ok::<_, anyhow::Error>(())
    })??;
    h.update(cx,|v,w,cx|{hidden(w)?;let sh=v.shell.read(cx);let rt=v.runtime.as_ref().unwrap();let lp=&v.local_pages.read(cx).model;let s=rt.app().settings().snapshot();
  let scan=rt.app().scan_service().snapshot();
  let state=json!({"active":sh.model.active_page_id,"tool":format!("{:?}",sh.model.active_tool),"canBack":sh.model.can_go_back,"menu":sh.model.menu_open,"groups":sh.model.expanded_groups,"focus":sh.sidebar_focus.focused(w),
   "section":format!("{:?}",v.shared.lock().unwrap().settings_workspace.active_section),"count":lp.total_library_tracks,"mode":lp.home_page_mode,"variant":format!("{:?}",twilight_pages::local_pages::resolve_home_variant(lp.home_page_mode,lp.total_library_tracks,lp.preset_id)),
   "tone":s.theme,"folders":s.library_folders,"scan":scan,"homeShelves":lp.home_shelves,"locator":v.local_pages.read(cx).home_scroll_observation(),"controls":cx.global::<twilight_ui::audit::NativeUiAudit>().elements,"current":sh.model.playback.track_id,"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()]});
  fs::write(out.join(format!("{n}.json")),serde_json::to_vec_pretty(&state)?)?;w.render_to_image()?.save(out.join(format!("{n}.png")))?;Ok(state)
 })?
}
pub fn run(out: PathBuf, stage: &str) -> anyhow::Result<()> {
    if stage.starts_with("echo-") {
        return echo_probe::run(out, stage);
    }
    if stage.starts_with("stream-") {
        return stream_probe::run(out, stage);
    }
    if stage.starts_with("songs-") || stage.starts_with("shelves-") {
        return songs_probe::run(out, stage);
    }
    let stage = stage.to_owned();
    let populated = matches!(
        stage.as_str(),
        "library" | "shelves" | "record-light" | "record-dark"
    ) || hero_probe::visibility(&stage).is_some();
    let official = cfg!(feature = "official-provider-tests") && stage == "official-online";
    anyhow::ensure!(
        populated
            || official
            || matches!(
                stage.as_str(),
                "empty-local" | "empty-auto" | "empty-online"
            )
    );
    fs::create_dir_all(&out)?;
    let dir = tempfile::tempdir_in(&out)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", dir.path());
        std::env::set_var("TWILIGHT_GPUI_VISUAL_DATE", "2026-11-25T14:30:00+08:00");
        std::env::set_var("TWILIGHT_GPUI_VISUAL_FRAME_SECONDS", "0");
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let io = tokio::runtime::Runtime::new()?;
    let rt = if populated {
        super::builtins_probe::init(dir.path(), ThemeMode::Light, false, &io)?
    } else {
        let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(dir.path(), None);
        cfg.auto_activate_bundled_providers = false;
        cfg.bundled_plugins_dir = Some(dir.path().join("absent"));
        if stage == "empty-online" {
            online_probe::setup(&mut cfg, dir.path(), &io)?;
        }
        #[cfg(feature = "official-provider-tests")]
        if official {
            online_probe::setup_official(&mut cfg, dir.path())?;
        }
        let rt = TwilightRuntime::new(cfg)?;
        io.block_on(rt.choose_metadata_setup(false))?;
        rt.app().update_settings(|s| {
            s.onboarding_completed = true;
            s.theme = ThemeMode::Dark;
            s.home_page_mode = if stage == "empty-local" {
                HomePageMode::Local
            } else {
                HomePageMode::Auto
            };
            s.watch_library = false;
            s.smtc_enabled = false;
            s.online_lyrics_fallback = false;
            s.software_volume = 0.;
            s.audio_output = twilight_core::tae::OutputBackend::from_wire("bridge-pcm");
            s.audio_device = "48000/2".into();
        })?;
        if stage == "empty-online" {
            io.block_on(async {
                rt.initialize_async().await?;
                rt.set_plugin_enabled("com.example.meridian", true).await
            })?;
        }
        #[cfg(feature = "official-provider-tests")]
        if official {
            io.block_on(online_probe::activate_official(&rt))?;
        }
        rt
    };
    if let Some(visibility) = hero_probe::visibility(&stage) {
        rt.app().update_settings(|s|s.player_bar=Some(json!({"mode":if stage=="hero-auto"{"mini"}else{"standard"},"modeSource":"user","visibility":visibility})))?;
        if stage == "hero-inactive" {
            rt.app().playback().clear_queue()?;
        }
    }
    if stage.starts_with("record-") {
        record_probe::setup(&rt, stage == "record-dark")?;
    }
    if stage == "shelves" {
        shelves_probe::pause_a12(&rt)?;
    }
    let ret = Arc::new(Mutex::new(None));
    let done = ret.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        SessionContext::new(Some(rt.clone()), None, Default::default()).publish(cx);
        cx.spawn(async move |cx| {
            let job = async {
                let h = cx.update(|cx| {
                    let mut o = main_window_options(cx);
                    // The shipping main window has a 760px minimum; the isolated responsive
                    // test also exercises a 519px dashboard container without changing that policy.
                    if stage.starts_with("record-") {
                        o.window_min_size = Some(gpui::size(px(470.), px(500.)));
                    }
                    o.show = false;
                    o.focus = false;
                    o.window_bounds = Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(
                        gpui::point(px(0.), px(0.)),
                        gpui::size(px(1264.), px(727.)),
                    )));
                    cx.open_window_sync(o, |w, cx| {
                        cx.new(|cx| TwilightDesktopApp::new(None, w, cx))
                    })
                })?;
                frame(h, cx).await?;
                if stage.starts_with("record-") {
                    return record_probe::exercise(h, &out, &rt, stage == "record-dark", cx).await;
                }
                if hero_probe::visibility(&stage).is_some() {
                    return hero_probe::exercise(h, &out, &rt, &stage, cx).await;
                }
                if stage == "empty-online" {
                    return online_probe::exercise(h, &out, &rt, cx).await;
                }
                #[cfg(feature = "official-provider-tests")]
                if official {
                    return online_probe::exercise_official(h, &out, &rt, cx).await;
                }
                let name = match stage.as_str() {
                    "empty-local" => "00-empty-local",
                    "empty-auto" => "00-empty-auto",
                    "shelves" => "04-initial",
                    _ => "02-light",
                };
                let initial = snapshot(h, &out, name, cx)?;
                anyhow::ensure!(
                    initial["count"] == if populated { 12 } else { 0 },
                    "boot count or route wrong: {initial}"
                );
                if stage == "shelves" {
                    return shelves_probe::exercise(h, &out, &rt, cx).await;
                }
                if stage == "empty-local" {
                    anyhow::ensure!(initial["variant"] == "LocalHome");
                    super::live_route_probe::press(h, "home-empty-import", false, cx).await?;
                    frame(h, cx).await?;
                    let settings = snapshot(h, &out, "00-library-settings", cx)?;
                    anyhow::ensure!(
                        settings["tool"].as_str().unwrap_or("").contains("Settings")
                            && settings["section"] == "Library"
                            && settings["folders"] == initial["folders"]
                            && settings["scan"] == initial["scan"],
                        "CTA changed library or failed to open library section: {settings}"
                    );
                    key(h, "escape", cx)?;
                    frame(h, cx).await?;
                    let landed = snapshot(h, &out, "00-return", cx)?;
                    anyhow::ensure!(
                        landed["tool"] == "None" && landed["active"] == initial["active"]
                    );
                } else if stage == "empty-auto" {
                    anyhow::ensure!(initial["variant"] == "OnlineHome", "{}", initial["variant"]);
                } else {
                    anyhow::ensure!(
                        initial["variant"] == "LocalHome" && initial["current"] == "a1",
                        "{initial}"
                    );
                    super::live_route_probe::press(h, "tb-menu", false, cx).await?;
                    let expanded = snapshot(h, &out, "03-sidebar", cx)?;
                    anyhow::ensure!(expanded["menu"] == true);
                    let group = h.update(cx, |v, _, cx| {
                        v.shell
                            .read(cx)
                            .model
                            .pages
                            .iter()
                            .find(|p| p.id == "albums")
                            .and_then(|p| p.group_id.clone())
                            .unwrap()
                    })?;
                    if !h.update(cx, |v, _, cx| {
                        v.shell.read(cx).model.expanded_groups.contains(&group)
                    })? {
                        super::live_route_probe::press(h, &format!("nav-group-{group}"), false, cx)
                            .await?;
                    }
                    super::live_route_probe::press(h, "nav-child-albums", true, cx).await?;
                    frame(h, cx).await?;
                    let album = snapshot(h, &out, "03-albums", cx)?;
                    anyhow::ensure!(
                        album["active"] == "albums" && album["focus"] == "nav-child-albums"
                    );
                    key(h, "escape", cx)?;
                    frame(h, cx).await?;
                    let root = snapshot(h, &out, "03-root-escape", cx)?;
                    anyhow::ensure!(
                        root["active"] == "albums"
                            && root["menu"] == true
                            && root["focus"] == "nav-child-albums",
                        "sidebar root must not gain a return history: {root}"
                    );
                    super::live_route_probe::press(h, "nav-item-local-home", true, cx).await?;
                    frame(h, cx).await?;
                    let home = snapshot(h, &out, "03-return", cx)?;
                    anyhow::ensure!(home["active"] == "local-home");
                    let group = h.update(cx, |v, _, cx| {
                        v.shell
                            .read(cx)
                            .model
                            .pages
                            .iter()
                            .find(|p| p.id == "albums")
                            .and_then(|p| p.group_id.clone())
                            .unwrap()
                    })?;
                    let header = format!("nav-group-{group}");
                    super::live_route_probe::press(h, &header, false, cx).await?;
                    key(h, "right", cx)?;
                    frame(h, cx).await?;
                    let first = snapshot(h, &out, "03-first-child", cx)?;
                    key(h, "left", cx)?;
                    frame(h, cx).await?;
                    let toggle = snapshot(h, &out, "03-focus-return", cx)?;
                    anyhow::ensure!(
                        first["focus"] == "nav-child-allSongs" && toggle["focus"] == header,
                        "wrong keyboard return: {} -> {}",
                        first["focus"],
                        toggle["focus"]
                    );
                }
                Ok::<_, anyhow::Error>(())
            }
            .await;
            let job = if official || stage == "empty-online" {
                let shutdown =
                    gpui_tokio::Tokio::spawn(cx, async move { rt.shutdown_async().await });
                job.and(
                    shutdown
                        .await
                        .map_err(anyhow::Error::from)
                        .and_then(|r| Ok(r?)),
                )
            } else {
                job
            };
            *done.lock().unwrap() = Some(job);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("incomplete home verification"))?
}
