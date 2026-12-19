use super::*;

pub(super) fn render_streaming_library(
    model: &StreamingPageModel,
    logged_in: bool,
    actions: &StreamingActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    if !logged_in {
        let bus = actions.clone();
        let pid = model.active_provider_id.clone();
        return div()
            .w_full()
            .py(px(58.0))
            .rounded(px(18.0))
            .bg(pal.card_bg)
            .border_1()
            .border_color(pal.card_border)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .child(ui_svg_icon(ui_svgs::USER_OUTLINE, px(44.0), pal.fg_muted))
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(pal.fg)
                    .child(l(
                        locale,
                        "请先登录网易云音乐",
                        "Sign in to NetEase Cloud Music first",
                    )),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(pal.fg_muted)
                    .child(l(
                        locale,
                        "登录后即可加载我收藏的歌曲和在线歌单",
                        "Sign in to load your liked tracks and online playlists",
                    )),
            )
            .child(
                div()
                    .id("lib-login")
                    .mt(px(4.0))
                    .px(px(20.0))
                    .py(px(9.0))
                    .rounded(px(10.0))
                    .bg(rgb(0x2563eb))
                    .hover(|s| s.bg(rgb(0x3b82f6)))
                    .cursor_pointer()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .on_click(move |_, _, _| bus.emit(&StreamingAction::RequestLogin(pid.clone())))
                    .child(ui_svg_icon(ui_svgs::USER_OUTLINE, px(14.5), rgb(0xffffff)))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0xffffff))
                            .child(l(locale, "账号登录", "Account Login")),
                    ),
            )
            .into_any_element();
    }

    let bus_play_liked = actions.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            hub_card(pal)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(16.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(format!(
                                    "{} ({})",
                                    l(locale, "我喜欢的音乐", "Liked Songs"),
                                    model.liked_tracks.len()
                                )),
                        )
                        .child(
                            BohrButton::new("lib-play-all", l(locale, "播放全部", "Play All"))
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Primary)
                                .icon(ThemeIconSlot::PlaybackPlay)
                                .disabled(model.liked_tracks.is_empty())
                                .on_click(move |_, _, _| {
                                    bus_play_liked.emit(&StreamingAction::PlayAll("liked".into()));
                                }),
                        ),
                )
                .child(
                    div().flex().flex_col().gap(px(4.0)).children(
                        model
                            .liked_tracks
                            .iter()
                            .take(20)
                            .enumerate()
                            .map(|(i, t)| {
                                render_streaming_track_row(
                                    i,
                                    t,
                                    "liked",
                                    model.current_playing_track_id.as_deref(),
                                    &model.selected_track_ids,
                                    false,
                                    actions,
                                    locale,
                                    pal,
                                )
                            }),
                    ),
                ),
        )
        .when(!model.user_playlists.is_empty(), |this| {
            this.child(
                hub_card(pal)
                    .child(
                        div()
                            .text_size(px(16.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(pal.fg)
                            .child(format!(
                                "{} ({})",
                                l(locale, "收藏与创建的歌单", "Saved & Created Playlists"),
                                model.user_playlists.len()
                            )),
                    )
                    .child(render_playlist_card_grid(
                        &model.user_playlists,
                        "usr-pl",
                        actions,
                        locale,
                        pal,
                    )),
            )
        })
        .into_any_element()
}

pub(super) fn render_streaming_cloud(
    model: &StreamingPageModel,
    logged_in: bool,
    actions: &StreamingActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    if !logged_in {
        let bus = actions.clone();
        let pid = model.active_provider_id.clone();
        return div()
            .w_full()
            .py(px(58.0))
            .rounded(px(18.0))
            .bg(pal.card_bg)
            .border_1()
            .border_color(pal.card_border)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .child(ui_svg_icon(ui_svgs::USER_OUTLINE, px(44.0), pal.fg_muted))
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(pal.fg)
                    .child(l(
                        locale,
                        "请先登录网易云音乐",
                        "Sign in to NetEase Cloud Music first",
                    )),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(pal.fg_muted)
                    .child(l(
                        locale,
                        "登录后即可管理音乐云盘中的歌曲和传输任务",
                        "Sign in to manage cloud songs and transfer tasks",
                    )),
            )
            .child(
                div()
                    .id("cloud-login")
                    .mt(px(4.0))
                    .px(px(20.0))
                    .py(px(9.0))
                    .rounded(px(10.0))
                    .bg(rgb(0x2563eb))
                    .hover(|s| s.bg(rgb(0x3b82f6)))
                    .cursor_pointer()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .on_click(move |_, _, _| bus.emit(&StreamingAction::RequestLogin(pid.clone())))
                    .child(ui_svg_icon(ui_svgs::USER_OUTLINE, px(14.5), rgb(0xffffff)))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0xffffff))
                            .child(l(locale, "账号登录", "Account Login")),
                    ),
            )
            .into_any_element();
    }

    let bus_refresh = actions.clone();
    let bus_choose = actions.clone();
    let bus_play_all = actions.clone();

    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            hub_card(pal).child(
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
                                    .child(if locale.is_en() {
                                        format!("My Music Cloud · {} tracks", model.cloud_total)
                                    } else {
                                        format!("我的音乐云盘 · {} 首", model.cloud_total)
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(pal.fg_muted)
                                    .child(l(
                                        locale,
                                        "支持无损 FLAC / MP3 / M4A 断点分片上传与校验下载",
                                        "Supports resumable FLAC / MP3 / M4A chunked uploads & verified downloads",
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                BohrButton::new("cloud-refresh", l(locale, "刷新", "Refresh"))
                                    .size(BohrButtonSize::Sm)
                                    .icon(ThemeIconSlot::NavigationRefresh)
                                    .on_click(move |_, _, _| {
                                        bus_refresh.emit(&StreamingAction::RefreshCloud)
                                    }),
                            )
                            .child(
                                BohrButton::new(
                                    "cloud-choose",
                                    l(locale, "选择本地音频上传", "Upload Local Audio"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Primary)
                                    .icon(ThemeIconSlot::LibraryAdd)
                                    .on_click(move |_, _, _| {
                                        bus_choose.emit(&StreamingAction::ChooseCloudFiles)
                                    }),
                            )
                            .child(
                                BohrButton::new(
                                    "cloud-play-all",
                                    l(locale, "播放全部", "Play All"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Soft)
                                    .disabled(model.cloud_songs.is_empty())
                                    .on_click(move |_, _, _| {
                                        bus_play_all
                                            .emit(&StreamingAction::PlayAll("cloud".into()));
                                    }),
                            ),
                    ),
            ),
        )
        .when(!model.cloud_pending_files.is_empty(), |this| {
            this.child(
                hub_card(pal)
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.fg)
                            .child(l(locale, "待上传队列", "Pending Uploads")),
                    )
                    .children(model.cloud_pending_files.iter().enumerate().map(|(i, f)| {
                        let h_up = f.handle.clone();
                        let h_rm = f.handle.clone();
                        let b_up = actions.clone();
                        let b_rm = actions.clone();
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .p(px(10.0))
                            .rounded(pal.radius_md)
                            .bg(pal.subtle_bg)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(pal.fg)
                                            .child(f.name.clone()),
                                    )
                                    .child(
                                        div().text_size(px(11.0)).text_color(pal.fg_muted).child(
                                            format!(
                                                "{} · {}",
                                                f.format.to_ascii_uppercase(),
                                                format_byte_size(f.size_bytes)
                                            ),
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        BohrButton::new(
                                            format!("cloud-up-{i}"),
                                            l(locale, "上传", "Upload"),
                                        )
                                            .size(BohrButtonSize::Sm)
                                            .variant(BohrButtonVariant::Primary)
                                            .on_click(move |_, _, _| {
                                                b_up.emit(&StreamingAction::UploadCloudHandle(
                                                    h_up.clone(),
                                                ));
                                            }),
                                    )
                                    .child(
                                        BohrButton::new(
                                            format!("cloud-rm-{i}"),
                                            l(locale, "移除", "Remove"),
                                        )
                                            .size(BohrButtonSize::Sm)
                                            .variant(BohrButtonVariant::Ghost)
                                            .on_click(move |_, _, _| {
                                                b_rm.emit(&StreamingAction::RemoveCloudHandle(
                                                    h_rm.clone(),
                                                ));
                                            }),
                                    ),
                            )
                    })),
            )
        })
        .when(!model.cloud_transfers.is_empty(), |this| {
            this.child(
                hub_card(pal)
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.fg)
                            .child(l(locale, "传输任务", "Transfers")),
                    )
                    .children(model.cloud_transfers.iter().enumerate().map(|(i, task)| {
                        let pct = f64::from(task.percent.unwrap_or(0.0).clamp(0.0, 100.0));
                        let active =
                            !matches!(task.stage.as_str(), "completed" | "failed" | "cancelled");
                        let tid = task.transfer_id.clone();
                        let b_cancel = actions.clone();
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .p(px(10.0))
                            .rounded(pal.radius_md)
                            .bg(pal.subtle_bg)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(pal.fg)
                                            .child(format!(
                                                "[{}] {}",
                                                task.kind.to_ascii_uppercase(),
                                                task.file_name
                                            )),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(hub_badge(
                                                task.message.clone(),
                                                if task.error.is_some() || task.stage == "failed" {
                                                    HubBadgeTone::Danger
                                                } else if task.stage == "completed" {
                                                    HubBadgeTone::Success
                                                } else {
                                                    HubBadgeTone::Info
                                                },
                                                pal,
                                            ))
                                            .when(active, |this| {
                                                this.child(
                                                    BohrButton::new(
                                                        format!("cloud-cx-{i}"),
                                                        l(locale, "取消", "Cancel"),
                                                    )
                                                    .size(BohrButtonSize::Sm)
                                                    .variant(BohrButtonVariant::Danger)
                                                    .on_click(move |_, _, _| {
                                                        b_cancel.emit(
                                                            &StreamingAction::CancelCloudTransfer(
                                                                tid.clone(),
                                                            ),
                                                        );
                                                    }),
                                                )
                                            }),
                                    ),
                            )
                            .child(
                                ProgressScrubBar::new(format!("cloud-prog-{i}"), pct)
                                    .disabled(true),
                            )
                            .when_some(task.error.clone(), |this, err| {
                                this.child(
                                    div().text_size(px(11.0)).text_color(pal.danger).child(err),
                                )
                            })
                    })),
            )
        })
        .child(if model.cloud_songs.is_empty() {
            hub_empty_state(
                ThemeIconSlot::NavigationCloud,
                l(locale, "云盘暂时为空", "Music Cloud is Empty"),
                l(
                    locale,
                    "点击右上角“选择本地音频上传”即可将曲目备份至网易云音乐云盘",
                    "Click \"Upload Local Audio\" in the top right to back up tracks to your Music Cloud",
                ),
                None,
                pal,
            )
        } else {
            hub_card(pal)
                .child(div().flex().flex_col().gap(px(4.0)).children(
                    model.cloud_songs.iter().enumerate().map(|(i, s)| {
                        render_streaming_track_row(
                            i,
                            s,
                            "cloud",
                            model.current_playing_track_id.as_deref(),
                            &model.selected_track_ids,
                            true,
                            actions,
                            locale,
                            pal,
                        )
                    }),
                ))
                .into_any_element()
        })
        .into_any_element()
}

