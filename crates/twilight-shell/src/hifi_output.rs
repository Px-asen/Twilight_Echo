//! Editable output intent lives separately from observed signal-path telemetry.
use crate::view_model::{HifiPanelState, ShellAction, ShellActions};
use gpui::{App, Div, FontWeight, Hsla, Window, div, prelude::*, px, rgb};
use serde::{Deserialize, Serialize};
use twilight_core::tae::types::{
    AudioDeviceOption, DitherMode, OutputBackend, OutputStageConfig, ResamplerQuality,
    TargetSampleRate, TargetSampleRateMode,
};
use twilight_ui::{BohrSelect, BohrSlider, SelectOption, icons::prime_icon};
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Deck {
    pub read_revision: u64,
    pub loaded: bool,
    pub busy: bool,
    pub error: String,
    pub backend: String,
    pub device: String,
    pub devices: Vec<AudioDeviceOption>,
    pub buffer: String,
    pub routing: String,
    pub pcm_to_dsd: String,
    pub dsd: String,
    pub policy: String,
    pub crossfade: f64,
    pub target: String,
    pub quality: String,
    pub dither: String,
    pub stage_active: bool,
    pub stage_hint: String,
}
pub fn wire<T: Serialize>(v: T) -> String {
    match serde_json::to_value(v) {
        Ok(serde_json::Value::String(s)) => s,
        Ok(serde_json::Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}
impl Deck {
    pub(super) fn observe(
        &mut self,
        locale: twilight_core::AppLocale,
        actual: u32,
        status: Option<&twilight_core::tae::types::OutputStageStatus>,
    ) {
        if !self.loaded {
            return;
        }
        let is_en = locale == twilight_core::AppLocale::EnUs;
        let target = self
            .target
            .parse::<u32>()
            .map(|n| format!("{} kHz", n as f64 / 1000.))
            .unwrap_or_else(|_| "Device".into());
        let rate = if actual == 0 {
            "—".to_owned()
        } else {
            format!("{} kHz", (actual as f64 / 100.).round() / 10.)
        };
        self.stage_hint = if is_en {
            format!(
                "Target {target} · Actual {rate} · {}",
                crate::hifi_signal::resampler_for(locale, &self.quality, status)
            )
        } else {
            format!(
                "目标 {target} · 实际 {rate} · {}",
                crate::hifi_signal::resampler_for(locale, &self.quality, status)
            )
        };
        if self.stage_active {
            self.stage_hint.push_str(&if is_en {
                format!(
                    " · dither {} (sample rate lock disables bit-perfect)",
                    self.dither
                )
            } else {
                format!(
                    " · dither {}（采样率锁会关闭 bit-perfect）",
                    self.dither
                )
            });
        }
    }
    pub fn project(
        s: &twilight_core::settings::AppSettings,
        stage: &OutputStageConfig,
        mut devices: Vec<AudioDeviceOption>,
    ) -> Self {
        // Electron includes the OS default even if the provider lists only concrete endpoints.
        if !devices
            .iter()
            .any(|d| twilight_core::tae::router::is_default_device_alias(&d.id))
        {
            devices.insert(
                0,
                AudioDeviceOption {
                    id: "auto".into(),
                    label: "系统默认".into(),
                    ..Default::default()
                },
            );
        }
        let backend = match &s.audio_output {
            OutputBackend::WasapiShared | OutputBackend::WasapiExclusive => "wasapi",
            v => v.as_str(),
        };
        let device = if twilight_core::tae::router::is_default_device_alias(&s.audio_device) {
            devices
                .iter()
                .find(|d| twilight_core::tae::router::is_default_device_alias(&d.id))
                .map_or("auto", |d| d.id.as_str())
        } else {
            &s.audio_device
        };
        let c = &s.audio_output_config;
        let p = &s.audio_processing;
        Self {
            loaded: true,
            backend: backend.into(),
            device: device.into(),
            devices,
            buffer: c.preferred_buffer_size.to_string(),
            routing: wire(c.routing_mode),
            pcm_to_dsd: wire(c.pcm_to_dsd_mode),
            dsd: wire(p.dsd_output_mode),
            policy: p.dsd_rate_policy.clone(),
            crossfade: p.crossfade_seconds,
            target: wire(&stage.target_sample_rate),
            quality: wire(stage.resampler_quality),
            dither: wire(stage.dither),
            stage_active: stage.headroom_enabled && stage.headroom_gain_db.abs() > 1e-6
                || stage.target_sample_rate_mode != TargetSampleRateMode::Device
                || stage.target_sample_rate != TargetSampleRate::Device
                || stage.resampler_quality != ResamplerQuality::Native
                || stage.dither != DitherMode::Off,
            ..Default::default()
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Backend,
    Device,
    Buffer,
    Routing,
    PcmToDsd,
    Dsd,
    Policy,
    Target,
    Quality,
    Dither,
    Crossfade,
}
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Refresh,
    Set(Field, String),
}
pub(crate) fn spec(locale: twilight_core::AppLocale, d: &AudioDeviceOption) -> String {
    let mut s = Vec::new();
    if !d.backend.is_empty() {
        s.push(d.backend.to_uppercase())
    }
    let rates = d.sample_rates.iter().copied().filter(|v| *v > 0);
    if let (Some(lo), Some(hi)) = (rates.clone().min(), rates.max()) {
        s.push(format!(
            "{}-{} kHz",
            (lo as f64 / 100.).round() / 10.,
            (hi as f64 / 100.).round() / 10.
        ))
    }
    let bits = d.bit_depths.iter().copied().filter(|v| *v > 0);
    if let (Some(lo), Some(hi)) = (bits.clone().min(), bits.max()) {
        s.push(format!("{lo}-{hi} bit"))
    }
    if d.channel_count > 0 {
        s.push(format!("{} ch", d.channel_count))
    }
    if s.is_empty() {
        match locale {
            twilight_core::AppLocale::EnUs => "System default path",
            twilight_core::AppLocale::ZhCn => "系统默认路径",
        }
        .into()
    } else {
        s.join(" · ")
    }
}
pub(crate) fn device_name(locale: twilight_core::AppLocale, d: &AudioDeviceOption) -> &str {
    if locale == twilight_core::AppLocale::EnUs && d.id == "auto" && d.label == "系统默认" {
        return "System Default";
    }
    [&d.label, &d.name, &d.last_known_label, &d.id]
        .into_iter()
        .find(|s| !s.is_empty())
        .map_or("", |s| s.as_str())
}
#[derive(IntoElement)]
pub(crate) struct Panel {
    pub locale: twilight_core::AppLocale,
    pub extra:Option<gpui::AnyView>,
    pub h: HifiPanelState,
    pub actions: ShellActions,
    pub dark: bool,
    pub ink: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub border: Hsla,
}
fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
fn row() -> Div {
    div().flex().items_center().min_w_0()
}
fn txt(t: impl Into<String>, sz: f32, c: Hsla) -> Div {
    div()
        .text_size(px(sz))
        .line_height(px(sz * 1.42))
        .text_color(c)
        .child(t.into())
}
fn mon(t: impl Into<String>, sz: f32, c: Hsla) -> Div {
    txt(t, sz, c)
        .font_family("Twilight Deck Mono")
        .font_weight(FontWeight::SEMIBOLD)
}
impl Panel {
    fn card(&self, n: &str, name: &str, hint: gpui::AnyElement) -> Div {
        col()
            .flex_shrink_0()
            .gap(px(10.))
            .p(px(13.))
            .rounded(px(16.))
            .border_1()
            .border_color(self.border)
            .bg(if self.dark {
                Hsla::white().opacity(0.05)
            } else {
                Hsla::white().opacity(0.82)
            })
            .child(
                row()
                    .justify_between()
                    .child(
                        row().gap(px(8.)).child(mon(n, 9.5, self.accent)).child(
                            crate::hifi_tools::tracked(name, 1.9)
                                .text_color(self.ink)
                                .font_family("Twilight Deck Mono")
                                .text_size(px(11.))
                                .line_height(px(16.))
                                .font_weight(FontWeight::SEMIBOLD),
                        ),
                    )
                    .child(hint),
            )
    }
    fn well(&self) -> Hsla {
        if self.dark {
            Hsla::white().opacity(0.04)
        } else {
            rgb(0x0f172a).opacity(0.035).into()
        }
    }
    fn press(
        &self,
        id: String,
        content: Div,
        action: ShellAction,
        enabled: bool,
    ) -> gpui::AnyElement {
        let a = self.actions.clone();
        let key = id.clone();
        content
            .on_children_prepainted(move |r, _, cx| twilight_ui::audit::record(key.clone(), r, cx))
            .id(gpui::SharedString::from(id))
            .role(gpui::Role::Button)
            .focusable()
            .tab_stop(enabled)
            .when(enabled, |v| {
                v.cursor_pointer()
                    .hover(|s| s.opacity(0.8))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        a.dispatch(&action)
                    })
            })
            .when(!enabled, |v| v.opacity(0.6))
            .into_any_element()
    }
    fn select(
        &self,
        id: &'static str,
        name: &str,
        field: Field,
        v: &str,
        opts: &[(&str, &str)],
        w: &mut Window,
        cx: &mut App,
    ) -> Div {
        let slot = w.use_keyed_state("hifi-output-menu", cx, |_, _| None::<&'static str>);
        let open = *slot.read(cx) == Some(id);
        let a = self.actions.clone();
        let (toggle, close) = (slot.clone(), slot.clone());
        let input = BohrSelect::new(
            id,
            v.to_owned(),
            opts.iter()
                .map(|(k, t)| SelectOption::new((*k).to_owned(), (*t).to_owned()))
                .collect(),
        )
        .disabled(!self.h.output.loaded || self.h.output.busy)
        .open(open)
        .on_toggle(move |b, w, cx| {
            toggle.update(cx, |s, _| *s = b.then_some(id));
            w.refresh();
        })
        .on_menu_outside(move |_, w, cx| {
            close.update(cx, |s, _| *s = None);
            w.refresh();
        })
        .on_select(move |s, w, cx| {
            slot.update(cx, |p, _| *p = None);
            w.refresh();
            a.dispatch(&ShellAction::HifiOutput(Action::Set(field, s.to_string())));
        })
        .w_full();
        col()
            .flex_1()
            .gap(px(4.))
            .child(txt(name, 10., self.muted))
            .child(
                div()
                    .on_children_prepainted(move |r, _, cx| {
                        twilight_ui::audit::record(id.into(), r, cx)
                    })
                    .child(input),
            )
    }
}
impl RenderOnce for Panel {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = self.locale;
        let is_en = locale == twilight_core::AppLocale::EnUs;
        let h = &self.h;
        let d = &h.output;
        let enabled = d.loaded && !d.busy && h.tools_enabled;
        let hint = |s: &str| txt(s, 10.5, self.muted).into_any_element();
        let mut picks = row().gap(px(3.)).p(px(3.)).rounded(px(12.)).bg(self.well());
        for (key, name) in [
            ("wasapi", if is_en { "System Audio" } else { "系统音频输出" }),
            ("asio", if is_en { "Pro ASIO" } else { "专业声卡输出" }),
        ] {
            let on = d.backend == key;
            picks = picks.child(
                self.press(
                    format!("output-backend-{key}"),
                    row()
                        .flex_1()
                        .justify_center()
                        .rounded(px(8.))
                        .py(px(6.))
                        .bg(if on {
                            self.accent.opacity(0.18)
                        } else {
                            Hsla::transparent_black()
                        })
                        .child(txt(name, 11., if on { self.accent } else { self.muted })),
                    ShellAction::HifiOutput(Action::Set(Field::Backend, key.into())),
                    enabled,
                ),
            )
        }
        let backend = self
            .card("01", "BACKEND", hint(if is_en { "Output Backend" } else { "输出后端" }))
            .child(picks);
        let rf = self.press(
            "output-refresh".into(),
            row()
                .gap(px(4.))
                .child(prime_icon("refresh", px(12.), self.accent))
                .child(txt(if is_en { "Refresh" } else { "刷新" }, 11., self.accent)),
            ShellAction::HifiOutput(Action::Refresh),
            !d.busy,
        );
        let mut devices = self.card("02", "DEVICES", rf);
        for (i, item) in d.devices.iter().enumerate() {
            let on = item.id == d.device;
            let box_ = row()
                .gap(px(8.))
                .px(px(10.))
                .py(px(8.))
                .rounded(px(11.))
                .border_1()
                .border_color(if on {
                    self.accent.opacity(0.4)
                } else {
                    self.border
                })
                .bg(if on {
                    self.accent.opacity(0.09)
                } else {
                    self.well()
                })
                .child(prime_icon(
                    if item.backend == "asio" {
                        "sliders-h"
                    } else {
                        "volume-up"
                    },
                    px(16.),
                    if on { self.accent } else { self.muted },
                ))
                .child(
                    col()
                        .flex_1()
                        .child(
                            txt(device_name(locale, item), 12., self.ink).font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(txt(spec(locale, item), 10., self.muted)),
                )
                .when(on, |b| b.child(txt(if is_en { "Active" } else { "当前" }, 10., self.accent)));
            devices = devices.child(self.press(
                format!("output-device-{i}"),
                box_,
                ShellAction::HifiOutput(Action::Set(Field::Device, item.id.clone())),
                enabled,
            ));
        }
        if let Some(dev) = d
            .devices
            .iter()
            .find(|v| v.id == d.device)
            .or(d.devices.first())
        {
            devices = devices.child(txt(
                if is_en {
                    format!("Active Device · {}", device_name(locale, dev))
                } else {
                    format!("当前设备 · {}", device_name(locale, dev))
                },
                11.,
                self.muted,
            ))
        } else if !d.loaded && d.error.is_empty() {
            devices = devices.child(hint(if is_en {
                "Reading audio devices…"
            } else {
                "正在读取音频设备…"
            }))
        }
        if !d.error.is_empty() {
            devices = devices.child(txt(&d.error, 11., rgb(0xd58c35).into()))
        }
        let mut toggles = row().gap(px(6.));
        for (name, id, on, available, sw) in [
            (
                "Exclusive",
                "output-exclusive",
                h.signal.exclusive,
                h.signal.exclusive_available,
                crate::hifi_signal::Switch::Exclusive,
            ),
            (
                "Gapless",
                "output-gapless",
                h.signal.gapless,
                true,
                crate::hifi_signal::Switch::Gapless,
            ),
        ] {
            let c = if on { self.accent } else { self.muted };
            toggles = toggles.child(
                self.press(
                    id.into(),
                    row()
                        .flex_1()
                        .h(px(34.))
                        .gap(px(7.))
                        .px(px(9.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(if on {
                            self.accent.opacity(0.4)
                        } else {
                            self.border
                        })
                        .bg(if on {
                            self.accent.opacity(0.1)
                        } else {
                            self.well()
                        })
                        .child(div().size(px(5.)).rounded_full().bg(c))
                        .child(txt(name, 11.5, self.ink).flex_1())
                        .child(mon(if on { "ON" } else { "OFF" }, 9., c)),
                    ShellAction::SignalSwitch(sw, !on),
                    enabled && available && !h.signal.pending,
                ),
            );
        }
        let a = self.actions.clone();
        let drag = w.use_keyed_state("output-crossfade-drag", cx, |_, _| None::<f64>);
        let val = drag.read(cx).unwrap_or(d.crossfade);
        let slider = BohrSlider::new("output-crossfade", val, 0., 12.)
            .step(0.5)
            .disabled(!enabled)
            .colors(self.accent, self.border, self.ink)
            .on_change(move |v, end, w, cx| {
                drag.update(cx, |p, _| *p = if end { None } else { Some(v) });
                w.refresh();
                if end {
                    a.dispatch(&ShellAction::HifiOutput(Action::Set(
                        Field::Crossfade,
                        v.to_string(),
                    )))
                }
            });
        let p = self
            .card(
                "03",
                "ENGINE PARAMS",
                hint(if is_en {
                    "Buffer / Routing / Crossfade"
                } else {
                    "缓冲 / 路由 / 交叉淡入"
                }),
            )
            .child(toggles)
            .child(
                col()
                    .gap(px(5.))
                    .child(
                        row()
                            .justify_between()
                            .child(txt("Crossfade", 11., self.muted))
                            .child(mon(format!("{val:.1} s"), 11., self.ink)),
                    )
                    .child(
                        div()
                            .on_children_prepainted(|r, _, cx| {
                                twilight_ui::audit::record("output-crossfade-track".into(), r, cx)
                            })
                            .child(slider),
                    ),
            )
            .child(
                row()
                    .gap(px(8.))
                    .child(self.select(
                        "output-buffer",
                        "Buffer",
                        Field::Buffer,
                        &d.buffer,
                        &[
                            ("0", "Auto"),
                            ("64", "64"),
                            ("128", "128"),
                            ("256", "256"),
                            ("512", "512"),
                            ("1024", "1024"),
                            ("2048", "2048"),
                            ("4096", "4096"),
                            ("8192", "8192"),
                            ("16384", "16384"),
                            ("32768", "32768"),
                        ],
                        w,
                        cx,
                    ))
                    .child(self.select(
                        "output-routing",
                        "Routing",
                        Field::Routing,
                        &d.routing,
                        &[
                            ("auto", "Auto"),
                            ("stereo", "Stereo"),
                            ("stereo-to-5.1", "2.0 → 5.1"),
                            ("stereo-to-7.1", "2.0 → 7.1"),
                            ("mono-to-stereo", "Mono → Stereo"),
                            ("mono-to-multichannel", "Mono → Multi"),
                        ],
                        w,
                        cx,
                    )),
            )
            .child(self.select(
                "output-pcm-dsd",
                "PCM → DSD",
                Field::PcmToDsd,
                &d.pcm_to_dsd,
                &[
                    ("off", if is_en { "Off" } else { "关闭" }),
                    ("dsd64", "DSD64"),
                    ("dsd128", "DSD128"),
                    ("dsd256", "DSD256"),
                ],
                w,
                cx,
            ))
            .child(self.select(
                "output-dsd",
                "DSD Mode",
                Field::Dsd,
                &d.dsd,
                &[
                    ("auto", "Auto"),
                    ("pcm", "PCM"),
                    ("dop", "DoP"),
                    ("native", "Native"),
                ],
                w,
                cx,
            ))
            .child(self.select(
                "output-dsd-policy",
                "DSD Rate Policy",
                Field::Policy,
                &d.policy,
                &[
                    ("pcm-fallback", "PCM fallback"),
                    ("exact", "Exact rate"),
                    ("downrate", "DSD downrate"),
                ],
                w,
                cx,
            ));
        let stage=self.card("04","OUTPUT STAGE",hint(if is_en {"Sample Rate Lock · SRC · Dither"} else {"采样率锁 · SRC · dither"})).when(!d.stage_hint.is_empty(),|c|c.child(txt(&d.stage_hint,10.5,self.muted).font_family("Twilight Deck Mono").line_height(px(16.3)).px(px(10.)).py(px(8.)).rounded(px(10.)).bg(self.well()).border_1().border_color(self.border))).child(row().gap(px(8.)).child(self.select("output-target","Target Rate",Field::Target,&d.target,&[("device","Device"),("44100","44.1 kHz"),("48000","48 kHz"),("88200","88.2 kHz"),("96000","96 kHz"),("176400","176.4 kHz"),("192000","192 kHz")],w,cx)).child(self.select("output-quality","Resampler",Field::Quality,&d.quality,&[("native","Native"),("high","High"),("ultra","Ultra"),("soxrHq",if is_en {"SoX HQ (Runtime Verified)"} else {"SoX HQ（需运行时验证）"}),("soxrVhq",if is_en {"SoX VHQ (Runtime Verified)"} else {"SoX VHQ（需运行时验证）"})],w,cx))).child(self.select("output-dither","Dither",Field::Dither,&d.dither,&[("off","Off"),("tpdf","TPDF"),("highpassTpdf","High-pass TPDF"),("noiseShaped","Noise-shaped")],w,cx)).when(d.stage_active,|s|s.child(txt(if is_en {"When sample rate lock / SRC / dither is enabled, outputPerfect=false (graph.outputStage, not OutputConfig)."} else {"采样率锁 / SRC / dither 启用时 outputPerfect=false（graph.outputStage，非 OutputConfig）。"},11.,rgb(0xd58c35).into())));
        col()
            .gap(px(10.))
            .children(self.extra)
            .child(backend)
            .child(devices)
            .child(p)
            .child(stage)
    }
}
