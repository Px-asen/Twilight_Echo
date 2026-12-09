use super::{
    view::{Palette, UiAction, time},
    *,
};
use crate::playing_music::{LyricVoiceLayerModel, LyricWordItem};
use gpui::{prelude::*, *};
use twilight_gpu_fx::lyric_fx::LyricVoiceRole;

fn voice_scale(voice: &LyricVoiceLayerModel) -> f32 {
    if matches!(
        voice.role,
        LyricVoiceRole::Background | LyricVoiceRole::Harmony
    ) {
        0.8
    } else {
        1.
    }
}
fn translation(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|s| !s.is_empty())
}
fn text_layer(text: &str, words: &[LyricWordItem], position: f64, p: Palette) -> AnyElement {
    if words.is_empty() {
        return div()
            .child(super::lyrics_state::display_text(text).to_owned())
            .into_any_element();
    }
    div()
        .flex()
        .flex_wrap()
        .children(words.iter().map(|word| {
            let progress = ((position - word.start_sec)
                / (word.end_sec - word.start_sec).max(0.001))
            .clamp(0., 1.) as f32;
            div()
                .relative()
                .whitespace_nowrap()
                .child(div().text_color(p.muted).child(word.text.clone()))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .h_full()
                        .w(relative(progress))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_color(p.ink)
                        .child(word.text.clone()),
                )
        }))
        .into_any_element()
}
pub(super) fn measure_line(
    line: &LyricLineModel,
    font_size: f32,
    translation_size: f32,
    width: f32,
    show_translation: bool,
    window: &Window,
) -> f32 {
    let mut height = 0.;
    let has_voice_translation = line
        .voices
        .iter()
        .any(|voice| translation(&voice.translation).is_some());
    if line.voices.is_empty() {
        height += measure(
            super::lyrics_state::display_text(&line.text),
            font_size,
            font_size * 1.55,
            width,
            window,
        );
    } else {
        for voice in &line.voices {
            let size = font_size * voice_scale(voice);
            height += measure(
                super::lyrics_state::display_text(&voice.text),
                size,
                size * 1.55,
                width,
                window,
            );
            if show_translation && let Some(text) = translation(&voice.translation) {
                height += 6.
                    + measure(
                        text,
                        translation_size,
                        translation_size * 1.65,
                        width,
                        window,
                    );
            }
        }
    }
    if show_translation
        && !has_voice_translation
        && let Some(text) = translation(&line.translation)
    {
        height += 6.
            + measure(
                text,
                translation_size,
                translation_size * 1.65,
                width,
                window,
            );
    }
    height
}
impl RhineView {
    pub(super) fn lyric_row(
        &self,
        line: &LyricLineModel,
        index: usize,
        y: f32,
        height: f32,
        viewport: f32,
        hot: bool,
        opacity: f32,
        font_size: f32,
        translation_size: f32,
        portrait: bool,
        s: f32,
        position: f64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::from_tone(self.preferences.theme);
        let contents = || {
            let mut text = div()
                .flex_1()
                .min_w_0()
                .text_size(px(font_size))
                .line_height(px(font_size * 1.55))
                .font_weight(FontWeight(450.))
                .text_color(if hot { p.ink } else { p.muted });
            let translated = self.translated;
            let translation_node = |text: &str| {
                div()
                    .mt(px(6.))
                    .text_size(px(translation_size))
                    .line_height(px(translation_size * 1.65))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(p.muted)
                    .child(text.to_owned())
            };
            if line.voices.is_empty() {
                text = text.child(text_layer(&line.text, &line.words, position, p));
            } else {
                for voice in &line.voices {
                    let size = font_size * voice_scale(voice);
                    text = text.child(
                        div()
                            .text_size(px(size))
                            .line_height(px(size * 1.55))
                            .child(text_layer(&voice.text, &voice.words, position, p)),
                    );
                    if translated && let Some(value) = translation(&voice.translation) {
                        text = text.child(translation_node(value));
                    }
                }
            }
            if translated
                && !line
                    .voices
                    .iter()
                    .any(|voice| translation(&voice.translation).is_some())
                && let Some(value) = translation(&line.translation)
            {
                text = text.child(translation_node(value));
            }
            div()
                .w_full()
                .flex()
                .items_start()
                .pl(px(if portrait { 14. } else { 16. }))
                .pr(px(if portrait { 8. } else { 18. }))
                .child(
                    div()
                        .w(px(if portrait { 56. } else { 76. * s }))
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .pt(px(if portrait { 9. } else { 12. * s }))
                        .text_size(px(if portrait { 8. } else { 9. * s }))
                        .text_color(if hot { p.accent } else { p.muted })
                        .child(format!(
                            "{:03} / {}",
                            index + 1,
                            line.start_sec.map_or("TEXT".into(), time)
                        )),
                )
                .child(text)
        };
        let id = format!("rhine-lyric-{}", line.row_key);
        let node = if let Some(start) = line.start_sec.filter(|t| t.is_finite()) {
            self.button(id, "", UiAction::Seek(start), cx)
        } else {
            let audit = id.clone();
            div()
                .on_children_prepainted(move |b, _, cx| {
                    twilight_ui::audit::record(audit.clone(), b, cx)
                })
                .id(SharedString::from(id))
        };
        let mut node = node
            .absolute()
            .top(px(y))
            .left_0()
            .right(px(10.))
            .h(px(height))
            .px_0()
            .py_0()
            .opacity(opacity);
        // The CSS mask fades the ink, not the scene behind it. Clip the ink into
        // disjoint strips only at the two viewport edges. The center paints once;
        // all strips share the same text shaping cache and one logical click target.
        for (top, bottom, alpha) in fade_bands(y, height, viewport) {
            node = node.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(top))
                    .h(px(bottom - top))
                    .overflow_hidden()
                    .opacity(alpha)
                    .child(div().absolute().top(px(-top)).w_full().child(contents())),
            );
        }
        node.into_any_element()
    }
}
/// CSS gradient in viewport coordinates: transparent, opaque at 7%,
/// opaque at 82%, transparent at the bottom. Snap bands to the viewport
/// (rather than to a moving row) so neighboring rows share the same fade.
fn fade_bands(y: f32, height: f32, viewport: f32) -> impl Iterator<Item = (f32, f32, f32)> {
    let a = viewport * 0.07;
    let b = viewport * 0.82;
    let start = y.max(0.);
    let end = (y + height).min(viewport);
    let mut at = start;
    std::iter::from_fn(move || {
        if at >= end {
            return None;
        }
        let next = if at < a {
            ((at / 6.).floor().mul_add(6., 6.)).min(a)
        } else if at < b {
            b
        } else {
            (((at - b) / 6.).floor().mul_add(6., 6.) + b).max(at + 0.01)
        };
        let bottom = next.min(end);
        let mid = (at + bottom) * 0.5;
        let alpha = (mid / a)
            .min((viewport - mid) / (viewport - b))
            .clamp(0., 1.);
        let strip = (at - y, bottom - y, alpha);
        at = bottom;
        Some(strip)
    })
}

