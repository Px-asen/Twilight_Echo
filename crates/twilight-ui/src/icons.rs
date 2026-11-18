//! Crisp Phosphor vector icons (all 62 canonical [`ThemeIconSlot`] variants x 3 weights:
//! `outline`, `rounded`, `filled`) plus custom `theme-asset://` / `data:` icon fallback.

#[path = "icons_data.rs"]
mod icons_data;

use crate::theme_cx::ActiveThemeState;
use base64::Engine as _;
use gpui::{
    AnyElement, App, Hsla, Image, ImageFormat, ImageSource, IntoElement, ObjectFit,
    ParentElement as _, Pixels, RenderOnce, Resource, SharedUri, Styled as _, StyledImage as _,
    Window, div, img, px, svg,
};
use std::sync::Arc;
use twilight_theme::{THEME_ICON_SLOT_REGISTRY, ThemeIconFamily, ThemeIconSlot};

/// Returns the static UTF-8 `<svg viewBox="0 0 1024 1024" ...>` bytes for `glyph` and `family`.
pub fn phosphor_glyph_svg(glyph: &str, family: ThemeIconFamily) -> Option<&'static [u8]> {
    icons_data::phosphor_glyph_svg_bytes(glyph, family)
}

/// Returns the built-in static `<svg>` bytes for any canonical [`ThemeIconSlot`] and [`ThemeIconFamily`].
pub fn theme_icon_svg(slot: ThemeIconSlot, family: ThemeIconFamily) -> &'static [u8] {
    let glyph = slot.info().phosphor_glyph;
    icons_data::phosphor_glyph_svg_bytes(glyph, family).unwrap_or_else(|| {
        // Fallback safety net: every registry glyph exists in all 3 weights, verified by unit tests.
        let first = THEME_ICON_SLOT_REGISTRY[0].phosphor_glyph;
        icons_data::phosphor_glyph_svg_bytes(first, family).unwrap_or(b"<svg/>")
    })
}

/// Decodes a `data:image/...` URI into an image format and raw payload bytes.
pub fn decode_data_uri_asset(uri: &str) -> Option<(ImageFormat, Vec<u8>)> {
    let trimmed = uri.trim();
    let rest = trimmed.strip_prefix("data:")?;
    let (meta, payload) = rest.split_once(',')?;
    let lower_meta = meta.to_ascii_lowercase();
    let is_base64 = lower_meta.split(';').any(|part| part.trim() == "base64");
    let mime = lower_meta
        .split(';')
        .next()
        .map(str::trim)
        .unwrap_or_default();

    let format = match mime {
        "image/png" => ImageFormat::Png,
        "image/jpeg" | "image/jpg" => ImageFormat::Jpeg,
        "image/webp" => ImageFormat::Webp,
        "image/gif" => ImageFormat::Gif,
        "image/svg+xml" => ImageFormat::Svg,
        "image/bmp" => ImageFormat::Bmp,
        "image/x-icon" | "image/vnd.microsoft.icon" => ImageFormat::Ico,
        _ => return None,
    };

    let bytes = if is_base64 {
        let cleaned: String = payload
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        base64::engine::general_purpose::STANDARD
            .decode(cleaned.as_bytes())
            .ok()?
    } else if format == ImageFormat::Svg {
        percent_decode_bytes(payload)
    } else {
        return None;
    };

    Some((format, bytes))
}

/// Converts a URL, filesystem path, or `data:` URI into a GPUI [`ImageSource`].
pub fn resolve_image_source(url_or_path: &str) -> ImageSource {
    let trimmed = url_or_path.trim();
    if let Some((format, bytes)) = decode_data_uri_asset(trimmed) {
        return ImageSource::Image(Arc::new(Image::from_bytes(format, bytes)));
    }
    if trimmed.contains("://") {
        ImageSource::Resource(Resource::Uri(SharedUri::from(trimmed.to_string())))
    } else {
        ImageSource::from(trimmed)
    }
}

