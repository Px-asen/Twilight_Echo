//! Lyric column of the Apple Music style page.
//!
//! Every row owns a spring. When the song moves on, the rows get their new places one after
//! another from the top of the window down, which is what makes the column ripple instead of
//! scrolling as one sheet. Only the line being sung is bright; nothing changes size.
use super::super::singing_words::{Feel, SingingWords};
use super::super::*;
use gpui::{Div, ScrollEvent, SharedString};
use std::time::{Duration, Instant};
use twilight_gpu_fx::lyric_spring::LyricSpringParams;

/// Opacity of every line that is not being sung, and of words still to come.
const DIM: f32 = 0.42;
const LINE_HEIGHT: f32 = 1.3;
const GAP_EM: f32 = 0.93;
const SUB_EM: f32 = 0.54;
const BACKING_EM: f32 = 0.7;
const BACKING_GAP_EM: f32 = 0.3;
const BREAK_EM: f32 = 1.;
const LIT_SECS: f32 = 0.4;
const APPEAR_SECS: f32 = 0.4;
/// Lines this close together are sung as one.
const SIMULTANEOUS: f64 = 0.2;
/// Word timings often run a little into the next line. Only a real overlap keeps both bright.
const OVERLAP: f64 = 0.6;
const BROWSE_REST: Duration = Duration::from_secs(3);
/// Delay between neighbouring rows, and how fast it shrinks below the current one.
const RIPPLE_SECS: f64 = 0.05;
const RIPPLE_DECAY: f64 = 1.05;

const GLIDE: LyricSpringParams =
    LyricSpringParams { mass: 0.9, stiffness: 90., damping: 15., soft: false };

/// Fast passages pull harder so a row has arrived before the next one leaves.
fn flow_spring(interval: Option<f64>) -> LyricSpringParams {
    let Some(interval) = interval else { return GLIDE };
    let hurry = (1. - (interval * 1000. - 100.) / 700.).clamp(0., 1.).powf(0.2);
    let stiffness = 170. + 50. * hurry;
    LyricSpringParams { mass: 0.9, stiffness, damping: 2.2 * stiffness.sqrt(), soft: false }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Part {
    Line(usize),
    Break,
}

/// One entry of the column, bright from `start` until `until`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cue {
    part: Part,
    start: f64,
    until: f64,
}

impl Cue {
    fn lit(&self, time: f64) -> bool {
        self.start <= time && time < self.until
    }
}

fn is_blank(line: &LyricLineModel) -> bool {
    line.text.trim().is_empty() && line.voices.iter().all(|v| v.text.trim().is_empty())
}

fn cues(lines: &[LyricLineModel], timeline: &[LyricTimelineEntry]) -> Vec<Cue> {
    // Untimed lines among timed ones are shown and never sung.
    let entries: Vec<(usize, f64, f64)> = timeline
        .iter()
        .filter(|e| !is_blank(&lines[e.index]))
        .map(|e| match (e.timed, e.time, e.end_time) {
            (true, Some(start), Some(end)) => (e.index, start, end),
            _ => (e.index, f64::INFINITY, f64::INFINITY),
        })
        .collect();
    let mut out = Vec::with_capacity(entries.len() + 2);
    let (mut sung_until, mut started) = (0_f64, false);
    for (at, &(index, start, end)) in entries.iter().enumerate() {
        let part = Part::Line(index);
        if start.is_infinite() {
            out.push(Cue { part, start, until: start });
            continue;
        }
        if !std::mem::replace(&mut started, true) && start >= INTERLUDE_MIN_SECONDS {
            out.push(Cue { part: Part::Break, start: 0., until: start });
        }
        let mut later = entries[at + 1..].iter().map(|e| e.1).filter(|t| t.is_finite());
        let direct = later.clone().next();
        let next = later.by_ref().find(|t| *t > start + SIMULTANEOUS);
        sung_until = sung_until.max(end);
        let until = match next {
            None => f64::INFINITY,
            // A stray timestamp far into the song must not hold the column back for long.
            Some(n) if end - n > OVERLAP => later.find(|t| *t > n + SIMULTANEOUS).map_or(end, |t| end.min(t)),
            Some(n) if n - end >= INTERLUDE_MIN_SECONDS => end,
            Some(n) => n,
        };
        out.push(Cue { part, start, until });
        if let Some(n) = next.filter(|n| direct == Some(*n) && n - sung_until >= INTERLUDE_MIN_SECONDS) {
            out.push(Cue { part: Part::Break, start: sung_until, until: n });
        }
    }
    out
}

