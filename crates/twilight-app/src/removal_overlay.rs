//! Confirmation and recovery are rendered in GPUI, above the active page. The
//! controller owns the captured file set; the buttons never re-read a selection.
use super::TwilightDesktopApp;
use super::library_removal::{Mode, Surface};
use gpui::{prelude::*, *};
use twilight_ui::{ActiveThemeState, BohrButton, BohrButtonVariant as Variant};

#[derive(Clone)]
enum Action {
    Cancel,
    Accept,
    Restore(Vec<String>),
    RequestClear,
}

fn button(
    id: String,
    label: &'static str,
    style: Variant,
    action: Action,
    enabled: bool,
    handle: Option<&FocusHandle>,
    app: &WeakEntity<TwilightDesktopApp>,
) -> AnyElement {
    let app = app.clone();
    let audit = id.clone();
    let id_for_icon = id.starts_with("removal-restore-") && id != "removal-restore-all";
    let mut b = BohrButton::new(SharedString::from(id), label)
        .variant(style)
        .disabled(!enabled)
        .on_click(move |_, _, cx| {
            let _ = app.update(cx, |v, cx| match &action {
                Action::Cancel => v.removal_cancel(cx),
                Action::Accept => v.removal_accept(cx),
                Action::Restore(paths) => v.removal_restore(paths.clone(), cx),
                Action::RequestClear => v.removal_request_clear(cx),
            });
        });
    if id_for_icon {
        b = b.icon(twilight_theme::ThemeIconSlot::NavigationRefresh);
    }
    if let Some(f) = handle {
        b = b.track_focus(f.clone());
    }
    div()
        .flex()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(audit.clone(), bounds, cx)
        })
        .child(b)
        .into_any_element()
}
impl TwilightDesktopApp {
    pub(super) fn removal_overlay(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let Some(surface) = self.removal.surface.as_ref() else {
            if let Some(focus) = self.removal_return_focus.take() {
                w.focus(&focus, cx);
            }
            return None;
        };
        if self.removal_return_focus.is_none() {
            self.removal_return_focus = w.focused(cx);
        }

        let ready = !self.removal.busy;
        let kind = match surface {
            Surface::Confirm { .. } => "confirm",
            Surface::Removed { .. } => "list",
            Surface::Clear { .. } => "clear",
            Surface::Report { .. } => "report",
        };
        let (scope, initial) = w
            .use_keyed_state(format!("library-removal-focus-{kind}"), cx, |w, cx| {
                let scope = cx.focus_handle();
                let cancel = cx.focus_handle();
                w.focus(&cancel, cx);
                (scope, cancel)
            })
            .read(cx)
            .clone();
        let app = cx.entity().downgrade();
        let palette = cx.global::<ActiveThemeState>().palette.clone();
        let wide = matches!(surface, Surface::Removed { .. });
        let width = (w.viewport_size().width.as_f32() - 32.)
            .min(if wide { 720. } else { 460. })
            .max(160.);
        let max_height = (w.viewport_size().height.as_f32() - 48.).clamp(160., 720.);
        let mut pane = div()
            .id("library-removal-panel")
            .occlude()
            .w(px(width))
            .max_h(px(max_height))
            .min_h_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .p(px(22.))
            .rounded(px(8.))
            .border_1()
            .border_color(palette.card_border)
            .bg(palette.card_bg)
            .text_color(palette.fg)
            .shadow_lg();
        let cancel = |label| {
            button(
                "removal-cancel".into(),
                label,
                Variant::Secondary,
                Action::Cancel,
                ready,
                Some(&initial),
                &app,
            )
        };
        let footer = || {
            div()
                .flex()
                .flex_wrap()
                .justify_end()
                .gap(px(8.))
                .mt(px(18.))
                .flex_shrink_0()
        };
        let heading = |s: &'static str| {
            div()
                .text_size(px(19.))
                .font_weight(FontWeight::BOLD)
                .child(s)
        };
        let body = |s: String| {
            div()
                .mt(px(10.))
                .text_size(px(14.))
                .text_color(palette.fg_muted)
                .child(s)
        };
        match surface {
            Surface::Confirm { mode, files } => {
                let trash = matches!(mode, Mode::Trash);
                let (label, explain) = if trash {
                    (
                        "移到回收站",
                        "共享文件中的 CUE 曲目会一并移除；失败的文件会继续保留在音乐库中。",
                    )
                } else {
                    (
                        "从音乐库移除",
                        "文件仍保留在磁盘；共享文件中的 CUE 曲目会一并移除，可在「已从音乐库移除」中恢复。",
                    )
                };
                let question = if trash {
                    format!("确定将选中的 {files} 个本地文件移到系统回收站吗？")
                } else {
                    format!("确定从音乐库移除选中的 {files} 个本地文件？")
                };
                pane = pane
                    .child(heading(label))
                    .child(body(question))
                    .child(body(explain.into()))
                    .child(footer().child(cancel("取消")).child(button(
                        "removal-accept".into(),
                        if ready { label } else { "处理中…" },
                        Variant::Danger,
                        Action::Accept,
                        ready,
                        None,
                        &app,
                    )));
            }
            Surface::Clear { rows } => {
                pane=pane.child(heading("清除移除记录")).child(body(format!("确定清除这 {} 条已移除记录吗？文件不会被删除；清除后可重新扫描并重新加入音乐库。",rows.len())))
                    .child(footer().child(cancel("取消")).child(button("removal-accept".into(),"清除记录",Variant::Danger,Action::Accept,true,None,&app)));
            }
            Surface::Removed { rows } => {
                let count = rows.len();
                let close = app.clone();
                pane = pane.on_mouse_down_out(move |_, _, cx| {
                    let _ = close.update(cx, |v, cx| v.removal_cancel(cx));
                });
                pane = pane
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(heading("已从音乐库移除"))
                            .child(button(
                                "removal-close".into(),
                                "×",
                                Variant::Ghost,
                                Action::Cancel,
                                true,
                                None,
                                &app,
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .mt(px(5.))
                            .text_color(palette.fg_muted)
                            .child(format!("{count} 个排除项")),
                    );
                if rows.is_empty() {
                    pane = pane.child(body("暂无排除项".into()));
                } else {
                    let owner = app.clone();
                    let pal = palette.clone();
                    let list = uniform_list("removal-file-rows", count, move |ix, _w, cx| {
                        let Some(v) = owner.upgrade() else {
                            return vec![];
                        };
                        let Some(Surface::Removed { rows }) = &v.read(cx).removal.surface else {
                            return vec![];
                        };
                        ix.filter_map(|i| {
                            let row = rows.get(i)?;
                            let path = &row.path;
                            let title = if row.title.trim().is_empty() {
                                path.rsplit(['\\', '/']).next().unwrap_or(path)
                            } else {
                                &row.title
                            };
                            let date = chrono::DateTime::from_timestamp_millis(row.created_at)
                                .filter(|_| row.created_at > 0)
                                .map(|d| {
                                    d.with_timezone(&chrono::Local)
                                        .format("%Y/%m/%d %H:%M:%S")
                                        .to_string()
                                });
                            let mut name = div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_size(px(14.))
                                        .truncate()
                                        .child(title.to_owned()),
                                );
                            if !row.artist.trim().is_empty() {
                                name = name.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(pal.fg_muted)
                                        .truncate()
                                        .child(row.artist.clone()),
                                );
                            }
                            name = name.child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(pal.fg_muted)
                                    .truncate()
                                    .child(path.clone()),
                            );
                            if let Some(date) = date {
                                name = name.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(pal.fg_muted)
                                        .child(date),
                                );
                            }
                            Some(
                                div()
                                    .w_full()
                                    .h(px(110.))
                                    .px(px(4.))
                                    .flex()
                                    .items_center()
                                    .gap(px(16.))
                                    .border_b_1()
                                    .border_color(pal.card_border)
                                    .child(name)
                                    .child(button(
                                        format!("removal-restore-{i}"),
                                        "恢复",
                                        Variant::Secondary,
                                        Action::Restore(vec![path.clone()]),
                                        true,
                                        None,
                                        &owner,
                                    ))
                                    .into_any_element(),
                            )
                        })
                        .collect::<Vec<_>>()
                    })
                    .mt(px(18.))
                    .w_full()
                    .h(px((count as f32 * 110.).min((max_height - 175.).max(80.))));
                    pane = pane.child(list);
                }
                pane = pane.child(
                    footer()
                        .child(cancel("关闭"))
                        .child(button(
                            "removal-restore-all".into(),
                            "全部恢复",
                            Variant::Primary,
                            Action::Restore(rows.iter().map(|r| r.path.clone()).collect()),
                            count > 0,
                            None,
                            &app,
                        ))
                        .child(button(
                            "removal-clear".into(),
                            "清除记录",
                            Variant::Danger,
                            Action::RequestClear,
                            count > 0,
                            None,
                            &app,
                        )),
                );
            }
            Surface::Report { message, failures } => {
                pane = pane.child(heading("处理结果")).child(body(message.clone()));
                if !failures.is_empty() {
                    let mut list = div()
                        .id("removal-failures")
                        .mt(px(8.))
                        .max_h(px((max_height - 170.).max(65.)))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(8.));
                    for (path, why) in failures {
                        list = list.child(
                            div()
                                .text_size(px(12.))
                                .child(path.clone())
                                .child(div().text_color(palette.fg_muted).child(why.clone())),
                        );
                    }
                    pane = pane.child(list);
                }
                pane = pane.child(footer().child(cancel("关闭")));
            }
        }
        let dismiss = app.clone();
        let trap = scope.clone();
        Some(
            div()
                .id("library-removal-backdrop")
                .track_focus(&scope)
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .child(twilight_ui::BackdropBlur::new(
                    "library-removal-blur",
                    px(4.),
                ))
                .child(div().absolute().inset_0().bg(gpui::black().opacity(0.5)))
                .on_key_down(move |ev, w, cx| {
                    if ev.keystroke.key == "escape" {
                        let _ = dismiss.update(cx, |v, cx| v.removal_cancel(cx));
                        w.prevent_default();
                        cx.stop_propagation();
                    } else if ev.keystroke.key == "tab" {
                        if ev.keystroke.modifiers.shift {
                            w.focus_prev(cx)
                        } else {
                            w.focus_next(cx)
                        };
                        if !trap.contains_focused(w, cx) {
                            w.focus(&initial, cx);
                        }
                        w.prevent_default();
                        cx.stop_propagation();
                    }
                })
                .child(pane)
                .into_any_element(),
        )
    }
}
