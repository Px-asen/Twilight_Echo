use crate::local_pages::{
    LocalPagesAction as Action, LocalPagesView, MaintenanceAction,
    maintenance::playlist_export_format_options,
};
use gpui::{Anchor, Context, Div, Window, anchored, deferred, div, point, prelude::*, px};
use twilight_ui::{
    ActiveLocaleState, ActiveThemeState, BohrButton, BohrButtonSize, BohrButtonVariant,
    BohrSelect, PopoverSurface, SelectOption, l,
};

fn is_manual_playlist(p: &LocalPagesView) -> bool {
    p.manual_member_tools_enabled
        || p.model
            .selected_playlist
            .as_ref()
            .is_some_and(|pl| !pl.is_aggregate && pl.external_source_label.is_none())
}

/// The ordinary saved SongList shares its page scroll with its header and selection
/// tools. Only the visible occurrence interval is hydrated; snapshots stay in SQLite.
pub fn detail(
    p: &LocalPagesView,
    dark: bool,
    w: &mut Window,
    cx: &mut Context<LocalPagesView>,
) -> gpui::AnyElement {
    use crate::local_pages::{CurationAction, catalog_table, playlist_css::{self as css, PlaylistElement}};
    use gpui::{FontWeight, SharedString};
    let locale = ActiveLocaleState::current(cx);
    let theme = ActiveThemeState::for_window(w, cx).cloned().unwrap_or_default();
    let palette = theme.palette.clone();
    let background = crate::local_pages::collection_grid::page_background(&theme);
    let total = p
        .library_rows
        .as_ref()
        .map_or(p.model.tracks.len(), |s| s.total);
    let selected = p.selection.selected_count();
    let scroll = p.table_scroll.0.borrow().base_handle.clone();
    let overflow = w.use_keyed_state("manual-scroll-overflow", cx, |_, _| true);
    let gutter = if *overflow.read(cx) { 10. } else { 0. };
    let observed_scroll = scroll.clone();
    let padding = (w.viewport_size().width.as_f32() * 0.044).min(48.);
    let button = |id: &str, label: &str, icon: &str, action: Action| {
        let enabled = total > 0;
        let raw = if enabled {
            catalog_table::control(id.to_owned(), action, &p.actions)
        } else {
            div().id(SharedString::from(id.to_owned()))
        };
        let raw = raw
            .role(gpui::Role::Button)
            .aria_label(label.to_owned())
            .flex()
            .items_center()
            .justify_center()
            .gap(px(7.))
            .h(px(36.))
            .px(px(17.))
            .rounded_full()
            .border_1()
            .border_color(palette.card_border)
            .bg(gpui::Hsla::transparent_black())
            .text_size(px(12.5))
            .font_weight(FontWeight::SEMIBOLD)
            .when(!icon.is_empty(), |d| {
                d.child(
                    twilight_ui::ThemeIcon::new(if icon == "random" {
                        twilight_theme::ThemeIconSlot::LibraryShuffle
                    } else {
                        twilight_theme::ThemeIconSlot::LibraryPlay
                    })
                    .size(px(13.))
                    .color(palette.neutral_700),
                )
            })
            .child(div().child(css::label(format!("{id}-label"), label.to_owned())).manual("span", &[], format!("{id}-copy")));
        let class = if icon == "random" { "btn-shuffle-all" } else { "btn-play-all" };
        let mut semantic = css::semantic("data-v-te-song-list", "button", &[class]);
        semantic.state.disabled = !enabled;
        css::computed_interactive(raw, semantic, id.to_owned()).into_any_element()
    };
    let title_size = (w.viewport_size().width.as_f32() * 0.028).clamp(28., 36.);
    let display_font = cx
        .global::<ActiveThemeState>()
        .tokens
        .fonts("typography.display")
        .first()
        .cloned()
        .unwrap_or_else(|| palette.font_family.clone());
    let mut title = div()
        .flex()
        .flex_wrap()
        .items_baseline()
        .gap(px(14.))
        .child(
            div()
                .font_family(display_font)
                .text_size(px(title_size))
                .line_height(px(title_size * 1.1))
                .font_weight(FontWeight::EXTRA_BOLD)
                .child(css::label("manual-title-label",
                    p.model
                        .selected_playlist
                        .as_ref()
                        .map(|v| v.title.clone())
                        .unwrap_or_else(|| l(locale, "歌单", "Playlist").into()),
                ).css_clamp())
                .manual("h2", &["song-list-title"], "manual-title"),
        );
    title = title.when(total > 0, |title| {
        let count = if locale.is_en() {
            format!("{total} {}", if total == 1 { "track" } else { "tracks" })
        } else {
            format!("{total} 首")
        };
        let stats = crate::album_rating::duration_label_for(p.model.total_library_duration_sec, locale)
            .map_or_else(|| count.clone(), |duration| format!("{count} · {duration}"));
        title.child(
            div()
                .text_size(px(13.))
                .text_color(palette.fg_muted)
                .child(css::label("manual-stats-label", stats))
                .manual("span", &["view-stats"], "manual-stats"),
        )
    });
    let icon_button = |id: &str, label: &str, icon: &'static str, action: Action| {
        let busy = id == "playlist-repair-folder"
            && (p.model.maintenance.playlist_repair_busy || p.model.maintenance.playlist_repair_picker_pending);
        let raw = if busy { div().id(SharedString::from(id.to_owned())) }
            else { catalog_table::control(id.into(), action, &p.actions) };
        let raw = raw.aria_label(if busy { l(locale, "正在重新定位缺失文件", "Relocating missing files").to_owned() } else { label.to_owned() })
            .size(px(35.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .border_1()
            .border_color(palette.card_border)
            .bg(palette.subtle_bg)
            .role(gpui::Role::Button)
            .child(div().text_size(px(16.)).child(css::Icon { glyph: if busy { "spinner" } else { icon }, size: 16. })
                .lifecycle("i", &["pi"], format!("{id}-icon")));
        let mut semantic = css::lifecycle_node("button", &[]);
        semantic.state.disabled = busy;
        if id == "playlist-repair-folder" { semantic = semantic.attribute("aria-busy", if busy { "true" } else { "false" }); }
        css::computed_interactive(raw, semantic, id.to_owned())
    };
    let mut tools = div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap(px(8.));
    if let Some(pl) = &p.model.selected_playlist {
        let first = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(icon_button(
                "playlist-rename",
                l(locale, "重命名歌单", "Rename Playlist"),
                "pencil",
                Action::EditPlaylist {
                    id: pl.id.clone(),
                    mode: crate::dialogs::PlaylistDialogMode::Rename,
                },
            ))
            .child(icon_button(
                "playlist-copy",
                l(locale, "复制歌单", "Duplicate Playlist"),
                "copy",
                Action::EditPlaylist {
                    id: pl.id.clone(),
                    mode: crate::dialogs::PlaylistDialogMode::Copy,
                },
            ))
            .child(icon_button(
                "playlist-cover-btn",
                l(locale, "设置歌单封面", "Set Playlist Cover"),
                "image",
                Action::Maintenance(MaintenanceAction::PickPlaylistCover {
                    playlist_id: pl.id.clone(),
                }),
            ))
            .lifecycle("div", &["playlist-action-group"], "manual-lifecycle-identity");
        let format = p
            .model
            .maintenance
            .effective_playlist_export_format()
            .to_owned();
        let open = w.use_keyed_state("manual-export-format", cx, |_, _| false);
        let showing = *open.read(cx);
        let flip = open.clone();
        let keys = open.clone();
        let keyboard = p.actions.clone();
        let index = ["m3u", "m3u8", "pls"]
            .iter()
            .position(|v| *v == format)
            .unwrap_or(1);
        let format_trigger = div()
                .on_children_prepainted(|b, _, cx| {
                    twilight_ui::audit::record("manual-export-format".into(), b, cx)
                })
                .id("manual-export-format")
                .focusable()
                .tab_stop(true)
                .role(gpui::Role::ComboBox)
                .aria_label(l(locale, "导出歌单格式", "Playlist export format"))
                .aria_expanded(showing)
                .min_w(px(77.))
                .h(px(35.))
                .pl(px(10.))
                .pr(px(26.))
                .rounded_l(px(8.))
                .border_1()
                .border_color(palette.card_border)
                .bg(palette.subtle_bg)
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .cursor_pointer()
                .on_click(move |event, w, cx| {
                    if matches!(event, gpui::ClickEvent::Keyboard(_)) {
                        return;
                    }
                    flip.update(cx, |v, _| *v = !*v);
                    w.refresh();
                })
                .on_key_down(move |e, w, cx| {
                    let next = match e.keystroke.key.as_str() {
                        "up" => Some(index.saturating_sub(1)),
                        "down" => Some((index + 1).min(2)),
                        "home" => Some(0),
                        "end" => Some(2),
                        "enter" | "space" => {
                            keys.update(cx, |v, _| *v = !*v);
                            None
                        }
                        "escape" => {
                            keys.update(cx, |v, _| *v = false);
                            None
                        }
                        _ => return,
                    };
                    if let Some(i) = next {
                        keyboard.dispatch(&Action::Maintenance(
                            MaintenanceAction::SetPlaylistExportFormat(
                                ["m3u", "m3u8", "pls"][i].into(),
                            ),
                        ));
                    }
                    w.refresh();
                    w.prevent_default();
                    cx.stop_propagation();
                })
                .child(css::label("manual-export-label", format.to_uppercase()));
        let mut formats = div().relative().flex().items_center()
            .child(css::computed_interactive(format_trigger,
                css::lifecycle_node("select", &[]).attribute("aria-label", "导出歌单格式"), "manual-export-format"))
            .child(div().absolute().right(px(9.)).text_size(px(10.))
                .child(css::Icon { glyph: "chevron-down", size: 10. })
                .lifecycle("i", &["pi"], "manual-export-chevron"))
            .lifecycle("label", &["playlist-export-format"], "manual-export-label-box");
        if showing {
            let close = open.clone();
            let mut choices = div()
                .id("manual-export-options")
                .occlude()
                .w(px(100.))
                .p(px(4.))
                .rounded(px(8.))
                .border_1()
                .border_color(palette.card_border)
                .bg(palette.card_bg)
                .shadow_lg()
                .on_mouse_down_out(move |_, w, cx| {
                    close.update(cx, |v, _| *v = false);
                    w.refresh();
                });
            for value in ["m3u", "m3u8", "pls"] {
                let bus = p.actions.clone();
                let close = open.clone();
                choices = choices.child(
                    div()
                        .on_children_prepainted(move |b, _, cx| {
                            twilight_ui::audit::record(format!("manual-export-{value}"), b, cx)
                        })
                        .id(SharedString::from(format!("manual-export-{value}")))
                        .h(px(30.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .on_click(move |_, w, cx| {
                            bus.dispatch(&Action::Maintenance(
                                MaintenanceAction::SetPlaylistExportFormat(value.into()),
                            ));
                            close.update(cx, |v, _| *v = false);
                            w.refresh();
                        })
                        .child(value.to_uppercase()),
                );
            }
            formats = formats.child(
                div().size_0().child(
                    deferred(
                        anchored()
                            .anchor(Anchor::TopLeft)
                            .offset(point(px(0.), px(4.)))
                            .child(choices),
                    )
                    .with_priority(6),
                ),
            );
        }
        let second = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .pl(px(8.))
            .border_l_1()
            .border_color(palette.card_border)
            .child(icon_button(
                "playlist-import-file-btn",
                l(locale, "导入歌单", "Import Playlist"),
                "file-import",
                Action::Maintenance(MaintenanceAction::ImportPlaylistFile {
                    playlist_id: pl.id.clone(),
                }),
            ))
            .child(
                div().flex().items_center().child(formats).child(
                    icon_button(
                        "playlist-export-btn",
                        &if locale.is_en() {
                            format!("Export {} playlist", format.to_uppercase())
                        } else {
                            format!("导出 {} 歌单", format.to_uppercase())
                        },
                        "download",
                        Action::Maintenance(MaintenanceAction::ExportManualPlaylist {
                            playlist_id: pl.id.clone(),
                            format,
                        }),
                    )
                    .rounded_l(px(0.))
                    .ml(px(-1.)),
                ).lifecycle("div", &["playlist-export-controls"], "manual-export-controls"),
            )
            .lifecycle("div", &["playlist-action-group"], "manual-lifecycle-files")
            .preceding_siblings(vec![css::lifecycle_node("div", &["playlist-action-group"])]);
        let third = div()
            .pl(px(8.))
            .border_l_1()
            .border_color(palette.card_border)
            .child(icon_button(
                "playlist-repair-folder",
                l(locale, "重新定位缺失文件", "Relocate Missing Files"),
                "map-marker",
                Action::Maintenance(MaintenanceAction::PickRepairFolder {
                    playlist_id: pl.id.clone(),
                }),
            ))
            .lifecycle("div", &["playlist-action-group"], "manual-lifecycle-repair")
            .preceding_siblings(vec![css::lifecycle_node("div", &["playlist-action-group"])]);
        tools = tools.child(div().flex().flex_wrap().items_center().gap(px(8.))
            .child(first).child(second).child(third)
            .lifecycle("div", &["playlist-lifecycle-actions"], "manual-lifecycle"))
            .child(css::computed_interactive(
                catalog_table::control("playlist-refresh".into(), Action::RefreshLibrary, &p.actions)
                    .role(gpui::Role::Button).aria_label(l(locale, "刷新歌曲", "Refresh songs"))
                    .size(px(32.)).flex_shrink_0().flex().items_center().justify_center()
                    .child(div().text_size(px(14.)).child(css::Icon { glyph: "refresh", size: 14. })
                        .manual("i", &["pi"], "manual-refresh-icon")),
                css::semantic("data-v-te-song-list", "button", &["song-list-refresh"]), "manual-refresh"));
    }
    tools = tools.child(crate::local_pages::album_detail::catalog_filters(
        p, dark, w, cx,
    ));
    let title_group = div().flex().flex_col().items_start().gap(px(5.)).min_w_0().max_w_full()
        .child(title.manual("div", &["title-line"], "manual-title-line"))
        .when_some(
            p.model.maintenance.playlist_action_notice.clone().filter(|s| !s.is_empty()),
            |d, notice| d.child(div().text_size(px(12.)).line_height(px(16.8))
                .text_color(palette.fg_muted).child(css::label("manual-notice-label", notice))
                .manual("span", &["repair-status"], "manual-notice")),
        )
        .child(div().flex().flex_wrap().items_center().gap(px(8.)).mt(px(7.))
            .child(button("playlist-play-all", l(locale, "播放全部", "Play All"), "play", Action::PlayAllTracks))
            .child(button("playlist-shuffle", l(locale, "随机播放", "Shuffle"), "random", Action::ShuffleAllTracks))
                .child(button("playlist-edit",l(locale,"编辑歌单","Edit Playlist"),"pencil",Action::ContextCommand("playlist:edit".into())))
                .child(button("playlist-history",l(locale,"操作记录","History"),"history",Action::ContextCommand("playlist:history".into())))
                .child(button("playlist-manage",l(locale,"批量管理","Manage"),"list-check", Action::ContextCommand("playlist:manage".into())))
                .child(button("playlist-group",l(locale,"合并显示同录音","Group recordings"),"list", Action::ContextCommand("playlist:group".into())))
                .child(button("playlist-clean",l(locale,"检查重复","Find duplicates"),"search", Action::ContextCommand("playlist:clean".into())))
            .manual("div", &["library-play-actions"], "manual-play-actions"))
        .manual("div", &["title-group"], "manual-title-group");
    let header = div().w_full().flex().flex_wrap().items_center().justify_between()
        .gap_x(px(24.)).gap_y(px(16.)).min_h(px(56.)).mb(px(14.)).pt(px(4.)).px(px(32.))
        .child(div().flex().items_end().min_w_0().child(title_group)
            .manual("div", &["header-left"], "manual-header-left"))
        .child(tools.child(css::ManualSearch { value: p.model.search_query.clone(), actions: p.actions.clone() })
            // Match SongList's 1 1 auto: wrap the whole tools group below
            // the title when its intrinsic width does not fit alongside it.
            .flex_grow(1.).flex_shrink_1().flex_basis(gpui::Length::Auto)
            .min_w_0().max_w_full().gap(px(10.))
            .manual("div", &["header-right"], "manual-header-right"))
        .manual("div", &["song-list-header"], "manual-header");
    let mut selection = div();
    if selected > 0 {
        let mut actions = div()
            .flex()
            .flex_wrap()
            .justify_end()
            .items_center()
            .gap(px(8.))
            .flex_1().min_w_0();
        let mut entries = vec![
            (
                "sl-bulk-all",
                l(locale, "选中全部查询结果", "Select All Results"),
                "",
                Action::SelectWholeCatalog,
            ),
            ("manual-batch-next",l(locale,"下一首播放","Play Next"),"list",Action::ContextCommand("manual:batch:next".into())),
            ("manual-invert",l(locale,"反选","Invert selection"),"list-check",Action::ContextCommand("playlist:invert".into())),
            ("manual-batch-pick",l(locale,"添加到歌单","Add to Playlist"),"plus",Action::ContextCommand("manual:batch:pick".into())),
            (
                "manual-batch-append",
                l(locale, "添加到播放队列", "Add to Play Queue"),
                "list",
                Action::ContextCommand("manual:batch:append".into()),
            ),
            (
                "sl-bulk-loudness",
                l(locale, "响度分析", "Loudness Analysis"),
                "chart-bar",
                Action::Maintenance(MaintenanceAction::AnalyzeSelected),
            ),
            (
                "manual-batch-favorite",
                l(locale, "切换应用收藏", "Toggle Favorite"),
                "heart",
                Action::ContextCommand("manual:batch:favorite".into()),
            ),
            (
                "sl-bulk-tags",
                l(locale, "编辑标签", "Edit Tags"),
                "tag",
                Action::Maintenance(MaintenanceAction::EditSelectedTags),
            ),
            (
                "manual-batch-remove",
                l(locale, "从歌单移除", "Remove from Playlist"),
                "minus-circle",
                Action::ContextCommand("manual:batch:remove".into()),
            ),
            (
                "playlist-move-first",
                l(locale, "移到开头", "Move to Top"),
                "angle-double-up",
                Action::ReorderPlaylistSelection { to_end: false },
            ),
            (
                "playlist-move-last",
                l(locale, "移到末尾", "Move to Bottom"),
                "angle-double-down",
                Action::ReorderPlaylistSelection { to_end: true },
            ),
            (
                "manual-batch-move",
                l(locale, "移动到歌单", "Move to Playlist"),
                "arrow-right-arrow-left",
                Action::ContextCommand("manual:batch:move-pick".into()),
            ),
            (
                "sl-bulk-remove",
                l(locale, "从音乐库移除", "Remove from Library"),
                "minus-circle",
                Action::Curation(crate::local_pages::CurationAction::BulkRemoveFromLibrary),
            ),
            (
                "sl-bulk-trash",
                l(locale, "移到回收站", "Move to Trash"),
                "trash",
                Action::Curation(crate::local_pages::CurationAction::BulkMoveToTrash),
            ),
        ];
        entries.push((
            "manual-batch-cancel",
            l(locale, "取消", "Cancel"),
            "times",
            Action::Curation(CurationAction::BulkClearSelection),
        ));
        for (id, label, icon, action) in entries {
            let color = if id == "sl-bulk-trash" {
                palette.danger
            } else {
                palette.fg
            };
            let classes: &[&str] = if id == "sl-bulk-trash" { &["selection-btn", "danger"] }
                else if id == "manual-batch-cancel" { &["selection-btn", "ghost"] }
                else { &["selection-btn"] };
            actions = actions.child(css::computed_interactive(
                catalog_table::control(id.into(), action, &p.actions).role(gpui::Role::Button)
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .min_h(px(28.))
                    .px(px(9.))
                    .rounded(px(7.))
                    .bg(palette.card_bg)
                    .text_size(px(12.))
                    .text_color(color)
                    .when(!icon.is_empty(), |d| {
                        d.child(div().text_size(px(12.)).child(css::Icon { glyph: icon, size: 12. })
                            .manual("i", &["pi"], format!("{id}-icon")))
                    })
                    .child(div().child(css::label(format!("{id}-label"), label))
                        .manual("span", &[], format!("{id}-copy"))),
                css::semantic("data-v-te-song-list", "button", classes), id.to_owned()));
        }
        selection = div()
            .mx(px(12.))
            .px(px(14.))
            .py(px(10.))
            .rounded(px(10.))
            .border_1()
            .border_color(palette.primary_line)
            .bg(palette.primary_soft)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(13.))
                    .child(css::label("manual-selection-count-label", if locale.is_en() {
                        format!("{selected} selected")
                    } else {
                        format!("已选择 {selected} 首")
                    }))
                    .manual("span", &["selection-count"], "manual-selection-count"),
            )
            .child(actions.manual("div", &["selection-actions"], "manual-selection-actions"));
    }
    let table = if total == 0 {
        let filtered = !p.model.search_query.trim().is_empty() || p.model.manual_view.filters.count() > 0;
        div().w_full().h(px(w.viewport_size().height.as_f32() * 0.6)).flex().flex_col()
            .items_center().justify_center().rounded(px(18.)).border_1().border_color(gpui::rgba(0xffffff94))
            .child(div().mb(px(16.)).child(
                twilight_ui::ThemeIcon::new(twilight_theme::ThemeIconSlot::LibraryEmpty)
                    .size(px(54.)).color(palette.fg_muted))
                .manual("div", &["empty-icon"], "manual-empty-icon"))
            .child(div().mb(px(8.)).text_size(px(18.)).font_weight(FontWeight::BOLD).text_color(palette.neutral_700)
                .child(css::label("manual-empty-title", if filtered { l(locale, "没有匹配的歌曲", "No matching songs") } else { l(locale, "暂无歌曲", "No songs yet") }))
                .manual("h3", &["empty-text"], "manual-empty-text"))
            .child(div().text_size(px(13.)).text_color(palette.fg_muted)
                .child(css::label("manual-empty-copy", if filtered {
                    l(locale, "请更改搜索内容或清除筛选条件。", "Try changing your search query or clearing filters.")
                } else {
                    l(locale, "从歌曲列表或播放队列中添加歌曲到这个歌单。", "Add tracks to this playlist from the song list or play queue.")
                }))
                .manual("p", &["empty-hint"], "manual-empty-hint"))
            .manual("div", &["empty-state"], "manual-empty").into_any_element()
    } else {
        div().w_full().flex_shrink_0().px(px(18.)).pt(px(12.)).pb(px(18.))
            .when(selected > 0 || p.selection.managing, |table| table.child(selection.manual("div", &["selection-toolbar"], "manual-selection")))
            .child(div().w_full().flex().flex_col()
                .child(div().w_full().flex_shrink_0().child(catalog_table::heading(selected > 0 || p.selection.managing, dark, cx))
                    .manual("thead", &[], "manual-thead"))
                .child(div().w_full().flex_shrink_0().child(css::rows(p, total, dark, cx))
                    .manual("tbody", &[], "manual-tbody"))
                .manual("table", &["track-table"], "manual-table"))
            .manual("div", &["track-table-wrapper"], "manual-table-wrapper").into_any_element()
    };
    let weak = cx.weak_entity();
    let drag_scroll = scroll.clone();
    let drag_owner = cx.weak_entity();
    let root = div().id(SharedString::from("manual-page-scroll")).relative().size_full()
        .overflow_y_scroll().overflow_x_hidden().scrollbar_width(px(gutter))
        .track_scroll(&scroll).px(px(padding)).pt(px(24.)).pb(px(132.))
        .on_drag_move::<catalog_table::ManualDrag>(move |event, window, cx| {
            let top = event.bounds.top().as_f32() + 48.;
            let bottom = event.bounds.bottom().as_f32() - 48.;
            let y = event.event.position.y.as_f32();
            let delta = if y < top { 48. } else if y > bottom { -48. } else { 0. };
            if delta != 0. {
                let old = drag_scroll.offset();
                drag_scroll.set_offset(point(old.x, (old.y + px(delta)).min(px(0.))));
                let _ = drag_owner.update(cx, |_, cx| cx.notify());
                window.refresh();
            }
        })
        .when_some(background, |root, background| root.bg(background))
        .on_scroll_wheel(move |_, _, cx| { let _ = weak.update(cx, |_, cx| cx.notify()); })
        .child(div().w_full().min_w_0().flex().flex_col().gap(px(8.))
            .child(header).child(table).manual("div", &["table-view"], "manual-table-view"))
        .child(gpui::canvas(move |_, w, cx| {
            let next = observed_scroll.max_offset().y > px(0.01);
            if next != *overflow.read(cx) {
                overflow.update(cx, |value, _| *value = next);
                w.request_layout_retry();
            }
        }, |_, _, _, _| {}).absolute().size_0());
    let mouse = w.mouse_position();
    let bounds = scroll.bounds();
    let scrollbar = twilight_ui::OverlayScrollbar::from_scroll_handle("manual-page-scrollbar", &scroll)
        .near(bounds.contains(&mouse) && mouse.x > bounds.right() - px(18.));
    css::application(div().relative().size_full()
        .child(css::manual_root(root))
        .child(div().absolute().top_0().right_0().bottom_0().w(px(10.)).child(scrollbar)))
        .into_any_element()
}

fn audited(id: impl Into<String>, child: impl IntoElement) -> Div {
    let key = id.into();
    div()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(key.clone(), bounds, cx);
        })
        .child(child)
}

