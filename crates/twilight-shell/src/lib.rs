//! Twilight Echo primary window shell (`TitleBar`, `SideMenu`, floating `PlayerBar`, Drawers, and `ShellGrid`).

pub mod control_transition;
pub mod drawers;
pub mod drawer_motion;
pub mod echo;
mod hifi_nova;
mod hifi_tools;
pub mod hifi_signal;
pub mod user_notice;
pub mod hifi_dsp;
pub mod hifi_output;
mod hifi_surface;
pub mod hub_pages;
pub mod html_experience;
#[cfg(target_os = "linux")]
pub mod remote_page;
pub mod metrics;
pub mod player_bar;
pub mod shell_grid;
pub mod shell_notices;
pub mod side_menu;
pub mod sdk_battery;
pub mod title_bar;
pub mod view_model;
mod volume_dial;

use crate::drawers::{
    QueueRowsSource, clamp_hifi_panel_width,
    resolve_hifi_panel_rect, resolve_queue_drawer_rect, volume_from_vertical_pointer,
};
use crate::metrics::{
    ShellFrameMetrics, ShellRect, ShellSize, TITLEBAR_HEIGHT_PX, resolve_shell_frame_metrics,
};
use crate::player_bar::{
    PlayerBarGeometry, render_player_bar_interactive_with_theme, resolve_player_bar_geometry,
};
use crate::shell_grid::{
    ShellGridSlotSizes, SolvedShellGrid, resolve_preset_shell_profile, solve_shell_layout_grid,
};
use crate::side_menu::{
    SideMenuGeometry, resolve_side_menu_geometry_with_override,
    side_menu_style_from_theme,
};
use crate::title_bar::{
    TitleBarLayout, TitleBarTool, compute_title_bar_layout, render_title_bar_with_theme,
};
use crate::view_model::{ShellAction, ShellActions, ShellInteractionState, ShellViewModel};
use gpui::prelude::*;
use gpui::{
    AnyElement, Background, Context, IntoElement, MouseButton, Render, SharedString, Window, div,
    linear_color_stop, linear_gradient, px, rgb, rgba,
};
use std::sync::Arc;
use twilight_core::CoreRuntimeInfo;
use twilight_gpu_fx::wallpaper_backdrop::{
    WallpaperBackdropCache, WallpaperBackdropParams, WallpaperBackdropSurface, WallpaperImageBitmap,
};
use twilight_gpu_fx::{
    LiquidGlassSettings, LiquidGlassSurface, LiquidGlassSurfaceParams,
    MaterialTone,
};
use twilight_theme::ThemeMode;
use twilight_theme::presets::BuiltInThemePresetId;
use twilight_ui::{ActiveThemeState, ShellMetrics};
use twilight_ui::native_style_scope::NativeStyleElement as _;

fn presented_window_mode(theme: Option<&ActiveThemeState>, fallback: ThemeMode) -> ThemeMode {
    theme.map_or(fallback, |theme| if theme.tone == twilight_theme::ThemeTone::Dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    })
}

/// Optional page-content injection hook used by M3 `twilight-app` to mount the routed page view inside the shell content area.
pub type ShellContentRenderer =
    Arc<dyn Fn(&ShellViewModel, &ResolvedShellGeometry) -> AnyElement + Send + Sync>;

/// Optional persistent builder for the bottom-right M3 `DebugSessionNotice` overlay slot.
pub type DebugSessionNoticeBuilder =
    Arc<dyn Fn(bool, &mut Window, &mut gpui::App) -> Option<AnyElement> + Send + Sync>;

/// Unified geometric snapshot across every shell slot, overlay, and breakpoint rule.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedShellGeometry {
    pub frame: ShellFrameMetrics,
    pub title_bar: TitleBarLayout,
    pub player_bar: PlayerBarGeometry,
    pub side_menu: SideMenuGeometry,
    /// Visible primary navigation slot. Hidden pages have no slot, including in a custom theme.
    pub primary_navigation_rect: Option<ShellRect>,
    pub custom_grid: Option<SolvedShellGrid>,
    pub content_rect: ShellRect,
    pub queue_drawer_rect: Option<ShellRect>,
    pub hifi_panel_rect: Option<ShellRect>,
}

mod sidebar_focus;
mod side_menu_nova;
mod sidebar_motion;
mod navigation_marker;
mod shell_css;
/// Native scene planes used by the isolated Appearance preview compositor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellPreviewLayer { All, AllWithoutPlayer, Outer, Content, ContentBackground, ContentForeground, Navigation, Title, Player }

/// Primary Twilight Echo GPUI application shell view.
pub struct AppShellView {
    pub theme_override: Option<ActiveThemeState>,
    pub preview_layer: Option<ShellPreviewLayer>,
    pub sidebar_focus:sidebar_focus::SidebarFocus,
    pub metrics: ShellMetrics,
    pub status_label: SharedString,
    pub model: ShellViewModel,
    pub actions: ShellActions,
    pub interaction: ShellInteractionState,
    liquid_surface: Arc<LiquidGlassSurface>,
    nav_liquid_surface: Arc<LiquidGlassSurface>,
    wallpaper_cache: WallpaperBackdropCache,
    content_renderer: Option<ShellContentRenderer>,
    pub background_color: Option<String>,
    pub default_home_ambient_allowed:bool,
    pub background_image: Option<String>,
    pub wallpaper_video:Option<Arc<twilight_gpu_fx::MvVideoSurface>>,
    /// The interactive wallpaper, placed over the content exactly where Windows puts its child window.
    #[cfg(target_os="linux")]
    pub wallpaper_page:Option<(std::rc::Rc<remote_page::RemotePage>,gpui::FocusHandle)>,
    #[cfg(target_os="macos")]
    pub wallpaper_page:Option<gpui::NativeView>,
    pub background_bitmap: Option<WallpaperImageBitmap>,
    pub background_effect: twilight_theme::AppBackgroundEffect,
    sidebar_motion: sidebar_motion::SidebarMotion,
    auto_hide:player_bar::AutoHideController,
    auto_hide_tick:std::time::Instant,
    auto_hide_timer: Option<(std::time::Instant, gpui::Task<()>)>,
    slide:player_bar::BarSlide,
    bar_focus:Option<gpui::FocusHandle>,
    last_bar_transport:(Option<String>,bool),
    seek_activation_subscription: Option<gpui::Subscription>,
    seek_focus_subscription: Option<gpui::Subscription>,
    progress_visibility_subscription: Option<gpui::Subscription>,
    pub queue_rows: Option<QueueRowsSource>,
    pub queue_scroll: gpui::UniformListScrollHandle,
    /// Page-owned modal layer below navigation and playback, as in the original shell.
    pub hifi_lyrics: Option<gpui::AnyView>,
    pub output_extras:Option<gpui::AnyView>,
    pub hifi_hidden_for_lyrics:bool,
    pub drawer_modal_open:bool,
    pub page_overlay: Option<gpui::AnyView>,
    /// Bottom-right extension slot reserved for M3 `DebugSessionNotice`.
    pub debug_session_notice: Option<AnyElement>,
    /// Optional persistent builder for M3 `DebugSessionNotice` so renders do not drop it across frames.
    pub debug_session_notice_builder: Option<DebugSessionNoticeBuilder>,
}

impl AppShellView {
    /// Constructs a shell view from `CoreRuntimeInfo` preserving M0 call compatibility.
    pub fn new(runtime: &CoreRuntimeInfo) -> Self {
        let model = ShellViewModel::default();
        Self::with_model(runtime, model, ShellActions::default())
    }

