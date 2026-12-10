//! Object-local controls used by the unified Appearance editor.
use super::{model::*, *};
use crate::locale::{UiLocale, l};
use crate::{BohrInput, BohrSelect, BohrSlider, EditableRangeValue, SelectOption};
use gpui::{prelude::*, *};
use twilight_theme::*;

fn token_value(model: &AppearanceWorkspaceModel, token: &str) -> String {
    let overrides = if model.tone == ThemeTone::Dark {
        &model.studio_dark_overrides
    } else {
        &model.studio_light_overrides
    };
    overrides
        .get(token)
        .cloned()
        .or_else(|| {
            resolve_theme_profile_tokens(
                model
                    .selected_profile
                    .as_ref()
                    .or_else(|| resolve_builtin_preset_from_key(&model.selected_preset_id)),
                model.tone,
            )
            .get(token)
            .cloned()
        })
        .unwrap_or_default()
}

fn popup_button(
    id: &str,
    label: &str,
    key: &str,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
) -> BohrButton {
    let callback = actions.on_toggle_dropdown.clone();
    let key = key.to_string();
    let active = model.open_dropdown.as_deref() == Some(&key);
    BohrButton::new(id.to_string(), label.to_string())
        .variant(BohrButtonVariant::Ghost)
        .size(BohrButtonSize::Sm)
        .on_click(move |_, w, cx| {
            if let Some(cb) = &callback {
                cb((!active).then(|| key.clone()), w, cx);
            }
        })
}

fn select(
    id: &str,
    label: &str,
    current: &str,
    choices: &[(&str, &str)],
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    change: impl Fn(&str, &mut Window, &mut App) + 'static,
) -> Div {
    let key = format!("context-select-{id}");
    let callback = actions.on_toggle_dropdown.clone();
    let close = callback.clone();
    let toggle_key = key.clone();
    let ink = crate::theme_cx::parse_css_color(&token_value(model, "typography.chromeText"))
        .unwrap_or(if model.tone == ThemeTone::Dark {
            gpui::rgb(0xf3f4f6).into()
        } else {
            gpui::rgb(0x475569).into()
        });
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(label.to_string())
        .child(
            BohrSelect::new(
                key.clone(),
                current.to_string(),
                choices
                    .iter()
                    .map(|(id, label)| SelectOption::new(id.to_string(), label.to_string()))
                    .collect(),
            )
            .open(model.open_dropdown.as_deref() == Some(&key))
            .compact_surface(gpui::transparent_black(), ink, ink.opacity(0.5))
            .w(px(124.))
            .on_toggle(move |open, w, cx| {
                if let Some(cb) = &callback {
                    cb(open.then(|| toggle_key.clone()), w, cx)
                }
            })
            .on_select(move |value, w, cx| {
                change(value, w, cx);
                if let Some(cb) = &close {
                    cb(None, w, cx)
                }
            }),
        )
}

fn mode(
    id: &str,
    label: &str,
    current: &str,
    choices: &[(&str, &str)],
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    change: impl Fn(&mut ThemeModes, &str) + 'static,
) -> Div {
    let modes = model.studio_modes.clone();
    let callback = actions.on_update_studio_modes.clone();
    select(
        id,
        label,
        current,
        choices,
        model,
        actions,
        move |value, w, cx| {
            if let Some(cb) = &callback {
                let mut modes = modes.clone();
                change(&mut modes, value);
                cb(modes, w, cx)
            }
        },
    )
}

