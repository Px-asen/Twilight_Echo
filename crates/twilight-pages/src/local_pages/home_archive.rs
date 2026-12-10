//! Aurora's ArchiveHome: container-sized record shelf, not five fixed-width tiles.
use super::archive_css as css;
use super::*;
use css::ArchiveElement as _;
use gpui::{App, AppContext as _, Div, Hsla, Role, Stateful};
use twilight_ui::native_style_scope::NativeStyleScope;
const DISPLAY: &str = "Twilight Archive Serif";

struct Grid {
    columns: usize,
    gap: f32,
    side: f32,
    inset: f32,
}
fn grid(content: f32, host: f32) -> Grid {
    let inset = if host <= 480. {
        16.
    } else if host <= 760. {
        22.
    } else {
        28.
    };
    let width = (content - 2. * inset).max(1.);
    let columns = if width >= 900. {
        5
    } else if width >= 680. {
        4
    } else if width >= 460. {
        3
    } else {
        2
    };
    let gap = if host <= 760. { 15. } else { 20. };
    Grid {
        columns,
        gap,
        side: ((width - gap * (columns as f32 - 1.)) / columns as f32).max(1.),
        inset,
    }
}
fn mark(id: impl Into<String>, d: Div) -> Div {
    let id = id.into();
    d.on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(id.clone(), b, cx))
}
fn control(id: impl Into<String>, label: impl Into<String>, _ring: Hsla, d: Div) -> Stateful<Div> {
    let id = id.into();
    d.id(id)
        .role(Role::Button)
        .aria_label(label.into())
        .focusable()
        .tab_stop(true)
}
fn button(
    id: impl Into<String>,
    label: impl Into<String>,
    ring: Hsla,
    d: Div,
    actions: &LocalPagesActions,
    intent: LocalPagesAction,
    window: &mut Window,
    cx: &mut Context<LocalPagesView>,
) -> AnyElement {
    let id = id.into();
    let classes = if id == "arc-roam-btn" {
        vec!["archive-shuffle"]
    } else if id.starts_with("arc-record-") {
        vec!["archive-record"]
    } else if id == "arc-resume-art" {
        vec!["archive-resume-art"]
    } else if id == "arc-resume-btn" {
        vec!["archive-resume-play"]
    } else if id.starts_with("arc-album-") {
        vec!["archive-album"]
    } else {
        Vec::new()
    };
    let actions = actions.clone();
    css::interactive(
        control(id, label, ring, d)
            .cursor_pointer()
            .on_click(move |_, _, _| actions.dispatch(&intent)),
        css::semantic("button", &classes),
        None,
        window,
        cx,
    )
    .into_any_element()
}
fn pict(name: &str, size: f32, col: Hsla) -> AnyElement {
    pict_class(name, size, col, &[])
}
fn pict_class(name: &str, size: f32, col: Hsla, extra: &[&str]) -> AnyElement {
    // Codepoints in the original bundled Phosphor Regular face; not emoji or OS symbols.
    let glyph = match name {
        "asterisk" => '\u{e0aa}',
        "shuffle" => '\u{e422}',
        "arrow-up-right" => '\u{e092}',
        "microphone-stage" => '\u{e75c}',
        "disc" => '\u{e564}',
        "music-notes" => '\u{e340}',
        "hourglass-medium" => '\u{e2b8}',
        "caret-left" => '\u{e138}',
        "caret-right" => '\u{e13a}',
        "vinyl-record" => '\u{ecac}',
        "arrow-right" => '\u{e06c}',
        "play" => '\u{e3d0}',
        "pause" => '\u{e39e}',
        "headphones" => '\u{e2a6}',
        "stack" => '\u{e466}',
        _ => unreachable!("invalid ArchiveHome icon: {name}"),
    };
    let icon = format!("ph-{name}");
    let mut classes = vec!["ph", icon.as_str()];
    classes.extend_from_slice(extra);
    css::surface(
        div()
            .size(px(size))
            .flex_shrink_0()
            .font_family("Phosphor")
            .font_weight(FontWeight::NORMAL)
            .text_size(px(size))
            .line_height(px(size))
            .text_color(col)
            .child(glyph.to_string()),
        "i",
        &classes,
    )
    .resolve_style(move |element, style, window, _| {
        let element = super::super::home_shelves_css::computed_extra(element, style, window);
        let size = style.map_or(size, |style| style.font_px);
        // The source i inherits the UI family; its ::before paints Phosphor.
        element.font_family("Phosphor").font_weight(FontWeight::NORMAL)
            .text_size(px(size)).line_height(px(size)).size(px(size))
    })
    .into_any_element()
}
fn artwork(
    id: String,
    title: &str,
    cover: Option<&str>,
    side: f32,
    viewport: f32,
    theme: &ActiveThemeState,
    dark: bool,
) -> NativeStyleScope<Div> {
    let ink = theme.tokens.color(if dark {
        "color.neutral.50"
    } else {
        "color.neutral.900"
    });
    let placeholder = css::artwork(
        div()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .text_color(ink)
            .child(
                css::artwork(
                    div()
                        .absolute()
                        .left(gpui::relative(0.22))
                        .top(gpui::relative(0.12))
                        .w(gpui::relative(1.3))
                        .aspect_square()
                        .rounded_full(),
                    "span",
                    &["archive-artwork-grooves"],
                    false,
                    format!("arc-artwork-grooves-{id}"),
                )
                .generated_paint(),
            )
            .child(
                css::artwork(
                    div()
                        .relative()
                        .text_center()
                        .font_family(DISPLAY)
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px((viewport * 0.05).clamp(32., 70.)))
                        .child(css::label(
                            format!("archive-letter-{title}"),
                            title.chars().next().unwrap_or('♪').to_string(),
                        )),
                    "span",
                    &["archive-artwork-letter"],
                    false,
                    format!("arc-artwork-letter-{id}"),
                )
                .generated_paint(),
            )
            .child(
                css::artwork(
                    div()
                        .absolute()
                        .bottom(gpui::relative(0.09))
                        .left(gpui::relative(0.09))
                        .right_0()
                        .text_size(px(8.))
                        // A word is never split across rows, even on an
                        // undersized square; the artwork clips the overflow.
                        .child(div().flex().flex_wrap().gap_x(px(3.8))
                            .children(["TWILIGHT", "RECORDS"].map(|word| {
                                div().flex_shrink_0().child(css::label(
                                    format!("archive-label-{id}-{word}"), word,
                                ))
                            }))),
                    "span",
                    &["archive-artwork-label"],
                    false,
                    format!("arc-artwork-label-{id}"),
                )
                .generated_paint(),
            ),
        "span",
        &["archive-artwork-placeholder"],
        false,
        format!("arc-artwork-placeholder-{id}"),
    )
    .generated_paint()
    .prepare(|mut element, _, window, cx| {
        if let Some(radius) = twilight_ui::native_style_scope::current(window, cx)
            .and_then(|parent| {
                parent
                    .current_style()
                    .properties
                    .get("border-top-left-radius")
                    .cloned()
            })
            .and_then(|value| super::super::home_shelves_css::pixels(&value, 14., window))
        {
            element = element.rounded(px(radius));
        }
        element
    });
    css::artwork(
        div()
            .relative()
            .flex_shrink_0()
            .w(px(side))
            .aspect_square()
            .overflow_hidden()
            .bg(theme.tokens.color("color.primary.300"))
            .child(placeholder)
            .when_some(
                cover.filter(|value| !value.is_empty()),
                |element, source| {
                    element.child(
                        css::node(
                            img(resolve_image_source(source))
                                .absolute()
                                .inset_0()
                                .size_full()
                                .object_fit(ObjectFit::Cover),
                            twilight_theme::native_style::Element::new("img", &[]),
                        )
                        .prepare(|image, _, window, cx| {
                            let radius = twilight_ui::native_style_scope::current(window, cx)
                                .and_then(|parent| {
                                    parent
                                        .current_style()
                                        .properties
                                        .get("border-top-left-radius")
                                        .cloned()
                                })
                                .and_then(|value| {
                                    super::super::home_shelves_css::pixels(&value, 14., window)
                                })
                                .unwrap_or(0.);
                            image.rounded(px(radius))
                        })
                        .resolve_style(|image, style, window, _| {
                            super::super::home_shelves_css::extra(image, style, window).object_fit(
                                match style.and_then(|style| {
                                    style.properties.get("object-fit").map(String::as_str)
                                }) {
                                    Some("contain") => ObjectFit::Contain,
                                    Some("fill") => ObjectFit::Fill,
                                    Some("none") => ObjectFit::None,
                                    Some("scale-down") => ObjectFit::ScaleDown,
                                    _ => ObjectFit::Cover,
                                },
                            )
                        }),
                    )
                },
            ),
        "span",
        &["archive-artwork"],
        true,
        format!("arc-artwork-{id}"),
    )
}

