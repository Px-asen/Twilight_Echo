use super::LocalPagesView;
use super::album_detail;
use super::types::*;
use super::library_css as css;
use gpui::prelude::*;
use gpui::{
    AnyElement, Context, FontWeight, MouseButton, SharedString, Window, div, px, rgb, rgba, svg,
};
use std::sync::Arc;
use twilight_theme::ThemeIconSlot;
use twilight_ui::{
    ActiveLocaleState, BohrButton, CoverImg, ExplicitBadge, SearchField, ThemeIcon, UiLocale,
    VirtualTable, compute_virtual_table_range, estimate_grid_columns, l, ui_svg_icon, ui_svgs,
};

/// Exact 27 quick-index buckets (`A`..=`Z` + `#`) matching Electron `AZ_INDEX_LETTERS`.
pub const AZ_INDEX_BUCKETS: [char; 27] = [
    'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K', 'L', 'M', 'N', 'O', 'P', 'Q', 'R', 'S',
    'T', 'U', 'V', 'W', 'X', 'Y', 'Z', '#',
];

/// Computes the quick-index bucket (`'A'..='Z'` or `'#'`) using Pinyin initials + NFKD folding.
pub fn initial_letter_bucket(name: &str) -> char {
    twilight_core::twilight_db::pinyin::collection_index_letter(name)
}

/// Deterministic E2E audit ID for an A-Z quick-index rail bucket (`sl-az-A`..`sl-az-Z`, `sl-az-hash`).
pub fn az_bucket_audit_id(ch: char) -> String {
    if ch == '#' {
        "sl-az-hash".to_string()
    } else {
        format!("sl-az-{ch}")
    }
}

/// Returns whether a personal rating/preference `item_kind` matches the selected UI `kind_filter`.
/// Treats `"recording"` (UI `"曲目"`) as matching both `"recording"` and `"track"` rows.
pub fn curation_kind_matches(kind_filter: &str, item_kind: &str) -> bool {
    match kind_filter {
        "all" | "" => true,
        "recording" => matches!(item_kind, "recording" | "track"),
        other => item_kind == other,
    }
}

/// Computes exact 27-entry bucket counts (`'A'..='Z'` + `'#'`) for any sequence of item names.
pub fn compute_letter_counts<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<(char, usize)> {
    let mut counts = [0usize; 27];
    for name in names {
        let ch = initial_letter_bucket(name);
        let idx = if ch.is_ascii_uppercase() {
            (ch as u8 - b'A') as usize
        } else {
            26
        };
        counts[idx] += 1;
    }
    AZ_INDEX_BUCKETS.iter().copied().zip(counts).collect()
}

fn inline_star_svg(side: f32, color: gpui::Rgba, filled: bool) -> AnyElement {
    const OUTLINE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 2l3.09 6.26L22 9.27l-5 4.87 1.18 6.88L12 17.77l-6.18 3.25L7 14.14 2 9.27l6.91-1.01L12 2z" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linejoin="round"/></svg>"#;
    const FILLED: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 2l3.09 6.26L22 9.27l-5 4.87 1.18 6.88L12 17.77l-6.18 3.25L7 14.14 2 9.27l6.91-1.01L12 2z" fill="currentColor" stroke="currentColor" stroke-width="1.75" stroke-linejoin="round"/></svg>"#;
    svg()
        .data(if filled { FILLED } else { OUTLINE })
        .size(px(side))
        .flex_shrink_0()
        .text_color(color)
        .into_any_element()
}

/// Renders an interactive 5-star (10 half-star step) control with tight zero-gap hitboxes.
/// Clicking any step stops propagation so it never double-triggers row selection/playback.
fn render_inline_half_stars(
    id_prefix: String,
    track_id: String,
    current_steps: Option<u8>,
    record_audit: bool,
    dark: bool,
    actions: LocalPagesActions,
) -> AnyElement {
    let display = current_steps.unwrap_or(0);
    let active_col = rgb(0xf59e0b);
    let dim_col = if dark {
        rgba(0x94a3b855)
    } else {
        rgba(0x64748b55)
    };
    let side = 18.0_f32;
    let container_id = id_prefix.clone();

    let mut strip = div();
    if record_audit {
        strip = strip.on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(container_id.clone(), bounds, cx);
        });
    }
    let mut strip = strip
        .id(SharedString::from(id_prefix.clone()))
        .flex()
        .flex_row()
        .items_center()
        .w(px(side * 5.0))
        .h(px(side));

    for n in 1u8..=5u8 {
        let full = n * 2;
        let half = full - 1;
        let mut star_box = div()
            .size(px(side))
            .relative()
            .flex_shrink_0()
            .child(inline_star_svg(
                side,
                if display >= half { active_col } else { dim_col },
                display >= full,
            ));
        if display == half {
            star_box = star_box.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .w(px(side / 2.0))
                    .h(px(side))
                    .overflow_hidden()
                    .child(inline_star_svg(side, active_col, true)),
            );
        }

        let mut hits = div().absolute().inset_0().flex().flex_row();
        for step in [half, full] {
            let step_id = format!("{id_prefix}-step-{step}");
            let step_audit = step_id.clone();
            let tid = track_id.clone();
            let act = actions.clone();
            let next_steps = if current_steps == Some(step) {
                None
            } else {
                Some(step)
            };
            let mut hit_base = div();
            if record_audit {
                hit_base = hit_base.on_children_prepainted(move |bounds, _, cx| {
                    twilight_ui::audit::record(step_audit.clone(), bounds, cx);
                });
            }
            let hit = hit_base
                .id(SharedString::from(step_id))
                .flex_1()
                .h_full()
                .min_w(px(0.0))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    cx.stop_propagation();
                    act.dispatch(&LocalPagesAction::RateTrack {
                        track_id: tid.clone(),
                        steps: next_steps,
                        token: None,
                    });
                })
                .child(div().size_full());
            hits = hits.child(hit);
        }

        star_box = star_box.child(hits);
        strip = strip.child(star_box);
    }

    strip.into_any_element()
}

fn folder_basename(path: &str) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
        .to_string()
}

