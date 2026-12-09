//! Native equivalents of ThemeAppearanceControl and declared WorkshopControl.
use super::{model::*, workshop_context_data as data, workshop_parameter_data as parameter};
use crate::{BohrInput, BohrSelect, BohrSlider, SelectOption, audit, workspaces::WorkspacePalette};
use gpui::{prelude::*, *};
use std::rc::Rc;
use twilight_theme::{
    ThemeAssetType, ThemeEditorControl, ThemeEditorControlType, ThemeTokenDefinition,
    ThemeTokenKind, parse_theme_rgb, theme_rgb_to_hex, workshop_control_key,
};

pub(super) type Change = Rc<dyn Fn(String, &mut Window, &mut App)>;
type Action = Rc<dyn Fn(&mut Window, &mut App)>;

pub(super) fn button(
    id: String,
    label: String,
    enabled: bool,
    pal: &WorkspacePalette,
    change: Action,
) -> Stateful<Div> {
    let hover = pal.hover_bg;
    let keyboard = change.clone();
    let observation = id.clone();
    div()
        .id(id)
        .relative()
        .role(Role::Button)
        .aria_label(label.clone())
        .aria_disabled(!enabled)
        .h(px(34.5))
        .px(px(8.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .bg(white())
        .border_1()
        .border_color(rgb(0x858d99))
        .when(!enabled, |d| d.opacity(0.45))
        .when(enabled, |d| {
            d.focusable()
                .tab_stop(true)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(move |_, w, cx| change(w, cx))
                .on_key_down(move |e, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                        keyboard(w, cx);
                        cx.stop_propagation();
                    }
                })
        })
        .child(label)
        .child(
            canvas(
                |b, _, _| b,
                move |b, _, _, cx| audit::record(observation.clone(), vec![b], cx),
            )
            .absolute()
            .inset_0(),
        )
}

fn select(
    id: String,
    label: String,
    value: String,
    options: Vec<SelectOption>,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    change: Change,
) -> BohrSelect {
    let toggle = actions.on_toggle_dropdown.clone();
    let close = toggle.clone();
    let key = id.clone();
    let open = model.open_dropdown.as_deref() == Some(id.as_str());
    BohrSelect::new(id, value, options)
        .accessible_label(label)
        .compact_surface(white(), pal.fg, rgb(0x858d99).into())
        .inline_metrics(34., 15.)
        .w_full()
        .open(open)
        .on_toggle(move |open, w, cx| {
            if let Some(cb) = &toggle {
                cb(open.then(|| key.clone()), w, cx);
            }
        })
        .on_select(move |value, w, cx| {
            change(value.to_string(), w, cx);
            if let Some(cb) = &close {
                cb(None, w, cx);
            }
        })
}

