//! Native counterpart of StreamingContentHeader, StreamingSearchControls and StreamingSearch.
use super::*;
#[path="search_echo.rs"] mod echo;
#[path="search_control_ink.rs"] mod ink;
#[path="search_card_motion.rs"] mod card_motion;
#[path="search_row_motion.rs"] mod row_motion;
#[path="search_result_styles.rs"] mod result_styles;
#[path="search_selection_toolbar.rs"] mod selection_toolbar;
#[path="search_document_controls.rs"] mod doc_controls;
use gpui::{Anchor, BoxShadow, Div, Image, ImageFormat, Stateful, anchored, deferred};
use std::sync::LazyLock;
use twilight_ui::{VirtualGrid, VirtualTable, icons::prime_icon};

#[derive(Clone, Copy)]
struct Paper {
    nova: bool,
    page: Hsla,
    raised: Hsla,
    ink: Hsla,
    soft: Hsla,
    line: Hsla,
    selected: Hsla,
    selected_text: Hsla,
    dark: bool,
    border: Pixels,
}

impl Paper {
    fn new(window: &Window, cx: &App) -> Self {
        let dark = ActiveThemeState::try_global(cx).is_some_and(|t| t.palette.is_dark);
        let nova = crate::echo::nova(window, cx);
        let page=ActiveThemeState::for_window(window,cx).map(|t|Hsla{a:1.,..t.tokens.color("surface.app")}).unwrap_or_else(||rgb(0xffffff).into());
        if nova {
            let ink=ActiveThemeState::for_window(window,cx).unwrap().palette.fg;
            return Self {nova,page,dark,ink,raised:crate::echo::mix(page,if dark {ink}else{gpui::white()},if dark {0.075}else{0.9}),
                soft:crate::echo::mix(ink,page,twilight_ui::nova::mute(0.38)),line:ink.opacity(twilight_ui::nova::hair(0.12)),
                selected:twilight_ui::nova::fixed_accent(dark).unwrap_or_else(||crate::echo::hex(if dark {0x95b5ff}else{0x315ac6})),
                selected_text:page,border:px(1.)};
        }
        Self {
            nova,page,
            raised: rgb(if dark { 0x1c1917 } else { 0xffffff }).into(),
            ink: if dark {
                rgba(0xf8fafcf2)
            } else {
                rgb(0x1c1917)
            }
            .into(),
            soft: rgb(if dark { 0xa8a29e } else { 0x57534e }).into(),
            line: if dark {
                rgba(0xf5f5f41a)
            } else {
                rgba(0x1c19171a)
            }
            .into(),
            selected: rgb(if dark { 0xfafaf9 } else { 0x1c1917 }).into(),
            selected_text: rgb(if dark { 0x0c0a09 } else { 0xfafaf9 }).into(),
            dark,
            border: px(window.scale_factor().floor() / window.scale_factor()),
        }
    }
}

fn shadow(color: Hsla, y: f32, blur: f32) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color,
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(0.),
        inset: false,
    }]
}

fn audited(id: String) -> Stateful<Div> {
    let key = id.clone();
    div()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(key.clone(), bounds, cx)
        })
        .id(id)
}

fn control(
    id: String,
    enabled: bool,
    action: StreamingAction,
    bus: &StreamingActions,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let focus=make_focus_handle(&id,window,cx);
    control_on(id,enabled,action,bus,focus,false)
}
fn control_on(id:String,enabled:bool,action:StreamingAction,bus:&StreamingActions,focus:gpui::FocusHandle,select_on_press:bool)->Stateful<Div> {
    // Keep the keyed focus alive while an async command temporarily disables this control.
    let focus = focus.tab_index(0).tab_stop(enabled);
    let button = audited(id.clone()).flex().items_center().justify_center().track_focus(&focus);
    if !enabled {
        return button.tab_stop(false).opacity(0.4).on_key_down(|e, w, cx| {
            if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                w.prevent_default();
                cx.stop_propagation();
            }
        });
    }
    let click = bus.clone();
    let press=bus.clone();let pointer_action=action.clone();let keyboard=bus.clone();let key_action=action.clone();
    button
        .when(select_on_press,|b|b.on_mouse_down(MouseButton::Left,move |_,w,cx|{w.prevent_default();cx.stop_propagation();press.emit(&pointer_action);}))
        .tab_stop(true)
        .cursor_pointer()
        .focus_visible(|s| s.border_2().border_color(rgb(0x818cf8)))
        .on_key_down(move |e, w, cx| {
            if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                if select_on_press {keyboard.emit(&key_action);w.prevent_default();}
                // The default KeyUp click owns activation; keep this key out of row shortcuts.
                cx.stop_propagation();
            }
        })
        .on_click(move |event, _, cx| {
            if !select_on_press || matches!(event,gpui::ClickEvent::Touch(_)){click.emit(&action);}
            cx.stop_propagation();
        })
}

