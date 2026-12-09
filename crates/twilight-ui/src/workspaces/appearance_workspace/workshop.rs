//! Native GPUI Theme Workshop inspector (`Simple` | `Professional`, 6 starter templates,
//! 7 surfaces x 8 layers, 4x4 ThemeShellGrid brush/painter + layout presets, 11 simple groups,
//! parameter designer + custom CSS, assets manager, lightningcss diagnostics + 1-click repair,
//! live trial, `.teworkshop`/`.tep` import/export/apply/uninstall).

use super::super::{
    WorkspacePalette, badge_pill, labeled_slider_row, labeled_switch_row, section_heading,
};
use super::model::{
    AppearanceWorkspaceActions, AppearanceWorkspaceModel, AppearanceWorkspaceTab,
    WORKSHOP_SIMPLE_GROUPS, WorkshopMode, WorkshopPreviewState, WorkshopTool,
    is_simple_workshop_token, workshop_simple_group_label, workshop_surface_label,
    workshop_token_group,
};
use crate::audit;
use crate::controls::{BohrButton, BohrButtonSize, BohrButtonVariant, BohrInput};
use crate::locale::{ActiveLocaleState, UiLocale, l};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, ElementId, Entity, FontWeight, InteractiveElement as _, ParentElement, SharedString,
    StatefulInteractiveElement as _, Styled, Window, canvas, div, px,
};
use std::rc::Rc;
use twilight_theme::{
    THEME_TOKEN_DEFINITIONS, ThemeAssetType, ThemeShellGridArea, ThemeShellNavigationMode,
    ThemeShellSlotId, ThemeShellTrackId, ThemeTone, WORKSHOP_SURFACES, WORKSHOP_TEMPLATE_IDS,
    WorkshopLayer, WorkshopLayerAttachment, WorkshopLayerFit, WorkshopLayerKind,
    WorkshopLayerStateCondition,
};

