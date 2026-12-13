//! Album detail uses its canonical library member query and the same row handlers as the main table.
use super::*;
use gpui::prelude::*;
use gpui::{
    AnyElement, Context, Div, FontWeight, Hsla, Stateful, Window, div, px, rgb,
    rgba,
};
use twilight_theme::ThemeIconSlot;
use twilight_ui::{
    ActiveLocaleState, ActiveThemeState, BohrInput, UiLocale,
    icons::prime_icon, l,
};

#[derive(Clone, Copy)]
struct Colors {
    text: Hsla,
    sub: Hsla,
    muted: Hsla,
    line: Hsla,
    soft: Hsla,
    accent: Hsla,
    dark: bool,
}
impl Colors {
    fn new(dark: bool, cx: &Context<LocalPagesView>) -> Self {
        let p = &cx.global::<ActiveThemeState>().palette;
        Self {
            text: if dark { rgb(0xf7f7f2) } else { rgb(0x191919) }.into(),
            sub: if dark { rgb(0xd8d8d8) } else { rgb(0x444444) }.into(),
            muted: if dark { rgb(0x9b9b9b) } else { rgb(0x666666) }.into(),
            line: p.card_border,
            soft: p.subtle_bg,
            accent: p.primary,
            dark,
        }
    }
}

fn button(
    id: &'static str,
    enabled: bool,
    action: LocalPagesAction,
    bus: &LocalPagesActions,
    window: &mut Window,
    cx: &mut Context<LocalPagesView>,
) -> Stateful<Div> {
    let button = div()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(id.to_string(), b, cx))
        .id(id)
        .flex()
        .items_center()
        .justify_center();
    if !enabled {
        return button.opacity(0.44);
    }
    let key_bus = bus.clone();
    let key_action = action.clone();
    let bus = bus.clone();
    let fh = window
        .use_keyed_state(format!("{id}-kbd"), cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone();
    button
        .track_focus(&fh)
        .tab_stop(true)
        .cursor_pointer()
        .focus_visible(|s| s.border_2().border_color(rgb(0x818cf8)))
        .on_key_down(move |e, _, cx| {
            if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                key_bus.dispatch(&key_action);
                cx.stop_propagation();
            }
        })
        .on_click(move |_, _, _| bus.dispatch(&action))
}
use crate::album_rating::{concise_album_with_genres_for, credit_line, duration_label_for};
use twilight_core::twilight_db::album_browse::metadata::date_label;
#[path = "album_detail_header.rs"]
mod header;
#[path = "album_detail_page.rs"]
mod page;
pub(super) use page::{render, width as content_width};

fn album_genres(view:&LocalPagesView, album:&AlbumSummaryItem)->Vec<String> {
    if let Some(sample)=album_sample(view) {
        let separators=view.model.album_detail_facts.as_ref().map(|f|f.genre_separators.as_str()).unwrap_or("");
        return twilight_core::twilight_db::library::collect_album_genres(album.genre.as_deref(),sample.genres.iter().map(String::as_str),separators);
    }
    view.model.album_detail_facts.as_ref().map(|f|f.genres.clone()).unwrap_or_else(||
        album.genre.as_deref().map(twilight_core::twilight_db::identity::split_genre_values)
            .unwrap_or_default().into_iter().filter(|g|g!="未知").take(6).collect())
}
fn album_sample(view: &LocalPagesView) -> Option<LibrarySampleWindow> {
    view.row_cache.sample().or_else(|| {
        let sample = view.library_rows.as_ref()?.sample.as_ref()?.try_lock().ok()?;
        (!sample.range.is_empty()).then(|| sample.clone())
    })
}

