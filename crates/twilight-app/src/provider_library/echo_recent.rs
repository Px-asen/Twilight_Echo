//! Echo "最近播放": the listening history in the language of the Echo pages.
//!
//! The page opens on a stage in the colour of the last song heard. On its right turns a dial
//! of the past week: seven grooves, one per day, today on the outside, each read as a clock
//! face from midnight at the top. Every song heard sits on its day's groove at the hour it was
//! played, a dot sized by its length. The hand stands at the present moment and today's
//! groove is lit up to it. The cover of the last song sits at the centre like a record label.
//! Pointing at a dot names the song and when it played, and the dot answers when the pointer
//! rests on that song's row in the list; clicking a dot plays it. While a song from the
//! history plays, its dot pulses, a light circles the label and faint rings roll off the dial.
//!
//! Below sit the search field, the source and filter menus and the history itself, drawn flat
//! like the Echo lists, with a column saying when each song was heard. Every id, focus key,
//! audit record and action of the original page is kept, so the probes and the selection
//! commands keep working; only the drawing differs.

use super::*;
use crate::library_projection::current_analytics_anchor_ms;
use crate::provider_library::RecentLocalAction as L;
use crate::provider_library::recent_selection::Action as Pick;
use chrono::{Datelike, Local as Zone, TimeZone, Timelike};
use gpui::{KeyDownEvent, MouseMoveEvent};
use std::cell::RefCell;
use twilight_core::NcmSongs;

/// Painted row height inside the history's row + 4px slot (68px stock); the look scales it.
fn rrow() -> f32 {
    twilight_ui::nova::row(64.)
}
/// The column saying when a song was heard.
const WHEN_W: f32 = 124.;
/// Rows the dial reads; the history is ordered newest first by default.
const DIAL_ROWS: usize = 160;
/// Days on the dial, one groove each.
const DAYS: usize = 7;
/// The dial's grooves, as fractions of its radius.
const R_OUT: f32 = 0.7;
const R_IN: f32 = 0.36;
const R_COVER: f32 = 0.25;
/// The spiral drawn instead when nothing was heard in the past week.
const SPIRAL_TURNS: f32 = 4.;
const SPIRAL_DOTS: usize = 96;
const PARTS: [&str; 8] = ["凌晨", "清晨", "上午", "午间", "下午", "傍晚", "夜晚", "深夜"];

// ---------------------------------------------------------------------------------------------
// Time
// ---------------------------------------------------------------------------------------------

/// When a row was last played, in milliseconds. Older rows store seconds.
fn played_ms(v: &Value) -> Option<i64> {
    let raw = v["lastPlayed"].as_i64().or_else(|| v["lastPlayed"].as_f64().map(|f| f as i64))?;
    if raw > 100_000_000_000 {
        Some(raw)
    } else if raw > 1_000_000_000 {
        Some(raw * 1000)
    } else {
        None
    }
}

fn local(ms: i64) -> Option<chrono::DateTime<Zone>> {
    Zone.timestamp_millis_opt(ms).single()
}

/// Calendar days between a play and now, and the fraction of its day already gone.
fn place(ms: i64, now: i64) -> Option<(i64, f32)> {
    let (t, n) = (local(ms)?, local(now)?);
    Some(((n.date_naive() - t.date_naive()).num_days(), t.num_seconds_from_midnight() as f32 / 86_400.))
}

fn part_of(hour: usize) -> usize {
    match hour {
        0..=4 => 0,
        5..=7 => 1,
        8..=10 => 2,
        11..=12 => 3,
        13..=16 => 4,
        17..=18 => 5,
        19..=22 => 6,
        _ => 7,
    }
}

/// When a song was heard, the way people say it.
fn when_words(ms: i64, now: i64) -> String {
    let (Some(t), Some(n)) = (local(ms), local(now)) else {
        return String::new();
    };
    let mins = (now - ms) / 60_000;
    if (0..1).contains(&mins) {
        return "刚刚".into();
    }
    if (1..60).contains(&mins) {
        return format!("{mins} 分钟前");
    }
    let age = (n.date_naive() - t.date_naive()).num_days();
    let hm = format!("{:02}:{:02}", t.hour(), t.minute());
    match age {
        0 => format!("今天 {hm}"),
        1 => format!("昨天 {hm}"),
        2..=6 => format!("{} {hm}", weekday_name(t.weekday().num_days_from_sunday() as usize, false)),
        _ if t.year() == n.year() => format!("{}月{}日", t.month(), t.day()),
        _ => format!("{}年{}月{}日", t.year(), t.month(), t.day()),
    }
}

/// What the loaded part of the history says about the week.
struct Heard {
    /// Loaded rows: index, played at, length in seconds.
    rows: Vec<(usize, Option<i64>, f32)>,
    /// Rows from the past week: index, days ago, fraction of its day, played at, length.
    week: Vec<(usize, i64, f32, i64, f32)>,
    latest: Option<(usize, i64)>,
    today: usize,
    peak: Option<&'static str>,
    now_frac: f32,
}

fn heard(d: &Detail, now: i64) -> Heard {
    let mut rows = Vec::new();
    let mut week = Vec::new();
    let mut latest: Option<(usize, i64)> = None;
    let mut parts = [0usize; 8];
    for i in 0..d.total.min(DIAL_ROWS) {
        let Some(v) = d.row(i) else { continue };
        let ms = played_ms(v);
        let dur = v["duration"].as_f64().unwrap_or(0.).max(0.) as f32;
        rows.push((i, ms, dur));
        let Some(ms) = ms else { continue };
        if latest.is_none_or(|(_, m)| ms > m) {
            latest = Some((i, ms));
        }
        if let Some((age, frac)) = place(ms, now)
            && (0..DAYS as i64).contains(&age)
        {
            week.push((i, age, frac, ms, dur));
            parts[part_of((frac * 24.) as usize)] += 1;
        }
    }
    let today = week.iter().filter(|w| w.1 == 0).count();
    let peak = (week.len() >= 3).then(|| {
        let mut best = 0;
        for (j, n) in parts.iter().enumerate() {
            if *n > parts[best] {
                best = j;
            }
        }
        PARTS[best]
    });
    let now_frac = local(now).map_or(0., |t| t.num_seconds_from_midnight() as f32 / 86_400.);
    Heard { rows, week, latest, today, peak, now_frac }
}

/// The most recently heard loaded row, whose cover colours the page.
pub(super) fn latest_row(d: &Detail) -> Option<Value> {
    let mut best: Option<(i64, &Value)> = None;
    for i in 0..d.total.min(DIAL_ROWS) {
        if let Some(v) = d.row(i)
            && let Some(ms) = played_ms(v)
            && best.is_none_or(|(m, _)| ms > m)
        {
            best = Some((ms, v));
        }
    }
    best.map(|(_, v)| v.clone()).or_else(|| d.row(0).cloned())
}

// ---------------------------------------------------------------------------------------------
// The dial
// ---------------------------------------------------------------------------------------------

/// What the dial and the list share between frames: where the dial sits, where its dots are,
/// which dot the pointer is on and which row it rests on.
#[derive(Default)]
pub(super) struct DialHit {
    origin: Cell<(f32, f32)>,
    pips: RefCell<Vec<(f32, f32, f32, usize)>>,
    hot: Cell<Option<usize>>,
    row: Cell<Option<usize>>,
    since: Cell<Option<(Option<usize>, Instant)>>,
    /// The day column under the pointer, in days ago, and the last one shown while it fades.
    day: Cell<Option<usize>>,
    shown_day: Cell<Option<usize>>,
}

struct DialPaint {
    rr: f32,
    face: Hsla,
    groove: Hsla,
    lit: Hsla,
    tick: Hsla,
    hand: Hsla,
    face_k: f32,
    groove_k: [f32; DAYS],
    tick_k: f32,
    hand_k: f32,
    now: f32,
    spiral: bool,
    cover_r: f32,
    /// Dots relative to the centre: x, y, radius, colour and entrance.
    pips: Vec<(f32, f32, f32, Hsla, f32)>,
    hot: Option<(f32, f32, f32, f32)>,
    pulse: Option<(f32, f32, f32, f32)>,
    sheen: Option<f32>,
    /// A day's groove drawn bright while its column is pointed at: days ago and strength.
    ring: Option<(usize, f32)>,
}

fn paint_dial(w: &mut Window, b: Bounds<Pixels>, p: &DialPaint) {
    let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
    let rr = p.rr;
    let c = (rr, rr);
    let at = |r: f32, a: f32| (c.0 + r * a.cos(), c.1 + r * a.sin());
    let top = -PI / 2.;
    if p.face_k > 0.005 {
        dot(w, o, c, rr * 0.985 * (0.92 + 0.08 * p.face_k), p.face.opacity(p.face_k.min(1.)));
    }
    let (r_out, r_in) = (rr * R_OUT, rr * R_IN);
    let gap = (r_out - r_in) / (DAYS - 1) as f32;
    if p.spiral {
        let n = (480. * p.groove_k[0]) as usize;
        let pts: Pts = (0..=n)
            .map(|j| {
                let u = j as f32 / 480.;
                at(r_out - u * (r_out - r_in), top + u * SPIRAL_TURNS * TAU)
            })
            .collect();
        stroke_line(w, o, &pts, false, 1., p.groove);
    } else {
        for day in 0..DAYS {
            let k = p.groove_k[day];
            if k > 0.003 {
                stroke_line(w, o, &arc_pts(c.0, c.1, r_out - day as f32 * gap, top, top + TAU * k), false, 1., p.groove);
            }
        }
        if let Some((day, k)) = p.ring
            && k > 0.005
        {
            let r = r_out - day as f32 * gap;
            stroke_line(w, o, &arc_pts(c.0, c.1, r, top, top + TAU * k.min(1.)), false, 1.8, p.lit.opacity(0.7 * k.min(1.)));
        }
        // Today's groove, lit from midnight up to now.
        let lit = p.now * p.hand_k.min(1.);
        if lit > 0.002 {
            stroke_line(w, o, &arc_pts(c.0, c.1, r_out, top, top + TAU * lit), false, 2.4, p.lit);
        }
    }
    // Hour ticks; the quarters carry words instead.
    if p.tick_k > 0.005 {
        for h in 0..24 {
            if h % 6 == 0 {
                continue;
            }
            let a = top + h as f32 / 24. * TAU;
            let (r0, r1) = if h % 3 == 0 { (0.79, 0.855) } else { (0.808, 0.836) };
            stroke_line(w, o, &[at(rr * r0, a), at(rr * r1, a)], false, 1.2, p.tick.opacity(p.tick_k.min(1.)));
        }
    }
    // The label's rim.
    stroke_line(w, o, &circle_pts(c.0, c.1, p.cover_r + 4., 96), true, 1., p.groove);
    if let Some(s) = p.sheen {
        stroke_line(w, o, &arc_pts(c.0, c.1, p.cover_r + 4., s, s + 1.15), false, 2.2, p.lit);
    }
    // The hand at the present moment.
    if p.hand_k > 0.005 {
        let k = p.hand_k.min(1.);
        let a = top + TAU * p.now * p.hand_k;
        stroke_line(w, o, &[at(p.cover_r + 9., a), at(r_out + 8., a)], false, 1.5, p.hand.opacity(k));
        let tip = at(r_out, a);
        dot(w, o, tip, 6.5, p.lit.opacity(0.24 * k));
        dot(w, o, tip, 3.4, p.lit.opacity(k));
    }
    // The songs heard.
    for &(x, y, r, col, k) in &p.pips {
        if k > 0.01 {
            dot(w, o, (c.0 + x, c.1 + y), r * k, col);
        }
    }
    if let Some((x, y, r, ph)) = p.pulse {
        stroke_line(w, o, &circle_pts(c.0 + x, c.1 + y, r + 3. + ph * 15., 48), true, 1.3, p.lit.opacity((1. - ph).powf(1.4) * 0.65));
    }
    if let Some((x, y, r, k)) = p.hot {
        let a = y.atan2(x);
        let dist = (x * x + y * y).sqrt();
        if dist > p.cover_r + r + 14. {
            let end = (c.0 + x - (r + 6.) * a.cos(), c.1 + y - (r + 6.) * a.sin());
            stroke_line(w, o, &[at(p.cover_r + 6., a), end], false, 1.2, p.hand.opacity(0.55 * k));
        }
        stroke_line(w, o, &circle_pts(c.0 + x, c.1 + y, r + 3. + 2.5 * k, 40), true, 1.6, p.lit.opacity(k));
        dot(w, o, (c.0 + x, c.1 + y), r * (1. + 0.4 * k), p.lit);
    }
}

