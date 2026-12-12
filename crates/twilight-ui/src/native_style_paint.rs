//! Applies the native CSS computed patch after a component's ordinary theme styles.
//! This module is deliberately independent of Workshop editor/chrome code.
use gpui::{
    AbsoluteLength, DefiniteLength, Hsla, Length as GpuiLength, Rgba, Styled, px, relative,
};
use twilight_theme::native_style::{Color, Length, StylePatch};

#[derive(Clone, Copy)]
pub struct StyleMetrics {
    pub viewport: [f32; 2],
    pub font_px: f32,
    pub root_font_px: f32,
    pub current_color: Hsla,
}
impl StyleMetrics {
    pub(crate) fn with_patch_color(mut self, patch: &StylePatch) -> Self {
        if let Some(value) = patch.color {
            self.current_color = color(value, self.current_color);
        }
        self
    }
}

pub(crate) fn color(value: Color, current: Hsla) -> Hsla {
    match value {
        Color::Current => current,
        Color::Rgba([r, g, b, a]) => Rgba {
            r: r as f32 / 255.,
            g: g as f32 / 255.,
            b: b as f32 / 255.,
            a: a as f32 / 255.,
        }
        .into(),
    }
}
fn absolute(value: Length, metrics: StyleMetrics) -> Option<AbsoluteLength> {
    Some(match value {
        Length::Px(value) => px(value).into(),
        Length::Em(value) => px(value * metrics.font_px).into(),
        Length::Rem(value) => px(value * metrics.root_font_px).into(),
        Length::Vw(value) => px(value * metrics.viewport[0] / 100.).into(),
        Length::Vh(value) => px(value * metrics.viewport[1] / 100.).into(),
        _ => return None,
    })
}
pub(crate) fn definite(value: Length, metrics: StyleMetrics) -> Option<DefiniteLength> {
    match value {
        Length::Percent(value) => Some(relative(value / 100.)),
        _ => absolute(value, metrics).map(Into::into),
    }
}
fn length(value: Length, metrics: StyleMetrics) -> Option<GpuiLength> {
    if value == Length::Auto {
        Some(GpuiLength::Auto)
    } else {
        definite(value, metrics).map(Into::into)
    }
}

fn square_radius_base(style: &gpui::StyleRefinement, metrics: StyleMetrics) -> Option<f32> {
    let pixels = |value| match value {
        Some(GpuiLength::Definite(DefiniteLength::Absolute(value))) => {
            Some(value.to_pixels(px(metrics.root_font_px)).as_f32())
        }
        _ => None,
    };
    let width = pixels(style.size.width)?;
    let height = pixels(style.size.height)?;
    // The source's records, orbit rings and icon backplates are square. A
    // percentage radius on a rectangle has elliptical axes and must not be
    // substituted with GPUI's circular/pill radius.
    ((width - height).abs() < 0.001 && width >= 0.).then_some(width)
}

/// Component builders invoke this last so authored local CSS wins over their
/// default colors/sizes. Hover/focus branches use the same function and metrics.
pub fn apply<T: Styled>(element: T, patch: &StylePatch, metrics: StyleMetrics) -> T {
    apply_with_image(element, patch, metrics, patch.background_image.as_deref())
}

/// A scoped surface paints its own image layers. Keep only the native solid
/// color under an authored image, including an explicit `none`.
pub(crate) fn apply_scoped(style: &mut gpui::StyleRefinement, patch: &StylePatch, metrics: StyleMetrics) {
    if patch.background_image.is_some() {
        let solid = style.background.as_ref().and_then(|b| b.color()).and_then(|b| b.as_solid());
        style.background = solid.map(|c| gpui::Fill::Color(c.into()));
    }
    *style = apply_with_image(std::mem::take(style), patch, metrics, None);
}