/// Crisp vector icon component driven by [`ThemeIconSlot`], supporting `outline`, `rounded`,
/// `filled`, and custom theme icon image overrides with Phosphor fallback.
#[derive(IntoElement)]
pub struct ThemeIcon {
    slot: ThemeIconSlot,
    family: Option<ThemeIconFamily>,
    size: Pixels,
    color: Option<Hsla>,
    custom_url: Option<String>,
    asset_base_url: Option<String>,
    default_only: bool,
    opacity: f32,
}

impl ThemeIcon {
    /// Creates an icon element for `slot`, inheriting family and text color from [`ActiveThemeState`].
    pub fn new(slot: ThemeIconSlot) -> Self {
        Self {
            slot,
            family: None,
            size: px(16.0),
            color: None,
            custom_url: None,
            asset_base_url: None,
            default_only: false,
            opacity: 1.0,
        }
    }

    /// Overrides the Phosphor weight (`outline` / `rounded` / `filled`).
    pub fn family(mut self, family: ThemeIconFamily) -> Self {
        self.family = Some(family);
        self
    }

    /// Optionally overrides the Phosphor weight.
    pub fn family_opt(mut self, family: Option<ThemeIconFamily>) -> Self {
        self.family = family;
        self
    }

    /// Sets both width and height in logical pixels (defaults to `16px`).
    pub fn size(mut self, size: Pixels) -> Self {
        self.size = size;
        self
    }

    /// Sets an explicit foreground tint for vector glyphs.
    pub fn color(mut self, color: impl Into<Hsla>) -> Self {
        self.color = Some(color.into());
        self
    }

    /// Provides an explicit custom URL (`theme-asset://`, `data:`, or file/HTTP URI).
    pub fn custom_url(mut self, url: impl Into<Option<String>>) -> Self {
        self.custom_url = url.into();
        self
    }

    /// Sets the asset base URL used when looking up profile `icon_bindings` from [`ActiveThemeState`].
    pub fn asset_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.asset_base_url = Some(base_url.into());
        self
    }

    /// When `true`, ignores custom icon overrides and always renders the built-in Phosphor vector glyph.
    pub fn default_only(mut self, default_only: bool) -> Self {
        self.default_only = default_only;
        self
    }

    /// Multiplies icon opacity (`0.0..=1.0`).
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    fn render_vector(
        slot: ThemeIconSlot,
        family: ThemeIconFamily,
        size: Pixels,
        color: Hsla,
    ) -> AnyElement {
        let bytes = theme_icon_svg(slot, family);
        svg()
            .data(bytes)
            .size(size)
            .flex_shrink_0()
            .text_color(color)
            .into_any_element()
    }
}

impl RenderOnce for ThemeIcon {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::try_global(cx);
        let family = self
            .family
            .or_else(|| theme.map(ActiveThemeState::icon_family))
            .unwrap_or_default();
        let tint = self
            .color
            .or_else(|| theme.map(|t| t.palette.fg))
            .unwrap_or_else(Hsla::white)
            .opacity(self.opacity);

        let custom = if self.default_only {
            None
        } else {
            self.custom_url.clone().or_else(|| {
                let base = self.asset_base_url.as_deref().unwrap_or("");
                theme.and_then(|t| t.custom_icon_url(self.slot, base))
            })
        };

        if let Some(url) = custom {
            if let Some((ImageFormat::Svg, bytes)) = decode_data_uri_asset(&url) {
                return svg()
                    .data(&bytes)
                    .size(self.size)
                    .flex_shrink_0()
                    .text_color(tint)
                    .into_any_element();
            }

            let slot = self.slot;
            let size = self.size;
            return div()
                .size(size)
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    img(resolve_image_source(&url))
                        .size(size)
                        .object_fit(ObjectFit::Contain)
                        .with_fallback(move || Self::render_vector(slot, family, size, tint)),
                )
                .into_any_element();
        }

        Self::render_vector(self.slot, family, self.size, tint)
    }
}

fn percent_decode_bytes(input: &str) -> Vec<u8> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

#[inline]
fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
