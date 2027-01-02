//! Adjust tab inspector (`AppearanceSurfaceInspector`, `AppearanceLayersHost`,
//! `BackgroundAppearanceCustomizer`, `LiquidGlassSettings`, `CardAppearanceSettings`,
//! `FontRenderingSettings`, `UiDensity`, `PlayerBar`, `PlayerPage`, `GlobalFont`, `AppearanceTheme`).

use super::super::{WorkspacePalette, badge_pill, labeled_slider_row, labeled_switch_row, section_heading};
use super::background_customizer::BackgroundAppearanceCustomizer;
use super::model::{
    AppearancePartId, AppearanceWorkspaceActions, AppearanceWorkspaceModel, AppearanceWorkspaceTab,
    ThemeStudioDomain, builtin_preset_source_key, matches_builtin_preset_key, scope_layers,
};
use crate::audit;
use crate::controls::{BohrButton, BohrButtonSize, BohrButtonVariant, BohrInput};
use crate::locale::{ActiveLocaleState, UiLocale, l};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, ElementId, FontWeight, InteractiveElement as _, MouseButton, ParentElement, SharedString,
    StatefulInteractiveElement as _, Styled, Window, canvas, div, px,
};
use twilight_theme::{
    APP_ACCENT_COLORS, AppFontRendering, AppearanceControlLayers, AppearanceEffectMotion,
    AppearanceLayerScope, AppearanceLayerTone, BUILT_IN_THEME_PRESETS, CardAppearanceSettings,
    CardHoverEffect, CardShadowStrength, ComponentMaterialMode, LayerPlacement,
    LiquidGlassCoverage, LiquidGlassSettings, SkinFitMode, SurfaceMaterial, ThemeTone,
    normalize_app_font_family,
};

pub(crate) fn render_adjust_inspector(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    bar_inspector: Option<gpui::AnyView>,
    _window: &mut Window,
    cx: &mut App,
) -> Option<gpui::Stateful<gpui::Div>> {
    if model.active_tab != AppearanceWorkspaceTab::Adjust
        || model.active_part == AppearancePartId::Overview
    {
        return None;
    }

    let locale = ActiveLocaleState::current(cx);
    let part = model.active_part;
    let meta = part.meta();
    let layer_tone = if model.tone == ThemeTone::Dark {
        AppearanceLayerTone::Dark
    } else {
        AppearanceLayerTone::Light
    };

    let mut body = div().flex().flex_col().gap(px(12.0)).w_full();

    match part {
        AppearancePartId::Overview | AppearancePartId::AppearanceTheme => {
            body = render_overview_or_theme_panel(id, model, actions, pal, locale, body);
        }
        AppearancePartId::Background => {
            let customizer = BackgroundAppearanceCustomizer::new(
                format!("{id}-adj-bg-customizer"),
                super::model::BackgroundCustomizerModel {
                    embedded: true,
                    ..model.background_customizer.clone()
                },
            )
            .actions(actions.background_actions.clone());
            body = body.child(customizer);
        }
        AppearancePartId::GlobalFont => {
            body = render_global_font_panel(id, model, actions, pal, locale, body);
        }
        AppearancePartId::PlayerPage => {
            body = render_player_page_panel(id, model, actions, pal, locale, body);
        }
        AppearancePartId::PlayerBar => {
            if let Some(bar_view) = bar_inspector {
                body = body.child(
                    div()
                        .rounded(px(10.0))
                        .bg(pal.hover_bg)
                        .border_1()
                        .border_color(pal.card_border)
                        .p(px(8.0))
                        .child(bar_view),
                );
            }
            body = render_layer_scope_panel(
                id,
                AppearanceLayerScope::PlayerBar,
                layer_tone,
                model,
                actions,
                pal,
                locale,
                body,
            );
            body = render_liquid_glass_panel(id, model, actions, pal, locale, body);
        }
        AppearancePartId::Card => {
            body = render_card_panel(id, model, actions, pal, locale, body);
            body = render_layer_scope_panel(
                id,
                AppearanceLayerScope::Card,
                layer_tone,
                model,
                actions,
                pal,
                locale,
                body,
            );
        }
        AppearancePartId::Material => {
            body = render_surface_material_panel(id, model, actions, pal, locale, body);
            body = render_liquid_glass_panel(id, model, actions, pal, locale, body);
            body = render_layer_scope_panel(
                id,
                AppearanceLayerScope::Material,
                layer_tone,
                model,
                actions,
                pal,
                locale,
                body,
            );
        }
        AppearancePartId::InnerPanel
        | AppearancePartId::OuterPanel
        | AppearancePartId::Controls
        | AppearancePartId::Navigation => {
            let scope = meta.layer_scope.unwrap_or(AppearanceLayerScope::InnerPanel);
            body = render_layer_scope_panel(
                id, scope, layer_tone, model, actions, pal, locale, body,
            );
            if matches!(
                part,
                AppearancePartId::Navigation | AppearancePartId::Controls
            ) {
                body = render_liquid_glass_panel(id, model, actions, pal, locale, body);
            }
        }
    }

    let mut card = div()
        .id(ElementId::Name(SharedString::from(format!(
            "{id}-adjust-inspector"
        ))))
        .relative()
        .w(px(360.0))
        .max_h(px(540.0))
        .overflow_y_scroll()
        .p(px(16.0))
        .rounded(px(16.0))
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
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(meta.localized_label(locale)),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(pal.fg_muted)
                                .child(meta.localized_hint(locale)),
                        ),
                )
                .when(part != AppearancePartId::Overview, |d| {
                    let on_back = actions.on_select_part.clone();
                    d.child(
                        BohrButton::new(format!("{id}-adj-overview"), l(locale, "整窗", "Window"))
                            .variant(BohrButtonVariant::Ghost)
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_back {
                                    cb(AppearancePartId::Overview, w, a);
                                }
                            }),
                    )
                }),
        )
        .child(body);

    card = card.child(
        canvas(
            |b, _, _| b,
            |b, _, _, app| {
                audit::record("appearance-adjust-inspector".into(), vec![b], app);
            },
        )
        .absolute()
        .inset_0(),
    );
    Some(card)
}