fn apply_with_image<T: Styled>(mut element: T, patch: &StylePatch, metrics: StyleMetrics, image: Option<&str>) -> T {
    apply_layout(element.style(), &patch.layout, metrics);
    if let Some(enabled) = patch.pointer_events {
        element.style().pointer_events = Some(enabled);
    }
    if let Some(visible)=patch.visibility { element.style().css_visibility=Some(if visible{gpui::Visibility::Visible}else{gpui::Visibility::Hidden}); }
    if let Some(display) = patch.display.as_deref() {
        element.style().display = Some(match display {
            "none" => gpui::Display::None,
            "flex" | "inline-flex" => gpui::Display::Flex,
            "grid" | "inline-grid" => gpui::Display::Grid,
            _ => gpui::Display::Block,
        });
    }
    if let Some(cursor)=patch.cursor.as_deref().filter(|value| *value != "auto") {
        use gpui::CursorStyle as C;
        element.style().mouse_cursor=Some(match cursor {
            "pointer"=>C::PointingHand,"text"=>C::IBeam,"vertical-text"=>C::IBeamCursorForVerticalLayout,
            "crosshair"=>C::Crosshair,"grab"=>C::OpenHand,"grabbing"=>C::ClosedHand,
            "not-allowed"|"no-drop"=>C::OperationNotAllowed,"copy"=>C::DragCopy,"alias"=>C::DragLink,"context-menu"=>C::ContextualMenu,
            "w-resize"=>C::ResizeLeft,"e-resize"=>C::ResizeRight,"ew-resize"=>C::ResizeLeftRight,
            "n-resize"=>C::ResizeUp,"s-resize"=>C::ResizeDown,"ns-resize"=>C::ResizeUpDown,
            "ne-resize"|"sw-resize"|"nesw-resize"=>C::ResizeUpRightDownLeft,
            "nw-resize"|"se-resize"|"nwse-resize"=>C::ResizeUpLeftDownRight,
            "col-resize"=>C::ResizeColumn,"row-resize"=>C::ResizeRow,_=>C::Arrow,
        });
    }
    let current = patch
        .color
        .map(|value| color(value, metrics.current_color))
        .unwrap_or(metrics.current_color);
    if let Some(value) = patch.background {
        element = element.bg(color(value, current));
    }
    if let Some(value) = image {
        if value == "none" {
            let existing = element
                .style()
                .background
                .as_ref()
                .and_then(|fill| fill.color())
                .and_then(|fill| fill.as_solid());
            element = element.bg(patch
                .background
                .map(|v| color(v, current))
                .or(existing)
                .unwrap_or_else(Hsla::transparent_black));
        } else if let Some(mut gradient) =
            crate::theme_cx::parse_css_gradient(value).filter(|gradient| gradient.stops.len() == 2)
        {
            if let Some(background) = patch.background {
                for stop in &mut gradient.stops {
                    stop.color = color(background, current).blend(stop.color);
                }
            }
            element = element.bg(gradient.to_gpui_background());
        }
    }
    if patch.color.is_some() {
        element = element.text_color(current);
    }
    if let Some(opacity) = patch.opacity {
        element = element.opacity(opacity);
    }
    if let Some(width) = patch.width.and_then(|value| length(value, metrics)) {
        element.style().size.width = Some(width);
    }
    if let Some(height) = patch.height.and_then(|value| length(value, metrics)) {
        element.style().size.height = Some(height);
    }
    if let Some(gap) = patch.gap[0].and_then(|value| definite(value, metrics)) {
        element.style().gap.height = Some(gap);
    }
    if let Some(gap) = patch.gap[1].and_then(|value| definite(value, metrics)) {
        element.style().gap.width = Some(gap);
    }
    if let Some(size) = patch.font_size.and_then(|value| absolute(value, metrics)) {
        element = element.text_size(size);
    }
    if let Some(weight) = patch.font_weight {
        element = element.font_weight(gpui::FontWeight(weight as f32));
    }
    if let Some(families)=&patch.font_family {
        let names=families.iter().map(|family|if family.generic {
            match family.name.as_str(){
                "serif"|"ui-serif"=>"Times New Roman","sans-serif"=>"Arial",
                "monospace"|"ui-monospace"=>"Consolas","cursive"=>"Comic Sans MS",
                "fantasy"=>"Impact","emoji"=>"Segoe UI Emoji","math"=>"Cambria Math",
                "fangsong"=>"FangSong",_=>"Segoe UI",
            }.to_owned()
        }else{family.name.clone()}).collect::<Vec<_>>();
        if let Some(first)=names.first() {
            element.style().text.font_family=Some(first.clone().into());
            element.style().text.font_fallbacks=Some(gpui::FontFallbacks::from_fonts(names[1..].to_vec()));
        }
    }
    if let Some(style)=patch.font_style.as_deref() {
        element.style().text.font_style=Some(match style {"italic"=>gpui::FontStyle::Italic,"oblique"=>gpui::FontStyle::Oblique,_=>gpui::FontStyle::Normal});
    }
    if let Some(features) = &patch.font_features {
        element.style().text.font_features = Some(gpui::FontFeatures(std::sync::Arc::new(features.clone())));
    }
    if let Some(align)=patch.text_align.as_deref() {
        element.style().text.text_align=Some(match align {"center"=>gpui::TextAlign::Center,"right"=>gpui::TextAlign::Right,_=>gpui::TextAlign::Left});
    }
    for axis in 0..2 {
        if let Some(value)=patch.overflow[axis].as_deref() {
            let overflow=match value {"hidden"=>gpui::Overflow::Hidden,"clip"=>gpui::Overflow::Clip,"auto"|"scroll"=>gpui::Overflow::Scroll,_=>gpui::Overflow::Visible};
            if axis==0 {element.style().overflow.x=Some(overflow);}else{element.style().overflow.y=Some(overflow);}
        }
    }
    if let Some(space)=patch.white_space.as_deref() {
        element.style().text.white_space=Some(if space=="nowrap"{gpui::WhiteSpace::Nowrap}else{gpui::WhiteSpace::Normal});
    }
    if patch.white_space.is_some()||patch.text_transform.is_some()||patch.word_break.is_some()||patch.overflow_wrap.is_some()||patch.tab_size.is_some() {
        let css=element.style().text.css_text.get_or_insert_with(Default::default);
        if let Some(value)=&patch.white_space {css.white_space=Some(value.clone());}
        if let Some(value)=&patch.text_transform {css.transform=Some(value.clone());}
        if let Some(value)=&patch.word_break {css.word_break=Some(value.clone());}
        if let Some(value)=&patch.overflow_wrap {css.overflow_wrap=Some(value.clone());}
        if let Some(value)=patch.tab_size {css.tab_size=Some(value);}
    }
    if patch.decoration_lines.is_some()||patch.decoration_style.is_some()||patch.decoration_color.is_some()||patch.decoration_thickness.is_some()||patch.underline_offset.is_some() {
        let decoration=element.style().text.css_decoration.get_or_insert_with(||gpui::CssTextDecoration{lines:Vec::new(),style:"solid".into(),color:current,thickness:px((metrics.font_px*0.06).max(1.)),offset:px(0.)});
        if let Some(lines)=&patch.decoration_lines {decoration.lines=lines.clone();}
        if let Some(style)=&patch.decoration_style {decoration.style=style.clone();}
        if let Some(value)=patch.decoration_color {decoration.color=color(value,current);}
        let text_length=|value:Length|if let Length::Percent(v)=value{Some(px(metrics.font_px*v/100.))}else{absolute(value,metrics).map(|v|v.to_pixels(px(metrics.root_font_px)))};
        if let Some(v)=patch.decoration_thickness.and_then(text_length){decoration.thickness=v;}
        if let Some(v)=patch.underline_offset.and_then(text_length){decoration.offset=v;}
        if patch.decoration_lines.is_some() {
            element.style().text.underline=Some(gpui::UnderlineStyle{thickness:px(0.),color:None,wavy:false});
            element.style().text.strikethrough=Some(gpui::StrikethroughStyle{thickness:px(0.),color:None});
        }
    }
    if let Some(overflow)=patch.text_overflow.as_deref() {
        let clipped=element.style().overflow.x.is_some_and(|v|v!=gpui::Overflow::Visible);
        element.style().text.text_overflow=Some(if overflow=="ellipsis"&&clipped {gpui::TextOverflow::Truncate("…".into())}else{gpui::TextOverflow::Clip});
    } else if patch.overflow[0].as_deref()==Some("visible") && element.style().text.text_overflow.is_some() {
        element.style().text.text_overflow=Some(gpui::TextOverflow::Clip);
    }
    if let Some(value) = &patch.line_height {
        let font_px = element.style().text.font_size.map(|n| n.to_pixels(px(metrics.root_font_px)).as_f32()).unwrap_or(metrics.font_px);
        if let Ok(factor) = value.parse::<f32>() {
            element = element.line_height(relative(factor));
        } else if let Some(length) = Length::parse(value) {
            let height = if let Length::Percent(percent) = length { Some(px(font_px * percent / 100.).into()) }
                else { absolute(length, StyleMetrics { font_px, ..metrics }) };
            if let Some(height) = height { element = element.line_height(height); }
        }
    }
    for (index, width) in patch.border_widths.iter().enumerate() {
        if let Some(value) = width.and_then(|value| absolute(value, metrics)) {
            let edge = &mut element.style().border_widths;
            match index {
                0 => edge.top = Some(value),
                1 => edge.right = Some(value),
                2 => edge.bottom = Some(value),
                _ => edge.left = Some(value),
            }
        }
    }
    let radius_base = square_radius_base(element.style(), metrics);
    for (index, radius) in patch.radii.iter().enumerate() {
        let value = radius.and_then(|value| match value {
            Length::Percent(percent) => radius_base.map(|size| px(size * percent / 100.).into()),
            value => absolute(value, metrics),
        });
        if let Some(value) = value {
            let corners = &mut element.style().corner_radii;
            match index {
                0 => corners.top_left = Some(value),
                1 => corners.top_right = Some(value),
                2 => corners.bottom_right = Some(value),
                _ => corners.bottom_left = Some(value),
            }
        }
    }
    for (index, padding) in patch.padding.iter().enumerate() {
        if let Some(value) = padding.and_then(|value| definite(value, metrics)) {
            let edge = &mut element.style().padding;
            match index {
                0 => edge.top = Some(value),
                1 => edge.right = Some(value),
                2 => edge.bottom = Some(value),
                _ => edge.left = Some(value),
            }
        }
    }
    for (index, margin) in patch.margin.iter().enumerate() {
        if let Some(value) = margin.and_then(|value| length(value, metrics)) {
            let edge = &mut element.style().margin;
            match index {
                0 => edge.top = Some(value),
                1 => edge.right = Some(value),
                2 => edge.bottom = Some(value),
                _ => edge.left = Some(value),
            }
        }
    }
    // GPUI's built-in border has one color. Apply when the authored declaration
    // supplies a uniform border; per-edge colors require the dedicated painter.
    if patch.border_colors.iter().any(Option::is_some) {
        let default_border = element.style().border_color.unwrap_or(current);
        let colors = patch.border_colors.map(|value| {
            value.map(|value| color(value, current)).unwrap_or(default_border)
        });
        if colors.iter().all(|value| *value == colors[0]) {
            element = element.border_color(colors[0]);
        }
    }
    if patch
        .border_styles
        .iter()
        .all(|style| style.as_deref() == Some("dashed"))
    {
        element = element.border_dashed();
    } else if patch
        .border_styles
        .iter()
        .all(|style| style.as_deref() == Some("solid"))
    {
        element.style().border_style = Some(gpui::BorderStyle::Solid);
    }
    element
}

