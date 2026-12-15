use super::*;
use crate::control_transition::{Timing, Tween};
use std::time::Instant;
use twilight_ui::surface_motion::WindowMotionExt as _;

pub(super) struct CardMotion {
    pub hover: gpui::Entity<bool>,
    pub hovered: bool,
    pub border: Hsla,
}
pub(super) fn card_motion(id: &str, selected: bool, pal: &HubPalette, w: &mut Window, cx: &mut App) -> CardMotion {
    let hover = w.use_keyed_state(format!("zone-hover-{id}"), cx, |_, _| false);
    let hovered = *hover.read(cx);
    let target = if selected { pal.primary } else if hovered { pal.card_border.blend(pal.fg_muted.opacity(0.38)) } else { pal.card_border };
    let clock = w.use_keyed_state(format!("zone-border-{id}"), cx, |_, _| Tween::new(target, Instant::now()));
    let enabled = crate::control_transition::policy(w, cx) > 120;
    let (border, moving) = clock.update(cx, |t, _| t.sample(target, Timing { duration: if enabled { 0.2 } else { 0. }, curve: twilight_ui::parse_css_easing("cubic-bezier(.2,0,0,1)"), ..Default::default() }, Instant::now(), |a, b, t| a.blend(b.opacity(t))));
    if moving { w.request_animation_frame(); }
    CardMotion { hover, hovered, border }
}

#[derive(IntoElement)]
pub(super) struct Cover {
    pub id: String,
    pub source: Option<String>,
    pub playing: bool,
    pub hovered: bool,
}
impl RenderOnce for Cover {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = HubPalette::resolve(cx);
        let initial = if self.playing { 1. } else { 0. };
        let state = w.use_keyed_state(format!("zone-cover-{}", self.id), cx, |_, _| (Tween::new(initial, Instant::now()), Tween::new(1., Instant::now())));
        let full = crate::control_transition::policy(w, cx) > 120;
        let enabled = crate::control_transition::policy(w, cx) > 120;
        let curve = twilight_ui::parse_css_easing("cubic-bezier(.2,0,0,1)");
        let (light, scale, moving) = state.update(cx, |s, _| {
            let (light, a) = s.0.sample(initial, Timing { duration: if enabled { 0.4 } else { 0. }, curve, ..Default::default() }, Instant::now(), |a,b,t| a+(b-a)*t);
            let (scale, b) = s.1.sample(if self.playing && self.hovered && full { 1.015 } else { 1. }, Timing { duration: if full { 0.6 } else { 0. }, curve, ..Default::default() }, Instant::now(), |a,b,t| a+(b-a)*t);
            (light, scale, a || b)
        });
        if moving { w.request_animation_frame(); }
        let mut picture = div().relative().size_full().bg(pal.subtle_bg).flex().items_center().justify_center();
        if let Some(source) = self.source {
            picture = picture.child(img(resolve_image_source(&source)).size_full().rounded(px(14.)).object_fit(ObjectFit::Cover));
        } else {
            picture = picture.child(ThemeIcon::new(ThemeIconSlot::PlaybackQueue).size(px(34.)).color(pal.fg_muted));
        }
        picture = picture.child(twilight_ui::BackdropBlur::new(format!("zone-cover-filter-{}", self.id), px(0.)).rounded_filter(px(14.), 0.35 + 0.65 * light).clamp_to_bounds());
        div().absolute().inset_0().overflow_hidden().rounded(px(14.))
            .child(CoverPaint { child: picture.into_any_element(), scale, opacity: 0.68 + 0.32 * light })
            .when(self.playing, |d| d.child(div().absolute().left(px(10.)).bottom(px(10.)).px(px(8.)).py(px(6.)).rounded_full().bg(pal.card_bg).child(Bars { id: self.id, color: pal.primary })))
    }
}

