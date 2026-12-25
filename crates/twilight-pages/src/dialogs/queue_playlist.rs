//! QueueAddToPlaylistDialog.vue: a dedicated picker, including its local focus cycle.
use super::*;
use gpui::{AnimationExt, Div, Entity, Stateful};

// Original PrimeIcons spinner outline; resources/font/PrimeIcons-LICENSE.
const SPINNER:&[u8]=br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024"><path transform="translate(0 960) scale(1 -1)" fill="white" d="M512-63.985c-282.573 0.249-511.548 229.377-511.548 511.985 0 282.761 229.224 511.985 511.985 511.985 136.039 0 259.684-53.057 351.374-139.607l-0.248 0.232c7.709-7.718 12.478-18.378 12.478-30.15s-4.768-22.431-12.478-30.151v0c-7.654-7.849-18.334-12.718-30.15-12.718s-22.495 4.869-30.142 12.709l-0.008 0.009c-76.159 71.371-178.876 115.207-291.832 115.207-235.949 0-427.224-191.274-427.224-427.224s191.274-427.224 427.224-427.224c235.845 0 427.056 191.106 427.224 426.913v0.016c0 23.563 19.102 42.665 42.665 42.665s42.665-19.102 42.665-42.665v0c0-282.761-229.224-511.985-511.985-511.985v0z"/></svg>"#;
fn icon(name: &str, id: &str, size: f32, color: gpui::Hsla) -> AnyElement {
    if name == "spinner" {
        gpui::svg()
            .data(SPINNER)
            .size(px(size))
            .text_color(color)
            .with_animation(
                SharedString::from(format!("{id}-spin")),
                gpui::Animation::new(std::time::Duration::from_secs(2))
                    .repeat()
                    .with_max_fps(30.),
                |svg, phase| {
                    svg.with_transformation(gpui::Transformation::rotate(gpui::Radians(
                        phase * std::f32::consts::TAU,
                    )))
                },
            )
            .into_any_element()
    } else {
        twilight_ui::icons::prime_icon(name, px(size), color)
    }
}