fn apply_layout(style: &mut gpui::StyleRefinement, patch: &twilight_theme::native_style::LayoutPatch, metrics: StyleMetrics) {
    if !patch.css.is_empty() {
        let css=style.css_layout.get_or_insert_with(Default::default);
        css.properties.extend(patch.css.clone());
        css.font_px=metrics.font_px;
        css.viewport=metrics.viewport;
    }
    if let Some(value) = patch.box_sizing.as_deref() {
        style.box_sizing = Some(if value == "content-box" { gpui::BoxSizing::ContentBox } else { gpui::BoxSizing::BorderBox });
    }
    for axis in 0..2 {
        if let Some(value)=patch.min_size[axis].and_then(|v|length(v,metrics)) {
            if axis==0 {style.min_size.width=Some(value);}else{style.min_size.height=Some(value);}
        }
        if let Some(value)=patch.max_size[axis].and_then(|v|length(v,metrics)) {
            if axis==0 {style.max_size.width=Some(value);}else{style.max_size.height=Some(value);}
        }
    }
    if let Some(value)=patch.aspect_ratio {style.aspect_ratio=value;}
    if let Some(value)=patch.flex_grow {style.flex_grow=Some(value);}
    if let Some(value)=patch.flex_shrink {style.flex_shrink=Some(value);}
    if let Some(value)=patch.flex_basis.and_then(|v|length(v,metrics)) {style.flex_basis=Some(value);}
    if let Some(value)=patch.flex_direction.as_deref() {
        style.flex_direction=Some(match value {"column"=>gpui::FlexDirection::Column,"row-reverse"=>gpui::FlexDirection::RowReverse,"column-reverse"=>gpui::FlexDirection::ColumnReverse,_=>gpui::FlexDirection::Row});
    }
    if let Some(value)=patch.flex_wrap.as_deref() {
        style.flex_wrap=Some(match value {"wrap"=>gpui::FlexWrap::Wrap,"wrap-reverse"=>gpui::FlexWrap::WrapReverse,_=>gpui::FlexWrap::NoWrap});
    }
    let items=|value:&str|match value {
        "start"=>gpui::AlignItems::Start,"end"=>gpui::AlignItems::End,"flex-start"=>gpui::AlignItems::FlexStart,"flex-end"=>gpui::AlignItems::FlexEnd,
        "center"=>gpui::AlignItems::Center,"baseline"=>gpui::AlignItems::Baseline,_=>gpui::AlignItems::Stretch,
    };
    let content=|value:&str|match value {
        "start"=>gpui::AlignContent::Start,"end"=>gpui::AlignContent::End,"flex-start"=>gpui::AlignContent::FlexStart,"flex-end"=>gpui::AlignContent::FlexEnd,
        "center"=>gpui::AlignContent::Center,"space-between"=>gpui::AlignContent::SpaceBetween,"space-around"=>gpui::AlignContent::SpaceAround,"space-evenly"=>gpui::AlignContent::SpaceEvenly,_=>gpui::AlignContent::Stretch,
    };
    if let Some(value)=patch.align_items.as_deref(){style.align_items=Some(items(value));}
    if let Some(value)=patch.align_self.as_deref(){style.align_self=(value!="auto").then(||items(value));}
    if let Some(value)=patch.align_content.as_deref(){style.align_content=Some(content(value));}
    if let Some(value)=patch.justify_content.as_deref(){style.justify_content=Some(content(value));}
}

