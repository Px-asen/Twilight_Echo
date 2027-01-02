//! Custom Direct3D 11 GPU shaders, optical materials, cover mastering, AMLL lyric
//! physics/effects, and Media Foundation video decoding for Twilight Echo GPUI.

mod cache;
#[cfg(not(windows))]
mod portable;
#[cfg(windows)]
pub mod stage_handoff;
#[cfg(not(windows))]
#[path="portable/stage_handoff.rs"]
pub mod stage_handoff;
pub mod appearance_preview;
pub mod rhine;
pub mod ambient;
pub mod welcome_sky;
#[cfg(windows)]
pub mod backdrop_blur;
#[cfg(not(windows))]
#[path="portable/backdrop.rs"]
pub mod backdrop_blur;
pub mod color;
pub mod cover_drift;
pub mod cover_mipmap;
#[cfg(windows)]
pub mod dx11;
pub mod fluid_backdrop;
pub mod liquid_glass;
pub mod lyric_fx;
mod lyric_coverage;
#[cfg(windows)]
pub mod lyric_viewport_mask;
#[cfg(not(windows))]
#[path="portable/lyric_viewport_mask.rs"]
pub mod lyric_viewport_mask;
#[cfg(windows)]
pub mod lettering_ink;
pub mod lyric_spring;
#[cfg(windows)]
mod mv_stream;
pub use mv_video::MvReadAt;
pub mod mv_video;
pub mod wallpaper_backdrop;

pub use wallpaper_backdrop::{
    WallpaperBackdropCache, WallpaperBackdropParams,
    WallpaperBackdropSurface, WallpaperImageBitmap,
};

pub use color::{
    ADAPTIVE_TONE_LUMINANCE_THRESHOLD, LiquidGlassContext, LiquidGlassEnvironment, MaterialTone,
    OkLab, analyze_liquid_glass_pixels, analyze_liquid_glass_rgb,
    fallback_liquid_glass_environment, linear_channel_to_srgb, oklab_distance, oklab_to_gamut_srgb,
    oklab_to_linear_rgb, relative_luminance, resolve_adaptive_glass_tone, srgb_channel_to_linear,
    srgb_to_oklab,
};
#[cfg(windows)]
pub use dx11::{Dx11Context, create_rgba_texture};
#[cfg(windows)]
pub use {fluid_backdrop::Dx11FluidBackdropRenderer, liquid_glass::Dx11LiquidGlassRenderer,
    lyric_fx::Dx11LyricFxRenderer, wallpaper_backdrop::Dx11WallpaperBackdropRenderer,
    mv_video::{Dx11MvRenderer, MvFrameCursor, MvVideoDecoder, ensure_media_foundation_started}};
#[cfg(not(windows))]
pub use mv_video::{MvFrameCursor, MvVideoDecoder};
pub use fluid_backdrop::{
    DEFAULT_TRANSITION_DURATION_MS, FLUID_COVER_SIZE, FLUID_FBO_SIZE,
    FluidBackdropState, FluidBackdropSurface, FluidCoverTransition, FluidPhaseIntegrator,
    FluidPhaseState, FluidPhaseStepInput, MasteredFluidCover, clear_fluid_cover_cache,
    create_fallback_fluid_cover, extract_low_frequency_energy, master_fluid_cover_cached,
    master_fluid_cover_from_rgba_image, master_fluid_cover_pixels,
};
pub use liquid_glass::{
    DEFAULT_SPECULAR_ANGLE_DEG, DisplacementGeometry, GlassRaster,
    LIQUID_GLASS_SPECULAR_MAP_CEILING, LiquidGlassChannelScales, LiquidGlassCoverage,
    LiquidGlassPointerState, LiquidGlassProfile, LiquidGlassQuality, LiquidGlassSettings,
    LiquidGlassSurface, LiquidGlassVariant,
    LiquidGlassSurfaceParams, LiquidGlassTheme, LiquidGlassTransmission, MAX_DISPLACEMENT_MAP_AXIS,
    MAX_ELASTIC_SHIFT_PX, MAX_GLASS_RASTER_AXIS, MAX_GLASS_RASTER_PIXELS, NEUTRAL_BYTE,
    ResolvedRasterGeometry, ResolvedRasterSampling, RoundedRectShape, SurfaceMaterial,
    bayer_offset, build_displacement_pixels, build_specular_pixels, clear_glass_raster_caches,
    default_fluid_tint, displacement_scale_for_radius, get_or_build_displacement_map,
    get_or_build_specular_map, glass_raster_density, light_vector_from_angle, liquid_rel,
    refraction_distance, refraction_offset, resolve_aberration_blur, resolve_channel_scales,
    resolve_raster_geometry, resolve_raster_sampling, resolve_specular_map_strength,
    rounded_rect_sdf, screen_combine, sdf_normal, specular_intensity,
};
pub use lyric_fx::{
    DEFAULT_WORD_FADE_WIDTH, EMPHASIS_FRAME_COUNT, EMPHASIS_MIN_DURATION_MS,
    EmphasisKeyframe, EmphasisStrength, KaraokeMaskKeyframe, KaraokeMaskPlan, KaraokeWordTiming,
    LYRIC_BLUR_MAX, LYRIC_BLUR_PER_INDEX, LYRIC_CASCADE_BASE_DELAY, LYRIC_CASCADE_DECAY,
    LYRIC_CASCADE_MAX_DELAY, LYRIC_OPACITY_FUTURE, LYRIC_OPACITY_HIDDEN, LYRIC_OPACITY_PAST,
    LYRIC_OPACITY_PRESENTED, LYRIC_OPACITY_SINGING, LYRIC_SCALE_ACTIVE, LYRIC_SCALE_BACKGROUND,
    LYRIC_SCALE_INACTIVE, LYRIC_SCALE_PRESENTED, LyricAlignAnchor, LyricDirection, LyricLayoutLine,
    LyricLayoutOptions, LyricLayoutResult, LyricLineTarget, LyricVoiceRole, blur_px_for_distance,
    build_emphasis_keyframes, build_karaoke_line_mask_plans, build_karaoke_mask_plan, compute_emphasis_strength,
    compute_lyric_layout, cubic_bezier, emphasis_easing, mask_alpha_for_scale,
    resolve_cascade_speed_factor, should_emphasize_word,
};
pub use lyric_spring::{
    LYRIC_BG_SCALE_SPRING, LYRIC_POS_Y_SPRING, LYRIC_SCALE_SPRING, LyricSpring, LyricSpringParams,
};
pub use mv_video::{
    MvDecodedFrame, MvDecodedPixels, MvDisplayMode, MvSyncController,
    MvSyncDecision, MvVideoSurface,
    synthesize_test_nv12_frame,
};
