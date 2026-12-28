use super::super::WorkspacePalette;
use crate::native_style_scope::NativeStyleElement as _;
use super::{SettingsPageView, helpers::SectionColors, types::PlayingLyricsCommand as Command};
use crate::controls::{
    BohrSelect, BohrSlider, BohrSwitch, BohrSwitchSize, EditableRangeValue, SelectOption,
};
use gpui::prelude::*;
use gpui::{App, ElementId, FontWeight, SharedString, Window, div, px, rgb, rgba};
use serde_json::{Value, json};
use std::rc::Rc;

type Callback = Option<Rc<dyn Fn(Command, &mut Window, &mut App)>>;

#[derive(IntoElement)]
struct Choice {
    id: String,
    label: String,
    selected: bool,
    command: Command,
    callback: Callback,
}
impl RenderOnce for Choice {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window
            .use_keyed_state(
                ElementId::Name(format!("{}-focus", self.id).into()),
                cx,
                |_, cx| cx.focus_handle(),
            )
            .read(cx)
            .clone();
        let keyboard = self.callback.clone();
        let command = self.command.clone();
        let mouse_focus = focus.clone();
        let id = self.id.clone();
        div()
            .on_children_prepainted(move |b, _, cx| crate::audit::record(id.clone(), b, cx))
            .id(SharedString::from(self.id))
            .track_focus(&focus)
            .tab_stop(true)
            .role(gpui::Role::Button)
            .aria_label(self.label.clone())
            .px(px(14.))
            .h(px(28.))
            .flex()
            .items_center()
            .rounded(px(8.))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .when(self.selected, |d| d.bg(rgba(0x80808028)))
            .when(focus.is_focused(window), |d| {
                d.border_1().border_color(rgb(0x7aa2ff))
            })
            .on_mouse_down(gpui::MouseButton::Left, move |_, w, a| {
                w.focus(&mouse_focus, a)
            })
            .on_click(move |_, w, a| {
                if let Some(cb) = &self.callback {
                    cb(self.command.clone(), w, a)
                }
            })
            .on_key_down(move |e, w, a| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                    if let Some(cb) = &keyboard {
                        cb(command.clone(), w, a)
                    }
                    a.stop_propagation();
                }
            })
            .child(self.label)
    }
}

fn choice_group(sc: &SectionColors) -> gpui::Div {
    div()
        .p(px(4.))
        .rounded(px(12.))
        .bg(sc.inner_bg)
        .border_1()
        .border_color(sc.border_c)
        .flex()
        .gap(px(4.))
        .text_color(sc.ink)
}