pub(crate) fn render_workshop_inspector(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    on_preview_state: Option<Rc<dyn Fn(WorkshopPreviewState, &mut Window, &mut App)>>,
    on_preview_zoom: Option<Rc<dyn Fn(f32, &mut Window, &mut App)>>,
    window: &mut Window,
    cx: &mut App,
) -> Option<gpui::Stateful<gpui::Div>> {
    if model.active_tab != AppearanceWorkspaceTab::Workshop {
        return None;
    }
    let tool = model.workshop_tool?;
    let locale = ActiveLocaleState::current(cx);
    if matches!(tool, WorkshopTool::Context | WorkshopTool::Project) {
        return Some(super::workshop_context_panel::render(
            id, model, actions, pal, locale, window, cx,
        ));
    }
    let files_open_state = window.use_keyed_state("ws-project-files-open", cx, |_, _| false);
    let files_open = *files_open_state.read(cx);

    if tool != WorkshopTool::All {
        let close = actions.on_workshop_tool.clone();
        let body = match tool {
            WorkshopTool::Project => render_project_meta_section(id, model, actions, pal, locale),
            WorkshopTool::Css => render_css_section(id, model, actions, pal, locale),
            WorkshopTool::Layers => {
                render_layers_section(id, model, actions, pal, model.tone, locale)
            }
            WorkshopTool::LayerProperties => {
                super::layer_fields::render(id, model, actions, locale)
            }
            WorkshopTool::Assets => render_assets_section(id, model, actions, pal, locale),
            WorkshopTool::Diagnostics => {
                render_diagnostics_section(id, model, actions, pal, locale,window,cx)
            }
            WorkshopTool::PreviewOptions => {
                let local_state =
                    window.use_keyed_state("ws-preview-state", cx, |_, _| model.preview_state);
                let local_zoom =
                    window.use_keyed_state("ws-preview-zoom", cx, |_, _| model.preview_zoom);
                let active_preview_state = if on_preview_state.is_some() {
                    model.preview_state
                } else {
                    *local_state.read(cx)
                };
                let active_preview_zoom = if on_preview_zoom.is_some() {
                    model.camera.zoom as f32
                } else {
                    *local_zoom.read(cx)
                };

                let mut widths = div().flex().flex_wrap().gap(px(5.));
                for width in [640u16, 760, 1180, 1600] {
                    let cb = actions.on_workshop_width.clone();
                    widths = widths.child(
                        BohrButton::new(format!("{id}-ws-width-{width}"), format!("{width} px"))
                            .active(model.workshop_width == width)
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &cb {
                                    cb(width, w, a)
                                }
                            }),
                    );
                }
                let mut surfaces = div().flex().flex_wrap().gap(px(5.));
                for &surface in WORKSHOP_SURFACES {
                    let cb = actions.on_workshop_select_surface.clone();
                    surfaces = surfaces.child(
                        BohrButton::new(
                            format!("{id}-ws-preview-surface-{}", surface.as_str()),
                            workshop_surface_label(surface, locale),
                        )
                        .active(model.workshop.active_surface == surface)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &cb {
                                cb(surface, w, a)
                            }
                        }),
                    );
                }
                let mut states_row = div().flex().flex_wrap().gap(px(5.));
                for &st in WorkshopPreviewState::ALL {
                    let cb = on_preview_state.clone();
                    let local_st = local_state.clone();
                    let has_ext = cb.is_some();
                    states_row = states_row.child(
                        BohrButton::new(
                            format!("{id}-ws-preview-state-{}", st.as_str()),
                            st.localized_label(locale),
                        )
                        .active(active_preview_state == st)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if !has_ext {
                                local_st.update(a, |v, _| *v = st);
                                w.refresh();
                            }
                            if let Some(cb) = &cb {
                                cb(st, w, a);
                            }
                        }),
                    );
                }
                let mut zooms_row = div().flex().flex_wrap().gap(px(5.));
                for (zoom_val, zoom_lbl, zoom_key) in [
                    (0.50f32, "50%", "50"),
                    (0.65f32, "65%", "65"),
                    (0.80f32, "80%", "80"),
                    (1.00f32, "100%", "100"),
                ] {
                    let cb = on_preview_zoom.clone();
                    let local_z = local_zoom.clone();
                    let has_ext = cb.is_some();
                    zooms_row = zooms_row.child(
                        BohrButton::new(format!("{id}-ws-preview-zoom-{zoom_key}"), zoom_lbl)
                            .active((active_preview_zoom - zoom_val).abs() < 0.01)
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if !has_ext {
                                    local_z.update(a, |v, _| *v = zoom_val);
                                    w.refresh();
                                }
                                if let Some(cb) = &cb {
                                    cb(zoom_val, w, a);
                                }
                            }),
                    );
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child({
                        let cb = actions.on_workshop_canvas_editing.clone();
                        let enabled = model.workshop_canvas_editing;
                        BohrButton::new(
                            format!("{id}-ws-canvas-mode"),
                            if enabled {
                                l(locale, "画布编辑", "Canvas Edit")
                            } else {
                                l(locale, "体验控件", "Try Controls")
                            },
                        )
                        .active(enabled)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, cx| {
                            if let Some(cb) = &cb {
                                cb(!enabled, w, cx)
                            }
                        })
                    })
                    .child(l(locale, "预览宽度", "Preview Width"))
                    .child(widths)
                    .child(l(locale, "页面区域", "Preview Surface"))
                    .child(surfaces)
                    .child(l(locale, "预览状态", "Preview State"))
                    .child(states_row)
                    .child(l(locale, "预览缩放", "Preview Zoom"))
                    .child(zooms_row)
            }
            WorkshopTool::Parameters => {
                let mut panel = div();
                if let Some(on_change) = actions.on_workshop_replace_project.clone() {
                    panel = panel.child(super::parameter_designer::ParameterDesigner {
                        project: model.workshop.project.clone(),
                        on_change,
                    });
                }
                panel
            }
            WorkshopTool::Skin => super::adjust_inspector::render_layer_scope_panel(
                id,
                model.active_layer_scope,
                if model.tone == ThemeTone::Dark {
                    twilight_theme::AppearanceLayerTone::Dark
                } else {
                    twilight_theme::AppearanceLayerTone::Light
                },
                model,
                actions,
                pal,
                locale,
                div().flex().flex_col().gap(px(8.)),
            ),
            WorkshopTool::All | WorkshopTool::Context => unreachable!(),
        };
        let mut panel = div()
            .id(format!("{id}-workshop-tool-{tool:?}"))
            .relative()
            .w(px(380.))
            .max_w(window.viewport_size().width - px(24.))
            .max_h(window.viewport_size().height - px(tool.top() + 56.))
            .overflow_y_scroll()
            .p(px(14.))
            .bg(pal.card_bg)
            .rounded(px(10.))
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(tool.localized_title(locale))
                    .child(
                        BohrButton::new(format!("{id}-ws-close"), l(locale, "关闭", "Close"))
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &close {
                                    cb(None, w, a)
                                }
                            }),
                    ),
            )
            .child(workshop_tool_tabs(id, tool, model, actions, locale))
            .when(tool == WorkshopTool::Project, |d| {
                d.child(render_project_files_collapsible(
                    id,
                    model,
                    actions,
                    pal,
                    locale,
                    files_open,
                    files_open_state.clone(),
                ))
            })
            .child(body);
        return Some(
            panel.child(
                canvas(
                    |b, _, _| b,
                    |b, _, _, cx| {
                        audit::record("appearance-workshop-inspector".into(), vec![b], cx)
                    },
                )
                .absolute()
                .inset_0(),
            ),
        );
    }

    let ws = &model.workshop;
    let tone = model.tone;

    let on_simple = actions.on_workshop_mode.clone();
    let on_pro = actions.on_workshop_mode.clone();
    let on_live = actions.on_workshop_toggle_live_preview.clone();
    let on_apply = actions.on_workshop_apply.clone();
    let on_uninstall = actions.on_workshop_uninstall.clone();
    let on_import = actions.on_workshop_import.clone();
    let on_export_tep = actions.on_workshop_export_tep.clone();
    let on_export_ws = actions.on_workshop_export_project.clone();
    let close = actions.on_workshop_tool.clone();

    let mut template_row = div().flex().flex_wrap().gap(px(4.0));
    for &tpl in WORKSHOP_TEMPLATE_IDS {
        let on_tpl = actions.on_workshop_template.clone();
        template_row = template_row.child(
            BohrButton::new(format!("{id}-ws-tpl-{tpl}"), template_label(tpl, locale))
                .variant(BohrButtonVariant::Ghost)
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &on_tpl {
                        cb(tpl.into(), w, a);
                    }
                }),
        );
    }

    let mut group_tabs = div().flex().flex_wrap().gap(px(4.0));
    for &grp in WORKSHOP_SIMPLE_GROUPS {
        let active = ws.active_simple_group == grp;
        let cb = actions.on_workshop_select_simple_group.clone();
        group_tabs = group_tabs.child(
            BohrButton::new(
                format!("{id}-ws-grp-{grp}"),
                workshop_simple_group_label(grp, locale),
            )
            .variant(if active {
                BohrButtonVariant::Primary
            } else {
                BohrButtonVariant::Ghost
            })
            .size(BohrButtonSize::Sm)
            .on_click(move |_, w, a| {
                if let Some(cb) = &cb {
                    cb(grp.into(), w, a);
                }
            }),
        );
    }

    let body = match (ws.mode, ws.active_simple_group.as_str()) {
        (_, "项目") => render_project_meta_section(id, model, actions, pal, locale),
        (_, "图层与蒙版") => render_layers_section(id, model, actions, pal, tone, locale),
        (_, "素材库") => render_assets_section(id, model, actions, pal, locale),
        (_, "布局与模式") => render_layout_section(id, model, actions, pal, locale),
        (WorkshopMode::Professional, _) => div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(render_tokens_section(
                id, model, actions, pal, tone, true, locale,
            ))
            .child(render_css_section(id, model, actions, pal, locale))
            .child(render_layers_section(id, model, actions, pal, tone, locale))
            .child(render_layout_section(id, model, actions, pal, locale)),
        (WorkshopMode::Simple, _) => {
            render_tokens_section(id, model, actions, pal, tone, false, locale)
        }
    };

    let diag_section = render_diagnostics_section(id, model, actions, pal, locale,window,cx);

    let mut card = div()
        .id(ElementId::Name(SharedString::from(format!(
            "{id}-workshop-inspector"
        ))))
        .relative()
        .w(px(380.0))
        .max_w(window.viewport_size().width - px(24.))
        .max_h(window.viewport_size().height - px(tool.top() + 56.))
        .overflow_y_scroll()
        .p(px(14.0))
        .rounded(px(10.0))
        .bg(pal.card_bg)
        .border_1()
        .border_color(pal.card_border)
        .shadow_lg()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(pal.fg)
                        .child(l(locale, "Theme Workshop 工坊", "Theme Workshop")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            BohrButton::new(
                                format!("{id}-ws-mode-simple"),
                                l(locale, "简洁模式", "Simple"),
                            )
                            .variant(if ws.mode == WorkshopMode::Simple {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Ghost
                            })
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_simple {
                                    cb(WorkshopMode::Simple, w, a);
                                }
                            }),
                        )
                        .child(
                            BohrButton::new(
                                format!("{id}-ws-mode-pro"),
                                l(locale, "专业模式", "Pro"),
                            )
                            .variant(if ws.mode == WorkshopMode::Professional {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Ghost
                            })
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_pro {
                                    cb(WorkshopMode::Professional, w, a);
                                }
                            }),
                        )
                        .child(
                            BohrButton::new(format!("{id}-ws-close"), l(locale, "关闭", "Close"))
                                .size(BohrButtonSize::Sm)
                                .on_click(move |_, w, a| {
                                    if let Some(cb) = &close {
                                        cb(None, w, a)
                                    }
                                }),
                        ),
                ),
        )
        .child(workshop_tool_tabs(id, tool, model, actions, locale))
        .child(render_project_files_collapsible(
            id,
            model,
            actions,
            pal,
            locale,
            files_open,
            files_open_state,
        ))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(4.0))
                .child(
                    BohrButton::new(
                        format!("{id}-ws-apply"),
                        l(locale, "应用到全局", "Apply Globally"),
                    )
                    .variant(BohrButtonVariant::Primary)
                    .size(BohrButtonSize::Sm)
                    .disabled(!ws.can_finish())
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_apply {
                            cb(w, a);
                        }
                    }),
                )
                .when(model.workshop_applied_id.is_some(), |d| {
                    d.child(
                        BohrButton::new(
                            format!("{id}-ws-uninstall"),
                            l(locale, "卸载工坊主题", "Uninstall"),
                        )
                        .variant(BohrButtonVariant::Ghost)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_uninstall {
                                cb(w, a);
                            }
                        }),
                    )
                })
                .child(
                    BohrButton::new(
                        format!("{id}-ws-imp"),
                        l(locale, "导入 .teworkshop", "Import .teworkshop"),
                    )
                    .variant(BohrButtonVariant::Secondary)
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_import {
                            cb(w, a);
                        }
                    }),
                )
                .child(
                    BohrButton::new(
                        format!("{id}-ws-exp-ws"),
                        l(locale, "备份项目", "Export Project"),
                    )
                    .variant(BohrButtonVariant::Ghost)
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_export_ws {
                            cb(w, a);
                        }
                    }),
                )
                .child(
                    BohrButton::new(
                        format!("{id}-ws-exp-tep"),
                        l(locale, "打包 .TEP", "Export .TEP"),
                    )
                    .variant(BohrButtonVariant::Ghost)
                    .size(BohrButtonSize::Sm)
                    .disabled(!ws.can_finish())
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_export_tep {
                            cb(w, a);
                        }
                    }),
                ),
        )
        .child(labeled_switch_row(
            format!("{id}-ws-live-prev"),
            l(locale, "实时试穿到当前窗口", "Live Window Trial"),
            l(
                locale,
                "将工坊草稿即时叠加到主窗口预览效果",
                "Preview workshop draft live over the main window",
            ),
            model.workshop_live_preview,
            !model.workshop_live_preview && !ws.can_finish(),
            move |checked, w, a| {
                if let Some(cb) = &on_live {
                    cb(checked, w, a);
                }
            },
            pal,
        ))
        .child(section_heading(
            l(locale, "6 个开箱模板", "6 Starter Templates"),
            "",
            pal,
        ))
        .child(template_row)
        .child(group_tabs)
        .child(body)
        .child(diag_section);

    card = card.child(
        canvas(
            |b, _, _| b,
            |b, _, _, app| {
                audit::record("appearance-workshop-inspector".into(), vec![b], app);
            },
        )
        .absolute()
        .inset_0(),
    );
    Some(card)
}

