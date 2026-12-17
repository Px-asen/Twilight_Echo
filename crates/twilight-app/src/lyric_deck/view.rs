use super::*;
use gpui::{AnyElement, Div, FontWeight, Hsla, Render, WeakEntity, Window, div, px, rgb, rgba};
use twilight_core::twilight_media::lyrics::LyricSource;
use twilight_ui::{ActiveThemeState, BohrInput, BohrSelect, SelectOption};
const OPT: [(&str, Sel, &str); 5] = [
    ("automatic", Sel::Automatic, "自动"),
    ("local", Sel::Local, "本地"),
    ("amll", Sel::Amll, "AMLL TTML"),
    ("provider", Sel::Provider, "Provider"),
    ("manual", Sel::Manual, "手写"),
];
fn label(s: Option<LyricSource>, text: &Option<String>) -> &'static str {
    if text.as_ref().is_none_or(|s| s.trim().is_empty()) {
        return "无";
    }
    match s {
        Some(LyricSource::Local) => "本地 LRC",
        Some(LyricSource::Embedded) => "内嵌",
        Some(LyricSource::Amll) => "AMLL TTML",
        Some(LyricSource::Provider) => "在线 Provider",
        Some(LyricSource::Manual | LyricSource::Online) | None => "未加载",
    }
}
fn row() -> Div {
    div().flex().items_center().gap(px(8.)).min_w_0()
}
fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
fn txt(s: impl Into<String>, size: f32, c: Hsla) -> Div {
    div()
        .text_size(px(size))
        .line_height(px(size * 1.65))
        .text_color(c)
        .child(s.into())
}
struct Ui<'a> {
    d: &'a Deck,
    v: WeakEntity<Deck>,
    ink: Hsla,
    muted: Hsla,
    accent: Hsla,
    card: Hsla,
    well: Hsla,
    line: Hsla,
}
impl Ui<'_> {
    fn card(&self) -> Div {
        col()
            .w_full()
            .flex_none()
            .p(px(13.))
            .gap(px(10.))
            .rounded(px(16.))
            .border_1()
            .border_color(self.line)
            .bg(self.card)
    }
    fn head(&self, n: &str, t: &str, h: &str) -> Div {
        row()
            .justify_between()
            .child(
                row().child(txt(n, 9.5, self.accent)).child(
                    row()
                        .gap(px(1.98))
                        .children(t.chars().map(|c| {
                            txt(
                                if c == ' ' {
                                    "\u{a0}".to_owned()
                                } else {
                                    c.to_string()
                                },
                                11.,
                                self.ink,
                            )
                        }))
                        .font_family("Twilight Deck Mono")
                        .font_weight(FontWeight::SEMIBOLD),
                ),
            )
            .child(txt(h, 10., self.muted))
    }
    fn btn(
        &self,
        id: &str,
        label: &str,
        sub: &str,
        cmd: Cmd,
        enabled: bool,
        active: bool,
    ) -> AnyElement {
        let v = self.v.clone();
        let quick_first = id == "auto";
        let quick_later = matches!(id, "local" | "provider");
        let glyph = match id {
            "auto" => Some('\u{e094}'),
            "local" => Some('\u{e256}'),
            "provider" => Some('\u{e1ac}'),
            "style" => Some('\u{e6ee}'),
            "settings" => Some('\u{e5de}'),
            _ => None,
        };
        let id = format!("lyric-deck-{id}");
        let small = sub.is_empty();
        let toggle = id == "lyric-deck-toggle-translation";
        let primary_action = glyph.is_some();
        let key = div()
            .id(id.clone())
            .role(gpui::Role::Button)
            .aria_label(label.to_owned())
            .focusable()
            .tab_stop(enabled)
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(if primary_action { 10. } else { 7. }))
            .when(small, |d| d.justify_center())
            .rounded(px(if small { 8. } else { 11. }))
            .border_1()
            .border_color(if active {
                self.accent.opacity(0.45)
            } else {
                self.line
            })
            .bg(self.well)
            .px(px(if toggle {
                14.
            } else if primary_action {
                12.
            } else {
                7.
            }))
            .py(px(if toggle {
                0.
            } else if small {
                5.
            } else {
                11.
            }))
            .when(toggle, |d| d.h(px(34.)).bg(Hsla::transparent_black()))
            .when(primary_action, |d| d.rounded(px(13.)).bg(self.card))
            .when(quick_first, |d| d.min_h(px(69.)))
            .opacity(if enabled { 1. } else { 0.52 })
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(self.accent.opacity(0.10)))
                    .focus_visible(|s| s.border_color(self.accent))
                    .on_click(move |_, _, cx| {
                        let _ = v.update(cx, |d, cx| d.cmd(cmd.clone(), cx));
                    })
            })
            .when_some(glyph, |d, g| {
                d.child(
                    txt(g.to_string(), 17., self.muted)
                        .flex_none()
                        .font_family("Phosphor"),
                )
            })
            .child(
                col()
                    .child(
                        txt(
                            label,
                            if toggle || !small { 12. } else { 11. },
                            if toggle {
                                self.muted
                            } else if active {
                                self.accent
                            } else {
                                self.ink
                            },
                        )
                        .truncate()
                        .font_weight(if toggle {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::SEMIBOLD
                        }),
                    )
                    .when(!small, |d| d.child(txt(sub, 10., self.muted).truncate())),
            );
        div()
            .min_w_0()
            .when(!small, |d| d.flex_1())
            .when(quick_later, |d| d.mt(px(8.)))
            .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(id.clone(), b, cx))
            .child(key)
            .into_any_element()
    }
    fn select(&self, f: Field, id: &str, s: Sel, enabled: bool) -> AnyElement {
        let o = OPT
            .iter()
            .map(|(k, sel, name)| {
                use LyricSource::*;
                let label = match (f, sel) {
                    (Field::Layer(i), Sel::Automatic) => {
                        let actual = [
                            self.d.raw.original_source,
                            self.d.raw.translation_source,
                            self.d.raw.romanization_source,
                        ][i];
                        let label = match actual {
                            Some(Local) => "本地 LRC",
                            Some(Amll) => "AMLL TTML",
                            Some(Manual) => "手写",
                            Some(Online) => "在线匹配",
                            Some(Provider) => "Provider",
                            Some(Embedded) => "内嵌",
                            None => "未加载",
                        };
                        format!("自动 · {label}")
                    }
                    (Field::Source | Field::Layer(0), Sel::Amll) => "AMLL TTML（只读）".into(),
                    (Field::Source | Field::Layer(0), Sel::Local) => "本地 LRC".into(),
                    (Field::Layer(_), Sel::Manual) => "手写内容".into(),
                    (Field::Source, Sel::Manual) => "仅手写".into(),
                    _ => name.to_string(),
                };
                SelectOption::new(*k, label)
            })
            .collect();
        let key = OPT.iter().find(|t| t.1 == s).unwrap().0;
        let v = self.v.clone();
        let out = v.clone();
        let pick = v.clone();
        BohrSelect::new(format!("lyric-deck-{id}"), key, o)
            .w_full()
            .min_w_0()
            .compact_surface(self.well, self.ink, self.line)
            .open(self.d.menu == Some(f))
            .disabled(!enabled)
            .on_toggle(move |open, _, cx| {
                let _ = v.update(cx, |d, cx| {
                    d.menu = open.then_some(f);
                    cx.notify();
                });
            })
            .on_menu_outside(move |_, _, cx| {
                let _ = out.update(cx, |d, cx| {
                    d.menu = None;
                    cx.notify()
                });
            })
            .on_select(move |key, _, cx| {
                if let Some((_, s, _)) = OPT.iter().find(|(k, _, _)| *k == key.as_ref()) {
                    let _ = pick.update(cx, |d, cx| d.cmd(Cmd::Select(f, *s), cx));
                }
            })
            .into_any_element()
    }
    fn quick(&self, enabled: bool) -> Div {
        let d = self.d;
        let e = d.saved.clone().unwrap_or_default();
        let mut specs = row();
        for (i, v) in [
            label(d.raw.original_source, &d.raw.original),
            label(d.raw.translation_source, &d.raw.translation),
        ]
        .into_iter()
        .enumerate()
        {
            specs = specs.child(
                col()
                    .flex_1()
                    .px(px(12.))
                    .py(px(9.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(self.line)
                    .bg(self.well)
                    .gap(px(3.))
                    .child(txt(LAYERS[i], 10., self.muted))
                    .child(txt(v, 16., self.ink).font_weight(FontWeight::SEMIBOLD)),
            );
        }
        let mut controls = row().flex_wrap().mt(px(12.));
        for (i, id) in ["original", "translation"].into_iter().enumerate() {
            controls = controls.child(
                row()
                    .gap(px(6.))
                    .child(txt(LAYERS[i], 11., self.muted))
                    .child(div().w(px(99.33)).child(self.select(
                        Field::Quick(i),
                        id,
                        quick_selection(&e, i),
                        enabled,
                    ))),
            );
        }
        self.card()
            .child(self.head("01", "LYRICS SOURCE", "当前曲目"))
            .child(specs)
            .child(controls.child(self.btn(
                "toggle-translation",
                if d.visible[1] {
                    "隐藏翻译"
                } else {
                    "显示翻译"
                },
                "",
                Cmd::Show(1),
                enabled,
                d.visible[1],
            )))
            .child(
                row()
                    .items_stretch()
                    .child(self.btn(
                        "auto",
                        "自动匹配",
                        "本地优先",
                        Cmd::Prefer(Source::Auto),
                        enabled && !d.loading,
                        false,
                    ))
                    .child(self.btn(
                        "local",
                        "本地 LRC",
                        "同目录文件",
                        Cmd::Prefer(Source::Local),
                        enabled && !d.loading,
                        false,
                    ))
                    .child(self.btn(
                        "provider",
                        "在线歌词",
                        "插件源",
                        Cmd::Prefer(Source::Provider),
                        enabled && !d.loading,
                        false,
                    )),
            )
    }
    fn desktop(&self) -> Div {
        let on = self.d.desktop;
        let v = self.v.clone();
        let knob = div()
            .id("lyric-deck-desktop")
            .role(gpui::Role::Switch)
            .aria_label("桌面歌词")
            .aria_toggled(if on {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .flex()
            .items_center()
            .w(px(40.))
            .h(px(21.))
            .p(px(3.))
            .rounded(px(12.))
            .border_1()
            .border_color(self.line)
            .bg(if on { self.accent } else { self.line })
            .when(on, |d| d.justify_end())
            .child(div().size(px(15.)).rounded_full().bg(if on {
                rgb(0xffffff)
            } else {
                rgb(0x64748b)
            }))
            .on_click(move |_, _, cx| {
                let _ = v.update(cx, |d, cx| d.cmd(Cmd::Signal(Signal::Desktop), cx));
            });
        self.card().child(row().justify_between().child(col().child(txt("桌面歌词",13.,self.ink).font_weight(FontWeight::SEMIBOLD)).child(txt(if on{"独立窗口已开启"}else{"当前关闭"},11.,self.muted))).child(div().on_children_prepainted(|b,_,cx|twilight_ui::audit::record("lyric-deck-desktop".into(),b,cx)).child(knob))).child(txt("歌词来源会优先使用内嵌 / 本地 LRC，缺失时再回落 Provider。重新匹配不会改动音频本身。",11.,self.muted).line_height(px(17.05)))
    }
    fn field(&self, title: &str, element: AnyElement) -> Div {
        col()
            .flex_1()
            .gap(px(4.))
            .child(txt(title, 11., self.muted))
            .child(element)
    }
    fn number(&self, i: usize, enabled: bool) -> AnyElement {
        let v = self.v.clone();
        let n = if i == 0 {
            self.d.offset
        } else {
            self.d.draft.value.offset_ms
        };
        BohrInput::new(
            if i == 0 {
                "lyric-deck-global-offset"
            } else {
                "lyric-deck-track-offset"
            },
            n.to_string(),
        )
        .commit_on_blur()
        .font_size(11.)
        .h(px(30.))
        .bg(self.well)
        .rounded(px(6.))
        .disabled(!enabled)
        .on_change(move |s, _, cx| {
            let _ = v.update(cx, |d, cx| {
                d.cmd(
                    if i == 0 {
                        Cmd::Global(s)
                    } else {
                        Cmd::Offset(s)
                    },
                    cx,
                )
            });
        })
        .w_full()
        .into_any_element()
    }
}

impl Ui<'_> {
    fn manager(&self, enabled: bool) -> Div {
        let d = self.d;
        let dirty = d.draft.dirty();
        let mismatch = d.mismatch();
        let can = enabled && !mismatch;
        let raw = is_ttml(d.draft.value.original.as_deref());
        let status = if d.loading {
            "解析中"
        } else if mismatch {
            "草稿属其他曲目"
        } else if dirty {
            "未保存"
        } else {
            "已同步"
        };
        let info = if d.id().is_empty() {
            "当前没有播放歌曲".into()
        } else {
            format!(
                "{} · {}",
                d.info["title"].as_str().unwrap_or(""),
                d.info["artist"].as_str().unwrap_or("")
            )
        };
        let mut m = self
            .card()
            .child(self.head("02", "LYRICS MANAGER", "偏移 · 导入 · 编辑"))
            .child(
                row()
                    .justify_between()
                    .child(
                        col()
                            .child(
                                txt("歌词管理", 14., self.ink)
                                    .line_height(px(16.52))
                                    .font_weight(FontWeight::BOLD),
                            )
                            .child(txt(info, 11., self.muted)),
                    )
                    .child(
                        txt(
                            status,
                            10.,
                            if d.loading { self.accent } else { self.muted },
                        )
                        .bg(self.accent.opacity(0.10))
                        .rounded(px(12.))
                        .px(px(8.))
                        .py(px(4.)),
                    ),
            );
        let v = self.v.clone();
        let summary = row()
            .id("lyric-deck-expand")
            .role(gpui::Role::Button)
            .aria_expanded(d.expanded)
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .justify_between()
            .w_full()
            .h(px(42.))
            .rounded(px(9.))
            .bg(self.well)
            .p(px(9.))
            .child(
                row()
                    .child(txt("\u{e3b4}", 13., self.ink).font_family("Phosphor"))
                    .child(txt("自定义歌词", 12., self.ink).font_weight(FontWeight::SEMIBOLD)),
            )
            .child(txt(
                format!(
                    "{}　{}",
                    if dirty {
                        "有未保存更改"
                    } else if d.id().is_empty() {
                        "暂无曲目"
                    } else {
                        "已同步"
                    },
                    if d.expanded { "⌃" } else { "⌄" }
                ),
                11.,
                self.muted,
            ))
            .on_click(move |_, _, cx| {
                let _ = v.update(cx, |d, cx| d.cmd(Cmd::Expand, cx));
            });
        let mut disclosure = col()
            .border_1()
            .border_color(self.line)
            .rounded(px(8.))
            .child(
                div()
                    .on_children_prepainted(|b, _, cx| {
                        twilight_ui::audit::record("lyric-deck-expand".into(), b, cx)
                    })
                    .child(summary),
            );
        if d.expanded {
            let mut body = col().gap(px(12.)).p(px(12.));
            let sel = OPT
                .iter()
                .find(|(_, s, _)| source(*s) == d.draft.value.source)
                .unwrap()
                .1;
            body = body.child(
                row()
                    .child(self.field("自动解析", self.select(Field::Source, "mode", sel, can)))
                    .child(self.field("全局偏移 (ms)", self.number(0, can)))
                    .child(self.field("本曲偏移 (ms)", self.number(1, can))),
            );
            let mut layers = row();
            let mut tools = row().flex_wrap();
            for (i, l) in LAYERS.iter().enumerate() {
                layers = layers.child(self.field(
                    l,
                    self.select(
                        Field::Layer(i),
                        &format!("draft-layer-{i}"),
                        selection(&d.draft.value, i),
                        can,
                    ),
                ));
                tools = tools.child(self.btn(
                    &format!("visible-{i}"),
                    l,
                    "",
                    Cmd::Show(i),
                    enabled,
                    d.visible[i],
                ));
            }
            body = body.child(layers).child(
                tools
                    .child(self.btn("import", "导入 LRC", "", Cmd::Import, can, false))
                    .child(self.btn("search", "在线搜索", "", Cmd::Search, can, false)),
            );
            for (i, h) in d.hits.iter().enumerate() {
                let delta = h
                    .duration_seconds
                    .zip(d.info["duration"].as_f64())
                    .map(|(a, b)| format!("{:+.0}s", a - b))
                    .unwrap_or("--".into());
                body = body.child(self.btn(
                    &format!("hit-{i}"),
                    &format!("{} · {}", h.title, h.artist),
                    &format!(
                            "LRCLIB · {delta} · {}　{}",
                            h.score,
                            h.text()
                                .lines()
                                .next()
                                .unwrap_or("")
                                .chars()
                                .take(32)
                                .collect::<String>()
                        ),
                    Cmd::Pick(i),
                    can,
                    false,
                ));
            }
            for (i, t) in [
                &d.draft.value.original,
                &d.draft.value.translation,
                &d.draft.value.romanization,
            ]
            .into_iter()
            .enumerate()
            {
                let v = self.v.clone();
                body = body.child(txt(format!("{}手写内容", LAYERS[i]), 11., self.muted));
                if i == 0 && raw {
                    body = body.child(
                        row()
                            .flex_wrap()
                            .child(self.btn(
                                "convert",
                                "转换 AMLL TTML 为可编辑 LRC",
                                "",
                                Cmd::Convert,
                                can,
                                false,
                            ))
                            .child(self.btn("blank", "新建手写 LRC", "", Cmd::Blank, can, false)),
                    );
                }
                body = body.child(
                    div()
                        .w_full()
                        .on_children_prepainted(move |b, _, cx| {
                            twilight_ui::audit::record(format!("lyric-deck-field-{i}"), b, cx)
                        })
                        .child(
                            BohrInput::new(
                                format!("lyric-deck-text-{i}"),
                                t.clone().unwrap_or_default(),
                            )
                            .multiline(if i == 0 { 4 } else { 3 })
                            .row_metrics(15.95, 8.)
                            .font_size(11.)
                            .bg(self.well)
                            .rounded(px(6.))
                            .px(px(8.))
                            .py(px(8.))
                            .max_length(1024 * 1024)
                            .disabled(!can || i == 0 && raw)
                            .on_change(move |s, _, cx| {
                                let _ = v.update(cx, |d, cx| d.cmd(Cmd::Text(i, s), cx));
                            })
                            .w_full(),
                        ),
                );
                if i == 0 {
                    body = body.child(self.arranger(can && !raw));
                }
            }
            if mismatch {
                body = body.child(txt(
                    format!(
                        "未保存的草稿来自「{}」，当前曲目已切换。可撤销草稿，或切回原曲目后保存。",
                        d.draft.title
                    ),
                    12.,
                    rgb(0xcd5151).into(),
                ));
            }
            body = body.child(
                row()
                    .flex_wrap()
                    .child(self.btn("export", "导出 LRC", "", Cmd::Export, can && !raw, false))
                    .child(self.btn(
                        "discard",
                        "撤销草稿",
                        "",
                        Cmd::Discard,
                        !d.busy && dirty,
                        false,
                    ))
                    .child(self.btn("restore", "恢复自动", "", Cmd::Restore, can, false))
                    .child(self.btn(
                        "save",
                        "保存歌词",
                        "",
                        Cmd::Save,
                        can && dirty && !(raw && selection(&d.draft.value, 0) == Sel::Manual),
                        true,
                    )),
            );
            disclosure = disclosure.child(body);
        }
        m = m.child(disclosure);
        if !d.error.is_empty() {
            m = m.child(txt(&d.error, 12., rgb(0xcd5151).into()));
        }
        if !d.notice.is_empty() {
            m = m.child(txt(&d.notice, 12., self.accent));
        }
        m
    }
}

impl<'a> Ui<'a> {
    fn new(d: &'a Deck, window: &Window, cx: &Context<Deck>) -> Self {
        let p = &ActiveThemeState::for_window(window, cx)
            .unwrap_or_else(|| ActiveThemeState::global(cx))
            .palette;
        let v = cx.weak_entity();
        // Only Classic puts the deck on dark glass over immersive lyrics.
        // Nova keeps the same opaque window surface as the rest of the console.
        if twilight_shell::echo::nova(window, cx) {
            return Self {
                d,
                v,
                ink: p.fg,
                muted: p.fg_muted,
                line: p.card_border,
                well: p.subtle_bg,
                card: p.card_bg,
                accent: p.primary,
            };
        }
        let (dark, accent) = d
            .shell
            .as_ref()
            .and_then(|sh| {
                sh.read_with(cx, |s, _| twilight_shell::drawers::hifi_tone(&s.model))
                    .ok()
            })
            .unwrap_or((p.is_dark, p.primary));
        Self {
            d,
            v,
            ink: rgb(if dark { 0xeef2f7 } else { 0x111827 }).into(),
            muted: rgb(if dark { 0x9aa3b2 } else { 0x6b7280 }).into(),
            line: rgba(if dark { 0xe2e8f019 } else { 0x0f172a15 }).into(),
            well: if dark {
                rgba(0xffffff08).into()
            } else {
                rgb(0xf8fafc).into()
            },
            card: if dark {
                rgba(0xffffff0d).into()
            } else {
                rgb(0xffffff).into()
            },
            accent,
        }
    }
}

impl Render for Deck {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let u = Ui::new(self, window, cx);
        let enabled = !self.id().is_empty() && !self.busy;
        col()
            .text_color(u.ink)
            .w_full()
            .gap(px(10.))
            .child(u.quick(enabled))
            .child(u.desktop())
            .child(u.manager(enabled))
            .child(
                u.card()
                    .child(u.btn(
                        "style",
                        "歌词显示样式",
                        "字体 · 颜色 · 背景 · 高亮 · 动效",
                        Cmd::Signal(Signal::Style),
                        true,
                        false,
                    ))
                    .child(u.btn(
                        "settings",
                        "打开设置页",
                        "字号 · 对齐 · 暗度 · 桌面歌词外观",
                        Cmd::Signal(Signal::Settings),
                        true,
                        false,
                    )),
            )
    }
}

#[cfg(all(test, feature = "visual-tests"))]
#[gpui::test]
fn immersive_lyrics_follow_the_console_surface(cx: &mut gpui::TestAppContext) {
    use twilight_theme::{ThemeMode, presets::BuiltInThemePresetId};

    cx.update(ActiveThemeState::init_global);
    let shell = cx.new(|_| {
        let mut shell = twilight_shell::AppShellView::new(&Default::default());
        shell.model.window.immersive = true;
        shell.model.theme_mode = ThemeMode::Light;
        shell
    });
    let deck = cx.add_window(|_, _| {
        let mut d = Deck::new(None, Arc::new(|_| {}));
        d.shell = Some(shell.downgrade());
        d
    });
    deck.update(cx, |d, window, cx| {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let theme = ActiveThemeState::from_preset(
                BuiltInThemePresetId::TwilightEchoDefault,
                mode,
                false,
            );
            let p = &theme.palette;
            let expected = (p.fg, p.fg_muted, p.card_bg, p.subtle_bg);
            ActiveThemeState::set_window_theme(window.window_handle().window_id(), theme, cx);
            let ui = Ui::new(d, window, cx);
            assert_eq!((ui.ink, ui.muted, ui.card, ui.well), expected);
        }
        cx.set_global(twilight_ui::ClassicFrontend(true));
        let glass = Ui::new(d, window, cx);
        assert!(glass.ink.l > 0.8 && glass.card.a < 0.2);
    })
    .unwrap();
}

