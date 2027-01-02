//! Echo artist page: the paper around the artist's profile, and the artist's songs.
//!
//! The profile is an app view. It paints the artist's band, the tab rail, the overview, the
//! albums and the participation itself, and shares the hues it printed the band in. This page
//! gives it a full-bleed scroll on the Echo paper and, on the songs tab, lists the artist's
//! songs in the Echo song list's rows under the same tone, so the band and the list read as one
//! page. The identity tab keeps its own inline editor below the band.
//!
//! The classic shell's ids, scroll handle, style scope, locate control and audit records are
//! kept, so the probes, the identity editor and the profile's CSS keep working.

use super::LocalPagesView;
use super::album_echo::{Look, Tools};
use super::echo_kit::*;
use super::library_css as css;
use super::song_echo::{Cols, Paint, REVEAL_ROWS};
use super::types::*;
use gpui::prelude::*;
use gpui::{AnyElement, Context, FocusHandle, Window, div, px};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;
use twilight_ui::{ActiveLocaleState, ActiveThemeState, l};

/// The page's paper and the songs below the band stop at this width, like the album page.
const MAX_W: f32 = 1440.;

impl LocalPagesView {
    /// The Echo artist page. `songs` and `identity` say which tab's own content this page adds
    /// below the profile.
    pub(super) fn render_artist_echo(&self, search_focus: FocusHandle, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let k = Kit::new(w, cx);
        let key = self.model.selected_artist.as_ref().map(|a| a.id.clone()).unwrap_or_default();
        let songs = self.artist_track_section;
        let identity = !songs && self.model.detail_section == LibraryDetailSection::ArtistIdentity;

        // Motion restarts with every tab, so the songs rise in when their tab opens.
        let on = self.catalog_motion_ms > 120 && self.home_visual_frame.is_none() && !cx.reduce_motion();
        let section = format!("{key}|{songs}|{identity}");
        let since = w.use_keyed_state("artist-echo-section", cx, |_, _| (String::new(), Instant::now()));
        let enter = since.update(cx, |s, _| {
            if s.0 != section {
                s.0 = section.clone();
                s.1 = Instant::now();
            }
            s.1.elapsed().as_secs_f32()
        });
        // As `Mo::entrance`: the look's pace scales every clock, and with the entrance off
        // the page starts settled.
        let pace = twilight_ui::nova::pace();
        let entering = on && twilight_ui::nova::entrance();
        let clock = self.home_visual_frame.unwrap_or_else(|| self.home_animation_started.elapsed().as_secs_f32() * pace);
        let mo = Mo { on, enter: if entering { enter * pace } else { 100. }, clock, vh: w.viewport_size().height.as_f32(), want: Rc::new(Cell::new(false)) };

        let hues = self.artist_hues(&key, &k, &mo, w, cx);
        let tn = tone(hues, k.page, k.dark);
        let f = color_field(hues, k.dark);

        let width_state = w.use_keyed_state("library-content-width", cx, |_, _| None::<f32>);
        let host_w = (width_state.read(cx).unwrap_or(w.viewport_size().width.as_f32()) - 10.).max(0.);
        let side = twilight_ui::nova::margin((host_w * 0.042).clamp(24., 64.));
        let cw = (host_w.min(twilight_ui::nova::column(MAX_W)) - side * 2.).max(280.);
        let lk = Look { k, tn, f, locale, cw, wide: cw >= 820. };

        let below = if songs {
            Some(self.artist_songs(&lk, &mo, search_focus, w, cx))
        } else if identity {
            let scroll = self.table_scroll.0.borrow().base_handle.clone();
            let inline = crate::artist_identity::inline(&self.model.artist_identity, &self.actions, &scroll);
            Some(rise(css::surface(div().w_full().min_w_0().flex().flex_col().pt(px(twilight_ui::nova::space(40.))).child(inline), "div", &["table-view"]), mo.beat(Some(mo.enter)).out(0.1, 0.9), 16.))
        } else {
            None
        };
        let column = below.map(|el| div().w_full().max_w(px(twilight_ui::nova::column(MAX_W))).mx_auto().px(px(side)).child(el));
        let content = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .when_some(self.artist_profile_panel.clone(), |d, p| d.child(p))
            .when_some(column, |d, c| d.child(c));
        if mo.on && mo.want.get() {
            w.request_animation_frame();
        }
        self.artist_echo_shell(content.into_any_element(), &k, width_state, w, cx)
    }