pub(super) fn render_project_files_collapsible(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
    open: bool,
    open_state: Entity<bool>,
) -> gpui::Div {
    let import = actions.on_workshop_import.clone();
    let save = actions.on_workshop_save_project.clone();
    let export = actions.on_workshop_export_project.clone();
    let pack = actions.on_workshop_export_tep.clone();
    let open_assets = actions.on_workshop_tool.clone();
    let open_diag = actions.on_workshop_tool.clone();
    let open_prev = actions.on_workshop_tool.clone();

    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .p(px(8.))
        .rounded(px(8.))
        .bg(pal.hover_bg)
        .child(
            BohrButton::new(
                format!("{id}-ws-project-files-toggle"),
                if open {
                    l(locale, "▾ 项目与文件", "▾ Project & Files")
                } else {
                    l(locale, "▸ 项目与文件", "▸ Project & Files")
                },
            )
            .variant(BohrButtonVariant::Ghost)
            .size(BohrButtonSize::Sm)
            .on_click(move |_, w, cx| {
                open_state.update(cx, |v, _| *v = !*v);
                w.refresh();
            }),
        )
        .when(open, |d| {
            d.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .text_size(px(12.))
                    .text_color(pal.fg_muted)
                    .child(format!(
                        "{}{}",
                        l(locale, "来源：", "Source: "),
                        model
                            .workshop
                            .project
                            .base
                            .plugin_id
                            .as_deref()
                            .unwrap_or(l(locale, "内置模板", "Built-in Template"))
                    ))
                    .child(format!(
                        "{}{}",
                        l(locale, "许可：", "License: "),
                        model.workshop.project.base.license
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        BohrButton::new(
                            format!("{id}-ws-files-import"),
                            l(locale, "导入项目", "Import"),
                        )
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &import {
                                cb(w, a)
                            }
                        }),
                    )
                    .child(
                        BohrButton::new(
                            format!("{id}-ws-files-assets"),
                            l(locale, "素材库", "Assets"),
                        )
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &open_assets {
                                cb(Some(WorkshopTool::Assets), w, a)
                            }
                        }),
                    )
                    .child(
                        BohrButton::new(format!("{id}-ws-files-save"), l(locale, "保存", "Save"))
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &save {
                                    cb(w, a)
                                }
                            }),
                    )
                    .child(
                        BohrButton::new(
                            format!("{id}-ws-project-export"),
                            l(locale, "导出可编辑项目", "Export Project"),
                        )
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &export {
                                cb(w, a)
                            }
                        }),
                    )
                    .child(
                        BohrButton::new(
                            format!("{id}-ws-project-pack"),
                            l(locale, "导出独立 .tep", "Export .tep"),
                        )
                        .size(BohrButtonSize::Sm)
                        .disabled(!model.workshop.can_finish())
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &pack {
                                cb(w, a)
                            }
                        }),
                    )
                    .child(
                        BohrButton::new(
                            format!("{id}-ws-files-diag"),
                            l(locale, "检查与发布", "Diagnostics"),
                        )
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &open_diag {
                                cb(Some(WorkshopTool::Diagnostics), w, a)
                            }
                        }),
                    )
                    .child(
                        BohrButton::new(
                            format!("{id}-ws-files-preview"),
                            l(locale, "预览选项", "Preview"),
                        )
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &open_prev {
                                cb(Some(WorkshopTool::PreviewOptions), w, a)
                            }
                        }),
                    ),
            )
        })
}

