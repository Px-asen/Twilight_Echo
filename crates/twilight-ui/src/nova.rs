//! The live Nova look, readable from pure drawing helpers.
//!
//! Colours (paper, ink, a fixed accent) are written straight into the theme tokens by
//! [`crate::ActiveThemeState`]. Everything else Nova draws by hand — halftone dots,
//! radii, the two typefaces, motion pace — reads the factors published here. The
//! global theme publishes after every update, so helpers never need a `cx`.
//! Every factor is `1.0` (or the stock value) until a look is published.

use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};

use gpui::{FontWeight, Hsla, Pixels, Rgba, SharedString, px};
use parking_lot::RwLock;
use twilight_theme::{
    NOVA_FONT_HEI, NOVA_FONT_NUM, NOVA_FULL_WIDTH, NOVA_STOCK_WIDTH, NovaAccentSource, NovaLook, NovaPuckStyle,
    NovaSidebarFill,
};

struct Factor(AtomicU32);

impl Factor {
    const fn one() -> Self {
        Self(AtomicU32::new(0x3f80_0000))
    }
    const fn zero() -> Self {
        Self(AtomicU32::new(0))
    }
    fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Relaxed))
    }
    fn set(&self, value: f32) {
        self.0.store(value.to_bits(), Relaxed);
    }
}

static RADIUS: Factor = Factor::one();
static DOT_SIZE: Factor = Factor::one();
static DOT_DENSITY: Factor = Factor::one();
static TEXT: Factor = Factor::one();
static MOTION: Factor = Factor::one();
static CHROMA: Factor = Factor::one();
static TINT: Factor = Factor::one();
static CONTRAST: Factor = Factor::one();
static HAIRLINE: Factor = Factor::one();
static SHEET: Factor = Factor::one();
static TITLE: Factor = Factor::one();
static LEADING: Factor = Factor::one();
static WEIGHT: Factor = Factor::zero();
/// Content width relative to the stock column; `0` means the column fills the window.
static WIDTH: Factor = Factor::one();
static MARGIN: Factor = Factor::one();
static SPACING: Factor = Factor::one();
static ROW: Factor = Factor::one();
static COVER: Factor = Factor::one();
static SIDEBAR_WIDTH: Factor = Factor::one();

const HALFTONE: u8 = 1;
const ENTRANCE: u8 = 2;
const AMBIENT: u8 = 4;
static FLAGS: AtomicU8 = AtomicU8::new(HALFTONE | ENTRANCE | AMBIENT);
static SIDEBAR: AtomicU8 = AtomicU8::new(0);
static PUCK: AtomicU8 = AtomicU8::new(0);
static REVISION: AtomicU64 = AtomicU64::new(0);
static LIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct Faces {
    hei: SharedString,
    num: SharedString,
    accent: Option<[Hsla; 2]>,
}

static FACES: RwLock<Option<Faces>> = RwLock::new(None);

fn hex_hsla(value: &str) -> Option<Hsla> {
    let raw = value.trim().trim_start_matches('#');
    if raw.len() != 6 {
        return None;
    }
    u32::from_str_radix(raw, 16).ok().map(|v| gpui::rgb(v).into())
}