pub(super) fn render(
    model: &StreamingPageModel,
    actions: &StreamingActions,
    width: f32,
    player_rect:Option<crate::metrics::ShellRect>,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> AnyElement {
    let locale = twilight_ui::ActiveLocaleState::current(cx);
    let viewport = window.viewport_size().width.as_f32();
    let narrow = width <= 900.;
    let paper = Paper::new(window, cx);
    let gutter = if paper.nova { twilight_ui::nova::margin((width*0.042).clamp(20.,64.)).max((width-twilight_ui::nova::column(1320.))/2.) } else if narrow {
        (viewport * 0.03).clamp(16., 32.)
    } else {
        (viewport * 0.06).clamp(36., 84.)
    };
    let content_width = (width - 2. * gutter).max(1.);
    let status = &model.search_status;
    let query = model.search_query.trim();
    let editing_detail = status.detail.is_some();
    let song_document=!editing_detail && !query.is_empty() && model.search_kind==StreamingSearchKind::Songs;
    let document_scroll=song_document.then(||window.use_keyed_state("search-song-document-scroll",cx,|_,_|gpui::ScrollHandle::new()).read(cx).clone());
    let search = make_focus_handle("streaming-search-bar", window, cx);
    let change = actions.clone();
    let submit = actions.clone();
    let clear = actions.clone();
    let input = BohrInput::new("streaming-unified-search", model.search_query.clone())
        .placeholder(twilight_ui::l(
            locale,
            "搜索歌曲、歌单、歌手",
            "Search tracks, playlists, artists",
        ))
        .track_focus(search.clone())
        .clearable(true)
        .font_size(13.)
        .font_weight(FontWeight::MEDIUM)
        .on_change(move |q, win, _| {
            change.emit(&StreamingAction::UpdateSearchQuery(q));
            win.refresh();
        })
        .on_submit(move |q, _, _| submit.emit(&StreamingAction::SubmitSearch(q.to_owned())))
        .on_clear(move |win, _| {
            clear.emit(&StreamingAction::UpdateSearchQuery(String::new()));
            win.refresh();
        })
        .h(px(38.))
        .w(px(if narrow {
            // Flex-grow on the original search box fills the entire header row.
            content_width
        } else {
            (viewport * 0.28).clamp(220., 360.)
        }))
        .px(px(14.))
        .rounded_full()
        .bg(paper.raised)
        .border(paper.border);
    let title_size = if query.is_empty() {
        (viewport * 0.022).clamp(20., 26.)
    } else {
        (viewport * 0.02).clamp(18., 22.)
    };
    let auditing=cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some();
    let (header, nova_tabs, horizon) = if paper.nova {
        let picker = (!editing_detail).then(|| {
            let controls = ink::controls(window, cx);
            source_picker(model, actions, window, cx, pal, paper, &controls)
        });
        echo::header(input, search, model, actions, paper, content_width, picker, player_rect.map(|r| r.y), window, cx)
    } else {(div()
        .when(auditing,|d|d.on_children_prepainted(|children,_,cx|{
            if let Some(bounds)=children.last() {twilight_ui::audit::record("native-search-input".into(),vec![*bounds],cx);}
        }))
        .flex()
        .flex_shrink_0()
        .pt(px(10.))
        .pb(px(14.))
        .when(narrow, |s| s.flex_col().items_start().gap(px(12.)))
        .when(!narrow, |s| {
            s.min_h(px(72.))
                .items_center()
                .justify_between()
                .gap(px(18.))
        })
        .border_b(paper.border)
        .border_color(paper.line)
        .when(!editing_detail, |s| {
            s.child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .when(!query.is_empty(), |s| {
                        s.child(
                            div()
                                .flex()
                                .h(px(16.))
                                .items_center()
                                .gap(px(8.))
                                .text_size(px(11.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(if paper.dark {
                                    rgb(0xfdba74)
                                } else {
                                    rgb(0x9a3412)
                                })
                                .child(div().w(px(14.)).h(px(2.)).rounded_full().bg(
                                    if paper.dark {
                                        rgb(0xfb923c)
                                    } else {
                                        rgb(0xc2410c)
                                    },
                                ))
                                .child(twilight_ui::l(locale, "搜索", "Search")),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(title_size))
                            .line_height(px(title_size * 1.15))
                            .text_ellipsis()
                            .font_weight(FontWeight::BOLD)
                            .text_color(paper.ink)
                            .child(if query.is_empty() {
                                twilight_ui::l(locale, "搜索", "Search").into()
                            } else if locale.is_en() {
                                format!("Search: {query}")
                            } else {
                                format!("搜索: {query}")
                            }),
                    ),
            )
        })
        .when(editing_detail, |s| s.justify_end())
        .child(input.prefix_prime_icon("search", 13.)), None, None)};
    let mut page = div()
        .size_full()
        .min_h_0()
        .flex()
        .flex_col()
        .px(px(gutter))
        .pt(px(16.))
        .when(paper.nova,|d|d.font_family(twilight_ui::nova::hei()).text_color(paper.ink).pt(px(twilight_ui::nova::space(30.))))
        .when(song_document,|d|d.h_auto().flex_shrink_0().pb(px(154.)))
        .when(document_scroll.as_ref().is_some_and(|s|s.max_offset().y>px(0.)),|d|d.pr(px(gutter+10.)))
        .child(header)
        .children(nova_tabs);
    if !editing_detail && !paper.nova {
        let controls=ink::controls(window,cx);
        let types=controls.descendant(ink::node("div",&["search-type-group"]));
        let pills = div().flex().flex_wrap().gap(px(8.)).children(
            StreamingSearchKind::all().into_iter().map(|kind| {
                let active = model.search_kind == kind;
                let enabled =
                    status.available_kinds.is_empty() || status.available_kinds.contains(&kind);
                let id=format!("native-search-kind-{kind:?}");
                let button=control(
                    id.clone(),
                    enabled,
                    StreamingAction::SetSearchKind(kind),
                    actions,
                    window,
                    cx,
                )
                .h(px(30.))
                .px(px(14.))
                .rounded_full()
                .border(paper.border)
                .border_color(if active { paper.selected } else { paper.line })
                .bg(if active { paper.selected } else { paper.raised })
                .text_color(if active {
                    paper.selected_text
                } else {
                    paper.soft
                })
                .text_size(px(12.))
                .font_weight(FontWeight::BOLD);
                let mut classes=vec!["search-tab-pill"];if active {classes.push("active");}if !enabled {classes.push("disabled");}
                ink::paint(button,&types,ink::node("div",&classes),&id,enabled,window,cx).0
                .child(if kind == StreamingSearchKind::Songs {
                    twilight_ui::l(locale, "单曲", "Songs")
                } else {
                    kind.label_for(locale)
                })
            }),
        );
        page = page.child(
            div()
                .flex()
                .flex_wrap()
                .flex_shrink_0()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .mt(px(-8.))
                .pt(px(10.))
                .pb(px(12.))
                .when(narrow && viewport > 900., |d| d.px(px((viewport * 0.06).clamp(36., 84.))))
                .when(narrow && viewport <= 900., |d| d.mx(px(22. - gutter)))
                .child(pills)
                .child(source_picker(model, actions, window, cx, pal, paper,&controls)),
        );
    }
    let mut body = div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .when(song_document,|d|d.flex_none().w_full())
        .pt(px(if query.is_empty() || editing_detail {
            14.
        } else {
            0.
        }))
        .gap(px(if paper.nova { twilight_ui::nova::space(10.) } else { 10. }));
    for warning in &status.warnings {
        body = body.child(hub_banner(warning.clone(), false, pal));
    }
    if let Some(error) = &status.action_error {
        body = body.child(hub_banner(error.clone(), true, pal));
    }
    if let Some(notice) = &status.notice {
        body = body.child(
            div()
                .text_size(px(12.))
                .text_color(pal.fg_muted)
                .child(notice.clone()),
        );
    }
    if let Some(detail) = &status.detail {
        body = if paper.nova {
            body.child(echo::stage(locale, detail, model, actions, viewport, paper, window, cx))
        } else {
            body.child(detail_header(locale, detail, model, viewport, paper))
        };
    }
    let songs = editing_detail || model.search_kind == StreamingSearchKind::Songs;
    let count = if songs {
        model.search_tracks.len()
    } else {
        status.collections.len()
    };
    let pending = model.search_loading || status.busy;
    body = if let Some(error) = model.search_error.as_ref().filter(|_| paper.nova) {
        let tint = echo::page_tone(model, paper).accent;
        let retry = echo::button(
            "search-retry",
            twilight_ui::l(locale, "重试", "Retry"),
            true,
            true,
            StreamingAction::RetrySearch,
            Some(echo::Mark::Retry),
            tint,
            paper,
            actions,
            window,
            cx,
        );
        body.child(echo::blank(
            twilight_ui::l(locale, "搜索失败", "Search failed"),
            error,
            true,
            Some(retry),
            model,
            paper,
            window,
            cx,
        ))
    } else if let Some(error) = &model.search_error {
        body.child(
            placeholder(
                "exclamation-triangle",
                twilight_ui::l(locale, "搜索失败", "Search failed"),
                error,
                false,
                pal,
                paper,
            )
            .child(
                control(
                    "search-retry".into(),
                    true,
                    StreamingAction::RetrySearch,
                    actions,
                    window,
                    cx,
                )
                .px(px(16.))
                .h(px(34.))
                .rounded(px(8.))
                .border_1()
                .border_color(pal.card_border)
                .child(twilight_ui::l(locale, "重试", "Retry")),
            ),
        )
    } else if query.is_empty() && paper.nova {
        body.children(horizon)
    } else if query.is_empty() {
        body.child(placeholder(
            "search",
            twilight_ui::l(
                locale,
                "搜索歌曲、专辑、歌单和歌手",
                "Search songs, albums, playlists & artists",
            ),
            twilight_ui::l(
                locale,
                "输入关键词，可搜索全部来源、本地或指定平台。",
                "Enter keywords to search across all sources, local library, or a specific provider.",
            ),
            true,
            pal,
            paper,
        ))
    } else {
        if pending && paper.nova {
            body = body.child(echo::pending(locale, status.busy, model, actions, paper, window, cx));
        } else if pending {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .text_size(px(13.))
                    .child(if status.busy {
                        twilight_ui::l(locale, "正在处理…", "Processing…")
                    } else {
                        twilight_ui::l(locale, "正在搜索…", "Searching…")
                    })
                    .child(
                        BohrButton::new("search-cancel", twilight_ui::l(locale, "取消", "Cancel"))
                            .size(BohrButtonSize::Sm)
                            .on_click({
                                let bus = actions.clone();
                                move |_, _, _| bus.emit(&StreamingAction::CancelSearch)
                            }),
                    ),
            );
        }
        if count == 0 && !pending && paper.nova {
            body.child(echo::blank(
                twilight_ui::l(locale, "无搜索结果", "No results"),
                twilight_ui::l(locale, "换个关键词，或换一个音源试试", "Try another keyword or source"),
                false,
                None,
                model,
                paper,
                window,
                cx,
            ))
        } else if count == 0 && !pending {
            body.child(placeholder(
                "search",
                twilight_ui::l(locale, "无搜索结果", "No results"),
                twilight_ui::l(locale, "换个关键词试试吧", "Try another keyword"),
                false,
                pal,
                paper,
            ))
        } else if count == 0 {
            body
        } else {
            if songs {
                if !song_document && !model.selected_track_ids.is_empty() {
                    body = body.child(selection_toolbar::render(locale, model, actions, paper,window,cx));
                }
                body = body.child(song_table(model, actions, window, cx, pal, paper,document_scroll.clone()));
            } else {
                body = body.child(collection_grid(
                    model,
                    actions,
                    content_width,
                    viewport,
                    pal,
                    paper,
                ));
            }
            if (status.offset > 0 || model.search_has_more) && paper.nova {
                body = body.child(echo::pager(locale, model, actions, paper, window, cx));
            } else if status.offset > 0 || model.search_has_more {
                body = body.child(pager(locale, model, actions, pal));
            }
            body
        }
    };
    if songs && count > 0 && !pending && status.context_menu_row.is_none() {
        let bus=actions.clone();
        body=body.on_key_down(move |event,w,cx| {
            let key=&event.keystroke;
            if !w.default_prevented() && key.key=="a" && (key.modifiers.control || key.modifiers.platform) {
                w.prevent_default();cx.stop_propagation();
                if !event.is_held {bus.emit(&StreamingAction::SelectSearchPage);}
            }
        });
    }
    let result_alpha = if paper.nova {1.} else {card_motion::result_opacity(!query.is_empty() && count > 0 && model.search_error.is_none(), window, cx)};
    let mut out = page.when(auditing && !editing_detail,|d|d.on_children_prepainted(|children,_,cx|{
        if let [header,tabs,body,..]=children.as_slice() {
            for (name,bounds) in [("native-search-header",header),("native-search-tabs",tabs),("native-search-body",body)] {
                twilight_ui::audit::record(name.into(),vec![*bounds],cx);
            }
        }
    })).child(twilight_ui::css_motion::translated_target(body, point(px(0.),px(0.)), result_alpha));
    if let Some(scroll)=document_scroll {
        if auditing {cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("search-document-scroll".into(),serde_json::json!({"offset":scroll.offset().y.as_f32(),"max":scroll.max_offset().y.as_f32(),"viewport":scroll.bounds().size.height.as_f32()}).to_string());}
        // A bounded song page scrolls its header, selection, table and pager together.
        out=div().relative().size_full().min_h_0().child(div().id("search-song-document").size_full().overflow_y_scroll().track_scroll(&scroll).child(out))
            .child(twilight_ui::OverlayScrollbar::from_scroll_handle("search-song-scrollbar",&scroll).near(true));
        out=doc_controls::wrap(out,scroll,player_rect,model,paper.dark,window,cx);
    }
    if let (Some(row_idx), Some([px_x, px_y])) =
        (status.context_menu_row, status.context_menu_pos)
    {
        let ids = if status.context_menu_track_ids.is_empty() {
            model
                .search_tracks
                .get(row_idx)
                .map(|t| vec![t.id.clone()])
                .unwrap_or_default()
        } else {
            status.context_menu_track_ids.clone()
        };
        // Single-track actions always address the occurrence that opened the menu;
        // only explicit batch commands act on the entire selection.
        if let Some(primary_id) = model.search_tracks.get(row_idx).map(|row|row.id.clone()) {
            let count = ids.len();
            let is_liked = model
                .search_tracks
                .get(row_idx)
                .is_some_and(|t| t.liked);
            let entries = build_search_context_menu_entries_for(locale, status, count, is_liked);
            let bus_sel = actions.clone();
            let bus_dismiss = actions.clone();
            let ids_sel = ids.clone();
            out = out.child(
                ContextMenuOverlay::new(format!("search-row-menu-{row_idx}"), entries)
                    .position(point(px(px_x), px(px_y)))
                    .min_width(px(184.))
                    .on_select(move |cmd, _, _| {
                        match cmd.as_ref() {
                            "play" => bus_sel.emit(&StreamingAction::PlayTrack {
                                row: row_idx,
                                track_id: primary_id.clone(),
                                context_key: "search".into(),
                            }),
                            "next" => {
                                bus_sel.emit(&StreamingAction::PlayNextTrack(primary_id.clone()))
                            }
                            "track-info" => {
                                bus_sel.emit(&StreamingAction::OpenTrackInfo(primary_id.clone()))
                            }
                            "mv" => bus_sel.emit(&StreamingAction::OpenMv(primary_id.clone())),
                            "copy" => bus_sel.emit(&StreamingAction::CopyTrackNames(ids_sel.clone())),
                            "favorite" => {
                                if ids_sel.len() > 1 {
                                    bus_sel.emit(&StreamingAction::BatchFavoriteSelected);
                                } else {
                                    bus_sel.emit(&StreamingAction::ToggleLikeTrack(
                                        primary_id.clone(),
                                    ));
                                }
                            }
                            "provider-like" => {
                                bus_sel.emit(&StreamingAction::LikeProviderTrack(ids_sel.clone()))
                            }
                            "local-pl-new" => bus_sel.emit(&StreamingAction::AddTracksToPlaylist {
                                track_ids: ids_sel.clone(),
                                playlist_id: None,
                                new_name: Some(
                                    twilight_ui::l(
                                        locale,
                                        "搜索收藏歌单",
                                        "Search Favorites",
                                    )
                                    .into(),
                                ),
                            }),
                            _ if cmd.starts_with("local-pl:") => {
                                bus_sel.emit(&StreamingAction::AddTracksToPlaylist {
                                    track_ids: ids_sel.clone(),
                                    playlist_id: Some(cmd["local-pl:".len()..].into()),
                                    new_name: None,
                                });
                            }
                            _ if cmd.starts_with("prov-pl:") => {
                                bus_sel.emit(&StreamingAction::AddTracksToProviderPlaylist {
                                    track_ids: ids_sel.clone(),
                                    playlist_id: cmd["prov-pl:".len()..].into(),
                                });
                            }
                            "agg-pl-new" => bus_sel.emit(&StreamingAction::AddTracksToAggregate {
                                track_ids: ids_sel.clone(),
                                aggregate_id: None,
                                new_name: Some(
                                    twilight_ui::l(
                                        locale,
                                        "跨源聚合歌单",
                                        "Cross-Source Playlist",
                                    )
                                    .into(),
                                ),
                            }),
                            _ if cmd.starts_with("agg-pl:") => {
                                bus_sel.emit(&StreamingAction::AddTracksToAggregate {
                                    track_ids: ids_sel.clone(),
                                    aggregate_id: Some(cmd["agg-pl:".len()..].into()),
                                    new_name: None,
                                });
                            }
                            _ if cmd.starts_with("dl:") => {
                                bus_sel.emit(&StreamingAction::DownloadTrackWithQuality {
                                    track_id: primary_id.clone(),
                                    quality: cmd["dl:".len()..].into(),
                                });
                            }
                            "delete-local" => {
                                bus_sel.emit(&StreamingAction::BatchDeleteLocalSelected)
                            }
                            _ => {}
                        }
                        bus_sel.emit(&StreamingAction::CloseTrackContextMenu);
                    })
                    .on_dismiss(move |_, _| {
                        bus_dismiss.emit(&StreamingAction::CloseTrackContextMenu);
                    }),
            );
        }
    }
    let active_downloads = status
        .download_tasks
        .iter()
        .filter(|t| matches!(t.status.as_str(), "queued" | "preparing" | "downloading"))
        .count();
    if status.downloads_panel_open {
        out = out.child(render_downloads_overlay(locale, status, actions, window, pal));
    } else if active_downloads > 0 || !status.download_tasks.is_empty() {
        let bus_open = actions.clone();
        out = out.child(
            deferred(
                anchored().position(point(px(24.), px(24.))).child(
                    div()
                        .id("search-download-fab")
                        .px(px(14.))
                        .py(px(8.))
                        .rounded_full()
                        .bg(pal.primary)
                        .text_color(Hsla::white())
                        .text_size(px(12.))
                        .font_weight(FontWeight::BOLD)
                        .cursor_pointer()
                        .on_click(move |_, _, _| bus_open.emit(&StreamingAction::OpenDownloadsPanel))
                        .child(if active_downloads > 0 {
                            if locale.is_en() {
                                format!("Downloads ({active_downloads})")
                            } else {
                                format!("下载管理 ({active_downloads})")
                            }
                        } else if locale.is_en() {
                            format!("Download History ({})", status.download_tasks.len())
                        } else {
                            format!("下载记录 ({})", status.download_tasks.len())
                        }),
                ),
            )
            .with_priority(80),
        );
    }
    out.into_any_element()
}

fn render_downloads_overlay(
    locale: twilight_ui::UiLocale,
    status: &StreamingSearchStatus,
    actions: &StreamingActions,
    window: &Window,
    pal: &HubPalette,
) -> AnyElement {
    let vp = window.viewport_size();
    let close_bus = actions.clone();
    let scrim_bus = actions.clone();
    deferred(
        anchored().position(point(px(0.), px(0.))).child(
            div()
                .id("provider-downloads-scrim")
                .w(vp.width)
                .h(vp.height)
                .occlude()
                .bg(Hsla::black().opacity(0.45))
                .flex()
                .items_center()
                .justify_center()
                .on_click(move |_, _, _| scrim_bus.emit(&StreamingAction::CloseDownloadsPanel))
                .child(
                    div()
                        .id("provider-downloads-dialog")
                        .w(px(560.))
                        .max_h(px(520.))
                        .flex()
                        .flex_col()
                        .rounded(pal.radius_lg)
                        .bg(pal.card_bg)
                        .border_1()
                        .border_color(pal.card_border)
                        .p(px(18.))
                        .gap(px(12.))
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(16.))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(pal.fg)
                                        .child(twilight_ui::l(locale, "下载管理", "Downloads")),
                                )
                                .child(
                                    BohrButton::new(
                                        "downloads-panel-close",
                                        twilight_ui::l(locale, "关闭", "Close"),
                                    )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Ghost)
                                        .on_click(move |_, _, _| {
                                            close_bus.emit(&StreamingAction::CloseDownloadsPanel)
                                        }),
                                ),
                        )
                        .child(if status.download_tasks.is_empty() {
                            div()
                                .py(px(28.))
                                .text_center()
                                .text_size(px(13.))
                                .text_color(pal.fg_muted)
                                .child(twilight_ui::l(
                                    locale,
                                    "暂无下载任务。在曲目上右键选择「下载到本地」即可开始。",
                                    "No download tasks yet. Right-click a track and choose Download to Local to start.",
                                ))
                                .into_any_element()
                        } else {
                            div()
                                .id("search-downloads-list")
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .overflow_y_scroll()
                                .children(status.download_tasks.iter().enumerate().map(|(i, task)| {
                                    let tid_r = task.id.clone();
                                    let tid_c = task.id.clone();
                                    let tid_p = task.id.clone();
                                    let tid_rev = task.id.clone();
                                    let tid_add = task.id.clone();
                                    let br = actions.clone();
                                    let bc = actions.clone();
                                    let bp = actions.clone();
                                    let brev = actions.clone();
                                    let badd = actions.clone();
                                    let is_done = task.status == "completed";
                                    let can_retry =
                                        matches!(task.status.as_str(), "failed" | "cancelled");
                                    let can_cancel = !matches!(
                                        task.status.as_str(),
                                        "completed" | "failed" | "cancelled"
                                    );
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.))
                                        .p(px(12.))
                                        .rounded(pal.radius_md)
                                        .bg(pal.subtle_bg)
                                        .border_1()
                                        .border_color(pal.card_border)
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(8.))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .min_w_0()
                                                        .child(
                                                            div()
                                                                .text_size(px(13.5))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(pal.fg)
                                                                .text_ellipsis()
                                                                .child(task.title.clone()),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(11.5))
                                                                .text_color(pal.fg_muted)
                                                                .child(format!(
                                                                    "{} · {} · {}%",
                                                                    task.artist,
                                                                    task.actual_quality
                                                                        .as_deref()
                                                                        .unwrap_or(&task.requested_quality),
                                                                    (task.progress * 100.0).round() as u32
                                                                )),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(6.))
                                                        .when(can_retry, |d| {
                                                            d.child(
                                                                BohrButton::new(
                                                                    format!("dl-retry-{i}"),
                                                                    twilight_ui::l(locale, "重试", "Retry"),
                                                                )
                                                                .size(BohrButtonSize::Sm)
                                                                .on_click(move |_, _, _| {
                                                                    br.emit(
                                                                        &StreamingAction::RetryDownloadTask(
                                                                            tid_r.clone(),
                                                                        ),
                                                                    )
                                                                }),
                                                            )
                                                        })
                                                        .when(can_cancel, |d| {
                                                            d.child(
                                                                BohrButton::new(
                                                                    format!("dl-cancel-{i}"),
                                                                    twilight_ui::l(locale, "取消", "Cancel"),
                                                                )
                                                                .size(BohrButtonSize::Sm)
                                                                .variant(BohrButtonVariant::Ghost)
                                                                .on_click(move |_, _, _| {
                                                                    bc.emit(
                                                                        &StreamingAction::CancelDownloadTask(
                                                                            tid_c.clone(),
                                                                        ),
                                                                    )
                                                                }),
                                                            )
                                                        }),
                                                ),
                                        )
                                        .when_some(task.error.clone(), |d, err| {
                                            d.child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(pal.danger)
                                                    .child(err),
                                            )
                                        })
                                        .when(is_done, |d| {
                                            d.child(
                                                div()
                                                    .flex()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap(px(6.))
                                                    .child(
                                                        BohrButton::new(
                                                            format!("dl-play-{i}"),
                                                            twilight_ui::l(locale, "播放本地文件", "Play Local File"),
                                                        )
                                                        .size(BohrButtonSize::Sm)
                                                        .variant(BohrButtonVariant::Soft)
                                                        .on_click(move |_, _, _| {
                                                            bp.emit(
                                                                &StreamingAction::PlayDownloadedTask(
                                                                    tid_p.clone(),
                                                                ),
                                                            )
                                                        }),
                                                    )
                                                    .child(
                                                        BohrButton::new(
                                                            format!("dl-reveal-{i}"),
                                                            twilight_ui::l(locale, "打开目录", "Open Folder"),
                                                        )
                                                        .size(BohrButtonSize::Sm)
                                                        .variant(BohrButtonVariant::Secondary)
                                                        .on_click(move |_, _, _| {
                                                            brev.emit(
                                                                &StreamingAction::RevealDownloadedTask(
                                                                    tid_rev.clone(),
                                                                ),
                                                            )
                                                        }),
                                                    )
                                                    .when(task.indexed != Some(true), |dd| {
                                                        dd.child(
                                                            BohrButton::new(
                                                                format!("dl-add-lib-{i}"),
                                                                twilight_ui::l(locale, "加入曲库", "Add to Library"),
                                                            )
                                                            .size(BohrButtonSize::Sm)
                                                            .variant(BohrButtonVariant::Primary)
                                                            .on_click(move |_, _, _| {
                                                                badd.emit(
                                                                    &StreamingAction::AddDownloadedToLibrary(
                                                                        tid_add.clone(),
                                                                    ),
                                                                )
                                                            }),
                                                        )
                                                    }),
                                            )
                                        })
                                }))
                                .into_any_element()
                        }),
                ),
        ),
    )
    .with_priority(100)
    .into_any_element()
}

