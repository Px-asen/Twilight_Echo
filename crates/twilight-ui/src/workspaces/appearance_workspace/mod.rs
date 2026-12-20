//! Native GPUI Appearance, Theme Studio & Theme Workshop Workspace.

pub mod adjust_inspector;
pub mod background_customizer;
mod context;
mod context_position;
mod control;
mod workshop_context;
pub mod workshop_context_data;
mod workshop_dock;
mod workshop_context_panel;
mod workshop_project_panel;
pub mod workshop_parameter_data;
mod workshop_parameter_controls;
pub use context_position::AppearanceContextTools;
pub mod model;
mod parameter_designer;
mod parameter_model;
pub mod preview;
pub mod studio;
pub mod workshop;
mod layer_fields;

pub use background_customizer::BackgroundAppearanceCustomizer;
pub use model::{
    ALL_APPEARANCE_PARTS, ALL_STUDIO_DOMAINS, APPEARANCE_CAMERA_PITCH_MAX,
    APPEARANCE_CAMERA_PITCH_MIN, APPEARANCE_CAMERA_YAW_MAX, APPEARANCE_CAMERA_YAW_MIN,
    APPEARANCE_CAMERA_ZOOM_MAX, APPEARANCE_CAMERA_ZOOM_MIN, AppearanceCameraPose, AppearancePartId,
    AppearancePartMeta, AppearanceSurfaceProjection, AppearanceWorkspaceActions,
    AppearanceWorkspaceModel, AppearanceWorkspaceTab, BackgroundCustomizerActions,
    BackgroundCustomizerModel, PluginThemeSummary, ThemePreviewSurface, ThemeProfileHistorySummary,
    ThemeProfileSummary, ThemeStudioDomain, ThemeWorkshopPageState, WORKSHOP_SIMPLE_GROUPS,
    WallpaperCoverageToggle, WorkshopMode, WorkshopPreviewState, WorkshopProjectSummaryItem,
    WorkshopTool, build_studio_part_selector, builtin_preset_source_key,
    clear_wallpaper_coverage_toggles, is_simple_workshop_token, matches_builtin_preset_key,
    project_appearance_layers_2d, request_wallpaper_coverage_toggle,
    resolve_builtin_preset_from_key, take_wallpaper_coverage_toggles, workshop_simple_group_label,
    workshop_surface_label, workshop_token_group,
};

use super::{WorkspacePalette, workspace_palette_for_window};
use crate::audit;
use crate::controls::{BohrButton, BohrButtonSize, BohrButtonVariant};
use crate::hsla_from_rgb_u8;
use crate::icons::{ui_svg_icon, ui_svgs};
use crate::locale::{ActiveLocaleState, UiLocale, l};
use adjust_inspector::render_adjust_inspector;
use gpui::Refineable as _;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, ElementId, FontWeight, Hsla, InteractiveElement as _, IntoElement, KeyDownEvent,
    MouseButton, ParentElement, RenderOnce, SharedString, StatefulInteractiveElement as _,
    StyleRefinement, Styled, Window, canvas, div, px, rgb,
};
use preview::render_preview_stage;
use std::rc::Rc;
use studio::render_studio_inspector;
use twilight_theme::BUILT_IN_THEME_PRESETS;
use workshop::render_workshop_inspector;

/// Complete GPUI Appearance, Theme Studio & Native Theme Workshop Workspace.
#[derive(IntoElement)]
pub struct AppearancePageView {
    id: ElementId,
    model: Box<AppearanceWorkspaceModel>,
    actions: AppearanceWorkspaceActions,
    style: StyleRefinement,
    bar_inspector: Option<gpui::AnyView>,
    bar_preview: Option<Rc<dyn Fn() -> gpui::AnyElement>>,
    on_workshop_preview_state: Option<Rc<dyn Fn(WorkshopPreviewState, &mut Window, &mut App)>>,
    on_workshop_preview_zoom: Option<Rc<dyn Fn(f32, &mut Window, &mut App)>>,
    native_preview: Option<
        Rc<
            dyn Fn(
                &AppearanceWorkspaceModel,
                &AppearanceWorkspaceActions,
                Option<gpui::AnyElement>,
                &mut Window,
                &mut App,
            ) -> gpui::AnyElement,
        >,
    >,
}

