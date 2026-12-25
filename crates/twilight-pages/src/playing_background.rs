//! PlayingMusic's fluid scrim and low-opacity accent layers over the existing GPU canvas.
use super::*;
use gpui::{App, Div, ObjectFit};

/// The accent layer is a faint, smooth gradient. The CPU draws it at this fraction of the window
/// and the GPU stretches it, so a new cover color or a resize does not hold up the frame.
const ACCENT_RASTER_SCALE: f32 = 1. / 8.;

#[derive(Default)]
pub(super) struct AccentCache {
    source: String,
    image: Option<Arc<gpui::RenderImage>>,
}

impl AccentCache {
    fn image(
        &mut self,
        source: String,
        width: i32,
        height: i32,
        cx: &App,
    ) -> Arc<gpui::RenderImage> {
        if self.source != source || self.image.is_none() {
            let renderer = cx.svg_renderer();
            let parsed = renderer
                .parse_svg(source.as_bytes())
                .expect("generated fluid accent SVG");
            self.image = Some(
                renderer
                    .render_parsed(
                        &parsed,
                        gpui::SvgSize::ExactSize(gpui::size(width.into(), height.into())),
                    )
                    .expect("generated fluid accent raster"),
            );
            self.source = source;
        }
        self.image.as_ref().unwrap().clone()
    }
}

fn default_scrim(color: gpui::Rgba, alphas: [f32; 3]) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let split = bounds.size.height * 0.46;
            let top = gpui::Bounds::new(bounds.origin, gpui::size(bounds.size.width, split));
            let bottom = gpui::Bounds::new(
                gpui::point(bounds.left(), bounds.top() + split),
                gpui::size(bounds.size.width, bounds.size.height - split),
            );
            for (area, start, end) in [(top, alphas[0], alphas[1]), (bottom, alphas[1], alphas[2])]
            {
                let stop = |alpha, position| {
                    gpui::linear_color_stop(gpui::Rgba { a: alpha, ..color }, position)
                };
                window.paint_quad(gpui::fill(
                    area,
                    gpui::linear_gradient(180., stop(start, 0.), stop(end, 1.)),
                ));
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

fn color_stop(color: gpui::Rgba, opacity: f32, offset: f32) -> String {
    format!(
        r#"<stop offset="{offset}" stop-color="rgb({},{},{})" stop-opacity="{}"/>"#,
        color.r * 255.,
        color.g * 255.,
        color.b * 255.,
        color.a * opacity
    )
}

fn radial(
    id: &str,
    width: f32,
    height: f32,
    center: [f32; 2],
    end: f32,
    color: gpui::Rgba,
) -> String {
    let x = width * center[0];
    let y = height * center[1];
    let radius = (x.max(width - x).powi(2) + y.max(height - y).powi(2)).sqrt() * end;
    format!(
        r#"<radialGradient id="{id}" gradientUnits="userSpaceOnUse" color-interpolation="sRGB" cx="{x}" cy="{y}" r="{radius}">{}{}</radialGradient>"#,
        color_stop(color, 1., 0.),
        color_stop(color, 0., 1.)
    )
}

fn accent_svg(
    light: bool,
    width: f32,
    height: f32,
    scale: f32,
    accent: gpui::Rgba,
    highlight: gpui::Rgba,
) -> String {
    let (a, h) = if light {
        ([0.22, 0.24], [0.72, 0.34])
    } else {
        ([0.18, 0.26], [0.88, 0.20])
    };
    let accent = gpui::Rgba {
        a: if light { 0.28 } else { 0.22 },
        ..accent
    };
    let highlight = if light {
        gpui::Rgba {
            r: 1.,
            g: 1.,
            b: 1.,
            a: 0.08,
        }
    } else {
        highlight
    };
    let mut defs = radial(
        "accent",
        width,
        height,
        a,
        if light { 0.38 } else { 0.42 },
        accent,
    );
    defs.push_str(&radial(
        "highlight",
        width,
        height,
        h,
        if light { 0.30 } else { 0.26 },
        highlight,
    ));
    if light {
        let shade: gpui::Rgba = rgb(0x060a12).into();
        defs.push_str(&format!(r#"<linearGradient id="shade" x1="0" y1="0" x2="0" y2="1" color-interpolation="sRGB">{}{}{}</linearGradient>"#,
            color_stop(shade,0.,0.),color_stop(shade,0.38,0.68),color_stop(shade,0.72,1.)));
    }
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="0 0 {width} {height}"><defs>{defs}</defs><g opacity="0.06"><rect width="100%" height="100%" fill="url(#highlight)"/><rect width="100%" height="100%" fill="url(#accent)"/>{}</g></svg>"##,
        (width * scale).ceil(),
        (height * scale).ceil(),
        if light {
            r##"<rect width="100%" height="100%" fill="url(#shade)"/>"##
        } else {
            ""
        }
    )
}

