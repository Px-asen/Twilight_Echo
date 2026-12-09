//! LocalDashboard's compact transport: the active hero takes over only when the bar yields.
use super::*;
use gpui::{App, Bounds, Hsla, Pixels, RenderOnce};
use std::{cell::Cell, rc::Rc};
use twilight_theme::native_style::{Element as CssElement, Length, StylePatch};
use twilight_ui::native_style_scope::{NativeStyleScope, scope};

const COMPONENT: &str = "data-v-te-dashboard-playback-progress";
fn semantic(tag: &str, classes: &[&str]) -> CssElement {
    CssElement::new(tag, classes).attribute(COMPONENT, "")
}
fn surface<E: gpui::Element + gpui::Styled>(
    element: E,
    tag: &str,
    classes: &[&str],
) -> NativeStyleScope<E> {
    scope(element, semantic(tag, classes))
}

#[derive(IntoElement)]
struct ProgressPaint {
    ratio: f32,
    hovered: bool,
    ink: Hsla,
    accent: Hsla,
    cyan: Hsla,
}
impl RenderOnce for ProgressPaint {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let context = twilight_ui::native_style_scope::current(w, cx);
        let style = context.as_ref().map(|c| c.current_style());
        let variable = |name: &str| style.as_ref().and_then(|s| s.variables.get(name));
        let metrics = twilight_ui::native_style_paint::StyleMetrics {
            viewport: [
                w.viewport_size().width.as_f32(),
                w.viewport_size().height.as_f32(),
            ],
            font_px: style.as_ref().map_or(14., |s| s.font_px),
            root_font_px: w.rem_size().as_f32(),
            current_color: w.text_style().color,
        };
        let apply = |d: gpui::Div, name: &str| match variable(name)
            .and_then(|v| StylePatch::background(v))
        {
            Some(p) => twilight_ui::native_style_paint::apply(d, &p, metrics),
            None => d,
        };
        div()
            .absolute()
            .inset_0()
            .size_full()
            .child(apply(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(if self.hovered { 4. } else { 5. }))
                    .h(px(if self.hovered { 6. } else { 4. }))
                    .rounded_full()
                    .bg(self.ink.opacity(0.12)),
                "--te-player-bar-progress-track",
            ))
            .child(surface(
                apply(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(5.))
                        .h(px(4.))
                        .w(gpui::relative(self.ratio))
                        .bg(linear_gradient(
                            90.,
                            linear_color_stop(self.accent, 0.),
                            linear_color_stop(self.cyan, 1.),
                        )),
                    "--te-player-bar-progress-fill",
                ),
                "span",
                &[],
            ))
    }
}

