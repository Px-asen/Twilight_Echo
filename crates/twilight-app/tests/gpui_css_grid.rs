//! Layout checks use the real CSS mapper and Taffy tree, without a physical window.
#![cfg(feature="visual-tests")]
use gpui::{prelude::*,AppContext,Bounds,Context,Pixels,Render,TestAppContext,Window,div,px};
use std::{cell::RefCell,collections::BTreeMap,rc::Rc,sync::Arc};
use twilight_theme::native_style::{Element,NativeStylesheet};
use twilight_ui::native_style_scope::{scope,StyleContext};
type Rects=Rc<RefCell<BTreeMap<usize,Bounds<Pixels>>>>;
struct View {css:String,rects:Rects}
impl Render for View {
    fn render(&mut self,_:&mut Window,_:&mut Context<Self>)->impl IntoElement {
        let doc=StyleContext::document(Arc::new(NativeStylesheet::parse(&self.css).unwrap()),Default::default(),&Default::default());
        let mut root=div().w(px(400.)).h(px(300.));
        for index in 0..4 {
            let rects=self.rects.clone();
            let mut node=Element::new("div",&["cell"]);node.id=format!("cell-{index}");
            root=root.child(scope(div().min_w_0(),node).observe_bounds(move|bounds,_,_|{rects.borrow_mut().insert(index,bounds);}));
        }
        scope(root,Element::new("main",&["grid"])).document(doc)
    }
}
#[gpui::test]
fn named_areas_and_explicit_tracks_place_actual_children(cx:&mut TestAppContext) {
    let rects=Rects::default();
    let css=".grid{display:grid;grid-template-columns:[left] 100px [middle] 1fr [right];grid-template-rows:40px 1fr 30px;grid-template-areas:'head head' 'nav body' 'foot foot';gap:10px}.cell{min-width:0}#cell-0{grid-area:head}#cell-1{grid-area:nav}#cell-2{grid-area:body}#cell-3{grid-area:foot}";
    let h=cx.add_window(|_,_|View{css:css.into(),rects:rects.clone()});
    cx.update_window(h.into(),|_,w,c|{w.draw(c).clear(c)}).unwrap();
    let r=rects.borrow();
    assert_eq!((r[&0].size.width.as_f32(),r[&0].size.height.as_f32()),(400.,40.));
    assert_eq!((r[&1].origin.x.as_f32(),r[&1].origin.y.as_f32(),r[&1].size.width.as_f32(),r[&1].size.height.as_f32()),(0.,50.,100.,210.));
    assert_eq!((r[&2].origin.x.as_f32(),r[&2].size.width.as_f32()),(110.,290.));
    assert_eq!((r[&3].origin.y.as_f32(),r[&3].size.width.as_f32()),(270.,400.));
}
#[gpui::test]
fn auto_fit_and_span_follow_available_width(cx:&mut TestAppContext) {
    let rects=Rects::default();
    let h=cx.add_window(|_,_|View{css:".grid{display:grid;width:350px;grid-template-columns:repeat(auto-fit,minmax(100px,1fr));grid-auto-rows:40px;gap:10px}#cell-3{grid-column:span 2}".into(),rects:rects.clone()});
    cx.update_window(h.into(),|_,w,c|{w.draw(c).clear(c)}).unwrap();
    let r=rects.borrow();
    assert_eq!(r[&0].size.width,px(110.));
    assert_eq!(r[&2].origin.x,px(240.));
    assert_eq!((r[&3].origin.y,r[&3].size.width),(px(50.),px(230.)));
}
