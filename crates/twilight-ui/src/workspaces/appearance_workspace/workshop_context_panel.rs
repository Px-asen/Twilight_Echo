use super::{
    model::*, workshop_context_data as data, workshop_parameter_controls as controls,
    workshop_parameter_data as parameter,
};
use crate::{
    BohrInput, BohrSelect, SelectOption, audit,
    locale::{UiLocale, l},
    workspaces::WorkspacePalette,
};
use gpui::{prelude::*, *};
use std::rc::Rc;
use twilight_theme::{ThemeTone, workshop_control_key};

fn button(
    id: String,
    label: String,
    pal: &WorkspacePalette,
    change: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    controls::button(id, label, true, pal, Rc::new(change))
}
pub(super) fn render(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let scroll = window
        .use_keyed_state("workshop-context-scroll", cx, |_, _| ScrollHandle::new())
        .read(cx)
        .clone();
    let observed_scroll = scroll.clone();
    let project = &model.workshop.project;
    let tone = model.tone;
    let project_tool = model.workshop_tool == Some(WorkshopTool::Project);
    let project_group = "项目".to_string();
    let group = if project_tool {
        &project_group
    } else {
        &model.workshop.active_simple_group
    };
    let search_state = window.use_keyed_state("workshop-context-search", cx, |_, _| String::new());
    let selected_group =
        window.use_keyed_state("workshop-context-selected-group", cx, |_, _| group.clone());
    if selected_group.read(cx) != group {
        selected_group.update(cx, |value, _| *value = group.clone());
        search_state.update(cx, |value, _| value.clear());
        scroll.set_offset(point(px(0.), px(0.)));
    }
    let search = search_state.read(cx).clone();
    if cx.try_global::<audit::NativeUiAudit>().is_some() {
        cx.global_mut::<audit::NativeUiAudit>()
            .values
            .insert("workshop-context-search".into(), search.clone());
    }
    let modified_state = window.use_keyed_state("workshop-context-modified", cx, |_, _| false);
    let modified = *modified_state.read(cx);
    let target_state =
        window.use_keyed_state("workshop-context-target", cx, |_, _| "local".to_string());
    let target = target_state.read(cx).clone();
    let files_state = window.use_keyed_state("ws-project-files-open", cx, |_, _| false);
    let files = *files_state.read(cx);
    let open_files = files_state.clone();
    let close = actions.on_workshop_tool.clone();
    let cancel_search = close.clone();
    let switch = actions.on_workshop_tool.clone();
    let preview = switch.clone();
    let toggle_group = actions.on_toggle_dropdown.clone();
    let change_group = actions.on_workshop_select_simple_group.clone();
    let close_group = actions.on_toggle_dropdown.clone();
    let mut groups: Vec<String> = WORKSHOP_SIMPLE_GROUPS
        .iter()
        .map(|s| s.to_string())
        .collect();
    groups.extend(["标准外观", "参数设计器", "背景皮肤", "高级 CSS"].map(str::to_string));
    for control in project
        .active_editor()
        .into_iter()
        .flat_map(|e| &e.controls)
    {
        if !groups.contains(&control.group) {
            groups.push(control.group.clone());
        }
    }
    let group_search = search_state.clone();
    let changed_search = search_state.clone();
    let changed_modified = modified_state.clone();
    let keys = parameter::filtered_keys(project, tone, group, &search, modified, &target);
    let reset_project = project.clone();
    let reset_keys = keys.clone();
    let reset = actions.on_workshop_replace_project.clone();
    let copy_project = project.clone();
    let copy_keys = keys;
    let copy_group = group.clone();
    let copy_target = target.clone();
    let copy = actions.on_workshop_copy_project.clone();
    let background =
        if crate::ActiveThemeState::for_window(window, cx).is_some_and(|t| t.palette.is_dark) {
            rgb(0x202226)
        } else {
            rgb(0xf8f9fb)
        };
    let mut panel = div()
        .id("appearance-workshop-context-panel")
        .relative()
        .w(px(380.))
        .max_w(window.viewport_size().width - px(24.))
        .max_h(window.viewport_size().height - px(70.))
        .overflow_y_scroll()
        .track_scroll(&scroll)
        .p(px(14.))
        .when(scroll.max_offset().y > px(0.), |d| d.pr(px(24.)))
        .rounded(px(10.))
        .bg(background)
        .shadow_lg()
        .text_color(pal.fg)
        .text_size(px(15.))
        .line_height(px(22.5))
        .flex()
        .flex_col()
        .gap(px(12.))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_between()
                .child(if project_tool {
                    l(locale, "项目与版本", "Project & Versions").to_string()
                } else if group == "高级 CSS" {
                    l(locale, "自定义 CSS", "Custom CSS").to_string()
                } else {
                    group.clone()
                })
                .child(button(
                    "appearance-workspace-ws-close".into(),
                    l(locale, "关闭", "Close").into(),
                    pal,
                    move |w, cx| {
                        if let Some(cb) = &close {
                            cb(None, w, cx);
                        }
                        super::workshop_context::focus_more(w, cx);
                    },
                )),
        )
        .child(
            div()
                .flex_shrink_0()
                .when(files, |d| {
                    d.child(super::workshop::render_project_files_collapsible(
                        id,
                        model,
                        actions,
                        pal,
                        locale,
                        true,
                        files_state,
                    ))
                })
                .when(!files, |d| {
                    d.child(
                        div()
                            .id("appearance-workshop-context-files")
                            .role(Role::Button)
                            .aria_label(l(locale, "项目与文件", "Project & Files"))
                            .aria_expanded(false)
                            .focusable()
                            .tab_stop(true)
                            .h(px(32.5))
                            .cursor_pointer()
                            .child(l(locale, "▸ 项目与文件", "▸ Project & Files"))
                            .on_click(move |_, w, cx| {
                                open_files.update(cx, |v, _| *v = true);
                                w.refresh();
                            }),
                    )
                }),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .gap(px(6.))
                .child(button(
                    "appearance-workspace-ws-tab-Diagnostics".into(),
                    l(locale, "检查与发布", "Diagnostics").into(),
                    pal,
                    move |w, cx| {
                        if let Some(cb) = &switch {
                            cb(Some(WorkshopTool::Diagnostics), w, cx)
                        }
                    },
                ))
                .child(button(
                    "appearance-workspace-ws-tab-PreviewOptions".into(),
                    l(locale, "预览选项", "Preview Options").into(),
                    pal,
                    move |w, cx| {
                        if let Some(cb) = &preview {
                            cb(Some(WorkshopTool::PreviewOptions), w, cx)
                        }
                    },
                )),
        )
        .when(!project_tool, |panel| {
            panel.child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(l(locale, "调整分组", "Group"))
                    .child(
                        BohrSelect::new(
                            "appearance-workshop-context-group",
                            group.clone(),
                            groups
                                .into_iter()
                                .map(|g| SelectOption::new(g.clone(), g))
                                .collect(),
                        )
                        .compact_surface(white(), pal.fg, rgb(0x858d99).into())
                        .inline_metrics(34., 15.)
                        .flex_1()
                        .open(model.open_dropdown.as_deref() == Some("ws-context-group"))
                        .on_toggle(move |open, w, cx| {
                            if let Some(cb) = &toggle_group {
                                cb(open.then(|| "ws-context-group".into()), w, cx)
                            }
                        })
                        .on_select(move |group, w, cx| {
                            group_search.update(cx, |value, _| value.clear());
                            if let Some(cb) = &change_group {
                                cb(group.to_string(), w, cx);
                            }
                            if let Some(cb) = &close_group {
                                cb(None, w, cx);
                            }
                        }),
                    ),
            )
        });
    let special = match group.as_str() {
        "项目" => Some(super::workshop_project_panel::render(
            id, model, actions, pal, locale,
        )),
        "图层与蒙版" => Some(super::workshop::render_layers_section(
            id, model, actions, pal, tone, locale,
        )),
        "素材库" => Some(super::workshop::render_assets_section(
            id, model, actions, pal, locale,
        )),
        "布局与模式" => Some(super::workshop::render_layout_section(
            id, model, actions, pal, locale,
        )),
        "高级 CSS" => Some(super::workshop::render_css_section(
            id, model, actions, pal, locale,
        )),
        "参数设计器" => Some(div().when_some(
            actions.on_workshop_replace_project.clone(),
            |d, on_change| {
                d.child(super::parameter_designer::ParameterDesigner {
                    project: project.clone(),
                    on_change,
                })
            },
        )),
        "背景皮肤" => Some(super::adjust_inspector::render_layer_scope_panel(
            id,
            model.active_layer_scope,
            if tone == ThemeTone::Dark {
                twilight_theme::AppearanceLayerTone::Dark
            } else {
                twilight_theme::AppearanceLayerTone::Light
            },
            model,
            actions,
            pal,
            locale,
            div().flex().flex_col().gap(px(8.)),
        )),
        _ => None,
    };
    if let Some(body) = special {
        return frame(panel.child(body.flex_shrink_0()), observed_scroll);
    }
    panel = panel
        .child(
            BohrInput::new("appearance-workshop-context-search", search.clone())
                .font_size(15.)
                .placeholder(l(locale, "搜索全部参数…", "Search parameters…"))
                .w(px(216.))
                .h(px(34.))
                .flex_shrink_0()
                .on_cancel(move |w, cx| {
                    if let Some(cb) = &cancel_search {
                        cb(None, w, cx);
                    }
                    super::workshop_context::focus_more(w, cx);
                })
                .on_change(move |value, w, cx| {
                    changed_search.update(cx, |v, _| *v = value);
                    w.refresh();
                }),
        )
        .child(
            div()
                .id("appearance-workshop-context-modified")
                .relative()
                .role(Role::CheckBox)
                .aria_selected(modified)
                .focusable()
                .tab_stop(true)
                .cursor_pointer()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .on_click(move |_, w, cx| {
                    changed_modified.update(cx, |v, _| *v = !*v);
                    w.refresh();
                })
                .child(
                    div()
                        .size(px(18.))
                        .border_1()
                        .border_color(pal.card_border)
                        .rounded(px(3.))
                        .bg(white())
                        .when(modified, |d| d.bg(rgb(0x414953)).text_color(white()))
                        .child(if modified { "✓" } else { "" }),
                )
                .child(l(locale, "仅查看修改项", "Modified only"))
                .child(
                    canvas(
                        |b, _, _| b,
                        |b, _, _, cx| {
                            audit::record(
                                "appearance-workshop-context-modified".into(),
                                vec![b],
                                cx,
                            )
                        },
                    )
                    .absolute()
                    .inset_0(),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .gap(px(8.))
                .child(button(
                    "appearance-workshop-context-reset".into(),
                    l(locale, "恢复当前分组", "Reset Group").into(),
                    pal,
                    move |w, cx| {
                        let mut next = reset_project.clone();
                        parameter::reset_filtered(&mut next, tone, &reset_keys);
                        if let Some(cb) = &reset {
                            cb(next, w, cx);
                        }
                    },
                ))
                .child(button(
                    "appearance-workshop-context-copy".into(),
                    if tone == ThemeTone::PureWhite {
                        "浅色 → 深色"
                    } else {
                        "深色 → 浅色"
                    }
                    .into(),
                    pal,
                    move |w, cx| {
                        let mut next = copy_project.clone();
                        parameter::copy_filtered(
                            &mut next,
                            tone,
                            &copy_keys,
                            &copy_target,
                            &copy_group,
                        );
                        if let Some(cb) = &copy {
                            cb(next, tone, w, cx);
                        }
                    },
                )),
        );
    let visible_controls: Vec<_> = data::group_controls(project, group, &search)
        .into_iter()
        .filter(|control| {
            !modified
                || project
                    .values
                    .for_tone(tone)
                    .contains_key(&workshop_control_key(
                        control,
                        project.unlinked.as_ref(),
                        &target,
                    ))
        })
        .collect();
    let visible_tokens: Vec<_> = data::group_tokens(group, &search)
        .into_iter()
        .filter(|token| !modified || project.tokens.for_tone(tone).contains_key(token.id))
        .collect();
    let mut rows = div().mt(px(-12.)).flex_shrink_0().flex().flex_col();
    if group == "配色" && search.is_empty() {
        let mut palette = div().flex().flex_wrap().gap(px(8.)).my(px(12.));
        for color in twilight_theme::theme_accent_palettes(tone) {
            let mut next = project.clone();
            parameter::apply_palette(&mut next, tone, color.value);
            let change = actions.on_workshop_replace_project.clone();
            let keyboard = change.clone();
            let keyed = next.clone();
            let label = format!("使用{}主题色", color.label);
            let name = format!("appearance-workshop-palette-{}", color.id);
            let audit_id = name.clone();
            let background = twilight_theme::parse_theme_rgb(color.value)
                .map(|c| crate::hsla_from_rgb_u8(c.r as u8, c.g as u8, c.b as u8, 1.))
                .unwrap_or(pal.primary);
            palette = palette.child(
                div()
                    .id(name)
                    .relative()
                    .role(Role::Button)
                    .aria_label(label)
                    .w(px(24.))
                    .h(px(32.5))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(0x858d99))
                    .bg(background)
                    .when(!model.workshop.checking_base, |d| {
                        d.focusable()
                            .tab_stop(true)
                            .cursor_pointer()
                            .on_click(move |_, w, cx| {
                                if let Some(cb) = &change {
                                    cb(next.clone(), w, cx)
                                }
                            })
                            .on_key_down(move |e, w, cx| {
                                if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                                    if let Some(cb) = &keyboard {
                                        cb(keyed.clone(), w, cx)
                                    }
                                    cx.stop_propagation()
                                }
                            })
                    })
                    .child(
                        canvas(
                            |b, _, _| b,
                            move |b, _, _, cx| audit::record(audit_id.clone(), vec![b], cx),
                        )
                        .absolute()
                        .inset_0(),
                    ),
            );
        }
        rows = rows.child(palette);
    }
    if visible_controls.iter().any(|control| {
        project
            .unlinked
            .as_ref()
            .and_then(|v| v.get(&control.id))
            .copied()
            .unwrap_or(false)
    }) {
        let target_state = target_state.clone();
        let toggle = actions.on_toggle_dropdown.clone();
        let close = toggle.clone();
        rows = rows.child(
            BohrSelect::new(
                "appearance-workshop-context-target",
                target.clone(),
                vec![
                    SelectOption::new("local", "本地"),
                    SelectOption::new("streaming", "流媒体"),
                ],
            )
            .accessible_label("编辑页面")
            .compact_surface(white(), pal.fg, rgb(0x858d99).into())
            .inline_metrics(34., 15.)
            .w(px(83.))
            .open(model.open_dropdown.as_deref() == Some("ws-context-target"))
            .on_toggle(move |open, w, cx| {
                if let Some(cb) = &toggle {
                    cb(open.then(|| "ws-context-target".into()), w, cx);
                }
            })
            .on_select(move |target, w, cx| {
                target_state.update(cx, |v, _| *v = target.to_string());
                if let Some(cb) = &close {
                    cb(None, w, cx);
                }
                w.refresh();
            }),
        );
    }
    if visible_controls.is_empty() && visible_tokens.is_empty() {
        rows = rows.child(div().mt(px(10.)).mb(px(12.)).text_size(px(12.)).child(l(
            locale,
            "没有匹配参数。可清空搜索，或新增参数。",
            "No matching parameters. Clear the search or add a parameter.",
        )));
    }
    for control in visible_controls {
        let key = workshop_control_key(control, project.unlinked.as_ref(), &target);
        if !modified || project.values.for_tone(tone).contains_key(&key) {
            rows = rows.child(controls::control(
                control, &target, model, actions, pal, window, cx,
            ));
        }
    }
    for token in visible_tokens {
        if !modified || project.tokens.for_tone(tone).contains_key(token.id) {
            rows = rows.child(controls::token(token, model, actions, pal, window, cx));
        }
    }
    frame(panel.child(rows), observed_scroll)
}
fn frame(panel: Stateful<Div>, observed_scroll: ScrollHandle) -> Stateful<Div> {
    div()
        .id("appearance-workshop-context-frame")
        .relative()
        .child(panel)
        .child(
            canvas(
                |b, _, _| b,
                move |_, _, w, cx| {
                    let bounds = observed_scroll.bounds();
                    super::workshop_context::record_panel_height(
                        bounds.size.height.as_f32(),
                        w,
                        cx,
                    );
                    audit::record("appearance-workshop-inspector".into(), vec![bounds], cx);
                },
            )
            .absolute()
            .inset_0(),
        )
}
