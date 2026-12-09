//! Progressive SVG strokes in the original 52-unit checkmark coordinate system.
use super::motion::Styles;
use gpui::{prelude::*, *};
use twilight_ui::{ActiveThemeState, BohrPalette};
fn stroke(
    points: &[[f32; 2]],
    mut length: f32,
    weight: f32,
    b: Bounds<Pixels>,
    ink: Hsla,
    w: &mut Window,
) {
    if length <= 0. {
        return;
    }
    let scale = 62. / 52.;
    let to_screen =
        |p: [f32; 2]| b.center() + point(px((p[0] - 26.) * scale), px((p[1] - 26.) * scale));
    let radius = px(weight * scale / 2.);
    let mut path = PathBuilder::stroke(radius * 2.);
    let start = to_screen(points[0]);
    path.move_to(start);
    let mut last = start;
    let mut joins = vec![start];
    for pair in points.windows(2) {
        let [a, z] = pair else { unreachable!() };
        let dx = z[0] - a[0];
        let dy = z[1] - a[1];
        let d = dx.hypot(dy);
        if d <= 0. {
            continue;
        }
        let t = (length / d).clamp(0., 1.);
        last = to_screen([a[0] + dx * t, a[1] + dy * t]);
        path.line_to(last);
        length -= d;
        if length <= 0. {
            break;
        }
        if points.len() == 3 {
            joins.push(last)
        }
    }
    if let Ok(path) = path.build() {
        w.paint_path(path, ink);
    }
    joins.push(last);
    for p in joins {
        w.paint_quad(
            fill(
                Bounds::new(p - point(radius, radius), size(radius * 2., radius * 2.)),
                ink,
            )
            .corner_radii(radius),
        );
    }
}
pub(super) fn badge(
    styles: &Styles,
    tier: u32,
    p: &BohrPalette,
    w: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let burst = styles.success(0, "account-success-burst", tier, w, cx);
    let circle = styles
        .success(1, "account-success-circle", tier, w, cx)
        .stroke_offset
        .unwrap_or(152.);
    let tick = styles
        .success(2, "account-success-tick", tier, w, cx)
        .stroke_offset
        .unwrap_or(36.);
    let scale = burst.transform.map_or(1., |v| v[2]);
    let alpha = burst.opacity.unwrap_or(1.);
    let bg = p.primary.opacity(0.1);
    let theme = ActiveThemeState::for_window(w, cx).unwrap_or_else(|| ActiveThemeState::global(cx));
    let ink = theme.runtime.css_variables.get("--te-success-soft-fg")
        .and_then(|s| twilight_ui::parse_css_color(s))
        .or_else(|| theme.tokens.color_opt("--te-success-soft-fg")).unwrap_or_else(|| {
        // This token lives in the base stylesheet, not every saved theme.
        let dark = theme.tone == twilight_theme::ThemeTone::Dark;
        rgba(if dark { 0x5ee3b4ff } else { 0x16a34aff }).into()
    });
    canvas(|_,_,_|(),move|b,_,w,cx|{
   let diameter=px(92.*scale);w.paint_quad(fill(Bounds::new(b.center()-point(diameter/2.,diameter/2.),size(diameter,diameter)),bg.opacity(alpha)).corner_radii(diameter/2.));
   let pts=(0..=120).map(|n|{let(s,c)=(n as f32*std::f32::consts::TAU/120.).sin_cos();[26.+24.*c,26.+24.*s]}).collect::<Vec<_>>();
   stroke(&pts,152.-circle,2.4,b,ink,w);stroke(&[[15.,27.],[22.,34.],[37.,18.]],36.-tick,3.4,b,ink,w);
   if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(){cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("account-success-pose".into(),serde_json::json!({"scale":scale,"alpha":alpha,"circle":circle,"tick":tick,"center":[b.center().x.as_f32(),b.center().y.as_f32()]}).to_string());}
 }).size(px(92.)).flex_shrink_0()
}
