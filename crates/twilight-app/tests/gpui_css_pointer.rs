//! CSS targeting exercises the real shared style mapper, GPUI hit test and dispatch.
#![cfg(feature = "visual-tests")]
use gpui::{
    AppContext, Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, ParentElement, PlatformInput, Render,
    Styled, TestAppContext, Window, div, point, px,
};
use std::{cell::RefCell, rc::Rc, sync::Arc};
use twilight_theme::native_style::{Element, NativeStylesheet};
use twilight_ui::native_style_scope::{StyleContext, scope};

struct PointerView {
    css: String,
    events: Rc<RefCell<Vec<&'static str>>>,
    deferred: bool,
}
impl Render for PointerView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let document = StyleContext::document(
            Arc::new(NativeStylesheet::parse(&self.css).unwrap()), Default::default(), &Default::default(),
        );
        let behind = self.events.clone();
        let parent = self.events.clone();
        let child = self.events.clone();
        let native_child = self.events.clone();
        let child = scope(div().id("child").absolute().left(px(20.)).top(px(20.)).size(px(40.))
            .occlude().on_mouse_down(MouseButton::Left, move |_,_,_| child.borrow_mut().push("child")), Element::new("button", &["child"]));
        let child = if self.deferred { gpui::deferred(child).into_any_element() } else { child.into_any_element() };
        scope(div().size_full().relative()
            .child(div().id("behind").absolute().size(px(200.)).on_mouse_down(MouseButton::Left, move |_,_,_| behind.borrow_mut().push("behind")))
            .child(scope(div().id("parent").absolute().size(px(150.)).occlude()
                .on_mouse_down(MouseButton::Left, move |_,_,_| parent.borrow_mut().push("parent"))
                .child(child)
                // Native content without a semantic wrapper must inherit none too.
                .child(div().id("native-child").absolute().left(px(80.)).top(px(20.)).size(px(40.))
                    .occlude().on_mouse_down(MouseButton::Left, move |_,_,_| native_child.borrow_mut().push("native-child"))),
                Element::new("div", &["parent"])).paint_self(false)), Element::new("main", &[])).document(document)
    }
}

fn press<V:'static>(cx: &mut TestAppContext, h: gpui::WindowHandle<V>, x:f32, y:f32) {
    cx.update_window(h.into(), |_,w,c| {
        let position=point(px(x),px(y));
        w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent {position,..Default::default()}),c);
        w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent {position,button:MouseButton::Left,click_count:1,..Default::default()}),c);
    }).unwrap();
}

#[gpui::test]
fn css_pointer_none_passes_through_and_auto_child_bubbles(cx:&mut TestAppContext) {
    let events=Rc::new(RefCell::new(Vec::new()));
    let h=cx.add_window(|_,_|PointerView {css:".parent{pointer-events:none}.child{pointer-events:auto}".into(),events:events.clone(),deferred:false});
    press(cx,h,140.,140.);
    assert_eq!(&*events.borrow(), &["behind"]);
    events.borrow_mut().clear();
    press(cx,h,90.,30.);
    assert_eq!(&*events.borrow(), &["behind"]);
    events.borrow_mut().clear();
    press(cx,h,30.,30.);
    assert_eq!(&*events.borrow(), &["child","parent"]);
    events.borrow_mut().clear();
    h.update(cx,|view,w,c| {view.css=".parent{pointer-events:auto}".into();c.notify();w.refresh();}).unwrap();
    cx.update_window(h.into(), |_,w,c|{w.draw(c).clear(c);}).unwrap();
    press(cx,h,140.,140.);
    assert_eq!(&*events.borrow(), &["parent"]);
}

#[gpui::test]
fn css_display_none_removes_descendant_hitboxes_and_restores(cx:&mut TestAppContext) {
    let events=Rc::new(RefCell::new(Vec::new()));
    let h=cx.add_window(|_,_|PointerView {css:".parent{display:none}.child{display:block;pointer-events:auto}".into(),events:events.clone(),deferred:false});
    press(cx,h,30.,30.);
    assert_eq!(&*events.borrow(), &["behind"]);
    events.borrow_mut().clear();
    h.update(cx,|view,w,c| {view.css=".parent{display:block}".into();c.notify();w.refresh();}).unwrap();
    cx.update_window(h.into(), |_,w,c|{w.draw(c).clear(c);}).unwrap();
    press(cx,h,140.,140.);
    assert_eq!(&*events.borrow(), &["parent"]);
}

