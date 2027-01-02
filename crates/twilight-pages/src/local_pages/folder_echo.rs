//! Folder artwork shared by the folder shelf, its stage and the folder detail band.
use super::{LocalPagesView, collection_grid::css, echo_kit::*};
use gpui::{prelude::*, *};
use std::f32::consts::{PI, TAU};
use std::time::Instant;
use twilight_ui::{ActiveThemeState, resolve_image_source};

#[derive(Clone, Copy)]
struct Stock {
    page: Hsla,
    text: Hsla,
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
            .and_then(|url| cover_hues(url, w, cx).ok())
            .map(|hues| hue_set(&hues, from))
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
            // The folder's ink tints its paper as far as the look's cover tint allows.
            paper: mix(page, ink, (if dark { 0.135 } else { 0.11 }) * twilight_ui::nova::tint()),
        }
    }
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
            .font_family(twilight_ui::nova::hei())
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
    let pad = twilight_ui::nova::margin((w.viewport_size().width.as_f32() * 0.042).clamp(20., 64.));
    let inner = div()
        .max_w(px(twilight_ui::nova::column(1440.)))
        .mx_auto()
        .w_full()
        .px(px(pad))
        .pt(px(twilight_ui::nova::space(76.)))
        .pb(px(136.))
        .font_family(twilight_ui::nova::hei())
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
        .bg(twilight_ui::nova::page_paper(k.page, w, cx))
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
    // The look's cover scale sets the smallest folder, so bigger covers make fewer columns.
    let tile = twilight_ui::nova::tile(195.);
    let (gap, minimum) = if width < 600. { (16., tile * 0.77) } else { (24., tile) };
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

/// A folder card's artwork: the folder in its own stable colours, with its cover tucked in.
pub(super) fn card_art(id: &str, name: &str, cover: Option<&str>, side: f32, open: f32, w: &Window, cx: &App) -> Div {
    let k = Stock::new(w, cx);
    let (a, b, _) = jacket_inks(id, k.dark);
    let tint = Stock {
        ink: if k.dark { b } else { mix(a, b, 0.24) },
        second: a,
        ..k
    };
    let insert = cover
        .filter(|url| !url.is_empty())
        .map(|url| jacket(name, Some(url), side * 0.48, k.dark));
    folder(tint, side, open, insert)
}

/// The folder shelf's stage art: the open folder and its cover over a halftone ramp and a sun.
#[allow(clippy::too_many_arguments)]
pub(super) fn stage_art(
    h: f32,
    url: Option<&str>,
    title: &str,
    progress: f32,
    hv: f32,
    mo: &Mo,
    w: &mut Window,
    cx: &mut App,
) -> Div {
    let k = Stock::new(w, cx).tinted(url, mo, w, cx);
    print_art(k, h, url, title, fading_sleeve(title, url, mo, w, cx), progress, hv)
}

/// Distributed tints for covers without artwork, kept stable across sorts and filters.
pub(super) fn jacket_inks(title: &str, dark: bool) -> (Hsla, Hsla, Hsla) {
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

/// A cover, or a designed sleeve with the title's initial when there is no artwork.
pub fn jacket(title: &str, url: Option<&str>, side: f32, dark: bool) -> AnyElement {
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
                    // The halftone ramp is ornament the look can turn off; its density
                    // re-screens the same span. The sun below always rises.
                    if twilight_ui::nova::halftone() {
                        let dens = 1. / twilight_ui::nova::pitch(1.);
                        let cols = ((30. * dens).round() as usize).max(2);
                        let half = ((9. * dens).round() as usize).max(1);
                        let mut dots = vec![];
                        for i in 0..cols {
                            let t = i as f32 / cols as f32;
                            for j in 0..half * 2 + 1 {
                                let u = (j as f32 - half as f32) / half as f32;
                                let x = h * (0.025 + 1.08 * t);
                                let y = h * (0.5 + u * 0.36);
                                let density = ((1. - u * u) * t * 1.75).clamp(0., 1.);
                                let radius = twilight_ui::nova::dot(h * 0.014 * density * (progress * 2. - t).clamp(0., 1.));
                                if radius > 0.32 {
                                    dots.push(circle_pts(x, y, radius, 9));
                                }
                            }
                        }
                        fill_polys(w, o, &dots, k.ink.opacity(0.42));
                    }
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