impl AppearancePageView {
    pub fn new(id: impl Into<ElementId>, model: AppearanceWorkspaceModel) -> Self {
        Self {
            id: id.into(),
            model: Box::new(model),
            actions: AppearanceWorkspaceActions::default(),
            bar_inspector: None,
            bar_preview: None,
            on_workshop_preview_state: None,
            on_workshop_preview_zoom: None,
            native_preview: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn on_workshop_preview_state(
        mut self,
        cb: impl Fn(WorkshopPreviewState, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_workshop_preview_state = Some(Rc::new(cb));
        self
    }

    pub fn on_workshop_preview_zoom(
        mut self,
        cb: impl Fn(f32, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_workshop_preview_zoom = Some(Rc::new(cb));
        self
    }

    pub fn bar_inspector(
        mut self,
        view: gpui::AnyView,
        preview: Rc<dyn Fn() -> gpui::AnyElement>,
    ) -> Self {
        self.bar_inspector = Some(view);
        self.bar_preview = Some(preview);
        self
    }

    pub fn actions(mut self, actions: AppearanceWorkspaceActions) -> Self {
        self.actions = actions;
        self
    }

    pub fn native_preview(
        mut self,
        render: Rc<
            dyn Fn(
                &AppearanceWorkspaceModel,
                &AppearanceWorkspaceActions,
                Option<gpui::AnyElement>,
                &mut Window,
                &mut App,
            ) -> gpui::AnyElement,
        >,
    ) -> Self {
        self.native_preview = Some(render);
        self
    }

    fn current_source_label(&self) -> String {
        let key = &self.model.selected_preset_id;
        if let Some(p) = resolve_builtin_preset_from_key(key) {
            return p.name.clone();
        }
        if let Some(pid) = key.strip_prefix("profile:") {
            if let Some(prof) = self.model.user_profiles.iter().find(|p| p.id == pid) {
                return prof.name.clone();
            }
            if let Some(ref sp) = self.model.selected_profile
                && sp.id == pid
            {
                return sp.name.clone();
            }
        }
        if let Some(plug) = self.model.plugin_themes.iter().find(|p| p.key == *key) {
            return plug.name.clone();
        }
        if let Some(wid) = key.strip_prefix("workshop:") {
            if let Some(proj) = self.model.workshop_projects.iter().find(|w| w.id == wid) {
                return proj.name.clone();
            }
            return self.model.workshop.project.name.clone();
        }
        "Twilight Default".to_string()
    }

    fn render_top_header(&self, pal: &WorkspacePalette, locale: UiLocale, window: &Window, cx: &App) -> gpui::Div {
        use control::{Control, Controls};
        let controls = Controls::new(pal, self.model.motion_tier, window, cx);
        let width = window.viewport_size().width.as_f32();
        let compact = width <= 760.;
        let gutter = (width * 0.04).clamp(24., 48.);
        let busy = self.model.pending_leave || self.model.pending_builtin_source.is_some()
            || self.model.workshop.checking_base;
        let export = self.actions.on_workshop_export_tep.clone();
        let adjust = self.actions.on_select_tab.clone();
        let options = self.actions.on_toggle_dropdown.clone();
        let open = self.model.open_dropdown.as_deref() == Some("theme-options");
        div()
            .w_full()
            .px(px(gutter))
            .map(|mut d| { d.style().preserve_fractional_padding = Some(true); d })
            .pt(px(32.))
            .pb(px(0.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .on_children_prepainted(|bounds, _, cx| {
                if let Some(title) = bounds.first() {
                    audit::record("appearance-page-title".into(), vec![*title], cx);
                }
                if let Some(actions) = bounds.get(1) {
                    audit::record("appearance-page-header".into(), vec![*actions], cx);
                }
            })
            .child(
                div()
                    .text_size(px(28.))
                    .line_height(gpui::relative(1.25))
                    .h(px(35.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(pal.fg)
                    .child(l(locale, "自定义主题", "Custom Themes")),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(if compact {4.}else if width <= 1040. {6.}else{8.}))
                    .child(
                        Control::new(
                            format!("{}-install-package", self.id),
                            l(locale, "安装主题包", "Install theme"),
                            controls, self.actions.on_import_theme.clone(),
                        ).font(controls.body).icon("upload", true).gap(6.).disabled(busy),
                    )
                    .child(
                        Control::new(
                            format!("{}-export-tep", self.id),
                            l(locale, "导出 .TEP", "Export .TEP"),
                            controls, export,
                        ).font(controls.body).icon("download", !compact).gap(6.).disabled(busy),
                    )
                    .when(
                        self.model.active_tab != AppearanceWorkspaceTab::Adjust,
                        |d| {
                            d.child(
                                Control::new(
                                    format!("{}-tab-Adjust", self.id),
                                    l(locale, "常用调整", "Common"), controls,
                                    Some(Rc::new(move |w, a| {
                                    if let Some(cb) = &adjust {
                                        cb(AppearanceWorkspaceTab::Adjust, w, a);
                                    }
                                })),
                                ).font(controls.body).icon("arrow-left", !compact).gap(6.).disabled(busy),
                            )
                        },
                    )
                    .when(!compact, |d| d.child(
                        div()
                            .max_w(px(180.))
                            .truncate()
                            .text_size(px(12.))
                            .text_color(pal.fg_muted)
                            .child(self.current_source_label()),
                    ))
                    .child(
                        Control::new(format!("{}-opts-trigger", self.id), l(locale,"主题选项","Theme Options"), controls,
                            Some(Rc::new(move |w, a| {
                                if let Some(cb) = &options {
                                    cb((!open).then(|| "theme-options".into()), w, a);
                                }
                            })),
                        ).font(controls.body).icon("ellipsis-h", false).muted(),
                    ),
            )
    }

    fn render_source_menu(
        &self,
        pal: &WorkspacePalette,
        locale: UiLocale,
    ) -> gpui::Stateful<gpui::Div> {
        let model = &self.model;
        let muted = if pal.is_dark {
            rgb(0x94a3b8)
        } else {
            rgb(0x64748b)
        };
        let mut source_menu = div()
            .id(ElementId::Name(SharedString::from(format!(
                "{}-source-menu-pop",
                self.id
            ))))
            .w(px(260.0))
            .max_h(px(320.0))
            .overflow_y_scroll()
            .p(px(10.0))
            .rounded(px(12.0))
            .bg(pal.card_bg)
            .border_1()
            .border_color(pal.card_border)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .text_size(px(10.5))
                    .font_weight(FontWeight::BOLD)
                    .text_color(muted)
                    .child(l(locale, "内置预设 (7)", "Built-in Presets (7)")),
            );
        for spec in BUILT_IN_THEME_PRESETS.iter() {
            let key = builtin_preset_source_key(&spec.id);
            let active = matches_builtin_preset_key(&model.selected_preset_id, &spec.id);
            let on_sel = self.actions.on_select_preset.clone();
            let on_cls = self.actions.on_toggle_dropdown.clone();
            source_menu = source_menu.child(
                BohrButton::new(format!("{}-src-b-{}", self.id, spec.id), spec.name.clone())
                    .variant(if active {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Ghost
                    })
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_sel {
                            cb(key.clone(), w, a);
                        }
                        if let Some(cb) = &on_cls {
                            cb(None, w, a);
                        }
                    }),
            );
        }

        if !model.user_profiles.is_empty() {
            source_menu = source_menu.child(
                div()
                    .mt(px(4.0))
                    .text_size(px(10.5))
                    .font_weight(FontWeight::BOLD)
                    .text_color(muted)
                    .child(l(locale, "用户方案", "User Profiles")),
            );
            for prof in &model.user_profiles {
                let key = format!("profile:{}", prof.id);
                let active = model.selected_preset_id == key;
                let on_sel = self.actions.on_select_preset.clone();
                let on_cls = self.actions.on_toggle_dropdown.clone();
                source_menu = source_menu.child(
                    BohrButton::new(format!("{}-src-p-{}", self.id, prof.id), prof.name.clone())
                        .variant(if active {
                            BohrButtonVariant::Primary
                        } else {
                            BohrButtonVariant::Ghost
                        })
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_sel {
                                cb(key.clone(), w, a);
                            }
                            if let Some(cb) = &on_cls {
                                cb(None, w, a);
                            }
                        }),
                );
            }
        }

        if !model.plugin_themes.is_empty() {
            source_menu = source_menu.child(
                div()
                    .mt(px(4.0))
                    .text_size(px(10.5))
                    .font_weight(FontWeight::BOLD)
                    .text_color(muted)
                    .child(l(locale, "插件主题", "Plugin Themes")),
            );
            for plug in &model.plugin_themes {
                let key = plug.key.clone();
                let active = model.selected_preset_id == key;
                let on_sel = self.actions.on_select_preset.clone();
                let on_cls = self.actions.on_toggle_dropdown.clone();
                source_menu = source_menu.child(
                    BohrButton::new(
                        format!("{}-src-pl-{}", self.id, plug.theme_id),
                        plug.name.clone(),
                    )
                    .variant(if active {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Ghost
                    })
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_sel {
                            cb(key.clone(), w, a);
                        }
                        if let Some(cb) = &on_cls {
                            cb(None, w, a);
                        }
                    }),
                );
            }
        }

        if !model.workshop_projects.is_empty() {
            source_menu = source_menu.child(
                div()
                    .mt(px(4.0))
                    .text_size(px(10.5))
                    .font_weight(FontWeight::BOLD)
                    .text_color(muted)
                    .child(l(locale, "工坊项目", "Workshop Projects")),
            );
            for proj in &model.workshop_projects {
                let key = format!("workshop:{}", proj.id);
                let active = model.selected_preset_id == key;
                let on_sel = self.actions.on_select_preset.clone();
                let on_cls = self.actions.on_toggle_dropdown.clone();
                source_menu = source_menu.child(
                    BohrButton::new(format!("{}-src-w-{}", self.id, proj.id), proj.name.clone())
                        .variant(if active {
                            BohrButtonVariant::Primary
                        } else {
                            BohrButtonVariant::Ghost
                        })
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_sel {
                                cb(key.clone(), w, a);
                            }
                            if let Some(cb) = &on_cls {
                                cb(None, w, a);
                            }
                        }),
                );
            }
        }

        source_menu
    }

    fn render_options_menu(&self, pal: &WorkspacePalette, locale: UiLocale) -> gpui::Div {
        let on_dup = self.actions.on_duplicate_profile.clone();
        let on_new = self.actions.on_create_profile.clone();
        let on_exp_te = self.actions.on_export_tetheme.clone();
        let on_cls_opts = self.actions.on_toggle_dropdown.clone();
        let sources = self.actions.on_toggle_dropdown.clone();
        let studio = self.actions.on_select_tab.clone();
        let advanced_menu = self.actions.on_toggle_dropdown.clone();
        let import = self.actions.on_import_theme.clone();
        let properties = self.actions.on_toggle_dropdown.clone();
        let zoom_in = self.actions.on_update_camera.clone();
        let zoom_out = zoom_in.clone();
        let camera = self.model.camera;
        let nav = self.actions.on_toggle_preview_navigation.clone();
        let expanded = self.model.preview_navigation_expanded;

        div()
            .w(px(210.0))
            .p(px(10.0))
            .rounded(px(12.0))
            .bg(pal.card_bg)
            .border_1()
            .border_color(pal.card_border)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                BohrButton::new(
                    format!("{}-zoom-in", self.id),
                    l(locale, "放大预览", "Zoom In"),
                )
                .variant(BohrButtonVariant::Ghost)
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &zoom_in {
                        cb(
                            AppearanceCameraPose {
                                zoom: camera.zoom * 1.2,
                                ..camera
                            }
                            .clamp(),
                            w,
                            a,
                        )
                    }
                }),
            )
            .child(
                BohrButton::new(
                    format!("{}-zoom-out", self.id),
                    l(locale, "缩小预览", "Zoom Out"),
                )
                .variant(BohrButtonVariant::Ghost)
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &zoom_out {
                        cb(
                            AppearanceCameraPose {
                                zoom: camera.zoom / 1.2,
                                ..camera
                            }
                            .clamp(),
                            w,
                            a,
                        )
                    }
                }),
            )
            .when(
                self.model.active_part == AppearancePartId::Navigation,
                |d| {
                    d.child(
                        BohrButton::new(
                            format!("{}-navigation-toggle", self.id),
                            if expanded {
                                l(locale, "收起侧边栏", "Collapse Sidebar")
                            } else {
                                l(locale, "展开侧边栏", "Expand Sidebar")
                            },
                        )
                        .variant(BohrButtonVariant::Ghost)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &nav {
                                cb(!expanded, w, a)
                            }
                        }),
                    )
                },
            )
            .child(
                BohrButton::new(
                    format!("{}-source-trigger", self.id),
                    l(locale, "编辑主题来源", "Theme Source"),
                )
                .variant(BohrButtonVariant::Ghost)
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &sources {
                        cb(Some("source-selector".into()), w, a);
                    }
                }),
            )
            .child(
                BohrButton::new(
                    format!("{}-tab-Studio", self.id),
                    l(locale, "主题属性与历史", "Properties & History"),
                )
                .variant(BohrButtonVariant::Ghost)
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &studio {
                        cb(AppearanceWorkspaceTab::Studio, w, a);
                    }
                    if let Some(cb) = &properties {
                        cb(Some("studio-properties".into()), w, a);
                    }
                }),
            )
            .child(
                BohrButton::new(
                    format!("{}-tab-Workshop", self.id),
                    l(locale, "高级工具", "Advanced Tools"),
                )
                .variant(BohrButtonVariant::Ghost)
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &advanced_menu {
                        cb(Some("advanced-tools".into()), w, a)
                    }
                }),
            )
            .child(
                BohrButton::new(
                    format!("{}-import-theme", self.id),
                    l(locale, "导入主题", "Import Theme"),
                )
                .variant(BohrButtonVariant::Ghost)
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &import {
                        cb(w, a);
                    }
                }),
            )
            .child(
                BohrButton::new(
                    format!("{}-opt-new", self.id),
                    l(locale, "新建主题方案", "New Profile"),
                )
                .variant(BohrButtonVariant::Ghost)
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &on_new {
                        cb(l(locale, "新建主题", "New Theme").into(), w, a);
                    }
                    if let Some(cb) = &on_cls_opts {
                        cb(None, w, a);
                    }
                }),
            )
            .child(
                BohrButton::new(
                    format!("{}-opt-dup", self.id),
                    l(locale, "创建副本", "Duplicate"),
                )
                .variant(BohrButtonVariant::Ghost)
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &on_dup {
                        cb(w, a);
                    }
                }),
            )
            .child(
                BohrButton::new(
                    format!("{}-opt-exp-te", self.id),
                    l(locale, "导出 .tetheme", "Export .tetheme"),
                )
                .variant(BohrButtonVariant::Ghost)
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &on_exp_te {
                        cb(w, a);
                    }
                }),
            )
    }

    fn render_bottom_dock(&self, pal: &WorkspacePalette, locale: UiLocale) -> gpui::Div {
        let model = &self.model;
        let adjust=model.active_tab==AppearanceWorkspaceTab::Adjust;
        let busy=model.pending_leave||model.pending_builtin_source.is_some();
        let preview=self.actions.on_toggle_full_preview.clone();

        let mut parts = div().id("appearance-dock-parts").flex().flex_1().min_w(px(0.)).overflow_x_scroll().items_center().gap(px(if adjust{5.}else{2.}));
        for meta in ALL_APPEARANCE_PARTS {
            let selected = model.active_part.canonical() == meta.id;
            let callback = self.actions.on_select_part.clone();
            let part = meta.id;
            let key = meta.key;
            let icon = match part {
                AppearancePartId::Overview => ui_svgs::MONITOR,
                AppearancePartId::InnerPanel | AppearancePartId::Background => {
                    ui_svgs::SQUARE_OUTLINE
                }
                AppearancePartId::Controls => ui_svgs::SLIDERS_HORIZONTAL,
                AppearancePartId::OuterPanel => ui_svgs::WINDOW_LAYOUT,
                AppearancePartId::Material => ui_svgs::HEADER_BAR,
                AppearancePartId::PlayerBar => ui_svgs::PLAY_CIRCLE,
                AppearancePartId::PlayerPage => ui_svgs::MUSIC_NOTE,
                AppearancePartId::Navigation => ui_svgs::SLIDERS_HORIZONTAL,
                AppearancePartId::Card => ui_svgs::LAYERS_CARD,
                AppearancePartId::GlobalFont => ui_svgs::TYPE_AA,
                AppearancePartId::AppearanceTheme => ui_svgs::PALETTE,
                _ => ui_svgs::SQUARE_OUTLINE,
            };
            parts = parts.child(
                div()
                    .id(SharedString::from(format!("{}-dock-part-{key}", self.id)))
                    .relative()
                    .h(px(34.)).flex_shrink_0()
                    .px(px(6.))
                    .rounded(px(5.))
                    .bg(if selected {
                        pal.fg.opacity(if adjust{0.10}else{0.08})
                    } else {
                        Hsla::transparent_black()
                    })
                    .text_color(pal.fg)
                    .text_size(px(13.))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                        if let Some(cb) = &callback {
                            cb(part, w, a);
                        }
                    })
                    .child(ui_svg_icon(icon, px(14.), pal.fg))
                    .child(meta.localized_label(locale))
                    .when(selected && !adjust, |d| {
                        d.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left(px(16.))
                                .right(px(16.))
                                .h(px(2.))
                                .bg(pal.fg_muted),
                        )
                    })
                    .child(
                        canvas(
                            |b, _, _| b,
                            move |b, _, _, cx| {
                                audit::record(format!("appearance-dock-part-{key}"), vec![b], cx)
                            },
                        )
                        .absolute()
                        .inset_0(),
                    ),
            );
        }
        let command = |key: &'static str,
                       label: &'static str,
                       enabled: bool,
                       callback: Option<Rc<dyn Fn(&mut Window, &mut App)>>| {
            if matches!(key,"undo"|"redo"|"full-preview"){
                let icon=match key{"undo"=>"undo","redo"=>"refresh",_=>"window-maximize"};
                let accessible = match (key, adjust) {
                    ("undo", true) => l(locale, "撤销外观调整", "Undo adjustments"),
                    ("redo", true) => l(locale, "重做外观调整", "Redo adjustments"),
                    ("undo", false) => l(locale, "撤销主题", "Undo theme"),
                    ("redo", false) => l(locale, "重做主题", "Redo theme"),
                    _ => l(locale, "全窗口预览", "Full Window Preview"),
                };
                let control=div().id(format!("appearance-command-{key}")).h(px(34.)).flex_shrink_0().rounded(px(6.)).flex().items_center().justify_center().gap(px(6.)).text_size(px(13.)).text_color(pal.fg).role(gpui::Role::Button).aria_label(accessible).aria_disabled(!enabled)
                    .when(key!="full-preview",|d|d.w(px(36.))).when(key=="full-preview",|d|d.px(px(10.)))
                    .child(crate::icons::prime_icon(icon,px(15.),pal.fg)).when(key=="full-preview",|d|d.child(label))
                    .when(!enabled,|d|d.opacity(0.42)).when(enabled,|d|d.focusable().tab_stop(true).cursor_pointer().on_click(move|_,w,cx|if let Some(f)=&callback{f(w,cx)}));
                return div().on_children_prepainted(move|b,_,cx|audit::record(format!("appearance-{key}"),b,cx)).child(control);
            }
            div()
                .relative()
                .on_children_prepainted(move |b, _, cx| {
                    audit::record(format!("appearance-{key}"), b, cx)
                })
                .child(
                    BohrButton::new(format!("{}-{key}", self.id), label)
                        .variant(BohrButtonVariant::Ghost)
                        .size(BohrButtonSize::Sm)
                        .px(px(6.))
                        .disabled(!enabled)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &callback {
                                cb(w, a);
                            }
                        }),
                )
        };
        div()
            .w_full()
            .px(px(48.))
            .pt(px(4.))
            .pb(px(13.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(command(
                        "undo",
                        "↶",
                        model.can_undo,
                        self.actions.on_undo.clone(),
                    ))
                    .child(command(
                        "redo",
                        "↻",
                        model.can_redo,
                        self.actions.on_redo.clone(),
                    ))
                    .child(if adjust {
                        command(
                            "full-preview",
                            l(locale, "全窗口预览", "Full Preview"),
                            !busy,
                            Some(Rc::new(move |w, cx| {
                                if let Some(cb) = &preview {
                                    cb(true, w, cx)
                                }
                            })),
                        )
                    } else {
                        command(
                            "reset-cat",
                            l(locale, "恢复本分类", "Reset Section"),
                            (model.active_tab == AppearanceWorkspaceTab::Workshop
                                || model.studio_domain != ThemeStudioDomain::Presets)
                                && !busy,
                            self.actions.on_reset_category.clone(),
                        )
                    }),
            )
            .child(parts)
            .child(div().flex_shrink_0().whitespace_nowrap().text_size(px(12.)).text_color(pal.fg_muted).child(
                if model.active_tab == AppearanceWorkspaceTab::Workshop {
                    match model.workshop_save_state.as_str() {
                        "pending" => l(locale, "等待保存", "Saving..."),
                        "failed" => l(locale, "保存失败", "Save failed"),
                        _ => l(locale, "已保存", "Saved"),
                    }
                } else if adjust {
                    if busy {
                        l(locale, "正在处理…", "Working...")
                    } else if model.dirty {
                        l(locale, "有未应用的调整", "Unapplied changes")
                    } else {
                        l(locale, "当前外观已保存", "Saved")
                    }
                } else if model.dirty {
                    l(locale, "有未应用的修改", "Unapplied edits")
                } else {
                    l(locale, "正在预览", "Previewing")
                },
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(if model.active_tab == AppearanceWorkspaceTab::Workshop {
                        command(
                            "save-project",
                            l(locale, "保存项目", "Save Project"),
                            true,
                            self.actions.on_workshop_save_project.clone(),
                        )
                    } else {
                        command(
                            "discard",
                            if adjust {
                                l(locale, "放弃调整", "Discard")
                            } else {
                                l(locale, "放弃主题修改", "Discard")
                            },
                            model.dirty && !busy,
                            self.actions.on_discard.clone(),
                        )
                    })
                    .when(model.active_tab == AppearanceWorkspaceTab::Workshop, |d| {
                        let en = model.workshop_live_preview;
                        let cb = self.actions.on_workshop_toggle_live_preview.clone();
                        d.child(
                            BohrButton::new(
                                "appearance-workshop-trial",
                                if en {
                                    l(locale, "退出试用（Esc）", "Exit Trial (Esc)")
                                } else {
                                    l(locale, "整窗试用", "Live Trial")
                                },
                            )
                            .size(BohrButtonSize::Sm)
                            .disabled(!en && model.workshop.diagnostics.errors > 0)
                            .on_click(move |_, w, cx| {
                                if let Some(cb) = &cb {
                                    cb(!en, w, cx)
                                }
                            }),
                        )
                    })
                    .child(if adjust {
                        let save = self.actions.on_save.clone();
                        let enabled = model.dirty && !busy;
                        let apply_lbl = l(locale, "应用外观", "Apply");
                        let applying_lbl = l(locale, "应用中…", "Applying...");
                        div()
                            .on_children_prepainted(|b, _, cx| {
                                audit::record("appearance-save".into(), b, cx)
                            })
                            .when(!enabled, |d| {
                                d.child(
                                    div()
                                        .id("appearance-adjust-apply-disabled")
                                        .role(gpui::Role::Button)
                                        .aria_label(apply_lbl)
                                        .aria_disabled(true)
                                        .h(px(34.))
                                        .px(px(10.))
                                        .rounded(px(8.))
                                        .bg(pal.fg_muted.opacity(0.55))
                                        .text_color(gpui::white())
                                        .text_size(px(13.))
                                        .flex()
                                        .items_center()
                                        .child(if busy { applying_lbl } else { apply_lbl }),
                                )
                            })
                            .when(enabled, |d| {
                                d.child(
                                    BohrButton::new("appearance-adjust-apply", apply_lbl)
                                        .variant(BohrButtonVariant::Primary)
                                        .size(BohrButtonSize::Md)
                                        .on_click(move |_, w, cx| {
                                            if let Some(cb) = &save {
                                                cb(w, cx)
                                            }
                                        }),
                                )
                            })
                    } else {
                        command(
                            "save",
                            l(locale, "应用主题", "Apply Theme"),
                            !busy,
                            self.actions.on_save.clone(),
                        )
                    }),
            )
    }
}

