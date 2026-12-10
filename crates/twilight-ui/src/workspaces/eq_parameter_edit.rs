//! Parametric EQ selection, staged gestures and the editable band table.
use super::*;
use gpui::{prelude::*, *};
use std::time::{Duration, Instant};

type Operation = Rc<dyn Fn(DspEqOp, &mut Window, &mut App)>;
type Select = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(Clone, Default)]
pub(super) struct Patch {
    pub frequency: Option<f64>,
    pub gain: Option<f64>,
    pub q: Option<f64>,
    pub enabled: Option<bool>,
    pub filter: Option<EqFilterType>,
}
impl Patch {
    pub fn difference(old: &EqBandModel, next: &EqBandModel) -> Self {
        Self {
            frequency: (old.frequency != next.frequency).then_some(next.frequency),
            gain: (old.gain != next.gain).then_some(next.gain),
            q: (old.q != next.q).then_some(next.q),
            enabled: (old.enabled != next.enabled).then_some(next.enabled),
            filter: (old.filter_type != next.filter_type).then_some(next.filter_type),
        }
    }
    pub fn number(parameter: eq_parameter_knob::Parameter, value: f64) -> Self {
        match parameter {
            eq_parameter_knob::Parameter::Frequency => Self {
                frequency: Some(value),
                ..Self::default()
            },
            eq_parameter_knob::Parameter::Gain => Self {
                gain: Some(value),
                ..Self::default()
            },
            eq_parameter_knob::Parameter::Q => Self {
                q: Some(value),
                ..Self::default()
            },
        }
    }
}

/// The source preserves frequency/Q ratios and gain ratios (offsets for a zero anchor).
fn group_patch(
    bands: &[EqBandModel],
    indices: &[usize],
    anchor: usize,
    patch: &Patch,
) -> Vec<EqBandModel> {
    let mut next = bands.to_vec();
    let Some(a) = bands.get(anchor) else {
        return next;
    };
    let ratio =
        |value: Option<f64>, current: f64, field: fn(&EqBandModel) -> f64, lo: f64, hi: f64| {
            value.map(|value| {
                let low = indices
                    .iter()
                    .map(|i| lo / field(&bands[*i]))
                    .fold(0., f64::max);
                let high = indices
                    .iter()
                    .map(|i| hi / field(&bands[*i]))
                    .fold(f64::INFINITY, f64::min);
                (value / current).clamp(low, high)
            })
        };
    let frequency = ratio(patch.frequency, a.frequency, |b| b.frequency, 10., 96000.);
    let q = ratio(patch.q, a.q, |b| b.q, 0.1, 20.);
    let gain_indices: Vec<_> = indices
        .iter()
        .copied()
        .filter(|i| bands[*i].filter_type.uses_gain())
        .collect();
    let gain = patch
        .gain
        .filter(|_| a.filter_type.uses_gain())
        .map(|value| {
            if a.gain != 0. {
                let largest = gain_indices
                    .iter()
                    .map(|i| bands[*i].gain.abs())
                    .fold(0., f64::max);
                ((value / a.gain).clamp(-24. / largest, 24. / largest), 0.)
            } else {
                let lo = gain_indices
                    .iter()
                    .map(|i| -24. - bands[*i].gain)
                    .fold(f64::NEG_INFINITY, f64::max);
                let hi = gain_indices
                    .iter()
                    .map(|i| 24. - bands[*i].gain)
                    .fold(f64::INFINITY, f64::min);
                (1., value.clamp(lo, hi))
            }
        });
    for &i in indices {
        let b = &mut next[i];
        if let Some(r) = frequency {
            b.frequency = if indices.len() == 1 {
                patch.frequency.unwrap().clamp(10., 96000.)
            } else {
                (bands[i].frequency * r).clamp(10., 96000.)
            };
        }
        if let Some(r) = q {
            b.q = if indices.len() == 1 {
                patch.q.unwrap().clamp(0.1, 20.)
            } else {
                (bands[i].q * r).clamp(0.1, 20.)
            };
        }
        if let Some((r, offset)) = gain
            && b.filter_type.uses_gain()
        {
            b.gain = if indices.len() == 1 {
                patch.gain.unwrap().clamp(-24., 24.)
            } else {
                (bands[i].gain * r + offset).clamp(-24., 24.)
            };
        }
        if let Some(enabled) = patch.enabled {
            b.enabled = enabled;
        }
        if let Some(filter) = patch.filter {
            b.filter_type = filter;
        }
    }
    next
}

