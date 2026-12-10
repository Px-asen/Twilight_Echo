//! Painted feedback for the three opt-in playlist-name editors. Selection,
//! hit testing, scrolling and composition keep the ordinary native input line.
use gpui::{App, Font, Hsla, Pixels, Point, ShapedLine, TextAlign, TextRun, Window, point, px};
use std::time::Instant;
use unicode_segmentation::UnicodeSegmentation;

pub struct Policy(pub bool);
impl gpui::Global for Policy {}
#[derive(Clone, Copy)]
struct Pose {
    x: f32,
    y: f32,
    scale: f32,
    alpha: f32,
}
#[derive(Clone)]
struct Letter {
    text: String,
    line: ShapedLine,
    x: f32,
    enter: Option<Instant>,
    shift: Option<(Instant, f32)>,
}
#[derive(Clone)]
struct Ghost {
    letter: Letter,
    start: Instant,
    from: Pose,
}
#[derive(Default)]
pub(crate) struct Mirror {
    text: Option<String>,
    style: Option<(Font, Hsla, f32)>,
    letters: Vec<Letter>,
    ghosts: Vec<Ghost>,
    panel: f32,
    leave: f32,
}
fn duration(now: Instant, then: Instant) -> f32 {
    now.saturating_duration_since(then).as_secs_f32() * 1000.
}
fn easing(ms: f32, total: f32, points: [f64; 4]) -> f32 {
    if ms >= total || total <= 0. {
        return 1.;
    }
    if ms <= 0. {
        return 0.;
    }
    twilight_gpu_fx::lyric_fx::cubic_bezier(
        points[0],
        points[1],
        points[2],
        points[3],
        (ms / total) as f64,
    ) as f32
}
const OUT: [f64; 4] = [0.22, 1., 0.36, 1.];
const SPRING: [f64; 4] = [0.22, 1.14, 0.36, 1.];
fn edits<T: PartialEq>(a: &[T], b: &[T]) -> (usize, usize) {
    let head = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    (head, tail)
}
impl Letter {
    fn pose(&self, now: Instant, font: f32, panel: f32) -> Pose {
        let (y, scale, alpha) = self.enter.map_or((0., 1., 1.), |start| {
            let t = duration(now, start);
            let p = easing(t, panel, SPRING);
            (
                (1. - p) * font * 0.35,
                0.9 + 0.1 * p,
                easing(t, 180., [0., 0., 0.58, 1.]),
            )
        });
        let x = self.x
            + self.shift.map_or(0., |(start, dx)| {
                dx * (1. - easing(duration(now, start), panel, OUT))
            });
        Pose { x, y, scale, alpha }
    }
}
fn milliseconds(s: Option<&String>, fallback: f32) -> f32 {
    s.map(|v| v.trim())
        .and_then(|v| {
            v.strip_suffix("ms")
                .and_then(|v| v.parse::<f32>().ok())
                .or_else(|| v.strip_suffix('s')?.parse::<f32>().ok().map(|v| v * 1000.))
        })
        .filter(|v| v.is_finite() && *v >= 0.)
        .unwrap_or(fallback)
}
impl Mirror {
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
    pub(crate) fn update(
        &mut self,
        text: &str,
        whole: &ShapedLine,
        run: &TextRun,
        font: f32,
        w: &Window,
        cx: &App,
    ) {
        let now = Instant::now();
        let style_changed = self.style.as_ref().is_none_or(|(f, c, z)| {
            f != &run.font || (*c != run.color && self.text.as_deref() != Some("")) || *z != font
        });
        // Placeholder ink isn't an edit; retain outgoing final letters when the field empties.
        let style_changed = style_changed && (!text.is_empty() || self.style.is_none());
        self.ghosts.retain(|g| duration(now, g.start) < self.leave);
        for l in &mut self.letters {
            if l.enter
                .is_some_and(|t| duration(now, t) >= self.panel.max(180.))
            {
                l.enter = None
            }
            if l.shift.is_some_and(|(t, _)| duration(now, t) >= self.panel) {
                l.shift = None
            }
        }
        if self.text.as_deref() == Some(text) && !style_changed {
            return;
        }
        let next: Vec<_> = text.graphemes(true).take(61).collect();
        if next.len() > 60 {
            self.reset();
            return;
        }
        let had = self.text.is_some() && !style_changed;
        if !had {
            self.letters.clear();
            self.ghosts.clear();
        }
        let old: Vec<_> = self.letters.iter().map(|c| c.text.as_str()).collect();
        let (head, tail) = edits(&old, &next);
        let previous = std::mem::take(&mut self.letters);
        let vars = crate::ActiveThemeState::for_window(w, cx).map(|t| &t.runtime.css_variables);
        self.panel = milliseconds(vars.and_then(|v| v.get("--te-motion-panel")), 280.);
        self.leave = milliseconds(vars.and_then(|v| v.get("--te-motion-return")), 220.);
        for l in &previous[head..previous.len() - tail] {
            self.ghosts.push(Ghost {
                letter: l.clone(),
                start: now,
                from: l.pose(now, font, self.panel),
            });
        }
        let mut byte = 0;
        for (i, c) in next.iter().enumerate() {
            let x = whole.x_for_index(byte).as_f32();
            byte += c.len();
            let retained = if i < head {
                Some(i)
            } else if i >= next.len() - tail {
                Some(previous.len() - (next.len() - i))
            } else {
                None
            };
            let l = if let Some(k) = retained {
                let mut l = previous[k].clone();
                if (l.x - x).abs() > 0.01 {
                    let dx = l.pose(now, font, self.panel).x - x;
                    l.shift = Some((now, dx));
                    l.x = x;
                }
                l
            } else {
                let mut r = run.clone();
                r.len = c.len();
                let line = w
                    .text_system()
                    .shape_line((*c).to_owned().into(), px(font), &[r], None);
                Letter {
                    text: (*c).into(),
                    line,
                    x,
                    enter: had.then_some(now),
                    shift: None,
                }
            };
            self.letters.push(l);
        }
        if !text.is_empty() || self.style.is_none() {
            self.style = Some((run.font.clone(), run.color, font));
        }
        self.text = Some(text.into());
    }
    pub(crate) fn active(&self) -> bool {
        !self.ghosts.is_empty()
            || self
                .letters
                .iter()
                .any(|l| l.enter.is_some() || l.shift.is_some())
    }
    pub(crate) fn paint(&self, origin: Point<Pixels>, w: &mut Window, cx: &mut App) {
        let now = Instant::now();
        let font = self.style.as_ref().map_or(14., |s| s.2);
        if cx.try_global::<crate::audit::NativeUiAudit>().is_some() {
            let ink: Vec<_> = self
                .letters
                .iter()
                .map(|l| {
                    let p = l.pose(now, font, self.panel);
                    [p.x, p.y, p.alpha, p.scale]
                })
                .collect();
            cx.global_mut::<crate::audit::NativeUiAudit>().values.insert("playlist-name-motion".into(),serde_json::json!({"ink":ink,"leave":self.ghosts.len(),"moves":self.letters.iter().filter(|l|l.shift.is_some()).count()}).to_string());
        }
        let mut paint = |l: &Letter, p: Pose| {
            let left = origin + point(px(p.x), px(0.));
            let pivot = left + point(l.line.width * 0.5, px(22. * 0.8));
            w.paint_transformed_layer(pivot, p.scale, point(px(0.), px(p.y)), |w| {
                w.paint_retained_ink(p.alpha, |w| {
                    let _ = l.line.paint(left, px(22.), TextAlign::Left, None, w, cx);
                })
            })
        };
        for l in &self.letters {
            paint(l, l.pose(now, font, self.panel))
        }
        for g in &self.ghosts {
            let t = duration(now, g.start);
            let p = easing(t, self.leave, OUT);
            let v = Pose {
                x: g.from.x,
                y: g.from.y + (0.3 * font - g.from.y) * p,
                scale: g.from.scale + (0.9 - g.from.scale) * p,
                alpha: g.from.alpha * (1. - easing(t, self.leave, [0.25, 0.1, 0.25, 1.])),
            };
            paint(&g.letter, v);
        }
        w.request_animation_frame();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unchanged_graphemes_keep_both_ends() {
        let a = "A👩‍👩‍👦乙e\u{301}".graphemes(true).collect::<Vec<_>>();
        let b = "A九乙e\u{301}".graphemes(true).collect::<Vec<_>>();
        assert_eq!(edits(&a, &b), (1, 2));
        assert_eq!(edits(&a, &a), (4, 0));
    }
}
