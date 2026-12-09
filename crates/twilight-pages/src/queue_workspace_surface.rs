//! QueueWorkspaceDialog: scrolling each collection must not displace its controls.
use super::*;
use std::rc::Rc;
use std::time::Instant;
use twilight_shell::control_transition::{Timing, Tween};
use twilight_ui::{BohrPalette, VirtualTable, audit};

fn focus_ring(color: Hsla, radius: f32) -> Div {
    div()
        .absolute()
        .inset(px(-4.))
        .border(px(2.))
        .border_color(color)
        .rounded(px(radius + 4.))
}
struct PressMotion {
    pressed: bool,
    opacity: Tween<f32>,
}

fn column() -> Div {
    div().flex().flex_col().min_w_0()
}
fn row() -> Div {
    div().flex().items_center().min_w_0()
}
fn hint(s: impl Into<SharedString>, p: &BohrPalette) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(18.))
        .text_color(p.fg_muted)
        .child(s.into())
}
fn mark(id: &str, d: Div) -> Div {
    let id = id.to_owned();
    d.on_children_prepainted(move |b, _, cx| audit::record(id.clone(), b, cx))
}
struct Controls<'a> {
    w: &'a mut Window,
    cx: &'a mut App,
    actions: &'a DialogsActions,
    p: &'a BohrPalette,
    order: Vec<FocusHandle>,
    font_size: f32,
    press_timing: Timing,
}
impl Controls<'_> {
    fn focus(&mut self, id: &str, enabled: bool) -> FocusHandle {
        let f = self
            .w
            .use_keyed_state(format!("qws-focus-{id}"), self.cx, |_, cx| {
                cx.focus_handle()
            })
            .read(self.cx)
            .clone();
        if f.is_focused(self.w) && self.cx.try_global::<audit::NativeUiAudit>().is_some() {
            self.cx
                .global_mut::<audit::NativeUiAudit>()
                .values
                .insert("qws-focused".into(), id.into());
        }
        if enabled {
            self.order.push(f.clone())
        }
        f
    }
    fn button(
        &mut self,
        id: &str,
        text: impl Into<SharedString>,
        command: DialogsAction,
        active: bool,
        disabled: bool,
    ) -> Stateful<Div> {
        let text = text.into();
        self.control(
            id,
            text.to_string(),
            div().child(text),
            command,
            active,
            disabled,
        )
    }
    fn control(
        &mut self,
        id: &str,
        caption: String,
        content: Div,
        command: DialogsAction,
        active: bool,
        disabled: bool,
    ) -> Stateful<Div> {
        let focus = self.focus(id, !disabled);
        let p = self.p;
        let hover = p.hover_bg;
        let accent = p.primary;
        let actions = self.actions.clone();
        let command2 = command.clone();
        let actions2 = actions.clone();
        let command3 = command.clone();
        let actions3 = actions.clone();
        let id = id.to_owned();
        let fm = focus.clone();
        let audit_id = id.clone();
        let focus_visible = focus.is_focused(self.w) && self.w.last_input_was_keyboard();
        let now = Instant::now();
        let motion = self
            .w
            .use_keyed_state(format!("qws-press-{id}"), self.cx, |_, _| PressMotion {
                pressed: false,
                opacity: Tween::new(if disabled { 0.45 } else { 1. }, now),
            });
        let (opacity, moving, pressed) = motion.update(self.cx, |m, _| {
            let target = if disabled {
                m.pressed = false;
                0.45
            } else if m.pressed {
                0.8
            } else {
                1.
            };
            let (opacity, moving) = m
                .opacity
                .sample(target, self.press_timing, now, |a, b, t| a + (b - a) * t);
            (opacity, moving, m.pressed)
        });
        if moving {
            self.w.request_animation_frame();
        }
        if self.cx.try_global::<audit::NativeUiAudit>().is_some() {
            self.cx.global_mut::<audit::NativeUiAudit>().values.insert(format!("qws-press-{id}"),
                serde_json::json!({"opacity":opacity,"pressed":pressed,"moving":moving,"duration":self.press_timing.duration}).to_string());
        }
        let down = motion.clone();
        let up = motion.clone();
        let outside = motion.clone();
        let clicked = motion.clone();
        let key_down = motion.clone();
        let key_up = motion.clone();
        div()
            .on_children_prepainted(move |b, _, cx| audit::record(audit_id.clone(), b, cx))
            .id(id.clone())
            .track_focus(&focus)
            .role(Role::Button)
            .aria_label(caption)
            .tab_stop(!disabled)
            .aria_disabled(disabled)
            .flex()
            .items_center()
            .justify_center()
            .min_w_0()
            .flex_shrink_0()
            .px(px(12.))
            .py(px(8.))
            .rounded(px(7.))
            .border_1()
            .border_color(if active { accent } else { p.card_border })
            .text_color(if active { accent } else { p.fg })
            .text_size(px(self.font_size))
            .line_height(px(self.font_size * 1.65))
            .opacity(opacity)
            .when(focus_visible, |d| d.child(focus_ring(accent, 7.)))
            .when(!disabled, move |d| {
                d.cursor_pointer()
                    .hover(move |d| d.bg(hover))
                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                        down.update(cx, |m, cx| {
                            m.pressed = true;
                            cx.notify()
                        });
                        w.refresh();
                    })
                    .on_mouse_up(MouseButton::Left, move |_, w, cx| {
                        up.update(cx, |m, cx| {
                            m.pressed = false;
                            cx.notify()
                        });
                        w.refresh();
                    })
                    .on_mouse_up_out(MouseButton::Left, move |_, w, cx| {
                        outside.update(cx, |m, cx| {
                            m.pressed = false;
                            cx.notify()
                        });
                        w.refresh();
                    })
                    .on_click(move |_, w, cx| {
                        clicked.update(cx, |m, cx| {
                            m.pressed = false;
                            cx.notify();
                        });
                        w.refresh();
                        fm.focus(w, cx);
                        cx.stop_propagation();
                        actions.dispatch(&command)
                    })
                    .on_key_down(move |e, w, cx| {
                        if e.keystroke.key == "space" {
                            key_down.update(cx, |m, cx| {
                                m.pressed = true;
                                cx.notify()
                            });
                            w.refresh();
                            w.prevent_default();
                            cx.stop_propagation();
                        } else if e.keystroke.key == "enter" {
                            w.prevent_default();
                            cx.stop_propagation();
                            actions2.dispatch(&command2)
                        }
                    })
                    .on_key_up(move |e, w, cx| {
                        if e.keystroke.key == "space" {
                            let run = key_up.read(cx).pressed;
                            key_up.update(cx, |m, cx| {
                                m.pressed = false;
                                cx.notify()
                            });
                            w.refresh();
                            w.prevent_default();
                            cx.stop_propagation();
                            if run {
                                actions3.dispatch(&command3);
                            }
                        }
                    })
            })
            .child(content)
    }
}
#[derive(Clone)]
struct HistoryRow {
    title: String,
    artist: String,
    mode: String,
    when: String,
}
fn display_time(value: &str, locale: UiLocale) -> String {
    let Ok(dt) = chrono::DateTime::parse_from_rfc3339(value) else {
        return value.to_owned();
    };
    let local = dt.with_timezone(&chrono::Local);
    if locale.is_en() {
        local.format("%-m/%-d/%Y, %-I:%M:%S %p").to_string()
    } else {
        local.format("%Y/%-m/%-d %H:%M:%S").to_string()
    }
}
fn history_list(m: &QueueWorkspaceModel, k: &mut Controls, locale: UiLocale) -> AnyElement {
    let history = m
        .snapshot
        .as_ref()
        .map(|s| s.data.history.as_slice())
        .unwrap_or_default();
    if history.is_empty() {
        return hint(
            l(
                locale,
                "播放歌曲后，这里会记录实际顺序。",
                "Actual play order will be recorded here once songs play.",
            ),
            k.p,
        )
        .my(px(8.))
        .py(px(28.))
        .text_center()
        .into_any_element();
    }
    // Keep only lightweight display data in the virtual table; track snapshots can contain artwork or remote metadata.
    let rev = m.snapshot.as_ref().unwrap().revision;
    let projection = k.w.use_keyed_state("qws-history-projection", k.cx, |_, _| {
        None::<(i64, Rc<Vec<HistoryRow>>)>
    });
    let rows = projection.update(k.cx, |cached, _| {
        if cached.as_ref().is_none_or(|(r, _)| *r != rev) {
            *cached = Some((
                rev,
                Rc::new(
                    history
                        .iter()
                        .rev()
                        .map(|e| HistoryRow {
                            title: e.track["title"].as_str().unwrap_or("").to_owned(),
                            artist: e.track["artist"].as_str().unwrap_or("").to_owned(),
                            mode: e.play_mode.clone(),
                            when: e.played_at.clone(),
                        })
                        .collect(),
                ),
            ))
        }
        cached.as_ref().unwrap().1.clone()
    });
    let scroll =
        k.w.use_keyed_state("qws-history-scroll", k.cx, |_, _| {
            UniformListScrollHandle::new()
        })
        .read(k.cx)
        .clone();
    let base = scroll.0.borrow().base_handle.clone();
    let focus = k.focus("workspace-history-list", true);
    let f = focus.clone();
    let len = rows.len();
    let p = k.p.clone();
    let edge = p.card_border;
    let muted = p.fg_muted;
    let list=VirtualTable::new("qws-history-virtual",len,move|range,_,cx|{
        if !range.is_empty() && cx.try_global::<audit::NativeUiAudit>().is_some(){
            cx.global_mut::<audit::NativeUiAudit>().values.insert("qws-history-range".into(),
                serde_json::json!({"start":range.start,"end":range.end,"first":rows[range.start].title,"last":rows[range.end-1].title,"time":display_time(&rows[range.end-1].when,locale)}).to_string());
        }
        range.map(|i|{let v=&rows[i];
            mark(&format!("qws-history-row-{i}"),row().h(px(54.)).w_full().gap(px(12.)).border_b_1().border_color(edge))
                .child(column().flex_1().overflow_hidden().child(div().truncate().font_weight(FontWeight::BOLD).child(v.title.clone()))
                    .child(div().truncate().text_size(px(12.)).text_color(muted).child(format!("{} · {}",v.artist,mode_label(&v.mode,locale)))))
                .child(div().flex_shrink_0().text_size(px(11.)).text_color(muted).child(display_time(&v.when,locale)))
        }).collect()
    }).scroll_handle(scroll).size_full();
    mark(
        "workspace-history-viewport",
        div().w_full().h(px(324.)).pr(px(10.)).flex_shrink_0(),
    )
    .id("workspace-history-list")
    .tab_stop(true)
    .track_focus(&focus)
    .aria_label(l(locale, "实际播放顺序", "Play History"))
    .when(
        focus.is_focused(k.w) && k.w.last_input_was_keyboard(),
        |d| d.child(focus_ring(p.primary, 0.)),
    )
    .on_mouse_down(MouseButton::Left, move |_, w, cx| f.focus(w, cx))
    .on_key_down(move |e, w, cx| {
        let max = base.max_offset().y;
        let y = -base.offset().y;
        let step = base.bounds().size.height - px(34.);
        let to = match e.keystroke.key.as_str() {
            "up" => y - px(40.),
            "down" => y + px(40.),
            "pageup" => y - step,
            "pagedown" => y + step,
            "space" => {
                if e.keystroke.modifiers.shift {
                    y - step
                } else {
                    y + step
                }
            }
            "home" => px(0.),
            "end" => max,
            _ => return,
        };
        base.set_offset(point(px(0.), -to.clamp(px(0.), max)));
        w.prevent_default();
        cx.stop_propagation();
        w.refresh()
    })
    .child(list)
    .into_any_element()
}

