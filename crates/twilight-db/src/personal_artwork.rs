//! Personal metadata bitmaps retain their original bytes. No provider, music-file grant or cover cache is involved.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{ImageDecoder, ImageFormat};
use serde::{Deserialize, Serialize};
use std::{fmt, io::Cursor, sync::Arc};
pub const MAX_BYTES: usize = 2 * 1024 * 1024;
pub const FILE_TYPE_ERROR: &str = "请选择不超过 2 MiB 的静态 PNG、JPEG 或 WebP 图片。";
const INVALID: &str = "图片无法解码，请选择有效的静态位图。";

#[derive(Clone, PartialEq, Eq)]
pub struct Bitmap(Arc<Validated>);
#[derive(PartialEq, Eq)]
struct Validated {
    url: String,
    width: u32,
    height: u32,
    thumbnail: Vec<u8>,
}
impl fmt::Debug for Bitmap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Bitmap")
            .field("width", &self.width())
            .field("height", &self.height())
            .finish_non_exhaustive()
    }
}
impl Serialize for Bitmap {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.data_url())
    }
}
impl<'de> Deserialize<'de> for Bitmap {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::from_data_url(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArtworkEdit {
    Value(Option<Bitmap>),
    Clear,
    Reset,
}

impl Bitmap {
    pub fn data_url(&self) -> &str {
        &self.0.url
    }
    pub fn width(&self) -> u32 {
        self.0.width
    }
    pub fn height(&self) -> u32 {
        self.0.height
    }
    pub fn thumbnail(&self) -> &[u8] {
        &self.0.thumbnail
    }
    pub fn from_data_url(url: &str) -> Result<Self, &'static str> {
        let (mime, bytes) = decode_url(url).ok_or(INVALID)?;
        Self::decode(&bytes, mime)
    }
    pub fn decode(bytes: &[u8], mime: &str) -> Result<Self, &'static str> {
        if bytes.is_empty() || bytes.len() > MAX_BYTES {
            return Err(FILE_TYPE_ERROR);
        }
        let format = static_container(bytes, mime).ok_or(INVALID)?;
        let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        reader.limits(limits);
        let mut decoder = reader.into_decoder().map_err(|_| INVALID)?;
        let (width, height) = decoder.dimensions();
        if !bounded(width, height) {
            return Err(INVALID);
        }
        let orientation = decoder.orientation().map_err(|_| INVALID)?;
        if width != height && orientation.to_exif() >= 5 {
            return Err(INVALID);
        }
        let mut pixels = image::DynamicImage::from_decoder(decoder).map_err(|_| INVALID)?;
        pixels.apply_orientation(orientation);
        // Only the small staged preview goes to the renderer. The persisted file is never re-encoded.
        let mut thumbnail = Cursor::new(Vec::new());
        pixels
            .thumbnail(288, 360)
            .write_to(&mut thumbnail, ImageFormat::Png)
            .map_err(|_| INVALID)?;
        Ok(Self(Arc::new(Validated {
            url: format!("data:{mime};base64,{}", STANDARD.encode(bytes)),
            width,
            height,
            thumbnail: thumbnail.into_inner(),
        })))
    }
}
fn bounded(w: u32, h: u32) -> bool {
    (1..=8192).contains(&w)
        && (1..=8192).contains(&h)
        && u64::from(w) * u64::from(h) <= 32 * 1024 * 1024
}
fn decode_url(s: &str) -> Option<(&str, Vec<u8>)> {
    if s.len() > MAX_BYTES.div_ceil(3) * 4 + 32 {
        return None;
    }
    let (mime, b64) = s.strip_prefix("data:")?.split_once(";base64,")?;
    if !matches!(mime, "image/png" | "image/jpeg" | "image/webp") || b64.is_empty() {
        return None;
    }
    // STANDARD requires canonical padding and rejects non-zero trailing bits.
    let bytes = STANDARD.decode(b64).ok()?;
    (bytes.len() <= MAX_BYTES).then_some((mime, bytes))
}
// As in the original shared/DB parser, imported images need a complete static container.
// File selection additionally decodes all pixels before the draft can be saved.
pub(crate) fn valid_import(s: &str) -> bool {
    decode_url(s).is_some_and(|(mime, b)| {
        static_container(&b, mime)
            .and_then(|f| {
                image::ImageReader::with_format(Cursor::new(&b), f)
                    .into_dimensions()
                    .ok()
            })
            .is_some_and(|(w, h)| bounded(w, h))
    })
}
fn static_container(b: &[u8], mime: &str) -> Option<ImageFormat> {
    match mime {
        "image/png" => {
            if b.len() < 45 || b.get(..16)? != b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR" {
                return None;
            }
            if !bounded(
                u32::from_be_bytes(b[16..20].try_into().ok()?),
                u32::from_be_bytes(b[20..24].try_into().ok()?),
            ) {
                return None;
            }
            let mut pos = 8;
            let mut idat = false;
            while pos + 12 <= b.len() {
                let n = u32::from_be_bytes(b[pos..pos + 4].try_into().ok()?) as usize;
                let t = &b[pos + 4..pos + 8];
                pos = pos.checked_add(12 + n)?;
                if pos > b.len() || t == b"acTL" {
                    return None;
                }
                idat |= t == b"IDAT" && n > 0;
                if t == b"IEND" {
                    return (n == 0 && pos == b.len() && idat).then_some(ImageFormat::Png);
                }
            }
            None
        }
        "image/jpeg" => {
            if b.len() < 12 || !b.starts_with(&[255, 216]) || !b.ends_with(&[255, 217]) {
                return None;
            }
            let mut i = 2;
            let mut sof = false;
            while i + 4 < b.len() {
                if b[i] != 255 {
                    return None;
                }
                while b.get(i) == Some(&255) {
                    i += 1
                }
                let marker = *b.get(i)?;
                i += 1;
                if marker == 217 {
                    return None;
                }
                if marker == 1 || (208..=215).contains(&marker) {
                    continue;
                }
                let len = u16::from_be_bytes(b.get(i..i + 2)?.try_into().ok()?) as usize;
                if len < 2 || i + len > b.len() {
                    return None;
                }
                if marker == 218 {
                    return (sof && len >= 6 && i + len < b.len() - 2).then_some(ImageFormat::Jpeg);
                }
                if matches!(marker,192..=195|197..=199|201..=203|205..=207) {
                    if sof || len < 8 {
                        return None;
                    }
                    let dim = |at| u32::from(u16::from_be_bytes([b[at], b[at + 1]]));
                    if !bounded(dim(i + 5), dim(i + 3)) {
                        return None;
                    }
                    sof = true;
                }
                i += len
            }
            None
        }
        "image/webp" => {
            if b.len() < 30
                || &b[..4] != b"RIFF"
                || &b[8..12] != b"WEBP"
                || u32::from_le_bytes(b[4..8].try_into().ok()?) as usize != b.len() - 8
            {
                return None;
            }
            let mut pos = 12;
            let mut pixels = None;
            let mut canvas = None;
            while pos + 8 <= b.len() {
                let t = &b[pos..pos + 4];
                let n = u32::from_le_bytes(b[pos + 4..pos + 8].try_into().ok()?) as usize;
                let start = pos + 8;
                let v = b.get(start..start + n)?;
                pos = start + n + n % 2;
                if pos > b.len() {
                    return None;
                }
                let size = match t {
                    b"VP8X" => {
                        if n != 10 || v[0] & 2 != 0 {
                            return None;
                        }
                        let dim = |i| 1 + u32::from_le_bytes([v[i], v[i + 1], v[i + 2], 0]);
                        canvas = Some((dim(4), dim(7)));
                        None
                    }
                    b"ANIM" | b"ANMF" => return None,
                    b"VP8L" if n > 5 && v[0] == 47 => {
                        let packed = u32::from_le_bytes(v[1..5].try_into().ok()?);
                        Some((1 + (packed & 0x3fff), 1 + ((packed >> 14) & 0x3fff)))
                    }
                    b"VP8 " if n > 10 && v[3..6] == [157, 1, 42] => {
                        let dim = |i| u32::from(u16::from_le_bytes([v[i], v[i + 1]]) & 0x3fff);
                        Some((dim(6), dim(8)))
                    }
                    _ => None,
                };
                if let Some(size) = size
                    && pixels.replace(size).is_some()
                {
                    return None;
                }
            }
            (pos == b.len()
                && pixels.is_some_and(|(w, h)| bounded(w, h))
                && (canvas.is_none() || canvas == pixels))
                .then_some(ImageFormat::WebP)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn encoded(fmt: ImageFormat) -> Vec<u8> {
        let mut b = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(96, 64, image::Rgb([239, 171, 88]))
            .write_to(&mut b, fmt)
            .unwrap();
        b.into_inner()
    }
    #[test]
    fn preserves_all_supported_formats_and_rejects_mime_substitution() {
        for (mime, fmt) in [
            ("image/png", ImageFormat::Png),
            ("image/jpeg", ImageFormat::Jpeg),
            ("image/webp", ImageFormat::WebP),
        ] {
            let b = encoded(fmt);
            let x = Bitmap::decode(&b, mime).unwrap();
            assert_eq!((x.width(), x.height()), (96, 64));
            assert_eq!(decode_url(x.data_url()).unwrap().1, b);
            assert_eq!(Bitmap::from_data_url(x.data_url()).unwrap(), x);
            assert!(valid_import(x.data_url()));
            assert!(image::load_from_memory(x.thumbnail()).is_ok());
            assert!(
                Bitmap::decode(
                    &b,
                    if mime == "image/jpeg" {
                        "image/png"
                    } else {
                        "image/jpeg"
                    }
                )
                .is_err()
            );
            assert!(Bitmap::decode(&b[..b.len() - 1], mime).is_err());
        }
    }
    #[test]
    fn rejects_animated_incomplete_oversized_and_undecodable_inputs() {
        let png = encoded(ImageFormat::Png);
        let mut animated = png.clone();
        animated.splice(
            33..33,
            b"\0\0\0\x08acTL\0\0\0\x02\0\0\0\0\0\0\0\0".iter().copied(),
        );
        assert!(Bitmap::decode(&animated, "image/png").is_err());
        let mut webp = encoded(ImageFormat::WebP);
        webp.splice(
            12..12,
            b"VP8X\x0a\0\0\0\x02\0\0\0\x5f\0\0\x3f\0\0".iter().copied(),
        );
        let n = (webp.len() as u32 - 8).to_le_bytes();
        webp[4..8].copy_from_slice(&n);
        assert!(Bitmap::decode(&webp, "image/webp").is_err());
        let mut broken = png.clone();
        let i = broken.windows(4).position(|v| v == b"IDAT").unwrap();
        broken[i + 4] ^= 0xff;
        assert!(Bitmap::decode(&broken, "image/png").is_err());
        for (w, h) in [(8193u32, 1u32), (8192, 4097), (0, 1)] {
            let mut b = png.clone();
            b[16..20].copy_from_slice(&w.to_be_bytes());
            b[20..24].copy_from_slice(&h.to_be_bytes());
            assert!(static_container(&b, "image/png").is_none());
        }
        assert!(bounded(8192, 4096));
        let mut trailing = png.clone();
        trailing.push(0);
        assert!(Bitmap::decode(&trailing, "image/png").is_err());
        assert!(decode_url("data:image/png;base64,/x==").is_none());
        assert!(decode_url("data:image/png;base64,AA").is_none());
        assert!(Bitmap::decode(&vec![0u8; MAX_BYTES + 1], "image/png").is_err());
    }
}
