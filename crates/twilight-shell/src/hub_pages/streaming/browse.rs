use super::*;

pub(super) fn render_streaming_discover(
    model: &StreamingPageModel,
    actions: &StreamingActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let bus_hq = actions.clone();
    let bus_more = actions.clone();
    let is_hot = model.discovery_order != "new";
    let b_hot = actions.clone();
    let b_new = actions.clone();

    let header_bar = div()
        .flex()
        .flex_row()
        .items_end()
        .justify_between()
        .gap(px(16.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(div().size(px(6.0)).rounded_full().bg(rgb(0x3b82f6)))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg_muted)
                                .child(l(
                                    locale,
                                    "发现歌单 · PLAYLIST DISCOVERY",
                                    "PLAYLIST DISCOVERY",
                                )),
                        ),
                )
                .child(
                    div()
                        .text_size(px(30.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(pal.fg)
                        .child(l(locale, "全部歌单", "All Playlists")),
                )
                .child(div().text_size(px(12.5)).text_color(pal.fg_muted).child(
                    if model.discovery_playlists.is_empty() {
                        l(locale, "正在为你整理歌单...", "Curating playlists for you...").to_string()
                    } else if locale.is_en() {
                        format!("Curated {} online playlists", model.discovery_playlists.len())
                    } else {
                        format!("精选 {} 张在线歌单", model.discovery_playlists.len())
                    },
                )),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .p(px(3.0))
                        .rounded_full()
                        .bg(pal.card_bg)
                        .border_1()
                        .border_color(pal.card_border)
                        .flex()
                        .flex_row()
                        .items_center()
                        .child(
                            div()
                                .id("disc-ord-hot")
                                .px(px(14.0))
                                .py(px(5.0))
                                .rounded_full()
                                .bg(if is_hot {
                                    rgb(0xf8fafc).into()
                                } else {
                                    Hsla::transparent_black()
                                })
                                .text_size(px(12.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(if is_hot {
                                    rgb(0x0f172a).into()
                                } else {
                                    pal.fg_muted
                                })
                                .cursor_pointer()
                                .on_click(move |_, _, _| {
                                    b_hot.emit(&StreamingAction::SetDiscoveryOrder("hot".into()));
                                })
                                .child(l(locale, "最热", "Hot")),
                        )
                        .child(
                            div()
                                .id("disc-ord-new")
                                .px(px(14.0))
                                .py(px(5.0))
                                .rounded_full()
                                .bg(if !is_hot {
                                    rgb(0xf8fafc).into()
                                } else {
                                    Hsla::transparent_black()
                                })
                                .text_size(px(12.0))
                                .font_weight(if !is_hot {
                                    FontWeight::BOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(if !is_hot {
                                    rgb(0x0f172a).into()
                                } else {
                                    pal.fg_muted
                                })
                                .cursor_pointer()
                                .on_click(move |_, _, _| {
                                    b_new.emit(&StreamingAction::SetDiscoveryOrder("new".into()));
                                })
                                .child(l(locale, "最新", "Latest")),
                        ),
                )
                .child(
                    div()
                        .id("disc-hq")
                        .px(px(14.0))
                        .py(px(6.0))
                        .rounded_full()
                        .bg(if model.discovery_high_quality {
                            pal.primary_soft
                        } else {
                            pal.card_bg
                        })
                        .border_1()
                        .border_color(pal.card_border)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(12.0))
                        .text_color(pal.fg)
                        .cursor_pointer()
                        .on_click(move |_, _, _| {
                            bus_hq.emit(&StreamingAction::ToggleDiscoveryHighQuality);
                        })
                        .child(ui_svg_icon(ui_svgs::CROWN, px(13.0), pal.fg_muted))
                        .child(l(locale, "精品", "High Quality")),
                ),
        );

    let cat_row = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            div().flex().flex_row().items_center().gap(px(8.0)).child(
                div()
                    .px(px(16.0))
                    .py(px(6.0))
                    .rounded_full()
                    .bg(rgb(0xf8fafc))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(0x0f172a))
                    .child(l(locale, "全部", "All")),
            ),
        )
        .child(
            div()
                .px(px(14.0))
                .py(px(6.0))
                .rounded_full()
                .bg(pal.card_bg)
                .border_1()
                .border_color(pal.card_border)
                .text_size(px(12.0))
                .text_color(pal.fg)
                .child(l(locale, "全部分类  ⌄", "All Categories  ⌄")),
        );

    let grid_body: AnyElement = if model.discovery_playlists.is_empty() {
        let skel_tile = || {
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .w_full()
                        .h(px(184.0))
                        .rounded(px(14.0))
                        .bg(rgba(0xffffff0d)),
                )
                .child(
                    div()
                        .w(gpui::relative(0.72))
                        .h(px(10.0))
                        .rounded_full()
                        .bg(rgba(0xffffff0b)),
                )
                .child(
                    div()
                        .w(gpui::relative(0.45))
                        .h(px(9.0))
                        .rounded_full()
                        .bg(rgba(0xffffff08)),
                )
        };
        div()
            .flex()
            .flex_row()
            .items_stretch()
            .gap(px(16.0))
            .w_full()
            .child(
                div()
                    .w(px(390.0))
                    .h(px(460.0))
                    .flex_shrink_0()
                    .rounded(px(18.0))
                    .bg(rgba(0xffffff0d)),
            )
            .child(
                div()
                    .flex_1()
                    .grid()
                    .grid_cols(4)
                    .gap(px(16.0))
                    .child(skel_tile())
                    .child(skel_tile())
                    .child(skel_tile())
                    .child(skel_tile())
                    .child(skel_tile())
                    .child(skel_tile())
                    .child(skel_tile())
                    .child(skel_tile()),
            )
            .into_any_element()
    } else {
        hub_card(pal)
            .child(render_playlist_card_grid(
                &model.discovery_playlists,
                "disc-pl",
                actions,
                locale,
                pal,
            ))
            .when(model.discovery_has_more, |this| {
                this.child(
                    BohrButton::new(
                        "disc-more",
                        l(locale, "加载更多歌单", "Load More Playlists"),
                    )
                        .variant(BohrButtonVariant::Secondary)
                        .on_click(move |_, _, _| {
                            bus_more.emit(&StreamingAction::LoadMoreDiscovery)
                        }),
                )
            })
            .into_any_element()
    };

    div()
        .flex()
        .flex_col()
        .gap(px(18.0))
        .child(header_bar)
        .child(cat_row)
        .child(grid_body)
        .into_any_element()
}