#[derive(IntoElement)]
pub(super) struct Bars { pub id: String, pub color: Hsla }
impl RenderOnce for Bars {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let clock = w.use_keyed_state(format!("zone-bars-{}", self.id), cx, |_, _| Instant::now());
        let elapsed = clock.read(cx).elapsed().as_secs_f32();
        let full = crate::control_transition::policy(w, cx) > 120;
        if full && w.is_visible() && w.is_window_active() { w.request_animation_frame(); }
        let curve = twilight_ui::parse_css_easing("cubic-bezier(.2,0,0,1)");
        div().h(px(12.)).flex().items_end().gap(px(2.)).children([(1.1,0.),(0.9,0.42),(1.25,0.76)].map(|(duration, delay)| {
            let phase = ((elapsed + delay) / duration) % 2.;
            let fraction = if phase > 1. { 2.-phase } else { phase };
            let scale = if full { if fraction < 0.55 {0.3+curve.sample(fraction/0.55)*0.7} else {1.-curve.sample((fraction-0.55)/0.45)*0.45} } else { 1. };
            div().w(px(3.)).h(px(12.*scale)).rounded(px(2.)).bg(self.color)
        }))
    }
}

struct CoverPaint { child: AnyElement, scale: f32, opacity: f32 }
impl gpui::Element for CoverPaint {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> { None }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> { None }
    fn request_layout(&mut self, _: Option<&gpui::GlobalElementId>, _: Option<&gpui::InspectorElementId>, w: &mut Window, cx: &mut App) -> (gpui::LayoutId, ()) { (self.child.request_layout(w,cx), ()) }
    fn prepaint(&mut self, _: Option<&gpui::GlobalElementId>, _: Option<&gpui::InspectorElementId>, _: Bounds<Pixels>, _: &mut (), w: &mut Window, cx: &mut App) { self.child.prepaint(w,cx); }
    fn paint(&mut self, _: Option<&gpui::GlobalElementId>, _: Option<&gpui::InspectorElementId>, b: Bounds<Pixels>, _: &mut (), _: &mut (), w: &mut Window, cx: &mut App) {
        w.paint_transformed_layer(b.center(), self.scale, Point::default(), |w| w.paint_opacity_layer(self.opacity, |w| self.child.paint(w,cx)));
    }
}

