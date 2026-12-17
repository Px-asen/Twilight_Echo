//! The two radios under the hero, drawn in dots. The private FM is two ribbons of sound
//! running through a dot field, carrying covers along the first one; the radar is a sweep
//! over rings of dots that lights covers as it finds them. Both stand still until the pointer
//! rests on them, run while hovered and run faster while the station is starting.

use super::echo::*;
use super::*;
use gpui::{Bounds, Pixels, Point, Role, canvas, fill, point, size};
use std::f32::consts::{PI, TAU};
use std::time::Instant;
use twilight_pages::local_pages::echo_kit::*;

/// A station's running phase.
struct Run {
    phase: f64,
    at: Instant,
}

#[derive(Clone, Copy)]
struct Tint {
    bg: Hsla,
    ink1: Hsla,
    ink2: Hsla,
    text: Hsla,
    soft: Hsla,
    faint: Hsla,
}

fn tint(h1: [f32; 3], h2: [f32; 3], dark: bool) -> Tint {
    // The look scales the tile's chroma as `tone` does; a grey fixed accent keeps it grey.
    let k = twilight_ui::nova::chroma();
    let grey = fixed_hues().is_some_and(|f| polar(f[0]).2 < 0.03);
    let at = |v: [f32; 3], l: f32, c: f32| at(v, l, if grey { 0. } else { c * k });
    let lift = if sunny(h1) { 0.1 } else { 0. };
    let (bg, ink1, ink2, text) = if dark {
        (at(h1, 0.27, 0.045), at(h1, 0.74 + lift * 0.5, 0.13), at(h2, 0.58 + if sunny(h2) { 0.08 } else { 0. }, 0.11), at(h1, 0.96, 0.012))
    } else {
        (at(h1, 0.945, 0.032), at(h1, 0.6 + lift, 0.14), at(h2, 0.72 + if sunny(h2) { 0.06 } else { 0. }, 0.11), at(h1, 0.25, 0.04))
    };
    Tint { bg, ink1, ink2, text, soft: text.opacity(0.62), faint: text.opacity(if dark { 0.14 } else { 0.1 }) }
}