#[derive(Clone)]
enum Gesture {
    Bands {
        anchor: usize,
        indices: Vec<usize>,
        original: Vec<EqBandModel>,
        last: Point<f32>,
        delta: Point<f32>,
    },
    Box {
        start: Point<f32>,
        end: Point<f32>,
        original: Vec<usize>,
        primary: Option<usize>,
        additive: bool,
        moved: bool,
        clicks: usize,
    },
}
pub(super) struct Editor {
    pub bands: Vec<EqBandModel>,
    pub preview: Option<Vec<EqBandModel>>,
    pub selected: Vec<usize>,
    pub primary: Option<usize>,
    anchor: usize,
    observed_primary: usize,
    gesture: Option<Gesture>,
    pub knob_base: Option<Vec<EqBandModel>>,
    wheel: Option<Instant>,
    bounds: Bounds<Pixels>,
    range: f64,
    background_created: bool,
    focus: FocusHandle,
    handles: Vec<FocusHandle>,
    op: Option<Operation>,
    select: Option<Select>,
    pub dropdown: Option<String>,
    _blur: Subscription,
}
impl Editor {
    pub fn inspector_visible(&self) -> bool {
        self.primary.is_some() && !matches!(self.gesture, Some(Gesture::Box { moved: true, .. }))
    }
    pub fn new(
        bands: &[EqBandModel],
        primary: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle().tab_stop(true);
        let blur = cx.on_focus_out(&focus, w, |s: &mut Self, _, w, cx| s.finish(w, cx));
        let selected = (primary < bands.len())
            .then_some(primary)
            .into_iter()
            .collect();
        Self {
            bands: bands.to_vec(),
            preview: None,
            selected,
            primary: (primary < bands.len()).then_some(primary),
            anchor: primary,
            observed_primary: primary,
            gesture: None,
            knob_base: None,
            wheel: None,
            bounds: Bounds::default(),
            range: 12.,
            background_created: false,
            focus,
            handles: Vec::new(),
            op: None,
            select: None,
            dropdown: None,
            _blur: blur,
        }
    }
    pub fn sync(
        &mut self,
        bands: &[EqBandModel],
        primary: usize,
        op: Option<Operation>,
        select: Option<Select>,
        range: f64,
        w: &mut Window,
        cx: &mut App,
    ) {
        self.op = op;
        self.select = select;
        self.range = range;
        if self
            .wheel
            .is_some_and(|time| time.elapsed() >= Duration::from_millis(140))
        {
            self.finish(w, cx);
        }
        if self.wheel.is_some() {
            w.request_animation_frame();
        }
        if self.bands != bands
            && self.gesture.is_none()
            && self.knob_base.is_none()
            && self.wheel.is_none()
        {
            self.bands = bands.to_vec();
            self.preview = None;
        }
        if primary != self.observed_primary {
            if self.primary != Some(primary) {
                self.selected = (primary < bands.len())
                    .then_some(primary)
                    .into_iter()
                    .collect();
                self.primary = self.selected.first().copied();
                self.anchor = primary;
            }
            self.observed_primary = primary;
        }
        self.selected.retain(|i| *i < bands.len());
        if self.primary.is_some_and(|i| i >= bands.len()) {
            self.primary = self.selected.last().copied();
        }
        while self.handles.len() < bands.len() {
            self.handles.push(cx.focus_handle().tab_stop(true));
        }
    }
    fn publish_selection(&mut self, w: &mut Window, cx: &mut App) {
        if let Some(i) = self.primary
            && let Some(cb) = &self.select
        {
            cb(i, w, cx);
        }
        w.refresh();
    }
    pub fn select_band(&mut self, i: usize, modifiers: Modifiers, w: &mut Window, cx: &mut App) {
        self.finish(w, cx);
        if i >= self.bands.len() {
            return;
        }
        let toggle = modifiers.control || modifiers.platform;
        if modifiers.shift && self.anchor < self.bands.len() {
            let mut order: Vec<_> = (0..self.bands.len()).collect();
            order.sort_by(|a, b| {
                self.bands[*a]
                    .frequency
                    .total_cmp(&self.bands[*b].frequency)
                    .then(a.cmp(b))
            });
            let start = order.iter().position(|j| *j == self.anchor).unwrap();
            let end = order.iter().position(|j| *j == i).unwrap();
            let range = &order[start.min(end)..=start.max(end)];
            if toggle {
                for j in range {
                    if !self.selected.contains(j) {
                        self.selected.push(*j);
                    }
                }
            } else {
                self.selected = range.to_vec();
            }
        } else if toggle {
            if self.selected.contains(&i) {
                self.selected.retain(|j| *j != i);
            } else {
                self.selected.push(i);
            }
        } else if !self.selected.contains(&i) {
            self.selected = vec![i];
        }
        self.primary = if self.selected.contains(&i) {
            Some(i)
        } else {
            self.selected.last().copied()
        };
        if !modifiers.shift {
            self.anchor = self.primary.unwrap_or(i);
        }
        self.publish_selection(w, cx);
    }
    fn indices(&self, i: usize) -> Vec<usize> {
        if self.selected.contains(&i) {
            self.selected.clone()
        } else {
            vec![i]
        }
    }
    pub fn preview_patch(&mut self, i: usize, patch: Patch, w: &mut Window) {
        let base = self
            .knob_base
            .get_or_insert_with(|| self.bands.clone())
            .clone();
        self.preview = Some(group_patch(&base, &self.indices(i), i, &patch));
        w.refresh();
    }
    pub fn edit(&mut self, i: usize, patch: Patch, w: &mut Window, cx: &mut App) {
        let base = self.knob_base.take().unwrap_or_else(|| self.bands.clone());
        self.preview = Some(group_patch(&base, &self.indices(i), i, &patch));
        self.finish(w, cx);
    }
    pub fn finish(&mut self, w: &mut Window, cx: &mut App) {
        self.gesture = None;
        self.wheel = None;
        self.knob_base = None;
        if let Some(next) = self.preview.take() {
            let edits: Vec<_> = next
                .into_iter()
                .enumerate()
                .filter(|(i, b)| self.bands.get(*i) != Some(b))
                .collect();
            if !edits.is_empty()
                && let Some(cb) = &self.op
            {
                cb(DspEqOp::EditBands(edits), w, cx);
            }
        }
        w.refresh();
    }
    pub fn remove(&mut self, i: usize, w: &mut Window, cx: &mut App) {
        self.finish(w, cx);
        if let Some(cb) = &self.op {
            cb(DspEqOp::RemoveBands(self.indices(i)), w, cx);
        }
        self.selected.clear();
        self.primary = None;
    }
    fn normalized(&self, p: Point<Pixels>) -> Point<f32> {
        point(
            ((p.x - self.bounds.origin.x) / self.bounds.size.width).clamp(0., 1.),
            ((p.y - self.bounds.origin.y) / self.bounds.size.height).clamp(0., 1.),
        )
    }
    fn position(band: &EqBandModel, range: f64) -> Point<f32> {
        point(
            freq_to_log_ratio(band.frequency) as f32,
            (0.5 - if band.filter_type.uses_gain() {
                band.gain
            } else {
                0.
            } / (range * 2.))
                .clamp(0., 1.) as f32,
        )
    }
    fn begin_band(&mut self, i: usize, e: &MouseDownEvent, w: &mut Window, cx: &mut App) {
        self.select_band(i, e.modifiers, w, cx);
        if !self.selected.contains(&i) {
            return;
        }
        w.focus(&self.handles[i], cx);
        if e.click_count > 1 && !e.modifiers.shift && !e.modifiers.control && !e.modifiers.platform
        {
            let mut next = self.bands.clone();
            for &i in &self.selected {
                if next[i].filter_type.uses_gain() {
                    next[i].gain = 0.;
                }
            }
            self.preview = Some(next);
            self.finish(w, cx);
            return;
        }
        self.gesture = Some(Gesture::Bands {
            anchor: i,
            indices: self.selected.clone(),
            original: self.bands.clone(),
            last: self.normalized(e.position),
            delta: point(0., 0.),
        });
    }
    fn begin_box(&mut self, e: &MouseDownEvent, w: &mut Window, cx: &mut App) {
        self.finish(w, cx);
        w.focus(&self.focus, cx);
        let p = self.normalized(e.position);
        self.gesture = Some(Gesture::Box {
            start: p,
            end: p,
            original: self.selected.clone(),
            primary: self.primary,
            additive: e.modifiers.control || e.modifiers.platform || e.modifiers.shift,
            moved: false,
            clicks: e.click_count,
        });
    }
    fn move_pointer(&mut self, e: &MouseMoveEvent, w: &mut Window, cx: &mut App) {
        let p = self.normalized(e.position);
        let Some(gesture) = &mut self.gesture else {
            return;
        };
        match gesture {
            Gesture::Bands {
                anchor,
                indices,
                original,
                last,
                delta,
            } => {
                let fine = if e.modifiers.shift { 0.1 } else { 1. };
                *delta += (p - *last) * fine;
                *last = p;
                let a = &original[*anchor];
                self.preview = Some(group_patch(
                    original,
                    indices,
                    *anchor,
                    &Patch {
                        frequency: Some(a.frequency * 1000_f64.powf(delta.x as f64)),
                        gain: a
                            .filter_type
                            .uses_gain()
                            .then_some(a.gain - delta.y as f64 * self.range * 2.),
                        ..Patch::default()
                    },
                ));
            }
            Gesture::Box {
                start,
                end,
                original,
                primary,
                additive,
                moved,
                ..
            } => {
                let diff = p - *start;
                if !*moved
                    && (diff.x * self.bounds.size.width.as_f32())
                        .hypot(diff.y * self.bounds.size.height.as_f32())
                        < 3.
                {
                    return;
                }
                *moved = true;
                *end = p;
                let mut found = if *additive {
                    original.clone()
                } else {
                    Vec::new()
                };
                for (i, b) in self.bands.iter().enumerate() {
                    let v = Self::position(b, self.range);
                    if v.x >= start.x.min(p.x)
                        && v.x <= start.x.max(p.x)
                        && v.y >= start.y.min(p.y)
                        && v.y <= start.y.max(p.y)
                        && !found.contains(&i)
                    {
                        found.push(i);
                    }
                }
                self.primary = primary
                    .filter(|i| found.contains(i))
                    .or_else(|| found.last().copied());
                self.selected = found;
                self.publish_selection(w, cx);
            }
        }
        w.refresh();
    }
    fn release(&mut self, w: &mut Window, cx: &mut App) {
        if let Some(Gesture::Box {
            start,
            original,
            additive,
            moved,
            clicks,
            ..
        }) = self.gesture.take()
        {
            if moved {
                self.anchor = self.primary.unwrap_or(0);
            } else if clicks == 1 && !original.is_empty() && !additive {
                self.selected.clear();
                self.primary = None;
                self.background_created = false;
                self.publish_selection(w, cx);
            } else if !(clicks > 1 && self.background_created) && self.bands.len() < 32 {
                if let Some(cb) = &self.op {
                    cb(
                        DspEqOp::AddBandAt(
                            log_ratio_to_freq(start.x as f64).round(),
                            ((0.5 - start.y as f64) * self.range * 20.).round() / 10.,
                        ),
                        w,
                        cx,
                    );
                }
                self.background_created = true;
            }
            w.refresh();
        } else {
            self.finish(w, cx);
        }
    }
    fn keyboard(&mut self, e: &KeyDownEvent, index: Option<usize>, w: &mut Window, cx: &mut App) {
        let key = e.keystroke.key.as_str();
        if key == "a" && (e.keystroke.modifiers.control || e.keystroke.modifiers.platform) {
            self.finish(w, cx);
            self.selected = (0..self.bands.len()).collect();
            self.primary = self.selected.first().copied();
            self.publish_selection(w, cx);
        } else if key == "escape" {
            self.finish(w, cx);
            self.selected.clear();
            self.primary = None;
            self.publish_selection(w, cx);
        } else if let Some(i) = index.or(self.primary) {
            if key == "delete" || key == "backspace" {
                self.remove(i, w, cx);
            } else if key == "b" {
                let enabled = !self.indices(i).iter().any(|i| self.bands[*i].enabled);
                self.edit(
                    i,
                    Patch {
                        enabled: Some(enabled),
                        ..Patch::default()
                    },
                    w,
                    cx,
                );
            } else {
                let (field, direction) = match key {
                    "left" => (eq_parameter_knob::Parameter::Frequency, -1.),
                    "right" => (eq_parameter_knob::Parameter::Frequency, 1.),
                    "up" => (eq_parameter_knob::Parameter::Gain, 1.),
                    "down" => (eq_parameter_knob::Parameter::Gain, -1.),
                    _ => return,
                };
                self.select_band(i, Modifiers::default(), w, cx);
                let b = &self.bands[i];
                let value = if field == eq_parameter_knob::Parameter::Frequency {
                    b.frequency
                } else {
                    b.gain
                };
                self.edit(
                    i,
                    Patch::number(
                        field,
                        field.nudge(value, direction, e.keystroke.modifiers.shift),
                    ),
                    w,
                    cx,
                );
            }
        } else {
            return;
        }
        cx.stop_propagation();
        w.prevent_default();
    }
}