fn source_icon<'a>(icons: &'a std::collections::BTreeMap<String,String>, id: &str) -> &'a str {
    if let Some(icon)=icons.get(id) { return icon }
    match id {
        "all" => "bolt",
        "local" => "desktop",
        _ => "cloud",
    }
}

fn source_picker(
    model: &StreamingPageModel,
    actions: &StreamingActions,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
    p: Paper,
    controls:&twilight_ui::native_style_scope::StyleContext,
) -> AnyElement {
    let locale = twilight_ui::ActiveLocaleState::current(cx);
    let status = &model.search_status;
    let selected = if model.search_source_filter.is_empty() {
        "all"
    } else {
        &model.search_source_filter
    };
    let label = status
        .sources
        .iter()
        .find(|(id, _)| id == selected)
        .map(|(_, name)| name.clone())
        .unwrap_or_else(|| twilight_ui::l(locale, "音源", "Source").into());
    let fg = if p.dark { rgb(0xd8d8d8).into() } else { pal.fg };
    let close = actions.clone();
    let group=make_focus_handle("search-source-group",window,cx).tab_stop(false);
    let trigger_focus=make_focus_handle("search-source-trigger",window,cx);
    let option_focus:Vec<_>=status.sources.iter().enumerate().filter(|_|status.source_open)
        .map(|(i,_)|make_focus_handle(&format!("search-source-opt-{i}"),window,cx)).collect();
    let mut stops=vec![trigger_focus.clone()];
    for (f,(id,_)) in option_focus.iter().zip(&status.sources) {
        if !status.unavailable_sources.contains(id){stops.push(f.clone());}
    }
    if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(){
        let which=stops.iter().position(|f|f.is_focused(window));let inside=group.contains_focused(window,cx);
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("search-source-focus".into(),serde_json::json!({"slot":which,"group":inside}).to_string());
    }
    let is_open=status.source_open;
    let trigger_box=std::rc::Rc::new(std::cell::Cell::new(None::<gpui::Bounds<Pixels>>));
    let observe=trigger_box.clone();
    let dropdown=controls.descendant(ink::node("div",if status.source_open{&["search-source-dropdown","open"]}else{&["search-source-dropdown"]}));
    if status.source_open{
        let bus=actions.clone();let handle=group.clone();
        window.use_keyed_state("search-source-focus-leave",cx,move |w,cx|
            w.on_focus_out(&handle,cx,move |_,_,_|bus.emit(&StreamingAction::ToggleSearchSource(false))));
    }
    let trigger=control_on(
                "search-source-trigger".into(),
                true,
                StreamingAction::ToggleSearchSource(!status.source_open),
                actions,
                trigger_focus.clone(),false,
            )
            .h(px(13. * 1.65 + 12.) + p.border * 2.)
            .gap(px(6.))
            .px(px(12.))
            .rounded(px(16.))
            .border(p.border)
            .border_color(pal.card_border)
            .bg(pal.card_bg)
            .when(p.dark,|s|s.shadow(shadow(Hsla::black().opacity(0.24),14.,34.)))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(fg);
    let (trigger,tint,flip)=if p.nova {
        echo::source_trigger(trigger,is_open,model,p,window,cx)
    } else {let (trigger,tint)=ink::paint(trigger,&dropdown,ink::node("button",&["search-source-trigger"]),"search-source-trigger",true,window,cx);(trigger,tint,0.)};
    let mut root = div()
        .on_children_prepainted(move |b,_,_|observe.set(b.first().copied()))
        .id("search-source-group")
        .track_focus(&group)
        .tab_stop(false)
        .relative().flex().flex_col().items_end()
        .on_key_down(move |e,w,cx| {
            if e.keystroke.key=="escape" {
                close.emit(&StreamingAction::ToggleSearchSource(false));
                w.focus(&trigger_focus,cx);
                w.prevent_default();cx.stop_propagation();
            } else if is_open && e.keystroke.key=="tab" {
                // A deferred menu is painted at the end of a GPUI frame. Its
                // keyboard order still follows the trigger, as in the DOM.
                let back=e.keystroke.modifiers.shift;
                if let Some(i)=stops.iter().position(|f|f.is_focused(w)) {
                    let next=if back{i.checked_sub(1)}else{Some(i+1)};
                    if let Some(target)=next.and_then(|n|stops.get(n)){w.focus(target,cx);}
                    else {
                        close.emit(&StreamingAction::ToggleSearchSource(false));
                        w.focus(&trigger_focus,cx);
                        for _ in 0..=stops.len() {
                            if back {w.focus_prev(cx)}else{w.focus_next(cx)}
                            if !stops.iter().any(|f|f.is_focused(w)){break}
                        }
                    }
                    w.prevent_default();cx.stop_propagation();
                }
            }
        })
        .child(trigger
            .child(prime_icon(source_icon(&status.source_icons,selected), px(13.), tint))
            .child(label)
            .child(if p.nova {echo::chevron(tint,flip)} else {prime_icon("chevron-down", px(10.), tint)}),
        );
    if status.source_open {
        let dismiss=actions.clone();
        let options=dropdown.descendant(ink::node("div",&["search-source-menu"]));
        let mut menu = div()
            .id("native-search-source-menu").role(gpui::Role::ListBox)
            .on_mouse_down_out(move |e,_,_|{if !trigger_box.get().is_some_and(|b|b.contains(&e.position)){dismiss.emit(&StreamingAction::ToggleSearchSource(false));}})
            .occlude()
            .flex()
            .flex_col()
            .min_w(px(160.))
            .p(px(4.))
            .gap(px(2.))
            .rounded(px(12.))
            .border(p.border)
            .border_color(pal.card_border)
            .bg(pal.card_bg)
            .shadow(if p.dark {shadow(Hsla::black().opacity(0.24),14.,34.)}
                else {shadow(gpui::rgb(0x222a44).opacity(0.14).into(),16.,40.)});
        if p.nova {menu=echo::source_menu(menu,p);}
        let mut rows:Vec<AnyElement>=Vec::new();
        for (i, (id, name)) in status.sources.iter().enumerate() {
            let selected = id == selected;
            let key=format!("search-source-opt-{i}");let enabled=!status.unavailable_sources.contains(id);
            let option=control_on(
                    key.clone(),
                    enabled,
                    StreamingAction::SetSearchSource(id.clone()),
                    actions,
                    option_focus[i].clone(),true,
                ).role(gpui::Role::ListBoxOption)
                .justify_start()
                .gap(px(8.))
                .h(px(13. * 1.65 + 16.))
                .px(px(10.))
                .rounded(px(8.))
                .bg(if selected {
                    pal.primary_soft
                } else {
                    Hsla::transparent_black()
                })
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if selected { pal.primary } else { fg });
            if p.nova {
                let (option,tint)=echo::source_option(option,selected,model,p);
                let check=selected.then(||echo::tick(tint,window,cx));
                let option=option.child(prime_icon(source_icon(&status.source_icons,id), px(14.), tint))
                    .child(div().flex_1().whitespace_nowrap().child(name.clone()))
                    .children(check);
                rows.push(echo::option_rise(option,i,window,cx));
                continue;
            }
            let mut classes=vec!["search-source-option"];if selected{classes.push("active");}if !enabled{classes.push("disabled");}
            let (option,tint)=ink::paint(option,&options,ink::node("div",&classes),&key,enabled,window,cx);
            rows.push(option.child(prime_icon(source_icon(&status.source_icons,id), px(13.), tint))
                .child(div().flex_1().child(name.clone()))
                .when(selected, |s| {
                    s.child(prime_icon("check", px(12.), tint))
                }).into_any_element(),
            );
        }
        let menu=menu.children(rows);
        let menu=if p.nova {echo::menu_pose(menu,window,cx)} else {menu.into_any_element()};
        root = root.child(
            div().size_0().child(
                deferred(
                    anchored()
                        .snap_to_window()
                        .anchor(Anchor::TopRight)
                        .offset(point(px(0.), px(6.)))
                        .child(menu),
                )
                .with_priority(10),
            ),
        );
    }
    root.into_any_element()
}