fn slider(
    id: String,
    label: String,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    change: Rc<dyn Fn(f64, bool, &mut Window, &mut App)>,
) -> Stateful<Div> {
    let keyboard = change.clone();
    let observation = id.clone();
    let ink: Hsla = rgb(0x414953).into();
    let width = Rc::new(std::cell::Cell::new(151.));
    let observed_width = width.clone();
    let ratio = crate::controls::range_value_to_ratio(value, min, max) as f32;
    div()
        .id(format!("{id}-focus"))
        .relative()
        .role(Role::Slider)
        .aria_label(label)
        .aria_value(parameter::number_text(value))
        .focusable()
        .tab_stop(true)
        .flex_1()
        .min_w(px(30.))
        .h(px(34.))
        .flex()
        .items_center()
        .on_key_down(move |e, w, cx| {
            let next = match e.keystroke.key.as_str() {
                "left" | "down" => value - step,
                "right" | "up" => value + step,
                "pageup" => value + step * 10.,
                "pagedown" => value - step * 10.,
                "home" => min,
                "end" => max,
                _ => return,
            };
            keyboard(next.clamp(min, max), true, w, cx);
            cx.stop_propagation();
        })
        .child(
            div()
                .absolute()
                .left(px(1.))
                .right(px(1.))
                .top(px(13.))
                .h(px(8.))
                .rounded(px(4.))
                .border_1()
                .border_color(rgb(0xb2b2b2))
                .bg(rgb(0xefefef))
                .overflow_hidden()
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .w(px(18.))
                        .h_full()
                        .bg(ink),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(18.))
                        .right(px(18.))
                        .h_full()
                        .child(div().h_full().w(relative(ratio)).bg(ink)),
                ),
        )
        .child(
            div()
                .absolute()
                .left(px(19.))
                .right(px(19.))
                .top(px(10.))
                .h(px(14.))
                .child(
                    div()
                        .absolute()
                        .left(relative(ratio))
                        .ml(px(-7.))
                        .size(px(14.))
                        .rounded_full()
                        .bg(ink),
                ),
        )
        .child(
            div().w_full().opacity(0.).child(
                BohrSlider::new(format!("{id}-track"), value, min, max)
                    .step(0.000001)
                    .on_change(move |value, committed, w, cx| {
                        let ratio = crate::controls::range_value_to_ratio(value, min, max);
                        let ratio = ((ratio * width.get() - 19.) / (width.get() - 38.).max(1.))
                            .clamp(0., 1.);
                        change(
                            crate::controls::ratio_to_range_value(ratio, min, max, step),
                            committed,
                            w,
                            cx,
                        );
                    }),
            ),
        )
        .child(
            canvas(
                |b, _, _| b,
                move |b, _, _, cx| {
                    observed_width.set(f64::from(b.size.width.as_f32()));
                    audit::record(observation.clone(), vec![b], cx);
                },
            )
            .absolute()
            .inset_0(),
        )
}

fn vertical_range(
    id: String,
    label: String,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    output: String,
    change: Rc<dyn Fn(f64, bool, &mut Window, &mut App)>,
) -> Div {
    div()
        .mt(px(10.))
        .mb(px(12.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.))
        .child(label.clone())
        .child(
            div()
                .w(px(151.))
                .child(slider(id, label, value, min, max, step, change)),
        )
        .child(output)
}

fn range_row(
    id: String,
    label: String,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    output: String,
    change: Rc<dyn Fn(f64, bool, &mut Window, &mut App)>,
) -> Div {
    div()
        .my(px(10.))
        .flex()
        .items_center()
        .gap(px(10.))
        .when(!label.is_empty(), |d| d.child(label.clone()))
        .child(slider(id, label, value, min, max, step, change))
        .child(div().flex_shrink_0().child(output))
}

fn color(
    id: String,
    label: String,
    key: String,
    value: String,
    change: Change,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
) -> Div {
    let parsed = parse_theme_rgb(&value).filter(|_| {
        value.starts_with('#')
            || value.starts_with("rgb(")
            || value.starts_with("rgba(")
            || value == "transparent"
    });
    let mut row = div().my(px(8.)).flex().flex_col().gap(px(8.));
    if let Some(parsed) = parsed {
        let pick = actions.on_workshop_pick_color.clone();
        let seed = value.clone();
        let tone = model.tone;
        let mut swatch =
            crate::theme_cx::parse_css_color(&theme_rgb_to_hex(parsed)).unwrap_or(black());
        swatch.a = 1.;
        let obs = format!("{id}-color");
        let audit_id = obs.clone();
        let alpha = (parsed.a * 100.).round();
        let rgb_value = theme_rgb_to_hex(parsed);
        row = row
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .id(obs)
                            .relative()
                            .role(Role::Button)
                            .aria_label(format!("{label}颜色"))
                            .focusable()
                            .tab_stop(true)
                            .w(px(50.))
                            .h(px(27.))
                            .p(px(4.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(rgb(0x858d99))
                            .bg(white())
                            .cursor_pointer()
                            .on_click(move |_, w, cx| {
                                if let Some(cb) = &pick {
                                    cb(tone, key.clone(), seed.clone(), w, cx);
                                }
                            })
                            .child(div().size_full().rounded(px(2.)).bg(swatch))
                            .child(
                                canvas(
                                    |b, _, _| b,
                                    move |b, _, _, cx| audit::record(audit_id.clone(), vec![b], cx),
                                )
                                .absolute()
                                .inset_0(),
                            ),
                    )
                    .child(label),
            )
            .child(div().child(range_row(
                format!("{id}-alpha"),
                "不透明度".into(),
                alpha,
                0.,
                100.,
                1.,
                format!("{alpha}%"),
                Rc::new(move |alpha, _, w, cx| {
                    let c = parse_theme_rgb(&rgb_value).unwrap();
                    change(
                        if alpha >= 100. {
                            rgb_value.clone()
                        } else {
                            format!(
                                "rgba({}, {}, {}, {})",
                                c.r.round(),
                                c.g.round(),
                                c.b.round(),
                                parameter::number_text(alpha.round() / 100.)
                            )
                        },
                        w,
                        cx,
                    );
                }),
            )));
    } else {
        row = row.child(div().text_color(pal.fg_muted).child("自定义颜色"));
    }
    row
}

