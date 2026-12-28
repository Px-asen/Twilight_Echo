//! Run in a desktop session to exercise the actual Metal / Vulkan sprite shaders.
#[cfg(windows)]
fn main() {}

#[cfg(unix)]
#[path = "unix_projection/backdrop.rs"]
mod backdrop;

#[cfg(unix)]
fn main() {
    use gpui::{prelude::*, *};
    use image::{Frame, Rgba, RgbaImage};
    use std::sync::Arc;
    use twilight_gpu_fx::cover_mipmap::{CoverMipmapSurface, RotatedCover};
    use twilight_gpu_fx::mv_video::{
        MvDecodedPixels, MvDisplayMode, MvVideoSurface, WallpaperFit, WallpaperPresentation,
    };

    struct Sample(Arc<RenderImage>);
    impl Render for Sample {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let img = self.0.clone();
            div().size_full().bg(rgb(0x101010)).child(
                canvas(
                    |_, _, _| (),
                    move |_, _, w, _| {
                        let d = w.scale_factor();
                        let clip = Bounds::new(point(px(0.), px(0.)), size(px(200.), px(200.)));
                        w.paint_custom_surface(
                            clip,
                            Corners::default(),
                            Arc::new(RotatedCover {
                                image: CoverMipmapSurface {
                                    image: img.clone(),
                                    frame: 0,
                                    source_bounds: [0., 0., 200. * d, 200. * d],
                                    image_bounds: [40. * d, 40. * d, 120. * d, 120. * d],
                                    opacity: 1.,
                                    cache: Default::default(),
                                    sampling: Default::default(),
                                },
                                angle_radians: std::f32::consts::FRAC_PI_4,
                                inner_side: 120. * d,
                                inner_radius: 16. * d,
                            }),
                        );
                        let mask = ContentMask {
                            bounds: Bounds::new(point(px(230.), px(0.)), size(px(160.), px(200.))),
                        };
                        w.with_content_mask(Some(mask), |w| {
                            w.paint_projected_image(
                                [
                                    [210., 20., 1.],
                                    [370., 60., 2.],
                                    [210., 180., 1.],
                                    [370., 140., 2.],
                                ],
                                size(px(160.), px(160.)),
                                Bounds::new(point(0., 0.), size(1., 1.)),
                                Corners::default(),
                                img,
                                0,
                            )
                            .unwrap();
                        });
                        let video = Arc::new(MvVideoSurface::new(MvDisplayMode::Wallpaper));
                        let mut frame = SurfaceRgbaFrame::from_rgba(
                            4,
                            1,
                            Arc::from([
                                255, 0, 0, 255, 255, 0, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255,
                            ]),
                        );
                        frame.uv_origin = [0.5, 0.];
                        frame.uv_size = [0.5, 1.];
                        video.set_picture(Some(MvDecodedPixels::Rgba(frame)));
                        video.set_wallpaper_layout(WallpaperPresentation {
                            fit: WallpaperFit::Fill,
                            x: 0.125,
                            zoom: 0.5,
                            darkening: 0.,
                            ..Default::default()
                        });
                        w.paint_custom_surface(
                            Bounds::new(point(px(400.), px(0.)), size(px(200.), px(200.))),
                            Corners::default(),
                            video,
                        );
                    },
                )
                .size_full(),
            )
        }
    }
    gpui_platform::application().run(move |cx| {
        twilight_app::fonts::register_bundled_fonts(cx).unwrap();
        let text = cx.text_system();
        for (family, ch) in [("primeicons", '\u{e900}'), ("Space Grotesk", 'm')] {
            let font = Font {
                family: family.into(),
                ..Default::default()
            };
            let id = text.resolve_font(&font);
            assert_eq!(text.get_font_for_id(id).as_ref(), Some(&font));
            assert!(text.advance(id, px(16.), ch).unwrap().width > px(0.));
        }
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(600.), px(200.)));
        let options = WindowOptions {
            show: false,
            focus: false,
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        };
        let handle = cx
            .open_window_sync(options, |_, cx| {
                cx.new(|_| {
                    let bgra = RgbaImage::from_fn(128, 128, |x, _| {
                        if x < 64 {
                            Rgba([0, 0, 255, 255])
                        } else {
                            Rgba([255, 0, 0, 255])
                        }
                    });
                    Sample(Arc::new(RenderImage::new(vec![Frame::new(bgra)])))
                })
            })
            .unwrap();
        cx.update_window(handle.into(), |_, w, cx| {
            let _ = w.draw(cx);
            let image = w.render_to_image().unwrap();
            if let Some(path) = std::env::args_os().nth(1) {
                image.save(path).unwrap();
            }
            let pixel = |x: f32, y: f32| {
                image
                    .get_pixel((x * w.scale_factor()) as u32, (y * w.scale_factor()) as u32)
                    .0
            };
            assert!(
                pixel(100., 50.)[0] > 230 && pixel(100., 150.)[2] > 230,
                "rotation or channel order"
            );
            assert!(
                pixel(50., 50.)[0] < 40 && pixel(100., 18.)[0] < 40,
                "rotated corner clip"
            );
            assert!(pixel(220., 100.)[0] < 40, "content mask");
            assert!(pixel(476., 100.)[0] < 5 && pixel(476., 100.)[1] > 245, "source crop sampled its neighbor");
            // With clip-w doubling from left to right, u=0.5 lands at x=316.67 rather than 290.
            assert!(
                pixel(302., 100.)[0] > 230 && pixel(330., 100.)[2] > 230,
                "perspective interpolation"
            );
            assert!(
                pixel(465., 100.)[1] < 10
                    && pixel(500., 100.)[1] > 230
                    && pixel(565., 100.)[1] > 230
                    && pixel(580., 100.)[1] < 10,
                "wallpaper crop, offset, zoom or bars"
            );
        })
        .unwrap();
        let output = std::env::args_os().nth(1).map(std::path::PathBuf::from);
        backdrop::check(cx, output.map(|path| path.with_extension("backdrop.png")).as_deref());
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(20))
                .await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
