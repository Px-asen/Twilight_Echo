use super::model::*;
use super::control::{Control, Controls};
use crate::{
    audit,
    controls::{BohrButton, BohrButtonSize, BohrButtonVariant},
    locale::{UiLocale, l},
    workspaces::WorkspacePalette,
};
use gpui::{prelude::*, *};
use std::rc::Rc;

fn command(
    id: &'static str,
    label: &'static str,
    width: f32,
    icon: Option<&'static str>,
    enabled: bool,
    action: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    controls: Controls,
) -> Control {
    let control=Control::new(id,label,controls,action).min_width(width).disabled(!enabled);
    if let Some(icon)=icon {control.icon(icon,false)}else{control}
}

pub(super) fn render(
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let controls=Controls::new(pal,model.motion_tier,window,cx);
    let pending = model.pending_leave || model.pending_builtin_source.is_some() || model.workshop.checking_base;
    let narrow = window.viewport_size().width.as_f32() <= 760.;
    let scrolling = window.use_keyed_state("appearance-workshop-dock-scroll", cx, |_, _| {
        ScrollHandle::new()
    });
    let scrolling = scrolling.read(cx).clone();
    let wheel = scrolling.clone();
    let scrollport = scrolling.clone();
    let activity = window.use_keyed_state("appearance-workshop-scroll-activity", cx, |_, _| None::<std::time::Instant>);
    let active = activity.read(cx).is_some_and(|at| at.elapsed().as_millis() < 900);
    if active { window.request_animation_frame(); }
    let mouse = window.mouse_position();
    let bounds = scrolling.bounds();
    let edge = bounds.bottom() + px(10.);
    let near = mouse.x >= bounds.left() && mouse.x <= bounds.right()
        && mouse.y >= bounds.top() && mouse.y <= edge && edge - mouse.y <= px(28.);
    let scrollbar = crate::OverlayScrollbar::horizontal_from_scroll_handle("appearance-workshop-scrollbar", &scrolling)
        .near(near).active(active);
    let mut parts = div()
        .id("appearance-workshop-dock-parts")
        .relative()
        .w_full().h(px(34.)).flex_shrink_0()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(4.))
        .overflow_x_scroll()
        .scrollbar_width(px(0.))
        .track_scroll(&scrolling)
        .on_scroll_wheel(move |event, w, cx| {
            let delta = event.delta.pixel_delta(px(34.));
            let shift = if delta.x.abs() > px(0.1) {
                delta.x
            } else {
                delta.y
            };
            let offset = wheel.offset();
            wheel.set_offset(point(offset.x + shift, px(0.)));
            activity.update(cx, |at, _| *at = Some(std::time::Instant::now()));
            w.refresh();
            cx.stop_propagation();
        })
        .child(
            canvas(
                |_, _, _| (),
                move |_, _, _, cx| {
                    audit::record(
                        "appearance-workshop-dock-scrollport".into(),
                        vec![scrollport.bounds()],
                        cx,
                    )
                },
            )
            .absolute()
            .inset_0(),
        );
    for meta in ALL_APPEARANCE_PARTS {
        let selected = model.active_part.canonical() == meta.id;
        let icon = match meta.id {
            AppearancePartId::Overview => Some("desktop"),
            AppearancePartId::InnerPanel => Some("stop"),
            AppearancePartId::OuterPanel => Some("window-maximize"),
            AppearancePartId::Controls => Some("sliders-h"),
            AppearancePartId::Navigation => Some("bars"),
            AppearancePartId::Material => Some("window-maximize"),
            AppearancePartId::PlayerBar => Some("play-circle"),
            AppearancePartId::PlayerPage => None,
            AppearancePartId::Card => Some("clone"),
            AppearancePartId::GlobalFont => Some("language"),
            AppearancePartId::AppearanceTheme => Some("palette"),
            _ => None,
        };
        let label = meta.localized_label(locale);
        let width = if locale.is_en() {
            0.
        } else {
            match meta.id {
                AppearancePartId::InnerPanel => 87.,
                AppearancePartId::Navigation
                | AppearancePartId::Material
                | AppearancePartId::PlayerBar => 74.,
                _ => 61.,
            }
        };
        let change = actions.on_select_part.clone();
        let key = meta.key;
        let part = meta.id;
        parts = parts.child(
            Control::new(format!("appearance-dock-part-{key}"),label,controls,
                Some(Rc::new(move |w,cx| {
                    if let Some(cb) = &change {
                        cb(part, w, cx)
                    }
                })),
            ).selected(selected).min_width(width).disabled(pending)
                .when_some(icon,|d,icon|d.icon(icon,true)),
        );
    }
    let parts = div().min_w_0().h(px(44.)).flex().flex_col()
        .when(narrow, |d| d.w_full().flex_shrink_0())
        .when(!narrow, |d| d.flex_1())
        .child(parts).child(div().h(px(10.)).w_full().flex_shrink_0()
            .on_children_prepainted(|bounds,_,cx|audit::record("appearance-workshop-scrollbar".into(),bounds,cx))
            .child(scrollbar));
    let trial = model.workshop_live_preview;
    let toggle_trial = actions.on_workshop_toggle_live_preview.clone();
    let undo = div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .gap(px(6.))
        .child(command(
            "appearance-undo",
            l(locale, "撤销主题", "Undo Theme"),
            29.,
            Some("undo"),
            !pending && model.can_undo,
            actions.on_undo.clone(),
            controls,
        ))
        .child(command(
            "appearance-redo",
            l(locale, "重做主题", "Redo Theme"),
            29.,
            Some("refresh"),
            !pending && model.can_redo,
            actions.on_redo.clone(),
            controls,
        ))
        .child(command(
            "appearance-reset-cat",
            l(locale, "恢复本分类", "Reset Section"),
            81.,
            None,
            !pending && super::workshop_context_data::can_reset_group(&model.workshop.project, &model.workshop.active_simple_group),
            actions.on_reset_category.clone(),
            controls,
        ));
    let installed = model.workshop_applied_id.as_ref() == Some(&model.workshop.project.id);
    let apply_label = if model.workshop_installing {
        l(locale, "安装中…", "Installing…")
    } else if installed && !model.dirty && model.source_error.is_empty() {
        l(locale, "已应用", "Applied")
    } else if installed {
        l(locale, "应用主题", "Apply Theme")
    } else {
        l(locale, "安装并应用", "Install & Apply")
    };
    let apply = actions.on_workshop_apply.clone();
    let save = div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .gap(px(6.))
        .child(command(
            "appearance-save-project",
            l(locale, "保存项目", "Save Project"),
            68.,
            None,
            !pending,
            actions.on_workshop_save_project.clone(),
            controls,
        ))
        .child(command(
            "appearance-workshop-trial",
            if trial {
                l(locale, "退出试用", "Exit Trial")
            } else {
                l(locale, "整窗试用", "Live Trial")
            },
            68.,
            None,
            !pending && (trial || model.workshop.can_finish()),
            Some(Rc::new(move |w, cx| {
                if let Some(cb) = &toggle_trial {
                    cb(!trial, w, cx)
                }
            })),
            controls,
        ))
        .child(div()
            .min_w(px(if locale.is_en() { 118. } else { 100. }))
            .on_children_prepainted(|bounds, _, cx| audit::record("appearance-save".into(), bounds, cx))
            .child(BohrButton::new("appearance-workshop-apply", apply_label)
                .variant(BohrButtonVariant::Primary)
                .size(BohrButtonSize::Md)
                .disabled(pending || model.workshop_installing || !model.workshop.can_finish())
                .on_click(move |_, w, cx| {
                    if let Some(cb) = &apply { cb(w, cx); }
                })));
    let dock = div()
        .relative()
        .mx(px((window.viewport_size().width.as_f32() * 0.04).min(48.)))
        .mb(px(8.))
        .h(px(if narrow { 90. } else { 48. }))
        .flex_shrink_0()
        .pt(px(4.))
        .flex()
        .gap(px(8.))
        .child(
            canvas(
                |b, _, cx| audit::record("appearance-workshop-dock".into(), vec![b], cx),
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        );
    if narrow {
        dock.flex_col().child(parts).child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(undo)
                .child(save),
        )
    } else {
        dock.items_center()
            .child(undo)
            .child(parts)
            .when(window.viewport_size().width.as_f32() > 1100., |d| {
                d.child(
                    div()
                        .w(px(40.))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_size(px(12.))
                        .text_color(pal.fg_muted)
                        .child(match model.workshop_save_state.as_str() {
                            "pending" => l(locale, "待保存", "Pending"),
                            "saving" => l(locale, "保存中…", "Saving…"),
                            "failed" => l(locale, "保存失败", "Save failed"),
                            _ => l(locale, "已保存", "Saved"),
                        }),
                )
            })
            .child(save)
    }
}
