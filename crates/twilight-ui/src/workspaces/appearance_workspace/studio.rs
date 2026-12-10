//! Theme Studio tab inspector (`10` domains: Presets, Personalization, Shell, Navigation + 62 icons,
//! Library, Typography + .woff2, Player + 5 layouts + 13 visibility slots, Windows, Motion, Advanced 168 tokens + WCAG).

use super::super::{
    WorkspacePalette, badge_pill, labeled_slider_row, labeled_switch_row, section_heading,
};
use super::model::{
    ALL_STUDIO_DOMAINS, AppearanceWorkspaceActions, AppearanceWorkspaceModel,
    AppearanceWorkspaceTab, ThemeStudioDomain, builtin_preset_source_key,
    matches_builtin_preset_key,
};
use crate::audit;
use crate::controls::{BohrButton, BohrButtonSize, BohrButtonVariant, BohrInput, SearchField};
use crate::locale::{ActiveLocaleState, UiLocale, l};
use crate::theme_cx::parse_css_color;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, ElementId, FontWeight, InteractiveElement as _, MouseButton, ParentElement, SharedString,
    StatefulInteractiveElement as _, Styled, Window, canvas, div, px,
};
use twilight_theme::{
    BUILT_IN_THEME_FONTS, BUILT_IN_THEME_PRESETS, ContrastGuardMode, THEME_ACCENT_PALETTE_DARK,
    THEME_ACCENT_PALETTE_PURE_WHITE, THEME_BACKGROUND_PALETTE_DARK,
    THEME_BACKGROUND_PALETTE_PURE_WHITE, THEME_ICON_SLOT_REGISTRY, THEME_TOKEN_DEFINITIONS,
    THEME_VISIBILITY_SLOT_IDS, ThemeAppearanceAccentSource, ThemeArtworkFrame, ThemeArtworkShadow,
    ThemeArtworkSpin, ThemeArtworkTransition, ThemeBackgroundTreatment, ThemeEffectsMode,
    ThemeIconFamily, ThemeIconScale, ThemeLibraryDensity, ThemeLibrarySelection,
    ThemeLibraryTitleOverlay, ThemeLyricAccent, ThemeNavigationLogo, ThemeNavigationStyle,
    ThemePlayerBackdrop, ThemePlayerControls, ThemePlayerLayout, ThemePlayerLyricHighlight,
    ThemePlayerLyricsAlign, ThemePlayerProgressStyle, ThemePlayerStageAlign, ThemePlayerTimeStyle,
    ThemePlayerTitleAlign, ThemeTitleCase, ThemeTitleColorStyle, ThemeTone, ThemeToneScheduling,
    ThemeVisibilitySlotId,
};

pub(crate) fn render_studio_inspector(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    _window: &mut Window,
    cx: &mut App,
) -> Option<gpui::Stateful<gpui::Div>> {
    if model.active_tab != AppearanceWorkspaceTab::Studio
        || (model.active_part.canonical() == super::model::AppearancePartId::Overview
            && model.open_dropdown.as_deref() != Some("studio-properties"))
    {
        return None;
    }

    let locale = ActiveLocaleState::current(cx);

    if !matches!(
        model.open_dropdown.as_deref(),
        Some("studio-properties" | "context-more")
    ) {
        return Some(super::context::render(id, model, actions, pal, locale));
    }

    let mut domain_tabs = div().flex().flex_wrap().gap(px(4.0));
    for &dom in ALL_STUDIO_DOMAINS {
        let active = model.studio_domain == dom;
        let cb = actions.on_select_domain.clone();
        domain_tabs = domain_tabs.child(
            BohrButton::new(
                format!("{id}-studio-dom-{}", dom.as_str()),
                dom.localized_label(locale),
            )
                .variant(if active {
                    BohrButtonVariant::Primary
                } else {
                    BohrButtonVariant::Ghost
                })
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &cb {
                        cb(dom, w, a);
                    }
                }),
        );
    }

    let content = match model.studio_domain {
        ThemeStudioDomain::Presets => render_presets_domain(id, model, actions, pal, locale),
        ThemeStudioDomain::Personalization => {
            render_personalization_domain(id, model, actions, pal, locale)
        }
        ThemeStudioDomain::Shell => render_shell_domain(id, model, actions, pal, locale),
        ThemeStudioDomain::Navigation => render_navigation_domain(id, model, actions, pal, locale),
        ThemeStudioDomain::Library => render_library_domain(id, model, actions, pal, locale),
        ThemeStudioDomain::Typography => {
            render_typography_domain(id, model, actions, pal, locale)
        }
        ThemeStudioDomain::Player => render_player_domain(id, model, actions, pal, locale),
        ThemeStudioDomain::Windows => render_windows_domain(id, model, actions, pal, locale),
        ThemeStudioDomain::Motion => render_motion_domain(id, model, actions, pal, locale),
        ThemeStudioDomain::Advanced => render_advanced_domain(id, model, actions, pal, locale),
    };

    let is_readonly_preset = !model.selected_preset_id.starts_with("profile:");
    let on_fork = actions.on_duplicate_profile.clone();
    let close = actions.on_toggle_dropdown.clone();

    let mut card = div()
        .id(ElementId::Name(SharedString::from(format!(
            "{id}-studio-inspector"
        ))))
        .relative()
        .w(px(380.0))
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
                        .text_size(px(14.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(pal.fg)
                        .child(model.active_part.meta().localized_label(locale)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(badge_pill(
                            if model.tone == ThemeTone::Dark {
                                l(locale, "Dark 态", "Dark")
                            } else {
                                l(locale, "PureWhite 态", "PureWhite")
                            },
                            pal.primary,
                            pal.primary_soft,
                        ))
                        .child(
                            BohrButton::new(
                                "appearance-context-close",
                                l(locale, "收起", "Collapse"),
                            )
                                .variant(BohrButtonVariant::Ghost)
                                .size(BohrButtonSize::Sm)
                                .on_click(move |_, w, cx| {
                                    if let Some(cb) = &close {
                                        cb(None, w, cx)
                                    }
                                }),
                        ),
                ),
        )
        .when(
            is_readonly_preset && model.open_dropdown.as_deref() == Some("studio-properties"),
            |d| {
                d.child(
                    div()
                        .p(px(10.0))
                        .rounded(px(10.0))
                        .bg(pal.primary_soft)
                        .border_1()
                        .border_color(pal.primary.opacity(0.35))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(11.0))
                                .text_color(pal.fg)
                                .child(l(
                                    locale,
                                    "当前为只读预设：可实时预览修改，保存时将自动生成个人副本",
                                    "Read-only preset: preview live edits and auto-fork on save",
                                )),
                        )
                        .child(
                            BohrButton::new(
                                format!("{id}-studio-start-custom"),
                                l(locale, "开始自定义", "Customize"),
                            )
                                .variant(BohrButtonVariant::Primary)
                                .size(BohrButtonSize::Sm)
                                .on_click(move |_, w, a| {
                                    if let Some(cb) = &on_fork {
                                        cb(w, a);
                                    }
                                }),
                        ),
                )
            },
        )
        .when(
            model.open_dropdown.as_deref() == Some("studio-properties"),
            |d| d.child(domain_tabs),
        )
        .child(content);

    card = card.child(
        canvas(
            |b, _, _| b,
            |b, _, _, app| {
                audit::record("appearance-studio-inspector".into(), vec![b], app);
            },
        )
        .absolute()
        .inset_0(),
    );
    Some(card)
}

