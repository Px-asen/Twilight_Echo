//! The search prompt, editor and filters share a single, reversible layout transition.
use super::*;
use crate::echo::*;
use twilight_ui::css_motion::translated_target;

const DESK_WIDTH: f32 = 704.;

pub(super) fn enabled(window: &Window, cx: &App) -> bool {
    !twilight_ui::classic_frontend(cx)
        && ActiveThemeState::for_window(window, cx).is_some_and(|theme| {
            theme.workshop_runtime.is_none()
                && matches!(
                    theme.selection,
                    twilight_theme::ThemeSelection::Builtin {
                        id: twilight_theme::BuiltInThemePresetId::TwilightEchoDefault
                    }
                )
        })
}

fn accent(kind: StreamingSearchKind, p: Paper) -> Hsla {
    match kind {
        StreamingSearchKind::Songs => p.selected,
        StreamingSearchKind::Albums => hex(if p.dark { 0xc9aaff } else { 0x7041ad }),
        StreamingSearchKind::Playlists => hex(if p.dark { 0xffa37e } else { 0xbc442a }),
        StreamingSearchKind::Artists => hex(if p.dark { 0x79d8c1 } else { 0x077565 }),
    }
}

fn prompt(kind: StreamingSearchKind, locale: UiLocale) -> (&'static str, &'static str) {
    match kind {
        StreamingSearchKind::Songs => (
            l(locale, "哪首歌？", "a song"),
            l(locale, "输入歌名、歌手或专辑", "Song, artist or album"),
        ),
        StreamingSearchKind::Albums => (
            l(locale, "哪张专辑？", "an album"),
            l(locale, "输入专辑名或歌手名", "Album or artist"),
        ),
        StreamingSearchKind::Playlists => (
            l(locale, "哪个歌单？", "a playlist"),
            l(locale, "输入歌单名", "Playlist name"),
        ),
        StreamingSearchKind::Artists => (
            l(locale, "谁的歌？", "an artist"),
            l(locale, "输入歌手名", "Artist name"),
        ),
    }
}

// Keep all three cues in sync, including when another tab is picked mid-transition.
struct KindMotion {
    weights: [f32; 4],
    tint: Hsla,
    index: f32,
}

impl KindMotion {
    fn sample(active: StreamingSearchKind, p: Paper, mo: &Mo, w: &mut Window, cx: &mut App) -> Self {
        let mut total = 0.;
        let mut index = 0.;
        let mut tint = p.selected;
        let kinds = StreamingSearchKind::all();
        let weights = std::array::from_fn(|i| {
            let kind = kinds[i];
            let target = if active == kind { 1. } else { 0. };
            let weight = glide(format!("search-echo-kind-{kind:?}"), target, 0.27, mo, w, cx);
            if weight > 0. {
                total += weight;
                index += i as f32 * weight;
                tint = mix(tint, accent(kind, p), weight / total);
            }
            weight
        });
        Self {
            weights,
            tint,
            index: index / total,
        }
    }
}