fn format_of(track: &LibraryTrackItem) -> String {
    let label = track
        .format_badge
        .split('/')
        .next()
        .unwrap_or_default()
        .trim();
    if label.is_empty() {
        "AUDIO".into()
    } else {
        label.to_uppercase()
    }
}
#[derive(IntoElement)]
struct MastheadTitle { accent: Hsla }

impl RenderOnce for MastheadTitle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use twilight_theme::native_style::Color;
        let dot = twilight_ui::native_style_scope::current(window, cx)
            .map(|context| context.compute(css::semantic("span", &["archive-title-dot"])));
        css::observe("archive-span-archive-title-dot", dot.as_ref(), window, cx);
        let accent = match dot.as_ref().and_then(|style| style.patch.color) {
            Some(Color::Rgba([r, g, b, a])) => twilight_ui::theme_cx::hsla_from_rgb_u8(r, g, b, f32::from(a) / 255.),
            Some(Color::Current) => window.text_style().color,
            None => self.accent,
        };
        let show_dot = !dot.as_ref().is_some_and(|style| {
            style.properties.get("display").is_some_and(|value| value == "none")
        });
        let title = if show_dot { "Hi, music lover." } else { "Hi, music lover" };
        css::label("archive-masthead-title", title)
            .with_kerning()
            .terminal_color('.', accent)
    }
}

