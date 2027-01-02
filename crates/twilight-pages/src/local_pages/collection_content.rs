use super::super::{LocalPagesAction, LocalPagesActions, LocalPagesView, focus::CurationAction, folder_echo, shelf_echo};
use super::{Kind, css};
use gpui::{prelude::*, *};
use twilight_ui::native_style_scope::{current, scope};
use twilight_ui::{ActiveLocaleState, ActiveThemeState, ThemeIcon, l};

#[derive(IntoElement)]
struct PageBody {
    view: WeakEntity<LocalPagesView>,
    kind: Kind,
    search: FocusHandle,
    /// Drawn as the Echo shelf rather than the classic grid.
    echo: bool,
}
impl RenderOnce for PageBody {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        self.view
            .update(cx, |view, cx| {
                // The header and the grid share one shelf: its colours, motion and featured item.
                let shelf = self.echo.then(|| shelf_echo::Shelf::new(view, self.kind, w, cx));
                let header = match &shelf {
                    Some(shelf) => shelf.toolbar(view, self.search, w, cx),
                    None => view.classification_toolbar(self.kind, self.search, w, cx),
                };
                let error = self.kind != Kind::Folders
                    && view.grid_projection(self.kind == Kind::Albums).is_some_and(|projection| {
                        projection.error.is_some()
                            && (!projection.albums.is_empty() || !projection.artists.is_empty())
                    });
                let reload = error.then(|| match &shelf {
                    Some(shelf) => shelf.reload_pill(view, w, cx),
                    None => super::super::catalog_table::control(
                        "collection-reload-visible".into(),
                        LocalPagesAction::RefreshLibrary,
                        &view.actions,
                    )
                    .child(l(ActiveLocaleState::current(cx), "重试读取分类", "Retry Collection Load"))
                    .into_any_element(),
                });
                let grid = Grid {
                    view: cx.entity().downgrade(),
                    kind: self.kind,
                    shelf,
                };
                css::surface(
                    div().w_full().min_w_0().child(header).children(reload).child(grid),
                    "div",
                    &["grid-view"],
                )
            })
            .map(IntoElement::into_any_element)
            .unwrap_or_else(|_| div().into_any_element())
    }
}
#[derive(IntoElement)]
struct Grid {
    view: WeakEntity<LocalPagesView>,
    kind: Kind,
    shelf: Option<shelf_echo::Shelf>,
}
impl RenderOnce for Grid {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        self.view
            .update(cx, |v, cx| v.classification_grid(self.kind, self.shelf.as_ref(), w, cx))
            .unwrap_or_else(|_| div().into_any_element())
    }
}

struct Item {
    id: String,
    title: String,
    artist: String,
    date: Option<String>,
    count: usize,
    /// An artist's albums, or a folder's minutes.
    extra: usize,
    cover: Option<String>,
}

