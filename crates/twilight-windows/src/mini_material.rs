//! MiniPlayer.css background, overlay and tint, composited off the GPUI thread.
//! Settled composites, moving source (18px blur) and the shared tint are
//! rasterized off-thread. The compositor only moves alpha during a cover swap.
use super::*;
use gpui::{ImageSource, RenderImage, Resource};
use image::{Frame, Rgba, RgbaImage, imageops};
use std::path::PathBuf;
#[derive(Clone, PartialEq)]
struct Spec {
    w: u32,
    h: u32,
    scale: f32,
    b: MiniPlayerBackgroundSettings,
    surface: f32,
    track: String,
    cover: Option<String>,
}
#[derive(Default)]
pub(super) struct Cache {
    wanted: Option<Spec>,
    shown: Option<Spec>,
    busy: bool,
    observed: bool,
    raw: Arc<parking_lot::Mutex<Option<Decoded>>>,
    pub(super) texture: Option<Arc<RenderImage>>,
    moving: Option<Arc<RenderImage>>,
    overlay: Option<Arc<RenderImage>>,
    backdrop: art_swap::Switch<Option<Arc<RenderImage>>>,
    retired: Vec<Arc<RenderImage>>,
    pub(super) average: Option<String>,
    pub(super) error: Option<String>,
}
struct Decoded {
    key: String,
    image: Option<Arc<RgbaImage>>,
    avg: Option<String>,
}
type Rgb = [f32; 3];
fn rgb(s: &str) -> Rgb {
    let x = u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0x0a0c10);
    [
        ((x >> 16) & 255) as f32,
        ((x >> 8) & 255) as f32,
        (x & 255) as f32,
    ]
}
fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0., 1.);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}
fn filtered(c: Rgb, brightness: f32, sat: f32) -> Rgb {
    let y = c[0] * 0.213 + c[1] * 0.715 + c[2] * 0.072;
    std::array::from_fn(|i| ((y + (c[i] - y) * sat) * brightness).clamp(0., 255.))
}
fn average(im: &RgbaImage) -> Option<String> {
    let thumb = imageops::resize(im, 32, 32, imageops::FilterType::Triangle);
    let mut sums = [0u64; 3];
    let mut a = 0u64;
    for p in thumb.pixels() {
        a += p[3] as u64;
        for i in 0..3 {
            sums[i] += u64::from(p[i]) * u64::from(p[3])
        }
    }
    (a > 0).then(|| {
        format!(
            "#{:02x}{:02x}{:02x}",
            (sums[0] + a / 2) / a,
            (sums[1] + a / 2) / a,
            (sums[2] + a / 2) / a
        )
    })
}
fn read(path: PathBuf) -> Option<image::DynamicImage> {
    image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()
}
fn asset(
    spec: &Spec,
    raw: &parking_lot::Mutex<Option<Decoded>>,
    resolve: Option<&MiniImagePath>,
) -> (Option<Arc<RgbaImage>>, Option<String>) {
    let key = match spec.b.kind {
        MiniPlayerBackgroundKind::Cover => spec.cover.as_deref(),
        MiniPlayerBackgroundKind::Image => Some(spec.b.image_url.as_str()),
        _ => None,
    };
    let Some(key) = key.filter(|s| !s.is_empty()) else {
        return (None, None);
    };
    let mut slot = raw.lock();
    if slot.as_ref().is_none_or(|a| a.key != key) {
        let decoded = if spec.b.kind == MiniPlayerBackgroundKind::Image {
            resolve.and_then(|f| f(key)).and_then(read)
        } else {
            match twilight_ui::resolve_image_source(key) {
                ImageSource::Resource(Resource::Path(p)) => read(p.to_path_buf()),
                ImageSource::Image(im) => image::load_from_memory(&im.bytes).ok(),
                _ => None,
            }
        };
        let image = decoded.map(|im| {
            let im = if im.width() > 2048 || im.height() > 2048 {
                im.thumbnail(2048, 2048)
            } else {
                im
            };
            Arc::new(im.into_rgba8())
        });
        *slot = Some(Decoded {
            key: key.to_owned(),
            avg: image.as_ref().and_then(|im| average(im)),
            image,
        });
    }
    let d = slot.as_ref().unwrap();
    (d.image.clone(), d.avg.clone())
}
fn layer(spec: &Spec, src: Option<&RgbaImage>, base: Rgb) -> RgbaImage {
    layer_with_blur(spec, src, base, 30.)
}
fn layer_with_blur(spec: &Spec, src: Option<&RgbaImage>, base: Rgb, cover_blur: f32) -> RgbaImage {
    let b = &spec.b;
    let cover = b.kind == MiniPlayerBackgroundKind::Cover;
    let w = spec.w;
    let h = spec.h;
    let blur = if cover { cover_blur } else { b.blur };
    let pad = if cover { 48. } else { blur * 2. + 4. };
    let pad = (pad * spec.scale).round() as u32;
    let (iw, ih) = (w + 2 * pad, h + 2 * pad);
    let mut bitmap = RgbaImage::new(iw, ih);
    let a = b.gradient_angle.to_radians();
    let (gx, gy) = (a.sin(), -a.cos());
    let span = (gx.abs() * iw as f32 + gy.abs() * ih as f32).max(1.);
    let c0 = rgb(&b.gradient_start);
    let c1 = rgb(&b.gradient_end);
    let solid = rgb(&b.solid_color);
    let texture = src.map(|im| {
        let sx = iw as f32 / im.width() as f32;
        let sy = ih as f32 / im.height() as f32;
        let scale = if !cover && b.image_fit == MiniPlayerImageFit::Contain {
            sx.min(sy)
        } else {
            sx.max(sy)
        };
        // Sample from the visible crop, not a potentially unbounded intermediate (e.g. panoramic art).
        let sw = im.width() as f32;
        let sh = im.height() as f32;
        (
            im,
            scale,
            (iw as f32 - sw * scale) * 0.5,
            (ih as f32 - sh * scale) * 0.5,
        )
    });
    for (x, y, p) in bitmap.enumerate_pixels_mut() {
        let pos = (x as f32 + 0.5, y as f32 + 0.5);
        let c = if let Some((im, scale, left, top)) = texture {
            let x = (pos.0 - left) / scale - 0.5;
            let y = (pos.1 - top) / scale - 0.5;
            if x >= -0.5 && y >= -0.5 && x < im.width() as f32 - 0.5 && y < im.height() as f32 - 0.5
            {
                let pixel = imageops::sample_bilinear(
                    im,
                    ((x + 0.5) / im.width() as f32).clamp(0., 1.),
                    ((y + 0.5) / im.height() as f32).clamp(0., 1.),
                )
                .unwrap_or(Rgba([0, 0, 0, 0]));
                mix(
                    base,
                    [pixel[0] as f32, pixel[1] as f32, pixel[2] as f32],
                    pixel[3] as f32 / 255.,
                )
            } else {
                base
            }
        } else if b.kind == MiniPlayerBackgroundKind::Gradient {
            mix(
                c0,
                c1,
                0.5 + ((pos.0 - iw as f32 * 0.5) * gx + (pos.1 - ih as f32 * 0.5) * gy) / span,
            )
        } else if b.kind == MiniPlayerBackgroundKind::Solid {
            solid
        } else {
            base
        };
        *p = Rgba([c[0] as u8, c[1] as u8, c[2] as u8, 255]);
    }
    // A uniform solid and a linear ramp are unchanged by a normalized blur away from boundaries.
    let bitmap = if texture.is_some() && blur > 0. {
        imageops::fast_blur(&bitmap, blur * spec.scale)
    } else {
        bitmap
    };
    imageops::crop_imm(&bitmap, pad, pad, w, h).to_image()
}
fn raster(spec: &Spec, src: Option<&RgbaImage>, avg: Option<&str>) -> RgbaImage {
    let b = &spec.b;
    let cover = b.kind == MiniPlayerBackgroundKind::Cover;
    let base = rgb(if cover {
        avg.unwrap_or("#0a0c10")
    } else {
        &b.fallback_color
    });
    let accent = rgb(&spec.track);
    let mut out = layer(spec, src, base);
    let overlay = rgb(&b.overlay_color);
    let (w, h) = (spec.w as f32, spec.h as f32);
    for (x, y, p) in out.enumerate_pixels_mut() {
        let x = (x as f32 + 0.5) / w;
        let y = (y as f32 + 0.5) / h;
        let src = [p[0] as f32, p[1] as f32, p[2] as f32];
        let c = if cover {
            let c = mix(filtered(src, 1., 1.15), base, 0.58);
            let r1 = ((x - 0.18) * w).hypot((y - 0.26) * h);
            let r2 = ((x - 0.88) * w).hypot((y - 0.20) * h);
            let c = mix(
                c,
                [255.; 3],
                0.096 * (1. - r2 / (0.26 * (0.88 * w).hypot(0.8 * h))).max(0.),
            );
            mix(
                c,
                accent,
                0.096 * (1. - r1 / (0.42 * (0.82 * w).hypot(0.74 * h))).max(0.),
            )
        } else {
            let c = mix(
                base,
                filtered(src, b.brightness / 100., b.saturation / 100.),
                b.opacity / 100.,
            );
            let c = mix(
                mix(c, base, spec.surface / 100. - 0.4),
                overlay,
                b.overlay_opacity / 100.,
            );
            let c = mix(
                c,
                accent,
                0.16 * (1. - ((x - 1.) / 0.9).hypot((y - 1.1) / 1.2) / 0.64).max(0.),
            );
            mix(
                c,
                accent,
                0.30 * (1. - (x / 1.2).hypot(y / 1.4) / 0.58).max(0.),
            )
        };
        *p = Rgba([
            c[2].round() as u8,
            c[1].round() as u8,
            c[0].round() as u8,
            255,
        ]); // GPUI RenderImage buffer is BGRA.
    }
    out
}
type Texture = Option<Arc<RenderImage>>;
fn cover_motion_textures(spec:&Spec,src:Option<&RgbaImage>,avg:Option<&str>)->(Texture,Texture){
    if spec.b.kind!=MiniPlayerBackgroundKind::Cover {return(None,None)}
    let base=rgb(avg.unwrap_or("#0a0c10"));
    let pack=|im|Some(Arc::new(RenderImage::new(vec![Frame::new(im)])));
    let moving=src.and_then(|im|{
        let mut picture=layer_with_blur(spec,Some(im),base,18.);
        for p in picture.pixels_mut(){let v=filtered([p[0] as f32,p[1] as f32,p[2] as f32],1.,1.15);*p=Rgba([v[2].round()as u8,v[1].round()as u8,v[0].round()as u8,255]);}
        pack(picture)
    });
    // CSS overlay is a sibling above BOTH background sources, not a tint
    // baked individually into each fading texture.
    let accent=rgb(&spec.track); let(w,h)=(spec.w as f32,spec.h as f32);
    let overlay=RgbaImage::from_fn(spec.w,spec.h,|x,y|{
        let(x,y)=(x as f32+0.5,y as f32+0.5);
        let r1=(x-w*0.18).hypot(y-h*0.26);let r2=(x-w*0.88).hypot(y-h*0.20);
        let a=0.096*(1.-r1/(0.42*(0.82*w).hypot(0.74*h))).max(0.);
        let b=0.096*(1.-r2/(0.26*(0.88*w).hypot(0.8*h))).max(0.);
        let alpha=1.-(1.-0.58)*(1.-a)*(1.-b);
        let v=std::array::from_fn::<_,3,_>(|i|((accent[i]*a+255.*b*(1.-a)+base[i]*0.58*(1.-b)*(1.-a))/alpha).round()as u8);
        Rgba([v[2],v[1],v[0],(255.*alpha).round()as u8])
    });
    (moving,pack(overlay))
}
impl MiniPlayerWindow {
    pub(super) fn paint_material(&mut self, mut d: Div, radius:f32, w:&mut Window,cx:&mut Context<Self>)->Div {
        let now=meta_swap::clock(cx);
        let m=&mut self.material;
        let Some(spec)=&m.wanted else{return d};
        let ready=m.shown.as_ref()==Some(spec);
        let cover_mode=spec.b.kind==MiniPlayerBackgroundKind::Cover;
        let has_cover=cover_mode && spec.cover.is_some() && (!ready || m.moving.is_some());
        let key=if has_cover {m.backdrop.key(self.state.track.as_ref().map_or("empty",|t|t.id.as_str()),spec.cover.as_deref())}else{art_swap::Key("background".into(),None)};
        let moving=if cover_mode {m.moving.clone()}else{m.texture.clone()};
        let(frames,active)=m.backdrop.update(key,moving,now,art_swap::Kind::Backdrop,self.motion_mode);
        #[cfg(feature="visual-tests")] art_swap::record("mini-backdrop-swap",&frames,active,cx);
        let tile=|im,alpha|gpui::img(gpui::ImageSource::Render(im)).absolute().inset_0().size_full().rounded(px(radius)).object_fit(gpui::ObjectFit::Fill).opacity(alpha);
        if active {
            if w.is_visible(){w.request_animation_frame();}
            for f in &frames {if let Some(v)=f.data.clone(){d=d.child(tile(v,f.alpha));}}
            if cover_mode && let Some(v)=m.overlay.clone(){d=d.child(tile(v,1.));}
        }else if let Some(im)=m.texture.clone(){d=d.child(tile(im,1.));}
        m.retired.retain(|im|{
            if frames.iter().any(|v|v.data.as_ref().is_some_and(|t|t.id==im.id)){true}else{cx.drop_image(im.clone(),None);false}
        });
        d
    }
    /// Whether the displayed background belongs to the current window size and preferences.
    pub fn background_ready(&self) -> bool {
        !self.material.busy && self.material.texture.is_some()
            && self.material.shown.is_some()
            && self.material.shown == self.material.wanted
    }