/// Values requiring a richer paint element are retained for the Workshop report.
/// This prevents the editor from claiming that a parsed declaration was painted.
pub fn unsupported_paint(patch: &StylePatch) -> Vec<(String, String)> {
    let mut result = patch.unsupported_values.clone();
    if let Some(layers) = &patch.background_layers {
        for layer in layers {
            use twilight_theme::native_style::{BackgroundAttachment, BackgroundImage};
            match &layer.image {
                BackgroundImage::None | BackgroundImage::Url(_) => {}
                BackgroundImage::Linear { stops, .. } if stops.len() >= 2 => {}
                BackgroundImage::Radial { stops, .. } if stops.len() >= 2 => {}
                BackgroundImage::Conic { stops, .. } if stops.len() >= 2 => {}
                BackgroundImage::Interpolated { colors, .. } if colors.len() >= 2 => {}
                image => result.push(("background-image".into(), format!("{image:?}"))),
            }
            if layer.attachment == BackgroundAttachment::Local {
                result.push(("background-attachment".into(), "local".into()));
            }
        }
    }
    let colors: Vec<_> = patch.border_colors.iter().flatten().collect();
    if colors
        .first()
        .is_some_and(|first| colors.iter().any(|c| c != first))
    {
        result.push(("border-color".into(), "per-side colors".into()));
    }
    for (index, style) in patch.border_styles.iter().enumerate() {
        if let Some(style) = style
            .as_deref()
            .filter(|s| !matches!(*s, "solid" | "none" | "hidden" | "dashed"))
        {
            result.push((
                format!("border-{}-style", ["top", "right", "bottom", "left"][index]),
                style.into(),
            ));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scoped_paint_matches_the_image_free_fallback_without_mutating_the_patch() {
        let metrics = StyleMetrics {
            viewport: [800., 600.],
            font_px: 14.,
            root_font_px: 16.,
            current_color: Hsla::black(),
        };
        for image in ["none", "linear-gradient(90deg,red,blue)"] {
            let patch = StylePatch {
                background_image: Some(image.into()),
                opacity: Some(0.7),
                ..Default::default()
            };
            let mut style = gpui::StyleRefinement::default().bg(Hsla::white());
            let mut expected_patch = patch.clone();
            expected_patch.background_image = None;
            let expected = apply(style.clone(), &expected_patch, metrics);
            apply_scoped(&mut style, &patch, metrics);
            assert_eq!(style, expected);
            assert_eq!(patch.background_image.as_deref(), Some(image));
        }
    }

    #[test]
    fn css_font_stack_preserves_fallback_order_and_style_reset() {
        use twilight_theme::native_style::{Element,ElementTree,NativeStylesheet};
        let mut tree=ElementTree::default();let node=tree.push(Element::new("input",&[]),None);
        let read=|css|NativeStylesheet::parse(css).unwrap().compute(&tree,node,&Default::default()).patch;
        let metrics=StyleMetrics{viewport:[800.,600.],font_px:14.,root_font_px:16.,current_color:Hsla::black()};
        let mut field=apply(gpui::div(),&read("input{font-family:'Missing Test Font','Courier New',ui-monospace;font-style:italic}"),metrics);
        assert_eq!(field.style().text.font_family.as_deref(),Some("Missing Test Font"));
        assert_eq!(field.style().text.font_fallbacks.as_ref().unwrap().fallback_list(),&["Courier New","Consolas"]);
        assert_eq!(field.style().text.font_style,Some(gpui::FontStyle::Italic));
        field=apply(field,&read("input{font-family:'Inter';font-style:normal}"),metrics);
        assert!(field.style().text.font_fallbacks.as_ref().unwrap().fallback_list().is_empty());
        assert_eq!(field.style().text.font_style,Some(gpui::FontStyle::Normal));
    }
    #[test]
    fn native_style_font_features_replace_prior_shape_settings_and_reset() {
        use twilight_theme::native_style::{Element, ElementTree, NativeStylesheet};
        let mut tree = ElementTree::default(); let node = tree.push(Element::new("span", &[]), None);
        let metrics = StyleMetrics { viewport:[800.,600.], font_px:14., root_font_px:16., current_color:Hsla::black() };
        let read = |css| NativeStylesheet::parse(css).unwrap().compute(&tree,node,&Default::default()).patch;
        let mut item = apply(gpui::div(), &read("span{font-variant-numeric:tabular-nums;font-feature-settings:'ss01' 2}"), metrics);
        assert_eq!(item.style().text.font_features.as_ref().unwrap().tag_value_list(), &[("tnum".into(),1),("ss01".into(),2)]);
        item = apply(item, &read("span{font-variant-numeric:normal;font-feature-settings:normal}"), metrics);
        assert!(item.style().text.font_features.as_ref().unwrap().tag_value_list().is_empty());
    }
    #[test]
    fn authored_layout_reaches_native_constraints_and_cascade_resets() {
        use twilight_theme::native_style::{Element, ElementTree, NativeStylesheet};
        let sheet = NativeStylesheet::parse(".parent{align-items:end}.child{min-width:25%;max-height:10rem;aspect-ratio:3/2;flex:2 0 30%;flex-direction:column;flex-wrap:wrap;align-self:center;align-content:space-between;justify-content:space-evenly}.reset{max-height:none;aspect-ratio:auto;align-self:auto;flex:initial}").unwrap();
        let mut tree=ElementTree::default();let parent=tree.push(Element::new("div",&["parent"]),None);
        let child=tree.push(Element::new("div",&["child"]),Some(parent));
        let metrics=StyleMetrics {viewport:[800.,600.],font_px:14.,root_font_px:16.,current_color:Hsla::black()};
        let computed=sheet.compute(&tree,child,&Default::default());
        let mut item=apply(gpui::div().flex_row().flex_grow(0.).items_start(),&computed.patch,metrics);
        assert_eq!(item.style().min_size.width,Some(relative(0.25).into()));
        assert_eq!(item.style().max_size.height,Some(px(160.).into()));
        assert_eq!(item.style().aspect_ratio,Some(1.5));
        assert_eq!(item.style().flex_grow,Some(2.));
        assert_eq!(item.style().flex_shrink,Some(0.));
        assert_eq!(item.style().flex_basis,Some(relative(0.3).into()));
        assert_eq!(item.style().flex_direction,Some(gpui::FlexDirection::Column));
        assert_eq!(item.style().flex_wrap,Some(gpui::FlexWrap::Wrap));
        assert_eq!(item.style().align_self,Some(gpui::AlignItems::Center));
        assert_eq!(item.style().align_items,Some(gpui::AlignItems::FlexStart),"alignment is not inherited from the parent");
        assert_eq!(item.style().align_content,Some(gpui::AlignContent::SpaceBetween));
        assert_eq!(item.style().justify_content,Some(gpui::AlignContent::SpaceEvenly));
        tree.nodes[child].classes.push("reset".into());
        let reset=sheet.compute(&tree,child,&Default::default());
        let mut item=apply(item,&reset.patch,metrics);
        assert_eq!(item.style().aspect_ratio,None);
        assert_eq!(item.style().max_size.height,Some(GpuiLength::Auto));
        assert_eq!(item.style().align_self,None);
        assert_eq!(item.style().flex_grow,Some(0.));
        assert_eq!(item.style().flex_shrink,Some(1.));
        assert_eq!(item.style().flex_basis,Some(GpuiLength::Auto));
        let intrinsic=NativeStylesheet::parse("div{min-width:min-content;flex-basis:content}").unwrap().compute(&tree,child,&Default::default());
        assert_eq!(intrinsic.patch.layout.css["min-width"],"min-content");
        assert_eq!(intrinsic.patch.layout.css["flex-basis"],"content");
    }
    #[test]
    fn authored_cursor_inherits_falls_back_and_keeps_automatic_input_cursor() {
        use twilight_theme::native_style::{Element, ElementTree, NativeStylesheet};
        let metrics = StyleMetrics { viewport:[800.,600.], font_px:14., root_font_px:16., current_color:Hsla::black() };
        for (css, expected, diagnostic) in [
            ("div{cursor:not-allowed}", gpui::CursorStyle::OperationNotAllowed, false),
            ("div{cursor:pointer}input{cursor:auto}", gpui::CursorStyle::IBeam, false),
            ("input{cursor:default}", gpui::CursorStyle::Arrow, false),
            ("input{cursor:nesw-resize}", gpui::CursorStyle::ResizeUpRightDownLeft, false),
            ("input{cursor:url(cursor.png),text}", gpui::CursorStyle::IBeam, true),
        ] {
            let sheet = NativeStylesheet::parse(css).unwrap();
            let mut tree = ElementTree::default();
            let parent = tree.push(Element::new("div", &[]),None);
            let child = tree.push(Element::new("input", &[]),Some(parent));
            let computed = sheet.compute(&tree,child,&Default::default());
            let mut painted = apply(gpui::div().cursor_text(), &computed.patch, metrics);
            assert_eq!(painted.style().mouse_cursor, Some(expected), "{css}");
            assert_eq!(computed.patch.unsupported_values.iter().any(|(name,_)|name=="cursor"), diagnostic);
        }
    }
    #[test]
    fn percentage_radius_uses_the_authored_square_not_the_font_or_viewport() {
        let metrics = StyleMetrics {
            viewport: [1180., 760.],
            font_px: 14.,
            root_font_px: 16.,
            current_color: Hsla::white(),
        };
        for (side, percent, expected) in [(62., 50., 31.), (190., 50., 95.), (80., 25., 20.)] {
            let patch = StylePatch {
                width: Some(Length::Px(side)),
                height: Some(Length::Px(side)),
                radii: [Some(Length::Percent(percent)); 4],
                ..Default::default()
            };
            let mut element = apply(gpui::div().size(px(12.)).rounded(px(2.)), &patch, metrics);
            assert_eq!(element.style().corner_radii.top_left, Some(px(expected).into()));
            assert_eq!(element.style().corner_radii.bottom_right, Some(px(expected).into()));
        }
        let patch = StylePatch {
            radii: [Some(Length::Percent(50.)); 4],
            ..Default::default()
        };
        let mut rectangular = apply(gpui::div().w(px(80.)).h(px(40.)).rounded(px(2.)), &patch, metrics);
        assert_eq!(rectangular.style().corner_radii.top_left, Some(px(2.).into()));
    }
    #[test]
    fn authored_line_height_uses_the_new_font_size() {
        let metrics=StyleMetrics{viewport:[1180.,760.],font_px:14.,root_font_px:14.,current_color:Hsla::black()};
        for (height,expected) in [("1.4",42.),("140%",42.),("1.5em",45.),("38px",38.)] {
            let patch=StylePatch{font_size:Some(Length::Px(30.)),line_height:Some(height.into()),..Default::default()};
            let mut element=apply(gpui::div().text_size(px(14.)).line_height(px(23.1)),&patch,metrics);
            assert_eq!(element.style().text.line_height.unwrap().to_pixels(px(30.).into(),px(14.)).as_f32(),expected);
        }
    }
    #[test]
    fn typed_patch_applies_after_component_defaults() {
        let metrics = StyleMetrics {
            viewport: [1000., 800.],
            font_px: 14.,
            root_font_px: 16.,
            current_color: Hsla::white(),
        };
        let patch = StylePatch {
            background: Some(Color::Rgba([18, 52, 86, 255])),
            padding: [Some(Length::Px(20.)); 4],
            radii: [Some(Length::Px(17.)); 4],
            opacity: Some(0.35),
            ..Default::default()
        };
        let mut element = apply(
            gpui::div().p(px(3.)).rounded(px(2.)).opacity(0.5),
            &patch,
            metrics,
        );
        assert_eq!(element.style().padding.left, Some(px(20.).into()));
        assert_eq!(element.style().corner_radii.top_left, Some(px(17.).into()));
        assert_eq!(element.style().opacity, Some(0.35));
    }
    #[test]
    fn current_color_for_backgrounds_uses_the_same_authored_text_color() {
        let metrics = StyleMetrics {
            viewport: [1000., 800.],
            font_px: 14.,
            root_font_px: 16.,
            current_color: Hsla::white(),
        };
        let patch = StylePatch {
            color: Some(Color::Rgba([18, 52, 86, 255])),
            ..Default::default()
        };
        let inherited = metrics.with_patch_color(&patch);
        let actual: Rgba = color(Color::Current, inherited.current_color).into();
        assert_eq!((actual.r * 255.).round() as u8, 18);
        assert_eq!((actual.g * 255.).round() as u8, 52);
        assert_eq!((actual.b * 255.).round() as u8, 86);
    }
    #[test]
    fn text_only_state_does_not_introduce_a_border_color() {
        let metrics=StyleMetrics {viewport:[1000.,800.],font_px:14.,root_font_px:16.,current_color:Hsla::white()};
        let text=StylePatch {color:Some(Color::Rgba([99,80,130,255])),..Default::default()};
        let mut empty=apply(gpui::StyleRefinement::default(),&text,metrics);
        assert_eq!(empty.style().border_color,None);
        let mut transparent=apply(gpui::StyleRefinement::default().border_color(Hsla::transparent_black()),&text,metrics);
        assert_eq!(transparent.style().border_color,Some(Hsla::transparent_black()));
        let border=StylePatch {border_colors:[Some(Color::Current);4],..text};
        let mut explicit=apply(gpui::StyleRefinement::default(),&border,metrics);
        assert_eq!(explicit.style().border_color,Some(color(Color::Rgba([99,80,130,255]),metrics.current_color)));
    }
}
