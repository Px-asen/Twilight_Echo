use crate::{
    App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId, ObjectFit,
    Pixels, Style, StyleRefinement, Styled, Window,
};
#[cfg(target_os = "windows")]
use crate::{CustomGpuSurface, SurfaceNv12Frame, SurfaceRgbaFrame, WindowsSurfaceSource};
#[cfg(any(target_os = "macos", target_os = "ios"))]
use objc2_core_foundation::CFRetained;
#[cfg(any(target_os = "macos", target_os = "ios"))]
use objc2_core_video::{CVPixelBuffer, CVPixelBufferGetHeight, CVPixelBufferGetWidth};
use refineable::Refineable;
#[cfg(target_os = "windows")]
use std::sync::Arc;

/// A source of a surface's content.
#[derive(Clone, Debug)]
pub enum SurfaceSource {
    /// A CoreVideo image buffer
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    Surface(CFRetained<CVPixelBuffer>),
    /// An empty/no-op surface on Windows.
    #[cfg(target_os = "windows")]
    Empty,
    /// An uploaded `RGBA8`/`BGRA8` frame rendered with corner-radius clipping.
    #[cfg(target_os = "windows")]
    RgbaFrame(SurfaceRgbaFrame),
    /// An uploaded dual-plane `NV12` video frame converted and clipped on the GPU.
    #[cfg(target_os = "windows")]
    Nv12Frame(SurfaceNv12Frame),
    /// A custom DX11 multi-pass / shader surface hook executed in scene order.
    #[cfg(target_os = "windows")]
    Custom(Arc<dyn CustomGpuSurface>),
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
impl PartialEq for SurfaceSource {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Surface(a), Self::Surface(b)) => a == b,
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
impl Eq for SurfaceSource {}

#[cfg(any(target_os = "macos", target_os = "ios"))]
impl From<CFRetained<CVPixelBuffer>> for SurfaceSource {
    fn from(value: CFRetained<CVPixelBuffer>) -> Self {
        SurfaceSource::Surface(value)
    }
}

#[cfg(target_os = "windows")]
impl From<SurfaceRgbaFrame> for SurfaceSource {
    fn from(value: SurfaceRgbaFrame) -> Self {
        SurfaceSource::RgbaFrame(value)
    }
}

#[cfg(target_os = "windows")]
impl From<SurfaceNv12Frame> for SurfaceSource {
    fn from(value: SurfaceNv12Frame) -> Self {
        SurfaceSource::Nv12Frame(value)
    }
}

#[cfg(target_os = "windows")]
impl From<Arc<dyn CustomGpuSurface>> for SurfaceSource {
    fn from(value: Arc<dyn CustomGpuSurface>) -> Self {
        SurfaceSource::Custom(value)
    }
}

#[cfg(target_os = "windows")]
impl From<WindowsSurfaceSource> for SurfaceSource {
    fn from(value: WindowsSurfaceSource) -> Self {
        match value {
            WindowsSurfaceSource::Empty => SurfaceSource::Empty,
            WindowsSurfaceSource::RgbaFrame(frame) => SurfaceSource::RgbaFrame(frame),
            WindowsSurfaceSource::Nv12Frame(frame) => SurfaceSource::Nv12Frame(frame),
            WindowsSurfaceSource::Custom(surface) => SurfaceSource::Custom(surface),
        }
    }
}

/// A surface element.
pub struct Surface {
    source: SurfaceSource,
    object_fit: ObjectFit,
    style: StyleRefinement,
}

/// Create a new surface element.
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows"))]
pub fn surface(source: impl Into<SurfaceSource>) -> Surface {
    Surface {
        source: source.into(),
        object_fit: ObjectFit::Contain,
        style: Default::default(),
    }
}

impl Surface {
    /// Set the object fit for the image.
    pub fn object_fit(mut self, object_fit: ObjectFit) -> Self {
        self.object_fit = object_fit;
        self
    }
}

impl Element for Surface {
    type RequestLayoutState = Style;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.refine(&self.style);
        let layout_id = window.request_layout(style.clone(), [], cx);
        (layout_id, style)
    }

