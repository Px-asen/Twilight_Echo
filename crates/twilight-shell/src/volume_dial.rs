//! The speaker owns its popup, including when the player-bar editor moves it to another region.
use crate::drawers::{
    VOLUME_DRAWER_MARGIN_BOTTOM_PX, VOLUME_DRAWER_RADIUS_PX, VOLUME_SLIDER_BAR_THICKNESS_PX,
    VOLUME_SLIDER_TRACK_HEIGHT_PX, VOLUME_SLIDER_TRACK_WIDTH_PX, is_volume_unity,
    volume_from_vertical_pointer,
};
use crate::view_model::{ShellAction, ShellActions, ShellInteractionState, ShellViewModel};
use gpui::{prelude::*, *};
use std::time::{Duration, Instant};

#[derive(Debug, Default)]
pub(crate) struct WheelGesture {
    remainder: f32,
    last: Option<Instant>,
}
impl WheelGesture {
    fn steps(&mut self, x: f32, y: f32, lines: bool, now: Instant) -> i32 {
        let delta = if y.abs() >= x.abs() { y } else { x };
        if delta == 0. || !delta.is_finite() {
            return 0;
        }
        if self
            .last
            .is_none_or(|t| now.duration_since(t) > Duration::from_millis(180))
            || delta.signum() != self.remainder.signum()
        {
            self.remainder = 0.;
        }
        self.last = Some(now);
        if lines || delta.abs() >= 40. {
            self.remainder = 0.;
            return (delta.signum()
                * (delta.abs() / if lines { 3. } else { 100. })
                    .round()
                    .max(1.)) as i32;
        }
        self.remainder += delta;
        let steps = (self.remainder / 12.).trunc();
        self.remainder -= steps * 12.;
        steps as i32
    }
}
fn scroll(
    actions: &ShellActions,
    interaction: &ShellInteractionState,
) -> impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static {
    let wheel = interaction.volume_wheel.clone();
    let actions = actions.clone();
    move |e, _, cx| {
        if e.modifiers.control {
            return;
        }
        cx.stop_propagation();
        // GPUI reports displacement of the content: up has the opposite sign to DOM deltaY.
        let (x, y, lines) = match e.delta {
            ScrollDelta::Lines(p) => (p.x, p.y, true),
            ScrollDelta::Pixels(p) => (p.x.as_f32(), p.y.as_f32(), false),
        };
        let steps = wheel.lock().unwrap().steps(x, y, lines, Instant::now());
        if steps != 0 {
            actions.dispatch(&ShellAction::StepVolume(steps));
        }
    }
}

