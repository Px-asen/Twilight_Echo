//! The native QueueSavePlaylistDialog keeps the source form's geometry and focus cycle.
use super::*;

struct FocusScope {
    root: FocusHandle,
    input: FocusHandle,
    cancel: FocusHandle,
    confirm: FocusHandle,
    previous: Option<FocusHandle>,
}

fn button(
    id: &'static str,
    label: &'static str,
    focus: &FocusHandle,
    disabled: bool,
    primary: bool,
    p: &BohrPalette,
    border: gpui::Pixels,
) -> gpui::Stateful<gpui::Div> {
    div()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(id.into(), b, cx))
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label)
        .track_focus(&focus.clone().tab_stop(!disabled))
        .focusable()
        .tab_stop(!disabled)
        .relative()
        .px(px(16.))
        .py(px(9.))
        .border(border)
        .border_color(if primary { p.primary } else { p.neutral_300 })
        .rounded(px(9.))
        .bg(if primary { p.primary } else { p.card_bg })
        .text_color(if primary {
            if p.is_dark {
                rgb(0x181818).into()
            } else {
                gpui::Hsla::white()
            }
        } else {
            p.neutral_900
        })
        .text_size(px(14.))
        .line_height(px(23.1))
        .font_weight(FontWeight::NORMAL)
        .when(disabled, |d| d.opacity(0.5))
        .when(!disabled, |d| d.cursor_pointer())
        .focus_visible(|s| {
            s.shadow(vec![BoxShadow {
                color: p.primary,
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(2.),
                inset: false,
            }])
        })
        .child(label)
}

