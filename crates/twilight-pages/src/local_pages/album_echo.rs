//! Echo album page: one album, in the language of the Echo home and song list.
//!
//! The page opens on a band of the cover's own colour, edge to edge with straight sides rather
//! than another rounded stage. On the left sits the cover with its record half out of the
//! sleeve. The record's grooves are cut into one band per song, each as wide as the song is
//! long, and the song that is playing is tinted. While the album plays the record slides
//! further out and turns, and a tonearm swings in and follows the album from the rim towards
//! the label. On the right are the album's type and date, its title, the artist, figures that
//! count up, the genres and the actions. Behind them the cover is printed as a halftone in the
//! band's ink, thinning towards the words and swelling while music plays. Along the foot of the
//! band the album runs as a ribbon, one segment per song, which can be pointed at and played.
//!
//! Below, on the page's own paper, sit the liner notes and the rating, then the songs in the
//! Echo song list's rows without their covers.
//!
//! Every id, focus handle, keyboard gesture and audit record of the classic album page is kept,
//! so locate, selection, the rating dialogs and the probes keep working. Motion is derived from
//! time during render, and frames are only requested while something moves.

use super::LocalPagesView;
use super::catalog_table::{Gesture, control_raw};
use super::echo_kit::*;
use super::library_css as css;
use super::shelf_echo::{menu_panel, plus_mark};
use super::song_echo::{Cols, ENTER_END, Kit, Paint, REVEAL_ROWS, echo_row, row_h, solid_wash};
use super::types::*;
use crate::album_rating::{AlbumRatingAction, AlbumRatingIntent, concise_album_with_genres_for, credit_line, duration_label_for};
use crate::home_text::TrackedText;
use gpui::prelude::*;
use gpui::{
    Anchor, AnyElement, App, BoxShadow, Bounds, ClickEvent, Context, Div, FocusHandle, FontWeight, Hsla, Role, SharedString, Stateful,
    Window, anchored, canvas, deferred, div, fill, point, px, relative, size,
};
use std::cell::Cell;
use std::f32::consts::{PI, TAU};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;
use twilight_core::twilight_db::album_browse::metadata::date_label;
use twilight_theme::ThemeIconSlot;
use twilight_ui::{ActiveLocaleState, ActiveThemeState, BohrInput, ThemeIcon, UiLocale, l};

/// Albums longer than this keep plain grooves and no ribbon; the bands would be hairlines.
const BAND_LIMIT: usize = 120;

type Screens = (Option<Rc<Screen>>, Option<Rc<Screen>>, f32);
pub(super) type Rows = Arc<Vec<(usize, Arc<LibraryTrackItem>)>>;

/// What a song list's header carries besides its count: the heading, the search hint, the
/// filter menu and, when probes look for it, the search field's audit id.
pub(super) struct Tools {
    pub(super) label: AnyElement,
    pub(super) placeholder: &'static str,
    pub(super) filters: AnyElement,
    pub(super) audit: Option<&'static str>,
    /// When the header rises in, in seconds after the page's entrance.
    pub(super) at: f32,
}

/// One song as the record and the ribbon draw it.
#[derive(Clone)]
struct Band {
    id: String,
    index: usize,
    title: String,
    secs: f64,
}

/// The record's turn; it spins up when the album plays and coasts to a stop.
struct Spin {
    angle: f32,
    speed: f32,
    at: Instant,
}

struct ListRun {
    key: String,
    at: Instant,
    delay: f32,
}

/// Colours and measures one frame of the page shares.
#[derive(Clone, Copy)]
pub(super) struct Look {
    pub(super) k: Kit,
    pub(super) tn: Tone,
    pub(super) f: Field,
    pub(super) locale: UiLocale,
    pub(super) cw: f32,
    pub(super) wide: bool,
}

/// What the band knows about playback.
#[derive(Clone, Copy)]
struct Play {
    /// The playing song's place on the ribbon, when it is one of this album's.
    now: Option<usize>,
    /// Music is playing and it is this album's.
    live: bool,
    /// Seconds into the playing song, and how far through it.
    pos: f64,
    progress: f32,
    /// How far through the whole album, 0 to 1.
    trip: f32,
}

/// A control with the classic page's id, focus handle (`{id}-kbd`), keys and audit record.
fn press(id: &'static str, enabled: bool, action: LocalPagesAction, bus: &LocalPagesActions, w: &mut Window, cx: &mut App) -> Stateful<Div> {
    let el = div().on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(id.to_string(), b, cx)).id(id);
    if !enabled {
        return el.opacity(0.42);
    }
    let fh = w.use_keyed_state(format!("{id}-kbd"), cx, |_, cx| cx.focus_handle()).read(cx).clone();
    let key_bus = bus.clone();
    let key_action = action.clone();
    let bus = bus.clone();
    el.track_focus(&fh)
        .tab_stop(true)
        .cursor_pointer()
        .on_key_down(move |e, _, cx| {
            if matches!(e.keystroke.key.as_str(), "enter" | "space" | " ") {
                if !e.is_held {
                    key_bus.dispatch(&key_action);
                }
                cx.stop_propagation();
            }
        })
        .on_click(move |e, _, _| {
            // Enter and Space are handled on key down; skip the click GPUI synthesizes on key up.
            if !matches!(e, ClickEvent::Keyboard(_)) {
                bus.dispatch(&action);
            }
        })
}

/// How far through the album the playing song has got, 0 to 1.
fn album_trip(bands: &[Band], now: Option<usize>, progress: f32) -> f32 {
    let total: f64 = bands.iter().map(|b| b.secs).sum();
    match now {
        Some(i) if total > 0. => {
            let before: f64 = bands[..i].iter().map(|b| b.secs).sum();
            ((before + bands[i].secs * progress as f64) / total).clamp(0., 1.) as f32
        }
        _ => 0.,
    }
}

/// "48 分钟" or "1.2 小时", with the unit fixed by the final value so a count-up never switches.
fn time_parts(total_min: f64, shown_min: f64, en: bool) -> (String, &'static str) {
    if total_min < 60. {
        (format!("{}", shown_min.round().max(0.) as u64), if en { "min" } else { "分钟" })
    } else {
        (format!("{:.1}", shown_min / 60.), if en { "h" } else { "小时" })
    }
}

