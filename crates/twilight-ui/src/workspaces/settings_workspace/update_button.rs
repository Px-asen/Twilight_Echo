use super::*;
use crate::control_clock::{Timing, Tween};
use gpui::{prelude::*, *};

#[derive(Clone, Copy)]
pub(super) enum AboutButtonStyle {
    Sponsor,
    Sponsors,
    Link(u8),
}

#[derive(IntoElement)]
pub(super) struct UpdateButton {
    id: String,
    label: SharedString,
    accented: bool,
    external: bool,
    disabled: bool,
    about: Option<(AboutButtonStyle, &'static str)>,
    narrow_full: bool,
    action: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
}
impl UpdateButton {
    pub fn new(id: String, label: impl Into<SharedString>) -> Self {
        Self {
            id,
            label: label.into(),
            accented: false,
            external: false,
            disabled: false,
            about: None,
            narrow_full: false,
            action: None,
        }
    }
    pub fn accented(mut self, value: bool) -> Self {
        self.accented = value;
        self
    }
    pub fn external(mut self, value: bool) -> Self {
        self.external = value;
        self
    }
    pub fn disabled(mut self, value: bool) -> Self {
        self.disabled = value;
        self
    }
    pub fn about(mut self, style: AboutButtonStyle, icon: &'static str) -> Self {
        self.about = Some((style, icon));
        self
    }
    pub fn narrow_full_width(mut self) -> Self {
        self.narrow_full = true;
        self
    }
    pub fn on_click(mut self, action: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.action = Some(Rc::new(action));
        self
    }
}
impl RenderOnce for UpdateButton {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = w.use_keyed_state(format!("{}-feedback", self.id), cx, |_, cx| {
            (
                false,
                Tween::new(0f32, Instant::now()),
                cx.focus_handle().tab_stop(true),
                false,
                false,
                Tween::new(if self.disabled { 0.5f32 } else { 1. }, Instant::now()),
                Tween::new(0f32, Instant::now()),
            )
        });
        let tier = crate::control_clock::policy(w, cx);
        let theme = crate::ActiveThemeState::for_window(w, cx);
        let dark = theme.is_some_and(|t| t.palette.is_dark);
        let color = |key: &str, fallback: Hsla| {
            theme
                .and_then(|t| t.runtime.css_variables.get(key))
                .and_then(|s| crate::parse_css_color(s))
                .unwrap_or(fallback)
        };
        let text_ink = color(
            "--te-settings-text",
            if dark {
                rgb(0xf7f7f2).into()
            } else {
                rgb(0x1a1a1a).into()
            },
        );
        let primary = theme
            .map(|t| t.palette.primary)
            .unwrap_or(rgb(0x2563eb).into());
        let mut ink = if dark && self.accented {
            color("--te-primary-300", primary)
        } else {
            text_ink
        };
        let card = color("--te-card-bg", rgb(0x181818).into());
        let mut base = if dark {
            if self.accented {
                color("--te-settings-control-bg", card)
            } else {
                card.blend(text_ink.opacity(0.07))
            }
        } else if self.accented {
            primary.opacity(0.18)
        } else {
            color("--te-settings-search-bg", rgb(0xeef0f3).into())
        }
        .to_rgb();
        let mut over = if dark {
            if self.accented {
                primary.opacity(0.14)
            } else {
                card.blend(text_ink.opacity(0.13))
            }
        } else if self.accented {
            primary.opacity(0.26)
        } else {
            color("--te-hover-bg", rgb(0xf3f4f6).into())
        }
        .to_rgb();
        let border = color("--te-card-border", white().opacity(0.1));
        let mut borders = (border, border);
        let mut over_ink = ink;
        if let Some((style, _)) = self.about {
            match style {
                AboutButtonStyle::Sponsor => {
                    base = rgb(0xf59e0b);
                    over = rgb(0xd97706);
                    borders = (base.into(), over.into());
                    ink = white();
                    over_ink = ink;
                }
                AboutButtonStyle::Sponsors => {
                    base = white().opacity(0.72).to_rgb();
                    over = white().to_rgb();
                    borders = (rgb(0xfde68a).into(), rgb(0xf59e0b).into());
                    ink = rgb(0xa16207).into();
                    over_ink = ink;
                }
                AboutButtonStyle::Link(index) => {
                    base = if dark {
                        card
                    } else {
                        color("--te-settings-search-bg", rgb(0xeef0f3).into())
                    }
                    .to_rgb();
                    over = if dark {
                        card
                    } else {
                        rgb(0x0f172a).opacity(0.08).into()
                    }
                    .to_rgb();
                    ink = if dark {
                        rgb(0xe2e8f0).opacity(0.9).into()
                    } else {
                        text_ink
                    };
                    over_ink = match index {
                        1 => color(
                            if dark {
                                "--te-primary-400"
                            } else {
                                "--brand-600"
                            },
                            if dark { primary } else { ink },
                        ),
                        2 => rgb(0xe11d48).into(),
                        3 => rgb(0x0284c7).into(),
                        _ => ink,
                    };
                }
            }
        }
        let hover_ms = theme
            .and_then(|t| t.runtime.css_variables.get("--te-motion-hover"))
            .and_then(|v| v.strip_suffix("ms")?.parse::<f32>().ok())
            .unwrap_or(160.);
        let duration = if tier == 0 {
            0.
        } else if tier == 120 {
            0.12
        } else if self.about.is_some() {
            0.16
        } else {
            hover_ms / 1000.
        };
        let (mix, lift, moving, focus, opacity) = state.update(cx, |s, _| {
            if !s.2.is_focused(w) || self.disabled {
                s.3 = false;
            }
            if self.disabled {
                s.4 = false;
            }
            let (v, m) = s.1.sample(
                if s.0 && !self.disabled { 1. } else { 0. },
                Timing {
                    duration,
                    curve: crate::parse_css_easing(if self.about.is_some() && tier > 120 {
                        "ease"
                    } else {
                        "cubic-bezier(.22,1,.36,1)"
                    }),
                    ..Default::default()
                },
                Instant::now(),
                |a, b, t| a + (b - a) * t,
            );
            let alpha = if self.disabled {
                0.5
            } else if s.3 || s.4 {
                0.8
            } else {
                1.
            };
            let (a, ma) = s.5.sample(
                alpha,
                Timing {
                    duration: if tier == 120 { 0.12 } else { 0. },
                    curve: crate::parse_css_easing("cubic-bezier(.22,1,.36,1)"),
                    ..Default::default()
                },
                Instant::now(),
                |a, b, t| a + (b - a) * t,
            );
            let (lift, ml) = s.6.sample(
                if s.0 && !self.disabled { 1. } else { 0. },
                Timing {
                    duration: if self.about.is_some() && tier > 120 {
                        0.16
                    } else {
                        0.
                    },
                    curve: crate::parse_css_easing("ease"),
                    ..Default::default()
                },
                Instant::now(),
                |a, b, t| a + (b - a) * t,
            );
            (v, lift, m || ma || ml, s.2.clone(), a)
        });
        if moving && w.is_visible() {
            w.request_animation_frame();
        }
        let lerp = |a, b| a + (b - a) * mix;
        let alpha = lerp(base.a, over.a);
        let blend = |a, b| {
            if alpha > 0. {
                lerp(a * base.a, b * over.a) / alpha
            } else {
                0.
            }
        };
        let bg = Rgba {
            r: blend(base.r, over.r),
            g: blend(base.g, over.g),
            b: blend(base.b, over.b),
            a: alpha,
        };
        let blend_color_at = |a: Hsla, b: Hsla, t: f32| {
            let lerp = |a, b| a + (b - a) * t;
            let a = a.to_rgb();
            let b = b.to_rgb();
            let alpha = lerp(a.a, b.a);
            Rgba {
                r: if alpha > 0. {
                    lerp(a.r * a.a, b.r * b.a) / alpha
                } else {
                    0.
                },
                g: if alpha > 0. {
                    lerp(a.g * a.a, b.g * b.a) / alpha
                } else {
                    0.
                },
                b: if alpha > 0. {
                    lerp(a.b * a.a, b.b * b.a) / alpha
                } else {
                    0.
                },
                a: alpha,
            }
        };
        let blend_color = |a, b| blend_color_at(a, b, mix);
        let ink = blend_color(ink, over_ink);
        let id = self.id.clone();
        let disabled = self.disabled;
        let mut semantic = twilight_theme::native_style::Element::new(
            "button",
            if let Some((style, _)) = self.about {
                match style {
                    AboutButtonStyle::Sponsor => &["sponsor-primary-button"],
                    AboutButtonStyle::Sponsors => &["sponsor-secondary-button"],
                    AboutButtonStyle::Link(_) => &["about-link"],
                }
            } else if self.accented {
                &["brand-soft-button"]
            } else {
                &["soft-button"]
            },
        );
        semantic.state.disabled = self.disabled;
        semantic.state.focus = focus.is_focused(w);
        let css = crate::native_style_scope::ControlStyle::new(semantic, w, cx);
        let hover_css = css.clone();
        let mut node = div()
            .on_children_prepainted(move |b, _, cx| {
                crate::audit::record(id.clone(), b, cx);
                if cx.try_global::<crate::audit::NativeUiAudit>().is_some() {
                    cx.global_mut::<crate::audit::NativeUiAudit>()
                        .values
                        .insert(
                            id.clone(),
                            serde_json::json!({"hover":mix,"lift":lift,"opacity":opacity,"disabled":disabled,"tier":tier})
                                .to_string(),
                        );
                }
            })
            .id(SharedString::from(self.id))
            .relative()
            .flex_none()
            .min_h(px(34.))
            .px(px(14.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .text_size(px(14.))
            .font_weight(FontWeight::NORMAL)
            .bg(bg)
            .text_color(ink)
            .opacity(opacity)
            .role(Role::Button)
            .aria_label(self.label.clone())
            .aria_disabled(self.disabled)
            .when(self.narrow_full&&w.viewport_size().width<=px(760.),|d|d.w_full())
            .child(self.label);
        if let Some((style, icon)) = self.about {
            let link = matches!(style, AboutButtonStyle::Link(_));
            let border_width = w.scale_factor().floor() / w.scale_factor();
            node = node
                .top(px(-lift))
                .px(px(if link { 20. } else { 16. }))
                .py(px(if link { 10. } else { 8. }))
                .min_h(px(if link { 44. } else { 36. }))
                .line_height(px(23.1))
                .gap(px(if link { 8. } else { 7. }))
                .font_weight(FontWeight(if link { 550. } else { 400. }));
            if !link {
                node = node
                    .border(px(border_width))
                    .border_color(blend_color(borders.0, borders.1));
            }
            if link && w.viewport_size().width <= px(760.) {
                node = node.w_full();
            }
            let shadow = match style {
                AboutButtonStyle::Sponsor => Some(BoxShadow {
                    color: blend_color_at(
                        rgb(0xf59e0b).opacity(0.2).into(),
                        rgb(0xd97706).opacity(0.24).into(),
                        lift,
                    )
                    .into(),
                    offset: point(px(0.), px(8. + 2. * lift)),
                    blur_radius: px(20. + 4. * lift),
                    spread_radius: px(0.),
                    inset: false,
                }),
                AboutButtonStyle::Link(_) => Some(BoxShadow {
                    color: if dark {
                        black().opacity(0.22 + 0.02 * lift)
                    } else {
                        rgb(0x0f172a).opacity(0.04 * lift).into()
                    },
                    offset: point(px(0.), px(if dark { 10. - 4. * lift } else { lift })),
                    blur_radius: px(if dark { 28. - 12. * lift } else { 4. * lift }),
                    spread_radius: px(0.),
                    inset: false,
                }),
                _ => None,
            };
            if let Some(shadow) = shadow {
                node = node.shadow(vec![shadow]);
            }
            // Put the inherited icon before the label, as in AboutSettingsSection.
            node = node
                .flex_row_reverse()
                .child(prime_icon(icon, px(14.), ink));
        } else if dark && !self.accented {
            node = node.border_1().border_color(border);
        }
        if self.external {
            node = node.child(prime_icon("external-link", px(12.), ink));
        }
        if !self.disabled {
            let hover = state.clone();
            let down_focus = focus.clone();
            let key_state = state.clone();
            let down_state = state.clone();
            let up_state = state.clone();
            let outside = state.clone();
            let click = self.action.clone();
            let key = self.action.clone();
            let up = self.action;
            node = node
                .track_focus(&focus)
                .tab_stop(true)
                .cursor_pointer()
                .hover(move |s| hover_css.hover(s))
                .on_hover(move |over, w, cx| {
                    hover.update(cx, |s, _| s.0 = *over);
                    w.refresh();
                })
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    down_state.update(cx, |s, _| s.4 = true);
                    w.focus(&down_focus, cx);
                    w.refresh();
                })
                .on_mouse_up(MouseButton::Left, move |_, w, cx| {
                    up_state.update(cx, |s, _| s.4 = false);
                    w.refresh();
                })
                .on_mouse_up_out(MouseButton::Left, move |_, w, cx| {
                    outside.update(cx, |s, _| s.4 = false);
                    w.refresh();
                })
                .on_click(move |e, w, cx| {
                    if !matches!(e, ClickEvent::Keyboard(_)) {
                        if let Some(cb) = &click {
                            cb(w, cx)
                        }
                    }
                })
                .on_key_down(move |e, w, cx| {
                    match e.keystroke.key.as_str() {
                        "enter" => {
                            if let Some(cb) = &key {
                                cb(w, cx)
                            }
                        }
                        "space" => {
                            key_state.update(cx, |s, _| s.3 = true);
                            w.refresh();
                        }
                        _ => return,
                    };
                    w.prevent_default();
                    cx.stop_propagation();
                })
                .on_key_up(move |e, w, cx| {
                    if e.keystroke.key == "space"
                        && state.update(cx, |s, _| std::mem::take(&mut s.3))
                    {
                        if let Some(cb) = &up {
                            cb(w, cx)
                        }
                        w.prevent_default();
                        cx.stop_propagation();
                        w.refresh();
                    }
                });
            if focus.is_focused(w) && w.last_input_was_keyboard() {
                node = node.child(
                    div()
                        .absolute()
                        .inset(px(-5.))
                        .rounded_full()
                        .border_2()
                        .border_color(primary),
                );
            }
        }
        css.apply(node)
    }
}

