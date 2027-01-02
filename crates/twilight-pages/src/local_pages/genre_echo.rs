//! Echo genres: the genre shelf in the language of the Echo home and song list.
//!
//! The page opens without a stage: the shelf's name in large type, a sentence of its figures
//! and the two ways to tend it. Under them the whole library runs as one ribbon of colour, each
//! genre as long as its share of the songs and in its own plate's colour, the smallest ones as
//! dots. The ribbon pours in from the left when the page opens; pointing at a genre lifts and
//! names it and lends the page its colours, the genre playing breathes with the music, and a
//! search dims the genres it leaves out.
//!
//! Below sit the search field and the sort, drawn as a switch with a sliding marker, then the
//! genres as colour plates in justified rows, wider for the genres that hold more. Each plate is
//! printed with its cover in halftone; under the pointer the print develops into the cover and
//! the plate lifts off a second colour.
//!
//! The classic page's ids and audit records are kept: the cards and their order, the custom-genre
//! controls, the search field, the header actions and the viewport.

use super::catalog_table::control_raw;
use super::echo_kit::*;
use super::genres::{Tile, genre_sort_label};
use super::song_echo::{Kit, STAGE_RADIUS, solid_wash};
use super::{CurationAction, GenreSort, LocalPagesAction, LocalPagesView, folder_echo};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Context, Div, Entity, FocusHandle, FontWeight, Hsla, ObjectFit, Role, SharedString, Stateful, Window,
    canvas, div, fill, img, linear_color_stop, linear_gradient, point, px, size,
};
use std::collections::HashMap;
use std::f32::consts::PI;
use std::rc::Rc;
use std::time::Instant;
use twilight_core::twilight_db::search::normalize_search_text;
use twilight_theme::ThemeIconSlot;
use twilight_ui::{ActiveLocaleState, ActiveThemeState, BohrInput, UiLocale, l, resolve_image_source};

/// Plates that bloom in when the shelf appears; later plates are already in place.
const BLOOM_ITEMS: usize = 40;
/// Height of a ribbon segment at rest; also the shortest segment, so small genres are dots.
const RIBBON_H: f32 = 14.;
/// Height of a segment under the pointer.
const RIBBON_PEAK: f32 = 32.;
const RIBBON_GAP: f32 = 4.;
/// Room above the ribbon for the name of the genre under the pointer.
const RIBBON_TIP: f32 = 40.;
/// Room kept at the ribbon's end to count the genres that did not fit.
const RIBBON_MORE: f32 = 56.;
/// The genres offered for one-click adding, as on the classic page.
const QUICK: [&str; 9] = ["Pop/Rock", "Electronic", "Jazz", "Classical", "R&B", "Hip-Hop/Rap", "Soundtrack", "Folk", "Ambient"];
/// The catch-all bucket, ranked after the named genres as on the classic page.
pub(super) const UNKNOWN: &str = "未知流派";

pub(super) fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// The stable ink a genre's name is given, used until (or instead of) its cover's colours.
pub(super) fn name_hue(name: &str) -> [f32; 3] {
    to_lab(folder_echo::jacket_inks(name, false).0)
}

/// The colour a genre marks itself with on the page: its cap, its dot.
pub(super) fn hue_mark(hue: [f32; 3], dark: bool) -> Hsla {
    field_at(hue, if dark { 0.78 } else { 0.62 } + if sunny(hue) { 0.1 } else { 0. }, 0.15)
}

/// A genre's colours and halftone: its cover's once loaded, else its name's. `None` while the
/// cover is still loading.
#[allow(clippy::type_complexity)]
pub(super) fn hues_of(name: &str, url: Option<&str>, w: &mut Window, cx: &mut App) -> Option<(String, [[f32; 3]; 3], Option<Rc<Screen>>)> {
    let own = name_hue(name);
    match url {
        Some(url) => cover_info(url, w, cx).ok().map(|info| (url.to_string(), hue_set(&info.hues, own), info.screen.clone())),
        None => Some((format!("name:{name}"), hue_set(&[], own), None)),
    }
}

/// A hue set easing towards its target. A target known on the first frame is taken as is; one
/// that arrives later, such as a cover that finished loading, crossfades in.
struct Hues {
    key: Option<String>,
    from: [[f32; 3]; 3],
    to: [[f32; 3]; 3],
    at: Instant,
    fresh: bool,
}

pub(super) fn faded_hues(id: String, target: Option<(String, [[f32; 3]; 3])>, plain: [[f32; 3]; 3], mo: &Mo, w: &mut Window, cx: &mut App) -> [[f32; 3]; 3] {
    let on = mo.on;
    let state = w.use_keyed_state(SharedString::from(id), cx, |_, _| Hues { key: None, from: plain, to: plain, at: Instant::now(), fresh: true });
    let (v, moving) = state.update(cx, |s, _| {
        let sample = |s: &Hues| blend_hues(s.from, s.to, cubic_io(s.at.elapsed().as_secs_f32() / TONE_SECS));
        if let Some((key, base)) = &target
            && s.key.as_deref() != Some(key.as_str())
        {
            s.from = if on && !s.fresh { sample(s) } else { *base };
            s.to = *base;
            s.key = Some(key.clone());
            s.at = Instant::now();
        }
        s.fresh = false;
        if !on {
            return (s.to, false);
        }
        (sample(s), s.at.elapsed().as_secs_f32() < TONE_SECS && s.from != s.to)
    });
    if moving {
        mo.want.set(true);
    }
    v
}

fn songs_words(n: usize, en: bool) -> String {
    if en {
        format!("{n} {}", if n == 1 { "track" } else { "tracks" })
    } else {
        format!("{n} 首")
    }
}

fn sort_short(sort: GenreSort, locale: UiLocale) -> &'static str {
    match sort {
        GenreSort::Count => l(locale, "歌曲最多", "Most Songs"),
        GenreSort::NameAsc => "A–Z",
        GenreSort::NameDesc => "Z–A",
        GenreSort::AddedNewest => l(locale, "最近添加", "Recent"),
    }
}

/// The largest genres first; the catch-all bucket after the named ones.
pub(super) fn rank(all: &[Tile]) -> Vec<&Tile> {
    let mut ranked: Vec<&Tile> = all.iter().filter(|t| t.count > 0).collect();
    ranked.sort_by(|a, b| (a.name == UNKNOWN).cmp(&(b.name == UNKNOWN)).then_with(|| b.count.cmp(&a.count)));
    ranked
}

// ---------------------------------------------------------------------------------------------
// The ribbon
// ---------------------------------------------------------------------------------------------

/// Lengths of the ribbon's segments: each genre's share of `width`, never shorter than `min`, so
/// the small genres become dots. When even dots would crowd the ribbon, the genres past what fits
/// are left off and `more` is kept free at its end to count them.
pub(super) fn ribbon_widths(counts: &[usize], width: f32, gap: f32, min: f32, more: f32) -> Vec<f32> {
    let cap = ((width * 0.5 + gap) / (min + gap)).floor().max(1.) as usize;
    let n = counts.len().min(cap);
    if n == 0 {
        return Vec::new();
    }
    let reserve = if n < counts.len() { more } else { 0. };
    let room = (width - reserve - gap * (n - 1) as f32).max(min * n as f32);
    let mut fixed = vec![false; n];
    loop {
        let free: f32 = (0..n).filter(|&i| !fixed[i]).map(|i| counts[i] as f32).sum();
        let held = fixed.iter().filter(|f| **f).count() as f32;
        let scale = if free > 0. { (room - min * held) / free } else { 0. };
        let mut changed = false;
        for i in 0..n {
            if !fixed[i] && counts[i] as f32 * scale < min {
                fixed[i] = true;
                changed = true;
            }
        }
        if !changed {
            return (0..n).map(|i| if fixed[i] { min } else { counts[i] as f32 * scale }).collect();
        }
    }
}
// ---------------------------------------------------------------------------------------------
// Plate layout: justified rows
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct Slot {
    index: usize,
    row: usize,
    col: usize,
    w: f32,
}

/// Plate width, row height and gap for the shelf's width.
fn plate_metrics(cw: f32) -> (f32, f32, f32) {
    // The look's cover scale widens the natural plate, so bigger plates make fewer per row.
    let tile = |unit: f32| twilight_ui::nova::tile(unit).min(cw);
    if cw < 560. {
        (tile(cw * 0.62), 132., 14.)
    } else if cw < 900. {
        (tile((cw / 3.6).clamp(220., 330.)), 150., 18.)
    } else {
        (tile((cw / 3.6).clamp(220., 330.)), 164., 18.)
    }
}

