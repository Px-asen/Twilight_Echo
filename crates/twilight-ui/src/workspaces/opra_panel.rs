use super::*;
use crate::control_clock::{Timing, Tween, policy};
use std::time::Instant;

struct DrawerMotion {
    progress: Tween<f32>,
    height: f32,
}

// PrimeIcons' chevron-down, matching OpraEqPanel.vue.
const CHEVRON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024"><path transform="translate(0 960) scale(1 -1)" fill="white" d="M512 185.734c-0.084 0-0.183 0-0.282 0-16.621 0-31.655 6.79-42.481 17.748l-403.49 403.49c-6.608 9.557-10.557 21.395-10.557 34.153 0 33.426 27.098 60.522 60.522 60.522 13.37 0 25.728-4.335 35.742-11.677l-0.17 0.119 360.715-358.295 360.715 358.295c9.294 6.106 20.686 9.741 32.927 9.741 33.426 0 60.522-27.098 60.522-60.522 0-11.002-2.935-21.318-8.065-30.207l0.155 0.294-403.485-403.485c-10.561-11.928-25.717-19.583-42.668-20.171l-0.102-0.002z"/></svg>"#;

impl AudioWorkspaceView {
    pub(super) fn render_opra_browser(
        &self,
        pal: &WorkspacePalette,
        locale: crate::UiLocale,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Div {
        let m = &self.model;
        let active = !m.opra_active_name.is_empty();
        let ops = &self.actions.on_eq_op;
        let action = |part: &str, label: &str, op: DspEqOp| {
            let cb = ops.clone();
            BohrButton::new(format!("{}-opra-{part}", self.id), label.to_owned())
                .size(BohrButtonSize::Sm)
                .variant(BohrButtonVariant::Ghost)
                .on_click(move |_, w, c| {
                    if let Some(cb) = &cb {
                        cb(op.clone(), w, c)
                    }
                })
        };
        let mut pane = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .py(px(10.))
            .text_size(px(12.))
            .text_color(pal.fg);
        let opra_heading = crate::l(locale, "耳机补偿 · OPRA", "Headphone EQ · OPRA");
        let summary = if active {
            format!("{opra_heading}    {}", m.opra_active_name)
        } else {
            opra_heading.into()
        };
        // The graphic standalone page shows the compensation summary directly;
        // the parametric workbench wraps the same controls in a disclosure.
        let inline = self.embedded_console && m.eq_mode == EqMode::Graphic;
        if inline {
            pane = pane.p(px(20.)).rounded(px(16.)).bg(pal.bg);
        } else {
            pane = pane.child(
                action("open", &summary, DspEqOp::ToggleOpra)
                    .full_width(true)
                    .justify_start(true),
            );
        }
        if !inline && !m.opra_open {
            return pane;
        }
        let now = Instant::now();
        let target = if m.opra_search_open { 1. } else { 0. };
        let motion =
            window.use_keyed_state(format!("{}-opra-drawer-motion", self.id), cx, |_, _| {
                DrawerMotion {
                    progress: Tween::new(target, now),
                    height: 0.,
                }
            });
        let tier = policy(window, cx);
        let curve = crate::ActiveThemeState::for_window(window, cx)
            .map(|theme| theme.tokens.easing("motion.soft"))
            .unwrap_or(crate::CubicBezier {
                x1: 0.22,
                y1: 1.,
                x2: 0.36,
                y2: 1.,
            });
        let (progress, animating, height) = motion.update(cx, |state, _| {
            let (value, running) = state.progress.sample(
                target,
                Timing {
                    duration: if tier > 120 && window.is_visible() {
                        0.4
                    } else {
                        0.
                    },
                    delay: 0.,
                    curve,
                },
                now,
                |a, b, t| a + (b - a) * t,
            );
            (value, running, state.height)
        });
        if animating {
            window.request_animation_frame();
        }
        let toggle = ops.clone();
        let toggle_label = if m.opra_search_open {
            crate::l(locale, "收起设备搜索", "Hide device search")
        } else {
            crate::l(locale, "展开设备搜索", "Browse devices")
        };
        let toggle_id = format!("{}-opra-search-toggle", self.id);
        let audit_id = toggle_id.clone();
        let search_toggle = div()
            .flex_shrink_0()
            .on_children_prepainted(move |b, _, cx| crate::audit::record(audit_id.clone(), b, cx))
            .child(
                div()
                    .id(SharedString::from(toggle_id))
                    .role(gpui::Role::Button)
                    .aria_label(toggle_label)
                    .tab_index(0)
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(20.))
                    .py(px(10.))
                    .rounded(px(10.))
                    .cursor_pointer()
                    .text_size(px(12.))
                    .font_weight(FontWeight::BOLD)
                    .bg(if m.opra_search_open {
                        pal.primary.opacity(0.10)
                    } else {
                        pal.fg.opacity(0.04)
                    })
                    .text_color(if m.opra_search_open {
                        pal.primary
                    } else {
                        pal.fg
                    })
                    .hover(|d| d.bg(pal.fg.opacity(0.07)))
                    .focus_visible(|d| {
                        d.shadow(vec![gpui::BoxShadow {
                            color: pal.primary,
                            offset: point(px(0.), px(0.)),
                            blur_radius: px(0.),
                            spread_radius: px(2.),
                            inset: false,
                        }])
                    })
                    .on_click(move |_, w, cx| {
                        if let Some(cb) = &toggle {
                            cb(DspEqOp::ToggleOpraSearch, w, cx);
                        }
                    })
                    .child(toggle_label)
                    .child(
                        gpui::svg()
                            .data(CHEVRON)
                            .size(px(10.))
                            .flex_shrink_0()
                            .text_color(if m.opra_search_open { pal.primary } else { pal.fg })
                            .with_transformation(gpui::Transformation::rotate(gpui::radians(
                                std::f32::consts::PI * progress,
                            ))),
                    ),
            );
        let title = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::BOLD)
                    .child(if active {
                        m.opra_active_name.clone()
                    } else {
                        crate::l(locale, "未启用耳机补偿", "Headphone EQ inactive").into()
                    }),
            )
            .when(active, |el| {
                el.child(
                    div()
                        .rounded(px(4.))
                        .px(px(7.))
                        .text_size(px(10.))
                        .bg(rgba(0x12a58024))
                        .text_color(rgb(0x44c5a4))
                        .child(crate::l(locale, "已启用补偿", "Active")),
                )
            });
        pane = pane.child(
            div()
                .px(px(8.))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.)).child(title).child(
                    div().text_color(pal.fg_muted).child(
                        crate::l(
                            locale,
                            "OPRA (AutoEQ) 自动耳机频响校正曲线。独立处理，不干扰您的手动 EQ 设置。",
                            "OPRA (AutoEQ) automatic headphone frequency correction. Runs independently without altering your manual EQ.",
                        ),
                    ),
                ))
                .child(search_toggle),
        );
        let search = self.actions.on_search_opra.clone();
        let mut drawer = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(16.))
            .border_t_1()
            .border_color(pal.card_border)
            .pt(px(20.))
            .px(px(24.))
            .pb(px(24.))
            .child(
                div()
                    .flex()
                    .w_full()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div().flex_1().child(
                            BohrInput::new(
                                format!("{}-opra-search", self.id),
                                m.opra_query.clone(),
                            )
                            .prefix_prime_icon("search", 14.)
                            .placeholder(crate::l(
                                locale,
                                "搜索耳机型号或厂商，例如 HD 600、Sony、Moondrop",
                                "Search headphone model or vendor, e.g. HD 600, Sony, Moondrop",
                            ))
                            .on_change(move |q, w, c| {
                                if let Some(cb) = &search {
                                    cb(q, w, c)
                                }
                            }),
                        ),
                    )
                    .child(action(
                        "refresh",
                        crate::l(locale, "刷新缓存", "Refresh cache"),
                        DspEqOp::RefreshOpra,
                    )),
            );
        drawer = drawer.child(
            div()
                .flex()
                .justify_between()
                .items_center()
                .text_color(pal.fg_muted)
                .child(m.opra_status.clone())
                .when(active, |el| {
                    el.child(action(
                        "disable",
                        crate::l(locale, "停用补偿", "Disable"),
                        DspEqOp::DisableOpra,
                    ))
                }),
        );
        for p in &m.opra_profiles {
            let id = p.id.clone();
            let applied = m.active_opra_id.as_ref() == Some(&id);
            let cb = self.actions.on_apply_opra.clone();
            let label = if !p.applicable {
                crate::l(locale, "不支持", "Unsupported")
            } else if applied {
                crate::l(locale, "已应用", "Applied")
            } else {
                crate::l(locale, "应用", "Apply")
            };
            drawer = drawer.child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_t_1()
                    .border_color(pal.card_border)
                    .p(px(8.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(format!("{} {}", p.vendor, p.model))
                            .child(div().text_color(pal.fg_muted).child(if locale.is_en() {
                                format!("{} · {} · {} bands", p.source, p.target, p.band_count)
                            } else {
                                format!("{} · {} · {} 段", p.source, p.target, p.band_count)
                            }))
                            .when(!p.applicable, |el| el.child(p.notes.clone())),
                    )
                    .child(
                        BohrButton::new(format!("{}-opra-app-{}", self.id, p.id), label)
                            .variant(if applied {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .size(BohrButtonSize::Sm)
                            .disabled(!p.applicable)
                            .on_click(move |_, w, c| {
                                if let Some(cb) = &cb {
                                    cb(id.clone(), w, c)
                                }
                            }),
                    ),
            );
        }
        drawer = drawer.child(
            div()
                .flex()
                .items_center()
                .text_color(pal.fg_muted)
                .text_size(px(11.))
                .child("Data sourced from ")
                .child(
                    div()
                        .id("opra-attribution")
                        .cursor_pointer()
                        .text_color(pal.primary)
                        .on_click(|_, _, cx| cx.open_url("https://github.com/opra-project/OPRA"))
                        .child("OPRA"),
                )
                .child(". Profile authors are credited in each result."),
        );
        if cx.try_global::<crate::audit::NativeUiAudit>().is_some() {
            cx.global_mut::<crate::audit::NativeUiAudit>().values.insert("opra-drawer-motion".into(),
                serde_json::json!({"open":m.opra_search_open,"progress":progress,"height":height,"visibleHeight":height*progress,"animating":animating,"tier":tier}).to_string());
        }
        pane.child(
            div()
                .w_full()
                .h(px(height * progress))
                .overflow_hidden()
                .relative()
                .when(!m.opra_search_open && !animating, |d| d.hidden())
                .on_children_prepainted(move |bounds, w, cx| {
                    if let Some(b) = bounds.first() {
                        let next = b.size.height.as_f32();
                        motion.update(cx, |state, _| {
                            if (state.height - next).abs() > 0.01 {
                                state.height = next;
                                w.request_layout_retry();
                            }
                        });
                    }
                })
                .child(drawer.absolute().left_0().top_0()),
        )
    }
}
