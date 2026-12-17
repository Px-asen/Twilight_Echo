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
        let active = m.active_opra_id.is_some();
        let bypassed = !m.dsp_enabled
            || m.direct_mode
            || !m.eq_enabled
            || m.nodes
                .iter()
                .any(|n| n.kind == DspNodeKind::Equalizer && n.bypassed);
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
            .rounded(px(10.))
            .bg(pal.card_bg)
            .border_1()
            .border_color(pal.card_border)
            .text_size(px(12.))
            .text_color(pal.fg);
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
        let heading = crate::l(locale, "OPRA 耳机补偿", "OPRA Headphone EQ");
        let mut accent = pal.primary;
        if pal.is_dark {
            accent.l = accent.l.max(0.72);
        }
        let toggle_label = if m.opra_search_open {
            crate::l(locale, "收起", "Collapse")
        } else if active {
            crate::l(locale, "更换耳机", "Change headphones")
        } else {
            crate::l(locale, "选择耳机", "Choose headphones")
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
                    .aria_label(format!("{heading} · {toggle_label}"))
                    .aria_expanded(m.opra_search_open)
                    .tab_index(0)
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(7.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .text_size(px(12.))
                    .font_weight(FontWeight::BOLD)
                    .bg(pal.primary_soft)
                    .text_color(accent)
                    .hover(|d| d.bg(pal.primary.opacity(0.16)))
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
                            .text_color(accent)
                            .with_transformation(gpui::Transformation::rotate(gpui::radians(
                                std::f32::consts::PI * progress,
                            ))),
                    ),
            );
        let open = ops.clone();
        let open_id = format!("{}-opra-open", self.id);
        let audit_open = open_id.clone();
        let title = div()
            .on_children_prepainted(move |b, _, cx| crate::audit::record(audit_open.clone(), b, cx))
            .id(SharedString::from(open_id))
            .cursor_pointer()
            .on_click(move |_, w, cx| {
                if let Some(cb) = &open {
                    cb(DspEqOp::ToggleOpra, w, cx);
                }
            })
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(crate::icons::prime_icon("headphones", px(18.), accent))
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(heading),
            )
            .when(active, |el| {
                el.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(if bypassed { pal.fg_muted } else { accent })
                        .child(format!(
                            "{} · {}",
                            if bypassed {
                                crate::l(locale, "已旁路", "Bypassed")
                            } else {
                                crate::l(locale, "已应用", "Applied")
                            },
                            m.opra_active_name
                        )),
                )
            });
        pane = pane.child(
            div()
                .px(px(16.))
                .py(px(10.))
                .flex()
                .items_center()
                .gap(px(12.))
                .child(title)
                .when(active, |el| {
                    el.child(action(
                        "disable",
                        crate::l(locale, "停用补偿", "Disable"),
                        DspEqOp::DisableOpra,
                    ))
                })
                .child(search_toggle),
        );
        let search = self.actions.on_search_opra.clone();
        let mut drawer = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .border_t_1()
            .border_color(pal.card_border)
            .p(px(16.))
            .child(
                div()
                    .flex()
                    .w_full()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div().flex_1().min_w_0().child(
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
                        crate::l(locale, "更新数据库", "Update database"),
                        DspEqOp::RefreshOpra,
                    )),
            );
        drawer = drawer.child(
            div()
                .flex()
                .justify_between()
                .items_center()
                .text_color(pal.fg_muted)
                .child(m.opra_status.clone()),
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
                .child(crate::l(locale, "数据来源：", "Data source: "))
                .child(
                    div()
                        .id("opra-attribution")
                        .cursor_pointer()
                        .text_color(accent)
                        .on_click(|_, _, cx| cx.open_url("https://github.com/opra-project/OPRA"))
                        .child("OPRA"),
                )
                .child(crate::l(
                    locale,
                    " · 各方案均标注作者",
                    " · Authors credited in each result",
                )),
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
