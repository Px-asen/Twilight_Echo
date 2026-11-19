//! Shared GPUI design-system primitives, typography, icons, GPU shader surfaces,
//! overlays, virtualization, and themed controls for Twilight Echo.

pub mod controls;
pub mod cover_art;
pub mod gpu_surfaces;
pub mod icons;
pub mod overlays;
pub mod theme_cx;
pub mod virtual_list;
pub mod workspaces;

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
    FluidBackdropView, LiquidGlassBox, LyricFxLine, LyricFxLineSurface, LyricFxLineSurfaceState,
    LyricLineSprings, LyricLineState, LyricWordGpuBitmap, MvVideoView,
    fallback_fluid_cover_for_theme,
};
pub use icons::{
    DesktopLyricsBadge, PlayingBarsIndicator, ThemeIcon, decode_data_uri_asset, phosphor_glyph_svg,
    resolve_image_source, theme_icon_svg, ui_svg_icon, ui_svgs,
};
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

use gpui::{Hsla, Pixels, px};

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
