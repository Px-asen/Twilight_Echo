use indexmap::IndexMap;
use lightningcss::{traits::Parse, values::color::CssColor};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Color {
    Rgba([u8; 4]),
    Current,
}
impl Color {
    pub fn parse(value: &str) -> Option<Self> {
        let color = CssColor::parse_string(value).ok()?;
        if color == CssColor::CurrentColor {
            return Some(Self::Current);
        }
        match color.to_rgb().ok()? {
            CssColor::RGBA(value) => Some(Self::Rgba([
                value.red,
                value.green,
                value.blue,
                value.alpha,
            ])),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Length {
    Px(f32),
    Percent(f32),
    Em(f32),
    Rem(f32),
    Vw(f32),
    Vh(f32),
    Auto,
}
impl Length {
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        if value == "auto" {
            return Some(Self::Auto);
        }
        if value == "0" {
            return Some(Self::Px(0.));
        }
        for unit in ["rem", "px", "em", "vw", "vh", "%"] {
            if let Some(number) = value
                .strip_suffix(unit)
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|n| n.is_finite())
            {
                return Some(match unit {
                    "px" => Self::Px(number),
                    "em" => Self::Em(number),
                    "rem" => Self::Rem(number),
                    "vw" => Self::Vw(number),
                    "vh" => Self::Vh(number),
                    _ => Self::Percent(number),
                });
            }
        }
        None
    }
}

/// Optional fields represent an authored computed override, not an invented default.
/// The caller applies this after its ordinary theme/style construction.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StylePatch {
    pub background: Option<Color>,
    /// Image and color are separate longhands; neither overwrites the other.
    /// `Some("none")` explicitly clears an existing component image.
    pub background_image: Option<String>,
    pub background_size: Option<String>,
    pub background_position: [Option<Length>; 2],
    pub background_layers: Option<Vec<super::background::BackgroundLayer>>,
    pub backdrop_filter: Option<String>,
    pub color: Option<Color>,
    pub border_colors: [Option<Color>; 4],
    pub border_widths: [Option<Length>; 4],
    pub border_styles: [Option<String>; 4],
    /// Top-left, top-right, bottom-right, bottom-left (uniform radii).
    pub radii: [Option<Length>; 4],
    pub padding: [Option<Length>; 4],
    pub margin: [Option<Length>; 4],
    pub width: Option<Length>,
    pub height: Option<Length>,
    /// CSS row-gap and column-gap, respectively.
    pub gap: [Option<Length>; 2],
    pub opacity: Option<f32>,
    pub font_size: Option<Length>,
    pub font_weight: Option<u16>,
    pub font_features: Option<Vec<(String, u32)>>,
    pub font_family: Option<Vec<super::FontFamilyEntry>>,
    pub font_style: Option<String>,
    pub line_height: Option<String>,
    pub text_align: Option<String>,
    pub text_overflow: Option<String>,
    pub white_space: Option<String>,
    pub text_transform:Option<String>,
    pub word_break:Option<String>,
    pub overflow_wrap:Option<String>,
    pub tab_size:Option<usize>,
    pub decoration_lines:Option<Vec<String>>,
    pub decoration_style:Option<String>,
    pub decoration_color:Option<Color>,
    pub decoration_thickness:Option<Length>,
    pub underline_offset:Option<Length>,
    pub overflow: [Option<String>; 2],
    pub letter_spacing: Option<Length>,
    pub cursor: Option<String>,
    pub pointer_events: Option<bool>,
    pub visibility: Option<bool>,
    pub display: Option<String>,
    pub z_index: Option<Option<i32>>,
    pub isolation: Option<bool>,
    pub layout: LayoutPatch,
    pub unsupported_values: Vec<(String, String)>,
}

/// Authored layout overrides. Native components already own their baseline layout.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayoutPatch {
    pub css: std::collections::BTreeMap<String,String>,
    pub box_sizing: Option<String>,
    pub min_size: [Option<Length>; 2],
    pub max_size: [Option<Length>; 2],
    pub aspect_ratio: Option<Option<f32>>,
    pub flex_direction: Option<String>,
    pub flex_wrap: Option<String>,
    pub flex_grow: Option<f32>,
    pub flex_shrink: Option<f32>,
    pub flex_basis: Option<Length>,
    pub align_items: Option<String>,
    pub align_self: Option<String>,
    pub align_content: Option<String>,
    pub justify_content: Option<String>,
}

