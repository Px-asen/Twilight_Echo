//! Echo shelves: the album, artist and folder pages in the language of the Echo home and song list.
//!
//! Each page opens on a stage of cover-tinted paper. On the left sit the page's name, its figures
//! counting up, the featured item and two actions. On the right is a composition for the kind:
//! for albums, a crate of sleeves with a record sliding out over a low sun and the cover printed
//! beside it as a halftone; for artists, an eclipse, the portrait ringed and its neighbours in
//! orbit; for folders, the open folder. Pointing at a card features it: the stage swaps its art and
//! the page takes on the cover's colours.
//!
//! Below sit the tools and the cards, drawn flat. A record rises out of an album's sleeve, a ring
//! draws itself around an artist, a folder opens. A new search, sort or genre blooms the cards in
//! from the top-left corner, and the A–Z rail carries a bead to the letter in view.
//!
//! Every id, focus handle and audit record of the classic grid is kept, so keyboard navigation,
//! locate and the probes keep working. Motion is derived from time during render, and frames are
//! only requested while something moves.

use super::catalog_table::control_raw;
use super::collection_grid::{Kind, css};
use super::echo_kit::*;
use super::focus::CurationFolderItem;
use super::song_echo::{Kit, STAGE_RADIUS, paint_disc, ring_clipped, solid_wash};
use super::song_list::{AZ_INDEX_BUCKETS, az_bucket_audit_id};
use super::{
    AlbumSummaryItem, ArtistProfileModel, CurationAction, LibraryTrackItem, LocalPagesAction, LocalPagesActions, LocalPagesView, folder_echo,
};
use gpui::prelude::*;
use gpui::{
    Anchor, AnyElement, App, Bounds, BoxShadow, ClickEvent, Context, Div, Entity, FocusHandle, FontWeight, Hsla, ObjectFit, Role,
    ScrollHandle, SharedString, Stateful, Window, anchored, canvas, deferred, div, fill, img, point, px, size,
};
use std::f32::consts::{PI, TAU};
use std::rc::Rc;
use std::time::{Duration, Instant};
use twilight_core::twilight_db::collection_view::Sort;
use twilight_theme::{BackgroundTextTone, ThemeIconSlot};
use twilight_ui::{ActiveLocaleState, BohrInput, ThemeIcon, UiLocale, l, resolve_image_source};

/// How long the featured sleeve or portrait crossfades when another item is featured.
const SWAP_SECS: f32 = 0.34;
/// Cards that bloom in when a listing appears; later cards are already in place.
const BLOOM_ITEMS: usize = 30;

/// One album, artist or folder as the shelf draws it.
#[derive(Clone, PartialEq)]
pub(super) struct Pick {
    pub(super) id: String,
    pub(super) title: String,
    /// The album's artist; empty for artists and folders.
    pub(super) sub: String,
    pub(super) year: Option<String>,
    pub(super) count: usize,
    /// An artist's albums, or a folder's minutes.
    pub(super) extra: usize,
    pub(super) cover: Option<String>,
}

impl Pick {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        id: String,
        title: String,
        sub: String,
        date: Option<&str>,
        count: usize,
        extra: usize,
        cover: Option<&str>,
    ) -> Self {
        let year = date
            .map(|d| d.trim().chars().take(4).collect::<String>())
            .filter(|y| y.len() == 4 && y.chars().all(|c| c.is_ascii_digit()));
        let cover = cover.map(str::trim).filter(|u| !u.is_empty()).map(str::to_owned);
        Self { id, title, sub, year, count, extra, cover }
    }

    fn album(a: &AlbumSummaryItem) -> Self {
        Self::new(a.id.clone(), a.title.clone(), a.artist.clone(), a.release_date.as_deref(), a.track_count, 0, a.cover_url.as_deref())
    }

    fn artist(a: &ArtistProfileModel) -> Self {
        Self::new(a.id.clone(), a.name.clone(), String::new(), None, a.track_count, a.album_count, a.cover_url.as_deref())
    }

    fn folder(f: &CurationFolderItem) -> Self {
        Self::new(
            f.path.clone(),
            f.name.clone(),
            String::new(),
            None,
            f.track_count,
            (f.duration_ms / 60_000) as usize,
            f.cover_url.as_deref(),
        )
    }
}

/// The items the grid lists, in its order: the database projection's rows, or the model's rows
/// after the search, exactly as the grid filters them.
struct Listing<'a> {
    kind: Kind,
    albums: &'a [AlbumSummaryItem],
    artists: &'a [ArtistProfileModel],
    folders: &'a [CurationFolderItem],
    order: Option<Vec<usize>>,
}

impl<'a> Listing<'a> {
    fn of(view: &'a LocalPagesView, kind: Kind) -> Self {
        let projection = (kind != Kind::Folders).then(|| view.grid_projection(kind == Kind::Albums)).flatten();
        let albums = projection.map_or(view.model.albums.as_slice(), |m| m.albums.as_slice());
        let artists = projection.map_or(view.model.artists.as_slice(), |m| m.artists.as_slice());
        let folders = view.model.curation.folders.as_slice();
        let query = view.model.search_query.trim().to_lowercase();
        let order = (projection.is_none() && !query.is_empty() && kind != Kind::Folders).then(|| match kind {
            Kind::Albums => (0..albums.len())
                .filter(|&i| albums[i].title.to_lowercase().contains(&query) || albums[i].artist.to_lowercase().contains(&query))
                .collect(),
            _ => (0..artists.len()).filter(|&i| artists[i].name.to_lowercase().contains(&query)).collect(),
        });
        Self { kind, albums, artists, folders, order }
    }

    fn len(&self) -> usize {
        match &self.order {
            Some(order) => order.len(),
            None => match self.kind {
                Kind::Albums => self.albums.len(),
                Kind::Artists => self.artists.len(),
                Kind::Folders => self.folders.len(),
            },
        }
    }

    fn raw(&self, i: usize) -> usize {
        self.order.as_ref().map_or(i, |o| o[i])
    }

    fn id(&self, i: usize) -> &str {
        let r = self.raw(i);
        match self.kind {
            Kind::Albums => &self.albums[r].id,
            Kind::Artists => &self.artists[r].id,
            Kind::Folders => &self.folders[r].path,
        }
    }

    fn pick(&self, i: usize) -> Pick {
        let r = self.raw(i);
        match self.kind {
            Kind::Albums => Pick::album(&self.albums[r]),
            Kind::Artists => Pick::artist(&self.artists[r]),
            Kind::Folders => Pick::folder(&self.folders[r]),
        }
    }

    fn position(&self, id: &str) -> Option<usize> {
        (0..self.len()).find(|&i| self.id(i) == id)
    }

    /// The item a track belongs to: its album, or its artist.
    fn holding(&self, t: &LibraryTrackItem) -> Option<usize> {
        (0..self.len()).find(|&i| {
            let r = self.raw(i);
            match self.kind {
                Kind::Albums => {
                    let a = &self.albums[r];
                    !t.album.is_empty()
                        && a.title == t.album
                        && (a.compilation
                            || a.artist == t.artist
                            || (!a.artist.is_empty()
                                && !t.artist.is_empty()
                                && (a.artist.contains(&t.artist) || t.artist.contains(&a.artist))))
                }
                Kind::Artists => {
                    let a = &self.artists[r];
                    t.local_artist_links.iter().any(|(key, name)| key == &a.id || name == &a.name) || a.name == t.artist
                }
                Kind::Folders => false,
            }
        })
    }
}

/// When the current listing started showing, so a new search blooms its cards again.
struct Run {
    key: String,
    at: Instant,
    delay: f32,
}

/// The featured item and the one it replaced, for the stage's crossfade.
struct Swap {
    cur: Option<Pick>,
    prev: Option<Pick>,
    at: Instant,
}

/// The stage record's turn; it spins up when the featured item plays and coasts to a stop.
struct Spin {
    angle: f32,
    speed: f32,
    at: Instant,
}

#[derive(Default)]
struct Menus {
    sort: bool,
    genres: bool,
}

/// The mark a pill carries: a trailing arrow, or a leading shuffle, plus or tray.
#[derive(Clone, Copy)]
pub(super) enum Mark {
    Arrow,
    Shuffle,
    Plus,
    Import,
}

/// Cards move over the wallpaper. Neither the ink nor its backing should
/// change as a label crosses a bright patch or re-enters the virtual grid.
#[derive(Clone, Copy)]
struct LabelColors {
    ink: Hsla,
    meta: Hsla,
    backing: Hsla,
}

impl LabelColors {
    fn new(tone: BackgroundTextTone, dark: bool) -> Self {
        let light_ink = match tone {
            BackgroundTextTone::Theme => dark,
            BackgroundTextTone::Light => true,
            BackgroundTextTone::Dark => false,
        };
        let navy = hex(0x0b101c);
        let (ink, backing) = if light_ink {
            (Hsla::white(), navy.opacity(0.68))
        } else {
            (navy, Hsla::white().opacity(0.60))
        };
        Self { ink, meta: ink.opacity(0.92), backing }
    }
}

/// Everything the header and the grid share for one frame: colours, motion and the featured item.
pub(super) struct Shelf {
    pub(super) kind: Kind,
    pub(super) motion: Mo,
    k: Kit,
    tn: Tone,
    label: Option<LabelColors>,
    locale: UiLocale,
    /// The card last pointed at, which the stage features until the listing changes.
    preview: Entity<Option<Pick>>,
    featured: Option<Pick>,
    /// The featured item holds the track that is loaded.
    is_current: bool,
    /// The featured item holds the most recent track.
    is_hero: bool,
    /// The item holding the loaded track.
    held: Option<String>,
    playing: bool,
    /// The next items after the featured one, for the crate and the orbit.
    crate_: Vec<Pick>,
    /// The item the featured one replaced, and seconds since.
    swap: (Option<Pick>, f32),
    /// The halftone being printed: the previous screen, the current one and the morph.
    screens: (Option<Rc<Screen>>, Option<Rc<Screen>>, f32),
    /// Seconds since the listing changed, and the delay before its cards bloom.
    run: (f32, f32),
    total: usize,
}

