//! Cached native composition for Workshop images, gradients, masks and transforms.
use gpui::{prelude::*, *};
use std::sync::Arc;
type Source = (SharedString, u32);
#[derive(Default)]
struct Capture {
    window: Option<WindowId>,
    pending: Vec<Source>,
}
impl Global for Capture {}
#[derive(Default)]
pub struct PendingDecorations(Vec<Source>);
impl PendingDecorations {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn ready(&self, cx: &mut App) -> bool {
        self.0
            .iter()
            .all(|key| cx.fetch_asset::<DecorationAsset>(key).is_some())
    }
}
pub fn begin_capture(window: WindowId, cx: &mut App) {
    cx.set_global(Capture {
        window: Some(window),
        ..Default::default()
    });
}
pub fn end_capture(cx: &mut App) -> PendingDecorations {
    cx.update_global::<Capture, _>(|c, _| {
        c.window = None;
        PendingDecorations(std::mem::take(&mut c.pending))
    })
}
#[derive(Clone,Copy,PartialEq,Eq,Hash)]
enum VectorSlot { Workshop(WorkshopSurface), Generated(&'static str) }
#[derive(Default)]
struct Leases(std::collections::HashMap<(WindowId, VectorSlot), Source>);
impl Global for Leases {}
// The comparison camera draws six planes from the same window. A plane without a
// dashboard must not evict a dashboard SVG that another plane is waiting for.
fn retain_source(window: WindowId, surface: VectorSlot, source: &Source, cx: &mut App) {
    if cx.try_global::<Leases>().is_none() {
        cx.set_global(Leases::default());
        cx.on_window_closed(|cx, window| {
            cx.update_global::<Leases, _>(|leases, cx| {
                let retired: Vec<_> = leases
                    .0
                    .extract_if(|(id, _), _| *id == window)
                    .map(|(_, key)| key)
                    .collect();
                for key in retired {
                    if !leases.0.values().any(|v| v == &key) {
                        cx.remove_asset::<DecorationAsset>(&key);
                    }
                }
            });
        })
        .detach();
    }
    cx.update_global::<Leases, _>(|leases, cx| {
        let entry = (window, surface);
        if leases.0.get(&entry) == Some(source) {
            return;
        }
        if let Some(old) = leases.0.insert(entry, source.clone())
            && !leases.0.values().any(|v| v == &old)
        {
            cx.remove_asset::<DecorationAsset>(&old);
        }
    });
}
use twilight_theme::{
    WorkshopLayer, WorkshopLayerAttachment, WorkshopLayerFit, WorkshopLayerKind,
    WorkshopLayerStateCondition, WorkshopSurface,
};

#[derive(Clone, Copy, Default)]
pub struct WorkshopSurfaceState {
    pub empty: bool,
    pub loading: bool,
    pub done: bool,
    pub listening: bool,
}
impl WorkshopSurfaceState {
    fn includes(self, condition: WorkshopLayerStateCondition) -> bool {
        match condition {
            WorkshopLayerStateCondition::Always => true,
            WorkshopLayerStateCondition::Empty => self.empty,
            WorkshopLayerStateCondition::Loading => self.loading,
            WorkshopLayerStateCondition::Done => self.done,
            WorkshopLayerStateCondition::Listening => self.listening,
        }
    }
}

enum DecorationAsset {}
impl Asset for DecorationAsset {
    type Source = Source;
    type Output = Result<Arc<RenderImage>, String>;
    fn load(
        (source, scale): Self::Source,
        cx: &mut App,
    ) -> impl std::future::Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        async move {
            renderer
                .render_single_frame(source.as_bytes(), scale as f32 / 1000.)
                .map_err(|error| error.to_string())
        }
    }
}

// Normal views and the preview camera share decoded generated vectors. A
// cold capture waits for the same texture that will actually be painted.
fn vector_asset(slot:VectorSlot,source:Source,window:&mut Window,cx:&mut App)->Option<Result<Arc<RenderImage>,String>>{
    retain_source(window.window_handle().window_id(),slot,&source,cx);
    let asset=window.use_asset::<DecorationAsset>(&source,cx);
    if asset.is_none() && cx.try_global::<Capture>().is_some_and(|c|c.window==Some(window.window_handle().window_id())){
        cx.update_global::<Capture,_>(|c,_|if !c.pending.contains(&source){c.pending.push(source)});
    }
    asset
}
#[derive(IntoElement)]
pub struct GeneratedSvg(pub &'static str,pub SharedString);
impl RenderOnce for GeneratedSvg{
    fn render(self,w:&mut Window,cx:&mut App)->impl IntoElement{
        match vector_asset(VectorSlot::Generated(self.0),(self.1,1000),w,cx){
            Some(Ok(image))=>img(image).size_full().into_any_element(),
            Some(Err(e))=>{tracing::warn!("generated image: {e}");div().size_full().into_any_element()},
            None=>div().size_full().into_any_element(),
        }
    }
}

/// These source scroll hosts reserve ten logical pixels for their scrollbar.
pub fn host_width(surface: WorkshopSurface, width: f32) -> f32 {
    if matches!(surface, WorkshopSurface::LocalHome | WorkshopSurface::StreamingHome | WorkshopSurface::StreamingLibrary) {
        (width - 10.).max(1.)
    } else {
        width
    }
}
#[derive(IntoElement)]
pub struct WorkshopDecoration {
    pub surface: WorkshopSurface,
    pub width: f32,
    pub height: f32,
    pub scroll_y: f32,
    pub state: WorkshopSurfaceState,
    left: f32,
    top: f32,
    owner_width: f32,
    owner_height: f32,
}
impl WorkshopDecoration {
    pub fn new(surface: WorkshopSurface, width: f32, height: f32) -> Self {
        Self {
            surface,
            width: host_width(surface, width),
            height,
            scroll_y: 0.,
            state: Default::default(),
            left: 0.,
            top: 0.,
            owner_width: host_width(surface, width),
            owner_height: height,
        }
    }

    /// The isolated Electron specimens retain their page CSS. A grid child in
    /// SongList starts at its padded grid origin; Settings keeps its 40px inset.
    /// The owning element's size remains separate because drag percentages use it.
    pub fn preview_page(surface: WorkshopSurface, width: f32, height: f32, viewport_width: f32) -> Self {
        let mut result = Self::new(surface, width, height);
        match surface {
            WorkshopSurface::LocalLibrary => {
                result.left = (viewport_width * 0.044).min(48.);
                result.top = 68.;
                result.width = (width - result.left - 10.).max(1.);
                result.height = (height - result.top).max(1.);
                result.owner_width = width;
            }
            WorkshopSurface::Settings => {
                result.top = 40.;
                result.width = (width - 10.).max(1.);
                result.owner_width = result.width;
            }
            _ => {}
        }
        result
    }
}
impl RenderOnce for WorkshopDecoration {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Some(theme) = crate::ActiveThemeState::for_window(window, cx) else {
            return div().into_any_element();
        };
        let theme = if self.surface == WorkshopSurface::Player { theme.playback_theme() } else { theme };
        let layers = theme.workshop_layers_for(self.surface);
        let Some(runtime) = theme.workshop_runtime.as_ref() else {
            return div().into_any_element();
        };
        if layers.is_empty() {
            return div().into_any_element();
        }
        let source = decoration_svg(
            layers,
            self.width,
            self.height,
            self.scroll_y,
            self.state,
            |id| runtime.asset_data.get(id).map(String::as_str),
        );
        let source = (
            SharedString::from(source),
            (window.scale_factor() * 1000.).round() as u32,
        );
        let asset = vector_asset(VectorSlot::Workshop(self.surface), source, window, cx);
        let image = match asset {
            Some(Ok(image)) => image,
            Some(Err(error)) => {
                tracing::warn!("Workshop SVG: {error}");
                return div().into_any_element();
            }
            None => return div().into_any_element(),
        };
        let host_key = format!("workshop-decoration-host-{}", self.surface.as_str());
        let owner_key = format!("workshop-decoration-owner-{}", self.surface.as_str());
        let owner = [self.owner_width, self.owner_height];
        canvas(
            move |bounds, _, cx| {
                crate::audit::record(host_key, vec![bounds], cx);
                crate::audit::record(owner_key, vec![Bounds::new(bounds.origin, size(px(owner[0]), px(owner[1])))], cx);
            },
            move |bounds, _, window, _| {
                if let Err(error) =
                    window.paint_image(bounds, bounds, Corners::default(), image, 0, false)
                {
                    tracing::warn!("Workshop texture: {error}");
                }
            },
        )
        .absolute()
        .top(px(self.top))
        .left(px(self.left))
        .w(px(self.width))
        .h(px(self.height))
        .into_any_element()
    }
}

fn xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn decoration_svg<'a>(
    layers: &[WorkshopLayer],
    width: f32,
    height: f32,
    scroll_y: f32,
    state: WorkshopSurfaceState,
    asset: impl Fn(&str) -> Option<&'a str>,
) -> String {
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{width}" height="{height}" viewBox="0 0 {width} {height}">"#
    );
    for (i, layer) in layers
        .iter()
        .enumerate()
        .filter(|(_, layer)| layer.visible && state.includes(layer.condition))
    {
        let w = width as f64 * layer.width / 100.;
        let h = height as f64 * layer.height / 100.;
        let x = width as f64 * layer.x / 100.;
        let y = height as f64 * layer.y / 100.
            - if layer.attachment == WorkshopLayerAttachment::Scroll {
                scroll_y as f64
            } else {
                0.
            };
        let angle = layer.angle.to_radians();
        let dx = angle.sin();
        let dy = -angle.cos();
        let length = w * dx.abs() + h * dy.abs();
        let (x1, y1, x2, y2) = (
            w / 2. - dx * length / 2.,
            h / 2. - dy * length / 2.,
            w / 2. + dx * length / 2.,
            h / 2. + dy * length / 2.,
        );
        let c = &layer.crop;
        let f = &layer.fade;
        svg.push_str(&format!(r##"<defs>
          <linearGradient id="g{i}" gradientUnits="userSpaceOnUse" x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}"><stop stop-color="{}"/><stop offset="1" stop-color="{}"/></linearGradient>
          <linearGradient id="fx{i}"><stop stop-color="white" stop-opacity="{}"/><stop offset="{}%" stop-color="white"/><stop offset="{}%" stop-color="white"/><stop offset="1" stop-color="white" stop-opacity="{}"/></linearGradient>
          <linearGradient id="fy{i}" x1="0" y1="0" x2="0" y2="1"><stop stop-color="white" stop-opacity="{}"/><stop offset="{}%" stop-color="white"/><stop offset="{}%" stop-color="white"/><stop offset="1" stop-color="white" stop-opacity="{}"/></linearGradient>
          <mask id="mx{i}" maskUnits="userSpaceOnUse" x="0" y="0" width="{w}" height="{h}"><rect width="{w}" height="{h}" fill="url(#fx{i})"/></mask>
          <mask id="my{i}" maskUnits="userSpaceOnUse" x="0" y="0" width="{w}" height="{h}"><rect width="{w}" height="{h}" fill="url(#fy{i})"/></mask>
          <clipPath id="crop{i}"><rect x="{}" y="{}" width="{}" height="{}"/></clipPath>
          <filter id="blur{i}" x="-100%" y="-100%" width="300%" height="300%"><feGaussianBlur stdDeviation="{}"/></filter></defs>"##,
          xml(&layer.color_start),xml(&layer.color_end),if f.left==0. {1}else{0},f.left,100.-f.right,if f.right==0. {1}else{0},
          if f.top==0. {1}else{0},f.top,100.-f.bottom,if f.bottom==0. {1}else{0},
          w*c.left/100.,h*c.top/100.,w*(1.-(c.left+c.right)/100.),h*(1.-(c.top+c.bottom)/100.),layer.blur));
        let clip = if c.left + c.top + c.right + c.bottom > 0. {
            format!(r#" clip-path="url(#crop{i})""#)
        } else {
            String::new()
        };
        let horizontal = if f.left + f.right > 0. {
            format!(r#" mask="url(#mx{i})""#)
        } else {
            String::new()
        };
        let vertical = if f.top + f.bottom > 0. {
            format!(r#" mask="url(#my{i})""#)
        } else {
            String::new()
        };
        let blur = if layer.blur > 0. {
            format!(r#" filter="url(#blur{i})""#)
        } else {
            String::new()
        };
        svg.push_str(&format!(r#"<g transform="translate({x} {y}) scale({}) rotate({}) translate({} {})" opacity="{}"><g{clip}><g{horizontal}><g{vertical}><g{blur}>"#,layer.scale,layer.rotation,-w/2.,-h/2.,layer.opacity));
        match layer.kind {
            WorkshopLayerKind::Gradient => svg.push_str(&format!(
                r#"<rect width="{w}" height="{h}" fill="url(#g{i})"/>"#
            )),
            WorkshopLayerKind::Image => {
                if let Some(source) = layer.asset_id.as_deref().and_then(&asset) {
                    let fit = if layer.fit == WorkshopLayerFit::Cover {
                        "slice"
                    } else {
                        "meet"
                    };
                    svg.push_str(&format!(r#"<svg width="{w}" height="{h}" overflow="hidden"><image width="{w}" height="{h}" xlink:href="{}" preserveAspectRatio="xMidYMid {fit}"/></svg>"#,xml(source)));
                }
            }
        }
        svg.push_str(&format!(
            r#"<rect width="{w}" height="{h}" fill="{}" opacity="{}"/></g></g></g></g></g>"#,
            xml(&layer.mask_color),
            layer.mask_opacity
        ));
    }
    svg.push_str("</svg>");
    svg
}

#[cfg(test)]
mod tests {
    use super::{
        WorkshopLayer, WorkshopLayerAttachment, WorkshopLayerKind, WorkshopLayerStateCondition,
        WorkshopSurfaceState, decoration_svg,
    };
    #[test]
    fn isolated_page_hosts_match_electron_measured_grid_and_settings_insets() {
        let list=super::WorkshopDecoration::preview_page(super::WorkshopSurface::LocalLibrary,1172.,756.,1180.);
        assert_eq!([list.left+4.,list.top,list.width,list.height],[52.,68.,1114.,688.]);
        assert_eq!([list.owner_width,list.owner_height],[1172.,756.]);
        let settings=super::WorkshopDecoration::preview_page(super::WorkshopSurface::Settings,1172.,712.,1180.);
        assert_eq!([settings.left+4.,settings.top+44.,settings.width,settings.height],[4.,84.,1162.,712.]);
    }
    #[test]
    fn geometry_conditions_scroll_and_mask_match_compiled_theme_contract() {
        let mut layer = WorkshopLayer::new("one", WorkshopLayerKind::Gradient);
        layer.width = 50.;
        layer.height = 40.;
        layer.scale = 1.5;
        layer.rotation = 30.;
        layer.attachment = WorkshopLayerAttachment::Scroll;
        layer.fade.left = 20.;
        layer.crop.right = 10.;
        layer.mask_opacity = 0.4;
        let svg = decoration_svg(
            &[layer.clone()],
            800.,
            600.,
            50.,
            Default::default(),
            |_| None,
        );
        assert!(svg.contains("translate(400 250) scale(1.5) rotate(30) translate(-200 -120)"));
        assert!(svg.contains("width=\"360\" height=\"240\""));
        assert!(svg.contains("offset=\"20%\""));
        assert!(svg.contains("opacity=\"0.4\""));
        layer.condition = WorkshopLayerStateCondition::Listening;
        assert!(
            !decoration_svg(&[layer.clone()], 800., 600., 0., Default::default(), |_| {
                None
            })
            .contains("<defs>")
        );
        assert!(
            decoration_svg(
                &[layer],
                800.,
                600.,
                0.,
                WorkshopSurfaceState {
                    listening: true,
                    ..Default::default()
                },
                |_| None
            )
            .contains("<defs>")
        );
    }
    #[test]
    fn embedded_image_keeps_its_aspect_and_layer_order() {
        // Two source pixels: red then blue. Contain letterboxes them in a square.
        const IMAGE: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAAEUlEQVR4AWP4z8Dwn4Hh/38AD/kD/dtv74kAAAAASUVORK5CYII=";
        let mut photo = WorkshopLayer::new("photo", WorkshopLayerKind::Image);
        photo.asset_id = Some("red-blue".into());
        photo.fit = super::WorkshopLayerFit::Contain;
        let mut gradient = WorkshopLayer::new("back", WorkshopLayerKind::Gradient);
        gradient.color_start = "#00ff00".into();
        gradient.color_end = "#00ff00".into();
        let svg = decoration_svg(
            &[gradient, photo],
            100.,
            100.,
            0.,
            Default::default(),
            |id| (id == "red-blue").then_some(IMAGE),
        );
        let raster = gpui::SvgRenderer::new(std::sync::Arc::new(()))
            .render_single_frame(svg.as_bytes(), 1.)
            .unwrap();
        let bytes = raster.as_bytes(0).unwrap();
        let w = raster.size(0).width.0 as usize;
        let h = raster.size(0).height.0 as usize;
        let pixel = |x: usize, y: usize| {
            let i = 4 * (y * h / 100 * w + x * w / 100);
            &bytes[i..i + 4]
        };
        assert_eq!(pixel(50, 10), &[0, 255, 0, 255]); // uncovered green backing
        assert!(pixel(10, 50)[2] > 240 && pixel(10, 50)[0] < 15);
        assert!(pixel(90, 50)[0] > 240 && pixel(90, 50)[2] < 15);
    }

    #[test]
    fn native_raster_paints_gradient_and_honors_crop_and_fade() {
        let mut layer = WorkshopLayer::new("pixel", WorkshopLayerKind::Gradient);
        layer.color_start = "#ed177d".into();
        layer.color_end = "#2224cc".into();
        layer.angle = 90.;
        layer.mask_color = "#16e0a4".into();
        layer.mask_opacity = 0.2;
        layer.crop.left = 5.;
        layer.fade.right = 14.;
        let svg = decoration_svg(&[layer], 200., 100., 0., Default::default(), |_| None);
        let image = gpui::SvgRenderer::new(std::sync::Arc::new(()))
            .render_single_frame(svg.as_bytes(), 1.)
            .unwrap();
        let size = image.size(0);
        let data = image.as_bytes(0).unwrap();
        let pixel = |x: f32, y: f32| {
            let idx = 4
                * ((size.width.0 as f32 * x) as usize
                    + (size.height.0 as f32 * y) as usize * size.width.0 as usize);
            &data[idx..idx + 4]
        };
        assert_eq!(pixel(0.01, 0.5)[3], 0);
        assert_eq!(pixel(0.3, 0.5)[3], 255);
        assert!(pixel(0.85, 0.5)[0] > pixel(0.3, 0.5)[0]);
        assert!(pixel(0.97, 0.5)[3] < pixel(0.88, 0.5)[3]);
    }
}
