//! Echo genre detail: one genre's own page, in the language of the Echo home and song list.
//!
//! The page opens on a poster in the genre's colour: its name set very large, letter by
//! letter, its figures counting up and the two ways to play it. On the right hangs the genre's
//! cover, and between it and the words the genre's other albums are printed as a halftone in
//! the poster's ink, thinning out towards the name. Resting on an album develops it; while one
//! of the genre's songs plays, a slow swell rolls through the print. Along the poster's foot the
//! whole library runs as one ribbon, each genre as long as its share of the songs, this one lit;
//! moving to another genre slides the light along and crossfades the whole poster.
//!
//! Under the poster sit the other genres as chips, the search field with the sort and library
//! tools, the tags, the song count beside an A–Z strip whose bead glides to the chosen letter,
//! and the songs themselves in the Echo song list's rows. Selecting songs turns the strip into
//! a bar of their actions, in the genre's colour.
//!
//! Every function of the classic genre page is kept under its old id and audit record: the way
//! back, the genre switcher, play and shuffle, sort, refresh, the library tools, the tag filters
//! and tag tools, the combined query, the A–Z index, the bulk actions and the rows.

use super::LocalPagesView;
use super::catalog_table::control_raw;
use super::echo_kit::*;
use super::genre_echo::{UNKNOWN, faded_hues, hue_mark, hues_of, name_hue, rank, ribbon_widths, smooth, turn_plus};
use super::genres::Tile;
use super::library_css as css;
use super::song_echo::{Cols, ENTER_END, Paint, REVEAL_ROWS, STAGE_RADIUS, faders_mark, tag_mark, tn_accent_line, venn_mark};
use super::song_list::{AZ_INDEX_BUCKETS, az_bucket_audit_id, compute_letter_counts};
use super::tags::parse_tag_hex_color;
use super::types::*;
use super::{CurationAction, LibraryDetailSection};
use gpui::prelude::*;
use gpui::{
    Anchor, AnyElement, Bounds, BoxShadow, ClickEvent, Context, Div, FocusHandle, FontWeight, Hsla, ObjectFit, Role, SharedString, Stateful,
    Window, anchored, canvas, deferred, div, fill, img, point, px, size,
};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::f32::consts::{PI, TAU};
use std::rc::Rc;
use std::time::Instant;
use twilight_theme::ThemeIconSlot;
use twilight_ui::{ActiveLocaleState, ActiveThemeState, ThemeIcon, UiLocale, l, resolve_image_source};

/// Gap between the album tiles on the poster's wall.
const TILE_GAP: f32 = 8.;
/// Halftone dots along a tile's side.
const TILE_DOTS: usize = 16;
/// Ribbon segment height at rest; also its shortest length, so small genres become dots.
const BAR_H: f32 = 10.;
/// Ribbon segment height under the pointer.
const BAR_PEAK: f32 = 24.;
const BAR_GAP: f32 = 4.;
/// The ribbon and its caption.
const BAND_H: f32 = BAR_PEAK + 8. + 20.;
/// Wavelength of the swell that rolls through the print while the genre plays.
const WAVE: f32 = 210.;
/// Below this width the poster stacks and drops its cover and wall.
const NARROW: f32 = 760.;

/// When the page opened and when the genre on it last changed.
struct Visit {
    name: String,
    page: Instant,
    at: Instant,
    /// The genre was reached from another genre on this page, not from outside.
    switched: bool,
}

/// When the current listing started showing, so a new search or genre reveals its rows again.
struct ListRun {
    key: String,
    at: Instant,
    delay: f32,
}

/// How far the print's swell has travelled; it runs only while the genre plays.
struct Flow {
    d: f64,
    at: Instant,
}

/// One of the genre's albums.
#[derive(Clone)]
struct Pick {
    id: String,
    title: String,
    artist: String,
    url: Option<String>,
    tracks: usize,
}

/// What the page derives from the model, kept until its inputs change.
struct Facts {
    key: (u64, usize, usize, String, String),
    picks: Rc<Vec<Pick>>,
    artists: usize,
    letters: Rc<Vec<(char, usize)>>,
}

/// One halftone print on the poster.
struct Print {
    left: f32,
    top: f32,
    side: f32,
    dots: usize,
    screen: Rc<Screen>,
    hv: f32,
    k: f32,
}

/// The wide poster's layout.
#[derive(Clone, Copy)]
struct Geo {
    w: f32,
    h: f32,
    pad: f32,
    /// The cover's side and left edge; it sits at the top right.
    s: f32,
    cx: f32,
    /// The words' column width.
    tw: f32,
    tile: f32,
    cols: usize,
    band_top: f32,
}

fn geo(cw: f32, vh: f32) -> Geo {
    let pad = 40.;
    let h = (vh * 0.52).clamp(430., 500.);
    let band_top = h - pad + 6. - BAND_H;
    let s = (band_top - 30. - pad).min(cw * 0.3).max(150.);
    let cx = cw - pad - s;
    let tw = (cw * 0.42).clamp(300., 540.);
    let tile = (s - TILE_GAP) / 2.;
    let from = pad + tw + 16.;
    let first = cx - TILE_GAP - tile;
    let cols = if first < from { 0 } else { (((first - from) / (tile + TILE_GAP)).floor() as usize + 1).min(6) };
    Geo { w: cw, h, pad, s, cx, tw, tile, cols, band_top }
}

impl Geo {
    /// A wall tile's top-left corner: two rows, filling leftwards from the cover.
    fn tile_at(&self, i: usize) -> (f32, f32) {
        let (col, row) = (i / 2, i % 2);
        (self.cx - (col as f32 + 1.) * (self.tile + TILE_GAP), self.pad + row as f32 * (self.tile + TILE_GAP))
    }
    /// How strongly the print inks at `x`: fully by the cover, fading out towards the words.
    fn fade(&self, x: f32) -> f32 {
        let start = self.pad + self.tw * 0.7;
        smooth((x - start) / ((self.cx - start) * 0.8).max(1.))
    }
    /// The leftmost a print may reach without running under the words.
    fn clear_x(&self) -> f32 {
        self.pad + self.tw + 16.
    }
}

/// Everything the page's parts share for one frame.
struct Gd {
    k: Kit,
    tn: Tone,
    /// The genre's colour field, which the poster is printed in.
    f: Field,
    /// `mo.enter` restarts with each genre; `page` runs from when the page opened.
    mo: Mo,
    page: Beat,
    locale: UiLocale,
    switched: bool,
}

/// What the poster shows.
struct Stage<'a> {
    name: &'a str,
    cover: Option<&'a str>,
    screen: Option<Rc<Screen>>,
    picks: &'a [Pick],
    ranked: &'a [&'a Tile],
    songs: usize,
    albums: usize,
    artists: usize,
    genres: usize,
    /// The song in the player, when it belongs to this genre.
    ours: Option<&'a LibraryTrackItem>,
    /// One of the genre's songs is playing.
    playing: bool,
    pause_k: f32,
    progress: f32,
    /// Songs listed below; play and shuffle need some.
    total: usize,
    /// The poster is on screen, so its loops may run.
    live: bool,
}

/// Whether an album's genre tag names `name`, whole or as one of several.
fn in_genre(genre: Option<&str>, name: &str) -> bool {
    let g = genre.map(str::trim).unwrap_or("");
    if g.is_empty() {
        return name == UNKNOWN;
    }
    g.eq_ignore_ascii_case(name) || g.split([',', ';', '、', '，', '；']).map(str::trim).any(|p| p.eq_ignore_ascii_case(name))
}

/// The headline size for a genre's name: one line when it fits, else two.
fn name_size(name: &str, tw: f32, narrow: bool) -> f32 {
    use twilight_ui::nova;
    // The sizes are stock; the look's title scale applies to the one chosen, and the fit is
    // measured at the size the text helper finally sets.
    // The width estimate runs a little narrow for bold Latin, hence the margin.
    let fits = |s: f32, room: f32| text_width(name, nova::text(nova::title(s))) * 1.12 <= room;
    let one: &[f32] = if narrow { &[60., 52., 44., 38., 32.] } else { &[100., 88., 76., 66., 58.] };
    if let Some(s) = one.iter().copied().find(|s| fits(*s, tw)) {
        return nova::title(s);
    }
    let two: &[f32] = if narrow { &[40., 34., 30., 26.] } else { &[52., 46., 40., 36., 32.] };
    nova::title(two.iter().copied().find(|s| fits(*s, tw * 1.8)).unwrap_or(two[two.len() - 1]))
}

/// A headline set letter by letter, each rising into place a beat after the one before. Latin
/// words stay whole when the line wraps; CJK may break anywhere.
fn spelled(text: &str, font_px: f32, color: Hsla, b: &Beat, at: f32) -> AnyElement {
    let lh = (font_px * 1.06).round();
    if text.chars().count() > 24 {
        return rise(hei(font_px, FontWeight::BOLD).line_height(px(lh)).text_color(color).child(text.to_string()), b.out(at, 0.9), font_px * 0.3);
    }
    let mut words: Vec<(String, bool)> = Vec::new();
    let mut cur = String::new();
    for c in text.chars() {
        if c == ' ' {
            if !cur.is_empty() {
                words.push((std::mem::take(&mut cur), true));
            } else if let Some(last) = words.last_mut() {
                last.1 = true;
            }
        } else if c.is_ascii() {
            cur.push(c);
        } else {
            if !cur.is_empty() {
                words.push((std::mem::take(&mut cur), false));
            }
            words.push((c.to_string(), false));
        }
    }
    if !cur.is_empty() {
        words.push((cur, false));
    }
    let mut row = div().w_full().flex().flex_wrap().items_end();
    let mut i = 0usize;
    for (word, space) in words {
        let mut wd = div().flex().flex_shrink_0();
        for c in word.chars() {
            let k = b.out(at + i as f32 * 0.035, 0.8);
            let glyph = hei(font_px, FontWeight::BOLD).line_height(px(lh)).whitespace_nowrap().text_color(color).child(c.to_string());
            wd = wd.child(rise(glyph, k, font_px * 0.4));
            i += 1;
        }
        if space {
            wd = wd.mr(px(font_px * 0.24));
        }
        row = row.child(wd);
    }
    row.into_any_element()
}

/// A left-pointing arrow, the way back.
fn back_mark(color: Hsla, width: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let (bw, bh) = (b.size.width.as_f32(), b.size.height.as_f32());
            let y = bh / 2.;
            let head = bh * 0.42;
            stroke_line(w, o, &[(1., y), (bw - 0.5, y)], false, width, color);
            stroke_line(w, o, &[(1. + head, y - head), (1., y), (1. + head, y + head)], false, width, color);
        },
    )
}

/// Three bars, longest first; they turn the other way round as `k` goes to 1.
fn sort_mark(color: Hsla, side: f32, k: f32, width: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            for (y, a, z) in [(0.24, 1.0, 0.42), (0.5, 0.71, 0.71), (0.76, 0.42, 1.0)] {
                let len = a + (z - a) * k;
                let y = (y * side).round() + 0.5;
                stroke_line(w, o, &[(1., y), (1. + (side - 2.) * len, y)], false, width, color);
            }
        },
    )
    .size(px(side))
}