impl Shelf {
    pub(super) fn new(view: &LocalPagesView, kind: Kind, w: &mut Window, cx: &mut App) -> Self {
        let locale = ActiveLocaleState::current(cx);
        let k = Kit::new(w, cx);
        let motion = Mo::entrance(
            format!("shelf-entrance-{kind:?}"),
            view.catalog_motion_ms > 120 && view.home_visual_frame.is_none(),
            w,
            cx,
        );
        let listing = Listing::of(view, kind);
        let total = listing.len();

        // The listing's bloom restarts, and the stage returns to its default, whenever what it
        // lists changes.
        let projection = (kind != Kind::Folders).then(|| view.grid_projection(kind == Kind::Albums)).flatten();
        let key = format!(
            "{kind:?}:{}:{}",
            view.model.search_query.trim(),
            projection.map(|m| format!("{}:{:?}", m.state.sort.key(), m.state.genre)).unwrap_or_default()
        );
        let preview = w.use_keyed_state(format!("shelf-preview-{kind:?}"), cx, |_, _| None::<Pick>);
        let run_state = {
            let key = key.clone();
            w.use_keyed_state(format!("shelf-run-{kind:?}"), cx, move |_, _| Run { key, at: Instant::now(), delay: 0.38 })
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
        if reset {
            preview.update(cx, |p, _| *p = None);
        }
        let run_t = if motion.on { run_t } else { 100. };
        if run_t < run_delay + 2.2 {
            motion.want.set(true);
        }

        // What the stage features: the card last pointed at, else the item holding the loaded or
        // most recent track, else the first one.
        let hero = view.model.featured_track();
        let loaded = view.model.active_track_id.as_deref();
        let current = hero.filter(|t| loaded == Some(t.id.as_str()));
        let held_at = current.and_then(|t| listing.holding(t));
        let held = held_at.map(|i| listing.id(i).to_owned());
        let playing = view.model.playback.is_playing && current.is_some();
        let chosen_at = preview.read(cx).as_ref().and_then(|p| listing.position(&p.id));
        let hero_at = match chosen_at {
            Some(_) => None,
            None => held_at.or_else(|| hero.and_then(|t| listing.holding(t))),
        };
        let featured_at = chosen_at.or(hero_at).or((total > 0).then_some(0));
        let visible_pick = |i| {
            let mut pick = listing.pick(i);
            pick.cover = view.collection_cover(kind, &pick.id, pick.cover.as_deref());
            pick
        };
        let featured = featured_at.map(visible_pick);
        let is_current = featured.as_ref().is_some_and(|f| held.as_deref() == Some(f.id.as_str()));
        let is_hero = chosen_at.is_none() && hero_at.is_some() && !is_current;
        let crate_ = featured_at
            .map(|f| (1..=3.min(total.saturating_sub(1))).map(|j| visible_pick((f + j) % total)).collect())
            .unwrap_or_default();

        let url = featured.as_ref().and_then(|p| p.cover.clone());
        let (tn, screens) = cover_tone(&format!("{kind:?}"), url.as_deref(), &k, &motion, w, cx);

        let swap_state = {
            let cur = featured.clone();
            w.use_keyed_state(format!("shelf-swap-{kind:?}"), cx, move |_, _| Swap {
                cur,
                prev: None,
                at: Instant::now().checked_sub(Duration::from_secs(10)).unwrap_or_else(Instant::now),
            })
        };
        let swap = swap_state.update(cx, |s, _| {
            if s.cur.as_ref().map(|p| p.id.as_str()) != featured.as_ref().map(|p| p.id.as_str()) {
                s.prev = s.cur.take();
                s.cur = featured.clone();
                s.at = Instant::now();
            } else if s.cur != featured {
                s.cur = featured.clone();
            }
            let t = s.at.elapsed().as_secs_f32();
            (s.prev.clone().filter(|_| t < 2.), if motion.on { t } else { 100. })
        });
        if swap.1 < 1.2 {
            motion.want.set(true);
        }

        Self {
            kind,
            motion,
            k,
            tn,
            label: twilight_ui::ActiveThemeState::nova_wallpaper(w, cx)
                .map(|wall| LabelColors::new(wall.effect.text_tone, k.dark)),
            locale,
            preview,
            featured,
            is_current,
            is_hero,
            held,
            playing,
            crate_,
            swap,
            screens,
            run: (run_t, run_delay),
            total,
        }
    }

    fn open_action(&self, p: &Pick) -> LocalPagesAction {
        match self.kind {
            Kind::Albums => LocalPagesAction::OpenAlbum(p.id.clone()),
            Kind::Artists => LocalPagesAction::OpenArtist(p.id.clone()),
            Kind::Folders => LocalPagesAction::Curation(CurationAction::OpenFolder(Some(p.id.clone()))),
        }
    }

    /// The words under a title: an album's artist and year, an artist's albums and songs, a
    /// folder's songs and length.
    fn meta(&self, p: &Pick) -> String {
        let locale = self.locale;
        let songs = songs_words(p.count, locale);
        match self.kind {
            Kind::Albums => [Some(p.sub.clone()).filter(|s| !s.is_empty()), p.year.clone()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · "),
            Kind::Artists if p.extra > 0 => {
                let albums = if locale.is_en() {
                    format!("{} {}", p.extra, if p.extra == 1 { "album" } else { "albums" })
                } else {
                    format!("{} 张专辑", p.extra)
                };
                format!("{albums} · {songs}")
            }
            Kind::Artists => songs,
            Kind::Folders if p.extra > 0 => format!("{songs} · {}", duration_words(p.extra as f64, locale.is_en())),
            Kind::Folders => songs,
        }
    }

    fn spin(&self, lit: bool, w: &mut Window, cx: &mut App) -> (f32, f32) {
        // The turn is ambient: paced by the look, and coasting to a stop when ambient motion is off.
        let target = if lit && twilight_ui::nova::ambient() { 1. } else { 0. };
        let pace = twilight_ui::nova::pace();
        let state = w.use_keyed_state(format!("shelf-spin-{:?}", self.kind), cx, |_, _| Spin {
            angle: -0.6,
            speed: target,
            at: Instant::now(),
        });
        let on = self.motion.on;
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
            s.angle = (s.angle + s.speed * 2.3 * pace * dt).rem_euclid(TAU);
            (s.angle, s.speed)
        });
        if on && (speed > 0.001 || target > 0.) {
            self.motion.want.set(true);
        }
        (angle, speed)
    }

    // -----------------------------------------------------------------------------------------
    // Header: the stage and the tools
    // -----------------------------------------------------------------------------------------

