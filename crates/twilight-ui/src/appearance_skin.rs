//! Native rendering of AppearanceLayersRuntime's UV frame, fit and placement contract.
use crate::{ActiveThemeState, ResolvedAppearanceLayer};
use gpui::{prelude::*, *};
use std::sync::Arc;
use twilight_theme::{AppearanceLayerScope, LayerPlacement, SkinFitMode};

#[derive(Default)]
struct Capture {
    window: Option<WindowId>,
    pending: Vec<String>,
}
impl Global for Capture {}

/// Assets requested while drawing a cached preview must finish before its
/// planes are published; their ordinary view notification only redraws source.
#[derive(Default)]
pub struct PendingSkins(Vec<String>);
impl PendingSkins {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn ready(&self, cx: &mut App) -> bool {
        self.0
            .iter()
            .all(|source| cx.fetch_asset::<SkinAsset>(source).is_some())
    }
}
pub fn begin_capture(window: WindowId, cx: &mut App) {
    cx.set_global(Capture {
        window: Some(window),
        ..Default::default()
    });
}
pub fn end_capture(cx: &mut App) -> PendingSkins {
    cx.update_global::<Capture, _>(|capture, _| {
        capture.window = None;
        PendingSkins(std::mem::take(&mut capture.pending))
    })
}

enum SkinAsset {}
impl Asset for SkinAsset {
    type Source = String;
    type Output = Result<Arc<RenderImage>, String>;
    fn load(
        source: String,
        cx: &mut App,
    ) -> impl std::future::Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        let locale = crate::ActiveLocaleState::current(cx);
        async move {
            let image = if let Some((format, bytes)) = crate::decode_data_uri_asset(&source) {
                Image::from_bytes(format, bytes)
            } else {
                let bytes = std::fs::read(&source).map_err(|error| error.to_string())?;
                let format = match image::guess_format(&bytes).map_err(|error| error.to_string())? {
                    image::ImageFormat::Png => ImageFormat::Png,
                    image::ImageFormat::Jpeg => ImageFormat::Jpeg,
                    image::ImageFormat::WebP => ImageFormat::Webp,
                    _ => {
                        return Err(crate::l(
                            locale,
                            "不支持的皮肤图片格式",
                            "Unsupported skin image format",
                        )
                        .into());
                    }
                };
                Image::from_bytes(format, bytes)
            };
            image
                .to_image_data(renderer)
                .map_err(|error| error.to_string())
        }
    }
}

/// Maps the image's inner UV rectangle onto the component, preserving any decorative overflow.
pub fn skin_image_rect(
    target: [f32; 2],
    image: [f32; 2],
    layer: &ResolvedAppearanceLayer,
) -> [f32; 4] {
    let [width, height] = target;
    let uv_w = 1. - (layer.skin_frame.left + layer.skin_frame.right) as f32 / 100.;
    let uv_h = 1. - (layer.skin_frame.top + layer.skin_frame.bottom) as f32 / 100.;
    let mut image_w = width / uv_w;
    let mut image_h = height / uv_h;
    if layer.skin_fit != SkinFitMode::Fill {
        let ratios = [width / (image[0] * uv_w), height / (image[1] * uv_h)];
        let fit = if layer.skin_fit == SkinFitMode::Contain {
            ratios[0].min(ratios[1])
        } else {
            ratios[0].max(ratios[1])
        };
        image_w = image[0] * fit;
        image_h = image[1] * fit;
    }
    image_w *= layer.skin_scale;
    image_h *= layer.skin_scale;
    [
        width * (0.5 + layer.skin_offset_x / 100.)
            - image_w * (layer.skin_frame.left as f32 / 100. + uv_w / 2.),
        height * (0.5 + layer.skin_offset_y / 100.)
            - image_h * (layer.skin_frame.top as f32 / 100. + uv_h / 2.),
        image_w,
        image_h,
    ]
}