fn render_overview_or_theme_panel(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
    mut body: gpui::Div,
) -> gpui::Div {
    let on_light = actions.on_set_tone.clone();
    let on_dark = actions.on_set_tone.clone();
    let on_cover = actions.on_toggle_cover_accent.clone();
    let on_open_bg = actions.on_open_background_customizer.clone();
    let on_go_studio = actions.on_select_tab.clone();
    let on_go_domain = actions.on_select_domain.clone();

    body = body
        .child(section_heading(
            l(locale, "色彩基调与表面材质", "Color Tone & Surface Material"),
            "",
            pal,
        ))
        .child(
            div()
                .flex()
                .gap(px(6.0))
                .child(
                    BohrButton::new(
                        format!("{id}-adj-tone-light"),
                        l(locale, "浅色预览", "Light Preview"),
                    )
                        .variant(if model.tone == ThemeTone::PureWhite {
                            BohrButtonVariant::Primary
                        } else {
                            BohrButtonVariant::Secondary
                        })
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_light {
                                cb(ThemeTone::PureWhite, w, a);
                            }
                        }),
                )
                .child(
                    BohrButton::new(
                        format!("{id}-adj-tone-dark"),
                        l(locale, "深色预览", "Dark Preview"),
                    )
                        .variant(if model.tone == ThemeTone::Dark {
                            BohrButtonVariant::Primary
                        } else {
                            BohrButtonVariant::Secondary
                        })
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_dark {
                                cb(ThemeTone::Dark, w, a);
                            }
                        }),
                ),
        )
        .child(labeled_switch_row(
            format!("{id}-adj-cover-accent"),
            l(locale, "封面取色自适应主题色", "Cover-Adaptive Accent Color"),
            l(
                locale,
                "跟随当前播放封面动态更新高亮主色与交互色",
                "Dynamically derive accent and interactive colors from current cover art",
            ),
            model.cover_accent_enabled,
            false,
            move |checked, w, a| {
                if let Some(cb) = &on_cover {
                    cb(checked, w, a);
                }
            },
            pal,
        ));

    body = render_surface_material_panel(id, model, actions, pal, locale, body);

    let mut presets = div().flex().flex_wrap().gap(px(6.0));
    for spec in BUILT_IN_THEME_PRESETS.iter() {
        let key = builtin_preset_source_key(&spec.id);
        let active = matches_builtin_preset_key(&model.selected_preset_id, &spec.id);
        let on_sel = actions.on_select_preset.clone();
        presets = presets.child(
            BohrButton::new(format!("{id}-adj-preset-{}", spec.id), spec.name.clone())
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
                }),
        );
    }

    let mut accent_row = div().flex().flex_wrap().gap(px(6.0));
    for &(_label, hex) in APP_ACCENT_COLORS.iter().take(10) {
        let parsed = crate::theme_cx::parse_css_color(hex).unwrap_or(pal.primary);
        let on_tok = actions.on_set_token.clone();
        let tone = model.tone;
        accent_row = accent_row.child(
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "{id}-adj-accent-{hex}"
                ))))
                .w(px(22.0))
                .h(px(22.0))
                .rounded(px(999.0))
                .bg(parsed)
                .border_1()
                .border_color(pal.card_border)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                    if let Some(cb) = &on_tok {
                        cb(tone, "color.primary.500".into(), hex.to_string(), w, a);
                    }
                }),
        );
    }

    body = body
        .child(section_heading(
            l(locale, "内置主题预设", "Built-in Theme Presets"),
            "",
            pal,
        ))
        .child(presets)
        .child(section_heading(
            l(locale, "快速强调色", "Quick Accent Color"),
            "",
            pal,
        ))
        .child(accent_row)
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.0))
                .child(
                    BohrButton::new(
                        format!("{id}-adj-open-bg-modal"),
                        l(locale, "打开背景自定义器", "Open Background Customizer"),
                    )
                        .variant(BohrButtonVariant::Secondary)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_open_bg {
                                cb(None, w, a);
                            }
                        }),
                )
                .child(
                    BohrButton::new(
                        format!("{id}-adj-goto-studio"),
                        l(locale, "进入 Theme Studio", "Open Theme Studio"),
                    )
                        .variant(BohrButtonVariant::Ghost)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_go_domain {
                                cb(ThemeStudioDomain::Personalization, w, a);
                            }
                            if let Some(cb) = &on_go_studio {
                                cb(AppearanceWorkspaceTab::Studio, w, a);
                            }
                        }),
                ),
        );

    body
}

fn render_surface_material_panel(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
    body: gpui::Div,
) -> gpui::Div {
    let modes = [
        (SurfaceMaterial::Standard, "标准", l(locale, "标准", "Standard")),
        (SurfaceMaterial::Transparent, "通透", l(locale, "通透", "Transparent")),
        (SurfaceMaterial::LiquidGlass, "液态玻璃", l(locale, "液态玻璃 · Beta", "Liquid Glass · Beta")),
    ];
    let mut row = div().flex().flex_wrap().gap(px(6.0));
    for (mat, id_key, label) in modes {
        let active = model.surface_material == mat;
        let on_mat = actions.on_set_surface_material.clone();
        row = row.child(
            BohrButton::new(format!("{id}-surf-mat-{id_key}"), label)
                .variant(if active {
                    BohrButtonVariant::Primary
                } else {
                    BohrButtonVariant::Secondary
                })
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &on_mat {
                        cb(mat, w, a);
                    }
                }),
        );
    }
    body.child(section_heading(
        l(locale, "全局表面材质", "Global Surface Material"),
        "",
        pal,
    ))
    .child(row)
}