/// A plate's natural width as a share of the unit: wider for the genres that hold more.
fn weight(count: usize, top: f32) -> f32 {
    if count == 0 { 0.64 } else { 0.64 + 0.36 * (count as f32 / top.max(1.)).sqrt() }
}

/// Packs plates into rows that span the shelf exactly. A row takes the plate that would overflow
/// it when squeezing it in changes the widths less than stretching the row without it; the last
/// row keeps close to its natural widths.
fn justify(weights: &[f32], cw: f32, unit: f32, gap: f32) -> Vec<Vec<Slot>> {
    let mut rows: Vec<Vec<(usize, f32)>> = Vec::new();
    let mut cur: Vec<(usize, f32)> = Vec::new();
    let mut sum = 0.;
    for (i, &wt) in weights.iter().enumerate() {
        let nat = wt * unit;
        if !cur.is_empty() {
            let gaps_with = gap * cur.len() as f32;
            if sum + nat + gaps_with > cw {
                let squeeze = (sum + nat) / (cw - gaps_with).max(1.);
                let stretch = (cw - gap * (cur.len() - 1) as f32) / sum;
                if squeeze < stretch {
                    cur.push((i, nat));
                    rows.push(std::mem::take(&mut cur));
                    sum = 0.;
                    continue;
                }
                rows.push(std::mem::take(&mut cur));
                sum = 0.;
            }
        }
        cur.push((i, nat));
        sum += nat;
    }
    let full = rows.len();
    if !cur.is_empty() {
        rows.push(cur);
    }
    rows.into_iter()
        .enumerate()
        .map(|(r, row)| {
            let total: f32 = row.iter().map(|x| x.1).sum();
            let room = cw - gap * (row.len() - 1) as f32;
            let scale = if r < full { room / total } else { (room / total).min(1.25) };
            row.iter().enumerate().map(|(c, &(index, nat))| Slot { index, row: r, col: c, w: nat * scale }).collect()
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------------------------

struct Run {
    key: String,
    at: Instant,
    delay: f32,
}

/// Everything the head, tools and plates share for one frame.
struct Board {
    k: Kit,
    tn: Tone,
    mo: Mo,
    locale: UiLocale,
    preview: Entity<Option<String>>,
    seen: Entity<HashMap<String, Instant>>,
    run: (f32, f32),
    /// The genre of the song in the player, playing or paused.
    playing: Option<String>,
    is_playing: bool,
    /// The largest genre's song count.
    top: f32,
}

impl LocalPagesView {
    /// The genre of the song in the player, found through its album.
    fn playing_genre(&self, all: &[Tile]) -> Option<String> {
        let m = &self.model;
        let id = m.active_track_id.as_deref()?;
        let track = [&m.recent_tracks, &m.added_tracks, &m.tracks].iter().find_map(|p| p.iter().find(|t| t.id == id))?;
        let album = m.albums.iter().find(|a| a.title.trim() == track.album.trim())?;
        let genre = album.genre.as_deref()?.trim();
        std::iter::once(genre)
            .chain(genre.split([',', ';', '、', '，', '；']).map(str::trim))
            .find_map(|part| all.iter().find(|t| t.name.eq_ignore_ascii_case(part)).map(|t| t.name.clone()))
    }

    pub(super) fn render_genre_echo(&self, search_focus: FocusHandle, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let k = Kit::new(w, cx);
        let mo = Mo::entrance("gn-echo-entrance", self.catalog_motion_ms > 120 && self.home_visual_frame.is_none(), w, cx);
        let all = self.genre_tiles_matching("");
        let query = normalize_search_text(&self.model.search_query);
        let shown: Vec<&Tile> = all.iter().filter(|t| normalize_search_text(&t.name).contains(&query)).collect();
        if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
            let order = serde_json::to_string(&shown.iter().map(|t| &t.name).collect::<Vec<_>>()).expect("genre labels are serializable");
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("genre-card-order".into(), order);
        }
        let ranked = rank(&all);

        // A new search or sort blooms the plates again and lets go of the genre last pointed at.
        let key = format!("{query}|{}", self.model.genre_sort.key());
        let run_state = {
            let key = key.clone();
            w.use_keyed_state("gn-echo-run", cx, move |_, _| Run { key, at: Instant::now(), delay: 0.4 })
        };
        let (run_t, run_delay, reset) = run_state.update(cx, |r, _| {
            let reset = r.key != key;
            if reset {
                r.key = key.clone();
                r.at = Instant::now();
                r.delay = 0.;
            }
            (r.at.elapsed().as_secs_f32(), r.delay, reset)
        });
        let preview = w.use_keyed_state("gn-echo-preview", cx, |_, _| None::<String>);
        if reset {
            preview.update(cx, |p, _| *p = None);
        }
        let run_t = if mo.on { run_t } else { 100. };
        if run_t < run_delay + 2.4 {
            mo.want.set(true);
        }

        // The page takes on the colours of the genre last pointed at, else the first match of a
        // search, the genre playing and the largest one.
        let playing = self.playing_genre(&all);
        let is_playing = self.model.playback.is_playing && playing.is_some();
        let featured: Option<&Tile> = preview
            .read(cx)
            .as_ref()
            .and_then(|n| all.iter().find(|t| &t.name == n))
            .or_else(|| (!query.is_empty()).then(|| shown.first().copied()).flatten())
            .or_else(|| playing.as_ref().and_then(|n| all.iter().find(|t| &t.name == n)))
            .or_else(|| ranked.first().copied())
            .or_else(|| all.first());
        let plain = hue_set(&[], k.fallback);
        let target = featured
            .and_then(|t| hues_of(&t.name, t.cover.as_deref().filter(|u| !u.trim().is_empty()), w, cx))
            .map(|(key, hues, _)| (key, hues));
        let hues = faded_hues("gn-echo-tone".into(), target, plain, &mo, w, cx);
        let tn = tone(hues, k.page, k.dark);

        let seen = w.use_keyed_state("gn-echo-seen", cx, |_, _| HashMap::<String, Instant>::new());
        let top = ranked.iter().map(|t| t.count).max().unwrap_or(1).max(1) as f32;
        let board = Board { k, tn, mo, locale, preview, seen, run: (run_t, run_delay), playing, is_playing, top };

        // The shelf's width, measured last frame.
        let width_state = w.use_keyed_state("gn-echo-width", cx, |_, _| 0f32);
        let measured = *width_state.read(cx);
        let vw = w.viewport_size().width.as_f32();
        let pad = twilight_ui::nova::margin((vw * 0.042).clamp(20., 64.));
        let cw = if measured > 1. && measured <= vw { measured } else { (vw.min(twilight_ui::nova::column(1440.)) - pad * 2.).max(1.) };

        let scroll = self.genre_scroll.clone();
        // The ribbon is in view: it may breathe with the music.
        let live = -scroll.offset().y.as_f32() < twilight_ui::nova::space(76.) + 260.;
        if board.is_playing && shown.iter().any(|t| board.playing.as_deref() == Some(t.name.as_str())) {
            board.mo.want.set(true);
        }

        let head = board.head(self, &all, &ranked, &query, cw, live, w, cx);
        let tools = board.tools(self, search_focus, shown.len(), !query.is_empty(), cw, w, cx);

        // The add form and the workspace rise in when they open.
        let opened = |id: &'static str, open: bool, w: &mut Window, cx: &mut Context<Self>| {
            let state = w.use_keyed_state(id, cx, |_, _| None::<Instant>);
            state.update(cx, |at, _| {
                if open {
                    at.get_or_insert_with(Instant::now).elapsed().as_secs_f32()
                } else {
                    *at = None;
                    0.
                }
            })
        };
        let add_t = opened("gn-echo-add-at", self.genre_custom_open, w, cx);
        let ws_open = self.model.curation.genre_workspace_open || self.model.curation.genre_error.is_some();
        let ws_t = opened("gn-echo-ws-at", ws_open, w, cx);
        let add_band = self.genre_custom_open.then(|| board.add_band(self, &all, if board.mo.on { add_t } else { 100. }, cw, w, cx));
        let workspace = ws_open.then(|| {
            let panel = self.genre_workspace_panel(k.dark, k.hair.to_rgb(), k.field.to_rgb(), k.mute.to_rgb(), locale);
            let host = div().w_full().child(panel);
            let host = if twilight_ui::native_style_scope::current(w, cx).is_some() {
                host.into_any_element()
            } else {
                let theme = ActiveThemeState::for_window(w, cx).cloned().unwrap_or_default();
                twilight_ui::native_style_scope::scope(host, super::library_css::semantic("div", &["song-echo"]))
                    .paint_self(false)
                    .document(super::collection_grid::css::document(&theme))
                    .into_any_element()
            };
            let t = if board.mo.on { ws_t } else { 100. };
            if t < 0.7 {
                board.mo.want.set(true);
            }
            rise(div().w_full().child(host), expo((t / 0.55).min(1.)), 12.)
        });
        let body = if shown.is_empty() { board.empty(self, !query.is_empty(), w, cx) } else { board.plates(self, &shown, cw, w, cx) };

        let ws = width_state.clone();
        let inner = div()
            .max_w(px(twilight_ui::nova::column(1440.)))
            .mx_auto()
            .w_full()
            .px(px(pad))
            .pt(px(twilight_ui::nova::space(76.)))
            .pb(px(136.))
            .font_family(twilight_ui::nova::hei())
            .text_color(k.ink)
            .flex()
            .flex_col()
            .child(
                canvas(
                    move |b, w, cx| {
                        let width = b.size.width.as_f32();
                        if (*ws.read(cx) - width).abs() > 0.5 {
                            ws.update(cx, |v, _| *v = width);
                            w.request_layout_retry();
                        }
                    },
                    |_, _, _, _| {},
                )
                .w_full()
                .h(px(0.)),
            )
            .child(head)
            .child(div().mt(px(twilight_ui::nova::space(30.))).child(tools))
            .when_some(add_band, |d, band| d.child(div().mt(px(twilight_ui::nova::space(14.))).child(band)))
            .when_some(workspace, |d, ws| d.child(div().mt(px(twilight_ui::nova::space(14.))).child(ws)))
            .child(div().mt(px(twilight_ui::nova::space(30.))).child(body));
        let near = scroll.bounds().contains(&w.mouse_position()) && w.mouse_position().x > scroll.bounds().right() - px(18.);
        board.mo.schedule(w);
        div()
            .relative()
            .size_full()
            .bg(twilight_ui::nova::page_paper(k.page, w, cx))
            .on_children_prepainted(|b, w, cx| {
                if let Some(first) = b.first() {
                    twilight_ui::audit::record(format!("window:{:?}:genre-viewport", w.window_handle().window_id()), vec![*first], cx);
                }
            })
            .child(div().id("lp-genres-scroll").size_full().overflow_y_scroll().overflow_x_hidden().track_scroll(&scroll).child(inner))
            .child(twilight_ui::OverlayScrollbar::from_scroll_handle("genre-page-scrollbar", &scroll).near(near))
            .into_any_element()
    }
}

impl Board {
    // -----------------------------------------------------------------------------------------
    // Head: the title, the shelf in a sentence and the ribbon
    // -----------------------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn head(&self, view: &LocalPagesView, all: &[Tile], ranked: &[&Tile], query: &str, cw: f32, live: bool, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn, locale) = (self.k, self.tn, self.locale);
        let en = locale.is_en();
        let mo = &self.mo;
        let b = mo.beat(Some(mo.enter));
        let m = &view.model;
        let narrow = cw < 640.;

        // The shelf in one sentence, its numbers counting up.
        let total_tracks = if m.total_library_tracks > 0 { m.total_library_tracks } else { m.tracks.len() };
        let tagged: usize = ranked.iter().map(|t| t.count).sum();
        let ck = b.out(0.2, 1.5);
        let genres_n = (glide("gn-echo-fig-genres", all.len() as f32, 0.9, mo, w, cx) * ck).round().max(0.) as u64;
        let songs_n = (glide("gn-echo-fig-songs", total_tracks as f32, 0.9, mo, w, cx) * ck).round().max(0.) as u64;
        let share = (ranked.len() > 3 && tagged > 0).then(|| ranked.iter().take(3).map(|t| t.count).sum::<usize>() as f32 / tagged as f32 * 100.);
        let share_n = share.map(|s| (glide("gn-echo-fig-share", s.round(), 0.9, mo, w, cx) * ck).round().max(0.) as u64);
        let num = |s: String| figure(19., FontWeight::SEMIBOLD).line_height(px(26.)).whitespace_nowrap().text_color(k.ink).child(s);
        let word = |s: &str| hei(15., FontWeight::MEDIUM).line_height(px(26.)).whitespace_nowrap().text_color(k.mute).child(s.to_string());
        let mut facts = div().flex().flex_wrap().items_end().gap_x(px(6.)).gap_y(px(2.));
        if en {
            facts = facts.child(num(grouped(genres_n))).child(word("genres"));
            if total_tracks > 0 {
                facts = facts.child(word("·")).child(num(grouped(songs_n))).child(word("tracks"));
            }
            if let Some(s) = share_n {
                facts = facts.child(word("·")).child(word("top three hold")).child(num(format!("{s}%")));
            }
        } else {
            facts = facts.child(word("共")).child(num(grouped(genres_n))).child(word("种流派"));
            if total_tracks > 0 {
                facts = facts.child(word("·")).child(word("收录")).child(num(grouped(songs_n))).child(word("首歌曲"));
            }
            if let Some(s) = share_n {
                facts = facts.child(word("·")).child(word("前三种占")).child(num(format!("{s}%")));
            }
        }
        if let Some(name) = &self.playing {
            let state = if self.is_playing { l(locale, "正在播放", "Playing") } else { l(locale, "已暂停", "Paused") };
            facts = facts
                .child(word("·"))
                .child(hei(15., FontWeight::SEMIBOLD).line_height(px(26.)).whitespace_nowrap().text_color(tn.accent).child(format!("{state} {name}")));
        }

        let ts = twilight_ui::nova::title(if narrow { 40. } else { 52. });
        let title = hei(ts, FontWeight::BOLD).line_height(px((ts * 1.15).round())).text_color(k.ink).child(l(locale, "流派", "Genres"));
        let words = div().flex().flex_col().gap(px(8.)).min_w_0().child(rise(title, b.out(0.04, 0.9), 22.)).child(rise(facts, b.out(0.16, 0.9), 14.));
        let pills = rise(div().flex().flex_wrap().gap(px(10.)).child(self.new_pill(view, w, cx)).child(self.workspace_pill(view, w, cx)), b.out(0.3, 0.9), 12.);
        let top = div().w_full().flex().flex_wrap().items_end().justify_between().gap_x(px(24.)).gap_y(px(20.)).child(words).child(pills);
        div()
            .w_full()
            .flex()
            .flex_col()
            .on_children_prepainted(record("gn-echo-head"))
            .child(top)
            .child(div().mt(px(6.)).child(self.ribbon(view, ranked, query, cw, live, w, cx)))
            .into_any_element()
    }

    /// The library as one ribbon of colour: each genre as long as its share of the songs and in
    /// its plate's colour, the small ones as dots. Pointing at a genre lifts and names it and
    /// lends the page its colour; the genre playing breathes with the music; a search dims the
    /// genres it leaves out.
    #[allow(clippy::too_many_arguments)]
    fn ribbon(&self, view: &LocalPagesView, ranked: &[&Tile], query: &str, cw: f32, live: bool, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, locale) = (self.k, self.locale);
        let en = locale.is_en();
        let mo = &self.mo;
        let b = mo.beat(Some(mo.enter));
        let mid = RIBBON_TIP + RIBBON_PEAK / 2.;
        let label_top = RIBBON_TIP + RIBBON_PEAK + 8.;
        let height = label_top + 20.;
        let counts: Vec<usize> = ranked.iter().map(|t| t.count).collect();
        let widths = ribbon_widths(&counts, cw, RIBBON_GAP, RIBBON_H, RIBBON_MORE);
        let n = widths.len();
        if n == 0 {
            // No song carries a genre yet: an empty groove, and what will fill it.
            let gk = b.out(0.2, 1.1);
            return div()
                .relative()
                .w_full()
                .h(px(height))
                .child(div().absolute().left_0().top(px(mid - RIBBON_H / 2.)).h(px(RIBBON_H)).w(px(cw * gk)).rounded_full().bg(k.field))
                .child(
                    div().absolute().left_0().top(px(label_top)).child(
                        hei(13., FontWeight::MEDIUM)
                            .line_height(px(20.))
                            .text_color(k.mute)
                            .opacity(gk)
                            .child(l(locale, "导入带流派标签的音乐后，曲库会在这里按流派铺开", "Import tracks with genre tags to see your library laid out by genre")),
                    ),
                )
                .into_any_element();
        }
        let tagged = counts.iter().sum::<usize>().max(1) as f32;
        let grow = b.lin(0.16, 1.5);
        let play_k = glide("gn-echo-play", if self.is_playing { 1. } else { 0. }, 0.7, mo, w, cx);
        // The playing segment's dance is ambient; it holds still when the look turns that off.
        if live && play_k > 0.001 && twilight_ui::nova::ambient() {
            mo.want.set(true);
        }
        let hovers: Vec<(Entity<Hover>, f32)> = (0..n).map(|i| hover(format!("gn-echo-hv-bar-{i}"), mo, w, cx)).collect();
        let any_hv = hovers.iter().map(|h| h.1).fold(0., f32::max);
        let featured = self.preview.read(cx).clone();
        let clock = mo.loop_clock();
        let top0 = RIBBON_TIP - 4.;
        let mut x = 0.;
        let mut parts: Vec<AnyElement> = Vec::with_capacity(n + 2);
        let mut tip: Option<(f32, f32, String)> = None;
        for (i, t) in ranked.iter().take(n).enumerate() {
            // The ribbon pours in from the left, each genre pushing the next along.
            let e = expo((grow * 1.8 - i as f32 / n as f32 * 0.8).clamp(0., 1.));
            let wd = widths[i] * e;
            let (state, hv) = (hovers[i].0.clone(), hovers[i].1);
            let lit = glide(format!("gn-echo-lit-{}", t.name), if featured.as_deref() == Some(t.name.as_str()) { 1. } else { 0. }, 0.4, mo, w, cx);
            let hit = glide(
                format!("gn-echo-match-{}", t.name),
                if query.is_empty() || normalize_search_text(&t.name).contains(query) { 1. } else { 0. },
                0.35,
                mo,
                w,
                cx,
            );
            let is_play = self.playing.as_deref() == Some(t.name.as_str());
            let fi = i as f32;
            let wave = 0.5 + 0.3 * (clock * 2.6 + fi).sin() + 0.2 * (clock * 4.1 + 1.7 * fi).sin();
            let lift = cubic_io(hv).max(lit * 0.45);
            let h = RIBBON_H + (RIBBON_PEAK - RIBBON_H) * lift + if is_play { 9. * play_k * wave * (1. - lift) } else { 0. };
            let alpha = (1. - 0.5 * any_hv * (1. - hv)) * (0.24 + 0.76 * hit);
            let color = if t.name == UNKNOWN { mix(k.page, k.ink, if k.dark { 0.26 } else { 0.18 }) } else { self.plate_color(t, w, cx) };
            let pct = t.count as f32 / tagged * 100.;
            let share = if pct < 1. { "<1%".to_string() } else { format!("{pct:.0}%") };
            if hv > tip.as_ref().map_or(0.001, |t| t.1) {
                tip = Some((x + wd / 2., hv, format!("{} · {} · {share}", t.name, songs_words(t.count, en))));
            }
            let visual = div()
                .absolute()
                .left(px(RIBBON_GAP / 2.))
                .top(px(mid - h / 2. - top0))
                .w(px(wd))
                .h(px(h))
                .rounded_full()
                .bg(color)
                .opacity(alpha);
            // A segment long enough carries its name and share underneath.
            let label_w = text_width(&t.name, 13.) + 6. + text_width(&share, 12.5);
            let label = (widths[i] >= label_w + 10.).then(|| {
                let lk = expo(((e - 0.55) / 0.45).clamp(0., 1.));
                let el = div()
                    .absolute()
                    .left(px(RIBBON_GAP / 2. + 2.))
                    .top(px(label_top - top0))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(hei(13., FontWeight::SEMIBOLD).line_height(px(20.)).whitespace_nowrap().text_color(k.ink).child(t.name.clone()))
                    .child(figure(12.5, FontWeight::MEDIUM).line_height(px(20.)).whitespace_nowrap().text_color(k.mute).child(share.clone()));
                posed(el.opacity(lk * (0.35 + 0.65 * alpha)), 1., 0., 6. * (1. - lk))
            });
            let act = view.actions.clone();
            let name = t.name.clone();
            let pick = t.name.clone();
            let preview = self.preview.clone();
            let track = track_hover(&state);
            parts.push(
                div()
                    .id(SharedString::from(format!("genre-bar-{i}")))
                    .absolute()
                    .left(px(x - RIBBON_GAP / 2.))
                    .top(px(top0))
                    .w(px(wd + RIBBON_GAP))
                    .h(px(height - top0))
                    .role(Role::Link)
                    .aria_label(if en { format!("{}, {}", t.name, songs_words(t.count, en)) } else { format!("{}，{} 首", t.name, t.count) })
                    .cursor_pointer()
                    .on_hover(move |over, w, cx| {
                        track(over, w, cx);
                        if *over && !w.last_input_was_touch() {
                            preview.update(cx, |slot, _| {
                                if slot.as_deref() != Some(pick.as_str()) {
                                    *slot = Some(pick.clone());
                                }
                            });
                        }
                    })
                    .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::SelectGenre(name.clone())))
                    .child(visual)
                    .children(label)
                    .into_any_element(),
            );
            x += wd + RIBBON_GAP;
        }
        // The genres that did not fit, counted at the end.
        if n < ranked.len() {
            let rest = ranked.len() - n;
            parts.push(
                div()
                    .absolute()
                    .left(px(x + 6.))
                    .top(px(mid - 10.))
                    .child(
                        hei(13., FontWeight::SEMIBOLD)
                            .line_height(px(20.))
                            .whitespace_nowrap()
                            .text_color(k.mute)
                            .opacity(b.out(0.9, 0.8))
                            .child(if en { format!("+{rest}") } else { format!("+{rest} 种") }),
                    )
                    .into_any_element(),
            );
        }
        // The genre under the pointer, named above the ribbon.
        if let Some((c, hv, text)) = tip {
            let tw = text_width(&text, 13.) + 30.;
            let left = (c - tw / 2.).clamp(0., (cw - tw).max(0.));
            let tag = div()
                .absolute()
                .left(px(left))
                .top_0()
                .w(px(tw))
                .h(px(30.))
                .rounded_full()
                .bg(k.ink)
                .flex()
                .items_center()
                .justify_center()
                .child(hei(13., FontWeight::SEMIBOLD).line_height(px(18.)).whitespace_nowrap().text_color(k.page).child(text));
            parts.push(posed(tag.opacity(hv), 0.94 + 0.06 * hv, 0., 6. * (1. - hv)));
        }
        div().relative().w_full().h(px(height)).children(parts).into_any_element()
    }

    /// A genre's plate colour for its stretch of the ribbon, a step deeper where the plate is pale.
    fn plate_color(&self, t: &Tile, w: &mut Window, cx: &mut App) -> Hsla {
        let url = t.cover.as_deref().filter(|u| !u.trim().is_empty());
        let target = hues_of(&t.name, url, w, cx).map(|(key, hues, _)| (key, hues));
        let hues = faded_hues(format!("gn-echo-plate-{}", t.name), target, hue_set(&[], name_hue(&t.name)), &self.mo, w, cx);
        let f = color_field(hues, self.k.dark);
        if f.light { mix(f.bg, f.text, 0.2) } else { f.bg }
    }
    /// Opens and closes the add form; its plus turns into a cross while the form is open.
    fn new_pill(&self, view: &LocalPagesView, w: &mut Window, cx: &mut App) -> AnyElement {
        let (tn, locale) = (self.tn, self.locale);
        let open = view.genre_custom_open;
        let ok = glide("gn-echo-new-open", if open { 1. } else { 0. }, 0.36, &self.mo, w, cx);
        let (state, hv) = hover("gn-echo-hv-new", &self.mo, w, cx);
        let fg = tn.on_accent;
        let label = l(locale, "新建流派", "New Genre");
        let el = control_raw("genres-new-btn".into(), LocalPagesAction::Curation(CurationAction::GenreCustomToggle), &view.actions)
            .role(Role::Button)
            .aria_label(label)
            .aria_expanded(open)
            .on_hover(track_hover(&state))
            .h(px(44.))
            .px(px(22.))
            .flex_shrink_0()
            .rounded_full()
            .bg(mix(tn.accent, mix(tn.accent, fg, 0.14), hv))
            .flex()
            .items_center()
            .gap(px(10.))
            .focus_visible(move |s| s.border_2().border_color(fg.opacity(0.6)))
            .child(turn_plus(fg, 14., ok * PI / 4. + hv * 0.12, 1.8))
            .child(hei(14., FontWeight::SEMIBOLD).line_height(px(20.)).whitespace_nowrap().text_color(fg).child(label));
        posed(el, 1. + 0.035 * hv, 0., 0.)
    }

    /// Opens and closes the hierarchy workspace; filled while it is open.
    fn workspace_pill(&self, view: &LocalPagesView, w: &mut Window, cx: &mut App) -> AnyElement {
        let (tn, locale) = (self.tn, self.locale);
        let open = view.model.curation.genre_workspace_open;
        let ok = glide("gn-echo-ws-open", if open { 1. } else { 0. }, 0.36, &self.mo, w, cx);
        let (state, hv) = hover("gn-echo-hv-ws", &self.mo, w, cx);
        let lit = ok.max(hv * 0.85);
        let (bg, fg) = (mix(tn.wash, tn.accent, lit), mix(tn.accent, tn.on_accent, lit));
        let label = l(locale, "流派层级与整理", "Genre Hierarchy");
        let el = control_raw("genre-workspace-hierarchy".into(), LocalPagesAction::Curation(CurationAction::GenreToggleWorkspace), &view.actions)
            .role(Role::Button)
            .aria_label(label)
            .aria_expanded(open)
            .on_hover(track_hover(&state))
            .h(px(44.))
            .px(px(22.))
            .flex_shrink_0()
            .rounded_full()
            .bg(bg)
            .flex()
            .items_center()
            .gap(px(10.))
            .focus_visible(move |s| s.border_2().border_color(fg.opacity(0.6)))
            .child(tree_mark(fg, 15., ok.max(hv), 1.5))
            .child(hei(14., FontWeight::SEMIBOLD).line_height(px(20.)).whitespace_nowrap().text_color(fg).child(label));
        posed(el, 1. + 0.035 * hv, 0., 0.)
    }

    // -----------------------------------------------------------------------------------------
    // Tools: search and sort
    // -----------------------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn tools(&self, view: &LocalPagesView, search_focus: FocusHandle, found: usize, searching: bool, cw: f32, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn, locale) = (self.k, self.tn, self.locale);
        let mo = &self.mo;
        let b = mo.beat(Some(mo.enter));
        let narrow = cw < 760.;
        let wash = solid_wash(&k, &tn);
        let fk = glide("gn-echo-search-focus", if search_focus.is_focused(w) { 1. } else { 0. }, 0.3, mo, w, cx);
        let act = view.actions.clone();
        let clear = searching.then(|| {
            let (st, hv) = hover("gn-echo-hv-search-clear", mo, w, cx);
            control_raw("genre-search-clear".into(), LocalPagesAction::SetSearchQuery(String::new()), &view.actions)
                .role(Role::Button)
                .aria_label(l(locale, "清除搜索", "Clear search"))
                .on_hover(track_hover(&st))
                .size(px(30.))
                .flex_shrink_0()
                .rounded_full()
                .bg(mix(k.field, wash, hv))
                .flex()
                .items_center()
                .justify_center()
                .focus_visible(move |s| s.border_2().border_color(Hsla { a: 1., ..wash }))
                .child(posed(turn_plus(mix(k.mute, tn.accent, hv), 12., PI / 4., 1.6), 1. + 0.1 * hv, 0., 0.))
        });
        let field = div()
            .w_full()
            .h(px(46.))
            .pl(px(18.))
            .pr(px(8.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded_full()
            .bg(mix(k.field, k.lift, fk))
            .border_1()
            .border_color(mix(k.hair, tn.accent.opacity(0.55), fk))
            .child(
                div().flex_1().min_w_0().child(
                    BohrInput::new("genre-search", view.model.search_query.clone())
                        .font_size(14.)
                        .prefix_icon(ThemeIconSlot::LibrarySearch)
                        .h(px(44.))
                        .px(px(0.))
                        .bg(gpui::transparent_black())
                        .border_0()
                        .rounded_none()
                        .shadow(vec![])
                        .placeholder(l(locale, "搜索流派", "Search genres"))
                        .track_focus(search_focus)
                        .on_change(move |q, _, _| act.dispatch(&LocalPagesAction::SetSearchQuery(q))),
                ),
            )
            .children(clear);
        let field = div()
            .flex_1()
            .min_w(px(200.))
            .when(!narrow, |d| d.max_w(px(440.)))
            .on_children_prepainted(record("genre-search-input"))
            .child(field);

        // The sort: a switch with a marker sliding to the chosen order.
        let sorts = GenreSort::ALL;
        let widths: Vec<f32> = sorts.iter().map(|s| (text_width(sort_short(*s, locale), 13.5) + 34.).round()).collect();
        let lefts: Vec<f32> = widths
            .iter()
            .scan(0., |x, wd| {
                let at = *x;
                *x += wd;
                Some(at)
            })
            .collect();
        let sel = sorts.iter().position(|s| *s == view.model.genre_sort).unwrap_or(0);
        let mx = glide("gn-echo-sort-x", lefts[sel], 0.42, mo, w, cx);
        let mw = glide("gn-echo-sort-w", widths[sel], 0.42, mo, w, cx);
        let mut switch = div()
            .id("gn-echo-sort")
            .relative()
            .h(px(46.))
            .p(px(4.))
            .flex_shrink_0()
            .rounded_full()
            .bg(k.field)
            .flex()
            .items_center()
            .role(Role::Group)
            .aria_label(l(locale, "流派排序方式", "Genre sort order"))
            .child(div().absolute().left(px(4. + mx)).top(px(4.)).h(px(38.)).w(px(mw)).rounded_full().bg(tn.accent));
        for (n, (&s, &wd)) in sorts.iter().zip(&widths).enumerate() {
            let (st, hv) = hover(format!("gn-echo-hv-sort-{}", s.key()), mo, w, cx);
            let on = glide(format!("gn-echo-sort-on-{}", s.key()), if n == sel { 1. } else { 0. }, 0.3, mo, w, cx);
            switch = switch.child(
                control_raw(format!("genre-sort-{}", s.key()), LocalPagesAction::SetGenreSort(s), &view.actions)
                    .role(Role::Button)
                    .aria_label(genre_sort_label(s, locale))
                    .relative()
                    .h(px(38.))
                    .w(px(wd))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .focus_visible(move |s| s.border_2().border_color(Hsla { a: 1., ..wash }))
                    .on_hover(track_hover(&st))
                    .child(
                        hei(13.5, FontWeight::SEMIBOLD)
                            .line_height(px(20.))
                            .whitespace_nowrap()
                            .text_color(mix(mix(k.soft, tn.accent, hv), tn.on_accent, on))
                            .child(sort_short(s, locale)),
                    ),
            );
        }
        let found_text = searching.then(|| {
            hei(13., FontWeight::MEDIUM)
                .line_height(px(20.))
                .whitespace_nowrap()
                .text_color(k.mute)
                .child(if locale.is_en() { format!("{found} found") } else { format!("找到 {found} 种") })
        });
        let row = if narrow {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(field.w_full())
                .child(div().w_full().flex().flex_wrap().items_center().gap(px(12.)).child(switch).children(found_text))
        } else {
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(field)
                .child(switch)
                .child(div().flex_1().min_w(px(8.)))
                .children(found_text)
        };
        rise(row, b.out(0.3, 0.9), 14.)
    }

    // -----------------------------------------------------------------------------------------
    // The add form
    // -----------------------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn add_band(&self, view: &LocalPagesView, all: &[Tile], t: f32, cw: f32, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn, locale) = (self.k, self.tn, self.locale);
        let mo = &self.mo;
        if t < 1.2 {
            mo.want.set(true);
        }
        let ek = |delay: f32, dur: f32| expo(((t - delay) / dur).clamp(0., 1.));
        let wash = solid_wash(&k, &tn);
        let busy = view.genre_custom_busy;
        let draft = view.genre_custom_draft.clone();
        let disabled = busy || draft.trim().is_empty();

        let focus = w.use_keyed_state("genre-custom-focus", cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let fk = glide("gn-echo-add-focus", if focus.is_focused(w) { 1. } else { 0. }, 0.3, mo, w, cx);
        let (input, submit, cancel) = (view.actions.clone(), view.actions.clone(), view.actions.clone());
        let field = div()
            .flex_1()
            .min_w(px(180.))
            .h(px(46.))
            .px(px(18.))
            .flex()
            .items_center()
            .rounded_full()
            .bg(mix(k.page, k.lift, fk))
            .border_1()
            .border_color(mix(k.hair, tn.accent.opacity(0.55), fk))
            .child(
                div().flex_1().min_w_0().on_children_prepainted(record("genre-custom-input")).child(
                    BohrInput::new("genre-custom", draft)
                        .w_full()
                        .font_size(14.)
                        .h(px(44.))
                        .px(px(0.))
                        .bg(gpui::transparent_black())
                        .border_0()
                        .rounded_none()
                        .track_focus(focus)
                        .placeholder(l(locale, "输入新流派名称（例如：Pop/Rock、Jazz、ACG）…", "Enter a genre name (e.g. Pop/Rock, Jazz, ACG)…"))
                        .on_change(move |v, _, _| input.dispatch(&LocalPagesAction::Curation(CurationAction::GenreCustomDraft(v))))
                        .on_submit(move |_, _, _| {
                            if !disabled {
                                submit.dispatch(&LocalPagesAction::Curation(CurationAction::GenreCustomAdd(None)));
                            }
                        })
                        .on_cancel(move |_, _| cancel.dispatch(&LocalPagesAction::Curation(CurationAction::GenreCustomToggle))),
                ),
            );

        let add_label = l(locale, "添加流派", "Add Genre");
        let (ast, ahv) = hover("gn-echo-hv-add", mo, w, cx);
        let ahv = if disabled { 0. } else { ahv };
        let add_body = |d: Stateful<Div>| {
            d.h(px(46.))
                .px(px(22.))
                .flex_shrink_0()
                .rounded_full()
                .bg(mix(tn.accent, mix(tn.accent, tn.on_accent, 0.14), ahv))
                .flex()
                .items_center()
                .gap(px(9.))
                .child(turn_plus(tn.on_accent, 13., 0., 1.8))
                .child(hei(14., FontWeight::SEMIBOLD).line_height(px(20.)).whitespace_nowrap().text_color(tn.on_accent).child(add_label))
        };
        let add = if disabled {
            add_body(div().id("genre-custom-add")).opacity(0.42).into_any_element()
        } else {
            let fg = tn.on_accent;
            posed(
                add_body(
                    control_raw("genre-custom-add".into(), LocalPagesAction::Curation(CurationAction::GenreCustomAdd(None)), &view.actions)
                        .role(Role::Button)
                        .aria_label(add_label)
                        .on_hover(track_hover(&ast)),
                )
                .focus_visible(move |s| s.border_2().border_color(fg.opacity(0.6))),
                1. + 0.035 * ahv,
                0.,
                0.,
            )
        };
        let close_label = l(locale, "收起", "Collapse");
        let (cst, chv) = hover("gn-echo-hv-add-close", mo, w, cx);
        let close = control_raw("genre-custom-close".into(), LocalPagesAction::Curation(CurationAction::GenreCustomToggle), &view.actions)
            .role(Role::Button)
            .aria_label(close_label)
            .on_hover(track_hover(&cst))
            .h(px(46.))
            .px(px(20.))
            .flex_shrink_0()
            .rounded_full()
            .bg(mix(k.page, wash, chv))
            .flex()
            .items_center()
            .gap(px(8.))
            .focus_visible(move |s| s.border_2().border_color(Hsla { a: 1., ..wash }))
            .child(posed(chevron_mark(mix(k.mute, tn.accent, chv), 12., 1., 1.6), 1., 0., -1.5 * chv))
            .child(hei(14., FontWeight::MEDIUM).line_height(px(20.)).whitespace_nowrap().text_color(mix(k.soft, tn.accent, chv)).child(close_label));

        // One click adds a common genre the shelf does not hold yet.
        let quick: Vec<&str> = QUICK.into_iter().filter(|n| !all.iter().any(|t| t.name.eq_ignore_ascii_case(n))).collect();
        let mut chips = div().flex().flex_wrap().items_center().gap(px(8.));
        if !quick.is_empty() {
            chips = chips.child(hei(13., FontWeight::MEDIUM).line_height(px(20.)).mr(px(4.)).text_color(k.mute).child(l(locale, "快速添加", "Quick add")));
        }
        for (i, n) in quick.iter().enumerate() {
            let (st, hv) = hover(format!("gn-echo-hv-quick-{n}"), mo, w, cx);
            let hv = if busy { 0. } else { hv };
            let hue = hue_mark(name_hue(n), k.dark);
            let id = format!("genre-quick-{n}");
            let body = |d: Stateful<Div>| {
                d.h(px(34.))
                    .pl(px(12.))
                    .pr(px(14.))
                    .rounded_full()
                    .bg(mix(k.page, wash, hv))
                    .border_1()
                    .border_color(mix(k.hair, hue.opacity(0.6), hv))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().size(px(8.)).rounded_full().bg(hue))
                    .child(hei(13., FontWeight::MEDIUM).line_height(px(20.)).whitespace_nowrap().text_color(mix(k.ink, tn.accent, hv)).child(n.to_string()))
            };
            let chip = if busy {
                body(div().id(SharedString::from(id))).opacity(0.42).into_any_element()
            } else {
                posed(
                    body(
                        control_raw(id, LocalPagesAction::Curation(CurationAction::GenreCustomAdd(Some(n.to_string()))), &view.actions)
                            .role(Role::Button)
                            .aria_label(format!("+ {n}"))
                            .on_hover(track_hover(&st)),
                    ),
                    1. + 0.04 * hv,
                    0.,
                    -2. * hv,
                )
            };
            chips = chips.child(rise(div().child(chip), ek(0.12 + i as f32 * 0.035, 0.5), 8.));
        }

        let narrow = cw < 640.;
        let form = if narrow {
            div().w_full().flex().flex_col().gap(px(10.)).child(field.w_full()).child(div().flex().gap(px(10.)).child(add).child(close))
        } else {
            div().w_full().flex().items_center().gap(px(10.)).child(field).child(add).child(close)
        };
        let band = div()
            .id("genre-add-bar")
            .role(Role::Group)
            .aria_label(l(locale, "添加新流派", "Add a genre"))
            .w_full()
            .p(px(18.))
            .rounded(twilight_ui::nova::rad(26.))
            .bg(mix(k.field, wash, 0.6))
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(form)
            .when(!quick.is_empty(), |d| d.child(chips));
        rise(band, ek(0., 0.55), 12.)
    }

    // -----------------------------------------------------------------------------------------
    // Plates
    // -----------------------------------------------------------------------------------------

    fn plates(&self, view: &LocalPagesView, shown: &[&Tile], cw: f32, w: &mut Window, cx: &mut App) -> AnyElement {
        let (unit, row_h, gap) = plate_metrics(cw);
        let weights: Vec<f32> = shown.iter().map(|t| weight(t.count, self.top)).collect();
        let mut column = div().w_full().flex().flex_col().gap(px(gap));
        for row in justify(&weights, cw, unit, gap) {
            let mut line = div().w_full().flex().gap(px(gap));
            for slot in row {
                line = line.child(self.plate(view, shown[slot.index], slot, row_h, w, cx));
            }
            column = column.child(line);
        }
        column.into_any_element()
    }

    /// A genre as a colour plate: its song count over its name, its cover printed in halftone on
    /// the right. Under the pointer the print develops into the cover and the plate lifts off a
    /// second colour.
    fn plate(&self, view: &LocalPagesView, t: &Tile, slot: Slot, ph: f32, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn, locale) = (self.k, self.tn, self.locale);
        let en = locale.is_en();
        let mo = &self.mo;
        let pw = slot.w;
        let radius = (ph * 0.14).min(22.);
        let (state, hv) = hover(format!("gn-echo-hv-plate-{}", t.name), mo, w, cx);
        let reveal = if slot.index < BLOOM_ITEMS {
            expo(((self.run.0 - self.run.1 - (slot.row + slot.col) as f32 * 0.045) / 0.6).clamp(0., 1.))
        } else {
            1.
        };
        if reveal < 1. {
            mo.want.set(true);
        }
        let lift = cubic_io(hv);
        let empty = t.count == 0;
        let url = t.cover.clone().filter(|u| !u.trim().is_empty());
        let target = hues_of(&t.name, url.as_deref(), w, cx);
        let screen = target.as_ref().map(|x| x.2.clone().unwrap_or_else(spot_screen));
        let hues = faded_hues(format!("gn-echo-plate-{}", t.name), target.map(|(key, h, _)| (key, h)), hue_set(&[], name_hue(&t.name)), mo, w, cx);
        let f = color_field(hues, k.dark);

        // A cover that loads late inks in rather than popping up.
        let ink_in = match (&screen, url.as_deref()) {
            (None, _) => 0.,
            (Some(_), _) if !mo.on => 1.,
            (Some(_), None) => 1.,
            (Some(_), Some(u)) => {
                let at = self.seen.update(cx, |s, _| {
                    if s.len() > 256 {
                        s.clear();
                    }
                    *s.entry(u.to_string()).or_insert_with(Instant::now)
                });
                let x = at.elapsed().as_secs_f32() / 0.9;
                if x < 1. {
                    mo.want.set(true);
                }
                expo(x)
            }
        };
        let develop = if url.is_some() { cubic_io(((hv - 0.12) / 0.88).clamp(0., 1.)) } else { 0. };
        let (bg, text, soft, under) = if empty {
            (k.field, k.ink, k.mute, mix(k.field, hue_mark(name_hue(&t.name), k.dark), 0.5))
        } else {
            (f.bg, f.text, f.soft, f.ink2)
        };

        // The print: dots of the cover's tones on its right, thinning out towards the words. An
        // empty genre is a sheet of dotted paper waiting for ink.
        let inv = !f.light;
        let (ink_c, grid_c) = (f.ink, k.ink.opacity(if k.dark { 0.16 } else { 0.12 }));
        let print = canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                if !b.intersects(&w.content_mask().bounds) {
                    return;
                }
                let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
                let (bw, bh) = (b.size.width.as_f32(), b.size.height.as_f32());
                let quad = |w: &mut Window, x: f32, y: f32, r: f32, c: Hsla| {
                    let d = px(r * 2.);
                    w.paint_quad(fill(Bounds::new(point(px(o.0 + x - r), px(o.1 + y - r)), size(d, d)), c).corner_radii(px(r)));
                };
                if empty {
                    // Dotted paper is pure ornament; the look can turn it off.
                    if !twilight_ui::nova::halftone() {
                        return;
                    }
                    let step = twilight_ui::nova::pitch(13.);
                    let dot_r = twilight_ui::nova::dot(1.1);
                    let mut y = step;
                    while y < bh - 4. {
                        let mut x = step;
                        while x < bw - 4. {
                            quad(w, x, y, dot_r, grid_c);
                            x += step;
                        }
                        y += step;
                    }
                    return;
                }
                let Some(screen) = &screen else { return };
                if ink_in <= 0.001 {
                    return;
                }
                // The card's only picture of its cover until hovered, so it prints whatever the
                // look; its density re-screens the same square.
                let n = ((bh / twilight_ui::nova::pitch(bh / 18.)).round() as usize).max(1);
                let p = bh / n as f32;
                let left = bw - bh;
                for j in 0..n {
                    for i in 0..n {
                        let x = left + (i as f32 + 0.5) * p;
                        if x < 0. {
                            continue;
                        }
                        let y = (j as f32 + 0.5) * p;
                        let fade = smooth((x - left) / (bh * 0.6)) * smooth((x / bw - 0.4) / 0.42);
                        if fade <= 0.002 {
                            continue;
                        }
                        let ink = screen.at((i as f32 + 0.5) / n as f32, (j as f32 + 0.5) / n as f32, inv);
                        let r = twilight_ui::nova::dot(p * 0.48 * (ink * fade).clamp(0., 1.).sqrt() * ink_in);
                        if r < 0.4 || !clear_of_corners(x, y, r, bw, bh, radius) {
                            continue;
                        }
                        quad(w, x, y, r, ink_c);
                    }
                }
            },
        )
        .absolute()
        .inset_0();

        let photo = url.as_ref().filter(|_| develop > 0.002).map(|u| {
            let left = (pw - ph).max(pw * 0.38);
            let wide = pw - left;
            div()
                .absolute()
                .top_0()
                .right_0()
                .w(px(wide))
                .h(px(ph))
                .opacity(develop)
                .child(img(resolve_image_source(u)).size_full().rounded(px(radius)).object_fit(ObjectFit::Cover))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .h_full()
                        .w(px(wide * 0.62))
                        .bg(linear_gradient(90., linear_color_stop(bg, 0.), linear_color_stop(bg.opacity(0.), 1.))),
                )
        });
        let shade = (develop > 0.002).then(|| {
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(px(ph * 0.5))
                .rounded(px(radius))
                .opacity(develop)
                .bg(linear_gradient(0., linear_color_stop(bg.opacity(0.6), 0.), linear_color_stop(bg.opacity(0.), 1.)))
        });

        let count_line = if empty {
            div().child(hei(13.5, FontWeight::MEDIUM).line_height(px(20.)).text_color(soft).child(l(locale, "尚无歌曲", "No songs yet")))
        } else {
            div()
                .flex()
                .items_end()
                .gap(px(4.))
                .child(figure(28., FontWeight::SEMIBOLD).line_height(px(28.)).text_color(text).child(grouped(t.count as u64)))
                .child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).text_color(soft).child(l(locale, "首", "songs")))
        };
        let albums = view.model.genres.iter().find(|g| g.name == t.name).map_or(0, |g| g.album_count);
        let sub = if empty {
            Some(l(locale, "自建流派", "Your genre").to_string())
        } else if albums > 0 {
            Some(if en { format!("{albums} albums") } else { format!("{albums} 张专辑") })
        } else {
            None
        };
        let name_size = [24., 21., 18., 16.].into_iter().find(|s| text_width(&t.name, *s) <= pw - 48.).unwrap_or(16.);
        let words = div()
            .absolute()
            .left(px(20.))
            .right(px(20.))
            .bottom(px(16.))
            .flex()
            .flex_col()
            .child(hei(name_size, FontWeight::BOLD).line_height(px((name_size * 1.22).round())).min_w_0().truncate().text_color(text).child(t.name.clone()))
            .children(sub.map(|s| hei(12.5, FontWeight::MEDIUM).line_height(px(18.)).truncate().text_color(soft).child(s)));
        let (pill, on_pill) = if empty { (tn.accent, tn.on_accent) } else { (f.pill, f.on_pill) };
        let knob = div()
            .absolute()
            .right(px(14.))
            .bottom(px(14.))
            .size(px(38.))
            .rounded_full()
            .bg(pill)
            .flex()
            .items_center()
            .justify_center()
            .child(arrow(on_pill, 1.6).w(px(14.)).h(px(9.)));
        let face = div()
            .absolute()
            .inset_0()
            .rounded(px(radius))
            .overflow_hidden()
            .bg(bg)
            .child(print)
            .children(photo)
            .children(shade)
            .child(div().absolute().left(px(20.)).top(px(16.)).child(count_line))
            .child(words)
            .child(posed(knob.opacity(hv), 0.6 + 0.4 * hv, 0., 0.));
        let under = div().absolute().inset_0().rounded(px(radius)).bg(under).opacity(lift);

        let preview = self.preview.clone();
        let pick = t.name.clone();
        let track = track_hover(&state);
        let ring = tn.accent;
        let card = control_raw(format!("genre-card-{}", t.name), LocalPagesAction::SelectGenre(t.name.clone()), &view.actions)
            .role(Role::Button)
            .aria_label(format!("{}, {} {}", t.name, t.count, l(locale, "首歌曲", "tracks")))
            .on_hover(move |over, w, cx| {
                track(over, w, cx);
                if *over && !w.last_input_was_touch() {
                    preview.update(cx, |slot, _| {
                        if slot.as_deref() != Some(pick.as_str()) {
                            *slot = Some(pick.clone());
                        }
                    });
                }
            })
            .absolute()
            .inset_0()
            .rounded(px(radius))
            .focus_visible(move |s| s.border_2().border_color(ring))
            .active(|s| s.opacity(0.86))
            .child(posed(under, 1., 5. * lift, 5. * lift))
            .child(posed(face, 1., -3. * lift, -3. * lift));

        // Custom genres without songs can be removed again.
        let remove = (t.custom && empty).then(|| {
            let id = format!("genre-remove-{}", slot.index);
            let label = if en { format!("Remove genre {}", t.name) } else { format!("移除流派 {}", t.name) };
            let (st, rhv) = hover(format!("gn-echo-hv-remove-{}", t.name), mo, w, cx);
            let body = |d: Stateful<Div>| {
                d.absolute()
                    .top(px(12.))
                    .right(px(12.))
                    .size(px(30.))
                    .rounded_full()
                    .bg(mix(k.lift, tn.accent, rhv))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(turn_plus(mix(k.ink, tn.on_accent, rhv), 12., PI / 4., 1.6))
            };
            if view.genre_custom_busy {
                body(div().id(SharedString::from(id))).opacity(0.42).into_any_element()
            } else {
                let el = body(
                    control_raw(id, LocalPagesAction::Curation(CurationAction::GenreCustomRemove(t.name.clone())), &view.actions)
                        .role(Role::Button)
                        .aria_label(label)
                        .on_hover(track_hover(&st)),
                )
                .focus_visible(move |s| s.border_2().border_color(ring));
                posed(el.opacity(0.62 + 0.38 * hv.max(rhv)), 1. + 0.06 * rhv, -3. * lift, -3. * lift)
            }
        });

        let wrapped = div().relative().flex_shrink_0().w(px(pw)).h(px(ph)).child(card).children(remove);
        if reveal >= 1. {
            wrapped.into_any_element()
        } else {
            posed(wrapped.opacity(reveal), 0.94 + 0.06 * reveal, 0., 18. * (1. - reveal))
        }
    }

    // -----------------------------------------------------------------------------------------
    // Empty
    // -----------------------------------------------------------------------------------------

    /// No genres, or none that match: a small skyline still to be filled, what happened and the
    /// way on.
    fn empty(&self, view: &LocalPagesView, searching: bool, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn, locale) = (self.k, self.tn, self.locale);
        let mo = &self.mo;
        let b = mo.beat(Some(self.run.0 - self.run.1));
        let (title, body) = if searching {
            (l(locale, "没有符合搜索条件的内容", "No matching results"), l(locale, "请清除搜索内容后重试", "Clear the search and try again."))
        } else {
            (
                l(locale, "暂无流派", "No genres yet"),
                l(locale, "导入带流派标签的音乐，或点击上方「新建流派」自行添加", "Import tracks with genre tags or create a genre above."),
            )
        };
        let grow = b.lin(0.1, 1.2);
        let set = tn.set();
        let caps = [set[0].0, set[1].0, set[2].0];
        let ink = tn.a;
        let skyline = canvas(
            |_, _, _| (),
            move |bnd, _, w, _| {
                // A dotted ornament on the empty state; the look can turn it off. Its pitch is
                // the mark's fixed size, so only the dots scale.
                if !twilight_ui::nova::halftone() {
                    return;
                }
                let o = (bnd.origin.x.as_f32(), bnd.origin.y.as_f32());
                let p = 7.;
                let heights = [3., 6., 4., 8., 5., 7., 2.];
                for (i, h) in heights.iter().enumerate() {
                    let e = expo((grow * 1.8 - i as f32 * 0.09).clamp(0., 1.));
                    let level = h * e;
                    let x = i as f32 * p * 3.;
                    for j in 0..level.ceil() as usize {
                        let r = twilight_ui::nova::dot(p * 0.44 * (level - j as f32).clamp(0., 1.).sqrt());
                        if r < 0.4 {
                            continue;
                        }
                        let y = 70. - (j as f32 + 0.5) * p;
                        for dx in [0.5, 1.5] {
                            let d = px(r * 2.);
                            let at = point(px(o.0 + x + dx * p - r), px(o.1 + y - r));
                            w.paint_quad(fill(Bounds::new(at, size(d, d)), if searching { ink.opacity(0.35) } else { ink }).corner_radii(px(r)));
                        }
                    }
                    if e > 0.05 {
                        let y = 70. - (level + 1.5) * p;
                        let (cw, ch) = (p * 1.84 * e, p * 0.78 * e);
                        let at = point(px(o.0 + x + p - cw / 2.), px(o.1 + y - ch / 2.));
                        w.paint_quad(fill(Bounds::new(at, size(px(cw), px(ch))), caps[i % 3]).corner_radii(px(ch / 2.)));
                    }
                }
            },
        )
        .w(px(7. * 3. * 6. + 14.))
        .h(px(74.));
        let action = searching.then(|| {
            let (st, hv) = hover("gn-echo-hv-clear", mo, w, cx);
            let label = l(locale, "清除搜索", "Clear search");
            posed(
                control_raw("gn-echo-clear".into(), LocalPagesAction::SetSearchQuery(String::new()), &view.actions)
                    .role(Role::Button)
                    .aria_label(label)
                    .on_hover(track_hover(&st))
                    .h(px(44.))
                    .px(px(24.))
                    .rounded_full()
                    .bg(mix(tn.wash, tn.accent, hv))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(hei(14., FontWeight::SEMIBOLD).line_height(px(20.)).text_color(mix(tn.accent, tn.on_accent, hv)).child(label))
                    .child(posed(arrow(mix(tn.accent, tn.on_accent, hv), 1.5).w(px(14.)).h(px(9.)), 1., 3. * hv, 0.)),
                1. + 0.03 * hv,
                0.,
                0.,
            )
        });
        let panel = div()
            .w_full()
            .py(px(60.))
            .px(px(32.))
            .rounded(twilight_ui::nova::rad(STAGE_RADIUS))
            .bg(k.field)
            .flex()
            .flex_col()
            .items_center()
            .child(skyline)
            .child(hei(20., FontWeight::BOLD).mt(px(20.)).text_color(k.ink).child(title))
            .child(hei(14., FontWeight::MEDIUM).mt(px(6.)).text_color(k.mute).text_center().child(body))
            .children(action.map(|a| div().mt(px(22.)).child(a)));
        rise(panel, b.out(0.05, 0.9), 16.)
    }
}