pub(super) fn input_layer(
    editor: Entity<Editor>,
    id: String,
    ink: Hsla,
    accent: Hsla,
    w: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let s = editor.read(cx);
    let focus = s.focus.clone();
    let bands = s.preview.as_ref().unwrap_or(&s.bands).clone();
    let selected = s.selected.clone();
    let handles = s.handles.clone();
    let range = s.range;
    let box_rect = match &s.gesture {
        Some(Gesture::Box {
            start,
            end,
            moved: true,
            ..
        }) => Some((*start, *end)),
        _ => None,
    };
    let bounds_state = editor.clone();
    let moved = editor.clone();
    let up = editor.clone();
    let down = editor.clone();
    let keys = editor.clone();
    let paint_id = id.clone();
    let mut layer = div()
        .id(SharedString::from(format!("{id}-surface")))
        .absolute()
        .inset_0()
        .track_focus(&focus)
        .role(Role::Group)
        .aria_label("参数均衡器频响编辑区")
        .child(
            canvas(
                move |b, _, cx| {
                    bounds_state.update(cx, |s, _| s.bounds = b);
                    crate::audit::record(format!("{paint_id}-surface"), vec![b], cx);
                    b
                },
                move |_, _, w, _| {
                    w.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                        if phase == DispatchPhase::Bubble && e.dragging() {
                            moved.update(cx, |s, cx| s.move_pointer(e, w, cx));
                        }
                    });
                    w.on_mouse_event(move |e: &MouseUpEvent, phase, w, cx| {
                        if phase == DispatchPhase::Bubble && e.button == MouseButton::Left {
                            up.update(cx, |s, cx| {
                                if s.gesture.is_some() {
                                    s.release(w, cx)
                                }
                            });
                        }
                    });
                },
            )
            .absolute()
            .inset_0(),
        )
        .on_mouse_down(MouseButton::Left, move |e, w, cx| {
            cx.stop_propagation();
            down.update(cx, |s, cx| s.begin_box(e, w, cx));
        })
        .on_key_down(move |e, w, cx| keys.update(cx, |s, cx| s.keyboard(e, None, w, cx)));
    if let Some((a, b)) = box_rect {
        layer = layer.child(
            div()
                .absolute()
                .left(relative(a.x.min(b.x)))
                .top(relative(a.y.min(b.y)))
                .w(relative((a.x - b.x).abs()))
                .h(relative((a.y - b.y).abs()))
                .border_1()
                .border_color(accent.opacity(0.7))
                .bg(accent.opacity(0.1)),
        );
    }
    for (i, b) in bands.iter().enumerate() {
        let pos = Editor::position(b, range);
        let down = editor.clone();
        let keys = editor.clone();
        let wheel = editor.clone();
        let id = format!("{id}-node-{i}");
        let audit_id = id.clone();
        let focus = handles[i].clone();
        layer = layer.child(
            div()
                .on_children_prepainted(move |b, _, cx| {
                    crate::audit::record(audit_id.clone(), b, cx)
                })
                .id(SharedString::from(id))
                .absolute()
                .left(relative(pos.x))
                .top(relative(pos.y))
                .ml(px(-10.))
                .mt(px(-10.))
                .size(px(20.))
                .rounded_full()
                .track_focus(&focus)
                .role(Role::Button)
                .aria_label(format!(
                    "频段 {}，{} Hz，{} dB，Q {}",
                    i + 1,
                    b.frequency,
                    b.gain,
                    b.q
                ))
                .aria_selected(selected.contains(&i))
                .cursor(CursorStyle::ClosedHand)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(9.))
                .text_color(ink)
                .when(focus.is_focused(w) && w.last_input_was_keyboard(), |d| {
                    d.border_2().border_color(accent)
                })
                .on_mouse_down(MouseButton::Left, move |e, w, cx| {
                    cx.stop_propagation();
                    down.update(cx, |s, cx| s.begin_band(i, e, w, cx));
                })
                .on_key_down(move |e, w, cx| keys.update(cx, |s, cx| s.keyboard(e, Some(i), w, cx)))
                .on_scroll_wheel(move |e, w, cx| {
                    let delta = e.delta.pixel_delta(px(16.)).y.as_f32();
                    if delta == 0. {
                        return;
                    }
                    cx.stop_propagation();
                    w.prevent_default();
                    wheel.update(cx, |s, cx| {
                        if s.gesture.is_some() {
                            return;
                        }
                        if s.primary != Some(i) {
                            s.select_band(i, Modifiers::default(), w, cx);
                        }
                        let b = s.preview.as_ref().unwrap_or(&s.bands);
                        let q = (b[i].q
                            * (delta as f64 * if e.modifiers.shift { 0.00045 } else { 0.0015 })
                                .exp())
                        .clamp(0.1, 20.);
                        let q = (q * 100.).round() / 100.;
                        s.preview = Some(group_patch(
                            b,
                            &s.indices(i),
                            i,
                            &Patch {
                                q: Some(q),
                                ..Patch::default()
                            },
                        ));
                        s.wheel = Some(Instant::now());
                        w.refresh();
                    });
                })
                .child((i + 1).to_string()),
        );
    }
    if cx.try_global::<crate::audit::NativeUiAudit>().is_some() {
        let value=serde_json::json!({"selected":selected,"primary":editor.read(cx).primary,"preview":editor.read(cx).preview}).to_string();
        cx.global_mut::<crate::audit::NativeUiAudit>()
            .values
            .insert(format!("{id}-selection"), value);
    }
    layer
}