/// A circle inside the stage, broken where it would cross the stage's rounded corners.
#[allow(clippy::too_many_arguments)]
fn ring_in_card(w: &mut Window, o: (f32, f32), c: (f32, f32), r: f32, bw: f32, bh: f32, width: f32, color: Hsla) {
    if color.a <= 0.002 {
        return;
    }
    let n = ((r * 0.6) as usize).clamp(64, 420);
    let mut run: Pts = Vec::new();
    for j in 0..=n {
        let a = j as f32 / n as f32 * TAU;
        let p = (c.0 + r * a.cos(), c.1 + r * a.sin());
        let inside = p.0 >= -4. && p.0 <= bw + 4. && p.1 >= -4. && p.1 <= bh + 4. && clear_of_corners(p.0, p.1, width, bw, bh, RADIUS);
        if inside {
            run.push(p);
        } else if !run.is_empty() {
            stroke_line(w, o, &run, false, width, color);
            run.clear();
        }
    }
    stroke_line(w, o, &run, false, width, color);
}

fn icon_glyph(icon: &str) -> String {
    icon.split_whitespace().last().unwrap_or("cloud").trim_start_matches("pi-").to_owned()
}

impl Library {
    /// The history's sources: this computer, every platform, then each signed-in provider.
    fn recent_source_opts(&self) -> Vec<(String, String, String)> {
        [
            ("local".to_owned(), "本地音乐".to_owned(), "pi pi-desktop".to_owned()),
            ("all".to_owned(), "全平台".to_owned(), "pi pi-bolt".to_owned()),
        ]
        .into_iter()
        .chain(self.recent_sources.iter().map(|(id, name, icon)| (id.clone(), super::super::view::source_word(name, false), icon.clone())))
        .collect()
    }

    // -----------------------------------------------------------------------------------------
    // Header
    // -----------------------------------------------------------------------------------------

    pub(in crate::provider_library) fn echo_recent_header(&mut self, source: &str, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(fr) = self.echo.frame.clone() else {
            return div().into_any_element();
        };
        let mo = fr.mo(fr.enter);
        let k = fr.k;
        let stage = self.recent_stage(&fr, &mo, source, w, cx);
        let tools = self.recent_tools(&fr, &mo, source, w, cx);
        let mut col = div()
            .w_full()
            .flex()
            .flex_col()
            .pt(px(twilight_ui::nova::space(TOP)))
            .font_family(twilight_ui::nova::hei())
            .text_color(k.ink)
            .child(stage)
            .child(div().mt(px(twilight_ui::nova::space(26.))).child(tools));
        let status = self.commands.recent_status.clone();
        if !status.is_empty() {
            let b = mo.beat(Some(mo.enter));
            col = col.child(rise(
                div()
                    .mt(px(twilight_ui::nova::space(16.)))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .min_w_0()
                    .child(glyph(0, fr.tn.accent, 7.))
                    .child(audit("recent-selection-status", hei(13., FontWeight::MEDIUM).text_color(k.soft).truncate().child(status)).min_w_0()),
                b.out(0.35, 0.8),
                8.,
            ));
        }
        let (total, loading, selecting) = self
            .detail
            .as_ref()
            .map_or((0, false, false), |d| (d.total, self.busy || !d.pending.is_empty(), d.selection.len() > 0));
        if !self.error.is_empty() {
            col = col.child(self.recent_failure(&fr, &mo, w, cx));
        } else if total == 0 {
            col = col.child(if loading { self.echo_skeleton(&fr, &mo) } else { self.recent_empty(&fr, &mo, w, cx) });
        } else {
            if selecting {
                col = col.child(div().mt(px(twilight_ui::nova::space(18.))).child(self.recent_bulk(&fr, &mo, w, cx)));
            }
            let b = mo.beat(Some(mo.enter));
            col = col.child(rise(div().mt(px(twilight_ui::nova::space(if selecting { 10. } else { 18. }))).child(Self::recent_heading(&fr)), b.out(0.4, 0.8), 10.));
        }
        if fr.on && mo.want.get() && w.is_window_active() {
            w.request_animation_frame();
        }
        Self::echo_column(&fr, col).into_any_element()
    }

    /// The column heading, also drawn as the sticky heading once the header scrolls away.
    fn recent_heading(fr: &Frame) -> AnyElement {
        let k = fr.k;
        let label = |text: &'static str| hei(12., FontWeight::MEDIUM).text_color(k.mute).whitespace_nowrap().child(text);
        let index_w = if fr.cols.narrow { 44. } else { 56. };
        div()
            .w_full()
            .h(px(HEAD_H))
            .flex()
            .items_center()
            .bg(k.page)
            .border_b_1()
            .border_color(k.hair)
            .child(div().w(px(index_w)).flex_shrink_0().flex().justify_center().child(label("#")))
            .child(div().w(px(48.)).flex_shrink_0().child(label("标题")))
            .child(div().flex_grow(1.).flex_basis(px(0.)).min_w_0().pl(px(14.)).pr(px(16.)))
            .when(fr.cols.album, |d| d.child(div().flex_grow(1.).flex_basis(px(0.)).min_w_0().pr(px(16.)).child(label("专辑"))))
            .when(!fr.cols.narrow, |d| d.child(div().w(px(WHEN_W)).flex_shrink_0().child(label("播放时间"))))
            .when(fr.cols.hearts, |d| d.child(div().w(px(44.)).flex_shrink_0()))
            .child(div().w(px(84.)).pr(px(22.)).flex_shrink_0().flex().justify_end().child(label("时长")))
            .into_any_element()
    }

