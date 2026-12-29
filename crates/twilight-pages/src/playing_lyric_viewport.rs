//! The lyric row is measured once for each layout (normal and active). Position is
//! independent of measurement: scrolling moves the springs, not the audio playhead.
use super::*;
use gpui::{App, Div, ScrollEvent};
use std::time::{Duration, Instant};

const GAP: f64 = 10.0;
const PAINT_MARGIN: f64 = 40.;
const MEASURE_MARGIN: f64 = 160.;
const BROWSE_BATCH: usize = 12;
const HEADER: f32 = 56.;
const BROWSE_RESET: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, PartialEq)]
struct FrameKey {
    time: f64,
    reserved: f64,
    offset: f64,
    revision: u64,
    playing: bool,
    motion: bool,
    browsing: bool,
    browse_revision: u64,
}

#[derive(Default)]
pub(super) struct Viewport {
    pub clock: super::singing_words::WordClock,
    word_position: f64,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub bar_height: f64,
    /// The bar has no backing of its own, so lyrics must not run behind it.
    pub bar_see_through: bool,
    pub(super) revision: u64,
    last_key: Option<FrameKey>,
    moving: bool,
    pub offset: f64,
    pub snap: bool,
    pub browse_until: Option<Instant>,
    pub browse_revision: u64,
    measured: Vec<[Option<f64>; 2]>,
    browse_timer: Option<gpui::Task<()>>,
    last_frame: Option<Instant>,
    position: Option<f64>,
    stylesheet: Option<Arc<twilight_theme::native_style::NativeStylesheet>>,
    theme_values: Option<Box<twilight_theme::ResolvedThemeRuntime>>,
    mask: twilight_gpu_fx::lyric_viewport_mask::LyricViewportMaskCache,
}
impl Viewport {
    pub fn refresh_style(&mut self, cx: &App) {
        let theme = twilight_ui::ActiveThemeState::try_global(cx).map(|t| t.playback_theme());
        let sheet = theme.and_then(|v| v.workshop_runtime.as_ref()).map(|v| v.native_stylesheet.clone());
        let values = theme.map(|v| &v.runtime);
        // Preserve declaration order without serializing the theme on every lyric frame.
        let same_values = match (self.theme_values.as_deref(), values) {
            (Some(a), Some(b)) => a.data_attributes.iter().eq(b.data_attributes.iter())
                && a.css_variables.iter().eq(b.css_variables.iter()),
            (None, None) => true,
            _ => false,
        };
        let same_sheet = match (&self.stylesheet, &sheet) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b), (None, None) => true, _ => false,
        };
        if !same_sheet || !same_values {
            self.stylesheet = sheet;
            self.theme_values = values.map(|runtime| Box::new(runtime.clone()));
            self.invalidate();
        }
    }
    pub fn invalidate(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.measured.clear();
        self.snap = true;
    }
    /// How much of the lyric box, which ends `bottom` above the window edge, such a bar covers.
    fn covered(&self, bottom: f32) -> f32 {
        if self.bar_see_through { (self.bar_height as f32 - bottom).max(0.) } else { 0. }
    }
    pub fn browsing(&self) -> bool {
        self.browse_until.is_some()
    }
    fn browse_by(&mut self, delta: f64, boundary: [f64; 2], now: Instant) -> Instant {
        self.offset = (self.offset + delta).clamp(boundary[0], boundary[1].max(boundary[0]));
        self.browse_revision = self.browse_revision.wrapping_add(1);
        let until = now + BROWSE_RESET;
        self.browse_until = Some(until);
        until
    }
    pub fn line_height(
        &self,
        index: usize,
        line: &LyricLineModel,
        m: &PlayingMusicViewModel,
        hot: bool,
    ) -> f64 {
        if let Some(h) = self.measured.get(index).and_then(|v| v[usize::from(hot)]) {
            return h + GAP;
        }
        let styles = &m.appearance.styles;
        let style = if hot { &styles.active } else { &styles.normal };
        let gap = 5. + m.appearance.translation_spacing.max(2.);
        let mut h = 26. + style.font_size * style.line_height;
        for (shown, layer) in [
            (
                m.show_translation && line.translation.is_some(),
                &styles.translation,
            ),
            (
                m.show_romanization && line.romanization.is_some(),
                &styles.romanization,
            ),
        ] {
            if shown {
                h += gap + layer.font_size * layer.line_height;
            }
        }
        h.round() + GAP
    }
    fn near_viewport(&self, top: f64, row_height: f64, margin: f64) -> bool {
        top + row_height >= -margin && top <= self.height.unwrap_or_default() + margin
    }

    fn needs_measurement(&self, i: usize, hot: bool, layout_hot: bool, next: usize) -> bool {
        let heights = self.measured.get(i).copied().unwrap_or_default();
        // Measure the active row's resting style and the next row's active
        // style before the handoff, not every visible row's future highlight.
        heights[usize::from(hot)].is_none()
            && (hot == layout_hot
                || ((!hot || i == next) && heights[usize::from(layout_hot)].is_some()))
    }

    // A wheel delta is relative to the playback anchor. Only the heights between
    // it and the destination affect the scroll distance. Bound work for large jumps.
    fn measure_on_path(&self, top: f64, height: f64, remaining: &mut usize) -> bool {
        if *remaining == 0 || !self.browsing() {
            return false;
        }
        let bottom = self.height.unwrap_or_default();
        let between = if self.offset > 0. {
            top < 0. && top + height >= -self.offset
        } else {
            top > bottom && top <= bottom - self.offset
        };
        if between {
            *remaining -= 1;
        }
        between
    }

    fn resize(&mut self, w: f64, h: f64, max_width: f64) -> bool {
        if self.width == Some(w) && self.height == Some(h) {
            return false;
        }
        // Workshop rules can replace max-width and change wrapping at media
        // breakpoints. Only the built-in list has a known width cap.
        if self.width != Some(w) && (self.stylesheet.is_some()
            || self.width.is_none_or(|old| old.min(max_width) != w.min(max_width)))
        {
            self.invalidate();
        }
        self.width = Some(w);
        self.height = Some(h);
        self.snap = true;
        true
    }
    #[cfg(test)]
    fn size(&mut self, w: f64, h: f64) -> bool {
        self.resize(w, h, f64::INFINITY)
    }
    fn measure(&mut self, index: usize, hot: bool, height: f64) -> bool {
        if self.measured.len() <= index {
            self.measured.resize(index + 1, [None; 2]);
        }
        let slot = &mut self.measured[index][usize::from(hot)];
        let h = Some(height.round());
        if *slot == h {
            return false;
        }
        *slot = h;
        self.revision = self.revision.wrapping_add(1);
        true
    }
}

fn color(input: &str, fallback: Hsla) -> Hsla {
    input
        .strip_prefix('#')
        .filter(|s| s.len() == 6)
        .and_then(|s| u32::from_str_radix(s, 16).ok())
        .map(|v| rgb(v).into())
        .unwrap_or(fallback)
}
fn style_text(mut el: Div, style: &LyricsTextStyle, scale: f64, default: Hsla) -> Div {
    let ink = if style.color_mode == LyricsColorMode::Custom {
        color(&style.color, default)
    } else {
        default
    };
    el = el
        .text_size(px((style.font_size * scale) as f32))
        .line_height(px((style.font_size * style.line_height) as f32))
        .font_weight(FontWeight(f32::from(style.font_weight)))
        .text_color(ink)
        .opacity((style.opacity / 100.) as f32)
        .when(style.italic, |d| d.italic());
    el = match style.align {
        LyricsAlign::Left => el.text_left(),
        LyricsAlign::Right => el.text_right(),
        LyricsAlign::Center => el.text_center(),
    };
    match chosen_font(style) {
        Some(family) => el.font_family(family),
        None => el,
    }
}
/// The face picked for a lyric layer, or none when it follows the interface.
pub(super) fn chosen_font(style: &LyricsTextStyle) -> Option<gpui::SharedString> {
    Some(match style.font_family {
        LyricsFontFamily::Custom if !style.custom_font_family.is_empty() => {
            style.custom_font_family.clone().into()
        }
        LyricsFontFamily::Inter => "Inter".into(),
        LyricsFontFamily::System => "Segoe UI".into(),
        LyricsFontFamily::Lxgw => "LXGW WenKai".into(),
        LyricsFontFamily::Sarasa => "Sarasa Gothic SC".into(),
        LyricsFontFamily::Comic => "Comic Sans MS".into(),
        _ => return None,
    })
}