#[derive(Default)]
struct PanelState {
    trigger: Option<gpui::Bounds<Pixels>>,
    bounds: Option<gpui::Bounds<Pixels>>,
    open: bool,
    select: Option<&'static str>,
}
pub(crate) fn catalog_filters(view:&LocalPagesView, dark:bool, window:&mut Window, cx:&mut Context<LocalPagesView>)->AnyElement {
    view_filters(view,None,Colors::new(dark,cx),window,cx)
}
/// The album's filter menu, for the Echo album page.
pub(super) fn echo_filters(view:&LocalPagesView, album:&str, dark:bool, window:&mut Window, cx:&mut Context<LocalPagesView>)->AnyElement {
    view_filters(view,Some(album),Colors::new(dark,cx),window,cx)
}
pub(super) fn genres_of(view:&LocalPagesView, album:&AlbumSummaryItem)->Vec<String> {
    album_genres(view,album)
}
pub(super) fn sample_of(view:&LocalPagesView)->Option<LibrarySampleWindow> {
    album_sample(view)
}
fn album_sort_label(
    sort: twilight_core::twilight_db::album_view::AlbumSort,
    locale: UiLocale,
) -> &'static str {
    use twilight_core::twilight_db::album_view::AlbumSort;
    match sort {
        AlbumSort::Playlist => l(locale, "歌单顺序", "Playlist order"),
        AlbumSort::Title => l(locale, "标题", "Title"),
        AlbumSort::Artist => l(locale, "歌手", "Artist"),
        AlbumSort::Album => l(locale, "专辑", "Album"),
        AlbumSort::TrackNumber => l(locale, "曲目号", "Track #"),
        AlbumSort::Duration => l(locale, "时长", "Duration"),
        AlbumSort::Format => l(locale, "格式", "Format"),
        AlbumSort::SampleRate => l(locale, "采样率", "Sample rate"),
        AlbumSort::AddedAt => l(locale, "加入时间", "Date added"),
        AlbumSort::LastPlayed => l(locale, "最近播放", "Last played"),
    }
}
fn view_filters(
    view: &LocalPagesView,
    album: Option<&str>,
    p: Colors,
    window: &mut Window,
    cx: &mut Context<LocalPagesView>,
) -> AnyElement {
    use gpui::{Anchor, anchored, deferred};
    use twilight_core::twilight_db::{album_view::AlbumSort, library::SortDirection};
    use twilight_ui::{BohrSelect, SelectOption};
    let locale = ActiveLocaleState::current(cx);
    let manual=view.model.detail_section==LibraryDetailSection::PlaylistDetail && view.model.selected_playlist.as_ref().is_some_and(|p|!p.is_aggregate && p.external_source_label.is_none());
    let catalog=album.is_none()&&!manual;
    let catalog_theme=ActiveThemeState::for_window(window,cx).cloned().unwrap_or_default();
    let catalog_ink=catalog_theme.tokens.color("color.neutral.700");
    let target=move |album:Option<String>,action|if manual {LocalPagesAction::SetManualView(action)}else{match album {
        Some(id)=>LocalPagesAction::SetAlbumView(id,action),None=>LocalPagesAction::SetCatalogView(action)
    }};
    let state = window.use_keyed_state(format!("track-filter-open-{album:?}"), cx, |_, _| {
        PanelState::default()
    });
    let open = state.read(cx).open;
    let dropdown = state.read(cx).select;
    let cur = if manual {&view.model.manual_view}else if album.is_some(){&view.model.album_view}else if view.model.curation.active_folder.is_some(){&view.model.curation.folder_view}else{&view.model.catalog_view};
    let n = cur.filters.count();
    let trigger = state.clone();
    let esc = state.clone();
    let tap = state.clone();
    let fh = window
        .use_keyed_state("sl-filter-focus", cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone();
    let trigger_measure = state.clone();
    let mut root = div()
        .on_children_prepainted(move |b, _, cx| {
            trigger_measure.update(cx, |s, _| s.trigger = b.first().copied())
        })
        .id("album-filter-wrapper")
        .flex()
        .flex_col()
        .items_end()
        .relative()
        .on_key_down(move |e, w, cx| {
            if e.keystroke.key == "escape" {
                esc.update(cx, |s, _| *s = PanelState::default());
                w.refresh();
                cx.stop_propagation();
            }
        })
        .child({
            let raw=div()
                .on_children_prepainted(|b, _, cx| {
                    twilight_ui::audit::record("sl-album-filter".into(), b, cx)
                })
                .id("sl-album-filter")
                .track_focus(&fh)
                .tab_stop(true)
                .on_key_down(move |e, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                        tap.update(cx, |s, _| {
                            s.open = !open;
                            s.select = None
                        });
                        w.refresh();
                        cx.stop_propagation();
                    }
                })
                .on_click(move |_, w, cx| {
                    trigger.update(cx, |s, _| {
                        s.open = !open;
                        s.select = None
                    });
                    w.refresh();
                })
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(7.))
                .h(px(36.))
                .px(px(13.))
                .rounded(px(9.))
                .when(manual,|d|d.rounded_full().px(px(15.)))
                .when(catalog,|d|d.rounded_full().px(px(15.)))
                .when(album.is_some(),|d|d.rounded(px(8.)))
                .border_1()
                .border_color(if open || n > 0 {
                    p.accent.opacity(0.35)
                } else {
                    p.line
                })
                .bg(if open || n > 0 {
                    p.accent.opacity(0.08)
                } else {
                    p.soft
                })
                .when(catalog,|d|d.bg(if open||n>0{p.accent.opacity(0.08)}else if p.dark{rgba(0xffffff0d).into()}else{catalog_theme.palette.card_bg})
                    .border_color(if open||n>0{p.accent.opacity(0.28)}else if p.dark{rgba(0xffffff1a).into()}else{catalog_theme.tokens.color("color.neutral.500").opacity(0.22)}))
                .when(album.is_some()&&!open&&n==0,|d|d.bg(gpui::transparent_black()))
                .text_size(px(13.))
                .when(manual||catalog,|d|d.text_size(px(12.5)))
                .when(album.is_some(),|d|d.text_size(px(12.)))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if open || n > 0 { p.accent } else if catalog{catalog_ink}else{p.sub})
                .child(if album.is_some(){
                    twilight_ui::ThemeIcon::new(ThemeIconSlot::LibraryFilter).size(px(12.))
                        .color(if open||n>0{p.accent}else{p.sub}).into_any_element()
                }else{prime_icon("filter",px(14.),if open||n>0{p.accent}else if catalog{catalog_ink}else{p.sub})})
                .child(l(locale, "筛选器", "Filters"))
                .when(n > 0, |s| {
                    s.child(
                        div()
                            .h(px(18.))
                            .min_w(px(18.))
                            .rounded_full()
                            .text_center()
                            .bg(p.accent)
                            .text_color(Hsla::white())
                            .child(n.to_string()),
                    )
                })
                .child(prime_icon("chevron-down", px(10.), if catalog{catalog_ink}else{p.sub}));
            if album.is_some(){super::library_css::interactive(raw,super::library_css::semantic("button",&["library-filter-trigger"]).attribute("aria-expanded",if open{"true"}else{"false"}),Some(fh)).into_any_element()}else{raw.into_any_element()}
        });
    if !open {
        return root.into_any_element();
    }
    let field_bg = if p.dark { rgb(0x1c1917) } else { rgb(0xffffff) };
    let label = |name: &'static str, el: AnyElement| {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(4.))
            .text_size(px(12.))
            .text_color(p.muted)
            .child(name)
            .child(el)
    };
    let row =
        |a: AnyElement, b: AnyElement| div().flex().items_center().gap(px(8.)).child(a).child(b);
    let change = |action: AlbumViewChange| target(album.map(str::to_owned), action);
    let select = |name: &'static str, idx: usize, opts: Vec<&'static str>, is_sort: bool| {
        let ss = state.clone();
        let outside = state.clone();
        let album_id = album.map(str::to_owned);
        let bus = view.actions.clone();
        BohrSelect::new(
            name,
            idx.to_string(),
            opts.into_iter()
                .enumerate()
                .map(|(i, t)| SelectOption::new(i.to_string(), t))
                .collect(),
        )
        .w_full()
        .open(dropdown == Some(name))
        .on_menu_outside(move |e, w, cx| {
            outside.update(cx, |s, _| {
                s.select = None;
                if s.bounds.is_none_or(|b| !b.contains(&e.position)) {
                    s.open = false;
                }
            });
            w.refresh();
        })
        .on_toggle(move |open, w, cx| {
            ss.update(cx, |s, _| s.select = open.then_some(name));
            w.refresh();
        })
        .on_select(move |v, _, _| {
            if let Ok(i) = v.parse::<usize>() {
                let patch = if is_sort {
                    AlbumViewChange::Sort(AlbumSort::ALL[i])
                } else {
                    AlbumViewChange::Direction(if i == 0 {
                        SortDirection::Asc
                    } else {
                        SortDirection::Desc
                    })
                };
                bus.dispatch(&target(album_id.clone(), patch));
            }
        })
        .into_any_element()
    };
    let select_sort = select(
        "album-filter-sort",
        AlbumSort::ALL
            .iter()
            .position(|k| *k == cur.sort_key)
            .unwrap(),
        AlbumSort::ALL
            .iter()
            .map(|k| album_sort_label(*k, locale))
            .collect(),
        true,
    );
    let select_dir = select(
        "album-filter-direction",
        (cur.sort_direction == SortDirection::Desc) as usize,
        vec![l(locale, "升序", "Ascending"), l(locale, "降序", "Descending")],
        false,
    );
    let mut toggle = |id, name, on, patch| {
        button(id, true, change(patch), &view.actions, window, cx)
            .h(px(32.))
            .flex_1()
            .px(px(8.))
            .gap(px(7.))
            .justify_start()
            .border_1()
            .border_color(p.line)
            .rounded(px(8.))
            .bg(field_bg)
            .child(
                div()
                    .size(px(13.))
                    .rounded(px(3.))
                    .border_1()
                    .border_color(if on { p.accent } else { p.muted })
                    .bg(if on { p.accent } else { p.soft })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(on, |s| s.child(prime_icon("check", px(9.), Hsla::white()))),
            )
            .child(name)
            .text_color(p.text)
            .text_size(px(12.))
            .into_any_element()
    };
    let lossless = toggle(
        "album-filter-lossless",
        l(locale, "无损", "Lossless"),
        cur.filters.lossless,
        AlbumViewChange::Lossless(!cur.filters.lossless),
    );
    let dsd = toggle(
        "album-filter-dsd",
        "DSD",
        cur.filters.dsd,
        AlbumViewChange::Dsd(!cur.filters.dsd),
    );
    let input = |key: &'static str, val: String, patch: fn(String) -> AlbumViewChange| {
        let bus = view.actions.clone();
        let album_id = album.map(str::to_owned);
        BohrInput::new(key, val)
            .w_full()
            .h(px(32.))
            .rounded(px(8.))
            .px(px(8.))
            .font_size(12.)
            .placeholder(l(locale, "全部", "All"))
            .bg(field_bg)
            .border_1()
            .border_color(p.line)
            .commit_on_blur()
            .on_submit(move |v, _, _| {
                bus.dispatch(&target(
                    album_id.clone(),
                    patch(v.into()),
                ))
            })
            .into_any_element()
    };
    // Prefer the original downward dropdown. Keep its scroll viewport clear of the
    // idle player; only flip when the header and first controls cannot fit below.
    let area = window.viewport_size().height.as_f32();
    let trigger = state.read(cx).trigger;
    let below = trigger.map_or(area - 96., |b| area - 88. - b.bottom().as_f32() - 8.);
    let above_space = trigger.map_or(0., |b| b.top().as_f32() - 44. - 8.);
    let above = below < 112. && above_space > below;
    let max_panel_height = (if above { above_space } else { below }).max(64.);
    let offset = if above {
        -trigger.map_or(0., |b| b.size.height.as_f32()) - 8.
    } else {
        8.
    };
    let outside = state.clone();
    let menu = div()
        .id("album-filter-panel")
        .occlude()
        .on_mouse_down_out(move |_, w, cx| {
            if outside.read(cx).select.is_none() {
                outside.update(cx, |s, _| s.open = false);
                w.refresh();
            }
        })
        .w(px(360.))
        .max_h(px(max_panel_height))
        .overflow_y_scroll()
        .rounded(px(14.))
        .border_1()
        .border_color(p.line)
        .bg(if p.dark { rgb(0x181818) } else { rgb(0xffffff) })
        .shadow_lg()
        .child(
            div()
                .p(px(12.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(px(13.))
                        .font_weight(FontWeight::BOLD)
                        .child(l(locale, "筛选器", "Filters"))
                        .child(
                            button(
                                "album-filter-reset",
                                cur.filters.count()>0 || *cur != if manual {twilight_core::twilight_db::album_view::AlbumViewState::playlist_default()}else if album.is_some(){ Default::default() }else{twilight_core::twilight_db::album_view::AlbumViewState::catalog_default()},
                                change(AlbumViewChange::Reset),
                                &view.actions,
                                window,
                                cx,
                            )
                            .text_size(px(12.))
                            .text_color(p.accent)
                            .child(l(locale, "重置", "Reset")),
                        ),
                )
                .child(row(
                    label(l(locale, "排序", "Sort by"), select_sort).into_any_element(),
                    label(l(locale, "顺序", "Order"), select_dir).into_any_element(),
                ))
                .child(row(lossless, dsd))
                .child(row(
                    label(
                        l(locale, "采样率", "Sample rate"),
                        input(
                            "album-filter-rate",
                            cur.filters
                                .sample_rate
                                .map_or_else(String::new, |v| v.to_string()),
                            AlbumViewChange::Rate,
                        ),
                    )
                    .into_any_element(),
                    label(
                        l(locale, "位深", "Bit depth"),
                        input(
                            "album-filter-depth",
                            cur.filters
                                .bit_depth
                                .map_or_else(String::new, |v| v.to_string()),
                            AlbumViewChange::Depth,
                        ),
                    )
                    .into_any_element(),
                ))
                .child(row(
                    label(
                        l(locale, "文件夹", "Folder"),
                        input(
                            "album-filter-folder",
                            cur.filters.folder.clone().unwrap_or_default(),
                            AlbumViewChange::Folder,
                        ),
                    )
                    .into_any_element(),
                    label(
                        l(locale, "来源", "Source"),
                        input(
                            "album-filter-provider",
                            cur.filters.provider.clone().unwrap_or_default(),
                            AlbumViewChange::Provider,
                        ),
                    )
                    .into_any_element(),
                )),
        );
    let measured = state.clone();
    let menu = div()
        .on_children_prepainted(move |b, _, cx| {
            measured.update(cx, |s, _| s.bounds = b.first().copied());
            twilight_ui::audit::record("album-filter-viewport".into(), b, cx);
        })
        .child(menu);
    root = root.child(
        div().size_0().child(
            deferred(
                anchored()
                    .anchor(if above {
                        Anchor::BottomRight
                    } else {
                        Anchor::TopRight
                    })
                    .offset(gpui::point(px(0.), px(offset)))
                    .snap_to_window_with_margin(px(8.))
                    .child(menu),
            )
            .with_priority(5),
        ),
    );
    root.into_any_element()
}

