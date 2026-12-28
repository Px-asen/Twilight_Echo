//! Color of a locally resolved cover, shared by the HiFi deck and its controls.
use gpui::{ImageSource, Resource};
use image::imageops::{FilterType, resize};

pub(crate) fn read(url: &str) -> Option<image::DynamicImage> {
    Some(match twilight_ui::resolve_image_source(url) {
        ImageSource::Resource(Resource::Path(path)) => image::ImageReader::open(path.as_ref())
            .ok()?
            .with_guessed_format()
            .ok()?
            .decode()
            .ok()?,
        ImageSource::Image(image) => image::load_from_memory(&image.bytes).ok()?,
        _ => return None,
    })
}
pub(crate) fn fluid_cover(
    url: &str,
    tone: twilight_gpu_fx::MaterialTone,
) -> Option<std::sync::Arc<twilight_gpu_fx::MasteredFluidCover>> {
    let im = read(url)?.into_rgba8();
    twilight_gpu_fx::master_fluid_cover_cached(url, Some(&im), tone, "#3567b5").ok()
}
/// Backdrop colours of the Apple Music style page. A track without a cover uses the same artwork
/// that page draws in its place.
pub(crate) fn drift_cover(url: Option<&str>) -> Option<twilight_gpu_fx::cover_drift::DriftCover> {
    let image = match url.filter(|s| !s.is_empty()) {
        Some(url) => read(url)?,
        None => {
            let art = twilight_pages::playing_music::stage::default_cover_bytes(false);
            image::load_from_memory(art).ok()?
        }
    };
    Some(twilight_gpu_fx::cover_drift::DriftCover::from_rgba(&image.into_rgba8()))
}
pub(crate) fn dominant_color(url: &str) -> Option<u32> {
    let image = read(url)?;
    let pixels = resize(&image.to_rgba8(), 50, 50, FilterType::Triangle);
    let mut counts = [0u16; 1728];
    let mut first_seen = Vec::new();
    for pixel in pixels.pixels() {
        let [r, g, b, a] = pixel.0;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        if a < 128 || max - min < 15 || max < 40 || min > 220 {
            continue;
        }
        let bin = |x| x as usize * 11 / 255;
        let key = bin(r) * 144 + bin(g) * 12 + bin(b);
        if counts[key] == 0 {
            first_seen.push(key);
        }
        counts[key] += 1;
    }
    // On a tie the renderer keeps the first bucket it saw.
    let key = first_seen.into_iter().rev().max_by_key(|&i| counts[i])?;
    let ch = |i: usize| ((i * 255 + 5) / 11) as u32;
    Some((ch(key / 144) << 16) | (ch(key / 12 % 12) << 8) | ch(key % 12))
}
