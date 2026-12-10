//! SongList's two floating controls share one scrollport and never exchange slots.
use super::{LocalPagesView,HomeChrome,library_css::TableGeometry};
use gpui::{prelude::*, *};
use std::{cell::RefCell,rc::Rc,time::Instant};
use twilight_ui::{ActiveLocaleState,ActiveThemeState,CubicBezier,l};

const EASE:CubicBezier=CubicBezier{x1:0.25,y1:0.1,x2:0.25,y2:1.};
const EXPO:CubicBezier=CubicBezier{x1:0.16,y1:1.,x2:0.3,y2:1.};
const SOFT:CubicBezier=CubicBezier{x1:0.22,y1:1.,x2:0.36,y2:1.};

#[derive(Debug,Clone,Copy,PartialEq,Default)]
struct Slots { x:f32,y:f32,top:bool,locate:Option<f32>,eligible:bool }
fn slots(host:Bounds<Pixels>,window:Size<Pixels>,chrome:HomeChrome,offset:f32,limit:f32,
         table:TableGeometry,anchor:Option<usize>)->Slots{
    let (x,y,width,height)=(host.left().as_f32(),host.top().as_f32(),host.size.width.as_f32(),host.size.height.as_f32());
    let overlaps=|r:[f32;4]|r[0]<x+width && r[0]+r[2]>x;
    let top=chrome.title.filter(|r|overlaps(*r) && r[1]<=y.max(0.)).map_or(y.max(0.),|r|y.max(0.).max(r[1]+r[3]));
    let bottom=(y+height).min(window.height.as_f32()).min(chrome.bar.filter(|r|overlaps(*r)).map_or(f32::INFINITY,|r|r[1]));
    // GPUI's artist grid is inset below the caption; the source SongList includes that
    // title strip in clientHeight. Clip the actual visible row separately from this metric.
    let client=height+chrome.title.filter(|r|overlaps(*r)&&(r[1]+r[3]-y).abs()<=1.).map_or(0.,|r|r[3]);
    let left=(x+width-10.).min(window.width.as_f32())-56.;
    let low=bottom-56.;
    if client<128. || limit<8. || left<x+16. || low<y+16. || bottom<=top{return Slots::default()}
    let row=anchor.and_then(|i|{
        if table.stride<=4.{return None}
        let body=y+table.top-offset;
        let row_top=body+i as f32*table.stride+2.;
        let row_end=row_top+table.stride-4.;
        (row_end<=top.max(body) || row_top>=bottom)
            .then(||(offset+(row_top+row_end-top-bottom)*0.5).clamp(0.,limit))
    });
    Slots{x:left.round()-x,y:low.round()-y,eligible:true,locate:row,
        top:client>=320. && offset>=(client*0.5).clamp(240.,420.) && low-56.>=top}
}
#[derive(Clone,Copy)]
struct Tween{from:f32,to:f32,start:Instant,ms:f32}
impl Default for Tween{fn default()->Self{Self{from:0.,to:0.,start:Instant::now(),ms:0.}}}
impl Tween{
    fn at(&self,now:Instant,curve:CubicBezier)->f32{
        if self.ms<=0.{return self.to}
        self.from+(self.to-self.from)*curve.sample((now.saturating_duration_since(self.start).as_secs_f32()*1000./self.ms).clamp(0.,1.))
    }
    fn step(&mut self,visible:bool,now:Instant,ms:f32,curve:CubicBezier)->f32{
        let goal=if visible{1.}else{0.};
        if ms<=0.{self.to=goal;self.ms=0.;return goal}
        let here=self.at(now,curve);
        if goal!=self.to {*self=Self{from:here,to:goal,start:now,ms:ms*(goal-here).abs()}}
        here
    }
}
#[derive(Default)]
struct Reveal{alpha:Tween,shape:Tween}
struct Go{from:f32,last:f32,start:Instant,seconds:f32,revision:u64}
#[derive(Default)]
struct State{bounds:Slots,reveal:[Reveal;2],go:Option<Go>}
#[derive(Default,Clone)]
pub(super) struct Locator(Rc<RefCell<State>>);
impl Locator{
    fn activate(&self,id:&str,scroll:&ScrollHandle,revision:u64,policy:u32,w:&mut Window){
        let mut s=self.0.borrow_mut();
        let target=if id=="catalog-top" && s.bounds.top{Some(0.)}else if id=="catalog-locate"{s.bounds.locate}else{None};
        let Some(target)=target else{return};
        s.go=None;
        let mut off=scroll.offset();let from=-off.y.as_f32();
        if id=="catalog-top" && policy>120 && from>=1. {
            s.go=Some(Go{from,last:from,start:Instant::now(),seconds:from.sqrt()*0.02,revision});
        }else{off.y=px(-target);scroll.set_offset(off);}
        w.refresh();
    }
}
pub(in crate::local_pages) fn locator(mut host:Div,view:&LocalPagesView,w:&mut Window,cx:&mut Context<LocalPagesView>)->Div{
    if view.appearance_preview{return host}
    let handle=view.table_scroll.0.borrow().base_handle.clone();let locator=view.catalog_locator.clone();
    let revision=view.model.content_revision;let policy=view.catalog_motion_ms;
    let now=Instant::now();
    {
        let mut s=locator.0.borrow_mut();
        if let Some(go)=s.go.as_mut(){
            let mut off=handle.offset();
            if go.revision!=revision || (-off.y.as_f32()-go.last).abs()>1.{s.go=None;}
            else{let t=if policy<=120{1.}else{(now.saturating_duration_since(go.start).as_secs_f32()/go.seconds).clamp(0.,1.)};
                go.last=go.from*(1.-CubicBezier{x1:0.4,y1:0.,x2:0.,y2:1.}.sample(t));off.y=px(-go.last);handle.set_offset(off);
                if t>=1.{s.go=None;}else{w.request_animation_frame();}
            }
        }
    }
    let chrome=view.home_chrome;
    let anchor=view.catalog_anchor.filter(|i|view.library_rows.as_ref().is_some_and(|r|*i<r.total));
    let geom=view.library_table_geometry.clone();let observe=locator.clone();let scroll=handle.clone();let entity=cx.weak_entity();
    // PageRows supplies actual authored stride and header position at prepaint, including
    // when a resize, caption or bar changes without any scroll event.
    host=host.child(canvas(move |_,w,cx|{
        let next=slots(scroll.bounds(),w.viewport_size(),chrome,-scroll.offset().y.as_f32(),scroll.max_offset().y.as_f32(),*geom.borrow(),anchor);
        let mut s=observe.0.borrow_mut(); if s.bounds!=next {s.bounds=next;drop(s);let _=entity.update(cx,|_,cx|cx.notify());w.request_animation_frame();}
    },|_,_,_,_|{}).absolute().inset_0().size_full());
    let bounds=locator.0.borrow().bounds;
    if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(){
        let audit=cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
        let b=handle.bounds();let g=*view.library_table_geometry.borrow();
        audit.values.insert("catalog-locator-state".into(),serde_json::json!({"top":bounds.top,"locate":bounds.locate,"xy":[bounds.x,bounds.y],"offset":-handle.offset().y.as_f32(),"limit":handle.max_offset().y.as_f32(),"host":[b.left().as_f32(),b.top().as_f32(),b.size.width.as_f32(),b.size.height.as_f32()],"row":[g.top,g.stride],"anchor":anchor,"policy":policy,"bar":chrome.bar,"title":chrome.title}).to_string());
    }
    if !bounds.eligible{return host}
    let dark=ActiveThemeState::for_window(w,cx).is_some_and(|t|t.tone==twilight_theme::ThemeTone::Dark);
    let (ink,bg,hover,line,shadow)=if dark{(rgb(0x60a5fa),rgba(0x1c1c1fe6),rgba(0x2e2e33f5),rgba(0xffffff24),rgba(0x00000070))}else{(rgb(0x2563eb),rgba(0xffffffeb),rgba(0xffffffff),rgba(0x0f172a1a),rgba(0x0f172a24))};
    let locale=ActiveLocaleState::current(cx);
    for (n,id,label,glyph,show,y) in [(0,"catalog-top",l(locale,"回到开头","Back to top"),"\u{e08e}",bounds.top,bounds.y-56.),
        (1,"catalog-locate",l(locale,"定位正在播放的歌曲","Locate currently playing track"),"\u{e1d6}",bounds.locate.is_some(),bounds.y)]{
        let (alpha,shape)={let mut s=locator.0.borrow_mut();let fx=&mut s.reveal[n];let a=fx.alpha.step(show,now,if policy==0{0.}else if policy<=120{120.}else{160.},if policy<=120{SOFT}else{EASE});
            let b=fx.shape.step(show,now,if policy<=120{0.}else{280.},EXPO);(a,b)};
        let progress=if show{1.}else{0.};if (alpha-progress).abs()>0.001 || (shape-progress).abs()>0.001 {w.request_animation_frame();}
        if !show && alpha<=0.001{
            if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(){cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.remove(&format!("{id}-presentation"));}
            continue
        }
        let size=if policy<=120{40.}else{40.*(0.92+0.08*shape)};let dy=if policy<=120{0.}else{8.*(1.-shape)};
        let click=locator.clone();let scroll=handle.clone();
        let mut button=div()
            .on_children_prepainted(move |_,w,cx|{
                if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(){
                    cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(format!("{id}-presentation"),
                        serde_json::json!({"alpha":w.element_opacity(),"size":size,"dy":dy,"interactive":show}).to_string());
                }
            })
            .id(id).role(Role::Button).aria_label(label)
            .size(px(size)).opacity(alpha).rounded_full().flex().items_center().justify_center()
            .border_1().border_color(line).bg(bg).text_color(ink)
            .shadow(vec![BoxShadow{inset:false,color:shadow.into(),offset:point(px(0.),px(if dark{10.}else{8.})),blur_radius:px(if dark{28.}else{24.}),spread_radius:px(0.)}])
            .child(div().font_family("Phosphor").text_size(px(18.*size/40.)).line_height(px(18.*size/40.)).child(glyph));
        if show {button=button.occlude().focusable().tab_stop(true).cursor_pointer().hover(|d|d.bg(hover)).focus_visible(|d|d.border_2().border_color(ink))
            // GPUI creates exactly one click for mouse, touch or a completed keyboard activation.
            .on_click(move |_,w,_|click.activate(id,&scroll,revision,policy,w));}
        let container=div().absolute().left(px(bounds.x+(40.-size)/2.)).top(px(y+(40.-size)/2.+dy))
            .when(show,|d|d.on_children_prepainted(move |b,_,cx|twilight_ui::audit::record(id.into(),b,cx)));
        host=host.child(container.child(button));
    }host
}