/// A plus turned by `angle` radians; a quarter of a half turn makes it a cross.
pub(super) fn turn_plus(color: Hsla, side: f32, angle: f32, width: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let (m, r) = (side / 2., side * 0.36);
            let (s, c) = angle.sin_cos();
            for (dx, dy) in [(c, s), (-s, c)] {
                stroke_line(w, o, &[(m - dx * r, m - dy * r), (m + dx * r, m + dy * r)], false, width, color);
            }
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

/// A root over two leaves, for the hierarchy; the branches reach out further as `k` rises.
fn tree_mark(color: Hsla, side: f32, k: f32, width: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let s = side;
            let reach = 0.5 + 0.1 * k;
            dot(w, o, (s * 0.22, s * 0.2), s * 0.14, color);
            stroke_line(w, o, &[(s * 0.22, s * 0.3), (s * 0.22, s * 0.8)], false, width, color);
            stroke_line(w, o, &[(s * 0.22, s * 0.52), (s * reach, s * 0.52)], false, width, color);
            stroke_line(w, o, &[(s * 0.22, s * 0.8), (s * reach, s * 0.8)], false, width, color);
            dot(w, o, (s * (reach + 0.14), s * 0.52), s * (0.11 + 0.03 * k), color);
            dot(w, o, (s * (reach + 0.14), s * 0.8), s * (0.11 + 0.03 * k), color);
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
    fn justified_rows_span_the_shelf() {
        let counts = [940usize, 12, 380, 0, 51, 7, 220, 3, 3, 88, 0, 640, 19, 1, 400, 75, 2, 9];
        let top = *counts.iter().max().unwrap() as f32;
        let weights: Vec<f32> = counts.iter().map(|&c| weight(c, top)).collect();
        for cw in [320., 540., 760., 1000., 1312.] {
            let (unit, _, gap) = plate_metrics(cw);
            let rows = justify(&weights, cw, unit, gap);
            assert_eq!(rows.iter().map(Vec::len).sum::<usize>(), counts.len());
            let mut next = 0;
            for (r, row) in rows.iter().enumerate() {
                for s in row {
                    assert_eq!(s.index, next, "{cw}: plates keep their order");
                    assert_eq!(s.row, r);
                    next += 1;
                }
                let span = row.iter().map(|s| s.w).sum::<f32>() + gap * (row.len() - 1) as f32;
                if r + 1 < rows.len() {
                    assert!((span - cw).abs() < 0.01, "{cw}: row {r} spans {span}");
                } else {
                    assert!(span <= cw + 0.01, "{cw}: the last row stays inside: {span}");
                }
            }
        }
    }

    #[test]
    fn ribbon_spans_the_shelf() {
        let counts = [940usize, 640, 400, 380, 220, 88, 75, 51, 19, 12, 9, 7, 3, 3, 2, 1, 1, 1];
        for cw in [320., 540., 760., 1000., 1312.] {
            let widths = ribbon_widths(&counts, cw, RIBBON_GAP, RIBBON_H, RIBBON_MORE);
            let n = widths.len();
            assert!(n >= 1);
            let reserve = if n < counts.len() { RIBBON_MORE } else { 0. };
            let span = widths.iter().sum::<f32>() + RIBBON_GAP * (n - 1) as f32;
            assert!((span - (cw - reserve)).abs() < 0.05, "{cw}: the ribbon spans {span}");
            for (i, w) in widths.iter().enumerate() {
                assert!(*w >= RIBBON_H - 1e-3, "{cw}: segment {i} keeps at least a dot");
                if i > 0 {
                    assert!(*w <= widths[i - 1] + 1e-3, "{cw}: a larger genre is never shorter");
                }
            }
        }
    }

    #[test]
    fn crowded_ribbons_leave_room_to_count_the_rest() {
        let counts = vec![5usize; 120];
        let widths = ribbon_widths(&counts, 600., RIBBON_GAP, RIBBON_H, RIBBON_MORE);
        assert!(widths.len() < counts.len());
        assert!(widths.iter().sum::<f32>() + RIBBON_GAP * (widths.len() - 1) as f32 <= 600. - RIBBON_MORE + 0.05);
        assert!(ribbon_widths(&[], 600., RIBBON_GAP, RIBBON_H, RIBBON_MORE).is_empty());
        let one = ribbon_widths(&[7], 600., RIBBON_GAP, RIBBON_H, RIBBON_MORE);
        assert!(one.len() == 1 && (one[0] - 600.).abs() < 0.01);
    }


    #[test]
    fn larger_genres_get_wider_plates() {
        assert!(weight(0, 100.) < weight(1, 100.));
        assert!(weight(10, 100.) < weight(60, 100.));
        assert!((weight(100, 100.) - 1.).abs() < 1e-6);
    }
}