    /// Constructs a shell view wired with explicit `ShellViewModel` and `ShellActions`.
    pub fn with_model(
        runtime: &CoreRuntimeInfo,
        mut model: ShellViewModel,
        actions: ShellActions,
    ) -> Self {
        let status_label: SharedString = format!(
            "{} v{} (TAE {})",
            twilight_ui::PRODUCT_NAME, runtime.app_version, runtime.audio_engine_version
        )
        .into();
        model.runtime_label = status_label.to_string();

        let tone = if model.theme_mode == ThemeMode::Dark || model.window.immersive {
            MaterialTone::Dark
        } else {
            MaterialTone::Light
        };
        let liquid_surface = Arc::new(LiquidGlassSurface::new(LiquidGlassSurfaceParams {
            settings: LiquidGlassSettings::default(),
            app_tone: tone,
            ..LiquidGlassSurfaceParams::default()
        }));
        let nav_liquid_surface = Arc::new(LiquidGlassSurface::new(LiquidGlassSurfaceParams {
            settings: LiquidGlassSettings::default(),
            app_tone: tone,
            ..LiquidGlassSurfaceParams::default()
        }));

        let mut view = Self {
            theme_override: None,
            preview_layer: None,
            metrics: ShellMetrics::default(),
            sidebar_focus:Default::default(),
            status_label,
            model,
            actions,
            interaction: ShellInteractionState::default(),
            liquid_surface,
            nav_liquid_surface,
            wallpaper_cache: WallpaperBackdropCache::default(),
            content_renderer: None,
            background_color: None,default_home_ambient_allowed:true,
            background_image: None,
            wallpaper_video:None,
            #[cfg(any(target_os="linux",target_os="macos"))]
            wallpaper_page:None,
            background_bitmap: None,
            background_effect: twilight_theme::AppBackgroundEffect::default(),
            sidebar_motion: Default::default(),
            auto_hide: Default::default(),
            auto_hide_tick: std::time::Instant::now(),
            auto_hide_timer: None,
            slide: Default::default(),
            bar_focus: None,
            last_bar_transport: (None, false),
            seek_activation_subscription: None,
            seek_focus_subscription: None,
            progress_visibility_subscription: None,
            queue_rows: None,
            queue_scroll: gpui::UniformListScrollHandle::new(),
            hifi_lyrics:None,output_extras:None,hifi_hidden_for_lyrics:false,drawer_modal_open:false,
            page_overlay: None,
            debug_session_notice: None,
            debug_session_notice_builder: None,
        };
        view.sync_ui_metrics();
        view
    }

    /// Sets or clears the bottom-right M3 `DebugSessionNotice` overlay element.
    pub fn set_debug_session_notice(&mut self, slot: Option<AnyElement>) {
        self.debug_session_notice = slot;
    }

    /// Sets or clears the persistent builder for the bottom-right M3 `DebugSessionNotice` overlay.
    pub fn set_debug_session_notice_builder(&mut self, builder: Option<DebugSessionNoticeBuilder>) {
        self.debug_session_notice_builder = builder;
    }

    /// Returns whether the PlayerBar is effectively visible under current layout, presentation, and MV cinema state.
    pub fn effective_has_player_bar(&self, theme: Option<&ActiveThemeState>) -> bool {
        let geom = self.resolve_geometry_with_theme(theme);
        let custom_pb_opt = geom.custom_grid.as_ref().map(|g| g.player_bar);
        !geom.player_bar.presentation.hidden
            && self.model.window.has_player_bar
            && !self.model.window.hides_chrome()
            && custom_pb_opt.is_none_or(|pb| pb.is_some())
    }

    /// Whether a new clock position alone changes the player bar on screen.
    pub fn playback_position_needs_redraw(
        &self,
        position: f64,
        window: &Window,
        cx: &gpui::App,
    ) -> bool {
        let model = &self.model;
        let playback = &model.playback;
        if !model.window.has_player_bar || playback.is_live {
            return false;
        }
        let presentation = player_bar::resolve_player_bar_presentation(
            model.player_bar_mode,
            model.playing_page_mode,
            model.player_bar_visibility,
            model.playing_page_visibility,
            model.window.immersive,
        );
        if presentation.hidden || model.window.hides_chrome() {
            return false;
        }
        if self
            .bar_focus
            .as_ref()
            .is_some_and(|focus| focus.contains_focused(window, cx))
            || *self.interaction.progress_dragging.lock().unwrap()
        {
            return true;
        }
        if !window.is_visible() {
            return false;
        }
        let bounds = *self.interaction.progress_track_bounds.lock().unwrap();
        let Some(bounds) = bounds.filter(|bounds| bounds.size.width > px(0.0)) else {
            return true;
        };
        player_bar::position_changes_progress(
            playback.position_sec,
            position,
            playback.duration_sec,
            bounds.size.width.as_f32() * window.scale_factor(),
            presentation.mode,
            playback.waveform_peaks.len(),
        )
    }

    /// Attaches a routed page content renderer (`twilight-pages`).
    pub fn set_content_renderer(&mut self, renderer: ShellContentRenderer) {
        self.content_renderer = Some(renderer);
    }

    /// Updates viewport dimensions and refreshes resolved `ShellMetrics`.
    pub fn set_viewport_size(&mut self, width: f32, height: f32) {
        self.model.window.width = width.max(1.0);
        self.model.window.height = height.max(1.0);
        self.sync_ui_metrics();
    }

    /// Synchronizes `LiquidGlassSurface` parameters from theme mode & immersive state.
    pub fn sync_liquid_surface_tone(&self) {
        self.sync_liquid_surface_tone_with_theme(None);
    }

    /// Synchronizes `LiquidGlassSurface` parameters from [`ActiveThemeState`], theme mode & immersive state.
    pub fn sync_liquid_surface_tone_with_theme(&self, theme: Option<&ActiveThemeState>) {
        let shape = if self.model.window.immersive {
            self.model.playing_page_mode.unwrap_or(self.model.player_bar_mode)
        } else {
            self.model.player_bar_mode
        };
        self.liquid_surface.update_params(player_bar::glass_params(
            &self.model, shape, theme.map(ActiveThemeState::playback_theme),
        ));
    }

    /// Resolves pixel-accurate rects and metrics for all shell regions (`TitleBar`, `SideMenu`, `ShellGrid`, `PlayerBar`, drawers).
    pub fn resolve_geometry(&self) -> ResolvedShellGeometry {
        self.resolve_geometry_with_theme(None)
    }

    /// Resolves shell geometry while honoring active [`ActiveThemeState`] navigation style overrides.
    pub fn resolve_geometry_with_theme(
        &self,
        theme: Option<&ActiveThemeState>,
    ) -> ResolvedShellGeometry {
        let vw = self.model.window.width.max(1.0);
        let vh = self.model.window.height.max(1.0);
        let title_bar = compute_title_bar_layout(vw, &self.model);
        let player_bar = resolve_player_bar_geometry(&self.model);

        let painted_player_rect =
            if player_bar.presentation.hidden || !self.model.window.has_player_bar {
                None
            } else {
                Some(player_bar.bounds)
            };
        let nav_override = theme
            .and_then(|t| t.runtime.modes.navigation.as_ref().and_then(|n| n.style))
            .map(side_menu_style_from_theme);
        let mut side_menu=if let Some(th)=theme{
            side_menu::resolve_side_menu_geometry_at_font(&self.model,painted_player_rect,nav_override,th.tokens.length("typography.bodySize",vw).as_f32())
        }else{resolve_side_menu_geometry_with_override(&self.model,painted_player_rect,nav_override)};
        // Nova's labelled sidebar takes the look's width here, so the content padding, the
        // docked player's inset and the painted menu all follow one number. The icon rail
        // keeps its stock width. `sidebar_width` is the identity outside a live Nova look.
        if side_menu.style != side_menu::SideMenuStyle::Rail
            && theme.map_or(twilight_ui::nova::live(), ActiveThemeState::supports_nova_layout)
        {
            side_menu.bounds.width = twilight_ui::nova::sidebar_width(side_menu.bounds.width);
        }

        let player_bottom_margin =
            if player_bar.presentation.mode == crate::player_bar::PlayerBarMode::Compact {
                0.0
            } else if player_bar.presentation.hidden || !self.model.window.has_player_bar {
                0.0
            } else {
                crate::player_bar::STANDARD_PLAYER_BOTTOM_PX
            };

        let navigation_allowed = self.model.allows_primary_navigation();
        let menu_open = navigation_allowed && self.model.menu_open;
        let frame = resolve_shell_frame_metrics(
            vw,
            vh,
            menu_open,
            side_menu.bounds.width,
            player_bar.bounds.height,
            player_bottom_margin,
            self.model.window.immersive,
            self.model.window.scroll_behind_caption,
        );

        // Secondary pages use the standard frame so a fixed navigation track
        // in a Workshop layout can't leave a gap beside the page.
        let custom_grid = self
            .model
            .custom_layout
            .as_ref()
            .filter(|_| !self.model.is_secondary_page())
            .and_then(|layout| {
                solve_shell_layout_grid(
                    layout,
                    ShellSize {
                        width: vw,
                        height: vh,
                    },
                    ShellGridSlotSizes {
                        titlebar_height: TITLEBAR_HEIGHT_PX,
                        navigation_width: side_menu.bounds.width,
                        navigation_open: menu_open,
                        playerbar_height: player_bar.bounds.height,
                        playerbar_visible: self.model.window.has_player_bar
                            && !player_bar.presentation.hidden,
                        immersive: self.model.window.immersive,
                    },
                )
            });

        let primary_navigation_rect = if !navigation_allowed {
            None
        } else if let Some(grid) = &custom_grid {
            grid.navigation
        } else {
            menu_open.then_some(side_menu.bounds)
        };

        let content_rect = custom_grid
            .as_ref()
            .map(|grid| grid.content)
            .unwrap_or(frame.content_rect);

        let queue_drawer_rect = if self.model.queue.open {
            let mut rect = resolve_queue_drawer_rect(
                vw,
                vh,
                player_bar.bounds,
            );
            // The standard bar is centered inside a wider shell. Its queue
            // drawer aligns to that shell's right:18px, not the bar's edge.
            if player_bar.presentation.mode == player_bar::PlayerBarMode::Standard {
                rect.x = (vw - 18.0 - rect.width).max(0.0);
            }
            Some(rect)
        } else {
            None
        };

        let hifi_panel_rect = if self.model.hifi.open {
            Some(resolve_hifi_panel_rect(vw, vh, self.model.hifi.width_px))
        } else {
            None
        };

        ResolvedShellGeometry {
            frame,
            title_bar,
            player_bar,
            side_menu,
            primary_navigation_rect,
            custom_grid,
            content_rect,
            queue_drawer_rect,
            hifi_panel_rect,
        }
    }