fn numeric(
    token: &'static str,
    label: &str,
    min: f64,
    max: f64,
    step: f64,
    suffix: &str,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
) -> Div {
    let raw = token_value(model, token);
    let value = crate::theme_cx::parse_css_number(&raw).map_or(min, |v| v.0 as f64);
    let tone = model.tone;
    let callback = actions.on_set_token.clone();
    let direct = callback.clone();
    let suffix = suffix.to_string();
    let slider_suffix = suffix.clone();
    let neutral: Hsla = if tone == ThemeTone::Dark {
        rgb(0x9ca9ba).into()
    } else {
        rgb(0x47596e).into()
    };
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .w_full()
        .child(div().w(px(86.)).child(label.to_string()))
        .child(
            div().flex_1().min_w(px(80.)).child(
                BohrSlider::new(format!("context-{token}"), value, min, max)
                    .colors(neutral, neutral.opacity(0.18), neutral)
                    .step(step)
                    .on_change(move |value, _, w, cx| {
                        if let Some(cb) = &callback {
                            cb(tone, token.into(), format!("{value}{slider_suffix}"), w, cx)
                        }
                    }),
            ),
        )
        .child(
            EditableRangeValue::new(format!("context-value-{token}"), value, min, max)
                .step(step)
                .suffix(suffix.clone())
                .on_change(move |value, w, cx| {
                    if let Some(cb) = &direct {
                        cb(tone, token.into(), format!("{value}{suffix}"), w, cx)
                    }
                }),
        )
}

