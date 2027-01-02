//! TitleBar's original component ancestry, live states, and generated paint nodes.
use gpui::{prelude::*, *};
use twilight_theme::native_style::{
    Element as SemanticElement, Length as CssLength, PseudoElement,
};
use twilight_ui::native_style_scope::{NativeStyleScope, current, scope};

pub(super) const COMPONENT: &str = "data-v-te-title-bar";
pub(super) const DOCK: &str = "data-v-te-page-dock";

/// The built-in titlebar uses the same generated boxes as Workshop themes. A
/// local document supplies the component baseline when no authored CSS exists.
#[derive(IntoElement)]
pub(super) struct Root {
    pub element: Stateful<Div>,
    pub classes: Vec<&'static str>,
    pub theme: Option<twilight_ui::ActiveThemeState>,
}
impl RenderOnce for Root {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut root = surface(self.element, "div", &self.classes);
        if self.classes.contains(&"title-bar-liquid") {
            // The lens has already lifted or darkened the wallpaper. Its buttons
            // need the foreground for that lens, not the raw wallpaper sample.
            let dark = self.theme.as_ref().is_some_and(|t| {
                t.tone == twilight_theme::ThemeTone::Dark || t.liquid_glass.over_light
            });
            root = root.prepare(move |el, node, _, _| {
                node.inline.insert("--te-lg-context-label".into(), if dark { "#ffffff" } else { "#171719" }.into());
                el
            });
        }
        if current(w, cx).is_some() {
            return root;
        }
        let theme = self
            .theme
            .or_else(|| twilight_ui::ActiveThemeState::for_window(w, cx).cloned())
            .unwrap_or_default();
        static BASELINE: std::sync::OnceLock<
            std::sync::Arc<twilight_theme::native_style::NativeStylesheet>,
        > = std::sync::OnceLock::new();
        let sheet = BASELINE
            .get_or_init(|| {
                std::sync::Arc::new(
                    twilight_theme::native_style::NativeStylesheet::shell_baseline()
                        .expect("titlebar component CSS"),
                )
            })
            .clone();
        let mut attributes = theme.runtime.data_attributes.clone();
        attributes.insert(
            "data-theme".into(),
            if theme.tone == twilight_theme::ThemeTone::Dark {
                "dark"
            } else {
                "pureWhite"
            }
            .into(),
        );
        let mut document = twilight_ui::native_style_scope::StyleContext::document(
            sheet,
            theme.runtime.css_variables.clone(),
            &attributes,
        );
        let immersive = self.classes.contains(&"title-bar-immersive");
        // These built-in icons inherit the button's animated ink from GPUI.
        // Reinjecting every sample into CSS invalidates the icon and both
        // feedback pseudo-elements for the entire transition.
        if !self.classes.contains(&"title-bar-liquid")
            && cx.try_global::<twilight_ui::native_style_scope::NativeStyleAudit>().is_none()
            && cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_none()
        {
            document = document.with_native_color_inheritance();
        }
        root.document(document.reuse_component_styles(immersive, w, cx))
    }
}
pub(super) fn semantic(tag: &str, classes: &[&str]) -> SemanticElement {
    SemanticElement::new(tag, classes).attribute(COMPONENT, "")
}
pub(super) fn surface<E: Element + Styled>(
    element: E,
    tag: &str,
    classes: &[&str],
) -> NativeStyleScope<E> {
    surface_with_ink(element, tag, classes, None)
}
pub(super) fn surface_with_ink<E: Element + Styled>(
    element: E,
    tag: &str,
    classes: &[&str],
    light: Option<bool>,
) -> NativeStyleScope<E> {
    let name = format!("titlebar-box-{}", classes.first().copied().unwrap_or(tag));
    let mut node = semantic(tag, classes);
    if let Some(light) = light {
        // Only inline custom properties enter the inherited var() table.
        node = node.inline("--te-shell-control-text", if light { "#ffffff" } else { "#151925" });
    }
    scope(element, node)
        .resolve_style(|element, style, w, _| extra(element, style, w))
        .observe_bounds(move |bounds, w, cx| {
            twilight_ui::audit::record(
                format!("window:{:?}:{name}", w.window_handle().window_id()),
                vec![bounds],
                cx,
            );
            twilight_ui::audit::record(name.clone(), vec![bounds], cx)
        })
}
pub(super) fn dock<E: Element + Styled>(
    element: E,
    tag: &str,
    classes: &[&str],
) -> NativeStyleScope<E> {
    scope(element, semantic(tag, classes).attribute(DOCK, ""))
        .resolve_style(|element, style, w, _| extra(element, style, w))
        .observe_bounds({let audit=format!("titlebar-dock-{}",classes.first().copied().unwrap_or(tag));move|bounds,_,cx|twilight_ui::audit::record(audit.clone(),vec![bounds],cx)})
}

