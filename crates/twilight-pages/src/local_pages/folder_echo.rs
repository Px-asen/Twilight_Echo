//! Folder artwork and the hover preview shared by the grid and its header.
use super::{LocalPagesAction, LocalPagesView, catalog_table, collection_grid::css, echo_kit::*};
use gpui::{prelude::*, *};
use std::f32::consts::{PI, TAU};
use std::time::Instant;
use twilight_ui::{
    ActiveLocaleState, ActiveThemeState, BohrInput, UiLocale, icons::prime_icon, l, resolve_image_source,
};

#[derive(Clone, Copy)]
struct Stock {
    page: Hsla,
    text: Hsla,
    muted: Hsla,
    subtle: Hsla,
    paper: Hsla,
    ink: Hsla,
    second: Hsla,
    punch: Hsla,
    dark: bool,
}

impl Stock {
    fn tinted(mut self, url: Option<&str>, mo: &Mo, w: &mut Window, cx: &mut App) -> Self {
        let from = to_lab(self.ink);
        let base = hue_set(&[], from);
        let hues = url
            .and_then(|url| cover_info(url, w, cx).ok())
            .map(|info| hue_set(&info.hues, from))
            .unwrap_or(base);
        let state = w.use_keyed_state("shelf-paper-fade", cx, |_, _| ToneFade {
            key: None,
            from: hues,
            to: hues,
            at: Instant::now(),
        });
        let current = state.update(cx, |s, _| {
            let sample = |s: &ToneFade| blend_hues(s.from, s.to, quart(s.at.elapsed().as_secs_f32() / 0.42));
            if s.to != hues {
                s.from = sample(s);
                s.to = hues;
                s.at = Instant::now();
            }
            if !mo.on {
                return s.to;
            }
            if s.from != s.to && s.at.elapsed().as_secs_f32() < 0.42 {
                mo.want.set(true);
            }
            sample(s)
        });
        let tn = tone(current, self.page, self.dark);
        self.paper = mix(self.paper, tn.paper, 0.32);
        self.ink = mix(self.ink, tn.accent, 0.24);
        self
    }

    fn new(w: &Window, cx: &App) -> Self {
        let theme = ActiveThemeState::for_window(w, cx).unwrap_or_else(|| cx.global::<ActiveThemeState>());
        let dark = theme.palette.is_dark;
        let page = Hsla {
            a: 1.,
            ..theme.tokens.color("surface.app")
        };
        let text = Hsla {
            a: 1.,
            ..theme.palette.fg
        };
        let (a, b, c) = if dark {
            (0x72d8bb, 0x22977e, 0xf4cf64)
        } else {
            (0x087568, 0x114940, 0xe2b132)
        };
        let ink = hex(a);
        Self {
            page,
            text,
            dark,
            ink,
            second: hex(b),
            punch: hex(c),
            paper: mix(page, ink, if dark { 0.135 } else { 0.11 }),
            muted: mix(text, page, 0.40),
            subtle: mix(page, text, if dark { 0.075 } else { 0.045 }),
        }
    }
}

#[derive(Clone)]
pub(super) struct Folder {
    pub id: String,
    pub name: String,
    pub cover: Option<String>,
    pub count: usize,
}

pub(super) struct Folders {
    stock: Stock,
    pub motion: Mo,
    preview: Entity<Option<Folder>>,
}

#[derive(Clone, PartialEq)]
struct Sleeve {
    name: String,
    url: Option<String>,
}

struct SleeveFade {
    previous: Option<Sleeve>,
    current: Sleeve,
    started: Instant,
}

// Crossfade only the cover, without interrupting the folder's opening motion.
fn fading_sleeve(name: &str, url: Option<&str>, mo: &Mo, w: &mut Window, cx: &mut App) -> Option<(Sleeve, f32)> {
    if !mo.on {
        return None;
    }
    let sleeve = || Sleeve {
        name: name.to_owned(),
        url: url.map(str::to_owned),
    };
    let state = w.use_keyed_state("folder-sleeve", cx, |_, _| SleeveFade {
        current: sleeve(),
        previous: None,
        started: Instant::now(),
    });
    state.update(cx, |s, _| {
        if s.current.name != name || s.current.url.as_deref() != url {
            let next = sleeve();
            let t = (s.started.elapsed().as_secs_f32() / 0.22).min(1.);
            let reverse = s.previous.as_ref() == Some(&next);
            s.previous = Some(std::mem::replace(&mut s.current, next));
            s.started = Instant::now() - std::time::Duration::from_secs_f32(if reverse { (1. - t) * 0.22 } else { 0. });
        }
        let last = s.previous.as_ref()?;
        let t = s.started.elapsed().as_secs_f32() / 0.22;
        if t >= 1. {
            s.previous = None;
            return None;
        }
        mo.want.set(true);
        Some((last.clone(), 1. - cubic_io(t)))
    })
}

