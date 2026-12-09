use super::*;
use crate::view_model::QueueRowEdit;
use gpui::{App, Context, FocusHandle, KeyDownEvent, Render, RenderOnce, SharedString, Window};

#[derive(IntoElement)]
struct QueueRow {
    locale: twilight_core::AppLocale,
    row: QueueRowViewModel,
    current: bool,
    bars: PlayingBarsIndicator,
    colors: [Hsla; 4],
    actions: ShellActions,
    queue: QueueDrawerState,
}
impl RenderOnce for QueueRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = SharedString::from(format!("queue-focus-{}", self.row.queue_entry_id));
        let focus = window
            .use_keyed_state(id, cx, |_, cx| cx.focus_handle().tab_stop(false))
            .read(cx)
            .clone();
        let focused = focus.contains_focused(window, cx);
        let controls: Vec<_> = ["play", "next", "append", "playlist", "remove"]
            .into_iter()
            .map(|name| {
                let id =
                    SharedString::from(format!("queue-control-{name}-{}", self.row.queue_entry_id));
                let handle = window
                    .use_keyed_state(id, cx, |_, cx| cx.focus_handle())
                    .read(cx)
                    .clone();
                let observed = format!("q-focused-{name}-{}", self.row.queue_entry_id);
                if cx
                    .try_global::<twilight_ui::audit::NativeUiAudit>()
                    .is_some()
                {
                    let is_focused = handle.is_focused(window);
                    cx.update_global::<twilight_ui::audit::NativeUiAudit, _>(|audit, _| {
                        audit.elements.remove(&observed);
                        if is_focused {
                            audit.elements.insert(observed, Vec::new());
                        }
                    });
                }
                handle
            })
            .collect();
        let [ink, muted, accent, soft] = self.colors;
        let dark = twilight_ui::ActiveThemeState::try_global(cx).is_some_and(|t| t.palette.is_dark);
        row_content(
            self.locale,
            &self.row,
            self.current,
            self.bars,
            ink,
            muted,
            accent,
            soft,
            &self.actions,
            &self.queue,
            focus,
            focused,
            &controls,
            dark,
        )
    }
}

