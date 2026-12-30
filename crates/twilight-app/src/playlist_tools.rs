use gpui::{
    Context, Entity, EventEmitter, FontWeight, Render, SharedString, Window, div, prelude::*, px,
};
use std::sync::Arc;
use twilight_core::{
    TwilightRuntime,
    twilight_db::{
        playlist_history as history, playlist_lifecycle, playlist_view::PlaylistSnapshot,
    },
};
use twilight_ui::{ActiveThemeState, BohrInput};

pub struct Done {
    pub changed: bool,
    pub cover: Option<String>,
}
pub struct Panel {
    rt: Arc<TwilightRuntime>,
    view: Option<Arc<PlaylistSnapshot>>,
    entries: Vec<history::Entry>,
    trash: bool,
    name: String,
    description: String,
    reset: bool,
    busy: bool,
    error: String,
}
impl EventEmitter<Done> for Panel {}
impl Panel {
    pub fn open(
        rt: Arc<TwilightRuntime>,
        view: Option<Arc<PlaylistSnapshot>>,
        cx: &mut gpui::App,
    ) -> Entity<Self> {
        cx.new(|_| {
            let mut s = Self {
                rt,
                view,
                entries: Vec::new(),
                trash: false,
                name: String::new(),
                description: String::new(),
                reset: false,
                busy: false,
                error: String::new(),
            };
            if let Some(v) = &s.view {
                s.name = v.playlist.name.clone();
                s.description = v.playlist.description.clone();
            } else {
                match history::list(s.rt.app().db()) {
                    Ok(entries) => {
                        s.trash = entries.iter().all(|e| e.deleted) && !entries.is_empty();
                        s.entries = entries
                    }
                    Err(e) => s.error = e.to_string(),
                }
            }
            s
        })
    }