#[derive(gpui::IntoElement)]
struct ManualSelectedBar {
    count: usize,
    manual: bool,
    actions: crate::local_pages::LocalPagesActions,
}

impl RenderOnce for ManualSelectedBar {
    fn render(self, _: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let locale = ActiveLocaleState::current(cx);
        let mut bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .min_w_0()
            .max_w(px(320.))
            .gap(px(4.));
        bar = bar.child(div().text_size(px(11.5)).child(if locale.is_en() {
            format!("{} selected", self.count)
        } else {
            format!("已选择 {} 首", self.count)
        }));
        for (key, label) in [
            (
                "manual-batch-append",
                l(locale, "添加到播放队列", "Add to Queue"),
            ),
            (
                "manual-batch-favorite",
                l(locale, "切换应用收藏", "Toggle Favorite"),
            ),
            ("manual-batch-pick",l(locale,"添加到歌单","Add to Playlist")),
            ("manual-batch-move-pick",l(locale,"移动到歌单","Move to Playlist")),
            (
                "manual-batch-remove",
                l(locale, "从歌单移除", "Remove from Playlist"),
            ),
            ("playlist-move-first", l(locale, "移到开头", "Move to Top")),
            (
                "playlist-move-last",
                l(locale, "移到末尾", "Move to Bottom"),
            ),
            ("manual-batch-cancel", l(locale, "取消", "Cancel")),
        ] {
            if !self.manual && !key.starts_with("playlist-move-") {
                continue;
            }
            let a = self.actions.clone();
            bar = bar.child(audited(
                key,
                BohrButton::new(key, label)
                    .size(BohrButtonSize::Sm)
                    .variant(BohrButtonVariant::Secondary)
                    .on_click(move |_, _, _| match key {
                        "playlist-move-first" | "playlist-move-last" => {
                            a.dispatch(&Action::ReorderPlaylistSelection {
                                to_end: key == "playlist-move-last",
                            })
                        }
                        _ => a.dispatch(&Action::ContextCommand(format!(
                            "manual:batch:{}",
                            key.trim_start_matches("manual-batch-")
                        ))),
                    }),
            ));
        }
        bar
    }
}