impl SettingsPageView {
    fn lyric_row(
        &self,
        id: &'static str,
        title: &str,
        sub: &str,
        control: impl IntoElement,
        sc: &SectionColors,
    ) -> gpui::Div {
        self.target(id, super::helpers::settings_row(
            super::helpers::row_copy(title, sub, sc.ink, sc.muted), control,
        ))
    }
    fn lyric_choices(
        &self,
        key: &'static str,
        choices: &[(&str, Value)],
        sc: &SectionColors,
    ) -> gpui::Div {
        let mut row = choice_group(sc);
        for (label, value) in choices {
            row = row.child(Choice {
                id: format!(
                    "lyrics-{key}-{}",
                    value
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| value.to_string())
                ),
                label: (*label).into(),
                selected: self.model.playing_lyrics[key] == *value,
                command: Command::Set(key.into(), value.clone(), true),
                callback: self.actions.on_playing_lyrics.clone(),
            });
        }
        row
    }
    fn lyric_range(
        &self,
        key: &'static str,
        label: &str,
        min: f64,
        max: f64,
        step: f64,
        suffix: &str,
        default: f64,
        sc: &SectionColors,
    ) -> gpui::Div {
        let value = self.model.playing_lyrics[key].as_f64().unwrap_or(default);
        let drag = self.actions.on_playing_lyrics.clone();
        let edit = self.actions.on_playing_lyrics.clone();
        let audit_id=format!("lyrics-slider-{key}");
        div()
            .w(px(240.))
            .h(px(32.))
            .px(px(12.))
            .rounded(px(9.))
            .bg(sc.inner_bg)
            .border_1()
            .border_color(sc.border_c)
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(sc.muted)
                    .child(label.to_owned()),
            )
            .child(
                div().on_children_prepainted(move|b,_,cx|crate::audit::record(audit_id.clone(),b,cx)).flex_1().child(
                    BohrSlider::new(format!("lyrics-range-{key}"), value, min, max)
                        .step(step)
                        .on_change(move |v, commit, w, a| {
                            if let Some(cb) = &drag {
                                cb(Command::Set(key.into(), json!(v), commit), w, a)
                            }
                        }),
                ),
            )
            .child(
                EditableRangeValue::new(format!("lyrics-value-{key}"), value, min, max)
                    .step(step)
                    .suffix(suffix.to_owned())
                    .on_change(move |v, w, a| {
                        if let Some(cb) = &edit {
                            cb(Command::Set(key.into(), json!(v), true), w, a)
                        }
                    }),
            )
    }
    pub(super) fn render_lyrics(
        &self,
        pane: gpui::Div,
        _pal: &WorkspacePalette,
        sc: &SectionColors,
    ) -> gpui::Div {
        pane.child(LyricsSectionView {
            id: self.id.clone(),
            model: self.model.clone(),
            actions: self.actions.clone(),
            scroll_state: self.scroll_state.clone(),
            anchors: self.anchors.clone(),
            sc: SectionColors {
                dark: sc.dark,
                border_c: sc.border_c,
                card_bg: sc.card_bg,
                inner_bg: sc.inner_bg,
                ink: sc.ink,
                muted: sc.muted,
            },
        })
    }

    fn render_lyrics_for(&self, sc: &SectionColors, locale: crate::UiLocale) -> crate::native_style_scope::NativeStyleScope<gpui::Div> {
        let m = &self.model;
        let prefs = &m.playing_lyrics;
        let rule = || div().h(px(1.)).w_full().bg(sc.border_c);
        let heading = |text: &str| super::helpers::group_heading(text, sc.ink);
        let toggle = self.actions.on_toggle_bool.clone();
        let font_menu = self.actions.on_playing_lyrics.clone();
        let font_select = self.actions.on_playing_lyrics.clone();
        let karaoke = self.actions.on_playing_lyrics.clone();
        let mut card = div()
            .w_full()
            .p(px(24.))
            .rounded(px(20.))
            .bg(if sc.dark {
                rgb(0x181818)
            } else {
                rgb(0xffffff)
            })
            .border_1()
            .border_color(sc.border_c)
            .flex()
            .flex_col()
            .gap_0()
            .css_scope("section", &["glass-card","preview-section"]).css_id("lyrics")
            .child(div().mb(px(8.)).child(heading(crate::l(locale, "歌词来源", "Lyrics Source"))))
            .child(
                self.lyric_row(
                    "lyrics-fallback",
                    crate::l(locale, "在线歌词回退", "Online lyrics fallback"),
                    crate::l(
                        locale,
                        "本地歌词不可用时尝试在线搜索，找到后自动显示。默认关闭。",
                        "Try searching online when local lyrics are unavailable and display automatically when found. Off by default.",
                    ),
                    BohrSwitch::new("lyrics-online-fallback", m.online_lyrics_fallback)
                        .settings_style().size(BohrSwitchSize::Md)
                        .on_toggle(move |v, w, a| {
                            if let Some(cb) = &toggle {
                                cb("onlineLyricsFallback", v, w, a)
                            }
                        }),
                    sc,
                ),
            )
            .child(self.target(
                "playing-lyrics",
                div().mt(px(24.)).mb(px(8.)).child(heading(crate::l(locale, "播放页歌词", "Now Playing Lyrics"))),
            ))
            .child(self.lyric_row(
                "lyrics-page-style",
                crate::l(locale, "播放页样式", "Now Playing style"),
                crate::l(
                    locale,
                    "Apple Music 风格用封面颜色铺满整页，歌词靠右竖排滚动。两种样式也可以在播放页里随时切换。",
                    "The Apple Music style fills the page with the cover's colors and scrolls lyrics on the right. You can also switch on the Now Playing page.",
                ),
                choice_group(sc).children([(false, crate::l(locale, "经典", "Classic")), (true, "Apple Music")].map(|(apple, label)| Choice {
                    id: format!("lyrics-page-{}", if apple { "apple" } else { "classic" }),
                    label: label.into(),
                    selected: m.apple_lyrics_page == apple,
                    command: Command::ApplePage(apple),
                    callback: self.actions.on_playing_lyrics.clone(),
                })),
                sc,
            ))
            .child(self.target(
                "lyrics-customizer",
                div().mt(px(4.)).mb(px(18.)).child(LyricStudioCard {
                    locale,
                    callback: self.actions.on_playing_lyrics.clone(),
                    ink: sc.ink,
                    muted: sc.muted,
                    border: sc.border_c,
                }),
            ))
            .child(rule())
            .child(
                self.lyric_row(
                    "lyrics-font",
                    crate::l(locale, "歌词字体", "Lyrics font"),
                    crate::l(
                        locale,
                        "主播放页歌词使用的字体，默认跟随界面字体。",
                        "Font used on the Now Playing lyrics view; follows UI font by default.",
                    ),
                    BohrSelect::new(
                        "lyrics-font-family",
                        prefs["fontFamily"].as_str().unwrap_or("inherit").to_owned(),
                        [
                            ("inherit", crate::l(locale, "跟随界面字体", "Follow UI font")),
                            ("system", crate::l(locale, "系统默认 (System)", "System default")),
                            ("inter", "Inter / Roboto"),
                            ("lxgw", crate::l(locale, "霞鹜文楷 (LXGW)", "LXGW WenKai")),
                            ("sarasa", "Sarasa Gothic"),
                            ("comic", "Comic Sans MS"),
                            ("custom", crate::l(locale, "自定义字体（在播放页设置）", "Custom font (set in Now Playing)")),
                        ]
                        .into_iter()
                        .map(|(v, l)| SelectOption::new(v, l))
                        .collect(),
                    )
                    .settings_style()
                    .w(px(200.))
                    .open(m.playing_lyrics_menu)
                    .on_toggle(move |v, w, a| {
                        if let Some(cb) = &font_menu {
                            cb(Command::Menu(v), w, a)
                        }
                    })
                    .on_select(move |v, w, a| {
                        if let Some(cb) = &font_select {
                            cb(
                                Command::Set("fontFamily".into(), json!(v.as_str()), true),
                                w,
                                a,
                            )
                        }
                    }),
                    sc,
                ),
            )
            .child(rule())
            .child(self.lyric_row(
                "lyrics-align",
                crate::l(locale, "歌词对齐", "Lyrics alignment"),
                crate::l(
                    locale,
                    "歌词整行在播放页中的水平对齐方式。",
                    "Horizontal alignment of lyric lines on the Now Playing screen.",
                ),
                self.lyric_choices(
                    "align",
                    &[
                        (crate::l(locale, "居中对齐", "Center"), json!("center")),
                        (crate::l(locale, "靠左对齐", "Left"), json!("left")),
                        (crate::l(locale, "靠右对齐", "Right"), json!("right")),
                    ],
                    sc,
                ),
                sc,
            ))
            .child(rule())
            .child(self.lyric_row(
                "lyrics-size",
                crate::l(locale, "歌词字号", "Lyrics font size"),
                crate::l(
                    locale,
                    "普通行的基准字号，当前行与翻译行按比例跟随。",
                    "Base font size for normal lines; active and translated lines scale proportionally.",
                ),
                self.lyric_range("fontSize", crate::l(locale, "字号", "Size"), 12., 48., 1., " px", 30., sc),
                sc,
            ))
            .child(rule())
            .child(
                self.lyric_row(
                    "lyrics-word-highlight",
                    crate::l(locale, "逐字高亮", "Word-by-word highlight"),
                    crate::l(
                        locale,
                        "按逐字时间戳显示扫光效果。",
                        "Display karaoke sweep highlights using per-word timestamps.",
                    ),
                    BohrSwitch::new(
                        "lyrics-karaoke",
                        prefs["karaokeEnabled"].as_bool().unwrap_or(true),
                    )
                    .settings_style().size(BohrSwitchSize::Md)
                    .on_toggle(move |v, w, a| {
                        if let Some(cb) = &karaoke {
                            cb(Command::Set("karaokeEnabled".into(), json!(v), true), w, a)
                        }
                    }),
                    sc,
                ),
            );
        let expanded = m.playing_lyrics_details
            || m.active_anchor.as_deref().is_some_and(|id| {
                matches!(
                    id,
                    "lyrics-style-details"
                        | "lyrics-weight"
                        | "lyrics-line-gap"
                        | "lyrics-dim"
                        | "lyrics-focus"
                        | "lyrics-color"
                )
            });
        let custom = prefs["colorMode"] == "custom";
        let mut details = div()
            .p(px(16.))
            .border_t_1()
            .border_color(sc.border_c)
            .flex()
            .flex_col()
            .child(
                div()
                    .mt(px(4.))
                    .mb(px(16.))
                    .text_size(px(13.))
                    .line_height(px(21.45))
                    .text_color(sc.muted)
                    .child(crate::l(
                        locale,
                        "需要微调文字粗细、间距、聚焦和配色，或分别设置翻译与罗马音时展开。",
                        "Expand to fine-tune font weight, line spacing, focus lines, colors, or customize translations and romanization.",
                    )),
            );
        if expanded {
            details = details
                .child(rule())
                .child(self.lyric_row(
                    "lyrics-weight",
                    crate::l(locale, "歌词字重", "Font weight"),
                    crate::l(locale, "歌词文字的粗细，数值越大越粗。", "Weight of lyric text; higher values are bolder."),
                    self.lyric_range("fontWeight", crate::l(locale, "字重", "Weight"), 400., 700., 100., "", 600., sc),
                    sc,
                ))
                .child(rule())
                .child(self.lyric_row(
                    "lyrics-line-gap",
                    crate::l(locale, "歌词行距", "Line spacing"),
                    crate::l(locale, "相邻歌词行之间的行高倍数。", "Line-height multiplier between lyric lines."),
                    self.lyric_range("lineHeight", crate::l(locale, "行距", "Spacing"), 1.1, 2.8, 0.05, "", 1.85, sc),
                    sc,
                ))
                .child(rule())
                .child(self.lyric_row(
                    "lyrics-dim",
                    crate::l(locale, "未播放暗度", "Inactive opacity"),
                    crate::l(locale, "尚未唱到的歌词行保留多少亮度，数值越低越暗。", "Opacity kept for non-active lyric lines; lower values are dimmer."),
                    self.lyric_range("inactiveOpacity", crate::l(locale, "暗度", "Opacity"), 10., 100., 5., "%", 100., sc),
                    sc,
                ))
                .child(rule())
                .child(self.lyric_row(
                    "lyrics-focus",
                    crate::l(locale, "聚焦行数", "Focus lines"),
                    crate::l(locale, "只清晰显示当前行附近的若干行，其余淡出。", "Keep only a few lines near the active line sharp while fading others."),
                    self.lyric_choices(
                        "focusLineCount",
                        &[
                            (crate::l(locale, "全部", "All"), json!("all")),
                            (crate::l(locale, "1 行", "1 line"), json!(1)),
                            (crate::l(locale, "3 行", "3 lines"), json!(3)),
                            (crate::l(locale, "5 行", "5 lines"), json!(5)),
                        ],
                        sc,
                    ),
                    sc,
                ))
                .child(rule())
                .child(self.lyric_row(
                    "lyrics-color",
                    crate::l(locale, "歌词颜色", "Lyrics colors"),
                    crate::l(locale, "跟随主题自动取色，或手动指定正文、当前行与扫光颜色。", "Follow theme colors automatically or pick custom colors for body, active line, and karaoke sweep."),
                    self.lyric_choices(
                        "colorMode",
                        &[
                            (crate::l(locale, "跟随主题", "Follow theme"), json!("theme")),
                            (crate::l(locale, "自定义", "Custom"), json!("custom")),
                        ],
                        sc,
                    ),
                    sc,
                ));
            if custom {
                let mut colors = div().flex().items_center().gap(px(10.));
                for (key, label) in [
                    ("textColor", crate::l(locale, "正文", "Body")),
                    ("activeColor", crate::l(locale, "当前行", "Active")),
                    ("karaokeColor", crate::l(locale, "扫光", "Sweep")),
                ] {
                    let color = rgb(u32::from_str_radix(
                        prefs[key]
                            .as_str()
                            .unwrap_or("#ffffff")
                            .trim_start_matches('#'),
                        16,
                    )
                    .unwrap_or(0xffffff));
                    colors = colors.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .rounded(px(8.))
                            .bg(sc.inner_bg)
                            .border_1()
                            .border_color(sc.border_c)
                            .child(Choice {
                                id: format!("lyrics-color-{key}"),
                                label: label.into(),
                                selected: false,
                                command: Command::Color(key.into()),
                                callback: self.actions.on_playing_lyrics.clone(),
                            })
                            .child(div().mr(px(8.)).size(px(22.)).rounded(px(4.)).bg(color)),
                    );
                }
                details = details.child(rule()).child(self.lyric_row(
                    "lyrics-custom-colors",
                    crate::l(locale, "自定义歌词配色", "Custom lyrics palette"),
                    crate::l(locale, "分别指定普通行、当前行和逐字扫光使用的颜色。", "Specify separate colors for normal lines, active line, and word sweep."),
                    colors,
                    sc,
                ));
            }
        }
        card = card.child(self.target(
            "lyrics-style-details",
            LyricDisclosure {
                expanded,
                custom,
                locale,
                callback: self.actions.on_playing_lyrics.clone(),
                content: Some(self.disclosure("lyrics-style-details",expanded.then(||details.into_any_element()))),
                ink: sc.ink,
                muted: sc.muted,
                border: sc.border_c,
            },
        ));
        if !m.playing_lyrics_error.is_empty() {
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .text_size(px(13.))
                    .text_color(rgb(0xfca5a5))
                    .child(m.playing_lyrics_error.clone())
                    .child(Choice {
                        id: "lyrics-retry-save".into(),
                        label: crate::l(locale, "重试保存", "Retry Save").into(),
                        selected: false,
                        command: Command::RetrySave,
                        callback: self.actions.on_playing_lyrics.clone(),
                    }),
            );
        }
        card.child(div().mt(px(24.)).child(self.render_desktop_lyrics_for(sc, locale)))
    }
}

