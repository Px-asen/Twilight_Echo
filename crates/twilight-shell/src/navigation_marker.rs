use std::{cell::Cell, rc::Rc, time::Instant};

use gpui::{prelude::*, *};

use super::shell_css;
use twilight_theme::native_style::Element as CssElement;
use twilight_ui::native_style_scope::{current, scope};

/// Measured after the real buttons lay out (including nested groups and scrolling).
pub(super) type RowBounds = Rc<Cell<Option<Bounds<Pixels>>>>;

#[derive(Default)]
struct Spring {
    key: Option<String>,
    child_delta: [f32; 4],
    target: [f32; 4],
    value: [f32; 4],
    velocity: [f32; 4],
    last: Option<Instant>,
}
impl Spring {
    fn group_target(&mut self, key: &str, header: [f32; 4], child: Option<[f32; 4]>, fraction: f32) -> [f32; 4] {
        // Collapsing immediately unmounts the buttons. Retain a local offset so
        // scrolling or another group moving above this one cannot displace the marker.
        if let Some(child) = child {
            self.child_delta = std::array::from_fn(|i| child[i] - header[i]);
        } else if self.key.as_deref() != Some(key) {
            self.child_delta = [0.; 4];
        }
        std::array::from_fn(|i| header[i] + self.child_delta[i] * fraction)
    }

    fn step(&mut self, key: &str, target: [f32; 4], animate: bool, now: Instant) -> bool {
        let changed_page = self.key.as_deref() != Some(key);
        let reset = self.key.is_none() || !animate || (!changed_page && target != self.target);
        if changed_page {
            self.key = Some(key.to_owned());
        }
        if reset {
            self.target = target;
            self.value = target;
            self.velocity = [0.; 4];
            self.last = None;
            return false;
        }
        if self.target != target {
            self.target = target;
            self.last.get_or_insert(now);
        }
        let Some(last) = self.last else { return false };
        let dt = now.duration_since(last).as_secs_f32().min(0.064);
        let decay = (-24. * dt).exp();
        let mut moving = false;
        for i in 0..4 {
            let d = self.value[i] - target[i];
            let t = self.velocity[i] + 24. * d;
            self.value[i] = target[i] + (d + t * dt) * decay;
            self.velocity[i] = (self.velocity[i] - 24. * t * dt) * decay;
            moving |= (self.value[i] - target[i]).abs() > 0.1 || self.velocity[i].abs() > 0.5;
        }
        self.last = moving.then_some(now);
        if !moving {
            self.value = target;
            self.velocity = [0.; 4];
        }
        moving
    }
}