pub fn selected(p: &LocalPagesView) -> gpui::AnyElement {
    let count = p.selection.selected_count();
    if count == 0 {
        return div().into_any_element();
    }
    ManualSelectedBar {
        count,
        manual: is_manual_playlist(p),
        actions: p.actions.clone(),
    }
    .into_any_element()
}

pub fn sort(p: &LocalPagesView, w: &mut Window, cx: &mut Context<LocalPagesView>) -> Div {
    let locale = ActiveLocaleState::current(cx);
    if !is_manual_playlist(p) {
        let a = p.actions.clone();
        return div().child(
            BohrButton::new("playlist-sort", p.model.sort_label.clone())
                .on_click(move |_, _, _| a.dispatch(&Action::CycleSortOrder)),
        );
    }
    let (key, dir) = p
        .model
        .sort_label
        .strip_prefix("manual:")
        .and_then(|v| v.split_once(':'))
        .unwrap_or(match p.model.sort_label.as_str() {
            "名称 A-Z" | "Name A-Z" => ("title", "asc"),
            "名称 Z-A" | "Name Z-A" => ("title", "desc"),
            "艺术家" | "Artist" => ("artist", "asc"),
            "时长" | "Duration" => ("duration", "desc"),
            _ => ("playlist", "asc"),
        });
    let has_selection = p.selection.selected_count() > 0;
    let state = w.use_keyed_state("manual-sort-menu", cx, |_, _| 0u8);
    let menu_state = *state.read(cx);
    let pal = ActiveThemeState::try_global(cx).map(|t| t.palette.clone());
    let compact_bg = pal
        .as_ref()
        .map(|t| t.card_bg)
        .unwrap_or_else(|| gpui::rgba(0x1c1e24ff).into());
    let compact_fg = pal.as_ref().map(|t| t.fg).unwrap_or_else(gpui::Hsla::white);
    let compact_border = pal
        .as_ref()
        .map(|t| t.card_border)
        .unwrap_or_else(|| gpui::rgba(0xffffff24).into());

    let mut ui = div()
        .flex()
        .flex_wrap()
        .items_center()
        .min_w_0()
        .gap(px(if has_selection { 4. } else { 6. }))
        .when(has_selection, |d| d.max_w(px(156.)));

    for (i, id, value, opts) in [
        (
            1u8,
            "playlist-sort",
            key,
            vec![
                ("playlist", l(locale, "歌单顺序", "Playlist Order")),
                ("title", l(locale, "标题", "Title")),
                ("artist", l(locale, "歌手", "Artist")),
                ("album", l(locale, "专辑", "Album")),
                ("trackNumber", l(locale, "曲目号", "Track #")),
                ("duration", l(locale, "时长", "Duration")),
                ("format", l(locale, "格式", "Format")),
                ("sampleRate", l(locale, "采样率", "Sample Rate")),
                ("addedAt", l(locale, "加入时间", "Date Added")),
                ("lastPlayed", l(locale, "最近播放", "Last Played")),
            ],
        ),
        (
            2u8,
            "playlist-sort-direction",
            dir,
            vec![
                ("asc", l(locale, "升序", "Ascending")),
                ("desc", l(locale, "降序", "Descending")),
            ],
        ),
    ] {
        let open = state.clone();
        let close = state.clone();
        let a = p.actions.clone();
        let (owner, key, dir) = (cx.weak_entity(), key.to_owned(), dir.to_owned());
        let changed = owner.clone();
        let mut select = BohrSelect::new(
            id,
            value.to_owned(),
            opts.into_iter()
                .map(|(id, title)| SelectOption::new(id, title))
                .collect(),
        )
        .open(menu_state == i)
        .on_toggle(move |on, _, cx| {
            open.update(cx, |v, _| *v = if on { i } else { 0 });
            let _ = owner.update(cx, |_, cx| cx.notify());
        })
        .on_select(move |v, _, cx| {
            close.update(cx, |n, _| *n = 0);
            let _ = changed.update(cx, |_, cx| cx.notify());
            let cmd = if i == 1 {
                format!("manual:sort:{v}:{dir}")
            } else {
                format!("manual:sort:{key}:{v}")
            };
            a.dispatch(&Action::ContextCommand(cmd));
        });
        if has_selection {
            select = select
                .compact_surface(compact_bg, compact_fg, compact_border)
                .max_w(px(if i == 1 { 84. } else { 78. }));
        } else {
            select = select.max_w(px(if i == 1 { 104. } else { 86. }));
        }
        ui = ui.child(audited(id, select));
    }

    if let Some(pl) = &p.model.selected_playlist {
        let pid = pl.id.clone();
        let menu_open = matches!(menu_state, 3 | 4);
        let repair_preview = p
            .model
            .maintenance
            .playlist_repair_preview
            .as_ref()
            .filter(|pv| pv.playlist_id == pid);
        let has_preview = repair_preview.is_some();
        let popover_visible = menu_open || has_preview;

        let open_menu = state.clone();
        let owner_menu = cx.weak_entity();
        let trigger = audited(
            "playlist-lifecycle-menu",
            BohrButton::new(
                "playlist-lifecycle-menu",
                l(locale, "更多 ⌄", "More ⌄"),
            )
                .size(BohrButtonSize::Sm)
                .variant(BohrButtonVariant::Secondary)
                .active(popover_visible)
                .on_click(move |_, _, cx| {
                    let next = if menu_open { 0 } else { 3 };
                    open_menu.update(cx, |v, _| *v = next);
                    let _ = owner_menu.update(cx, |_, cx| cx.notify());
                }),
        );

        let mut trigger_wrap = div()
            .relative()
            .flex()
            .flex_col()
            .items_end()
            .child(trigger);

        if popover_visible {
            let export_fmt = p
                .model
                .maintenance
                .effective_playlist_export_format()
                .to_string();
            let open_exp = state.clone();
            let close_exp = state.clone();
            let outside_exp = state.clone();
            let owner_exp = cx.weak_entity();
            let changed_exp = owner_exp.clone();
            let owner_outside_exp = owner_exp.clone();
            let act_fmt = p.actions.clone();
            let export_select = BohrSelect::new(
                "playlist-export-format",
                export_fmt.clone(),
                playlist_export_format_options()
                    .into_iter()
                    .map(|(id, title)| SelectOption::new(id, title))
                    .collect(),
            )
            .open(menu_state == 4)
            .on_toggle(move |on, _, cx| {
                open_exp.update(cx, |v, _| *v = if on { 4 } else { 3 });
                let _ = owner_exp.update(cx, |_, cx| cx.notify());
            })
            .on_menu_outside(move |_, _, cx| {
                outside_exp.update(cx, |v, _| {
                    if *v == 4 {
                        *v = 3;
                    }
                });
                let _ = owner_outside_exp.update(cx, |_, cx| cx.notify());
            })
            .on_select(move |v, _, cx| {
                let next = v.to_string();
                close_exp.update(cx, |n, _| *n = 3);
                let _ = changed_exp.update(cx, |view, cx| {
                    view.model.maintenance.playlist_export_format = next.clone();
                    cx.notify();
                });
                act_fmt.dispatch(&Action::Maintenance(
                    MaintenanceAction::SetPlaylistExportFormat(next),
                ));
            });

            let act_export = p.actions.clone();
            let pid_export = pid.clone();
            let fmt_export = export_fmt;
            let close_export = state.clone();
            let owner_export = cx.weak_entity();

            let act_cover = p.actions.clone();
            let pid_cover = pid.clone();
            let close_cover = state.clone();
            let owner_cover = cx.weak_entity();

            let act_import = p.actions.clone();
            let pid_import = pid.clone();
            let close_import = state.clone();
            let owner_import = cx.weak_entity();

            let act_repair = p.actions.clone();
            let pid_repair = pid.clone();

            let muted_fg = pal
                .as_ref()
                .map(|t| t.fg_muted)
                .unwrap_or_else(|| gpui::rgb(0x94a3b8).into());
            let notice_fg = pal
                .as_ref()
                .map(|t| t.primary)
                .unwrap_or_else(|| gpui::rgb(0x60a5fa).into());
            let notice_bg = pal
                .as_ref()
                .map(|t| t.primary_soft)
                .unwrap_or_else(|| gpui::rgba(0x2563eb22).into());

            let mut popover = PopoverSurface::new("playlist-lifecycle-popover")
                .w(px(300.))
                .padding(px(12.))
                .gap(px(10.))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(muted_fg)
                                .child(l(locale, "导出歌单", "Export Playlist")),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(audited("playlist-export-format", export_select)),
                                )
                                .child(audited(
                                    "playlist-export-btn",
                                    BohrButton::new(
                                        "playlist-export-btn",
                                        l(locale, "导出", "Export"),
                                    )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Primary)
                                        .on_click(move |_, _, cx| {
                                            close_export.update(cx, |v, _| *v = 0);
                                            let _ = owner_export.update(cx, |_, cx| cx.notify());
                                            act_export.dispatch(&Action::Maintenance(
                                                MaintenanceAction::ExportManualPlaylist {
                                                    playlist_id: pid_export.clone(),
                                                    format: fmt_export.clone(),
                                                },
                                            ));
                                        }),
                                )),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(muted_fg)
                                .child(l(locale, "歌单工具", "Playlist Tools")),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.))
                                .child(audited(
                                    "playlist-cover-btn",
                                    BohrButton::new(
                                        "playlist-cover-btn",
                                        l(locale, "封面", "Cover"),
                                    )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Secondary)
                                        .on_click(move |_, _, cx| {
                                            close_cover.update(cx, |v, _| *v = 0);
                                            let _ = owner_cover.update(cx, |_, cx| cx.notify());
                                            act_cover.dispatch(&Action::Maintenance(
                                                MaintenanceAction::PickPlaylistCover {
                                                    playlist_id: pid_cover.clone(),
                                                },
                                            ));
                                        }),
                                ))
                                .child(audited(
                                    "playlist-import-file-btn",
                                    BohrButton::new(
                                        "playlist-import-file-btn",
                                        l(locale, "导入文件", "Import File"),
                                    )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Secondary)
                                        .on_click(move |_, _, cx| {
                                            close_import.update(cx, |v, _| *v = 0);
                                            let _ = owner_import.update(cx, |_, cx| cx.notify());
                                            act_import.dispatch(&Action::Maintenance(
                                                MaintenanceAction::ImportPlaylistFile {
                                                    playlist_id: pid_import.clone(),
                                                },
                                            ));
                                        }),
                                ))
                                .child(audited(
                                    "playlist-repair-folder",
                                    BohrButton::new(
                                        "playlist-repair-folder",
                                        l(locale, "修复缺失", "Repair Missing"),
                                    )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Secondary)
                                        .disabled(p.model.maintenance.playlist_repair_busy)
                                        .on_click(move |_, _, _| {
                                            act_repair.dispatch(&Action::Maintenance(
                                                MaintenanceAction::PickRepairFolder {
                                                    playlist_id: pid_repair.clone(),
                                                },
                                            ));
                                        }),
                                )),
                        ),
                );

            if let Some(preview) = repair_preview {
                let reloc_count = preview.relocations.len();
                let act_commit = p.actions.clone();
                let act_dismiss = p.actions.clone();
                let close_dismiss = state.clone();
                let owner_dismiss = cx.weak_entity();
                popover = popover.child(
                    div()
                        .w_full()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(8.0))
                        .bg(notice_bg)
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(notice_fg)
                                .child(if locale.is_en() {
                                    format!(
                                        "Repair preview: {reloc_count} fixable · {} ambiguous · {} unresolved",
                                        preview.ambiguous_count, preview.unresolved_count
                                    )
                                } else {
                                    format!(
                                        "修复预览：可修复 {reloc_count} 首 · 歧义 {} · 未解决 {}",
                                        preview.ambiguous_count, preview.unresolved_count
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(audited(
                                    "playlist-repair-commit",
                                    BohrButton::new(
                                        "playlist-repair-commit",
                                        if locale.is_en() {
                                            format!("Apply Repair ({reloc_count})")
                                        } else {
                                            format!("应用修复 ({reloc_count})")
                                        },
                                    )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Primary)
                                    .disabled(
                                        p.model.maintenance.playlist_repair_busy
                                            || reloc_count == 0,
                                    )
                                    .on_click(
                                        move |_, _, _| {
                                            act_commit.dispatch(&Action::Maintenance(
                                                MaintenanceAction::CommitPlaylistRepair,
                                            ));
                                        },
                                    ),
                                ))
                                .child(audited(
                                    "playlist-repair-dismiss",
                                    BohrButton::new(
                                        "playlist-repair-dismiss",
                                        l(locale, "取消", "Cancel"),
                                    )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Ghost)
                                        .on_click(move |_, _, cx| {
                                            close_dismiss.update(cx, |v, _| *v = 0);
                                            let _ = owner_dismiss.update(cx, |_, cx| cx.notify());
                                            act_dismiss.dispatch(&Action::Maintenance(
                                                MaintenanceAction::ClosePlaylistRepair,
                                            ));
                                        }),
                                )),
                        ),
                );
            } else if let Some(msg) = p
                .model
                .maintenance
                .playlist_action_notice
                .as_deref()
                .filter(|s| !s.trim().is_empty())
            {
                popover = popover.child(
                    div()
                        .w_full()
                        .px(px(9.0))
                        .py(px(6.0))
                        .rounded(px(7.0))
                        .bg(notice_bg)
                        .text_size(px(11.5))
                        .text_color(notice_fg)
                        .child(msg.to_string()),
                );
            }

            let close_outside = state.clone();
            let owner_outside = cx.weak_entity();
            trigger_wrap = trigger_wrap.child(
                div().size_0().child(
                    deferred(
                        anchored()
                            .snap_to_window()
                            .anchor(Anchor::TopRight)
                            .offset(point(px(0.), px(6.)))
                            .child(
                                div()
                                    .occlude()
                                    .when(menu_state == 3 && !has_preview, |el| {
                                        el.on_mouse_down_out(move |_, _, cx| {
                                            close_outside.update(cx, |v, _| *v = 0);
                                            let _ = owner_outside.update(cx, |_, cx| cx.notify());
                                        })
                                    })
                                    .child(popover),
                            ),
                    )
                    .with_priority(5),
                ),
            );
        }

        ui = ui.child(trigger_wrap);
    }

    ui
}