#[derive(IntoElement)]
pub(super) struct PageDock(pub Stateful<Div>);
impl RenderOnce for PageDock {
    fn render(mut self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let node = semantic("div", &["page-dock", "no-drag"]).attribute(DOCK, "");
        let computed = current(w, cx).map(|context| {
            context.with_viewport(w.viewport_size().width.as_f32(), w.viewport_size().height.as_f32()).compute_shared(node)
        });
        let mut outer = div().flex().items_center().min_w_0().flex_shrink(1.);
        outer.style().margin = self.0.style().margin.clone();
        if let Some(style) = &computed {
            for (index, key) in ["margin-top", "margin-right", "margin-bottom", "margin-left"].iter().enumerate() {
                if let Some(value) = style.properties.get(*key).and_then(|v| length(v, style, w)) {
                    match index {
                        0 => outer.style().margin.top = Some(value),
                        1 => outer.style().margin.right = Some(value),
                        2 => outer.style().margin.bottom = Some(value),
                        _ => outer.style().margin.left = Some(value),
                    }
                }
            }
            if style.properties.get("display").is_some_and(|v| v == "none") {
                outer = outer.hidden();
            }
        }
        // Keep CSS ancestry on the inner toolbar. Taffy's intrinsic flex size
        // subtracts margins from max-width; the transparent layout parent keeps
        // those margins outside the source's 440px limit without disabling shrink.
        outer.child(dock(self.0, "div", &["page-dock", "no-drag"])
            .resolve_style(|element, style, w, _| extra(element, style, w).m_0()))
    }
}

#[derive(IntoElement)]
pub(super) struct DockActions(pub Stateful<Div>);
impl RenderOnce for DockActions {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let scroll = w
            .use_keyed_state("titlebar-dock-scroll", cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let overflowing = w.use_keyed_state("titlebar-dock-overflow", cx, |_, _| false);
        let has_overflow = *overflowing.read(cx);
        let measure = scroll.clone();
        // base.css restores Chromium's 10px horizontal scrollbar even though
        // PageDock declares scrollbar-width:none. Reserve only the bottom edge;
        // GPUI scrollbar_width would also consume the right edge.
        let row = self
            .0
            .track_scroll(&scroll)
            .scrollbar_width(px(0.))
            .pb(px(if has_overflow { 10. } else { 0. }))
            .child(canvas(move |_, w, cx| {
                let next = measure.max_offset().x > px(0.01);
                if next != *overflowing.read(cx) {
                    overflowing.update(cx, |value, _| *value = next);
                    w.request_layout_retry();
                }
            }, |_, _, _, _| {}).absolute().size_0());
        dock(row, "div", &["page-dock-actions"])
    }
}

