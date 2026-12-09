//! AppearancePage's shared header and footer button feedback.
use crate::{ActiveThemeState, audit, icons::prime_icon, workspaces::WorkspacePalette};
use gpui::{prelude::*, *};
use std::{cell::RefCell, rc::Rc, time::Instant};

pub(super) type Action = Option<Rc<dyn Fn(&mut Window, &mut App)>>;

#[derive(Clone, Copy)]
pub(super) struct Controls {
    pub body: f32,
    pub toolbar: f32,
    canvas: Hsla,
    muted: Hsla,
    edit: Hsla,
    hover: Hsla,
    selected: Hsla,
    ring: Hsla,
    radius: f32,
    height: f32,
    ring_width: f32,
    ring_offset: f32,
    opacity_ms: f32,
    color_ms: f32,
    easing: [f32; 4],
}
impl Controls {
    pub fn new(pal: &WorkspacePalette, tier: u32, w: &Window, cx: &App) -> Self {
        let theme = ActiveThemeState::for_window(w, cx);
        let var = |name: &str| theme.and_then(|t| t.runtime.css_variables.get(name));
        let number = |name: &str, fallback: f32| var(name)
            .and_then(|v| crate::theme_cx::parse_css_length_px(v, w.viewport_size().width.as_f32()))
            .unwrap_or(fallback);
        let canvas = var("--te-settings-background-text").or_else(|| var("--te-control-fg"))
            .and_then(|v| crate::parse_css_color(v)).unwrap_or(pal.fg);
        let body = number("--te-type-body", theme.map_or(14., |t| t.palette.font_size_body.as_f32()) * 15. / 14.);
        let toolbar = number("--te-type-toolbar", theme.map_or(14., |t| t.palette.font_size_body.as_f32()) * 13. / 14.);
        let hover_ms = var("--te-motion-hover").and_then(|v| v.strip_suffix("ms")
            .and_then(|v|v.parse::<f32>().ok()).or_else(|| v.strip_suffix('s')?.parse::<f32>().ok().map(|v|v*1000.)))
            .unwrap_or(160.);
        let easing = theme.map(|t|t.tokens.easing("motion.soft"));
        let opacity_ms = if tier == 0 || !w.is_visible() { 0. } else if tier == 120 { 120. } else { hover_ms };
        Self {
            body, toolbar, canvas,
            muted: if pal.is_dark { rgb(0xb9c0ca).into() } else { rgb(0x565c66).into() },
            edit: if pal.is_dark { rgb(0xf0f2f5).into() } else { rgb(0x24272c).into() },
            hover: if pal.is_dark { rgb(0x343941).into() } else { rgb(0xeceff3).into() },
            selected: if pal.is_dark { rgb(0x424b56).into() } else { rgb(0xe3e7ec).into() },
            ring: if pal.is_dark { rgb(0xc5d2e5).into() } else { rgb(0x43566d).into() },
            radius: number("--te-control-radius-sm",8.), height: number("--te-control-height-md",34.),
            ring_width: number("--te-control-focus-width",2.), ring_offset: number("--te-control-focus-offset",2.),
            opacity_ms, color_ms: if tier == 120 { opacity_ms } else { 0. },
            easing: easing.map_or([0.22,1.,0.36,1.],|v|[v.x1,v.y1,v.x2,v.y2]),
        }
    }
}

