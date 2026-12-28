//! The default preset's streaming home.
//!
//! One bold colour field carries the page. Today's recommendation is dealt onto it as a stack of
//! covers: the front one real, the ones behind it halftone proofs printed in the field's own
//! inks, with the day of the month set in dots beside them. The field takes its colour from the
//! front cover and crossfades as the stack turns. Below it the two radios are drawn in dots as
//! well: the private FM as two ribbons of sound carrying covers, the radar as a sweep that finds
//! them. Then the first songs of the day, the playlists and, for NetEase, the charts.
//!
//! It shares the local Echo home's kit (palette, halftone screens, MiSans, motion), so the two
//! homes read as one product. Every label is a real Chinese label; there are no Latin eyebrows.
//! Motion is derived from time during render, and frames are only requested while something
//! moves: the entrance, a section revealing itself, a hover, the stack turning, the colour
//! crossfading, or a radio running under the pointer.

use super::*;
use gpui::{Canvas, Role, canvas};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;
use twilight_pages::local_pages::echo_kit::*;
use twilight_theme::BuiltInThemePresetId;

/// Entrance choreography length; entrance frames stop being requested after it.
const ENTER_END: f32 = 2.4;
/// Space between the page's sections.
const SECTION_GAP: f32 = 84.;

/// Page colours from the theme: paper, ink and hairlines.
#[derive(Clone, Copy)]
pub(super) struct Kit {
    pub dark: bool,
    pub page: Hsla,
    pub ink: Hsla,
    pub mute: Hsla,
    pub hair: Hsla,
    pub faint: Hsla,
}

impl Kit {
    fn new(cx: &App) -> Self {
        let theme = cx.global::<ActiveThemeState>();
        let dark = theme.palette.is_dark;
        let page = Hsla { a: 1., ..theme.tokens.color("surface.app") };
        let ink = Hsla { a: 1., ..theme.palette.fg };
        Self {
            dark,
            page,
            ink,
            mute: mix(ink, page, twilight_ui::nova::mute(0.42)),
            hair: ink.opacity(twilight_ui::nova::hair(if dark { 0.12 } else { 0.1 })),
            faint: ink.opacity(if dark { 0.07 } else { 0.05 }),
        }
    }
}

/// One cover of today's stack: a song of the main section with a cover of its own.
#[derive(Clone)]
pub(super) struct Item {
    pub ix: usize,
    pub url: String,
    pub title: String,
    pub artist: String,
}

/// Everything one render pass of the page shares.
pub(super) struct Echo {
    pub k: Kit,
    pub tn: Tone,
    /// The front cover's hues, crossfading; the field is built from them.
    pub hues: [[f32; 3]; 3],
    pub mo: Mo,
    /// Seconds since the page was entered; the header keys its entrance to it, while `mo.enter`
    /// restarts whenever the content behind it changes (loading, locked, ready).
    pub page: f32,
    pub main: usize,
    pub items: Vec<Item>,
    pub front: usize,
    pub playing: bool,
}

impl Echo {
    pub(super) fn page_beat(&self) -> Beat {
        self.mo.beat(Some(self.page))
    }
    pub(super) fn enter_beat(&self) -> Beat {
        self.mo.beat(Some(self.mo.enter))
    }
}

/// The hero's colour field, shared with the streaming song lists.
pub(super) use twilight_pages::local_pages::echo_kit::{Field, color_field as field, field_at as at};

/// "#rrggbb" or "#rgb".
fn parse_hex(s: &str) -> Option<Hsla> {
    let s = s.trim().trim_start_matches('#');
    let v = match s.len() {
        6 => u32::from_str_radix(s, 16).ok()?,
        3 => {
            let n = u32::from_str_radix(s, 16).ok()?;
            let (r, g, b) = ((n >> 8) & 15, (n >> 4) & 15, n & 15);
            (r * 17) << 16 | (g * 17) << 8 | b * 17
        }
        _ => return None,
    };
    Some(hex(v))
}

fn visual_frame() -> Option<f32> {
    std::env::var_os("TWILIGHT_GPUI_PROFILE")
        .is_some()
        .then(|| std::env::var("TWILIGHT_GPUI_VISUAL_FRAME_SECONDS").ok())
        .flatten()
        .and_then(|v| v.trim().parse().ok())
}

pub(super) fn visual_date() -> chrono::NaiveDate {
    if std::env::var_os("TWILIGHT_GPUI_PROFILE").is_some()
        && let Ok(value) = std::env::var("TWILIGHT_GPUI_VISUAL_DATE")
        && let Ok(clock) = chrono::DateTime::parse_from_rfc3339(&value)
    {
        return clock.date_naive();
    }
    Local::now().date_naive()
}

