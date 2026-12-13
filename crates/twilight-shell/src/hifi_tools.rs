//! HiFi console tools observe the application-owned transport, not a window-local countdown.
use crate::player_bar::{HifiToolsAction, HifiToolsBridge};
use crate::view_model::{HifiPanelState, ShellAction, ShellActions};
use gpui::{App, FontWeight, Hsla, Role, Window, div, prelude::*, px, rgb, rgba};
use twilight_core::playback::{AbLoopMode, BookmarkKind};
use twilight_core::{SleepTimerMode as Mode, SleepTimerState};
use twilight_ui::{BohrInput, BohrSelect, SelectOption};

#[derive(IntoElement)]
pub(super) struct ToolsPanel {
    pub locale: twilight_core::AppLocale,
    pub state: HifiPanelState,
    pub actions: ShellActions,
    pub dark: bool,
    pub ink: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub border: Hsla,
}

pub(crate) fn choices(
    locale: twilight_core::AppLocale,
    default: u32,
    armed: Option<u32>,
) -> Vec<(String, String, Option<(Mode, u32)>)> {
    let is_en = locale == twilight_core::AppLocale::EnUs;
    let mut choices = vec![(
        "off".into(),
        if is_en { "Sleep timer off" } else { "睡眠关闭" }.into(),
        None,
    )];
    let mut minutes = vec![15, 30, 60];
    if !minutes.contains(&default) {
        minutes.insert(0, default);
    }
    if let Some(armed) = armed
        && !minutes.contains(&armed)
    {
        minutes.insert(0, armed);
    }
    for m in minutes {
        choices.push((
            m.to_string(),
            twilight_core::i18n::translate_with(
                locale,
                "playerBar.sleepTimer.stopInMinutes",
                &[("minutes", m.to_string().into())].into(),
            ),
            Some((Mode::Minutes, m)),
        ));
    }
    choices.push((
        "trackEnd".into(),
        if is_en {
            "End of track"
        } else {
            "当前曲结束"
        }
        .into(),
        Some((Mode::TrackEnd, default)),
    ));
    choices.push((
        "queueEnd".into(),
        if is_en {
            "End of queue"
        } else {
            "队列结束"
        }
        .into(),
        Some((Mode::QueueEnd, default)),
    ));
    choices
}

/// GPUI text has no CSS letter spacing. Use one shaped run per glyph for short instrument labels only.
pub(super) fn tracked(text: &str, gap: f32) -> gpui::Div {
    div()
        .flex()
        .items_baseline()
        .gap(px(gap))
        .children(text.chars().map(|c| {
            div().child(if c == ' ' {
                "\u{a0}".into()
            } else {
                c.to_string()
            })
        }))
}

pub(crate) fn describe(
    locale: twilight_core::AppLocale,
    timer: Option<&SleepTimerState>,
    default: u32,
) -> (String, String) {
    let is_en = locale == twilight_core::AppLocale::EnUs;
    let Some(timer) = timer else {
        return (
            "off".into(),
            if is_en {
                "Keeps playing when off; stop after minutes, track end, or queue end."
            } else {
                "关闭后保持播放；可选分钟数或曲末 / 队列末停止。"
            }
            .into(),
        );
    };
    if timer.triggered {
        return (
            "off".into(),
            if is_en {
                "Sleep timer triggered"
            } else {
                "睡眠定时器已触发"
            }
            .into(),
        );
    }
    match timer.mode {
        Mode::Minutes => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as i64;
            let minutes = ((timer.ends_at_ms.unwrap_or(now) - now + 59_999) / 60_000).max(1);
            (
                timer.minutes.unwrap_or(default).to_string(),
                twilight_core::i18n::translate_with(
                    locale,
                    "playerBar.sleepTimer.stopInMinutes",
                    &[("minutes", minutes.into())].into(),
                ),
            )
        }
        Mode::TrackEnd => (
            "trackEnd".into(),
            twilight_core::i18n::translate(locale, "playerBar.sleepTimer.stopTrackEnd"),
        ),
        Mode::QueueEnd => (
            "queueEnd".into(),
            twilight_core::i18n::translate(locale, "playerBar.sleepTimer.stopQueueEnd"),
        ),
    }
}

