//! BackgroundAppearanceCustomizer widget (standalone modal & embedded inspector panel).

use super::super::{WorkspacePalette, labeled_slider_row, labeled_switch_row, workspace_palette};
use super::model::{
    BackgroundCustomizerActions, BackgroundCustomizerModel, WallpaperCoverageToggle,
    request_wallpaper_coverage_toggle,
};
use crate::audit;
use crate::controls::{BohrButton, BohrButtonSize, BohrButtonVariant, BohrInput};
use crate::hsla_from_rgb_u8;
use crate::locale::{ActiveLocaleState, UiLocale, l};
use crate::overlays::ModalDialogShell;
use crate::theme_cx::parse_css_color;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, ElementId, FontWeight, Hsla, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement, RenderOnce, SharedString, StyleRefinement, Styled, Window, canvas, div, px,
};
use twilight_theme::{AppBackgroundKind, AppBackgroundPage, BackgroundTextTone};

const COLOR_PRESETS: &[&str] = &[
    "#17181a", "#0f172a", "#1e1b4b", "#14282e", "#2b192e", "#f4f6fa", "#eef2ff", "#fdf2f8",
    "#ecfdf5", "#faf5ef",
];

/// Floating / embedded `BackgroundAppearanceCustomizer` GPUI element.
#[derive(IntoElement)]
pub struct BackgroundAppearanceCustomizer {
    id: ElementId,
    model: BackgroundCustomizerModel,
    actions: BackgroundCustomizerActions,
    style: StyleRefinement,
}

impl BackgroundAppearanceCustomizer {
    pub fn new(id: impl Into<ElementId>, model: BackgroundCustomizerModel) -> Self {
        Self {
            id: id.into(),
            model,
            actions: BackgroundCustomizerActions::default(),
            style: StyleRefinement::default(),
        }
    }

    pub fn actions(mut self, actions: BackgroundCustomizerActions) -> Self {
        self.actions = actions;
        self
    }

