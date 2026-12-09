use super::LocalPagesView;
use super::helpers::format_mm_ss;
use super::maintenance::MaintenanceAction;
use super::types::*;
use gpui::prelude::*;
use gpui::{AnyElement, Context, Div, FontWeight, MouseButton, SharedString, div, px, rgb, rgba};
use twilight_core::RecentScope;
use twilight_theme::ThemeIconSlot;
use twilight_ui::{
    ActiveLocaleState, BohrInput, CoverImg, ThemeIcon, UiLocale, l, ui_svg_icon, ui_svgs,
};

pub fn track_provider_key(track: &LibraryTrackItem) -> String {
    let id = track.id.trim();
    if id.starts_with("ncm:") || id.starts_with("ncm-") {
        return "ncm".to_string();
    }
    if id.starts_with("bili:") || id.starts_with("bili-") || id.starts_with("bilibili:") {
        return "bili".to_string();
    }
    if id.starts_with("radio:") {
        return "radio".to_string();
    }
    if id.starts_with("network:")
        || id.starts_with("net:")
        || id.starts_with("webdav:")
        || id.starts_with("subsonic:")
        || id.starts_with("navidrome:")
    {
        return "network".to_string();
    }
    if let Some((prefix, _)) = id.split_once(':') {
        let p = prefix.trim().to_ascii_lowercase();
        if matches!(p.as_str(), "ncm" | "bili" | "radio" | "network" | "local") {
            return p;
        }
    }
    "local".to_string()
}

pub fn recent_provider_label(provider: &str) -> String {
    recent_provider_label_for(provider, UiLocale::ZhCn)
}

pub fn recent_provider_label_for(provider: &str, locale: UiLocale) -> String {
    match provider {
        "all" | "" => l(locale, "全部音源", "All Sources").to_string(),
        "local" => l(locale, "本地音乐", "Local Music").to_string(),
        "ncm" => l(locale, "网易云音乐", "NetEase Cloud Music").to_string(),
        "bili" => "Bilibili".to_string(),
        "radio" => l(locale, "电台", "Radio").to_string(),
        "network" => l(locale, "网络源", "Network").to_string(),
        other => other.to_string(),
    }
}

pub fn distinct_recent_providers(tracks: &[LibraryTrackItem]) -> Vec<String> {
    let mut out = Vec::new();
    for track in tracks {
        let key = track_provider_key(track);
        if !out.contains(&key) {
            out.push(key);
        }
    }
    out
}

pub fn track_matches_format_filter(track: &LibraryTrackItem, format_filter: &str) -> bool {
    let badge = track.format_badge.trim().to_ascii_uppercase();
    match format_filter.trim().to_ascii_lowercase().as_str() {
        "lossless" => {
            [
                "FLAC", "ALAC", "WAV", "APE", "AIFF", "WV", "WAVPACK", "DSD", "DSF", "DFF", "PCM",
                "LOSSLESS", "HI-RES", "HIRES",
            ]
            .iter()
            .any(|kw| badge.contains(kw))
                || track.bit_depth.is_some_and(|bd| bd >= 16)
        }
        "hires" => {
            track.sample_rate_hz.is_some_and(|sr| sr > 48_000)
                || track.bit_depth.is_some_and(|bd| bd >= 24)
                || ["HI-RES", "HIRES", "DSD", "DSF", "DFF", "24BIT", "96K", "192K"]
                    .iter()
                    .any(|kw| badge.contains(kw))
        }
        _ => true,
    }
}

pub fn next_recent_format_filter(current: &str) -> &'static str {
    match current.trim().to_ascii_lowercase().as_str() {
        "lossless" => "hires",
        "hires" => "all",
        _ => "lossless",
    }
}

pub fn recent_format_filter_label(filter: &str) -> &'static str {
    recent_format_filter_label_for(filter, UiLocale::ZhCn)
}

pub fn recent_format_filter_label_for(filter: &str, locale: UiLocale) -> &'static str {
    match filter.trim().to_ascii_lowercase().as_str() {
        "lossless" => l(locale, "无损", "Lossless"),
        "hires" => "Hi-Res",
        _ => l(locale, "全部格式", "All Formats"),
    }
}