    /// Refreshes derived [`ShellMetrics`] from the current model and layout.
    pub fn sync_ui_metrics(&mut self) {
        let geom = self.resolve_geometry();
        self.metrics = geom.frame.to_ui_metrics();
    }

    /// Dispatches a `ShellAction` through attached `ShellActions`.
    pub fn dispatch_action(&self, action: &ShellAction) {
        self.actions.dispatch(action);
    }
}

impl Render for AppShellView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        control_transition::set_policy(window, self.model.bar_motion_ms, cx);
        if self.seek_activation_subscription.is_none() {
            self.seek_activation_subscription = Some(cx.observe_window_activation(window, |view, window, cx| {
                if !window.is_window_active() {
                    player_bar::cancel_seek_drag(&view.interaction);
                    cx.notify();
                }
            }));
        }
        if self.preview_layer.is_none() {
            self.model.window.maximized = window.is_maximized();
            self.model.window.fullscreen = window.is_fullscreen();
        }
        let bounds = window.viewport_size();
        let vw: f32 = bounds.width.into();
        let vh: f32 = bounds.height.into();
        if vw > 1.0
            && vh > 1.0
            && ((vw - self.model.window.width).abs() > 0.5
                || (vh - self.model.window.height).abs() > 0.5)
        {
            self.model.window.width = vw;
            self.model.window.height = vh;
            self.sync_ui_metrics();
        }
        let page = if self.model.window.immersive {
            "player"
        } else {
            match self.model.title_surface {
                crate::title_bar::TitleSurfaceKind::Settings => "settings",
                crate::title_bar::TitleSurfaceKind::Streaming => "streaming",
                crate::title_bar::TitleSurfaceKind::Default => "local",
            }
        };
        let active_theme = ActiveThemeState::shell_theme(
            window,
            self.theme_override.as_ref(),
            page,
            self.background_color.as_deref(),
            self.background_image.as_deref(),
            self.background_bitmap.as_ref(),
            cx,
        );
        let preview_layer = self.preview_layer.unwrap_or(ShellPreviewLayer::All);
        let show_layer = |layer| preview_layer == ShellPreviewLayer::All || (preview_layer==ShellPreviewLayer::AllWithoutPlayer && layer!=ShellPreviewLayer::Player) || preview_layer == layer;
        // Window-local trial and timed tones must also reach the ordinary
        // title/transport consumers, not just the CSS and glass painter.
        self.model.theme_mode = presented_window_mode(active_theme.as_deref(), self.model.theme_mode);
        self.sync_liquid_surface_tone_with_theme(active_theme.as_deref());

        let mut geom = self.resolve_geometry_with_theme(active_theme.as_deref());
        let presentation=geom.player_bar.presentation;
        let hide=presentation.auto_hide && self.model.window.has_player_bar;
        let now=std::time::Instant::now();let elapsed=now.duration_since(self.auto_hide_tick).as_millis().min(u32::MAX.into())as u32;self.auto_hide_tick=now;
        let changed=self.last_bar_transport.0!=self.model.playback.track_id || self.last_bar_transport.1!=self.model.playback.is_playing;
        if changed{self.last_bar_transport=(self.model.playback.track_id.clone(),self.model.playback.is_playing);}
        let focus=self.bar_focus.get_or_insert_with(||cx.focus_handle()).clone();
        if self.seek_focus_subscription.is_none() {
            self.seek_focus_subscription = Some(cx.on_focus_out(&focus, window, |view, _, _, cx| {
                player_bar::cancel_seek_drag(&view.interaction);
                cx.notify();
            }));
        }
        if self.progress_visibility_subscription.is_none() {
            self.progress_visibility_subscription =
                Some(cx.observe_window_visibility(window, |_, visibility, _, cx| {
                    if visibility.is_visible() {
                        cx.notify();
                    }
                }));
        }
        if self.auto_hide.active!=hide {
            self.auto_hide=player_bar::AutoHideController::new(hide,self.model.auto_hide_reveal_threshold_px,self.model.auto_hide_delay_ms);
            self.auto_hide_timer = None;
        }else if self.auto_hide.reveal_threshold_px!=self.model.auto_hide_reveal_threshold_px || self.auto_hide.hide_delay_ms!=self.model.auto_hide_delay_ms {
            self.auto_hide.reveal_threshold_px=self.model.auto_hide_reveal_threshold_px;
            self.auto_hide.hide_delay_ms=self.model.auto_hide_delay_ms;
            self.auto_hide.pending_hide_elapsed_ms=None;
            self.auto_hide_timer = None;
        }
        if hide {
            let pos=window.mouse_position();let xy=(f32::from(pos.x),f32::from(pos.y));let b=geom.player_bar.bounds;
            self.auto_hide.pointer_inside=window.is_window_hovered()&&self.auto_hide.revealed&&xy.0>=b.x&&xy.0<=b.right()&&xy.1>=b.y&&xy.1<=b.y+b.height;
            self.auto_hide.focus_inside=window.last_input_was_keyboard()&&focus.contains_focused(window,cx);
            if changed && !(presentation.mode==player_bar::PlayerBarMode::Compact && self.model.window.immersive) {
                self.auto_hide.reveal();
                self.auto_hide_timer = None;
            }
            self.auto_hide.on_pointer_move(if window.is_window_hovered(){xy.1}else{-1.},vh);
            self.auto_hide.set_keep_open(
                self.model.volume_drawer_open
                    || self.model.queue.open
                    || self.model.hifi.open
                    || (presentation.mode != player_bar::PlayerBarMode::Mini
                        && player_bar::is_cast_popover_open(cx)),
            );
            if self.auto_hide.pending_hide_elapsed_ms.is_none() {
                self.auto_hide_timer = None;
            } else if let Some((deadline, _)) = &self.auto_hide_timer {
                if now >= *deadline {
                    self.auto_hide.advance_time_ms(self.auto_hide.hide_delay_ms);
                    self.auto_hide_timer = None;
                }
            } else {
                let delay = std::time::Duration::from_millis(self.auto_hide.hide_delay_ms.into());
                let timer = cx.background_executor().timer(delay);
                self.auto_hide_timer = Some((now + delay, cx.spawn(async move |view, cx| {
                    timer.await;
                    let _ = view.update(cx, |_, cx| cx.notify());
                })));
            }
        }
        if self.model.auto_hide_revealed!=self.auto_hide.revealed{self.model.auto_hide_revealed=self.auto_hide.revealed;geom=self.resolve_geometry_with_theme(active_theme.as_deref());}
        let duration=if self.model.bar_motion_ms==0{0}else if presentation.mode==player_bar::PlayerBarMode::Compact && self.model.window.immersive {
            if self.model.bar_motion_ms==120{100}else{160}
        }else{self.model.bar_motion_ms};
        let progress=self.slide.step(if hide && !self.model.auto_hide_revealed{1.}else{0.},elapsed,if hide{duration}else{0});
        if self.slide.in_flight(){window.request_animation_frame();}
        let preset_profile = resolve_preset_shell_profile(self.model.preset_id);
        let dark = self.model.theme_mode == ThemeMode::Dark || self.model.window.immersive;
        let page_ink = if dark { rgb(0xf4f4f8) } else { rgb(0x111827) };
        let page_muted = if dark { rgb(0x94a3b8) } else { rgb(0x64748b) };

        // Resolve true preset backdrop & content surface from ActiveThemeState when available.
        let scale_surface = |c: gpui::Hsla| {
            apply_window_transparency_surface_alpha(c, active_theme.as_deref())
        };
        let theme_backdrop: Background = active_theme
            .as_ref()
            .map(|theme| {
                let tokens = &theme.tokens;
                if theme.workshop_runtime.is_some()
                    || !matches!(
                        theme.selection,
                        twilight_theme::ThemeSelection::Builtin { .. }
                    )
                {
                    return scale_surface(tokens.color("surface.app")).into();
                }
                match self.model.preset_id {
                    BuiltInThemePresetId::NeonGradient => {
                        let start = scale_surface(
                            tokens
                                .color_opt("background.gradientStart")
                                .unwrap_or_else(|| {
                                    if dark {
                                        rgb(0x4c0a6f).into()
                                    } else {
                                        rgb(0xffbfe6).into()
                                    }
                                }),
                        );
                        let end = scale_surface(
                            tokens
                                .color_opt("background.gradientEnd")
                                .unwrap_or_else(|| {
                                    if dark {
                                        rgb(0x043c54).into()
                                    } else {
                                        rgb(0xaaefff).into()
                                    }
                                }),
                        );
                        let angle = tokens.number("background.gradientAngle");
                        let deg = if angle > 0.0 { angle } else { 128.0 };
                        linear_gradient(
                            deg,
                            linear_color_stop(start, 0.0),
                            linear_color_stop(end, 1.0),
                        )
                    }
                    BuiltInThemePresetId::PaperLight => {
                        let base: gpui::Hsla = if dark {
                            rgb(0x171918).into()
                        } else {
                            rgb(0xf5f4ef).into()
                        };
                        scale_surface(base).into()
                    }
                    BuiltInThemePresetId::ZenMinimal => {
                        let base: gpui::Hsla = if dark {
                            rgb(0x17191b).into()
                        } else {
                            rgb(0xf6f5f0).into()
                        };
                        scale_surface(base).into()
                    }
                    BuiltInThemePresetId::StudioSplit => {
                        let base: gpui::Hsla = if dark {
                            rgb(0x101214).into()
                        } else {
                            rgb(0xe9ebec).into()
                        };
                        scale_surface(base).into()
                    }
                    BuiltInThemePresetId::ObsidianGlass => {
                        let base: gpui::Hsla = if dark {
                            rgb(0x151917).into()
                        } else {
                            rgb(0xf8f9f7).into()
                        };
                        scale_surface(base).into()
                    }
                    BuiltInThemePresetId::AuroraReference => {
                        let base: gpui::Hsla = if dark {
                            rgb(0x16171f).into()
                        } else {
                            rgb(0xfbfaf8).into()
                        };
                        scale_surface(base).into()
                    }
                    BuiltInThemePresetId::TwilightEchoDefault => {
                        scale_surface(tokens.color("surface.app")).into()
                    }
                }
            })
            .unwrap_or_else(|| {
                let base: gpui::Hsla = if dark {
                    rgb(0x121418).into()
                } else {
                    rgb(0xf6f7fb).into()
                };
                scale_surface(base).into()
            });

        let outer_layer = active_theme
            .as_ref()
            .map(|t| t.layer_for(twilight_theme::AppearanceLayerScope::OuterPanel));
        let inner_layer = active_theme
            .as_ref()
            .map(|t| t.layer_for(twilight_theme::AppearanceLayerScope::InnerPanel));
        let theme_backdrop = outer_layer
            .as_ref()
            .and_then(|l| l.body_fill)
            .map(|c| Background::from(scale_surface(c)))
            .unwrap_or(theme_backdrop);
        let theme_backdrop = self
            .background_color
            .as_deref()
            .and_then(twilight_ui::theme_cx::parse_css_color)
            .map(|c| Background::from(scale_surface(c)))
            .unwrap_or(theme_backdrop);
        let has_bg_media = self.wallpaper_video.is_some() || self.background_bitmap.is_some() || self.background_image.is_some();
        let window_picture = has_bg_media && self.wallpaper_video.is_none()
            && !self.model.window.immersive && self.preview_layer.is_none()
            && geom.custom_grid.is_none() && echo::nova(window, cx);
        let ground = active_theme.as_ref().map(|t| t.tokens.color("surface.app"))
            .unwrap_or_else(|| gpui::rgb(if dark { 0x17181a } else { 0xf4f4f7 }).into());
        ActiveThemeState::set_nova_wallpaper(window, cx, window_picture.then_some((self.background_effect, ground)));
        let content_surface_bg: Background = if window_picture {
            gpui::transparent_black().into()
        } else if let Some(fill) = inner_layer.as_ref().and_then(|l| l.body_fill) {
            scale_surface(fill).into()
        } else if has_bg_media || self.model.window.immersive {
            rgba(0x00000000).into()
        } else if self.model.preset_id == BuiltInThemePresetId::NeonGradient {
            rgba(0x00000000).into()
        } else {
            theme_backdrop
        };

        let appearance_workspace = self.model.active_tool == Some(TitleBarTool::Appearance)
            && !self.model.appearance_live_window;
        let navigation_allowed = self.model.allows_primary_navigation();
        let menu_open = navigation_allowed && self.model.menu_open;
        let ordinary_navigation = navigation_allowed && geom.custom_grid.is_none()
            && self.preview_layer.is_none();
        let full = ordinary_navigation && self.model.bar_motion_ms > 120 && window.is_visible();
        let vars = active_theme.as_deref().map(|theme| &theme.runtime.css_variables);
        let duration_ms = if full {
            vars.and_then(|v| v.get("--te-motion-panel")).and_then(|s| {
                let s=s.trim();
                s.strip_suffix("ms").and_then(|v| v.parse::<f32>().ok())
                    .or_else(|| s.strip_suffix('s')?.parse::<f32>().ok().map(|v| v*1000.))
            }).unwrap_or(280.)
        } else { 0. };
        let curve = vars.and_then(|v| v.get("--te-ease-soft")).filter(|s| !s.contains("var("))
            .map(|s| twilight_ui::parse_css_easing(s)).unwrap_or(twilight_ui::CubicBezier { x1:0.22,y1:1.,x2:0.36,y2:1. });
        let frame_time = self.sidebar_motion.frame_time.clone();
        let slide_time = self.sidebar_motion.sample_time(now);
        let sliding = self.sidebar_motion.slide.step(menu_open, slide_time, duration_ms, curve);
        let fade_labels=ordinary_navigation && self.model.preset_id==BuiltInThemePresetId::TwilightEchoDefault
            && active_theme.as_deref().is_none_or(|theme|theme.workshop_runtime.is_none());
        let fading=self.sidebar_motion.labels.step(menu_open, slide_time, if full && fade_labels {200.} else {0.},
            twilight_ui::CubicBezier {x1:0.25,y1:0.1,x2:0.25,y2:1.});
        let label_alpha=self.sidebar_motion.labels.position;
        if sliding || fading { window.request_animation_frame(); }
        // Nova keeps the floating player beside the sidebar, never under it, so the sidebar's
        // dock stays on its own baseline. The bar follows the sidebar as it slides.
        let docked = ordinary_navigation
            && !geom.frame.breakpoints.below_900_navigation_drawer
            && echo::nova(window, cx);
        let inset = if docked {
            (geom.side_menu.bounds.x + geom.side_menu.bounds.width) * self.sidebar_motion.slide.position
        } else {
            0.
        };
        if (self.model.window.player_inset_left - inset).abs() > 0.01 {
            self.model.window.player_inset_left = inset;
            geom = self.resolve_geometry_with_theme(active_theme.as_deref());
        }
        if ordinary_navigation && !geom.frame.breakpoints.below_900_navigation_drawer {
            geom.frame.content_left_padding = self.sidebar_motion.slide.position * geom.side_menu.bounds.width;
        }
        if menu_open || !sliding { self.sidebar_motion.leaving = None; }
        else if self.sidebar_motion.leaving.is_none() {
            self.sidebar_motion.leaving = self.sidebar_motion.first.take().zip(self.sidebar_motion.last.take())
                .and_then(|(first,last)| window.snapshot_paint(first,last)).map(std::rc::Rc::new);
        }
        if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
            use gpui::BorrowAppContext as _;
            cx.update_global::<twilight_ui::audit::NativeUiAudit, _>(|a,_| {
                a.values.insert("sidebar-motion".into(),serde_json::json!({"open":menu_open,"position":self.sidebar_motion.slide.position,"labelOpacity":label_alpha,
                    "contentPadding":geom.frame.content_left_padding,"width":geom.side_menu.bounds.width,
                    "snapshot":self.sidebar_motion.leaving.is_some(),"sliding":sliding}).to_string());
            });
        }
        let page_content: AnyElement = if let Some(renderer) = &self.content_renderer {
            renderer(&self.model, &geom)
        } else {
            let max_col = preset_profile.content_max_width_px;
            div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .size_full()
                .px(px(24.0))
                .pt(px(geom.frame.scroll_caption_top_padding))
                .pb(px(geom.player_bar.bottom_clearance_px))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(8.0))
                        .when_some(max_col, |this, max_w| this.max_w(px(max_w)))
                        .child(
                            div()
                                .text_size(px(20.0))
                                .text_color(page_ink)
                                .child(self.model.active_route_title.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(page_muted)
                                .child(self.status_label.clone()),
                        ),
                )
                .into_any_element()
        };

        let hifi_drag_move = self.interaction.hifi_resize_drag.clone();
        let hifi_drag_up = self.interaction.hifi_resize_drag.clone();
        let hifi_drag_up_out = self.interaction.hifi_resize_drag.clone();
        let seek_move = self.interaction.clone();
        let seek_up = self.interaction.clone();
        let seek_up_out = self.interaction.clone();
        let vol_drag_move = self.interaction.volume_dragging.clone();
        let vol_bounds_move = self.interaction.volume_track_bounds.clone();
        let vol_drag_up = self.interaction.volume_dragging.clone();
        let vol_drag_up_out = self.interaction.volume_dragging.clone();
        let root_act_move = self.actions.clone();
        let root_act_up = self.actions.clone();
        let root_act_up_out = self.actions.clone();
        let shell_vw = vw;

        let density_scale = active_theme
            .as_ref()
            .map(|t| t.ui_density.scale())
            .unwrap_or(1.0);
        let root_font_family = active_theme
            .as_ref()
            .map(|theme| theme.palette.font_family.clone())
            .unwrap_or_else(|| "Inter".into());
        let mut root = div()
            .id("app-shell")
            .relative()
            .size_full()
            .bg(if show_layer(ShellPreviewLayer::Outer) { theme_backdrop } else { gpui::transparent_black().into() })
            .font(gpui::Font {
                family: root_font_family,
                fallbacks: Some(gpui::FontFallbacks::from_fonts(vec![
                    "MiSans".into(),
                    "Microsoft YaHei UI".into(),
                ])),
                ..Default::default()
            })
            .text_size(px(14.0 * density_scale))
            .line_height(px(23.1 * density_scale))
            .text_color(page_ink)
            .overflow_hidden();
        if show_layer(ShellPreviewLayer::Outer) && let Some(shadow) = outer_layer.as_ref().and_then(|l| l.effect_shadow.clone()) {
            root = root.shadow(vec![shadow]);
        }
        if show_layer(ShellPreviewLayer::Outer) && let Some(layer)=outer_layer.clone(){root=root.child(twilight_ui::appearance_skin::AppearanceSkin::new(twilight_theme::AppearanceLayerScope::OuterPanel).layer(layer));}
        let decoration=|surface:twilight_theme::WorkshopSurface,w:f32,h:f32|{
            let theme=active_theme.as_deref()?;
            if theme.workshop_layers_for(surface).is_empty(){return None;}
            let mut d=if matches!(self.model.active_page_id.as_str(),"workshop-preview-library"|"workshop-preview-settings") {
                twilight_ui::workshop_decoration::WorkshopDecoration::preview_page(surface,w,h,vw)
            } else {
                twilight_ui::workshop_decoration::WorkshopDecoration::new(surface,w,h)
            };
            d.state.empty=self.model.active_surface_empty;
            d.state.loading=self.model.active_surface_loading;
            d.state.done=self.model.active_surface_done;
            d.state.listening=self.model.playback.is_playing;Some(d)
        };
        if show_layer(ShellPreviewLayer::Outer) {root=root.children(decoration(twilight_theme::WorkshopSurface::App,vw,vh));}
        let seek_enabled = !self.model.playback.is_live
            && self.model.playback.duration_sec.is_finite()
            && self.model.playback.duration_sec > 0.;
        let mut root = root
            // The volume and HiFi panels occlude the shell, so its own `on_mouse_move` goes
            // quiet as soon as a drag is over them. Follow the pointer across the whole window.
            .child(gpui::canvas(|_, _, _| (), move |_, _, w, _| {
                frame_time.take();
                w.on_mouse_event(move |ev: &gpui::MouseMoveEvent, phase, w, _cx| {
                    if !phase.bubble() {
                        return;
                    }
                    if let Some((start_x, start_w)) =
                        *hifi_drag_move.lock().unwrap_or_else(|e| e.into_inner())
                    {
                        let new_w =
                            clamp_hifi_panel_width(start_w, start_x, ev.position.x.as_f32(), shell_vw);
                        root_act_move.dispatch(&ShellAction::ResizeHifiPanel(new_w));
                    }
                    if player_bar::move_seek_drag(&seek_move, seek_enabled, ev.position.x.as_f32(), &root_act_move) {
                        w.refresh();
                    }
                    // A release outside the window may never arrive; do not keep changing the volume.
                    let volume_dragging = {
                        let mut held = vol_drag_move.lock().unwrap_or_else(|e| e.into_inner());
                        if *held && !ev.dragging() {
                            *held = false;
                            w.refresh();
                        }
                        *held
                    };
                    let track = *vol_bounds_move.lock().unwrap_or_else(|e| e.into_inner());
                    if volume_dragging && let Some(b) = track {
                        root_act_move.dispatch(&ShellAction::SetVolume(volume_from_vertical_pointer(
                            (ev.position.y - b.top()).as_f32(),
                        )));
                    }
                });
            }).absolute())
            .capture_any_mouse_up(move |ev, w, _cx| {
                if ev.button == MouseButton::Left {
                    *hifi_drag_up.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    if player_bar::finish_seek_drag(&seek_up, seek_enabled, ev.position.x.as_f32(), &root_act_up) { w.refresh(); }
                    if std::mem::take(&mut *vol_drag_up.lock().unwrap_or_else(|e| e.into_inner())) { w.refresh(); }
                }
            })
            .on_mouse_up_out(MouseButton::Left, move |ev, w, _cx| {
                *hifi_drag_up_out.lock().unwrap_or_else(|e| e.into_inner()) = None;
                if player_bar::finish_seek_drag(&seek_up_out, seek_enabled, ev.position.x.as_f32(), &root_act_up_out) { w.refresh(); }
                if std::mem::take(&mut *vol_drag_up_out.lock().unwrap_or_else(|e| e.into_inner())) { w.refresh(); }
            });

        // Main content area positioned by frame/grid metrics + left push clearance when >900px.
        let mut content_underlay = None;
        let mut content_host = div()
            .id("app-shell-content")
            .absolute()
            .left(px(geom.content_rect.x))
            .top(px(geom.content_rect.y))
            .w(px(geom.content_rect.width))
            .h(px(geom.content_rect.height))
            .when(preview_layer!=ShellPreviewLayer::ContentForeground,|h|h.bg(content_surface_bg))
            .overflow_hidden();
        if appearance_workspace || (self.model.active_tool == Some(TitleBarTool::Settings) && geom.custom_grid.is_none()) {
            content_host = content_host
                .left(px(0.0))
                .top(px(40.0))
                .w(px(vw))
                .h(px(vh - 40.0));
        }
        content_host.style().corner_radii = geom.frame.content_radii.to_gpui_refinement();

        if !appearance_workspace && geom.custom_grid.is_none() && geom.frame.content_left_padding > 0.0 {
            content_host = content_host.pl(px(geom.frame.content_left_padding));
        }
        if preview_layer!=ShellPreviewLayer::ContentForeground {
        if let Some(shadow) = inner_layer.as_ref().and_then(|l| l.effect_shadow.clone()) {
            content_host = content_host.shadow(vec![shadow]);
        }
        if let Some(ref th) = active_theme {
            if geom.custom_grid.is_none() && (th.appearance_layers.inner_radius - 8.0).abs() > 0.5 {
                let r = px(th.appearance_layers.inner_radius as f32);
                content_host = content_host.rounded(r);
            }
        }
        if let Some(movie)=&self.wallpaper_video {
            let surface:Arc<dyn gpui::CustomGpuSurface>=movie.clone();
            content_host=content_host.child(gpui::surface(surface).absolute().inset_0().size_full());
        } else if let Some(bmp) = &self.background_bitmap {
            let eff = self.background_effect;
            let fallback_rgba = self
                .background_color
                .as_deref()
                .and_then(twilight_ui::theme_cx::parse_css_color)
                .map(|c| {
                    let rg: gpui::Rgba = c.into();
                    [rg.r, rg.g, rg.b, rg.a]
                })
                .unwrap_or(if dark {
                    [0.09, 0.094, 0.102, 1.0]
                } else {
                    [0.957, 0.957, 0.969, 1.0]
                });
            let fallback_rgba = if window_picture {
                let base: gpui::Rgba = ground.into();
                [base.r, base.g, base.b, 1.]
            } else { fallback_rgba };
            let corner_r = active_theme
                .as_ref()
                .map(|t| t.appearance_layers.inner_radius as f32)
                .unwrap_or(0.0);
            let wp_surface = Arc::new(WallpaperBackdropSurface::new(
                WallpaperBackdropParams {
                    image: Some(bmp.clone()),
                    blur_px: if window_picture { 0. } else { eff.blur as f32 },
                    brightness: if window_picture { 1. } else { (eff.brightness / 100.0) as f32 },
                    dim: if window_picture { 0. } else { (eff.dim / 100.0) as f32 },
                    scale: eff.scale as f32,
                    position_x: (eff.position_x / 100.0) as f32,
                    position_y: (eff.position_y / 100.0) as f32,
                    corner_radius_px: if window_picture { 0. } else { corner_r },
                    opacity: if window_picture { (eff.opacity / 100.) as f32 } else { 1. },
                    fallback_rgba,
                },
                window.scale_factor(),
                self.wallpaper_cache.clone(),
            ));
            let dyn_wp: Arc<dyn gpui::CustomGpuSurface> = wp_surface;
            let surface = gpui::surface(dyn_wp).absolute().inset_0().size_full();
            if window_picture {
                root = root.child(div().absolute().inset_0().bg(ground).child(surface));
            } else {
                content_host = content_host.child(surface);
            }
        } else if window_picture && let Some(p) = &self.background_image {
            let fx = self.background_effect;
            let zoom = fx.scale as f32;
            root = root.child(div().absolute().inset_0().bg(ground).overflow_hidden().child(
                gpui::img(twilight_ui::icons::resolve_image_source(p))
                    .absolute()
                    .left(px(vw * (1. - zoom) * fx.position_x as f32 / 100.))
                    .top(px(vh * (1. - zoom) * fx.position_y as f32 / 100.))
                    .w(px(vw * zoom)).h(px(vh * zoom))
                    .opacity((fx.opacity / 100.) as f32)
                    .object_fit(gpui::ObjectFit::Cover),
            ));
        } else if let Some(p) = &self.background_image {
            content_host = content_host.child(
                gpui::img(twilight_ui::icons::resolve_image_source(p))
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(gpui::ObjectFit::Cover),
            );
            let dim_alpha = (self.background_effect.dim as f32 / 100.0).clamp(0.0, 0.8);
            if dim_alpha > 0.005 {
                content_host = content_host.child(
                    div()
                        .absolute()
                        .inset_0()
                        .size_full()
                        .bg(gpui::Hsla::black().opacity(dim_alpha)),
                );
            }
        }
        // AppBackgroundLayer places these three stationary, token-tinted masks below the page
        // and below the open sidebar. Their centers belong to the window, not its scrollport.
        if self.default_home_ambient_allowed && self.model.preset_id==BuiltInThemePresetId::TwilightEchoDefault
            && self.model.active_page_id=="local-home" && self.model.active_tool.is_none() && !self.model.window.immersive
            && let Some(theme)=active_theme.as_deref().filter(|t|t.surface_material!=twilight_theme::SurfaceMaterial::Transparent){
            const RADIAL:&[u8]=br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><defs><radialGradient id="a"><stop stop-color="#fff"/><stop offset="1" stop-color="#fff" stop-opacity="0"/></radialGradient></defs><circle cx="50" cy="50" r="50" fill="url(#a)"/></svg>"##;
            let dim=if dark{0.6}else{1.};
            let mut ambient=Vec::new();
            for (x,y,r,token,alpha) in [(vw*0.45,840.,360.,"--te-favorite-500",0.03),(vw-20.,300.,420.,"--te-accent-cyan",0.04),(80.,40.,520.,"color.primary.500",0.06)]{
                let radius=r*0.72;
                ambient.push(gpui::svg().data(RADIAL).absolute()
                    .left(px(x-radius-geom.content_rect.x)).top(px(y-radius-geom.content_rect.y)).size(px(2.*radius)).text_color(theme.tokens.color(token).opacity(alpha*dim)).into_any_element());
            }
            if self.model.appearance_reference_preview {
                // WorkshopPreviewScene mounts LocalDashboard directly: its
                // own ambient blobs remain above the main-content background.
                content_host=content_host.children(ambient);
            } else {
                // The live AppBackgroundLayer is outside app-shell, behind its
                // component backgrounds. Transparent author colors show it;
                // opaque colors cover it without changing the decoration state.
                let mut underlay=div().relative().size_full().overflow_hidden().bg(content_surface_bg).children(ambient);
                underlay.style().corner_radii=content_host.style().corner_radii.clone();
                content_underlay=Some(underlay.into_any_element());
                content_host.style().background=None;
            }
        }
        if let Some(layer)=inner_layer.clone(){content_host=content_host.child(twilight_ui::appearance_skin::AppearanceSkin::new(twilight_theme::AppearanceLayerScope::InnerPanel).layer(layer));}
        // Paper Light paints .main-content above the component's skin, including
        // when Studio hides the children to inspect just the inner panel. Page-owned
        // backgrounds and transparent surfaces remove that fill in appearance.css.
        if self.preview_layer.is_some() && self.model.preset_id == BuiltInThemePresetId::PaperLight
            && inner_layer.as_ref().is_some_and(|layer| layer.skin_enabled)
            && let Some(theme)=active_theme.as_deref()
            && theme.surface_material != twilight_theme::SurfaceMaterial::Transparent
            && !theme.resolved_page_background(Some(twilight_theme::AppBackgroundPage::Local)).custom_background {
            content_host=content_host.child(div().absolute().inset_0().bg(theme.tokens.color("surface.app")));
        }
        }
        if self.preview_layer != Some(ShellPreviewLayer::ContentBackground) {
            use twilight_theme::WorkshopSurface as Ws;
            let surface=match (self.model.active_tool,self.model.active_page_id.as_str()){
                (Some(TitleBarTool::Settings),_)|(None,"workshop-preview-settings")=>Some(Ws::Settings),
                (None,"local-home")=>Some(Ws::LocalHome),
                (None,"allSongs"|"playlists"|"albums"|"artists"|"folders"|"genres"|"workshop-preview-library")=>Some(Ws::LocalLibrary),
                (None,"streaming-home"|"discover")=>Some(Ws::StreamingHome),
                (None,"library"|"cloud"|"recent"|"streaming-playlists"|"streaming-favorites")=>Some(Ws::StreamingLibrary),
                _=>None
            };
            if let Some(surface)=surface { content_host=content_host.children(decoration(surface,geom.content_rect.width,geom.content_rect.height)); }
            content_host = content_host.child(page_content);
        }
        if show_layer(ShellPreviewLayer::Content) || matches!(self.preview_layer,Some(ShellPreviewLayer::ContentBackground|ShellPreviewLayer::ContentForeground)) {
            let mut content=twilight_ui::native_style_scope::scope(content_host,twilight_theme::native_style::Element::new("main",&["main-content"]))
                .transformed_background()
                .paint_self(self.preview_layer!=Some(ShellPreviewLayer::ContentForeground));
            if let Some(underlay)=content_underlay {content=content.background_underlay(underlay);}
            root=root.child(content);
        }
        if show_layer(ShellPreviewLayer::Content) && let Some(layer)=inner_layer.clone(){root=root.child(div().absolute().left(px(geom.content_rect.x)).top(px(geom.content_rect.y)).w(px(geom.content_rect.width)).h(px(geom.content_rect.height)).child(twilight_ui::appearance_skin::AppearanceSkin::new(twilight_theme::AppearanceLayerScope::InnerPanel).layer(layer).outside_only()));}

        if let Some(overlay) = &self.page_overlay {
            root = root.child(div().absolute().inset_0().child(overlay.clone()));
        }

        let custom_pb_opt = geom.custom_grid.as_ref().map(|g| g.player_bar);
        let show_player_bar = !geom.player_bar.presentation.hidden
            && self.model.window.has_player_bar
            && !self.model.window.hides_chrome()
            && custom_pb_opt.is_none_or(|pb| pb.is_some());
        let bar_region = show_player_bar.then(|| {
            let mut rect=custom_pb_opt.flatten().unwrap_or(geom.player_bar.bounds);
            if !(self.model.window.mv_cinema_active && self.model.window.mv_cinema_revealed){rect.y+=geom.player_bar.hidden_translate_y_px*progress;}
            rect
        });

        // Sidebar navigation (`SideMenu`) positioned over/alongside content (or via custom Workshop grid).
        if show_layer(ShellPreviewLayer::Navigation) && navigation_allowed {
            let offset = if ordinary_navigation { (self.sidebar_motion.slide.position - 1.) *
                (geom.side_menu.bounds.x + geom.side_menu.bounds.width) } else { 0. };
            if let Some(mut nav_rect) = geom.primary_navigation_rect {
                nav_rect.x += offset;
                self.sidebar_motion.painted_x = offset;
                self.sidebar_focus.sync(&self.model,cx);let sidebar_keys=self.sidebar_focus.controls();
                let sidebar_widgets = if self.preview_layer.is_some() { Some(side_menu::SidebarWidgetsState::default()) } else { cx.try_global::<side_menu::SidebarWidgetsState>().cloned() };
                let mut sm = geom.side_menu;
                sm.bounds = nav_rect;
                let menu = if echo::nova(window, cx) {
                    side_menu_nova::render(
                        &self.model,
                        &sm,
                        &self.actions,
                        active_theme.as_deref(),
                        Some(&self.nav_liquid_surface),
                        Some(&sidebar_keys),
                        sidebar_widgets,
                        fade_labels.then_some(label_alpha),
                        window,
                        cx,
                        bar_region,
                    )
                } else {
                    side_menu::render_menu_controls_with_widgets(
                        &self.model,
                        &sm,
                        &self.actions,
                        active_theme.as_deref(),
                        Some(&self.nav_liquid_surface),
                        Some(&sidebar_keys),
                        sidebar_widgets,
                        fade_labels.then_some(label_alpha),
                        Some((window, cx, bar_region)),
                    )
                };
                root = root.child(
                    div()
                        .absolute()
                        .left(px(nav_rect.x))
                        .top(px(nav_rect.y))
                        .w(px(nav_rect.width))
                        .h(px(nav_rect.height))
                        .child(sidebar_motion::SidebarMotion::mark(self.sidebar_motion.first.clone()))
                        .child(menu)
                        .child(sidebar_motion::SidebarMotion::mark(self.sidebar_motion.last.clone())),
                );
            } else if let Some(paint) = self.sidebar_motion.leaving.clone() {
                let delta = gpui::point(px(offset - self.sidebar_motion.painted_x), px(0.));
                root = root.child(gpui::canvas(|_,_,_| (), move |_,_,w,_| w.paint_snapshot_with_ink(&paint, delta,label_alpha))
                    .absolute().inset_0());
            }
        }

        // Fixed 40px custom chrome TitleBar at top edge (or custom Workshop grid slot).
        #[cfg(target_os="linux")]
        if let Some((page,focus))=&self.wallpaper_page {
            let picture=remote_page::picture(page,focus,window,cx);
            root=root.child(remote_page::keyboard(div().id("wallpaper-page").track_focus(focus).absolute()
                .left(px(geom.content_rect.x)).top(px(geom.content_rect.y)).w(px(geom.content_rect.width)).h(px(geom.content_rect.height))
                .occlude().child(picture),page));
        }
        #[cfg(target_os="macos")]
        if let Some(page)=&self.wallpaper_page {
            root=root.child(div().absolute()
                .left(px(geom.content_rect.x)).top(px(geom.content_rect.y)).w(px(geom.content_rect.width)).h(px(geom.content_rect.height))
                .child(page.clone()));
        }
        let show_titlebar = !self.model.window.hides_chrome();
        if show_titlebar && self.model.active_page_id != "workshop-preview-player" && show_layer(ShellPreviewLayer::Title) {
            if let Some(ref grid) = geom.custom_grid
                && grid.title_bar.is_non_empty()
            {
                root = root.child(
                    div()
                        .absolute()
                        .left(px(grid.title_bar.x))
                        .top(px(grid.title_bar.y))
                        .w(px(grid.title_bar.width))
                        .h(px(grid.title_bar.height))
                        .child(render_title_bar_with_theme(&self.model, &self.actions, active_theme.as_deref())),
                );
            } else {
                root = root.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(TITLEBAR_HEIGHT_PX))
                        .child(title_bar::shell_caption(self, active_theme.as_deref(), window, cx)),
                );
            }
        }

        if !show_player_bar { player_bar::cancel_seek_drag(&self.interaction); }
        // Mirror PlayerBar.useFloatingPanels: a pointer outside the drawer and
        // player dismisses it without consuming the click intended for the page or toolbar.
        *self.interaction.volume_dismiss.lock().unwrap() = (bar_region, self.drawer_modal_open);
        let dismissal = || {
            let actions=self.actions.clone();
            move |e:&gpui::MouseDownEvent, _: &mut Window, _: &mut gpui::App| {
                if !bar_region.is_some_and(|r|r.contains_point(e.position.x.as_f32(),e.position.y.as_f32())) {
                    actions.dispatch(&ShellAction::DismissPlaybackDrawers);
                }
            }
        };
        // Playback Queue drawer sitting directly above the player bar.
        let queue_panel = geom.queue_drawer_rect.map(|q_rect| {
                div()
                    .absolute()
                    .left(px(q_rect.x))
                    .top(px(q_rect.y))
                    .w(px(q_rect.width))
                    .h(px(q_rect.height))
                    .flex().flex_col().justify_end()
                    .child(drawers::render_library_queue_drawer_themed(
                        &self.model,
                        q_rect,
                        &self.actions,
                        self.queue_rows.clone(),
                        self.queue_scroll.clone(),
                        active_theme.as_deref(),
                        (!self.drawer_modal_open).then(||Box::new(dismissal()) as Box<dyn Fn(&gpui::MouseDownEvent,&mut Window,&mut gpui::App)>),
                    )).into_any_element()
        });
        root = root.child(drawer_motion::DrawerMotion::new(drawer_motion::Drawer::Queue, queue_panel, self.model.bar_motion_ms));

        // Floating/attached/mini PlayerBar + anchored upward VolumeDrawer.
        if show_player_bar && show_layer(ShellPreviewLayer::Player) {
            let pb_rect = custom_pb_opt.flatten().unwrap_or(geom.player_bar.bounds);
            let bar_hidden_offset=if self.model.window.mv_cinema_active && self.model.window.mv_cinema_revealed{0.}else{geom.player_bar.hidden_translate_y_px*progress};
            root = root.child(
                div()
                    .absolute()
                    .id("shell-playbar-focus").track_focus(&focus).tab_stop(false)
                    .left(px(pb_rect.x))
                    .top(px(pb_rect.y + bar_hidden_offset))
                    .w(px(pb_rect.width))
                    .h(px(pb_rect.height))
                    .when(geom.player_bar.visualizer_stage_height_px==0.&&progress>0.,|d|d.opacity(1.-progress))
                    .child(render_player_bar_interactive_with_theme(
                        &self.model,
                        &geom.player_bar,
                        Some(self.liquid_surface.clone()),
                        &self.actions,
                        &self.interaction,
                        active_theme.as_deref().map(ActiveThemeState::playback_theme),
                    ))
                    .css_scope("div", &["player-bar-shell"])
                    .css_attribute(shell_css::PLAYER, "")
                    .css_attribute("data-te-playbar-mode", match geom.player_bar.presentation.mode {
                        player_bar::PlayerBarMode::Standard => "standard",
                        player_bar::PlayerBarMode::Mini => "mini",
                        player_bar::PlayerBarMode::Compact => "compact",
                    })
                    .css_attribute("data-te-playbar-hidden", if progress > 0.99 {"true"} else {"false"})
                    .css_attribute("data-te-playbar-visibility", "auto")
                    .playback_document(active_theme.as_deref()),
            );
        }

        // Right-anchored drag-resizable HiFi signal panel (sits above PlayerBar matching Electron).
        let hifi_nova = echo::nova(window, cx);
        let hifi_panel = geom.hifi_panel_rect.filter(|_| !self.hifi_hidden_for_lyrics).map(|hifi_rect| {
                let console = if hifi_nova {
                    hifi_nova::Console::new(
                        &self.model,
                        hifi_rect,
                        &self.actions,
                        &self.interaction,
                        self.hifi_lyrics.clone(),
                        self.output_extras.clone(),
                    )
                    .into_any_element()
                } else {
                    drawers::render_hifi_with_lyrics(
                        &self.model,
                        hifi_rect,
                        &self.actions,
                        &self.interaction,self.hifi_lyrics.clone(),self.output_extras.clone(),
                    )
                };
                div()
                    .absolute()
                    .left(px(hifi_rect.x))
                    .top(px(hifi_rect.y))
                    .w(px(hifi_rect.width))
                    .h(px(hifi_rect.height))
                    .when(!self.drawer_modal_open,|d|d.on_mouse_down_out(dismissal()))
                    .child(console).into_any_element()
        });
        root = root.child(drawer_motion::DrawerMotion::new(drawer_motion::Drawer::Hifi, hifi_panel, if self.hifi_hidden_for_lyrics {0} else {self.model.bar_motion_ms}));

        let debug_slot = self.debug_session_notice.take().or_else(|| {
            self.debug_session_notice_builder
                .as_ref()
                .and_then(|build| build(show_player_bar, window, cx))
        });
        if let Some(slot) = debug_slot {
            root = root.child(shell_notices::render_debug_session_slot(
                slot,
                show_player_bar,
            ));
        }

        if self.preview_layer.is_none() && self.model.active_tool==Some(TitleBarTool::Appearance)
            && active_theme.as_deref().and_then(|t|t.workshop_runtime.as_ref()).is_some_and(|r|r.is_preview) {
            let actions=self.actions.clone();
            let trial_label = match self.model.locale {
                twilight_core::AppLocale::EnUs => "Exit Theme Trial · Esc",
                twilight_core::AppLocale::ZhCn => "退出主题试用 · Esc",
            };
            root=root.child(div().absolute().top(px(12.)).right(px(12.)).occlude()
                .id("workshop-trial-recovery").role(gpui::Role::Button).aria_label(trial_label)
                .px(px(18.)).py(px(12.)).rounded(px(12.)).border_2().border_color(rgb(0x087f79)).bg(rgb(0xffffff)).text_color(rgb(0x152a30)).text_size(px(14.)).cursor_pointer()
                .on_click(move|_,_,_|actions.dispatch(&ShellAction::TriggerPageDock("appearance-end-workshop-trial".into())))
                .child(trial_label)
                .child(gpui::canvas(|bounds,_,_|bounds,|bounds,_,_,cx|twilight_ui::audit::record("workshop-trial-recovery".into(),vec![bounds],cx)).absolute().inset_0()));
        }
        let scope = twilight_ui::native_style_scope::scope(root,twilight_theme::native_style::Element::new("div",&["app-shell"]));
        if let Some(context)=active_theme.as_deref().and_then(twilight_ui::native_style_scope::StyleContext::from_theme) {
            scope.document(context)
        } else {scope}
    }
}