impl LocalPagesView {
    fn folder_motion(&self, w: &mut Window, cx: &mut App) -> Mo {
        Mo::entrance(
            "folder-entrance",
            self.catalog_motion_ms > 120 && self.home_visual_frame.is_none(),
            w,
            cx,
        )
    }

    pub(super) fn folder_detail_band(&self, title: impl IntoElement, w: &mut Window, cx: &mut App) -> Div {
        let width = super::album_detail::content_width(w, cx);
        let url = self
            .model
            .tracks
            .first()
            .and_then(|t| t.cover_url.as_deref())
            .filter(|u| !u.is_empty());
        let mo = self.folder_motion(w, cx);
        let k = Stock::new(w, cx).tinted(url, &mo, w, cx);
        let narrow = width < 700.;
        let beat = mo.beat(Some(mo.enter));
        let copy = rise(div().w_full().min_w_0().child(title), beat.out(0., 0.44), 9.);
        let words = div()
            .flex_1()
            .min_w_0()
            .my_auto()
            .pl(px(if narrow { 20. } else { 34. }))
            .pr(px(if narrow { 20. } else { 6. }))
            .py(px(if narrow { 18. } else { 26. }))
            .child(copy);
        let mut row = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_end()
            .rounded(px(if narrow { 20. } else { 28. }))
            .bg(k.paper)
            .font_family(HEI)
            .text_color(k.text)
            .overflow_hidden()
            .child(words);
        if !narrow {
            let h = (width * 0.43 / 2.35).min(216.);
            let (over, hv) = hover("folder-detail-art", &mo, w, cx);
            let art = print_art(k, h, url, "", None, beat.out(0.05, 0.64), if mo.on { hv } else { 0. });
            row = row.child(
                div()
                    .id("detail-illustration-Folder")
                    .flex_shrink_0()
                    .on_hover(track_hover(&over))
                    .child(art),
            );
        }
        mo.schedule(w);
        row
    }
}

pub(super) fn page(
    body: impl IntoElement,
    scroll: &ScrollHandle,
    w: &mut Window,
    cx: &mut Context<LocalPagesView>,
) -> AnyElement {
    let k = Stock::new(w, cx);
    let weak = cx.entity().downgrade();
    let pad = (w.viewport_size().width.as_f32() * 0.042).clamp(20., 64.);
    let inner = div()
        .max_w(px(1440.))
        .mx_auto()
        .w_full()
        .px(px(pad))
        .pt(px(76.))
        .pb(px(136.))
        .font_family(HEI)
        .text_color(k.text)
        .child(
            canvas(
                move |b, w, cx| {
                    let _ = weak.update(cx, |view, _| {
                        let width = b.size.width.as_f32();
                        if (view.collection_grid_state.width - width).abs() > 0.5 {
                            view.collection_grid_state.width = width;
                            w.request_layout_retry();
                        }
                    });
                },
                |_, _, _, _| {},
            )
            .w_full()
            .h(px(0.)),
        )
        .child(body);
    let near =
        scroll.bounds().contains(&w.mouse_position()) && w.mouse_position().x > scroll.bounds().right() - px(18.);
    div()
        .relative()
        .size_full()
        .bg(k.page)
        .child(
            div()
                .id("collection-page-scroll")
                .size_full()
                .overflow_y_scroll()
                .overflow_x_hidden()
                .track_scroll(scroll)
                .child(inner),
        )
        .child(twilight_ui::OverlayScrollbar::from_scroll_handle("collection-page-scrollbar", scroll).near(near))
        .into_any_element()
}

