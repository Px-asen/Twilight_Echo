use super::collection_grid::{Kind, css};
use super::{LocalPagesAction, LocalPagesView, SongListDisplayMode};
use gpui::{prelude::*, *};
use twilight_core::twilight_db::collection_view::{Sort, State};
use twilight_ui::native_style_scope::scope;
use twilight_ui::{
    ActiveLocaleState, ActiveThemeState, BohrInput, BohrSelect, SelectOption, UiLocale, l,
};

fn collection_sort_label(sort: Sort, locale: UiLocale) -> &'static str {
    match sort {
        Sort::NameAsc => l(locale, "名称 A-Z", "Name A-Z"),
        Sort::NameDesc => l(locale, "名称 Z-A", "Name Z-A"),
        Sort::AddedNewest => l(locale, "添加时间：最新优先", "Date Added: Newest"),
        Sort::AddedOldest => l(locale, "添加时间：最旧优先", "Date Added: Oldest"),
    }
}
#[derive(Default)]
struct Menus {
    sort: bool,
    genres: bool,
}

impl LocalPagesView {
    pub(super) fn collection_toolbar(
        &self,
        _search: AnyElement,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focus = w
            .use_keyed_state("sl-search-focus", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        self.classification_toolbar(
            if self.model.song_display_mode == SongListDisplayMode::AlbumGrid {
                Kind::Albums
            } else {
                Kind::Artists
            },
            focus,
            w,
            cx,
        )
    }
    pub(super) fn classification_toolbar(
        &self,
        kind: Kind,
        search_focus: FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let theme = ActiveThemeState::for_window(w, cx)
            .cloned()
            .unwrap_or_default();
        let p = &theme.palette;
        let (ink, muted, bg, border, primary) =
            (p.fg, p.fg_muted, p.card_bg, p.card_border, p.primary);
        let narrow =
            self.collection_grid_state.width > 0. && self.collection_grid_state.width <= 640.;
        let projection = if kind == Kind::Folders {
            None
        } else {
            self.grid_projection(kind == Kind::Albums)
        };
        let state = projection
            .map(|m| m.state.clone())
            .unwrap_or_else(State::default);
        let count = match kind {
            Kind::Albums => projection.map_or(self.model.albums.len(), |m| m.albums.len()),
            Kind::Artists => projection.map_or(self.model.artists.len(), |m| m.artists.len()),
            Kind::Folders => self.model.curation.folders.len(),
        };
        let title = match kind {
            Kind::Albums => l(locale, "专辑", "Albums"),
            Kind::Artists => l(locale, "艺术家", "Artists"),
            Kind::Folders => l(locale, "文件夹", "Folders"),
        };
        let stats = if locale.is_en() {
            format!(
                "{count} {}",
                match kind {
                    Kind::Albums => "albums",
                    Kind::Artists => "artists",
                    Kind::Folders => "folders",
                }
            )
        } else {
            format!(
                "共 {count} {}",
                match kind {
                    Kind::Albums => "张专辑",
                    Kind::Artists => "位艺术家",
                    Kind::Folders => "个文件夹",
                }
            )
        };
        let title_group = css::surface(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(css::surface(
                    div()
                        .flex()
                        .items_baseline()
                        .flex_wrap()
                        .child(css::text("h2", &["song-list-title"], title))
                        .child(css::text("span", &["view-stats"], stats)),
                    "div",
                    &["title-line"],
                )),
            "div",
            &["title-group"],
        );
        let refresh_id = if kind == Kind::Folders {
            "sl-folder-refresh"
        } else {
            "sl-grid-refresh"
        };
        let focus = w
            .use_keyed_state(format!("collection-focus-{refresh_id}"), cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let refresh = css::interactive(
            super::catalog_table::control(
                refresh_id.into(),
                LocalPagesAction::RefreshLibrary,
                &self.actions,
            )
            .relative()
            .aria_label(l(locale, "刷新", "Refresh"))
            .size(px(34.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .child(twilight_ui::icons::prime_icon("refresh", px(15.), muted)),
            css::semantic("button", &["song-list-refresh"]),
            focus,
        );
        let actions = self.actions.clone();
        let clear = self.actions.clone();
        let field_focus = search_focus.clone();
        let search = css::surface(
            div()
                .relative()
                .flex()
                .items_center()
                .h(px(36.))
                .w(px(
                    (w.viewport_size().width.as_f32() * 0.32).clamp(260., 420.)
                ))
                .when(narrow, |d| d.w_full())
                .max_w_full()
                .child(css::surface(
                    div()
                        .flex_shrink_0()
                        .mr(px(8.))
                        .child(twilight_ui::icons::prime_icon("search", px(14.), muted)),
                    "i",
                    &["search-icon"],
                ))
                .child(
                    BohrInput::new("sl-search", self.model.search_query.clone())
                        .css_semantic(css::semantic("input", &["search-input"]))
                        .css_full_style()
                        .font_size(13.)
                        .h(px(34.))
                        .flex_1()
                        .min_w_0()
                        .border_0()
                        .bg(gpui::transparent_black())
                        .px(px(2.))
                        .py(px(1.))
                        .rounded_none()
                        .track_focus(search_focus)
                        .placeholder(l(
                            locale,
                            "搜索歌曲、歌手、专辑或文件夹",
                            "Search tracks, artists, albums, or folders",
                        ))
                        .on_change(move |q, _, _| {
                            actions.dispatch(&LocalPagesAction::SetSearchQuery(q))
                        }),
                )
                .when(!self.model.search_query.is_empty(), |d| {
                    d.child(css::surface(
                        super::catalog_table::control(
                            "sl-search-clear".into(),
                            LocalPagesAction::SetSearchQuery(String::new()),
                            &clear,
                        )
                        .size(px(20.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(twilight_ui::icons::prime_icon("times", px(10.), muted)),
                        "button",
                        &["search-clear"],
                    ))
                }),
            "div",
            &["search-box"],
        )
        .prepare(move |e, n, w, _| {
            if field_focus.is_focused(w) {
                n.classes.push("focused".into())
            }
            e
        });
        let controls = if kind != Kind::Folders {
            let menus =
                w.use_keyed_state(format!("{kind:?}-grid-menus"), cx, |_, _| Menus::default());
            let open = menus.read(cx).sort;
            let genre_open = menus.read(cx).genres;
            let toggle = menus.clone();
            let close = menus.clone();
            let selected = menus.clone();
            let actions = self.actions.clone();
            let sort = BohrSelect::new(
                "collection-sort",
                state.sort.key(),
                Sort::ALL
                    .into_iter()
                    .map(|s| SelectOption::new(s.key(), collection_sort_label(s, locale)))
                    .collect(),
            )
            .css_semantic(css::semantic("select", &[]))
            .css_full_style()
            .inline_metrics(36., 12.)
            .w(px(171.))
            .when(narrow, |s| s.w_full())
            .accessible_label(l(locale, "排序方式", "Sort order"))
            .open(open)
            .on_toggle(move |open, w, cx| {
                toggle.update(cx, |s, _| {
                    s.sort = open;
                    s.genres = false
                });
                w.refresh()
            })
            .on_menu_outside(move |_, w, cx| {
                close.update(cx, |s, _| s.sort = false);
                w.refresh()
            })
            .on_select(move |id, w, cx| {
                if let Some(sort) = Sort::ALL.into_iter().find(|s| s.key() == id.as_ref()) {
                    actions.dispatch(&LocalPagesAction::SetCollectionSort(sort))
                }
                selected.update(cx, |s, _| s.sort = false);
                w.refresh()
            });
            let change = self.actions.clone();
            let keyboard = menus.clone();
            let toggle = menus.clone();
            let genre = div()
                .on_children_prepainted(|b, _, cx| {
                    twilight_ui::audit::record("collection-genre-input".into(), b, cx)
                })
                .relative()
                .w(px(174.))
                .when(narrow, |d| d.w_full())
                .on_key_down(move |e, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "down" | "escape") {
                        keyboard.update(cx, |s, _| s.genres = e.keystroke.key == "down");
                        w.prevent_default();
                        cx.stop_propagation();
                        w.refresh()
                    }
                })
                .child(
                    BohrInput::new("collection-genre", state.genre.clone().unwrap_or_default())
                        .css_semantic(css::semantic("input", &[]))
                        .css_full_style()
                        .w_full()
                        .h(px(36.))
                        .font_size(12.)
                        .placeholder(l(
                            locale,
                            "全部流派（输入筛选）",
                            "All genres (type to filter)",
                        ))
                        .on_change(move |value, _, _| {
                            change.dispatch(&LocalPagesAction::SetCollectionGenre(value))
                        }),
                )
                .child(
                    div()
                        .id("collection-genre-suggestions")
                        .absolute()
                        .right_0()
                        .top_0()
                        .w(px(24.))
                        .h(px(36.))
                        .cursor_pointer()
                        .on_click(move |_, w, cx| {
                            toggle.update(cx, |s, _| {
                                s.genres = !s.genres;
                                s.sort = false
                            });
                            w.refresh()
                        }),
                )
                .when(genre_open, |d| {
                    let mut options = vec![String::new()];
                    options.extend(projection.map(|m| m.genres.clone()).unwrap_or_else(|| {
                        self.model.genres.iter().map(|g| g.name.clone()).collect()
                    }));
                    let close = menus.clone();
                    let mut menu = div()
                        .id("collection-genre-menu")
                        .w(px(220.))
                        .max_h(px(260.))
                        .overflow_y_scroll()
                        .p(px(4.))
                        .rounded(px(10.))
                        .bg(bg)
                        .border_1()
                        .border_color(border)
                        .shadow_lg()
                        .occlude()
                        .on_mouse_down_out(move |_, w, cx| {
                            close.update(cx, |s, _| s.genres = false);
                            w.refresh()
                        });
                    for (i, genre) in options.into_iter().enumerate() {
                        let actions = self.actions.clone();
                        let close = menus.clone();
                        let label = if genre.is_empty() {
                            l(locale, "全部流派", "All Genres").to_owned()
                        } else {
                            genre.clone()
                        };
                        menu = menu.child(
                            div()
                                .id(format!("collection-genre-option-{i}"))
                                .role(Role::Button)
                                .tab_index(0)
                                .w_full()
                                .px(px(10.))
                                .py(px(7.))
                                .rounded(px(6.))
                                .text_size(px(12.))
                                .text_color(ink)
                                .cursor_pointer()
                                .hover(move |d| d.bg(primary.opacity(0.1)))
                                .on_click(move |_, w, cx| {
                                    actions.dispatch(&LocalPagesAction::SetCollectionGenre(
                                        genre.clone(),
                                    ));
                                    close.update(cx, |s, _| s.genres = false);
                                    w.refresh()
                                })
                                .child(label),
                        );
                    }
                    d.child(
                        div().absolute().top_full().left_0().child(
                            deferred(
                                anchored()
                                    .snap_to_window()
                                    .anchor(Anchor::TopLeft)
                                    .offset(point(px(0.), px(4.)))
                                    .child(menu),
                            )
                            .with_priority(12),
                        ),
                    )
                });
            Some(
                css::surface(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .when(narrow, |d| d.w_full())
                        .child(css::surface(
                            div().when(narrow, |d| d.flex_1().min_w_0()).child(sort),
                            "label",
                            &[],
                        ))
                        .child(css::surface(
                            div().when(narrow, |d| d.flex_1().min_w_0()).child(genre),
                            "label",
                            &[],
                        )),
                    "div",
                    &["collection-view-controls"],
                )
                .into_any_element(),
            )
        } else {
            None
        };
        let weak = cx.entity().downgrade();
        let header = if narrow {
            // Source display:contents keeps the right-side semantic ancestry while its
            // controls occupy the header's three independent responsive rows.
            let ancestry = |child: AnyElement| {
                scope(
                    div().w_full().child(child),
                    css::semantic("div", &["header-right"]),
                )
                .paint_self(false)
            };
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(16.))
                        .child(title_group)
                        .child(
                            scope(
                                div().child(refresh),
                                css::semantic("div", &["header-right"]),
                            )
                            .paint_self(false),
                        ),
                )
                .when_some(controls, |d, c| d.child(ancestry(c)))
                .child(ancestry(search.into_any_element()))
        } else {
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .flex_wrap()
                .child(title_group)
                .child(css::surface(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .justify_end()
                        .flex_wrap()
                        .gap(px(10.))
                        .children(controls)
                        .child(refresh)
                        .child(search),
                    "div",
                    &["header-right"],
                ))
        };
        css::surface(header, "div", &["song-list-header"])
            .resolve_style(move |e, s, w, _| {
                let e = css::extra(e, s, w);
                if narrow {
                    e.flex().flex_col().items_stretch()
                } else {
                    e
                }
            })
            .observe_bounds(move |b, _, cx| {
                twilight_ui::audit::record("collection-header".into(), vec![b], cx);
                let _ = weak.update(cx, |v, _| {
                    v.collection_grid_state.header_height = b.size.height.as_f32()
                });
            })
            .into_any_element()
    }
}
