//! Echo playlists: the playlist shelf in the language of the Echo home and song list.
//!
//! The page opens on a stage of cover-tinted paper: the shelf's name and figures, the featured
//! playlist and the two ways to start one. On the right the featured cover lies on a small deck
//! of the next ones over a low sun, and beside it the playlist is ruled out, one line per song,
//! each line growing out of the cover. Pointing at a card features it, and the page takes on its
//! colours.
//!
//! Below sit a search field, a filter by kind with a sliding marker, and the covers, drawn flat.
//! Under the pointer a cover lifts off the colour beneath it and its pin and delete controls fade
//! in. A new search or filter blooms the covers in from the top-left corner.
//!
//! The classic shelf's ids and audit records are kept: the cards, their surfaces, pin and delete,
//! the search field and the header actions.

use super::catalog_table::control_raw;
use super::echo_kit::*;
use super::shelf_echo::{Mark, action_pill, cover_tone, plus_mark};
use super::song_echo::{Kit, STAGE_RADIUS, solid_wash};
use super::{LocalPagesAction, LocalPagesView, PlaylistCardItem, folder_echo};
use crate::dialogs::PlaylistDialogMode;
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Context, Entity, FontWeight, Hsla, Role, ScrollHandle, SharedString, Window, canvas, div, fill,
    point, px, size,
};
use std::f32::consts::PI;
use std::sync::Arc;
use std::time::{Duration, Instant};
use twilight_theme::ThemeIconSlot;
use twilight_ui::{ActiveLocaleState, BohrInput, UiLocale, l};

/// Covers the artwork broker fetches; others are local files.
const NATIVE: &str = "twilight-media://image/native-";
/// Cards that bloom in when the shelf appears; later cards are already in place.
const BLOOM_ITEMS: usize = 36;
/// How long the featured cover crossfades when another playlist is featured.
const SWAP_SECS: f32 = 0.34;
/// Lines ruled beside the featured cover.
const LEDGER: usize = 7;

/// 1 for the user's own playlists, 2 for aggregates, 3 for imported ones.
fn kind_of(p: &PlaylistCardItem) -> usize {
    if p.external_source_label.is_some() {
        3
    } else if p.is_aggregate {
        2
    } else {
        1
    }
}

fn kind_label(kind: usize, locale: UiLocale) -> &'static str {
    match kind {
        1 => l(locale, "自建", "Mine"),
        2 => l(locale, "聚合", "Aggregate"),
        3 => l(locale, "外部", "Imported"),
        _ => l(locale, "全部", "All"),
    }
}

/// The search matches the title, the kind and the source, as on the classic shelf.
fn matches(p: &PlaylistCardItem, query: &str, locale: UiLocale) -> bool {
    let classic = match kind_of(p) {
        3 => l(locale, "外部歌单", "External"),
        2 => l(locale, "聚合", "Aggregate"),
        _ => l(locale, "应用", "App"),
    };
    format!("{} {classic} {} {}", p.title, kind_label(kind_of(p), locale), p.external_source_label.as_deref().unwrap_or(""))
        .to_lowercase()
        .contains(query)
}

/// A stable 0..1 value per playlist and line, for the ledger's line lengths.
fn hash01(s: &str, i: usize) -> f32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in s.bytes().chain((i as u32).to_le_bytes()) {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    (h % 1000) as f32 / 999.
}

/// What the stage needs of a playlist to draw it.
#[derive(Clone, PartialEq)]
struct Face {
    id: String,
    title: String,
    url: Option<String>,
}

struct Swap {
    cur: Option<Face>,
    prev: Option<Face>,
    at: Instant,
}

struct Run {
    key: String,
    at: Instant,
    delay: f32,
}

/// The cards' grid: columns, card width and the cover's side.
struct Geo {
    columns: usize,
    cover: f32,
    gap_x: f32,
    gap_y: f32,
}

fn geometry(width: f32) -> Geo {
    let small = width < 600.;
    let (gap_x, minimum) = if small { (16., twilight_ui::nova::tile(140.)) } else { (26., twilight_ui::nova::tile(172.)) };
    let columns = (((width + gap_x) / (minimum + gap_x)).floor() as usize).max(1);
    let cover = ((width + gap_x) / columns as f32 - gap_x).max(1.);
    Geo { columns, cover, gap_x, gap_y: if small { 22. } else { 30. } }
}

/// Everything the stage, tools and cards share for one frame.
struct Board {
    k: Kit,
    tn: Tone,
    mo: Mo,
    locale: UiLocale,
    preview: Entity<Option<String>>,
    filter: Entity<usize>,
    swap: (Option<Face>, f32),
    run: (f32, f32),
}

/// A playlist cover. Covers held by the artwork broker are requested once the card is in view.
#[derive(IntoElement)]
struct Art {
    key: String,
    title: String,
    reference: Option<String>,
    broker: Option<Arc<twilight_core::ArtworkBroker>>,
    side: f32,
    dark: bool,
}

impl RenderOnce for Art {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let Art { key, title, reference, broker, side, dark } = self;
        let frame = div().size(px(side)).flex_shrink_0();
        let Some(reference) = reference.filter(|r| !r.trim().is_empty()) else {
            return frame.child(folder_echo::jacket(&title, None, side, dark));
        };
        if !reference.starts_with(NATIVE) {
            return frame.child(folder_echo::jacket(&title, Some(&reference), side, dark));
        }
        let Some(broker) = broker else {
            return frame.child(folder_echo::jacket(&title, None, side, dark));
        };
        let ready = w.use_keyed_state(SharedString::from(format!("{key}-{reference}")), cx, |_, _| None::<Arc<str>>);
        let image = ready.read(cx).as_ref().map(ToString::to_string);
        frame
            .on_children_prepainted(move |bounds, w, cx| {
                if !bounds.iter().any(|r| r.intersects(&w.content_mask().bounds)) {
                    return;
                }
                if let Some(uri) = broker.observe(&reference, twilight_core::ArtworkSize::Grid)
                    && !ready.read(cx).as_ref().is_some_and(|old| Arc::ptr_eq(old, &uri))
                {
                    ready.update(cx, |slot, cx| {
                        *slot = Some(uri);
                        cx.notify();
                    });
                }
            })
            .child(folder_echo::jacket(&title, image.as_deref(), side, dark))
    }
}

