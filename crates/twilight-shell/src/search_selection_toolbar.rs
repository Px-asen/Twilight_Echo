//! StreamingSearch's bounded selection toolbar uses its own scoped CSS, not the hub button theme.
use super::*;
use twilight_theme::native_style::{ComputedStyle, Length};
use twilight_ui::native_style_paint::{StyleMetrics, apply};

fn styled<T: Styled>(d: T, css: &ComputedStyle, w: &Window) -> T {
    apply(
        d,
        &css.generated_paint_patch(),
        StyleMetrics {
            viewport: [
                w.viewport_size().width.as_f32(),
                w.viewport_size().height.as_f32(),
            ],
            font_px: css.font_px,
            root_font_px: w.rem_size().as_f32(),
            current_color: w.text_style().color,
        },
    )
}

pub(super) fn render(
    locale: twilight_ui::UiLocale,
    model: &StreamingPageModel,
    actions: &StreamingActions,
    paper: Paper,
    w: &mut Window,
    cx: &mut App,
) -> Div {
    let root = ink::results(w, cx)
        .descendant(row_motion::node("div", &["search-results-content"]))
        .descendant(row_motion::node("div", &["detail-content"]))
        .descendant(row_motion::node("div", &["track-table-wrapper"]));
    let node = row_motion::node("div", &["selection-toolbar"]);
    let css = root.compute(node.clone());
    let toolbar = root.descendant(node);
    let count_node = row_motion::node("span", &["selection-count"]);
    let count_css = toolbar.compute(count_node);
    let actions_node = row_motion::node("div", &["selection-actions"]);
    let actions_css = toolbar.compute(actions_node.clone());
    let buttons = toolbar.descendant(actions_node);
    let count = model.selected_track_ids.len();
    let all_liked = model
        .search_tracks
        .iter()
        .filter(|r| model.selected_track_ids.contains(&r.id))
        .all(|r| r.liked);
    let mut group = styled(
        div()
            .flex()
            .flex_wrap()
            .justify_end()
            .items_center()
            .gap(px(8.)),
        &actions_css,
        w,
    );
    let enabled = !model.search_status.busy;
    for (id, icon, label, class, show, action) in [
        (
            "search-batch-favorite",
            if all_liked { "heart-fill" } else { "heart" },
            if all_liked {
                twilight_ui::l(locale, "移出应用收藏", "Remove from Favorites")
            } else {
                twilight_ui::l(locale, "加入应用收藏", "Add to Favorites")
            },
            "",
            true,
            StreamingAction::BatchFavoriteSelected,
        ),
        (
            "search-batch-playlist",
            "list",
            twilight_ui::l(locale, "添加到歌单", "Add to Playlist"),
            "",
            true,
            StreamingAction::AddTracksToPlaylist {
                track_ids:model.search_tracks.iter().filter(|r|model.selected_track_ids.contains(&r.id)).map(|r|r.id.clone()).collect(),
                playlist_id:None,new_name:None,
            },
        ),
        (
            "search-batch-delete",
            "trash",
            twilight_ui::l(locale, "删除", "Delete"),
            "danger",
            true,
            StreamingAction::BatchDeleteLocalSelected,
        ),
        (
            "search-clear-selection",
            "times",
            twilight_ui::l(locale, "取消", "Cancel"),
            "ghost",
            true,
            StreamingAction::ClearSelection,
        ),
    ] {
        if !show {
            continue;
        }
        let enabled = enabled || id == "search-clear-selection";
        let classes = if class.is_empty() {
            vec!["selection-btn"]
        } else {
            vec!["selection-btn", class]
        };
        let focus = make_focus_handle(id, w, cx);
        let mut n = row_motion::node("button", &classes);
        n.state.focus = enabled && focus.is_focused(w);
        n.state.focus_visible = n.state.focus && w.last_input_was_keyboard();
        n.state.disabled = !enabled;
        let css = buttons.compute(n.clone());
        let visible = n.state.focus_visible;
        let min_height = css
            .properties
            .get("min-height")
            .and_then(|s| Length::parse(s))
            .and_then(|v| if let Length::Px(n) = v { Some(n) } else { None })
            .unwrap_or(28.);
        let bus = actions.clone();
        let base = audited(id.into())
            .flex()
            .items_center()
            .flex_shrink_0()
            .justify_center()
            .min_h(px(min_height))
            .rounded(px(8.))
            .px(px(10.))
            .gap(px(8.))
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .role(gpui::Role::Button)
            .aria_label(label)
            .when(enabled, |d| {
                d.track_focus(&focus)
                    .tab_stop(true)
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        bus.emit(&action);
                        cx.stop_propagation();
                    })
            });
        let (button, tint) = ink::paint(styled(base, &css, w), &buttons, n, id, enabled, w, cx);
        group = group.child(row_motion::outline(
            button
                .child(prime_icon(icon, px(css.font_px), tint))
                .child(label),
            &css,
            id,
            visible,
            cx,
        ));
    }
    let count = if locale.is_en() {
        format!("{count} selected")
    } else {
        format!("已选择 {count} 首")
    };
    let element = styled(
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .px(px(14.))
            .py(px(10.))
            .rounded(px(12.)),
        &css,
        w,
    );
    let label = styled(
        div()
            .whitespace_nowrap()
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD),
        &count_css,
        w,
    );
    element
        .when(twilight_ui::ActiveThemeState::for_window(w, cx)
            .is_some_and(twilight_ui::ActiveThemeState::floating_controls_glass), |bar| {
            bar.relative().bg(gpui::transparent_black()).child(
                twilight_ui::LiquidGlassBox::reading_panel("selection-lens", px(12.))
                    .absolute().inset_0().size_full().box_shadows(Vec::new())
            )
        })
        .when(
            css.properties
                .get("border-top-width")
                .is_some_and(|w| w == "1px"),
            |d| d.border(paper.border),
        )
        .on_children_prepainted(|b, _, cx| {
            twilight_ui::audit::record("search-selection-content".into(), b, cx)
        })
        .child(label.child(count))
        .child(group)
}