impl LocalPagesView {
    pub(super) fn render_album_echo(&self, album: &AlbumSummaryItem, search_focus: FocusHandle, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let k = Kit::new(w, cx);
        let enabled = self.catalog_motion_ms > 120 && self.home_visual_frame.is_none() && !self.album_unmounted;
        let mo = Mo::entrance(SharedString::from(format!("album-echo-entrance-{}", album.id)), enabled, w, cx);
        if mo.on && mo.enter < ENTER_END + 0.6 {
            mo.want.set(true);
        }

        let cover = album.cover_url.clone().filter(|s| !s.trim().is_empty());
        let (hues, screens) = self.album_hues(cover.as_deref(), &k, &mo, w, cx);
        let tn = tone(hues, k.page, k.dark);
        let f = color_field(hues, k.dark);

        let width_state = w.use_keyed_state("album-content-width", cx, |_, _| None::<f32>);
        let scrollbar = if self.album_root_removed { 0. } else { 10. };
        let host_w = (width_state.read(cx).unwrap_or(w.viewport_size().width.as_f32()) - scrollbar).max(0.);
        let side = twilight_ui::nova::margin((host_w * 0.042).clamp(24., 64.));
        let cw = (host_w.min(twilight_ui::nova::column(1440.)) - side * 2.).max(280.);
        let lk = Look { k, tn, f, locale, cw, wide: cw >= 820. };

        // Rows: the album's member query when there is one, otherwise the filtered model.
        let query = self.model.search_query.trim().to_lowercase();
        let local = self.library_rows.is_none().then(|| self.filtered_tracks(&query, w, cx));
        let total = self.library_rows.as_ref().map_or_else(|| local.as_ref().map_or(0, |v| v.len()), |s| s.total);
        let narrowed = !query.is_empty() || self.model.album_view.filters.count() > 0;
        let bands = self.album_bands(album, local.as_ref(), total, narrowed, w, cx);

        // Playback.
        let active = self.model.active_track_id.clone();
        let now = active.as_ref().and_then(|id| bands.iter().position(|b| &b.id == id));
        let ours = now.is_some()
            || active.as_ref().is_some_and(|id| {
                self.model.featured_track().is_some_and(|t| &t.id == id && !album.title.is_empty() && t.album == album.title)
            });
        let is_playing = self.model.playback.is_playing && active.is_some();
        let pause_k = glide("album-echo-pause", if is_playing { 1. } else { 0. }, 0.36, &mo, w, cx);
        let pos = self.list_position(active.as_deref().unwrap_or(""), &mo, w, cx);
        let dur = self.model.playback.duration_sec;
        let progress = if dur > 0. { (pos / dur).clamp(0., 1.) as f32 } else { 0. };
        let play = Play { now, live: is_playing && ours, pos, progress, trip: album_trip(&bands, now, progress) };

        let scroll = self.table_scroll.0.borrow().base_handle.clone();
        if let Some(panel) = &self.people_search {
            panel.update(cx, |panel, _| panel.host_scroll = scroll.clone());
        }
        let band_live = -scroll.offset().y.as_f32() < 900.;

        let band = self.album_band(album, &lk, &mo, &screens, &bands, play, total, narrowed, band_live, side, w, cx);
        let message = self.model.album_action_message.clone().filter(|_| self.model.album_action_error).map(|m| {
            div()
                .mt(px(twilight_ui::nova::space(28.)))
                .flex()
                .items_center()
                .gap(px(10.))
                .child(div().size(px(7.)).rounded_full().bg(tn.accent).flex_shrink_0())
                .child(hei(13.5, FontWeight::MEDIUM).text_color(k.soft).child(m))
        });
        let liner = self.album_liner(album, &lk, &mo, w, cx);

        // The songs.
        let list_key = format!("{}|{query}|{:?}", album.id, self.model.album_view);
        let run = {
            let key = list_key.clone();
            w.use_keyed_state("album-echo-list-run", cx, move |_, _| ListRun { key, at: Instant::now(), delay: 1.1 })
        };
        let (list_t, list_delay) = run.update(cx, |r, _| {
            if r.key != list_key {
                r.key = list_key.clone();
                r.at = Instant::now();
                r.delay = 0.;
            }
            (r.at.elapsed().as_secs_f32(), r.delay)
        });
        let list_t = if mo.on && twilight_ui::nova::entrance() { list_t * twilight_ui::nova::pace() } else { 100. };
        if list_t < list_delay + 0.8 + REVEAL_ROWS as f32 * 0.028 {
            mo.want.set(true);
        }
        let selecting = self.selection.selected_count() > 0;
        let check_k = glide("album-echo-check", if selecting { 1. } else { 0. }, 0.4, &mo, w, cx);
        let cols = Cols { album: false, quality: cw >= 900., narrow: cw < 600., cover: false };
        let tools = Tools {
            label: TrackedText::new("album-tracks-heading-text", l(locale, "歌曲", "Tracks")).into_any_element(),
            placeholder: l(locale, "搜索本专辑歌曲", "Search tracks in this album"),
            filters: super::album_detail::echo_filters(self, &album.id, k.dark, w, cx),
            audit: None,
            at: 0.85,
        };
        let head = self.tracks_head(&lk, &mo, total, tools, search_focus, w, cx);
        let people = self.people_search.clone().filter(|_| !self.model.search_query.trim().is_empty()).map(|p| {
            let host = div().mt(px(twilight_ui::nova::space(12.))).w_full().child(p);
            if twilight_ui::native_style_scope::current(w, cx).is_some() {
                return host.into_any_element();
            }
            let theme = ActiveThemeState::for_window(w, cx).cloned().unwrap_or_default();
            twilight_ui::native_style_scope::scope(host, css::semantic("div", &["song-echo"]))
                .paint_self(false)
                .document(super::collection_grid::css::document(&theme))
                .into_any_element()
        });
        let bar = selecting.then(|| self.list_selection(&k, &tn, &mo, locale, w, cx));
        let heading = (total > 0).then(|| self.list_heading(&k, &tn, cols, check_k, total, locale));
        let body = if total == 0 {
            self.list_empty(&k, &tn, &mo, true, locale, w, cx)
        } else {
            let paint = Paint {
                k,
                tn,
                locale,
                on: mo.on,
                clock: mo.clock,
                vh: mo.vh,
                list_t,
                list_delay,
                cols,
                selecting,
                check_k,
                active: active.clone(),
                playing: is_playing,
                pause_k,
                progress,
            };
            self.album_rows(paint, local, total, cx)
        };
        let unmounted = self.album_unmounted;
        let tracks = div()
            .mt(px(twilight_ui::nova::space(64.)))
            .w_full()
            .flex()
            .flex_col()
            .child(head)
            .when_some(people, |d, p| d.child(p))
            .when_some(bar, |d, b| d.child(div().mt(px(twilight_ui::nova::space(14.))).child(b)))
            .when_some(heading, |d, h| d.child(div().mt(px(twilight_ui::nova::space(14.))).child(h)))
            .child(div().mt(px(6.)).w_full().flex().flex_col().child(body))
            .on_children_prepainted(move |bounds, _, cx| {
                if unmounted && let Some(first) = bounds.first().copied() {
                    let last = bounds.last().copied().unwrap_or(first);
                    let whole = Bounds::new(first.origin, size(first.size.width.max(last.size.width), last.bottom() - first.origin.y));
                    twilight_ui::audit::record("album-departure-tracks".into(), vec![whole], cx);
                }
            });

        let column = div()
            .w_full()
            .max_w(px(twilight_ui::nova::column(1440.)))
            .mx_auto()
            .px(px(side))
            .pb(px(136.))
            .flex()
            .flex_col()
            .text_color(k.ink)
            .when_some(message, |d, m| d.child(m))
            .child(liner)
            .child(tracks);
        let page = css::surface(
            div()
                .id("album-detail-scroll")
                .track_scroll(&scroll)
                .overflow_y_scroll()
                .overflow_x_hidden()
                .size_full()
                .bg(twilight_ui::nova::page_paper(k.page, w, cx))
                .font_family(twilight_ui::nova::hei())
                .child(band)
                .child(column),
            "div",
            &["song-echo", "album-echo"],
        );
        let page = page.observe_layout(move |size, w, cx| {
            let changed = width_state.update(cx, |old, _| {
                let changed = old.is_none_or(|width| (width - size.width).abs() > 0.01);
                *old = Some(size.width);
                changed
            });
            if changed {
                w.request_layout_retry();
            }
        });
        let near = scroll.bounds().contains(&w.mouse_position()) && w.mouse_position().x > scroll.bounds().right() - px(18.);
        let host = div().relative().size_full().child(page).when(!self.album_root_removed, |d| {
            d.child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .bottom_0()
                    .w(px(10.))
                    .child(twilight_ui::OverlayScrollbar::from_scroll_handle("album-page-scrollbar", &scroll).near(near)),
            )
        });
        if mo.on && mo.want.get() {
            w.request_animation_frame();
        }
        super::catalog_table::locator(host, self, w, cx).into_any_element()
    }

    /// The cover's hues and halftone, crossfading when another album opens.
    fn album_hues(&self, url: Option<&str>, k: &Kit, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> ([[f32; 3]; 3], Screens) {
        let fallback = k.fallback;
        let plain = hue_set(&[], fallback);
        let target = match url {
            Some(url) => match cover_info(url, w, cx) {
                Ok(info) => Some((url.to_string(), hue_set(&info.hues, fallback), info.screen.clone().unwrap_or_else(spot_screen))),
                Err(()) => None,
            },
            None => Some((String::new(), plain, spot_screen())),
        };
        let on = mo.on;
        let state = w.use_keyed_state("album-echo-tone", cx, |_, _| ToneFade { key: None, from: plain, to: plain, at: Instant::now() });
        let (base, moving) = state.update(cx, |s, _| {
            let sample = |s: &ToneFade| blend_hues(s.from, s.to, cubic_io(s.at.elapsed().as_secs_f32() / TONE_SECS));
            if let Some((key, base, _)) = &target
                && s.key.as_deref() != Some(key.as_str())
            {
                s.from = if on && s.key.is_some() { sample(s) } else { *base };
                s.to = *base;
                s.key = Some(key.clone());
                s.at = Instant::now();
            }
            if !on {
                return (s.to, false);
            }
            (sample(s), s.at.elapsed().as_secs_f32() < TONE_SECS && s.from != s.to)
        });
        let screen_state = w.use_keyed_state("album-echo-screen", cx, |_, _| ScreenFade { key: None, from: None, to: None, at: Instant::now() });
        let screens = screen_state.update(cx, |s, _| {
            if let Some((key, _, screen)) = &target
                && s.key.as_deref() != Some(key.as_str())
            {
                s.from = if on && s.key.is_some() { s.to.clone() } else { None };
                s.to = Some(screen.clone());
                s.key = Some(key.clone());
                s.at = Instant::now();
            }
            let t = if on { (s.at.elapsed().as_secs_f32() / 0.8).min(1.) } else { 1. };
            (s.from.clone(), s.to.clone(), t)
        });
        if moving || (screens.0.is_some() && screens.2 < 1.) {
            mo.want.set(true);
        }
        (base, screens)
    }

    /// The album's songs in order, for the record's bands and the ribbon. Kept while a search
    /// or filter narrows the list, so the album keeps its shape.
    fn album_bands(&self, album: &AlbumSummaryItem, local: Option<&Rows>, total: usize, narrowed: bool, w: &mut Window, cx: &mut Context<Self>) -> Rc<Vec<Band>> {
        let state = w.use_keyed_state(SharedString::from(format!("album-echo-bands-{}", album.id)), cx, |_, _| None::<Rc<Vec<Band>>>);
        let kept = state.read(cx).clone();
        if narrowed || total == 0 || total > BAND_LIMIT {
            return kept.filter(|_| narrowed).unwrap_or_default();
        }
        let rows: Vec<Option<(usize, Arc<LibraryTrackItem>)>> = match local {
            Some(v) => v.iter().take(total).map(|(i, t)| Some((*i, t.clone()))).collect(),
            None => self.row_cache.peek(0..total),
        };
        if rows.iter().any(Option::is_none) {
            return kept.unwrap_or_default();
        }
        let fresh: Vec<Band> = rows
            .into_iter()
            .flatten()
            .map(|(index, t)| Band { id: t.id.clone(), index, title: t.title.clone(), secs: t.duration_sec.max(1.) })
            .collect();
        if let Some(kept) = kept.as_ref()
            && kept.len() == fresh.len()
            && kept.iter().zip(&fresh).all(|(a, b)| a.id == b.id && a.index == b.index && (a.secs - b.secs).abs() < 0.5)
        {
            return kept.clone();
        }
        let fresh = Rc::new(fresh);
        state.update(cx, |s, _| *s = Some(fresh.clone()));
        fresh
    }

    // -----------------------------------------------------------------------------------------
    // The band
    // -----------------------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn album_band(
        &self,
        album: &AlbumSummaryItem,
        lk: &Look,
        mo: &Mo,
        screens: &Screens,
        bands: &Rc<Vec<Band>>,
        play: Play,
        total: usize,
        narrowed: bool,
        live: bool,
        side: f32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let b = mo.beat(Some(mo.enter));
        let f = lk.f;
        // The look's cover scale grows the sleeve, kept clear of the words beside or below it.
        let s = twilight_ui::nova::tile(if lk.wide { (lk.cw * 0.22).clamp(220., 300.) } else { (lk.cw * 0.5).clamp(150., 236.) })
            .min(lk.cw * if lk.wide { 0.3 } else { 0.58 });
        let art_w = s * 1.68;
        let words_w = if lk.wide { (lk.cw - art_w - 56.).max(320.) } else { lk.cw };
        let art = self.album_art(album, lk, mo, s, bands, play, total, live, w, cx);
        let words = self.album_words(album, lk, mo, words_w, total, w, cx);
        let ribbon = self.album_ribbon(lk, mo, bands, play, !narrowed, w, cx);

        let swell = glide("album-echo-swell", if play.live { 1. } else { 0. }, 1.4, mo, w, cx);
        if mo.on && live && swell > 0.001 {
            mo.want.set(true);
        }
        let grow = b.lin(0.3, 2.);
        let clock = if mo.on { mo.loop_clock() } else { 0. };
        let dark = !f.light;
        let ink = mix(f.bg, f.ink, if f.light { 0.5 } else { 0.42 });
        let screens = screens.clone();
        let wide = lk.wide;
        let print = canvas(
            |_, _, _| (),
            move |bo, _, w, _| {
                let o = (bo.origin.x.as_f32(), bo.origin.y.as_f32());
                let (bw, bh) = (bo.size.width.as_f32(), bo.size.height.as_f32());
                print_field(w, o, bw * if wide { 0.52 } else { 0.34 }, bw, bh, &screens, grow, swell, clock, dark, ink);
            },
        )
        .absolute()
        .inset_0();

        let hero = if lk.wide {
            div().w_full().flex().items_center().gap(px(56.)).child(art).child(div().flex_1().min_w_0().child(words))
        } else {
            div().w_full().flex().flex_col().gap(px(34.)).child(art).child(words)
        };
        let column = div()
            .relative()
            .w_full()
            .max_w(px(twilight_ui::nova::column(1440.)))
            .mx_auto()
            .px(px(side))
            .pt(px(twilight_ui::nova::space(if lk.wide { 96. } else { 84. })))
            .pb(px(30.))
            .flex()
            .flex_col()
            .child(hero)
            .child(div().mt(px(twilight_ui::nova::space(if lk.wide { 52. } else { 40. }))).child(ribbon));
        div()
            .relative()
            .w_full()
            .overflow_hidden()
            .bg(f.bg)
            .text_color(f.text)
            .child(print)
            .child(column)
            .into_any_element()
    }

    /// The cover, its record and the tonearm.
    #[allow(clippy::too_many_arguments)]
    fn album_art(
        &self,
        album: &AlbumSummaryItem,
        lk: &Look,
        mo: &Mo,
        s: f32,
        bands: &Rc<Vec<Band>>,
        play: Play,
        total: usize,
        live: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let b = mo.beat(Some(mo.enter));
        let f = lk.f;
        let locale = lk.locale;
        let slide = glide("album-echo-slide", if play.live { 1. } else { 0. }, 1.1, mo, w, cx);
        let arm = glide("album-echo-arm", if play.live { 1. } else { 0. }, 1.6, mo, w, cx);
        let trip = glide("album-echo-trip", play.trip, 0.9, mo, w, cx);
        let out = b.out(0.45, 1.5);
        let arm_in = b.out(0.95, 1.2);
        let cover_k = b.out(0.05, 1.2);

        let on = mo.on;
        // The turn is ambient: paced by the look, and coasting to a stop when ambient motion is off.
        let spinning = play.live && on && twilight_ui::nova::ambient();
        let pace = twilight_ui::nova::pace();
        let spin = w.use_keyed_state("album-echo-spin", cx, |_, _| Spin { angle: 0.4, speed: 0., at: Instant::now() });
        let (angle, speed) = spin.update(cx, |sp, _| {
            let dt = sp.at.elapsed().as_secs_f32().min(0.1);
            sp.at = Instant::now();
            let target = if spinning { 1. } else { 0. };
            sp.speed += (target - sp.speed) * (dt * 2.4).min(1.);
            if !on {
                sp.speed = 0.;
            }
            sp.angle = (sp.angle + sp.speed * 2.3 * pace * dt) % TAU;
            (sp.angle, sp.speed)
        });
        if on && live && speed > 0.002 {
            mo.want.set(true);
        }

        // The record, behind the sleeve.
        let r = s * 0.46;
        let body = mix(f.bg, hex(0x0a0a0c), 0.84);
        let label = (f.pill, f.ink);
        let tint = f.pill;
        let hole = f.bg;
        let disc_bands = bands.clone();
        let now = play.now;
        let glow = if play.live { 1. } else { 0.55 };
        let record = canvas(
            |_, _, _| (),
            move |bo, _, w, _| {
                let o = (bo.origin.x.as_f32(), bo.origin.y.as_f32());
                let c = (s * 0.5 + s * (0.3 + 0.24 * slide) * out, s * 0.5);
                paint_record(w, o, c, r, angle, body, label, tint.opacity(0.32 * glow), &disc_bands, now, hole);
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size(px(s));

        // The sleeve, which also plays the album.
        let (cst, chv) = hover("album-echo-hv-cover", mo, w, cx);
        let enabled = total > 0;
        let chv = if enabled { chv } else { 0. };
        let (cover_action, cover_label, cover_pause) = match self.model.active_track_id.clone() {
            Some(id) if play.live || (play.now.is_some() && !self.model.playback.is_playing) => (
                LocalPagesAction::TogglePlayPauseHero(id),
                if play.live { l(locale, "暂停", "Pause") } else { l(locale, "继续播放", "Resume") },
                if play.live { 1. } else { 0. },
            ),
            _ => (LocalPagesAction::PlayAllTracks, l(locale, "播放全部", "Play all"), 0.),
        };
        let sleeve = super::folder_echo::jacket(&album.title, album.cover_url.as_deref(), s, lk.k.dark);
        let disc_d = 64.;
        let cover = press("album-echo-cover-play", enabled, cover_action, &self.actions, w, cx)
            .role(Role::Button)
            .aria_label(cover_label)
            .on_hover(track_hover(&cst))
            .absolute()
            .top_0()
            .left_0()
            .size(px(s))
            .rounded(twilight_ui::nova::rad(12.))
            .shadow(vec![BoxShadow {
                color: hex(0x000000).opacity(if f.light { 0.2 } else { 0.34 }),
                offset: point(px(10.), px(18.)),
                blur_radius: px(36.),
                spread_radius: px(-6.),
                inset: false,
            }])
            .child(sleeve)
            .child(div().absolute().inset_0().rounded(twilight_ui::nova::rad(12.)).bg(hex(0x000000).opacity(0.22 * chv)))
            .child(
                div().absolute().inset_0().flex().items_center().justify_center().child(posed(
                    div()
                        .size(px(disc_d))
                        .rounded_full()
                        .bg(f.pill.opacity(chv))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(play_pause_mark(f.on_pill.opacity(chv), 20., cover_pause)),
                    0.7 + 0.3 * chv,
                    0.,
                    0.,
                )),
            );
        let cover = posed(div().opacity(cover_k).child(cover), 0.94 + 0.06 * cover_k + 0.012 * chv, 0., 26. * (1. - cover_k));

        // The tonearm, above everything.
        let tube = f.text;
        let base = mix(f.bg, f.text, 0.12);
        let head = f.pill;
        let arm_k = cubic_io(((arm - 0.3) / 0.7).clamp(0., 1.));
        let tonearm = canvas(
            |_, _, _| (),
            move |bo, _, w, _| {
                if arm_in <= 0.001 {
                    return;
                }
                let o = (bo.origin.x.as_f32(), bo.origin.y.as_f32());
                let c = (s * 1.04, s * 0.5);
                let p = (c.0 + r * 0.95, c.1 - r * 0.98);
                let reach = r * 1.25;
                let rest = 78_f32.to_radians();
                let rho = r * (0.9 - 0.46 * trip);
                let target = aim(p, reach, c, rho, rest);
                let theta = rest - (1. - arm_in) * 0.45 + (target - rest) * arm_k;
                paint_arm(w, o, p, reach, theta, s / 280., base.opacity(arm_in), tube.opacity(0.92 * arm_in), head.opacity(arm_in));
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .w(px(s * 1.68))
        .h(px(s));

        div()
            .relative()
            .flex_shrink_0()
            .w(px(s * 1.68))
            .h(px(s))
            .child(record)
            .child(cover)
            .child(tonearm)
            .into_any_element()
    }

    /// The album's words: type and date, title, artist, figures, genres and actions.
    #[allow(clippy::too_many_arguments)]
    fn album_words(&self, album: &AlbumSummaryItem, lk: &Look, mo: &Mo, words_w: f32, count: usize, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let b = mo.beat(Some(mo.enter));
        let f = lk.f;
        let locale = lk.locale;
        let en = locale.is_en();

        // Type and date, with the source's credit when the date came from online metadata.
        let ty = album.type_text(locale);
        let preview = self.model.album_metadata.as_ref().filter(|p| p.current(self.model.album_rating.as_ref()));
        let local_date = album.release_date.as_deref().and_then(date_label);
        let fallback = preview.and_then(|p| p.date.as_ref()).filter(|_| local_date.is_none());
        let release = local_date.or_else(|| fallback.and_then(|fact| date_label(&fact.value)));
        let credit = fallback.map(|fact| credit_line("album-date", &fact.attribution, None, Rc::new(|u, cx| cx.open_url(&u)), w, cx));
        let kicker = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(12.))
            .child(glyph(0, f.pill, 10.))
            .child(hei(14., FontWeight::SEMIBOLD).text_color(f.text).child(TrackedText::new("album-type-text", ty)))
            .child(div().w(px(22.)).h(px(1.5)).rounded_full().bg(f.soft))
            .child(
                hei(14., FontWeight::MEDIUM)
                    .text_color(f.soft)
                    .child(TrackedText::new("album-release-text", release.unwrap_or_else(|| l(locale, "发行时间未知", "Unknown release date").into()))),
            )
            .when_some(credit, |d, c| d.child(c));

        // Title.
        let size = headline_size(&album.title, words_w.min(780.), &[68., 60., 52., 46., 40., 34., 30., 26.]);
        let title = div()
            .on_children_prepainted(record("local-album-title"))
            .id("local-album-title")
            .mt(px(18.))
            .min_w_0()
            .font_family(twilight_ui::nova::hei())
            .font_weight(twilight_ui::nova::weight(FontWeight::BOLD))
            .text_size(px(size))
            .line_height(px((size * 1.12).round()))
            .text_color(f.text)
            .child(TrackedText::new("album-title-text", album.title.clone()).tracking(px(-size * 0.025)).line_clamp(4));

        // Artist: an underline draws itself and the arrow steps forward on hover.
        let artist_name = if album.artist.is_empty() { l(locale, "未知歌手", "Unknown artist").to_string() } else { album.artist.clone() };
        let artist_ok = !album.artist.is_empty() && album.artist != "未知歌手";
        let (ast, ahv) = hover("album-echo-hv-artist", mo, w, cx);
        let ahv = if artist_ok { ahv } else { 0. };
        let artist = press("album-detail-artist", artist_ok, LocalPagesAction::OpenArtistByName(album.artist.clone()), &self.actions, w, cx)
            .role(Role::Link)
            .aria_label(artist_name.clone())
            .on_hover(track_hover(&ast))
            .mt(px(14.))
            .flex()
            .items_center()
            .gap(px(10.))
            .focus_visible(move |s| s.bg(f.plate).rounded(twilight_ui::nova::rad(8.)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(hei(18., FontWeight::SEMIBOLD).truncate().text_color(f.text).child(artist_name))
                    .child(div().h(px(1.5)).w(relative(ahv)).rounded_full().bg(f.text)),
            )
            .when(artist_ok, |d| {
                d.child(posed(div().opacity(0.45 + 0.55 * ahv).child(arrow(f.text, 1.6).w(px(15.)).h(px(10.))), 1., -3. + 6. * ahv, -1.))
            });

        // Figures that count up, the quality and the genres.
        let facts = self.model.album_detail_facts.as_ref();
        let count_k = b.out(0.5, 1.4);
        let format = if count == 0 {
            String::new()
        } else {
            super::album_detail::sample_of(self).map(|s| s.quality_label.clone()).unwrap_or_else(|| facts.and_then(|f| f.quality_label.clone())).unwrap_or_default()
        };
        let stat = |value: String, unit: &'static str| {
            div()
                .flex()
                .items_baseline()
                .gap(px(5.))
                .child(figure(twilight_ui::nova::title(30.), FontWeight::SEMIBOLD).text_color(f.text).child(value))
                .child(hei(13., FontWeight::MEDIUM).text_color(f.soft).child(unit))
        };
        let shown = (album.track_count as f32 * count_k).round() as u64;
        let mut figures = div().mt(px(26.)).flex().flex_wrap().items_end().gap_x(px(30.)).gap_y(px(12.)).child(stat(
            grouped(shown),
            if en {
                if album.track_count == 1 { "track" } else { "tracks" }
            } else {
                "首"
            },
        ));
        let minutes = facts.map_or(0., |f| f.duration_sec / 60.);
        if minutes > 0. {
            let (value, unit) = time_parts(minutes, minutes * count_k as f64, en);
            figures = figures.child(stat(value, unit));
        }
        if !format.is_empty() {
            figures = figures.child(
                mono(11.5)
                    .mb(px(3.))
                    .px(px(10.))
                    .py(px(4.))
                    .rounded_full()
                    .border_1()
                    .border_color(f.soft.opacity(0.45))
                    .text_color(f.text)
                    .child(format),
            );
        }

        let genres = super::album_detail::genres_of(self, album);
        let mut chips = div().mt(px(16.)).flex().flex_wrap().items_center().gap(px(8.));
        for (i, genre) in genres.into_iter().take(6).enumerate() {
            let (gst, ghv) = hover(SharedString::from(format!("album-echo-hv-genre-{i}")), mo, w, cx);
            let bus = self.actions.clone();
            let keys = self.actions.clone();
            let chosen = genre.clone();
            let key = genre.clone();
            let audit = format!("album-genre-{i}");
            let chip = div()
                .on_children_prepainted(move |bounds, _, cx| twilight_ui::audit::record(audit.clone(), bounds, cx))
                .id(SharedString::from(format!("album-genre-{i}")))
                .role(Role::ListItem)
                .aria_label(genre.clone())
                .focusable()
                .tab_stop(true)
                .cursor_pointer()
                .on_hover(track_hover(&gst))
                .h(px(30.))
                .px(px(14.))
                .rounded_full()
                .bg(mix(f.plate, f.pill, ghv))
                .flex()
                .items_center()
                .focus_visible(move |s| s.border_1().border_color(f.text))
                .on_click(move |e, _, _| {
                    if !matches!(e, ClickEvent::Keyboard(_)) {
                        bus.dispatch(&LocalPagesAction::SelectGenre(chosen.clone()));
                    }
                })
                .on_key_down(move |e, _, cx| {
                    if matches!(e.keystroke.key.as_str(), "enter" | "space" | " ") {
                        keys.dispatch(&LocalPagesAction::SelectGenre(key.clone()));
                        cx.stop_propagation();
                    }
                })
                .child(
                    hei(12.5, FontWeight::MEDIUM)
                        .text_color(mix(f.text, f.on_pill, ghv))
                        .child(TrackedText::new(format!("album-genre-text-{i}"), genre)),
                );
            chips = chips.child(rise(div().child(chip), b.out(0.62 + i as f32 * 0.05, 0.8), 8.));
        }

        let actions = self.album_actions(album, lk, mo, count, w, cx);
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .child(rise(kicker, b.out(0.1, 0.9), 10.))
            .child(rise(title, b.out(0.16, 1.1), 26.))
            .child(rise(artist, b.out(0.3, 1.), 14.))
            .child(rise(figures, b.out(0.4, 1.), 12.))
            .child(chips)
            .child(rise(actions, b.out(0.52, 1.), 14.))
    }

    /// Play, shuffle, favourite, add to a playlist and more.
    fn album_actions(&self, album: &AlbumSummaryItem, lk: &Look, mo: &Mo, count: usize, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let f = lk.f;
        let locale = lk.locale;
        let enabled = count > 0;
        let pending = self.model.album_action_pending;

        let (pst, phv) = hover("album-echo-hv-play", mo, w, cx);
        let phv = if enabled { phv } else { 0. };
        let play_label = l(locale, "播放全部", "Play all");
        let play = press("sl-album-play", enabled, LocalPagesAction::PlayAllTracks, &self.actions, w, cx)
            .role(Role::Button)
            .aria_label(play_label)
            .on_hover(track_hover(&pst))
            .h(px(50.))
            .pl(px(9.))
            .pr(px(24.))
            .rounded_full()
            .bg(f.pill)
            .flex()
            .items_center()
            .gap(px(12.))
            .focus_visible(move |s| s.border_2().border_color(f.text))
            .child(posed(
                div().size(px(32.)).rounded_full().bg(f.on_pill).flex().items_center().justify_center().child(posed(
                    play_pause_mark(f.pill, 11., 0.),
                    1.,
                    1.,
                    0.,
                )),
                1. + 0.1 * phv,
                0.,
                0.,
            ))
            .child(hei(15., FontWeight::SEMIBOLD).line_height(px(20.)).whitespace_nowrap().text_color(f.on_pill).child(play_label));
        let play = posed(play, 1. + 0.03 * phv, 0., 0.);

        let (sst, shv) = hover("album-echo-hv-shuffle", mo, w, cx);
        let shv = if enabled { shv } else { 0. };
        let shuffle_label = l(locale, "随机播放", "Shuffle");
        let sfg = mix(f.text, f.on_pill, shv);
        let shuffle = press("sl-album-shuffle", enabled, LocalPagesAction::ShuffleAllTracks, &self.actions, w, cx)
            .role(Role::Button)
            .aria_label(shuffle_label)
            .on_hover(track_hover(&sst))
            .h(px(50.))
            .px(px(20.))
            .rounded_full()
            .bg(mix(f.plate, f.pill, shv))
            .flex()
            .items_center()
            .gap(px(10.))
            .focus_visible(move |s| s.border_2().border_color(f.text))
            .child(posed(ThemeIcon::new(ThemeIconSlot::PlaybackShuffle).size(px(17.)).color(sfg), 1., 2. * shv, 0.))
            .child(hei(14.5, FontWeight::SEMIBOLD).line_height(px(20.)).whitespace_nowrap().text_color(sfg).child(shuffle_label));

        // Favourite: the heart pops and throws a ring of sparks when the album is saved.
        let favorited = self.model.album_all_favorited == Some(true);
        let pop = w.use_keyed_state(SharedString::from(format!("album-echo-fav-{}", album.id)), cx, move |_, _| (favorited, None::<Instant>));
        let pop_t = pop.update(cx, |s, _| {
            if s.0 != favorited {
                s.0 = favorited;
                s.1 = favorited.then(Instant::now);
            }
            s.1.map(|t| t.elapsed().as_secs_f32() / 0.8)
        });
        let pop_t = pop_t.filter(|t| mo.on && *t < 1.);
        if pop_t.is_some() {
            mo.want.set(true);
        }
        let love = ActiveThemeState::for_window(w, cx).map(|t| t.tokens.color("color.favorite")).unwrap_or(hex(0xe5484d));
        let fav_label = if favorited { l(locale, "已收藏", "Favorited") } else { l(locale, "收藏", "Favorite") };
        let bump = pop_t.map_or(0., |t| (t * PI).sin() * (1. - t) * 0.6);
        let burst = pop_t.map(|t| {
            let color = love;
            canvas(
                |_, _, _| (),
                move |bo, _, w, _| {
                    let o = (bo.origin.x.as_f32(), bo.origin.y.as_f32());
                    let e = expo(t);
                    let c = (25., 25.);
                    stroke_line(w, o, &circle_pts(c.0, c.1, 12. + 16. * e, 48), true, 2. * (1. - t), color.opacity(0.7 * (1. - t)));
                    for i in 0..7 {
                        let a = i as f32 / 7. * TAU - PI / 2.;
                        let d = 14. + 18. * e;
                        dot(w, o, (c.0 + d * a.cos(), c.1 + d * a.sin()), 2.4 * (1. - t), color.opacity(1. - t));
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size(px(50.))
            .into_any_element()
        });
        let favorite = self.round_action(
            "sl-album-favorite",
            fav_label,
            enabled && !pending,
            LocalPagesAction::FavoriteAlbumTracks,
            favorited,
            &f,
            mo,
            move |fg| {
                let heart = twilight_ui::icons::prime_icon(if favorited { "heart-fill" } else { "heart" }, px(18.), if favorited { love } else { fg });
                posed(div().flex().child(heart), 1. + bump, 0., 0.)
            },
            burst,
            w,
            cx,
        )
        .aria_toggled(favorited.into());

        let playlist = self.round_action(
            "sl-album-create-playlist",
            l(locale, "加入歌单", "Add to playlist"),
            enabled && !pending,
            LocalPagesAction::CreateAlbumPlaylist,
            false,
            &f,
            mo,
            |fg| plus_mark(fg, 15., 1.8).into_any_element(),
            None,
            w,
            cx,
        );
        let more = self.album_more(&album.id, lk, mo, w, cx);
        div()
            .mt(px(30.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .child(play)
            .child(shuffle)
            .child(div().w(px(4.)))
            .child(favorite)
            .child(playlist)
            .child(more)
    }

    /// A round action that opens into a pill with its label when pointed at.
    #[allow(clippy::too_many_arguments)]
    fn round_action(
        &self,
        id: &'static str,
        label: &str,
        enabled: bool,
        action: LocalPagesAction,
        filled: bool,
        f: &Field,
        mo: &Mo,
        icon: impl FnOnce(Hsla) -> AnyElement,
        extra: Option<AnyElement>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let f = *f;
        let (st, hv) = hover(SharedString::from(format!("album-echo-hv-{id}")), mo, w, cx);
        let hv = if enabled { hv } else { 0. };
        let open = text_width(label, 13.) + 18.;
        let (bg, fg) = if filled { (f.pill, f.on_pill) } else { (mix(f.plate, f.pill, hv), mix(f.text, f.on_pill, hv)) };
        press(id, enabled, action, &self.actions, w, cx)
            .role(Role::Button)
            .aria_label(label.to_string())
            .on_hover(track_hover(&st))
            .relative()
            .h(px(50.))
            .w(px(50. + open * hv))
            .flex_shrink_0()
            .rounded_full()
            .bg(bg)
            .flex()
            .items_center()
            .focus_visible(move |s| s.border_2().border_color(f.text))
            .child(div().size(px(50.)).flex_shrink_0().flex().items_center().justify_center().child(icon(fg)))
            .child(
                div()
                    .overflow_hidden()
                    .w(px(open * hv))
                    .child(hei(13., FontWeight::SEMIBOLD).line_height(px(18.)).whitespace_nowrap().text_color(fg).opacity(hv).child(label.to_string())),
            )
            .children(extra)
    }

    /// "更多": album versions, in a menu that unfolds under its button.
    fn album_more(&self, album_id: &str, lk: &Look, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let f = lk.f;
        let k = lk.k;
        let tn = lk.tn;
        let locale = lk.locale;
        let state = w.use_keyed_state(SharedString::from(format!("album-more-{album_id}")), cx, |_, _| false);
        let open = *state.read(cx);
        let trigger = w.use_keyed_state("album-more-fh", cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let first = w.use_keyed_state("album-more-item-fh", cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let opened = w.use_keyed_state("album-echo-more-at", cx, |_, _| (false, Instant::now()));
        let at = opened.update(cx, |s, _| {
            if open && !s.0 {
                s.1 = Instant::now();
            }
            s.0 = open;
            s.1
        });
        let label = l(locale, "更多", "More");
        let (st, hv) = hover("album-echo-hv-more", mo, w, cx);
        let lit = hv.max(if open { 1. } else { 0. });
        let fg = mix(f.text, f.on_pill, lit);
        let open_w = text_width(label, 13.) + 18.;
        let toggle = state.clone();
        let key = state.clone();
        let to_item = first.clone();
        let to_item2 = first.clone();
        let button = div()
            .on_children_prepainted(|b, _, cx| twilight_ui::audit::record("sl-album-more".into(), b, cx))
            .id("sl-album-more")
            .track_focus(&trigger)
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(label)
            .aria_expanded(open)
            .cursor_pointer()
            .on_hover(track_hover(&st))
            .h(px(50.))
            .w(px(50. + open_w * hv))
            .rounded_full()
            .bg(mix(f.plate, f.pill, lit))
            .flex()
            .items_center()
            .focus_visible(move |s| s.border_2().border_color(f.text))
            .child(div().size(px(50.)).flex_shrink_0().flex().items_center().justify_center().child(more_mark(fg, 18., lit)))
            .child(
                div()
                    .overflow_hidden()
                    .w(px(open_w * hv))
                    .child(hei(13., FontWeight::SEMIBOLD).line_height(px(18.)).whitespace_nowrap().text_color(fg).opacity(hv).child(label)),
            )
            .on_click(move |e, w, cx| {
                if matches!(e, ClickEvent::Keyboard(_)) {
                    return;
                }
                toggle.update(cx, |s, _| *s = !open);
                if !open {
                    to_item.focus(w, cx);
                }
                w.refresh();
            })
            .on_key_down(move |e, w, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space" | " " | "down") {
                    key.update(cx, |s, _| *s = true);
                    to_item2.focus(w, cx);
                    w.refresh();
                    cx.stop_propagation();
                }
            });
        let mut node = div().relative().flex_shrink_0().child(button);
        if open {
            let mb = mo.beat(Some(at.elapsed().as_secs_f32()));
            let mk = mb.out(0., 0.42);
            let close = state.clone();
            let close2 = state.clone();
            let esc = state.clone();
            let outside = state.clone();
            let bus = self.actions.clone();
            let bus2 = self.actions.clone();
            let restore = trigger.clone();
            let restore2 = trigger.clone();
            let item_label = l(locale, "专辑版本管理", "Manage album versions");
            let (ist, ihv) = hover("album-echo-hv-versions", mo, w, cx);
            let wash = solid_wash(&k, &tn);
            let ink = mix(k.ink, tn.accent, ihv);
            let item = div()
                .on_children_prepainted(|b, _, cx| twilight_ui::audit::record("sl-album-versions".into(), b, cx))
                .id("sl-album-versions")
                .track_focus(&first)
                .tab_stop(true)
                .role(Role::MenuItem)
                .aria_label(item_label)
                .cursor_pointer()
                .on_hover(track_hover(&ist))
                .h(px(42.))
                .px(px(12.))
                .rounded(twilight_ui::nova::rad(14.))
                .flex()
                .items_center()
                .gap(px(10.))
                .bg(wash.opacity(ihv))
                .focus_visible(move |s| s.bg(wash))
                .child(versions_mark(ink, 16., ihv))
                .child(hei(13.5, FontWeight::MEDIUM).flex_1().whitespace_nowrap().text_color(ink).child(item_label))
                .child(posed(arrow(tn.accent.opacity(ihv), 1.4).w(px(13.)).h(px(9.)).flex_shrink_0(), 1., -6. + 6. * ihv, 0.))
                .on_click(move |e, w, cx| {
                    if matches!(e, ClickEvent::Keyboard(_)) {
                        return;
                    }
                    close.update(cx, |s, _| *s = false);
                    restore.focus(w, cx);
                    bus.dispatch(&LocalPagesAction::OpenAlbumVersions);
                    w.refresh();
                })
                .on_key_down(move |e, w, cx| {
                    match e.keystroke.key.as_str() {
                        "escape" => esc.update(cx, |s, _| *s = false),
                        "enter" | "space" | " " => {
                            close2.update(cx, |s, _| *s = false);
                            bus2.dispatch(&LocalPagesAction::OpenAlbumVersions);
                        }
                        _ => return,
                    };
                    restore2.focus(w, cx);
                    w.refresh();
                    cx.stop_propagation();
                });
            let panel = menu_panel("album-echo-more-menu", &k)
                .w(px(228.))
                .on_mouse_down_out(move |_, w, cx| {
                    outside.update(cx, |s, _| *s = false);
                    w.refresh();
                })
                .child(rise(item, mb.out(0.06, 0.36), 6.));
            let panel = posed(panel.opacity(mk), 0.94 + 0.06 * mk, 0., -10. * (1. - mk));
            node = node.child(
                div()
                    .absolute()
                    .top(px(58.))
                    .left_0()
                    .child(deferred(anchored().anchor(Anchor::TopLeft).snap_to_window_with_margin(px(8.)).child(panel)).with_priority(5)),
            );
        }
        node.into_any_element()
    }

    /// The album as a ribbon along the foot of the band: one segment per song, as long as the
    /// song. Pointing at one names it; pressing it plays it.
    #[allow(clippy::too_many_arguments)]
    fn album_ribbon(&self, lk: &Look, mo: &Mo, bands: &Rc<Vec<Band>>, play: Play, clickable: bool, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let f = lk.f;
        let locale = lk.locale;
        let b = mo.beat(Some(mo.enter));
        let n = bands.len();
        if n == 0 {
            return div().h(px(1.)).w_full().bg(f.faint).into_any_element();
        }
        let gap = if n > 60 { 1. } else if n > 30 { 2. } else { 3. };
        let mut row = div().w_full().h(px(22.)).flex().items_end().gap(px(gap));
        let mut lit: Option<(usize, f32)> = None;
        for (i, band) in bands.iter().enumerate() {
            let (st, hv) = hover(SharedString::from(format!("album-echo-hv-band-{i}")), mo, w, cx);
            if hv > lit.map_or(0.02, |l| l.1) {
                lit = Some((i, hv));
            }
            let current = play.now == Some(i);
            let played = play.now.is_some_and(|now| i < now);
            let k_in = b.out(0.75 + i as f32 * (0.7 / n as f32), 0.7);
            let h = 4. + 7. * hv + if current { 2. } else { 0. };
            let base = if played { f.soft.opacity(0.7) } else { mix(f.bg, f.text, if f.light { 0.16 } else { 0.24 }) };
            let seg = div()
                .h(px(h))
                .w(relative(k_in))
                .rounded_full()
                .overflow_hidden()
                .bg(mix(base, f.text, hv * 0.6))
                .when(current, |d| d.child(twilight_ui::controls::rounded_progress_fill(play.progress, f.pill)));
            let cell = if clickable {
                control_raw(
                    format!("album-echo-band-{i}"),
                    LocalPagesAction::CatalogRow { id: band.id.clone(), index: band.index, gesture: Gesture::Play },
                    &self.actions,
                )
                .tab_stop(false)
                .role(Role::Button)
                .aria_label(format!("{} {}", l(locale, "播放", "Play"), band.title))
                .cursor_pointer()
            } else {
                div().id(SharedString::from(format!("album-echo-band-{i}")))
            };
            row = row.child(
                cell.on_hover(track_hover(&st))
                    .flex_grow(band.secs as f32)
                    .flex_basis(px(0.))
                    .min_w(px(2.))
                    .h_full()
                    .flex()
                    .items_end()
                    .child(seg),
            );
        }

        // The caption names the song pointed at, else the one playing.
        let shown = lit.map(|(i, hv)| (i, hv, true)).or_else(|| play.now.map(|i| (i, 1., false)));
        let caption = shown.map(|(i, k, pointed)| {
            let band = &bands[i];
            let time = if !pointed && play.now == Some(i) {
                format!("{} / {}", clock_text(play.pos), clock_text(band.secs))
            } else {
                clock_text(band.secs)
            };
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(12.))
                .opacity(k)
                .when(!pointed, |d| {
                    d.child(hei(12.5, FontWeight::SEMIBOLD).text_color(f.pill).whitespace_nowrap().child(l(
                        locale,
                        if play.live { "正在播放" } else { "已暂停" },
                        if play.live { "Now playing" } else { "Paused" },
                    )))
                })
                .child(figure(13., FontWeight::SEMIBOLD).text_color(f.soft).child(format!("{:02}", i + 1)))
                .child(hei(14., FontWeight::SEMIBOLD).min_w_0().truncate().text_color(f.text).child(band.title.clone()))
                .child(div().flex_1())
                .child(figure(13., FontWeight::MEDIUM).text_color(f.soft).child(time))
        });
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(div().h(px(20.)).w_full().children(caption))
            .child(row)
            .into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Liner notes
    // -----------------------------------------------------------------------------------------

    /// The introduction and the rating, with the classic page's links and expanded facts.
    fn album_liner(&self, album: &AlbumSummaryItem, lk: &Look, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Look { k, tn, locale, cw, .. } = *lk;
        let b = mo.beat(Some(mo.enter));
        let rating = self.model.album_rating.as_ref().filter(|r| r.album_id == album.id);
        let preview = self.model.album_metadata.as_ref().filter(|p| p.current(rating));
        let meta = preview.and_then(|p| p.detail.as_ref());
        let act = |intent: AlbumRatingIntent| {
            rating.map(|r| LocalPagesAction::AlbumRating(AlbumRatingAction { album_id: r.album_id.clone(), generation: r.generation, intent }))
        };
        let expanded = w.use_keyed_state(SharedString::from(format!("album-details-expanded-{}", album.id)), cx, |_, _| false);
        let show = !self.album_unmounted && *expanded.read(cx);

        // Left: the words.
        let heading = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(glyph(1, tn.accent, 14.))
            .child(hei(twilight_ui::nova::title(24.), FontWeight::BOLD).text_color(k.ink).child(TrackedText::new("album-overview-heading-text", l(locale, "简介", "Overview"))));
        let mut left = div().flex_1().min_w_0().max_w(px(760.)).flex().flex_col().gap(px(14.)).child(heading);
        if let (Some(msg), Some(retry)) = (&self.model.album_metadata_error, act(AlbumRatingIntent::MetadataRetry)) {
            let link = self.text_link("album-intro-retry", l(locale, "重试", "Retry"), true, retry, Mark::Arrow, lk, mo, w, cx);
            left = left.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(14.))
                    .child(hei(13.5, FontWeight::MEDIUM).text_color(k.mute).child(format!("{}{msg}", l(locale, "资料读取失败：", "Failed to load metadata: "))))
                    .child(link),
            );
        }
        if let (Some(p), Some(r)) = (preview, rating)
            && p.subjects.total > 1
        {
            left = left.child(crate::album_rating::compact_subjects(r, p, &self.actions, w, cx));
        }
        if meta.is_some_and(|d| d.project_prose)
            && let Some(project) = act(AlbumRatingIntent::PreviewProject)
        {
            let link = self.text_link("album-intro-project", l(locale, "查看作品资料", "View work details"), true, project, Mark::Arrow, lk, mo, w, cx);
            left = left.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .child(hei(13.5, FontWeight::MEDIUM).text_color(k.mute).child(l(locale, "专辑作品简介", "Album work introduction")))
                    .child(link),
            );
        }
        let quote = |body: AnyElement| {
            div()
                .relative()
                .pl(px(54.))
                .child(div().absolute().left(px(-2.)).top(px(-14.)).child(figure(88., FontWeight::BOLD).line_height(px(88.)).text_color(tn.accent.opacity(0.85)).child("“")))
                .child(body)
        };
        if let Some(prose) = meta.and_then(|d| d.introduction.as_ref()) {
            let text = hei(16., FontWeight::NORMAL)
                .line_height(px(29.))
                .text_color(k.soft)
                .child(TrackedText::new("album-introduction-text", prose.value.clone()).pre_line().line_clamp(4));
            let mut credits = div().pl(px(54.)).flex().flex_wrap().items_center().gap(px(14.)).text_size(px(12.5)).text_color(k.mute);
            credits = if let Some(c) = &prose.attribution {
                credits.child(credit_line("album-intro", c, None, Rc::new(|u, cx| cx.open_url(&u)), w, cx))
            } else {
                credits.child(hei(12.5, FontWeight::MEDIUM).child(if prose.origin == "manual" {
                    l(locale, "手动填写", "Manual entry")
                } else {
                    l(locale, "历史导入资料", "Imported legacy metadata")
                }))
            };
            if let (Some(r), Some(open)) = (rating, act(AlbumRatingIntent::OpenIntroduction)) {
                credits = credits.child(self.text_link("album-intro-expand", l(locale, "展开全文", "Read more"), !r.busy, open, Mark::Arrow, lk, mo, w, cx));
            }
            left = left.child(quote(text.into_any_element())).child(credits);
        } else if let Some(d) = meta.filter(|d| {
            d.manual.is_some() || d.hint.contains("隐藏") || d.hint.starts_with("历史") || d.hint.contains("hidden") || d.hint.starts_with("Historical")
        }) {
            left = left.child(hei(14., FontWeight::MEDIUM).text_color(k.mute).child(d.hint.clone()));
        } else if !preview.is_some_and(|p| p.subjects.total > 1 && p.entity.is_empty()) {
            let facts = self.model.album_detail_facts.as_ref();
            let duration = facts.and_then(|f| duration_label_for(f.duration_sec, locale));
            let release = album.release_date.as_deref().and_then(date_label);
            let genres = super::album_detail::genres_of(self, album);
            let summary = concise_album_with_genres_for(album, album.type_text(locale), release.as_deref(), duration.as_deref(), &genres, locale);
            let text = div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(hei(16., FontWeight::NORMAL).line_height(px(29.)).text_color(k.soft).child(TrackedText::new("album-summary-text", summary).line_clamp(3)))
                .child(hei(13., FontWeight::MEDIUM).text_color(k.mute).child(l(locale, "暂无专辑简介", "No album introduction yet")));
            left = left.child(quote(text.into_any_element()));
        }

        // Right: the rating, or the album's technical facts.
        let facts = self.model.album_detail_facts.as_ref();
        let mut technical: Vec<(&'static str, String)> = Vec::new();
        if let Some(facts) = facts {
            if !facts.formats.is_empty() {
                technical.push((l(locale, "音频格式", "Format"), facts.quality_label.clone().unwrap_or_else(|| facts.formats.join(" / "))));
            }
            if facts.duration_sec > 0. {
                let sec = facts.duration_sec.round() as u64;
                technical.push((l(locale, "总时长", "Duration"), format!("{:02}:{:02}", sec / 60, sec % 60)));
            }
        }
        if let Some(genre) = &album.genre {
            technical.push((l(locale, "流派", "Genre"), genre.clone()));
        }
        let narrow = cw <= 800.;
        let mut aside = div().flex().flex_col().min_w_0().gap(px(4.)).when(narrow, |d| d.w_full()).when(!narrow, |d| {
            d.w(px(340.)).flex_shrink_0().border_l_1().border_color(k.hair).pl(px(36.))
        });
        let mut expanded_facts = Vec::new();
        if let Some(r) = rating {
            let target = preview.and_then(|p| p.rating_subject.as_ref()).map(|v| &v.2);
            aside = aside.child(hei(13., FontWeight::SEMIBOLD).mb(px(8.)).text_color(k.mute).child(l(locale, "评分与偏好", "Rating")));
            if target.is_some() && target == r.selected_id.as_ref() && r.target_total == 1 || preview.is_none() && r.target_total <= 1 {
                aside = aside.child(crate::album_rating::overview(r, &self.actions, w, cx));
            } else {
                aside = aside.child(hei(13.5, FontWeight::MEDIUM).text_color(k.mute).child(if preview.is_none() || target.is_some() {
                    l(locale, "评分 · 正在读取具体发行…", "Rating · Loading releases…")
                } else {
                    l(locale, "评分 · 暂无可评分的具体发行", "Rating · No ratable release")
                }));
            }
            expanded_facts = technical;
        } else {
            for (label, value) in technical {
                aside = aside.child(fact_row(label, value, &k));
            }
        }
        let has_aside = rating.is_some() || facts.is_some() || album.genre.is_some();

        // Links.
        let about_action = act(AlbumRatingIntent::OpenOverview);
        let about = self.facts_link(&expanded, about_action, show, lk, mo, w, cx);
        let releases = rating.map(|r| {
            let has_entity = preview.map_or(r.target_total == 1, |p| p.has_release);
            let (label, intent) = if has_entity {
                (l(locale, "发行与音源", "Releases & Sources"), AlbumRatingIntent::OpenDetails)
            } else {
                (l(locale, "身份与整理", "Identity & Curation"), AlbumRatingIntent::OpenCuration)
            };
            let action = LocalPagesAction::AlbumRating(AlbumRatingAction { album_id: r.album_id.clone(), generation: r.generation, intent });
            self.text_link("album-rating-details", label, !r.busy, action, Mark::Chevron, lk, mo, w, cx)
        });
        let links = div()
            .mt(px(if self.album_unmounted { 0. } else { 26. }))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(28.))
            .child(about)
            .when_some(releases, |d, r| d.child(r));

        // The classic page's expanded facts, when "专辑资料" opens in place.
        let reveal = glide(SharedString::from(format!("album-echo-facts-{}", album.id)), if show { 1. } else { 0. }, 0.45, mo, w, cx);
        let details = show.then(|| {
            let mut list = div().mt(px(12.)).w_full().max_w(px(560.)).flex().flex_col();
            list = list
                .child(fact_row(l(locale, "名称", "Title"), album.title.clone(), &k))
                .child(fact_row(l(locale, "演唱者", "Artist"), album.artist.clone(), &k))
                .child(fact_row(
                    l(locale, "发行时间", "Released"),
                    album.release_date.clone().unwrap_or_else(|| l(locale, "发行时间未知", "Unknown release date").into()),
                    &k,
                ))
                .child(fact_row(
                    l(locale, "歌曲", "Tracks"),
                    match locale {
                        UiLocale::ZhCn => format!("{} 首", album.track_count),
                        UiLocale::EnUs => format!("{} {}", album.track_count, if album.track_count == 1 { "track" } else { "tracks" }),
                    },
                    &k,
                ));
            for (label, value) in expanded_facts {
                list = list.child(fact_row(label, value, &k));
            }
            rise(list, reveal, 10.)
        });

        let grid = (!self.album_unmounted).then(|| {
            div()
                .w_full()
                .flex()
                .when(narrow, |d| d.flex_col())
                .gap(px(if narrow { 28. } else { 56. }))
                .items_start()
                .child(left)
                .when(has_aside, |d| d.child(aside))
        });
        let section = div()
            .mt(px(twilight_ui::nova::space(if self.album_unmounted { 28. } else { 60. })))
            .w_full()
            .flex()
            .flex_col()
            .when_some(grid, |d, g| d.child(g))
            .child(links)
            .when_some(details, |d, el| d.child(el));
        rise(section, b.out(0.7, 1.), 18.)
    }

    /// "专辑资料": opens the overview dialog when there is one, else unfolds the facts in place.
    #[allow(clippy::too_many_arguments)]
    fn facts_link(
        &self,
        expanded: &gpui::Entity<bool>,
        about: Option<LocalPagesAction>,
        show: bool,
        lk: &Look,
        mo: &Mo,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Look { k, tn, locale, .. } = *lk;
        let (st, hv) = hover("album-echo-hv-album-facts-details", mo, w, cx);
        let ink = mix(k.ink, tn.accent, hv);
        let dialog = about.is_some();
        let flip = glide("album-echo-facts-flip", if show { 1. } else { 0. }, 0.3, mo, w, cx);
        let label = l(locale, "专辑资料", "Album Details");
        let fh = w.use_keyed_state("album-facts-details-kbd", cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let bus = self.actions.clone();
        let keys = self.actions.clone();
        let open = expanded.clone();
        let key_open = expanded.clone();
        let key_about = about.clone();
        let mark = if dialog { out_mark(ink, 12., hv, 1.5).into_any_element() } else { chevron_mark(ink, 12., flip, 1.6).into_any_element() };
        div()
            .on_children_prepainted(|b, _, cx| twilight_ui::audit::record("album-facts-details".into(), b, cx))
            .id("album-facts-details")
            .track_focus(&fh)
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(label)
            .aria_expanded(show)
            .cursor_pointer()
            .on_hover(track_hover(&st))
            .h(px(36.))
            .flex()
            .items_center()
            .gap(px(8.))
            .focus_visible(move |s| s.bg(solid_wash(&k, &tn)).rounded(twilight_ui::nova::rad(8.)))
            .on_click(move |e, w, cx| {
                if matches!(e, ClickEvent::Keyboard(_)) {
                    return;
                }
                if let Some(a) = &about {
                    bus.dispatch(a);
                } else {
                    open.update(cx, |s, _| *s = !*s);
                }
                w.refresh();
            })
            .on_key_down(move |e, w, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space" | " ") {
                    if !e.is_held {
                        if let Some(a) = &key_about {
                            keys.dispatch(a);
                        } else {
                            key_open.update(cx, |s, _| *s = !*s);
                        }
                    }
                    w.refresh();
                    cx.stop_propagation();
                }
            })
            .child(underlined(label, ink, tn.accent, hv))
            .child(mark)
            .into_any_element()
    }

    /// A quiet text link: an underline draws itself and its mark steps forward when pointed at.
    #[allow(clippy::too_many_arguments)]
    fn text_link(
        &self,
        id: &'static str,
        label: &'static str,
        enabled: bool,
        action: LocalPagesAction,
        mark: Mark,
        lk: &Look,
        mo: &Mo,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Look { k, tn, .. } = *lk;
        let (st, hv) = hover(SharedString::from(format!("album-echo-hv-{id}")), mo, w, cx);
        let hv = if enabled { hv } else { 0. };
        let ink = mix(k.ink, tn.accent, hv);
        let mark = match mark {
            Mark::Arrow => posed(arrow(ink, 1.5).w(px(13.)).h(px(9.)), 1., 3. * hv, 0.),
            Mark::Chevron => posed(chevron_mark(ink, 12., 0.5, 1.6), 1., 3. * hv, 0.),
        };
        press(id, enabled, action, &self.actions, w, cx)
            .role(Role::Button)
            .aria_label(label)
            .on_hover(track_hover(&st))
            .h(px(36.))
            .flex()
            .items_center()
            .gap(px(8.))
            .focus_visible(move |s| s.bg(solid_wash(&k, &tn)).rounded(twilight_ui::nova::rad(8.)))
            .child(underlined(label, ink, tn.accent, hv))
            .child(mark)
            .into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Songs
    // -----------------------------------------------------------------------------------------

    /// "歌曲" with its count, the search field, the filters and refresh.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn tracks_head(&self, lk: &Look, mo: &Mo, total: usize, tools: Tools, search_focus: FocusHandle, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Look { k, tn, locale, cw, .. } = *lk;
        let b = mo.beat(Some(mo.enter));
        let narrow = cw < 760.;
        let at = tools.at;
        let shown = glide("album-echo-count", total as f32, 0.7, mo, w, cx);
        let title = div()
            .flex()
            .items_baseline()
            .gap(px(12.))
            .flex_shrink_0()
            .child(hei(twilight_ui::nova::title(26.), FontWeight::BOLD).text_color(k.ink).child(tools.label))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(4.))
                    .child(figure(17., FontWeight::SEMIBOLD).text_color(tn.accent).child(grouped(shown.round().max(0.) as u64)))
                    .child(hei(13., FontWeight::MEDIUM).text_color(k.mute).child(if locale.is_en() { "tracks" } else { "首" })),
            );

        let focused = search_focus.is_focused(w);
        let fk = glide("album-echo-search-focus", if focused { 1. } else { 0. }, 0.3, mo, w, cx);
        let search = self.actions.clone();
        let clear = self.actions.clone();
        let field = div()
            .h(px(46.))
            .when(narrow, |d| d.w_full())
            .when(!narrow, |d| d.w(px(320.)))
            .pl(px(18.))
            .pr(px(10.))
            .flex()
            .items_center()
            .rounded_full()
            .bg(mix(k.field, k.lift, fk))
            .border_1()
            .border_color(mix(k.hair, tn.accent.opacity(0.55), fk))
            .child(
                div().flex_1().min_w_0().child(
                    BohrInput::new("sl-search", self.model.search_query.clone())
                        .font_size(14.)
                        .prefix_icon(ThemeIconSlot::LibrarySearch)
                        .clearable(true)
                        .h(px(44.))
                        .px(px(0.))
                        .bg(gpui::transparent_black())
                        .border_0()
                        .rounded_none()
                        .shadow(vec![])
                        .placeholder(tools.placeholder)
                        .track_focus(search_focus)
                        .on_change(move |q, _, _| search.dispatch(&LocalPagesAction::SetSearchQuery(q)))
                        .on_clear(move |_, _| clear.dispatch(&LocalPagesAction::SetSearchQuery(String::new()))),
                ),
            );
        let (rst, rhv) = hover("album-echo-hv-refresh", mo, w, cx);
        let wash = solid_wash(&k, &tn);
        let refresh = press("sl-refresh", true, LocalPagesAction::RefreshLibrary, &self.actions, w, cx)
            .role(Role::Button)
            .aria_label(l(locale, "刷新", "Refresh"))
            .on_hover(track_hover(&rst))
            .size(px(46.))
            .flex_shrink_0()
            .rounded_full()
            .bg(mix(k.field, wash, rhv))
            .flex()
            .items_center()
            .justify_center()
            .focus_visible(move |s| s.border_2().border_color(wash))
            .child(reload_mark(mix(k.soft, tn.accent, rhv), 18., -0.5 + rhv * PI, 1.7));
        let bar = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .when(narrow, |d| d.w_full())
            .child(match tools.audit {
                Some(id) => div().when(narrow, |d| d.flex_1().min_w_0()).on_children_prepainted(record(id)).child(field).into_any_element(),
                None => field.into_any_element(),
            })
            .child(tools.filters)
            .child(refresh);
        let row = if narrow {
            div().w_full().flex().flex_col().items_start().gap(px(16.)).child(title).child(bar)
        } else {
            div().w_full().flex().items_center().justify_between().gap(px(20.)).child(title).child(bar)
        };
        rise(row, b.out(at, 0.9), 14.)
    }

    /// The album's songs in the Echo song list's rows, without their covers.
    pub(super) fn album_rows(&self, paint: Paint, local: Option<Rows>, total: usize, cx: &mut Context<Self>) -> AnyElement {
        let library_rows = self.library_rows.clone();
        let row_cache = self.row_cache.clone();
        let row_owner = cx.entity_id();
        let bus = self.actions.clone();
        let ranges = Arc::new(self.selection.selected_ranges.clone());
        let labels = self.online_catalog.as_ref().map(|s| Rc::new(s.labels.clone()));
        let render_rows = move |range: std::ops::Range<usize>, _visible: std::ops::Range<usize>, w: &mut Window, cx: &mut App| -> Vec<AnyElement> {
            let rows: Vec<Option<(usize, (usize, Arc<LibraryTrackItem>))>> = if let Some(source) = &library_rows {
                match row_cache.get(source, range.clone(), row_owner, &bus, w, cx) {
                    Ok(rows) => rows.into_iter().map(|row| row.map(|pair| (pair.0, pair))).collect(),
                    Err(error) => {
                        let message = match error {
                            RowsReadError::Stale => l(paint.locale, "正在刷新歌曲列表…", "Refreshing track list…").to_string(),
                            RowsReadError::Failed(message) => message,
                        };
                        return range
                            .enumerate()
                            .map(|(offset, _)| {
                                div()
                                    .w_full()
                                    .h(px(row_h() + 4.))
                                    .pl(px(24.))
                                    .flex()
                                    .items_center()
                                    .when(offset == 0, |d| d.child(hei(13., FontWeight::MEDIUM).text_color(paint.k.mute).child(message.clone())))
                                    .into_any_element()
                            })
                            .collect();
                    }
                }
            } else {
                range.map(|idx| local.as_ref().and_then(|v| v.get(idx)).map(|(orig, t)| (idx, (*orig, t.clone())))).collect()
            };
            let mo = Mo { on: paint.on, enter: 100., clock: paint.clock, vh: paint.vh, want: Rc::new(Cell::new(false)) };
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                let Some((display, (index, t))) = row else {
                    out.push(div().w_full().h(px(row_h() + 4.)).into_any_element());
                    continue;
                };
                let selected = ranges.iter().any(|&(s, e)| index >= s && index < e);
                let current = paint.active.as_deref() == Some(t.id.as_str());
                let label = labels.as_ref().and_then(|m| m.get(&t.id)).cloned();
                out.push(echo_row(&paint, &mo, &t, display, index, selected, current, label, &bus, w, cx));
            }
            if paint.on && mo.want.get() {
                w.request_animation_frame();
            }
            out
        };
        css::PageRows::with_visible_range(total, render_rows, self.table_scroll.clone(), self.library_table_geometry.clone()).nova_rows().into_any_element()
    }
}