pub(super) fn render_streaming_detail(
    detail: &StreamingDetailState,
    model: &StreamingPageModel,
    actions: &StreamingActions,
    locale: UiLocale,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> AnyElement {
    let bus_back = actions.clone();
    let bus_play = actions.clone();
    let bus_filter = actions.clone();
    let bus_clear = actions.clone();
    let bus_batch_fav = actions.clone();
    let filter_focus = make_focus_handle("streaming-detail-filter", window, cx);
    let rows = filtered_sorted_detail_tracks(detail);

    hub_card(pal)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(16.0))
                .child(
                    BohrButton::new("detail-back", l(locale, "返回", "Back"))
                        .size(BohrButtonSize::Sm)
                        .icon(ThemeIconSlot::NavigationBack)
                        .on_click(move |_, _, _| bus_back.emit(&StreamingAction::CloseDetail)),
                )
                .child(CoverImg::new(detail.cover_url.clone(), px(96.0), px(14.0)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .gap(px(4.0))
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(20.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(detail.title.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(pal.fg_muted)
                                .child(detail.subtitle.clone()),
                        )
                        .when_some(detail.description.clone(), |this, desc| {
                            this.child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(pal.fg_muted)
                                    .text_ellipsis()
                                    .child(desc),
                            )
                        }),
                )
                .child(
                    BohrButton::new("detail-play-all", l(locale, "播放全部", "Play All"))
                        .variant(BohrButtonVariant::Primary)
                        .icon(ThemeIconSlot::PlaybackPlay)
                        .disabled(detail.tracks.is_empty())
                        .on_click(move |_, _, _| {
                            bus_play.emit(&StreamingAction::PlayAll("detail".into()));
                        }),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    SearchField::new("detail-filter-input", detail.filter_query.clone())
                        .placeholder(l(
                            locale,
                            "在当前列表中筛选曲目...",
                            "Filter tracks in this list...",
                        ))
                        .track_focus(filter_focus)
                        .on_change(move |q, win, _| {
                            bus_filter.emit(&StreamingAction::UpdateDetailFilter(q));
                            win.refresh();
                        })
                        .on_clear(move |win, _| {
                            bus_clear.emit(&StreamingAction::UpdateDetailFilter(String::new()));
                            win.refresh();
                        })
                        .w(px(260.0)),
                )
                .when(!model.selected_track_ids.is_empty(), |this| {
                    this.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(hub_badge(
                                if locale.is_en() {
                                    format!("{} selected", model.selected_track_ids.len())
                                } else {
                                    format!("已选 {} 首", model.selected_track_ids.len())
                                },
                                HubBadgeTone::Accent,
                                pal,
                            ))
                            .child(
                                BohrButton::new(
                                    "batch-fav",
                                    l(locale, "批量收藏", "Favorite Selected"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Soft)
                                    .on_click(move |_, _, _| {
                                        bus_batch_fav.emit(&StreamingAction::BatchFavoriteSelected);
                                    }),
                            ),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .children(rows.into_iter().enumerate().map(|(i, t)| {
                    render_streaming_track_row(
                        i,
                        t,
                        "detail",
                        model.current_playing_track_id.as_deref(),
                        &model.selected_track_ids,
                        false,
                        actions,
                        locale,
                        pal,
                    )
                })),
        )
        .into_any_element()
}
