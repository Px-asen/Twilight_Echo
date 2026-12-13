use super::{LocalPagesView, catalog_table, collection_grid::css, types::*};
use gpui::{prelude::*, *};
use std::{cell::Cell, collections::HashSet, rc::Rc};
use twilight_core::twilight_db::{pinyin, search::normalize_search_text};
use twilight_theme::{ThemeIconSlot, native_style::{ComputedStyle, Element as Node}};
use twilight_ui::{
    ActiveLocaleState, ActiveThemeState, BohrButton, BohrButtonSize, BohrButtonVariant,
    BohrInput, BohrSelect, SelectOption, ThemeIcon, UiLocale, l,
    native_style_scope::{current, scope},
};

mod mosaic;
use mosaic::Mosaic;

#[derive(Clone)]
pub(super) struct Tile {
    pub(super) name: String,
    pub(super) count: usize,
    pub(super) added_at: i64,
    pub(super) cover: Option<String>,
    pub(super) cover_candidate: bool,
    pub(super) custom: bool,
}

fn assign_covers(items: &mut [Tile], tracks: &[Option<String>], collections: &[String]) {
    let mut used_collections = HashSet::new();
    let mut next_track = 0;
    let mut recycle = 0;
    for item in items {
        if item.cover.as_ref().is_some_and(|cover| used_collections.insert(cover.clone())) {
            continue;
        }
        if let Some(cover) = tracks.get(next_track) {
            // Track candidates are keyed by track ID. Even a repeated or
            // missing image occupies its own slot, independently of URL keys
            // used by collection covers.
            next_track += 1;
            item.cover = cover.clone();
        } else if let Some(cover) = collections.iter().find(|value| !used_collections.contains(*value)) {
            used_collections.insert(cover.clone());
            item.cover = Some(cover.clone());
        } else if !tracks.is_empty() || !collections.is_empty() {
            let position = recycle % (tracks.len() + collections.len());
            recycle += 1;
            item.cover = if position < tracks.len() { tracks[position].clone() }
                else { Some(collections[position - tracks.len()].clone()) };
        } else {
            continue;
        }
        item.cover_candidate = true;
    }
}

#[cfg(test)]
mod cover_tests {
    use super::{Tile, assign_covers};

    #[test]
    fn genre_cover_assignment_separates_direct_urls_from_recent_track_slots() {
        let mut tiles = [Some("a"), Some("a"), None, None, Some("b"), None, None, None, None]
            .map(|cover| Tile {
                name: String::new(), count: 0, added_at: 0,
                cover: cover.map(str::to_owned), cover_candidate: cover.is_some(), custom: false,
            });
        let recent = [Some("a".into()), None, Some("a".into())];
        let collections = ["a".into(), "b".into(), "c".into()];
        assign_covers(&mut tiles, &recent, &collections);
        assert_eq!(tiles.each_ref().map(|tile| tile.cover.as_deref()),
            [Some("a"), Some("a"), None, Some("a"), Some("b"), Some("c"), Some("a"), None, Some("a")]);
        assert!(tiles.iter().all(|tile| tile.cover_candidate));
    }
}

impl LocalPagesView {
    fn genre_tiles(&self) -> Vec<Tile> {
        self.genre_tiles_matching(&normalize_search_text(&self.model.search_query))
    }