/// Publishes the look Nova pages should draw with; `None` restores the stock look.
pub fn publish(look: Option<&NovaLook>) {
    LIVE.store(look.is_some(), Relaxed);
    let stock = NovaLook::default();
    let look = look.unwrap_or(&stock);
    RADIUS.set(look.radius);
    DOT_SIZE.set(look.dot_size);
    DOT_DENSITY.set(look.dot_density.max(0.1));
    TEXT.set(look.text_scale);
    MOTION.set(look.motion.max(0.1));
    CHROMA.set(look.chroma);
    TINT.set(look.cover_tint);
    CONTRAST.set(look.contrast);
    HAIRLINE.set(look.hairline);
    SHEET.set(look.sheet);
    TITLE.set(look.title_scale);
    LEADING.set(look.leading);
    WEIGHT.set(look.weight);
    WIDTH.set(if look.content_width >= NOVA_FULL_WIDTH { 0. } else { look.content_width / NOVA_STOCK_WIDTH });
    MARGIN.set(look.margin);
    SPACING.set(look.spacing);
    ROW.set(look.row_height);
    COVER.set(look.cover_scale);
    SIDEBAR_WIDTH.set(look.sidebar_width);
    let mut flags = 0;
    if look.halftone {
        flags |= HALFTONE;
    }
    if look.entrance {
        flags |= ENTRANCE;
    }
    if look.ambient {
        flags |= AMBIENT;
    }
    FLAGS.store(flags, Relaxed);
    SIDEBAR.store(look.sidebar as u8, Relaxed);
    PUCK.store(look.puck as u8, Relaxed);
    let accent = (look.accent_source == NovaAccentSource::Fixed)
        .then(|| {
            let light = hex_hsla(&look.accent.light)?;
            let dark = hex_hsla(&look.accent.dark).unwrap_or(light);
            Some([light, dark])
        })
        .flatten();
    let hei = if look.font_hei.trim().is_empty() { NOVA_FONT_HEI } else { look.font_hei.trim() };
    let num = if look.font_num.trim().is_empty() { NOVA_FONT_NUM } else { look.font_num.trim() };
    *FACES.write() = Some(Faces { hei: SharedString::from(hei.to_string()), num: SharedString::from(num.to_string()), accent });
    REVISION.fetch_add(1, Relaxed);
}

/// Whether the global theme currently draws the Nova edition (its look is live).
pub fn live() -> bool {
    LIVE.load(Relaxed)
}

/// Changes whenever a look is published; caches keyed on look-derived values use it.
pub fn revision() -> u64 {
    REVISION.load(Relaxed)
}

/// Scales a stock corner radius.
pub fn radius(stock: f32) -> f32 {
    stock * RADIUS.get()
}

/// [`radius`] in pixels, for `.rounded(nova::rad(12.))`.
pub fn rad(stock: f32) -> Pixels {
    px(radius(stock))
}

/// Scales a stock halftone dot diameter or radius.
pub fn dot(stock: f32) -> f32 {
    stock * DOT_SIZE.get()
}

/// Scales a stock halftone grid pitch (denser look → smaller pitch).
pub fn pitch(stock: f32) -> f32 {
    stock / DOT_DENSITY.get()
}

pub fn halftone() -> bool {
    FLAGS.load(Relaxed) & HALFTONE != 0
}

/// Scales a stock text size.
pub fn text(stock: f32) -> f32 {
    stock * TEXT.get()
}

/// Scales a stock display-headline size, on top of [`text`] (pass the stock size, then
/// let the text helper apply [`text`]): `hei(nova::title(40.), ..)`.
pub fn title(stock: f32) -> f32 {
    stock * TITLE.get()
}

/// Scales a stock line-height ratio, e.g. `size * nova::leading(1.45)`.
pub fn leading(stock: f32) -> f32 {
    stock * LEADING.get()
}

/// Shifts a stock font weight by the published weight offset.
pub fn weight(stock: FontWeight) -> FontWeight {
    let shift = WEIGHT.get();
    if shift == 0. { stock } else { FontWeight((stock.0 + shift).clamp(100., 900.)) }
}

/// The widest a page column grows, from its stock cap (usually 1440). A look that fills
/// the window returns a cap no window reaches.
pub fn column(stock: f32) -> f32 {
    let k = WIDTH.get();
    if k <= 0. { 100_000. } else { stock * k }
}

/// Scales a stock page side margin.
pub fn margin(stock: f32) -> f32 {
    stock * MARGIN.get()
}

/// Scales a stock vertical gap between page blocks.
pub fn space(stock: f32) -> f32 {
    stock * SPACING.get()
}

/// Scales a stock list row height, rounded to whole pixels so row strides stay exact.
pub fn row(stock: f32) -> f32 {
    (stock * ROW.get()).round()
}

