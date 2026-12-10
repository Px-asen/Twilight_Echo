//! Real default local-dashboard control flow, using a cropped non-square jacket, an isolated local queue and silent Bridge.
use super::*;
use twilight_core::twilight_db::library;
use twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand;
pub(super) fn setup(rt: &TwilightRuntime, dark: bool) -> anyhow::Result<()> {
    let root = rt.app().paths().cover_cache_dir.clone();
    fs::create_dir_all(&root)?;
    fs::write(
        root.join("record-test.png"),
        include_bytes!("../../../scripts/fixtures/local-record-jacket.png"),
    )?;
    library::patch_track(
        rt.app().db(),
        "a2",
        &library::TrackPatch {
            cover_ref: Some(Some("cover://record-test.png".into())),
            ..Default::default()
        },
    )?;
    rt.app().update_settings(|s| {
        s.theme = if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        s.motion_preference = twilight_core::MotionPreference::Full;
        s.player_bar = Some(json!({"mode":"standard","modeSource":"user","visibility":"hidden"}));
    })?;
    Ok(())
}
fn pointer(h: H, x: f32, y: f32, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, c| {
        hidden(w)?;
        w.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: gpui::point(px(x), px(y)),
                ..Default::default()
            }),
            c,
        );
        Ok::<_, anyhow::Error>(())
    })?
}
async fn settle(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.background_executor()
        .timer(Duration::from_millis(600))
        .await;
    frame(h, cx).await
}
pub(super) async fn exercise(
    h: H,
    out: &Path,
    rt: &TwilightRuntime,
    dark: bool,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let press = super::super::lyrics_settings_probe::click;
    let native = rt.app().playback().native().unwrap();
    anyhow::ensure!(native.engine.playback_info()?.output_info.actual_backend == "bridge-pcm");
    let started = std::time::Instant::now();
    let shot = |n: &str, cx: &mut AsyncApp| -> anyhow::Result<()> {
        cx.update_window(h.into(), |_, w, c| {
            let a = c.global_mut::<twilight_ui::audit::NativeUiAudit>();
            a.elements.remove("home-record-motion");
            a.elements.remove("home-record-layers");
            w.refresh();
            w.draw(c).clear(c);
        })?;
        let state = snapshot(h, out, n, cx)?;
        let s = rt.app().playback().snapshot();
        let w = s.window.unwrap();
        let t = w.current.as_ref().map(|r| r.track_id.clone());
        let model_art = if let Some(id) = &t {
            library::get_track_by_id(rt.app().db(), id)?.and_then(|v| v.cover_ref)
        } else {
            None
        };
        fs::write(
            out.join(format!("{n}-record.json")),
            serde_json::to_vec_pretty(
                &json!({"millis":started.elapsed().as_millis(),"id":t,"index":w.queue.index,"total":w.queue.total,"transport":s.clock.state,"cover":model_art,"viewport":state["viewport"],"tone":state["tone"],"art":state["controls"]["home-record-layers"],"motion":state["controls"]["home-record-motion"]}),
            )?,
        )?;
        Ok(())
    };
    pointer(h, 1205., 65., cx)?;
    settle(h, cx).await?;
    wait_jacket(h, cx).await?;
    shot(
        if dark {
            "02-dark-empty"
        } else {
            "01-light-empty"
        },
        cx,
    )?;
    if dark {
        return Ok(());
    }
    press(h, "home-hero-next", cx)?;
    pointer(h, 1205., 65., cx)?;
    settle(h, cx).await?;
    anyhow::ensure!(rt.app().playback().snapshot().clock.track_id == "a2");
    anyhow::ensure!(
        rt.app().playback().snapshot().clock.state
            == twilight_core::playback::PlaybackTransportState::Playing
    );
    press(h, "home-hero-play", cx)?;
    pointer(h, 1205., 65., cx)?;
    settle(h, cx).await?;
    wait_jacket(h, cx).await?;
    shot("03-printed", cx)?;
    pointer(h, 860., 315., cx)?;
    settle(h, cx).await?;
    shot("04-hover", cx)?;
    pointer(h, 1205., 65., cx)?;
    settle(h, cx).await?;
    press(h, "home-hero-play", cx)?;
    pointer(h, 1205., 65., cx)?;
    settle(h, cx).await?;
    anyhow::ensure!(
        rt.app().playback().snapshot().clock.state
            == twilight_core::playback::PlaybackTransportState::Playing,
        "hero play failed"
    );
    shot("05-playing", cx)?;
    cx.background_executor()
        .timer(Duration::from_millis(1510))
        .await;
    frame(h, cx).await?;
    shot("06-turn", cx)?;
    h.update(cx, |app, _, c| {
        app.handle_appearance_domain_event(
            super::super::appearance_controller::Event::SettingsCommand(
                AppearanceSettingsCommand::SetMotionPreference("reduced".into()),
            ),
            c,
        )
    })?;
    settle(h, cx).await?;
    shot("07-reduced", cx)?;
    cx.background_executor()
        .timer(Duration::from_millis(900))
        .await;
    frame(h, cx).await?;
    shot("07-reduced-still", cx)?;
    h.update(cx, |app, _, c| {
        app.handle_appearance_domain_event(
            super::super::appearance_controller::Event::SettingsCommand(
                AppearanceSettingsCommand::SetMotionPreference("full".into()),
            ),
            c,
        )
    })?;
    press(h, "home-hero-play", cx)?;
    pointer(h, 1205., 65., cx)?;
    settle(h, cx).await?;
    shot("08-paused", cx)?;
    press(h, "home-hero-prev", cx)?;
    pointer(h, 1205., 65., cx)?;
    settle(h, cx).await?;
    shot("09-previous", cx)?;
    anyhow::ensure!(rt.app().playback().snapshot().clock.track_id == "a1");
    press(h, "home-hero-play", cx)?;
    pointer(h, 1205., 65., cx)?;
    settle(h, cx).await?;
    let handle = h.update(cx, |_, w, _| {
        crate::capture::extract_window_hwnd(w).unwrap().0 as usize
    })?;
    for (width, n) in [(790, "10-compact"), (585, "11-narrow")] {
        cx.background_executor()
            .spawn(async move {
                super::super::settings_navigation_probe::size_hidden(handle, width, 727)
            })
            .await?;
        pointer(h, 12., 42., cx)?;
        settle(h, cx).await?;
        shot(n, cx)?;
    }
    Ok(())
}

async fn wait_jacket(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let until = std::time::Instant::now() + Duration::from_secs(18);
    loop {
        frame(h, cx).await?;
        if h.update(cx, |_, _, c| {
            c.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get("home-record-motion")
                .is_some_and(|b| b.get(1).is_some_and(|v| v[0] == 1.))
        })? {
            return Ok(());
        }
        anyhow::ensure!(
            std::time::Instant::now() < until,
            "record sleeve did not load"
        );
    }
}