#[derive(IntoElement)]
pub struct AppearanceSkin {
    scope: AppearanceLayerScope,
    layer: Option<ResolvedAppearanceLayer>,
    outside_only: bool,
}
impl AppearanceSkin {
    pub fn new(scope: AppearanceLayerScope) -> Self {
        Self {
            scope,
            layer: None,
            outside_only: false,
        }
    }
    pub fn layer(mut self, layer: ResolvedAppearanceLayer) -> Self {
        self.layer = Some(layer);
        self
    }
    pub fn outside_only(mut self) -> Self {
        self.outside_only = true;
        self
    }
}
impl RenderOnce for AppearanceSkin {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let layer = self.layer.or_else(|| {
            ActiveThemeState::for_window(window, cx).map(|theme| theme.layer_for(self.scope))
        });
        let Some(layer) = layer.filter(|layer| {
            layer.skin_enabled
                && (!self.outside_only || layer.skin_placement == LayerPlacement::Outside)
        }) else {
            return div().into_any_element();
        };
        let source = layer.skin_image.to_string();
        let image = match window.use_asset::<SkinAsset>(&source, cx) {
            Some(Ok(image)) => image,
            None => {
                if cx.try_global::<Capture>().is_some() {
                    let capture = cx.global_mut::<Capture>();
                    if capture.window == Some(window.window_handle().window_id())
                        && !capture.pending.contains(&source)
                    {
                        capture.pending.push(source);
                    }
                }
                return div().into_any_element();
            }
            Some(Err(_)) => return div().into_any_element(),
        };
        let dimensions = image.size(0);
        let natural = [dimensions.width.0 as f32, dimensions.height.0 as f32];
        let opacity = layer.skin_opacity;
        let outside_only = self.outside_only;
        div()
            .absolute()
            .inset_0()
            .opacity(opacity)
            .child(
                canvas(
                    |bounds, _, _| bounds,
                    move |target, _, window, _| {
                        let [x, y, width, height] = skin_image_rect(
                            [target.size.width.as_f32(), target.size.height.as_f32()],
                            natural,
                            &layer,
                        );
                        let image_bounds = Bounds::new(
                            point(target.origin.x + px(x), target.origin.y + px(y)),
                            size(px(width), px(height)),
                        );
                        let paint = |bounds, window: &mut Window| {
                            let _ = window.paint_image(
                                bounds,
                                image_bounds,
                                Corners::default(),
                                image.clone(),
                                0,
                                false,
                            );
                        };
                        if outside_only {
                            // The source overflow portal cuts a hole over the native component.
                            let outer = image_bounds;
                            let left = outer.left();
                            let top = outer.top();
                            let right = outer.right();
                            let bottom = outer.bottom();
                            for rect in [
                                Bounds::from_corners(
                                    point(left, top),
                                    point(right, target.top().max(top)),
                                ),
                                Bounds::from_corners(
                                    point(left, target.bottom().min(bottom)),
                                    point(right, bottom),
                                ),
                                Bounds::from_corners(
                                    point(left, target.top().max(top)),
                                    point(target.left().max(left), target.bottom().min(bottom)),
                                ),
                                Bounds::from_corners(
                                    point(target.right().min(right), target.top().max(top)),
                                    point(right, target.bottom().min(bottom)),
                                ),
                            ] {
                                paint(rect, window);
                            }
                        } else {
                            paint(target, window);
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{ActiveThemeState, AppearanceLayerScope, SkinFitMode, skin_image_rect};
    #[test]
    fn frame_uv_fit_scale_and_offset_match_source() {
        let mut theme = ActiveThemeState::default();
        let scope = theme
            .appearance_layers
            .scopes
            .entry(AppearanceLayerScope::InnerPanel)
            .or_default();
        scope.dark.skin.frame = twilight_theme::SkinFrameInsets {
            top: 10.,
            right: 20.,
            bottom: 10.,
            left: 20.,
        };
        let mut layer = theme.layer_for(AppearanceLayerScope::InnerPanel);
        layer.skin_fit = SkinFitMode::Fill;
        let r = skin_image_rect([300., 200.], [400., 400.], &layer);
        assert!((r[0] + 100.).abs() < 0.001);
        assert!((r[1] + 25.).abs() < 0.001);
        assert!((r[2] - 500.).abs() < 0.001);
        assert!((r[3] - 250.).abs() < 0.001);
        layer.skin_fit = SkinFitMode::Contain;
        layer.skin_scale = 2.;
        layer.skin_offset_x = 10.;
        let r = skin_image_rect([300., 200.], [400., 400.], &layer);
        assert!((r[0] + 70.).abs() < 0.001);
        assert!((r[1] + 150.).abs() < 0.001);
        assert!((r[2] - 500.).abs() < 0.001);
        assert!((r[3] - 500.).abs() < 0.001);
    }
}