    pub(super) fn toolbar(
        &self,
        view: &LocalPagesView,
        search: FocusHandle,
        w: &mut Window,
        cx: &mut Context<LocalPagesView>,
    ) -> AnyElement {
        let cw = if view.collection_grid_state.width > 0. {
            view.collection_grid_state.width
        } else {
            w.viewport_size().width.as_f32() - 104.
        };
        let stage = self.stage(view, cw, w, cx);
        let tools = self.tools(view, cw, search, w, cx);
        let weak = cx.entity().downgrade();
        self.motion.schedule(w);
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(26.))
            .pb(px(30.))
            .child(stage)
            .child(tools)
            .on_children_prepainted(move |b, _, cx| {
                twilight_ui::audit::record("collection-header".into(), b.clone(), cx);
                if let (Some(first), Some(last)) = (b.first(), b.last()) {
                    let _ = weak.update(cx, |v, _| {
                        v.collection_grid_state.header_height = (last.bottom() - first.top()).as_f32() + 30.
                    });
                }
            })
            .into_any_element()
    }

    fn figures(&self, view: &LocalPagesView) -> Vec<(f64, &'static str, bool)> {
        let m = &view.model;
        let locale = self.locale;
        let mut figs = Vec::new();
        match self.kind {
            Kind::Albums => {
                figs.push((self.total as f64, l(locale, "张专辑", "albums"), false));
                if !m.artists.is_empty() {
                    figs.push((m.artists.len() as f64, l(locale, "位艺术家", "artists"), false));
                }
                let genres = view.grid_projection(true).map_or(m.genres.len(), |p| p.genres.len());
                if genres > 0 {
                    figs.push((genres as f64, l(locale, "种流派", "genres"), false));
                }
            }
            Kind::Artists => {
                figs.push((self.total as f64, l(locale, "位艺术家", "artists"), false));
                if !m.albums.is_empty() {
                    figs.push((m.albums.len() as f64, l(locale, "张专辑", "albums"), false));
                }
                if m.total_library_tracks > 0 {
                    figs.push((m.total_library_tracks as f64, l(locale, "首歌曲", "songs"), false));
                }
            }
            Kind::Folders => {
                let folders = &m.curation.folders;
                figs.push((folders.len() as f64, l(locale, "个文件夹", "folders"), false));
                let songs: usize = folders.iter().map(|f| f.track_count).sum();
                if songs > 0 {
                    figs.push((songs as f64, l(locale, "首歌曲", "songs"), false));
                }
                let minutes = folders.iter().map(|f| f.duration_ms).sum::<u64>() as f64 / 60_000.;
                if minutes >= 1. {
                    figs.push((minutes, "", true));
                }
            }
        }
        figs
    }

    fn stage(&self, view: &LocalPagesView, cw: f32, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn, locale) = (self.k, self.tn, self.locale);
        let mo = &self.motion;
        let b = mo.beat(Some(mo.enter));
        let en = locale.is_en();
        let narrow = cw < 600.;
        let pad = if cw < 760. { 28. } else { 40. };
        let s = (cw * 0.15).clamp(148., 188.);
        let stage_h = s.max(184.) + pad * 2.;
        let full = cw >= 900.;
        let set = tn.set();
        let swap_t = self.swap.1;

        // Where the art begins decides how much room the words get.
        let sleeve_x = cw - pad - s * 1.46 - 6.;
        let d = s * 1.02;
        let pcx = cw - pad - s * 0.98;
        let orbit_r = d / 2. + s * 0.42;
        let sd = s * 0.27;
        let folder_h = (stage_h - 44.).min((cw - pad * 2. - 360.) / 2.35).max(96.);
        let art_left = match self.kind {
            Kind::Albums => sleeve_x - if full { s * 0.52 } else { s * 0.1 },
            Kind::Artists => pcx - if full { orbit_r + sd / 2. + 8. } else { d / 2. + 30. },
            Kind::Folders => cw - pad * 0.3 - folder_h * 2.35,
        };
        let text_w = if narrow { cw - pad * 2. } else { (art_left - pad - 36.).clamp(220., 440.) };

        // Words: the title, the shelf in figures, the featured item and the two main actions.
        let mut figs = self.figures(view);
        let fig_px = twilight_ui::nova::title(22.);
        if !narrow {
            let width = |(value, unit, is_time): &(f64, &'static str, bool)| {
                let (num, unit) = if *is_time { time_parts(*value, *value, en) } else { (grouped(value.round() as u64), *unit) };
                let unit_w: f32 = unit.chars().map(|c| if c.is_ascii() { 7.2 } else { 13. }).sum();
                9. + 8. + num.chars().count() as f32 * 12.8 * fig_px / 22. + 8. + unit_w
            };
            while figs.len() > 1 && figs.iter().map(width).sum::<f32>() + 22. * (figs.len() - 1) as f32 > text_w {
                figs.pop();
            }
        }
        let title = match self.kind {
            Kind::Albums => l(locale, "专辑", "Albums"),
            Kind::Artists => l(locale, "艺术家", "Artists"),
            Kind::Folders => l(locale, "文件夹", "Folders"),
        };
        let ts = twilight_ui::nova::title(if narrow { 34. } else { 44. });
        let head = rise(
            hei(ts, FontWeight::BOLD).line_height(px((ts * 1.15).round())).text_color(k.ink).child(title),
            b.out(0.08, 0.9),
            22.,
        );
        let mut fig_row = div().mt(px(14.)).flex().flex_wrap().items_center().gap_x(px(22.)).gap_y(px(8.));
        for (i, (value, unit, is_time)) in figs.iter().enumerate() {
            let ck = b.out(0.22 + i as f32 * 0.07, 1.5) as f64;
            // After the entrance a figure rolls to its new value, so a search counts down.
            let live = glide(format!("shelf-fig-{:?}-{i}", self.kind), *value as f32, 0.9, mo, w, cx) as f64;
            let shown = live * ck;
            let (num, unit) = if *is_time { time_parts(*value, shown, en) } else { (grouped(shown.round() as u64), *unit) };
            let cell = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(posed(glyph(i, set[i % 3].0, 9.), back(b.lin(0.24 + i as f32 * 0.07, 0.6)).max(0.01), 0., 0.))
                .child(figure(fig_px, FontWeight::SEMIBOLD).text_color(k.ink).child(num))
                .child(hei(13., FontWeight::MEDIUM).text_color(k.mute).child(unit));
            fig_row = fig_row.child(rise(cell, b.out(0.16 + i as f32 * 0.07, 0.9), 14.));
        }
        let featured_line = self.featured.as_ref().map(|p| {
            let status = if self.is_current {
                Some(if self.playing { l(locale, "正在播放", "Now playing") } else { l(locale, "已暂停", "Paused") })
            } else if self.is_hero {
                Some(l(locale, "最近播放", "Recently played"))
            } else {
                None
            };
            let mark = glyph(0, if self.is_current { tn.accent } else { tn.a }, 8.);
            let meta = self.meta(p);
            // A newly featured item settles in under the old one's place.
            let sk = 0.35 + 0.65 * expo((swap_t / 0.5).min(1.));
            let line = div()
                .flex()
                .items_center()
                .gap(px(10.))
                .min_w_0()
                .child(mark)
                .when_some(status, |d, s| d.child(hei(13., FontWeight::SEMIBOLD).flex_shrink_0().text_color(tn.accent).child(s)))
                .child(hei(13., FontWeight::SEMIBOLD).min_w_0().truncate().text_color(k.ink).child(p.title.clone()))
                .when(!meta.is_empty(), |d| {
                    d.child(hei(13., FontWeight::MEDIUM).flex_shrink_0().max_w(px(180.)).truncate().text_color(k.mute).child(format!("· {meta}")))
                });
            rise(line, b.out(0.34, 0.9).min(sk), 10.)
        });
        let open_label = match self.kind {
            Kind::Albums => l(locale, "打开专辑", "Open Album"),
            Kind::Artists => l(locale, "查看艺术家", "View Artist"),
            Kind::Folders => l(locale, "打开文件夹", "Open Folder"),
        };
        let open = self.featured.as_ref().map(|p| self.open_action(p));
        let second = match self.kind {
            Kind::Folders => self.pill(
                "shelf-import",
                l(locale, "导入音乐", "Import Music"),
                false,
                (!view.appearance_preview).then_some(LocalPagesAction::Curation(CurationAction::OpenImportDialog)),
                Mark::Plus,
                view,
                w,
                cx,
            ),
            _ => self.pill(
                "shelf-shuffle",
                l(locale, "随机播放", "Shuffle"),
                false,
                (self.total > 0).then_some(LocalPagesAction::ShuffleAllTracks),
                Mark::Shuffle,
                view,
                w,
                cx,
            ),
        };
        let pills = rise(
            div()
                .mt(px(16.))
                .flex()
                .flex_wrap()
                .gap(px(10.))
                .child(self.pill("shelf-open", open_label, true, open, Mark::Arrow, view, w, cx))
                .child(second),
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
                .on_children_prepainted(record("shelf-stage"))
                .child(words_top)
                .child(words_bottom);
            return rise(panel, b.out(0., 0.8), 18.);
        }

        let art = match self.kind {
            Kind::Albums => {
                let band_end = sleeve_x - if full { s * 0.52 } else { s * 0.1 } - 18.;
                let band_start = (pad + text_w + 28.).max(band_end - 380.);
                let band = (band_end - band_start >= 90.).then_some((band_start, band_end));
                self.album_art(view, cw, s, pad, stage_h, full, band, w, cx)
            }
            Kind::Artists => self.artist_art(view, cw, s, pad, stage_h, full, w, cx),
            Kind::Folders => self.folder_art(view, pad, stage_h, folder_h, w, cx),
        };
        let panel = div()
            .relative()
            .w_full()
            .h(px(stage_h))
            .rounded(twilight_ui::nova::rad(STAGE_RADIUS))
            .bg(tn.paper)
            .overflow_hidden()
            .on_children_prepainted(record("shelf-stage"))
            .children(art)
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

    /// Albums: the featured sleeve at the front of a crate, its record sliding out over a low sun,
    /// and the cover printed beside the crate as a halftone.
    #[allow(clippy::too_many_arguments)]
    fn album_art(
        &self,
        view: &LocalPagesView,
        cw: f32,
        s: f32,
        pad: f32,
        stage_h: f32,
        full: bool,
        band: Option<(f32, f32)>,
        w: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let (k, tn, kind) = (self.k, self.tn, self.kind);
        let mo = &self.motion;
        let b = mo.beat(Some(mo.enter));
        let swap_t = self.swap.1;
        let sleeve_x = cw - pad - s * 1.46 - 6.;
        let sleeve_y = (stage_h - s) / 2.;
        let lit = self.is_current && self.playing;
        let (angle, speed) = self.spin(lit, w, cx);
        let (sv_state, sv_hv) = hover(format!("shelf-hv-sleeve-{kind:?}"), mo, w, cx);
        let slide = glide(format!("shelf-slide-{kind:?}"), if lit { 1. } else { 0. }, 0.9, mo, w, cx).max(sv_hv * 0.75);
        // A newly featured album pulls its record back in before it slides out again.
        let dip = glide(format!("shelf-dip-{kind:?}"), if swap_t < 0.2 { 0. } else { 1. }, 0.38, mo, w, cx);
        let disc_k = if self.featured.is_some() { b.out(0.6, 1.2) } else { 0. };
        let dr = s * 0.46;
        let dcx = sleeve_x + s / 2. + s * (0.1 + (0.2 + 0.2 * slide) * disc_k * dip);
        let dcy = sleeve_y + s / 2.;
        let sun_k = b.out(0.2, 1.4);
        let sun_r = s * 0.82 * (1. + 0.015 * (mo.loop_clock() * 1.3).sin() * speed);
        let sun_cx = sleeve_x + s * 0.62;
        let sun_col = mix(tn.paper, tn.c, if k.dark { 0.42 } else { 0.72 });
        let ripples: Vec<(f32, f32)> = if speed > 0.01 && mo.on {
            (0..3)
                .map(|i| {
                    let ph = (mo.loop_clock() * 0.26 + i as f32 / 3.).fract();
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
        let clip_left = sleeve_x - s * 0.6;
        let screens = self.screens.clone();
        let ink = mix(tn.paper, tn.a, if k.dark { 0.5 } else { 0.56 });
        let band_k = b.out(0.28, 1.6);
        let dark = k.dark;
        let art = canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                let o = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
                if let Some((x0, x1)) = band {
                    print_band(w, o, x0, x1, stage_h, &screens, band_k, dark, ink);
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
        let mut out = vec![art.into_any_element()];

        // The crate: the next albums stand behind the featured one, each a step smaller and
        // paler. Clicking one brings it to the front.
        if full {
            let shift = expo((swap_t / 0.55).min(1.));
            for (i, p) in self.crate_.iter().take(2).enumerate().rev() {
                let n = (i + 1) as f32;
                let side = s * (1. - 0.14 * n);
                let x = sleeve_x - s * 0.26 * n;
                let y = (stage_h - side) / 2.;
                let radius = (side * 0.065).min(12.);
                let (st, hv) = hover(format!("shelf-hv-crate-{kind:?}-{i}"), mo, w, cx);
                let pop = back(b.lin(0.2 + n * 0.08, 0.8));
                let preview = self.preview.clone();
                let pick = p.clone();
                let sleeve = div()
                    .id(SharedString::from(format!("shelf-crate-{i}")))
                    .relative()
                    .size(px(side))
                    .rounded(px(radius))
                    .cursor_pointer()
                    .role(Role::Button)
                    .aria_label(p.title.clone())
                    .on_hover(track_hover(&st))
                    .on_click(move |_, w, cx| {
                        preview.update(cx, |v, _| *v = Some(pick.clone()));
                        w.refresh();
                    })
                    .child(folder_echo::jacket(&p.title, p.cover.as_deref(), side, k.dark))
                    .child(div().absolute().inset_0().rounded(px(radius)).bg(tn.paper.opacity(0.2 * n * (1. - hv))));
                out.push(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .size(px(side))
                        .child(posed(
                            sleeve.opacity(b.out(0.16 + n * 0.08, 0.5)),
                            pop.max(0.01) * (1. + 0.03 * hv),
                            s * 0.12 * (1. - shift),
                            -8. * hv,
                        ))
                        .into_any_element(),
                );
            }
        }

        if let Some(p) = &self.featured {
            let sleeve_k = back(b.lin(0.14, 0.85));
            let sleeve_o = b.out(0.12, 0.5);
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
            let action = self.open_action(p);
            let mut sleeve = div()
                .id("shelf-sleeve")
                .relative()
                .size(px(s))
                .rounded(px(radius))
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(p.title.clone())
                .on_hover(track_hover(&sv_state))
                .on_click(move |_, _, _| act.dispatch(&action))
                .child(folder_echo::jacket(&p.title, p.cover.as_deref(), s, k.dark));
            if let Some((prev, alpha)) = fade {
                sleeve = sleeve.child(
                    div().absolute().inset_0().opacity(alpha).child(folder_echo::jacket(&prev.title, prev.cover.as_deref(), s, k.dark)),
                );
            }
            sleeve = sleeve
                .child(div().absolute().inset_0().rounded(px(radius)).bg(hex(0x000000).opacity(0.16 * sv_hv)))
                .child(posed(button.opacity(sv_hv), 0.7 + 0.3 * sv_hv, 0., 0.));
            out.push(
                div()
                    .absolute()
                    .left(px(sleeve_x))
                    .top(px(sleeve_y))
                    .size(px(s))
                    .child(posed(
                        sleeve.opacity(sleeve_o),
                        sleeve_k.max(0.01) * (1. + 0.025 * sv_hv),
                        0.,
                        18. * (1. - sleeve_o) - 3. * sv_hv,
                    ))
                    .into_any_element(),
            );
        }
        out
    }

    /// Artists: the portrait before a low eclipse, ringed by orbits that carry the next artists.
    #[allow(clippy::too_many_arguments)]
    fn artist_art(
        &self,
        view: &LocalPagesView,
        cw: f32,
        s: f32,
        pad: f32,
        stage_h: f32,
        full: bool,
        w: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let (k, tn, kind) = (self.k, self.tn, self.kind);
        let mo = &self.motion;
        let b = mo.beat(Some(mo.enter));
        let swap_t = self.swap.1;
        let d = s * 1.02;
        let pcx = cw - pad - s * 0.98;
        let pcy = stage_h / 2.;
        let orbit_r = d / 2. + s * 0.42;
        let sd = s * 0.27;
        let lit = self.is_current && self.playing;
        let (_, speed) = self.spin(lit, w, cx);
        let (pv_state, pv) = hover(format!("shelf-hv-portrait-{kind:?}"), mo, w, cx);
        let sun_k = b.out(0.2, 1.4);
        let sun_col = mix(tn.paper, tn.c, if k.dark { 0.42 } else { 0.72 });
        let ecl = (
            pcx + d * 0.18,
            pcy + d * 0.12 + (1. - sun_k) * s * 0.6,
            d * 0.56 * (1. + 0.02 * (mo.loop_clock() * 1.1).sin() * speed),
        );
        let rings: Vec<(f32, f32)> = (0..5)
            .map(|i| {
                let rk = b.out(0.3 + i as f32 * 0.07, 1.0);
                let r = d / 2. + (i + 1) as f32 * (orbit_r - d / 2.) / 5.;
                (r * (0.9 + 0.1 * rk), (0.32 - i as f32 * 0.045) * rk)
            })
            .collect();
        // A wave rolls out from the portrait when another artist is featured.
        let wave = (swap_t < 1.1).then(|| (d / 2. + 4. + expo(swap_t / 1.1) * s * 0.95, (1. - swap_t / 1.1).powf(1.4) * 0.6));
        let ripples: Vec<(f32, f32)> = if speed > 0.01 && mo.on {
            (0..3)
                .map(|i| {
                    let ph = (mo.loop_clock() * 0.26 + i as f32 / 3.).fract();
                    (d / 2. + 6. + ph * s * 0.85, (1. - ph).powf(1.6) * 0.5 * speed)
                })
                .collect()
        } else {
            Vec::new()
        };
        let sweep = cubic_io(pv);
        let held = if self.is_current { 1. } else { 0. };
        let orbit_angle = if lit { mo.loop_clock() * 1.4 } else { -PI / 2. };
        let (accent, ring_col) = (tn.accent, tn.a);
        let has_featured = self.featured.is_some();
        let art = canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                let o = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
                let keep = |x: f32, y: f32| x >= 0. && x <= cw && y >= 0. && y <= stage_h && clear_of_corners(x, y, 1., cw, stage_h, STAGE_RADIUS);
                if sun_k > 0.001 && has_featured {
                    let mut disc = circle_pts(ecl.0, ecl.1, ecl.2, 160);
                    disc.retain(|p| p.1 <= stage_h + 1.);
                    fill_polys(w, o, &[disc], sun_col);
                }
                for (r, alpha) in &rings {
                    if *alpha > 0.002 {
                        ring_clipped(w, o, (pcx, pcy), *r, 1.2, ring_col.opacity(*alpha), &keep);
                    }
                }
                if let Some((r, alpha)) = wave {
                    ring_clipped(w, o, (pcx, pcy), r, 1.8, accent.opacity(alpha), &keep);
                }
                for (r, alpha) in &ripples {
                    ring_clipped(w, o, (pcx, pcy), *r, 1.6, ring_col.opacity(*alpha), &keep);
                }
                let ring = sweep.max(held);
                if ring > 0.002 && has_featured {
                    let rr = d / 2. + 8.;
                    stroke_line(w, o, &arc_pts(pcx, pcy, rr, -PI / 2., -PI / 2. + TAU * ring), false, 2.2, accent);
                    if held > 0. {
                        dot(w, o, (pcx + rr * orbit_angle.cos(), pcy + rr * orbit_angle.sin()), 4.5, accent);
                    }
                }
            },
        )
        .absolute()
        .left_0()
        .top_0()
        .w(px(cw))
        .h(px(stage_h));
        let mut out = vec![art.into_any_element()];

        if full {
            let regroup = 0.55 + 0.45 * back((swap_t / 0.6).min(1.));
            for (j, p) in self.crate_.iter().take(3).enumerate() {
                let drift = if lit { 0.05 * (mo.loop_clock() * 0.6 + j as f32 * 1.7).sin() } else { 0. };
                let a = PI * (0.82 + j as f32 * 0.18) + drift;
                let (x, y) = (pcx + orbit_r * a.cos(), pcy + orbit_r * a.sin());
                let (st, hv) = hover(format!("shelf-hv-orbit-{kind:?}-{j}"), mo, w, cx);
                let pop = back(b.lin(0.5 + j as f32 * 0.08, 0.7));
                let preview = self.preview.clone();
                let pick = p.clone();
                let moon = div()
                    .id(SharedString::from(format!("shelf-orbit-{j}")))
                    .size(px(sd))
                    .rounded_full()
                    .cursor_pointer()
                    .role(Role::Button)
                    .aria_label(p.title.clone())
                    .on_hover(track_hover(&st))
                    .on_click(move |_, w, cx| {
                        preview.update(cx, |v, _| *v = Some(pick.clone()));
                        w.refresh();
                    })
                    .child(portrait(&p.title, p.cover.as_deref(), sd, k.dark));
                out.push(
                    div()
                        .absolute()
                        .left(px(x - sd / 2.))
                        .top(px(y - sd / 2.))
                        .size(px(sd))
                        .child(posed(moon, (pop * regroup).max(0.01) * (1. + 0.14 * hv), 0., 0.))
                        .into_any_element(),
                );
            }
        }

        if let Some(p) = &self.featured {
            let pk = back(b.lin(0.14, 0.85));
            let po = b.out(0.12, 0.5);
            let fade = self.swap.0.as_ref().filter(|_| swap_t < SWAP_SECS).map(|prev| (prev, 1. - cubic_io(swap_t / SWAP_SECS)));
            let button = div()
                .absolute()
                .left(px(d / 2. - 28.))
                .top(px(d / 2. - 28.))
                .size(px(56.))
                .rounded_full()
                .bg(tn.accent)
                .flex()
                .items_center()
                .justify_center()
                .child(arrow(tn.on_accent, 1.8).w(px(18.)).h(px(12.)));
            let act = view.actions.clone();
            let action = self.open_action(p);
            let mut face = div()
                .id("shelf-portrait")
                .relative()
                .size(px(d))
                .rounded_full()
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(p.title.clone())
                .on_hover(track_hover(&pv_state))
                .on_click(move |_, _, _| act.dispatch(&action))
                .child(portrait(&p.title, p.cover.as_deref(), d, k.dark));
            if let Some((prev, alpha)) = fade {
                face = face.child(div().absolute().inset_0().opacity(alpha).child(portrait(&prev.title, prev.cover.as_deref(), d, k.dark)));
            }
            face = face
                .child(div().absolute().inset_0().rounded_full().bg(hex(0x000000).opacity(0.16 * pv)))
                .child(posed(button.opacity(pv), 0.7 + 0.3 * pv, 0., 0.));
            out.push(
                div()
                    .absolute()
                    .left(px(pcx - d / 2.))
                    .top(px(pcy - d / 2.))
                    .size(px(d))
                    .child(posed(face.opacity(po), pk.max(0.01) * (1. + 0.025 * pv), 0., 16. * (1. - po)))
                    .into_any_element(),
            );
        }
        out
    }

    /// Folders: the featured folder, open over its halftone ramp and sun.
    fn folder_art(&self, view: &LocalPagesView, pad: f32, stage_h: f32, h: f32, w: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        let mo = &self.motion;
        let b = mo.beat(Some(mo.enter));
        let (state, hv) = hover("shelf-hv-folder-art", mo, w, cx);
        // A newly featured folder opens for a moment as it arrives.
        let pop = 1. - expo((self.swap.1 / 0.7).min(1.));
        let open = if mo.on { hv.max(pop * 0.7) } else { 0. };
        let (title, url) = self.featured.as_ref().map(|p| (p.title.as_str(), p.cover.as_deref())).unwrap_or(("", None));
        let art = folder_echo::stage_art(h, url, title, b.out(0.05, 0.72), open, mo, w, cx);
        let action = self.featured.as_ref().map(|p| self.open_action(p));
        let act = view.actions.clone();
        let el = div()
            .id("shelf-folder-art")
            .absolute()
            .right(px(pad * 0.3))
            .top(px((stage_h - h) / 2.))
            .on_hover(track_hover(&state))
            .when_some(action, |d, action| {
                d.cursor_pointer().role(Role::Button).aria_label(title.to_owned()).on_click(move |_, _, _| act.dispatch(&action))
            })
            .child(art);
        vec![el.into_any_element()]
    }

    #[allow(clippy::too_many_arguments)]
    fn pill(
        &self,
        id: &'static str,
        label: &'static str,
        primary: bool,
        action: Option<LocalPagesAction>,
        mark: Mark,
        view: &LocalPagesView,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        action_pill(id, label, primary, action, mark, self.tn, &self.motion, &view.actions, w, cx)
    }

    /// Search, then sort and genre for albums and artists, then refresh.
    fn tools(&self, view: &LocalPagesView, cw: f32, search: FocusHandle, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn, locale, kind) = (self.k, self.tn, self.locale, self.kind);
        let mo = &self.motion;
        let b = mo.beat(Some(mo.enter));
        let narrow = cw < 760.;
        let focused = search.is_focused(w);
        let fk = glide(format!("shelf-search-focus-{kind:?}"), if focused { 1. } else { 0. }, 0.3, mo, w, cx);
        let act = view.actions.clone();
        let placeholder = match kind {
            Kind::Albums => l(locale, "搜索专辑或艺术家", "Search albums or artists"),
            Kind::Artists => l(locale, "搜索艺术家", "Search artists"),
            Kind::Folders => l(locale, "搜索文件夹", "Search folders"),
        };
        let field = div()
            .h(px(46.))
            .flex_1()
            .min_w(px(200.))
            .when(!narrow, |d| d.max_w(px(480.)))
            .pl(px(18.))
            .pr(px(14.))
            .flex()
            .items_center()
            .rounded_full()
            .bg(mix(k.field, k.lift, fk))
            .border_1()
            .border_color(mix(k.hair, tn.accent.opacity(0.55), fk))
            .child(
                div().on_children_prepainted(record("collection-search-input")).flex_1().min_w_0().child(
                    BohrInput::new("sl-search", view.model.search_query.clone())
                        .font_size(14.)
                        .prefix_icon(ThemeIconSlot::LibrarySearch)
                        .clearable(true)
                        .h(px(44.))
                        .px(px(0.))
                        .bg(gpui::transparent_black())
                        .border_0()
                        .rounded_none()
                        .shadow(vec![])
                        .placeholder(placeholder)
                        .track_focus(search)
                        .on_change(move |q, _, _| act.dispatch(&LocalPagesAction::SetSearchQuery(q))),
                ),
            );

        let refresh_id = if kind == Kind::Folders { "sl-folder-refresh" } else { "sl-grid-refresh" };
        let (rs, rv) = hover(format!("shelf-hv-refresh-{kind:?}"), mo, w, cx);
        let wash = solid_wash(&k, &tn);
        let refresh = control_raw(refresh_id.into(), LocalPagesAction::RefreshLibrary, &view.actions)
            .role(Role::Button)
            .aria_label(l(locale, "刷新", "Refresh"))
            .on_hover(track_hover(&rs))
            .size(px(46.))
            .flex_shrink_0()
            .rounded_full()
            .bg(mix(k.field, wash, rv))
            .flex()
            .items_center()
            .justify_center()
            .focus_visible(move |s| s.border_2().border_color(Hsla { a: 1., ..wash }))
            .child(reload_mark(mix(k.soft, tn.accent, rv), 18., -0.5 + rv * PI, 1.7));

        let controls = (kind != Kind::Folders).then(|| {
            let projection = view.grid_projection(kind == Kind::Albums);
            let state = projection.map(|m| m.state.clone()).unwrap_or_default();
            let genres: Vec<String> =
                projection.map(|m| m.genres.clone()).unwrap_or_else(|| view.model.genres.iter().map(|g| g.name.clone()).collect());
            let menus = w.use_keyed_state(format!("shelf-menus-{kind:?}"), cx, |_, _| Menus::default());
            let sort = self.sort_menu(view, state.sort, &menus, narrow, w, cx);
            let genre = self.genre_field(view, state.genre, genres, &menus, narrow, w, cx);
            (sort, genre)
        });

        let row = if narrow {
            let mut line = div().w_full().flex().items_center().gap(px(10.));
            if let Some((sort, genre)) = controls {
                line = line.child(sort).child(genre);
            } else {
                line = line.child(div().flex_1());
            }
            div().w_full().flex().flex_col().gap(px(12.)).child(field.w_full()).child(line.child(refresh))
        } else {
            let mut line = div().w_full().flex().items_center().gap(px(10.)).child(field).child(div().flex_1().min_w(px(8.)));
            if let Some((sort, genre)) = controls {
                line = line.child(sort).child(genre);
            }
            line.child(refresh)
        };
        rise(row, b.out(0.3, 0.9), 14.)
    }

    fn sort_menu(
        &self,
        view: &LocalPagesView,
        current: Sort,
        menus: &Entity<Menus>,
        stretch: bool,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let (k, tn, locale, kind) = (self.k, self.tn, self.locale, self.kind);
        let mo = &self.motion;
        let open = menus.read(cx).sort;
        let (tv_state, tv) = hover(format!("shelf-hv-sort-{kind:?}"), mo, w, cx);
        let flip = glide(format!("shelf-sort-flip-{kind:?}"), if open { 1. } else { 0. }, 0.3, mo, w, cx);
        let lit = tv.max(flip);
        let wash = solid_wash(&k, &tn);
        // A press on the button while the menu is open closes it on the way down; remember when,
        // so the click that follows does not open it again.
        let shut_at = w.use_keyed_state(format!("shelf-sort-shut-{kind:?}"), cx, |_, _| None::<Instant>);
        let toggle = menus.clone();
        let keys = menus.clone();
        let shut_seen = shut_at.clone();
        let trigger = div()
            .id("collection-sort")
            .role(Role::Button)
            .aria_label(l(locale, "排序方式", "Sort order"))
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .h(px(46.))
            .pl(px(16.))
            .pr(px(14.))
            .rounded_full()
            .flex()
            .items_center()
            .gap(px(9.))
            .when(stretch, |d| d.w_full())
            .bg(mix(k.field, wash, lit))
            .focus_visible(move |s| s.border_2().border_color(Hsla { a: 1., ..wash }))
            .on_hover(track_hover(&tv_state))
            .on_click(move |event, w, cx| {
                if matches!(event, ClickEvent::Keyboard(_)) {
                    return;
                }
                let just_shut = shut_seen.read(cx).is_some_and(|t| t.elapsed().as_millis() < 400);
                shut_seen.update(cx, |t, _| *t = None);
                if !just_shut {
                    toggle.update(cx, |m, _| {
                        m.sort = !m.sort;
                        m.genres = false;
                    });
                }
                w.refresh();
            })
            .on_key_down(move |e, w, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space" | " " | "escape") {
                    if !e.is_held {
                        keys.update(cx, |m, _| {
                            m.sort = e.keystroke.key != "escape" && !m.sort;
                            m.genres = false;
                        });
                    }
                    w.prevent_default();
                    w.refresh();
                    cx.stop_propagation();
                }
            })
            .child(posed(glyph(2, tn.a, 11.), 1. + 0.2 * lit, 0., 0.))
            .child(
                hei(13.5, FontWeight::MEDIUM)
                    .line_height(px(20.))
                    .whitespace_nowrap()
                    .text_color(mix(k.ink, tn.accent, lit))
                    .child(sort_label(current, locale)),
            )
            .when(stretch, |d| d.child(div().flex_1()))
            .child(chevron_mark(mix(k.mute, tn.accent, lit), 12., flip, 1.6));
        let mut host = div()
            .relative()
            .flex_shrink_0()
            .when(stretch, |d| d.flex_1().min_w_0())
            .child(div().on_children_prepainted(record("collection-sort-trigger")).child(trigger));
        if open {
            let at = *w.use_keyed_state(format!("shelf-sort-at-{kind:?}"), cx, |_, _| Instant::now()).read(cx);
            let mb = mo.beat(Some(at.elapsed().as_secs_f32()));
            let mk = mb.out(0., 0.42);
            let close = menus.clone();
            let shut = shut_at.clone();
            let mut menu = menu_panel("collection-sort-menu", &k).w(px(232.)).on_mouse_down_out(move |_, w, cx| {
                close.update(cx, |m, _| m.sort = false);
                shut.update(cx, |t, _| *t = Some(Instant::now()));
                w.refresh();
            });
            for (i, sort) in Sort::ALL.into_iter().enumerate() {
                menu = menu.child(self.menu_entry(
                    format!("collection-sort-opt-{i}"),
                    sort_label(sort, locale).to_owned(),
                    sort == current,
                    LocalPagesAction::SetCollectionSort(sort),
                    menus,
                    &mb,
                    i,
                    view,
                    w,
                    cx,
                ));
            }
            let menu = posed(menu.opacity(mk), 0.94 + 0.06 * mk, 0., -10. * (1. - mk));
            host = host.child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(54.))
                    .child(deferred(anchored().anchor(Anchor::TopLeft).snap_to_window_with_margin(px(8.)).child(menu)).with_priority(5)),
            );
        }
        host.into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn genre_field(
        &self,
        view: &LocalPagesView,
        genre: Option<String>,
        genres: Vec<String>,
        menus: &Entity<Menus>,
        stretch: bool,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let (k, tn, locale, kind) = (self.k, self.tn, self.locale, self.kind);
        let mo = &self.motion;
        let open = menus.read(cx).genres;
        let focus = w
            .use_keyed_state(format!("shelf-genre-focus-{kind:?}"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let fk = glide(format!("shelf-genre-fk-{kind:?}"), if focus.is_focused(w) || open { 1. } else { 0. }, 0.3, mo, w, cx);
        let (cv_state, cv) = hover(format!("shelf-hv-genre-toggle-{kind:?}"), mo, w, cx);
        let flip = glide(format!("shelf-genre-flip-{kind:?}"), if open { 1. } else { 0. }, 0.3, mo, w, cx);
        let lit = cv.max(flip);
        let wash = solid_wash(&k, &tn);
        let current = genre.clone().unwrap_or_default();
        let shut_at = w.use_keyed_state(format!("shelf-genre-shut-{kind:?}"), cx, |_, _| None::<Instant>);
        let change = view.actions.clone();
        let keyboard = menus.clone();
        let toggle = menus.clone();
        let shut_seen = shut_at.clone();
        let set = tn.set();
        let field = div()
            .h(px(46.))
            .pl(px(16.))
            .pr(px(6.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded_full()
            .when(stretch, |d| d.w_full())
            .when(!stretch, |d| d.w(px(228.)))
            .bg(mix(k.field, k.lift, fk))
            .border_1()
            .border_color(mix(k.hair, tn.accent.opacity(0.55), fk))
            .on_key_down(move |e, w, cx| {
                if matches!(e.keystroke.key.as_str(), "down" | "escape") {
                    keyboard.update(cx, |m, _| {
                        m.genres = e.keystroke.key == "down";
                        m.sort = false;
                    });
                    w.prevent_default();
                    cx.stop_propagation();
                    w.refresh()
                }
            })
            .child(posed(glyph(1, set[1].0, 11.), 1. + 0.2 * fk, 0., 0.))
            .child(
                div().on_children_prepainted(record("collection-genre-input")).flex_1().min_w_0().child(
                    BohrInput::new("collection-genre", current.clone())
                        .font_size(13.5)
                        .clearable(true)
                        .h(px(44.))
                        .px(px(0.))
                        .bg(gpui::transparent_black())
                        .border_0()
                        .rounded_none()
                        .placeholder(l(locale, "全部流派", "All genres"))
                        .track_focus(focus)
                        .on_change(move |value, _, _| change.dispatch(&LocalPagesAction::SetCollectionGenre(value))),
                ),
            )
            .child(
                div()
                    .id("collection-genre-suggestions")
                    .role(Role::Button)
                    .aria_label(l(locale, "流派列表", "Genre list"))
                    .size(px(34.))
                    .flex_shrink_0()
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .bg(wash.opacity(lit * 0.9))
                    .on_hover(track_hover(&cv_state))
                    .on_click(move |_, w, cx| {
                        let just_shut = shut_seen.read(cx).is_some_and(|t| t.elapsed().as_millis() < 400);
                        shut_seen.update(cx, |t, _| *t = None);
                        if !just_shut {
                            toggle.update(cx, |m, _| {
                                m.genres = !m.genres;
                                m.sort = false;
                            });
                        }
                        w.refresh()
                    })
                    .child(chevron_mark(mix(k.mute, tn.accent, lit), 12., flip, 1.6)),
            );
        let mut host = div().relative().flex_shrink_0().when(stretch, |d| d.flex_1().min_w_0()).child(field);
        if open {
            let at = *w.use_keyed_state(format!("shelf-genre-at-{kind:?}"), cx, |_, _| Instant::now()).read(cx);
            let mb = mo.beat(Some(at.elapsed().as_secs_f32()));
            let mk = mb.out(0., 0.42);
            let close = menus.clone();
            let shut = shut_at.clone();
            let mut menu = menu_panel("collection-genre-menu", &k)
                .w(px(248.))
                .max_h(px(336.))
                .overflow_y_scroll()
                .on_mouse_down_out(move |_, w, cx| {
                    close.update(cx, |m, _| m.genres = false);
                    shut.update(cx, |t, _| *t = Some(Instant::now()));
                    w.refresh();
                });
            let mut options = vec![String::new()];
            options.extend(genres);
            for (i, option) in options.into_iter().enumerate() {
                let chosen = if option.is_empty() { current.is_empty() } else { option.eq_ignore_ascii_case(&current) };
                let label = if option.is_empty() { l(locale, "全部流派", "All Genres").to_owned() } else { option.clone() };
                menu = menu.child(self.menu_entry(
                    format!("collection-genre-option-{i}"),
                    label,
                    chosen,
                    LocalPagesAction::SetCollectionGenre(option),
                    menus,
                    &mb,
                    i,
                    view,
                    w,
                    cx,
                ));
            }
            let menu = posed(menu.opacity(mk), 0.94 + 0.06 * mk, 0., -10. * (1. - mk));
            host = host.child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(54.))
                    .child(deferred(anchored().anchor(Anchor::TopLeft).snap_to_window_with_margin(px(8.)).child(menu)).with_priority(5)),
            );
        }
        host.into_any_element()
    }

    /// A menu row: a wash under the pointer, an arrow sliding in, and a tick on the chosen one.
    #[allow(clippy::too_many_arguments)]
    fn menu_entry(
        &self,
        id: String,
        label: String,
        chosen: bool,
        action: LocalPagesAction,
        menus: &Entity<Menus>,
        mb: &Beat,
        n: usize,
        view: &LocalPagesView,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let (k, tn) = (self.k, self.tn);
        let wash = solid_wash(&k, &tn);
        let (est, ehv) = hover(format!("shelf-hv-{id}"), &self.motion, w, cx);
        let bus = view.actions.clone();
        let close = menus.clone();
        let audit = id.clone();
        let tick = mb.out(0.14 + n.min(8) as f32 * 0.03, 0.42);
        let entry = div()
            .id(SharedString::from(id))
            .role(Role::MenuItem)
            .aria_label(label.clone())
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .h(px(38.))
            .px(px(12.))
            .rounded(twilight_ui::nova::rad(12.))
            .flex()
            .items_center()
            .gap(px(10.))
            .bg(wash.opacity(ehv.max(if chosen { 0.6 } else { 0. })))
            .focus_visible(move |s| s.bg(wash))
            .on_hover(track_hover(&est))
            .on_click(move |_, w, cx| {
                close.update(cx, |m, _| *m = Menus::default());
                bus.dispatch(&action);
                w.refresh();
            })
            .child(
                hei(13.5, FontWeight::MEDIUM)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .line_height(px(20.))
                    .text_color(if chosen { tn.accent } else { mix(k.ink, tn.accent, ehv) })
                    .child(label),
            )
            .child(if chosen {
                tick_mark(tn.accent, 16., tick, 1.8).into_any_element()
            } else {
                posed(arrow(tn.accent.opacity(ehv), 1.4).w(px(13.)).h(px(9.)).flex_shrink_0(), 1., -6. + 6. * ehv, 0.)
            });
        let entry = div().on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(audit.clone(), b, cx)).child(entry);
        if n < 12 { rise(entry, mb.out(0.04 + n as f32 * 0.022, 0.36), 6.) } else { entry.into_any_element() }
    }

    /// The pill shown above the grid when a reload failed but the previous rows are still shown.
    pub(super) fn reload_pill(&self, view: &LocalPagesView, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn, locale) = (self.k, self.tn, self.locale);
        let (state, hv) = hover(format!("shelf-hv-reload-{:?}", self.kind), &self.motion, w, cx);
        let wash = solid_wash(&k, &tn);
        div()
            .flex()
            .mb(px(20.))
            .child(
                control_raw("collection-reload-visible".into(), LocalPagesAction::RefreshLibrary, &view.actions)
                    .role(Role::Button)
                    .on_hover(track_hover(&state))
                    .h(px(40.))
                    .px(px(18.))
                    .rounded_full()
                    .bg(mix(wash, tn.accent, hv))
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .child(reload_mark(mix(tn.accent, tn.on_accent, hv), 15., -0.5 + hv * PI, 1.6))
                    .child(
                        hei(13.5, FontWeight::SEMIBOLD)
                            .line_height(px(20.))
                            .text_color(mix(tn.accent, tn.on_accent, hv))
                            .child(l(locale, "重试读取分类", "Retry Collection Load")),
                    ),
            )
            .into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Cards
    // -----------------------------------------------------------------------------------------

    /// Draws a card of the grid. `card` carries the classic card's id, role, label and click.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn card(
        &self,
        card: Stateful<Div>,
        pick: Pick,
        index: usize,
        g: &css::Geometry,
        focus: FocusHandle,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let (k, tn, kind) = (self.k, self.tn, self.kind);
        let mo = &self.motion;
        let (state, hv) = hover(format!("shelf-hover-{kind:?}-{}", pick.id), mo, w, cx);
        let held = self.held.as_deref() == Some(pick.id.as_str());
        // Cards bloom from the top-left corner, one diagonal after another.
        let reveal = if index < BLOOM_ITEMS {
            let (row, col) = (index / g.columns.max(1), index % g.columns.max(1));
            let t = self.run.0 - self.run.1 - (row + col) as f32 * 0.05;
            expo((t / 0.62).clamp(0., 1.))
        } else {
            1.
        };
        if reveal < 1. {
            mo.want.set(true);
        }
        let mut ids = vec![format!("collection-card-{kind:?}-{}", pick.id), format!("collection-card-{index}")];
        match kind {
            Kind::Albums => {
                ids.push(format!("sl-open-album:{}", pick.id));
                ids.push(format!("sl-album-name-{}", pick.title));
            }
            Kind::Artists => {
                ids.push(format!("sl-artist-card-{index}"));
                ids.push(format!("sl-artist-name-{}", pick.title));
            }
            Kind::Folders => {
                ids.push(format!("sl-folder-card-{index}"));
                ids.push(format!("sl-open-folder:{}", pick.title));
            }
        }
        if focus.is_focused(w) {
            ids.push(format!("collection-focused:{}", pick.id));
        }
        let face = match kind {
            Kind::Albums => self.album_face(&pick, g, hv, held),
            Kind::Artists => self.artist_face(&pick, g, hv, held),
            Kind::Folders => self.folder_face(&pick, g, hv, w, cx),
        };
        let wash = solid_wash(&k, &tn);
        let preview = self.preview.clone();
        let track = track_hover(&state);
        let card = card
            .track_focus(&focus)
            .on_hover(move |over, w, cx| {
                track(over, w, cx);
                if *over && !w.last_input_was_touch() {
                    preview.update(cx, |slot, _| {
                        if slot.as_ref().is_none_or(|p| p.id != pick.id) {
                            *slot = Some(pick.clone());
                        }
                    });
                }
            })
            .rounded(twilight_ui::nova::rad(16.))
            .focus_visible(move |s| s.bg(wash))
            .active(|s| s.opacity(0.78))
            .child(face);
        let wrapped = div()
            .w_full()
            .min_w_0()
            .h(px(g.height))
            .on_children_prepainted(move |b, _, cx| {
                for id in &ids {
                    twilight_ui::audit::record(id.clone(), b.clone(), cx)
                }
            })
            .child(card);
        if reveal >= 1. {
            wrapped.into_any_element()
        } else {
            posed(wrapped.opacity(reveal), 0.94 + 0.06 * reveal, 0., 18. * (1. - reveal))
        }
    }

    /// An album: its sleeve, with the record rising out of it under the pointer. The album that is
    /// playing keeps its record half out, turning.
    fn album_face(&self, p: &Pick, g: &css::Geometry, hv: f32, held: bool) -> Div {
        let (k, tn, ink) = (self.k, self.tn, self.label);
        let mo = &self.motion;
        let side = g.cover;
        let room = side * 0.16;
        let lift = cubic_io(hv).max(if held { 0.55 } else { 0. });
        let (a, b, _) = folder_echo::jacket_inks(&p.title, k.dark);
        let (body, label) = if held {
            (mix(tn.b, hex(0x0d0d10), 0.5), (tn.a, mix(tn.a, tn.on_a, 0.32)))
        } else {
            (mix(a, hex(0x0d0d10), 0.58), (b, mix(b, a, 0.42)))
        };
        // Ambient: the record rests when the look turns ambient motion off.
        let spinning = held && self.playing && mo.on && twilight_ui::nova::ambient();
        if spinning {
            mo.want.set(true);
        }
        let angle = if spinning { (mo.loop_clock() * 2.3).rem_euclid(TAU) } else { -0.6 + 1.2 * lift };
        let hole = k.page;
        let dr = side * 0.46;
        let cy = room + side / 2. - (room + side * 0.04) * lift;
        let disc = canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                if lift <= 0.002 {
                    return;
                }
                let o = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
                paint_disc(w, o, (side / 2., cy), dr, angle, body, label, hole);
            },
        )
        .absolute()
        .left_0()
        .top_0()
        .w(px(side))
        .h(px(room + side));
        let art = div()
            .relative()
            .w(px(side))
            .h(px(room + side))
            .flex_shrink_0()
            .child(disc)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(room))
                    .child(posed(folder_echo::jacket(&p.title, p.cover.as_deref(), side, k.dark), 1., 0., 2. * hv)),
            );
        let title = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                hei(15., FontWeight::SEMIBOLD)
                    .line_height(px(21.))
                    .min_w_0()
                    .truncate()
                    .text_color(ink.map_or(if held { tn.accent } else { mix(k.ink, tn.accent, hv) }, |i| i.ink))
                    .child(p.title.clone()),
            );
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .child(art)
            .child(
                div()
                    .mt(px(if ink.is_some() { 6. } else { 12. }))
                    .when_some(ink, label_surface)
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(title)
                    .child(hei(12.5, FontWeight::MEDIUM).line_height(px(18.)).truncate()
                        .text_color(ink.map_or(k.mute, |i| i.meta))
                        .child(self.meta(p))),
            )
    }

    /// An artist: a round portrait that a ring draws itself around under the pointer. The artist
    /// who is playing keeps the ring, with a bead running along it.
    fn artist_face(&self, p: &Pick, g: &css::Geometry, hv: f32, held: bool) -> Div {
        let (k, tn, ink) = (self.k, self.tn, self.label);
        let mo = &self.motion;
        let d = g.cover;
        let frame = d + 20.;
        let c = frame / 2.;
        let sweep = cubic_io(hv);
        let ring = if held { 1. } else { sweep };
        // Ambient: the bead rests when the look turns ambient motion off.
        let spinning = held && self.playing && mo.on && twilight_ui::nova::ambient();
        if spinning {
            mo.want.set(true);
        }
        let bead_at = if spinning { mo.loop_clock() * 1.6 - PI / 2. } else { -PI / 2. };
        let halo = mix(k.page, tn.accent, if k.dark { 0.2 } else { 0.12 });
        let accent = tn.accent;
        let marks = canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                let o = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
                if sweep > 0.002 {
                    dot(w, o, (c, c), d / 2. + 2. + 7. * sweep, halo.opacity(sweep));
                }
                if ring > 0.002 {
                    stroke_line(w, o, &arc_pts(c, c, d / 2. + 7., -PI / 2., -PI / 2. + TAU * ring), false, 2., accent);
                }
                if held {
                    dot(w, o, (c + (d / 2. + 7.) * bead_at.cos(), c + (d / 2. + 7.) * bead_at.sin()), 4., accent);
                }
            },
        )
        .absolute()
        .inset_0();
        let face = div()
            .relative()
            .size(px(frame))
            .flex_shrink_0()
            .child(marks)
            .child(
                div()
                    .absolute()
                    .left(px(10.))
                    .top(px(10.))
                    .child(posed(portrait(&p.title, p.cover.as_deref(), d, k.dark), 1. + 0.035 * hv, 0., 0.)),
            );
        let name = div()
            .max_w_full()
            .min_w_0()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .child(
                hei(15., FontWeight::SEMIBOLD)
                    .line_height(px(21.))
                    .min_w_0()
                    .truncate()
                    .text_color(ink.map_or(if held { tn.accent } else { mix(k.ink, tn.accent, hv) }, |i| i.ink))
                    .child(p.title.clone()),
            );
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .items_center()
            .child(face)
            .child(
                div()
                    .mt(px(if ink.is_some() { 4. } else { 10. }))
                    .when_some(ink, label_surface)
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(2.))
                    .child(name)
                    .child(hei(12.5, FontWeight::MEDIUM).line_height(px(18.)).max_w_full().truncate().text_color(ink.map_or(k.mute, |i| i.meta)).child(self.meta(p))),
            )
    }

    /// A folder: drawn in its own stable colours, opening under the pointer.
    fn folder_face(&self, p: &Pick, g: &css::Geometry, hv: f32, w: &Window, cx: &App) -> Div {
        let (k, tn, ink) = (self.k, self.tn, self.label);
        let artwork = folder_echo::card_art(&p.id, &p.title, p.cover.as_deref(), g.cover, hv, w, cx);
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(18.))
            .child(posed(artwork, 1., 0., -4. * hv))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .mt(px(if ink.is_some() { 6. } else { 12. }))
                    .when_some(ink, label_surface)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(2.))
                    .child(
                        hei(16., FontWeight::BOLD)
                            .max_w_full()
                            .truncate()
                            .text_color(ink.map_or(mix(k.ink, tn.accent, hv), |i| i.ink))
                            .child(p.title.clone()),
                    )
                    .child(hei(12.5, FontWeight::MEDIUM).max_w_full().truncate().text_color(ink.map_or(k.mute, |i| i.meta)).child(self.meta(p))),
            )
    }

    // -----------------------------------------------------------------------------------------
    // Rail, empty and waiting states
    // -----------------------------------------------------------------------------------------

    /// The A–Z rail: letters kept in view beside the grid, and a bead gliding to the letter in
    /// view. Letters without items fade out.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn rail(
        &self,
        letters: [Option<usize>; 26],
        active: char,
        top: f32,
        stride: f32,
        columns: usize,
        offset: f32,
        height: f32,
        right: f32,
        base: &ScrollHandle,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let (k, tn, locale, kind) = (self.k, self.tn, self.locale, self.kind);
        let mo = &self.motion;
        let b = mo.beat(Some(mo.enter));
        let vh = w.viewport_size().height.as_f32();
        let wallpaper = twilight_ui::ActiveThemeState::nova_wallpaper(w, cx).is_some();
        let available = if wallpaper { vh - (top - offset).max(96.) - 100. } else { vh - 320. };
        let lh = (available / 26.).clamp(11., 17.);
        let rail_h = lh * 26.;
        let sticky = ((vh - rail_h) / 2.).max(96.);
        let rail_top = (offset + sticky - top).max(0.).min((height - rail_h).max(0.));
        let column = twilight_ui::ActiveThemeState::nova_wallpaper(w, cx).and_then(|wall| {
            wall.navigation_ink([right - 24., top + rail_top - offset, 24., rail_h], k.dark)
        });
        let ink = column.map_or(k.soft, |c| c.ink);
        let at = AZ_INDEX_BUCKETS.iter().take(26).position(|&c| c == active);
        let bead_y = glide(format!("shelf-bead-{kind:?}"), at.unwrap_or(0) as f32 * lh, 0.42, mo, w, cx);
        let bead_k = glide(format!("shelf-bead-on-{kind:?}"), if at.is_some() { 1. } else { 0. }, 0.3, mo, w, cx);
        let wash = solid_wash(&k, &tn);
        let bead = (lh + 5.).min(22.);
        let mut rail = div()
            .id("sl-az-rail")
            .when(wallpaper, |d| {
                let mut fill = column.map_or(k.page.opacity(0.86), |c| c.backing);
                // The small index letters need a quieter background than the full-size menu.
                fill.a = fill.a.max(0.68);
                d.bg(fill).rounded_full()
            })
            .absolute()
            .right_0()
            .top(px(rail_top))
            .w(px(24.))
            .h(px(rail_h))
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .absolute()
                    .left(px((24. - bead) / 2.))
                    .top(px(bead_y + (lh - bead) / 2.))
                    .size(px(bead))
                    .rounded_full()
                    .bg(tn.accent.opacity(bead_k * b.out(0.5, 0.6))),
            );
        for (i, (letter, index)) in AZ_INDEX_BUCKETS.into_iter().take(26).zip(letters).enumerate() {
            let id = az_bucket_audit_id(letter);
            let focus = w
                .use_keyed_state(format!("collection-focus-{id}"), cx, |_, cx| cx.focus_handle().tab_stop(true))
                .read(cx)
                .clone();
            let (hs, lhv) = hover(format!("shelf-hv-az-{kind:?}-{letter}"), mo, w, cx);
            let current = at == Some(i);
            let color = if current {
                mix(ink, tn.on_accent, bead_k)
            } else if index.is_none() {
                k.mute.opacity(0.32)
            } else {
                mix(ink, tn.accent, lhv)
            };
            let mut e = div()
                .id(SharedString::from(id.clone()))
                .w(px(24.))
                .h(px(lh))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .role(Role::Button)
                .aria_label(format!("{} {letter}", l(locale, "跳转到", "Jump to")))
                .child(
                    figure((lh * 0.66).max(9.5), if current { FontWeight::BOLD } else { FontWeight::SEMIBOLD })
                        .line_height(px(lh))
                        .text_color(color)
                        .child(letter.to_string()),
                );
            if let Some(index) = index {
                let click = base.clone();
                let key = base.clone();
                let jump = move |handle: &ScrollHandle| {
                    handle.set_offset(point(px(0.), -px((top + (index / columns) as f32 * stride - 92.).max(0.))))
                };
                e = e
                    .track_focus(&focus)
                    .cursor_pointer()
                    .focus_visible(move |s| s.bg(wash))
                    .on_hover(track_hover(&hs))
                    .on_click(move |_, w, _| {
                        jump(&click);
                        w.refresh()
                    })
                    .on_key_down(move |e, w, cx| {
                        if matches!(e.keystroke.key.as_str(), "enter" | "space" | " ") {
                            jump(&key);
                            w.prevent_default();
                            cx.stop_propagation();
                            w.refresh()
                        }
                    });
            }
            let audit = id.clone();
            let cell = div()
                .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(audit.clone(), b, cx))
                .child(posed(e, 1. + 0.22 * lhv, -2. * lhv, 0.));
            rail = rail.child(rise(cell, b.out(0.5 + i as f32 * 0.012, 0.6), 6.));
        }
        rail.into_any_element()
    }

    /// No items: three marks, what happened, and the way out.
    pub(super) fn empty(&self, view: &LocalPagesView, narrowed: bool, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn, locale) = (self.k, self.tn, self.locale);
        let mo = &self.motion;
        let b = mo.beat(Some(self.run.0 - self.run.1));
        let set = tn.set();
        let (title, body) = match (self.kind, narrowed) {
            (Kind::Albums, true) => (
                l(locale, "没有匹配的专辑", "No matching albums"),
                l(locale, "换个专辑名称或艺术家试试，或者清除流派筛选。", "Try another title or artist, or clear the genre filter."),
            ),
            (Kind::Albums, false) => (
                l(locale, "这里还没有专辑", "No albums yet"),
                l(locale, "导入本地音乐后，专辑会按封面陈列在这里。", "Import local music and its albums will line up here, cover by cover."),
            ),
            (Kind::Artists, true) => (
                l(locale, "没有匹配的艺术家", "No matching artists"),
                l(locale, "换个名字试试，或者清除流派筛选。", "Try another name, or clear the genre filter."),
            ),
            (Kind::Artists, false) => (
                l(locale, "这里还没有艺术家", "No artists yet"),
                l(locale, "导入本地音乐后，艺术家会一一出现在这里。", "Import local music and its artists will appear here."),
            ),
            (Kind::Folders, true) => (
                l(locale, "没有匹配的文件夹", "No matching folders"),
                l(locale, "换个文件夹名称试试。", "Try another folder name."),
            ),
            (Kind::Folders, false) => (
                l(locale, "这里还没有文件夹", "No folders yet"),
                l(locale, "导入一个本地音乐文件夹，它会出现在这里。", "Import a local music folder and it will appear here."),
            ),
        };
        let marks_of: [(usize, f32); 3] = match self.kind {
            Kind::Albums => [(0, 30.), (3, 40.), (1, 28.)],
            Kind::Artists => [(3, 30.), (0, 40.), (2, 28.)],
            Kind::Folders => [(2, 30.), (1, 40.), (0, 28.)],
        };
        let mut marks = div().h(px(56.)).flex().items_end().gap(px(10.));
        for (i, (glyph_kind, side)) in marks_of.into_iter().enumerate() {
            let pk = back(b.lin(0.12 + i as f32 * 0.09, 0.7));
            marks = marks.child(posed(glyph(glyph_kind, set[i].0, side), pk.max(0.01), 0., 0.));
        }
        let genre_on = (self.kind != Kind::Folders)
            && view.grid_projection(self.kind == Kind::Albums).is_some_and(|m| m.state.genre.as_deref().is_some_and(|g| !g.is_empty()));
        let action = if !view.model.search_query.trim().is_empty() {
            Some((l(locale, "清除搜索", "Clear search"), LocalPagesAction::SetSearchQuery(String::new())))
        } else if genre_on {
            Some((l(locale, "显示全部流派", "Show all genres"), LocalPagesAction::SetCollectionGenre(String::new())))
        } else if !narrowed && !view.appearance_preview {
            Some((l(locale, "导入音乐", "Import Music"), LocalPagesAction::Curation(CurationAction::OpenImportDialog)))
        } else {
            None
        };
        let button = action.map(|(label, act)| {
            let (state, hv) = hover(format!("shelf-hv-empty-{:?}", self.kind), mo, w, cx);
            let el = control_raw("shelf-empty-action".into(), act, &view.actions)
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
        let el = rise(panel, b.out(0.05, 0.9), 16.);
        mo.schedule(w);
        el
    }

    /// While the collection loads, three marks breathe in turn; a failed load offers a retry.
    pub(super) fn waiting(&self, view: &LocalPagesView, error: Option<String>, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn, locale) = (self.k, self.tn, self.locale);
        let mo = &self.motion;
        let set = tn.set();
        let failed = error.is_some();
        let mut marks = div().h(px(40.)).flex().items_center().gap(px(12.));
        for i in 0..3 {
            let breath = if failed || !mo.on { 1. } else { 0.55 + 0.45 * (0.5 + 0.5 * (mo.clock * 3.4 - i as f32 * 0.8).sin()) };
            marks = marks.child(posed(glyph(if failed { 3 } else { 0 }, set[i].0, 16.), breath, 0., 0.));
        }
        if !failed && mo.on {
            mo.want.set(true);
        }
        let text = error.unwrap_or_else(|| {
            match self.kind {
                Kind::Albums => l(locale, "正在整理专辑…", "Gathering albums…"),
                Kind::Artists => l(locale, "正在整理艺术家…", "Gathering artists…"),
                Kind::Folders => l(locale, "正在整理文件夹…", "Gathering folders…"),
            }
            .to_owned()
        });
        let retry = failed.then(|| {
            let (state, hv) = hover(format!("shelf-hv-retry-{:?}", self.kind), mo, w, cx);
            control_raw("collection-retry".into(), LocalPagesAction::RefreshLibrary, &view.actions)
                .role(Role::Button)
                .on_hover(track_hover(&state))
                .mt(px(20.))
                .h(px(44.))
                .px(px(22.))
                .rounded_full()
                .bg(mix(tn.wash, tn.accent, hv))
                .flex()
                .items_center()
                .gap(px(9.))
                .child(reload_mark(mix(tn.accent, tn.on_accent, hv), 16., -0.5 + hv * PI, 1.7))
                .child(hei(14., FontWeight::SEMIBOLD).line_height(px(20.)).text_color(mix(tn.accent, tn.on_accent, hv)).child(l(locale, "重新读取", "Reload")))
        });
        let el = div()
            .w_full()
            .h(px((w.viewport_size().height.as_f32() * 0.42).max(260.)))
            .rounded(twilight_ui::nova::rad(STAGE_RADIUS))
            .bg(k.field)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(marks)
            .child(hei(15., FontWeight::MEDIUM).mt(px(18.)).px(px(32.)).text_center().text_color(if failed { k.ink } else { k.mute }).child(text))
            .when_some(retry, |d, r| d.child(r))
            .into_any_element();
        mo.schedule(w);
        el
    }
}

