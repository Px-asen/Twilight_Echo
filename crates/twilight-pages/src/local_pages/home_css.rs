//! Original LocalDashboard semantics over the actual native boxes.
use gpui::{
    App, Div, Element as GpuiElement, FocusHandle, Stateful, Styled, Window, prelude::*, px,
};
use twilight_theme::native_style::Element;
use twilight_ui::native_style_scope::{NativeStyleScope, scope};
#[path = "home_control_motion.rs"]
mod motion;
use std::{cell::{Cell, RefCell}, rc::Rc};

pub(super) const COMPONENT: &str = "data-v-te-local-dashboard";
pub(super) fn semantic(tag: &str, classes: &[&str]) -> Element {
    Element::new(tag, classes).attribute(COMPONENT, "")
}
pub(super) fn surface<E: GpuiElement + Styled>(
    element: E,
    tag: &str,
    classes: &[&str],
) -> NativeStyleScope<E> {
    scope(element, semantic(tag, classes))
}
pub(super) fn home() -> Element {
    semantic("div", &["home", "dashboard-wrapper"])
}
/// The GPU lighting is an inner layer of the rounded empty-state surface.
pub(super) fn parent_radius<E: GpuiElement + Styled>(element: E) -> NativeStyleScope<E> {
    scope(element, semantic("div", &["empty-orbs"])).prepare(|element, _, window, cx| {
        let Some(parent) = twilight_ui::native_style_scope::current(window, cx) else {
            return element;
        };
        let style = parent.current_style();
        let patch = twilight_theme::native_style::StylePatch {
            radii: style.patch.radii,
            ..Default::default()
        };
        twilight_ui::native_style_paint::apply(
            element,
            &patch,
            twilight_ui::native_style_paint::StyleMetrics {
                viewport: [
                    window.viewport_size().width.as_f32(),
                    window.viewport_size().height.as_f32(),
                ],
                font_px: style.font_px,
                root_font_px: style.root_font_px,
                current_color: window.text_style().color,
            },
        )
    })
}
pub(super) fn inner() -> Element {
    semantic("main", &["home-inner"])
        .baseline("container-name", "dashboard")
        .baseline("container-type", "inline-size")
        .baseline("font-size", "14px")
}
pub(super) fn masked<E: GpuiElement + Styled>(
    element: E,
    tag: &str,
    class: &str,
    enabled: bool,
) -> NativeStyleScope<E> {
    let mut classes = vec![class];
    if enabled {
        classes.push("appearance-reference-masked");
    }
    surface(element, tag, &classes)
}

