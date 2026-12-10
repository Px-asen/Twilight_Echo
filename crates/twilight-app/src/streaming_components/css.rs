//! Component-local native CSS boxes. Every leaf retains its original HTML tag.
use gpui::{prelude::*, *};
use std::rc::Rc;
use twilight_theme::native_style::{ComputedStyle, Element as Semantic, Length as CssLength};
use twilight_ui::native_style_scope::{NativeStyleScope, current, scope};

pub(crate) const PAGE: &str = "data-v-te-streaming-page";
pub(crate) const HOME: &str = "data-v-te-provider-music-home";
pub(crate) const DETAIL: &str = "data-v-te-streaming-detail-stage";
pub(crate) const TOOLS: &str = "data-v-te-streaming-track-toolbar";
pub(crate) type Click = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub(crate) fn semantic(component: &str, tag: &str, classes: &[&str]) -> Semantic {
    Semantic::new(tag, classes).attribute(component, "")
}
pub(crate) fn surface<E: Element + Styled>(
    element: E,
    component: &str,
    tag: &str,
    classes: &[&str],
) -> NativeStyleScope<E> {
    node(element, semantic(component, tag, classes))
}
pub(crate) fn node<E: Element + Styled>(element: E, semantic: Semantic) -> NativeStyleScope<E> {
    let detail = semantic.attributes.contains_key(DETAIL);
    let key = format!(
        "streaming-box-{}",
        semantic
            .classes
            .first()
            .map(String::as_str)
            .unwrap_or(&semantic.tag)
    );
    scope(element, semantic)
        .generated_paint()
        .resolve_style(move |e, style, w, _| {
            let mut e = extra(e, style, w);
            // The detail stage uses real grid children. Keep the winning
            // responsive track list together with its generated grid display.
            if detail && e.style().display == Some(Display::Grid)
                && let Some(s) = style
                && let Some(columns) = s.properties.get("grid-template-columns")
            {
                let css = e.style().css_layout.get_or_insert_with(Default::default);
                css.properties.insert("grid-template-columns".into(), columns.clone());
                css.font_px = s.font_px;
                css.viewport = [w.viewport_size().width.as_f32(), w.viewport_size().height.as_f32()];
            }
            e
        })
        .observe_bounds(move |b, w, cx| {
            twilight_ui::audit::record(
                format!("window:{:?}:{key}", w.window_handle().window_id()),
                vec![b],
                cx,
            );
            twilight_ui::audit::record(key.clone(), vec![b], cx);
        })
}
pub(crate) fn text(
    component: &str,
    tag: &str,
    classes: &[&str],
    value: impl Into<SharedString>,
) -> NativeStyleScope<Div> {
    surface(div().min_w_0().child(value.into()), component, tag, classes)
}

