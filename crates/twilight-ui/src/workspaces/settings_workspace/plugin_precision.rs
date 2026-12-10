//! Native controls for the two precision fields of a plugin settings form.
use super::*;
use crate::{BohrSlider, EditableRangeValue};
use gpui::{AppContext, FontWeight, Role, SharedString};
use std::time::Instant;

#[derive(Clone)]
struct Lift {
    from: f32,
    to: f32,
    start: Instant,
    ms: f32,
}
impl Lift {
    fn at(&self) -> f32 {
        if self.ms <= 0. {
            return self.to;
        }
        let t = (self.start.elapsed().as_secs_f32() * 1000. / self.ms).min(1.);
        self.from + (self.to - self.from) * crate::presence_motion::bezier(t, 0.22, 1., 0.36, 1.)
    }
}

pub(super) fn row(
    f: &PluginSettingsField,
    owner: String,
    ctl: &PluginSettingsFormActions,
    busy: bool,
    tier: u32,
    pal: &WorkspacePalette,
    w: &mut Window,
    cx: &mut App,
) -> gpui::AnyElement {
    use gpui::prelude::*;
    let desktop = w.viewport_size().width > px(760.);
    let key = f.key.clone();
    let title = div()
        .flex()
        .gap(px(3.))
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(f.label.clone())
        .when(f.required, |d| {
            d.child(div().text_color(pal.danger).child("*"))
        });
    let label = div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .when(desktop, |d| d.w(px(220.)).flex_shrink_0())
        .child(title)
        .when(!f.description.is_empty(), |d| {
            d.child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(16.675))
                    .text_color(pal.fg_muted)
                    .child(f.description.clone()),
            )
        });
    let audit = format!("settings-precision-{owner}-{key}");
    let element = match f.kind {
        PluginFieldKind::Color => {
            let pick = ctl.on_pick_color.clone();
            let seed = f.value.clone();
            let ink = crate::parse_css_color(&seed).unwrap_or_else(|| gpui::black());
            let mark = format!("{audit}-color");
            let trigger = div()
                .on_children_prepainted({
                    let id = mark.clone();
                    move |b, _, cx| crate::audit::record(id.clone(), b, cx)
                })
                .id(SharedString::from(mark))
                .role(Role::Button)
                .aria_label(f.label.clone())
                .aria_disabled(busy)
                .w(px(40.))
                .h(px(32.))
                .flex_shrink_0()
                .rounded(px(6.))
                .border_1()
                .border_color(rgb(0xe5e7eb))
                .bg(pal.card_bg)
                .p(px(2.))
                .flex()
                .items_center()
                .justify_center()
                .when(!busy, |d| {
                    d.focusable()
                        .tab_stop(true)
                        .cursor_pointer()
                        .focus_visible(|s| s.border_color(pal.primary))
                        .on_click(move |_, w, cx| {
                            if let Some(p) = &pick {
                                p(owner.clone(), key.clone(), seed.clone(), w, cx)
                            }
                        })
                })
                .child(
                    div()
                        .w_full()
                        .h(px(21.))
                        .border_1()
                        .border_color(gpui::rgba(0x606060ff))
                        .bg(ink),
                );
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(trigger)
                .child(
                    div()
                        .font_family("Consolas")
                        .text_size(px(12.))
                        .text_color(pal.fg_muted)
                        .child(f.value.clone()),
                )
                .into_any_element()
        }
        PluginFieldKind::Range => {
            let value = f.value.parse::<f64>().unwrap_or(f.min);
            let (min, max, step) = (f.min, f.max, f.step);
            let emit = {
                let cb = ctl.on_change_field.clone();
                move |v: f64, w: &mut Window, c: &mut App| {
                    if let Some(cb) = &cb {
                        cb(owner.clone(), key.clone(), v.to_string(), w, c)
                    }
                }
            };
            let pointer = emit.clone();
            let keys = emit.clone();
            let tr = format!("{audit}-track");
            let ed = format!("{audit}-number");
            let slider = BohrSlider::new(format!("{tr}-control"), value, min, max)
                .form_range()
                .step(step)
                .disabled(busy)
                .on_change(move |v, _, w, cx| pointer(v, w, cx));
            let mut target = div()
                .on_children_prepainted({
                    let id = tr.clone();
                    move |b, _, cx| crate::audit::record(id.clone(), b, cx)
                })
                .id(SharedString::from(tr))
                .role(Role::Slider)
                .aria_label(f.label.clone())
                .aria_min_numeric_value(min)
                .aria_max_numeric_value(max)
                .aria_numeric_value(value)
                .aria_numeric_value_step(step)
                .aria_disabled(busy)
                .flex_1()
                .min_w_0()
                .child(slider);
            if !busy {
                target = target
                    .focusable()
                    .tab_stop(true)
                    .on_key_down(move |e, w, c| {
                        let n = match e.keystroke.key.as_str() {
                            "left" | "down" => value - step,
                            "right" | "up" => value + step,
                            "home" => min,
                            "end" => max,
                            "pageup" => value + ((max - min) * 0.1).max(step),
                            "pagedown" => value - ((max - min) * 0.1).max(step),
                            _ => return,
                        };
                        keys(
                            crate::controls::normalize_range_value(n, min, max, step),
                            w,
                            c,
                        );
                        c.stop_propagation();
                    });
            }
            let num = div()
                .on_children_prepainted({
                    let name = ed.clone();
                    move |b, _, cx| crate::audit::record(name.clone(), b, cx)
                })
                .flex_shrink_0()
                .child(
                    EditableRangeValue::new(ed, value, min, max)
                        .step(step)
                        .suffix(f.unit.clone())
                        .disabled(busy)
                        .on_change(emit),
                );
            let lift = w.use_keyed_state(format!("{audit}-lift"), cx, |_, _| Lift {
                from: 0.,
                to: 0.,
                start: Instant::now(),
                ms: 0.,
            });
            let l = lift.read(cx);
            let y = if tier > 120 { l.at() } else { 0. };
            if l.ms > 0. && l.start.elapsed().as_secs_f32() * 1000. < l.ms && w.is_visible() {
                w.request_animation_frame();
            }
            let active = crate::ActiveThemeState::for_window(w, cx);
            let dark = active.is_some_and(|t| t.palette.is_dark);
            let css = |key: &str| {
                active
                    .and_then(|t| t.runtime.css_variables.get(key))
                    .and_then(|s| crate::parse_css_color(s))
            };
            let bg = if dark {
                css("--te-settings-control-bg").unwrap_or(pal.hover_bg)
            } else {
                rgb(0xf9fafb).into()
            };
            let border = if dark {
                css("--te-card-border").unwrap_or(pal.card_border)
            } else {
                rgb(0xe5e7eb).into()
            };
            let ms = active
                .and_then(|t| t.runtime.css_variables.get("--te-motion-hover"))
                .and_then(|s| s.trim().strip_suffix("ms")?.parse::<f32>().ok())
                .unwrap_or(140.);
            div()
                .id(SharedString::from(audit))
                .relative()
                .top(px(-y))
                .h(px(32.))
                .px(px(12.))
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(8.))
                .border_1()
                .border_color(border)
                .bg(bg)
                .in_focus(|s| s.bg(pal.card_bg).border_color(pal.primary))
                .on_hover(move |over, w, c| {
                    lift.update(c, |l, _| {
                        let from = l.at();
                        *l = Lift {
                            from,
                            to: if *over && tier > 120 { 1. } else { 0. },
                            start: Instant::now(),
                            ms: if tier > 120 { ms } else { 0. },
                        };
                    });
                    w.refresh();
                })
                .child(target)
                .child(num)
                .into_any_element()
        }
        _ => unreachable!(),
    };
    let row = if desktop {
        div().flex().items_center().gap(px(16.))
    } else {
        div().flex().flex_col().gap(px(7.))
    };
    row.child(label)
        .child(
            div()
                .min_w_0()
                .when(desktop, |d| d.flex_1())
                .when(!desktop, |d| d.w_full())
                .child(element),
        )
        .into_any_element()
}
