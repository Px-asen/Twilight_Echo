//! Preview themes belong to one hidden rendering window, never the application's global theme.
use crate::ActiveThemeState;
use gpui::{App, BorrowAppContext as _, Global, Window, WindowId};
use std::{collections::HashMap, sync::Arc};

#[derive(Default)]
struct WindowThemes(HashMap<WindowId, ActiveThemeState>);
impl Global for WindowThemes {}

#[derive(Default)]
struct ConsoleTheme {
    night: bool,
    confirmed: ActiveThemeState,
    resolved: ActiveThemeState,
}
#[derive(Default)]
struct ConsoleThemes(HashMap<WindowId, ConsoleTheme>);
impl Global for ConsoleThemes {}

struct WindowMediaTheme {
    revision: u64,
    environment: twilight_theme::native_style::MediaEnvironment,
    resolved: ActiveThemeState,
}
#[derive(Default)]
struct WindowMediaThemes(HashMap<WindowId, WindowMediaTheme>);
impl Global for WindowMediaThemes {}

#[derive(PartialEq)]
struct LiquidEnvironmentKey {
    revision: u64,
    media: Option<twilight_theme::native_style::MediaEnvironment>,
    page: String,
    color: Option<String>,
    image: Option<String>,
    // The bitmap's allocation changes after a same-path content refresh; keep
    // that generation in addition to the producer's durable cache identity.
    bitmap: Option<(String, u32, u32, usize)>,
}
struct WindowLiquidTheme {
    key: LiquidEnvironmentKey,
    generation: u64,
    resolved: Arc<ActiveThemeState>,
    bitmap: Option<twilight_gpu_fx::WallpaperImageBitmap>,
    wallpaper: std::cell::Cell<Option<(twilight_theme::AppBackgroundEffect, gpui::Hsla)>>,
}
enum LiquidSource<'a> {
    Explicit(&'a ActiveThemeState),
    Shell { theme_override: Option<&'a ActiveThemeState> },
}
#[derive(Default)]
struct WindowLiquidThemes(HashMap<WindowId, WindowLiquidTheme>);
impl Global for WindowLiquidThemes {}

impl ActiveThemeState {
    /// The shell sets the effective crop and ground for this window, not for other previews.
    pub fn set_nova_wallpaper(
        window: &Window, cx: &App, wallpaper: Option<(twilight_theme::AppBackgroundEffect, gpui::Hsla)>,
    ) {
        if let Some(entry) = cx.try_global::<WindowLiquidThemes>()
            .and_then(|t| t.0.get(&window.window_handle().window_id()))
        {
            entry.wallpaper.set(wallpaper);
        }
    }

    pub fn nova_wallpaper<'a>(window: &Window, cx: &'a App) -> Option<crate::nova::Wallpaper<'a>> {
        let entry = cx.try_global::<WindowLiquidThemes>()?.0.get(&window.window_handle().window_id())?;
        let (effect, ground) = entry.wallpaper.get()?;
        let size = window.viewport_size();
        Some(crate::nova::Wallpaper {
            bitmap: entry.bitmap.as_ref(), effect, ground,
            size: [size.width.as_f32(), size.height.as_f32()],
        })
    }

    /// Changes when the window resolves a new theme, including backdrop-only changes.
    pub fn window_theme_generation(window: &Window, cx: &App) -> Option<u64> {
        cx.try_global::<WindowLiquidThemes>()?
            .0.get(&window.window_handle().window_id()).map(|theme| theme.generation)
    }

    pub fn for_window<'a>(window: &Window, cx: &'a App) -> Option<&'a Self> {
        Self::liquid_theme_for_window(window, cx)
            .or_else(|| Self::media_theme_for_window(window, cx))
            .or_else(|| Self::source_for_window(window, cx))
    }

    pub fn liquid_theme_for_window<'a>(window: &Window, cx: &'a App) -> Option<&'a Self> {
        cx.try_global::<WindowLiquidThemes>()
            .and_then(|t| t.0.get(&window.window_handle().window_id()))
            .map(|t| t.resolved.as_ref())
    }

    /// Share the window's resolved theme across the shell's mutable app updates.
    /// Even on a cache hit the source must reflect current media rules and overrides.
    pub fn shell_theme(
        window: &Window,
        theme_override: Option<&Self>,
        page: &str,
        color: Option<&str>,
        image: Option<&str>,
        bitmap: Option<&twilight_gpu_fx::WallpaperImageBitmap>,
        cx: &mut App,
    ) -> Option<Arc<Self>> {
        Self::sync_media_environment(window, theme_override, cx);
        Self::resolve_liquid_theme(
            window, LiquidSource::Shell { theme_override }, page, color, image, bitmap, cx,
        )
    }

    /// Resolve the same decoded page backdrop that the shell is about to paint.
    /// The cached result belongs to this window, including hidden Studio windows.
    pub fn sync_liquid_environment(
        window: &Window,
        source: &Self,
        page: &str,
        color: Option<&str>,
        image: Option<&str>,
        bitmap: Option<&twilight_gpu_fx::WallpaperImageBitmap>,
        cx: &mut App,
    ) {
        Self::resolve_liquid_theme(
            window, LiquidSource::Explicit(source), page, color, image, bitmap, cx,
        );
    }

    fn resolve_liquid_theme(
        window: &Window,
        source: LiquidSource<'_>,
        page: &str,
        color: Option<&str>,
        image: Option<&str>,
        bitmap: Option<&twilight_gpu_fx::WallpaperImageBitmap>,
        cx: &mut App,
    ) -> Option<Arc<Self>> {
        let id = window.window_handle().window_id();
        let source = match source {
            LiquidSource::Explicit(source) => source,
            LiquidSource::Shell { theme_override } => Self::media_theme_for_window(window, cx)
                .or(theme_override)
                .or_else(|| Self::source_for_window(window, cx))?,
        };
        let key = LiquidEnvironmentKey {
            revision: source.media_revision,
            // The backdrop samples the source bitmap or solid color, not its
            // on-screen bounds. Only a media-derived source depends on the viewport.
            media: cx.try_global::<WindowMediaThemes>()
                .and_then(|themes| themes.0.get(&id))
                .filter(|theme| theme.revision == source.media_revision)
                .map(|theme| theme.environment),
            page: page.into(),
            color: color.map(str::to_owned),
            image: image.map(str::to_owned),
            bitmap: bitmap.map(|b| {
                (
                    b.cache_key.clone(),
                    b.width,
                    b.height,
                    b.rgba_pixels.as_ptr() as usize,
                )
            }),
        };
        if let Some(cached) = cx
            .try_global::<WindowLiquidThemes>()
            .and_then(|t| t.0.get(&id))
            .filter(|t| t.key == key)
        {
            return Some(cached.resolved.clone());
        }
        let mut resolved = source.clone();
        if let Some(bitmap) = bitmap {
            let environment = crate::liquid_environment::bitmap(
                bitmap,
                source.tone == twilight_theme::ThemeTone::Dark,
            );
            resolved.apply_liquid_environment(&environment, "image");
        } else if image.is_some() {
            resolved.apply_liquid_environment(
                &crate::liquid_environment::fallback(
                    source.tone == twilight_theme::ThemeTone::Dark,
                ),
                "fallback",
            );
        } else {
            resolved.refresh_solid_liquid_environment(page, color);
        }
        if cx.try_global::<WindowLiquidThemes>().is_none() {
            cx.set_global(WindowLiquidThemes::default());
        }
        static NEXT_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let resolved = Arc::new(resolved);
        cx.global_mut::<WindowLiquidThemes>().0.insert(
            id,
            WindowLiquidTheme {
                key,
                generation: NEXT_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
                resolved: resolved.clone(),
                bitmap: bitmap.cloned(),
                wallpaper: std::cell::Cell::new(None),
            },
        );
        Some(resolved)
    }

    pub fn media_theme_for_window<'a>(window: &Window, cx: &'a App) -> Option<&'a Self> {
        cx.try_global::<WindowMediaThemes>()
            .and_then(|themes| themes.0.get(&window.window_handle().window_id()))
            .map(|theme| &theme.resolved)
    }

    pub fn source_for_window<'a>(window: &Window, cx: &'a App) -> Option<&'a Self> {
        cx.try_global::<WindowThemes>()
            .and_then(|themes| themes.0.get(&window.window_handle().window_id()))
            .or_else(|| {
                cx.try_global::<ConsoleThemes>()
                    .and_then(|themes| themes.0.get(&window.window_handle().window_id()))
                    .map(|theme| &theme.resolved)
            })
            .or_else(|| Self::try_global(cx))
    }

    /// Called once at the shell render boundary, before palette consumers run.
    /// The source remains untouched; only this window receives the derived theme.
    /// Repeated frames with the same source revision and viewport reuse it.
    pub fn sync_media_environment(window: &Window, source_override: Option<&Self>, cx: &mut App) {
        let id = window.window_handle().window_id();
        let source = source_override.or_else(|| Self::source_for_window(window, cx));
        let environment = twilight_theme::native_style::MediaEnvironment::viewport(
            window.viewport_size().width.as_f32(),
            window.viewport_size().height.as_f32(),
        ).with_pointer(true, true).with_preferences(
            cx.try_global::<crate::native_style_scope::NativeMediaPreferences>().is_some_and(|p|p.reduced_motion),
            source.is_some_and(|t|t.palette.is_dark));
        let Some(source) = source.filter(|source| {
            source.playback_theme()
                .workshop_runtime
                .as_ref()
                .is_some_and(|workshop| workshop.native_stylesheet.has_authored_media_rules())
        }) else {
            Self::clear_media_theme(id, cx);
            return;
        };
        if cx
            .try_global::<WindowMediaThemes>()
            .and_then(|themes| themes.0.get(&id))
            .is_some_and(|cached| {
                cached.revision == source.media_revision && cached.environment == environment
            })
        {
            return;
        }
        let revision = source.media_revision;
        let mut resolved = source.clone();
        resolved.apply_media_environment(environment);
        if cx.try_global::<WindowMediaThemes>().is_none() {
            cx.set_global(WindowMediaThemes::default());
        }
        cx.global_mut::<WindowMediaThemes>().0.insert(
            id,
            WindowMediaTheme {
                revision,
                environment,
                resolved,
            },
        );
    }

    fn clear_media_theme(id: WindowId, cx: &mut App) {
        if cx
            .try_global::<WindowMediaThemes>()
            .is_some_and(|themes| themes.0.contains_key(&id))
        {
            cx.global_mut::<WindowMediaThemes>().0.remove(&id);
        }
    }

    fn clear_derived_themes(id: WindowId, cx: &mut App) {
        if cx
            .try_global::<WindowLiquidThemes>()
            .is_some_and(|themes| themes.0.contains_key(&id))
        {
            cx.global_mut::<WindowLiquidThemes>().0.remove(&id);
        }
        Self::clear_media_theme(id, cx);
    }

    /// The experience's CSS palette is local to its host window. An active Studio
    /// preview takes precedence, and removing either scope leaves the other intact.
    pub fn set_console_theme(id: WindowId, night: Option<bool>, cx: &mut App) {
        let Some(night) = night else {
            if cx
                .try_global::<ConsoleThemes>()
                .is_some_and(|themes| themes.0.contains_key(&id))
            {
                Self::clear_derived_themes(id, cx);
                cx.update_global::<ConsoleThemes, _>(|themes, _| {
                    themes.0.remove(&id);
                });
            }
            return;
        };
        let Some(base) = Self::try_global(cx) else {
            return;
        };
        if cx
            .try_global::<ConsoleThemes>()
            .and_then(|t| t.0.get(&id))
            .is_some_and(|theme| {
                theme.night == night
                    && theme.confirmed.media_revision == base.media_revision
                    && theme.confirmed.palette.font_family == base.palette.font_family
                    && theme.confirmed.runtime.tokens == base.runtime.tokens
                    && theme.confirmed.tone == base.tone
            })
        {
            return;
        }
        let confirmed = base.clone();
        let mut theme = base.clone();
        let (bg, fg, muted, line, accent) = if night {
            (0x0a111c, 0xe8edf2, 0x9aa8b6, 0xaab6c433, 0xddb67d)
        } else {
            (0xe8e5e1, 0x232722, 0x74786f, 0x2a312a33, 0xb56834)
        };
        theme.tone = if night {
            twilight_theme::ThemeTone::Dark
        } else {
            twilight_theme::ThemeTone::PureWhite
        };
        for (key, value) in [
            ("color.neutral.50", format!("#{bg:06x}")),
            ("color.neutral.100", format!("#{bg:06x}")),
            ("color.neutral.200", format!("#{line:08x}")),
            ("color.neutral.500", format!("#{muted:06x}")),
            ("color.neutral.700", format!("#{fg:06x}")),
            ("color.neutral.900", format!("#{fg:06x}")),
            ("color.primary.400", format!("#{accent:06x}")),
            ("color.primary.500", format!("#{accent:06x}")),
            ("surface.settings", format!("#{bg:06x}")),
            ("surface.card", format!("#{bg:06x}")),
            ("surface.cardBorder", format!("#{line:08x}")),
            ("surface.subtle", format!("#{bg:06x}")),
            ("settings.text.primary", format!("#{fg:06x}")),
            ("settings.text.muted", format!("#{muted:06x}")),
            ("settings.control.surface", format!("#{bg:06x}")),
            ("settings.control.border", format!("#{line:08x}")),
        ] {
            theme.runtime.tokens.insert(key.into(), value);
        }
        theme.tokens = crate::theme_cx::ResolvedThemeTokens::from_runtime_tokens(
            theme.tone,
            &theme.runtime.tokens,
        );
        let p = &mut theme.palette;
        p.tone = theme.tone;
        p.is_dark = night;
        p.app_bg = gpui::rgb(bg).into();
        p.card_bg = p.app_bg;
        p.subtle_bg = p.app_bg;
        p.card_border = gpui::rgba(line).into();
        p.glass_border = p.card_border;
        p.fg = gpui::rgb(fg).into();
        p.fg_muted = gpui::rgb(muted).into();
        p.primary = gpui::rgb(accent).into();
        p.primary_hover = p.primary;
        p.primary_soft = p.primary.opacity(0.14);
        p.primary_line = p.primary.opacity(0.28);
        p.hover_bg = p.fg.opacity(0.06);
        p.active_bg = p.fg.opacity(0.1);
        p.neutral_100 = p.app_bg;
        p.neutral_200 = p.card_border;
        p.neutral_500 = p.fg_muted;
        p.neutral_700 = p.fg;
        p.neutral_900 = p.fg;
        p.control_radius_sm = gpui::px(2.);
        p.control_radius_md = gpui::px(2.);
        p.control_radius_lg = gpui::px(2.);
        p.search_radius = gpui::px(2.);
        if cx.try_global::<ConsoleThemes>().is_none() {
            cx.set_global(ConsoleThemes::default());
        }
        Self::clear_derived_themes(id, cx);
        cx.update_global::<ConsoleThemes, _>(|themes, _| {
            themes.0.insert(
                id,
                ConsoleTheme {
                    night,
                    confirmed,
                    resolved: theme,
                },
            );
        });
    }

    pub fn set_window_theme(id: WindowId, theme: Self, cx: &mut App) {
        Self::clear_derived_themes(id, cx);
        if cx.try_global::<WindowThemes>().is_none() {
            cx.set_global(WindowThemes::default());
        }
        cx.update_global::<WindowThemes, _>(|themes, _| {
            themes.0.insert(id, theme);
        });
    }

    pub fn remove_window_theme(id: WindowId, cx: &mut App) {
        Self::clear_derived_themes(id, cx);
        if cx.try_global::<WindowThemes>().is_some() {
            cx.update_global::<WindowThemes, _>(|themes, _| {
                themes.0.remove(&id);
            });
        }
    }
}
