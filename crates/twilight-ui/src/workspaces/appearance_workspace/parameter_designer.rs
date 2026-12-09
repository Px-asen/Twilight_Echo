//! Native parameter declaration form with the same bindings and defaults as Workshop.
use super::parameter_model::{self, ParameterDraft};
use crate::locale::{ActiveLocaleState, UiLocale, l};
use crate::{BohrButton, BohrButtonSize, BohrButtonVariant, BohrInput, BohrSelect, SelectOption};
use gpui::{prelude::*, *};
use std::rc::Rc;
use twilight_theme::*;

type Change = Rc<dyn Fn(WorkshopProject, &mut Window, &mut App)>;
#[derive(Default)]
struct Editor {
    draft: ParameterDraft,
    open: Option<String>,
}

#[derive(IntoElement)]
pub struct ParameterDesigner {
    pub project: WorkshopProject,
    pub on_change: Change,
}

fn field(
    state: &Entity<Editor>,
    key: &'static str,
    label: &str,
    value: String,
    rows: usize,
    disabled: bool,
    edit: impl Fn(&mut ThemeEditorControl, String) + 'static,
) -> Div {
    let target = state.clone();
    let mut input = BohrInput::new(format!("workshop-parameter-{key}"), value)
        .disabled(disabled)
        .on_change(move |value, w, cx| {
            target.update(cx, |editor, cx| {
                if let Some(control) = &mut editor.draft.value {
                    edit(control, value);
                }
                cx.notify();
            });
            w.refresh();
        });
    if rows > 1 {
        input = input.multiline(rows);
    }
    div()
        .flex()
        .flex_col()
        .gap(px(5.))
        .child(label.to_string())
        .child(input.w_full())
}
fn select(
    state: &Entity<Editor>,
    key: &'static str,
    label: &str,
    value: &str,
    options: Vec<SelectOption>,
    cx: &App,
    edit: impl Fn(&mut ThemeEditorControl, &str) + 'static,
) -> Div {
    let opened = state.read(cx).open.as_deref() == Some(key);
    let toggle = state.clone();
    let target = state.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(5.))
        .child(label.to_string())
        .child(
            BohrSelect::new(
                format!("workshop-parameter-{key}"),
                value.to_string(),
                options,
            )
            .open(opened)
            .w_full()
            .on_toggle(move |open, w, cx| {
                toggle.update(cx, |editor, cx| {
                    editor.open = open.then(|| key.into());
                    cx.notify();
                });
                w.refresh();
            })
            .on_select(move |value, w, cx| {
                target.update(cx, |editor, cx| {
                    if let Some(control) = &mut editor.draft.value {
                        edit(control, value);
                    }
                    editor.open = None;
                    cx.notify();
                });
                w.refresh();
            }),
        )
}
fn choices(items: &[(&str, &str)]) -> Vec<SelectOption> {
    items
        .iter()
        .map(|(id, label)| SelectOption::new(id.to_string(), label.to_string()))
        .collect()
}

