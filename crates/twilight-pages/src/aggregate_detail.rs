//! The aggregate detail has recording rows, not a table of all stored source tracks.
use crate::local_pages::{
    LocalPageRoute, LocalPagesAction as Action, LocalPagesView, MaintenanceAction,
    maintenance::playlist_export_format_options,
};
use gpui::{
    AnyElement, ClickEvent, Context, Div, FontWeight, MouseButton, ObjectFit, Pixels, Point,
    Window, div, img, prelude::*, px, uniform_list,
};
use std::sync::Arc;
use twilight_core::twilight_db::{
    aggregate_view::AggregateEdit as Edit, playlist_view::PlaylistSnapshot,
};
use twilight_ui::{
    ActiveLocaleState, ActiveThemeState, BohrInput, BohrSelect, ContextMenuEntry,
    ContextMenuOverlay, SelectOption, UiLocale, l, icons::prime_icon,
};

fn is_lossless_format(badge: &str) -> bool {
    let up = badge.trim().to_ascii_uppercase();
    [
        "FLAC", "ALAC", "WAV", "APE", "AIFF", "DSF", "DFF", "DSD", "WV", "LOSSLESS", "PCM",
    ]
    .iter()
    .any(|kw| up.contains(kw))
}

fn source_icon(source: &str) -> &'static str {
    match source {
        "local" => "desktop",
        "network" => "globe",
        "radio" => "wifi",
        _ => "cloud",
    }
}