fn display_title(size: f32, ink: Hsla, accent: Hsla) -> NativeStyleScope<Div> {
    div()
        .flex()
        .items_center()
        .mt(px(15.))
        .mb(px(12.))
        .font_family(DISPLAY)
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(size))
        .line_height(px(size * 1.12))
        .text_color(ink)
        .child(MastheadTitle { accent })
        .arc("h1", &[])
}
impl LocalPagesView {
    pub(super) fn render_archive_home(
        &self,
        h: &HomeRenderCtx<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = twilight_ui::ActiveLocaleState::current(cx);
        let m = h.m;
        let a = &self.actions;
        let host = (self.home_host_width.unwrap_or(h.viewport_width) - 10.).max(1.);
        let content = (host.min(1400.) - 2. * (host * 0.04).clamp(24., 64.)).max(1.);
        let shelf_measure =
            window.use_keyed_state("archive-rotation-content-width", cx, |_, _| None::<f32>);
        let mut grid = grid(content, host);
        if let Some(width) = *shelf_measure.read(cx) {
            grid.columns = if width >= 900. {
                5
            } else if width >= 680. {
                4
            } else if width >= 460. {
                3
            } else {
                2
            };
            grid.side =
                ((width - grid.gap * (grid.columns as f32 - 1.)) / grid.columns as f32).max(1.);
        }
        let compact = host <= 760.;
        let tiny = host <= 480.;
        let theme = ActiveThemeState::for_window(window, cx)
            .unwrap_or_else(|| ActiveThemeState::global(cx))
            .clone();
        let color = |k: &str| theme.tokens.color(k);
        let ink = h.home_ink;
        let muted = h.home_muted;
        let line = h.home_line;
        let accent = h.home_accent;
        let stage = if h.dark {
            h.home_neutral_50.blend(accent.opacity(0.52))
        } else {
            accent
        };
        let on_stage = if h.dark { ink } else { h.home_neutral_50 };
        let subtle = theme
            .tokens
            .color_opt("--te-subtle-bg")
            .unwrap_or(h.home_card);
        let flex = || div().flex().items_center();
        let text = |v: String, s: f32, weight: FontWeight, c: Hsla| {
            div()
                .text_size(px(s))
                .font_weight(weight)
                .text_color(c)
                .child(css::label(format!("archive-text-{v}"), v))
        };
        let title_size = (host * 0.054).clamp(38., 68.);
        let eyebrow = flex()
            .gap(px(9.))
            .text_size(px(if tiny { 8. } else { 9. }))
            .font_weight(FontWeight::MEDIUM)
            .text_color(muted)
            .child(
                div()
                    .size(px(5.))
                    .rounded_full()
                    .bg(accent)
                    .arc("span", &["archive-status-dot"]),
            )
            .child(css::label(
                "archive-eyebrow-copy",
                "YOUR PERSONAL MUSIC ROOM",
            ))
            .child(
                div()
                    .ml(px(9.))
                    .pl(px(18.))
                    .border_l_1()
                    .border_color(line)
                    .text_size(px(10.))
                    .text_color(muted)
                    .child(match locale {
                        twilight_ui::UiLocale::ZhCn => {
                            format!("{}月{}日{}", h.now.month(), h.now.day(), h.weekday)
                        }
                        twilight_ui::UiLocale::EnUs => {
                            format!("{}, {}", h.weekday, h.now.format("%b %d"))
                        }
                    })
                    .when(compact, |d| d.hidden())
                    .arc("span", &["archive-date"]),
            )
            .arc("p", &["archive-eyebrow"]);
        let intro = div()
            .flex()
            .flex_col()
            .child(eyebrow)
            .child(display_title(title_size, ink, accent))
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(px(20.4))
                    .text_color(muted)
                    .child(css::label("archive-greeting-copy", h.greeting))
                    .arc("p", &["archive-greeting"]),
            )
            .arc("div", &["archive-intro"]);
        let mut root = div()
            .on_key_down(|ev, w, cx| {
                let m = ev.keystroke.modifiers;
                if m.alt || m.control || m.platform || m.function {
                    return;
                }
                match ev.keystroke.key.as_str() {
                    "tab" => {
                        if m.shift {
                            w.focus_prev(cx)
                        } else {
                            w.focus_next(cx)
                        };
                        cx.stop_propagation()
                    }
                    "space" | "enter" if !m.shift => cx.stop_propagation(),
                    _ => (),
                }
            })
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .text_color(ink);
        let roam = flex()
            .gap(px(12.))
            .px(px(17.))
            .py(px(12.))
            .rounded_full()
            .border_1()
            .border_color(line)
            .child(pict("shuffle", 15., ink))
            .child(
                div()
                    .child(twilight_ui::l(locale, "随心漫游", "Shuffle Roam"))
                    .arc("span", &[]),
            )
            .child(pict("arrow-up-right", 13., ink));
        root = root.child(
            flex()
                .justify_between()
                .gap(px(24.))
                .mb(px(if compact { 26. } else { 34. }))
                .when(tiny, |d| d.flex_col().items_start())
                .child(mark("arc-masthead", div().child(intro)))
                .when(h.track_count > 0, |d| {
                    d.child(button(
                        "arc-roam-btn",
                        twilight_ui::l(locale, "随心漫游", "Shuffle Roam"),
                        accent,
                        roam.text_size(px(12.)),
                        a,
                        LocalPagesAction::ShuffleAllTracks,
                        window,
                        cx,
                    ))
                })
                .arc("header", &["archive-masthead"]),
        );
        let summary = [
            (
                "arc-stat-artists",
                "microphone-stage",
                h.artist_count.to_string(),
                twilight_ui::l(locale, "位艺术家", "Artists"),
                Some(SongListDisplayMode::ArtistGrid),
            ),
            (
                "arc-stat-albums",
                "disc",
                h.album_count.to_string(),
                twilight_ui::l(locale, "张专辑", "Albums"),
                Some(SongListDisplayMode::AlbumGrid),
            ),
            (
                "arc-stat-songs",
                "music-notes",
                h.track_count.to_string(),
                twilight_ui::l(locale, "首歌曲", "Tracks"),
                Some(SongListDisplayMode::Table),
            ),
            (
                "arc-stat-minutes",
                "hourglass-medium",
                h.total_minutes.to_string(),
                twilight_ui::l(locale, "分钟音乐", "Minutes"),
                None,
            ),
        ];
        let mut stats = div()
            .w_full()
            .grid()
            .grid_cols(if tiny { 2 } else { 4 })
            .gap(px(if compact { 9. } else { 14. }))
            .mb(px(if compact { 24. } else { 32. }));
        for (id, icon, value, label, mode) in summary {
            let stat = flex()
                .min_w_0()
                .px(px(if compact {
                    11.
                } else if host <= 1050. {
                    15.
                } else {
                    20.
                }))
                .py(px(if compact {
                    15.
                } else if host <= 1050. {
                    17.
                } else {
                    18.
                }))
                .gap(px(if compact {
                    9.
                } else if host <= 1050. {
                    12.
                } else {
                    16.
                }))
                .rounded(px(6.))
                .bg(subtle)
                .border_1()
                .border_color(line.opacity(0.45))
                .child(pict(
                    icon,
                    if compact { 24. } else { 30. },
                    color("color.neutral.700"),
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px((host * 0.023).clamp(20., 29.)))
                                .line_height(px((host * 0.023).clamp(20., 29.) * 1.1))
                                .font_weight(FontWeight::MEDIUM)
                                .child(css::label(format!("{id}-value"), value))
                                .arc_named("strong", &[], format!("{id}-value")),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .line_height(px(16.5))
                                .text_color(muted)
                                .child(css::label(format!("{id}-label"), label))
                                .arc_named("small", &[], format!("{id}-label")),
                        )
                        .arc("span", &[]),
                );
            if let Some(mode) = mode {
                let a = a.clone();
                stats = stats.child(css::interactive(
                    control(
                        id,
                        label,
                        accent,
                        stat.group("arc-stat-hover").child(
                            pict_class("arrow-up-right", 13., muted, &["archive-stat-arrow"]),
                        ),
                    )
                    .hover(move |d| d.bg(subtle.blend(ink.opacity(0.04))))
                    .cursor_pointer()
                    .on_click(move |_, _, _| {
                        let route = match mode {
                            SongListDisplayMode::AlbumGrid => "albums",
                            SongListDisplayMode::ArtistGrid => "artists",
                            _ => "allSongs",
                        };
                        a.dispatch(&LocalPagesAction::NavigatePage(route.into()));
                    }),
                    css::semantic("button", &[]),
                    None,
                    window,
                    cx,
                ));
            } else {
                stats = stats.child(
                    stat.when(!compact, |d| {
                        d.child(
                            gpui::svg()
                                .data(
                                    include_bytes!(
                                        "../../../../resources/font/native/ArchiveAllYours.svg"
                                    )
                                    .as_slice(),
                                )
                                .w(px(12.))
                                .h(px(55.2))
                                .flex_shrink_0()
                                .text_color(muted)
                                .arc("span", &["archive-stat-caption"]),
                        )
                    })
                    .arc("div", &["archive-stat-time"]),
                );
            }
        }
        root = root.child(mark(
            "arc-stats",
            div().child(css::grid(
                stats,
                css::semantic("section", &["archive-stats"]),
                if tiny { 2 } else { 4 },
                false,
            )),
        ));
        let recent = self.archive_tab.unwrap_or(!m.recent_tracks.is_empty());
        let list = if recent {
            &m.recent_tracks
        } else {
            &m.added_tracks
        };
        let list = &list[..list.len().min(30)];
        let pages = list.len().div_ceil(grid.columns).max(1);
        let page = self.archive_page.min(pages - 1);
        if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
            let key = format!("archive-navigation-{:?}", window.window_handle().window_id());
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(key,
                serde_json::json!({"recent":recent,"page":page,"pageCount":pages,"pageSize":grid.columns,
                    "visibleTracks":list.iter().skip(page*grid.columns).take(grid.columns).map(|track|track.id.clone()).collect::<Vec<_>>()}).to_string());
        }
        let tablist_label = twilight_ui::l(locale, "活动类型", "Activity type");
        let mut tabs = flex()
            .id("archive-activity-tabs")
            .role(Role::TabList)
            .aria_label(tablist_label)
            .gap(px(if compact { 17. } else { 22. }));
        let handles = [true, false].map(|t| {
            window
                .use_keyed_state(format!("archive-tab-focus-{t}"), cx, |_, cx| {
                    cx.focus_handle()
                })
                .read(cx)
                .clone()
                .tab_stop(recent == t)
        });
        for (i, (t, label, id)) in [
            (
                true,
                twilight_ui::l(locale, "最近收听", "Recently Played"),
                "arc-tab-recent",
            ),
            (
                false,
                twilight_ui::l(locale, "最近添加", "Recently Added"),
                "arc-tab-added",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let all = handles.clone();
            let mut semantic = css::semantic("button", &[])
                .attribute("aria-selected", if recent == t { "true" } else { "false" })
                .attribute("role", "tab")
                .attribute("aria-controls", "archive-activity-panel");
            semantic.id = if t {
                "archive-tab-recent"
            } else {
                "archive-tab-added"
            }
            .into();
            tabs = tabs.child(css::interactive(
                control(
                    id,
                    label,
                    on_stage,
                    div()
                        .relative()
                        .pt(px(8.))
                        .text_size(px(12.))
                        .line_height(px(21.6))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(on_stage.opacity(if recent == t { 1. } else { 0.72 }))
                        .when(recent == t, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .left(px(0.))
                                    .right(px(0.))
                                    .bottom(px(-18.))
                                    .h(px(2.))
                                    .bg(on_stage),
                            )
                        })
                        .child(label),
                )
                .role(Role::Tab)
                .track_focus(&handles[i])
                .tab_stop(recent == t)
                .aria_selected(recent == t)
                .cursor_pointer()
                .on_click(cx.listener(move |s, _, _, cx| {
                    if recent != t {
                        s.archive_page = 0;
                    }
                    s.archive_tab = Some(t);
                    cx.notify()
                }))
                .on_key_down(cx.listener(
                    move |s, e: &gpui::KeyDownEvent, w, cx| {
                        let selected = match e.keystroke.key.as_str() {
                            "home" => true,
                            "end" => false,
                            "left" | "right" => !t,
                            _ => return,
                        };
                        if recent != selected {
                            s.archive_page = 0;
                        }
                        s.archive_tab = Some(selected);
                        w.focus(&all[usize::from(!selected)], cx);
                        cx.stop_propagation();
                        cx.notify()
                    },
                )),
                semantic,
                Some(handles[i].clone()),
                window,
                cx,
            ));
        }
        let mut pager = flex().gap(px(7.)).ml_auto().child(
            div()
                .pr(px(13.))
                .text_size(px(11.))
                .font_weight(FontWeight::NORMAL)
                .font_features(gpui::FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])))
                .text_color(on_stage)
                .flex()
                .flex_shrink_0()
                .whitespace_nowrap()
                .when(compact, |d| d.hidden())
                .child(css::label("archive-page-current", format!("{:02}\u{a0}", page + 1)))
                .child(
                    div()
                        .opacity(0.55)
                        .child(css::label("archive-page-total", format!("/ {:02}", pages)))
                        .arc("span", &[]),
                )
                .arc("span", &["archive-page-count"])
                .resolve_style(|element, style, window, _| {
                    let mut element = super::super::home_shelves_css::computed_extra(element, style, window);
                    // The source span has inline text plus an inline span. Its
                    // authored display:block must keep both pieces on one line.
                    if style
                        .and_then(|style| style.authored_property("display"))
                        .is_some_and(|value| matches!(value, "block" | "inline" | "inline-block"))
                    {
                        element = element.flex();
                    }
                    element
                }),
        );
        for (prev, id, icon, label) in [
            (
                true,
                "arc-page-prev",
                "caret-left",
                twilight_ui::l(locale, "上一页唱片", "Previous records"),
            ),
            (
                false,
                "arc-page-next",
                "caret-right",
                twilight_ui::l(locale, "下一页唱片", "Next records"),
            ),
        ] {
            let enabled = if prev { page > 0 } else { page + 1 < pages };
            let b = control(
                id,
                label,
                on_stage,
                flex()
                    .justify_center()
                    .size(px(30.))
                    .rounded_full()
                    .border_1()
                    .border_color(on_stage.opacity(0.38))
                    .child(pict(icon, 15., on_stage)),
            )
            .aria_disabled(!enabled)
            .tab_stop(enabled)
            .when(!enabled, |d| d.opacity(0.35))
            .when(enabled, |d| {
                d.cursor_pointer().on_click(cx.listener(move |s, _, _, cx| {
                    s.archive_page = if prev { page - 1 } else { page + 1 };
                    cx.notify()
                }))
            });
            let mut semantic = css::semantic("button", &[]);
            semantic.state.disabled = !enabled;
            pager = pager.child(css::interactive(b, semantic, None, window, cx));
        }
        let head = flex()
            .items_end()
            .pb(px(17.))
            .border_b_1()
            .border_color(on_stage.opacity(0.22))
            .gap(px(if compact { 24. } else { 36. }))
            .when(tiny, |d| d.flex_wrap().gap(px(18.)))
            .child(
                div()
                    .child(
                        div()
                            .mb(px(6.))
                            .text_size(px(8.))
                            .opacity(0.7)
                            .child(css::label("archive-overline-copy", "IN ROTATION"))
                            .arc("span", &["archive-overline"]),
                    )
                    .child(
                        flex()
                            .gap(px(8.))
                            .text_size(px(if compact { 18. } else { 21. }))
                            .line_height(px(25.2))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(twilight_ui::l(locale, "最近活动", "Recent Activity"))
                            .child(
                                div()
                                    .font_family(DISPLAY)
                                    .opacity(0.5)
                                    .child("·")
                                    .arc("span", &["archive-heading-dot"]),
                            )
                            .arc("h2", &[]),
                    )
                    .arc("div", &["archive-section-name"]),
            )
            .child(
                tabs.when(tiny, |d| d.w_full())
                    .arc("div", &["archive-tabs"])
                    .css_attribute("role", "tablist")
                    .css_attribute("aria-label", tablist_label),
            )
            .child(pager.arc("div", &["archive-paging"]))
            .arc("div", &["archive-rotation-head"]);
        let rotation = div()
            .w_full()
            .overflow_hidden()
            .rounded(px(10.))
            .px(px(grid.inset))
            .pt(px(if tiny {
                18.
            } else if compact {
                22.
            } else {
                25.
            }))
            .bg(stage)
            .text_color(on_stage)
            .child(mark("arc-rotation-head", div().child(head)));
        let activity = if list.is_empty() {
            let history = recent && h.track_count > 0;
            flex()
                    .justify_center()
                    .min_h(px(190.))
                    .gap(px(20.))
                    .child(
                        flex()
                            .justify_center()
                            .size(px(if tiny { 90. } else { 130. }))
                            .rounded_full()
                            .border_1()
                            .border_color(on_stage.opacity(0.22))
                            .child(pict(
                                "disc",
                                if tiny { 65. } else { 90. },
                                on_stage.opacity(0.6),
                            ))
                            .arc("span", &["archive-empty-disc"]),
                    )
                    .child(
                        div()
                            .child(
                                text(
                                    if history {
                                        twilight_ui::l(
                                            locale,
                                            "暂无播放记录",
                                            "No playback history",
                                        )
                                    } else {
                                        twilight_ui::l(locale, "暂无本地音乐", "No local music")
                                    }
                                    .into(),
                                    16.,
                                    FontWeight::SEMIBOLD,
                                    on_stage,
                                )
                                .arc("h3", &[]),
                            )
                            .child(button(
                                "arc-empty-import",
                                if history {
                                    twilight_ui::l(locale, "开始聆听", "Start listening")
                                } else {
                                    twilight_ui::l(locale, "添加音乐文件夹", "Add music folder")
                                },
                                on_stage,
                                div()
                                    .mt(px(14.))
                                    .px(px(14.))
                                    .py(px(8.))
                                    .rounded_full()
                                    .bg(on_stage)
                                    .text_color(stage)
                                    .child(if history {
                                        twilight_ui::l(locale, "开始聆听", "Start listening")
                                    } else {
                                        twilight_ui::l(locale, "添加音乐文件夹", "Add music folder")
                                    }),
                                a,
                                if history {
                                    LocalPagesAction::ShuffleAllTracks
                                } else {
                                    LocalPagesAction::OpenImportSettings
                                },
                                window,
                                cx,
                            ))
                            .arc("div", &[]),
                    )
                    .arc("div", &["archive-shelf-empty"])
                    .into_any_element()
        } else {
            let mut cards = div()
                .w_full()
                .grid()
                .grid_cols(grid.columns as _)
                .gap(px(grid.gap));
            for tr in list.iter().skip(page * grid.columns).take(grid.columns) {
                let current = m.active_track_id.as_deref() == Some(tr.id.as_str());
                let jacket = div()
                    .relative()
                    .w_full()
                    .child(
                        artwork(
                            format!("record-{}", tr.id),
                            &tr.title,
                            tr.cover_url.as_deref(),
                            grid.side,
                            h.viewport_width,
                            &theme,
                            h.dark,
                        )
                        .w_full()
                        .rounded(px(3.)),
                    )
                    .rounded(px(3.))
                    .child(css::after(div().absolute().inset_0().rounded(px(3.))))
                    .child(
                        div()
                            .absolute()
                            .top(px(8.))
                            .left(px(8.))
                            .px(px(5.))
                            .py(px(3.))
                            .rounded(px(2.))
                            .bg(h.home_neutral_50)
                            .text_color(ink)
                            .text_size(px(8.))
                            .line_height(px(8.))
                            .opacity(0.)
                            .group_hover("arc-record-hover", |d| d.opacity(1.))
                            .child(css::label(
                                format!("archive-format-{}", tr.id),
                                format_of(tr),
                            ))
                            .arc_named(
                                "span",
                                &["archive-record-format"],
                                format!("arc-format-{}", tr.id),
                            ),
                    )
                    .child(
                        flex()
                            .justify_center()
                            .absolute()
                            .right(px(10.))
                            .bottom(px(10.))
                            .size(px(34.))
                            .rounded_full()
                            .bg(on_stage)
                            .opacity(if current { 1. } else { 0. })
                            .group_hover("arc-record-hover", |d| d.opacity(1.))
                            .child(pict(
                                if current && m.playback.is_playing {
                                    "pause"
                                } else {
                                    "play"
                                },
                                17.,
                                stage,
                            ))
                            .arc_named(
                                "span",
                                &if current {
                                    vec!["archive-record-play", "is-current"]
                                } else {
                                    vec!["archive-record-play"]
                                },
                                format!("arc-play-{}", tr.id),
                            ),
                    )
                    .arc_named(
                        "span",
                        &["archive-record-cover"],
                        format!("arc-cover-{}", tr.id),
                    );
                let card = div()
                    .group("arc-record-hover")
                    .relative()
                    .child(self.home_track_marker(&tr.id))
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(jacket)
                    .child(
                        div()
                            .mt(px(12.))
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(css::label(
                                format!("archive-title-{}", tr.id),
                                tr.title.clone(),
                            ))
                            .arc_named("strong", &[], format!("arc-title-{}", tr.id)),
                    )
                    .child(
                        div()
                            .mt(px(5.))
                            .text_size(px(10.))
                            .text_color(on_stage.opacity(0.72))
                            .truncate()
                            .child(css::label(
                                format!("archive-artist-{}", tr.id),
                                tr.artist.clone(),
                            ))
                            .arc_named("small", &[], format!("arc-artist-{}", tr.id)),
                    );
                cards = cards.child(button(
                    format!("arc-record-{}", tr.id),
                    format!("{} {} · {}",
                        if current && m.playback.is_playing { twilight_ui::l(locale, "暂停", "Pause") }
                        else { twilight_ui::l(locale, "播放", "Play") },
                        tr.title,
                        if tr.artist.is_empty() { twilight_ui::l(locale, "未知艺术家", "Unknown artist") }
                        else { tr.artist.as_str() },
                    ),
                    on_stage,
                    card,
                    a,
                    LocalPagesAction::TogglePlayPauseHero(tr.id.clone()),
                    window,
                    cx,
                ));
            }
            css::grid(cards, css::semantic("div", &["archive-records"]), grid.columns as u16, true)
                .into_any_element()
        };
        let activity_label = if recent {
            twilight_ui::l(locale, "最近收听", "Recently Played")
        } else {
            twilight_ui::l(locale, "最近添加", "Recently Added")
        };
        let activity_panel = css::activity_panel(activity, recent, activity_label, on_stage, window, cx);
        let browse = if recent { "recent" } else { "allSongs" };
        let footer = flex()
            .mt(px(20.))
            .py(px(13.))
            .border_t_1()
            .border_color(on_stage.opacity(0.22))
            .justify_between()
            .child(
                flex()
                    .gap(px(7.))
                    .child(pict("vinyl-record", 12., on_stage))
                    .child(css::label(
                        "archive-footer-category",
                        if recent {
                            twilight_ui::l(locale, "最近播放", "Recently Played")
                        } else {
                            twilight_ui::l(locale, "最近添加", "Recently Added")
                        },
                    ))
                    .arc("span", &[]),
            )
            .child(button(
                "arc-browse-all",
                twilight_ui::l(locale, "浏览全部", "Browse all"),
                on_stage,
                flex()
                    .gap(px(6.))
                    .text_size(px(11.))
                    .child(twilight_ui::l(locale, "浏览全部", "Browse all"))
                    .child(pict("arrow-right", 12., on_stage)),
                a,
                LocalPagesAction::NavigatePage(browse.into()),
                window,
                cx,
            ));
        root = root.child(
            rotation
                .child(activity_panel)
                .child(footer.arc("footer", &["archive-rotation-footer"]))
                .arc("section", &["archive-rotation"])
                .observe_layout(move |size, w, cx| {
                    if shelf_measure
                        .read(cx)
                        .is_none_or(|old| (old - size.width).abs() > 0.01)
                    {
                        shelf_measure.update(cx, |value, _| *value = Some(size.width));
                        w.request_layout_retry();
                    }
                }),
        );
        let section_head = |title: &str| {
            text(title.into(), 16., FontWeight::SEMIBOLD, ink)
                .arc("h2", &[])
                .css_baseline("line-height", "1.18")
        };
        let hero_playing = m.playback.is_playing
            && h.hero_track
                .is_some_and(|tr| m.active_track_id.as_deref() == Some(tr.id.as_str()));
        let split = if host <= 1050. { 1.15 } else { 1.13 };
        let gap = if host <= 1050. { 24. } else { 36. };
        let resume_width = (content - gap) * split / (1. + split);
        let mut resume = div()
            .min_w_0()
            .when(compact, |d| d.w_full())
            .when(!compact, |d| d.w(px(resume_width)).flex_shrink_0())
            .child(
                flex()
                    .justify_between()
                    .mb(px(17.))
                    .child(section_head(if hero_playing {
                        twilight_ui::l(locale, "此刻，正在聆听", "Listening Right Now")
                    } else {
                        twilight_ui::l(locale, "继续聆听", "Continue Listening")
                    }))
                    .child(
                        text("YOUR MOMENT".into(), 8., FontWeight::NORMAL, muted).arc("span", &[]),
                    )
                    .arc("div", &["archive-section-head"]),
            );
        if let Some(tr) = h.hero_track {
            let side = if tiny {
                95.
            } else if compact {
                140.
            } else if host <= 1050. {
                115.
            } else {
                143.
            };
            let play = LocalPagesAction::TogglePlayPauseHero(tr.id.clone());
            let status = if hero_playing {
                "NOW PLAYING"
            } else {
                "PRESS PLAY, SLOW DOWN"
            };
            let play_label = if hero_playing {
                twilight_ui::l(locale, "暂停播放", "Pause")
            } else {
                twilight_ui::l(locale, "播放音乐", "Play")
            };
            let hz = tr
                .sample_rate_hz
                .map(|r| format!(" · {} kHz", r as f64 / 1000.))
                .unwrap_or_default();
            resume = resume.child(
                flex()
                    .gap(px(if host <= 1050. { 20. } else { 34. }))
                    .p(px(if host <= 1050. { 20. } else { 22. }))
                    .min_h(px(181.))
                    .border_1()
                    .border_color(line)
                    .rounded(px(7.))
                    .bg(subtle.opacity(0.45))
                    .child(button(
                        "arc-resume-art",
                        format!("{play_label} {}", tr.title),
                        accent,
                        div()
                            .relative()
                            .mr(px(15.))
                            .child(
                                div()
                                    .absolute()
                                    .left(px(side * 0.2516))
                                    .top(px(side * 0.04))
                                    .size(px(side * 0.92))
                                    .rounded_full()
                                    .child(css::after(div().absolute().rounded_full()))
                                    .arc("span", &["archive-vinyl"])
                                    .generated_paint()
                                    .resolve_style(move |mut element, style, window, _| {
                                        element = super::super::home_shelves_css::extra(
                                            element, style, window,
                                        );
                                        if style.is_none_or(|style| {
                                            style.authored_property("transform").is_none()
                                        }) {
                                            element.style().inset.left =
                                                Some(px(side * 0.2516).into());
                                            element.style().inset.right = Some(gpui::Length::Auto);
                                            element = element.size(px(side * 0.92));
                                        }
                                        element
                                    }),
                            )
                            .child(artwork(
                                format!("resume-{}", tr.id),
                                &tr.title,
                                tr.cover_url.as_deref(),
                                side,
                                h.viewport_width,
                                &theme,
                                h.dark,
                            )),
                        a,
                        play.clone(),
                        window,
                        cx,
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(
                                text(status.into(), 8., FontWeight::MEDIUM, accent)
                                    .line_height(px(12.8))
                                    .child(
                                        div()
                                            .when(hero_playing, |d| {
                                                d.size(px(5.)).rounded_full().bg(accent)
                                            })
                                            .arc(
                                                "span",
                                                &if hero_playing {
                                                    vec!["archive-status-dot"]
                                                } else {
                                                    vec![]
                                                },
                                            ),
                                    )
                                    .arc("span", &["archive-resume-status"]),
                            )
                            .child(
                                div()
                                .text_size(px(if host <= 1050. { 20. } else { 22. }))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink)
                                .font_family(DISPLAY)
                                .mt(px(10.))
                                .line_height(px(26.))
                                .child(css::label("archive-resume-title", tr.title.clone()).wrap_before_ellipsis())
                                .arc_named(
                                    "h3",
                                    &[],
                                    "arc-resume-title",
                                ),
                            )
                            .child(
                                text(tr.artist.clone(), 11., FontWeight::NORMAL, muted)
                                    .mt(px(6.))
                                    .line_height(px(18.15))
                                    .arc("p", &[]),
                            )
                            .child(
                                text(
                                    format!("{}{}", format_of(tr), hz),
                                    8.,
                                    FontWeight::NORMAL,
                                    muted,
                                )
                                .mt(px(7.))
                                .arc("span", &["archive-resume-meta"]),
                            )
                            .child(
                                flex().child(button(
                                    "arc-resume-btn",
                                    play_label,
                                    accent,
                                    flex()
                                        .rounded_full()
                                        .px(px(13.))
                                        .py(px(9.))
                                        .bg(accent)
                                        .text_color(h.home_neutral_50)
                                        .text_size(px(10.))
                                        .gap(px(9.))
                                        .mt(px(15.))
                                        .child(pict(
                                            if hero_playing { "pause" } else { "play" },
                                            14.,
                                            h.home_neutral_50,
                                        ))
                                        .child(play_label),
                                    a,
                                    play,
                                    window,
                                    cx,
                                )),
                            )
                            .arc("div", &["archive-resume-copy"]),
                    )
                    .arc("div", &["archive-resume"]),
            );
        } else {
            resume = resume.child(
                flex()
                    .justify_center()
                    .min_h(px(160.))
                    .gap(px(16.))
                    .child(pict("headphones", 30., muted))
                    .child(
                        div()
                            .child(css::label(
                                "archive-resume-empty-text",
                                "MAKE ROOM FOR MUSIC.",
                            ))
                            .arc("span", &[]),
                    )
                    .arc("div", &["archive-resume-empty"]),
            );
        }
        let mut albums = div().flex_1().min_w_0().child(
            flex()
                .justify_between()
                .mb(px(17.))
                .child(section_head(twilight_ui::l(
                    locale,
                    "你的专辑架",
                    "Your Album Shelf",
                )))
                .child(button(
                    "arc-all-albums",
                    twilight_ui::l(locale, "全部专辑", "All Albums"),
                    accent,
                    flex()
                        .gap(px(6.))
                        .text_size(px(10.))
                        .line_height(px(14.))
                        .child(twilight_ui::l(locale, "全部专辑", "All Albums"))
                        .child(pict("arrow-up-right", 12., ink)),
                    a,
                    LocalPagesAction::NavigatePage("albums".into()),
                    window,
                    cx,
                ))
                .arc("div", &["archive-section-head"]),
        );
        if m.albums.is_empty() {
            albums =
                albums.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .min_h(px(181.))
                        .gap(px(12.))
                        .child(pict("stack", 30., accent))
                        .child(button(
                            "arc-albums-empty",
                            twilight_ui::l(locale, "整理我的音乐库", "Organize my library"),
                            accent,
                            flex().gap(px(8.)).child(pict("stack", 23., muted)).child(
                                twilight_ui::l(locale, "整理我的音乐库", "Organize my library"),
                            ),
                            a,
                            LocalPagesAction::OpenImportSettings,
                            window,
                            cx,
                        ))
                        .arc("div", &["archive-albums-empty"]),
                );
        } else {
            let mut shelf = div()
                .grid()
                .grid_cols(if host > 1050. || compact && !tiny {
                    2
                } else {
                    1
                })
                .gap_x(px(if host <= 1050. && !compact { 0. } else { 18. }))
                .gap_y(px(if host <= 1050. && !compact { 0. } else { 14. }));
            for al in m.albums.iter().take(4) {
                let card = flex()
                    .gap(px(11.))
                    .py(px(if host <= 1050. { 6. } else { 9. }))
                    .border_b_1()
                    .border_color(line)
                    .child(artwork(
                        format!("album-{}", al.id),
                        &al.title,
                        al.cover_url.as_deref(),
                        if host <= 1050. { 37. } else { 58. },
                        h.viewport_width,
                        &theme,
                        h.dark,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .overflow_hidden()
                                    .text_size(px(11.))
                                    .line_height(px(16.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(
                                        css::label(format!("archive-album-title-{}", al.id), al.title.clone())
                                            .wrap_before_ellipsis(),
                                    )
                                    .arc_named("strong", &[], format!("arc-title-album-{}", al.id)),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(9.))
                                    .line_height(px(14.85))
                                    .mt(px(if host <= 1050. { 2. } else { 5. }))
                                    .text_color(muted)
                                    .child(match locale {
                                        twilight_ui::UiLocale::ZhCn => {
                                            format!("{} · {} 首", al.artist, al.track_count)
                                        }
                                        twilight_ui::UiLocale::EnUs => format!(
                                            "{} · {} {}",
                                            al.artist,
                                            al.track_count,
                                            if al.track_count == 1 {
                                                "track"
                                            } else {
                                                "tracks"
                                            }
                                        ),
                                    })
                                    .arc_named("small", &[], format!("arc-sub-album-{}", al.id)),
                            )
                            .arc("span", &["archive-album-copy"]),
                    )
                    .child(pict("arrow-up-right", 12., muted));
                shelf = shelf.child(button(
                    format!("arc-album-{}", al.id),
                    match locale {
                        twilight_ui::UiLocale::ZhCn => format!("打开专辑 {}", al.title),
                        twilight_ui::UiLocale::EnUs => format!("Open album {}", al.title),
                    },
                    accent,
                    card,
                    a,
                    LocalPagesAction::OpenAlbum(al.id.clone()),
                    window,
                    cx,
                ));
            }
            albums = albums.child(css::grid(
                shelf,
                css::semantic("div", &["archive-albums"]),
                if host > 1050. || compact && !tiny {
                    2
                } else {
                    1
                },
                false,
            ));
        }
        root.child(
            div()
                .mt(px(34.))
                .w_full()
                .flex()
                .when(compact, |d| d.flex_col())
                .gap(px(if host <= 1050. { 24. } else { 36. }))
                .child(resume.arc("section", &["archive-resume-section"]))
                .child(albums.arc("section", &["archive-album-section"]))
                .arc("div", &["archive-discover"]),
        )
        .child(
            flex()
                .mt(px(34.))
                .pt(px(18.))
                .border_t_1()
                .border_color(line)
                .gap(px(20.))
                .text_color(muted)
                .text_size(px(8.))
                .child(
                    flex()
                        .child(css::label("archive-colophon-brand", "TWILIGHT ECHO"))
                        .child(div().mx(px(7.)).opacity(0.5).child("/").arc("span", &[]))
                        .child(css::label(
                            "archive-colophon-name",
                            twilight_ui::l(locale, "暮光档案", "ARCHIVE"),
                        ))
                        .arc("span", &[]),
                )
                .child(
                    div()
                        .ml_auto()
                        .when(tiny, |d| d.hidden())
                        .child(css::label(
                            "archive-colophon-motto",
                            "A LITTLE CLOSER TO MUSIC.",
                        ))
                        .arc("span", &[]),
                )
                .child(pict("asterisk", 17., accent))
                .arc("footer", &["archive-colophon"]),
        )
        .into_any_element()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[core::prelude::v1::test]
    fn archive_uses_available_shelf_after_padding() {
        for (width, count) in [
            (956., 5),
            (955., 4),
            (736., 4),
            (735., 3),
            (516., 3),
            (515., 2),
        ] {
            assert_eq!(grid(width, 1038.).columns, count);
        }
    }
}
