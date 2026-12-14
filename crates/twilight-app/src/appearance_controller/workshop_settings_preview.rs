//! The advanced editor embeds an inert settings specimen. Experience mode routes ordinary
//! GPUI input to its own hidden window, never the player's preferences or audio engine.
use super::*;
use twilight_ui::controls::{
    BohrButton, BohrButtonSize, BohrButtonVariant, BohrInput, BohrSelect, BohrSlider, SelectOption,
};
use twilight_ui::native_style_scope::NativeStyleElement as _;
pub(super) struct Controls {
    pub checked: bool,
    text: Option<String>,
    value: f64,
    menu: bool,
}
impl Default for Controls {
    fn default() -> Self {
        Self {
            checked: true,
            text: None,
            value: 65.,
            menu: false,
        }
    }
}
impl Render for Controls {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use twilight_ui::l;
        let locale = twilight_ui::ActiveLocaleState::current(cx);
        let text = self.text.clone().unwrap_or_else(|| l(locale, "我的主题", "My theme").into());
        let theme = ActiveThemeState::for_window(w, cx).unwrap();
        let ink = theme.palette.fg;
        let card = theme.palette.card_bg;
        let primary = theme.palette.primary;
        let e = cx.entity();
        let edit = e.clone();
        let check = e.clone();
        let slide = e.clone();
        let select = e.clone();
        let controls = div()
            .w_full()
            .text_color(ink)
            .css_scope("div", &["settings-section"])
            .child(
                div()
                    .text_size(px(21.))
                    .font_weight(FontWeight::BOLD)
                    .child(l(locale, "外观与控件预览", "Appearance and controls")),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .text_size(px(14.))
                    .child(l(locale, "输入框", "Text field"))
                    .child(div().w(px(198.)).child(
                        BohrInput::new("workshop-demo-text", text).on_change(
                            move |v, _, cx| {
                                edit.update(cx, |s, cx| {
                                    s.text = Some(v);
                                    cx.notify();
                                })
                            },
                        ),
                    ))
                    .child(l(locale, "开关", "Switch"))
                    .child(
                        div()
                            .id("workshop-demo-check")
                            .relative()
                            .size(px(14.))
                            .rounded(px(2.))
                            .border_1()
                            .border_color(ink)
                            .bg(if self.checked { primary } else { card })
                            .text_color(rgb(0xffffff))
                            .line_height(px(13.))
                            .text_size(px(12.))
                            .child(if self.checked { "✓" } else { "" })
                            .on_click(move |_, _, cx| {
                                check.update(cx, |s, cx| {
                                    s.checked = !s.checked;
                                    cx.notify();
                                })
                            })
                            .child(
                                canvas(
                                    |b, _, cx| {
                                        twilight_ui::audit::record(
                                            "workshop-demo-check".into(),
                                            vec![b],
                                            cx,
                                        )
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .inset_0()
                                .size_full(),
                            ),
                    )
                    .child(l(locale, "滑块", "Slider"))
                    .child(
                        div().w(px(126.)).child(
                            BohrSlider::new("workshop-demo-slider", self.value, 0., 100.)
                                .step(1.)
                                .on_change(move |v, _, _, cx| {
                                    slide.update(cx, |s, cx| {
                                        s.value = v;
                                        cx.notify();
                                    })
                                }),
                        ),
                    )
                    .child(
                        BohrButton::new("workshop-demo-primary", l(locale, "主要按钮", "Primary"))
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Primary),
                    )
                    .child(
                        BohrButton::new("workshop-demo-ordinary", l(locale, "普通按钮", "Default"))
                            .size(BohrButtonSize::Sm),
                    )
                    .child(
                        BohrButton::new("workshop-demo-disabled", l(locale, "禁用按钮", "Disabled"))
                            .size(BohrButtonSize::Sm)
                            .disabled(true),
                    )
                    .child(
                        BohrSelect::new(
                            "workshop-demo-select",
                            "menu",
                            vec![SelectOption::new("menu", l(locale, "下拉菜单", "Dropdown"))],
                        )
                        .open(self.menu)
                        .on_toggle(move |v, _, cx| {
                            select.update(cx, |s, cx| {
                                s.menu = v;
                                cx.notify();
                            })
                        }),
                    ),
            );
        div()
            .relative()
            .top(px(40.))
            .size_full()
            .pl(px(24.))
            .child(controls)
            .css_scope("section", &["settings-preview-page", "settings-page"])
    }
}
fn input(state: &Entity<NativePreview>, event: PlatformInput, w: &mut Window, cx: &mut App) {
    let Some(hidden) = state.read(cx).hidden else {
        return;
    };
    let old_marks = cx
        .try_global::<twilight_ui::audit::NativeUiAudit>()
        .map(|a| a.elements.clone());
    if hidden
        .update(cx, |scene, _, cx| {
            scene.preview_layer = Some(ShellPreviewLayer::All);
            cx.notify();
        })
        .is_err()
    {
        return;
    }
    let result = cx.update_window(hidden.into(), |_, win, cx| {
        win.refresh();
        win.draw(cx).clear(cx);
        if let PlatformInput::MouseDown(ev) = &event {
            win.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: ev.position,
                    ..Default::default()
                }),
                cx,
            );
        }
        win.dispatch_event(event, cx);
        win.refresh();
        win.draw(cx).clear(cx);
        win.render_to_image().ok().map(|i| (i, win.scale_factor()))
    });
    if let Some(old) = old_marks {
        cx.update_global::<twilight_ui::audit::NativeUiAudit, _>(|a, _| a.elements = old);
    }
    let Some((image, scale)) = result.ok().flatten() else {
        return;
    };
    let im = if (scale - 1.).abs() > 0.01 {
        image::imageops::resize(
            &image,
            (image.width() as f32 / scale).round() as u32,
            (image.height() as f32 / scale).round() as u32,
            image::imageops::FilterType::Lanczos3,
        )
    } else {
        image
    };
    state.update(cx, |s, _| {
        s.full = Arc::from(vec![PreviewPlane {
            width: im.width(),
            height: im.height(),
            pixels: Arc::from(im.into_raw()),
            depth: 0.,
            opacity: 1.,
        }]);
        s.revision = s.revision.wrapping_add(1);
    });
    w.refresh();
}
pub(super) fn interaction(
    e: &Entity<NativePreview>,
    m: &AppearanceWorkspaceModel,
    camera: PreviewCamera,
    scale: f32,
    stage: [f32; 2],
    source: [f32; 2],
    cx: &mut App,
) -> Option<AnyElement> {
    if m.active_tab != AppearanceWorkspaceTab::Workshop
        || m.workshop.active_surface != WorkshopSurface::Settings
        || m.workshop_canvas_editing
        || m.camera.exploded_3d
    {
        return None;
    }
    let center = [stage[0] / 2., stage[1] / 2.];
    let top = camera.project([-source[0] / 2., -source[1] / 2.], 0., scale, center);
    let z = scale * camera.zoom;
    let source_bounds = e.read(cx).stage.clone();
    let pos = move |p: Point<Pixels>| {
        let b = *source_bounds.borrow();
        point(
            px(((p.x - b.origin.x).as_f32() - top[0]) / z),
            px(((p.y - b.origin.y).as_f32() - top[1]) / z),
        )
    };
    let focus = e.read(cx).editor_focus.clone();
    let handle = focus.clone();
    let down = e.clone();
    let up = e.clone();
    let moved = e.clone();
    let exited = e.clone();
    let typing = e.clone();
    let value = e.read(cx).settings_controls.read(cx).checked;
    let e_bounds = e.read(cx).settings_check;
    let button_bounds = e.read(cx).settings_button;
    let p1 = pos.clone();
    let p2 = pos.clone();
    Some(
        div()
            .id("workshop-experience-port")
            .absolute()
            .left(px(top[0]))
            .top(px(top[1]))
            .w(px(source[0] * z))
            .h(px(source[1] * z))
            .track_focus(&focus)
            .occlude()
            .on_mouse_down(MouseButton::Left, move |ev, w, cx| {
                w.focus(&handle, cx);
                let mut ev = ev.clone();
                ev.position = p1(ev.position);
                input(&down, PlatformInput::MouseDown(ev), w, cx);
                cx.stop_propagation();
            })
            .on_mouse_up(MouseButton::Left, move |ev, w, cx| {
                let mut ev = ev.clone();
                ev.position = p2(ev.position);
                input(&up, PlatformInput::MouseUp(ev), w, cx);
                cx.stop_propagation();
            })
            .on_mouse_move(move |ev, w, cx| {
                let mut ev = ev.clone();
                ev.position = pos(ev.position);
                input(&moved, PlatformInput::MouseMove(ev), w, cx);
                cx.stop_propagation();
            })
            .on_hover(move |inside, w, cx| {
                if !inside {
                    input(&exited, PlatformInput::MouseMove(MouseMoveEvent {
                        position: point(px(-1.), px(-1.)),
                        ..Default::default()
                    }), w, cx);
                }
            })
            .on_key_down(move |ev, w, cx| {
                if ev.keystroke.key != "escape" {
                    input(&typing, PlatformInput::KeyDown(ev.clone()), w, cx);
                    cx.stop_propagation();
                }
            })
            .child(
                canvas(
                    move |b, _, cx| {
                        if let Some(r) = e_bounds {
                            let projected = Bounds::new(
                                point(b.origin.x + px(r[0] * z), b.origin.y + px(r[1] * z)),
                                size(px(r[2] * z), px(r[3] * z)),
                            );
                            twilight_ui::audit::record(
                                "workshop-experience-check".into(),
                                vec![projected],
                                cx,
                            );
                        }
                        if let Some(r) = button_bounds {
                            twilight_ui::audit::record(
                                "workshop-experience-button".into(),
                                vec![Bounds::new(
                                    point(b.origin.x + px(r[0] * z), b.origin.y + px(r[1] * z)),
                                    size(px(r[2] * z), px(r[3] * z)),
                                )],
                                cx,
                            );
                        }
                        if let Some(a) = cx.try_global::<twilight_ui::audit::NativeUiAudit>() {
                            let _ = a;
                            cx.update_global::<twilight_ui::audit::NativeUiAudit, _>(|a, _| {
                                a.elements.insert(
                                    "workshop-experience-value".into(),
                                    vec![[if value { 1. } else { 0. }, 0., 0., 0.]],
                                );
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
            .into_any_element(),
    )
}
