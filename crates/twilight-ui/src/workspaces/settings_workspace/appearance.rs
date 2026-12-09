use super::super::WorkspacePalette;
use super::SettingsPageView;
use super::helpers::SectionColors;
use super::types::AppearanceSettingsCommand;
use crate::audit;
use crate::controls::{
    BohrInput, BohrSelect, BohrSlider, BohrSwitch, BohrSwitchSize, SelectOption,
};
use crate::icons::{ui_svg_icon, ui_svgs};
use crate::locale::{ActiveLocaleState, UiLocale, l};
use crate::theme_cx::parse_css_color;
use crate::workspaces::appearance_workspace::AppearancePartId;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ElementId, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement, SharedString, Styled, Window, canvas, div, px, rgb, rgba,
};
use twilight_theme::{APP_ACCENT_COLORS, normalize_app_font_family, resolve_app_accent_color};

fn accent_color_label(raw: &str, locale: UiLocale) -> String {
    let trimmed = raw.trim();
    let resolved = resolve_app_accent_color(trimmed);
    for &(name, hex) in APP_ACCENT_COLORS {
        if trimmed.eq_ignore_ascii_case(name) || resolved.eq_ignore_ascii_case(hex) {
            return match name {
                "violet" => l(locale, "紫", "Violet").into(),
                "blue" => l(locale, "蓝", "Blue").into(),
                "emerald" => l(locale, "绿", "Emerald").into(),
                "rose" => l(locale, "玫", "Rose").into(),
                "amber" => l(locale, "琥珀", "Amber").into(),
                "slate" => l(locale, "岩灰", "Slate").into(),
                _ => name.into(),
            };
        }
    }
    trimmed.to_string()
}

impl SettingsPageView {
    pub(super) fn render_appearance(
        &self,
        mut pane: gpui::Div,
        pal: &WorkspacePalette,
        sc: &SectionColors,
        _window: &mut Window,
        cx: &mut App,
    ) -> gpui::Div {
        let locale = ActiveLocaleState::current(cx);
        let m = &self.model;
        let app = &m.appearance;
        let border_c = sc.border_c;
        let card_bg = sc.card_bg;
        let inner_bg = sc.inner_bg;
        let ink = sc.ink;
        let muted = sc.muted;

        let on_tog_cov = self.actions.on_toggle_bool.clone();
        let on_tog_wt = self.actions.on_toggle_bool.clone();
        let on_open_app = self.actions.quick_setup.on_navigate.clone();
        let on_app = self.actions.on_appearance.clone();
        let on_open_part = self.actions.on_open_appearance_part.clone();

        let emit = |cmd: AppearanceSettingsCommand| {
            let cb = on_app.clone();
            move |w: &mut Window, a: &mut App| {
                if let Some(cb) = &cb {
                    cb(cmd.clone(), w, a);
                }
            }
        };

        let row_item = |title: &'static str, sub: &'static str, right: AnyElement, has_border: bool| {
            div()
                .w_full()
                .py(px(14.0))
                .when(has_border, |this| this.border_b_1().border_color(border_c))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(18.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .child(title),
                        )
                        .when(!sub.is_empty(), |d| {
                            d.child(div().text_size(px(11.5)).text_color(muted).child(sub))
                        }),
                )
                .child(right)
        };

