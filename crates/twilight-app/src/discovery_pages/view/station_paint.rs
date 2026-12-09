//! Chromium transitions between a modern color-mix() and a theme color in
//! premultiplied OKLab. Opaque, legacy text colors interpolate in sRGB.
use crate::streaming_components::css;
use gpui::{BoxShadow, Hsla, Rgba, point, px};
use twilight_theme::native_style::Color;
use twilight_ui::native_style_scope::StyleContext;
#[derive(Clone)]
pub(super) struct End {
    bg: Hsla,
    fg: Hsla,
    border: Hsla,
    shadow: Vec<BoxShadow>,
}
#[derive(Clone)]
pub(super) struct Paint(pub [End; 2]);
fn color(v: Option<Color>, fallback: Hsla) -> Hsla {
    match v {
        Some(Color::Rgba([r, g, b, a])) => gpui::rgba(u32::from_be_bytes([r, g, b, a])).into(),
        _ => fallback,
    }
}
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn lab(c: Rgba) -> [f32; 3] {
    let f = |x: f32| {
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (f(c.r), f(c.g), f(c.b));
    let (l, m, s) = (
        (0.41222147 * r + 0.53633255 * g + 0.051445995 * b).cbrt(),
        (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt(),
        (0.08830246 * r + 0.28171884 * g + 0.6299787 * b).cbrt(),
    );
    [
        0.21045426 * l + 0.7936178 * m - 0.004072047 * s,
        1.9779985 * l - 2.4285922 * m + 0.4505937 * s,
        0.025904037 * l + 0.78277177 * m - 0.80867577 * s,
    ]
}
fn unlab(v: [f32; 3], a: f32) -> Rgba {
    let [x, y, z] = v;
    let l = (x + 0.39633778 * y + 0.21580376 * z).powi(3);
    let m = (x - 0.10556135 * y - 0.06385417 * z).powi(3);
    let s = (x - 0.08948418 * y - 1.2914855 * z).powi(3);
    let f = |n: f32| {
        if n <= 0.0031308 {
            12.92 * n
        } else {
            1.055 * n.powf(1. / 2.4) - 0.055
        }
        .clamp(0., 1.)
    };
    Rgba {
        r: f(4.0767417 * l - 3.3077116 * m + 0.23096994 * s),
        g: f(-1.268438 * l + 2.6097574 * m - 0.3413194 * s),
        b: f(-0.004196086 * l - 0.7034186 * m + 1.7076147 * s),
        a,
    }
}
fn mixed(left: Hsla, right: Hsla, t: f32, modern: bool) -> Hsla {
    let a = left.to_rgb();
    let b = right.to_rgb();
    let alpha = lerp(a.a, b.a, t);
    let fraction = if alpha > 0. { b.a * t / alpha } else { t };
    if modern {
        let p = lab(a);
        let q = lab(b);
        unlab(std::array::from_fn(|i| lerp(p[i], q[i], fraction)), alpha).into()
    } else {
        Rgba {
            r: lerp(a.r, b.r, fraction),
            g: lerp(a.g, b.g, fraction),
            b: lerp(a.b, b.b, fraction),
            a: alpha,
        }
        .into()
    }
}
impl Paint {
    pub(super) fn resolve(
        doc: &StyleContext,
        origin: &twilight_theme::native_style::Element,
        paper: Hsla,
        ink: Hsla,
    ) -> Self {
        let c = "data-v-te-streaming-home";
        Self([false, true].map(|on| {
            let mut sem = origin.clone();
            sem.state.hover = on;
            let ctx = doc.descendant(sem);
            let card = ctx.current_style();
            let arrow = ctx
                .descendant(css::semantic(c, "span", &["duo-arrow"]))
                .current_style();
            let p = arrow.generated_paint_patch();
            let cp = card.generated_paint_patch();
            End {
                bg: color(p.background, if on { ink } else { paper.opacity(0.72) }),
                fg: color(p.color, if on { paper } else { ink }),
                border: color(
                    cp.border_colors[0],
                    ink.opacity(if on { 0.16 } else { 0.08 }),
                ),
                shadow: card
                    .properties
                    .get("box-shadow")
                    .map(|s| twilight_ui::parse_css_shadows(s))
                    .unwrap_or_default(),
            }
        }))
    }
    pub(super) fn arrow(&self, t: f32) -> (Hsla, Hsla) {
        (
            mixed(self.0[0].bg, self.0[1].bg, t, true),
            mixed(self.0[0].fg, self.0[1].fg, t, false),
        )
    }
    pub(super) fn border(&self, t: f32) -> Hsla {
        mixed(self.0[0].border, self.0[1].border, t, true)
    }
    pub(super) fn shadows(&self, t: f32) -> Option<Vec<BoxShadow>> {
        let (a, b) = (&self.0[0].shadow, &self.0[1].shadow);
        if a.len() != b.len() || a.iter().zip(b).any(|(x, y)| x.inset != y.inset) {
            return None;
        }
        let f = |a: gpui::Pixels, b: gpui::Pixels| px(lerp(a.as_f32(), b.as_f32(), t));
        Some(
            a.iter()
                .zip(b)
                .map(|(x, y)| BoxShadow {
                    inset: x.inset,
                    offset: point(f(x.offset.x, y.offset.x), f(x.offset.y, y.offset.y)),
                    blur_radius: f(x.blur_radius, y.blur_radius),
                    spread_radius: f(x.spread_radius, y.spread_radius),
                    color: mixed(x.color, y.color, t, true),
                })
                .collect(),
        )
    }
}
