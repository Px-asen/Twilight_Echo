//! Author box sizing must reach Taffy's real dimensions and constraints.
#![cfg(feature = "visual-tests")]
use gpui::{AppContext,Context,IntoElement,ParentElement,Render,Styled,TestAppContext,Window,div,px};
use std::{cell::RefCell,rc::Rc,sync::Arc};
use twilight_theme::native_style::{Element,NativeStylesheet};
use twilight_ui::native_style_scope::{scope,StyleContext};

type Sizes=Rc<RefCell<Vec<(f32,f32)>>>;
struct SizingView {css:String,sizes:Sizes}
impl Render for SizingView {
    fn render(&mut self,_:&mut Window,_:&mut Context<Self>)->impl IntoElement {
        let sizes=self.sizes.clone();
        let doc=StyleContext::document(Arc::new(NativeStylesheet::parse(&self.css).unwrap()),Default::default(),&Default::default());
        div().size_full().flex().flex_col().items_start().child(
            scope(div().w(px(120.)).h(px(40.)).px(px(8.)).py(px(6.)).border(px(2.)).flex_shrink_0(),Element::new("div", &["box"]))
                .document(doc).observe_bounds(move|b,_,_|sizes.borrow_mut().push((b.size.width.as_f32(),b.size.height.as_f32())))
        )
    }
}
#[gpui::test]
fn content_box_border_box_and_limits_keep_existing_native_defaults(cx:&mut TestAppContext) {
    for (css,expected) in [
        ("",(120.,40.)),
        (".box{box-sizing:border-box}",(120.,40.)),
        (".box{box-sizing:content-box}",(140.,56.)),
        (".box{box-sizing:initial}",(140.,56.)),
        (".box{box-sizing:content-box;max-width:100px}",(120.,56.)),
        (".box{box-sizing:border-box;max-width:100px}",(100.,40.)),
        (".box{box-sizing:content-box;min-height:60px}",(140.,76.)),
    ] {
        let sizes=Sizes::default();
        let h=cx.add_window(|_,_|SizingView{css:css.into(),sizes:sizes.clone()});
        assert_eq!(*sizes.borrow().last().unwrap(),expected,"{css}");
        cx.update_window(h.into(),|_,w,_|w.remove_window()).unwrap();
    }
}
