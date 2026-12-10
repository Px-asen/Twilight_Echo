use super::{DesktopLyricsCommand as Command, SettingsPageView, helpers::SectionColors};
use crate::controls::{BohrSelect, BohrSlider, SelectOption};
use gpui::{FontWeight, SharedString, div, prelude::*, px, rgb};
use serde_json::{Value, json};
#[path = "desktop_lyrics_preview.rs"]
mod preview;

impl SettingsPageView {
    fn dl_row(&self, title: &str, control: impl IntoElement, sc: &SectionColors) -> gpui::Div {
        div()
            .w_full()
            .min_h(px(48.))
            .py(px(6.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .border_b_1()
            .border_color(sc.border_c)
            .text_size(px(14.))
            .text_color(sc.ink)
            .child(div().flex_1().min_w_0().child(title.to_owned()))
            .child(div().w(px(220.)).child(control))
    }
    fn dl_check(
        &self,
        key: &'static str,
        id: &'static str,
        title: &'static str,
        sc: &SectionColors,
    ) -> gpui::Div {
        let checked = self.model.desktop_lyrics[key].as_bool().unwrap_or(false);
        let cb = self.actions.on_desktop_lyrics.clone();
        let control = div()
            .on_children_prepainted(move |bounds, _, cx| {
                crate::audit::record(format!("desktop-{key}"), bounds, cx)
            })
            .id(SharedString::from(format!("desktop-{key}")))
            .role(gpui::Role::CheckBox)
            .aria_label(title)
            .focusable()
            .tab_stop(true)
            .focus_visible(|s| s.bg(rgb(0x2563eb).opacity(0.10)))
            .cursor_pointer()
            .w_full()
            .min_h(px(48.))
            .py(px(6.))
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(sc.border_c)
            .text_size(px(14.))
            .text_color(sc.ink)
            .on_click(move |_, w, a| {
                if let Some(cb) = &cb {
                    cb(Command::Patch(json!({key:!checked})), w, a);
                }
            })
            .child(title)
            .child(
                div()
                    .size(px(16.))
                    .rounded(px(3.))
                    .border_1()
                    .border_color(if checked { rgb(0x3b82f6) } else { sc.muted })
                    .when(checked, |d| d.bg(rgb(0x2563eb)))
                    .text_color(rgb(0xffffff))
                    .text_size(px(11.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(checked, |d| d.child("✓")),
            );
        self.target(id, control)
    }
    fn dl_select(
        &self,
        key: &'static str,
        id: &'static str,
        label: &str,
        opts: Vec<SelectOption>,
        sc: &SectionColors,
    ) -> gpui::Div {
        let v = &self.model.desktop_lyrics[key];
        let selected = v.as_str().map(str::to_owned).unwrap_or_else(|| {
            v.as_f64()
                .filter(|n| n.fract() == 0.)
                .map(|n| format!("{n:.0}"))
                .unwrap_or_else(|| v.to_string())
        });
        let toggle = self.actions.on_desktop_lyrics.clone();
        let select = toggle.clone();
        let number = v.is_number();
        let boolean = v.is_boolean();
        self.target(
            id,
            self.dl_row(
                label,
                BohrSelect::new(format!("desktop-{key}"), selected, opts)
                    .settings_style()
                    .w_full()
                    .open(self.model.desktop_lyrics_menu.as_deref() == Some(key))
                    .on_toggle(move |open, w, a| {
                        if let Some(cb) = &toggle {
                            cb(Command::Menu(key.into(), open), w, a);
                        }
                    })
                    .on_select(move |v, w, a| {
                        if let Some(cb) = &select {
                            let value = if number || boolean {
                                serde_json::from_str::<Value>(v).unwrap_or(Value::Null)
                            } else {
                                json!(v.as_str())
                            };
                            let mut patch = json!({key:value});
                            if key == "writingMode" {
                                let vertical = v.as_str() == "vertical";
                                patch["windowWidth"] = json!(if vertical { 176 } else { 960 });
                                patch["windowHeight"] = json!(if vertical { 610 } else { 196 });
                            }
                            cb(Command::Patch(patch), w, a);
                        }
                    }),
                sc,
            ),
        )
    }
    fn dl_range(
        &self,
        key: &'static str,
        id: &'static str,
        label: &str,
        unit: &str,
        min: f64,
        max: f64,
        step: f64,
        sc: &SectionColors,
    ) -> gpui::Div {
        let value = self.model.desktop_lyrics[key].as_f64().unwrap_or(min);
        let cb = self.actions.on_desktop_lyrics.clone();
        let slider = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div().flex_1().child(
                    BohrSlider::new(format!("desktop-{key}"), value, min, max)
                        .step(step)
                        .on_change(move |v, committed, w, a| {
                            if committed {
                                if let Some(cb) = &cb {
                                    cb(Command::Patch(json!({key:v.round() as i64})), w, a);
                                }
                            }
                        }),
                ),
            )
            .child(
                div()
                    .w(px(64.))
                    .text_right()
                    .text_color(sc.muted)
                    .child(format!("{value:.0} {unit}")),
            );
        self.target(id, self.dl_row(label, slider, sc))
    }
    pub(super) fn render_desktop_lyrics(&self, sc: &SectionColors) -> gpui::Div {
        let locale = crate::UiLocale::from_code(&self.model.language_ui.locale);
        self.render_desktop_lyrics_for(sc, locale)
    }

    pub(super) fn render_desktop_lyrics_for(
        &self,
        sc: &SectionColors,
        locale: crate::UiLocale,
    ) -> gpui::Div {
        let prefs = &self.model.desktop_lyrics;
        let options = |v: &[(&str, &str)]| {
            v.iter()
                .map(|(k, v)| SelectOption::new(k.to_string(), v.to_string()))
                .collect()
        };
        let heading = |name: &str| {
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::BOLD)
                .text_color(sc.muted)
                .child(name.to_owned())
        };
        let group = || div().w_full().flex().flex_col().gap(px(8.));
        let mut pane = group()
            .gap(px(16.))
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(sc.ink)
                    .child(crate::l(locale, "桌面与任务栏歌词", "Desktop & Taskbar Lyrics")),
            )
            .child(
                group()
                    .gap_0()
                    .child(self.dl_check("enabled", "desktop-enabled", crate::l(locale, "启用桌面歌词", "Enable desktop lyrics"), sc))
                    .child(self.dl_check("alwaysOnTop", "desktop-on-top", crate::l(locale, "启用歌词总在最前", "Always on top"), sc))
                    .child(self.dl_check(
                        "translationVisible",
                        "desktop-translation",
                        crate::l(locale, "外文歌词显示翻译", "Show translation for foreign lyrics"),
                        sc,
                    ))
                    .child(self.dl_check(
                        "romanizationVisible",
                        "desktop-romanization",
                        crate::l(locale, "外文歌词显示音译", "Show romanization for foreign lyrics"),
                        sc,
                    )),
            )
            .child(self.dl_select(
                "placement",
                "desktop-placement",
                crate::l(locale, "显示位置", "Placement"),
                options(&[
                    ("desktop", crate::l(locale, "桌面悬浮", "Desktop floating")),
                    ("taskbar", crate::l(locale, "任务栏歌词", "Taskbar lyrics")),
                ]),
                sc,
            ));
        if prefs["placement"] == "taskbar" {
            pane=pane.child(div().text_size(px(13.)).text_color(sc.muted).child(crate::l(locale, "歌词浮层显示在主屏任务栏区域，支持显示翻译，鼠标可穿透。调整位置避开应用图标；自动隐藏任务栏时显示在屏幕底部。", "The lyrics overlay sits on the primary taskbar, supports translations, and clicks through. Adjust offset to avoid app icons; displays near screen bottom when taskbar auto-hides.")))
                .child(self.dl_range("taskbarOffset","desktop-taskbar-offset",crate::l(locale, "横向位置", "Horizontal offset"),"%",0.,100.,1.,sc))
                .child(self.dl_range("taskbarWidth","desktop-taskbar-width",crate::l(locale, "显示宽度", "Display width"),"px",160.,800.,10.,sc))
                .child(self.dl_range("taskbarFontSize","desktop-taskbar-font",crate::l(locale, "任务栏字号", "Taskbar font size"),"px",12.,28.,1.,sc));
        }
        pane = pane
            .child(
                group()
                    .child(heading(crate::l(locale, "文字样式", "Typography")))
                    .child(self.dl_select(
                        "fontFamily",
                        "desktop-font",
                        crate::l(locale, "字体", "Font"),
                        options(&[
                            ("MiSans", "MiSans Light"),
                            ("follow", crate::l(locale, "跟随播放器", "Follow player")),
                            ("system", crate::l(locale, "系统字体", "System font")),
                            ("Microsoft YaHei UI", crate::l(locale, "微软雅黑", "Microsoft YaHei UI")),
                            ("lxgw", crate::l(locale, "霞鹜文楷", "LXGW WenKai")),
                            ("sarasa", crate::l(locale, "更纱黑体", "Sarasa Gothic")),
                        ]),
                        sc,
                    ))
                    .child(
                        self.dl_select(
                            "fontSize",
                            "desktop-font-size",
                            crate::l(locale, "字号", "Font size"),
                            (20..=64)
                                .map(|n| SelectOption::new(n.to_string(), n.to_string()))
                                .collect(),
                            sc,
                        ),
                    )
                    .child(
                        self.dl_select(
                            "fontWeight",
                            "desktop-font-weight",
                            crate::l(locale, "字粗", "Font weight"),
                            (400..=800)
                                .step_by(50)
                                .map(|n| {
                                    SelectOption::new(
                                        n.to_string(),
                                        match n {
                                            400 => crate::l(locale, "标准", "Regular").into(),
                                            500 => crate::l(locale, "中等", "Medium").into(),
                                            600 => crate::l(locale, "半粗", "Semibold").into(),
                                            700 => crate::l(locale, "加粗", "Bold").into(),
                                            800 => crate::l(locale, "特粗", "Extrabold").into(),
                                            _ => n.to_string(),
                                        },
                                    )
                                })
                                .collect(),
                            sc,
                        ),
                    )
                    .child(self.dl_select(
                        "textOutline",
                        "desktop-outline",
                        crate::l(locale, "描边", "Outline"),
                        options(&[
                            ("true", crate::l(locale, "有描边", "Enabled")),
                            ("false", crate::l(locale, "无描边", "None")),
                        ]),
                        sc,
                    )),
            )
            .child(
                group()
                    .child(heading(crate::l(locale, "调整排版样式", "Layout & Alignment")))
                    .child(self.dl_select(
                        "displayMode",
                        "desktop-lines",
                        crate::l(locale, "显示行数", "Display lines"),
                        options(&[
                            ("double", crate::l(locale, "双行显示", "Double line")),
                            ("single", crate::l(locale, "单行显示", "Single line")),
                        ]),
                        sc,
                    ))
                    .child(self.dl_select(
                        "writingMode",
                        "desktop-writing",
                        crate::l(locale, "文字排列", "Writing direction"),
                        options(&[
                            ("horizontal", crate::l(locale, "横排显示", "Horizontal")),
                            ("vertical", crate::l(locale, "竖排显示", "Vertical")),
                        ]),
                        sc,
                    ))
                    .child(self.dl_select(
                        "textAlign",
                        "desktop-align",
                        crate::l(locale, "对齐方式", "Alignment"),
                        options(&[
                            ("left", crate::l(locale, "居左", "Left")),
                            ("center", crate::l(locale, "居中", "Center")),
                            ("right", crate::l(locale, "居右", "Right")),
                        ]),
                        sc,
                    )),
            )
            .child(group().child(heading(crate::l(locale, "更改配色方案", "Color Palette"))).child(self.dl_select(
                "palette",
                "desktop-palette",
                crate::l(locale, "配色方案", "Color scheme"),
                options(&[
                    ("sunset", crate::l(locale, "落日晖", "Sunset Glow")),
                    ("accent", crate::l(locale, "封面强调色", "Cover accent")),
                    ("twilight", "Twilight"),
                    ("warm", crate::l(locale, "暖白", "Warm White")),
                    ("custom", crate::l(locale, "自定义", "Custom")),
                ]),
                sc,
            )));
        for (key, id, label) in [
            ("customActiveColor", "desktop-active-color", crate::l(locale, "已播放", "Active")),
            ("customInactiveColor", "desktop-inactive-color", crate::l(locale, "未播放", "Inactive")),
        ] {
            let cb = self.actions.on_desktop_lyrics.clone();
            let color = lyrics_colors(prefs).0;
            let color = if key == "customActiveColor" {
                color
            } else {
                lyrics_colors(prefs).1
            };
            pane = pane.child(
                self.target(
                    id,
                    self.dl_row(
                        label,
                        div()
                            .id(SharedString::from(format!("desktop-{key}")))
                            .role(gpui::Role::Button)
                            .aria_label(if locale.is_en() {
                                format!("{label} lyrics color")
                            } else {
                                format!("{label}歌词颜色")
                            })
                            .focusable()
                            .tab_stop(true)
                            .focus_visible(|s| s.rounded(px(4.)).bg(rgb(0x2563eb).opacity(0.10)))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(8.))
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &cb {
                                    cb(Command::Color(key.into()), w, a);
                                }
                            })
                            .child(div().size(px(24.)).rounded_full().bg(color))
                            .child(label),
                        sc,
                    ),
                ),
            );
        }
        let vertical = prefs["writingMode"] == "vertical";
        let preview = self.target("desktop-preview", preview::DesktopLyricsPreview(prefs.clone()));
        pane = pane
            .child(group().child(heading(crate::l(locale, "预览", "Preview"))).child(preview))
            .child(
                group()
                    .child(heading(crate::l(locale, "窗口", "Window")))
                    .child(self.dl_range(
                        "windowWidth",
                        "desktop-width",
                        crate::l(locale, "宽度", "Width"),
                        "px",
                        if vertical { 160. } else { 480. },
                        if vertical { 480. } else { 1920. },
                        if vertical { 4. } else { 10. },
                        sc,
                    ))
                    .child(self.dl_range(
                        "windowHeight",
                        "desktop-height",
                        crate::l(locale, "高度", "Height"),
                        "px",
                        if vertical { 360. } else { 140. },
                        if vertical { 960. } else { 320. },
                        if vertical { 10. } else { 4. },
                        sc,
                    ))
                    .child(self.dl_check("locked", "desktop-locked", crate::l(locale, "锁定并穿透点击", "Lock & click-through"), sc))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(sc.muted)
                            .child(crate::l(
                                locale,
                                "使用 Ctrl + Alt + L 或托盘菜单解锁",
                                "Unlock with Ctrl + Alt + L or the tray menu",
                            )),
                    ),
            );
        let advanced = self.model.desktop_lyrics_advanced
            || self.model.active_anchor.as_deref().is_some_and(|s| {
                matches!(
                    s,
                    "desktop-line-gap"
                        | "desktop-background-opacity"
                        | "desktop-shadow"
                        | "desktop-lyrics-advanced"
                )
            });
        let cb = self.actions.on_desktop_lyrics.clone();
        pane = pane.child(
            div()
                .id("desktop-advanced")
                .role(gpui::Role::Button)
                .aria_label(crate::l(locale, "高级显示设置", "Advanced Display Settings"))
                .focusable()
                .tab_stop(true)
                .focus_visible(|s| s.rounded(px(4.)).bg(rgb(0x2563eb).opacity(0.10)))
                .cursor_pointer()
                .text_color(sc.ink)
                .text_size(px(14.))
                .on_click(move |_, w, a| {
                    if let Some(cb) = &cb {
                        cb(Command::Advanced(!advanced), w, a);
                    }
                })
                .child(format!(
                    "{} {}",
                    if advanced { "▾" } else { "▸" },
                    crate::l(locale, "高级显示设置", "Advanced Display Settings")
                )),
        );
        if advanced {
            pane = pane
                .child(self.dl_range("lineGap", "desktop-line-gap", crate::l(locale, "行距", "Line gap"), "px", 0., 24., 1., sc))
                .child(self.dl_range(
                    "inactiveOpacity",
                    "desktop-inactive-opacity",
                    crate::l(locale, "未播放透明度", "Inactive opacity"),
                    "%",
                    20.,
                    80.,
                    1.,
                    sc,
                ))
                .child(self.dl_range(
                    "backgroundOpacity",
                    "desktop-background-opacity",
                    crate::l(locale, "背景透明度", "Background opacity"),
                    "%",
                    0.,
                    60.,
                    1.,
                    sc,
                ))
                .child(self.dl_range(
                    "shadowStrength",
                    "desktop-shadow",
                    crate::l(locale, "阴影强度", "Shadow strength"),
                    "%",
                    0.,
                    100.,
                    1.,
                    sc,
                ))
                .child(self.dl_range(
                    "motionIntensity",
                    "desktop-motion",
                    crate::l(locale, "动效强度", "Motion intensity"),
                    "%",
                    0.,
                    100.,
                    1.,
                    sc,
                ))
                .child(self.dl_check("hideWhenPaused", "desktop-hide-paused", crate::l(locale, "暂停后隐藏", "Hide when paused"), sc));
            if prefs["hideWhenPaused"] == true {
                pane = pane.child(self.dl_range(
                    "pauseHideDelaySeconds",
                    "desktop-hide-delay",
                    crate::l(locale, "隐藏延迟", "Hide delay"),
                    crate::l(locale, "秒", "s"),
                    2.,
                    30.,
                    1.,
                    sc,
                ));
            }
        }
        if !self.model.desktop_lyrics_error.is_empty() {
            pane = pane.child(
                div()
                    .text_size(px(13.))
                    .text_color(rgb(0xfca5a5))
                    .child(self.model.desktop_lyrics_error.clone()),
            );
        }
        self.target("desktopLyrics", pane)
    }
}

fn lyrics_colors(s: &Value) -> (gpui::Rgba, gpui::Rgba) {
    let (a, b) = match s["palette"].as_str().unwrap_or("sunset") {
        "twilight" => ("#9b8cff", "#ddd7ff"),
        "warm" => ("#fff1d6", "#fff7e8"),
        "accent" => (s["accentColor"].as_str().unwrap_or("#7aa2ff"), "#ffffff"),
        "custom" => (
            s["customActiveColor"].as_str().unwrap_or("#f3a6a6"),
            s["customInactiveColor"].as_str().unwrap_or("#f4e4df"),
        ),
        _ => ("#f3a6a6", "#f4e4df"),
    };
    let color =
        |s: &str| rgb(u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0xffffff));
    (color(a), color(b))
}