fn length(
    value: &str,
    style: &twilight_theme::native_style::ComputedStyle,
    w: &Window,
) -> Option<gpui::Length> {
    Some(match CssLength::parse(value)? {
        CssLength::Px(v) => px(v).into(),
        CssLength::Percent(v) => relative(v / 100.).into(),
        CssLength::Em(v) => px(v * style.font_px).into(),
        CssLength::Rem(v) => px(v * style.root_font_px).into(),
        CssLength::Vw(v) => px(v * w.viewport_size().width.as_f32() / 100.).into(),
        CssLength::Vh(v) => px(v * w.viewport_size().height.as_f32() / 100.).into(),
        CssLength::Auto => gpui::Length::Auto,
    })
}
fn extra<E: Styled>(
    mut element: E,
    style: Option<&twilight_theme::native_style::ComputedStyle>,
    w: &Window,
) -> E {
    let Some(style) = style else { return element };
    for (index, key) in ["top", "right", "bottom", "left"].iter().enumerate() {
        if let Some(value) = style
            .authored_property(key)
            .and_then(|v| length(v, style, w))
        {
            match index {
                0 => element.style().inset.top = Some(value),
                1 => element.style().inset.right = Some(value),
                2 => element.style().inset.bottom = Some(value),
                _ => element.style().inset.left = Some(value),
            }
        }
    }
    for (key, is_min, is_width) in [
        ("min-width", true, true),
        ("max-width", false, true),
        ("min-height", true, false),
        ("max-height", false, false),
    ] {
        if let Some(value) = style
            .authored_property(key)
            .and_then(|v| length(v, style, w))
        {
            let target = if is_min {
                &mut element.style().min_size
            } else {
                &mut element.style().max_size
            };
            if is_width {
                target.width = Some(value)
            } else {
                target.height = Some(value)
            }
        }
    }
    if style.authored_property("display") == Some("none") {
        element = element.hidden();
    }
    element
}

pub(super) fn control(
    element: Stateful<Div>,
    node: SemanticElement,
) -> NativeStyleScope<Stateful<Div>> {
    control_with_scale(element, node, None)
}
pub(super) fn window_control(element: Stateful<Div>, node: SemanticElement) -> AnyElement {
    let scale = std::rc::Rc::new(std::cell::Cell::new(1.));
    super::motion::Scaled {
        child: control_with_scale(element, node, Some(scale.clone())).into_any_element(),
        scale,
    }
    .into_any_element()
}
fn control_with_scale(
    element: Stateful<Div>,
    node: SemanticElement,
    scale: Option<std::rc::Rc<std::cell::Cell<f32>>>,
) -> NativeStyleScope<Stateful<Div>> {
    let disabled = node.state.disabled;
    let bounds = std::rc::Rc::new(std::cell::Cell::new(Bounds::<Pixels>::default()));
    let down_bounds = bounds.clone();
    let audit_id = gpui::Element::id(&element)
        .expect("titlebar control ID")
        .to_string();
    let motion_id = audit_id.clone();
    scope(element,node.clone()).generated_paint().prepare(move|element,semantic,w,cx|{
        let id=gpui::Element::id(&element).expect("titlebar control ID");
        let hover=w.use_keyed_state(format!("titlebar-hover-{id}"),cx,|_,_|false);
        let active=w.use_keyed_state(format!("titlebar-active-{id}"),cx,|_,_|false);
        let press=w.use_keyed_state(format!("titlebar-press-origin-{id}"),cx,|_,_|None::<[f32;2]>);
        if let Some([x,y])=*press.read(cx){semantic.inline.insert("--te-lg-press-x".into(),format!("{x}px"));semantic.inline.insert("--te-lg-press-y".into(),format!("{y}px"));}
        let focus=w.use_keyed_state(format!("titlebar-focus-{id}"),cx,|_,cx|cx.focus_handle()).read(cx).clone();
        semantic.state.hover=*hover.read(cx);semantic.state.active=*active.read(cx);
        semantic.state.focus=!disabled&&focus.is_focused(w);semantic.state.focus_visible=semantic.state.focus&&w.last_input_was_keyboard();
        if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(){
            let value=serde_json::json!({"hover":semantic.state.hover,"active":semantic.state.active,"focus":semantic.state.focus,"focusVisible":semantic.state.focus_visible,"disabled":semantic.state.disabled}).to_string();
            let values=&mut cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values;
            values.insert(format!("window:{:?}:titlebar-state-{id}",w.window_handle().window_id()),value.clone());
            values.insert(format!("titlebar-state-{id}"),value);
        }
        let down=active.clone();let up=active.clone();let outside=active.clone();let keydown=active.clone();let keyup=active;
        element.track_focus(&focus.clone().tab_stop(!disabled)).tab_stop(!disabled).aria_disabled(disabled).child(outline_layer())
            .on_hover(move|value,w,cx|{hover.update(cx,|state,cx|{if *state!=*value{*state=*value;cx.notify();}});w.refresh();})
            .on_mouse_down(MouseButton::Left,move|event,w,cx|{if !disabled{down.update(cx,|s,_|*s=true);let offset=event.position-down_bounds.get().origin;press.update(cx,|s,_|*s=Some([offset.x.as_f32(),offset.y.as_f32()]));w.refresh();}})
            .on_mouse_up(MouseButton::Left,move|_,w,cx|{up.update(cx,|s,_|*s=false);w.refresh();})
            .on_mouse_up_out(MouseButton::Left,move|_,w,cx|{outside.update(cx,|s,_|*s=false);w.refresh();})
            .on_key_down(move|e,w,cx|{if !disabled&&matches!(e.keystroke.key.as_str(),"enter"|"space"){keydown.update(cx,|s,_|*s=true);w.refresh();}})
            .on_key_up(move|_,w,cx|{keyup.update(cx,|s,_|*s=false);w.refresh();})
    }).resolve_style(move|element,style,w,cx|{
        if let Some(scale)=scale.as_ref(){scale.set(super::motion::resolve_scale(style,&motion_id,w,cx));}
        super::motion::resolve(extra(element,style,w),style,&motion_id,w,cx)
    }).inherit_presented_color()
        .observe_bounds(move|box_,w,cx|{bounds.set(box_);twilight_ui::audit::record(format!("window:{:?}:{audit_id}",w.window_handle().window_id()),vec![box_],cx);twilight_ui::audit::record(audit_id.clone(),vec![box_],cx);})
}