/// Scales a stock cover or grid tile size.
pub fn tile(stock: f32) -> f32 {
    stock * COVER.get()
}

/// Scales the stock sidebar width.
pub fn sidebar_width(stock: f32) -> f32 {
    (stock * SIDEBAR_WIDTH.get()).round()
}

pub fn hei() -> SharedString {
    FACES.read().as_ref().map(|f| f.hei.clone()).unwrap_or(SharedString::new_static(NOVA_FONT_HEI))
}

pub fn num() -> SharedString {
    FACES.read().as_ref().map(|f| f.num.clone()).unwrap_or(SharedString::new_static(NOVA_FONT_NUM))
}

/// Motion pace; `2.0` plays every Nova animation twice as fast.
pub fn pace() -> f32 {
    MOTION.get()
}

/// Scales a stock duration in seconds by the pace.
pub fn secs(stock: f32) -> f32 {
    stock / pace()
}

/// Page entrance choreography.
pub fn entrance() -> bool {
    FLAGS.load(Relaxed) & ENTRANCE != 0
}

/// Ambient loops: spinning records, drifting fields.
pub fn ambient() -> bool {
    FLAGS.load(Relaxed) & AMBIENT != 0
}

/// Colour-field and wash saturation.
pub fn chroma() -> f32 {
    CHROMA.get()
}

/// How far cover hues tint the paper.
pub fn tint() -> f32 {
    TINT.get()
}

/// Strength of secondary text: scales the stock `ink → paper` mix amount.
pub fn contrast() -> f32 {
    CONTRAST.get()
}

/// Mix amount toward paper for secondary text that stock Nova mixes by `stock`.
pub fn mute(stock: f32) -> f32 {
    (stock / CONTRAST.get()).clamp(0.02, 0.9)
}

/// Hairline opacity from a stock opacity.
pub fn hair(stock: f32) -> f32 {
    (stock * HAIRLINE.get()).clamp(0., 1.)
}

/// Opacity of page paper; below `1` the wallpaper shows through.
pub fn sheet() -> f32 {
    SHEET.get()
}

/// A page's paper colour at the published sheet opacity.
pub fn paper(page: Hsla) -> Hsla {
    page.opacity(SHEET.get())
}

/// Page scrollports never tint the window's wallpaper. Paper samples and
/// deliberately tinted surfaces still use the user's regular paper setting.
pub fn page_paper(page: Hsla, w: &gpui::Window, cx: &gpui::App) -> Hsla {
    if crate::ActiveThemeState::nova_wallpaper(w, cx).is_some() {
        gpui::transparent_black()
    } else {
        paper(page)
    }
}

#[derive(Clone, Copy)]
pub struct Wallpaper<'a> {
    pub bitmap: Option<&'a twilight_gpu_fx::WallpaperImageBitmap>,
    pub effect: twilight_theme::AppBackgroundEffect,
    pub ground: Hsla,
    pub size: [f32; 2],
}

#[derive(Clone, Copy)]
pub struct WallpaperInk {
    pub light: bool,
    pub ink: Hsla,
    pub backing: Hsla,
    /// Low-saturation average of the sampled wallpaper region.
    pub surface: Hsla,
}

impl WallpaperInk {
    /// Turn the sampled wallpaper into a restrained glass surface.
    ///
    /// The wallpaper supplies the hue and a little of the value, while the
    /// surface itself stays close to a neutral material so bright artwork does
    /// not turn the whole settings chrome into a saturated colour block.
    pub fn glass_surface(self) -> Hsla {
        let mut color = self.surface;
        color.s = (color.s * 0.18).clamp(0.0, 0.14);
        if self.light {
            color.l = (color.l * 0.68).clamp(0.12, 0.34);
            color.a = 0.46;
        } else {
            color.l = (color.l + (1.0 - color.l) * 0.45).clamp(0.70, 0.92);
            color.a = 0.34;
        }
        color
    }
}