#[derive(IntoElement)]
pub(super) struct NavigationMarker {
    pub row: RowBounds,
    pub group: Option<(RowBounds, f32)>,
    pub page: String,
    pub full_motion: bool,
    pub fill: Hsla,
    pub radius: f32,
    pub glass: Option<(twilight_ui::LiquidGlassBox, Hsla)>,
}
impl RenderOnce for NavigationMarker {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let parent = current(window, cx);
        let spring =
            window.use_keyed_state("navigation-marker-spring", cx, |_, _| Spring::default());
        canvas(
            move |origin, w, cx| {
                let local = |row: Bounds<Pixels>| {
                    let relative = row.origin - origin.origin;
                    [relative.x.as_f32(), relative.y.as_f32(), row.size.width.as_f32(), row.size.height.as_f32()]
                };
                let child = self.row.get().map(local);
                let group = self.group.as_ref().and_then(|(h, f)| Some((local(h.get()?), *f)));
                let target = if let Some((header, fraction)) = group {
                    spring.update(cx, |s, _| s.group_target(&self.page, header, child, fraction))
                } else if let Some(row) = child {
                    row
                } else {
                    spring.update(cx, |s, _| *s = Spring::default());
                    return None;
                };
                let full = self.full_motion && !w.last_input_was_keyboard() && w.is_visible();
                let (v, moving) = spring.update(cx, |s, _| {
                    let moving = s.step(&self.page, target, full, Instant::now());
                    (s.value, moving)
                });
                if moving {
                    w.request_animation_frame();
                }
                let rect = Bounds::new(
                    origin.origin + point(px(v[0]), px(v[1])),
                    size(px(v[2]), px(v[3])),
                );
                let semantic = CssElement::new("span", &["navigation-indicator"])
                    .attribute(shell_css::NAV, "")
                    .attribute("aria-hidden", "true")
                    .inline("width", &format!("{}px", v[2]))
                    .inline("height", &format!("{}px", v[3]))
                    .inline(
                        "border-radius",
                        "var(--te-navigation-motion-radius, var(--te-radius-global, 8px))",
                    );
                let mut surface = scope(
                    div()
                        .w(rect.size.width)
                        .h(rect.size.height)
                        .bg(self.fill)
                        .rounded(px(self.radius)),
                    semantic,
                )
                .generated_paint();
                if let Some(parent) = parent.clone() {
                    surface = surface.document(parent);
                }
                let mut surface = if let Some((lens, tint)) = self.glass {
                    let radius = rect.size.height * 0.5;
                    lens.corner_radius(radius)
                        .w(rect.size.width).h(rect.size.height)
                        .child(div().absolute().inset_0().bg(tint).rounded(radius))
                        .into_any_element()
                } else {
                    surface.into_any_element()
                };
                surface.prepaint_as_root(
                    rect.origin,
                    rect.size.map(AvailableSpace::Definite),
                    w,
                    cx,
                );
                if cx
                    .try_global::<twilight_ui::audit::NativeUiAudit>()
                    .is_some()
                {
                    let destination = Bounds::new(
                        origin.origin + point(px(target[0]), px(target[1])),
                        size(px(target[2]), px(target[3])),
                    );
                    twilight_ui::audit::record("navigation-marker".into(), vec![rect, destination], cx);
                }
                Some(surface)
            },
            |_, node, w, cx| {
                if let Some(mut node) = node {
                    node.paint(w, cx);
                }
            },
        )
        .absolute()
        .inset_0()
    }
}

#[cfg(test)]
mod tests {
    use super::{Instant, Spring};
    use std::time::Duration;

    #[test]
    fn selected_child_follows_its_group_even_after_unmount() {
        let mut spring = Spring::default();
        let header = [0., 100., 200., 40.];
        let child = [32., 220., 168., 36.];
        assert_eq!(spring.group_target("a", header, Some(child), 1.), child);
        spring.step("a", child, true, Instant::now());
        let shifted = [0., 80., 200., 40.];
        assert_eq!(spring.group_target("a", shifted, None, 0.5), [16., 140., 184., 38.]);
        assert_eq!(spring.group_target("a", shifted, None, 0.), shifted);
    }

    #[test]
    fn retarget_preserves_velocity_and_size_then_settles() {
        let t = Instant::now();
        let a = [0., 0., 200., 40.];
        let b = [15., 160., 185., 32.];
        let mut spring = Spring::default();
        assert!(!spring.step("a", a, true, t));
        assert!(spring.step("b", b, true, t));
        spring.step("b", b, true, t + Duration::from_millis(50));
        let mid = spring.value;
        assert!((mid[1] - 53.98).abs() < 0.1 && mid[2] < 200. && mid[3] > 32.);
        let speed = spring.velocity;
        spring.step("a", a, true, t + Duration::from_millis(50));
        assert_eq!(spring.value, mid);
        assert_eq!(spring.velocity, speed);
        for i in 1..80 {
            spring.step("a", a, true, t + Duration::from_millis(50 + i * 16));
        }
        assert_eq!(spring.value, a);
        assert!(spring.last.is_none());
    }
    #[test]
    fn disclosure_relayout_and_policy_changes_snap() {
        let mut spring = Spring::default();
        let t = Instant::now();
        let a = [0., 0., 180., 40.];
        let b = [5., 60., 160., 32.];
        spring.step("a", a, true, t);
        assert!(!spring.step("a", b, true, t));
        assert!(spring.step("b", a, true, t));
        assert!(!spring.step("b", a, false, t));
        assert_eq!(spring.value, a);
    }
}
