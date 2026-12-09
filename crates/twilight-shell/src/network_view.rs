//! Native counterpart of NetworkSourcesPage.vue.
use super::*;
use crate::control_transition::{Timing, Tween};
use std::time::Instant;

#[derive(Clone, Copy)]
enum Kind {
    Soft,
    Brand,
    Text,
    Danger,
    Pill,
    PillDanger,
    Tab(bool),
    Chip(bool),
}

#[derive(IntoElement)]
struct Button {
    id: String,
    text: String,
    icon: Option<&'static str>,
    kind: Kind,
    disabled: bool,
    expand: bool,
    action: Option<NetworkSourcesAction>,
    bus: NetworkSourcesActions,
}
impl Button {
    fn new(
        id: impl Into<String>,
        text: impl Into<String>,
        kind: Kind,
        action: NetworkSourcesAction,
        bus: &NetworkSourcesActions,
    ) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            icon: None,
            kind,
            disabled: false,
            expand: false,
            action: Some(action),
            bus: bus.clone(),
        }
    }
    fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }
    fn expand(mut self, value: bool) -> Self {
        self.expand = value;
        self
    }
    fn disabled(mut self, value: bool) -> Self {
        self.disabled = value;
        self
    }
}
fn token(w: &Window, cx: &App, key: &str, default: Hsla) -> Hsla {
    ActiveThemeState::for_window(w, cx)
        .and_then(|t| {
            t.runtime
                .css_variables
                .get(key)
                .and_then(|value| twilight_ui::parse_css_color(value))
                .or_else(|| t.tokens.color_opt(key))
        })
        .unwrap_or(default)
}
fn palette(w: &Window, cx: &App) -> HubPalette {
    let mut p = HubPalette::from_theme(ActiveThemeState::for_window(w, cx));
    p.fg = token(w, cx, "--te-settings-text", p.fg);
    p.fg_muted = token(w, cx, "--te-settings-text-muted", p.fg_muted);
    p
}
fn blend(a: Hsla, b: Hsla, p: f32) -> Hsla {
    crate::control_transition::color_mix(a.into(), b.into(), p).into()
}

