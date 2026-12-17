//! Graphic EQ: preview a gesture on the curve and commit one undoable edit on release.
use super::*;
use crate::controls::{normalize_range_value, use_persistent_drag_state, wire_track_drag};
use gpui::Entity;

const HEIGHT: f32 = 156.;
const RADIUS: f32 = 8.;
const STEP: f64 = 0.1;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Preamp,
    Band(usize),
}

#[derive(Clone, Copy)]
pub(super) struct Drag {
    target: Target,
    last_y: f32,
    raw_db: f64,
}

fn thumb_y(gain: f64, height: f32) -> f32 {
    let ratio = gain_to_unit_ratio(gain, EQ_GAIN_MIN_DB, EQ_GAIN_MAX_DB) as f32;
    RADIUS + (1. - ratio) * (height - 2. * RADIUS)
}

fn stepped(db: f64) -> f64 {
    normalize_range_value(db, EQ_GAIN_MIN_DB, EQ_GAIN_MAX_DB, STEP)
}

impl Drag {
    fn begin(target: Target, db: f64, y: f32, height: f32) -> Self {
        let raw_db = if (y - thumb_y(db, height)).abs() <= RADIUS {
            db
        } else {
            let ratio = 1. - (y - RADIUS) / (height - 2. * RADIUS);
            unit_ratio_to_gain(ratio.into(), EQ_GAIN_MIN_DB, EQ_GAIN_MAX_DB)
        };
        Self {
            target,
            last_y: y,
            raw_db,
        }
    }

    fn move_to(&mut self, y: f32, height: f32, fine: bool) {
        // Keep fractions between events; rounding each fine movement loses small deltas.
        let delta = (self.last_y - y) as f64 / (height - 2. * RADIUS) as f64;
        self.raw_db += delta * (EQ_GAIN_MAX_DB - EQ_GAIN_MIN_DB) * if fine { 0.1 } else { 1. };
        self.last_y = y;
    }

    fn value(self, original: f64) -> f64 {
        if self.raw_db == original {
            original
        } else {
            stepped(self.raw_db)
        }
    }

    pub(super) fn preview(self, bands: &mut [EqBandModel], preamp: &mut f64) {
        match self.target {
            Target::Preamp => *preamp = self.value(*preamp),
            Target::Band(i) => {
                if let Some(band) = bands.get_mut(i) {
                    band.gain = self.value(band.gain);
                }
            }
        }
    }
}

fn frequency_label(hz: f64) -> String {
    if hz >= 1000. {
        format!("{}k", (hz / 10.).round() / 100.)
    } else {
        format!("{}", (hz * 10.).round() / 10.)
    }
}