pub(super) fn render(
    light: bool,
    accent: u32,
    cache: &mut AccentCache,
    window: &Window,
    cx: &mut Context<PlayingMusicView>,
) -> Div {
    let mode = cx
        .try_global::<twilight_ui::audit::NativeUiAudit>()
        .and_then(|audit| audit.values.get("playing-fluid-diagnostic-layers"))
        .map(String::as_str)
        .unwrap_or("complete");
    let scrim_on = mode != "canvas";
    let accent_on = mode == "complete";
    let theme = twilight_ui::ActiveThemeState::try_global(cx).map(|t| t.playback_theme());
    let page_color = theme
        .map(|theme| {
            let page =
                theme.resolved_page_background(Some(twilight_theme::AppBackgroundPage::Player));
            if light {
                page.background.light
            } else {
                page.background.dark
            }
        })
        .unwrap_or_else(|| {
            if light {
                "#f4f4f7".into()
            } else {
                "#17181a".into()
            }
        });
    let page_ink =
        twilight_ui::parse_css_color(&page_color).unwrap_or_else(|| rgb(0xf4f4f7).into());
    let color: gpui::Rgba = if light {
        page_ink.into()
    } else {
        rgb(0x05070c).into()
    };
    let rgb = format!("{}, {}, {}", color.r * 255., color.g * 255., color.b * 255.);
    let alphas = if light {
        [0.12, 0.04, 0.18]
    } else {
        [0.22, 0.11, 0.28]
    };
    let fallback = format!(
        "linear-gradient(180deg, rgba({rgb}, {}) 0%, rgba({rgb}, {}) 46%, rgba({rgb}, {}) 100%)",
        alphas[0], alphas[1], alphas[2]
    );
    let custom_scrim = theme
        .and_then(|t| t.runtime.css_variables.get("--te-playback-fluid-scrim"))
        .filter(|v| !v.trim().is_empty())
        .cloned();
    let scrim = custom_scrim.clone().unwrap_or(fallback);
    let highlight: gpui::Rgba = theme
        .map_or_else(
            || Hsla::white().opacity(0.12),
            |t| t.tokens.color("playback.backdrop.highlight"),
        )
        .into();
    let size = window.viewport_size();
    let width = size.width.as_f32();
    let height = size.height.as_f32();
    let mut layer = div().absolute().inset_0().size_full();
    if scrim_on {
        if custom_scrim.is_none() {
            // All three stops share RGB, so two adjacent GPU gradients preserve
            // CSS premultiplied interpolation without an asynchronous image load.
            layer = layer.child(default_scrim(color, alphas));
        } else if let Some(surface) = twilight_ui::css_background(&scrim, window, cx) {
            layer = layer.child(div().absolute().inset_0().child(surface));
        }
    }
    if accent_on {
        let source = accent_svg(
            light,
            width,
            height,
            window.scale_factor(),
            rgb_color(accent),
            highlight,
        );
        // Cache the actual raster, not a pending asset handle. A paused stage may
        // otherwise reach its first settled frame before an async SVG is ready.
        // The complete source includes viewport, scale, tone, accent and highlight.
        let raster = window.scale_factor() * ACCENT_RASTER_SCALE;
        let image = cache.image(
            source,
            (width * raster).ceil() as i32,
            (height * raster).ceil() as i32,
            cx,
        );
        layer = layer.child(
            gpui::img(image)
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ObjectFit::Fill),
        );
    }
    if cx
        .try_global::<twilight_ui::audit::NativeUiAudit>()
        .is_some()
    {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("playing-fluid-overlay".into(),serde_json::json!({
            "light":light,"pageColor":page_color,"scrim":scrim,"scrimVisible":scrim_on,"accentVisible":accent_on,
            "accentColor":format!("#{accent:06x}"),"accentOpacity":0.06,"viewport":[width,height]
            ,"accentReady":!accent_on || cache.image.is_some(),"accentImageId":cache.image.as_ref().map(|image|image.id.0),
            "scrimPainter":if custom_scrim.is_some(){"custom-css"}else{"immediate-three-stop"}
        }).to_string());
    }
    layer
}

fn rgb_color(value: u32) -> gpui::Rgba {
    gpui::rgb(value).into()
}