#[gpui::test]
fn css_pointer_policy_survives_deferred_children(cx:&mut TestAppContext) {
    let events=Rc::new(RefCell::new(Vec::new()));
    let h=cx.add_window(|_,_|PointerView {css:".parent{pointer-events:none}".into(),events:events.clone(),deferred:true});
    press(cx,h,30.,30.);
    assert_eq!(&*events.borrow(), &["behind"]);
    events.borrow_mut().clear();
    h.update(cx,|view,w,c| {view.css=".parent{pointer-events:none}.child{pointer-events:auto}".into();c.notify();w.refresh();}).unwrap();
    cx.update_window(h.into(), |_,w,c|{w.draw(c).clear(c);}).unwrap();
    press(cx,h,30.,30.);
    assert_eq!(&*events.borrow(), &["child","parent"]);
}

struct KeyboardView { focus:gpui::FocusHandle, clicks:Rc<RefCell<usize>> }
impl Render for KeyboardView {
    fn render(&mut self,_:&mut Window,_:&mut Context<Self>)->impl IntoElement {
        use gpui::StatefulInteractiveElement;
        let clicks=self.clicks.clone();
        let document=StyleContext::document(Arc::new(NativeStylesheet::parse("button{pointer-events:none}").unwrap()),Default::default(),&Default::default());
        scope(div().id("keyboard").size(px(80.)).track_focus(&self.focus).tab_stop(true)
            .on_click(move |_,_,_|*clicks.borrow_mut()+=1),Element::new("button", &[])).document(document)
    }
}
#[gpui::test]
fn css_pointer_none_keeps_keyboard_activation(cx:&mut TestAppContext) {
    let clicks=Rc::new(RefCell::new(0));
    let h=cx.add_window(|_,c|KeyboardView {focus:c.focus_handle(),clicks:clicks.clone()});
    h.update(cx,|v,w,c|w.focus(&v.focus,c)).unwrap();
    cx.update_window(h.into(), |_,w,c| {
        w.draw(c).clear(c);
        let keystroke=gpui::Keystroke::parse("enter").unwrap();
        w.dispatch_keystroke(keystroke.clone(),c);
        w.dispatch_event(PlatformInput::KeyUp(gpui::KeyUpEvent{keystroke}),c);
    }).unwrap();
    assert_eq!(*clicks.borrow(),1);
}

struct CachedButton { events:Rc<RefCell<Vec<&'static str>>> }
impl Render for CachedButton {
    fn render(&mut self,_:&mut Window,_:&mut Context<Self>)->impl IntoElement {
        let events=self.events.clone();
        div().id("cached").size(px(80.)).occlude().on_mouse_down(MouseButton::Left,move|_,_,_|events.borrow_mut().push("cached"))
    }
}
struct CachedParent { enabled:bool, child:gpui::Entity<CachedButton>, events:Rc<RefCell<Vec<&'static str>>> }
impl Render for CachedParent {
    fn render(&mut self,_:&mut Window,_:&mut Context<Self>)->impl IntoElement {
        let events=self.events.clone();
        let mut parent=div().absolute().size(px(100.)).child(self.child.clone().cached(Default::default()));
        parent.style().pointer_events=Some(self.enabled);
        div().relative().size_full()
            .child(div().id("cached-behind").absolute().size(px(100.)).on_mouse_down(MouseButton::Left,move|_,_,_|events.borrow_mut().push("behind")))
            .child(parent)
    }
}
#[gpui::test]
fn changing_ancestor_pointer_policy_invalidates_cached_hitboxes(cx:&mut TestAppContext) {
    let events=Rc::new(RefCell::new(Vec::new()));
    let h=cx.add_window(|_,c|CachedParent {enabled:true,child:c.new(|_|CachedButton {events:events.clone()}),events:events.clone()});
    for (enabled,expected) in [(true,"cached"),(false,"behind"),(true,"cached")] {
        h.update(cx,|v,_,c|{v.enabled=enabled;c.notify();}).unwrap();
        cx.run_until_parked();
        cx.update_window(h.into(),|_,w,c|{w.draw(c).clear(c);}).unwrap();
        events.borrow_mut().clear();press(cx,h,30.,30.);
        assert_eq!(&*events.borrow(), &[expected]);
    }
}