pub(crate) fn format_tool_time(sec: f64) -> String {
    if !sec.is_finite() || sec < 0.0 {
        return "--:--".to_string();
    }
    let total = sec.floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

impl RenderOnce for ToolsPanel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = self.locale;
        let is_en = locale == twilight_core::AppLocale::EnUs;
        let timer = self.state.sleep_timer;
        let menu = window.use_keyed_state("hifi-sleep-choices", cx, |_, _| {
            None::<Option<SleepTimerState>>
        });
        let opened = menu.read(cx).is_some();
        let (id, note) = describe(locale, timer.as_ref(), self.state.sleep_default_minutes);
        let options = choices(
            locale,
            self.state.sleep_default_minutes,
            timer.as_ref().filter(|s| s.active).and_then(|s| s.minutes),
        );
        let opts = options
            .iter()
            .map(|(id, label, _)| SelectOption::new(id.clone(), label.clone()))
            .collect();
        let current = options
            .iter()
            .position(|(key, _, _)| key == &id)
            .unwrap_or(0);
        let keyboard_choices = options.clone();
        let keyboard_timer = timer.clone();
        let keyboard_actions = self.actions.clone();
        let focus = window
            .use_keyed_state("hifi-sleep-focus", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let menu_toggle = menu.clone();
        let menu_select = menu.clone();
        let key_menu = menu.clone();
        let rate_actions = self.actions.clone();
        let selector = BohrSelect::new("hifi-sleep", id, opts)
            .open(opened)
            .disabled(!self.state.tools_enabled)
            .on_toggle(move |open, win, cx| {
                menu_toggle.update(cx, |slot, _| *slot = open.then(|| timer.clone()));
                win.refresh();
            })
            .on_menu_outside(move |_, win, cx| {
                menu.update(cx, |slot, _| *slot = None);
                win.refresh();
            })
            .on_select(move |key, _, cx| {
                if let Some(expected) = menu_select.read(cx).clone()
                    && let Some((_, _, selection)) =
                        options.iter().find(|(id, _, _)| id == key.as_ref())
                {
                    self.actions.dispatch(&ShellAction::SleepTimer {
                        expected,
                        selection: *selection,
                    });
                }
            })
            .w_full();
        let field = div()
            .id("hifi-sleep-combo")
            .track_focus(&focus)
            .tab_stop(self.state.tools_enabled)
            .focus_visible(|s| s.border_2().border_color(gpui::rgb(0x818cf8)))
            .rounded(px(10.))
            .when(self.state.tools_enabled, |d| {
                d.on_key_down(move |e, win, cx| {
                    let choose = match e.keystroke.key.as_str() {
                        "up" => Some(current.saturating_sub(1)),
                        "down" => Some((current + 1).min(keyboard_choices.len() - 1)),
                        "home" => Some(0),
                        "end" => Some(keyboard_choices.len() - 1),
                        "escape" if opened => None,
                        "space" | "enter" => {
                            key_menu.update(cx, |slot, _| {
                                *slot = (!opened).then(|| keyboard_timer.clone())
                            });
                            win.refresh();
                            cx.stop_propagation();
                            return;
                        }
                        _ => return,
                    };
                    if let Some(i) = choose {
                        keyboard_actions.dispatch(&ShellAction::SleepTimer {
                            expected: key_menu
                                .read(cx)
                                .clone()
                                .unwrap_or_else(|| keyboard_timer.clone()),
                            selection: keyboard_choices[i].2,
                        });
                    }
                    key_menu.update(cx, |slot, _| *slot = None);
                    win.refresh();
                    cx.stop_propagation();
                })
            })
            .child(selector);
        let card = |number: &'static str, title: &'static str, hint: &'static str| {
            div()
                .w_full()
                .p(px(13.))
                .rounded(px(16.))
                .border_1()
                .border_color(self.border)
                .bg(if self.dark {
                    rgba(0xffffff0d)
                } else {
                    rgba(0xffffffd9)
                })
                .flex()
                .flex_col()
                .gap(px(10.))
                .text_size(px(12.))
                .line_height(px(18.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .font_family("Twilight Deck Mono")
                                .child(
                                    div()
                                        .text_size(px(9.5))
                                        .text_color(self.accent)
                                        .child(number),
                                )
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(self.ink)
                                        .text_size(px(11.))
                                        .child(tracked(title, 1.98)),
                                ),
                        )
                        .child(div().text_color(self.muted).text_size(px(10.5)).child(hint)),
                )
        };
        let sleep = card("01", "SLEEP TIMER", if is_en { "Timed Stop" } else { "定时停止" })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(div().text_color(self.muted).text_size(px(9.)).child(if is_en { "Mode" } else { "模式" }))
                    .child(field),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .line_height(px(17.))
                    .text_color(self.muted)
                    .child(note),
            );
        let rate = self.state.playback_rate;
        let label = if rate.fract() == 0. {
            format!("{rate:.1}x")
        } else {
            format!("{rate}x")
        };
        let rate_focus = window
            .use_keyed_state("hifi-rate-key", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let key_actions = rate_actions.clone();
        let rate_button = div()
            .on_children_prepainted(|b, _, cx| {
                twilight_ui::audit::record("hifi-rate-cycle".into(), b, cx)
            })
            .id("hifi-rate-cycle")
            .track_focus(&rate_focus)
            .tab_stop(self.state.tools_enabled)
            .px(px(12.))
            .py(px(6.))
            .rounded(px(10.))
            .border_1()
            .border_color(if rate != 1. {
                self.accent.opacity(0.38)
            } else {
                self.border
            })
            .bg(if rate != 1. {
                self.accent.opacity(0.18)
            } else {
                self.muted.opacity(0.08)
            })
            .text_color(if rate != 1. { self.accent } else { self.ink })
            .font_weight(FontWeight::SEMIBOLD)
            .when(self.state.tools_enabled, |b| {
                b.cursor_pointer()
                    .hover(|s| s.bg(self.muted.opacity(0.18)))
                    .focus_visible(|s| s.border_color(self.accent))
                    .on_key_down(move |e, _, cx| {
                        if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                            key_actions.dispatch(&ShellAction::CyclePlaybackRate);
                            cx.stop_propagation();
                        }
                    })
                    .on_click(move |_, _, _| rate_actions.dispatch(&ShellAction::CyclePlaybackRate))
            })
            .child(if is_en { "Cycle" } else { "切换" });
        let speed = card("02", "PLAYBACK RATE", if is_en { "Speed" } else { "倍速" })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .font_family("Twilight Deck Mono")
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(px(13.))
                                    .text_color(self.ink)
                                    .child(label),
                            )
                            .child(
                                div()
                                    .text_color(self.muted)
                                    .text_size(px(11.))
                                    .child(if is_en {
                                        format!("Playback speed {rate}x")
                                    } else {
                                        format!("播放倍速 {rate}x")
                                    }),
                            ),
                    )
                    .child(rate_button),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .line_height(px(17.))
                    .text_color(self.muted)
                    .child(if is_en {
                        "Cycle 0.75x → 1x → 1.25x → 1.5x → 2x. Non-1x disables bit-perfect."
                    } else {
                        "循环切换 0.75x → 1x → 1.25x → 1.5x → 2x。非 1x 会关闭 bit-perfect。"
                    }),
            );
        let bridge = cx.try_global::<HifiToolsBridge>().cloned().unwrap_or_default();
        let dispatch_tool = {
            let on_action = bridge.on_action.clone();
            move |action: HifiToolsAction, cx: &mut App| {
                if let Some(cb) = &on_action {
                    cb(action, cx);
                }
            }
        };

        let ab = &bridge.ab_loop;
        let ab_enabled = self.state.tools_enabled && ab.available;
        let active = matches!(ab.mode, AbLoopMode::Native | AbLoopMode::Soft);
        let live = self.state.tools_enabled && !ab.available;
        let ab_status = if active {
            if is_en { "Looping" } else { "循环中" }
        } else if ab.a.is_some() {
            if is_en { "Point A set" } else { "已设起点 A" }
        } else if live {
            if is_en { "Unavailable" } else { "不可用" }
        } else if is_en {
            "Not set"
        } else {
            "未设置"
        };
        let ab_hint = if live {
            if is_en {
                "Live streams do not support A-B loops"
            } else {
                "直播流不支持 A-B 循环"
            }
        } else if ab.a.is_none() {
            if is_en {
                "Set A-B loop start"
            } else {
                "设置 A-B 循环起点"
            }
        } else if ab.b.is_none() {
            if is_en {
                "Set A-B loop end (right-click to clear)"
            } else {
                "设置 A-B 循环终点（右键清除）"
            }
        } else if is_en {
            "Clear A-B loop (right-click also clears)"
        } else {
            "清除 A-B 循环（右键也可清除）"
        };
        let tool_btn = |id: &'static str,
                        label: &'static str,
                        active: bool,
                        enabled: bool,
                        action: HifiToolsAction,
                        window: &mut Window,
                        cx: &mut App| {
            let audit_id = id.to_string();
            let focus = window
                .use_keyed_state(format!("{id}-focus"), cx, |_, cx| cx.focus_handle().tab_stop(true))
                .read(cx)
                .clone();
            let disp_click = dispatch_tool.clone();
            let disp_key = dispatch_tool.clone();
            let key_action = action.clone();
            div()
                .on_children_prepainted(move |b, _, cx| {
                    twilight_ui::audit::record(audit_id.clone(), b, cx)
                })
                .id(id)
                .role(Role::Button)
                .aria_label(if id=="hifi-ab-loop-toggle" {ab_hint} else {label})
                .when(enabled, |d| d.track_focus(&focus))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(9.))
                .border_1()
                .border_color(if active {
                    self.accent.opacity(0.45)
                } else {
                    self.border
                })
                .bg(if active {
                    self.accent.opacity(0.18)
                } else {
                    self.muted.opacity(0.08)
                })
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if !enabled {
                    self.muted.opacity(0.55)
                } else if active {
                    self.accent
                } else {
                    self.ink
                })
                .when(enabled, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(self.muted.opacity(0.18)))
                        .focus_visible(|s| s.border_color(self.accent))
                        .on_key_down(move |e, w, cx| {
                            if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                                w.prevent_default();
                                disp_key(key_action.clone(), cx);
                                cx.stop_propagation();
                            }
                        })
                        .on_click(move |_, _, cx| disp_click(action.clone(), cx))
                })
                .child(label)
        };

        let ab_card = card("03", "A-B LOOP", if is_en { "Section Loop" } else { "区间循环" })
            .child(div().flex().items_center().justify_between().gap(px(8.))
                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.))
                    .child(div().font_weight(FontWeight::BOLD).text_size(px(12.5)).text_color(self.ink).child(ab_status))
                    .child(div().text_size(px(11.)).text_color(self.muted).child(ab_hint)))
                .child(div().flex().gap(px(6.))
                    .child(tool_btn("hifi-ab-loop-toggle","A-B",active,ab_enabled,HifiToolsAction::ToggleAbLoop,window,cx))
                    .child(tool_btn("hifi-ab-loop-clear",if is_en {"Clear"} else {"清除"},false,ab_enabled && (ab.a.is_some()||ab.b.is_some()),HifiToolsAction::ClearAbLoop,window,cx))))
            .child(div().text_size(px(11.)).text_color(self.muted).child(if is_en {
                "First click sets start A, second sets end B and starts looping; clear anytime. Not supported for live streams."
            } else {
                "第一次点击设起点，第二次设终点并进入循环；可随时清除。直播流不支持。"
            }))
            .when_some(ab.error.clone(), |d, err| {
                d.child(
                    div()
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(8.))
                        .bg(rgb(0xef4444).opacity(0.14))
                        .border_1()
                        .border_color(rgb(0xef4444).opacity(0.35))
                        .text_size(px(11.))
                        .text_color(rgb(0xf87171))
                        .child(err),
                )
            });

        let bm_state = &bridge.bookmarks;
        let bm_enabled = self.state.tools_enabled && bm_state.available;
        let editing_id = window.use_keyed_state("hifi-bm-edit-id", cx, |_, _| None::<String>);
        let editing_text = window.use_keyed_state("hifi-bm-edit-text", cx, |_, _| String::new());
        let cur_edit_id = editing_id.read(cx).clone();
        let cur_edit_text = editing_text.read(cx).clone();

        let mut bookmarks_card = card("05", "BOOKMARKS", if is_en { "Bookmarks" } else { "书签" })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(self.muted)
                            .child(if is_en {
                                format!("{} bookmark(s)", bm_state.items.len())
                            } else {
                                format!("{} 个书签", bm_state.items.len())
                            }),
                    )
                    .child(tool_btn(
                        "hifi-bookmark-add",
                        if is_en { "Add" } else { "添加" },
                        false,
                        bm_enabled,
                        HifiToolsAction::AddBookmark(None),
                        window,
                        cx,
                    )),
            )
            .when_some(bm_state.error.clone(), |d, error| d.child(
                div().id("hifi-bookmark-save-error").role(Role::Alert).text_size(px(11.))
                    .text_color(self.ink).child(if is_en {
                        format!("Resume position not saved: {error}")
                    } else {
                        format!("续播位置未保存：{error}")
                    })
            ))
            .when_some(bm_state.resume_offer.clone(), |d, offer| {
                let disp_acc = dispatch_tool.clone();
                let disp_dis = dispatch_tool.clone();
                d.child(
                    div()
                        .p(px(8.))
                        .rounded(px(10.))
                        .bg(self.accent.opacity(0.12))
                        .border_1()
                        .border_color(self.accent.opacity(0.35))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(self.ink)
                                .child(if is_en {
                                    format!("Resume from {}", format_tool_time(offer.position_seconds))
                                } else {
                                    format!("从 {} 继续", format_tool_time(offer.position_seconds))
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .id("hifi-bookmark-resume-accept")
                                        .px(px(8.))
                                        .py(px(4.))
                                        .rounded(px(7.))
                                        .bg(self.accent.opacity(0.24))
                                        .text_size(px(10.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(self.ink)
                                        .cursor_pointer()
                                        .on_click(move |_, _, cx| {
                                            disp_acc(HifiToolsAction::AcceptResumeOffer, cx);
                                        })
                                        .child(if is_en { "Resume" } else { "继续" }),
                                )
                                .child(
                                    div()
                                        .id("hifi-bookmark-resume-dismiss")
                                        .px(px(8.))
                                        .py(px(4.))
                                        .rounded(px(7.))
                                        .bg(self.muted.opacity(0.14))
                                        .text_size(px(10.5))
                                        .text_color(self.muted)
                                        .cursor_pointer()
                                        .on_click(move |_, _, cx| {
                                            disp_dis(HifiToolsAction::DismissResumeOffer, cx);
                                        })
                                        .child(if is_en { "Dismiss" } else { "忽略" }),
                                ),
                        ),
                )
            });

        if bm_state.items.is_empty() {
            bookmarks_card = bookmarks_card.child(
                div()
                    .text_size(px(11.))
                    .text_color(self.muted)
                    .child(if bm_enabled {
                        if is_en {
                            "No bookmarks yet. Click Add to mark the current position."
                        } else {
                            "暂无书签，点击“添加”标记当前播放位置。"
                        }
                    } else if is_en {
                        "Bookmarks cannot be saved for the current track."
                    } else {
                        "当前曲目不可保存书签。"
                    }),
            );
        } else {
            let mut list = div().flex().flex_col().gap(px(6.));
            for (idx, bm) in bm_state.items.iter().enumerate() {
                let is_editing = cur_edit_id.as_deref() == Some(bm.id.as_str());
                if is_editing {
                    let id_save = bm.id.clone();
                    let id_submit = bm.id.clone();
                    let edit_id_save = editing_id.clone();
                    let edit_id_submit = editing_id.clone();
                    let edit_id_cancel = editing_id.clone();
                    let edit_id_esc = editing_id.clone();
                    let edit_text_change = editing_text.clone();
                    let edit_text_save = editing_text.clone();
                    let disp_save = dispatch_tool.clone();
                    let disp_submit = dispatch_tool.clone();
                    list = list.child(
                        div()
                            .p(px(8.))
                            .rounded(px(10.))
                            .border_1()
                            .border_color(self.accent.opacity(0.4))
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                BohrInput::new("hifi-bookmark-rename-input", cur_edit_text.clone())
                                    .max_length(120)
                                    .select_on_mount(true)
                                    .on_change(move |v, _, cx| {
                                        edit_text_change.update(cx, |s, cx| {
                                            *s = v;
                                            cx.notify();
                                        });
                                    })
                                    .on_submit(move |v, _, cx| {
                                        disp_submit(
                                            HifiToolsAction::RenameBookmark {
                                                id: id_submit.clone(),
                                                label: v.to_string(),
                                            },
                                            cx,
                                        );
                                        edit_id_submit.update(cx, |s, _| *s = None);
                                    })
                                    .on_cancel(move |_, cx| {
                                        edit_id_esc.update(cx, |s, _| *s = None);
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .id("hifi-bookmark-rename-cancel")
                                            .px(px(8.))
                                            .py(px(4.))
                                            .rounded(px(7.))
                                            .bg(self.muted.opacity(0.14))
                                            .text_size(px(10.5))
                                            .text_color(self.muted)
                                            .cursor_pointer()
                                            .on_click(move |_, _, cx| {
                                                edit_id_cancel.update(cx, |s, _| *s = None);
                                            })
                                            .child(if is_en { "Cancel" } else { "取消" }),
                                    )
                                    .child(
                                        div()
                                            .id("hifi-bookmark-rename-save")
                                            .px(px(8.))
                                            .py(px(4.))
                                            .rounded(px(7.))
                                            .bg(self.accent.opacity(0.24))
                                            .text_size(px(10.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(self.ink)
                                            .cursor_pointer()
                                            .on_click(move |_, _, cx| {
                                                let latest_label =
                                                    edit_text_save.read(cx).to_string();
                                                disp_save(
                                                    HifiToolsAction::RenameBookmark {
                                                        id: id_save.clone(),
                                                        label: latest_label,
                                                    },
                                                    cx,
                                                );
                                                edit_id_save.update(cx, |s, _| *s = None);
                                            })
                                            .child(if is_en { "Save" } else { "保存" }),
                                    ),
                            ),
                    );
                } else {
                    let jump_id = format!("hifi-bookmark-jump-{idx}");
                    let jump_audit = jump_id.clone();
                    let rename_id = format!("hifi-bookmark-rename-{idx}");
                    let del_id = format!("hifi-bookmark-delete-{idx}");
                    let bm_id_jump = bm.id.clone();
                    let bm_id_ren = bm.id.clone();
                    let bm_label_ren = bm.label.clone();
                    let bm_id_del = bm.id.clone();
                    let disp_jump = dispatch_tool.clone();
                    let disp_del = dispatch_tool.clone();
                    let edit_id_open = editing_id.clone();
                    let edit_text_open = editing_text.clone();
                    list = list.child(
                        div()
                            .px(px(8.))
                            .py(px(6.))
                            .rounded(px(9.))
                            .border_1()
                            .border_color(self.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.))
                            .child(
                                div()
                                    .on_children_prepainted(move |b, _, cx| {
                                        twilight_ui::audit::record(jump_audit.clone(), b, cx);
                                    })
                                    .id(gpui::SharedString::from(jump_id))
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .cursor_pointer()
                                    .on_click(move |_, _, cx| {
                                        disp_jump(
                                            HifiToolsAction::JumpBookmark(bm_id_jump.clone()),
                                            cx,
                                        );
                                    })
                                    .child(
                                        div()
                                            .font_family("Twilight Deck Mono")
                                            .text_size(px(11.))
                                            .text_color(self.accent)
                                            .child(format_tool_time(bm.position_seconds)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_size(px(11.5))
                                            .text_color(self.ink)
                                            .child(bm.label.clone()),
                                    )
                                    .when(bm.kind == BookmarkKind::Resume, |d| {
                                        d.child(
                                            div()
                                                .px(px(5.))
                                                .py(px(1.))
                                                .rounded(px(5.))
                                                .bg(self.accent.opacity(0.18))
                                                .text_size(px(9.5))
                                                .text_color(self.accent)
                                                .child(if is_en { "Resume" } else { "续播" }),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .id(gpui::SharedString::from(rename_id))
                                            .px(px(6.))
                                            .py(px(3.))
                                            .rounded(px(6.))
                                            .bg(self.muted.opacity(0.10))
                                            .text_size(px(10.))
                                            .text_color(self.muted)
                                            .cursor_pointer()
                                            .on_click(move |_, _, cx| {
                                                edit_id_open.update(cx, |s, _| {
                                                    *s = Some(bm_id_ren.clone())
                                                });
                                                edit_text_open.update(cx, |s, _| {
                                                    *s = bm_label_ren.clone()
                                                });
                                            })
                                            .child(if is_en { "Rename" } else { "重命名" }),
                                    )
                                    .child(
                                        div()
                                            .id(gpui::SharedString::from(del_id))
                                            .px(px(6.))
                                            .py(px(3.))
                                            .rounded(px(6.))
                                            .bg(self.muted.opacity(0.10))
                                            .text_size(px(10.))
                                            .text_color(self.muted)
                                            .cursor_pointer()
                                            .on_click(move |_, _, cx| {
                                                disp_del(
                                                    HifiToolsAction::RemoveBookmark(
                                                        bm_id_del.clone(),
                                                    ),
                                                    cx,
                                                );
                                            })
                                            .child(if is_en { "Delete" } else { "删除" }),
                                    ),
                            ),
                    );
                }
            }
            bookmarks_card = bookmarks_card.child(list);
        }

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(sleep)
            .child(speed)
            .child(ab_card)
            .child(crate::drawers::render_cast_deck_card(
                locale,
                &cx.try_global::<crate::player_bar::CastDeckBridge>().cloned().unwrap_or_default(),
                self.dark,self.ink,self.muted,self.accent,self.border))
            .child(bookmarks_card)
    }
}