fn workshop_tool_tabs(
    id: &ElementId,
    tool: WorkshopTool,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    locale: UiLocale,
) -> gpui::Div {
    let media = matches!(
        tool,
        WorkshopTool::Layers | WorkshopTool::LayerProperties | WorkshopTool::Assets
    );
    let tabs: &[(WorkshopTool, &str)] = if media {
        &[
            (WorkshopTool::Layers, l(locale, "图层", "Layers")),
            (
                WorkshopTool::LayerProperties,
                l(locale, "图片参数", "Layer Props"),
            ),
            (WorkshopTool::Assets, l(locale, "素材库", "Assets")),
        ]
    } else {
        &[
            (
                WorkshopTool::Project,
                l(locale, "项目与文件", "Project & Files"),
            ),
            (
                WorkshopTool::Diagnostics,
                l(locale, "检查与发布", "Diagnostics"),
            ),
            (
                WorkshopTool::PreviewOptions,
                l(locale, "预览选项", "Preview Options"),
            ),
        ]
    };
    let mut row = div().flex().flex_wrap().gap(px(6.));
    for &(target, label) in tabs {
        let cb = actions.on_workshop_tool.clone();
        row = row.child(
            BohrButton::new(format!("{id}-ws-tab-{target:?}"), label)
                .active(target == tool)
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &cb {
                        cb(Some(target), w, a)
                    }
                }),
        );
    }
    let mut panel = div().flex().flex_col().gap(px(8.)).child(row);
    if matches!(
        tool,
        WorkshopTool::Parameters | WorkshopTool::Skin | WorkshopTool::Css | WorkshopTool::All
    ) {
        let tool_options = [
            WorkshopTool::Project,
            WorkshopTool::Layers,
            WorkshopTool::LayerProperties,
            WorkshopTool::Assets,
            WorkshopTool::Diagnostics,
            WorkshopTool::PreviewOptions,
            WorkshopTool::All,
            WorkshopTool::Parameters,
            WorkshopTool::Skin,
            WorkshopTool::Css,
        ];
        let mut select_options: Vec<crate::SelectOption> = tool_options
            .iter()
            .map(|o| crate::SelectOption::new(format!("tool:{o:?}"), o.localized_title(locale)))
            .collect();
        for &grp in WORKSHOP_SIMPLE_GROUPS {
            if matches!(grp, "项目" | "图层与蒙版" | "素材库") {
                continue;
            }
            select_options.push(crate::SelectOption::new(
                format!("grp:{grp}"),
                workshop_simple_group_label(grp, locale),
            ));
        }
        let current_value = if tool == WorkshopTool::All
            && !matches!(
                model.workshop.active_simple_group.as_str(),
                "项目" | "图层与蒙版" | "素材库"
            ) {
            format!("grp:{}", model.workshop.active_simple_group)
        } else {
            format!("tool:{tool:?}")
        };
        let toggle = actions.on_toggle_dropdown.clone();
        let change = actions.on_workshop_tool.clone();
        let change_grp = actions.on_workshop_select_simple_group.clone();
        panel = panel.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(l(locale, "调整分组", "Group"))
                .child(
                    crate::BohrSelect::new(
                        format!("{id}-ws-tool-group"),
                        current_value,
                        select_options,
                    )
                    .open(model.open_dropdown.as_deref() == Some("ws-tool-group"))
                    .flex_1()
                    .on_toggle(move |open, w, cx| {
                        if let Some(cb) = &toggle {
                            cb(open.then(|| "ws-tool-group".into()), w, cx)
                        }
                    })
                    .on_select(move |picked, w, cx| {
                        if let Some(grp_name) = picked.as_str().strip_prefix("grp:") {
                            if let Some(cb) = &change_grp {
                                cb(grp_name.into(), w, cx);
                            }
                            if let Some(cb) = &change {
                                cb(Some(WorkshopTool::All), w, cx);
                            }
                        } else if let Some(tool_key) = picked.as_str().strip_prefix("tool:")
                            && let Some(target) =
                                tool_options.iter().find(|o| format!("{o:?}") == tool_key)
                            && let Some(cb) = &change
                        {
                            cb(Some(*target), w, cx);
                        }
                    }),
                ),
        );
    }
    panel
}

fn render_project_meta_section(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
) -> gpui::Div {
    super::workshop_project_panel::render(id, model, actions, pal, locale)
}

fn render_tokens_section(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    tone: ThemeTone,
    all_groups: bool,
    locale: UiLocale,
) -> gpui::Div {
    let _ = locale;
    let ws = &model.workshop;
    let mut rows = div().flex().flex_col().gap(px(6.0));
    let mut count = 0usize;

    for def in THEME_TOKEN_DEFINITIONS {
        if !all_groups {
            if !is_simple_workshop_token(def.id) {
                continue;
            }
            if workshop_token_group(def) != ws.active_simple_group {
                continue;
            }
        }
        count += 1;
        if all_groups && count > 20 {
            break;
        }
        let val = ws
            .project
            .tokens
            .for_tone(tone)
            .get(def.id)
            .cloned()
            .unwrap_or_else(|| def.default_for(tone).to_string());
        let on_tok = actions.on_set_token.clone();
        rows = rows.child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .p(px(6.0))
                .rounded(px(8.0))
                .bg(pal.hover_bg)
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(pal.fg)
                        .child(format!("{} ({})", def.label, def.id)),
                )
                .child(
                    BohrInput::new(format!("{id}-ws-tok-{}", def.id), val)
                        .commit_on_blur()
                        .on_submit(move |next, w, a| {
                            if let Some(cb) = &on_tok {
                                cb(tone, def.id.to_string(), next.trim().to_string(), w, a);
                            }
                        }),
                ),
        );
    }

    if let Some(editor) = ws.project.active_editor() {
        for ctrl in editor.controls.iter().take(12) {
            let cur_val = ws
                .project
                .values
                .for_tone(tone)
                .get(&ctrl.id)
                .cloned()
                .unwrap_or_else(|| ctrl.defaults.for_tone(tone).to_string());
            let on_val = actions.on_workshop_set_value.clone();
            let cid = ctrl.id.clone();
            rows = rows.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .p(px(6.0))
                    .rounded(px(8.0))
                    .bg(pal.hover_bg)
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.fg)
                            .child(format!("{} [{}]", ctrl.label, ctrl.group)),
                    )
                    .child(
                        BohrInput::new(format!("{id}-ws-ctrl-{}", ctrl.id), cur_val)
                            .commit_on_blur()
                            .on_submit(move |next, w, a| {
                                if let Some(cb) = &on_val {
                                    cb(tone, cid.clone(), next.trim().to_string(), w, a);
                                }
                            }),
                    ),
            );
        }
    }

    rows
}