        // 1. Open Theme Studio button
        let on_open_studio = on_app.clone();
        let open_btn = div()
            .id(ElementId::Name(SharedString::from(format!(
                "{}-open-theme-studio",
                self.id
            ))))
            .relative()
            .px(px(16.0))
            .py(px(8.0))
            .rounded_full()
            .bg(rgba(0xffffff0c))
            .border_1()
            .border_color(border_c)
            .text_size(px(12.0))
            .font_weight(FontWeight::BOLD)
            .text_color(ink)
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, w, a| {
                if let Some(cb) = &on_open_studio {
                    cb(AppearanceSettingsCommand::OpenThemeStudio, w, a);
                } else if let Some(nav) = &on_open_app {
                    nav("appearance", w, a);
                }
            })
            .child(l(locale, "打开自定义主题", "Open Custom Themes"))
            .child(
                canvas(
                    |b, _, _| b,
                    |b, _, _, app| {
                        audit::record("settings-appearance-open-studio".into(), vec![b], app);
                    },
                )
                .absolute()
                .inset_0(),
            )
            .into_any_element();

        // 2. Tone 3-way switch (`system` | `pureWhite` | `dark`)
        let cur_mode = app.theme_mode.as_str();
        let tone_seg = div()
            .p(px(3.0))
            .rounded(px(10.0))
            .bg(inner_bg)
            .border_1()
            .border_color(border_c)
            .flex()
            .flex_row()
            .gap(px(2.0))
            .child({
                let active = cur_mode == "system";
                let run = emit(AppearanceSettingsCommand::SetThemeMode("system".into()));
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "{}-tone-sys",
                        self.id
                    ))))
                    .relative()
                    .px(px(12.0))
                    .py(px(5.0))
                    .rounded(px(7.0))
                    .bg(if active {
                        pal.primary_soft
                    } else {
                        rgba(0x00000000).into()
                    })
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.0))
                    .text_size(px(11.5))
                    .font_weight(if active {
                        FontWeight::BOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active { ink } else { muted })
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, w, a| run(w, a))
                    .child(ui_svg_icon(ui_svgs::MONITOR, px(12.0), if active { ink } else { muted }))
                    .child(l(locale, "系统", "System"))
                    .child(
                        canvas(
                            |b, _, _| b,
                            |b, _, _, app| {
                                audit::record("settings-appearance-tone-system".into(), vec![b], app);
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
            })
            .child({
                let active = cur_mode == "pureWhite" || cur_mode == "light";
                let run = emit(AppearanceSettingsCommand::SetThemeMode("pureWhite".into()));
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "{}-tone-light",
                        self.id
                    ))))
                    .relative()
                    .px(px(12.0))
                    .py(px(5.0))
                    .rounded(px(7.0))
                    .bg(if active {
                        rgba(0x0f172a18)
                    } else {
                        rgba(0x00000000)
                    })
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.0))
                    .text_size(px(11.5))
                    .font_weight(if active {
                        FontWeight::BOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active { ink } else { muted })
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, w, a| run(w, a))
                    .child(ui_svg_icon(ui_svgs::SUN, px(12.0), if active { ink } else { muted }))
                    .child(l(locale, "浅色", "Light"))
                    .child(
                        canvas(
                            |b, _, _| b,
                            |b, _, _, app| {
                                audit::record("settings-appearance-tone-light".into(), vec![b], app);
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
            })
            .child({
                let active = cur_mode == "dark";
                let run = emit(AppearanceSettingsCommand::SetThemeMode("dark".into()));
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "{}-tone-dark",
                        self.id
                    ))))
                    .relative()
                    .px(px(12.0))
                    .py(px(5.0))
                    .rounded(px(7.0))
                    .bg(if active {
                        rgba(0x2563eb26)
                    } else {
                        rgba(0x00000000)
                    })
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.0))
                    .text_size(px(11.5))
                    .font_weight(if active {
                        FontWeight::BOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active { ink } else { muted })
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, w, a| run(w, a))
                    .child(ui_svg_icon(
                        ui_svgs::MOON,
                        px(12.0),
                        if active { rgb(0x60a5fa) } else { muted },
                    ))
                    .child(l(locale, "深色", "Dark"))
                    .child(
                        canvas(
                            |b, _, _| b,
                            |b, _, _, app| {
                                audit::record("settings-appearance-tone-dark".into(), vec![b], app);
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
            })
            .into_any_element();

        // 3. Startup Experience select (`完整界面`)
        let mut exp_options = vec![SelectOption::new(
            "",
            l(locale, "Twilight Echo 默认界面", "Twilight Echo Default"),
        )];
        for (eid, elabel) in &app.startup_experiences {
            if !eid.trim().is_empty() {
                exp_options.push(SelectOption::new(eid.clone(), elabel.clone()));
            }
        }
        let cb_exp_tog = on_app.clone();
        let cb_exp_sel = on_app.clone();
        let exp_select = BohrSelect::new(
            format!("{}-exp-sel", self.id),
            app.startup_experience_id.clone(),
            exp_options,
        )
        .open(app.experience_menu_open)
        .w(px(210.0))
        .on_toggle(move |open, w, a| {
            if let Some(cb) = &cb_exp_tog {
                cb(AppearanceSettingsCommand::ToggleExperienceMenu(open), w, a);
            }
        })
        .on_select(move |val, w, a| {
            if let Some(cb) = &cb_exp_sel {
                cb(
                    AppearanceSettingsCommand::SetStartupExperience(val.to_string()),
                    w,
                    a,
                );
            }
        })
        .into_any_element();

        // 4. Motion preference select (`界面动画`)
        let motion_options = vec![
            SelectOption::new("system", l(locale, "跟随系统", "Follow system")),
            SelectOption::new("full", l(locale, "完整动画", "Full motion")),
            SelectOption::new("reduced", l(locale, "减弱动画", "Reduced motion")),
            SelectOption::new("off", l(locale, "关闭动画", "Off")),
        ];
        let cb_mot_tog = on_app.clone();
        let cb_mot_sel = on_app.clone();
        let motion_select = BohrSelect::new(
            format!("{}-motion-sel", self.id),
            app.motion_preference.clone(),
            motion_options,
        )
        .open(app.motion_menu_open)
        .w(px(196.0))
        .on_toggle(move |open, w, a| {
            if let Some(cb) = &cb_mot_tog {
                cb(AppearanceSettingsCommand::ToggleMotionMenu(open), w, a);
            }
        })
        .on_select(move |val, w, a| {
            if let Some(cb) = &cb_mot_sel {
                cb(
                    AppearanceSettingsCommand::SetMotionPreference(val.to_string()),
                    w,
                    a,
                );
            }
        })
        .into_any_element();

        // 5. Accent disclosure (`自定义主题与配色`)
        let toggle_acc = emit(AppearanceSettingsCommand::ToggleAccentDisclosure);
        let mut light_swatches = div().flex().flex_wrap().gap(px(6.0));
        let mut dark_swatches = div().flex().flex_wrap().gap(px(6.0));
        let resolved_light_acc = resolve_app_accent_color(&app.light_accent_color);
        let resolved_dark_acc = resolve_app_accent_color(&app.dark_accent_color);
        for &(name, hex) in APP_ACCENT_COLORS {
            let col = parse_css_color(hex).unwrap_or(pal.primary);
            let sel_l = resolved_light_acc.eq_ignore_ascii_case(hex);
            let run_l = emit(AppearanceSettingsCommand::SetLightAccent(name.into()));
            light_swatches = light_swatches.child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "{}-lacc-{name}",
                        self.id
                    ))))
                    .w(px(20.0))
                    .h(px(20.0))
                    .rounded_full()
                    .bg(col)
                    .border_2()
                    .border_color(if sel_l { ink } else { border_c })
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, w, a| run_l(w, a)),
            );

            let sel_d = resolved_dark_acc.eq_ignore_ascii_case(hex);
            let run_d = emit(AppearanceSettingsCommand::SetDarkAccent(name.into()));
            dark_swatches = dark_swatches.child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "{}-dacc-{name}",
                        self.id
                    ))))
                    .w(px(20.0))
                    .h(px(20.0))
                    .rounded_full()
                    .bg(col)
                    .border_2()
                    .border_color(if sel_d { ink } else { border_c })
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, w, a| run_d(w, a)),
            );
        }
        let cb_l_hex = on_app.clone();
        let cb_d_hex = on_app.clone();

        // 6. Background edit trigger (`背景与界面材质`)
        let bg_summary = if locale.is_en() && app.background_summary == "纯色背景" {
            "Solid color".to_string()
        } else {
            app.background_summary.clone()
        };
        let bg_subtitle = if locale.is_en() && app.background_subtitle == "跟随主题" {
            "Follow theme".to_string()
        } else {
            app.background_subtitle.clone()
        };
        let on_bg_edit = emit(AppearanceSettingsCommand::OpenBackgroundCustomizer);
        let bg_preview_btn = div()
            .id(ElementId::Name(SharedString::from(format!(
                "{}-bg-edit-btn",
                self.id
            ))))
            .relative()
            .w(px(360.0))
            .px(px(14.0))
            .py(px(10.0))
            .rounded(px(12.0))
            .bg(inner_bg)
            .border_1()
            .border_color(border_c)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, w, a| on_bg_edit(w, a))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .w(px(58.0))
                            .h(px(36.0))
                            .rounded(px(8.0))
                            .bg(rgba(0xffffff08))
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(ui_svg_icon(ui_svgs::SQUARE_OUTLINE, px(16.0), muted)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(bg_summary),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(bg_subtitle),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(ink)
                    .child(l(locale, "编辑  →", "Edit  →")),
            )
            .child(
                canvas(
                    |b, _, _| b,
                    |b, _, _, app_cx| {
                        audit::record("settings-appearance-bg-edit".into(), vec![b], app_cx);
                    },
                )
                .absolute()
                .inset_0(),
            )
            .into_any_element();

        let make_part_link_btn = |elem_id: String,
                                  audit_id: &'static str,
                                  part: AppearancePartId,
                                  summary: &'static str,
                                  sub: &'static str| {
            let on_part = on_open_part.clone();
            let on_studio_fallback = on_app.clone();
            div()
                .id(ElementId::Name(SharedString::from(elem_id)))
                .relative()
                .w(px(360.0))
                .px(px(14.0))
                .py(px(10.0))
                .rounded(px(12.0))
                .bg(inner_bg)
                .border_1()
                .border_color(border_c)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                    if let Some(cb) = &on_part {
                        cb(part, w, a);
                    } else if let Some(cb) = &on_studio_fallback {
                        cb(AppearanceSettingsCommand::OpenThemeStudio, w, a);
                    }
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .child(summary),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(muted)
                                .truncate()
                                .child(sub),
                        ),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .flex_shrink_0()
                        .child(l(locale, "调整  →", "Adjust  →")),
                )
                .child(
                    canvas(
                        |b, _, _| b,
                        move |b, _, _, app_cx| {
                            audit::record(audit_id.into(), vec![b], app_cx);
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
                .into_any_element()
        };

        let card_link_btn = make_part_link_btn(
            format!("{}-card-link", self.id),
            "settings-appearance-card-link",
            AppearancePartId::Card,
            l(locale, "卡片外观", "Card Appearance"),
            l(locale, "背景、模糊、圆角与悬停", "Background, blur, radius & hover"),
        );
        let glass_link_btn = make_part_link_btn(
            format!("{}-glass-link", self.id),
            "settings-appearance-glass-link",
            AppearancePartId::Controls,
            l(locale, "液态玻璃材质", "Liquid Glass"),
            l(locale, "折射、模糊与高光跟随", "Refraction, blur & pointer highlight"),
        );

        // 7. Window transparency disclosure
        let toggle_wt = emit(AppearanceSettingsCommand::ToggleTransparencyDisclosure);
        let cb_wt_sop = on_app.clone();
        let cb_wt_sbl = on_app.clone();
        let cb_wt_cop = on_app.clone();
        let cb_wt_cbl = on_app.clone();

        // 8. Typography & UI density section (`文字与排版`)
        let mut font_options = vec![
            SelectOption::new("system", l(locale, "系统默认", "System Default")),
            SelectOption::new("inter", "Inter"),
            SelectOption::new("lxgw", l(locale, "霞鹜文楷 (LXGW WenKai)", "LXGW WenKai")),
            SelectOption::new("sarasa", l(locale, "更纱黑体 (Sarasa Gothic)", "Sarasa Gothic")),
            SelectOption::new("comic", "Comic Sans"),
        ];
        for fname in &app.installed_fonts {
            font_options.push(SelectOption::new(format!("local:{fname}"), fname.clone()));
        }
        let cb_font_tog = on_app.clone();
        let cb_font_sel = on_app.clone();
        let cb_font_local = on_app.clone();
        let local_font_val = app
            .font_family
            .strip_prefix("local:")
            .unwrap_or("")
            .to_string();

        let rend_options = vec![
            SelectOption::new("auto", l(locale, "自动", "Auto")),
            SelectOption::new("crisp", l(locale, "锐利清晰", "Crisp")),
            SelectOption::new("smooth", l(locale, "柔和抗锯齿", "Smooth")),
        ];
        let cb_rend_tog = on_app.clone();
        let cb_rend_sel = on_app.clone();

        let dens_options = vec![
            SelectOption::new("compact", l(locale, "紧凑", "Compact")),
            SelectOption::new("standard", l(locale, "标准", "Standard")),
            SelectOption::new("comfortable", l(locale, "宽松", "Comfortable")),
        ];
        let cb_dens_tog = on_app.clone();
        let cb_dens_sel = on_app.clone();

        let accent_open = app.accent_disclosure_open
            || matches!(
                m.active_anchor.as_deref(),
                Some("theme-studio" | "accent-light" | "accent-dark" | "theme-customization")
            );
        let transparency_open = app.transparency_disclosure_open
            || matches!(
                m.active_anchor.as_deref(),
                Some(
                    "window-transparency"
                        | "window-surface-opacity"
                        | "window-surface-blur"
                        | "window-card-opacity"
                        | "window-card-blur"
                        | "window-transparency-details"
                )
            );

        pane = pane
            .child(
                div()
                    .w_full()
                    .p(px(22.0))
                    .rounded(px(18.0))
                    .bg(card_bg)
                    .border_1()
                    .border_color(border_c)
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(self.target(
                        "appearance-workspace",
                        row_item(
                            l(locale, "自定义主题", "Custom Themes"),
                            l(
                                locale,
                                "通过 2D/3D 预览调整外观，使用高级工具制作并导出 .TEP 主题插件。",
                                "Adjust appearance with 2D/3D preview and craft or export .TEP theme packages.",
                            ),
                            open_btn,
                            false,
                        ),
                    ))
                    .child(
                        div()
                            .pt(px(6.0))
                            .text_size(px(13.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child(l(locale, "主题与配色", "Theme & Palette")),
                    )
                    .child(self.target(
                        "color-mode",
                        row_item(l(locale, "深浅色", "Color Mode"), "", tone_seg, true),
                    ))
                    .child(self.target(
                        "startup-experience",
                        row_item(
                            l(locale, "完整界面", "Full Experience"),
                            l(
                                locale,
                                "选择内置默认界面或插件提供的完整界面启动体验。",
                                "Choose the default interface or a plugin-provided startup experience.",
                            ),
                            exp_select,
                            true,
                        ),
                    ))
                    .child(self.target(
                        "motion",
                        row_item(l(locale, "界面动画", "Motion"), "", motion_select, false),
                    ))
                    .child(self.target(
                        "theme-studio",
                        div()
                            .w_full()
                            .px(px(16.0))
                            .py(px(14.0))
                            .rounded(px(12.0))
                            .bg(inner_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .on_children_prepainted(|b, _, app| {
                                        audit::record("settings-appearance-accent-disc".into(), b, app);
                                    })
                                    .id(ElementId::Name(SharedString::from(format!(
                                        "{}-accent-disc",
                                        self.id
                                    ))))
                                    .w_full()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, w, a| toggle_acc(w, a))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(3.0))
                                            .child(
                                                div()
                                                    .text_size(px(13.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(ink)
                                                    .child(l(
                                                        locale,
                                                        "自定义主题与配色",
                                                        "Theme & Accent Customization",
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(muted)
                                                    .child(if locale.is_en() {
                                                        format!(
                                                            "Light: {} · Dark: {}",
                                                            accent_color_label(&app.light_accent_color, locale),
                                                            accent_color_label(&app.dark_accent_color, locale),
                                                        )
                                                    } else {
                                                        format!(
                                                            "浅色：{} · 深色：{}",
                                                            accent_color_label(&app.light_accent_color, locale),
                                                            accent_color_label(&app.dark_accent_color, locale),
                                                        )
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_color(muted)
                                            .child(if accent_open { "⌃" } else { "⌄" }),
                                    ),
                            )
                            .child(self.disclosure("theme-customization",accent_open.then(|| {
                                div().w_full().flex().flex_col().gap(px(10.)).child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(8.0))
                                        .child(self.target(
                                            "accent-light",
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .text_color(muted)
                                                        .child(l(
                                                            locale,
                                                            "浅色模式强调色",
                                                            "Light mode accent",
                                                        )),
                                                )
                                                .child(light_swatches)
                                                .child(
                                                    BohrInput::new(
                                                        format!("{}-lacc-input", self.id),
                                                        app.light_accent_color.clone(),
                                                    )
                                                    .commit_on_blur()
                                                    .on_submit(move |val, w, a| {
                                                        if let Some(cb) = &cb_l_hex {
                                                            cb(
                                                                AppearanceSettingsCommand::SetLightAccent(
                                                                    val.trim().to_string(),
                                                                ),
                                                                w,
                                                                a,
                                                            );
                                                        }
                                                    })
                                                    .w(px(160.0)),
                                                ),
                                        ))
                                        .child(self.target(
                                            "accent-dark",
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .text_color(muted)
                                                        .child(l(
                                                            locale,
                                                            "深色模式强调色",
                                                            "Dark mode accent",
                                                        )),
                                                )
                                                .child(dark_swatches)
                                                .child(
                                                    BohrInput::new(
                                                        format!("{}-dacc-input", self.id),
                                                        app.dark_accent_color.clone(),
                                                    )
                                                    .commit_on_blur()
                                                    .on_submit(move |val, w, a| {
                                                        if let Some(cb) = &cb_d_hex {
                                                            cb(
                                                                AppearanceSettingsCommand::SetDarkAccent(
                                                                    val.trim().to_string(),
                                                                ),
                                                                w,
                                                                a,
                                                            );
                                                        }
                                                    })
                                                    .w(px(160.0)),
                                                ),
                                        )),
                                )
                            .into_any_element() }))),
                    ))
                    .when_some(m.plugin_forms.iter().find(|f|f.is_wallpaper_picker()), |parent,form|parent.child(self.target("we-wallpaper",self.wallpaper_picker(form,pal))))
                    .child(
                        div()
                            .pt(px(14.0))
                            .text_size(px(13.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child(l(locale, "背景与材质", "Background & Materials")),
                    )
                    .child(self.target(
                        "background-editor",
                        row_item(
                            l(locale, "背景与界面材质", "Background & Materials"),
                            l(
                                locale,
                                "在同一处搭配背景、文字和透明材质，预览满意后保存。",
                                "Combine background, text tone, and translucent materials in one place.",
                            ),
                            bg_preview_btn,
                            true,
                        ),
                    ))
                    .child(self.target(
                        "card-appearance",
                        row_item(
                            l(locale, "卡片外观", "Card Appearance"),
                            l(
                                locale,
                                "在外观工作区中自定义卡片背景、模糊、圆角、边框与悬停效果。",
                                "Customize card background, blur, radius, border, and hover in Appearance Workspace.",
                            ),
                            card_link_btn,
                            true,
                        ),
                    ))
                    .child(self.target(
                        "liquid-glass",
                        row_item(
                            l(locale, "液态玻璃材质", "Liquid Glass"),
                            l(
                                locale,
                                "在外观工作区中调节导航、播放栏与控件的折射光学效果。",
                                "Tune refraction, blur, and highlights for navigation, player bar, and controls.",
                            ),
                            glass_link_btn,
                            true,
                        ),
                    ))
                    .child(self.target(
                        "cover-theme",
                        row_item(
                            l(locale, "封面主题色", "Cover Theme Accent"),
                            l(
                                locale,
                                "播放页和底栏使用当前专辑封面提取的主题色。",
                                "Use accent colors extracted from the current album artwork on Player & Bar.",
                            ),
                            BohrSwitch::new(format!("{}-app-cover", self.id), m.use_cover_theme)
                                .settings_style().size(BohrSwitchSize::Md)
                                .on_toggle(move |v, w, a| {
                                    if let Some(cb) = &on_tog_cov {
                                        cb("useCoverTheme", v, w, a);
                                    }
                                })
                                .into_any_element(),
                            false,
                        ),
                    ))
                    .child(self.target(
                        "window-transparency",
                        div()
                            .w_full()
                            .px(px(16.0))
                            .py(px(14.0))
                            .rounded(px(12.0))
                            .bg(inner_bg)
                            .border_1()
                            .border_color(border_c)
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .on_children_prepainted(|b, _, app| {
                                        audit::record("settings-appearance-wt-disc".into(), b, app);
                                    })
                                    .id(ElementId::Name(SharedString::from(format!(
                                        "{}-wt-disc",
                                        self.id
                                    ))))
                                    .w_full()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, w, a| toggle_wt(w, a))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(3.0))
                                            .child(
                                                div()
                                                    .text_size(px(13.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(ink)
                                                    .child(l(locale, "系统窗口透明", "Window Transparency")),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(muted)
                                                    .child(if m.window_transparency {
                                                        if locale.is_en() {
                                                            format!(
                                                                "Enabled · Surface {:.0}% / Card {:.0}% (restart required)",
                                                                app.window_surface_opacity,
                                                                app.window_card_opacity
                                                            )
                                                        } else {
                                                            format!(
                                                                "已开启 · 背景 {:.0}% / 卡片 {:.0}% (更改后需重启)",
                                                                app.window_surface_opacity,
                                                                app.window_card_opacity
                                                            )
                                                        }
                                                    } else {
                                                        l(
                                                            locale,
                                                            "已关闭 (更改后需重启)",
                                                            "Disabled (restart required)",
                                                        )
                                                        .into()
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(10.0))
                                            .child(
                                                div()
                                                    .on_mouse_down(MouseButton::Left, |_, _, a| {
                                                        a.stop_propagation();
                                                    })
                                                    .child(
                                                        BohrSwitch::new(
                                                            format!("{}-wt-sw", self.id),
                                                            m.window_transparency,
                                                        )
                                                        .settings_style().size(BohrSwitchSize::Md)
                                                        .on_toggle(move |v, w, a| {
                                                            if let Some(cb) = &on_tog_wt {
                                                                cb("windowTransparency", v, w, a);
                                                            }
                                                        }),
                                                    ),
                                            )
                                            .child(div().text_color(muted).child(
                                                if transparency_open {
                                                    "⌃"
                                                } else {
                                                    "⌄"
                                                },
                                            )),
                                    ),
                            )
                            .child(self.disclosure("window-transparency-details",transparency_open.then(|| {
                                let slider_row = |sid: String,
                                                  lbl: String,
                                                  val: f64,
                                                  min_v: f64,
                                                  max_v: f64,
                                                  on_c: Option<std::rc::Rc<dyn Fn(AppearanceSettingsCommand, &mut Window, &mut App)>>,
                                                  make_cmd: fn(f64) -> AppearanceSettingsCommand| {
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.0))
                                        .child(div().text_size(px(11.5)).text_color(muted).child(lbl))
                                        .child(
                                            BohrSlider::new(sid, val, min_v, max_v)
                                                .step(1.0)
                                                .on_change(move |v, _, w, a| {
                                                    if let Some(cb) = &on_c {
                                                        cb(make_cmd(v), w, a);
                                                    }
                                                }),
                                        )
                                };
                                div().w_full().flex().flex_col().gap(px(10.)).child(self.target(
                                    "window-surface-opacity",
                                    slider_row(
                                        format!("{}-wt-sop", self.id),
                                        if locale.is_en() {
                                            format!("Window background opacity: {:.0}%", app.window_surface_opacity)
                                        } else {
                                            format!("窗口背景不透明度: {:.0}%", app.window_surface_opacity)
                                        },
                                        app.window_surface_opacity,
                                        20.0,
                                        100.0,
                                        cb_wt_sop.clone(),
                                        AppearanceSettingsCommand::SetWindowSurfaceOpacity,
                                    ),
                                ))
                                .child(self.target(
                                    "window-surface-blur",
                                    slider_row(
                                        format!("{}-wt-sbl", self.id),
                                        if locale.is_en() {
                                            format!("Window background blur: {:.0} px", app.window_surface_blur)
                                        } else {
                                            format!("窗口背景模糊: {:.0} px", app.window_surface_blur)
                                        },
                                        app.window_surface_blur,
                                        0.0,
                                        60.0,
                                        cb_wt_sbl.clone(),
                                        AppearanceSettingsCommand::SetWindowSurfaceBlur,
                                    ),
                                ))
                                .child(self.target(
                                    "window-card-opacity",
                                    slider_row(
                                        format!("{}-wt-cop", self.id),
                                        if locale.is_en() {
                                            format!("Card opacity: {:.0}%", app.window_card_opacity)
                                        } else {
                                            format!("内容卡片不透明度: {:.0}%", app.window_card_opacity)
                                        },
                                        app.window_card_opacity,
                                        0.0,
                                        100.0,
                                        cb_wt_cop.clone(),
                                        AppearanceSettingsCommand::SetWindowCardOpacity,
                                    ),
                                ))
                                .child(self.target(
                                    "window-card-blur",
                                    slider_row(
                                        format!("{}-wt-cbl", self.id),
                                        if locale.is_en() {
                                            format!("Card blur: {:.0} px", app.window_card_blur)
                                        } else {
                                            format!("内容卡片模糊: {:.0} px", app.window_card_blur)
                                        },
                                        app.window_card_blur,
                                        0.0,
                                        60.0,
                                        cb_wt_cbl.clone(),
                                        AppearanceSettingsCommand::SetWindowCardBlur,
                                    ),
                                ))
                            .into_any_element() }))),
                    )),
            )
            .child(
                div()
                    .w_full()
                    .p(px(22.0))
                    .rounded(px(18.0))
                    .bg(card_bg)
                    .border_1()
                    .border_color(border_c)
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child(l(locale, "文字与排版", "Typography & Density")),
                    )
                    .child(self.target(
                        "global-font",
                        row_item(
                            l(locale, "界面字体", "UI Font"),
                            l(
                                locale,
                                "切换内置字体或本机已安装字体族，实时应用到全应用标题与正文。",
                                "Switch built-in or installed fonts across headings and body text.",
                            ),
                            BohrSelect::new(
                                format!("{}-font-sel", self.id),
                                app.font_family.clone(),
                                font_options,
                            )
                            .open(app.font_menu_open)
                            .w(px(220.0))
                            .on_toggle(move |open, w, a| {
                                if let Some(cb) = &cb_font_tog {
                                    cb(AppearanceSettingsCommand::ToggleFontMenu(open), w, a);
                                }
                            })
                            .on_select(move |val, w, a| {
                                if let Some(cb) = &cb_font_sel {
                                    cb(
                                        AppearanceSettingsCommand::SetFontFamily(val.to_string()),
                                        w,
                                        a,
                                    );
                                }
                            })
                            .into_any_element(),
                            true,
                        ),
                    ))
                    .child(row_item(
                        l(locale, "本机字体名称", "Local Font Name"),
                        l(
                            locale,
                            "输入系统字体名称（如 Segoe UI、Microsoft YaHei），留空恢复默认。",
                            "Enter an installed font family (e.g. Segoe UI); clear to restore default.",
                        ),
                        BohrInput::new(format!("{}-local-font", self.id), local_font_val)
                            .placeholder(l(locale, "输入系统字体名...", "Enter system font name..."))
                            .commit_on_blur()
                            .on_submit(move |val, w, a| {
                                if let Some(cb) = &cb_font_local {
                                    let trimmed = val.trim();
                                    let fam = if trimmed.is_empty() {
                                        "system".to_string()
                                    } else {
                                        normalize_app_font_family(Some(&format!("local:{trimmed}")))
                                    };
                                    cb(AppearanceSettingsCommand::SetFontFamily(fam), w, a);
                                }
                            })
                            .w(px(220.0))
                            .into_any_element(),
                        true,
                    ))
                    .child(self.target(
                        "font-rendering",
                        row_item(
                            l(locale, "文字渲染", "Font Rendering"),
                            l(
                                locale,
                                "控制高分屏或标准屏上的字体锐度与平滑抗锯齿策略。",
                                "Control font crispness and antialiasing for HiDPI or standard displays.",
                            ),
                            BohrSelect::new(
                                format!("{}-rend-sel", self.id),
                                app.font_rendering.clone(),
                                rend_options,
                            )
                            .open(app.rendering_menu_open)
                            .w(px(196.0))
                            .on_toggle(move |open, w, a| {
                                if let Some(cb) = &cb_rend_tog {
                                    cb(AppearanceSettingsCommand::ToggleRenderingMenu(open), w, a);
                                }
                            })
                            .on_select(move |val, w, a| {
                                if let Some(cb) = &cb_rend_sel {
                                    cb(
                                        AppearanceSettingsCommand::SetFontRendering(val.to_string()),
                                        w,
                                        a,
                                    );
                                }
                            })
                            .into_any_element(),
                            true,
                        ),
                    ))
                    .child(self.target(
                        "ui-density",
                        row_item(
                            l(locale, "界面密度", "UI Density"),
                            l(
                                locale,
                                "调节列表行高、内边距与卡片间距密度。",
                                "Adjust list row height, padding, and card spacing.",
                            ),
                            BohrSelect::new(
                                format!("{}-dens-sel", self.id),
                                app.ui_density.clone(),
                                dens_options,
                            )
                            .open(app.density_menu_open)
                            .w(px(196.0))
                            .on_toggle(move |open, w, a| {
                                if let Some(cb) = &cb_dens_tog {
                                    cb(AppearanceSettingsCommand::ToggleDensityMenu(open), w, a);
                                }
                            })
                            .on_select(move |val, w, a| {
                                if let Some(cb) = &cb_dens_sel {
                                    cb(
                                        AppearanceSettingsCommand::SetUiDensity(val.to_string()),
                                        w,
                                        a,
                                    );
                                }
                            })
                            .into_any_element(),
                            false,
                        ),
                    )),
            );

        if let Some(extra) = self.appearance_panel.clone() {
            pane = pane.child(extra);
        }

        let _ = Hsla::white();
        pane
    }
}
