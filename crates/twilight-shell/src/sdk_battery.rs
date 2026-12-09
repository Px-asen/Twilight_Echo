use gpui::{prelude::*, *};
use twilight_ui::ActiveThemeState;

/// The packaged SDK demo has three example values. Each mount is a new widget:
/// changing the host theme keeps a reading, while collapsing/remounting resets it.
#[derive(IntoElement)]
pub struct Battery(&'static str);
impl Battery {
    pub fn inline() -> Self {
        Self("inline")
    }
    pub fn flyout() -> Self {
        Self("flyout")
    }
}

struct DeviceHint(&'static str);
impl Render for DeviceHint {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = ActiveThemeState::for_window(w, cx);
        div()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(4.))
            .bg(p
                .map(|v| v.palette.card_bg)
                .unwrap_or_else(|| rgb(0x1c1d21).into()))
            .text_color(
                p.map(|v| v.palette.fg)
                    .unwrap_or_else(|| rgb(0xf7f7f2).into()),
            )
            .text_size(px(12.))
            .child(self.0)
    }
}
impl RenderOnce for Battery {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let location = self.0;
        let saved = w.use_keyed_state(format!("sdk-battery-reading-{location}"), cx, |_, _| false);
        let changed = *saved.read(cx);
        let theme = ActiveThemeState::for_window(w, cx);
        let color = |k: &str, var: &str, fallback: Hsla| {
            theme
                .and_then(|t| {
                    t.runtime
                        .css_variables
                        .get(var)
                        .and_then(|s| {
                            if s.trim() == "transparent" {
                                Some(transparent_black())
                            } else {
                                twilight_ui::parse_css_color(s)
                            }
                        })
                        .or_else(|| t.tokens.color_opt(k))
                })
                .unwrap_or(fallback)
        };
        let text = color(
            "navigation.text",
            "--te-navigation-text",
            rgb(0xd8dde7).into(),
        );
        let muted = color(
            "navigation.icon",
            "--te-navigation-icon",
            rgb(0x9da8ba).into(),
        );
        let accent = color(
            "navigation.indicator",
            "--te-navigation-indicator",
            rgb(0xed82ab).into(),
        );
        let edge = color(
            "navigation.border",
            "--te-navigation-border",
            rgba(0x9da8ba33).into(),
        );
        let size = theme
            .map(|t| t.palette.font_size_body.as_f32())
            .unwrap_or(14.);
        let stack = theme
            .and_then(|t| {
                t.runtime
                    .css_variables
                    .get("--te-font-sans")
                    .cloned()
                    .or_else(|| t.resolved_font_stack())
            })
            .unwrap_or_else(|| "Segoe UI".into());
        let names = twilight_ui::parse_css_font_stack(&stack);
        let dark = theme.is_some_and(|t| t.palette.is_dark);
        let mut rows = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .pt(px(4.))
            .pb(px(10.));
        for (index, (name, level)) in [
            ("本机电池", 100),
            ("Razer Viper V4 Pro", if changed { 43 } else { 44 }),
            ("BWV4 TKL", 86),
        ]
        .into_iter()
        .enumerate()
        {
            let bar = div()
                .id(SharedString::from(format!(
                    "sdk-battery-{location}-meter-{index}"
                )))
                .role(Role::ProgressIndicator)
                .aria_label(name)
                .aria_value(format!("{level}%"))
                .w(px(34.))
                .h(px(4.))
                .rounded(px(4.))
                .overflow_hidden()
                .bg(edge)
                .child(
                    div()
                        .w(px(34. * (level as f32) / 100.))
                        .h_full()
                        .bg(accent)
                        .rounded(px(4.)),
                );
            rows = rows.child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(size * 0.857))
                    .line_height(px(size * 0.857 * 1.25))
                    .child(
                        div()
                            .id(SharedString::from(format!(
                                "sdk-battery-{location}-name-{index}"
                            )))
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .tooltip(move |_, cx| cx.new(|_| DeviceHint(name)).into())
                            .child(name),
                    )
                    .child(bar)
                    .child(
                        div()
                            .flex_shrink_0()
                            .w(px(34.))
                            .text_right()
                            .child(format!("{level}%")),
                    ),
            );
        }
        let audit = format!("sdk-battery-{location}-refresh");
        let refresh = div()
            .on_children_prepainted({
                let a = audit.clone();
                move |b, _, cx| twilight_ui::audit::record(a.clone(), b, cx)
            })
            .id(SharedString::from(audit))
            .role(Role::Button)
            .aria_label("刷新示例")
            .focusable()
            .tab_stop(true)
            .flex()
            .items_center()
            .justify_center()
            .min_h(px(28.))
            .px(px(5.))
            .py(px(2.))
            .rounded(px(5.))
            .cursor_pointer()
            .hover(move |s| s.bg(edge).text_color(text))
            .focus_visible(move |s| s.border_2().border_color(accent))
            .on_click(move |_, w, cx| {
                saved.update(cx, |v, _| *v = !*v);
                w.refresh();
                cx.stop_propagation();
            })
            .child("刷新示例");
        if cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
        {
            cx.update_global::<twilight_ui::audit::NativeUiAudit,_>(|a,_|{a.values.insert(format!("sdk-battery-{location}"),serde_json::json!({"levels":[100,if changed{43}else{44},86],"bodySize":size,"tone":if dark{"dark"}else{"light"}}).to_string());});
        }
        div()
            .id(SharedString::from(format!("sdk-battery-{location}")))
            .w_full()
            .px(px(10.))
            .pb(px(8.))
            .text_color(text)
            .font(gpui::Font {
                family: names.first().cloned().unwrap_or_else(|| "Segoe UI".into()),
                fallbacks: Some(FontFallbacks::from_fonts(
                    names.iter().skip(1).map(ToString::to_string).collect(),
                )),
                ..Default::default()
            })
            .child(rows)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .text_size(px(size * 0.786))
                    .line_height(px(size * 0.786 * 1.25))
                    .text_color(muted)
                    .child("演示数据")
                    .child(refresh),
            )
    }
}