fn render_liquid_glass_panel(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
    mut body: gpui::Div,
) -> gpui::Div {
    let lg = model.draft.liquid_glass;
    let is_dark = model.tone == ThemeTone::Dark;
    let theme = if is_dark { lg.dark } else { lg.light };

    let on_nav = actions.on_update_liquid_glass.clone();
    let on_full_nav = actions.on_update_liquid_glass.clone();
    let on_titlebar = actions.on_update_liquid_glass.clone();
    let on_bar = actions.on_update_liquid_glass.clone();
    let on_snav = actions.on_update_liquid_glass.clone();
    let on_adapt = actions.on_update_liquid_glass.clone();
    let on_ptr = actions.on_update_liquid_glass.clone();
    let on_cov_func = actions.on_update_liquid_glass.clone();
    let on_cov_exp = actions.on_update_liquid_glass.clone();
    let on_reset_lg = actions.on_update_liquid_glass.clone();

    let emit_theme = move |updated_theme: twilight_theme::LiquidGlassTheme| {
        let mut next = lg;
        if is_dark {
            next.dark = updated_theme;
        } else {
            next.light = updated_theme;
        }
        next
    };

    let mut sliders = div().flex().flex_col().gap(px(8.0));
    let cb_disp = actions.on_update_liquid_glass.clone();
    let cb_blur = actions.on_update_liquid_glass.clone();
    let cb_sat = actions.on_update_liquid_glass.clone();
    let cb_abr = actions.on_update_liquid_glass.clone();
    let cb_ela = actions.on_update_liquid_glass.clone();
    let cb_spec = actions.on_update_liquid_glass.clone();
    let cb_tint = actions.on_update_liquid_glass.clone();

    sliders = sliders
        .child(labeled_slider_row(
            format!("{id}-lg-disp"),
            l(locale, "折射位移强度", "Refraction Displacement"),
            "",
            theme.displacement_scale,
            twilight_theme::LIQUID_GLASS_BOUNDS.displacement_scale.min,
            twilight_theme::LIQUID_GLASS_BOUNDS.displacement_scale.max,
            1.0,
            false,
            move |v, w, a| {
                if let Some(cb) = &cb_disp {
                    let mut t = theme;
                    t.displacement_scale = v;
                    cb(emit_theme(t), w, a);
                }
            },
            pal,
        ))
        .child(labeled_slider_row(
            format!("{id}-lg-blur"),
            l(locale, "光学模糊", "Optical Blur"),
            "px",
            theme.blur_amount,
            twilight_theme::LIQUID_GLASS_BOUNDS.blur_amount.min,
            twilight_theme::LIQUID_GLASS_BOUNDS.blur_amount.max,
            0.5,
            false,
            move |v, w, a| {
                if let Some(cb) = &cb_blur {
                    let mut t = theme;
                    t.blur_amount = v;
                    cb(emit_theme(t), w, a);
                }
            },
            pal,
        ))
        .child(labeled_slider_row(
            format!("{id}-lg-sat"),
            l(locale, "色彩饱和度", "Color Saturation"),
            "%",
            theme.saturation,
            twilight_theme::LIQUID_GLASS_BOUNDS.saturation.min,
            twilight_theme::LIQUID_GLASS_BOUNDS.saturation.max,
            1.0,
            false,
            move |v, w, a| {
                if let Some(cb) = &cb_sat {
                    let mut t = theme;
                    t.saturation = v;
                    cb(emit_theme(t), w, a);
                }
            },
            pal,
        ))
        .child(labeled_slider_row(
            format!("{id}-lg-abr"),
            l(locale, "边缘色散", "Chromatic Aberration"),
            "",
            theme.aberration_intensity,
            twilight_theme::LIQUID_GLASS_BOUNDS.aberration_intensity.min,
            twilight_theme::LIQUID_GLASS_BOUNDS.aberration_intensity.max,
            0.1,
            false,
            move |v, w, a| {
                if let Some(cb) = &cb_abr {
                    let mut t = theme;
                    t.aberration_intensity = v;
                    cb(emit_theme(t), w, a);
                }
            },
            pal,
        ))
        .child(labeled_slider_row(
            format!("{id}-lg-ela"),
            l(locale, "阻尼弹性", "Damping Elasticity"),
            "%",
            theme.elasticity,
            twilight_theme::LIQUID_GLASS_BOUNDS.elasticity.min,
            twilight_theme::LIQUID_GLASS_BOUNDS.elasticity.max,
            1.0,
            false,
            move |v, w, a| {
                if let Some(cb) = &cb_ela {
                    let mut t = theme;
                    t.elasticity = v;
                    cb(emit_theme(t), w, a);
                }
            },
            pal,
        ))
        .child(labeled_slider_row(
            format!("{id}-lg-spec"),
            l(locale, "高光强度", "Specular Intensity"),
            "%",
            theme.specular_opacity,
            twilight_theme::LIQUID_GLASS_BOUNDS.specular_opacity.min,
            twilight_theme::LIQUID_GLASS_BOUNDS.specular_opacity.max,
            1.0,
            false,
            move |v, w, a| {
                if let Some(cb) = &cb_spec {
                    let mut t = theme;
                    t.specular_opacity = v;
                    cb(emit_theme(t), w, a);
                }
            },
            pal,
        ))
        .child(labeled_slider_row(
            format!("{id}-lg-tint"),
            l(locale, "玻璃染色透明度", "Glass Tint Opacity"),
            "%",
            theme.tint_opacity,
            twilight_theme::LIQUID_GLASS_BOUNDS.tint_opacity.min,
            twilight_theme::LIQUID_GLASS_BOUNDS.tint_opacity.max,
            1.0,
            false,
            move |v, w, a| {
                if let Some(cb) = &cb_tint {
                    let mut t = theme;
                    t.tint_opacity = v;
                    cb(emit_theme(t), w, a);
                }
            },
            pal,
        ));

    body = body
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.fg)
                        .child(l(locale, "液态玻璃光学参数", "Liquid Glass Optics"))
                        .child(badge_pill("Beta", pal.primary, pal.primary_soft)),
                )
                .child(
                    BohrButton::new(
                        format!("{id}-lg-reset"),
                        l(locale, "恢复默认参数", "Reset Defaults"),
                    )
                        .variant(BohrButtonVariant::Ghost)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_reset_lg {
                                cb(LiquidGlassSettings::default(), w, a);
                            }
                        }),
                ),
        )
        .child(
            div()
                .flex()
                .gap(px(6.0))
                .child(
                    BohrButton::new(
                        format!("{id}-lg-cov-func"),
                        l(locale, "功能组件模式", "Functional"),
                    )
                        .variant(if lg.coverage == LiquidGlassCoverage::Functional {
                            BohrButtonVariant::Primary
                        } else {
                            BohrButtonVariant::Secondary
                        })
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_cov_func {
                                cb(
                                    LiquidGlassSettings {
                                        coverage: LiquidGlassCoverage::Functional,
                                        ..lg
                                    },
                                    w,
                                    a,
                                );
                            }
                        }),
                )
                .child(
                    BohrButton::new(
                        format!("{id}-lg-cov-exp"),
                        l(locale, "扩展覆盖模式", "Expanded"),
                    )
                        .variant(if lg.coverage == LiquidGlassCoverage::Expanded {
                            BohrButtonVariant::Primary
                        } else {
                            BohrButtonVariant::Secondary
                        })
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_cov_exp {
                                cb(
                                    LiquidGlassSettings {
                                        coverage: LiquidGlassCoverage::Expanded,
                                        ..lg
                                    },
                                    w,
                                    a,
                                );
                            }
                        }),
                ),
        )
        .child(labeled_switch_row(
            format!("{id}-lg-nav"),
            l(locale, "导航选中胶囊", "Navigation Pill"),
            l(
                locale,
                "在当前选中项上显示玻璃折射",
                "Use refractive glass for the selected item",
            ),
            lg.navigation_enabled,
            false,
            move |checked, w, a| {
                if let Some(cb) = &on_nav {
                    cb(
                        LiquidGlassSettings {
                            navigation_enabled: checked,
                            ..lg
                        },
                        w,
                        a,
                    );
                }
            },
            pal,
        ))
        .child(labeled_switch_row(
            format!("{id}-lg-full-nav"),
            l(locale, "整块侧栏玻璃", "Full Sidebar Glass"),
            l(locale, "改用整块玻璃，避免与选中胶囊叠加", "Use one glass panel instead of a glass pill"),
            lg.full_navigation_enabled,
            false,
            move |checked, w, a| {
                if let Some(cb) = &on_full_nav {
                    cb(LiquidGlassSettings { full_navigation_enabled: checked, ..lg }, w, a);
                }
            },
            pal,
        ))
        .child(labeled_switch_row(
            format!("{id}-lg-titlebar"),
            l(locale, "标题栏玻璃", "Title Bar Glass"),
            l(locale, "为顶部窗口工具栏添加整条玻璃", "Apply glass to the full title bar"),
            lg.titlebar_enabled,
            false,
            move |checked, w, a| {
                if let Some(cb) = &on_titlebar {
                    cb(LiquidGlassSettings { titlebar_enabled: checked, ..lg }, w, a);
                }
            },
            pal,
        ))
        .child(labeled_switch_row(
            format!("{id}-lg-playbar"),
            l(locale, "底部播放栏液态玻璃", "Player Bar Liquid Glass"),
            l(
                locale,
                "悬浮播放栏启用双 Kawase 模糊与边缘高光",
                "Enable dual Kawase blur and rim highlight on floating player bar",
            ),
            lg.playbar_enabled,
            false,
            move |checked, w, a| {
                if let Some(cb) = &on_bar {
                    cb(
                        LiquidGlassSettings {
                            playbar_enabled: checked,
                            ..lg
                        },
                        w,
                        a,
                    );
                }
            },
            pal,
        ))
        .child(labeled_switch_row(
            format!("{id}-lg-settings-nav"),
            l(locale, "设置页选中胶囊", "Settings Pill Glass"),
            l(
                locale,
                "为当前设置分类添加玻璃折射",
                "Use glass for the selected settings category",
            ),
            lg.settings_navigation_enabled,
            false,
            move |checked, w, a| {
                if let Some(cb) = &on_snav {
                    cb(
                        LiquidGlassSettings {
                            settings_navigation_enabled: checked,
                            ..lg
                        },
                        w,
                        a,
                    );
                }
            },
            pal,
        ))
        .child(labeled_switch_row(
            format!("{id}-lg-adaptive"),
            l(locale, "背景亮度自适应材质", "Adaptive Background Tone"),
            l(
                locale,
                "实时采样底层壁纸亮度切换高光与暗调",
                "Sample underlying wallpaper luminance to adapt highlights and shadows",
            ),
            lg.adaptive_tone,
            false,
            move |checked, w, a| {
                if let Some(cb) = &on_adapt {
                    cb(
                        LiquidGlassSettings {
                            adaptive_tone: checked,
                            ..lg
                        },
                        w,
                        a,
                    );
                }
            },
            pal,
        ))
        .child(labeled_switch_row(
            format!("{id}-lg-pointer"),
            l(locale, "指针跟随高光折射", "Pointer Specular Refraction"),
            l(
                locale,
                "鼠标悬浮时计算曲面光泽偏移",
                "Compute curved specular reflection offset on hover",
            ),
            lg.follow_pointer,
            false,
            move |checked, w, a| {
                if let Some(cb) = &on_ptr {
                    cb(
                        LiquidGlassSettings {
                            follow_pointer: checked,
                            ..lg
                        },
                        w,
                        a,
                    );
                }
            },
            pal,
        ))
        .child(sliders);

    body
}