impl LocalPagesView {
    /// The cover a playlist shows: its local file, or the broker's copy once it has one.
    fn playlist_cover(&self, p: &PlaylistCardItem) -> Option<String> {
        let reference = p.cover_url.as_deref().filter(|r| !r.trim().is_empty())?;
        if reference.starts_with(NATIVE) {
            self.playlist_artwork.as_ref()?.observe(reference, twilight_core::ArtworkSize::Grid).map(|u| u.to_string())
        } else {
            Some(reference.to_owned())
        }
    }

    pub(super) fn render_playlists_echo(&self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let k = Kit::new(w, cx);
        let mo = Mo::entrance("pl-echo-entrance", self.catalog_motion_ms > 120 && self.home_visual_frame.is_none(), w, cx);
        let all = &self.model.playlists;
        let query = self.model.playlist_search_query.trim().to_lowercase();
        let mut counts = [all.len(), 0, 0, 0];
        for p in all {
            counts[kind_of(p)] += 1;
        }
        let filter = w.use_keyed_state("pl-echo-filter", cx, |_, _| 0usize);
        let kind = match *filter.read(cx) {
            f if f > 0 && counts[f] == 0 => 0,
            f => f,
        };
        let shown: Vec<&PlaylistCardItem> =
            all.iter().filter(|p| (kind == 0 || kind_of(p) == kind) && (query.is_empty() || matches(p, &query, locale))).collect();

        // A new search or filter blooms the covers again and returns the stage to its default.
        let key = format!("{query}:{kind}");
        let run_state = {
            let key = key.clone();
            w.use_keyed_state("pl-echo-run", cx, move |_, _| Run { key, at: Instant::now(), delay: 0.38 })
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
        let preview = w.use_keyed_state("pl-echo-preview", cx, |_, _| None::<String>);
        if reset {
            preview.update(cx, |p, _| *p = None);
        }
        let run_t = if mo.on { run_t } else { 100. };
        if run_t < run_delay + 2.2 {
            mo.want.set(true);
        }

        // The stage features the card last pointed at, else the first pinned playlist.
        let chosen = preview.read(cx).as_ref().and_then(|id| shown.iter().position(|p| &p.id == id));
        let featured_at = chosen.or_else(|| shown.iter().position(|p| p.pinned)).or((!shown.is_empty()).then_some(0));
        let featured = featured_at.map(|i| shown[i]);
        let face = featured.map(|p| Face { id: p.id.clone(), title: p.title.clone(), url: self.playlist_cover(p) });
        let deck: Vec<Face> = featured_at
            .map(|f| {
                (1..=2.min(shown.len().saturating_sub(1)))
                    .map(|j| {
                        let p = shown[(f + j) % shown.len()];
                        Face { id: p.id.clone(), title: p.title.clone(), url: self.playlist_cover(p) }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let (tn, _) = cover_tone("Playlists", face.as_ref().and_then(|f| f.url.as_deref()), &k, &mo, w, cx);
        let swap_state = {
            let cur = face.clone();
            w.use_keyed_state("pl-echo-swap", cx, move |_, _| Swap {
                cur,
                prev: None,
                at: Instant::now().checked_sub(Duration::from_secs(10)).unwrap_or_else(Instant::now),
            })
        };
        let on = mo.on;
        let swap = swap_state.update(cx, |s, _| {
            if s.cur.as_ref().map(|f| f.id.as_str()) != face.as_ref().map(|f| f.id.as_str()) {
                s.prev = s.cur.take();
                s.cur = face.clone();
                s.at = Instant::now();
            } else if s.cur != face {
                s.cur = face.clone();
            }
            let t = s.at.elapsed().as_secs_f32();
            (s.prev.clone().filter(|_| t < 2.), if on { t } else { 100. })
        });
        if swap.1 < 1.4 {
            mo.want.set(true);
        }
        let board = Board { k, tn, mo, locale, preview, filter, swap, run: (run_t, run_delay) };

        let vw = w.viewport_size().width.as_f32();
        let pad = twilight_ui::nova::margin((vw * 0.042).clamp(20., 64.));
        let cw = if self.playlist_content_width > 1. && self.playlist_content_width <= vw {
            self.playlist_content_width
        } else {
            (vw.min(twilight_ui::nova::column(1440.)) - pad * 2.).max(1.)
        };
        let stage = board.stage(self, featured, face.as_ref(), &deck, counts, cw, w, cx);
        let tools = board.tools(self, counts, kind, cw, w, cx);
        let notices = self.playlist_notices(&board, w, cx);
        let body = if shown.is_empty() {
            board.empty(self, !query.is_empty() || kind != 0, w, cx)
        } else {
            let g = geometry(cw);
            let mut grid = div().w_full().grid().grid_cols(g.columns as u16).gap_x(px(g.gap_x)).gap_y(px(g.gap_y));
            for (i, p) in shown.iter().enumerate() {
                grid = grid.child(board.card(self, p, i, &g, w, cx));
            }
            grid.into_any_element()
        };

        let scroll = w.use_keyed_state("pl-echo-scroll", cx, |_, _| ScrollHandle::new()).read(cx).clone();
        let weak = cx.entity().downgrade();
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
                        let _ = weak.update(cx, |view, _| {
                            let width = b.size.width.as_f32();
                            if (view.playlist_content_width - width).abs() > 0.5 {
                                view.playlist_content_width = width;
                                w.request_layout_retry();
                            }
                        });
                    },
                    |_, _, _, _| {},
                )
                .w_full()
                .h(px(0.)),
            )
            .child(stage)
            .child(div().mt(px(twilight_ui::nova::space(26.))).child(tools))
            .child(div().mt(px(twilight_ui::nova::space(30.))).flex().flex_col().gap(px(14.)).children(notices).child(body));
        let near = scroll.bounds().contains(&w.mouse_position()) && w.mouse_position().x > scroll.bounds().right() - px(18.);
        board.mo.schedule(w);
        div()
            .relative()
            .size_full()
            .bg(twilight_ui::nova::paper(k.page))
            .child(
                div()
                    .id("lp-playlists-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .overflow_x_hidden()
                    .track_scroll(&scroll)
                    .child(inner),
            )
            .child(twilight_ui::OverlayScrollbar::from_scroll_handle("lp-playlists-scrollbar", &scroll).near(near))
            .into_any_element()
    }

    /// Migration conflicts, the repair panel and the last action's notice, drawn as flat bands.
    fn playlist_notices(&self, board: &Board, w: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        let (k, tn, locale) = (board.k, board.tn, board.locale);
        let m = &self.model;
        let mut out = Vec::new();
        if m.playlist_migration_conflicts > 0 || m.playlist_migration_replacements > 0 || m.playlist_migration_error.is_some() {
            let text = m.playlist_migration_error.clone().unwrap_or_else(|| {
                if m.playlist_migration_conflicts == 0 {
                    l(locale, "可查看或恢复之前替换的歌单", "Review or restore previously replaced playlists").into()
                } else if locale.is_en() {
                    format!("{} playlists have migration conflicts; GPUI edits were kept", m.playlist_migration_conflicts)
                } else {
                    format!("{} 个歌单存在迁移冲突，已保留 GPUI 中的修改", m.playlist_migration_conflicts)
                }
            });
            let (state, hv) = hover("pl-echo-hv-migration", &board.mo, w, cx);
            let button = control_raw("playlist-migration-review".into(), LocalPagesAction::OpenPlaylistMigration, &self.actions)
                .role(Role::Button)
                .aria_label(l(locale, "查看迁移", "Review Migration"))
                .on_hover(track_hover(&state))
                .h(px(38.))
                .px(px(18.))
                .flex_shrink_0()
                .rounded_full()
                .bg(mix(tn.accent, mix(tn.accent, tn.on_accent, 0.2), hv))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(hei(13.5, FontWeight::SEMIBOLD).line_height(px(20.)).text_color(tn.on_accent).child(l(locale, "查看迁移", "Review Migration")))
                .child(posed(arrow(tn.on_accent, 1.5).w(px(13.)).h(px(9.)), 1., 3. * hv, 0.));
            out.push(band(&k, &tn, glyph(1, tn.accent, 12.).into_any_element(), text, Some(button.into_any_element())));
        }
        if m.maintenance.playlist_repair_open {
            out.push(div().w_full().child(self.render_playlist_repair_inline_panel(k.dark, locale)).into_any_element());
        } else if let Some(notice) = m.maintenance.playlist_action_notice.as_deref().filter(|s| !s.trim().is_empty()) {
            out.push(band(&k, &tn, glyph(0, tn.accent, 10.).into_any_element(), notice.to_owned(), None));
        }
        if !out.is_empty() {
            let b = board.mo.beat(Some(board.mo.enter));
            out = out.into_iter().enumerate().map(|(i, el)| rise(div().w_full().child(el), b.out(0.36 + i as f32 * 0.05, 0.8), 10.)).collect();
        }
        out
    }
}

/// A notice: a mark, the words and an optional action on a soft wash.
fn band(k: &Kit, tn: &Tone, mark: AnyElement, text: String, action: Option<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .min_h(px(58.))
        .pl(px(22.))
        .pr(px(if action.is_some() { 10. } else { 22. }))
        .py(px(10.))
        .rounded(twilight_ui::nova::rad(22.))
        .bg(mix(k.field, solid_wash(k, tn), 0.55))
        .flex()
        .items_center()
        .gap(px(14.))
        .child(mark)
        .child(hei(13.5, FontWeight::MEDIUM).flex_1().min_w_0().text_color(k.ink).child(text))
        .children(action)
        .into_any_element()
}

impl Board {
    fn meta(&self, p: &PlaylistCardItem) -> String {
        let locale = self.locale;
        let songs = if locale.is_en() {
            format!("{} {}", p.track_count, if p.track_count == 1 { "track" } else { "tracks" })
        } else {
            format!("{} 首", p.track_count)
        };
        let source = p.external_source_label.as_deref().filter(|s| !s.trim().is_empty()).map(str::to_owned).or_else(|| match kind_of(p) {
            3 => Some(kind_label(3, locale).to_owned()),
            2 => Some(kind_label(2, locale).to_owned()),
            _ => None,
        });
        match source {
            Some(source) => format!("{source} · {songs}"),
            None => songs,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn stage(
        &self,
        view: &LocalPagesView,
        featured: Option<&PlaylistCardItem>,
        face: Option<&Face>,
        deck: &[Face],
        counts: [usize; 4],
        cw: f32,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let (k, tn, locale) = (self.k, self.tn, self.locale);
        let mo = &self.mo;
        let b = mo.beat(Some(mo.enter));
        let narrow = cw < 600.;
        let pad = if cw < 760. { 28. } else { 40. };
        let s = (cw * 0.15).clamp(148., 188.);
        let stage_h = s.max(184.) + pad * 2.;
        let full = cw >= 900.;
        let set = tn.set();
        let swap_t = self.swap.1;
        let cover_x = cw - pad - s - 6.;
        let cover_y = (stage_h - s) / 2.;
        let deck_left = cover_x - if full { s * 0.4 } else { 0. };
        let art_left = deck_left - if full { 210. } else { s * 0.3 };
        let text_w = if narrow { cw - pad * 2. } else { (art_left - pad - 36.).clamp(220., 440.) };

        // Words: the title, the shelf in figures, the featured playlist and the two ways to start one.
        let songs: usize = view.model.playlists.iter().map(|p| p.track_count).sum();
        let mut figs: Vec<(usize, &'static str)> = vec![(counts[0], l(locale, "个歌单", "playlists"))];
        if songs > 0 {
            figs.push((songs, l(locale, "首歌曲", "songs")));
        }
        if counts[2] > 0 {
            figs.push((counts[2], l(locale, "个聚合", "aggregate")));
        }
        if counts[3] > 0 {
            figs.push((counts[3], l(locale, "个外部", "imported")));
        }
        let fig_px = twilight_ui::nova::title(22.);
        if !narrow {
            let width = |(value, unit): &(usize, &'static str)| {
                let unit_w: f32 = unit.chars().map(|c| if c.is_ascii() { 7.2 } else { 13. }).sum();
                9. + 8. + grouped(*value as u64).chars().count() as f32 * 12.8 * fig_px / 22. + 8. + unit_w
            };
            while figs.len() > 1 && figs.iter().map(width).sum::<f32>() + 22. * (figs.len() - 1) as f32 > text_w {
                figs.pop();
            }
        }
        let ts = twilight_ui::nova::title(if narrow { 34. } else { 44. });
        let head = rise(
            hei(ts, FontWeight::BOLD).line_height(px((ts * 1.15).round())).text_color(k.ink).child(l(locale, "歌单", "Playlists")),
            b.out(0.08, 0.9),
            22.,
        );
        let mut fig_row = div().mt(px(14.)).flex().flex_wrap().items_center().gap_x(px(22.)).gap_y(px(8.));
        for (i, (value, unit)) in figs.iter().enumerate() {
            let ck = b.out(0.22 + i as f32 * 0.07, 1.5);
            let live = glide(format!("pl-echo-fig-{i}"), *value as f32, 0.9, mo, w, cx);
            let cell = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(posed(glyph(i, set[i % 3].0, 9.), back(b.lin(0.24 + i as f32 * 0.07, 0.6)).max(0.01), 0., 0.))
                .child(figure(fig_px, FontWeight::SEMIBOLD).text_color(k.ink).child(grouped((live * ck).round() as u64)))
                .child(hei(13., FontWeight::MEDIUM).text_color(k.mute).child(*unit));
            fig_row = fig_row.child(rise(cell, b.out(0.16 + i as f32 * 0.07, 0.9), 14.));
        }
        let featured_line = featured.map(|p| {
            let sk = 0.35 + 0.65 * expo((swap_t / 0.5).min(1.));
            let meta = self.meta(p);
            let line = div()
                .flex()
                .items_center()
                .gap(px(10.))
                .min_w_0()
                .child(glyph(if p.pinned { 0 } else { kind_of(p) }, if p.pinned { tn.accent } else { tn.a }, 8.))
                .when(p.pinned, |d| d.child(hei(13., FontWeight::SEMIBOLD).flex_shrink_0().text_color(tn.accent).child(l(locale, "已置顶", "Pinned"))))
                .child(hei(13., FontWeight::SEMIBOLD).min_w_0().truncate().text_color(k.ink).child(p.title.clone()))
                .child(hei(13., FontWeight::MEDIUM).flex_shrink_0().max_w(px(180.)).truncate().text_color(k.mute).child(format!("· {meta}")));
            rise(line, b.out(0.34, 0.9).min(sk), 10.)
        });
        let pills = rise(
            div()
                .mt(px(16.))
                .flex()
                .flex_wrap()
                .gap(px(10.))
                .child(action_pill(
                    "pl-new-btn",
                    l(locale, "新建歌单", "New Playlist"),
                    true,
                    Some(LocalPagesAction::CreatePlaylist { aggregate: false }),
                    Mark::Plus,
                    tn,
                    mo,
                    &view.actions,
                    w,
                    cx,
                ))
                .child(action_pill(
                    "pl-import-ext-btn",
                    l(locale, "导入外部歌单", "Import Playlist"),
                    false,
                    Some(LocalPagesAction::ImportExternalPlaylist),
                    Mark::Import,
                    tn,
                    mo,
                    &view.actions,
                    w,
                    cx,
                )),
            b.out(0.42, 0.9),
            12.,
        );
        let words_top = div().flex().flex_col().child(head).child(fig_row);
        let words_bottom = div().flex().flex_col().min_w_0().when_some(featured_line, |d, n| d.child(n)).child(pills);
        if narrow {
            let panel = div()
                .w_full()
                .rounded(twilight_ui::nova::rad(STAGE_RADIUS))
                .bg(tn.paper)
                .p(px(pad))
                .flex()
                .flex_col()
                .gap(px(26.))
                .on_children_prepainted(record("pl-echo-stage"))
                .child(words_top)
                .child(words_bottom);
            return rise(panel, b.out(0., 0.8), 18.);
        }

        // Art: a low sun, the ledger and the deck.
        let (cv_state, cv) = hover("pl-echo-hv-cover", mo, w, cx);
        let sun_k = b.out(0.2, 1.4);
        let sun_r = s * 0.8;
        let sun_cx = cover_x + s * 0.4;
        let sun_col = mix(tn.paper, tn.c, if k.dark { 0.42 } else { 0.72 });
        let band_x0 = pad + text_w + 34.;
        let band_x1 = deck_left - 30.;
        let ledger = (full && face.is_some() && band_x1 - band_x0 >= 110.).then(|| {
            let id = face.map(|f| f.id.clone()).unwrap_or_default();
            let tracks = featured.map_or(0, |p| p.track_count);
            let gap = (s * 0.84) / (LEDGER - 1) as f32;
            let top = stage_h / 2. - s * 0.42;
            let span = band_x1 - band_x0 - 14.;
            (0..LEDGER)
                .map(|i| {
                    let grow = b.out(0.4 + i as f32 * 0.05, 0.8).min(expo(((swap_t - 0.04 - i as f32 * 0.035) / 0.5).clamp(0., 1.)));
                    let frac = 0.34 + 0.66 * hash01(&id, i);
                    let frac = if i == 0 { frac + (1. - frac) * cubic_io(cv) } else { frac };
                    let len = span * frac * grow;
                    let color = if i == 0 {
                        tn.accent
                    } else {
                        mix(tn.paper, tn.a, if k.dark { 0.5 } else { 0.4 }).opacity(if i < tracks.max(1) { 1. } else { 0.35 })
                    };
                    (top + i as f32 * gap, len, grow, color, set[i % 3].0)
                })
                .collect::<Vec<_>>()
        });
        let art = canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                let o = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
                if sun_k > 0.001 {
                    let cy = stage_h + sun_r * 0.1 + (1. - sun_k) * sun_r * 1.05;
                    let d = cy - stage_h;
                    if d < sun_r {
                        let a = (d / sun_r).clamp(-1., 1.).asin();
                        fill_polys(w, o, &[arc_pts(sun_cx, cy, sun_r, PI + a, std::f32::consts::TAU - a)], sun_col);
                    }
                }
                for (y, len, grow, color, dot_col) in ledger.iter().flatten() {
                    if *len > 0.5 {
                        let x0 = band_x1 - len;
                        w.paint_quad(
                            fill(Bounds::new(point(px(o.0 + x0), px(o.1 + y - 1.75)), size(px(*len), px(3.5))), *color).corner_radii(px(1.75)),
                        );
                        dot(w, o, (x0 - 10., *y), 3.2 * grow, *dot_col);
                    }
                }
            },
        )
        .absolute()
        .left_0()
        .top_0()
        .w(px(cw))
        .h(px(stage_h));
        let mut art_parts = vec![art.into_any_element()];

        if full {
            let shift = expo((swap_t / 0.55).min(1.));
            for (j, f) in deck.iter().enumerate().rev() {
                let n = (j + 1) as f32;
                let side = s * (1. - 0.12 * n);
                let x = cover_x - s * 0.2 * n;
                let y = (stage_h - side) / 2. - s * 0.05 * n;
                let radius = (side * 0.065).min(12.);
                let (st, hv) = hover(format!("pl-echo-hv-deck-{j}"), mo, w, cx);
                let pop = back(b.lin(0.2 + n * 0.08, 0.8));
                let preview = self.preview.clone();
                let pick = f.id.clone();
                let sleeve = div()
                    .id(SharedString::from(format!("pl-deck-{j}")))
                    .relative()
                    .size(px(side))
                    .rounded(px(radius))
                    .cursor_pointer()
                    .role(Role::Button)
                    .aria_label(f.title.clone())
                    .on_hover(track_hover(&st))
                    .on_click(move |_, w, cx| {
                        preview.update(cx, |v, _| *v = Some(pick.clone()));
                        w.refresh();
                    })
                    .child(folder_echo::jacket(&f.title, f.url.as_deref(), side, k.dark))
                    .child(div().absolute().inset_0().rounded(px(radius)).bg(tn.paper.opacity(0.22 * n * (1. - hv))));
                art_parts.push(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .size(px(side))
                        .child(posed(
                            sleeve.opacity(b.out(0.16 + n * 0.08, 0.5)),
                            pop.max(0.01) * (1. + 0.03 * hv),
                            s * 0.1 * (1. - shift) - 4. * hv,
                            -6. * hv,
                        ))
                        .into_any_element(),
                );
            }
        }

        if let (Some(f), Some(p)) = (face, featured) {
            let ck = back(b.lin(0.14, 0.85));
            let co = b.out(0.12, 0.5);
            let radius = (s * 0.065).min(12.);
            let fade = self.swap.0.as_ref().filter(|_| swap_t < SWAP_SECS).map(|prev| (prev, 1. - cubic_io(swap_t / SWAP_SECS)));
            let button = div()
                .absolute()
                .left(px(s / 2. - 28.))
                .top(px(s / 2. - 28.))
                .size(px(56.))
                .rounded_full()
                .bg(tn.accent)
                .flex()
                .items_center()
                .justify_center()
                .child(arrow(tn.on_accent, 1.8).w(px(18.)).h(px(12.)));
            let act = view.actions.clone();
            let id = p.id.clone();
            let mut cover = div()
                .id("pl-echo-cover")
                .relative()
                .size(px(s))
                .rounded(px(radius))
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(p.title.clone())
                .on_hover(track_hover(&cv_state))
                .on_click(move |_, _, _| act.dispatch(&LocalPagesAction::OpenPlaylist(id.clone())))
                .child(folder_echo::jacket(&f.title, f.url.as_deref(), s, k.dark));
            if let Some((prev, alpha)) = fade {
                cover = cover.child(div().absolute().inset_0().opacity(alpha).child(folder_echo::jacket(&prev.title, prev.url.as_deref(), s, k.dark)));
            }
            cover = cover
                .child(div().absolute().inset_0().rounded(px(radius)).bg(gpui::black().opacity(0.16 * cv)))
                .child(posed(button.opacity(cv), 0.7 + 0.3 * cv, 0., 0.));
            art_parts.push(
                div()
                    .absolute()
                    .left(px(cover_x))
                    .top(px(cover_y))
                    .size(px(s))
                    .child(posed(cover.opacity(co), ck.max(0.01) * (1. + 0.025 * cv), 0., 18. * (1. - co) - 3. * cv))
                    .into_any_element(),
            );
        }

        let panel = div()
            .relative()
            .w_full()
            .h(px(stage_h))
            .rounded(twilight_ui::nova::rad(STAGE_RADIUS))
            .bg(tn.paper)
            .overflow_hidden()
            .on_children_prepainted(record("pl-echo-stage"))
            .children(art_parts)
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

    /// Search, the filter by kind and the aggregate action.
    fn tools(&self, view: &LocalPagesView, counts: [usize; 4], kind: usize, cw: f32, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn, locale) = (self.k, self.tn, self.locale);
        let mo = &self.mo;
        let b = mo.beat(Some(mo.enter));
        let narrow = cw < 760.;
        let focus = w.use_keyed_state("playlist-search-focus", cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let fk = glide("pl-echo-search-focus", if focus.is_focused(w) { 1. } else { 0. }, 0.3, mo, w, cx);
        let act = view.actions.clone();
        let field = div()
            .h(px(46.))
            .flex_1()
            .min_w(px(200.))
            .when(!narrow, |d| d.max_w(px(440.)))
            .pl(px(18.))
            .pr(px(14.))
            .flex()
            .items_center()
            .rounded_full()
            .bg(mix(k.field, k.lift, fk))
            .border_1()
            .border_color(mix(k.hair, tn.accent.opacity(0.55), fk))
            .child(
                div().flex_1().min_w_0().child(
                    BohrInput::new("playlist-library-search", view.model.playlist_search_query.clone())
                        .font_size(14.)
                        .prefix_icon(ThemeIconSlot::LibrarySearch)
                        .clearable(true)
                        .h(px(44.))
                        .px(px(0.))
                        .bg(gpui::transparent_black())
                        .border_0()
                        .rounded_none()
                        .shadow(vec![])
                        .placeholder(l(locale, "搜索歌单名称或类型", "Search playlists by name or type"))
                        .track_focus(focus)
                        .on_change(move |value, _, _| act.dispatch(&LocalPagesAction::SetPlaylistSearch(value))),
                ),
            );

        // The filter: only kinds the shelf holds, with a marker sliding to the chosen one.
        let kinds: Vec<usize> = std::iter::once(0).chain((1..4).filter(|&i| counts[i] > 0)).collect();
        let segments = (kinds.len() > 2).then(|| {
            let widths: Vec<f32> = kinds.iter().map(|&i| (text_width(kind_label(i, locale), 13.5) + 34.).round()).collect();
            let lefts: Vec<f32> = widths.iter().scan(0., |x, wd| {
                let at = *x;
                *x += wd;
                Some(at)
            }).collect();
            let sel = kinds.iter().position(|&i| i == kind).unwrap_or(0);
            let mx = glide("pl-echo-filter-x", lefts[sel], 0.42, mo, w, cx);
            let mw = glide("pl-echo-filter-w", widths[sel], 0.42, mo, w, cx);
            let wash = solid_wash(&k, &tn);
            let mut row = div()
                .relative()
                .h(px(46.))
                .p(px(4.))
                .flex_shrink_0()
                .rounded_full()
                .bg(k.field)
                .flex()
                .items_center()
                .child(div().absolute().left(px(4. + mx)).top(px(4.)).h(px(38.)).w(px(mw)).rounded_full().bg(tn.accent));
            for (n, (&i, &wd)) in kinds.iter().zip(&widths).enumerate() {
                let (st, hv) = hover(format!("pl-echo-hv-filter-{i}"), mo, w, cx);
                let on = glide(format!("pl-echo-filter-on-{i}"), if n == sel { 1. } else { 0. }, 0.3, mo, w, cx);
                let label = kind_label(i, locale);
                let filter = self.filter.clone();
                row = row.child(
                    div()
                        .id(SharedString::from(format!("pl-filter-{i}")))
                        .relative()
                        .h(px(38.))
                        .w(px(wd))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .role(Role::Button)
                        .aria_label(label)
                        .focusable()
                        .tab_stop(true)
                        .focus_visible(move |s| s.border_2().border_color(Hsla { a: 1., ..wash }))
                        .on_hover(track_hover(&st))
                        .on_click(move |_, w, cx| {
                            filter.update(cx, |f, _| *f = i);
                            w.refresh();
                        })
                        .child(
                            hei(13.5, FontWeight::SEMIBOLD)
                                .line_height(px(20.))
                                .whitespace_nowrap()
                                .text_color(mix(mix(k.soft, tn.accent, hv), tn.on_accent, on))
                                .child(label),
                        ),
                );
            }
            row
        });

        let (ast, av) = hover("pl-echo-hv-aggregate", mo, w, cx);
        let wash = solid_wash(&k, &tn);
        let aggregate = control_raw("pl-new-agg-btn".into(), LocalPagesAction::CreatePlaylist { aggregate: true }, &view.actions)
            .role(Role::Button)
            .aria_label(l(locale, "新建聚合歌单", "New Aggregate Playlist"))
            .on_hover(track_hover(&ast))
            .h(px(46.))
            .pl(px(16.))
            .pr(px(20.))
            .flex_shrink_0()
            .rounded_full()
            .bg(mix(k.field, wash, av))
            .flex()
            .items_center()
            .gap(px(9.))
            .focus_visible(move |s| s.border_2().border_color(Hsla { a: 1., ..wash }))
            .child(posed(plus_mark(mix(tn.a, tn.accent, av), 13., 1.7), 1. + 0.15 * av, 0., 0.))
            .child(
                hei(13.5, FontWeight::MEDIUM)
                    .line_height(px(20.))
                    .whitespace_nowrap()
                    .text_color(mix(k.ink, tn.accent, av))
                    .child(l(locale, "新建聚合歌单", "New Aggregate Playlist")),
            );

        let row = if narrow {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(field.w_full())
                .child(div().w_full().flex().flex_wrap().items_center().gap(px(10.)).children(segments).child(aggregate))
        } else {
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(field)
                .children(segments)
                .child(div().flex_1().min_w(px(8.)))
                .child(aggregate)
        };
        rise(row, b.out(0.3, 0.9), 14.)
    }

    /// A playlist card: the cover over a colour it lifts off under the pointer, then its name and
    /// what it holds. Pin and delete fade in over the cover.
    fn card(&self, view: &LocalPagesView, p: &PlaylistCardItem, index: usize, g: &Geo, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn, locale) = (self.k, self.tn, self.locale);
        let mo = &self.mo;
        let (state, hv) = hover(format!("pl-echo-hv-card-{}", p.id), mo, w, cx);
        let reveal = if index < BLOOM_ITEMS {
            let (row, col) = (index / g.columns, index % g.columns);
            let t = self.run.0 - self.run.1 - (row + col) as f32 * 0.05;
            expo((t / 0.62).clamp(0., 1.))
        } else {
            1.
        };
        if reveal < 1. {
            mo.want.set(true);
        }
        let side = g.cover;
        let radius = (side * 0.065).min(12.);
        let lift = cubic_io(hv);
        let wash = solid_wash(&k, &tn);
        let under = div()
            .absolute()
            .left_0()
            .top_0()
            .size(px(side))
            .rounded(px(radius))
            .bg(mix(k.field, tn.accent, if k.dark { 0.34 } else { 0.26 }))
            .opacity(lift);
        let open_mark = div()
            .absolute()
            .right(px(12.))
            .bottom(px(12.))
            .size(px(42.))
            .rounded_full()
            .bg(tn.accent)
            .flex()
            .items_center()
            .justify_center()
            .child(arrow(tn.on_accent, 1.6).w(px(15.)).h(px(10.)));
        let cover = div()
            .relative()
            .size(px(side))
            .child(Art {
                key: format!("pl-echo-art-{}", p.id),
                title: p.title.clone(),
                reference: p.cover_url.clone(),
                broker: view.playlist_artwork.clone(),
                side,
                dark: k.dark,
            })
            .child(posed(open_mark.opacity(hv), 0.6 + 0.4 * hv, 0., 0.));
        let art = div()
            .relative()
            .size(px(side))
            .flex_shrink_0()
            .child(posed(under, 1., 5. * lift, 5. * lift))
            .child(posed(cover, 1., -4. * lift, -4. * lift));
        let title = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(7.))
            .when(p.pinned, |d| d.child(glyph(0, tn.accent, 7.)))
            .child(
                hei(15., FontWeight::SEMIBOLD)
                    .line_height(px(21.))
                    .min_w_0()
                    .truncate()
                    .text_color(mix(k.ink, tn.accent, hv))
                    .child(p.title.clone()),
            );
        let open = view.actions.clone();
        let id = p.id.clone();
        let card_id = format!("pl-card-{}", p.id);
        let card = div()
            .id(SharedString::from(card_id.clone()))
            .role(Role::Button)
            .aria_label(if locale.is_en() { format!("Open {}", p.title) } else { format!("打开{}", p.title) })
            .tab_index(0)
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .cursor_pointer()
            .rounded(px(radius + 4.))
            .focus_visible(move |s| s.bg(wash))
            .active(|s| s.opacity(0.8))
            .on_click(move |_, _, _| open.dispatch(&LocalPagesAction::OpenPlaylist(id.clone())))
            .child(art)
            .child(
                div()
                    .mt(px(14.))
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(title)
                    .child(hei(12.5, FontWeight::MEDIUM).line_height(px(18.)).truncate().text_color(k.mute).child(self.meta(p))),
            );
        let card = div().on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(card_id.clone(), b, cx)).child(card);

        // Pin (aggregates only) and delete, over the cover's top-right corner.
        let mut controls = div().absolute().top(px(10.)).right(px(10.)).flex().gap(px(6.));
        if p.is_aggregate {
            let (zh, en) = if p.pinned { ("取消置顶", "Unpin") } else { ("置顶", "Pin") };
            controls = controls.child(self.corner_button(
                view,
                format!("pl-pin-{}", p.id),
                l(locale, zh, en),
                LocalPagesAction::ShelfPin { id: p.id.clone(), pinned: !p.pinned },
                Corner::Pin(p.pinned),
                if p.pinned { 1. } else { hv },
                w,
                cx,
            ));
        }
        controls = controls.child(self.corner_button(
            view,
            format!("pl-delete-{}", p.id),
            l(locale, "删除歌单", "Delete Playlist"),
            LocalPagesAction::EditPlaylist { id: p.id.clone(), mode: PlaylistDialogMode::Delete },
            Corner::Delete,
            hv,
            w,
            cx,
        ));

        let preview = self.preview.clone();
        let pick = p.id.clone();
        let track = track_hover(&state);
        let surface_id = format!("pl-surface-{}", p.id);
        let surface = div()
            .id(SharedString::from(surface_id.clone()))
            .relative()
            .w_full()
            .min_w_0()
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
            .child(card)
            .child(posed(controls, 1., 0., -4. * lift));
        let wrapped = div()
            .w_full()
            .min_w_0()
            .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(surface_id.clone(), b, cx))
            .child(surface);
        if reveal >= 1. {
            wrapped.into_any_element()
        } else {
            posed(wrapped.opacity(reveal), 0.94 + 0.06 * reveal, 0., 18. * (1. - reveal))
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn corner_button(
        &self,
        view: &LocalPagesView,
        id: String,
        label: &'static str,
        action: LocalPagesAction,
        mark: Corner,
        shown: f32,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let (k, tn) = (self.k, self.tn);
        let (state, hv) = hover(format!("pl-echo-hv-{id}"), &self.mo, w, cx);
        let lit = match mark {
            Corner::Pin(true) => 1.,
            _ => hv,
        };
        let (bg, fg) = (mix(k.lift, tn.accent, lit), mix(k.ink, tn.on_accent, lit));
        let bus = view.actions.clone();
        let audit = id.clone();
        let button = div()
            .id(SharedString::from(id))
            .role(Role::Button)
            .aria_label(label)
            .tab_index(0)
            .size(px(32.))
            .rounded_full()
            .bg(bg)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .focus_visible(move |s| s.border_2().border_color(tn.accent))
            .on_hover(track_hover(&state))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                bus.dispatch(&action);
            })
            .child(match mark {
                Corner::Pin(_) => pin_mark(fg, 14.).into_any_element(),
                Corner::Delete => bin_mark(fg, 14.).into_any_element(),
            });
        div()
            .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(audit.clone(), b, cx))
            .child(posed(button.opacity(shown.max(0.)), 0.8 + 0.2 * shown + 0.06 * hv, 0., 0.))
            .into_any_element()
    }

