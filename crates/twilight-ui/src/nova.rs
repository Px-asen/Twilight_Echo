//! The live Nova look, readable from pure drawing helpers.
//!
//! Colours (paper, ink, a fixed accent) are written straight into the theme tokens by
//! [`crate::ActiveThemeState`]. Everything else Nova draws by hand — halftone dots,
//! radii, the two typefaces, motion pace — reads the factors published here. The
//! global theme publishes after every update, so helpers never need a `cx`.
//! Every factor is `1.0` (or the stock value) until a look is published.

use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};

use gpui::{FontWeight, Hsla, Pixels, SharedString, px};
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