#[derive(Clone)]
struct QueueDrag {
    queue_id: String,
    revision: u64,
    entry_id: String,
    label: String,
}
impl Render for QueueDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .p_2()
            .rounded_md()
            .bg(rgb(0x252936))
            .text_color(rgb(0xffffff))
            .child(self.label.clone())
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_queue_row(
    locale: twilight_core::AppLocale,
    row: &QueueRowViewModel,
    is_current: bool,
    bars: PlayingBarsIndicator,
    ink: Hsla,
    muted: Hsla,
    accent: Hsla,
    soft: Hsla,
    actions: &ShellActions,
    queue: &QueueDrawerState,
) -> AnyElement {
    QueueRow {
        locale,
        row: row.clone(),
        current: is_current,
        bars,
        colors: [ink, muted, accent, soft],
        actions: actions.clone(),
        queue: queue.clone(),
    }
    .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn row_content(
    locale: twilight_core::AppLocale,
    row: &QueueRowViewModel,
    is_current: bool,
    bars: PlayingBarsIndicator,
    ink: Hsla,
    muted: Hsla,
    accent: Hsla,
    soft: Hsla,
    actions: &ShellActions,
    queue: &QueueDrawerState,
    focus: FocusHandle,
    focused: bool,
    controls: &[FocusHandle],
    dark: bool,
) -> AnyElement {
    let is_en = locale == twilight_core::AppLocale::EnUs;
    let busy = queue.busy;
    let playable = !busy && !row.unavailable;
    let group = SharedString::from(format!("q-row-grp-{}", row.queue_entry_id));
    let target = QueueDrag {
        queue_id: queue.queue_id.clone(),
        revision: queue.revision,
        entry_id: row.queue_entry_id.clone(),
        label: row.title.clone(),
    };
    let move_action = |target: QueueDrag, edit| ShellAction::QueueEditEntry {
        queue_id: target.queue_id,
        revision: target.revision,
        entry_id: target.entry_id,
        edit,
    };
    let keyboard = target.clone();
    let keyboard_actions = actions.clone();
    let drop_target = target.clone();
    let drop_actions = actions.clone();
    let play_actions = actions.clone();
    let play_target = target.clone();
    let index = div()
        .w(px(26.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(muted.opacity(0.82))
        .when(is_current, |d| {
            d.child(bars)
        })
        .when(!is_current, |d| d.child((row.index + 1).to_string()));
    let play = div()
        .on_children_prepainted({
            let id = format!("q-play-{}", row.queue_entry_id);
            move |b, _, cx| twilight_ui::audit::record(id.clone(), b, cx)
        })
        .id(SharedString::from(format!("q-play-{}", row.queue_entry_id)))
        .role(gpui::Role::Button)
        .aria_label(if is_en {
            format!("Play {} - {}", row.title, row.artist)
        } else {
            format!("播放 {} - {}", row.title, row.artist)
        })
        .focusable()
        .tab_stop(playable)
        .track_focus(&controls[0].clone().tab_stop(playable))
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .items_center()
        .gap(px(11.))
        .rounded(px(8.))
        .border(px(0.))
        .border_color(gpui::transparent_black())
        .focus_visible(move |d| d.border_color(accent))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            if playable {
                play_actions.dispatch(&move_action(play_target.clone(),QueueRowEdit::Play));
            }
        })
        .child(index)
        .child(
            div()
                .size(px(38.))
                .flex_shrink_0()
                .rounded(px(12.))
                .shadow(vec![gpui::BoxShadow {
                    color: rgb(0x0f172a).opacity(0.14).into(),
                    offset: gpui::point(px(0.), px(4.)),
                    blur_radius: px(12.),
                    spread_radius: px(0.),
                    inset: false,
                }])
                .child(crate::hub_pages::search_page::cover_image(
                    row.cover_url.as_deref(),
                    px(38.),
                    px(12.),
                    dark,
                )),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .when(row.unavailable, |d| d.opacity(0.65))
                .child(
                    div()
                        .truncate()
                        .text_size(px(13.))
                        .line_height(px(17.55))
                        .font_weight(if is_current {
                            FontWeight::BOLD
                        } else {
                            FontWeight::SEMIBOLD
                        })
                        .text_color(if is_current { accent } else { ink })
                        .child(row.title.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(11.5))
                        .line_height(px(18.975))
                        .mt(px(2.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(muted)
                        .child(row.artist.clone()),
                ),
        );
    let mut tools = div().flex().gap(px(3.)).items_center().flex_shrink_0();
    for (index, (name, label, icon, edit)) in [
        (
            "next",
            if is_en { "Play next" } else { "下一首播放" },
            "step-forward",
            Some(QueueRowEdit::Duplicate { next: true }),
        ),
        (
            "append",
            if is_en { "Add to end of queue" } else { "添加到队尾" },
            "plus",
            Some(QueueRowEdit::Duplicate { next: false }),
        ),
        (
            "playlist",
            if is_en { "Add to playlist" } else { "添加到歌单" },
            "list-check",
            None,
        ),
        (
            "remove",
            if is_en { "Remove from queue" } else { "从队列移除" },
            "times",
            None,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let action = edit
            .map(|edit| move_action(target.clone(), edit))
            .unwrap_or_else(|| {
                if name == "playlist" {
                    ShellAction::QueueAddEntryToPlaylist {
                        queue_id: target.queue_id.clone(),
                        revision: target.revision,
                        entry_id: target.entry_id.clone(),
                    }
                } else {
                    move_action(target.clone(),QueueRowEdit::Remove)
                }
            });
        let actions = actions.clone();
        let enabled = !busy && (name == "remove" || !row.unavailable);
        let id = format!("q-{name}-{}", row.queue_entry_id);
        let audit = id.clone();
        let tool_bg = ink.opacity(0.05);
        let hover_bg = if name == "remove" {
            rgb(0xdc2626).opacity(0.1).into()
        } else {
            accent.opacity(0.14)
        };
        tools = tools.child(
            div()
                .on_children_prepainted(move |b, _, cx| {
                    twilight_ui::audit::record(audit.clone(), b, cx)
                })
                .id(SharedString::from(id))
                .role(gpui::Role::Button)
                .aria_label(format!("{label} {}", row.title))
                .focusable()
                .tab_stop(enabled)
                .track_focus(&controls[index + 1].clone().tab_stop(enabled))
                .size(px(28.))
                .rounded_full()
                .bg(tool_bg)
                .flex()
                .items_center()
                .justify_center()
                .opacity(if focused { 1. } else { 0. })
                .group_hover(group.clone(), |d| d.opacity(1.))
                .focus_visible(move |d| d.opacity(1.).border_1().border_color(accent))
                .hover(move |d| d.bg(hover_bg))
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    if enabled {
                        actions.dispatch(&action);
                    }
                })
                .child(if name == "next" {
                    ThemeIcon::new(ThemeIconSlot::PlaybackNext)
                        .size(px(11.))
                        .color(muted)
                        .into_any_element()
                } else {
                    twilight_ui::icons::prime_icon(icon, px(11.), muted)
                }),
        );
    }
    div()
        .id(SharedString::from(format!("q-row-{}", row.queue_entry_id)))
        .track_focus(&focus)
        .group(group)
        .role(gpui::Role::ListItem)
        .h(px(PLAYBACK_QUEUE_ROW_HEIGHT_PX))
        .w_full()
        .px(px(10.))
        .gap(px(11.))
        .flex()
        .items_center()
        .rounded(px(14.))
        .border_1()
        .border_color(if is_current {
            accent.opacity(0.16)
        } else {
            gpui::transparent_black()
        })
        .when(is_current, |d| {
            d.bg(gpui::linear_gradient(
                90.,
                gpui::linear_color_stop(accent.opacity(0.13), 0.),
                gpui::linear_color_stop(accent.opacity(0.04), 1.),
            ))
        })
        .hover(move |d| if is_current { d } else { d.bg(soft) })
        .when(!busy, |d| {
            d.on_drag(target, |value, _, _, cx| cx.new(|_| value.clone()))
                .drag_over::<QueueDrag>(move |d, _, _, _| d.border_color(accent))
        })
        .on_drop(move |drag: &QueueDrag, _, cx| {
            cx.stop_propagation();
            if !busy
                && drag.queue_id == drop_target.queue_id
                && drag.revision == drop_target.revision
                && drag.entry_id != drop_target.entry_id
            {
                drop_actions.dispatch(&move_action(
                    drag.clone(),
                    QueueRowEdit::MoveBefore(Some(drop_target.entry_id.clone())),
                ));
            }
        })
        .on_key_down(move |e: &KeyDownEvent, w, cx| {
            let m = e.keystroke.modifiers;
            twilight_ui::audit::record(
                format!("q-key-{}-{}", keyboard.entry_id, e.keystroke.key),
                Vec::new(),
                cx,
            );
            if m.alt
                && !m.control
                && !m.platform
                && !m.shift
                && matches!(e.keystroke.key.as_str(), "up" | "down")
            {
                w.prevent_default();
                cx.stop_propagation();
                if !busy && !e.is_held {
                    keyboard_actions.dispatch(&move_action(
                        keyboard.clone(),
                        QueueRowEdit::MoveBy(if e.keystroke.key == "up" { -1 } else { 1 }),
                    ));
                }
            }
        })
        .child(play)
        .child(tools)
        .into_any_element()
}