    /// The genre tiles whose names contain the normalized `query`, sorted and given covers.
    pub(super) fn genre_tiles_matching(&self, query: &str) -> Vec<Tile> {
        let mut known = HashSet::new();
        let mut collections = Vec::new();
        let mut collection_keys = HashSet::new();
        let mut items = Vec::new();
        // The source removes duplicate visible labels after its DB sort.
        let mut visible: Vec<_> = self.model.genres.iter().collect();
        visible.sort_by(|a, b| {
            b.track_count.cmp(&a.track_count)
                .then_with(|| pinyin::compare_zh_lexical(&a.name, &b.name))
        });
        for genre in visible {
            if let Some(cover) = &genre.cover_url && collection_keys.insert(cover.clone()) {
                collections.push(cover.clone());
            }
            if known.insert(genre.name.to_lowercase())
                && normalize_search_text(&genre.name).contains(query)
            {
                items.push(Tile { name: genre.name.clone(), count: genre.track_count,
                    added_at: genre.added_at, cover: genre.cover_url.clone(),
                    cover_candidate: genre.cover_url.is_some(), custom: false });
            }
        }
        for name in &self.custom_genres {
            if known.insert(name.to_lowercase()) && normalize_search_text(name).contains(query) {
                items.push(Tile { name: name.clone(), count: 0, added_at: i64::MAX,
                    cover: None, cover_candidate: false, custom: true });
            }
        }
        items.sort_by(|a, b| match self.model.genre_sort {
            GenreSort::Count => (!b.custom && b.name != "未知流派")
                .cmp(&(!a.custom && a.name != "未知流派"))
                .then_with(|| b.count.cmp(&a.count)),
            GenreSort::NameAsc => pinyin::compare_zh_numeric(&a.name, &b.name),
            GenreSort::NameDesc => pinyin::compare_zh_numeric(&b.name, &a.name),
            GenreSort::AddedNewest => b.added_at.cmp(&a.added_at).then_with(|| {
                if a.custom || b.custom { std::cmp::Ordering::Equal }
                else { pinyin::compare_zh_lexical(&a.name, &b.name) }
            }),
        });
        assign_covers(&mut items, &self.model.genre_cover_pool, &collections);
        items
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_genre_bento(
        &self,
        dark: bool,
        border_subtle: Rgba,
        _card_bg: Rgba,
        pill_bg: Rgba,
        muted: Rgba,
        search_focus: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = ActiveThemeState::for_window(window, cx).cloned().unwrap_or_default();
        let scroll = self.genre_scroll.clone();
        let observed = scroll.clone();
        let overflow = window.use_keyed_state("genre-page-scroll-overflow", cx, |_, _| true);
        let body = GenreBody { page: cx.entity().downgrade(), search_focus, dark,
            border_subtle, pill_bg, muted, gutter: if *overflow.read(cx) { 10. } else { 0. } };
        let pad = (window.viewport_size().width.as_f32() * 0.04).min(64.);
        let base_white = theme.tone == twilight_theme::ThemeTone::PureWhite
            && theme.workshop_runtime.is_some()
            && !theme.window_transparency.enabled;
        let mut classes = vec!["song-list", "genre-library", "te-auto-scrollbar"];
        if self.model.active_track_id.is_some() { classes.push("has-player"); }
        let mut page = scope(div().id("lp-genres-scroll").size_full().relative()
            .track_scroll(&scroll).overflow_y_scroll().overflow_x_hidden().scrollbar_width(px(0.))
            .px(px(pad)).pt(px(68.)).pb(px(132.))
            .when_some(super::collection_grid::page_background(&theme), |d, bg| d.bg(bg))
            .child(body).child(canvas(move |_, w, cx| {
                let next = observed.max_offset().y > px(0.01);
                if next != *overflow.read(cx) { overflow.update(cx, |v, _| *v = next); w.request_layout_retry(); }
            }, |_, _, _, _| {}).absolute().size_0()),
            css::semantic("div", &classes))
            .css_baseline("container-name", "te-song-list")
            .css_baseline("container-type", "inline-size")
            .resolve_style(move |page, s, w, _| {
                // SongList owns caption clearance in the regular shell.
                let mut page = super::collection_grid::retain_white_workshop_fill(
                    css::extra(page, s, w), s, base_white);
                // A subpixel gutter affects the aspect ratio of every row in
                // the single-column mosaic. Round the final card edges, not
                // the page padding that determines their layout width.
                page.style().preserve_fractional_padding = Some(true);
                if s.is_none_or(|s| s.authored_property("padding-top").is_none()) {
                    page = page.pt(px(68.));
                }
                page
            })
            .observe_bounds(|bounds,w,cx| twilight_ui::audit::record(
                format!("window:{:?}:genre-viewport", w.window_handle().window_id()), vec![bounds], cx));
        if current(window, cx).is_none() { page = page.document(css::document(&theme)); }
        div().relative().size_full().child(page).child(div().absolute().right_0().top_0().bottom_0().w(px(10.))
            .child(twilight_ui::OverlayScrollbar::from_scroll_handle("genre-page-scrollbar", &scroll)
                .near(scroll.bounds().contains(&window.mouse_position())
                    && window.mouse_position().x > scroll.bounds().right() - px(18.))))
            .into_any_element()
    }

    pub(super) fn genre_workspace_panel(&self, dark: bool, border_subtle: Rgba, pill_bg: Rgba, muted: Rgba, locale: UiLocale) -> AnyElement {
        let curation = &self.model.curation;
        let accent_bg = if dark { rgba(0x2563eb2c) } else { rgba(0x2563eb18) };
        let accent_border = if dark { rgba(0x60a5fa55) } else { rgba(0x2563eb48) };
        let mut workspace_panel = div().w_full().flex().flex_col().gap(px(14.));
        if curation.genre_workspace_open {
            if let Some(panel)=&self.genre_browser{workspace_panel=workspace_panel.child(panel.clone());}
            if let Some(panel) = &self.genre_workspace {
                workspace_panel = workspace_panel.child(panel.clone());
            }
            if curation.genre_override_target_id.is_some() {
                // 3. Evidence & Manual Override inspector
                let mut override_box = div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .pt(px(6.0))
                    .border_t_1()
                    .border_color(border_subtle)
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if curation.genre_override_target_title.is_empty() {
                                l(
                                    locale,
                                    "单曲/专辑流派证据与人工覆写",
                                    "Track/Album Genre Evidence & Manual Override",
                                )
                                .to_string()
                            } else if locale.is_en() {
                                format!(
                                    "Genre Evidence & Override · {}",
                                    curation.genre_override_target_title
                                )
                            } else {
                                format!(
                                    "流派证据与人工覆写 · {}",
                                    curation.genre_override_target_title
                                )
                            }),
                    );

                if !curation.genre_override_evidence.is_empty() {
                    let mut ev_row = div().flex().flex_row().flex_wrap().gap(px(6.0));
                    for (origin, provider, raw_val) in &curation.genre_override_evidence {
                        ev_row = ev_row.child(
                            div()
                                .px(px(8.0))
                                .py(px(2.5))
                                .rounded_full()
                                .bg(pill_bg)
                                .border_1()
                                .border_color(border_subtle)
                                .text_size(px(10.5))
                                .text_color(muted)
                                .child(format!("[{origin}/{provider}] {raw_val}")),
                        );
                    }
                    override_box = override_box.child(ev_row);
                } else {
                    override_box = override_box.child(
                        div()
                            .text_size(px(11.0))
                            .text_color(muted)
                            .child(l(
                                locale,
                                "点击上方「证据与人工覆写」检查曲目来源标签并覆写归属流派。",
                                "Click \"Evidence & Override\" above to inspect source tags and override genre assignment.",
                            )),
                    );
                }

                if !curation.genre_nodes.is_empty() {
                    let mut pills = div().flex().flex_row().flex_wrap().gap(px(6.0));
                    for (idx, node) in curation.genre_nodes.iter().take(24).enumerate() {
                        let chosen = curation.genre_override_selected_ids.contains(&node.id);
                        let audit_id = format!("genre-override-pill-{idx}");
                        let gid = node.id.clone();
                        let act_tog = self.actions.clone();
                        pills = pills.child(
                            div()
                                .on_children_prepainted(move |bounds, _, cx| {
                                    twilight_ui::audit::record(audit_id.clone(), bounds, cx);
                                })
                                .id(SharedString::from(format!("genre-override-pill-{idx}")))
                                .px(px(9.0))
                                .py(px(3.0))
                                .rounded_full()
                                .bg(if chosen { accent_bg } else { pill_bg })
                                .border_1()
                                .border_color(if chosen { accent_border } else { border_subtle })
                                .text_size(px(11.0))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                    act_tog.dispatch(&LocalPagesAction::Curation(
                                        CurationAction::GenreToggleOverrideGenre(gid.clone()),
                                    ));
                                })
                                .child(if chosen {
                                    format!("✓ {}", node.name)
                                } else {
                                    node.name.clone()
                                }),
                        );
                    }
                    override_box = override_box.child(pills);
                }
                let clear = self.actions.clone();
                override_box = override_box.child(
                    BohrButton::new("genre-restore-auto", l(locale, "恢复自动识别", "Restore Auto"))
                        .size(BohrButtonSize::Sm)
                        .disabled(!curation.genre_override_is_manual)
                        .on_click(move |_, _, _| {
                            clear.dispatch(&LocalPagesAction::Curation(
                                CurationAction::GenreClearOverride,
                            ))
                        }),
                );
                workspace_panel = workspace_panel.child(override_box);
            }
        }
        if let Some(err) = &curation.genre_error {
            workspace_panel =
                workspace_panel.child(div().text_color(rgb(0xca4c63)).child(err.clone()));
        }
        css::surface(workspace_panel, "div", &["genre-workspace-drawer"]).into_any_element()
    }
    pub(super) fn render_genre_detail_bar(&self, locale: UiLocale) -> AnyElement {
        let mut row = div().flex().flex_row().flex_wrap().gap(px(8.0));
        let back = self.actions.clone();
        row = row.child(
            BohrButton::new("genre-back", l(locale, "全部流派", "All Genres")).on_click(
                move |_, _, _| {
                    back.dispatch(&LocalPagesAction::SetDetailSection(
                        LibraryDetailSection::GenreBrowse,
                    ));
                },
            ),
        );
        for g in &self.model.genres {
            let gname = g.name.clone();
            let act_g = self.actions.clone();
            row = row.child(
                BohrButton::new(
                    format!("genre-{}", g.name),
                    format!("{} ({})", g.name, g.track_count),
                )
                .size(BohrButtonSize::Sm)
                .variant(BohrButtonVariant::Secondary)
                .on_click(move |_ev, _w, _cx| {
                    act_g.dispatch(&LocalPagesAction::SelectGenre(gname.clone()));
                }),
            );
        }
        row.into_any_element()
    }
}