/// The page's palette from the featured cover, crossfaded when the cover changes, and the cover's
/// halftone screen, morphing from the previous one.
#[allow(clippy::type_complexity)]
pub(super) fn cover_tone(
    key: &str,
    url: Option<&str>,
    k: &Kit,
    mo: &Mo,
    w: &mut Window,
    cx: &mut App,
) -> (Tone, (Option<Rc<Screen>>, Option<Rc<Screen>>, f32)) {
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
    let state = w.use_keyed_state(format!("shelf-tone-{key}"), cx, |_, _| ToneFade { key: None, from: plain, to: plain, at: Instant::now() });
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
    let screen_state =
        w.use_keyed_state(format!("shelf-screen-{key}"), cx, |_, _| ScreenFade { key: None, from: None, to: None, at: Instant::now() });
    let screens = screen_state.update(cx, |s, _| {
        if let Some((key, _, screen)) = &target
            && s.key.as_deref() != Some(key.as_str())
        {
            s.from = if on && s.key.is_some() { s.to.clone() } else { None };
            s.to = Some(screen.clone());
            s.key = Some(key.clone());
            s.at = Instant::now();
        }
        let t = if on { (s.at.elapsed().as_secs_f32() / 0.6).min(1.) } else { 1. };
        (s.from.clone(), s.to.clone(), t)
    });
    if moving || (screens.0.is_some() && screens.2 < 1.) {
        mo.want.set(true);
    }
    (tone(base, k.page, k.dark), screens)
}

