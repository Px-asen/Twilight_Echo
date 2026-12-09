//! LocalDashboard recently added: library query playback, responsive art and native motion.
use super::*;
use crate::home_text::TrackedText;
use crate::local_pages::home_shelves_css as css;
use gpui::{
    App, Bounds, BoxShadow, Element, ElementId, FocusHandle, GlobalElementId, Image, ImageFormat,
    ImageSource, InspectorElementId, LayoutId, Pixels, Role, canvas, quad, size,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::LazyLock,
    time::Instant,
};
use twilight_ui::theme_cx::CubicBezier;

struct Tween {
    from: f32,
    target: f32,
    started: Instant,
}
impl Tween {
    fn new() -> Self {
        Self {
            from: 0.,
            target: 0.,
            started: Instant::now(),
        }
    }
    fn value(
        &mut self,
        target: f32,
        duration: f32,
        curve: CubicBezier,
        animate: bool,
    ) -> (f32, bool) {
        if !animate {
            self.from = target;
            self.target = target;
            return (target, false);
        }
        let t = (self.started.elapsed().as_secs_f32() / duration).min(1.);
        let current = self.from + (self.target - self.from) * sample_curve(curve, t);
        let changed = target != self.target;
        if changed {
            self.from = current;
            self.target = target;
            self.started = Instant::now();
        }
        (current, changed || (t < 1. && self.from != self.target))
    }
}
fn sample_curve(curve: CubicBezier, t: f32) -> f32 {
    if curve.y1 <= 1. && curve.y2 <= 1. {
        return curve.sample(t);
    }
    // The source spring deliberately overshoots; the shared color easing clamps Y.
    if t <= 0. {
        return 0.;
    }
    if t >= 1. {
        return 1.;
    }
    let bezier = |u: f32, a: f32, b: f32| {
        3. * (1. - u) * (1. - u) * u * a + 3. * (1. - u) * u * u * b + u * u * u
    };
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..18 {
        let mid = (lo + hi) * 0.5;
        if bezier(mid, curve.x1, curve.x2) < t {
            lo = mid
        } else {
            hi = mid
        }
    }
    bezier((lo + hi) * 0.5, curve.y1, curve.y2)
}
struct Motion {
    focus: FocusHandle,
    hovered: bool,
    pressed: bool,
    lift: Tween,
    zoom: Tween,
    reveal: Tween,
    fade: Tween,
    animation: twilight_ui::cover_sampling::CoverAnimation,
    mipmap: twilight_gpu_fx::cover_mipmap::CoverMipmapCache,
}
/// Preserve the logical layout origin until the image raster policy decides how
/// to round it. Canvas normally receives already snapped layout coordinates.
struct ContinuousCanvas {
    child: AnyElement,
    bounds: Rc<Cell<Bounds<Pixels>>>,
}
impl Element for ContinuousCanvas {
    type RequestLayoutState = LayoutId;
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, LayoutId) {
        let id = self.child.request_layout(w, cx);
        (id, id)
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        id: &mut LayoutId,
        w: &mut Window,
        cx: &mut App,
    ) {
        self.bounds.set(w.unsnapped_layout_bounds(*id));
        self.child.prepaint(w, cx);
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut LayoutId,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(w, cx);
    }
}
fn ease() -> CubicBezier {
    CubicBezier {
        x1: 0.25,
        y1: 0.1,
        x2: 0.25,
        y2: 1.,
    }
}
fn soft() -> CubicBezier {
    CubicBezier {
        x1: 0.22,
        y1: 1.,
        x2: 0.36,
        y2: 1.,
    }
}
fn spring() -> CubicBezier {
    CubicBezier {
        x1: 0.22,
        y1: 1.14,
        x2: 0.36,
        y2: 1.,
    }
}