impl RenderOnce for Button {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(w, cx);
        let transparent = Hsla::transparent_black();
        let control = token(w, cx, "--te-control-bg", p.card_bg);
        let control_hover = token(w, cx, "--te-control-bg-hover", p.hover_bg);
        let control_ink = token(w, cx, "--te-control-fg", p.fg);
        let (bg, hover_bg, ink, hover_ink, line, hover_line, height, radius, pad, font) =
            match self.kind {
                Kind::Soft => (
                    control,
                    control_hover,
                    control_ink,
                    control_ink,
                    transparent,
                    transparent,
                    34.,
                    999.,
                    14.,
                    14.,
                ),
                Kind::Brand => (
                    token(w, cx, "--te-control-accent-soft", p.primary.opacity(0.10)),
                    p.primary.opacity(0.16),
                    token(w, cx, "--te-control-accent-text", p.fg),
                    token(w, cx, "--te-control-accent-text", p.fg),
                    transparent,
                    transparent,
                    34.,
                    999.,
                    14.,
                    14.,
                ),
                Kind::Text | Kind::Danger => (
                    token(
                        w,
                        cx,
                        "--te-surface-soft",
                        if ActiveThemeState::for_window(w, cx).is_some_and(|t| t.palette.is_dark) {
                            p.card_bg
                        } else {
                            rgb(0xf8fafc).into()
                        },
                    ),
                    token(
                        w,
                        cx,
                        "--te-surface-soft",
                        if ActiveThemeState::for_window(w, cx).is_some_and(|t| t.palette.is_dark) {
                            p.card_bg
                        } else {
                            rgb(0xf8fafc).into()
                        },
                    ),
                    p.fg_muted,
                    if matches!(self.kind, Kind::Danger) {
                        p.danger
                    } else {
                        p.primary
                    },
                    transparent,
                    transparent,
                    27.8,
                    0.,
                    4.,
                    12.,
                ),
                Kind::Pill | Kind::PillDanger => (
                    transparent,
                    transparent,
                    p.fg,
                    if matches!(self.kind, Kind::PillDanger) {
                        p.danger
                    } else {
                        p.primary
                    },
                    token(w, cx, "--te-control-border", p.card_border),
                    if matches!(self.kind, Kind::PillDanger) {
                        p.danger
                    } else {
                        p.primary
                    }
                    .opacity(0.36),
                    28.,
                    8.,
                    10.,
                    12.,
                ),
                Kind::Tab(active) => (
                    if active {
                        p.primary.opacity(0.12)
                    } else {
                        transparent
                    },
                    if active {
                        p.primary.opacity(0.12)
                    } else {
                        transparent
                    },
                    if active { p.primary } else { p.fg_muted },
                    if active { p.primary } else { p.fg_muted },
                    if active {
                        p.primary.opacity(0.24)
                    } else {
                        transparent
                    },
                    if active {
                        p.primary.opacity(0.24)
                    } else {
                        transparent
                    },
                    34.,
                    8.,
                    11.,
                    13.,
                ),
                Kind::Chip(active) => (
                    token(w, cx, "--te-settings-control-bg", p.card_bg).opacity(0.74),
                    token(w, cx, "--te-settings-control-bg", p.card_bg).opacity(0.74),
                    if active { p.primary } else { p.fg_muted },
                    p.primary,
                    if active {
                        p.primary.opacity(0.30)
                    } else {
                        transparent
                    },
                    p.primary.opacity(0.30),
                    28.,
                    999.,
                    10.,
                    12.,
                ),
            };
        let state = w.use_keyed_state(format!("{}-feedback", self.id), cx, |_, _| {
            (false, Tween::new(0f32, Instant::now()))
        });
        let target = if state.read(cx).0 && !self.disabled {
            1.
        } else {
            0.
        };
        let duration = if crate::control_transition::policy(w, cx) == 0 {
            0.
        } else {
            0.16
        };
        let (v, moving) = state.update(cx, |s, _| {
            s.1.sample(
                target,
                Timing {
                    duration,
                    ..Default::default()
                },
                Instant::now(),
                |a, b, p| a + (b - a) * p,
            )
        });
        if moving {
            w.request_animation_frame();
        }
        let hover_state = state.clone();
        let audit = self.id.clone();
        let focus = make_focus_handle(&self.id, w, cx);
        let bus = self.bus;
        let action = self.action;
        let disabled = self.disabled;
        div()
            .on_children_prepainted(move |b, _, cx| {
                twilight_ui::audit::record(audit.clone(), b, cx)
            })
            .id(SharedString::from(self.id))
            .role(if matches!(self.kind, Kind::Tab(_)) {
                gpui::Role::Tab
            } else {
                gpui::Role::Button
            })
            .track_focus(&focus.clone().tab_stop(!disabled))
            .focusable()
            .tab_stop(!disabled)
            .min_h(px(height))
            .px(px(pad))
            .border_1()
            .border_color(blend(line, hover_line, v))
            .rounded(px(radius))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(7.))
            .flex_shrink_0()
            .when(self.expand, |d| d.flex_1())
            .text_size(px(font))
            .line_height(px(font * 1.65))
            .font_weight(match self.kind {
                Kind::Text | Kind::Danger | Kind::Tab(_) => FontWeight::BOLD,
                Kind::Pill | Kind::PillDanger => FontWeight::NORMAL,
                _ => FontWeight::SEMIBOLD,
            })
            .bg(blend(bg, hover_bg, v))
            .text_color(blend(ink, hover_ink, v))
            .whitespace_nowrap()
            .when(disabled, |d| {
                d.opacity(0.5)
                    .cursor(gpui::CursorStyle::OperationNotAllowed)
            })
            .when(!disabled, |d| d.cursor_pointer())
            .focus_visible(move |s| {
                s.border_color(p.primary).shadow(vec![gpui::BoxShadow {
                    color: p.primary.opacity(0.12),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(3.),
                    inset: false,
                }])
            })
            .on_hover(move |on, w, cx| {
                hover_state.update(cx, |s, _| s.0 = *on);
                w.refresh();
            })
            .on_click(move |_, _, cx| {
                if !disabled {
                    if let Some(action) = &action {
                        bus.emit(action);
                    }
                    cx.stop_propagation();
                }
            })
            .when_some(self.icon, |d, i| {
                d.child(crate::shell_css::PrimeIcon(i, 13.))
            })
            .child(self.text)
    }
}
fn kicker(text: impl Into<SharedString>, p: &HubPalette) -> gpui::Div {
    div()
        .text_size(px(10.))
        .line_height(px(16.5))
        .font_weight(FontWeight::EXTRA_BOLD)
        .text_color(p.primary)
        .child(text.into())
}
fn subtitle(text: impl Into<SharedString>, p: &HubPalette) -> gpui::Div {
    div()
        .mt(px(5.))
        .text_size(px(13.))
        .line_height(px(20.15))
        .text_color(p.fg_muted)
        .child(text.into())
}
fn heading(
    k: &str,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    p: &HubPalette,
) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .child(kicker(k.to_owned(), p))
        .child(
            div()
                .mt(px(5.))
                .text_size(px(22.))
                .line_height(px(25.96))
                .font_weight(FontWeight::MEDIUM)
                .child(title.into()),
        )
        .child(subtitle(description, p))
}
fn row(narrow: bool) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(14.))
        .when(narrow, |d| d.flex_col().items_start())
}
fn surface(p: &HubPalette, w: f32, small: bool) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(18.))
        .min_h(px(500.))
        .border_1()
        .border_color(p.card_border)
        .rounded(px(if small { 16. } else { 20. }))
        .p(px(if small {
            16.
        } else {
            (w * 0.03).clamp(18., 30.)
        }))
        .bg(p.card_bg.opacity(0.76))
}
fn empty(
    library: bool,
    actions: &NetworkSourcesActions,
    open: bool,
    p: &HubPalette,
    locale: UiLocale,
) -> AnyElement {
    let mut add = Button::new(
        "net-empty-add",
        l(locale, "添加网络源", "Add Network Source"),
        Kind::Brand,
        NetworkSourcesAction::ToggleCreateForm,
        actions,
    )
    .icon("plus");
    if open {
        add.action = None;
    }
    div()
        .min_h(px(if library { 212. } else { 260. }))
        .p(px(22.))
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .text_color(p.fg_muted)
        .when(!library, |d| {
            d.rounded(px(18.))
                .border_1()
                .border_dashed()
                .border_color(p.card_border.blend(p.primary.opacity(0.28)))
        })
        .child(
            div()
                .size(px(42.))
                .rounded(px(13.))
                .bg(p.primary.opacity(0.10))
                .text_color(p.primary)
                .flex()
                .items_center()
                .justify_center()
                .child(crate::shell_css::PrimeIcon(
                    if library { "book" } else { "server" },
                    18.,
                )),
        )
        .child(
            div()
                .text_size(px(16.))
                .font_weight(FontWeight::BOLD)
                .child(if library {
                    l(locale, "媒体库还是空的", "Your Library Is Still Empty")
                } else {
                    l(locale, "还没有网络源", "No Network Sources Yet")
                }),
        )
        .child(div().max_w(px(430.)).text_center().child(subtitle(
            if library {
                l(
                    locale,
                    "在“网络源”中浏览一个目录，再使用“入库此目录”把音乐带到这里。",
                    "Browse a folder in Sources, then use Import Folder to bring your music here.",
                )
            } else {
                l(
                    locale,
                    "添加你的 NAS、WebDAV 或其他远程音乐服务，然后开始浏览。",
                    "Add your NAS, WebDAV or another remote music service to start browsing.",
                )
            },
            p,
        )))
        .when(!library, |d| d.child(add))
        .into_any_element()
}