fn metadata_surface<E:gpui::Element+gpui::Styled>(element:E,tag:&str,classes:&[&str])->twilight_ui::native_style_scope::NativeStyleScope<E> {
    let audit=format!("album-box-{}",classes.first().copied().unwrap_or(tag));
    twilight_ui::native_style_scope::scope(element,twilight_theme::native_style::Element::new(tag,classes).attribute("data-v-te-entity-metadata",""))
        .observe_bounds(move|bounds,_,cx|twilight_ui::audit::record(audit.clone(),vec![bounds],cx))
}

fn album_overview(
    view: &LocalPagesView,
    album: &AlbumSummaryItem,
    summary: &str,
    p: Colors,
    column_width: f32,
    window: &mut Window,
    cx: &mut Context<LocalPagesView>,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let about_action = view.model.album_rating.as_ref().map(|r| {
        LocalPagesAction::AlbumRating(crate::album_rating::AlbumRatingAction {
            album_id: r.album_id.clone(),
            generation: r.generation,
            intent: crate::album_rating::AlbumRatingIntent::OpenOverview,
        })
    });
    let about_dialog = about_action.is_some();
    let about_bus = view.actions.clone();
    let expanded = window.use_keyed_state(
        format!("album-details-expanded-{}", album.id),
        cx,
        |_, _| false,
    );
    let show = !view.album_unmounted && *expanded.read(cx);
    let heading = metadata_surface(div()
        .text_size(px(13.))
        .line_height(px(15.34))
        .mb(px(8.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.text)
        .child(header::text("album-overview-heading-text",l(locale, "简介", "Overview"))),"h3",&["album-intro-heading"]);
    let rating = view
        .model
        .album_rating
        .as_ref()
        .filter(|rating| rating.album_id == album.id);
    let meta = view
        .model
        .album_metadata
        .as_ref()
        .filter(|p| p.current(rating))
        .and_then(|p| p.detail.as_ref());
    let mut left = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(heading);
    if let (Some(msg), Some(r)) = (&view.model.album_metadata_error, rating) {
        left = left
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(format!(
                        "{}{msg}",
                        l(locale, "资料读取失败：", "Failed to load metadata: ")
                    )),
            )
            .child(
                button(
                    "album-intro-retry",
                    true,
                    LocalPagesAction::AlbumRating(crate::album_rating::AlbumRatingAction {
                        album_id: r.album_id.clone(),
                        generation: r.generation,
                        intent: crate::album_rating::AlbumRatingIntent::MetadataRetry,
                    }),
                    &view.actions,
                    window,
                    cx,
                )
                .child(l(locale, "重试", "Retry")),
            );
    }
    let preview = view
        .model
        .album_metadata
        .as_ref()
        .filter(|p| p.current(rating));
    if let (Some(p), Some(r)) = (preview, rating)
        && p.subjects.total > 1
    {
        left = left.child(crate::album_rating::compact_subjects(
            r,
            p,
            &view.actions,
            window,
            cx,
        ));
    }
    if meta.is_some_and(|d| d.project_prose)
        && let Some(r) = rating
    {
        left = left.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.))
                .text_color(p.muted)
                .child(l(locale, "专辑作品简介", "Album work introduction"))
                .child(
                    button(
                        "album-intro-project",
                        true,
                        LocalPagesAction::AlbumRating(crate::album_rating::AlbumRatingAction {
                            album_id: r.album_id.clone(),
                            generation: r.generation,
                            intent: crate::album_rating::AlbumRatingIntent::PreviewProject,
                        }),
                        &view.actions,
                        window,
                        cx,
                    )
                    .child(l(locale, "查看作品资料", "View work details")),
                ),
        );
    }
    if let Some(prose) = meta.and_then(|d| d.introduction.as_ref()) {
        left = left.child(
            metadata_surface(div()
                .text_size(px(14.))
                .line_height(px(24.5))
                .mb(px(8.))
                .text_color(p.sub)
                .line_clamp(3)
                .child(header::text("album-introduction-text",prose.value.clone()).pre_line().line_clamp(3)),"p",&["metadata-introduction"]),
        );
        let mut credits = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(12.))
            .text_size(px(12.))
            .text_color(p.muted);
        credits = if let Some(c) = &prose.attribution {
            credits.child(credit_line(
                "album-intro",
                c,
                None,
                std::rc::Rc::new(|u, cx| cx.open_url(&u)),
                window,
                cx,
            ))
        } else {
            credits.child(if prose.origin == "manual" {
                l(locale, "手动填写", "Manual entry")
            } else {
                l(locale, "历史导入资料", "Imported legacy metadata")
            })
        };
        if let Some(r) = rating {
            credits = credits.child(
                button(
                    "album-intro-expand",
                    !r.busy,
                    LocalPagesAction::AlbumRating(crate::album_rating::AlbumRatingAction {
                        album_id: r.album_id.clone(),
                        generation: r.generation,
                        intent: crate::album_rating::AlbumRatingIntent::OpenIntroduction,
                    }),
                    &view.actions,
                    window,
                    cx,
                )
                .child(l(locale, "展开全文", "Read more")),
            );
        }
        left = left.child(metadata_surface(credits,"p",&["metadata-attribution"]));
    } else if let Some(d) = meta.filter(|d| {
        d.manual.is_some()
            || d.hint.contains("隐藏")
            || d.hint.starts_with("历史")
            || d.hint.contains("hidden")
            || d.hint.starts_with("Historical")
    }) {
        left = left.child(
            metadata_surface(div()
                .text_size(px(13.))
                .text_color(p.muted)
                .child(d.hint.clone()),"p",&["metadata-hint"]),
        );
    } else if !preview.is_some_and(|p| p.subjects.total > 1 && p.entity.is_empty()) {
        left = left.child(
            metadata_surface(div()
                .text_size(px(14.))
                .line_height(px(24.5))
                .mb(px(8.))
                .text_color(p.sub)
                .child(header::text("album-summary-text",summary.to_owned()).line_clamp(3)),"p",&["metadata-introduction","concise-album-summary"]),
        ).child(metadata_surface(div().text_size(px(12.5)).line_height(px(20.)).text_color(p.muted)
            .child(l(locale,"暂无专辑简介","No album introduction yet")),"p",&["metadata-hint"]));
    }
    let facts = view.model.album_detail_facts.as_ref();
    let narrow = column_width <= 800.;
    let mut spec = div()
        .flex()
        .min_w_0()
        .flex_col()
        .gap(px(8.))
        .when(narrow, |d| d.w_full())
        .when(!narrow, |d| {
            d.w(px(320.))
                .flex_shrink_0()
                .border_l_1()
                .border_color(p.muted.opacity(0.12))
                .pl(px(28.))
        });
    let pair = |label: &'static str, value: String| {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .w(px(66.))
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(label),
            )
            .child(
                div()
                    .flex_1()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.sub)
                    .child(value),
            )
    };
    let mut technical = Vec::new();
    if let Some(facts) = facts {
        if !facts.formats.is_empty() {
            technical.push(pair(
                l(locale, "音频格式", "Format"),
                facts
                    .quality_label
                    .clone()
                    .unwrap_or_else(|| facts.formats.join(" / ")),
            ));
        }
        if facts.duration_sec > 0. {
            let sec = facts.duration_sec.round() as u64;
            technical.push(pair(
                l(locale, "总时长", "Duration"),
                format!("{:02}:{:02}", sec / 60, sec % 60),
            ));
        }
    }
    if let Some(genre) = &album.genre {
        technical.push(pair(l(locale, "流派", "Genre"), genre.clone()));
    }
    let mut expanded_facts = Vec::new();
    if let Some(rating) = rating {
        let target = preview
            .and_then(|p| p.rating_subject.as_ref())
            .map(|v| &v.2);
        if target.is_some() && target == rating.selected_id.as_ref() && rating.target_total == 1
            || preview.is_none() && rating.target_total <= 1
        {
            spec = spec.child(crate::album_rating::overview(
                rating,
                &view.actions,
                window,
                cx,
            ));
        } else {
            spec = spec.child(div().text_size(px(12.)).text_color(p.muted).child(
                if preview.is_none() || target.is_some() {
                    l(
                        locale,
                        "评分 · 正在读取具体发行…",
                        "Rating · Loading releases…",
                    )
                } else {
                    l(
                        locale,
                        "评分 · 暂无可评分的具体发行",
                        "Rating · No ratable release",
                    )
                },
            ));
        }
        expanded_facts = technical;
    } else {
        spec = spec.children(technical);
    }
    let open = expanded.clone();
    metadata_surface(div()
        .w_full()
        .pb(px(16.))
        .mb(px(22.))
        .flex()
        .flex_col()
        .border_b_1()
        .border_color(p.muted.opacity(0.16))
        .child(
            metadata_surface(div().when(!view.album_unmounted, |d| d.child(metadata_surface(div().child(metadata_surface(div()
                .w_full()
                .min_h(px(104.))
                .flex()
                .when(narrow, |d| d.flex_col())
                .gap(px(if narrow { 18. } else { 36. }))
                .items_start()
                .child(metadata_surface(left,"div",&["overview-left-column"]))
                .when(
                    rating.is_some() || facts.is_some() || album.genre.is_some(),
                    |s| s.child(metadata_surface(spec,"div",&["overview-specs-col"])),
                ),"div",&["roon-overview-grid"])),"div",&["metadata-presentation","is-album-preview"]))),"div",&["album-overview-body"]),
        )
        .child(
            metadata_surface(div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(24.))
                // In the source block layout this first margin collapses
                // through the empty overview body into the preceding header.
                .mt(px(if view.album_unmounted { 0. } else { 12. }))
                .child(
                    div()
                        .on_children_prepainted(|b, _, cx| {
                            twilight_ui::audit::record("album-facts-details".into(), b, cx)
                        })
                        .id("album-facts-details")
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .h(px(28.))
                        .cursor_pointer()
                        .text_size(px(12.))
                        .text_color(p.sub)
                        .on_click(move |_, window, cx| {
                            if let Some(a) = &about_action {
                                about_bus.dispatch(a);
                            } else {
                                open.update(cx, |state, _| *state = !*state);
                            }
                            window.refresh();
                        })
                        .child(l(locale, "专辑资料", "Album Details"))
                        .child(prime_icon(
                            if about_dialog {
                                "arrow-up-right"
                            } else if show {
                                "chevron-up"
                            } else {
                                "chevron-down"
                            },
                            px(10.),
                            p.muted,
                        )),
                )
                .when_some(rating, |d, rating| {
                    let has_entity = preview.map_or(rating.target_total == 1, |p| p.has_release);
                    d.child(
                        button(
                            "album-rating-details",
                            !rating.busy,
                            LocalPagesAction::AlbumRating(crate::album_rating::AlbumRatingAction {
                                album_id: rating.album_id.clone(),
                                generation: rating.generation,
                                intent: if has_entity {
                                    crate::album_rating::AlbumRatingIntent::OpenDetails
                                } else {
                                    crate::album_rating::AlbumRatingIntent::OpenCuration
                                },
                            }),
                            &view.actions,
                            window,
                            cx,
                        )
                        .h(px(28.))
                        .gap(px(6.))
                        .text_size(px(12.))
                        .text_color(p.sub)
                        .child(if has_entity {
                            l(locale, "发行与音源", "Releases & Sources")
                        } else {
                            l(locale, "身份与整理", "Identity & Curation")
                        })
                        .child(prime_icon("angle-right", px(11.), p.muted)),
                    )
                }),"nav",&["album-overview-links"]),
        )
        .when(show, |s| {
            s.child(
                div()
                    .mt(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(pair(l(locale, "名称", "Title"), album.title.clone()))
                    .child(pair(l(locale, "演唱者", "Artist"), album.artist.clone()))
                    .child(pair(
                        l(locale, "发行时间", "Released"),
                        album.release_date.clone().unwrap_or_else(|| {
                            l(locale, "发行时间未知", "Unknown release date").into()
                        }),
                    ))
                    .child(pair(
                        l(locale, "歌曲", "Tracks"),
                        match locale {
                            UiLocale::ZhCn => format!("{} 首", album.track_count),
                            UiLocale::EnUs => format!(
                                "{} {}",
                                album.track_count,
                                if album.track_count == 1 {
                                    "track"
                                } else {
                                    "tracks"
                                }
                            ),
                        },
                    ))
                    .children(expanded_facts),
            )
        }),"section",&["entity-metadata","is-roon-album-panel","album-metadata-overview"]).css_attribute(super::library_css::COMPONENT,"").into_any_element()
}