#[cfg(test)]
mod tests {
    use super::fade_bands;
    #[test]
    fn clips_only_visible_ink_and_batches_the_opaque_center() {
        let top: Vec<_> = fade_bands(-10., 40., 100.).collect();
        assert_eq!(top.first().unwrap().0, 10.);
        assert!(top.first().unwrap().2 < 1.);
        assert_eq!(top.last().unwrap().1, 40.);
        assert_eq!(
            fade_bands(20., 40., 100.).collect::<Vec<_>>(),
            vec![(0., 40., 1.)]
        );
        let bottom: Vec<_> = fade_bands(80., 60., 100.).collect();
        assert_eq!(bottom.last().unwrap().1, 20.);
        assert!(bottom.last().unwrap().2 < 0.2);
        assert!(bottom.windows(2).all(|pair| pair[0].1 == pair[1].0));
    }
}
fn measure(text: &str, size: f32, line_height: f32, width: f32, window: &Window) -> f32 {
    let mut run = window.text_style().to_run(text.len());
    run.font = gpui::font("MiSans");
    window
        .text_system()
        .shape_text(
            text.to_owned().into(),
            px(size),
            &[run],
            Some(px(width.max(1.))),
            None,
        )
        .map(|lines| {
            lines
                .iter()
                .map(|line| (line.wrap_boundaries.len() + 1) as f32 * line_height)
                .sum::<f32>()
        })
        .unwrap_or(line_height)
        .max(line_height)
}