fn render_presets_domain(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
) -> gpui::Div {
    let mut preset_list = div().flex().flex_wrap().gap(px(6.0));
    for spec in BUILT_IN_THEME_PRESETS.iter() {
        let key = builtin_preset_source_key(&spec.id);
        let active = matches_builtin_preset_key(&model.selected_preset_id, &spec.id);
        let cb = actions.on_select_preset.clone();
        preset_list = preset_list.child(
            BohrButton::new(format!("{id}-st-preset-{}", spec.id), spec.name.clone())
                .variant(if active {
                    BohrButtonVariant::Primary
                } else {
                    BohrButtonVariant::Secondary
                })
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &cb {
                        cb(key.clone(), w, a);
                    }
                }),
        );
    }

    let mut profile_list = div().flex().flex_col().gap(px(6.0));
    for prof in &model.user_profiles {
        let key = format!("profile:{}", prof.id);
        let active = model.selected_preset_id == key;
        let on_sel = actions.on_select_preset.clone();
        let on_del = actions.on_delete_profile.clone();
        let del_id = prof.id.clone();
        profile_list = profile_list.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .p(px(6.0))
                .rounded(px(8.0))
                .bg(if active {
                    pal.primary_soft
                } else {
                    pal.hover_bg
                })
                .child(
                    BohrButton::new(format!("{id}-st-prof-{}", prof.id), prof.name.clone())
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
                )
                .child(
                    BohrButton::new(
                        format!("{id}-st-prof-del-{}", prof.id),
                        l(locale, "删除", "Delete"),
                    )
                        .variant(BohrButtonVariant::Ghost)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_del {
                                cb(del_id.clone(), w, a);
                            }
                        }),
                ),
        );
    }

    let mut history_list = div().flex().flex_col().gap(px(4.0));
    for entry in &model.profile_history {
        let on_restore = actions.on_restore_history.clone();
        let idx = entry.index;
        history_list = history_list.child(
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
                        .text_size(px(11.0))
                        .text_color(pal.fg_muted)
                        .child(if locale == UiLocale::ZhCn {
                            format!("{} · {} 个令牌", entry.saved_at, entry.override_count)
                        } else {
                            format!("{} · {} tokens", entry.saved_at, entry.override_count)
                        }),
                )
                .child(
                    BohrButton::new(format!("{id}-st-hist-{idx}"), l(locale, "恢复", "Restore"))
                        .variant(BohrButtonVariant::Ghost)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_restore {
                                cb(idx, w, a);
                            }
                        }),
                ),
        );
    }

    let on_create = actions.on_create_profile.clone();
    let on_dup = actions.on_duplicate_profile.clone();
    let on_imp = actions.on_import_theme.clone();
    let on_exp = actions.on_export_tetheme.clone();

    let is_readonly_preset = !model.selected_preset_id.starts_with("profile:");
    let editable_prof_id = (!is_readonly_preset)
        .then(|| model.selected_profile.as_ref().map(|p| p.id.clone()))
        .flatten();
    let selected_prof_name = model
        .selected_profile
        .as_ref()
        .map(|p| p.name.clone())
        .unwrap_or_default();
    let selected_prof_desc = model
        .selected_profile
        .as_ref()
        .map(|p| p.description.clone())
        .unwrap_or_default();
    let on_rename = actions.on_rename_profile.clone();

    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(section_heading(
            l(locale, "7 款内置主题预设", "7 Built-in Theme Presets"),
            "",
            pal,
        ))
        .child(preset_list)
        .child(section_heading(
            l(locale, "用户主题方案", "User Theme Profiles"),
            "",
            pal,
        ))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.0))
                .child(
                    BohrButton::new(
                        format!("{id}-st-new-prof"),
                        l(locale, "+ 新建方案", "+ New Profile"),
                    )
                        .variant(BohrButtonVariant::Primary)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_create {
                                cb(
                                    l(locale, "新建个人主题", "New Personal Theme").into(),
                                    w,
                                    a,
                                );
                            }
                        }),
                )
                .child(
                    BohrButton::new(
                        format!("{id}-st-dup-prof"),
                        l(locale, "复制当前", "Duplicate"),
                    )
                        .variant(BohrButtonVariant::Secondary)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_dup {
                                cb(w, a);
                            }
                        }),
                )
                .child(
                    BohrButton::new(
                        format!("{id}-st-import"),
                        l(locale, "导入 .tetheme/.tep", "Import .tetheme/.tep"),
                    )
                        .variant(BohrButtonVariant::Ghost)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_imp {
                                cb(w, a);
                            }
                        }),
                )
                .child(
                    BohrButton::new(
                        format!("{id}-st-export"),
                        l(locale, "导出 .tetheme", "Export .tetheme"),
                    )
                        .variant(BohrButtonVariant::Ghost)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_exp {
                                cb(w, a);
                            }
                        }),
                ),
        )
        .when_some(editable_prof_id, |d, pid| {
            let pid_name = pid.clone();
            let desc_keep = selected_prof_desc.clone();
            d.child(
                BohrInput::new(format!("{id}-st-prof-rename"), selected_prof_name)
                    .placeholder(l(locale, "方案名称", "Profile Name"))
                    .commit_on_blur()
                    .on_submit(move |val, w, a| {
                        if let Some(cb) = &on_rename {
                            cb(pid_name.clone(), val.trim().to_string(), w, a);
                        }
                    }),
            )
            .when(!desc_keep.is_empty(), |x| {
                x.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(pal.fg_muted)
                        .child(desc_keep),
                )
            })
        })
        .child(profile_list)
        .when(!model.profile_history.is_empty(), |d| {
            d.child(section_heading(
                l(locale, "最近 8 次保存历史", "Last 8 Saved Snapshots"),
                "",
                pal,
            ))
            .child(history_list)
        })
}