#[derive(IntoElement)]
struct GenreBody {
    page: WeakEntity<LocalPagesView>,
    search_focus: FocusHandle,
    dark: bool,
    border_subtle: Rgba,
    pill_bg: Rgba,
    muted: Rgba,
    gutter: f32,
}

impl RenderOnce for GenreBody {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let measured = current(w, cx).and_then(|c| c.current_style().content_size)
            .map(|s| s.width)
            .unwrap_or_else(|| (w.viewport_size().width.as_f32() * 0.92 - 18.).max(1.));
        self.page.update(cx, |v, cx| {
            let locale = ActiveLocaleState::current(cx);
            let tiles = v.genre_tiles();
            if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
                cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("genre-card-order".into(),
                    serde_json::to_string(&tiles.iter().map(|t| &t.name).collect::<Vec<_>>())
                        .expect("genre labels are serializable"));
            }
            let query = normalize_search_text(&v.model.search_query);
            let header = v.genre_header(self.search_focus, measured <= 820., locale, w, cx);
            // The overlay scrollbar reduces child layout width, while cqi
            // measures the containing scrollport before the gutter.
            let main = div().w_full().min_w_0().pr(px(self.gutter)).flex().flex_col().child(header)
                .when(v.genre_custom_open, |d| d.child(v.genre_add_form(&tiles, locale, w, cx)))
                .when(v.model.curation.genre_workspace_open || v.model.curation.genre_error.is_some(),
                    |d| d.child(v.genre_workspace_panel(self.dark, self.border_subtle, self.pill_bg, self.muted, locale)))
                .child(if tiles.is_empty() {
                    let (title, hint) = if query.is_empty() {
                        (l(locale, "暂无流派", "No genres yet"), l(locale, "导入带流派标签的音乐，或点击右上角「新建流派」自行添加", "Import tracks with genre tags or create a genre above."))
                    } else {
                        (l(locale, "没有符合搜索条件的内容", "No matching results"), l(locale, "请清除搜索内容后重试", "Clear the search and try again."))
                    };
                    css::surface(div().w_full().flex().flex_col().items_center()
                        .child(css::text("p", &["empty-text"], title))
                        .child(css::text("p", &["empty-hint"], hint)), "div", &["empty-state"]).into_any_element()
                } else {
                    css::surface(div().w_full().child(Mosaic {
                        tiles, actions: v.actions.clone(), locale, width: measured,
                        busy: v.genre_custom_busy,
                    }), "div", &["collection-grid-layout"]).into_any_element()
                });
            css::surface(main, "div", &["grid-view"]).into_any_element()
        }).unwrap_or_else(|_| div().into_any_element())
    }
}

