//! Source SongList feedback. Keep the hit area fixed: only color, shadow, and
//! the pure-white row's glass underlay change when the pointer crosses a row.
use gpui::{prelude::*, *};
use std::time::{Duration,Instant};
use twilight_shell::control_transition::{self,Timing,Tween};
use twilight_ui::{ActiveThemeState,BohrPalette,CubicBezier};

#[derive(Clone,Copy)]
pub(super) enum Part { Button(&'static str), Checkbox(bool), Row { selected:bool, playing:bool } }
struct Tracks { fill:Tween<Rgba>,edge:Tween<Rgba>,shadow:Tween<f32>,shadow_ink:Tween<Rgba>,underlay:Tween<f32> }
pub(super) struct Paint { pub fill:Hsla,pub edge:Hsla,pub shadow:Vec<BoxShadow>,pub underlay:f32,pub show_underlay:bool }
pub(super) struct Feedback { pub paint:Paint, hot:Entity<bool> }
impl Feedback {
    pub fn observe(self,control:Stateful<Div>)->Stateful<Div>{
        let hot=self.hot;
        control.on_hover(move |over,w,cx|{
            if *hot.read(cx)!=*over {hot.update(cx,|v,_|*v=*over);w.refresh();}
        })
    }
}
fn clock(w:&mut Window,cx:&mut App)->Instant {
    if let Some(ms)=cx.try_global::<twilight_ui::audit::NativeUiAudit>().and_then(|a|a.values.get("control-transition-clock-ms")).and_then(|v|v.parse::<u64>().ok()){
        let epoch=w.use_keyed_state("recent-motion-epoch",cx,|_,_|Instant::now());
        return *epoch.read(cx)+Duration::from_millis(ms)
    }
    Instant::now()
}
fn mix(a:Rgba,b:Rgba,p:f32)->Rgba {
    if p<=0.{return a} if p>=1.{return b}
    let alpha=a.a+(b.a-a.a)*p;
    let ch=|x:f32,y:f32|if alpha>0.{(x*a.a*(1.-p)+y*b.a*p)/alpha}else{0.};
    Rgba{r:ch(a.r,b.r),g:ch(a.g,b.g),b:ch(a.b,b.b),a:alpha}
}
pub(super) fn resolve(id:&str,part:Part,p:&BohrPalette,w:&mut Window,cx:&mut App)->Feedback{
    let hot=w.use_keyed_state(format!("recent-over-{id}"),cx,|_,_|false);
    let over=*hot.read(cx);
    let now=clock(w,cx);
    let active=ActiveThemeState::for_window(w,cx).unwrap_or_else(||cx.global::<ActiveThemeState>());
    let dark=p.is_dark;let pure=active.tone==twilight_theme::ThemeTone::PureWhite;
    let clear=Hsla::transparent_black();
    let color=|hex:u32,alpha:f32|->Hsla{rgb(hex).opacity(alpha).into()};
    let ease=Timing::default().curve;let soft=CubicBezier{x1:0.22,y1:1.,x2:0.36,y2:1.};
    let tier=control_transition::policy(w,cx);
    let time=|ms:f32,curve:CubicBezier,reduced_color:bool| Timing {
        duration:if tier==0{0.}else if tier<=120 {if reduced_color{0.12}else{0.}}else{ms/1000.},
        curve:if tier<=120{soft}else{curve},delay:0.,
    };
    let (fill,edge,shade,glass,shadow_ink,fill_time,edge_time,shadow_time)=match part{
        Part::Button(kind)=>{
            let fill=match(kind,over){
                ("clear",true)=>color(0,0.05),("clear",false)=>clear,
                ("trash",true)=>color(0xef4444,0.12),(_,true)=>color(0xffffff,if dark{0.14}else{0.85}),
                (_,false)=>color(0xffffff,if dark{0.08}else{0.55}),
            };
            (fill,clear,0.,0.,clear,time(160.,soft,true),time(0.,ease,false),time(0.,ease,false))
        }
        Part::Checkbox(checked)=>{
            let rest=if dark{color(0x1c2030,0.92)}else{color(0xffffff,0.92)};
            let edge=if checked||over{p.primary}else if dark{color(0xa78bfa,0.55)}else{color(0x7c4dff,0.45)};
            let t=time(150.,ease,false);
            (if checked{p.primary}else{rest},edge,if checked{1.}else{0.},0.,color(0x7c4dff,0.28),t,t,t)
        }
        Part::Row{selected,playing}=>{
            let base=active.tokens.color("library.selection.surface");
            let fill=if playing{if dark{p.primary.opacity(0.16)}else{color(0x7c4dff,0.08)}}
                else if selected{if over {active.tokens.color("library.selection.hoverSurface")}else{base}}
                else if dark&&over{color(0x1e293b,0.56)}else{clear};
            let edge=active.tokens.color("library.selection.indicator");
            let edge=if selected&&playing{if dark{color(0xffffff,0.85)}else{color(0x0f172a,0.65)}}else if !selected||!over{edge}else if dark{color(0xffffff,0.9)}
                else{mix(edge.into(),active.tokens.color("library.row.text").into(),0.18).into()};
            let shade=if playing||(!selected&&over){1.}else{0.};
            let glass=if selected||(pure&&(over||playing))||(dark&&playing&&!over){1.}else{0.};
            let shadow=if selected&&playing{color(0x7c4dff,0.28)}else if dark&&playing&&!over{color(0x94a3b8,0.28)}else if pure{color(0x0f172a,0.1)}else if dark{color(0x94a3b8,0.22)}else{color(0x7c4dff,0.22)};
            (fill,edge,shade,glass,shadow,time(220.,ease,true),time(0.,ease,false),time(240.,ease,false))
        }
    };
    let tracks=w.use_keyed_state(format!("recent-paint-{id}"),cx,|_,_|Tracks{
        fill:Tween::new(fill.into(),now),edge:Tween::new(edge.into(),now),shadow:Tween::new(shade,now),shadow_ink:Tween::new(shadow_ink.into(),now),underlay:Tween::new(glass,now),
    });
    let linear=|a:f32,b:f32,t:f32|a+(b-a)*t;
    let (fill,edge,shadow,shadow_color,underlay,moving)=tracks.update(cx,|s,_|{
        let (f,a)=s.fill.sample(fill.into(),fill_time,now,mix);
        let (e,b)=s.edge.sample(edge.into(),edge_time,now,mix);
        let (sh,c)=s.shadow.sample(shade,shadow_time,now,linear);
        let (g,d)=s.underlay.sample(glass,shadow_time,now,linear);
        let (ink,k)=s.shadow_ink.sample(shadow_ink.into(),shadow_time,now,mix);
        (f,e,sh,ink,g,a||b||c||d||k)
    });
    if moving{w.request_animation_frame();}
    let data=if shadow<=0.{vec![]}else{
        let checkbox=matches!(part,Part::Checkbox(_));
        vec![BoxShadow{offset:point(px(0.),px(if checkbox{2.*shadow}else{0.})),
            blur_radius:px(if checkbox{8.*shadow}else{0.}),spread_radius:px(if checkbox{0.}else{shadow}),
            inset:!checkbox,color:Hsla::from(shadow_color).opacity(shadow)}]
    };
    if let Some(a)=cx.try_global::<twilight_ui::audit::NativeUiAudit>() && a.values.contains_key("control-transition-clock-ms"){
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(format!("recent-motion:{id}"),
            serde_json::json!({"bg":[fill.r,fill.g,fill.b,fill.a],"edge":[edge.r,edge.g,edge.b,edge.a],"shadow":shadow,"shadowAlpha":shadow_color.a*shadow,"underlay":underlay,"moving":moving,"hover":over,"tier":tier}).to_string());
    }
    let show_underlay=matches!(part,Part::Row{playing:true,..})||over;
    Feedback{paint:Paint{fill:fill.into(),edge:edge.into(),shadow:data,underlay,show_underlay},hot}
}