impl AudioWorkspaceView {
    pub(super) fn render_graphic_fader_bank(
        &self,
        ui: &Entity<EqUiLocalState>,
        pal: &WorkspacePalette,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Div {
        let drag = ui.read(cx).fader_drag;
        let mut fader = |target: Target| {
            let (id, label, original) = match target {
                Target::Preamp => (
                    format!("{}-fader-preamp", self.id),
                    "PREAMP".into(),
                    self.model.eq_preamp_db,
                ),
                Target::Band(i) => {
                    let b = &self.model.eq_bands[i];
                    (
                        format!("{}-fader-{i}", self.id),
                        frequency_label(b.frequency),
                        b.gain,
                    )
                }
            };
            let active = drag.filter(|d| d.target == target);
            let value = active.map_or(original, |d| d.value(original));
            let text = if value.abs() < 0.05 {
                "0.0".into()
            } else {
                format!("{value:+.1}")
            };
            let y = thumb_y(value, HEIGHT);
            let midpoint = HEIGHT / 2.;
            let preamp = self.actions.on_set_eq_preamp.clone();
            let update = self.actions.on_update_eq_band.clone();
            let band = match target {
                Target::Preamp => None,
                Target::Band(i) => Some((i, self.model.eq_bands[i].clone())),
            };
            let commit = move |next: f64, w: &mut Window, cx: &mut App| {
                if next == original {
                    return;
                }
                if let Some((i, band)) = &band {
                    if let Some(cb) = &update {
                        cb(
                            *i,
                            EqBandModel {
                                gain: next,
                                ..band.clone()
                            },
                            w,
                            cx,
                        );
                    }
                } else if let Some(cb) = &preamp {
                    cb(next, w, cx);
                }
            };
            let keys = commit.clone();
            let element_id = ElementId::Name(SharedString::from(id.clone()));
            let (bounds, dragging) = use_persistent_drag_state(&element_id, window, cx);
            let ui = ui.clone();
            let track = div()
                .id(element_id)
                .role(gpui::Role::Slider)
                .aria_label(label.clone())
                .aria_numeric_value(value)
                .aria_min_numeric_value(EQ_GAIN_MIN_DB)
                .aria_max_numeric_value(EQ_GAIN_MAX_DB)
                .aria_numeric_value_step(STEP)
                .tab_index(0)
                .on_key_down(move |ev, w, cx| {
                    let next = match ev.keystroke.key.as_str() {
                        "up" | "right" => stepped(original + STEP),
                        "down" | "left" => stepped(original - STEP),
                        "home" => EQ_GAIN_MIN_DB,
                        "end" => EQ_GAIN_MAX_DB,
                        _ => return,
                    };
                    cx.stop_propagation();
                    w.prevent_default();
                    keys(next, w, cx);
                })
                .relative()
                .w(px(32.))
                .h(px(HEIGHT))
                .flex_shrink_0()
                .rounded(px(6.))
                .cursor(gpui::CursorStyle::ResizeUpDown)
                .hover(|s| s.bg(pal.hover_bg))
                .focus_visible(|s| s.bg(pal.primary_soft))
                .child(
                    div()
                        .absolute()
                        .left(px(14.5))
                        .top(px(RADIUS))
                        .bottom(px(RADIUS))
                        .w(px(3.))
                        .rounded_full()
                        .bg(pal.fg.opacity(0.14)),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(8.))
                        .top(px(midpoint - 0.5))
                        .w(px(16.))
                        .h(px(1.))
                        .bg(pal.fg_muted),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(14.5))
                        .top(px(midpoint.min(y)))
                        .w(px(3.))
                        .h(px((y - midpoint).abs()))
                        .bg(pal.primary),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(y - RADIUS))
                        .left(px(16. - RADIUS))
                        .size(px(2. * RADIUS))
                        .rounded_full()
                        .bg(pal.primary)
                        .border_2()
                        .border_color(pal.card_bg),
                );
            let track = wire_track_drag(
                track,
                bounds,
                dragging,
                Rc::new(move |rect, pos, done, w, cx| {
                    let y = (pos.y - rect.origin.y).as_f32();
                    let height = rect.size.height.as_f32();
                    let next = ui.update(cx, |state, _| {
                        let drag = state
                            .fader_drag
                            .get_or_insert_with(|| Drag::begin(target, original, y, height));
                        drag.move_to(y, height, w.modifiers().shift);
                        let next = drag.value(original);
                        if done {
                            state.fader_drag = None;
                        }
                        next
                    });
                    if done {
                        commit(next, w, cx);
                    }
                    w.refresh();
                }),
            );
            div()
                .flex_1()
                .min_w(px(42.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .py(px(8.))
                .text_size(px(11.))
                .text_color(pal.fg_muted)
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if active.is_some() {
                            pal.primary
                        } else {
                            pal.fg
                        })
                        .child(text),
                )
                .child(
                    div()
                        .on_children_prepainted(move |b, _, cx| {
                            crate::audit::record(id.clone(), b, cx)
                        })
                        .child(track),
                )
                .child(label)
        };

        let row = div()
            .w_full()
            .pt(px(10.))
            .border_t_1()
            .border_color(pal.card_border)
            .flex()
            .items_start()
            .child(
                fader(Target::Preamp)
                    .flex_none()
                    .w(px(68.))
                    .border_r_1()
                    .border_color(pal.card_border),
            );
        let mut bands = div().flex_1().min_w_0().flex().flex_col();
        for (index, chunk) in self.model.eq_bands.chunks(16).enumerate() {
            let mut group = div().w_full().flex().flex_wrap();
            for i in 0..chunk.len() {
                group = group.child(fader(Target::Band(index * 16 + i)));
            }
            bands = bands.child(group);
        }
        row.child(bands)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumb_grab_preserves_offset_and_accumulates_fine_motion() {
        let y = thumb_y(-4.25, HEIGHT) + 5.;
        let mut drag = Drag::begin(Target::Preamp, -4.25, y, HEIGHT);
        assert_eq!(drag.value(-4.25), -4.25);
        for step in 1..=4 {
            drag.move_to(y + step as f32, HEIGHT, true);
        }
        assert_eq!(drag.value(-4.25), -4.4);
        drag.move_to(y - 31., HEIGHT, false);
        assert_eq!(drag.value(-4.25), 4.6);
    }

    #[test]
    fn track_click_and_outside_drag_use_the_same_scale_as_the_thumb() {
        let mut drag = Drag::begin(Target::Band(0), 0., thumb_y(-9., HEIGHT), HEIGHT);
        assert_eq!(drag.value(0.), -9.);
        for (y, db) in [(-10., 18.), (HEIGHT / 2., 0.), (HEIGHT + 10., -18.)] {
            drag.move_to(y, HEIGHT, false);
            assert_eq!(drag.value(0.), db);
        }
    }
}