/// Scales shell surface alpha when system window transparency is enabled in [`ActiveThemeState`].
pub fn apply_window_transparency_surface_alpha(
    mut color: gpui::Hsla,
    theme: Option<&ActiveThemeState>,
) -> gpui::Hsla {
    if let Some(th) = theme
        && th.window_transparency.enabled
    {
        let scale = (th.window_transparency.surface_opacity / 100.0).clamp(0.2, 1.0);
        color.a *= scale;
    }
    color
}

#[cfg(test)]
mod tests {
    use super::*;
    use twilight_theme::layout::{
        ThemeShellGrid, ThemeShellGridArea, ThemeShellLayout, ThemeShellNavigationMode,
        ThemeShellSlotId, ThemeShellTrackId,
    };

    #[test]
    fn local_trial_tone_drives_transport_without_changing_the_theme_source() {
        let mut theme = ActiveThemeState::default();
        let selection = theme.selection.clone();
        theme.tone = twilight_theme::ThemeTone::Dark;
        assert_eq!(presented_window_mode(Some(&theme), ThemeMode::Light), ThemeMode::Dark);
        theme.tone = twilight_theme::ThemeTone::PureWhite;
        assert_eq!(presented_window_mode(Some(&theme), ThemeMode::Dark), ThemeMode::Light);
        assert_eq!(presented_window_mode(None, ThemeMode::System), ThemeMode::System);
        assert_eq!(theme.selection, selection);
    }