impl Wallpaper<'_> {
    /// Navigation follows the window tone unless the user chose a text color.
    /// Use the sampled artwork for the hue and the contrast needed under the ink.
    pub fn navigation_ink(mut self, bounds: [f32; 4], dark: bool) -> Option<WallpaperInk> {
        use twilight_theme::BackgroundTextTone;
        if self.effect.text_tone == BackgroundTextTone::Theme {
            self.effect.text_tone = if dark { BackgroundTextTone::Light } else { BackgroundTextTone::Dark };
        }
        let mut sample = self.ink(bounds)?;
        let mut fill = sample.surface;
        fill.s = (fill.s * 0.35).min(0.24);
        fill.l = if sample.light { 0.14 } else { 0.94 };
        fill.a = if sample.light {
            0.32 + 0.55 * sample.backing.a
        } else {
            0.30 + 0.46 * sample.backing.a
        };
        sample.backing = fill;
        Some(sample)
    }

    /// Sample a small fixed grid at the shader's cover/zoom coordinates.
    /// Use the tails, not just the mean: a white stroke on dark fabric can
    /// disappear behind a caption even when its neighbourhood is dark.
    pub fn ink(&self, [x, y, width, height]: [f32; 4]) -> Option<WallpaperInk> {
        use twilight_theme::BackgroundTextTone;
        let bitmap = self.bitmap?;
        let (iw, ih) = (bitmap.width as usize, bitmap.height as usize);
        let [vw, vh] = self.size;
        if iw == 0 || ih == 0 || vw <= 0. || vh <= 0. {
            return None;
        }
        let fx = self.effect;
        let scale = (vw / iw as f32).max(vh / ih as f32) * (fx.scale as f32).max(1.);
        let coord = |v: f32, size: f32, n: usize, pos: f64| {
            ((v + (n as f32 * scale - size) * (pos / 100.) as f32) / scale)
                .clamp(0., (n - 1) as f32) as usize
        };
        static LINEAR: std::sync::LazyLock<[f32; 256]> = std::sync::LazyLock::new(|| {
            std::array::from_fn(|i| {
                let c = i as f32 / 255.;
                if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
            })
        });
        let base: gpui::Rgba = self.ground.into();
        let mut samples = [0.; 64];
        let mut color_sum = [0.; 3];
        for j in 0..4 {
            let row = coord(y + height * (j as f32 + 0.5) / 4., vh, ih, fx.position_y);
            for i in 0..16 {
                let col = coord(x + width * (i as f32 + 0.5) / 16., vw, iw, fx.position_x);
                let offset = (row * iw + col) * 4;
                let p = bitmap.rgba_pixels.get(offset..offset + 4)?;
                let alpha = fx.opacity as f32 * 0.01 * p[3] as f32 / 255.;
                let channel = |v: u8, bg: f32| {
                    let c = v as f32 * alpha + bg * 255. * (1. - alpha);
                    LINEAR[c.round().clamp(0., 255.) as usize]
                };
                let rgb = [
                    channel(p[0], base.r),
                    channel(p[1], base.g),
                    channel(p[2], base.b),
                ];
                color_sum[0] += rgb[0];
                color_sum[1] += rgb[1];
                color_sum[2] += rgb[2];
                samples[j * 16 + i] = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
            }
        }
        let (lower, median, upper) = samples.select_nth_unstable_by(31, f32::total_cmp);
        let light = match fx.text_tone {
            BackgroundTextTone::Light => true,
            BackgroundTextTone::Dark => false,
            BackgroundTextTone::Theme => *median < 0.2,
        };
        let dark: Hsla = gpui::rgb(0x0b101c).into();
        let (ink, backing) = if light {
            let peak = upper.iter().copied().fold(0.14, f32::max);
            let alpha = (1. - (0.14 / peak).sqrt()).min(0.66);
            (Hsla::white(), dark.opacity(alpha))
        } else {
            let floor = lower.iter().copied().fold(1., f32::min);
            let alpha = ((0.52 - floor.sqrt()) * 1.25).clamp(0., 0.68);
            (dark, Hsla::white().opacity(alpha))
        };
        let to_srgb = |v: f32| {
            if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1. / 2.4) - 0.055 }
        };
        let surface: Hsla = Rgba {
            r: to_srgb(color_sum[0] / 64.),
            g: to_srgb(color_sum[1] / 64.),
            b: to_srgb(color_sum[2] / 64.),
            a: 1.,
        }.into();
        Some(WallpaperInk { light, ink, backing, surface })
    }
}

