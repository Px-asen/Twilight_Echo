//! Equalizer spectrum projection and frame-based attack/release, matching useEqSpectrum.
use super::*;
use gpui::{prelude::*, *};
use std::time::Instant;

fn bounded(value: f32, lo: f32, hi: f32) -> f32 {
    value.clamp(lo, hi)
}

/// Native samples are linear-frequency bins; the graph uses 20 Hz–20 kHz log spacing.
fn project(db: &[f64], rate: f64, count: usize) -> Vec<f32> {
    if db.len() < 2 || rate <= 0. {
        return Vec::new();
    }
    let input: Vec<_> = db
        .iter()
        .map(|v| ((*v + 90.) / 100.).clamp(0., 1.) as f32)
        .collect();
    let nyquist = rate * 0.5;
    let max_frequency = 20000_f64.min(nyquist * 0.98);
    let lo = input.iter().copied().fold(1., f32::min);
    let hi = input.iter().copied().fold(0., f32::max);
    let frequency = |i: f64| 20. * 1000_f64.powf(i / (count - 1) as f64);
    let mut raw = vec![0.; count];
    for (i, value) in raw.iter_mut().enumerate() {
        let hz = frequency(i as f64);
        let position =
            (hz / nyquist * (input.len() - 1) as f64).clamp(0., (input.len() - 1) as f64);
        let left = position.floor() as usize;
        let right = (left + 1).min(input.len() - 1);
        let mix = (position - left as f64) as f32;
        let a = input[left];
        let b = input[right];
        let mut magnitude = a * (1. - mix) + b * mix;
        if hz < 240. && left != right {
            let dl = a - input[left.saturating_sub(1)];
            let dm = b - a;
            let dr = input[(left + 2).min(input.len() - 1)] - b;
            let slope = |x: f32, y: f32| if x * y > 0. { 2. * x * y / (x + y) } else { 0. };
            let square = mix * mix;
            let cube = square * mix;
            let rounded = ((2. * cube - 3. * square + 1.) * a
                + (cube - 2. * square + mix) * slope(dl, dm)
                + (-2. * cube + 3. * square) * b
                + (cube - square) * slope(dm, dr))
            .clamp(a.min(b), a.max(b));
            magnitude += (rounded - magnitude) * ((240. - hz) / 120.).clamp(0., 1.) as f32;
        }
        let first =
            (frequency(i as f64 - 0.5) / nyquist * (input.len() - 1) as f64).ceil() as usize;
        let last =
            (frequency(i as f64 + 0.5) / nyquist * (input.len() - 1) as f64).floor() as usize;
        for bin in first..=last.min(input.len() - 1) {
            magnitude = magnitude.max(input[bin]);
        }
        *value = if hz > max_frequency {
            0.
        } else {
            magnitude.clamp(0., 1.)
        };
    }
    let octaves = 1000_f32.log2() / (count - 1) as f32;
    let radius = (0.55 / octaves).ceil().clamp(2., 48.) as usize;
    let mut envelope = raw.clone();
    for i in 0..count {
        for j in i.saturating_sub(radius)..=(i + radius).min(count - 1) {
            let delta = (j as f32 - i as f32) * octaves;
            envelope[i] = envelope[i].max(raw[j] * (-delta * delta * 0.5 / (0.22 * 0.22)).exp());
        }
    }
    for _ in 0..3 {
        envelope = (0..count)
            .map(|i| {
                envelope[i.saturating_sub(1)] * 0.25
                    + envelope[i] * 0.5
                    + envelope[(i + 1).min(count - 1)] * 0.25
            })
            .collect();
    }
    (0..count)
        .map(|i| {
            let hz = frequency(i as f64);
            if hz > max_frequency {
                return 0.;
            }
            let blend = ((hz - 85.) / 65.).clamp(0., 1.) as f32;
            let average =
                raw[i.saturating_sub(1)] * 0.25 + raw[i] * 0.5 + raw[(i + 1).min(count - 1)] * 0.25;
            let detail = average + (raw[i] - average) * bounded((raw[i] - 0.88) / 0.12, 0., 1.);
            (raw[i] + (envelope[i] * 0.86 + detail * 0.14 - raw[i]) * blend).clamp(lo, hi)
        })
        .collect()
}

