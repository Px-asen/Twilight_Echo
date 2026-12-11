use super::super::lyrics_settings_probe::key;
use super::*;

use twilight_ui::workspaces::appearance_workspace::{AppearancePartId, AppearanceWorkspaceTab};
fn gesture(h: H, id: &str, f: f32, vertical: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let b = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get(id)
            .and_then(|v| v.first())
            .ok_or_else(|| anyhow::anyhow!("no control: {id}"))?;
        let pos = gpui::point(
            gpui::px(b[0] + b[2] * if vertical { 0.5 } else { f }),
            gpui::px(b[1] + b[3] * if vertical { f } else { 0.5 }),
        );
        for input in [
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: pos,
                ..Default::default()
            }),
            gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                button: gpui::MouseButton::Left,
                position: pos,
                click_count: 1,
                ..Default::default()
            }),
            gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                button: gpui::MouseButton::Left,
                position: pos,
                click_count: 1,
                ..Default::default()
            }),
        ] {
            w.dispatch_event(input, cx);
        }
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
fn pan_gesture(h: H, wheel: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(),|_,w,cx|{hidden(w)?;let rect=cx.global::<twilight_ui::audit::NativeUiAudit>().elements["appearance-preview-stage"][0];let start=gpui::point(px(rect[0]+155.),px(rect[1]+72.));let end=gpui::point(start.x+px(31.),start.y+px(17.));
 if wheel{w.dispatch_event(gpui::PlatformInput::Scroll(gpui::ScrollEvent{position:start,delta:gpui::ScrollDelta::Pixels(gpui::point(px(0.),px(-100.))),..Default::default()}),cx);}
 else{for e in [gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent{position:start,..Default::default()}),gpui::PlatformInput::MouseDown(gpui::MouseDownEvent{button:gpui::MouseButton::Left,position:start,click_count:1,..Default::default()}),gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent{position:end,pressed_button:Some(gpui::MouseButton::Left),..Default::default()}),gpui::PlatformInput::MouseUp(gpui::MouseUpEvent{position:end,button:gpui::MouseButton::Left,click_count:1,..Default::default()})]{w.dispatch_event(e,cx);}}
 Ok::<_,anyhow::Error>(())})??;
    Ok(())
}
fn transform(cx: &mut AsyncApp) -> [f32; 4] {
    cx.update(|a| {
        a.global::<twilight_ui::audit::NativeUiAudit>().elements["appearance-native-camera"][0]
    })
}
pub(super) fn start(
    h: H,
    rt: Arc<TwilightRuntime>,
    out: PathBuf,
    done: Arc<Mutex<Option<anyhow::Result<()>>>>,
    cx: &mut App,
) {
    eprintln!("camera check: starting native task");
    cx.spawn(async move |cx| {
        let result = async {
            let original = Box::pin(open(h, &rt, &out, cx)).await?;
            let (source, occurrence) = Box::pin(preview_playing(h, &rt, &out, cx)).await?;
            Box::pin(orbit(h, &out, cx)).await?;
            Box::pin(edit(h, &rt, &out, original, source, occurrence, cx)).await
        }
        .await;
        *done.lock().unwrap() = Some(result);
        cx.update(|app| app.quit());
    })
    .detach();
}
struct Observed {
    camera: twilight_ui::workspaces::appearance_workspace::AppearanceCameraPose,
    active_tab: AppearanceWorkspaceTab,
    active_part: AppearancePartId,
    radius: f64,
    full_window_preview: bool,
    dirty: bool,
    can_undo: bool,
}
fn snap(h: H, cx: &mut AsyncApp) -> anyhow::Result<Observed> {
    h.update(cx, |a, _, _| {
        let guard = a.shared.lock().unwrap();
        let m = &guard.appearance_workspace;
        Observed {
            camera: m.camera,
            active_tab: m.active_tab,
            active_part: m.active_part,
            radius: m.layers.inner_radius,
            full_window_preview: m.full_window_preview,
            dirty: m.dirty,
            can_undo: m.can_undo,
        }
    })
}
async fn open(
    h: H,
    rt: &Arc<TwilightRuntime>,
    out: &Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<Vec<u8>> {
    h.update(cx, |a, _, cx| {
        a.set_active_tool(Some(TitleBarTool::Appearance), cx);
    })?;
    let hwnd = h.update(cx, |_, w, _| {
        hidden(w)?;
        Ok::<_, anyhow::Error>(crate::capture::extract_window_hwnd(w).unwrap().0 as usize)
    })??;
    cx.background_executor()
        .spawn(async move { super::super::settings_navigation_probe::size_hidden(hwnd, 1280, 800) })
        .await?;
    settle(h, cx).await?;
    let original = fs::read(rt.app().settings().file_path())?;
    shot(h, &out, "01-adjust", cx)?;
    Ok(original)
}
async fn preview_playing(
    h: H,
    rt: &Arc<TwilightRuntime>,
    out: &Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<(String, String)> {
    let item = twilight_core::twilight_db::queue::QueueInsertItem {
        track_id: "a1".into(),
        snapshot_json: None,
    };
    let pb = rt.app().playback();
    let stack = pb.native().unwrap();
    anyhow::ensure!(stack.engine.playback_info()?.output_info.actual_backend == "bridge-pcm");
    eprintln!("camera check: start isolated native playback");
    let service = rt.clone();
    cx.background_executor()
        .spawn(async move {
            service
                .app()
                .playback()
                .load_tracks(
                    &[item],
                    0,
                    twilight_core::PlaybackOrderMode::Sequential,
                    "library",
                    true,
                )
                .map(|_| ())
        })
        .await?;
    eprintln!("camera check: playback started");
    let source = stack.engine.playback_info()?.source;
    let occurrence = pb.snapshot().window.unwrap().current.unwrap().entry_id;
    eprintln!("camera check: open full");
    gesture(h, "appearance-full-preview", 0.5, false, cx)?;
    eprintln!("camera check: clicked full");
    frame(h, cx).await?;
    eprintln!("camera check: painted full");
    anyhow::ensure!(snap(h, cx)?.full_window_preview);
    anyhow::ensure!(
        h.update(cx, |a, _, cx| a.shell.read(cx).model.appearance_live_window
            && a.shell.read(cx).model.window.has_player_bar)?
    );
    shot(h, &out, "08-full-window", cx)?;
    key(h,"tab",cx)?;frame(h,cx).await?;key(h,"enter",cx)?;
    settle(h, cx).await?;
    anyhow::ensure!(
        !snap(h, cx)?.full_window_preview && snap(h, cx)?.active_part == AppearancePartId::Overview
    );
    Ok((source, occurrence))
}
async fn orbit(h: H, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    gesture(h, "tb-cpill-toggle-3d-preview", 0.5, false, cx)?;
    settle(h, cx).await?;
    anyhow::ensure!(
        snap(h, cx)?.camera.exploded_3d,
        "title command did not enter layers"
    );
    shot(h, &out, "02-layered", cx)?;
    gesture(
        h,
        "appearance-camera-yaw",
        0.024 + 0.952 * (92. / 120.),
        false,
        cx,
    )?;
    frame(h, cx).await?;
    gesture(h, "appearance-camera-pitch", 0.024 + 0.952 * 0.8, true, cx)?;
    settle(h, cx).await?;
    let p = snap(h, cx)?.camera;
    anyhow::ensure!(
        p.yaw_deg == 32. && p.pitch_deg == -18.,
        "unexpected angles: {p:?}"
    );
    shot(h, &out, "03-tilted", cx)?;
    gesture(
        h,
        "appearance-camera-zoom",
        0.024 + 0.952 * ((1.42 - 0.35) / 3.65),
        false,
        cx,
    )?;
    settle(h, cx).await?;
    let p = snap(h, cx)?.camera;
    anyhow::ensure!((p.zoom - 1.42).abs() < 0.015, "unexpected zoom: {p:?}");
    shot(h, &out, "04-zoomed", cx)?;
    key(h, "right", cx)?;
    settle(h, cx).await?;
    anyhow::ensure!(snap(h, cx)?.camera.zoom > p.zoom, "slider keyboard focus");
    key(h, "left", cx)?;
    settle(h, cx).await?;
    gesture(h, "appearance-camera-return-2d", 0.5, false, cx)?;
    settle(h, cx).await?;
    anyhow::ensure!(!snap(h, cx)?.camera.exploded_3d);
    shot(h, &out, "05-return", cx)?;
    gesture(h, "tb-cpill-toggle-3d-preview", 0.5, false, cx)?;
    settle(h, cx).await?;
    let p = snap(h, cx)?.camera;
    anyhow::ensure!(
        p.exploded_3d && p.pitch_deg == -18. && p.yaw_deg == 32. && (p.zoom - 1.42).abs() < 0.02
    );
    shot(h, &out, "06-reentered", cx)?;
    let before = transform(cx);
    pan_gesture(h, false, cx)?;
    settle(h, cx).await?;
    let after = transform(cx);
    anyhow::ensure!(
        (after[0] - before[0] - 31.).abs() < 0.5 && (after[1] - before[1] - 17.).abs() < 0.5,
        "stage pan {before:?} -> {after:?}"
    );
    key(h, "left", cx)?;
    settle(h, cx).await?;
    anyhow::ensure!(
        (transform(cx)[0] - after[0] - 32.).abs() < 0.5,
        "keyboard pan"
    );
    key(h, "0", cx)?;
    settle(h, cx).await?;
    anyhow::ensure!(snap(h, cx)?.camera.zoom == 1. && transform(cx)[0..2] == [0., 0.]);
    pan_gesture(h, true, cx)?;
    settle(h, cx).await?;
    anyhow::ensure!(
        (snap(h, cx)?.camera.zoom - 1.2214).abs() < 0.015,
        "pointer wheel zoom"
    );
    key(h, "-", cx)?;
    settle(h, cx).await?;
    anyhow::ensure!((snap(h, cx)?.camera.zoom - 0.9771).abs() < 0.015);
    key(h, "0", cx)?;
    settle(h, cx).await?;
    anyhow::ensure!(
        transform(cx)[3] == before[3],
        "view-only motion recaptured native source"
    );
    gesture(h, "tb-cpill-toggle-3d-preview", 0.5, false, cx)?;
    settle(h, cx).await?;
    Ok(())
}
async fn edit(
    h: H,
    rt: &Arc<TwilightRuntime>,
    out: &Path,
    original: Vec<u8>,
    source: String,
    occurrence: String,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    // Prove the Adjustment footer edits the actual draft; Cancel restores the prior value.
    let previous = snap(h, cx)?.radius;
    gesture(h, "appearance-dock-part-card", 0.5, false, cx)?;
    frame(h, cx).await?;
    h.update(cx, |a, _, cx| {
        a.handle_appearance_domain_event(appearance_controller::Event::SetInnerRadius(21.), cx)
    })?;
    frame(h, cx).await?;
    anyhow::ensure!(snap(h, cx)?.dirty && snap(h, cx)?.can_undo);
    gesture(h, "appearance-undo", 0.5, false, cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(snap(h, cx)?.radius == previous);
    gesture(h, "appearance-redo", 0.5, false, cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(snap(h, cx)?.radius == 21.);
    shot(h, &out, "09-adjust-dirty", cx)?;
    gesture(h, "appearance-full-preview", 0.5, false, cx)?;
    frame(h, cx).await?;
    gesture(h, "appearance-full-cancel", 0.5, false, cx)?;
    settle(h, cx).await?;
    let m = snap(h, cx)?;
    anyhow::ensure!(
        !m.full_window_preview
            && !m.dirty
            && m.radius == previous
            && m.active_part == AppearancePartId::Card
    );
    anyhow::ensure!(
        fs::read(rt.app().settings().file_path())? == original,
        "unsaved preview changed settings"
    );
    h.update(cx, |a, _, cx| {
        a.handle_appearance_domain_event(appearance_controller::Event::SetInnerRadius(21.), cx)
    })?;
    frame(h, cx).await?;
    gesture(h, "appearance-full-preview", 0.5, false, cx)?;
    frame(h, cx).await?;
    gesture(h, "appearance-full-save", 0.5, false, cx)?;
    settle(h, cx).await?;
    let saved = snap(h, cx)?;
    anyhow::ensure!(
        !saved.full_window_preview
            && !saved.dirty
            && saved.active_part == AppearancePartId::Card
            && saved.radius == 21.,
        "save did not return to adjusted part"
    );
    let persisted: twilight_core::AppSettings =
        serde_json::from_slice(&fs::read(rt.app().settings().file_path())?)?;
    anyhow::ensure!(
        persisted.appearance_layers.inner_radius == 21.,
        "saved appearance not visible from disk"
    );
    let pb = rt.app().playback();
    let played = pb.native().unwrap().engine.playback_info()?;
    anyhow::ensure!(
        played.source == source
            && played.state == twilight_core::tae::types::PlaybackState::Playing
            && pb.snapshot().window.unwrap().current.unwrap().entry_id == occurrence
    );
    pb.pause()?;
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"stageSize":[1280,800],"observedAngle":[32,-18],"zoom":1.42,"keyboardStep":0.01,"fullPreviewRestoredPart":"card","cancelledRadius":previous,"savedRadius":saved.radius,"persistedRadius":persisted.appearance_layers.inner_radius,"cachedCameraFrames":true,"panPixels":[31,17],"keyPanPixels":32,"wheelDelta":-100,"samePlayingOccurrence":true,"output":played.output_info.actual_backend}),
        )?,
    )?;
    gesture(h, "appearance-dock-part-overview", 0.5, false, cx)?;
    frame(h, cx).await?;
    h.update(cx, |a, w, cx| {
        push_event(
            &a.event_queue,
            AppEvent::AppearanceTab(AppearanceWorkspaceTab::Studio),
        );
    })?;
    settle(h, cx).await?;
    anyhow::ensure!(snap(h, cx)?.active_tab == AppearanceWorkspaceTab::Studio);
    shot(h, &out, "07-studio", cx)?;
    Ok::<_, anyhow::Error>(())
}