    #[test]
    fn secondary_pages_hide_the_main_menu_and_restore_its_previous_state() {
        use crate::title_bar::TitleBarItemKind;

        let mut shell = AppShellView::new(&CoreRuntimeInfo::default());
        for width in [800.0, 1280.0] {
            shell.set_viewport_size(width, 800.0);
            for open in [false, true] {
                shell.model.menu_open = open;
                let root = shell.resolve_geometry();
                assert_eq!(root.primary_navigation_rect.is_some(), open);
                assert!(root.title_bar.find(&TitleBarItemKind::Menu).is_some());

                shell.model.can_go_back = true;
                for tool in [TitleBarTool::Settings, TitleBarTool::Plugins, TitleBarTool::Dsp,
                    TitleBarTool::Appearance, TitleBarTool::Zones] {
                    shell.model.active_tool = Some(tool);
                    let detail = shell.resolve_geometry();
                    assert!(detail.primary_navigation_rect.is_none(), "{tool:?}");
                    assert_eq!(detail.frame.content_left_padding, 0.0);
                    assert!(detail.title_bar.find(&TitleBarItemKind::Menu).is_none());
                    assert!(detail.title_bar.find(&TitleBarItemKind::Back).is_some());
                }
                shell.model.active_tool = None;

                shell.model.secondary_page = true;
                assert!(shell.resolve_geometry().primary_navigation_rect.is_none());
                shell.model.secondary_page = false;
                assert_eq!(shell.resolve_geometry().primary_navigation_rect, root.primary_navigation_rect);
            }
        }
    }