#[derive(IntoElement)]
struct LyricsSectionView {
    id: ElementId,
    model: super::SettingsPageModel,
    actions: super::SettingsPageActions,
    scroll_state: Option<gpui::Entity<super::SettingsScrollState>>,
    anchors: Option<super::SettingsAnchors>,
    sc: SectionColors,
}

impl RenderOnce for LyricsSectionView {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = cx
            .try_global::<crate::ActiveLocaleState>()
            .map(|s| s.0)
            .unwrap_or_else(|| crate::UiLocale::from_code(&self.model.language_ui.locale));
        let mut view = SettingsPageView::new(self.id, self.model).actions(self.actions);
        view.scroll_state = self.scroll_state;
        view.anchors = self.anchors;
        view.render_lyrics_for(&self.sc, locale)
    }
}

#[derive(IntoElement)]
struct LyricDisclosure {
    expanded: bool,
    custom: bool,
    locale: crate::UiLocale,
    callback: Callback,
    content: Option<gpui::AnyElement>,
    ink: gpui::Rgba,
    muted: gpui::Rgba,
    border: gpui::Rgba,
}
impl RenderOnce for LyricDisclosure {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = self.locale;
        let focus = w
            .use_keyed_state("lyrics-disclosure-focus", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let keyboard = self.callback.clone();
        let mouse = self.callback;
        let expanded = self.expanded;
        let trigger = div()
            .on_children_prepainted(|b, _, cx| crate::audit::record("lyrics-details".into(), b, cx))
            .id("lyrics-details")
            .track_focus(&focus)
            .tab_stop(true)
            .role(gpui::Role::Button)
            .aria_expanded(expanded)
            .aria_label(crate::l(locale, "更多歌词样式", "More Lyrics Styles"))
            .cursor_pointer()
            .w_full()
            .px(px(16.))
            .py(px(14.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| w.focus(&focus, cx))
            .on_click(move |_, w, cx| {
                if let Some(cb) = &mouse {
                    cb(Command::Details(!expanded), w, cx)
                }
            })
            .on_key_down(move |e, w, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                    if let Some(cb) = &keyboard {
                        cb(Command::Details(!expanded), w, cx)
                    }
                    cx.stop_propagation();
                }
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(self.ink)
                            .child(crate::l(locale, "更多歌词样式", "More Lyrics Styles")),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(19.2))
                            .text_color(self.muted)
                            .child(if self.custom {
                                crate::l(locale, "自定义配色", "Custom colors")
                            } else {
                                crate::l(locale, "跟随主题配色", "Following theme colors")
                            }),
                    ),
            )
            .child(crate::icons::prime_icon(
                if expanded {
                    "chevron-up"
                } else {
                    "chevron-down"
                },
                px(14.),
                self.muted,
            ));
        div()
            .w_full()
            .rounded(px(14.))
            .border_1()
            .border_color(self.border)
            .bg(rgba(0x8080800d))
            .child(trigger)
            .children(self.content)
    }
}

