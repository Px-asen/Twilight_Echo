//! Album sleeves remain independent from the CSS hero background and orbit paint.
//! Shadows and borders are cached separately; the GPU rotates and mip-samples the
//! original cover. The CPU raster remains available when native effects are disabled.
use super::{
    css::{self, HOME},
    home::Track,
};
use gpui::{prelude::*, *};
use image::{Frame, RgbaImage, imageops};
use std::{future::Future, pin::Pin, sync::Arc};
use twilight_ui::native_style_scope::{current, scope};

#[derive(IntoElement)]
pub(super) struct Artwork {
    pub tracks: Vec<Track>,
    pub width: f32,
    pub home_width: f32,
    pub dark: bool,
}
impl RenderOnce for Artwork {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let artwork_bounds = std::rc::Rc::new(std::cell::Cell::new(Bounds::<Pixels>::default()));
        let mut body = div().relative().flex_basis(px(0.)).flex_grow(1.).min_w_0();
        for (class, diameter) in [("", 390.), ("music-orbit-inner", 305.)] {
            let classes = if class.is_empty() {
                vec!["music-orbit"]
            } else {
                vec!["music-orbit", class]
            };
            body = body.child(css::surface(
                div()
                    .absolute()
                    .size(px(diameter))
                    .ml(px(-diameter / 2.))
                    .mt(px(-diameter / 2.))
                    .rounded_full(),
                HOME,
                "span",
                &classes,
            ));
        }
        let mut seen = std::collections::HashSet::new();
        let covers: Vec<_> = self
            .tracks
            .into_iter()
            .filter_map(|track| {
                track
                    .cover
                    .filter(|c| !c.is_empty() && seen.insert(c.clone()))
            })
            .take(3)
            .collect();
        if covers.is_empty() {
            body = body.child(css::surface(
                div()
                    .absolute()
                    .size(px(190.))
                    .ml(px(-95.))
                    .mt(px(-95.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(css::icon(HOME, "headphones", &[])),
                HOME,
                "div",
                &["music-record"],
            ));
        } else {
            for (index, source) in covers.into_iter().enumerate().rev() {
                body = body.child(Sleeve { artwork_bounds:artwork_bounds.clone(),
                    index,
                    source,
                    home_width: self.home_width,
                    dark: self.dark,
                });
            }
        }
        body = body.child(
            css::surface(
                div().min_w_0().child(twilight_pages::css_tracked_label(
                    "streaming-artwork-caption-text",
                    "PRESS PLAY. FEEL MORE.",
                )),
                HOME,
                "span",
                &["music-artwork-caption"],
            )
            .absolute()
            .w_full(),
        );
        css::surface(body, HOME, "div", &["music-artwork"]).observe_bounds(move|b,w,cx|{
            artwork_bounds.set(b);
            twilight_ui::audit::record(format!("window:{:?}:streaming-box-music-artwork",w.window_handle().window_id()),vec![b],cx);
        })
    }
}

#[derive(Clone, Hash, PartialEq, Eq)]
struct Key {
    source: String,
    frame_only: bool,
    spread_behind_shadow: bool,
    dark: bool,
    side: u16,
    dpi: u16,
    angle: i16,
    scale: u16,
    radius: u16,
    border: u16,
    line: [u8; 4],
    shadow: [u8; 4],
    shadow_y: i16,
    blur: u16,
}
enum Raster {}
type Loaded = Pin<Box<dyn Future<Output = Result<Arc<RenderImage>, String>> + Send>>;
impl Asset for Raster {
    type Source = Key;
    type Output = Result<Arc<RenderImage>, String>;
    fn load(key: Key, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        let input: Option<Loaded> = if key.frame_only {None} else {match twilight_ui::resolve_image_source(&key.source) {
            ImageSource::Resource(resource) => {
                let future = ImageAssetLoader::load(resource, cx);
                Some(Box::pin(
                    async move { future.await.map_err(|e| e.to_string()) },
                ))
            }
            ImageSource::Image(image) => {
                let renderer = renderer.clone();
                Some(Box::pin(async move {
                    image.to_image_data(renderer).map_err(|e| e.to_string())
                }))
            }
            ImageSource::Render(image) => Some(Box::pin(async move { Ok(image) })),
            _ => None,
        }};
        async move {
            if key.frame_only {
                return Ok(Arc::new(RenderImage::new(vec![Frame::new(paint(&key,None))])));
            }
            let image = match input {
                Some(input) => input.await.ok(),
                None => None,
            };
            let image = match image {
                Some(image) => image,
                None => {
                    let bytes = if key.dark {
                        include_bytes!("../../../../resources/gpui/default-track-cover-dark.webp").as_slice()
                    } else {
                        include_bytes!("../../../../resources/gpui/default-track-cover-light.webp").as_slice()
                    };
                    Image::from_bytes(ImageFormat::Webp, bytes.to_vec())
                        .to_image_data(renderer)
                        .map_err(|e| e.to_string())?
                }
            };
            let size = image.size(0);
            let data = image.as_bytes(0).ok_or("streaming cover has no frame")?;
            let source =
                RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, data.to_vec())
                    .ok_or("invalid streaming cover dimensions")?;
            Ok(Arc::new(RenderImage::new(vec![Frame::new(paint(
                &key, Some(&source),
            ))])))
        }
    }
}
fn rgba(ink: Hsla) -> [u8; 4] {
    let c: Rgba = ink.into();
    [c.b, c.g, c.r, c.a].map(|v| (v * 255.).round() as u8)
}
fn extent(key: &Key) -> f32 {
    let side = key.side as f32 * key.scale as f32 / 1000.;
    let angle = (key.angle as f32 / 100.).to_radians();
    side * (angle.cos().abs() + angle.sin().abs())
        + key.blur as f32 * 2.
        + (key.shadow_y as f32).abs() * 2.
        + 4.
}
fn paint(key: &Key, source: Option<&RgbaImage>) -> RgbaImage {
    let dpi = key.dpi as f32 / 100.;
    let side = key.side as f32 * key.scale as f32 / 1000.;
    let n = (extent(key) * dpi).ceil().max(1.) as u32;
    let center = n as f32 / 2.;
    let (sin, cos) = (key.angle as f32 / 100.).to_radians().sin_cos();
    let radius = key.radius as f32 * key.scale as f32 / 1000.;
    let spread = if key.spread_behind_shadow { key.border as f32 * key.scale as f32 / 1000. } else { 0. };
    let source_side = side - 2. * spread;
    let distance = |x: f32, y: f32| {
        let a = x.abs() - side / 2. + radius;
        let b = y.abs() - side / 2. + radius;
        a.max(0.).hypot(b.max(0.)) + a.max(b).min(0.) - radius
    };
    let mut mask = RgbaImage::new(n, n);
    for (y, row) in mask.enumerate_rows_mut() {
        for (x, _, pixel) in row {
            let dx = (x as f32 + 0.5 - center) / dpi;
            let dy = (y as f32 + 0.5 - center) / dpi - key.shadow_y as f32;
            let d = distance(dx * cos + dy * sin, -dx * sin + dy * cos) + spread;
            let mut color = key.shadow;
            color[3] = ((0.5 - d * dpi).clamp(0., 1.) * color[3] as f32).round() as u8;
            *pixel = image::Rgba(color);
        }
    }
    let mut output = imageops::blur(&mask, key.blur as f32 * dpi / 2.);
    let src = source.map(|s|imageops::resize(s,
        (source_side*dpi).ceil().max(1.) as u32,(source_side*dpi).ceil().max(1.) as u32,imageops::FilterType::Triangle));
    for (y, row) in output.enumerate_rows_mut() {
        for (x, _, pixel) in row {
            let dx = (x as f32 + 0.5 - center) / dpi;
            let dy = (y as f32 + 0.5 - center) / dpi;
            let sx = dx * cos + dy * sin;
            let sy = -dx * sin + dy * cos;
            let distance = distance(sx, sy);
            let cover = (0.5 - distance * dpi).clamp(0., 1.);
            if cover <= 0. {
                continue;
            }
            if key.spread_behind_shadow {
                // The first CSS shadow is over the second (paper spread); both
                // are outer shadows, knocked out only by the 60px artwork box.
                let inner = (0.5 - (distance + spread) * dpi).clamp(0., 1.);
                let shadow = pixel[3] as f32 / 255.;
                let paper = cover * key.line[3] as f32 / 255. * (1. - shadow);
                let layers = shadow + paper;
                let image = src.as_ref().map(|s| {
                    let sample = |coord:f32, n:u32| (((coord/source_side + 0.5)*n as f32).floor() as i32).clamp(0,n as i32-1) as u32;
                    s.get_pixel(sample(sx,s.width()),sample(sy,s.height())).0
                }).unwrap_or([0;4]);
                let front = inner * image[3] as f32 / 255.;
                let alpha = (1. - inner) * layers + front;
                for c in 0..3 {
                    let color = (1. - inner) * (pixel[c] as f32 * shadow + key.line[c] as f32 * paper) + image[c] as f32 * front;
                    pixel[c] = if alpha > 0. { (color/alpha).round() as u8 } else { 0 };
                }
                pixel[3] = (255. * alpha).round() as u8;
                continue;
            }
            let border = ((distance + key.border as f32) * dpi + 0.5).clamp(0., 1.);
            let ba=border*key.line[3] as f32/255.;
            let mut top=key.line;
            let a=if let Some(src)=src.as_ref() {
                let sw=src.width() as f32;
                top=src.get_pixel((((sx/side+0.5)*sw).floor() as i32).clamp(0,src.width() as i32-1) as u32,
                    (((sy/side+0.5)*sw).floor() as i32).clamp(0,src.height() as i32-1) as u32).0;
                for c in 0..3 { top[c]=(top[c] as f32*(1.-ba)+key.line[c] as f32*ba).round() as u8; }
                cover*top[3] as f32/255.
            } else { cover*ba };
            if key.frame_only { pixel[3]=(pixel[3] as f32*(1.-cover)).round() as u8; }
            let behind = (1. - a) * pixel[3] as f32 / 255.;
            let total = a + behind;
            for c in 0..3 {
                pixel[c] = if total > 0. {
                    ((top[c] as f32 * a + pixel[c] as f32 * behind) / total).round() as u8
                } else {
                    0
                };
            }
            pixel[3] = (total * 255.).round() as u8;
        }
    }
    output
}
#[derive(IntoElement)]
struct Sleeve {
    artwork_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    index: usize,
    source: String,
    home_width: f32,
    dark: bool,
}
impl RenderOnce for Sleeve {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let class = format!("music-artwork-{}", self.index);
        let semantic = css::semantic(HOME, "div", &["music-artwork-cover", &class]);
        let style = current(w, cx)
            .map(|c| c.compute(semantic.clone()))
            .unwrap_or_default();
        let number = |name: &str, fallback: f32| {
            style
                .properties
                .get(name)
                .and_then(|v| v.trim_end_matches("px").parse::<f32>().ok())
                .unwrap_or(fallback)
        };
        let color = |name: &str, fallback: Hsla| {
            style
                .properties
                .get(name)
                .and_then(|v| twilight_ui::parse_css_color(v))
                .unwrap_or(fallback)
        };
        let raw = style
            .properties
            .get("transform")
            .map(String::as_str)
            .unwrap_or("");
        let function = |name: &str| {
            raw.split(&format!("{name}("))
                .nth(1)
                .and_then(|s| s.split(')').next())
        };
        let scale = function("scale")
            .and_then(|v| v.parse::<f32>().ok())
            .unwrap_or(match self.index {
                1 => 0.88,
                2 => 0.8,
                _ => 1.,
            });
        let angle = function("rotate")
            .and_then(|v| v.trim_end_matches("deg").parse::<f32>().ok())
            .unwrap_or(match self.index {
                1 => 12.,
                2 => -22.,
                _ => -8.,
            });
        let translations = function("translate")
            .map(|v| {
                v.split(',')
                    .filter_map(|n| n.trim().trim_end_matches('%').parse::<f32>().ok())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let (tx, ty) = if translations.len() == 2 {
            (translations[0] / 100., translations[1] / 100.)
        } else {
            match self.index {
                1 => (-0.17, -0.40),
                2 => (-0.85, -0.47),
                _ => (-0.50, -0.50),
            }
        };
        let side = number("width", (self.home_width * 0.20).clamp(125., 216.));
        let shadows = style
            .properties
            .get("box-shadow")
            .map(|v| twilight_ui::parse_css_shadows(v))
            .unwrap_or_default();
        let shadow = shadows.first();
        let filtered = twilight_ui::cover_sampling::projected_cover_enabled(w);
        let key = Key {
            source: if filtered { String::new() } else { self.source.clone() },
            frame_only: filtered,
            spread_behind_shadow: false,
            dark: self.dark,
            side: side.round() as u16,
            dpi: (w.scale_factor() * 100.).round() as u16,
            angle: (angle * 100.).round() as i16,
            scale: (scale * 1000.).round() as u16,
            radius: number("border-top-left-radius", 9.).round() as u16,
            border: number("border-top-width", 1.).round() as u16,
            line: rgba(color("border-top-color", Hsla::white().opacity(0.2))),
            shadow: rgba(
                shadow
                    .map(|s| s.color)
                    .unwrap_or_else(|| Hsla::black().opacity(0.34)),
            ),
            shadow_y: shadow.map(|s| s.offset.y.as_f32()).unwrap_or(18.).round() as i16,
            blur: shadow
                .map(|s| s.blur_radius.as_f32())
                .unwrap_or(32.)
                .round() as u16,
        };
        let raster = w.use_asset::<Raster>(&key, cx).and_then(Result::ok);
        let extent = extent(&key);
        let mut element = div()
            .absolute()
            .left(relative(0.48))
            .top(relative(0.48))
            .size(px(side))
            .ml(px(side * tx))
            .mt(px(side * ty));
        if let Some(image) = raster {
            element = element.child(
                img(image)
                    .absolute()
                    .size(px(extent))
                    .left(px((side - extent) / 2.))
                    .top(px((side - extent) / 2.)),
            );
        }
        if filtered {
            use twilight_gpu_fx::cover_mipmap::{CoverMipmapCache,CoverMipmapSurface,CoverSampling,RotatedCover};
            use twilight_ui::cover_sampling::CoverAnimation;
            let source=twilight_ui::resolve_image_source(&self.source);
            let fallback=ImageSource::Image(css::default_cover(self.dark));
            let st=w.use_keyed_state(("streaming-sleeve",self.index),cx,|_,_|(CoverMipmapCache::default(),CoverAnimation::default()));
            let index=self.index;let cache=st.read(cx).0.clone();
            let border=key.border as f32;
            let layer=self.artwork_bounds.clone();
            let inner=(side-2.*border).max(1.);
            let radius=(key.radius as f32-border).max(0.)*scale;
            element=element.child(canvas(move|_,w,cx|{
                let data=match source.use_data(None,w,cx)? { Ok(d)=>d, Err(_)=>fallback.use_data(None,w,cx)?.ok()? };
                if data.frame_count()==0 {return None}
                #[cfg(unix)]
                let data = twilight_ui::cover_sampling::cover_sample(data, inner, w, cx);
                let frame=st.update(cx,|( _,clock),cx|clock.frame(&data,w,cx));
                Some((data,frame))
            },move |bounds,img,w,cx|{
                let Some((image,frame))=img else{return};
                let d=w.scale_factor();
                let parent=layer.get();
                let anchor=(parent.origin+point(parent.size.width*0.48,parent.size.height*0.48)).map(|p|p.as_f32()*d);
                // Chromium rasterizes the image in its untransformed layer, then rotates
                // its snapped origin and size around the fractional CSS transform origin.
                let raster=(inner*d).round().max(1.);
                let scale_error=(raster-inner*d)*0.5;
                let phase=anchor.map(|a| ((a+border*d).round()-(a+border*d)+scale_error)*scale);
                let (sin,cos)=angle.to_radians().sin_cos();
                let center=point(px((anchor.x+(tx+0.5)*side*d + phase.x*cos-phase.y*sin)/d),
                                 px((anchor.y+(ty+0.5)*side*d + phase.x*sin+phase.y*cos)/d));
                let side_px=raster*scale;
                let clip=Bounds::new(center-point(px(side_px/(2.*d)),px(side_px/(2.*d))),size(px(side_px/d),px(side_px/d)));
                let fit=ObjectFit::Cover.get_bounds(clip,image.size(frame));
                let physical=|b:Bounds<Pixels>|{let b=b.scale(d);[b.origin.x.0,b.origin.y.0,b.size.width.0,b.size.height.0]};
                if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(){cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(format!("station-sleeve-{index}"),serde_json::json!({"center":[fit.center().x.as_f32(),fit.center().y.as_f32()],"side":side_px/d,"angle":angle}).to_string());}
                w.paint_custom_surface(bounds,Corners::default(),Arc::new(RotatedCover{
                    image:CoverMipmapSurface{cache,image,frame,source_bounds:physical(twilight_ui::cover_sampling::cover_raster_bounds(bounds,d,false)),image_bounds:physical(fit),opacity:w.element_opacity(),sampling:CoverSampling::Raster},
                    angle_radians:angle.to_radians(),inner_side:side_px,inner_radius:radius*d,
                }));
            }).absolute().size(px(extent)).left(px((side-extent)*0.5)).top(px((side-extent)*0.5)));
        }
        let audit = format!("streaming-artwork-{}", self.index);
        scope(element, semantic)
            .paint_self(false)
            .observe_bounds(move |bounds, w, cx| {
                twilight_ui::audit::record(
                    format!("window:{:?}:{audit}", w.window_handle().window_id()),
                    vec![bounds],
                    cx,
                );
            })
    }
}

/// The unrotated, transparent CSS frame can be shared by every pose of the
/// legacy collage; the album pixels are drawn independently from the original mip.
pub(super) fn shadow_sprite(side:f32,radius:f32,shadow:&[gpui::BoxShadow],w:&mut Window,cx:&mut App)->Option<(Arc<RenderImage>,f32)>{
    let sh=shadow.first()?;
    let key=Key{source:String::new(),frame_only:true,spread_behind_shadow:false,dark:false,side:side.round() as u16,dpi:(100.*w.scale_factor()).round() as u16,
        angle:0,scale:1000,radius:radius.round() as u16,border:1,line:shadow.get(1).map(|s|rgba(s.color)).unwrap_or([0;4]),
        shadow:rgba(sh.color),shadow_y:sh.offset.y.as_f32().round() as i16,blur:sh.blur_radius.as_f32().round() as u16};
    let side=extent(&key);w.use_asset::<Raster>(&key,cx)?.ok().map(|image|(image,side))
}

/// Rounded paper rim and cached penumbra. On the fallback path the same raster
/// contains the rotated sleeve; a disabled GPU effect must not change its angle.
pub(super) fn station_sprite(source:&str,frame_only:bool,side:f32,angle:f32,scale:f32,paper:Hsla,ink:Hsla,dark:bool,w:&mut Window,cx:&mut App)->Option<(Arc<RenderImage>,f32)>{
 let key=Key{source:if frame_only{String::new()}else{source.to_owned()},frame_only,spread_behind_shadow:true,dark,side:(side+4.).round() as u16,dpi:(w.scale_factor()*100.).round()as u16,angle:(angle*100.).round()as i16,scale:(scale*1000.).round()as u16,radius:14,border:2,line:rgba(paper),shadow:rgba(ink.opacity(0.2)),shadow_y:10,blur:22};
 let extent=extent(&key);w.use_asset::<Raster>(&key,cx)?.ok().map(|s|(s,extent))
}