pub(super) fn filter(
    editor: Entity<Editor>,
    id: String,
    i: usize,
    band: &EqBandModel,
    pal: &WorkspacePalette,
    locale: crate::UiLocale,
) -> BohrSelect {
    let toggle = editor.clone();
    let choose = editor.clone();
    let menu = id.clone();
    BohrSelect::new(
        SharedString::from(id),
        band.filter_type.as_str(),
        EqFilterType::ALL
            .iter()
            .map(|t| SelectOption::new(t.as_str(), t.localized_label(locale)))
            .collect(),
    )
    .inline_metrics(30., 12.)
    .compact_surface(pal.card_bg, pal.fg, pal.card_border)
    .accessible_label(format!("频段 {} 滤波器", i + 1))
    .on_toggle(move |open, w, cx| {
        toggle.update(cx, |s, cx| {
            s.finish(w, cx);
            s.dropdown = open.then(|| menu.clone());
        });
        w.refresh();
    })
    .on_select(move |value, w, cx| {
        if let Some(kind) = EqFilterType::from_str_id(value) {
            choose.update(cx, |s, cx| {
                s.dropdown = None;
                s.edit(
                    i,
                    Patch {
                        filter: Some(kind),
                        ..Patch::default()
                    },
                    w,
                    cx,
                );
            });
        }
    })
}

