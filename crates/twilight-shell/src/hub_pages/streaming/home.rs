use super::*;

pub(super) fn render_streaming_home(
    model: &StreamingPageModel,
    logged_in: bool,
    provider_name: &str,
    actions: &StreamingActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let daily_count = model.daily_tracks.len();
    let bus_play_daily = actions.clone();
    let bus_ref_daily = actions.clone();
    let bus_fm_start = actions.clone();
    let bus_fm_next = actions.clone();
    let bus_fm_trash = actions.clone();
    let bus_ref_top = actions.clone();
    let bus_exp_top = actions.clone();
    let bus_login = actions.clone();
    let active_pid = model.active_provider_id.clone();

    let hero_section: AnyElement = if !logged_in {
        div()
            .relative()
            .w_full()
            .h(px(330.0))
            .rounded(px(22.0))
            .overflow_hidden()
            .border_1()
            .border_color(pal.card_border)
            .bg(linear_gradient(
                135.0,
                linear_color_stop(rgb(0x132038), 0.0),
                linear_color_stop(rgb(0x0f2424), 1.0),
            ))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(14.0))
            .child(
                div()
                    .w(px(58.0))
                    .h(px(58.0))
                    .rounded(px(16.0))
                    .bg(rgba(0x3b82f624))
                    .border_1()
                    .border_color(rgba(0x3b82f63d))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ui_svg_icon(ui_svgs::HEADPHONES, px(26.0), rgb(0x60a5fa))),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(pal.fg_muted)
                    .child(provider_name.to_string()),
            )
            .child(
                div()
                    .text_size(px(34.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(0xffffff))
                    .child(l(locale, "登录后查看推荐", "Sign in to view recommendations")),
            )
            .child(
                div()
                    .id("stream-hero-login-cta")
                    .mt(px(6.0))
                    .px(px(22.0))
                    .py(px(10.0))
                    .rounded_full()
                    .bg(rgb(0xf8fafc))
                    .hover(|s| s.bg(rgb(0xffffff)))
                    .cursor_pointer()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .on_click(move |_, _, _| {
                        bus_login.emit(&StreamingAction::RequestLogin(active_pid.clone()))
                    })
                    .child(
                        ThemeIcon::new(ThemeIconSlot::NavigationPerson)
                            .size(px(15.0))
                            .color(rgb(0x0f172a)),
                    )
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0x0f172a))
                            .child(if locale.is_en() {
                                format!("Sign in to {provider_name}")
                            } else {
                                format!("登录 {provider_name}")
                            }),
                    ),
            )
            .into_any_element()
    } else {
        div()
            .grid()
            .grid_cols(2)
            .gap(px(16.0))
            .w_full()
            .child(
                hub_card(pal)
                    .bg(pal.primary_soft)
                    .border_color(pal.primary_line)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(hub_badge(
                                l(locale, "DAILY MIX · 每日推荐", "DAILY MIX"),
                                HubBadgeTone::Accent,
                                pal,
                            ))
                            .child(
                                BohrIconButton::new(
                                    "stream-daily-refresh",
                                    ThemeIconSlot::NavigationRefresh,
                                )
                                .size(px(28.0), px(14.0))
                                .on_click(move |_, _, _| {
                                    bus_ref_daily.emit(&StreamingAction::RefreshDaily)
                                }),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(20.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(pal.fg)
                            .child(if locale.is_en() {
                                format!("{daily_count} tracks recommended for you today")
                            } else {
                                format!("今日为你推荐 {daily_count} 首歌曲")
                            }),
                    )
                    .child(
                        div().flex().items_center().gap(px(10.0)).child(
                            BohrButton::new(
                                "stream-play-daily",
                                l(locale, "播放每日推荐", "Play Daily Mix"),
                            )
                                .variant(BohrButtonVariant::Primary)
                                .icon(ThemeIconSlot::PlaybackPlay)
                                .disabled(model.daily_tracks.is_empty())
                                .on_click(move |_, _, _| {
                                    bus_play_daily.emit(&StreamingAction::PlayAll("daily".into()));
                                }),
                        ),
                    )
                    .child(div().flex().flex_col().gap(px(4.0)).children(
                        model.daily_tracks.iter().take(5).enumerate().map(|(i, t)| {
                            render_streaming_track_row(
                                i,
                                t,
                                "daily",
                                model.current_playing_track_id.as_deref(),
                                &model.selected_track_ids,
                                false,
                                actions,
                                locale,
                                pal,
                            )
                        }),
                    )),
            )
            .child(
                hub_card(pal)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(hub_badge(
                                if model.personal_fm_active {
                                    l(locale, "PERSONAL FM · 正在漫游", "PERSONAL FM · LIVE")
                                } else {
                                    l(locale, "PERSONAL FM · 私人雷达", "PERSONAL FM · RADAR")
                                },
                                if model.personal_fm_active {
                                    HubBadgeTone::Success
                                } else {
                                    HubBadgeTone::Info
                                },
                                pal,
                            )),
                    )
                    .when_some(model.personal_fm_track.clone(), |this, fm| {
                        let trash_id = fm.id.clone();
                        let b_next = bus_fm_next.clone();
                        let b_trash = bus_fm_trash.clone();
                        let b_start = bus_fm_start.clone();
                        this.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(14.0))
                                .child(CoverImg::new(fm.cover_url.clone(), px(72.0), px(12.0)))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.0))
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .text_size(px(17.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(pal.fg)
                                                .text_ellipsis()
                                                .child(fm.title),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .text_color(pal.fg_muted)
                                                .text_ellipsis()
                                                .child(format!("{} · {}", fm.artist, fm.album)),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    BohrButton::new(
                                        "fm-start",
                                        if model.personal_fm_active {
                                            l(locale, "继续私人 FM", "Resume Personal FM")
                                        } else {
                                            l(locale, "启动私人 FM", "Start Personal FM")
                                        },
                                    )
                                    .variant(BohrButtonVariant::Primary)
                                    .icon(ThemeIconSlot::PlaybackPlay)
                                    .on_click(
                                        move |_, _, _| {
                                            b_start.emit(&StreamingAction::StartPersonalFm)
                                        },
                                    ),
                                )
                                .child(
                                    BohrButton::new("fm-next", l(locale, "下一首", "Next"))
                                        .variant(BohrButtonVariant::Secondary)
                                        .icon(ThemeIconSlot::PlaybackNext)
                                        .on_click(move |_, _, _| {
                                            b_next.emit(&StreamingAction::NextPersonalFm)
                                        }),
                                )
                                .child(
                                    BohrButton::new("fm-trash", l(locale, "不喜欢", "Dislike"))
                                        .variant(BohrButtonVariant::Danger)
                                        .size(BohrButtonSize::Sm)
                                        .on_click(move |_, _, _| {
                                            b_trash.emit(&StreamingAction::TrashPersonalFm(
                                                trash_id.clone(),
                                            ))
                                        }),
                                ),
                        )
                    })
                    .when(model.personal_fm_track.is_none(), |this| {
                        let b_start = bus_fm_start.clone();
                        this.child(hub_empty_state(
                            ThemeIconSlot::NavigationStreaming,
                            l(locale, "私人 FM 待命", "Personal FM Ready"),
                            l(
                                locale,
                                "根据你的红心和听歌偏好即时生成流式电台",
                                "Instant personalized radio generated from your favorites and listening history",
                            ),
                            Some(
                                BohrButton::new(
                                    "fm-boot",
                                    l(locale, "启动私人 FM", "Start Personal FM"),
                                )
                                    .variant(BohrButtonVariant::Primary)
                                    .on_click(move |_, _, _| {
                                        b_start.emit(&StreamingAction::StartPersonalFm)
                                    }),
                            ),
                            pal,
                        ))
                    }),
            )
            .into_any_element()
    };

    let visible_toplists: Vec<&StreamingToplistCard> = if model.toplists_expanded {
        model.toplists.iter().collect()
    } else {
        model.toplists.iter().take(4).collect()
    };

    let toplist_gradients: [(u32, u32); 4] = [
        (0x6366f1, 0x8b5cf6),
        (0x10b981, 0x34d399),
        (0x0ea5e9, 0x38bdf8),
        (0xef4444, 0xf97316),
    ];

    let toplists_section = div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            div()
                .flex()
                .items_end()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.primary)
                                .child("NETEASE CLOUD MUSIC"),
                        )
                        .child(
                            div()
                                .text_size(px(22.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(l(locale, "网易云排行榜", "NetEase Charts")),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(pal.fg_muted)
                                .child(l(
                                    locale,
                                    "听见此刻，正在流行的好音乐。",
                                    "Hear what is trending right now.",
                                )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            BohrIconButton::new("top-refresh", ThemeIconSlot::NavigationRefresh)
                                .size(px(32.0), px(14.0))
                                .on_click(move |_, _, _| {
                                    bus_ref_top.emit(&StreamingAction::RefreshToplists)
                                }),
                        )
                        .child(
                            BohrButton::new(
                                "top-expand",
                                if model.toplists_expanded {
                                    l(locale, "收起榜单", "Collapse Charts")
                                } else {
                                    l(locale, "全部榜单 ↗", "All Charts ↗")
                                },
                            )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .on_click(move |_, _, _| {
                                bus_exp_top.emit(&StreamingAction::ToggleToplistsExpanded)
                            }),
                        ),
                ),
        )
        .child(div().grid().grid_cols(4).gap(px(14.0)).children(
            visible_toplists.into_iter().enumerate().map(|(i, chart)| {
                let cid = chart.id.clone();
                let bus = actions.clone();
                let (c1, c2) = toplist_gradients[i % toplist_gradients.len()];
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "toplist-{i}-{}",
                        chart.id
                    ))))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .p(px(16.0))
                    .rounded(px(16.0))
                    .bg(pal.card_bg)
                    .border_1()
                    .border_color(pal.card_border)
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.hover_bg))
                    .on_click(move |_, _, _| bus.emit(&StreamingAction::OpenToplist(cid.clone())))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(12.0))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .w(px(52.0))
                                            .h(px(52.0))
                                            .rounded(px(12.0))
                                            .flex_shrink_0()
                                            .bg(linear_gradient(
                                                135.0,
                                                linear_color_stop(rgb(c1), 0.0),
                                                linear_color_stop(rgb(c2), 1.0),
                                            ))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(0xffffff))
                                            .child(chart.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .min_w_0()
                                            .gap(px(3.0))
                                            .child(
                                                div()
                                                    .text_size(px(15.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(pal.fg)
                                                    .text_ellipsis()
                                                    .child(chart.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .text_color(pal.fg_muted)
                                                    .child(chart.update_frequency.clone()),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(pal.fg_muted)
                                    .child("↗"),
                            ),
                    )
                    .children(
                        chart
                            .preview_tracks
                            .iter()
                            .take(3)
                            .enumerate()
                            .map(|(ti, line)| {
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .w(px(18.0))
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(if ti == 0 {
                                                pal.primary
                                            } else {
                                                pal.fg_muted
                                            })
                                            .child(format!("{:02}", ti + 1)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .text_size(px(12.0))
                                            .text_color(pal.fg)
                                            .child(line.clone()),
                                    )
                            }),
                    )
            }),
        ));

    let rec_playlists_section = (!model.recommend_playlists.is_empty()).then(|| {
        hub_card(pal)
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(pal.fg)
                    .child(l(locale, "推荐歌单", "Recommended Playlists")),
            )
            .child(render_playlist_card_grid(
                &model.recommend_playlists,
                "rec-pl",
                actions,
                locale,
                pal,
            ))
    });

    let extra_rec_sections: Vec<AnyElement> = model
        .rec_sections
        .iter()
        .filter(|s| s.key != "daily" && !s.tracks.is_empty())
        .map(|sec| {
            let sec_key = sec.key.clone();
            let bus_sec = actions.clone();
            hub_card(pal)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(16.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(pal.fg)
                                        .child(sec.title.clone()),
                                )
                                .when_some(sec.subtitle.clone(), |d, sub| {
                                    d.child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(pal.fg_muted)
                                            .child(sub),
                                    )
                                }),
                        )
                        .child(
                            BohrButton::new(
                                format!("rec-sec-play-{}", sec.key),
                                l(locale, "播放推荐", "Play Mix"),
                            )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Soft)
                                .on_click(move |_, _, _| {
                                    bus_sec.emit(&StreamingAction::PlayAll(sec_key.clone()));
                                }),
                        ),
                )
                .child(div().flex().flex_col().gap(px(4.0)).children(
                    sec.tracks.iter().take(6).enumerate().map(|(ti, tr)| {
                        render_streaming_track_row(
                            ti,
                            tr,
                            &sec.key,
                            model.current_playing_track_id.as_deref(),
                            &model.selected_track_ids,
                            false,
                            actions,
                            locale,
                            pal,
                        )
                    }),
                ))
                .into_any_element()
        })
        .collect();

    div()
        .flex()
        .flex_col()
        .gap(px(22.0))
        .child(hero_section)
        .child(toplists_section)
        .when(logged_in, |this| this.children(extra_rec_sections))
        .when_some(
            if logged_in {
                rec_playlists_section
            } else {
                None
            },
            |this, el| this.child(el),
        )
        .into_any_element()
}
