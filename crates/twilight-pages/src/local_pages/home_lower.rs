//! LocalDashboard's library-backed listening ranks, calendar and album tiles.
#[path = "home_gallery.rs"]
mod gallery;
#[path = "home_more.rs"]
pub(super) mod more;
use super::home_shelves_css as css;
use super::{LocalPagesView, types::*};
use crate::home_text::TrackedText;
use chrono::{Datelike, Months, NaiveDate};
use gpui::{prelude::*, *};
use std::time::Instant;
use twilight_ui::{ActiveLocaleState, ActiveThemeState, UiLocale, l};
struct Hover {
    over: bool,
    from: f32,
    target: f32,
    started: Instant,
}
fn hover_value(
    id: String,
    animate: bool,
    w: &mut Window,
    cx: &mut Context<LocalPagesView>,
) -> (Entity<Hover>, f32) {
    let state = w.use_keyed_state(id, cx, |_, _| Hover {
        over: false,
        from: 0.,
        target: 0.,
        started: Instant::now(),
    });
    let pointer = !w.last_input_was_touch() && !w.last_input_was_keyboard();
    let (value, moving) = state.update(cx, |s, _| {
        let target = if s.over && pointer { 1. } else { 0. };
        let t = (s.started.elapsed().as_secs_f32() / 0.16).min(1.);
        let value = if animate {
            s.from
                + (s.target - s.from)
                    * twilight_ui::theme_cx::CubicBezier {
                        x1: 0.22,
                        y1: 1.,
                        x2: 0.36,
                        y2: 1.,
                    }
                    .sample(t)
        } else {
            target
        };
        let changed = target != s.target;
        if changed {
            s.from = value;
            s.target = target;
            s.started = Instant::now();
        }
        (
            value,
            animate && (changed || (t < 1. && s.from != s.target)),
        )
    });
    if moving {
        w.request_animation_frame();
    }
    (state, value)
}
fn blend_color(from: Hsla, to: Hsla, t: f32) -> Hsla {
    let a: Rgba = from.into();
    let b: Rgba = to.into();
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
    .into()
}
struct DayHint(String);
impl Render for DayHint {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ActiveThemeState::for_window(w, cx).unwrap_or_else(|| ActiveThemeState::global(cx));
        div()
            .px(px(9.))
            .py(px(6.))
            .rounded(px(6.))
            .bg(t.palette.card_bg)
            .text_color(t.palette.fg)
            .text_size(px(12.))
            .child(self.0.clone())
    }
}
fn cover(src: Option<String>, radius: f32, dark: bool, parent: css::PaintStyle) -> AnyElement {
    static LIGHT: std::sync::LazyLock<std::sync::Arc<Image>> = std::sync::LazyLock::new(|| {
        std::sync::Arc::new(Image::from_bytes(
            ImageFormat::Webp,
            crate::playing_music::stage::default_cover_bytes(true).to_vec(),
        ))
    });
    static DARK: std::sync::LazyLock<std::sync::Arc<Image>> = std::sync::LazyLock::new(|| {
        std::sync::Arc::new(Image::from_bytes(
            ImageFormat::Webp,
            crate::playing_music::stage::default_cover_bytes(false).to_vec(),
        ))
    });
    let source = src
        .filter(|s| !s.trim().is_empty())
        .map(|s| twilight_ui::resolve_image_source(&s))
        .unwrap_or_else(|| ImageSource::Image(if dark { DARK.clone() } else { LIGHT.clone() }));
    twilight_ui::native_style_scope::scope(
        img(source)
            .size_full()
            .rounded(px(radius))
            .object_fit(ObjectFit::Cover),
        css::semantic("img", &[]),
    )
    .resolve_style(move |mut image, style, w, _| {
        // GPUI's ancestor overflow mask is rectangular. Match the rounded
        // cover on the image itself, including author changes to its parent.
        if let Some(parent) = parent.borrow().as_ref() {
            let radius = parent
                .properties
                .get("border-top-left-radius")
                .and_then(|value| css::pixels(value, parent.font_px, w))
                .unwrap_or(radius);
            image = image.rounded(px(radius));
        }
        let fit = style
            .and_then(|s| s.authored_property("object-fit"))
            .map(|v| match v {
                "contain" => ObjectFit::Contain,
                "fill" => ObjectFit::Fill,
                "none" => ObjectFit::None,
                "scale-down" => ObjectFit::ScaleDown,
                _ => ObjectFit::Cover,
            });
        let image = css::extra(image, style, w);
        if let Some(fit) = fit {
            image.object_fit(fit)
        } else {
            image
        }
    })
    .into_any_element()
}
fn marker(id: impl Into<String>) -> impl IntoElement {
    let id = id.into();
    canvas(
        move |b, _, cx| twilight_ui::audit::record(id.clone(), vec![b], cx),
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .size_full()
}
fn panel_marker(id: &'static str) -> impl IntoElement {
    canvas(
        move |bounds, _, cx| twilight_ui::audit::record(id.into(), vec![bounds.dilate(px(1.))], cx),
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .size_full()
}
fn duration(seconds: f64, locale: UiLocale) -> String {
    match locale {
        UiLocale::ZhCn => {
            if seconds >= 3600. {
                format!("{:.1} 小时", seconds / 3600.)
            } else {
                format!("{} 分钟", (seconds / 60.).round().max(1.) as i64)
            }
        }
        UiLocale::EnUs => {
            if seconds >= 3600. {
                format!("{:.1} hr", seconds / 3600.)
            } else {
                format!("{} min", (seconds / 60.).round().max(1.) as i64)
            }
        }
    }
}
fn artist(name: &str, locale: UiLocale) -> String {
    if name.trim().is_empty() {
        l(locale, "未知艺术家", "Unknown Artist").into()
    } else {
        name.into()
    }
}
fn playing_button(
    id: String,
    label: String,
    actions: LocalPagesActions,
    action: Option<LocalPagesAction>,
    el: Div,
    accent: Hsla,
    w: &mut Window,
    cx: &mut Context<LocalPagesView>,
) -> Stateful<Div> {
    let mouse = actions.clone();
    let click = action.clone();
    let audit = id.clone();
    let focus = w
        .use_keyed_state(format!("{id}-focus"), cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone();
    let outline = focus.clone();
    el.relative()
        .child(
            canvas(
                move |bounds, _, cx| {
                    twilight_ui::audit::record(audit.clone(), vec![bounds], cx);
                    bounds
                },
                move |_, bounds, w, _| {
                    if outline.is_focused(w) && w.last_input_was_keyboard() {
                        w.paint_quad(quad(
                            bounds.dilate(px(6.)),
                            px(16.),
                            gpui::transparent_black(),
                            px(2.),
                            accent,
                            Default::default(),
                        ));
                    }
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
        .id(SharedString::from(id))
        .role(Role::Button)
        .aria_label(label)
        .when(action.is_some(), |d| {
            d.track_focus(&focus)
                .tab_stop(true)
                .cursor_pointer()
                .on_click(move |_, _, _| {
                    if let Some(cmd) = &click {
                        mouse.dispatch(cmd)
                    }
                })
                .on_key_down(move |e, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                        w.prevent_default();
                        if let Some(cmd) = &action {
                            actions.dispatch(cmd)
                        }
                    }
                })
        })
}
impl LocalPagesView {
    pub(super) fn home_lower(
        &self,
        width: f32,
        card_width: f32,
        today: NaiveDate,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let t = ActiveThemeState::for_window(w, cx).unwrap_or_else(|| ActiveThemeState::global(cx));
        let ink = t.tokens.color("color.neutral.900");
        let muted = t.tokens.color("color.neutral.500");
        let line = t.tokens.color("surface.cardBorder");
        let paper = t.tokens.color("surface.card");
        let accent = t.tokens.color("color.primary.500");
        let hover = t.palette.hover_bg;
        let cyan = t.tokens.color("--te-accent-cyan");
        let dark = t.tone == twilight_theme::ThemeTone::Dark;
        let body = t.tokens.length("typography.bodySize", width).as_f32() / 14.;
        let display = t.tokens.fonts("typography.display").first().cloned();
        let small_view = card_width <= 520.;
        let stacked = width <= 1120. || card_width <= 940.;
        let shadow = if dark {
            gpui::black().opacity(0.3)
        } else {
            rgb(0x0f172a).opacity(0.09).into()
        };
        let animate = self.home_chrome.motion && !cx.reduce_motion();
        let data = &self.model.home_shelves;
        if let Some(signal) = &self.home_signal {
            signal.update(cx, |signal, _| {
                signal.content_width = card_width;
                signal.flat = false;
            });
        }
        if let Some(e) = &data.error {
            let reload = l(locale, "重新读取", "Reload");
            let problem = div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(match locale {
                    UiLocale::ZhCn => format!("首页资料读取失败：{e}"),
                    UiLocale::EnUs => format!("Failed to load home shelves: {e}"),
                })
                .child(playing_button(
                    "home-shelves-retry".into(),
                    reload.into(),
                    self.actions.clone(),
                    Some(LocalPagesAction::RefreshLibrary),
                    div()
                        .rounded_full()
                        .border_1()
                        .border_color(line)
                        .px(px(12.))
                        .py(px(5.))
                        .child(reload),
                    accent,
                    w,
                    cx,
                ))
                .into_any_element();
            return div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(22.))
                .child(problem)
                .when_some(self.home_signal.clone(), |d, signal| d.child(signal))
                .into_any_element();
        }
        let pad = (card_width * 0.028).clamp(20., 36.);
        let header = |title: &'static str,
                      more: &'static str,
                      id: &'static str,
                      route: &'static str,
                      w: &mut Window,
                      cx: &mut Context<LocalPagesView>| {
            css::surface(
                div()
                    .relative()
                    .flex()
                    .when(small_view, |d| d.flex_wrap().items_start())
                    .when(!small_view, |d| d.items_end())
                    .justify_between()
                    .gap(px(if small_view { 12. } else { 16. }))
                    .mb(px(18.))
                    .child(marker(format!("{id}-heading")))
                    .child(css::surface(
                        div().min_w_0().child(css::text(
                            div()
                                .text_size(px((if small_view { 18. } else { 21. }) * body))
                                .line_height(px((if small_view { 18. } else { 21. }) * body * 1.3))
                                .font_weight(FontWeight(650.))
                                .when_some(display.clone(), |d, f| d.font_family(f))
                                .child(
                                    TrackedText::new(format!("{id}-title"), title)
                                        .tracking(px(-0.035
                                            * (if small_view { 18. } else { 21. })
                                            * body))
                                        .css_tracking()
                                        .fractional_line_height(),
                                ),
                            "h3",
                            &[],
                        )),
                        "div",
                        &["block-copy"],
                    ))
                    .child({
                        let actions = self.actions.clone();
                        more::render(
                            id,
                            more,
                            body,
                            paper,
                            line,
                            ink,
                            accent,
                            animate,
                            move |_, _, _| {
                                actions.dispatch(&LocalPagesAction::HomeShelfRoute(route))
                            },
                            w,
                            cx,
                        )
                    }),
                "header",
                &["block-head"],
            )
        };
        let panel = || {
            div()
                .relative()
                .flex()
                .flex_col()
                .px(px(pad))
                .py(px(22.))
                .bg(paper)
                .rounded(px(24.))
                .border_1()
                .border_color(line)
        };
        let small = |s: &str, tag: &str, class: &[&str]| {
            css::text_masked(
                div()
                    .text_color(muted)
                    .text_size(px(11.5 * body))
                    .line_height(px(18.975 * body))
                    .font_weight(FontWeight::MEDIUM)
                    .child(
                        TrackedText::new(format!("home-small-{s}"), s.to_owned())
                            .css_tracking()
                            .fractional_line_height(),
                    ),
                tag,
                class,
                None,
                self.appearance_preview && tag == "small",
            )
        };
        let kicker = |id: &'static str, s: &'static str| {
            css::text(
                div()
                    .text_color(muted)
                    .text_size(px(10.5 * body))
                    .line_height(px(17.325 * body))
                    .font_weight(FontWeight(650.))
                    .child(
                        TrackedText::new(id, s)
                            .tracking(px(1.785 * body))
                            .css_tracking()
                            .fractional_line_height(),
                    ),
                "span",
                &["panel-kicker"],
            )
        };
        let mut chart = css::surface(panel(), "article", &["chart-panel"])
            .min_w_0()
            .child(panel_marker("home-chart-panel"))
            .child(css::surface(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .mb(px(16.))
                    .gap(px(12.))
                    .child(kicker("home-chart-kicker", "TOP TRACKS"))
                    .child(small(
                        l(
                            locale,
                            "按累计聆听时长排序",
                            "Sorted by total listening time",
                        ),
                        "small",
                        &[],
                    )),
                "header",
                &["panel-head"],
            ));
        let mut chart_list =
            css::surface(div().flex().flex_col().gap(px(4.)), "div", &["chart-list"]);
        let max = data.rank.iter().map(|r| r.seconds).fold(0_f64, f64::max);
        for (i, row) in data.rank.iter().enumerate() {
            let (hover_state, p) = hover_value(format!("home-rank-hover-{i}"), animate, w, cx);
            let action = row.track_id.as_ref().map(|id| {
                if row.remote {
                    LocalPagesAction::Analytics(AnalyticsAction::PlayTrack(row.key.clone()))
                } else {
                    LocalPagesAction::HomeShelfQueue {
                        album: None,
                        track: Some(id.clone()),
                        revision: data.library_revision,
                    }
                }
            });
            let percent = if max > 0. {
                ((row.seconds / max) * 100.).round().max(6.) as f32 / 100.
            } else {
                0.
            };
            let plays = if row.plays <= 0 {
                l(locale, "还未播放", "Not played yet").into()
            } else {
                match locale {
                    UiLocale::ZhCn => {
                        format!("{} 次 · {}", row.plays, duration(row.seconds, locale))
                    }
                    UiLocale::EnUs => format!(
                        "{} {} · {}",
                        row.plays,
                        if row.plays == 1 { "play" } else { "plays" },
                        duration(row.seconds, locale)
                    ),
                }
            };
            let cover_style = std::rc::Rc::new(std::cell::RefCell::new(None));
            let content = div()
                .relative()
                .flex()
                .items_center()
                .gap(px(14.))
                .px(px(12.))
                .py(px(9.))
                .min_h(px(31. + 41.25 * body))
                .rounded(px(16.))
                .bg(hover.opacity(p))
                .when_some(row.track_id.as_ref(), |d, id| {
                    d.child(self.home_track_marker(id))
                })
                .child(css::text_named(
                    div()
                        .flex_none()
                        .w(px(34.))
                        .text_size(px(19. * body))
                        .line_height(px(31.35 * body))
                        .font_weight(FontWeight::EXTRA_BOLD)
                        .when_some(display.clone(), |d, f| d.font_family(f))
                        .text_color(if i < 3 {
                            blend_color(ink.blend(accent.opacity(0.74)), accent, p)
                        } else {
                            ink.opacity(0.22 + 0.30 * p)
                        })
                        .child(
                            TrackedText::new(
                                format!("home-rank-{i}-number"),
                                format!("{:02}", i + 1),
                            )
                            .tracking(px(-0.38 * body))
                            .css_tracking()
                            .fractional_line_height(),
                        ),
                    "span",
                    if i < 3 {
                        &["chart-rank", "is-podium"][..]
                    } else {
                        &["chart-rank"][..]
                    },
                    Some(format!("home-rank-{i}-chart-rank")),
                ))
                .child(css::capture(
                    div()
                        .flex_none()
                        .size(px(46.))
                        .rounded(px(10.))
                        .shadow(vec![BoxShadow {
                            color: shadow,
                            offset: point(px(0.), px(8.)),
                            blur_radius: px(18.),
                            spread_radius: px(0.),
                            inset: false,
                        }])
                        .overflow_hidden()
                        .child(cover(row.cover.clone(), 10., dark, cover_style.clone())),
                    "span",
                    &["chart-cover"],
                    cover_style,
                ))
                .child(css::surface(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(css::text_named(
                            div()
                                .text_size(px(13.5 * body))
                                .line_height(px(22.275 * body))
                                .h(px(22.275 * body))
                                .font_weight(FontWeight(650.))
                                .truncate()
                                .child(
                                    TrackedText::new(
                                        format!("home-rank-{i}-title"),
                                        row.title.clone(),
                                    )
                                    .css_tracking()
                                    .fractional_line_height(),
                                ),
                            "span",
                            &["chart-title"],
                            Some(format!("home-rank-{i}-chart-title")),
                        ))
                        .child(css::text_masked(
                            div()
                                .text_size(px(11.5 * body))
                                .line_height(px(18.975 * body))
                                .h(px(18.975 * body))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(muted)
                                .truncate()
                                .child(
                                    TrackedText::new(
                                        format!("home-rank-{i}-artist"),
                                        artist(&row.artist, locale),
                                    )
                                    .css_tracking()
                                    .fractional_line_height(),
                                ),
                            "span",
                            &["chart-sub"],
                            Some(format!("home-rank-{i}-chart-sub")),
                            self.appearance_preview,
                        ))
                        .child(css::surface(
                            div()
                                .mt(px(3.))
                                .h(px(4.))
                                .max_w(px(240.))
                                .w_full()
                                .rounded_full()
                                .bg(ink.opacity(0.08))
                                .child(css::node(
                                    div().h_full().w(relative(percent)).rounded_full().bg(
                                        linear_gradient(
                                            90.,
                                            linear_color_stop(accent, 0.),
                                            linear_color_stop(cyan, 1.),
                                        ),
                                    ),
                                    {
                                        let mut node = css::semantic("span", &[]);
                                        node.inline
                                            .insert("width".into(), format!("{}%", percent * 100.));
                                        node
                                    },
                                )),
                            "span",
                            &["chart-bar"],
                        )),
                    "span",
                    &["chart-meta"],
                ))
                .child(css::text_masked(
                    div()
                        .flex_none()
                        .when(card_width <= 720., |d| d.hidden())
                        .text_size(px(11.5 * body))
                        .line_height(px(18.975 * body))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(muted)
                        .child(
                            TrackedText::new(format!("home-rank-{i}-plays"), plays)
                                .css_tracking()
                                .fractional_line_height(),
                        ),
                    "span",
                    &["chart-plays"],
                    Some(format!("home-rank-{i}-chart-plays")),
                    self.appearance_preview,
                ));
            let hovered = hover_state.read(cx).over;
            let row_focus = w
                .use_keyed_state(format!("home-rank-{i}-focus"), cx, |_, cx| {
                    cx.focus_handle()
                })
                .read(cx)
                .clone();
            let mut row_node = css::semantic("button", &["chart-row"]);
            if let Some(track) = &row.track_id {
                row_node
                    .attributes
                    .insert("data-te-track-id".into(), track.clone());
            }
            chart_list = chart_list.child(css::interactive(
                playing_button(
                    format!("home-rank-{i}"),
                    row.title.clone(),
                    self.actions.clone(),
                    action,
                    content,
                    accent,
                    w,
                    cx,
                )
                .on_hover(move |over, w, cx| {
                    hover_state.update(cx, |s, _| s.over = *over);
                    w.refresh();
                }),
                row_node,
                hovered,
                false,
                row_focus,
            ));
        }
        // Reserve the combined fractional line boxes before Taffy rounds individual rows.
        let row_count = data.rank.len() as f32;
        let chart_height = 46.
            + 18.975 * body
            + 16.
            + row_count * (18. + 46_f32.max(41.25 * body + 13.))
            + (row_count - 1.).max(0.) * 4.;
        chart = chart.min_h(px(chart_height)).child(chart_list);
        let cursor = w.use_keyed_state("home-footprint-month", cx, |_, _| {
            today.with_day(1).unwrap()
        });
        let month = *cursor.read(cx);
        let cur = today.with_day(1).unwrap();
        let mut change =
            |delta: i32, id: &'static str, name: &'static str, visible: &'static str| {
                let next = if delta < 0 {
                    month.checked_sub_months(Months::new(1))
                } else {
                    month
                        .checked_add_months(Months::new(1))
                        .filter(|d| *d <= cur)
                };
                let click = cursor.clone();
                let call = cursor.clone();
                let focus = w
                    .use_keyed_state(format!("{id}-focus"), cx, |_, cx| cx.focus_handle())
                    .read(cx)
                    .clone();
                let state = w.use_keyed_state(format!("{id}-hover"), cx, |_, _| false);
                let hovered = *state.read(cx);
                let css_focus = focus.clone();
                let mut node = css::semantic("button", &["cal-nav-btn"]);
                node.state.disabled = next.is_none();
                if next.is_none() {
                    node.attributes.insert("disabled".into(), String::new());
                }
                css::interactive(
                    div()
                        .on_children_prepainted(move |b, _, cx| {
                            twilight_ui::audit::record(id.into(), b, cx)
                        })
                        .id(id)
                        .role(Role::Button)
                        .aria_label(name)
                        .size(px(28.))
                        .flex()
                        .justify_center()
                        .items_center()
                        .rounded_full()
                        .border_1()
                        .border_color(line)
                        .text_size(px(12. * body))
                        .text_color(ink)
                        .font_family("Phosphor")
                        .child(if visible == "‹" {
                            "\u{e138}"
                        } else {
                            "\u{e13a}"
                        })
                        .when(next.is_none(), |d| d.opacity(0.36))
                        .when_some(next, move |d, n| {
                            d.track_focus(&focus)
                                .tab_stop(true)
                                .cursor_pointer()
                                .when(hovered, |d| d.bg(hover))
                                .on_hover(move |v, w, cx| {
                                    state.update(cx, |s, _| *s = *v);
                                    w.refresh();
                                })
                                .on_click(move |_, w, cx| {
                                    click.update(cx, |x, cx| {
                                        *x = n;
                                        cx.notify()
                                    });
                                    w.refresh();
                                })
                                .on_key_down(move |e, w, cx| {
                                    if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                                        cx.stop_propagation();
                                        w.prevent_default();
                                        call.update(cx, |x, cx| {
                                            *x = n;
                                            cx.notify()
                                        });
                                        w.refresh();
                                    }
                                })
                        }),
                    node,
                    hovered,
                    false,
                    css_focus,
                )
            };
        let mut cal = css::surface(panel(), "aside", &["cal-panel"])
            .child(panel_marker("home-calendar-panel"))
            .child(css::surface(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .mb(px(16.))
                    .gap(px(12.))
                    .child(kicker("home-cal-kicker", "CALENDAR"))
                    .child(css::surface(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(change(
                                -1,
                                "home-month-prev",
                                l(locale, "上个月", "Previous month"),
                                "‹",
                            ))
                            .child(css::text_masked(
                                div()
                                    .min_w(px(92.))
                                    .text_center()
                                    .text_size(px(12.5 * body))
                                    .line_height(px(20.625 * body))
                                    .font_weight(FontWeight::BOLD)
                                    .on_children_prepainted(move |b, _, cx| {
                                        twilight_ui::audit::record(
                                            format!("home-calendar-{}", month.format("%Y-%m")),
                                            b,
                                            cx,
                                        )
                                    })
                                    .child(match locale {
                                        UiLocale::ZhCn => {
                                            format!("{}年{}月", month.year(), month.month())
                                        }
                                        UiLocale::EnUs => month.format("%b %Y").to_string(),
                                    }),
                                "span",
                                &["cal-month"],
                                None,
                                self.appearance_preview,
                            ))
                            .child(change(
                                1,
                                "home-month-next",
                                l(locale, "下个月", "Next month"),
                                "›",
                            )),
                        "div",
                        &["cal-nav"],
                    )),
                "header",
                &["panel-head"],
            ));
        let mut grid = div().grid().grid_cols(7).gap(px(6.));
        let mut weekday_grid = div().grid().grid_cols(7).gap(px(6.)).mb(px(8.));
        let weekdays = if locale.is_en() {
            ["M", "T", "W", "T", "F", "S", "S"]
        } else {
            ["一", "二", "三", "四", "五", "六", "日"]
        };
        for w in weekdays {
            weekday_grid = weekday_grid.child(css::text(
                div()
                    .text_center()
                    .text_size(px(10.5 * body))
                    .line_height(px(17.325 * body))
                    .font_weight(FontWeight::BOLD)
                    .text_color(muted)
                    .child(
                        TrackedText::new(format!("home-weekday-{w}"), w)
                            .tracking(px(0.84 * body))
                            .css_tracking()
                            .fractional_line_height(),
                    ),
                "span",
                &[],
            ));
        }
        for _ in 0..month.weekday().num_days_from_monday() {
            grid = grid.child(css::surface(
                div().w_full().aspect_square(),
                "span",
                &["cal-cell", "is-blank"],
            ));
        }
        let end = month
            .checked_add_months(Months::new(1))
            .and_then(|d| d.pred_opt())
            .unwrap_or(month)
            .day();
        let values = (1..=end)
            .map(|day| {
                let date = month.with_day(day).unwrap();
                (date, *data.days.get(&date.to_string()).unwrap_or(&0.))
            })
            .collect::<Vec<_>>();
        let max = values.iter().map(|(_, n)| *n).fold(0_f64, f64::max);
        let active = values.iter().filter(|(_, n)| *n > 0.).count();
        let seconds = values.iter().map(|(_, n)| *n).sum::<f64>();
        for (date, s) in values {
            let level = if max <= 0. || s <= 0. {
                0
            } else {
                (4. * s / max).ceil() as usize
            };
            let key = date.to_string();
            let hint = if s > 0. {
                duration(s, locale)
            } else {
                l(locale, "无记录", "No activity").into()
            };
            let (day_hover, p) = hover_value(format!("home-day-hover-{key}"), animate, w, cx);
            let scale = if animate { 1. + 0.08 * p } else { 1. };
            let bg = if date > today {
                gpui::transparent_black()
            } else if level == 0 {
                ink.opacity(0.04)
            } else {
                accent.opacity([0., 0.16, 0.32, 0.52, 1.][level.min(4)])
            };
            let fg = match level {
                1 => ink.blend(accent.opacity(0.7)),
                2 => ink.blend(accent.opacity(0.55)),
                3.. => paper,
                _ => muted,
            };
            let tooltip = format!("{key} · {hint}");
            let today_cell = date == today;
            let future = date > today;
            let mut node = css::semantic("span", &["cal-cell"]);
            node.classes.push(format!("lv-{level}"));
            if today_cell {
                node.classes.push("is-today".into());
            }
            if future {
                node.classes.push("is-future".into());
            }
            node.attributes.insert("title".into(), tooltip.clone());
            node.state.hover = day_hover.read(cx).over;
            let pose = std::rc::Rc::new(std::cell::Cell::new(css::Pose {
                scale,
                x: 0.,
                y: 0.,
            }));
            let resolved_pose = pose.clone();
            let css_id = format!("home-day-{key}");
            let cell = div()
                .id(SharedString::from(format!("home-day-{key}")))
                .role(Role::Label)
                .aria_label(format!("{key} · {hint}"))
                .tooltip(move |_, cx| cx.new(|_| DayHint(tooltip.clone())).into())
                .relative()
                .w_full()
                .aspect_square()
                .rounded(px(10.))
                .bg(bg)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(11.5 * body))
                .line_height(px(18.975 * body))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg)
                .when(future, |d| d.opacity(0.34))
                .child(
                    TrackedText::new(format!("home-day-{key}-text"), date.day().to_string())
                        .css_tracking()
                        .fractional_line_height(),
                )
                .child(marker(format!("home-day-{key}")))
                .child(css::outline(if today_cell {
                    Some((2., 1., 10., accent))
                } else {
                    None
                }))
                .on_hover(move |over, w, cx| {
                    day_hover.update(cx, |s, _| s.over = *over);
                    w.refresh();
                });
            let cell = twilight_ui::native_style_scope::scope(cell, node)
                .resolve_style(move |d, style, w, cx| {
                    css::record(&css_id, style, w, cx);
                    if let Some(style) = style {
                        if let Some(p) = style
                            .authored_property("transform")
                            .and_then(|v| css::transform(v, style.font_px, w))
                        {
                            resolved_pose.set(p);
                        }
                    }
                    css::extra(d, style, w)
                })
                .into_any_element();
            grid = grid.child(css::Painted { child: cell, pose });
        }
        cal = cal
            .child(css::grid(
                weekday_grid,
                "cal-weekdays",
                card_width,
                6.,
                w,
                cx,
            ))
            .child(css::grid(grid, "cal-grid", card_width, 6., w, cx))
            .child(css::surface(
                div()
                    .mt_auto()
                    .pt(px(16.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        small(
                            &if active == 0 {
                                l(
                                    locale,
                                    "本月还没有听歌记录",
                                    "No listening records this month",
                                )
                                .into()
                            } else {
                                match locale {
                                    UiLocale::ZhCn => {
                                        format!(
                                            "{active} 天在听 · 共 {}",
                                            duration(seconds, locale)
                                        )
                                    }
                                    UiLocale::EnUs => format!(
                                        "{active} active {} · {}",
                                        if active == 1 { "day" } else { "days" },
                                        duration(seconds, locale)
                                    ),
                                }
                            },
                            "span",
                            &["cal-summary"],
                        )
                        .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(css::surface(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(small(l(locale, "少", "Less"), "span", &[]))
                            .children([0., 0.16, 0.32, 0.52, 1.].into_iter().enumerate().map(
                                |(level, a)| {
                                    css::surface(
                                        div().size(px(10.)).rounded(px(3.)).bg(if a == 0. {
                                            ink.opacity(0.04)
                                        } else {
                                            accent.opacity(a)
                                        }),
                                        "i",
                                        &[&format!("lv-{level}")],
                                    )
                                },
                            ))
                            .child(small(l(locale, "多", "More"), "span", &[])),
                        "span",
                        &["cal-legend"],
                    )),
                "div",
                &["cal-foot"],
            ));
        let footprint = css::surface(
            div()
                .relative()
                .flex()
                .flex_col()
                .text_color(ink)
                .child(header(
                    l(locale, "聆听足迹", "Listening Footprint"),
                    l(locale, "最近播放", "Recently Played"),
                    "home-footprint-recent",
                    "recent",
                    w,
                    cx,
                ))
                .child(css::surface(
                    if stacked {
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .gap(px(22.))
                            .child(marker("home-footprint-grid"))
                            .child(chart)
                            .child(cal)
                    } else {
                        let available = (card_width - 22.).max(1.);
                        div()
                            .relative()
                            .child(marker("home-footprint-grid"))
                            .flex()
                            .gap(px(22.))
                            .child(chart.w(px(available * 1.55 / 2.55)))
                            .child(cal.flex_1().min_w_0())
                    },
                    "div",
                    &["footprint-grid"],
                )),
            "section",
            &["content-block"],
        );
        let mut lower = div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(18.))
            .text_color(ink)
            .child(footprint);
        let section_margin = if ActiveThemeState::for_window(w, cx)
            .unwrap_or_else(|| ActiveThemeState::global(cx))
            .runtime
            .modes
            .library
            .as_ref()
            .and_then(|m| m.density)
            == Some(twilight_theme::modes::ThemeLibraryDensity::Compact)
        {
            16.
        } else {
            14.
        };
        if !data.albums.is_empty() {
            let gallery = gallery::render(self, card_width, width, w, cx);
            lower = lower.child(css::surface(
                div()
                    .mt(px(section_margin))
                    .flex()
                    .flex_col()
                    .child(header(
                        l(locale, "专辑精选", "Featured Albums"),
                        l(locale, "全部专辑", "All Albums"),
                        "home-gallery-all",
                        "albums",
                        w,
                        cx,
                    ))
                    .child(gallery),
                "section",
                &["content-block"],
            ));
        }
        lower
            .when_some(self.home_signal.clone(), |d, signal| {
                d.child(div().mt(px(section_margin)).child(signal))
            })
            .into_any_element()
    }
}