fn render_personalization_domain(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
) -> gpui::Div {
    let tone = model.tone;
    let is_dark = tone == ThemeTone::Dark;
    let accent_pal = if is_dark {
        THEME_ACCENT_PALETTE_DARK
    } else {
        THEME_ACCENT_PALETTE_PURE_WHITE
    };
    let bg_pal = if is_dark {
        THEME_BACKGROUND_PALETTE_DARK
    } else {
        THEME_BACKGROUND_PALETTE_PURE_WHITE
    };

    let mut accent_grid = div().flex().flex_wrap().gap(px(5.0));
    for entry in accent_pal {
        let col = parse_css_color(entry.value).unwrap_or(pal.primary);
        let cb = actions.on_set_token.clone();
        accent_grid = accent_grid.child(
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "{id}-pers-acc-{}",
                    entry.id
                ))))
                .flex()
                .items_center()
                .gap(px(5.0))
                .px(px(7.0))
                .py(px(4.0))
                .rounded(px(8.0))
                .bg(pal.hover_bg)
                .border_1()
                .border_color(pal.card_border)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                    if let Some(cb) = &cb {
                        cb(tone, "color.primary.500".into(), entry.value.into(), w, a);
                    }
                })
                .child(div().w(px(12.0)).h(px(12.0)).rounded(px(999.0)).bg(col))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(pal.fg)
                        .child(entry.label),
                ),
        );
    }

    let mut bg_grid = div().flex().flex_wrap().gap(px(5.0));
    for entry in bg_pal {
        let col = parse_css_color(entry.value).unwrap_or(pal.bg);
        let cb = actions.on_set_token.clone();
        bg_grid = bg_grid.child(
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "{id}-pers-bg-{}",
                    entry.id
                ))))
                .flex()
                .items_center()
                .gap(px(5.0))
                .px(px(7.0))
                .py(px(4.0))
                .rounded(px(8.0))
                .bg(pal.hover_bg)
                .border_1()
                .border_color(pal.card_border)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                    if let Some(cb) = &cb {
                        cb(tone, "surface.app".into(), entry.value.into(), w, a);
                    }
                })
                .child(div().w(px(12.0)).h(px(12.0)).rounded(px(4.0)).bg(col))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(pal.fg)
                        .child(entry.label),
                ),
        );
    }

    let modes = &model.studio_modes;
    let cur_sched = modes
        .appearance
        .as_ref()
        .and_then(|a| a.tone_scheduling)
        .unwrap_or_default();
    let cur_accent_src = modes
        .appearance
        .as_ref()
        .and_then(|a| a.accent_source)
        .unwrap_or_default();
    let cur_bg_treat = modes
        .appearance
        .as_ref()
        .and_then(|a| a.background_treatment)
        .unwrap_or_default();

    let sched_row = mode_button_row(
        format!("{id}-pers-sched"),
        &[
            (ThemeToneScheduling::Manual, "手动切换", "Manual"),
            (ThemeToneScheduling::System, "跟随系统", "System"),
            (ThemeToneScheduling::Timed, "定时切换", "Scheduled"),
        ],
        cur_sched,
        locale,
        {
            let cb = actions.on_update_studio_modes.clone();
            let base = modes.clone();
            move |val, w, a| {
                if let Some(cb) = &cb {
                    let mut next = base.clone();
                    next.appearance
                        .get_or_insert_with(Default::default)
                        .tone_scheduling = Some(val);
                    cb(next, w, a);
                }
            }
        },
    );

    let accent_src_row = mode_button_row(
        format!("{id}-pers-asrc"),
        &[
            (
                ThemeAppearanceAccentSource::Fixed,
                "固定主色",
                "Fixed Accent",
            ),
            (
                ThemeAppearanceAccentSource::Cover,
                "封面实时取色",
                "Live Cover Accent",
            ),
        ],
        cur_accent_src,
        locale,
        {
            let cb = actions.on_update_studio_modes.clone();
            let base = modes.clone();
            move |val, w, a| {
                if let Some(cb) = &cb {
                    let mut next = base.clone();
                    next.appearance
                        .get_or_insert_with(Default::default)
                        .accent_source = Some(val);
                    cb(next, w, a);
                }
            }
        },
    );

    let treat_row = mode_button_row(
        format!("{id}-pers-bgtreat"),
        &[
            (ThemeBackgroundTreatment::Solid, "纯色", "Solid"),
            (ThemeBackgroundTreatment::Gradient, "渐变", "Gradient"),
            (
                ThemeBackgroundTreatment::CoverBlur,
                "封面模糊",
                "Cover Blur",
            ),
            (ThemeBackgroundTreatment::Image, "壁纸", "Wallpaper"),
        ],
        cur_bg_treat,
        locale,
        {
            let cb = actions.on_update_studio_modes.clone();
            let base = modes.clone();
            move |val, w, a| {
                if let Some(cb) = &cb {
                    let mut next = base.clone();
                    next.appearance
                        .get_or_insert_with(Default::default)
                        .background_treatment = Some(val);
                    cb(next, w, a);
                }
            }
        },
    );

    let sched = model.studio_tone_schedule;
    let on_sched_light = actions.on_update_tone_schedule.clone();
    let on_sched_dark = actions.on_update_tone_schedule.clone();
    let fmt_hhmm = |mins: u16| format!("{:02}:{:02}", mins / 60, mins % 60);
    let parse_hhmm = |s: &str, fallback: u16| -> u16 {
        let mut parts = s.trim().split(':');
        if let (Some(h), Some(m)) = (parts.next(), parts.next()) {
            if let (Ok(hh), Ok(mm)) = (h.parse::<u16>(), m.parse::<u16>()) {
                if hh < 24 && mm < 60 {
                    return hh * 60 + mm;
                }
            }
        }
        fallback
    };

    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(section_heading(
            l(locale, "色调调度与强调色源", "Tone Schedule & Accent Source"),
            "",
            pal,
        ))
        .child(sched_row)
        .when(cur_sched == ThemeToneScheduling::Timed, |d| {
            d.child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        BohrInput::new(
                            format!("{id}-sched-l"),
                            fmt_hhmm(sched.light_start_minutes),
                        )
                        .placeholder("07:00")
                        .commit_on_blur()
                        .on_submit(move |v, w, a| {
                            if let Some(cb) = &on_sched_light {
                                let mut n = sched;
                                n.light_start_minutes = parse_hhmm(v, sched.light_start_minutes);
                                cb(n, w, a);
                            }
                        }),
                    )
                    .child(
                        BohrInput::new(format!("{id}-sched-d"), fmt_hhmm(sched.dark_start_minutes))
                            .placeholder("19:00")
                            .commit_on_blur()
                            .on_submit(move |v, w, a| {
                                if let Some(cb) = &on_sched_dark {
                                    let mut n = sched;
                                    n.dark_start_minutes = parse_hhmm(v, sched.dark_start_minutes);
                                    cb(n, w, a);
                                }
                            }),
                    ),
            )
        })
        .child(accent_src_row)
        .child(treat_row)
        .child(section_heading(
            l(locale, "16 色主题主色盘", "16-Color Accent Palette"),
            "",
            pal,
        ))
        .child(accent_grid)
        .child(section_heading(
            l(locale, "16 色底板背景盘", "16-Color Background Palette"),
            "",
            pal,
        ))
        .child(bg_grid)
}

fn render_shell_domain(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
) -> gpui::Div {
    let tone = model.tone;
    let mut rows = div().flex().flex_col().gap(px(8.0));
    for (tok_id, zh, en) in [
        ("surface.card", "卡片背景 (surface.card)", "Card Surface (surface.card)"),
        (
            "surface.cardBorder",
            "卡片边框 (surface.cardBorder)",
            "Card Border (surface.cardBorder)",
        ),
        (
            "shape.globalRadius",
            "全局圆角 (shape.globalRadius)",
            "Global Radius (shape.globalRadius)",
        ),
        (
            "shape.cardRadius",
            "卡片圆角 (shape.cardRadius)",
            "Card Radius (shape.cardRadius)",
        ),
        (
            "shape.dialogRadius",
            "弹窗圆角 (shape.dialogRadius)",
            "Dialog Radius (shape.dialogRadius)",
        ),
        (
            "material.glass",
            "玻璃底色 (material.glass)",
            "Glass Fill (material.glass)",
        ),
        (
            "material.glassBorder",
            "玻璃描边 (material.glassBorder)",
            "Glass Border (material.glassBorder)",
        ),
    ] {
        rows = rows.child(token_inline_editor(
            id,
            tone,
            tok_id,
            l(locale, zh, en),
            model,
            actions,
            pal,
            locale,
        ));
    }
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(section_heading(
            l(locale, "窗口外壳、圆角与玻璃表面", "Shell, Radius & Glass Surface"),
            "",
            pal,
        ))
        .child(rows)
}