fn placeholder(
    icon: &'static str,
    title: &str,
    hint: &str,
    idle: bool,
    pal: &HubPalette,
    p: Paper,
) -> Div {
    let muted = if p.dark {
        rgba(0x94a3b8c7)
    } else {
        rgba(0x525a7a94)
    };
    div()
        .w_full()
        .when(idle, |s| s.h(px(260.)).gap(px(12.)).justify_center())
        .when(!idle, |s| s.py(px(60.)).px(px(20.)))
        .flex_shrink_0()
        .flex()
        .flex_col()
        .items_center()
        .border(p.border)
        .border_color(pal.card_border)
        .rounded(px(if idle { 8. } else { 20. }))
        .bg(pal.card_bg)
        .shadow(shadow(
            if p.dark {
                Hsla::black().opacity(0.24)
            } else {
                rgba(0x222a4412).into()
            },
            14.,
            if p.dark { 34. } else { 32. },
        ))
        .child(prime_icon(
            icon,
            px(if idle { 48. } else { 40. }),
            if icon == "exclamation-triangle" {
                rgb(0xe74c3c)
            } else {
                rgb(0xcccccc)
            },
        ))
        .child(
            div()
                .text_size(px(18.))
                .line_height(px(29.7))
                .font_weight(if idle {
                    FontWeight::EXTRA_BOLD
                } else {
                    FontWeight::SEMIBOLD
                })
                .when(!idle, |s| s.mt(px(16.)))
                .text_color(if p.dark { p.ink } else { rgb(0x242946).into() })
                .child(title.to_owned()),
        )
        .child(
            div()
                .text_size(px(if idle { 13. } else { 14. }))
                .line_height(px(if idle { 21.45 } else { 23.1 }))
                .font_weight(if idle {
                    FontWeight::BOLD
                } else {
                    FontWeight::NORMAL
                })
                .when(!idle, |s| s.mt(px(8.)).mb(px(24.)))
                .text_color(muted)
                .text_center()
                .child(hint.to_owned()),
        )
}