pub fn filter_recent_tracks<'a>(
    tracks: &'a [LibraryTrackItem],
    search_query: &str,
    provider_filter: &str,
    format_filter: &str,
) -> Vec<&'a LibraryTrackItem> {
    let q = search_query.trim().to_lowercase();
    let prov = provider_filter.trim().to_ascii_lowercase();
    tracks
        .iter()
        .filter(|t| {
            let q_ok = q.is_empty()
                || t.title.to_lowercase().contains(&q)
                || t.artist.to_lowercase().contains(&q)
                || t.album.to_lowercase().contains(&q);
            let prov_ok =
                prov.is_empty() || prov == "all" || track_provider_key(t) == prov;
            let fmt_ok = track_matches_format_filter(t, format_filter);
            q_ok && prov_ok && fmt_ok
        })
        .collect()
}

fn audited(id: impl Into<String>, child: impl IntoElement) -> Div {
    let key = id.into();
    div()
        .flex()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(key.clone(), bounds, cx);
        })
        .child(child)
}

impl LocalPagesView {
    pub(super) fn render_recent(&self, dark: bool, cx: &Context<Self>) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let m = &self.model.maintenance;
        let search_query = m.recent_search_query.clone();
        let provider_filter = m.effective_recent_provider_filter().to_string();
        let format_filter = m.effective_recent_format_filter().to_string();
        let filters_active =
            !search_query.trim().is_empty() || provider_filter != "all" || format_filter != "all";

        let visible_tracks = filter_recent_tracks(
            &self.model.recent_tracks,
            &search_query,
            &provider_filter,
            &format_filter,
        );
        let visible_track_ids: Vec<String> = visible_tracks.iter().map(|t| t.id.clone()).collect();
        let providers = distinct_recent_providers(&self.model.recent_tracks);
        let show_provider_chips = providers.len() > 1 || provider_filter != "all";

        let act_play_all = self.actions.clone();
        let act_shuffle = self.actions.clone();
        let act_refresh = self.actions.clone();
        let act_scope = self.actions.clone();
        let act_clear_hist = self.actions.clone();
        let act_filter_cycle = self.actions.clone();
        let act_search = self.actions.clone();

        let next_scope = if self.model.recent_scope == RecentScope::All {
            RecentScope::Device
        } else {
            RecentScope::All
        };
        let scope_label = match self.model.recent_scope {
            RecentScope::All => l(locale, "全平台  ⌄", "All Platforms  ⌄"),
            RecentScope::Device => l(locale, "此设备  ⌄", "This Device  ⌄"),
        };
        let next_fmt = next_recent_format_filter(&format_filter).to_string();
        let filter_pill_label = if format_filter == "all" {
            l(locale, "筛选器  ⌄", "Filters  ⌄").to_string()
        } else {
            format!("{}  ⌄", recent_format_filter_label_for(&format_filter, locale))
        };

        let muted = if dark { rgb(0x8e98ab) } else { rgb(0x64748b) };
        let border_subtle = if dark {
            rgba(0xffffff14)
        } else {
            rgba(0x0f172a14)
        };
        let card_bg = if dark {
            rgba(0x161922aa)
        } else {
            rgba(0xffffffd8)
        };
        let pill_bg = if dark {
            rgba(0xffffff0b)
        } else {
            rgba(0x0f172a09)
        };
        let accent_bg = if dark {
            rgba(0x2563eb2c)
        } else {
            rgba(0x2563eb18)
        };
        let accent_border = if dark {
            rgba(0x60a5fa68)
        } else {
            rgba(0x2563eb66)
        };
        let accent_fg = if dark { rgb(0x93c5fd) } else { rgb(0x1d4ed8) };

        let play_all_ids = visible_track_ids.clone();
        let shuffle_ids = visible_track_ids.clone();

