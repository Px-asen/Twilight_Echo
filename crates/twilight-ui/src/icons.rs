//! Crisp Phosphor vector icons (all 62 canonical [`ThemeIconSlot`] variants x 3 weights:
//! `outline`, `rounded`, `filled`) plus custom `theme-asset://` / `data:` icon fallback.

#[path = "icons_data.rs"]
mod icons_data;

use crate::theme_cx::{ActiveThemeState, hsla_from_rgb_u8};
use base64::Engine as _;
use gpui::{
    AnyElement, App, FontWeight, Hsla, Image, ImageFormat, ImageSource, IntoElement, ObjectFit,
    ParentElement as _, Pixels, RenderOnce, Resource, SharedUri, Styled as _, StyledImage as _,
    Window, div, img, px, svg,
};
use std::sync::Arc;
use twilight_theme::{THEME_ICON_SLOT_REGISTRY, ThemeIconFamily, ThemeIconSlot};

const SVG_PLAY_SOLID: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1024 1024\" fill=\"currentColor\"><path d=\"M266 880a70.74 70.74 0 0 1-35-9.34c-24-13.6-38.92-40-38.92-68.66V222c0-28.74 14.92-55.06 38.92-68.66a70.26 70.26 0 0 1 71.54 0.9l495.7 296.72a72 72 0 0 1 0 122l-495.78 296.8A71 71 0 0 1 266 880z\"/></svg>";
const SVG_PAUSE_SOLID: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1024 1024\" fill=\"currentColor\"><path d=\"M299 128h85a43 43 0 0 1 43 43v682a43 43 0 0 1-43 43h-85a43 43 0 0 1-43-43V171a43 43 0 0 1 43-43zM640 128h85a43 43 0 0 1 43 43v682a43 43 0 0 1-43 43h-85a43 43 0 0 1-43-43V171a43 43 0 0 1 43-43z\"/></svg>";
const SVG_NEXT_SOLID: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1024 1024\" fill=\"currentColor\"><path d=\"M196 260v504c0 33 37 54 65 36l382-252a43 43 0 0 0 0-72L261 224c-28-18-65 3-65 36zM772 222c31 0 56 25 56 56v468c0 31-25 56-56 56s-56-25-56-56V278c0-31 25-56 56-56z\"/></svg>";
const SVG_PREV_SOLID: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1024 1024\" fill=\"currentColor\"><path d=\"M828 260v504c0 33-37 54-65 36L381 548a43 43 0 0 1 0-72l382-252c28-18 65 3 65 36zM252 222c-31 0-56 25-56 56v468c0 31 25 56 56 56s56-25 56-56V278c0-31-25-56-56-56z\"/></svg>";
const SVG_HIFI_SLIDERS: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1024 1024\" fill=\"currentColor\"><path d=\"M213 96a37 37 0 0 1 37 37v187h-74V133a37 37 0 0 1 37-37zM176 520h74v371a37 37 0 0 1-74 0V520zM109 320h208a24 24 0 0 1 24 24v152a24 24 0 0 1-24 24H109a24 24 0 0 1-24-24V344a24 24 0 0 1 24-24zM157 392v56h112v-56H157zM512 96a37 37 0 0 1 37 37v387h-74V133a37 37 0 0 1 37-37zM475 720h74v171a37 37 0 0 1-74 0V720zM408 520h208a24 24 0 0 1 24 24v152a24 24 0 0 1-24 24H408a24 24 0 0 1-24-24V544a24 24 0 0 1 24-24zM456 592v56h112v-56H456zM811 96a37 37 0 0 1 37 37v107h-74V133a37 37 0 0 1 37-37zM774 440h74v451a37 37 0 0 1-74 0V440zM707 240h208a24 24 0 0 1 24 24v152a24 24 0 0 1-24 24H707a24 24 0 0 1-24-24V264a24 24 0 0 1 24-24zM755 312v56h112v-56H755z\" fill-rule=\"evenodd\"/></svg>";
const SVG_MINI_PLAYER: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1024 1024\" fill=\"currentColor\"><path d=\"M171 170h682a86 86 0 0 1 86 86v512a86 86 0 0 1-86 86H171a86 86 0 0 1-86-86V256a86 86 0 0 1 86-86zM187 244h650a28 28 0 0 1 28 28v480a28 28 0 0 1-28 28H187a28 28 0 0 1-28-28V272a28 28 0 0 1 28-28zM534 448h234a42 42 0 0 1 42 42v172a42 42 0 0 1-42 42H534a42 42 0 0 1-42-42V490a42 42 0 0 1 42-42zM574 518h154a12 12 0 0 1 12 12v92a12 12 0 0 1-12 12H574a12 12 0 0 1-12-12v-92a12 12 0 0 1 12-12z\" fill-rule=\"evenodd\"/></svg>";
const SVG_QUEUE_LIST: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1024 1024\" fill=\"currentColor\"><path d=\"M144 212a44 44 0 1 1 0 88a44 44 0 1 1 0-88zM144 468a44 44 0 1 1 0 88a44 44 0 1 1 0-88zM144 724a44 44 0 1 1 0 88a44 44 0 1 1 0-88zM357 219h526a37 37 0 0 1 0 74H357a37 37 0 0 1 0-74zM357 475h526a37 37 0 0 1 0 74H357a37 37 0 0 1 0-74zM357 731h526a37 37 0 0 1 0 74H357a37 37 0 0 1 0-74z\"/></svg>";
const SVG_PLAYING_BARS: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1024 1024\" fill=\"currentColor\"><path d=\"M240 424h8a76 76 0 0 1 76 76v304a76 76 0 0 1-76 76h-8a76 76 0 0 1-76-76V500a76 76 0 0 1 76-76zM508 144h8a76 76 0 0 1 76 76v584a76 76 0 0 1-76 76h-8a76 76 0 0 1-76-76V220a76 76 0 0 1 76-76zM776 296h8a76 76 0 0 1 76 76v432a76 76 0 0 1-76 76h-8a76 76 0 0 1-76-76V372a76 76 0 0 1 76-76z\"/></svg>";