/// The front door to the lyric drawer: a miniature of the playing-page stage
/// (one line mid-sweep) beside a single, obvious action.
#[derive(IntoElement)]
struct LyricStudioCard {
    locale: crate::UiLocale,
    callback: Callback,
    ink: gpui::Rgba,
    muted: gpui::Rgba,
    border: gpui::Rgba,
}
impl RenderOnce for LyricStudioCard {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = self.locale;
        let p = crate::ActiveThemeState::global(cx).palette.clone();
        let focus = w
            .use_keyed_state("lyrics-studio-focus", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let white = gpui::white();
        let (mouse, keyboard, button) = (self.callback.clone(), self.callback.clone(), self.callback);
        let open = move |cb: &Callback, w: &mut Window, cx: &mut App| {
            if let Some(cb) = cb {
                cb(Command::OpenEditor, w, cx)
            }
        };
        let line = |text: &'static str, size: f32, weight: FontWeight, color: gpui::Hsla| {
            div()
                .text_size(px(size))
                .line_height(px((size * 1.35).round()))
                .font_weight(weight)
                .text_color(color)
                .whitespace_nowrap()
                .child(text)
        };
        let stage = div()
            .relative()
            .flex_none()
            .w(px(156.))
            .h(px(100.))
            .rounded(px(16.))
            .overflow_hidden()
            .bg(rgb(0x05070c))
            .child(
                div().absolute().inset_0().bg(gpui::linear_gradient(
                    135.,
                    gpui::linear_color_stop(p.primary.opacity(0.55), 0.),
                    gpui::linear_color_stop(p.primary.opacity(0.), 0.75),
                )),
            )
            .child(
                div()
                    .absolute()
                    .left(px(8.))
                    .top(px(40.))
                    .w(px(3.))
                    .h(px(20.))
                    .rounded_full()
                    .bg(p.primary),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .pl(px(18.))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap(px(1.))
                    .child(line("晚风吹过旧街口", 10.5, FontWeight::MEDIUM, white.opacity(0.38)))
                    .child(
                        div()
                            .flex()
                            .child(line("旋律穿", 17., FontWeight::BOLD, white))
                            .child(line("过夜色", 17., FontWeight::BOLD, white.opacity(0.36))),
                    )
                    .child(line("The melody crosses the night", 9.5, FontWeight::NORMAL, white.opacity(0.55))),
            );
        let primary = p.primary;
        let hover_bg = p.primary.opacity(0.07);
        let hover_border = p.primary.opacity(0.45);
        let action = div()
            .on_children_prepainted(|b, _, cx| crate::audit::record("lyrics-open-editor".into(), b, cx))
            .id("lyrics-open-editor")
            .role(gpui::Role::Button)
            .aria_label(crate::l(locale, "打开歌词个性化", "Open Lyric Style"))
            .flex_none()
            .h(px(34.))
            .pl(px(16.))
            .pr(px(12.))
            .rounded_full()
            .flex()
            .items_center()
            .gap(px(6.))
            .bg(p.primary)
            .text_color(p.on_accent)
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .group_hover("lyrics-studio", move |s| s.bg(p.primary_hover))
            .on_click(move |_, w, cx| {
                cx.stop_propagation();
                open(&button, w, cx)
            })
            .child(crate::l(locale, "打开", "Open"))
            .child(crate::icons::prime_icon("arrow-right", px(12.), p.on_accent));
        div()
            .id("lyrics-studio")
            .group("lyrics-studio")
            .track_focus(&focus)
            .tab_stop(true)
            .role(gpui::Role::Button)
            .aria_label(crate::l(locale, "歌词个性化", "Lyric Style"))
            .cursor_pointer()
            .w_full()
            .p(px(12.))
            .rounded(px(20.))
            .border_1()
            .border_color(self.border)
            .bg(rgba(0x8080800d))
            .flex()
            .items_center()
            .gap(px(18.))
            .hover(move |s| s.bg(hover_bg).border_color(hover_border))
            .when(focus.is_focused(w), |d| d.border_color(primary))
            .on_mouse_down(gpui::MouseButton::Left, {
                let focus = focus.clone();
                move |_, w, cx| w.focus(&focus, cx)
            })
            .on_click(move |_, w, cx| open(&mouse, w, cx))
            .on_key_down(move |e, w, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                    open(&keyboard, w, cx);
                    cx.stop_propagation();
                }
            })
            .child(stage)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(self.ink)
                            .child(crate::l(locale, "歌词个性化", "Lyric Style")),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .line_height(px(19.))
                            .text_color(self.muted)
                            .child(crate::l(
                                locale,
                                "字体、字号、颜色、衬底与动效，打开后在播放页上实时预览。",
                                "Fonts, sizes, colors, surfaces and motion, previewed live on the Now Playing page.",
                            )),
                    )
                    .child(
                        div()
                            .mt(px(2.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(11.5))
                            .text_color(self.muted)
                            .child(crate::icons::prime_icon("info-circle", px(11.), self.muted))
                            .child(crate::l(
                                locale,
                                "播放页右键背景，或点歌词旁的 Aa 按钮，也能随时打开",
                                "Also from the Now Playing background menu, or the Aa button beside the lyrics",
                            )),
                    ),
            )
            .child(action)
    }
}
