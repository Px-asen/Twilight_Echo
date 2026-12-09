//! Pointer gestures belong to the flat Workshop authoring surface, never to ordinary pages.
//! A transient copy drives both the real scene and selection while the pointer is down.
//! Releasing submits one edit through the same command as the property panel.
use super::*;
#[derive(Clone)]
pub(super) struct Drag {
    project: String,
    epoch: u64,
    tone: ThemeTone,
    scene: WorkshopSurface,
    preview_state: WorkshopPreviewState,
    surface: WorkshopSurface,
    baseline: WorkshopLayer,
    live: WorkshopLayer,
    start: Point<Pixels>,
    host: [f32; 2],
    extent: [f32; 2],
    resize: bool,
}
fn enabled(m: &AppearanceWorkspaceModel) -> bool {
    m.active_tab == AppearanceWorkspaceTab::Workshop
        && m.workshop_canvas_editing
        && !m.camera.exploded_3d
        && m.workshop_save_state != "saving"
        && !m.pending_leave
        && m.workshop_delete.is_none()
}
pub(super) fn apply_transient(
    e: &Entity<NativePreview>,
    m: &AppearanceWorkspaceModel,
    theme: &mut ActiveThemeState,
    window: &mut Window,
    cx: &mut App,
) -> Option<WorkshopLayer> {
    let d = e.read(cx).layer_drag.clone()?;
    if !enabled(m)
        || d.tone != m.tone
        || d.scene != m.workshop.active_surface
        || d.preview_state != m.preview_state
        || d.project != m.workshop.project.id
        || d.epoch != m.workshop_history_epoch
        || m.workshop
            .project
            .layers
            .as_ref()
            .and_then(|v| v.for_tone(d.tone).get(&d.surface))
            .and_then(|layers| layers.iter().find(|l| l.id == d.baseline.id))
            != Some(&d.baseline)
    {
        e.update(cx, |s, _| s.layer_drag = None);
        window.release_pointer();
        return None;
    }
    let runtime = theme.workshop_runtime.as_mut()?;
    let map = if d.tone == ThemeTone::Dark {
        &mut runtime.dark_layers
    } else {
        &mut runtime.pure_white_layers
    };
    let layer = map
        .get_mut(&d.surface)?
        .iter_mut()
        .find(|l| l.id == d.baseline.id)?;
    *layer = d.live.clone();
    Some(d.live)
}
#[derive(Clone)]
struct LayerBox {
    surface: WorkshopSurface,
    layer: WorkshopLayer,
    rect: [f32; 4],
    host: [f32; 2],
}
fn contains(r: [f32; 4], p: [f32; 2]) -> bool {
    p[0] >= r[0] && p[1] >= r[1] && p[0] <= r[0] + r[2] && p[1] <= r[1] + r[3]
}
fn edit(d: &Drag, p: Point<Pixels>) -> WorkshopLayer {
    let dx = (p.x - d.start.x).as_f32();
    let dy = (p.y - d.start.y).as_f32();
    let mut l = d.baseline.clone();
    if dx.abs() + dy.abs() < 0.5 {
        return l;
    }
    if d.resize {
        l.scale = (l.scale * ((1. + dx / d.extent[0]).max(1. + dy / d.extent[1]).max(0.1)) as f64)
            .clamp(0.1, 5.);
    } else {
        l.x = (l.x + (dx / d.host[0] * 100.) as f64).clamp(-100., 200.);
        l.y = (l.y + (dy / d.host[1] * 100.) as f64).clamp(-100., 200.);
    }
    l
}
pub(super) fn overlay(
    e: &Entity<NativePreview>,
    m: &AppearanceWorkspaceModel,
    act: &AppearanceWorkspaceActions,
    camera: PreviewCamera,
    scale: f32,
    stage: [f32; 2],
    source: [f32; 2],
    cx: &mut App,
) -> Option<AnyElement> {
    if !enabled(m) {
        return None;
    }
    let project = m.workshop.project.id.clone();
    let epoch = m.workshop_history_epoch;
    let scene = m.workshop.active_surface;
    let preview_state = m.preview_state;
    let tone = m.tone;
    let state = e.read(cx);
    let draft = state.layer_drag.as_ref();
    let map = m.workshop.project.layers.as_ref()?.for_tone(tone);
    let z = camera.zoom * scale;
    let center = [stage[0] * 0.5, stage[1] * 0.5];
    let pos = |x: f32, y: f32| {
        camera.project(
            [x - source[0] * 0.5, y - source[1] * 0.5],
            0.,
            scale,
            center,
        )
    };
    let mut boxes = vec![];
    // Stacking order follows the actual shell: the root, its page and then its player bar.
    for (surface, part) in [
        (WorkshopSurface::App, AppearancePartId::OuterPanel),
        (
            if scene == WorkshopSurface::App {
                WorkshopSurface::LocalHome
            } else {
                scene
            },
            AppearancePartId::InnerPanel,
        ),
        (WorkshopSurface::Player, AppearancePartId::PlayerBar),
    ] {
        if part == AppearancePartId::InnerPanel && surface == WorkshopSurface::Player {
            continue;
        }
        let Some(host) = state
            .regions
            .iter()
            .find(|r| r.part == part)
            .map(|r| r.bounds)
        else {
            continue;
        };
        let mut host = host;
        host.width = twilight_ui::workshop_decoration::host_width(surface, host.width);
        let (host, drag_extent) = state.workshop_hosts.get(&surface).copied().unwrap_or((host, [host.width, host.height]));
        for l in map
            .get(&surface)
            .into_iter()
            .flatten()
            .filter(|l| l.visible && workshop_canvas::surface_includes_condition(surface, m.preview_state, l.condition))
        {
            let l = draft
                .filter(|d| d.surface == surface && d.live.id == l.id)
                .map(|d| &d.live)
                .unwrap_or(l);
            let (w, h) = (
                host.width * l.width as f32 / 100. * l.scale as f32,
                host.height * l.height as f32 / 100. * l.scale as f32,
            );
            let (s, c) = (l.rotation as f32).to_radians().sin_cos();
            let (w, h) = (w * c.abs() + h * s.abs(), w * s.abs() + h * c.abs());
            let p = pos(
                host.x + host.width * l.x as f32 / 100. - w * 0.5,
                host.y + host.height * l.y as f32 / 100. - h * 0.5,
            );
            boxes.push(LayerBox {
                surface,
                layer: l.clone(),
                rect: [p[0], p[1], w * z, h * z],
                host: [drag_extent[0] * z, drag_extent[1] * z],
            });
        }
    }
    if boxes.is_empty() {
        return None;
    }
    let selected = boxes
        .iter()
        .find(|b| Some(&b.layer.id) == m.workshop.selected_layer_id.as_ref())
        .cloned();
    let focus = state.editor_focus.clone();
    let key_state = e.clone();
    let finish = act.on_workshop_update_layer.clone();
    let select = act.on_workshop_select_layer.clone();
    let pick_surface = act.on_workshop_select_surface.clone();
    let pick_tool = act.on_workshop_tool.clone();
    let view = e.clone();
    let hit_focus = focus.clone();
    let handle_side = (12. * z).max(7.);
    let border = (2. * z).max(1.);
    let ink = if m.tone == ThemeTone::Dark {
        rgb(0xc5d2e5)
    } else {
        rgb(0x43566d)
    };
    let grip = selected.as_ref().map(|b| {
        let r = b.rect;
        [
            r[0] + r[2] - handle_side / 2.,
            r[1] + r[3] - handle_side / 2.,
            handle_side,
            handle_side,
        ]
    });
    let selected_id = selected.as_ref().map(|b| b.layer.id.clone());
    let mut root = div()
        .id("workshop-flat-authoring")
        .absolute()
        .inset_0()
        .size_full()
        .track_focus(&focus)
        .on_key_down(move |ev, w, cx| {
            if ev.keystroke.key == "escape" && key_state.read(cx).layer_drag.is_some() {
                key_state.update(cx, |s, _| s.layer_drag = None);
                w.release_pointer();
                w.refresh();
                cx.stop_propagation();
            }
        });
    if let Some(b) = selected.as_ref() {
        let [x, y, w, h] = b.rect;
        let handle = grip.unwrap();
        root = root
            .child(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(w))
                    .h(px(h))
                    .border(px(border))
                    .border_color(ink),
            )
            .child(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(y - 16. * z))
                    .text_size(px((10. * z).max(7.)))
                    .line_height(px(16. * z))
                    .px(px(4. * z))
                    .bg(ink)
                    .text_color(rgb(0xffffff))
                    .child(b.layer.name.clone()),
            )
            .child(
                div()
                    .absolute()
                    .left(px(handle[0]))
                    .top(px(handle[1]))
                    .size(px(handle_side))
                    .bg(ink)
                    .rounded(px(2. * z)),
            );
    }
    Some(root.child(canvas(move |b,w,cx|{
     let to_bounds=|r:[f32;4]|Bounds::new(point(b.origin.x+px(r[0]),b.origin.y+px(r[1])),size(px(r[2]),px(r[3])));
     if let Some(sel)=selected.as_ref(){twilight_ui::audit::record("workshop-layer-selection".into(),vec![to_bounds(sel.rect)],cx);}
     if let Some(g)=grip {twilight_ui::audit::record("workshop-layer-grip".into(),vec![to_bounds(g)],cx);}
     w.insert_hitbox(b,HitboxBehavior::Normal)
 },move|b,hit,w,_|{
    let state=view.clone();let select=select.clone();let pick_surface=pick_surface.clone();let pick_tool=pick_tool.clone();let focus=hit_focus.clone();
    w.on_mouse_event(move|ev:&MouseDownEvent,phase,w,cx|{
        if !phase.bubble()||ev.button!=MouseButton::Left||!hit.is_hovered(w){return;}
        let p=[(ev.position.x-b.origin.x).as_f32(),(ev.position.y-b.origin.y).as_f32()];
        let resize=grip.is_some_and(|r|contains(r,p));
        let target=if resize {boxes.iter().find(|b|Some(&b.layer.id)==selected_id.as_ref())}else{boxes.iter().rev().find(|b|contains(b.rect,p))};
        if let Some(t)=target{
            if t.surface!=scene && let Some(cb)=&pick_surface{cb(t.surface,w,cx);}
            if let Some(cb)=&select{cb(Some(t.layer.id.clone()),w,cx);}
            if let Some(cb)=&pick_tool{cb(Some(twilight_ui::workspaces::appearance_workspace::WorkshopTool::Layers),w,cx);}
            state.update(cx,|s,_|s.layer_drag=Some(Drag{project:project.clone(),epoch,tone,scene:t.surface,preview_state,surface:t.surface,baseline:t.layer.clone(),live:t.layer.clone(),start:ev.position,host:t.host,extent:[t.rect[2],t.rect[3]],resize}));
            w.capture_pointer(hit.id);w.focus(&focus,cx);w.refresh();cx.stop_propagation();
        }
    });
    let state=view.clone();
    w.on_mouse_event(move|ev:&MouseMoveEvent,phase,w,cx|{
        if !phase.capture()||state.read(cx).layer_drag.is_none(){return;}
        if ev.pressed_button!=Some(MouseButton::Left){state.update(cx,|s,_|s.layer_drag=None);w.release_pointer();}else{state.update(cx,|s,_|{if let Some(d)=&mut s.layer_drag {d.live=edit(d,ev.position);}});}
        w.refresh();cx.stop_propagation();
    });
    let state=view.clone();
    w.on_mouse_event(move|ev:&MouseUpEvent,phase,w,cx|{
        if !phase.capture()||ev.button!=MouseButton::Left||state.read(cx).layer_drag.is_none(){return;}
        if let Some(d)=state.update(cx,|s,_|s.layer_drag.take()){let next=edit(&d,ev.position);if next!=d.baseline &&let Some(cb)=&finish {cb(d.tone,d.surface,next,w,cx);}}
        w.refresh();cx.stop_propagation();
    });
 }).absolute().inset_0().size_full()).into_any_element())
}