#[derive(IntoElement)]
struct ProfileCard {
    profile: NetworkProfileItem,
    index: usize,
    narrow: bool,
    small: bool,
    actions: NetworkSourcesActions,
    locale: UiLocale,
}
impl RenderOnce for ProfileCard {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(w, cx);
        let id = format!("net-profile-{}", self.index);
        let state = w.use_keyed_state(format!("{id}-motion"), cx, |_, _| {
            (
                false,
                Tween::new(0f32, Instant::now()),
                Tween::new(0f32, Instant::now()),
            )
        });
        let now = Instant::now();
        let full = crate::control_transition::policy(w, cx) > 120;
        let (y, border, moving) = state.update(cx, |s, _| {
            let target = if s.0 { 1. } else { 0. };
            let (y, a) = s.1.sample(
                target,
                Timing {
                    duration: if full { 0.18 } else { 0. },
                    curve: twilight_ui::parse_css_easing("cubic-bezier(.22,1,.36,1)"),
                    ..Default::default()
                },
                now,
                |a, b, p| a + (b - a) * p,
            );
            let (b, c) = s.2.sample(
                target,
                Timing {
                    duration: if full { 0.18 } else { 0. },
                    ..Default::default()
                },
                now,
                |a, b, p| a + (b - a) * p,
            );
            (if full { -2. * y } else { 0. }, b, a || c)
        });
        if moving {
            w.request_animation_frame();
        }
        let source = self.profile;
        let endpoint = format!(
            "{}{}",
            source.host,
            source.port.map(|v| format!(":{v}")).unwrap_or_default()
        );
        let actions = div()
            .flex()
            .items_center()
            .gap(px(14.))
            .when(self.narrow, |d| d.w_full())
            .children([
                Button::new(
                    format!("net-browse-{}", self.index),
                    l(self.locale, "浏览", "Browse"),
                    Kind::Brand,
                    NetworkSourcesAction::EnterBrowse(source.id.clone()),
                    &self.actions,
                )
                .icon("folder-open")
                .expand(self.small)
                .into_any_element(),
                Button::new(
                    format!("net-test-{}", self.index),
                    l(self.locale, "测试", "Test"),
                    Kind::Soft,
                    NetworkSourcesAction::TestProfile(source.id.clone()),
                    &self.actions,
                )
                .expand(self.small)
                .into_any_element(),
                Button::new(
                    format!("net-del-{}", self.index),
                    l(self.locale, "删除", "Delete"),
                    Kind::Danger,
                    NetworkSourcesAction::DeleteProfile(source.id.clone()),
                    &self.actions,
                )
                .expand(self.small)
                .into_any_element(),
            ]);
        let audit = id.clone();
        row(self.narrow)
            .on_children_prepainted(move |b, w, cx| {
                twilight_ui::audit::record(audit.clone(), b, cx);
                if cx
                    .try_global::<twilight_ui::audit::NativeUiAudit>()
                    .is_some()
                {
                    let a = cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
                    a.values.insert(
                        audit.clone(),
                        serde_json::json!({"y":y,"border":border,"frame":w.layout_pass()})
                            .to_string(),
                    );
                }
            })
            .id(SharedString::from(id))
            .relative()
            .top(px(y))
            .min_h(px(82.))
            .px(px(15.))
            .py(px(13.))
            .rounded(px(15.))
            .border_1()
            .border_color(blend(p.card_border, p.primary.opacity(0.30), border))
            .bg(p.card_bg.opacity(0.75))
            .on_hover(move |value, w, cx| {
                state.update(cx, |s, _| s.0 = *value);
                w.refresh();
            })
            .child(
                div()
                    .size(px(36.))
                    .flex_none()
                    .rounded(px(10.))
                    .bg(p.primary.opacity(0.11))
                    .text_color(p.primary)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(crate::shell_css::PrimeIcon("server", 16.)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .min_w_0()
                            .child(
                                div()
                                    .min_w_0()
                                    .text_ellipsis()
                                    .line_height(px(23.1))
                                    .font_weight(FontWeight::NORMAL)
                                    .child(source.name),
                            )
                            .child(
                                div()
                                    .rounded_full()
                                    .px(px(6.))
                                    .py(px(2.))
                                    .text_size(px(10.))
                                    .font_weight(FontWeight::EXTRA_BOLD)
                                    .bg(p.primary.opacity(0.09))
                                    .text_color(p.primary)
                                    .child(source.protocol.label().to_uppercase()),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(19.8))
                            .text_color(p.fg_muted)
                            .text_ellipsis()
                            .child(endpoint),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(19.8))
                            .text_color(p.fg_muted)
                            .text_ellipsis()
                            .child(format!(
                                "{} · {}",
                                source.root_path,
                                if source.credential_kind == NetworkAuthKind::Anonymous {
                                    l(self.locale, "匿名", "Anonymous")
                                } else {
                                    l(self.locale, "需认证", "Authentication Required")
                                }
                            )),
                    ),
            )
            .child(actions)
    }
}