pub(super) fn render(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
) -> Stateful<Div> {
    let part = model.active_part.canonical();
    let tone = model.tone;
    let color_token = match part {
        AppearancePartId::Navigation => "navigation.surface",
        AppearancePartId::Card => "surface.card",
        AppearancePartId::PlayerBar => "playback.control.surface",
        AppearancePartId::PlayerPage => "surface.player",
        AppearancePartId::GlobalFont => "typography.chromeText",
        AppearancePartId::AppearanceTheme => "color.primary.500",
        _ => "surface.app",
    };
    let color =
        crate::theme_cx::parse_css_color(&token_value(model, color_token)).unwrap_or(pal.bg);
    let layer_only = matches!(
        part,
        AppearancePartId::InnerPanel | AppearancePartId::OuterPanel | AppearancePartId::Controls
    );
    let mut first = div().flex().flex_wrap().items_center().gap(px(6.));
    if !layer_only {
        let callback = actions.on_toggle_dropdown.clone();
        let open = model.open_dropdown.as_deref() == Some("context-color");
        first = first
            .child(div().child(l(locale, "自选色", "Custom")))
            .child(
                div()
                    .id("appearance-context-color")
                    .size(px(32.))
                    .p(px(5.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(pal.fg_muted)
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                        if let Some(cb) = &callback {
                            cb((!open).then(|| "context-color".into()), w, cx)
                        }
                    })
                    .child(
                        div()
                            .size_full()
                            .border_1()
                            .border_color(pal.fg_muted)
                            .bg(color),
                    ),
            );
    }
    let modes = &model.studio_modes;
    first = match part {
        AppearancePartId::AppearanceTheme => first.child(mode(
            "accent",
            l(locale, "来源", "Source"),
            modes
                .appearance
                .as_ref()
                .and_then(|m| m.accent_source)
                .unwrap_or_default()
                .as_str(),
            &[
                ("fixed", l(locale, "固定颜色", "Fixed Color")),
                ("cover", l(locale, "当前封面", "Current Cover")),
            ],
            model,
            actions,
            |m, v| {
                m.appearance
                    .get_or_insert_with(Default::default)
                    .accent_source = ThemeAppearanceAccentSource::from_str_option(v)
            },
        )),
        AppearancePartId::Navigation => first.child(mode(
            "navigation",
            l(locale, "导航", "Nav"),
            modes
                .navigation
                .as_ref()
                .and_then(|m| m.style)
                .unwrap_or_default()
                .as_str(),
            &[
                ("expanded", l(locale, "展开", "Expanded")),
                ("compact", l(locale, "紧凑", "Compact")),
                ("rail", l(locale, "图标栏", "Icon Rail")),
            ],
            model,
            actions,
            |m, v| {
                m.navigation.get_or_insert_with(Default::default).style =
                    ThemeNavigationStyle::from_str_option(v)
            },
        )),
        AppearancePartId::PlayerBar => first.child(mode(
            "controls",
            l(locale, "按钮", "Controls"),
            modes
                .player
                .as_ref()
                .and_then(|m| m.controls)
                .unwrap_or_default()
                .as_str(),
            &[
                ("standard", l(locale, "标准", "Standard")),
                ("pro", l(locale, "增强", "Enhanced")),
            ],
            model,
            actions,
            |m, v| {
                m.player.get_or_insert_with(Default::default).controls =
                    ThemePlayerControls::from_str_option(v)
            },
        )),
        AppearancePartId::Card => {
            let callback = actions.on_set_token.clone();
            let current = token_value(model, "material.cardBlur");
            let selected = if current.starts_with('0') { "0" } else { "20" };
            first.child(select(
                "card",
                l(locale, "材质", "Material"),
                selected,
                &[
                    ("0", l(locale, "无模糊", "No Blur")),
                    ("20", l(locale, "模糊", "Blur")),
                ],
                model,
                actions,
                move |v, w, cx| {
                    if let Some(cb) = &callback {
                        cb(tone, "material.cardBlur".into(), format!("{v}px"), w, cx)
                    }
                },
            ))
        }
        AppearancePartId::Material => first.child(mode(
            "background",
            l(locale, "背景", "Background"),
            modes
                .appearance
                .as_ref()
                .and_then(|m| m.background_treatment)
                .unwrap_or_default()
                .as_str(),
            &[
                ("solid", l(locale, "实色", "Solid")),
                ("gradient", l(locale, "双色渐变", "Gradient")),
                ("cover-blur", l(locale, "封面模糊", "Cover Blur")),
                ("image", l(locale, "本地图片", "Local Image")),
            ],
            model,
            actions,
            |m, v| {
                m.appearance
                    .get_or_insert_with(Default::default)
                    .background_treatment = ThemeBackgroundTreatment::from_str_option(v)
            },
        )),
        AppearancePartId::PlayerPage => first.flex_nowrap().child(player(model, actions, locale)),
        _ => first.child(popup_button(
            "appearance-context-material",
            if part == AppearancePartId::GlobalFont {
                l(locale, "字体参数", "Font Settings")
            } else {
                l(locale, "材质参数", "Material")
            },
            "context-more",
            model,
            actions,
        )),
    };
    first = first.child(popup_button(
        "appearance-context-more",
        l(locale, "更多 ⌄", "More ⌄"),
        "context-more",
        model,
        actions,
    ));
    if layer_only {
        first = first.child(popup_button(
            "appearance-context-layer",
            if part == AppearancePartId::Controls {
                l(locale, "颜色与效果", "Colors & Effects")
            } else {
                l(locale, "背景皮肤", "Skin & Backdrop")
            },
            "context-layer",
            model,
            actions,
        ));
    }
    let width = if layer_only {
        250.
    } else if part == AppearancePartId::PlayerPage {
        400.
    } else {
        360.
    };
    let mut card = div()
        .id(format!("{id}-context-inspector"))
        .w(px(width))
        .max_h(px(540.))
        .overflow_y_scroll()
        .p(px(12.))
        .rounded(px(10.))
        .bg(pal.card_bg)
        .text_color(pal.fg)
        .text_size(px(14.))
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(first);
    let mut secondary = div().flex().items_center().gap(px(16.));
    let has_icons = matches!(
        part,
        AppearancePartId::Navigation | AppearancePartId::Material | AppearancePartId::PlayerBar
    );
    if has_icons {
        let callback = actions.on_select_domain.clone();
        let open = actions.on_toggle_dropdown.clone();
        secondary = secondary.child(
            BohrButton::new("appearance-context-icons", l(locale, "图标", "Icons"))
                .variant(BohrButtonVariant::Ghost)
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, cx| {
                    if let Some(cb) = &callback {
                        cb(ThemeStudioDomain::Navigation, w, cx)
                    }
                    if let Some(cb) = &open {
                        cb(Some("context-more".into()), w, cx)
                    }
                }),
        );
    }
    if part.meta().layer_scope.is_some() && !layer_only {
        secondary = secondary.child(popup_button(
            "appearance-context-layer",
            if part == AppearancePartId::Controls {
                l(locale, "颜色与效果", "Colors & Effects")
            } else {
                l(locale, "背景皮肤", "Skin & Backdrop")
            },
            "context-layer",
            model,
            actions,
        ));
    }
    if has_icons || (part.meta().layer_scope.is_some() && !layer_only) {
        card = card.child(secondary);
    }
    card = match part {
        AppearancePartId::Material => card.child(numeric(
            "background.overlayOpacity",
            l(locale, "遮罩浓度", "Overlay Opacity"),
            0.,
            100.,
            1.,
            "%",
            model,
            actions,
        )),
        AppearancePartId::Card => card.child(numeric(
            "material.cardBlur",
            l(locale, "背景模糊", "Card Blur"),
            0.,
            40.,
            1.,
            "px",
            model,
            actions,
        )),
        AppearancePartId::GlobalFont => card.child(numeric(
            "typography.bodySize",
            l(locale, "正文字号", "Body Size"),
            10.,
            24.,
            1.,
            "px",
            model,
            actions,
        )),
        AppearancePartId::Navigation
        | AppearancePartId::PlayerBar
        | AppearancePartId::PlayerPage => {
            let callback = actions.on_set_token.clone();
            let rgba: gpui::Rgba = color.into();
            let alpha = (rgba.a * 100.) as f64;
            card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(l(locale, "底色不透明度", "Fill Opacity"))
                    .child(
                        div().flex_1().child(
                            BohrSlider::new("appearance-context-opacity", alpha, 0., 100.)
                                .colors(pal.fg_muted, pal.fg_muted.opacity(0.18), pal.fg_muted)
                                .on_change(move |v, _, w, cx| {
                                    if let Some(cb) = &callback {
                                        cb(
                                            tone,
                                            color_token.into(),
                                            format!(
                                                "rgba({}, {}, {}, {})",
                                                (rgba.r * 255.).round(),
                                                (rgba.g * 255.).round(),
                                                (rgba.b * 255.).round(),
                                                v / 100.
                                            ),
                                            w,
                                            cx,
                                        )
                                    }
                                }),
                        ),
                    )
                    .child(format!("{alpha:.0} %")),
            )
        }
        _ => card,
    };
    if model.open_dropdown.as_deref() == Some("context-color") {
        let callback = actions.on_set_token.clone();
        let value = token_value(model, color_token);
        let mut swatches = div().flex().flex_wrap().gap(px(7.));
        let palette = if part == AppearancePartId::AppearanceTheme {
            theme_accent_palettes(tone)
        } else {
            theme_background_palettes(tone)
        };
        for entry in palette {
            let cb = callback.clone();
            let value = entry.value.to_string();
            swatches = swatches.child(
                div()
                    .id(format!("appearance-color-{}", entry.id))
                    .size(px(28.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(pal.fg_muted)
                    .bg(crate::theme_cx::parse_css_color(entry.value).unwrap_or(pal.bg))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                        if let Some(cb) = &cb {
                            cb(tone, color_token.into(), value.clone(), w, cx)
                        }
                    }),
            );
        }
        card = card.child(swatches).child(
            BohrInput::new("appearance-context-color-input", value)
                .placeholder(l(locale, "#RRGGBB 或 rgba()", "#RRGGBB or rgba()"))
                .commit_on_blur()
                .on_submit(move |value, w, cx| {
                    if let Some(cb) = &callback {
                        cb(tone, color_token.into(), value.trim().into(), w, cx)
                    }
                }),
        );
    }
    if model.open_dropdown.as_deref() == Some("context-layer") {
        if let Some(scope) = part.meta().layer_scope {
            card = card.child(super::adjust_inspector::render_layer_scope_panel(
                id,
                scope,
                if tone == ThemeTone::Dark {
                    AppearanceLayerTone::Dark
                } else {
                    AppearanceLayerTone::Light
                },
                model,
                actions,
                pal,
                locale,
                div().flex().flex_col().gap(px(10.)),
            ));
        }
    }
    card
}

