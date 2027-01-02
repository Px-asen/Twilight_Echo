//! Echo song list: the default preset's library table, in the language of the Echo home.
//!
//! The page opens on a stage of pale, cover-tinted paper: the library's name and figures on
//! the left, the current cover on the right, and between them the library's other albums
//! printed as a halftone wall in the cover's ink, thinning out towards the words. While music
//! plays a slow swell rolls through the wall; resting on an album develops it. Below sit a quiet
//! search field, the library tools and the songs themselves, drawn flat: no boxes, only a
//! hairline under the heading, a soft wash under the pointer and the cover's colour on the
//! song that is playing, with its progress running along the row.
//!
//! Every interaction of the original table is kept: the same row ids, focus handles, keyboard
//! gestures, context menu, sub-controls and audit records, so selection, locate and tests keep
//! working. Only the drawing differs. Every word is a real label in the UI language.
//!
//! Motion is derived from time during render. Frames are only requested while something moves:
//! the entrance, the list revealing itself after a new search, a hover, the colour crossfade,
//! or the record, meters and progress while music plays and they are on screen.

use super::LocalPagesView;
use super::catalog_table::{Gesture, control_raw};
use super::echo_kit::*;
use super::library_css as css;
use super::types::*;
use super::{CurationAction, LibraryDetailSection, MaintenanceAction, maintenance::MaintenanceTool};
use gpui::prelude::*;
use gpui::{
    Anchor, AnyElement, App, BoxShadow, ClickEvent, Context, Div, FocusHandle, FontWeight, Hsla, MouseButton, ObjectFit,
    Role, SharedString, Window, anchored, canvas, deferred, div, img, point, px, relative,
};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::f32::consts::{PI, TAU};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;
use twilight_theme::ThemeIconSlot;
use twilight_theme::presets::BuiltInThemePresetId;
use twilight_ui::{ActiveLocaleState, ActiveThemeState, CoverImg, ThemeIcon, UiLocale, l, resolve_image_source};

/// Entrance choreography length; entrance frames stop being requested after it.
pub(super) const ENTER_END: f32 = 2.4;
/// Painted row height inside the table's stride (the row plus 4px; 68px stock). The look
/// scales it; `PageRows::nova_rows` scales the stride to match.
pub(super) fn row_h() -> f32 {
    twilight_ui::nova::row(64.)
}
/// Rows that take part in a staggered reveal; later rows are already in place.
pub(super) const REVEAL_ROWS: usize = 28;
/// The stage's corner radius, which ripples and the sun keep clear of.
pub(super) const STAGE_RADIUS: f32 = 28.;

/// Page colours from the theme.
#[derive(Clone, Copy)]
pub struct Kit {
    pub dark: bool,
    pub page: Hsla,
    pub ink: Hsla,
    pub mute: Hsla,
    pub soft: Hsla,
    pub hair: Hsla,
    pub field: Hsla,
    /// Raised surfaces: menus and the focused search field.
    pub lift: Hsla,
    pub fallback: [f32; 3],
}

impl Kit {
    pub fn new(w: &Window, cx: &App) -> Self {
        let theme = ActiveThemeState::for_window(w, cx).unwrap_or_else(|| cx.global::<ActiveThemeState>());
        let dark = theme.palette.is_dark;
        let page = Hsla { a: 1., ..theme.tokens.color("surface.app") };
        let ink = Hsla { a: 1., ..theme.palette.fg };
        Self {
            dark,
            page,
            ink,
            mute: mix(ink, page, twilight_ui::nova::mute(0.42)),
            soft: mix(ink, page, twilight_ui::nova::mute(0.2)),
            hair: ink.opacity(twilight_ui::nova::hair(if dark { 0.12 } else { 0.1 })),
            field: mix(page, ink, if dark { 0.06 } else { 0.04 }),
            lift: if dark { mix(page, ink, 0.08) } else { mix(page, hex(0xffffff), 0.8) },
            fallback: to_lab(twilight_ui::nova::fixed_accent(dark).unwrap_or(Hsla { a: 1., ..theme.palette.primary })),
        }
    }
}

/// Interpolated playback position, so the progress line moves every frame between ticks.
struct Clock {
    id: String,
    pos: f64,
    at: Instant,
    playing: bool,
}

/// The local rows after the search and letter filters, kept until their inputs change.
struct Filtered {
    key: (u64, usize, usize, String, Option<char>),
    rows: Arc<Vec<(usize, Arc<LibraryTrackItem>)>>,
}

/// When the current listing started showing, so a new search reveals its rows again.
struct ListRun {
    key: String,
    at: Instant,
    delay: f32,
}

/// How far the wall's swell has travelled; it runs only while music plays.
struct Flow {
    d: f64,
    at: Instant,
}

/// One cover on the stage's wall.
#[derive(Clone)]
struct Plate {
    /// The album to open; covers known only from their tracks narrow the list instead.
    album: Option<String>,
    title: String,
    artist: String,
    url: String,
}

/// What the wall was picked from, so it is picked again only when that changes.
type WallKey = (u64, usize, usize, Option<String>, Option<String>, String, usize);

/// A dot screen to print on the stage.
struct Print {
    left: f32,
    top: f32,
    /// Dots across.
    dots: usize,
    screen: Option<Rc<Screen>>,
    /// Thins out towards the words.
    echo: bool,
    /// The pointer resting on it, which prints it in full.
    hv: f32,
    /// How far it has inked in since its cover loaded.
    k: f32,
}

/// One of the library's figures on the stage.
struct Fig {
    key: &'static str,
    label: &'static str,
    value: f64,
    /// `None` for the playing time, whose unit follows its size.
    unit: Option<&'static str>,
    route: Option<&'static str>,
}

impl Fig {
    fn parts(&self, shown: f64, en: bool) -> (String, &'static str) {
        match self.unit {
            Some(unit) => (grouped(shown.round().max(0.) as u64), unit),
            None => time_parts(self.value, shown, en),
        }
    }

    /// Rough width of the label over the figure and its unit.
    fn width(&self, size: f32, en: bool) -> f32 {
        let (num, unit) = self.parts(self.value, en);
        let label = text_width(self.label, 12.5) + if self.route.is_some() { 20. } else { 0. };
        label.max(num.chars().count() as f32 * size * 0.6 + 5. + text_width(unit, 13.))
    }
}

/// The stage beside its art: the crisp cover on the right and, printed to its left in the
/// cover's ink, a wall of the library's other albums that thins out towards the words.
#[derive(Clone, Copy)]
struct Wall {
    w: f32,
    h: f32,
    /// The cover square: left, top and side.
    cover: (f32, f32, f32),
    /// Dots down the cover's side; odd, so two tiles and the gap between them span it.
    n: usize,
    /// Right edge of the wall, a dot and a half clear of the cover.
    right: f32,
    /// The wall is blank left of `from`, clear of the words, and fully inked right of `full`.
    from: f32,
    full: f32,
    tx: f32,
    tw: f32,
    pad: f32,
}

impl Wall {
    fn pitch(&self) -> f32 {
        self.cover.2 / self.n as f32
    }

    fn tile_dots(&self) -> usize {
        (self.n - 1) / 2
    }

    fn tile_side(&self) -> f32 {
        self.tile_dots() as f32 * self.pitch()
    }

    /// Top left of tile `i`: columns run leftwards from the cover, top row first.
    fn tile(&self, i: usize) -> (f32, f32) {
        let step = self.tile_side() + self.pitch();
        (self.right - self.tile_side() - (i / 2) as f32 * step, self.cover.1 + (i % 2) as f32 * step)
    }

    /// Tiles with room for ink.
    fn tiles(&self) -> usize {
        (0..32).take_while(|&c| self.tile(c * 2).0 + self.tile_side() > self.from + self.pitch()).count() * 2
    }

    fn ink_fade(&self, x: f32) -> f32 {
        let t = ((x - self.from) / (self.full - self.from).max(1.)).clamp(0., 1.);
        t * t * (3. - 2. * t)
    }
}

fn wall_geometry(cw: f32, vh: f32) -> Wall {
    let h = (vh * 0.4).clamp(296., 340.).round();
    let m = (h * 0.14).round();
    let s = h - m * 2.;
    let n = (s / 9.).round().max(13.) as usize | 1;
    let cover = (cw - m - s, m, s);
    let (tx, pad) = (44., 40.);
    let tw = (cover.0 - tx - 40.).clamp(240., 430.);
    let p = s / n as f32;
    let right = cover.0 - p * 1.5;
    let from = tx + tw + 28.;
    let tile = ((n - 1) / 2) as f32 * p;
    let full = (right - tile * 1.4).max(from + (right - from) * 0.5);
    Wall { w: cw, h, cover, n, right, from, full, tx, tw, pad }
}

/// Covers for the wall: albums just heard, then just added, then the rest of the library. The
/// stage's own album and albums without a cover stay off it.
fn wall_plates(m: &LocalPagesViewModel, skip: &str, want: usize) -> Vec<Plate> {
    let mut out: Vec<Plate> = Vec::with_capacity(want);
    let mut seen: HashSet<String> = HashSet::new();
    if !skip.is_empty() {
        seen.insert(skip.to_string());
    }
    let usable = |u: Option<&str>| u.map(str::trim).filter(|u| !u.is_empty()).map(str::to_string);
    let mut add = |out: &mut Vec<Plate>, album: Option<String>, title: &str, artist: &str, url: String| {
        if out.len() < want && !title.is_empty() && seen.insert(title.to_lowercase()) {
            out.push(Plate { album, title: title.to_string(), artist: artist.trim().to_string(), url });
        }
    };
    for t in m.recent_tracks.iter().chain(&m.added_tracks) {
        let title = t.album.trim();
        let album = m.albums.iter().find(|a| a.title.trim() == title);
        if let Some(url) = usable(t.cover_url.as_deref()).or_else(|| album.and_then(|a| usable(a.cover_url.as_deref()))) {
            add(&mut out, album.map(|a| a.id.clone()), title, &t.artist, url);
        }
    }
    for a in &m.albums {
        if out.len() >= want {
            return out;
        }
        if let Some(url) = usable(a.cover_url.as_deref()) {
            add(&mut out, Some(a.id.clone()), a.title.trim(), &a.artist, url);
        }
    }
    for t in &m.tracks {
        if out.len() >= want {
            break;
        }
        if let Some(url) = usable(t.cover_url.as_deref()) {
            add(&mut out, None, t.album.trim(), &t.artist, url);
        }
    }
    out
}

/// Which table columns fit.
#[derive(Clone, Copy)]
pub(super) struct Cols {
    pub(super) album: bool,
    pub(super) quality: bool,
    pub(super) narrow: bool,
    /// The cover beside the title; an album's own page leaves it out.
    pub(super) cover: bool,
}

/// Everything a row needs, captured by the virtual list's render callback.
#[derive(Clone)]
pub(super) struct Paint {
    pub(super) k: Kit,
    pub(super) tn: Tone,
    pub(super) locale: UiLocale,
    pub(super) on: bool,
    pub(super) clock: f32,
    pub(super) vh: f32,
    pub(super) list_t: f32,
    pub(super) list_delay: f32,
    pub(super) cols: Cols,
    pub(super) selecting: bool,
    pub(super) check_k: f32,
    pub(super) active: Option<String>,
    pub(super) playing: bool,
    pub(super) pause_k: f32,
    pub(super) progress: f32,
}