fn render_card_panel(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
    mut body: gpui::Div,
) -> gpui::Div {
    let card = model.card_appearance.clone();
    let is_dark = model.tone == ThemeTone::Dark;
    let theme = if is_dark {
        card.dark.clone()
    } else {
        card.light.clone()
    };

    let emit_theme = {
        let card = card.clone();
        move |next_theme: twilight_theme::CardAppearanceTheme| {
            let mut next = card.clone();
            if is_dark {
                next.dark = next_theme;
            } else {
                next.light = next_theme;
            }
            next
        }
    };

    let on_enable = actions.on_update_card_appearance.clone();
    let c_enable = card.clone();
    let on_blur = actions.on_update_card_appearance.clone();
    let t_blur = theme.clone();
    let e_blur = emit_theme.clone();
    let on_op = actions.on_update_card_appearance.clone();
    let t_op = theme.clone();
    let e_op = emit_theme.clone();
    let on_rad = actions.on_update_card_appearance.clone();
    let t_rad = theme.clone();
    let e_rad = emit_theme.clone();
    let on_bop = actions.on_update_card_appearance.clone();
    let t_bop = theme.clone();
    let e_bop = emit_theme.clone();
    let on_bw = actions.on_update_card_appearance.clone();
    let t_bw = theme.clone();
    let e_bw = emit_theme.clone();
    let on_bg = actions.on_update_card_appearance.clone();
    let t_bg = theme.clone();
    let e_bg = emit_theme.clone();
    let on_sat = actions.on_update_card_appearance.clone();
    let t_sat = theme.clone();
    let e_sat = emit_theme.clone();
    let on_bcol = actions.on_update_card_appearance.clone();
    let t_bcol = theme.clone();
    let e_bcol = emit_theme.clone();
    let on_hl = actions.on_update_card_appearance.clone();
    let t_hl = theme.clone();
    let e_hl = emit_theme.clone();

    let mut hover_row = div().flex().flex_wrap().gap(px(4.0));
    for (eff, id_key, en) in [
        (CardHoverEffect::None, "无", "None"),
        (CardHoverEffect::Lift, "上浮", "Lift"),
        (CardHoverEffect::Glow, "流光", "Glow"),
        (CardHoverEffect::Zoom, "放大", "Zoom"),
    ] {
        let on_eff = actions.on_update_card_appearance.clone();
        let mut t = theme.clone();
        t.hover_effect = eff;
        let next = emit_theme(t);
        hover_row = hover_row.child(
            BohrButton::new(format!("{id}-card-hover-{id_key}"), l(locale, id_key, en))
                .variant(if theme.hover_effect == eff {
                    BohrButtonVariant::Primary
                } else {
                    BohrButtonVariant::Ghost
                })
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &on_eff {
                        cb(next.clone(), w, a);
                    }
                }),
        );
    }

    let mut shadow_row = div().flex().flex_wrap().gap(px(4.0));
    for (sh, id_key, en) in [
        (CardShadowStrength::None, "无投影", "None"),
        (CardShadowStrength::Subtle, "轻柔", "Subtle"),
        (CardShadowStrength::Medium, "标准", "Medium"),
        (CardShadowStrength::Strong, "立体", "Strong"),
    ] {
        let on_sh = actions.on_update_card_appearance.clone();
        let mut t = theme.clone();
        t.shadow_strength = sh;
        let next = emit_theme(t);
        shadow_row = shadow_row.child(
            BohrButton::new(format!("{id}-card-shadow-{id_key}"), l(locale, id_key, en))
                .variant(if theme.shadow_strength == sh {
                    BohrButtonVariant::Primary
                } else {
                    BohrButtonVariant::Ghost
                })
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &on_sh {
                        cb(next.clone(), w, a);
                    }
                }),
        );
    }

    body = body
        .child(section_heading(
            l(locale, "内容卡片自定义", "Card Appearance"),
            "",
            pal,
        ))
        .child(labeled_switch_row(
            format!("{id}-card-enabled"),
            l(locale, "启用独立卡片外观", "Custom Card Appearance"),
            l(
                locale,
                "覆盖主题默认卡片背景、模糊、圆角与悬停效果",
                "Override theme card background, blur, corner radius, and hover effect",
            ),
            card.enabled,
            false,
            move |checked, w, a| {
                if let Some(cb) = &on_enable {
                    cb(
                        CardAppearanceSettings {
                            enabled: checked,
                            ..c_enable.clone()
                        },
                        w,
                        a,
                    );
                }
            },
            pal,
        ))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(pal.fg)
                        .child(l(locale, "卡片底色", "Card Background")),
                )
                .child(
                    BohrInput::new(format!("{id}-card-bg-hex"), theme.background_color.clone())
                        .commit_on_blur()
                        .on_submit(move |val, w, a| {
                            if let Some(cb) = &on_bg {
                                let mut t = t_bg.clone();
                                t.background_color = val.trim().to_string();
                                cb(e_bg(t), w, a);
                            }
                        })
                        .w(px(120.0)),
                ),
        )
        .child(labeled_slider_row(
            format!("{id}-card-bg-op"),
            l(locale, "背景不透明度", "Background Opacity"),
            "%",
            theme.background_opacity,
            0.0,
            100.0,
            1.0,
            false,
            move |v, w, a| {
                if let Some(cb) = &on_op {
                    let mut t = t_op.clone();
                    t.background_opacity = v;
                    cb(e_op(t), w, a);
                }
            },
            pal,
        ))
        .child(labeled_slider_row(
            format!("{id}-card-blur"),
            l(locale, "毛玻璃模糊", "Backdrop Blur"),
            "px",
            theme.blur_radius,
            0.0,
            40.0,
            1.0,
            false,
            move |v, w, a| {
                if let Some(cb) = &on_blur {
                    let mut t = t_blur.clone();
                    t.blur_radius = v;
                    cb(e_blur(t), w, a);
                }
            },
            pal,
        ))
        .child(labeled_slider_row(
            format!("{id}-card-sat"),
            l(locale, "毛玻璃饱和度", "Backdrop Saturation"),
            "%",
            theme.blur_saturation,
            80.0,
            180.0,
            1.0,
            false,
            move |v, w, a| {
                if let Some(cb) = &on_sat {
                    let mut t = t_sat.clone();
                    t.blur_saturation = v;
                    cb(e_sat(t), w, a);
                }
            },
            pal,
        ))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(pal.fg)
                        .child(l(locale, "边框颜色", "Border Color")),
                )
                .child(
                    BohrInput::new(format!("{id}-card-bcol-hex"), theme.border_color.clone())
                        .commit_on_blur()
                        .on_submit(move |val, w, a| {
                            if let Some(cb) = &on_bcol {
                                let mut t = t_bcol.clone();
                                t.border_color = val.trim().to_string();
                                cb(e_bcol(t), w, a);
                            }
                        })
                        .w(px(120.0)),
                ),
        )
        .child(labeled_slider_row(
            format!("{id}-card-rad"),
            l(locale, "圆角半径", "Corner Radius"),
            "px",
            theme.border_radius,
            0.0,
            24.0,
            1.0,
            false,
            move |v, w, a| {
                if let Some(cb) = &on_rad {
                    let mut t = t_rad.clone();
                    t.border_radius = v;
                    cb(e_rad(t), w, a);
                }
            },
            pal,
        ))
        .child(labeled_slider_row(
            format!("{id}-card-bw"),
            l(locale, "边框宽度", "Border Width"),
            "px",
            theme.border_width,
            0.0,
            3.0,
            0.5,
            false,
            move |v, w, a| {
                if let Some(cb) = &on_bw {
                    let mut t = t_bw.clone();
                    t.border_width = v;
                    cb(e_bw(t), w, a);
                }
            },
            pal,
        ))
        .child(labeled_slider_row(
            format!("{id}-card-bop"),
            l(locale, "边框不透明度", "Border Opacity"),
            "%",
            theme.border_opacity,
            0.0,
            100.0,
            1.0,
            false,
            move |v, w, a| {
                if let Some(cb) = &on_bop {
                    let mut t = t_bop.clone();
                    t.border_opacity = v;
                    cb(e_bop(t), w, a);
                }
            },
            pal,
        ))
        .child(labeled_switch_row(
            format!("{id}-card-glass-hl"),
            l(locale, "高光玻璃描边", "Glass Rim Highlight"),
            l(
                locale,
                "为卡片顶部边缘叠加微妙液态高光线",
                "Add a subtle liquid specular highlight along the top card edge",
            ),
            theme.glass_highlight,
            false,
            move |checked, w, a| {
                if let Some(cb) = &on_hl {
                    let mut t = t_hl.clone();
                    t.glass_highlight = checked;
                    cb(e_hl(t), w, a);
                }
            },
            pal,
        ))
        .child(
            div()
                .text_size(px(11.0))
                .text_color(pal.fg_muted)
                .child(l(locale, "悬停交互", "Hover Effect")),
        )
        .child(hover_row)
        .child(
            div()
                .text_size(px(11.0))
                .text_color(pal.fg_muted)
                .child(l(locale, "投影层次", "Shadow Strength")),
        )
        .child(shadow_row);

    body
}