#[derive(Clone)]
pub(super) struct Frame {
    pub levels: Vec<f32>,
    pub peaks: Vec<f32>,
    pub range: u32,
}

pub(super) struct Spectrum {
    pub range: u32,
    pub speed: &'static str,
    settings_open: bool,
    dropdown: Option<String>,
    input: Vec<f64>,
    rate: f64,
    target: Vec<f32>,
    displayed: Vec<f32>,
    peaks: Vec<f32>,
    holding: bool,
    frame: Option<Instant>,
    moving: bool,
}
impl Default for Spectrum {
    fn default() -> Self {
        Self {
            range: 100,
            speed: "medium",
            settings_open: false,
            dropdown: None,
            input: Vec::new(),
            rate: 0.,
            target: Vec::new(),
            displayed: Vec::new(),
            peaks: Vec::new(),
            holding: false,
            frame: None,
            moving: false,
        }
    }
}
impl Spectrum {
    pub fn sample(
        &mut self,
        raw: &[f64],
        rate: f64,
        visible: bool,
        frozen: bool,
        hold: bool,
        w: &mut Window,
        cx: &App,
    ) -> Frame {
        if !visible {
            self.input.clear();
            self.target.clear();
            self.displayed.clear();
            self.peaks.clear();
            self.frame = None;
            self.moving = false;
        } else if !frozen {
            if self.input != raw || self.rate != rate {
                self.input = raw.to_vec();
                self.rate = rate;
                self.target = project(raw, rate, 720);
                if self.target.len() != self.displayed.len() {
                    self.displayed = self.target.clone();
                }
                if !self.target.is_empty() && self.peaks.len() != self.target.len() {
                    self.peaks = self.target.clone();
                }
                if hold {
                    for (peak, value) in self.peaks.iter_mut().zip(&self.target) {
                        *peak = peak.max(*value);
                    }
                }
            }
            let now = Instant::now();
            let dt = self
                .frame
                .map(|previous| now.duration_since(previous).as_secs_f32().clamp(0.001, 0.1))
                .unwrap_or(0.0167);
            self.moving = false;
            if crate::control_clock::policy(w, cx) < 280 {
                self.displayed.clone_from(&self.target);
            } else {
                let release = match self.speed {
                    "fast" => 0.12,
                    "slow" => 0.9,
                    _ => 0.3,
                };
                for (shown, target) in self.displayed.iter_mut().zip(&self.target) {
                    let delta = target - *shown;
                    *shown += delta * (1. - (-dt / if delta > 0. { 0.06 } else { release }).exp());
                    self.moving |= (target - *shown).abs() > 0.0001;
                }
            }
            self.frame = self.moving.then_some(now);
        } else {
            self.frame = None;
            self.moving = false;
        }
        if self.holding != hold {
            self.peaks = self.displayed.clone();
            self.holding = hold;
        }
        if self.moving {
            w.request_animation_frame();
        }
        Frame {
            levels: self.displayed.clone(),
            peaks: if hold { self.peaks.clone() } else { Vec::new() },
            range: self.range,
        }
    }
    fn reset_peaks(&mut self) {
        self.peaks.clone_from(&self.displayed);
    }
}

