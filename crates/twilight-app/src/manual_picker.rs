use crate::external_import::view::{button, col, input, label, modal_focus, row, trap_tab, val};
use gpui::{Context, MouseButton, Role, Task, Window, prelude::*, px};
use serde_json::Value;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use twilight_core::external_import::ExternalImports;
use twilight_ui::ActiveThemeState;
pub(super) enum ResultEvent {
    Close,
    Changed(usize),
}
pub(super) struct Picker {
    service: Arc<ExternalImports>,
    old: String,
    revision: i64,
    track: Value,
    source: String,
    query: String,
    found: Vec<Value>,
    error: String,
    searching: bool,
    applying: bool,
    cancel: Arc<AtomicBool>,
    job: Option<Task<()>>,
}
impl gpui::EventEmitter<ResultEvent> for Picker {}
impl Drop for Picker {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release)
    }
}
impl Picker {
    pub(super) fn new(
        service: Arc<ExternalImports>,
        old: String,
        revision: i64,
        track: Value,
        source: String,
    ) -> Self {
        let query = [val(&track, "title", ""), val(&track, "artist", "")]
            .into_iter()
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        Self {
            service,
            old,
            revision,
            track,
            source,
            query,
            found: vec![],
            error: String::new(),
            searching: false,
            applying: false,
            cancel: Default::default(),
            job: None,
        }
    }
    fn search(&mut self, cx: &mut Context<Self>) {
        if self.applying || self.query.trim().is_empty() {
            return;
        }
        self.cancel.store(true, Ordering::Release);
        self.cancel = Arc::default();
        let cancel = self.cancel.clone();
        let (service, old, query) = (
            self.service.clone(),
            self.old.clone(),
            self.query.trim().to_owned(),
        );
        self.searching = true;
        self.error.clear();
        self.found.clear();
        let t = gpui_tokio::Tokio::spawn(cx, async move {
            service.source_candidates(&query, &old, cancel).await
        });
        self.job = Some(cx.spawn(async move |weak, cx| {
            let out = t.await.map_err(|e| e.to_string()).and_then(|v| v);
            let _ = weak.update(cx, |s, cx| {
                s.searching = false;
                match out {
                    Ok(v) => s.found = v.as_array().cloned().unwrap_or_default(),
                    Err(e) => s.error = e,
                };
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn apply(&mut self, key: String, cx: &mut Context<Self>) {
        if self.applying {
            return;
        }
        self.applying = true;
        let (s, old, rev) = (self.service.clone(), self.old.clone(), self.revision);
        let t =
            gpui_tokio::Tokio::spawn(cx, async move { s.replace_choice(rev, &old, &key).await });
        self.job = Some(cx.spawn(async move |weak, cx| {
            let out = t.await.map_err(|e| e.to_string()).and_then(|v| v);
            let _ = weak.update(cx, |s, cx| {
                s.applying = false;
                match out {
                    Ok(n) => cx.emit(ResultEvent::Changed(n)),
                    Err(e) => {
                        s.error = e;
                        cx.notify()
                    }
                }
            });
        }));
        cx.notify();
    }
}
impl gpui::Render for Picker {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let focus = modal_focus(w, cx, "playlist-source-picker-focus".into());
        let trap = focus.clone();
        let close = |s: &mut Self, cx: &mut Context<Self>| {
            if !s.applying {
                cx.emit(ResultEvent::Close)
            }
        };
        let mut dialog = col()
            .id("manual-source-picker")
            .track_focus(&focus)
            .tab_stop(false)
            .tab_group()
            .role(Role::Dialog)
            .aria_label("选择播放来源")
            .capture_key_down(cx.listener(move |s, e: &gpui::KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" && !s.applying {
                    cx.stop_propagation();
                    cx.emit(ResultEvent::Close);
                } else {
                    trap_tab(&trap, e, w, cx)
                }
            }))
            .w(px((w.viewport_size().width.as_f32() - 48.).min(650.)))
            .max_h(px(w.viewport_size().height.as_f32() * 0.8))
            .overflow_y_scroll()
            .rounded(px(18.))
            .border_1()
            .border_color(p.card_border)
            .bg(p.card_bg)
            .p(px(24.))
            .gap(px(14.))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                row()
                    .justify_between()
                    .child(
                        col()
                            .gap(px(5.))
                            .child(label("选择播放来源", 12., p.primary, true))
                            .child(label(
                                val(&self.track, "title", "信息缺失"),
                                22.,
                                p.neutral_900,
                                true,
                            ))
                            .child(label(
                                format!(
                                    "{} · {}",
                                    val(&self.track, "artist", "艺术家未提供"),
                                    val(&self.track, "album", "专辑未提供")
                                ),
                                13.,
                                p.fg_muted,
                                false,
                            )),
                    )
                    .child(button(
                        "source-close",
                        "×",
                        false,
                        !self.applying,
                        &p,
                        cx,
                        close,
                    )),
            )
            .child(
                row()
                    .gap(px(8.))
                    .child(gpui::div().flex_1().child(input(
                        "source-search-input",
                        "",
                        "输入歌名或艺术家",
                        &self.query,
                        false,
                        self.applying,
                        &p,
                        cx,
                        |s, v, _| s.query = v,
                        |s, cx| s.search(cx),
                    )))
                    .child(button(
                        "source-search",
                        if self.searching {
                            "搜索中…"
                        } else {
                            "搜索"
                        },
                        true,
                        !self.searching && !self.applying && !self.query.trim().is_empty(),
                        &p,
                        cx,
                        |s, cx| s.search(cx),
                    )),
            );
        if !self.error.is_empty() {
            dialog = dialog.child(label(&self.error, 13., p.danger, false));
        } else if self.found.is_empty() && !self.searching {
            dialog = dialog.child(label(
                "搜索本地库和已启用的流媒体来源",
                13.,
                p.fg_muted,
                false,
            ));
        }
        for (i, v) in self.found.iter().enumerate() {
            let key = val(v, "choice", "").to_string();
            let dur = v["duration"].as_f64().unwrap_or(0.) as i64;
            let time = if dur > 0 {
                format!("{}:{:02}", dur / 60, dur % 60)
            } else {
                "—".into()
            };
            dialog = dialog.child(
                row()
                    .gap(px(12.))
                    .py(px(9.))
                    .border_b_1()
                    .border_color(p.card_border)
                    .child(twilight_ui::CoverImg::new(
                        v["displayCover"].as_str().map(str::to_owned),
                        px(42.),
                        px(8.),
                    ))
                    .child(
                        col()
                            .flex_1()
                            .child(label(val(v, "title", "信息缺失"), 14., p.neutral_900, true))
                            .child(label(
                                format!(
                                    "{} · {}",
                                    val(v, "artist", "艺术家未提供"),
                                    val(v, "album", "专辑未提供")
                                ),
                                12.,
                                p.fg_muted,
                                false,
                            ))
                            .child(label(
                                format!("{} · {time}", val(v, "source", "")),
                                11.,
                                p.fg_muted,
                                false,
                            )),
                    )
                    .child(button(
                        &format!("source-use-{i}"),
                        "使用此来源",
                        false,
                        !self.applying,
                        &p,
                        cx,
                        move |s, cx| s.apply(key.clone(), cx),
                    )),
            );
        }
        let dialog = dialog.child(
            row()
                .justify_between()
                .child(label(
                    format!("当前来源：{}", self.source),
                    12.,
                    p.fg_muted,
                    false,
                ))
                .child(button(
                    "source-cancel",
                    "取消",
                    false,
                    !self.applying,
                    &p,
                    cx,
                    close,
                )),
        );
        col()
            .id("manual-source-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .items_center()
            .justify_center()
            .bg(gpui::rgba(0x00000080))
            .on_click(cx.listener(|s, _, _, cx| {
                if !s.applying {
                    cx.emit(ResultEvent::Close)
                }
            }))
            .child(dialog)
    }
}