fn fallback(dark: bool) -> ImageSource {
    static LIGHT: LazyLock<Arc<Image>> = LazyLock::new(|| {
        Arc::new(Image::from_bytes(
            ImageFormat::Webp,
            include_bytes!(
                "../../../../src/renderer/src/assets/images/default-track-cover-light.webp"
            )
            .to_vec(),
        ))
    });
    static DARK: LazyLock<Arc<Image>> = LazyLock::new(|| {
        Arc::new(Image::from_bytes(
            ImageFormat::Webp,
            include_bytes!(
                "../../../../src/renderer/src/assets/images/default-track-cover-dark.webp"
            )
            .to_vec(),
        ))
    });
    ImageSource::Image(if dark { DARK.clone() } else { LIGHT.clone() })
}
fn marker(id: String) -> impl IntoElement {
    canvas(
        move |b, _, cx| twilight_ui::audit::record(id.clone(), vec![b], cx),
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .size_full()
}

pub(super) fn render(
    view: &LocalPagesView,
    h: &HomeRenderCtx<'_>,
    width: f32,
    motion: bool,
    w: &mut Window,
    cx: &mut Context<LocalPagesView>,
) -> AnyElement {
    let theme =
        ActiveThemeState::for_window(w, cx).unwrap_or_else(|| cx.global::<ActiveThemeState>());
    let body = theme
        .tokens
        .length("typography.bodySize", h.viewport_width)
        .as_f32()
        / 14.;
    let radius = theme
        .tokens
        .length("library.coverRadius", h.viewport_width)
        .as_f32();
    let display = theme.tokens.fonts("typography.display").first().cloned();
    let small = width <= 520.;
    let compact = theme.runtime.modes.library.as_ref().and_then(|m| m.density)
        == Some(twilight_theme::modes::ThemeLibraryDensity::Compact);
    let (gap_x, gap_y, min_width) = if compact {
        (14., 18., 0.)
    } else if small {
        (12., 16., 104.)
    } else if width <= 720. {
        (20., 24., 136.)
    } else {
        (20., 24., 158.)
    };
    let columns = if compact {
        if h.viewport_width <= 760. {
            2
        } else if h.viewport_width <= 1180. {
            4
        } else {
            7
        }
    } else {
        ((width + gap_x) / (min_width + gap_x)).floor().max(1.) as usize
    };
    let side = (width - gap_x * (columns - 1) as f32) / columns as f32;
    let ink = h.home_ink;
    let muted = h.home_muted;
    let accent = h.home_accent;
    let background = h.home_soft;
    let shadow_base = if h.dark {
        gpui::black().opacity(0.30)
    } else {
        rgb(0x0f172a).opacity(0.09).into()
    };
    let shadow_strong = if h.dark {
        gpui::black().opacity(0.44)
    } else {
        rgb(0x0f172a).opacity(0.16).into()
    };
    let heading_size = if small { 18. } else { 21. } * body;
    let all = h.act_songs.clone();
    let mut grid = div()
        .w_full()
        .grid()
        .grid_cols(columns as u16)
        .gap_x(px(gap_x))
        .gap_y(px(gap_y));
    let tracks: Vec<_> = if h.m.added_tracks.is_empty() {
        h.m.tracks.iter().rev().take(6).collect()
    } else {
        h.m.added_tracks.iter().take(6).collect()
    };
    let sampling = w.use_keyed_state("home-recent-mipmap-enabled", cx, |w, _| {
        twilight_ui::cover_sampling::cover_mipmap_enabled(w)
    });
    let use_mipmap = *sampling.read(cx);
    for (i, track) in tracks.into_iter().enumerate() {
        let id = format!("home-recent-{i}");
        let state = w.use_keyed_state(format!("{id}-motion-{}", track.id), cx, |_, cx| Motion {
            focus: cx.focus_handle().tab_stop(true),
            hovered: false,
            pressed: false,
            animation: Default::default(),
            mipmap: Default::default(),
            lift: Tween::new(),
            zoom: Tween::new(),
            reveal: Tween::new(),
            fade: Tween::new(),
        });
        let focus = state.read(cx).focus.clone();
        let keyboard = focus.is_focused(w) && w.last_input_was_keyboard();
        let touch = w.last_input_was_touch();
        let hovered = state.read(cx).hovered && !touch && !w.last_input_was_keyboard();
        let pressed = state.read(cx).pressed && !keyboard;
        let animate = motion && !cx.reduce_motion();
        let (lift, zoom, reveal, fade, moving) = state.update(cx, |s, _| {
            let (a, am) = s
                .lift
                .value(if hovered { 1. } else { 0. }, 0.160, soft(), animate);
            let (b, bm) = s
                .zoom
                .value(if hovered { 1. } else { 0. }, 0.200, soft(), animate);
            let target = if hovered || keyboard || touch { 1. } else { 0. };
            let (c, cm) = s
                .reveal
                .value(target, 0.160, spring(), animate && !keyboard && !touch);
            let (d, dm) = s
                .fade
                .value(target, 0.160, ease(), animate && !keyboard && !touch);
            (a, b, c, d, am || bm || cm || dm)
        });
        if moving {
            w.request_animation_frame();
        }
        let offset = if animate { -2. * lift } else { 0. };
        let shrink = if animate && pressed { 0.98 } else { 1. };
        let inset = side * (1. - shrink) * 0.5;
        let art = w.use_keyed_state(format!("{id}-art"), cx, |_, _| {
            (String::new(), None::<ImageSource>)
        });
        let url = track.cover_url.clone().unwrap_or_default();
        if art.read(cx).0 != url {
            art.update(cx, |s, _| {
                *s = (
                    url.clone(),
                    (!url.is_empty()).then(|| resolve_image_source(&url)),
                )
            });
        }
        let src = art.read(cx).1.clone();
        let default = fallback(h.dark);
        let cover_audit = format!("{id}-cover");
        let painted_cover_audit = cover_audit.clone();
        let title = track.title.clone();
        let track_id = track.id.clone();
        let audit_focus = focus.clone();
        let animation = state.clone();
        let mipmap = state.read(cx).mipmap.clone();
        let logical_bounds = Rc::new(Cell::new(Bounds::default()));
        let capture_bounds = logical_bounds.clone();
        let cover_css = Rc::new(RefCell::new(
            None::<twilight_theme::native_style::ComputedStyle>,
        ));
        let painted_css = cover_css.clone();
        let image_css = Rc::new(RefCell::new(
            None::<twilight_theme::native_style::ComputedStyle>,
        ));
        let painted_image_css = image_css.clone();
        let image=canvas(move|snapped_bounds,w,cx| {
            let bounds=if use_mipmap {capture_bounds.get()} else {snapped_bounds};
            let content_size=bounds.size.map(|v|v*shrink);
            let bounds=Bounds::new(bounds.center()-(content_size/2.).into(),content_size);
            let data=src.as_ref().and_then(|s|s.use_data(None,w,cx)).and_then(Result::ok).or_else(||default.use_data(None,w,cx).and_then(Result::ok))
                .map(|data|if use_mipmap {data} else {twilight_ui::cover_sampling::cover_sample(data,side*1.03,w,cx)});
            let frame=data.as_ref().map_or(0,|image|animation.update(cx,|s,cx|s.animation.frame(image,w,cx)));
            twilight_ui::audit::record(cover_audit.clone(),vec![bounds],cx);
            if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
                let audit=cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
                audit.values.insert(cover_audit.clone(),serde_json::json!({"track":track_id,"title":title,"loaded":data.is_some(),"sampleWidth":data.as_ref().map(|d|d.size(0).width.0),"mipmap":use_mipmap,"focused":audit_focus.is_focused(w),"hovered":hovered,"lift":lift,"zoom":zoom,"reveal":reveal,"offset":offset,"pressed":pressed,"columns":columns,"radius":radius}).to_string());
            }
            (bounds,data,frame)
        },move|_,(bounds,data,frame),w,cx| {
            let style=painted_css.borrow();
            let style=style.as_ref();
            let authored=|name|style.and_then(|s|s.authored_property(name));
            let pose=authored("transform").and_then(|value|css::transform(value,style.unwrap().font_px,w)).unwrap_or(css::Pose{scale:1.,x:0.,y:offset});
            let painted_size=bounds.size.map(|value|value*pose.scale);
            let painted_bounds=Bounds::new(bounds.center()+point(px(pose.x),px(pose.y))-(painted_size/2.).into(),painted_size);
            twilight_ui::audit::record(painted_cover_audit.clone(),vec![painted_bounds],cx);
            let radius=authored("border-top-left-radius").and_then(|v|css::pixels(v,style.unwrap().font_px,w)).unwrap_or(radius);
            let image_style=painted_image_css.borrow();
            let authored_zoom=image_style.as_ref().and_then(|s|s.authored_property("transform").and_then(|v|css::transform(v,s.font_px,w))).map(|p|p.scale);
            let image_scale=authored_zoom.unwrap_or(1.+if animate {0.03*zoom} else {0.});
            let a:gpui::Rgba=shadow_base.into();let b:gpui::Rgba=shadow_strong.into();
            let shadow=gpui::Rgba{r:a.r,g:a.g,b:a.b,a:a.a+(b.a-a.a)*lift};
            // CSS blur radius is twice Gaussian sigma; GPUI's shader takes sigma.
            if authored("box-shadow").is_none() { w.paint_css_outset_shadows(bounds,px(radius).into(),&[BoxShadow {color:shadow.into(),offset:point(px(0.),px(14.+6.*lift)),blur_radius:px(15.+6.*lift),spread_radius:px(0.),inset:false}]); }
            if authored("background-color").is_none() && authored("background-image").is_none() { w.paint_quad(quad(bounds,px(radius),background,px(0.),gpui::transparent_black(),Default::default())); }
            if let Some(data)=data {
                let dimensions=data.size(frame);
                let raster=if use_mipmap {twilight_ui::cover_sampling::cover_raster_bounds(bounds,w.scale_factor(),animate && zoom>0.)} else {bounds};
                let fit=image_style.as_ref().and_then(|s|s.authored_property("object-fit")).unwrap_or("cover");
                let image_bounds=css::image_bounds(raster,dimensions,fit,image_scale);
                if use_mipmap {
                    let clip=twilight_ui::cover_sampling::cover_raster_bounds(bounds,w.scale_factor(),false);
                    let physical=image_bounds.scale(w.scale_factor());let source=clip.scale(w.scale_factor());
                    w.paint_custom_surface(clip,px(radius).into(),Arc::new(twilight_gpu_fx::cover_mipmap::CoverMipmapSurface {
                        cache:mipmap.clone(),image:data,frame,source_bounds:[source.origin.x.0,source.origin.y.0,source.size.width.0,source.size.height.0],
                        sampling:Default::default(),
                        image_bounds:[physical.origin.x.0,physical.origin.y.0,physical.size.width.0,physical.size.height.0],opacity:w.element_opacity(),
                    }));
                } else {
                    let _=w.paint_image_subpixel(bounds,image_bounds,px(radius).into(),data,frame,false);
                }
            }
        }).absolute().inset_0().size_full();
        let image = ContinuousCanvas {
            child: image.into_any_element(),
            bounds: logical_bounds,
        };
        let image = css::capture(
            div().absolute().inset_0().size_full().child(image),
            "img",
            &[],
            image_css,
        );
        let format = track
            .format_badge
            .split('·')
            .next()
            .unwrap_or("")
            .trim()
            .to_uppercase();
        let badge = css::named(
            div()
                .absolute()
                .left(px(inset + 10. * shrink))
                .top(px(inset + 10. * shrink))
                .rounded_full()
                .px(px(9. * shrink))
                .py(px(3. * shrink))
                .text_size(px(10. * body * shrink))
                .line_height(px(16.5 * body * shrink))
                .font_weight(FontWeight(800.))
                .text_color(rgb(0x111827))
                .bg(rgba(0xffffffe0))
                .child(
                    TrackedText::new(format!("{id}-format"), format.clone())
                        .tracking(px(0.8 * body * shrink))
                        .css_tracking(),
                ),
            "span",
            &["fresh-format"],
            format!("{id}-fresh-format"),
        ).baseline_backdrop_filter("blur(8px)");
        let play_side = if small { 30. } else { 36. };
        let play_scale = if animate { 0.9 + 0.1 * reveal } else { 1. };
        let play_size = play_side * play_scale * shrink;
        let play_shift = if animate { 6. * (1. - reveal) } else { 0. };
        let play = css::named(
            div()
                .absolute()
                .right(px(
                    inset + (10. + play_side * (1. - play_scale) * 0.5) * shrink
                ))
                .bottom(px(inset
                    + (10. + play_side * (1. - play_scale) * 0.5 - play_shift)
                        * shrink))
                .size(px(play_size))
                .rounded_full()
                .bg(rgba(0xffffffeb))
                .opacity(fade)
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(0x111827))
                .shadow(vec![BoxShadow {
                    color: shadow_strong,
                    offset: point(px(0.), px(10.)),
                    blur_radius: px(11.),
                    spread_radius: px(0.),
                    inset: false,
                }])
                .child(css::PlaybackIcon {
                    side: (if small { 11. } else { 12. }) * body * play_scale * shrink,
                }),
            "span",
            &["fresh-play"],
            format!("{id}-fresh-play"),
        );
        let cover = css::layer(
            div()
                .when(use_mipmap, |mut d| {
                    d.style().preserve_fractional_size = Some(true);
                    d
                })
                .relative()
                .w_full()
                .aspect_square()
                .flex_shrink_0()
                .child(image)
                .when(!format.is_empty(), |d| d.child(badge))
                .child(play),
            css::semantic("span", &["fresh-cover"]),
            css::Pose {
                scale: 1.,
                x: 0.,
                y: offset,
            },
            cover_css,
        )
        .into_any_element();
        let action = LocalPagesAction::HomeShelfQueue {
            album: None,
            track: Some(track.id.clone()),
            revision: h.m.home_shelves.library_revision,
        };
        let bus = h.act_play.clone();
        let hover_state = state.clone();
        let down = state.clone();
        let up = state.clone();
        let up_out = state;
        let outline = focus.clone();
        let css_focus = focus.clone();
        let audit = id.clone();
        let card = div()
            .when(use_mipmap, |mut d| {
                d.style().preserve_fractional_size = Some(true);
                d
            })
            .relative()
            .min_w_0()
            .w_full()
            .flex()
            .flex_col()
            .cursor_pointer()
            .child(cover)
            .child(css::text_masked(
                div()
                    .when(use_mipmap, |mut d| {
                        d.style().preserve_fractional_size = Some(true);
                        d
                    })
                    .relative()
                    .mt(px(if small { 8. } else { 10. }))
                    .w_full()
                    .text_size(px((if small { 12. } else { 13. }) * body))
                    .h(px((if small { 16.8 } else { 18.2 }) * body))
                    .flex_shrink_0()
                    .line_height(px((if small { 16.8 } else { 18.2 }) * body))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ink)
                    .text_ellipsis()
                    .child(
                        TrackedText::new(format!("{id}-title-text"), track.title.clone())
                            .css_tracking()
                            .fractional_line_height(),
                    )
                    .child(marker(format!("{id}-name"))),
                "span",
                &["fresh-name"],
                Some(format!("{id}-fresh-name")),
                view.appearance_preview,
            ))
            .child(css::text_masked(
                div()
                    .when(use_mipmap, |mut d| {
                        d.style().preserve_fractional_size = Some(true);
                        d
                    })
                    .relative()
                    .mt(px(2.))
                    .w_full()
                    .text_size(px((if small { 11. } else { 12. }) * body))
                    .h(px((if small { 16.5 } else { 18. }) * body))
                    .flex_shrink_0()
                    .line_height(px((if small { 16.5 } else { 18. }) * body))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted)
                    .text_ellipsis()
                    .child(
                        TrackedText::new(
                            format!("{id}-artist-text"),
                            if track.artist.is_empty() {
                                l(h.locale, "未知艺术家", "Unknown Artist").to_owned()
                            } else {
                                track.artist.clone()
                            },
                        )
                        .css_tracking()
                        .fractional_line_height(),
                    )
                    .child(marker(format!("{id}-artist"))),
                "span",
                &["fresh-artist"],
                Some(format!("{id}-fresh-artist")),
                view.appearance_preview,
            ))
            .child(view.home_track_marker(&track.id))
            .child(
                canvas(
                    move |b, _, cx| {
                        twilight_ui::audit::record(audit.clone(), vec![b], cx);
                        b
                    },
                    move |_, b: Bounds<Pixels>, w, _| {
                        if outline.is_focused(w) && w.last_input_was_keyboard() {
                            w.paint_quad(quad(
                                b.dilate(px(6.)),
                                px(6.),
                                gpui::transparent_black(),
                                px(2.),
                                accent,
                                Default::default(),
                            ));
                        }
                    },
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
            .id(SharedString::from(id))
            .role(Role::Button)
            .aria_label(format!("{} · {}", track.title, track.artist))
            .track_focus(&focus)
            .tab_stop(true)
            .on_hover(move |v, w, cx| {
                hover_state.update(cx, |s, _| s.hovered = *v);
                w.refresh();
            })
            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                down.update(cx, |s, _| s.pressed = true);
                w.refresh();
            })
            .on_mouse_up(MouseButton::Left, move |_, w, cx| {
                up.update(cx, |s, _| s.pressed = false);
                w.refresh();
            })
            .on_mouse_up_out(MouseButton::Left, move |_, w, cx| {
                up_out.update(cx, |s, _| s.pressed = false);
                w.refresh();
            })
            .on_click(move |_, _, _| bus.dispatch(&action));
        grid = grid.child(css::interactive(
            card,
            css::semantic("button", &["fresh-tile"]).attribute("data-te-track-id", &track.id),
            hovered,
            pressed,
            css_focus,
        ));
    }
    css::surface(
        div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .child(marker("home-recent-section".into()))
            .child(css::surface(
                div()
                    .relative()
                    .flex()
                    .justify_between()
                    .gap(px(if small { 12. } else { 16. }))
                    .mb(px(18.))
                    .when(small, |d| d.flex_wrap().items_start())
                    .when(!small, |d| d.items_end())
                    .child(css::surface(
                        div().min_w_0().child(css::text(
                            div()
                                .relative()
                                .text_size(px(heading_size))
                                .line_height(px(heading_size * 1.3))
                                .font_weight(FontWeight(650.))
                                .text_color(ink)
                                .when_some(display, |d, f| d.font_family(f))
                                .child(
                                    TrackedText::new(
                                        "home-recent-heading-text",
                                        l(h.locale, "最近添加", "Recently Added"),
                                    )
                                    .tracking(px(-0.035 * heading_size))
                                    .css_tracking()
                                    .fractional_line_height(),
                                ),
                            "h3",
                            &[],
                        )),
                        "div",
                        &["block-copy"],
                    ))
                    .child(crate::local_pages::home_lower::more::render(
                        "home-all-songs-pill",
                        l(h.locale, "全部歌曲", "All Songs"),
                        body,
                        h.home_card,
                        h.home_line,
                        ink,
                        accent,
                        view.home_chrome.motion && !cx.reduce_motion(),
                        move |_, _, _| {
                            all.dispatch(&LocalPagesAction::NavigateRoute(
                                LocalPageRoute::SongList,
                            ));
                            all.dispatch(&LocalPagesAction::SetDisplayMode(
                                SongListDisplayMode::Table,
                            ));
                        },
                        w,
                        cx,
                    )),
                "header",
                &["block-head"],
            ))
            .child(css::grid(grid, "fresh-grid", width, gap_x, w, cx)),
        "section",
        &["content-block"],
    )
    .into_any_element()
}
