//! Titlebar color and opacity transitions use the source's per-property timing.
use gpui::{prelude::*, *};
use std::time::Instant;
use twilight_theme::native_style::ComputedStyle;
use twilight_ui::CubicBezier;

use crate::control_transition::{self, Timing, Tween, animation_enabled, timing};
#[cfg(test)] use crate::control_transition::color_mix;

pub(super) fn resolve_scale(
    style: Option<&ComputedStyle>,
    id: &str,
    w: &mut Window,
    cx: &mut App,
) -> f32 {
    let Some(style) = style else {
        return 1.;
    };
    let target = style
        .properties
        .get("transform")
        .and_then(|s| {
            s.strip_prefix("scale(")?
                .strip_suffix(')')?
                .parse::<f32>()
                .ok()
        })
        .unwrap_or(1.);
    let now = Instant::now();
    let state = w.use_keyed_state(format!("titlebar-scale-{id}"), cx, |_, _| {
        Tween::new(target, now)
    });
    let setting = if animation_enabled(w, cx) {
        timing(style, "transform")
    } else {
        Timing::default()
    };
    let (scale, moving) = state.update(cx, |state, _| {
        state.sample(target, setting, now, |a, b, p| a + (b - a) * p)
    });
    if moving {
        w.request_animation_frame();
    }
    if cx
        .try_global::<twilight_ui::audit::NativeUiAudit>()
        .is_some()
    {
        let audit = cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
        audit.values.insert(format!("window:{:?}:titlebar-scale-{id}",w.window_handle().window_id()),serde_json::json!({"scale":scale,"target":target,"moving":moving,"duration":setting.duration}).to_string());
    }
    scale
}

pub(super) struct Scaled {
    pub child: AnyElement,
    pub scale: std::rc::Rc<std::cell::Cell<f32>>,
}

struct DotMotion {
    opacity: Tween<f32>,
    scale: Tween<f32>,
    payload: (bool, Hsla),
}
#[derive(IntoElement)]
pub(super) struct NotificationDot {
    pub payload: Option<(bool, Hsla)>,
    pub ink: Hsla,
}
impl RenderOnce for NotificationDot {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let visible = self.payload.is_some();
        let initial = self.payload.unwrap_or((false, self.ink));
        let state = w.use_keyed_state("titlebar-notification-dot-motion", cx, |_, _| DotMotion {
            opacity: Tween::new(
                if visible {
                    if initial.0 { 0.55 } else { 1. }
                } else {
                    0.
                },
                now,
            ),
            scale: Tween::new(if visible { 1. } else { 0. }, now),
            payload: initial,
        });
        let (busy, color) = self.payload.unwrap_or(state.read(cx).payload);
        let mut classes = vec![
            "notification-dot",
            if visible {
                "notification-dot-enter-active"
            } else {
                "notification-dot-leave-active"
            },
        ];
        if busy {
            classes.push("notification-dot--busy");
        }
        let node = super::css::semantic("span", &classes);
        let computed =
            twilight_ui::native_style_scope::current(w, cx).map(|c| c.compute_shared(node.clone()));
        let setting = |property| {
            if animation_enabled(w, cx) {
                computed
                    .as_ref()
                    .map(|s| timing(s, property))
                    .unwrap_or_default()
            } else {
                Timing::default()
            }
        };
        let opacity_timing = setting("opacity");
        let scale_timing = setting("transform");
        let target_opacity = if visible {
            computed
                .as_ref()
                .and_then(|s| s.properties.get("opacity"))
                .and_then(|v| v.parse().ok())
                .unwrap_or(if busy { 0.55 } else { 1. })
        } else {
            0.
        };
        let (opacity, scale, moving) = state.update(cx, |s, _| {
            if let Some(payload) = self.payload {
                s.payload = payload;
            }
            let (opacity, a) = s
                .opacity
                .sample(target_opacity, opacity_timing, now, |a, b, p| {
                    a + (b - a) * p
                });
            let (scale, b) = s.scale.sample(
                if visible { 1. } else { 0. },
                scale_timing,
                now,
                |a, b, p| a + (b - a) * p,
            );
            (opacity, scale, a || b)
        });
        if moving {
            w.request_animation_frame();
        }
        if cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
        {
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(format!("window:{:?}:titlebar-notification-dot-motion",w.window_handle().window_id()),serde_json::json!({"visible":visible,"busy":busy,"opacity":opacity,"scale":scale,"moving":moving,"opacityDuration":opacity_timing.duration,"scaleDuration":scale_timing.duration}).to_string());
        }
        let dot = twilight_ui::native_style_scope::scope(
            div()
                .absolute()
                .top(px(super::TITLEBAR_NOTIFICATION_DOT_TOP_PX))
                .right(px(super::TITLEBAR_NOTIFICATION_DOT_RIGHT_PX))
                .size(px(super::TITLEBAR_NOTIFICATION_DOT_SIZE_PX))
                .rounded_full()
                .bg(if busy { self.ink } else { color }),
            node,
        )
        .generated_paint()
        .resolve_style(move |element, _, _, _| element.opacity(opacity));
        Scaled {
            child: dot.into_any_element(),
            scale: std::rc::Rc::new(std::cell::Cell::new(scale)),
        }
        .into_any_element()
    }
}
impl Element for Scaled {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(w, cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(w, cx);
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        let scale = self.scale.get();
        if scale > 0. {
            w.paint_transformed_layer(bounds.center(), scale, point(px(0.), px(0.)), |w| {
                self.child.paint(w, cx)
            });
        }
    }
}