pub(super) fn render_layers_section(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    tone: ThemeTone,
    locale: UiLocale,
) -> gpui::Div {
    let ws = &model.workshop;
    let mut surf_row = div().flex().flex_wrap().gap(px(4.0));
    for &surf in WORKSHOP_SURFACES {
        let active = ws.active_surface == surf;
        let cb = actions.on_workshop_select_surface.clone();
        surf_row = surf_row.child(
            BohrButton::new(
                format!("{id}-ws-surf-{}", surf.as_str()),
                workshop_surface_label(surf, locale),
            )
            .variant(if active {
                BohrButtonVariant::Primary
            } else {
                BohrButtonVariant::Ghost
            })
            .size(BohrButtonSize::Sm)
            .on_click(move |_, w, a| {
                if let Some(cb) = &cb {
                    cb(surf, w, a);
                }
            }),
        );
    }

    let layers: Vec<WorkshopLayer> = ws
        .project
        .layers
        .as_ref()
        .and_then(|l| l.for_tone(tone).get(&ws.active_surface))
        .cloned()
        .unwrap_or_default();

    let on_add_img = actions.on_workshop_add_layer.clone();
    let on_add_grad = actions.on_workshop_add_layer.clone();
    let on_up = actions.on_workshop_move_layer.clone();
    let on_down = actions.on_workshop_move_layer.clone();

    let mut stack_list = div().flex().flex_col().gap(px(4.0));
    for layer in &layers {
        let selected = ws.selected_layer_id.as_deref() == Some(layer.id.as_str());
        let on_sel = actions.on_workshop_select_layer.clone();
        let on_vis = actions.on_workshop_toggle_layer.clone();
        let on_del = actions.on_workshop_delete_layer.clone();
        let lid_sel = layer.id.clone();
        let lid_vis = layer.id.clone();
        let lid_del = layer.id.clone();
        let surf = ws.active_surface;
        stack_list = stack_list.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(4.0))
                .p(px(6.0))
                .rounded(px(8.0))
                .bg(if selected {
                    pal.primary_soft
                } else {
                    pal.hover_bg
                })
                .child(
                    BohrButton::new(format!("{id}-ws-lsel-{}", layer.id), layer.name.clone())
                        .variant(BohrButtonVariant::Ghost)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_sel {
                                cb(Some(lid_sel.clone()), w, a);
                            }
                        }),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(4.0))
                        .child(
                            BohrButton::new(
                                format!("{id}-ws-lvis-{}", layer.id),
                                if layer.visible {
                                    l(locale, "显", "Show")
                                } else {
                                    l(locale, "隐", "Hide")
                                },
                            )
                            .variant(BohrButtonVariant::Secondary)
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_vis {
                                    cb(lid_vis.clone(), w, a);
                                }
                            }),
                        )
                        .child(
                            BohrButton::new(
                                format!("{id}-ws-ldel-{}", layer.id),
                                l(locale, "删", "Del"),
                            )
                            .variant(BohrButtonVariant::Ghost)
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_del {
                                    cb(tone, surf, lid_del.clone(), w, a);
                                }
                            }),
                        ),
                ),
        );
    }

    let selected_layer = ws
        .selected_layer_id
        .as_deref()
        .and_then(|sid| layers.iter().find(|l| l.id == sid))
        .cloned();

    let mut props_box = div().flex().flex_col().gap(px(6.0));
    if let Some(layer) = selected_layer {
        let surf = ws.active_surface;
        let emit_layer = |updated: WorkshopLayer| {
            let cb = actions.on_workshop_update_layer.clone();
            move |w: &mut Window, a: &mut App| {
                if let Some(cb) = &cb {
                    cb(tone, surf, updated.clone(), w, a);
                }
            }
        };

        let on_x = actions.on_workshop_update_layer.clone();
        let lx = layer.clone();
        let on_y = actions.on_workshop_update_layer.clone();
        let ly = layer.clone();
        let on_op = actions.on_workshop_update_layer.clone();
        let lop = layer.clone();
        let on_blur = actions.on_workshop_update_layer.clone();
        let lblur = layer.clone();
        let on_scale = actions.on_workshop_update_layer.clone();
        let lscale = layer.clone();
        let on_rot = actions.on_workshop_update_layer.clone();
        let lrot = layer.clone();

        let mut fit_row = div().flex().gap(px(4.0));
        for (fit, lbl) in [
            (WorkshopLayerFit::Cover, "Cover"),
            (WorkshopLayerFit::Contain, "Contain"),
        ] {
            let mut n = layer.clone();
            n.fit = fit;
            let run = emit_layer(n);
            fit_row = fit_row.child(
                BohrButton::new(format!("{id}-ws-fit-{lbl}"), lbl)
                    .variant(if layer.fit == fit {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Ghost
                    })
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| run(w, a)),
            );
        }

        let mut att_row = div().flex().gap(px(4.0));
        for (att, id_lbl, en_lbl) in [
            (WorkshopLayerAttachment::Fixed, "固定", "Fixed"),
            (
                WorkshopLayerAttachment::Scroll,
                "随滚动视差",
                "Scroll Parallax",
            ),
        ] {
            let mut n = layer.clone();
            n.attachment = att;
            let run = emit_layer(n);
            att_row = att_row.child(
                BohrButton::new(format!("{id}-ws-att-{id_lbl}"), l(locale, id_lbl, en_lbl))
                    .variant(if layer.attachment == att {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Ghost
                    })
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| run(w, a)),
            );
        }

        let mut cond_row = div().flex().flex_wrap().gap(px(4.0));
        for (cond, id_lbl, en_lbl) in [
            (WorkshopLayerStateCondition::Always, "始终", "Always"),
            (WorkshopLayerStateCondition::Empty, "空状态", "Empty"),
            (WorkshopLayerStateCondition::Loading, "加载", "Loading"),
            (WorkshopLayerStateCondition::Done, "完成", "Done"),
            (WorkshopLayerStateCondition::Listening, "播放中", "Playing"),
        ] {
            let mut n = layer.clone();
            n.condition = cond;
            let run = emit_layer(n);
            cond_row = cond_row.child(
                BohrButton::new(format!("{id}-ws-cond-{id_lbl}"), l(locale, id_lbl, en_lbl))
                    .variant(if layer.condition == cond {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Ghost
                    })
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| run(w, a)),
            );
        }

        props_box = props_box
            .child(section_heading(
                l(
                    locale,
                    "选中图层几何与状态",
                    "Selected Layer Geometry & State",
                ),
                "",
                pal,
            ))
            .child(fit_row)
            .child(att_row)
            .child(cond_row)
            .child(labeled_slider_row(
                format!("{id}-ws-lx"),
                l(locale, "X 坐标", "X Position"),
                "%",
                layer.x,
                -100.0,
                200.0,
                1.0,
                false,
                move |v, w, a| {
                    if let Some(cb) = &on_x {
                        let mut n = lx.clone();
                        n.x = v;
                        cb(tone, surf, n, w, a);
                    }
                },
                pal,
            ))
            .child(labeled_slider_row(
                format!("{id}-ws-ly"),
                l(locale, "Y 坐标", "Y Position"),
                "%",
                layer.y,
                -100.0,
                200.0,
                1.0,
                false,
                move |v, w, a| {
                    if let Some(cb) = &on_y {
                        let mut n = ly.clone();
                        n.y = v;
                        cb(tone, surf, n, w, a);
                    }
                },
                pal,
            ))
            .child(labeled_slider_row(
                format!("{id}-ws-lop"),
                l(locale, "不透明度", "Opacity"),
                "",
                layer.opacity,
                0.0,
                1.0,
                0.01,
                false,
                move |v, w, a| {
                    if let Some(cb) = &on_op {
                        let mut n = lop.clone();
                        n.opacity = v;
                        cb(tone, surf, n, w, a);
                    }
                },
                pal,
            ))
            .child(labeled_slider_row(
                format!("{id}-ws-lblur"),
                l(locale, "图层模糊", "Blur"),
                "px",
                layer.blur,
                0.0,
                40.0,
                1.0,
                false,
                move |v, w, a| {
                    if let Some(cb) = &on_blur {
                        let mut n = lblur.clone();
                        n.blur = v;
                        cb(tone, surf, n, w, a);
                    }
                },
                pal,
            ))
            .child(labeled_slider_row(
                format!("{id}-ws-lscale"),
                l(locale, "缩放", "Scale"),
                "x",
                layer.scale,
                0.1,
                5.0,
                0.05,
                false,
                move |v, w, a| {
                    if let Some(cb) = &on_scale {
                        let mut n = lscale.clone();
                        n.scale = v;
                        cb(tone, surf, n, w, a);
                    }
                },
                pal,
            ))
            .child(labeled_slider_row(
                format!("{id}-ws-lrot"),
                l(locale, "旋转角度", "Rotation"),
                "°",
                layer.rotation,
                -180.0,
                180.0,
                1.0,
                false,
                move |v, w, a| {
                    if let Some(cb) = &on_rot {
                        let mut n = lrot.clone();
                        n.rotation = v;
                        cb(tone, surf, n, w, a);
                    }
                },
                pal,
            ));
    }

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(section_heading(
            l(locale, "7 个宿主表面 × 8 装饰图层", "7 Surfaces × 8 Layers"),
            "",
            pal,
        ))
        .child(surf_row)
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(4.0))
                .child(
                    BohrButton::new(format!("{id}-ws-add-img"), l(locale, "+ 图片层", "+ Image"))
                        .variant(BohrButtonVariant::Primary)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_add_img {
                                cb(WorkshopLayerKind::Image, w, a);
                            }
                        }),
                )
                .child(
                    BohrButton::new(
                        format!("{id}-ws-add-grad"),
                        l(locale, "+ 渐变层", "+ Gradient"),
                    )
                    .variant(BohrButtonVariant::Secondary)
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_add_grad {
                            cb(WorkshopLayerKind::Gradient, w, a);
                        }
                    }),
                )
                .child(
                    BohrButton::new(format!("{id}-ws-l-up"), l(locale, "上移", "Up"))
                        .variant(BohrButtonVariant::Ghost)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_up {
                                cb(-1, w, a);
                            }
                        }),
                )
                .child(
                    BohrButton::new(format!("{id}-ws-l-dn"), l(locale, "下移", "Down"))
                        .variant(BohrButtonVariant::Ghost)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_down {
                                cb(1, w, a);
                            }
                        }),
                ),
        )
        .child(stack_list)
        .child(props_box)
}