/// A row's size as its spring moves it. Text is rasterized at `rest`, one of a few settled
/// sizes, and only zoomed on the way there; rasterizing `now` would leave a set of glyph
/// bitmaps behind for every animation frame.
#[derive(Clone, Copy)]
struct RowScale {
    now: f64,
    rest: f64,
}
impl RowScale {
    fn zoom(self) -> f32 {
        let zoom = (self.now / self.rest) as f32;
        // A settled spring stops just short of its target; draw those glyphs unscaled.
        if (zoom - 1.).abs() < 0.0005 { 1. } else { zoom }
    }
}
fn letters(id: String, text: &str, style: &LyricsTextStyle, scale: RowScale) -> crate::home_text::TrackedText {
    crate::home_text::TrackedText::new(id, text.to_owned())
        .tracking(px((style.font_size * style.letter_spacing) as f32))
        .css_tracking()
        .fractional_line_height()
        .line_clamp(usize::MAX)
        .zoom(scale.zoom())
}

fn tracked(text: &str, style: &LyricsTextStyle) -> Div {
    use unicode_segmentation::UnicodeSegmentation;
    if style.letter_spacing.abs() < 0.0001 {
        return div().child(text.to_owned());
    }
    let mut d = div().w_full().flex().flex_wrap();
    d = match style.align {
        LyricsAlign::Left => d.justify_start(),
        LyricsAlign::Center => d.justify_center(),
        LyricsAlign::Right => d.justify_end(),
    };
    for word in text.split_word_bounds() {
        // Preserve connected-script shaping inside a word.
        if word.chars().any(|c| matches!(c, '\u{590}'..='\u{8ff}')) {
            d = d.child(
                div()
                    .mr(px((style.font_size * style.letter_spacing) as f32))
                    .child(word.to_owned()),
            );
        } else {
            for g in word.graphemes(true) {
                d = d.child(
                    div()
                        .mr(px((style.font_size * style.letter_spacing) as f32))
                        .child(g.to_owned()),
                );
            }
        }
    }
    d
}
/// `copy` draws the text again for each offset of the highlight ring.
fn decorate<E: IntoElement>(
    id: String,
    copy: impl Fn(usize) -> E,
    style: &LyricsTextStyle,
    scale: f64,
    ink: Hsla,
    letters: Div,
    active: bool,
) -> Div {
    let mut d = style_text(div().w_full().relative().rounded(px(9.)), style, scale, ink);
    let tint = color(&style.background_color, Hsla::transparent_black())
        .opacity((style.background_opacity / 100.) as f32);
    d = match style.background_style {
        LyricsBackgroundStyle::Solid => d.bg(tint),
        LyricsBackgroundStyle::Gradient => d.bg(gpui::linear_gradient(
            135.,
            gpui::linear_color_stop(tint, 0.),
            gpui::linear_color_stop(tint.opacity(0.), 1.),
        )),
        LyricsBackgroundStyle::Glass => {
            if active {
                d = d.child(twilight_ui::BackdropBlur::new(id, px(16.)).rounded_filter(px(9.), 1.3))
            }
            d.child(div().absolute().inset_0().rounded(px(9.)).bg(tint))
        }
        _ => d,
    };
    let intensity = style.highlight_intensity as f32 / 100.;
    let (radius, offset, strength) = match style.highlight_effect {
        LyricsHighlightEffect::None => (0., 0., 0.),
        LyricsHighlightEffect::Outline => (0.3 + intensity * 1.2, 0., 0.9),
        LyricsHighlightEffect::Glow => (1. + 2. * intensity, 0., 0.23 + intensity * 0.18),
        LyricsHighlightEffect::Shadow => (2. + intensity * 4., 3., 0.09 + intensity * 0.15),
    };
    if radius > 0. {
        let high = color(&style.highlight_color, Hsla::white()).opacity(strength);
        for (i, (x, y)) in [
            (1., 0.),
            (-1., 0.),
            (0., 1.),
            (0., -1.),
            (0.7, 0.7),
            (-0.7, 0.7),
            (0.7, -0.7),
            (-0.7, -0.7),
        ]
        .into_iter()
        .enumerate()
        {
            d = d.child(
                div()
                    .absolute()
                    .top(px(offset + y * radius))
                    .left(px(x * radius))
                    .w_full()
                    .text_color(high)
                    .child(copy(i)),
            );
        }
    }
    d.child(letters)
}
pub(super) fn styled_label(
    id: String,
    text: &str,
    style: &LyricsTextStyle,
    scale: f64,
    ink: Hsla,
    active: bool,
) -> Div {
    decorate(id, |_| tracked(text, style), style, scale, ink, tracked(text, style), active)
}
/// Customizer sample of a sung lead line, painted by the page's word renderer.
pub(super) fn singing_label(
    id: String,
    text: &str,
    words: Arc<[LyricWordItem]>,
    style: &LyricsTextStyle,
    karaoke_ink: Hsla,
    sweep: bool,
    now: f64,
) -> Div {
    let em = style.font_size.clamp(12., 48.);
    let letters = div().w_full().child(super::singing_words::SingingWords {
        id: format!("{id}-words"),
        words,
        role: LyricVoiceRole::Lead,
        dir: LyricDirection::Ltr,
        align: style.align,
        time: now,
        moving: false,
        animated: true,
        sweep,
        karaoke_ink,
        em: em as f32,
        height: (em * style.line_height) as f32,
        tracking: (em * (style.letter_spacing + 0.012)) as f32,
        scale: 1.,
        feel: Default::default(),
    });
    decorate(id, |_| tracked(text, style), style, 1., Hsla::white(), letters, true)
}
#[derive(Clone, Copy)]
struct PlaybackPaint {
    now: f64,
    full: bool,
    playing: bool,
    sweep: bool,
    karaoke_ink: Hsla,
    dir: LyricDirection,
}
#[allow(clippy::too_many_arguments)]
fn primary(
    id: String,
    text: &str,
    words: &[LyricWordItem],
    style: &LyricsTextStyle,
    scale: RowScale,
    ink: Hsla,
    active: bool,
    phase: PlaybackPaint,
    role: LyricVoiceRole,
    classes: &[&str],
    target: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) -> gpui::AnyElement {
    let mut node = lyric_css::content(classes);
    if !words.is_empty() {
        if !node.classes.iter().any(|v| v == "lyric-text") { node.classes.push("lyric-text".into()); }
        node.classes.push("lyric-text--words".into());
        node.attributes.insert(lyric_css::WORD_COMPONENT.into(), String::new());
    }
    if let Some(target) = target { node = lyric_css::settings(node, style, target); }
    let audit = format!("{id}-style");
    let ring = id.clone();
    let copy = |i: usize| letters(format!("{ring}-ring-{i}"), text, style, scale).decorative();
    if words.is_empty() || text.is_empty() {
        let line = div().w_full().child(letters(format!("{id}-text"), text, style, scale));
        return lyric_css::text(decorate(id, copy, style, scale.rest, ink, line, active), node, audit).into_any_element();
    }
    let em = style.font_size.clamp(12., 48.);
    let data = window.use_keyed_state(format!("{id}-words"), cx, |_, _| {
        std::sync::Arc::<[LyricWordItem]>::from(words)
    });
    if data.read(cx).as_ref() != words {
        data.update(cx, |v, _| *v = words.into());
    }
    let line = div().w_full().child(super::singing_words::SingingWords {
        id: id.clone(),
        words: data.read(cx).clone(),
        role,
        dir: phase.dir,
        align: style.align,
        time: phase.now,
        moving: phase.playing,
        animated: active && phase.full,
        sweep: phase.sweep && phase.full,
        karaoke_ink: phase.karaoke_ink,
        em: em as f32,
        height: (em * style.line_height) as f32,
        tracking: (em
            * (style.letter_spacing
                + if active && role == LyricVoiceRole::Lead {
                    0.012
                } else {
                    0.
                })) as f32,
        scale: scale.now as f32,
        feel: Default::default(),
    });
    lyric_css::text(decorate(id, copy, style, scale.rest, ink, line, active), node, audit).into_any_element()
}
fn voice_active(v: &LyricVoiceLayerModel, line: &LyricLineModel, t: f64) -> bool {
    let Some(start) = v.start_sec.or(line.start_sec) else {
        return false;
    };
    let end = v
        .words
        .iter()
        .map(|w| w.end_sec)
        .chain(v.end_sec)
        .filter(|e| e.is_finite() && *e > start)
        .max_by(f64::total_cmp);
    t >= start && end.is_none_or(|e| t < e)
}
#[derive(Clone, Copy)]
struct Reveal {
    to: bool,
    from: f32,
    since: Instant,
}
impl Reveal {
    fn value(&self, now: Instant, duration: f64) -> f32 {
        let u = (now.saturating_duration_since(self.since).as_secs_f64() / duration).clamp(0., 1.);
        self.from
            + (f32::from(self.to) - self.from)
                * twilight_gpu_fx::lyric_fx::cubic_bezier(0.22, 1., 0.36, 1., u) as f32
    }
}
#[allow(clippy::too_many_arguments)]
fn body(
    line: &LyricLineModel,
    index: usize,
    hot: bool,
    scale: RowScale,
    m: &PlayingMusicViewModel,
    styles: &LyricsLayerStyles,
    phase: PlaybackPaint,
    window: &mut Window,
    cx: &mut App,
) -> gpui::AnyElement {
    let mut lead = if hot {
        styles.active.clone()
    } else {
        styles.normal.clone()
    };
    lead.background_style = LyricsBackgroundStyle::None;
    if hot {
        lead.color_mode = LyricsColorMode::Theme;
        if line.words.is_empty() {
            lead.highlight_effect = LyricsHighlightEffect::None;
        }
    }
    let mut row = div().w_full().flex().flex_col().gap(px(5.));
    let ink = if hot {
        rgb(0xffffff).into()
    } else {
        rgba(0xffffff82).into()
    };
    let prefix = format!("pm-song-{index}-{}", if hot { "active" } else { "normal" });
    if line.voices.is_empty() {
        let main = primary(
            format!("{prefix}-0-main"),
            &line.text,
            &line.words,
            &lead,
            scale,
            ink,
            hot,
            phase,
            LyricVoiceRole::Lead,
            &["lyric-text"],
            None,
            window,
            cx,
        );
        row = row.child(lyric_css::surface(div().w_full().child(
            lyric_css::surface(div().w_full().child(main), lyric_css::content(&["lyric-voice", "lyric-voice--lead"]))
        ), lyric_css::content(&["lyric-lane", "lyric-lane--center"])));
    } else {
        let mut sorted = line.voices.iter().enumerate().collect::<Vec<_>>();
        let lane = |v: &LyricVoiceLayerModel| match v.lane {
            LyricVoiceLane::Start => 0,
            LyricVoiceLane::Center => 1,
            LyricVoiceLane::End => 2,
        };
        let rank = |r: LyricVoiceRole| match r {
            LyricVoiceRole::Lead => 0,
            LyricVoiceRole::Background => 1,
            LyricVoiceRole::Harmony => 2,
        };
        sorted.sort_by(|(_, a), (_, b)| {
            lane(a)
                .cmp(&lane(b))
                .then_with(|| rank(a.role).cmp(&rank(b.role)))
                .then_with(|| {
                    a.start_sec
                        .unwrap_or(f64::INFINITY)
                        .total_cmp(&b.start_sec.unwrap_or(f64::INFINITY))
                })
                .then_with(|| a.voice_key.cmp(&b.voice_key))
        });
        let dynamic = sorted
            .iter()
            .filter(|(_, v)| !v.words.is_empty())
            .take(4)
            .map(|(i, _)| *i)
            .collect::<Vec<_>>();
        let lane_box = || div().min_w_0().flex_1().flex().flex_col().gap(px(4.));
        let (mut left, mut center, mut right) = (lane_box(), lane_box(), lane_box());
        let (mut has_l, mut has_c, mut has_r) = (false, false, false);
        for (i, v) in sorted {
            let physical = physical_lane(v.lane, phase.dir);
            let supporting = v.role != LyricVoiceRole::Lead;
            let mut st = if supporting {
                styles.harmony.clone()
            } else {
                lead.clone()
            };
            st.align = match physical {
                LyricVoiceLane::Center => st.align,
                LyricVoiceLane::Start => LyricsAlign::Left,
                LyricVoiceLane::End => LyricsAlign::Right,
            };
            // The backing singer's opacity wraps BOTH main and auxiliary lines.
            // The auxiliary also has its own layer opacity, as in the source.
            let voice_opacity = if supporting {
                let opacity = st.opacity as f32 / 100.;
                st.opacity = 100.;
                opacity
            } else {
                1.
            };
            let id = format!("{prefix}-{i}");
            let mut amount = 1.;
            let mut alpha = 1.;
            if supporting {
                let target = hot && voice_active(v, line, phase.now);
                let now = Instant::now();
                let state = window.use_keyed_state(format!("{id}-visibility"), cx, |_, _| Reveal {
                    to: target,
                    from: f32::from(target),
                    since: now,
                });
                if state.read(cx).to != target {
                    state.update(cx, |v, _| {
                        *v = Reveal {
                            from: v.value(now, 0.32),
                            to: target,
                            since: now,
                        };
                    });
                }
                if phase.full {
                    amount = state.read(cx).value(now, 0.32);
                    alpha = state.read(cx).value(now, 0.22);
                    if (amount - f32::from(target)).abs() > 0.0001 {
                        window.request_animation_frame();
                    }
                } else {
                    amount = f32::from(target);
                    alpha = amount;
                }
            }
            let mut voice = div().w_full().min_w_0().flex().flex_col();
            if amount > 0.0001 {
                voice = voice.child(primary(
                    format!("{id}-main"),
                    &v.text,
                    &v.words,
                    &st,
                    scale,
                    if supporting {
                        rgba(0xffffff7a).into()
                    } else {
                        ink
                    },
                    hot && dynamic.contains(&i),
                    phase,
                    v.role,
                    &["lyric-text"],
                    None,
                    window,
                    cx,
                ));
                for (shown, key, body, words, style) in [
                    (
                        m.show_translation,
                        "tr",
                        &v.translation,
                        &v.translation_words,
                        &styles.translation,
                    ),
                    (
                        m.show_romanization,
                        "roma",
                        &v.romanization,
                        &v.romanization_words,
                        &styles.romanization,
                    ),
                ] {
                    if let Some(text) = body.as_ref().filter(|_| shown) {
                        let mut s = if supporting {
                            styles.harmony.clone()
                        } else {
                            style.clone()
                        };
                        if physical != LyricVoiceLane::Center {
                            s.align = st.align;
                        }
                        let class = if key == "tr" { "lyric-voice-translation" } else { "lyric-voice-romanization" };
                        voice = voice.child(
                            div().w_full().mt(px(if key == "tr" {
                                m.appearance.translation_spacing.max(2.) as f32
                            } else { 1. })).child(primary(
                                format!("{id}-{key}"),
                                text,
                                words,
                                &s,
                                scale,
                                if supporting {
                                    rgba(0xffffff9e).into()
                                } else if hot {
                                    rgba(0xffffffd1).into()
                                } else {
                                    rgba(0xffffffb8).into()
                                },
                                hot,
                                phase,
                                v.role,
                                &[class],
                                Some(if supporting { "harmony" } else if key == "tr" { "translation" } else { "romanization" }),
                                window,
                                cx,
                            )),
                        );
                    }
                }
            }
            if supporting {
                voice = voice
                    .max_h(px(st.font_size as f32 * 14. * amount))
                    .overflow_hidden()
                    .relative()
                    .top(px(-6. * (1. - amount)))
                    .opacity(alpha * voice_opacity);
            }
            let role_class = match v.role { LyricVoiceRole::Lead => "lyric-voice--lead", LyricVoiceRole::Background => "lyric-voice--background", LyricVoiceRole::Harmony => "lyric-voice--harmony" };
            let mut node = lyric_css::content(&["lyric-voice", role_class]);
            if supporting {
                node.classes.push("lyric-voice--supporting".into());
                if hot && voice_active(v, line, phase.now) { node.classes.push("lyric-voice--supporting-visible".into()); }
                node = lyric_css::settings(node, &styles.harmony, "harmony");
            }
            let voice = lyric_css::surface(voice, node).into_any_element();
            // The audit wrapper must remain outside the styled voice. Applying
            // the scope to that wrapper duplicates the voice's baseline alpha.
            let voice = if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
                let name = format!("pm-voice-{index}-{i}");
                div().w_full().on_children_prepainted(move |bounds, _, cx| {
                    twilight_ui::audit::record(name.clone(), bounds, cx)
                }).child(voice).into_any_element()
            } else { voice };
            match physical {
                LyricVoiceLane::Center => {
                    center = center.child(voice);
                    has_c = true
                }
                LyricVoiceLane::Start => {
                    left = left.child(voice);
                    has_l = true
                }
                LyricVoiceLane::End => {
                    right = right.child(voice);
                    has_r = true
                }
            }
        }
        if has_c {
            row = row.child(lyric_css::surface(center.flex_none().w_full(), lyric_css::content(&["lyric-lane", "lyric-lane--center"])))
        }
        if has_l || has_r {
            row = row.child(lyric_css::surface(
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(px(if m.viewport_width_px <= 620. {
                        12.
                    } else {
                        32.
                    }))
                    .when(m.viewport_width_px <= 620., |d| d.flex_col().mb(px(4.)))
                    .when(has_l, |d| {
                        d.child(lyric_css::surface(left.when(m.viewport_width_px <= 620., |v| v.flex_none().w_full()), lyric_css::content(&["lyric-lane", "lyric-lane--start"])))
                    })
                    .when(has_r, |d| {
                        d.child(lyric_css::surface(right.when(m.viewport_width_px <= 620., |v| v.flex_none().w_full()), lyric_css::content(&["lyric-lane", "lyric-lane--end"])))
                    }),
                lyric_css::content(if has_l && has_r { &["lyric-duet-grid", "lyric-duet-grid--split"] } else { &["lyric-duet-grid"] }),
            ));
        }
    }
    for (enabled, text, s, claimed, class, target) in [
        (
            m.show_translation,
            &line.translation,
            &styles.translation,
            line.voices.iter().any(|v| v.translation.is_some()),
            "lyric-translation", "translation",
        ),
        (
            m.show_romanization,
            &line.romanization,
            &styles.romanization,
            line.voices.iter().any(|v| v.romanization.is_some()),
            "lyric-romanization", "romanization",
        ),
    ] {
        if let Some(t) = text.as_ref().filter(|_| enabled && !claimed) {
            row = row.child(
                div()
                    .w_full()
                    .mt(px(m.appearance.translation_spacing.max(2.) as f32))
                    .child(primary(
                        format!("{prefix}-{target}"),
                        t,
                        &[],
                        s,
                        scale,
                        if hot {
                            rgba(0xffffffd1).into()
                        } else {
                            rgba(0xffffff94).into()
                        },
                        false,
                        phase,
                        LyricVoiceRole::Lead,
                        &[class],
                        Some(target),
                        window,
                        cx,
                    )),
            );
        }
    }
    let align = match lead.align { LyricsAlign::Left => "lyric-row-content--align-left", LyricsAlign::Right => "lyric-row-content--align-right", LyricsAlign::Center => "lyric-row-content--align-center" };
    let mut node = lyric_css::content(&["lyric-row-content", align]).attribute(css::COMPONENT, "");
    if line.voices.iter().any(|v| v.lane != LyricVoiceLane::Center) { node.classes.push("lyric-row-content--duet".into()); }
    lyric_css::surface(row, node).into_any_element()
}