fn player_numeric(
    token: &'static str,
    label: &str,
    min: f64,
    max: f64,
    step: f64,
    suffix: &str,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
) -> Div {
    let raw = token_value(model, token);
    let value = crate::theme_cx::parse_css_number(&raw).map_or(min, |v| v.0 as f64);
    let tone = model.tone;
    let callback = actions.on_set_token.clone();
    let direct = callback.clone();
    let suffix = suffix.to_string();
    let slider_suffix = suffix.clone();
    let neutral: Hsla = if tone == ThemeTone::Dark {
        rgb(0x9ca9ba).into()
    } else {
        rgb(0x47596e).into()
    };
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(0.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(0.))
                .child(label.to_string())
                .child(
                    div().w(px(126.)).child(
                        BohrSlider::new(format!("context-{token}"), value, min, max)
                            .colors(neutral, neutral.opacity(0.18), neutral)
                            .step(step)
                            .on_change(move |value, _, w, cx| {
                                if let Some(cb) = &callback {
                                    cb(tone, token.into(), format!("{value}{slider_suffix}"), w, cx)
                                }
                            }),
                    ),
                ),
        )
        .child(
            EditableRangeValue::new(format!("context-value-{token}"), value, min, max)
                .step(step)
                .suffix(suffix.clone())
                .on_change(move |value, w, cx| {
                    if let Some(cb) = &direct {
                        cb(tone, token.into(), format!("{value}{suffix}"), w, cx)
                    }
                }),
        )
}

