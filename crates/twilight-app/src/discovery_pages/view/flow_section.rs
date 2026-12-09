//! The section moves as one CSS layer. Each interactive child keeps its real
//! GPUI control, key handlers and focus node; its prepainted target follows the
//! same translation and scale as its visible bounds.
use crate::streaming_components::{css, motion_document};
use gpui::{prelude::*, *};
use std::{cell::Cell, panic::Location, rc::Rc};
use twilight_ui::surface_motion::WindowMotionExt as _;
const C: &str = "data-v-te-streaming-home";
#[cfg(feature="visual-tests")] pub(crate) struct Capture(pub f32);
#[cfg(feature="visual-tests")] impl Global for Capture {}
#[derive(Clone,Copy)] struct Projection { pivot: Point<Pixels>, scale: f32, inherited:Point<Pixels> }
#[derive(Clone,Default)] pub(super) struct Controls(Rc<Cell<Option<Projection>>>);
impl Controls {
 pub(super) fn target(&self,id:impl Into<String>,child:impl IntoElement)->AnyElement {
   Target{child:child.into_any_element(),projection:self.clone(),audit:id.into()}.into_any_element()
 }
 pub(super) fn section(&self,class:&'static str,index:usize,count:usize,policy:u32,child:impl IntoElement)->AnyElement {
   Section{class,index,count,policy,controls:self.clone(),child:child.into_any_element()}.into_any_element()
 }
}
#[derive(IntoElement)] struct Section {class:&'static str,index:usize,count:usize,policy:u32,controls:Controls,child:AnyElement}
impl RenderOnce for Section {
 fn render(self,w:&mut Window,cx:&mut App)->impl IntoElement {
  let doc=motion_document(w,cx).descendant(css::semantic(C,"div", &["home-view"])).descendant(css::semantic(C,"div", &["home-flow"]));
  let style=doc.descendant(css::semantic(C,"section", &[self.class]).sibling_position(self.index,self.count)).current_style();
  let effects=&style.animations;
  let frame=twilight_ui::css_motion::timeline(SharedString::from(format!("streaming-home-rise-{}",self.class)),effects,self.policy,w,cx);
  #[allow(unused_mut)] let mut pose=frame.sample([1.,1.]);
  #[cfg(feature="visual-tests")] if let Some(t)=cx.try_global::<Capture>() {pose=if self.policy>120 {effects.first().map(|e|e.sample(t.0,[1.;2],[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()])).unwrap_or_default()}else{Default::default()};}
  let [x,y,scale,_,_]=pose.transform.unwrap_or([0.,0.,1.,1.,0.]);
  Plane {child:self.child,controls:self.controls,scale,offset:point(px(x),px(y)),alpha:pose.opacity.unwrap_or(1.),class:self.class,index:self.index,count:self.count,delay:effects.first().map_or(0.,|e|e.delay_ms)}
 }
}
struct Plane {child:AnyElement,controls:Controls,scale:f32,offset:Point<Pixels>,alpha:f32,class:&'static str,index:usize,count:usize,delay:f32}
impl Element for Plane {
 type RequestLayoutState=();type PrepaintState=();
 fn id(&self)->Option<ElementId>{None} fn source_location(&self)->Option<&'static Location<'static>>{None}
 fn request_layout(&mut self,_:Option<&GlobalElementId>,_:Option<&InspectorElementId>,w:&mut Window,cx:&mut App)->(LayoutId,()){(self.child.request_layout(w,cx),())}
 fn prepaint(&mut self,_:Option<&GlobalElementId>,_:Option<&InspectorElementId>,b:Bounds<Pixels>,_:&mut (),w:&mut Window,cx:&mut App){
  let p=b.center()+self.offset;self.controls.0.set(Some(Projection{pivot:p,scale:self.scale,inherited:Point::default()}));
  w.with_element_offset(self.offset,|w|{self.child.prepaint(w,cx);});self.controls.0.set(None);
  if let Some(a)=cx.try_global::<twilight_ui::audit::NativeUiAudit>() {let _=a;let actual=Bounds::centered_at(p,size(b.size.width*self.scale,b.size.height*self.scale));cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(format!("stream-section-{}",self.class),serde_json::json!({"index":self.index,"count":self.count,"delay":self.delay,"alpha":self.alpha,"y":self.offset.y.as_f32(),"scale":self.scale,"rect":rect(actual),"base":rect(b)}).to_string());}
 }
 fn paint(&mut self,_:Option<&GlobalElementId>,_:Option<&InspectorElementId>,b:Bounds<Pixels>,_:&mut (),_:&mut (),w:&mut Window,cx:&mut App){
  w.paint_opacity_layer(self.alpha,|w|{if self.scale==1.{self.child.paint(w,cx)}else{w.paint_transformed_layer(b.center()+self.offset,self.scale,Point::default(),|w|self.child.paint(w,cx))}});
 }
}
fn rect(b:Bounds<Pixels>)->[f32;4]{[b.left().as_f32(),b.top().as_f32(),b.size.width.as_f32(),b.size.height.as_f32()]}
struct Target {child:AnyElement,projection:Controls,audit:String}
impl Element for Target {
 type RequestLayoutState=();type PrepaintState=Point<Pixels>;
 fn id(&self)->Option<ElementId>{None} fn source_location(&self)->Option<&'static Location<'static>>{None}
 fn request_layout(&mut self,_:Option<&GlobalElementId>,_:Option<&InspectorElementId>,w:&mut Window,cx:&mut App)->(LayoutId,()){(self.child.request_layout(w,cx),())}
 fn prepaint(&mut self,_:Option<&GlobalElementId>,_:Option<&InspectorElementId>,b:Bounds<Pixels>,_:&mut (),w:&mut Window,cx:&mut App)->Point<Pixels>{
  let Some(g)=self.projection.0.get() else {self.child.prepaint(w,cx);return Point::default()};
  let distance=b.center()-g.inherited-g.pivot;let delta=point(distance.x*(g.scale-1.),distance.y*(g.scale-1.))-g.inherited;let region=Bounds::centered_at(b.center()+delta,size(b.size.width*g.scale,b.size.height*g.scale));
  // home-rise only shrinks. Clip the idle hitbox to its projected rectangle,
  // preserving outside scroll clipping and the original event dispatch order.
  self.projection.0.set(Some(Projection{inherited:g.inherited+delta,..g}));
  let got_focus=w.with_element_offset(delta,|w|w.with_content_mask(Some(ContentMask{bounds:region}),|w|self.child.prepaint(w,cx))).is_some();
  self.projection.0.set(Some(g));
  if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(){twilight_ui::audit::record(format!("stream-flow-hit-{}",self.audit),vec![region],cx);if got_focus{cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.entry("stream-flow-focused".into()).or_insert_with(||self.audit.clone());}}
  delta
 }
 fn paint(&mut self,_:Option<&GlobalElementId>,_:Option<&InspectorElementId>,_:Bounds<Pixels>,_:&mut (),delta:&mut Point<Pixels>,w:&mut Window,cx:&mut App){
  if *delta==Point::default(){self.child.paint(w,cx)}else{w.paint_transformed_layer(Point::default(),1.,Point::default()-*delta,|w|self.child.paint(w,cx))}
 }
}