    /// No playlists, or none that match: three marks, what happened and the way on.
    fn empty(&self, view: &LocalPagesView, narrowed: bool, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn, locale) = (self.k, self.tn, self.locale);
        let mo = &self.mo;
        let b = mo.beat(Some(self.run.0 - self.run.1));
        let set = tn.set();
        let (title, body) = if narrowed {
            (l(locale, "没有匹配的歌单", "No matching playlists"), l(locale, "换个名称试试，或者清除筛选。", "Try another name, or clear the filter."))
        } else {
            (
                l(locale, "还没有歌单", "No playlists yet"),
                l(locale, "新建一个歌单，或者从其他平台导入。", "Start a playlist, or bring one in from another service."),
            )
        };
        let mut marks = div().h(px(56.)).flex().items_end().gap(px(10.));
        for (i, (kind, side)) in [(1usize, 30.), (0, 40.), (3, 28.)].into_iter().enumerate() {
            marks = marks.child(posed(glyph(kind, set[i].0, side), back(b.lin(0.12 + i as f32 * 0.09, 0.7)).max(0.01), 0., 0.));
        }
        let actions = if narrowed {
            let (st, hv) = hover("pl-echo-hv-clear", mo, w, cx);
            let bus = view.actions.clone();
            let filter = self.filter.clone();
            let label = l(locale, "清除筛选", "Clear Filter");
            div().child(posed(
                div()
                    .id("pl-echo-clear")
                    .role(Role::Button)
                    .aria_label(label)
                    .tab_index(0)
                    .cursor_pointer()
                    .on_hover(track_hover(&st))
                    .on_click(move |_, w, cx| {
                        filter.update(cx, |f, _| *f = 0);
                        bus.dispatch(&LocalPagesAction::SetPlaylistSearch(String::new()));
                        w.refresh();
                    })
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
            ))
        } else {
            div()
                .flex()
                .flex_wrap()
                .justify_center()
                .gap(px(10.))
                .child(action_pill(
                    "pl-empty-import",
                    l(locale, "导入外部歌单", "Import Playlist"),
                    true,
                    Some(LocalPagesAction::ImportExternalPlaylist),
                    Mark::Import,
                    tn,
                    mo,
                    &view.actions,
                    w,
                    cx,
                ))
                .child(action_pill(
                    "pl-empty-new",
                    l(locale, "新建歌单", "New Playlist"),
                    false,
                    Some(LocalPagesAction::CreatePlaylist { aggregate: false }),
                    Mark::Plus,
                    tn,
                    mo,
                    &view.actions,
                    w,
                    cx,
                ))
        };
        let panel = div()
            .w_full()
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
            .child(div().mt(px(22.)).child(actions));
        rise(panel, b.out(0.05, 0.9), 16.)
    }
}

