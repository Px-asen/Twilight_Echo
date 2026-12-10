//! The drawer's two corner glows and translucent vertical wash, shared across
//! its tabs. The texture is static; the track's moving backdrop remains behind it.
use gpui::{Image, ImageFormat};
use std::sync::{Arc, LazyLock};
pub(crate) fn surface(glass: bool, dark: bool) -> Arc<Image> {
    static SURFACES: LazyLock<[Arc<Image>; 3]> = LazyLock::new(|| {
        [
            make("#ffffff", 0.92, "#f8fafc", 0.96, 0.14, 0.06),
            make("#101010", 0.97, "#0a0a0e", 0.98, 0.12, 0.08),
            make("#0f172a", 0.94, "#020617", 0.96, 0.16, 0.10),
        ]
    });
    SURFACES[if glass { 2 } else { usize::from(dark) }].clone()
}
fn make(top: &str, ta: f32, bottom: &str, ba: f32, cyan: f32, violet: f32) -> Arc<Image> {
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="240" viewBox="0 0 100 100" preserveAspectRatio="none"><defs>
 <linearGradient id="base" x1="0" y1="0" x2="0" y2="1" gradientUnits="objectBoundingBox"><stop stop-color="{top}" stop-opacity="{ta}"/><stop offset="1" stop-color="{bottom}" stop-opacity="{ba}"/></linearGradient>
 <radialGradient id="cool" gradientUnits="userSpaceOnUse" cx="0" cy="0" r="1" gradientTransform="translate(100 -5) scale(80 45)"><stop stop-color="#38bdf8" stop-opacity="{cyan}"/><stop offset=".52" stop-color="#38bdf8" stop-opacity="0"/></radialGradient>
 <radialGradient id="violet" gradientUnits="userSpaceOnUse" cx="0" cy="0" r="1" gradientTransform="translate(0 100) scale(55 35)"><stop stop-color="#6366f1" stop-opacity="{violet}"/><stop offset=".48" stop-color="#6366f1" stop-opacity="0"/></radialGradient></defs>
 <rect width="100" height="100" fill="url(#base)"/><rect width="100" height="100" fill="url(#violet)"/><rect width="100" height="100" fill="url(#cool)"/></svg>"##
    );
    Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
}