pub(super) fn render(
    host: &DialogsHostView,
    window: &mut Window,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let pending = host.model.queue_save_pending || host.model.playlist_save_pending;
    let disabled = pending || host.model.playlist_name_input.trim().is_empty();
    let border = px(window.scale_factor().floor() / window.scale_factor());
    let state = window.use_keyed_state("queue-save-focus-scope", cx, |window, cx| {
        cx.on_release_in(window, |state: &mut FocusScope, window, cx| {
            if state.root.contains_focused(window, cx) || window.focused(cx).is_none() {
                if let Some(previous) = state.previous.as_ref().filter(|f| f.is_rendered(window)) {
                    window.focus(previous, cx);
                }
            }
        })
        .detach();
        FocusScope {
            root: cx.focus_handle().tab_stop(false),
            input: cx.focus_handle(),
            cancel: cx.focus_handle(),
            confirm: cx.focus_handle(),
            previous: window.focused(cx),
        }
    });
    let focus = state.read(cx);
    let (root, input, cancel, confirm) = (
        focus.root.clone(),
        focus.input.clone(),
        focus.cancel.clone(),
        focus.confirm.clone(),
    );
    let mut order = Vec::new();
    if !pending {
        order.push(input.clone());
    }
    order.push(cancel.clone());
    if !disabled {
        order.push(confirm.clone());
    }
    let entity = cx.entity();
    let edit = host.actions.clone();
    let submit = host.actions.clone();
    let escape = host.actions.clone();
    let cancel_action = host.actions.clone();
    let confirm_action = host.actions.clone();
    let backdrop = host.actions.clone();
    let key_escape = host.actions.clone();
    let input_focused = input.is_focused(window);
    let field = BohrInput::new("dlg-text-input", host.model.playlist_name_input.clone())
        .max_length(80)
        .select_on_mount(true)
        .disabled(pending)
        .track_focus(input)
        .font_size(14.)
        .h(px(43.1) + border * 2.)
        .border(border)
        .border_color(p.neutral_300)
        .rounded(px(9.))
        .bg(p.card_bg)
        .text_color(p.neutral_900)
        .shadow(vec![])
        .on_change(move |text, _, cx| {
            entity.update(cx, |this, cx| {
                this.model.playlist_name_input = text.clone();
                this.model.queue_save_error.clear();
                cx.notify();
            });
            edit.dispatch(&DialogsAction::SetInputText {
                dialog: DialogKind::QueueSavePlaylist,
                value: text,
            });
        })
        .on_submit(move |value, _, _| {
            if !pending && !value.trim().is_empty() {
                submit.dispatch(&DialogsAction::ConfirmModal(DialogKind::QueueSavePlaylist));
            }
        })
        .on_cancel(move |_, _| escape.dispatch(&DialogsAction::DismissModal));
    let field = div().relative().child(field).when(input_focused, |d| {
        d.child(
            div()
                .absolute()
                .inset(px(-5.))
                .rounded(px(14.))
                .border(px(2.))
                .border_color(p.primary),
        )
    });
    let mut form = div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .mb(px(8.))
                .text_size(px(20.))
                .line_height(px(23.6))
                .font_weight(FontWeight::BOLD)
                .child(l(locale, "将队列存为歌单", "Save Queue as Playlist")),
        )
        .child(div().text_size(px(14.)).line_height(px(23.1)).child(l(
            locale,
            "歌单名称",
            "Playlist Name",
        )))
        .child(field)
        .child(div().text_size(px(14.)).line_height(px(22.4)).child(l(
            locale,
            "同名普通歌单会追加歌曲，重复曲目只保留一首。",
            "Matching standard playlists will append new tracks without duplicates.",
        )));
    if !host.model.queue_save_error.is_empty() {
        form = form.child(
            div()
                .text_size(px(14.))
                .line_height(px(22.4))
                .text_color(p.danger)
                .child(host.model.queue_save_error.clone()),
        );
    }
    if pending {
        form = form.child(div().text_size(px(14.)).line_height(px(22.4)).child(l(
            locale,
            "正在读取完整队列…",
            "Loading full queue…",
        )));
    }
    form = form.child(
        div()
            .mt(px(12.))
            .flex()
            .justify_end()
            .gap(px(10.))
            .child(
                button(
                    "dlg-cancel",
                    l(locale, "取消", "Cancel"),
                    &cancel,
                    false,
                    false,
                    &p,
                    border,
                )
                .on_click(move |_, _, _| cancel_action.dispatch(&DialogsAction::DismissModal)),
            )
            .child(
                button(
                    "dlg-confirm",
                    if pending {
                        l(locale, "保存中…", "Saving…")
                    } else {
                        l(locale, "保存歌单", "Save Playlist")
                    },
                    &confirm,
                    disabled,
                    true,
                    &p,
                    border,
                )
                .when(!disabled, |d| {
                    d.on_click(move |_, _, _| {
                        confirm_action
                            .dispatch(&DialogsAction::ConfirmModal(DialogKind::QueueSavePlaylist))
                    })
                }),
            ),
    );
    let panel = div()
        .id("queue-save-dialog")
        .role(gpui::Role::Dialog)
        .aria_label(l(locale, "将队列存为歌单", "Save Queue as Playlist"))
        .w(px(420.))
        .max_w_full()
        .p(px(26.))
        .border(border)
        .border_color(p.neutral_300)
        .rounded(px(20.))
        .bg(p.card_bg)
        .text_color(p.neutral_900)
        .shadow(vec![BoxShadow {
            color: rgba(0x00000033).into(),
            offset: point(px(0.), px(24.)),
            blur_radius: px(80.),
            spread_radius: px(0.),
            inset: false,
        }])
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(form);
    div()
        .id("queue-save-overlay")
        .absolute()
        .inset_0()
        .size_full()
        .track_focus(&root)
        .tab_group()
        .flex()
        .items_center()
        .justify_center()
        .p(px(20.))
        .child(div().absolute().inset_0().bg(rgba(0x00000066)))
        .on_click(move |_, _, _| backdrop.dispatch(&DialogsAction::DismissModal))
        .capture_key_down(move |event, w, cx| {
            if event.keystroke.key == "tab" {
                let at = order.iter().position(|f| f.is_focused(w));
                let next = if event.keystroke.modifiers.shift {
                    at.map_or(order.len() - 1, |i| (i + order.len() - 1) % order.len())
                } else {
                    at.map_or(0, |i| (i + 1) % order.len())
                };
                w.focus(&order[next], cx);
                w.prevent_default();
                cx.stop_propagation();
            }
        })
        .on_key_down(move |event, w, cx| {
            if event.keystroke.key == "escape" {
                key_escape.dispatch(&DialogsAction::DismissModal);
                w.prevent_default();
                cx.stop_propagation();
            }
        })
        .child(panel)
        .into_any_element()
}