        let body: AnyElement = if self.model.recent_tracks.is_empty() {
            div()
                .flex_1()
                .min_h(px(460.0))
                .w_full()
                .rounded(px(16.0))
                .bg(card_bg)
                .border_1()
                .border_color(border_subtle)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(ui_svg_icon(ui_svgs::WAVEFORM, px(36.0), muted.opacity(0.6)))
                .child(
                    div()
                        .mt(px(4.0))
                        .text_size(px(16.0))
                        .font_weight(FontWeight::BOLD)
                        .child(l(locale, "暂无播放记录", "No Playback History")),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(muted)
                        .child(l(
                            locale,
                            "播放歌曲后，记录会显示在这里。",
                            "Tracks you play will appear here.",
                        )),
                )
                .into_any_element()
        } else if visible_tracks.is_empty() {
            let act_reset = self.actions.clone();
            div()
                .flex_1()
                .min_h(px(360.0))
                .w_full()
                .rounded(px(16.0))
                .bg(card_bg)
                .border_1()
                .border_color(border_subtle)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .child(ui_svg_icon(
                    ui_svgs::FILTER_FUNNEL,
                    px(32.0),
                    muted.opacity(0.65),
                ))
                .child(
                    div()
                        .text_size(px(15.5))
                        .font_weight(FontWeight::BOLD)
                        .child(l(locale, "没有匹配的最近播放记录", "No Matching Playback History")),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(muted)
                        .child(l(
                            locale,
                            "可调整关键词、音源或格式筛选条件。",
                            "Try adjusting your search query, source, or format filter.",
                        )),
                )
                .child(audited(
                    "rec-clear-filters",
                    div()
                        .id("rec-clear-filters")
                        .px(px(14.0))
                        .py(px(7.0))
                        .rounded_full()
                        .bg(accent_bg)
                        .border_1()
                        .border_color(accent_border)
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(accent_fg)
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            act_reset.dispatch(&LocalPagesAction::Maintenance(
                                MaintenanceAction::RecentClearFilters,
                            ));
                        })
                        .child(l(locale, "清除筛选", "Clear Filters")),
                ))
                .into_any_element()
        } else {
            let mut list = div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .p(px(10.0))
                .rounded(px(16.0))
                .bg(card_bg)
                .border_1()
                .border_color(border_subtle);
            for (idx, t) in visible_tracks.iter().take(100).enumerate() {
                let tid = t.id.clone();
                let click_tid = t.id.clone();
                let click_ids = visible_track_ids.clone();
                let act = self.actions.clone();
                let act_ctx = self.actions.clone();
                let is_playing = self.model.active_track_id.as_deref() == Some(t.id.as_str());
                let badge = t.format_badge.trim().to_string();
                let row_el = div()
                    .id(SharedString::from(format!("rec-row-{idx}-{}", t.id)))
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(14.0))
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded(px(10.0))
                    .border_1()
                    .border_color(if is_playing {
                        accent_border
                    } else {
                        rgba(0x00000000)
                    })
                    .when(is_playing, |d| d.bg(accent_bg))
                    .hover(|s| {
                        s.bg(if dark {
                            rgba(0xffffff0b)
                        } else {
                            rgba(0x0f172a08)
                        })
                    })
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Right,
                        act_ctx.track_context_handler(tid, None),
                    )
                    .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                        act.dispatch(&LocalPagesAction::Maintenance(
                            MaintenanceAction::RecentPlayTrack {
                                track_id: click_tid.clone(),
                                track_ids: click_ids.clone(),
                            },
                        ));
                    })
                    .child(CoverImg::new(t.cover_url.clone(), px(40.0), px(7.0)))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .when(is_playing, |d| {
                                        d.child(
                                            div()
                                                .text_size(px(11.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(accent_fg)
                                                .child("▶"),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_size(px(13.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .when(is_playing, |d| d.text_color(accent_fg))
                                            .text_ellipsis()
                                            .child(t.title.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .text_ellipsis()
                                    .child(t.artist.clone()),
                            ),
                    )
                    .when(!badge.is_empty(), |d| {
                        d.child(
                            div()
                                .px(px(7.0))
                                .py(px(2.0))
                                .rounded(px(5.0))
                                .bg(pill_bg)
                                .border_1()
                                .border_color(border_subtle)
                                .text_size(px(10.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(muted)
                                .child(badge),
                        )
                    })
                    .child(
                        div()
                            .w(px(200.0))
                            .text_size(px(12.0))
                            .text_color(muted)
                            .text_ellipsis()
                            .child(t.album.clone()),
                    )
                    .child(
                        div()
                            .w(px(56.0))
                            .text_size(px(12.0))
                            .text_color(muted)
                            .child(format_mm_ss(t.duration_sec)),
                    );
                list = list.child(
                    div()
                        .w_full()
                        .on_children_prepainted(move |bounds, _, cx| {
                            twilight_ui::audit::record(format!("rec-row-{idx}"), bounds, cx);
                        })
                        .child(row_el),
                );
            }
            list.into_any_element()
        };

        // Compact format + provider filter strip
        let mut filter_bar = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.0));
        for (key, label) in [
            ("all", l(locale, "全部格式", "All Formats")),
            ("lossless", l(locale, "无损", "Lossless")),
            ("hires", "Hi-Res"),
        ] {
            let sel = format_filter == key;
            let val = key.to_string();
            let act = self.actions.clone();
            let id = format!("rec-filter-{key}");
            filter_bar = filter_bar.child(audited(
                id.clone(),
                div()
                    .id(SharedString::from(id))
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded_full()
                    .bg(if sel { accent_bg } else { pill_bg })
                    .border_1()
                    .border_color(if sel { accent_border } else { border_subtle })
                    .text_size(px(11.5))
                    .text_color(if sel { accent_fg } else { muted })
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        act.dispatch(&LocalPagesAction::Maintenance(
                            MaintenanceAction::RecentSetFormatFilter(val.clone()),
                        ));
                    })
                    .child(label),
            ));
        }

        if show_provider_chips {
            let act_all = self.actions.clone();
            let all_sel = provider_filter == "all";
            filter_bar = filter_bar.child(audited(
                "rec-source-all",
                div()
                    .id("rec-source-all")
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded_full()
                    .bg(if all_sel { accent_bg } else { pill_bg })
                    .border_1()
                    .border_color(if all_sel {
                        accent_border
                    } else {
                        border_subtle
                    })
                    .text_size(px(11.5))
                    .text_color(if all_sel { accent_fg } else { muted })
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        act_all.dispatch(&LocalPagesAction::Maintenance(
                            MaintenanceAction::RecentSetProvider("all".to_string()),
                        ));
                    })
                    .child(l(locale, "全部音源", "All Sources")),
            ));
            for prov in providers {
                let sel = provider_filter == prov;
                let p_val = prov.clone();
                let act = self.actions.clone();
                let id = format!("rec-source-{prov}");
                filter_bar = filter_bar.child(audited(
                    id.clone(),
                    div()
                        .id(SharedString::from(id))
                        .px(px(10.0))
                        .py(px(4.0))
                        .rounded_full()
                        .bg(if sel { accent_bg } else { pill_bg })
                        .border_1()
                        .border_color(if sel { accent_border } else { border_subtle })
                        .text_size(px(11.5))
                        .text_color(if sel { accent_fg } else { muted })
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            act.dispatch(&LocalPagesAction::Maintenance(
                                MaintenanceAction::RecentSetProvider(p_val.clone()),
                            ));
                        })
                        .child(recent_provider_label_for(&prov, locale)),
                ));
            }
        }

        if filters_active {
            let act_clr = self.actions.clone();
            filter_bar = filter_bar.child(audited(
                "rec-clear-filters-inline",
                div()
                    .id("rec-clear-filters-inline")
                    .px(px(9.0))
                    .py(px(4.0))
                    .rounded_full()
                    .text_size(px(11.5))
                    .text_color(accent_fg)
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        act_clr.dispatch(&LocalPagesAction::Maintenance(
                            MaintenanceAction::RecentClearFilters,
                        ));
                    })
                    .child(l(locale, "重置筛选", "Reset Filters")),
            ));
        }

        div()
            .id("lp-recent-scroll")
            .flex()
            .flex_col()
            .gap(px(16.0))
            .size_full()
            .overflow_y_scroll()
            .px(px(48.0))
            .pt(px(24.0))
            .pb(px(116.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_end()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_size(px(30.0))
                                    .font_weight(FontWeight::BOLD)
                                    .line_height(px(34.0))
                                    .child(l(locale, "最近播放", "Recently Played")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(audited(
                                        "rec-play-all",
                                        div()
                                            .id("rec-play-all")
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(7.0))
                                            .px(px(15.0))
                                            .py(px(7.0))
                                            .rounded_full()
                                            .bg(pill_bg)
                                            .border_1()
                                            .border_color(border_subtle)
                                            .when(play_all_ids.is_empty(), |d| d.opacity(0.45))
                                            .when(!play_all_ids.is_empty(), |d| {
                                                d.cursor_pointer().on_mouse_down(
                                                    MouseButton::Left,
                                                    move |_, _, _| {
                                                        act_play_all.dispatch(
                                                            &LocalPagesAction::Maintenance(
                                                                MaintenanceAction::RecentPlayAll {
                                                                    track_ids: play_all_ids.clone(),
                                                                },
                                                            ),
                                                        );
                                                    },
                                                )
                                            })
                                            .child(
                                                ThemeIcon::new(ThemeIconSlot::PlaybackPlay)
                                                    .size(px(12.0)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(l(locale, "播放全部", "Play All")),
                                            ),
                                    ))
                                    .child(audited(
                                        "rec-shuffle",
                                        div()
                                            .id("rec-shuffle")
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(7.0))
                                            .px(px(15.0))
                                            .py(px(7.0))
                                            .rounded_full()
                                            .bg(pill_bg)
                                            .border_1()
                                            .border_color(border_subtle)
                                            .when(shuffle_ids.is_empty(), |d| d.opacity(0.45))
                                            .when(!shuffle_ids.is_empty(), |d| {
                                                d.cursor_pointer().on_mouse_down(
                                                    MouseButton::Left,
                                                    move |_, _, _| {
                                                        act_shuffle.dispatch(
                                                            &LocalPagesAction::Maintenance(
                                                                MaintenanceAction::RecentShuffle {
                                                                    track_ids: shuffle_ids.clone(),
                                                                },
                                                            ),
                                                        );
                                                    },
                                                )
                                            })
                                            .child(
                                                ThemeIcon::new(ThemeIconSlot::LibraryShuffle)
                                                    .size(px(12.0)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(l(locale, "随机播放", "Shuffle")),
                                            ),
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(10.0))
                            .child(audited(
                                "rec-refresh",
                                div()
                                    .id("rec-refresh")
                                    .w(px(32.0))
                                    .h(px(32.0))
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_refresh.dispatch(&LocalPagesAction::RefreshLibrary);
                                    })
                                    .child(div().text_size(px(15.0)).text_color(muted).child("↻")),
                            ))
                            .child(audited(
                                "rec-clear-history",
                                div()
                                    .id("rec-clear-history")
                                    .px(px(12.0))
                                    .py(px(7.0))
                                    .rounded_full()
                                    .bg(pill_bg)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(muted)
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_clear_hist
                                            .dispatch(&LocalPagesAction::OpenAnalyticsClear);
                                    })
                                    .child(l(locale, "清除记录", "Clear History")),
                            ))
                            .child(audited(
                                "rec-platform-pill",
                                div()
                                    .id("rec-platform-pill")
                                    .px(px(14.0))
                                    .py(px(7.0))
                                    .rounded_full()
                                    .bg(pill_bg)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_scope.dispatch(&LocalPagesAction::SetRecentScope(
                                            next_scope,
                                        ));
                                    })
                                    .child(ui_svg_icon(ui_svgs::BOLT, px(13.0), muted))
                                    .child(scope_label),
                            ))
                            .child(audited(
                                "rec-filter-pill",
                                div()
                                    .id("rec-filter-pill")
                                    .px(px(14.0))
                                    .py(px(7.0))
                                    .rounded_full()
                                    .bg(if format_filter != "all" {
                                        accent_bg
                                    } else {
                                        pill_bg
                                    })
                                    .border_1()
                                    .border_color(if format_filter != "all" {
                                        accent_border
                                    } else {
                                        border_subtle
                                    })
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .when(format_filter != "all", |d| d.text_color(accent_fg))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_filter_cycle.dispatch(&LocalPagesAction::Maintenance(
                                            MaintenanceAction::RecentSetFormatFilter(
                                                next_fmt.clone(),
                                            ),
                                        ));
                                    })
                                    .child(ui_svg_icon(ui_svgs::FILTER_FUNNEL, px(13.0), muted))
                                    .child(filter_pill_label),
                            ))
                            .child(audited(
                                "rec-search-input",
                                div().w(px(230.0)).child(
                                    BohrInput::new("rec-search-input", search_query)
                                        .w_full()
                                        .h(px(34.0))
                                        .rounded_full()
                                        .prefix_prime_icon("search", 13.0)
                                        .font_size(12.0)
                                        .placeholder(l(
                                            locale,
                                            "搜索最近播放的歌曲...",
                                            "Search recently played tracks...",
                                        ))
                                        .on_change(move |value, _, _| {
                                            act_search.dispatch(&LocalPagesAction::Maintenance(
                                                MaintenanceAction::RecentSetSearch(value),
                                            ));
                                        }),
                                ),
                            )),
                    ),
            )
            .when(!self.model.recent_tracks.is_empty() || filters_active, |d| {
                d.child(filter_bar)
            })
            .child(body)
            .into_any_element()
    }
}
