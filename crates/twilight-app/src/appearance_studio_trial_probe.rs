//! Whole-window trial, separate from the certified dual-tone Studio tour.
#[path = "appearance_studio_canvas_probe.rs"]
mod canvas_probe;
#[path = "appearance_studio_scenes_probe.rs"]
mod scenes_probe;
#[path = "appearance_studio_toolbar_probe.rs"]
mod toolbar_probe;
use super::super::lyrics_settings_probe::key;
#[path="workshop_css_editor_probe.rs"] mod css_editor;
use super::*;
use appearance_controller::Event;
use twilight_theme::{ThemeTone, WorkshopProject, WorkshopSurface};
use twilight_ui::workspaces::appearance_workspace::WorkshopTool;
pub(super) fn start(
    h: H,
    rt: Arc<TwilightRuntime>,
    out: PathBuf,
    done: Arc<Mutex<Option<anyhow::Result<()>>>>,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        let result = async {
            h.update(cx, |a, _, cx| {
                a.shared.lock().unwrap().draft_bar.update(cx, |bar, _| bar.reload());
                {
                    let mut g = a.shared.lock().unwrap();
                    g.bar_preview = g.draft_bar.read(cx).value.clone();
                    g.appearance_workspace.active_tab = AppearanceWorkspaceTab::Studio;
                    g.appearance_workspace.active_part = AppearancePartId::Overview;
                }
                a.set_active_tool(Some(TitleBarTool::Appearance), cx);
            })?;
            let hwnd = h.update(cx, |_, w, _| {
                crate::capture::extract_window_hwnd(w).unwrap().0 as usize
            })?;
            cx.background_executor()
                .spawn(async move {
                    super::super::settings_navigation_probe::size_hidden(hwnd, 1264, 727)
                })
                .await?;
            settle(h, cx).await?;
            let result = if std::env::var_os("TWILIGHT_GPUI_WORKSHOP_CSS_EDITOR").is_some(){Box::pin(css_editor::run(h,&out,&rt,cx)).await}else if std::env::var_os("TWILIGHT_GPUI_STUDIO_TOOLBAR").is_some() {
                toolbar_probe::run(h, &rt, &out, cx).await
            } else if std::env::var_os("TWILIGHT_GPUI_STUDIO_SCENES").is_some() {
                Box::pin(scenes_probe::run(h, &rt, &out, cx)).await
            } else if std::env::var_os("TWILIGHT_GPUI_STUDIO_CANVAS").is_some() {
                Box::pin(canvas_probe::run(h, &rt, &out, cx)).await
            } else {
                Box::pin(exercise(h, &rt, &out, cx)).await
            };
            if result.is_err() {
                let _ = shot(h, &out, "failure-save-failed", cx);
            }
            cx.update_window(h.into(), |_, w, _| w.remove_window())?;
            rt.app().prepare_shutdown()?;
            result
        }
        .await;
        *done.lock().unwrap() = Some(result);
        cx.update(|cx| cx.quit());
    })
    .detach();
}
const CSS: &str = "html:root[data-theme='pureWhite'] { --te-app-bg: #c9e79d !important; } html:root[data-theme='dark'] { --te-app-bg: #24363a !important; } .unmapped-native-check { letter-spacing: 3px; --te-app-bg: #ff0101 !important; }";
async fn event(h: H, e: Event, cx: &mut AsyncApp) -> anyhow::Result<()> {
    action(h, AppEvent::AppearanceDomainEvent(e), cx).await
}
fn project(h: H, cx: &mut AsyncApp) -> anyhow::Result<WorkshopProject> {
    Ok(h.update(cx, |a, _, _| {
        a.shared
            .lock()
            .unwrap()
            .appearance_workspace
            .workshop
            .project
            .clone()
    })?)
}
fn window_state(h: H, cx: &mut AsyncApp) -> anyhow::Result<(Option<(String, bool)>, String, bool)> {
    Ok(h.update(cx, |a, w, cx| {
        let shared = a.shared.lock().unwrap();
        let t = ActiveThemeState::for_window(w, cx).unwrap();
        (
            t.workshop_runtime
                .as_ref()
                .map(|v| (v.project_id.clone(), v.is_preview)),
            t.runtime
                .tokens
                .get("surface.app")
                .cloned()
                .unwrap_or_default(),
            shared.appearance_workspace.workshop_live_preview,
        )
    })?)
}
async fn input(h: H, target: &str, value: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    click(h, target, cx)?;
    key(h, "ctrl-a", cx)?;
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let mut k = gpui::Keystroke::parse("x")?;
        k.key_char = Some(value.into());
        w.dispatch_keystroke(k, cx);
        Ok::<_, anyhow::Error>(())
    })??;
    key(h, "enter", cx)?;
    settle(h, cx).await
}
pub(super) async fn exercise(
    h: H,
    rt: &TwilightRuntime,
    out: &Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let daily = serde_json::to_value(rt.app().settings().snapshot())?;
    let (outside, original_color, _) = window_state(h, cx)?;
    let (layer, middle) = Box::pin(prepare_layer(h, cx)).await?;
    let id = project(h, cx)?.id;
    shot(h, out, "01-layer-properties", cx)?;
    event(h, Event::WorkshopTool(None), cx).await?;
    shot(h, out, "02-layer-preview", cx)?;
    event(h, Event::WorkshopTool(Some(WorkshopTool::Css)), cx).await?;
    event(h, Event::WorkshopSetCss(CSS.into()), cx).await?;
    event(h, Event::WorkshopTool(None), cx).await?;
    let before = window_state(h, cx)?;
    anyhow::ensure!(
        before.0 == outside && before.1 == original_color && !before.2,
        "draft leaked before trial: {before:?}"
    );
    click(h, "appearance-workshop-trial", cx)?;
    settle(h, cx).await?;
    let trial = window_state(h, cx)?;
    anyhow::ensure!(
        trial.0 == Some((id.clone(), true)) && trial.1.eq_ignore_ascii_case("#c9e79d") && trial.2,
        "wrong trial state: {trial:?}"
    );
    shot(h, out, "03-trial-active", cx)?;
    let backdrop = image::open(out.join("03-trial-active.png"))?.to_rgb8();
    let sample = image::open(out.join("02-layer-preview.png"))?.to_rgb8();
    anyhow::ensure!(
        backdrop.get_pixel(900, 230) == sample.get_pixel(900, 230),
        "trial app colour leaked through the local preview background"
    );
    anyhow::ensure!(
        backdrop.get_pixel(110, 190).0 == [245, 246, 248],
        "Workshop editor lost its independent settings backdrop: {:?}",
        backdrop.get_pixel(110, 190)
    );
    anyhow::ensure!(
        cx.update(|cx| cx.global::<ActiveThemeState>().workshop_runtime.is_none()),
        "trial leaked to other windows"
    );
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let r =
            cx.global::<twilight_ui::audit::NativeUiAudit>().elements["workshop-trial-recovery"][0];
        let pos = gpui::point(px(r[0] + r[2] / 2.), px(r[1] + r[3] / 2.));
        w.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: pos,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                button: gpui::MouseButton::Left,
                position: pos,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                button: gpui::MouseButton::Left,
                position: pos,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    settle(h, cx).await?;
    anyhow::ensure!(window_state(h, cx)? == before, "recovery failed");
    shot(h, out, "04-trial-closed", cx)?;
    click(h, "appearance-workshop-trial", cx)?;
    settle(h, cx).await?;
    key(h, "escape", cx)?;
    settle(h, cx).await?;
    anyhow::ensure!(!window_state(h, cx)?.2, "Escape did not cancel trial");
    let mut edited = layer.clone();
    edited.mask_opacity = 0.6;
    event(
        h,
        Event::WorkshopUpdateLayer(ThemeTone::PureWhite, WorkshopSurface::LocalHome, edited),
        cx,
    )
    .await?;
    action(h, AppEvent::AppearanceUndo, cx).await?;
    anyhow::ensure!(
        project(h, cx)?.layers.unwrap().pure_white[&WorkshopSurface::LocalHome][0].mask_opacity
            == 0.2
    );
    event(h, Event::WorkshopSaveNow, cx).await?;
    let path = rt
        .app()
        .paths()
        .data_dir
        .join("theme-workshop/projects")
        .join(format!("{id}.json"));
    let stored: Box<WorkshopProject> = serde_json::from_slice(&fs::read(&path)?)?;
    anyhow::ensure!(
        stored.css == CSS
            && stored.layers.as_ref().unwrap().pure_white[&WorkshopSurface::LocalHome][0] == layer
    );
    let package = twilight_theme::write_workshop_tep_archive(&stored)?;
    let package = twilight_theme::parse_tep_theme_package(&package)?;
    anyhow::ensure!(
        package
            .themes
            .iter()
            .any(|t| t.stylesheet_css.as_deref().is_some_and(|v| v
                .contains(".unmapped-native-check")
                && v.contains("letter-spacing"))),
        "unmapped CSS was lost on export"
    );
    click(h, "appearance-workshop-trial", cx)?;
    settle(h, cx).await?;
    event(h, Event::WorkshopDuplicate, cx).await?;
    anyhow::ensure!(
        project(h, cx)?.id != id && window_state(h, cx)? == before,
        "switching projects leaked the previous trial"
    );
    action(h, AppEvent::AppearancePreset(format!("workshop:{id}")), cx).await?;
    event(h, Event::WorkshopTool(None), cx).await?;
    event(h, Event::WorkshopToggleLivePreview(true), cx).await?;
    anyhow::ensure!(window_state(h, cx)?.2);
    h.update(cx, |a, _, cx| {
        a.set_active_tool(Some(TitleBarTool::Settings), cx)
    })?;
    frame(h, cx).await?;
    h.update(cx, |a, _, cx| {
        a.set_active_tool(Some(TitleBarTool::Appearance), cx)
    })?;
    settle(h, cx).await?;
    anyhow::ensure!(
        !window_state(h, cx)?.2
            && cx.update(|cx| cx.global::<ActiveThemeState>().workshop_runtime.is_none())
    );
    anyhow::ensure!(serde_json::to_value(rt.app().settings().snapshot())? == daily);
    action(h, AppEvent::AppearancePreset(format!("workshop:{id}")), cx).await?;
    event(h, Event::WorkshopTool(None), cx).await?;
    event(
        h,
        Event::WorkshopSetCss("@import url('https://invalid.test/style.css');".into()),
        cx,
    )
    .await?;
    event(h, Event::WorkshopToggleLivePreview(true), cx).await?;
    anyhow::ensure!(
        !window_state(h, cx)?.2
            && h.update(cx, |a, _, _| a
                .shared
                .lock()
                .unwrap()
                .appearance_workspace
                .workshop
                .diagnostics
                .errors
                > 0)?
    );
    event(h, Event::WorkshopApply, cx).await?;
    anyhow::ensure!(
        !rt.app()
            .paths()
            .data_dir
            .join("theme-workshop/active-project.json")
            .exists(),
        "invalid stylesheet activated"
    );
    shot(h, out, "05-invalid-save-failed", cx)?;
    action(h, AppEvent::AppearanceUndo, cx).await?;
    event(h, Event::WorkshopApply, cx).await?;
    let installed = rt
        .app()
        .paths()
        .data_dir
        .join("theme-workshop/projects")
        .join(format!("{id}.applied.json"));
    let applied: Box<WorkshopProject> = serde_json::from_slice(&fs::read(installed)?)?;
    anyhow::ensure!(applied.css == CSS);
    let state = window_state(h, cx)?;
    anyhow::ensure!(
        !state.2 && state.0 == Some((id.clone(), false)) && state.1.eq_ignore_ascii_case("#c9e79d"),
        "Apply did not install the edited project: {state:?}"
    );
    shot(h, out, "06-applied", cx)?;
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &json!({"hidden":true,"project":id,"savedRevision":stored.revision,"layer":layer,"confirmedBefore":before,"trial":trial,"final":state,"unmappedCssRoundTrip":true,"switchAndReopenResetTrial":true,"nativeDashboardPixel":middle,"editorBackdrop":[245,246,248],"undoRestoredMask":true,"invalidApplyRejected":true}),
        )?,
    )?;
    Ok(())
}