pub(super) fn header(
    input: BohrInput,
    search: gpui::FocusHandle,
    model: &StreamingPageModel,
    bus: &StreamingActions,
    p: Paper,
    width: f32,
    picker: Option<AnyElement>,
    w: &mut Window,
    cx: &mut App,
) -> (Div, Option<Div>) {
    let locale = ActiveLocaleState::current(cx);
    let mo = Mo::entrance(
        "search-layout",
        crate::control_transition::animation_enabled(w, cx),
        w,
        cx,
    );
    let detail = model.search_status.detail.is_some();
    let empty = model.search_query.trim().is_empty();
    let spread = glide(
        "search-spread",
        if empty && !detail { 1. } else { 0. },
        0.31,
        &mo,
        w,
        cx,
    );
    let focus = glide(
        "search-echo-focus",
        if search.is_focused(w) { 1. } else { 0. },
        0.2,
        &mo,
        w,
        cx,
    );
    let (over, hover_amount) = hover("search-echo-button-hover", &mo, w, cx);
    let kind = model.search_kind;
    let transition = KindMotion::sample(kind, p, &mo, w, cx);
    let tint = transition.tint;
    let (subject, hint) = prompt(kind, locale);
    let narrow = width < 600.;
    let small = narrow || mo.vh < 620.;
    let title_size = if small { 32. } else { 44. };
    let title_gap = if small { 62. } else { 82. };
    // Balance the empty view between the title bar and the persistent player, not the screen edges.
    let field_top = (mo.vh * 0.42 - 100.).max(title_gap + 6.) * spread;
    let inset = ((width - DESK_WIDTH) * 0.5).max(0.) * spread;
    let compact = if narrow || detail { width } else { width - 150. }.min(640.);
    let field_width = compact + (width.min(DESK_WIDTH) - compact) * spread;
    let height = 48. + (if small { 10. } else { 18. }) * spread;
    let button_size = height - 12.;
    let input = input
        .w_full()
        .h(px(height - 2.))
        .pl(px(20. + spread * 6.))
        .pr(px(8.))
        .font_size(15. + 3. * spread)
        .placeholder(hint)
        .border_0()
        .bg(Hsla::transparent_black())
        .shadow(vec![]);
    let query = model.search_query.clone();
    let submit = bus.clone();
    let button_focus = make_focus_handle("search-echo-submit", w, cx)
        .tab_index(0)
        .tab_stop(true);
    let button = audited("search-echo-submit".into())
        .role(gpui::Role::Button)
        .aria_label(l(locale, "搜索", "Search"))
        .track_focus(&button_focus)
        .tab_stop(true)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .size(px(button_size))
        .rounded_full()
        .cursor_pointer()
        .bg(mix(tint, p.ink, 0.15 * hover_amount))
        .focus_visible(|s| s.border_2().border_color(p.ink))
        .active(|s| s.bg(mix(tint, p.ink, 0.32)))
        .on_hover(track_hover(&over))
        .on_click(move |_, w, cx| {
            w.focus(&search, cx);
            if !empty {
                submit.emit(&StreamingAction::SubmitSearch(query.clone()));
            }
            cx.stop_propagation();
        })
        .child(prime_icon(
            "search",
            px(16. + 5. * spread + 2. * hover_amount),
            if p.dark { p.page } else { gpui::white() },
        ));
    let field = div()
        .flex()
        .items_center()
        .w(px(field_width))
        .h(px(height))
        .mr(px(inset))
        .pr(px(5.))
        .min_w_0()
        .rounded_full()
        .border_1()
        .border_color(mix(p.line, tint, focus * 0.88))
        .bg(p.raised)
        .shadow(vec![BoxShadow {
            color: tint.opacity(focus * 0.11),
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(4. * focus),
            inset: false,
        }])
        .child(
            div()
                .flex_1()
                .min_w_0()
                .on_children_prepainted(record_input)
                .child(input),
        )
        .child(button);

    let mut head = div()
        .relative()
        .w_full()
        .flex_shrink_0()
        .flex()
        .justify_end()
        .pt(px(field_top));
    if spread > 0.6 {
        let rise = mo.beat(Some(mo.enter)).out(0., 0.48);
        let lead = l(locale, if width < 410. { "想听" } else { "今天想听" }, "Find");
        let line = title_size + 12.;
        let mut words = div()
            .relative()
            .flex_1()
            .h(px(line))
            .overflow_hidden()
            .when(locale.is_en(), |d| d.ml(px(10.)));
        for (choice, weight) in StreamingSearchKind::all().into_iter().zip(transition.weights) {
            if weight > 0. {
                let offset = (1. - weight) * line * if choice == kind { 1. } else { -1. };
                words = words.child(translated_target(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .text_color(accent(choice, p))
                        .child(prompt(choice, locale).0),
                    point(px(0.), px(offset)),
                    weight.sqrt(),
                ));
            }
        }
        head = head.child(
            div()
                .absolute()
                .left(px(inset + 14.))
                .right_0()
                .top(px(field_top - title_gap + 12. * (1. - rise)))
                .id("search-echo-title")
                .role(gpui::Role::Heading)
                .aria_label(format!("{lead}{}{subject}", if locale.is_en() { " " } else { "" }))
                .flex()
                .items_center()
                .whitespace_nowrap()
                .text_size(px(title_size))
                .line_height(px(line))
                .font_weight(FontWeight::EXTRA_BOLD)
                .text_color(p.ink)
                .opacity(rise * (spread - 0.6) / 0.4)
                .child(lead)
                .child(words),
        );
    } else if !narrow && !detail && spread < 0.35 {
        head = head.child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .text_size(px(34.))
                .line_height(px(48.))
                .font_weight(FontWeight::EXTRA_BOLD)
                .text_color(p.ink)
                .opacity(1. - spread / 0.35)
                .child(l(locale, "搜索", "Search")),
        );
    }
    let filters = picker.map(|picker| tabs(model, bus, p, width - inset * 2., picker, &transition, &mo, w, cx));
    mo.schedule(w);
    (head.child(field), filters)
}

