//! Favorite feedback belongs to the mounted track button, not the stream of
//! playback snapshots. The image slot stays fixed; only the stock glyph pops.
use super::*;
use gpui::{AnyElement, BorrowAppContext as _};
use twilight_model::MotionPreference;

#[cfg(feature = "visual-tests")]
pub struct FavoriteCaptureClock(pub f64);
#[cfg(feature = "visual-tests")]
impl gpui::Global for FavoriteCaptureClock {}
fn clock(_cx: &gpui::App) -> f64 {
    #[cfg(feature = "visual-tests")]
    if let Some(c) = _cx.try_global::<FavoriteCaptureClock>() {
        return c.0;
    }
    static ORIGIN: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    ORIGIN.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.
}
const SPRING: [f32; 4] = [0.22, 1.14, 0.36, 1.0]; // base.css --te-ease-spring
const EASE: [f32; 4] = [0.25, 0.1, 0.25, 1.0];
fn sample(t: f32, c: [f32; 4]) -> f32 {
    twilight_gpu_fx::lyric_fx::cubic_bezier(
        c[0] as f64,
        c[1] as f64,
        c[2] as f64,
        c[3] as f64,
        t as f64,
    ) as f32
}
fn pop(elapsed: f32, c: [f32; 4]) -> f32 {
    if elapsed < 252. {
        0.6 + 0.58 * sample(elapsed / 252., c)
    } else {
        1.18 - 0.18 * sample((elapsed - 252.) / 168., c)
    }
}
#[derive(Clone, Copy)]
struct Tween {
    from: f32,
    to: f32,
    since: f64,
    duration: f32,
}
impl Tween {
    fn fixed(v: f32) -> Self {
        Self {
            from: v,
            to: v,
            since: 0.,
            duration: 0.,
        }
    }
    fn value(self, t: f64, c: [f32; 4]) -> f32 {
        if self.duration <= 0. {
            self.to
        } else {
            self.from + (self.to - self.from) * sample((t - self.since) as f32 / self.duration, c)
        }
    }
    fn advance(&mut self, to: f32, t: f64, duration: f32, range: f32, c: [f32; 4]) -> (f32, bool) {
        if duration == 0. {
            *self = Self::fixed(to);
        } else if self.to != to {
            let from = self.value(t, c);
            let reverse = t < self.since + self.duration as f64 && self.from == to;
            *self = Self {
                from,
                to,
                since: t,
                duration: if reverse {
                    duration * ((to - from).abs() / range).min(1.)
                } else {
                    duration
                },
            };
        }
        (self.value(t, c), t < self.since + self.duration as f64)
    }
}
pub(super) struct State {
    liked: bool,
    pop_start: Option<f64>,
    pressed: bool,
    hovered: bool,
    press: Tween,
    alpha: Tween,
    wash: Tween,
}
impl Default for State {
    fn default() -> Self {
        Self {
            liked: false,
            pop_start: None,
            pressed: false,
            hovered: false,
            press: Tween::fixed(1.),
            alpha: Tween::fixed(1.),
            wash: Tween::fixed(0.),
        }
    }
}
impl MiniPlayerWindow {
    pub(super) fn favorite_button(
        &mut self,
        wide: bool,
        pal: &ResolvedMiniPlayerPalette,
        radius: f32,
        (liked,busy): (bool,bool),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        
        let full = self.motion_mode == MotionPreference::Full;
        let t = clock(cx);
        let theme = twilight_ui::ActiveThemeState::for_window(window, cx);
        let spring = theme
            .and_then(|v| v.runtime.css_variables.get("--te-ease-spring"))
            .map(|s| twilight_ui::parse_css_easing(s))
            .map(|b| [b.x1, b.y1, b.x2, b.y2])
            .unwrap_or(SPRING);
        let f = &mut self.favorite_visual;
        let active = liked && full;
        if active != f.liked {
            f.liked = active;
            f.pop_start = active.then_some(t);
        }
        if busy {
            f.pressed = false;
        }
        let elapsed = f.pop_start.map(|s| (t - s) as f32).unwrap_or(420.);
        let pulse = if elapsed < 420. {
            pop(elapsed, spring)
        } else {
            1.
        };
        let (press, moving) = f.press.advance(
            if f.pressed { 0.9 } else { 1. },
            t,
            if full { 260. } else { 0. },
            0.1,
            spring,
        );
        let color_time = match self.motion_mode {
            MotionPreference::Off => 0.,
            MotionPreference::Reduced => 120.,
            _ => 160.,
        };
        let (alpha, fading) = f.alpha.advance(
            if busy {
                0.34
            } else if f.pressed {
                0.8
            } else {
                1.
            },
            t,
            color_time,
            0.66,
            EASE,
        );
        let (wash, tinting) = f.wash.advance(
            if busy {
                0.
            } else if f.pressed {
                0.18
            } else if f.hovered {
                0.11
            } else {
                0.
            },
            t,
            color_time,
            0.18,
            EASE,
        );
        if (elapsed < 420. || moving || fading || tinting) && window.is_visible() {
            window.request_animation_frame();
        }
        let size = if wide { 32. } else { 28. };
        let icon = if wide { 17. } else { 16. };
        let slot = if liked {
            ThemeIconSlot::PlaybackFavoriteActive
        } else {
            ThemeIconSlot::PlaybackFavorite
        };
        let color = if f.hovered && !busy {
            pal.text
        } else if liked {
            pal.accent
        } else {
            pal.muted
        };
        let locale = twilight_ui::ActiveLocaleState::current(cx);
        let label = if liked {
            twilight_ui::l(locale, "取消收藏", "Remove from favorites")
        } else {
            twilight_ui::l(locale, "收藏", "Add to favorites")
        };
        #[cfg(feature = "visual-tests")]
        if cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
        {
            cx.update_global::<twilight_ui::audit::NativeUiAudit,_>(|a,_|{a.values.insert("mini-favorite".into(),serde_json::json!({"liked":liked,"busy":busy,"press":press,"pulse":pulse,"alpha":alpha,"elapsed":elapsed,"pop":elapsed<420.}).to_string());});
        }
        let face = div()
            .flex()
            .items_center()
            .justify_center()
            .size(px(size * press))
            .rounded(px(radius))
            .bg(pal.text.opacity(wash))
            .opacity(alpha)
            .child(
                ThemeIcon::new(slot)
                    .size(px(icon * press))
                    .glyph_size(px(icon * press * pulse))
                    .color(color),
            );
        div()
            .flex_shrink_0()
            .mr(px(-6.))
            .on_children_prepainted(|b, _, cx| {
                twilight_ui::audit::record("mini-favorite-hit".into(), b, cx)
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .id("mp-fav")
                    .role(gpui::Role::Button)
                    .aria_label(label)
                    .aria_toggled(if liked {
                        gpui::Toggled::True
                    } else {
                        gpui::Toggled::False
                    })
                    .aria_disabled(busy)
                    .size(px(size))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(radius))
                    .on_hover(cx.listener(|s, over, _, cx| {
                        s.favorite_visual.hovered = *over;
                        cx.notify();
                    }))
                    .when(!busy, |d| {
                        d.focusable()
                            .tab_stop(true)
                            .cursor_pointer()
                            .focus_visible(|s| s.border_2().border_color(pal.accent))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|s, _, _, cx| {
                                    s.favorite_visual.pressed = true;
                                    cx.notify();
                                    cx.stop_propagation();
                                }),
                            )
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(|s, _, _, cx| {
                                    s.favorite_visual.pressed = false;
                                    cx.notify();
                                }),
                            )
                            .on_mouse_up_out(
                                MouseButton::Left,
                                cx.listener(|s, _, _, cx| {
                                    if s.favorite_visual.pressed {
                                        s.favorite_visual.pressed = false;
                                        cx.notify();
                                    }
                                }),
                            )
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.toggle_favorite();
                                cx.notify();
                            }))
                    })
                    .child(face),
            )
            .into_any_element()
    }
}