pub(super) fn geometry(width: f32) -> css::Geometry {
    let (gap, minimum) = if width < 600. { (16., 195. * 0.77) } else { (24., 195.) };
    let columns = (((width + gap) / (minimum + gap)).floor() as usize).max(1);
    let width = ((width + gap) / columns as f32 - gap).max(1.);
    let cover = width * 0.78;
    css::Geometry {
        columns,
        width,
        height: cover * 0.71 + 89.,
        cover,
        gap_x: gap,
        gap_y: 24.,
        rail: 0.,
        rail_gap: 0.,
        pad_top: 0.,
        pad_bottom: 0.,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn folder_rows_fit_the_scrollport_and_reserve_space_for_artwork() {
        for width in [284., 452., 599., 600., 744., 928., 1150., 1320.] {
            let g = super::geometry(width);
            let span = g.columns as f32 * (g.width + g.gap_x) - g.gap_x;
            assert!((span - width).abs() < 0.01);
            assert!(g.height >= g.cover * 0.71 + 18. + 55.);
        }
    }
}

impl Folders {
    pub(super) fn new(view: &LocalPagesView, w: &mut Window, cx: &mut App) -> Self {
        Self {
            stock: Stock::new(w, cx),
            motion: view.folder_motion(w, cx),
            preview: w.use_keyed_state("folder-preview", cx, |_, _| None),
        }
    }

    pub(super) fn toolbar(
        &self,
        view: &LocalPagesView,
        focus: FocusHandle,
        w: &mut Window,
        cx: &mut Context<LocalPagesView>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let width = if view.collection_grid_state.width > 0. {
            view.collection_grid_state.width
        } else {
            w.viewport_size().width.as_f32() - 104.
        };
        let k = self.stock;
        let mo = &self.motion;
        let folders = &view.model.curation.folders;
        let sample = folders.first().map(|a| (a.name.as_str(), a.cover_url.as_deref()));
        let preview = self.preview.read(cx).clone();
        let mast = banner(k, folders.len(), sample, preview.as_ref(), width, mo, locale, w, cx);
        let (over, hv) = hover("folder-reload-hover", mo, w, cx);
        let reload = catalog_table::control(
            "sl-folder-refresh".into(),
            LocalPagesAction::RefreshLibrary,
            &view.actions,
        )
        .role(Role::Button)
        .aria_label(l(locale, "刷新", "Refresh"))
        .size(px(40.))
        .rounded_full()
        .flex_shrink_0()
        .flex()
        .justify_center()
        .items_center()
        .bg(mix(k.subtle, k.paper, hv))
        .on_hover(track_hover(&over))
        .child(reload_mark(
            mix(k.text, k.ink, hv),
            18.,
            if mo.on { hv * 1.3 } else { 0. },
            1.7,
        ));
        let actions = view.actions.clone();
        let focused = glide(
            "folder-field-focus",
            if focus.is_focused(w) { 1. } else { 0. },
            0.18,
            mo,
            w,
            cx,
        );
        let field = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(44.))
            .rounded_full()
            .px(px(16.))
            .min_w_0()
            .flex_1()
            .max_w(px(if width < 710. { width } else { 410. }))
            .bg(k.subtle)
            .border_1()
            .border_color(mix(k.text.opacity(0.09), k.ink, focused))
            .child(prime_icon("search", px(14.), mix(k.muted, k.ink, focused)))
            .child(
                BohrInput::new("sl-search", view.model.search_query.clone())
                    .font_size(14.)
                    .track_focus(focus)
                    .placeholder(l(locale, "搜索文件夹", "Search folders"))
                    .flex_1()
                    .min_w_0()
                    .h(px(38.))
                    .border_0()
                    .px(px(0.))
                    .bg(transparent_black())
                    .on_change(move |q, _, _| actions.dispatch(&LocalPagesAction::SetSearchQuery(q))),
            )
            .when(!view.model.search_query.is_empty(), |d| {
                d.child(
                    catalog_table::control(
                        "sl-search-clear".into(),
                        LocalPagesAction::SetSearchQuery(String::new()),
                        &view.actions,
                    )
                    .size(px(22.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .aria_label(l(locale, "清除搜索", "Clear search"))
                    .child(prime_icon("times", px(11.), k.muted)),
                )
            });
        let tools = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(10.))
            .justify_between()
            .child(field)
            .child(reload);
        let weak = cx.entity().downgrade();
        mo.schedule(w);
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(21.))
            .pb(px(28.))
            .child(mast)
            .child(tools)
            .on_children_prepainted(move |b, _, cx| {
                twilight_ui::audit::record("collection-header".into(), b.clone(), cx);
                if let (Some(first), Some(last)) = (b.first(), b.last()) {
                    let _ = weak.update(cx, |v, _| {
                        v.collection_grid_state.header_height = (last.bottom() - first.top()).as_f32() + 28.
                    });
                }
            })
            .into_any_element()
    }

    pub(super) fn empty(&self, narrowed: bool, locale: UiLocale) -> AnyElement {
        let (icon, label, hint) = if narrowed {
            (
                "search",
                l(locale, "没有匹配的结果", "No matches"),
                l(locale, "换个文件夹名称试试", "Try another folder name"),
            )
        } else {
            (
                "headphones",
                l(locale, "这里还没有音乐", "No music yet"),
                l(locale, "导入歌曲后就会显示在这里", "Imported tracks will appear here"),
            )
        };
        div()
            .w_full()
            .pt(px(24.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(9.))
            .child(prime_icon(icon, px(26.), self.stock.ink))
            .child(hei(18., FontWeight::BOLD).child(label))
            .child(hei(13., FontWeight::MEDIUM).text_color(self.stock.muted).child(hint))
            .into_any_element()
    }

    pub(super) fn card(
        &self,
        card: Stateful<Div>,
        item: Folder,
        index: usize,
        g: &css::Geometry,
        focus: FocusHandle,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let k = self.stock;
        let mo = &self.motion;
        let (state, hv) = hover(format!("folder-hover-{}", item.id), mo, w, cx);
        let hv = if mo.on { hv } else { 0. };
        let reveal = if index < 16 {
            mo.beat(Some(mo.enter)).out(0.08 + index as f32 * 0.026, 0.48)
        } else {
            1.
        };
        let mut ids = vec![
            format!("collection-card-Folders-{}", item.id),
            format!("collection-card-{index}"),
            format!("sl-folder-card-{index}"),
            format!("sl-open-folder:{}", item.name),
        ];
        if focus.is_focused(w) {
            ids.push(format!("collection-focused:{}", item.id));
        }
        let (a, b, _) = jacket_inks(&item.id, k.dark);
        let tint = Stock {
            ink: if k.dark { b } else { mix(a, b, 0.24) },
            second: a,
            ..k
        };
        let insert = item
            .cover
            .as_deref()
            .map(|url| jacket(&item.name, Some(url), g.cover * 0.48, k.dark));
        let artwork = folder(tint, g.cover, hv, insert);
        let locale = ActiveLocaleState::current(cx);
        let count = format!("{} {}", item.count, l(locale, "首", "tracks"));
        let meta = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .mt(px(12.))
            .items_center()
            .text_center()
            .child(
                div().w_full().flex().items_center().justify_center().child(
                    hei(16., FontWeight::BOLD)
                        .min_w_0()
                        .truncate()
                        .text_color(mix(k.text, k.ink, hv))
                        .child(item.name.clone()),
                ),
            )
            .child(
                hei(12.5, FontWeight::MEDIUM)
                    .max_w_full()
                    .truncate()
                    .text_color(k.muted)
                    .child(count),
            );
        let content = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(18.))
            .child(posed(artwork, 1., 0., -4. * hv))
            .child(meta);
        let preview = self.preview.clone();
        let track = track_hover(&state);
        let card = card
            .track_focus(&focus)
            .on_hover(move |over, w, cx| {
                track(over, w, cx);
                preview.update(cx, |slot, _| {
                    if *over && !w.last_input_was_touch() {
                        *slot = Some(item.clone());
                    } else if slot.as_ref().is_some_and(|v| v.id == item.id) {
                        *slot = None;
                    }
                });
            })
            .rounded(px(12.))
            .focus_visible(move |s| s.bg(k.ink.opacity(0.13)))
            .active(|s| s.opacity(0.74))
            .child(content);
        rise(
            div()
                .w_full()
                .min_w_0()
                .h(px(g.height))
                .on_children_prepainted(move |b, _, cx| {
                    for id in &ids {
                        twilight_ui::audit::record(id.clone(), b.clone(), cx)
                    }
                })
                .child(card),
            reveal,
            15.,
        )
    }
}