pub(super) fn render_layer_scope_panel(
    id: &ElementId,
    scope: AppearanceLayerScope,
    tone: AppearanceLayerTone,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
    mut body: gpui::Div,
) -> gpui::Div {
    let cur = scope_layers(&model.layers, scope, tone);
    let emit_layers = |next_layers: AppearanceControlLayers| {
        let cb = actions.on_update_layer_scope.clone();
        move |w: &mut Window, a: &mut App| {
            if let Some(cb) = &cb {
                cb(scope, tone, next_layers.clone(), w, a);
            }
        }
    };

    let mut mode_row = div().flex().flex_wrap().gap(px(4.0));
    for (m, id_key, label) in [
        (ComponentMaterialMode::Theme, "跟随主题", l(locale, "跟随主题", "Follow Theme")),
        (ComponentMaterialMode::Solid, "实色", l(locale, "实色", "Solid")),
        (ComponentMaterialMode::Frosted, "磨砂", l(locale, "磨砂", "Frosted")),
        (ComponentMaterialMode::LiquidGlass, "液态玻璃", l(locale, "液态玻璃 · Beta", "Liquid Glass · Beta")),
    ] {
        let on_mode = actions.on_update_material_mode.clone();
        mode_row = mode_row.child(
            BohrButton::new(format!("{id}-layer-mat-{scope:?}-{id_key}"), label)
                .variant(if cur.material.mode == m {
                    BohrButtonVariant::Primary
                } else {
                    BohrButtonVariant::Ghost
                })
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &on_mode {
                        cb(scope, m, w, a);
                    }
                }),
        );
    }

    let on_body_en = actions.on_update_layer_scope.clone();
    let cur_body_en = cur.clone();
    let on_body_hex = actions.on_update_layer_scope.clone();
    let cur_body_hex = cur.clone();
    let on_body_op = actions.on_update_layer_scope.clone();
    let cur_body_op = cur.clone();

    let on_eff_en = actions.on_update_layer_scope.clone();
    let cur_eff_en = cur.clone();
    let on_eff_blur = actions.on_update_layer_scope.clone();
    let cur_eff_blur = cur.clone();
    let on_eff_spread = actions.on_update_layer_scope.clone();
    let cur_eff_spread = cur.clone();
    let on_eff_op = actions.on_update_layer_scope.clone();
    let cur_eff_op = cur.clone();

    let on_skin_en = actions.on_update_layer_scope.clone();
    let cur_skin_en = cur.clone();
    let on_skin_pick = actions.on_pick_layer_skin.clone();
    let on_skin_op = actions.on_update_layer_scope.clone();
    let cur_skin_op = cur.clone();
    let on_skin_scale = actions.on_update_layer_scope.clone();
    let cur_skin_scale = cur.clone();
    let on_skin_x = actions.on_update_layer_scope.clone();
    let cur_skin_x = cur.clone();
    let on_skin_y = actions.on_update_layer_scope.clone();
    let cur_skin_y = cur.clone();
    let on_skin_top = actions.on_update_layer_scope.clone();
    let cur_skin_top = cur.clone();
    let on_skin_right = actions.on_update_layer_scope.clone();
    let cur_skin_right = cur.clone();
    let on_skin_bottom = actions.on_update_layer_scope.clone();
    let cur_skin_bottom = cur.clone();
    let on_skin_left = actions.on_update_layer_scope.clone();
    let cur_skin_left = cur.clone();
    let on_inner_rad = actions.on_set_inner_radius.clone();
    let allow_skin = scope != AppearanceLayerScope::Controls;

    let mut motion_row = div().flex().gap(px(4.0));
    for (mot, id_key, en) in [
        (AppearanceEffectMotion::None, "静止", "Static"),
        (AppearanceEffectMotion::Breathe, "呼吸", "Breathe"),
        (AppearanceEffectMotion::Drift, "漂移", "Drift"),
    ] {
        let mut next = cur.clone();
        next.effect.motion = mot;
        let run = emit_layers(next);
        motion_row = motion_row.child(
            BohrButton::new(format!("{id}-eff-mot-{id_key}"), l(locale, id_key, en))
                .variant(if cur.effect.motion == mot {
                    BohrButtonVariant::Primary
                } else {
                    BohrButtonVariant::Ghost
                })
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| run(w, a)),
        );
    }

    let mut fit_row = div().flex().gap(px(4.0));
    for (fit, id_key, en) in [
        (SkinFitMode::Fill, "拉伸", "Stretch"),
        (SkinFitMode::Contain, "包含", "Contain"),
        (SkinFitMode::Cover, "裁切填充", "Cover"),
    ] {
        let mut next = cur.clone();
        next.skin.fit = fit;
        let run = emit_layers(next);
        fit_row = fit_row.child(
            BohrButton::new(format!("{id}-skin-fit-{id_key}"), l(locale, id_key, en))
                .variant(if cur.skin.fit == fit {
                    BohrButtonVariant::Primary
                } else {
                    BohrButtonVariant::Ghost
                })
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| run(w, a)),
        );
    }

    let mut place_row = div().flex().gap(px(4.0));
    for (pl, id_key, en) in [
        (LayerPlacement::Inside, "内部裁切", "Clip Inside"),
        (LayerPlacement::Outside, "外延环绕", "Wrap Outside"),
    ] {
        let mut next = cur.clone();
        next.skin.placement = pl;
        let run = emit_layers(next);
        place_row = place_row.child(
            BohrButton::new(format!("{id}-skin-place-{id_key}"), l(locale, id_key, en))
                .variant(if cur.skin.placement == pl {
                    BohrButtonVariant::Primary
                } else {
                    BohrButtonVariant::Ghost
                })
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| run(w, a)),
        );
    }

    body = body
        .child(section_heading(
            format!(
                "{} ({} · {})",
                l(locale, "部件外观层", "Part Appearance Layer"),
                scope.as_str(),
                tone.as_str()
            ),
            "",
            pal,
        ))
        .child(mode_row)
        .when(scope == AppearanceLayerScope::InnerPanel, |d| {
            d.child(labeled_slider_row(
                format!("{id}-inner-radius"),
                l(locale, "内框圆角半径", "Inner Panel Corner Radius"),
                "px",
                model.layers.inner_radius,
                0.0,
                48.0,
                1.0,
                false,
                move |v, w, a| {
                    if let Some(cb) = &on_inner_rad {
                        cb(v, w, a);
                    }
                },
                pal,
            ))
        })
        .child(labeled_switch_row(
            format!("{id}-body-en"),
            l(locale, "启用底色涂装 (Body)", "Enable Base Fill (Body)"),
            l(
                locale,
                "叠加自定义前景/背景底色与透明度",
                "Overlay custom fill color and opacity",
            ),
            cur.body.enabled,
            false,
            move |checked, w, a| {
                if let Some(cb) = &on_body_en {
                    let mut n = cur_body_en.clone();
                    n.body.enabled = checked;
                    cb(scope, tone, n, w, a);
                }
            },
            pal,
        ))
        .when(cur.body.enabled, |d| {
            d.child(
                BohrInput::new(format!("{id}-body-hex"), cur.body.color.clone())
                    .commit_on_blur()
                    .on_submit(move |val, w, a| {
                        if let Some(cb) = &on_body_hex {
                            let mut n = cur_body_hex.clone();
                            n.body.color = val.trim().to_string();
                            cb(scope, tone, n, w, a);
                        }
                    }),
            )
            .child(labeled_slider_row(
                format!("{id}-body-op"),
                l(locale, "底色不透明度", "Fill Opacity"),
                "%",
                cur.body.opacity,
                0.0,
                100.0,
                1.0,
                false,
                move |v, w, a| {
                    if let Some(cb) = &on_body_op {
                        let mut n = cur_body_op.clone();
                        n.body.opacity = v;
                        cb(scope, tone, n, w, a);
                    }
                },
                pal,
            ))
        })
        .child(labeled_switch_row(
            format!("{id}-eff-en"),
            l(locale, "启用光晕特效 (Effect)", "Enable Glow Effect"),
            l(
                locale,
                "边缘弥散光晕、模糊扩散与呼吸动效",
                "Edge diffuse glow, blur spread, and breathing motion",
            ),
            cur.effect.enabled,
            false,
            move |checked, w, a| {
                if let Some(cb) = &on_eff_en {
                    let mut n = cur_eff_en.clone();
                    n.effect.enabled = checked;
                    cb(scope, tone, n, w, a);
                }
            },
            pal,
        ))
        .when(cur.effect.enabled, |d| {
            d.child(labeled_slider_row(
                format!("{id}-eff-op"),
                l(locale, "光晕强度", "Glow Intensity"),
                "%",
                cur.effect.opacity,
                0.0,
                100.0,
                1.0,
                false,
                move |v, w, a| {
                    if let Some(cb) = &on_eff_op {
                        let mut n = cur_eff_op.clone();
                        n.effect.opacity = v;
                        cb(scope, tone, n, w, a);
                    }
                },
                pal,
            ))
            .child(labeled_slider_row(
                format!("{id}-eff-blur"),
                l(locale, "光晕模糊", "Glow Blur"),
                "px",
                cur.effect.blur,
                0.0,
                64.0,
                1.0,
                false,
                move |v, w, a| {
                    if let Some(cb) = &on_eff_blur {
                        let mut n = cur_eff_blur.clone();
                        n.effect.blur = v;
                        cb(scope, tone, n, w, a);
                    }
                },
                pal,
            ))
            .child(labeled_slider_row(
                format!("{id}-eff-spread"),
                l(locale, "扩散范围", "Glow Spread"),
                "px",
                cur.effect.spread,
                0.0,
                48.0,
                1.0,
                false,
                move |v, w, a| {
                    if let Some(cb) = &on_eff_spread {
                        let mut n = cur_eff_spread.clone();
                        n.effect.spread = v;
                        cb(scope, tone, n, w, a);
                    }
                },
                pal,
            ))
            .child(motion_row)
        })
        .when(allow_skin, |d| {
            d.child(labeled_switch_row(
                format!("{id}-skin-en"),
                l(locale, "启用部件皮肤贴图 (Skin)", "Enable Part Skin (Skin)"),
                l(
                    locale,
                    "支持透明 PNG 与 9-Slice 四边九宫格边距",
                    "Supports transparent PNG and 9-slice insets",
                ),
                cur.skin.enabled,
                false,
                move |checked, w, a| {
                    if let Some(cb) = &on_skin_en {
                        let mut n = cur_skin_en.clone();
                        n.skin.enabled = checked;
                        cb(scope, tone, n, w, a);
                    }
                },
                pal,
            ))
            .when(cur.skin.enabled, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(11.0))
                                .text_color(pal.fg_muted)
                                .truncate()
                                .child(if cur.skin.image.is_empty() {
                                    l(locale, "未选择皮肤图片", "No skin image selected")
                                        .to_string()
                                } else {
                                    cur.skin.image.clone()
                                }),
                        )
                        .child(
                            BohrButton::new(
                                format!("{id}-skin-pick"),
                                l(locale, "选择皮肤 PNG", "Choose Skin PNG"),
                            )
                                .variant(BohrButtonVariant::Secondary)
                                .size(BohrButtonSize::Sm)
                                .on_click(move |_, w, a| {
                                    if let Some(cb) = &on_skin_pick {
                                        cb(scope, tone, w, a);
                                    }
                                }),
                        ),
                )
                .child(fit_row)
                .child(place_row)
                .child(labeled_slider_row(
                    format!("{id}-skin-op"),
                    l(locale, "皮肤透明度", "Skin Opacity"),
                    "%",
                    cur.skin.opacity,
                    0.0,
                    100.0,
                    1.0,
                    false,
                    move |v, w, a| {
                        if let Some(cb) = &on_skin_op {
                            let mut n = cur_skin_op.clone();
                            n.skin.opacity = v;
                            cb(scope, tone, n, w, a);
                        }
                    },
                    pal,
                ))
                .child(labeled_slider_row(
                    format!("{id}-skin-scale"),
                    l(locale, "皮肤缩放", "Skin Scale"),
                    "%",
                    cur.skin.scale,
                    20.0,
                    300.0,
                    1.0,
                    false,
                    move |v, w, a| {
                        if let Some(cb) = &on_skin_scale {
                            let mut n = cur_skin_scale.clone();
                            n.skin.scale = v;
                            cb(scope, tone, n, w, a);
                        }
                    },
                    pal,
                ))
                .child(labeled_slider_row(
                    format!("{id}-skin-x"),
                    l(locale, "皮肤水平偏移", "Skin Horizontal Offset"),
                    "%",
                    cur.skin.x,
                    -100.0,
                    100.0,
                    1.0,
                    false,
                    move |v, w, a| {
                        if let Some(cb) = &on_skin_x {
                            let mut n = cur_skin_x.clone();
                            n.skin.x = v;
                            cb(scope, tone, n, w, a);
                        }
                    },
                    pal,
                ))
                .child(labeled_slider_row(
                    format!("{id}-skin-y"),
                    l(locale, "皮肤垂直偏移", "Skin Vertical Offset"),
                    "%",
                    cur.skin.y,
                    -100.0,
                    100.0,
                    1.0,
                    false,
                    move |v, w, a| {
                        if let Some(cb) = &on_skin_y {
                            let mut n = cur_skin_y.clone();
                            n.skin.y = v;
                            cb(scope, tone, n, w, a);
                        }
                    },
                    pal,
                ))
                .child(labeled_slider_row(
                    format!("{id}-skin-top"),
                    l(locale, "九宫格 上边 (Top)", "9-Slice Top"),
                    "%",
                    cur.skin.frame.top,
                    0.0,
                    45.0,
                    1.0,
                    false,
                    move |v, w, a| {
                        if let Some(cb) = &on_skin_top {
                            let mut n = cur_skin_top.clone();
                            n.skin.frame.top = v;
                            cb(scope, tone, n, w, a);
                        }
                    },
                    pal,
                ))
                .child(labeled_slider_row(
                    format!("{id}-skin-right"),
                    l(locale, "九宫格 右边 (Right)", "9-Slice Right"),
                    "%",
                    cur.skin.frame.right,
                    0.0,
                    45.0,
                    1.0,
                    false,
                    move |v, w, a| {
                        if let Some(cb) = &on_skin_right {
                            let mut n = cur_skin_right.clone();
                            n.skin.frame.right = v;
                            cb(scope, tone, n, w, a);
                        }
                    },
                    pal,
                ))
                .child(labeled_slider_row(
                    format!("{id}-skin-bottom"),
                    l(locale, "九宫格 下边 (Bottom)", "9-Slice Bottom"),
                    "%",
                    cur.skin.frame.bottom,
                    0.0,
                    45.0,
                    1.0,
                    false,
                    move |v, w, a| {
                        if let Some(cb) = &on_skin_bottom {
                            let mut n = cur_skin_bottom.clone();
                            n.skin.frame.bottom = v;
                            cb(scope, tone, n, w, a);
                        }
                    },
                    pal,
                ))
                .child(labeled_slider_row(
                    format!("{id}-skin-left"),
                    l(locale, "九宫格 左边 (Left)", "9-Slice Left"),
                    "%",
                    cur.skin.frame.left,
                    0.0,
                    45.0,
                    1.0,
                    false,
                    move |v, w, a| {
                        if let Some(cb) = &on_skin_left {
                            let mut n = cur_skin_left.clone();
                            n.skin.frame.left = v;
                            cb(scope, tone, n, w, a);
                        }
                    },
                    pal,
                ))
            })
        });

    body
}