#[derive(Clone, Copy)]
enum Corner {
    Pin(bool),
    Delete,
}

/// A pin: a round head on a short needle.
fn pin_mark(color: Hsla, side: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let m = side / 2.;
            dot(w, o, (m, side * 0.36), side * 0.24, color);
            stroke_line(w, o, &[(m, side * 0.5), (m, side * 0.92)], false, 1.6, color);
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

/// A bin: a lid with its handle over a tapered body.
fn bin_mark(color: Hsla, side: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let s = side;
            stroke_line(w, o, &[(s * 0.12, s * 0.26), (s * 0.88, s * 0.26)], false, 1.5, color);
            stroke_line(w, o, &[(s * 0.38, s * 0.26), (s * 0.4, s * 0.1), (s * 0.6, s * 0.1), (s * 0.62, s * 0.26)], false, 1.4, color);
            stroke_line(w, o, &[(s * 0.22, s * 0.34), (s * 0.28, s * 0.92), (s * 0.72, s * 0.92), (s * 0.78, s * 0.34)], false, 1.5, color);
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

#[cfg(test)]
mod tests {
    #[test]
    fn playlist_rows_fill_the_shelf() {
        for width in [300., 560., 760., 1000., 1320.] {
            let g = super::geometry(width);
            let span = g.columns as f32 * (g.cover + g.gap_x) - g.gap_x;
            assert!((span - width).abs() < 0.01, "{width}: {span}");
        }
    }

    #[test]
    fn ledger_lengths_are_stable_and_bounded() {
        for i in 0..super::LEDGER {
            let a = super::hash01("shelf-mix", i);
            assert_eq!(a, super::hash01("shelf-mix", i));
            assert!((0. ..=1.).contains(&a));
        }
    }
}
