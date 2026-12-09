//! The settings preview paints the same shaped glyph surfaces as the detached lyric window.
use crate::{ActiveThemeState, lyric_text};
use gpui::{App, FontWeight, IntoElement, RenderOnce, Window, div, prelude::*, px};
use serde_json::Value;
use std::sync::Arc;

#[derive(IntoElement)]
pub(super) struct DesktopLyricsPreview(pub Value);

impl RenderOnce for DesktopLyricsPreview {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let prefs = self.0;
        let vertical = prefs["writingMode"] == "vertical";
        let double = prefs["displayMode"] != "single";
        let align = prefs["textAlign"].as_str().unwrap_or("center");
        let size = prefs["fontSize"].as_f64().unwrap_or(36.).min(36.) as f32;
        let gap = prefs["lineGap"].as_f64().unwrap_or(12.) as f32;
        let (active, mut inactive) = super::lyrics_colors(&prefs);
        inactive.a *= prefs["inactiveOpacity"].as_f64().unwrap_or(62.) as f32 / 100.;
        let family = match prefs["fontFamily"].as_str().unwrap_or("MiSans") {
            "system" => "Segoe UI".into(),
            "follow" => cx
                .try_global::<ActiveThemeState>()
                .and_then(|t| t.tokens.fonts("typography.rounded").first().cloned())
                .unwrap_or_else(|| "Inter".into()),
            selected => selected.to_owned().into(),
        };
        let mut font = gpui::font(family);
        font.weight = FontWeight(prefs["fontWeight"].as_f64().unwrap_or(400.) as f32);
        let cache = window.use_keyed_state("desktop-lyrics-preview-glyphs", cx, |_, _| {
            lyric_text::Cache::default()
        });
        let lines = cache.update(cx, |cache, cx| {
            cache.begin();
            let mut lines = Vec::new();
            for (index, text, translation, romanization) in [
                (
                    0,
                    "晚风拂过回响",
                    "The evening wind carries the echo",
                    "Wǎnfēng fúguò huíxiǎng",
                ),
                (
                    1,
                    "下一句落在星光里",
                    "The next line rests in starlight",
                    "Xià yījù luò zài xīngguāng lǐ",
                ),
            ] {
                if index == 1 && !double {
                    continue;
                }
                let style = lyric_text::Style {
                    font: font.clone(),
                    size,
                    height: size * 1.1,
                    vertical,
                    color: if index == 0 {
                        active.into()
                    } else {
                        inactive.into()
                    },
                    end_color: None,
                    outline: if prefs["textOutline"] == false {
                        0.
                    } else {
                        1.
                    },
                    shadow: 0.72,
                    shadow_blur: 4.
                        + 12. * prefs["shadowStrength"].as_f64().unwrap_or(60.) as f32 / 100.,
                    scale: window.scale_factor(),
                    fade: None,
                };
                let primary = cache.get(text, style.clone(), window);
                let primary_extent = primary.height;
                let mut line = div()
                    .flex()
                    .flex_shrink_0()
                    .when(vertical, |d| d.flex_row_reverse().h(px(primary_extent)))
                    .when(!vertical, |d| d.flex_col())
                    .when(!vertical && align == "center", |d| d.items_center())
                    .when(!vertical && align == "left", |d| d.items_start())
                    .when(!vertical && align == "right", |d| d.items_end())
                    .child(primary.element());
                for (shown, text, alpha) in [
                    (prefs["translationVisible"] == true, translation, 0.62),
                    (prefs["romanizationVisible"] == true, romanization, 0.48),
                ] {
                    if !shown {
                        continue;
                    }
                    let mut style = style.clone();
                    style.font.weight = FontWeight::NORMAL;
                    style.size = 11.6667;
                    style.height = 15.;
                    style.color = gpui::white().opacity(alpha);
                    style.outline = 0.;
                    let bitmap = cache.get(text, style, window);
                    let offset = match align {
                        "left" => 4.,
                        "right" => (primary_extent - bitmap.height).max(4.),
                        _ => (primary_extent - bitmap.height + 4.).max(0.) / 2.,
                    };
                    line = line.child(
                        div()
                            .when(vertical, |d| d.mt(px(offset)))
                            .when(!vertical, |d| d.mt(px(4.)))
                            .child(bitmap.element()),
                    );
                }
                lines.push((line, primary_extent));
            }
            cache.finish(cx);
            lines
        });
        let background = window.use_keyed_state("desktop-lyrics-preview-background", cx, |_, _| {
            None::<PreviewBackground>
        });
        let backdrop = gpui::canvas(
            move |bounds, window, cx| {
                background.update(cx, |saved, cx| {
                    let scale = window.scale_factor();
                    let width = (bounds.size.width.as_f32() * scale).ceil().max(1.) as u32;
                    let height = (bounds.size.height.as_f32() * scale).ceil().max(1.) as u32;
                    if saved.as_ref().is_none_or(|s| {
                        s.width != width || s.height != height || s.active != active
                    }) {
                        if let Some(old) = saved.take() {
                            cx.drop_image(old.image, None);
                        }
                        *saved = Some(PreviewBackground::new(width, height, active));
                    }
                    saved.as_ref().unwrap().image.clone()
                })
            },
            |bounds, image, window, _| {
                let _ = window.paint_image(
                    bounds,
                    bounds,
                    gpui::Corners::all(px(18.)),
                    image,
                    0,
                    false,
                );
            },
        )
        .absolute()
        .inset_0();
        let annotation_count = u32::from(prefs["translationVisible"] == true)
            + u32::from(prefs["romanizationVisible"] == true);
        let column_width = size * 1.1 + annotation_count as f32 * 15.;
        let preview_width = 24.
            + column_width * if double { 2. } else { 1. }
            + if double { gap.min(10.) } else { 0. };
        let mut content = div().relative().flex();
        if vertical {
            // CSS grid auto-placement puts column two first, then column one on the next row.
            // Preserve that visible diagonal arrangement rather than flattening the two rows.
            let first_height = lines.first().map_or(0., |(_, h)| *h);
            content = content
                .flex_row_reverse()
                .items_start()
                .gap(px(gap.min(10.)));
            for (index, (line, _)) in lines.into_iter().enumerate() {
                content =
                    content.child(line.when(index == 1, |d| d.mt(px(first_height + gap.min(10.)))));
            }
        } else {
            content = content
                .flex_col()
                .gap(px(gap))
                .when(align == "center", |d| d.items_center())
                .when(align == "left", |d| d.items_start())
                .when(align == "right", |d| d.items_end())
                .children(lines.into_iter().map(|(line, _)| line));
        }
        div()
            .relative()
            .flex()
            .flex_col()
            .justify_center()
            .rounded(px(18.))
            .overflow_hidden()
            .shadow(vec![gpui::BoxShadow {
                color: gpui::white().opacity(0.08),
                offset: gpui::point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(1.),
                inset: true,
            }])
            .when(!vertical, |d| {
                d.w_full().min_h(px(150.)).py(px(25.)).px(px(30.))
            })
            .when(vertical, |d| {
                d.w(px(preview_width))
                    .max_w_full()
                    .py(px(14.))
                    .px(px(12.))
                    .mx_auto()
            })
            .child(backdrop)
            .child(content)
            .on_children_prepainted(|bounds, _, cx| {
                crate::audit::record("desktop-preview-lines".into(), bounds, cx)
            })
    }
}

struct PreviewBackground {
    width: u32,
    height: u32,
    active: gpui::Rgba,
    image: Arc<gpui::RenderImage>,
}
impl PreviewBackground {
    fn new(width: u32, height: u32, active: gpui::Rgba) -> Self {
        let mut pixels = image::RgbaImage::new(width, height);
        let (w, h) = (width as f32, height as f32);
        let radius = (w * 0.8).hypot(h * 0.85) * 0.38;
        for (x, y, pixel) in pixels.enumerate_pixels_mut() {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let gradient = ((x + y) / (w + h)).clamp(0., 1.);
            let overlay = (1. - (x - w * 0.2).hypot(y - h * 0.15) / radius).clamp(0., 1.) * 0.24;
            let channel = |a: f32, b: f32, tint: f32| {
                ((a + (b - a) * gradient) * (1. - overlay) + tint * 255. * overlay).round() as u8
            };
            *pixel = image::Rgba([
                channel(45., 24., active.b),
                channel(35., 18., active.g),
                channel(32., 17., active.r),
                255,
            ]);
        }
        Self {
            width,
            height,
            active,
            image: Arc::new(gpui::RenderImage::new(vec![image::Frame::new(pixels)])),
        }
    }
}