/// Distributed tints for covers without artwork, kept stable across sorts and filters.
fn jacket_inks(title: &str, dark: bool) -> (Hsla, Hsla, Hsla) {
    let n = title
        .chars()
        .take(48)
        .fold(0usize, |n, c| n.wrapping_mul(31).wrapping_add(c as usize));
    let (a, b) = [
        (0x2a53bb, 0x9fc2fb),
        (0xb33155, 0xffb0bd),
        (0x126458, 0x96d9c0),
        (0xd35125, 0xffc878),
        (0x5e4194, 0xcab0fc),
        (0x20586c, 0x8ed5df),
    ][n % 6];
    let (a, b) = (hex(a), hex(b));
    (if dark { mix(a, b, 0.07) } else { a }, b, hex(0xfff5dc))
}

fn jacket(title: &str, url: Option<&str>, side: f32, dark: bool) -> AnyElement {
    let image = url.filter(|url| !url.is_empty()).map(resolve_image_source);
    let radius = (side * 0.065).min(12.);
    let (a, b, c) = jacket_inks(title, dark);
    let letter = initial(title);
    let fallback = move || {
        div()
            .size_full()
            .relative()
            .rounded(px(radius))
            .overflow_hidden()
            .bg(a)
            .flex()
            .items_center()
            .justify_center()
            .child(
                canvas(
                    |_, _, _| (),
                    move |r, _, w, _| {
                        let o = (r.origin.x.as_f32(), r.origin.y.as_f32());
                        for i in 0..7 {
                            let offset = 0.32 + i as f32 * 0.048;
                            stroke_line(
                                w,
                                o,
                                &arc_pts(side * 0.84, side * 0.96, side * offset, 3.63, 4.94),
                                false,
                                side * 0.015,
                                b.opacity(0.46),
                            );
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(
                hei(side * 0.4, FontWeight::EXTRA_BOLD)
                    .text_color(c)
                    .child(letter.clone()),
            )
            .into_any_element()
    };
    let frame = div()
        .size(px(side))
        .rounded(px(radius))
        .overflow_hidden()
        .bg(a)
        .flex_shrink_0();
    let art = match image {
        Some(source) => img(source)
            .size_full()
            .rounded(px(radius))
            .object_fit(ObjectFit::Cover)
            .cached_thumbnail(px(side))
            .with_fallback(fallback.clone())
            .with_loading(fallback)
            .into_any_element(),
        None => fallback(),
    };
    frame.child(art).into_any_element()
}

fn folder(k: Stock, width: f32, open: f32, insert: Option<AnyElement>) -> Div {
    let h = width * 0.71;
    let r = (width * 0.06).min(14.);
    let folder = div()
        .relative()
        .w(px(width))
        .h(px(h))
        .flex_shrink_0()
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .w(px(width * 0.43))
                .h(px(h * 0.33))
                .rounded(px(r))
                .bg(k.second),
        )
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(h * 0.12))
                .bottom_0()
                .rounded(px(r))
                .bg(k.second),
        )
        .child(
            div()
                .absolute()
                .top(px(h * (0.18 - 0.08 * open)))
                .left(px(width * 0.05))
                .w(px(width * 0.9))
                .h(px(h * 0.54))
                .rounded(px(r * 0.6))
                .bg(k.punch),
        )
        .child(
            div()
                .absolute()
                .top(px(h * (0.25 - 0.08 * open)))
                .left(px(width * 0.035))
                .w(px(width * 0.93))
                .h(px(h * 0.54))
                .rounded(px(r * 0.7))
                .bg(hex(0xfff8e5)),
        )
        .when_some(insert, |d, art| {
            d.child(
                div()
                    .absolute()
                    .right(px(width * 0.1))
                    .top(px(h * (0.08 - 0.2 * open)))
                    .child(art),
            )
        });
    folder.child(
        div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(h * (0.32 + 0.075 * open)))
            .bottom_0()
            .rounded(px(r))
            .bg(k.ink)
            .child(
                div()
                    .absolute()
                    .bottom(px(h * 0.115))
                    .left(px(width * 0.095))
                    .h(px(h * 0.045))
                    .w(px(width * 0.22))
                    .rounded_full()
                    .bg(k.page.opacity(0.86)),
            ),
    )
}