pub(crate) fn render_with_motion(
    motion: Option<twilight_ui::dialog_motion::DialogPlanes>,
    motion_tier: u32,
    m: &QueueWorkspaceModel,
    actions: &DialogsActions,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let tr = |cn, en| l(locale, cn, en);
    let theme =
        ActiveThemeState::for_window(w, cx).unwrap_or_else(|| cx.global::<ActiveThemeState>());
    let mut p = theme.palette.clone();
    // This source dialog has its own fallback palette in both default tones.
    // Keep authored themes on their existing GPUI palette.
    if matches!(
        theme.selection,
        twilight_theme::ThemeSelection::Builtin {
            id: twilight_theme::BuiltInThemePresetId::TwilightEchoDefault
        }
    ) {
        p.app_bg = rgb(0xfafafa).into();
        p.fg = rgb(0x202026).into();
        p.fg_muted = rgb(0x666666).into();
        p.primary = rgb(0x6b5cff).into();
        p.card_border = rgba(0x88888844).into();
        p.subtle_bg = rgb(0xf1f1f1).into();
        p.hover_bg = rgba(0x88888811).into();
    }
    let mut k = Controls {
        w,
        cx,
        actions,
        p: &p,
        order: vec![],
        font_size: 14.,
        press_timing: Timing {
            duration: match motion_tier {
                0 => 0.,
                120 => 0.12,
                _ => 0.16,
            },
            delay: 0.,
            curve: twilight_ui::CubicBezier {
                x1: 0.22,
                y1: 1.,
                x2: 0.36,
                y2: 1.,
            },
        },
    };
    let busy = m.pending || m.restoring;
    let n = m.total;
    let header = row()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .px(px(24.))
        .pt(px(20.))
        .pb(px(12.))
        .child(
            column()
                .child(
                    div()
                        .text_size(px(18.))
                        .line_height(px(21.24))
                        .font_weight(FontWeight::MEDIUM)
                        .child(tr("队列与会话", "Queue & Sessions")),
                )
                .child(
                    hint(
                        if locale.is_en() {
                            format!("Current queue: {n} tracks")
                        } else {
                            format!("当前队列 {n} 首")
                        },
                        &p,
                    )
                    .my(px(8.)),
                ),
        )
        .child(k.button(
            "queue-workspace-close",
            tr("关闭", "Close"),
            DialogsAction::DismissModal,
            false,
            false,
        ));
    let mut nav = row()
        .flex_shrink_0()
        .flex_wrap()
        .gap(px(8.))
        .px(px(24.))
        .pb(px(16.))
        .border_b_1()
        .border_color(p.card_border);
    for (id, txt, h) in [
        (
            "queue-sessions-tab",
            tr("命名会话", "Named Sessions"),
            false,
        ),
        (
            "queue-history-tab",
            tr("实际播放顺序", "Play History"),
            true,
        ),
    ] {
        nav = nav.child(k.button(
            id,
            txt,
            DialogsAction::QueueHistoryTab(h),
            h == m.history_tab,
            false,
        ));
    }
    nav = nav.child(k.button(
        "q-undo-btn",
        tr("撤销队列操作", "Undo Queue Action"),
        DialogsAction::QueueUndo {
            queue_id: m.queue_id.clone(),
            revision: m.revision,
        },
        false,
        busy || m.busy || !m.can_undo,
    ));
    k.font_size = 13.;
    let mut body = column()
        .px(px(24.))
        .pt(px(12.))
        .pb(px(20.))
        .text_size(px(13.))
        .line_height(px(21.45));
    if let Some(err) = m.operation_error.as_ref().or(m.error.as_ref()) {
        body = body.child(
            div()
                .id("qws-error")
                .role(Role::Alert)
                .line_height(px(19.5))
                .text_color(p.danger)
                .child(err.clone())
                .when(m.error.is_some(), |d| {
                    d.child(k.button(
                        "workspace-reload",
                        tr("重新读取", "Reload"),
                        DialogsAction::WorkspaceReload,
                        false,
                        busy,
                    ))
                }),
        );
    }
    if !m.message.is_empty() {
        body = body.child(
            div()
                .mt(px(8.))
                .line_height(px(19.5))
                .child(m.message.clone()),
        )
    }
    let fallback = k.order[0].clone();
    let mut target = fallback.clone();
    let mut name_focus = None;
    if m.snapshot.is_none() && m.error.is_none() {
        body = body.child(hint(tr("正在读取会话…", "Loading sessions…"), &p).my(px(8.)))
    }
    if m.history_tab {
        body=body.child(hint(tr("最近 200 次实际开始的播放，最新在上；暂停和继续不会重复记录。","Last 200 playback starts, newest first; pause and resume are not duplicated."),&p).my(px(8.))).child(history_list(m,&mut k,locale));
    } else {
        body=body.child(hint(tr("保存临时队列、当前歌曲与进度。恢复后保持暂停，也可选择恢复并播放。","Save temporary queue, current track and position. Restore paused, or choose Restore & Play."),&p).my(px(8.)));
        let input = k.focus("workspace-name", !busy);
        name_focus = Some(input.clone());
        target = input.clone();
        let name_action = actions.clone();
        let submit = actions.clone();
        let save_busy = busy || m.busy;
        let cancel_name = actions.clone();
        let editor = k.w.use_keyed_state("qws-name-edit", k.cx, |w, cx| {
            twilight_ui::settings_text_input::SettingsTextInput::new_with_focus(
                "workspace-name-edit".into(),
                m.name.clone(),
                Some(input.clone()),
                w,
                cx,
            )
        });
        editor.update(k.cx, |v, _| {
            v.set_inline_ink(Some((p.fg, p.fg_muted)));
            v.set_max_length(Some(120));
            v.set_commit_on_blur(false);
            v.set_cancel(Some(Rc::new(move |_, _| {
                cancel_name.dispatch(&DialogsAction::DismissModal)
            })));
            v.configure_inline(
                &m.name,
                twilight_ui::settings_text_input::InlineInputOptions {
                    placeholder: tr("例如：工作、睡前", "e.g. Work, Bedtime").to_owned(),
                    font_size: 13.,
                    disabled: busy,
                    masked: false,
                },
                Some(Rc::new(move |name, _, _| {
                    name_action.dispatch(&DialogsAction::WorkspaceName(name))
                })),
                Some(Rc::new(move |name, _, _| {
                    if can_save_new_session(n, save_busy, &name) {
                        submit.dispatch(&DialogsAction::WorkspaceSave(false));
                    }
                })),
            );
        });
        let save = k.button(
            "workspace-save",
            tr("保存为新会话", "Save as New Session"),
            DialogsAction::WorkspaceSave(false),
            true,
            !can_save_new_session(n, save_busy, &m.name),
        );
        body = body.child(
            column()
                .gap(px(8.))
                .mt(px(10.))
                .mb(px(18.))
                .child(tr("会话名称", "Session Name"))
                .child(
                    row()
                        .gap(px(8.))
                        .child(
                            mark("workspace-name", div().flex_1().min_w(px(120.))).child(
                                div()
                                    .id("workspace-name")
                                    .w_full()
                                    .h(px(21.45 + 16. + 2. / k.w.scale_factor()))
                                    .px(px(12.))
                                    .border_1()
                                    .rounded(px(7.))
                                    .border_color(p.card_border)
                                    .bg(p.app_bg)
                                    .when(input.is_focused(k.w), |d| {
                                        d.child(focus_ring(p.primary, 7.))
                                    })
                                    .child(editor),
                            ),
                        )
                        .child(save),
                ),
        );
        let sessions = m
            .snapshot
            .as_ref()
            .map(|s| s.data.sessions.as_slice())
            .unwrap_or_default();
        if m.snapshot.is_some() && sessions.is_empty() {
            body = body.child(
                hint(
                    tr(
                        "还没有命名会话。加入歌曲后，给当前队列取个名字。",
                        "No named sessions yet. Add songs and name the current queue.",
                    ),
                    &p,
                )
                .my(px(8.))
                .py(px(28.))
                .text_center(),
            )
        }
        if !sessions.is_empty() {
            let mut entries = column().p(px(3.)).pr(px(13.)).gap(px(6.));
            for s in sessions {
                let meta = if s.library_queue.is_some() {
                    tr("数据库队列", "Library Queue").to_string()
                } else if locale.is_en() {
                    format!("{} tracks", s.entries.len())
                } else {
                    format!("{} 首", s.entries.len())
                };
                let name = s.name.clone();
                let info = row()
                    .w_full()
                    .justify_between()
                    .gap(px(16.))
                    .child(div().flex_1().truncate().child(name.clone()))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(p.fg_muted)
                            .text_size(px(12.))
                            .child(format!("{meta} · {}", mode_label(&s.play_mode, locale))),
                    );
                entries = entries.child(
                    k.control(
                        &format!("workspace-session-{}", s.id),
                        name,
                        info,
                        DialogsAction::WorkspaceSelect(s.id.clone()),
                        m.selected.as_ref() == Some(&s.id),
                        busy,
                    )
                    .w_full(),
                );
            }
            body = body.child(
                mark("workspace-sessions-viewport", div().flex_shrink_0()).child(
                    div()
                        .id("workspace-sessions-scroll")
                        .max_h(px(220.))
                        .overflow_y_scroll()
                        .child(entries),
                ),
            );
        }
        if let Some(s) = sessions.iter().find(|s| m.selected.as_ref() == Some(&s.id)) {
            let mut row_actions = row().flex_wrap().gap(px(8.));
            for (id, txt, op, on, dis) in [
                (
                    "workspace-restore",
                    tr("恢复队列", "Restore Queue"),
                    DialogsAction::WorkspaceRestore(false),
                    true,
                    false,
                ),
                (
                    "workspace-restore-play",
                    tr("恢复并播放", "Restore & Play"),
                    DialogsAction::WorkspaceRestore(true),
                    false,
                    false,
                ),
                (
                    "workspace-overwrite",
                    tr("用当前队列覆盖", "Overwrite with Current Queue"),
                    DialogsAction::WorkspaceSave(true),
                    false,
                    n == 0,
                ),
                (
                    "workspace-rename",
                    tr("应用新名称", "Apply New Name"),
                    DialogsAction::WorkspaceRename,
                    false,
                    m.name.trim().is_empty() || m.name.trim() == s.name,
                ),
                (
                    "workspace-delete",
                    tr("删除会话", "Delete Session"),
                    DialogsAction::WorkspaceDeleteReview(!m.deleting),
                    false,
                    false,
                ),
            ] {
                row_actions = row_actions.child(k.button(id, txt, op, on, busy || dis));
            }
            body = body.child(
                column()
                    .border_t_1()
                    .border_color(p.card_border)
                    .mt(px(12.))
                    .pt(px(8.))
                    .child(
                        row()
                            .my(px(8.))
                            .line_height(px(19.5))
                            .child(format!("{} ", tr("已选择", "Selected:")))
                            .child(div().font_weight(FontWeight::BOLD).child(s.name.clone())),
                    )
                    .child(row_actions),
            );
            if m.deleting {
                body = body.child(
                    row()
                        .flex_wrap()
                        .gap(px(8.))
                        .mt(px(12.))
                        .p(px(12.))
                        .rounded(px(8.))
                        .bg(p.subtle_bg)
                        .child(format!("{}“{}”？", tr("删除", "Delete"), s.name))
                        .child(k.button(
                            "workspace-delete-confirm",
                            tr("确认删除", "Confirm Delete"),
                            DialogsAction::WorkspaceDelete,
                            false,
                            busy,
                        ))
                        .child(k.button(
                            "workspace-delete-cancel",
                            tr("取消", "Cancel"),
                            DialogsAction::WorkspaceDeleteReview(false),
                            false,
                            false,
                        )),
                );
            }
        }
        if m.restoring {
            body = body.child(
                row()
                    .my(px(8.))
                    .line_height(px(19.5))
                    .child(tr("正在核对会话中的资源…", "Checking session resources…"))
                    .child(k.button(
                        "workspace-cancel-restore",
                        tr("取消恢复", "Cancel Restore"),
                        DialogsAction::WorkspaceCancelRestore,
                        false,
                        false,
                    )),
            )
        }
        if let Some(r) = &m.restore_result {
            let mut box_ = column()
                .mt(px(12.))
                .gap(px(6.))
                .p(px(12.))
                .rounded(px(8.))
                .bg(p.subtle_bg)
                .child(if locale.is_en() {
                    format!("Restored {}, skipped {}.", r.restored, r.unavailable)
                } else {
                    format!("可恢复 {} 首，跳过 {} 首。", r.restored, r.unavailable)
                });
            if r.deferred > 0 {
                box_=box_.child(hint(tr("网络歌曲在播放时获取新地址；无法连接时会显示播放错误。","Network tracks resolve fresh URLs on playback; a connection failure shows a playback error."),&p))
            }
            for issue in r.issues.iter().take(8) {
                box_ = box_.child(format!("{}：{}", issue.title, issue.reason))
            }
            if r.unavailable > 8 {
                box_ = box_.child(if locale.is_en() {
                    format!("{} more unavailable.", r.unavailable - 8)
                } else {
                    format!("另有 {} 首不可用。", r.unavailable - 8)
                })
            }
            body = body.child(box_);
        }
        body=body.child(hint(tr("最多 20 个会话；每个 20,000 首，合计 40,000 首。心动队列保存为当前已生成的顺序。","Up to 20 sessions; 20,000 tracks each, 40,000 total. Heart mode saves the currently generated order."),&p).mt(px(18.)).mb(px(8.)));
    }
    let order = Rc::new(k.order);
    let dismiss = actions.clone();
    let shade_dismiss = actions.clone();
    let root =
        k.w.use_keyed_state("queue-workspace-focus-root", k.cx, |_, cx| {
            cx.focus_handle()
        })
        .read(k.cx)
        .clone();
    if m.snapshot.is_some() {
        let init =
            k.w.use_keyed_state("queue-workspace-ready-focus", k.cx, |_, _| false);
        if !*init.read(k.cx) {
            init.update(k.cx, |v, _| *v = true);
            k.w.on_next_frame(move |w, cx| target.focus(w, cx));
        }
    }
    let h = (k.w.viewport_size().height.as_f32() - 48.).max(80.);
    let width = (k.w.viewport_size().width.as_f32() - 32.).clamp(80., 680.);
    let card = mark("queue-workspace-surface", column())
        .id("queue-workspace-dialog-panel")
        .role(Role::Dialog)
        .aria_label(tr("队列与会话", "Queue & Sessions"))
        .w(px(width))
        .max_h(px(h))
        .rounded(p.dialog_radius)
        .bg(p.app_bg)
        .text_color(p.fg)
        .text_size(px(14.))
        .line_height(px(23.1))
        .border_1()
        .border_color(p.card_border)
        .shadow(vec![BoxShadow {
            inset: false,
            color: black().opacity(0.2),
            offset: point(px(0.), px(18.)),
            blur_radius: px(70.),
            spread_radius: px(0.),
        }])
        .overflow_hidden()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(header)
        .child(nav)
        .child(
            div()
                .id("queue-workspace-body")
                .min_h_0()
                .overflow_y_scroll()
                .child(body),
        );
    let scrim = div()
        .id("qws-scrim")
        .absolute()
        .inset_0()
        .bg(black().opacity(0.4))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, _, cx| {
            shade_dismiss.dispatch(&DialogsAction::DismissModal);
            cx.stop_propagation();
        });
    let (back, panel) = if let Some(mv) = motion {
        (mv.backdrop(scrim), mv.panel(card))
    } else {
        (scrim.into_any_element(), card.into_any_element())
    };
    div()
        .id("queue-workspace-dialog")
        .track_focus(&root)
        .absolute()
        .inset_0()
        .flex()
        .items_start()
        .justify_start()
        .child(back)
        .child(panel)
        .capture_key_down(move |e, w, cx| {
            if e.keystroke.key == "tab" && !order.is_empty() {
                let current = order.iter().position(|h| h.is_focused(w));
                let idx = match (current, e.keystroke.modifiers.shift) {
                    (Some(i), true) => (i + order.len() - 1) % order.len(),
                    (Some(i), false) => (i + 1) % order.len(),
                    (None, true) => order.len() - 1,
                    _ => 0,
                };
                order[idx].focus(w, cx);
                w.prevent_default();
                cx.stop_propagation();
            }
        })
        .on_key_down(move |e, w, cx| {
            // Stopping a printable key before GPUI's platform input handler runs
            // also drops its text. The editor owns Escape during IME composition.
            if name_focus.as_ref().is_some_and(|f| f.is_focused(w)) {
                return;
            }
            if e.keystroke.key == "escape" {
                dismiss.dispatch(&DialogsAction::DismissModal);
                w.prevent_default()
            }
            cx.stop_propagation();
        })
        .into_any_element()
}