pub(super) fn render_assets_section(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
) -> gpui::Div {
    let on_add_img = actions.on_workshop_pick_asset.clone();
    let on_add_font = actions.on_workshop_pick_asset.clone();

    let project = &model.workshop.project;
    let mut fonts = div().flex().flex_col().gap(px(8.));
    for (role, label) in [
        ("sans", l(locale, "正文字体", "Body Font")),
        ("display", l(locale, "标题字体", "Display Font")),
        ("rounded", l(locale, "圆体", "Rounded Font")),
    ] {
        let key = format!("ws-font-{role}");
        let mut options = vec![crate::SelectOption::new(
            "",
            l(locale, "继承主题", "Inherit Theme"),
        )];
        for asset in project
            .assets
            .iter()
            .flatten()
            .filter(|a| a.r#type == ThemeAssetType::Font)
        {
            options.push(crate::SelectOption::new(
                asset.id.clone(),
                asset.name.clone(),
            ));
        }
        let value = project
            .fonts
            .as_ref()
            .and_then(|f| f.get(role))
            .cloned()
            .unwrap_or_default();
        let opened = model.open_dropdown.as_deref() == Some(key.as_str());
        let toggle = actions.on_toggle_dropdown.clone();
        let close = toggle.clone();
        let replace = actions.on_workshop_replace_project.clone();
        let current = project.clone();
        fonts = fonts.child(
            div().flex().flex_col().gap(px(4.)).child(label).child(
                crate::BohrSelect::new(format!("{id}-{key}"), value, options)
                    .open(opened)
                    .on_toggle(move |v, w, cx| {
                        if let Some(cb) = &toggle {
                            cb(v.then(|| key.clone()), w, cx)
                        }
                    })
                    .on_select(move |v, w, cx| {
                        let mut updated = current.clone();
                        let bindings = updated.fonts.get_or_insert_with(Default::default);
                        if v.is_empty() {
                            bindings.shift_remove(role);
                        } else {
                            bindings.insert(role.into(), v.to_string());
                        }
                        if let Some(cb) = &replace {
                            cb(updated, w, cx)
                        }
                        if let Some(cb) = &close {
                            cb(None, w, cx)
                        }
                    }),
            ),
        );
    }
    let mut list = div().flex().flex_col().gap(px(4.0));
    if let Some(assets) = &model.workshop.project.assets {
        for asset in assets {
            let aid = asset.id.clone();
            let on_rem = actions.on_workshop_remove_asset.clone();
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .bg(pal.hover_bg)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(11.0))
                            .text_color(pal.fg)
                            .truncate()
                            .child(format!(
                                "{} ({:.1} KB · {})",
                                asset.name,
                                asset.decoded_byte_len() as f64 / 1024.0,
                                asset.license
                            )),
                    )
                    .child(
                        BohrButton::new(
                            format!("{id}-ws-asset-rm-{}", asset.id),
                            l(locale, "移除", "Remove"),
                        )
                        .variant(BohrButtonVariant::Ghost)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_rem {
                                cb(aid.clone(), w, a);
                            }
                        }),
                    ),
            );
        }
    }

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(section_heading(
            l(locale, "工坊内嵌素材库", "Workshop Asset Library"),
            "",
            pal,
        ))
        .child(
            div()
                .flex()
                .gap(px(6.0))
                .child(
                    BohrButton::new(
                        format!("{id}-ws-add-a-img"),
                        l(locale, "+ 导入图片素材", "+ Import Image"),
                    )
                    .variant(BohrButtonVariant::Primary)
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_add_img {
                            cb(ThemeAssetType::Image, w, a);
                        }
                    }),
                )
                .child(
                    BohrButton::new(
                        format!("{id}-ws-add-a-font"),
                        l(locale, "+ 导入 .woff2 字体", "+ Import .woff2 Font"),
                    )
                    .variant(BohrButtonVariant::Secondary)
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_add_font {
                            cb(ThemeAssetType::Font, w, a);
                        }
                    }),
                ),
        )
        .child(list)
        .child(fonts)
}

