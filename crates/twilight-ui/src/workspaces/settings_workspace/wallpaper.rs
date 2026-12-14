//! The app's Wallpaper Engine picker uses the same model, command executor and
//! signed plugin state as the system settings panel; only the presentation differs.
use super::{PluginFieldKind, PluginSettingsFormModel, SettingsPageView};
use crate::{
    controls::{
        BohrButton, BohrButtonSize, BohrButtonVariant, BohrInput, BohrSelect, BohrSlider,
        BohrSwitch, SelectOption,
    },
    workspaces::WorkspacePalette,
};
use gpui::{
    AnyElement, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px, rgb,
};
impl SettingsPageView {
    pub(super) fn wallpaper_picker(
        &self,
        f: &PluginSettingsFormModel,
        p: &WorkspacePalette,
        locale: crate::UiLocale,
    ) -> AnyElement {
        use crate::l;
        let field = |name: &str| f.fields.iter().find(|x| x.key == name);
        let ui = self.actions.plugin_forms.clone();
        let owner = f.owner();
        let select = |key: &'static str| -> AnyElement {
            let Some(field) = field(key) else {
                return div().into_any_element();
            };
            let current = field.value.clone();
            let opts = field
                .options
                .iter()
                .map(|x| SelectOption::new(x.value.clone(), x.label.clone()))
                .collect();
            let menu = format!("{}:{}", owner, key);
            let open = f.open_select_key.as_deref() == Some(menu.as_str());
            let toggle = ui.on_toggle_select.clone();
            let cb = ui.on_change_field.clone();
            let o = owner.clone();
            BohrSelect::new(format!("we-picker-{key}"), current, opts)
                .w_full()
                .open(open)
                .disabled(f.busy)
                .on_toggle(move |active, w, c| {
                    if let Some(cb) = &toggle {
                        cb(active.then(|| menu.clone()), w, c)
                    }
                })
                .on_select(move |v, w, c| {
                    if let Some(cb) = &cb {
                        cb(o.clone(), key.into(), v.to_string(), w, c)
                    }
                })
                .into_any_element()
        };
        let row = |label: &'static str, content: AnyElement| {
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(10.))
                .py(px(9.))
                .border_t_1()
                .border_color(p.card_border)
                .child(
                    div()
                        .w(px(110.))
                        .flex_shrink_0()
                        .text_size(px(13.))
                        .child(label),
                )
                .child(div().flex_1().min_w_0().child(content))
        };
        let coverage = |key: &'static str| -> AnyElement {
            let Some(x) = field(key) else {
                return div().into_any_element();
            };
            let cb = ui.on_change_field.clone();
            let o = owner.clone();
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    BohrSwitch::new(format!("we-picker-{key}"), x.value == "true")
                        .disabled(f.busy)
                        .on_toggle(move |v, w, c| {
                            if let Some(cb) = &cb {
                                cb(o.clone(), key.into(), v.to_string(), w, c)
                            }
                        }),
                )
                .child(div().text_size(px(12.)).child(x.label.clone()))
                .into_any_element()
        };
        let slot = |child: AnyElement| div().flex_1().min_w_0().child(child);
        let input = field("filter").map(|x| x.value.clone()).unwrap_or_default();
        let o = owner.clone();
        let cb = ui.on_change_field.clone();
        let filter = BohrInput::new("we-picker-filter", input)
            .w(px(110.))
            .placeholder(l(locale, "筛选…", "Filter…"))
            .on_change(move |v, w, c| {
                if let Some(cb) = &cb {
                    cb(o.clone(), "filter".into(), v, w, c)
                }
            });
        let slider = |key: &'static str| -> AnyElement {
            let Some(x) = field(key) else {
                return div().into_any_element();
            };
            let cb = ui.on_change_field.clone();
            let o = owner.clone();
            let v = x.value.parse::<f64>().unwrap_or(x.min);
            let mut body = div().flex().items_center().gap(px(5.));
            if key != "zoom" {
                body = body.child(div().text_size(px(11.)).child(x.label.clone()));
            }
            body.child(
                div()
                    .min_w_0()
                    .flex_1()
                    .on_children_prepainted(move |b, _, c| {
                        crate::audit::record(format!("we-picker-track-{key}"), b, c)
                    })
                    .child(
                        BohrSlider::new(format!("we-picker-{key}"), v, x.min, x.max)
                            .step(x.step)
                            .on_change(move |v, _, w, c| {
                                if let Some(cb) = &cb {
                                    cb(o.clone(), key.into(), v.round().to_string(), w, c)
                                }
                            }),
                    ),
            )
            .child(
                div()
                    .w(px(if key == "zoom" { 45. } else { 34. }))
                    .text_size(px(11.))
                    .child(format!("{}{}", v, x.unit)),
            )
            .into_any_element()
        };
        let mut footer = div()
            .flex()
            .gap(px(8.))
            .border_t_1()
            .border_color(p.card_border)
            .pt(px(9.));
        for (k, label, cmd) in [
            ("$submit", l(locale, "应用", "Apply").to_owned(), f.submit.clone()),
            (
                "pause",
                field("pause").map_or_else(|| l(locale, "暂停", "Pause").into(), |v| v.label.clone()),
                Some("we.appearance.pause".into()),
            ),
            (
                "interact",
                field("interact").map_or_else(|| l(locale, "交互", "Interact").into(), |v| v.label.clone()),
                field("interact").map(|f| f.command.clone()),
            ),
            ("stop", l(locale, "关闭", "Stop").into(), Some("we.appearance.stop".into())),
        ] {
            let Some(cmd) = cmd else { continue };
            let cb = ui.on_button_action.clone();
            let o = owner.clone();
            let button = BohrButton::new(
                SharedString::from(format!("we-picker-{}", k.trim_start_matches('$'))),
                label,
            )
            .w_full()
            .size(BohrButtonSize::Sm)
            .variant(if k == "$submit" {
                BohrButtonVariant::Primary
            } else {
                BohrButtonVariant::Secondary
            })
            .disabled(f.busy)
            .on_click(move |_, w, c| {
                if let Some(cb) = &cb {
                    cb(o.clone(), k.into(), cmd.clone(), w, c)
                }
            });
            footer = footer.child(slot(button.into_any_element()));
        }
        let props = f
            .fields
            .iter()
            .filter(|x| x.key.starts_with("wep.") || x.key.starts_with("wet."))
            .collect::<Vec<_>>();
        let has_props = !props.is_empty();
        let mut properties = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .py(px(10.))
            .border_t_1()
            .border_color(p.card_border);
        let cb = ui.on_button_action.clone();
        let o = owner.clone();
        properties = properties.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(l(locale, "壁纸属性", "Wallpaper properties")),
                )
                .child(
                    BohrButton::new("we-picker-resetProperties", l(locale, "恢复默认", "Reset to defaults"))
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Secondary)
                        .disabled(f.busy)
                        .on_click(move |_, w, c| {
                            if let Some(cb) = &cb {
                                cb(
                                    o.clone(),
                                    "resetProperties".into(),
                                    "we.appearance.resetProperties".into(),
                                    w,
                                    c,
                                )
                            }
                        }),
                ),
        );
        for x in props {
            if x.key.starts_with("wet.") {
                properties = properties.child(
                    div()
                        .py(px(2.))
                        .text_size(px(12.))
                        .text_color(p.fg_muted)
                        .child(x.value.clone()),
                );
                continue;
            }
            let key = x.key.clone();
            let o = owner.clone();
            let cb = ui.on_change_field.clone();
            let id = format!("we-picker-{}", x.key);
            let control = match x.kind {
                PluginFieldKind::Toggle => BohrSwitch::new(id.clone(), x.value == "true")
                    .disabled(f.busy)
                    .on_toggle(move |v, w, c| {
                        if let Some(cb) = &cb {
                            cb(o.clone(), key.clone(), v.to_string(), w, c)
                        }
                    })
                    .into_any_element(),
                PluginFieldKind::Range => {
                    let v = x.value.parse::<f64>().unwrap_or(x.min);
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(
                            div().flex_1().min_w_0().child(
                                BohrSlider::new(id.clone(), v, x.min, x.max)
                                    .step(x.step)
                                    .on_change(move |v, _, w, c| {
                                        if let Some(cb) = &cb {
                                            cb(o.clone(), key.clone(), v.to_string(), w, c)
                                        }
                                    }),
                            ),
                        )
                        .child(
                            div()
                                .w(px(48.))
                                .text_right()
                                .text_size(px(12.))
                                .child(format!("{v:.2}")),
                        )
                        .into_any_element()
                }
                PluginFieldKind::Select => {
                    let menu = format!("{}:{}", owner, x.key);
                    let open = f.open_select_key.as_deref() == Some(menu.as_str());
                    let toggle = ui.on_toggle_select.clone();
                    BohrSelect::new(
                        id.clone(),
                        x.value.clone(),
                        x.options
                            .iter()
                            .map(|o| SelectOption::new(o.value.clone(), o.label.clone()))
                            .collect(),
                    )
                    .w_full()
                    .open(open)
                    .disabled(f.busy)
                    .on_toggle(move |active, w, c| {
                        if let Some(cb) = &toggle {
                            cb(active.then(|| menu.clone()), w, c)
                        }
                    })
                    .on_select(move |v, w, c| {
                        if let Some(cb) = &cb {
                            cb(o.clone(), key.clone(), v.to_string(), w, c)
                        }
                    })
                    .into_any_element()
                }
                PluginFieldKind::Color => {
                    let color =
                        u32::from_str_radix(x.value.trim_start_matches('#'), 16).unwrap_or(0);
                    let menu = format!("{}:color:{}", owner, x.key);
                    let open = f.open_select_key.as_deref() == Some(menu.as_str());
                    let toggle = ui.on_toggle_select.clone();
                    let swatch = div()
                        .id(SharedString::from(format!("{id}-swatch")))
                        .w(px(42.))
                        .h(px(22.))
                        .rounded(px(3.))
                        .border_1()
                        .border_color(p.card_border)
                        .bg(rgb(color))
                        .cursor_pointer()
                        .on_click(move |_, w, c| {
                            if let Some(cb) = &toggle {
                                cb((!open).then(|| menu.clone()), w, c)
                            }
                        });
                    let mut body = div().flex().flex_col().gap(px(8.)).child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(swatch)
                            .child(
                                BohrInput::new(id.clone(), x.value.clone())
                                    .w(px(115.))
                                    .commit_on_blur()
                                    .on_submit(move |v, w, c| {
                                        if let Some(cb) = &cb {
                                            cb(o.clone(), key.clone(), v.to_string(), w, c)
                                        }
                                    }),
                            ),
                    );
                    if open {
                        for (idx, label) in ["R", "G", "B"].iter().enumerate() {
                            let shift = 16 - idx * 8;
                            let current = ((color >> shift) & 255) as f64;
                            let cb = ui.on_change_field.clone();
                            let owner = owner.clone();
                            let key = x.key.clone();
                            body = body.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(div().w(px(16.)).text_size(px(12.)).child(*label))
                                    .child(
                                        div().flex_1().min_w_0().child(
                                            BohrSlider::new(
                                                format!("{id}-{label}"),
                                                current,
                                                0.,
                                                255.,
                                            )
                                            .step(1.)
                                            .on_change(move |v, _, w, c| {
                                                let new = (color & !(255 << shift))
                                                    | ((v.round() as u32) << shift);
                                                if let Some(cb) = &cb {
                                                    cb(
                                                        owner.clone(),
                                                        key.clone(),
                                                        format!("#{new:06x}"),
                                                        w,
                                                        c,
                                                    )
                                                }
                                            }),
                                        ),
                                    ),
                            );
                        }
                    }
                    body.into_any_element()
                }
                _ => BohrInput::new(id.clone(), x.value.clone())
                    .w_full()
                    .on_change(move |v, w, c| {
                        if let Some(cb) = &cb {
                            cb(o.clone(), key.clone(), v.to_string(), w, c)
                        }
                    })
                    .into_any_element(),
            };
            properties = properties.child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .w(px(150.))
                            .flex_shrink_0()
                            .text_size(px(12.))
                            .child(x.label.clone()),
                    )
                    .child(div().flex_1().min_w_0().child(control)),
            );
        }
        let status = if f.feedback.is_empty() {
            f.notice.clone()
        } else {
            f.feedback.clone()
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .p(px(16.))
            .rounded(px(14.))
            .border_1()
            .border_color(p.card_border)
            .bg(p.card_bg)
            .child(
                div()
                    .pb(px(5.))
                    .flex()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(l(locale, "动态壁纸", "Live wallpaper")),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(p.fg_muted)
                                    .child(l(locale, "Wallpaper Engine · 自动静音", "Wallpaper Engine · Auto-mute")),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.fg_muted)
                            .child(status),
                    ),
            )
            .child(row(
                l(locale, "壁纸", "Wallpaper"),
                div()
                    .flex()
                    .gap(px(6.))
                    .child(filter)
                    .child(slot(select("wallpaper")))
                    .into_any_element(),
            ))
            .child(row(l(locale, "画质", "Quality"), select("quality")))
            .child(row(l(locale, "迷你播放器", "Mini player"), coverage("miniCover")))
            .child(row(l(locale, "播放页", "Now playing"), coverage("playbackBg")))
            .child(row(
                l(locale, "填充 / 暗化", "Fit / Dimming"),
                div()
                    .flex()
                    .gap(px(6.))
                    .child(slot(select("fit")))
                    .child(slot(select("scrim")))
                    .into_any_element(),
            ))
            .child(row(
                l(locale, "位置 X / Y / Z", "Position X / Y / Z"),
                div()
                    .flex()
                    .gap(px(8.))
                    .children(["offsetX", "offsetY", "offsetZ"].map(|k| slot(slider(k))))
                    .into_any_element(),
            ))
            .child(row(l(locale, "缩放", "Zoom"), slider("zoom")))
            .children(has_props.then_some(properties))
            .child(footer)
            .into_any_element()
    }
}