struct FocusState {
    root: FocusHandle,
    previous: Option<FocusHandle>,
    handles: BTreeMap<String, FocusHandle>,
    initialized: bool,
    create_scope: Option<String>,
    scroll: gpui::ScrollHandle,
    bounds: BTreeMap<String, gpui::Bounds<gpui::Pixels>>,
}
fn reveal_focused(state: &Entity<FocusState>, window: &mut Window, cx: &App) {
    let s = state.read(cx);
    let Some((id, _)) = s.handles.iter().find(|(_, focus)| focus.is_focused(window)) else {
        return;
    };
    let Some(bounds) = s.bounds.get(id) else {
        return;
    };
    let viewport = s.scroll.bounds();
    let mut offset = s.scroll.offset();
    if bounds.top() < viewport.top() + px(22.) {
        offset.y += viewport.top() + px(22.) - bounds.top();
    } else if bounds.bottom() > viewport.bottom() - px(22.) {
        offset.y -= bounds.bottom() - (viewport.bottom() - px(22.));
    }
    s.scroll.set_offset(offset);
    window.refresh();
}
fn control_focus(
    state: &Entity<FocusState>,
    id: &str,
    enabled: bool,
    order: &mut Vec<FocusHandle>,
    cx: &mut App,
) -> FocusHandle {
    let handle = state.update(cx, |s, cx| {
        s.handles
            .entry(id.into())
            .or_insert_with(|| cx.focus_handle())
            .clone()
            .tab_stop(enabled)
    });
    if enabled {
        order.push(handle.clone());
    }
    handle
}
fn button(
    id: &str,
    label: &str,
    focus: &FocusHandle,
    disabled: bool,
    p: &BohrPalette,
    state: &Entity<FocusState>,
) -> Stateful<Div> {
    let audit = id.to_owned();
    let layout_state = state.clone();
    div()
        .on_children_prepainted(move |b, _, cx| {
            if let Some(bounds) = b.iter().copied().reduce(|a, b| a.union(&b)) {
                layout_state.update(cx, |s, _| {
                    s.bounds.insert(audit.clone(), bounds);
                });
            }
            twilight_ui::audit::record(audit.clone(), b, cx);
        })
        .id(SharedString::from(id.to_owned()))
        .role(gpui::Role::Button)
        .aria_label(label.to_owned())
        .track_focus(focus)
        .focusable()
        .tab_stop(!disabled)
        .when(disabled, |d| d.opacity(0.55).cursor_not_allowed())
        .when(!disabled, |d| d.cursor_pointer())
        .focus_visible(|s| {
            s.border_color(p.primary).shadow(vec![BoxShadow {
                color: p.primary,
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(2.),
                inset: false,
            }])
        })
}
fn pill(
    id: &str,
    label: &str,
    focus: &FocusHandle,
    disabled: bool,
    primary: bool,
    p: &BohrPalette,
    state: &Entity<FocusState>,
) -> Stateful<Div> {
    button(id, label, focus, disabled, p, state)
        .px(px(16.))
        .py(px(9.))
        .rounded(px(999.))
        .border_1()
        .border_color(if primary {
            gpui::Hsla::transparent_black()
        } else {
            p.card_border
        })
        .bg(if primary { p.primary } else { p.subtle_bg })
        .text_color(if primary {
            gpui::Hsla::white()
        } else {
            p.neutral_700
        })
        .text_size(px(13.))
        .line_height(px(21.45))
        .font_weight(FontWeight::BOLD)
        .child(label.to_owned())
}
fn row(
    id: &str,
    label: &str,
    sub: Option<String>,
    icon: &'static str,
    cover: Option<&str>,
    focus: &FocusHandle,
    disabled: bool,
    create: bool,
    p: &BohrPalette,
    state: &Entity<FocusState>,
) -> Stateful<Div> {
    let color = if create { p.primary } else { p.neutral_900 };
    let icon_box = div()
        .size(px(40.))
        .flex_shrink_0()
        .rounded(px(10.))
        .overflow_hidden()
        .bg(p.primary.opacity(0.1))
        .flex()
        .items_center()
        .justify_center();
    let icon_box = if let Some(cover) = cover.filter(|s| !s.is_empty()) {
        icon_box.child(
            gpui::img(twilight_ui::resolve_image_source(cover))
                .size_full()
                .object_fit(gpui::ObjectFit::Cover),
        )
    } else {
        icon_box.child(self::icon(icon, id, 14., color))
    };
    let mut text = div()
        .min_w_0()
        .flex_1()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .text_size(px(14.))
                .line_height(px(23.1))
                .font_weight(FontWeight::NORMAL)
                .text_ellipsis()
                .child(label.to_owned()),
        );
    if let Some(sub) = sub {
        text = text.child(
            div()
                .text_size(px(12.))
                .line_height(px(19.8))
                .text_color(p.neutral_500)
                .child(sub),
        );
    }
    button(id, label, focus, disabled, p, state)
        .w_full()
        .h(px(if create { 62. } else { 66.9 }))
        .flex_shrink_0()
        .mb(px(8.))
        .px(px(12.))
        .py(px(10.))
        .border_1()
        .border_color(p.card_border)
        .rounded(px(14.))
        .bg(p.subtle_bg)
        .text_color(color)
        .flex()
        .items_center()
        .gap(px(12.))
        .when(create, |d| d.border_dashed())
        .when(!disabled, |d| {
            d.hover(|s| {
                s.border_color(p.primary.opacity(0.4))
                    .bg(p.primary.opacity(0.08))
            })
        })
        .child(icon_box)
        .child(text)
}
fn section(title: &str, p: &BohrPalette) -> Div {
    div().flex().flex_col().mb(px(14.)).flex_shrink_0().child(
        div()
            .mb(px(8.))
            .text_size(px(12.))
            .line_height(px(14.16))
            .font_weight(FontWeight::BOLD)
            .text_color(p.neutral_500)
            .child(title.to_owned()),
    )
}
fn hint(text: &str, p: &BohrPalette) -> Div {
    div()
        .text_size(px(13.))
        .line_height(px(21.45))
        .text_color(p.neutral_500)
        .child(text.to_owned())
}
fn send(
    host: &Entity<DialogsHostView>,
    actions: &DialogsActions,
    action: QueueAddToPlaylistAction,
    cx: &mut App,
) {
    host.update(cx, |this, cx| {
        match &action {
            QueueAddToPlaylistAction::StartCreate(scope) => {
                this.model.queue_add_to_playlist.create_scope = Some(scope.clone());
                this.model.queue_add_to_playlist.error_message.clear();
            }
            QueueAddToPlaylistAction::CancelCreate => {
                this.model.queue_add_to_playlist.create_scope = None;
                this.model.queue_add_to_playlist.new_playlist_name.clear();
            }
            QueueAddToPlaylistAction::UpdateNewName(value) => {
                this.model.queue_add_to_playlist.new_playlist_name = value.clone();
                this.model.queue_add_to_playlist.error_message.clear();
            }
            _ => {}
        }
        cx.notify();
    });
    actions.dispatch(&DialogsAction::QueueAddToPlaylist(action));
}