    #[test]
    fn custom_workshop_layout_and_navigation_style_project_to_shell_geometry() {
        let info = CoreRuntimeInfo::default();
        let mut shell = AppShellView::new(&info);
        shell.set_viewport_size(1280.0, 800.0);
        shell.model.menu_open = true;

        // 1. Navigation style override from ActiveThemeState (`ThemeModes::navigation::style`)
        let mut theme = ActiveThemeState::default();
        theme
            .runtime
            .modes
            .navigation
            .get_or_insert_with(Default::default)
            .style = Some(twilight_theme::ThemeNavigationStyle::Rail);
        let geom_rail = shell.resolve_geometry_with_theme(Some(&theme));
        assert_eq!(geom_rail.side_menu.style, side_menu::SideMenuStyle::Rail);
        assert!((geom_rail.side_menu.bounds.width - side_menu::SIDE_MENU_RAIL_WIDTH_PX).abs() < 0.01);

        // 2. Workshop custom 4x4 layout (`right-nav`) places navigation on right side of content
        shell.model.custom_layout = Some(ThemeShellLayout {
            navigation: Some(ThemeShellNavigationMode::Persistent),
            desktop: ThemeShellGrid {
                columns: vec![ThemeShellTrackId::Fill, ThemeShellTrackId::Standard],
                rows: vec![
                    ThemeShellTrackId::Standard,
                    ThemeShellTrackId::Fill,
                    ThemeShellTrackId::Standard,
                ],
                areas: vec![
                    vec![
                        ThemeShellGridArea::Slot(ThemeShellSlotId::TitleBar),
                        ThemeShellGridArea::Slot(ThemeShellSlotId::TitleBar),
                    ],
                    vec![
                        ThemeShellGridArea::Slot(ThemeShellSlotId::Content),
                        ThemeShellGridArea::Slot(ThemeShellSlotId::Navigation),
                    ],
                    vec![
                        ThemeShellGridArea::Slot(ThemeShellSlotId::PlayerBar),
                        ThemeShellGridArea::Slot(ThemeShellSlotId::PlayerBar),
                    ],
                ],
            },
            compact: None,
        });
        let geom_custom = shell.resolve_geometry_with_theme(Some(&theme));
        let grid = geom_custom.custom_grid.expect("solved custom grid");
        let nav_rect = grid.navigation.expect("right navigation rect");
        assert!(nav_rect.x > grid.content.x);

        shell.model.active_tool = Some(TitleBarTool::Appearance);
        let workspace = shell.resolve_geometry_with_theme(Some(&theme));
        assert!(workspace.primary_navigation_rect.is_none());
        assert_eq!(workspace.content_rect.width, workspace.frame.content_rect.width);
        shell.model.appearance_live_window = true;
        assert_eq!(
            shell.resolve_geometry_with_theme(Some(&theme)).primary_navigation_rect,
            Some(nav_rect)
        );

        // 3. Window transparency scales shell surface alpha only when enabled
        let base_color: gpui::Hsla = rgb(0x181b22).into();
        assert!((apply_window_transparency_surface_alpha(base_color, Some(&theme)).a - 1.0).abs() < 0.01);
        theme.window_transparency.enabled = true;
        theme.window_transparency.surface_opacity = 45.0;
        let scaled = apply_window_transparency_surface_alpha(base_color, Some(&theme));
        assert!((scaled.a - 0.45).abs() < 0.02);
    }

    #[test]
    fn effective_has_player_bar_and_debug_session_builder_behavior() {
        let info = CoreRuntimeInfo::default();
        let mut shell = AppShellView::new(&info);
        assert!(shell.effective_has_player_bar(None));

        shell.model.player_bar_visibility = player_bar::PlayerBarVisibility::Hidden;
        assert!(!shell.effective_has_player_bar(None));

        shell.model.player_bar_visibility = player_bar::PlayerBarVisibility::Visible;
        shell.model.window.has_player_bar = false;
        assert!(!shell.effective_has_player_bar(None));

        shell.model.window.has_player_bar = true;
        shell.set_debug_session_notice_builder(Some(Arc::new(|has_bar, _, _| {
            assert!(has_bar);
            Some(div().into_any_element())
        })));
        assert!(shell.debug_session_notice_builder.is_some());
        shell.set_debug_session_notice_builder(None);
        assert!(shell.debug_session_notice_builder.is_none());
    }
}