pub(crate) fn length(v: &str, s: &ComputedStyle, w: &Window) -> Option<Length> {
    Some(match CssLength::parse(v)? {
        CssLength::Px(n) => px(n).into(),
        CssLength::Percent(n) => relative(n / 100.).into(),
        CssLength::Em(n) => px(n * s.font_px).into(),
        CssLength::Rem(n) => px(n * s.root_font_px).into(),
        CssLength::Vw(n) => px(n * w.viewport_size().width.as_f32() / 100.).into(),
        CssLength::Vh(n) => px(n * w.viewport_size().height.as_f32() / 100.).into(),
        CssLength::Auto => Length::Auto,
    })
}
pub(crate) fn extra<E: Styled>(mut e: E, s: Option<&ComputedStyle>, w: &Window) -> E {
    let Some(s) = s else { return e };
    let value = |key: &str| s.properties.get(key).map(String::as_str);
    for (i, key) in ["top", "right", "bottom", "left"].iter().enumerate() {
        if let Some(v) = value(key).and_then(|v| length(v, s, w)) {
            match i {
                0 => e.style().inset.top = Some(v),
                1 => e.style().inset.right = Some(v),
                2 => e.style().inset.bottom = Some(v),
                _ => e.style().inset.left = Some(v),
            }
        }
    }
    for (key, min, width) in [
        ("min-width", true, true),
        ("max-width", false, true),
        ("min-height", true, false),
        ("max-height", false, false),
    ] {
        if let Some(v) = value(key).and_then(|v| length(v, s, w)) {
            let size = if min {
                &mut e.style().min_size
            } else {
                &mut e.style().max_size
            };
            if width {
                size.width = Some(v)
            } else {
                size.height = Some(v)
            }
        }
    }
    e = match value("display") {
        Some("none") => e.hidden(),
        Some("flex" | "inline-flex") => e.flex(),
        _ => e,
    };
    e = match value("position") {
        Some("absolute" | "fixed") => e.absolute(),
        Some("relative") => e.relative(),
        _ => e,
    };
    e = match value("flex-direction") {
        Some("column") => e.flex_col(),
        Some("row") => e.flex_row(),
        _ => e,
    };
    e = match value("flex-wrap") {
        Some("wrap") => e.flex_wrap(),
        Some("nowrap") => e.flex_nowrap(),
        _ => e,
    };
    e = match value("align-items") {
        Some("center") => e.items_center(),
        Some("start" | "flex-start") => e.items_start(),
        Some("end" | "flex-end") => e.items_end(),
        Some("stretch") => e.items_stretch(),
        Some("baseline") => e.items_baseline(),
        _ => e,
    };
    e = match value("justify-content") {
        Some("center") => e.justify_center(),
        Some("space-between") => e.justify_between(),
        Some("start" | "flex-start") => e.justify_start(),
        Some("end" | "flex-end") => e.justify_end(),
        _ => e,
    };
    if let Some(v) = value("flex-grow").and_then(|v| v.parse::<f32>().ok()) {
        e = e.flex_grow(v)
    }
    if let Some(v) = value("flex-shrink").and_then(|v| v.parse::<f32>().ok()) {
        e = e.flex_shrink(v)
    }
    if let Some(v) = value("flex-basis").and_then(|v| length(v, s, w)) {
        e = e.flex_basis(v)
    }
    if let Some(v) = value("aspect-ratio").and_then(|v| v.parse::<f32>().ok()) {
        e = e.aspect_ratio(v)
    }
    if value("overflow") == Some("hidden") || value("overflow-x") == Some("hidden") {
        e = e.overflow_hidden()
    }
    if value("white-space") == Some("nowrap") {
        e = e.whitespace_nowrap()
    }
    e = match value("text-align") {
        Some("center") => e.text_center(),
        Some("right" | "end") => e.text_right(),
        Some("left" | "start") => e.text_left(),
        _ => e,
    };
    if value("text-overflow") == Some("ellipsis") {
        e = e.truncate()
    }
    if value("text-decoration-line").is_some_and(|v| v.contains("underline")) {
        e = e.underline()
    }
    if let Some(v) = value("font-family").filter(|v| *v != "inherit") {
        let family = v
            .split(',')
            .next()
            .unwrap_or(v)
            .trim()
            .trim_matches(['\'', '"']);
        if !family.is_empty() {
            e = e.font_family(family.to_owned())
        }
    }
    if let Some(v) = value("box-shadow") {
        e = e.shadow(twilight_ui::parse_css_shadows(v))
    }
    e
}

/// A real button and an inert Workshop specimen use the same semantic renderer.
pub(crate) fn control(
    element: Stateful<Div>,
    semantic: Semantic,
    action: Option<Click>,
) -> NativeStyleScope<Stateful<Div>> {
    control_with_focus(element, semantic, action, None)
}

