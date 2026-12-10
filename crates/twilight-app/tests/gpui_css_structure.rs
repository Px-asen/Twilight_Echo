#![cfg(feature="visual-tests")]
use gpui::{prelude::*,AppContext,Bounds,Context,Pixels,Render,TestAppContext,Window,div,px};
use std::{cell::RefCell,rc::Rc,sync::Arc,collections::BTreeMap};
use twilight_theme::native_style::{Element,NativeStylesheet};
use twilight_ui::native_style_scope::{scope,StyleContext};
type Observed=Rc<RefCell<BTreeMap<usize,Bounds<Pixels>>>>;
struct View {selected:bool,count:usize,observed:Observed,sheet:Arc<NativeStylesheet>}
impl Render for View {
    fn render(&mut self,_:&mut Window,_:&mut Context<Self>)->impl IntoElement {
        let mut list=div().flex().flex_col().items_stretch();
        for index in 0..self.count {
            let observed=self.observed.clone();
            let mut element=Element::new("button",&["item"]);
            if index+1==self.count&&self.selected {element.classes.push("selected".into());}
            list=list.child(scope(div().flex_shrink_0(),element).observe_bounds(move|bounds,_,_|{observed.borrow_mut().insert(index+1,bounds);}));
        }
        let observed=self.observed.clone();
        scope(list,Element::new("section",&["list"]))
            .document(StyleContext::document(self.sheet.clone(),Default::default(),&Default::default()))
            .observe_bounds(move|bounds,_,_|{observed.borrow_mut().insert(0,bounds);})
    }
}
#[gpui::test]
fn actual_siblings_descendants_and_container_queries_settle_in_the_same_frame(cx:&mut TestAppContext) {
    let sheet=Arc::new(NativeStylesheet::parse(".list{width:80px;container-type:inline-size}.list:has(.selected){width:200px}.item{height:10px}.item+.item{height:20px}.item:nth-last-child(1){height:30px}@container(min-width:100px){.item{min-height:15px}}").unwrap());
    let observed=Observed::default();
    let h=cx.add_window(|_,_|View{selected:true,count:3,observed:observed.clone(),sheet});
    {
        let r=observed.borrow();assert_eq!(r[&0].size.width,px(200.));
        assert_eq!([r[&1].size.height,r[&2].size.height,r[&3].size.height],[px(15.),px(20.),px(30.)]);
    }
    h.update(cx,|v,_,c|{v.selected=false;v.count=2;c.notify();}).unwrap();
    cx.update_window(h.into(),|_,w,c|{w.draw(c).clear(c)}).unwrap();
    let r=observed.borrow();assert_eq!(r[&0].size.width,px(80.));
    assert_eq!([r[&1].size.height,r[&2].size.height],[px(10.),px(30.)]);
}
