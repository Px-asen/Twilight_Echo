//! The legacy station tile has three small, independently transformed jackets.
//! Keep their 2px rim, rounded cover clip and shadow in the same coordinates.
use gpui::{prelude::*, *};
#[derive(IntoElement)]
pub(crate) struct Stack {
    pub id: usize,
    pub urls: Vec<String>,
    pub compact: bool,
    pub hover: f32,
    pub paper: Hsla,
    pub ink: Hsla,
    pub primary: Hsla,
    pub cyan: Hsla,
    pub dark: bool,
    pub radar: bool,
}
impl RenderOnce for Stack {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        #[cfg(windows)]
        use twilight_gpu_fx::cover_mipmap::CoverMipmapCache;
        use twilight_ui::cover_sampling::CoverAnimation;
        let (width, height, side) = if self.compact {
            (80., 60., 50.)
        } else {
            (96., 72., 60.)
        };
        let id = self.id;
        let t = self.hover;
        let mut base = div().relative().w(px(width)).h(px(height)).flex_shrink_0();
        let placeholder = self.urls.is_empty();
        let urls = if placeholder {
            let signature = (
                self.compact,
                self.radar,
                self.primary.to_rgb(),
                self.cyan.to_rgb(),
                self.ink.to_rgb(),
            );
            let make = || placeholder_uri(side, self.primary, self.cyan, self.ink, self.radar);
            let held = w.use_keyed_state(
                SharedString::from(format!("station-empty-{id}")),
                cx,
                |_, _| (signature, make()),
            );
            if held.read(cx).0 != signature {
                held.update(cx, |s, _| *s = (signature, make()));
            }
            vec![held.read(cx).1.clone()]
        } else {
            self.urls
        };
        #[cfg(windows)]
        let native = twilight_ui::cover_sampling::cover_mipmap_enabled(w);
        #[cfg(not(windows))]
        let native = false;
        let mut layers = vec![];
        for (i, url) in urls.iter().take(3).enumerate().rev() {
            let angle = [0., 5., -6.][i] + [-4., 3., -3.][i] * t;
            let scale = [1., 0.94, 0.88][i];
            let y_shift = [-2., -3., -2.][i] * t * scale;
            let angle_r: f32 = angle * std::f32::consts::PI / 180.;
            let (sin, cos) = angle_r.sin_cos();
            let x = if self.compact {
                [0., 18., 34.][i]
            } else {
                [0., 22., 42.][i]
            };
            let center = [
                x + side / 2. - sin * y_shift,
                [6., 0., 10.][i] + side / 2. + cos * y_shift,
            ];
            let sprite = super::home_artwork::station_sprite(
                url,
                native,
                side,
                if native { 0. } else { angle },
                if native { 1. } else { scale },
                self.paper,
                self.ink,
                self.dark,
                w,
                cx,
            );
            #[cfg(windows)]
            let gpu = {
                let state = w.use_keyed_state(
                    SharedString::from(format!("station-{id}-mips-{i}")),
                    cx,
                    |_, _| {
                        (
                            CoverMipmapCache::default(),
                            CoverMipmapCache::default(),
                            CoverAnimation::default(),
                        )
                    },
                );
                let src = twilight_ui::resolve_image_source(url);
                let data = match src.use_data(None, w, cx) {
                    Some(Ok(im)) => Some(im),
                    Some(Err(_)) => ImageSource::Image(super::css::default_cover(self.dark))
                        .use_data(None, w, cx)
                        .and_then(Result::ok),
                    None => None,
                }
                .filter(|im| im.frame_count() > 0)
                .map(|im| {
                    let frame = state.update(cx, |(_, _, clock), cx| clock.frame(&im, w, cx));
                    (im, frame)
                });
                (state.read(cx).0.clone(), state.read(cx).1.clone(), data)
            };
            #[cfg(not(windows))]
            let gpu = ();
            layers.push((i, center, angle, scale, sprite, gpu));
        }
        base=base.child(canvas(|_,_,_|(),move|b,_,w,cx|{let mut audit=vec![];for (i,c,angle,scale,sprite,gpu)in layers{
   let center=b.origin+point(px(c[0]),px(c[1]));let clip=w.content_mask().bounds;
   #[cfg(windows)] if native{if let Some((im,extent))=sprite.as_ref(){super::legacy_collage::paint_cover(im,0,gpu.1,clip,center,*extent*scale,0.,angle,1.,w)}if let Some((im,frame))=gpu.2{super::legacy_collage::paint_cover(&im,frame,gpu.0,clip,center,side*scale,12.*scale,angle,1.,w)}}
   if !native&&let Some((im,extent))=sprite{let dest=Bounds::centered_at(center,size(px(extent),px(extent)));let _=w.paint_image(dest,dest,Corners::default(),im,0,false);}
   audit.push(serde_json::json!({"index":i,"center":[center.x.as_f32(),center.y.as_f32()],"angle":angle,"scale":scale,"side":side}));}
   if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(){cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(format!("station-art-{id}"),serde_json::json!({"hover":t,"placeholder":placeholder,"layers":audit}).to_string());}
  }).size_full());
        base
    }
}

/// The original PrimeIcons artwork (MIT; resources/font/PrimeIcons-LICENSE)
/// shares the exact sleeve transform, paper rim and shadow with a real cover.
fn placeholder_uri(side: f32, primary: Hsla, cyan: Hsla, ink: Hsla, radar: bool) -> String {
    let raw = if radar {
        include_str!("../../assets/streaming/send.svg")
    } else {
        include_str!("../../assets/streaming/compass.svg")
    };
    let paths = raw
        .split_once('>')
        .unwrap()
        .1
        .rsplit_once("</svg>")
        .unwrap()
        .0;
    let wire = |c: gpui::Rgba| {
        format!(
            "#{:02x}{:02x}{:02x}",
            (c.r * 255.).round() as u8,
            (c.g * 255.).round() as u8,
            (c.b * 255.).round() as u8
        )
    };
    let a = primary.to_rgb();
    let b = cyan.to_rgb();
    let i = ink.to_rgb();
    let fg = if radar {
        gpui::Rgba {
            r: b.r * 0.78 + i.r * 0.22,
            g: b.g * 0.78 + i.g * 0.22,
            b: b.b * 0.78 + i.b * 0.22,
            a: 1.,
        }
    } else {
        a
    };
    let offset = (side - 22.) / 2.;
    let xml = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="240" height="240" viewBox="0 0 {side} {side}"><defs><linearGradient id="wash" x2="1" y2="1"><stop stop-color="{}" stop-opacity=".12"/><stop offset="1" stop-color="{}" stop-opacity=".12"/></linearGradient></defs><rect width="100%" height="100%" fill="url(#wash)"/><g transform="translate({offset} {offset}) scale(.9166667)" fill="{}">{paths}</g></svg>"##,
        wire(a),
        wire(b),
        wire(fg)
    );
    let escaped = xml.bytes().map(|b| format!("%{b:02x}")).collect::<String>();
    format!("data:image/svg+xml,{escaped}")
}