impl RenderOnce for ParameterDesigner {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = ActiveLocaleState::current(cx);
        let state = window.use_keyed_state(
            format!("workshop-parameter-designer-{}", self.project.id),
            cx,
            |_, _| Editor::default(),
        );
        let project = Rc::new(self.project);
        let controls = project
            .active_editor()
            .map_or(&[][..], |editor| editor.controls.as_slice());
        let add = state.clone();
        let new = parameter_model::new_control_for(&project, locale);
        let mut content = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .text_size(px(14.))
            .child(l(
                locale,
                "为导出的主题声明可调参数。来源快照保留；新增声明随项目和成品导出。",
                "Declare adjustable parameters for the exported theme. Original snapshot values are kept; new declarations export with your project and package.",
            ))
            .child(
                BohrButton::new(
                    "workshop-parameter-add",
                    l(locale, "＋ 新增参数", "+ Add Parameter"),
                )
                    .disabled(controls.len() >= 512)
                    .on_click(move |_, w, cx| {
                        add.update(cx, |editor, cx| {
                            editor.draft = ParameterDraft {
                                value: Some(new.clone()),
                                ..Default::default()
                            };
                            cx.notify();
                        });
                        w.refresh();
                    }),
            );
        for (index, control) in controls.iter().enumerate() {
            let choose = state.clone();
            let chosen = control.clone();
            let id = control.id.clone();
            let mut row = div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .border_b_1()
                .border_color(rgb(0x8993a0).opacity(0.25))
                .pb(px(8.))
                .child(
                    BohrButton::new(
                        format!("workshop-parameter-edit-{id}"),
                        format!("{} · {}", control.label, control.group),
                    )
                    .variant(BohrButtonVariant::Ghost)
                    .on_click(move |_, w, cx| {
                        choose.update(cx, |editor, cx| {
                            editor.draft = ParameterDraft {
                                original_id: Some(chosen.id.clone()),
                                value: Some(chosen.clone()),
                                error: String::new(),
                            };
                            cx.notify();
                        });
                        w.refresh();
                    }),
                );
            let mut tools = div().flex().items_center().gap(px(4.));
            for (offset, label) in [(-1isize, "↑"), (1, "↓")] {
                let target = index as isize + offset;
                let enabled = (0..controls.len() as isize).contains(&target);
                let source = Rc::clone(&project);
                let callback = self.on_change.clone();
                tools = tools.child(
                    BohrButton::new(format!("workshop-parameter-move-{id}-{offset}"), label)
                        .size(BohrButtonSize::Sm)
                        .disabled(!enabled)
                        .on_click(move |_, w, cx| {
                            let mut next = source.as_ref().clone();
                            let mut order = next
                                .active_editor()
                                .map_or_else(Vec::new, |e| e.controls.clone());
                            if enabled {
                                order.swap(index, target as usize);
                                next.editor = Some(ThemeEditorDescriptor {
                                    schema_version: 1,
                                    controls: order,
                                });
                                callback(next, w, cx);
                            }
                        }),
                );
            }
            let copy_state = state.clone();
            let original = control.clone();
            let copy_source = Rc::clone(&project);
            let remove = self.on_change.clone();
            let remove_source = Rc::clone(&project);
            let remove_id = id.clone();
            tools = tools
                .child(
                    BohrButton::new(
                        format!("workshop-parameter-copy-{id}"),
                        l(locale, "复制", "Duplicate"),
                    )
                        .size(BohrButtonSize::Sm)
                        .disabled(controls.len() >= 512)
                        .on_click(move |_, w, cx| {
                            let mut copy = original.clone();
                            let stem = copy.id.chars().take(85).collect::<String>();
                            copy.id = format!("{stem}-copy");
                            let mut number = 2;
                            let controls = copy_source
                                .active_editor()
                                .map_or(&[][..], |e| e.controls.as_slice());
                            while controls.iter().any(|existing| existing.id == copy.id) {
                                copy.id = format!("{stem}-copy-{number}");
                                number += 1;
                            }
                            copy.label = if locale == UiLocale::ZhCn {
                                format!("{} 副本", copy.label)
                            } else {
                                format!("{} Copy", copy.label)
                            };
                            copy_state.update(cx, |editor, cx| {
                                editor.draft = ParameterDraft {
                                    value: Some(copy.clone()),
                                    ..Default::default()
                                };
                                cx.notify();
                            });
                            w.refresh();
                        }),
                )
                .child(
                    BohrButton::new(
                        format!("workshop-parameter-remove-{id}"),
                        l(locale, "删除", "Delete"),
                    )
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, cx| {
                            let mut next = remove_source.as_ref().clone();
                            parameter_model::remove(&mut next, &remove_id);
                            remove(next, w, cx)
                        }),
                );
            row = row.child(tools);
            content = content.child(row);
        }
        let draft = state.read(cx).draft.clone();
        let Some(control) = draft.value else {
            return content.into_any_element();
        };
        content = content.child(div().font_weight(FontWeight::SEMIBOLD).child(
            if draft.original_id.is_some() {
                l(locale, "编辑参数", "Edit Parameter")
            } else {
                l(locale, "新增参数", "New Parameter")
            },
        ));
        content = content
            .child(field(
                &state,
                "id",
                "ID",
                control.id.clone(),
                1,
                draft.original_id.is_some(),
                |c, v| c.id = v,
            ))
            .child(field(
                &state,
                "label",
                l(locale, "名称", "Label"),
                control.label.clone(),
                1,
                false,
                |c, v| c.label = v,
            ))
            .child(field(
                &state,
                "group",
                l(locale, "分组", "Group"),
                control.group.clone(),
                1,
                false,
                |c, v| c.group = v,
            ))
            .child(field(
                &state,
                "description",
                l(locale, "说明", "Description"),
                control.description.clone().unwrap_or_default(),
                2,
                false,
                |c, v| c.description = (!v.is_empty()).then_some(v),
            ));
        let kind = match control.r#type {
            ThemeEditorControlType::Color => "color",
            ThemeEditorControlType::Number => "number",
            ThemeEditorControlType::Select => "select",
            ThemeEditorControlType::Boolean => "boolean",
            ThemeEditorControlType::Image => "image",
            ThemeEditorControlType::Text => "text",
        };
        content = content.child(select(
            &state,
            "type",
            l(locale, "类型", "Type"),
            kind,
            choices(&[
                ("color", l(locale, "颜色", "Color")),
                ("number", l(locale, "数值", "Number")),
                ("select", l(locale, "选项", "Select")),
                ("boolean", l(locale, "开关", "Boolean")),
                ("image", l(locale, "图片", "Image")),
                ("text", l(locale, "文本", "Text")),
            ]),
            cx,
            |c, v| {
                let kind = match v {
                    "number" => ThemeEditorControlType::Number,
                    "select" => ThemeEditorControlType::Select,
                    "boolean" => ThemeEditorControlType::Boolean,
                    "image" => ThemeEditorControlType::Image,
                    "text" => ThemeEditorControlType::Text,
                    _ => ThemeEditorControlType::Color,
                };
                parameter_model::change_type(c, kind);
            },
        ));
        let tokens = THEME_TOKEN_DEFINITIONS
            .iter()
            .filter(|token| match control.r#type {
                ThemeEditorControlType::Color => token.kind == ThemeTokenKind::Color,
                ThemeEditorControlType::Number => {
                    matches!(token.kind, ThemeTokenKind::Number | ThemeTokenKind::Length)
                }
                ThemeEditorControlType::Select => token.kind == ThemeTokenKind::Enum,
                ThemeEditorControlType::Text => !matches!(
                    token.kind,
                    ThemeTokenKind::Enum | ThemeTokenKind::Number | ThemeTokenKind::Color
                ),
                _ => false,
            })
            .collect::<Vec<_>>();
        let binding = if control.token.is_some() {
            "token"
        } else if control.slot.is_some() {
            "slot"
        } else {
            "variable"
        };
        let mut bindings = choices(&[("variable", l(locale, "CSS 变量", "CSS Variable"))]);
        if !tokens.is_empty() {
            bindings.push(SelectOption::new(
                "token",
                l(locale, "宿主标准参数", "Host Token"),
            ));
        }
        if control.r#type == ThemeEditorControlType::Image {
            bindings.push(SelectOption::new(
                "slot",
                l(locale, "宿主图片槽", "Host Image Slot"),
            ));
        }
        let first_token = tokens.first().map(|token| token.id.to_string());
        content = content.child(select(
            &state,
            "binding",
            l(locale, "绑定", "Binding"),
            binding,
            bindings,
            cx,
            move |c, v| {
                c.variable = None;
                c.token = None;
                c.slot = None;
                match v {
                    "token" => c.token = first_token.clone(),
                    "slot" => c.slot = Some(ThemeIconSlot::NavigationHome),
                    _ => c.variable = Some("--workshop-custom".into()),
                }
            },
        ));
        if binding == "variable" {
            content = content.child(field(
                &state,
                "variable",
                l(locale, "变量", "Variable"),
                control.variable.clone().unwrap_or_default(),
                1,
                false,
                |c, v| c.variable = Some(v),
            ));
        }
        if binding == "token" {
            content = content.child(select(
                &state,
                "token",
                l(locale, "标准参数", "Host Token"),
                control.token.as_deref().unwrap_or_default(),
                tokens
                    .iter()
                    .map(|token| SelectOption::new(token.id, token.label))
                    .collect(),
                cx,
                |c, v| c.token = Some(v.into()),
            ));
        }
        if binding == "slot" {
            content = content.child(field(
                &state,
                "slot",
                l(locale, "图片槽", "Image Slot"),
                control
                    .slot
                    .map(|slot| slot.as_str().to_string())
                    .unwrap_or_default(),
                1,
                false,
                |c, v| c.slot = ThemeIconSlot::from_str_id(&v),
            ));
        }
        if binding != "slot" {
            content = content.child(field(
                &state,
                "selector",
                l(locale, "作用区域选择器", "Target CSS Selector"),
                control.selector.clone().unwrap_or_default(),
                1,
                false,
                |c, v| c.selector = (!v.is_empty()).then_some(v),
            ));
        }
        content = content
            .child(field(
                &state,
                "light-default",
                l(locale, "浅色默认值", "Light Default"),
                control.defaults.pure_white.clone(),
                1,
                false,
                |c, v| c.defaults.pure_white = v,
            ))
            .child(field(
                &state,
                "dark-default",
                l(locale, "深色默认值", "Dark Default"),
                control.defaults.dark.clone(),
                1,
                false,
                |c, v| c.defaults.dark = v,
            ));
        if control.r#type == ThemeEditorControlType::Number {
            for (key, label, value) in [
                ("min", l(locale, "最小值", "Min"), control.min),
                ("max", l(locale, "最大值", "Max"), control.max),
                ("step", l(locale, "步长", "Step"), control.step),
            ] {
                content = content.child(field(
                    &state,
                    key,
                    label,
                    value.map(|v| v.to_string()).unwrap_or_default(),
                    1,
                    false,
                    move |c, v| {
                        let value = v.parse().ok();
                        match key {
                            "min" => c.min = value,
                            "max" => c.max = value,
                            _ => c.step = value,
                        }
                    },
                ));
            }
            content = content.child(select(
                &state,
                "unit",
                l(locale, "单位", "Unit"),
                control.unit.as_deref().unwrap_or_default(),
                choices(&[
                    ("", l(locale, "无单位", "Unitless")),
                    ("px", "px"),
                    ("%", "%"),
                    ("ms", "ms"),
                    ("s", "s"),
                    ("deg", "deg"),
                    ("em", "em"),
                    ("rem", "rem"),
                ]),
                cx,
                |c, v| c.unit = Some(v.into()),
            ));
        }
        if control.r#type == ThemeEditorControlType::Select {
            content = content.child(field(
                &state,
                "options",
                l(locale, "选项（每行一个）", "Options (one per line)"),
                control.options.clone().unwrap_or_default().join("\n"),
                3,
                false,
                |c, v| {
                    c.options = Some(
                        v.lines()
                            .filter(|v| !v.is_empty())
                            .map(str::to_string)
                            .collect(),
                    )
                },
            ));
        }
        if control.r#type == ThemeEditorControlType::Boolean {
            content = content
                .child(field(
                    &state,
                    "checked",
                    l(locale, "开启值", "Checked Value"),
                    control.checked_value.clone().unwrap_or_else(|| "1".into()),
                    1,
                    false,
                    |c, v| c.checked_value = Some(v),
                ))
                .child(field(
                    &state,
                    "unchecked",
                    l(locale, "关闭值", "Unchecked Value"),
                    control
                        .unchecked_value
                        .clone()
                        .unwrap_or_else(|| "0".into()),
                    1,
                    false,
                    |c, v| c.unchecked_value = Some(v),
                ));
        }
        let error = parameter_model::validate_for(
            &project,
            draft.original_id.as_deref(),
            &control,
            locale,
        )
        .err();
        if let Some(error) = &error {
            content = content.child(div().text_color(rgb(0xc43e4b)).child(error.clone()));
        }
        let accept = state.clone();
        let cancel = state.clone();
        let callback = self.on_change;
        content
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        BohrButton::new(
                            "workshop-parameter-save",
                            l(locale, "保存参数声明", "Save Parameter"),
                        )
                            .disabled(error.is_some())
                            .on_click(move |_, w, cx| {
                                let current = accept.read(cx).draft.clone();
                                if let Some(control) = current.value {
                                    if parameter_model::validate_for(
                                        &project,
                                        current.original_id.as_deref(),
                                        &control,
                                        locale,
                                    )
                                    .is_ok()
                                    {
                                        let mut next = project.as_ref().clone();
                                        parameter_model::set(&mut next, control);
                                        callback(next, w, cx);
                                        accept.update(cx, |editor, cx| {
                                            editor.draft = Default::default();
                                            cx.notify();
                                        });
                                        w.refresh();
                                    }
                                }
                            }),
                    )
                    .child(
                        BohrButton::new(
                            "workshop-parameter-cancel",
                            l(locale, "取消", "Cancel"),
                        ).on_click(
                            move |_, w, cx| {
                                cancel.update(cx, |editor, cx| {
                                    editor.draft = Default::default();
                                    cx.notify();
                                });
                                w.refresh();
                            },
                        ),
                    ),
            )
            .into_any_element()
    }
}
