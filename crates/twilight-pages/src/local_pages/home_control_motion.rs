//! Dashboard button transitions preserve their CSS layout and actual child tree.
use gpui::{prelude::*, *};
use std::{cell::Cell, rc::Rc, time::Instant};
use twilight_ui::theme_cx::CubicBezier;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Pose { pub scale: f32, pub y: f32 }
impl Default for Pose { fn default() -> Self { Self { scale: 1., y: 0. } } }

pub(super) struct Motion {
    pub hovered: bool,
    pub pressed: bool,
    from: Pose,
    target: Pose,
    started: Instant,
    colors: Option<Colors>,
}
struct Colors { from: [Rgba; 3], target: [Rgba; 3], started: Instant }
impl Default for Motion {
    fn default() -> Self { Self { hovered: false, pressed: false, from: Pose::default(), target: Pose::default(), started: Instant::now(), colors: None } }
}
fn mix(a: Rgba, b: Rgba, p: f32) -> Rgba {
    // Original Chromium transition samples use Oklab; endpoints remain sRGB.
    if p<=0. {return a;} if p>=1. {return b;}
    let lab=|c:Rgba| {
        let linear=|v:f32| if v<=0.04045 {v/12.92}else{((v+0.055)/1.055).powf(2.4)};
        let (r,g,b)=(linear(c.r),linear(c.g),linear(c.b));
        let l=(0.4122214708*r+0.5363325363*g+0.0514459929*b).cbrt();
        let m=(0.2119034982*r+0.6806995451*g+0.1073969566*b).cbrt();
        let s=(0.0883024619*r+0.2817188376*g+0.6299787005*b).cbrt();
        [0.2104542553*l+0.7936177850*m-0.0040720468*s,1.9779984951*l-2.4285922050*m+0.4505937099*s,0.0259040371*l+0.7827717662*m-0.8086757660*s]
    };
    let al=lab(a);let bl=lab(b);
    let alpha = a.a + (b.a-a.a)*p;
    let channel = |a: f32, b: f32| if alpha > 0. { (a + (b-a)*p)/alpha } else { 0. };
    let [ll,aa,bb]=std::array::from_fn(|i|channel(al[i]*a.a,bl[i]*b.a));
    let l=(ll+0.3963377774*aa+0.2158037573*bb).powi(3);
    let m=(ll-0.1055613458*aa-0.0638541728*bb).powi(3);
    let s=(ll-0.0894841775*aa-1.2914855480*bb).powi(3);
    let srgb=|v:f32| if v<=0.0031308 {12.92*v}else{1.055*v.powf(1./2.4)-0.055};
    Rgba {r:srgb(4.0767416621*l-3.3077115913*m+0.2309699292*s).clamp(0.,1.),g:srgb(-1.2684380046*l+2.6097574011*m-0.3413193965*s).clamp(0.,1.),b:srgb(-0.0041960863*l-0.7034186147*m+1.7076147010*s).clamp(0.,1.),a:alpha}
}
impl Motion {
    pub fn sample(&mut self, target: Pose, colors: [Hsla; 3], seconds: f32, curve: CubicBezier, animate: bool) -> (Pose, [Hsla; 3], bool) {
        let now = Instant::now();
        let progress = |start: Instant| if animate && seconds > 0. { (now.duration_since(start).as_secs_f32()/seconds).min(1.) } else { 1. };
        let t = progress(self.started);
        let p = curve.sample(t);
        let mut pose = Pose { scale: self.from.scale+(self.target.scale-self.from.scale)*p, y: self.from.y+(self.target.y-self.from.y)*p };
        let changed = self.target != target;
        if changed { self.from=pose; self.target=target; self.started=now; }
        if !animate { pose=target; self.from=target; }
        let target_colors = colors.map(Into::into);
        let c = self.colors.get_or_insert(Colors { from: target_colors, target: target_colors, started: now });
        let ct = progress(c.started);
        let cp = CubicBezier {x1:0.25,y1:0.1,x2:0.25,y2:1.}.sample(ct);
        let mut sampled = std::array::from_fn(|i|mix(c.from[i],c.target[i],cp));
        let color_changed = c.target != target_colors;
        if color_changed { c.from=sampled; c.target=target_colors; c.started=now; }
        if !animate { sampled=target_colors; c.from=target_colors; }
        (pose, sampled.map(Into::into), animate && (changed || color_changed || (t<1. && self.from!=self.target) || (ct<1. && c.from!=c.target)))
    }
}

pub(super) struct Control {
    pub child: AnyElement,
    pub pose: Rc<Cell<Pose>>,
    pub id: String,
}
impl Element for Control {
    type RequestLayoutState=(); type PrepaintState=();
    fn id(&self)->Option<ElementId>{None}
    fn source_location(&self)->Option<&'static std::panic::Location<'static>>{None}
    fn request_layout(&mut self,_:Option<&GlobalElementId>,_:Option<&InspectorElementId>,w:&mut Window,cx:&mut App)->(LayoutId,()){(self.child.request_layout(w,cx),())}
    fn prepaint(&mut self,_:Option<&GlobalElementId>,_:Option<&InspectorElementId>,_:Bounds<Pixels>,_:&mut (),w:&mut Window,cx:&mut App){self.child.prepaint(w,cx);}
    fn paint(&mut self,_:Option<&GlobalElementId>,_:Option<&InspectorElementId>,bounds:Bounds<Pixels>,_:&mut (),_:&mut (),w:&mut Window,cx:&mut App){
        let pose=self.pose.get();
        let painted_size=bounds.size.map(|v|v*pose.scale);
        let painted=Bounds::new(bounds.center()-Point::from(painted_size.map(|v|v/2.))+point(px(0.),px(pose.y)),painted_size);
        twilight_ui::audit::record(format!("home-control-paint-{}",self.id),vec![painted],cx);
        w.paint_transformed_layer(bounds.center(),pose.scale,point(px(0.),px(pose.y)),|w|self.child.paint(w,cx));
    }
}
