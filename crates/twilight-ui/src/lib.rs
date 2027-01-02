//! Shared GPUI design-system primitives, typography, icons, GPU shader surfaces,
//! overlays, virtualization, and themed controls for Twilight Echo.

pub const PRODUCT_NAME: &str = "TwilightEcho Nova";

pub mod audit;
pub mod surface_motion;
pub mod name_entry_motion;
pub mod content_switch;
pub mod css_motion;
pub mod appearance_skin;
pub mod workshop_decoration;
pub mod control_clock;
pub mod controls;
mod settings_switch_motion;
pub mod cover_art;
pub mod dialog_motion;
pub mod presence_motion;
pub mod cover_sampling;
pub mod playback_surface_motion;
pub mod gpu_surfaces;
pub mod icons;
pub mod local_record;
pub mod locale;
pub mod lyric_text;
pub mod tracked_glyphs;
pub mod marquee;
pub mod liquid_environment;
mod icons_prime_data;
pub mod overlays;
pub mod native_style_paint;
pub mod native_style_scope;
mod native_style_surface;
pub use native_style_surface::css_background;
pub use native_style_surface::linear_gradient_layer;
pub mod settings_text_input;
pub mod theme_cx;
pub mod nova;
pub mod theme_assets;
mod window_theme;
pub mod virtual_list;
pub mod workspaces;
pub mod edition;
pub use edition::{ClassicFrontend, classic_frontend};

pub use twilight_gpu_fx::LiquidGlassProfile;
pub use twilight_theme::{ThemeMode, ThemeTokenOverrides};

pub use controls::{
    BohrButton, BohrButtonSize, BohrButtonVariant, BohrIconButton, BohrInput, BohrSelect,
    BohrSlider, BohrSwitch, BohrSwitchSize, CoverImg, EditableRangeValue, ExplicitBadge,
    OverlayScrollbar, ProgressScrubBar, SearchField, SelectOption, compute_scrollbar_thumb,
    normalize_range_value, range_value_to_ratio, ratio_to_range_value, step_precision,
};
pub use cover_art::{HeroDeckVariant, hero_deck_image_source};
pub use gpu_surfaces::{
    BackdropBlur, FluidBackdropView, LiquidGlassBox, LyricFxLine, LyricFxLineSurface,
    LyricFxLineSurfaceState, LyricLineSprings, LyricLineState, LyricWordGpuBitmap, MvVideoView,
    fallback_fluid_cover_for_theme,
};
pub use icons::{
    DesktopLyricsBadge, PlayingBarsIndicator, ThemeIcon, decode_data_uri_asset, phosphor_glyph_svg,
    resolve_image_source, theme_icon_svg, ui_svg_icon, ui_svgs,
};
pub use locale::{ActiveLocaleState, UiLocale, l, pick};
pub use overlays::{
    ContextMenuEntry, ContextMenuOverlay, ModalDialogShell, PopoverSurface, SmoothedValue,
    ToastBanner, ToastKind,
};
pub use theme_cx::{
    ActiveThemeState, BohrPalette, CubicBezier, GradientStop, ResolvedAppearanceLayer,
    ResolvedFilter, ResolvedGradient, ResolvedThemeTokens, ResolvedTokenValue, hsla_from_rgb_u8,
    parse_css_color, parse_css_easing, parse_css_filter, parse_css_font_stack, parse_css_gradient,
    parse_css_length_px, parse_css_number, parse_css_shadows,
};
pub use virtual_list::{
    GridLayoutMetrics, PrefixOffsetIndex, VirtualGrid, VirtualGridRange, VirtualTable,
    VirtualTableRange, compute_virtual_grid_range, compute_virtual_table_range,
    estimate_album_grid_row_stride, estimate_grid_columns, estimate_grid_row_stride,
    grid_column_width_px, max_mounted_grid_cards, resolve_grid_layout_metrics,
    scroll_top_for_centered_index, scroll_top_for_grid_index,
};

use gpui::{Bounds, Corners, CustomGpuSurface, Hsla, Pixels, Window, px};

/// Records a custom effect through the active GPUI renderer. Windows uses its
/// DX11 surface queue; Linux and macOS record the same effect as ordinary GPUI
/// paint primitives.
pub fn paint_gpu_surface(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    corners: Corners<Pixels>,
    surface: std::sync::Arc<dyn CustomGpuSurface>,
) {
    window.paint_custom_surface(bounds, corners, surface);
}

#[derive(Debug, Clone, Copy)]
pub struct ShellMetrics {
    pub titlebar_height: Pixels,
    pub playerbar_height: Pixels,
    pub playerbar_bottom_margin: Pixels,
    pub sidebar_width: Pixels,
}

impl Default for ShellMetrics {
    fn default() -> Self {
        Self {
            titlebar_height: px(40.0),
            playerbar_height: px(80.0),
            playerbar_bottom_margin: px(22.0),
            sidebar_width: px(240.0),
        }
    }
}

pub fn surface_backdrop_color() -> Hsla {
    twilight_gpu_fx::default_fluid_tint()
}

/// Resolves an opaque source-owned cover handle as the cell becomes visible.
pub struct PublicCoverDisplay(pub std::sync::Arc<dyn Fn(&str,f32)->Option<std::sync::Arc<str>>+Send+Sync>);
impl gpui::Global for PublicCoverDisplay{}