fn player(
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    locale: UiLocale,
) -> Div {
    let modes = &model.studio_modes;
    let target = model.player_preview_target.as_str();
    let mut tabs = div().flex().gap(px(4.));
    for (key, zh, en) in [
        ("stage", "背景", "Stage"),
        ("cover", "封面", "Cover"),
        ("lyrics", "歌词", "Lyrics"),
    ] {
        let callback = actions.on_select_player_target.clone();
        tabs = tabs.child(
            BohrButton::new(format!("appearance-player-{key}"), l(locale, zh, en))
                .variant(if target == key {
                    BohrButtonVariant::Secondary
                } else {
                    BohrButtonVariant::Ghost
                })
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, cx| {
                    if let Some(cb) = &callback {
                        cb(key.into(), w, cx)
                    }
                }),
        );
    }
    let mut content = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.))
        .child(tabs);
    if target == "lyrics" {
        return content
            .child(mode(
                "lyric-align",
                l(locale, "对齐", "Align"),
                modes
                    .player
                    .as_ref()
                    .and_then(|m| m.lyrics_align)
                    .unwrap_or_default()
                    .as_str(),
                &[
                    ("follow", l(locale, "跟随标题", "Follow Header")),
                    ("left", l(locale, "左对齐", "Left")),
                    ("center", l(locale, "居中", "Center")),
                    ("right", l(locale, "右对齐", "Right")),
                ],
                model,
                actions,
                |m, v| {
                    m.player.get_or_insert_with(Default::default).lyrics_align =
                        ThemePlayerLyricsAlign::from_str_option(v)
                },
            ))
            .child(mode(
                "lyric-highlight",
                l(locale, "高亮", "Highlight"),
                modes
                    .player
                    .as_ref()
                    .and_then(|m| m.lyric_highlight)
                    .unwrap_or_default()
                    .as_str(),
                &[
                    ("glow", l(locale, "柔和发光", "Soft Glow")),
                    ("surface", l(locale, "底面卡片", "Surface Pill")),
                    ("minimal", l(locale, "极简文字", "Minimal Text")),
                ],
                model,
                actions,
                |m, v| {
                    m.player
                        .get_or_insert_with(Default::default)
                        .lyric_highlight = ThemePlayerLyricHighlight::from_str_option(v)
                },
            ))
            .child(player_numeric(
                "playback.stage.span",
                l(locale, "歌词宽度", "Lyrics Span"),
                520.,
                1120.,
                10.,
                "px",
                model,
                actions,
            ))
            .child(player_numeric(
                "playback.lyrics.density",
                l(locale, "歌词行距", "Line Gap"),
                4.,
                28.,
                1.,
                "px",
                model,
                actions,
            ))
            .child(player_numeric(
                "playback.lyrics.inactiveOpacity",
                l(locale, "未唱透明", "Inactive Alpha"),
                20.,
                95.,
                5.,
                "%",
                model,
                actions,
            ));
    }
    if target == "stage" {
        let pick = actions.on_open_background_customizer.clone();
        content = content
            .child(mode(
                "player-background",
                l(locale, "背景", "Backdrop"),
                modes
                    .player
                    .as_ref()
                    .and_then(|m| m.backdrop)
                    .unwrap_or_default()
                    .as_str(),
                &[
                    (
                        "follow",
                        l(locale, "默认（跟随播放设置）", "Default (Follow Player)"),
                    ),
                    ("cover-blur", l(locale, "固定模糊封面", "Static Cover Blur")),
                    ("fluid", l(locale, "流体渐变光影", "Fluid Gradient")),
                    ("solid", l(locale, "纯色底色", "Solid Color")),
                    ("image", l(locale, "自选背景图片", "Custom Image")),
                ],
                model,
                actions,
                |m, v| {
                    m.player.get_or_insert_with(Default::default).backdrop =
                        ThemePlayerBackdrop::from_str_option(v)
                },
            ))
            .child(
                BohrButton::new("appearance-player-image", l(locale, "选择图片", "Choose Image"))
                    .variant(BohrButtonVariant::Ghost)
                    .size(BohrButtonSize::Sm)
                    .on_click(move |_, w, cx| {
                        if let Some(cb) = &pick {
                            cb(Some(AppBackgroundPage::Player), w, cx)
                        }
                    }),
            )
            .child(mode(
                "player-layout",
                l(locale, "布局", "Layout"),
                modes
                    .player
                    .as_ref()
                    .and_then(|m| m.layout)
                    .unwrap_or_default()
                    .as_str(),
                &[
                    ("standard", l(locale, "标准", "Standard")),
                    ("full-cover", l(locale, "全封面", "Full Cover")),
                    ("lyrics-focus", l(locale, "歌词聚焦", "Lyrics Focus")),
                    ("split", l(locale, "桌面双栏", "Split Columns")),
                    ("minimal", l(locale, "极简", "Minimal")),
                ],
                model,
                actions,
                |m, v| {
                    m.player.get_or_insert_with(Default::default).layout =
                        ThemePlayerLayout::from_str_option(v)
                },
            ));
    }
    content
        .child(mode(
            "player-frame",
            l(locale, "外框", "Frame"),
            modes
                .artwork
                .as_ref()
                .and_then(|m| m.frame)
                .unwrap_or_default()
                .as_str(),
            &[
                ("borderless", l(locale, "无边框", "Borderless")),
                ("subtle-ring", l(locale, "细描边", "Subtle Ring")),
                ("glass-frame", l(locale, "玻璃画框", "Glass Frame")),
                ("vinyl", l(locale, "黑胶唱盘", "Vinyl Disc")),
                ("polaroid", l(locale, "拍立得画框", "Polaroid")),
            ],
            model,
            actions,
            |m, v| {
                m.artwork.get_or_insert_with(Default::default).frame =
                    ThemeArtworkFrame::from_str_option(v)
            },
        ))
        .child(player_numeric(
            "playback.cover.scale",
            l(locale, "封面比例", "Cover Scale"),
            60.,
            115.,
            1.,
            "%",
            model,
            actions,
        ))
        .when(target == "cover", |content| {
            content.child(player_numeric(
                "playback.cover.radius",
                l(locale, "封面圆角", "Cover Radius"),
                0.,
                40.,
                1.,
                "px",
                model,
                actions,
            ))
        })
        .child(player_numeric(
            "playback.stage.spread",
            l(locale, "栏间距", "Column Gap"),
            16.,
            96.,
            2.,
            "px",
            model,
            actions,
        ))
}