fn render_navigation_domain(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
) -> gpui::Div {
    let modes = &model.studio_modes;
    let nav_style = modes
        .navigation
        .as_ref()
        .and_then(|n| n.style)
        .unwrap_or_default();
    let icon_scale = modes
        .navigation
        .as_ref()
        .and_then(|n| n.icon_scale)
        .unwrap_or_default();
    let nav_logo = modes
        .navigation
        .as_ref()
        .and_then(|n| n.logo)
        .unwrap_or_default();
    let icon_family = modes
        .icons
        .as_ref()
        .and_then(|i| i.family)
        .unwrap_or_default();

    let style_row = mode_button_row(
        format!("{id}-nav-style"),
        &[
            (ThemeNavigationStyle::Expanded, "展开侧栏", "Expanded"),
            (ThemeNavigationStyle::Compact, "紧凑侧栏", "Compact"),
            (ThemeNavigationStyle::Rail, "极简轨道", "Rail"),
        ],
        nav_style,
        locale,
        {
            let cb = actions.on_update_studio_modes.clone();
            let base = modes.clone();
            move |val, w, a| {
                if let Some(cb) = &cb {
                    let mut n = base.clone();
                    n.navigation.get_or_insert_with(Default::default).style = Some(val);
                    cb(n, w, a);
                }
            }
        },
    );

    let scale_row = mode_button_row(
        format!("{id}-nav-iscale"),
        &[
            (ThemeIconScale::Sm, "小图标", "Small"),
            (ThemeIconScale::Md, "标准", "Standard"),
            (ThemeIconScale::Lg, "大图标", "Large"),
        ],
        icon_scale,
        locale,
        {
            let cb = actions.on_update_studio_modes.clone();
            let base = modes.clone();
            move |val, w, a| {
                if let Some(cb) = &cb {
                    let mut n = base.clone();
                    n.navigation.get_or_insert_with(Default::default).icon_scale = Some(val);
                    cb(n, w, a);
                }
            }
        },
    );

    let logo_row = mode_button_row(
        format!("{id}-nav-logo"),
        &[
            (ThemeNavigationLogo::Show, "显示 Logo", "Show Logo"),
            (ThemeNavigationLogo::Hide, "隐藏 Logo", "Hide Logo"),
        ],
        nav_logo,
        locale,
        {
            let cb = actions.on_update_studio_modes.clone();
            let base = modes.clone();
            move |val, w, a| {
                if let Some(cb) = &cb {
                    let mut n = base.clone();
                    n.navigation.get_or_insert_with(Default::default).logo = Some(val);
                    cb(n, w, a);
                }
            }
        },
    );

    let fam_row = mode_button_row(
        format!("{id}-icon-fam"),
        &[
            (ThemeIconFamily::Outline, "线性 Outline", "Outline"),
            (ThemeIconFamily::Rounded, "粗圆 Rounded", "Rounded"),
            (ThemeIconFamily::Filled, "填充 Filled", "Filled"),
        ],
        icon_family,
        locale,
        {
            let cb = actions.on_update_studio_modes.clone();
            let base = modes.clone();
            move |val, w, a| {
                if let Some(cb) = &cb {
                    let mut n = base.clone();
                    n.icons.get_or_insert_with(Default::default).family = Some(val);
                    cb(n, w, a);
                }
            }
        },
    );

    let q = model.studio_icon_search.to_ascii_lowercase();
    let mut icon_rows = div().flex().flex_col().gap(px(4.0));
    let mut matched = 0usize;
    for info in THEME_ICON_SLOT_REGISTRY {
        if !q.is_empty()
            && !info.id.to_ascii_lowercase().contains(&q)
            && !info.label.to_ascii_lowercase().contains(&q)
        {
            continue;
        }
        matched += 1;
        if matched > 24 && q.is_empty() {
            continue;
        }
        let bound = model.studio_icon_bindings.get(&info.slot);
        let on_pick = actions.on_pick_icon_asset.clone();
        let on_clear = actions.on_clear_icon_asset.clone();
        let slot = info.slot;
        icon_rows = icon_rows.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.0))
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
                        .child(format!("{} ({})", info.label, info.id)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .when_some(bound.cloned(), |d, _| {
                            let cb_clr = on_clear.clone();
                            d.child(
                                BohrButton::new(
                                    format!("{id}-icon-clr-{}", info.id),
                                    l(locale, "还原", "Reset"),
                                )
                                    .variant(BohrButtonVariant::Ghost)
                                    .size(BohrButtonSize::Sm)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &cb_clr {
                                            cb(slot, w, a);
                                        }
                                    }),
                            )
                        })
                        .child(
                            BohrButton::new(
                                format!("{id}-icon-pick-{}", info.id),
                                l(locale, "绑定图片", "Bind Image"),
                            )
                                .variant(BohrButtonVariant::Secondary)
                                .size(BohrButtonSize::Sm)
                                .on_click(move |_, w, a| {
                                    if let Some(cb) = &on_pick {
                                        cb(slot, w, a);
                                    }
                                }),
                        ),
                ),
        );
    }

    let on_search = actions.on_search_icons.clone();

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(section_heading(
            l(locale, "导航栏风格与图标体系", "Navigation Style & Icon System"),
            "",
            pal,
        ))
        .child(style_row)
        .child(scale_row)
        .child(logo_row)
        .child(fam_row)
        .child(section_heading(
            if locale == UiLocale::ZhCn {
                format!(
                    "62 个图标槽位绑定 (共 {} 项)",
                    THEME_ICON_SLOT_REGISTRY.len()
                )
            } else {
                format!("62 Icon Slot Bindings ({} total)", THEME_ICON_SLOT_REGISTRY.len())
            },
            "",
            pal,
        ))
        .child(
            SearchField::new(
                format!("{id}-icon-search"),
                model.studio_icon_search.clone(),
            )
            .placeholder(l(
                locale,
                "搜索 62 个图标槽位 (如 play / home)...",
                "Search 62 icon slots (e.g. play / home)...",
            ))
            .on_change(move |v, w, a| {
                if let Some(cb) = &on_search {
                    cb(v, w, a);
                }
            }),
        )
        .child(icon_rows)
}