    /// The hues the profile printed its band in, crossfading when they arrive or change.
    fn artist_hues(&self, key: &str, k: &Kit, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> [[f32; 3]; 3] {
        // Until the profile has shared its hues the fallback stands in; the first shared set
        // replaces it at once, later changes crossfade.
        let shared = shared_hues(key);
        let target = shared.unwrap_or_else(|| hue_set(&[], k.fallback));
        let on = mo.on;
        let state = w.use_keyed_state("artist-echo-tone", cx, move |_, _| ToneFade { key: None, from: target, to: target, at: Instant::now() });
        let (hues, moving) = state.update(cx, |s, _| {
            let sample = |s: &ToneFade| blend_hues(s.from, s.to, cubic_io(s.at.elapsed().as_secs_f32() / TONE_SECS));
            if s.to != target {
                s.from = if on && s.key.as_deref() == Some(key) { sample(s) } else { target };
                s.to = target;
                s.at = Instant::now();
            }
            if shared.is_some() {
                s.key = Some(key.to_string());
            }
            if !on {
                return (s.to, false);
            }
            (sample(s), s.at.elapsed().as_secs_f32() < TONE_SECS && s.from != s.to)
        });
        if moving {
            mo.want.set(true);
        }
        hues
    }

    /// The songs tab: the Echo song list's header, selection bar and rows.
    fn artist_songs(&self, lk: &Look, mo: &Mo, search_focus: FocusHandle, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Look { k, tn, locale, cw, .. } = *lk;
        let query = self.model.search_query.trim().to_lowercase();
        let local = self.library_rows.is_none().then(|| self.filtered_tracks(&query, w, cx));
        let total = self.library_rows.as_ref().map_or_else(|| local.as_ref().map_or(0, |v| v.len()), |s| s.total);
        let narrowed = !query.is_empty() || self.model.catalog_view.filters.count() > 0;

        let active = self.model.active_track_id.clone();
        let playing = self.model.playback.is_playing && active.is_some();
        let pause_k = glide("artist-echo-pause", if playing { 1. } else { 0. }, 0.36, mo, w, cx);
        let pos = self.list_position(active.as_deref().unwrap_or(""), mo, w, cx);
        let dur = self.model.playback.duration_sec;
        let progress = if dur > 0. { (pos / dur).clamp(0., 1.) as f32 } else { 0. };

        // The rows reveal again whenever what they list changes.
        let list_key = format!("{}|{query}|{:?}", self.model.selected_artist.as_ref().map_or("", |a| a.id.as_str()), self.model.catalog_view);
        let run = w.use_keyed_state("artist-echo-list-run", cx, |_, _| (String::new(), Instant::now()));
        let (list_t, list_delay) = run.update(cx, |r, _| {
            let first = r.0.is_empty();
            if r.0 != list_key {
                r.0 = list_key.clone();
                r.1 = Instant::now();
            }
            (r.1.elapsed().as_secs_f32(), if first { 0.35 } else { 0. })
        });
        let list_t = if mo.on && twilight_ui::nova::entrance() { (list_t * twilight_ui::nova::pace()).min(mo.enter) } else { 100. };
        if list_t < list_delay + 0.8 + REVEAL_ROWS as f32 * 0.028 {
            mo.want.set(true);
        }

        let selecting = self.selection.selected_count() > 0;
        let check_k = glide("artist-echo-check", if selecting { 1. } else { 0. }, 0.4, mo, w, cx);
        let cols = Cols { album: cw >= 760., quality: cw >= 1000., narrow: cw < 600., cover: true };
        let tools = Tools {
            label: div().child(l(locale, "歌曲", "Songs")).into_any_element(),
            placeholder: l(locale, "搜索歌曲、歌手、专辑或文件夹", "Search songs, artists, albums or folders"),
            filters: super::album_detail::catalog_filters(self, k.dark, w, cx),
            audit: Some("catalog-search-input"),
            at: 0.05,
        };
        let head = self.tracks_head(lk, mo, total, tools, search_focus, w, cx);
        let bar = selecting.then(|| self.list_selection(&k, &tn, mo, locale, w, cx));
        let heading = (total > 0).then(|| self.list_heading(&k, &tn, cols, check_k, total, locale));
        let body = if total == 0 {
            self.list_empty(&k, &tn, mo, narrowed, locale, w, cx)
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
                active,
                playing,
                pause_k,
                progress,
            };
            self.album_rows(paint, local, total, cx)
        };
        let main = css::surface(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .child(head)
                .when_some(bar, |d, b| d.child(div().mt(px(twilight_ui::nova::space(14.))).child(b)))
                .when_some(heading, |d, h| d.child(div().mt(px(twilight_ui::nova::space(14.))).child(h)))
                .child(div().mt(px(6.)).w_full().flex().flex_col().child(body)),
            "div",
            &["collection-tracks-main"],
        );
        css::surface(
            div().id("artist-panel-songs").w_full().min_w_0().flex().flex_col().pt(px(twilight_ui::nova::space(44.))).role(gpui::Role::TabPanel).child(main),
            "div",
            &["artist-songs-panel"],
        )
        .css_id("artist-panel-songs")
        .css_attribute("aria-labelledby", "artist-tab-songs")
        .into_any_element()
    }