/// The user's fixed accent for this tone, `None` when the accent follows cover art.
pub fn fixed_accent(dark: bool) -> Option<Hsla> {
    FACES.read().as_ref().and_then(|f| f.accent).map(|pair| pair[usize::from(dark)])
}

pub fn sidebar() -> NovaSidebarFill {
    match SIDEBAR.load(Relaxed) {
        1 => NovaSidebarFill::Paper,
        2 => NovaSidebarFill::Tint,
        _ => NovaSidebarFill::Clear,
    }
}

pub fn puck() -> NovaPuckStyle {
    match PUCK.load(Relaxed) {
        1 => NovaPuckStyle::Solid,
        2 => NovaPuckStyle::Outline,
        _ => NovaPuckStyle::Print,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wallpaper_column_follows_theme_unless_ink_is_explicit() {
        let bitmap = twilight_gpu_fx::wallpaper_backdrop::WallpaperImageBitmap {
            cache_key: "column".into(),
            width: 2,
            height: 1,
            rgba_pixels: vec![0, 0, 0, 255, 255, 255, 255, 255].into(),
        };
        let mut wall = Wallpaper {
            bitmap: Some(&bitmap), effect: Default::default(), size: [400., 200.], ground: Hsla::white(),
        };
        wall.effect.opacity = 100.;
        let day = wall.navigation_ink([0., 0., 400., 200.], false).unwrap();
        let night = wall.navigation_ink([0., 0., 400., 200.], true).unwrap();
        assert!(!day.light && night.light);
        assert!(day.backing.l * day.backing.a > 0.5);
        assert!(1. - (1. - night.backing.l) * night.backing.a < 0.46);
        assert!(night.backing.a < 0.75 && day.backing.a < 0.75);
        wall.effect.text_tone = twilight_theme::BackgroundTextTone::Light;
        assert!(wall.navigation_ink([0., 0., 400., 200.], false).unwrap().light);
        wall.effect.text_tone = twilight_theme::BackgroundTextTone::Dark;
        assert!(!wall.navigation_ink([0., 0., 400., 200.], true).unwrap().light);
    }

    #[test]
    fn stock_look_is_identity() {
        publish(None);
        assert_eq!(radius(12.), 12.);
        assert_eq!(dot(2.4), 2.4);
        assert_eq!(pitch(6.), 6.);
        assert_eq!(text(14.), 14.);
        assert_eq!(secs(0.26), 0.26);
        assert_eq!(mute(0.42), 0.42);
        assert_eq!(column(1440.), 1440.);
        assert_eq!(margin(24.), 24.);
        assert_eq!(space(28.), 28.);
        assert_eq!(row(64.), 64.);
        assert_eq!(tile(180.), 180.);
        assert_eq!(title(40.), 40.);
        assert_eq!(leading(1.45), 1.45);
        assert_eq!(weight(FontWeight::BOLD), FontWeight::BOLD);
        assert!(halftone() && entrance() && ambient());
        assert!(fixed_accent(false).is_none());
        assert_eq!(hei().as_ref(), NOVA_FONT_HEI);
    }
}

/// Opens the Nova theme editor again from the classic workshop. The app installs it
/// when it has a Nova editor; the workshop offers the way back only while it exists.
pub struct OpenNovaStudio(pub std::rc::Rc<dyn Fn(&mut gpui::App)>);

impl gpui::Global for OpenNovaStudio {}
