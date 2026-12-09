//! Native drawing of the 0.2.9 authored film. Motion samples retain the original
//! 25 fps editorial cuts; geometry interpolates between samples at display rate.
//! Source: LBEILC/RonaldDeng, Rhine Lab 08f3719, MIT (opening.LICENSE.txt).
use gpui::{prelude::*, *};
use serde_json::Value;
use std::{
    cell::RefCell,
    collections::VecDeque,
    sync::{Arc, OnceLock},
};
const CONTOUR: &str = "M295 73C295 41 273 15 240 15C221 15 207 23 192 38C186 43 181 47 176 52C127 96 103 128 70 128C38 128 15 101 15 70C15 39 37 15 70 15C103 15 127 48 156 75C182 99 208 128 240 128C273 128 295 105 295 73Z";
fn n(v: &Value, key: &str) -> f32 {
    v[key].as_f64().unwrap_or(0.) as f32
}
fn yes(v: &Value, key: &str) -> bool {
    v[key] == true
}
fn word(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().into()
}
fn interpolate(a: &Value, b: &Value, t: f32) -> Value {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => serde_json::json!(
            a.as_f64().unwrap() + (b.as_f64().unwrap() - a.as_f64().unwrap()) * t as f64
        ),
        (Value::Array(a), Value::Array(b)) => {
            Value::Array(a.iter().zip(b).map(|(a, b)| interpolate(a, b, t)).collect())
        }
        (Value::Object(a), Value::Object(b)) => Value::Object(
            a.iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        b.get(k)
                            .map_or_else(|| v.clone(), |other| interpolate(v, other, t)),
                    )
                })
                .collect(),
        ),
        _ => a.clone(),
    }
}
fn sample(time: f32) -> Value {
    static FRAMES: OnceLock<Vec<Value>> = OnceLock::new();
    let frames = FRAMES.get_or_init(|| {
        serde_json::from_str(include_str!("opening-motion.json")).expect("authored opening motion")
    });
    let at = time.clamp(0., 21.92) * 25.;
    let i = (at.floor() as usize).min(frames.len() - 1);
    let mut frame = frames[i].clone();
    if let Some(next) = frames.get(i + 1) {
        for key in [
            "logo",
            "brand",
            "scan",
            "scanOrbit",
            "highlight",
            "welcomeScale",
            "welcomeOpacity",
            "exitBlur",
            "exit",
            "white",
            "scanTracking",
        ] {
            frame[key] = interpolate(&frame[key], &next[key], at.fract());
        }
    }
    frame
}
fn svg_image(contents: String, w: f32, h: f32, cx: &App) -> gpui::Img {
    thread_local! {static CACHE:RefCell<VecDeque<(String,Arc<RenderImage>)>>=const {RefCell::new(VecDeque::new())};}
    let svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='{w}' height='{h}' viewBox='0 0 {w} {h}'>{contents}</svg>"
    );
    let rendered = CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(index) = cache.iter().position(|(key, _)| key == &svg) {
            let value = cache.remove(index).unwrap();
            let image = value.1.clone();
            cache.push_back(value);
            return image;
        }
        // Motion SVGs change every authored frame. Decode them synchronously at
        // their logical raster size so a pending previous frame cannot vanish.
        let renderer = cx.svg_renderer();
        let parsed = renderer
            .parse_svg(svg.as_bytes())
            .expect("authored opening vector");
        let rendered = renderer
            .render_parsed(
                &parsed,
                SvgSize::ExactSize(size(
                    DevicePixels(w.ceil() as i32),
                    DevicePixels(h.ceil() as i32),
                )),
            )
            .expect("opening raster");
        if cache.len() >= 8 {
            cache.pop_front();
        }
        cache.push_back((svg, rendered.clone()));
        rendered
    });
    img(rendered)
}
fn text(value: impl Into<SharedString>, size: f32, height: f32, weight: f32) -> Div {
    div()
        .font_family("MiSans")
        .text_size(px(size))
        .line_height(px(height))
        .font_weight(FontWeight(weight))
        .whitespace_nowrap()
        .child(value.into())
}
pub(super) fn tracking(value: &str, size: f32, height: f32, gap: f32, weight: f32) -> Div {
    div().flex().gap(px(gap)).children(
        value
            .chars()
            .map(|c| text(c.to_string(), size, height, weight)),
    )
}
fn circle(x: f32, y: f32, r: f32, fill: &str) -> String {
    format!(
        "<circle cx='{x}' cy='{y}' r='{}' fill='{fill}' stroke='none'/>",
        r.max(0.)
    )
}
fn arc(x: f32, y: f32, r: f32, start: f32, sweep: f32, color: &str, width: f32) -> String {
    let point = |a: f32| (x + a.cos() * r, y + a.sin() * r);
    let (x0, y0) = point(start);
    let (x1, y1) = point(start + sweep);
    if sweep <= 0.001 || r <= 0. {
        return String::new();
    }
    let d = if sweep >= std::f32::consts::TAU * 0.999 {
        let (xm, ym) = point(start + std::f32::consts::PI);
        format!("M{x0} {y0}A{r} {r} 0 1 1 {xm} {ym}A{r} {r} 0 1 1 {x0} {y0}")
    } else {
        format!(
            "M{x0} {y0}A{r} {r} 0 {} 1 {x1} {y1}",
            u8::from(sweep > std::f32::consts::PI)
        )
    };
    format!(
        "<path d='{d}' stroke='{color}' stroke-width='{width}' stroke-linecap='round' fill='none'/>"
    )
}
pub(super) fn film(time: f32, w: f32, h: f32, cx: &App) -> AnyElement {
    let time = (time * 25.).floor() / 25.;
    let state = sample(time);
    let s = (h / 1080.).min(w / 1280.);
    let sw = w / s;
    let sh = h / s;
    let ox = w / 2. - 960. * s;
    let oy = h / 2. - 540. * s;
    let ink = rgb(0x080a08);
    let mut root = div().absolute().inset_0().bg(rgb(0xe4e2dc)).text_color(ink);
    // Same full-stage backdrop paths and radial palette, independent of 3D.
    let backdrop = format!(
        "<defs><radialGradient id='bg' cx='.51' cy='.48' r='.71'><stop stop-color='#e7e7e1'/><stop offset='.76' stop-color='#e3e1dc'/><stop offset='1' stop-color='#e4dfdb'/></radialGradient><filter id='soft'><feGaussianBlur stdDeviation='{}'/></filter></defs><rect width='{w}' height='{h}' fill='url(#bg)'/><g filter='url(#soft)' opacity='.09'><g stroke='#fff' stroke-width='3' fill='none' transform='translate({} {}) scale(1.08) translate({} {}) scale({} {})'><path d='M-210 705C-45 705 182 704 247 567C337 377 99 306 4 435S27 680 169 631C309 584 227 314 279 111S568-113 568-113'/><path d='M1560-80C1374 114 1671 168 1601 323S1371 367 1431 480S1692 666 1559 787S1329 886 1498 1130'/><circle cx='1450' cy='648' r='346'/><circle cx='1450' cy='648' r='348'/></g></g>",
        3. * s,
        w / 2. + ((time + 5.) * 0.16).sin() * 18. * s,
        h / 2. - (time - 1.) * 5. * s,
        -w / 2.,
        -h / 2.,
        w / 1920.,
        h / 1080.
    );
    root = root.child(
        svg_image(backdrop, w, h, cx)
            .size_full()
            .absolute()
            .inset_0(),
    );
    root = root.child(
        text(
            word(&state, "access"),
            if w < h { 36. * s } else { 18. * s },
            26. * s,
            400.,
        )
        .absolute()
        .left(px(ox + 800. * s))
        .top(px(oy + 532. * s))
        .opacity(n(&state, "accessOpacity")),
    );
    if n(&state, "logoOpacity") > 0. {
        let l = &state["logo"];
        let scale = 296. / 310. * s;
        let symbol = format!(
            "<path d='{CONTOUR}' fill='none' stroke='#080a08' stroke-width='{}' stroke-dasharray='{} {}' stroke-dashoffset='{}'/><path d='M44 70h50M69 45v50' fill='none' stroke='#080a08' stroke-width='15' transform='translate({} 70) rotate({}) scale({}) translate(-69 -70)'/><path d='M{} 0h{}' fill='none' stroke='#080a08' stroke-width='15' transform='translate({} 70) scale({})'/>",
            n(l, "strokeWidth"),
            n(l, "length") * 771.27677,
            (1. - n(l, "length")) * 771.27677,
            -n(l, "start") * 771.27677,
            n(l, "plusX"),
            n(l, "plusAngle"),
            n(l, "symbolScale"),
            -n(l, "minusWidth") / 2.,
            n(l, "minusWidth"),
            n(l, "minusX"),
            n(l, "symbolScale")
        );
        let left = ox + (518. + n(l, "offsetX")) * s;
        let top = oy + 463. * s;
        root = root.child(
            svg_image(symbol, 310., 145., cx)
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(310. * scale))
                .h(px(145. * scale)),
        );
        let full = "TWILIGHT ECHO";
        let count = word(&state, "logoLetters").chars().count();
        root =
            root.child(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(top + 156. * scale))
                    .w(px(310. * scale))
                    .flex()
                    .justify_center()
                    .child(div().flex().gap(px(7. * scale)).children(
                        full.chars().enumerate().map(|(i, c)| {
                            text(c.to_string(), 16. * scale, 24. * scale, 700.)
                                .opacity(if i < count { 1. } else { 0. })
                        }),
                    )),
            );
    }
    root = root.child(
        div()
            .absolute()
            .left(px(ox + 931. * s))
            .top(px(oy + 529. * s))
            .flex()
            .items_center()
            .gap(px(12. * s))
            .opacity(n(&state, "authOpacity"))
            .child(text("▪", 14. * s, 28. * s, 400.))
            .child(text(
                word(&state, "auth"),
                if w < h { 36. * s } else { 22. * s },
                28. * s,
                400.,
            )),
    );
    if yes(&state, "scanVisible") {
        let a = &state["scan"];
        let orbit = &state["scanOrbit"];
        let scale = (sw / 1920.).min(1.);
        let ring = n(&state, "ringScale");
        let mut geometry = String::new();
        geometry += &arc(
            960.,
            540.,
            n(a, "radius"),
            n(a, "outerStart"),
            n(a, "outerSweep"),
            "#080a08",
            2.4,
        );
        geometry += &arc(
            960.,
            540.,
            n(a, "whiteRadius"),
            n(a, "whiteStart"),
            n(a, "whiteSweep"),
            "#fff",
            4.,
        );
        for offset in [0., std::f32::consts::PI] {
            geometry += &arc(
                960.,
                540.,
                n(a, "innerRadius"),
                n(a, "innerStart") + offset,
                n(a, "innerSweep"),
                "#080a08",
                2.,
            );
        }
        if yes(orbit, "sideVisible") {
            for side in orbit["sides"].as_array().into_iter().flatten() {
                geometry += &arc(
                    n(side, "x"),
                    n(side, "y"),
                    n(side, "radius"),
                    n(side, "start"),
                    n(side, "sweep"),
                    "#080a08",
                    2.,
                );
            }
        }
        for dot in orbit["satellites"].as_array().into_iter().flatten() {
            geometry += &circle(n(dot, "x"), n(dot, "y"), n(dot, "radius"), "#080a08");
        }
        for offset in [0., std::f32::consts::PI] {
            let angle = n(a, "orbit") + offset;
            geometry += &circle(
                960. + angle.cos() * n(a, "orbitRadius"),
                540. + angle.sin() * n(a, "orbitRadius"),
                n(a, "dotRadius"),
                "#ed821b",
            );
        }
        if yes(&state, "ornament") {
            geometry += &circle(959.5, 539.5, n(&state, "coreRadius"), "#080a08");
        }
        for (angle, radius, size, color) in [
            (
                n(a, "outerStart") + n(a, "outerSweep"),
                n(a, "radius"),
                n(a, "blackCap"),
                "#080a08",
            ),
            (
                n(a, "whiteStart"),
                n(a, "whiteRadius"),
                n(a, "whiteCap"),
                "#fff",
            ),
        ] {
            geometry += &circle(
                960. + angle.cos() * radius,
                540. + angle.sin() * radius,
                size,
                color,
            );
        }
        let geometry = format!(
            "<g transform='translate(960 540) scale({ring}) translate(-960 -540)' opacity='{}'>{geometry}</g>",
            n(&state, "ringOpacity")
        );
        root = root.child(
            svg_image(geometry, 1920., 1080., cx)
                .absolute()
                .left(px(w / 2. - 960. * s * scale))
                .top(px(h / 2. - 540. * s * scale))
                .w(px(1920. * s * scale))
                .h(px(1080. * s * scale)),
        );
        root = root.child(
            div()
                .absolute()
                .left_0()
                .top(px(h / 2. - 18. * s * scale))
                .w_full()
                .flex()
                .justify_center()
                .opacity(n(&state, "permissionOpacity"))
                .child(tracking(
                    "PREPARING YOUR MUSIC",
                    if w < h {
                        52. * s * scale
                    } else {
                        n(&state, "scanFont") * s * scale
                    },
                    36. * s * scale,
                    if w < h {
                        s * scale
                    } else {
                        n(&state, "scanTracking") * s * scale
                    },
                    400.,
                )),
        );
    }
    if yes(&state, "welcomeVisible") {
        let ws = s * n(&state, "welcomeScale");
        let x = w / 2. - 240. * ws;
        let y = oy + (403. + 149.6) * s - 149.6 * ws;
        let mut panel = div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(480. * ws))
            .h(px(340. * ws))
            .opacity(n(&state, "welcomeOpacity"));
        panel = panel.child(
            div()
                .absolute()
                .left(px(5. * ws))
                .top(px(-59. * ws))
                .w(px(470. * ws))
                .h(px(392. * ws))
                .bg(ink)
                .opacity(n(&state, "welcomePanel")),
        );
        let v = 1. - n(&state, "welcomeInk");
        panel = panel.child(
            text("WELCOME TO", 55. * ws, 65. * ws, 700.)
                .w_full()
                .text_center()
                .text_color(rgba(((v * 255.) as u32) * 0x01010100 + 255)),
        );
        if yes(&state, "companyVisible") {
            let base = || {
                text("TWILIGHT ECHO", 44. * ws, 50. * ws, 700.)
                    .absolute()
                    .top(px(67. * ws))
                    .w(px(480. * ws))
                    .h(px(60. * ws))
                    .text_center()
                    .py(px(5. * ws))
            };
            panel = panel
                .child(base().opacity(if yes(&state, "companyMask") { 0.65 } else { 1. }))
                .child(
                    div()
                        .absolute()
                        .top(px(67. * ws))
                        .w(px(480. * ws * n(&state, "highlight")))
                        .h(px(60. * ws))
                        .overflow_hidden()
                        .bg(ink)
                        .child(base().relative().top_0().text_color(rgb(0xeeede8))),
                );
        }
        panel = panel.child(
            text("MUSIC ARCHIVE", 36. * ws, 43. * ws, 700.)
                .absolute()
                .top(px(134. * ws))
                .w_full()
                .text_center()
                .opacity(n(&state, "databaseOpacity")),
        );
        if yes(&state, "welcomeLogo") {
            panel = panel.child(
                mark(203. / 310. * ws, cx)
                    .absolute()
                    .left(px(138.5 * ws))
                    .top(px(187. * ws))
                    .w(px(203. * ws))
                    .h(px(121. * ws)),
            );
        }
        root = root.child(panel);
    }
    let _ = sh;
    root = root.child(
        div()
            .absolute()
            .inset_0()
            .bg(white())
            .opacity(n(&state, "white")),
    );
    for (i, (value, size, height, weight, spacing)) in [
        ("TWILIGHT ECHO", 36., 48., 750., 2.324),
        ("PERSONAL MUSIC ARCHIVE", 19., 23., 600., 0.587),
        ("MUSIC", 35., 40., 400., 0.),
    ]
    .into_iter()
    .enumerate()
    {
        let b = &state["brand"][i];
        let y = [114., 162., 185.][i];
        let mut line = tracking(value, size * s, height * s, spacing * s, weight)
            .absolute()
            .left(px((59. + n(b, "x")) * s))
            .top(px(y * s))
            .opacity(n(b, "opacity"));
        if i == 2 {
            line = div()
                .absolute()
                .left(px((59. + n(b, "x")) * s))
                .top(px(y * s))
                .opacity(n(b, "opacity"))
                .w(px(370. * s))
                .flex()
                .justify_between()
                .child(text("MUSIC", 35. * s, 40. * s, 400.))
                .child(tracking("OS", 35. * s, 40. * s, 3. * s, 750.));
        }
        root = root.child(line);
    }
    let powered = n(&state, "poweredLetters") as usize;
    if powered > 0 {
        let phrase = "TWILIGHT ECHO MUSIC";
        root = root.child(
            div()
                .absolute()
                .right(px(59. * s))
                .bottom(px(108. * s))
                .flex()
                .items_center()
                .gap(px(5. * s))
                .child(text(
                    phrase.chars().take(powered).collect::<String>(),
                    19. * s,
                    24. * s,
                    400.,
                ))
                .child(div().w(px(25. * s)).h(px(6. * s)).ml(px(11. * s)).bg(ink)),
        );
    }
    root.into_any_element()
}
fn mark(s: f32, cx: &App) -> Div {
    div().relative().child(svg_image(
        format!(
            "<path d='M156 75C127 48 103 15 70 15C37 15 15 39 15 70S38 128 70 128C103 128 127 96 176 52M155 75C182 99 208 128 240 128C273 128 295 105 295 73S273 15 240 15C221 15 207 23 192 38' fill='none' stroke='#080a08' stroke-width='26'/><path d='M44 70h50M69 45v50M219 70h44' fill='none' stroke='#080a08' stroke-width='15'/>"
        ),
        310.,
        145.,
        cx,
    ).absolute().left_0().top_0().w(px(310.*s)).h(px(145.*s)))
    .child(div().absolute().left_0().top(px(156.*s)).w(px(310.*s)).flex().justify_center().child(tracking("TWILIGHT ECHO",16.*s,24.*s,7.*s,700.)))
}