/// Source zone ranges: compact track, hover/focus thumb and gain filled from zero.
#[derive(IntoElement)]
pub(super) struct Range {
    id:String,value:f64,min:f64,max:f64,step:f64,disabled:bool,bipolar:bool,progress:bool,playing:bool,
    change:Option<std::rc::Rc<dyn Fn(f64,bool,&mut Window,&mut App)>>,
}
impl Range {
    pub(super) fn new(id:impl Into<String>,value:f64,min:f64,max:f64)->Self{Self{id:id.into(),value,min,max,step:1.,disabled:false,bipolar:false,progress:false,playing:false,change:None}}
    pub(super) fn step(mut self,v:f64)->Self{self.step=v;self}
    pub(super) fn disabled(mut self,v:bool)->Self{self.disabled=v;self}
    pub(super) fn bipolar(mut self)->Self{self.bipolar=true;self}
    pub(super) fn progress(mut self,playing:bool)->Self{self.progress=true;self.playing=playing;self}
    pub(super) fn on_change(mut self,f:impl Fn(f64,bool,&mut Window,&mut App)+'static)->Self{self.change=Some(std::rc::Rc::new(f));self}
}
#[derive(Default)]
struct RangeState{bounds:Bounds<Pixels>,dragging:bool,hovered:bool,draft:Option<f64>}
impl RenderOnce for Range {
    fn render(self,w:&mut Window,cx:&mut App)->impl IntoElement{
        let pal=HubPalette::resolve(cx);let state=w.use_keyed_state(format!("{}-range",self.id),cx,|_,_|RangeState::default());
        let focus=make_focus_handle(&format!("{}-focus",self.id),w,cx);
        let value=state.read(cx).draft.unwrap_or(self.value);let ratio=((value-self.min)/(self.max-self.min)).clamp(0.,1.)as f32;
        let show=!self.disabled&&(state.read(cx).hovered||state.read(cx).dragging||focus.is_focused(w));
        let clock=w.use_keyed_state(format!("{}-thumb",self.id),cx,|_,_|Tween::new(0.,Instant::now()));
        let enabled=crate::control_transition::policy(w,cx)>120;
        let(amount,moving)=clock.update(cx,|t,_|t.sample(if show{1.}else{0.},Timing{duration:if enabled{0.14}else{0.},curve:twilight_ui::parse_css_easing("cubic-bezier(.2,0,0,1)"),..Default::default()},Instant::now(),|a,b,t|a+(b-a)*t));if moving{w.request_animation_frame();}
        let zero=if self.bipolar{((-self.min)/(self.max-self.min))as f32}else{0.};let left=zero.min(ratio);let width=(ratio-zero).abs();
        let ink=if self.bipolar||self.progress&&self.playing{pal.primary}else if self.progress{pal.fg_muted}else{pal.fg};
        let track=div().relative().w_full().h(px(4.)).rounded_full().bg(pal.card_border)
            .child(div().absolute().left(gpui::relative(left)).w(gpui::relative(width)).h_full().rounded_full().bg(ink))
            .when(self.bipolar,|d|d.child(div().absolute().left(gpui::relative(zero)).ml(px(-1.)).top(px(-4.)).w(px(2.)).h(px(12.)).rounded(px(1.)).bg(pal.fg_muted.opacity(0.4))))
            .child(div().absolute().left(gpui::relative(ratio)).ml(px(-6.*(0.6+0.4*amount))).top(px(2.-6.*(0.6+0.4*amount))).size(px(12.*(0.6+0.4*amount))).rounded_full().bg(pal.fg).border_2().border_color(pal.card_bg).opacity(amount));
        let target=state.clone();let motion=state.clone();let down=state.clone();let up=state.clone();let outside=state.clone();let hover=state.clone();
        let (min,max,step,disabled)=(self.min,self.max,self.step,self.disabled);let change=self.change.clone();
        let apply=std::rc::Rc::new(move|state:&gpui::Entity<RangeState>,p:Point<Pixels>,commit:bool,w:&mut Window,cx:&mut App|{
            let b=state.read(cx).bounds;let r=((p.x-b.left())/b.size.width).clamp(0.,1.)as f64;let value=(min+((max-min)*r/step).round()*step).clamp(min,max);
            state.update(cx,|s,cx|{s.draft=(!commit).then_some(value);s.dragging=!commit;cx.notify();});if let Some(f)=&change{f(value,commit,w,cx);}
        });
        let am=apply.clone();let ad=apply.clone();let au=apply.clone();let ao=apply;let key_change=self.change;
        let down_focus=focus.clone();
        div().id(SharedString::from(self.id)).track_focus(&focus).w_full().h(px(4.)).relative().child(track).when(disabled,|d|d.opacity(0.45)).when(!disabled,|d|d.cursor_pointer())
            .on_hover(move|v,_,cx|hover.update(cx,|s,cx|{s.hovered=*v;cx.notify();}))
            .child(canvas(move|bounds,_,cx|{target.update(cx,|s,_|s.bounds=bounds);bounds},move|_,_,w,_|{
                let state=motion.clone();let cb=am.clone();w.on_mouse_event(move|e:&MouseMoveEvent,phase,w,cx|{if !disabled&&phase==gpui::DispatchPhase::Bubble&&state.read(cx).dragging&&e.dragging(){cb(&state,e.position,false,w,cx);}});
            }).absolute().left_0().right_0().top(px(-7.)).bottom(px(-7.)))
            .on_mouse_down(MouseButton::Left,move|e,w,cx|{cx.stop_propagation();if !disabled{w.focus(&down_focus,cx);ad(&down,e.position,false,w,cx);}})
            .on_mouse_up(MouseButton::Left,move|e,w,cx|{cx.stop_propagation();if !disabled&&up.read(cx).dragging{au(&up,e.position,true,w,cx);}})
            .on_mouse_up_out(MouseButton::Left,move|e,w,cx|{if !disabled&&outside.read(cx).dragging{ao(&outside,e.position,true,w,cx);}})
            .on_key_down(move|e,w,cx|{if disabled{return}let next=match e.keystroke.key.as_str(){"left"|"down"=>Some(value-step),"right"|"up"=>Some(value+step),"home"=>Some(min),"end"=>Some(max),_=>None};if let Some(next)=next{cx.stop_propagation();if let Some(f)=&key_change{f(next.clamp(min,max),true,w,cx);}}})
    }
}
