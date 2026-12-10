use super::*;
use gpui::{Corners, ImageSource, RenderOnce, canvas, point};
use twilight_theme::native_style::{ComputedStyle, Length};
use twilight_ui::native_style_scope::current;

#[derive(gpui::IntoElement)]
struct PlaceholderIcon;
impl RenderOnce for PlaceholderIcon {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let size = current(w, cx)
            .map(|scope| css::number(&scope.current_style(), "width", 96., w))
            .unwrap_or(96.);
        twilight_ui::ThemeIcon::new(twilight_theme::ThemeIconSlot::LibraryArtist)
            .size(px(size))
            .color(w.text_style().color)
    }
}

pub(super) fn placeholder(label: &str) -> AnyElement {
    css::surface(col().items_center().justify_center().h_full()
        .child(css::surface(div().size(px(96.)).child(PlaceholderIcon),
            "span", &["theme-icon"]))
        .child(css::text("span", &[], label.to_owned())), "div", &["artist-portrait-placeholder"])
        .resolve_style(|d, style, w, cx| {
            let d = twilight_pages::local_pages::artist_style::native_box(d, style, w);
            let radius = current(w, cx).and_then(|s| s.ancestor_style("artist-portrait"))
                .map(|s| css::number(&s, "border-top-left-radius", 16., w)).unwrap_or(16.);
            d.rounded(px(radius))
        }).into_any_element()
}

fn length(style: &ComputedStyle, property: &str, parent: f32, viewport: [f32; 2]) -> Option<f32> {
    match Length::parse(style.properties.get(property)?)? {
        Length::Px(v) => Some(v), Length::Percent(v) => Some(parent * v / 100.),
        Length::Em(v) => Some(v * style.font_px), Length::Rem(v) => Some(v * style.root_font_px),
        Length::Vw(v) => Some(v * viewport[0] / 100.), Length::Vh(v) => Some(v * viewport[1] / 100.),
        _ => None,
    }
}

fn replaced_size(style: &ComputedStyle, parent: [f32; 2], intrinsic: [f32; 2], viewport: [f32; 2]) -> [f32; 2] {
    let width = length(style, "width", parent[0], viewport);
    let height = length(style, "height", parent[1], viewport);
    let ratio = intrinsic[0] / intrinsic[1].max(1.);
    let mut size = match (width, height) {
        (Some(w), Some(h)) => [w, h], (Some(w), None) => [w, w / ratio],
        (None, Some(h)) => [h * ratio, h], (None, None) => intrinsic,
    };
    let max = [length(style, "max-width", parent[0], viewport).unwrap_or(f32::INFINITY),
        length(style, "max-height", parent[1], viewport).unwrap_or(f32::INFINITY)];
    if width.is_none() || height.is_none() {
        let scale = (max[0] / size[0].max(1.)).min(max[1] / size[1].max(1.)).min(1.);
        size = [size[0] * scale, size[1] * scale];
    } else { size = [size[0].min(max[0]), size[1].min(max[1])]; }
    size
}

fn position(value: &str, free: f32) -> f32 {
    match value {
        "left" | "top" => 0., "right" | "bottom" => free, "center" => free / 2.,
        v => match Length::parse(v) { Some(Length::Percent(n)) => free * n / 100.,
            Some(Length::Px(n)) => n, _ => free / 2. },
    }
}

/// The original image is an intrinsically sized, centered replaced element.
/// Round the actual photo, not the letterbox around a full-size contain sprite.
#[derive(gpui::IntoElement)]
pub(super) struct PortraitImage { pub source: ImageSource }
impl RenderOnce for PortraitImage {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let source = self.source;
        if matches!(source.use_data(None, w, cx), Some(Err(_))) {
            return placeholder("人物照片暂不可用");
        }
        css::surface(div().absolute().inset_0().size_full().child(canvas(
            move |_, w, cx| {
                let style = current(w, cx).map(|c| c.current_style());
                let radius = |property| style.as_ref().map(|s| css::number(s, property, 16., w)).unwrap_or(16.);
                let radii = Corners {
                    top_left: px(radius("border-top-left-radius")), top_right: px(radius("border-top-right-radius")),
                    bottom_left: px(radius("border-bottom-left-radius")), bottom_right: px(radius("border-bottom-right-radius")),
                };
                (source.use_data(None, w, cx), radii, style)
            },
            move |bounds, (data, radii, style), w, cx| {
                if let Some(Ok(data)) = data && data.frame_count() > 0 {
                    let dimensions = data.size(0);
                    let intrinsic = [u32::from(dimensions.width) as f32, u32::from(dimensions.height) as f32];
                    let style = style.unwrap_or_default();
                    let viewport = [w.viewport_size().width.as_f32(), w.viewport_size().height.as_f32()];
                    let size = replaced_size(&style, [bounds.size.width.as_f32(), bounds.size.height.as_f32()], intrinsic, viewport);
                    let box_bounds = gpui::Bounds::new(
                        point(bounds.origin.x + (bounds.size.width - px(size[0])) / 2., bounds.origin.y + (bounds.size.height - px(size[1])) / 2.),
                        gpui::size(px(size[0]), px(size[1])));
                    let fit = match style.properties.get("object-fit").map(String::as_str) {
                        Some("cover") => ObjectFit::Cover, Some("fill") => ObjectFit::Fill,
                        Some("none") => ObjectFit::None, Some("scale-down") => ObjectFit::ScaleDown, _ => ObjectFit::Contain,
                    };
                    let mut image = fit.get_bounds(box_bounds, dimensions);
                    let values: Vec<_> = style.properties.get("object-position").map(String::as_str).unwrap_or("center center").split_whitespace().collect();
                    let (x, y) = match values.as_slice() {
                        [v] if matches!(*v, "top" | "bottom") => ("center", *v), [v] => (*v, "center"),
                        [y, x, ..] if matches!(*y, "top" | "bottom") => (*x, *y),
                        [x, y, ..] => (*x, *y), _ => ("center", "center"),
                    };
                    image.origin = point(box_bounds.origin.x + px(position(x, (box_bounds.size.width - image.size.width).as_f32())),
                        box_bounds.origin.y + px(position(y, (box_bounds.size.height - image.size.height).as_f32())));
                    twilight_ui::audit::record("artist-photo-box".into(), vec![box_bounds], cx);
                    twilight_ui::audit::record("artist-photo-footprint".into(), vec![image], cx);
                    let _ = w.paint_image_subpixel(box_bounds, image, radii, data, 0, false);
                }
            },
        ).size_full()), "img", &[]).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_auto_photo_does_not_enlarge_small_bitmaps_and_keeps_aspect() {
        let mut style = ComputedStyle::default();
        for p in ["max-width", "max-height"] { style.properties.insert(p.into(), "100%".into()); }
        assert_eq!(replaced_size(&style, [420., 340.], [256., 192.], [1200., 800.]), [256., 192.]);
        assert_eq!(replaced_size(&style, [420., 340.], [600., 800.], [1200., 800.]), [255., 340.]);
        style.properties.insert("width".into(), "100%".into());
        style.properties.insert("height".into(), "100%".into());
        assert_eq!(replaced_size(&style, [420., 340.], [600., 800.], [1200., 800.]), [420., 340.]);
        assert_eq!(position("25%", -200.), -50.);
        assert_eq!(position("bottom", 120.), 120.);
    }
}