pub(super) fn render(
    host: &DialogsHostView,
    window: &mut Window,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    let locale = twilight_ui::ActiveLocaleState::current(cx);
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let m = &host.model.queue_add_to_playlist;
    let busy = m.busy_target.is_some();
    let state = window.use_keyed_state("queue-playlist-focus-scope", cx, |window, cx| {
        cx.on_release_in(window, |state: &mut FocusState, window, cx| {
            if state.root.contains_focused(window, cx) || window.focused(cx).is_none() {
                if let Some(previous) = &state.previous {
                    window.focus(previous, cx);
                }
            }
        })
        .detach();
        FocusState {
            root: cx.focus_handle().tab_stop(false),
            previous: host.queue_playlist_return_focus.clone().or_else(|| window.focused(cx)),
            handles: BTreeMap::new(),
            initialized: false,
            create_scope: None,
            scroll: gpui::ScrollHandle::new(),
            bounds: BTreeMap::new(),
        }
    });
    let root_focus = state.read(cx).root.clone();
    let mut order = Vec::new();
    let mut body = div().flex().flex_col().flex_shrink_0();
    if let Some(scope) = m.create_scope.as_deref() {
        let title = if scope == "provider" {
            let prov = m.provider.as_ref().map_or("", |p| p.name.as_str());
            if locale.is_en() {
                format!("New {prov} Playlist")
            } else {
                format!("新建{prov}歌单")
            }
        } else {
            twilight_ui::l(locale, "新建本地歌单", "New Local Playlist").into()
        };
        let input = control_focus(&state, "queue-pl-new-name", !busy, &mut order, cx);
        let cancel = control_focus(&state, "queue-pl-create-cancel", !busy, &mut order, cx);
        let confirm_disabled = busy || m.new_playlist_name.trim().is_empty();
        let confirm = control_focus(
            &state,
            "queue-pl-create-confirm",
            !confirm_disabled,
            &mut order,
            cx,
        );
        let (edit_host, edit_action) = (cx.entity(), host.actions.clone());
        let (submit_host, submit_action) = (cx.entity(), host.actions.clone());
        let (cancel_host, cancel_action) = (cx.entity(), host.actions.clone());
        let (confirm_host, confirm_action) = (cx.entity(), host.actions.clone());
        let dismiss = host.actions.clone();
        let field = BohrInput::new("queue-pl-new-name", m.new_playlist_name.clone()).playlist_name_motion(true)
            .placeholder(twilight_ui::l(locale, "请输入歌单名称", "Enter playlist name"))
            .max_length(80)
            .disabled(busy)
            .track_focus(input)
            .font_size(14.)
            .h(px(39.))
            .rounded(px(12.))
            .on_change(move |value, _, cx| {
                send(
                    &edit_host,
                    &edit_action,
                    QueueAddToPlaylistAction::UpdateNewName(value),
                    cx,
                )
            })
            .on_submit(move |value, _, cx| {
                if !busy && !value.trim().is_empty() {
                    send(
                        &submit_host,
                        &submit_action,
                        QueueAddToPlaylistAction::ConfirmCreate,
                        cx,
                    )
                }
            })
            .on_cancel(move |_, _| {
                if !busy {
                    dismiss.dispatch(&DialogsAction::DismissModal)
                }
            });
        let cancel_button = pill(
            "queue-pl-create-cancel",
            twilight_ui::l(locale, "取消", "Cancel"),
            &cancel,
            busy,
            false,
            &p,
            &state,
        )
        .when(!busy, |d| {
            d.on_click(move |_, _, cx| {
                send(
                    &cancel_host,
                    &cancel_action,
                    QueueAddToPlaylistAction::CancelCreate,
                    cx,
                )
            })
        });
        let confirm_button = pill(
            "queue-pl-create-confirm",
            if busy {
                twilight_ui::l(locale, "创建中…", "Creating…")
            } else {
                twilight_ui::l(locale, "创建并添加", "Create & Add")
            },
            &confirm,
            confirm_disabled,
            true,
            &p,
            &state,
        )
        .when(!confirm_disabled, |d| {
            d.on_click(move |_, _, cx| {
                send(
                    &confirm_host,
                    &confirm_action,
                    QueueAddToPlaylistAction::ConfirmCreate,
                    cx,
                )
            })
        });
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .mb(px(16.))
                .p(px(12.))
                .rounded(px(14.))
                .border_1()
                .border_color(p.card_border)
                .bg(p.subtle_bg)
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(19.8))
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.neutral_500)
                        .child(title),
                )
                .child(field)
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(10.))
                        .child(cancel_button)
                        .child(confirm_button),
                ),
        );
    }
    let mut local = section(twilight_ui::l(locale, "本地歌单", "Local Playlists"), &p);
    let create = control_focus(&state, "queue-pl-start-create-local", !busy, &mut order, cx);
    let (create_host, create_action) = (cx.entity(), host.actions.clone());
    local = local.child(
        row(
            "queue-pl-start-create-local",
            twilight_ui::l(locale, "新建歌单并添加", "New Playlist & Add"),
            None,
            "plus",
            None,
            &create,
            busy,
            true,
            &p,
            &state,
        )
        .when(!busy, |d| {
            d.on_click(move |_, _, cx| {
                send(
                    &create_host,
                    &create_action,
                    QueueAddToPlaylistAction::StartCreate("local".into()),
                    cx,
                )
            })
        }),
    );
    for (index, playlist) in m.local_playlists.iter().enumerate() {
        let id = format!("queue-pl-local-{index}");
        let disabled = busy || playlist.contains;
        let focus = control_focus(&state, &id, !disabled, &mut order, cx);
        let playlist_id = playlist.id.clone();
        let actions = host.actions.clone();
        local = local.child(
            row(
                &id,
                &playlist.name,
                Some(if playlist.contains {
                    twilight_ui::l(locale, "已在歌单中", "Already in playlist").into()
                } else if locale.is_en() {
                    format!(
                        "{} {}",
                        playlist.track_count,
                        if playlist.track_count == 1 {
                            "track"
                        } else {
                            "tracks"
                        }
                    )
                } else {
                    format!("{} 首", playlist.track_count)
                }),
                if m.busy_target.as_deref() == Some(format!("local:{}", playlist.id).as_str()) {
                    "spinner"
                } else {
                    "list"
                },
                None,
                &focus,
                disabled,
                false,
                &p,
                &state,
            )
            .when(index + 1 == m.local_playlists.len(), |d| d.mb(px(0.)))
            .aria_label(if locale.is_en() {
                format!("Add to playlist {}", playlist.name)
            } else {
                format!("添加到歌单 {}", playlist.name)
            })
            .when(!disabled, |d| {
                d.on_click(move |_, _, _| {
                    actions.dispatch(&DialogsAction::QueueAddToPlaylist(
                        QueueAddToPlaylistAction::AddLocal(playlist_id.clone()),
                    ))
                })
            }),
        );
    }
    if m.local_playlists.is_empty() {
        local = local.child(hint(
            twilight_ui::l(
                locale,
                "还没有本地歌单，新建一个吧",
                "No local playlists yet—create one",
            ),
            &p,
        ));
    }
    body = body.child(local);
    if let Some(provider) = &m.provider {
        let mut section = section(&provider.name, &p);
        if !provider.writable {
            section = section.child(hint(
                twilight_ui::l(
                    locale,
                    "该来源暂不支持写入云端歌单",
                    "Cloud playlist editing is not supported for this source",
                ),
                &p,
            ));
        } else if provider.loading && provider.playlists.is_empty() {
            section = section.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(13.))
                    .line_height(px(21.45))
                    .text_color(p.neutral_500)
                    .child(icon(
                        "spinner",
                        "queue-playlist-loading",
                        13.,
                        p.neutral_500,
                    ))
                    .child(twilight_ui::l(
                        locale,
                        "正在读取云端歌单…",
                        "Loading cloud playlists…",
                    )),
            );
        } else {
            if !provider.error.is_empty() {
                let focus = control_focus(&state, "queue-pl-prov-retry", true, &mut order, cx);
                let actions = host.actions.clone();
                section = section.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(12.))
                        .line_height(px(19.8))
                        .text_color(p.danger)
                        .child(provider.error.clone())
                        .child(
                            button(
                                "queue-pl-prov-retry",
                                twilight_ui::l(locale, "重试", "Retry"),
                                &focus,
                                false,
                                &p,
                                &state,
                            )
                                .font_weight(FontWeight::BOLD)
                                .text_color(p.primary)
                                .on_click(move |_, _, _| {
                                    actions.dispatch(&DialogsAction::QueueAddToPlaylist(
                                        QueueAddToPlaylistAction::ReloadProvider,
                                    ))
                                })
                                .child(twilight_ui::l(locale, "重试", "Retry")),
                        ),
                );
            }
            if provider.can_create {
                let focus = control_focus(
                    &state,
                    "queue-pl-start-create-provider",
                    !busy,
                    &mut order,
                    cx,
                );
                let (entity, actions) = (cx.entity(), host.actions.clone());
                section = section.child(
                    row(
                        "queue-pl-start-create-provider",
                        twilight_ui::l(locale, "新建云端歌单并添加", "New Cloud Playlist & Add"),
                        None,
                        "plus",
                        None,
                        &focus,
                        busy,
                        true,
                        &p,
                        &state,
                    )
                    .when(!busy, |d| {
                        d.on_click(move |_, _, cx| {
                            send(
                                &entity,
                                &actions,
                                QueueAddToPlaylistAction::StartCreate("provider".into()),
                                cx,
                            )
                        })
                    }),
                );
            }
            for (index, playlist) in provider.playlists.iter().enumerate() {
                let id = format!("queue-pl-prov-{index}");
                let focus = control_focus(&state, &id, !busy, &mut order, cx);
                let playlist_id = playlist.id.clone();
                let actions = host.actions.clone();
                let count = playlist.track_count.unwrap_or(0);
                section = section.child(
                    row(
                        &id,
                        &playlist.name,
                        Some(if locale.is_en() {
                            format!("{count} {}", if count == 1 { "track" } else { "tracks" })
                        } else {
                            format!("{count} 首")
                        }),
                        if m.busy_target.as_deref()
                            == Some(format!("provider:{}", playlist.id).as_str())
                        {
                            "spinner"
                        } else {
                            "cloud"
                        },
                        playlist.cover.as_deref(),
                        &focus,
                        busy,
                        false,
                        &p,
                        &state,
                    )
                    .when(index + 1 == provider.playlists.len(), |d| d.mb(px(0.)))
                    .aria_label(if locale.is_en() {
                        format!("Add to {} playlist {}", provider.name, playlist.name)
                    } else {
                        format!("添加到{}歌单 {}", provider.name, playlist.name)
                    })
                    .when(!busy, |d| {
                        d.on_click(move |_, _, _| {
                            actions.dispatch(&DialogsAction::QueueAddToPlaylist(
                                QueueAddToPlaylistAction::AddProvider(playlist_id.clone()),
                            ))
                        })
                    }),
                );
            }
            if provider.error.is_empty() && provider.playlists.is_empty() {
                section = section.child(hint(
                    twilight_ui::l(
                        locale,
                        "暂无自建歌单，可先新建一个",
                        "No playlists created yet",
                    ),
                    &p,
                ));
            }
        }
        body = body.child(section);
    }
    if !m.error_message.is_empty() {
        body = body.child(
            div()
                .text_size(px(12.))
                .line_height(px(19.8))
                .text_color(p.danger)
                .child(m.error_message.clone()),
        );
    }
    let close = control_focus(&state, "queue-pl-close", !busy, &mut order, cx);
    let actions = host.actions.clone();
    body = body.child(
        div()
            .mt(px(if m.error_message.is_empty() { 2. } else { 16. }))
            .flex()
            .justify_end()
            .child(
                pill(
                    "queue-pl-close",
                    twilight_ui::l(locale, "关闭", "Close"),
                    &close,
                    busy,
                    false,
                    &p,
                    &state,
                )
                .when(!busy, |d| {
                    d.on_click(move |_, _, _| actions.dispatch(&DialogsAction::DismissModal))
                }),
            ),
    );
    state.update(cx, |s, cx| {
        if !s.initialized || s.create_scope != m.create_scope {
            s.scroll.set_offset(point(px(0.), px(0.)));
            if let Some(first) = order.first() {
                window.focus(first, cx);
            } else {
                window.focus(&s.root, cx);
            }
            s.initialized = true;
            s.create_scope = m.create_scope.clone();
        }
    });
    if cx
        .try_global::<twilight_ui::audit::NativeUiAudit>()
        .is_some()
    {
        let focused = state
            .read(cx)
            .handles
            .iter()
            .find(|(_, handle)| handle.is_focused(window))
            .map(|(id, _)| format!("queue-pl-focused-{id}"));
        cx.update_global::<twilight_ui::audit::NativeUiAudit, _>(|audit, _| {
            audit
                .elements
                .retain(|id, _| !id.starts_with("queue-pl-focused-"));
            if let Some(id) = focused {
                audit.elements.insert(id, Vec::new());
            }
        });
    }
    let escape = host.actions.clone();
    let backdrop = host.actions.clone();
    let scroll = state.read(cx).scroll.clone();
    let scrollable = scroll.max_offset().y > px(0.);
    let panel = div()
        .on_children_prepainted({
            let scroll = scroll.clone();
            move |_, window, _| {
                if (scroll.max_offset().y > px(0.)) != scrollable {
                    window.refresh();
                }
            }
        })
        .id("queue-playlist-dialog")
        .role(gpui::Role::Dialog)
        .aria_label(twilight_ui::l(locale, "添加到歌单", "Add to Playlist"))
        .w(px(420.))
        .max_w_full()
        .max_h(px((window.viewport_size().height.as_f32() * 0.78).min(640.)))
        .p(px(22.))
        .rounded(px(20.))
        .border_1()
        .border_color(p.card_border)
        .bg(p.card_bg)
        .flex()
        .flex_col()
        .shadow(vec![BoxShadow {
            color: rgba(0x0f172a38).into(),
            offset: point(px(0.), px(24.)),
            blur_radius: px(64.),
            spread_radius: px(0.),
            inset: false,
        }])
        .text_color(p.neutral_900)
        .text_size(px(14.))
        .line_height(px(23.1))
        .overflow_y_scroll()
        .scrollbar_width(px(if scrollable { 10. } else { 0. }))
        .track_scroll(&scroll)
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .mb(px(6.))
                .flex_shrink_0()
                .text_size(px(18.))
                .line_height(px(21.24))
                .font_weight(FontWeight::EXTRA_BOLD)
                .child(twilight_ui::l(locale, "添加到歌单", "Add to Playlist")),
        )
        .child(
            div()
                .mb(px(14.))
                .flex_shrink_0()
                .text_size(px(13.))
                .line_height(px(21.45))
                .text_color(p.neutral_500)
                .text_ellipsis()
                .child(m.target_label.clone()),
        )
        .child(body);
    let panel = div()
        .relative()
        .w(px(420.))
        .max_w_full()
        .on_children_prepainted(|b, _, cx| {
            twilight_ui::audit::record("queue-playlist-dialog".into(), b, cx)
        })
        .child(panel)
        .when(scrollable, |d| {
            d.child(
                div().absolute().top_0().bottom_0().right_0().w(px(10.)).child(
                    twilight_ui::OverlayScrollbar::from_scroll_handle(
                        "queue-playlist-scrollbar",
                        &scroll,
                    )
                    .near(true),
                ),
            )
        });
    let shade = div().absolute().inset_0()
        .child(twilight_ui::BackdropBlur::new("queue-playlist-backdrop", px(8.)))
        .child(div().absolute().inset_0().bg(rgba(0x0f172a6b)));
    let (shade, panel) = if let Some(planes) = host.motion.planes() {
        (planes.backdrop(shade), planes.panel(panel))
    } else {
        (shade.into_any_element(), panel.into_any_element())
    };
    div()
        .id("queue-playlist-overlay")
        .absolute()
        .inset_0()
        .size_full()
        .track_focus(&root_focus)
        .tab_group()
        .child(shade)
        .flex()
        .items_center()
        .justify_center()
        .p(px(24.))
        .on_click(move |_, _, _| {
            if !busy {
                backdrop.dispatch(&DialogsAction::DismissModal)
            }
        })
        .capture_key_down(move |event, w, cx| {
            if event.keystroke.key == "tab" {
                if !order.is_empty() {
                    let at = order.iter().position(|f| f.is_focused(w));
                    let next = if event.keystroke.modifiers.shift {
                        at.map_or(order.len() - 1, |i| (i + order.len() - 1) % order.len())
                    } else {
                        at.map_or(0, |i| (i + 1) % order.len())
                    };
                    w.focus(&order[next], cx);
                    reveal_focused(&state, w, cx);
                    if next == 0 {
                        state.read(cx).scroll.set_offset(point(px(0.), px(0.)));
                    }
                }
                w.prevent_default();
                cx.stop_propagation();
            }
        })
        .on_key_down(move |event, w, cx| {
            if event.keystroke.key == "escape" {
                if !busy {
                    escape.dispatch(&DialogsAction::DismissModal);
                }
                w.prevent_default();
                cx.stop_propagation();
            }
        })
        .child(panel)
        .into_any_element()
}