fn typed<E: Styled>(e: E, size: f32, weight: FontWeight) -> E {
    e.font_family(twilight_ui::nova::hei())
        .font_weight(twilight_ui::nova::weight(weight))
        .text_size(px(size))
        .line_height(px((size * twilight_ui::nova::leading(1.45)).round()))
}

/// A wash of the accent laid on the page, opaque so it can be blended with other fills.
pub fn solid_wash(k: &Kit, tn: &Tone) -> Hsla {
    mix(k.page, tn.accent, if k.dark { 0.18 } else { 0.11 })
}

/// The figure and unit for a duration, with the unit fixed by the final value so a count-up
/// never switches units halfway.
fn time_parts(total_min: f64, shown_min: f64, en: bool) -> (String, &'static str) {
    if total_min >= 60. {
        let h = shown_min / 60.;
        let text = if total_min >= 6000. { grouped(h.round() as u64) } else { format!("{h:.1}") };
        (text, if en { "hours" } else { "小时" })
    } else {
        (format!("{}", shown_min.round() as u64), if en { "min" } else { "分钟" })
    }
}

/// Strokes a circle, leaving out every part outside `keep`.
pub(super) fn ring_clipped(w: &mut Window, o: (f32, f32), c: (f32, f32), r: f32, width: f32, color: Hsla, keep: &dyn Fn(f32, f32) -> bool) {
    let n = ((r * 0.6) as usize).clamp(64, 320);
    let mut seg: Pts = Vec::new();
    for i in 0..=n {
        let a = i as f32 / n as f32 * TAU;
        let p = (c.0 + r * a.cos(), c.1 + r * a.sin());
        if keep(p.0, p.1) {
            seg.push(p);
        } else {
            if seg.len() >= 2 {
                stroke_line(w, o, &seg, false, width, color);
            }
            seg.clear();
        }
    }
    if seg.len() >= 2 {
        stroke_line(w, o, &seg, false, width, color);
    }
}