/// The same bundled images that CoverImg.vue selects through default-track-cover.css.
fn default_track_art(dark: bool) -> Arc<Image> {
    static DARK: LazyLock<Arc<Image>> = LazyLock::new(|| {
        Arc::new(Image::from_bytes(
            ImageFormat::Webp,
            include_bytes!("../../../resources/gpui/default-track-cover-dark.webp")
                .to_vec(),
        ))
    });
    static LIGHT: LazyLock<Arc<Image>> = LazyLock::new(|| {
        Arc::new(Image::from_bytes(
            ImageFormat::Webp,
            include_bytes!(
                "../../../resources/gpui/default-track-cover-light.webp"
            )
            .to_vec(),
        ))
    });
    if dark { DARK.clone() } else { LIGHT.clone() }
}

pub(crate) fn cover_image(source: Option<&str>, edge: Pixels, radius: Pixels, dark: bool) -> AnyElement {
    SearchCover{source:source.map(str::to_owned),edge,radius,dark}.into_any_element()
}
#[derive(gpui::IntoElement)]
struct SearchCover{source:Option<String>,edge:Pixels,radius:Pixels,dark:bool}
impl gpui::RenderOnce for SearchCover {
fn render(self,_:&mut gpui::Window,cx:&mut gpui::App)->impl IntoElement{
    let Self{source,edge,radius,dark}=self;
    let display=source.as_deref().and_then(|s|if s.starts_with("twilight-media://image/native-"){cx.try_global::<twilight_ui::PublicCoverDisplay>().and_then(|p|(p.0)(s,edge.as_f32()))}else{Some(std::sync::Arc::<str>::from(s))});
    let source=display.as_deref();
    let fallback = move || {
        img(default_track_art(dark))
            .size(edge)
            .rounded(radius)
            .object_fit(ObjectFit::Cover)
            .into_any_element()
    };
    source.filter(|s| !s.is_empty()).map_or_else(fallback, |s| {
        img(resolve_image_source(s))
            .size(edge)
            .rounded(radius)
            .object_fit(ObjectFit::Cover)
            .with_fallback(fallback)
            .into_any_element()
    })
}

}
fn detail_header(
    locale: twilight_ui::UiLocale,
    item: &StreamingCollectionItem,
    model: &StreamingPageModel,
    viewport: f32,
    p: Paper,
) -> Div {
    let small = viewport <= 640.;
    let edge = px(if small {
        120.
    } else if viewport <= 920. {
        132.
    } else {
        168.
    });
    let radius = px(14.);
    let title = (viewport * 0.036).clamp(28., 42.);
    let soft = rgb(if p.dark { 0xa8a29e } else { 0x57534e });
    let faint = rgb(if p.dark { 0x78716c } else { 0xa8a29e });
    let ink = rgb(if p.dark { 0xf5f5f4 } else { 0x1c1917 });
    let accent = rgb(if p.dark { 0xfb923c } else { 0xc2410c });
    let line = if p.dark {
        rgba(0xf5f5f414)
    } else {
        rgba(0x1c191714)
    };
    let (label, glyph) = match item.kind {
        StreamingSearchKind::Albums => (twilight_ui::l(locale, "专辑", "Album"), "clone"),
        StreamingSearchKind::Artists => (twilight_ui::l(locale, "艺人", "Artist"), "user"),
        _ => (twilight_ui::l(locale, "歌单", "Playlist"), "list"),
    };
    let art = if let Some(source) = &item.cover {
        cover_image(Some(source), edge, radius, p.dark)
    } else {
        div()
            .size(edge)
            .rounded(radius)
            .flex()
            .items_center()
            .justify_center()
            .when(p.dark, |s| s.bg(rgb(0x171513)))
            .when(!p.dark, |s| {
                s.bg(linear_gradient(
                    180.,
                    linear_color_stop(rgb(0xf5f5f4), 0.),
                    linear_color_stop(rgb(0xe7e5e4), 1.),
                ))
            })
            .child(prime_icon(glyph, px(42.), faint))
            .into_any_element()
    };
    // For cursor-based playlists the number already traversed is not a total.
    let total = if model.search_status.total_unknown {
        None
    } else if !model.search_loading && model.search_error.is_none() {
        Some(model.search_total)
    } else {
        item.count
    };
    let mut meta: Vec<String> = [item.subtitle.as_str(), item.provider.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if let Some(n) = total {
        meta.push(if locale.is_en() {
            format!("{n} tracks")
        } else {
            format!("共 {n} 首歌曲")
        });
    }
    div()
        .flex()
        .flex_shrink_0()
        .items_start()
        .when(small, |s| s.flex_col())
        .gap(px(if viewport <= 920. { 18. } else { 28. }))
        .pt(px(8.))
        .px(px(4.))
        .pb(px(4.))
        .mb(px(12.))
        .child(
            div()
                .relative()
                .size(edge)
                .flex_shrink_0()
                .child(
                    div()
                        .size(edge)
                        .rounded(radius)
                        .shadow(shadow(rgba(0x1c191724).into(), 22., 48.))
                        .child(art),
                )
                .child(
                    div()
                        .absolute()
                        .inset(px(-7.))
                        .rounded(px(20.))
                        .border(p.border)
                        .border_color(line),
                ),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(10.))
                .pb(px(2.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .h(px(22.))
                        .text_size(px(12.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(if p.dark { rgb(0xfdba74) } else { rgb(0x9a3412) })
                        .child(div().w(px(18.)).h(px(2.)).rounded_full().bg(accent))
                        .child(label)
                        .when_some(total, |s, n| {
                            s.child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(faint)
                                    .child(if locale.is_en() {
                                        format!("·   {n} tracks")
                                    } else {
                                        format!("·   {n} 首")
                                    }),
                            )
                        }),
                )
                .child(
                    div()
                        .text_size(px(title))
                        .line_height(px(title * 1.08))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .child(item.title.clone()),
                )
                .when(!meta.is_empty(), |s| {
                    s.child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(21.7))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(soft)
                            .child(meta.join(" · ")),
                    )
                })
                .when_some(total.filter(|n| *n > 0), |s, n| {
                    s.child(
                        div().mt(px(2.)).flex().child(
                            div()
                                .flex()
                                .items_center()
                                .h(px(26.))
                                .px(px(10.))
                                .rounded_full()
                                .border(p.border)
                                .border_color(line)
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(faint)
                                .child(if locale.is_en() {
                                    format!("{n} listed")
                                } else {
                                    format!("{n} 首在列")
                                }),
                        ),
                    )
                }),
        )
}