pub(super) fn controls(
    home: &HomeRenderCtx<'_>,
    id: &str,
    primary: (Hsla, Hsla),
    motion: bool,
    window: &mut Window,
    cx: &mut Context<LocalPagesView>,
) -> Vec<AnyElement> {
    let actions = &home.act_play;
    let playback = &home.m.playback;
    let (play_surface, on_surface) = primary;
    let (ink, muted, accent, cyan) = (
        home.home_ink,
        home.home_muted,
        home.home_accent,
        home.home_cyan,
    );
    let duration = playback.duration_sec;
    let ratio = if duration > 0. {
        (playback.position_sec / duration).clamp(0., 1.) as f32
    } else {
        0.
    };
    let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let measure = bounds.clone();
    let bus = actions.clone();
    let seek_focus = window
        .use_keyed_state("home-hero-seek-focus", cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone();
    let hover = window.use_keyed_state("home-hero-seek-hover", cx, |_, _| false);
    let hovered = *hover.read(cx);
    let rail = div()
        .id("home-hero-seek")
        .track_focus(&seek_focus)
        .tab_stop(true)
        .focus_visible(|e| e.border_1().border_color(accent))
        .relative()
        .w_full()
        .h(px(14.))
        .cursor_pointer()
        .rounded_full()
        .overflow_hidden()
        .role(gpui::Role::Button)
        .aria_label("播放进度")
        .on_hover(move |v, w, cx| {
            hover.update(cx, |value, _| *value = *v);
            w.refresh();
        })
        .child(ProgressPaint {
            ratio,
            hovered,
            ink,
            accent,
            cyan,
        })
        .child(
            gpui::canvas(
                move |rect, _, cx| {
                    twilight_ui::audit::record("home-hero-seek".into(), vec![rect], cx);
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
        .on_click(move |e, _, _| {
            if let Some(b) = bounds
                .get()
                .filter(|b| duration > 0. && b.size.width > px(0.))
            {
                let f = (e.position().x - b.origin.x).as_f32() / b.size.width.as_f32();
                bus.dispatch(&LocalPagesAction::SeekPlaybackRatio(f64::from(
                    f.clamp(0., 1.),
                )));
            }
        });
    let button = |name: &'static str,
                  icon,
                  primary,
                  action: LocalPagesAction,
                  window: &mut Window,
                  cx: &mut Context<LocalPagesView>| {
        let bus = actions.clone();
        let focus = window
            .use_keyed_state(name, cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        home_css::control_defaults(
            div()
                .id(name)
                .relative()
                .track_focus(&focus)
                .tab_stop(true)
                .role(gpui::Role::Button)
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .flex_none()
                .size(px(if primary { 50. } else { 44. }))
                .rounded(px(if primary { 25. } else { 14. }))
                .when(primary, |b| b.bg(play_surface))
                .text_color(if primary {
                    on_surface
                } else {
                    ink.opacity(0.76)
                })
                .on_click(move |_, _, _| bus.dispatch(&action))
                .child(home_css::InheritedIcon {
                    slot: icon,
                    side: 22.,
                })
                .child(audit_home_panel(name)),
            if primary {
                &["transport-button", "transport-play"]
            } else {
                &["transport-button"]
            },
            focus,
            Some(if primary {
                play_surface.blend(on_surface.opacity(0.14))
            } else {
                ink.opacity(0.06)
            }),
            0.,
            motion,
        )
    };
    let progress = surface(
        div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(460.))
            .mt(px(22.))
            .relative()
            .child(audit_home_panel("home-hero-progress"))
            .child(
                scope(
                    rail,
                    semantic("button", &["hero-progress-track"]).baseline("padding", "0px"),
                )
                .prepare(move |d, node, _, _| {
                    node.state.hover = hovered;
                    d
                }).observe_bounds(move |rect, _, cx| {
                    measure.set(Some(rect));
                    twilight_ui::audit::record("home-hero-seek-logical".into(), vec![rect], cx);
                }),
            )
            .child(surface(
                div()
                    .flex()
                    .justify_between()
                    .mt(px(6.))
                    .text_size(px(11.5))
                    .line_height(gpui::relative(1.65))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(muted)
                    .relative()
                    .child(audit_home_panel("home-hero-time"))
                    .child(
                        crate::home_text::TrackedText::new(
                            "home-hero-elapsed",
                            format_mm_ss(playback.position_sec),
                        )
                        .css_tracking()
                        .fractional_line_height(),
                    )
                    .child(
                        crate::home_text::TrackedText::new(
                            "home-hero-duration",
                            format_mm_ss(duration),
                        )
                        .css_tracking()
                        .fractional_line_height(),
                    ),
                "div",
                &["hero-time"],
            )),
        "div",
        &["hero-progress"],
    )
    .css_attribute(home_css::COMPONENT, "")
    .prepare(|mut d, node, w, cx| {
        if let Some(context) = twilight_ui::native_style_scope::current(w, cx) {
            let style = context.compute(node.clone());
            if let Some(width) = style
                .properties
                .get("max-width")
                .and_then(|v| Length::parse(v))
            {
                d = match width {
                    Length::Px(v) => d.max_w(px(v)),
                    Length::Percent(v) => d.max_w(gpui::relative(v / 100.)),
                    Length::Em(v) => d.max_w(px(v * style.font_px)),
                    Length::Rem(v) => d.max_w(px(v * style.root_font_px)),
                    Length::Vw(v) => d.max_w(w.viewport_size().width * v / 100.),
                    Length::Vh(v) => d.max_w(w.viewport_size().height * v / 100.),
                    Length::Auto => d,
                };
            }
        }
        d
    })
    .into_any_element();
    let transport = div()
        .flex()
        .items_center()
        .mt(px(20.))
        .gap(px(20.))
        .w_full()
        .max_w(px(460.))
        .child(button(
            "home-hero-prev",
            ThemeIconSlot::PlaybackPrevious,
            false,
            LocalPagesAction::StepPlayback(-1),
            window,
            cx,
        ))
        .child(button(
            "home-hero-play",
            if playback.is_playing {
                ThemeIconSlot::PlaybackPause
            } else {
                ThemeIconSlot::PlaybackPlay
            },
            true,
            LocalPagesAction::TogglePlayPauseHero(id.to_owned()),
            window,
            cx,
        ))
        .child(button(
            "home-hero-next",
            ThemeIconSlot::PlaybackNext,
            false,
            LocalPagesAction::StepPlayback(1),
            window,
            cx,
        ))
        .css_scope("div", &["hero-actions", "is-current"])
        .css_attribute(home_css::COMPONENT, "");
    vec![progress, transport.into_any_element()]
}
