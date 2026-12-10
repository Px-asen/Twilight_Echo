//! A command contribution is a normal navigable page, not a plugin settings
//! dialog. Only the owner and currently registered page can run its command.
use super::*;
use gpui::{prelude::*, *};
use twilight_core::twilight_plugins::types::{
    TwilightUiContribution as Entry, TwilightUiContributionKind as Kind,
};

pub(super) fn route_key(e: &Entry) -> String {
    format!("plugin-page:{}:{}", e.plugin_id, e.id)
}
pub(super) fn ordinary(e: &Entry) -> bool {
    matches!(e.kind,Kind::SidebarPage|Kind::LocalSidebarItem) && e.experience_id.is_none()
        // This shipped form has a native, credential-safe account flow.
        && !(e.plugin_id=="com.twilightecho.provider.ytmusic" && e.id=="ytmusic-account")
}
#[derive(Debug)]
pub(super) enum Status {
    Idle,
    Running,
    Output(String),
    Failed(String),
}
pub(super) struct Page {
    pub entry: Entry,
    runtime: Arc<TwilightRuntime>,
    pub custom_shell: bool,
    pub motion_ms: u32,
    pub state: Status,
    last_job: Option<Task<()>>,
}
fn command_error(owner: &str, command: &str, error: twilight_core::CoreError) -> String {
    let detail = error.to_string();
    super::plugins_controller::record_command_route_error(owner, command, detail.clone());
    let twilight_core::CoreError::Plugin(twilight_core::twilight_plugins::PluginError::Runtime(js)) =
        error
    else {
        return detail;
    };
    // QuickJS displays the exception's type and stack. Show its message here
    // like the Vue page; keep the full, redacted exception in the plugin console.
    let message = js
        .split_once("\n    at ")
        .map_or(js.as_str(), |(body, _)| body)
        .trim_end();
    let value = message
        .split_once(": ")
        .filter(|(kind, _)| {
            kind.ends_with("Error") && kind.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
        .map_or(message, |(_, rest)| rest);
    if value.is_empty() {
        detail
    } else {
        value.into()
    }
}
impl Page {
    pub fn new(
        entry: Entry,
        runtime: Arc<TwilightRuntime>,
        custom_shell: bool,
        motion_ms: u32,
        cx: &mut Context<Self>,
    ) -> Self {
        let auto = entry.auto_load == Some(true);
        let mut p = Self {
            entry,
            runtime,
            custom_shell,
            motion_ms,
            state: Status::Idle,
            last_job: None,
        };
        if auto {
            p.run(cx)
        }
        p
    }
    fn run(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, Status::Running) {
            return;
        }
        let Some(cmd) = self.entry.command.clone() else {
            return;
        };
        let rt = self.runtime.clone();
        let entry = self.entry.clone();
        self.state = Status::Running;
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            let current = rt
                .list_plugin_ui_contributions()
                .await
                .into_iter()
                .any(|c| {
                    c.plugin_id == entry.plugin_id
                        && c.id == entry.id
                        && c.kind == entry.kind
                        && c.command.as_ref() == Some(&cmd)
                        && ordinary(&c)
                });
            if !current {
                return Err("所选扩展页面已不可用".to_owned());
            }
            let source = match entry.kind {
                Kind::LocalSidebarItem => "localSidebarItem",
                _ => "sidebarPage",
            };
            let result = rt
                .invoke_plugin_command(
                    &entry.plugin_id,
                    &cmd,
                    &[serde_json::json!({"source":source,"pageId":entry.id})],
                )
                .await
                .map_err(|e| command_error(&entry.plugin_id, &cmd, e))?;
            let safe = super::plugins_controller::redact_json_sensitive_values(&result);
            Ok(match safe {
                serde_json::Value::Null => String::new(),
                serde_json::Value::String(s) => s,
                other => serde_json::to_string_pretty(&other).unwrap_or_default(),
            })
        });
        self.last_job = Some(cx.spawn(async move |weak, cx| {
            let value = job.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = weak.update(cx, |page, cx| {
                page.state = match value {
                    Ok(v) if v.is_empty() => Status::Idle,
                    Ok(v) => Status::Output(v),
                    Err(e) => {
                        Status::Failed(twilight_core::twilight_plugins::redact_sensitive_text(&e))
                    }
                };
                cx.notify();
            });
        }));
        cx.notify();
    }
}
impl Render for Page {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = ActiveThemeState::for_window(w, cx).expect("window theme");
        let pal = theme.palette.clone();
        let css = |k: &str, f: Hsla| {
            theme
                .runtime
                .css_variables
                .get(k)
                .and_then(|s| twilight_ui::parse_css_color(s))
                .unwrap_or(f)
        };
        let ink = css("--te-neutral-900", pal.fg);
        let muted = css("--te-neutral-600", pal.fg_muted);
        let dim = css("--te-neutral-500", pal.fg_muted);
        let subtle = css("--te-subtle-bg", pal.subtle_bg);
        let card = pal.card_bg;
        let border = pal.card_border;
        let danger = css(
            "--te-danger-soft-fg",
            if pal.is_dark {
                rgb(0xf9a8c2).into()
            } else {
                rgb(0xb91c1c).into()
            },
        );
        let blue = rgb(0x2563eb);
        let busy = matches!(self.state, Status::Running);
        let e = self.entry.clone();
        let base = pal.font_size_body.as_f32();
        let scale = |n: f32| px(n * base / 14.);
        let b = (w.viewport_size().width.as_f32() * 0.05).clamp(24., 76.);
        let icon = |name: &str, size: Pixels, fg: Hsla| {
            if name != "spinner" {
                return twilight_ui::icons::prime_icon(name, size, fg);
            }
            let ring = gpui::svg()
                .data(include_bytes!("plugin_spinner.svg").as_slice())
                .size(size)
                .text_color(fg);
            if self.motion_ms > 120 {
                ring.with_animation(
                    ("plugin-page-busy-ring", size.as_f32() as usize),
                    gpui::Animation::new(Duration::from_secs(2)).repeat(),
                    |s, p| {
                        s.with_transformation(gpui::Transformation::rotate(gpui::radians(
                            p * std::f32::consts::TAU,
                        )))
                    },
                )
                .into_any_element()
            } else {
                ring.into_any_element()
            }
        };
        let button = |id: &'static str,
                      label: &'static str,
                      symbol: &'static str,
                      plain: bool,
                      loading: bool| {
            div()
                .on_children_prepainted(move |r, _, cx| {
                    twilight_ui::audit::record(id.into(), r, cx)
                })
                .id(id)
                .role(Role::Button)
                .aria_label(label)
                .aria_disabled(loading)
                .h(px(36.))
                .px(px(13.))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(7.))
                .rounded(px(7.))
                .flex_shrink_0()
                .text_size(scale(13.))
                .font_weight(FontWeight::EXTRA_BOLD)
                .text_color(if plain { ink } else { white() })
                .bg(if plain { card } else { blue.into() })
                .when(plain, |d| d.border_1().border_color(border))
                .opacity(if loading { 0.56 } else { 1. })
                .when(!loading, |d| {
                    d.focusable()
                        .tab_stop(true)
                        .cursor_pointer()
                        .hover(|s| s.opacity(0.9))
                        .on_click(cx.listener(|p, _, _, cx| p.run(cx)))
                })
                .when(!symbol.is_empty(), |d| {
                    d.child(icon(symbol, scale(13.), if plain { ink } else { white() }))
                })
                .child(label)
        };
        let heading = div().min_w_0().flex().flex_col().children([
            div()
                .text_size(scale(12.))
                .line_height(scale(19.2))
                .font_weight(FontWeight::EXTRA_BOLD)
                .text_color(dim)
                .child(e.plugin_id.clone()),
            div()
                .my(px(3.))
                .text_size(scale(28.))
                .line_height(scale(32.2))
                .font_weight(FontWeight::BOLD)
                .child(e.title.clone()),
            div()
                .text_size(scale(13.))
                .font_weight(FontWeight::BOLD)
                .text_color(muted)
                .child(
                    e.description
                        .clone()
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| e.plugin_id.clone()),
                ),
        ]);
        let compact = w.viewport_size().width <= px(620.);
        let badge = div()
            .size(px(54.))
            .flex_shrink_0()
            .rounded(px(8.))
            .bg(if pal.is_dark {
                subtle
            } else {
                rgb(0x111827).into()
            })
            .flex()
            .items_center()
            .justify_center()
            .child(twilight_ui::icons::contribution_icon(
                e.icon.as_deref().unwrap_or("pi pi-puzzle-piece"),
                scale(22.),
                white(),
            ));
        let refresh = e.command.as_ref().map(|_| {
            button(
                "plugin-page-refresh",
                if busy { "加载中" } else { "刷新" },
                if busy { "spinner" } else { "refresh" },
                false,
                busy,
            )
        });
        let header = div()
            .self_center()
            .max_w_full()
            .mb(px(20.))
            .flex()
            .flex_shrink_0();
        let header = if compact {
            header
                .flex_col()
                .gap(px(12.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(badge)
                        .child(heading),
                )
                .when_some(refresh, |d, btn| {
                    d.child(div().ml(px(66.)).flex().child(btn))
                })
        } else {
            header
                .items_center()
                .gap(px(16.))
                .child(badge)
                .child(heading)
                .when_some(refresh, |d, btn| d.child(btn))
        };
        let card_body = div()
            .p(px(18.))
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .bg(card);
        let body =
            match &self.state {
                Status::Output(v) => card_body
                    .font_family("Consolas")
                    .text_size(scale(13.))
                    .line_height(scale(20.8))
                    .child(v.clone())
                    .into_any_element(),
                Status::Idle => card_body
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(scale(11.))
                            .font_weight(FontWeight::BLACK)
                            .text_color(dim)
                            .child("受控插件页面"),
                    )
                    .child(
                        div()
                            .text_size(scale(17.))
                            .font_weight(FontWeight::BOLD)
                            .child(e.title),
                    )
                    .child(
                        div()
                            .text_size(scale(13.))
                            .line_height(scale(19.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(muted)
                            .child(e.description.unwrap_or_else(|| {
                                "该页面由插件注册，点击刷新按钮执行命令。".into()
                            })),
                    )
                    .when(e.command.is_some(), |d| {
                        d.child(button("plugin-page-run", "执行", "play", false, false))
                    })
                    .into_any_element(),
                Status::Running | Status::Failed(_) => {
                    let error = matches!(self.state, Status::Failed(_));
                    let message = match &self.state {
                        Status::Failed(s) => s.clone(),
                        _ => "正在加载...".into(),
                    };
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(12.))
                        .py(px(60.))
                        .px(px(20.))
                        .child(icon(
                            if error {
                                "exclamation-triangle"
                            } else {
                                "spinner"
                            },
                            scale(32.),
                            if error { danger } else { dim },
                        ))
                        .child(
                            div()
                                .text_size(scale(14.))
                                .text_color(if error { danger } else { muted })
                                .child(message),
                        )
                        .when(error, |d| {
                            d.child(button("plugin-page-retry", "重试", "", true, false))
                        })
                        .into_any_element()
                }
            };
        div()
            .on_children_prepainted(|b, _, cx| {
                twilight_ui::audit::record("plugin-command-route".into(), b, cx)
            })
            .id("plugin-command-route")
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .px(px(b))
            .pt(px(if self.custom_shell { 78. } else { 24. }))
            .pb(px(120.))
            .bg(subtle)
            .text_color(ink)
            .child(header)
            .child(
                div()
                    .id("plugin-page-body")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .max_w(px(960.))
                    .mx_auto()
                    .overflow_y_scroll()
                    .child(body),
            )
    }
}
