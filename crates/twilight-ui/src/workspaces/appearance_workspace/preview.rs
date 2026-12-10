//! Interactive 2D & 3D AppearanceWindowPreview stage and AppearanceViewAngleControl.

use super::super::WorkspacePalette;
use super::model::{
    APPEARANCE_CAMERA_PITCH_MAX, APPEARANCE_CAMERA_PITCH_MIN, APPEARANCE_CAMERA_YAW_MAX,
    APPEARANCE_CAMERA_YAW_MIN, APPEARANCE_CAMERA_ZOOM_MAX, APPEARANCE_CAMERA_ZOOM_MIN,
    AppearanceCameraPose, AppearancePartId, AppearanceWorkspaceActions, AppearanceWorkspaceModel,
    AppearanceWorkspaceTab, ThemePreviewSurface, project_appearance_layers_2d, scope_layers,
};
use crate::audit;
use crate::controls::{BohrButton, BohrButtonSize, BohrButtonVariant, BohrSlider};
use crate::cover_art::{HeroDeckVariant, hero_deck_image_source};
use crate::hsla_from_rgb_u8;
use crate::icons::{ThemeIcon, ui_svg_icon, ui_svgs};
use crate::locale::{ActiveLocaleState, UiLocale, l};
use crate::theme_cx::{ActiveThemeState, parse_css_color};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, ElementId, FontWeight, Hsla, InteractiveElement as _, IntoElement, MouseButton,
    MouseMoveEvent, ObjectFit, ParentElement, SharedString, Styled, StyledImage as _, Window,
    canvas, div, img, linear_color_stop, linear_gradient, px, rgb, rgba,
};
use parking_lot::Mutex;
use std::rc::Rc;
use std::sync::Arc;
use twilight_theme::{
    AppBackgroundKind, AppearanceLayerScope, AppearanceLayerTone, ComponentMaterialMode,
    ThemeIconSlot, ThemeTone, WorkshopLayerKind, WorkshopSurface, resolve_app_font_stack,
};

#[derive(Default)]
struct OrbitDragState {
    active: bool,
    last_x: f32,
    last_y: f32,
}

#[derive(Clone, Default)]
struct SharedOrbitState(Arc<Mutex<OrbitDragState>>);