impl PlayingMusicView {
    pub(super) fn tick_viewport(
        &mut self,
        w: f32,
        h: f32,
        g: stage::StageGeometry,
        window: &mut Window,
    ) {
        let now = Instant::now();
        let v = &mut self.viewport;
        v.word_position = v.clock.at(
            self.model.position_sec,
            self.model.is_playing,
            self.stage.playback_rate,
            now,
        ) + self.model.lyric_offset_seconds;
        if v.browse_until.is_some_and(|t| now >= t) {
            v.offset = 0.;
            v.browse_until = None;
        }
        if v.height.is_none() {
            v.height = Some(f64::from(
                (h - g.top - g.bottom - HEADER - if g.stacked { g.cover + g.gap } else { 0. })
                    .max(0.),
            ));
            v.width = Some(f64::from(if g.stacked {
                g.max_width
            } else {
                g.max_width - g.cover_col - g.gap - stage::LYRICS_COLUMN_INSET
            }));
            v.snap = true;
        }
        // The row button changes horizontal padding at this breakpoint even
        // when the containing column stays wider than the capped list.
        if (self.model.viewport_width_px <= 760.) != (w <= 760.) {
            v.invalidate();
        }
        self.model.viewport_width_px = w;
        self.model.viewport_height_px = h;
        let dt = v
            .last_frame
            .replace(now)
            .map_or(0., |last| (now - last).as_secs_f64());
        let jumped = v
            .position
            .replace(self.model.position_sec)
            .is_some_and(|t| (self.model.position_sec - t).abs() > dt + 0.35);
        let key = FrameKey {
            time: self.model.position_sec + self.model.lyric_offset_seconds,
            reserved: v.bar_height,
            offset: v.offset,
            revision: v.revision,
            playing: self.model.is_playing,
            motion: self.stage.full_motion,
            browsing: v.browsing(),
            browse_revision: v.browse_revision,
        };
        // Artwork can animate at display rate even when the transport has sent no
        // new sample. Retain layout targets instead of walking and remeasuring the song.
        if v.snap || v.last_key != Some(key) {
            // Correct estimates immediately after a snapped seek/resize. Do not
            // animate a wrapped line through its neighbours or interrupt a scroll.
            let settled_reflow = !v.moving && !key.browsing && v.last_key.is_some_and(|prior| {
                prior.revision != key.revision && FrameKey { revision: key.revision, ..prior } == key
            });
            let clock_only = !v.snap
                && !jumped
                && v.last_key.is_some_and(|prior| FrameKey { time: key.time, ..prior } == key);
            self.controller.tick_layout(
                &self.model,
                &self.timeline,
                dt.min(0.12),
                // Core position updates preserve the presented lyric set, as
                // in the renderer. Resize/motion policy only snap geometry;
                // lyrics_changed already resets the playhead for new content.
                false,
                std::mem::take(&mut v.snap) || settled_reflow || jumped || !self.stage.full_motion,
                v,
                clock_only,
            );
            v.last_key = Some(key);
            v.moving = true;
        } else if v.moving {
            self.controller.advance_springs(dt.min(0.12));
        }
        if v.moving {
            v.moving = self
                .controller
                .springs_pos_y
                .iter()
                .chain(&self.controller.springs_scale)
                .any(|s| !s.arrived());
        }
        if v.moving {
            window.request_animation_frame();
        }
    }