#[cfg(test)]
mod tests {
    use super::{Drag, edit};
    use gpui::{point, px};
    use twilight_theme::{ThemeTone, WorkshopLayer, WorkshopLayerKind, WorkshopSurface};
    fn start(z: f32, resize: bool) -> Drag {
        let mut layer = WorkshopLayer::new("layer", WorkshopLayerKind::Gradient);
        layer.x = 35.;
        layer.y = 31.;
        layer.width = 65.;
        layer.height = 40.;
        Drag {
            project: "test".into(),
            epoch: 0,
            tone: ThemeTone::PureWhite,
            scene: WorkshopSurface::LocalHome,
            preview_state: super::WorkshopPreviewState::Normal,
            surface: WorkshopSurface::LocalHome,
            baseline: layer.clone(),
            live: layer,
            start: point(px(10.), px(4.)),
            host: [1000. * z, 500. * z],
            extent: [650. * z, 200. * z],
            resize,
        }
    }
    #[test]
    fn scaled_canvas_preserves_source_percentages_and_clamps_uniform_scale() {
        for z in [0.5, 1., 1.22, 2.] {
            let d = start(z, false);
            let p = edit(&d, point(px(10. + 80. * z), px(4. + 30. * z)));
            assert!((p.x - 43.).abs() < 0.001 && (p.y - 37.).abs() < 0.001);
            let bounded = edit(&d, point(px(1e6), px(-1e6)));
            assert_eq!((bounded.x, bounded.y), (200., -100.));
            let d = start(z, true);
            let p = edit(&d, point(px(10. + 65. * z), px(4. + 40. * z)));
            assert!((p.scale - 1.2).abs() < 0.001);
            assert_eq!((p.x, p.y), (35., 31.));
            assert!((edit(&d, point(px(-1e6), px(-1e6))).scale - 0.1).abs() < 1e-6);
            assert_eq!(edit(&d, point(px(1e6), px(1e6))).scale, 5.);
        }
    }
}