/// Registers a section's painted span and starts its timeline the first time it is seen. Render
/// only sees last frame's position, so the probe asks for one more frame when the section lands
/// in view after a scroll, and keeps asking while `live` and visible.
pub(super) fn seen(key: &str, mo: &Mo, live: bool, w: &mut Window, cx: &mut App) -> (Beat, AnyElement, Option<(f32, f32)>) {
    let state = w.use_keyed_state(SharedString::from(key.to_owned()), cx, |_, _| Seen { span: Rc::new(Cell::new(None)), at: None });
    let (span, at) = {
        let s = state.read(cx);
        (s.span.clone(), s.at)
    };
    let last = span.get();
    let t = match at {
        Some(at) => Some(at.elapsed().as_secs_f32()),
        None => match last {
            Some((top, bottom)) if top < mo.vh - 90. && bottom > 0. => {
                state.update(cx, |s, _| s.at = Some(Instant::now()));
                mo.want.set(true);
                Some(0.)
            }
            Some(_) => None,
            None => {
                if mo.on {
                    mo.want.set(true);
                }
                None
            }
        },
    };
    let wake = mo.on && (t.is_none() || live);
    let vh = mo.vh;
    let probe = canvas(
        move |b, w, _| {
            let (top, bottom) = (b.origin.y.as_f32(), (b.origin.y + b.size.height).as_f32());
            span.set(Some((top, bottom)));
            if wake && w.is_window_active() && top < vh - 90. && bottom > 0. {
                w.request_animation_frame();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .into_any_element();
    (mo.beat(t), probe, last)
}

/// A flat play triangle.
pub(super) fn play_mark(color: Hsla, side: f32) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let s = side;
            fill_polys(w, o, &[vec![(s * 0.18, s * 0.06), (s * 0.96, s * 0.5), (s * 0.18, s * 0.94)]], color);
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

/// A round arrow for reloading; it turns while `spin` is set.
fn reload_mark(color: Hsla, side: f32, angle: f32) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let (c, r) = (side / 2., side / 2. - 1.6);
            let a0 = angle - 0.2;
            let a1 = a0 + std::f32::consts::TAU * 0.78;
            stroke_line(w, o, &arc_pts(c, c, r, a0, a1), false, 1.6, color);
            let (ex, ey) = (c + r * a1.cos(), c + r * a1.sin());
            let (tx, ty) = (-a1.sin(), a1.cos());
            let (nx, ny) = (a1.cos(), a1.sin());
            let hd = side * 0.26;
            fill_polys(
                w,
                o,
                &[vec![(ex + tx * hd, ey + ty * hd), (ex + nx * hd * 0.62, ey + ny * hd * 0.62), (ex - nx * hd * 0.62, ey - ny * hd * 0.62)]],
                color,
            );
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

/// A section heading: a mark, the title, a muted aside and an optional link on the right.
#[allow(clippy::too_many_arguments)]
pub(super) fn heading(
    e: &Echo,
    b: &Beat,
    mark: (usize, Hsla),
    title: impl Into<SharedString>,
    aside: Option<String>,
    right: Option<AnyElement>,
) -> AnyElement {
    let k = &e.k;
    let dk = back(b.lin(0.0, 0.7));
    let mut left = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .min_w_0()
        .child(posed(glyph(mark.0, mark.1, 14.), dk.max(0.01), 0., 0.))
        .child(hei(twilight_ui::nova::title(22.), FontWeight::BOLD).line_height(px(twilight_ui::nova::title(30.))).text_color(k.ink).whitespace_nowrap().child(title.into()));
    if let Some(aside) = aside {
        left = left.child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).mt(px(4.)).text_color(k.mute).truncate().child(aside));
    }
    let mut row = div().w_full().flex().items_center().justify_between().gap(px(20.)).child(rise(left, b.out(0.0, 0.9), 14.));
    if let Some(right) = right {
        row = row.child(rise(div().flex_shrink_0().child(right), b.out(0.1, 0.9), 14.));
    }
    row.into_any_element()
}

/// A text link with an arrow that steps forward on hover.
pub(super) fn link(e: &Echo, id: &str, label: &str, act: Listener, w: &mut Window, cx: &mut App) -> AnyElement {
    let (state, hv) = hover(format!("se-hv-{id}"), &e.mo, w, cx);
    let color = mix(e.k.mute, e.tn.accent, hv);
    let el = div()
        .id(SharedString::from(id.to_owned()))
        .role(Role::Link)
        .aria_label(label.to_owned())
        .focusable()
        .tab_index(0)
        .focus_visible(|d| d.underline())
        .h(px(32.))
        .flex()
        .items_center()
        .gap(px(10.))
        .cursor_pointer()
        .on_hover(track_hover(&state))
        .on_click(move |ev, w, cx| {
            cx.stop_propagation();
            act(ev, w, cx)
        })
        .child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).text_color(color).whitespace_nowrap().child(label.to_owned()))
        .child(posed(arrow(color, 1.4).w(px(16.)).h(px(10.)), 1., 4. * hv, 0.));
    audit(id, el).into_any_element()
}

/// A rounded pill button in `bg` with `fg` text and an optional play mark.
#[allow(clippy::too_many_arguments)]
pub(super) fn pill(
    e: &Echo,
    id: &str,
    label: &str,
    bg: Hsla,
    fg: Hsla,
    with_play: bool,
    act: Listener,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (state, hv) = hover(format!("se-hv-{id}"), &e.mo, w, cx);
    let el = div()
        .id(SharedString::from(id.to_owned()))
        .role(Role::Button)
        .aria_label(label.to_owned())
        .focusable()
        .tab_index(0)
        .focus_visible(|d| d.border_2().border_color(fg))
        .h(px(46.))
        .pl(px(if with_play { 20. } else { 24. }))
        .pr(px(24.))
        .rounded_full()
        .flex()
        .items_center()
        .gap(px(10.))
        .flex_shrink_0()
        .cursor_pointer()
        .bg(bg)
        .on_hover(track_hover(&state))
        .on_click(move |ev, w, cx| {
            cx.stop_propagation();
            act(ev, w, cx)
        })
        .when(with_play, |d| d.child(posed(play_mark(fg, 14.), 1. + 0.12 * hv, 0., 0.)))
        .child(hei(15., FontWeight::BOLD).line_height(px(22.)).text_color(fg).whitespace_nowrap().child(label.to_owned()));
    audit(id, posed(el, 1. + 0.035 * hv, 0., 0.)).into_any_element()
}

impl Pages {
    /// The default preset paints its own streaming home and playlist discovery, unless a
    /// workshop theme restyles the page or the provider brings its own home presentation.
    pub(super) fn echo_on(&self, cx: &App) -> bool {
        let discover = self.kind == Some(DiscoveryKind::Discover);
        if !(discover || self.kind == Some(DiscoveryKind::Home))
            || std::env::var_os("TWILIGHT_GPUI_LEGACY_STREAMING_HOME").is_some()
            || (discover && std::env::var_os("TWILIGHT_GPUI_LEGACY_STREAMING_DISCOVER").is_some())
            || twilight_ui::classic_frontend(cx)
        {
            return false;
        }
        if cx.global::<ActiveThemeState>().workshop_runtime.is_some() {
            return false;
        }
        let Some(shell) = self.shell.as_ref().and_then(|s| s.upgrade()) else {
            return false;
        };
        if shell.read(cx).model.preset_id != BuiltInThemePresetId::TwilightEchoDefault {
            return false;
        }
        discover
            || !self
            .scope
            .as_ref()
            .and_then(|s| s.active.as_ref())
            .and_then(|a| a.ui.as_ref())
            .is_some_and(|u| u.streaming_home.is_some())
    }

    /// What the page is showing, so the entrance replays when it changes.
    fn echo_phase(&self) -> String {
        if self.kind == Some(DiscoveryKind::Discover) {
            return self.discover_phase();
        }
        let scope = self.scope.as_ref();
        let provider = scope.and_then(|s| s.active.as_ref()).map(|p| p.id.as_str()).unwrap_or("");
        let phase = if scope.is_none_or(|s| s.active.is_none()) {
            if self.loading { "wait" } else { "none" }
        } else if !self.error.is_empty() {
            "error"
        } else if scope.is_some_and(|s| s.home_locked()) {
            "locked"
        } else if self.loading && self.home.sections.is_empty() {
            "loading"
        } else if self.home.error.is_some() {
            "failed"
        } else {
            "ready"
        };
        format!("{provider}:{phase}")
    }