impl StylePatch {
    /// Resolve alignment and the coupled overflow axes using computed values.
    pub(super) fn resolve_text_flow(&mut self, values: &IndexMap<String,String>) {
        if let Some(align)=self.text_align.as_mut() {
            let rtl=values.get("direction").is_some_and(|v|v=="rtl");
            if matches!(align.as_str(),"start"|"end") {
                *align=if (align=="start") ^ rtl {"left"}else{"right"}.into();
            }
        }
        if self.overflow.iter().any(Option::is_some) {
            let mut axes=["overflow-x","overflow-y"].map(|key|values.get(key).map(String::as_str).unwrap_or("visible").to_owned());
            let scrollable=axes.each_ref().map(|v|!matches!(v.as_str(),"visible"|"clip"));
            for axis in 0..2 {
                if scrollable[1-axis] {
                    axes[axis]=match axes[axis].as_str(){"visible"=>"auto".into(),"clip"=>"hidden".into(),_=>axes[axis].clone()};
                }
            }
            self.overflow=axes.map(Some);
        }
    }
    /// Parse one complete background value for parameter previews. This uses the
    /// same longhand/typed mapping as computed element CSS without a stylesheet.
    pub fn background(value: &str) -> Option<Self> {
        use lightningcss::{
            properties::{Property, PropertyId},
            stylesheet::{ParserOptions, PrinterOptions},
        };
        let id = PropertyId::from("background");
        let normalized;
        let parsed = Property::parse_string(id.clone(), value, ParserOptions::default()).ok()?;
        if super::gradient_interpolation::explicit(&parsed).is_some() {
            let mut values = IndexMap::new();
            for sub in id.longhands()? {
                if supported(sub.name()) {
                    values.insert(
                        sub.name().into(),
                        super::computed_longhand("background", sub.name(), value)?,
                    );
                }
            }
            return Some(Self::from_properties(&values));
        }
        normalized = super::background::angular_zeros(&parsed);
        let parsed = if let Some(css) = normalized.as_deref() {
            Property::parse_string(id.clone(), css, ParserOptions::default()).ok()?
        } else {
            parsed
        };
        if matches!(parsed, Property::Unparsed(_) | Property::Custom(_)) {
            return None;
        }
        let mut values = IndexMap::new();
        for longhand in id.longhands()? {
            if supported(longhand.name()) {
                let value = parsed
                    .longhand(&longhand)?
                    .value_to_css_string(PrinterOptions::default())
                    .ok()?;
                values.insert(longhand.name().into(), value);
            }
        }
        Some(Self::from_properties(&values))
    }
    pub(super) fn from_properties(values: &IndexMap<String, String>) -> Self {
        let mut out = Self::default();
        for (name, value) in values {
            let mut recognized = true;
            match name.as_str() {
                "font-family" => {out.font_family=super::typography::families(value);recognized=out.font_family.is_some();}
                "font-style" => {recognized=matches!(value.as_str(),"normal"|"italic"|"oblique");if recognized{out.font_style=Some(value.clone());}}
                "text-align" => {
                    recognized=matches!(value.as_str(),"left"|"center"|"right"|"start"|"end");
                    if recognized {out.text_align=Some(value.clone());}
                }
                "text-overflow" => {
                    recognized=matches!(value.as_str(),"clip"|"ellipsis");
                    if recognized {out.text_overflow=Some(value.clone());}
                }
                "white-space" => {
                    recognized=matches!(value.as_str(),"normal"|"nowrap"|"pre"|"pre-wrap"|"pre-line"|"break-spaces");
                    if recognized {out.white_space=Some(value.clone());}
                }
                "text-transform"=>{recognized=matches!(value.as_str(),"none"|"uppercase"|"lowercase"|"capitalize");if recognized{out.text_transform=Some(value.clone());}}
                "word-break"=>{recognized=matches!(value.as_str(),"normal"|"break-all"|"keep-all"|"break-word");if recognized{out.word_break=Some(value.clone());}}
                "overflow-wrap"=>{recognized=matches!(value.as_str(),"normal"|"break-word"|"anywhere");if recognized{out.overflow_wrap=Some(value.clone());}}
                "tab-size"=>{out.tab_size=value.parse::<usize>().ok().filter(|v|*v<=256);recognized=out.tab_size.is_some();}
                "text-decoration-line"=>{
                    let lines=value.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
                    recognized=!lines.is_empty()&&lines.iter().all(|v|matches!(v.as_str(),"none"|"underline"|"overline"|"line-through"));
                    if recognized {out.decoration_lines=Some(lines.into_iter().filter(|v|v!="none").collect());}
                }
                "text-decoration-style"=>{recognized=matches!(value.as_str(),"solid"|"double"|"dotted"|"dashed"|"wavy");if recognized{out.decoration_style=Some(value.clone());}}
                "text-decoration-color"=>{out.decoration_color=Color::parse(value);recognized=out.decoration_color.is_some();}
                "text-decoration-thickness"=>{out.decoration_thickness=if matches!(value.as_str(),"auto"|"from-font"){Some(Length::Em(0.06))}else{Length::parse(value)};recognized=out.decoration_thickness.is_some();}
                "text-underline-offset"=>{out.underline_offset=if value=="auto"{Some(Length::Px(0.))}else{Length::parse(value)};recognized=out.underline_offset.is_some();}
                "overflow-x" | "overflow-y" => {
                    recognized=matches!(value.as_str(),"visible"|"hidden"|"clip"|"auto"|"scroll");
                    if recognized {out.overflow[usize::from(name=="overflow-y")]=Some(value.clone());}
                }
                "visibility" => {
                    out.visibility=match value.as_str(){"visible"=>Some(true),"hidden"=>Some(false),_=>None};
                    recognized=out.visibility.is_some();
                }
                "box-sizing" => {
                    recognized = matches!(value.as_str(), "border-box" | "content-box");
                    if recognized { out.layout.box_sizing = Some(value.clone()); }
                }
                "pointer-events" => {
                    out.pointer_events = match value.as_str() { "auto" => Some(true), "none" => Some(false), _ => None };
                    recognized = out.pointer_events.is_some();
                }
                "display" => {
                    recognized = matches!(value.as_str(), "none" | "block" | "flex" | "grid" | "inline" | "inline-block" | "inline-flex" | "inline-grid");
                    if recognized { out.display = Some(value.clone());out.layout.css.insert(name.clone(),value.clone()); }
                }
                "vertical-align" => {
                    recognized=matches!(value.as_str(),"baseline"|"top"|"bottom"|"middle"|"text-top"|"text-bottom");
                    if recognized {out.layout.css.insert(name.clone(),value.clone());}
                }
                "position"=>{recognized=matches!(value.as_str(),"static"|"relative"|"absolute"|"fixed");if recognized{out.layout.css.insert(name.clone(),value.clone());}}
                "top"|"right"|"bottom"|"left"=>{recognized=Length::parse(value).is_some();if recognized{out.layout.css.insert(name.clone(),value.clone());}}
                "z-index" => {
                    out.z_index=if value=="auto" {Some(None)}else{value.parse::<i32>().ok().map(Some)};
                    recognized=out.z_index.is_some();
                }
                "isolation" => {
                    out.isolation=match value.as_str(){"auto"=>Some(false),"isolate"=>Some(true),_=>None};
                    recognized=out.isolation.is_some();
                }
                "font-variant-numeric" => recognized = super::typography::numeric(value).is_some(),
                "font-kerning" => recognized = matches!(value.as_str(), "auto" | "normal" | "none"),
                "font-feature-settings" => recognized = super::typography::settings(value).is_some(),
                "caret-color" => recognized = value.eq_ignore_ascii_case("auto") || Color::parse(value).is_some(),
                "min-width" | "min-height" | "max-width" | "max-height" => {
                    let size = if value == "none" && name.starts_with("max-") { Some(Length::Auto) } else { Length::parse(value) };
                    recognized = size.is_some() || intrinsic_size(value);
                    if recognized {out.layout.css.insert(name.clone(),value.clone());}
                    let axis = usize::from(name.ends_with("height"));
                    if name.starts_with("min-") { out.layout.min_size[axis] = size; }
                    else { out.layout.max_size[axis] = size; }
                }
                "aspect-ratio" => {
                    out.layout.aspect_ratio = if value == "auto" { Some(None) } else {
                        let (width,height)=value.split_once('/').unwrap_or((value,"1"));
                        width.trim().parse::<f32>().ok().zip(height.trim().parse::<f32>().ok())
                            .map(|(w,h)|w/h).filter(|ratio|ratio.is_finite() && *ratio>0.).map(Some)
                    };
                    recognized = out.layout.aspect_ratio.is_some();
                }
                "flex-grow" | "flex-shrink" => {
                    let number=value.parse::<f32>().ok().filter(|n|n.is_finite() && *n>=0.);
                    recognized=number.is_some();
                    if name=="flex-grow" {out.layout.flex_grow=number;} else {out.layout.flex_shrink=number;}
                }
                "flex-basis" => {out.layout.flex_basis=Length::parse(value);recognized=out.layout.flex_basis.is_some()||intrinsic_size(value)||value=="content";if recognized {out.layout.css.insert(name.clone(),value.clone());}}
                name if grid_property(name) => {
                    recognized=!value.contains("subgrid")&&!value.contains("masonry");
                    if recognized {out.layout.css.insert(name.to_owned(),value.clone());}
                }
                "flex-direction" => {recognized=matches!(value.as_str(),"row"|"column"|"row-reverse"|"column-reverse");if recognized{out.layout.flex_direction=Some(value.clone());}}
                "flex-wrap" => {recognized=matches!(value.as_str(),"nowrap"|"wrap"|"wrap-reverse");if recognized{out.layout.flex_wrap=Some(value.clone());}}
                "align-items" | "align-self" | "align-content" | "justify-content" => {
                    recognized=matches!(value.as_str(),"normal"|"stretch"|"start"|"end"|"flex-start"|"flex-end"|"center")
                        || (name=="align-self" && value=="auto")
                        || (matches!(name.as_str(),"align-items"|"align-self") && value=="baseline")
                        || (matches!(name.as_str(),"align-content"|"justify-content") && matches!(value.as_str(),"space-between"|"space-around"|"space-evenly"));
                    if recognized { match name.as_str() {
                        "align-items"=>out.layout.align_items=Some(value.clone()),
                        "align-self"=>out.layout.align_self=Some(value.clone()),
                        "align-content"=>out.layout.align_content=Some(value.clone()),
                        _=>out.layout.justify_content=Some(value.clone()),
                    }}
                }
                "cursor" => {
                    out.cursor = cursor_keyword(value).map(str::to_owned);
                    // The native host can use the required fallback, but must still
                    // report the image cursor as unsupported in the editor.
                    recognized = out.cursor.is_some() && !value.contains(',');
                }
                "background-color" => {
                    out.background = Color::parse(value);
                    recognized = out.background.is_some();
                }
                "background-image" => out.background_image = Some(value.clone()),
                "background-size" => out.background_size = Some(value.clone()),
                "background-position-x" | "background-position-y" => {
                    let axis = usize::from(name == "background-position-y");
                    let list = super::background::split_list(value);
                    out.background_position[axis] = super::background::position(list[0]);
                    recognized = list
                        .iter()
                        .all(|item| super::background::position(item).is_some());
                }
                "background-repeat" | "background-attachment" => {}
                "container-name" | "container-type" | "writing-mode" | "direction"
                | "text-orientation" => {}
                property if super::logical::supported(property) => {}
                "backdrop-filter" => out.backdrop_filter = Some(value.clone()),
                "color" => {
                    out.color = Color::parse(value);
                    recognized = out.color.is_some();
                }
                "opacity" => {
                    out.opacity = value
                        .parse::<f32>()
                        .ok()
                        .filter(|n| n.is_finite())
                        .map(|n| n.clamp(0., 1.));
                    recognized = out.opacity.is_some();
                }
                "width" => {
                    out.width = Length::parse(value);
                    recognized = out.width.is_some() || intrinsic_size(value);
                    if recognized {out.layout.css.insert(name.clone(),value.clone());}
                }
                "height" => {
                    out.height = Length::parse(value);
                    recognized = out.height.is_some() || intrinsic_size(value);
                    if recognized {out.layout.css.insert(name.clone(),value.clone());}
                }
                "row-gap" | "column-gap" => {
                    let axis = usize::from(name == "column-gap");
                    out.gap[axis] = if value == "normal" {
                        Some(Length::Px(0.))
                    } else {
                        Length::parse(value)
                    };
                    recognized = out.gap[axis].is_some();
                }
                "font-size" => {
                    out.font_size = Length::parse(value);
                    recognized = out.font_size.is_some();
                }
                "font-weight" => {
                    out.font_weight = match value.as_str() {
                        "normal" => Some(400),
                        "bold" => Some(700),
                        _ => value.parse().ok(),
                    };
                    recognized = out.font_weight.is_some();
                }
                "line-height" => {
                    recognized = value.parse::<f32>().is_ok() || Length::parse(value).is_some();
                    if recognized {
                        out.line_height = Some(value.clone());
                    }
                }
                "letter-spacing" => {
                    out.letter_spacing = if value == "normal" {
                        Some(Length::Px(0.))
                    } else {
                        Length::parse(value)
                    };
                    recognized = out.letter_spacing.is_some();
                }
                property => {
                    recognized = false;
                    for (index, side) in ["top", "right", "bottom", "left"].iter().enumerate() {
                        if property == format!("border-{side}-color") {
                            out.border_colors[index] = Color::parse(value);
                            recognized = out.border_colors[index].is_some();
                        }
                        if property == format!("border-{side}-width") {
                            out.border_widths[index] = match value.as_str() {
                                "thin" => Some(Length::Px(1.)),
                                "medium" => Some(Length::Px(3.)),
                                "thick" => Some(Length::Px(5.)),
                                _ => Length::parse(value),
                            };
                            recognized = out.border_widths[index].is_some();
                        }
                        if property == format!("border-{side}-style") {
                            out.border_styles[index] = Some(value.clone());
                            recognized = true;
                        }
                        if property == format!("padding-{side}") {
                            out.padding[index] = Length::parse(value);
                            recognized = out.padding[index].is_some();
                        }
                        if property == format!("margin-{side}") {
                            out.margin[index] = Length::parse(value);
                            recognized = out.margin[index].is_some();
                        }
                    }
                    for (index, corner) in ["top-left", "top-right", "bottom-right", "bottom-left"]
                        .iter()
                        .enumerate()
                    {
                        if property == format!("border-{corner}-radius") {
                            out.radii[index] = Length::parse(value);
                            recognized = out.radii[index].is_some();
                        }
                    }
                }
            }
            if !recognized {
                out.unsupported_values.push((name.clone(), value.clone()));
            }
        }
        out.font_features = super::typography::features(values);
        out.background_layers = super::background::layers(values, &mut out.unsupported_values);
        // Border style none/hidden consumes width while preserving its authored value.
        for index in 0..4 {
            if out.border_styles[index]
                .as_deref()
                .is_some_and(|v| matches!(v, "none" | "hidden"))
            {
                out.border_widths[index] = Some(Length::Px(0.));
            }
        }
        out
    }
}

