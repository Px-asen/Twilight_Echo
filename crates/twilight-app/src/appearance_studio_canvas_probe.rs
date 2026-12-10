//! Real process-local pointer input into the flat authoring view; never moves the OS cursor.
use super::*;
use gpui::{
    MouseButton as B, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput as I,
    ScrollDelta, ScrollEvent,
};
pub(super) fn input(h: H, kind: &str, p: [f32; 2], cx: &mut AsyncApp) -> anyhow::Result<()> {
    let position = gpui::point(px(p[0]), px(p[1]));
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let evt = match kind {
            "down" => I::MouseDown(MouseDownEvent {
                position,
                click_count: 1,
                button: B::Left,
                ..Default::default()
            }),
            "up" => I::MouseUp(MouseUpEvent {
                position,
                click_count: 1,
                button: B::Left,
                ..Default::default()
            }),
            "wheel" => I::Scroll(ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(gpui::point(px(0.), px(-100.))),
                ..Default::default()
            }),
            _ => I::MouseMove(MouseMoveEvent {
                position,
                pressed_button: (kind == "move").then_some(B::Left),
                ..Default::default()
            }),
        };
        w.dispatch_event(evt, cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
pub(super) fn rect(h: H, key: &str, cx: &mut AsyncApp) -> anyhow::Result<[f32; 4]> {
    h.update(cx, |_, _, cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get(key)
            .and_then(|v| v.first().copied())
            .ok_or_else(|| anyhow::anyhow!("missing {key}"))
    })?
}
fn layer(h: H, cx: &mut AsyncApp) -> anyhow::Result<twilight_theme::WorkshopLayer> {
    Ok(project(h, cx)?.layers.unwrap().pure_white[&WorkshopSurface::LocalHome][0].clone())
}
async fn drag(
    h: H,
    p: [f32; 2],
    delta: [f32; 2],
    cancel: bool,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    input(h, "hover", p, cx)?;
    input(h, "down", p, cx)?;
    frame(h, cx).await?;
    for n in 1..=3 {
        input(
            h,
            "move",
            [
                p[0] + delta[0] * n as f32 / 3.,
                p[1] + delta[1] * n as f32 / 3.,
            ],
            cx,
        )?;
        frame(h, cx).await?;
    }
    if cancel {
        key(h, "escape", cx)?;
        frame(h, cx).await?;
    }
    input(h, "up", [p[0] + delta[0], p[1] + delta[1]], cx)?;
    frame(h, cx).await?;
    event(h, Event::WorkshopTool(None), cx).await?;
    Ok(())
}
async fn record(
    h: H,
    out: &Path,
    name: &str,
    all: &mut serde_json::Value,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let rect = rect(h, "workshop-layer-selection", cx)?;
    let mut bands = vec![];
    for _ in 0..28 {
        bands = cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            w.draw(cx).clear(cx);
            let img = w.render_to_image()?;
            Ok::<_, anyhow::Error>(
                [0.03_f32, 0.09, 0.45]
                    .into_iter()
                    .map(|f| {
                        img.get_pixel(
                            (rect[0] + rect[2] * f).round() as u32,
                            (rect[1] + 8.).round() as u32,
                        )
                        .0
                    })
                    .collect::<Vec<_>>(),
            )
        })??;
        let colored = |p: [u8; 4]| p[2] as i32 - p[1] as i32 > 35 && p[0] as i32 - p[1] as i32 > 15;
        if !colored(bands[0]) && colored(bands[1]) && colored(bands[2]) {
            break;
        }
        frame(h, cx).await?;
    }
    shot(h, out, name, cx)?;
    let colored = |p: [u8; 4]| p[2] as i32 - p[1] as i32 > 35 && p[0] as i32 - p[1] as i32 > 15;
    anyhow::ensure!(
        !colored(bands[0]) && colored(bands[1]) && colored(bands[2]),
        "stale gradient at {name}: {rect:?} {bands:?}"
    );
    let l = layer(h, cx)?;
    all[name] = json!({"rect":rect,"bands":bands,"x":l.x,"y":l.y,"scale":l.scale,"id":l.id});
    Ok(())
}
pub(super) async fn run(
    h: H,
    rt: &TwilightRuntime,
    out: &Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    Box::pin(prepare_layer(h, cx)).await?;
    let mut states = json!({});
    event(h, Event::WorkshopTool(None), cx).await?;
    record(h, out, "01-selected", &mut states, cx).await?;
    let l = layer(h, cx)?;
    let r = rect(h, "workshop-layer-selection", cx)?;
    let p = [r[0] + r[2] * 0.36, r[1] + r[3] * 0.22];
    let delta = [(r[2] / 0.65 * 0.08).round(), (r[3] / 0.4 * 0.06).round()];
    drag(h, p, delta, false, cx).await?;
    let after = layer(h, cx)?;
    anyhow::ensure!(
        (after.x - l.x - 8.).abs() < 0.6 && (after.y - l.y - 6.).abs() < 0.6,
        "pointer drag did not move correct layer {:?} -> {:?}",
        (l.x, l.y),
        (after.x, after.y)
    );
    record(h, out, "02-moved", &mut states, cx).await?;
    action(h, AppEvent::AppearanceUndo, cx).await?;
    anyhow::ensure!(layer(h, cx)? == l, "gesture emitted multiple undo records");
    record(h, out, "03-undo", &mut states, cx).await?;
    action(h, AppEvent::AppearanceRedo, cx).await?;
    anyhow::ensure!(layer(h, cx)? == after);
    record(h, out, "04-redo", &mut states, cx).await?;
    let old = rect(h, "workshop-layer-selection", cx)?;
    input(h, "wheel", [old[0] + old[2] / 2., old[1] + old[3] / 2.], cx)?;
    settle(h, cx).await?;
    let r = rect(h, "workshop-layer-selection", cx)?;
    anyhow::ensure!(
        r[2] > old[2] * 1.11,
        "wheel did not scale native canvas: {old:?} -> {r:?}"
    );
    record(h, out, "05-zoomed", &mut states, cx).await?;
    let grip = rect(h, "workshop-layer-grip", cx)?;
    let p = [grip[0] + grip[2] / 2., grip[1] + grip[3] / 2.];
    drag(h, p, [(r[2] * 0.12).round(), 0.], false, cx).await?;
    let enlarged = layer(h, cx)?;
    anyhow::ensure!(
        (enlarged.scale - 1.12).abs() < 0.025 && enlarged.x == after.x && enlarged.y == after.y,
        "grip changed {:?}",
        (enlarged.x, enlarged.y, enlarged.scale)
    );
    record(h, out, "06-resized", &mut states, cx).await?;
    let r = rect(h, "workshop-layer-selection", cx)?;
    drag(
        h,
        [r[0] + r[2] * 0.36, r[1] + r[3] * 0.22],
        [-38., -20.],
        true,
        cx,
    )
    .await?;
    anyhow::ensure!(layer(h, cx)? == enlarged, "Esc must discard the drag");
    record(h, out, "07-cancelled", &mut states, cx).await?;
    // The source explicitly cancels a pending gesture before stepping its history.
    let rr = rect(h, "workshop-layer-selection", cx)?;
    let pp = [rr[0] + rr[2] * 0.4, rr[1] + rr[3] * 0.22];
    input(h, "hover", pp, cx)?;
    input(h, "down", pp, cx)?;
    frame(h, cx).await?;
    input(h, "move", [pp[0] + 34., pp[1] + 15.], cx)?;
    frame(h, cx).await?;
    action(h, AppEvent::AppearanceUndo, cx).await?;
    input(h, "up", [pp[0] + 34., pp[1] + 15.], cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        layer(h, cx)? == after,
        "releasing after Undo resurrected a stale layer edit"
    );
    action(h, AppEvent::AppearanceRedo, cx).await?;
    anyhow::ensure!(layer(h, cx)? == enlarged);
    states["midGestureUndoCancelsPointer"] = json!(true);
    event(h, Event::WorkshopSaveNow, cx).await?;
    let id = project(h, cx)?.id;
    let file = rt
        .app()
        .paths()
        .data_dir
        .join("theme-workshop/projects")
        .join(format!("{id}.json"));
    let stored: Box<WorkshopProject> = serde_json::from_slice(&fs::read(file)?)?;
    anyhow::ensure!(
        stored.layers.as_ref().unwrap().pure_white[&WorkshopSurface::LocalHome][0] == enlarged
    );
    h.update(cx, |a, _, cx| {
        a.set_active_tool(Some(TitleBarTool::Settings), cx)
    })?;
    frame(h, cx).await?;
    h.update(cx, |a, _, cx| {
        a.set_active_tool(Some(TitleBarTool::Appearance), cx)
    })?;
    frame(h, cx).await?;
    action(h, AppEvent::AppearancePreset(format!("workshop:{id}")), cx).await?;
    event(h, Event::WorkshopTool(None), cx).await?;
    anyhow::ensure!(layer(h, cx)? == enlarged, "reopen lost layer geometry");
    states["reopen"] = json!({"id":id,"revision":stored.revision,"x":enlarged.x,"y":enlarged.y,"scale":enlarged.scale});
    let unchanged = serde_json::to_value(rt.app().settings().snapshot())?;
    event(
        h,
        Event::WorkshopSelectSurface(WorkshopSurface::LocalHome),
        cx,
    )
    .await?;
    event(h, Event::WorkshopSelectLayer(Some(enlarged.id.clone())), cx).await?;
    let rr = rect(h, "workshop-layer-selection", cx)?;
    let pp = [rr[0] + rr[2] * 0.4, rr[1] + rr[3] * 0.2];
    input(h, "hover", pp, cx)?;
    input(h, "down", pp, cx)?;
    frame(h, cx).await?;
    input(h, "move", [pp[0] - 32., pp[1] + 20.], cx)?;
    frame(h, cx).await?;
    event(h, Event::WorkshopDuplicate, cx).await?;
    input(h, "up", [pp[0] - 32., pp[1] + 20.], cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        project(h, cx)?.id != id && layer(h, cx)? == enlarged,
        "switch while dragging committed the old gesture into another project"
    );
    action(h, AppEvent::AppearancePreset(format!("workshop:{id}")), cx).await?;
    event(
        h,
        Event::WorkshopTool(Some(WorkshopTool::PreviewOptions)),
        cx,
    )
    .await?;
    event(
        h,
        Event::WorkshopSelectSurface(WorkshopSurface::Settings),
        cx,
    )
    .await?;
    click(h, "appearance-workspace-ws-canvas-mode", cx)?;
    frame(h, cx).await?;
    event(h, Event::WorkshopTool(None), cx).await?;
    let rr = rect(h, "workshop-experience-check", cx)?;
    let pp = [rr[0] + rr[2] / 2., rr[1] + rr[3] / 2.];
    anyhow::ensure!(
        rect(h, "workshop-layer-grip", cx).is_err()
            && rect(h, "workshop-experience-value", cx)?[0] == 1.
    );
    input(h, "hover", pp, cx)?;
    input(h, "down", pp, cx)?;
    input(h, "up", pp, cx)?;
    settle(h, cx).await?;
    anyhow::ensure!(
        rect(h, "workshop-experience-value", cx)?[0] == 0.,
        "nested setting checkbox did not receive native input at {pp:?}"
    );
    anyhow::ensure!(
        layer(h, cx)? == enlarged
            && serde_json::to_value(rt.app().settings().snapshot())? == unchanged,
        "experience changed real settings or a project"
    );
    shot(h, out, "08-experience", cx)?;
    states["experience"] = json!({"before":true,"after":false,"point":pp,"dailySettingsUnchanged":true,"discardOnSwitch":true});
    event(
        h,
        Event::WorkshopSelectSurface(WorkshopSurface::LocalHome),
        cx,
    )
    .await?;
    event(h, Event::WorkshopCanvasEditing(true), cx).await?;
    event(h, Event::WorkshopSelectLayer(Some(enlarged.id.clone())), cx).await?;
    let mut pose = h.update(cx, |a, _, _| {
        a.shared.lock().unwrap().appearance_workspace.camera
    })?;
    pose.exploded_3d = true;
    action(h, AppEvent::AppearanceCamera(pose), cx).await?;
    anyhow::ensure!(
        rect(h, "workshop-layer-grip", cx).is_err(),
        "3D presentation retained authoring handles"
    );
    pose.exploded_3d = false;
    action(h, AppEvent::AppearanceCamera(pose), cx).await?;
    anyhow::ensure!(rect(h, "workshop-layer-grip", cx).is_ok() && layer(h, cx)? == enlarged);
    states["explodedModeBlocksCanvasEdits"] = json!(true);
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(&states)?,
    )?;
    Ok(())
}