#[derive(IntoElement)]
pub(super) struct Generated(pub PseudoElement, pub String);
impl RenderOnce for Generated {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let Some(context) = current(w, cx) else {
            return div().into_any_element();
        };
        let node = SemanticElement::pseudo(self.0);
        let computed = context.compute_shared(node.clone());
        if let Some(audit) = cx.try_global::<twilight_ui::native_style_scope::NativeStyleAudit>() {
            let key = format!("titlebar-pseudo-{}-{:?}", self.1, self.0);
            audit.record_shared(w, key, computed.clone());
        }
        if computed
            .properties
            .get("content")
            .is_none_or(|v| matches!(v.as_str(), "none" | "normal"))
            || computed
                .properties
                .get("display")
                .is_some_and(|v| v == "none")
        {
            return div().into_any_element();
        }
        let mut element = div().flex_shrink_0().when(
            computed
                .properties
                .get("position")
                .is_some_and(|v| v == "absolute"),
            |d| d.absolute(),
        );
        for (index, key) in ["top", "right", "bottom", "left"].iter().enumerate() {
            if let Some(value) = computed
                .properties
                .get(*key)
                .and_then(|v| length(v, &computed, w))
            {
                match index {
                    0 => element.style().inset.top = Some(value),
                    1 => element.style().inset.right = Some(value),
                    2 => element.style().inset.bottom = Some(value),
                    _ => element.style().inset.left = Some(value),
                }
            }
        }
        let motion_id = format!("{}-{:?}", self.1, self.0);
        scope(element.child(outline_layer()), node)
            .generated_paint()
            .resolve_style(move |element, style, w, cx| {
                super::motion::resolve(element, style, &motion_id, w, cx)
            })
            .into_any_element()
    }
}

