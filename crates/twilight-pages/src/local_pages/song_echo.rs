//! Echo song list: the default preset's library table, in the language of the Echo home.
//!
//! The page opens on a stage of pale, cover-tinted paper: the library's name and figures on
//! the left, and on the right the current record sliding out of its sleeve over a low sun.
//! While music plays the record turns, and rings of sound roll away from it. Below sit a quiet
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
use std::f32::consts::{PI, TAU};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;
use twilight_theme::ThemeIconSlot;
use twilight_theme::presets::BuiltInThemePresetId;
use twilight_ui::{ActiveLocaleState, ActiveThemeState, CoverImg, ThemeIcon, UiLocale, l, resolve_image_source};

/// Entrance choreography length; entrance frames stop being requested after it.
const ENTER_END: f32 = 2.4;
/// Painted row height inside the table's 68px stride.
const ROW_H: f32 = 64.;
/// Rows that take part in a staggered reveal; later rows are already in place.
const REVEAL_ROWS: usize = 28;
/// The stage's corner radius, which ripples and the sun keep clear of.
const STAGE_RADIUS: f32 = 28.;

/// Page colours from the theme.
#[derive(Clone, Copy)]
struct Kit {
    dark: bool,
    page: Hsla,
    ink: Hsla,
    mute: Hsla,
    soft: Hsla,
    hair: Hsla,
    field: Hsla,
    /// Raised surfaces: menus and the focused search field.
    lift: Hsla,
    fallback: [f32; 3],
}