struct Channel<const N: usize> {
    from: [f32; N], to: [f32; N], previous: [f32; N],
    started: Instant, duration: f32,
}
impl<const N: usize> Channel<N> {
    fn new(value: [f32;N]) -> Self { Self {from:value,to:value,previous:value,started:Instant::now(),duration:0.} }
    fn sample(&self, now: Instant, easing: [f32;4]) -> [f32;N] {
        let t = if self.duration > 0. { (now.duration_since(self.started).as_secs_f32()*1000./self.duration).clamp(0.,1.) } else { 1. };
        let p=crate::presence_motion::bezier(t,easing[0],easing[1],easing[2],easing[3]);
        std::array::from_fn(|i|self.from[i]+(self.to[i]-self.from[i])*p)
    }
    fn moving(&self, now:Instant) -> bool {now.duration_since(self.started).as_secs_f32()*1000.<self.duration}
    fn retarget(&mut self, to:[f32;N], duration:f32, now:Instant, easing:[f32;4]) -> [f32;N] {
        if duration == 0. { self.duration=0.; }
        if self.to!=to {
            let value=self.sample(now,easing);
            let reversing=self.moving(now)&&to==self.previous;
            let distance=(0..N).map(|i|(self.to[i]-to[i]).abs()).fold(0.,f32::max);
            let remaining=(0..N).map(|i|(value[i]-to[i]).abs()).fold(0.,f32::max);
            self.duration=if reversing&&distance>0. {duration*(remaining/distance).min(1.)}else{duration};
            self.previous=self.to;self.from=value;self.to=to;self.started=now;
        }
        self.sample(now,easing)
    }
}
fn premultiplied(c:Hsla)->[f32;4]{let c=c.to_rgb();[c.r*c.a,c.g*c.a,c.b*c.a,c.a]}
fn rgba(c:[f32;4])->Rgba { let a=c[3];Rgba{r:if a>0.{c[0]/a}else{0.},g:if a>0.{c[1]/a}else{0.},b:if a>0.{c[2]/a}else{0.},a} }
struct Feedback { hover:bool,pointer:bool,space:bool,opacity:Channel<1>,background:Channel<4>,ink:Channel<4> }