fn raw_input(id: String, label: String, value: String, live: bool, change: Change) -> Div {
    let mut input = BohrInput::new(id, value)
        .font_size(15.)
        .w_full()
        .h(px(34.))
        .border_color(rgb(0x858d99))
        .rounded(px(8.));
    if live {
        input = input.on_change(move |value, w, cx| change(value, w, cx));
    } else {
        input = input
            .commit_on_blur()
            .on_submit(move |value, w, cx| change(value.into(), w, cx));
    }
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .when(!label.is_empty(), |d| d.child(label))
        .child(input)
}

pub(super) fn token(
    token: &ThemeTokenDefinition,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let project = &model.workshop.project;
    let tone = model.tone;
    let id = format!("appearance-ws-context-token-{}", token.id);
    let label = parameter::token_label(token);
    let value = data::token_value(project, token, tone);
    let modified = project.tokens.for_tone(tone).contains_key(token.id);
    let update = actions.on_set_token.clone();
    let continuous = actions.on_workshop_parameter_gesture.clone();
    let key = token.id.to_owned();
    let change: Change = Rc::new(move |value, w, cx| {
        if let Some(cb) = &continuous {
            cb("continuous", w, cx);
        }
        if let Some(cb) = &update {
            cb(tone, key.clone(), value, w, cx);
        }
    });
    let raw_state = window.use_keyed_state(format!("{id}-raw-state"), cx, |_, _| false);
    let raw = *raw_state.read(cx);
    let toggle = raw_state.clone();
    let mut reset_project = project.clone();
    reset_project
        .tokens
        .for_tone_mut(tone)
        .shift_remove(token.id);
    let reset = actions.on_workshop_replace_project.clone();
    let mut row = div()
        .w_full()
        .flex_shrink_0()
        .py(px(14.))
        .border_b_1()
        .border_color(pal.card_border)
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(label.clone())
                .when(modified, |d| {
                    d.child(div().text_size(px(12.)).child("已修改"))
                })
                .child(
                    button(
                        format!("{id}-raw"),
                        "‹/›".into(),
                        true,
                        pal,
                        Rc::new(move |w, cx| {
                            toggle.update(cx, |v, _| *v = !*v);
                            w.refresh();
                        }),
                    )
                    .aria_label(format!("编辑{label}的 CSS 值"))
                    .aria_expanded(raw),
                )
                .child(
                    button(
                        format!("{id}-reset"),
                        "↶".into(),
                        modified,
                        pal,
                        Rc::new(move |w, cx| {
                            if let Some(cb) = &reset {
                                cb(reset_project.clone(), w, cx);
                            }
                        }),
                    )
                    .aria_label(format!("恢复{label}")),
                ),
        );
    if let (Some(min), Some(max)) = (token.min, token.max) {
        let update = change.clone();
        let unit = token.unit.unwrap_or_default();
        let n = parameter::number(&value);
        let output = if token.kind == ThemeTokenKind::Number && max == 1. && token.unit.is_none() {
            format!("{}%", (n * 100.).round())
        } else {
            value.clone()
        };
        row = row.child(range_row(
            format!("{id}-range"),
            String::new(),
            n,
            min,
            max,
            token.step.unwrap_or(1.),
            output,
            Rc::new(move |value, _, w, cx| {
                update(format!("{}{unit}", parameter::number_text(value)), w, cx)
            }),
        ));
    } else if token.kind == ThemeTokenKind::Color {
        row = row.child(color(
            id.clone(),
            label.clone(),
            format!("token:{}", token.id),
            value.clone(),
            change.clone(),
            model,
            actions,
            pal,
        ));
    } else if token.kind == ThemeTokenKind::Gradient
        && value.starts_with("linear-gradient(")
        && !parameter::gradient_colors(&value).is_empty()
    {
        if let Some(gradient) = crate::native_style_surface::css_background(&value, window, cx) {
            row = row.child(
                div()
                    .h(px(40.))
                    .rounded(px(6.))
                    .overflow_hidden()
                    .child(gradient),
            );
        }
        let colors = parameter::gradient_colors(&value);
        let count = colors.len();
        for (index, stop) in colors.into_iter().enumerate() {
            let original = value.clone();
            let update = change.clone();
            row = row.child(color(
                format!("{id}-stop-{index}"),
                if count == 2 {
                    if index == 0 {
                        "起始颜色"
                    } else {
                        "结束颜色"
                    }
                    .into()
                } else {
                    format!("颜色 {}", index + 1)
                },
                format!("gradient:{index}:{}", token.id),
                stop,
                Rc::new(move |color, w, cx| {
                    update(
                        parameter::replace_gradient_color(&original, index, &color),
                        w,
                        cx,
                    )
                }),
                model,
                actions,
                pal,
            ));
        }
        let original = value.clone();
        let update = change.clone();
        let angle = parameter::gradient_angle(&value);
        row = row.child(vertical_range(
            format!("{id}-angle"),
            "方向".into(),
            angle,
            0.,
            360.,
            1.,
            format!("{angle}°"),
            Rc::new(move |angle, _, w, cx| {
                update(parameter::replace_gradient_angle(&original, angle), w, cx)
            }),
        ));
    } else if matches!(token.kind, ThemeTokenKind::Shadow | ThemeTokenKind::Easing) {
        let choices = if token.kind == ThemeTokenKind::Shadow {
            parameter::SHADOW_CHOICES
        } else {
            parameter::EASING_CHOICES
        };
        if token.kind == ThemeTokenKind::Shadow {
            row = row.child(
                div().flex().child(
                    div()
                        .shadow(crate::theme_cx::parse_css_shadows(&value))
                        .child("Aa"),
                ),
            );
        }
        let mut buttons = div().my(px(10.)).flex().flex_wrap().gap(px(6.));
        for (index, (name, option)) in choices.iter().enumerate() {
            let update = change.clone();
            let option = option.to_string();
            let active = value == option;
            buttons = buttons.child(
                button(
                    format!("{id}-choice-{index}"),
                    name.to_string(),
                    true,
                    pal,
                    Rc::new(move |w, cx| update(option.clone(), w, cx)),
                )
                .aria_selected(active),
            );
        }
        row = row
            .child(buttons)
            .when(!choices.iter().any(|(_, v)| *v == value), |d| {
                d.child(div().text_size(px(12.)).child("主题原有效果"))
            });
    } else if token.kind == ThemeTokenKind::Filter {
        for (index, (name, text, max, step, fallback, unit)) in [
            ("blur", "模糊", 100., 1., 0., "px"),
            ("saturate", "鲜艳度", 2., 0.01, 1., ""),
            ("brightness", "亮度", 2., 0.01, 1., ""),
        ]
        .into_iter()
        .enumerate()
        {
            let n = parameter::filter_value(&value, name, fallback);
            let original = value.clone();
            let update = change.clone();
            let output = if unit.is_empty() {
                format!("{}%", (n * 100.).round())
            } else {
                format!("{}{unit}", parameter::number_text(n))
            };
            row = row.child(
                vertical_range(
                    format!("{id}-{name}"),
                    text.into(),
                    n,
                    0.,
                    max,
                    step,
                    output,
                    Rc::new(move |n, _, w, cx| {
                        update(parameter::replace_filter(&original, name, unit, n), w, cx)
                    }),
                )
                .when(index > 0, |d| d.mt(px(0.))),
            );
        }
    } else if let Some(options) = token.options {
        row = row.child(select(
            id.clone(),
            label.clone(),
            value.clone(),
            options.iter().map(|v| SelectOption::new(*v, *v)).collect(),
            model,
            actions,
            pal,
            change.clone(),
        ));
    }
    if raw {
        row = row.child(
            raw_input(
                format!("{id}-value"),
                format!("{label} · CSS"),
                value,
                false,
                change,
            )
            .mb(px(12.)),
        );
    }
    row
}

