//! PlaybackSettingsSection's device list. Driver advertisements do not describe active playback.
use super::{
    SettingsPageView, WorkspacePalette, helpers::SectionColors,
    types::PlaybackSettingsCommand as Command,
};
use crate::icons::prime_icon;
use gpui::{
    AppContext, Context, FontWeight, Hsla, Render, SharedString, Window, div, prelude::*, px, rgb,
    rgba,
};
use serde_json::Value;

struct DeviceHint(SharedString);
impl Render for DeviceHint {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = super::workspace_palette(cx);
        div()
            .max_w(px(300.))
            .bg(pal.card_bg)
            .text_color(pal.fg)
            .border_1()
            .border_color(pal.card_border)
            .rounded(px(6.))
            .px(px(8.))
            .py(px(5.))
            .text_size(px(12.))
            .child(self.0.clone())
    }
}
fn spec(d: &Value, fallback: &str, locale: crate::UiLocale) -> String {
    let mut parts = Vec::new();
    let backend = d["backend"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback);
    if !backend.is_empty() {
        parts.push(backend.to_owned());
    }
    if let Some(n) = d["channelCount"].as_u64().filter(|n| *n > 0) {
        parts.push(format!("{n}ch"));
    }
    let max = |k: &str| d[k].as_array()?.iter().filter_map(Value::as_u64).max();
    if let Some(n) = max("sampleRates").filter(|n| *n > 0) {
        parts.push(format!("{}kHz", ((n as f64) / 100.).round() / 10.));
    }
    if let Some(n) = max("bitDepths") {
        parts.push(format!("{n}bit"));
    }
    if !parts.is_empty() {
        parts.join(" · ")
    } else if d["id"] == "auto" {
        crate::l(locale, "跟随系统默认输出", "Follow system default output").into()
    } else if d["isDefault"] == true {
        crate::l(locale, "系统默认设备", "System default device").into()
    } else {
        crate::l(locale, "原生输出设备", "Native output device").into()
    }
}
fn device_icon(text: &str) -> &'static str {
    let text = text.to_lowercase();
    if [
        "speaker",
        "soundbar",
        "monitor",
        "音响",
        "音箱",
        "扬声器",
        "喇叭",
    ]
    .iter()
    .any(|s| text.contains(s))
    {
        "volume-up"
    } else if ["usb", "dac", "asio", "hifi", "exclusive"]
        .iter()
        .any(|s| text.contains(s))
    {
        "microchip"
    } else {
        "headphones"
    }
}
fn chip(
    d: &Value,
    key: &str,
    title: &'static str,
    dark: bool,
    pal: &WorkspacePalette,
    locale: crate::UiLocale,
) -> Option<gpui::Stateful<gpui::Div>> {
    let state = d[key].as_str().unwrap_or("unknown");
    let (label, ink, bg, line): (&str, Hsla, Hsla, Hsla) = match (state, dark) {
        ("unsupported", _) => return None,
        ("verified", true) => (
            crate::l(locale, "已验证", "Verified"),
            rgb(0x86efac).into(),
            rgba(0x14532d57).into(),
            rgba(0x22c55e42).into(),
        ),
        ("verified", false) => (
            crate::l(locale, "已验证", "Verified"),
            rgb(0x15803d).into(),
            rgb(0xf0fdf4).into(),
            rgb(0xbbf7d0).into(),
        ),
        ("runtime-probed", true) => (
            crate::l(locale, "运行时探测", "Runtime probed"),
            pal.primary.blend(Hsla::white().opacity(0.48)),
            pal.primary.opacity(0.16),
            pal.primary.opacity(0.28),
        ),
        ("runtime-probed", false) => (
            crate::l(locale, "运行时探测", "Runtime probed"),
            rgb(0x1d4ed8).into(),
            rgb(0xeff6ff).into(),
            rgb(0xbfdbfe).into(),
        ),
        (_, true) => (
            crate::l(locale, "未知", "Unknown"),
            rgba(0xcbd5e1c7).into(),
            rgba(0x0f172ad1).into(),
            rgba(0x94a3b829).into(),
        ),
        (_, false) => (
            crate::l(locale, "未知", "Unknown"),
            rgb(0x6b7280).into(),
            rgb(0xf9fafb).into(),
            rgb(0xe5e7eb).into(),
        ),
    };
    let reason = d["capabilityReason"].as_str().unwrap_or("").trim();
    let hint: SharedString = if reason.is_empty() {
        title.into()
    } else {
        format!("{title}: {reason}").into()
    };
    Some(
        div()
            .id(SharedString::from(format!(
                "settings-device-chip-{}-{key}",
                d["id"].as_str().unwrap_or("")
            )))
            .border_1()
            .rounded(px(6.))
            .px(px(7.))
            .py(px(4.))
            .bg(bg)
            .border_color(line)
            .text_color(ink)
            .text_size(px(10.))
            .line_height(px(12.))
            .font_weight(FontWeight(650.))
            .tooltip(move |_, cx| cx.new(|_| DeviceHint(hint.clone())).into())
            .child(format!("{title} {label}")),
    )
}
impl SettingsPageView {
    pub(super) fn output_device_panel(
        &self,
        sc: &SectionColors,
        pal: &WorkspacePalette,
        width: f32,
        locale: crate::UiLocale,
    ) -> gpui::Div {
        let m = &self.model.playback;
        let open = m.devices_open;
        let act = self.actions.on_playback.clone();
        let refresh = self.actions.on_playback.clone();
        let toggle = div()
            .on_children_prepainted(|bounds, _, cx| {
                crate::audit::record("settings-output-devices".into(), bounds, cx)
            })
            .id("settings-output-devices")
            .role(gpui::Role::CheckBox)
            .focusable()
            .tab_stop(true)
            .aria_label(if open {
                crate::l(locale, "收起设备列表", "Collapse device list")
            } else {
                crate::l(locale, "展开设备列表", "Expand device list")
            })
            .aria_expanded(open)
            .aria_toggled(open.into())
            .border_1()
            .border_color(Hsla::transparent_black())
            .rounded(px(9.))
            .h(px(34.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .cursor_pointer()
            .focus_visible(|s| s.border_color(pal.primary))
            .on_click(move |_, w, cx| {
                if let Some(cb) = &act {
                    cb(Command::Devices(!open), w, cx)
                }
            })
            .child(
                div()
                    .border_1()
                    .border_color(if open { pal.primary } else { pal.fg_muted })
                    .rounded(px(3.))
                    .size(px(14.))
                    .when(open, |e| {
                        e.bg(pal.primary)
                            .child(prime_icon("check", px(12.), Hsla::white()))
                    }),
            )
            .child(if open {
                crate::l(locale, "收起设备列表", "Collapse device list")
            } else {
                crate::l(locale, "展开设备列表", "Expand device list")
            });
        let title = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .text_size(px(10.))
                    .line_height(px(16.))
                    .font_weight(FontWeight(650.))
                    .text_color(pal.primary)
                    .child("AUDIO OUTPUT"),
            )
            .child(
                div()
                    .text_size(px(15.))
                    .line_height(px(24.))
                    .font_weight(FontWeight(650.))
                    .child(crate::l(locale, "设备能力与链路", "Device Capabilities & Path")),
            );
        let mut panel = div()
            .mt(px(16.))
            .mb(px(32.))
            .rounded(px(16.))
            .border_1()
            .border_color(pal.card_border)
            .bg(pal.card_bg)
            .child(
                div()
                    .px(px(20.))
                    .py(px(18.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(title)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.fg_muted)
                            .child(toggle)
                            .child(
                                div()
                                    .id("settings-output-devices-refresh")
                                    .role(gpui::Role::Button)
                                    .aria_label(crate::l(locale, "刷新设备列表", "Refresh device list"))
                                    .size(px(32.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .when(!m.pending, |e| {
                                        e.focusable().tab_stop(true).cursor_pointer().on_click(
                                            move |_, w, cx| {
                                                if let Some(cb) = &refresh {
                                                    cb(Command::Refresh, w, cx)
                                                }
                                            },
                                        )
                                    })
                                    .child(prime_icon("refresh", px(14.), pal.fg)),
                            ),
                    ),
            );
        if !open {
            return panel.child(self.disclosure("audio-output-device-panel",None));
        }
        let page_width = if width <= 900. {
            width - 42.
        } else {
            (width - 74.).min(1120.) - 224.
        };
        let columns = if width <= 760. {
            1
        } else {
            (((page_width - 50. - 32. - 42. + 12.) / 232.).floor() as u16)
                .max(1)
                .min(m.devices.len().max(1) as u16)
        };
        let mut grid = div()
            .w_full()
            .grid()
            .grid_cols(columns)
            .gap(px(12.))
            .px(px(20.))
            .pb(px(20.));
        for d in &m.devices {
            let id = d["id"].as_str().unwrap_or("").to_owned();
            let label = d["label"]
                .as_str()
                .filter(|v| !v.is_empty())
                .or_else(|| d["name"].as_str().filter(|v| !v.is_empty()))
                .unwrap_or(&id)
                .to_owned();
            let active = id == m.device;
            let callback = self.actions.on_playback.clone();
            let icon = device_icon(&format!(
                "{} {} {}",
                id,
                label,
                d["backend"].as_str().unwrap_or_default()
            ));
            let row = div()
                .flex()
                .gap(px(10.))
                .child(
                    div()
                        .size(px(34.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(sc.dark, |e| {
                            e.rounded(px(10.))
                                .border_1()
                                .border_color(rgba(0xffffff14))
                                .bg(rgb(0x07080a))
                        })
                        .child(prime_icon(icon, px(24.), pal.primary)),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(7.))
                        .child(
                            div()
                                .flex()
                                .gap(px(7.))
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .text_ellipsis()
                                        .text_size(px(13.))
                                        .line_height(px(17.55))
                                        .font_weight(FontWeight(650.))
                                        .child(label.clone()),
                                )
                                .when(active, |e| {
                                    e.child(
                                        div()
                                            .rounded_full()
                                            .bg(if sc.dark {
                                                Hsla::from(rgb(0x07080a))
                                            } else {
                                                pal.primary_soft
                                            })
                                            .when(sc.dark, |e| {
                                                e.border_1().border_color(pal.primary.opacity(0.32))
                                            })
                                            .text_color(if sc.dark {
                                                pal.primary.blend(Hsla::white().opacity(0.48))
                                            } else {
                                                pal.primary
                                            })
                                            .px(px(7.))
                                            .py(px(3.))
                                            .text_size(px(10.))
                                            .line_height(px(12.))
                                            .child(crate::l(locale, "当前", "Active")),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .text_ellipsis()
                                .text_size(px(11.))
                                .line_height(px(14.85))
                                .text_color(pal.fg_muted)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(spec(d, &m.backend, locale)),
                        ),
                );
            let marks = format!("settings-device-{id}");
            let audit = marks.clone();
            let tags = div()
                .mt(px(13.))
                .flex()
                .flex_wrap()
                .gap(px(5.))
                .children(chip(d, "dopSupportState", "DoP", sc.dark, pal, locale))
                .children(chip(d, "nativeDsdSupportState", "Native DSD", sc.dark, pal, locale));
            grid = grid.child(
                div()
                    .on_children_prepainted(move |bounds, _, cx| {
                        crate::audit::record(audit.clone(), bounds, cx)
                    })
                    .id(SharedString::from(marks))
                    .role(gpui::Role::Button)
                    .aria_label(label)
                    .min_w_0()
                    .min_h(px(136.))
                    .p(px(16.))
                    .rounded(px(14.))
                    .border_1()
                    .border_color(if active {
                        pal.primary.opacity(0.5)
                    } else {
                        pal.card_border
                    })
                    .bg(if active && sc.dark {
                        pal.card_bg.blend(pal.primary.opacity(0.10))
                    } else {
                        pal.card_bg
                    })
                    .text_color(sc.ink)
                    .when(!m.pending, |e| {
                        e.focusable()
                            .tab_stop(true)
                            .cursor_pointer()
                            .hover(|s| s.border_color(pal.primary))
                            .on_click(move |_, w, cx| {
                                if let Some(cb) = &callback {
                                    cb(Command::Select("device".into(), id.clone()), w, cx)
                                }
                            })
                    })
                    .child(row)
                    .child(tags),
            );
        }
        panel=panel.child(self.present("audio-output-device-panel",div().child(grid).child(div().mt(px(8.)).text_size(px(12.)).line_height(px(18.)).text_color(sc.muted).child(crate::l(locale, "列表为设备能力声明；是否 Native DSD / DoP 以播放时 HiFi 状态为准（筛选≠当前输出模式）。", "Listed values reflect reported device capabilities; actual Native DSD / DoP status follows the live HiFi indicator during playback.")))));
        panel
    }
}
