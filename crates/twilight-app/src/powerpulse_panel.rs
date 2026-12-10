//! Native view of the reviewed PowerPulse panel. Data comes from the installed
//! compatibility entry through Bridge 2, not from a parallel host-side model.
use super::*;
use gpui::{prelude::*, *};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;
use twilight_core::twilight_plugins::powerpulse::ID;
use twilight_ui::ActiveThemeState;

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Row {
    name: String,
    kind: String,
    level: u8,
    charging: bool,
    low: bool,
}
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Config {
    interval_sec: u64,
    updated_at: Option<String>,
}
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct Form {
    devices: Vec<Row>,
    error: Option<String>,
    config: Config,
}
pub struct Panel {
    rt: Option<Arc<TwilightRuntime>>,
    form: Option<Form>,
    busy: bool,
    read: Option<Task<()>>,
    next: Option<Task<()>>,
    #[cfg(feature = "visual-tests")]
    fixture: Option<std::collections::VecDeque<Value>>,
}
impl Panel {
    pub(crate) fn new(rt: Arc<TwilightRuntime>, cx: &mut Context<Self>) -> Self {
        let mut view = Self::empty();
        view.rt = Some(rt);
        view.refresh(false, cx);
        view
    }
    fn empty() -> Self {
        Self {
            rt: None,
            form: None,
            busy: false,
            read: None,
            next: None,
            #[cfg(feature = "visual-tests")]
            fixture: None,
        }
    }
    fn apply(&mut self, result: Result<Value, String>, cx: &mut Context<Self>) {
        self.busy = false;
        let form = result
            .and_then(|v| serde_json::from_value::<Form>(v).map_err(|e| e.to_string()))
            .unwrap_or_else(|error| Form {
                error: Some(error),
                ..Default::default()
            });
        let delay = Duration::from_secs(if form.error.is_some() { 3 } else { 5 });
        self.form = Some(form);
        cx.notify();
        self.next = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(delay).await;
            let _ = weak.update(cx, |v, cx| v.refresh(false, cx));
        }));
    }
    fn refresh(&mut self, force: bool, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        cx.notify();
        #[cfg(feature = "visual-tests")]
        if let Some(q) = self.fixture.as_mut() {
            let value = if q.len() > 1 {
                q.pop_front()
            } else {
                q.front().cloned()
            }
            .unwrap_or(Value::Null);
            self.read = Some(cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let _ = weak.update(cx, |p, cx| p.apply(Ok(value), cx));
            }));
            return;
        }
        let Some(rt) = self.rt.clone() else { return };
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            rt.invoke_experience_request(ID,&json!({"command":"powerpulse.overview","args":[{"source":"titlebar","refresh":force}]})).await.map_err(|e|e.to_string())
        });
        self.read = Some(cx.spawn(async move |weak, cx| {
            let value = job.await.map_err(|e| e.to_string()).and_then(|v| v);
            let _ = weak.update(cx, |p, cx| p.apply(value, cx));
        }));
    }
}
impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = ActiveThemeState::for_window(w, cx);
        let dark = theme.is_some_and(|t| t.palette.is_dark);
        let ink = if dark { rgb(0xf3f4f6) } else { rgb(0x1c1d21) };
        let color: Hsla = ink.into();
        let muted = color.opacity(if dark { 0.58 } else { 0.56 });
        let line: Hsla = if dark {
            rgba(0xffffff1a)
        } else {
            rgba(0x1415181f)
        }
        .into();
        let surface: Hsla = if dark {
            rgba(0x1213178c)
        } else {
            rgba(0xffffff99)
        }
        .into();
        let accent = if dark { rgb(0xf09ab4) } else { rgb(0xc2476d) };
        let danger = rgb(0xff6b6b);
        let form = self.form.as_ref();
        let rows = form.map(|f| f.devices.as_slice()).unwrap_or_default();
        let updated = form
            .and_then(|f| f.config.updated_at.as_deref())
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|d| {
                d.with_timezone(&chrono::Local)
                    .format("%H:%M:%S")
                    .to_string()
            });
        let summary = match (rows.len(), updated) {
            (0, Some(t)) => format!("更新于 {t}"),
            (0, None) => if form.is_none() {
                "正在连接…"
            } else {
                "等待设备数据"
            }
            .into(),
            (n, Some(t)) => format!("{n} 台设备 · 更新于 {t}"),
            (n, None) => format!("{n} 台设备"),
        };
        let interval = form
            .map(|f| f.config.interval_sec)
            .filter(|v| *v > 0)
            .unwrap_or(10);
        let time = if interval % 60 == 0 {
            format!("{} 分钟", interval / 60)
        } else {
            format!("{interval} 秒")
        };
        let busy = self.busy;
        let button = div()
            .on_children_prepainted(|b, _, cx| {
                twilight_ui::audit::record("powerpulse-refresh".into(), b, cx)
            })
            .id("powerpulse-refresh")
            .role(Role::Button)
            .aria_label("立即刷新")
            .aria_disabled(busy)
            .flex_shrink_0()
            .rounded(px(7.))
            .border_1()
            .border_color(line)
            .bg(surface)
            .px(px(9.))
            .py(px(4.))
            .text_size(px(11.))
            .line_height(px(16.))
            .text_color(ink)
            .when(!busy, |d| {
                d.focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .hover(|s| s.border_color(rgba(0xffffff38)))
                    .focus_visible(|s| s.border_color(accent))
                    .on_click(cx.listener(|p, _, _, cx| p.refresh(true, cx)))
                    .on_key_down(cx.listener(|p, e: &KeyDownEvent, _, cx| {
                        if matches!(e.keystroke.key.as_str(), "enter" | "space") && !e.is_held {
                            p.refresh(true, cx);
                            cx.stop_propagation()
                        }
                    }))
            })
            .when(busy, |d| d.opacity(0.45))
            .child("刷新");
        #[cfg(feature = "visual-tests")]
        if cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
        {
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("powerpulse-state".into(),json!({"busy":busy,"rows":rows.len(),"levels":rows.iter().map(|r|r.level).collect::<Vec<_>>(),"error":form.and_then(|f|f.error.clone()),"interval":interval,"summary":summary,"dark":dark}).to_string());
        }
        let mut list = div()
            .id("powerpulse-list")
            .w_full()
            .max_h(px(330.))
            .overflow_y_scroll()
            .pr(px(2.))
            .flex()
            .flex_col();
        if rows.is_empty() {
            let error = form.and_then(|f| f.error.as_deref());
            list = list.child(
                div()
                    .py(px(8.))
                    .text_size(px(12.))
                    .line_height(px(17.4))
                    .text_color(if error.is_some() {
                        danger.into()
                    } else {
                        muted
                    })
                    .child(
                        error
                            .unwrap_or(if form.is_none() {
                                "正在读取设备电量…"
                            } else {
                                "未检测到带电量设备"
                            })
                            .to_string(),
                    ),
            )
        }
        for (i, r) in rows.iter().enumerate() {
            // panel.js replaces rows on refresh; new fills are painted at the new width immediately.
            let width = 88. * f32::from(r.level.min(100)) / 100.;
            let label = if r.kind == "system" {
                "本机电池"
            } else if r.name.is_empty() {
                "无线设备"
            } else {
                &r.name
            };
            list = list.child(
                div()
                    .w_full()
                    .h(px(30.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .when(i + 1 < rows.len(), |d| d.border_b_1().border_color(line))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(color.opacity(0.9))
                            .child(label.to_string()),
                    )
                    .child(
                        div()
                            .w(px(88.))
                            .h(px(4.))
                            .rounded_full()
                            .overflow_hidden()
                            .flex_shrink_0()
                            .bg(if dark {
                                rgba(0xffffff24)
                            } else {
                                rgba(0x14151824)
                            })
                            .child(div().w(px(width)).h_full().rounded_full().bg(if r.low {
                                danger
                            } else {
                                accent
                            })),
                    )
                    .child(
                        div()
                            .w(px(46.))
                            .flex_shrink_0()
                            .text_right()
                            .text_size(px(11.))
                            .text_color(if r.low {
                                danger.into()
                            } else {
                                color.opacity(0.72)
                            })
                            .when(r.low, |d| d.font_weight(FontWeight::SEMIBOLD))
                            .child(format!(
                                "{}{}%",
                                if r.charging { "⚡ " } else { "" },
                                r.level
                            )),
                    ),
            );
        }
        div()
            .id("powerpulse-body")
            .font_family("Segoe UI")
            .w_full()
            .pt(px(4.))
            .px(px(2.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .w_full()
                    .items_start()
                    .gap(px(12.))
                    .child(
                        div()
                            .mt(px(3.))
                            .min_w_0()
                            .flex_1()
                            .text_size(px(11.))
                            .line_height(px(16.))
                            .text_color(muted)
                            .child(summary),
                    )
                    .child(button),
            )
            .child(list)
            .child(
                div()
                    .text_size(px(10.))
                    .line_height(px(14.5))
                    .text_color(muted)
                    .child(format!("每 {time} 刷新")),
            )
    }
}

#[cfg(feature = "visual-tests")]
#[path = "powerpulse_probe.rs"]
mod probe;
#[cfg(feature = "visual-tests")]
pub use probe::run_probe;