fn disc(w: &mut Window, o: Point<Pixels>, x: f32, y: f32, r: f32, color: Hsla) {
    if r < 0.3 || color.a <= 0.002 {
        return;
    }
    let d = px(r * 2.);
    w.paint_quad(fill(Bounds::new(point(o.x + px(x - r), o.y + px(y - r)), size(d, d)), color).corner_radii(px(r)));
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// The FM's art: where its ribbons run and where the covers ride.
#[derive(Clone, Copy)]
struct Waves {
    w: f32,
    h: f32,
    from: f32,
    phase: f32,
}

impl Waves {
    fn y1(&self, x: f32) -> f32 {
        self.h * 0.5 + self.h * 0.2 * (x * 0.018 + self.phase * 1.6).sin()
    }
    fn y2(&self, x: f32) -> f32 {
        self.h * 0.54 + self.h * 0.15 * (x * 0.027 - self.phase * 1.1 + 1.8).sin()
    }
    /// The covers' centres and how far in they have faded.
    fn riders(&self) -> [(f32, f32, f32); 3] {
        let (x0, x1) = (self.from + 36., self.w - 30.);
        std::array::from_fn(|i| {
            let u = (i as f32 / 3. + 0.18 - self.phase * 0.05).rem_euclid(1.);
            let x = x0 + u * (x1 - x0);
            (x, self.y1(x), smooth(u.min(1. - u) / 0.12))
        })
    }
    fn paint(&self, w: &mut Window, o: Point<Pixels>, t: Tint, pitch: f32) {
        // The dot field is ornament; the covers riding it stay.
        let pitch = twilight_ui::nova::pitch(pitch);
        let (cols, rows) = if twilight_ui::nova::halftone() {
            (((self.w - self.from) / pitch).ceil() as usize, (self.h / pitch).ceil() as usize)
        } else {
            (0, 0)
        };
        for c in 0..cols {
            let x = self.from + (c as f32 + 0.5) * pitch;
            let edge = smooth((x - self.from) / (self.w * 0.16));
            let (y1, y2) = (self.y1(x), self.y2(x));
            for r in 0..rows {
                let y = (r as f32 + 0.5) * pitch;
                let f1 = (-((y - y1) / 15.).powi(2)).exp();
                let f2 = (-((y - y2) / 11.).powi(2)).exp() * 0.86;
                let f = f1.max(f2);
                if f < 0.1 {
                    disc(w, o, x, y, twilight_ui::nova::dot(0.5 * pitch * 0.15 * edge), t.faint);
                } else {
                    let ink = if f1 >= f2 { t.ink1 } else { t.ink2 };
                    disc(w, o, x, y, twilight_ui::nova::dot(0.5 * pitch * (0.15 + 0.8 * f) * edge), ink);
                }
            }
        }
        for (x, y, k) in self.riders() {
            disc(w, o, x, y, 23. * k, t.bg);
        }
    }
}

/// The radar's art: rings of dots, a sweep and the covers it has found.
#[derive(Clone, Copy)]
struct Sweep {
    cx: f32,
    cy: f32,
    big: f32,
    phase: f32,
}

const RINGS: [f32; 4] = [0.26, 0.5, 0.74, 0.98];
const BLIPS: [(usize, f32); 3] = [(1, 0.7), (2, 2.8), (3, 4.5)];

impl Sweep {
    fn angle(&self) -> f32 {
        self.phase * 1.3 - PI / 2.
    }
    /// How recently the sweep passed `a`: 1 right behind it, fading around the circle.
    fn trail(&self, a: f32, falloff: f32) -> f32 {
        (-(self.angle() - a).rem_euclid(TAU) / falloff).exp()
    }
    fn blips(&self) -> [(f32, f32, f32); 3] {
        BLIPS.map(|(ring, a)| {
            let r = RINGS[ring] * self.big;
            (self.cx + r * a.cos(), self.cy + r * a.sin(), self.trail(a, 0.9))
        })
    }
    fn paint(&self, w: &mut Window, o: Point<Pixels>, t: Tint) {
        for (k, f) in RINGS.iter().enumerate() {
            let r = f * self.big;
            let n = ((TAU * r / 11.).round() as usize).max(8);
            for i in 0..n {
                let a = i as f32 / n as f32 * TAU + k as f32 * 0.21;
                let tr = self.trail(a, 0.75);
                let color = mix(t.faint, mix(t.ink2, t.ink1, tr), (tr * 1.6).min(1.));
                disc(w, o, self.cx + r * a.cos(), self.cy + r * a.sin(), 1.3 + 2.5 * tr, color);
            }
        }
        // The sweep itself: a line of dots from the centre out.
        let a = self.angle();
        let steps = (self.big / 9.) as usize;
        for i in 1..=steps {
            let r = i as f32 / steps as f32 * self.big;
            disc(w, o, self.cx + r * a.cos(), self.cy + r * a.sin(), 1.6 + 0.8 * (1. - i as f32 / steps as f32), t.ink1);
        }
        disc(w, o, self.cx, self.cy, 4., t.ink1);
        for (x, y, pulse) in self.blips() {
            disc(w, o, x, y, 19. + 9. * pulse, t.ink1.opacity(0.32 * pulse));
            disc(w, o, x, y, 19., t.bg);
        }
    }
}

impl Pages {
    pub(super) fn echo_stations(&self, e: &Echo, cw: f32, w: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let list = self.legacy_station_indices(e.main);
        if list.is_empty() {
            return None;
        }
        let single = cw < 700. || list.len() == 1;
        let compact = cw < 520.;
        let h = if compact { 150. } else { 168. };
        let gap = 20.;
        let tw = if single { cw } else { ((cw - gap) / 2.).floor() };
        let provider = self.echo_provider();
        let disabled = self.station_pending.is_some();

        // Each tile's hover and speed first, so the section knows whether anything runs.
        let mut tiles = Vec::new();
        for (ix, radar) in list {
            let sec = &self.home.sections[ix];
            let (state, hv) = hover(format!("se-hv-station-{ix}"), &e.mo, w, cx);
            let over = state.read(cx).over && !w.last_input_was_touch();
            let starting = self.station_pending.as_deref() == Some(sec.definition.id.as_str());
            let target = if !e.mo.on {
                0.
            } else if starting {
                1.8
            } else if over {
                1.
            } else {
                0.
            };
            let speed = glide(format!("se-st-speed-{ix}"), target, 0.6, &e.mo, w, cx);
            tiles.push((ix, radar, state, hv, speed, starting));
        }
        let running = tiles.iter().any(|t| t.4 > 0.001);
        let (b, probe, _) = seen("se-seen-stations", &e.mo, running, w, cx);

        let mut pair = if single { col().w_full().gap(px(16.)) } else { div().w_full().flex().gap(px(gap)) };
        for (order, (ix, radar, state, hv, speed, starting)) in tiles.into_iter().enumerate() {
            let sec = &self.home.sections[ix];
            let mut seen_urls = std::collections::HashSet::new();
            let urls: Vec<String> = sec
                .tracks
                .iter()
                .filter(|r| r["cover"].as_str().is_some_and(|s| !s.is_empty() && seen_urls.insert(s.to_owned())))
                .filter_map(|t| display_cover(self, t))
                .take(3)
                .collect();
            let hues = urls.first().and_then(|u| cover_info(u, w, cx).ok()).map(|i| hue_set(&i.hues, e.hues[0])).unwrap_or(e.hues);
            let t = tint(hues[0], hues[1], e.k.dark);
            let k_in = b.out(0.08 + order as f32 * 0.1, 0.95);

            // Advance the phase by however long it has been since the last frame.
            let run = w.use_keyed_state(SharedString::from(format!("se-st-run-{ix}")), cx, |_, _| Run { phase: 0., at: Instant::now() });
            let phase = run.update(cx, |s, _| {
                let dt = s.at.elapsed().as_secs_f64().min(0.1);
                s.at = Instant::now();
                s.phase += dt * speed as f64;
                s.phase as f32
            });
            let phase = phase + (1. - k_in) * 2.6 + order as f32 * 1.7;

            let title = sec.definition.title.clone();
            let sub = if starting {
                "正在准备播放…".to_string()
            } else {
                let what = if radar { "发现更多好音乐" } else { "为你持续推荐" };
                if provider.is_empty() { what.to_string() } else { format!("{provider} · {what}") }
            };
            let station = matches!(sec.definition.id.as_str(), "fm" | "radar");
            let can_play = !sec.tracks.is_empty();

            let mut tile = div()
                .id(SharedString::from(format!("disc-station-{ix}")))
                .role(Role::Button)
                .aria_label(title.clone())
                .aria_disabled(disabled)
                .relative()
                .w(px(tw))
                .h(px(h))
                .flex_shrink_0()
                .rounded(twilight_ui::nova::rad(24.))
                .overflow_hidden()
                .bg(mix(t.bg, t.ink1, 0.05 * hv))
                .on_hover(track_hover(&state))
                .when(!disabled, |d| {
                    d.focusable()
                        .tab_index(0)
                        .focus_visible(|d| d.border_2().border_color(t.ink1))
                        .cursor_pointer()
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if station || can_play {
                                s.play(ix, 0, station, cx)
                            }
                        }))
                });
            let art_from = if single { (tw * 0.42).max(170.) } else { (tw * 0.38).max(170.) };
            if radar {
                let big = (h * 0.44).min((tw - art_from) * 0.42);
                let sweep = Sweep { cx: tw - big - 26., cy: h / 2., big, phase };
                tile = tile.child(canvas(|_, _, _| (), move |b, _, w, _| sweep.paint(w, b.origin, t)).absolute().inset_0());
                for (j, (x, y, pulse)) in sweep.blips().into_iter().enumerate() {
                    if let Some(url) = urls.get(j) {
                        tile = tile.child(rider(url, x, y, 32., 1. + 0.12 * pulse, 1.));
                    }
                }
            } else {
                let waves = Waves { w: tw, h, from: art_from, phase };
                let pitch = if compact { 9. } else { 10. };
                tile = tile.child(canvas(|_, _, _| (), move |b, _, w, _| waves.paint(w, b.origin, t, pitch)).absolute().inset_0());
                for (j, (x, y, k)) in waves.riders().into_iter().enumerate() {
                    if let Some(url) = urls.get(j) {
                        tile = tile.child(rider(url, x, y, 40., 0.6 + 0.4 * k, k));
                    }
                }
            }
            let play = div()
                .size(px(44.))
                .rounded_full()
                .bg(t.text)
                .flex()
                .items_center()
                .justify_center()
                .child(div().pl(px(3.)).child(play_mark(t.bg, 15.)));
            tile = tile
                .child(
                    col()
                        .absolute()
                        .left(px(28.))
                        .top(px(24.))
                        .max_w(px(art_from - 36.))
                        .child(hei(22., FontWeight::BOLD).line_height(px(30.)).text_color(t.text).truncate().child(title))
                        .child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).mt(px(4.)).text_color(t.soft).truncate().child(sub)),
                )
                .child(div().absolute().left(px(28.)).bottom(px(22.)).child(posed(play, 1. + 0.08 * hv, 0., 0.)));
            pair = pair.child(rise(audit(&format!("disc-station-{ix}"), tile), k_in, 18.));
        }
        Some(div().relative().w_full().child(probe).child(pair).into_any_element())
    }
}

