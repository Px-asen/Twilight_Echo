use super::{model::*, workshop_context_data as data};
use crate::workspaces::WorkspacePalette;
use crate::{
    BohrSelect, SelectOption, audit,
    locale::{UiLocale, l},
};
use gpui::{prelude::*, *};
use twilight_theme::{ThemeAssetType, workshop_control_key};

#[derive(Default)]
struct MoreFocus(std::collections::HashMap<WindowId, FocusHandle>);
impl Global for MoreFocus {}
#[derive(Default)]
struct MoreAnchor(std::collections::HashMap<WindowId, Bounds<Pixels>>);
impl Global for MoreAnchor {}
#[derive(Default)]
struct MorePanelHeight(std::collections::HashMap<WindowId, f32>);
impl Global for MorePanelHeight {}

pub(super) fn record_panel_height(height: f32, window: &mut Window, cx: &mut App) {
    if cx.try_global::<MorePanelHeight>().is_none() {
        cx.set_global(MorePanelHeight::default());
    }
    let previous = cx
        .global_mut::<MorePanelHeight>()
        .0
        .insert(window.window_handle().window_id(), height);
    if previous.is_none_or(|previous| (previous - height).abs() > 0.1) {
        window.refresh();
    }
}

pub(super) fn panel_top(window: &Window, cx: &App) -> f32 {
    let id = window.window_handle().window_id();
    let Some(anchor) = cx
        .try_global::<MoreAnchor>()
        .and_then(|state| state.0.get(&id))
    else {
        return 54.;
    };
    let height = cx
        .try_global::<MorePanelHeight>()
        .and_then(|state| state.0.get(&id))
        .copied()
        .unwrap_or(window.viewport_size().height.as_f32() - 70.);
    let below = anchor.bottom().as_f32() + 8.;
    let bottom = window.viewport_size().height.as_f32() - 12.;
    if below + height <= bottom {
        below
    } else {
        (anchor.top().as_f32() - height - 8.)
            .min(bottom - height)
            .max(54.)
    }
}

pub(super) fn panel_left(window: &Window, cx: &App) -> Option<f32> {
    cx.try_global::<MoreAnchor>()?
        .0
        .get(&window.window_handle().window_id())
        .map(|b| {
            b.origin
                .x
                .as_f32()
                .clamp(12., (window.viewport_size().width.as_f32() - 392.).max(12.))
        })
}

pub(super) fn focus_more(window: &mut Window, cx: &mut App) {
    if let Some(handle) = cx
        .try_global::<MoreFocus>()
        .and_then(|state| state.0.get(&window.window_handle().window_id()))
        .cloned()
    {
        window.focus(&handle, cx);
    }
}

fn select(
    id: &'static str,
    label: String,
    value: String,
    options: Vec<SelectOption>,
    disabled_options: Vec<SharedString>,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    change: impl Fn(String, &mut Window, &mut App) + 'static,
) -> Div {
    let disabled = options.is_empty();
    let toggle = actions.on_toggle_dropdown.clone();
    let close = toggle.clone();
    div()
        .on_children_prepainted(move |b, _, cx| audit::record(id.into(), b, cx))
        .child(
            BohrSelect::new(id, value, options)
                .accessible_label(label)
                .disabled(disabled)
                .disabled_options(disabled_options)
                .compact_surface(gpui::white(), pal.fg, gpui::rgb(0x858d99).into())
                .inline_metrics(34., 15.)
                .w(px(112.))
                .open(model.open_dropdown.as_deref() == Some(id))
                .on_toggle(move |open, w, cx| {
                    if let Some(cb) = &toggle {
                        cb(open.then(|| id.into()), w, cx);
                    }
                })
                .on_select(move |value, w, cx| {
                    change(value.to_string(), w, cx);
                    if let Some(cb) = &close {
                        cb(None, w, cx);
                    }
                }),
        )
}