pub(super) fn render_streaming_search(
    model: &StreamingPageModel,
    actions: &StreamingActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let kind_strip = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .children(
            StreamingSearchKind::all()
                .into_iter()
                .enumerate()
                .map(|(i, kind)| {
                    let active = model.search_kind == kind;
                    let bus = actions.clone();
                    let lbl = match kind {
                        StreamingSearchKind::Songs => l(locale, "单曲", "Songs"),
                        _ => kind.label_for(locale),
                    };
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "search-kind-{i}"
                        ))))
                        .px(px(16.0))
                        .py(px(7.0))
                        .rounded_full()
                        .bg(if active {
                            rgb(0xf8fafc).into()
                        } else {
                            pal.card_bg
                        })
                        .border_1()
                        .border_color(if active {
                            rgb(0xf8fafc).into()
                        } else {
                            pal.card_border
                        })
                        .text_size(px(12.5))
                        .font_weight(if active {
                            FontWeight::BOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active {
                            rgb(0x0f172a).into()
                        } else {
                            pal.fg_muted
                        })
                        .cursor_pointer()
                        .on_click(move |_, _, _| bus.emit(&StreamingAction::SetSearchKind(kind)))
                        .child(lbl)
                }),
        );

    let source_pills = div()
        .px(px(14.0))
        .py(px(7.0))
        .rounded_full()
        .bg(pal.card_bg)
        .border_1()
        .border_color(pal.card_border)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(pal.fg)
        .child(ui_svg_icon(ui_svgs::BOLT, px(13.0), pal.fg_muted))
        .child(l(locale, "全部音源  ⌄", "All Sources  ⌄"));

    let results_view: AnyElement = if model.search_query.trim().is_empty() {
        div()
            .w_full()
            .py(px(74.0))
            .rounded(px(18.0))
            .bg(pal.card_bg)
            .border_1()
            .border_color(pal.card_border)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .child(
                ThemeIcon::new(ThemeIconSlot::LibrarySearch)
                    .size(px(44.0))
                    .color(pal.fg_muted),
            )
            .child(
                div()
                    .text_size(px(17.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(pal.fg)
                    .child(l(
                        locale,
                        "搜索歌曲、专辑、歌单和歌手",
                        "Search songs, albums, playlists, and artists",
                    )),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(pal.fg_muted)
                    .child(l(
                        locale,
                        "输入关键词，可搜索全部来源、本地或指定平台。",
                        "Enter keywords to search across all sources, local library, or a specific provider.",
                    )),
            )
            .into_any_element()
    } else {
        match model.search_kind {
            StreamingSearchKind::Songs => {
                if model.search_tracks.is_empty() {
                    hub_empty_state(
                        ThemeIconSlot::LibrarySearch,
                        l(locale, "未找到匹配歌曲", "No matching tracks found"),
                        l(
                            locale,
                            "换一个关键词或切换音源平台重试",
                            "Try a different keyword or switch audio source",
                        ),
                        None,
                        pal,
                    )
                } else {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .children(model.search_tracks.iter().enumerate().map(|(i, t)| {
                            render_streaming_track_row(
                                i,
                                t,
                                "search",
                                model.current_playing_track_id.as_deref(),
                                &model.selected_track_ids,
                                false,
                                actions,
                                locale,
                                pal,
                            )
                        }))
                        .into_any_element()
                }
            }
            StreamingSearchKind::Albums => div()
                .grid()
                .grid_cols(4)
                .gap(px(14.0))
                .children(model.search_albums.iter().enumerate().map(|(i, alb)| {
                    let aid = alb.id.clone();
                    let bus = actions.clone();
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "salb-{i}-{}",
                            alb.id
                        ))))
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .p(px(12.0))
                        .rounded(pal.radius_md)
                        .bg(pal.subtle_bg)
                        .border_1()
                        .border_color(pal.card_border)
                        .cursor_pointer()
                        .hover(move |s| s.bg(pal.hover_bg))
                        .on_click(move |_, _, _| bus.emit(&StreamingAction::OpenAlbum(aid.clone())))
                        .child(CoverImg::new(alb.cover_url.clone(), px(110.0), px(10.0)))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.fg)
                                .text_ellipsis()
                                .child(alb.title.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(pal.fg_muted)
                                .child(if locale.is_en() {
                                    format!("{} · {} tracks", alb.artist, alb.track_count)
                                } else {
                                    format!("{} · {} 首", alb.artist, alb.track_count)
                                }),
                        )
                }))
                .into_any_element(),
            StreamingSearchKind::Playlists => {
                render_playlist_card_grid(&model.search_playlists, "search-pl", actions, locale, pal)
            }
            StreamingSearchKind::Artists => {
                div()
                    .grid()
                    .grid_cols(4)
                    .gap(px(14.0))
                    .children(model.search_artists.iter().enumerate().map(|(i, art)| {
                        let aid = art.id.clone();
                        let bus = actions.clone();
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "sart-{i}-{}",
                                art.id
                            ))))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(8.0))
                            .p(px(14.0))
                            .rounded(pal.radius_md)
                            .bg(pal.subtle_bg)
                            .border_1()
                            .border_color(pal.card_border)
                            .cursor_pointer()
                            .hover(move |s| s.bg(pal.hover_bg))
                            .on_click(move |_, _, _| {
                                bus.emit(&StreamingAction::OpenArtist(aid.clone()))
                            })
                            .child(CoverImg::new(art.avatar_url.clone(), px(88.0), px(999.0)))
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.fg)
                                    .child(art.name.clone()),
                            )
                            .child(div().text_size(px(11.0)).text_color(pal.fg_muted).child(
                                if locale.is_en() {
                                    format!(
                                        "{} tracks · {} albums",
                                        art.track_count, art.album_count
                                    )
                                } else {
                                    format!(
                                        "{} 首单曲 · {} 张专辑",
                                        art.track_count, art.album_count
                                    )
                                },
                            ))
                    }))
                    .into_any_element()
            }
        }
    };

    let bus_more = actions.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(kind_strip)
                .child(source_pills),
        )
        .when_some(model.search_error.clone(), |this, err| {
            this.child(hub_banner(err, true, pal))
        })
        .child(results_view)
        .when(model.search_has_more, |this| {
            this.child(
                BohrButton::new("search-more", l(locale, "加载更多结果", "Load More Results"))
                    .variant(BohrButtonVariant::Secondary)
                    .on_click(move |_, _, _| bus_more.emit(&StreamingAction::LoadMoreSearch)),
            )
        })
        .into_any_element()
}