#[derive(IntoElement)]
pub(super) struct Control {
    id:String, label:String, icon:Option<&'static str>, show_label:bool,
    selected:Option<bool>, disabled:bool, muted:bool, min_width:f32, font:f32, gap:f32,
    controls:Controls, action:Action,
}
impl Control {
    pub fn new(id:impl Into<String>,label:impl Into<String>,controls:Controls,action:Action)->Self{
        Self{id:id.into(),label:label.into(),icon:None,show_label:true,selected:None,disabled:false,muted:false,min_width:0.,font:controls.toolbar,gap:0.,controls,action}
    }
    pub fn icon(mut self,icon:&'static str,show_label:bool)->Self{self.icon=Some(icon);self.show_label=show_label;self}
    pub fn selected(mut self,selected:bool)->Self{self.selected=Some(selected);self.gap=6.;self}
    pub fn disabled(mut self,value:bool)->Self{self.disabled=value;self}
    pub fn muted(mut self)->Self{self.muted=true;self}
    pub fn min_width(mut self,value:f32)->Self{self.min_width=value;self}
    pub fn font(mut self,value:f32)->Self{self.font=value;self}
    pub fn gap(mut self,value:f32)->Self{self.gap=value;self}
}
impl RenderOnce for Control {
    fn render(self,w:&mut Window,cx:&mut App)->impl IntoElement {
        let c=self.controls;let disabled=self.disabled;let selected=self.selected==Some(true);
        let base_ink=if self.selected.is_some(){c.edit}else if self.muted{c.muted}else{c.canvas};
        let base_bg=if selected{c.selected}else{Hsla::transparent_black()};
        let (state,focus)=w.use_keyed_state(format!("appearance-control:{}",self.id),cx,|_,cx|(
            Rc::new(RefCell::new(Feedback{hover:false,pointer:false,space:false,
                opacity:Channel::new([if disabled{0.45}else{1.}]),background:Channel::new(premultiplied(base_bg)),ink:Channel::new(premultiplied(base_ink))})),
            cx.focus_handle().tab_stop(true))).read(cx).clone();
        let focused=focus.is_focused(w)&&w.last_input_was_keyboard();
        let now=Instant::now();
        let (opacity,bg,ink,hover,pressed,moving)={let mut s=state.borrow_mut();
            if disabled {s.pointer=false;s.space=false;}else if !focus.is_focused(w){s.space=false;}
            let pressed=s.pointer||s.space;let hover=s.hover&&!disabled;
            let alpha=if disabled{0.45}else if pressed{0.8}else{1.};
            let opacity=s.opacity.retarget([alpha],c.opacity_ms,now,c.easing)[0];
            let bg=s.background.retarget(premultiplied(if hover{c.hover}else{base_bg}),c.color_ms,now,c.easing);
            let ink=s.ink.retarget(premultiplied(if hover{c.edit}else{base_ink}),c.color_ms,now,c.easing);
            (opacity,rgba(bg),rgba(ink),hover,pressed,s.opacity.moving(now)||s.background.moving(now)||s.ink.moving(now))};
        if moving{w.request_animation_frame();}
        let audit_id=self.id.clone();let font=self.font;let height=c.height.max(font*1.4+8.);
        let sh=state.clone();let down=state.clone();let up=state.clone();let outside=state.clone();let keys=state.clone();let key_up=state;
        let click=self.action.clone();let enter=self.action.clone();let space=self.action;let down_focus=focus.clone();
        let mut d=div().id(SharedString::from(self.id)).role(Role::Button).aria_label(self.label.clone()).aria_disabled(disabled)
            .relative().flex_shrink_0().min_h(px(height)).min_w(px(self.min_width)).px(px(8.)).rounded(px(c.radius))
            .flex().items_center().justify_center().gap(px(self.gap)).text_size(px(font)).line_height(px(font*1.4))
            .font_weight(if selected{FontWeight::SEMIBOLD}else{FontWeight::MEDIUM}).text_color(ink).bg(bg).opacity(opacity).whitespace_nowrap()
            .when_some(self.selected,|d,v|d.aria_toggled(v.into()))
            .when_some(self.icon,|d,icon|d.child(prime_icon(icon,px(font),ink)))
            .when(self.show_label,|d|d.child(self.label))
            .when(selected,|d|d.child(div().absolute().bottom_0().left(relative(0.5)).ml(px(-9.)).w(px(18.)).h(px(2.)).bg(c.ring)))
            .child(canvas(move|b,_,cx|{
                audit::record(audit_id.clone(),vec![b],cx);
                if let Some(a)=cx.try_global::<audit::NativeUiAudit>(){let _=a;
                    cx.global_mut::<audit::NativeUiAudit>().values.insert(format!("{audit_id}-feedback"),serde_json::json!({
                        "opacity":opacity,"hover":hover,"pressed":pressed,"focusVisible":focused,"disabled":disabled,"selected":selected,
                        "background":[bg.r,bg.g,bg.b,bg.a],"color":[ink.r,ink.g,ink.b,ink.a],"moving":moving,
                        "font":font,"height":height,"opacityMs":c.opacity_ms,"colorMs":c.color_ms}).to_string());
                }
            },|_,_,_,_|{}).absolute().inset_0());
        if !disabled {
            d=d.track_focus(&focus).tab_stop(true).cursor_pointer()
                .on_hover(move|value,w,_|{sh.borrow_mut().hover=*value;w.refresh();})
                .on_mouse_down(MouseButton::Left,move|_,w,cx|{down.borrow_mut().pointer=true;down_focus.focus(w,cx);w.refresh();})
                .on_mouse_up(MouseButton::Left,move|_,w,_|{up.borrow_mut().pointer=false;w.refresh();})
                .on_mouse_up_out(MouseButton::Left,move|_,w,_|{outside.borrow_mut().pointer=false;w.refresh();})
                .on_click(move|_,w,cx|{if let Some(cb)=&click{cb(w,cx)}})
                .on_key_down(move|e,w,cx|{
                    match e.keystroke.key.as_str(){"enter"=>{if let Some(cb)=&enter{cb(w,cx)}},"space"=>{keys.borrow_mut().space=true;w.refresh();},_=>return}
                    w.prevent_default();cx.stop_propagation();
                })
                .on_key_up(move|e,w,cx|{if e.keystroke.key=="space"&&std::mem::take(&mut key_up.borrow_mut().space){if let Some(cb)=&space{cb(w,cx)}w.prevent_default();cx.stop_propagation();w.refresh();}});
            if focused {let outset=px(c.ring_width+c.ring_offset);d=d.child(div().absolute().top(-outset).left(-outset).right(-outset).bottom(-outset).rounded(px(c.radius+c.ring_offset)).border(px(c.ring_width)).border_color(c.ring));}
        }
        d
    }
}

#[cfg(test)]
mod tests {
    use super::{Channel, Instant};
    #[test]
    fn a_reversed_press_continues_from_its_presented_opacity_and_off_snaps() {
        let now=Instant::now();let ease=[0.22,1.,0.36,1.];
        let mut channel=Channel::new([1.]);
        channel.retarget([0.8],160.,now,ease);
        let mid=now+std::time::Duration::from_millis(35);
        let pressed=channel.sample(mid,ease)[0];
        assert!(pressed>0.8&&pressed<1.);
        assert_eq!(channel.retarget([1.],160.,mid,ease),[pressed]);
        assert!(channel.duration<160.);
        assert_eq!(channel.retarget([0.8],0.,mid,ease),[0.8]);
        assert!(!channel.moving(mid));
    }
}