fn render_library_domain(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
) -> gpui::Div {
    let modes = &model.studio_modes;
    let density = modes
        .library
        .as_ref()
        .and_then(|l| l.density)
        .unwrap_or_default();
    let sel = modes
        .library
        .as_ref()
        .and_then(|l| l.selection)
        .unwrap_or_default();
    let overlay = modes
        .library
        .as_ref()
        .and_then(|l| l.title_overlay)
        .unwrap_or_default();

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(section_heading(
            l(locale, "媒体库与歌曲列表样式", "Library & Track List Style"),
            "",
            pal,
        ))
        .child(mode_button_row(
            format!("{id}-lib-dens"),
            &[
                (ThemeLibraryDensity::Comfortable, "舒适行高", "Comfortable"),
                (ThemeLibraryDensity::Compact, "紧凑行高", "Compact"),
            ],
            density,
            locale,
            {
                let cb = actions.on_update_studio_modes.clone();
                let base = modes.clone();
                move |val, w, a| {
                    if let Some(cb) = &cb {
                        let mut n = base.clone();
                        n.library.get_or_insert_with(Default::default).density = Some(val);
                        cb(n, w, a);
                    }
                }
            },
        ))
        .child(mode_button_row(
            format!("{id}-lib-sel"),
            &[
                (ThemeLibrarySelection::Fill, "高亮填充选中", "Fill Selection"),
                (ThemeLibrarySelection::Stroke, "描边轮廓选中", "Outline Selection"),
            ],
            sel,
            locale,
            {
                let cb = actions.on_update_studio_modes.clone();
                let base = modes.clone();
                move |val, w, a| {
                    if let Some(cb) = &cb {
                        let mut n = base.clone();
                        n.library.get_or_insert_with(Default::default).selection = Some(val);
                        cb(n, w, a);
                    }
                }
            },
        ))
        .child(mode_button_row(
            format!("{id}-lib-ovl"),
            &[
                (ThemeLibraryTitleOverlay::Off, "标题独立下方", "Title Below"),
                (ThemeLibraryTitleOverlay::On, "标题悬浮封面", "Title Over Cover"),
            ],
            overlay,
            locale,
            {
                let cb = actions.on_update_studio_modes.clone();
                let base = modes.clone();
                move |val, w, a| {
                    if let Some(cb) = &cb {
                        let mut n = base.clone();
                        n.library.get_or_insert_with(Default::default).title_overlay = Some(val);
                        cb(n, w, a);
                    }
                }
            },
        ))
}

fn render_typography_domain(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
) -> gpui::Div {
    let tone = model.tone;
    let modes = &model.studio_modes;
    let title_case = modes
        .typography
        .as_ref()
        .and_then(|t| t.title_case)
        .unwrap_or_default();
    let lyric_accent = modes
        .typography
        .as_ref()
        .and_then(|t| t.lyric_accent)
        .unwrap_or_default();
    let title_color = modes
        .typography
        .as_ref()
        .and_then(|t| t.title_color)
        .unwrap_or_default();

    let mut font_buttons = div().flex().flex_wrap().gap(px(5.0));
    for bf in BUILT_IN_THEME_FONTS {
        let on_tok = actions.on_set_token.clone();
        font_buttons = font_buttons.child(
            BohrButton::new(format!("{id}-typo-bf-{}", bf.id), bf.label)
                .variant(BohrButtonVariant::Secondary)
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &on_tok {
                        cb(tone, "typography.sans".into(), bf.value.into(), w, a);
                    }
                }),
        );
    }

    let mut woff2_row = div().flex().flex_wrap().gap(px(5.0));
    for (slot_key, zh, en) in [
        ("sans", "导入正文字体 (.woff2)", "Import Sans Font (.woff2)"),
        (
            "display",
            "导入标题字体 (.woff2)",
            "Import Display Font (.woff2)",
        ),
        (
            "rounded",
            "导入圆体字体 (.woff2)",
            "Import Rounded Font (.woff2)",
        ),
    ] {
        let on_woff2 = actions.on_import_woff2_font.clone();
        woff2_row = woff2_row.child(
            BohrButton::new(format!("{id}-woff2-{slot_key}"), l(locale, zh, en))
                .variant(BohrButtonVariant::Ghost)
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| {
                    if let Some(cb) = &on_woff2 {
                        cb(slot_key.to_string(), w, a);
                    }
                }),
        );
    }

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(section_heading(
            l(
                locale,
                "内置主题字体库与 .woff2 导入",
                "Built-in Theme Fonts & .woff2 Import",
            ),
            "",
            pal,
        ))
        .child(font_buttons)
        .child(woff2_row)
        .child(token_inline_editor(
            id,
            tone,
            "typography.sans",
            l(
                locale,
                "正文字体栈 (typography.sans)",
                "Body Font Stack (typography.sans)",
            ),
            model,
            actions,
            pal,
            locale,
        ))
        .child(token_inline_editor(
            id,
            tone,
            "typography.display",
            l(
                locale,
                "标题字体栈 (typography.display)",
                "Display Font Stack (typography.display)",
            ),
            model,
            actions,
            pal,
            locale,
        ))
        .child(token_inline_editor(
            id,
            tone,
            "typography.rounded",
            l(
                locale,
                "圆角数字字体 (typography.rounded)",
                "Rounded Numeric Font (typography.rounded)",
            ),
            model,
            actions,
            pal,
            locale,
        ))
        .child(mode_button_row(
            format!("{id}-typo-case"),
            &[
                (ThemeTitleCase::Preserve, "保留大小写", "Preserve Case"),
                (ThemeTitleCase::Uppercase, "标题大写", "Uppercase"),
            ],
            title_case,
            locale,
            {
                let cb = actions.on_update_studio_modes.clone();
                let base = modes.clone();
                move |val, w, a| {
                    if let Some(cb) = &cb {
                        let mut n = base.clone();
                        n.typography.get_or_insert_with(Default::default).title_case = Some(val);
                        cb(n, w, a);
                    }
                }
            },
        ))
        .child(mode_button_row(
            format!("{id}-typo-lacc"),
            &[
                (ThemeLyricAccent::Off, "歌词默认高光", "Default Lyric Highlight"),
                (
                    ThemeLyricAccent::Accent,
                    "歌词随主题强调色",
                    "Accent Lyric Highlight",
                ),
            ],
            lyric_accent,
            locale,
            {
                let cb = actions.on_update_studio_modes.clone();
                let base = modes.clone();
                move |val, w, a| {
                    if let Some(cb) = &cb {
                        let mut n = base.clone();
                        n.typography
                            .get_or_insert_with(Default::default)
                            .lyric_accent = Some(val);
                        cb(n, w, a);
                    }
                }
            },
        ))
        .child(mode_button_row(
            format!("{id}-typo-tcol"),
            &[
                (ThemeTitleColorStyle::Off, "纯色标题", "Solid Title"),
                (ThemeTitleColorStyle::Track, "曲目染色", "Track Tinted"),
                (
                    ThemeTitleColorStyle::ArtistAlbum,
                    "艺术家渐变",
                    "Artist/Album Gradient",
                ),
            ],
            title_color,
            locale,
            {
                let cb = actions.on_update_studio_modes.clone();
                let base = modes.clone();
                move |val, w, a| {
                    if let Some(cb) = &cb {
                        let mut n = base.clone();
                        n.typography
                            .get_or_insert_with(Default::default)
                            .title_color = Some(val);
                        cb(n, w, a);
                    }
                }
            },
        ))
}