fn outline_layer() -> impl IntoElement {
    canvas(
        |_, w, cx| {
            let style = current(w, cx)?.current_style_shared();
            if style
                .properties
                .get("outline-style")
                .is_none_or(|s| s != "solid")
            {
                return None;
            }
            let number = |name: &str| {
                style
                    .properties
                    .get(name)
                    .and_then(|v| v.trim_end_matches("px").parse::<f32>().ok())
            };
            let width = number("outline-width").unwrap_or(0.);
            if width <= 0. {
                return None;
            }
            let ink = style
                .properties
                .get("outline-color")
                .and_then(|v| twilight_ui::parse_css_color(v))
                .unwrap_or(w.text_style().color);
            Some((
                width,
                number("outline-offset").unwrap_or(0.),
                number("border-top-left-radius").unwrap_or(0.),
                ink,
            ))
        },
        |bounds, outline, w, _| {
            if let Some((width, offset, radius, color)) = outline {
                let outer = bounds.dilate(px(width + offset));
                w.paint_quad(quad(
                    outer,
                    px((radius + width + offset).max(0.))
                        .min(outer.size.width / 2.)
                        .min(outer.size.height / 2.),
                    Hsla::transparent_black(),
                    px(width),
                    color,
                    BorderStyle::default(),
                ));
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

#[derive(IntoElement)]
pub(super) struct Icon(pub twilight_theme::ThemeIconSlot, pub f32);
impl RenderOnce for Icon {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let node = semantic("span", &["theme-icon", "title-bar-icon"])
            .attribute("data-v-te-title-bar-icon", "")
            // Match the native .flex() baseline used by layout below.
            .baseline("display", "flex");
        let style = current(w, cx).map(|c| c.compute_shared(node.clone()));
        let side = style
            .as_ref()
            .and_then(|s| s.properties.get("width"))
            .and_then(|v| v.trim_end_matches("px").parse::<f32>().ok())
            .unwrap_or(self.1);
        scope(
            div()
                .size(px(side))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(InheritedIcon(self.0, side)),
            node,
        )
    }
}
#[derive(IntoElement)]
struct InheritedIcon(twilight_theme::ThemeIconSlot, f32);
impl RenderOnce for InheritedIcon {
    fn render(self, w: &mut Window, _: &mut App) -> impl IntoElement {
        twilight_ui::ThemeIcon::new(self.0)
            .size(px(self.1))
            .color(w.text_style().color)
    }
}
#[derive(IntoElement)]
pub(super) struct WindowIcon(pub &'static [u8]);
impl RenderOnce for WindowIcon {
    fn render(self, w: &mut Window, _: &mut App) -> impl IntoElement {
        surface(
            svg()
                .data(self.0)
                .size(px(16.))
                .flex_shrink_0()
                .text_color(w.text_style().color),
            "svg",
            &["window-control-icon"],
        )
    }
}

#[derive(IntoElement)]
pub(super) struct PluginIcon;
impl RenderOnce for PluginIcon {
    fn render(self, w: &mut Window, _: &mut App) -> impl IntoElement {
        surface(
            svg().data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 3.2c.5 2.5 1.5 4 3.4 4.7-1.9.8-2.9 2.3-3.4 4.7-.5-2.4-1.5-3.9-3.4-4.7 1.9-.7 2.9-2.2 3.4-4.7ZM18.4 12.6c.3 1.6 1 2.6 2.3 3.1-1.3.6-2 1.6-2.3 3.2-.3-1.6-1-2.6-2.3-3.2 1.3-.5 2-1.5 2.3-3.1ZM6.4 14.2c.4 1.9 1.2 3 2.7 3.6-1.5.7-2.3 1.7-2.7 3.6-.4-1.9-1.2-3-2.7-3.6 1.5-.6 2.3-1.7 2.7-3.6Z"/></svg>"# as &'static [u8]).size(px(18.)).flex_shrink_0().text_color(w.text_style().color),
            "svg", &["plugin-titlebar-icon"],
        )
    }
}