pub(crate) fn render_preview_stage(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    bar_preview: Option<&Rc<dyn Fn() -> gpui::AnyElement>>,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Div {
    let locale = ActiveLocaleState::current(cx);
    let dark = model.tone == ThemeTone::Dark;
    let is_studio = model.active_tab != AppearanceWorkspaceTab::Adjust;
    let projections = project_appearance_layers_2d(model.camera, model.active_part);
    let layer_tone = if dark {
        AppearanceLayerTone::Dark
    } else {
        AppearanceLayerTone::Light
    };

    let bg_resolved = twilight_theme::resolve_background_appearance(
        &model.draft.app_background,
        match model.active_part {
            AppearancePartId::PlayerPage => Some(twilight_theme::AppBackgroundPage::Player),
            _ => None,
        },
        layer_tone,
    );
    let bg_color_hex = if dark {
        bg_resolved.background.dark.as_str()
    } else {
        bg_resolved.background.light.as_str()
    };
    let custom_bg_col = parse_css_color(bg_color_hex).unwrap_or(pal.bg);
    let outer_bg = if bg_resolved.custom_background {
        custom_bg_col
    } else if dark {
        hsla_from_rgb_u8(20, 23, 29, 1.0)
    } else {
        hsla_from_rgb_u8(236, 240, 246, 1.0)
    };
    let inner_bg = if dark {
        hsla_from_rgb_u8(27, 30, 38, 0.94)
    } else {
        hsla_from_rgb_u8(255, 255, 255, 0.96)
    };
    let card_bg = if model.card_appearance.enabled {
        let ct = if dark {
            &model.card_appearance.dark
        } else {
            &model.card_appearance.light
        };
        parse_css_color(&ct.background_color)
            .map(|c| c.opacity((ct.background_opacity / 100.0).clamp(0.1, 1.0) as f32))
            .unwrap_or(pal.card_bg)
    } else if dark {
        hsla_from_rgb_u8(36, 40, 49, 0.90)
    } else {
        hsla_from_rgb_u8(245, 247, 251, 0.96)
    };
    let card_radius = if model.card_appearance.enabled {
        let ct = if dark {
            &model.card_appearance.dark
        } else {
            &model.card_appearance.light
        };
        px(ct.border_radius as f32)
    } else {
        px(12.0)
    };
    let preview_font = resolve_app_font_stack(Some(&model.font_family))
        .and_then(|s| crate::theme_cx::parse_css_font_stack(&s).into_iter().next())
        .or_else(|| ActiveThemeState::try_global(cx).map(|t| t.palette.font_family.clone()))
        .unwrap_or_else(|| SharedString::from("Inter"));

    let primary = model
        .studio_dark_overrides
        .get("color.primary.500")
        .filter(|_| dark)
        .or_else(|| {
            model
                .studio_light_overrides
                .get("color.primary.500")
                .filter(|_| !dark)
        })
        .and_then(|v| parse_css_color(v))
        .unwrap_or(pal.primary);
    let ink = if dark {
        rgb(0xf8fafc)
    } else {
        rgb(0x0f172a)
    };
    let muted = if dark {
        rgb(0x94a3b8)
    } else {
        rgb(0x64748b)
    };

    let nav_material = scope_layers(&model.layers, AppearanceLayerScope::Navigation, layer_tone)
        .material
        .mode;
    let bar_material = scope_layers(&model.layers, AppearanceLayerScope::PlayerBar, layer_tone)
        .material
        .mode;
    let title_material = scope_layers(&model.layers, AppearanceLayerScope::Material, layer_tone)
        .material
        .mode;

    let find_proj = |layer_id: &str| projections.iter().find(|p| p.layer_id == layer_id);
    let layer_offset = |layer_id: &str| -> (f32, f32, f32) {
        find_proj(layer_id)
            .map(|p| (p.offset_x, p.offset_y, p.opacity))
            .unwrap_or((0.0, 0.0, 1.0))
    };

    let zoom = (model.camera.zoom.clamp(0.35, 2.2) as f32)
        * if model.active_tab == AppearanceWorkspaceTab::Workshop {
            model.preview_zoom.clamp(0.45, 1.25)
        } else {
            1.0
        };
    let is_3d = model.camera.exploded_3d
        || model.camera.yaw_deg.abs() > 0.5
        || model.camera.pitch_deg.abs() > 0.5;
    let stage_w = if is_3d {
        if model.full_window_preview {
            720.0
        } else {
            590.0
        }
    } else if model.full_window_preview {
        880.0
    } else {
        680.0
    } * zoom.clamp(0.45, 1.12);
    let stage_h = if is_3d {
        if model.full_window_preview {
            390.0
        } else {
            352.0
        }
    } else if model.full_window_preview {
        470.0
    } else {
        392.0
    } * zoom.clamp(0.45, 1.12);

    let orbit_state: Arc<Mutex<OrbitDragState>> = window
        .use_keyed_state(
            ElementId::Name(SharedString::from(format!("{id}-orbit-drag"))),
            cx,
            |_, _| SharedOrbitState::default(),
        )
        .read(cx)
        .0
        .clone();

    let part_selector = |part: AppearancePartId| {
        let cb = actions.on_select_part.clone();
        move |_: &gpui::MouseDownEvent, w: &mut Window, a: &mut App| {
            if let Some(cb) = &cb {
                cb(part, w, a);
            }
            a.stop_propagation();
        }
    };

    let is_focused = |part: AppearancePartId| model.active_part == part;
    let focus_border = |part: AppearancePartId| {
        if is_focused(part) {
            primary
        } else if dark {
            hsla_from_rgb_u8(255, 255, 255, 0.12)
        } else {
            hsla_from_rgb_u8(15, 23, 42, 0.10)
        }
    };

    let (outer_dx, outer_dy, outer_op) = layer_offset("outer");
    let (bg_dx, bg_dy, bg_op) = layer_offset("background");
    let (nav_dx, nav_dy, nav_op) = layer_offset("navigation");
    let (content_dx, content_dy, content_op) = layer_offset("content");
    let (bar_dx, bar_dy, bar_op) = layer_offset("player");
    let (title_dx, title_dy, title_op) = layer_offset("title");

    // Workshop surface layers visualization
    let workshop_layers: Vec<_> = if model.active_tab == AppearanceWorkspaceTab::Workshop {
        model
            .workshop
            .project
            .layers
            .as_ref()
            .and_then(|m| {
                m.for_tone(model.tone)
                    .get(&model.workshop.active_surface)
                    .or_else(|| m.for_tone(model.tone).get(&WorkshopSurface::App))
            })
            .cloned()
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    // Main content surface body (Dashboard / Player / Equalizer)
    let surface_body = match model.preview_surface {
        ThemePreviewSurface::Dashboard => {
            let mut decks = div().flex().flex_row().gap(px(10.0));
            for (idx, (variant, title, sub)) in [
                (
                    HeroDeckVariant::TrackCover {
                        accent_rgb: 0x3b82f6,
                        dark,
                    },
                    l(locale, "我的收藏", "Favorites"),
                    l(locale, "124 首本地曲目", "124 local tracks"),
                ),
                (
                    HeroDeckVariant::EmptyOnlineSleeve { dark },
                    l(locale, "最近播放", "Recently Played"),
                    l(locale, "深夜回响 · FLAC", "Late Night Echo · FLAC"),
                ),
                (
                    HeroDeckVariant::WorkshopDarkSleeve { dark },
                    l(locale, "私人漫游", "Personal Mix"),
                    l(locale, "高解析度精选", "Hi-Res Picks"),
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let cb = actions.on_select_part.clone();
                decks = decks.child(
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "{id}-preview-card-{idx}"
                        ))))
                        .flex_1()
                        .min_w_0()
                        .p(px(8.0))
                        .rounded(card_radius)
                        .bg(card_bg)
                        .border_1()
                        .border_color(focus_border(AppearancePartId::Card))
                        .overflow_hidden()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                            if let Some(cb) = &cb {
                                cb(AppearancePartId::Card, w, a);
                            }
                            a.stop_propagation();
                        })
                        .child(
                            div()
                                .w_full()
                                .h(if is_3d { px(38.0) } else { px(46.0) })
                                .rounded(px(8.0))
                                .overflow_hidden()
                                .flex_shrink_0()
                                .child(
                                    img(hero_deck_image_source(variant))
                                        .size_full()
                                        .object_fit(ObjectFit::Cover),
                                ),
                        )
                        .child(
                            div()
                                .mt(px(5.0))
                                .text_size(px(11.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .truncate()
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(10.0))
                                .text_color(muted)
                                .truncate()
                                .child(sub),
                        ),
                );
            }

            let cb_ctrl = actions.on_select_part.clone();
            let cb_font = actions.on_select_part.clone();
            let cb_theme = actions.on_select_part.clone();

            div()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "{id}-preview-font-target"
                                ))))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                    if let Some(cb) = &cb_font {
                                        cb(AppearancePartId::GlobalFont, w, a);
                                    }
                                    a.stop_propagation();
                                })
                                .child(
                                    div()
                                        .text_size(px(15.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(ink)
                                        .child(l(
                                            locale,
                                            "下午好，开启高保真聆听",
                                            "Good Afternoon — Hi-Res Listening",
                                        )),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(muted)
                                        .child(if locale == UiLocale::ZhCn {
                                            format!(
                                                "字体: {} · 密度: {}",
                                                model.font_family, model.ui_density
                                            )
                                        } else {
                                            format!(
                                                "Font: {} · Density: {}",
                                                model.font_family, model.ui_density
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{id}-preview-controls-pill"
                                        ))))
                                        .px(px(10.0))
                                        .py(px(5.0))
                                        .rounded(px(999.0))
                                        .bg(primary)
                                        .text_size(px(10.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(0xffffff))
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            if let Some(cb) = &cb_ctrl {
                                                cb(AppearancePartId::Controls, w, a);
                                            }
                                            a.stop_propagation();
                                        })
                                        .child(l(locale, "播放全部", "Play All")),
                                )
                                .child(
                                    div()
                                        .id(ElementId::Name(SharedString::from(format!(
                                            "{id}-preview-theme-pill"
                                        ))))
                                        .px(px(8.0))
                                        .py(px(5.0))
                                        .rounded(px(999.0))
                                        .bg(primary.opacity(0.16))
                                        .border_1()
                                        .border_color(focus_border(AppearancePartId::AppearanceTheme))
                                        .text_size(px(10.5))
                                        .text_color(primary)
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                            if let Some(cb) = &cb_theme {
                                                cb(AppearancePartId::AppearanceTheme, w, a);
                                            }
                                            a.stop_propagation();
                                        })
                                        .child(if dark {
                                            l(locale, "深色主题", "Dark Theme")
                                        } else {
                                            l(locale, "浅色主题", "Light Theme")
                                        }),
                                ),
                        ),
                )
                .child(decks)
                .into_any_element()
        }
        ThemePreviewSurface::Player => {
            let cb_pp = actions.on_select_part.clone();
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "{id}-preview-player-stage"
                ))))
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .rounded(px(14.0))
                .bg(linear_gradient(
                    135.0,
                    linear_color_stop(primary.opacity(0.32), 0.0),
                    linear_color_stop(outer_bg, 1.0),
                ))
                .border_1()
                .border_color(focus_border(AppearancePartId::PlayerPage))
                .p(px(12.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(14.0))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                    if let Some(cb) = &cb_pp {
                        cb(AppearancePartId::PlayerPage, w, a);
                    }
                    a.stop_propagation();
                })
                .child(
                    div()
                        .w(px(92.0))
                        .h(px(92.0))
                        .rounded(px(12.0))
                        .overflow_hidden()
                        .flex_shrink_0()
                        .child(
                            img(hero_deck_image_source(HeroDeckVariant::TrackCover {
                                accent_rgb: 0x3b82f6,
                                dark,
                            }))
                            .size_full()
                            .object_fit(ObjectFit::Cover),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .truncate()
                                .child(l(
                                    locale,
                                    "Twilight Echo — 正在播放舞台",
                                    "Twilight Echo — Now Playing Stage",
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(primary)
                                .truncate()
                                .child(l(
                                    locale,
                                    "♪ 动态流体流光与逐字歌词渲染预览",
                                    "♪ Fluid ambient glow & word-by-word lyrics preview",
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(muted)
                                .truncate()
                                .child(if locale == UiLocale::ZhCn {
                                    format!(
                                        "背景模式: {} · 流速 {:.2}x",
                                        model.now_playing_background, model.now_playing_fluid_speed
                                    )
                                } else {
                                    format!(
                                        "Backdrop: {} · Speed {:.2}x",
                                        model.now_playing_background, model.now_playing_fluid_speed
                                    )
                                }),
                        ),
                )
                .into_any_element()
        }
        ThemePreviewSurface::Equalizer => {
            let mut bars = div().flex().flex_row().items_end().gap(px(6.0)).h(px(76.0)).overflow_hidden();
            for (idx, pct) in [0.42, 0.68, 0.85, 0.61, 0.49, 0.72, 0.90, 0.64, 0.52, 0.78]
                .into_iter()
                .enumerate()
            {
                bars = bars.child(
                    div()
                        .flex_1()
                        .h(px(76.0 * pct))
                        .rounded(px(4.0))
                        .bg(if idx % 2 == 0 {
                            primary
                        } else {
                            primary.opacity(0.65)
                        }),
                );
            }
            div()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .truncate()
                        .child(l(
                            locale,
                            "DSP 32 段参量均衡与频谱主题预览",
                            "DSP 32-Band Parametric EQ & Spectrum Preview",
                        )),
                )
                .child(bars)
                .into_any_element()
        }
    };

    // Title bar (`Material` = `"标题栏"`!)
    let title_bar = div()
        .id(ElementId::Name(SharedString::from(format!(
            "{id}-preview-part-material"
        ))))
        .relative()
        .h(px(30.0))
        .w_full()
        .flex_shrink_0()
        .px(px(12.0))
        .opacity(title_op)
        .when(is_3d, |d| d.rounded(px(10.0)).border_1().shadow_lg())
        .when(!is_3d, |d| d.rounded_t(px(12.0)).border_b_1())
        .bg(if title_material == ComponentMaterialMode::LiquidGlass {
            primary.opacity(0.16)
        } else if dark {
            hsla_from_rgb_u8(24, 27, 34, 0.94)
        } else {
            hsla_from_rgb_u8(248, 250, 252, 0.96)
        })
        .border_color(focus_border(AppearancePartId::Material))
        .flex()
        .items_center()
        .justify_between()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, part_selector(AppearancePartId::Material))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(div().w(px(8.0)).h(px(8.0)).rounded(px(999.0)).bg(primary))
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ink)
                        .child(if title_material == ComponentMaterialMode::LiquidGlass {
                            l(
                                locale,
                                "Twilight Echo · 标题栏 (Liquid Glass)",
                                "Twilight Echo · Title Bar (Liquid Glass)",
                            )
                        } else {
                            l(locale, "Twilight Echo · 标题栏", "Twilight Echo · Title Bar")
                        }),
                ),
        )
        .child(
            div()
                .text_size(px(10.0))
                .text_color(muted)
                .child(l(
                    locale,
                    "点击选中标题栏 (material)",
                    "Click to select Title Bar (material)",
                )),
        )
        .child(
            canvas(
                |b, _, _| b,
                |b, _, _, app| {
                    audit::record("appearance-preview-part-material".into(), vec![b], app);
                },
            )
            .absolute()
            .inset_0(),
        );

    // Sidebar (`Navigation`)
    let nav_w_f32 = if model.preview_navigation_expanded {
        118.0
    } else {
        46.0
    };
    let nav_w = px(nav_w_f32);
    let nav_panel = div()
        .id(ElementId::Name(SharedString::from(format!(
            "{id}-preview-part-navigation"
        ))))
        .relative()
        .w(nav_w)
        .h_full()
        .flex_shrink_0()
        .overflow_hidden()
        .opacity(nav_op)
        .p(px(8.0))
        .rounded(px(10.0))
        .when(is_3d, |d| d.shadow_md())
        .bg(if nav_material == ComponentMaterialMode::LiquidGlass {
            primary.opacity(0.14)
        } else if dark {
            hsla_from_rgb_u8(30, 34, 44, 0.90)
        } else {
            hsla_from_rgb_u8(242, 245, 250, 0.92)
        })
        .border_1()
        .border_color(focus_border(AppearancePartId::Navigation))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, part_selector(AppearancePartId::Navigation))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(6.0))
                .py(px(5.0))
                .rounded(px(7.0))
                .bg(primary.opacity(0.18))
                .child(ThemeIcon::new(ThemeIconSlot::NavigationHome).size(px(12.0)).color(primary))
                .when(model.preview_navigation_expanded, |d| {
                    d.child(
                        div()
                            .text_size(px(10.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink)
                            .child(l(locale, "主页", "Home")),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(6.0))
                .py(px(5.0))
                .child(ThemeIcon::new(ThemeIconSlot::NavigationSongs).size(px(12.0)).color(muted))
                .when(model.preview_navigation_expanded, |d| {
                    d.child(
                        div()
                            .text_size(px(10.5))
                            .text_color(muted)
                            .child(l(locale, "本地库", "Local Library")),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(6.0))
                .py(px(5.0))
                .child(ThemeIcon::new(ThemeIconSlot::NavigationAppearance).size(px(12.0)).color(muted))
                .when(model.preview_navigation_expanded, |d| {
                    d.child(
                        div()
                            .text_size(px(10.5))
                            .text_color(muted)
                            .child(l(locale, "主题外观", "Appearance")),
                    )
                }),
        )
        .child(
            canvas(
                |b, _, _| b,
                |b, _, _, app| {
                    audit::record("appearance-preview-part-navigation".into(), vec![b], app);
                },
            )
            .absolute()
            .inset_0(),
        );

    // Inner panel (`InnerPanel` + background layer)
    let inner_panel = div()
        .id(ElementId::Name(SharedString::from(format!(
            "{id}-preview-part-inner-panel"
        ))))
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .opacity(content_op)
        .rounded(px(12.0))
        .when(is_3d, |d| d.shadow_md())
        .bg(inner_bg)
        .border_1()
        .border_color(focus_border(AppearancePartId::InnerPanel))
        .p(px(10.0))
        .flex()
        .flex_col()
        .justify_between()
        .gap(px(6.0))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, part_selector(AppearancePartId::InnerPanel))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(surface_body),
        )
        .child(
            div()
                .flex_shrink_0()
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .text_size(px(10.0))
                .text_color(muted)
                .child(if locale == UiLocale::ZhCn {
                    format!(
                        "内框图层: {:?} · 材质: {:?}",
                        model.active_layer_scope, model.surface_material
                    )
                } else {
                    format!(
                        "Inner Layer: {:?} · Material: {:?}",
                        model.active_layer_scope, model.surface_material
                    )
                })
                .child(if model.camera.exploded_3d {
                    if locale == UiLocale::ZhCn {
                        format!(
                            "3D 视角 Yaw {:.0}° / Pitch {:.0}°",
                            model.camera.yaw_deg, model.camera.pitch_deg
                        )
                    } else {
                        format!(
                            "3D View Yaw {:.0}° / Pitch {:.0}°",
                            model.camera.yaw_deg, model.camera.pitch_deg
                        )
                    }
                } else {
                    l(
                        locale,
                        "2D 平面预览 · 拖拽可进入 3D 拆解",
                        "2D Flat Preview · Drag for 3D Exploded View",
                    )
                    .into()
                }),
        )
        .child(
            canvas(
                |b, _, _| b,
                |b, _, _, app| {
                    audit::record("appearance-preview-part-inner-panel".into(), vec![b], app);
                },
            )
            .absolute()
            .inset_0(),
        );

    // Bottom floating player bar (`PlayerBar`)
    let player_bar_node = if let Some(render_bar) = bar_preview {
        div()
            .id(ElementId::Name(SharedString::from(format!(
                "{id}-preview-part-player-bar"
            ))))
            .w_full()
            .flex_shrink_0()
            .opacity(bar_op)
            .border_1()
            .border_color(focus_border(AppearancePartId::PlayerBar))
            .rounded(px(14.0))
            .when(is_3d, |d| d.shadow_lg())
            .overflow_hidden()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, part_selector(AppearancePartId::PlayerBar))
            .child(render_bar())
    } else {
        div()
            .id(ElementId::Name(SharedString::from(format!(
                "{id}-preview-part-player-bar"
            ))))
            .h(px(48.0))
            .w_full()
            .flex_shrink_0()
            .opacity(bar_op)
            .px(px(14.0))
            .rounded(px(14.0))
            .when(is_3d, |d| d.shadow_lg())
            .bg(if bar_material == ComponentMaterialMode::LiquidGlass {
                primary.opacity(0.20)
            } else if dark {
                hsla_from_rgb_u8(28, 32, 40, 0.94)
            } else {
                hsla_from_rgb_u8(255, 255, 255, 0.94)
            })
            .border_1()
            .border_color(focus_border(AppearancePartId::PlayerBar))
            .flex()
            .items_center()
            .justify_between()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, part_selector(AppearancePartId::PlayerBar))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().w(px(28.0)).h(px(28.0)).rounded(px(6.0)).bg(primary))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ink)
                            .child(l(
                                locale,
                                "Echoes of Twilight · 播放栏预览",
                                "Echoes of Twilight · Player Bar Preview",
                            )),
                    ),
            )
            .child(
                div()
                    .text_size(px(10.0))
                    .text_color(muted)
                    .child("02:14 / 04:08"),
            )
    };

    // Background layer badge (for Background part selection)
    let bg_badge_cb = actions.on_select_part.clone();
    let background_chip = div()
        .id(ElementId::Name(SharedString::from(format!(
            "{id}-preview-part-background"
        ))))
        .opacity(bg_op)
        .px(px(8.0))
        .py(px(3.0))
        .rounded(px(999.0))
        .bg(if bg_resolved.has_image {
            primary.opacity(0.22)
        } else {
            pal.hover_bg
        })
        .border_1()
        .border_color(focus_border(AppearancePartId::Background))
        .text_size(px(10.0))
        .text_color(ink)
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, w, a| {
            if let Some(cb) = &bg_badge_cb {
                cb(AppearancePartId::Background, w, a);
            }
            a.stop_propagation();
        })
        .child(match bg_resolved.background.kind {
            AppBackgroundKind::Theme => l(locale, "背景: 跟随主题", "Background: Theme"),
            AppBackgroundKind::Color => l(locale, "背景: 纯色自定义", "Background: Solid Color"),
            AppBackgroundKind::Image => l(locale, "背景: 图片壁纸", "Background: Wallpaper"),
        });

    let on_orbit_drag = actions.on_update_camera.clone();
    let base_pose = model.camera;
    let orbit_down = orbit_state.clone();
    let orbit_move = orbit_state;

    let on_outer_down = part_selector(AppearancePartId::OuterPanel);
    let workshop_layers_row = (!workshop_layers.is_empty()).then(|| {
        div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .children(workshop_layers.iter().take(4).enumerate().map(|(i, l)| {
                div()
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .bg(if l.kind == WorkshopLayerKind::Gradient {
                        primary.opacity(0.24)
                    } else {
                        rgba(0xffffff18).into()
                    })
                    .text_size(px(9.5))
                    .text_color(ink)
                    .child(format!("L{} {}", i + 1, l.id))
            }))
    });

    // Outer frame (`OuterPanel`) — 2D flat frame OR 3D 6-plane exploded layer stack
    let mut window_card = if is_3d {
        let on_outer_plane = part_selector(AppearancePartId::OuterPanel);
        let on_bg_plane = part_selector(AppearancePartId::Background);
        let body_top = 60.0f32;
        let body_h = (stage_h - body_top - 10.0 - 54.0).max(110.0);
        let content_left = 10.0 + nav_w_f32 + 10.0;
        let content_w = (stage_w - 20.0 - nav_w_f32 - 10.0).max(180.0);

        let outer_plane = div()
            .id(ElementId::Name(SharedString::from(format!(
                "{id}-preview-plane-outer"
            ))))
            .absolute()
            .left(px(outer_dx))
            .top(px(outer_dy))
            .w(px(stage_w))
            .h(px(stage_h))
            .opacity(outer_op)
            .rounded(px(16.0))
            .bg(outer_bg)
            .border_2()
            .border_color(focus_border(AppearancePartId::OuterPanel))
            .shadow_lg()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |ev, w, a| {
                on_outer_plane(ev, w, a);
            })
            .child(
                div()
                    .absolute()
                    .right(px(10.0))
                    .bottom(px(6.0))
                    .text_size(px(9.5))
                    .text_color(muted)
                    .child(l(locale, "L1 外框 · OuterPanel", "L1 Frame · OuterPanel")),
            );

        let background_plane = div()
            .id(ElementId::Name(SharedString::from(format!(
                "{id}-preview-plane-background"
            ))))
            .absolute()
            .left(px(10.0 + bg_dx))
            .top(px(32.0 + bg_dy))
            .w(px(stage_w - 20.0))
            .h(px(stage_h - 42.0))
            .opacity(bg_op)
            .rounded(px(12.0))
            .bg(if bg_resolved.has_image {
                primary.opacity(0.16)
            } else {
                custom_bg_col.opacity(0.88)
            })
            .border_1()
            .border_color(focus_border(AppearancePartId::Background))
            .shadow_md()
            .p(px(8.0))
            .flex()
            .items_start()
            .justify_between()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |ev, w, a| {
                on_bg_plane(ev, w, a);
            })
            .child(background_chip)
            .when_some(workshop_layers_row, |d, row| d.child(row));

        let nav_plane = div()
            .absolute()
            .left(px(10.0 + nav_dx))
            .top(px(body_top + nav_dy))
            .w(nav_w)
            .h(px(body_h))
            .child(nav_panel);

        let content_plane = div()
            .absolute()
            .left(px(content_left + content_dx))
            .top(px(body_top + content_dy))
            .w(px(content_w))
            .h(px(body_h))
            .flex()
            .child(inner_panel);

        let player_plane = div()
            .absolute()
            .left(px(10.0 + bar_dx))
            .top(px(stage_h - 10.0 - 48.0 + bar_dy))
            .w(px(stage_w - 20.0))
            .child(player_bar_node);

        let title_plane = div()
            .absolute()
            .left(px(title_dx))
            .top(px(title_dy))
            .w(px(stage_w))
            .child(title_bar);

        div()
            .id(ElementId::Name(SharedString::from(format!(
                "{id}-preview-stage"
            ))))
            .w(px(stage_w))
            .h(px(stage_h))
            .font_family(preview_font)
            .relative()
            .on_mouse_down(MouseButton::Left, move |ev, w, a| {
                {
                    let mut st = orbit_down.lock();
                    st.active = true;
                    st.last_x = ev.position.x.as_f32();
                    st.last_y = ev.position.y.as_f32();
                }
                on_outer_down(ev, w, a);
            })
            .child(outer_plane)
            .child(background_plane)
            .child(content_plane)
            .child(nav_plane)
            .child(player_plane)
            .child(title_plane)
    } else {
        div()
            .id(ElementId::Name(SharedString::from(format!(
                "{id}-preview-stage"
            ))))
            .w(px(stage_w))
            .h(px(stage_h))
            .opacity(outer_op)
            .font_family(preview_font)
            .rounded(px(16.0))
            .bg(outer_bg)
            .border_2()
            .border_color(focus_border(AppearancePartId::OuterPanel))
            .shadow_lg()
            .overflow_hidden()
            .flex()
            .flex_col()
            .relative()
            .on_mouse_down(MouseButton::Left, move |ev, w, a| {
                {
                    let mut st = orbit_down.lock();
                    st.active = true;
                    st.last_x = ev.position.x.as_f32();
                    st.last_y = ev.position.y.as_f32();
                }
                on_outer_down(ev, w, a);
            })
            .child(title_bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .p(px(10.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(background_chip)
                            .when_some(workshop_layers_row, |d, row| d.child(row)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_row()
                            .gap(px(10.0))
                            .child(nav_panel)
                            .child(inner_panel),
                    )
                    .child(player_bar_node),
            )
    };

    window_card = window_card.on_mouse_move(move |ev: &MouseMoveEvent, w, a| {
        if !ev.dragging() {
            orbit_move.lock().active = false;
            return;
        }
        let mut st = orbit_move.lock();
        if !st.active {
            return;
        }
        let dx = ev.position.x.as_f32() - st.last_x;
        let dy = ev.position.y.as_f32() - st.last_y;
        if dx.abs() < 1.5 && dy.abs() < 1.5 {
            return;
        }
        st.last_x = ev.position.x.as_f32();
        st.last_y = ev.position.y.as_f32();
        if let Some(cb) = &on_orbit_drag {
            let next = AppearanceCameraPose {
                yaw_deg: base_pose.yaw_deg + f64::from(dx) * 0.35,
                pitch_deg: base_pose.pitch_deg - f64::from(dy) * 0.25,
                exploded_3d: true,
                ..base_pose
            }
            .clamp();
            cb(next, w, a);
        }
    });

    // Studio/Workshop top toolbar above preview (surface switcher + 2D/3D + view angle control)
    let mut surface_pills = div().flex().items_center().gap(px(4.0));
    for &surf in ThemePreviewSurface::ALL {
        let active = model.preview_surface == surf;
        let cb = actions.on_select_preview_surface.clone();
        surface_pills = surface_pills.child(
            BohrButton::new(format!("{id}-surf-{surf:?}"), surf.localized_label(locale))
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

    let on_cam_2d = actions.on_update_camera.clone();
    let on_cam_3d = actions.on_update_camera.clone();
    let pose_3d = AppearanceCameraPose { exploded_3d: true, ..model.camera };
    let on_nav_toggle = actions.on_toggle_preview_navigation.clone();
    let nav_expanded = model.preview_navigation_expanded;

    let cam_2d = model.camera;
    let all_dx = [outer_dx, bg_dx, content_dx, nav_dx, bar_dx, title_dx];
    let all_dy = [outer_dy, bg_dy, content_dy, nav_dy, bar_dy, title_dy];
    let pad_left = if is_3d {
        (-all_dx.iter().copied().fold(0.0f32, f32::min)).clamp(0.0, 96.0) + 6.0
    } else {
        0.0
    };
    let pad_right = if is_3d {
        all_dx.iter().copied().fold(0.0f32, f32::max).clamp(0.0, 96.0) + 6.0
    } else {
        0.0
    };
    let pad_top = if is_3d {
        (-all_dy.iter().copied().fold(0.0f32, f32::min)).clamp(0.0, 72.0) + 8.0
    } else {
        0.0
    };
    let pad_bottom = if is_3d {
        all_dy.iter().copied().fold(0.0f32, f32::max).clamp(0.0, 56.0) + 6.0
    } else {
        0.0
    };

    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .when(is_studio || model.active_tab == AppearanceWorkspaceTab::Adjust, |d| {
                    d.child(surface_pills)
                })
                .child(
                    div()
                        .relative()
                        .child(
                            BohrButton::new(
                                format!("{id}-toggle-3d"),
                                if is_3d {
                                    l(locale, "返回 2D", "Return to 2D")
                                } else {
                                    l(locale, "3D 分层视角", "3D Exploded View")
                                },
                            )
                            .variant(if is_3d {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if is_3d {
                                    if let Some(cb) = &on_cam_2d {
                                        let mut p = cam_2d;
                                        p.exploded_3d = false;
                                        cb(p, w, a);
                                    }
                                } else if let Some(cb) = &on_cam_3d {
                                    cb(pose_3d, w, a);
                                }
                            }),
                        )
                        .child(
                            canvas(
                                |b, _, _| b,
                                |b, _, _, app| {
                                    audit::record("appearance-toggle-3d".into(), vec![b], app);
                                },
                            )
                            .absolute()
                            .inset_0(),
                        ),
                )
                .when(model.active_part == AppearancePartId::Navigation, |d| {
                    d.child(
                        BohrButton::new(
                            format!("{id}-preview-nav-toggle"),
                            if nav_expanded {
                                l(locale, "收起侧边栏", "Collapse Sidebar")
                            } else {
                                l(locale, "展开侧边栏", "Expand Sidebar")
                            },
                        )
                        .variant(BohrButtonVariant::Ghost)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_nav_toggle {
                                cb(!nav_expanded, w, a);
                            }
                        }),
                    )
                }),
        )
        .child(
            div()
                .relative()
                .pt(px(pad_top))
                .pb(px(pad_bottom))
                .pl(px(pad_left))
                .pr(px(pad_right))
                .child(window_card)
                .child(
                    canvas(
                        |b, _, _| b,
                        |b, _, _, app| {
                            audit::record("appearance-preview-stage".into(), vec![b], app);
                        },
                    )
                    .absolute()
                    .inset_0(),
                ),
        )
        .when(model.camera.exploded_3d, |d| {
            d.child(render_view_angle_control(
                id,
                model.camera,
                actions,
                pal,
                locale,
            ))
        })
}