pub(super) fn supported(name: &str) -> bool {
    grid_property(name) || matches!(
        name,
        "background-color"
            | "background-image"
            | "background-size"
            | "background-position-x"
            | "background-position-y"
            | "background-repeat"
            | "background-attachment"
            | "backdrop-filter"
            | "color"
            | "cursor"
            | "pointer-events"
            | "visibility"
            | "display"
            | "z-index" | "isolation"
            | "vertical-align"
            | "position" | "top" | "right" | "bottom" | "left"
            | "box-sizing"
            | "align-content"
            | "opacity"
            | "width"
            | "height"
            | "row-gap"
            | "column-gap"
            | "font-size"
            | "font-weight"
            | "font-family"
            | "font-style"
            | "text-align"
            | "white-space" | "text-transform" | "word-break" | "overflow-wrap" | "tab-size"
            | "text-decoration-line" | "text-decoration-style" | "text-decoration-color" | "text-decoration-thickness" | "text-underline-offset"
            | "text-overflow"
            | "overflow-x"
            | "overflow-y"
            | "font-kerning"
            | "font-variant-numeric"
            | "font-feature-settings"
            | "caret-color"
            | "line-height"
            | "letter-spacing"
            | "container-name"
            | "container-type"
            | "writing-mode"
            | "direction"
            | "text-orientation"
    ) || super::logical::supported(name)
        || ["top", "right", "bottom", "left"].iter().any(|side| {
            name == format!("border-{side}-color")
                || name == format!("border-{side}-width")
                || name == format!("border-{side}-style")
                || name == format!("padding-{side}")
                || name == format!("margin-{side}")
        })
        || ["top-left", "top-right", "bottom-right", "bottom-left"]
            .iter()
            .any(|corner| name == format!("border-{corner}-radius"))
}
pub(super) fn grid_property(name:&str)->bool {
    matches!(name,"grid-template-columns"|"grid-template-rows"|"grid-template-areas"|"grid-auto-columns"|"grid-auto-rows"|"grid-auto-flow"|"grid-column-start"|"grid-column-end"|"grid-row-start"|"grid-row-end"|"justify-items"|"justify-self")
}
fn intrinsic_size(value:&str)->bool {
    matches!(value,"min-content"|"max-content"|"fit-content"|"stretch")
        || value.strip_prefix("fit-content(").and_then(|v|v.strip_suffix(')')).is_some_and(|v|Length::parse(v).is_some_and(|v|v!=Length::Auto))
}
fn cursor_keyword(value:&str)->Option<&str> {
    // Image cursors have a mandatory keyword fallback; retain its platform equivalent.
    let keyword=value.rsplit(',').next()?.trim();
    matches!(keyword,"auto"|"default"|"pointer"|"text"|"vertical-text"|"crosshair"|"grab"|"grabbing"|"not-allowed"|"no-drop"|"copy"|"alias"|"context-menu"|"w-resize"|"e-resize"|"ew-resize"|"n-resize"|"s-resize"|"ns-resize"|"ne-resize"|"sw-resize"|"nesw-resize"|"nw-resize"|"se-resize"|"nwse-resize"|"col-resize"|"row-resize").then_some(keyword)
}
pub(super) fn inherited(name: &str) -> bool {
    matches!(
        name,
        "color"
            | "cursor"
            | "pointer-events"
            | "visibility"
            | "font-size"
            | "font-weight"
            | "font-kerning"
            | "font-variant-numeric"
            | "font-feature-settings"
            | "caret-color"
            | "font-family"
            | "font-style"
            | "text-align"
            | "line-height"
            | "letter-spacing"
            | "writing-mode"
            | "direction"
            | "text-orientation"
            | "white-space"
            | "text-transform" | "word-break" | "overflow-wrap" | "tab-size"
    )
}
pub(super) fn initial(name: &str) -> &'static str {
    match name {
        "font-variant-numeric" | "font-feature-settings" => "normal",
        "font-kerning" => "auto",
        "text-transform" => "none",
        "text-decoration-line" => "none",
        "text-decoration-style" => "solid",
        "text-decoration-color" => "currentColor",
        "text-decoration-thickness" | "text-underline-offset" => "auto",
        "word-break" | "overflow-wrap" => "normal",
        "tab-size" => "8",
        "text-overflow" => "clip",
        "caret-color" => "auto",
        "cursor" => "auto",
        "pointer-events" => "auto",
        "visibility" => "visible",
        "box-sizing" => "content-box",
        "animation-name" => "none",
        "animation-duration" | "animation-delay" => "0s",
        "animation-iteration-count" => "1",
        "animation-timing-function" => "ease",
        "animation-direction" => "normal",
        "animation-fill-mode" => "none",
        "animation-play-state" => "running",
        "animation-timeline" => "auto",
        "transform-origin" => "50% 50%",
        "background-color" => "transparent",
        "background-image" => "none",
        "background-size" => "auto",
        "background-position-x" | "background-position-y" => "0%",
        "background-repeat" => "repeat",
        "background-attachment" => "scroll",
        "backdrop-filter" => "none",
        "content" => "normal",
        "position" => "static",
        "z-index" | "isolation" => "auto",
        "top"|"right"|"bottom"|"left"=>"auto",
        "display" => "inline",
        "grid-template-columns" | "grid-template-rows" | "grid-template-areas" => "none",
        "grid-column-start"|"grid-column-end"|"grid-row-start"|"grid-row-end"|"grid-auto-columns"|"justify-self" => "auto",
        "justify-items" => "normal",
        "grid-auto-flow" | "flex-direction" => "row",
        "grid-auto-rows" | "aspect-ratio" | "flex-basis" | "align-self" => "auto",
        "flex-wrap" => "nowrap",
        "align-items" | "align-content" | "justify-content" | "white-space" => "normal",
        "flex-grow" => "0",
        "flex-shrink" => "1",
        "overflow" | "overflow-x" | "overflow-y" => "visible",
        "object-fit" => "fill",
        "transition-property" => "all",
        "transition-duration" | "transition-delay" => "0s",
        "transition-timing-function" => "ease",
        "color" => "currentColor",
        "opacity" => "1",
        "width" | "height" => "auto",
        "max-width" | "max-height" => "none",
        "min-width" | "min-height" => "auto",
        "font-family" => "serif",
        "font-style" => "normal",
        "text-align" => "start",
        "font-size" => "16px",
        "font-weight" => "400",
        "line-height" | "letter-spacing" => "normal",
        "container-name" => "none",
        "container-type" => "normal",
        "writing-mode" => "horizontal-tb",
        "direction" => "ltr",
        "text-orientation" => "mixed",
        "-webkit-line-clamp" | "line-clamp" => "none",
        name if name.starts_with("border-") && name.ends_with("-color") => "currentColor",
        name if name.starts_with("border-") && name.ends_with("-width") => "medium",
        name if name.starts_with("border-") && name.ends_with("-style") => "none",
        _ => "0px",
    }
}