fn render_player_domain(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
) -> gpui::Div {
    let modes = &model.studio_modes;
    let layout = modes
        .player
        .as_ref()
        .and_then(|p| p.layout)
        .unwrap_or_default();
    let backdrop = modes
        .player
        .as_ref()
        .and_then(|p| p.backdrop)
        .unwrap_or_default();
    let controls = modes
        .player
        .as_ref()
        .and_then(|p| p.controls)
        .unwrap_or_default();
    let l_align = modes
        .player
        .as_ref()
        .and_then(|p| p.lyrics_align)
        .unwrap_or_default();
    let l_hl = modes
        .player
        .as_ref()
        .and_then(|p| p.lyric_highlight)
        .unwrap_or_default();
    let prog = modes
        .player
        .as_ref()
        .and_then(|p| p.progress)
        .unwrap_or_default();
    let spin = modes
        .artwork
        .as_ref()
        .and_then(|a| a.spin)
        .unwrap_or_default();
    let frame = modes
        .artwork
        .as_ref()
        .and_then(|a| a.frame)
        .unwrap_or_default();

    let mut vis_toggles = div().flex().flex_col().gap(px(4.0));
    for &slot in THEME_VISIBILITY_SLOT_IDS {
        let checked = modes
            .visibility
            .as_ref()
            .and_then(|m| m.get(&slot).copied())
            .unwrap_or(true);
        let cb = actions.on_update_studio_modes.clone();
        let base = modes.clone();
        vis_toggles = vis_toggles.child(labeled_switch_row(
            format!("{id}-vis-{}", slot.as_str()),
            visibility_slot_label(slot, locale),
            slot.as_str(),
            checked,
            false,
            move |next_val, w, a| {
                if let Some(cb) = &cb {
                    let mut n = base.clone();
                    n.visibility
                        .get_or_insert_with(Default::default)
                        .insert(slot, next_val);
                    cb(n, w, a);
                }
            },
            pal,
        ));
    }

    let _unused = (
        ThemePlayerTitleAlign::Left,
        ThemePlayerTimeStyle::Pill,
        ThemePlayerStageAlign::Center,
        ThemeArtworkTransition::Fade,
        ThemeArtworkShadow::On,
    );

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(section_heading(
            l(
                locale,
                "5 种播放页布局与封面舞台",
                "5 Player Layouts & Cover Stage",
            ),
            "",
            pal,
        ))
        .child(mode_button_row(
            format!("{id}-pl-layout"),
            &[
                (ThemePlayerLayout::Standard, "标准双栏", "Standard"),
                (ThemePlayerLayout::FullCover, "大封面", "Full Cover"),
                (ThemePlayerLayout::LyricsFocus, "歌词焦点", "Lyrics Focus"),
                (ThemePlayerLayout::Split, "分屏", "Split"),
                (ThemePlayerLayout::Minimal, "极简", "Minimal"),
            ],
            layout,
            locale,
            {
                let cb = actions.on_update_studio_modes.clone();
                let base = modes.clone();
                move |val, w, a| {
                    if let Some(cb) = &cb {
                        let mut n = base.clone();
                        n.player.get_or_insert_with(Default::default).layout = Some(val);
                        cb(n, w, a);
                    }
                }
            },
        ))
        .child(mode_button_row(
            format!("{id}-pl-bd"),
            &[
                (ThemePlayerBackdrop::Follow, "跟随", "Follow"),
                (ThemePlayerBackdrop::Fluid, "流光", "Fluid"),
                (ThemePlayerBackdrop::CoverBlur, "模糊封面", "Cover Blur"),
                (ThemePlayerBackdrop::Solid, "纯色", "Solid"),
                (ThemePlayerBackdrop::Image, "图片", "Image"),
            ],
            backdrop,
            locale,
            {
                let cb = actions.on_update_studio_modes.clone();
                let base = modes.clone();
                move |val, w, a| {
                    if let Some(cb) = &cb {
                        let mut n = base.clone();
                        n.player.get_or_insert_with(Default::default).backdrop = Some(val);
                        cb(n, w, a);
                    }
                }
            },
        ))
        .child(mode_button_row(
            format!("{id}-pl-ctrl"),
            &[
                (ThemePlayerControls::Standard, "标准控制", "Standard"),
                (ThemePlayerControls::Pro, "专业模式", "Pro"),
            ],
            controls,
            locale,
            {
                let cb = actions.on_update_studio_modes.clone();
                let base = modes.clone();
                move |val, w, a| {
                    if let Some(cb) = &cb {
                        let mut n = base.clone();
                        n.player.get_or_insert_with(Default::default).controls = Some(val);
                        cb(n, w, a);
                    }
                }
            },
        ))
        .child(mode_button_row(
            format!("{id}-pl-lalign"),
            &[
                (ThemePlayerLyricsAlign::Follow, "跟随布局", "Follow"),
                (ThemePlayerLyricsAlign::Left, "居左", "Left"),
                (ThemePlayerLyricsAlign::Center, "居中", "Center"),
                (ThemePlayerLyricsAlign::Right, "居右", "Right"),
            ],
            l_align,
            locale,
            {
                let cb = actions.on_update_studio_modes.clone();
                let base = modes.clone();
                move |val, w, a| {
                    if let Some(cb) = &cb {
                        let mut n = base.clone();
                        n.player.get_or_insert_with(Default::default).lyrics_align = Some(val);
                        cb(n, w, a);
                    }
                }
            },
        ))
        .child(mode_button_row(
            format!("{id}-pl-lhl"),
            &[
                (ThemePlayerLyricHighlight::Minimal, "简约高亮", "Minimal"),
                (ThemePlayerLyricHighlight::Surface, "衬底卡", "Surface"),
                (ThemePlayerLyricHighlight::Glow, "流光高亮", "Glow"),
            ],
            l_hl,
            locale,
            {
                let cb = actions.on_update_studio_modes.clone();
                let base = modes.clone();
                move |val, w, a| {
                    if let Some(cb) = &cb {
                        let mut n = base.clone();
                        n.player
                            .get_or_insert_with(Default::default)
                            .lyric_highlight = Some(val);
                        cb(n, w, a);
                    }
                }
            },
        ))
        .child(mode_button_row(
            format!("{id}-pl-prog"),
            &[
                (ThemePlayerProgressStyle::Line, "细线", "Line"),
                (ThemePlayerProgressStyle::Ring, "圆环", "Ring"),
                (ThemePlayerProgressStyle::Solid, "胶囊", "Solid"),
                (ThemePlayerProgressStyle::Spectrum, "频谱", "Spectrum"),
            ],
            prog,
            locale,
            {
                let cb = actions.on_update_studio_modes.clone();
                let base = modes.clone();
                move |val, w, a| {
                    if let Some(cb) = &cb {
                        let mut n = base.clone();
                        n.player.get_or_insert_with(Default::default).progress = Some(val);
                        cb(n, w, a);
                    }
                }
            },
        ))
        .child(mode_button_row(
            format!("{id}-art-frame"),
            &[
                (ThemeArtworkFrame::Borderless, "无框", "Borderless"),
                (ThemeArtworkFrame::SubtleRing, "细环", "Subtle Ring"),
                (ThemeArtworkFrame::GlassFrame, "玻璃框", "Glass Frame"),
                (ThemeArtworkFrame::Vinyl, "黑胶", "Vinyl"),
                (ThemeArtworkFrame::Polaroid, "拍立得", "Polaroid"),
            ],
            frame,
            locale,
            {
                let cb = actions.on_update_studio_modes.clone();
                let base = modes.clone();
                move |val, w, a| {
                    if let Some(cb) = &cb {
                        let mut n = base.clone();
                        n.artwork.get_or_insert_with(Default::default).frame = Some(val);
                        cb(n, w, a);
                    }
                }
            },
        ))
        .child(mode_button_row(
            format!("{id}-art-spin"),
            &[
                (ThemeArtworkSpin::Off, "静止封面", "Static Cover"),
                (ThemeArtworkSpin::On, "旋转唱片", "Spinning Disc"),
            ],
            spin,
            locale,
            {
                let cb = actions.on_update_studio_modes.clone();
                let base = modes.clone();
                move |val, w, a| {
                    if let Some(cb) = &cb {
                        let mut n = base.clone();
                        n.artwork.get_or_insert_with(Default::default).spin = Some(val);
                        cb(n, w, a);
                    }
                }
            },
        ))
        .child(section_heading(
            l(locale, "13 项组件可见性开关", "13 Component Visibility Toggles"),
            "",
            pal,
        ))
        .child(vis_toggles)
}