fn pager(
    locale: twilight_ui::UiLocale,
    model: &StreamingPageModel,
    actions: &StreamingActions,
    pal: &HubPalette,
) -> Div {
    let status = &model.search_status;
    let caption = if status.detail.is_none() {
        format!(
            "{} / {}",
            status.offset / 30 + 1,
            model.search_total.div_ceil(30).max(1)
        )
    } else if status.total_unknown {
        if locale.is_en() {
            format!(
                "{} – {} · Total unknown",
                status.display_offset + 1,
                status.display_offset + model.search_tracks.len()
            )
        } else {
            format!(
                "{} – {} · 总量未知",
                status.display_offset + 1,
                status.display_offset + model.search_tracks.len()
            )
        }
    } else {
        format!(
            "{} – {} / {}",
            status.display_offset + 1,
            status.display_offset + model.search_tracks.len(),
            model.search_total
        )
    };
    let prev = actions.clone();
    let next = actions.clone();
    let pending = status.busy || model.search_loading;
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .gap(px(10.))
        .pt(px(6.))
        .child(
            BohrButton::new(
                "search-previous",
                twilight_ui::l(locale, "上一页", "Previous"),
            )
                .disabled(pending || status.offset == 0)
                .on_click(move |_, _, _| prev.emit(&StreamingAction::PreviousSearchPage)),
        )
        .child(
            div()
                .min_w(px(72.))
                .text_center()
                .text_size(px(12.))
                .font_weight(FontWeight::BOLD)
                .text_color(pal.fg_muted)
                .child(caption),
        )
        .child(
            BohrButton::new("search-next", twilight_ui::l(locale, "下一页", "Next"))
                .disabled(pending || !model.search_has_more)
                .on_click(move |_, _, _| next.emit(&StreamingAction::LoadMoreSearch)),
        )
}

fn song_table(
    model: &StreamingPageModel,
    actions: &StreamingActions,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
    p: Paper,
    document_scroll:Option<gpui::ScrollHandle>,
) -> Div {
    let tracks = model.search_tracks.clone();
    let count = tracks.len();
    let busy = model.search_loading || model.search_status.busy;
    let offset = model.search_status.display_offset;
    let checked = model.selected_track_ids.clone();
    let metadata_links = model.search_status.metadata_links.clone();
    let playing = model.current_playing_track_id.clone();
    let bus = actions.clone();
    let palette = *pal;
    let playing_title = ActiveThemeState::try_global(cx).map(|t|t.tokens.color(if p.dark {"--te-primary-300"}else{"--te-neutral-900"})).unwrap_or(palette.primary);
    let scroll = window
        .use_keyed_state("search-results-scroll", cx, |_, _| {
            gpui::UniformListScrollHandle::new()
        })
        .read(cx)
        .clone();
    let narrow = window.viewport_size().width < px(780.);
    let album_width = if narrow { 100. } else if p.nova { 245. } else { 180. };
    let duration_width = if narrow { 56. } else { 80. };
    // Nova paints a 64px row (scaled by the look) inside 2px of padding either side.
    let row_height = if p.nova {twilight_ui::nova::row(64.) + 4.} else {20. + 19.6 + 2. + 16.8 + p.border.as_f32()};
    let muted: Hsla = if p.dark {
        rgba(0x94a3b8b8)
    } else {
        rgba(0x525a7a94)
    }
    .into();
    let artist_color: Hsla = if p.dark {
        rgba(0x94a3b8d1)
    } else {
        rgba(0x525a7a94)
    }
    .into();
    let locale = twilight_ui::ActiveLocaleState::current(cx);
    let muted=if p.nova {p.soft} else {muted};
    let row_focus: Vec<_> = (0..count).map(|i|make_focus_handle(&format!("search-row-{i}"),window,cx)).collect();
    if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>().elements.retain(|id,_|!id.starts_with("search-row-focused-"));
    }
    let keyboard_scroll = scroll.clone();
    let table_css=ink::results(window,cx)
        .descendant(row_motion::node("div",&["search-results-content"]))
        .descendant(row_motion::node("div",&["detail-content"]));
    let wrapper=table_css.descendant(row_motion::node("div",&["track-table-wrapper"]));
    let wrapper_css=wrapper.current_style();
    let table=wrapper.descendant(row_motion::node("table",&["track-table"]));
    let row_styles=result_styles::Table::for_body(table.descendant(row_motion::node("tbody",&[])),window,cx);
    let header_css=table.descendant(row_motion::node("thead",&[])).descendant(row_motion::node("tr",&[]))
        .compute(row_motion::node("th",&["col-info"]));
    let head = div()
        .flex()
        .flex_shrink_0()
        .h(px(36.))
        .items_center()
        .bg(row_motion::color(&header_css,"background-color",if p.dark {rgb(0x141414).into()}else{rgb(0xfbfcff).into()}))
        .border_b(p.border)
        .border_color(row_motion::color(&header_css,"border-bottom-color",pal.card_border))
        .text_size(px(11.))
        .font_weight(FontWeight::BOLD)
        .text_color(muted)
        .when(p.nova, |d| d.bg(gpui::transparent_black()).border_color(p.line).text_size(px(12.)).font_weight(FontWeight::MEDIUM))
        .child(div().w(px(60.)))
        .child(div().w(px(40.)).pl(px(12.)).text_size(px(13.)).child("#"))
        .child(
            div()
                .flex_1()
                .pl(px(12.))
                .child(twilight_ui::l(locale, "标题", "Title")),
        )
        .child(div().w(px(56.)))
        .child(
            div()
                .w(px(album_width))
                .pl(px(12.))
                .text_size(px(13.))
                .child(twilight_ui::l(locale, "专辑", "Album")),
        )
        .child(
            div()
                .w(px(duration_width))
                .pl(px(12.))
                .text_size(px(12.))
                .child(twilight_ui::l(locale, "时长", "Duration")),
        );
    let head = if p.nova {echo::song_head(locale, album_width, duration_width, p)} else {head};
    let motion = p.nova.then(|| echo::rows(model, p, window, cx));
    let mute = crate::echo::mix(p.ink, p.page, twilight_ui::nova::mute(0.42));
    let playing_bounds=doc_controls::playing_row(window,cx);
    let page_scroll=document_scroll.clone();
    let positions=std::rc::Rc::new(std::cell::RefCell::new(vec![None::<gpui::Bounds<Pixels>>;count]));
    let rows = move |range:std::ops::Range<usize>, window:&mut Window, cx:&mut App| -> Vec<AnyElement> {
        let out = range
            .map(|i| {
                let track = &tracks[i];
                let key = track.id.clone();
                let active = playing.as_ref() == Some(&key);
                let selected = checked.contains(&key);
                let play = StreamingAction::PlayTrack {
                    row:i,
                    track_id: key.clone(),
                    context_key: "search".into(),
                };
                let choose = StreamingAction::ToggleSelectTrack(key.clone());
                let focus = row_focus[i].clone();
                let key_focus = focus.clone();
                let previous_focus = i.checked_sub(1).map(|n|row_focus[n].clone());
                let next_focus = row_focus.get(i+1).cloned();
                let key_scroll = keyboard_scroll.clone();
                let outer=page_scroll.clone();let keyboard_positions=positions.clone();
                if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() && focus.is_focused(window) {
                    cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("search-focused-row".into(),i.to_string());
                    cx.global_mut::<twilight_ui::audit::NativeUiAudit>().elements.insert(format!("search-row-focused-{i}"),Vec::new());
                }
                let click_bus = bus.clone();
                let keys = bus.clone();
                let keyboard_play = play.clone();
                let keyboard_sel = choose.clone();
                let click_id = key.clone();
                let cover = cover_image(
                        track.cover_url.as_deref(),
                        px(if p.nova {42.} else {36.}),
                        px(8.),
                        p.dark,
                    );
                let index = div()
                .flex().items_center()
                .w(px(40.))
                .h_full()
                .pl(px(12.))
                .text_size(px(13.))
                .text_color(muted)
                .child(if active {
                    prime_icon("volume-up", px(12.), palette.primary)
                } else {
                    div().child((offset + i + 1).to_string()).into_any_element()
                });
                let favorite_id=format!("search-favorite-{i}");
                let favorite = control(
                    favorite_id.clone(),
                    !busy,
                    StreamingAction::ToggleLikeTrack(key.clone()),
                    &bus,
                    window,
                    cx,
                );
                let row_css=row_styles.row(active,selected);
                let title_css=row_css.style(result_styles::Part::Title);
                let artist_css=row_css.style(result_styles::Part::Artist);
                let album_css=row_css.style(result_styles::Part::Album);
                let favorite=row_motion::favorite(favorite,&favorite_id,track.liked,!busy,&row_css,window,cx);
                let rclick_bus = bus.clone();
                let rclick_id = key.clone();
                let album_bus = bus.clone();
                let album_track_id = key.clone();
                let album_id = track.album_id.clone();
                let album_name = track.album.clone();
                let row_id=format!("search-result-{i}");
                let row=audited(row_id.clone())
                    .role(gpui::Role::Row)
                    .aria_label(format!("{} · {}，按回车播放，空格选择",track.title,track.artist))
                    .aria_selected(selected)
                    .flex()
                    .w_full()
                    .h(px(row_height))
                    .items_center()
                    .when(!p.nova && i + 1 < count, |row| row.border_b(p.border).border_color(palette.card_border))
                    .cursor_pointer()
                    .track_focus(&focus)
                    .tab_stop(true)
                    .on_mouse_down(MouseButton::Right, move |e, _, cx| {
                        if busy {
                            return;
                        }
                        rclick_bus.emit(&StreamingAction::OpenTrackContextMenu {
                            row: i,
                            track_id: rclick_id.clone(),
                            pos_x: e.position.x.as_f32(),
                            pos_y: e.position.y.as_f32(),
                        });
                        cx.stop_propagation();
                    })
                    .on_click(move |e, _, cx| {
                        // Row keys are handled on KeyDown. GPUI's synthesized
                        // KeyUp click must not turn Space selection into playback.
                        if busy || matches!(e,gpui::ClickEvent::Keyboard(_)) {
                            return;
                        }
                        click_bus.emit(&StreamingAction::SearchTrackClick {row:i,track_id:click_id.clone(),count:e.click_count(),control:e.modifiers().control || e.modifiers().platform,shift:e.modifiers().shift});
                        cx.stop_propagation();
                    })
                    .on_key_down(move |e, w, cx| {
                        if busy || !key_focus.is_focused(w) || w.default_prevented() {
                            return;
                        }
                        let m=e.keystroke.modifiers;
                        let action=if !m.alt&&!m.platform {
                            match e.keystroke.key.as_str() {
                                "enter" if !m.control&&!m.shift => Some(&keyboard_play),
                                "space" if !m.shift => Some(&keyboard_sel),
                                _ => None,
                            }
                        } else {None};
                        if let Some(action)=action {
                            w.prevent_default();cx.stop_propagation();
                            if !e.is_held {keys.emit(action);}
                            return;
                        }
                        let adjacent=match e.keystroke.key.as_str(){
                            "up" => previous_focus.as_ref().map(|f|(i-1,f)),
                            "down" => next_focus.as_ref().map(|f|(i+1,f)),
                            _=>return,
                        };
                        if let Some((index,focus))=adjacent {
                            if let Some(s)=&outer {
                                if let Some(b)=keyboard_positions.borrow()[index] {
                                    let view=s.bounds();let delta=if b.top()<view.top(){view.top()-b.top()}else if b.bottom()>view.bottom(){view.bottom()-b.bottom()}else{px(0.)};
                                    if delta!=px(0.){let mut pos=s.offset();pos.y+=delta;s.set_offset(pos);}
                                }
                            }else{key_scroll.scroll_to_item(index,gpui::ScrollStrategy::Nearest);}
                            w.focus(focus,cx);
                        }
                        w.prevent_default();cx.stop_propagation();
                    });
                let artists={
                    let mut line=div().min_w_0().max_w_full().flex().items_center()
                        .text_size(px(12.)).line_height(px(16.8))
                        .text_color(row_motion::color(&artist_css,"color",artist_color)).when(p.nova,|d| d.text_size(px(12.5)).line_height(px(18.)).text_color(mute));
                    if let Some(links)=metadata_links.get(&key).filter(|links|!links.artists.is_empty()) {
                        for (n,artist) in links.artists.iter().enumerate() {
                            if n>0 {line=line.child(div().flex_shrink_0().child(" / "));}
                            let clickable=!busy&&artist.enabled;
                            let id=if n==0 {format!("search-artist-{i}")} else {format!("search-artist-{i}-{n}")};
                            let focus=make_focus_handle(&id,window,cx).tab_stop(clickable);
                            let (bus,track_id,artist_id,artist_name)=(bus.clone(),key.clone(),artist.id.clone(),artist.name.clone());
                            let link=audited(id.clone()).min_w_0().max_w_full()
                                .text_ellipsis().when(clickable,|d| d.track_focus(&focus).tab_stop(true).role(gpui::Role::Button).cursor_pointer()
                                    .on_key_down(|event,_,cx|{if matches!(event.keystroke.key.as_str(),"enter"|"space"){cx.stop_propagation();}})
                                    .on_click(move |_,_,cx|{bus.emit(&StreamingAction::OpenTrackArtist{track_id:track_id.clone(),artist_id:artist_id.clone(),artist_name:artist_name.clone()});cx.stop_propagation();}))
                                .child(artist.name.clone());
                            line=line.child(row_motion::metadata(link,&id,&focus,clickable,&row_css,false,window,cx));
                        }
                    } else {line=line.child(div().text_ellipsis().child(track.artist.clone()));}
                    line
                };
                let album={
                    let clickable = !busy && metadata_links.get(&key).is_some_and(|links|links.album);
                    let id=format!("search-album-{i}");
                    let focus=make_focus_handle(&id,window,cx).tab_stop(clickable);
                    let link=audited(id.clone())
                        .when(clickable, |d| d.track_focus(&focus).tab_stop(true))
                        .max_w_full()
                        .min_w_0()
                        .text_size(px(13.))
                        .text_color(row_motion::color(&album_css,"color",muted))
                        .when(p.nova, |d| d.text_color(mute))
                        .text_ellipsis()
                        .when(clickable, |d| {
                            d.role(gpui::Role::Button).cursor_pointer()
                                .on_key_down(|event,_,cx| {if matches!(event.keystroke.key.as_str(),"enter"|"space"){cx.stop_propagation();}})
                                .on_click(move |_, _, cx| {
                                    album_bus.emit(&StreamingAction::OpenTrackAlbum {
                                        track_id: album_track_id.clone(),
                                        album_id: album_id.clone(),
                                        album_name: album_name.clone(),
                                    });
                                    cx.stop_propagation();
                                })
                        })
                        .child(track.album.clone());
                    row_motion::metadata(link,&id,&focus,clickable,&row_css,true,window,cx)
                };
                let hit=format!("{row_id}-hit");
                let measured=positions.clone();
                let live=playing_bounds.clone();let live_key=track.id.clone();
                let row=if let Some(motion)=&motion {
                    let cells=echo::Cells {
                        i,
                        number: offset + i + 1,
                        title: track.title.clone(),
                        cover: track.cover_url.clone(),
                        duration: format_duration_mmss(track.duration_sec),
                        active,
                        selected,
                        liked: track.liked,
                        last: i + 1 == count,
                        busy,
                        play,
                    };
                    echo::song_row(row,cells,artists,favorite,album.into_any_element(),&focus,(album_width,duration_width),motion,p,&bus,window,cx)
                } else {
                    let row=row
                    .child(div().w(px(60.)).flex_shrink_0().pl(px(12.)).child(cover))
                    .child(index)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px(px(12.))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .line_height(px(19.6))
                                    .font_weight(if active { FontWeight::BLACK } else { FontWeight::EXTRA_BOLD })
                                    .text_color(row_motion::color(&title_css,"color",if active { playing_title } else { palette.fg }))
                                    .text_ellipsis()
                                    .child(track.title.clone()),
                            )
                            .child(artists),
                    )
                    .child(div().w(px(56.)).flex().justify_center().child(favorite))
                    .child(
                        div()
                            .w(px(album_width))
                            .flex()
                            .gap(px(2.))
                            .items_center()
                            .pl(px(12.))
                            .pr(px(12.))
                            .child(album),
                    )
                    .child(
                        div()
                            .w(px(duration_width))
                            .pl(px(12.))
                            .text_size(px(12.))
                            .text_color(muted)
                            .child(format_duration_mmss(track.duration_sec)),
                    );
                    row_motion::row(row,&row_id,&row_css,&focus,window,cx).into_any_element()
                };
                div().w_full().flex_shrink_0().when(p.nova,|d|d.py(px(2.))).on_children_prepainted(move |b,_,cx|{measured.borrow_mut()[i]=b.first().copied();if active{*live.borrow_mut()=b.first().copied().map(|r|(live_key.clone(),r));}twilight_ui::audit::record(hit.clone(),b,cx)})
                    .child(row).into_any_element()
            })
            .collect();
        if let Some(motion)=&motion {motion.mo.schedule(window);}
        out
    };
    let bounded=document_scroll.is_some();
    let list=if bounded{div().w_full().flex().flex_col().children(rows(0..count,window,cx)).into_any_element()}else{VirtualTable::new("native-search-results",count,rows).scroll_handle(scroll).into_any_element()};
    let surface=div()
        .flex_1()
        .min_h_0()
        .when(!bounded,|d|d.max_h(px(if p.nova {40.} else {36. + 2. * p.border.as_f32()} + row_height * count as f32)))
        .when(bounded,|d|d.flex_none().w_full().h_auto())
        .flex()
        .flex_col()
        .rounded(px(12.))
        .border(p.border)
        .border_color(pal.card_border)
        .bg(pal.card_bg)
        .shadow(shadow(
            if p.dark { Hsla::black().opacity(0.24) } else { rgba(0x222a4412).into() },
            14., if p.dark { 34. } else { 32. },
        ))
        .overflow_hidden()
        .when(bounded && !model.selected_track_ids.is_empty(),|surface|surface.child(selection_toolbar::render(locale,model,actions,p,window,cx)))
        .child(head)
        .child(div().flex_1().min_h_0().when(bounded,|d|d.flex_none().w_full()).child(list));
    if p.nova {surface.bg(gpui::transparent_black()).border_0().rounded_none().shadow(vec![])} else {row_motion::surface(surface,&wrapper_css,window)}
}

