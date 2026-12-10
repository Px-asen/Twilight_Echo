use gpui::{prelude::*, *};
use twilight_gpu_fx::rhine::ArchiveTone;

fn shelf_stops(h: f32, portrait: bool, tone: ArchiveTone) -> [f32; 3] {
    if portrait {
        let (top, height) = super::shelf_layout::portrait_callout(h);
        [(top / h - 0.12).max(0.), top / h + 0.07, (top + height) / h]
    } else {
        [
            if tone == ArchiveTone::Day { 0.50 } else { 0.42 },
            0.66,
            0.96,
        ]
    }
}

pub(super) fn shelf_tint(tone: ArchiveTone) -> Hsla {
    rgb(if tone == ArchiveTone::Night {
        0x0a1525
    } else {
        0xece9e1
    })
    .opacity(0.75)
    .into()
}

/// The browse veil has a translucent tint stop before the opaque page edge.
/// On portrait it follows the callout's responsive vertical bounds.
pub(super) fn shelf_veil(w: f32, h: f32, portrait: bool, tone: ArchiveTone) -> AnyElement {
    let [start, middle, end] = shelf_stops(h, portrait, tone);
    let page = super::view::Palette::from_tone(tone).page;
    let tint = shelf_tint(tone);
    let length = if portrait { h } else { w };
    let band = |left: f32, right: f32| {
        let d = div().absolute();
        if portrait {
            d.top(px(left * length))
                .h(px((right - left) * length))
                .left_0()
                .right_0()
        } else {
            d.left(px(left * length))
                .w(px((right - left) * length))
                .top_0()
                .bottom_0()
        }
    };
    let gradient = |a, b| {
        linear_gradient(
            if portrait { 180. } else { 90. },
            linear_color_stop(a, 0.),
            linear_color_stop(b, 1.),
        )
    };
    let mut layer = div().absolute().inset_0();
    for (a, b, from, to) in [
        (start, middle, tint.opacity(0.), tint),
        (middle, end, tint, page),
    ] {
        if b > a {
            layer = layer.child(band(a, b).bg(gradient(from, to)));
        }
    }
    layer
        .child(band(end.max(middle), 1.).bg(page))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::shelf_stops;
    use twilight_gpu_fx::rhine::ArchiveTone;

    #[test]
    fn shelf_veil_uses_original_tinted_stops_and_tracks_portrait_callout() {
        assert_eq!(
            shelf_stops(960., false, ArchiveTone::Day),
            [0.50, 0.66, 0.96]
        );
        assert_eq!(
            shelf_stops(960., false, ArchiveTone::Night),
            [0.42, 0.66, 0.96]
        );
        for (height, expected) in [
            (844., [318.38666, 478.74666, 701.]),
            (600., [175., 289., 457.]),
        ] {
            let actual =
                shelf_stops(height, true, ArchiveTone::Night).map(|position| position * height);
            for (actual, expected) in actual.into_iter().zip(expected) {
                assert!((actual - expected).abs() < 0.01, "{actual} != {expected}");
            }
        }
    }
}

/// The shipped overview has no browse curtain. Its two vignette pseudo-elements
/// composite screen-space stops *after* the optical pass and before UI labels.
/// A two-stop GPUI quad per CSS interval preserves each stop's exact position.
pub(super) fn archive_veil(
    w: f32,
    h: f32,
    portrait: bool,
    tone: ArchiveTone,
    amount: f32,
    detail_handoff: bool,
) -> AnyElement {
    let (top, bottom, start, mid, end) = if detail_handoff && !portrait {
        if tone == ArchiveTone::Day {
            (0.02, 0.92, 0.50, 0.58, 0.78)
        } else {
            (0.24, 0.73, 0.24, 0.48, 0.70)
        }
    } else {
        (0.24, 0.73, 0.32, 0.58, 0.78)
    };
    veil(w, h, portrait, tone, amount, [top, bottom, start, mid, end])
}

/// Album's persistent vignette remains underneath its separate reading curtain.
/// These are the final pseudo-element stops after data-day-reading becomes ready.
pub(super) fn album_veil(
    w: f32,
    h: f32,
    portrait: bool,
    tone: ArchiveTone,
    amount: f32,
) -> AnyElement {
    let stops = if tone == ArchiveTone::Day && !portrait {
        [0.02, 0.92, 0.50, 0.66, 0.82]
    } else {
        [0.24, 0.73, 0.24, 0.48, 0.70]
    };
    veil(w, h, portrait, tone, amount, stops)
}

fn veil(
    w: f32,
    h: f32,
    portrait: bool,
    tone: ArchiveTone,
    amount: f32,
    stops: [f32; 5],
) -> AnyElement {
    let ink: Hsla = if tone == ArchiveTone::Night {
        rgb(0x050d19)
    } else {
        rgb(0xece9e1)
    }
    .into();
    let mut layer = div().absolute().inset_0().opacity(amount);
    let [top, bottom, start, mid, end] = stops;
    for (horizontal, stops) in [
        (false, [(0., 0.4), (top, 0.), (bottom, 0.), (1., 0.72)]),
        (true, [(start, 0.), (mid, 0.28), (end, 0.78), (1., 0.84)]),
    ] {
        if horizontal && portrait {
            continue;
        }
        for pair in stops.windows(2) {
            let [(a, x), (b, y)] = [pair[0], pair[1]];
            if x == 0. && y == 0. {
                continue;
            }
            let band = div().absolute().bg(linear_gradient(
                if horizontal { 90. } else { 180. },
                linear_color_stop(ink.opacity(x), 0.),
                linear_color_stop(ink.opacity(y), 1.),
            ));
            layer = layer.child(if horizontal {
                band.left(px(w * a)).w(px(w * b - w * a)).top_0().bottom_0()
            } else {
                band.top(px(h * a)).h(px(h * b - h * a)).left_0().right_0()
            });
        }
    }
    layer.into_any_element()
}