fn render_windows_domain(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
) -> gpui::Div {
    let inh = model.studio_window_inheritance;
    let on_mini = actions.on_update_window_inheritance.clone();
    let on_dl = actions.on_update_window_inheritance.clone();
    let defs = model.studio_window_defaults.clone();
    let dl_fs = defs
        .desktop_lyrics
        .as_ref()
        .and_then(|d| d.font_size)
        .unwrap_or(28.0);
    let mp_op = defs
        .mini_player
        .as_ref()
        .and_then(|m| m.surface_opacity)
        .unwrap_or(90.0)
        .clamp(40.0, 100.0);
    let on_mp_op = actions.on_update_window_defaults.clone();
    let d_mp = defs.clone();
    let on_dl_fs = actions.on_update_window_defaults.clone();
    let d_dl = defs;

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(section_heading(
            l(locale, "伴生窗口主题继承", "Companion Window Theme Inheritance"),
            "",
            pal,
        ))
        .child(labeled_switch_row(
            format!("{id}-win-mini"),
            l(
                locale,
                "迷你播放器继承当前主题",
                "Mini Player Inherits Theme",
            ),
            l(
                locale,
                "关闭后使用独立默认外观或旧版外观设置",
                "Use standalone default or legacy styling when disabled",
            ),
            inh.mini_player,
            false,
            move |checked, w, a| {
                if let Some(cb) = &on_mini {
                    cb(
                        twilight_theme::ThemeWindowInheritance {
                            mini_player: checked,
                            ..inh
                        },
                        w,
                        a,
                    );
                }
            },
            pal,
        ))
        .child(labeled_switch_row(
            format!("{id}-win-lyrics"),
            l(
                locale,
                "桌面歌词继承当前主题",
                "Desktop Lyrics Inherits Theme",
            ),
            l(
                locale,
                "同步字体、强调色与歌词高亮效果到桌面歌词窗口",
                "Sync fonts, accent color, and lyric highlight to desktop lyrics",
            ),
            inh.desktop_lyrics,
            false,
            move |checked, w, a| {
                if let Some(cb) = &on_dl {
                    cb(
                        twilight_theme::ThemeWindowInheritance {
                            desktop_lyrics: checked,
                            ..inh
                        },
                        w,
                        a,
                    );
                }
            },
            pal,
        ))
        .child(labeled_slider_row(
            format!("{id}-win-mp-op"),
            l(locale, "迷你播放器默认透明度", "Mini Player Default Opacity"),
            "%",
            mp_op,
            40.0,
            100.0,
            1.0,
            false,
            move |v, w, a| {
                if let Some(cb) = &on_mp_op {
                    let mut n = d_mp.clone();
                    n.mini_player
                        .get_or_insert_with(Default::default)
                        .surface_opacity = Some(v);
                    cb(n, w, a);
                }
            },
            pal,
        ))
        .child(labeled_slider_row(
            format!("{id}-win-dl-fs"),
            l(locale, "桌面歌词主题推荐字号", "Desktop Lyrics Font Size"),
            "px",
            dl_fs,
            16.0,
            64.0,
            1.0,
            false,
            move |v, w, a| {
                if let Some(cb) = &on_dl_fs {
                    let mut n = d_dl.clone();
                    n.desktop_lyrics
                        .get_or_insert_with(Default::default)
                        .font_size = Some(v);
                    cb(n, w, a);
                }
            },
            pal,
        ))
}

fn render_motion_domain(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
) -> gpui::Div {
    let modes = &model.studio_modes;
    let eff = modes
        .appearance
        .as_ref()
        .and_then(|a| a.effects_mode)
        .unwrap_or_default();
    let tone = model.tone;

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(section_heading(
            l(locale, "动态与过渡效果", "Motion & Transitions"),
            "",
            pal,
        ))
        .child(mode_button_row(
            format!("{id}-mot-mode"),
            &[
                (ThemeEffectsMode::Full, "完整动效", "Full Motion"),
                (ThemeEffectsMode::Reduced, "减弱动效", "Reduced Motion"),
            ],
            eff,
            locale,
            {
                let cb = actions.on_update_studio_modes.clone();
                let base = modes.clone();
                move |val, w, a| {
                    if let Some(cb) = &cb {
                        let mut n = base.clone();
                        n.appearance
                            .get_or_insert_with(Default::default)
                            .effects_mode = Some(val);
                        cb(n, w, a);
                    }
                }
            },
        ))
        .child(token_inline_editor(
            id,
            tone,
            "motion.spring.duration",
            l(
                locale,
                "弹性过渡时长 (motion.spring.duration)",
                "Spring Duration (motion.spring.duration)",
            ),
            model,
            actions,
            pal,
            locale,
        ))
        .child(token_inline_editor(
            id,
            tone,
            "motion.hover.scale",
            l(
                locale,
                "悬停放大倍率 (motion.hover.scale)",
                "Hover Scale (motion.hover.scale)",
            ),
            model,
            actions,
            pal,
            locale,
        ))
}

