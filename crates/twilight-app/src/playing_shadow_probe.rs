//! Native GPU evidence for the opt-in CSS outset shadow used by the standard bar.
use super::*;

struct ShadowEvidence;
impl gpui::Render for ShadowEvidence {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        gpui::div().size_full().bg(gpui::rgb(0xf2eadc)).child(
            gpui::canvas(
                |_, _, _| (),
                |_, _, window, _| {
                    for row in 0..2 {
                        for column in 0..3 {
                            let bounds = gpui::Bounds::new(
                                gpui::point(
                                    px(40. + 160. * column as f32),
                                    px(40. + 160. * row as f32),
                                ),
                                gpui::size(px(100.), px(80.)),
                            );
                            let corners = gpui::Corners::all(px(20.));
                            let shadow = gpui::BoxShadow {
                                color: gpui::Hsla::black().opacity(0.35),
                                offset: if row == 0 {
                                    gpui::point(px(12.), px(8.))
                                } else {
                                    gpui::point(px(-8.), px(10.))
                                },
                                spread_radius: px(if row == 0 { 8. } else { -4. }),
                                blur_radius: px(if row == 0 { 0. } else { 4. }),
                                inset: false,
                            };
                            if column == 1 {
                                window.paint_drop_shadows(bounds, corners, &[shadow.clone()]);
                            }
                            window.paint_quad(
                                gpui::fill(
                                    bounds,
                                    gpui::Hsla::from(gpui::rgb(0xf2eadc)).opacity(0.72),
                                )
                                .corner_radii(corners),
                            );
                            if column == 2 {
                                window.paint_css_outset_shadows(bounds, corners, &[shadow]);
                            }
                        }
                    }
                },
            )
            .size_full(),
        )
    }
}

pub(super) async fn capture(out: &Path, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    let handle = cx.update(|cx| {
        let mut options = main_window_options(cx);
        options.show = false;
        options.focus = false;
        options.window_min_size = Some(gpui::size(px(320.), px(320.)));
        options.window_bounds = Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(
            gpui::point(px(0.), px(0.)),
            gpui::size(px(520.), px(340.)),
        )));
        cx.open_window_sync(options, |_, cx| cx.new(|_| ShadowEvidence))
    })?;
    cx.background_executor()
        .timer(Duration::from_millis(50))
        .await;
    // Drawing renders the root entity. Update only the window here; borrowing
    // ShadowEvidence itself during draw would recursively update that entity.
    let values=cx.update_window(handle.into(),|_,window,cx| {
        hidden(window)?;window.refresh();window.draw(cx).clear(cx);
        let image=window.render_to_image()?;
        image.save(out.join("shadow-evidence.png"))?;
        let at=|column:i32,x:i32,y:i32|image.get_pixel((40+160*column+x) as u32,(40+y) as u32).0;
        let mut rows=Vec::new();
        for row in 0..2 {
            let y=160*row;
            let points=[("center",50,40+y),("outsideRight",110,40+y),("roundedCorner",98,4+y),("insideRoundedEdge",50,5+y),("outsideLeft",-2,50+y)];
            let pixels=points.into_iter().map(|(name,x,y)|(name,[at(0,x,y),at(1,x,y),at(2,x,y)])).collect::<std::collections::BTreeMap<_,_>>();
            anyhow::ensure!(pixels["center"][0]==pixels["center"][2],"CSS outset shadow leaked into its center: {pixels:?}");
            anyhow::ensure!(pixels["center"][1][0]+10<pixels["center"][0][0],"legacy control did not reproduce the translucent-shadow defect");
            anyhow::ensure!(pixels["insideRoundedEdge"][0]==pixels["insideRoundedEdge"][2],"cutout followed the shifted silhouette instead of original element");
            if row==0 {
                anyhow::ensure!(pixels["outsideRight"][2][0]+20<pixels["outsideRight"][0][0],"positive spread/offset shadow was lost");
                anyhow::ensure!(pixels["roundedCorner"][2][0]+20<pixels["roundedCorner"][0][0],"rounded cutout was replaced by a rectangular clip");
            } else {
                anyhow::ensure!(pixels["outsideLeft"][2][0]+5<pixels["outsideLeft"][0][0],"negative spread/offset blurred tail was lost");
            }
            rows.push(json!({"offset":if row==0 {[12,8]}else{[-8,10]},"spread":if row==0 {8}else{-4},"sigma":if row==0 {0}else{4},"radius":20,"pixels":pixels}));
        }
        Ok::<_,anyhow::Error>(json!({"columns":["none","legacy","css-outset"],"rows":rows,"hidden":true,
            "checks":{"legacyDefectReproduced":true,"centerMatchesNoShadow":true,"originalRoundedCutout":true,"positiveAndNegativeSpread":true,"nonzeroOffset":true}}))
    })??;
    fs::write(
        out.join("shadow-evidence.json"),
        serde_json::to_vec_pretty(&values)?,
    )?;
    handle.update(cx, |_, window, _| window.remove_window())?;
    Ok(values)
}