/// Dark or white text for a filled chip of colour `c`.
fn ink_on(c: Hsla) -> Hsla {
    let r = c.to_rgb();
    if 0.2126 * r.r + 0.7152 * r.g + 0.0722 * r.b > 0.6 { hex(0x15171c) } else { hex(0xffffff) }
}

impl LocalPagesView {
    pub(super) fn render_genre_detail_echo(&self, search_focus: FocusHandle, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let k = Kit::new(w, cx);
        let name = self.model.active_genre.clone().unwrap_or_default();

        // Two timelines: the page's, and the genre's, which starts again on every switch.
        let on = self.catalog_motion_ms > 120 && !cx.reduce_motion() && self.home_visual_frame.is_none();
        let visit = w.use_keyed_state("gd-echo-entrance", cx, |_, _| Visit { name: String::new(), page: Instant::now(), at: Instant::now(), switched: false });
        let (page_t, genre_t, switched) = visit.update(cx, |v, _| {
            if v.name != name {
                v.switched = !v.name.is_empty();
                v.name = name.clone();
                v.at = Instant::now();
            }
            (v.page.elapsed().as_secs_f32(), v.at.elapsed().as_secs_f32(), v.switched)
        });
        // As `Mo::entrance`: the look's pace scales every clock, and with the entrance off
        // the page starts settled.
        let pace = twilight_ui::nova::pace();
        let entering = on && twilight_ui::nova::entrance();
        let clock = self.home_visual_frame.unwrap_or_else(|| self.home_animation_started.elapsed().as_secs_f32() * pace);
        let mo = Mo { on, enter: if entering { genre_t * pace } else { 100. }, clock, vh: w.viewport_size().height.as_f32(), want: Rc::new(Cell::new(false)) };
        let page_t = if entering { page_t * pace } else { 100. };
        if on && (mo.enter < ENTER_END || page_t < ENTER_END) {
            mo.want.set(true);
        }

        // The genre and its colours: its cover's once loaded, else its name's.
        let all = self.genre_tiles_matching("");
        let ranked = rank(&all);
        let tile = all.iter().find(|t| t.name == name);
        let summary = self.model.genres.iter().find(|g| g.name == name);
        let cover = tile
            .and_then(|t| t.cover.clone())
            .filter(|u| !u.trim().is_empty())
            .or_else(|| summary.and_then(|s| s.cover_url.clone()).filter(|u| !u.trim().is_empty()));
        let found = hues_of(&name, cover.as_deref(), w, cx);
        let screen = match cover {
            Some(_) => found.as_ref().map(|x| x.2.clone().unwrap_or_else(spot_screen)),
            None => Some(spot_screen()),
        };
        let hues = faded_hues("gd-echo-tone".into(), found.map(|(key, h, _)| (key, h)), hue_set(&[], name_hue(&name)), &mo, w, cx);
        let f = color_field(hues, k.dark);
        let tn = tone(hues, k.page, k.dark);

        let width_state = w.use_keyed_state("library-content-width", cx, |_, _| None::<f32>);
        let host_w = (width_state.read(cx).unwrap_or(w.viewport_size().width.as_f32()) - 10.).max(0.);
        let side = twilight_ui::nova::margin((host_w * 0.042).clamp(24., 64.));
        let cw = (host_w.min(twilight_ui::nova::column(1440.)) - side * 2.).max(280.);

        // Rows: the database source when there is one, otherwise the filtered model.
        let query = self.model.search_query.trim().to_lowercase();
        let local = self.library_rows.is_none().then(|| self.filtered_tracks(&query, w, cx));
        let total = self.library_rows.as_ref().map_or_else(|| local.as_ref().map_or(0, |v| v.len()), |s| s.total);
        let cur = &self.model.curation;
        let narrowed = !query.is_empty() || cur.active_letter.is_some() || cur.active_tag_filter_id.is_some();
        let (picks, artists, letters) = self.gd_facts(&name, &query, w, cx);
        let songs = summary.map(|s| s.track_count).filter(|n| *n > 0).or_else(|| tile.map(|t| t.count).filter(|n| *n > 0)).unwrap_or(total);
        let albums = summary.map(|s| s.album_count).filter(|n| *n > 0).unwrap_or(picks.len());

        // Playback.
        let ours = self.gd_ours(&name);
        let active = self.model.active_track_id.clone();
        let playing = self.model.playback.is_playing && active.is_some();
        let pause_k = glide("gd-echo-pause", if playing { 1. } else { 0. }, 0.36, &mo, w, cx);
        let pos = self.list_position(active.as_deref().unwrap_or(""), &mo, w, cx);
        let dur = self.model.playback.duration_sec;
        let progress = if dur > 0. { (pos / dur).clamp(0., 1.) as f32 } else { 0. };

        // The listing's reveal restarts whenever what it lists changes.
        let list_key = format!("{name}|{query}|{:?}|{}|{:?}", cur.active_letter, self.model.sort_label, cur.active_tag_filter_id);
        let run = {
            let key = list_key.clone();
            w.use_keyed_state("gd-echo-list-run", cx, move |_, _| ListRun { key, at: Instant::now(), delay: 0.9 })
        };
        let (list_t, list_delay) = run.update(cx, |r, _| {
            if r.key != list_key {
                r.key = list_key.clone();
                r.at = Instant::now();
                r.delay = 0.1;
            }
            (r.at.elapsed().as_secs_f32(), r.delay)
        });
        let list_t = if entering { list_t * pace } else { 100. };
        if list_t < list_delay + 0.8 + REVEAL_ROWS as f32 * 0.028 {
            mo.want.set(true);
        }

        let selecting = self.selection.selected_count() > 0;
        let check_k = glide("gd-echo-check", if selecting { 1. } else { 0. }, 0.4, &mo, w, cx);
        let cols = Cols { album: cw >= 720., quality: cw >= 980., narrow: cw < 600., cover: true };

        let scroll = self.table_scroll.0.borrow().base_handle.clone();
        if let Some(panel) = &self.people_search {
            panel.update(cx, |panel, _| panel.host_scroll = scroll.clone());
        }
        let live = -scroll.offset().y.as_f32() < twilight_ui::nova::space(76.) + 500.;

        let g = Gd { k, tn, f, mo: mo.clone(), page: mo.beat(Some(page_t)), locale, switched };
        let stage = Stage {
            name: &name,
            cover: cover.as_deref(),
            screen,
            picks: &picks,
            ranked: &ranked,
            songs,
            albums,
            artists,
            genres: self.model.genres.len().max(all.len()),
            ours: ours.as_ref(),
            playing: ours.is_some() && playing,
            pause_k,
            progress,
            total,
            live,
        };
        let poster = self.gd_poster(&g, &stage, cw, w, cx);
        let switcher = self.gd_switcher(&g, &name, cw, w, cx);
        let toolbar = self.gd_toolbar(&g, cw, search_focus, w, cx);
        let tags = self.gd_tags(&g, w, cx);
        let focus_controls = (cur.legacy_focus_ast.is_some() && cur.legacy_focus_editable)
            .then(|| self.render_legacy_focus_controls(k.lift.to_rgb(), k.hair.to_rgb(), k.field.to_rgb(), w, cx).into_any_element());
        let rail = if selecting { self.gd_selection(&g, w, cx) } else { self.gd_rail(&g, total, narrowed, &letters, cw, w, cx) };
        let heading = (total > 0).then(|| self.list_heading(&k, &tn, cols, check_k, total, locale));

        // The people card is a scoped library component; host it under its own `.song-echo`
        // node so it picks up the flat echo rules, as the song list does.
        let people = self.people_search.clone().map(|p| {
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

        let body = if total == 0 {
            self.list_empty(&k, &tn, &mo, narrowed, locale, w, cx)
        } else {
            let paint = Paint {
                k,
                tn,
                locale,
                on,
                clock,
                vh: mo.vh,
                list_t,
                list_delay,
                cols,
                selecting,
                check_k,
                active: active.clone(),
                playing,
                pause_k,
                progress,
            };
            self.album_rows(paint, local, total, cx)
        };

        let column = div()
            .w_full()
            .max_w(px(twilight_ui::nova::column(1440.)))
            .mx_auto()
            .px(px(side))
            .pt(px(twilight_ui::nova::space(76.)))
            .pb(px(136.))
            .flex()
            .flex_col()
            .font_family(twilight_ui::nova::hei())
            .text_color(k.ink)
            .child(poster)
            .when_some(switcher, |d, s| d.child(div().mt(px(twilight_ui::nova::space(18.))).child(s)))
            .child(div().mt(px(twilight_ui::nova::space(26.))).child(toolbar))
            .child(div().mt(px(twilight_ui::nova::space(14.))).child(tags))
            .when_some(focus_controls, |d, el| d.child(div().mt(px(twilight_ui::nova::space(18.))).child(el)))
            .child(div().mt(px(twilight_ui::nova::space(10.))).child(rail))
            .when_some(self.online_catalog.as_ref(), |d, s| d.child(div().mt(px(twilight_ui::nova::space(10.))).child(super::online_catalog::panel(s, k.dark, cx))))
            .when_some(people, |d, p| d.child(p))
            .when_some(heading, |d, h| d.child(div().mt(px(twilight_ui::nova::space(10.))).child(h)))
            .child(div().mt(px(6.)).w_full().flex().flex_col().child(body));

        let page = css::surface(
            div()
                .id("library-page-scroll")
                .track_scroll(&scroll)
                .overflow_y_scroll()
                .overflow_x_hidden()
                .size_full()
                .bg(twilight_ui::nova::page_paper(k.page, w, cx))
                .child(column),
            "div",
            &["song-echo"],
        )
        .observe_bounds(|bounds, _, cx| twilight_ui::audit::record("people-card-bounds".into(), vec![bounds], cx));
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
        let host = div().relative().size_full().child(page).child(
            div()
                .absolute()
                .top_0()
                .right_0()
                .bottom_0()
                .w(px(10.))
                .child(twilight_ui::OverlayScrollbar::from_scroll_handle("library-page-scrollbar", &scroll).near(near)),
        );
        if mo.want.get() {
            w.request_animation_frame();
        }
        super::catalog_table::locator(host, self, w, cx).into_any_element()
    }

    /// The genre's albums, its artist count and the A–Z counts, cached across frames.
    fn gd_facts(&self, name: &str, query: &str, w: &mut Window, cx: &mut Context<Self>) -> (Rc<Vec<Pick>>, usize, Rc<Vec<(char, usize)>>) {
        let m = &self.model;
        let key = (m.content_revision, m.albums.len(), m.tracks.len(), name.to_string(), query.to_string());
        let state = w.use_keyed_state("gd-echo-facts", cx, |_, _| None::<Facts>);
        if let Some(f) = state.read(cx).as_ref().filter(|f| f.key == key) {
            return (f.picks.clone(), f.artists, f.letters.clone());
        }
        let mut picks: Vec<Pick> = m
            .albums
            .iter()
            .filter(|a| in_genre(a.genre.as_deref(), name))
            .map(|a| Pick {
                id: a.id.clone(),
                title: a.title.clone(),
                artist: a.artist.clone(),
                url: a.cover_url.clone().filter(|u| !u.trim().is_empty()),
                tracks: a.track_count,
            })
            .collect();
        // Albums with covers first, the fuller ones before the rest.
        picks.sort_by(|a, b| b.url.is_some().cmp(&a.url.is_some()).then_with(|| b.tracks.cmp(&a.tracks)));
        let mut people: HashSet<String> = HashSet::new();
        if self.library_rows.is_none() {
            for t in &m.tracks {
                let a = t.artist.trim().to_lowercase();
                if !a.is_empty() {
                    people.insert(a);
                }
            }
        }
        if people.is_empty() {
            for p in &picks {
                let a = p.artist.trim().to_lowercase();
                if !a.is_empty() {
                    people.insert(a);
                }
            }
        }
        let letters = if !m.curation.letter_counts.is_empty() {
            m.curation.letter_counts.clone()
        } else {
            compute_letter_counts(
                m.tracks
                    .iter()
                    .filter(|t| {
                        query.is_empty()
                            || t.title.to_lowercase().contains(query)
                            || t.artist.to_lowercase().contains(query)
                            || t.album.to_lowercase().contains(query)
                    })
                    .map(|t| t.title.as_str()),
            )
        };
        let (picks, letters) = (Rc::new(picks), Rc::new(letters));
        let artists = people.len();
        state.update(cx, |s, _| *s = Some(Facts { key, picks: picks.clone(), artists, letters: letters.clone() }));
        (picks, artists, letters)
    }

    /// The song in the player, when it belongs to this genre.
    fn gd_ours(&self, name: &str) -> Option<LibraryTrackItem> {
        let m = &self.model;
        let id = m.active_track_id.as_deref()?;
        let track = m
            .active_track
            .as_ref()
            .filter(|t| t.id == id)
            .or_else(|| [&m.tracks, &m.recent_tracks, &m.added_tracks].iter().find_map(|p| p.iter().find(|t| t.id == id)))?;
        let listed = self.library_rows.is_none() && m.tracks.iter().any(|t| t.id == id);
        let by_album = m.albums.iter().find(|a| a.title.trim() == track.album.trim()).is_some_and(|a| in_genre(a.genre.as_deref(), name));
        (listed || by_album).then(|| track.clone())
    }

    // -----------------------------------------------------------------------------------------
    // The poster
    // -----------------------------------------------------------------------------------------

    fn gd_poster(&self, g: &Gd, st: &Stage, cw: f32, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (f, locale) = (g.f, g.locale);
        let mo = &g.mo;
        let b = mo.beat(Some(mo.enter));
        let narrow = cw < NARROW;
        let geo = geo(cw, mo.vh);

        // ---- the wall: the genre's other albums, printed leftwards from the cover
        let wall: Vec<&Pick> = if narrow {
            Vec::new()
        } else {
            st.picks.iter().filter(|p| p.url.is_some() && p.url.as_deref() != st.cover).take(geo.cols * 2).collect()
        };
        let seen = w.use_keyed_state("gd-echo-seen", cx, |_, _| HashMap::<String, Instant>::new());
        let mut prints: Vec<Print> = Vec::with_capacity(wall.len() + 1);
        let mut tiles: Vec<AnyElement> = Vec::with_capacity(wall.len());
        let mut focus: Option<(f32, usize)> = None;
        for (i, p) in wall.iter().enumerate() {
            let Some(url) = p.url.clone() else { continue };
            let (left, top) = geo.tile_at(i);
            let (state, hv) = hover(format!("gd-echo-hv-wall-{i}"), mo, w, cx);
            if let Some(screen) = cover_info(&url, w, cx).ok().and_then(|info| info.screen.clone()) {
                // A cover that loads late inks in rather than popping up.
                let k_in = if !mo.on {
                    1.
                } else {
                    let at = seen.update(cx, |s, _| {
                        if s.len() > 256 {
                            s.clear();
                        }
                        *s.entry(url.clone()).or_insert_with(Instant::now)
                    });
                    let x = at.elapsed().as_secs_f32() / 0.9;
                    if x < 1. {
                        mo.want.set(true);
                    }
                    expo(x)
                };
                prints.push(Print { left, top, side: geo.tile, dots: TILE_DOTS, screen, hv, k: k_in });
            }
            // Tiles too faint to read are not offered to the pointer.
            if geo.fade(left + geo.tile / 2.) < 0.2 {
                continue;
            }
            if hv > focus.map_or(0.001, |f| f.0) {
                focus = Some((hv, i));
            }
            let develop = cubic_io(((hv - 0.12) / 0.88).clamp(0., 1.));
            let photo = (develop > 0.002).then(|| {
                posed(
                    img(resolve_image_source(&url)).size(px(geo.tile)).rounded(twilight_ui::nova::rad(8.)).object_fit(ObjectFit::Cover).opacity(develop),
                    0.92 + 0.08 * develop,
                    0.,
                    0.,
                )
            });
            let act = self.actions.clone();
            let id = p.id.clone();
            let label = if p.artist.trim().is_empty() { p.title.clone() } else { format!("{} · {}", p.title, p.artist) };
            tiles.push(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .size(px(geo.tile))
                    .children(photo)
                    .child(
                        div()
                            .id(SharedString::from(format!("gd-wall-{i}")))
                            .absolute()
                            .inset_0()
                            .role(Role::Link)
                            .aria_label(label)
                            .cursor_pointer()
                            .on_hover(track_hover(&state))
                            .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::OpenAlbum(id.clone()))),
                    )
                    .into_any_element(),
            );
        }
        // Without other covers to hang, the genre's own cover echoes beside itself; pure
        // ornament the look can turn off.
        if !narrow && wall.is_empty() && geo.cx - TILE_GAP - geo.s >= geo.clear_x() && twilight_ui::nova::halftone() {
            if let Some(screen) = st.screen.clone() {
                prints.push(Print { left: geo.cx - TILE_GAP - geo.s, top: geo.pad, side: geo.s, dots: 28, screen, hv: 0., k: 1. });
            }
        }

        // The swell that rolls through the print while the genre plays.
        let play_k = glide("gd-echo-play", if st.playing { 1. } else { 0. }, 0.7, mo, w, cx);
        if st.live && st.playing && mo.on {
            mo.want.set(true);
        }
        let travelled = {
            let state = w.use_keyed_state("gd-echo-flow", cx, |_, _| Flow { d: 0., at: Instant::now() });
            // An ambient swell: paced by the look, and still when ambient motion is off.
            let speed = (34. * play_k * twilight_ui::nova::pace()) as f64;
            let on = mo.on && twilight_ui::nova::ambient();
            state.update(cx, |fl, _| {
                let dt = fl.at.elapsed().as_secs_f64().min(0.1);
                fl.at = Instant::now();
                if on {
                    fl.d += dt * speed;
                }
                fl.d
            })
        };
        let phase = (travelled % WAVE as f64) as f32;
        let swell = 0.42 * play_k;
        let grow = b.lin(0.18, 1.6);
        let cover_k = b.out(0.08, 1.0);
        let (ink_c, inv) = (f.ink, !f.light);
        let reach = (geo.cx - (geo.pad + geo.tw * 0.7)).max(1.);
        let bar = (!narrow && st.ours.is_some()).then_some((st.progress, cover_k));
        let (bar_bg, bar_fg) = (f.faint, f.text);
        let art = canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                if !bounds.intersects(&w.content_mask().bounds) {
                    return;
                }
                let o = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
                for pr in &prints {
                    // The look's density re-screens each print over the same square.
                    let dots = ((pr.side / twilight_ui::nova::pitch(pr.side / pr.dots as f32)).round() as usize).max(1);
                    let n = dots as f32;
                    let p = pr.side / n;
                    for j in 0..dots {
                        for i in 0..dots {
                            let (u, v) = ((i as f32 + 0.5) / n, (j as f32 + 0.5) / n);
                            let (dx, dy) = (pr.left + (i as f32 + 0.5) * p, pr.top + (j as f32 + 0.5) * p);
                            let fade = geo.fade(dx);
                            let fade = fade + (1. - fade) * pr.hv;
                            if fade <= 0.002 {
                                continue;
                            }
                            let ink = pr.screen.at(u, v, inv);
                            if ink <= 0.002 {
                                continue;
                            }
                            // Entrance: the print spreads outwards from the cover.
                            let away = geo.cx - dx;
                            let e = expo(grow * 1.9 - away.max(0.) / reach * 0.9) * pr.k;
                            let roll = 1. + swell * (TAU * (away - phase) / WAVE).sin();
                            let area = ((ink * fade).clamp(0., 1.) * (0.86 + 0.14 * pr.hv) * roll).min(1.) * e;
                            let r = twilight_ui::nova::dot(p * 0.48 * area.sqrt());
                            if r < 0.4 || !clear_of_corners(dx, dy, r, geo.w, geo.h, STAGE_RADIUS) {
                                continue;
                            }
                            let d = px(r * 2.);
                            w.paint_quad(fill(Bounds::new(point(px(o.0 + dx - r), px(o.1 + dy - r)), size(d, d)), ink_c).corner_radii(px(r)));
                        }
                    }
                }
                // The playing song's progress, a hairline under the cover.
                if let Some((ratio, a)) = bar {
                    let y = geo.pad + geo.s + 14.;
                    let line = |w: &mut Window, len: f32, c: Hsla| {
                        w.paint_quad(fill(Bounds::new(point(px(o.0 + geo.cx), px(o.1 + y)), size(px(len), px(2.))), c).corner_radii(px(1.)));
                    };
                    line(w, geo.s, bar_bg.opacity(a));
                    if ratio > 0.001 {
                        line(w, geo.s * ratio.min(1.), bar_fg.opacity(a));
                    }
                }
            },
        )
        .absolute()
        .left_0()
        .top_0()
        .w(px(cw))
        .h(px(geo.h));

        // ---- the words
        let tw = if narrow { cw - 56. } else { geo.tw };
        let title = spelled(st.name, name_size(st.name, tw, narrow), f.text, &b, 0.1);

        // The genre in figures, counting up; a switch glides them from the last genre's.
        let ck = if g.switched { 1. } else { b.out(0.25, 1.4) };
        let count = |key: &'static str, v: usize, w: &mut Window, cx: &mut Context<Self>| {
            (glide(key, v as f32, 0.8, mo, w, cx) * ck).round().max(0.) as u64
        };
        let songs_n = count("gd-echo-fig-songs", st.songs, w, cx);
        let albums_n = count("gd-echo-fig-albums", st.albums, w, cx);
        let artists_n = count("gd-echo-fig-artists", st.artists, w, cx);
        let num_px = twilight_ui::nova::title(22.);
        let num = |s: String| figure(num_px, FontWeight::SEMIBOLD).line_height(px((num_px * 28. / 22.).round())).text_color(f.text).child(s);
        let word = |s: &'static str| hei(14., FontWeight::MEDIUM).line_height(px(28.)).whitespace_nowrap().text_color(f.soft).child(s);
        let mut facts = div().mt(px(12.)).flex().flex_wrap().items_end().gap_x(px(6.)).gap_y(px(2.));
        facts = facts.child(num(grouped(songs_n))).child(word(l(locale, "首歌曲", "songs")));
        if st.albums > 0 {
            facts = facts.child(word("·")).child(num(grouped(albums_n))).child(word(l(locale, "张专辑", "albums")));
        }
        if st.artists > 0 {
            facts = facts.child(word("·")).child(num(grouped(artists_n))).child(word(l(locale, "位艺术家", "artists")));
        }

        // What is playing; while the pointer rests on the wall, the album under it.
        let ak = focus.map_or(0., |(hv, _)| cubic_io(hv));
        let mut now = div().relative().w_full().h(px(20.));
        if let Some(t) = st.ours {
            let state = if st.playing { l(locale, "正在播放", "Now playing") } else { l(locale, "已暂停", "Paused") };
            let text = if t.artist.trim().is_empty() { t.title.clone() } else { format!("{} · {}", t.title, t.artist) };
            let layer = div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(hei(13., FontWeight::SEMIBOLD).line_height(px(20.)).flex_shrink_0().text_color(f.text).child(state))
                .child(hei(13., FontWeight::MEDIUM).line_height(px(20.)).min_w_0().truncate().text_color(f.soft).child(text));
            now = now.child(posed(layer.opacity(1. - ak), 1., 0., -6. * ak));
        }
        if let Some((_, i)) = focus
            && ak > 0.001
        {
            let p = wall[i];
            let text = if p.artist.trim().is_empty() { p.title.clone() } else { format!("{} · {}", p.title, p.artist) };
            let layer = div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(arrow(f.text, 1.5).w(px(14.)).h(px(9.)).flex_shrink_0())
                .child(hei(13., FontWeight::SEMIBOLD).line_height(px(20.)).flex_shrink_0().text_color(f.text).child(l(locale, "打开专辑", "Open album")))
                .child(hei(13., FontWeight::MEDIUM).line_height(px(20.)).min_w_0().truncate().text_color(f.soft).child(text));
            now = now.child(posed(layer.opacity(ak), 1., 0., 6. * (1. - ak)));
        }

        let enabled = st.total > 0;
        let pills = div()
            .mt(px(18.))
            .flex()
            .flex_wrap()
            .gap(px(10.))
            .child(self.gd_pill(g, "sl-play-all", l(locale, "播放全部", "Play All"), true, enabled, LocalPagesAction::PlayAllTracks, w, cx))
            .child(self.gd_pill(g, "sl-shuffle", l(locale, "随机播放", "Shuffle"), false, enabled, LocalPagesAction::ShuffleAllTracks, w, cx));
        let back = rise(div().flex().child(self.gd_back(g, st.genres, w, cx)), g.page.out(0.12, 0.8), 10.);
        let now = (st.ours.is_some() || focus.is_some()).then(|| rise(now, b.out(0.34, 0.8), 8.));
        let facts = rise(facts, b.out(0.28, 0.9), 12.);
        let pills = rise(pills, b.out(0.4, 0.9), 12.);
        let band_w = if narrow { cw - 56. } else { cw - geo.pad * 2. };
        let band = self.gd_band(g, st, band_w, w, cx);

        if narrow {
            let panel = div()
                .w_full()
                .rounded(twilight_ui::nova::rad(STAGE_RADIUS))
                .bg(f.bg)
                .p(px(28.))
                .flex()
                .flex_col()
                .on_children_prepainted(record("gd-echo-poster"))
                .child(back)
                .child(div().mt(px(26.)).child(title))
                .child(facts)
                .when_some(now, |d, n| d.child(div().mt(px(14.)).child(n)))
                .child(pills)
                .child(div().mt(px(28.)).child(band));
            return rise(panel, g.page.out(0., 0.8), 18.);
        }

        // ---- the cover: a flat square proof; clicking it plays the genre, or pauses it
        let sleeve = {
            let s = geo.s;
            let radius = 14.;
            let enabled = st.ours.is_some() || st.total > 0;
            let (sv_state, sv_hv) = hover("gd-echo-hv-sleeve", mo, w, cx);
            let sv_hv = if enabled { sv_hv } else { 0. };
            let face = match st.cover {
                Some(url) => img(resolve_image_source(url)).absolute().inset_0().size_full().rounded(px(radius)).object_fit(ObjectFit::Cover).into_any_element(),
                None => div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(hei((s * 0.42).round(), FontWeight::BLACK).line_height(px((s * 0.46).round())).text_color(f.text.opacity(0.9)).child(initial(st.name)))
                    .into_any_element(),
            };
            let pause = if st.ours.is_some() { st.pause_k } else { 0. };
            let button = div()
                .absolute()
                .left(px(s / 2. - 32.))
                .top(px(s / 2. - 32.))
                .size(px(64.))
                .rounded_full()
                .bg(f.pill)
                .flex()
                .items_center()
                .justify_center()
                .child(posed(play_pause_mark(f.on_pill, 20., pause), 1., if pause > 0.5 { 0. } else { 2. }, 0.));
            let (action, aria) = match st.ours {
                Some(t) if st.playing => (LocalPagesAction::TogglePlayPauseHero(t.id.clone()), l(locale, "暂停", "Pause").to_string()),
                Some(t) => (LocalPagesAction::TogglePlayPauseHero(t.id.clone()), format!("{} {}", l(locale, "继续播放", "Resume"), t.title)),
                None => (LocalPagesAction::PlayAllTracks, format!("{} {}", l(locale, "播放", "Play"), st.name)),
            };
            let act = self.actions.clone();
            let mut el = div()
                .id("gd-echo-sleeve")
                .role(Role::Button)
                .aria_label(aria)
                .relative()
                .size(px(s))
                .rounded(px(radius))
                .overflow_hidden()
                .bg(f.plate)
                .child(face)
                .child(div().absolute().inset_0().bg(hex(0x000000).opacity(0.18 * sv_hv)))
                .child(posed(button.opacity(sv_hv), 0.7 + 0.3 * sv_hv, 0., 0.));
            if enabled {
                el = el.cursor_pointer().on_hover(track_hover(&sv_state)).on_click(move |_, _, _| act.dispatch(&action));
            }
            div()
                .absolute()
                .left(px(geo.cx))
                .top(px(geo.pad))
                .size(px(s))
                .child(posed(el.opacity(cover_k), (0.94 + 0.06 * cover_k) * (1. + 0.02 * sv_hv), 0., 8. * (1. - cover_k)))
        };

        let words_h = geo.band_top - 18. - (geo.pad - 2.);
        let words = div()
            .absolute()
            .left(px(geo.pad))
            .top(px(geo.pad - 2.))
            .w(px(geo.tw))
            .h(px(words_h))
            .flex()
            .flex_col()
            .justify_between()
            .child(div().flex().flex_col().gap(px(14.)).child(back).children(now))
            .child(div().flex().flex_col().min_w_0().child(title).child(facts).child(pills));
        let panel = div()
            .relative()
            .w_full()
            .h(px(geo.h))
            .rounded(twilight_ui::nova::rad(STAGE_RADIUS))
            .bg(f.bg)
            .overflow_hidden()
            .on_children_prepainted(record("gd-echo-poster"))
            .child(art)
            .children(tiles)
            .child(sleeve)
            .child(words)
            .child(div().absolute().left(px(geo.pad)).top(px(geo.band_top)).w(px(band_w)).child(band));
        rise(panel, g.page.out(0., 0.8), 18.)
    }

    /// The library along the poster's foot: each genre as long as its share of the songs, this
    /// one lit. Pointing at another names it below; clicking moves the page there.
    fn gd_band(&self, g: &Gd, st: &Stage, width: f32, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (f, locale) = (g.f, g.locale);
        let en = locale.is_en();
        let mo = &g.mo;
        let counts: Vec<usize> = st.ranked.iter().map(|t| t.count).collect();
        let widths = ribbon_widths(&counts, width, BAR_GAP, BAR_H, 64.);
        let n = widths.len();
        let tagged = counts.iter().sum::<usize>().max(1) as f32;
        let mid = BAR_PEAK / 2.;
        let mut parts: Vec<AnyElement> = Vec::with_capacity(n + 1);
        let mut tip: Option<(f32, String)> = None;
        if n == 0 {
            let gk = g.page.out(0.3, 1.2);
            parts.push(div().absolute().left_0().top(px(mid - BAR_H / 2.)).w(px(width * gk)).h(px(BAR_H)).rounded_full().bg(f.faint).into_any_element());
        } else {
            let grow = g.page.lin(0.3, 1.5);
            let play_k = glide("gd-echo-band-play", if st.playing { 1. } else { 0. }, 0.7, mo, w, cx);
            let hovers: Vec<_> = (0..n).map(|i| hover(format!("gd-echo-hv-bar-{i}"), mo, w, cx)).collect();
            let any_hv = hovers.iter().map(|h| h.1).fold(0., f32::max);
            let mut x = 0.;
            for (i, t) in st.ranked.iter().take(n).enumerate() {
                // The ribbon pours in from the left, each genre pushing the next along.
                let e = expo((grow * 1.8 - i as f32 / n as f32 * 0.8).clamp(0., 1.));
                let wd = widths[i] * e;
                let (state, hv) = (hovers[i].0.clone(), hovers[i].1);
                let is_cur = t.name == st.name;
                let lit = glide(format!("gd-echo-lit-{}", t.name), if is_cur { 1. } else { 0. }, 0.55, mo, w, cx);
                let fi = i as f32;
                let wave = 0.5 + 0.3 * (mo.loop_clock() * 2.6 + fi).sin() + 0.2 * (mo.loop_clock() * 4.1 + 1.7 * fi).sin();
                let lift = cubic_io(hv);
                let h = BAR_H + (BAR_PEAK - BAR_H) * lift.max(lit * 0.36) + if is_cur { 5. * play_k * wave * (1. - lift) } else { 0. };
                let rest = mix(f.bg, f.text, 0.26 + 0.22 * hv);
                let color = mix(rest, f.pill, lit);
                let alpha = 1. - 0.45 * any_hv * (1. - hv) * (1. - lit);
                let pct = t.count as f32 / tagged * 100.;
                let share = if pct < 1. { "<1%".to_string() } else { format!("{pct:.0}%") };
                if hv > tip.as_ref().map_or(0.001, |t| t.0) {
                    let text = if en { format!("{} · {} tracks · {share}", t.name, t.count) } else { format!("{} · {} 首 · {share}", t.name, t.count) };
                    tip = Some((hv, text));
                }
                let act = self.actions.clone();
                let pick = t.name.clone();
                let mut seg = div()
                    .id(SharedString::from(format!("gd-echo-bar-{i}")))
                    .absolute()
                    .left(px(x - BAR_GAP / 2.))
                    .top_0()
                    .w(px(wd + BAR_GAP))
                    .h(px(BAR_PEAK))
                    .role(Role::Link)
                    .aria_label(if en { format!("{}, {} tracks", t.name, t.count) } else { format!("{}，{} 首", t.name, t.count) })
                    .on_hover(track_hover(&state))
                    .child(div().absolute().left(px(BAR_GAP / 2.)).top(px(mid - h / 2.)).w(px(wd)).h(px(h)).rounded_full().bg(color).opacity(alpha));
                if !is_cur {
                    seg = seg.cursor_pointer().on_click(move |_, _, _| act.dispatch(&LocalPagesAction::SelectGenre(pick.clone())));
                }
                parts.push(seg.into_any_element());
                x += wd + BAR_GAP;
            }
            if n < st.ranked.len() {
                let rest = st.ranked.len() - n;
                parts.push(
                    div()
                        .absolute()
                        .left(px(x + 6.))
                        .top(px(mid - 10.))
                        .child(
                            hei(12.5, FontWeight::SEMIBOLD)
                                .line_height(px(20.))
                                .whitespace_nowrap()
                                .text_color(f.soft)
                                .opacity(g.page.out(1.0, 0.8))
                                .child(if en { format!("+{rest}") } else { format!("+{rest} 种") }),
                        )
                        .into_any_element(),
                );
            }
        }

        // The caption: where this genre stands, or the genre under the pointer.
        let rank_n = st.ranked.iter().position(|t| t.name == st.name).map(|i| i + 1);
        let lib = self.model.total_library_tracks;
        let share = (lib > 0 && st.songs > 0).then(|| {
            let pct = st.songs as f32 / lib as f32 * 100.;
            if pct < 1. { "<1%".to_string() } else { format!("{pct:.0}%") }
        });
        let num = |s: String| figure(13., FontWeight::SEMIBOLD).line_height(px(20.)).text_color(f.text).child(s);
        let word = |s: &'static str| hei(13., FontWeight::MEDIUM).line_height(px(20.)).whitespace_nowrap().text_color(f.soft).child(s);
        let mut idle = div().absolute().inset_0().flex().items_center().gap(px(5.));
        if let Some(r) = rank_n {
            if en {
                idle = idle.child(word("No.")).child(num(r.to_string())).child(word("of")).child(num(st.ranked.len().to_string())).child(word("genres"));
            } else {
                idle = idle.child(word("在")).child(num(st.ranked.len().to_string())).child(word("种流派中排第")).child(num(r.to_string()));
            }
        }
        if let Some(s) = share {
            if rank_n.is_some() {
                idle = idle.child(word("·"));
            }
            idle = idle.child(word(l(locale, "占曲库", "holds"))).child(num(s));
            if en {
                idle = idle.child(word("of the library"));
            }
        }
        let tk = tip.as_ref().map_or(0., |t| cubic_io(t.0));
        let mut caption = div().relative().w_full().h(px(20.)).child(posed(idle.opacity((1. - tk) * g.page.out(0.6, 0.8)), 1., 0., -5. * tk));
        if let Some((_, text)) = tip {
            let layer = div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(arrow(f.text, 1.4).w(px(13.)).h(px(9.)).flex_shrink_0())
                .child(hei(13., FontWeight::SEMIBOLD).line_height(px(20.)).whitespace_nowrap().text_color(f.text).child(text));
            caption = caption.child(posed(layer.opacity(tk), 1., 0., 5. * (1. - tk)));
        }
        div()
            .w(px(width))
            .flex()
            .flex_col()
            .child(div().relative().w_full().h(px(BAR_PEAK)).children(parts))
            .child(div().mt(px(8.)).child(caption))
            .into_any_element()
    }

    /// Back to the whole shelf.
    fn gd_back(&self, g: &Gd, genres: usize, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (f, locale) = (g.f, g.locale);
        let (state, hv) = hover("gd-echo-hv-back", &g.mo, w, cx);
        control_raw("genre-back".into(), LocalPagesAction::SetDetailSection(LibraryDetailSection::GenreBrowse), &self.actions)
            .role(Role::Link)
            .aria_label(l(locale, "返回全部流派", "Back to all genres"))
            .on_hover(track_hover(&state))
            .h(px(34.))
            .pl(px(12.))
            .pr(px(14.))
            .rounded_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .bg(f.text.opacity(0.1 + 0.08 * hv))
            .focus_visible(move |s| s.border_2().border_color(f.text.opacity(0.6)))
            .child(posed(back_mark(f.text, 1.6).w(px(14.)).h(px(10.)).flex_shrink_0(), 1., -3. * hv, 0.))
            .child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).whitespace_nowrap().text_color(f.text).child(l(locale, "全部流派", "All Genres")))
            .when(genres > 0, |d| d.child(figure(12., FontWeight::MEDIUM).text_color(f.soft).child(genres.to_string())))
            .into_any_element()
    }

    /// The poster's actions, in its colours; the primary one is filled with the poster's pill.
    #[allow(clippy::too_many_arguments)]
    fn gd_pill(
        &self,
        g: &Gd,
        id: &'static str,
        label: &'static str,
        primary: bool,
        enabled: bool,
        action: LocalPagesAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let f = g.f;
        let (state, hv) = hover(format!("gd-echo-hv-{id}"), &g.mo, w, cx);
        let hv = if enabled { hv } else { 0. };
        let (bg, fg) = if primary { (f.pill, f.on_pill) } else { (f.text.opacity(0.12 + 0.1 * hv), f.text) };
        let icon = if primary {
            posed(play_pause_mark(fg, 13., 0.), 1., 2. * hv, 0.)
        } else {
            posed(ThemeIcon::new(ThemeIconSlot::PlaybackShuffle).size(px(16.)).color(fg), 1., 0., 0.)
        };
        let content = |d: Stateful<Div>| {
            d.h(px(44.))
                .px(px(22.))
                .rounded_full()
                .bg(bg)
                .flex()
                .items_center()
                .gap(px(9.))
                .child(icon)
                .child(hei(14., FontWeight::SEMIBOLD).line_height(px(20.)).text_color(fg).child(label))
        };
        if !enabled {
            return content(div().id(id)).opacity(0.42).into_any_element();
        }
        let el = content(control_raw(id.into(), action, &self.actions).role(Role::Button).aria_label(label).on_hover(track_hover(&state)))
            .focus_visible(move |s| s.border_2().border_color(fg.opacity(0.6)));
        posed(el, 1. + 0.035 * hv, 0., 0.)
    }

    // -----------------------------------------------------------------------------------------
    // The other genres
    // -----------------------------------------------------------------------------------------

    /// Every genre as a chip, the largest first; one line until unfolded, with this one always
    /// on it.
    fn gd_switcher(&self, g: &Gd, name: &str, cw: f32, w: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (k, tn, f, locale) = (g.k, g.tn, g.f, g.locale);
        let en = locale.is_en();
        let mo = &g.mo;
        let m = &self.model;
        if m.genres.is_empty() {
            return None;
        }
        let mut list: Vec<&GenreSummaryItem> = m.genres.iter().collect();
        list.sort_by(|a, b| (a.name == UNKNOWN).cmp(&(b.name == UNKNOWN)).then_with(|| b.track_count.cmp(&a.track_count)));
        let open_state = w.use_keyed_state("gd-echo-more", cx, |_, _| false);
        let open = *open_state.read(cx);
        let chip_w = |gs: &GenreSummaryItem| 14. + 8. + 8. + text_width(&gs.name, 13.) + 8. + text_width(&gs.track_count.to_string(), 12.) + 14. + 8.;
        let room = cw - 120.;
        let mut fit: Vec<usize> = Vec::new();
        let mut used = 0.;
        for (i, gs) in list.iter().enumerate() {
            let cw_i = chip_w(gs);
            if used + cw_i > room {
                break;
            }
            used += cw_i;
            fit.push(i);
        }
        let all_fit = fit.len() == list.len();
        if !all_fit
            && let Some(ai) = list.iter().position(|gs| gs.name == name)
            && !fit.contains(&ai)
        {
            let need = chip_w(list[ai]);
            while let Some(&last) = fit.last() {
                if used + need <= room {
                    break;
                }
                used -= chip_w(list[last]);
                fit.pop();
            }
            fit.push(ai);
        }
        let visible: Vec<usize> = if open || all_fit { (0..list.len()).collect() } else { fit.clone() };

        // Chips beyond the first line rise in one after another when the row unfolds.
        let opened = w.use_keyed_state("gd-echo-more-at", cx, |_, _| None::<Instant>);
        let open_t = opened.update(cx, |at, _| {
            if open {
                at.get_or_insert_with(Instant::now).elapsed().as_secs_f32()
            } else {
                *at = None;
                100.
            }
        });
        let ob = mo.beat(Some(open_t));
        let wash = solid_wash(&k, &tn);
        let mut row = div().w_full().flex().flex_wrap().items_center().gap(px(8.));
        let mut extra = 0usize;
        for (n, &i) in visible.iter().enumerate() {
            let gs = list[i];
            let active = gs.name == name;
            let (state, hv) = hover(format!("gd-echo-hv-chip-{}", gs.name), mo, w, cx);
            let ak = glide(format!("gd-echo-chip-{}", gs.name), if active { 1. } else { 0. }, 0.45, mo, w, cx);
            let bg = mix(mix(k.field, wash, hv), f.bg, ak);
            let fg = mix(mix(k.ink, tn.accent, hv * (1. - ak)), f.text, ak);
            let sub = mix(k.mute, f.soft, ak);
            let dot = mix(hue_mark(name_hue(&gs.name), k.dark), f.pill, ak);
            let ring = tn_accent_line(f.bg);
            let chip = control_raw(format!("genre-{}", gs.name), LocalPagesAction::SelectGenre(gs.name.clone()), &self.actions)
                .role(Role::Button)
                .aria_label(if en { format!("{} ({} tracks)", gs.name, gs.track_count) } else { format!("{}（{} 首）", gs.name, gs.track_count) })
                .on_hover(track_hover(&state))
                .h(px(34.))
                .px(px(14.))
                .rounded_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .bg(bg)
                .focus_visible(move |s| s.border_2().border_color(ring))
                .child(div().size(px(8.)).rounded_full().flex_shrink_0().bg(dot))
                .child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).whitespace_nowrap().text_color(fg).child(gs.name.clone()))
                .child(figure(12., FontWeight::MEDIUM).text_color(sub).child(gs.track_count.to_string()));
            let chip = posed(chip, 1. + 0.03 * hv, 0., -1.5 * hv);
            let k_in = if fit.contains(&i) || all_fit {
                g.page.out(0.36 + n.min(16) as f32 * 0.022, 0.7)
            } else {
                extra += 1;
                ob.out(extra.min(30) as f32 * 0.014, 0.5)
            };
            row = row.child(rise(div().child(chip), k_in, 8.));
        }
        if !all_fit {
            let hidden = list.len() - fit.len();
            let (st, hv) = hover("gd-echo-hv-more", mo, w, cx);
            let flip = glide("gd-echo-more-flip", if open { 1. } else { 0. }, 0.3, mo, w, cx);
            let toggle = open_state.clone();
            let text = if open {
                l(locale, "收起", "Less").to_string()
            } else if en {
                format!("{hidden} more")
            } else {
                format!("更多 {hidden} 种")
            };
            let more = div()
                .id("gd-echo-more")
                .role(Role::Button)
                .aria_label(text.clone())
                .focusable()
                .tab_stop(true)
                .cursor_pointer()
                .on_hover(track_hover(&st))
                .on_click(move |_, w, cx| {
                    toggle.update(cx, |b, _| *b = !*b);
                    w.refresh();
                })
                .h(px(34.))
                .px(px(14.))
                .rounded_full()
                .flex()
                .items_center()
                .gap(px(7.))
                .bg(wash.opacity(hv))
                .focus_visible(move |s| s.bg(wash))
                .child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).whitespace_nowrap().text_color(mix(k.soft, tn.accent, hv)).child(text))
                .child(chevron_mark(mix(k.mute, tn.accent, hv), 11., flip, 1.5));
            row = row.child(rise(more, g.page.out(0.5, 0.7), 8.));
        }
        Some(row.into_any_element())
    }

    // -----------------------------------------------------------------------------------------
    // Toolbar: search, sort, library tools and refresh
    // -----------------------------------------------------------------------------------------

    fn gd_toolbar(&self, g: &Gd, cw: f32, search_focus: FocusHandle, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (k, tn, locale) = (g.k, g.tn, g.locale);
        let mo = &g.mo;
        let narrow = cw < NARROW;
        let wash = solid_wash(&k, &tn);
        let focused = search_focus.is_focused(w);
        let fk = glide("gd-echo-search-focus", if focused { 1. } else { 0. }, 0.3, mo, w, cx);
        let act_search = self.actions.clone();
        let search = div()
            .h(px(46.))
            .flex_1()
            .min_w(px(220.))
            .when(!narrow, |d| d.max_w(px(560.)))
            .pl(px(18.))
            .pr(px(14.))
            .flex()
            .items_center()
            .rounded_full()
            .bg(mix(k.field, k.lift, fk))
            .border_1()
            .border_color(mix(k.hair, tn.accent.opacity(0.55), fk))
            .child(
                div().on_children_prepainted(record("catalog-search-input")).flex_1().min_w_0().child(
                    twilight_ui::BohrInput::new("sl-search", self.model.search_query.clone())
                        .font_size(14.)
                        .prefix_icon(ThemeIconSlot::LibrarySearch)
                        .clearable(true)
                        .h(px(44.))
                        .px(px(0.))
                        .bg(gpui::transparent_black())
                        .border_0()
                        .rounded_none()
                        .shadow(vec![])
                        .placeholder(l(locale, "在这个流派里搜索歌曲、歌手或专辑", "Search this genre for tracks, artists or albums"))
                        .track_focus(search_focus.clone())
                        .on_change(move |q, _w, _cx| act_search.dispatch(&LocalPagesAction::SetSearchQuery(q))),
                ),
            );

        // The sort, its label sliding in afresh whenever it changes.
        let sort = self.gd_sort_label(locale);
        let swap = w.use_keyed_state("gd-echo-sort", cx, |_, _| (String::new(), None::<Instant>));
        let since = swap.update(cx, |s, _| {
            if s.0 != sort {
                if !s.0.is_empty() {
                    s.1 = Some(Instant::now());
                }
                s.0 = sort.clone();
            }
            s.1.map(|t| t.elapsed().as_secs_f32())
        });
        let sk = match since {
            Some(t) if mo.on => {
                if t < 0.5 {
                    mo.want.set(true);
                }
                expo(t / 0.45)
            }
            _ => 1.,
        };
        let (s_state, s_hv) = hover("gd-echo-hv-sort", mo, w, cx);
        let sort_pill = control_raw("sl-sort-pill".into(), LocalPagesAction::CycleSortOrder, &self.actions)
            .role(Role::Button)
            .aria_label(format!("{} {sort}", l(locale, "排序：", "Sort:")))
            .on_hover(track_hover(&s_state))
            .h(px(44.))
            .pl(px(16.))
            .pr(px(18.))
            .rounded_full()
            .flex()
            .items_center()
            .gap(px(9.))
            .bg(mix(k.field, wash, s_hv))
            .focus_visible(move |s| s.border_2().border_color(tn_accent_line(wash)))
            .child(sort_mark(mix(k.soft, tn.accent, s_hv), 15., s_hv, 1.5))
            .child(
                div().h(px(20.)).overflow_hidden().child(posed(
                    hei(13.5, FontWeight::MEDIUM).line_height(px(20.)).whitespace_nowrap().text_color(mix(k.ink, tn.accent, s_hv)).opacity(sk).child(sort),
                    1.,
                    0.,
                    12. * (1. - sk),
                )),
            );

        let mut right = div().flex().items_center().gap(px(10.)).flex_shrink_0().child(sort_pill).child(self.gd_tools(g, w, cx));
        if !self.appearance_preview {
            let (state, hv) = hover("gd-echo-hv-refresh", mo, w, cx);
            right = right.child(
                control_raw("sl-refresh-btn".into(), LocalPagesAction::RefreshLibrary, &self.actions)
                    .role(Role::Button)
                    .aria_label(l(locale, "刷新音乐库", "Refresh library"))
                    .on_hover(track_hover(&state))
                    .size(px(44.))
                    .rounded_full()
                    .bg(mix(k.field, wash, hv))
                    .flex()
                    .items_center()
                    .justify_center()
                    .focus_visible(move |s| s.border_2().border_color(wash))
                    .child(reload_mark(mix(k.soft, tn.accent, hv), 18., -0.5 + hv * PI, 1.7)),
            );
        }
        let row = if narrow {
            div().w_full().flex().flex_col().gap(px(12.)).child(search.w_full()).child(right)
        } else {
            div().w_full().flex().items_center().gap(px(16.)).child(search).child(div().flex_1()).child(right)
        };
        rise(row, g.page.out(0.32, 0.9), 14.)
    }

    /// The sort order's label in the UI language.
    fn gd_sort_label(&self, locale: UiLocale) -> String {
        let label = self.model.sort_label.trim();
        if label.is_empty() {
            return l(locale, "名称 A-Z", "Name A-Z").to_string();
        }
        if !locale.is_en() {
            return label.to_string();
        }
        match label {
            "名称 A-Z" => "Name A-Z",
            "名称 Z-A" => "Name Z-A",
            "最近添加" | "添加时间：最新优先" => "Date Added: Newest",
            "添加时间：最旧优先" => "Date Added: Oldest",
            "艺术家 A-Z" | "歌手 A-Z" => "Artist A-Z",
            "专辑 A-Z" => "Album A-Z",
            other => other,
        }
        .to_string()
    }

    /// "库管理": the classic page's library tools, in a menu that unfolds under its button.
    fn gd_tools(&self, g: &Gd, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use LibraryDetailSection as Section;
        use LocalPagesAction as A;
        let (k, tn, locale) = (g.k, g.tn, g.locale);
        let mo = &g.mo;
        let state = w.use_keyed_state("gd-echo-tools-open", cx, |_, _| false);
        let open = *state.read(cx);
        let (tv_state, tv) = hover("gd-echo-hv-tools", mo, w, cx);
        let flip = glide("gd-echo-tools-flip", if open { 1. } else { 0. }, 0.3, mo, w, cx);
        let lit = tv.max(flip);
        let wash = solid_wash(&k, &tn);
        // A press on the button while the menu is open closes it on the way down; remember when,
        // so the click that follows does not open it again.
        let shut_at = w.use_keyed_state("gd-echo-tools-shut", cx, |_, _| None::<Instant>);
        let toggle = state.clone();
        let shut_seen = shut_at.clone();
        let esc = state.clone();
        let trigger = div()
            .on_children_prepainted(record("gd-tools-trigger"))
            .id("gd-tools-trigger")
            .role(Role::Button)
            .aria_label(l(locale, "库管理", "Manage Library"))
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .h(px(44.))
            .pl(px(16.))
            .pr(px(14.))
            .rounded_full()
            .flex()
            .items_center()
            .gap(px(9.))
            .bg(mix(k.field, wash, lit))
            .focus_visible(move |s| s.border_2().border_color(tn_accent_line(wash)))
            .on_hover(track_hover(&tv_state))
            .on_click(move |event, w, cx| {
                if matches!(event, ClickEvent::Keyboard(_)) {
                    return;
                }
                let just_shut = shut_seen.read(cx).is_some_and(|t| t.elapsed().as_millis() < 400);
                shut_seen.update(cx, |t, _| *t = None);
                if !just_shut {
                    toggle.update(cx, |b, _| *b = !*b);
                }
                w.refresh();
            })
            .on_key_down(move |e, w, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space" | " " | "escape") {
                    if !e.is_held {
                        esc.update(cx, |b, _| *b = e.keystroke.key != "escape" && !*b);
                    }
                    w.prevent_default();
                    w.refresh();
                    cx.stop_propagation();
                }
            })
            .child(faders_mark(mix(k.soft, tn.accent, lit), 16., lit, 1.4))
            .child(hei(13.5, FontWeight::MEDIUM).line_height(px(20.)).text_color(mix(k.ink, tn.accent, lit)).child(l(locale, "库管理", "Library")))
            .child(chevron_mark(mix(k.mute, tn.accent, lit), 12., flip, 1.6));

        let mut tools = div().relative().flex().flex_col().items_end().child(trigger);
        if open {
            let at = *w.use_keyed_state("gd-echo-tools-at", cx, |_, _| Instant::now()).read(cx);
            let mb = mo.beat(Some(at.elapsed().as_secs_f32()));
            let mk = mb.out(0., 0.42);
            let close = state.clone();
            let shut = shut_at.clone();
            let stacked = w.viewport_size().width.as_f32() < 560.;
            let mut menu = div()
                .id("gd-tools-menu")
                .occlude()
                .p(px(10.))
                .rounded(twilight_ui::nova::rad(24.))
                .bg(k.lift)
                .border_1()
                .border_color(k.hair)
                .shadow(vec![BoxShadow {
                    color: hex(0x000000).opacity(if k.dark { 0.42 } else { 0.12 }),
                    offset: point(px(0.), px(18.)),
                    blur_radius: px(44.),
                    spread_radius: px(-10.),
                    inset: false,
                }])
                .font_family(twilight_ui::nova::hei())
                .flex()
                .when(stacked, |d| d.flex_col().w(px(232.)))
                .gap(px(4.))
                .on_mouse_down_out(move |_, w, cx| {
                    close.update(cx, |b, _| *b = false);
                    shut.update(cx, |t, _| *t = Some(Instant::now()));
                    w.refresh();
                });
            type Item = (&'static str, &'static str, &'static str, LocalPagesAction);
            let groups: [(&'static str, &'static str, Vec<Item>); 2] = [
                (
                    "探索与偏好",
                    "Explore",
                    vec![
                        ("sl-exploration-open", "音乐探索", "Explore", A::SetDetailSection(Section::MusicExploration)),
                        ("sl-open-ratings", "个人评分", "Ratings", A::SetDetailSection(Section::PersonalRatings)),
                        ("sl-open-preferences", "偏好", "Preferences", A::SetDetailSection(Section::PersonalPreferences)),
                        ("sl-open-versions", "歌曲与专辑版本", "Versions", A::SetDetailSection(Section::MusicVersions)),
                    ],
                ),
                (
                    "整理与导入",
                    "Organize",
                    vec![
                        ("sl-filter-pill", "筛选器", "Filters", A::SetDetailSection(Section::MusicFocus)),
                        ("sl-import-open", "导入音乐", "Import Music", A::Curation(CurationAction::OpenImportDialog)),
                        ("sl-manage-pill", "曲库设置", "Library Settings", A::OpenImportSettings),
                    ],
                ),
            ];
            let mut n = 0usize;
            for (gi, (head_zh, head_en, entries)) in groups.into_iter().enumerate() {
                let mut column = div()
                    .flex()
                    .flex_col()
                    .when(!stacked, |d| d.w(px(184.)))
                    .when(stacked && gi > 0, |d| d.mt(px(6.)).pt(px(6.)).border_t_1().border_color(k.hair))
                    .child(rise(
                        div()
                            .h(px(32.))
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(hei(12., FontWeight::SEMIBOLD).whitespace_nowrap().text_color(k.mute).child(l(locale, head_zh, head_en)))
                            .child(div().flex_1().h(px(1.)).bg(k.hair)),
                        mb.out(0.02 + gi as f32 * 0.05, 0.36),
                        6.,
                    ));
                for (id, zh, en_label, action) in entries {
                    let (est, ehv) = hover(format!("gd-echo-hv-tool-{n}"), mo, w, cx);
                    let bus = self.actions.clone();
                    let close = state.clone();
                    let text = l(locale, zh, en_label);
                    let entry = div()
                        .on_children_prepainted(record(id))
                        .id(id)
                        .role(Role::MenuItem)
                        .aria_label(text)
                        .focusable()
                        .tab_stop(true)
                        .cursor_pointer()
                        .h(px(36.))
                        .px(px(12.))
                        .rounded(twilight_ui::nova::rad(12.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .bg(wash.opacity(ehv))
                        .focus_visible(move |s| s.bg(wash))
                        .on_hover(track_hover(&est))
                        .on_click(move |_, w, cx| {
                            close.update(cx, |b, _| *b = false);
                            bus.dispatch(&action);
                            w.refresh();
                        })
                        .child(hei(13.5, FontWeight::MEDIUM).flex_1().line_height(px(20.)).whitespace_nowrap().text_color(mix(k.ink, tn.accent, ehv)).child(text))
                        .child(posed(arrow(tn.accent.opacity(ehv), 1.4).w(px(13.)).h(px(9.)).flex_shrink_0(), 1., -6. + 6. * ehv, 0.));
                    column = column.child(rise(entry, mb.out(0.05 + gi as f32 * 0.05 + n as f32 * 0.02, 0.36), 6.));
                    n += 1;
                }
                if gi > 0 && !stacked {
                    menu = menu.child(div().w(px(1.)).my(px(10.)).bg(k.hair));
                }
                menu = menu.child(column);
            }
            let menu = posed(menu.opacity(mk), 0.94 + 0.06 * mk, 0., -10. * (1. - mk));
            tools = tools.child(
                div()
                    .absolute()
                    .right_0()
                    .top(px(52.))
                    .child(deferred(anchored().anchor(Anchor::TopRight).snap_to_window_with_margin(px(8.)).child(menu)).with_priority(5)),
            );
        }
        tools.into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Tags
    // -----------------------------------------------------------------------------------------

    /// The library's tags as filter chips in their own colours, and the tag tools.
    fn gd_tags(&self, g: &Gd, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use LocalPagesAction as A;
        let (k, tn, locale) = (g.k, g.tn, g.locale);
        let en = locale.is_en();
        let mo = &g.mo;
        let wash = solid_wash(&k, &tn);
        let cur = &self.model.curation;
        let filter = cur.active_tag_filter_id.clone();
        let total_tags = cur.tags.len().max(self.model.tags.len());

        // (id, label, count, colour, active, action)
        type Chip = (String, String, Option<usize>, Hsla, bool, LocalPagesAction);
        let mut chips: Vec<Chip> = Vec::new();
        if !cur.tags.is_empty() {
            for (idx, t) in cur.tags.iter().take(12).enumerate() {
                let active = filter.as_deref() == Some(t.id.as_str());
                let color = t.color.as_deref().and_then(parse_tag_hex_color).map(Hsla::from).unwrap_or(hex(0x60a5fa));
                let action = A::Curation(CurationAction::TagToggleFilter(if active { None } else { Some(t.id.clone()) }));
                chips.push((format!("music-tags-filter-{idx}"), t.name.clone(), Some(t.member_count), color, active, action));
            }
            if filter.is_some() {
                chips.push((
                    "music-tags-filter-clear".into(),
                    l(locale, "清除筛选", "Clear Filter").into(),
                    None,
                    k.mute,
                    false,
                    A::Curation(CurationAction::TagToggleFilter(None)),
                ));
            }
        } else if !self.model.tags.is_empty() {
            for (idx, (tag, n)) in self.model.tags.iter().take(12).enumerate() {
                let active = filter.as_deref() == Some(tag.as_str());
                let action = A::Curation(CurationAction::TagToggleFilter(if active { None } else { Some(tag.clone()) }));
                chips.push((format!("music-tags-filter-{idx}"), tag.clone(), Some(*n), hue_mark(name_hue(tag), k.dark), active, action));
            }
        } else {
            chips.push((
                "music-tags-filter-0".into(),
                l(locale, "全部标签", "All Tags").into(),
                None,
                tn.accent,
                filter.is_none(),
                A::Curation(CurationAction::TagToggleFilter(None)),
            ));
        }

        let mut left = div().flex().flex_wrap().items_center().gap(px(8.)).min_w_0().child(
            div()
                .h(px(32.))
                .pr(px(6.))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(tag_mark(k.soft, 15., 0., 1.4))
                .child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).whitespace_nowrap().text_color(k.mute).child(l(locale, "标签", "Tags")))
                .when(total_tags > 0, |d| d.child(figure(12.5, FontWeight::SEMIBOLD).text_color(k.ink).child(total_tags.to_string()))),
        );
        for (i, (id, label, count, color, active, action)) in chips.into_iter().enumerate() {
            let (state, hv) = hover(format!("gd-echo-hv-tagchip-{id}"), mo, w, cx);
            let ak = glide(format!("gd-echo-tagchip-{id}"), if active { 1. } else { 0. }, 0.35, mo, w, cx);
            let on = ink_on(color);
            let bg = mix(mix(k.field, wash, hv), color, ak);
            let fg = mix(k.ink, on, ak);
            let sub = mix(k.mute, on.opacity(0.75), ak);
            let dot = mix(color, on, ak);
            let aria = match count {
                Some(n) if en => format!("{label} ({n})"),
                Some(n) => format!("{label}（{n}）"),
                None => label.clone(),
            };
            let chip = control_raw(id, action, &self.actions)
                .role(Role::CheckBox)
                .aria_label(aria)
                .aria_toggled(active.into())
                .on_hover(track_hover(&state))
                .h(px(32.))
                .px(px(12.))
                .rounded_full()
                .flex()
                .items_center()
                .gap(px(7.))
                .bg(bg)
                .focus_visible(move |s| s.border_2().border_color(tn_accent_line(color)))
                .child(div().size(px(7.)).rounded_full().flex_shrink_0().bg(dot))
                .child(hei(12.5, FontWeight::MEDIUM).line_height(px(18.)).whitespace_nowrap().text_color(fg).child(label))
                .when_some(count, |d, n| d.child(figure(11.5, FontWeight::MEDIUM).text_color(sub).child(n.to_string())));
            left = left.child(rise(div().child(posed(chip, 1. + 0.03 * hv, 0., 0.)), g.page.out(0.42 + i.min(14) as f32 * 0.02, 0.6), 6.));
        }

        // The tag tools; the combined query explains itself under the pointer.
        let create = if cur.tag_create_name.trim().is_empty() {
            A::SetDetailSection(LibraryDetailSection::MusicTags)
        } else {
            A::Curation(CurationAction::TagCreate)
        };
        let assign = A::Curation(CurationAction::TagAssignSelected(filter.clone().or_else(|| cur.tags.first().map(|t| t.id.clone()))));
        let mut right = div().flex().flex_wrap().items_center().gap(px(2.));
        for (id, label, action) in [
            ("music-tags-create", l(locale, "新建标签", "New Tag"), create),
            ("music-tags-assign", l(locale, "打标签", "Tag Selected"), assign),
            ("sl-reread-tags", l(locale, "重新读取标签", "Reread Tags"), A::RefreshLibrary),
            ("sl-manage-tags", l(locale, "管理标签", "Manage Tags"), A::SetDetailSection(LibraryDetailSection::MusicTags)),
            ("sl-toggle-focus", l(locale, "组合查询", "Combined Query"), A::SetDetailSection(LibraryDetailSection::MusicFocus)),
        ] {
            let (state, hv) = hover(format!("gd-echo-hv-{id}"), mo, w, cx);
            let ink = mix(k.soft, tn.accent, hv);
            let icon = match id {
                "music-tags-create" => turn_plus(ink, 12., hv * PI / 2., 1.6),
                "music-tags-assign" => tag_mark(ink, 15., hv, 1.4),
                "sl-reread-tags" => reload_mark(ink, 15., -0.5 + hv * PI, 1.5),
                "sl-manage-tags" => faders_mark(ink, 15., hv, 1.4),
                _ => venn_mark(ink, 15., hv, 1.4),
            };
            let button = control_raw(id.into(), action, &self.actions)
                .role(Role::Button)
                .aria_label(label)
                .on_hover(track_hover(&state))
                .h(px(34.))
                .px(px(12.))
                .rounded_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .bg(wash.opacity(hv))
                .focus_visible(move |s| s.bg(wash))
                .child(icon)
                .child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).whitespace_nowrap().text_color(ink).child(label));
            let tip = (id == "sl-toggle-focus" && hv > 0.01).then(|| {
                let bubble = div()
                    .w(px(240.))
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(twilight_ui::nova::rad(14.))
                    .bg(k.ink)
                    .font_family(twilight_ui::nova::hei())
                    .child(
                        hei(12.5, FontWeight::MEDIUM)
                            .line_height(px(18.))
                            .text_color(k.page)
                            .child(l(locale, "组合音乐库条件，或打开保存的查询。", "Combine library conditions, or open a saved query.")),
                    );
                div().absolute().right_0().top(px(42.)).child(
                    deferred(anchored().anchor(Anchor::TopRight).snap_to_window_with_margin(px(8.)).child(posed(bubble.opacity(hv), 0.96 + 0.04 * hv, 0., -4. * (1. - hv))))
                        .with_priority(4),
                )
            });
            right = right.child(div().relative().child(button).children(tip));
        }
        rise(
            div().w_full().flex().flex_wrap().items_center().justify_between().gap_x(px(16.)).gap_y(px(10.)).child(left).child(right),
            g.page.out(0.38, 0.9),
            10.,
        )
    }

    // -----------------------------------------------------------------------------------------
    // Rail: the count and the A–Z index, or the selection's actions
    // -----------------------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn gd_rail(&self, g: &Gd, total: usize, narrowed: bool, letters: &[(char, usize)], cw: f32, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (k, tn, locale) = (g.k, g.tn, g.locale);
        let mo = &g.mo;
        let shown = glide("gd-echo-count", total as f32, 0.7, mo, w, cx);
        let count = grouped(shown.round().max(0.) as u64);
        let words = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(hei(14., FontWeight::MEDIUM).text_color(k.mute).child(if narrowed { l(locale, "找到", "Found") } else { l(locale, "共", "") }))
            .child(figure(15., FontWeight::SEMIBOLD).text_color(if narrowed { tn.accent } else { k.ink }).child(count))
            .child(hei(14., FontWeight::MEDIUM).text_color(k.mute).child(l(locale, "首歌曲", "songs")));
        let notice = self.model.catalog_notice.trim();
        let left = div()
            .flex()
            .items_center()
            .gap(px(14.))
            .min_w_0()
            .child(words)
            .when(!notice.is_empty(), |d| {
                d.child(div().w(px(4.)).h(px(4.)).rounded_full().bg(k.mute).flex_shrink_0())
                    .child(hei(13., FontWeight::MEDIUM).min_w_0().truncate().text_color(k.mute).child(notice.to_string()))
            });
        let az = self.gd_az(g, letters, cw, w, cx);
        rise(
            div().w_full().min_h(px(44.)).flex().flex_wrap().items_center().justify_between().gap_x(px(16.)).gap_y(px(8.)).child(left).child(az),
            g.page.out(0.44, 0.9),
            10.,
        )
    }

    /// The A–Z index as one strip; a bead in the cover's colour glides to the chosen letter.
    fn gd_az(&self, g: &Gd, letters: &[(char, usize)], cw: f32, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (k, tn, locale) = (g.k, g.tn, g.locale);
        let mo = &g.mo;
        let counts: HashMap<char, usize> = letters.iter().copied().collect();
        let active = self.model.curation.active_letter;
        let cell = if cw >= 1000. { 24. } else { ((cw - 4.) / 27.).floor().clamp(16., 22.) };
        let single = cell * 27. <= cw;
        let idx = active.and_then(|c| AZ_INDEX_BUCKETS.iter().position(|x| *x == c));
        let bead_x = glide("gd-echo-az-x", idx.map_or(0., |i| i as f32), 0.45, mo, w, cx);
        let bead_k = glide("gd-echo-az-on", if idx.is_some() { 1. } else { 0. }, 0.3, mo, w, cx);
        let bead = (single && bead_k > 0.001).then(|| {
            let d = (cell - 2.).min(24.);
            posed(
                div().absolute().left(px(bead_x * cell + (cell - d) / 2.)).top(px((30. - d) / 2.)).size(px(d)).rounded_full().bg(tn.accent).opacity(bead_k),
                0.6 + 0.4 * bead_k,
                0.,
                0.,
            )
        });
        let mut strip = div().id("sl-az-rail").relative().flex().flex_wrap().items_center().when(single, |d| d.w(px(cell * 27.))).children(bead);
        for (i, ch) in AZ_INDEX_BUCKETS.iter().copied().enumerate() {
            let n = counts.get(&ch).copied().unwrap_or(0);
            let is_active = active == Some(ch);
            let has = n > 0;
            let clickable = has || is_active;
            let (state, hv) = hover(format!("gd-echo-hv-az-{i}"), mo, w, cx);
            let hv = if clickable { hv } else { 0. };
            let on_k = glide(format!("gd-echo-az-{i}"), if is_active { 1. } else { 0. }, 0.3, mo, w, cx);
            let color = if clickable { mix(mix(k.soft, tn.accent, hv), tn.on_accent, on_k * if single { 1. } else { 0. }) } else { k.mute.opacity(0.4) };
            let color = if !single && is_active { tn.on_accent } else { color };
            let id = az_bucket_audit_id(ch);
            let audit = id.clone();
            let mut c = div()
                .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(audit.clone(), b, cx))
                .id(SharedString::from(id))
                .w(px(cell))
                .h(px(30.))
                .flex()
                .items_center()
                .justify_center()
                .when(!single && is_active, |d| d.rounded_full().bg(tn.accent))
                .child(figure(12., if has { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM }).text_color(color).child(ch.to_string()));
            if clickable {
                let act = self.actions.clone();
                let label = if ch == '#' { l(locale, "其他字符开头", "Other initials").to_string() } else { format!("{} {ch}", l(locale, "首字母", "Initial")) };
                c = c
                    .role(Role::Button)
                    .aria_label(label)
                    .cursor_pointer()
                    .on_hover(track_hover(&state))
                    .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::Curation(CurationAction::SetInitialLetter(if is_active { None } else { Some(ch) }))));
            }
            let c = posed(c, 1. + 0.14 * hv, 0., -2. * hv);
            strip = strip.child(rise(div().child(c), g.page.out(0.5 + i as f32 * 0.012, 0.5), 6.));
        }
        strip.into_any_element()
    }

    /// The selected songs' actions on a bar in the genre's colour.
    fn gd_selection(&self, g: &Gd, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use LocalPagesAction as A;
        let (f, locale) = (g.f, g.locale);
        let mo = &g.mo;
        let at = *w.use_keyed_state("gd-echo-bulk-at", cx, |_, _| Instant::now()).read(cx);
        let sb = mo.beat(Some(at.elapsed().as_secs_f32()));
        let bk = sb.out(0., 0.5);
        let count = self.selection.selected_count();
        let shown = glide("gd-echo-bulk-count", count as f32, 0.4, mo, w, cx);
        let fg = f.text;
        let danger = hex(0xe5484d);
        let mut bar = div()
            .on_children_prepainted(record("sl-bulk-toolbar"))
            .id("sl-bulk-toolbar")
            .w_full()
            .min_h(px(56.))
            .pl(px(24.))
            .pr(px(10.))
            .py(px(8.))
            .rounded(twilight_ui::nova::rad(28.))
            .bg(f.bg)
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .mr(px(10.))
                    .child(hei(14., FontWeight::MEDIUM).text_color(f.soft).child(l(locale, "已选择", "Selected")))
                    .child(figure(17., FontWeight::SEMIBOLD).text_color(fg).child(grouped(shown.round().max(0.) as u64)))
                    .child(hei(14., FontWeight::MEDIUM).text_color(f.soft).child(l(locale, "首", "songs"))),
            )
            .child(div().flex_1());
        for (i, (id, text, action)) in [
            ("sl-bulk-all", l(locale, "选中全部查询结果", "Select All Matching"), A::SelectWholeCatalog),
            ("sl-bulk-queue-add", l(locale, "添加到播放队列", "Add to Queue"), A::Curation(CurationAction::BulkQueueAdd)),
            ("sl-bulk-play-next", l(locale, "下一首播放", "Play Next"), A::Curation(CurationAction::BulkPlayNext)),
            ("sl-bulk-favorite", l(locale, "喜欢", "Like"), A::Curation(CurationAction::BulkFavorite)),
            ("sl-bulk-ban", l(locale, "禁播", "Block"), A::Curation(CurationAction::BulkBan)),
            ("sl-bulk-add-playlist", l(locale, "添加到歌单", "Add to Playlist"), A::Curation(CurationAction::BulkAddPlaylist)),
            ("sl-bulk-tags", l(locale, "打标签", "Tag"), A::SetDetailSection(LibraryDetailSection::MusicTags)),
            ("sl-bulk-remove", l(locale, "从音乐库移除", "Remove from Library"), A::Curation(CurationAction::BulkRemoveFromLibrary)),
            ("sl-bulk-clear", l(locale, "取消选择", "Clear"), A::Curation(CurationAction::BulkClearSelection)),
        ]
        .into_iter()
        .enumerate()
        {
            let (state, hv) = hover(format!("gd-echo-hv-{id}"), mo, w, cx);
            let remove = id == "sl-bulk-remove";
            let clear = id == "sl-bulk-clear";
            let bg = if remove {
                mix(fg.opacity(0.12), danger, hv)
            } else if clear {
                fg.opacity(0.14 * hv)
            } else {
                fg.opacity(0.12 + 0.12 * hv)
            };
            let tc = if remove { mix(fg, hex(0xffffff), hv) } else { fg };
            let button = control_raw(id.into(), action, &self.actions)
                .role(Role::Button)
                .aria_label(text)
                .on_hover(track_hover(&state))
                .h(px(38.))
                .px(px(15.))
                .rounded_full()
                .flex()
                .items_center()
                .bg(bg)
                .when(clear, |d| d.border_1().border_color(fg.opacity(0.45)))
                .focus_visible(move |s| s.border_2().border_color(fg))
                .child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).whitespace_nowrap().text_color(tc).child(text));
            bar = bar.child(rise(button, sb.out(0.08 + i as f32 * 0.03, 0.45), 8.));
        }
        posed(bar.opacity(bk), 0.97 + 0.03 * bk, 0., 12. * (1. - bk))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn albums_match_whole_and_listed_genres() {
        assert!(in_genre(Some("Rap"), "rap"));
        assert!(in_genre(Some("Pop, Rap；Jazz"), "Rap"));
        assert!(in_genre(Some("流行、说唱"), "说唱"));
        assert!(!in_genre(Some("Trap"), "Rap"));
        assert!(in_genre(None, UNKNOWN));
        assert!(!in_genre(Some("  "), "Rap"));
    }

    #[test]
    fn names_stay_on_one_line_when_they_can() {
        assert_eq!(name_size("Rap", 520., false), 100.);
        let long = name_size("Contemporary Christian Worship", 520., false);
        assert!(long <= 56.);
        assert!(name_size("说唱", 300., true) <= 60.);
    }

    #[test]
    fn the_wall_keeps_clear_of_the_words() {
        for cw in [760., 900., 1200., 1312.] {
            let g = geo(cw, 900.);
            assert!(g.cx + g.s <= cw - g.pad + 0.01);
            for i in 0..g.cols * 2 {
                let (x, y) = g.tile_at(i);
                assert!(x >= g.clear_x() - 0.01, "tile {i} at {x} crosses the words at width {cw}");
                assert!(y + g.tile <= g.band_top);
            }
        }
    }
}