pub(super) fn frame(
    state: &Entity<Spectrum>,
    id: &str,
    model: &DspWorkspaceModel,
    visible: bool,
    w: &mut Window,
    cx: &mut App,
) -> Frame {
    let rate = model.overview.spectrum_sample_rate_hz as f64;
    let result = state.update(cx, |s, cx| {
        s.sample(
            &model.overview.spectrum_db,
            rate,
            visible,
            model.overview.paused,
            model.overview.peak_hold,
            w,
            cx,
        )
    });
    if cx.try_global::<crate::audit::NativeUiAudit>().is_some() {
        let s = state.read(cx);
        let value = serde_json::json!({"range":s.range,"speed":s.speed,"settingsOpen":s.settings_open,"moving":s.moving,"frozen":model.overview.paused,"peakHold":model.overview.peak_hold,"levels":result.levels,"peaks":result.peaks,"rawDb":model.overview.spectrum_db}).to_string();
        cx.global_mut::<crate::audit::NativeUiAudit>()
            .values
            .insert(format!("{id}-spectrum"), value);
    }
    result
}

pub(super) fn paint(
    w: &mut Window,
    bounds: Bounds<Pixels>,
    frame: &Frame,
    overview: bool,
    color: Hsla,
) {
    let y = |level: f32| {
        let db = level.clamp(0., 1.) * 100. - 90.;
        let relative =
            0.98 - ((db - (10. - frame.range as f32)) / frame.range as f32).clamp(0., 1.) * 0.86;
        if overview {
            ((relative - 0.206) / 0.774).clamp(0., 1.)
        } else {
            relative
        }
    };
    let points = |values: &[f32]| {
        values
            .iter()
            .enumerate()
            .map(|(i, value)| {
                point(
                    bounds.origin.x + bounds.size.width * (i as f32 / (values.len() - 1) as f32),
                    bounds.origin.y + bounds.size.height * y(*value),
                )
            })
            .collect::<Vec<_>>()
    };
    if frame.levels.len() < 2 {
        return;
    }
    let line = points(&frame.levels);
    let mut fill = line.clone();
    fill.extend([bounds.bottom_right(), bounds.bottom_left()]);
    let mut builder = PathBuilder::fill();
    builder.add_polygon(&fill, true);
    if let Ok(path) = builder.build() {
        w.paint_path(path, color.opacity(0.06));
    }
    for (values, dashed) in [(&frame.levels, false), (&frame.peaks, true)] {
        if values.len() < 2 {
            continue;
        }
        let mut builder = PathBuilder::stroke(px(if overview { 1.25 } else { 1. }));
        if dashed {
            builder = builder.dash_array(&[px(4.), px(3.)]);
        }
        for (i, point) in points(values).into_iter().enumerate() {
            if i == 0 {
                builder.move_to(point);
            } else {
                builder.line_to(point);
            }
        }
        if let Ok(path) = builder.build() {
            w.paint_path(path, color.opacity(if dashed { 0.65 } else { 0.78 }));
        }
    }
}