impl Ui<'_> {
    fn arranger(&self, can: bool) -> Div {
        use lyrics::{
            LyricVoiceLane as Lane, LyricVoiceRole as Role,
            voice_draft::{lane, role},
        };
        let a = &self.d.voice;
        let count = a.rows.len();
        let mut lanes = row().flex_wrap();
        for (k, l) in [
            (None, "居中"),
            (Some(Lane::Left), "起始侧"),
            (Some(Lane::Right), "末尾侧"),
        ] {
            lanes = lanes.child(self.btn(
                &format!("lane-{}", lane(k)),
                l,
                "",
                Cmd::Voice(Voice::Lane(k)),
                can,
                a.lane == k,
            ));
        }
        let opts = [
            (Role::Lead, "主唱"),
            (Role::Background, "背景声"),
            (Role::Harmony, "和声"),
        ];
        let v = self.v.clone();
        let v2 = v.clone();
        let v3 = v.clone();
        let pick = BohrSelect::new(
            "lyric-deck-voice-role",
            role(a.role),
            opts.iter()
                .map(|(k, l)| SelectOption::new(role(*k), *l))
                .collect(),
        )
        .open(self.d.menu == Some(Field::VoiceRole))
        .disabled(!can)
        .on_toggle(move |open, _, cx| {
            let _ = v.update(cx, |d, cx| {
                d.menu = open.then_some(Field::VoiceRole);
                cx.notify()
            });
        })
        .on_menu_outside(move |_, _, cx| {
            let _ = v2.update(cx, |d, cx| {
                d.menu = None;
                cx.notify()
            });
        })
        .on_select(move |s, _, cx| {
            if let Some((r, _)) = opts.iter().find(|(r, _)| role(*r) == s.as_ref()) {
                let _ = v3.update(cx, |d, cx| d.cmd(Cmd::Voice(Voice::Role(*r)), cx));
            }
        })
        .w_full();
        let v = self.v.clone();
        let speaker = BohrInput::new("lyric-deck-speaker", a.speaker.clone())
            .max_length(64)
            .font_size(11.)
            .h(px(30.))
            .bg(self.well)
            .rounded(px(6.))
            .disabled(!can)
            .on_change(move |s, _, cx| {
                let _ = v.update(cx, |d, cx| d.cmd(Cmd::Voice(Voice::Speaker(s)), cx));
            })
            .w_full();
        let mut speaker_field = row()
            .gap(px(2.))
            .child(div().min_w_0().flex_1().child(speaker));
        if !a.speakers.is_empty() {
            let open = self.v.clone();
            let close = open.clone();
            let choose = open.clone();
            let opts = a
                .speakers
                .iter()
                .map(|s| SelectOption::new(s.clone(), s.clone()))
                .collect();
            let picker = BohrSelect::new("lyric-known-singers", "", opts)
                .w_full()
                .compact_surface(self.well, self.ink, self.line)
                .open(self.d.menu == Some(Field::Speakers))
                .disabled(!can)
                .on_toggle(move |on, _, cx| {
                    let _ = open.update(cx, |d, cx| {
                        d.menu = on.then_some(Field::Speakers);
                        cx.notify();
                    });
                })
                .on_menu_outside(move |_, _, cx| {
                    let _ = close.update(cx, |d, cx| {
                        d.menu = None;
                        cx.notify();
                    });
                })
                .on_select(move |name, _, cx| {
                    let _ = choose.update(cx, |d, cx| {
                        d.cmd(Cmd::Voice(Voice::Speaker(name.to_string())), cx)
                    });
                });
            speaker_field =
                speaker_field.child(div().w(px(28.)).id("lyric-known-singers-field").role(gpui::Role::Group).aria_label("已有演唱者").child(picker));
        }
        let rows = a.rows.clone();
        let sel = a.selected.clone();
        let v = self.v.clone();
        let (ink, muted, line, accent) = (self.ink, self.muted, self.line, self.accent);
        let list = gpui::uniform_list("lyric-deck-voice-rows", count, move |range, _, _| {
            range
                .map(|i| {
                    let r = &rows[i];
                    let selected = sel.contains(&i);
                    let v = v.clone();
                    let id = format!("lyric-deck-voice-row-{i}");
                    let mut b = row()
                        .id(id.clone())
                        .role(gpui::Role::CheckBox)
                        .aria_label(format!("选择第 {} 行歌词", i + 1))
                        .aria_toggled(if selected {
                            gpui::Toggled::True
                        } else {
                            gpui::Toggled::False
                        })
                        .tab_stop(can && !r.text.is_empty())
                        .focusable()
                        .h(px(31.))
                        .px(px(7.))
                        .border_b_1()
                        .border_color(line)
                        .when(selected, |d| d.bg(accent.opacity(0.10)))
                        .when(can && !r.text.is_empty(), |d| {
                            d.cursor_pointer().on_click(move |_, _, cx| {
                                let _ = v.update(cx, |d, cx| d.cmd(Cmd::Voice(Voice::Pick(i)), cx));
                            })
                        })
                        .child(txt(
                            if selected { "☑" } else { "□" },
                            13.,
                            if selected { accent } else { muted },
                        ))
                        .child(txt((i + 1).to_string(), 10., muted))
                        .child(txt(&r.time, 10., muted))
                        .child(
                            txt(
                                if r.text.is_empty() {
                                    "无歌词正文"
                                } else {
                                    &r.text
                                },
                                11.,
                                ink,
                            )
                            .flex_1()
                            .truncate(),
                        );
                    if let Some(m) = &r.meta {
                        b = b.child(
                            txt(
                                [
                                    Some(lane(m.lane)),
                                    Some(role(m.role)),
                                    m.speaker.as_deref(),
                                    m.group.as_deref(),
                                ]
                                .into_iter()
                                .flatten()
                                .collect::<Vec<_>>()
                                .join(" · "),
                                10.,
                                muted,
                            )
                            .max_w(px(115.))
                            .truncate(),
                        );
                    }
                    div()
                        .on_children_prepainted(move |b, _, cx| {
                            twilight_ui::audit::record(id.clone(), b, cx)
                        })
                        .child(b)
                })
                .collect()
        })
        .h(px((count.max(1) as f32 * 31.).min(260.)))
        .w_full();
        let selected = can && !a.selected.is_empty();
        let grouped = a.selected.iter().any(|i| {
            a.rows
                .get(*i)
                .and_then(|r| r.meta.as_ref()?.group.as_ref())
                .is_some()
        });
        col()
            .gap(px(8.))
            .border_1()
            .border_color(self.line)
            .rounded(px(10.))
            .p(px(9.))
            .child(
                row()
                    .justify_between()
                    .child(
                        col()
                            .child(txt("声部编排", 12., self.ink).font_weight(FontWeight::SEMIBOLD))
                            .child(txt(
                                format!("{} / {count} 行已选", a.selected.len()),
                                10.,
                                self.muted,
                            )),
                    )
                    .child(self.btn(
                        "voice-undo",
                        "撤销编排",
                        "",
                        Cmd::Voice(Voice::Undo),
                        can && a.undo.is_some(),
                        false,
                    )),
            )
            .child(
                div()
                    .id("lyric-deck-voice-tools")
                    .w_full()
                    .min_w_0()
                    .overflow_x_scroll()
                    .child(
                        row()
                            .w_full()
                            .min_w(px(466.))
                            .items_end()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(210.))
                                    .child(self.field("位置", lanes.into_any_element())),
                            )
                            .child(
                                div()
                                    .min_w(px(110.))
                                    .flex_1()
                                    .child(self.field("声部角色", pick.into_any_element())),
                            )
                            .child(div().min_w(px(130.)).flex_1().child(
                                self.field("演唱者（可选）", speaker_field.into_any_element()),
                            )),
                    ),
            )
            .child(list)
            .child(
                row()
                    .flex_wrap()
                    .child(self.btn(
                        "voice-apply",
                        "应用到所选行",
                        "",
                        Cmd::Voice(Voice::Apply),
                        selected,
                        false,
                    ))
                    .child(self.btn(
                        "voice-group",
                        "编为同一唱段",
                        "",
                        Cmd::Voice(Voice::Group),
                        selected,
                        false,
                    ))
                    .child(self.btn(
                        "voice-ungroup",
                        "解除唱段",
                        "",
                        Cmd::Voice(Voice::Ungroup),
                        selected && grouped,
                        false,
                    )),
            )
    }
}