fn entry_list(
    entries: &[NetworkDirEntryItem],
    library: bool,
    narrow: bool,
    actions: &NetworkSourcesActions,
    p: &HubPalette,
    locale: UiLocale,
) -> AnyElement {
    let p = *p;
    let mut list = div()
        .flex()
        .flex_col()
        .rounded(px(14.))
        .border_1()
        .border_color(p.card_border)
        .overflow_hidden();
    for (i, e) in entries.iter().enumerate() {
        let dir = e.kind == NetworkEntryKind::Directory;
        let audio = e.kind == NetworkEntryKind::Audio;
        let audit = format!("net-entry-open-{i}-{}", e.id);
        let bus = actions.clone();
        let action = if dir {
            NetworkSourcesAction::NavigatePath(e.path.clone())
        } else {
            NetworkSourcesAction::PlayEntry(e.id.clone())
        };
        let icon = if library {
            if e.cover_url.is_some() {
                CoverImg::new(e.cover_url.clone(), px(30.), px(6.)).into_any_element()
            } else {
                div()
                    .size(px(30.))
                    .rounded(px(6.))
                    .bg(p.primary.opacity(0.08))
                    .text_color(p.fg_muted)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(crate::shell_css::PrimeIcon("music", 12.))
                    .into_any_element()
            }
        } else {
            div()
                .w(px(if narrow { 24. } else { 26. }))
                .flex_none()
                .flex()
                .justify_center()
                .text_color(p.primary)
                .child(crate::shell_css::PrimeIcon(
                    if dir {
                        "folder"
                    } else if audio {
                        "music"
                    } else {
                        "file"
                    },
                    14.,
                ))
                .into_any_element()
        };
        let name_id = audit.clone();
        let name = div()
            .on_children_prepainted(move |b, _, cx| {
                twilight_ui::audit::record(audit.clone(), b, cx)
            })
            .id(SharedString::from(name_id))
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .min_w_0()
            .text_ellipsis()
            .font_weight(if dir {
                FontWeight(750.)
            } else {
                FontWeight::SEMIBOLD
            })
            .role(gpui::Role::Button)
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .focus_visible(move |d| d.text_color(p.primary))
            .on_click(move |_, _, _| bus.emit(&action))
            .child(if library {
                e.title.clone().unwrap_or_else(|| e.name.clone())
            } else {
                e.name.clone()
            });
        let meta = if library {
            [
                e.artist.clone(),
                e.duration_sec.filter(|d| *d > 0.).map(format_duration_mmss),
                Some(e.profile_name.clone()),
            ]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
        } else {
            format_byte_size(e.size_bytes)
        };
        let controls = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .when(narrow, |d| d.ml(px(36.)).mb(px(5.)))
            .child(Button::new(
                format!("net-play-{i}"),
                l(locale, "播放", "Play"),
                Kind::Pill,
                NetworkSourcesAction::PlayEntry(e.id.clone()),
                actions,
            ))
            .child(Button::new(
                format!("net-enq-{i}"),
                l(locale, "加队列", "Enqueue"),
                Kind::Pill,
                NetworkSourcesAction::EnqueueEntry(e.id.clone()),
                actions,
            ))
            .when(library, |d| {
                d.child(Button::new(
                    format!("net-rm-{i}"),
                    l(locale, "移除", "Remove"),
                    Kind::PillDanger,
                    NetworkSourcesAction::RemoveLibraryEntry(e.id.clone()),
                    actions,
                ))
            });
        let mut content = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .w_full()
            .child(icon)
            .child(name)
            .when(!narrow, |d| {
                d.child(
                    div()
                        .min_w(px(if library { 120. } else { 92. }))
                        .max_w(px(300.))
                        .text_size(px(12.))
                        .text_color(p.fg_muted)
                        .text_ellipsis()
                        .text_right()
                        .child(meta),
                )
            });
        if !narrow && audio {
            content = content.child(controls.into_any_element());
        }
        let primary = p.primary;
        let row = div()
            .id(SharedString::from(format!("net-entry-{i}")))
            .min_h(px(52.))
            .px(px(12.))
            .py(px(5.))
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(if narrow { 12. } else { 6. }))
            .when(i + 1 < entries.len(), |d| {
                d.border_b_1().border_color(p.card_border)
            })
            .hover(move |d| d.bg(primary.opacity(0.05)))
            .child(content)
            .when(narrow && audio, |d| {
                d.child(
                    div()
                        .ml(px(36.))
                        .mb(px(5.))
                        .flex()
                        .gap(px(6.))
                        .child(Button::new(
                            format!("net-play-{i}"),
                            l(locale, "播放", "Play"),
                            Kind::Pill,
                            NetworkSourcesAction::PlayEntry(e.id.clone()),
                            actions,
                        ))
                        .child(Button::new(
                            format!("net-enq-{i}"),
                            l(locale, "加队列", "Enqueue"),
                            Kind::Pill,
                            NetworkSourcesAction::EnqueueEntry(e.id.clone()),
                            actions,
                        ))
                        .when(library, |d| {
                            d.child(Button::new(
                                format!("net-rm-{i}"),
                                l(locale, "移除", "Remove"),
                                Kind::PillDanger,
                                NetworkSourcesAction::RemoveLibraryEntry(e.id.clone()),
                                actions,
                            ))
                        }),
                )
            });
        list = list.child(row);
    }
    list.into_any_element()
}