fn render_advanced_domain(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
) -> gpui::Div {
    let tone = model.tone;
    let on_search = actions.on_search_tokens.clone();

    let guard_row = mode_button_row(
        format!("{id}-adv-guard"),
        &[
            (ContrastGuardMode::Off, "关闭", "Off"),
            (ContrastGuardMode::Warn, "警告提示", "Warn"),
            (ContrastGuardMode::Enforce, "自动修正", "Auto Fix"),
        ],
        model.contrast_guard_mode,
        locale,
        {
            let cb = actions.on_set_contrast_guard_mode.clone();
            move |mode, w, a| {
                if let Some(cb) = &cb {
                    cb(mode, w, a);
                }
            }
        },
    );

    let mut contrast_cards = div().flex().flex_col().gap(px(4.0));
    for diag in &model.contrast_diagnostics {
        let on_fix = actions.on_fix_contrast.clone();
        let pair_id = diag.foreground_token_id.clone();
        let passes = diag.ratio >= diag.minimum;
        contrast_cards = contrast_cards.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(6.0))
                .bg(if passes {
                    pal.hover_bg
                } else {
                    pal.danger.opacity(0.14)
                })
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(if passes { pal.fg } else { pal.danger })
                        .child(if locale == UiLocale::ZhCn {
                            format!(
                                "{} / {}: {:.2}:1 (最低 {:.1}:1)",
                                diag.foreground_token_id,
                                diag.background_token_id,
                                diag.ratio,
                                diag.minimum
                            )
                        } else {
                            format!(
                                "{} / {}: {:.2}:1 (min {:.1}:1)",
                                diag.foreground_token_id,
                                diag.background_token_id,
                                diag.ratio,
                                diag.minimum
                            )
                        }),
                )
                .when(!passes, |d| {
                    d.child(
                        BohrButton::new(
                            format!("{id}-fix-wcag-{}", diag.foreground_token_id),
                            l(locale, "一键修复", "Fix Contrast"),
                        )
                        .variant(BohrButtonVariant::Primary)
                        .size(BohrButtonSize::Sm)
                        .on_click(move |_, w, a| {
                            if let Some(cb) = &on_fix {
                                cb(pair_id.clone(), w, a);
                            }
                        }),
                    )
                }),
        );
    }

    let q = model.search_query.to_ascii_lowercase();
    let mut tok_rows = div().flex().flex_col().gap(px(6.0));
    let mut count = 0usize;
    for def in THEME_TOKEN_DEFINITIONS {
        if !q.is_empty()
            && !def.id.to_ascii_lowercase().contains(&q)
            && !def.label.to_ascii_lowercase().contains(&q)
            && !def.css_variable.to_ascii_lowercase().contains(&q)
        {
            continue;
        }
        count += 1;
        if count > 28 && q.is_empty() {
            continue;
        }
        tok_rows = tok_rows.child(token_inline_editor(
            id, tone, def.id, def.label, model, actions, pal, locale,
        ));
    }

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(section_heading(
            l(locale, "WCAG 4 组对比度守卫", "WCAG 4-Pair Contrast Guard"),
            "",
            pal,
        ))
        .child(guard_row)
        .child(contrast_cards)
        .child(section_heading(
            if locale == UiLocale::ZhCn {
                format!("全部 {} 个设计令牌编辑器", THEME_TOKEN_DEFINITIONS.len())
            } else {
                format!("All {} Design Token Editors", THEME_TOKEN_DEFINITIONS.len())
            },
            "",
            pal,
        ))
        .child(
            SearchField::new(format!("{id}-adv-tok-search"), model.search_query.clone())
                .placeholder(l(
                    locale,
                    "搜索 168 个令牌 ID / CSS 变量 / 中文名称...",
                    "Search 168 token IDs / CSS vars / labels...",
                ))
                .on_change(move |v, w, a| {
                    if let Some(cb) = &on_search {
                        cb(v, w, a);
                    }
                }),
        )
        .child(tok_rows)
}

fn token_inline_editor(
    id: &ElementId,
    tone: ThemeTone,
    token_id: &'static str,
    label: &str,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
) -> gpui::Div {
    let overrides = if tone == ThemeTone::Dark {
        &model.studio_dark_overrides
    } else {
        &model.studio_light_overrides
    };
    let default_val = twilight_theme::get_theme_token_definition(token_id)
        .map(|d| d.default_for(tone))
        .unwrap_or("");
    let current_val = overrides
        .get(token_id)
        .map(String::as_str)
        .unwrap_or(default_val);
    let is_overridden = overrides.contains_key(token_id);

    let on_set = actions.on_set_token.clone();
    let on_reset = actions.on_reset_token.clone();

    div()
        .flex()
        .flex_col()
        .gap(px(3.0))
        .p(px(6.0))
        .rounded(px(8.0))
        .bg(pal.hover_bg)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(pal.fg)
                        .child(format!("{label} ({token_id})")),
                )
                .when(is_overridden, |d| {
                    d.child(
                        BohrButton::new(
                            format!("{id}-tok-rst-{token_id}"),
                            l(locale, "重置", "Reset"),
                        )
                            .variant(BohrButtonVariant::Ghost)
                            .size(BohrButtonSize::Sm)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_reset {
                                    cb(tone, token_id.to_string(), w, a);
                                }
                            }),
                    )
                }),
        )
        .child(
            BohrInput::new(format!("{id}-tok-in-{token_id}"), current_val.to_string())
                .commit_on_blur()
                .on_submit(move |val, w, a| {
                    if let Some(cb) = &on_set {
                        cb(tone, token_id.to_string(), val.trim().to_string(), w, a);
                    }
                }),
        )
}

fn mode_button_row<T: Copy + PartialEq + 'static>(
    id_prefix: String,
    options: &[(T, &'static str, &'static str)],
    current: T,
    locale: UiLocale,
    on_select: impl Fn(T, &mut Window, &mut App) + Clone + 'static,
) -> gpui::Div {
    let mut row = div().flex().flex_wrap().gap(px(4.0));
    for &(val, id_key, en) in options {
        let cb = on_select.clone();
        row = row.child(
            BohrButton::new(format!("{id_prefix}-{id_key}"), l(locale, id_key, en))
                .variant(if current == val {
                    BohrButtonVariant::Primary
                } else {
                    BohrButtonVariant::Secondary
                })
                .size(BohrButtonSize::Sm)
                .on_click(move |_, w, a| cb(val, w, a)),
        );
    }
    row
}

fn visibility_slot_label(slot: ThemeVisibilitySlotId, locale: UiLocale) -> &'static str {
    match slot {
        ThemeVisibilitySlotId::PlayerAlbumArtist => {
            l(locale, "播放栏专辑/歌手", "Player Bar Album/Artist")
        }
        ThemeVisibilitySlotId::PlayerArtwork => l(locale, "播放栏封面", "Player Bar Artwork"),
        ThemeVisibilitySlotId::PlayerTrackMenu => l(locale, "曲目更多菜单", "Track More Menu"),
        ThemeVisibilitySlotId::PlayerMiscIcons => {
            l(locale, "歌词/队列等辅助按钮", "Lyrics/Queue Utility Icons")
        }
        ThemeVisibilitySlotId::PlayerDuration => l(locale, "播放时长标签", "Duration Label"),
        ThemeVisibilitySlotId::PlayerWaveform => l(locale, "进度波形", "Progress Waveform"),
        ThemeVisibilitySlotId::PlayerTrackInfo => {
            l(locale, "播放页曲目信息", "Now Playing Track Info")
        }
        ThemeVisibilitySlotId::EqualizerGrid => l(locale, "均衡器网格线", "Equalizer Grid"),
        ThemeVisibilitySlotId::EqualizerFrequencyGuides => {
            l(locale, "均衡器频点标注", "EQ Frequency Guides")
        }
        ThemeVisibilitySlotId::EqualizerSpectrum => {
            l(locale, "均衡器实时频谱", "EQ Live Spectrum")
        }
        ThemeVisibilitySlotId::PreviousButton => l(locale, "上一首按钮", "Previous Button"),
        ThemeVisibilitySlotId::NextButton => l(locale, "下一首按钮", "Next Button"),
        ThemeVisibilitySlotId::MiniPlayerArtwork => {
            l(locale, "迷你播放器封面", "Mini Player Artwork")
        }
    }
}