fn button(
    id: impl Into<String>, action: LocalPagesAction, classes: &[&str], bus: &LocalPagesActions,
    disabled: bool, aria: Option<&str>, expanded: Option<bool>, children: impl IntoElement,
    w: &mut Window, cx: &mut App,
) -> AnyElement {
    let id = id.into();
    let focus = w.use_keyed_state(format!("genre-focus-{id}"), cx, |_, cx| cx.focus_handle()).read(cx).clone();
    let mut semantic = css::semantic("button", classes).attribute("type", "button");
    semantic.state.disabled = disabled;
    let control = if disabled { div().id(id).cursor_not_allowed() }
        else { catalog_table::control(id, action, bus) };
    let control = control.role(Role::Button).flex().items_center().justify_center()
        .when_some(aria, |d, label| d.aria_label(label.to_owned()))
        .when_some(expanded, |d, expanded| d.aria_expanded(expanded)).child(children);
    css::interactive(control, semantic, focus)
}

pub(super) fn genre_sort_label(sort: GenreSort, locale: UiLocale) -> &'static str {
    match sort {
        GenreSort::Count => l(locale, "按歌曲数量", "By Track Count"),
        GenreSort::NameAsc => l(locale, "按名称 A-Z", "Name A–Z"),
        GenreSort::NameDesc => l(locale, "按名称 Z-A", "Name Z–A"),
        GenreSort::AddedNewest => l(locale, "按最近添加", "Recently Added"),
    }
}

