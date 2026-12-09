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
    target: [f32; 4],
    value: [f32; 4],
    velocity: [f32; 4],
    last: Option<Instant>,
}
impl Spring {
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
    pub page: String,
    pub full_motion: bool,
    pub fill: Hsla,
    pub radius: f32,
}
impl RenderOnce for NavigationMarker {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let parent = current(window, cx);
        let spring =
            window.use_keyed_state("navigation-marker-spring", cx, |_, _| Spring::default());
        canvas(
            move |origin, w, cx| {
                let Some(row) = self.row.get() else {
                    spring.update(cx, |s, _| *s = Spring::default());
                    return None;
                };
                let relative = row.origin - origin.origin;
                let target = [
                    relative.x.as_f32(),
                    relative.y.as_f32(),
                    row.size.width.as_f32(),
                    row.size.height.as_f32(),
                ];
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
                let mut surface = surface.into_any_element();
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
                    twilight_ui::audit::record("navigation-marker".into(), vec![rect, row], cx);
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
