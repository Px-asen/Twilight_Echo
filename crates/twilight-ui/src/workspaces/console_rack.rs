//! ExperienceConsole opens DspRackPage without an audio-workbench tab.
//! The draft toolbar still works; chain, library and monitor panes belong to
//! the tabbed workbench and must not take up the terminal's remaining space.
use super::*;
use gpui::prelude::*;

impl AudioWorkspaceView {
    pub(super) fn console_rack_toolbar(
        &self,
        pal: &WorkspacePalette,
        locale: crate::UiLocale,
    ) -> gpui::Div {
        let m = &self.model;
        let dropdown = &self.actions.on_toggle_dropdown;
        let menu = m.open_dropdown.as_deref();
        let button = |id: &'static str,
                      label: &'static str,
                      enabled: bool,
                      cb: Option<Rc<dyn Fn(&mut Window, &mut App)>>| {
            BohrButton::new(id, label)
                .size(BohrButtonSize::Sm)
                .variant(BohrButtonVariant::Secondary)
                .disabled(!enabled)
                .on_click(move |_, w, cx| {
                    if let Some(cb) = &cb {
                        cb(w, cx)
                    }
                })
        };
        let select = self.actions.on_select_scene.clone();
        let show = dropdown.clone();
        let close = dropdown.clone();
        let choose = div().flex().items_center().child(crate::l(locale, "场景", "Scene")).child(
            BohrSelect::new(
                "rhine-rack-scene",
                m.selected_scene_id.clone(),
                m.scenes
                    .iter()
                    .map(|s| SelectOption::new(s.id.clone(), s.name.clone()))
                    .collect(),
            )
            .disabled(m.scenes.is_empty())
            .open(menu == Some("rhine-scenes"))
            .on_toggle(move |v, w, cx| {
                if let Some(cb) = &show {
                    cb(v.then(|| "rhine-scenes".into()), w, cx)
                }
            })
            .on_select(move |s, w, cx| {
                if let Some(cb) = &close {
                    cb(None, w, cx)
                }
                if let Some(cb) = &select {
                    cb(s.to_string(), w, cx)
                }
            }),
        );
        let opened = menu == Some("rack-more");
        let show = dropdown.clone();
        let mut pane = div()
            .w_full()
            .flex()
            .flex_col()
            .items_start()
            .text_color(pal.fg)
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .line_height(px(23.))
                    .child(if m.dirty {
                        crate::l(locale, "未保存更改", "Unsaved changes")
                    } else {
                        crate::l(locale, "已保存", "Saved")
                    }),
            )
            .child(choose)
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(button(
                        "rhine-rack-undo",
                        "↶",
                        m.can_undo,
                        self.actions.on_undo.clone(),
                    ))
                    .child(button(
                        "rhine-rack-redo",
                        "↷",
                        m.can_redo,
                        self.actions.on_redo.clone(),
                    ))
                    .child(button(
                        "rhine-rack-restore",
                        crate::l(locale, "还原", "Revert"),
                        m.dirty,
                        self.actions.on_revert.clone(),
                    )),
            )
            .child(
                div()
                    .on_children_prepainted(|b, _, cx| {
                        crate::audit::record("rhine-rack-more".into(), b, cx)
                    })
                    .child(
                        BohrButton::new("rhine-rack-more-button", "⋯")
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Ghost)
                            .on_click(move |_, w, cx| {
                                if let Some(cb) = &show {
                                    cb((!opened).then(|| "rack-more".into()), w, cx)
                                }
                            }),
                    ),
            );
        if opened {
            let reload = self.actions.on_revert.clone();
            let show = dropdown.clone();
            let dirty = m.dirty;
            let mut actions = div().flex().flex_wrap().child(button(
                "rhine-rack-reload",
                crate::l(locale, "重新加载", "Reload"),
                true,
                Some(Rc::new(move |w, cx| {
                    if let Some(cb) = &show {
                        cb(dirty.then(|| "rhine-reload-confirm".into()), w, cx)
                    }
                    if !dirty && let Some(cb) = &reload {
                        cb(w, cx)
                    }
                })),
            ));
            for (id, label, op) in [
                (
                    "rhine-rack-import",
                    crate::l(locale, "导入配置包", "Import pack"),
                    DspTedspOp::Import,
                ),
                (
                    "rhine-rack-export",
                    crate::l(locale, "导出配置包", "Export pack"),
                    DspTedspOp::Export,
                ),
            ] {
                let invoke = self.actions.on_tedsp_op.clone();
                let close = dropdown.clone();
                actions = actions.child(button(
                    id,
                    label,
                    true,
                    Some(Rc::new(move |w, cx| {
                        if let Some(cb) = &close {
                            cb(None, w, cx)
                        }
                        if let Some(cb) = &invoke {
                            cb(op.clone(), w, cx)
                        }
                    })),
                ));
            }
            pane = pane.child(actions);
        } else if menu == Some("rhine-reload-confirm") {
            let close = dropdown.clone();
            let reload = self.actions.on_revert.clone();
            let discard = close.clone();
            pane = pane.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(crate::l(locale, "放弃未保存的更改？", "Discard unsaved changes?"))
                    .child(button(
                        "rhine-rack-cancel",
                        crate::l(locale, "继续编辑", "Keep editing"),
                        true,
                        Some(Rc::new(move |w, cx| {
                            if let Some(cb) = &close {
                                cb(None, w, cx)
                            }
                        })),
                    ))
                    .child(button(
                        "rhine-rack-discard",
                        crate::l(locale, "放弃并重新加载", "Discard & reload"),
                        true,
                        Some(Rc::new(move |w, cx| {
                            if let Some(cb) = &discard {
                                cb(None, w, cx)
                            }
                            if let Some(cb) = &reload {
                                cb(w, cx)
                            }
                        })),
                    )),
            );
        }
        pane.child(button(
            "rhine-rack-save",
            crate::l(locale, "保存更改", "Save changes"),
            m.dirty,
            self.actions.on_apply.clone(),
        ))
        .when(
            !m.status_message.is_empty()
                && m.status_message != "已保存"
                && m.status_message != "Saved",
            |d| d.child(m.status_message.clone()),
        )
        .child(
            div()
                .w_full()
                .h(px(17.))
                .border_1()
                .border_color(pal.card_border),
        )
    }
}