#[derive(IntoElement)]
pub(super) struct UpdatePreferenceRow {
    pub id: String,
    pub body: Div,
}
impl RenderOnce for UpdatePreferenceRow {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = w.use_keyed_state(format!("{}-feedback", self.id), cx, |_, cx| {
            (
                false,
                cx.focus_handle().tab_stop(false),
                Tween::new(0f32, Instant::now()),
                Tween::new((0f32, 0f32), Instant::now()),
            )
        });
        let tier = crate::control_clock::policy(w, cx);
        let theme = crate::ActiveThemeState::for_window(w, cx);
        let color = |key: &str, fallback: Hsla| {
            theme
                .and_then(|t| t.runtime.css_variables.get(key))
                .and_then(|s| crate::parse_css_color(s))
                .unwrap_or(fallback)
        };
        let dark = theme.is_some_and(|t| t.palette.is_dark);
        let card = color(
            "--te-card-bg",
            if dark { rgb(0x181818) } else { rgb(0xffffff) }.into(),
        )
        .to_rgb();
        let over = color(
            "--te-settings-search-bg",
            if dark { rgb(0x282827) } else { rgb(0xeef0f3) }.into(),
        )
        .to_rgb();
        let primary = theme
            .map(|t| t.palette.primary)
            .unwrap_or(rgb(0x2563eb).into());
        let hover_ms = theme
            .and_then(|t| t.runtime.css_variables.get("--te-motion-hover"))
            .and_then(|v| v.strip_suffix("ms")?.parse::<f32>().ok())
            .unwrap_or(160.);
        let timing = Timing {
            duration: if tier <= 120 { 0. } else { hover_ms / 1000. },
            curve: crate::parse_css_easing("cubic-bezier(.22,1,.36,1)"),
            ..Default::default()
        };
        let (mix, stripe, stripe_width, moving, focus, focused) = state.update(cx, |s, cx| {
            let focused = s.1.contains_focused(w, cx);
            let target = if focused {
                0.82
            } else if s.0 {
                1.
            } else {
                0.
            };
            let shadow = if s.0 && tier > 120 {
                0.32
            } else if focused {
                0.54
            } else {
                0.
            };
            let now = Instant::now();
            let (v, m) = s.2.sample(target, timing, now, |a, b, t| a + (b - a) * t);
            let (p, pm) = s.3.sample(
                (shadow, if shadow > 0. { 2. } else { 0. }),
                timing,
                now,
                |a, b, t| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t),
            );
            (v, p.0, p.1, m || pm, s.1.clone(), focused)
        });
        if moving && w.is_visible() {
            w.request_animation_frame();
        }
        let lerp = |a, b| a + (b - a) * mix;
        let bg = Rgba {
            r: lerp(card.r, over.r),
            g: lerp(card.g, over.g),
            b: lerp(card.b, over.b),
            a: 1.,
        };
        let id = self.id.clone();
        self.body
            .on_children_prepainted(move|b,_,cx| {
                crate::audit::record(id.clone(),b,cx);
                if cx.try_global::<crate::audit::NativeUiAudit>().is_some() {
                    cx.global_mut::<crate::audit::NativeUiAudit>().values.insert(id.clone(),
                        serde_json::json!({"mix":mix,"stripe":stripe,"focused":focused,"tier":tier}).to_string());
                }
            })
            .id(SharedString::from(self.id)).track_focus(&focus).rounded(px(12.)).bg(bg)
            .shadow(vec![BoxShadow{color:primary.opacity(stripe),offset:point(px(stripe_width),px(0.)),blur_radius:px(0.),spread_radius:px(0.),inset:true}])
            .on_hover(move|over,w,cx|{state.update(cx,|s,_|s.0=*over);w.refresh();})
    }
}