pub(crate) fn anchor(
    model: &ShellViewModel,
    actions: &ShellActions,
    interaction: &ShellInteractionState,
    size: f32,
    button: AnyElement,
) -> AnyElement {
    let mut anchor = div()
        .id("pb-volume-anchor")
        .relative()
        .size(px(size))
        .flex_shrink_0()
        .on_scroll(scroll(actions, interaction));
    let panel = model.volume_drawer_open.then(|| drawer(model, actions, interaction));
    anchor = anchor.child(
            div().absolute().top_0().left(px(size / 2.)).child(
                deferred(
                    anchored()
                        .anchor(Anchor::BottomCenter)
                        .offset(point(px(0.), px(-VOLUME_DRAWER_MARGIN_BOTTOM_PX)))
                        .snap_to_window()
                        .child(crate::drawer_motion::DrawerMotion::new(crate::drawer_motion::Drawer::Volume, panel, model.bar_motion_ms)),
                )
                .with_priority(2),
            ),
        );
    anchor.child(button).into_any_element()
}
pub(crate) fn drawer(
    model: &ShellViewModel,
    actions: &ShellActions,
    interaction: &ShellInteractionState,
) -> AnyElement {
    Dial {
        locale: model.locale,
        dark: model.theme_mode == twilight_theme::ThemeMode::Dark || model.window.immersive,
        glass: model.liquid_glass_chrome,
        volume: if model.playback.muted {
            0.
        } else {
            model.playback.volume.clamp(0., 1.)
        },
        accent: crate::player_bar::volume_accent(model),
        highlight: model.hifi.signal.reason_code == "volume_not_unity",
        actions: actions.clone(),
        interaction: interaction.clone(),
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct Dial {
    locale: twilight_core::AppLocale,
    dark: bool,
    glass: bool,
    volume: f32,
    highlight: bool,
    accent: Hsla,
    actions: ShellActions,
    interaction: ShellInteractionState,
}
fn audit(name: &'static str) -> impl IntoElement {
    canvas(
        move |b, _, cx| twilight_ui::audit::record(name.into(), vec![b], cx),
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}
impl RenderOnce for Dial {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            locale,
            dark,
            glass,
            volume,
            highlight,
            accent,
            actions,
            interaction,
        } = self;
        let theme = twilight_ui::ActiveThemeState::for_window(window, cx);
        let glass = theme.map_or(glass, twilight_ui::ActiveThemeState::floating_controls_glass);
        let palette = theme.map(|s| &s.palette);
        let primary: Hsla = rgb(0x6366f1).into();
        let bg = if glass {
            Hsla::transparent_black()
        } else if dark {
            rgba(0x101010f0).into()
        } else {
            palette.map_or_else(|| rgb(0xffffff).into(), |p| p.card_bg)
        };
        let border: Hsla = if glass {
            Hsla::transparent_black()
        } else if dark {
            rgba(0xffffff1a).into()
        } else {
            rgb(0xe2e8f0).into()
        };
        let value_ink: Hsla = if glass {
            if dark { Hsla::white() } else { rgb(0x171719).into() }
        } else if dark {
            rgba(0x94a3b8c2).into()
        } else {
            rgb(0x888888).into()
        };
        let soft = if glass {
            value_ink.opacity(0.24)
        } else if dark {
            rgba(0xffffff38).into()
        } else {
            accent.opacity(0.18)
        };
        let pct = (volume * 100.).round() as u32;
        let track_paint = interaction.volume_track_bounds.clone();
        let track_down = track_paint.clone();
        let dragging = interaction.volume_dragging.clone();
        let held = glass && *dragging.lock().unwrap();
        let keys = actions.clone();
        let down = actions.clone();
        let focus = window
            .use_keyed_state("volume-track-focus", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let pointer_focus = focus.clone();
        let track = div()
            .id("volume-track")
            .role(Role::Slider)
            .aria_label(match locale {
                twilight_core::AppLocale::EnUs => "Volume",
                twilight_core::AppLocale::ZhCn => "音量",
            })
            .aria_value(format!("{pct}%"))
            .aria_numeric_value(f64::from(pct))
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(100.)
            .aria_numeric_value_step(1.)
            .track_focus(&focus)
            .tab_stop(true)
            .focus_visible(move |s| s.border_1().border_color(primary))
            .relative()
            .w(px(VOLUME_SLIDER_TRACK_WIDTH_PX))
            .h(px(VOLUME_SLIDER_TRACK_HEIGHT_PX))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .child(
                canvas(
                    move |b, _, cx| {
                        *track_paint.lock().unwrap() = Some(b);
                        twilight_ui::audit::record("volume-track".into(), vec![b], cx);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .on_mouse_down(MouseButton::Left, move |e, window, cx| {
                pointer_focus.focus(window, cx);
                if let Some(b) = *track_down.lock().unwrap() {
                    *dragging.lock().unwrap() = true;
                    window.refresh();
                    down.dispatch(&ShellAction::SetVolume(volume_from_vertical_pointer(
                        (e.position.y - b.top()).as_f32(),
                    )));
                }
                cx.stop_propagation();
            })
            .on_key_down(move |e, _, cx| {
                let action = match e.keystroke.key.as_str() {
                    "up" | "right" => ShellAction::StepVolume(1),
                    "down" | "left" => ShellAction::StepVolume(-1),
                    "pageup" => ShellAction::StepVolume(10),
                    "pagedown" => ShellAction::StepVolume(-10),
                    "home" => ShellAction::SetVolume(0.),
                    "end" => ShellAction::SetVolumeUnity,
                    _ => return,
                };
                cx.stop_propagation();
                keys.dispatch(&action);
            })
            .child(
                div()
                    .overflow_hidden()
                    .w(px(VOLUME_SLIDER_BAR_THICKNESS_PX))
                    .h_full()
                    .rounded_full()
                    .bg(soft)
                    .flex()
                    .flex_col()
                    .justify_end()
                    .child(
                        div()
                            .w_full()
                            .h(px(VOLUME_SLIDER_TRACK_HEIGHT_PX * volume))
                            .rounded_b(px(VOLUME_SLIDER_BAR_THICKNESS_PX / 2.))
                            .bg(accent),
                    ),
            )
            .when(held, |d| d.child(super::player_bar::drag_lens(true, accent, soft)
                .left(px((VOLUME_SLIDER_TRACK_WIDTH_PX - 18.) / 2.))
                .top(px((1. - volume) * VOLUME_SLIDER_TRACK_HEIGHT_PX - 10.))));
        let offset = if glass {
            22.
        } else if dark {
            24.
        } else {
            18.
        };
        let shadow = BoxShadow {
            offset: point(px(0.), px(offset)),
            blur_radius: px(if glass {
                56.
            } else if dark {
                80.
            } else {
                55.
            }),
            spread_radius: px(0.),
            color: if dark || glass {
                rgba(0x00000059).into()
            } else {
                rgba(0x0f172a1f).into()
            },
            inset: false,
        };
        let outside = interaction.volume_dismiss.clone();
        let close = actions.clone();
        let mut card = div()
            .id("volume-drawer")
            .on_mouse_down_out(move |ev,_,_| {
                let (bar, blocked) = *outside.lock().unwrap();
                if !blocked && !bar.is_some_and(|r| r.contains_point(ev.position.x.as_f32(),ev.position.y.as_f32())) {
                    close.dispatch(&ShellAction::DismissPlaybackDrawers);
                }
            })
            .relative()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll(scroll(&actions, &interaction))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(5.))
            .pt(px(8.))
            .px(px(8.))
            .pb(px(7.))
            .rounded(px(VOLUME_DRAWER_RADIUS_PX))
            .bg(bg)
            .border_1()
            .border_color(border)
            .shadow(vec![shadow])
            .when(glass, |d| d.child(
                twilight_ui::LiquidGlassBox::floating("volume-lens", px(VOLUME_DRAWER_RADIUS_PX))
                    .box_shadows(Vec::new()).absolute().inset_0().size_full()
                    .child(div().absolute().inset_0().rounded(px(VOLUME_DRAWER_RADIUS_PX))
                        .bg(if dark { rgba(0x10111640) } else { rgba(0xffffff40) }))
            ))
            .child(audit("volume-drawer"))
            .child(track)
            .child(
                div()
                    .text_size(px(11.))
                    .line_height(px(18.15))
                    .text_color(value_ink)
                    .child(pct.to_string()),
            );
        let unity = is_volume_unity(volume);
        if !unity || highlight {
            let line = if highlight {
                rgb(0xf59e0b).into()
            } else {
                primary
            };
            let key = actions.clone();
            card = card.child(
                div()
                    .id("volume-unity-btn")
                    .role(Role::Button)
                    .aria_label(match locale {
                        twilight_core::AppLocale::EnUs => {
                            "Unity: Lock software volume to 100% (required for bit-perfect)"
                        }
                        twilight_core::AppLocale::ZhCn => {
                            "Unity：固定软件音量 100%（bit-perfect 需要）"
                        }
                    })
                    .relative()
                    .min_w(px(45.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(line.opacity(if highlight { 0.4 } else { 0.28 }))
                    .bg(line.opacity(if highlight { 0.14 } else { 0.10 }))
                    .px(px(8.))
                    .py(px(2.))
                    .text_color(if highlight {
                        rgb(0xd97706).into()
                    } else {
                        primary
                    })
                    .text_size(px(10.))
                    .line_height(px(14.))
                    .font_weight(FontWeight::BOLD)
                    .when(unity, |b| b.opacity(0.45))
                    .when(!unity, |b| {
                        b.cursor_pointer()
                            .focusable()
                            .tab_stop(true)
                            .focus_visible(move |s| s.border_color(primary))
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                cx.stop_propagation();
                                actions.dispatch(&ShellAction::SetVolumeUnity);
                            })
                            .on_key_down(move |e, _, cx| {
                                if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                                    cx.stop_propagation();
                                    key.dispatch(&ShellAction::SetVolumeUnity);
                                }
                            })
                    })
                    .child(audit("volume-unity-btn"))
                    .child("Unity"),
            );
        }
        card
    }
}

#[cfg(test)]
mod tests {
    use super::{WheelGesture, is_volume_unity, volume_from_vertical_pointer};
    use std::time::{Duration, Instant};
    #[test]
    fn wheel_detents_and_touchpad_remainders_match_the_reference() {
        let now = Instant::now();
        let mut g = WheelGesture::default();
        for (x, y, lines, want) in [
            (0., 100., false, 1),
            (0., -100., false, -1),
            (0., 300., false, 3),
            (0., 3., true, 1),
            (2., 0., false, 0),
            (2., 0., false, 0),
            (8., 0., false, 1),
            (-6., 0., false, 0),
            (6., 0., false, 0),
            (6., 0., false, 1),
            (0., 10., false, 0),
        ] {
            assert_eq!(g.steps(x, y, lines, now), want);
        }
        assert_eq!(g.steps(0., 2., false, now + Duration::from_millis(200)), 0);
        assert_eq!(
            g.steps(0., f32::NAN, false, now + Duration::from_millis(201)),
            0
        );
        assert_eq!(volume_from_vertical_pointer(32.), 0.67);
        assert!(!is_volume_unity(0.997));
        assert!(is_volume_unity(0.999));
    }
}