/// A round cover riding a station's art, centred at `x`, `y`.
fn rider(url: &str, x: f32, y: f32, side: f32, scale: f32, alpha: f32) -> AnyElement {
    let el = div()
        .absolute()
        .left(px(x - side / 2.))
        .top(px(y - side / 2.))
        .size(px(side))
        .rounded_full()
        .overflow_hidden()
        .opacity(alpha)
        .child(img(twilight_ui::resolve_image_source(url)).size_full().rounded_full().object_fit(ObjectFit::Cover));
    posed(el, scale.max(0.01), 0., 0.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fm_riders_stay_on_the_ribbon_and_inside_the_art() {
        for phase in [0., 0.7, 3.3, 11.9] {
            let waves = Waves { w: 600., h: 168., from: 230., phase };
            for (x, y, k) in waves.riders() {
                assert!((230. ..=600.).contains(&x));
                assert!((y - waves.y1(x)).abs() < 1e-3);
                assert!((0. ..=1.).contains(&k));
                assert!(y - 20. >= 0. && y + 20. <= 168., "rider clipped at {y}");
            }
        }
    }

    #[test]
    fn radar_blips_light_when_the_sweep_passes() {
        let mut sweep = Sweep { cx: 500., cy: 84., big: 72., phase: 0. };
        // Put the sweep right on the first blip, then a little past it.
        sweep.phase = (BLIPS[0].1 + PI / 2.) / 1.3 + 1e-4;
        assert!(sweep.blips()[0].2 > 0.99);
        sweep.phase += 1.5;
        assert!(sweep.blips()[0].2 < 0.3);
    }

    #[test]
    fn station_tints_keep_titles_readable() {
        for deg in (0..360).step_by(20) {
            let h = rotate([0.6, 0.13, 0.], deg as f32);
            for dark in [false, true] {
                let t = tint(h, rotate(h, 40.), dark);
                assert!((to_lab(t.text)[0] - to_lab(t.bg)[0]).abs() > 0.55, "hue {deg} dark {dark}");
            }
        }
    }
}