    fn build_panel(&self, pal: &WorkspacePalette, locale: UiLocale, cx: &mut App) -> gpui::Div {
        let model = &self.model;
        let pages: [(Option<AppBackgroundPage>, &str, &str); 5] = [
            (None, "全局默认", "Global Default"),
            (Some(AppBackgroundPage::Local), "本地库", "Local"),
            (Some(AppBackgroundPage::Streaming), "在线流媒体", "Streaming"),
            (Some(AppBackgroundPage::Settings), "设置页", "Settings"),
            (Some(AppBackgroundPage::Player), "播放页", "Player"),
        ];

        let mut page_row = div().flex().flex_wrap().gap(px(4.0));
        for (page_opt, id_key, en) in pages {
            let active = model.target_page == page_opt;
            let on_p = self.actions.on_select_page.clone();
            let page_key = page_opt
                .map(|p| format!("{p:?}").to_lowercase())
                .unwrap_or_else(|| "global".into());
            let audit_key = format!("bg-customizer-page-{page_key}");
            page_row = page_row.child(
                div()
                    .relative()
                    .child(
                        BohrButton::new(format!("{}-pg-{id_key}", self.id), l(locale, id_key, en))
                            .variant(if active {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_p {
                                    cb(page_opt, w, a);
                                }
                            }),
                    )
                    .child(
                        canvas(
                            |b, _, _| b,
                            move |b, _, _, app| {
                                audit::record(audit_key.clone(), vec![b], app);
                            },
                        )
                        .absolute()
                        .inset_0(),
                    ),
            );
        }

        let kinds: [(AppBackgroundKind, &str, &str); 3] = [
            (AppBackgroundKind::Theme, "跟随主题", "Follow Theme"),
            (AppBackgroundKind::Color, "纯色", "Solid Color"),
            (AppBackgroundKind::Image, "图片壁纸", "Wallpaper Image"),
        ];
        let mut kind_row = div().flex().flex_wrap().gap(px(6.0));
        for (k, id_key, en) in kinds {
            let active = model.kind == k;
            let on_u = self.actions.on_update.clone();
            let mut next = model.clone();
            next.kind = k;
            next.inherit_global = false;
            kind_row = kind_row.child(
                BohrButton::new(format!("{}-kind-{id_key}", self.id), l(locale, id_key, en))
                    .variant(if active {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Ghost
                    })
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_u {
                            cb(next.clone(), w, a);
                        }
                    }),
            );
        }

        let mut color_swatches = div().flex().flex_wrap().items_center().gap(px(6.0));
        for &hex_col in COLOR_PRESETS {
            let selected = model.color_hex.eq_ignore_ascii_case(hex_col);
            let parsed = parse_css_color(hex_col).unwrap_or(pal.primary);
            let on_u = self.actions.on_update.clone();
            let mut next = model.clone();
            next.kind = AppBackgroundKind::Color;
            next.inherit_global = false;
            next.color_hex = hex_col.to_string();
            color_swatches = color_swatches.child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "{}-swatch-{hex_col}",
                        self.id
                    ))))
                    .w(px(22.0))
                    .h(px(22.0))
                    .rounded(px(6.0))
                    .bg(parsed)
                    .border_2()
                    .border_color(if selected {
                        pal.primary
                    } else {
                        pal.card_border
                    })
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, w, a| {
                        if let Some(cb) = &on_u {
                            cb(next.clone(), w, a);
                        }
                    }),
            );
        }

        let tone_options: [(BackgroundTextTone, &str, &str); 3] = [
            (BackgroundTextTone::Theme, "自动/主题", "Auto / Theme"),
            (BackgroundTextTone::Light, "浅色文字", "Light Text"),
            (BackgroundTextTone::Dark, "深色文字", "Dark Text"),
        ];
        let mut tone_row = div().flex().flex_wrap().gap(px(4.0));
        for (tone, id_key, en) in tone_options {
            let active = model.text_tone == tone;
            let on_u = self.actions.on_update.clone();
            let mut next = model.clone();
            next.text_tone = tone;
            tone_row = tone_row.child(
                BohrButton::new(format!("{}-tone-{id_key}", self.id), l(locale, id_key, en))
                    .variant(if active {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Ghost
                    })
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, a| {
                        if let Some(cb) = &on_u {
                            cb(next.clone(), w, a);
                        }
                    }),
            );
        }

        let on_pick = self.actions.on_pick_image.clone();
        let on_reset = self.actions.on_reset.clone();
        let on_hex_change = self.actions.on_update.clone();
        let hex_model = model.clone();
        let on_inherit = self.actions.on_update.clone();
        let inherit_model = model.clone();
        let on_blur = self.actions.on_update.clone();
        let base_blur = model.clone();
        let on_dim = self.actions.on_update.clone();
        let base_dim = model.clone();
        let on_bright = self.actions.on_update.clone();
        let base_bright = model.clone();
        let on_scale = self.actions.on_update.clone();
        let base_scale = model.clone();
        let on_pos_x = self.actions.on_update.clone();
        let base_pos_x = model.clone();
        let on_pos_y = self.actions.on_update.clone();
        let base_pos_y = model.clone();
        let on_recipe = self.actions.on_apply_recipe.clone();
        let recipe_page = model.target_page;

        let is_page_override = model.target_page.is_some();
        let controls_disabled = is_page_override && model.inherit_global;

        let mut panel = div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .w_full()
            .when(model.wallpaper_bridge_available, |this| {
                let kind_badge = if model.wallpaper_active {
                    if model.wallpaper_kind_label.trim().is_empty() {
                        l(locale, "已启用", "Active").to_string()
                    } else {
                        format!(
                            "{} · {}",
                            l(locale, "已启用", "Active"),
                            model.wallpaper_kind_label
                        )
                    }
                } else {
                    l(locale, "待机", "Standby").to_string()
                };
                let mut we_section = div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .p(px(10.0))
                    .rounded(px(10.0))
                    .bg(pal.hover_bg)
                    .border_1()
                    .border_color(pal.card_border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.fg)
                                    .child(l(locale, "动态壁纸覆盖", "Dynamic Wallpaper Coverage")),
                            )
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded(px(999.0))
                                    .bg(if model.wallpaper_active {
                                        pal.primary_soft
                                    } else {
                                        pal.card_bg
                                    })
                                    .text_size(px(10.5))
                                    .text_color(if model.wallpaper_active {
                                        pal.primary
                                    } else {
                                        pal.fg_muted
                                    })
                                    .child(kind_badge),
                            ),
                    )
                    .child(
                        div()
                            .on_children_prepainted(move |bounds, _, app| {
                                audit::record(
                                    "bg-customizer-we-mini-cover".to_string(),
                                    bounds,
                                    app,
                                );
                            })
                            .child(labeled_switch_row(
                                format!("{}-we-mini-cover", self.id),
                                l(locale, "迷你播放器", "Mini Player"),
                                l(
                                    locale,
                                    "使用当前壁纸覆盖迷你播放器背景",
                                    "Override mini player background with active wallpaper",
                                ),
                                model.mini_cover,
                                model.wallpaper_toggle_pending,
                                move |checked, _w, a| {
                                    request_wallpaper_coverage_toggle(
                                        WallpaperCoverageToggle::MiniCover(checked),
                                    );
                                    a.refresh_windows();
                                },
                                pal,
                            )),
                    )
                    .child(
                        div()
                            .on_children_prepainted(move |bounds, _, app| {
                                audit::record(
                                    "bg-customizer-we-playback-bg".to_string(),
                                    bounds,
                                    app,
                                );
                            })
                            .child(labeled_switch_row(
                                format!("{}-we-playback-bg", self.id),
                                l(locale, "播放页", "Player Page"),
                                l(
                                    locale,
                                    "使用当前壁纸作为播放页背景",
                                    "Use active wallpaper as player page background",
                                ),
                                model.playback_bg,
                                model.wallpaper_toggle_pending,
                                move |checked, _w, a| {
                                    request_wallpaper_coverage_toggle(
                                        WallpaperCoverageToggle::PlaybackBg(checked),
                                    );
                                    a.refresh_windows();
                                },
                                pal,
                            )),
                    );
                if let Some(err) = model.wallpaper_toggle_error.as_ref() {
                    we_section = we_section.child(
                        div()
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(pal.danger.opacity(0.14))
                            .border_1()
                            .border_color(pal.danger.opacity(0.45))
                            .text_size(px(11.0))
                            .text_color(pal.danger)
                            .child(err.clone()),
                    );
                }
                this.child(we_section)
            })
            .child(page_row)
            .when(is_page_override, |this| {
                this.child(labeled_switch_row(
                    format!("{}-inherit", self.id),
                    l(locale, "跟随全局背景", "Follow Global Background"),
                    l(
                        locale,
                        "关闭后可为当前页面单独配置纯色或图片壁纸",
                        "Disable to configure a custom color or image for this page",
                    ),
                    model.inherit_global,
                    false,
                    move |checked, w, a| {
                        if let Some(cb) = &on_inherit {
                            let mut next = inherit_model.clone();
                            next.inherit_global = checked;
                            cb(next, w, a);
                        }
                    },
                    pal,
                ))
            })
            .child(kind_row)
            .when(model.kind == AppBackgroundKind::Color && !controls_disabled, |this| {
                this.child(color_swatches).child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(pal.fg_muted)
                                .child(l(locale, "自定义色值", "Custom Color")),
                        )
                        .child(
                            BohrInput::new(format!("{}-hex", self.id), model.color_hex.clone())
                                .placeholder("#17181a")
                                .commit_on_blur()
                                .on_submit(move |val, w, a| {
                                    if let Some(cb) = &on_hex_change {
                                        let mut next = hex_model.clone();
                                        next.kind = AppBackgroundKind::Color;
                                        next.inherit_global = false;
                                        next.color_hex = val.trim().to_string();
                                        cb(next, w, a);
                                    }
                                })
                                .w(px(130.0)),
                        ),
                )
            })
            .when(model.kind == AppBackgroundKind::Image && !controls_disabled, |this| {
                let img_label = if model.image_path.trim().is_empty() {
                    l(
                        locale,
                        "尚未选择背景图片 (.png / .jpg / .webp)",
                        "No background image selected (.png / .jpg / .webp)",
                    )
                    .to_string()
                } else {
                    model.image_path.clone()
                };
                let avg_color = model
                    .average_color_hex
                    .as_deref()
                    .and_then(parse_css_color);
                let accent_color = model
                    .accent_color_hex
                    .as_deref()
                    .and_then(parse_css_color);
                let recipe = model.recommended_recipe;
                let on_recipe_inner = on_recipe.clone();

                this.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .p(px(8.0))
                        .rounded(px(8.0))
                        .bg(pal.hover_bg)
                        .border_1()
                        .border_color(pal.card_border)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(11.0))
                                .text_color(pal.fg_muted)
                                .truncate()
                                .child(img_label),
                        )
                        .child(
                            BohrButton::new(
                                format!("{}-pick-img", self.id),
                                l(locale, "选择本地图片", "Choose Local Image"),
                            )
                                .variant(BohrButtonVariant::Primary)
                                .size(BohrButtonSize::Sm)
                                .on_click(move |_, w, a| {
                                    if let Some(cb) = &on_pick {
                                        cb(w, a);
                                    }
                                }),
                        ),
                )
                .when(avg_color.is_some() || recipe.is_some(), |box_el| {
                    let palette_row = div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .p(px(8.0))
                        .rounded(px(8.0))
                        .bg(hsla_from_rgb_u8(59, 130, 246, 0.08))
                        .border_1()
                        .border_color(pal.primary.opacity(0.28))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .when_some(avg_color, |row, c: Hsla| {
                                    row.child(div().w(px(14.0)).h(px(14.0)).rounded(px(4.0)).bg(c))
                                })
                                .when_some(accent_color, |row, c: Hsla| {
                                    row.child(div().w(px(14.0)).h(px(14.0)).rounded(px(4.0)).bg(c))
                                })
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(pal.fg)
                                        .child(if let Some(ref r) = recipe {
                                            let tone_label = match r.text_tone {
                                                BackgroundTextTone::Light => {
                                                    l(locale, "浅色字", "Light text")
                                                }
                                                BackgroundTextTone::Dark => {
                                                    l(locale, "深色字", "Dark text")
                                                }
                                                BackgroundTextTone::Theme => {
                                                    l(locale, "跟随主题", "Follow theme")
                                                }
                                            };
                                            if locale == UiLocale::ZhCn {
                                                format!("建议压暗 {:.0}% · {}", r.dim, tone_label)
                                            } else {
                                                format!(
                                                    "Suggested dim {:.0}% · {}",
                                                    r.dim, tone_label
                                                )
                                            }
                                        } else {
                                            l(locale, "48x48 取色已完成", "48x48 sampling ready")
                                                .into()
                                        }),
                                ),
                        )
                        .child(
                            BohrButton::new(
                                format!("{}-apply-recipe", self.id),
                                l(locale, "图片通透推荐搭配", "Apply Recommended Pair"),
                            )
                                .variant(BohrButtonVariant::Secondary)
                                .size(BohrButtonSize::Sm)
                                .on_click(move |_, w, a| {
                                    if let Some(cb) = &on_recipe_inner {
                                        cb(recipe_page, w, a);
                                    }
                                }),
                        );
                    box_el.child(palette_row)
                })
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.fg)
                            .child(l(locale, "文字对比倾向", "Text Contrast Tone")),
                    )
                    .child(tone_row),
            )
            .child(labeled_slider_row(
                format!("{}-blur", self.id),
                l(locale, "模糊强度", "Blur Strength"),
                "px",
                model.blur_px,
                0.0,
                30.0,
                1.0,
                controls_disabled,
                move |v, w, a| {
                    if let Some(cb) = &on_blur {
                        let mut next = base_blur.clone();
                        next.blur_px = v;
                        next.inherit_global = false;
                        cb(next, w, a);
                    }
                },
                pal,
            ))
            .child(labeled_slider_row(
                format!("{}-dim", self.id),
                l(locale, "背景压暗", "Background Dim"),
                "%",
                model.dim_percent,
                0.0,
                80.0,
                1.0,
                controls_disabled,
                move |v, w, a| {
                    if let Some(cb) = &on_dim {
                        let mut next = base_dim.clone();
                        next.dim_percent = v;
                        next.inherit_global = false;
                        cb(next, w, a);
                    }
                },
                pal,
            ))
            .child(labeled_slider_row(
                format!("{}-bright", self.id),
                l(locale, "亮度校正", "Brightness"),
                "%",
                model.brightness_percent,
                50.0,
                120.0,
                1.0,
                controls_disabled,
                move |v, w, a| {
                    if let Some(cb) = &on_bright {
                        let mut next = base_bright.clone();
                        next.brightness_percent = v;
                        next.inherit_global = false;
                        cb(next, w, a);
                    }
                },
                pal,
            ))
            .child(labeled_slider_row(
                format!("{}-scale", self.id),
                l(locale, "图片缩放", "Image Scale"),
                "x",
                model.scale,
                1.0,
                3.0,
                0.05,
                controls_disabled,
                move |v, w, a| {
                    if let Some(cb) = &on_scale {
                        let mut next = base_scale.clone();
                        next.scale = v;
                        next.inherit_global = false;
                        cb(next, w, a);
                    }
                },
                pal,
            ))
            .child(labeled_slider_row(
                format!("{}-pos-x", self.id),
                l(locale, "水平焦点", "Horizontal Focus"),
                "%",
                model.position_x_percent,
                0.0,
                100.0,
                1.0,
                controls_disabled,
                move |v, w, a| {
                    if let Some(cb) = &on_pos_x {
                        let mut next = base_pos_x.clone();
                        next.position_x_percent = v;
                        next.inherit_global = false;
                        cb(next, w, a);
                    }
                },
                pal,
            ))
            .child(labeled_slider_row(
                format!("{}-pos-y", self.id),
                l(locale, "垂直焦点", "Vertical Focus"),
                "%",
                model.position_y_percent,
                0.0,
                100.0,
                1.0,
                controls_disabled,
                move |v, w, a| {
                    if let Some(cb) = &on_pos_y {
                        let mut next = base_pos_y.clone();
                        next.position_y_percent = v;
                        next.inherit_global = false;
                        cb(next, w, a);
                    }
                },
                pal,
            ))
            .child(
                div().flex().justify_end().child(
                    BohrButton::new(format!("{}-reset", self.id), l(locale, "恢复默认", "Reset"))
                        .variant(BohrButtonVariant::Ghost)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_reset {
                                cb(w, a);
                            }
                        }),
                ),
            );

        let audit_panel_id = format!("{}-panel", self.id);
        panel = panel.child(
            canvas(
                |b, _, _| b,
                move |b, _, _, app| {
                    audit::record(audit_panel_id.clone(), vec![b], app);
                },
            )
            .absolute()
            .inset_0(),
        );
        let _ = cx;
        panel
    }
}

impl Styled for BackgroundAppearanceCustomizer {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for BackgroundAppearanceCustomizer {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = ActiveLocaleState::current(cx);
        let pal = workspace_palette(cx);
        let panel = self.build_panel(&pal, locale, cx);
        if self.model.embedded {
            return panel.into_any_element();
        }
        let on_close = self.actions.on_close.clone();
        let mut modal = ModalDialogShell::new(self.id.clone())
            .title(l(
                locale,
                "背景与界面材质自定义",
                "Background & Surface Material Customizer",
            ))
            .subtitle(l(
                locale,
                "实时调节全局与 4 个页面背景、模糊、压暗、焦距与通透配色",
                "Live-adjust global and 4-page backgrounds, blur, dim, focal point, and translucent palettes",
            ))
            .width(px(460.0))
            .use_glass(crate::ActiveThemeState::try_global(cx).is_some_and(|t| {
                t.surface_material == twilight_theme::SurfaceMaterial::LiquidGlass
            }))
            .child(panel);
        if let Some(cb) = on_close {
            modal = modal.on_dismiss(move |w, a| cb(w, a));
        }
        modal.into_any_element()
    }
}