    /// The heading pinned over the history once the header has scrolled away.
    pub(in crate::provider_library) fn echo_recent_sticky(&self, gutter: f32) -> Option<AnyElement> {
        let fr = self.echo.frame.clone()?;
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right(px(gutter))
                .bg(fr.k.page)
                .flex()
                .justify_center()
                .child(div().w_full().max_w(px(twilight_ui::nova::column(MAX_W))).px(px(fr.side)).occlude().child(audit("stream-sticky-heading", Self::recent_heading(&fr))))
                .into_any_element(),
        )
    }

    // -----------------------------------------------------------------------------------------
    // Stage
    // -----------------------------------------------------------------------------------------

    fn recent_stage(&mut self, fr: &Frame, mo: &Mo, source: &str, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = &self.detail else {
            return div().into_any_element();
        };
        let f = fr.f;
        let b = mo.beat(Some(mo.enter));
        let now = current_analytics_anchor_ms();
        let h = heard(d, now);
        let total = d.total;
        let minutes = d.duration / 60.;
        let disabled = self.busy || total == 0;
        let cw = fr.cw;
        let wide = cw >= 640.;
        let list_playing = fr.list_playing();
        let live = fr.on && list_playing;
        let hit = self.echo.dial.clone();
        let source_name = self
            .recent_source_opts()
            .into_iter()
            .find(|(id, _, _)| id == source)
            .map(|(_, name, _)| name)
            .unwrap_or_else(|| source.to_owned());

        // What the words and caption say, read while the history is borrowed.
        let playing_title = fr.current_row.filter(|_| fr.current_row.is_some()).and_then(|r| d.row(r)).map(|v| string(v, "title"));
        let latest = h.latest.and_then(|(i, ms)| d.row(i).map(|v| (string(v, "title"), when_words(ms, now))));
        let focus = hit.hot.get().or(hit.row.get());
        let caption_key = focus.map(|i| i + DAYS).or(hit.day.get());
        let focus_words = focus.and_then(|i| d.row(i)).map(|v| {
            let when = played_ms(v).map(|ms| when_words(ms, now)).unwrap_or_default();
            let artist = string(v, "artist");
            let line = match (when.is_empty(), artist.trim().is_empty()) {
                (false, false) => format!("{when} · {artist}"),
                (false, true) => when,
                (true, false) => artist,
                _ => String::new(),
            };
            (string(v, "title"), line)
        });
        let latest_index = h.latest.map(|(i, _)| i).unwrap_or(0);
        let mut per_day = [0usize; DAYS];
        let mut spans: [Option<(i64, i64)>; DAYS] = [None; DAYS];
        for &(_, age, _, ms, _) in &h.week {
            let a = age as usize;
            per_day[a] += 1;
            spans[a] = Some(spans[a].map_or((ms, ms), |(lo, hi)| (lo.min(ms), hi.max(ms))));
        }
        let today_wd = local(now).map_or(0, |t| t.weekday().num_days_from_sunday() as usize);
        let day_word = |age: usize| match age {
            0 => "今天".to_owned(),
            1 => "昨天".to_owned(),
            _ => weekday_name((today_wd + 7 - age % 7) % 7, false).to_owned(),
        };
        let hhmm = |ms: i64| local(ms).map(|t| format!("{:02}:{:02}", t.hour(), t.minute())).unwrap_or_default();
        let day_words = hit.day.get().filter(|_| focus.is_none() && !h.week.is_empty()).map(|age| {
            let count = per_day[age];
            let line2 = match spans[age] {
                Some((lo, hi)) if count > 1 => format!("最早 {} · 最晚 {}", hhmm(lo), hhmm(hi)),
                Some((lo, _)) => format!("在 {} 听过", hhmm(lo)),
                None => "这一天没有听歌".to_owned(),
            };
            (format!("{} · {} 首", day_word(age), count), line2)
        });

        // The dial's dots.
        let side = if wide { twilight_ui::nova::tile((cw * 0.27).clamp(210., 288.)) } else { (cw * 0.62).clamp(200., 280.) };
        let rr = side / 2.;
        let scale = (rr / 130.).clamp(0.85, 1.2);
        let (r_out, r_in) = (rr * R_OUT, rr * R_IN);
        let gap = (r_out - r_in) / (DAYS - 1) as f32;
        let cover_r = rr * R_COVER;
        let spiral = h.week.is_empty() && !h.rows.is_empty();
        let size_of = |dur: f32| (1.9 + 2.6 * (dur / 360.).clamp(0., 1.)) * scale;
        // Index, x, y, radius, age in days and entrance rank.
        let mut spots: Vec<(usize, f32, f32, f32, f32, usize)> = Vec::new();
        if spiral {
            for (j, (i, _, dur)) in h.rows.iter().take(SPIRAL_DOTS).enumerate() {
                let u = j as f32 / SPIRAL_DOTS as f32;
                let a = -PI / 2. + u * SPIRAL_TURNS * TAU;
                let r = r_out - u * (r_out - r_in);
                spots.push((*i, r * a.cos(), r * a.sin(), size_of(*dur), u * 6., j));
            }
        } else {
            let mut order: Vec<usize> = (0..h.week.len()).collect();
            order.sort_by_key(|&j| std::cmp::Reverse(h.week[j].3));
            let mut rank = vec![0; h.week.len()];
            for (r, j) in order.into_iter().enumerate() {
                rank[j] = r;
            }
            for (j, (i, age, frac, _, dur)) in h.week.iter().enumerate() {
                let a = -PI / 2. + frac * TAU;
                let r = r_out - *age as f32 * gap + ((*i % 3) as f32 - 1.) * gap * 0.22;
                spots.push((*i, r * a.cos(), r * a.sin(), size_of(*dur), *age as f32, rank[j]));
            }
        }
        *hit.pips.borrow_mut() = spots.iter().map(|s| (s.1 + rr, s.2 + rr, s.3, s.0)).collect();
        let n = spots.len().max(1) as f32;
        // The day column under the pointer dims the other days on the dial.
        if let Some(day) = hit.day.get() {
            hit.shown_day.set(Some(day));
        }
        let dk = glide("rc-echo-day-dim", if hit.day.get().is_some() && !spiral { 1. } else { 0. }, 0.28, mo, w, cx);
        let shown_day = hit.shown_day.get().filter(|_| dk > 0.005);
        let pips = spots
            .iter()
            .map(|&(_, x, y, r, age, rank)| {
                // Today in the pill's colour; earlier days fade towards the field.
                let col = mix(f.pill, f.text, age.min(1.)).opacity(1. - 0.1 * age.min(6.));
                let k = back(b.lin(0.6 + rank as f32 * 0.9 / n, 0.42));
                let (col, r) = match shown_day {
                    Some(d) if d as f32 == age => (mix(col, f.pill, dk), r * (1. + 0.3 * dk)),
                    Some(_) => (col.opacity(1. - 0.75 * dk), r),
                    None => (col, r),
                };
                (x, y, r, col, k)
            })
            .collect::<Vec<_>>();
        let changed = match hit.since.get() {
            Some((seen, at)) if seen == caption_key => at,
            _ => {
                let at = Instant::now();
                hit.since.set(Some((caption_key, at)));
                at
            }
        };
        let fk = mo.beat(Some(changed.elapsed().as_secs_f32())).out(0., 0.35);
        let hot = focus.and_then(|i| spots.iter().find(|s| s.0 == i)).map(|s| (s.1, s.2, s.3, fk));
        let pulse = fr
            .current_row
            .filter(|_| list_playing)
            .and_then(|row| spots.iter().find(|s| s.0 == row))
            .map(|s| (s.1, s.2, s.3, if fr.on && twilight_ui::nova::ambient() { (fr.clock * 0.9).fract() } else { 0.3 }));
        let sheen = live.then(|| mo.loop_clock() * 1.4);
        if live && twilight_ui::nova::ambient() {
            mo.want.set(true);
        }
        let dp = Rc::new(DialPaint {
            rr,
            face: f.plate,
            groove: f.text.opacity(if f.light { 0.16 } else { 0.14 }),
            lit: f.pill,
            tick: f.text.opacity(0.42),
            hand: f.text.opacity(0.62),
            face_k: b.out(0.12, 0.9),
            groove_k: std::array::from_fn(|j| b.out(0.28 + j as f32 * 0.07, 1.1)),
            tick_k: b.out(0.5, 0.8),
            hand_k: b.out(0.75, 1.3),
            now: h.now_frac,
            spiral,
            cover_r,
            pips,
            hot,
            pulse,
            sheen,
            ring: shown_day.map(|d| (d, dk)),
        });

        // The label: the last song's cover, a button that plays it or pauses the history.
        let has_row = fr.current_row.is_some();
        let (cv_state, cv) = hover("rc-echo-hv-cover", mo, w, cx);
        let label_img = match &fr.cover {
            Some(url) => img(twilight_ui::resolve_image_source(url)).size_full().rounded_full().object_fit(ObjectFit::Cover).into_any_element(),
            None => div()
                .size_full()
                .rounded_full()
                .bg(mix(f.bg, f.ink, 0.35))
                .flex()
                .items_center()
                .justify_center()
                .child(glyph(3, f.text, cover_r * 0.7))
                .into_any_element(),
        };
        let pk = if has_row { fr.pause_k } else { 0. };
        let disc = (cover_r * 0.9).clamp(30., 48.);
        let ck = back(b.lin(0.32, 0.75));
        let label = div()
            .id("recent-echo-cover")
            .role(Role::Button)
            .aria_label(if has_row { if fr.playing { "暂停" } else { "继续播放" } } else { "播放上次听到的歌曲" })
            .absolute()
            .left(px(rr - cover_r))
            .top(px(rr - cover_r))
            .size(px(cover_r * 2.))
            .rounded_full()
            .cursor_pointer()
            .on_hover(track_hover(&cv_state))
            .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                if has_row {
                    s.echo_toggle(cx);
                } else if s.detail.as_ref().is_some_and(|d| d.total > latest_index) && !s.busy {
                    s.play(latest_index, false, false, cx);
                }
            }))
            .child(label_img)
            .child(div().absolute().inset_0().rounded_full().bg(hex(0x000000).opacity(0.28 * cv)))
            .child(div().absolute().inset_0().flex().items_center().justify_center().child(posed(
                div()
                    .size(px(disc))
                    .rounded_full()
                    .bg(f.pill)
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(cv)
                    .child(posed(play_pause_mark(f.on_pill, disc * 0.32, pk), 1., if pk > 0.5 { 0. } else { disc * 0.03 }, 0.)),
                0.7 + 0.3 * cv,
                0.,
                0.,
            )));
        let label = posed(label.opacity(ck.clamp(0., 1.)), (0.6 + 0.4 * ck).max(0.01) * (1. + 0.04 * cv), 0., 0.);

        // Words at the quarters.
        let tk = b.out(0.55, 0.8);
        let words_r = rr * 0.842;
        let quarters = [(0., "午夜"), (6., "清晨"), (12., "正午"), (18., "傍晚")].map(|(hr, text)| {
            let a = -PI / 2. + hr / 24. * TAU;
            div()
                .absolute()
                .left(px(rr + words_r * a.cos() - 20.))
                .top(px(rr + words_r * a.sin() - 8.))
                .w(px(40.))
                .h(px(16.))
                .flex()
                .items_center()
                .justify_center()
                .opacity(tk)
                .child(hei(10., FontWeight::MEDIUM).line_height(px(14.)).text_color(f.soft).child(text))
        });

        let hit_paint = hit.clone();
        let dial_paint = dp.clone();
        let paint = canvas(
            move |bounds, _, _| hit_paint.origin.set((bounds.origin.x.as_f32(), bounds.origin.y.as_f32())),
            move |bounds, _, w, _| paint_dial(w, bounds, &dial_paint),
        )
        .absolute()
        .inset_0();
        let hit_move = hit.clone();
        let hit_out = hit.clone();
        let hit_click = hit.clone();
        let pointing = hit.hot.get().is_some();
        let mut dial = div()
            .id("recent-echo-dial")
            .relative()
            .size(px(side))
            .flex_shrink_0()
            .child(paint)
            .children(quarters)
            .child(label)
            .on_mouse_move(move |e: &MouseMoveEvent, w, _| {
                let (ox, oy) = hit_move.origin.get();
                let (x, y) = (e.position.x.as_f32() - ox, e.position.y.as_f32() - oy);
                let found = if ((x - rr).powi(2) + (y - rr).powi(2)).sqrt() < cover_r + 3. {
                    None
                } else {
                    hit_move
                        .pips
                        .borrow()
                        .iter()
                        .map(|&(px_, py_, r, i)| (((px_ - x).powi(2) + (py_ - y).powi(2)).sqrt() - r, i))
                        .filter(|(d, _)| *d <= 8.)
                        .min_by(|a, b| a.0.total_cmp(&b.0))
                        .map(|(_, i)| i)
                };
                if found != hit_move.hot.get() {
                    hit_move.hot.set(found);
                    w.refresh();
                }
            })
            .on_hover(move |over, w, _| {
                if !*over && hit_out.hot.get().is_some() {
                    hit_out.hot.set(None);
                    w.refresh();
                }
            })
            .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                if let Some(i) = hit_click.hot.get()
                    && !s.busy
                {
                    s.play(i, false, false, cx);
                }
            }));
        if pointing {
            dial = dial.cursor_pointer();
        }
        let dial_k = b.out(0.08, 1.0);
        let dial = div().on_children_prepainted(record("recent-echo-dial")).child(posed(dial, 0.9 + 0.1 * dial_k, 0., 0.));

        // The caption under the dial.
        let (line1, line2) = focus_words.or(day_words).unwrap_or_else(|| {
            if spiral {
                (format!("最近听过 {} 首", h.rows.len().min(SPIRAL_DOTS)), "从外向内，由近及远".to_owned())
            } else if h.week.is_empty() {
                ("还没有播放足迹".to_owned(), "播放歌曲后，这里会留下足迹".to_owned())
            } else {
                let lead = match h.peak {
                    Some(part) => format!("近七日听过 {} 首 · 多在{part}", h.week.len()),
                    None => format!("近七日听过 {} 首", h.week.len()),
                };
                (lead, "每一圈是一天，越靠外越近".to_owned())
            }
        });
        let caption = div()
            .w(px(side + 40.))
            .h(px(42.))
            .flex()
            .flex_col()
            .items_center()
            .child(hei(14., FontWeight::SEMIBOLD).w_full().text_center().truncate().text_color(f.text).child(line1))
            .child(hei(12.5, FontWeight::MEDIUM).w_full().text_center().truncate().text_color(f.soft).child(line2));
        let caption = rise(div().child(rise(caption, 0.35 + 0.65 * fk, 4.)), b.out(0.9, 0.8), 8.);

        // Actions.
        let mut pills = div().flex().flex_wrap().items_center().gap(px(10.));
        let add = |el: AnyElement, n: usize| rise(div().child(el), b.out(0.42 + n as f32 * 0.05, 0.9), 12.);
        let play = self.echo_pill("stream-play-all", "播放全部".into(), 0, true, !disabled, fr, mo, |s, _, cx| s.play(0, false, false, cx), w, cx);
        pills = pills.child(add(play, 0));
        let shuffle = self.echo_pill(
            "stream-shuffle",
            "随机播放".into(),
            1,
            false,
            !disabled,
            fr,
            mo,
            move |s, _, cx| {
                if let Some(d) = &s.detail
                    && d.total > 0
                {
                    let i = (uuid::Uuid::new_v4().as_u128() % d.total as u128) as usize;
                    s.play(i, true, false, cx);
                }
            },
            w,
            cx,
        );
        pills = pills.child(add(shuffle, 1));

        // Figures, counting up on entrance.
        let marks = [f.pill, mix(f.pill, f.text, 0.5), f.text];
        let kf = |i: usize| b.out(0.22 + i as f32 * 0.07, 1.5) as f64;
        let mut items: Vec<(Option<&'static str>, String, &'static str)> = vec![(None, grouped((total as f64 * kf(0)).round() as u64), "首歌曲")];
        if minutes >= 1. {
            let (value, unit) = time_parts(minutes, minutes * kf(1));
            items.push((None, value, unit));
        }
        if h.today > 0 {
            let at = items.len();
            items.push((Some("今天"), grouped((h.today as f64 * kf(at)).round() as u64), "首"));
        } else if !h.week.is_empty() {
            let at = items.len();
            items.push((Some("近七日"), grouped((h.week.len() as f64 * kf(at)).round() as u64), "首"));
        }
        let mut figures = div().flex().flex_wrap().items_end().gap_x(px(30.)).gap_y(px(10.));
        for (i, (lead, value, unit)) in items.into_iter().enumerate() {
            let gk = back(b.lin(0.24 + i as f32 * 0.07, 0.6));
            let cell = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(posed(glyph(i, marks[i % 3], 9.), gk.max(0.01), 0., 0.))
                .when_some(lead, |d, lead| d.child(hei(13., FontWeight::MEDIUM).text_color(f.soft).child(lead)))
                .child(figure(twilight_ui::nova::title(22.), FontWeight::SEMIBOLD).text_color(f.text).child(value))
                .child(hei(13., FontWeight::MEDIUM).text_color(f.soft).child(unit));
            figures = figures.child(rise(cell, b.out(0.16 + i as f32 * 0.07, 0.9), 14.));
        }

        // The week as beads: a column a day, a bead a song, oldest on the left. Pointing at a
        // column lights its groove on the dial; pointing at a dot lights its column.
        let dot_day = focus.and_then(|i| h.week.iter().find(|v| v.0 == i)).map(|v| v.1 as usize);
        let lit_day = hit.day.get().or(dot_day);
        let most = per_day.iter().copied().max().unwrap_or(0).max(6);
        let pitch = (72. / most as f32).min(9.);
        let bead = (pitch * 0.68).clamp(3., 6.);
        let mut strip = div().flex().items_end().gap(px(4.));
        for col in 0..DAYS {
            let age = DAYS - 1 - col;
            let count = per_day[age];
            let hk = glide(format!("rc-echo-day-hk-{age}"), if lit_day == Some(age) { 1. } else { 0. }, 0.24, mo, w, cx);
            let base = if age == 0 { f.pill } else { f.text.opacity(0.5) };
            let color = mix(base, f.pill, hk);
            let mut beads = div().flex().flex_col().items_center().justify_end().gap(px(pitch - bead)).h(px(76.));
            if count == 0 {
                beads = beads.child(div().size(px(bead)).rounded_full().border_1().border_color(f.text.opacity(0.28)));
            }
            for m in 0..count.min(most) {
                let from_bottom = count.min(most) - 1 - m;
                let k = back(b.lin(0.46 + col as f32 * 0.045 + from_bottom as f32 * 0.018, 0.4));
                beads = beads.child(posed(div().size(px(bead)).rounded_full().bg(color), k.max(0.01) * (1. + 0.18 * hk), 0., 0.));
            }
            let hit_day = hit.clone();
            let number = figure(11.5, FontWeight::SEMIBOLD)
                .h(px(16.))
                .text_color(f.text)
                .opacity(hk)
                .child(count.to_string());
            let label = hei(11.5, if age == 0 { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                .line_height(px(16.))
                .whitespace_nowrap()
                .text_color(if age == 0 { f.text } else { mix(f.soft, f.text, hk) })
                .child(if age == 0 { "今天".to_owned() } else { day_word(age).trim_start_matches('周').to_owned() });
            let column = div()
                .id(SharedString::from(format!("recent-echo-day-{age}")))
                .w(px(34.))
                .pt(px(4.))
                .pb(px(6.))
                .rounded(twilight_ui::nova::rad(17.))
                .bg(f.text.opacity(0.08 * hk))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.))
                .on_hover(move |over, w, _| {
                    if *over {
                        hit_day.day.set(Some(age));
                    } else if hit_day.day.get() == Some(age) {
                        hit_day.day.set(None);
                    }
                    w.refresh();
                })
                .child(number)
                .child(beads)
                .child(label);
            strip = strip.child(waudit(format!("recent-echo-day-{age}"), column));
        }
        let strip = rise(div().child(strip), b.out(0.4, 0.9), 12.);
        let show_strip = !h.week.is_empty();

        // Words.
        let kicker = div()
            .flex()
            .items_center()
            .gap(px(9.))
            .min_w_0()
            .child(glyph(3, f.pill, 10.))
            .child(hei(13., FontWeight::SEMIBOLD).text_color(f.soft).whitespace_nowrap().child("播放足迹"))
            .child(div().w(px(3.)).h(px(3.)).rounded_full().bg(f.soft).flex_shrink_0())
            .child(hei(13., FontWeight::MEDIUM).text_color(f.soft).min_w_0().truncate().child(source_name));
        let headline = hei(twilight_ui::nova::title(if wide { 44. } else { 32. }), FontWeight::BOLD)
            .line_height(px(twilight_ui::nova::title(if wide { 54. } else { 40. })))
            .text_color(f.text)
            .child("最近播放");
        let status = match (playing_title.filter(|_| list_playing), latest) {
            (Some(title), _) => Some((true, "正在播放", title, None)),
            (None, Some((title, when))) => Some((false, "上次听到", title, Some(when).filter(|w| !w.is_empty()))),
            _ => None,
        };
        let status = status.map(|(_, lead, title, when)| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .min_w_0()
                .child(glyph(0, f.pill, 8.))
                .child(hei(14., FontWeight::MEDIUM).text_color(f.soft).whitespace_nowrap().child(lead))
                .child(hei(14., FontWeight::SEMIBOLD).text_color(f.text).min_w_0().truncate().child(title))
                .when_some(when, |d, when| {
                    d.child(div().w(px(3.)).h(px(3.)).rounded_full().bg(f.soft).flex_shrink_0())
                        .child(hei(14., FontWeight::MEDIUM).text_color(f.soft).whitespace_nowrap().child(when))
                })
        });
        let top_group = div()
            .flex()
            .flex_col()
            .min_w_0()
            .child(rise(kicker, b.out(0.05, 0.8), 12.))
            .child(rise(div().mt(px(12.)).child(headline), b.out(0.1, 0.9), 22.))
            .when_some(status, |d, s| d.child(rise(div().mt(px(10.)).child(s), b.out(0.18, 0.9), 14.)));

        // Rings rolling off the dial, behind everything.
        let ring_hit = hit.clone();
        let ring_k = b.out(0.25, 1.6);
        let ring_c = f.text;
        let phase = if live { (mo.loop_clock() * 0.12).fract() } else { 0. };
        let rings = canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                let o = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
                let (bw, bh) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
                let (ox, oy) = ring_hit.origin.get();
                let c = (ox + rr - o.0, oy + rr - o.1);
                for j in 0..6 {
                    let u = (j as f32 + phase) / 6.;
                    let r = rr * (1.08 + u * 2.5) * (0.84 + 0.16 * ring_k);
                    let a = 0.085 * (1. - u).powf(1.2) * ring_k;
                    ring_in_card(w, o, c, r, bw, bh, 1.2, ring_c.opacity(a));
                }
            },
        )
        .absolute()
        .inset_0();

        let pad = if wide { 40. } else { 28. };
        let stage = if wide {
            let left = div()
                .flex_1()
                .min_w_0()
                .min_h(px(side + 52.))
                .flex()
                .flex_col()
                .justify_between()
                .child(top_group)
                .when(show_strip, |d| d.child(div().mt(px(18.)).child(strip)))
                .child(div().mt(px(22.)).flex().flex_col().gap(px(18.)).child(figures).child(pills));
            let right = div().flex_shrink_0().flex().flex_col().items_center().child(dial).child(div().mt(px(10.)).child(caption));
            div().relative().w_full().rounded(twilight_ui::nova::rad(RADIUS)).bg(f.bg).overflow_hidden().child(rings).child(
                div().relative().flex().items_center().gap(px(36.)).pl(px(pad)).pr(px(pad - 10.)).py(px(pad - 6.)).child(left).child(right),
            )
        } else {
            div().relative().w_full().rounded(twilight_ui::nova::rad(RADIUS)).bg(f.bg).overflow_hidden().child(rings).child(
                div()
                    .relative()
                    .p(px(pad))
                    .flex()
                    .flex_col()
                    .child(top_group)
                    .child(div().mt(px(22.)).w_full().flex().flex_col().items_center().child(dial).child(div().mt(px(8.)).child(caption)))
                    .child(div().mt(px(18.)).child(figures))
                    .child(div().mt(px(18.)).child(pills)),
            )
        };
        let stage = stage.on_children_prepainted(record("stream-echo-stage"));
        rise(stage, b.out(0., 0.8), 18.)
    }

    // -----------------------------------------------------------------------------------------
    // Toolbar: search, count, source, filters and refresh
    // -----------------------------------------------------------------------------------------

    fn recent_tools(&mut self, fr: &Frame, mo: &Mo, source: &str, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = fr.k;
        let tn = fr.tn;
        let wash = fr.wash();
        let b = mo.beat(Some(mo.enter));
        let narrow = fr.cw < 760.;
        let busy = self.busy;
        let query = self.sections.recent.text.clone();
        let total = self.detail.as_ref().map_or(0, |d| d.total);

        // Search.
        let input = w.use_keyed_state("rc-echo-query-input", cx, |w, cx| SettingsTextInput::new("rc-echo-query-input".to_owned(), String::new(), w, cx));
        let focus = input.read(cx).focus_handle();
        let focused = focus.is_focused(w);
        let target = cx.entity();
        let change: Rc<dyn Fn(String, &mut Window, &mut App)> = Rc::new(move |value, _, cx| {
            target.update(cx, |s, cx| {
                if s.sections.recent.text != value {
                    s.sections.recent.text = value;
                    s.reopen_recent(false, cx);
                }
            });
        });
        input.update(cx, |input, _| {
            input.configure_inline(
                &query,
                InlineInputOptions { placeholder: "搜索歌曲、歌手、专辑或文件夹".into(), masked: false, disabled: false, font_size: 14. },
                Some(change),
                None,
            );
            input.set_max_length(None);
            input.set_inline_ink(Some((k.ink, k.mute)));
        });
        let fk = glide("rc-echo-search-focus", if focused { 1. } else { 0. }, 0.3, mo, w, cx);
        let to_focus = focus.clone();
        let mut search = div()
            .id("rc-echo-search")
            .h(px(46.))
            .flex_1()
            .min_w(px(220.))
            .when(!narrow, |d| d.max_w(px(520.)))
            .pl(px(18.))
            .pr(px(10.))
            .flex()
            .items_center()
            .gap(px(12.))
            .rounded_full()
            .bg(mix(k.field, k.lift, fk))
            .border_1()
            .border_color(mix(k.hair, tn.accent.opacity(0.55), fk))
            .cursor_text()
            .on_mouse_down(MouseButton::Left, move |_, w, cx| w.focus(&to_focus, cx))
            .child(posed(search_mark(mix(k.mute, tn.accent, fk), 16.), 1. + 0.08 * fk, 0., 0.))
            .child(
                div()
                    .on_children_prepainted(record("ncm-recent-query"))
                    .h(px(24.))
                    .flex_1()
                    .min_w_0()
                    .font_family(twilight_ui::nova::hei())
                    .text_color(k.ink)
                    .child(input),
            );
        if !query.is_empty() {
            let (cs, chv) = hover("rc-echo-hv-clear", mo, w, cx);
            let (clear, _) = ctl("recent-echo-clear", true, w, cx);
            search = search.child(waudit(
                "recent-echo-clear",
                clear
                    .role(Role::Button)
                    .aria_label("清除搜索")
                    .size(px(28.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .bg(k.ink.opacity(0.05 + 0.07 * chv))
                    .focus_visible(move |s| s.border_2().border_color(wash))
                    .on_hover(track_hover(&cs))
                    .on_click(cx.listener(|s, _: &ClickEvent, _, cx| {
                        s.sections.recent.text.clear();
                        s.reopen_recent(false, cx);
                    }))
                    .child(cross_mark(mix(k.mute, k.ink, chv), 12.)),
            ));
        }
        let count_k = glide("rc-echo-count", total as f32, 0.45, mo, w, cx);
        let count = hei(13., FontWeight::MEDIUM)
            .text_color(k.mute)
            .whitespace_nowrap()
            .child(format!("{} 首", grouped(count_k.round().max(0.) as u64)));

        // Source, filters and refresh.
        let sources = self.recent_source_menu(fr, mo, source, w, cx);
        let filters = self.recent_filter_menu(fr, mo, w, cx);
        let (rs, rhv) = hover("rc-echo-hv-refresh", mo, w, cx);
        let angle = if busy && fr.on {
            mo.want.set(true);
            fr.clock * TAU * 0.8
        } else {
            -0.5 + rhv * PI
        };
        let (refresh, _) = ctl("stream-refresh", true, w, cx);
        let refresh = refresh
            .role(Role::Button)
            .aria_label(if busy { "正在刷新" } else { "刷新播放记录" })
            .size(px(44.))
            .rounded_full()
            .bg(mix(k.field, wash, rhv))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .focus_visible(move |s| s.border_2().border_color(wash))
            .on_hover(track_hover(&rs))
            .on_click(cx.listener(|s, _: &ClickEvent, _, cx| s.reopen_recent(false, cx)))
            .child(reload_mark(mix(k.soft, tn.accent, if busy { 1. } else { rhv }), 18., angle, 1.7));
        let tools = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .flex_shrink_0()
            .child(sources)
            .child(filters)
            .child(div().w(px(1.)).h(px(20.)).mx(px(2.)).bg(k.hair))
            .child(waudit("stream-refresh", refresh));
        let row = if narrow {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(search.w_full())
                .child(div().flex().items_center().gap(px(12.)).child(count).child(div().flex_1()).child(tools))
        } else {
            div().w_full().flex().items_center().gap(px(18.)).child(search).child(count).child(div().flex_1()).child(tools)
        };
        rise(row, b.out(0.3, 0.9), 14.)
    }

    /// The source pill and the menu it unfolds.
    fn recent_source_menu(&mut self, fr: &Frame, mo: &Mo, source: &str, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = fr.k;
        let tn = fr.tn;
        let wash = fr.wash();
        let opts = self.recent_source_opts();
        let (name, icon) = opts
            .iter()
            .find(|(id, _, _)| id == source)
            .map(|(_, n, i)| (n.clone(), i.clone()))
            .unwrap_or_else(|| (source.to_owned(), "pi pi-cloud".to_owned()));
        let open = self.menu == Menu::RecentSource;
        let shut_at = w.use_keyed_state("rc-echo-source-shut", cx, |_, _| None::<Instant>);
        let (tv_state, tv) = hover("rc-echo-hv-source", mo, w, cx);
        let flip = glide("rc-echo-source-flip", if open { 1. } else { 0. }, 0.3, mo, w, cx);
        let lit = tv.max(flip);
        let shut_seen = shut_at.clone();
        let (trigger, _) = ctl("ncm-recent-source", true, w, cx);
        let trigger = trigger
            .role(Role::ComboBox)
            .aria_label("播放记录来源")
            .aria_expanded(open)
            .cursor_pointer()
            .h(px(44.))
            .pl(px(16.))
            .pr(px(14.))
            .rounded_full()
            .flex()
            .items_center()
            .gap(px(9.))
            .bg(mix(k.field, wash, lit))
            .focus_visible(move |s| s.border_2().border_color(Hsla { a: 1., ..wash }))
            .on_hover(track_hover(&tv_state))
            .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                let just_shut = shut_seen.read(cx).is_some_and(|t| t.elapsed().as_millis() < 400);
                shut_seen.update(cx, |t, _| *t = None);
                if !just_shut {
                    s.menu = if s.menu == Menu::RecentSource { Menu::None } else { Menu::RecentSource };
                }
                cx.notify();
            }))
            .child(prime_icon(&icon_glyph(&icon), px(14.), mix(k.mute, tn.accent, lit)))
            .child(hei(13.5, FontWeight::MEDIUM).line_height(px(20.)).whitespace_nowrap().text_color(mix(k.ink, tn.accent, lit)).child(name))
            .child(chevron_mark(mix(k.mute, tn.accent, lit), 12., flip, 1.6));
        let mut root = div().relative().flex().flex_col().items_end().child(waudit("ncm-recent-source", trigger));
        if open {
            let at = *w.use_keyed_state("rc-echo-source-at", cx, |_, _| Instant::now()).read(cx);
            let mb = mo.beat(Some(at.elapsed().as_secs_f32()));
            let mk = mb.out(0., 0.42);
            let shut = shut_at.clone();
            let mut menu = Self::echo_menu_box(fr, "recent-source-popup", "播放记录来源", 236.).on_mouse_down_out(cx.listener(move |s, _, _, cx| {
                if s.menu == Menu::RecentSource {
                    s.menu = Menu::None;
                }
                shut.update(cx, |t, _| *t = Some(Instant::now()));
                cx.notify();
            }));
            for (n, (id, label, icon)) in opts.into_iter().enumerate() {
                let chosen = id == source;
                let key = format!("ncm-recent-{id}");
                let (est, ehv) = hover(format!("rc-echo-hv-src-{id}"), mo, w, cx);
                let sk = glide(format!("rc-echo-src-tick-{id}"), if chosen { 1. } else { 0. }, 0.32, mo, w, cx);
                let pick = id.clone();
                let entry = div()
                    .id(SharedString::from(key.clone()))
                    .role(Role::ListBoxOption)
                    .aria_label(label.clone())
                    .aria_selected(chosen)
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .h(px(38.))
                    .px(px(12.))
                    .rounded(twilight_ui::nova::rad(13.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .bg(wash.opacity(ehv.max(0.6 * sk)))
                    .focus_visible(move |s| s.bg(wash))
                    .on_hover(track_hover(&est))
                    .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        s.menu = Menu::None;
                        s.section_songs(NcmSongs::Recent(pick.clone()), json!({"id":"recent","name":"最近播放"}), cx);
                    }))
                    .child(div().w(px(16.)).flex_shrink_0().flex().justify_center().child(prime_icon(&icon_glyph(&icon), px(13.), mix(k.mute, tn.accent, ehv.max(sk)))))
                    .child(
                        hei(13.5, FontWeight::MEDIUM)
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .line_height(px(20.))
                            .text_color(mix(k.ink, tn.accent, ehv.max(sk)))
                            .child(label),
                    )
                    .child(div().w(px(16.)).flex_shrink_0().child(tick_mark(tn.accent, 16., sk, 1.8)));
                menu = menu.child(rise(waudit(key, entry), mb.out(0.04 + n as f32 * 0.03, 0.36), 6.));
            }
            let menu = posed(menu.opacity(mk), 0.94 + 0.06 * mk, 0., -10. * (1. - mk));
            root = root.child(
                div().absolute().right_0().top_0().child(deferred(Self::echo_drop(menu)).with_priority(5)),
            );
        }
        root.into_any_element()
    }

    /// The filter pill, with the number of filters in use, and the filter panel.
    fn recent_filter_menu(&mut self, fr: &Frame, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = fr.k;
        let tn = fr.tn;
        let wash = fr.wash();
        let open = self.menu == Menu::RecentFilters;
        let active = self.sections.recent.filter_count();
        let shut_at = w.use_keyed_state("rc-echo-filter-shut", cx, |_, _| None::<Instant>);
        let (tv_state, tv) = hover("rc-echo-hv-filter", mo, w, cx);
        let flip = glide("rc-echo-filter-flip", if open { 1. } else { 0. }, 0.3, mo, w, cx);
        let lit = tv.max(flip);
        let shut_seen = shut_at.clone();
        let (trigger, _) = ctl("ncm-recent-filter", true, w, cx);
        let badge_k = glide("rc-echo-filter-badge", if active > 0 { 1. } else { 0. }, 0.32, mo, w, cx);
        let trigger = trigger
            .role(Role::Button)
            .aria_label(if active > 0 { format!("筛选，已启用 {active} 项") } else { "筛选".to_owned() })
            .aria_expanded(open)
            .cursor_pointer()
            .h(px(44.))
            .pl(px(16.))
            .pr(px(14.))
            .rounded_full()
            .flex()
            .items_center()
            .gap(px(9.))
            .bg(mix(k.field, wash, lit))
            .focus_visible(move |s| s.border_2().border_color(Hsla { a: 1., ..wash }))
            .on_hover(track_hover(&tv_state))
            .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                let just_shut = shut_seen.read(cx).is_some_and(|t| t.elapsed().as_millis() < 400);
                shut_seen.update(cx, |t, _| *t = None);
                if !just_shut {
                    s.menu = if s.menu == Menu::RecentFilters { Menu::None } else { Menu::RecentFilters };
                }
                s.recent_select = None;
                cx.notify();
            }))
            .child(order_mark(mix(k.mute, tn.accent, lit), 14., 1.))
            .child(hei(13.5, FontWeight::MEDIUM).line_height(px(20.)).whitespace_nowrap().text_color(mix(k.ink, tn.accent, lit)).child("筛选"))
            .when(badge_k > 0.01 && active > 0, |d| {
                d.child(posed(
                    div()
                        .h(px(20.))
                        .min_w(px(20.))
                        .px(px(6.))
                        .rounded_full()
                        .bg(tn.accent)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(figure(11.5, FontWeight::SEMIBOLD).text_color(tn.on_accent).child(active.to_string())),
                    badge_k.max(0.01),
                    0.,
                    0.,
                ))
            })
            .child(chevron_mark(mix(k.mute, tn.accent, lit), 12., flip, 1.6));
        let mut root = div().relative().flex().flex_col().items_end().child(waudit("ncm-recent-filter", trigger));
        if open {
            let at = *w.use_keyed_state("rc-echo-filter-at", cx, |_, _| Instant::now()).read(cx);
            let mk = mo.beat(Some(at.elapsed().as_secs_f32())).out(0., 0.45);
            let look = (k.lift, k.hair, k.ink, k.mute, tn.accent, tn.on_accent, k.dark);
            let panel = self.recent_filter_panel(&fr.palette, Some(look), cx);
            let shut = shut_at.clone();
            let wrap = div()
                .occlude()
                .on_mouse_down_out(cx.listener(move |s, _, _, cx| {
                    if s.recent_select.is_none() && s.menu == Menu::RecentFilters {
                        s.menu = Menu::None;
                        shut.update(cx, |t, _| *t = Some(Instant::now()));
                        cx.notify();
                    }
                }))
                .child(panel);
            let wrap = posed(wrap.opacity(mk), 0.95 + 0.05 * mk, 0., -12. * (1. - mk));
            root = root.child(
                div().absolute().right_0().top_0().child(deferred(Self::echo_drop(wrap)).with_priority(5)),
            );
        }
        root.into_any_element()
    }

    /// Hangs a menu off the right edge of a 44-pixel pill: below it, or above it when the
    /// window has no room below.
    fn echo_drop(menu: impl IntoElement) -> gpui::Anchored {
        anchored()
            .position_mode(gpui::AnchoredPositionMode::Local)
            .attach(Bounds::new(point(px(0.), px(0.)), gpui::size(px(0.), px(44.))), Anchor::BottomRight)
            .anchor(Anchor::TopRight)
            .offset(point(px(0.), px(8.)))
            .snap_to_window_with_margin(px(8.))
            .child(menu)
    }

    /// The floating box the Echo menus draw in.
    fn echo_menu_box(fr: &Frame, id: &'static str, label: &'static str, width: f32) -> Stateful<Div> {
        let k = fr.k;
        div()
            .id(id)
            .role(Role::ListBox)
            .aria_label(label)
            .occlude()
            .w(px(width))
            .p(px(8.))
            .rounded(twilight_ui::nova::rad(22.))
            .bg(k.lift)
            .border_1()
            .border_color(k.hair)
            .shadow(vec![BoxShadow {
                color: hex(0x000000).opacity(if k.dark { 0.42 } else { 0.12 }),
                offset: point(px(0.), px(18.)),
                blur_radius: px(44.),
                spread_radius: px(-10.),
                inset: false,
            }])
            .font_family(twilight_ui::nova::hei())
            .flex()
            .flex_col()
            .gap(px(2.))
    }

    // -----------------------------------------------------------------------------------------
    // Selection, failure and empty states
    // -----------------------------------------------------------------------------------------

    fn recent_bulk(&mut self, fr: &Frame, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let tn = fr.tn;
        let count = self.detail.as_ref().map_or(0, |d| d.selection.len());
        let busy = self.commands.recent_job.is_some();
        let at = *w.use_keyed_state("rc-echo-bulk-at", cx, |_, _| Instant::now()).read(cx);
        let sb = mo.beat(Some(at.elapsed().as_secs_f32()));
        let bk = sb.out(0., 0.5);
        let shown = glide("rc-echo-bulk-count", count as f32, 0.4, mo, w, cx);
        let fg = tn.on_accent;
        if busy && fr.on {
            mo.want.set(true);
        }
        let mut bar = div()
            .id("recent-toolbar")
            .role(Role::Toolbar)
            .aria_label("批量操作")
            .w_full()
            .min_h(px(56.))
            .pl(px(24.))
            .pr(px(10.))
            .py(px(9.))
            .rounded(twilight_ui::nova::rad(28.))
            .bg(tn.accent)
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .mr(px(12.))
                    .child(hei(14., FontWeight::MEDIUM).text_color(fg.opacity(0.85)).child("已选"))
                    .child(figure(17., FontWeight::SEMIBOLD).text_color(fg).child(grouped(shown.round().max(0.) as u64)))
                    .child(hei(14., FontWeight::MEDIUM).text_color(fg.opacity(0.85)).child("首"))
                    .when(busy, |d| {
                        d.child(div().ml(px(10.)).child(reload_mark(fg, 15., fr.clock * TAU * 0.8, 1.6)))
                            .child(hei(13., FontWeight::MEDIUM).text_color(fg.opacity(0.85)).child("正在处理"))
                    }),
            )
            .child(div().flex_1());
        let danger = hex(0xe5484d);
        let actions = [
            ("all", "选中全部查询结果", Pick::All, 0u8),
            ("append", "添加到播放队列", Pick::Append, 0),
            ("loudness", "响度分析", Pick::Local(L::Loudness), 0),
            ("favorite", "切换应用收藏", Pick::Favorite, 0),
            ("tags", "编辑标签", Pick::Local(L::Tags), 0),
            ("remove", "从音乐库移除", Pick::Local(L::Remove), 0),
            ("trash", "移到回收站", Pick::Local(L::Trash), 1),
            ("clear", "取消", Pick::Cancel, 2),
        ];
        for (n, (id, text, action, style)) in actions.into_iter().enumerate() {
            let key = format!("recent-selection-{id}");
            let enabled = !busy || matches!(action, Pick::All | Pick::Cancel);
            let (state, hv) = hover(format!("rc-echo-hv-{key}"), mo, w, cx);
            let hv = if enabled { hv } else { 0. };
            let bg = match style {
                1 => mix(fg.opacity(0.12), danger, hv),
                2 => fg.opacity(0.14 * hv),
                _ => fg.opacity(0.12 + 0.12 * hv),
            };
            let tc = if style == 1 { mix(fg, hex(0xffffff), hv) } else { fg };
            let (el, _) = ctl(key.clone(), enabled, w, cx);
            let mut el = el
                .role(Role::Button)
                .aria_label(text)
                .h(px(36.))
                .px(px(14.))
                .rounded_full()
                .flex()
                .items_center()
                .bg(bg)
                .when(style == 2, |d| d.border_1().border_color(fg.opacity(0.45)))
                .focus_visible(move |s| s.border_2().border_color(fg))
                .child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).whitespace_nowrap().text_color(tc).child(text));
            if enabled {
                el = el.cursor_pointer().on_hover(track_hover(&state)).on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    s.selection_action(action, cx);
                }));
            } else {
                el = el.opacity(0.5);
            }
            bar = bar.child(rise(waudit(key, el), sb.out(0.08 + n as f32 * 0.025, 0.45), 8.));
        }
        posed(audit("recent-selection-toolbar", bar).opacity(bk), 0.97 + 0.03 * bk, 0., 12. * (1. - bk))
    }

    /// A pill in the page's accent for the failure and empty panels.
    #[allow(clippy::too_many_arguments)]
    fn recent_action(
        &mut self,
        id: &'static str,
        label: &'static str,
        fr: &Frame,
        mo: &Mo,
        act: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tn = fr.tn;
        let (state, hv) = hover(format!("rc-echo-hv-{id}"), mo, w, cx);
        let (el, _) = ctl(id, true, w, cx);
        let el = el
            .role(Role::Button)
            .aria_label(label)
            .cursor_pointer()
            .on_hover(track_hover(&state))
            .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| act(s, cx)))
            .h(px(44.))
            .px(px(24.))
            .rounded_full()
            .bg(mix(tn.wash, tn.accent, hv))
            .flex()
            .items_center()
            .gap(px(10.))
            .focus_visible(move |s| s.border_2().border_color(tn.accent))
            .child(hei(14., FontWeight::SEMIBOLD).line_height(px(20.)).text_color(mix(tn.accent, tn.on_accent, hv)).child(label))
            .child(posed(arrow(mix(tn.accent, tn.on_accent, hv), 1.5).w(px(14.)).h(px(9.)), 1., 3. * hv, 0.));
        waudit(id, posed(el, 1. + 0.03 * hv, 0., 0.)).into_any_element()
    }

    /// A still dial: the grooves of an empty week.
    fn quiet_dial(fr: &Frame, mo: &Mo, side: f32) -> AnyElement {
        let b = mo.beat(Some(mo.enter));
        let set = fr.tn.set();
        let colors = [set[0].0, set[1].0, set[2].0];
        let hair = fr.k.ink.opacity(if fr.k.dark { 0.16 } else { 0.12 });
        let ks: [f32; 4] = std::array::from_fn(|j| b.out(0.3 + j as f32 * 0.08, 1.1));
        let dk = back(b.lin(0.7, 0.6));
        canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                let o = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
                let r = side / 2.;
                let top = -PI / 2.;
                for (j, k) in ks.iter().enumerate() {
                    let rj = r * (0.94 - j as f32 * 0.17);
                    stroke_line(w, o, &arc_pts(r, r, rj, top, top + TAU * k), false, 1.2, hair);
                }
                dot(w, o, (r, r), r * 0.2 * ks[3], colors[0]);
                let a = top + TAU * 0.6;
                let rj = r * 0.94;
                dot(w, o, (r + rj * a.cos(), r + rj * a.sin()), 5. * dk, colors[1]);
                let a = top + TAU * 0.27;
                let rj = r * 0.6;
                dot(w, o, (r + rj * a.cos(), r + rj * a.sin()), 3.5 * dk, colors[2]);
            },
        )
        .w(px(side))
        .h(px(side))
        .flex_shrink_0()
        .into_any_element()
    }

    fn recent_failure(&mut self, fr: &Frame, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = fr.k;
        let b = mo.beat(Some(mo.enter));
        let message = self.error.clone();
        let retry = self.recent_action("recent-retry", "重试", fr, mo, |s, cx| s.reopen_recent(false, cx), w, cx);
        let panel = div()
            .w_full()
            .mt(px(twilight_ui::nova::space(22.)))
            .py(px(56.))
            .px(px(32.))
            .rounded(twilight_ui::nova::rad(RADIUS))
            .bg(k.field)
            .flex()
            .flex_col()
            .items_center()
            .child(Self::quiet_dial(fr, mo, 96.))
            .child(hei(20., FontWeight::BOLD).mt(px(22.)).text_color(k.ink).child("播放记录暂时无法读取"))
            .child(hei(14., FontWeight::MEDIUM).mt(px(6.)).max_w(px(560.)).text_color(k.mute).text_center().child(message))
            .child(div().mt(px(22.)).child(retry));
        rise(panel, b.out(0.45, 0.9), 16.)
    }

    fn recent_empty(&mut self, fr: &Frame, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = fr.k;
        let b = mo.beat(Some(mo.enter));
        let filtered = self.sections.recent.filter_count() > 0 || !self.sections.recent.text.is_empty();
        let (title, body) = if filtered {
            ("没有匹配的歌曲", "换个关键词或放宽筛选条件，再看看整段播放足迹。")
        } else {
            ("暂无播放记录", "播放歌曲后，记录会显示在这里。")
        };
        let button = filtered.then(|| {
            self.recent_action(
                "recent-echo-reset",
                "清除筛选",
                fr,
                mo,
                |s, cx| {
                    s.sections.recent = twilight_core::RecentViewOptions::history_defaults();
                    s.reopen_recent(false, cx);
                },
                w,
                cx,
            )
        });
        let panel = div()
            .w_full()
            .mt(px(twilight_ui::nova::space(22.)))
            .py(px(60.))
            .px(px(32.))
            .rounded(twilight_ui::nova::rad(RADIUS))
            .bg(k.field)
            .flex()
            .flex_col()
            .items_center()
            .child(Self::quiet_dial(fr, mo, 96.))
            .child(hei(20., FontWeight::BOLD).mt(px(22.)).text_color(k.ink).child(title))
            .child(hei(14., FontWeight::MEDIUM).mt(px(6.)).text_color(k.mute).text_center().child(body))
            .when_some(button, |d, b| d.child(div().mt(px(22.)).child(b)));
        rise(panel, b.out(0.45, 0.9), 16.)
    }

    // -----------------------------------------------------------------------------------------
    // Rows
    // -----------------------------------------------------------------------------------------

    /// The selection box, drawn over the row number while songs are selected.
    fn recent_check(&mut self, i: usize, checked: bool, fr: &Frame, mo: &Mo, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let k = fr.k;
        let tn = fr.tn;
        let id = format!("recent-check-{i}");
        let ck = glide(format!("rc-echo-tick-{i}"), if checked { 1. } else { 0. }, 0.24, mo, w, cx);
        let set = move |lib: &mut Library, cx: &mut Context<Library>| {
            if let Some(d) = &mut lib.detail {
                d.selection.click(i, true, false);
                cx.notify();
            }
        };
        let accent = tn.accent;
        let el = div()
            .id(SharedString::from(id.clone()))
            .role(Role::CheckBox)
            .aria_toggled(checked.into())
            .aria_label(if checked { "取消选中" } else { "选中歌曲" })
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .size(px(30.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .focus_visible(move |s| s.border_2().border_color(accent))
            .child(
                div()
                    .size(px(18.))
                    .rounded(twilight_ui::nova::rad(6.))
                    .border(px(1.5))
                    .border_color(mix(k.mute, accent, ck))
                    .bg(accent.opacity(ck))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(tick_mark(tn.on_accent, 12., ck, 1.8)),
            )
            .on_key_down(cx.listener(move |lib, e: &KeyDownEvent, w, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space" | " ") {
                    w.prevent_default();
                    cx.stop_propagation();
                    if e.keystroke.key != "enter" && !e.is_held {
                        set(lib, cx);
                    }
                }
            }))
            .on_click(cx.listener(move |lib, e: &ClickEvent, _, cx| {
                cx.stop_propagation();
                if !matches!(e, ClickEvent::Keyboard(_)) {
                    set(lib, cx);
                }
            }));
        audit(&id, el)
    }

    pub(in crate::provider_library) fn echo_recent_track(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(fr) = self.echo.frame.clone() else {
            return div().into_any_element();
        };
        let heart = self.row_heart(i, &fr.palette, cx);
        let mo = fr.mo(fr.enter);
        let dial = self.echo.dial.clone();
        let names = self.recent_source_opts();
        let Some(d) = &self.detail else {
            return div().into_any_element();
        };
        let last = i + 1 == d.total;
        let Some(track) = d.row(i).cloned() else {
            self.fetch(i, false, cx);
            let ghost = div().w_full().h(px(rrow() + 4.)).py(px(2.)).child(Self::ghost_row(&fr, &mo, i));
            if fr.on && mo.want.get() && w.is_window_active() {
                w.request_animation_frame();
            }
            return Self::echo_finish(&fr, ghost.into_any_element(), last);
        };
        let selecting = d.selection.len() > 0;
        let selected = d.selection.contains(i);
        let id = string(&track, "id");
        let title = string(&track, "title");
        let source = Some(string(&track, "source")).filter(|s| !s.is_empty()).unwrap_or_else(|| "local".to_owned());
        let current = self.current.as_ref().is_some_and(|(key, _)| key == &id);
        let cover_url = self.css_cover(&track, twilight_core::ArtworkSize::Row);
        let now = current_analytics_anchor_ms();
        let ms = played_ms(&track);
        let age = ms.and_then(|m| place(m, now)).map(|(a, _)| a);
        let when = ms.map(|m| when_words(m, now)).unwrap_or_default();
        let k = fr.k;
        let tn = fr.tn;
        let accent = tn.accent;
        let wash = fr.wash();
        let timed = !fr.cols.narrow;

        let (hv_state, hv) = hover(format!("rc-echo-hv-{i}-{id}"), &mo, w, cx);
        let linked = dial.hot.get() == Some(i);
        let lk = glide(format!("rc-echo-link-{i}-{id}"), if linked { 1. } else { 0. }, 0.25, &mo, w, cx);
        let sel = glide(format!("rc-echo-sel-{i}-{id}"), if selected { 1. } else { 0. }, 0.32, &mo, w, cx);
        let cur = glide(format!("rc-echo-cur-{i}-{id}"), if current { 1. } else { 0. }, 0.5, &mo, w, cx);
        let sk = glide(format!("rc-echo-check-{i}-{id}"), if selecting { 1. } else { 0. }, 0.3, &mo, w, cx);
        let lit = hv.max(lk);

        let focus = w.use_keyed_state(format!("recent-row-focus-{i}"), cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let ring = focus.is_focused(w) && w.last_input_was_keyboard();
        let key_focus = focus.clone();
        let follow = track_hover(&hv_state);
        let dial_row = dial.clone();
        let mut row = div()
            .id(("stream-row", i))
            .track_focus(&focus.clone().tab_stop(true))
            .tab_stop(true)
            .role(Role::Row)
            .aria_selected(selected)
            .aria_label(format!("{} · {}，按回车播放，空格选择", title, string(&track, "artist")))
            .relative()
            .w_full()
            .h(px(rrow()))
            .flex()
            .items_center()
            .rounded(twilight_ui::nova::rad(18.))
            .cursor_pointer()
            .on_hover(move |over, w, cx| {
                if *over {
                    dial_row.row.set(Some(i));
                } else if dial_row.row.get() == Some(i) {
                    dial_row.row.set(None);
                }
                follow(over, w, cx);
            })
            .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, cx| s.row_key(i, &key_focus, e, w, cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, e: &gpui::MouseDownEvent, w, cx| {
                    s.row_menu(i, e.position, w, cx);
                    cx.stop_propagation();
                }),
            )
            .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| s.row_click(i, e, cx)));

        // Fills: the pointer's wash, the dial's answer, the playing song and the selection.
        if lit > 0.001 {
            row = row.child(div().absolute().inset_0().rounded(twilight_ui::nova::rad(18.)).bg(k.ink.opacity((if k.dark { 0.06 } else { 0.045 }) * lit)));
        }
        if cur > 0.001 {
            row = row.child(div().absolute().inset_0().rounded(twilight_ui::nova::rad(18.)).bg(tn.wash.opacity(tn.wash.a * cur * 1.2)));
        }
        if sel > 0.001 {
            row = row
                .child(div().absolute().inset_0().rounded(twilight_ui::nova::rad(18.)).bg(accent.opacity(0.13 * sel)))
                .child(div().absolute().left_0().top(px(rrow() / 2. - 16. * sel)).w(px(3.)).h(px(32. * sel)).rounded_full().bg(accent));
        }

        // Number, or the selection box while selecting.
        let index_w = if fr.cols.narrow { 44. } else { 56. };
        let mut cell = div()
            .relative()
            .w(px(index_w))
            .h_full()
            .flex_shrink_0()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity((1. - sk).max(0.))
                    .child(figure(13., FontWeight::MEDIUM).text_color(mix(k.mute, accent, lk.max(cur))).child((i + 1).to_string())),
            );
        if sk > 0.001 {
            let check = self.recent_check(i, selected, &fr, &mo, w, cx);
            cell = cell.child(div().absolute().inset_0().flex().items_center().justify_center().child(posed(check.opacity(sk), 0.6 + 0.4 * sk, 0., 0.)));
        }
        row = row.child(audit(&format!("recent-index-{i}"), cell).h_full().flex_shrink_0());

        // Cover.
        let cover = match cover_url.as_deref().filter(|u| !u.trim().is_empty()) {
            Some(_) => CoverImg::new(cover_url.clone(), px(48.), px(12.)).cached_thumbnail().into_any_element(),
            None => {
                let set = tn.set();
                let pick = title.chars().map(|c| c as usize).sum::<usize>() % 3;
                div()
                    .size(px(48.))
                    .rounded(twilight_ui::nova::rad(12.))
                    .bg(set[pick].0)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(hei(18., FontWeight::BOLD).line_height(px(22.)).text_color(set[pick].1).child(initial(&title)))
                    .into_any_element()
            }
        };
        row = row.child(div().size(px(48.)).flex_shrink_0().child(posed(cover, 1. + 0.05 * hv, 0., 0.)));

        // Title, source and artists.
        let info = track.clone();
        let (title_el, _) = ctl(format!("stream-row-title-{i}"), true, w, cx);
        let title_el = typed(title_el, 14.5, if current { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
            .role(Role::Button)
            .min_w_0()
            .truncate()
            .text_color(mix(k.ink, accent, cur))
            .hover(move |s| s.text_color(accent))
            .focus_visible(move |s| s.bg(wash))
            .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                (s.signal)(Signal::TrackInfo(info.clone()));
            }))
            .child(title.clone());
        let title_el = audit(&format!("stream-row-title-{i}"), title_el).min_w_0().overflow_hidden();
        let artist_color = mix(k.mute, k.soft, hv);
        let mut credits = div().flex().items_center().min_w_0().overflow_hidden().text_color(artist_color);
        if source != "local" {
            let label = match source.as_str() {
                "network" => "网络".to_owned(),
                other => names.iter().find(|(id, _, _)| id == other).map(|(_, n, _)| n.clone()).unwrap_or_else(|| other.to_owned()),
            };
            credits = credits.child(
                div()
                    .flex_shrink_0()
                    .mr(px(8.))
                    .h(px(18.))
                    .px(px(7.))
                    .rounded_full()
                    .bg(accent.opacity(if k.dark { 0.2 } else { 0.12 }))
                    .flex()
                    .items_center()
                    .child(hei(10.5, FontWeight::SEMIBOLD).line_height(px(14.)).text_color(accent).max_w(px(88.)).truncate().child(label)),
            );
        }
        let artists = if source == "network" { vec![json!({"name": string(&track, "artist")})] } else { super::super::ncm_sections::track_artists(&track) };
        let mut any = false;
        for (n, artist) in artists.into_iter().enumerate() {
            let Some(name) = artist["name"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned) else {
                continue;
            };
            if any {
                credits = credits.child(hei(12.5, FontWeight::MEDIUM).flex_shrink_0().px(px(4.)).child("/"));
            }
            any = true;
            let link = if matches!(source.as_str(), "local" | "network") {
                Signal::HistoryArtist { key: artist["localArtistKey"].as_str().map(str::to_owned), name: name.clone() }
            } else {
                Signal::ProviderCredit { track: track.clone(), artist: Some(artist.clone()) }
            };
            let key = format!("stream-row-artist-{i}-{n}");
            let (el, _) = ctl(key.clone(), true, w, cx);
            credits = credits.child(
                audit(
                    &key,
                    typed(el, 12.5, FontWeight::MEDIUM)
                        .role(Role::Button)
                        .aria_label(name.clone())
                        .min_w_0()
                        .truncate()
                        .cursor_pointer()
                        .hover(move |s| s.text_color(accent))
                        .focus_visible(move |s| s.bg(wash))
                        .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            (s.signal)(link.clone());
                        }))
                        .child(name),
                )
                .min_w_0()
                .overflow_hidden(),
            );
        }
        if !any {
            credits = credits.child(typed(div(), 12.5, FontWeight::MEDIUM).min_w_0().truncate().child("未知艺人"));
        }
        let credits = audit(&format!("stream-row-artist-{i}"), credits).min_w_0().overflow_hidden();
        let words = div().flex().flex_col().justify_center().min_w_0().child(div().flex().min_w_0().child(title_el)).child(credits);
        row = row.child(div().flex_grow(1.).flex_basis(px(0.)).min_w_0().pl(px(14.)).pr(px(16.)).child(posed(words, 1., 3. * hv, 0.)));

        // Album.
        if fr.cols.album {
            let album = string(&track, "album");
            let cell = div().flex_grow(1.).flex_basis(px(0.)).min_w_0().pr(px(16.)).flex();
            let cell = if album.trim().is_empty() {
                cell.child(typed(div(), 13., FontWeight::MEDIUM).text_color(k.mute).child("—"))
            } else {
                let album_track = track.clone();
                let (el, _) = ctl(format!("stream-row-album-{i}"), true, w, cx);
                cell.child(
                    audit(
                        &format!("stream-row-album-{i}"),
                        typed(el, 13., FontWeight::MEDIUM)
                            .role(Role::Button)
                            .min_w_0()
                            .truncate()
                            .cursor_pointer()
                            .text_color(mix(k.soft, k.ink, hv))
                            .hover(move |s| s.text_color(accent))
                            .focus_visible(move |s| s.bg(wash))
                            .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                let source = Some(string(&album_track, "source")).filter(|s| !s.is_empty()).unwrap_or_else(|| "local".to_owned());
                                (s.signal)(if matches!(source.as_str(), "local" | "network") {
                                    Signal::HistoryAlbum { source, track_id: string(&album_track, "id") }
                                } else {
                                    Signal::ProviderCredit { track: album_track.clone(), artist: None }
                                });
                            }))
                            .child(album),
                    )
                    .min_w_0()
                    .overflow_hidden(),
                )
            };
            row = row.child(cell);
        }

        // When it was heard: a dot in the dial's colours, warm for today and fading with age.
        let age_k = age.filter(|a| (0..DAYS as i64).contains(a)).map(|a| a as f32 / (DAYS - 1) as f32);
        if timed {
            let dot_c = match age_k {
                Some(a) => mix(accent, k.mute, a * 0.85),
                None => k.hair,
            };
            row = row.child(
                div()
                    .w(px(WHEN_W))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .child(posed(div().size(px(6.)).rounded_full().bg(dot_c), 1. + 0.5 * lk, 0., 0.))
                    .child(
                        typed(div(), 12.5, FontWeight::MEDIUM)
                            .whitespace_nowrap()
                            .text_color(mix(k.mute, k.soft, lit))
                            .child(if when.is_empty() { "—".to_owned() } else { when.clone() }),
                    ),
            );
        }

        // Source heart.
        if fr.cols.hearts {
            row = row.child(div().w(px(44.)).flex_shrink_0().flex().justify_center().children(heart));
        }

        // Length, with the format underneath (or when it was heard, where that column is gone).
        let seconds = track["duration"].as_f64().unwrap_or(0.).max(0.);
        let format = track["format"].as_str().or(track["codec"].as_str()).unwrap_or_default().to_uppercase();
        let sub = if timed { format } else { when };
        row = row.child(
            div()
                .w(px(84.))
                .pr(px(22.))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .items_end()
                .gap(px(3.))
                .child(figure(13., FontWeight::MEDIUM).text_color(mix(k.soft, k.ink, hv.max(cur))).child(clock_text(seconds)))
                .when(!sub.is_empty(), |d| {
                    d.child(if timed {
                        mono(9.5).text_color(k.mute).child(sub).into_any_element()
                    } else {
                        hei(11., FontWeight::MEDIUM).line_height(px(14.)).whitespace_nowrap().text_color(k.mute).child(sub).into_any_element()
                    })
                }),
        );

        // The playing song's progress, a thread along the bottom of its row.
        if cur > 0.001 {
            row = row.child(
                div()
                    .absolute()
                    .left(px(18.))
                    .right(px(18.))
                    .bottom(px(1.))
                    .h(px(2.))
                    .rounded_full()
                    .bg(accent.opacity(0.16 * cur))
                    .child(div().h_full().w(relative(fr.progress)).rounded_full().bg(accent.opacity(cur))),
            );
        }
        if ring {
            row = row.child(div().absolute().inset_0().rounded(twilight_ui::nova::rad(18.)).border_2().border_color(accent.opacity(0.7)));
        }

        let wrapper = audit(&format!("stream-row-{i}"), row).w_full().h(px(rrow() + 4.)).py(px(2.));
        let mut el = wrapper.into_any_element();
        if fr.on && i < REVEAL_ROWS {
            let x = (fr.list_t - fr.list_delay - i as f32 * 0.028) / 0.7;
            if x < 1. {
                mo.want.set(true);
                el = rise(div().w_full().child(el), expo(x.max(0.)), 16.);
            }
        }
        if fr.on && ((current && fr.playing) || mo.want.get()) && w.is_window_active() {
            w.request_animation_frame();
        }
        Self::echo_finish(&fr, el, last)
    }
}