/// A flat record: a deep disc in the cover's colour with fine grooves, a fixed sheen and a
/// two-tone label whose halves show the turn.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_disc(w: &mut Window, o: (f32, f32), c: (f32, f32), r: f32, angle: f32, body: Hsla, label: (Hsla, Hsla), hole: Hsla) {
    dot(w, o, c, r, body);
    let groove = hex(0xffffff).opacity(0.07);
    for f in [0.93_f32, 0.86, 0.79, 0.72, 0.65, 0.58, 0.51] {
        stroke_line(w, o, &circle_pts(c.0, c.1, r * f, 120), true, 0.8, groove);
    }
    let sheen = hex(0xffffff).opacity(0.08);
    for base in [-2.25_f32, -2.25 + PI] {
        let mut p = vec![c];
        p.extend(arc_pts(c.0, c.1, r * 0.96, base - 0.3, base + 0.3));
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

impl LocalPagesView {
    /// What a view hosted on the local pages (the artist profile) needs to draw in the Echo
    /// language: `None` when the pages draw their classic look.
    pub fn echo_host(&self, w: &Window, cx: &App) -> Option<EchoHost> {
        if !self.song_echo_on(w, cx) {
            return None;
        }
        let active = self.model.active_track_id.as_deref();
        let playing = self.model.featured_track().filter(|t| active == Some(t.id.as_str()))
            .map(|t| (t.artist.clone(), t.album.clone()));
        Some(EchoHost {
            motion: self.catalog_motion_ms > 120 && self.home_visual_frame.is_none(),
            playing,
            is_playing: self.model.playback.is_playing && active.is_some(),
        })
    }

    /// Whether the catalog draws as the Echo song list: the default preset, outside previews and
    /// workshop themes, unless `TWILIGHT_GPUI_LEGACY_SONG_LISTS` asks for the old table.
    pub(super) fn song_echo_on(&self, w: &Window, cx: &App) -> bool {
        self.model.preset_id == BuiltInThemePresetId::TwilightEchoDefault
            && !self.appearance_preview
            && ActiveThemeState::for_window(w, cx).and_then(|t| t.workshop_runtime.as_ref()).is_none()
            && std::env::var_os("TWILIGHT_GPUI_LEGACY_SONG_LISTS").is_none()
            && !twilight_ui::classic_frontend(cx)
    }

    pub(super) fn render_song_echo(&self, search_focus: FocusHandle, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let k = Kit::new(w, cx);
        let on = self.catalog_motion_ms > 120 && !cx.reduce_motion() && self.home_visual_frame.is_none();
        let started = *w.use_keyed_state("sl-echo-entrance", cx, |_, _| Instant::now()).read(cx);
        // As `Mo::entrance`: the look's pace scales every clock, and with the entrance off
        // the page starts settled.
        let pace = twilight_ui::nova::pace();
        let enter = if on && twilight_ui::nova::entrance() { started.elapsed().as_secs_f32() * pace } else { 100. };
        let clock = self.home_visual_frame.unwrap_or_else(|| self.home_animation_started.elapsed().as_secs_f32() * pace);
        let mo = Mo { on, enter, clock, vh: w.viewport_size().height.as_f32(), want: Rc::new(Cell::new(false)) };
        if on && enter < ENTER_END {
            mo.want.set(true);
        }
        let hero = self.model.featured_track();
        let tn = self.list_tone(hero, &k, &mo, w, cx);

        let width_state = w.use_keyed_state("library-content-width", cx, |_, _| None::<f32>);
        let host_w = (width_state.read(cx).unwrap_or(w.viewport_size().width.as_f32()) - 10.).max(0.);
        let side = twilight_ui::nova::margin((host_w * 0.042).clamp(24., 64.));
        let cw = (host_w.min(twilight_ui::nova::column(1440.)) - side * 2.).max(280.);

        // Rows: the database source when there is one, otherwise the filtered model.
        let query = self.model.search_query.trim().to_lowercase();
        let local = self.library_rows.is_none().then(|| self.filtered_tracks(&query, w, cx));
        let total = self.library_rows.as_ref().map_or_else(|| local.as_ref().map_or(0, |v| v.len()), |s| s.total);
        let narrowed = !self.model.search_query.trim().is_empty() || self.model.catalog_view.filters.count() > 0;

        // Playback.
        let active = self.model.active_track_id.clone();
        let playing = self.model.playback.is_playing && active.is_some();
        let pause_k = glide("sl-echo-pause", if playing { 1. } else { 0. }, 0.36, &mo, w, cx);
        let pos = self.list_position(active.as_deref().unwrap_or(""), &mo, w, cx);
        let dur = self.model.playback.duration_sec;
        let progress = if dur > 0. { (pos / dur).clamp(0., 1.) as f32 } else { 0. };

        // The listing's reveal restarts whenever what it lists changes.
        let list_key = format!("{query}|{:?}|{:?}", self.model.catalog_view, self.model.curation.active_letter);
        let run = {
            let key = list_key.clone();
            w.use_keyed_state("sl-echo-list-run", cx, move |_, _| ListRun { key, at: started, delay: 0.5 })
        };
        let (list_t, list_delay) = run.update(cx, |r, _| {
            if r.key != list_key {
                r.key = list_key.clone();
                r.at = Instant::now();
                r.delay = 0.;
            }
            (r.at.elapsed().as_secs_f32(), r.delay)
        });
        let list_t = if on && twilight_ui::nova::entrance() { list_t * pace } else { 100. };
        if list_t < list_delay + 0.8 + REVEAL_ROWS as f32 * 0.028 {
            mo.want.set(true);
        }

        let selecting = self.selection.selected_count() > 0;
        let check_k = glide("sl-echo-check", if selecting { 1. } else { 0. }, 0.4, &mo, w, cx);
        let cols = Cols { album: cw >= 720., quality: cw >= 980., narrow: cw < 600., cover: true };

        let scroll = self.table_scroll.0.borrow().base_handle.clone();
        if let Some(panel) = &self.people_search {
            panel.update(cx, |panel, _| panel.host_scroll = scroll.clone());
        }
        let stage_live = -scroll.offset().y.as_f32() < twilight_ui::nova::space(76.) + 360.;

        // The people card is a scoped library component. Built-in themes have
        // no Workshop document, so host it under its own `.song-echo` node
        // (instead of letting it open a bare one) to pick up the flat echo rules.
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
        let stage = self.list_stage(&k, &tn, &mo, cw, hero, playing, pause_k, progress, total, stage_live, locale, w, cx);
        let toolbar = self.list_toolbar(&k, &tn, &mo, cw, search_focus, locale, w, cx);
        let focus_controls = (self.model.curation.legacy_focus_ast.is_some() && self.model.curation.legacy_focus_editable).then(|| {
            self.render_legacy_focus_controls(k.lift.to_rgb(), k.hair.to_rgb(), k.field.to_rgb(), w, cx).into_any_element()
        });
        let selection = selecting.then(|| self.list_selection(&k, &tn, &mo, locale, w, cx));
        let rail = (!selecting).then(|| {
            self.list_rail(&k, &tn, &mo, total, narrowed, focus_controls.is_none(), locale, w, cx)
        });
        let heading = (total > 0).then(|| self.list_heading(&k, &tn, cols, check_k, total, locale));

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
        };

        let over_art = ActiveThemeState::nova_wallpaper(w, cx).is_some();
        // The transparent caption chooses ink from the wallpaper. Keep the
        // scrolling paper below it, without moving the hero at scroll origin.
        let caption = if over_art { twilight_shell::metrics::TITLEBAR_HEIGHT_PX } else { 0. };
        let listing = div()
            .flex()
            .flex_col()
            .when(!selecting || over_art, |d| d.mt(px(twilight_ui::nova::space(14.))))
            .when(over_art, |d| d.bg(k.page.opacity(0.90)).rounded(twilight_ui::nova::rad(20.)).pb(px(8.)))
            .when_some(rail, |d, rail| d.child(div().when(over_art, |r| r.px(px(16.)).pt(px(6.))).child(rail)))
            .when_some(self.online_catalog.as_ref(), |d, s| d.child(div().mt(px(twilight_ui::nova::space(10.))).child(super::online_catalog::panel(s, k.dark, cx))))
            .when_some(people, |d, p| d.child(p))
            .when_some(heading, |d, h| d.child(div().mt(px(twilight_ui::nova::space(10.))).child(h)))
            .child(div().mt(px(6.)).w_full().flex().flex_col().child(body));
        let column = div()
            .w_full()
            .max_w(px(twilight_ui::nova::column(1440.)))
            .mx_auto()
            .px(px(side))
            .pt(px((twilight_ui::nova::space(76.) - caption).max(0.)))
            .pb(px(136.))
            .flex()
            .flex_col()
            .font_family(twilight_ui::nova::hei())
            .text_color(k.ink)
            .child(stage)
            .child(div().mt(px(twilight_ui::nova::space(28.))).child(toolbar))
            .when_some(focus_controls, |d, el| d.child(div().mt(px(twilight_ui::nova::space(18.))).child(el)))
            .when_some(selection, |d, bar| d.child(div().mt(px(twilight_ui::nova::space(14.))).child(bar)))
            .child(listing);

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
        let host = div().relative().size_full().pt(px(caption)).child(page).child(
            div()
                .absolute()
                .top(px(caption))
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

    /// The model's rows after search and letter filters, cached across animation frames.
    pub(super) fn filtered_tracks(&self, query: &str, w: &mut Window, cx: &mut Context<Self>) -> Arc<Vec<(usize, Arc<LibraryTrackItem>)>> {
        let m = &self.model;
        let letter = m.curation.active_letter;
        let key = (m.content_revision, m.tracks.len(), m.tracks.as_ptr() as usize, query.to_string(), letter);
        let state = w.use_keyed_state("sl-echo-filtered", cx, |_, _| None::<Filtered>);
        if let Some(f) = state.read(cx).as_ref().filter(|f| f.key == key) {
            return f.rows.clone();
        }
        let rows: Vec<_> = m
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                let q_ok = query.is_empty()
                    || t.title.to_lowercase().contains(query)
                    || t.artist.to_lowercase().contains(query)
                    || t.album.to_lowercase().contains(query);
                q_ok && letter.is_none_or(|ch| super::song_list::initial_letter_bucket(&t.title) == ch)
            })
            .map(|(i, t)| (i, Arc::new(t.clone())))
            .collect();
        let rows = Arc::new(rows);
        state.update(cx, |s, _| *s = Some(Filtered { key, rows: rows.clone() }));
        rows
    }

    /// Picks the palette from the stage's cover and crossfades it when the cover changes.
    fn list_tone(&self, hero: Option<&LibraryTrackItem>, k: &Kit, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> Tone {
        let fallback = k.fallback;
        let plain = hue_set(&[], fallback);
        let target = match hero.and_then(|t| t.cover_url.as_deref()).filter(|s| !s.trim().is_empty()) {
            Some(url) => match cover_info(url, w, cx) {
                Ok(info) => Some((url.to_string(), hue_set(&info.hues, fallback))),
                Err(()) => None,
            },
            None => Some((String::new(), plain)),
        };
        let state = w.use_keyed_state("sl-echo-tone", cx, |_, _| ToneFade { key: None, from: plain, to: plain, at: Instant::now() });
        let on = mo.on;
        let (base, moving) = state.update(cx, |s, _| {
            let sample = |s: &ToneFade| blend_hues(s.from, s.to, cubic_io(s.at.elapsed().as_secs_f32() / TONE_SECS));
            if let Some((key, base)) = target
                && s.key.as_deref() != Some(key.as_str())
            {
                s.from = if on && s.key.is_some() { sample(s) } else { base };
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
        tone(base, k.page, k.dark)
    }

    /// Playback position between ticks.
    pub(super) fn list_position(&self, id: &str, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> f64 {
        let reported = self.model.playback.position_sec;
        let playing = self.model.playback.is_playing;
        let duration = self.model.playback.duration_sec;
        if !mo.on {
            return reported;
        }
        let state = w.use_keyed_state("sl-echo-clock", cx, |_, _| Clock { id: String::new(), pos: reported, at: Instant::now(), playing });
        state.update(cx, |c, _| {
            let predicted = c.pos + if c.playing { c.at.elapsed().as_secs_f64() } else { 0. };
            // A paused seek is an exact position, not drift in a running clock.
            if c.id != id || c.playing != playing || (!playing && c.pos != reported)
                || (predicted - reported).abs() > 0.9
            {
                c.id = id.to_string();
                c.pos = reported;
                c.at = Instant::now();
                c.playing = playing;
                return reported;
            }
            if duration > 0. { predicted.min(duration) } else { predicted }
        })
    }

    // -----------------------------------------------------------------------------------------
    // Stage
    // -----------------------------------------------------------------------------------------

    /// The covers for the stage's wall, kept until the library or the stage's track changes.
    fn wall(&self, hero: Option<&LibraryTrackItem>, want: usize, w: &mut Window, cx: &mut Context<Self>) -> Rc<Vec<Plate>> {
        let m = &self.model;
        let skip = hero.map(|t| t.album.trim().to_lowercase()).unwrap_or_default();
        let key: WallKey = (
            m.content_revision,
            m.albums.len(),
            m.tracks.len(),
            m.recent_tracks.first().map(|t| t.id.clone()),
            m.added_tracks.first().map(|t| t.id.clone()),
            skip.clone(),
            want,
        );
        let state = w.use_keyed_state("sl-echo-wall", cx, |_, _| None::<(WallKey, Rc<Vec<Plate>>)>);
        if let Some((seen, plates)) = state.read(cx).as_ref()
            && *seen == key
        {
            return plates.clone();
        }
        let plates = Rc::new(wall_plates(m, &skip, want));
        state.update(cx, |s, _| *s = Some((key, plates.clone())));
        plates
    }

    /// The stage: the library's name and figures on pale paper tinted by the cover, the cover
    /// itself on the right, and between them the library's other albums printed as a wall of
    /// dots in the cover's ink, fading out towards the words. The wall prints outwards from the
    /// cover on entrance; while music plays a slow swell rolls through it. Resting on a tile
    /// develops it into its cover; clicking it opens the album.
    #[allow(clippy::too_many_arguments)]
    fn list_stage(
        &self,
        k: &Kit,
        tn: &Tone,
        mo: &Mo,
        cw: f32,
        hero: Option<&LibraryTrackItem>,
        playing: bool,
        pause_k: f32,
        progress: f32,
        total: usize,
        live: bool,
        locale: UiLocale,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let b = mo.beat(Some(mo.enter));
        let m = &self.model;
        let en = locale.is_en();
        let narrow = cw < 720.;
        let g = wall_geometry(cw, mo.vh);
        let text_w = if narrow { cw - 56. } else { g.tw };
        let is_current = hero.is_some_and(|t| m.active_track_id.as_deref() == Some(t.id.as_str()));
        let hero_playing = is_current && playing;
        if live && hero_playing && mo.on {
            mo.want.set(true);
        }

        // ---- the wall
        let n_tiles = if narrow { 0 } else { g.tiles() };
        let plates = self.wall(hero, n_tiles, w, cx);
        let seen = w.use_keyed_state("sl-echo-wall-seen", cx, |_, _| HashMap::<String, Instant>::new());
        let side = g.tile_side();
        let mut prints: Vec<Print> = Vec::with_capacity(n_tiles + 2);
        let mut tiles: Vec<AnyElement> = Vec::new();
        let mut focus: Option<(f32, usize)> = None;
        for (i, plate) in plates.iter().enumerate().take(n_tiles) {
            let (left, top) = g.tile(i);
            let (state, hv) = hover(format!("sl-echo-hv-wall-{i}"), mo, w, cx);
            let screen = cover_info(&plate.url, w, cx).ok().and_then(|info| info.screen.clone());
            // A cover that loads late inks in rather than popping up.
            let k_in = match &screen {
                None => 0.,
                Some(_) if !mo.on => 1.,
                Some(_) => {
                    let at = seen.update(cx, |s, _| {
                        if s.len() > 256 {
                            s.clear();
                        }
                        *s.entry(plate.url.clone()).or_insert_with(Instant::now)
                    });
                    let x = at.elapsed().as_secs_f32() / 0.9;
                    if x < 1. {
                        mo.want.set(true);
                    }
                    expo(x)
                }
            };
            prints.push(Print { left, top, dots: g.tile_dots(), screen, echo: true, hv, k: k_in });
            // Tiles too faint to read are not offered to the pointer.
            if g.ink_fade(left + side / 2.) < 0.2 {
                continue;
            }
            if hv > focus.map_or(0.001, |f| f.0) {
                focus = Some((hv, i));
            }
            let develop = cubic_io(((hv - 0.12) / 0.88).clamp(0., 1.));
            let photo = (develop > 0.002).then(|| {
                posed(
                    img(resolve_image_source(&plate.url)).size(px(side)).rounded(twilight_ui::nova::rad(8.)).object_fit(ObjectFit::Cover).opacity(develop),
                    0.92 + 0.08 * develop,
                    0.,
                    0.,
                )
            });
            let action = match &plate.album {
                Some(id) => LocalPagesAction::OpenAlbum(id.clone()),
                None => LocalPagesAction::SetSearchQuery(plate.title.clone()),
            };
            let act = self.actions.clone();
            let label = if plate.artist.is_empty() { plate.title.clone() } else { format!("{} · {}", plate.title, plate.artist) };
            tiles.push(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .size(px(side))
                    .children(photo)
                    .child(
                        div()
                            .id(SharedString::from(format!("sl-wall-{i}")))
                            .absolute()
                            .inset_0()
                            .role(Role::Link)
                            .aria_label(label)
                            .cursor_pointer()
                            .on_hover(track_hover(&state))
                            .on_click(move |_, _, _| act.dispatch(&action)),
                    )
                    .into_any_element(),
            );
        }
        // Without covers to hang, the stage's own cover echoes beside itself, as on the home
        // page; without a track, a soft spot prints in the cover's place too.
        if !narrow && (hero.is_none() || (n_tiles > 0 && plates.is_empty())) {
            let screen = match hero.and_then(|t| t.cover_url.as_deref()).filter(|u| !u.trim().is_empty()) {
                Some(url) => cover_info(url, w, cx).ok().map(|info| info.screen.clone().unwrap_or_else(spot_screen)),
                None => Some(spot_screen()),
            };
            // The stage cover's echo is pure ornament; the look can turn it off.
            if n_tiles > 0 && plates.is_empty() && twilight_ui::nova::halftone() {
                prints.push(Print { left: g.right - g.cover.2, top: g.cover.1, dots: g.n, screen: screen.clone(), echo: true, hv: 0., k: 1. });
            }
            if hero.is_none() {
                prints.push(Print { left: g.cover.0, top: g.cover.1, dots: g.n, screen, echo: false, hv: 0., k: 1. });
            }
        }

        let play_k = glide("sl-echo-play", if hero_playing { 1. } else { 0. }, 0.7, mo, w, cx);
        let travelled = {
            let state = w.use_keyed_state("sl-echo-flow", cx, |_, _| Flow { d: 0., at: Instant::now() });
            // An ambient swell: paced by the look, and still when ambient motion is off.
            let speed = (34. * play_k * twilight_ui::nova::pace()) as f64;
            let on = mo.on && twilight_ui::nova::ambient();
            state.update(cx, |f, _| {
                let dt = f.at.elapsed().as_secs_f64().min(0.1);
                f.at = Instant::now();
                if on {
                    f.d += dt * speed;
                }
                f.d
            })
        };
        const WAVE: f32 = 210.;
        let phase = (travelled % WAVE as f64) as f32;
        let swell = 0.4 * play_k;
        let grow = b.lin(0.12, 1.6);
        let cover_k = b.out(0.18, 1.1);
        let ink_c = tn.a;
        let dark = k.dark;
        let reach = (g.cover.0 - g.from).max(1.);
        let bar = (is_current && hero.is_some()).then_some((progress, cover_k));
        let (bar_bg, bar_fg) = (tn.a.opacity(if dark { 0.32 } else { 0.24 }), tn.accent);
        let art = canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                let o = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
                let stock_p = g.pitch();
                for pr in &prints {
                    let Some(screen) = &pr.screen else { continue };
                    // The look's density re-screens each print over the same square.
                    let span = pr.dots as f32 * stock_p;
                    let dots = ((span / twilight_ui::nova::pitch(stock_p)).round() as usize).max(1);
                    let p = if dots == pr.dots { stock_p } else { span / dots as f32 };
                    let n = dots as f32;
                    for j in 0..dots {
                        for i in 0..dots {
                            let (u, v) = ((i as f32 + 0.5) / n, (j as f32 + 0.5) / n);
                            let (dx, dy) = (pr.left + (i as f32 + 0.5) * p, pr.top + (j as f32 + 0.5) * p);
                            let fade = if pr.echo { g.ink_fade(dx) } else { 1. };
                            let fade = fade + (1. - fade) * pr.hv;
                            if fade <= 0.002 {
                                continue;
                            }
                            let ink = screen.at(u, v, dark);
                            if ink <= 0.002 {
                                continue;
                            }
                            // Entrance: the wall prints outwards from the cover.
                            let away = g.cover.0 - dx;
                            let e = expo(grow * 1.9 - away.max(0.) / reach * 0.9) * pr.k;
                            let roll = 1. + swell * (TAU * (away - phase) / WAVE).sin();
                            let area = ((ink * fade).clamp(0., 1.) * (0.86 + 0.14 * pr.hv) * roll).min(1.) * e;
                            let r = twilight_ui::nova::dot(p * 0.5 * area.sqrt());
                            if r < 0.45 || !clear_of_corners(dx, dy, r, g.w, g.h, STAGE_RADIUS) {
                                continue;
                            }
                            dot(w, o, (dx, dy), r, ink_c);
                        }
                    }
                }
                // The playing song's progress, a hairline under its cover.
                if let Some((ratio, a)) = bar {
                    let (x, y, s) = g.cover;
                    let top = y + s + 14.;
                    let line = |x1: f32| vec![(x, top), (x1, top), (x1, top + 2.), (x, top + 2.)];
                    fill_polys(w, o, &[line(x + s)], bar_bg.opacity(a));
                    if ratio > 0.001 {
                        fill_polys(w, o, &[line(x + s * ratio.min(1.))], bar_fg.opacity(a));
                    }
                }
            },
        )
        .absolute()
        .left_0()
        .top_0()
        .w(px(cw))
        .h(px(g.h));

        // ---- words: the title, the library in figures, what is playing and the main actions
        let lib_total = if m.total_library_tracks > 0 { m.total_library_tracks } else { total };
        let minutes = m.total_library_duration_sec.max(0.) / 60.;
        let mut figs = vec![Fig { key: "songs", label: l(locale, "曲库", "Library"), value: lib_total as f64, unit: Some(l(locale, "首", "songs")), route: None }];
        if !m.albums.is_empty() {
            figs.push(Fig { key: "albums", label: l(locale, "专辑", "Albums"), value: m.albums.len() as f64, unit: Some(l(locale, "张", "albums")), route: Some("albums") });
        }
        if !m.artists.is_empty() {
            figs.push(Fig { key: "artists", label: l(locale, "艺术家", "Artists"), value: m.artists.len() as f64, unit: Some(l(locale, "位", "artists")), route: Some("artists") });
        }
        if minutes >= 1. {
            figs.push(Fig { key: "time", label: l(locale, "总时长", "Length"), value: minutes, unit: None, route: None });
        }
        let fs = twilight_ui::nova::title(if narrow { 24. } else { 26. });
        let gap = 22.;
        // Beside the art the figures keep to one line; the rarer counts give way first.
        if !narrow {
            while figs.len() > 1 && figs.iter().map(|f| f.width(fs, en)).sum::<f32>() + gap * 2. * (figs.len() - 1) as f32 > text_w {
                let drop = ["artists", "albums"].iter().find_map(|key| figs.iter().position(|f| f.key == *key)).unwrap_or(figs.len() - 1);
                figs.remove(drop);
            }
        }
        let mut fig_row = div().mt(px(18.)).flex().items_start().when(narrow, |d| d.flex_wrap().gap_x(px(28.)).gap_y(px(14.)));
        let count = figs.len();
        for (i, f) in figs.iter().enumerate() {
            let (state, hv) = hover(format!("sl-echo-hv-fig-{}", f.key), mo, w, cx);
            let hv = if f.route.is_some() { hv } else { 0. };
            let ck = b.out(0.22 + i as f32 * 0.07, 1.5) as f64;
            let (num, unit) = f.parts(f.value * ck, en);
            let ruled = !narrow && i > 0;
            let mut cell = div()
                .id(SharedString::from(format!("sl-fig-{}", f.key)))
                .relative()
                .flex()
                .flex_col()
                .when(!narrow, |d| d.pl(px(if i == 0 { 0. } else { gap })).pr(px(if i + 1 == count { 0. } else { gap })))
                .when(ruled, |d| d.child(div().absolute().left_0().top(px(3.)).bottom(px(3.)).w(px(1.)).bg(k.hair)))
                .child(
                    div()
                        .h(px(18.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(hei(12.5, FontWeight::MEDIUM).line_height(px(18.)).whitespace_nowrap().text_color(mix(k.mute, k.ink, hv)).child(f.label))
                        .when(f.route.is_some(), |d| d.child(posed(arrow(tn.accent.opacity(hv), 1.4).w(px(13.)).h(px(9.)), 1., -5. + 5. * hv, 0.))),
                )
                .child(
                    div()
                        .mt(px(6.))
                        .flex()
                        .items_end()
                        .gap(px(5.))
                        .child(figure(fs, FontWeight::SEMIBOLD).line_height(px(fs.round())).text_color(mix(k.ink, tn.accent, hv)).child(num))
                        .child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).whitespace_nowrap().text_color(k.mute).child(unit)),
                );
            if let Some(route) = f.route {
                let act = self.actions.clone();
                cell = cell
                    .role(Role::Link)
                    .aria_label(f.label)
                    .cursor_pointer()
                    .on_hover(track_hover(&state))
                    .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::HomeShelfRoute(route)));
            }
            fig_row = fig_row.child(rise(cell, b.out(0.16 + i as f32 * 0.07, 0.9), 14.));
        }

        // What is playing; while the pointer rests on the wall, the album under it.
        let ak = focus.map_or(0., |(hv, _)| cubic_io(hv));
        let mut now = div().relative().w_full().h(px(20.));
        if let Some(t) = hero {
            let word = if is_current {
                if playing { l(locale, "正在播放", "Now playing") } else { l(locale, "已暂停", "Paused") }
            } else {
                l(locale, "最近播放", "Recently played")
            };
            let text = if t.artist.trim().is_empty() { t.title.clone() } else { format!("{} · {}", t.title, t.artist) };
            let layer = div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(hei(13., FontWeight::SEMIBOLD).line_height(px(20.)).flex_shrink_0().text_color(tn.accent).child(word))
                .child(hei(13., FontWeight::MEDIUM).line_height(px(20.)).min_w_0().truncate().text_color(k.mute).child(text));
            now = now.child(posed(layer.opacity(1. - ak), 1., 0., -6. * ak));
        }
        if let Some((_, i)) = focus
            && ak > 0.001
        {
            let plate = &plates[i];
            let word = if plate.album.is_some() { l(locale, "打开专辑", "Open album") } else { l(locale, "只看这张专辑", "Show this album") };
            let text = if plate.artist.is_empty() { plate.title.clone() } else { format!("{} · {}", plate.title, plate.artist) };
            let layer = div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(arrow(tn.accent, 1.5).w(px(14.)).h(px(9.)).flex_shrink_0())
                .child(hei(13., FontWeight::SEMIBOLD).line_height(px(20.)).flex_shrink_0().text_color(tn.accent).child(word))
                .child(hei(13., FontWeight::MEDIUM).line_height(px(20.)).min_w_0().truncate().text_color(k.ink.opacity(0.78)).child(text));
            now = now.child(posed(layer.opacity(ak), 1., 0., 6. * (1. - ak)));
        }

        let enabled = total > 0;
        let pills = rise(
            div()
                .mt(px(16.))
                .flex()
                .flex_wrap()
                .gap(px(10.))
                .child(self.stage_pill("sl-play-all", l(locale, "播放全部", "Play All"), true, enabled, LocalPagesAction::PlayAllTracks, tn, mo, w, cx))
                .child(self.stage_pill("sl-shuffle-all", l(locale, "随机播放", "Shuffle"), false, enabled, LocalPagesAction::ShuffleAllTracks, tn, mo, w, cx)),
            b.out(0.42, 0.9),
            12.,
        );
        let ts = twilight_ui::nova::title(if narrow { 34. } else { 46. });
        let head = rise(
            hei(ts, FontWeight::BOLD).line_height(px((ts * 1.12).round())).text_color(k.ink).child(l(locale, "全部歌曲", "All Songs")),
            b.out(0.08, 0.9),
            22.,
        );
        let words_top = div().flex().flex_col().child(head).child(fig_row);
        let words_bottom = div()
            .flex()
            .flex_col()
            .min_w_0()
            .when(hero.is_some() || focus.is_some(), |d| d.child(rise(now, b.out(0.34, 0.9), 12.)))
            .child(pills);

        if narrow {
            let panel = div()
                .w_full()
                .rounded(twilight_ui::nova::rad(STAGE_RADIUS))
                .bg(tn.paper)
                .p(px(28.))
                .flex()
                .flex_col()
                .gap(px(26.))
                .on_children_prepainted(record("sl-echo-stage"))
                .child(words_top)
                .child(words_bottom);
            return rise(panel, b.out(0., 0.8), 18.);
        }

        // ---- the cover: a flat square proof; clicking it plays or pauses
        let sleeve = hero.map(|t| {
            let (x, y, s) = g.cover;
            let radius = (s * 0.05).clamp(10., 14.).round();
            let (sv_state, sv_hv) = hover("sl-echo-hv-sleeve", mo, w, cx);
            let face = match t.cover_url.as_deref().filter(|u| !u.trim().is_empty()) {
                Some(url) => img(resolve_image_source(url)).absolute().inset_0().size_full().rounded(px(radius)).object_fit(ObjectFit::Cover).into_any_element(),
                None => div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(hei((s * 0.42).round(), FontWeight::BLACK).line_height(px((s * 0.46).round())).text_color(tn.on_b.opacity(0.85)).child(initial(&t.title)))
                    .into_any_element(),
            };
            let pause = if is_current { pause_k } else { 0. };
            let button = div()
                .absolute()
                .left(px(s / 2. - 30.))
                .top(px(s / 2. - 30.))
                .size(px(60.))
                .rounded_full()
                .bg(tn.accent)
                .flex()
                .items_center()
                .justify_center()
                .child(posed(play_pause_mark(tn.on_accent, 20., pause), 1., if pause > 0.5 { 0. } else { 2. }, 0.));
            let act = self.actions.clone();
            let id = t.id.clone();
            let aria = if hero_playing { l(locale, "暂停", "Pause").to_string() } else { format!("{} {}", l(locale, "播放", "Play"), t.title) };
            let el = div()
                .id("sl-echo-sleeve")
                .role(Role::Button)
                .aria_label(aria)
                .cursor_pointer()
                .relative()
                .size(px(s))
                .rounded(px(radius))
                .overflow_hidden()
                .bg(tn.b)
                .on_hover(track_hover(&sv_state))
                .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::TogglePlayPauseHero(id.clone())))
                .child(face)
                .child(div().absolute().inset_0().bg(hex(0x000000).opacity(0.2 * sv_hv)))
                .child(posed(button.opacity(sv_hv), 0.7 + 0.3 * sv_hv, 0., 0.));
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .size(px(s))
                .child(posed(el.opacity(cover_k), (0.94 + 0.06 * cover_k) * (1. + 0.02 * sv_hv), 0., 6. * (1. - cover_k)))
        });

        let panel = div()
            .relative()
            .w_full()
            .h(px(g.h))
            .rounded(twilight_ui::nova::rad(STAGE_RADIUS))
            .bg(tn.paper)
            .overflow_hidden()
            .on_children_prepainted(record("sl-echo-stage"))
            .child(art)
            .children(tiles)
            .children(sleeve)
            .child(
                div()
                    .absolute()
                    .left(px(g.tx))
                    .top(px(g.pad - 4.))
                    .bottom(px(g.pad))
                    .w(px(g.tw))
                    .flex()
                    .flex_col()
                    .justify_between()
                    .child(words_top)
                    .child(words_bottom),
            );
        rise(panel, b.out(0., 0.8), 18.)
    }

    /// The stage's main actions; the primary one is filled with the cover's colour.
    #[allow(clippy::too_many_arguments)]
    fn stage_pill(
        &self,
        id: &'static str,
        label: &'static str,
        primary: bool,
        enabled: bool,
        action: LocalPagesAction,
        tn: &Tone,
        mo: &Mo,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (state, hv) = hover(format!("sl-echo-hv-{id}"), mo, w, cx);
        let hv = if enabled { hv } else { 0. };
        let (bg, fg) = if primary {
            (tn.accent, tn.on_accent)
        } else {
            (mix(tn.wash, tn.accent, hv), mix(tn.accent, tn.on_accent, hv))
        };
        let icon = if primary {
            posed(play_pause_mark(fg, 13., 0.), 1., 2. * hv, 0.)
        } else {
            posed(ThemeIcon::new(ThemeIconSlot::PlaybackShuffle).size(px(16.)).color(fg), 1., 0., 0.)
        };
        let content = |d: gpui::Stateful<Div>| {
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
    // Toolbar: search, online switch, filters, library tools and refresh
    // -----------------------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn list_toolbar(
        &self,
        k: &Kit,
        tn: &Tone,
        mo: &Mo,
        cw: f32,
        search_focus: FocusHandle,
        locale: UiLocale,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let b = mo.beat(Some(mo.enter));
        let narrow = cw < 760.;
        let focused = search_focus.is_focused(w);
        let fk = glide("sl-echo-search-focus", if focused { 1. } else { 0. }, 0.3, mo, w, cx);
        let act_search = self.actions.clone();
        let mut search = div()
            .h(px(46.))
            .flex_1()
            .min_w(px(220.))
            .when(!narrow, |d| d.max_w(px(560.)))
            .pl(px(18.))
            .pr(px(14.))
            .flex()
            .items_center()
            .gap(px(12.))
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
                        .placeholder(l(locale, "搜索歌曲、歌手、专辑或文件夹", "Search tracks, artists, albums, or folders"))
                        .track_focus(search_focus.clone())
                        .on_change(move |q, _w, _cx| act_search.dispatch(&LocalPagesAction::SetSearchQuery(q))),
                ),
            );
        if !self.appearance_preview {
            let online_on = self.model.online_search_enabled;
            let ok = glide("sl-echo-online", if online_on { 1. } else { 0. }, 0.32, mo, w, cx);
            let online_key = self.actions.clone();
            let act_on = self.actions.clone();
            search = search.child(div().w(px(1.)).h(px(18.)).bg(k.hair)).child(
                div()
                    .on_children_prepainted(|bounds, _, cx| twilight_ui::audit::record("sl-online-search-toggle".to_string(), bounds, cx))
                    .id("sl-online-search-toggle")
                    .role(Role::CheckBox)
                    .aria_label(l(locale, "搜索网络歌曲", "Search Online Tracks"))
                    .aria_toggled(online_on.into())
                    .tab_index(0)
                    .on_key_down(move |ev, w, cx| {
                        if matches!(ev.keystroke.key.as_str(), "space" | " ") {
                            if !ev.is_held {
                                online_key.dispatch(&LocalPagesAction::ToggleOnlineSearch);
                            }
                            w.prevent_default();
                            cx.stop_propagation();
                        }
                    })
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, _, _| act_on.dispatch(&LocalPagesAction::ToggleOnlineSearch))
                    .child(hei(13., FontWeight::MEDIUM).text_color(mix(k.mute, tn.accent, ok)).child(l(locale, "网络搜索", "Online")))
                    .child(
                        div()
                            .relative()
                            .w(px(36.))
                            .h(px(20.))
                            .rounded_full()
                            .bg(mix(k.ink.opacity(0.16), tn.accent, ok))
                            .child(div().absolute().top(px(2.)).left(px(2. + 16. * ok)).size(px(16.)).rounded_full().bg(hex(0xffffff))),
                    ),
            );
        }

        let mut right = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .flex_shrink_0()
            .child(super::album_detail::catalog_filters(self, k.dark, w, cx))
            .child(self.list_tools(k, tn, mo, locale, w, cx));
        if !self.appearance_preview {
            let (state, hv) = hover("sl-echo-hv-refresh", mo, w, cx);
            let wash = solid_wash(k, tn);
            right = right.child(
                control_raw("sl-refresh".into(), LocalPagesAction::RefreshLibrary, &self.actions)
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
        rise(row, b.out(0.3, 0.9), 14.)
    }

    /// "库管理": the library tools, in a menu that unfolds under its button.
    fn list_tools(&self, k: &Kit, tn: &Tone, mo: &Mo, locale: UiLocale, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use LibraryDetailSection as Section;
        use LocalPagesAction as A;
        let state = w.use_keyed_state("catalog-tools-open", cx, |_, _| false);
        let open = *state.read(cx);
        let (tv_state, tv) = hover("sl-echo-hv-tools", mo, w, cx);
        let flip = glide("sl-echo-tools-flip", if open { 1. } else { 0. }, 0.3, mo, w, cx);
        let lit = tv.max(flip);
        let wash = solid_wash(k, tn);
        let removed = self.model.catalog_removed_count;
        // A press on the button while the menu is open closes it on the way down; remember when,
        // so the click that follows does not open it again.
        let shut_at = w.use_keyed_state("sl-echo-tools-shut", cx, |_, _| None::<Instant>);
        let toggle = state.clone();
        let shut_seen = shut_at.clone();
        let esc = state.clone();
        let trigger = div()
            .on_children_prepainted(|b, _, cx| twilight_ui::audit::record("catalog-tools-trigger".into(), b, cx))
            .id("catalog-tools-trigger")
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
            .when(removed > 0, |d| {
                d.child(figure(11., FontWeight::SEMIBOLD).px(px(6.)).py(px(2.)).rounded_full().bg(tn.accent).text_color(tn.on_accent).child(removed.to_string()))
            })
            .child(chevron_mark(mix(k.mute, tn.accent, lit), 12., flip, 1.6));

        let mut tools = div().relative().flex().flex_col().items_end().child(trigger);
        if open {
            let at = *w.use_keyed_state("sl-echo-tools-at", cx, |_, _| Instant::now()).read(cx);
            let mb = mo.beat(Some(at.elapsed().as_secs_f32()));
            let mk = mb.out(0., 0.42);
            let close = state.clone();
            let shut = shut_at.clone();
            // Three short columns rather than one tall list, so the panel opens below its button
            // even in a short window. A narrow window stacks them.
            let stacked = w.viewport_size().width.as_f32() < 640.;
            let mut menu = div()
                .id("catalog-tools-menu")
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
            type Entry = (&'static str, &'static str, &'static str, LocalPagesAction);
            let groups: [(&'static str, &'static str, Vec<Entry>); 3] = [
                (
                    "维护与检查",
                    "Maintain",
                    vec![
                        ("歌曲与专辑版本", "歌曲与专辑版本", "Versions", A::SetDetailSection(Section::MusicVersions)),
                        ("音乐库整理", "音乐库整理", "Library Organizer", A::Maintenance(MaintenanceAction::OpenInbox)),
                        ("响度分析与结果", "响度分析与结果", "Loudness Analysis", A::Maintenance(MaintenanceAction::OpenLoudness)),
                        ("重复检查", "重复检查", "Duplicate Check", A::Maintenance(MaintenanceAction::OpenTool(MaintenanceTool::Duplicates))),
                        ("已移除", "已移除", "Removed", A::Curation(CurationAction::OpenRemovedRecords)),
                    ],
                ),
                (
                    "探索与偏好",
                    "Explore",
                    vec![
                        ("音乐探索", "音乐探索", "Explore", A::SetDetailSection(Section::MusicExploration)),
                        ("个人评分", "个人评分", "Ratings", A::SetDetailSection(Section::PersonalRatings)),
                        ("偏好", "偏好", "Preferences", A::SetDetailSection(Section::PersonalPreferences)),
                    ],
                ),
                (
                    "导入与设置",
                    "Import",
                    vec![
                        ("导入音乐", "导入音乐", "Import Music", A::Curation(CurationAction::OpenImportDialog)),
                        ("曲库设置", "曲库设置", "Library Settings", A::OpenImportSettings),
                    ],
                ),
            ];
            let mut n = 0usize;
            for (g, (head_zh, head_en, entries)) in groups.into_iter().enumerate() {
                let mut column = div()
                    .flex()
                    .flex_col()
                    .when(!stacked, |d| d.w(px(178.)))
                    .when(stacked && g > 0, |d| d.mt(px(6.)).pt(px(6.)).border_t_1().border_color(k.hair))
                    .child(rise(
                        div()
                            .h(px(32.))
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(hei(12., FontWeight::SEMIBOLD).whitespace_nowrap().text_color(k.mute).child(l(locale, head_zh, head_en)))
                            .child(div().flex_1().h(px(1.)).bg(k.hair)),
                        mb.out(0.02 + g as f32 * 0.05, 0.36),
                        6.,
                    ));
                for (id_key, zh, en_label, action) in entries {
                    let (est, ehv) = hover(format!("sl-echo-hv-tool-{n}"), mo, w, cx);
                    let bus = self.actions.clone();
                    let close = state.clone();
                    let text = l(locale, zh, en_label);
                    let text = if id_key == "已移除" { format!("{text} {removed}") } else { text.to_string() };
                    let entry = div()
                        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(format!("catalog-tools-{id_key}"), b, cx))
                        .id(id_key)
                        .role(Role::MenuItem)
                        .aria_label(text.clone())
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
                    column = column.child(rise(entry, mb.out(0.05 + g as f32 * 0.05 + n as f32 * 0.018, 0.36), 6.));
                    n += 1;
                }
                if g > 0 && !stacked {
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
    // Rail: the count and the tag tools, or the selection's actions
    // -----------------------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn list_rail(
        &self,
        k: &Kit,
        tn: &Tone,
        mo: &Mo,
        total: usize,
        narrowed: bool,
        tools: bool,
        locale: UiLocale,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use LocalPagesAction as A;
        let b = mo.beat(Some(mo.enter));
        let shown = glide("sl-echo-count", total as f32, 0.7, mo, w, cx);
        let count = grouped(shown.round().max(0.) as u64);
        let words = if narrowed {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(hei(14., FontWeight::MEDIUM).text_color(k.mute).child(l(locale, "找到", "Found")))
                .child(figure(15., FontWeight::SEMIBOLD).text_color(tn.accent).child(count))
                .child(hei(14., FontWeight::MEDIUM).text_color(k.mute).child(l(locale, "首歌曲", "songs")))
        } else {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(hei(14., FontWeight::MEDIUM).text_color(k.mute).child(l(locale, "共", "")))
                .child(figure(15., FontWeight::SEMIBOLD).text_color(k.ink).child(count))
                .child(hei(14., FontWeight::MEDIUM).text_color(k.mute).child(l(locale, "首歌曲", "songs")))
        };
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
        let mut right = div().flex().items_center().gap(px(4.)).flex_shrink_0();
        if tools && !self.appearance_preview {
            let wash = solid_wash(k, tn);
            for (id, label, action) in [
                ("sl-reread-tags", l(locale, "重新读取标签", "Reread Tags"), A::RefreshLibrary),
                ("sl-manage-tags", l(locale, "管理标签", "Manage Tags"), A::SetDetailSection(LibraryDetailSection::MusicTags)),
                ("sl-open-focus", l(locale, "组合查询", "Combined Query"), A::SetDetailSection(LibraryDetailSection::MusicFocus)),
            ] {
                let (state, hv) = hover(format!("sl-echo-hv-{id}"), mo, w, cx);
                let ink = mix(k.soft, tn.accent, hv);
                let icon = match id {
                    "sl-reread-tags" => reload_mark(ink, 15., -0.5 + hv * PI, 1.5),
                    "sl-manage-tags" => tag_mark(ink, 15., hv, 1.4),
                    _ => venn_mark(ink, 15., hv, 1.4),
                };
                right = right.child(
                    control_raw(id.into(), action, &self.actions)
                        .role(Role::Button)
                        .aria_label(label)
                        .on_hover(track_hover(&state))
                        .h(px(34.))
                        .px(px(13.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .bg(wash.opacity(hv))
                        .focus_visible(move |s| s.bg(wash))
                        .child(icon)
                        .child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).text_color(ink).child(label)),
                );
            }
        }
        rise(div().w_full().min_h(px(44.)).flex().flex_wrap().items_center().justify_between().gap(px(10.)).child(left).child(right), b.out(0.38, 0.9), 10.)
    }

    /// Transient actions share one lens, or use the cover colour without glass.
    pub(super) fn list_selection(&self, k: &Kit, tn: &Tone, mo: &Mo, locale: UiLocale, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use LocalPagesAction as A;
        let glass = ActiveThemeState::for_window(w, cx).is_some_and(ActiveThemeState::floating_controls_glass);
        let at = *w.use_keyed_state("sl-echo-bulk-at", cx, |_, _| Instant::now()).read(cx);
        let sb = mo.beat(Some(at.elapsed().as_secs_f32()));
        let bk = sb.out(0., 0.5);
        let count = self.selection.selected_count();
        let shown = glide("sl-echo-bulk-count", count as f32, 0.4, mo, w, cx);
        let fg = if glass { k.ink } else { tn.on_accent };
        let danger = hex(0xe5484d);
        let mut bar = div()
            .on_children_prepainted(|b, _, cx| twilight_ui::audit::record("sl-bulk-toolbar".into(), b, cx))
            .id("sl-bulk-toolbar")
            .w_full()
            .min_h(px(56.))
            .pl(px(24.))
            .pr(px(10.))
            .py(px(8.))
            .rounded(twilight_ui::nova::rad(28.))
            .when(!glass, |d| d.bg(tn.accent))
            .when(glass, |d| d.relative().child(
                twilight_ui::LiquidGlassBox::reading_panel("sl-bulk-lens", twilight_ui::nova::rad(28.))
                    .absolute().inset_0().size_full().box_shadows(Vec::new())
            ))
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
                    .child(hei(14., FontWeight::MEDIUM).text_color(fg.opacity(0.85)).child(l(locale, "已选择", "Selected")))
                    .child(figure(17., FontWeight::SEMIBOLD).text_color(fg).child(grouped(shown.round().max(0.) as u64)))
                    .child(hei(14., FontWeight::MEDIUM).text_color(fg.opacity(0.85)).child(l(locale, "首", "songs"))),
            )
            .child(div().flex_1());
        for (i, (id, text, action)) in [
            ("sl-bulk-all", l(locale, "选中全部查询结果", "Select All Matching"), A::SelectWholeCatalog),
            ("sl-bulk-queue-add", l(locale, "添加到播放队列", "Add to Queue"), A::Curation(CurationAction::BulkQueueAdd)),
            ("sl-bulk-loudness", l(locale, "响度分析", "Analyze Loudness"), A::Maintenance(MaintenanceAction::AnalyzeSelected)),
            ("sl-bulk-favorite", l(locale, "切换应用收藏", "Toggle Favorite"), A::Curation(CurationAction::BulkFavorite)),
            ("sl-bulk-tags", l(locale, "编辑标签", "Edit Tags"), A::Maintenance(MaintenanceAction::EditSelectedTags)),
            ("sl-bulk-remove", l(locale, "从音乐库移除", "Remove from Library"), A::Curation(CurationAction::BulkRemoveFromLibrary)),
            ("sl-bulk-trash", l(locale, "移到回收站", "Move to Trash"), A::Curation(CurationAction::BulkMoveToTrash)),
            ("sl-bulk-clear", l(locale, "取消", "Cancel"), A::Curation(CurationAction::BulkClearSelection)),
        ]
        .into_iter()
        .enumerate()
        {
            let (state, hv) = hover(format!("sl-echo-hv-{id}"), mo, w, cx);
            let trash = id == "sl-bulk-trash";
            let clear = id == "sl-bulk-clear";
            let bg = if trash {
                mix(fg.opacity(0.12), danger, hv)
            } else if clear {
                fg.opacity(0.0 + 0.14 * hv)
            } else {
                fg.opacity(0.12 + 0.12 * hv)
            };
            let tc = if trash { mix(fg, hex(0xffffff), hv) } else { fg };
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
                .child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).text_color(tc).child(text));
            bar = bar.child(rise(button, sb.out(0.08 + i as f32 * 0.03, 0.45), 8.));
        }
        posed(bar.opacity(bk), 0.97 + 0.03 * bk, 0., 12. * (1. - bk))
    }

    // -----------------------------------------------------------------------------------------
    // Column heading
    // -----------------------------------------------------------------------------------------

    pub(super) fn list_heading(&self, k: &Kit, tn: &Tone, cols: Cols, check_k: f32, total: usize, locale: UiLocale) -> AnyElement {
        let label = |text: &'static str| hei(12., FontWeight::MEDIUM).text_color(k.mute).whitespace_nowrap().child(text);
        let count = self.selection.selected_count();
        let all = count > 0 && count >= total;
        let some = count > 0 && !all;
        let act = self.actions.clone();
        let check = (check_k > 0.001).then(|| div().w(px(36. * check_k)).h_full().flex_shrink_0().overflow_hidden().flex().items_center().child(
            div()
                .on_children_prepainted(|b, _, cx| twilight_ui::audit::record("sl-select-all".to_string(), b, cx))
                .id("sl-select-all")
                .role(Role::CheckBox)
                .aria_label(l(locale, "全选", "Select all"))
                .aria_toggled(all.into())
                .ml(px(14.))
                .size(px(18.))
                .rounded(twilight_ui::nova::rad(6.))
                .border(px(1.5))
                .border_color(if all || some { tn.accent } else { k.mute.opacity(0.6) })
                .bg(if all || some { tn.accent } else { gpui::transparent_black() })
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .opacity(check_k)
                .on_mouse_down(MouseButton::Left, move |_, _, _| act.dispatch(&LocalPagesAction::Curation(CurationAction::ToggleSelectAll)))
                .when(all, |d| d.child(tick_mark(tn.on_accent, 14., 1., 1.8)))
                .when(some, |d| d.child(div().w(px(8.)).h(px(2.)).rounded_full().bg(tn.on_accent))),
        ));
        let index_w = if cols.narrow { 44. } else { 56. };
        div()
            .w_full()
            .h(px(40.))
            .flex()
            .items_center()
            .border_b_1()
            .border_color(k.hair)
            .when_some(check, |d, c| d.child(c))
            .child(div().w(px(index_w)).flex_shrink_0().flex().justify_center().child(label("#")))
            .when(cols.cover, |d| d.child(div().w(px(58.)).flex_shrink_0().child(label(l(locale, "标题", "Title")))))
            .child(
                div()
                    .flex_grow(1.)
                    .flex_basis(px(0.))
                    .min_w_0()
                    .flex_shrink(1.)
                    .when(!cols.cover, |d| d.pl(px(14.)).child(label(l(locale, "标题", "Title")))),
            )
            .when(cols.album, |d| d.child(div().flex_grow(1.).flex_basis(px(0.)).min_w_0().child(label(l(locale, "专辑", "Album")))))
            .when(cols.quality, |d| d.child(div().w(px(136.)).flex_shrink_0().child(label(l(locale, "音质", "Quality")))))
            .child(div().w(px(76.)).pr(px(22.)).flex_shrink_0().flex().justify_end().child(label(l(locale, "时长", "Time"))))
            .into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Empty state
    // -----------------------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    pub(super) fn list_empty(&self, k: &Kit, tn: &Tone, mo: &Mo, narrowed: bool, locale: UiLocale, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let b = mo.beat(Some(mo.enter));
        let (title, body) = if narrowed {
            (l(locale, "没有匹配的歌曲", "No matching tracks"), l(locale, "请更改搜索内容或清除筛选条件。", "Change your search or clear the filters."))
        } else {
            (
                l(locale, "这里还没有歌曲", "No tracks yet"),
                l(locale, "导入一个本地音乐文件夹，歌曲会按顺序排列在这里。", "Import a local music folder and its songs will line up here."),
            )
        };
        let marks = spot_print(tn.a, 88., b.lin(0.2, 1.2), k.dark);
        let action = if narrowed {
            (!self.model.search_query.trim().is_empty())
                .then(|| (l(locale, "清除搜索", "Clear search"), LocalPagesAction::SetSearchQuery(String::new())))
        } else if self.appearance_preview {
            None
        } else {
            Some((l(locale, "导入音乐", "Import Music"), LocalPagesAction::Curation(CurationAction::OpenImportDialog)))
        };
        let button = action.map(|(label, act)| {
            let (state, hv) = hover("sl-echo-hv-empty", mo, w, cx);
            let el = control_raw("sl-echo-empty-action".into(), act, &self.actions)
                .role(Role::Button)
                .aria_label(label)
                .on_hover(track_hover(&state))
                .mt(px(22.))
                .h(px(44.))
                .px(px(24.))
                .rounded_full()
                .bg(mix(tn.wash, tn.accent, hv))
                .flex()
                .items_center()
                .gap(px(10.))
                .child(hei(14., FontWeight::SEMIBOLD).line_height(px(20.)).text_color(mix(tn.accent, tn.on_accent, hv)).child(label))
                .child(posed(arrow(mix(tn.accent, tn.on_accent, hv), 1.5).w(px(14.)).h(px(9.)), 1., 3. * hv, 0.));
            posed(el, 1. + 0.03 * hv, 0., 0.)
        });
        let panel = div()
            .w_full()
            .mt(px(10.))
            .py(px(64.))
            .px(px(32.))
            .rounded(twilight_ui::nova::rad(STAGE_RADIUS))
            .bg(k.field)
            .flex()
            .flex_col()
            .items_center()
            .child(marks)
            .child(hei(20., FontWeight::BOLD).mt(px(22.)).text_color(k.ink).child(title))
            .child(hei(14., FontWeight::MEDIUM).mt(px(6.)).text_color(k.mute).text_center().child(body))
            .when_some(button, |d, b| d.child(b));
        rise(panel, b.out(0.45, 0.9), 16.)
    }
}