/// Returns the static UTF-8 `<svg viewBox="0 0 1024 1024" ...>` bytes for `glyph` and `family`.
pub fn phosphor_glyph_svg(glyph: &str, family: ThemeIconFamily) -> Option<&'static [u8]> {
    icons_data::phosphor_glyph_svg_bytes(glyph, family)
}

/// Returns the built-in static `<svg>` bytes for any canonical [`ThemeIconSlot`] and [`ThemeIconFamily`].
pub fn theme_icon_svg(slot: ThemeIconSlot, family: ThemeIconFamily) -> &'static [u8] {
    match slot {
        ThemeIconSlot::PlaybackPlay | ThemeIconSlot::LibraryPlay => return SVG_PLAY_SOLID,
        ThemeIconSlot::PlaybackPause => return SVG_PAUSE_SOLID,
        ThemeIconSlot::PlaybackNext => return SVG_NEXT_SOLID,
        ThemeIconSlot::PlaybackPrevious => return SVG_PREV_SOLID,
        ThemeIconSlot::PlaybackEqualizer => return SVG_HIFI_SLIDERS,
        ThemeIconSlot::PlaybackMiniPlayer => return SVG_MINI_PLAYER,
        ThemeIconSlot::PlaybackQueue => return SVG_QUEUE_LIST,
        ThemeIconSlot::LibraryPlaying => return SVG_PLAYING_BARS,
        _ => {}
    }
    let resolved_family = match slot {
        ThemeIconSlot::PlaybackFavoriteActive => ThemeIconFamily::Filled,
        _ => family,
    };
    let glyph = slot.info().phosphor_glyph;
    icons_data::phosphor_glyph_svg_bytes(glyph, resolved_family).unwrap_or_else(|| {
        // Fallback safety net: every registry glyph exists in all 3 weights, verified by unit tests.
        let first = THEME_ICON_SLOT_REGISTRY[0].phosphor_glyph;
        icons_data::phosphor_glyph_svg_bytes(first, resolved_family).unwrap_or(b"<svg/>")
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
    if let Some(file_rest) = trimmed.strip_prefix("file://") {
        let decoded = percent_decode_bytes(file_rest);
        let decoded_str = String::from_utf8_lossy(&decoded);
        let local_path = if let Some(after_slash) = decoded_str.strip_prefix('/') {
            if after_slash.as_bytes().get(1).is_some_and(|&b| b == b':') {
                after_slash.to_string()
            } else {
                decoded_str.into_owned()
            }
        } else {
            format!("\\\\{}", decoded_str.replace('/', "\\"))
        };
        return ImageSource::Resource(Resource::Path(Arc::from(std::path::PathBuf::from(
            local_path,
        ))));
    }
    if trimmed.contains("://") {
        return ImageSource::Resource(Resource::Uri(SharedUri::from(trimmed.to_string())));
    }
    ImageSource::Resource(Resource::Path(Arc::from(std::path::PathBuf::from(trimmed))))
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

/// Boxed `词` Desktop Lyrics toggle indicator matching `PlayerBar.css` (`.desktop-lyrics-icon`).
#[derive(IntoElement)]
pub struct DesktopLyricsBadge {
    size: Pixels,
    active: bool,
    color: Option<Hsla>,
}

impl DesktopLyricsBadge {
    pub fn new(active: bool) -> Self {
        Self {
            size: px(18.0),
            active,
            color: None,
        }
    }

    pub fn size(mut self, size: Pixels) -> Self {
        self.size = size;
        self
    }

    pub fn color(mut self, color: impl Into<Hsla>) -> Self {
        self.color = Some(color.into());
        self
    }
}

impl RenderOnce for DesktopLyricsBadge {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::try_global(cx);
        let default_fg = theme.map(|t| t.palette.fg).unwrap_or_else(Hsla::white);
        let accent = theme
            .map(|t| t.palette.primary)
            .unwrap_or_else(|| hsla_from_rgb_u8(59, 130, 246, 1.0));
        let fg = self
            .color
            .unwrap_or(if self.active { accent } else { default_fg });

        div()
            .size(self.size)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.5))
            .border_1()
            .border_color(if self.active { fg } else { fg.opacity(0.7) })
            .bg(if self.active {
                fg.opacity(0.14)
            } else {
                Hsla::transparent_black()
            })
            .text_size(px(11.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(fg)
            .child("词")
    }
}

/// Three-bar active playing indicator (`ılı`) matching `.playing-bars` in `PlaybackQueueDrawer.css`.
#[derive(IntoElement)]
pub struct PlayingBarsIndicator {
    paused: bool,
    color: Option<Hsla>,
}

impl PlayingBarsIndicator {
    pub fn new(paused: bool) -> Self {
        Self {
            paused,
            color: None,
        }
    }

    pub fn color(mut self, color: impl Into<Hsla>) -> Self {
        self.color = Some(color.into());
        self
    }
}

impl RenderOnce for PlayingBarsIndicator {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let fg = self.color.unwrap_or_else(|| {
            ActiveThemeState::try_global(cx)
                .map(|t| t.palette.primary)
                .unwrap_or_else(|| hsla_from_rgb_u8(59, 130, 246, 1.0))
        });
        let heights = if self.paused {
            [4.5, 4.5, 4.5]
        } else {
            [7.5, 13.5, 10.0]
        };

        div()
            .flex()
            .items_end()
            .justify_center()
            .gap(px(2.5))
            .h(px(14.0))
            .child(div().w(px(3.0)).h(px(heights[0])).rounded(px(999.0)).bg(fg))
            .child(div().w(px(3.0)).h(px(heights[1])).rounded(px(999.0)).bg(fg))
            .child(div().w(px(3.0)).h(px(heights[2])).rounded(px(999.0)).bg(fg))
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
