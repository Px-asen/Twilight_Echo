use super::analysis::{N, frequency_tick};
use gpui::{
    Bounds, Div, Hsla, PathBuilder, Pixels, Point, Window, canvas, div, fill, point, prelude::*,
    px, rgba, size,
};

fn stroke(w: &mut Window, width: f32, ink: Hsla, points: impl IntoIterator<Item = Point<Pixels>>) {
    let mut points = points.into_iter();
    let Some(start) = points.next() else { return };
    let mut path = PathBuilder::stroke(px(width));
    path.move_to(start);
    for p in points {
        path.line_to(p)
    }
    if let Ok(path) = path.build() {
        w.paint_path(path, ink)
    }
}
pub(super) fn grid() -> Div {
    div().absolute().inset_0().bg(gpui::rgb(0xe4e6eb)).child(
        canvas(
            |_, _, _| {},
            |b, _, w, _| {
                let (width, height) = (b.size.width.as_f32(), b.size.height.as_f32());
                let ink = rgba(0x0000000a);
                for i in (0..width.ceil() as usize).step_by(32) {
                    w.paint_quad(fill(
                        Bounds::new(
                            b.origin + point(px(i as f32), px(0.)),
                            size(px(1.), b.size.height),
                        ),
                        ink,
                    ));
                }
                for i in (0..height.ceil() as usize).step_by(32) {
                    w.paint_quad(fill(
                        Bounds::new(
                            b.origin + point(px(0.), px(i as f32)),
                            size(b.size.width, px(1.)),
                        ),
                        ink,
                    ));
                }
            },
        )
        .size_full(),
    )
}
pub(super) const HZ: [(f32, &str); 7] = [
    (20., "20"),
    (200., "200"),
    (1000., "1K"),
    (2000., "2K"),
    (5000., "5K"),
    (10000., "10K"),
    (20000., "20K"),
];
pub(super) fn spectrum(heights: [f32; N], rate: u32) -> Div {
    div().size_full().child(
        canvas(
            |_, _, _| {},
            move |b, _, win, _| {
                let (w, h) = (b.size.width.as_f32(), b.size.height.as_f32());
                let pos = |x: f32, y: f32| b.origin + point(px(x), px(y));
                let grid: Hsla = rgba(0x0000000a).into();
                for row in 0..6 {
                    let y = 5. + row as f32 * (h - 10.) / 5.;
                    stroke(win, 1., grid, [pos(0., y), pos(w, y)]);
                }
                for (f, _) in HZ {
                    if let Some(r) = frequency_tick(f, rate) {
                        stroke(win, 1., grid, [pos(w * r, 0.), pos(w * r, h)]);
                    }
                }
                let gap = 1.5;
                let col = ((w - gap * (N - 1) as f32) / N as f32).max(0.);
                if col <= 0. {
                    return;
                }
                for (i, y) in heights.iter().enumerate() {
                    let y = (y * h).clamp(0., h);
                    if y > 0. {
                        win.paint_quad(fill(
                            Bounds::new(pos(i as f32 * (gap + col), h - y), size(px(col), px(y))),
                            gpui::rgb(0x3c3e44),
                        ));
                    }
                }
            },
        )
        .size_full(),
    )
}
pub(super) fn wave(samples: Vec<f32>) -> Div {
    div().size_full().child(
        canvas(
            |_, _, _| {},
            move |b, _, w, _| {
                let (width, height) = (b.size.width.as_f32(), b.size.height.as_f32());
                let n = samples.len().saturating_sub(1).max(1) as f32;
                stroke(
                    w,
                    1.35,
                    rgba(0x3c3e44c7).into(),
                    samples.iter().enumerate().map(|(i, v)| {
                        b.origin + point(px(width * i as f32 / n), px(height * (0.5 - 0.38 * v)))
                    }),
                );
            },
        )
        .size_full(),
    )
}

/// Twelve engraved ticks rotate on the outer time ring only while playing.
pub(super) fn time_ticks(radius: f32, seconds: f32) -> Div {
    div().size_full().child(
        canvas(
            |_, _, _| {},
            move |b, _, w, _| {
                let center = b.center();
                for i in 0..12 {
                    let theta = (i as f32 / 12. + seconds / 52.) * std::f32::consts::TAU
                        - 2_f32.to_radians();
                    let at = |r: f32| center + point(px(r * theta.sin()), px(-r * theta.cos()));
                    stroke(
                        w,
                        1.,
                        rgba(0x22242a50).into(),
                        [at(radius - 15.), at(radius - 7.)],
                    );
                }
            },
        )
        .size_full(),
    )
}
