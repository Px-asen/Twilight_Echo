//! Filled transport glyphs of the Apple Music style page, and the way they move.
use gpui::{AnyElement, Hsla, Transformation, div, point, prelude::*, px, size, svg};

macro_rules! outline {
    ($width:literal, $body:literal) => {
        concat!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"",
            $width,
            "\" stroke-linecap=\"round\" stroke-linejoin=\"round\">",
            $body,
            "</svg>"
        )
        .as_bytes()
    };
}
macro_rules! solid {
    ($body:literal) => {
        concat!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"currentColor\">",
            $body,
            "</svg>"
        )
        .as_bytes()
    };
}
const PLAY: &[u8] = solid!("<path d=\"M5.6 4.1v15.8c0 1.3 1.4 2.1 2.5 1.4l12.9-7.9c1-.6 1-2.2 0-2.8L8.1 2.7C7 2 5.6 2.8 5.6 4.1z\"/>");
const PAUSE: &[u8] = solid!("<rect x=\"4.8\" y=\"3\" width=\"5.2\" height=\"18\" rx=\"1.5\"/><rect x=\"14\" y=\"3\" width=\"5.2\" height=\"18\" rx=\"1.5\"/>");
const NEXT: &[u8] = solid!("<path d=\"M4 5.2v13.6c0 1.2 1.3 1.9 2.3 1.3l12.7-6.8c1.1-.6 1.1-2 0-2.6L6.3 3.9C5.3 3.3 4 4 4 5.2z\"/>");
const PREVIOUS: &[u8] = solid!("<path d=\"M20 5.2v13.6c0 1.2-1.3 1.9-2.3 1.3L5 13.3c-1.1-.6-1.1-2 0-2.6l12.7-6.8c1-.6 2.3.1 2.3 1.3z\"/>");
pub(super) const MORE: &[u8] = solid!("<circle cx=\"4.5\" cy=\"12\" r=\"2\"/><circle cx=\"12\" cy=\"12\" r=\"2\"/><circle cx=\"19.5\" cy=\"12\" r=\"2\"/>");
pub(super) const QUOTE: &[u8] = outline!("1.7", "<path d=\"M6.2 3.5h11.6A3.2 3.2 0 0 1 21 6.7v7.4a3.2 3.2 0 0 1-3.2 3.2h-5.4l-3.9 3.3c-.5.4-1.2.1-1.2-.6v-2.7H6.2A3.2 3.2 0 0 1 3 14.1V6.7a3.2 3.2 0 0 1 3.2-3.2z\"/><g fill=\"currentColor\" stroke=\"none\"><path d=\"M7.5 11.2c0-1.9 1-3.2 2.7-3.7l.4.9c-.9.3-1.4.8-1.6 1.5a1.5 1.5 0 1 1-1.5 1.3z\"/><path d=\"M12.7 11.2c0-1.9 1-3.2 2.7-3.7l.4.9c-.9.3-1.4.8-1.6 1.5a1.5 1.5 0 1 1-1.5 1.3z\"/></g>");
pub(super) const CLOSE: &[u8] = outline!("2", "<path d=\"M5 5l14 14M19 5L5 19\"/>");
pub(super) const COLLAPSE: &[u8] = outline!("1.9", "<path d=\"M20.5 3.5L14 10M14 4.7V10h5.3M3.5 20.5L10 14M10 19.3V14H4.7\"/>");
pub(super) const EXPAND: &[u8] = outline!("1.9", "<path d=\"M14 10l6.5-6.5M15.2 3.5h5.3v5.3M10 14l-6.5 6.5M8.8 20.5H3.5v-5.3\"/>");
const MUTED: &[u8] = outline!("1.7", "<path fill=\"currentColor\" stroke-width=\".6\" d=\"M2.5 9.6v4.8c0 .8.6 1.4 1.4 1.4h2.9l4.5 3.9c.8.7 2 .1 2-.9V5.2c0-1-1.2-1.6-2-.9L6.8 8.2H3.9c-.8 0-1.4.6-1.4 1.4z\"/><path d=\"M16.6 9.5l5 5M21.6 9.5l-5 5\"/>");
const QUIET: &[u8] = outline!("1.7", "<path fill=\"currentColor\" stroke-width=\".6\" d=\"M2.5 9.6v4.8c0 .8.6 1.4 1.4 1.4h2.9l4.5 3.9c.8.7 2 .1 2-.9V5.2c0-1-1.2-1.6-2-.9L6.8 8.2H3.9c-.8 0-1.4.6-1.4 1.4z\"/><path d=\"M16 9.2a4 4 0 0 1 0 5.6\"/>");
const LOUD: &[u8] = outline!("1.7", "<path fill=\"currentColor\" stroke-width=\".6\" d=\"M2.5 9.6v4.8c0 .8.6 1.4 1.4 1.4h2.9l4.5 3.9c.8.7 2 .1 2-.9V5.2c0-1-1.2-1.6-2-.9L6.8 8.2H3.9c-.8 0-1.4.6-1.4 1.4z\"/><path d=\"M16 9.2a4 4 0 0 1 0 5.6M18.4 6.8a7.4 7.4 0 0 1 0 10.4\"/>");

pub(super) fn speaker_for(volume: f64, muted: bool) -> &'static [u8] {
    match volume {
        _ if muted => MUTED,
        v if v <= 0.001 => MUTED,
        v if v < 0.5 => QUIET,
        _ => LOUD,
    }
}

fn moved(bytes: &'static [u8], side: f32, ink: Hsla, scale: f32, shift: f32, alpha: f32) -> AnyElement {
    svg()
        .data(bytes)
        .absolute()
        .left(px(0.))
        .top(px(0.))
        .size(px(side))
        .text_color(ink)
        .with_transformation(
            Transformation::scale(size(scale.max(0.001), scale.max(0.001)))
                .with_translation(point(px(shift), px(0.)))
                .with_alpha(alpha),
        )
        .into_any_element()
}

/// Two arrowheads. During a skip, `t` from 0 to 1, a third grows in behind them while the
/// leading one shrinks away.
pub(super) fn skip(forward: bool, side: f32, ink: Hsla, t: f32) -> AnyElement {
    let bytes = if forward { NEXT } else { PREVIOUS };
    let towards = if forward { 1. } else { -1. };
    let (half, pitch) = (side * 0.33, side * 0.62);
    let head = |at: f32, scale: f32, alpha: f32| moved(bytes, side, ink, scale, towards * (at * pitch - half + half * 0.06), alpha);
    let resting = t <= 0. || t >= 1.;
    div()
        .relative()
        .size(px(side))
        .when(resting, |d| d.child(head(0., 0.9, 1.)).child(head(1., 0.9, 1.)))
        .when(!resting, |d| {
            // The outer heads scale about the edges of the pair, so the glyph keeps its width.
            d.child(head(-0.5 * (1. - t), 0.9 * t, t))
                .child(head(t, 0.9, 1.))
                .child(head(1. + 0.5 * t, 0.9 * (1. - t), 1. - t))
        })
        .into_any_element()
}

/// Crossfade between the two states, each shrinking as it goes. `playing` runs from 0 to 1.
pub(super) fn play_pause(side: f32, ink: Hsla, playing: f32) -> AnyElement {
    let face = |bytes, shown: f32| {
        (shown > 0.).then(|| moved(bytes, side, ink, 0.5 + 0.5 * shown, 0., shown))
    };
    div().relative().size(px(side)).children(face(PLAY, 1. - playing)).children(face(PAUSE, playing)).into_any_element()
}