    fn act(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        match key {
            "close" => cx.emit(Done {
                changed: false,
                cover: None,
            }),
            "reset" => self.reset = !self.reset,
            "trash" | "actions" => {
                self.trash = key == "trash";
                self.error.clear()
            }
            "cover" | "save" => {
                let Some(view) = &self.view else { return };
                let p = &view.playlist;
                let changed =
                    self.name != p.name || self.description != p.description || self.reset;
                if changed
                    && let Err(e) = playlist_lifecycle::edit_details(
                        self.rt.app().db(),
                        &p.id,
                        p.revision,
                        &self.name,
                        &self.description,
                        self.reset,
                    )
                {
                    self.error = e.to_string()
                } else {
                    cx.emit(Done {
                        changed,
                        cover: (key == "cover").then(|| p.id.clone()),
                    })
                }
            }
            _ => {
                if let Ok(id) = key.parse::<i64>() {
                    let db = self.rt.app().db().clone();
                    self.busy = true;
                    self.error.clear();
                    let task = cx
                        .background_executor()
                        .spawn(async move { history::restore(&db, id) });
                    cx.spawn(async move |weak, cx| {
                        let result = task.await;
                        let _ = weak.update(cx, |s, cx| {
                            s.busy = false;
                            match result {
                                Ok(()) => cx.emit(Done {
                                    changed: true,
                                    cover: None,
                                }),
                                Err(e) => s.error = e.to_string(),
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                }
            }
        }
        cx.notify()
    }
}

impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = ActiveThemeState::for_window(w, cx)
            .cloned()
            .unwrap_or_default()
            .palette;
        let button = |id: &str, title: &'static str, selected: bool| {
            let key = id.to_owned();
            let hover = p.subtle_bg;
            let audit = format!("pl-tool-{key}");
            div()
                .on_children_prepainted(move |b, _, cx| {
                    twilight_ui::audit::record(audit.clone(), b, cx)
                })
                .id(SharedString::from(format!("pl-tool-{key}")))
                .role(gpui::Role::Button)
                .aria_label(title)
                .cursor_pointer()
                .rounded(px(7.))
                .px(px(12.))
                .py(px(8.))
                .flex_shrink_0()
                .when(selected, |d| d.bg(p.primary).text_color(gpui::white()))
                .when(!selected, |d| {
                    d.text_color(p.fg).hover(move |d| d.bg(hover))
                })
                .child(title)
                .on_click(cx.listener(move |s, _, _, cx| s.act(&key, cx)))
        };
        let mut body = div().flex().flex_col().gap(px(10.));
        let mut footer = div().flex().justify_end().gap(px(8.));
        if self.view.is_some() {
            let close = button("close", "取消", false);
            let save = button("save", "保存", true);
            let cover = button("cover", "保存并选取封面…", false);
            let reset = button(
                "reset",
                if self.reset {
                    "取消恢复默认封面"
                } else {
                    "恢复默认封面"
                },
                self.reset,
            );
            let name = cx.weak_entity();
            let desc = name.clone();
            body = body
                .child("歌单名称")
                .child(
                    BohrInput::new("edit-playlist-name", self.name.clone()).on_change(
                        move |value, _, cx| {
                            let _ = name.update(cx, |s, cx| {
                                s.name = value;
                                cx.notify()
                            });
                        },
                    ),
                )
                .child("简介")
                .child(
                    BohrInput::new("edit-playlist-description", self.description.clone())
                        .placeholder("添加简介")
                        .on_change(move |value, _, cx| {
                            let _ = desc.update(cx, |s, cx| {
                                s.description = value;
                                cx.notify()
                            });
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.))
                        .child(cover)
                        .child(reset),
                );
            footer = footer.child(close).child(save);
        } else {
            body = body.child(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(button("actions", "最近操作", !self.trash))
                    .child(button("trash", "回收站 · 30 天", self.trash)),
            );
            let mut rows = div()
                .id("history-scroll")
                .overflow_y_scroll()
                .max_h(px(300.).min(w.viewport_size().height * 0.43));
            let mut count = 0;
            for entry in self.entries.iter().filter(|e| e.deleted == self.trash) {
                count += 1;
                let date = chrono::DateTime::from_timestamp_millis(entry.time)
                    .map(|d| {
                        d.with_timezone(&chrono::Local)
                            .format("%m-%d  %H:%M")
                            .to_string()
                    })
                    .unwrap_or_default();
                rows = rows.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .py(px(8.))
                        .border_b_1()
                        .border_color(p.card_border)
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .child(div().truncate().child(entry.label.clone()))
                                .child(div().text_size(px(12.)).text_color(p.fg_muted).child(date)),
                        )
                        .child(button(
                            &entry.id.to_string(),
                            if self.trash { "恢复" } else { "撤销" },
                            false,
                        )),
                );
            }
            if count == 0 {
                rows = rows.child(
                    div()
                        .py(px(24.))
                        .text_color(p.fg_muted)
                        .child(if self.trash {
                            "回收站为空"
                        } else {
                            "暂无可撤销的操作"
                        }),
                )
            }
            body = body.child(rows);
            footer = footer.child(button("close", "关闭", false));
        }
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .justify_center()
            .items_center()
            .bg(gpui::rgba(0x00000066))
            .on_key_down(cx.listener(|s, e: &gpui::KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" {
                    s.act("close", cx)
                }
                cx.stop_propagation()
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(480.).min(w.viewport_size().width - px(28.)))
                    .max_h_full()
                    .p(px(22.))
                    .rounded(px(14.))
                    .shadow_lg()
                    .bg(p.card_bg)
                    .text_color(p.fg)
                    .text_size(px(14.))
                    .gap(px(16.))
                    .child(
                        div()
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if self.view.is_some() {
                                "编辑歌单"
                            } else {
                                "操作记录"
                            }),
                    )
                    .child(body)
                    .when(self.busy || !self.error.is_empty(), |d| {
                        d.child(if self.busy {
                            "正在恢复…".into()
                        } else {
                            self.error.clone()
                        })
                    })
                    .child(footer),
            )
    }
}
