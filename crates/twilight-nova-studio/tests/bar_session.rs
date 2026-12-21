use gpui::{AppContext, Context, IntoElement, Render, TestAppContext, Window, div};
use std::rc::Rc;
use twilight_nova_studio::{NovaStudio, Section};

struct Bar(usize);

impl Render for Bar {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[gpui::test]
fn reopening_the_bar_resets_the_embedded_editor_once(cx: &mut TestAppContext) {
    let bar = cx.new(|_| Bar(0));
    let studio = cx.new(|_| NovaStudio::new(None, bar.clone(), |b| b.0 += 1, Rc::new(|_, _| {})));
    studio.update(cx, |s, cx| s.begin(cx));
    assert_eq!(cx.read_entity(&bar, |b, _| b.0), 1);
    studio.update(cx, |s, cx| {
        s.select(Section::Bar, cx);
        s.select(Section::Bar, cx);
        s.select(Section::Looks, cx);
    });
    assert_eq!(cx.read_entity(&bar, |b, _| b.0), 2);
    studio.update(cx, |s, cx| s.select(Section::Bar, cx));
    assert_eq!(cx.read_entity(&bar, |b, _| b.0), 3);
}
