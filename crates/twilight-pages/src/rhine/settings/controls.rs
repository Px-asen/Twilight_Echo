use super::*;
impl RhineView {
    pub(super) fn settings_button(
        &self,
        id: &str,
        label: &str,
        action: Action,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = Palette::from_tone(self.preferences.theme);
        let enabled = self.settings_action_enabled(&action);
        let key_action = action.clone();
        let primary = matches!(
            id,
            "rhine-settings-scan" | "rhine-settings-save-genres" | "rhine-settings-import-result"
        );
        let audit = id.to_owned();
        let focus = self
            .settings
            .controls
            .borrow_mut()
            .entry(id.into())
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone();
        div()
            .on_children_prepainted(move |b, _, cx| {
                twilight_ui::audit::record(audit.clone(), b, cx)
            })
            .id(SharedString::from(id.to_owned()))
            .track_focus(&focus)
            .focusable()
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(label.to_owned())
            .min_h(px(36.))
            .text_size(px(12.))
            .line_height(px(19.2))
            .text_color(p.ink)
            .cursor_pointer()
            .aria_disabled(!enabled)
            .tab_stop(enabled)
            .when(!enabled, |d| d.opacity(0.45))
            .hover(move |s| s.text_color(if primary { p.page } else { p.accent }))
            .focus_visible(move |s| s.border_1().border_color(p.accent))
            .on_click(cx.listener(move |v, _, _, cx| {
                v.settings_action(action.clone(), cx);
                cx.stop_propagation();
            }))
            .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                    v.settings_action(key_action.clone(), cx);
                    w.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .when(!label.is_empty(), |d| d.child(label.to_owned()))
    }
    pub(super) fn settings_note(&self, text: impl Into<String>) -> Div {
        let p = Palette::from_tone(self.preferences.theme);
        div()
            .my(px(12.))
            .text_size(px(12.))
            .line_height(px(21.6))
            .text_color(p.muted)
            .child(text.into())
    }
    pub(super) fn settings_section(&self, title: &str) -> Div {
        let p = Palette::from_tone(self.preferences.theme);
        div().py(px(22.)).border_b_1().border_color(p.line).child(
            div()
                .mb(px(12.))
                .text_size(px(14.))
                .line_height(px(21.))
                .font_weight(FontWeight::MEDIUM)
                .child(title.to_owned()),
        )
    }
    pub(super) fn settings_label(&self, label: &str, note: &str) -> Div {
        let p = Palette::from_tone(self.preferences.theme);
        div()
            .flex_1()
            .min_w_0()
            .text_size(px(13.))
            .line_height(px(20.8))
            .child(label.to_owned())
            .when(!note.is_empty(), |d| {
                d.child(
                    div()
                        .mt(px(4.))
                        .text_size(px(11.))
                        .line_height(px(18.15))
                        .text_color(p.muted)
                        .child(note.to_owned()),
                )
            })
    }
    pub(super) fn settings_checkbox(
        &self,
        key: &'static str,
        label: &str,
        note: &str,
        checked: bool,
        w: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = Palette::from_tone(self.preferences.theme);
        div()
            .my(px(18.))
            .flex()
            .items_center()
            .gap(px(if w <= 600. { 12. } else { 16. }))
            .child(self.settings_label(label, note))
            .child(
                self.settings_button(
                    &format!("rhine-settings-{key}"),
                    "",
                    Action::Toggle(key),
                    cx,
                )
                .role(Role::CheckBox)
                .aria_label(label.to_owned())
                .aria_toggled(checked.into())
                .flex_shrink_0()
                .size(px(18.))
                .min_h(px(18.))
                .border_1()
                .border_color(if checked { p.accent } else { p.muted })
                .rounded(px(2.))
                .bg(if checked { p.accent } else { Hsla::white() })
                .text_color(rgb(0xffffff))
                .text_size(px(15.))
                .line_height(px(16.))
                .text_center()
                .child(
                    div()
                        .size(px(16.))
                        .text_color(
                            if self.preferences.theme == twilight_gpu_fx::rhine::ArchiveTone::Night
                            {
                                rgb(0x162234)
                            } else {
                                rgb(0xffffff)
                            },
                        )
                        .when(checked, |d| d.child("✓")),
                ),
            )
    }
    pub(super) fn settings_disclosure(
        &self,
        key: &'static str,
        label: &str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.settings_button(
            &format!("rhine-settings-fold-{key}"),
            &format!(
                "{} {label}",
                if self.settings.folds.contains(key) {
                    "▾"
                } else {
                    "▸"
                }
            ),
            Action::Fold(key),
            cx,
        )
        .aria_expanded(self.settings.folds.contains(key))
        .text_size(px(13.))
        .min_h(px(22.))
        .line_height(px(21.45))
        .when(key == "quality", |d| {
            d.py(px(15.))
                .border_t_1()
                .border_color(Palette::from_tone(self.preferences.theme).line)
        })
    }
    pub(super) fn settings_select(
        &self,
        key: &'static str,
        label: &str,
        current: impl Into<String>,
        options: Vec<(String, String)>,
        disabled: bool,
        w: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let disabled =
            disabled || (matches!(key, "intro-scope" | "intro-profile") && self.settings_ai_busy());
        let p = Palette::from_tone(self.preferences.theme);
        let current = current.into();
        let open = self.settings.menu == Some(key);
        let shown = options
            .iter()
            .find(|(id, _)| id == &current)
            .map_or(current.clone(), |(_, s)| s.clone());
        let keyboard_options = options.clone();
        let selected = current.clone();
        let audit = format!("rhine-settings-{key}");
        let mut control =
            div()
                .relative()
                .min_w(px(116.))
                .max_w(px(if w <= 430. { 600. } else { 330. }));
        let trigger = self
            .settings_button(&audit, "", Action::Menu(key, !open), cx)
            .role(Role::ComboBox)
            .aria_label(label.to_owned())
            .aria_expanded(open)
            .aria_disabled(disabled)
            .tab_stop(!disabled)
            .min_h(px(if w <= 600. {
                44.
            } else if matches!(
                key,
                "quality-preset"
                    | "pixelRatio"
                    | "antialias"
                    | "anisotropy"
                    | "transmission"
                    | "shadows"
                    | "aoSamples"
                    | "aoResolution"
            ) {
                40.
            } else {
                36.
            }))
            .px(px(9.))
            .border_1()
            .border_color(p.line)
            .bg(
                if self.preferences.theme == twilight_gpu_fx::rhine::ArchiveTone::Night {
                    rgb(0x162234)
                } else {
                    rgb(0xefede7)
                },
            )
            .text_size(px(13.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(14.))
            .child(shown)
            .child("⌄")
            .when(disabled, |d| d.opacity(0.5))
            .on_key_down(cx.listener(move |v, e: &KeyDownEvent, win, cx| {
                if disabled {
                    return;
                }
                let i = keyboard_options
                    .iter()
                    .position(|(id, _)| id == &selected)
                    .unwrap_or(0);
                let next = match e.keystroke.key.as_str() {
                    "up" => Some(i.saturating_sub(1)),
                    "down" => Some((i + 1).min(keyboard_options.len().saturating_sub(1))),
                    "home" => Some(0),
                    "end" => Some(keyboard_options.len().saturating_sub(1)),
                    "escape" => {
                        v.settings.menu = None;
                        cx.notify();
                        cx.stop_propagation();
                        None
                    }
                    _ => None,
                };
                if let Some(next) = next {
                    if let Some((id, _)) =
                        keyboard_options.get(next).filter(|(id, _)| id != "custom")
                    {
                        v.settings_action(Action::Choose(key, id.clone()), cx);
                    }
                    win.prevent_default();
                    cx.stop_propagation();
                }
            }));
        control = control.child(trigger);
        if open && !disabled {
            let mut options_view = div()
                .min_w(px(180.))
                .max_h(px(340.))
                .bg(p.panel)
                .border_1()
                .border_color(p.line)
                .rounded(px(0.))
                .occlude();
            for (id, label) in options {
                let enabled = id != "custom";
                options_view = options_view.child(
                    self.settings_button(
                        &format!("rhine-settings-option-{key}-{id}"),
                        &label,
                        Action::Choose(key, id.clone()),
                        cx,
                    )
                    .w_full()
                    .px(px(12.))
                    .min_h(px(32.))
                    .when(id == current, |d| d.bg(p.accent.opacity(0.13)))
                    .when(!enabled, |d| d.opacity(0.5).tab_stop(false)),
                );
            }
            control = control.child(
                div().h_0().child(
                    deferred(
                        anchored()
                            .snap_to_window()
                            .anchor(Anchor::TopLeft)
                            .offset(point(px(0.), px(1.)))
                            .child(options_view.on_mouse_down_out(cx.listener(|v, _, _, cx| {
                                v.settings.menu = None;
                                cx.notify();
                            }))),
                    )
                    .with_priority(20),
                ),
            );
        }
        control.into_any_element()
    }
    pub(super) fn settings_select_row(
        &self,
        key: &'static str,
        label: &str,
        note: &str,
        current: impl Into<String>,
        options: Vec<(String, String)>,
        w: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .my(px(18.))
            .flex()
            .when(w <= 430., |d| d.flex_col().items_start())
            .when(w > 430., |d| d.items_center())
            .gap(px(if w <= 600. { 12. } else { 16. }))
            .child(self.settings_label(label, note))
            .child(self.settings_select(key, label, current, options, false, w, cx))
    }
    pub(super) fn settings_input(
        &self,
        key: &'static str,
        label: &str,
        placeholder: &str,
        multiline: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = Palette::from_tone(self.preferences.theme);
        let focus = self
            .settings
            .controls
            .borrow_mut()
            .entry(key.into())
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone();
        let weak = cx.entity().downgrade();
        let mut input =
            twilight_ui::BohrInput::new(format!("rhine-settings-input-{key}"), self.draft(key))
                .w_full()
                .h(px(36.))
                .font_size(if matches!(key, "genres" | "metadata-json") {
                    12.
                } else {
                    13.
                })
                .bg(
                    if self.preferences.theme == twilight_gpu_fx::rhine::ArchiveTone::Night {
                        rgb(0x162234)
                    } else {
                        rgb(0xefede7)
                    },
                )
                .text_color(p.ink)
                .border_color(p.line)
                .placeholder(placeholder.to_owned())
                .rounded(px(0.))
                .track_focus(focus)
                .disabled(
                    matches!(key, "metadata-json" | "intro-batch-number")
                        && self.settings_ai_busy(),
                )
                .on_change(move |value, _, cx| {
                    let _ = weak.update(cx, |v, cx| {
                        v.drafts.insert(key.into(), value);
                        if key == "metadata-json" {
                            v.settings_invalidate_preview();
                        }
                        cx.notify();
                    });
                });
        if multiline {
            input = input
                .multiline(if key == "genres" {
                    16
                } else if key == "roots" {
                    3
                } else {
                    5
                })
                .h(px(if key == "genres" {
                    330.
                } else if key == "roots" {
                    88.4
                } else {
                    130.
                }));
        }
        div()
            .when(!label.is_empty(), |d| {
                d.child(div().mb(px(8.)).text_size(px(13.)).child(label.to_owned()))
            })
            .when(key == "genres" || key == "metadata-json", |d| {
                d.font_family("Consolas")
            })
            .child(input)
    }
    pub(super) fn settings_range(
        &self,
        key: &'static str,
        label: &str,
        note: &str,
        value: f32,
        min: f32,
        max: f32,
        step: f32,
        w: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = Palette::from_tone(self.preferences.theme);
        let ratio = (value - min) / (max - min);
        let bounds = self
            .settings
            .bounds
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| Rc::new(Cell::new([0., 0.])))
            .clone();
        let measured = bounds.clone();
        let audit = format!("rhine-settings-{key}");
        let focus = self
            .settings
            .controls
            .borrow_mut()
            .entry(key.into())
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone();
        let slider = div()
            .on_children_prepainted(move |b, _, cx| {
                if let Some(b) = b.first() {
                    measured.set([f32::from(b.origin.x), f32::from(b.size.width)]);
                }
                twilight_ui::audit::record(audit.clone(), b, cx);
            })
            .child(
                div()
                    .id(SharedString::from(format!("rhine-settings-range-{key}")))
                    .relative()
                    .h(px(28.))
                    .w_full()
                    .track_focus(&focus)
                    .tab_stop(true)
                    .role(Role::Slider)
                    .aria_label(label.to_owned())
                    .aria_numeric_value(value as f64)
                    .aria_min_numeric_value(min as f64)
                    .aria_max_numeric_value(max as f64)
                    .aria_numeric_value_step(step as f64)
                    .cursor_pointer()
                    .child(
                        div()
                            .absolute()
                            .top(px(10.))
                            .w_full()
                            .h(px(8.))
                            .rounded_full()
                            .border_1()
                            .border_color(p.line)
                            .bg(p.page),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(10.))
                            .w(relative(ratio))
                            .h(px(8.))
                            .rounded_full()
                            .bg(p.accent),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(6.))
                            .left(relative(ratio))
                            .ml(px(-16. * ratio))
                            .size(px(16.))
                            .rounded_full()
                            .bg(p.accent),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, e: &MouseDownEvent, win, cx| {
                            let [x, width] = bounds.get();
                            let center = x + 8. + ratio * (width - 16.);
                            let offset = if (f32::from(e.position.x) - center).abs() <= 8. {
                                f32::from(e.position.x) - center
                            } else {
                                0.
                            };
                            v.settings.drag = Some((key, offset));
                            win.focus(&focus, cx);
                            v.settings_drag(e.position, cx);
                            win.prevent_default();
                            cx.stop_propagation();
                        }),
                    )
                    .on_key_down(cx.listener(move |v, e: &KeyDownEvent, win, cx| {
                        let next = match e.keystroke.key.as_str() {
                            "left" | "down" => Some(value - step),
                            "right" | "up" => Some(value + step),
                            "home" => Some(min),
                            "end" => Some(max),
                            "pageup" => Some(value + (max - min) * 0.1),
                            "pagedown" => Some(value - (max - min) * 0.1),
                            _ => None,
                        };
                        if let Some(next) = next {
                            v.settings_action(
                                Action::Range(key, ((next - min) / step).round() * step + min),
                                cx,
                            );
                            win.prevent_default();
                            cx.stop_propagation();
                        }
                    })),
            );
        let mut control = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .when(w <= 430., |d| d.w_full())
            .when(w > 430., |d| {
                d.w(px(if key == "scale" || key == "depthOfField" {
                    195.
                } else {
                    150.
                }))
            })
            .child(div().flex_1().min_w_0().child(slider));
        if key == "scale" || key == "depthOfField" {
            control = control.child(div().w(px(36.)).text_right().child(format!("{value:.0}%")));
        }
        div()
            .my(px(18.))
            .flex()
            .when(w <= 430., |d| d.flex_col().items_start())
            .when(w > 430., |d| d.items_center())
            .gap(px(16.))
            .child(self.settings_label(label, note))
            .child(control)
    }
    pub(in crate::rhine) fn settings_drag(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if let Some((key, offset)) = self.settings.drag {
            let bounds = self.settings.bounds.borrow().get(key).map(|v| v.get());
            if let Some([x, width]) = bounds {
                let (min, max, step) = match key {
                    "scale" => (50., 200., 5.),
                    "depthOfField" => (0., 150., 5.),
                    _ => (0., 100., 1.),
                };
                let value = min
                    + (f32::from(position.x) - offset - x - 8.) / (width - 16.).max(1.)
                        * (max - min);
                self.settings_action(
                    Action::Range(key, ((value - min) / step).round() * step + min),
                    cx,
                );
            }
        }
    }
}
pub(super) fn choices(values: &[(&str, &str)]) -> Vec<(String, String)> {
    values
        .iter()
        .map(|(id, label)| (id.to_string(), label.to_string()))
        .collect()
}