pub(super) fn controls(
    state: Entity<Spectrum>,
    id: &str,
    model: &DspWorkspaceModel,
    callback: Option<Rc<dyn Fn(DspOverviewOp, &mut Window, &mut App)>>,
    pal: &WorkspacePalette,
    locale: crate::UiLocale,
    cx: &App,
) -> Div {
    let s = state.read(cx);
    let open = s.settings_open;
    let range = s.range;
    let speed = s.speed;
    let dropdown = s.dropdown.clone();
    let mut controls = div().flex().items_center().gap(px(2.));
    for (key, label, active, operation) in [
        (
            "freeze",
            crate::l(locale, "冻结", "Freeze"),
            model.overview.paused,
            DspOverviewOp::TogglePause(!model.overview.paused),
        ),
        (
            "peak-hold",
            crate::l(locale, "峰值保持", "Peak hold"),
            model.overview.peak_hold,
            DspOverviewOp::TogglePeakHold(!model.overview.peak_hold),
        ),
    ] {
        let action = callback.clone();
        controls = controls.child(
            BohrButton::new(format!("{id}-{key}"), label)
                .size(BohrButtonSize::Sm)
                .variant(BohrButtonVariant::Ghost)
                .on_click(move |_, w, cx| {
                    if let Some(action) = &action {
                        action(operation.clone(), w, cx);
                    }
                })
                .active(active),
        );
    }
    let clear = state.clone();
    controls = controls.child(
        BohrButton::new(
            format!("{id}-peak-clear"),
            crate::l(locale, "清除峰值", "Clear peaks"),
        )
        .size(BohrButtonSize::Sm)
        .variant(BohrButtonVariant::Ghost)
        .disabled(!model.overview.peak_hold)
        .on_click(move |_, _, cx| {
            clear.update(cx, |s, cx| {
                s.reset_peaks();
                cx.notify();
            })
        }),
    );
    let toggle = state.clone();
    let mut settings = div()
        .id(SharedString::from(format!("{id}-settings-anchor")))
        .relative()
        .child(
            BohrButton::new(
                format!("{id}-settings"),
                crate::l(locale, "频谱设置", "Spectrum settings"),
            )
            .size(BohrButtonSize::Sm)
            .variant(BohrButtonVariant::Ghost)
            .on_click(move |_, _, cx| {
                toggle.update(cx, |s, cx| {
                    s.settings_open = !s.settings_open;
                    cx.notify();
                })
            }),
        );
    if open {
        let mut panel = div()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .absolute()
            .bottom(px(36.))
            .right_0()
            .w(px(210.))
            .p(px(12.))
            .rounded(px(8.))
            .border_1()
            .border_color(pal.card_border)
            .bg(pal.card_bg)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(8.))
            .text_size(px(11.))
            .text_color(pal.fg);
        for (key, label, value, options) in [
            (
                "range",
                crate::l(locale, "显示窗口", "Display window"),
                range.to_string(),
                vec![
                    SelectOption::new("60", "60 dB"),
                    SelectOption::new("90", "90 dB"),
                    SelectOption::new("100", "100 dB"),
                ],
            ),
            (
                "speed",
                crate::l(locale, "回落速度", "Release speed"),
                speed.to_owned(),
                vec![
                    SelectOption::new("fast", crate::l(locale, "快", "Fast")),
                    SelectOption::new("medium", crate::l(locale, "中", "Medium")),
                    SelectOption::new("slow", crate::l(locale, "慢", "Slow")),
                ],
            ),
        ] {
            let choose = state.clone();
            let toggle = state.clone();
            let menu = key.to_owned();
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(label)
                    .child(
                        BohrSelect::new(format!("{id}-{key}"), value, options)
                            .w(px(91.))
                            .inline_metrics(28., 11.)
                            .compact_surface(pal.card_bg, pal.fg, pal.card_border)
                            .accessible_label(format!("频谱{label}"))
                            .open(dropdown.as_deref() == Some(key))
                            .on_toggle(move |open, _, cx| {
                                toggle.update(cx, |s, cx| {
                                    s.dropdown = open.then(|| menu.clone());
                                    cx.notify();
                                })
                            })
                            .on_select(move |value, _, cx| {
                                choose.update(cx, |s, cx| {
                                    s.dropdown = None;
                                    if key == "range" {
                                        s.range = value.parse().unwrap();
                                    } else {
                                        s.speed = match value.as_ref() {
                                            "fast" => "fast",
                                            "slow" => "slow",
                                            _ => "medium",
                                        };
                                    }
                                    cx.notify();
                                })
                            }),
                    ),
            );
        }
        panel = panel
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(pal.fg_muted)
                    .child(format!("顶部 +10 dB · 底部 {} dB", 10 - range as i32)),
            )
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(pal.fg_muted)
                    .child(crate::l(
                        locale,
                        "虚线为保持峰值，清除后重新累积。",
                        "Dashed line holds peaks; clear to restart.",
                    )),
            );
        settings = settings.child(deferred(panel).with_priority(5));
    }
    controls.child(settings)
}