/// Keep the artwork to the right of the folder title and count.
fn print_art(
    k: Stock,
    h: f32,
    url: Option<&str>,
    title: &str,
    fading: Option<(Sleeve, f32)>,
    progress: f32,
    hv: f32,
) -> Div {
    let edge = h * 0.68;
    let insert = url.filter(|url| !url.is_empty()).map(|url| {
        let side = edge * 0.62;
        let current = jacket(title, Some(url), side, k.dark);
        if let Some((last, alpha)) = fading {
            div()
                .relative()
                .size(px(side))
                .child(current)
                .child(div().absolute().inset_0().opacity(alpha).child(jacket(
                    &last.name,
                    last.url.as_deref(),
                    side,
                    k.dark,
                )))
                .into_any_element()
        } else {
            current
        }
    });
    let front = folder(k, edge * 1.26, hv + 0.6 * (1. - progress), insert);
    div()
        .relative()
        .w(px(h * 2.35))
        .h(px(h))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, w, _| {
                    let o = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
                    let mut dots = vec![];
                    for i in 0..30 {
                        let t = i as f32 / 30.;
                        for j in 0..19 {
                            let u = (j as f32 - 9.) / 9.;
                            let x = h * (0.025 + 1.08 * t);
                            let y = h * (0.5 + u * 0.36);
                            let density = ((1. - u * u) * t * 1.75).clamp(0., 1.);
                            let radius = h * 0.014 * density * (progress * 2. - t).clamp(0., 1.);
                            if radius > 0.32 {
                                dots.push(circle_pts(x, y, radius, 9));
                            }
                        }
                    }
                    fill_polys(w, o, &dots, k.ink.opacity(0.42));
                    let r = h * (0.42 + hv * 0.05) * progress;
                    fill_polys(w, o, &[arc_pts(h * 1.6, h, r, PI, TAU)], mix(k.paper, k.ink, 0.35));
                },
            )
            .absolute()
            .inset_0(),
        )
        .child(posed(
            front,
            0.94 + 0.06 * progress + 0.022 * hv,
            0.,
            (1. - progress) * 18. - hv * 3.,
        ))
}