    /// The active source's name as the page says it; the built-in NetEase source registers an
    /// English name but reads as 网易云音乐 everywhere in the Chinese interface.
    pub(super) fn echo_provider(&self) -> String {
        let active = self.scope.as_ref().and_then(|s| s.active.as_ref());
        active.map(super::source_switcher::provider_label).unwrap_or_default()
    }

    pub(super) fn echo_main(&self) -> usize {
        self.home.sections.iter().position(|s| s.definition.id == "daily").unwrap_or(0)
    }

    fn echo_items(&self, main: usize) -> Vec<Item> {
        if self.kind == Some(DiscoveryKind::Discover) {
            // The page's playlists; the first is the featured one and colours the page. Only
            // their colours are used here.
            return self
                .list
                .items
                .iter()
                .enumerate()
                .filter_map(|(ix, v)| Some(Item { ix, url: large_cover(self, v, twilight_core::ArtworkSize::Grid)?, title: string(v, "name"), artist: string(v, "creatorName") }))
                .take(40)
                .collect();
        }
        let Some(sec) = self.home.sections.get(main) else {
            return Vec::new();
        };
        let mut seen = std::collections::HashSet::new();
        sec.tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| t["cover"].as_str().is_some_and(|s| !s.is_empty() && seen.insert(s.to_owned())))
            .filter_map(|(ix, t)| Some(Item { ix, url: large_cover(self, t, twilight_core::ArtworkSize::Full)?, title: string(t, "title"), artist: string(t, "artist") }))
            .take(30)
            .collect()
    }

    fn provider_hue(&self, cx: &App) -> [f32; 3] {
        let own = self
            .scope
            .as_ref()
            .and_then(|s| s.active.as_ref())
            .and_then(|a| a.ui.as_ref())
            .and_then(|u| u.color.as_deref())
            .and_then(parse_hex);
        let palette = &cx.global::<ActiveThemeState>().palette;
        to_lab(Hsla { a: 1., ..own.or_else(|| twilight_ui::nova::fixed_accent(palette.is_dark)).unwrap_or(palette.primary) })
    }

    pub(super) fn echo_frame(&self, w: &mut Window, cx: &mut Context<Self>) -> Echo {
        let k = Kit::new(cx);
        let policy = self.shell.as_ref().and_then(|s| s.upgrade()).map(|s| s.read(cx).model.bar_motion_ms).unwrap_or(280);
        let frame = visual_frame();
        let on = policy > 120 && !cx.reduce_motion() && frame.is_none();
        let phase = self.echo_phase();
        let discover = self.kind == Some(DiscoveryKind::Discover);
        let pre = if discover { "sd" } else { "se" };
        let started = w
            .use_keyed_state(format!("{pre}-enter"), cx, |_, _| (String::new(), Instant::now()))
            .update(cx, |s, _| {
                if s.0 != phase {
                    s.0 = phase;
                    s.1 = Instant::now();
                }
                s.1
            });
        let page_at = *w.use_keyed_state(format!("{pre}-page"), cx, |_, _| Instant::now()).read(cx);
        let pace = twilight_ui::nova::pace();
        let entering = on && twilight_ui::nova::entrance();
        let enter = if entering { started.elapsed().as_secs_f32() * pace } else { 100. };
        let page = if entering { page_at.elapsed().as_secs_f32() * pace } else { 100. };
        let clock = frame.unwrap_or_else(|| page_at.elapsed().as_secs_f32() * pace);
        let mo = Mo { on, enter, clock, vh: w.viewport_size().height.as_f32(), want: Rc::new(Cell::new(false)) };
        if on && (enter < ENTER_END || page < ENTER_END) {
            mo.want.set(true);
        }
        let main = self.echo_main();
        let items = self.echo_items(main);
        // Discovery's field follows the playlist in its spotlight.
        let front = if items.is_empty() {
            0
        } else if discover {
            let sel = self.discover_spot(w, cx).read(cx).sel;
            items.iter().position(|it| it.ix == sel).unwrap_or(0)
        } else {
            (self.collage / 3) % items.len()
        };

        // The field's hues follow the front cover and crossfade as the stack turns.
        let fallback = self.provider_hue(cx);
        let plain = hue_set(&[], fallback);
        let target = match items.get(front) {
            Some(item) => cover_info(&item.url, w, cx).ok().map(|info| (item.url.clone(), hue_set(&info.hues, fallback))),
            None => Some((String::new(), plain)),
        };
        let state = w.use_keyed_state(format!("{pre}-tone"), cx, |_, _| ToneFade { key: None, from: plain, to: plain, at: Instant::now() });
        let (hues, moving) = state.update(cx, |s, _| {
            let sample = |s: &ToneFade| blend_hues(s.from, s.to, cubic_io(s.at.elapsed().as_secs_f32() / TONE_SECS));
            if let Some((key, base)) = target
                && s.key.as_deref() != Some(key.as_str())
            {
                s.from = if on { sample(s) } else { base };
                s.to = base;
                s.key = Some(key);
                s.at = Instant::now();
            }
            if !on {
                return (s.to, false);
            }
            (sample(s), s.at.elapsed().as_secs_f32() < TONE_SECS && s.from != s.to)
        });
        if moving {
            mo.want.set(true);
        }
        let playing = self
            .rt
            .as_ref()
            .and_then(|r| r.app().playback().try_snapshot())
            .is_some_and(|s| s.clock.state == twilight_core::PlaybackTransportState::Playing);
        Echo { k, tn: tone(hues, k.page, k.dark), hues, mo, page, main, items, front, playing }
    }

    /// The whole page: header, hero and sections in one scroll surface. Like the local home it
    /// fills the host edge to edge with its own side margins, up to 1440 wide.
    pub(super) fn echo_render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let vw = w.viewport_size().width.as_f32();
        let bw = if self.body_width > 0. { self.body_width } else { (vw - 78.).clamp(320., twilight_ui::nova::column(1440.)) };
        let side = twilight_ui::nova::margin((bw * 0.042).clamp(24., 64.));
        let cw = (bw - 2. * side).max(280.);
        let e = self.echo_frame(w, cx);
        let (mast, panel) = if self.kind == Some(DiscoveryKind::Discover) {
            (self.discover_mast(&e, cw, &p, w, cx), self.discover_panel(&e, cw, w, cx))
        } else {
            (self.echo_mast(&e, cw, &p, w, cx), self.echo_panel(&e, cw, w, cx))
        };
        let body = col()
            .w_full()
            .max_w(px(twilight_ui::nova::column(1440.)))
            .mx_auto()
            .px(px(side))
            .pt(px(twilight_ui::nova::space(36.)))
            .pb(px(136.))
            .font_family(twilight_ui::nova::hei())
            .text_color(e.k.ink)
            .child(mast)
            .child(crate::streaming_components::panel_motion::panel(
                "streaming-discovery-motion",
                None,
                0,
                panel.into_any_element(),
                self.shell.as_ref(),
                w,
                cx,
            ));
        if e.mo.want.get() && w.is_window_active() {
            w.request_animation_frame();
        }
        let this = cx.weak_entity();
        let surface = div().size_full().id("discovery-scroll").track_scroll(&self.scroll).overflow_y_scroll().child(
            div()
                .w_full()
                .on_children_prepainted(move |b, _, cx| {
                    if let Some(b) = b.first() {
                        let size = b.size.width.as_f32();
                        let _ = this.update(cx, |s, cx| {
                            if (s.body_width - size).abs() > 0.51 {
                                s.body_width = size;
                                cx.notify()
                            }
                        });
                    }
                })
                .child(body),
        );
        div()
            .relative()
            .size_full()
            .child(surface)
            .when(self.ranks.open(), |d| d.child(self.chart_dialog(&p, w, cx)))
            .into_any_element()
    }

    pub(super) fn echo_current(&self, t: &Value) -> bool {
        self.current.as_ref().is_some_and(|(id, _)| t["id"] == id.as_str())
    }

    // -----------------------------------------------------------------------------------------
    // Header
    // -----------------------------------------------------------------------------------------

    pub(super) fn echo_mast(&mut self, e: &Echo, cw: f32, p: &BohrPalette, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = &e.k;
        let b = e.page_beat();
        let greet = div()
            .flex()
            .items_end()
            .gap(px(16.))
            .child(hei(twilight_ui::nova::title(30.), FontWeight::BOLD).line_height(px(twilight_ui::nova::title(40.))).text_color(k.ink).whitespace_nowrap().child(time_greeting(greeting_hour())))
            .child(hei(14., FontWeight::MEDIUM).line_height(px(20.)).mb(px(6.)).text_color(k.mute).whitespace_nowrap().child(date_words(visual_date(), false)));
        let stacked = cw < 560.;
        let mut line = if stacked { col().items_start().gap(px(16.)) } else { row().justify_between().gap(px(20.)) };
        line = line.w_full().child(audit("disc-mast-copy", rise(greet, b.out(0.05, 0.9), 14.)));
        let scope = self.scope.clone();
        if let Some(scope) = scope
            && let Some(active) = scope.active.as_ref()
        {
            let switcher = self.sources.render(&scope, active, p, w, cx);
            line = line.child(rise(div().flex_shrink_0().child(switcher), b.out(0.2, 0.9), 14.));
        }
        line.into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Page
    // -----------------------------------------------------------------------------------------

    pub(super) fn echo_panel(&mut self, e: &Echo, cw: f32, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let page = col().w_full().pt(px(twilight_ui::nova::space(30.)));
        let provider = self.echo_provider();
        let Some(scope) = self.scope.clone().filter(|s| s.active.is_some()) else {
            let (title, msg) = if !self.error.is_empty() {
                ("加载遇到了一点问题", self.error.clone())
            } else if self.loading {
                ("正在加载", String::new())
            } else {
                ("暂无可用音源", "尚未启用提供推荐主页的音源".to_string())
            };
            let retry: Option<(&str, &str, Listener)> =
                (!self.loading).then(|| ("disc-retry", "重试", Box::new(cx.listener(|s, _, _, cx| s.load(None, true, cx))) as Listener));
            return page.child(self.echo_notice(e, title, &msg, retry, w, cx));
        };
        if !self.error.is_empty() {
            let msg = self.error.clone();
            let retry: Listener = Box::new(cx.listener(|s, _, _, cx| s.load(None, true, cx)));
            return page.child(self.echo_notice(e, "加载遇到了一点问题", &msg, Some(("disc-retry", "重试", retry)), w, cx));
        }
        let f = field(e.hues, e.k.dark);
        let mut page = page;
        if scope.home_locked() {
            page = page.child(self.echo_hero(e, &f, super::echo_hero::Mode::Locked, cw, w, cx));
        } else if self.loading && self.home.sections.is_empty() {
            return page.child(self.echo_hero(e, &f, super::echo_hero::Mode::Loading, cw, w, cx));
        } else if let Some(err) = self.home.error.clone() {
            let retry: Listener = Box::new(cx.listener(|s, _, _, cx| s.load_home(true, cx)));
            page = page.child(self.echo_notice(e, "推荐加载失败", &err, Some(("disc-home-retry", "重新加载", retry)), w, cx));
        } else {
            let main = e.main;
            let ready = self.home.sections.get(main).is_some_and(|s| !s.tracks.is_empty());
            let mode = if ready { super::echo_hero::Mode::Ready } else { super::echo_hero::Mode::Empty };
            page = page.child(self.echo_hero(e, &f, mode, cw, w, cx));
            if let Some(stations) = self.echo_stations(e, cw, w, cx) {
                page = page.child(div().mt(px(twilight_ui::nova::space(24.))).child(stations));
            }
            if ready {
                page = page.child(div().mt(px(twilight_ui::nova::space(SECTION_GAP))).child(self.echo_list(e, main, cw, w, cx)));
            }
            page = page.child(div().mt(px(twilight_ui::nova::space(SECTION_GAP))).child(self.echo_playlists(e, &scope, cw, w, cx)));
        }
        if let Some(charts) = self.echo_rankings(e, cw, w, cx) {
            page = page.child(div().mt(px(twilight_ui::nova::space(SECTION_GAP))).child(charts));
        }
        page.child(footer(e, &provider))
    }

    /// A flat notice in place of the page: what went wrong and how to try again.
    pub(super) fn echo_notice(&self, e: &Echo, title: &str, msg: &str, retry: Option<(&str, &str, Listener)>, w: &mut Window, cx: &mut App) -> AnyElement {
        let k = &e.k;
        let b = e.enter_beat();
        let mut body = col()
            .w_full()
            .min_h(px(300.))
            .rounded(twilight_ui::nova::rad(28.))
            .bg(k.faint)
            .items_center()
            .justify_center()
            .gap(px(12.))
            .px(px(32.))
            .py(px(48.))
            .child(posed(dots_mark(e.tn.accent, 30.), back(b.lin(0.05, 0.7)).max(0.01), 0., 0.))
            .child(rise(hei(twilight_ui::nova::title(22.), FontWeight::BOLD).line_height(px(twilight_ui::nova::title(30.))).mt(px(6.)).text_color(k.ink).child(title.to_owned()), b.out(0.1, 0.9), 12.));
        if !msg.is_empty() {
            body = body.child(rise(
                hei(14., FontWeight::MEDIUM).line_height(px(22.)).max_w(px(520.)).text_center().text_color(k.mute).child(msg.to_owned()),
                b.out(0.18, 0.9),
                12.,
            ));
        }
        if let Some((id, label, act)) = retry {
            body = body.child(rise(div().mt(px(14.)).child(pill(e, id, label, e.tn.accent, e.tn.on_accent, false, act, w, cx)), b.out(0.28, 0.9), 12.));
        }
        rise(body, b.out(0., 0.8), 18.)
    }

    // -----------------------------------------------------------------------------------------
    // The first songs of the day
    // -----------------------------------------------------------------------------------------

    fn echo_list(&self, e: &Echo, main: usize, cw: f32, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = &e.k;
        let tn = &e.tn;
        let (b, probe, _) = seen("se-seen-list", &e.mo, false, w, cx);
        let view_all = link(e, "disc-view-all", "完整歌单", Box::new(cx.listener(move |s, _, _, cx| s.section(main, cx))), w, cx);
        let head = heading(e, &b, (0, tn.a), "从这里开始", Some("点一首，整份推荐会接着播放".into()), Some(view_all));
        let per = if cw >= 900. { 2 } else { 1 };
        let gap = 32.;
        let colw = ((cw - gap * (per - 1) as f32) / per as f32).floor();
        let tracks = self.home.sections[main].tracks.clone();
        let shown = tracks.len().min(8);
        let rows_n = shown.div_ceil(per);
        let mut grid = div().w_full().flex().gap(px(gap)).mt(px(22.));
        for c in 0..per {
            let mut column = col().w(px(colw)).gap(px(2.));
            for r in 0..rows_n {
                // Column-major, so the numbers run down the first column, then the second.
                let ix = c * rows_n + r;
                if ix >= shown {
                    break;
                }
                let t = &tracks[ix];
                let el = self.echo_row(e, main, ix, t, colw, &b, w, cx);
                column = column.child(el);
            }
            grid = grid.child(column);
        }
        let _ = k;
        div().relative().w_full().child(probe).child(head).child(grid).into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn echo_row(&self, e: &Echo, main: usize, ix: usize, t: &Value, width: f32, b: &Beat, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = &e.k;
        let tn = &e.tn;
        let key = format!("disc-quick-{ix}");
        let (state, hv) = hover(format!("se-hv-{key}"), &e.mo, w, cx);
        let current = self.echo_current(t);
        let title = string(t, "title");
        let dur = t["duration"].as_f64().unwrap_or_default();
        let mut credits = div().flex().items_center().gap(px(4.)).min_w_0().overflow_hidden();
        for (j, artist) in provider_library::Library::home_artist_credits(t).into_iter().enumerate() {
            let Some(label) = artist["name"].as_str().filter(|n| !n.trim().is_empty()).map(str::to_owned) else {
                continue;
            };
            if j > 0 {
                credits = credits.child(hei(12.5, FontWeight::NORMAL).line_height(px(18.)).text_color(k.mute).child("/"));
            }
            let id = format!("disc-credit-{ix}-{j}");
            let (cs, chv) = hover(format!("se-hv-{id}"), &e.mo, w, cx);
            let el = div()
                .id(SharedString::from(id.clone()))
                .role(Role::Button)
                .aria_label(label.clone())
                .focusable()
                .tab_index(0)
                .cursor_pointer()
                .min_w_0()
                .focus_visible(|d| d.underline())
                .on_hover(track_hover(&cs))
                .on_click(cx.listener(move |s, _, _, cx| {
                    cx.stop_propagation();
                    s.open_chart_artist(artist.clone(), cx)
                }))
                .child(hei(12.5, FontWeight::NORMAL).line_height(px(18.)).text_color(mix(k.mute, tn.accent, chv)).truncate().child(label));
            credits = credits.child(audit(&id, el));
        }
        let index = {
            let idle = if current { 1. } else { 1. - hv };
            div()
                .relative()
                .w(px(30.))
                .h(px(20.))
                .flex_shrink_0()
                .child(
                    figure(14., FontWeight::SEMIBOLD)
                        .absolute()
                        .left_0()
                        .top(px(2.))
                        .text_color(if current { tn.accent } else { k.mute })
                        .opacity(idle)
                        .child(format!("{:02}", ix + 1)),
                )
                .when(!current, |d| d.child(div().absolute().left(px(1.)).top(px(3.)).opacity(hv).child(posed(play_mark(tn.accent, 14.), 0.7 + 0.3 * hv, 0., 0.))))
        };
        let art = div()
            .size(px(46.))
            .flex_shrink_0()
            .rounded(twilight_ui::nova::rad(12.))
            .overflow_hidden()
            .bg(tn.wash)
            .when_some(display_cover(self, t), |d, u| {
                d.child(img(twilight_ui::resolve_image_source(&u)).size_full().rounded(twilight_ui::nova::rad(12.)).object_fit(ObjectFit::Cover))
            });
        let wash = if current { 1. } else { hv };
        let el = div()
            .id(SharedString::from(key.clone()))
            .role(Role::Button)
            .aria_label(format!("播放 {title}"))
            .focusable()
            .tab_index(0)
            .focus_visible(|d| d.border_2().border_color(tn.accent))
            .w(px(width))
            .h(px(twilight_ui::nova::row(66.)))
            .px(px(12.))
            .rounded(twilight_ui::nova::rad(18.))
            .flex()
            .items_center()
            .gap(px(14.))
            .cursor_pointer()
            .bg(Hsla { a: tn.wash.a * wash, ..tn.wash })
            .on_hover(track_hover(&state))
            .on_click(cx.listener(move |s, _, _, cx| s.play(main, ix, false, cx)))
            .child(index)
            .child(posed(art, 1. + 0.04 * hv, 0., 0.))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(hei(15., FontWeight::MEDIUM).line_height(px(22.)).text_color(if current { tn.accent } else { k.ink }).truncate().child(title))
                    .child(credits),
            )
            .child(
                figure(12.5, FontWeight::MEDIUM)
                    .text_color(k.mute)
                    .flex_shrink_0()
                    .child(if dur > 0. { clock_text(dur) } else { "—".into() }),
            );
        let order = ix as f32;
        rise(audit(&key, el), b.out(0.12 + order * 0.045, 0.9), 16.)
    }

    // -----------------------------------------------------------------------------------------
    // Playlists
    // -----------------------------------------------------------------------------------------

    fn echo_playlists(&self, e: &Echo, scope: &DiscoveryContext, cw: f32, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = &e.k;
        let tn = &e.tn;
        let (b, probe, _) = seen("se-seen-playlists", &e.mo, false, w, cx);
        let all = &self.home.playlists;
        let more = scope
            .supports("fetchDiscoveryPlaylists")
            .then(|| link(e, "disc-open-discover", "发现更多", Box::new(cx.listener(|s, _, _, _| (s.signal)(Signal::Discovery))), w, cx));
        let aside = (!all.is_empty()).then(|| format!("为你挑了 {} 份", all.len()));
        let head = heading(e, &b, (1, tn.b), "推荐歌单", aside, more);
        let gap = 24.;
        let cols = (((cw + gap) / (twilight_ui::nova::tile(172.) + gap)).floor() as usize).clamp(2, 7);
        let side = ((cw - gap * (cols - 1) as f32) / cols as f32).floor();
        let open_state = w.use_keyed_state("se-playlists-open", cx, |_, _| false);
        let open = *open_state.read(cx);
        let cap = cols * 2;
        let shown = if open { all.len() } else { all.len().min(cap) };
        let mut body = col().w_full().gap(px(36.)).mt(px(24.));
        if all.is_empty() {
            body = body.child(hei(14., FontWeight::MEDIUM).text_color(k.mute).child("暂时没有推荐歌单，稍后再来看看"));
        }
        for (r, part) in all[..shown].chunks(cols).enumerate() {
            let mut line = div().w_full().flex().items_start().gap(px(gap));
            for (c, v) in part.iter().enumerate() {
                let order = (r.min(2) * cols + c) as f32;
                line = line.child(self.echo_playlist(e, v, side, b.out(0.14 + order * 0.05, 0.95), w, cx));
            }
            body = body.child(line);
        }
        if all.len() > cap {
            let label = if open { "收起".to_string() } else { format!("展开全部 {} 份", all.len()) };
            let toggle = {
                let state = open_state.clone();
                Box::new(move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
                    state.update(cx, |v, _| *v = !*v);
                    w.refresh();
                }) as Listener
            };
            let (hs, hv) = hover("se-hv-playlists-open", &e.mo, w, cx);
            let btn = div()
                .id("se-playlists-open")
                .role(Role::Button)
                .aria_label(label.clone())
                .focusable()
                .tab_index(0)
                .h(px(40.))
                .px(px(20.))
                .rounded_full()
                .flex()
                .items_center()
                .gap(px(10.))
                .cursor_pointer()
                .border_1()
                .border_color(mix(k.hair, tn.accent, hv))
                .on_hover(track_hover(&hs))
                .on_click(move |ev, w, cx| toggle(ev, w, cx))
                .child(dots_mark(mix(k.mute, tn.accent, hv), 14.))
                .child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).text_color(mix(k.ink, tn.accent, hv)).child(label));
            body = body.child(div().w_full().flex().justify_center().child(rise(btn, b.out(0.5, 0.9), 12.)));
        }
        div().relative().w_full().child(probe).child(head).child(body).into_any_element()
    }

    /// A playlist as a cover on a plate in its own colour. On hover the cover lifts off the
    /// plate up and to the left, like a print lifted from its block.
    pub(super) fn echo_playlist(&self, e: &Echo, v: &Value, side: f32, k_in: f32, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = &e.k;
        let tn = &e.tn;
        let key = format!("disc-card-{}", id(v));
        let (state, hv) = hover(format!("se-hv-{key}"), &e.mo, w, cx);
        let url = cover_for(self, v, side, w);
        let hue = url.as_deref().and_then(|u| cover_info(u, w, cx).ok()).and_then(|i| i.hues.first().copied()).unwrap_or(e.hues[0]);
        let plate = at(hue, if k.dark { 0.66 } else { 0.62 } + if sunny(hue) { 0.1 } else { 0. }, 0.13);
        let name = string(v, "name");
        let plays = v["playCount"].as_u64().unwrap_or_default();
        let mut meta = if plays > 0 { format!("{}次播放", count(plays)) } else { format!("{} 首", v["trackCount"].as_u64().unwrap_or_default()) };
        if let Some(creator) = v["creatorName"].as_str().filter(|s| !s.is_empty()) {
            meta = format!("{meta} · {creator}")
        }
        let radius = 18.;
        let lift = 9. * hv;
        let art = div()
            .relative()
            .size(px(side))
            .child(div().absolute().inset_0().rounded(px(radius)).bg(plate).opacity(hv.max(0.)))
            .child(posed(
                div()
                    .size(px(side))
                    .rounded(px(radius))
                    .overflow_hidden()
                    .bg(tn.wash)
                    .when_some(url, |d, u| d.child(img(twilight_ui::resolve_image_source(&u)).size_full().rounded(px(radius)).object_fit(ObjectFit::Cover))),
                1.,
                -lift,
                -lift,
            ));
        let card = v.clone();
        let el = col()
            .id(SharedString::from(key.clone()))
            .role(Role::Button)
            .aria_label(name.clone())
            .focusable()
            .tab_index(0)
            .focus_visible(|d| d.border_2().border_color(tn.accent))
            .w(px(side))
            .flex_shrink_0()
            .cursor_pointer()
            .on_hover(track_hover(&state))
            .on_click(cx.listener(move |s, _, _, cx| s.show_detail(card.clone(), None, cx)))
            .child(art)
            .child(
                hei(15., FontWeight::MEDIUM)
                    .line_height(px(22.))
                    .mt(px(14.))
                    .text_color(mix(k.ink, tn.accent, hv * 0.8))
                    .line_clamp(2)
                    .child(name),
            )
            .child(hei(12., FontWeight::MEDIUM).line_height(px(18.)).mt(px(4.)).text_color(k.mute).truncate().child(meta));
        rise(audit(&key, el), k_in, 20.)
    }

    // -----------------------------------------------------------------------------------------
    // Charts
    // -----------------------------------------------------------------------------------------

    fn echo_rankings(&self, e: &Echo, cw: f32, w: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.scope.as_ref().is_none_or(|c| c.active.as_ref().is_none_or(|a| a.id != "ncm") || !c.supports("fetchToplists")) {
            return None;
        }
        let k = &e.k;
        let tn = &e.tn;
        let (b, probe, _) = seen("se-seen-charts", &e.mo, self.ranks.refreshing, w, cx);
        let all = &self.home.charts;
        let mut featured = all.iter().collect::<Vec<_>>();
        if !self.ranks.expanded {
            let ids = ["19723756", "3779629", "2884035", "3778678"];
            featured.sort_by_key(|v| ids.iter().position(|s| *s == id(v)).unwrap_or(if v["featured"] == true { 4 } else { 5 }));
            featured.truncate(4);
        }

        // Reload, a round arrow that turns while the charts refresh, and the expand link.
        let refreshing = self.ranks.refreshing;
        let (rs, rhv) = hover("se-hv-charts-reload", &e.mo, w, cx);
        let spin = if refreshing && e.mo.on {
            e.mo.want.set(true);
            e.mo.clock * 6.
        } else {
            0.
        };
        let reload = div()
            .id("disc-charts-reload")
            .role(Role::Button)
            .aria_label("刷新排行榜")
            .focusable()
            .tab_index(0)
            .size(px(34.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .border_1()
            .border_color(mix(k.hair, tn.accent, rhv))
            .on_hover(track_hover(&rs))
            .on_click(cx.listener(|s, _, _, cx| {
                cx.stop_propagation();
                if !s.ranks.refreshing {
                    s.refresh_charts(cx)
                }
            }))
            .child(reload_mark(mix(k.mute, tn.accent, rhv.max(if refreshing { 1. } else { 0. })), 14., -1.2 + spin + rhv * 0.6));
        let mut controls = div().flex().items_center().gap(px(14.)).child(audit("disc-charts-reload", reload));
        if all.len() > 4 {
            let label = if self.ranks.expanded { "收起榜单" } else { "全部榜单" };
            controls = controls.child(link(
                e,
                "disc-charts-expand",
                label,
                Box::new(cx.listener(|s, _, _, cx| {
                    s.ranks.expanded = !s.ranks.expanded;
                    cx.notify()
                })),
                w,
                cx,
            ));
        }
        let head = heading(e, &b, (2, tn.c), "排行榜", Some("此刻正在流行的声音".into()), Some(controls.into_any_element()));
        let mut body = col().w_full().gap(px(20.)).mt(px(24.));
        if let Some(err) = &self.home.chart_error {
            body = body.child(hei(14., FontWeight::MEDIUM).text_color(k.mute).child(err.clone()));
        }
        if featured.is_empty() {
            body = body.child(
                hei(14., FontWeight::MEDIUM)
                    .text_color(k.mute)
                    .child(if self.loading { "正在加载排行榜" } else { "暂时没有榜单，稍后再来看看。" }),
            );
        }
        let cols = if cw <= 460. {
            1
        } else if cw <= 800. {
            2
        } else {
            4
        };
        let gap = 20.;
        let side = ((cw - (cols - 1) as f32 * gap) / cols as f32).floor();
        for (r, part) in featured.chunks(cols).enumerate() {
            let mut line = div().w_full().flex().items_start().gap(px(gap));
            for (c, v) in part.iter().enumerate() {
                let order = (r.min(2) * cols + c) as f32;
                line = line.child(self.echo_chart(e, v, side, b.out(0.14 + order * 0.06, 0.95), w, cx));
            }
            body = body.child(line);
        }
        Some(div().relative().w_full().child(probe).child(head).child(body).into_any_element())
    }

    fn echo_chart(&self, e: &Echo, v: &Value, width: f32, k_in: f32, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = &e.k;
        let key = format!("disc-chart-{}", id(v));
        let (state, hv) = hover(format!("se-hv-{key}"), &e.mo, w, cx);
        let url = display_cover(self, v);
        let hue = url.as_deref().and_then(|u| cover_info(u, w, cx).ok()).and_then(|i| i.hues.first().copied()).unwrap_or(e.hues[0]);
        let lift = if sunny(hue) { 0.06 } else { 0. };
        let band = if k.dark { at(hue, 0.32, 0.07) } else { at(hue, 0.91, 0.055) };
        let body = if k.dark { at(hue, 0.235, 0.035) } else { at(hue, 0.968, 0.02) };
        let band_ink = if k.dark { at(hue, 0.96, 0.015) } else { at(hue, 0.26, 0.05) };
        let accent = if k.dark { at(hue, 0.78 + lift * 0.5, 0.13) } else { at(hue, 0.55 + lift, 0.15) };
        let c1 = v.clone();
        let c2 = v.clone();
        let header = div()
            .id(SharedString::from(key.clone()))
            .role(Role::Button)
            .aria_label(string(v, "name"))
            .focusable()
            .tab_index(0)
            .focus_visible(|d| d.border_2().border_color(accent))
            .relative()
            .w_full()
            .p(px(18.))
            .flex()
            .items_center()
            .gap(px(14.))
            .cursor_pointer()
            .rounded_tl(twilight_ui::nova::rad(24.))
            .rounded_tr(twilight_ui::nova::rad(24.))
            .bg(mix(band, if k.dark { at(hue, 0.38, 0.085) } else { at(hue, 0.87, 0.075) }, hv))
            .on_hover(track_hover(&state))
            .on_click(cx.listener(move |s, _, w, cx| s.open_chart(c1.clone(), false, w, cx)))
            .child(posed(
                div()
                    .size(px(64.))
                    .flex_shrink_0()
                    .rounded(twilight_ui::nova::rad(14.))
                    .overflow_hidden()
                    .bg(accent.opacity(0.2))
                    .when_some(url, |d, u| d.child(img(twilight_ui::resolve_image_source(&u)).size_full().rounded(twilight_ui::nova::rad(14.)).object_fit(ObjectFit::Cover))),
                1. + 0.05 * hv,
                0.,
                -2. * hv,
            ))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(hei(17., FontWeight::BOLD).line_height(px(24.)).text_color(band_ink).truncate().child(string(v, "name")))
                    .child(hei(12., FontWeight::MEDIUM).line_height(px(18.)).text_color(band_ink.opacity(0.62)).truncate().child(updated(v))),
            )
            .child(div().absolute().right(px(16.)).top(px(16.)).child(posed(arrow(band_ink.opacity(0.4 + 0.6 * hv), 1.4).w(px(16.)).h(px(10.)), 1., 3. * hv, 0.)));
        let mut list = col().w_full().px(px(18.)).pt(px(10.)).pb(px(4.));
        if let Some(songs) = v["previewTracks"].as_array().filter(|v| !v.is_empty()) {
            for (j, t) in songs.iter().take(3).enumerate() {
                list = list.child(
                    div()
                        .w_full()
                        .h(px(54.))
                        .flex()
                        .items_center()
                        .gap(px(14.))
                        .child(
                            figure(26., FontWeight::BOLD)
                                .w(px(30.))
                                .flex_shrink_0()
                                .text_color(if j == 0 { accent } else { k.mute.opacity(0.7) })
                                .child(format!("{}", j + 1)),
                        )
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .child(hei(14., FontWeight::MEDIUM).line_height(px(20.)).text_color(k.ink).truncate().child(string(t, "title")))
                                .child(hei(12., FontWeight::NORMAL).line_height(px(17.)).text_color(k.mute).truncate().child(string(t, "artist"))),
                        ),
                );
            }
        } else {
            list = list.child(
                hei(13., FontWeight::MEDIUM)
                    .line_height(px(20.))
                    .py(px(12.))
                    .text_color(k.mute)
                    .line_clamp(3)
                    .child(v["description"].as_str().unwrap_or("打开榜单，发现更多好音乐。").to_owned()),
            );
        }
        let play_key = format!("{key}-play");
        let (ps, phv) = hover(format!("se-hv-{play_key}"), &e.mo, w, cx);
        let play = div()
            .id(SharedString::from(play_key.clone()))
            .role(Role::Button)
            .aria_label("播放榜单")
            .focusable()
            .tab_index(0)
            .h(px(32.))
            .pl(px(12.))
            .pr(px(14.))
            .rounded_full()
            .flex()
            .items_center()
            .gap(px(7.))
            .cursor_pointer()
            .bg(accent.opacity(0.12 + 0.88 * phv))
            .on_hover(track_hover(&ps))
            .on_click(cx.listener(move |s, _, w, cx| {
                cx.stop_propagation();
                s.open_chart(c2.clone(), true, w, cx)
            }))
            .child(play_mark(mix(accent, if k.dark { at(hue, 0.2, 0.04) } else { hex(0xfbfbfa) }, phv), 10.))
            .child(
                hei(12., FontWeight::BOLD)
                    .line_height(px(18.))
                    .text_color(mix(accent, if k.dark { at(hue, 0.2, 0.04) } else { hex(0xfbfbfa) }, phv))
                    .child("播放榜单"),
            );
        let foot = div()
            .w_full()
            .px(px(18.))
            .pt(px(8.))
            .pb(px(16.))
            .flex()
            .items_center()
            .justify_between()
            .child(figure(12., FontWeight::MEDIUM).text_color(k.mute).child(format!("{} 首", v["trackCount"].as_u64().unwrap_or_default())))
            .child(audit(&play_key, play));
        let el = col()
            .w(px(width))
            .flex_shrink_0()
            .rounded(twilight_ui::nova::rad(24.))
            .overflow_hidden()
            .bg(body)
            .child(audit(&key, header))
            .child(list)
            .child(foot);
        rise(el, k_in, 20.)
    }
}

