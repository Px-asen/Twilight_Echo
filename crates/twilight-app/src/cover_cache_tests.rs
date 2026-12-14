//! Count real atlas entries rather than inferring uploads from the rendered scene.

use gpui::{
    AppContext, Bounds, ContentMask, Context, Entity, IntoElement, ParentElement, Render,
    RenderImage, Styled, TestAppContext, Window, canvas, div, point, px, size,
};
use image::{Frame, RgbaImage};
use std::sync::Arc;

struct CoverStrip(Vec<Arc<RenderImage>>);

impl Render for CoverStrip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let covers = self.0.clone();
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let rect = |x| Bounds::new(point(px(x), px(0.)), size(px(32.), px(32.)));
                let mask = ContentMask {
                    bounds: Bounds::new(point(px(0.), px(0.)), size(px(256.), px(32.))),
                };
                window.with_content_mask(Some(mask), |w| {
                    for (i, image) in covers[..96].iter().enumerate() {
                        let r = rect(i as f32 * 32.);
                        w.paint_image(r, r, Default::default(), image.clone(), 0, false)
                            .unwrap();
                    }
                    let r = rect(255.875);
                    w.paint_image_subpixel(r, r, Default::default(), covers[96].clone(), 0, false)
                        .unwrap();
                    for (index, x, offset) in [(97, 300., -100.), (98, 0., 300.)] {
                        w.paint_transformed_layer(
                            Default::default(),
                            1.,
                            point(px(offset), px(0.)),
                            |w| {
                                let r = rect(x);
                                w.paint_image(
                                    r,
                                    r,
                                    Default::default(),
                                    covers[index].clone(),
                                    0,
                                    false,
                                )
                                .unwrap();
                            },
                        );
                    }
                });
            },
        )
        .size(px(320.))
    }
}

#[gpui::test]
fn only_visible_covers_enter_the_atlas(cx: &mut TestAppContext) {
    let covers: Vec<_> = (0..99)
        .map(|_| Arc::new(RenderImage::new(vec![Frame::new(RgbaImage::new(96, 96))])))
        .collect();
    let h = cx.add_window(|_, _| CoverStrip(covers.clone()));
    cx.update_window(h.into(), |_, w, cx| {
        w.draw(cx).clear(cx);
        let entries: Vec<_> = covers
            .iter()
            .enumerate()
            .filter_map(|(i, image)| w.has_image_atlas_entry(image).then_some(i))
            .collect();
        eprintln!("cover atlas: {} / {} entries", entries.len(), covers.len());
        assert_eq!(entries, [0, 1, 2, 3, 4, 5, 6, 7, 96, 97]);
    })
    .unwrap();
}

struct Page;
impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size(px(32.))
    }
}

struct Routes([Entity<Page>; 2], usize);
impl Render for Routes {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(self.0[self.1].clone().cached(Default::default()))
    }
}

#[gpui::test]
fn mounted_views_follow_cached_frames_and_page_switches(cx: &mut TestAppContext) {
    let h = cx.add_window(|_, cx| Routes([cx.new(|_| Page), cx.new(|_| Page)], 0));
    for index in [0, 0, 1, 1, 0] {
        let ids = h
            .update(cx, |pages, _, cx| {
                if pages.1 != index {
                    pages.1 = index;
                    cx.notify();
                }
                pages.0.each_ref().map(Entity::entity_id)
            })
            .unwrap();
        cx.update_window(h.into(), |_, w, cx| {
            w.draw(cx).clear(cx);
            assert!(w.was_view_rendered(ids[index]));
            assert!(!w.was_view_rendered(ids[1 - index]));
        })
        .unwrap();
    }
}
