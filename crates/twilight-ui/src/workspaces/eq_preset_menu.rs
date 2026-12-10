use super::*;
use gpui::{Anchor, Div, Entity, Rgba, anchored, deferred};
impl AudioWorkspaceView {
    pub(super) fn render_eq_catalog(
        &self,
        ui: &Entity<EqUiLocalState>,
        snap: &EqUiLocalState,
        bg: Rgba,
        border: Rgba,
        locale: crate::UiLocale,
    ) -> Div {
        let mut panel = div()
            .id(SharedString::from(format!("{}-preset-scroll", self.id)))
            .max_h(px(360.))
            .overflow_y_scroll()
            .w(px(304.))
            .max_w_full()
            .rounded(px(9.))
            .bg(bg)
            .border_1()
            .border_color(border)
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(4.));
        let ink = if bg.r < 0.5 {
            rgb(0xe2e6ed)
        } else {
            rgb(0x333a47)
        };
        for (scope, heading) in [
            ("builtin", crate::l(locale, "内置预设", "Built-in presets")),
            ("custom", crate::l(locale, "自定义预设", "Custom presets")),
        ] {
            let mut header = div()
                .flex()
                .items_center()
                .justify_between()
                .min_h(px(26.))
                .px(px(4.))
                .text_size(px(12.))
                .child(heading);
            if scope == "builtin" && self.model.eq_builtin_modified {
                let cb = self.actions.on_eq_op.clone();
                header = header.child(
                    BohrButton::new(
                        format!("{}-preset-restore", self.id),
                        crate::l(locale, "恢复默认", "Restore defaults"),
                    )
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Ghost)
                        .on_click(move |_, w, c| {
                            if let Some(cb) = &cb {
                                cb(DspEqOp::RestoreBuiltinPresets, w, c)
                            }
                        }),
                );
            }
            panel = panel.child(header);
            for p in self.model.eq_presets.iter().filter(|p| {
                if scope == "custom" {
                    p.id.starts_with("custom:")
                } else {
                    !p.id.starts_with("custom:")
                }
            }) {
                let key = p.id.clone();
                let id = format!("{}-preset-{}", self.id, key);
                let mut row = div()
                    .flex()
                    .w_full()
                    .min_h(px(30.))
                    .items_center()
                    .gap(px(4.));
                let button = |suffix: &str, label: &str| {
                    BohrButton::new(format!("{id}-{suffix}"), label.to_owned())
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Ghost)
                };
                if key == snap.editing_preset_key {
                    let edit = ui.clone();
                    row = row.child(
                        div().flex_1().child(
                            BohrInput::new(format!("{id}-name"), snap.editing_preset_name.clone())
                                .on_change(move |v, _, cx| {
                                    edit.update(cx, |s, c| {
                                        s.editing_preset_name = v;
                                        c.notify()
                                    })
                                }),
                        ),
                    );
                    let edit = ui.clone();
                    let cb = self.actions.on_eq_op.clone();
                    let k = key.clone();
                    row = row.child(
                        button("confirm", crate::l(locale, "保存", "Save")).on_click(
                            move |_, w, c| {
                                let name = edit.read(c).editing_preset_name.clone();
                                if let Some(cb) = &cb {
                                    cb(DspEqOp::RenamePreset(k.clone(), name.clone()), w, c)
                                }
                                if !name.trim().is_empty() {
                                    edit.update(c, |st, c| {
                                        st.editing_preset_key.clear();
                                        c.notify()
                                    });
                                }
                            },
                        ),
                    );
                    let edit = ui.clone();
                    row = row.child(
                        button("cancel", crate::l(locale, "取消", "Cancel")).on_click(
                            move |_, _, c| {
                                edit.update(c, |st, c| {
                                    st.editing_preset_key.clear();
                                    c.notify()
                                })
                            },
                        ),
                    );
                } else {
                    let cb = self.actions.on_apply_eq_preset.clone();
                    let k = key.clone();
                    row = row.child(
                        div().flex_1().child(
                            button("apply", &p.name)
                                .full_width(true)
                                .justify_start(true)
                                .variant(BohrButtonVariant::Secondary)
                                .on_click(move |_, w, c| {
                                    if let Some(cb) = &cb {
                                        cb(k.clone(), w, c)
                                    }
                                }),
                        ),
                    );
                    let icon = |suffix: &str, glyph: &'static str| {
                        let id = format!("{id}-{suffix}");
                        let rec = id.clone();
                        div()
                            .on_children_prepainted(move |bounds, _, c| {
                                crate::audit::record(rec.clone(), bounds, c)
                            })
                            .id(SharedString::from(id))
                            .w(px(24.))
                            .h(px(26.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .rounded(px(4.))
                            .hover(|h| h.bg(rgba(0x7c92b329)))
                            .child(crate::icons::prime_icon(glyph, px(12.), ink))
                    };
                    let cb = self.actions.on_eq_op.clone();
                    let k = key.clone();
                    row = row.child(icon("update", "sync").on_click(move |_, w, c| {
                        if let Some(cb) = &cb {
                            cb(DspEqOp::UpdatePreset(k.clone(), String::new()), w, c)
                        }
                    }));
                    let edit = ui.clone();
                    let k = key.clone();
                    let name = p.name.clone();
                    row = row.child(icon("rename", "pencil").on_click(move |_, _, c| {
                        edit.update(c, |st, c| {
                            st.editing_preset_key = k.clone();
                            st.editing_preset_name = name.clone();
                            c.notify()
                        })
                    }));
                    let cb = self.actions.on_eq_op.clone();
                    row = row.child(icon("delete", "trash").on_click(move |_, w, c| {
                        if let Some(cb) = &cb {
                            cb(DspEqOp::DeletePreset(key.clone()), w, c)
                        }
                    }));
                }
                panel = panel.child(row);
            }
            if scope == "custom"
                && !self
                    .model
                    .eq_presets
                    .iter()
                    .any(|p| p.id.starts_with("custom:"))
            {
                panel = panel.child(
                    div()
                        .px(px(4.))
                        .text_size(px(11.))
                        .text_color(ink.opacity(0.7))
                        .child(crate::l(locale, "暂无自定义预设", "No custom presets yet")),
                );
            }
        }
        let name_ui = ui.clone();
        let name_save = ui.clone();
        let on_create = self.actions.on_eq_op.clone();
        panel = panel.child(
            div()
                .w_full()
                .flex()
                .items_center()
                .border_t_1()
                .border_color(border)
                .pt(px(8.))
                .gap(px(6.))
                .child(
                    div().flex_1().child(
                        BohrInput::new(
                            format!("{}-preset-new-name", self.id),
                            snap.preset_draft_name.clone(),
                        )
                        .placeholder(crate::l(locale, "新建预设名称", "New preset name"))
                        .on_change(move |s, _, cx| {
                            name_ui.update(cx, |st, c| {
                                st.preset_draft_name = s;
                                c.notify()
                            })
                        }),
                    ),
                )
                .child(
                    BohrButton::new(
                        format!("{}-preset-create", self.id),
                        crate::l(locale, "新建", "Create"),
                    )
                        .disabled(snap.preset_draft_name.trim().is_empty())
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Ghost)
                        .on_click(move |_, w, c| {
                            let name = name_save.read(c).preset_draft_name.clone();
                            if let Some(cb) = &on_create {
                                cb(DspEqOp::SavePreset(name), w, c)
                            }
                        }),
                ),
        );
        if !self.model.eq_preset_error.is_empty() {
            panel = panel.child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(0xdb5757))
                    .child(self.model.eq_preset_error.clone()),
            );
        }
        let close = self.actions.on_toggle_dropdown.clone();
        div().h_0().w_full().child(
            deferred(
                anchored()
                    .snap_to_window()
                    .anchor(Anchor::TopLeft)
                    .offset(point(px(0.), px(5.)))
                    .child(
                        div()
                            .occlude()
                            .on_mouse_down_out(move |_, w, c| {
                                if let Some(cb) = &close {
                                    cb(None, w, c)
                                }
                            })
                            .child(panel),
                    ),
            )
            .with_priority(10),
        )
    }
}
