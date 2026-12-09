//! Visibility retains geometry and permits visible descendants, including cached/deferred content.
#![cfg(feature="visual-tests")]
use gpui::{AppContext,Context,IntoElement,InteractiveElement,ParentElement,Render,Styled,TestAppContext,Window,div,px,rgb};
use std::{cell::RefCell,rc::Rc,sync::Arc};
use twilight_theme::native_style::{Element,NativeStylesheet};
use twilight_ui::native_style_scope::{scope,StyleContext};
type Events=Rc<RefCell<Vec<&'static str>>>;
struct Child {visible:bool,focus:gpui::FocusHandle,events:Events}
impl Render for Child {
    fn render(&mut self,_:&mut Window,_:&mut Context<Self>)->impl IntoElement {
        let events=self.events.clone();let mut button=div().id("child").size(px(30.)).bg(rgb(0x22bb44)).track_focus(&self.focus).tab_stop(true)
            .on_mouse_down(gpui::MouseButton::Left,move|_,_,_|events.borrow_mut().push("child"));
        if self.visible {button.style().css_visibility=Some(gpui::Visibility::Visible);}
        button
    }
}

#[gpui::test]
fn hiding_focused_content_blurs_and_blocks_refocus_until_visible(cx:&mut TestAppContext) {
    let events=Events::default();
    let h=cx.add_window(|_,c|Parent{hidden:false,deferred:false,child:c.new(|c|Child{visible:false,focus:c.focus_handle(),events:events.clone()}),events:events.clone(),rects:Default::default()});
    let focus=h.update(cx,|v,_,c|v.child.read(c).focus.clone()).unwrap();
    h.update(cx,|_,w,c|w.focus(&focus,c)).unwrap();
    h.update(cx,|v,_,c|{v.hidden=true;c.notify();}).unwrap();
    cx.run_until_parked();
    cx.update_window(h.into(),|_,w,c|{w.draw(c).clear(c);assert!(!focus.is_focused(w));w.focus(&focus,c);assert!(!focus.is_focused(w));}).unwrap();
    h.update(cx,|v,_,c|{v.hidden=false;c.notify();}).unwrap();
    cx.run_until_parked();
    cx.update_window(h.into(),|_,w,c|{w.draw(c).clear(c);w.focus(&focus,c);assert!(focus.is_focused(w));}).unwrap();
}
struct Parent {hidden:bool,deferred:bool,child:gpui::Entity<Child>,events:Events,rects:Rc<RefCell<Vec<(f32,f32)>>>}
impl Render for Parent {
    fn render(&mut self,_:&mut Window,_:&mut Context<Self>)->impl IntoElement {
        let css=if self.hidden{".parent{visibility:hidden}"}else{".parent{visibility:visible}"};
        let doc=StyleContext::document(Arc::new(NativeStylesheet::parse(css).unwrap()),Default::default(),&Default::default());
        let events=self.events.clone();let rects=self.rects.clone();
        let child=self.child.clone().cached(Default::default());
        let child=if self.deferred{gpui::deferred(child).into_any_element()}else{child.into_any_element()};
        scope(div().relative().size(px(100.)).bg(rgb(0xbb2244))
            .on_mouse_down(gpui::MouseButton::Left,move|_,_,_|events.borrow_mut().push("parent"))
            .child(child),Element::new("div", &["parent"]))
            .document(doc).observe_bounds(move|b,_,_|rects.borrow_mut().push((b.size.width.as_f32(),b.size.height.as_f32())))
    }
}
#[gpui::test]
fn css_visibility_keeps_layout_restores_descendants_and_invalidates_caches(cx:&mut TestAppContext) {
    for deferred in [false,true] {
        let events=Events::default();let rects=Rc::new(RefCell::new(Vec::new()));
        let h=cx.add_window(|_,c|Parent{hidden:false,deferred,child:c.new(|c|Child{visible:false,focus:c.focus_handle(),events:events.clone()}),events:events.clone(),rects:rects.clone()});
        for (hidden,visible,red,green) in [(false,false,1,1),(true,false,0,0),(true,true,0,1),(false,true,1,1)] {
            h.update(cx,|v,_,c|{v.hidden=hidden;v.child.update(c,|child,c|{child.visible=visible;c.notify();});c.notify();}).unwrap();
            cx.run_until_parked();
            // A second frame exercises retained view paint, not only fresh drawing.
            for _ in 0..2 {cx.update_window(h.into(),|_,w,c|{w.draw(c).clear(c);}).unwrap();}
            cx.update_window(h.into(),|_,w,c|{
                assert_eq!(w.test_solid_quad_count(rgb(0xbb2244).into()),red,"parent {hidden}/{visible}/{deferred}");
                assert_eq!(w.test_solid_quad_count(rgb(0x22bb44).into()),green,"child {hidden}/{visible}/{deferred}");
                events.borrow_mut().clear();
                let position=gpui::point(px(10.),px(10.));
                w.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent{position,..Default::default()}),c);
                w.dispatch_event(gpui::PlatformInput::MouseDown(gpui::MouseDownEvent{position,button:gpui::MouseButton::Left,click_count:1,..Default::default()}),c);
            }).unwrap();
            assert_eq!(*rects.borrow().last().unwrap(),(100.,100.));
            assert_eq!(&*events.borrow(),if green==1{&["child","parent"][..]}else{&[][..]});
        }
    }
}