pub(super) fn resolve<E: Styled>(element:E, style:Option<&ComputedStyle>, id:&str, w:&mut Window, cx:&mut App)->E {
    control_transition::resolve(element,style,"titlebar",id,w,cx)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[core::prelude::v1::test]
    fn titlebar_motion_reads_original_liquid_window_and_notice_transition_rules() {
        use twilight_theme::native_style::{
            Element as Node, ElementTree, NativeStylesheet, PseudoElement,
        };
        let sheet = NativeStylesheet::parse("").unwrap();
        let mut tree = ElementTree::default();
        let mut root = Node::new("html", &[]);
        root.inline
            .insert("--te-ease-soft".into(), "cubic-bezier(.22,1,.36,1)".into());
        let html = tree.push(root, None);
        let bar = tree.push(
            Node::new("div", &["title-bar", "title-bar-liquid"])
                .attribute("data-v-te-title-bar", ""),
            Some(html),
        );
        let mut control =
            Node::new("button", &["control-btn", "minimize"]).attribute("data-v-te-title-bar", "");
        control.state.active = true;
        let control = tree.push(control, Some(bar));
        let style = sheet.compute(&tree, control, &Default::default());
        assert_eq!(timing(&style, "transform").duration, 0.09);
        assert!(style.properties["transform"].contains(".94"));
        assert_eq!(
            style.properties["opacity"].parse::<f32>().unwrap(), 0.8,
            "base.css press feedback also applies to window controls"
        );
        let after = tree.push(Node::pseudo(PseudoElement::After), Some(control));
        let style = sheet.compute(&tree, after, &Default::default());
        assert_eq!(style.properties["opacity"], "1");
        assert_eq!(timing(&style, "opacity").duration, 0.16);
        tree.nodes[control].state.active = false;
        assert_eq!(
            timing(
                &sheet.compute(&tree, control, &Default::default()),
                "transform"
            )
            .duration,
            0.24
        );
        let dot = tree.push(
            Node::new(
                "span",
                &["notification-dot", "notification-dot-enter-active"],
            )
            .attribute("data-v-te-title-bar", ""),
            Some(control),
        );
        let style = sheet.compute(&tree, dot, &Default::default());
        assert_eq!(timing(&style, "opacity").duration, 0.18);
        assert_eq!(timing(&style, "transform").duration, 0.24);
        tree.nodes[control].state.disabled = true;
        let style = sheet.compute(&tree, control, &Default::default());
        assert_eq!(style.properties["opacity"], ".52");
    }
    #[core::prelude::v1::test]
    fn titlebar_motion_uses_matching_css_property_time_and_reduced_duration() {
        let sheet=twilight_theme::native_style::NativeStylesheet::parse(".control{transition:background-color 160ms ease-out,color 300ms ease,opacity 100ms linear}.control.fast{transition-duration:0s}").unwrap();
        let mut tree = twilight_theme::native_style::ElementTree::default();
        let node = tree.push(
            twilight_theme::native_style::Element::new("button", &["control"]),
            None,
        );
        let style = sheet.compute(&tree, node, &Default::default());
        assert_eq!(timing(&style, "background-color").duration, 0.16);
        assert_eq!(timing(&style, "color").duration, 0.3);
        assert_eq!(timing(&style, "opacity").duration, 0.1);
        tree.nodes[node].classes.push("fast".into());
        let style = sheet.compute(&tree, node, &Default::default());
        assert_eq!(timing(&style, "color").duration, 0.);
    }
    #[core::prelude::v1::test]
    fn titlebar_motion_interruption_preserves_presented_value_and_transparent_color() {
        let start = Instant::now();
        let a = Rgba {
            r: 1.,
            g: 0.,
            b: 0.,
            a: 0.,
        };
        let b = Rgba {
            r: 0.,
            g: 0.,
            b: 1.,
            a: 1.,
        };
        let t = Timing {
            duration: 0.16,
            curve: CubicBezier {
                x1: 0.,
                y1: 0.,
                x2: 1.,
                y2: 1.,
            },
            ..Default::default()
        };
        let mut tween = Tween::new(a, start);
        tween.sample(b, t, start, color_mix);
        let at = start + std::time::Duration::from_millis(80);
        let (value, moving) = tween.sample(b, t, at, color_mix);
        assert!(moving);
        assert!((value.a - 0.5).abs() < 0.01);
        assert!(value.b > 0.99 && value.r < 0.01);
        let (reverse, _) = tween.sample(a, t, at, color_mix);
        assert_eq!(reverse, value);
        let (end, moving) =
            tween.sample(a, t, at + std::time::Duration::from_millis(100), color_mix);
        assert_eq!(end, a);
        assert!(!moving);
    }
}