impl Styled for AppearancePageView {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for AppearancePageView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = ActiveLocaleState::current(cx);
        let pal = workspace_palette_for_window(window, cx);
        let editor_background = crate::ActiveThemeState::for_window(window, cx)
            .filter(|theme| {
                theme
                    .runtime
                    .modes
                    .appearance
                    .as_ref()
                    .and_then(|mode| mode.background_treatment)
                    == Some(twilight_theme::ThemeBackgroundTreatment::Gradient)
            })
            .map(|theme| {
                gpui::linear_gradient(
                    theme.tokens.number("background.gradientAngle"),
                    gpui::linear_color_stop(theme.tokens.color("background.gradientStart"), 0.),
                    gpui::linear_color_stop(theme.tokens.color("background.gradientEnd"), 1.),
                )
            })
            .unwrap_or_else(|| {
                // The source's settings-overlay-root paints --te-settings-bg above
                // document --te-app-bg; trialling an app colour must not tint the editor.
                if self.model.active_tab==AppearanceWorkspaceTab::Workshop
                    && let Some(theme)=crate::ActiveThemeState::for_window(window,cx) {
                    theme.tokens.color("surface.settings").into()
                } else {pal.bg.into()}
            });
        let top_header = self.render_top_header(&pal, locale, window, cx);
        let mut inspector = match self.model.active_tab {
            AppearanceWorkspaceTab::Adjust => render_adjust_inspector(
                &self.id,
                &self.model,
                &self.actions,
                &pal,
                self.bar_inspector.clone(),
                window,
                cx,
            ),
            AppearanceWorkspaceTab::Studio => {
                render_studio_inspector(&self.id, &self.model, &self.actions, &pal, window, cx)
            }
            AppearanceWorkspaceTab::Workshop => render_workshop_inspector(
                &self.id,
                &self.model,
                &self.actions,
                &pal,
                self.on_workshop_preview_state.clone(),
                self.on_workshop_preview_zoom.clone(),
                window,
                cx,
            ),
        };
        let stage = if let Some(render) = &self.native_preview {
            let tools = if self.model.full_window_preview {
                None
            } else if self.model.active_tab == AppearanceWorkspaceTab::Workshop {
                self.model.workshop_context_visible.then(|| workshop_context::render(
                    &self.model, &self.actions, &pal, locale, window, cx,
                ).into_any_element())
            } else {
                inspector.take().map(|pop| {
                    div()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                        .child(pop)
                        .into_any_element()
                })
            };
            render(&self.model, &self.actions, tools, window, cx)
        } else {
            render_preview_stage(
                &self.id,
                &self.model,
                &self.actions,
                &pal,
                self.bar_preview.as_ref(),
                window,
                cx,
            )
            .into_any_element()
        };
        let bottom_dock = if self.model.active_tab == AppearanceWorkspaceTab::Workshop {
            workshop_dock::render(&self.model, &self.actions, &pal, locale, window, cx)
        } else { self.render_bottom_dock(&pal, locale) };
        let src_menu = (self.model.open_dropdown.as_deref() == Some("source-selector"))
            .then(|| self.render_source_menu(&pal, locale));
        let opts_menu = (self.model.open_dropdown.as_deref() == Some("theme-options"))
            .then(|| self.render_options_menu(&pal, locale));

