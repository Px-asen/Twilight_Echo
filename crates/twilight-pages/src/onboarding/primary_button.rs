//! The welcome CTA keeps the accessible button stationary while its printed
//! surface breathes, lifts and presses. Hover pauses the shadow's existing clock.
use super::*;
use gpui::{prelude::*, *};
use std::{panic::Location, time::Instant};
use twilight_ui::CubicBezier;
#[derive(Clone, Copy)]
struct Channel {
    from: f32,
    to: f32,
    at: Instant,
    ms: f32,
}
impl Channel {
    fn rest(v: f32, at: Instant) -> Self {
        Self {
            from: v,
            to: v,
            at,
            ms: 0.,
        }
    }
    fn at(self, now: Instant, curve: CubicBezier) -> f32 {
        if self.ms <= 0. {
            return self.to;
        }
        let p = curve.sample((now - self.at).as_secs_f32() * 1000. / self.ms);
        self.from + (self.to - self.from) * p
    }
    fn target(&mut self, to: f32, now: Instant, ms: f32, curve: CubicBezier) {
        if ms <= 0. {
            *self = Self::rest(to, now);
            return;
        }
        if self.to != to {
            let v = self.at(now, curve);
            let distance = (to - v).abs();
            *self = Self {
                from: v,
                to,
                at: now,
                ms: ms * distance.min(1.),
            };
        }
    }
}
struct Feedback {
    session: u64,
    over: bool,
    down: bool,
    last: Instant,
    age: f32,
    running: bool,
    h: Channel,
    s: Channel,
    p: Channel,
}
fn state(w: &mut Window, cx: &mut App) -> Rc<RefCell<Feedback>> {
    w.use_keyed_state("welcome-primary-feedback", cx, |_, _| {
        let now = Instant::now();
        Rc::new(RefCell::new(Feedback {
            session: 0,
            over: false,
            down: false,
            last: now,
            age: 0.,
            running: false,
            h: Channel::rest(0., now),
            s: Channel::rest(0., now),
            p: Channel::rest(0., now),
        }))
    })
    .read(cx)
    .clone()
}
pub(super) fn bind(e: Stateful<Div>, w: &mut Window, cx: &mut App) -> Stateful<Div> {
    let over = state(w, cx);
    let press = over.clone();
    let up = over.clone();
    let outside = over.clone();
    e.on_hover(move |b, w, _| {
        over.borrow_mut().over = *b;
        w.refresh()
    })
    .on_mouse_down(MouseButton::Left, move |_, w, _| {
        press.borrow_mut().down = true;
        w.refresh()
    })
    .on_mouse_up(MouseButton::Left, move |_, w, _| {
        up.borrow_mut().down = false;
        w.refresh()
    })
    .on_mouse_up_out(MouseButton::Left, move |_, w, _| {
        outside.borrow_mut().down = false;
        w.refresh()
    })
}
const SHEEN:&[u8]=br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 113 48" width="113" height="48" preserveAspectRatio="none"><defs><linearGradient id="g" gradientUnits="userSpaceOnUse" x1="-1.09" y1="3.04" x2="114.09" y2="44.96"><stop offset=".3" stop-color="white" stop-opacity="0"/><stop offset=".5" stop-color="white" stop-opacity=".35"/><stop offset=".7" stop-color="white" stop-opacity="0"/></linearGradient></defs><rect width="113" height="48" fill="url(#g)"/></svg>"#;
static SHEEN_IMAGE:std::sync::LazyLock<std::sync::Arc<gpui::Image>>=std::sync::LazyLock::new(||std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Svg,SHEEN.to_vec())));
pub(super) fn button(u: &Ui<'_>, label: &str, on: bool, w: &mut Window, cx: &mut App) -> Div {
    let flags = state(w, cx);
    let mut f = flags.borrow_mut();
    let now = Instant::now();
    if f.session != u.m.session {
        f.session = u.m.session;
        f.age = 0.;
        f.last = now;
        f.running = false;
        f.over = false;
        f.down = false;
    }
    let m = &u.m.live;
    let motion = m["motionPreference"] != "off"
        && m["motionPreference"] != "reduced"
        && !(m["motionPreference"] == "system" && m["reducedMotion"] == true);
    let tokens = &ActiveThemeState::global(cx).runtime.css_variables;
    let curve = |name: &str, values: [f32; 4]| {
        tokens
            .get(name)
            .map(|v| twilight_ui::theme_cx::parse_css_easing(v))
            .unwrap_or(CubicBezier {
                x1: values[0],
                y1: values[1],
                x2: values[2],
                y2: values[3],
            })
    };
    let ms = |name: &str, v: f32| {
        if motion {
            tokens
                .get(name)
                .and_then(|s| s.trim().strip_suffix("ms")?.parse().ok())
                .unwrap_or(v)
        } else {
            0.
        }
    };
    let soft = curve("--te-ease-soft", [0.4, 0., 0.2, 1.]);
    let quint = curve("--te-ease-out-quint", [0.22, 1., 0.36, 1.]);
    let enter = curve("--te-ease-enter", [0.22, 1., 0.36, 1.]);
    let min_scale = tokens
        .get("--te-motion-press-scale")
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(0.97);
    let hover = on && f.over;
    let down = on && f.down;
    if f.running {
        let elapsed=now-f.last; f.age+=elapsed.as_secs_f32()*1000.;
    }
    f.last = now;
    f.running = motion && !hover && w.is_visible();
    let h = f32::from(hover as u8);
    let p = f32::from(down as u8);
    f.h.target(h, now, ms("--te-motion-hover", 160.), soft);
    f.s.target(h, now, if motion { 600. } else { 0. }, quint);
    f.p.target(
        p,
        now,
        if down {
            ms("--te-motion-press", 90.)
        } else {
            ms("--te-motion-hover", 160.)
        },
        soft,
    );
    let lift = f.h.at(now, soft);
    let sweep = f.s.at(now, quint);
    let pressed = f.p.at(now, soft);
    let n = (f.age / 3600.) % 2.;
    let breath = enter.sample(if n <= 1. { n } else { 2. - n });
    let bright = |c: Hsla| {
        let mut c = c.to_rgb();
        let k = 1. + 0.06 * lift;
        c.r = (c.r * k).min(1.);
        c.g = (c.g * k).min(1.);
        c.b = (c.b * k).min(1.);
        Hsla::from(c)
    };
    let a = bright(u.accent);
    let ink = bright(color(if u.dark { 0x16130c } else { 0xffffff }));
    let scale = if motion {
        1. - (1. - min_scale) * pressed
    } else {
        1.
    };
    let y = if motion {
        -2. * lift * (1. - pressed)
    } else {
        0.
    };
    let alpha = if !on { 0.4 } else { 1. - 0.2 * pressed };
    let arrow = if motion { 3. * lift } else { 0. };
    let shadow_phase = if motion { breath } else { 0.15 };
    if f.running || (w.is_visible() && (lift != h || sweep != h || pressed != p)) {
        w.request_animation_frame()
    }
    if cx
        .try_global::<twilight_ui::audit::NativeUiAudit>()
        .is_some()
    {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("welcome-primary".into(),json!({"hover":hover,"pressed":down,"enabled":on,"sweep":sweep,"y":y,"scale":scale,"alpha":alpha,"arrow":arrow,"breath":breath,"age":f.age}).to_string());
    }
    drop(f);
    let sheen=gpui::ImageSource::Image(SHEEN_IMAGE.clone()).use_data(None,w,cx).and_then(Result::ok);
    let ink_node = row()
        .relative()
        .justify_center()
        .min_h(px(48.))
        .px(px(30.))
        .gap(px(8.))
        .rounded_full()
        .overflow_hidden()
        .outset_shadow_cutout()
        .bg(linear_gradient(
            135.,
            linear_color_stop(a, 0.),
            linear_color_stop(a.opacity(0.82), 1.),
        ))
        .shadow(vec![shadow(
            u.accent.opacity(0.32 + 0.2 * shadow_phase),
            10. + 2. * shadow_phase,
            // GPUI takes Gaussian sigma, while CSS box-shadow specifies the blur radius.
            0.5 * (30. + 10. * shadow_phase),
            0.,
        )])
        .when_some(sheen.filter(|_|motion && sweep>0. && sweep<1.), |d,image| {
            // Move the texture inside a stationary rounded mask. Rectangular
            // overflow clipping alone lets the glint escape the capsule ends.
            d.child(canvas(|_,_,_|(),move|bounds,_,w,_|{
                let b=Bounds::new(bounds.origin+point(bounds.size.width*(-1.3+2.6*sweep),px(0.)),bounds.size);
                if let Err(e)=w.paint_image(bounds,b,(bounds.size.height*0.5).into(),image.clone(),0,false){eprintln!("welcome sheen: {e}");}
            }).absolute().inset_0())
        })
        .text_size(px(14.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(ink)
        .child(label.trim_end_matches("  →").to_owned())
        .child(div().relative().left(px(arrow)).child(glyph(
            if u.m.flow.scene == twilight_core::onboarding::Scene::Finish {
                "play"
            } else {
                "arrow-right"
            },
            16.,
            ink,
        )));
    div().rounded_full().child(Ink {
        child: ink_node.into_any_element(),
        y,
        scale,
        alpha,
    })
}
struct Ink {
    child: AnyElement,
    y: f32,
    scale: f32,
    alpha: f32,
}
impl Element for Ink {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(w, cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(w, cx);
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        b: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        use twilight_ui::surface_motion::WindowMotionExt;
        w.paint_opacity_layer(self.alpha, |w| {
            w.paint_transformed_layer(b.center(), self.scale, point(px(0.), px(self.y)), |w| {
                self.child.paint(w, cx)
            })
        });
    }
}