impl LocalPagesView {
    fn genre_header(
        &self, search_focus: FocusHandle, narrow: bool, locale: UiLocale, w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ActiveThemeState::for_window(w, cx).cloned().unwrap_or_default().palette;
        let menus = w.use_keyed_state("genre-sort-menu", cx, |_, _| false);
        let open = *menus.read(cx);
        let toggle = menus.clone();
        let close = menus.clone();
        let actions = self.actions.clone();
        let sort = BohrSelect::new("genre-sort", self.model.genre_sort.key(), GenreSort::ALL.into_iter()
            .map(|s| SelectOption::new(s.key(), genre_sort_label(s, locale))).collect())
            .css_semantic(css::semantic("select", &[]))
            .css_full_style().inline_metrics(26., 15.)
            .w(px(if locale.is_en() { 136. } else { 115. }))
            .accessible_label(l(locale, "流派排序方式", "Genre sort order")).open(open)
            .on_toggle(move |open, w, cx| { toggle.update(cx, |v, _| *v = open); w.refresh(); })
            .on_menu_outside(move |_, w, cx| { close.update(cx, |v, _| *v = false); w.refresh(); })
            .on_select(move |id, w, cx| {
                if let Some(sort) = GenreSort::ALL.into_iter().find(|s| s.key() == id.as_ref()) {
                    actions.dispatch(&LocalPagesAction::SetGenreSort(sort));
                }
                menus.update(cx, |v, _| *v = false);
                w.refresh();
            });
        let title = css::surface(
            div().child(serif_text("h2", "song-list-title", l(locale, "流派", "Genres").to_owned())),
            "div", &["title-line"]);
        let title = css::surface(div().flex_1().min_w_0().flex().flex_col().items_start()
            .child(title).child(css::surface(div().child(sort), "label", &["genre-sort-control"])),
            "div", &["title-group"]);
        let new = button("genres-new-btn", LocalPagesAction::Curation(CurationAction::GenreCustomToggle),
            if self.genre_custom_open { &["genre-add-trigger", "active"] } else { &["genre-add-trigger"] },
            &self.actions, false, None, Some(self.genre_custom_open), div().flex().items_center().gap(px(6.))
                .child(twilight_ui::icons::prime_icon("plus", px(14.), palette.fg_muted))
                .child(l(locale, "新建流派", "New Genre")), w, cx);
        let opened = self.model.curation.genre_workspace_open;
        let workspace = button("genre-workspace-hierarchy", LocalPagesAction::Curation(CurationAction::GenreToggleWorkspace),
            if opened { &["genre-workspace-toggle", "active"] } else { &["genre-workspace-toggle"] },
            &self.actions, false, None, Some(opened), div().flex().items_center().gap(px(6.))
                .child(twilight_ui::icons::prime_icon("sitemap", px(14.), palette.fg_muted))
                .child(l(locale, "流派层级与整理", "Genre Hierarchy")), w, cx);
        let filter = self.actions.clone();
        let focus = search_focus.clone();
        let clear_label = l(locale, "清除搜索", "Clear search");
        let clear = (!self.model.search_query.is_empty()).then(|| {
            button("genre-search-clear", LocalPagesAction::SetSearchQuery(String::new()), &["search-clear"],
                &self.actions, false, Some(clear_label), None,
                ThemeIcon::new(ThemeIconSlot::LibraryClear).size(px(12.)).color(palette.fg_muted), w, cx)
        });
        let search = css::surface(div().relative().flex().items_center().h(px(34.)).w(px(200.)).min_w(px(170.))
            .child(css::surface(div().flex_shrink_0().child(ThemeIcon::new(ThemeIconSlot::LibrarySearch)
                .size(px(14.)).color(palette.fg_muted)), "i", &["search-icon"]))
            .child(BohrInput::new("genre-search", self.model.search_query.clone())
                .placeholder(l(locale, "搜索流派", "Search genres")).font_size(13.).h(px(32.))
                .bg(transparent_black()).border_0().py_0().px(px(2.)).flex_1().min_w_0()
                .css_semantic(css::semantic("input", &["search-input"]).attribute("type", "text"))
                .css_full_style().track_focus(search_focus)
                .on_change(move |q, _, _| filter.dispatch(&LocalPagesAction::SetSearchQuery(q))))
            .children(clear), "div", &["search-box"])
            .observe_bounds(|b, _, cx| twilight_ui::audit::record("genre-search-input".into(), vec![b], cx))
            .prepare(move |e, n, w, _| { if focus.is_focused(w) { n.classes.push("focused".into()); } e });
        let header_right = css::surface(div().flex().flex_wrap().flex_shrink_0().max_w_full().items_center()
            .when(narrow, |d| d.w_full())
            .child(css::surface(div().child(new).child(workspace), "div", &["genre-view-controls"]))
            .child(search), "div", &["header-right"]);
        css::surface(div().w_full().min_w_0().flex().items_start()
            .when(narrow, |d| d.flex_col()).child(title).child(header_right),
            "div", &["song-list-header"]).into_any_element()
    }