        let advanced_menu =
            (self.model.open_dropdown.as_deref() == Some("advanced-tools")).then(|| {
                let mut menu = div()
                    .w(px(210.))
                    .p(px(10.))
                    .rounded(px(12.))
                    .bg(pal.card_bg)
                    .border_1()
                    .border_color(pal.card_border)
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap(px(4.));
                for (tool, label) in WorkshopTool::MENU
                    .into_iter()
                    .map(|(t, _)| (t, t.localized_menu_label(locale)))
                    .chain([(WorkshopTool::All, l(locale, "全部工坊设置", "All Workshop Settings"))])
                {
                    let cb = self.actions.on_workshop_tool.clone();
                    menu = menu.child(
                        BohrButton::new(format!("{}-advanced-{tool:?}", self.id), label)
                            .variant(BohrButtonVariant::Ghost)
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &cb {
                                    cb(Some(tool), w, a)
                                }
                            }),
                    );
                }
                menu
            });
        let workshop_panel = if self.model.active_tab == AppearanceWorkspaceTab::Workshop
            && !self.model.full_window_preview
        {
            self.model.workshop_tool.zip(inspector.take())
        } else {
            None
        };
        let pending_switch =
            self.model.pending_builtin_source.is_some() || self.model.pending_leave;
        let decide_switch = if self.model.pending_leave {
            self.actions.on_resolve_leave.clone()
        } else {
            self.actions.on_resolve_source_switch.clone()
        };
        let cancel_switch = decide_switch.clone();
        let esc_workshop = self.model.active_tab == AppearanceWorkspaceTab::Workshop
            && self.model.workshop_tool.is_some();
        let close_workshop = self.actions.on_workshop_tool.clone();
        let esc_trial=self.model.workshop_live_preview;
        let stop_trial=self.actions.on_workshop_toggle_live_preview.clone();
        let esc_delete = self.model.workshop_delete.is_some();
        let cancel_delete = self.actions.on_workshop_confirm_delete.clone();
        let esc_dropdown = self.model.open_dropdown.is_some();
        let esc_bg_open = self.model.background_customizer_open;
        let esc_full = self.model.full_window_preview;
        let esc_3d = self.model.camera.exploded_3d;
        let esc_part = self.model.active_part;
        let esc_cam = self.model.camera;
        let on_esc_drop = self.actions.on_toggle_dropdown.clone();
        let on_esc_bg = self.actions.background_actions.on_close.clone();
        let on_esc_full = self.actions.on_toggle_full_preview.clone();
        let on_esc_cam = self.actions.on_update_camera.clone();
        let on_esc_part = self.actions.on_select_part.clone();

        let bg_modal = self.model.background_customizer_open.then(|| {
            BackgroundAppearanceCustomizer::new(
                format!("{}-bg-modal", self.id),
                self::model::BackgroundCustomizerModel {
                    embedded: false,
                    ..self.model.background_customizer.clone()
                },
            )
            .actions(self.actions.background_actions.clone())
        });

        let mut root = div()
            .id(self.id.clone())
            .relative()
            .flex()
            .flex_col()
            .justify_between()
            .w_full()
            .h_full()
            .min_h_0()
            .bg(editor_background)
            .on_key_down(move |ev: &KeyDownEvent, w, a| {
                if ev.keystroke.key == "escape" {
                    if esc_trial {
                        if let Some(cb)=&stop_trial{cb(false,w,a);}a.stop_propagation();
                    } else if esc_delete {
                        if let Some(cb) = &cancel_delete {
                            cb(false, w, a);
                        }
                        a.stop_propagation();
                    } else if pending_switch {
                        if let Some(cb) = &cancel_switch {
                            cb(false, w, a);
                        }
                        a.stop_propagation();
                    } else if esc_dropdown {
                        if let Some(cb) = &on_esc_drop {
                            cb(None, w, a);
                        }
                        a.stop_propagation();
                    } else if esc_workshop {
                        if let Some(cb) = &close_workshop {
                            cb(None, w, a)
                        }
                        workshop_context::focus_more(w, a);
                        a.stop_propagation();
                    } else if esc_bg_open {
                        if let Some(cb) = &on_esc_bg {
                            cb(w, a);
                        }
                        a.stop_propagation();
                    } else if esc_full {
                        if let Some(cb) = &on_esc_full {
                            cb(false, w, a);
                        }
                        a.stop_propagation();
                    } else if esc_3d {
                        if let Some(cb) = &on_esc_cam {
                            let mut p = esc_cam;
                            p.exploded_3d = false;
                            cb(p, w, a);
                        }
                        a.stop_propagation();
                    } else if esc_part != AppearancePartId::Overview {
                        if let Some(cb) = &on_esc_part {
                            cb(AppearancePartId::Overview, w, a);
                        }
                        a.stop_propagation();
                    }
                }
            });
        root.style().refine(&self.style);

        let switch_prompt = pending_switch.then(|| {
            let cancel = decide_switch.clone();
            div()
                .id("appearance-switch-prompt")
                .absolute()
                .inset_0()
                .occlude()
                .bg(gpui::rgba(0x00000055))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .bg(pal.card_bg)
                        .text_color(pal.fg)
                        .border_1()
                        .border_color(pal.card_border)
                        .rounded(px(14.))
                        .p(px(20.))
                        .flex()
                        .flex_col()
                        .gap(px(16.))
                        .child(if self.model.pending_leave {
                            l(locale, "放弃尚未应用的修改并离开？", "Discard unapplied changes and leave?").to_string()
                        } else {
                            if self.model.source_prompt.is_empty() {
                                l(locale, "放弃尚未应用的外观调整？", "Discard unapplied adjustments?").to_string()
                            } else {
                                self.model.source_prompt.clone()
                            }
                        })
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap(px(8.))
                                .child(
                                    BohrButton::new(
                                        "theme-switch-cancel",
                                        l(locale, "继续编辑", "Keep Editing"),
                                    )
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &cancel {
                                            cb(false, w, a)
                                        }
                                    }),
                                )
                                .child(
                                    BohrButton::new(
                                        "theme-switch-discard",
                                        if self.model.pending_leave {
                                            l(locale, "放弃并离开", "Discard & Leave")
                                        } else {
                                            l(locale, "放弃并切换", "Discard & Switch")
                                        },
                                    )
                                    .variant(BohrButtonVariant::Primary)
                                    .on_click(
                                        move |_, w, a| {
                                            if let Some(cb) = &decide_switch {
                                                cb(true, w, a)
                                            }
                                        },
                                    ),
                                ),
                        ),
                )
        });
        root.when(!self.model.full_window_preview, |r| r.child(top_header))
            .when(!self.model.full_window_preview && !crate::classic_frontend(cx), |r| {
                r.child(div()
                    .flex_none()
                    .mx(px((window.viewport_size().width.as_f32() * 0.04).clamp(24., 48.)))
                    .mt(px(6.))
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .text_color(pal.fg_muted)
                    .on_children_prepainted(|bounds, _, cx| {
                        audit::record("appearance-nova-scope".into(), bounds.to_vec(), cx);
                    })
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(12.))
                    .child(l(locale,
                        "Nova 同步导航图标、播放页、歌词和播放栏。完整主题布局请使用经典版。",
                        "Nova uses navigation icons, Now Playing, lyrics and player bar styles. Classic uses the full layout."))
                    .when(cx.has_global::<crate::nova::OpenNovaStudio>(), |d| {
                        let fg = pal.fg;
                        d.child(
                            div()
                                .id("appearance-open-nova-studio")
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .px(px(10.))
                                .h(px(26.))
                                .rounded(px(13.))
                                .cursor_pointer()
                                .text_color(pal.fg)
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .bg(pal.fg.opacity(0.06))
                                .hover(move |s| s.bg(fg.opacity(0.1)))
                                .child(l(locale, "返回 Nova 自定义主题", "Back to Nova theme editor"))
                                .on_click(|_, _, cx| {
                                    let open = cx.global::<crate::nova::OpenNovaStudio>().0.clone();
                                    open(cx);
                                }),
                        )
                    }))
            })
            .when(!self.model.source_error.is_empty() && !(self.model.active_tab==AppearanceWorkspaceTab::Workshop && self.model.workshop_context_visible && !self.model.workshop_live_preview), |r| {
                r.child(
                    div()
                        .mx(px(32.0))
                        .mb(px(6.0))
                        .px(px(12.0))
                        .py(px(6.0))
                        .rounded(px(8.0))
                        .bg(pal.danger.opacity(0.14))
                        .text_size(px(12.0))
                        .text_color(pal.danger)
                        .child(self.model.source_error.clone()),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap(px(16.0))
                    .px(px(24.0))
                    .pt(px(if self.model.active_tab == AppearanceWorkspaceTab::Workshop {16.} else {21.}))
                    .pb(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(stage),
                    )
                    .when(!self.model.full_window_preview, |d| {
                        d.when_some(inspector, |this, pop| {
                            this.child(
                                div()
                                    .absolute()
                                    .right(px(24.))
                                    .top(px(16.))
                                    .flex()
                                    .items_center()
                                    .child(pop),
                            )
                        })
                    })
                    .when_some(bg_modal, |this, modal| {
                        this.child(div().absolute().inset_0().child(modal))
                    }),
            )
            .child(bottom_dock)
            .when_some(workshop_panel, |r, (tool, panel)| {
                r.child(
                    div()
                        .absolute()
                        .top(px(if tool == WorkshopTool::Context {workshop_context::panel_top(window,cx)-40.} else {tool.top()}))
                        .when(tool != WorkshopTool::Context, |d| d.right(px(12.)))
                        .when(tool == WorkshopTool::Context, |d| d.left(px(workshop_context::panel_left(window,cx).unwrap_or((window.viewport_size().width.as_f32()-392.).max(12.)))))
                        .occlude()
                        .child(panel),
                )
            })
            .when_some(advanced_menu, |r, menu| {
                r.child(
                    div()
                        .absolute()
                        .top(px(58.))
                        .right(px(32.))
                        .occlude()
                        .child(menu),
                )
            })
            .when_some(src_menu, |r, menu| {
                r.child(
                    div()
                        .absolute()
                        .top(px(58.0))
                        .right(px(210.0))
                        .occlude()
                        .child(menu),
                )
            })
            .when_some(opts_menu, |r, menu| {
                r.child(
                    div()
                        .absolute()
                        .top(px(58.0))
                        .right(px(32.0))
                        .occlude()
                        .child(menu),
                )
            })
            .children(switch_prompt)
            .when_some(self.model.workshop_delete.clone(), |r, (_, _, name)| {
                let confirm = self.actions.on_workshop_confirm_delete.clone();
                let cancel = confirm.clone();
                r.child(
                    div()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .bg(gpui::rgba(0x00000055))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .w(px(360.))
                                .p(px(20.))
                                .rounded(px(12.))
                                .bg(pal.card_bg)
                                .text_color(pal.fg)
                                .flex()
                                .flex_col()
                                .gap(px(15.))
                                .child(
                                    div()
                                        .text_size(px(18.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(if locale.is_en() {
                                            format!("Delete \"{name}\"?")
                                        } else {
                                            format!("删除「{name}」？")
                                        }),
                                )
                                .child(l(
                                    locale,
                                    "删除编辑项目及其备份。已经应用的主题仍可使用。",
                                    "Deletes this project and its backup. Applied themes remain usable.",
                                ))
                                .child(
                                    div()
                                        .flex()
                                        .justify_end()
                                        .gap(px(8.))
                                        .child(
                                            BohrButton::new(
                                                "workshop-delete-cancel",
                                                l(locale, "取消", "Cancel"),
                                            )
                                            .on_click(move |_, w, a| {
                                                if let Some(cb) = &cancel {
                                                    cb(false, w, a)
                                                }
                                            }),
                                        )
                                        .child(
                                            BohrButton::new(
                                                "workshop-delete-confirm",
                                                l(locale, "删除编辑项目", "Delete Project"),
                                            )
                                            .variant(BohrButtonVariant::DangerSolid)
                                            .on_click(
                                                move |_, w, a| {
                                                    if let Some(cb) = &confirm {
                                                        cb(true, w, a)
                                                    }
                                                },
                                            ),
                                        ),
                                ),
                        ),
                )
            })
    }
}

#[cfg(test)]
mod appearance_workspace_tests {
    use super::*;

    #[test]
    fn eleven_parts_map_legacy_background_to_inner_panel() {
        assert_eq!(ALL_APPEARANCE_PARTS.len(), 11);
        assert_eq!(
            AppearancePartId::from_key("background"),
            Some(AppearancePartId::InnerPanel)
        );
        assert_eq!(
            AppearancePartId::Background.meta().id,
            AppearancePartId::InnerPanel
        );
        let mat = AppearancePartId::Material.meta();
        assert_eq!(mat.key, "material");
        assert_eq!(mat.label, "标题栏");
        assert_eq!(
            mat.layer_scope,
            Some(twilight_theme::AppearanceLayerScope::Material)
        );

        let proj = project_appearance_layers_2d(
            AppearanceCameraPose {
                yaw_deg: 20.0,
                pitch_deg: 10.0,
                exploded_3d: true,
                ..Default::default()
            },
            AppearancePartId::Material,
        );
        let title_proj = proj
            .iter()
            .find(|p| p.layer_id == "title")
            .expect("title layer");
        assert_eq!(title_proj.part, AppearancePartId::Material);
        assert_eq!(title_proj.opacity, 1.0);
    }

    #[test]
    fn workshop_state_handles_templates_layers_and_4x4_grid() {
        let mut st = ThemeWorkshopPageState::from_template("ws-t1", "glass").expect("template");
        assert!(st.add_layer(
            twilight_theme::ThemeTone::Dark,
            twilight_theme::WorkshopLayerKind::Gradient
        ));
        assert!(st.paint_shell_cell(1, 0));
        assert!(st.dirty);
    }

    #[test]
    fn all_7_builtin_presets_source_keys_matching_and_labels_never_double_prefix() {
        use twilight_theme::get_built_in_theme_preset;

        assert_eq!(BUILT_IN_THEME_PRESETS.len(), 7);
        for spec in BUILT_IN_THEME_PRESETS.iter() {
            assert!(
                spec.id.starts_with("builtin:") && !spec.id.starts_with("builtin:builtin:"),
                "unexpected preset id: {}",
                spec.id
            );
            let slug = spec
                .id
                .strip_prefix("builtin:")
                .expect("single builtin prefix");
            let key = builtin_preset_source_key(&spec.id);
            assert_eq!(key, format!("preset:builtin:{slug}"));
            assert!(
                !key.contains("builtin:builtin:"),
                "double builtin prefix emitted for {}: {key}",
                spec.id
            );
            // Idempotency and legacy double-prefix normalization
            assert_eq!(builtin_preset_source_key(slug), key);
            assert_eq!(builtin_preset_source_key(&key), key);
            assert_eq!(
                builtin_preset_source_key(&format!("preset:builtin:builtin:{slug}")),
                key
            );

            let stripped = key.strip_prefix("preset:").expect("preset: prefix");
            let resolved = get_built_in_theme_preset(stripped)
                .unwrap_or_else(|| panic!("preset should resolve: {stripped}"));
            assert_eq!(resolved.id, spec.id);
            assert_eq!(resolved.name, spec.name);

            // Key matching across canonical, raw builtin, bare slug, and legacy double-prefix
            assert!(matches_builtin_preset_key(&key, &spec.id));
            assert!(matches_builtin_preset_key(&spec.id, &spec.id));
            assert!(matches_builtin_preset_key(slug, &spec.id));
            assert!(matches_builtin_preset_key(
                &format!("preset:builtin:builtin:{slug}"),
                &spec.id
            ));
            // Must never cross-match non-builtin keys or other presets
            assert!(!matches_builtin_preset_key(
                &format!("profile:{slug}"),
                &spec.id
            ));
            assert!(!matches_builtin_preset_key(
                &format!("profile:{}", spec.id),
                &spec.id
            ));
            assert!(!matches_builtin_preset_key(
                &format!("plugin:p:{slug}"),
                &spec.id
            ));
            assert!(!matches_builtin_preset_key(
                &format!("workshop:{slug}"),
                &spec.id
            ));
            for other in BUILT_IN_THEME_PRESETS.iter().filter(|o| o.id != spec.id) {
                assert!(!matches_builtin_preset_key(&key, &other.id));
            }

            // AppearancePageView::current_source_label() must return exact spec.name
            for candidate in [
                key.clone(),
                spec.id.clone(),
                slug.to_string(),
                format!("preset:builtin:builtin:{slug}"),
            ] {
                let mut m = AppearanceWorkspaceModel::default();
                m.selected_preset_id = candidate.clone();
                let view = AppearancePageView::new("test-appearance", m);
                let label = view.current_source_label();
                assert_eq!(
                    label, spec.name,
                    "source label mismatch for {} (input `{candidate}`)",
                    spec.id
                );
                if spec.id != twilight_theme::TWILIGHT_DEFAULT_THEME_ID {
                    assert_ne!(
                        label, "Twilight Default",
                        "non-default preset {} fell back to Twilight Default",
                        spec.id
                    );
                }
            }
        }
    }
}
