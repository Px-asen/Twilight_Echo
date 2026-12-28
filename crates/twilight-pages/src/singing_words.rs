//! Playback-sampled word paint. Shape and measure a phrase when its recording or
//! typography changes, not when the clock ticks. Only the atlas sprite parameters
//! change during the sweep; neither the glyph bitmap nor the row is rasterized twice.
use super::{LyricWordItem, LyricsAlign};
use gpui::{
    App, Bounds, Font, GlyphOpacityRamp, GlyphPaintEffect, Hsla, Pixels, RenderOnce, ShapedLine,
    Window, canvas, div, point, prelude::*, px, size,
};
use std::{rc::Rc, time::Instant};
use twilight_gpu_fx::lyric_fx::{
    self as fx, EmphasisStrength, KaraokeMaskPlan, KaraokeWordTiming, LyricDirection as Dir,
    LyricVoiceRole as Role,
};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default)]
pub(super) struct WordClock {
    sample: Option<(f64, bool, f64)>,
    anchor: Option<(Instant, f64)>,
}
impl WordClock {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn at(&mut self, pos: f64, playing: bool, rate: f64, now: Instant) -> f64 {
        let max_lead = 0.25 * rate.max(0.0);
        let predicted = self.anchor.map_or(pos, |(at, v)| {
            let raw = v + if playing {
                now.saturating_duration_since(at).as_secs_f64() * rate
            } else {
                0.
            };
            // Limit prediction to 250 ms of wall time at the current playback rate.
            if playing { raw.min(pos + max_lead) } else { raw }
        });
        if self.sample != Some((pos, playing, rate)) {
            let jump = self.sample.is_none_or(|(p, was, r)| {
                was != playing || r != rate || pos < p || (pos - predicted).abs() > 0.080
            });
            self.sample = Some((pos, playing, rate));
            if !playing || jump {
                self.anchor = Some((now, pos));
                return pos;
            }
        }
        predicted
    }
}
#[derive(Debug, PartialEq)]
enum Chunk {
    Space(String),
    Word(Vec<LyricWordItem>),
}
fn cjk(c: char) -> bool {
    matches!(c as u32,0x800..=0x9ffc|0xf900..=0xfaff|0x20000..=0x323af)
}
fn chunks(words: &[LyricWordItem]) -> Vec<Chunk> {
    let mut out = vec![];
    let mut group: Vec<LyricWordItem> = vec![];
    let flush = |out: &mut Vec<Chunk>, g: &mut Vec<LyricWordItem>| {
        if !g.is_empty() {
            out.push(Chunk::Word(std::mem::take(g)))
        }
    };
    for w in words {
        let mut at = 0;
        let mut last_space = None;
        let mut pieces = vec![];
        for (i, c) in w.text.char_indices() {
            let sp = c.is_whitespace();
            if last_space.is_some_and(|old| old != sp) {
                pieces.push(&w.text[at..i]);
                at = i
            }
            last_space = Some(sp);
        }
        if at < w.text.len() {
            pieces.push(&w.text[at..]);
        }
        let len = pieces
            .iter()
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.encode_utf16().count())
            .sum::<usize>()
            .max(1) as f64;
        let span = w.end_sec - w.start_sec;
        let mut used = 0.;
        for part in pieces {
            if part.trim().is_empty() {
                flush(&mut out, &mut group);
                out.push(Chunk::Space(part.into()));
                continue;
            }
            let start = w.start_sec + span * used / len;
            used += part.encode_utf16().count() as f64;
            let item = LyricWordItem {
                text: part.into(),
                start_sec: start,
                end_sec: w.start_sec + span * used / len,
            };
            let closing = part
                .chars()
                .all(|c| "、。，！？；：）」』】》〉〕”’～…—.!?,;:)]".contains(c));
            let opening = !group.is_empty()
                && group
                    .iter()
                    .all(|w| w.text.chars().all(|c| "（「『【《〈〔“‘([<{".contains(c)));
            if !closing && !opening && part.chars().any(cjk) {
                flush(&mut out, &mut group)
            }
            group.push(item);
        }
    }
    flush(&mut out, &mut group);
    out
}
fn emphasize(text: &str, duration: f64) -> bool {
    duration * 1000. >= fx::EMPHASIS_MIN_DURATION_MS
        && (text.chars().all(cjk)
            || (2..=fx::EMPHASIS_MAX_LATIN_LENGTH).contains(&text.trim().graphemes(true).count()))
}
#[derive(Clone, PartialEq)]
struct TypeKey {
    font: Font,
    em: f32,
    height: f32,
    tracking: f32,
    dir: Dir,
    role: Role,
    emphasis: bool,
}
struct Piece {
    line: ShapedLine,
    advance: f32,
    n: usize,
}
struct Syl {
    index: usize,
    text: LyricWordItem,
    pieces: Vec<Piece>,
    width: f32,
    strength: Option<EmphasisStrength>,
}
enum BoxRun {
    Space(f32),
    Group { syllables: Vec<Syl>, width: f32 },
}
struct Phrase {
    words: std::sync::Arc<[LyricWordItem]>,
    key: TypeKey,
    runs: Vec<BoxRun>,
    plans: Vec<Option<KaraokeMaskPlan>>,
    start: f64,
    end: f64,
}
impl Phrase {
    fn shape(words: std::sync::Arc<[LyricWordItem]>, key: TypeKey, window: &Window) -> Self {
        let chunks = chunks(&words);
        let last = chunks.iter().rposition(|c| matches!(c, Chunk::Word(_)));
        let mut runs = vec![];
        let mut measured = vec![];
        let shape = |s: &str| {
            let mut run = window.text_style().to_run(s.len());
            run.font = key.font.clone();
            window
                .text_system()
                .shape_line(s.to_owned().into(), px(key.em), &[run], None)
        };
        let first = words
            .iter()
            .map(|w| w.start_sec)
            .reduce(f64::min)
            .unwrap_or(0.);
        let end = words.iter().map(|w| w.end_sec).fold(first, f64::max);
        for (index, c) in chunks.into_iter().enumerate() {
            match c {
                Chunk::Space(s) => runs.push(BoxRun::Space(
                    shape(&s).width.as_f32() + key.tracking * s.graphemes(true).count() as f32,
                )),
                Chunk::Word(items) => {
                    let from = items
                        .iter()
                        .map(|w| w.start_sec)
                        .fold(f64::INFINITY, f64::min);
                    let to = items.iter().map(|w| w.end_sec).fold(from, f64::max);
                    let joined = items.iter().map(|w| w.text.as_str()).collect::<String>();
                    let split = key.emphasis
                        && key.role == Role::Lead
                        && joined.graphemes(true).count() <= 24
                        && (emphasize(&joined, to - from)
                            || items
                                .iter()
                                .any(|w| emphasize(&w.text, w.end_sec - w.start_sec)));
                    let strength = split.then(|| {
                        fx::compute_emphasis_strength((to - from) * 1000., Some(index) == last)
                    });
                    let mut syllables = vec![];
                    let mut width = 0.;
                    for item in items {
                        let clusters = item.text.graphemes(true).collect::<Vec<_>>();
                        // Electron makes one inline box per grapheme only for an emphasized lead.
                        // Otherwise the complete syllable is shaped together (including joined Arabic).
                        let strings = if split {
                            clusters.clone()
                        } else {
                            vec![item.text.as_str()]
                        };
                        let mut pieces = vec![];
                        let mut w = 0.;
                        for part in strings {
                            let line = shape(part);
                            let n = part.graphemes(true).count();
                            let advance = line.width.as_f32() + key.tracking * n as f32;
                            w += advance;
                            pieces.push(Piece { line, advance, n });
                        }
                        let i = measured.len();
                        measured.push(KaraokeWordTiming {
                            time_sec: item.start_sec,
                            end_time_sec: item.end_sec,
                            width_px: f64::from(w),
                            height_px: f64::from(key.height),
                            padding_px: f64::from(key.em * 0.35),
                        });
                        width += w;
                        syllables.push(Syl {
                            index: i,
                            text: item,
                            pieces,
                            width: w,
                            strength,
                        });
                    }
                    runs.push(BoxRun::Group { syllables, width });
                }
            }
        }
        let plans = if key.emphasis {
            fx::build_karaoke_line_mask_plans(
                &measured,
                first,
                end,
                key.dir,
                fx::DEFAULT_WORD_FADE_WIDTH,
            )
        } else {
            vec![None; measured.len()]
        };
        Self {
            key,
            words,
            runs,
            plans,
            start: first,
            end,
        }
    }
    fn widest_space(&self) -> f32 {
        let spaces = self.runs.iter().map(|r| if let BoxRun::Space(w) = r { *w } else { 0. });
        spaces.fold(0., f32::max)
    }
}
/// How far a word moves while it is sung, in ems, and how faint it is before.
#[derive(Clone, Copy, Debug)]
pub(super) struct Feel {
    pub unsung: f32,
    pub rise: f64,
    pub secondary_rise: f64,
    /// Held words: growth, spread between letters, extra lift and glow at full emphasis.
    pub growth: f64,
    pub spread: f64,
    pub lift: f64,
    pub glow: f64,
    /// Share of the movement still held; a line that is over lets its words back down.
    pub held: f32,
    /// Words finish rising after the line's last timestamp instead of freezing on it.
    pub follow_through: bool,
    /// Spaces stay at the end of a wrapped row instead of indenting the next one.
    pub hanging_spaces: bool,
}
impl Default for Feel {
    fn default() -> Self {
        Self {
            unsung: 0.32,
            rise: fx::FLOAT_RISE_EM,
            secondary_rise: fx::FLOAT_SECONDARY_RISE_EM,
            growth: fx::EMPHASIS_SCALE_GAIN,
            spread: 0.012,
            lift: fx::EMPHASIS_LIFT_EM,
            glow: 1.,
            held: 1.,
            follow_through: false,
            hanging_spaces: false,
        }
    }
}
#[derive(IntoElement)]
pub(super) struct SingingWords {
    pub id: String,
    pub words: std::sync::Arc<[LyricWordItem]>,
    pub role: Role,
    pub dir: Dir,
    pub align: LyricsAlign,
    pub time: f64,
    pub moving: bool,
    pub animated: bool,
    pub sweep: bool,
    pub karaoke_ink: Hsla,
    pub em: f32,
    pub height: f32,
    pub tracking: f32,
    pub scale: f32,
    pub feel: Feel,
}
impl RenderOnce for SingingWords {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if let Some(context) = twilight_ui::native_style_scope::current(window, cx) {
            let style = context.current_style();
            self.em = window.text_style().font_size.to_pixels(window.rem_size()).as_f32();
            self.height = window.text_style().line_height.to_pixels(px(self.em).into(), window.rem_size()).as_f32();
            if let Some(value) = style.properties.get("letter-spacing") {
                self.tracking = super::lyric_css::length(value, self.em, window).unwrap_or(0.);
            }
            self.align = match window.text_style().text_align {
                gpui::TextAlign::Left => LyricsAlign::Left,
                gpui::TextAlign::Right => LyricsAlign::Right,
                _ => LyricsAlign::Center,
            };
        }
        let cache = window.use_keyed_state(self.id.clone(), cx, |_, _| None::<Rc<Phrase>>);
        let key = TypeKey {
            font: window.text_style().font(),
            em: self.em,
            height: self.height,
            tracking: self.tracking,
            role: self.role,
            dir: self.dir,
            emphasis: self.sweep,
        };
        let phrase = cache
            .read(cx)
            .as_ref()
            .filter(|p| p.key == key && std::sync::Arc::ptr_eq(&p.words, &self.words))
            .cloned()
            .unwrap_or_else(|| {
                let p = Rc::new(Phrase::shape(self.words, key, window));
                cache.update(cx, |old, _| *old = Some(p.clone()));
                p
            });
        let mut line = div().w_full().flex().flex_wrap().items_center();
        line = match self.align {
            LyricsAlign::Left => line.justify_start(),
            LyricsAlign::Center => line.justify_center(),
            LyricsAlign::Right => line.justify_end(),
        };
        let zoom = self.scale;
        let h = self.height;
        let ink = if self.animated && self.sweep {
            self.karaoke_ink
        } else {
            window.text_style().color
        };
        let t = self
            .time
            .clamp(phrase.start.min(phrase.end), phrase.end.max(phrase.start));
        let feel = self.feel;
        let float_time = if feel.follow_through { self.time } else { t };
        if self.moving && self.animated && self.time < phrase.end {
            window.request_animation_frame();
        }
        let audit = cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some();
        // Every word carries the space after it, and the row is one space wider than its place.
        let hang = (feel.hanging_spaces && self.dir == Dir::Ltr).then(|| phrase.widest_space());
        for (i, run) in phrase.runs.iter().enumerate() {
            match run {
                BoxRun::Space(_) if hang.is_some() && i > 0 => {}
                BoxRun::Space(w) => line = line.child(div().w(px(w * zoom)).h(px(h)).flex_none()),
                BoxRun::Group { width, .. } => {
                    let p = phrase.clone();
                    let tail = hang.map_or(0., |space| match phrase.runs.get(i + 1) {
                        Some(BoxRun::Space(w)) => *w,
                        Some(_) => 0.,
                        None => space,
                    });
                    let prefix = audit.then(|| self.id.clone());
                    let animated = self.animated;
                    let sweep = self.sweep && animated;
                    line = line.child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, cx| {
                                let BoxRun::Group { syllables, width } = &p.runs[i] else {
                                    return;
                                };
                                let rtl = p.key.dir == Dir::Rtl;
                                let mut x = if rtl { *width } else { 0. };
                                for s in syllables {
                                    if rtl {
                                        x -= s.width;
                                    }
                                    let left = bounds.origin.x + px(x * zoom);
                                    let elapsed = (t - p.start) * 1000.;
                                    let mut clip = None;
                                    let ramp = if sweep {
                                        p.plans[s.index].as_ref().map(|plan| {
                                            let off = plan.mask_offset_at_ms(elapsed) as f32;
                                            let pad = p.key.em * 0.35;
                                            // Chromium positions both no-repeat mask images
                                            // from the padded box's left edge. A positive RTL
                                            // offset can move the entire image past the glyph.
                                            let full = plan.full_width_px as f32;
                                            let fade = plan.fade_width_px as f32;
                                            let image_left = left + px((off - pad) * zoom);
                                            if rtl {
                                                let mut mask = window.content_mask();
                                                mask.bounds.origin.x = image_left;
                                                mask.bounds.size.width =
                                                    px(((full - off).max(0.)) * zoom);
                                                clip = Some(mask);
                                            }
                                            let start = image_left
                                                + px((full + if rtl { fade } else { 0. }) * zoom);
                                            let end = start
                                                + px((if rtl { -1. } else { 1. })
                                                    * plan.fade_width_px as f32
                                                    * zoom);
                                            GlyphOpacityRamp {
                                                start,
                                                end,
                                                start_alpha: 1.,
                                                end_alpha: feel.unsung,
                                            }
                                        })
                                    } else {
                                        None
                                    };
                                    window.with_content_mask(clip, |window| {
                                        paint_syllable(
                                            s,
                                            &p.key,
                                            left,
                                            bounds.origin.y,
                                            float_time,
                                            feel,
                                            zoom,
                                            ramp,
                                            ink,
                                            animated,
                                            window,
                                        )
                                    });
                                    if let Some(prefix) = &prefix {
                                        let mut boxes = vec![Bounds::new(
                                            point(left, bounds.origin.y),
                                            size(px(s.width * zoom), bounds.size.height),
                                        )];
                                        if let Some(r) = ramp {
                                            boxes.push(Bounds::new(
                                                point(r.start, bounds.origin.y),
                                                size(r.end - r.start, bounds.size.height),
                                            ))
                                        }
                                        twilight_ui::audit::record(
                                            format!("{prefix}-{}", s.index),
                                            boxes,
                                            cx,
                                        );
                                    }
                                    if !rtl {
                                        x += s.width;
                                    }
                                }
                            },
                        )
                        .w(px((*width + tail) * zoom))
                        .h(px(h))
                        .flex_none(),
                    );
                }
            }
        }
        match hang {
            Some(space) => div().w_full().flex().child(line.w_auto().flex_1().min_w_0().mr(px(-space * zoom))),
            None => line,
        }
    }
}
fn frame_value(f: f64, eval: impl Fn(f64) -> f64) -> f64 {
    let f = f.clamp(0., 1.) * fx::EMPHASIS_FRAME_COUNT as f64;
    let base = f.floor();
    let fraction = f - base;
    let a = if base == 0. {
        0.
    } else {
        eval(base / fx::EMPHASIS_FRAME_COUNT as f64)
    };
    let b = eval(((base + 1.) / fx::EMPHASIS_FRAME_COUNT as f64).min(1.));
    a + (b - a) * fraction
}
#[allow(clippy::too_many_arguments)]
fn paint_syllable(
    s: &Syl,
    k: &TypeKey,
    left: Pixels,
    top: Pixels,
    time: f64,
    feel: Feel,
    scale: f32,
    ramp: Option<GlyphOpacityRamp>,
    ink: Hsla,
    animated: bool,
    w: &mut Window,
) {
    let age = if animated {
        (time - s.text.start_sec) * 1000.
    } else {
        f64::NEG_INFINITY
    };
    let duration = ((s.text.end_sec - s.text.start_sec) * 1000.).max(fx::FLOAT_MIN_DURATION_MS);
    let lift = -(if k.role == Role::Lead {
        feel.rise
    } else {
        feel.secondary_rise
    }) * fx::cubic_bezier(0., 0., 0.58, 1., (age / duration).clamp(0., 1.))
        * f64::from(feel.held);
    let n = s.pieces.len();
    let rtl = k.dir == Dir::Rtl;
    let mut x = if rtl { s.width } else { 0. };
    for (i, piece) in s.pieces.iter().enumerate() {
        if rtl {
            x -= piece.advance;
        }
        let mut factor = 1.;
        let mut dx = 0.;
        let mut dy = lift as f32 * k.em;
        let mut glow = 0.;
        let mut radius = 0.;
        if animated && let Some(strength) = s.strength {
            let dt = age - strength.duration_ms / 2.5 / n as f64 * i as f64;
            let env = f64::from(feel.held) * frame_value(dt / strength.duration_ms, |u| {
                fx::emphasis_easing(u, fx::EMPHASIS_EASING_MID)
            });
            let float = f64::from(feel.held) * frame_value(
                (dt + fx::EMPHASIS_FLOAT_LEAD_MS)
                    / (strength.duration_ms * fx::EMPHASIS_FLOAT_DURATION_GAIN),
                |u| (u * std::f64::consts::PI).sin(),
            );
            factor += (env * feel.growth * strength.amount) as f32;
            dx = (-env * feel.spread * strength.amount * (n as f64 * 0.5 - i as f64)) as f32 * k.em;
            dy += (-env * feel.lift * strength.amount - float * feel.lift)
                as f32
                * k.em;
            glow = ((env * strength.blur).min(fx::EMPHASIS_GLOW_ALPHA_CAP) * feel.glow) as f32;
            radius = (strength.blur * 0.3).min(0.3) as f32 * k.em * scale;
        }
        let baseline = (piece.line.ascent - piece.line.descent).as_f32() * 0.5;
        let origin = point(
            left + px((x + dx + piece.advance * 0.5 * (1. - factor)) * scale),
            top + px(k.height * 0.5 + (dy + baseline * factor) * scale),
        );
        let effect = GlyphPaintEffect {
            zoom: scale * factor,
            ramp,
        };
        let mut cluster = None;
        let mut cluster_index = 0usize;
        for run in &piece.line.runs {
            for g in &run.glyphs {
                if cluster.replace(g.index).is_some_and(|old| old != g.index) {
                    cluster_index += 1;
                }
                let space = k.tracking * cluster_index.min(piece.n.saturating_sub(1)) as f32;
                let pos = origin
                    + point(
                        (g.position.x + px(space)) * effect.zoom,
                        g.position.y * effect.zoom,
                    );
                if g.is_emoji {
                    let _ = w.paint_emoji_with_effect(pos, run.font_id, g.id, px(k.em), effect);
                    continue;
                }
                if glow > 0.002 {
                    for (x, y) in [(-0.7, -0.7), (0.7, -0.7), (-0.7, 0.7), (0.7, 0.7)] {
                        let _ = w.paint_glyph_with_effect(
                            pos + point(px(x * radius), px(y * radius)),
                            run.font_id,
                            g.id,
                            px(k.em),
                            Hsla::white().opacity(glow * 0.25),
                            effect,
                        );
                    }
                }
                let _ = w.paint_glyph_with_effect(pos, run.font_id, g.id, px(k.em), ink, effect);
            }
        }
        if !rtl {
            x += piece.advance;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn word(s: &str, start: f64, end: f64) -> LyricWordItem {
        LyricWordItem {
            text: s.into(),
            start_sec: start,
            end_sec: end,
        }
    }
    #[test]
    fn chunks_preserve_spaces_syllables_and_cjk_punctuation() {
        let c = chunks(&[
            word("lo", 0., 0.5),
            word("ve 星", 0.5, 2.),
            word("！", 2., 2.2),
            word("光", 2.2, 3.),
        ]);
        assert!(
            matches!(&c[0],Chunk::Word(w) if w.len()==2&&w[1].text=="ve"&&(w[1].end_sec-1.5).abs()<0.0001)
        );
        assert_eq!(c[1], Chunk::Space(" ".into()));
        assert!(
            matches!(&c[2],Chunk::Word(w) if w.iter().map(|w|w.text.as_str()).collect::<String>()=="星！")
        );
        assert!(emphasize("e\u{301}cho", 1.2));
        assert!(!emphasize("longword", 2.));
    }
    #[test]
    fn clock_freezes_pauses_and_resets_on_seek_and_rate_change() {
        use std::time::Duration;
        let mut c = WordClock::default();
        let n = Instant::now();
        assert_eq!(c.at(2., true, 1., n), 2.);
        assert_eq!(c.at(2., true, 1., n + Duration::from_millis(250)), 2.25);
        assert_eq!(c.at(2.2, false, 1., n + Duration::from_secs(1)), 2.2);
        assert_eq!(c.at(2.2, false, 1., n + Duration::from_secs(3)), 2.2);
        assert_eq!(c.at(0., true, 1.5, n + Duration::from_secs(4)), 0.);
        assert_eq!(c.at(0., true, 1.5, n + Duration::from_millis(4100)), 0.1 * 1.5);
        assert_eq!(c.at(0., true, 1.5, n + Duration::from_secs(5)), 0.375);
        // A fresh position after buffering reanchors interpolation, including a backward seek.
        assert_eq!(c.at(0.5, true, 1.5, n + Duration::from_secs(6)), 0.5);
        assert_eq!(c.at(0.5, true, 1.5, n + Duration::from_millis(6125)), 0.6875);
        assert_eq!(c.at(0.1, true, 1.5, n + Duration::from_secs(7)), 0.1);
    }
}
