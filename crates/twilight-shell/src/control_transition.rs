//! CSS timing and interrupted color/opacity transitions shared by shell controls.
use gpui::{prelude::*, *};
use std::time::Instant;
use twilight_theme::native_style::ComputedStyle;
use twilight_ui::CubicBezier;

pub use twilight_ui::control_clock::{Timing, Tween, policy, set_policy};
fn list(value: &str) -> Vec<&str> {
    let mut result = Vec::new();
    let (mut start, mut depth) = (0, 0);
    for (at, ch) in value.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                result.push(value[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    result.push(value[start..].trim());
    result
}
fn seconds(value: &str) -> Option<f32> {
    value
        .strip_suffix("ms")
        .and_then(|s| s.parse::<f32>().ok())
        .map(|n| n / 1000.)
        .or_else(|| value.strip_suffix('s').and_then(|s| s.parse().ok()))
}
pub(crate) fn timing(style: &ComputedStyle, name: &str) -> Timing {
    let properties = list(
        style
            .properties
            .get("transition-property")
            .map(String::as_str)
            .unwrap_or("all"),
    );
    let get = |key: &str, index: usize| {
        style
            .properties
            .get(key)
            .map(|v| list(v))
            .and_then(|v| v.get(index % v.len()).copied())
    };
    let mut result = Timing::default();
    for (index, property) in properties.iter().enumerate() {
        if *property == "all"
            || *property == name
            || (*property == "background" && name == "background-color")
        {
            result = Timing {
                duration: get("transition-duration", index)
                    .and_then(seconds)
                    .unwrap_or(0.)
                    .max(0.),
                delay: get("transition-delay", index)
                    .and_then(seconds)
                    .unwrap_or(0.),
                curve: get("transition-timing-function", index)
                    .map(twilight_ui::parse_css_easing)
                    .unwrap_or(Timing::default().curve),
            };
        }
    }
    result
}

pub(crate) fn color_mix(a: Rgba, b: Rgba, p: f32) -> Rgba {
    if p <= 0. {
        return a;
    }
    if p >= 1. {
        return b;
    }
    let lab = |c: Rgba| {
        let linear = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        let (r, g, b) = (linear(c.r), linear(c.g), linear(c.b));
        let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
        let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
        let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
        [
            0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
            1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
            0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
        ]
    };
    let aa = lab(a);
    let bb = lab(b);
    let alpha = a.a + (b.a - a.a) * p;
    let [ll, aa, bb] = std::array::from_fn(|i| {
        if alpha > 0. {
            (aa[i] * a.a + (bb[i] * b.a - aa[i] * a.a) * p) / alpha
        } else {
            0.
        }
    });
    let l = (ll + 0.3963377774 * aa + 0.2158037573 * bb).powi(3);
    let m = (ll - 0.1055613458 * aa - 0.0638541728 * bb).powi(3);
    let s = (ll - 0.0894841775 * aa - 1.2914855480 * bb).powi(3);
    let srgb = |v: f32| {
        if v <= 0.0031308 {
            12.92 * v
        } else {
            1.055 * v.powf(1. / 2.4) - 0.055
        }
    };
    Rgba {
        r: srgb(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s).clamp(0., 1.),
        g: srgb(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s).clamp(0., 1.),
        b: srgb(-0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s).clamp(0., 1.),
        a: alpha,
    }
}
#[derive(Clone, Copy, PartialEq)]
struct CssInk {
    value: Rgba,
    legacy: bool,
}
impl CssInk {
    fn new(value: Rgba, css: Option<&String>) -> Self {
        // Native fallback colors are encoded sRGB, as are legacy CSS hex/rgb declarations.
        let legacy = css.is_none_or(|s| {
            let s = s.trim();
            s.starts_with('#') || s.starts_with("rgb(") || s.starts_with("rgba(")
        });
        Self { value, legacy }
    }
    fn mix(self, other: Self, t: f32) -> Self {
        if t <= 0. {
            return self;
        }
        if t >= 1. {
            return other;
        }
        let legacy = self.legacy && other.legacy;
        let (a, b) = (self.value, other.value);
        let value = if legacy {
            // Interpolate encoded channel values, premultiplied by opacity; do not
            // convert to linear-light channels before mixing a legacy CSS transition.
            let alpha = a.a + (b.a - a.a) * t;
            let channel = |x: f32, y: f32| {
                if alpha > 0. {
                    (x * a.a * (1. - t) + y * b.a * t) / alpha
                } else {
                    0.
                }
            };
            Rgba {
                r: channel(a.r, b.r),
                g: channel(a.g, b.g),
                b: channel(a.b, b.b),
                a: alpha,
            }
        } else {
            color_mix(a, b, t)
        };
        Self { value, legacy }
    }
}
struct Motion {
    background: Tween<CssInk>,
    color: Tween<CssInk>,
    opacity: Tween<f32>,
}

pub(crate) fn animation_enabled(w: &Window, cx: &App) -> bool {
    policy(w, cx) > 120
}

pub(crate) fn resolve<E: Styled>(
    mut element: E,
    style: Option<&ComputedStyle>,
    owner: &str,
    id: &str,
    w: &mut Window,
    cx: &mut App,
) -> E {
    let Some(style) = style else { return element };
    let background = element
        .style()
        .background
        .as_ref()
        .and_then(|f| f.color())
        .and_then(|f| f.as_solid());
    let color = element.style().text.color.unwrap_or(w.text_style().color);
    let opacity = element.style().opacity.unwrap_or(1.);
    let colors = [
        CssInk::new(
            background.unwrap_or_else(Hsla::transparent_black).into(),
            style.properties.get("background-color"),
        ),
        CssInk::new(color.into(), style.properties.get("color")),
    ];
    let tick = cx.try_global::<twilight_ui::audit::NativeUiAudit>()
        .and_then(|a|a.values.get("control-transition-clock-ms"))
        .and_then(|s|s.parse::<u64>().ok());
    let now = if let Some(tick) = tick {
        let epoch = w.use_keyed_state("control-transition-clock-epoch", cx, |_, _|Instant::now());
        *epoch.read(cx) + std::time::Duration::from_millis(tick)
    } else { Instant::now() };
    let motion = w.use_keyed_state(format!("{owner}-transition-{id}"), cx, |_, _| Motion {
        background: Tween::new(colors[0], now),
        color: Tween::new(colors[1], now),
        opacity: Tween::new(opacity, now),
    });
    let tier = policy(w, cx);
    let setting = |name| {
        match tier {
            0 => Timing::default(),
            120 => Timing { duration: 0.12, delay: 0., curve: CubicBezier{x1:0.22,y1:1.,x2:0.36,y2:1.} },
            _ => timing(style, name),
        }
    };
    // Resizing rebuilds even stationary controls. Only parse the transition
    // lists if a target changed, a transition is live, or the audit needs them.
    let state = motion.read(cx);
    let (bg, ink, alpha, moving) = if state.background.is_settled_at(colors[0], now)
        && state.color.is_settled_at(colors[1], now)
        && state.opacity.is_settled_at(opacity, now)
    {
        (colors[0].value, colors[1].value, opacity, false)
    } else {
        motion.update(cx, |state, _| {
            let (bg, a) = state.background
                .sample(colors[0], setting("background-color"), now, CssInk::mix);
            let (ink, b) = state.color
                .sample(colors[1], setting("color"), now, CssInk::mix);
            let (alpha, c) = state.opacity
                .sample(opacity, setting("opacity"), now, |a, b, p| a + (b - a) * p);
            (bg.value, ink.value, alpha, a || b || c)
        })
    };
    if moving {
        w.request_animation_frame();
    }
    if background.is_some() {
        element = element.bg(Hsla::from(bg));
    }
    element = element.text_color(Hsla::from(ink)).opacity(alpha);
    if cx
        .try_global::<twilight_ui::audit::NativeUiAudit>()
        .is_some()
    {
        let audit = cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
        audit.values.insert(format!("window:{:?}:{owner}-transition-{id}",w.window_handle().window_id()),serde_json::json!({"background":bg,"color":ink,"opacity":alpha,"moving":moving,"backgroundDuration":setting("background-color").duration,"colorDuration":setting("color").duration,"opacityDuration":setting("opacity").duration}).to_string());
    }
    element
}

#[cfg(test)]
mod tests {
    use super::*;
    #[core::prelude::v1::test]
    fn authored_transition_colors_keep_encoded_srgb_premultiplied_and_modern_spaces_distinct() {
        let ink = |c: u32, css: &str| CssInk::new(gpui::rgba(c), Some(&css.to_string()));
        let from = ink(0x245b70ff, "#245b70");
        let to = ink(0xd29140ff, "rgb(210,145,64)");
        assert_eq!(
            serde_json::to_value(from.mix(to, 0.5).value).unwrap(),
            "#7b7658ff"
        );
        let to_modern = ink(0xd29140ff, "color(srgb .82 .57 .25)");
        assert_eq!(
            from.mix(to_modern, 0.5).value,
            color_mix(from.value, to.value, 0.5)
        );
        let transparent_red = ink(0xff000000, "#ff000000");
        let blue = ink(0x0000ffff, "#00f");
        assert_eq!(
            serde_json::to_value(transparent_red.mix(blue, 0.5).value).unwrap(),
            "#0000ff80"
        );
    }
}