impl Kit {
    fn new(w: &Window, cx: &App) -> Self {
        let theme = ActiveThemeState::for_window(w, cx).unwrap_or_else(|| cx.global::<ActiveThemeState>());
        let dark = theme.palette.is_dark;
        let page = Hsla { a: 1., ..theme.tokens.color("surface.app") };
        let ink = Hsla { a: 1., ..theme.palette.fg };
        Self {
            dark,
            page,
            ink,
            mute: mix(ink, page, 0.42),
            soft: mix(ink, page, 0.2),
            hair: ink.opacity(if dark { 0.12 } else { 0.1 }),
            field: mix(page, ink, if dark { 0.06 } else { 0.04 }),
            lift: if dark { mix(page, ink, 0.08) } else { mix(page, hex(0xffffff), 0.8) },
            fallback: to_lab(Hsla { a: 1., ..theme.palette.primary }),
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

/// The record's turn and speed; it spins up when playback starts and coasts to a stop.
struct Spin {
    angle: f32,
    speed: f32,
    at: Instant,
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

/// Which table columns fit.
#[derive(Clone, Copy)]
struct Cols {
    album: bool,
    quality: bool,
    narrow: bool,
}

/// Everything a row needs, captured by the virtual list's render callback.
#[derive(Clone)]
struct Paint {
    k: Kit,
    tn: Tone,
    locale: UiLocale,
    on: bool,
    clock: f32,
    vh: f32,
    list_t: f32,
    list_delay: f32,
    cols: Cols,
    selecting: bool,
    check_k: f32,
    active: Option<String>,
    playing: bool,
    pause_k: f32,
    progress: f32,
}

fn typed<E: Styled>(e: E, size: f32, weight: FontWeight) -> E {
    e.font_family(HEI).font_weight(weight).text_size(px(size)).line_height(px((size * 1.45).round()))
}

/// A wash of the accent laid on the page, opaque so it can be blended with other fills.
fn solid_wash(k: &Kit, tn: &Tone) -> Hsla {
    mix(k.page, tn.accent, if k.dark { 0.18 } else { 0.11 })
}

/// The track the stage shows: the one playing, else the most recent one.
fn hero_track(m: &LocalPagesViewModel) -> Option<LibraryTrackItem> {
    let pools = [&m.recent_tracks, &m.added_tracks, &m.tracks];
    m.active_track_id
        .as_deref()
        .and_then(|id| pools.iter().find_map(|p| p.iter().find(|t| t.id == id)))
        .or_else(|| pools.iter().find_map(|p| p.first()))
        .cloned()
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
fn ring_clipped(w: &mut Window, o: (f32, f32), c: (f32, f32), r: f32, width: f32, color: Hsla, keep: &dyn Fn(f32, f32) -> bool) {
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
fn paint_disc(w: &mut Window, o: (f32, f32), c: (f32, f32), r: f32, angle: f32, body: Hsla, label: (Hsla, Hsla), hole: Hsla) {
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
        let enter = if on { started.elapsed().as_secs_f32() } else { 100. };
        let clock = self.home_visual_frame.unwrap_or_else(|| self.home_animation_started.elapsed().as_secs_f32());
        let mo = Mo { on, enter, clock, vh: w.viewport_size().height.as_f32(), want: Rc::new(Cell::new(false)) };
        if on && enter < ENTER_END {
            mo.want.set(true);
        }
        let hero = hero_track(&self.model);
        let tn = self.list_tone(hero.as_ref(), &k, &mo, w, cx);

        let width_state = w.use_keyed_state("library-content-width", cx, |_, _| None::<f32>);
        let host_w = (width_state.read(cx).unwrap_or(w.viewport_size().width.as_f32()) - 10.).max(0.);
        let side = (host_w * 0.042).clamp(24., 64.);
        let cw = (host_w.min(1440.) - side * 2.).max(280.);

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
        let list_t = if on { list_t } else { 100. };
        if list_t < list_delay + 0.8 + REVEAL_ROWS as f32 * 0.028 {
            mo.want.set(true);
        }

        let selecting = self.selection.selected_count() > 0;
        let check_k = glide("sl-echo-check", if selecting { 1. } else { 0. }, 0.4, &mo, w, cx);
        let cols = Cols { album: cw >= 720., quality: cw >= 980., narrow: cw < 600. };

        let scroll = self.table_scroll.0.borrow().base_handle.clone();
        if let Some(panel) = &self.people_search {
            panel.update(cx, |panel, _| panel.host_scroll = scroll.clone());
        }
        let stage_live = -scroll.offset().y.as_f32() < 76. + 320.;

        // The people card is a scoped library component. Built-in themes have
        // no Workshop document, so host it under its own `.song-echo` node
        // (instead of letting it open a bare one) to pick up the flat echo rules.
        let people = self.people_search.clone().map(|p| {
            let host = div().mt(px(12.)).w_full().child(p);
            if twilight_ui::native_style_scope::current(w, cx).is_some() {
                return host.into_any_element();
            }
            let theme = ActiveThemeState::for_window(w, cx).cloned().unwrap_or_default();
            twilight_ui::native_style_scope::scope(host, css::semantic("div", &["song-echo"]))
                .paint_self(false)
                .document(super::collection_grid::css::document(&theme))
                .into_any_element()
        });
        let stage = self.list_stage(&k, &tn, &mo, cw, hero.as_ref(), playing, pause_k, total, stage_live, locale, w, cx);
        let toolbar = self.list_toolbar(&k, &tn, &mo, cw, search_focus, locale, w, cx);
        let focus_controls = (self.model.curation.legacy_focus_ast.is_some() && self.model.curation.legacy_focus_editable).then(|| {
            self.render_legacy_focus_controls(k.lift.to_rgb(), k.hair.to_rgb(), k.field.to_rgb(), w, cx).into_any_element()
        });
        let rail = if selecting {
            self.list_selection(&k, &tn, &mo, locale, w, cx)
        } else {
            self.list_rail(&k, &tn, &mo, total, narrowed, focus_controls.is_none(), locale, w, cx)
        };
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
            let render_rows = move |range: std::ops::Range<usize>, visible: std::ops::Range<usize>, w: &mut Window, cx: &mut App| -> Vec<AnyElement> {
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
                                        .h(px(ROW_H + 4.))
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
                let mut live = false;
                let mut out = Vec::with_capacity(rows.len());
                for row in rows {
                    let Some((display, (index, t))) = row else {
                        out.push(div().w_full().h(px(ROW_H + 4.)).into_any_element());
                        continue;
                    };
                    let selected = ranges.iter().any(|&(s, e)| index >= s && index < e);
                    let current = paint.active.as_deref() == Some(t.id.as_str());
                    live |= current && paint.playing && visible.contains(&display);
                    let label = labels.as_ref().and_then(|m| m.get(&t.id)).cloned();
                    out.push(echo_row(&paint, &mo, &t, display, index, selected, current, label, &bus, w, cx));
                }
                if paint.on && (live || mo.want.get()) {
                    w.request_animation_frame();
                }
                out
            };
            css::PageRows::with_visible_range(total, render_rows, self.table_scroll.clone(), self.library_table_geometry.clone()).into_any_element()
        };

        let column = div()
            .w_full()
            .max_w(px(1440.))
            .mx_auto()
            .px(px(side))
            .pt(px(76.))
            .pb(px(136.))
            .flex()
            .flex_col()
            .font_family(HEI)
            .text_color(k.ink)
            .child(stage)
            .child(div().mt(px(28.)).child(toolbar))
            .when_some(focus_controls, |d, el| d.child(div().mt(px(18.)).child(el)))
            .child(div().mt(px(14.)).child(rail))
            .when_some(self.online_catalog.as_ref(), |d, s| d.child(div().mt(px(10.)).child(super::online_catalog::panel(s, k.dark, cx))))
            .when_some(people, |d, p| d.child(p))
            .when_some(heading, |d, h| d.child(div().mt(px(10.)).child(h)))
            .child(div().mt(px(6.)).w_full().flex().flex_col().child(body));

        let page = css::surface(
            div()
                .id("library-page-scroll")
                .track_scroll(&scroll)
                .overflow_y_scroll()
                .overflow_x_hidden()
                .size_full()
                .bg(k.page)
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

    /// The model's rows after search and letter filters, cached across animation frames.
    fn filtered_tracks(&self, query: &str, w: &mut Window, cx: &mut Context<Self>) -> Arc<Vec<(usize, Arc<LibraryTrackItem>)>> {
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
    fn list_position(&self, id: &str, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> f64 {
        let reported = self.model.playback.position_sec;
        let playing = self.model.playback.is_playing;
        let duration = self.model.playback.duration_sec;
        if !mo.on {
            return reported;
        }
        let state = w.use_keyed_state("sl-echo-clock", cx, |_, _| Clock { id: String::new(), pos: reported, at: Instant::now(), playing });
        state.update(cx, |c, _| {
            let predicted = c.pos + if c.playing { c.at.elapsed().as_secs_f64() } else { 0. };
            if c.id != id || c.playing != playing || (predicted - reported).abs() > 0.9 {
                c.id = id.to_string();
                c.pos = reported;
                c.at = Instant::now();
                c.playing = playing;
                return reported;
            }
            if duration > 0. { predicted.min(duration) } else { predicted }
        })
    }

    /// The record's turn: it spins up when the stage's track plays and coasts down on pause.
    fn list_spin(&self, target: f32, live: bool, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> (f32, f32) {
        let state = w.use_keyed_state("sl-echo-spin", cx, |_, _| Spin { angle: -0.6, speed: target, at: Instant::now() });
        let on = mo.on;
        let (angle, speed) = state.update(cx, |s, _| {
            let dt = s.at.elapsed().as_secs_f32().min(0.1);
            s.at = Instant::now();
            if !on {
                s.speed = target;
                return (s.angle, s.speed);
            }
            s.speed += (target - s.speed) * (dt * 2.4).min(1.);
            if (target - s.speed).abs() < 0.002 {
                s.speed = target;
            }
            s.angle = (s.angle + s.speed * 2.3 * dt).rem_euclid(TAU);
            (s.angle, s.speed)
        });
        if on && live && (speed > 0.001 || target > 0.) {
            mo.want.set(true);
        }
        (angle, speed)
    }

    // -----------------------------------------------------------------------------------------
    // Stage
    // -----------------------------------------------------------------------------------------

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
        total: usize,
        live: bool,
        locale: UiLocale,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let b = mo.beat(Some(mo.enter));
        let m = &self.model;
        let en = locale.is_en();
        let narrow = cw < 600.;
        let pad = if cw < 760. { 28. } else { 40. };
        let s = (cw * 0.15).clamp(148., 188.);
        let inner = s.max(184.);
        let stage_h = inner + pad * 2.;
        // Where the art begins decides how much room the words get.
        let sleeve_x = cw - pad - s * 1.46 - 6.;
        let sky_end = sleeve_x - s * 0.2 - 22.;
        let sky_room = (sky_end - (pad + 440.)).min(440.);
        let show_sky = !narrow && sky_room >= 140. && !m.tracks.is_empty();
        let text_w = if narrow {
            cw - pad * 2.
        } else if show_sky {
            420.
        } else {
            (sleeve_x - pad - 44.).max(200.)
        };
        let is_current = hero.is_some_and(|t| m.active_track_id.as_deref() == Some(t.id.as_str()));
        let hero_playing = is_current && playing;
        let set = tn.set();
        if live && hero_playing && mo.on {
            mo.want.set(true);
        }

        // Words: the title, the library in figures, what is playing and the two main actions.
        let lib_total = if m.total_library_tracks > 0 { m.total_library_tracks } else { total };
        let minutes = m.total_library_duration_sec.max(0.) / 60.;
        let mut figs: Vec<(f64, &'static str, bool)> = vec![(lib_total as f64, l(locale, "首歌曲", "songs"), false)];
        if !m.albums.is_empty() {
            figs.push((m.albums.len() as f64, l(locale, "张专辑", "albums"), false));
        }
        if !m.artists.is_empty() {
            figs.push((m.artists.len() as f64, l(locale, "位歌手", "artists"), false));
        }
        if minutes >= 1. {
            figs.push((minutes, "", true));
        }
        // Beside the art the figures keep to one line; the time stays, the rarer counts go first.
        if !narrow {
            let width = |(value, unit, is_time): &(f64, &'static str, bool)| {
                let (num, unit) = if *is_time { time_parts(*value, *value, en) } else { (grouped(value.round() as u64), *unit) };
                let unit_w: f32 = unit.chars().map(|c| if c.is_ascii() { 7.2 } else { 13. }).sum();
                9. + 8. + num.chars().count() as f32 * 12.8 + 8. + unit_w
            };
            while figs.len() > 1 && figs.iter().map(width).sum::<f32>() + 22. * (figs.len() - 1) as f32 > text_w {
                let drop = (1..figs.len()).rev().find(|&i| !figs[i].2).unwrap_or(figs.len() - 1);
                figs.remove(drop);
            }
        }
        let ts = if narrow { 34. } else { 44. };
        let head = rise(
            hei(ts, FontWeight::BOLD).line_height(px((ts * 1.15).round())).text_color(k.ink).child(l(locale, "全部歌曲", "All Songs")),
            b.out(0.08, 0.9),
            22.,
        );
        let mut fig_row = div().mt(px(14.)).flex().flex_wrap().items_center().gap_x(px(22.)).gap_y(px(8.));
        for (i, (value, unit, is_time)) in figs.iter().enumerate() {
            let ck = b.out(0.22 + i as f32 * 0.07, 1.5) as f64;
            let (num, unit) = if *is_time { time_parts(*value, value * ck, en) } else { (grouped((value * ck).round() as u64), *unit) };
            let cell = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(posed(glyph(i, set[i % 3].0, 9.), back(b.lin(0.24 + i as f32 * 0.07, 0.6)).max(0.01), 0., 0.))
                .child(figure(22., FontWeight::SEMIBOLD).text_color(k.ink).child(num))
                .child(hei(13., FontWeight::MEDIUM).text_color(k.mute).child(unit));
            fig_row = fig_row.child(rise(cell, b.out(0.16 + i as f32 * 0.07, 0.9), 14.));
        }
        let now_line = hero.map(|t| {
            let status = if is_current {
                if playing { l(locale, "正在播放", "Now playing") } else { l(locale, "已暂停", "Paused") }
            } else {
                l(locale, "最近播放", "Recently played")
            };
            let mark = if is_current {
                eq_bars(tn.accent, 12., hero_playing, mo).into_any_element()
            } else {
                glyph(0, tn.a, 8.).into_any_element()
            };
            rise(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .min_w_0()
                    .child(mark)
                    .child(hei(13., FontWeight::SEMIBOLD).flex_shrink_0().text_color(tn.accent).child(status))
                    .child(hei(13., FontWeight::MEDIUM).min_w_0().truncate().text_color(k.mute).child(format!("{} · {}", t.title, t.artist))),
                b.out(0.34, 0.9),
                12.,
            )
        });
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
        let words_top = div().flex().flex_col().child(head).child(fig_row);
        let words_bottom = div().flex().flex_col().min_w_0().when_some(now_line, |d, n| d.child(n)).child(pills);

        if narrow {
            let panel = div()
                .w_full()
                .rounded(px(STAGE_RADIUS))
                .bg(tn.paper)
                .p(px(pad))
                .flex()
                .flex_col()
                .gap(px(26.))
                .child(words_top)
                .child(words_bottom);
            return rise(panel, b.out(0., 0.8), 18.);
        }

        // The composition: a low sun, the record sliding out of its sleeve, and while it plays,
        // rings rolling away from it.
        let sleeve_y = (stage_h - s) / 2.;
        let (angle, speed) = self.list_spin(if hero_playing { 1. } else { 0. }, live, mo, w, cx);
        // The library as a skyline at the sun's feet: one bar per song, as tall as it is long,
        // the playing song in the cover's colour. While music plays the bars sway.
        let mut skyline: Vec<(f32, f32, bool)> = Vec::new();
        if show_sky {
            let pitch = 10.;
            let n = (sky_room / pitch).floor() as usize;
            let picked: Vec<_> = m.tracks.iter().take(n).collect();
            let longest = picked.iter().map(|t| t.duration_sec).fold(1., f64::max) as f32;
            let x0 = sky_end - picked.len() as f32 * pitch;
            let tall = stage_h * 0.4;
            for (i, t) in picked.iter().enumerate() {
                let rank = (picked.len() - 1 - i) as f32;
                let grow = b.out(0.3 + rank * 0.016, 0.8);
                let sway = 1. + 0.09 * speed * (mo.clock * 2.3 - i as f32 * 0.55).sin();
                let h = (14. + (t.duration_sec as f32 / longest).clamp(0., 1.) * (tall - 14.)) * grow * sway;
                let current = m.active_track_id.as_deref() == Some(t.id.as_str());
                skyline.push((x0 + i as f32 * pitch, h, current));
            }
        }
        let (sv_state, sv_hv) = hover("sl-echo-hv-sleeve", mo, w, cx);
        let slide = glide("sl-echo-slide", if hero_playing { 1. } else { 0. }, 0.9, mo, w, cx).max(sv_hv * 0.75);
        let disc_k = b.out(0.6, 1.2);
        let dr = s * 0.46;
        let dcx = sleeve_x + s / 2. + s * (0.1 + (0.2 + 0.2 * slide) * disc_k);
        let dcy = sleeve_y + s / 2.;
        let sun_k = b.out(0.2, 1.4);
        let sun_r = s * 0.82 * (1. + 0.015 * (mo.clock * 1.3).sin() * speed);
        let sun_cx = sleeve_x + s * 0.62;
        let sun_col = mix(tn.paper, tn.c, if k.dark { 0.42 } else { 0.72 });
        let ripples: Vec<(f32, f32)> = if speed > 0.01 && mo.on {
            (0..3)
                .map(|i| {
                    let ph = (mo.clock * 0.26 + i as f32 / 3.).fract();
                    (dr + 4. + ph * s * 0.8, (1. - ph).powf(1.6) * 0.5 * speed * disc_k)
                })
                .collect()
        } else {
            Vec::new()
        };
        let ring_col = tn.a;
        let body = mix(tn.b, hex(0x0d0d10), if k.dark { 0.45 } else { 0.55 });
        let label = (tn.a, mix(tn.a, tn.on_a, 0.32));
        let hole = tn.paper;
        let clip_left = sleeve_x - s * 0.2;
        let sky_col = mix(tn.paper, tn.a, if k.dark { 0.3 } else { 0.24 });
        let sky_lit = tn.accent;
        let art = canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                let o = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
                for &(x, h, lit) in &skyline {
                    if h < 0.5 {
                        continue;
                    }
                    let r = 2.5;
                    let top = stage_h - h;
                    let mut bar = vec![(x, stage_h + 1.)];
                    bar.extend(arc_pts(x + r, top + r, r, PI, TAU));
                    bar.push((x + r * 2., stage_h + 1.));
                    fill_polys(w, o, &[bar], if lit { sky_lit } else { sky_col });
                    if lit {
                        dot(w, o, (x + r, top - 8.), 2.6, sky_lit);
                    }
                }
                if sun_k > 0.001 {
                    let cy = stage_h + sun_r * 0.1 + (1. - sun_k) * sun_r * 1.05;
                    let d = cy - stage_h;
                    if d < sun_r {
                        let a = (d / sun_r).clamp(-1., 1.).asin();
                        fill_polys(w, o, &[arc_pts(sun_cx, cy, sun_r, PI + a, TAU - a)], sun_col);
                    }
                }
                let keep = |x: f32, y: f32| {
                    x >= clip_left && x <= cw && y >= 0. && y <= stage_h && clear_of_corners(x, y, 1., cw, stage_h, STAGE_RADIUS)
                };
                for (r, alpha) in &ripples {
                    ring_clipped(w, o, (dcx, dcy), *r, 1.6, ring_col.opacity(*alpha), &keep);
                }
                if disc_k > 0.001 {
                    paint_disc(w, o, (dcx, dcy), dr, angle, body.opacity(disc_k.min(1.)), label, hole);
                }
            },
        )
        .absolute()
        .left_0()
        .top_0()
        .w(px(cw))
        .h(px(stage_h));

        let sleeve_k = back(b.lin(0.14, 0.85));
        let sleeve_o = b.out(0.12, 0.5);
        let cover = match hero.and_then(|t| t.cover_url.as_deref()).filter(|u| !u.trim().is_empty()) {
            Some(url) => img(resolve_image_source(url)).size_full().rounded(px(12.)).object_fit(ObjectFit::Cover).into_any_element(),
            None => div()
                .size_full()
                .rounded(px(12.))
                .bg(tn.a)
                .flex()
                .items_center()
                .justify_center()
                .child(match hero {
                    Some(t) => hei(s * 0.36, FontWeight::BOLD).line_height(px(s * 0.4)).text_color(tn.on_a).child(initial(&t.title)).into_any_element(),
                    None => glyph(3, tn.on_a, s * 0.3).into_any_element(),
                })
                .into_any_element(),
        };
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
            .child(posed(play_pause_mark(tn.on_accent, 20., if is_current { pause_k } else { 0. }), 1., if is_current && pause_k > 0.5 { 0. } else { 2. }, 0.));
        let mut sleeve = div()
            .id("sl-echo-sleeve")
            .relative()
            .size(px(s))
            .rounded(px(12.))
            .bg(tn.b)
            .child(cover)
            .child(div().absolute().inset_0().rounded(px(12.)).bg(hex(0x000000).opacity(0.18 * sv_hv)))
            .child(posed(button.opacity(sv_hv), 0.7 + 0.3 * sv_hv, 0., 0.));
        if let Some(t) = hero {
            let act = self.actions.clone();
            let id = t.id.clone();
            let aria = if hero_playing { l(locale, "暂停", "Pause").to_string() } else { format!("{} {}", l(locale, "播放", "Play"), t.title) };
            sleeve = sleeve
                .role(Role::Button)
                .aria_label(aria)
                .cursor_pointer()
                .on_hover(track_hover(&sv_state))
                .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::TogglePlayPauseHero(id.clone())));
        }
        let sleeve = div()
            .absolute()
            .left(px(sleeve_x))
            .top(px(sleeve_y))
            .size(px(s))
            .child(posed(sleeve.opacity(sleeve_o), sleeve_k.max(0.01) * (1. + 0.025 * sv_hv), 0., 18. * (1. - sleeve_o) - 3. * sv_hv));

        let panel = div()
            .relative()
            .w_full()
            .h(px(stage_h))
            .rounded(px(STAGE_RADIUS))
            .bg(tn.paper)
            .overflow_hidden()
            .on_children_prepainted(record("sl-echo-stage"))
            .child(art)
            .child(sleeve)
            .child(
                div()
                    .absolute()
                    .left(px(pad))
                    .top(px(pad - 4.))
                    .bottom(px(pad))
                    .w(px(text_w))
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
            .child(posed(glyph(2, tn.a, 11.), 1. + 0.2 * lit, 0., 0.))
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
                .rounded(px(24.))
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
                .font_family(HEI)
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
            let set = tn.set();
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
                            .gap(px(8.))
                            .child(glyph(g, set[g % 3].0, 10.))
                            .child(hei(12., FontWeight::SEMIBOLD).text_color(k.mute).child(l(locale, head_zh, head_en))),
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
                        .rounded(px(12.))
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
            let set = tn.set();
            let wash = solid_wash(k, tn);
            for (i, (id, label, action)) in [
                ("sl-reread-tags", l(locale, "重新读取标签", "Reread Tags"), A::RefreshLibrary),
                ("sl-manage-tags", l(locale, "管理标签", "Manage Tags"), A::SetDetailSection(LibraryDetailSection::MusicTags)),
                ("sl-open-focus", l(locale, "组合查询", "Combined Query"), A::SetDetailSection(LibraryDetailSection::MusicFocus)),
            ]
            .into_iter()
            .enumerate()
            {
                let (state, hv) = hover(format!("sl-echo-hv-{id}"), mo, w, cx);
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
                        .child(posed(glyph(i, set[i % 3].0, 9.), 1. + 0.3 * hv, 0., 0.))
                        .child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).text_color(mix(k.soft, tn.accent, hv)).child(label)),
                );
            }
        }
        rise(div().w_full().min_h(px(44.)).flex().flex_wrap().items_center().justify_between().gap(px(10.)).child(left).child(right), b.out(0.38, 0.9), 10.)
    }

    /// The selected songs' actions on a bar in the cover's colour.
    fn list_selection(&self, k: &Kit, tn: &Tone, mo: &Mo, locale: UiLocale, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use LocalPagesAction as A;
        let _ = k;
        let at = *w.use_keyed_state("sl-echo-bulk-at", cx, |_, _| Instant::now()).read(cx);
        let sb = mo.beat(Some(at.elapsed().as_secs_f32()));
        let bk = sb.out(0., 0.5);
        let count = self.selection.selected_count();
        let shown = glide("sl-echo-bulk-count", count as f32, 0.4, mo, w, cx);
        let fg = tn.on_accent;
        let danger = hex(0xe5484d);
        let mut bar = div()
            .on_children_prepainted(|b, _, cx| twilight_ui::audit::record("sl-bulk-toolbar".into(), b, cx))
            .id("sl-bulk-toolbar")
            .w_full()
            .min_h(px(56.))
            .pl(px(24.))
            .pr(px(10.))
            .py(px(8.))
            .rounded(px(28.))
            .bg(tn.accent)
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

    fn list_heading(&self, k: &Kit, tn: &Tone, cols: Cols, check_k: f32, total: usize, locale: UiLocale) -> AnyElement {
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
                .rounded(px(6.))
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
            .child(div().w(px(58.)).flex_shrink_0().child(label(l(locale, "标题", "Title"))))
            .child(div().flex_grow(1.).flex_basis(px(0.)).min_w_0().flex_shrink(1.))
            .when(cols.album, |d| d.child(div().flex_grow(1.).flex_basis(px(0.)).min_w_0().child(label(l(locale, "专辑", "Album")))))
            .when(cols.quality, |d| d.child(div().w(px(136.)).flex_shrink_0().child(label(l(locale, "音质", "Quality")))))
            .child(div().w(px(76.)).pr(px(22.)).flex_shrink_0().flex().justify_end().child(label(l(locale, "时长", "Time"))))
            .into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Empty state
    // -----------------------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn list_empty(&self, k: &Kit, tn: &Tone, mo: &Mo, narrowed: bool, locale: UiLocale, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let b = mo.beat(Some(mo.enter));
        let set = tn.set();
        let (title, body) = if narrowed {
            (l(locale, "没有匹配的歌曲", "No matching tracks"), l(locale, "请更改搜索内容或清除筛选条件。", "Change your search or clear the filters."))
        } else {
            (
                l(locale, "这里还没有歌曲", "No tracks yet"),
                l(locale, "导入一个本地音乐文件夹，歌曲会按顺序排列在这里。", "Import a local music folder and its songs will line up here."),
            )
        };
        let mut marks = div().h(px(56.)).flex().items_end().gap(px(10.));
        for (i, (kind, side)) in [(0usize, 30.), (1, 40.), (3, 28.)].into_iter().enumerate() {
            let pk = back(b.lin(0.3 + i as f32 * 0.09, 0.7));
            marks = marks.child(posed(glyph(kind, set[i].0, side), pk.max(0.01), 0., 0.));
        }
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
            .rounded(px(STAGE_RADIUS))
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

fn tn_accent_line(c: Hsla) -> Hsla {
    Hsla { a: 1., ..c }
}

// ---------------------------------------------------------------------------------------------
// Rows
// ---------------------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn echo_row(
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
        .h(px(ROW_H))
        .flex()
        .items_center()
        .rounded(px(16.))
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
        row = row.child(div().absolute().inset_0().rounded(px(16.)).bg(k.ink.opacity((if k.dark { 0.06 } else { 0.045 }) * hv)));
    }
    if cur > 0.001 {
        row = row.child(div().absolute().inset_0().rounded(px(16.)).bg(tn.wash.opacity(tn.wash.a * cur * 1.2)));
    }
    if sel > 0.001 {
        row = row
            .child(div().absolute().inset_0().rounded(px(16.)).bg(accent.opacity(0.13 * sel)))
            .child(div().absolute().left_0().top(px(ROW_H / 2. - 16. * sel)).w(px(3.)).h(px(32. * sel)).rounded_full().bg(accent));
    }

    // Selection box.
    let check_k = p.check_k;
    if check_k > 0.001 {
        let box_el = div()
            .size(px(18.))
            .rounded(px(6.))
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
                .opacity((1. - hv.max(cur)).max(0.))
                .child(figure(13., FontWeight::MEDIUM).text_color(k.mute).child((display + 1).to_string())),
        )
        .when(cur > 0.001, |d| {
            d.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(cur * (1. - hv))
                    .child(eq_bars(accent, 14., p.playing, mo)),
            )
        })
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
                .rounded(px(10.))
                .bg(set[pick].0)
                .flex()
                .items_center()
                .justify_center()
                .child(hei(17., FontWeight::BOLD).line_height(px(20.)).text_color(set[pick].1).child(initial(&t.title)))
                .into_any_element()
        }
    };
    row = row.child(div().w(px(44.)).h(px(44.)).flex_shrink_0().child(posed(cover, 1. + 0.06 * hv, 0., 0.)));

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
        let format = t.format_badge.split('·').next().unwrap_or("").trim().to_uppercase();
        let hires = t.bit_depth.is_some_and(|b| b >= 24) || t.sample_rate_hz.is_some_and(|r| r > 48_000);
        let detail = [t.sample_rate_hz.filter(|r| *r > 0).map(khz), t.bit_depth.filter(|b| *b > 0).map(|b| format!("{b} bit"))]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        let mut q = div().w(px(136.)).flex_shrink_0().flex().flex_col().justify_center().gap(px(3.));
        if !format.is_empty() {
            q = q.child(div().flex().child(if hires {
                mono(10.5).px(px(6.)).py(px(1.)).rounded(px(5.)).bg(tn.wash).text_color(accent).child(format)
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
        row = row.child(div().absolute().inset_0().rounded(px(16.)).border_2().border_color(accent.opacity(0.7)));
    }

    let wrapper = div().w_full().h(px(ROW_H + 4.)).py(px(2.)).child(row);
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
}