pub(super) fn render_layout_section(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
) -> gpui::Div {
    let ws = &model.workshop;

    let mut presets = div().flex().flex_wrap().gap(px(4.0));
    for (pid, label) in [
        ("default", l(locale, "标准布局", "Standard")),
        ("right-nav", l(locale, "右侧导航", "Right Nav")),
        ("top-player", l(locale, "顶部播放条", "Top Player Bar")),
        ("minimal", l(locale, "无侧栏极简", "Minimal")),
    ] {
        let cb = actions.on_workshop_set_layout_preset.clone();
        presets = presets.child(
            BohrButton::new(format!("{id}-ws-lpreset-{pid}"), label)
                .variant(BohrButtonVariant::Secondary)
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &cb {
                        cb(pid.into(), w, a);
                    }
                }),
        );
    }

    let brushes = [
        (
            ThemeShellGridArea::Slot(ThemeShellSlotId::TitleBar),
            "标题栏",
            "Title Bar",
        ),
        (
            ThemeShellGridArea::Slot(ThemeShellSlotId::Navigation),
            "侧边栏",
            "Sidebar",
        ),
        (
            ThemeShellGridArea::Slot(ThemeShellSlotId::Content),
            "主内容",
            "Content",
        ),
        (
            ThemeShellGridArea::Slot(ThemeShellSlotId::PlayerBar),
            "播放栏",
            "Player Bar",
        ),
        (ThemeShellGridArea::Empty, "留白", "Empty"),
    ];
    let mut brush_row = div().flex().flex_wrap().gap(px(4.0));
    for (b, id_lbl, en_lbl) in brushes {
        let active = ws.grid_brush == b;
        let cb = actions.on_workshop_grid_brush.clone();
        brush_row = brush_row.child(
            BohrButton::new(format!("{id}-ws-brush-{id_lbl}"), l(locale, id_lbl, en_lbl))
                .variant(if active {
                    BohrButtonVariant::Primary
                } else {
                    BohrButtonVariant::Ghost
                })
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &cb {
                        cb(b, w, a);
                    }
                }),
        );
    }

    let areas = ws
        .project
        .layout
        .as_ref()
        .and_then(|o| o.as_ref())
        .map(|l| l.desktop.areas.clone())
        .unwrap_or_else(|| super::model::default_shell_layout().desktop.areas);

    let mut grid = div().flex().flex_col().gap(px(4.0));
    for (r_idx, row) in areas.iter().enumerate() {
        let mut row_el = div().flex().gap(px(4.0));
        for (c_idx, cell) in row.iter().enumerate() {
            let lbl = match cell {
                ThemeShellGridArea::Slot(ThemeShellSlotId::TitleBar) => l(locale, "标题", "Title"),
                ThemeShellGridArea::Slot(ThemeShellSlotId::Navigation) => l(locale, "导航", "Nav"),
                ThemeShellGridArea::Slot(ThemeShellSlotId::Content) => l(locale, "内容", "Main"),
                ThemeShellGridArea::Slot(ThemeShellSlotId::PlayerBar) => l(locale, "播放", "Bar"),
                ThemeShellGridArea::Empty => l(locale, "空", "Empty"),
            };
            let cb = actions.on_workshop_paint_cell.clone();
            row_el = row_el.child(
                BohrButton::new(format!("{id}-ws-cell-{r_idx}-{c_idx}"), lbl)
                    .variant(BohrButtonVariant::Secondary)
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &cb {
                            cb(r_idx, c_idx, w, a);
                        }
                    }),
            );
        }
        grid = grid.child(row_el);
    }

    let nav_mode = ws
        .project
        .layout
        .as_ref()
        .and_then(|o| o.as_ref())
        .and_then(|l| l.navigation)
        .unwrap_or_default();
    let mut nav_row = div().flex().gap(px(4.0));
    for (nm, id_lbl, en_lbl) in [
        (ThemeShellNavigationMode::Persistent, "常驻", "Persistent"),
        (ThemeShellNavigationMode::Toggle, "可折叠", "Toggle"),
        (ThemeShellNavigationMode::Hidden, "隐藏", "Hidden"),
    ] {
        let cb = actions.on_workshop_nav_mode.clone();
        nav_row = nav_row.child(
            BohrButton::new(format!("{id}-ws-nmode-{id_lbl}"), l(locale, id_lbl, en_lbl))
                .variant(if nav_mode == nm {
                    BohrButtonVariant::Primary
                } else {
                    BohrButtonVariant::Ghost
                })
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &cb {
                        cb(nm, w, a);
                    }
                }),
        );
    }

    let on_track_col = actions.on_workshop_track.clone();
    let track_toggle = BohrButton::new(
        format!("{id}-ws-track-col0"),
        l(locale, "切换首列轨道宽度", "Toggle First Column Width"),
    )
    .variant(BohrButtonVariant::Ghost)
    .size(BohrButtonSize::Sm)
    .on_click(move |_, w, a| {
        if let Some(cb) = &on_track_col {
            cb(false, 0, ThemeShellTrackId::Narrow, w, a);
        }
    });

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(section_heading(
            l(locale, "4x4 壳层网格布局设计器", "4×4 Shell Grid Layout"),
            "",
            pal,
        ))
        .child(presets)
        .child(brush_row)
        .child(grid)
        .child(nav_row)
        .child(track_toggle)
}

pub(super) fn render_css_section(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
) -> gpui::Div {
    let on_css = actions.on_workshop_set_css.clone();
    let expanded = model.open_dropdown.as_deref() == Some("ws-source-css");
    let focus=|source|model.workshop_css_focus.as_ref().filter(|(id,s,_)|id==&model.workshop.project.id&&*s==source).map(|(_,_,r)|r.clone());
    let toggle = actions.on_toggle_dropdown.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(13.))
                .text_color(pal.fg_muted)
                .child(l(
                    locale,
                    "样式在来源和参数之后应用。输入错误仍保存为草稿，预览保留最近有效版本。",
                    "Styles apply after the source and parameters. Invalid edits remain in the draft while the preview keeps the last valid version.",
                )),
        )
        .child(
            BohrInput::new(
                format!("{id}-ws-raw-css"),
                model.workshop.project.css.clone(),
            )
            .multiline(12).locate(focus(twilight_theme::CssDiagnosticSource::Draft))
            .h(px(300.))
            .bg(gpui::white()).border_1().border_color(gpui::rgb(0x858d99)).rounded(px(8.))
            .on_change(move |val, w, a| {
                if let Some(cb) = &on_css {
                    cb(val.to_string(), w, a);
                }
            }),
        )
        .child(
            div().id(format!("{id}-ws-source-css")).role(gpui::Role::Button).aria_expanded(expanded).focusable().tab_stop(true).cursor_pointer().text_size(px(15.))
            .child(format!("{} {}",if expanded{"▾"}else{"▸"},l(locale, "查看来源 CSS（只读）", "View Source CSS (Read-Only)")))
            .on_click(move |_, w, a| {
                if let Some(cb) = &toggle {
                    cb((!expanded).then(|| "ws-source-css".into()), w, a)
                }
            }),
        )
        .when(expanded, |d| {
            d.child(
                BohrInput::new(format!("{id}-ws-base-css"),model.workshop.project.base.css.clone())
                    .multiline(12).read_only(true).locate(focus(twilight_theme::CssDiagnosticSource::Base))
                    .h(px(300.)),
            )
        })
}

