use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum RadioPodcastTab {
    #[default]
    Radio,
    Podcast,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RadioStationItem {
    pub id: String,
    pub name: String,
    pub stream_url: String,
    pub homepage: Option<String>,
    pub country_code: Option<String>,
    pub codec: Option<String>,
    pub bitrate_kbps: Option<u32>,
    pub tags: Vec<String>,
    pub allow_insecure_http: bool,
    pub favicon_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RadioBrowserResult {
    #[serde(default)]
    pub homepage: Option<String>,
    pub station_uuid: String,
    pub name: String,
    pub stream_url: String,
    pub country_code: Option<String>,
    pub codec: Option<String>,
    pub bitrate_kbps: Option<u32>,
    pub tags: Vec<String>,
    pub votes: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PodcastEpisodeItem {
    pub guid: String,
    pub title: String,
    pub duration_sec: f64,
    pub progress_sec: f64,
    pub playback_rate: f32,
    pub published_at: Option<String>,
    pub completed: bool,
    pub summary: Option<String>,
    pub audio_url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PodcastSubscriptionItem {
    pub id: String,
    pub title: String,
    pub author: Option<String>,
    pub feed_url: String,
    pub cover_url: Option<String>,
    pub episode_count: usize,
    pub last_error: Option<String>,
    pub episodes: Vec<PodcastEpisodeItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RadioPodcastPageModel {
    pub tab: RadioPodcastTab,
    pub station_name_input: String,
    pub station_url_input: String,
    pub allow_insecure_http: bool,
    pub m3u_pls_input: String,
    pub directory_query: String,
    #[serde(skip)]
    pub directory_generation: u64,
    #[serde(default)]
    pub directory_error: Option<String>,
    pub directory_busy: bool,
    pub directory_results: Vec<RadioBrowserResult>,
    pub stations: Vec<RadioStationItem>,
    pub active_station_id: Option<String>,
    pub podcast_feed_input: String,
    pub podcast_busy: bool,
    pub subscriptions: Vec<PodcastSubscriptionItem>,
    pub selected_podcast_id: Option<String>,
    pub active_episode_guid: Option<String>,
    pub playback_rate: f32,
    pub form_busy: bool,
    #[serde(default)]
    pub notice: Option<String>,
    #[serde(default)]
    pub undo_token: Option<String>,
    pub error: Option<String>,
}

impl Default for RadioPodcastPageModel {
    fn default() -> Self {
        Self {
            tab: RadioPodcastTab::Radio,
            station_name_input: String::new(),
            station_url_input: String::new(),
            allow_insecure_http: false,
            m3u_pls_input: String::new(),
            directory_query: String::new(),
            directory_generation: 0,
            directory_error: None,
            directory_busy: false,
            directory_results: Vec::new(),
            stations: Vec::new(),
            active_station_id: None,
            podcast_feed_input: String::new(),
            podcast_busy: false,
            subscriptions: Vec::new(),
            selected_podcast_id: None,
            active_episode_guid: None,
            playback_rate: 1.0,
            form_busy: false,
            notice: None,
            undo_token: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum RadioPodcastAction {
    RefreshStations,
    SelectTab(RadioPodcastTab),
    UpdateStationName(String),
    UpdateStationUrl(String),
    ToggleAllowHttp(bool),
    AddStation,
    UpdatePlaylistImport(String),
    ImportM3uOrPls,
    UpdateDirectoryQuery(String),
    SearchDirectory,
    AddDirectoryStation(String),
    PlayStation(String),
    RemoveStation(String),
    UpdateFeedUrl(String),
    SubscribeFeed,
    RefreshAllFeeds,
    RefreshFeed(String),
    SelectPodcast(String),
    UnsubscribeFeed(String),
    RestoreUnsubscribe(String),
    PlayEpisode {
        podcast_id: String,
        guid: String,
    },
    ToggleEpisodeCompleted {
        podcast_id: String,
        guid: String,
    },
    SeekEpisodeProgress {
        podcast_id: String,
        guid: String,
        position_sec: f64,
    },
    SetPlaybackRate(f32),
}

pub type RadioPodcastActions = ActionBus<RadioPodcastAction>;

/// Computes normalized episode progress (`0.0..=100.0`) and remaining label (`剩余 MM:SS`).
pub fn format_episode_progress(episode: &PodcastEpisodeItem) -> (f64, String) {
    format_episode_progress_for(episode, UiLocale::ZhCn)
}

pub fn format_episode_progress_for(
    episode: &PodcastEpisodeItem,
    locale: UiLocale,
) -> (f64, String) {
    if episode.completed {
        return (100.0, l(locale, "已播完", "Played").to_string());
    }
    if episode.progress_sec <= 0.5 {
        return (0.0, format_duration_mmss(episode.duration_sec));
    }
    if episode.duration_sec.is_finite() && episode.duration_sec > 0.0 {
        let pct = ((episode.progress_sec / episode.duration_sec) * 100.0).clamp(0.0, 100.0);
        let rem = (episode.duration_sec - episode.progress_sec).max(0.0);
        let label = if locale.is_en() {
            format!("{} left", format_duration_mmss(rem))
        } else {
            format!("剩余 {}", format_duration_mmss(rem))
        };
        (pct, label)
    } else {
        let label = if locale.is_en() {
            format!("{} played", format_duration_mmss(episode.progress_sec))
        } else {
            format!("已听 {}", format_duration_mmss(episode.progress_sec))
        };
        (0.0, label)
    }
}

/// Counts stream URLs discoverable in pasted M3U/PLS playlist text prior to import.
pub fn parse_m3u_pls_preview_count(raw: &str) -> usize {
    raw.lines()
        .filter(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                return false;
            }
            if let Some((_, val)) = trimmed.split_once('=') {
                let low = trimmed.to_ascii_lowercase();
                return low.starts_with("file")
                    && (val.contains("http://") || val.contains("https://"));
            }
            trimmed.starts_with("http://") || trimmed.starts_with("https://")
        })
        .count()
}

#[derive(Clone, IntoElement)]
pub struct RadioPodcastPageView {
    pub model: RadioPodcastPageModel,
    pub actions: RadioPodcastActions,
}

impl RadioPodcastPageView {
    pub fn new(model: RadioPodcastPageModel, actions: RadioPodcastActions) -> Self {
        Self { model, actions }
    }
}

impl RenderOnce for RadioPodcastPageView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = HubPalette::resolve(cx);
        podcast_page::page(&self.model,&self.actions,window,cx,&pal)
    }
}

pub(super) fn render_radio_workspace(
    model: &RadioPodcastPageModel,
    actions: &RadioPodcastActions,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
    width: f32,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let f_sname = make_focus_handle("rp-st-name", window, cx);
    let f_surl = make_focus_handle("rp-st-url", window, cx);
    let f_m3u = make_focus_handle("rp-m3u", window, cx);
    let f_dir = make_focus_handle("rp-dir-q", window, cx);

    let b_sn = actions.clone();
    let b_su = actions.clone();
    let b_http = actions.clone();
    let b_add = actions.clone();
    let b_m3u = actions.clone();
    let b_imp = actions.clone();
    let b_dq = actions.clone();
    let b_dsub = actions.clone();
    let b_dsearch = actions.clone();
    let narrow = width <= 680.;
    let medium = width <= 880.;

    let badge_title = |icon_el: AnyElement, title: &'static str, subtitle: Option<&'static str>| {
        div()
            .flex()
            .flex_row()
            .items_start()
            .gap(px(10.0))
            .child(
                div()
                    .size(px(32.0))
                    .rounded(px(8.0))
                    .bg(pal.primary.opacity(0.12))
                    .border_1()
                    .border_color(pal.primary.opacity(0.2))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon_el),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .text_size(px(14.5))
                    .font_weight(FontWeight::BOLD)
                    .text_color(pal.fg)
                    .child(title)
                    .when_some(subtitle, |v, sub| {
                        v.child(
                            div()
                                .font_weight(FontWeight::NORMAL)
                                .text_size(px(12.))
                                .text_color(pal.fg_muted)
                                .child(sub),
                        )
                    }),
            )
    };
    let next_http = !model.allow_insecure_http;
    let tools_col = div()
        .when(medium && !narrow, |v| v.grid().grid_cols(2))
        .when(!medium || narrow, |v| v.flex().flex_col())
        .gap(px(14.0))
        .when(medium, |v| v.w_full())
        .when(!medium, |v| v.w(px(340.0)))
        .flex_shrink_0()
        .child(
            podcast_page::card(pal)
                .flex()
                .flex_col()
                .gap(px(12.))
                .p(px(18.))
                .child(badge_title(
                    ThemeIcon::new(ThemeIconSlot::LibraryAdd)
                        .size(px(14.0))
                        .color(pal.primary)
                        .into_any_element(),
                    l(locale, "添加电台", "Add Station"),
                    None,
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(pal.fg_muted)
                                .child(l(locale, "电台名称", "Station Name")),
                        )
                        .child(
                            BohrInput::new("rp-name-in", model.station_name_input.clone())
                                .max_length(120)
                                .placeholder(l(locale, "例如：BBC Radio 1", "e.g. BBC Radio 1"))
                                .track_focus(f_sname)
                                .on_change(move |v, win, _| {
                                    b_sn.emit(&RadioPodcastAction::UpdateStationName(v));
                                    win.refresh();
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(pal.fg_muted)
                                .child(l(locale, "流地址", "Stream URL")),
                        )
                        .child(
                            BohrInput::new("rp-url-in", model.station_url_input.clone())
                                .max_length(2048)
                                .placeholder(l(locale, "https:// 或 http://", "https:// or http://"))
                                .track_focus(f_surl)
                                .on_change(move |v, win, _| {
                                    b_su.emit(&RadioPodcastAction::UpdateStationUrl(v));
                                    win.refresh();
                                }),
                        ),
                )
                .child(
                    div()
                        .on_children_prepainted(|b, _, cx| {
                            twilight_ui::audit::record("rp-allow-http".into(), b, cx)
                        })
                        .child(
                            div()
                                .id("rp-allow-http")
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .cursor_pointer()
                                .on_click(move |_, _, _| {
                                    b_http.emit(&RadioPodcastAction::ToggleAllowHttp(next_http));
                                })
                                .child(
                                    div()
                                        .size(px(15.0))
                                        .rounded(px(4.0))
                                        .bg(if model.allow_insecure_http {
                                            pal.primary
                                        } else {
                                            Hsla::transparent_black()
                                        })
                                        .border_1()
                                        .border_color(if model.allow_insecure_http {
                                            pal.primary
                                        } else {
                                            rgba(0xffffff38).into()
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(10.0))
                                        .text_color(rgb(0xffffff))
                                        .when(model.allow_insecure_http, |this| this.child("✓")),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(pal.fg_muted)
                                        .child(l(locale, "允许 HTTP 流地址", "Allow HTTP stream URLs")),
                                ),
                        ),
                )
                .child(
                    BohrButton::new("rp-add-station", l(locale, "添加到我的电台", "Add to My Radio"))
                        .variant(BohrButtonVariant::Primary)
                        .disabled(model.form_busy)
                        .on_click(move |_, _, _| b_add.emit(&RadioPodcastAction::AddStation)),
                ),
        )
        .child(
            podcast_page::card(pal)
                .flex()
                .flex_col()
                .gap(px(12.))
                .p(px(18.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(badge_title(
                            ui_svg_icon(ui_svgs::UPLOAD, px(14.0), pal.primary),
                            l(locale, "导入播放列表", "Import Playlist"),
                            Some(l(
                                locale,
                                "粘贴 M3U 或 PLS 内容，批量导入电台。",
                                "Paste M3U or PLS content to batch import stations.",
                            )),
                        )),
                )
                .child(
                    BohrInput::new("rp-m3u-in", model.m3u_pls_input.clone())
                        .multiline(4)
                        .placeholder("#EXTM3U\n#EXTINF:-1,Station\nhttps://example/stream")
                        .track_focus(f_m3u)
                        .on_change(move |v, win, _| {
                            b_m3u.emit(&RadioPodcastAction::UpdatePlaylistImport(v));
                            win.refresh();
                        }),
                )
                .child(
                    BohrButton::new("rp-import-m3u", l(locale, "导入列表", "Import Playlist"))
                        .variant(BohrButtonVariant::Secondary)
                        .disabled(model.form_busy || model.m3u_pls_input.trim().is_empty())
                        .on_click(move |_, _, _| b_imp.emit(&RadioPodcastAction::ImportM3uOrPls)),
                ),
        )
        .child(
            podcast_page::card(pal)
                .flex()
                .flex_col()
                .gap(px(12.))
                .p(px(18.))
                .when(medium && !narrow, |v| v.col_span(2))
                .child(badge_title(
                    ThemeIcon::new(ThemeIconSlot::LibrarySearch)
                        .size(px(14.0))
                        .color(pal.primary)
                        .into_any_element(),
                    l(locale, "发现电台", "Discover Radio"),
                    None,
                ))
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(
                            BohrInput::new("rp-dir-in", model.directory_query.clone())
                                .max_length(120)
                                .placeholder(l(locale, "jazz / 中文 / BBC", "jazz / lo-fi / BBC"))
                                .track_focus(f_dir)
                                .on_change(move |v, win, _| {
                                    b_dq.emit(&RadioPodcastAction::UpdateDirectoryQuery(v));
                                    win.refresh();
                                })
                                .on_submit(move |_, _, _| {
                                    b_dsub.emit(&RadioPodcastAction::SearchDirectory);
                                })
                                .flex_1(),
                        )
                        .child(
                            BohrButton::new(
                                "rp-dir-search",
                                if model.directory_busy {
                                    l(locale, "搜索中…", "Searching…")
                                } else {
                                    l(locale, "搜索", "Search")
                                },
                            )
                            .variant(BohrButtonVariant::Primary)
                            .disabled(
                                model.directory_busy || model.directory_query.trim().is_empty(),
                            )
                            .on_click(move |_, _, _| {
                                b_dsearch.emit(&RadioPodcastAction::SearchDirectory)
                            }),
                        ),
                )
                .children(model.directory_results.iter().enumerate().map(|(i, row)| {
                    let uuid = row.station_uuid.clone();
                    let bus = actions.clone();
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .p(px(8.0))
                        .rounded(pal.radius_sm)
                        .bg(pal.subtle_bg)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(pal.fg)
                                        .text_ellipsis()
                                        .child(row.name.clone()),
                                )
                                .child(div().text_size(px(11.0)).text_color(pal.fg_muted).child({
                                    let mut parts = Vec::new();
                                    if let Some(v) = &row.country_code {
                                        parts.push(v.clone());
                                    }
                                    if let Some(v) = row.bitrate_kbps {
                                        parts.push(format!("{v} kbps"));
                                    }
                                    if let Some(v) = &row.codec {
                                        parts.push(v.clone());
                                    }
                                    parts.extend(row.tags.iter().take(3).cloned());
                                    parts.join(" · ")
                                })),
                        )
                        .child(
                            BohrButton::new(
                                format!("rp-dir-add-{i}"),
                                l(locale, "收藏", "Save"),
                            )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Soft)
                                .disabled(model.form_busy)
                                .on_click(move |_, _, _| {
                                    bus.emit(&RadioPodcastAction::AddDirectoryStation(
                                        uuid.clone(),
                                    ));
                                }),
                        )
                })),
        );

    let stations_col = podcast_page::card(pal)
        .flex()
        .flex_col()
        .gap(px(12.))
        .p(px(18.))
        .flex_1()
        .min_w_0()
        .when(medium, |v| v.w_full())
        .min_h(px(470.0))
        .p(px(if narrow { 18. } else { 30. }))
        .gap(px(14.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.primary)
                                .child("MY LIBRARY"),
                        )
                        .child(
                            div()
                                .text_size(px(20.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(l(locale, "我的电台", "My Radio")),
                        ),
                )
                .child(hub_badge(
                    if locale.is_en() {
                        format!("{} stations", model.stations.len())
                    } else {
                        format!("{} 个电台", model.stations.len())
                    },
                    HubBadgeTone::Accent,
                    pal,
                )),
        )
        .child(if model.stations.is_empty() {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(
                    div()
                        .w(px(40.0))
                        .h(px(40.0))
                        .rounded(px(12.0))
                        .bg(pal.primary_soft)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            ThemeIcon::new(ThemeIconSlot::NavigationRadio)
                                .size(px(18.0))
                                .color(pal.primary),
                        ),
                )
                .child(
                    div()
                        .text_size(px(15.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(pal.fg)
                        .child(l(locale, "还没有收藏的电台", "No Saved Radio Stations")),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(pal.fg_muted)
                        .child(l(
                            locale,
                            "添加或导入电台。",
                            "Add a station URL or import a playlist.",
                        )),
                )
                .into_any_element()
        } else {
            div()
                .grid()
                .grid_cols(if narrow {
                    1
                } else {
                    (((if medium { width } else { width - 374. }) - 60. + 12.) / 230.)
                        .floor()
                        .max(1.) as u16
                })
                .gap(px(12.0))
                .children(model.stations.iter().enumerate().map(|(i, st)| {
                    div().border_1().bg(pal.card_bg.opacity(0.82))
                        .flex()
                        .flex_col()
                        .min_h(px(144.))
                        .gap(px(16.))
                        .p(px(15.))
                        .rounded(px(15.))
                        .justify_between()
                        .border_color(pal.card_border)
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap(px(10.))
                                .child(
                                    div()
                                        .size(px(30.))
                                        .flex_shrink_0()
                                        .rounded(px(9.))
                                        .bg(pal.primary_soft)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            ThemeIcon::new(ThemeIconSlot::NavigationRadio)
                                                .size(px(15.))
                                                .color(pal.primary),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .items_start()
                                        .gap(px(4.))
                                        .child(
                                            div()
                                                .text_size(px(14.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(pal.fg)
                                                .text_ellipsis()
                                                .child(st.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .w_full()
                                                .text_size(px(11.))
                                                .text_color(pal.fg_muted)
                                                .text_ellipsis()
                                                .child(st.homepage.clone().unwrap_or_else(|| {
                                                    if st.tags.is_empty() {
                                                        l(locale, "网络电台", "Internet Radio").into()
                                                    } else {
                                                        st.tags
                                                            .iter()
                                                            .take(3)
                                                            .cloned()
                                                            .collect::<Vec<_>>()
                                                            .join(", ")
                                                    }
                                                })),
                                        )
                                        .when(st.allow_insecure_http, |v| {
                                            v.child(div().mt(px(3.)).rounded(px(99.)).px(px(7.)).py(px(2.))
                                                .bg(Hsla::from(rgb(0xf59e0b)).opacity(0.15)).text_color(rgb(0xb45309))
                                                .text_size(px(11.)).line_height(px(16.)).font_weight(FontWeight::SEMIBOLD).child("HTTP"))
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_start()
                                .gap(px(8.0))
                                .child(podcast_page::button(
                                    format!("rp-play-st-{i}"),
                                    l(locale, "播放", "Play"),
                                    Some(ThemeIconSlot::PlaybackPlay),
                                    true,
                                    34.,
                                    false,
                                    RadioPodcastAction::PlayStation(st.id.clone()),
                                    actions,
                                    pal,
                                ))
                                .child(podcast_page::button(
                                    format!("rp-del-st-{i}"),
                                    l(locale, "删除", "Delete"),
                                    None,
                                    false,
                                    34.,
                                    model.form_busy,
                                    RadioPodcastAction::RemoveStation(st.id.clone()),
                                    actions,
                                    pal,
                                )),
                        )
                }))
                .into_any_element()
        });

    div()
        .flex()
        .when(medium, |v| v.flex_col())
        .items_start()
        .gap(px(if narrow { 18. } else { 34. }))
        .child(tools_col)
        .child(stations_col)
        .into_any_element()
}