fn render_global_font_panel(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
    mut body: gpui::Div,
) -> gpui::Div {
    let presets = [
        ("system", "系统默认", "System Default"),
        ("inter", "Inter", "Inter"),
        ("lxgw", "霞鹜文楷", "LXGW WenKai"),
        ("sarasa", "更纱黑体", "Sarasa Gothic"),
        ("comic", "Comic Sans", "Comic Sans"),
    ];
    let mut font_row = div().flex().flex_wrap().gap(px(6.0));
    for (key, zh, en) in presets {
        let active = model.font_family == key;
        let cb = actions.on_set_font_settings.clone();
        let rend = model.font_rendering;
        let dens = model.ui_density.clone();
        font_row = font_row.child(
            BohrButton::new(format!("{id}-font-preset-{key}"), l(locale, zh, en))
                .variant(if active {
                    BohrButtonVariant::Primary
                } else {
                    BohrButtonVariant::Secondary
                })
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &cb {
                        cb(key.to_string(), rend, dens.clone(), w, a);
                    }
                }),
        );
    }

    let mut rend_row = div().flex().gap(px(6.0));
    for (r, id_key, en) in [
        (AppFontRendering::Auto, "自动", "Auto"),
        (AppFontRendering::Crisp, "锐利清晰", "Crisp"),
        (AppFontRendering::Smooth, "柔和抗锯齿", "Smooth"),
    ] {
        let active = model.font_rendering == r;
        let cb = actions.on_set_font_settings.clone();
        let fam = model.font_family.clone();
        let dens = model.ui_density.clone();
        rend_row = rend_row.child(
            BohrButton::new(format!("{id}-font-rend-{id_key}"), l(locale, id_key, en))
                .variant(if active {
                    BohrButtonVariant::Primary
                } else {
                    BohrButtonVariant::Ghost
                })
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &cb {
                        cb(fam.clone(), r, dens.clone(), w, a);
                    }
                }),
        );
    }

    let mut dens_row = div().flex().gap(px(6.0));
    for (d_key, zh, en) in [
        ("compact", "紧凑", "Compact"),
        ("standard", "标准", "Standard"),
        ("comfortable", "宽松", "Comfortable"),
    ] {
        let active = model.ui_density == d_key;
        let cb = actions.on_set_font_settings.clone();
        let fam = model.font_family.clone();
        let rend = model.font_rendering;
        dens_row = dens_row.child(
            BohrButton::new(format!("{id}-ui-dens-{d_key}"), l(locale, zh, en))
                .variant(if active {
                    BohrButtonVariant::Primary
                } else {
                    BohrButtonVariant::Ghost
                })
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &cb {
                        cb(fam.clone(), rend, d_key.to_string(), w, a);
                    }
                }),
        );
    }

    let custom_name = model
        .font_family
        .strip_prefix("local:")
        .unwrap_or("")
        .to_string();
    let cb_local = actions.on_set_font_settings.clone();
    let rend_local = model.font_rendering;
    let dens_local = model.ui_density.clone();

    body = body
        .child(section_heading(
            l(locale, "全局界面字体", "Global UI Font"),
            "",
            pal,
        ))
        .child(font_row)
        .child(
            BohrInput::new(format!("{id}-font-local-input"), custom_name)
                .placeholder(l(
                    locale,
                    "输入本机已安装字体名称 (如 Segoe UI)",
                    "Enter installed local font family (e.g. Segoe UI)",
                ))
                .commit_on_blur()
                .on_submit(move |val, w, a| {
                    if let Some(cb) = &cb_local {
                        let trimmed = val.trim();
                        let fam = if trimmed.is_empty() {
                            "system".to_string()
                        } else {
                            normalize_app_font_family(Some(&format!("local:{trimmed}")))
                        };
                        cb(fam, rend_local, dens_local.clone(), w, a);
                    }
                }),
        )
        .child(section_heading(
            l(locale, "文字渲染与抗锯齿", "Font Rendering & Antialiasing"),
            "",
            pal,
        ))
        .child(rend_row)
        .child(section_heading(
            l(locale, "界面密度", "UI Density"),
            "",
            pal,
        ))
        .child(dens_row);

    body
}