pub(super) fn render(
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let project = &model.workshop.project;
    let options = data::color_options(project, model.active_part, model.tone, "local");
    let selected = data::selected_color(&options, &model.workshop_context_color);
    let current = options.iter().find(|option| option.id == selected);
    let value = current
        .map(|option| option.value.clone())
        .unwrap_or_else(|| "transparent".into());
    let label = current
        .map(|option| option.label.clone())
        .unwrap_or_default();
    let tone = model.tone;
    let enabled = current.is_some() && data::replace_color_rgb(&value, "#000000").is_some();
    let pick_color = actions.on_workshop_pick_color.clone();
    let color_id = selected
        .strip_prefix("control:")
        .and_then(|id| {
            project
                .active_editor()?
                .controls
                .iter()
                .find(|c| c.id == id)
        })
        .map(|control| {
            format!(
                "control:{}",
                workshop_control_key(control, project.unlinked.as_ref(), "local")
            )
        })
        .unwrap_or_else(|| selected.clone());
    // The source color input displays opaque RGB while its saved value keeps alpha.
    let mut swatch = crate::theme_cx::parse_css_color(&value).unwrap_or(gpui::black());
    swatch.a = 1.;
    let change = actions.on_workshop_context_color.clone();
    let dark = crate::ActiveThemeState::for_window(window, cx).is_some_and(|t| t.palette.is_dark);
    let background: Hsla = if dark {
        rgb(0x202226).into()
    } else {
        rgb(0xf8f9fb).into()
    };
    let more_focus =
        window.use_keyed_state("workshop-context-more-focus", cx, |_, cx| cx.focus_handle());
    let more_focus = more_focus.read(cx).clone();
    if cx.try_global::<MoreFocus>().is_none() {
        cx.set_global(MoreFocus::default());
    }
    if cx.try_global::<MoreAnchor>().is_none() {
        cx.set_global(MoreAnchor::default());
    }
    cx.global_mut::<MoreFocus>()
        .0
        .insert(window.window_handle().window_id(), more_focus.clone());
    if cx.try_global::<audit::NativeUiAudit>().is_some() {
        cx.global_mut::<audit::NativeUiAudit>()
            .elements
            .remove("appearance-workshop-more-focused");
    }
    let more = actions.on_workshop_tool.clone();
    let more_open = model.workshop_tool == Some(WorkshopTool::Context);
    let hover = pal.hover_bg;
    let mut bar = div()
        .on_children_prepainted(|b, _, cx| {
            audit::record("appearance-workshop-context-contents".into(), b, cx)
        })
        .id("appearance-workshop-context")
        .role(Role::Group)
        .aria_label(l(locale, "选中部件调整", "Selected Part"))
        .flex()
        .items_center()
        .gap(px(8.))
        .p(px(8.))
        .rounded(px(10.))
        .bg(background)
        .text_color(pal.fg)
        .text_size(px(15.))
        .line_height(px(24.75))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .id("appearance-workshop-direct-color")
                        .relative()
                        .role(Role::Button)
                        .aria_label(format!("{label}{}", l(locale, "颜色", " color")))
                        .aria_disabled(!enabled)
                        .w(px(36.))
                        .h(px(34.))
                        .p(px(2.))
                        .border_1()
                        .border_color(rgb(0x858d99))
                        .rounded(px(8.))
                        .bg(if dark { rgb(0x25282e) } else { rgb(0xffffff) })
                        .when(enabled, |d| {
                            d.focusable().tab_stop(true).cursor_pointer().on_click(
                                move |_, w, cx| {
                                    if let Some(cb) = &pick_color {
                                        cb(tone, color_id.clone(), value.clone(), w, cx);
                                    }
                                },
                            )
                        })
                        .child(div().size_full().rounded(px(3.)).bg(swatch))
                        .child(
                            canvas(
                                |b, _, _| b,
                                |b, _, _, cx| {
                                    audit::record(
                                        "appearance-workshop-direct-color".into(),
                                        vec![b],
                                        cx,
                                    )
                                },
                            )
                            .absolute()
                            .inset_0(),
                        ),
                )
                .child(select(
                    "appearance-workshop-color-target",
                    l(locale, "当前颜色对象", "Color Target").into(),
                    selected,
                    options
                        .iter()
                        .map(|option| SelectOption::new(option.id.clone(), option.label.clone()))
                        .collect(),
                    vec![],
                    model,
                    actions,
                    pal,
                    move |value, w, cx| {
                        if let Some(cb) = &change {
                            cb(value, w, cx);
                        }
                    },
                )),
        );
    if let Some(control) = data::material_control(project, model.active_part) {
        let key = workshop_control_key(control, project.unlinked.as_ref(), "local");
        let update = actions.on_workshop_set_value.clone();
        bar = bar.child(select(
            "appearance-workshop-direct-material",
            control.label.clone(),
            data::control_value(project, control, tone, "local"),
            control
                .options
                .iter()
                .flatten()
                .map(|value| SelectOption::new(value.clone(), value.clone()))
                .collect(),
            vec![],
            model,
            actions,
            pal,
            move |value, w, cx| {
                if let Some(cb) = &update {
                    cb(tone, key.clone(), value, w, cx);
                }
            },
        ));
    } else if let Some(control) = data::image_control(project, model.active_part) {
        let key = workshop_control_key(control, project.unlinked.as_ref(), "local");
        let import_key = key.clone();
        let update = actions.on_workshop_set_value.clone();
        let import = actions.on_workshop_pick_image.clone();
        let selected = data::image_selection(
            project,
            &data::control_value(project, control, tone, "local"),
        );
        let mut choices = vec![SelectOption::new("none", l(locale, "无图片", "No image"))];
        if selected == "current" {
            choices.push(SelectOption::new(
                "current",
                l(locale, "当前图片", "Current image"),
            ));
        }
        choices.extend(
            project
                .assets
                .iter()
                .flatten()
                .filter(|a| a.r#type == ThemeAssetType::Image)
                .map(|a| SelectOption::new(a.id.clone(), a.name.clone())),
        );
        let snapshot = project.clone();
        bar = bar.child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(select(
                    "appearance-workshop-direct-image",
                    format!("{}{}", control.label, l(locale, "素材", " asset")),
                    selected,
                    choices,
                    vec!["current".into()],
                    model,
                    actions,
                    pal,
                    move |value, w, cx| {
                        if let Some(value) = data::image_value(&snapshot, &value)
                            && let Some(cb) = &update
                        {
                            cb(tone, key.clone(), value, w, cx);
                        }
                    },
                ))
                .child(
                    div()
                        .id("appearance-workshop-direct-import")
                        .relative()
                        .role(Role::Button)
                        .aria_label(format!("{}{}", l(locale, "导入", "Import "), control.label))
                        .focusable()
                        .tab_stop(true)
                        .cursor_pointer()
                        .w(px(34.))
                        .h(px(34.75))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(8.))
                        .on_click(move |_, w, cx| {
                            if let Some(cb) = &import {
                                cb(tone, import_key.clone(), w, cx);
                            }
                        })
                        .child("＋")
                        .child(
                            canvas(
                                |b, _, _| b,
                                |b, _, _, cx| {
                                    audit::record(
                                        "appearance-workshop-direct-import".into(),
                                        vec![b],
                                        cx,
                                    )
                                },
                            )
                            .absolute()
                            .inset_0(),
                        ),
                ),
        );
    } else {
        bar = bar.child(div().text_color(pal.fg_muted).child(l(
            locale,
            "无独立材质参数",
            "No material parameter",
        )));
    }
    bar = bar.child(
        div()
            .id("appearance-workshop-context-more")
            .relative()
            .role(Role::Button)
            .aria_label(l(locale, "更多", "More"))
            .aria_expanded(more_open)
            .track_focus(&more_focus)
            .tab_stop(true)
            .cursor_pointer()
            .h(px(34.75))
            .px(px(8.))
            .rounded(px(8.))
            .flex()
            .items_center()
            .justify_center()
            .hover(move |s| s.bg(hover))
            .on_click(move |_, w, cx| {
                if let Some(cb) = &more {
                    cb((!more_open).then_some(WorkshopTool::Context), w, cx);
                }
            })
            .child(l(locale, "更多", "More"))
            .child(
                canvas(
                    |b, _, _| b,
                    move |b, _, w, cx| {
                        cx.global_mut::<MoreAnchor>()
                            .0
                            .insert(w.window_handle().window_id(), b);
                        audit::record("appearance-workshop-context-more".into(), vec![b], cx);
                        if more_focus.is_focused(w) {
                            audit::record("appearance-workshop-more-focused".into(), vec![b], cx);
                        }
                    },
                )
                .absolute()
                .inset_0(),
            ),
    );
    if cx.try_global::<audit::NativeUiAudit>().is_some() {
        let audit = cx.global_mut::<audit::NativeUiAudit>();
        audit.values.insert(
            "workshop-context-notice".into(),
            model.workshop_notice.clone(),
        );
        audit.elements.remove("appearance-workshop-context-notice");
    }
    if model.workshop_notice.is_empty() && model.source_error.is_empty() {
        return bar;
    }
    div()
        .id("appearance-workshop-context-stack")
        .flex()
        .flex_col()
        .items_start()
        .gap(px(4.))
        .text_color(pal.fg)
        .text_size(px(15.))
        .line_height(px(24.75))
        .child(bar)
        .when(!model.source_error.is_empty(), |d| {
            d.child(
                div()
                    .id("appearance-workshop-context-error")
                    .role(Role::Alert)
                    .max_w(px(440.))
                    .child(model.source_error.clone()),
            )
        })
        .when(!model.workshop_notice.is_empty(), |d| {
            d.child(
                div()
                    .on_children_prepainted(|bounds, _, cx| {
                        audit::record("appearance-workshop-context-notice".into(), bounds, cx);
                    })
                    .id("appearance-workshop-context-notice")
                    .role(Role::Status)
                    .w_full()
                    .max_w(px(440.))
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(8.))
                    .bg(pal.hover_bg)
                    .child(model.workshop_notice.clone()),
            )
        })
}