/// Last update of a chart, as its own label or a date.
fn updated(v: &Value) -> String {
    if let Some(s) = v["updateFrequency"].as_str().filter(|s| !s.is_empty()) {
        return s.to_owned();
    }
    v["updatedAt"]
        .as_i64()
        .and_then(chrono::DateTime::<chrono::Utc>::from_timestamp_millis)
        .map(|t| {
            let t = t.with_timezone(&Local);
            format!("{}月{}日更新", t.month(), t.day())
        })
        .unwrap_or_else(|| "网易云音乐".into())
}

fn footer(e: &Echo, provider: &str) -> AnyElement {
    div()
        .mt(px(twilight_ui::nova::space(112.)))
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(12.))
        .child(dots_mark(e.tn.accent, 22.))
        .child(
            hei(12., FontWeight::MEDIUM)
                .line_height(px(18.))
                .text_color(e.k.mute)
                .child(if provider.is_empty() { "暮光回响".to_string() } else { joined("推荐内容来自", provider) }),
        )
        .into_any_element()
}

/// Joins Chinese copy and a name, with a space only where Latin meets Latin, so "登录网易云音乐"
/// and "登录 Spotify" both read naturally.
pub(super) fn joined(a: &str, b: &str) -> String {
    let latin = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    if latin(a.chars().last()) || latin(b.chars().next()) { format!("{a} {b}") } else { format!("{a}{b}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: Hsla, b: Hsla) -> f32 {
        (to_lab(a)[0] - to_lab(b)[0]).abs()
    }

    #[test]
    fn fields_keep_type_and_dots_readable_for_every_hue() {
        for deg in (0..360).step_by(15) {
            let h = rotate([0.6, 0.14, 0.], deg as f32);
            for dark in [false, true] {
                let f = field(hue_set(&[h], h), dark);
                assert!(contrast(f.text, f.bg) > 0.5, "text on field, hue {deg}, dark {dark}");
                assert!(contrast(f.ink, f.bg) > 0.2, "dots on field, hue {deg}, dark {dark}");
                assert!(contrast(f.pill, f.on_pill) > 0.5, "pill label, hue {deg}, dark {dark}");
            }
        }
    }

    #[test]
    fn yellow_covers_turn_the_field_pale_on_a_light_page_only() {
        let yellow = rotate([0.8, 0.14, 0.], 95.);
        assert!(sunny(yellow));
        let f = field([yellow, yellow, yellow], false);
        assert!(f.light && to_lab(f.bg)[0] > 0.85);
        let f = field([yellow, yellow, yellow], true);
        assert!(!f.light && to_lab(f.bg)[0] < 0.4);
        // A blue among them takes the field instead.
        let blue = rotate([0.6, 0.14, 0.], 260.);
        let f = field([yellow, blue, yellow], false);
        assert!(!f.light);
    }

    #[test]
    fn provider_colours_parse_short_and_long() {
        assert!(parse_hex("#e60026").is_some());
        assert!(parse_hex("fc3").is_some());
        assert!(parse_hex("#12").is_none());
        let a: gpui::Rgba = parse_hex("#ffcc33").unwrap().into();
        let b: gpui::Rgba = parse_hex("#fc3").unwrap().into();
        assert!((a.r - b.r).abs() < 1e-3 && (a.g - b.g).abs() < 1e-3 && (a.b - b.b).abs() < 1e-3);
    }
}
