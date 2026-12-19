use super::*;

impl DialogsHostView {
    pub(super) fn render_playlist_dialog(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let mode = self.model.playlist_dialog_mode;
        let create = mode == PlaylistDialogMode::CreateLibrary;
        let glass_create = matches!(
            mode,
            PlaylistDialogMode::Create | PlaylistDialogMode::CreateAlbum
        );
        let aggregate = mode == PlaylistDialogMode::CreateAggregateMembers;
        let moving = mode == PlaylistDialogMode::Move;
        let pending = self.model.playlist_save_pending;
        let palette = cx.global::<twilight_ui::ActiveThemeState>().palette.clone();
        let stroke = px(window.scale_factor().floor() / window.scale_factor());
        let focus = window
            .use_keyed_state("playlist-dialog-focus", cx, |window, cx| {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                focus
            })
            .read(cx)
            .clone();
        if moving && !focus.contains_focused(window, cx) {
            window.focus(&focus, cx);
        }
        let edit = self.actions.clone();
        let submit = self.actions.clone();
        let cancel = self.actions.clone();
        let dismiss = self.actions.clone();
        let escape = self.actions.clone();
        let move_menu = window.use_keyed_state("playlist-move-menu", cx, |_, _| false);
        let menu_open = *move_menu.read(cx);
        let keyboard = self.actions.clone();
        let choices = self.model.playlist_move_choices.clone();
        let choice_index = choices
            .iter()
            .position(|(id, _)| *id == self.model.playlist_move_target)
            .unwrap_or(0);
        let menu_keyboard = move_menu.clone();
        let mut panel = div()
            .id("playlist-action-panel")
            .w(px(if glass_create { 380. } else { 400. }))
            .max_w_full()
            .p(px(if aggregate {
                22.
            } else if glass_create {
                28.
            } else if create {
                22.
            } else {
                24.
            }))
            .rounded(px(if aggregate {
                8.
            } else if glass_create {
                16.
            } else if create {
                10.
            } else {
                12.
            }))
            .border(stroke)
            .border_color(if glass_create {
                rgba(0xffffffcc).into()
            } else {
                palette.card_border
            })
            .bg(palette.card_bg)
            .text_color(palette.fg)
            .text_size(px(14.))
            .line_height(px(23.1))
            .flex()
            .flex_col()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .mb(px(if aggregate {
                        16.
                    } else if glass_create {
                        20.
                    } else if create {
                        16.
                    } else {
                        24.
                    }))
                    .text_size(px(if aggregate {
                        16.
                    } else if glass_create {
                        18.
                    } else if create {
                        19.
                    } else {
                        17.5
                    }))
                    .line_height(px(if create { 22.42 } else { 20.65 }))
                    .font_weight(if create || glass_create || aggregate {
                        FontWeight::BOLD
                    } else {
                        FontWeight(650.)
                    })
                    .child(if aggregate && self.model.playlist_member_count > 1 {
                        if locale.is_en() {
                            format!(
                                "New Aggregate Playlist · Add {} tracks",
                                self.model.playlist_member_count
                            )
                        } else {
                            format!(
                                "新建聚合歌单，并加入 {} 首歌曲",
                                self.model.playlist_member_count
                            )
                        }
                    } else {
                        mode.localized_title(locale).into()
                    }),
            );
        if mode == PlaylistDialogMode::Delete {
            panel = panel.child(if locale.is_en() {
                format!("Delete playlist \"{}\"?", self.model.playlist_name_input)
            } else {
                format!("确定删除歌单「{}」吗？", self.model.playlist_name_input)
            });
        } else if moving {
            let hover = palette.hover_bg;
            let selected = self
                .model
                .playlist_move_choices
                .iter()
                .find(|(id, _)| *id == self.model.playlist_move_target)
                .map(|(_, name)| name.clone())
                .unwrap_or_default();
            let toggle = move_menu.clone();
            let mut field = div()
                .relative()
                .w_full()
                .child(
                    div()
                        .mb(px(8.))
                        .text_size(px(13.))
                        .text_color(palette.neutral_700)
                        .child(l(locale, "目标歌单", "Target Playlist")),
                )
                .child(
                    div()
                        .on_children_prepainted(|b, _, cx| {
                            twilight_ui::audit::record("playlist-move-select".into(), b, cx)
                        })
                        .id("playlist-move-select")
                        .role(gpui::Role::ComboBox)
                        .aria_expanded(menu_open)
                        .h(px(45.))
                        .px(px(12.))
                        .rounded(px(8.))
                        .border(stroke)
                        .border_color(palette.card_border)
                        .bg(palette.subtle_bg)
                        .shadow(vec![gpui::BoxShadow {
                            color: palette.primary,
                            offset: point(px(0.), px(0.)),
                            blur_radius: px(0.),
                            spread_radius: px(3.),
                            inset: false,
                        }])
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(selected)
                        .child(twilight_ui::icons::prime_icon(
                            "chevron-down",
                            px(10.),
                            palette.fg_muted,
                        ))
                        .when(!pending, |el| {
                            el.cursor_pointer().on_click(move |_, w, cx| {
                                toggle.update(cx, |open, _| *open = !*open);
                                w.refresh();
                                cx.stop_propagation();
                            })
                        }),
                );
            if menu_open && !pending {
                let mut options = div()
                    .id("playlist-move-options")
                    .occlude()
                    .w_full()
                    .max_h(px(220.))
                    .overflow_y_scroll()
                    .rounded(px(8.))
                    .border(stroke)
                    .border_color(palette.card_border)
                    .bg(palette.card_bg)
                    .shadow_lg()
                    .p(px(4.));
                for (i, (id, name)) in self.model.playlist_move_choices.iter().enumerate() {
                    let action = self.actions.clone();
                    let id = id.clone();
                    let close = move_menu.clone();
                    options = options.child(
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                twilight_ui::audit::record(
                                    format!("playlist-move-option-{i}"),
                                    b,
                                    cx,
                                )
                            })
                            .id(SharedString::from(format!("playlist-move-option-{i}")))
                            .h(px(32.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .on_click(move |_, w, cx| {
                                action.dispatch(&DialogsAction::SetPlaylistMoveTarget(id.clone()));
                                close.update(cx, |v, _| *v = false);
                                w.refresh();
                                cx.stop_propagation();
                            })
                            .child(name.clone()),
                    );
                }
                field = field.child(
                    div()
                        .absolute()
                        .top(px(68.))
                        .left_0()
                        .right_0()
                        .child(gpui::deferred(options).with_priority(20)),
                );
            }
            panel = panel.child(field);
        } else {
            if !create && !glass_create && !aggregate {
                panel = panel.child(
                    div()
                        .mb(px(8.))
                        .text_size(px(13.))
                        .text_color(palette.neutral_700)
                        .child(if mode == PlaylistDialogMode::Copy {
                            l(locale, "副本名称", "Copy Name")
                        } else {
                            l(locale, "歌单名称", "Playlist Name")
                        }),
                );
            }
            panel = panel.child(
                BohrInput::new("dlg-text-input", self.model.playlist_name_input.clone())
                    .playlist_name_motion(aggregate || glass_create)
                    .placeholder(if aggregate {
                        l(locale, "聚合歌单名称", "Aggregate playlist name")
                    } else if glass_create {
                        l(locale, "请输入歌单名称", "Enter playlist name")
                    } else if create {
                        l(locale, "歌单名称", "Playlist name")
                    } else {
                        ""
                    })
                    .max_length(if glass_create { 50 } else { 80 })
                    .select_on_mount(true)
                    .disabled(pending)
                    .h(px(if aggregate { 22. } else { 43.1 }) + stroke * 2.)
                    .rounded(px(if aggregate {
                        0.
                    } else if glass_create {
                        10.
                    } else if create {
                        7.
                    } else {
                        8.
                    }))
                    .border(stroke)
                    .bg(palette.subtle_bg)
                    .on_change(move |value, _, _| {
                        edit.dispatch(&DialogsAction::SetInputText {
                            dialog: DialogKind::PlaylistAction,
                            value,
                        })
                    })
                    .on_submit(move |val, _, _| {
                        if !pending && (create || !val.trim().is_empty()) {
                            submit
                                .dispatch(&DialogsAction::ConfirmModal(DialogKind::PlaylistAction));
                        }
                    })
                    .on_cancel(move |_, _| cancel.dispatch(&DialogsAction::DismissModal)),
            );
        }
        if !self.model.playlist_dialog_error.is_empty() {
            panel = panel.child(
                div()
                    .mt(px(10.))
                    .text_size(px(13.))
                    .text_color(palette.danger)
                    .child(self.model.playlist_dialog_error.clone()),
            );
        }
        let mut footer = div()
            .flex()
            .justify_end()
            .gap(px(if create { 8. } else { 10. }))
            .mt(px(if create || aggregate { 20. } else { 24. }));
        for (id, label, confirm) in [
            ("dlg-cancel", l(locale, "取消", "Cancel"), false),
            ("dlg-confirm", mode.localized_confirm(locale), true),
        ] {
            let actions = self.actions.clone();
            let disabled = confirm
                && (pending
                    || (moving && self.model.playlist_move_target.is_empty())
                    || (!moving
                        && !create
                        && mode != PlaylistDialogMode::Delete
                        && self.model.playlist_name_input.trim().is_empty()));
            footer = footer.child(
                div()
                    .on_children_prepainted(move |bounds, _, cx| {
                        twilight_ui::audit::record(id.into(), bounds, cx)
                    })
                    .id(id)
                    .min_h(px(if aggregate {
                        34.
                    } else if moving {
                        42.
                    } else {
                        36.
                    }))
                    .px(px(if create { 12. } else { 18. }))
                    .rounded(px(if glass_create {
                        10.
                    } else if create {
                        7.
                    } else {
                        8.
                    }))
                    .border(stroke)
                    .border_color(if confirm && (create || glass_create || aggregate) {
                        gpui::Hsla::transparent_black()
                    } else {
                        palette.card_border
                    })
                    .bg(if confirm {
                        if create || aggregate {
                            palette.primary
                        } else {
                            palette.active_bg
                        }
                    } else {
                        palette.subtle_bg
                    })
                    .when(glass_create && confirm, |btn| {
                        btn.bg(gpui::linear_gradient(
                            135.,
                            gpui::linear_color_stop(rgb(0x7c4dff), 0.),
                            gpui::linear_color_stop(rgb(0xd6336c), 1.),
                        ))
                    })
                    .text_color(if confirm && (create || glass_create || aggregate) {
                        rgb(0xffffff).into()
                    } else {
                        palette.fg
                    })
                    .text_size(px(if create || aggregate { 13. } else { 14. }))
                    .font_weight(if confirm || create {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(disabled, |button| button.opacity(0.45))
                    .when(!disabled, |button| {
                        button.cursor_pointer().on_click(move |_, _, _| {
                            actions.dispatch(&if confirm {
                                DialogsAction::ConfirmModal(DialogKind::PlaylistAction)
                            } else {
                                DialogsAction::DismissModal
                            })
                        })
                    })
                    .child(if confirm && pending {
                        l(locale, "正在保存…", "Saving…")
                    } else {
                        label
                    }),
            );
        }
        panel = panel.child(footer);
        let shade = div()
            .absolute()
            .inset_0()
            .when(create, |d| d.rounded(px(8.)))
            .when(glass_create || aggregate, |d| {
                d.child(twilight_ui::BackdropBlur::new(
                    "album-playlist-blur",
                    px(4.),
                ))
                .child(div().absolute().inset_0().bg(if aggregate {
                    palette.neutral_900.opacity(0.44)
                } else {
                    rgba(0x00000080).into()
                }))
            })
            .when(!glass_create && !aggregate, |d| {
                d.bg(if create {
                    gpui::Hsla::from(rgba(0x00000077))
                } else {
                    palette.app_bg.opacity(0.7)
                })
            });
        let (shade, panel) = if let Some(planes) = self.motion.planes() {
            (planes.backdrop(shade), planes.panel(panel))
        } else {
            (shade.into_any_element(), panel.into_any_element())
        };
        div()
            .id("playlist-action-overlay")
            .absolute()
            .inset_0()
            .when(create, |overlay| {
                overlay
                    .top(px(44.))
                    .left(px(4.))
                    .right(px(4.))
                    .bottom(px(4.))
                    .rounded(px(8.))
            })
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.))
            .track_focus(&focus)
            .occlude()
            .child(shade)
            .on_key_down(move |event, window, cx| {
                if event.keystroke.key == "escape" {
                    escape.dispatch(&DialogsAction::DismissModal);
                    cx.stop_propagation();
                } else if moving && !pending {
                    let next = match event.keystroke.key.as_str() {
                        "up" => Some(choice_index.saturating_sub(1)),
                        "down" => Some((choice_index + 1).min(choices.len().saturating_sub(1))),
                        "home" => Some(0),
                        "end" => Some(choices.len().saturating_sub(1)),
                        "enter" => {
                            if menu_open {
                                menu_keyboard.update(cx, |v, _| *v = false);
                                window.refresh();
                            } else {
                                keyboard.dispatch(&DialogsAction::ConfirmModal(
                                    DialogKind::PlaylistAction,
                                ));
                            }
                            None
                        }
                        "space" => {
                            menu_keyboard.update(cx, |v, _| *v = !*v);
                            window.refresh();
                            None
                        }
                        _ => return,
                    };
                    if let Some((id, _)) = next.and_then(|i| choices.get(i)) {
                        keyboard.dispatch(&DialogsAction::SetPlaylistMoveTarget(id.clone()));
                    }
                    cx.stop_propagation();
                    window.prevent_default();
                }
            })
            .on_click(move |event, _, _| {
                // GPUI also synthesizes clicks for Enter/Space on a focused overlay.
                // Only pointer clicks on the backdrop dismiss a submitted dialog.
                if !matches!(event, gpui::ClickEvent::Keyboard(_)) {
                    dismiss.dispatch(&DialogsAction::DismissModal)
                }
            })
            .child(panel)
            .into_any_element()
    }
}
