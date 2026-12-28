//! The non-provider StreamingHome has an interactive stage, with three
//! decorative sleeves inside it. Its distinct ProviderMusicHome sibling is static.
use super::{css, home_artwork, motion_document};
use gpui::{prelude::*, *};
use std::sync::Arc;
use twilight_gpu_fx::cover_mipmap::{
    CoverMipmapCache, CoverMipmapSurface, CoverSampling, RotatedCover,
};
use twilight_shell::AppShellView;
use twilight_theme::native_style::{ComputedStyle, keyframes::Transform};
use twilight_ui::{cover_sampling::CoverAnimation, css_motion};
const COMPONENT: &str = "data-v-te-streaming-home";
pub(crate) struct Collage {
    urls: Vec<String>,
    pictures: Vec<ImageSource>,
    shell: Option<WeakEntity<AppShellView>>,
}
impl Collage {
    pub(crate) fn new(urls: Vec<String>, shell: Option<WeakEntity<AppShellView>>) -> Self {
        let pictures = urls
            .iter()
            .map(|s| twilight_ui::resolve_image_source(s))
            .collect();
        Self {
            urls,
            pictures,
            shell,
        }
    }
    pub(crate) fn set_sources(&mut self, urls: Vec<String>, cx: &mut Context<Self>) {
        if self.urls != urls {
            self.pictures = urls
                .iter()
                .map(|s| twilight_ui::resolve_image_source(s))
                .collect();
            self.urls = urls;
            cx.notify();
        }
    }
}
fn size_from_css(s: &ComputedStyle, key: &str, vw: f32, fallback: f32) -> f32 {
    let value = s
        .properties
        .get(key)
        .map(String::as_str)
        .unwrap_or("")
        .trim();
    let n = |s: &str| {
        s.trim()
            .strip_suffix("px")
            .and_then(|v| v.parse::<f32>().ok())
            .or_else(|| {
                s.trim()
                    .strip_suffix("vw")?
                    .parse::<f32>()
                    .ok()
                    .map(|n| vw * n / 100.)
            })
    };
    if let Some(body) = value
        .strip_prefix("clamp(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let parts: Vec<_> = body.split(',').filter_map(n).collect();
        if parts.len() == 3 {
            return parts[1].clamp(parts[0], parts[2].max(parts[0]));
        }
    }
    n(value).unwrap_or(fallback)
}
#[derive(Clone, Copy)]
enum Edge {
    Percent(f32),
    Pixels(f32),
}
impl Edge {
    fn eval(self, size: f32) -> f32 {
        match self {
            Self::Percent(p) => p * size,
            Self::Pixels(p) => p,
        }
    }
}
fn edge(s: &ComputedStyle, key: &str) -> Option<Edge> {
    let v = s.properties.get(key)?.trim();
    if let Some(v) = v.strip_suffix('%') {
        return v.parse().ok().map(|v: f32| Edge::Percent(v / 100.));
    }
    v.strip_suffix("px")?.parse().ok().map(Edge::Pixels)
}
struct Layer {
    index: usize,
    side: f32,
    top: Option<Edge>,
    right: Option<Edge>,
    bottom: Option<Edge>,
    base: Transform,
    alpha: f32,
    angles: css_motion::Frame,
    image: Option<(Arc<RenderImage>, usize)>,
    cache: CoverMipmapCache,
    shadow: Option<(Arc<RenderImage>, f32)>,
    shadow_cache: CoverMipmapCache,
    radius: f32,
}
pub(super) fn paint_cover(
    image: &Arc<RenderImage>,
    frame: usize,
    cache: CoverMipmapCache,
    clip: Bounds<Pixels>,
    center: Point<Pixels>,
    side: f32,
    radius: f32,
    angle: f32,
    alpha: f32,
    w: &mut Window,
) {
    // Submit only this sleeve's visible pixels to GPUI's overlap sorter.
    // A full-viewport primitive can be ordered over an unrelated sibling.
    let a = angle.to_radians();
    let half = px(side * (a.cos().abs() + a.sin().abs()) / 2. + 1.);
    let clip = Bounds::from_corners(center - point(half, half), center + point(half, half))
        .intersect(&clip);
    if clip.is_empty() {
        return;
    }
    let d = w.scale_factor();
    let r = Bounds::new(
        center - point(px(side / 2.), px(side / 2.)),
        size(px(side), px(side)),
    );
    let extent = ObjectFit::Cover.get_bounds(r, image.size(frame));
    let phys = |b: Bounds<Pixels>| {
        let s = b.scale(d);
        [s.origin.x.0, s.origin.y.0, s.size.width.0, s.size.height.0]
    };
    w.paint_custom_surface(
        clip,
        Corners::default(),
        Arc::new(RotatedCover {
            image: CoverMipmapSurface {
                cache,
                image: image.clone(),
                frame,
                source_bounds: phys(twilight_ui::cover_sampling::cover_raster_bounds(
                    clip, d, false,
                )),
                image_bounds: phys(extent),
                opacity: alpha * w.element_opacity(),
                sampling: CoverSampling::Raster,
            },
            angle_radians: angle.to_radians(),
            inner_side: side * d,
            inner_radius: radius * d,
        }),
    );
}
impl Render for Collage {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let vp = w.viewport_size();
        let vw = vp.width.as_f32();
        let doc = motion_document(w, cx)
            .descendant(css::semantic(COMPONENT, "div", &["streaming-home"]))
            .descendant(css::semantic(COMPONENT, "button", &["hero-stage"]))
            .descendant(css::semantic(COMPONENT, "div", &["hero-collage"]));
        let policy = self
            .shell
            .as_ref()
            .and_then(|e| e.upgrade())
            .map(|s| s.read(cx).model.bar_motion_ms)
            .unwrap_or(280);
        let mut layers = vec![];
        for (i, picture) in self.pictures.iter().take(3).enumerate().rev() {
            let class = format!("hero-collage-card-{i}");
            let style = doc
                .descendant(css::semantic(
                    COMPONENT,
                    "span",
                    &["hero-collage-card", &class],
                ))
                .current_style();
            let side = size_from_css(
                &style,
                "width",
                vw,
                [
                    (vw * 0.155).clamp(168., 218.),
                    (vw * 0.105).clamp(120., 150.),
                    (vw * 0.085).clamp(96., 122.),
                ][i],
            );
            let angles = css_motion::timeline(
                ("legacy-collage-keyframes", i),
                &style.animations,
                policy,
                w,
                cx,
            );
            let base = style
                .properties
                .get("transform")
                .and_then(|v| Transform::parse(v))
                .unwrap_or_default();
            let phase = w.use_keyed_state(("legacy-sleeve-surface", i), cx, |_, _| {
                (
                    CoverMipmapCache::default(),
                    CoverMipmapCache::default(),
                    CoverAnimation::default(),
                )
            });
            let image = picture
                .use_data(None, w, cx)
                .and_then(Result::ok)
                .filter(|d| d.frame_count() > 0)
                .map(|data| {
                    #[cfg(unix)]
                    let data = twilight_ui::cover_sampling::cover_sample(data, side, w, cx);
                    let f = phase.update(cx, |(_, _, animation), cx| animation.frame(&data, w, cx));
                    (data, f)
                });
            let radius = size_from_css(&style, "border-top-left-radius", vw, 18.);
            let shadows = style
                .properties
                .get("box-shadow")
                .map(|s| twilight_ui::parse_css_shadows(s))
                .unwrap_or_default();
            let shadow = home_artwork::shadow_sprite(side, radius, &shadows, w, cx);
            layers.push(Layer {
                index: i,
                side,
                top: edge(&style, "top"),
                right: edge(&style, "right"),
                bottom: edge(&style, "bottom"),
                base,
                angles,
                alpha: style
                    .properties
                    .get("opacity")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(1.),
                image,
                cache: phase.read(cx).0.clone(),
                shadow,
                shadow_cache: phase.read(cx).1.clone(),
                radius,
            });
        }
        canvas(|_,_,_|(),move|b,_,w,cx|{
        let (width,height)=(b.size.width.as_f32(),b.size.height.as_f32());let mut audit=vec![];
        for l in layers{let side=l.side;let pose=l.angles.sample([side,side]);
            let t=pose.transform.unwrap_or_else(||l.base.at([side,side],[vw,vp.height.as_f32()]));
            let center=b.origin+point(px(width-l.right.map_or(0.,|e|e.eval(width))-side/2.+t[0]),
                px(l.top.map(|e|e.eval(height)).unwrap_or_else(||height-l.bottom.map_or(0.,|e|e.eval(height))-side)+side/2.+t[1]));
            let alpha=pose.opacity.unwrap_or(l.alpha);
            if let Some((s,extent))=&l.shadow{paint_cover(s,0,l.shadow_cache,b,center,*extent*t[2],0.,t[4],alpha,w);}
            if let Some((s,frame))=&l.image{paint_cover(s,*frame,l.cache,b,center,side*t[2],l.radius*t[2],t[4],alpha,w);}
            if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(){audit.push(serde_json::json!({"index":l.index,"center":[center.x.as_f32(),center.y.as_f32()],"side":side,"pose":t,"alpha":alpha,"image":l.image.is_some()}));}
        }
        if !audit.is_empty(){twilight_ui::audit::record("legacy-hero-stage".into(),vec![b],cx);cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("legacy-collage".into(),serde_json::json!({"policy":policy,"cards":audit,"stage":[b.left().as_f32(),b.top().as_f32(),width,height]}).to_string());}
    }).size_full()
    }
}