    fn genre_add_form(
        &self, tiles: &[Tile], locale: UiLocale, w: &mut Window, cx: &mut Context<Self>,
    ) -> AnyElement {
        let input = self.actions.clone();
        let submit = self.actions.clone();
        let cancel = self.actions.clone();
        let disabled = self.genre_custom_busy || self.genre_custom_draft.trim().is_empty();
        let focus = w.use_keyed_state("genre-custom-focus", cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let box_input = div().w(px(260.)).flex_1().min_w(px(100.)).on_children_prepainted(|b, _, cx|
            twilight_ui::audit::record("genre-custom-input".into(), b, cx))
            .child(BohrInput::new("genre-custom", self.genre_custom_draft.clone())
                .w_full().font_size(13.).css_semantic(css::semantic("input", &["genre-add-input"]))
                .css_full_style().track_focus(focus)
                .placeholder(l(locale, "输入新流派名称（例如：Pop/Rock、Jazz、ACG）…",
                    "Enter a genre name (e.g. Pop/Rock, Jazz, ACG)…"))
                .on_change(move |v, _, _| input.dispatch(&LocalPagesAction::Curation(CurationAction::GenreCustomDraft(v))))
                .on_submit(move |_, _, _| {
                    if !disabled { submit.dispatch(&LocalPagesAction::Curation(CurationAction::GenreCustomAdd(None))); }
                })
                .on_cancel(move |_, _| cancel.dispatch(&LocalPagesAction::Curation(CurationAction::GenreCustomToggle))));
        let add = button("genre-custom-add", LocalPagesAction::Curation(CurationAction::GenreCustomAdd(None)),
            &["genre-add-submit"], &self.actions, disabled, None, None, l(locale, "添加流派", "Add Genre"), w, cx);
        let cancel = button("genre-custom-close", LocalPagesAction::Curation(CurationAction::GenreCustomToggle),
            &["genre-add-cancel"], &self.actions, false, None, None, l(locale, "收起", "Collapse"), w, cx);
        let form = css::surface(div().child(box_input).child(add).child(cancel), "div", &["genre-add-form"]);
        let suggestions = ["Pop/Rock", "Electronic", "Jazz", "Classical", "R&B",
            "Hip-Hop/Rap", "Soundtrack", "Folk", "Ambient"].into_iter()
            .filter(|n| !tiles.iter().any(|item| item.name.eq_ignore_ascii_case(n)))
            .map(|n| button(format!("genre-quick-{n}"), LocalPagesAction::Curation(CurationAction::GenreCustomAdd(Some(n.into()))),
                &["genre-quick-chip"], &self.actions, self.genre_custom_busy, None, None, format!("+ {n}"), w, cx))
            .collect::<Vec<_>>();
        css::surface(div().id("genre-add-bar").w_full().role(Role::Group).aria_label(l(locale, "添加新流派", "Add a genre"))
            .child(form).when(!suggestions.is_empty(), |d| d.child(css::surface(
                div().child(css::text("span", &["genre-quick-label"], l(locale, "快速添加：", "Quick Add:")))
                    .children(suggestions), "div", &["genre-quick-suggestions"]))),
            "div", &["genre-add-bar"]).into_any_element()
    }
}

fn serif_text(tag: &str, class: &str, value: String) -> impl IntoElement {
    // DirectWrite's fallback for a known Latin font otherwise takes the
    // default Windows UI sans font for Han glyphs, unlike Chromium's explicit
    // Song-family fallback. Preserve real Georgia for the Latin captions.
    let han = value.chars().any(|ch| matches!(ch as u32, 0x3400..=0x9fff | 0xf900..=0xfaff));
    let mut shape = div().min_w_0().line_clamp(2).child(value);
    if class == "genre-card-title" { shape = shape.w_full().text_center(); }
    let pose = Rc::new(Cell::new(super::home_shelves_css::Pose::default()));
    let resolved = pose.clone();
    let text = css::node(shape, css::semantic(tag, &[class]))
        .resolve_style(move |e, style, w, _| {
            let e = css::extra(e, style, w);
            if let Some(s) = style
                && let Some(value) = s.properties.get("transform")
                    .and_then(|v| super::home_shelves_css::transform(v, s.font_px, w))
            { resolved.set(value); }
            let native_serif = style.and_then(|s| s.properties.get("font-family"))
                .is_none_or(|v| v.starts_with("Georgia"));
            e.when(native_serif, |d| d.font_family(if han { "SimSun" } else { "Georgia" }))
        });
    super::home_shelves_css::Painted { child: text.into_any_element(), pose }
}