pub(crate) fn control_with_focus(
    element: Stateful<Div>,
    mut semantic: Semantic,
    action: Option<Click>,
    focus_handle: Option<FocusHandle>,
) -> NativeStyleScope<Stateful<Div>> {
    let disabled = semantic.state.disabled;
    if disabled {
        semantic.attributes.insert("disabled".into(), String::new());
    }
    let inert = action.is_none();
    let key = gpui::Element::id(&element)
        .expect("streaming control ID")
        .to_string();
    let audit = key.clone();
    node(element, semantic)
        .prepare(move |mut e, s, w, cx| {
            let hover = w.use_keyed_state(format!("streaming-hover-{key}"), cx, |_, _| false);
            let active = w.use_keyed_state(format!("streaming-active-{key}"), cx, |_, _| false);
            let focus = focus_handle.clone().unwrap_or_else(|| w
                .use_keyed_state(format!("streaming-focus-{key}"), cx, |_, cx| {
                    cx.focus_handle()
                })
                .read(cx)
                .clone());
            s.state.hover = !inert && *hover.read(cx);
            s.state.active = !inert && !disabled && *active.read(cx);
            s.state.focus = !inert && !disabled && focus.is_focused(w);
            s.state.focus_visible = s.state.focus && w.last_input_was_keyboard();
            if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
                let audit=cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
                audit.values.insert(format!("window:{:?}:streaming-state-{key}",w.window_handle().window_id()),
                    serde_json::json!({"hover":s.state.hover,"active":s.state.active,"focus":s.state.focus,"focusVisible":s.state.focus_visible,"disabled":disabled}).to_string());
            }
            e = e
                .track_focus(&focus.clone().tab_stop(!inert && !disabled))
                .tab_stop(!inert && !disabled)
                .aria_disabled(disabled)
                .child(outline());
            if inert {
                return e;
            }
            let down = active.clone();
            let up = active.clone();
            let out = active.clone();
            let kd = active.clone();
            let ku = active;
            e = e
                .on_hover(move |v, w, cx| {
                    hover.update(cx, |s, _| *s = *v);
                    w.refresh();
                })
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    if !disabled {
                        down.update(cx, |s, _| *s = true);
                        w.refresh();
                    }
                })
                .on_mouse_up(MouseButton::Left, move |_, w, cx| {
                    up.update(cx, |s, _| *s = false);
                    w.refresh();
                })
                .on_mouse_up_out(MouseButton::Left, move |_, w, cx| {
                    out.update(cx, |s, _| *s = false);
                    w.refresh();
                })
                .on_key_down(move |event, w, cx| {
                    if !disabled && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        kd.update(cx, |s, _| *s = true);
                        w.refresh();
                    }
                })
                .on_key_up(move |_, w, cx| {
                    ku.update(cx, |s, _| *s = false);
                    w.refresh();
                });
            if let Some(action) = action {
                e = e.on_click(move |event, w, cx| {
                    if !disabled {
                        action(event, w, cx)
                    }
                })
            }
            e
        })
        .observe_bounds(move |b, w, cx| {
            twilight_ui::audit::record(
                format!("window:{:?}:{audit}", w.window_handle().window_id()),
                vec![b],
                cx,
            );
            twilight_ui::audit::record(audit.clone(), vec![b], cx);
        })
}
fn outline() -> impl IntoElement {
    canvas(
        |_, w, cx| {
            let s = current(w, cx)?.current_style();
            if s.properties
                .get("outline-style")
                .is_none_or(|v| v != "solid")
            {
                return None;
            }
            let number = |key: &str| {
                s.properties
                    .get(key)
                    .and_then(|v| v.trim_end_matches("px").parse::<f32>().ok())
            };
            let width = number("outline-width").unwrap_or(0.);
            if width <= 0. {
                return None;
            }
            let ink = s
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
        |b, s, w, _| {
            if let Some((width, offset, radius, ink)) = s {
                let spread = px(width + offset);
                w.paint_quad(quad(
                    Bounds::new(
                        b.origin - point(spread, spread),
                        b.size + size(spread * 2., spread * 2.),
                    ),
                    px(radius + width + offset),
                    transparent_black(),
                    px(width),
                    ink,
                    Default::default(),
                ));
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

#[derive(IntoElement)]
struct Glyph(String, bool);
impl RenderOnce for Glyph {
    fn render(self, w: &mut Window, _: &mut App) -> impl IntoElement {
        let style = w.text_style();
        let size = style.font_size.to_pixels(w.rem_size());
        if self.1 {
            return twilight_ui::icons::ThemeIcon::new(twilight_theme::ThemeIconSlot::PlaybackPlay)
                .size(size)
                .color(style.color)
                .into_any_element();
        }
        twilight_ui::icons::prime_icon(
            &self.0,
            size,
            style.color,
        ).into_any_element()
    }
}
pub(crate) fn icon(component: &str, name: &str, classes: &[&str]) -> NativeStyleScope<Div> {
    let playback_play = name == "play" && classes.contains(&"playback-icon");
    let pi = format!("pi-{name}");
    let mut names = if playback_play { vec![] } else { vec!["pi", &pi] };
    names.extend_from_slice(classes);
    surface(
        div()
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .child(Glyph(name.to_owned(), playback_play)),
        component,
        if playback_play { "svg" } else { "i" },
        &names,
    )
}

#[derive(IntoElement)]
pub(crate) struct Cover {
    pub component: &'static str,
    pub source: Option<String>,
    pub classes: Vec<&'static str>,
    pub dark: bool,
}
pub(super) fn default_cover(dark: bool) -> std::sync::Arc<Image> {
    use std::sync::{Arc,OnceLock};
    static DARK: OnceLock<Arc<Image>> = OnceLock::new();
    static LIGHT: OnceLock<Arc<Image>> = OnceLock::new();
    let (cache, webp):(_, &[u8])=if dark {(&DARK,include_bytes!("../../../../src/renderer/src/assets/images/default-track-cover-dark.webp"))}
        else {(&LIGHT,include_bytes!("../../../../src/renderer/src/assets/images/default-track-cover-light.webp"))};
    cache.get_or_init(||Arc::new(Image::from_bytes(ImageFormat::Webp,webp.to_vec()))).clone()
}
#[derive(IntoElement)] pub(crate) struct Thumbnail(Cover,f32,String);
impl RenderOnce for Thumbnail { fn render(self,w:&mut Window,cx:&mut App)->impl IntoElement {self.0.render_image(w,cx,Some((self.1,self.2)))} }
impl RenderOnce for Cover {fn render(self,w:&mut Window,cx:&mut App)->impl IntoElement {self.render_image(w,cx,None)}}
impl Cover {
    pub(crate) fn thumbnail(self,radius:f32,key:String)->Thumbnail{Thumbnail(self,radius,key)}
    fn render_image(self, w: &mut Window, cx: &mut App, thumbnail:Option<(f32,String)>) -> AnyElement {
        let fallback=default_cover(self.dark);
        let mut classes = self.classes;
        let source = if let Some(source) = self.source.filter(|s| !s.is_empty()) {
            twilight_ui::resolve_image_source(&source)
        } else {
            classes.push("default-track-cover");
            ImageSource::Image(fallback.clone())
        };
        #[cfg(target_os = "windows")]
        if (thumbnail.is_some() || classes.contains(&"stage-cover") || classes.contains(&"row-cover")) && twilight_ui::cover_sampling::cover_mipmap_enabled(w) {
            return stage_cover(source, ImageSource::Image(fallback), self.component, &classes, thumbnail, w, cx);
        }
        surface(
            img(source)
                .size_full()
                .object_fit(ObjectFit::Cover)
                .with_fallback(move || {
                    img(fallback.clone())
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .into_any_element()
                }),
            self.component,
            "img",
            &classes,
        )
        .into_any_element()
    }
}

#[cfg(target_os = "windows")]
fn stage_cover(
    source: ImageSource,
    fallback: ImageSource,
    component: &'static str,
    classes: &[&'static str],
    thumbnail: Option<(f32,String)>,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    use std::{cell::Cell, sync::Arc};
    use twilight_gpu_fx::cover_mipmap::{CoverMipmapCache, CoverMipmapSurface, CoverSampling};
    use twilight_ui::cover_sampling::{CoverAnimation, cover_raster_bounds};

    let fallback_radius=thumbnail.as_ref().map_or(0.,|v|v.0);
    let state_key=if thumbnail.is_some(){"streaming-thumbnail"}else if classes.contains(&"stage-cover") {"streaming-stage-cover"} else {"streaming-row-cover"};
    let state = w.use_keyed_state(state_key, cx, |_, _| {
        (CoverMipmapCache::default(), CoverAnimation::default())
    });
    let cache = state.read(cx).0.clone();
    let corners = Rc::new(Cell::new(Corners::<Pixels>::default()));
    let paint_corners = corners.clone();
    let image = canvas(
        move |bounds, w, cx| {
            let image = match source.use_data(None, w, cx)? {
                Ok(image) => image,
                Err(_) => fallback.use_data(None, w, cx)?.ok()?,
            };
            if image.frame_count() == 0 {
                return None;
            }
            let frame = state.update(cx, |(_, clock), cx| clock.frame(&image, w, cx));
            Some((cover_raster_bounds(bounds, w.scale_factor(), false), image, frame))
        },
        move |_, prepared, w, cx| {
            let Some((clip, image, frame)) = prepared else { return };
            if let Some((_,id))=&thumbnail && cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(){twilight_ui::audit::record(id.clone(),vec![clip],cx);}
            let fit = ObjectFit::Cover.get_bounds(clip, image.size(frame));
            let physical = |bounds: Bounds<Pixels>| {
                let b = bounds.scale(w.scale_factor());
                [b.origin.x.0, b.origin.y.0, b.size.width.0, b.size.height.0]
            };
            w.paint_custom_surface(
                clip,
                paint_corners.get(),
                Arc::new(CoverMipmapSurface {
                    cache,
                    image,
                    frame,
                    source_bounds: physical(clip),
                    image_bounds: physical(fit),
                    opacity: w.element_opacity(),
                    sampling: CoverSampling::Raster,
                }),
            );
        },
    )
    .size_full();
    surface(image, component, "img", classes)
        .resolve_style(move |mut image, style, w, _| {
            let radius = |value: Option<AbsoluteLength>| {
                value.map_or(px(fallback_radius), |value| value.to_pixels(w.rem_size()))
            };
            let r = &image.style().corner_radii;
            corners.set(Corners {
                top_left: radius(r.top_left),
                top_right: radius(r.top_right),
                bottom_right: radius(r.bottom_right),
                bottom_left: radius(r.bottom_left),
            });
            extra(image, style, w)
        })
        .into_any_element()
}