    pub(super) fn prepare_material(
        &mut self,
        profile: &MiniPlayerThemeProfile,
        width: f32,
        height: f32,
        locale: twilight_ui::UiLocale,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let b = &profile.background;
        let cover = self
            .state
            .track
            .as_ref()
            .and_then(|t| t.cover.clone().or_else(|| t.cover_source.clone()));
        let scale = if b.blur == 0. && b.kind == MiniPlayerBackgroundKind::Image {
            w.scale_factor().min(2.)
        } else {
            1.
        };
        let spec = Spec {
            w: (width * scale).round().max(1.) as u32,
            h: (height * scale).round().max(1.) as u32,
            scale,
            b: b.clone(),
            surface: profile.appearance.surface_opacity,
            track: if b.kind != MiniPlayerBackgroundKind::Cover
                && profile.appearance.accent_mode == MiniPlayerAccentMode::Custom
            {
                profile.appearance.accent_color.clone()
            } else {
                self.state.dominant_color.clone()
            },
            cover,
        };
        if !self.material.observed {
            cx.on_release(|this, cx| {
                if let Some(tex) = this.material.texture.take() {
                    cx.drop_image(tex, None)
                }
                for im in this.material.retired.drain(..).chain(this.material.moving.take()).chain(this.material.overlay.take()){cx.drop_image(im,None);}
            })
            .detach();
            self.material.observed = true;
        }
        if self
            .material
            .shown
            .as_ref()
            .is_some_and(|s| match (s.b.kind, spec.b.kind) {
                (MiniPlayerBackgroundKind::Cover, MiniPlayerBackgroundKind::Cover) => {
                    s.cover != spec.cover
                }
                (MiniPlayerBackgroundKind::Image, MiniPlayerBackgroundKind::Image) => {
                    s.b.image_url != spec.b.image_url
                }
                (from, to) => from != to,
            })
        {
            self.material.shown = None;
            self.material.average = None;
            self.material.error = None;
            self.material.retired.extend(self.material.texture.take());
            self.material.retired.extend(self.material.moving.take());
            self.material.retired.extend(self.material.overlay.take());
        }
        self.material.wanted = Some(spec.clone());
        if self.material.busy || self.material.shown.as_ref() == Some(&spec) {
            if self.material.error.is_some() {
                self.material.error = Some(
                    twilight_ui::l(
                        locale,
                        "背景图片不可用，请重新选择",
                        "Background image unavailable, please choose another",
                    )
                    .into(),
                );
            }
            return;
        }
        self.material.busy = true;
        let cache = self.material.raw.clone();
        let resolve = self.callbacks.resolve_image.clone();
        cx.spawn(async move |this, cx| {
            let (spec, texture, moving, overlay, average, missing) = cx
                .background_executor()
                .spawn(async move {
                    let (im, avg) = asset(&spec, &cache, resolve.as_deref());
                    let missing = spec.b.kind == MiniPlayerBackgroundKind::Image && im.is_none();
                    let data = raster(&spec, im.as_deref(), avg.as_deref());
                    let tex = Arc::new(RenderImage::new(vec![Frame::new(data)]));
                    let (moving,overlay)=cover_motion_textures(&spec,im.as_deref(),avg.as_deref());
                    (spec, tex, moving, overlay, avg, missing)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let m = &mut this.material;
                m.busy = false;
                if m.wanted.as_ref() == Some(&spec) {
                    m.retired.extend(m.texture.replace(texture));
                    m.retired.extend(std::mem::replace(&mut m.moving,moving));
                    m.retired.extend(std::mem::replace(&mut m.overlay,overlay));
                    m.average = if spec.b.kind == MiniPlayerBackgroundKind::Cover {
                        average
                    } else {
                        None
                    };
                    m.error = missing.then(|| {
                        twilight_ui::l(
                            locale,
                            "背景图片不可用，请重新选择",
                            "Background image unavailable, please choose another",
                        )
                        .into()
                    });
                    m.shown = Some(spec);
                }
                cx.notify()
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn spec() -> Spec {
        let mut b = MiniPlayerSettings::default().active_profile().background;
        b.blur = 0.;
        b.saturation = 100.;
        b.brightness = 100.;
        b.opacity = 100.;
        b.overlay_opacity = 0.;
        Spec {
            b,
            w: 32,
            h: 32,
            scale: 1.,
            surface: 40.,
            track: "#000000".into(),
            cover: None,
        }
    }
    #[test]
    fn image_fit_keeps_letterboxing_and_alpha() {
        let mut s = spec();
        s.b.kind = MiniPlayerBackgroundKind::Image;
        s.b.image_fit = MiniPlayerImageFit::Contain;
        let image = RgbaImage::from_pixel(12, 4, Rgba([240, 50, 10, 255]));
        let base = [12., 20., 24.];
        let fit = layer(&s, Some(&image), base);
        assert_eq!(fit.get_pixel(16, 0).0, [12, 20, 24, 255]);
        assert_eq!(fit.get_pixel(16, 16).0, [240, 50, 10, 255]);
        s.b.image_fit = MiniPlayerImageFit::Cover;
        assert_eq!(
            layer(&s, Some(&image), base).get_pixel(16, 0).0,
            [240, 50, 10, 255]
        );
        assert_eq!(average(&image).as_deref(), Some("#f0320a"));
        assert_eq!(average(&RgbaImage::new(2, 2)), None);
    }
    #[test]
    fn gradient_orientation_and_native_bgra_are_not_interchangeable() {
        let mut s = spec();
        s.b.kind = MiniPlayerBackgroundKind::Gradient;
        s.b.gradient_angle = 90.;
        s.b.gradient_start = "#000000".into();
        s.b.gradient_end = "#ff0000".into();
        let im = layer(&s, None, [0.; 3]);
        assert!(im.get_pixel(30, 16)[0] > im.get_pixel(1, 16)[0] + 120);
        assert_eq!(im.get_pixel(16, 3), im.get_pixel(16, 28));
        s.b.kind = MiniPlayerBackgroundKind::Solid;
        s.b.solid_color = "#cc6020".into();
        assert_eq!(
            raster(&s, None, None).get_pixel(19, 15).0,
            [32, 96, 204, 255]
        );
    }
}