async fn prepare_layer(
    h: H,
    cx: &mut AsyncApp,
) -> anyhow::Result<(twilight_theme::WorkshopLayer, [u8; 4])> {
    event(h, Event::WorkshopTool(Some(WorkshopTool::Layers)), cx).await?;
    event(
        h,
        Event::WorkshopSelectSurface(WorkshopSurface::LocalHome),
        cx,
    )
    .await?;
    click(h, "appearance-workspace-ws-add-grad", cx)?;
    settle(h, cx).await?;
    click(h, "appearance-workspace-ws-tab-LayerProperties", cx)?;
    settle(h, cx).await?;

    input(h, "appearance-workspace-ws-layer-width", "65", cx).await?;
    let updated = project(h, cx)?;
    let mut layer =
        updated.layers.as_ref().unwrap().pure_white[&WorkshopSurface::LocalHome][0].clone();
    anyhow::ensure!(
        layer.width == 65.,
        "native width editor stored {}",
        layer.width
    );
    layer.x = 35.;
    layer.y = 31.;
    layer.height = 40.;
    layer.color_start = "#ed177d".into();
    layer.color_end = "#2224cc".into();
    layer.angle = 90.;
    layer.mask_color = "#16e0a4".into();
    layer.mask_opacity = 0.2;
    layer.crop.left = 5.;
    layer.fade.right = 14.;
    event(
        h,
        Event::WorkshopUpdateLayer(
            ThemeTone::PureWhite,
            WorkshopSurface::LocalHome,
            layer.clone(),
        ),
        cx,
    )
    .await?;
    let mut middle = [0u8; 4];
    for _ in 0..18 {
        middle = cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            w.draw(cx).clear(cx);
            Ok::<_, anyhow::Error>(w.render_to_image()?.get_pixel(520, 270).0)
        })??;
        if middle[2] as i32 - middle[1] as i32 > 50 && middle[0] as i32 - middle[1] as i32 > 15 {
            break;
        }
        frame(h, cx).await?;
    }
    anyhow::ensure!(
        middle[2] as i32 - middle[1] as i32 > 50 && middle[0] as i32 - middle[1] as i32 > 15,
        "gradient not painted in the sample dashboard: {middle:?}"
    );
    Ok((layer, middle))
}