    fn prepaint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        #[cfg_attr(
            not(any(target_os = "macos", target_os = "ios", target_os = "windows")),
            allow(unused_variables)
        )]
        bounds: Bounds<Pixels>,
        #[cfg_attr(not(target_os = "windows"), allow(unused_variables))]
        style: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        #[cfg_attr(
            not(any(target_os = "macos", target_os = "ios", target_os = "windows")),
            allow(unused_variables)
        )]
        window: &mut Window,
        _: &mut App,
    ) {
        match &self.source {
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            SurfaceSource::Surface(surface) => {
                let size = crate::size(
                    CVPixelBufferGetWidth(surface).into(),
                    CVPixelBufferGetHeight(surface).into(),
                );
                let new_bounds = self.object_fit.get_bounds(bounds, size);
                // TODO: Add support for corner_radii
                window.paint_surface(new_bounds, surface.clone());
            }
            #[cfg(target_os = "windows")]
            SurfaceSource::Empty => {}
            #[cfg(target_os = "windows")]
            SurfaceSource::RgbaFrame(frame) => {
                let Some((draw_bounds, uv_origin, uv_size)) = fit_frame_bounds(
                    bounds,
                    &self.object_fit,
                    frame.width,
                    frame.height,
                    frame.uv_origin,
                    frame.uv_size,
                ) else {
                    return;
                };
                let corner_radii = style.corner_radii.to_pixels(window.rem_size());
                let mut fitted = frame.clone();
                fitted.uv_origin = uv_origin;
                fitted.uv_size = uv_size;
                window.paint_surface_with_corners(
                    draw_bounds,
                    corner_radii,
                    WindowsSurfaceSource::RgbaFrame(fitted),
                );
            }
            #[cfg(target_os = "windows")]
            SurfaceSource::Nv12Frame(frame) => {
                let Some((draw_bounds, uv_origin, uv_size)) = fit_frame_bounds(
                    bounds,
                    &self.object_fit,
                    frame.width,
                    frame.height,
                    frame.uv_origin,
                    frame.uv_size,
                ) else {
                    return;
                };
                let corner_radii = style.corner_radii.to_pixels(window.rem_size());
                let mut fitted = frame.clone();
                fitted.uv_origin = uv_origin;
                fitted.uv_size = uv_size;
                window.paint_surface_with_corners(
                    draw_bounds,
                    corner_radii,
                    WindowsSurfaceSource::Nv12Frame(fitted),
                );
            }
            #[cfg(target_os = "windows")]
            SurfaceSource::Custom(custom) => {
                let corner_radii = style.corner_radii.to_pixels(window.rem_size());
                window.paint_custom_surface(bounds, corner_radii, custom.clone());
            }
            #[allow(unreachable_patterns)]
            _ => {}
        }
    }
}

#[cfg(target_os = "windows")]
fn fit_frame_bounds(
    bounds: Bounds<Pixels>,
    object_fit: &ObjectFit,
    frame_width: u32,
    frame_height: u32,
    base_uv_origin: [f32; 2],
    base_uv_size: [f32; 2],
) -> Option<(Bounds<Pixels>, [f32; 2], [f32; 2])> {
    if frame_width == 0 || frame_height == 0 {
        return None;
    }
    let image_bounds = object_fit.get_bounds(
        bounds,
        crate::size(
            crate::DevicePixels(frame_width as i32),
            crate::DevicePixels(frame_height as i32),
        ),
    );
    let visible_bounds = bounds.intersect(&image_bounds);
    if visible_bounds.size.width <= Pixels::ZERO || visible_bounds.size.height <= Pixels::ZERO {
        return None;
    }
    if image_bounds.size.width <= Pixels::ZERO || image_bounds.size.height <= Pixels::ZERO {
        return None;
    }

    let rel_x0 = (visible_bounds.origin.x.0 - image_bounds.origin.x.0) / image_bounds.size.width.0;
    let rel_y0 = (visible_bounds.origin.y.0 - image_bounds.origin.y.0) / image_bounds.size.height.0;
    let rel_w = visible_bounds.size.width.0 / image_bounds.size.width.0;
    let rel_h = visible_bounds.size.height.0 / image_bounds.size.height.0;

    let uv_origin = [
        base_uv_origin[0] + rel_x0 * base_uv_size[0],
        base_uv_origin[1] + rel_y0 * base_uv_size[1],
    ];
    let uv_size = [rel_w * base_uv_size[0], rel_h * base_uv_size[1]];
    Some((visible_bounds, uv_origin, uv_size))
}

impl Styled for Surface {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}