/// Opacity of the three dots, their common scale and opacity, `elapsed` seconds into a break.
fn breathing(elapsed: f64, total: f64) -> ([f32; 3], f32, f32) {
    const HOLD: f64 = 0.5;
    const LEAVE: f64 = 1.;
    let ease = |t: f64| {
        let t = t.clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    let body = (total - HOLD - LEAVE).max(0.1);
    let t = elapsed - HOLD;
    let segment = (body + 0.75) / 3.;
    let dots = std::array::from_fn(|i| {
        let arrive = ease((t - 0.08 * i as f64) / 0.75);
        let fill = ease((t - segment * i as f64) / segment);
        (arrive * (0.2 + 0.7 * fill)) as f32
    });
    let left = total - elapsed;
    let (scale, alpha) = if left > LEAVE {
        // Whole breaths only, so the dots are at rest when they get ready to leave.
        let period = body / (body / 4.).floor().max(1.);
        let swell = if body < 3. { 0. } else { 0.5 - 0.5 * (t.max(0.) / period * std::f64::consts::TAU).cos() };
        (1. + 0.25 * swell, ease(t / 0.18))
    } else if left > 0.25 {
        (1. + 0.25 * ease((LEAVE - left) / 0.75), 1.)
    } else {
        let gone = 1. - (left / 0.25).clamp(0., 1.);
        (1.25 - 0.85 * gone * gone, 1. - gone * gone)
    };
    (dots, scale as f32, alpha as f32)
}

struct Voice {
    text: SharedString,
    words: Option<Arc<[LyricWordItem]>>,
    end_side: bool,
    rtl: bool,
    translation: Option<SharedString>,
    romanization: Option<SharedString>,
}

fn voices(line: &LyricLineModel, by_word: bool) -> (Vec<Voice>, Vec<Voice>) {
    let make = |text: &str, words: &[LyricWordItem], lane, translation: &Option<String>, romanization: &Option<String>| Voice {
        text: text.trim().to_owned().into(),
        words: (by_word && !words.is_empty()).then(|| words.into()),
        end_side: lane == LyricVoiceLane::End,
        rtl: text.chars().any(|c| matches!(c, '\u{0590}'..='\u{08ff}')),
        translation: translation.as_ref().filter(|s| !s.trim().is_empty()).map(|s| s.clone().into()),
        romanization: romanization.as_ref().filter(|s| !s.trim().is_empty()).map(|s| s.clone().into()),
    };
    let sung: Vec<_> = line.voices.iter().filter(|v| !v.text.trim().is_empty()).collect();
    if sung.is_empty() {
        return (vec![make(&line.text, &line.words, LyricVoiceLane::Center, &line.translation, &line.romanization)], vec![]);
    }
    let has_lead = sung.iter().any(|v| v.role == LyricVoiceRole::Lead);
    let (mut lead, mut backing) = (vec![], vec![]);
    for v in sung {
        let voice = make(&v.text, &v.words, v.lane, &v.translation, &v.romanization);
        if v.role == LyricVoiceRole::Lead || !has_lead { &mut lead } else { &mut backing }.push(voice);
    }
    // Providers attach the line's translation either to the voice or to the line.
    let all = || lead.iter().chain(&backing);
    let (translated, romanized) =
        (all().any(|v| v.translation.is_some()), all().any(|v| v.romanization.is_some()));
    if let Some(v) = lead.last_mut() {
        if !translated {
            v.translation = line.translation.clone().map(Into::into);
        }
        if !romanized {
            v.romanization = line.romanization.clone().map(Into::into);
        }
    }
    (lead, backing)
}

struct Row {
    cue: Cue,
    lead: Vec<Voice>,
    backing: Vec<Voice>,
    y: LyricSpring,
    height: Option<f32>,
    backing_height: Option<f32>,
    /// The heights belong to the current width and type size.
    fresh: bool,
    lit: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct Metrics {
    pub width: f32,
    pub em: f32,
    /// Height the current line is centred on.
    pub anchor: f32,
    pub height: f32,
}

#[derive(Debug, Clone, PartialEq)]
struct Placement {
    focus: usize,
    /// Rows taking extra room while they are sung: breaks, and lines with backing vocals.
    open: Vec<usize>,
    revision: u64,
    metrics: Metrics,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Travel {
    Snap,
    Glide,
    Ripple,
}

struct Browse {
    offset: f32,
    target: f32,
    until: Instant,
}

pub(super) struct Tick {
    pub time: f64,
    pub dt: f64,
    pub playing: bool,
    pub still: bool,
    pub jumped: bool,
    pub now: Instant,
}

#[derive(Default)]
pub(super) struct Column {
    rows: Vec<Row>,
    metrics: Metrics,
    placed: Option<Placement>,
    revision: u64,
    browse: Option<Browse>,
    released: bool,
    /// Rows on screen still have guessed heights, so nothing should be seen travelling yet.
    settling: bool,
    appear: f32,
    timed: bool,
    duet: bool,
    pub translated: bool,
    pub romanized: bool,
}

impl Column {
    pub fn load(&mut self, lines: &[LyricLineModel], timeline: &[LyricTimelineEntry]) {
        let by_word = !is_non_dynamic_timeline(lines);
        let cues = cues(lines, timeline);
        let rows = cues.into_iter().map(|cue| {
            let (lead, backing) = match cue.part {
                Part::Line(i) => voices(&lines[i], by_word),
                Part::Break => Default::default(),
            };
            Row {
                cue,
                lead,
                backing,
                y: LyricSpring::new(0., GLIDE),
                height: None,
                backing_height: None,
                fresh: false,
                lit: 0.,
            }
        }).collect::<Vec<_>>();
        let any = |f: fn(&Voice) -> bool| rows.iter().flat_map(|r| r.lead.iter().chain(&r.backing)).any(f);
        *self = Self {
            timed: rows.iter().any(|r| r.cue.start.is_finite()),
            duet: any(|v| v.end_side),
            translated: any(|v| v.translation.is_some()),
            romanized: any(|v| v.romanization.is_some()),
            settling: true,
            metrics: self.metrics,
            rows,
            ..Default::default()
        };
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Something other than the clock changed the rows' heights.
    pub fn remeasure(&mut self) {
        self.rows.iter_mut().for_each(|r| r.fresh = false);
    }

    /// First entry being sung, or the last one that was.
    fn focus(&self, time: f64) -> usize {
        self.rows
            .iter()
            .position(|r| r.cue.lit(time))
            .or_else(|| self.rows.iter().rposition(|r| r.cue.start <= time))
            .or_else(|| self.rows.iter().position(|r| r.cue.start.is_finite()))
            .unwrap_or(0)
    }

    fn extent(&self, i: usize, open: &[usize]) -> f32 {
        let (row, em) = (&self.rows[i], self.metrics.em);
        let is_open = open.contains(&i);
        match row.cue.part {
            Part::Break => if is_open { BREAK_EM * em } else { 0. },
            Part::Line(_) => {
                let lead = row.height.unwrap_or_else(|| {
                    let advance: f32 = row.lead.iter().flat_map(|v| v.text.chars()).map(|c| if c.is_ascii() { 0.55 } else { 1. }).sum();
                    (advance * em / self.metrics.width.max(1.)).ceil().max(1.) * em * LINE_HEIGHT
                });
                lead + if is_open { row.backing_height.map_or(0., |h| h + BACKING_GAP_EM * em) } else { 0. }
            }
        }
    }

    pub fn tick(&mut self, t: Tick, metrics: Metrics) -> bool {
        if self.rows.is_empty() {
            return false;
        }
        if (self.metrics.width, self.metrics.em) != (metrics.width, metrics.em) {
            self.remeasure();
            self.settling = true;
        }
        self.metrics = metrics;
        let mut moving = false;
        if let Some(b) = &mut self.browse {
            b.offset += (b.target - b.offset) * (1. - (-t.dt as f32 / 0.07).exp());
            if (b.target - b.offset).abs() < 0.3 || t.still {
                b.offset = b.target;
            }
            moving |= b.offset != b.target;
            if self.timed && t.playing && t.now >= b.until {
                self.release();
            }
        }
        let fade = t.dt as f32 / LIT_SECS;
        for r in &mut self.rows {
            let bright = !self.timed || r.cue.lit(t.time);
            let next = if bright { (r.lit + fade).min(1.) } else { (r.lit - fade).max(0.) };
            moving |= next != r.lit;
            r.lit = next;
        }
        let settled = self.rows.iter().enumerate().all(|(i, r)| r.fresh || matches!(r.cue.part, Part::Break) || !self.on_screen(i, 0.));
        if self.settling && self.placed.is_some() && settled {
            self.settling = false;
        }
        moving |= self.settling;
        let hold = self.browse.is_some().then(|| self.placed.as_ref().map(|p| (p.focus, p.open.clone()))).flatten();
        let browsing = hold.is_some();
        let (focus, open) = hold.unwrap_or_else(|| {
            let open = self.rows.iter().enumerate()
                .filter(|(_, r)| r.cue.lit(t.time) && (r.cue.part == Part::Break || !r.backing.is_empty()))
                .map(|(i, _)| i)
                .collect();
            (if self.timed { self.focus(t.time) } else { 0 }, open)
        });
        let next = Placement { focus, open, revision: self.revision, metrics };
        if self.placed.as_ref() != Some(&next) {
            let same_line = self.placed.as_ref().is_some_and(|p| p.focus == next.focus && p.open == next.open);
            let travel = if t.still || self.settling || browsing || self.placed.as_ref().is_some_and(|p| p.metrics != metrics) {
                Travel::Snap
            } else if std::mem::take(&mut self.released) || t.jumped || same_line {
                Travel::Glide
            } else {
                Travel::Ripple
            };
            self.place(&next, travel);
            self.placed = Some(next);
        }
        for r in &mut self.rows {
            if !r.y.arrived() {
                r.y.update(t.dt);
                moving = true;
            }
        }
        if !self.settling && self.appear < 1. {
            self.appear = if t.still { 1. } else { (self.appear + t.dt as f32 / APPEAR_SECS).min(1.) };
            moving = true;
        }
        moving
    }

    fn place(&mut self, next: &Placement, travel: Travel) {
        let Metrics { em, anchor, height, .. } = self.metrics;
        let extents: Vec<f32> = (0..self.rows.len()).map(|i| self.extent(i, &next.open)).collect();
        let mut top = 0.;
        let tops: Vec<f32> = extents.iter().map(|h| {
            let at = top;
            if *h > 0. {
                top += h + GAP_EM * em;
            }
            at
        }).collect();
        let origin = anchor - tops[next.focus] - extents[next.focus] * 0.5;
        let start = self.rows[next.focus].cue.start;
        let interval = self.rows[next.focus + 1..].iter().map(|r| r.cue.start).find(|s| s.is_finite() && *s > start).map(|s| s - start);
        let params = if travel == Travel::Ripple && self.rows[next.focus].cue.part != Part::Break { flow_spring(interval) } else { GLIDE };
        let (mut wait, mut step) = (0., RIPPLE_SECS);
        for (i, row) in self.rows.iter_mut().enumerate() {
            let target = origin + tops[i];
            let at = row.y.current_position() as f32;
            let away = |y: f32| y + extents[i] < -0.2 * height || y > 1.2 * height;
            if travel == Travel::Snap || (away(at) && away(target)) {
                row.y.set_position(f64::from(target));
                continue;
            }
            row.y.update_params(params, 0.);
            if travel == Travel::Ripple {
                row.y.set_target_position(f64::from(target), wait);
                if at + extents[i] >= 0. {
                    wait += step;
                    if i >= next.focus {
                        step /= RIPPLE_DECAY;
                    }
                }
            } else {
                row.y.set_target_position(f64::from(target), 0.);
            }
        }
    }

    fn y(&self, i: usize) -> f32 {
        self.rows[i].y.current_position() as f32 + self.browse.as_ref().map_or(0., |b| b.offset)
    }

    fn on_screen(&self, i: usize, margin: f32) -> bool {
        let (y, open) = (self.y(i), self.placed.as_ref().map_or(&[][..], |p| &p.open));
        y + self.extent(i, open) >= -margin && y <= self.metrics.height + margin
    }

    pub fn wheel(&mut self, delta: f32, now: Instant) {
        let Some(placed) = &self.placed else { return };
        let centre = |i: usize| self.rows[i].y.destination_position() as f32 + self.extent(i, &placed.open) * 0.5;
        let (first, last) = (centre(0), centre(self.rows.len() - 1));
        let anchor = self.metrics.anchor;
        let from = self.browse.as_ref().map_or((0., 0.), |b| (b.offset, b.target));
        self.browse = Some(Browse {
            offset: from.0,
            target: (from.1 + delta).clamp((anchor - last).min(0.), (anchor - first).max(0.)),
            until: now + BROWSE_REST,
        });
    }

    /// Hands the browsed position back to the springs, which then return to the current line.
    pub fn release(&mut self) {
        if let Some(b) = self.browse.take() {
            for r in &mut self.rows {
                r.y.set_position(r.y.current_position() + f64::from(b.offset));
            }
            (self.placed, self.released) = (None, true);
        }
    }

    fn measured(&mut self, i: usize, backing: bool, height: f32) -> bool {
        let Some(row) = self.rows.get_mut(i) else { return false };
        let slot = if backing { &mut row.backing_height } else { &mut row.height };
        let changed = slot.is_none_or(|old| (old - height).abs() > 0.5);
        *slot = Some(height);
        let settled = !std::mem::replace(&mut row.fresh, true);
        self.revision += u64::from(changed);
        changed || settled
    }

    /// Words are filling in or the dots are breathing at `time`.
    pub fn is_singing(&self, time: f64) -> bool {
        self.rows.iter().any(|r| r.cue.lit(time) && (r.cue.part == Part::Break || r.lead.iter().any(|v| v.words.is_some())))
    }
}

struct Paint<'a> {
    time: f64,
    em: f32,
    lit: f32,
    still: bool,
    sweep: bool,
    model: &'a PlayingMusicViewModel,
    font: Option<SharedString>,
}

impl Paint<'_> {
    fn voice(&self, id: String, v: &Voice, duet: bool) -> Div {
        let (em, lit) = (self.em, self.lit * self.lit * (3. - 2. * self.lit));
        let bright = DIM + (1. - DIM) * lit;
        let ink = Hsla::white().opacity(bright);
        let to_end = v.end_side || v.rtl;
        let main = match &v.words {
            Some(words) => div().w_full().child(SingingWords {
                id: id.clone(),
                words: words.clone(),
                role: LyricVoiceRole::Lead,
                dir: if v.rtl { LyricDirection::Rtl } else { LyricDirection::Ltr },
                align: if to_end { LyricsAlign::Right } else { LyricsAlign::Left },
                time: self.time,
                moving: false,
                animated: !self.still,
                sweep: self.sweep,
                karaoke_ink: ink,
                em,
                height: em * LINE_HEIGHT,
                tracking: 0.,
                scale: 1.,
                feel: Feel {
                    // Relative to the ink, so words to come stay as dim as the other lines.
                    unsung: DIM / bright,
                    rise: 0.05,
                    growth: 0.1,
                    spread: 0.03,
                    lift: 0.025,
                    glow: 2.2,
                    held: lit,
                    follow_through: true,
                    hanging_spaces: true,
                    ..Default::default()
                },
            }),
            None => div().w_full().child(v.text.clone()),
        };
        let sub = |text: &SharedString| {
            div()
                .w_full()
                .mt(px(em * 0.12))
                .text_size(px((em * SUB_EM).max(12.)))
                .line_height(px((em * SUB_EM).max(12.) * 1.35))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(Hsla::white().opacity(0.36 + 0.36 * lit))
                .child(text.clone())
        };
        div()
            .w_full()
            .text_size(px(em))
            .line_height(px(em * LINE_HEIGHT))
            .font_weight(FontWeight::BOLD)
            .text_color(ink)
            .when_some(self.font.clone(), |d, font| d.font_family(font))
            .when(to_end, |d| d.text_right())
            .when(duet, |d| if v.end_side { d.pl(gpui::relative(0.15)) } else { d.pr(gpui::relative(0.15)) })
            .child(main)
            .children(v.romanization.as_ref().filter(|_| self.model.show_romanization).map(sub))
            .children(v.translation.as_ref().filter(|_| self.model.show_translation).map(sub))
    }
}

fn dots(row: &Row, time: f64, em: f32) -> Div {
    let (alphas, scale, alpha) = breathing(time - row.cue.start, row.cue.until - row.cue.start);
    let (size, pitch) = (0.3 * em * scale, 0.48 * em * scale);
    let (mid_x, mid_y) = (0.15 * em + 0.48 * em, 0.5 * BREAK_EM * em);
    div().relative().w_full().h(px(BREAK_EM * em)).opacity(alpha).children(alphas.into_iter().enumerate().map(|(i, a)| {
        div()
            .absolute()
            .left(px(mid_x + (i as f32 - 1.) * pitch - size * 0.5))
            .top(px(mid_y - size * 0.5))
            .size(px(size))
            .rounded_full()
            .bg(Hsla::white().opacity(a))
    }))
}

impl PlayingMusicView {
    /// The rows near the window, placed by their springs. `left` is where the text starts.
    pub(super) fn apple_column(&self, left: f32, time: f64, still: bool, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let column = &self.apple.column;
        let Metrics { width, em, height, .. } = column.metrics;
        let (pad_x, pad_y) = (em * 0.36, em * 0.24);
        let appearance = &self.model.appearance;
        let font = super::super::lyric_viewport::chosen_font(&appearance.styles.active);
        let list = div()
            .id("apple-lyrics")
            .absolute()
            .left(px(left - pad_x))
            .top(px(0.))
            .w(px(width + 2. * pad_x))
            .h(px(height))
            .overflow_hidden()
            .opacity(column.appear)
            .on_scroll(cx.listener(|view, e: &ScrollEvent, _, cx| {
                let delta = e.delta.pixel_delta(px(40.)).y.as_f32();
                view.apple.column.wheel(delta, Instant::now());
                cx.stop_propagation();
                cx.notify();
            }));
        list.children((0..column.rows.len()).filter_map(|i| {
            let row = &column.rows[i];
            let near = column.on_screen(i, em);
            let line = match row.cue.part {
                Part::Line(line) => line,
                Part::Break => {
                    let open = near && row.cue.lit(time);
                    return open.then(|| {
                        div().absolute().left(px(pad_x)).top(px(column.y(i))).w(px(width)).child(dots(row, time, em)).into_any_element()
                    });
                }
            };
            if !near && (row.fresh || !column.on_screen(i, height * 0.5)) {
                return None;
            }
            let paint = Paint { time, em, lit: row.lit, still, sweep: appearance.karaoke_enabled, model: &self.model, font: font.clone() };
            let measure = |backing: bool| {
                let weak = cx.weak_entity();
                move |bounds: Vec<gpui::Bounds<gpui::Pixels>>, _: &mut Window, cx: &mut gpui::App| {
                    let Some(b) = bounds.first() else { return };
                    let height = b.size.height.as_f32();
                    let _ = weak.update(cx, |view, cx| {
                        if view.apple.column.measured(i, backing, height) {
                            cx.notify();
                        }
                    });
                }
            };
            let stack = |voices: &[Voice], tag: &str, paint: &Paint| {
                div().w_full().flex().flex_col().gap(px(paint.em * BACKING_GAP_EM)).children(
                    voices.iter().enumerate().map(|(n, v)| paint.voice(format!("apple-{tag}-{i}-{n}"), v, column.duet)),
                )
            };
            let mut item = div()
                .id(("apple-row", i))
                .absolute()
                .left(px(0.))
                .top(px(column.y(i) - pad_y))
                .w_full()
                .px(px(pad_x))
                .py(px(pad_y))
                .rounded(px(em * 0.26))
                .child(div().w_full().on_children_prepainted(measure(false)).child(stack(&row.lead, "lead", &paint)));
            if !row.backing.is_empty() && (row.lit > 0. || row.backing_height.is_none() || !row.fresh) {
                let small = Paint { em: em * BACKING_EM, lit: row.lit * 0.75, ..paint };
                item = item.child(
                    div()
                        .absolute()
                        .left(px(pad_x))
                        .right(px(pad_x))
                        .top(px(pad_y + row.height.unwrap_or(0.) + em * (BACKING_GAP_EM - 0.5 * (1. - row.lit))))
                        .opacity(row.lit)
                        .on_children_prepainted(measure(true))
                        .child(stack(&row.backing, "backing", &small)),
                );
            }
            if row.cue.start.is_finite() {
                item = item
                    .role(gpui::Role::Button)
                    .aria_label(self.model.lines[line].text.clone())
                    .cursor_pointer()
                    .hover(|s| s.bg(Hsla::white().opacity(0.07)))
                    .active(|s| s.bg(Hsla::white().opacity(0.04)))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.apple.column.release();
                        view.actions.dispatch(&PlayingMusicAction::SeekToLyricLine(line));
                        cx.stop_propagation();
                        cx.notify();
                    }));
            }
            Some(item.into_any_element())
        }).collect::<Vec<_>>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(start: f64, text: &str) -> LyricLineModel {
        LyricLineModel { start_sec: Some(start), timed: true, text: text.into(), ..Default::default() }
    }
    fn sung(start: f64, end: f64, text: &str) -> LyricLineModel {
        let middle = (start + end) * 0.5;
        let word = |text: &str, start_sec, end_sec| LyricWordItem { text: text.into(), start_sec, end_sec };
        LyricLineModel { words: vec![word(text, start, middle), word(text, middle, end)], ..line(start, text) }
    }
    fn plan(lines: &[LyricLineModel]) -> Vec<Cue> {
        cues(lines, &build_lyric_timeline(lines))
    }
    fn column(lines: &[LyricLineModel]) -> Column {
        let mut c = Column::default();
        c.load(lines, &build_lyric_timeline(lines));
        c
    }
    const PAGE: Metrics = Metrics { width: 800., em: 46., anchor: 533., height: 1248. };
    fn tick(c: &mut Column, time: f64, dt: f64) -> bool {
        c.tick(Tick { time, dt, playing: true, still: false, jumped: false, now: Instant::now() }, PAGE)
    }
    fn settle(c: &mut Column, time: f64) {
        for _ in 0..4 {
            tick(c, time, 0.016);
            for i in 0..c.rows.len() {
                c.measured(i, false, 60.);
            }
        }
        for _ in 0..400 {
            tick(c, time, 0.016);
        }
    }

    #[test]
    fn a_line_stays_bright_until_the_next_one_starts() {
        let c = plan(&[sung(1., 3., "a"), sung(5., 6., "b")]);
        assert_eq!(c.iter().map(|c| (c.start, c.until)).collect::<Vec<_>>(), [(1., 5.), (5., f64::INFINITY)]);
    }

    #[test]
    fn long_gaps_become_breaks_before_and_between_lines() {
        let c = plan(&[sung(6., 8., "a"), sung(20., 22., "b")]);
        assert_eq!(c.iter().map(|c| (c.part, c.start, c.until)).collect::<Vec<_>>(), [
            (Part::Break, 0., 6.),
            (Part::Line(0), 6., 8.),
            (Part::Break, 8., 20.),
            (Part::Line(1), 20., f64::INFINITY),
        ]);
    }

    #[test]
    fn a_blank_line_marks_where_an_untimed_ending_falls_silent() {
        let c = plan(&[line(1., "a"), line(4., " "), line(12., "b")]);
        assert_eq!(c[1], Cue { part: Part::Break, start: 4., until: 12. });
        assert_eq!(c[0].until, 4.);
    }

    #[test]
    fn only_a_real_overlap_keeps_two_lines_bright() {
        let brief = plan(&[sung(1., 3.3, "a"), sung(3., 5., "b"), sung(6., 7., "c")]);
        assert_eq!(brief[0].until, 3.);
        let real = plan(&[sung(1., 5., "a"), sung(3., 5., "b"), sung(6., 7., "c")]);
        assert_eq!(real[0].until, 5.);
        let stray = plan(&[sung(1., 90., "a"), sung(3., 5., "b"), sung(6., 7., "c")]);
        assert_eq!(stray[0].until, 6.);
    }

    #[test]
    fn lines_that_start_together_are_lit_together() {
        let c = column(&[sung(1., 3., "a"), sung(1.1, 3., "b"), sung(4., 5., "c")]);
        assert!(c.rows[0].cue.lit(2.) && c.rows[1].cue.lit(2.));
        assert_eq!((c.focus(2.), c.focus(4.5)), (0, 2));
    }

    #[test]
    fn the_current_line_rests_on_the_anchor() {
        let lines: Vec<_> = (0..12).map(|i| line(f64::from(i) * 3., "la la")).collect();
        let mut c = column(&lines);
        settle(&mut c, 13.);
        assert!((c.y(4) + 30. - PAGE.anchor).abs() < 0.1, "{}", c.y(4));
        assert!((c.y(5) - c.y(4) - 60. - GAP_EM * PAGE.em).abs() < 0.1);
    }

    #[test]
    fn rows_leave_from_the_top_down() {
        let lines: Vec<_> = (0..14).map(|i| line(f64::from(i) * 3., "la la")).collect();
        let mut c = column(&lines);
        settle(&mut c, 13.);
        let before: Vec<_> = (0..14).map(|i| c.y(i)).collect();
        (0..10).for_each(|k| { tick(&mut c, 15.01 + 0.016 * f64::from(k), 0.016); });
        let moved: Vec<_> = (0..14).map(|i| before[i] - c.y(i)).collect();
        assert!(moved[1] > moved[2] && moved[2] > 0., "{moved:?}");
        assert_eq!(moved[8], 0., "a row further down is still waiting: {moved:?}");
    }

    #[test]
    fn browsing_stops_at_both_ends_and_returns_to_the_song() {
        let lines: Vec<_> = (0..12).map(|i| line(f64::from(i) * 3., "la la")).collect();
        let mut c = column(&lines);
        settle(&mut c, 13.);
        let now = Instant::now();
        c.wheel(1e6, now);
        (0..100).for_each(|_| { tick(&mut c, 13., 0.016); });
        assert!((c.y(0) + 30. - PAGE.anchor).abs() < 0.5);
        c.release();
        assert!((c.y(0) + 30. - PAGE.anchor).abs() < 0.5, "letting go must not jump");
        settle(&mut c, 13.);
        assert!((c.y(4) + 30. - PAGE.anchor).abs() < 0.1);
    }

    #[test]
    fn dots_light_up_in_turn_and_are_gone_when_the_voice_returns() {
        let total = 12.;
        let (first, scale, alpha) = breathing(0.4, total);
        assert_eq!((first, scale, alpha), ([0.; 3], 1., 0.));
        let (early, ..) = breathing(4., total);
        assert!(early[0] > 0.7 && early[1] < 0.5 && early[2] < 0.25, "{early:?}");
        let (late, scale, _) = breathing(total - 1., total);
        assert!(late[0] > 0.85 && late[1] > 0.85 && (scale - 1.).abs() < 0.05, "{late:?} {scale}");
        assert!(breathing(total - 0.001, total).2 < 0.02);
    }

    #[test]
    fn a_duet_keeps_its_sides_and_hides_backing_vocals_from_the_lead() {
        let voice = |text: &str, role, lane| LyricVoiceLayerModel { text: text.into(), role, lane, ..Default::default() };
        let duet = LyricLineModel {
            translation: Some("译".into()),
            voices: vec![
                voice("left", LyricVoiceRole::Lead, LyricVoiceLane::Start),
                voice("right", LyricVoiceRole::Lead, LyricVoiceLane::End),
                voice("(ooh)", LyricVoiceRole::Background, LyricVoiceLane::End),
            ],
            ..line(1., "left")
        };
        let (lead, backing) = voices(&duet, false);
        assert_eq!(lead.iter().map(|v| v.end_side).collect::<Vec<_>>(), [false, true]);
        assert_eq!(backing.len(), 1);
        assert!(lead[0].translation.is_none() && lead[1].translation.is_some());
    }
}