    /// A full-bleed scroll on the Echo paper with the classic shell's handle, scope and chrome.
    fn artist_echo_shell(&self, content: AnyElement, k: &Kit, width: gpui::Entity<Option<f32>>, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let scroll = self.table_scroll.0.borrow().base_handle.clone();
        if let Some(panel) = &self.people_search {
            panel.update(cx, |panel, _| panel.host_scroll = scroll.clone());
        }
        let theme = ActiveThemeState::for_window(w, cx).cloned().unwrap_or_default();
        let mut page = css::surface(
            div()
                .id("artist-page-scroll")
                .relative()
                .size_full()
                .track_scroll(&scroll)
                .overflow_y_scroll()
                .overflow_x_hidden()
                .scrollbar_width(px(0.))
                .bg(twilight_ui::nova::page_paper(k.page, w, cx))
                .font_family(twilight_ui::nova::hei())
                .text_color(k.ink)
                .pb(px(136.))
                .child(content),
            "div",
            &["song-echo", "artist-echo"],
        )
        .css_baseline("container-name", "te-song-list")
        .css_baseline("container-type", "inline-size")
        .css_baseline("--te-native-artist-scroll-gutter", "0")
        .observe_layout(move |size, w, cx| {
            let changed = width.update(cx, |old, _| {
                let changed = old.is_none_or(|v| (v - size.width).abs() > 0.01);
                *old = Some(size.width);
                changed
            });
            if changed {
                w.request_layout_retry();
            }
        });
        // Built-in themes have no Workshop document; the profile's manager, credits and
        // identity editor read the same scoped baseline as the classic page.
        if twilight_ui::native_style_scope::current(w, cx).is_none() {
            page = page.document(super::collection_grid::css::document(&theme));
        }
        let near = scroll.bounds().contains(&w.mouse_position()) && w.mouse_position().x > scroll.bounds().right() - px(18.);
        let host = div().relative().size_full().child(page).child(
            div()
                .absolute()
                .top_0()
                .right_0()
                .bottom_0()
                .w(px(10.))
                .child(twilight_ui::OverlayScrollbar::from_scroll_handle("artist-page-scrollbar", &scroll).near(near)),
        );
        if self.artist_track_section {
            super::catalog_table::locator(host, self, w, cx).into_any_element()
        } else if !self.appearance_preview {
            super::home_locator::artist_back_to_start(host, &scroll, 0., self.home_chrome, w, cx).into_any_element()
        } else {
            host.into_any_element()
        }
    }
}