pub(super) fn tn_accent_line(c: Hsla) -> Hsla {
    Hsla { a: 1., ..c }
}

// ---------------------------------------------------------------------------------------------
// Rows
// ---------------------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub(super) fn echo_row(
    p: &Paint,
    mo: &Mo,
    t: &LibraryTrackItem,
    display: usize,
    index: usize,
    selected: bool,
    current: bool,
    source_label: Option<String>,
    bus: &LocalPagesActions,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let k = p.k;
    let tn = p.tn;
    let id = t.id.clone();
    let (hv_state, hv) = hover(format!("sl-echo-hv-{index}-{id}"), mo, w, cx);
    let sel = glide(format!("sl-echo-sel-{index}-{id}"), if selected { 1. } else { 0. }, 0.32, mo, w, cx);
    let cur = glide(format!("sl-echo-cur-{index}-{id}"), if current { 1. } else { 0. }, 0.5, mo, w, cx);
    let fh = w
        .use_keyed_state(SharedString::from(format!("catalog-focus-{index}-{id}")), cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone();
    let ring = fh.is_focused(w) && w.last_input_was_keyboard();
    let action = |gesture| LocalPagesAction::CatalogRow { id: id.clone(), index, gesture };
    let sub = |name: &str, g| control_raw(format!("sl-row-{display}-{name}"), action(g), bus);
    let accent = tn.accent;
    let wash = solid_wash(&k, &tn);

    let keys = bus.clone();
    let key_focus = fh.clone();
    let keyboard_id = id.clone();
    let click_bus = bus.clone();
    let click_id = id.clone();
    let audit = format!("sl-row-{display}");
    let mut row = div()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(audit.clone(), b, cx))
        .id(SharedString::from(format!("catalog-row-{index}-{id}")))
        .track_focus(&fh)
        .role(Role::Row)
        .aria_label(format!("{} · {}，按回车播放，空格选择", t.title, t.artist))
        .aria_selected(selected)
        .tab_stop(true)
        .relative()
        .w_full()
        .h(px(row_h()))
        .flex()
        .items_center()
        .rounded(twilight_ui::nova::rad(16.))
        .cursor_pointer()
        .on_hover(track_hover(&hv_state))
        .on_mouse_down(MouseButton::Right, bus.track_context_handler(id.clone(), Some(index)))
        .on_click(move |event, _, cx| {
            if matches!(event, ClickEvent::Keyboard(_)) {
                cx.stop_propagation();
                return;
            }
            click_bus.dispatch(&LocalPagesAction::CatalogRow {
                id: click_id.clone(),
                index,
                gesture: Gesture::Click {
                    count: event.click_count(),
                    control: event.modifiers().control || event.modifiers().platform,
                    shift: event.modifiers().shift,
                },
            })
        })
        .on_key_down(move |e, w, cx| {
            let m = e.keystroke.modifiers;
            if !key_focus.is_focused(w) || m.alt || m.platform || m.shift {
                return;
            }
            if e.keystroke.key == "a" && m.control {
                if !e.is_held {
                    keys.dispatch(&LocalPagesAction::SelectWholeCatalog);
                }
                w.prevent_default();
                cx.stop_propagation();
                return;
            }
            let gesture = match e.keystroke.key.as_str() {
                "enter" if !m.control => Gesture::Play,
                "space" | " " => Gesture::Toggle,
                _ => return,
            };
            if !e.is_held {
                keys.dispatch(&LocalPagesAction::CatalogRow { id: keyboard_id.clone(), index, gesture });
            }
            w.prevent_default();
            cx.stop_propagation();
        });

    // Fills: the pointer's wash, the playing song's colour and the selection.
    if hv > 0.001 {
        row = row.child(div().absolute().inset_0().rounded(twilight_ui::nova::rad(16.)).bg(k.ink.opacity((if k.dark { 0.06 } else { 0.045 }) * hv)));
    }
    if cur > 0.001 {
        row = row.child(div().absolute().inset_0().rounded(twilight_ui::nova::rad(16.)).bg(tn.wash.opacity(tn.wash.a * cur * 1.2)));
    }
    if sel > 0.001 {
        row = row
            .child(div().absolute().inset_0().rounded(twilight_ui::nova::rad(16.)).bg(accent.opacity(0.13 * sel)))
            .child(div().absolute().left_0().top(px(row_h() / 2. - 16. * sel)).w(px(3.)).h(px(32. * sel)).rounded_full().bg(accent));
    }

    // Selection box.
    let check_k = p.check_k;
    if check_k > 0.001 {
        let box_el = div()
            .size(px(18.))
            .rounded(twilight_ui::nova::rad(6.))
            .border(px(1.5))
            .border_color(mix(k.mute.opacity(0.6), accent, sel))
            .bg(accent.opacity(sel))
            .flex()
            .items_center()
            .justify_center()
            .child(tick_mark(tn.on_accent, 14., sel, 1.8));
        let cell = div().w(px(36. * check_k)).h_full().flex_shrink_0().overflow_hidden().flex().items_center();
        let control = if p.selecting {
            sub("check", Gesture::Toggle)
                .role(Role::CheckBox)
                .aria_toggled(selected.into())
                .ml(px(14.))
                .size(px(18.))
                .flex_shrink_0()
                .child(box_el)
                .into_any_element()
        } else {
            div().ml(px(14.)).child(box_el).into_any_element()
        };
        row = row.child(cell.child(posed(div().opacity(check_k).child(control), 0.6 + 0.4 * check_k, 0., 0.)));
    }

    // Number, play mark or meters.
    let index_w = if p.cols.narrow { 44. } else { 56. };
    let play_action = if current { LocalPagesAction::TogglePlayPauseHero(id.clone()) } else { action(Gesture::Play) };
    let play_label = if current && p.playing { l(p.locale, "暂停", "Pause") } else { l(p.locale, "播放", "Play") };
    let mark_pause = if current { p.pause_k } else { 0. };
    // The play target is a small disc in the middle of the cell, so a click on the row's edge
    // still selects it.
    let (pv_state, pv) = hover(format!("sl-echo-hv-play-{index}-{id}"), mo, w, cx);
    let play = control_raw(format!("sl-row-{display}-play"), play_action, bus)
        .tab_stop(false)
        .role(Role::Button)
        .aria_label(play_label)
        .on_hover(track_hover(&pv_state))
        .relative()
        .size(px(32.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size(px(32.))
                .rounded_full()
                .bg(mix(accent.opacity(0.14), accent, pv)),
        )
        .child(posed(play_pause_mark(mix(accent, tn.on_accent, pv), 12., mark_pause), 1., if mark_pause > 0.5 { 0. } else { 1. }, 0.));
    let index_cell = div()
        .relative()
        .w(px(index_w))
        .h_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .opacity((1. - hv).max(0.))
                .child(figure(13., FontWeight::MEDIUM).text_color(mix(k.mute, accent, cur)).child((display + 1).to_string())),
        )
        .child(posed(play.opacity(hv), 0.55 + 0.45 * hv, 0., 0.));
    row = row.child(index_cell);

    // Cover.
    let cover = match t.cover_url.as_deref().filter(|u| !u.trim().is_empty()) {
        Some(_) => CoverImg::new(t.cover_url.clone(), px(44.), px(10.)).cached_thumbnail().into_any_element(),
        None => {
            let set = tn.set();
            let pick = t.title.chars().map(|c| c as usize).sum::<usize>() % 3;
            div()
                .size(px(44.))
                .rounded(twilight_ui::nova::rad(10.))
                .bg(set[pick].0)
                .flex()
                .items_center()
                .justify_center()
                .child(hei(17., FontWeight::BOLD).line_height(px(20.)).text_color(set[pick].1).child(initial(&t.title)))
                .into_any_element()
        }
    };
    if p.cols.cover {
        row = row.child(div().w(px(44.)).h(px(44.)).flex_shrink_0().child(posed(cover, 1. + 0.06 * hv, 0., 0.)));
    }

    // Title, chip and artists.
    let title_color = mix(k.ink, accent, cur);
    let title = typed(sub("title", Gesture::Info), 14.5, if current { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
        .min_w_0()
        .truncate()
        .text_color(title_color)
        .hover(move |s| s.text_color(accent))
        .focus_visible(move |s| s.bg(wash))
        .child(t.title.clone());
    let chip = source_label.or_else(|| t.metadata_match_label.clone()).map(|label| {
        hei(11., FontWeight::SEMIBOLD)
            .line_height(px(14.))
            .flex_shrink_0()
            .max_w(px(150.))
            .truncate()
            .px(px(8.))
            .py(px(3.))
            .rounded_full()
            .bg(tn.wash)
            .text_color(accent)
            .child(label)
    });
    let artist_color = mix(k.mute, k.soft, hv);
    let artists = if t.local_artist_links.is_empty() {
        typed(sub("artist", Gesture::Artist), 12.5, FontWeight::MEDIUM)
            .min_w_0()
            .truncate()
            .text_color(artist_color)
            .hover(move |s| s.text_color(accent))
            .focus_visible(move |s| s.bg(wash))
            .child(t.artist.clone())
            .into_any_element()
    } else {
        let mut names = div().flex().items_center().min_w_0().overflow_hidden().text_color(artist_color);
        for (i, (key, name)) in t.local_artist_links.iter().enumerate() {
            if i != 0 {
                names = names.child(hei(12.5, FontWeight::MEDIUM).flex_shrink_0().px(px(4.)).child("/"));
            }
            let cid = if i == 0 { format!("sl-row-{display}-artist") } else { format!("sl-row-{display}-artist-{i}") };
            names = names.child(
                typed(control_raw(cid, LocalPagesAction::OpenArtist(key.clone()), bus), 12.5, FontWeight::MEDIUM)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .aria_label(name.clone())
                    .min_w_0()
                    .truncate()
                    .hover(move |s| s.text_color(accent))
                    .focus_visible(move |s| s.bg(wash))
                    .child(name.clone()),
            );
        }
        names.into_any_element()
    };
    let words = div()
        .flex()
        .flex_col()
        .justify_center()
        .min_w_0()
        .child(div().flex().items_center().gap(px(8.)).min_w_0().child(title).when_some(chip, |d, c| d.child(c)))
        .child(artists);
    row = row.child(
        div()
            .flex_grow(1.)
            .flex_basis(px(0.))
            .min_w_0()
            .pl(px(14.))
            .pr(px(16.))
            .child(posed(words, 1., 3. * hv, 0.)),
    );

    if p.cols.album {
        row = row.child(
            div().flex_grow(1.).flex_basis(px(0.)).min_w_0().pr(px(16.)).flex().child(
                typed(sub("album", Gesture::Album), 13., FontWeight::MEDIUM)
                    .min_w_0()
                    .truncate()
                    .text_color(mix(k.soft, k.ink, hv))
                    .hover(move |s| s.text_color(accent))
                    .focus_visible(move |s| s.bg(wash))
                    .child(t.album.clone()),
            ),
        );
    }

    if p.cols.quality {
        let format = badge_format(&t.format_badge).to_uppercase();
        let hires = t.bit_depth.is_some_and(|b| b >= 24) || t.sample_rate_hz.is_some_and(|r| r > 48_000);
        let detail = [t.sample_rate_hz.filter(|r| *r > 0).map(khz), t.bit_depth.filter(|b| *b > 0).map(|b| format!("{b} bit"))]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        let mut q = div().w(px(136.)).flex_shrink_0().flex().flex_col().justify_center().gap(px(3.));
        if !format.is_empty() {
            q = q.child(div().flex().child(if hires {
                mono(10.5).px(px(6.)).py(px(1.)).rounded(twilight_ui::nova::rad(5.)).bg(tn.wash).text_color(accent).child(format)
            } else {
                mono(10.5).text_color(k.soft).child(format)
            }));
        }
        if !detail.is_empty() {
            q = q.child(figure(11., FontWeight::MEDIUM).text_color(k.mute).child(detail));
        }
        row = row.child(q);
    }

    row = row.child(
        div()
            .w(px(76.))
            .pr(px(22.))
            .flex_shrink_0()
            .flex()
            .justify_end()
            .child(figure(13., FontWeight::MEDIUM).text_color(mix(k.soft, k.ink, hv.max(cur))).child(clock_text(t.duration_sec))),
    );

    // The playing song's progress, a thread along the bottom of its row.
    if cur > 0.001 {
        row = row.child(
            div()
                .absolute()
                .left(px(18.))
                .right(px(18.))
                .bottom(px(1.))
                .h(px(2.))
                .rounded_full()
                .bg(accent.opacity(0.16 * cur))
                .child(div().h_full().w(relative(p.progress)).rounded_full().bg(accent.opacity(cur))),
        );
    }
    if ring {
        row = row.child(div().absolute().inset_0().rounded(twilight_ui::nova::rad(16.)).border_2().border_color(accent.opacity(0.7)));
    }

    let wrapper = div().w_full().h(px(row_h() + 4.)).py(px(2.)).child(row);
    if p.on && display < REVEAL_ROWS {
        let x = (p.list_t - p.list_delay - display as f32 * 0.028) / 0.7;
        if x < 1. {
            mo.want.set(true);
            let k_in = expo(x.max(0.));
            return rise(wrapper, k_in, 16.);
        }
    }
    wrapper.into_any_element()
}

// ---------------------------------------------------------------------------------------------
// Marks drawn for this page
// ---------------------------------------------------------------------------------------------

/// Three faders; their knobs slide to new settings as `k` goes from 0 to 1.
pub(super) fn faders_mark(color: Hsla, side: f32, k: f32, width: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let k = cubic_io(k);
            let rows = [(0.2, 0.3, 0.7), (0.5, 0.68, 0.32), (0.8, 0.44, 0.78)];
            let (l, r) = (side * 0.1, side * 0.9);
            let knob = side * 0.125;
            for (y, from, to) in rows {
                let y = side * y;
                let x = side * (from + (to - from) * k);
                let gap = knob + width * 1.2;
                if x - gap > l + 0.5 {
                    stroke_line(w, o, &[(l, y), (x - gap, y)], false, width, color);
                }
                if x + gap < r - 0.5 {
                    stroke_line(w, o, &[(x + gap, y), (r, y)], false, width, color);
                }
                stroke_line(w, o, &circle_pts(x, y, knob, 28), true, width, color);
            }
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

/// A luggage tag with its hole, swinging a little as `k` goes from 0 to 1.
pub(super) fn tag_mark(color: Hsla, side: f32, k: f32, width: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let a = PI / 4. - 0.3 * cubic_io(k);
            let (sa, ca) = a.sin_cos();
            let c = side / 2.;
            let turn = |(x, y): (f32, f32)| {
                let (dx, dy) = ((x - 0.5) * side * 0.92, (y - 0.5) * side * 0.92);
                (c + dx * ca + dy * sa, c - dx * sa + dy * ca)
            };
            let body: Pts = [(0.08, 0.5), (0.34, 0.26), (0.9, 0.26), (0.9, 0.74), (0.34, 0.74)].into_iter().map(turn).collect();
            stroke_line(w, o, &body, true, width, color);
            let (hx, hy) = turn((0.33, 0.5));
            stroke_line(w, o, &circle_pts(hx, hy, side * 0.07, 16), true, width, color);
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

/// Two overlapping circles with their shared part filled; they draw together as `k` rises.
pub(super) fn venn_mark(color: Hsla, side: f32, k: f32, width: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let k = cubic_io(k);
            let r = side * 0.3;
            let d = side * (0.17 - 0.06 * k);
            let (c1, c2, cy) = (side / 2. - d, side / 2. + d, side / 2.);
            let half = (d / r).clamp(-1., 1.).acos();
            let mut lens = arc_pts(c1, cy, r, -half, half);
            lens.extend(arc_pts(c2, cy, r, PI - half, PI + half));
            fill_polys(w, o, &[lens], color.opacity(0.25 + 0.5 * k));
            stroke_line(w, o, &circle_pts(c1, cy, r, 40), true, width, color);
            stroke_line(w, o, &circle_pts(c2, cy, r, 40), true, width, color);
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

/// A soft halftone spot that prints outwards from its centre as `k` goes from 0 to 1.
fn spot_print(color: Hsla, side: f32, k: f32, dark: bool) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            // An ornament on the empty state; the look's density re-screens the same square.
            if !twilight_ui::nova::halftone() {
                return;
            }
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let screen = spot_screen();
            let n = ((side / twilight_ui::nova::pitch(side / 12.)).round() as usize).max(2);
            let p = side / n as f32;
            for j in 0..n {
                for i in 0..n {
                    let (u, v) = ((i as f32 + 0.5) / n as f32, (j as f32 + 0.5) / n as f32);
                    let away = ((u - 0.56).powi(2) + (v - 0.44).powi(2)).sqrt();
                    let area = screen.at(u, v, dark) * 0.86 * expo(k * 1.8 - away * 1.4);
                    let r = twilight_ui::nova::dot(p * 0.5 * area.max(0.).sqrt());
                    if r >= 0.45 {
                        dot(w, o, ((i as f32 + 0.5) * p, (j as f32 + 0.5) * p), r, color);
                    }
                }
            }
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_keep_one_unit_while_counting() {
        assert_eq!(time_parts(5184., 30., false).1, "小时");
        assert_eq!(time_parts(5184., 5184., false).0, "86.4");
        assert_eq!(time_parts(42., 10., false), ("10".to_string(), "分钟"));
        assert_eq!(time_parts(600_000., 600_000., true).0, "10,000");
    }

    #[test]
    fn clipped_rings_skip_rounded_corners() {
        let keep = |x: f32, y: f32| clear_of_corners(x, y, 1., 400., 300., STAGE_RADIUS) && (0. ..=400.).contains(&x) && (0. ..=300.).contains(&y);
        assert!(!keep(2., 2.));
        assert!(keep(200., 2.));
        assert!(keep(2., 150.));
    }

    #[test]
    fn the_wall_tiles_the_cover_and_keeps_clear_of_the_words() {
        for (cw, vh) in [(720., 600.), (980., 820.), (1240., 900.), (1360., 1400.)] {
            let g = wall_geometry(cw, vh);
            assert_eq!(g.n % 2, 1, "an odd dot count splits into two tiles and a gap");
            assert!((g.tile_side() * 2. + g.pitch() - g.cover.2).abs() < 0.01);
            assert!(g.cover.0 + g.cover.2 <= cw);
            assert!(g.from >= g.tx + g.tw);
            for i in 0..g.tiles() {
                let (x, y) = g.tile(i);
                assert!(x + g.tile_side() <= g.cover.0, "tiles stay left of the cover");
                assert!(x + g.tile_side() > g.from, "every tile shows some ink");
                assert!(y >= g.cover.1 && y + g.tile_side() <= g.cover.1 + g.cover.2 + 0.01);
            }
            if g.tiles() > 0 {
                assert!(g.full > g.from);
                assert_eq!(g.ink_fade(g.from), 0.);
                assert_eq!(g.ink_fade(g.full + 1.), 1.);
            }
        }
        assert_eq!(wall_geometry(720., 600.).tiles(), 0, "a tight stage shows the cover alone");
        assert!(wall_geometry(1240., 900.).tiles() >= 8);
    }

    #[test]
    fn the_wall_skips_the_stage_album_and_repeats() {
        let album = |id: &str, title: &str, cover: Option<&str>| AlbumSummaryItem {
            id: id.into(),
            title: title.into(),
            artist: "A".into(),
            release_date: None,
            track_count: 1,
            cover_url: cover.map(str::to_string),
            genre: None,
            rating: 0,
            compilation: false,
        };
        let track = |album: &str, cover: Option<&str>| LibraryTrackItem {
            album: album.into(),
            cover_url: cover.map(str::to_string),
            ..Default::default()
        };
        let m = LocalPagesViewModel {
            albums: vec![album("1", "Blue", Some("b.jpg")), album("2", "Red", None), album("3", "Gold", Some("g.jpg")), album("4", "Here", Some("h.jpg"))],
            recent_tracks: vec![track("Red", Some("r.jpg")), track("Here", Some("h.jpg")), track("Blue", Some("b.jpg"))],
            tracks: vec![track("Loose", Some("l.jpg")), track("Bare", None)],
            ..Default::default()
        };
        let picked = wall_plates(&m, "here", 8);
        let titles: Vec<_> = picked.iter().map(|p| p.title.as_str()).collect();
        assert_eq!(titles, ["Red", "Blue", "Gold", "Loose"]);
        assert_eq!(picked[0].album.as_deref(), Some("2"));
        assert_eq!(picked[3].album, None);
        assert_eq!(wall_plates(&m, "", 2).len(), 2);
    }
}