fn row() -> Div {
    div().flex().items_center().min_w_0()
}
fn choice(
    id: String,
    label: String,
    accent: bool,
    p: &twilight_ui::BohrPalette,
    clicked: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let chip = id.starts_with("aggregate-source-");
    let pin = id == "aggregate-pin";
    let icon = if pin {
        "thumbtack"
    } else if !accent {
        "eye-slash"
    } else if id.ends_with("-local") {
        "desktop"
    } else if id.ends_with("-network") {
        "globe"
    } else if id.ends_with("-radio") {
        "wifi"
    } else {
        "cloud"
    };
    let key = id.clone();
    row()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(key.clone(), b, cx))
        .id(gpui::SharedString::from(id))
        .h(px(34.))
        .px(px(13.))
        .rounded(px(9.))
        .border_1()
        .border_color(if accent {
            p.primary_line
        } else {
            p.card_border
        })
        .bg(if accent { p.primary_soft } else { p.card_bg })
        .text_color(if accent { p.primary } else { p.fg_muted })
        .text_size(px(13.))
        .cursor_pointer()
        .hover(|d| d.opacity(0.82))
        .on_click(move |e, w, cx| {
            cx.stop_propagation();
            clicked(e, w, cx)
        })
        .flex()
        .items_center()
        .justify_center()
        .gap(px(5.))
        .when(chip, |d| {
            d.rounded_full().child(prime_icon(icon, px(12.), p.fg))
        })
        .when(pin, |d| {
            d.rounded_full().size(px(26.)).px_0().child(prime_icon(
                icon,
                px(12.),
                if accent { p.primary } else { p.fg_muted },
            ))
        })
        .when(!pin, |d| d.child(label))
        .into_any_element()
}
fn source_label(
    source: &str,
    labels: &std::collections::BTreeMap<String, String>,
    locale: UiLocale,
) -> String {
    labels
        .get(source)
        .cloned()
        .unwrap_or_else(|| match source {
            "local" => l(locale, "本地音乐", "Local Music").to_owned(),
            "ncm" => l(locale, "网易云音乐", "NetEase Cloud Music").to_owned(),
            "bili" => "Bilibili".to_owned(),
            "radio" => l(locale, "电台", "Radio").to_owned(),
            "network" => l(locale, "网络源", "Network Source").to_owned(),
            _ => source.to_owned(),
        })
}
fn labeled(source: &str, page: &LocalPagesView, locale: UiLocale) -> String {
    source_label(source, &page.aggregate_source_labels, locale)
}
pub fn render(
    page: &LocalPagesView,
    view: &Arc<PlaylistSnapshot>,
    window: &mut Window,
    cx: &mut Context<LocalPagesView>,
) -> AnyElement {
    let Some(group) = &view.aggregate else {
        return div().into_any_element();
    };
    let Some(source) = &page.library_rows else {
        return div().into_any_element();
    };
    let locale = ActiveLocaleState::current(cx);
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let actions = page.actions.clone();
    let weak = cx.weak_entity();
    let chooser = window.use_keyed_state(
        gpui::SharedString::from(format!("aggregate-variants:{}", view.playlist.id)),
        cx,
        |_, _| None::<(usize, Point<Pixels>, bool)>,
    );
    let count = view.entry_ids.len();
    let members = view.playlist.item_count.max(0) as usize;
    let mut stats = if locale.is_en() {
        format!("{count} {}", if count == 1 { "track" } else { "tracks" })
    } else {
        format!("{count} 首")
    };
    if count != members {
        let hidden = members.saturating_sub(count);
        if locale.is_en() {
            stats.push_str(&format!(" · {hidden} hidden"));
        } else {
            stats.push_str(&format!(" · 已隐藏 {hidden} 首"));
        }
    }
    let active_sources = group
        .counts
        .keys()
        .filter(|s| !group.hidden.contains(*s))
        .count();
    if locale.is_en() {
        stats.push_str(&format!(
            " · {active_sources} {}",
            if active_sources == 1 { "source" } else { "sources" }
        ));
    } else {
        stats.push_str(&format!(" · {active_sources} 个音源"));
    }
    let pinned = serde_json::from_str::<serde_json::Value>(&view.playlist.metadata_json)
        .ok()
        .is_some_and(|v| v["pinnedAt"].is_string());
    let go = actions.clone();
    let back = actions.clone();
    let pin = actions.clone();
    let query = actions.clone();
    let export_menu_open = window.use_keyed_state(
        gpui::SharedString::from(format!("aggregate-export-menu:{}", view.playlist.id)),
        cx,
        |_, _| false,
    );
    let export_fmt = page
        .model
        .maintenance
        .effective_playlist_export_format()
        .to_string();
    let open_exp = export_menu_open.clone();
    let close_exp = export_menu_open.clone();
    let weak_exp_toggle = cx.weak_entity();
    let weak_exp_sel = cx.weak_entity();
    let act_fmt = actions.clone();
    let export_select = BohrSelect::new(
        "aggregate-export-format",
        export_fmt.clone(),
        playlist_export_format_options()
            .into_iter()
            .map(|(id, title)| SelectOption::new(id, title))
            .collect(),
    )
    .open(*export_menu_open.read(cx))
    .on_toggle(move |on, _, cx| {
        open_exp.update(cx, |v, _| *v = on);
        let _ = weak_exp_toggle.update(cx, |_, cx| cx.notify());
    })
    .on_select(move |v, _, cx| {
        let next = v.to_string();
        close_exp.update(cx, |v, _| *v = false);
        let _ = weak_exp_sel.update(cx, |view, cx| {
            view.model.maintenance.playlist_export_format = next.clone();
            cx.notify();
        });
        act_fmt.dispatch(&Action::Maintenance(
            MaintenanceAction::SetPlaylistExportFormat(next),
        ));
    });
    let act_export = actions.clone();
    let export_pid = view.playlist.id.clone();
    let export_fmt_go = export_fmt;

    let mut header = row().w_full().flex_wrap().justify_between().gap(px(12.)).child(
        div()
            .flex_1()
            .min_w_0()
            .child(
                row()
                    .gap(px(8.))
                    .child(choice(
                        "aggregate-back".into(),
                        l(locale, "← 返回歌单", "← Back to Playlists").into(),
                        false,
                        &p,
                        move |_, _, _| {
                            back.dispatch(&Action::NavigateRoute(LocalPageRoute::Playlists))
                        },
                    ))
                    .when(pinned, |d| {
                        d.child(prime_icon("thumbtack", px(18.), p.primary))
                    })
                    .child(
                        div()
                            .text_size(px(25.))
                            .font_weight(FontWeight::BOLD)
                            .truncate()
                            .child(view.playlist.name.clone()),
                    ),
            )
            .child(
                div()
                    .mt(px(4.))
                    .text_size(px(13.))
                    .text_color(p.fg_muted)
                    .child(stats),
            ),
    );
    let expand = actions.clone();
    header = header
        .child(choice("playlist-ungroup".into(), l(locale, "展开全部音源", "Show all sources").into(), true, &p,
            move |_,_,_| expand.dispatch(&Action::ContextCommand("playlist:group".into()))))
        .child(choice(
            "aggregate-play-all".into(),
            l(locale, "播放全部", "Play All").into(),
            false,
            &p,
            move |_, _, _| go.dispatch(&Action::PlayAggregateAll),
        ))
        .child(
            div()
                .on_children_prepainted(|b, _, cx| {
                    twilight_ui::audit::record("aggregate-export-format".into(), b, cx)
                })
                .child(export_select),
        )
        .child(choice(
            "aggregate-export-btn".into(),
            l(locale, "导出", "Export").into(),
            false,
            &p,
            move |_, _, _| {
                act_export.dispatch(&Action::Maintenance(MaintenanceAction::ExportPlaylist {
                    playlist_id: export_pid.clone(),
                    format: export_fmt_go.clone(),
                }))
            },
        ))
        .child(
            div()
                .w(px(if window.viewport_size().width < px(850.) {
                    156.
                } else {
                    220.
                }))
                .child(
                    BohrInput::new("aggregate-detail-search", page.model.search_query.clone())
                        .w_full()
                        .placeholder(l(locale, "在歌单内搜索", "Search in playlist"))
                        .prefix_prime_icon("search", 14.)
                        .on_change(move |s, _, _| query.dispatch(&Action::SetSearchQuery(s))),
                ),
        )
        .child(choice(
            "aggregate-pin".into(),
            if pinned {
                l(locale, "取消置顶", "Unpin")
            } else {
                l(locale, "置顶", "Pin")
            }
            .into(),
            pinned,
            &p,
            move |_, _, _| pin.dispatch(&Action::EditAggregate(Edit::TogglePin)),
        ));
    let mut chips = row().flex_wrap().gap(px(8.));
    let mut counts = group.counts.iter().collect::<Vec<_>>();
    counts.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    for (s, n) in counts {
        let key = s.clone();
        let go = actions.clone();
        let label = format!("{}  {n}", labeled(s, page, locale));
        chips = chips.child(choice(
            format!("aggregate-source-{key}"),
            label,
            !group.hidden.contains(s),
            &p,
            move |_, _, _| go.dispatch(&Action::EditAggregate(Edit::ToggleSource(key.clone()))),
        ))
    }
    let compact = window.viewport_size().width < px(840.);
    let heading = row()
        .w_full()
        .h(px(42.))
        .bg(p.card_bg)
        .text_color(p.fg_muted)
        .text_size(px(11.5))
        .border_b_1()
        .border_color(p.neutral_500.opacity(0.5))
        .child(div().w(px(48.)).px(px(8.)).child("#"))
        .child(div().w(px(56.)))
        .child(
            div()
                .flex_grow(1.)
                .flex_shrink(1.)
                .flex_basis(gpui::relative(0.34))
                .px(px(8.))
                .child(l(locale, "标题", "Title")),
        )
        .child(
            div()
                .w(px(if compact { 120. } else { 148. }))
                .px(px(8.))
                .child(l(locale, "音源", "Source")),
        )
        .when(!compact, |d| {
            d.child(
                div()
                    .flex_grow(1.)
                    .flex_shrink(1.)
                    .flex_basis(gpui::relative(0.22))
                    .px(px(8.))
                    .child(l(locale, "专辑", "Album")),
            )
        })
        .child(
            div()
                .w(px(72.))
                .px(px(8.))
                .text_right()
                .child(l(locale, "时长", "Duration")),
        )
        .child(div().w(px(44.)));
    let mut root = div()
        .id("aggregate-detail")
        .size_full()
        .min_h_0()
        .flex()
        .flex_col()
        .gap(px(15.))
        .px(px(if compact { 28. } else { 48. }))
        .pt(px(28.))
        .pb(px(116.))
        .text_color(p.fg)
        .child(header)
        .child(chips)
        .when(!page.aggregate_error.is_empty(), |d| {
            d.child(
                div()
                    .text_color(p.danger)
                    .text_size(px(13.))
                    .child(page.aggregate_error.clone()),
            )
        })
        .when_some(
            page.model
                .maintenance
                .playlist_action_notice
                .clone()
                .filter(|s| !s.trim().is_empty()),
            |d, msg| {
                d.child(
                    div()
                        .text_color(p.primary)
                        .text_size(px(12.5))
                        .child(msg),
                )
            },
        );
    let source = source.clone();
    let cache = page.row_cache.clone();
    let owner = cx.entity_id();
    let rows = group.clone();
    let dispatcher = actions.clone();
    let chooser2 = chooser.clone();
    let labels = page.aggregate_source_labels.clone();
    let active_track_id = page.model.active_track_id.clone();
    let p2 = p.clone();
    let list = uniform_list("aggregate-recordings", count, move |range, window, cx| {
        let locale = ActiveLocaleState::current(cx);
        let items = cache.get(&source, range.clone(), owner, &dispatcher, window, cx);
        let placeholder = || div().w_full().h(px(68.)).into_any_element();
        let mut painted = Vec::with_capacity(range.len());
        match items {
            Ok(items) => {
                for item in items {
                    let Some((index, track)) = item else {
                        painted.push(placeholder());
                        continue;
                    };
                    let Some(r) = rows.rows.get(index) else {
                        painted.push(placeholder());
                        continue;
                    };
                    let lossless = is_lossless_format(&track.format_badge);
                    let open = chooser2.clone();
                    let again = open.clone();
                    let weak = weak.clone();
                    let refresh = weak.clone();
                    let dispatch = dispatcher.clone();
                    let remove = dispatch.clone();
                    let tid = track.id.clone();
                    let is_playing = active_track_id.as_deref() == Some(track.id.as_str());
                    let mut line = row()
                        .id(("aggregate-recording", index))
                        .w_full()
                        .h(px(68.))
                        .group("aggregate-row-hover")
                        .border_b_1()
                        .border_color(p2.neutral_500.opacity(0.32))
                        .when(is_playing, |d| d.bg(p2.primary_soft))
                        .cursor_pointer()
                        .hover(|d| d.bg(p2.hover_bg))
                        .on_click(move |e, w, cx| {
                            let mods = e.modifiers();
                            dispatch.dispatch(&Action::TrackClick {
                                track_id: tid.clone(),
                                row_index: Some(index),
                                count: e.click_count(),
                                control: mods.control,
                                shift: mods.shift,
                            });
                            let _ = w;
                            cx.stop_propagation()
                        })
                        .on_mouse_down(MouseButton::Right, move |e, _, cx| {
                            open.update(cx, |v, _| *v = Some((index, e.position, lossless)));
                            let _ = weak.update(cx, |_, cx| cx.notify());
                            cx.stop_propagation()
                        })
                        .child(
                            div()
                                .w(px(48.))
                                .flex_shrink_0()
                                .text_center()
                                .text_color(if is_playing { p2.primary } else { p2.fg_muted })
                                .font_weight(if is_playing {
                                    FontWeight::BOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_size(px(13.))
                                .child(if is_playing {
                                    "▶".to_string()
                                } else {
                                    (index + 1).to_string()
                                }),
                        )
                        .child(
                            row()
                                .relative()
                                .size(px(40.))
                                .mx(px(8.))
                                .flex_shrink_0()
                                .justify_center()
                                .rounded(px(7.))
                                .overflow_hidden()
                                .bg(p2.subtle_bg)
                                .child(prime_icon("headphones", px(17.), p2.fg_muted))
                                .when_some(track.cover_url.clone(), |d, url| {
                                    d.child(
                                        img(twilight_ui::resolve_image_source(&url))
                                            .absolute()
                                            .inset_0()
                                            .size_full()
                                            .rounded(px(7.))
                                            .object_fit(ObjectFit::Cover),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex_grow(1.)
                                .flex_shrink(1.)
                                .flex_basis(gpui::relative(0.34))
                                .px(px(8.))
                                .min_w_0()
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .when(is_playing, |d| d.text_color(p2.primary))
                                        .child(track.title.clone()),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(12.))
                                        .text_color(p2.fg_muted)
                                        .child(track.artist.clone()),
                                )
                                .when(r.preference_unavailable, |d| {
                                    d.child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(p2.warning)
                                            .child(l(
                                                locale,
                                                "偏好来源未载入，请选择音源",
                                                "Preferred source not loaded; choose a source",
                                            )),
                                    )
                                }),
                        );
                    let s = &r.selected_source;
                    let name = source_label(s, &labels, locale);
                    let pick = row()
                        .id(("aggregate-choice", index))
                        .px(px(8.))
                        .rounded_full()
                        .border_1()
                        .border_color(p2.card_border)
                        .h(px(26.))
                        .gap(px(4.))
                        .text_size(px(13.))
                        .text_color(if r.pinned { p2.primary } else { p2.fg_muted })
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |e, _, cx| {
                            again.update(cx, |v, _| *v = Some((index, e.position, lossless)));
                            let _ = refresh.update(cx, |_, cx| cx.notify());
                            cx.stop_propagation()
                        })
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(prime_icon(source_icon(s), px(12.), p2.fg_muted))
                        .child(name)
                        .when(r.choices.len() > 1, |d| {
                            d.child(prime_icon("angle-down", px(11.), p2.fg_muted))
                        });
                    let sec = track.duration_sec.max(0.) as u64;
                    line = line
                        .child(
                            row()
                                .w(px(if compact { 120. } else { 148. }))
                                .px(px(8.))
                                .child(pick),
                        )
                        .when(!compact, |d| {
                            d.child(
                                div()
                                    .flex_grow(1.)
                                    .flex_shrink(1.)
                                    .flex_basis(gpui::relative(0.22))
                                    .px(px(8.))
                                    .text_size(px(13.))
                                    .text_color(p2.fg_muted)
                                    .truncate()
                                    .child(track.album.clone()),
                            )
                        })
                        .child(
                            div()
                                .w(px(72.))
                                .px(px(8.))
                                .text_right()
                                .text_size(px(13.))
                                .text_color(p2.fg_muted)
                                .child(format!("{:02}:{:02}", sec / 60, sec % 60)),
                        )
                        .child(
                            row()
                                .id(("aggregate-remove", index))
                                .w(px(44.))
                                .opacity(0.)
                                .group_hover("aggregate-row-hover", |s| s.opacity(1.))
                                .h(px(28.))
                                .justify_center()
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    remove.dispatch(&Action::EditAggregate(Edit::RemoveRecording(
                                        index,
                                    )))
                                })
                                .child(prime_icon("times", px(12.), p2.fg_muted)),
                        );
                    painted.push(
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                twilight_ui::audit::record(format!("aggregate-row-{index}"), b, cx)
                            })
                            .child(line)
                            .into_any_element(),
                    );
                }
            }
            Err(error) => {
                let message = match error {
                    crate::local_pages::RowsReadError::Stale => l(locale, "正在刷新歌曲列表…", "Refreshing track list…").to_string(),
                    crate::local_pages::RowsReadError::Failed(message) => message,
                };
                painted.extend(range.enumerate().map(|(offset, _)| {
                    div().w_full().h(px(68.)).when(offset == 0, |d| d.child(message.clone())).into_any_element()
                }));
            }
        }
        painted
    })
    .track_scroll(&page.table_scroll)
    .w_full()
    .flex_1()
    .min_h_0();
    root = root.child(
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .rounded(px(16.))
            .overflow_hidden()
            .border_1()
            .border_color(p.neutral_500.opacity(0.65))
            .bg(p.card_bg)
            .flex()
            .flex_col()
            .child(heading)
            .child(list)
            .when(count == 0, |d| {
                d.child(
                    div()
                        .p(px(25.))
                        .text_center()
                        .text_color(p.fg_muted)
                        .child(l(locale, "当前没有可显示的录音", "No recordings to display")),
                )
            }),
    );
    if let Some((index, pos, active_lossless)) = *chooser.read(cx)
        && let Some(r) = group.rows.get(index)
    {
        let actions = actions.clone();
        let close = chooser.clone();
        let weak = cx.weak_entity();
        let entries = r
            .choices
            .iter()
            .map(|v| {
                let is_active = v.source == r.selected_source;
                let is_lossless = (is_active && active_lossless)
                    || v.title.to_ascii_uppercase().contains("FLAC")
                    || v.title.to_ascii_uppercase().contains("LOSSLESS");
                let mut entry = ContextMenuEntry::action(
                    v.source.clone(),
                    format!("{}  ·  {}", labeled(&v.source, page, locale), v.title),
                );
                match (is_lossless, is_active) {
                    (true, true) => entry = entry.with_shortcut(l(locale, "无损 · ✓", "Lossless · ✓")),
                    (true, false) => entry = entry.with_shortcut(l(locale, "无损", "Lossless")),
                    (false, true) => entry = entry.with_shortcut("✓"),
                    (false, false) => {}
                }
                entry
            })
            .collect();
        root = root.child(
            ContextMenuOverlay::new("aggregate-variants", entries)
                .position(pos)
                .on_select(move |source, _, _| {
                    actions.dispatch(&Action::EditAggregate(Edit::Choose {
                        index,
                        source: source.to_string(),
                    }))
                })
                .on_dismiss(move |_, cx| {
                    close.update(cx, |s, _| *s = None);
                    let _ = weak.update(cx, |_, cx| cx.notify());
                }),
        );
    }
    root.into_any_element()
}