pub(super) fn band_table(
    editor: Entity<Editor>,
    id: &str,
    pal: &WorkspacePalette,
    locale: crate::UiLocale,
    w: &mut Window,
    cx: &mut App,
) -> Div {
    let s = editor.read(cx);
    let bands = s.preview.as_ref().unwrap_or(&s.bands).clone();
    let selected = s.selected.clone();
    let dropdown = s.dropdown.clone();
    let mut table = div().w_full().flex().flex_col().px(px(16.));
    let cell = |d: AnyElement, flex: f32| {
        div()
            .flex_basis(relative(flex))
            .min_w_0()
            .px(px(8.))
            .child(d)
    };
    let mut head = div()
        .flex()
        .items_center()
        .py(px(8.))
        .text_size(px(11.))
        .text_color(pal.fg_muted)
        .border_b_1()
        .border_color(pal.card_border);
    for (label, flex) in [
        ("#", 0.07),
        (crate::l(locale, "启用", "On"), 0.08),
        (crate::l(locale, "滤波器", "Filter"), 0.20),
        (crate::l(locale, "频率 · Hz", "Freq · Hz"), 0.20),
        (crate::l(locale, "增益 · dB", "Gain · dB"), 0.20),
        ("Q", 0.20),
        ("", 0.05),
    ] {
        head = head.child(cell(div().child(label).into_any_element(), flex));
    }
    table = table.child(head);
    let scroll_id = format!("{id}-peq-table-scroll");
    let record_scroll = scroll_id.clone();
    let mut rows = div()
        .id(SharedString::from(scroll_id))
        .max_h(px(215.))
        .overflow_y_scroll()
        .flex()
        .flex_col();
    for (i, b) in bands.iter().enumerate() {
        let row_id = format!("{id}-peq-row-{i}");
        let rec = row_id.clone();
        let select = editor.clone();
        let number_select = editor.clone();
        let toggle = editor.clone();
        let remove = editor.clone();
        let enabled = b.enabled;
        let mut row = div()
            .on_children_prepainted(move |b, _, cx| crate::audit::record(rec.clone(), b, cx))
            .id(SharedString::from(row_id))
            .flex()
            .flex_shrink_0()
            .items_center()
            .py(px(6.))
            .border_b_1()
            .border_color(pal.card_border)
            .text_size(px(12.))
            .text_color(pal.fg)
            .when(selected.contains(&i), |d| d.bg(pal.primary.opacity(0.06)))
            .on_click(move |_, w, cx| {
                select.update(cx, |s, cx| s.select_band(i, Modifiers::default(), w, cx))
            })
            .child(cell(
                BohrButton::new(format!("{id}-peq-row-select-{i}"), format!("{:02}", i + 1))
                    .size(BohrButtonSize::Sm)
                    .variant(BohrButtonVariant::Ghost)
                    .on_click(move |_, w, cx| {
                        number_select
                            .update(cx, |s, cx| s.select_band(i, Modifiers::default(), w, cx))
                    })
                    .into_any_element(),
                0.07,
            ))
            .child(cell(
                BohrSwitch::new(format!("{id}-peq-row-en-{i}"), enabled)
                    .size(BohrSwitchSize::Md)
                    .on_toggle(move |v, w, cx| {
                        toggle.update(cx, |s, cx| {
                            s.edit(
                                i,
                                Patch {
                                    enabled: Some(v),
                                    ..Patch::default()
                                },
                                w,
                                cx,
                            )
                        })
                    })
                    .into_any_element(),
                0.08,
            ));
        let filter_id = format!("{id}-peq-row-filter-{i}");
        row = row.child(cell(
            filter(editor.clone(), filter_id.clone(), i, b, pal, locale)
                .open(dropdown.as_deref() == Some(&filter_id))
                .w(px(112.))
                .into_any_element(),
            0.20,
        ));
        for (key, value, bounds, param) in [
            (
                "f",
                b.frequency,
                (10., 96000., 1.),
                eq_parameter_knob::Parameter::Frequency,
            ),
            (
                "g",
                b.gain,
                (-24., 24., 0.1),
                eq_parameter_knob::Parameter::Gain,
            ),
            ("q", b.q, (0.1, 20., 0.1), eq_parameter_knob::Parameter::Q),
        ] {
            let input_id = format!("{id}-peq-row-{key}-{i}");
            let text = value.to_string();
            let field = w.use_keyed_state(format!("{input_id}-editor"), cx, |w, cx| {
                crate::settings_text_input::SettingsTextInput::new(
                    input_id.clone(),
                    text.clone(),
                    w,
                    cx,
                )
            });
            let edit = editor.clone();
            field.update(cx, |e, _| {
                e.configure_decimal_number(
                    &text,
                    bounds,
                    false,
                    Some(Rc::new(move |value, w, cx| {
                        if let Ok(value) = value.parse::<f64>() {
                            edit.update(cx, |s, cx| s.edit(i, Patch::number(param, value), w, cx));
                        }
                    })),
                );
                e.set_inline_font_size(12.);
                e.set_inline_ink(Some((pal.fg, pal.fg_muted)));
            });
            if cx.try_global::<crate::audit::NativeUiAudit>().is_some() {
                let a = cx.global_mut::<crate::audit::NativeUiAudit>();
                a.text_inputs.insert(input_id.clone(), field.downgrade());
                a.values.insert(input_id.clone(), text);
            }
            let focus = field.read(cx).focus_handle().is_focused(w);
            let rec = input_id.clone();
            row = row.child(cell(
                div()
                    .on_children_prepainted(move |b, _, cx| {
                        crate::audit::record(rec.clone(), b, cx)
                    })
                    .id(SharedString::from(input_id))
                    .w(px(92.))
                    .h(px(30.))
                    .px(px(7.))
                    .rounded(px(3.))
                    .bg(pal.fg.opacity(0.04))
                    .border_1()
                    .border_color(if focus { pal.primary } else { pal.card_border })
                    .child(field)
                    .into_any_element(),
                0.20,
            ));
        }
        row = row.child(cell(
            BohrButton::new(format!("{id}-peq-row-rm-{i}"), "×")
                .size(BohrButtonSize::Sm)
                .variant(BohrButtonVariant::Ghost)
                .on_click(move |_, w, cx| remove.update(cx, |s, cx| s.remove(i, w, cx)))
                .into_any_element(),
            0.05,
        ));
        rows = rows.child(row);
    }
    table.child(
        div()
            .on_children_prepainted(move |bounds, _, cx| {
                crate::audit::record(record_scroll.clone(), bounds, cx)
            })
            .child(rows),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[core::prelude::v1::test]
    fn parameter_editor_group_limits_keep_ratios_and_gainless_bands() {
        let bands = vec![
            EqBandModel::peak(1000., 6., 1.),
            EqBandModel::peak(100., 3., 2.),
            EqBandModel::peak(5000., -3., 0.5),
            EqBandModel {
                filter_type: EqFilterType::Notch,
                ..EqBandModel::peak(2000., 9., 1.)
            },
        ];
        let result = group_patch(
            &bands,
            &[0, 1, 2, 3],
            0,
            &Patch {
                frequency: Some(96000.),
                gain: Some(30.),
                q: Some(20.),
                ..Patch::default()
            },
        );
        assert_eq!(
            result.iter().map(|b| b.frequency).collect::<Vec<_>>(),
            [19200., 1920., 96000., 38400.]
        );
        assert_eq!(
            result.iter().map(|b| b.gain).collect::<Vec<_>>(),
            [24., 12., -12., 9.]
        );
        assert_eq!(
            result.iter().map(|b| b.q).collect::<Vec<_>>(),
            [10., 20., 5., 10.]
        );
    }
}