fn album_more(
    view: &LocalPagesView,
    album: &str,
    p: Colors,
    window: &mut Window,
    cx: &mut Context<LocalPagesView>,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let state = window.use_keyed_state(format!("album-more-{album}"), cx, |_, _| false);
    let open = *state.read(cx);
    let trigger = window
        .use_keyed_state("album-more-fh", cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone();
    let first = window
        .use_keyed_state("album-more-item-fh", cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone();
    let toggle = state.clone();
    let key = state.clone();
    let to_item = first.clone();
    let to_item2 = first.clone();
    let mut node = header::surface(div().relative(),"div",&["album-more"]).child(
        super::library_css::interactive_defaults(div()
            .on_children_prepainted(|b, _, cx| {
                twilight_ui::audit::record("sl-album-more".into(), b, cx)
            })
            .id("sl-album-more")
            .track_focus(&trigger)
            .tab_stop(true)
            .cursor_pointer()
            .h(px(38.))
            .px(px(9.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .gap(px(7.))
            .text_size(px(13.))
            .text_color(p.muted)
            .font_weight(FontWeight::MEDIUM)
            .child(header::Icon("ellipsis-h",14.,1.))
            .child(l(locale, "更多", "More"))
            .on_click(move |_, w, cx| {
                toggle.update(cx, |s, _| *s = !open);
                if !open {
                    to_item.focus(w, cx)
                }
                w.refresh();
            })
            .on_key_down(move |e, w, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space" | "down") {
                    key.update(cx, |s, _| *s = true);
                    to_item2.focus(w, cx);
                    w.refresh();
                    cx.stop_propagation();
                }
            }),header::semantic("button",&["album-more-trigger"]).attribute("aria-expanded",if open{"true"}else{"false"}),Some(trigger.clone()),Some(p.soft),p.accent),
    );
    if open {
        let close = state.clone();
        let esc = state.clone();
        let outside = state.clone();
        let bus = view.actions.clone();
        let bus2 = bus.clone();
        let restore = trigger.clone();
        let restore2 = trigger.clone();
        let close2 = state.clone();
        let surface = ActiveThemeState::for_window(window,cx).map(|t|t.palette.card_bg).unwrap_or(p.soft);
        node = node.child(
            gpui::deferred(
                header::surface(div()
                    .absolute()
                    .top(px(46.))
                    .left_0()
                    .w(px(134.))
                    .p(px(5.))
                    .rounded(px(9.))
                    .border_1()
                    .border_color(p.line)
                    .bg(surface)
                    .shadow_lg()
                    .occlude()
                    .on_mouse_down_out(move |_, w, cx| {
                        outside.update(cx, |s, _| *s = false);
                        w.refresh()
                    })
                    .child(
                        super::library_css::interactive_defaults(div()
                            .on_children_prepainted(|b, _, cx| {
                                twilight_ui::audit::record("sl-album-versions".into(), b, cx)
                            })
                            .id("sl-album-versions")
                            .track_focus(&first)
                            .tab_stop(true)
                            .cursor_pointer()
                            .w_full()
                            .px(px(9.))
                            .h(px(38.))
                            .rounded(px(5.))
                            .flex()
                            .gap(px(8.))
                            .items_center()
                            .text_size(px(13.))
                            .text_color(p.text)
                            .child(header::Icon("clone",14.,1.))
                            .child(l(locale, "专辑版本管理", "Manage album versions"))
                            .on_click(move |_, w, cx| {
                                close.update(cx, |s, _| *s = false);
                                restore.focus(w, cx);
                                bus.dispatch(&LocalPagesAction::OpenAlbumVersions);
                                w.refresh()
                            })
                            .on_key_down(move |e, w, cx| {
                                match e.keystroke.key.as_str() {
                                    "escape" => esc.update(cx, |s, _| *s = false),
                                    "enter" | "space" => {
                                        close2.update(cx, |s, _| *s = false);
                                        bus2.dispatch(&LocalPagesAction::OpenAlbumVersions)
                                    }
                                    _ => return,
                                };
                                restore2.focus(w, cx);
                                w.refresh();
                                cx.stop_propagation()
                            }),header::semantic("button",&["album-versions-btn"]),Some(first),Some(p.soft),p.accent),
                    ),"div",&["album-more-menu"]),
            )
            .with_priority(2),
        );
    }
    node.into_any_element()
}