/// The featured cover printed as a halftone between the words and the crate: dots sized by the
/// cover's tones, thinning towards the words, growing in from the crate on entrance.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn print_band(
    w: &mut Window,
    o: (f32, f32),
    x0: f32,
    x1: f32,
    h: f32,
    screens: &(Option<Rc<Screen>>, Option<Rc<Screen>>, f32),
    grow: f32,
    dark: bool,
    color: Hsla,
) {
    let Some(to) = screens.1.as_ref() else { return };
    // An ornament beside the real sleeve; the look can turn it off.
    if grow <= 0.001 || !twilight_ui::nova::halftone() {
        return;
    }
    let t = cubic_io(screens.2);
    let pitch = twilight_ui::nova::pitch(9.);
    let step = pitch * 0.866;
    let rows = ((h - pitch) / step).floor() as usize + 1;
    let top = (h - ((rows - 1) as f32 * step)) / 2.;
    let width = x1 - x0;
    for row in 0..rows {
        let y = top + row as f32 * step;
        let shift = if row % 2 == 1 { pitch * 0.5 } else { 0. };
        let mut x = x1 - pitch * 0.5 - shift;
        while x >= x0 {
            let u = (x - x0) / width;
            let v = y / h;
            let mut cover = to.at(u, v, dark);
            if t < 1.
                && let Some(from) = screens.0.as_ref()
            {
                let was = from.at(u, v, dark);
                cover = was + (cover - was) * t;
            }
            let wave = (grow * 1.35 - (1. - u) * 0.35).clamp(0., 1.);
            let r = twilight_ui::nova::dot(pitch * 0.47 * cover.clamp(0., 1.).sqrt() * u.powf(0.8) * wave);
            if r > 0.45 {
                let d = px(r * 2.);
                w.paint_quad(fill(Bounds::new(point(px(o.0 + x - r), px(o.1 + y - r)), size(d, d)), color).corner_radii(px(r)));
            }
            x -= pitch;
        }
    }
}