fn banner(
    k: Stock,
    total: usize,
    sample: Option<(&str, Option<&str>)>,
    current: Option<&Folder>,
    width: f32,
    mo: &Mo,
    locale: UiLocale,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let compact = width < 660.;
    let h: f32 = if compact { 144. } else { 184. };
    let title = l(locale, "文件夹", "Folders");
    let unit = l(locale, "个文件夹", "folders");
    let (name, url) = current
        .map(|v| (v.name.as_str(), v.cover.as_deref()))
        .or(sample)
        .unwrap_or((title, None));
    let k = k.tinted(url, mo, w, cx);
    let beat = mo.beat(Some(mo.enter));
    let (over, hv) = hover("folder-art", mo, w, cx);
    let art_h = h.min(width * 0.34);
    let emphasis = glide(
        "shelf-emphasis",
        if current.is_some() { 1. } else { 0. },
        0.28,
        mo,
        w,
        cx,
    );
    let art = print_art(
        k,
        art_h,
        url,
        name,
        fading_sleeve(name, url, mo, w, cx),
        beat.out(0.045, 0.72),
        if mo.on { hv.max(emphasis) } else { 0. },
    );
    let copy = div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            hei(if compact { 32. } else { 42. }, FontWeight::EXTRA_BOLD)
                .line_height(px(if compact { 42. } else { 56. }))
                .child(title),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(9.))
                .child(glyph(2, k.ink, 11.))
                .child(figure(23., FontWeight::SEMIBOLD).child(grouped(total as u64)))
                .child(hei(14., FontWeight::MEDIUM).text_color(k.muted).child(unit)),
        );
    let banner = div()
        .id("shelf-Folder")
        .relative()
        .w_full()
        .h(px(h))
        .flex_shrink_0()
        .rounded(px(if compact { 20. } else { 28. }))
        .overflow_hidden()
        .bg(k.paper)
        .text_color(k.text)
        .flex()
        .items_center()
        .pl(px(if compact { 24. } else { 40. }))
        .on_hover(track_hover(&over))
        .child(
            div()
                .absolute()
                .right(px(if compact { -art_h * 0.14 } else { 6. }))
                .top(px((h - art_h) * 0.5))
                .child(art),
        )
        .child(rise(copy, beat.out(0., 0.5), 12.));
    banner.into_any_element()
}
