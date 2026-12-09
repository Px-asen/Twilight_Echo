//! Album query tiles share the original dashboard's artwork, focus and hover behavior.
use super::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, LazyLock},
    time::Instant,
};
use twilight_ui::{resolve_image_source, theme_cx::CubicBezier};
struct Tween {
    from: f32,
    target: f32,
    start: Instant,
}
impl Tween {
    fn new() -> Self {
        Self {
            from: 0.,
            target: 0.,
            start: Instant::now(),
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
        let t = (self.start.elapsed().as_secs_f32() / duration).min(1.);
        let curve_value = if curve.y1 > 1. && t > 0. && t < 1. {
            let point = |u: f32, a: f32, b: f32| {
                3. * (1. - u) * (1. - u) * u * a + 3. * (1. - u) * u * u * b + u * u * u
            };
            let (mut lo, mut hi) = (0., 1.);
            for _ in 0..18 {
                let mid = (lo + hi) * 0.5;
                if point(mid, curve.x1, curve.x2) < t {
                    lo = mid
                } else {
                    hi = mid
                }
            }
            point((lo + hi) * 0.5, curve.y1, curve.y2)
        } else {
            curve.sample(t)
        };
        let value = self.from + (self.target - self.from) * curve_value;
        let changed = target != self.target;
        if changed {
            self.from = value;
            self.target = target;
            self.start = Instant::now();
        }
        (value, changed || (t < 1. && self.from != self.target))
    }
}
struct Motion {
    focus: FocusHandle,
    hovered: bool,
    pressed: bool,
    lift: Tween,
    zoom: Tween,
    fade: Tween,
    reveal: Tween,
    animation: twilight_ui::cover_sampling::CoverAnimation,
    mipmap: twilight_gpu_fx::cover_mipmap::CoverMipmapCache,
}
fn fallback(dark: bool) -> ImageSource {
    static LIGHT: LazyLock<Arc<Image>> = LazyLock::new(|| {
        Arc::new(Image::from_bytes(
            ImageFormat::Webp,
            crate::playing_music::stage::default_cover_bytes(true).to_vec(),
        ))
    });
    static DARK: LazyLock<Arc<Image>> = LazyLock::new(|| {
        Arc::new(Image::from_bytes(
            ImageFormat::Webp,
            crate::playing_music::stage::default_cover_bytes(false).to_vec(),
        ))
    });
    ImageSource::Image(if dark { DARK.clone() } else { LIGHT.clone() })
}
pub(super) fn render(
    view: &LocalPagesView,
    width: f32,
    viewport: f32,
    w: &mut Window,
    cx: &mut Context<LocalPagesView>,
) -> AnyElement {
    let t = ActiveThemeState::for_window(w, cx).unwrap_or_else(|| ActiveThemeState::global(cx));
    let body = t.tokens.length("typography.bodySize", viewport).as_f32() / 14.;
    let radius = t.tokens.length("library.coverRadius", viewport).as_f32();
    let ink = t.tokens.color("color.neutral.900");
    let muted = t.tokens.color("color.neutral.500");
    let accent = t.tokens.color("color.primary.500");
    let soft = t.tokens.color("surface.subtle");
    let dark = t.tone == twilight_theme::ThemeTone::Dark;
    let compact = t.runtime.modes.library.as_ref().and_then(|m| m.density)
        == Some(twilight_theme::modes::ThemeLibraryDensity::Compact);
    let small = width <= 520.;
    let (gap_x, gap_y, min) = if compact {
        (14., 18., 0.)
    } else if small {
        (12., 16., 104.)
    } else if width <= 720. {
        (20., 24., 136.)
    } else {
        (20., 24., 190.)
    };
    let cols = if compact {
        if viewport <= 760. {
            2
        } else if viewport <= 1180. {
            4
        } else {
            6
        }
    } else {
        ((width + gap_x) / (min + gap_x)).floor().max(1.) as usize
    };
    let side = (width - gap_x * (cols - 1) as f32) / cols as f32;
    let locale = ActiveLocaleState::current(cx);
    let animate = view.home_chrome.motion && !cx.reduce_motion();
    let mut grid = div()
        .relative()
        .grid()
        .grid_cols(cols as u16)
        .gap_x(px(gap_x))
        .gap_y(px(gap_y))
        .child(marker("home-gallery-grid"));
    let use_mipmap = *w
        .use_keyed_state("home-gallery-mipmap-enabled", cx, |w, _| {
            twilight_ui::cover_sampling::cover_mipmap_enabled(w)
        })
        .read(cx);
    for (i, a) in view.model.home_shelves.albums.iter().enumerate() {
        let id = format!("home-gallery-{i}");
        let state = w.use_keyed_state(format!("home-album-motion-{}", a.id), cx, |_, cx| Motion {
            focus: cx.focus_handle().tab_stop(true),
            hovered: false,
            pressed: false,
            lift: Tween::new(),
            zoom: Tween::new(),
            fade: Tween::new(),
            reveal: Tween::new(),
            animation: Default::default(),
            mipmap: Default::default(),
        });
        let focus = state.read(cx).focus.clone();
        let keyboard = focus.is_focused(w) && w.last_input_was_keyboard();
        let touch = w.last_input_was_touch();
        let hover = state.read(cx).hovered && !touch && !w.last_input_was_keyboard();
        let pressed = state.read(cx).pressed && !keyboard;
        let soft_curve = CubicBezier {
            x1: 0.22,
            y1: 1.,
            x2: 0.36,
            y2: 1.,
        };
        let (p, zoom_progress, fade, reveal, moving) = state.update(cx, |s, _| {
            let target = if hover { 1. } else { 0. };
            let (p, a) = s.lift.value(target, 0.160, soft_curve, animate);
            let (z, b) = s.zoom.value(target, 0.200, soft_curve, animate);
            let (f, c) = s.fade.value(
                target,
                0.160,
                CubicBezier {
                    x1: 0.25,
                    y1: 0.1,
                    x2: 0.25,
                    y2: 1.,
                },
                animate,
            );
            let (r, d) = s.reveal.value(
                if hover || keyboard || touch { 1. } else { 0. },
                0.160,
                CubicBezier {
                    x1: 0.22,
                    y1: 1.14,
                    x2: 0.36,
                    y2: 1.,
                },
                animate && !keyboard && !touch,
            );
            (p, z, f, r, a || b || c || d)
        });
        if moving {
            w.request_animation_frame()
        }
        let play_alpha = if keyboard || touch { 1. } else { fade };
        let shrink = if animate && pressed { 0.98 } else { 1. };
        let lift = if animate && !pressed { -2. * p } else { 0. };
        let zoom = if animate {
            1. + 0.03 * zoom_progress
        } else {
            1.
        };
        let art = w.use_keyed_state(format!("{id}-image"), cx, |_, _| {
            (String::new(), None::<ImageSource>)
        });
        let url = a.cover_url.clone().unwrap_or_default();
        if art.read(cx).0 != url {
            art.update(cx, |s, _| {
                *s = (
                    url.clone(),
                    (!url.is_empty()).then(|| resolve_image_source(&url)),
                )
            });
        }
        let src = art.read(cx).1.clone();
        let default = fallback(dark);
        let shadow = if dark {
            gpui::black().opacity(0.30 + 0.14 * fade)
        } else {
            rgb(0x0f172a).opacity(0.09 + 0.07 * fade).into()
        };
        let play_side = if small { 32. } else { 40. };
        let play_scale = if animate && !keyboard && !touch {
            0.9 + 0.1 * reveal
        } else {
            1.
        };
        let count = match locale {
            UiLocale::ZhCn => format!("{} 首", a.track_count),
            UiLocale::EnUs => format!(
                "{} {}",
                a.track_count,
                if a.track_count == 1 {
                    "track"
                } else {
                    "tracks"
                }
            ),
        };
        let cover_css = Rc::new(RefCell::new(
            None::<twilight_theme::native_style::ComputedStyle>,
        ));
        let image_css = Rc::new(RefCell::new(
            None::<twilight_theme::native_style::ComputedStyle>,
        ));
        let painted_css = cover_css.clone();
        let painted_image_css = image_css.clone();
        let scrim = css::surface(
            div()
                .absolute()
                .inset_0()
                .rounded(px(radius))
                .opacity(fade)
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(rgba(0), 0.46),
                    linear_color_stop(rgba(0x0000008c), 1.),
                )),
            "span",
            &["gallery-scrim"],
        );
        let count = css::named(
            div()
                .absolute()
                .left(px(if small { 8. } else { 12. }))
                .bottom(px(
                    (if small { 8. } else { 12. }) - if animate { 4. * (1. - p) } else { 0. }
                ))
                .rounded_full()
                .px(px(if small { 8. } else { 10. }))
                .py(px(if small { 2. } else { 3. }))
                .opacity(fade)
                .text_size(px((if small { 10. } else { 11. }) * body))
                .line_height(px((if small { 16.5 } else { 18.15 }) * body))
                .font_weight(FontWeight::BOLD)
                .text_color(gpui::white())
                .bg(rgba(0x00000075))
                .child(
                    TrackedText::new(format!("{id}-count-text"), count)
                        .css_tracking()
                        .fractional_line_height(),
                ),
            "span",
            &["gallery-count"],
            format!("{id}-gallery-count"),
        ).baseline_backdrop_filter("blur(8px)");
        let play = css::named(
            div()
                .absolute()
                .right(px(12. + play_side * (1. - play_scale) * 0.5))
                .bottom(px(12. + play_side * (1. - play_scale) * 0.5
                    - if animate && !keyboard && !touch {
                        6. * (1. - reveal)
                    } else {
                        0.
                    }))
                .size(px(play_side * play_scale))
                .rounded_full()
                .bg(rgba(0xffffffeb))
                .opacity(play_alpha)
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(0x111827))
                .shadow(vec![BoxShadow {
                    color: shadow,
                    offset: point(px(0.), px(10.)),
                    blur_radius: px(11.),
                    spread_radius: px(0.),
                    inset: false,
                }])
                .child(css::PlaybackIcon {
                    side: (if small { 12. } else { 14. }) * body * play_scale,
                }),
            "span",
            &["gallery-play"],
            format!("{id}-gallery-play"),
        );
        let art_id = format!("{id}-cover");
        let focus_audit = focus.clone();
        let album_id = a.id.clone();
        let animation = state.clone();
        let mipmap = state.read(cx).mipmap.clone();
        let logical = Rc::new(Cell::new(Bounds::default()));
        let capture = logical.clone();
        let image=canvas(move|snapped,w,cx|{
            let bounds=if use_mipmap{capture.get()}else{snapped};
            let image=src.as_ref().and_then(|s|s.use_data(None,w,cx)).and_then(Result::ok).or_else(||default.use_data(None,w,cx).and_then(Result::ok)).map(|d|if use_mipmap{d}else{twilight_ui::cover_sampling::cover_sample(d,side*1.03,w,cx)});
            let frame=image.as_ref().map_or(0,|image|animation.update(cx,|s,cx|s.animation.frame(image,w,cx)));
            twilight_ui::audit::record(art_id.clone(),vec![bounds],cx);
            if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(){cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(art_id.clone(),serde_json::json!({"album":album_id,"loaded":image.is_some(),"hover":hover,"focused":focus_audit.is_focused(w),"reveal":reveal,"lift":lift,"pressed":pressed,"shrink":shrink,"columns":cols,"mipmap":use_mipmap}).to_string());}
            (bounds,image,frame)
        },move|_,(bounds,image,frame),w,_|{
            let style=painted_css.borrow();let style=style.as_ref();let authored=|name|style.and_then(|s|s.authored_property(name));
            let radius=authored("border-top-left-radius").and_then(|v|css::pixels(v,style.unwrap().font_px,w)).unwrap_or(radius);
            let image_style=painted_image_css.borrow();
            let zoom=image_style.as_ref().and_then(|s|s.authored_property("transform").and_then(|v|css::transform(v,s.font_px,w))).map(|p|p.scale).unwrap_or(zoom);
            if authored("box-shadow").is_none(){w.paint_css_outset_shadows(bounds,px(radius).into(),&[BoxShadow{color:shadow,offset:point(px(0.),px(16.+6.*p)),blur_radius:px(17.+6.*p),spread_radius:px(0.),inset:false}]);}
            if authored("background-color").is_none()&&authored("background-image").is_none(){w.paint_quad(quad(bounds,px(radius),soft,px(0.),gpui::transparent_black(),Default::default()));}
            if let Some(image)=image{
                let d=image.size(frame);
                let raster=if use_mipmap{twilight_ui::cover_sampling::cover_raster_bounds(bounds,w.scale_factor(),zoom>1.)}else{bounds};
                let fit=image_style.as_ref().and_then(|s|s.authored_property("object-fit")).unwrap_or("cover");
                let image_bounds=css::image_bounds(raster,d,fit,zoom);
                if use_mipmap{
                    let clip=twilight_ui::cover_sampling::cover_raster_bounds(bounds,w.scale_factor(),false);let physical=image_bounds.scale(w.scale_factor());let source=clip.scale(w.scale_factor());
                    w.paint_custom_surface(clip,px(radius).into(),Arc::new(twilight_gpu_fx::cover_mipmap::CoverMipmapSurface{cache:mipmap.clone(),image,frame,source_bounds:[source.origin.x.0,source.origin.y.0,source.size.width.0,source.size.height.0],image_bounds:[physical.origin.x.0,physical.origin.y.0,physical.size.width.0,physical.size.height.0],opacity:w.element_opacity(),sampling:Default::default()}));
                }else{let _=w.paint_image_subpixel(bounds,image_bounds,px(radius).into(),image,frame,false);}
            }
        }).absolute().inset_0().size_full();
        let image = css::ContinuousCanvas {
            child: image.into_any_element(),
            bounds: logical,
        };
        let image = css::capture(
            div().absolute().inset_0().size_full().child(image),
            "img",
            &[],
            image_css,
        );
        let cover = css::layer(
            div()
                .relative()
                .w_full()
                .aspect_square()
                .flex_none()
                .when(use_mipmap, |mut d| {
                    d.style().preserve_fractional_size = Some(true);
                    d
                })
                .child(image)
                .child(scrim)
                .child(count)
                .child(play),
            css::semantic("span", &["gallery-cover"]),
            css::Pose {
                scale: shrink,
                x: 0.,
                y: lift,
            },
            cover_css,
        );
        let title_size = (if small { 12. } else { 13.5 }) * body;
        let artist_size = (if small { 11. } else { 12. }) * body;
        let action = LocalPagesAction::HomeShelfQueue {
            album: Some(a.id.clone()),
            track: None,
            revision: view.model.home_shelves.library_revision,
        };
        let bus = view.actions.clone();
        let hover_state = state.clone();
        let down = state.clone();
        let up = state.clone();
        let up_out = state;
        let outline = focus.clone();
        let css_focus = focus.clone();
        let card = div()
            .relative()
            .flex()
            .flex_col()
            .min_w_0()
            .w_full()
            .text_color(ink)
            .child(cover)
            .child(css::text_named(
                div()
                    .relative()
                    .mt(px(if small { 9. } else { 12. }))
                    .text_size(px(title_size))
                    .line_height(px(title_size * 1.4))
                    .h(px(title_size * 1.4))
                    .font_weight(FontWeight(650.))
                    .text_ellipsis()
                    .child(
                        TrackedText::new(format!("{id}-name-text"), a.title.clone())
                            .css_tracking()
                            .fractional_line_height(),
                    )
                    .child(marker(format!("{id}-name"))),
                "span",
                &["gallery-name"],
                Some(format!("{id}-gallery-name")),
            ))
            .child(css::text_named(
                div()
                    .relative()
                    .mt(px(2.))
                    .text_size(px(artist_size))
                    .line_height(px(artist_size * 1.5))
                    .h(px(artist_size * 1.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted)
                    .text_ellipsis()
                    .child(
                        TrackedText::new(format!("{id}-artist-text"), artist(&a.artist, locale))
                            .css_tracking()
                            .fractional_line_height(),
                    )
                    .child(marker(format!("{id}-artist"))),
                "span",
                &["gallery-artist"],
                Some(format!("{id}-gallery-artist")),
            ))
            .child(marker(id.clone()))
            .child(
                canvas(
                    |b, _, _| b,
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
            .aria_label(a.title.clone())
            .track_focus(&focus)
            .tab_stop(true)
            .cursor_pointer()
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
            css::semantic("button", &["gallery-tile"]),
            hover,
            pressed,
            css_focus,
        ));
    }
    css::grid(grid, "gallery-grid", width, gap_x, w, cx).into_any_element()
}