/// The mark a text link carries.
#[derive(Clone, Copy)]
enum Mark {
    Arrow,
    Chevron,
}

/// A label whose underline draws itself from the left as `k` goes from 0 to 1.
fn underlined(label: &'static str, ink: Hsla, line: Hsla, k: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .child(hei(14., FontWeight::SEMIBOLD).line_height(px(20.)).whitespace_nowrap().text_color(ink).child(label))
        .child(div().h(px(1.5)).w(relative(k)).rounded_full().bg(line))
}

/// One fact on a hairline: its name on the left, its value on the right.
fn fact_row(label: &'static str, value: String, k: &Kit) -> Div {
    div()
        .w_full()
        .min_h(px(44.))
        .py(px(10.))
        .flex()
        .items_center()
        .gap(px(16.))
        .border_b_1()
        .border_color(k.hair)
        .child(hei(13., FontWeight::MEDIUM).w(px(76.)).flex_shrink_0().text_color(k.mute).child(label))
        .child(hei(14., FontWeight::MEDIUM).flex_1().min_w_0().text_color(k.ink).child(value))
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

/// The cover printed as a halftone across the band: dots sized by the cover's tones, thinning
/// towards the words, growing in from the right edge on entrance and swelling in a slow wave
/// while the album plays.
#[allow(clippy::too_many_arguments)]
fn print_field(w: &mut Window, o: (f32, f32), x0: f32, x1: f32, h: f32, screens: &Screens, grow: f32, swell: f32, clock: f32, dark: bool, color: Hsla) {
    let Some(to) = screens.1.as_ref() else { return };
    // An ornament beside the real cover; the look can turn it off.
    if grow <= 0.001 || x1 - x0 < 24. || h < 24. || !twilight_ui::nova::halftone() {
        return;
    }
    let t = cubic_io(screens.2);
    let pitch = twilight_ui::nova::pitch(11.);
    let step = pitch * 0.866;
    let rows = ((h - pitch) / step).floor().max(0.) as usize + 1;
    let top = (h - (rows - 1) as f32 * step) / 2.;
    let width = x1 - x0;
    let grow = expo(grow);
    for row in 0..rows {
        let y = top + row as f32 * step;
        let v = y / h;
        let shift = if row % 2 == 1 { pitch * 0.5 } else { 0. };
        let mut x = x1 - pitch * 0.5 - shift;
        while x >= x0 {
            let u = (x - x0) / width;
            let mut cover = to.at(u, v, dark);
            if t < 1.
                && let Some(from) = screens.0.as_ref()
            {
                let was = from.at(u, v, dark);
                cover = was + (cover - was) * t;
            }
            let wave = (grow * 1.45 - (1. - u) * 0.45).clamp(0., 1.);
            let pulse = 1. + swell * 0.24 * ((clock * 2.1 - u * 6.5 - v * 3.).sin() * 0.5 + 0.5);
            let r = twilight_ui::nova::dot(pitch * 0.48 * cover.clamp(0., 1.).sqrt() * u.powf(1.15) * wave * pulse);
            if r > 0.45 {
                let d = px(r * 2.);
                w.paint_quad(fill(Bounds::new(point(px(o.0 + x - r), px(o.1 + y - r)), size(d, d)), color).corner_radii(px(r)));
            }
            x -= pitch;
        }
    }
}

/// A record whose grooves are cut into one band per song, as wide as the song is long; the
/// band playing is tinted. The label's two halves show the turn.
#[allow(clippy::too_many_arguments)]
fn paint_record(
    w: &mut Window,
    o: (f32, f32),
    c: (f32, f32),
    r: f32,
    angle: f32,
    body: Hsla,
    label: (Hsla, Hsla),
    tint: Hsla,
    bands: &[Band],
    now: Option<usize>,
    hole: Hsla,
) {
    dot(w, o, c, r, body);
    let (outer, inner) = (r * 0.94, r * 0.42);
    let fine = hex(0xffffff).opacity(0.04);
    let mut g = outer;
    while g > inner {
        stroke_line(w, o, &circle_pts(c.0, c.1, g, 128), true, 0.6, fine);
        g -= 3.;
    }
    let total: f64 = bands.iter().map(|b| b.secs).sum();
    if total > 0. {
        let span = outer - inner;
        let mut acc = 0.;
        let mut last_gap = outer + 10.;
        for (i, band) in bands.iter().enumerate() {
            let r0 = outer - span * (acc / total) as f32;
            acc += band.secs;
            let r1 = outer - span * (acc / total) as f32;
            if Some(i) == now {
                let width = (r0 - r1 - 1.6).max(1.);
                stroke_line(w, o, &circle_pts(c.0, c.1, (r0 + r1) / 2., 160), true, width, tint);
            }
            // The smooth run-in between two songs.
            if i > 0 && last_gap - r0 > 2.4 {
                stroke_line(w, o, &circle_pts(c.0, c.1, r0, 160), true, 1.3, hex(0xffffff).opacity(0.15));
                last_gap = r0;
            }
        }
    }
    stroke_line(w, o, &circle_pts(c.0, c.1, r - 0.8, 160), true, 1.2, hex(0xffffff).opacity(0.07));
    let sheen = hex(0xffffff).opacity(0.07);
    for base in [-2.25_f32, -2.25 + PI] {
        let mut p = vec![c];
        p.extend(arc_pts(c.0, c.1, r * 0.96, base - 0.28, base + 0.28));
        fill_polys(w, o, &[p], sheen);
    }
    let lr = r * 0.36;
    dot(w, o, c, lr, label.0);
    let mut half = vec![c];
    half.extend(arc_pts(c.0, c.1, lr, angle, angle + PI));
    fill_polys(w, o, &[half], label.1);
    let m = angle + PI * 1.5;
    dot(w, o, (c.0 + lr * 0.62 * m.cos(), c.1 + lr * 0.62 * m.sin()), lr * 0.11, label.1);
    stroke_line(w, o, &circle_pts(c.0, c.1, lr, 96), true, 1., hex(0x000000).opacity(0.12));
    dot(w, o, c, (r * 0.03).max(2.4), hole);
}

/// The arm angle that sets the stylus at `rho` from the record's centre: the stylus sweeps
/// inwards monotonically between the rest angle and the line from the pivot to the centre.
fn aim(p: (f32, f32), reach: f32, c: (f32, f32), rho: f32, rest: f32) -> f32 {
    let dist = |a: f32| ((p.0 + reach * a.cos() - c.0).powi(2) + (p.1 + reach * a.sin() - c.1).powi(2)).sqrt();
    let (mut lo, mut hi) = (rest, (c.1 - p.1).atan2(c.0 - p.0));
    for _ in 0..24 {
        let mid = (lo + hi) / 2.;
        if dist(mid) > rho {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo + hi) / 2.
}

/// A tonearm: plinth, counterweight, tube and headshell, drawn flat.
#[allow(clippy::too_many_arguments)]
fn paint_arm(w: &mut Window, o: (f32, f32), p: (f32, f32), reach: f32, theta: f32, k: f32, base: Hsla, tube: Hsla, head: Hsla) {
    let dir = (theta.cos(), theta.sin());
    dot(w, o, p, 17. * k, base);
    stroke_line(w, o, &circle_pts(p.0, p.1, 17. * k, 48), true, 1.2, tube.opacity(tube.a * 0.3));
    let weight = (p.0 - dir.0 * reach * 0.2, p.1 - dir.1 * reach * 0.2);
    stroke_line(w, o, &[p, weight], false, 3.4 * k, tube);
    dot(w, o, weight, 8.5 * k, tube);
    let stylus = (p.0 + dir.0 * reach, p.1 + dir.1 * reach);
    let neck = (p.0 + dir.0 * reach * 0.86, p.1 + dir.1 * reach * 0.86);
    stroke_line(w, o, &[p, neck], false, 3.4 * k, tube);
    // The headshell, turned a little off the tube.
    let hd = theta + 0.38;
    let (hx, hy) = (hd.cos(), hd.sin());
    let (nx, ny) = (-hy, hx);
    let (len, half) = (reach * 0.17, reach * 0.034);
    let back = (stylus.0 - hx * len * 0.8, stylus.1 - hy * len * 0.8);
    let front = (stylus.0 + hx * len * 0.2, stylus.1 + hy * len * 0.2);
    stroke_line(w, o, &[neck, back], false, 3.4 * k, tube);
    fill_polys(
        w,
        o,
        &[vec![
            (back.0 + nx * half, back.1 + ny * half),
            (front.0 + nx * half, front.1 + ny * half),
            (front.0 - nx * half, front.1 - ny * half),
            (back.0 - nx * half, back.1 - ny * half),
        ]],
        head,
    );
    dot(w, o, p, 6.5 * k, tube);
    dot(w, o, p, 2.6 * k, base);
}

/// Three dots that spread a little as `k` goes from 0 to 1.
fn more_mark(color: Hsla, side: f32, k: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let gap = side * (0.28 + 0.06 * k);
            for i in -1..=1 {
                dot(w, o, (side / 2. + gap * i as f32, side / 2.), side * 0.085, color);
            }
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

/// Two sleeves, one behind the other; the front one slides off as `k` goes from 0 to 1.
fn versions_mark(color: Hsla, side: f32, k: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let s = side * 0.62;
            let d = side * (0.2 + 0.08 * k);
            let rect = |x: f32, y: f32| vec![(x, y), (x + s, y), (x + s, y + s), (x, y + s)];
            stroke_line(w, o, &rect(side - s - 1., 1.), true, 1.4, color.opacity(color.a * 0.55));
            stroke_line(w, o, &rect(side - s - 1. - d, 1. + d), true, 1.5, color);
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

/// An arrow pointing up and out, for links that open elsewhere; it lifts as `k` goes to 1.
fn out_mark(color: Hsla, side: f32, k: f32, width: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let m = side * 0.12 * k;
            let (x0, y0, x1, y1) = (side * 0.18 + m, side * 0.82 - m, side * 0.82 + m, side * 0.18 - m);
            stroke_line(w, o, &[(x0, y0), (x1, y1)], false, width, color);
            stroke_line(w, o, &[(x1 - side * 0.42, y1), (x1, y1), (x1, y1 + side * 0.42)], false, width, color);
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn band(secs: f64) -> Band {
        Band { id: String::new(), index: 0, title: String::new(), secs }
    }

    #[test]
    fn the_album_trip_counts_the_songs_before_the_one_playing() {
        let bands = [band(100.), band(200.), band(100.)];
        assert_eq!(album_trip(&bands, None, 0.5), 0.);
        assert!((album_trip(&bands, Some(1), 0.5) - 0.5).abs() < 1e-6);
        assert!((album_trip(&bands, Some(2), 1.) - 1.).abs() < 1e-6);
    }

    #[test]
    fn the_tonearm_reaches_the_requested_groove() {
        let s = 280.;
        let r = s * 0.46;
        let c = (s * 1.04, s * 0.5);
        let p = (c.0 + r * 0.95, c.1 - r * 0.98);
        let reach = r * 1.25;
        for rho in [r * 0.9, r * 0.66, r * 0.44] {
            let a = aim(p, reach, c, rho, 78_f32.to_radians());
            let d = ((p.0 + reach * a.cos() - c.0).powi(2) + (p.1 + reach * a.sin() - c.1).powi(2)).sqrt();
            assert!((d - rho).abs() < 0.5, "{d} vs {rho}");
        }
    }
}