/// A round portrait, or the artist's initial over rings in their own stable colours.
fn portrait(name: &str, url: Option<&str>, d: f32, dark: bool) -> AnyElement {
    let (a, b, c) = folder_echo::jacket_inks(name, dark);
    let letter = initial(name);
    let fallback = move || {
        div()
            .size_full()
            .relative()
            .rounded_full()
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
                        for i in 0..4 {
                            stroke_line(
                                w,
                                o,
                                &circle_pts(d * 0.5, d * 0.5, d * (0.2 + i as f32 * 0.09), 72),
                                true,
                                (d * 0.012).max(1.),
                                b.opacity(0.4),
                            );
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(hei(d * 0.36, FontWeight::EXTRA_BOLD).line_height(px(d * 0.42)).text_color(c).child(letter.clone()))
            .into_any_element()
    };
    let frame = div().size(px(d)).rounded_full().overflow_hidden().bg(a).flex_shrink_0();
    let art = match url.filter(|u| !u.trim().is_empty()) {
        Some(url) => img(resolve_image_source(url))
            .size_full()
            .rounded_full()
            .object_fit(ObjectFit::Cover)
            .cached_thumbnail(px(d))
            .with_fallback(fallback.clone())
            .with_loading(fallback)
            .into_any_element(),
        None => fallback(),
    };
    frame.child(art).into_any_element()
}

/// A floating menu's surface.
pub(super) fn menu_panel(id: &'static str, k: &Kit) -> Stateful<Div> {
    div()
        .id(id)
        .occlude()
        .p(px(8.))
        .rounded(twilight_ui::nova::rad(22.))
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
        .flex_col()
        .gap(px(2.))
}

/// A stage action; the primary one is filled with the cover's colour.
#[allow(clippy::too_many_arguments)]
pub(super) fn action_pill(
    id: &'static str,
    label: &'static str,
    primary: bool,
    action: Option<LocalPagesAction>,
    mark: Mark,
    tn: Tone,
    mo: &Mo,
    bus: &LocalPagesActions,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (state, hv) = hover(format!("echo-hv-{id}"), mo, w, cx);
    let hv = if action.is_some() { hv } else { 0. };
    let (bg, fg) = if primary {
        (tn.accent, tn.on_accent)
    } else {
        (mix(tn.wash, tn.accent, hv), mix(tn.accent, tn.on_accent, hv))
    };
    let (lead, trail) = match mark {
        Mark::Arrow => (None, Some(posed(arrow(fg, 1.6).w(px(15.)).h(px(10.)), 1., 3. * hv, 0.))),
        Mark::Shuffle => (Some(ThemeIcon::new(ThemeIconSlot::PlaybackShuffle).size(px(16.)).color(fg).into_any_element()), None),
        Mark::Plus => (Some(posed(plus_mark(fg, 14., 1.8), 1. + 0.12 * hv, 0., 0.)), None),
        Mark::Import => (Some(posed(import_mark(fg, 15., 1.6), 1., 0., 1.5 * hv)), None),
    };
    let content = move |d: Stateful<Div>| {
        d.h(px(44.))
            .px(px(22.))
            .flex_shrink_0()
            .rounded_full()
            .bg(bg)
            .flex()
            .items_center()
            .gap(px(10.))
            .children(lead)
            .child(hei(14., FontWeight::SEMIBOLD).line_height(px(20.)).whitespace_nowrap().text_color(fg).child(label))
            .children(trail)
    };
    match action {
        None => content(div().id(id)).opacity(0.42).into_any_element(),
        Some(action) => {
            let el = content(control_raw(id.into(), action, bus).role(Role::Button).aria_label(label).on_hover(track_hover(&state)))
                .focus_visible(move |s| s.border_2().border_color(fg.opacity(0.6)));
            posed(el, 1. + 0.035 * hv, 0., 0.)
        }
    }
}

/// An arrow dropping into a tray, for importing.
pub(super) fn import_mark(color: Hsla, side: f32, width: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let (m, e) = (side / 2., side * 0.12);
            stroke_line(w, o, &[(m, e), (m, side * 0.62)], false, width, color);
            stroke_line(w, o, &[(m - side * 0.2, side * 0.42), (m, side * 0.62), (m + side * 0.2, side * 0.42)], false, width, color);
            stroke_line(w, o, &[(e, side * 0.6), (e, side - e), (side - e, side - e), (side - e, side * 0.6)], false, width, color);
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

/// A plus, for adding music.
pub(super) fn plus_mark(color: Hsla, side: f32, width: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let (m, e) = (side / 2., side * 0.14);
            stroke_line(w, o, &[(e, m), (side - e, m)], false, width, color);
            stroke_line(w, o, &[(m, e), (m, side - e)], false, width, color);
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

fn sort_label(sort: Sort, locale: UiLocale) -> &'static str {
    match sort {
        Sort::NameAsc => l(locale, "名称 A–Z", "Name A–Z"),
        Sort::NameDesc => l(locale, "名称 Z–A", "Name Z–A"),
        Sort::AddedNewest => l(locale, "最近添加", "Recently Added"),
        Sort::AddedOldest => l(locale, "最早添加", "Earliest Added"),
    }
}

fn songs_words(n: usize, locale: UiLocale) -> String {
    if locale.is_en() {
        format!("{n} {}", if n == 1 { "track" } else { "tracks" })
    } else {
        format!("{n} 首")
    }
}

/// The figure and unit for a duration, with the unit fixed by the final value so a count-up never
/// switches units halfway.
fn time_parts(total_min: f64, shown_min: f64, en: bool) -> (String, &'static str) {
    if total_min >= 60. {
        let h = shown_min / 60.;
        let text = if total_min >= 6000. { grouped(h.round() as u64) } else { format!("{h:.1}") };
        (text, if en { "hours" } else { "小时" })
    } else {
        (format!("{}", shown_min.round() as u64), if en { "min" } else { "分钟" })
    }
}

fn label_surface(d: Div, ink: LabelColors) -> Div {
    d.px(px(8.)).py(px(6.)).rounded(twilight_ui::nova::rad(8.)).bg(ink.backing)
}

/// Echo grid geometry: the folder grid's own, or sleeves and portraits sized for their reveal.
pub(super) fn geometry(kind: Kind, width: f32) -> css::Geometry {
    if kind == Kind::Folders {
        return folder_echo::geometry(width);
    }
    let rail = 24.;
    let rail_gap = if width < 600. { 12. } else { 20. };
    let inner = (width - rail - rail_gap).max(1.);
    let small = inner < 600.;
    let (gap, minimum) = match (kind, small) {
        (Kind::Albums, false) => (28., twilight_ui::nova::tile(176.)),
        (Kind::Albums, true) => (16., twilight_ui::nova::tile(140.)),
        (_, false) => (24., twilight_ui::nova::tile(164.)),
        (_, true) => (14., twilight_ui::nova::tile(128.)),
    };
    let columns = (((inner + gap) / (minimum + gap)).floor() as usize).max(1);
    let card = ((inner + gap) / columns as f32 - gap).max(1.);
    let (cover, height, gap_y) = if kind == Kind::Albums {
        (card, card * 1.16 + 60., 22.)
    } else {
        let d = (card * 0.82).min(twilight_ui::nova::tile(208.));
        (d, d + 82., 26.)
    };
    css::Geometry {
        columns,
        width: card,
        height,
        cover,
        gap_x: gap,
        gap_y,
        rail,
        rail_gap,
        pad_top: 0.,
        pad_bottom: 0.,
    }
}

#[cfg(test)]
mod tests {
    use super::{BackgroundTextTone, Kind, LabelColors};

    #[test]
    fn scrolling_labels_follow_theme_or_explicit_ink_over_both_wallpaper_extremes() {
        use BackgroundTextTone::{Dark, Light, Theme};
        let css = |c: gpui::Hsla| format!("#{:08x}", u32::from(gpui::Rgba::from(c)));
        for dark in [true, false] {
            for (tone, light_ink) in [(Theme, dark), (Light, true), (Dark, false)] {
                let colors = LabelColors::new(tone, dark);
                assert_eq!(colors.ink.l > 0.5, light_ink);
                assert!(colors.backing.a < 1.);
                for canvas in ["#ffffff", "#000000"] {
                    for fg in [colors.ink, colors.meta] {
                        let ratio = twilight_theme::theme_contrast_ratio(&css(fg), &css(colors.backing), canvas).unwrap();
                        assert!(ratio >= 4.5, "{tone:?} on {canvas}: {ratio}");
                    }
                }
            }
        }
    }

    #[test]
    fn echo_rows_fill_the_space_beside_the_rail() {
        for kind in [Kind::Albums, Kind::Artists] {
            for width in [320., 520., 640., 900., 1180., 1360.] {
                let g = super::geometry(kind, width);
                let span = g.columns as f32 * (g.width + g.gap_x) - g.gap_x + g.rail + g.rail_gap;
                assert!((span - width).abs() < 0.01, "{kind:?} at {width}: {span}");
                assert!(g.cover <= g.width + 0.01);
            }
        }
    }
}