fn record_input(b: Vec<gpui::Bounds<Pixels>>, _: &mut Window, cx: &mut App) {
    twilight_ui::audit::record("native-search-input".into(), b, cx);
}

fn tabs(
    model: &StreamingPageModel,
    bus: &StreamingActions,
    p: Paper,
    width: f32,
    picker: AnyElement,
    transition: &KindMotion,
    mo: &Mo,
    w: &mut Window,
    cx: &mut App,
) -> Div {
    let locale = ActiveLocaleState::current(cx);
    let step = if locale.is_en() {
        88.
    } else if width < 484. {
        68.
    } else {
        86.
    };
    let mut tabs = div().flex().items_center().relative().h(px(38.));
    for (i, kind) in StreamingSearchKind::all().into_iter().enumerate() {
        let active = model.search_kind == kind;
        let available = &model.search_status.available_kinds;
        let enabled = available.is_empty() || available.contains(&kind);
        let label = if kind == StreamingSearchKind::Songs {
            l(locale, "单曲", "Songs")
        } else {
            kind.label_for(locale)
        };
        let (state, hv) = hover(format!("search-echo-tab-{kind:?}"), mo, w, cx);
        let color = accent(kind, p);
        tabs = tabs.child(
            control(
                format!("native-search-kind-{kind:?}"),
                enabled,
                StreamingAction::SetSearchKind(kind),
                bus,
                w,
                cx,
            )
            .role(gpui::Role::Button)
            .aria_selected(active)
            .aria_label(label)
            .h(px(36.))
            .w(px(step))
            .gap(px(7.))
            .text_size(px(15.))
            .font_weight(if active {
                FontWeight::EXTRA_BOLD
            } else {
                FontWeight::MEDIUM
            })
            .text_color(mix(mix(p.soft, p.ink, hv), color, transition.weights[i]))
            .on_hover(track_hover(&state))
            .child(translated_target(glyph(i, color, 11.), point(px(0.), px(-2. * hv)), 1.))
            .child(label),
        );
    }
    let mark = div()
        .absolute()
        .left(px((step - 24.) * 0.5))
        .bottom_0()
        .w(px(24.))
        .h(px(3.))
        .rounded_full()
        .bg(transition.tint);
    tabs = tabs.child(translated_target(mark, point(px(step * transition.index), px(0.)), 1.));
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .flex_shrink_0()
        .w_full()
        .max_w(px(width))
        .mx_auto()
        .gap(px(8.))
        .mt(px(16.))
        .mb(px(14.))
        .child(tabs)
        .child(picker)
}
