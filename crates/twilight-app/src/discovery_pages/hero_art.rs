//! GPUI's bitmap primitive is axis-aligned; bake the three transformed album sleeves and the
//! CSS radial wash once, off the render thread. The pictures come from the shared artwork broker.
use super::*;
use gpui::{ImageSource, RenderImage, Resource};
use image::{DynamicImage, Frame, Rgba, RgbaImage, imageops::FilterType};
#[derive(Clone, PartialEq)]
struct Key {
    w: u16,
    h: u16,
    present: bool,
    dark: bool,
    base:[u8;3],
    tint: u32,
    pictures: Vec<(String, bool)>,
    separate_sleeves:bool,
}
#[derive(Default)]
pub(super) struct Hero {
    key: Option<Key>,
    pub measured:Option<u16>,
    #[cfg(windows)] pub collage:Option<Entity<crate::streaming_components::legacy_collage::Collage>>,
    pub image: Option<Arc<RenderImage>>,
}
enum Picture {
    File(std::path::PathBuf),
    Bytes(Arc<gpui::Image>),
}
impl Picture {
    fn decode(self) -> Option<DynamicImage> {
        match self {
            Self::File(path) => image::open(path).ok(),
            Self::Bytes(bytes) => image::load_from_memory(&bytes.bytes).ok(),
        }
    }
}
fn triple(c: u32) -> [f32; 3] {
    [
        ((c >> 16) & 255) as f32,
        ((c >> 8) & 255) as f32,
        (c & 255) as f32,
    ]
}
fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}
struct Sleeve {
    img: RgbaImage,
    cx: f32,
    cy: f32,
    size: f32,
    cos: f32,
    sin: f32,
}
fn render(k: Key, sources: Vec<Option<Picture>>) -> Arc<RenderImage> {
    if k.separate_sleeves{return ambient(&k,sources.into_iter().next().flatten().and_then(Picture::decode))}
    let w = k.w as f32;
    let h = k.h as f32;
    let aw = (w * 0.476).min(620.);
    let left = w - aw;
    let sz = (w * 0.20).clamp(125., 216.);
    let mut layers = Vec::new();
    for (i, pic) in sources.into_iter().enumerate().rev() {
        let Some(pic) = pic.and_then(Picture::decode) else {
            continue;
        };
        let (cx, cy, size, angle) = if k.present {
            match i {
                0 => (left + aw * 0.48, h * 0.48, sz, -8f32),
                1 => (
                    left + aw * 0.48 + 0.33 * sz,
                    h * 0.48 + 0.10 * sz,
                    sz * 0.88,
                    12.,
                ),
                _ => (
                    left + aw * 0.48 - 0.35 * sz,
                    h * 0.48 + 0.03 * sz,
                    sz * 0.80,
                    -22.,
                ),
            }
        } else {
            match i {
                0 => (left + aw * 0.46, h * 0.48, sz, -3.),
                1 => (left + aw * 0.72, h * 0.33, sz * 0.76, 5.),
                _ => (left + aw * 0.69, h * 0.73, sz * 0.63, -7.),
            }
        };
        let (sin, cos) = angle.to_radians().sin_cos();
        layers.push(Sleeve {
            img: pic
                .resize_to_fill(300, 300, FilterType::Triangle)
                .to_rgba8(),
            cx,
            cy,
            size,
            cos,
            sin,
        });
    }
    let base = if k.present {
        if k.dark {
            triple(0xdadad6)
        } else {
            triple(0x333332)
        }
    } else if k.dark {
        triple(0x1a1a1b)
    } else {
        triple(0xfaf9f6)
    };
    let tint = mix(
        if k.dark {
            triple(0xc0c1ba)
        } else {
            triple(0x52524f)
        },
        triple(k.tint),
        0.42,
    );
    let scale = 1.35;
    let surface = RgbaImage::from_fn(
        (w * scale).ceil() as u32,
        (h * scale).ceil() as u32,
        |xi, yi| {
            let (x, y) = ((xi as f32 + 0.5) / scale, (yi as f32 + 0.5) / scale);
            let r = (((x - w * 0.84) / (w * 0.88)).powi(2) + ((y - h * 0.30) / (h * 0.80)).powi(2))
                .sqrt();
            let mut color = if k.present {
                mix(base, tint, (1. - r).clamp(0., 1.))
            } else {
                base
            };
            if x > left && k.present {
                let d = (x - (left + aw * 0.51)).hypot(y - h * 0.5);
                for rad in [195., 152.5] {
                    let a = (1. - (d - rad).abs()).clamp(0., 1.) * 0.12;
                    color = mix(color, if k.dark { [15.; 3] } else { [246.; 3] }, a)
                }
            }
            if w > 530. {
                for layer in &layers {
                    let (dx, dy) = (x - layer.cx, y - layer.cy);
                    let sx = (dx * layer.cos + dy * layer.sin) / layer.size;
                    let sy = (-dx * layer.sin + dy * layer.cos) / layer.size;
                    let radius = 9.;
                    let qx = (sx.abs() - 0.5) * layer.size + radius;
                    let qy = (sy.abs() - 0.5) * layer.size + radius;
                    let sdf = qx.max(0.).hypot(qy.max(0.)) + qx.max(qy).min(0.) - radius;
                    if sdf > 0. && sdf < 13. {
                        color = mix(color, [0.; 3], 0.075 * (1. - sdf / 13.).powi(2));
                    }
                    if sdf > 1. {
                        continue;
                    }
                    let px = ((sx + 0.5) * 299.).clamp(0., 299.);
                    let py = ((sy + 0.5) * 299.).clamp(0., 299.);
                    let a = layer.img.get_pixel(px as u32, py as u32).0;
                    let b = layer
                        .img
                        .get_pixel((px.ceil() as u32).min(299), py as u32)
                        .0;
                    let c = layer
                        .img
                        .get_pixel(px as u32, (py.ceil() as u32).min(299))
                        .0;
                    let d = layer
                        .img
                        .get_pixel((px.ceil() as u32).min(299), (py.ceil() as u32).min(299))
                        .0;
                    let rgb = |v: [u8; 4]| [v[0] as f32, v[1] as f32, v[2] as f32];
                    let v = mix(
                        mix(rgb(a), rgb(b), px.fract()),
                        mix(rgb(c), rgb(d), px.fract()),
                        py.fract(),
                    );
                    color = mix(color, v, (0.5 - sdf).clamp(0., 1.) * a[3] as f32 / 255.);
                }
            }
            Rgba([
                color[2].round() as u8,
                color[1].round() as u8,
                color[0].round() as u8,
                255,
            ])
        },
    );
    Arc::new(RenderImage::new(vec![Frame::new(surface)]))
}
/// Original hero ambient: the leading cover, enlarged 136%, blurred before
/// saturating, then washed toward the card color with the two CSS gradients.
fn ambient(k:&Key,source:Option<DynamicImage>)->Arc<RenderImage>{
 let w=k.w as u32;let h=k.h as u32;let base=k.base.map(f32::from);
 let blurred=source.map(|s|{let bw=(w as f32*1.36/4.).ceil().max(1.) as u32;let bh=(h as f32*1.36/4.).ceil().max(1.) as u32;
     image::imageops::blur(&s.resize_to_fill(bw,bh,FilterType::Triangle).to_rgba8(),16.)
 });
 let theta=100f32.to_radians();let(dx,dy)=(theta.sin(),-theta.cos());let span=(w as f32*dx.abs()+h as f32*dy.abs()).max(1.);
 let image=RgbaImage::from_fn(w,h,|x,y|{
   let(u,v)=((x as f32+0.5)/w as f32,(y as f32+0.5)/h as f32);
   let mut c=base;
   if let Some(b)=&blurred{let bx=(((u+0.18)/1.36)*b.width() as f32).floor() as u32;let by=(((v+0.18)/1.36)*b.height() as f32).floor() as u32;
       let p=b.get_pixel(bx.min(b.width()-1),by.min(b.height()-1)).0;let clr=[p[0],p[1],p[2]].map(f32::from);let l=clr[0]*0.213+clr[1]*0.715+clr[2]*0.072;
       c=mix(base,clr.map(|n|(l+1.35*(n-l)).clamp(0.,255.)),0.5*p[3] as f32/255.);
   }
   c=mix(c,base,(1.-v/0.4).clamp(0.,1.)*0.3);
   let t=(0.5+((u-0.5)*w as f32*dx+(v-0.5)*h as f32*dy)/span).clamp(0.,1.);
   let alpha=if t<0.46{1.-0.18*t/0.46}else{0.82-0.52*(t-0.46)/0.54};
   let c=mix(c,base,alpha).map(|n|n.round() as u8);Rgba([c[2],c[1],c[0],255])
 });Arc::new(RenderImage::new(vec![Frame::new(image)]))
}
impl Pages {
    pub(super) fn request_hero(&mut self, width: f32, dark: bool, base:gpui::Hsla,separate_sleeves:bool, cx: &mut Context<Self>) {
        let Some(c) = self.scope.as_ref() else { return };
        if c.home_locked() || self.kind != Some(DiscoveryKind::Home) {
            return;
        }
        let Some(provider) = &c.active else { return };
        let present = provider
            .ui
            .as_ref()
            .is_some_and(|u| u.streaming_home.is_some());
        // ProviderMusicHome paints each sleeve independently so its CSS hero
        // surface and locally authored colors never become baked pixels.
        if present {
            return;
        }
        let n = if present {
            0
        } else {
            self.home
                .sections
                .iter()
                .position(|s| s.definition.id == "daily")
                .unwrap_or(0)
        };
        let Some(s) = self.home.sections.get(n) else {
            return;
        };
        let Some(rt) = self.rt.as_deref() else { return };
        let resolver = crate::library_projection::CoverResolver::new(rt);
        let mut seen = std::collections::HashSet::new();
        let items: Vec<_> = s
            .tracks
            .iter()
            .take(24)
            .filter_map(|t| {
                resolver
                    .provider_reference(t, &["coverSource", "cover"])
                    .filter(|v| seen.insert(v.clone()))
            })
            .collect();
        let mut inputs = vec![];
        let mut ids = vec![];
        for i in 0..items.len().min(3) {
            let first=if present{0}else{(self.collage/3 % items.len().div_ceil(3))*3};
            let origin=&items[(first+i)%items.len()];
            let uri = resolver.display(origin, twilight_core::ArtworkSize::Grid);
            ids.push((origin.clone(), uri.is_some()));
            inputs.push(uri);
        }
        let tint = provider
            .ui
            .as_ref()
            .and_then(|u| u.color.as_deref())
            .and_then(|s| u32::from_str_radix(s.trim_start_matches('#'), 16).ok())
            .unwrap_or(0x567dce);
        let k = Key {
            w: width.round().clamp(100., 1320.) as u16,
            h: self.hero.measured.unwrap_or(if present {
                328
            } else {
                width.mul_add(0.10, 235.).min(340.).round() as u16
            }),
            present,
            dark,
            base:{let c:gpui::Rgba=base.into();[c.r,c.g,c.b].map(|v|(v*255.).round() as u8)},
            tint,
            pictures: ids,
            separate_sleeves,
        };
        if self.hero.key.as_ref() == Some(&k) {
            return;
        }
        self.hero.key = Some(k.clone());
        let key = k.clone();
        #[cfg(windows)]
        if separate_sleeves {
            let sources=inputs.iter().flatten().cloned().collect::<Vec<_>>();
            let shell=self.shell.clone();
            if let Some(collage)=&self.hero.collage {collage.update(cx,|v,cx|v.set_sources(sources,cx))}
            else {self.hero.collage=Some(cx.new(|_|crate::streaming_components::legacy_collage::Collage::new(sources,shell)));}
        } else { self.hero.collage=None; }
        let src = inputs
            .into_iter().take(if separate_sleeves{1}else{3})
            .map(|u| {
                u.and_then(|u| match twilight_ui::resolve_image_source(&u) {
                    ImageSource::Resource(Resource::Path(p)) => {
                        Some(Picture::File(p.to_path_buf()))
                    }
                    ImageSource::Image(bytes) => Some(Picture::Bytes(bytes)),
                    _ => None,
                })
            })
            .collect();
        let work = cx
            .background_executor()
            .spawn(async move { render(k, src) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |s, cx| {
                if s.hero.key.as_ref() == Some(&key) {
                    s.hero.image = Some(result);
                    cx.notify()
                }
            });
        })
        .detach()
    }
}