impl LocalPagesView {
    pub(in crate::local_pages) fn classification_page(
        &self,
        kind: Kind,
        search: FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = ActiveThemeState::for_window(w, cx)
            .cloned()
            .unwrap_or_default();
        let body = PageBody {
            view: cx.entity().downgrade(),
            kind,
            search,
            echo: self.song_echo_on(w, cx),
        };
        let scroll = self.grid_scroll.0.borrow().base_handle.clone();
        if body.echo {
            return folder_echo::page(body, &scroll, w, cx);
        }
        let observed = scroll.clone();
        let weak = cx.entity().downgrade();
        let overflow = w.use_keyed_state("classification-scroll-overflow", cx, |_, _| true);
        let gutter = if *overflow.read(cx) { 10. } else { 0. };
        let mut classes = vec![
            "song-list",
            if kind == Kind::Folders {
                "folder-library"
            } else {
                "collection-library"
            },
        ];
        if self.model.active_track_id.is_some() {
            classes.push("has-player")
        }
        let pad = (w.viewport_size().width.as_f32() * 0.044).min(48.);
        let page = div()
            .id("collection-page-scroll")
            .relative()
            .size_full()
            .overflow_y_scroll()
            .overflow_x_hidden()
            .track_scroll(&scroll)
            .scrollbar_width(px(gutter))
            .px(px(pad))
            .pt(px(68.))
            .pb(px(132.))
            .when_some(super::page_background(&theme), |d, bg| d.bg(bg))
            .child(body)
            .child(
                canvas(
                    move |_, w, cx| {
                        let next = observed.max_offset().y > px(0.01);
                        if next != *overflow.read(cx) {
                            overflow.update(cx, |v, _| *v = next);
                            w.request_layout_retry()
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_0(),
            );
        // SongList owns caption clearance, just like the shared table page.
        // A Workshop runtime normally owns this surface. If its project did
        // not author the background, retain the pure-white SongList fill.
        let base_white = theme.tone == twilight_theme::ThemeTone::PureWhite
            && theme.workshop_runtime.is_some()
            && !theme.window_transparency.enabled;
        let mut page = scope(page, css::semantic("div", &classes))
            .css_baseline("container-name", "te-song-list")
            .css_baseline("container-type", "inline-size")
            .resolve_style(move |e, s, w, _| {
                super::retain_white_workshop_fill(css::extra(e, s, w), s, base_white)
            })
            .observe_layout(move |size, w, cx| {
                let _ = weak.update(cx, |v, _| {
                    if (v.collection_grid_state.width - size.width).abs() > 0.01 {
                        v.collection_grid_state.width = size.width;
                        w.request_layout_retry()
                    }
                });
            });
        if current(w, cx).is_none() {
            page = page.document(css::document(&theme))
        }
        div()
            .relative()
            .size_full()
            .child(page)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .bottom_0()
                    .w(px(10.))
                    .child(
                        twilight_ui::OverlayScrollbar::from_scroll_handle(
                            "collection-page-scrollbar",
                            &scroll,
                        )
                        .near(
                            scroll.bounds().contains(&w.mouse_position())
                                && w.mouse_position().x > scroll.bounds().right() - px(18.),
                        ),
                    ),
            )
            .into_any_element()
    }
    pub(in crate::local_pages) fn collection_cover(&self, kind: Kind, id: &str, local: Option<&str>) -> Option<String> {
        if kind != Kind::Folders
            && let Some(grid) = self.grid_projection(kind == Kind::Albums)
            && let Some(origin) = grid.artwork.get(id)
            && let Some(broker) = self.playlist_artwork.as_ref()
            && let Some(uri) = origin.observe(broker)
        {
            return Some(uri.to_string());
        }
        local.map(str::to_owned)
    }

    pub(in crate::local_pages) fn grid_projection(
        &self,
        albums: bool,
    ) -> Option<&super::super::CollectionGridModel> {
        use twilight_core::twilight_db::collection_view::Kind;
        self.model
            .collection_grid
            .as_ref()
            .filter(|m| m.kind == if albums { Kind::Albums } else { Kind::Artists })
    }
    fn classification_grid(
        &self,
        kind: Kind,
        shelf: Option<&shelf_echo::Shelf>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let theme = ActiveThemeState::for_window(w, cx)
            .cloned()
            .unwrap_or_default();
        let projection = (kind != Kind::Folders)
            .then(|| self.grid_projection(kind == Kind::Albums))
            .flatten();
        if let Some(m) = projection.filter(|m| {
            (m.loading || m.error.is_some()) && m.albums.is_empty() && m.artists.is_empty()
        }) {
            if let Some(shelf) = shelf {
                return shelf.waiting(self, m.error.clone(), w, cx);
            }
            let retry = self.actions.clone();
            return css::surface(
                div()
                    .w_full()
                    .h(px(w.viewport_size().height.as_f32() * 0.6))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(10.))
                    .child(m.error.clone().unwrap_or_else(|| {
                        l(locale, "正在读取分类…", "Loading collection…").into()
                    }))
                    .when(m.error.is_some(), |d| {
                        d.child(
                            super::super::catalog_table::control(
                                "collection-retry".into(),
                                LocalPagesAction::RefreshLibrary,
                                &retry,
                            )
                            .child(l(locale, "重新读取", "Reload")),
                        )
                    }),
                "div",
                &["empty-state"],
            )
            .into_any_element();
        }
        let albums = projection.map_or(self.model.albums.as_slice(), |m| m.albums.as_slice());
        let artists = projection.map_or(self.model.artists.as_slice(), |m| m.artists.as_slice());
        let folders = &self.model.curation.folders;
        let query = self.model.search_query.trim().to_lowercase();
        let len = match kind {
            Kind::Albums => albums.len(),
            Kind::Artists => artists.len(),
            Kind::Folders => folders.len(),
        };
        // The database projection already has the filtered row order.
        let indices = (projection.is_none() && !query.is_empty() && kind != Kind::Folders)
            .then(|| {
                (0..len).filter(|&i| match kind {
                    Kind::Albums => {
                        albums[i].title.to_lowercase().contains(&query)
                            || albums[i].artist.to_lowercase().contains(&query)
                    }
                    Kind::Artists => artists[i].name.to_lowercase().contains(&query),
                    Kind::Folders => true,
                }).collect::<Vec<_>>()
            });
        let count = indices.as_ref().map_or(len, Vec::len);
        let item_at = |index: usize| indices.as_ref().map_or(index, |indices| indices[index]);
        if count == 0 {
            let narrowed = !query.is_empty() || projection.is_some_and(|m| m.state.genre.is_some());
            if let Some(shelf) = shelf {
                return shelf.empty(self, narrowed, w, cx);
            }
            return css::surface(div().w_full().h(px(w.viewport_size().height.as_f32()*0.6)).flex().flex_col().items_center().justify_center()
                .child(css::text("div",&["empty-text"],if narrowed{l(locale,"没有符合条件的分类","No Matching Items")}else{l(locale,"暂无内容","No Content Yet")}))
                .child(css::text("div",&["empty-hint"],if narrowed{l(locale,"请更改流派筛选或搜索条件","Try changing your genre filter or search query")}else{l(locale,"打开左侧菜单，点击「导入歌曲」添加本地音乐。","Open the left sidebar and click \"Import Music\" to add local tracks.")})),"div",&["empty-state"]).into_any_element();
        }
        let width = if self.collection_grid_state.width > 0. {
            self.collection_grid_state.width
        } else {
            w.viewport_size().width.as_f32() - 106.
        };
        let context = current(w, cx).unwrap_or_else(|| css::document(&theme));
        let g = if shelf.is_some() {
            shelf_echo::geometry(kind, width)
        } else {
            css::geometry(&context, width, kind, w, cx)
        };
        let stride = g.height + g.gap_y;
        let rows = count.div_ceil(g.columns);
        let base = self.grid_scroll.0.borrow().base_handle.clone();
        let offset = -base.offset().y.as_f32();
        let top = if self.collection_grid_state.grid_top > 0. {
            self.collection_grid_state.grid_top
        } else {
            68. + self.collection_grid_state.header_height + 14.
        };
        let overscan = if shelf.is_some() { 2 } else { 3 };
        let first =
            ((((offset - top).max(0.) / stride).floor() as usize).saturating_sub(overscan)).min(rows);
        let end = ((((offset - top + w.viewport_size().height.as_f32()).max(0.) / stride).ceil()
            as usize)
            + overscan)
        .min(rows);
        let name = |i: usize| match kind {
            Kind::Albums => albums[i].title.as_str(),
            Kind::Artists => artists[i].name.as_str(),
            Kind::Folders => folders[i].name.as_str(),
        };
        let active_index = ((((offset + 104. - top).max(0.) / stride).floor() as usize)
            * g.columns)
            .min(count - 1);
        let mut grid = div().w_full().flex().flex_col();
        if first > 0 {
            grid = grid.child(div().h(px(first as f32 * stride)).flex_shrink_0());
        }
        for row in first..end {
            let mut line = div()
                .w_full()
                .grid()
                .grid_cols(g.columns as u16)
                .gap_x(px(g.gap_x))
                .flex_shrink_0();
            if row + 1 < rows {
                line = line.mb(px(g.gap_y));
            }
            for index in row * g.columns..((row + 1) * g.columns).min(count) {
                let item = item_at(index);
                let item = match kind {
                    Kind::Albums => {
                        let a = &albums[item];
                        Item {
                            id: a.id.clone(),
                            title: a.title.clone(),
                            artist: a.artist.clone(),
                            date: a.release_date.clone(),
                            count: a.track_count,
                            extra: 0,
                            cover: self.collection_cover(kind, &a.id, a.cover_url.as_deref()),
                        }
                    }
                    Kind::Artists => {
                        let a = &artists[item];
                        Item {
                            id: a.id.clone(),
                            title: a.name.clone(),
                            artist: String::new(),
                            date: None,
                            count: a.track_count,
                            extra: a.album_count,
                            cover: self.collection_cover(kind, &a.id, a.cover_url.as_deref()),
                        }
                    }
                    Kind::Folders => {
                        let a = &folders[item];
                        Item {
                            id: a.path.clone(),
                            title: if shelf.is_some() { a.name.clone() } else { a.name.to_lowercase() },
                            artist: String::new(),
                            date: None,
                            count: a.track_count,
                            extra: (a.duration_ms / 60_000) as usize,
                            cover: a.cover_url.clone(),
                        }
                    }
                };
                line = line.child(card(
                    item,
                    index,
                    kind,
                    &g,
                    self.actions.clone(),
                    locale,
                    shelf,
                    w,
                    cx,
                ));
            }
            grid = grid.child(line);
        }
        if end < rows {
            grid = grid.child(
                div()
                    .h(px((rows - end) as f32 * stride - g.gap_y))
                    .flex_shrink_0(),
            );
        }
        let grid = if let Some(shelf) = shelf {
            shelf.motion.schedule(w);
            grid.into_any_element()
        } else {
            // Virtual rows already include the computed row gap. The scope still
            // exposes the original grid to CSS without adding that gap twice.
            css::surface(grid, "div", &["card-grid"])
                .resolve_style(|e, s, w, _| css::extra(e, s, w).flex().flex_col().gap_y(px(0.)))
                .into_any_element()
        };
        let classes = if shelf.is_some() {
            vec!["echo-collection"]
        } else if kind == Kind::Folders {
            vec!["collection-grid-layout"]
        } else {
            vec!["collection-grid-layout", "has-az-index"]
        };
        let mut host = div()
            .relative()
            .w_full()
            .child(div().w_full().pr(px(g.rail + g.rail_gap)).child(grid));
        let height = rows as f32 * stride - g.gap_y + g.pad_top + g.pad_bottom;
        if kind != Kind::Folders {
            let letters = projection.and_then(|p| p.letter_offsets).unwrap_or_else(|| {
                let mut letters = [None; 26];
                for index in 0..count {
                    let letter = super::super::song_list::initial_letter_bucket(name(item_at(index)));
                    if letter.is_ascii_uppercase() {
                        letters[(letter as u8 - b'A') as usize].get_or_insert(index);
                    }
                }
                letters
            });
            let active = super::super::song_list::initial_letter_bucket(name(item_at(active_index)));
            if let Some(shelf) = shelf {
                let right = self.collection_grid_state.grid_left + width;
                let rail = shelf.rail(letters, active, top, stride, g.columns, offset, height, right, &base, w, cx);
                host = host.child(rail);
            } else {
            let page_top = css::number(&context.current_style(), "padding-top", 68., w);
            let sticky = page_top + (w.viewport_size().height.as_f32() / 2. - 238.).max(18.);
            let rail_top = (offset + sticky - top).max(0.);
            let mut rail = div()
                .id("sl-az-rail")
                .absolute()
                .right_0()
                .top(px(rail_top))
                .w(px(g.rail))
                .flex()
                .flex_col()
                .items_center();
            for (letter, index) in super::super::song_list::AZ_INDEX_BUCKETS
                .into_iter()
                .take(26)
                .zip(letters)
            {
                let id = super::super::song_list::az_bucket_audit_id(letter);
                let focus = w
                    .use_keyed_state(format!("collection-focus-{id}"), cx, |_, cx| {
                        cx.focus_handle().tab_stop(true)
                    })
                    .read(cx)
                    .clone();
                let mut semantic =
                    css::semantic("button", if letter == active { &["active"] } else { &[] });
                semantic.state.disabled = index.is_none();
                if letter == active {
                    semantic = semantic.attribute("aria-current", "location")
                }
                let click = base.clone();
                let key = base.clone();
                let columns = g.columns;
                let e=div().id(id).relative().flex().items_center().justify_center().flex_shrink_0().role(Role::Button)
                    .aria_label(format!("{} {letter}",l(locale,"跳转到","Jump to")))
                    .when_some(index,|d,index|d.cursor_pointer().on_click(move|_,w,_|{click.set_offset(point(px(0.),-px((top+(index/columns)as f32*stride-92.).max(0.))));w.refresh()})
                        .on_key_down(move|e,w,cx|{if matches!(e.keystroke.key.as_str(),"enter"|"space"|" "){key.set_offset(point(px(0.),-px((top+(index/columns)as f32*stride-92.).max(0.))));w.prevent_default();cx.stop_propagation();w.refresh()}}))
                    .child(letter.to_string());
                rail = rail.child(css::interactive(e, semantic, focus));
            }
            let rail = css::surface(rail, "nav", &["az-index"]).resolve_style(move |e, s, w, _| {
                css::extra(e, s, w)
                    .absolute()
                    .right_0()
                    .top(px(rail_top))
                    .w(px(g.rail))
            });
            host = host.child(rail);
            }
        }
        let weak = cx.entity().downgrade();
        let key = format!(
            "{kind:?}:{query}:{}",
            projection
                .map(|m| format!("{}:{:?}", m.state.sort.key(), m.state.genre))
                .unwrap_or_default()
        );
        let observed = base.clone();
        css::surface(host,"div",&classes).resolve_style(|e,s,w,_|{let mut e=css::extra(e,s,w);e.style().display=Some(Display::Block);e})
            .observe_bounds(move|bounds,w,cx|{
                let top=bounds.origin.y.as_f32()-observed.bounds().origin.y.as_f32()-observed.offset().y.as_f32();
                twilight_ui::audit::record("collection-grid-host".into(),vec![bounds],cx);
                if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(){cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("collection-css-geometry".into(),serde_json::json!({"width":width,"columns":g.columns,"cardWidth":g.width,"cardHeight":g.height,"rowStride":stride,"rowGap":g.gap_y,"columnGap":g.gap_x,"gridTop":top,"totalHeight":height,"visible":[first*g.columns,(end*g.columns).min(count)]}).to_string());}
                let _=weak.update(cx,|v,_|{
                    let state = &mut v.collection_grid_state;
                    let changed = state.key != key;
                    if changed { observed.set_offset(point(px(0.), px(0.))); }
                    state.key = key.clone();
                    state.grid_top = top;
                    state.grid_left = bounds.origin.x.as_f32();
                    if changed { w.refresh() }
                });
            }).into_any_element()
    }
}

fn card(
    item: Item,
    index: usize,
    kind: Kind,
    g: &css::Geometry,
    actions: LocalPagesActions,
    locale: twilight_ui::UiLocale,
    shelf: Option<&shelf_echo::Shelf>,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let action = match kind {
        Kind::Albums => LocalPagesAction::OpenAlbum(item.id.clone()),
        Kind::Artists => LocalPagesAction::OpenArtist(item.id.clone()),
        Kind::Folders => {
            LocalPagesAction::Curation(CurationAction::OpenFolder(Some(item.id.clone())))
        }
    };
    let id = item.id.clone();
    let by_name = item.title.clone();
    let focus = w
        .use_keyed_state(format!("collection-focus-{kind:?}-{id}"), cx, |_, cx| {
            cx.focus_handle().tab_stop(true)
        })
        .read(cx)
        .clone();
    let semantic = css::collection_card(kind)
    .attribute("data-collection-id", &id)
    .attribute(
        "data-audit-id",
        &match kind {
            Kind::Albums => format!("sl-open-album:{id}"),
            Kind::Artists => format!("sl-artist-card-{index}"),
            Kind::Folders => format!("sl-folder-card-{index}"),
        },
    )
    .attribute(
        "data-audit-name",
        &match kind {
            Kind::Albums => format!("sl-album-name-{by_name}"),
            Kind::Artists => format!("sl-artist-name-{by_name}"),
            Kind::Folders => format!("sl-open-folder:{by_name}"),
        },
    )
    .attribute("data-collection-index", &index.to_string())
    .attribute(
        "data-collection-letter",
        &super::super::song_list::initial_letter_bucket(&item.title).to_string(),
    );
    let element_id = format!("collection-card-{kind:?}-{id}");
    let mut card = div()
        .id(element_id)
        .relative()
        .w_full()
        .min_w_0()
        .h(px(g.height))
        .flex()
        .flex_col()
        .role(Role::Button)
        .aria_label(format!("{}, {}", item.title, item.count))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            actions.dispatch(&action);
            cx.stop_propagation()
        })
        .when(shelf.is_none(), |d| d.child(css::Before));
    if let Some(shelf) = shelf {
        let pick = shelf_echo::Pick::new(
            id,
            item.title,
            item.artist,
            item.date.as_deref(),
            item.count,
            item.extra,
            item.cover.as_deref(),
        );
        return shelf.card(card, pick, index, g, focus, w, cx);
    }
    if kind == Kind::Albums {
        card = super::super::album_card::contents(card, super::super::album_card::Contents {
            title: item.title, artist: item.artist, date: item.date,
            count: Some(item.count), cover: item.cover, side: Some(g.cover),
            dark: ActiveThemeState::for_window(w, cx).is_some_and(|t| t.palette.is_dark),
        }, locale);
    } else {
        let (name, count, image, placeholder, icon) = if kind == Kind::Artists {
            (
                "artist-name",
                "artist-count",
                "artist-cover",
                "artist-cover-placeholder",
                twilight_theme::ThemeIconSlot::LibraryArtist,
            )
        } else {
            (
                "playlist-name",
                "playlist-count",
                "album-cover",
                "playlist-cover-placeholder",
                twilight_theme::ThemeIconSlot::LibraryFolder,
            )
        };
        let art = if let Some(url) = item.cover {
            let cover_size = g.cover;
            css::surface(
                img(twilight_ui::icons::resolve_image_source(&url))
                    .w_full()
                    .h(px(g.cover))
                    .object_fit(ObjectFit::Cover)
                    .cached_thumbnail(px(cover_size))
                    .with_fallback(move || {
                        css::surface(
                            div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(PlaceholderIcon { slot: icon }),
                            "div",
                            &[placeholder],
                        )
                        .h(px(cover_size))
                        .into_any_element()
                    }),
                "img",
                &[image],
            )
            .into_any_element()
        } else {
            css::surface(
                div()
                    .w_full()
                    .h(px(g.cover))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(PlaceholderIcon { slot: icon }),
                "div",
                &[placeholder],
            )
            .into_any_element()
        };
        card = card
            .child(art)
            .child(css::text("div", &[name], item.title))
            .child(css::text(
                "div",
                &[count],
                format!("{} {}", item.count, l(locale, "首", "tracks")),
            ));
    }
    css::interactive(card, semantic, focus)
}
#[derive(IntoElement)]
struct PlaceholderIcon {
    slot: twilight_theme::ThemeIconSlot,
}
impl RenderOnce for PlaceholderIcon {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let semantic = css::semantic("span", &["library-placeholder-icon"]);
        let style = current(w, cx).map(|c| c.compute(semantic.clone()));
        let size = style.as_ref().map(|s| s.font_px).unwrap_or(26.);
        let color = style
            .as_ref()
            .and_then(|s| s.properties.get("color"))
            .and_then(|c| twilight_ui::parse_css_color(c))
            .unwrap_or(w.text_style().color);
        css::node(
            div()
                .size(px(size))
                .flex()
                .items_center()
                .justify_center()
                .child(ThemeIcon::new(self.slot).size(px(size)).color(color)),
            semantic,
        )
    }
}