    /// Geometry and live clock used by the isolated native acceptance probes.
    pub fn lyric_viewport_observation(&self) -> serde_json::Value {
        serde_json::json!({"position":self.model.position_sec,"browsing":self.viewport.browsing(),
            "offset":self.viewport.offset,"anchor":self.controller.playhead.scroll_to_index,
            "hot":self.controller.playhead.hot,"focus":self.model.appearance.focus_line_count,
            "rows":self.controller.last_layout.as_ref().map(|layout|layout.lines.iter().map(|line|serde_json::json!({
                "index":line.index,"target":line.top,"top":self.controller.springs_pos_y[line.index].current_position(),
                "scale":self.controller.springs_scale[line.index].current_position(),"scaleTarget":line.scale,
                "delay":line.delay,"opacity":line.opacity})).collect::<Vec<_>>())})
    }

    pub(super) fn lyric_column(
        &self,
        g: stage::StageGeometry,
        pending: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let m = &self.model;
        let column = div()
            .font_features(stage::metadata_font_features(false))
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .items_stretch()
            .when(!g.stacked, |d| {
                d.h_full()
                    .pl(px(stage::LYRICS_COLUMN_INSET))
                    .relative()
                    .left(px(m.appearance.lyrics_offset_x as f32))
            })
            .when(g.stacked, |d| d.w_full());
        let head = css::surface(div().h(px(HEADER)).flex_none(), "div", &["lyrics-head"]);
        let covered = px(self.viewport.covered(g.bottom));
        if let Some(message) = pending.filter(|_| m.lines.is_empty()) {
            // This status is the first child of the (non-flex) scroll viewport.
            // Its own 120px block centers the message; it does not fill the column.
            return lyric_css::surface(column.child(head).child(super::lyric_mask::wrap(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .pr(px(8.))
                    .child(
                        div()
                            .h(px(120.))
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(14.))
                            .text_color(rgba(0xffffff55))
                            .child(message),
                    ), self.viewport.mask.clone(), covered),
            ), lyric_css::column(&m.appearance, true)).into_any_element();
        }
        let weak = cx.weak_entity();
        let mut scroll = div()
            .id("pm-lyric-viewport")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .child(
                gpui::canvas(
                    move |b, _, cx| {
                        let _ = weak.update(cx, |view, cx| {
                            if view.viewport.resize(
                                f64::from(f32::from(b.size.width)),
                                f64::from(f32::from(b.size.height)),
                                view.model.appearance.lyrics_max_width,
                            ) {
                                cx.notify();
                            }
                        });
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .on_scroll(cx.listener(|view, e: &ScrollEvent, _, cx| {
                if let Some(layout) = &view.controller.last_layout {
                    let d = f64::from(f32::from(e.delta.pixel_delta(px(16.)).y));
                    let v = &mut view.viewport;
                    let until = v.browse_by(-d, layout.scroll_boundary, Instant::now());
                    v.browse_timer = Some(cx.spawn(async move |weak, cx| {
                        cx.background_executor().timer(BROWSE_RESET).await;
                        let _ = weak.update(cx, |view, cx| {
                            if view.viewport.browse_until == Some(until) {
                                view.viewport.browse_until = None;
                                view.viewport.offset = 0.;
                                cx.notify();
                            }
                        });
                    }));
                    cx.stop_propagation();
                    cx.notify();
                }
            }));
        let Some(layout) = &self.controller.last_layout else {
            return lyric_css::surface(column.child(head).child(super::lyric_mask::wrap(css::surface(scroll, "div", &["lyrics-scroll"]), self.viewport.mask.clone(), covered)), lyric_css::column(&m.appearance, false)).into_any_element();
        };
        let mut remaining = BROWSE_BATCH;
        let next = self.controller.playhead.scroll_to_index.saturating_add(1);
        // CSS max-width belongs to the actual list box, including during measurement.
        let mut list = div().absolute().inset_0().w_full().max_w(px(m.appearance.lyrics_max_width as f32)).mx_auto();
        let border = 1. / window.scale_factor();
        let styles = m.appearance.styles.for_format(self.stage.is_ttml);
        for target in &layout.lines {
            // Folded lines share the anchor's coordinates and have a tiny positive
            // opacity. Neither is a reliable visibility test. They take no space.
            if target.focus_hidden {
                continue;
            }
            let i = target.index;
            let line = &m.lines[i];
            let top = self.controller.springs_pos_y[i].current_position();
            let current_hot = self.controller.playhead.hot.contains(&i);
            let height = self.viewport.line_height(i, line, m, current_hot) - GAP;
            let visible = target.opacity > 0. && self.viewport.near_viewport(top, height, PAINT_MARGIN);
            let nearby = self.viewport.near_viewport(top, height, MEASURE_MARGIN)
                || self.viewport.near_viewport(target.top, height, MEASURE_MARGIN);
            if !nearby && self.controller.browse_layout.is_none() {
                continue;
            }
            let layout_hot = self.controller.browse_layout.as_ref()
                .map_or(current_hot, |browse| browse.playhead.hot.contains(&i));
            for hot in [!current_hot, current_hot] {
            let measurement = hot != current_hot || !visible;
            if measurement && !self.viewport.needs_measurement(i, hot, layout_hot, next) {
                continue;
            }
            if !nearby && (hot != layout_hot || !self.viewport.measure_on_path(target.top, height, &mut remaining)) {
                continue;
            }
            // Keep the visible row's identity independent of the measurement passes.
            let row_key = if measurement { 1 + usize::from(hot) } else { 0 };
            let scale = if self.stage.full_motion {
                RowScale {
                    now: self.controller.springs_scale[i].current_position() / 100.,
                    rest: target.scale / 100.,
                }
            } else {
                RowScale { now: 1., rest: 1. }
            };
            let weak = cx.weak_entity();
            let a = self.actions.clone();
            let layer_style = if hot { &styles.active } else { &styles.normal };
            let mut inside = div().relative().w_full();
            if !measurement && layer_style.background_style != LyricsBackgroundStyle::None {
                let tint = color(&layer_style.background_color, Hsla::transparent_black())
                    .opacity((layer_style.background_opacity / 100.) as f32);
                let mut panel = div()
                    .absolute()
                    .inset_0()
                    .rounded(px(18.))
                    .border_1()
                    .border_color(if hot {
                        rgba(0xffffff1a).into()
                    } else {
                        tint.opacity(0.7)
                    })
                    .shadow(vec![gpui::BoxShadow {
                        color: rgba(0x00000024).into(),
                        offset: gpui::point(px(0.), px(8.)),
                        blur_radius: px(24.),
                        spread_radius: px(0.),
                        inset: false,
                    }]);
                if hot && layer_style.background_style == LyricsBackgroundStyle::Glass {
                    panel = panel.child(
                        twilight_ui::BackdropBlur::new(format!("lyric-row-glass-{i}"), px(16.))
                            .rounded_filter(px(18.), 1.3),
                    );
                }
                if layer_style.background_style == LyricsBackgroundStyle::Gradient && !hot {
                    panel = panel.bg(gpui::linear_gradient(
                        135.,
                        gpui::linear_color_stop(tint, 0.),
                        gpui::linear_color_stop(tint.opacity(0.), 1.),
                    ));
                } else {
                    panel = panel.bg(tint);
                }
                inside = inside.child(panel);
            }
            let inside = inside
                .id(format!("pm-lyric-button-{i}-{row_key}"))
                .role(gpui::Role::Button)
                .aria_label(line.text.clone())
                .aria_disabled(!line.timed)
                .border(px(border))
                .border_color(Hsla::transparent_black())
                .rounded(px(18.))
                .py(px(12.))
                .px(px(if m.viewport_width_px <= 760. {
                    12.
                } else {
                    20.
                }))
                .child(body(
                    line,
                    i,
                    hot,
                    scale,
                    m,
                    &styles,
                    PlaybackPaint {
                        now: self.viewport.word_position,
                        full: self.stage.full_motion && !measurement,
                        playing: m.is_playing && !measurement,
                        sweep: m.appearance.karaoke_enabled,
                        karaoke_ink: if m.appearance.color_mode == LyricsColorMode::Custom {
                            color(&m.appearance.karaoke_color, Hsla::white())
                        } else {
                            Hsla::white()
                        },
                        dir: if line
                            .text
                            .chars()
                            .chain(line.voices.iter().flat_map(|v| v.text.chars()))
                            .any(|c| matches!(c, '\u{0590}'..='\u{08ff}'))
                        {
                            LyricDirection::Rtl
                        } else {
                            LyricDirection::Ltr
                        },
                    },
                    window,
                    cx,
                ))
                .when(!measurement && self.stage.full_motion && target.blur > 0.01 && !hot, |d| {
                    d.child(twilight_ui::BackdropBlur::new(
                        format!("pm-line-depth-{i}"),
                        px(target.blur as f32),
                    ))
                });
            // Seeking is a button activation (pointer release or Enter/Space).
            // Pointer-down alone, including a drag out, leaves the audio clock alone.
            let inside = inside.when(!measurement && line.timed && line.start_sec.is_some(), |d| {
                d.cursor_pointer().on_click(cx.listener(move |view, _, _, cx| {
                    view.viewport.offset = 0.;
                    view.viewport.browse_until = None;
                    view.viewport.snap = true;
                    a.dispatch(&PlayingMusicAction::SeekToLyricLine(i));
                    cx.stop_propagation();
                    cx.notify();
                }))
            });
            let row = div()
                .on_children_prepainted(move |bounds, _, cx| {
                    if let Some(b) = bounds.first() {
                        let _ = weak.update(cx, |view, cx| {
                            if view
                                .viewport
                                .measure(i, hot, f64::from(f32::from(b.size.height))) && hot == layout_hot
                            {
                                cx.notify()
                            }
                        });
                    }
                    twilight_ui::audit::record(format!("pm-lrc-{}-{i}-{}", if measurement { "measure" } else { "row" }, usize::from(hot)), bounds.clone(), cx);
                    if !measurement { twilight_ui::audit::record(format!("pm-lrc-row-{i}"), bounds, cx); }
                })
                .id(format!("pm-lrc-row-{i}-{row_key}"))
                .absolute()
                .top(px(if measurement { 0. } else { top as f32 }))
                .left_0()
                .right_0()
                .when(measurement, |d| d.invisible())
                .opacity(if measurement { 0. } else { target.opacity as f32 })
                .child(lyric_css::row_surface(inside, lyric_css::row(i, hot, self.controller.playhead.scroll_to_index == i, line.timed, layer_style), format!("pm-lrc-style-{i}-{}", usize::from(hot)), !measurement && line.timed && line.start_sec.is_some()));
            list = list.child(row);
            }
        }
        if let Some(y) = layout.interlude_dots_top {
            scroll = scroll.child(super::interlude::Dots {top:y as f32, playing_motion:self.stage.full_motion});
        }
        scroll = scroll.child(lyric_css::surface(stage::audit("pm-lyrics-list", list).absolute(), css::semantic("div", &["lyrics-list"])));
        lyric_css::surface(column.child(head).child(super::lyric_mask::wrap(css::surface(scroll, "div", &["lyrics-scroll"]), self.viewport.mask.clone(), covered)), lyric_css::column(&m.appearance, false)).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playing_music::stage::LyricReadState;
    fn fixture() -> PlayingMusicViewModel {
        PlayingMusicViewModel {
            appearance: LyricsAppearanceSettings::from_stored(None),
            lines: vec![LyricLineModel {
                row_key: "first".into(),
                start_sec: Some(0.),
                end_sec: Some(3.),
                timed: true,
                text: "第一行".into(),
                translation: Some("First".into()),
                romanization: None,
                words: vec![],
                voices: vec![],
            }],
            ..Default::default()
        }
    }
    fn browse_fixture() -> (PlayingMusicViewModel, Viewport) {
        let mut model=fixture();
        model.lines=(0..8).map(|i| LyricLineModel {
            row_key:format!("line-{i}"),start_sec:Some(i as f64*2.),end_sec:Some(i as f64*2.+1.8),
            timed:true,text:format!("Line {i}"),translation:None,romanization:None,words:vec![],voices:vec![],
        }).collect();
        model.position_sec=4.2;model.is_playing=true;
        let mut viewport=Viewport::default();viewport.size(700.,500.);
        for i in 0..8 {viewport.measure(i,false,60.);viewport.measure(i,true,60.);}
        (model,viewport)
    }

    #[test]
    fn clock_updates_reuse_targets_until_the_active_line_changes() {
        let (mut model, viewport) = browse_fixture();
        let timeline = build_lyric_timeline(&model.lines);
        let mut controller = PlayingMusicStageController::default();
        let lines = controller
            .tick_at(&model, &timeline, 0., true, true, &viewport)
            .lines
            .as_ptr();
        model.position_sec = 4.4;
        let within_line = controller
            .tick_layout(&model, &timeline, 0.04, false, false, &viewport, true)
            .lines
            .as_ptr();
        assert_eq!(within_line, lines);

        model.position_sec = 6.2;
        controller.tick_layout(&model, &timeline, 0.04, false, false, &viewport, true);
        assert_eq!(controller.playhead.scroll_to_index, 3);
        assert_eq!(controller.last_layout.as_ref().unwrap().lines[3].top, 215.);
    }

    #[test]
    fn current_style_is_measured_first_and_alternate_is_cached_until_resize() {
        let mut viewport = Viewport::default();
        viewport.size(700., 500.);
        for (index, hot) in [(0, true), (91, false)] {
            assert!(viewport.needs_measurement(index, hot, hot, index));
            assert!(!viewport.needs_measurement(index, !hot, hot, index));
            viewport.measure(index, hot, 60.);
            assert!(viewport.needs_measurement(index, !hot, hot, index));
            assert_eq!(viewport.needs_measurement(index, !hot, hot, index + 1), hot);
            viewport.measure(index, !hot, 108.);
            for active in [true, false] {
                assert!(!viewport.needs_measurement(index, active, active, index));
                assert!(!viewport.needs_measurement(index, !active, active, index));
            }
        }
        viewport.size(420., 500.);
        assert!(viewport.needs_measurement(91, true, true, 92));
    }

    #[test]
    fn capped_list_keeps_wrapping_until_the_content_width_changes() {
        let mut viewport = Viewport::default();
        viewport.resize(800., 500., 420.);
        viewport.measure(5, false, 145.);
        viewport.measure(5, true, 167.);
        let revision = viewport.revision;
        assert!(viewport.resize(420., 540., 420.));
        assert_eq!(viewport.width, Some(420.));
        assert_eq!(viewport.measured[5], [Some(145.), Some(167.)]);
        assert_eq!(viewport.revision, revision);
        assert!(viewport.resize(419., 540., 420.));
        assert!(viewport.measured.is_empty());
    }

    #[test]
    fn late_wrapping_reflows_browse_without_following_the_new_playhead() {
        let (mut model, mut viewport) = browse_fixture();
        let timeline = build_lyric_timeline(&model.lines);
        let mut controller = PlayingMusicStageController::default();
        let boundary = controller.tick_at(&model, &timeline, 0., true, true, &viewport).scroll_boundary;
        viewport.browse_by(90., boundary, Instant::now());
        let old = controller.tick_at(&model, &timeline, 0., false, false, &viewport);
        let anchor = old.lines[2].top;
        let below = old.lines[4].top;

        model.position_sec = 8.2;
        assert!(viewport.measure(3, false, 145.));
        assert!(viewport.measure(3, true, 220.));
        let reflow = controller.tick_at(&model, &timeline, 0.04, false, false, &viewport);
        assert_eq!(reflow.lines[2].top, anchor);
        assert_eq!(reflow.lines[4].top, below + 85.);
        assert_eq!(reflow.scroll_boundary[1], boundary[1] + 85.);
        assert_eq!(controller.playhead.scroll_to_index, 4);
        assert!(!viewport.measure(3, false, 145.1));
        viewport.browse_until = None;
        viewport.offset = 0.;
        let live = controller.tick_at(&model, &timeline, 0., false, false, &viewport);
        assert_eq!(live.lines[4].top, 215.);
    }

    #[test]
    fn browse_measurements_only_span_the_wheel_path_and_are_batched() {
        let (_, mut viewport) = browse_fixture();
        let mut remaining = BROWSE_BATCH;
        assert!(!viewport.measure_on_path(-900., 70., &mut remaining));
        viewport.browse_by(2900., [-4000., 4000.], Instant::now());
        assert!(!viewport.measure_on_path(-3000., 70., &mut remaining));
        assert!(!viewport.measure_on_path(900., 70., &mut remaining));
        assert_eq!(remaining, BROWSE_BATCH);
        let count = (0..30).filter(|i| {
            viewport.measure_on_path(-2900. + f64::from(*i) * 70., 70., &mut remaining)
        }).count();
        assert_eq!(count, BROWSE_BATCH);
        let mut remaining = BROWSE_BATCH;
        viewport.browse_by(-5800., [-4000., 4000.], Instant::now());
        assert!(viewport.measure_on_path(3300., 70., &mut remaining));
        assert!(!viewport.measure_on_path(3500., 70., &mut remaining));
        assert!(!viewport.measure_on_path(-900., 70., &mut remaining));
    }

    #[test]
    fn manual_browse_holds_geometry_while_clock_advances_and_releases_to_live_line() {
        let (mut model,mut viewport)=browse_fixture();
        let timeline=build_lyric_timeline(&model.lines);
        let mut controller=PlayingMusicStageController::default();
        let boundary=controller.tick_at(&model,&timeline,0.,true,true,&viewport).scroll_boundary;
        let before=controller.springs_pos_y[2].current_position();
        viewport.browse_by(90.,boundary,Instant::now());
        controller.tick_at(&model,&timeline,0.,false,false,&viewport);
        assert_eq!(controller.springs_pos_y[2].current_position(),before,"wheel must retain its spring position");
        let target=controller.last_layout.as_ref().unwrap().lines[2].top;
        assert!((target-(before-90.)).abs()<0.001);
        model.position_sec=8.2;
        controller.tick_at(&model,&timeline,0.04,false,false,&viewport);
        assert_eq!(controller.playhead.scroll_to_index,4,"playhead must keep advancing");
        assert_eq!(controller.last_layout.as_ref().unwrap().lines[2].top,target,"follow fought the reader");
        let moving=controller.springs_pos_y[2].current_position();
        assert!(moving<before&&moving>target,"browse must animate rather than snap");
        viewport.browse_until=None;viewport.offset=0.;
        controller.tick_at(&model,&timeline,0.04,false,false,&viewport);
        assert_eq!(controller.last_layout.as_ref().unwrap().lines[4].top,215.);
    }
    #[test]
    fn focus_culls_folded_lines_without_losing_their_springs() {
        let (mut model, viewport) = browse_fixture();
        for i in model.lines.len()..500 {
            model.lines.push(LyricLineModel {
                row_key: format!("line-{i}"),
                start_sec: Some(i as f64 * 2.),
                end_sec: Some(i as f64 * 2. + 1.8),
                ..model.lines[0].clone()
            });
        }
        model.position_sec = 500.2;
        let timeline = build_lyric_timeline(&model.lines);
        for (mode, count) in [
            (LyricsFocusLineCount::One, 1),
            (LyricsFocusLineCount::Three, 3),
            (LyricsFocusLineCount::Five, 5),
            (LyricsFocusLineCount::All, model.lines.len()),
        ] {
            model.appearance.focus_line_count = mode;
            let mut controller = PlayingMusicStageController::default();
            let layout = controller.tick_at(&model, &timeline, 0., true, true, &viewport);
            assert_eq!(layout.lines.iter().filter(|row| !row.focus_hidden).count(), count);
            assert!(layout.lines.iter().filter(|row| row.focus_hidden).all(|row| row.blur == 0.));
            assert_eq!(controller.springs_pos_y.len(), model.lines.len());
        }
    }

    #[test]
    fn manual_browse_expands_focus_and_new_wheel_events_use_the_live_anchor() {
        let (mut model,mut viewport)=browse_fixture();
        model.appearance.focus_line_count=LyricsFocusLineCount::One;
        let timeline=build_lyric_timeline(&model.lines);
        let mut controller=PlayingMusicStageController::default();
        let boundary=controller.tick_at(&model,&timeline,0.,true,true,&viewport).scroll_boundary;
        assert!(controller.last_layout.as_ref().unwrap().lines[5].opacity<0.001);
        viewport.browse_by(0.,boundary,Instant::now());
        controller.tick_at(&model,&timeline,0.,false,false,&viewport);
        let layout=controller.last_layout.as_ref().unwrap();
        assert!(layout.lines.iter().all(|line|line.opacity>0.01&&line.delay==0.));
        assert!(layout.lines.iter().all(|line| !line.focus_hidden));
        assert_eq!(layout.lines[5].top-layout.lines[4].top,70.);
        let old=layout.lines[4].top;
        model.position_sec=8.2;
        controller.tick_at(&model,&timeline,0.04,false,false,&viewport);
        assert_eq!(controller.last_layout.as_ref().unwrap().lines[4].top,old);
        // A zero/clamped wheel still counts as new browsing input in the source.
        let boundary=controller.last_layout.as_ref().unwrap().scroll_boundary;
        viewport.browse_by(0.,boundary,Instant::now());
        controller.tick_at(&model,&timeline,0.,false,false,&viewport);
        assert_eq!(controller.last_layout.as_ref().unwrap().lines[4].top,215.);
        viewport.browse_until=None;viewport.offset=0.;
        controller.tick_at(&model,&timeline,0.,false,false,&viewport);
        assert!(controller.last_layout.as_ref().unwrap().lines[5].opacity<0.001);
    }
    #[test]
    fn overlapping_lyric_scale_starts_before_its_delayed_vertical_cascade() {
        let (mut model,viewport)=browse_fixture();
        model.lines[2].start_sec=Some(2.);model.lines[2].end_sec=Some(3.8);
        model.position_sec=0.2;
        let timeline=build_lyric_timeline(&model.lines);
        let mut controller=PlayingMusicStageController::default();
        controller.tick_at(&model,&timeline,0.,true,true,&viewport);
        let top=controller.springs_pos_y[2].current_position();
        model.position_sec=2.2;
        controller.tick_at(&model,&timeline,0.04,false,false,&viewport);
        assert!(controller.last_layout.as_ref().unwrap().lines[2].delay>0.04);
        assert_eq!(controller.springs_pos_y[2].current_position(),top);
        assert!(controller.springs_scale[2].current_position()>100.);
        assert!(!controller.springs_scale[2].has_queued_work());
    }
    #[test]
    fn untimed_source_keeps_first_row_at_the_reading_anchor() {
        let mut m = fixture();
        m.lines = (0..3).map(|i| LyricLineModel { row_key: format!("plain-{i}"), text: format!("Untimed {i}"), timed: false, start_sec: None, end_sec: None, translation: None, romanization: None, words: vec![], voices: vec![] }).collect();
        let mut v = Viewport::default(); v.size(786., 571.); v.bar_height = 72.;
        for i in 0..3 { v.measure(i, false, 59.3); }
        let mut controller = PlayingMusicStageController::default();
        let layout = controller.tick_at(&m, &build_lyric_timeline(&m.lines), 0., true, true, &v);
        assert_eq!(layout.lines[0].top, 215.);
        assert_eq!(layout.lines[1].top - layout.lines[0].top, 69.);
    }
    #[test]
    fn a_moving_row_keeps_one_raster_size_per_target() {
        // The spring passes through many sizes between two rows; the text may only use the targets.
        let (mut model,viewport)=browse_fixture();
        let timeline=build_lyric_timeline(&model.lines);
        let mut controller=PlayingMusicStageController::default();
        controller.tick_at(&model,&timeline,0.,true,true,&viewport);
        let (mut drawn,mut raster)=(std::collections::HashSet::new(),std::collections::HashSet::new());
        for step in 0..600 {
            model.position_sec=4.2+f64::from(step)/60.;
            controller.tick_at(&model,&timeline,1./60.,false,false,&viewport);
            for line in &controller.last_layout.as_ref().unwrap().lines {
                let scale=RowScale {now:controller.springs_scale[line.index].current_position()/100.,rest:line.scale/100.};
                assert!((f64::from(scale.zoom())*scale.rest-scale.now).abs()<1e-3);
                drawn.insert(scale.now.to_bits());
                raster.insert(scale.rest.to_bits());
            }
        }
        assert!(drawn.len()>200,"the spring did not move");
        assert!(raster.len()<=3,"{} raster sizes",raster.len());
    }
    #[test]
    fn line_timestamps_do_not_imply_word_level_motion() {
        let mut rows=fixture().lines;
        rows[0].words.clear();
        rows[0].voices.clear();
        assert!(is_non_dynamic_timeline(&rows));
        rows[0].words.push(LyricWordItem{text:"潮汐".into(),start_sec:0.,end_sec:0.4});
        assert!(is_non_dynamic_timeline(&rows));
        rows[0].words.push(LyricWordItem{text:"写在沙面".into(),start_sec:0.4,end_sec:0.9});
        assert!(!is_non_dynamic_timeline(&rows));
    }
    #[test]
    fn snapped_layout_keeps_the_interlude_after_a_presented_line() {
        let mut m = fixture();
        m.lines = [24., 48.].into_iter().enumerate().map(|(i, start)| LyricLineModel {
            row_key: i.to_string(), start_sec: Some(start), end_sec: Some(start + 3.),
            timed: true, text: format!("line {i}"), translation: None, romanization: None,
            words: vec![LyricWordItem { text: format!("line {i}"), start_sec: start, end_sec: start + 3. }], voices: vec![],
        }).collect();
        let mut viewport = Viewport::default(); viewport.size(786., 571.);
        let timeline = build_lyric_timeline(&m.lines);
        let mut controller = PlayingMusicStageController::default();
        m.position_sec = 24.;
        controller.tick_at(&m, &timeline, 0., true, true, &viewport);
        m.position_sec = 30.;
        let layout = controller.tick_at(&m, &timeline, 0., false, true, &viewport);
        assert!(layout.interlude_dots_top.is_some());
        assert_eq!(controller.playhead.scroll_to_index, 0);
        viewport.size(786., 744.);
        assert!(controller.tick_at(&m, &timeline, 0., false, true, &viewport).interlude_dots_top.is_some());
        m.position_sec = 48.;
        assert!(controller.tick_at(&m, &timeline, 0., false, true, &viewport).interlude_dots_top.is_none());
        assert_eq!(controller.playhead.scroll_to_index, 1);
    }
    #[test]
    fn wide_stage_caps_only_the_lyrics_list() {
        let a = LyricsAppearanceSettings::default();
        let wide = stage::StageGeometry::resolve(1495., 883., false, &a);
        assert_eq!(wide.max_width, 1495. - 72.);
        assert_eq!(wide.cover_col, 360.);
        let ultra = stage::StageGeometry::resolve(2100., 900., false, &a);
        assert_eq!(ultra.max_width, 1560. - 72.);
        let stacked = stage::StageGeometry::resolve(1120., 720., false, &a);
        assert!(stacked.stacked);
        assert_eq!(stacked.cover, 180.);
        assert_eq!(stacked.cover_shift, 0.);
        assert_eq!(stage::StageGeometry::resolve(1920., 1000., true, &a).cover_shift, 0.);
    }
    #[test]
    fn song_details_stay_above_the_player_bar() {
        let a = LyricsAppearanceSettings::default();
        for (h, bar) in [(692., 134.), (800., 134.), (883., 134.), (692., 72.), (1000., 72.)] {
            for single in [false, true] {
                let plain = stage::StageGeometry::resolve(1280., h, single, &a);
                let g = plain.clear_player_bar(h, bar);
                // The column is centred between the paddings, with its lift below it.
                let height = g.cover + 180. + g.cover_lift;
                let ends_at = (g.top + h - g.bottom + height) * 0.5 - g.cover_lift;
                assert!(ends_at <= h - bar + 0.01, "{h} {bar} {single}: {ends_at}");
                assert!(ends_at - g.cover - 180. >= g.top - 0.01, "{h} {bar} {single}");
            }
        }
        // A window with room to spare looks as it did.
        let roomy = stage::StageGeometry::resolve(1920., 1080., false, &a);
        let g = roomy.clear_player_bar(1080., 134.);
        assert_eq!((g.cover, g.cover_lift), (roomy.cover, 0.));
    }
    #[test]
    fn lyrics_end_above_a_bar_they_would_show_through() {
        let mut v = Viewport { bar_height: 134., ..Default::default() };
        assert_eq!(v.covered(28.), 0.);
        v.bar_see_through = true;
        assert_eq!(v.covered(28.), 106.);
        v.bar_height = 0.;
        assert_eq!(v.covered(28.), 0.);
    }
    #[test]
    fn cover_is_centred_left_of_the_lyrics_at_every_resolution_and_scale() {
        let a = LyricsAppearanceSettings::default();
        // Hand-computed lyrics list edges (logical px) for the default appearance.
        for (w, lyrics_left) in [(1536., 561.), (1920., 753.), (2560., 1073.)] {
            assert_eq!(stage::StageGeometry::resolve(w, 1000., false, &a).lyrics_left, lyrics_left);
        }
        let physical = [(1366., 768.), (1600., 900.), (1920., 1080.), (2560., 1440.), (2880., 1800.), (3440., 1440.), (3840., 2160.)];
        let scales = [1., 1.25, 1.5, 1.75, 2., 2.25, 2.5];
        let mut checked = 0;
        for (pw, ph) in physical {
            for s in scales {
                let (w, h) = (pw / s, ph / s);
                let g = stage::StageGeometry::resolve(w, h, false, &a);
                if g.stacked {
                    continue;
                }
                let row_left = g.pad_x + ((w - 2. * g.pad_x) - g.max_width).max(0.) * 0.5;
                let cover_left = row_left + g.cover_shift;
                let right_space = g.lyrics_left - (cover_left + g.cover_col);
                assert!((cover_left - right_space).abs() < 0.01, "{pw}x{ph}@{s}: {cover_left} vs {right_space}");
                assert!(cover_left > 0. && right_space > 0., "{pw}x{ph}@{s}");
                checked += 1;
            }
        }
        assert!(checked > 20);
    }
    #[test]
    fn active_row_uses_measured_wrapping_and_visible_playbar_but_not_a_hidden_one() {
        let m = fixture();
        let mut v = Viewport::default();
        v.size(722., 644.);
        v.bar_height = 72.;
        v.measure(0, true, 85.4);
        let mut c = PlayingMusicStageController::default();
        let timeline = build_lyric_timeline(&m.lines);
        let top = c.tick_at(&m, &timeline, 0., true, true, &v).lines[0].top;
        assert_eq!(top, 238.5);
        v.bar_height = 0.;
        assert_eq!(
            c.tick_at(&m, &timeline, 0., true, true, &v).lines[0].top,
            top + 36.
        );
        v.measure(0, true, 115.);
        assert_eq!(
            c.tick_at(&m, &timeline, 0., true, true, &v).lines[0].top,
            top + 21.
        );
        assert!(!v.size(722., 644.));
        assert!(v.size(340., 644.));
        assert!(v.measured.is_empty());
    }
    #[test]
    fn only_confirmed_empty_releases_the_sleeve_to_single_column() {
        let mut view = PlayingMusicView::new(Default::default(), Default::default());
        for (state, label) in [
            (LyricReadState::Loading, Some("加载歌词…")),
            (
                LyricReadState::Failed("reader".into()),
                Some("歌词加载失败"),
            ),
            (LyricReadState::Ready, None),
        ] {
            view.stage.lyrics = state;
            assert_eq!(view.pending_label(), label);
            let g = stage::StageGeometry::resolve(
                1200.,
                800.,
                view.model.lines.is_empty() && view.pending_label().is_none(),
                &view.model.appearance,
            );
            assert_eq!(g.cover, if label.is_some() { 360. } else { 440. });
        }
    }
    #[test]
    fn v6_custom_auxiliary_size_and_italic_survive_round_trip() {
        let a = LyricsAppearanceSettings::from_stored(None);
        assert_eq!(a.styles.translation.font_size, 22.);
        let mut saved = serde_json::to_value(a).unwrap();
        saved["styles"]["translation"]["fontSize"] = 14.into();
        saved["styles"]["active"]["fontStyle"] = "italic".into();
        saved["focusLineCount"] = 3.into();
        let decoded = LyricsAppearanceSettings::from_stored(Some(&saved));
        assert_eq!(decoded.focus_line_count, LyricsFocusLineCount::Three);
        assert_eq!(serde_json::to_value(&decoded).unwrap()["focusLineCount"], 3);
        assert!(decoded.styles.active.italic);
        assert_eq!(decoded.styles.translation.font_size, 14.);
        assert_eq!(
            serde_json::to_value(decoded).unwrap()["styles"]["active"]["fontStyle"],
            "italic"
        );
    }
}
