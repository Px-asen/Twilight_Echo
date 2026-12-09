//! A static glyph mask per step. Moving the number reuses the texture and
//! independently animates its ink; the "/ 06" total stays pinned to the baseline.
use super::*;
use std::time::Instant;
use twilight_ui::CubicBezier;
use twilight_ui::lyric_text::{Bitmap, step_digits};
/// A fixed instant supplied only by the isolated equal-phase capture.
pub struct NumberCaptureTime(pub Instant);
impl gpui::Global for NumberCaptureTime {}
type Face = (Bitmap, Bitmap, f32);
#[derive(Default)]
struct Numbers {
    palette: Option<(String, u32, u32, Hsla)>,
    faces: Vec<(usize, Face)>,
    session: u64,
    target: Option<usize>,
    old: Option<(usize, f32, f32)>,
    start: Option<Instant>,
    previous: [f32; 2],
}
pub(super) fn render(
    m: &Model,
    index: usize,
    total: usize,
    enabled: bool,
    ink: Hsla,
    w: &mut Window,
    cx: &mut App,
) -> gpui::Div {
    let width = w.viewport_size().width.as_f32();
    let em = (width * 0.16).clamp(96., 200.);
    let small = (width * 0.02).clamp(16., 24.);
    let active = cx.global::<ActiveThemeState>();
    let family = active
        .runtime
        .css_variables
        .get("--te-font-display")
        .and_then(|s| s.split(',').next())
        .map(|s| s.trim().trim_matches(['\'', '"']))
        .filter(|v| !v.starts_with("var(") && !v.is_empty())
        .unwrap_or("Inter")
        .to_owned();
    let vars = &active.runtime.css_variables;
    let duration = |k: &str, d: f32| {
        vars.get(k)
            .and_then(|v| v.trim().strip_suffix("ms")?.parse().ok())
            .unwrap_or(d)
    };
    let curve = |k: &str, v: [f32; 4]| {
        vars.get(k)
            .map(|v| twilight_ui::theme_cx::parse_css_easing(v))
            .unwrap_or(CubicBezier {
                x1: v[0],
                y1: v[1],
                x2: v[2],
                y2: v[3],
            })
    };
    let (exit, enter) = (
        duration("--te-motion-hover", 160.),
        duration("--te-motion-settle", 500.),
    );
    let ease = CubicBezier {
        x1: 0.25,
        y1: 0.1,
        x2: 0.25,
        y2: 1.,
    };
    let e_out = curve("--te-ease-enter", [0.22, 1., 0.36, 1.]);
    let e_in = curve("--te-ease-out-expo", [0.16, 1., 0.3, 1.]);
    let key = (
        family.clone(),
        em.to_bits(),
        w.scale_factor().to_bits(),
        ink,
    );
    let cell = w
        .use_keyed_state("welcome-number-glyphs", cx, |_, _| {
            Rc::new(RefCell::new(Numbers::default()))
        })
        .read(cx)
        .clone();
    let mut c = cell.borrow_mut();
    let mut font = gpui::font(family.clone());
    font.weight = FontWeight::BOLD;
    if c.palette.as_ref() != Some(&key) {
        c.faces.clear();
        c.palette = Some(key);
        c.old = None;
        c.start = None;
        c.target = None;
    }
    if !c.faces.iter().any(|(i, _)| *i == index) {
        let face = step_digits(&format!("{:02}", index + 1), &font, em, ink, w);
        c.faces.push((index, face));
    }
    let now=cx.try_global::<NumberCaptureTime>().map_or_else(Instant::now,|t|t.0);
    if c.session != m.session || !enabled || !w.is_visible() {
        c.old = None;
        c.start = None;
        c.session = m.session;
    } else if let Some(previous) = c.target.filter(|v| *v != index)
        && c.old.is_none()
    {
        c.old = Some((previous, c.previous[0], c.previous[1]));
        c.start = Some(now);
    }
    c.target = Some(index);
    let (mut display, mut y, mut alpha, mut blur, mut phase) = (index, 0., 1., 0., "Still");
    if let Some(start) = c.start {
        let ms = (now - start).as_secs_f32() * 1000.;
        let elapsed = if c.old.is_some() { ms - exit } else { ms };
        if let Some((old, from_y, from_alpha)) = c.old
            && elapsed < 0.
        {
            let t = (ms / exit.max(1.)).clamp(0., 1.);
            display = old;
            y = from_y + (-0.14 * em - from_y) * e_out.sample(t);
            alpha = from_alpha * (1. - ease.sample(t));
            blur = if m.live["blurEffect"] == false {
                0.
            } else {
                4.
            };
            phase = "Exit";
        } else if elapsed < enter {
            let t = (elapsed / enter.max(1.)).clamp(0., 1.);
            y = 0.18 * em * (1. - e_in.sample(t));
            alpha = ease.sample(t);
            phase = "Enter";
            if c.old.take().is_some() {
                c.start = Some(now - std::time::Duration::from_secs_f32(elapsed.max(0.) / 1000.));
            }
        } else {
            c.old = None;
            c.start = None;
        }
    }
    c.previous = [y, alpha];
    if phase != "Still" {
        w.request_animation_frame()
    }
    let (_, face) = c.faces.iter().find(|(i, _)| *i == display).unwrap();
    let baseline = face.2;
    let number = if blur > 0. { &face.1 } else { &face.0 }
        .element()
        .relative()
        .top(px(y))
        .opacity(alpha);
    let small_id = {
        let mut f = font.clone();
        f.weight = FontWeight::SEMIBOLD;
        w.text_system().resolve_font(&f)
    };
    if cx
        .try_global::<twilight_ui::audit::NativeUiAudit>()
        .is_some()
    {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("welcome-number".into(),json!({"phase":phase,"scale":1.,"y":y,"alpha":alpha,"blur":blur,"text":format!("{:02}",display+1),"baseline":baseline}).to_string());
    }
    drop(c);
    let id = small_id;
    let small_baseline = w
        .text_system()
        .baseline_offset(id, px(small), px(small))
        .as_f32();
    let frac = txt(format!("/ {total:02}"), small, ink.opacity(0.30))
        .font_family(family)
        .font_weight(FontWeight::SEMIBOLD)
        .line_height(px(small));
    row()
        .items_start()
        .gap(px(6.))
        .child(number)
        .child(frac.relative().top(px(baseline - small_baseline)))
}