fn render_view_angle_control(
    id: &ElementId,
    pose: AppearanceCameraPose,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
) -> gpui::Div {
    let on_yaw = actions.on_update_camera.clone();
    let on_pitch = actions.on_update_camera.clone();
    let on_zoom = actions.on_update_camera.clone();
    let on_spacing = actions.on_update_camera.clone();
    let on_restore = actions.on_update_camera.clone();

    div()
        .relative()
        .w(px(580.0))
        .max_w_full()
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(12.0))
        .bg(pal.card_bg)
        .border_1()
        .border_color(pal.card_border)
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(compact_cam_slider(
            format!("{id}-cam-yaw"),
            l(locale, "偏航", "Yaw"),
            pose.yaw_deg,
            APPEARANCE_CAMERA_YAW_MIN,
            APPEARANCE_CAMERA_YAW_MAX,
            1.0,
            move |v, w, a| {
                if let Some(cb) = &on_yaw {
                    cb(AppearanceCameraPose { yaw_deg: v, ..pose }.clamp(), w, a);
                }
            },
            pal,
        ))
        .child(compact_cam_slider(
            format!("{id}-cam-pitch"),
            l(locale, "俯仰", "Pitch"),
            pose.pitch_deg,
            APPEARANCE_CAMERA_PITCH_MIN,
            APPEARANCE_CAMERA_PITCH_MAX,
            1.0,
            move |v, w, a| {
                if let Some(cb) = &on_pitch {
                    cb(
                        AppearanceCameraPose {
                            pitch_deg: v,
                            ..pose
                        }
                        .clamp(),
                        w,
                        a,
                    );
                }
            },
            pal,
        ))
        .child(compact_cam_slider(
            format!("{id}-cam-zoom"),
            l(locale, "缩放", "Zoom"),
            pose.zoom,
            APPEARANCE_CAMERA_ZOOM_MIN,
            APPEARANCE_CAMERA_ZOOM_MAX,
            0.05,
            move |v, w, a| {
                if let Some(cb) = &on_zoom {
                    cb(AppearanceCameraPose { zoom: v, ..pose }.clamp(), w, a);
                }
            },
            pal,
        ))
        .child(compact_cam_slider(
            format!("{id}-cam-spacing"),
            l(locale, "层距", "Spacing"),
            pose.spacing_px,
            0.0,
            80.0,
            1.0,
            move |v, w, a| {
                if let Some(cb) = &on_spacing {
                    cb(
                        AppearanceCameraPose {
                            spacing_px: v,
                            ..pose
                        }
                        .clamp(),
                        w,
                        a,
                    );
                }
            },
            pal,
        ))
        .child(
            BohrButton::new(format!("{id}-cam-2d"), l(locale, "返回 2D", "Return to 2D"))
                .variant(BohrButtonVariant::Ghost)
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &on_restore {
                        let mut p = pose;
                        p.exploded_3d = false;
                        cb(p, w, a);
                    }
                }),
        )
        .child(
            canvas(
                |b, _, _| b,
                |b, _, _, app| {
                    audit::record("appearance-view-angle-control".into(), vec![b], app);
                },
            )
            .absolute()
            .inset_0(),
        )
}

#[allow(clippy::too_many_arguments)]
fn compact_cam_slider(
    id: String,
    label: &str,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    on_change: impl Fn(f64, &mut Window, &mut App) + 'static,
    pal: &WorkspacePalette,
) -> gpui::Div {
    div()
        .w(px(106.0))
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(10.5))
                .text_color(pal.fg_muted)
                .child(label.to_string())
                .child(format!("{value:.1}")),
        )
        .child(
            BohrSlider::new(id, value, min, max)
                .step(step)
                .on_change(move |v, _, w, a| on_change(v, w, a)),
        )
}

#[allow(dead_code)]
fn _keep_preview_imports_used() {
    let _ = ui_svg_icon(ui_svgs::EXPAND_PREVIEW, px(12.0), Hsla::white());
}