fn collection_grid(
    model: &StreamingPageModel,
    actions: &StreamingActions,
    width: f32,
    viewport: f32,
    pal: &HubPalette,
    p: Paper,
) -> Div {
    let (minimum, gap, row_gap) = if viewport <= 640. {
        (120., 8., 10.)
    } else if viewport <= 900. {
        (148., 10., 12.)
    } else {
        (170., 18., 18.)
    };
    // Nova's covers follow the look's cover scale: bigger covers, fewer columns.
    let minimum = if p.nova { twilight_ui::nova::tile(minimum) } else { minimum };
    let columns = (((width + gap) / (minimum + gap)).floor() as usize).max(1);
    let column = (width - gap * (columns - 1) as f32) / columns as f32;
    let art = if p.nova {(column - 12.).max(1.)}else{(column - 24. - 2. * p.border.as_f32()).max(1.)};
    let secondary: Hsla = if p.dark {
        rgb(0xd8d8d8).into()
    } else {
        pal.fg_muted
    };
    let cards = model.search_status.collections.clone();
    // A new query, kind or page lets the cards rise again.
    let sig = echo::signature((model.search_kind, model.search_status.offset, cards.first().map(|c| c.key.clone()), cards.len()));
    let bus = actions.clone();
    let palette = *pal;
    let grid = VirtualGrid::new(
        "search-collections",
        cards.len(),
        columns,
        move |i, window, cx| {
            let locale = twilight_ui::ActiveLocaleState::current(cx);
            let item = &cards[i];
            let artist = item.kind == StreamingSearchKind::Artists;
            let album = item.kind == StreamingSearchKind::Albums;
            let action = match item.kind {
                StreamingSearchKind::Albums => StreamingAction::OpenAlbum(item.key.clone()),
                StreamingSearchKind::Artists => StreamingAction::OpenArtist(item.key.clone()),
                _ => StreamingAction::OpenPlaylist(item.key.clone()),
            };
            if p.nova {
                let card = control(format!("search-collection-{i}"), true, action, &bus, window, cx);
                return echo::card(card, item, i, art, sig, p, window, cx);
            }
            let radius = if artist { px(art / 2.) } else { px(8.) };
            let image = if item.cover.is_some() {
                cover_image(item.cover.as_deref(), px(art), radius, p.dark)
            } else {
                div()
                    .size(px(art))
                    .rounded(radius)
                    .flex_shrink_0()
                    .flex()
                    .justify_center()
                    .items_center()
                    .bg(if p.dark { rgb(0x242016) } else { rgb(0xf3f0ff) })
                    .child(prime_icon(
                        if artist {
                            "user"
                        } else if album {
                            "headphones"
                        } else {
                            "list"
                        },
                        px(28.),
                        if album {
                            palette.primary
                        } else {
                            rgb(0xbbbbbb).into()
                        },
                    ))
                    .into_any_element()
            };
            let count = item
                .count
                .map(|n| {
                    if locale.is_en() {
                        if artist {
                            format!("{n} songs")
                        } else {
                            format!("{n} tracks")
                        }
                    } else {
                        format!("{n} 首{}", if artist { "单曲" } else { "" })
                    }
                })
                .unwrap_or_default();
            let card = control(
                format!("search-collection-{i}"),
                true,
                action,
                &bus,
                window,
                cx,
            )
            .w_full()
            .flex_col()
            .items_start()
            .justify_start()
            .when(artist, |s| s.items_center())
            .p(px(12.))
            .rounded(px(8.))
            .border(p.border)
            .border_color(palette.card_border)
            .bg(palette.card_bg)
            .shadow(shadow(
                if p.dark {
                    Hsla::black().opacity(0.24)
                } else {
                    rgba(0x222a4412).into()
                },
                14.,
                if p.dark { 34. } else { 32. },
            ))
            .child(image)
            .child(
                div()
                    .w_full()
                    .mt(px(12.))
                    .text_size(px(14.))
                    .line_height(px(23.1))
                    .font_weight(FontWeight::EXTRA_BOLD)
                    .text_ellipsis()
                    .when(artist, |s| s.text_center())
                    .child(item.title.clone()),
            )
            .when(album, |s| {
                s.child(
                    div()
                        .w_full()
                        .mt(px(6.))
                        .text_size(px(12.))
                        .text_ellipsis()
                        .line_height(px(19.8))
                        .text_color(secondary)
                        .child(if item.subtitle.is_empty() {
                            twilight_ui::l(locale, "未知艺术家", "Unknown Artist").into()
                        } else {
                            item.subtitle.clone()
                        }),
                )
            })
            .child(
                div()
                    .w_full()
                    .mt(px(6.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .line_height(px(19.8))
                    .text_color(secondary)
                    .when(artist, |s| s.justify_center())
                    .child(if artist && !item.provider.is_empty() {
                        format!("{} · {count}", item.provider)
                    } else {
                        count
                    })
                    .when(album, |s| {
                        s.child(div().min_w_0().text_ellipsis().child(item.provider.clone()))
                    }),
            );
            card_motion::present(card, &format!("search-collection-{i}"), artist, album, window, cx)
        },
    )
    .gaps(px(gap), px(row_gap))
    .paint_gutter(px(32.));
    div().flex_1().min_h_0().child(grid)
}

pub(crate) fn build_search_context_menu_entries(
    status: &StreamingSearchStatus,
    count: usize,
    is_liked: bool,
) -> Vec<ContextMenuEntry> {
    build_search_context_menu_entries_for(twilight_ui::UiLocale::ZhCn, status, count, is_liked)
}

pub(crate) fn build_search_context_menu_entries_for(
    locale: twilight_ui::UiLocale,
    status: &StreamingSearchStatus,
    count: usize,
    is_liked: bool,
) -> Vec<ContextMenuEntry> {
    let suffix = if count > 1 {
        if locale.is_en() {
            format!(" ({count})")
        } else {
            format!("（{count} 首）")
        }
    } else {
        String::new()
    };
    let mut entries = vec![
        ContextMenuEntry::action("play", twilight_ui::l(locale, "播放", "Play")),
        ContextMenuEntry::action("next", twilight_ui::l(locale, "下一首播放", "Play Next")),
    ];
    if count == 1 {
        entries.push(ContextMenuEntry::action(
            "track-info",
            twilight_ui::l(locale, "查看曲目详情", "Track Details"),
        ));
    }
    if status.context_menu_has_mv && count == 1 {
        entries.push(ContextMenuEntry::action(
            "mv",
            twilight_ui::l(locale, "播放 MV", "Play MV"),
        ));
    }
    entries.push(ContextMenuEntry::action(
        "copy",
        if locale.is_en() {
            format!("Copy Title - Artist{suffix}")
        } else {
            format!("复制歌曲名-作者{suffix}")
        },
    ));
    entries.push(ContextMenuEntry::action(
        "favorite",
        format!(
            "{}{suffix}",
            if is_liked {
                twilight_ui::l(locale, "移出应用收藏", "Remove from Favorites")
            } else {
                twilight_ui::l(locale, "加入应用收藏", "Add to Favorites")
            }
        ),
    ));
    if status.context_menu_can_like_provider {
        entries.push(ContextMenuEntry::action(
            "provider-like",
            format!(
                "{}{suffix}",
                if is_liked {
                    twilight_ui::l(locale, "在来源取消喜欢", "Unlike on Source")
                } else {
                    twilight_ui::l(locale, "在来源喜欢", "Like on Source")
                }
            ),
        ));
    }
    if !status.context_menu_local_playlists.is_empty()
        || !status.context_menu_provider_playlists.is_empty()
    {
        let mut pl_entries = vec![ContextMenuEntry::action(
            "local-pl-new",
            twilight_ui::l(locale, "新建本地歌单并添加", "New Local Playlist & Add"),
        )];
        for (pid, pname) in &status.context_menu_local_playlists {
            pl_entries.push(ContextMenuEntry::action(
                format!("local-pl:{pid}"),
                pname.clone(),
            ));
        }
        for (pid, pname) in &status.context_menu_provider_playlists {
            pl_entries.push(ContextMenuEntry::action(
                format!("prov-pl:{pid}"),
                if locale.is_en() {
                    format!("{pname} (Online)")
                } else {
                    format!("{pname}（在线）")
                },
            ));
        }
        entries.push(ContextMenuEntry::Submenu {
            id: "search-add-playlist".into(),
            label: if locale.is_en() {
                format!("Add to Playlist{suffix}")
            } else {
                format!("添加到歌单{suffix}")
            }
            .into(),
            entries: pl_entries,
        });
    }
    {
        let mut agg_entries = vec![ContextMenuEntry::action(
            "agg-pl-new",
            twilight_ui::l(locale, "新建聚合歌单并添加", "New Aggregate Playlist & Add"),
        )];
        for (pid, pname) in &status.context_menu_aggregate_playlists {
            agg_entries.push(ContextMenuEntry::action(
                format!("agg-pl:{pid}"),
                pname.clone(),
            ));
        }
        entries.push(ContextMenuEntry::Submenu {
            id: "search-add-aggregate".into(),
            label: if locale.is_en() {
                format!("Add to Aggregate Playlist{suffix}")
            } else {
                format!("添加到聚合歌单{suffix}")
            }
            .into(),
            entries: agg_entries,
        });
    }
    if status.context_menu_can_download && count == 1 {
        entries.push(ContextMenuEntry::Submenu {
            id: "search-download-quality".into(),
            label: twilight_ui::l(locale, "下载到本地", "Download to Local").into(),
            entries: vec![
                ContextMenuEntry::action(
                    "dl:hi-res",
                    twilight_ui::l(locale, "Hi-Res 高解析", "Hi-Res"),
                ),
                ContextMenuEntry::action(
                    "dl:lossless",
                    twilight_ui::l(locale, "无损 (Lossless)", "Lossless"),
                ),
                ContextMenuEntry::action(
                    "dl:aac",
                    twilight_ui::l(locale, "AAC / 标准", "AAC / Standard"),
                ),
            ],
        });
    }
    if status.context_menu_has_local {
        entries.push(ContextMenuEntry::action(
            "delete-local",
            if locale.is_en() {
                format!("Delete from Library{suffix}")
            } else {
                format!("从曲库删除{suffix}")
            },
        ));
    }
    entries
}

#[cfg(test)]
mod search_context_menu_tests {
    use super::*;

    #[test]
    fn search_context_menu_includes_track_info_for_single_row() {
        let mut status = StreamingSearchStatus::default();
        status.context_menu_has_local = true;
        let single = build_search_context_menu_entries(&status, 1, false);
        assert!(
            single.iter().any(|entry| matches!(
                entry,
                ContextMenuEntry::Action { id, label, .. }
                    if id.as_ref() == "track-info" && label.as_ref() == "查看曲目详情"
            )),
            "single search track context menu must include track-info entry"
        );
        let multi = build_search_context_menu_entries(&status, 2, false);
        assert!(
            !multi.iter().any(|entry| matches!(
                entry,
                ContextMenuEntry::Action { id, .. } if id.as_ref() == "track-info"
            )),
            "multi-selection search context menu should omit single-track info entry"
        );
    }
}