pub(super) fn control(
    element: Stateful<Div>,
    classes: &[&str],
    focus: FocusHandle,
) -> impl IntoElement {
    control_defaults(element, classes, focus, None, 0., true)
}
pub(super) fn control_defaults(
    element: Stateful<Div>,
    classes: &[&str],
    focus: FocusHandle,
    hover_background: Option<gpui::Hsla>,
    hover_y: f32,
    animate: bool,
) -> impl IntoElement {
    let primary = classes.contains(&"transport-play");
    let transport = classes.contains(&"transport-button");
    let empty = classes.contains(&"empty-cta");
    let default_radius = if classes.contains(&"transport-button") && !primary { 14. } else { 999. };
    let id = GpuiElement::id(&element).expect("home control ID").to_string();
    let paint_id = id.clone();
    let audit_id = id.clone();
    let pose = Rc::new(Cell::new(motion::Pose::default()));
    let sampled_pose = pose.clone();
    let shared = Rc::new(RefCell::new(None::<gpui::Entity<motion::Motion>>));
    let prepared = shared.clone();
    let child = scope(element, semantic("button", classes))
        .prepare(move |element, node, window, cx| {
            let state = window.use_keyed_state(format!("home-css-motion-{id}"), cx, |_, _| motion::Motion::default());
            *prepared.borrow_mut() = Some(state.clone());
            node.state.hover = state.read(cx).hovered;
            node.state.active = state.read(cx).pressed;
            node.state.focus = focus.is_focused(window);
            node.state.focus_visible = node.state.focus && window.last_input_was_keyboard();
            if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
                let audit = cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
                audit.values.insert(format!("home-control-{}", node.classes.join(".")),
                    serde_json::json!({"hovered":node.state.hover,"active":node.state.active,"focused":node.state.focus,"focusVisible":node.state.focus_visible,"handle":format!("{focus:?}")}).to_string());
            }
            let focused = node.state.focus_visible;
            let color = twilight_ui::ActiveThemeState::for_window(window,cx).map(|theme|theme.tokens.color("color.primary.500")).unwrap_or_else(||gpui::rgb(0x3b82f6).into());
            let hover=state.clone(); let down=state.clone(); let up=state.clone(); let outside=state;
            element.track_focus(&focus.clone().tab_stop(true))
                .when(node.state.hover, |d| if let Some(color)=hover_background { d.bg(color) } else { d })
                .when(node.state.active,|d|d.opacity(0.8))
                .child(gpui::canvas(move |_,window,cx| {
                    let radius=twilight_ui::native_style_scope::current(window,cx).and_then(|context|context.current_style().properties.get("border-top-left-radius").and_then(|v|twilight_theme::native_style::Length::parse(v))).and_then(|r|match r{twilight_theme::native_style::Length::Px(n)=>Some(n),_=>None}).unwrap_or(default_radius);
                    (focused,radius)
                }, move |bounds,(focused,radius),window,_| {
                    if focused {
                        let offset=if primary{3.}else{4.};
                        let outline=bounds.dilate(px(offset+2.));
                        let radius=(radius+offset+2.).min(outline.size.width.as_f32().min(outline.size.height.as_f32())*0.5);
                        window.paint_quad(gpui::quad(outline,px(radius),gpui::Hsla::transparent_black(),px(2.),color,gpui::BorderStyle::default()));
                    }
                }).absolute().inset_0().size_full())
                .on_hover(move |value, w, cx| {
                hover.update(cx, |v, cx| {
                    if v.hovered != *value {
                        v.hovered = *value;
                        cx.notify();
                    }
                });
                w.refresh();
            })
            .on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| {down.update(cx,|s,_|s.pressed=true);w.refresh();})
            .on_mouse_up(gpui::MouseButton::Left, move |_, w, cx| {up.update(cx,|s,_|s.pressed=false);w.refresh();})
            .on_mouse_up_out(gpui::MouseButton::Left, move |_, w, cx| {outside.update(cx,|s,_|s.pressed=false);w.refresh();})
        })
        .resolve_style(move |mut element, css, w, cx| {
            let state=shared.borrow().clone().expect("prepared motion");
            let keyboard=w.last_input_was_keyboard();
            let hovered=state.read(cx).hovered;
            let pressed=state.read(cx).pressed && !keyboard;
            let variable=|name:&str|css.and_then(|s|s.variables.get(name)).map(|s|s.trim().trim_matches('/').trim_matches('*').trim());
            let scale=variable("--te-motion-press-scale").and_then(|s|s.parse::<f32>().ok()).unwrap_or(0.97);
            let seconds=variable("--te-motion-hover").and_then(|s|s.strip_suffix("ms").and_then(|v|v.parse::<f32>().ok()).map(|n|n/1000.).or_else(||s.strip_suffix('s').and_then(|v|v.parse().ok()))).unwrap_or(0.16);
            let mut target=motion::Pose {scale:if pressed&&(transport||empty){scale}else{1.}, y:if hovered&&!pressed{hover_y}else{0.}};
            // The current-track transport has no hover transform; its more specific
            // source selector also wins over :active while the pointer stays inside.
            if transport && hover_y==0. && hovered {target=motion::Pose::default();}
            let animate=animate&&!cx.reduce_motion();
            if !animate {target=motion::Pose::default();}
            let bg=element.style().background.as_ref().and_then(|f|f.color()).and_then(|b|b.as_solid());
            let ink=element.style().text.color.unwrap_or_else(||w.text_style().color);
            let border=element.style().border_color.unwrap_or_else(gpui::Hsla::transparent_black);
            let curve=variable("--te-ease-soft").map(twilight_ui::theme_cx::parse_css_easing).unwrap_or(twilight_ui::theme_cx::CubicBezier{x1:0.22,y1:1.,x2:0.36,y2:1.});
            let (pose,colors,moving)=state.update(cx,|s,_|s.sample(target,[bg.unwrap_or_else(gpui::Hsla::transparent_black),ink,border],seconds,curve,animate));
            sampled_pose.set(pose);
            if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
                let audit=cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
                audit.values.insert(format!("home-control-motion-{audit_id}"),serde_json::json!({"scale":pose.scale,"y":pose.y,"moving":moving,"hovered":hovered,"pressed":pressed,"background":colors[0],"color":colors[1]}).to_string());
            }
            if moving {w.request_animation_frame();}
            if bg.is_some() {element=element.bg(colors[0]);}
            element=element.text_color(colors[1]).border_color(colors[2]);
            element
        }).inherit_presented_color().into_any_element();
    motion::Control {child, pose, id:paint_id}
}

#[derive(IntoElement)]
pub(super) struct InheritedIcon {
    pub slot: twilight_theme::ThemeIconSlot,
    pub side: f32,
}
impl RenderOnce for InheritedIcon {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        twilight_ui::ThemeIcon::new(self.slot)
            .size(px(self.side))
            .color(window.text_style().color)
    }
}

#[derive(IntoElement)]
pub(super) struct InheritedGlyph {
    pub name: &'static str,
    pub side: f32,
}
impl RenderOnce for InheritedGlyph {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        twilight_ui::ui_svg_icon(
            twilight_ui::phosphor_glyph_svg(self.name, twilight_theme::ThemeIconFamily::Outline)
                .expect("home glyph"),
            px(self.side),
            window.text_style().color,
        )
    }
}