pub(super) fn control(
    control: &ThemeEditorControl,
    target: &str,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let project = &model.workshop.project;
    let tone = model.tone;
    let key = workshop_control_key(control, project.unlinked.as_ref(), target);
    let id = format!("appearance-ws-context-control-{}", control.id);
    let value = data::control_value(project, control, tone, target);
    let modified = project.values.for_tone(tone).contains_key(&key);
    let update = actions.on_workshop_set_value.clone();
    let continuous = matches!(
        control.r#type,
        ThemeEditorControlType::Color
            | ThemeEditorControlType::Number
            | ThemeEditorControlType::Text
    );
    let input = actions.on_workshop_parameter_gesture.clone();
    let value_key = key.clone();
    let change: Change = Rc::new(move |value, w, cx| {
        if continuous && let Some(cb) = &input {
            cb("continuous", w, cx);
        }
        if let Some(cb) = &update {
            cb(tone, value_key.clone(), value, w, cx);
        }
    });
    let mut reset_project = project.clone();
    reset_project.values.for_tone_mut(tone).shift_remove(&key);
    let reset = actions.on_workshop_replace_project.clone();
    let mut row = div()
        .w_full()
        .flex_shrink_0()
        .py(px(14.))
        .border_b_1()
        .border_color(pal.card_border)
        .flex()
        .flex_col()
        .child(
            div()
                .mb(px(10.))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(control.label.clone())
                .when(modified, |d| {
                    d.child(
                        div()
                            .rounded(px(5.))
                            .px(px(8.))
                            .bg(pal.hover_bg)
                            .text_size(px(12.))
                            .child("已修改"),
                    )
                })
                .child(div().flex_1())
                .child(
                    button(
                        format!("{id}-reset"),
                        "↶".into(),
                        modified,
                        pal,
                        Rc::new(move |w, cx| {
                            if let Some(cb) = &reset {
                                cb(reset_project.clone(), w, cx);
                            }
                        }),
                    )
                    .aria_label(format!("恢复{}", control.label)),
                ),
        );
    if let Some(description) = &control.description {
        row = row.child(
            div()
                .mb(px(14.))
                .text_size(px(12.))
                .child(description.clone()),
        );
    }
    if control.targets.is_some() {
        let unlinked = project
            .unlinked
            .as_ref()
            .and_then(|m| m.get(&control.id))
            .copied()
            .unwrap_or(false);
        let mut linked_project = project.clone();
        parameter::toggle_link(&mut linked_project, control, target);
        let cb = actions.on_workshop_replace_project.clone();
        row = row.child(
            button(
                format!("{id}-link"),
                if unlinked {
                    "重新同步本地与流媒体"
                } else {
                    "解除本地／流媒体同步"
                }
                .into(),
                true,
                pal,
                Rc::new(move |w, cx| {
                    if let Some(cb) = &cb {
                        cb(linked_project.clone(), w, cx);
                    }
                }),
            )
            .self_start(),
        );
    }
    match control.r#type {
        ThemeEditorControlType::Color => {
            row = row.child(
                color(
                    id.clone(),
                    control.label.clone(),
                    format!("control:{key}"),
                    value.clone(),
                    change.clone(),
                    model,
                    actions,
                    pal,
                )
                .mt(px(0.)),
            );
            let state = window.use_keyed_state(format!("{id}-raw-state"), cx, |_, _| false);
            let open = *state.read(cx);
            let toggle = state.clone();
            let observation = format!("{id}-raw");
            row = row.child(
                div()
                    .id(format!("{id}-raw"))
                    .relative()
                    .role(Role::Button)
                    .aria_label("颜色值")
                    .aria_expanded(open)
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .mt(px(6.))
                    .child(if open {
                        "▾ 颜色值"
                    } else {
                        "▸ 颜色值"
                    })
                    .on_click(move |_, w, cx| {
                        toggle.update(cx, |v, _| *v = !*v);
                        w.refresh();
                    })
                    .child(
                        canvas(
                            |b, _, _| b,
                            move |b, _, _, cx| audit::record(observation.clone(), vec![b], cx),
                        )
                        .absolute()
                        .inset_0(),
                    ),
            );
            if open {
                row = row.child(
                    raw_input(
                        format!("{id}-value"),
                        String::new(),
                        value.clone(),
                        true,
                        change.clone(),
                    )
                    .w(px(216.)),
                );
            }
        }
        ThemeEditorControlType::Number => {
            let n = parameter::number(&value);
            let unit = parameter::number_unit(control);
            let slider_unit = unit.clone();
            let slider_change = change.clone();
            let input_change = change.clone();
            let exact = raw_input(
                format!("{id}-value"),
                String::new(),
                parameter::number_text(n),
                true,
                Rc::new(move |raw, w, cx| {
                    if raw.parse::<f64>().is_ok() {
                        input_change(format!("{raw}{unit}"), w, cx);
                    }
                }),
            );
            let gesture_state =
                window.use_keyed_state(format!("{id}-gesture"), cx, |_, _| (false, false));
            let pointer_state = gesture_state.clone();
            let cancel_state = gesture_state.clone();
            let gesture = actions.on_workshop_parameter_gesture.clone();
            let cancel = gesture.clone();
            let focus = window
                .use_keyed_state(format!("{id}-range-focus"), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone();
            let pointer_focus = focus.clone();
            let range = slider(
                format!("{id}-range"),
                control.label.clone(),
                n,
                control.min.unwrap_or(0.),
                control.max.unwrap_or(100.),
                control.step.unwrap_or(1.),
                Rc::new(move |n, committed, w, cx| {
                    let (active, cancelled) = *pointer_state.read(cx);
                    if cancelled {
                        if committed {
                            pointer_state.update(cx, |v, _| *v = (false, false));
                        }
                        return;
                    }
                    if !committed && !active {
                        pointer_state.update(cx, |v, _| v.0 = true);
                        if let Some(cb) = &gesture {
                            cb("begin", w, cx);
                        }
                    }
                    slider_change(format!("{}{slider_unit}", parameter::number_text(n)), w, cx);
                    if committed && active {
                        pointer_state.update(cx, |v, _| *v = (false, false));
                        if let Some(cb) = &gesture {
                            cb("end", w, cx);
                        }
                    }
                }),
            )
            .track_focus(&focus)
            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                w.focus(&pointer_focus, cx)
            })
            .on_key_down(move |event, w, cx| {
                if event.keystroke.key == "escape" && cancel_state.read(cx).0 {
                    cancel_state.update(cx, |v, _| *v = (false, true));
                    if let Some(cb) = &cancel {
                        cb("cancel", w, cx);
                    }
                    cx.stop_propagation();
                }
            });
            row = row.child(
                div().flex().flex_col().gap(px(8.)).child(range).child(
                    div()
                        .flex()
                        .items_center()
                        .child(div().flex_1().child(exact))
                        .when(control.unit.is_some(), |d| {
                            d.child(control.unit.clone().unwrap_or_default())
                        }),
                ),
            );
        }
        ThemeEditorControlType::Select => {
            row = row.child(select(
                id.clone(),
                control.label.clone(),
                value.clone(),
                control
                    .options
                    .iter()
                    .flatten()
                    .map(|v| SelectOption::new(v.clone(), v.clone()))
                    .collect(),
                model,
                actions,
                pal,
                change.clone(),
            ))
        }
        ThemeEditorControlType::Boolean => {
            let checked = value == control.checked_value.as_deref().unwrap_or("1");
            let next = if checked {
                control.unchecked_value.as_deref().unwrap_or("0")
            } else {
                control.checked_value.as_deref().unwrap_or("1")
            }
            .to_owned();
            let mouse = change.clone();
            let keyboard = change.clone();
            let keyboard_next = next.clone();
            let observation = id.clone();
            row = row.child(
                div()
                    .id(id.clone())
                    .relative()
                    .role(Role::CheckBox)
                    .aria_label(control.label.clone())
                    .aria_selected(checked)
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .mt(px(2.))
                    .mb(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .on_click(move |_, w, cx| mouse(next.clone(), w, cx))
                    .on_key_down(move |e, w, cx| {
                        if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                            keyboard(keyboard_next.clone(), w, cx);
                            cx.stop_propagation();
                        }
                    })
                    .child(
                        div()
                            .size(px(18.))
                            .border_1()
                            .border_color(pal.card_border)
                            .rounded(px(3.))
                            .bg(white())
                            .when(checked, |d| d.bg(rgb(0x414953)).text_color(white()))
                            .child(if checked { "✓" } else { "" }),
                    )
                    .child(if checked { "已开启" } else { "已关闭" })
                    .child(
                        canvas(
                            |b, _, _| b,
                            move |b, _, _, cx| audit::record(observation.clone(), vec![b], cx),
                        )
                        .absolute()
                        .inset_0(),
                    ),
            );
        }
        ThemeEditorControlType::Image => {
            let selected =
                window.use_keyed_state(format!("{id}-image-selection"), cx, |_, _| String::new());
            let selection = selected.read(cx).clone();
            let import = actions.on_workshop_pick_image.clone();
            let import_key = key.clone();
            let source = crate::native_style_surface::css_background(
                &format!("{value} center/contain no-repeat"),
                window,
                cx,
            );
            row = row.child(
                div()
                    .h(px(100.))
                    .w_full()
                    .rounded(px(6.))
                    .overflow_hidden()
                    .when_some(source, |d, source| d.child(source)),
            );
            row = row.child(
                button(
                    format!("{id}-import"),
                    "导入图片".into(),
                    true,
                    pal,
                    Rc::new(move |w, cx| {
                        if let Some(cb) = &import {
                            cb(tone, import_key.clone(), w, cx);
                        }
                    }),
                )
                .self_start(),
            );
            let snapshot = project.clone();
            let update = change.clone();
            let image_change: Change = Rc::new(move |selection, w, cx| {
                if let Some(value) = data::image_value(&snapshot, &selection) {
                    selected.update(cx, |v, _| *v = selection);
                    update(value, w, cx);
                }
            });
            let mut choices = vec![SelectOption::new("", "使用已导入图片…")];
            choices.extend(
                project
                    .assets
                    .iter()
                    .flatten()
                    .filter(|a| a.r#type == ThemeAssetType::Image)
                    .map(|a| SelectOption::new(a.id.clone(), a.name.clone())),
            );
            row = row.child(
                select(
                    format!("{id}-asset"),
                    "使用素材库图片".into(),
                    selection,
                    choices,
                    model,
                    actions,
                    pal,
                    image_change,
                )
                .disabled_options(vec!["".into()]),
            );
            let remove = change.clone();
            row = row.child(
                button(
                    format!("{id}-remove"),
                    "移除图片".into(),
                    true,
                    pal,
                    Rc::new(move |w, cx| remove("none".into(), w, cx)),
                )
                .self_start(),
            );
        }
        ThemeEditorControlType::Text => {
            row = row.child(raw_input(
                id.clone(),
                String::new(),
                value.clone(),
                true,
                change.clone(),
            ))
        }
    }
    if control.r#type != ThemeEditorControlType::Image {
        row = row.child(
            div()
                .text_size(px(12.))
                .line_height(px(19.2))
                .when(control.r#type == ThemeEditorControlType::Number, |d| {
                    d.mt(px(14.)).line_height(px(22.5))
                })
                .text_color(pal.fg_muted)
                .child(value),
        );
    }
    row
}