fn browser(
    m: &NetworkSourcesPageModel,
    profile: &NetworkProfileItem,
    bus: &NetworkSourcesActions,
    p: &HubPalette,
    locale: UiLocale,
    width: f32,
    narrow: bool,
    small: bool,
) -> AnyElement {
    let audio = m
        .entries
        .iter()
        .filter(|e| e.kind == NetworkEntryKind::Audio)
        .count();
    let marked = profile.bookmarks.contains(&m.current_path);
    let mut crumbs = div().flex().flex_wrap().gap(px(7.));
    for (i, (label, path)) in normalize_breadcrumbs(&m.current_path)
        .into_iter()
        .enumerate()
    {
        crumbs = crumbs.child(Button::new(
            format!("net-crumb-{i}"),
            if i == 0 {
                l(locale, "根目录", "Root").to_owned()
            } else {
                label
            },
            Kind::Chip(path == m.current_path),
            NetworkSourcesAction::NavigatePath(path),
            bus,
        ));
    }
    let mut bookmarks = div().flex().flex_wrap().gap(px(7.));
    for (i, path) in profile.bookmarks.iter().enumerate() {
        bookmarks = bookmarks.child(
            div()
                .flex()
                .items_center()
                .rounded_full()
                .bg(p.card_bg.opacity(0.74))
                .child(Button::new(
                    format!("net-bm-go-{i}"),
                    path.clone(),
                    Kind::Chip(false),
                    NetworkSourcesAction::NavigatePath(path.clone()),
                    bus,
                ))
                .child(
                    Button::new(
                        format!("net-bm-rm-{i}"),
                        "",
                        Kind::Text,
                        NetworkSourcesAction::RemoveBookmark(path.clone()),
                        bus,
                    )
                    .icon("times"),
                ),
        );
    }
    surface(p, width, small)
        .child(
            row(narrow)
                .items_start()
                .child(heading(
                    "CONNECTED SOURCE",
                    profile.name.clone(),
                    format!(
                        "{} · {}{}",
                        profile.protocol.label().to_uppercase(),
                        profile.host,
                        profile.port.map(|v| format!(":{v}")).unwrap_or_default()
                    ),
                    p,
                ))
                .child(
                    Button::new(
                        "net-leave-browse",
                        l(locale, "返回来源列表", "Back to Sources"),
                        Kind::Soft,
                        NetworkSourcesAction::LeaveBrowse,
                        bus,
                    )
                    .icon("arrow-left"),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .py(px(13.))
                .border_t_1()
                .border_color(p.card_border)
                .child(kicker(l(locale, "当前位置", "Current Path"), p))
                .child(crumbs),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .py(px(13.))
                .border_t_1()
                .border_color(p.card_border)
                .child(
                    row(false)
                        .child(kicker(l(locale, "收藏目录", "Bookmarked Folders"), p))
                        .child(
                            Button::new(
                                "net-bm-toggle",
                                if marked {
                                    l(locale, "取消收藏", "Remove Bookmark")
                                } else {
                                    l(locale, "收藏此目录", "Bookmark Folder")
                                },
                                Kind::Soft,
                                NetworkSourcesAction::ToggleBookmark(m.current_path.clone()),
                                bus,
                            )
                            .icon(if marked {
                                "bookmark-fill"
                            } else {
                                "bookmark"
                            }),
                        ),
                )
                .when(!profile.bookmarks.is_empty(), |d| d.child(bookmarks)),
        )
        .child(
            row(narrow)
                .items_end()
                .p(px(15.))
                .rounded(px(14.))
                .bg(p.primary.opacity(0.07))
                .child(
                    div()
                        .child(kicker(l(locale, "目录操作", "Folder Actions"), p))
                        .child(subtitle(
                            if locale.is_en() {
                                format!(
                                    "{audio} loaded audio tracks{}",
                                    if m.has_more_entries {
                                        format!(" ({} entries)", m.total_entries)
                                    } else {
                                        String::new()
                                    }
                                )
                            } else {
                                format!(
                                    "{audio} 首已加载音频{}",
                                    if m.has_more_entries {
                                        format!("（目录共 {} 项）", m.total_entries)
                                    } else {
                                        String::new()
                                    }
                                )
                            },
                            p,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(14.))
                        .child(
                            Button::new(
                                "net-play-all-dir",
                                if m.has_more_entries {
                                    l(locale, "播放全部（全部）", "Play All (All)").into()
                                } else if locale.is_en() {
                                    format!("Play All ({audio})")
                                } else {
                                    format!("播放全部（{audio}）")
                                },
                                Kind::Brand,
                                NetworkSourcesAction::PlayAllDirectory,
                                bus,
                            )
                            .icon("play")
                            .disabled((audio == 0 && !m.has_more_entries) || m.browsing_busy),
                        )
                        .child(
                            Button::new(
                                "net-imp-dir",
                                if m.scanning_busy {
                                    l(locale, "入库中…", "Importing…")
                                } else {
                                    l(locale, "入库此目录", "Import Folder")
                                },
                                Kind::Soft,
                                NetworkSourcesAction::ImportDirectoryToLibrary,
                                bus,
                            )
                            .icon("database")
                            .disabled(m.scanning_busy),
                        ),
                ),
        )
        .when(m.browsing_busy, |d| {
            d.child(subtitle(l(locale, "正在读取目录…", "Reading folder…"), p))
        })
        .when(!m.entries.is_empty(), |d| {
            d.child(entry_list(&m.entries, false, narrow, bus, p, locale))
        })
        .when(m.has_more_entries, |d| {
            d.child(
                Button::new(
                    "net-more-entries",
                    if locale.is_en() {
                        format!("Load More ({}/{})", m.entries.len(), m.total_entries)
                    } else {
                        format!("加载更多（{}/{}）", m.entries.len(), m.total_entries)
                    },
                    Kind::Soft,
                    NetworkSourcesAction::LoadMoreEntries,
                    bus,
                )
                .disabled(m.browsing_busy),
            )
        })
        .when(
            m.entries.is_empty() && !m.browsing_busy && m.error.is_none(),
            |d| {
                d.child(
                    div()
                        .min_h(px(212.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(p.fg_muted)
                        .child(l(locale, "该目录为空", "This folder is empty")),
                )
            },
        )
        .into_any_element()
}
fn library(
    m: &NetworkSourcesPageModel,
    bus: &NetworkSourcesActions,
    p: &HubPalette,
    locale: UiLocale,
    width: f32,
    narrow: bool,
    small: bool,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let change = bus.clone();
    let clear = bus.clone();
    surface(p, width, small)
        .child(
            row(narrow)
                .mb(px(3.))
                .child(heading(
                    "NETWORK LIBRARY",
                    l(locale, "网络媒体库", "Network Library"),
                    l(
                        locale,
                        "从已入库的远程音乐中搜索并直接播放。",
                        "Search and play directly from indexed remote music.",
                    ),
                    p,
                ))
                .child(
                    Button::new(
                        "net-enrich",
                        if m.enriching_busy {
                            l(locale, "解析中…", "Reading…")
                        } else {
                            l(locale, "解析元数据", "Read Metadata")
                        },
                        Kind::Soft,
                        NetworkSourcesAction::EnrichLibraryMetadata,
                        bus,
                    )
                    .icon("sparkles")
                    .disabled(m.enriching_busy || m.loading),
                ),
        )
        .child(
            SearchField::new("net-lib-search-in", m.library_query.clone())
                .placeholder(l(locale, "搜索歌曲文件名…", "Search track filename…"))
                .track_focus(make_focus_handle("net-lib-search", w, cx))
                .h(px(44.))
                .rounded(px(12.))
                .w_full()
                .on_change(move |query, w, _| {
                    change.emit(&NetworkSourcesAction::UpdateLibraryQuery(query));
                    w.refresh();
                })
                .on_clear(move |w, _| {
                    clear.emit(&NetworkSourcesAction::UpdateLibraryQuery(String::new()));
                    w.refresh();
                }),
        )
        .when(!m.library_entries.is_empty(), |d| {
            d.child(entry_list(&m.library_entries, true, narrow, bus, p, locale))
        })
        .when(m.library_has_more, |d| {
            d.child(
                Button::new(
                    "net-library-more",
                    if locale.is_en() {
                        format!(
                            "Load More ({}/{})",
                            m.library_entries.len(),
                            m.library_total
                        )
                    } else {
                        format!(
                            "加载更多（{}/{}）",
                            m.library_entries.len(),
                            m.library_total
                        )
                    },
                    Kind::Soft,
                    NetworkSourcesAction::LoadMoreLibrary,
                    bus,
                )
                .disabled(m.loading),
            )
        })
        .when(m.library_entries.is_empty() && !m.loading, |d| {
            d.child(empty(true, bus, false, p, locale))
        })
        .into_any_element()
}
pub(super) fn render(view: NetworkSourcesPageView, w: &mut Window, cx: &mut App) -> AnyElement {
    let p = palette(w, cx);
    let locale = ActiveLocaleState::current(cx);
    let m = &view.model;
    let bus = &view.actions;
    let viewport = w.viewport_size().width.as_f32();
    let observed = w.use_keyed_state("net-page-width", cx, |_, _| viewport);
    let width = *observed.read(cx);
    let inset = if viewport <= 760. {
        16.
    } else {
        (viewport * 0.05).clamp(24., 72.)
    };
    let content_width = (width - inset * 2.).min(1180.);
    let narrow = content_width <= 760.;
    let small = content_width <= 460.;
    let toggle = div()
        .flex()
        .items_center()
        .gap(px(4.))
        .p(px(4.))
        .rounded(px(12.))
        .border_1()
        .border_color(p.card_border)
        .bg(p.card_bg.opacity(0.74))
        .when(small, |d| d.w_full())
        .child(
            Button::new(
                "net-view-prof",
                l(locale, "网络源", "Sources"),
                Kind::Tab(m.view_mode == NetworkViewMode::Profiles),
                NetworkSourcesAction::SwitchView(NetworkViewMode::Profiles),
                bus,
            )
            .icon("server")
            .expand(small),
        )
        .child(
            Button::new(
                "net-view-lib",
                l(locale, "媒体库", "Library"),
                Kind::Tab(m.view_mode == NetworkViewMode::Library),
                NetworkSourcesAction::SwitchView(NetworkViewMode::Library),
                bus,
            )
            .icon("book")
            .expand(small),
        );
    let title=div().flex().flex_col().min_w_0().child(kicker("REMOTE MUSIC",&p))
        .child(div().text_size(px(if viewport<=460.{25.}else{(viewport*0.03).clamp(25.,33.)})).line_height(px(38.94)).font_weight(FontWeight::MEDIUM).child(l(locale,"网络源","Network Sources")))
        .child(subtitle(l(locale,"连接 NAS 或远程服务器，将重点放在可播放的音乐和已连接来源上。","Connect a NAS or remote server with a focus on playable music and connected sources."),&p));
    let header = if viewport <= 760. {
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(12.))
            .pt(px(52.))
            .child(toggle)
            .child(title)
    } else {
        row(narrow)
            .gap(px(if narrow { 12. } else { 20. }))
            .child(title)
            .child(toggle)
    };
    let profile = m
        .browsing_profile_id
        .as_ref()
        .and_then(|id| m.profiles.iter().find(|p| &p.id == id));
    let body = if let Some(profile) = profile {
        browser(m, profile, bus, &p, locale, viewport, narrow, small)
    } else if m.view_mode == NetworkViewMode::Library {
        library(m, bus, &p, locale, viewport, narrow, small, w, cx)
    } else {
        let form = network_form::render(m, bus, locale, w, cx, &p);
        div().flex().flex_col().gap(px(18.))
            .child(row(narrow).mb(px(-2.)).child(heading("CONNECTED SOURCES",l(locale,"已连接的来源","Connected Sources"),l(locale,"选择一个来源浏览音乐；连接与缓存维护被收纳为次要操作。","Pick a source to browse music; connection and cache maintenance are tucked into secondary actions."),&p))
                .child(Button::new("net-top-add",if m.form.show_create_form{l(locale,"收起表单","Hide Form")}else{l(locale,"添加网络源","Add Network Source")},Kind::Brand,NetworkSourcesAction::ToggleCreateForm,bus).icon(if m.form.show_create_form{"minus"}else{"plus"})))
            .child(row(false).min_h(px(38.)).px(px(12.)).rounded(px(11.)).bg(p.card_bg.opacity(0.64)).text_size(px(12.)).text_color(p.fg_muted)
                .child(div().flex().items_center().gap(px(7.)).child(crate::shell_css::PrimeIcon("database",12.)).child(format!("{} {}",l(locale,"网络源缓存","Network Cache"),format_byte_size(m.cache_status.total_bytes))))
                .child(Button::new("net-clear-cache",l(locale,"清理缓存","Clear Cache"),Kind::Text,NetworkSourcesAction::ClearCache,bus)))
            .children(form)
            .child(if m.loading{div().p(px(30.)).text_center().text_color(p.fg_muted).child(l(locale,"加载中…","Loading…")).into_any_element()}
                else if m.profiles.is_empty(){empty(false,bus,m.form.show_create_form,&p,locale)}
                else{div().flex().flex_col().gap(px(10.)).children(m.profiles.iter().enumerate().map(|(i,profile)|ProfileCard{profile:profile.clone(),index:i,narrow,small,actions:bus.clone(),locale})).into_any_element()})
            .into_any_element()
    };
    let scroll = w
        .use_keyed_state("network-sources-scroll-handle", cx, |_, _| {
            ScrollHandle::new()
        })
        .read(cx)
        .clone();
    let mut content = div()
        .w_full()
        .max_w(px(1180.))
        .mx_auto()
        .text_color(p.fg)
        .text_size(px(14.))
        .line_height(gpui::relative(1.65))
        .child(header.mb(px(28.)));
    for (message, error) in [(m.error.as_ref(), true), (m.notice.as_ref(), false)] {
        if let Some(message) = message {
            let dark=ActiveThemeState::for_window(w,cx).is_some_and(|t|t.palette.is_dark);
            let ink = token(w,cx,if error { "--te-danger-soft-fg" } else { "--te-success-soft-fg" },if error { p.danger } else if dark { rgb(0x5ee3b4).into() } else { rgb(0x16a34a).into() });
            let fallback=if dark {if error { rgba(0xd94f7d29).into() } else { rgba(0x14b88126).into() }} else if error { rgb(0xfef2f2).into() } else { rgb(0xf0fdf4).into() };
            let background = token(w,cx,if error { "--te-danger-soft-bg" } else { "--te-success-soft-bg" },fallback);
            content = content.child(
                div()
                    .mb(px(14.))
                    .px(px(13.))
                    .py(px(10.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(ink.opacity(0.28))
                    .bg(background)
                    .text_color(ink)
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(message.clone()),
            );
        }
    }
    content = content.child(body);
    let confirm = m.confirmation.clone();
    div()
        .relative()
        .size_full()
        .on_children_prepainted(move |b, w, cx| {
            if let Some(b) = b.first() {
                let width = b.size.width.as_f32();
                if (*observed.read(cx) - width).abs() > 0.5 {
                    observed.update(cx, |v, _| *v = width);
                    w.refresh();
                }
            }
        })
        .child(
            div()
                .id("network-sources-scroll")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .px(px(inset))
                .pt(px(view.caption_padding))
                .pb(px(if viewport <= 900. { 118. } else { 132. }))
                .child(content),
        )
        .child(
            div()
                .absolute()
                .top(px(8.))
                .bottom(px(8.))
                .right(px(2.))
                .child(
                    OverlayScrollbar::from_scroll_handle("network-sources-scroll-bar", &scroll)
                        .near(true),
                ),
        )
        .when_some(confirm, |d, ask| {
            d.child(network_confirmation(ask, view.actions, locale, w, cx, &p))
        })
        .into_any_element()
}