impl LocalPagesView {
    pub(super) fn render_song_list(
        &self,
        dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.model.detail_section == LibraryDetailSection::PlaylistDetail
            && self
                .model
                .selected_playlist
                .as_ref()
                .is_some_and(|p| p.is_aggregate)
            && let Some(v) = &self.aggregate_view
            && Some(&v.playlist.id) == self.model.selected_playlist.as_ref().map(|p| &p.id)
        {
            return crate::aggregate_detail::render(self, v, window, cx);
        }
        let artist_page = matches!(self.model.detail_section, LibraryDetailSection::ArtistDetail | LibraryDetailSection::ArtistIdentity)
            && self.artist_profile_panel.is_some();
        if artist_page && self.song_echo_on(window, cx) {
            let search_focus = window.use_keyed_state("sl-search-focus", cx, |_, app| app.focus_handle()).read(cx).clone();
            return self.render_artist_echo(search_focus, window, cx);
        }
        if artist_page && !self.artist_track_section {
            let scroll = self.table_scroll.0.borrow().base_handle.clone();
            let contents = css::surface(div().w_full().min_w_0().flex().flex_col()
                .child(self.artist_profile_panel.as_ref().unwrap().clone())
                .when(self.model.detail_section == LibraryDetailSection::ArtistIdentity, |d| d.child(
                    crate::artist_identity::inline(&self.model.artist_identity, &self.actions, &scroll))), "div", &["table-view"]);
            return self.artist_page_shell(contents.into_any_element(), window, cx);
        }
        let locale = ActiveLocaleState::current(cx);
        let library_width = window.use_keyed_state("library-content-width",cx,|_,_|None::<f32>);
        let narrow_library = library_width.read(cx).unwrap_or(window.viewport_size().width.as_f32())<=640.;
        let search_focus = window
            .use_keyed_state("sl-search-focus", cx, |_, app| app.focus_handle())
            .read(cx)
            .clone();
        let row_hover = if dark {
            rgba(0xffffff0c)
        } else {
            rgba(0x0f172a0a)
        };
        let muted = if dark { rgb(0x8e98ab) } else { rgb(0x64748b) };
        let border_subtle = if dark {
            rgba(0xffffff14)
        } else {
            rgba(0x0f172a14)
        };
        let card_bg = if dark {
            rgba(0x161922aa)
        } else if self.appearance_preview {
            rgb(0xffffff)
        } else {
            rgba(0xffffffd8)
        };
        let pill_bg = if dark {
            rgba(0xffffff0b)
        } else {
            rgba(0x0f172a09)
        };
        let active_row_bg = if dark {
            rgba(0x2563eb26)
        } else {
            rgba(0x2563eb16)
        };
        let active_row_border = if dark {
            rgba(0x60a5fa68)
        } else {
            rgba(0x2563eb66)
        };
        let accent_bg = if dark {
            rgba(0x2563eb2c)
        } else {
            rgba(0x2563eb18)
        };
        let accent_border = if dark {
            rgba(0x60a5fa55)
        } else {
            rgba(0x2563eb48)
        };

        // Dedicated editorial magazine Bento + live Genre Workspace layout for `流派`
        if matches!(
            self.model.detail_section,
            LibraryDetailSection::GenreBrowse | LibraryDetailSection::GenreWorkspace
        ) && self.model.active_genre.is_none()
        {
            if self.song_echo_on(window, cx) {
                return self.render_genre_echo(search_focus, window, cx);
            }
            return self.render_genre_bento(
                dark,
                border_subtle,
                card_bg,
                pill_bg,
                muted,
                search_focus,
                window,
                cx,
            );
        }
        // One genre's own page, in the Echo language.
        if matches!(
            self.model.detail_section,
            LibraryDetailSection::GenreBrowse | LibraryDetailSection::GenreWorkspace
        ) && self.model.active_genre.is_some()
            && self.song_echo_on(window, cx)
        {
            return self.render_genre_detail_echo(search_focus, window, cx);
        }

        let catalog = self.model.song_display_mode == SongListDisplayMode::Table
            && self.model.detail_section == LibraryDetailSection::Tracks
            && self.model.curation.active_folder.is_none();
        let folder_detail=self.model.song_display_mode==SongListDisplayMode::Table && self.model.curation.active_folder.is_some() && self.model.detail_section==LibraryDetailSection::Tracks;
        let artist_songs=artist_page && self.artist_track_section;
        let catalog_rows=catalog||folder_detail||artist_songs;
        if self.model.song_display_mode == SongListDisplayMode::Table
            && self.model.detail_section == LibraryDetailSection::PlaylistDetail
            && self.model.selected_playlist.as_ref().is_some_and(|p| !p.is_aggregate && p.external_source_label.is_none())
        {
            return crate::manual_tools::detail(self, dark, window, cx);
        }
        if self.model.detail_section == LibraryDetailSection::Tracks {
            let kind = match self.model.song_display_mode {
                SongListDisplayMode::AlbumGrid => Some(super::collection_grid::Kind::Albums),
                SongListDisplayMode::ArtistGrid => Some(super::collection_grid::Kind::Artists),
                SongListDisplayMode::FolderGrid => Some(super::collection_grid::Kind::Folders),
                _ => None,
            };
            if let Some(kind) = kind { return self.classification_page(kind, search_focus.clone(), window, cx); }
        }
        if catalog && self.song_echo_on(window, cx) {
            return self.render_song_echo(search_focus.clone(), window, cx);
        }
        if self.model.detail_section == LibraryDetailSection::AlbumDetail
            && self.model.song_display_mode == SongListDisplayMode::Table
            && let Some(album) = self.model.selected_album.clone()
            && self.song_echo_on(window, cx)
        {
            return self.render_album_echo(&album, search_focus.clone(), window, cx);
        }
        let tracks = self.model.tracks.clone();
        let selected_ranges = self.selection.selected_ranges.clone();
        let active_track_id = self.model.active_track_id.clone();
        let active_letter = self.model.curation.active_letter;
        let actions_row = self.actions.clone();
        let online_labels=self.online_catalog.as_ref().map(|s|s.labels.clone());
        let act_search = self.actions.clone();
        let act_play_all = self.actions.clone();
        let act_shuffle = self.actions.clone();
        let act_refresh = self.actions.clone();
        let act_manage = self.actions.clone();
        let act_import = self.actions.clone();
        let act_filter = self.actions.clone();
        let act_online = self.actions.clone();
        let act_sort = self.actions.clone();
        let act_exploration = self.actions.clone();
        let act_ratings = self.actions.clone();
        let act_prefs = self.actions.clone();
        let act_versions = self.actions.clone();

        let query_lc = self.model.search_query.trim().to_lowercase();
        let filtered: Vec<(usize, LibraryTrackItem)> = tracks
            .into_iter()
            .enumerate()
            .filter(|(_, t)| {
                let q_ok = query_lc.is_empty()
                    || t.title.to_lowercase().contains(&query_lc)
                    || t.artist.to_lowercase().contains(&query_lc)
                    || t.album.to_lowercase().contains(&query_lc);
                let l_ok = self.library_rows.is_some()
                    || active_letter
                        .is_none_or(|ch| initial_letter_bucket(&t.title) == ch);
                q_ok && l_ok
            })
            .collect();

        let filtered_count = self
            .library_rows
            .as_ref()
            .map_or(filtered.len(), |source| source.total);
        let _vis_range = compute_virtual_table_range(
            filtered_count,
            0.0,
            600.0,
            0.0,
            SONG_LIST_ROW_HEIGHT_PX as f32,
            SONG_LIST_OVERSCAN_ROWS,
        );
        let _est_cols =
            estimate_grid_columns(self.model.viewport_width_px, self.model.viewport_width_px);

        let sort_label = if self.model.sort_label.is_empty() {
            l(locale, "名称 A-Z", "Name A-Z").to_string()
        } else if locale.is_en() {
            match self.model.sort_label.as_str() {
                "名称 A-Z" => "Name A-Z".to_string(),
                "名称 Z-A" => "Name Z-A".to_string(),
                "最近添加" | "添加时间：最新优先" => "Date Added: Newest".to_string(),
                "添加时间：最旧优先" => "Date Added: Oldest".to_string(),
                "艺术家 A-Z" | "歌手 A-Z" => "Artist A-Z".to_string(),
                "专辑 A-Z" => "Album A-Z".to_string(),
                _ => self.model.sort_label.clone(),
            }
        } else {
            self.model.sort_label.clone()
        };

        // Interactive 27-bucket A-Z + '#' quick-index rail
        let render_az_rail = |counts: Vec<(char, usize)>, current_active: Option<char>| {
            let count_map: std::collections::HashMap<char, usize> = counts.into_iter().collect();
            let mut rail = div()
                .id("sl-az-rail")
                .w(px(24.0))
                .flex_shrink_0()
                .max_h_full()
                .overflow_y_scroll()
                .self_center()
                .py(px(4.0))
                .rounded_full()
                .bg(if dark {
                    rgba(0x161922c8)
                } else {
                    rgba(0xffffffd4)
                })
                .border_1()
                .border_color(border_subtle)
                .flex()
                .flex_col()
                .items_center()
                .gap(px(1.0));
            for ch in AZ_INDEX_BUCKETS {
                let count = count_map.get(&ch).copied().unwrap_or(0);
                let is_active = current_active == Some(ch);
                let has_item = count > 0;
                let clickable = has_item || is_active;
                let audit_id = az_bucket_audit_id(ch);
                let elem_id = audit_id.clone();
                let act_az = self.actions.clone();
                let mut cell = div()
                    .on_children_prepainted(move |bounds, _, cx| {
                        twilight_ui::audit::record(audit_id.clone(), bounds, cx);
                    })
                    .id(SharedString::from(elem_id))
                    .w(px(16.0))
                    .h(px(13.0))
                    .flex_shrink_0()
                    .rounded(px(4.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(8.5))
                    .font_weight(if is_active || has_item {
                        FontWeight::BOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .bg(if is_active {
                        rgb(0x3b82f6)
                    } else {
                        rgba(0x00000000)
                    })
                    .text_color(if is_active {
                        rgb(0xffffff)
                    } else if has_item {
                        if dark { rgb(0xe2e8f0) } else { rgb(0x1e293b) }
                    } else {
                        muted
                    })
                    .when(!clickable, |d| d.opacity(0.35))
                    .child(ch.to_string());
                if clickable {
                    cell = cell
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            act_az.dispatch(&LocalPagesAction::Curation(
                                CurationAction::SetInitialLetter(if is_active {
                                    None
                                } else {
                                    Some(ch)
                                }),
                            ));
                        });
                }
                rail = rail.child(cell);
            }
            rail
        };

        let folder_search_width = (window.viewport_size().width.as_f32() * 0.32).clamp(180., 410.);
        let folder_search = || {
            let actions = self.actions.clone();

            div().w(px(folder_search_width)).max_w_full().child(
                SearchField::new("sl-search", self.model.search_query.clone())
                    .placeholder(l(
                        locale,
                        "搜索歌曲、歌手、专辑或文件夹",
                        "Search tracks, artists, albums, or folders",
                    ))
                    .track_focus(search_focus.clone())
                    .on_change(move |q,_,_|actions.dispatch(&LocalPagesAction::SetSearchQuery(q)))
            ).into_any_element()
        };
        let search_bar = |show_online_toggle: bool| {
            let show_online_toggle = show_online_toggle && !self.appearance_preview;
            css::surface(div()
                .flex()
                .flex_row()
                .items_center()
                .h(px(36.0))
                .w(px((window.viewport_size().width.as_f32()*0.32).clamp(260.,420.))).max_w_full()
                .when(narrow_library,|d|d.w_full().flex_shrink_0())
                .px(px(14.0))
                .gap(px(8.0))
                .rounded_full()
                .bg(if dark {
                    rgba(0x10141ee0)
                } else {
                    rgba(0xffffffe8)
                })
                .border_1()
                .border_color(if dark {
                    rgba(0x3b82f636)
                } else {
                    rgba(0x0f172a1c)
                })
                .child(
                    div().on_children_prepainted(|b,_,cx|twilight_ui::audit::record("catalog-search-input".into(),b,cx))
                        .flex_1().min_w_0()
                        .child(
                            twilight_ui::BohrInput::new("sl-search", self.model.search_query.clone())
                                .font_size(13.).prefix_icon(ThemeIconSlot::LibrarySearch).clearable(true)
                                .h(px(34.)).px(px(0.)).bg(gpui::transparent_black()).border_0().rounded_none()
                                .placeholder(l(
                                    locale,
                                    "搜索歌曲、歌手、专辑或文件夹",
                                    "Search tracks, artists, albums, or folders",
                                ))
                                .track_focus(search_focus.clone())
                                .on_change(move |q, _w, _cx| {
                                    act_search.dispatch(&LocalPagesAction::SetSearchQuery(q));
                                }),
                        ),
                )
                .when(show_online_toggle, |this| {
                    let online_on = self.model.online_search_enabled;
                    let online_key=self.actions.clone();
                    let act_on = act_online.clone();
                    this.child(div().w(px(1.0)).h(px(16.0)).bg(border_subtle))
                        .child(
                            div()
                                .on_children_prepainted(|bounds, _, cx| {
                                    twilight_ui::audit::record(
                                        "sl-online-search-toggle".to_string(),
                                        bounds,
                                        cx,
                                    );
                                })
                                .id("sl-online-search-toggle").role(gpui::Role::CheckBox).aria_label(l(locale, "搜索网络歌曲", "Search Online Tracks")).aria_toggled(online_on.into()).tab_index(0)
                                .on_key_down(move|ev,w,cx| if matches!(ev.keystroke.key.as_str(),"space"|" "){if !ev.is_held{online_key.dispatch(&LocalPagesAction::ToggleOnlineSearch);}w.prevent_default();cx.stop_propagation();})
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(7.0))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                    act_on.dispatch(&LocalPagesAction::ToggleOnlineSearch);
                                })
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if dark {
                                            rgb(0xdbe2f0)
                                        } else {
                                            rgb(0x334155)
                                        })
                                        .child(l(locale, "网络搜索", "Online Search")),
                                )
                                .child(
                                    div()
                                        .w(px(34.0))
                                        .h(px(19.0))
                                        .rounded_full()
                                        .px(px(2.0))
                                        .bg(if online_on {
                                            rgb(0x3b82f6)
                                        } else if dark {
                                            rgba(0xffffff24)
                                        } else {
                                            rgba(0x0f172a24)
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_end()
                                        .when(!online_on, |s| s.justify_start())
                                        .child(
                                            div().size(px(15.0)).rounded_full().bg(rgb(0xffffff)),
                                        ),
                                ),
                        )
                }),"div",&["search-box"])
        };

        let header: AnyElement = match self.model.song_display_mode {
            SongListDisplayMode::Table
                if self.model.detail_section == LibraryDetailSection::PlaylistDetail =>
            {
                let back = self.actions.clone();
                let selected_controls = crate::manual_tools::selected(self);
                let mut lifecycle = div().flex().gap(px(4.));
                if let Some(playlist) = &self.model.selected_playlist {
                    for (id, icon, mode) in [
                        (
                            "playlist-rename",
                            "pencil",
                            crate::dialogs::PlaylistDialogMode::Rename,
                        ),
                        (
                            "playlist-copy",
                            "copy",
                            crate::dialogs::PlaylistDialogMode::Copy,
                        ),
                    ] {
                        let action = self.actions.clone();
                        let playlist_id = playlist.id.clone();
                        lifecycle = lifecycle.child(
                            div()
                                .on_children_prepainted(move |bounds, _, cx| {
                                    twilight_ui::audit::record(id.into(), bounds, cx)
                                })
                                .id(id)
                                .size(px(35.))
                                .rounded(px(8.))
                                .border_1()
                                .border_color(border_subtle)
                                .bg(pill_bg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .on_click(move |_, _, _| {
                                    action.dispatch(&LocalPagesAction::EditPlaylist {
                                        id: playlist_id.clone(),
                                        mode,
                                    })
                                })
                                .child(twilight_ui::icons::prime_icon(icon, px(16.), muted)),
                        );
                    }
                }
                let notice = self
                    .model
                    .maintenance
                    .playlist_action_notice
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_owned);
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_baseline()
                                    .gap(px(12.))
                                    .child(
                                        div()
                                            .text_size(px(30.))
                                            .font_weight(FontWeight::BOLD)
                                            .child(
                                                self.model
                                                    .selected_playlist
                                                    .as_ref()
                                                    .map(|p| p.title.clone())
                                                    .unwrap_or_else(|| l(locale, "歌单", "Playlist").into()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .text_color(muted)
                                            .child(if locale.is_en() {
                                                format!("{filtered_count} tracks")
                                            } else {
                                                format!("{filtered_count} 首歌曲")
                                            }),
                                    )
                                    .child(lifecycle)
                                    .child(
                                        BohrButton::new(
                                            "playlist-back",
                                            l(locale, "全部歌单", "All Playlists"),
                                        )
                                        .on_click(move |_, _, _| {
                                            back.dispatch(&LocalPagesAction::NavigateRoute(
                                                LocalPageRoute::Playlists,
                                            ))
                                        }),
                                    ),
                            )
                            .child(search_bar(false)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(10.))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(10.))
                                    .child(
                                        BohrButton::new(
                                            "playlist-play-all",
                                            if self.model.playlist_playback_pending {
                                                l(locale, "正在准备…", "Preparing…")
                                            } else {
                                                l(locale, "播放全部", "Play All")
                                            },
                                        )
                                        .disabled(
                                            self.model.playlist_playback_pending
                                                || filtered_count == 0,
                                        )
                                        .on_click(move |_, _, _| {
                                            act_play_all
                                                .dispatch(&LocalPagesAction::PlayAllTracks)
                                        }),
                                    )
                                    .child(
                                        BohrButton::new(
                                            "playlist-shuffle",
                                            l(locale, "随机播放", "Shuffle"),
                                        )
                                        .disabled(
                                            self.model.playlist_playback_pending
                                                || filtered_count == 0,
                                        )
                                        .on_click(move |_, _, _| {
                                            act_shuffle.dispatch(
                                                &LocalPagesAction::ShuffleAllTracks,
                                            )
                                        }),
                                    )
                                    .child(crate::manual_tools::sort(self, window, cx))
                                    .child(
                                        BohrButton::new(
                                            "playlist-refresh",
                                            l(locale, "刷新", "Refresh"),
                                        )
                                            .on_click(move |_, _, _| {
                                                act_refresh.dispatch(
                                                    &LocalPagesAction::RefreshLibrary,
                                                )
                                            }),
                                    ),
                            )
                            .child(selected_controls),
                    )
                    .when_some(notice, |this, msg| {
                        this.child(
                            div()
                                .id("playlist-action-notice")
                                .px(px(10.))
                                .py(px(5.))
                                .rounded(px(7.))
                                .bg(accent_bg)
                                .border_1()
                                .border_color(accent_border)
                                .text_size(px(11.5))
                                .child(msg),
                        )
                    })
                    .into_any_element()
            }
            SongListDisplayMode::Table if folder_detail => self.folder_toolbar(folder_search(),dark,window,cx),
            SongListDisplayMode::Table if catalog || artist_songs => {
                super::catalog_table::toolbar(self, search_bar(catalog && !artist_songs).into_any_element(), dark, narrow_library, window, cx)
            }
            SongListDisplayMode::Table => {
                let exp_open =
                    self.model.detail_section == LibraryDetailSection::MusicExploration;
                let ratings_open =
                    self.model.detail_section == LibraryDetailSection::PersonalRatings;
                let prefs_open =
                    self.model.detail_section == LibraryDetailSection::PersonalPreferences;
                let versions_open =
                    self.model.detail_section == LibraryDetailSection::MusicVersions;
                let heading_text = if matches!(
                    self.model.detail_section,
                    LibraryDetailSection::GenreBrowse | LibraryDetailSection::GenreWorkspace
                ) {
                    self.model
                        .active_genre
                        .clone()
                        .unwrap_or_else(|| l(locale, "本地音乐", "Local Music").into())
                } else if let Some(folder) = &self.model.curation.active_folder {
                    folder_basename(folder)
                } else {
                    l(locale, "本地音乐", "Local Music").into()
                };

                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        // Top row: Heading + Sort Pill + Exploration + Search Bar
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_baseline()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .text_size(px(28.0))
                                            .font_weight(FontWeight::BOLD)
                                            .line_height(px(32.0))
                                            .child(heading_text),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(muted)
                                            .child(if locale.is_en() {
                                                format!("{filtered_count} tracks")
                                            } else {
                                                format!("{filtered_count} 首")
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .on_children_prepainted(|bounds, _, cx| {
                                                twilight_ui::audit::record(
                                                    "sl-refresh-btn".to_string(),
                                                    bounds,
                                                    cx,
                                                );
                                            })
                                            .id("sl-refresh-btn")
                                            .w(px(32.0))
                                            .h(px(32.0))
                                            .rounded_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(pill_bg))
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_refresh
                                                    .dispatch(&LocalPagesAction::RefreshLibrary);
                                            })
                                            .child(
                                                div()
                                                    .text_size(px(15.0))
                                                    .text_color(muted)
                                                    .child("↻"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .on_children_prepainted(|bounds, _, cx| {
                                                twilight_ui::audit::record(
                                                    "sl-sort-pill".to_string(),
                                                    bounds,
                                                    cx,
                                                );
                                            })
                                            .id("sl-sort-pill")
                                            .px(px(12.0))
                                            .py(px(6.5))
                                            .rounded(px(9.0))
                                            .bg(pill_bg)
                                            .border_1()
                                            .border_color(border_subtle)
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(10.0))
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_sort
                                                    .dispatch(&LocalPagesAction::CycleSortOrder);
                                            })
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(sort_label.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(muted)
                                                    .child("⌄"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .on_children_prepainted(|bounds, _, cx| {
                                                twilight_ui::audit::record(
                                                    "sl-exploration-open".to_string(),
                                                    bounds,
                                                    cx,
                                                );
                                            })
                                            .id("sl-exploration-open")
                                            .px(px(12.0))
                                            .py(px(6.5))
                                            .rounded_full()
                                            .bg(if exp_open { accent_bg } else { pill_bg })
                                            .border_1()
                                            .border_color(if exp_open {
                                                accent_border
                                            } else {
                                                border_subtle
                                            })
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_exploration.dispatch(
                                                    &LocalPagesAction::SetDetailSection(
                                                        if exp_open {
                                                            LibraryDetailSection::Tracks
                                                        } else {
                                                            LibraryDetailSection::MusicExploration
                                                        },
                                                    ),
                                                );
                                            })
                                            .child(l(locale, "音乐探索", "Explore")),
                                    )
                                    .child(search_bar(false)),
                            ),
                    )
                    .child(
                        // Second row: Play/Shuffle + Quick Views | Import + Library Manage + Filter
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .on_children_prepainted(|bounds, _, cx| {
                                                twilight_ui::audit::record(
                                                    "sl-play-all".to_string(),
                                                    bounds,
                                                    cx,
                                                );
                                            })
                                            .id("sl-play-all")
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(7.0))
                                            .px(px(14.0))
                                            .py(px(6.0))
                                            .rounded_full()
                                            .bg(pill_bg)
                                            .border_1()
                                            .border_color(border_subtle)
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_play_all
                                                    .dispatch(&LocalPagesAction::PlayAllTracks);
                                            })
                                            .child(
                                                ThemeIcon::new(ThemeIconSlot::PlaybackPlay)
                                                    .size(px(12.0)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(l(locale, "播放全部", "Play All")),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .on_children_prepainted(|bounds, _, cx| {
                                                twilight_ui::audit::record(
                                                    "sl-shuffle".to_string(),
                                                    bounds,
                                                    cx,
                                                );
                                            })
                                            .id("sl-shuffle")
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(7.0))
                                            .px(px(14.0))
                                            .py(px(6.0))
                                            .rounded_full()
                                            .bg(pill_bg)
                                            .border_1()
                                            .border_color(border_subtle)
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_shuffle
                                                    .dispatch(&LocalPagesAction::ShuffleAllTracks);
                                            })
                                            .child(
                                                ThemeIcon::new(ThemeIconSlot::LibraryShuffle)
                                                    .size(px(12.0)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(l(locale, "随机播放", "Shuffle")),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .on_children_prepainted(|bounds, _, cx| {
                                                twilight_ui::audit::record(
                                                    "sl-open-ratings".to_string(),
                                                    bounds,
                                                    cx,
                                                );
                                            })
                                            .id("sl-open-ratings")
                                            .px(px(11.0))
                                            .py(px(5.5))
                                            .rounded_full()
                                            .bg(if ratings_open { accent_bg } else { pill_bg })
                                            .border_1()
                                            .border_color(if ratings_open {
                                                accent_border
                                            } else {
                                                border_subtle
                                            })
                                            .text_size(px(11.5))
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_ratings.dispatch(
                                                    &LocalPagesAction::SetDetailSection(
                                                        if ratings_open {
                                                            LibraryDetailSection::Tracks
                                                        } else {
                                                            LibraryDetailSection::PersonalRatings
                                                        },
                                                    ),
                                                );
                                            })
                                            .child(l(locale, "个人评分", "Ratings")),
                                    )
                                    .child(
                                        div()
                                            .on_children_prepainted(|bounds, _, cx| {
                                                twilight_ui::audit::record(
                                                    "sl-open-preferences".to_string(),
                                                    bounds,
                                                    cx,
                                                );
                                            })
                                            .id("sl-open-preferences")
                                            .px(px(11.0))
                                            .py(px(5.5))
                                            .rounded_full()
                                            .bg(if prefs_open { accent_bg } else { pill_bg })
                                            .border_1()
                                            .border_color(if prefs_open {
                                                accent_border
                                            } else {
                                                border_subtle
                                            })
                                            .text_size(px(11.5))
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_prefs.dispatch(
                                                    &LocalPagesAction::SetDetailSection(
                                                        if prefs_open {
                                                            LibraryDetailSection::Tracks
                                                        } else {
                                                            LibraryDetailSection::PersonalPreferences
                                                        },
                                                    ),
                                                );
                                            })
                                            .child(l(locale, "偏好", "Preferences")),
                                    )
                                    .child(
                                        div()
                                            .on_children_prepainted(|bounds, _, cx| {
                                                twilight_ui::audit::record(
                                                    "sl-open-versions".to_string(),
                                                    bounds,
                                                    cx,
                                                );
                                            })
                                            .id("sl-open-versions")
                                            .px(px(11.0))
                                            .py(px(5.5))
                                            .rounded_full()
                                            .bg(if versions_open { accent_bg } else { pill_bg })
                                            .border_1()
                                            .border_color(if versions_open {
                                                accent_border
                                            } else {
                                                border_subtle
                                            })
                                            .text_size(px(11.5))
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_versions.dispatch(
                                                    &LocalPagesAction::SetDetailSection(
                                                        if versions_open {
                                                            LibraryDetailSection::Tracks
                                                        } else {
                                                            LibraryDetailSection::MusicVersions
                                                        },
                                                    ),
                                                );
                                            })
                                            .child(l(locale, "版本", "Versions")),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .on_children_prepainted(|bounds, _, cx| {
                                                twilight_ui::audit::record(
                                                    "sl-import-open".to_string(),
                                                    bounds,
                                                    cx,
                                                );
                                            })
                                            .id("sl-import-open")
                                            .px(px(12.0))
                                            .py(px(6.0))
                                            .rounded_full()
                                            .bg(accent_bg)
                                            .border_1()
                                            .border_color(accent_border)
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_import.dispatch(&LocalPagesAction::Curation(
                                                    CurationAction::OpenImportDialog,
                                                ));
                                            })
                                            .child(l(locale, "导入音乐", "Import Music")),
                                    )
                                    .child(
                                        div()
                                            .on_children_prepainted(|bounds, _, cx| {
                                                twilight_ui::audit::record(
                                                    "sl-manage-pill".to_string(),
                                                    bounds,
                                                    cx,
                                                );
                                            })
                                            .id("sl-manage-pill")
                                            .px(px(12.0))
                                            .py(px(6.0))
                                            .rounded_full()
                                            .bg(pill_bg)
                                            .border_1()
                                            .border_color(border_subtle)
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_manage
                                                    .dispatch(&LocalPagesAction::OpenImportSettings);
                                            })
                                            .child(ui_svg_icon(
                                                ui_svgs::SLIDERS_HORIZONTAL,
                                                px(12.5),
                                                muted,
                                            ))
                                            .child(l(locale, "库管理  ⌄", "Manage Library  ⌄")),
                                    )
                                    .child(
                                        div()
                                            .on_children_prepainted(|bounds, _, cx| {
                                                twilight_ui::audit::record(
                                                    "sl-filter-pill".to_string(),
                                                    bounds,
                                                    cx,
                                                );
                                            })
                                            .id("sl-filter-pill")
                                            .px(px(12.0))
                                            .py(px(6.0))
                                            .rounded_full()
                                            .bg(pill_bg)
                                            .border_1()
                                            .border_color(border_subtle)
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_filter.dispatch(
                                                    &LocalPagesAction::SetDetailSection(
                                                        LibraryDetailSection::MusicFocus,
                                                    ),
                                                );
                                            })
                                            .child(ui_svg_icon(
                                                ui_svgs::FILTER_FUNNEL,
                                                px(12.5),
                                                muted,
                                            ))
                                            .child(l(locale, "筛选器  ⌄", "Filters  ⌄")),
                                    ),
                            ),
                    )
                    .when(
                        self.model.detail_section == LibraryDetailSection::Tracks,
                        |this| this.child(self.render_song_list_maintenance_strip(dark, locale)),
                    )
                    .into_any_element()
            }
            SongListDisplayMode::FolderGrid => div()
                .flex()
                .flex_row().flex_wrap().min_h(px(56.))
                .items_center()
                .justify_between()
                .gap(px(16.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_baseline()
                        .gap(px(12.0))
                        .child(
                            div()
                                .text_size(px(36.0))
                                .font_weight(FontWeight::EXTRA_BOLD)
                                .child(l(locale, "文件夹", "Folders")),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(muted)
                                .child(if locale.is_en() {
                                    format!("{} folders", self.model.curation.folders.len())
                                } else {
                                    format!(
                                        "共 {} 个文件夹",
                                        self.model.curation.folders.len()
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .on_children_prepainted(|bounds, _, cx| {
                                    twilight_ui::audit::record(
                                        "sl-folder-refresh".to_string(),
                                        bounds,
                                        cx,
                                    );
                                })
                                .id("sl-folder-refresh")
                                .w(px(32.0))
                                .h(px(32.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(pill_bg))
                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                    act_refresh.dispatch(&LocalPagesAction::RefreshLibrary);
                                })
                                .child(div().text_size(px(15.0)).text_color(muted).child("↻")),
                        )
                        .child(folder_search()),
                )
                .into_any_element(),
            SongListDisplayMode::AlbumGrid | SongListDisplayMode::ArtistGrid => self.collection_toolbar(folder_search(), window, cx),
        };


        let table_utility_cards: Option<AnyElement> = if self.appearance_preview {
            None
        } else if self.model.curation.legacy_focus_ast.is_some() && self.model.curation.legacy_focus_editable {
            Some(self.render_legacy_focus_controls(card_bg,border_subtle,pill_bg,window,cx).into_any_element())
        } else if catalog {
            Some(super::catalog_table::closed_drawers(self,window,cx))
        } else if !folder_detail && self.model.song_display_mode
            == SongListDisplayMode::Table
            && self.model.detail_section != LibraryDetailSection::PlaylistDetail
        {
            let focus_open = self.model.detail_section == LibraryDetailSection::MusicFocus;
            let tags_open = self.model.detail_section == LibraryDetailSection::MusicTags;
            Some(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(12.0))
                    .w_full()
                    .child(self.render_tags_utility_card(
                        dark,
                        card_bg,
                        border_subtle,
                        pill_bg,
                        muted,
                        tags_open,
                        locale,
                    ))
                    .child(self.render_focus_utility_card(
                        dark,
                        card_bg,
                        border_subtle,
                        pill_bg,
                        muted,
                        focus_open,
                        window,
                        cx,
                    ))
                    .into_any_element(),
            )
        } else {
            None
        };

        // Bulk Selection Toolbar when > 1 track is selected
        let mut bulk_toolbar: Option<AnyElement> =
            if catalog_rows && self.selection.selected_count()>0 {
                Some(super::catalog_table::selection_bar(self,window,cx))
            } else if self.model.song_display_mode == SongListDisplayMode::Table
                && self.selection.selected_count() > usize::from(!catalog_rows)
            {
                let count = self.selection.selected_count();
                let bulk_btn = |id: &'static str,
                                label: &'static str,
                                action: LocalPagesAction,
                                danger: bool| {
                    let act = self.actions.clone();
                    div()
                        .on_children_prepainted(move |bounds, _, cx| {
                            twilight_ui::audit::record(id.to_string(), bounds, cx);
                        })
                        .id(id)
                        .px(px(9.0))
                        .py(px(4.5))
                        .rounded(px(7.0))
                        .bg(if danger { rgba(0xef444422) } else { pill_bg })
                        .border_1()
                        .border_color(if danger {
                            rgba(0xef444455)
                        } else {
                            border_subtle
                        })
                        .text_size(px(11.5))
                        .text_color(if danger {
                            rgb(0xf87171)
                        } else if dark {
                            rgb(0xf8fafc)
                        } else {
                            rgb(0x111827)
                        })
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            act.dispatch(&action);
                        })
                        .child(label)
                };

                Some(
                    div()
                        .on_children_prepainted(|bounds, _, cx| {
                            twilight_ui::audit::record("sl-bulk-toolbar".to_string(), bounds, cx);
                        })
                        .id("sl-bulk-toolbar")
                        .px(px(14.0))
                        .py(px(8.0))
                        .rounded(px(10.0))
                        .bg(accent_bg)
                        .border_1()
                        .border_color(accent_border)
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(if locale.is_en() {
                                    format!("{count} selected")
                                } else {
                                    format!("已选择 {count} 首")
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.0))
                                .when(catalog_rows && self.library_rows.is_some(), |d|d.child(bulk_btn(
                                    "sl-bulk-all",
                                    l(locale, "选中全部查询结果", "Select All Matching"),
                                    LocalPagesAction::SelectWholeCatalog,
                                    false,
                                )))
                                .child(bulk_btn(
                                    "sl-bulk-queue-add",
                                    l(locale, "添加到播放队列", "Add to Queue"),
                                    LocalPagesAction::Curation(CurationAction::BulkQueueAdd),
                                    false,
                                ))
                                .child(bulk_btn(
                                    "sl-bulk-play-next",
                                    l(locale, "下一首播放", "Play Next"),
                                    LocalPagesAction::Curation(CurationAction::BulkPlayNext),
                                    false,
                                ))
                                .child(bulk_btn(
                                    "sl-bulk-favorite",
                                    l(locale, "喜欢", "Favorite"),
                                    LocalPagesAction::Curation(CurationAction::BulkFavorite),
                                    false,
                                ))
                                .child(bulk_btn(
                                    "sl-bulk-ban",
                                    l(locale, "禁播", "Ban"),
                                    LocalPagesAction::Curation(CurationAction::BulkBan),
                                    false,
                                ))
                                .child(bulk_btn(
                                    "sl-bulk-add-playlist",
                                    l(locale, "添加到歌单", "Add to Playlist"),
                                    LocalPagesAction::Curation(CurationAction::BulkAddPlaylist),
                                    false,
                                ))
                                .child(bulk_btn(
                                    "sl-bulk-tags",
                                    l(locale, "打标签", "Edit Tags"),
                                    LocalPagesAction::SetDetailSection(
                                        LibraryDetailSection::MusicTags,
                                    ),
                                    false,
                                ))
                                .child(bulk_btn(
                                    "sl-bulk-remove",
                                    l(locale, "从音乐库移除", "Remove from Library"),
                                    LocalPagesAction::Curation(
                                        CurationAction::BulkRemoveFromLibrary,
                                    ),
                                    true,
                                ))
                                .when(catalog_rows, |d| {
                                    d.child(bulk_btn(
                                        "sl-bulk-trash",
                                        l(locale, "移到回收站", "Move to Trash"),
                                        LocalPagesAction::Curation(CurationAction::BulkMoveToTrash),
                                        true,
                                    ))
                                })
                                .child(bulk_btn(
                                    "sl-bulk-clear",
                                    l(locale, "取消选择", "Clear Selection"),
                                    LocalPagesAction::Curation(CurationAction::BulkClearSelection),
                                    false,
                                )),
                        )
                        .into_any_element(),
                )
            } else {
                None
            };

        let album = self.model.selected_album.as_ref().filter(|_| {
            self.model.detail_section == LibraryDetailSection::AlbumDetail
                && self.model.song_display_mode == SongListDisplayMode::Table
        });
        let is_album = album.is_some();
        let body: AnyElement = match self.model.song_display_mode {
            SongListDisplayMode::Table if catalog_rows && filtered_count == 0 => {
                let state=if folder_detail{&self.model.curation.folder_view}else{&self.model.catalog_view};
                let narrowed = !self.model.search_query.trim().is_empty() || state.filters.count()>0;
                let empty_theme=twilight_ui::ActiveThemeState::for_window(window,cx).cloned().unwrap_or_default();
                css::surface(div().mx(px(14.)).py(px(48.)).px(px(20.)).rounded(px(16.)).bg(card_bg).flex().flex_col().items_center().gap(px(8.))
                    .border_1().border_color(rgba(0xffffff94)).shadow(empty_theme.tokens.shadows("material.glassShadow"))
                    .when(self.appearance_preview,|d|d.mx(px(0.)).py(px(0.)).h(window.viewport_size().height*0.6).justify_center().rounded(px(18.)))
                    .child(div().mb(px(8.)).child(ThemeIcon::new(ThemeIconSlot::LibraryEmpty).size(px(44.)).color(empty_theme.tokens.color("library.icon"))))
                    .child(css::surface(div().text_size(px(18.)).text_color(empty_theme.tokens.color("color.neutral.700")).font_weight(FontWeight::BOLD).child(if narrowed {
                        l(locale, "没有匹配的歌曲", "No Matching Tracks")
                    } else {
                        l(locale, "暂无歌曲", "No Tracks Yet")
                    }),"p",&["empty-text"]))
                    .child(css::surface(div().text_size(px(13.)).text_color(empty_theme.tokens.color("color.neutral.500")).child(if narrowed {
                        l(
                            locale,
                            "请更改搜索内容或清除筛选条件。",
                            "Try changing your search query or clearing filters.",
                        )
                    } else {
                        l(
                            locale,
                            "打开左侧菜单，点击「导入歌曲」添加本地音乐。",
                            "Open the left sidebar and click \"Import Music\" to add local tracks.",
                        )
                    }),"p",&["empty-hint"])),"div",&["empty-state"])
                    .into_any_element()
            }
            SongListDisplayMode::Table => {
                let table_letter_counts = if !self.model.curation.letter_counts.is_empty() {
                    self.model.curation.letter_counts.clone()
                } else {
                    compute_letter_counts(filtered.iter().map(|(_, t)| t.title.as_str()))
                };

                let items_arc = Arc::new(filtered);
                let library_rows = self.library_rows.clone();
                let row_cache = self.row_cache.clone();
                let row_owner = cx.entity_id();
                let ranges_arc = Arc::new(selected_ranges);
                let active_id_arc = Arc::new(active_track_id);

                let selected_cnt = self.selection.selected_count();
                let all_selected = filtered_count > 0 && selected_cnt >= filtered_count;
                let partial_selected = selected_cnt > 0 && !all_selected;
                let act_select_all = self.actions.clone();

                let col_head = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .px(px(22.0))
                    .py(px(11.0))
                    .gap(px(14.0))
                    .border_b_1()
                    .border_color(border_subtle)
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted)
                    .child(
                        div()
                            .w(px(54.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .on_children_prepainted(|bounds, _, cx| {
                                        twilight_ui::audit::record(
                                            "sl-select-all".to_string(),
                                            bounds,
                                            cx,
                                        );
                                    })
                                    .id("sl-select-all")
                                    .size(px(18.0))
                                    .rounded(px(4.0))
                                    .bg(if all_selected || partial_selected {
                                        rgb(0x3b82f6)
                                    } else {
                                        pill_bg
                                    })
                                    .border_1()
                                    .border_color(if all_selected || partial_selected {
                                        rgb(0x60a5fa)
                                    } else {
                                        border_subtle
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(0xffffff))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_select_all.dispatch(&LocalPagesAction::Curation(
                                            CurationAction::ToggleSelectAll,
                                        ));
                                    })
                                    .child(if all_selected {
                                        "✓"
                                    } else if partial_selected {
                                        "−"
                                    } else {
                                        " "
                                    }),
                            )
                            .child("#"),
                    )
                    .child(div().w(px(40.0)))
                    .child(div().flex_1().child(l(locale, "标题", "Title")))
                    .child(div().w(px(220.0)).child(l(locale, "专辑", "Album")))
                    .child(div().w(px(108.0)).child(l(locale, "评分", "Rating")))
                    .child(div().w(px(116.0)).flex().justify_end().child(l(locale, "时长", "Duration")));

                let col_head = if catalog_rows {
                    super::catalog_table::heading_height(selected_cnt > 0, dark,if self.appearance_preview{34.}else{39.4375}, cx).into_any_element()
                } else { col_head.into_any_element() };
                let render_rows = move |range: std::ops::Range<usize>, _w: &mut Window, _cx: &mut gpui::App| {
                        let rows = if let Some(source) = &library_rows {
                            match row_cache.get(source, range.clone(), row_owner, &actions_row, _w, _cx) {
                                Ok(rows) => rows.into_iter().map(|row| row.map(|pair| (pair.0, pair))).collect::<Vec<_>>(),
                                Err(error) => {
                                    let message = match error {
                                        RowsReadError::Stale =>
                                            l(locale, "正在刷新歌曲列表…", "Refreshing track list…").to_string(),
                                        RowsReadError::Failed(message) => message,
                                    };
                                    return range
                                        .enumerate()
                                        .map(|(offset, _)| {
                                            div()
                                                .h(px(SONG_LIST_ROW_HEIGHT_PX as f32))
                                                .when(offset == 0, |d| d.child(message.clone()))
                                                .into_any_element()
                                        })
                                        .collect();
                                }
                            }
                        } else {
                            range
                                .map(|idx| {
                                    items_arc.get(idx).map(|(original, track)| (idx, (*original, Arc::new(track.clone()))))
                                })
                                .collect()
                        };
                        rows.iter()
                            .map(|row| {
                                let Some((idx, (orig_idx, track))) = row else {
                                    return div().w_full().h(px(SONG_LIST_ROW_HEIGHT_PX as f32)).into_any_element();
                                };
                                let is_sel = ranges_arc
                                    .iter()
                                    .any(|&(s, e)| *orig_idx >= s && *orig_idx < e);
                                let is_active = active_id_arc.as_deref() == Some(track.id.as_str());
                                if is_album {
                                    let compact=album_detail::content_width(_w,_cx)<=640.;
                                    return super::catalog_table::album_row(track,*idx,*orig_idx,selected_cnt>0,is_sel,is_active,dark,&actions_row,_w,_cx,compact);
                                }
                                if catalog_rows {
                                    return super::catalog_table::row(track, *idx, *orig_idx, selected_cnt > 0,
                                        is_sel, is_active, dark, online_labels.as_ref().and_then(|s|s.get(&track.id)).cloned(), None, &actions_row, _w, _cx);
                                }
                                let tid = track.id.clone();
                                let tid_rate = track.id.clone();
                                let act = actions_row.clone();
                                let act_rate = actions_row.clone();
                                let fmt_badge = if track.format_badge.trim().is_empty() {
                                    String::new()
                                } else {
                                    track.format_badge.clone()
                                };
                                let total_secs = track.duration_sec.max(0.0).floor() as u64;
                                let dur_padded =
                                    format!("{:02}:{:02}", total_secs / 60, total_secs % 60);
                                let track_steps = track.rating_steps.or_else(|| {
                                    (track.rating > 0).then_some(track.rating.min(5) * 2)
                                });

                                let row_index = *orig_idx;
                                let audit_id = format!("sl-row-{idx}");
                                let mut row = div()
                                    .on_children_prepainted(move |bounds, _, cx| {
                                        twilight_ui::audit::record(audit_id.clone(), bounds, cx)
                                    })
                                    .id(SharedString::from(format!("sl-row-{idx}")))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .h(px(SONG_LIST_ROW_HEIGHT_PX as f32))
                                    .w_full()
                                    .px(px(14.0))
                                    .gap(px(14.0))
                                    .rounded(px(10.0))
                                    .bg(if is_active {
                                        active_row_bg
                                    } else if is_sel {
                                        rgba(0x3b82f618)
                                    } else {
                                        rgba(0x00000000)
                                    })
                                    .hover(move |s| if is_active { s } else { s.bg(row_hover) })
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        act.track_context_handler(tid.clone(), Some(row_index)),
                                    )
                                    .on_mouse_down(MouseButton::Left, move |ev, _w, _cx| {
                                        act.dispatch(&LocalPagesAction::TrackClick {
                                            track_id: tid.clone(),
                                            row_index: Some(row_index),
                                            count: ev.click_count,
                                            control: ev.modifiers.control,
                                            shift: ev.modifiers.shift,
                                        });
                                    });
                                if is_active {
                                    row = row.border_1().border_color(active_row_border);
                                }
                                let stars_el = render_inline_half_stars(
                                    format!("sl-row-{idx}-rating"),
                                    tid_rate,
                                    track_steps,
                                    *idx < 20,
                                    dark,
                                    act_rate,
                                );
                                let tid_check = track.id.clone();
                                let act_check = actions_row.clone();
                                let check_id = format!("sl-row-{idx}-check");
                                let check_audit = check_id.clone();
                                let mut check_box = div();
                                if *idx < 20 {
                                    check_box = check_box.on_children_prepainted(move |bounds, _, cx| {
                                        twilight_ui::audit::record(check_audit.clone(), bounds, cx);
                                    });
                                }
                                let check_box = check_box
                                    .id(SharedString::from(check_id))
                                    .size(px(16.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(if is_sel {
                                        rgb(0x60a5fa)
                                    } else {
                                        border_subtle
                                    })
                                    .bg(if is_sel {
                                        rgb(0x3b82f6)
                                    } else {
                                        rgba(0x00000000)
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(10.0))
                                    .text_color(rgb(0xffffff))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |ev, _w, cx| {
                                        cx.stop_propagation();
                                        act_check.dispatch(&LocalPagesAction::TrackClick {
                                            track_id: tid_check.clone(),
                                            row_index: Some(row_index),
                                            count: 1,
                                            control: true,
                                            shift: ev.modifiers.shift,
                                        });
                                    })
                                    .child(if is_sel { "✓" } else { "" });

                                div()
                                    .px(px(8.0))
                                    .w_full()
                                    .child(
                                        row.child(
                                            div()
                                                .w(px(54.0))
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(check_box)
                                                .child(if is_active {
                                                    ThemeIcon::new(ThemeIconSlot::PlaybackVolume)
                                                        .size(px(15.0))
                                                        .color(rgb(0x60a5fa))
                                                        .into_any_element()
                                                } else {
                                                    div()
                                                        .text_size(px(12.0))
                                                        .text_color(muted)
                                                        .child(format!("{}", idx + 1))
                                                        .into_any_element()
                                                }),
                                        )
                                        .child(
                                            CoverImg::new(track.cover_url.clone(), px(40.0), px(8.0))
                                                .cached_thumbnail(),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .gap(px(2.0))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap(px(6.0))
                                                        .child(
                                                            div()
                                                                .text_size(px(13.5))
                                                                .font_weight(FontWeight::BOLD)
                                                                .text_color(if is_active {
                                                                    rgb(0x60a5fa)
                                                                } else if dark {
                                                                    rgb(0xf8fafc)
                                                                } else {
                                                                    rgb(0x0f172a)
                                                                })
                                                                .text_ellipsis()
                                                                .child(track.title.clone()),
                                                        )
                                                        .when(track.explicit, |d| {
                                                            d.child(ExplicitBadge)
                                                        }),
                                                )
                                                .child(if !track.local_artist_links.is_empty() {
                                                    super::catalog_table::local_artist_names(track, *idx, &actions_row, muted.into())
                                                } else {
                                                    div()
                                                        .text_size(px(11.5))
                                                        .text_color(muted)
                                                        .text_ellipsis()
                                                        .child(track.artist.clone()).into_any_element()
                                                }),
                                        )
                                        .child(
                                            div()
                                                .w(px(220.0))
                                                .text_size(px(12.0))
                                                .text_color(muted)
                                                .text_ellipsis()
                                                .child(track.album.clone()),
                                        )
                                        .child(
                                            div()
                                                .w(px(108.0))
                                                .flex()
                                                .items_center()
                                                .child(stars_el),
                                        )
                                        .child(
                                            div()
                                                .w(px(116.0))
                                                .flex()
                                                .flex_col()
                                                .items_end()
                                                .gap(px(2.0))
                                                .child(
                                                    div()
                                                        .text_size(px(12.0))
                                                        .text_color(if dark {
                                                            rgb(0xcbd5e1)
                                                        } else {
                                                            rgb(0x334155)
                                                        })
                                                        .child(dur_padded),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(10.0))
                                                        .text_color(muted.opacity(0.8))
                                                        .child(fmt_badge),
                                                ),
                                        ),
                                    )
                                    .into_any_element()
                            })
                            .collect()
                    };
                if let Some(album)=album {
                    let rows=css::PageRows::new(filtered_count,render_rows,self.table_scroll.clone(),self.library_table_geometry.clone());
                    return album_detail::render(self,album,rows,filtered_count,dark,window,cx);
                }
                if catalog_rows {
                    let rows=css::PageRows::new(filtered_count,render_rows,self.table_scroll.clone(),self.library_table_geometry.clone());
                    let table=css::surface(div().w_full().flex().flex_col()
                        .child(css::surface(div().w_full().flex_shrink_0().rounded(px(10.)).child(col_head),"thead",&[]))
                        .child(css::surface(div().w_full().flex_shrink_0().child(rows),"tbody",&[])),"table",&["track-table"]);
                    css::surface(div().w_full().flex().flex_col().flex_shrink_0().bg(if dark{card_bg}else{rgb(0xffffff)})
                        .when(dark,|d|d.rounded(px(16.)))
                        .when(dark,|d|d.border_1().border_color(border_subtle))
                        .px(px(18.)).pt(px(12.)).pb(px(18.))
                        .when_some(bulk_toolbar.take(),|d,bar|d.child(bar))
                        .child(table),"div",&["track-table-wrapper"]).into_any_element()
                } else {
                let table=VirtualTable::new("sl-virtual-table",filtered_count,render_rows).scroll_handle(self.table_scroll.clone());
                let table_body=div().flex_1().min_h_0().relative().child(table);
                let table_content=div().flex().flex_col().flex_1().min_h_0().child(col_head).child(table_body);
                let table_card = div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .h_full()
                    .rounded(px(14.0))
                    .bg(card_bg)
                    .border_1()
                    .border_color(border_subtle)
                    .when(self.appearance_preview && !dark, |d| d.rounded_none().border_0())
                    .overflow_hidden()
                    .child(table_content);

                div()
                    .flex()
                    .flex_row()
                    .gap(px(10.0))
                    .size_full()
                    .min_h(px(0.0))
                    .overflow_hidden()
                    .child(table_card)
                    .child(render_az_rail(table_letter_counts, active_letter))
                    .into_any_element()
                }
            }
            SongListDisplayMode::AlbumGrid => self.classification_page(super::collection_grid::Kind::Albums, search_focus.clone(), window, cx),
            SongListDisplayMode::ArtistGrid => self.classification_page(super::collection_grid::Kind::Artists, search_focus.clone(), window, cx),
            SongListDisplayMode::FolderGrid => self.folder_grid(dark,window,cx),
        };

        let mut panel_detail: Option<AnyElement> = None;
        match self.model.detail_section {
            LibraryDetailSection::ArtistDetail | LibraryDetailSection::ArtistIdentity => {
                if let Some(art) = &self.model.selected_artist {
                    let identity_active =
                        self.model.detail_section == LibraryDetailSection::ArtistIdentity;
                    let tab_btn = |id: &'static str, title: String, active: bool| {
                        let actions = self.actions.clone();
                        let mut d = div()
                            .on_children_prepainted(move |bounds, _, cx| {
                                twilight_ui::audit::record(id.into(), bounds, cx)
                            })
                            .id(id)
                            .pb(px(8.0))
                            .text_size(px(13.0))
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if active { rgb(0xf8fafc) } else { muted })
                            .child(title);
                        if active {
                            d = d.border_b_2().border_color(rgb(0x3b82f6));
                        }
                        if id == "art-tab-id" {
                            d = d.cursor_pointer().on_mouse_down(
                                MouseButton::Left,
                                move |_, _, _| {
                                    actions.dispatch(&LocalPagesAction::SetDetailSection(
                                        LibraryDetailSection::ArtistIdentity,
                                    ))
                                },
                            );
                        }
                        d
                    };
                    panel_detail = Some(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(14.0))
                            .p(px(18.0))
                            .rounded(px(16.0))
                            .bg(card_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(22.0))
                                    .border_b_1()
                                    .border_color(border_subtle)
                                    .child(tab_btn(
                                        "art-tab-ov",
                                        l(locale, "概览", "Overview").to_string(),
                                        !identity_active,
                                    ))
                                    .child(tab_btn(
                                        "art-tab-alb",
                                        if locale.is_en() {
                                            format!("Albums {}", art.album_count)
                                        } else {
                                            format!("专辑 {}", art.album_count)
                                        },
                                        false,
                                    ))
                                    .child(tab_btn(
                                        "art-tab-trk",
                                        if locale.is_en() {
                                            format!("Tracks {}", art.track_count)
                                        } else {
                                            format!("歌曲 {}", art.track_count)
                                        },
                                        false,
                                    ))
                                    .child(tab_btn(
                                        "art-tab-id",
                                        l(locale, "人物身份", "Identity").to_string(),
                                        identity_active,
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(16.0))
                                    .child(CoverImg::new(art.cover_url.clone(), px(76.0), px(12.0)))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(4.0))
                                            .child(
                                                div()
                                                    .text_size(px(22.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .child(art.name.clone()),
                                            )
                                            .child(
                                                div().text_size(px(12.0)).text_color(muted).child(
                                                    if locale.is_en() {
                                                        format!(
                                                            "In Library · {} albums · {} tracks{}",
                                                            art.album_count,
                                                            art.track_count,
                                                            if art.aliases.is_empty() {
                                                                String::new()
                                                            } else {
                                                                format!(
                                                                    " · AKA {}",
                                                                    art.aliases.join(" / ")
                                                                )
                                                            }
                                                        )
                                                    } else {
                                                        format!(
                                                            "在音乐库中 · {} 张专辑 · {} 首歌曲{}",
                                                            art.album_count,
                                                            art.track_count,
                                                            if art.aliases.is_empty() {
                                                                String::new()
                                                            } else {
                                                                format!(
                                                                    " · 别名 {}",
                                                                    art.aliases.join(" / ")
                                                                )
                                                            }
                                                        )
                                                    },
                                                ),
                                            ),
                                    ),
                            )
                            .into_any_element(),
                    );
                }
            }
            LibraryDetailSection::GenreBrowse | LibraryDetailSection::GenreWorkspace => {
                panel_detail = Some(self.render_genre_detail_bar(locale));
            }
            LibraryDetailSection::MusicFocus => {
                panel_detail = Some(self.render_focus_panel(
                    dark,
                    card_bg,
                    border_subtle,
                    pill_bg,
                    muted,
                    window,
                    cx,
                ));
            }
            LibraryDetailSection::MusicExploration => {
                panel_detail = Some(self.render_exploration_panel(
                    dark,
                    card_bg,
                    border_subtle,
                    pill_bg,
                    muted,
                    window,
                    cx,
                ));
            }
            LibraryDetailSection::MusicTags => {
                panel_detail = Some(self.render_tags_panel(
                    dark,
                    card_bg,
                    border_subtle,
                    pill_bg,
                    muted,
                    window,
                    cx,
                ));
            }
            LibraryDetailSection::PersonalRatings => {
                panel_detail = Some(self.render_personal_ratings_panel(
                    dark,
                    card_bg,
                    border_subtle,
                    pill_bg,
                    muted,
                    locale,
                ));
            }
            LibraryDetailSection::PersonalPreferences => {
                panel_detail = Some(self.render_personal_preferences_panel(
                    dark,
                    card_bg,
                    border_subtle,
                    pill_bg,
                    muted,
                    locale,
                ));
            }
            LibraryDetailSection::MusicVersions => {
                panel_detail = Some(self.render_inline_versions_panel(
                    dark,
                    card_bg,
                    border_subtle,
                    pill_bg,
                    muted,
                    locale,
                ));
            }
            LibraryDetailSection::Tracks
            | LibraryDetailSection::PlaylistDetail
            | LibraryDetailSection::AlbumDetail
            | LibraryDetailSection::LibraryMaintenance => {}
        }

        // As in SongList, an expanded inline graph shares the content viewport with the
        // headings and songs. Keep the table virtualized in its own viewport further below.
        if self.model.detail_section==LibraryDetailSection::MusicFocus && self.model.curation.legacy_focus_ast.is_none() && self.music_focus.is_some() && let Some(panel)=panel_detail.take(){
            let scroll=self.music_focus.as_ref().unwrap().read(cx).scroll.clone();
            return div().id("original-focus-page-scroll").track_scroll(&scroll).overflow_y_scroll().size_full().px(px(32.)).pt(px(24.)).pb(px(120.)).child(panel).into_any_element();
        }
        if !catalog_rows && let Some(panel)=self.people_search.as_ref().filter(|p|!p.read(cx).selected.is_empty()) {
            let scroll=panel.read(cx).host_scroll.clone();
            let table_h=(f32::from(window.viewport_size().height)-140.).max(190.);
            let contents=div().id("songs-expanded-people-scroll").track_scroll(&scroll).overflow_y_scroll().size_full()
                .flex().flex_col().gap(px(12.)).px(px(48.)).py(px(20.))
                .child(div().flex_none().child(header))
                .when_some(table_utility_cards,|d,el|d.child(div().flex_none().child(el)))
                .when_some(self.online_catalog.as_ref().filter(|_|catalog),|d,s|d.child(div().flex_none().child(super::online_catalog::panel(s,dark,cx))))
                .child(panel.clone())
                .when_some(panel_detail,|d,el|d.child(div().flex_none().child(el)))
                .when_some(bulk_toolbar,|d,el|d.child(div().flex_none().child(el)))
                .child(div().flex_none().h(px(table_h)).overflow_hidden().child(body));
            return div().flex().flex_col().size_full().pb(px(96.))
                .child(div().flex_1().min_h_0().on_children_prepainted(|b,_,cx|twilight_ui::audit::record("people-card-bounds".into(),b,cx)).child(contents)).into_any_element();
        }
        let collection_grid = matches!(self.model.song_display_mode, SongListDisplayMode::AlbumGrid | SongListDisplayMode::ArtistGrid);
        if artist_songs {
            let main = css::surface(div().w_full().min_w_0().flex().flex_col().child(header).child(body), "div", &["collection-tracks-main"]);
            let songs = css::surface(div().id("artist-panel-songs").w_full().min_w_0().flex().flex_col().pt(px(26.)).role(gpui::Role::TabPanel).child(main), "div", &["artist-songs-panel"])
                .css_id("artist-panel-songs").css_attribute("aria-labelledby", "artist-tab-songs");
            let contents = css::surface(div().w_full().min_w_0().flex().flex_col()
                .child(self.artist_profile_panel.as_ref().unwrap().clone()).child(songs), "div", &["table-view"]);
            return self.artist_page_shell(contents.into_any_element(), window, cx);
        }
        if catalog_rows {
            let scroll=self.table_scroll.0.borrow().base_handle.clone();
            if let Some(panel)=&self.people_search {
                panel.update(cx,|panel,_|panel.host_scroll=scroll.clone());
            }
            let pad=(window.viewport_size().width.as_f32()*0.044).min(48.);
            let contents=css::surface(div().w_full().flex().flex_col()
                .child(div().flex_shrink_0().mb(px(14.)).child(header))
                .when_some(table_utility_cards,|d,el|d.child(div().flex_shrink_0().mb(px(8.)).child(el)))
                .when_some(self.online_catalog.as_ref().filter(|_|catalog),|d,s|d.child(super::online_catalog::panel(s,dark,cx)))
                .when_some(self.people_search.clone(),|d,p|d.child(p))
                .when_some(panel_detail,|d,p|d.child(div().flex_shrink_0().child(p)))
                .child(div().mt(px(if self.appearance_preview {8.}else{0.})).flex_shrink_0().child(body)),"div",&["table-view"]);
            let page=css::surface(div().id("library-page-scroll").track_scroll(&scroll)
                .overflow_y_scroll().overflow_x_hidden().size_full()
                .when(!dark,|d|d.bg(rgb(0xffffff)))
                .pl(px(pad)).pr(px(pad+10.)).pt(px(68.)).pb(px(132.))
                .child(contents),"div",&["song-list","has-player"])
                .css_baseline("container-name","te-song-list").css_baseline("container-type","inline-size")
                .observe_bounds(|bounds,_,cx|twilight_ui::audit::record("people-card-bounds".into(),vec![bounds],cx));
            let page=page.observe_layout(move|size,w,cx|{
                let changed=library_width.update(cx,|old,_|{let changed=old.is_none_or(|width|(width-size.width).abs()>0.01);*old=Some(size.width);changed});
                if changed{w.request_layout_retry();}
            });
            let host=div().relative().size_full().child(page)
                .child(div().absolute().top_0().right_0().bottom_0().w(px(10.))
                    .child(twilight_ui::OverlayScrollbar::from_scroll_handle("library-page-scrollbar",&scroll)
                        .near(scroll.bounds().contains(&window.mouse_position())&&window.mouse_position().x>scroll.bounds().right()-px(18.))));
            return super::catalog_table::locator(host,self,window,cx).into_any_element();
        }
        let collection_background = collection_grid.then(|| super::collection_grid::page_background(cx.global::<twilight_ui::ActiveThemeState>())).flatten();
        let page=div()
            .flex()
            .flex_col()
            .gap(px(if collection_grid {14.}else{12.}))
            .size_full()
            .when_some(collection_background, |d, background| d.bg(background))
            .px(px(48.0))
            .pt(px(if self.appearance_preview {68.}else if collection_grid || self.model.song_display_mode==SongListDisplayMode::FolderGrid || folder_detail {28.}else{20.}))
            // The source's bottom padding is after all rows in its scroll
            // content. Do not subtract it from this virtual table's viewport.
            .pb(px(if self.appearance_preview {0.}else{96.}))
            .child(header)
            .when_some(table_utility_cards, |this, el| this.child(el))
            .when_some(self.online_catalog.as_ref().filter(|_|catalog),|d,s|d.child(super::online_catalog::panel(s,dark,cx)))
            .when_some(self.people_search.clone(), |this, panel| this.child(panel))
            .when_some(panel_detail, |this, el| this.child(el))
            .when_some(bulk_toolbar, |this, el| this.child(el))
            .child(div().flex_1().min_h(px(0.0)).overflow_hidden().child(body))
            ;
        page.into_any_element()
    }

    fn artist_page_shell(&self, content: AnyElement, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let scroll = self.table_scroll.0.borrow().base_handle.clone();
        let observed = scroll.clone();
        let overflow = w.use_keyed_state("artist-page-scroll-overflow", cx, |_, _| true);
        let gutter = if *overflow.read(cx) { 10. } else { 0. };
        let width = w.use_keyed_state("library-content-width", cx, |_, _| None::<f32>);
        let theme = twilight_ui::ActiveThemeState::for_window(w, cx).cloned().unwrap_or_default();
        let pad = (w.viewport_size().width.as_f32() * 0.044).min(48.);
        let source_white = theme.tone == twilight_theme::ThemeTone::PureWhite
            && !theme.window_transparency.enabled
            && !theme.resolved_page_background(Some(twilight_theme::AppBackgroundPage::Local)).custom_background;
        let mut page = css::surface(div().id("artist-page-scroll").relative().size_full()
            .track_scroll(&scroll).overflow_y_scroll().overflow_x_hidden().scrollbar_width(px(0.))
            // This route already starts below the native caption; preserve the
            // source's 24 px SongList padding rather than charging it twice.
            .px(px(pad)).pt(px(24.)).pb(px(132.))
            .when_some(super::collection_grid::page_background(&theme), |d, bg| d.bg(bg))
            .child(div().w_full().pr(px(gutter)).child(content))
            .child(gpui::canvas(move |_, w, cx| {
                let next = observed.max_offset().y > px(0.01);
                if next != *overflow.read(cx) { overflow.update(cx, |v, _| *v = next); w.request_layout_retry(); }
            }, |_, _, _, _| {}).absolute().size_0()), "div", &["song-list", "has-player"])
            .css_baseline("container-name", "te-song-list").css_baseline("container-type", "inline-size")
            .css_baseline("--te-native-artist-scroll-gutter", &gutter.to_string())
            .resolve_style(move |page, style, _, _| {
                if source_white && let Some(s) = style
                    && s.authored_property("background-color").is_none()
                    && s.authored_property("background-image").is_none()
                    && let Some(color) = s.properties.get("background-color").and_then(|v| twilight_ui::parse_css_color(v))
                { page.bg(color) } else { page }
            })
            .observe_layout(move |size, w, cx| {
                let content = size.width - gutter;
                let changed = width.update(cx, |old, _| { let changed = old.is_none_or(|v| (v - content).abs() > 0.01); *old = Some(content); changed });
                if changed { w.request_layout_retry(); }
            });
        // Built-in themes have no Workshop document. ArtistProfile consumes
        // the same original scoped baseline as the collection page.
        if twilight_ui::native_style_scope::current(w, cx).is_none() {
            page = page.document(super::collection_grid::css::document(&theme));
        }
        let host = div().relative().size_full().child(page).child(div().absolute().top_0().right_0().bottom_0().w(px(10.))
            .child(twilight_ui::OverlayScrollbar::from_scroll_handle("artist-page-scrollbar", &scroll)
                .near(scroll.bounds().contains(&w.mouse_position()) && w.mouse_position().x > scroll.bounds().right() - px(18.))));
        if self.artist_track_section { super::catalog_table::locator(host, self, w, cx).into_any_element() }
        else if !self.appearance_preview {
            super::home_locator::artist_back_to_start(host, &scroll, gutter, self.home_chrome, w, cx).into_any_element()
        } else { host.into_any_element() }
    }

    fn render_personal_ratings_panel(
        &self,
        dark: bool,
        card_bg: gpui::Rgba,
        border_subtle: gpui::Rgba,
        pill_bg: gpui::Rgba,
        muted: gpui::Rgba,
        locale: UiLocale,
    ) -> AnyElement {
        let curation = &self.model.curation;
        let kind_filter = curation.effective_rated_kind_filter();
        let sort_mode = curation.effective_rated_sort();
        let accent_bg = if dark {
            rgba(0x2563eb2c)
        } else {
            rgba(0x2563eb18)
        };
        let accent_border = if dark {
            rgba(0x60a5fa55)
        } else {
            rgba(0x2563eb48)
        };

        let mut visible: Vec<&super::focus::CurationRatedItem> = curation
            .rated_items
            .iter()
            .filter(|item| {
                let step_ok = curation
                    .rated_min_steps
                    .is_none_or(|min| item.steps >= min);
                let kind_ok = curation_kind_matches(kind_filter, &item.kind);
                step_ok && kind_ok
            })
            .collect();
        match sort_mode {
            "rating_asc" => visible.sort_by(|a, b| {
                a.steps
                    .cmp(&b.steps)
                    .then_with(|| b.updated_at.cmp(&a.updated_at))
            }),
            "updated_desc" => visible.sort_by_key(|a| std::cmp::Reverse(a.updated_at)),
            _ => visible.sort_by(|a, b| {
                b.steps
                    .cmp(&a.steps)
                    .then_with(|| b.updated_at.cmp(&a.updated_at))
            }),
        }

        let next_sort = match sort_mode {
            "rating_desc" => "rating_asc",
            "rating_asc" => "updated_desc",
            _ => "rating_desc",
        };
        let sort_text = match sort_mode {
            "rating_asc" => l(locale, "评分从低到高", "Rating: Low to High"),
            "updated_desc" => l(locale, "最近更新", "Recently Updated"),
            _ => l(locale, "评分从高到低", "Rating: High to Low"),
        };
        let act_sort = self.actions.clone();
        let act_close = self.actions.clone();

        let mut filters = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.0));

        for (id, label, min_opt) in [
            ("ratings-filter-min-all", l(locale, "全部已评分", "All Rated"), None),
            ("ratings-filter-min-10", l(locale, "5.0 星", "5.0★"), Some(10)),
            ("ratings-filter-min-9", l(locale, "4.5+ 星", "4.5+★"), Some(9)),
            ("ratings-filter-min-8", l(locale, "4.0+ 星", "4.0+★"), Some(8)),
            ("ratings-filter-min-6", l(locale, "3.0+ 星", "3.0+★"), Some(6)),
        ] {
            let active = curation.rated_min_steps == min_opt;
            let act = self.actions.clone();
            filters = filters.child(
                div()
                    .on_children_prepainted(move |bounds, _, cx| {
                        twilight_ui::audit::record(id.to_string(), bounds, cx);
                    })
                    .id(id)
                    .px(px(9.0))
                    .py(px(3.5))
                    .rounded_full()
                    .bg(if active { accent_bg } else { pill_bg })
                    .border_1()
                    .border_color(if active { accent_border } else { border_subtle })
                    .text_size(px(11.0))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        act.dispatch(&LocalPagesAction::Curation(
                            CurationAction::RatingsSetMinSteps(min_opt),
                        ));
                    })
                    .child(label),
            );
        }

        for (id, label, k) in [
            ("ratings-filter-kind-all", l(locale, "全部类型", "All Types"), "all"),
            ("ratings-filter-kind-recording", l(locale, "曲目", "Track"), "recording"),
            ("ratings-filter-kind-release", l(locale, "专辑/发行", "Album / Release"), "release"),
        ] {
            let active = kind_filter == k;
            let act = self.actions.clone();
            let k_owned = k.to_string();
            filters = filters.child(
                div()
                    .on_children_prepainted(move |bounds, _, cx| {
                        twilight_ui::audit::record(id.to_string(), bounds, cx);
                    })
                    .id(id)
                    .px(px(9.0))
                    .py(px(3.5))
                    .rounded_full()
                    .bg(if active { accent_bg } else { pill_bg })
                    .border_1()
                    .border_color(if active { accent_border } else { border_subtle })
                    .text_size(px(11.0))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        act.dispatch(&LocalPagesAction::Curation(
                            CurationAction::RatingsSetKindFilter(k_owned.clone()),
                        ));
                    })
                    .child(label),
            );
        }

        let mut list = div().flex().flex_col().gap(px(6.0));
        if visible.is_empty() {
            list = list.child(
                div()
                    .py(px(14.0))
                    .text_size(px(12.5))
                    .text_color(muted)
                    .child(l(locale, "尚未为任何歌曲或发行评分", "No rated tracks or releases yet")),
            );
        } else {
            for (idx, item) in visible.iter().take(24).enumerate() {
                let row_audit = format!("ratings-item-{idx}");
                let clear_audit = format!("ratings-clear-{idx}");
                let act_clear = self.actions.clone();
                let c_kind = item.kind.clone();
                let c_eid = item.entity_id.clone();
                let c_tid = item.track_id.clone();

                let mut right = div().flex().flex_row().items_center().gap(px(8.0));
                if let Some(tid) = &item.track_id {
                    let tid_play = tid.clone();
                    let act_play = self.actions.clone();
                    let play_audit = format!("ratings-play-{idx}");
                    right = right
                        .child(render_inline_half_stars(
                            format!("ratings-item-{idx}-stars"),
                            tid.clone(),
                            Some(item.steps),
                            idx < 12,
                            dark,
                            self.actions.clone(),
                        ))
                        .child(
                            div()
                                .on_children_prepainted(move |bounds, _, cx| {
                                    twilight_ui::audit::record(play_audit.clone(), bounds, cx);
                                })
                                .id(SharedString::from(format!("ratings-play-{idx}")))
                                .px(px(8.0))
                                .py(px(3.5))
                                .rounded(px(6.0))
                                .bg(card_bg)
                                .border_1()
                                .border_color(border_subtle)
                                .text_size(px(11.0))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                    act_play.dispatch(&LocalPagesAction::PlayTrack(
                                        tid_play.clone(),
                                    ));
                                })
                                .child(l(locale, "播放", "Play")),
                        );
                } else {
                    right = right.child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(0xf59e0b))
                            .child(format!("{:.1} ★", f32::from(item.steps) / 2.0)),
                    );
                }

                right = right.child(
                    div()
                        .on_children_prepainted(move |bounds, _, cx| {
                            twilight_ui::audit::record(clear_audit.clone(), bounds, cx);
                        })
                        .id(SharedString::from(format!("ratings-clear-{idx}")))
                        .px(px(8.0))
                        .py(px(3.5))
                        .rounded(px(6.0))
                        .bg(pill_bg)
                        .border_1()
                        .border_color(border_subtle)
                        .text_size(px(11.0))
                        .text_color(muted)
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            act_clear.dispatch(&LocalPagesAction::Curation(
                                CurationAction::RatingsClearTarget {
                                    kind: c_kind.clone(),
                                    entity_id: c_eid.clone(),
                                    track_id: c_tid.clone(),
                                },
                            ));
                        })
                        .child(l(locale, "清除评分", "Clear Rating")),
                );

                list = list.child(
                    div()
                        .on_children_prepainted(move |bounds, _, cx| {
                            twilight_ui::audit::record(row_audit.clone(), bounds, cx);
                        })
                        .id(SharedString::from(format!("ratings-item-{idx}")))
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(8.0))
                        .bg(pill_bg)
                        .border_1()
                        .border_color(border_subtle)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .flex_1()
                                .min_w(px(0.0))
                                .child(CoverImg::new(item.cover_url.clone(), px(36.0), px(6.0)))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .text_size(px(12.5))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_ellipsis()
                                                        .child(item.title.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded(px(4.0))
                                                        .bg(card_bg)
                                                        .text_size(px(10.0))
                                                        .text_color(muted)
                                                        .child(if item.kind == "release" {
                                                            l(locale, "专辑/发行", "Album / Release")
                                                        } else {
                                                            l(locale, "曲目", "Track")
                                                        }),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(muted)
                                                .text_ellipsis()
                                                .child(item.artist.clone()),
                                        ),
                                ),
                        )
                        .child(right),
                );
            }
        }

        div()
            .id("sl-ratings-panel-scroll")
            .flex_shrink_0()
            .max_h(px(280.0))
            .overflow_y_scroll()
            .p(px(14.0))
            .rounded(px(12.0))
            .bg(card_bg)
            .border_1()
            .border_color(border_subtle)
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::BOLD)
                            .child(if locale.is_en() {
                                format!("Personal Ratings · {} items", visible.len())
                            } else {
                                format!("个人评分 · {} 项", visible.len())
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .on_children_prepainted(|bounds, _, cx| {
                                        twilight_ui::audit::record(
                                            "ratings-sort-pill".to_string(),
                                            bounds,
                                            cx,
                                        );
                                    })
                                    .id("ratings-sort-pill")
                                    .px(px(10.0))
                                    .py(px(4.5))
                                    .rounded(px(8.0))
                                    .bg(pill_bg)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .text_size(px(11.5))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_sort.dispatch(&LocalPagesAction::Curation(
                                            CurationAction::RatingsSetSort(next_sort.to_string()),
                                        ));
                                    })
                                    .child(format!("{sort_text} ▾")),
                            )
                            .child(
                                div()
                                    .on_children_prepainted(|bounds, _, cx| {
                                        twilight_ui::audit::record(
                                            "ratings-close".to_string(),
                                            bounds,
                                            cx,
                                        );
                                    })
                                    .id("ratings-close")
                                    .px(px(9.0))
                                    .py(px(4.5))
                                    .rounded(px(8.0))
                                    .bg(pill_bg)
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_close.dispatch(&LocalPagesAction::SetDetailSection(
                                            LibraryDetailSection::Tracks,
                                        ));
                                    })
                                    .child(l(locale, "收起", "Collapse")),
                            ),
                    ),
            )
            .child(filters)
            .child(list)
            .into_any_element()
    }

    fn render_personal_preferences_panel(
        &self,
        dark: bool,
        card_bg: gpui::Rgba,
        border_subtle: gpui::Rgba,
        pill_bg: gpui::Rgba,
        muted: gpui::Rgba,
        locale: UiLocale,
    ) -> AnyElement {
        let curation = &self.model.curation;
        let state_filter = curation.effective_preference_state_filter();
        let kind_filter = curation.effective_preference_kind_filter();

        let accent_bg = if dark {
            rgba(0x2563eb2c)
        } else {
            rgba(0x2563eb18)
        };
        let accent_border = if dark {
            rgba(0x60a5fa55)
        } else {
            rgba(0x2563eb48)
        };
        let danger_bg = if dark {
            rgba(0xef444424)
        } else {
            rgba(0xef444414)
        };

        let visible: Vec<&super::focus::CurationPreferenceItem> = curation
            .preference_items
            .iter()
            .filter(|item| {
                let s_ok = state_filter == "all" || item.state == state_filter;
                let k_ok = curation_kind_matches(kind_filter, &item.kind);
                s_ok && k_ok
            })
            .collect();

        let act_play_fav = self.actions.clone();
        let act_close = self.actions.clone();

        let mut filters = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.0));
        for (id, label, st) in [
            ("prefs-filter-state-all", l(locale, "全部偏好", "All"), "all"),
            ("prefs-filter-state-favorite", l(locale, "喜欢", "Favorite"), "favorite"),
            ("prefs-filter-state-ban", l(locale, "禁播", "Banned"), "ban"),
        ] {
            let active = state_filter == st;
            let act = self.actions.clone();
            let s_owned = st.to_string();
            filters = filters.child(
                div()
                    .on_children_prepainted(move |bounds, _, cx| {
                        twilight_ui::audit::record(id.to_string(), bounds, cx);
                    })
                    .id(id)
                    .px(px(9.0))
                    .py(px(3.5))
                    .rounded_full()
                    .bg(if active { accent_bg } else { pill_bg })
                    .border_1()
                    .border_color(if active { accent_border } else { border_subtle })
                    .text_size(px(11.0))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        act.dispatch(&LocalPagesAction::Curation(
                            CurationAction::PreferencesSetStateFilter(s_owned.clone()),
                        ));
                    })
                    .child(label),
            );
        }

        for (id, label, k) in [
            ("prefs-filter-kind-all", l(locale, "全部类型", "All Types"), "all"),
            ("prefs-filter-kind-recording", l(locale, "曲目", "Track"), "recording"),
            ("prefs-filter-kind-release", l(locale, "专辑", "Album"), "release"),
            ("prefs-filter-kind-artist", l(locale, "艺术家", "Artist"), "artist"),
            ("prefs-filter-kind-work", l(locale, "作品", "Work"), "work"),
        ] {
            let active = kind_filter == k;
            let act = self.actions.clone();
            let k_owned = k.to_string();
            filters = filters.child(
                div()
                    .on_children_prepainted(move |bounds, _, cx| {
                        twilight_ui::audit::record(id.to_string(), bounds, cx);
                    })
                    .id(id)
                    .px(px(9.0))
                    .py(px(3.5))
                    .rounded_full()
                    .bg(if active { accent_bg } else { pill_bg })
                    .border_1()
                    .border_color(if active { accent_border } else { border_subtle })
                    .text_size(px(11.0))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        act.dispatch(&LocalPagesAction::Curation(
                            CurationAction::PreferencesSetKindFilter(k_owned.clone()),
                        ));
                    })
                    .child(label),
            );
        }

        let mut list = div().flex().flex_col().gap(px(6.0));
        if visible.is_empty() {
            list = list.child(
                div()
                    .py(px(14.0))
                    .text_size(px(12.5))
                    .text_color(muted)
                    .child(l(
                        locale,
                        "尚未标记任何喜欢或禁播条目",
                        "No favorited or banned items yet",
                    )),
            );
        } else {
            for (idx, item) in visible.iter().take(24).enumerate() {
                let row_audit = format!("prefs-item-{idx}");
                let fav_audit = format!("prefs-toggle-fav-{idx}");
                let ban_audit = format!("prefs-toggle-ban-{idx}");
                let clr_audit = format!("prefs-clear-{idx}");

                let is_fav = item.state == "favorite";
                let is_ban = item.state == "ban";

                let make_toggle = |target_state: &'static str| {
                    let act = self.actions.clone();
                    let tk = item.target_key.clone();
                    let eid = item.entity_id.clone();
                    let kind = item.kind.clone();
                    let tid = item.track_id.clone();
                    move |_: &gpui::MouseDownEvent, _: &mut Window, _: &mut gpui::App| {
                        act.dispatch(&LocalPagesAction::Curation(
                            CurationAction::PreferencesToggleTrack {
                                target_key: tk.clone(),
                                entity_id: eid.clone(),
                                kind: kind.clone(),
                                track_id: tid.clone(),
                                state: target_state.to_string(),
                            },
                        ));
                    }
                };

                list = list.child(
                    div()
                        .on_children_prepainted(move |bounds, _, cx| {
                            twilight_ui::audit::record(row_audit.clone(), bounds, cx);
                        })
                        .id(SharedString::from(format!("prefs-item-{idx}")))
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(8.0))
                        .bg(pill_bg)
                        .border_1()
                        .border_color(border_subtle)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .flex_1()
                                .min_w(px(0.0))
                                .child(CoverImg::new(item.cover_url.clone(), px(36.0), px(6.0)))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .text_size(px(12.5))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_ellipsis()
                                                        .child(item.title.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .px(px(6.0))
                                                        .py(px(1.0))
                                                        .rounded(px(4.0))
                                                        .bg(if is_ban { danger_bg } else { accent_bg })
                                                        .text_size(px(10.0))
                                                        .text_color(if is_ban {
                                                            rgb(0xf87171)
                                                        } else {
                                                            rgb(0x60a5fa)
                                                        })
                                                        .child(if is_ban {
                                                            l(locale, "禁播", "Banned")
                                                        } else {
                                                            l(locale, "喜欢", "Favorite")
                                                        }),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(muted)
                                                .text_ellipsis()
                                                .child(item.artist.clone()),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .on_children_prepainted(move |bounds, _, cx| {
                                            twilight_ui::audit::record(
                                                fav_audit.clone(),
                                                bounds,
                                                cx,
                                            );
                                        })
                                        .id(SharedString::from(format!("prefs-toggle-fav-{idx}")))
                                        .px(px(8.0))
                                        .py(px(3.5))
                                        .rounded(px(6.0))
                                        .bg(if is_fav { accent_bg } else { card_bg })
                                        .border_1()
                                        .border_color(if is_fav {
                                            accent_border
                                        } else {
                                            border_subtle
                                        })
                                        .text_size(px(11.0))
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            make_toggle(if is_fav { "none" } else { "favorite" }),
                                        )
                                        .child(if is_fav {
                                            l(locale, "取消喜欢", "Unfavorite")
                                        } else {
                                            l(locale, "喜欢", "Favorite")
                                        }),
                                )
                                .child(
                                    div()
                                        .on_children_prepainted(move |bounds, _, cx| {
                                            twilight_ui::audit::record(
                                                ban_audit.clone(),
                                                bounds,
                                                cx,
                                            );
                                        })
                                        .id(SharedString::from(format!("prefs-toggle-ban-{idx}")))
                                        .px(px(8.0))
                                        .py(px(3.5))
                                        .rounded(px(6.0))
                                        .bg(if is_ban { danger_bg } else { card_bg })
                                        .border_1()
                                        .border_color(if is_ban {
                                            rgba(0xef444466)
                                        } else {
                                            border_subtle
                                        })
                                        .text_size(px(11.0))
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            make_toggle(if is_ban { "none" } else { "ban" }),
                                        )
                                        .child(if is_ban {
                                            l(locale, "取消禁播", "Unban")
                                        } else {
                                            l(locale, "禁播", "Ban")
                                        }),
                                )
                                .child(
                                    div()
                                        .on_children_prepainted(move |bounds, _, cx| {
                                            twilight_ui::audit::record(
                                                clr_audit.clone(),
                                                bounds,
                                                cx,
                                            );
                                        })
                                        .id(SharedString::from(format!("prefs-clear-{idx}")))
                                        .px(px(8.0))
                                        .py(px(3.5))
                                        .rounded(px(6.0))
                                        .bg(card_bg)
                                        .text_size(px(11.0))
                                        .text_color(muted)
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, make_toggle("none"))
                                        .child(l(locale, "清除", "Clear")),
                                ),
                        ),
                );
            }
        }

        div()
            .id("sl-preferences-panel-scroll")
            .flex_shrink_0()
            .max_h(px(280.0))
            .overflow_y_scroll()
            .p(px(14.0))
            .rounded(px(12.0))
            .bg(card_bg)
            .border_1()
            .border_color(border_subtle)
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::BOLD)
                            .child(if locale.is_en() {
                                format!("Personal Preferences · {} items", visible.len())
                            } else {
                                format!("个人偏好 · {} 项", visible.len())
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .on_children_prepainted(|bounds, _, cx| {
                                        twilight_ui::audit::record(
                                            "prefs-play-favorites".to_string(),
                                            bounds,
                                            cx,
                                        );
                                    })
                                    .id("prefs-play-favorites")
                                    .px(px(10.0))
                                    .py(px(4.5))
                                    .rounded(px(8.0))
                                    .bg(accent_bg)
                                    .border_1()
                                    .border_color(accent_border)
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_play_fav.dispatch(&LocalPagesAction::Curation(
                                            CurationAction::PreferencesPlayAllFavorites,
                                        ));
                                    })
                                    .child(l(locale, "播放全部喜欢", "Play All Favorites")),
                            )
                            .child(
                                div()
                                    .on_children_prepainted(|bounds, _, cx| {
                                        twilight_ui::audit::record(
                                            "prefs-close".to_string(),
                                            bounds,
                                            cx,
                                        );
                                    })
                                    .id("prefs-close")
                                    .px(px(9.0))
                                    .py(px(4.5))
                                    .rounded(px(8.0))
                                    .bg(pill_bg)
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_close.dispatch(&LocalPagesAction::SetDetailSection(
                                            LibraryDetailSection::Tracks,
                                        ));
                                    })
                                    .child(l(locale, "收起", "Collapse")),
                            ),
                    ),
            )
            .child(
                div()
                    .px(px(10.0))
                    .py(px(5.0))
                    .rounded(px(7.0))
                    .bg(pill_bg)
                    .text_size(px(11.5))
                    .text_color(muted)
                    .child(l(
                        locale,
                        "禁播只影响自动选曲，手动播放仍可用",
                        "Banning only affects auto selection; manual playback still works",
                    )),
            )
            .child(filters)
            .child(list)
            .into_any_element()
    }

    fn render_inline_versions_panel(
        &self,
        dark: bool,
        card_bg: gpui::Rgba,
        border_subtle: gpui::Rgba,
        pill_bg: gpui::Rgba,
        muted: gpui::Rgba,
        locale: UiLocale,
    ) -> AnyElement {
        let curation = &self.model.curation;
        let scope = curation.effective_versions_scope();
        let accent_bg = if dark {
            rgba(0x2563eb2c)
        } else {
            rgba(0x2563eb18)
        };
        let accent_border = if dark {
            rgba(0x60a5fa55)
        } else {
            rgba(0x2563eb48)
        };

        let act_tracks = self.actions.clone();
        let act_albums = self.actions.clone();
        let act_dialog = self.actions.clone();
        let act_close = self.actions.clone();

        let mut list = div().flex().flex_col().gap(px(6.0));
        if curation.versions_groups.is_empty() {
            list = list.child(
                div()
                    .py(px(14.0))
                    .text_size(px(12.5))
                    .text_color(muted)
                    .child(l(locale, "暂无多版本记录", "No multi-version records")),
            );
        } else {
            for (idx, group) in curation.versions_groups.iter().take(24).enumerate() {
                let g_audit = format!("sl-versions-group-{idx}");
                let mut badges = div().flex().flex_row().flex_wrap().items_center().gap(px(5.0));
                if !group.version_label.is_empty() {
                    badges = badges.child(
                        div()
                            .px(px(6.0))
                            .py(px(1.5))
                            .rounded(px(4.0))
                            .bg(accent_bg)
                            .text_size(px(10.5))
                            .child(group.version_label.clone()),
                    );
                }
                for provider in &group.providers {
                    badges = badges.child(
                        div()
                            .px(px(6.0))
                            .py(px(1.5))
                            .rounded(px(4.0))
                            .bg(card_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .text_size(px(10.0))
                            .text_color(muted)
                            .child(provider.clone()),
                    );
                }
                if group.is_preferred {
                    badges = badges.child(
                        div()
                            .px(px(6.0))
                            .py(px(1.5))
                            .rounded_full()
                            .bg(rgba(0x22c55e28))
                            .text_size(px(10.0))
                            .text_color(rgb(0x4ade80))
                            .child(l(locale, "偏好版本", "Preferred")),
                    );
                }

                list = list.child(
                    div()
                        .on_children_prepainted(move |bounds, _, cx| {
                            twilight_ui::audit::record(g_audit.clone(), bounds, cx);
                        })
                        .id(SharedString::from(format!("sl-versions-group-{idx}")))
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(8.0))
                        .bg(pill_bg)
                        .border_1()
                        .border_color(border_subtle)
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(group.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(muted)
                                        .child(if locale.is_en() {
                                            format!(
                                                "{} · {} sources",
                                                group.subtitle, group.source_count
                                            )
                                        } else {
                                            format!(
                                                "{} · {} 个来源",
                                                group.subtitle, group.source_count
                                            )
                                        }),
                                ),
                        )
                        .child(badges),
                );
            }
        }

        div()
            .id("sl-versions-panel-scroll")
            .flex_shrink_0()
            .max_h(px(280.0))
            .overflow_y_scroll()
            .p(px(14.0))
            .rounded(px(12.0))
            .bg(card_bg)
            .border_1()
            .border_color(border_subtle)
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .child(l(locale, "歌曲与专辑版本", "Track & Album Versions")),
                            )
                            .child(
                                div()
                                    .on_children_prepainted(|bounds, _, cx| {
                                        twilight_ui::audit::record(
                                            "sl-versions-scope-tracks".to_string(),
                                            bounds,
                                            cx,
                                        );
                                    })
                                    .id("sl-versions-scope-tracks")
                                    .px(px(9.0))
                                    .py(px(3.5))
                                    .rounded_full()
                                    .bg(if scope == "tracks" { accent_bg } else { pill_bg })
                                    .border_1()
                                    .border_color(if scope == "tracks" {
                                        accent_border
                                    } else {
                                        border_subtle
                                    })
                                    .text_size(px(11.0))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_tracks.dispatch(&LocalPagesAction::Curation(
                                            CurationAction::VersionsSetScope("tracks".to_string()),
                                        ));
                                    })
                                    .child(l(locale, "歌曲版本", "Track Versions")),
                            )
                            .child(
                                div()
                                    .on_children_prepainted(|bounds, _, cx| {
                                        twilight_ui::audit::record(
                                            "sl-versions-scope-albums".to_string(),
                                            bounds,
                                            cx,
                                        );
                                    })
                                    .id("sl-versions-scope-albums")
                                    .px(px(9.0))
                                    .py(px(3.5))
                                    .rounded_full()
                                    .bg(if scope == "albums" { accent_bg } else { pill_bg })
                                    .border_1()
                                    .border_color(if scope == "albums" {
                                        accent_border
                                    } else {
                                        border_subtle
                                    })
                                    .text_size(px(11.0))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_albums.dispatch(&LocalPagesAction::Curation(
                                            CurationAction::VersionsSetScope("albums".to_string()),
                                        ));
                                    })
                                    .child(l(locale, "专辑版本", "Album Versions")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .on_children_prepainted(|bounds, _, cx| {
                                        twilight_ui::audit::record(
                                            "sl-versions-open-dialog".to_string(),
                                            bounds,
                                            cx,
                                        );
                                    })
                                    .id("sl-versions-open-dialog")
                                    .px(px(11.0))
                                    .py(px(4.5))
                                    .rounded(px(8.0))
                                    .bg(accent_bg)
                                    .border_1()
                                    .border_color(accent_border)
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_dialog.dispatch(&LocalPagesAction::Curation(
                                            CurationAction::OpenVersionsDialog,
                                        ));
                                    })
                                    .child(l(locale, "打开完整版本管理器", "Open Version Manager")),
                            )
                            .child(
                                div()
                                    .on_children_prepainted(|bounds, _, cx| {
                                        twilight_ui::audit::record(
                                            "sl-versions-close".to_string(),
                                            bounds,
                                            cx,
                                        );
                                    })
                                    .id("sl-versions-close")
                                    .px(px(9.0))
                                    .py(px(4.5))
                                    .rounded(px(8.0))
                                    .bg(pill_bg)
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_close.dispatch(&LocalPagesAction::SetDetailSection(
                                            LibraryDetailSection::Tracks,
                                        ));
                                    })
                                    .child(l(locale, "收起", "Collapse")),
                            ),
                    ),
            )
            .child(list)
            .into_any_element()
    }
}