fn render_diagnostics_section(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
    window:&mut Window,cx:&mut App,
) -> gpui::Div {
    let report=&model.workshop.diagnostics;
    let view=window.use_keyed_state((id.clone(),"diagnostic-page"),cx,|_,_|(report.clone(),0usize,0usize));
    if view.read(cx).0!=*report {view.update(cx,|v,_|{v.0=report.clone();v.2=0;});}
    let (_,filter,page)=view.read(cx);
    let (filter,page)=(*filter,*page);
    let severity=|s|match s{twilight_theme::CssDiagnosticSeverity::Error=>1,twilight_theme::CssDiagnosticSeverity::Warning=>2,twilight_theme::CssDiagnosticSeverity::Info=>3};
    let filtered=report.diagnostics.iter().enumerate().filter(|(_,d)|filter==0||severity(d.severity)==filter).collect::<Vec<_>>();
    let pages=filtered.len().div_ceil(40).max(1);
    let mut items=div().flex().flex_col().gap(px(4.));
    if !report.diagnostics.is_empty(){
        let toggle=actions.on_toggle_dropdown.clone();let change=toggle.clone();let v=view.clone();
        let labels=[l(locale,"全部问题","All issues"),l(locale,"错误","Errors"),l(locale,"警告","Warnings"),l(locale,"建议","Info")];
        items=items.child(crate::BohrSelect::new(format!("{id}-ws-diag-filter"),filter.to_string(),labels.iter().enumerate().map(|(i,label)|crate::SelectOption::new(i.to_string(),*label)).collect())
            .open(model.open_dropdown.as_deref()==Some("ws-diag-filter"))
            .on_toggle(move|open,w,cx|if let Some(cb)=&toggle{cb(open.then(||"ws-diag-filter".into()),w,cx)})
            .on_select(move|value,w,cx|{if let Ok(index)=value.as_str().parse::<usize>(){v.update(cx,|s,_|{s.1=index;s.2=0;});}
                if let Some(cb)=&change{cb(None,w,cx);}w.refresh();
            }));
        if filtered.is_empty(){items=items.child(l(locale,"当前分类没有问题。","No issues in this category."));}
    }
    for (idx, diag) in filtered.iter().skip(page*40).take(40).copied() {
        let on_rep = actions.on_workshop_repair.clone();
        let d_clone = diag.clone();
        let ring=pal.primary;let css=diag.location.kind==twilight_theme::WorkshopDiagnosticKind::Css;
        let tone=match diag.severity{twilight_theme::CssDiagnosticSeverity::Error=>pal.danger,_=>pal.fg_muted};
        let badge=match diag.severity{twilight_theme::CssDiagnosticSeverity::Error=>l(locale,"错误","Error"),twilight_theme::CssDiagnosticSeverity::Warning=>l(locale,"警告","Warning"),_=>l(locale,"建议","Info")};
        let line=diag.location.line.map(|n|if locale.is_en(){format!("Line {n} · Column {}",diag.location.column.unwrap_or(1))}else{format!("第 {n} 行 · {} 列",diag.location.column.unwrap_or(1))});
        let key=format!("{id}-ws-locate-{idx}");let audit=key.clone();
        let message=div().id(key).flex_1().min_w_0().flex().flex_col().gap(px(2.)).p(px(6.)).text_size(px(12.)).text_color(pal.fg)
            .child(div().flex().gap(px(6.)).child(div().text_color(tone).child(badge)).child(diag.message.clone()))
            .when_some(line,|d,t|d.child(div().text_size(px(11.)).text_color(pal.fg_muted).child(t)))
            .when(css,|d|{let cb=actions.on_workshop_locate_css.clone();let item=diag.clone();let project=model.workshop.project.id.clone();
                d.role(gpui::Role::Button).focusable().tab_stop(true).cursor_pointer().rounded(px(5.))
                    .focus_visible(move|s|s.border_1().border_color(ring))
                    .on_click(move|_,w,cx|if let Some(cb)=&cb{cb(project.clone(),item.clone(),w,cx)})
            });
        items=items.child(div().flex().items_center().justify_between().gap(px(6.)).px(px(5.)).rounded(px(6.)).bg(pal.card_bg)
            .child(div().flex_1().min_w_0().on_children_prepainted(move|b,_,cx|crate::audit::record(audit.clone(),b,cx)).child(message))
                .when(diag.repair.is_some(), |d| {
                    d.child(
                        BohrButton::new(
                            format!("{id}-ws-repair-{idx}"),
                            l(locale, "一键修复", "Auto Fix"),
                        )
                        .variant(BohrButtonVariant::Primary)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_rep {
                                cb(d_clone.clone(), w, a);
                            }
                        }),
                    )
                }),
        );
    }

    if pages>1{
        let prev=view.clone();let next=view.clone();
        items=items.child(div().flex().items_center().gap(px(6.))
            .child(BohrButton::new(format!("{id}-ws-diag-prev"),l(locale,"上一页","Previous")).size(BohrButtonSize::Sm).disabled(page==0)
                .on_click(move|_,w,cx|{prev.update(cx,|v,_|v.2=v.2.saturating_sub(1));w.refresh();}))
            .child(format!("{} / {pages}",page+1))
            .child(BohrButton::new(format!("{id}-ws-diag-next"),l(locale,"下一页","Next")).size(BohrButtonSize::Sm).disabled(page+1>=pages)
                .on_click(move|_,w,cx|{next.update(cx,|v,_|v.2=(v.2+1).min(pages-1));w.refresh();})));
    }
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(section_heading(
                    l(locale, "CSS / 场景诊断", "CSS / Scene Diagnostics"),
                    "",
                    pal,
                ))
                .child(badge_pill(
                    if locale.is_en() {
                        format!("{} issues", report.diagnostics.len())
                    } else {
                        format!("{} 项问题", report.diagnostics.len())
                    },
                    if report.diagnostics.is_empty() {
                        pal.primary
                    } else {
                        pal.danger
                    },
                    if report.diagnostics.is_empty() {
                        pal.primary_soft
                    } else {
                        pal.danger.opacity(0.14)
                    },
                )),
        )
        .child(items)
}

fn template_label(id: &str, locale: UiLocale) -> &'static str {
    match id {
        "minimal" => l(locale, "简洁配色", "Minimal Palette"),
        "wallpaper" => l(locale, "全屏壁纸", "Full Wallpaper"),
        "glass" => l(locale, "玻璃质感", "Frosted Glass"),
        "high-contrast" => l(locale, "高对比", "High Contrast"),
        "compact" => l(locale, "紧凑列表", "Compact List"),
        _ => l(locale, "插画主题", "Illustrated"),
    }
}