fn render_player_page_panel(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
    mut body: gpui::Div,
) -> gpui::Div {
    let mut bg_row = div().flex().gap(px(6.0));
    for (mode_key, zh, en) in [
        ("fluid", "流体流光", "Fluid Glow"),
        ("blur", "封面模糊", "Cover Blur"),
        ("solid", "纯色背景", "Solid Color"),
    ] {
        let active = model.now_playing_background == mode_key;
        let cb = actions.on_set_now_playing_fx.clone();
        let spd = model.now_playing_fluid_speed;
        let react = model.now_playing_audio_reactive;
        bg_row = bg_row.child(
            BohrButton::new(format!("{id}-pp-bg-{mode_key}"), l(locale, zh, en))
                .variant(if active {
                    BohrButtonVariant::Primary
                } else {
                    BohrButtonVariant::Secondary
                })
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &cb {
                        cb(mode_key.to_string(), spd, react, w, a);
                    }
                }),
        );
    }

    let cb_spd = actions.on_set_now_playing_fx.clone();
    let mode_spd = model.now_playing_background.clone();
    let react_spd = model.now_playing_audio_reactive;
    let cb_react = actions.on_set_now_playing_fx.clone();
    let mode_react = model.now_playing_background.clone();
    let spd_react = model.now_playing_fluid_speed;
    let on_go_player = actions.on_select_domain.clone();
    let on_go_studio = actions.on_select_tab.clone();

    body = body
        .child(section_heading(
            l(locale, "正在播放页舞台视觉", "Now Playing Stage Visuals"),
            "",
            pal,
        ))
        .child(bg_row)
        .child(labeled_slider_row(
            format!("{id}-pp-fluid-speed"),
            l(locale, "流体流动速度", "Fluid Flow Speed"),
            "x",
            model.now_playing_fluid_speed,
            0.25,
            2.5,
            0.05,
            model.now_playing_background != "fluid",
            move |v, w, a| {
                if let Some(cb) = &cb_spd {
                    cb(mode_spd.clone(), v, react_spd, w, a);
                }
            },
            pal,
        ))
        .child(labeled_switch_row(
            format!("{id}-pp-audio-react"),
            l(locale, "低频音频律动", "Low-Frequency Audio Reactive"),
            l(
                locale,
                "流光随低频节拍产生能量脉冲",
                "Pulse ambient glow energy with low-frequency beats",
            ),
            model.now_playing_audio_reactive,
            false,
            move |checked, w, a| {
                if let Some(cb) = &cb_react {
                    cb(mode_react.clone(), spd_react, checked, w, a);
                }
            },
            pal,
        ))
        .child(
            BohrButton::new(
                format!("{id}-pp-goto-studio"),
                l(
                    locale,
                    "打开播放页排版与 13 项开关",
                    "Open Player Layout & 13 Toggles",
                ),
            )
                .variant(BohrButtonVariant::Secondary)
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &on_go_player {
                        cb(ThemeStudioDomain::Player, w, a);
                    }
                    if let Some(cb) = &on_go_studio {
                        cb(AppearanceWorkspaceTab::Studio, w, a);
                    }
                }),
        );

    body
}
