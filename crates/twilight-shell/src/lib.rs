//! Twilight Echo primary window shell (`TitleBar`, `SideMenu`, floating `PlayerBar`, Drawers, and `ShellGrid`).

pub mod drawers;
pub mod hub_pages;
pub mod metrics;
pub mod player_bar;
pub mod shell_grid;
pub mod side_menu;
pub mod title_bar;
pub mod view_model;

use crate::drawers::{
    clamp_hifi_panel_width, render_hifi_panel_interactive, render_library_queue_drawer,
    render_volume_drawer_interactive, resolve_hifi_panel_rect, resolve_queue_drawer_rect,
    volume_from_vertical_pointer,
};
use crate::metrics::{
    ShellFrameMetrics, ShellRect, ShellSize, TITLEBAR_HEIGHT_PX, resolve_shell_frame_metrics,
};
use crate::player_bar::{
    PlayerBarGeometry, render_player_bar_interactive, resolve_player_bar_geometry,
};
use crate::shell_grid::{
    ShellGridSlotSizes, SolvedShellGrid, resolve_preset_shell_profile, solve_shell_layout_grid,
};
use crate::side_menu::{SideMenuGeometry, render_side_menu, resolve_side_menu_geometry};
use crate::title_bar::{TitleBarLayout, compute_title_bar_layout, render_title_bar};
use crate::view_model::{ShellAction, ShellActions, ShellInteractionState, ShellViewModel};
use gpui::prelude::*;
use gpui::{
    AnyElement, Background, Context, IntoElement, MouseButton, Render, SharedString, Window, div,
    linear_color_stop, linear_gradient, px, rgb, rgba,
};
use std::sync::Arc;
use twilight_core::CoreRuntimeInfo;
use twilight_gpu_fx::{
    LiquidGlassSettings, LiquidGlassSurface, LiquidGlassSurfaceParams, MaterialTone,
};
use twilight_theme::ThemeMode;
use twilight_theme::presets::BuiltInThemePresetId;
use twilight_ui::{ActiveThemeState, ShellMetrics};

/// Optional page-content injection hook used by M3 `twilight-app` to mount the routed page view inside the shell content area.
pub type ShellContentRenderer =
    Arc<dyn Fn(&ShellViewModel, &ResolvedShellGeometry) -> AnyElement + Send + Sync>;

/// Unified geometric snapshot across every shell slot, overlay, and breakpoint rule.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedShellGeometry {
    pub frame: ShellFrameMetrics,
    pub title_bar: TitleBarLayout,
    pub player_bar: PlayerBarGeometry,
    pub side_menu: SideMenuGeometry,
    pub custom_grid: Option<SolvedShellGrid>,
    pub content_rect: ShellRect,
    pub queue_drawer_rect: Option<ShellRect>,
    pub hifi_panel_rect: Option<ShellRect>,
}

/// Primary Twilight Echo GPUI application shell view.
pub struct AppShellView {
    pub metrics: ShellMetrics,
    pub status_label: SharedString,
    pub model: ShellViewModel,
    pub actions: ShellActions,
    pub interaction: ShellInteractionState,
    liquid_surface: Arc<LiquidGlassSurface>,
    content_renderer: Option<ShellContentRenderer>,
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
            "Twilight Echo GPUI v{} (TAE {})",
            runtime.app_version, runtime.audio_engine_version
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

        let mut view = Self {
            metrics: ShellMetrics::default(),
            status_label,
            model,
            actions,
            interaction: ShellInteractionState::default(),
            liquid_surface,
            content_renderer: None,
        };
        view.sync_ui_metrics();
        view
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
        let tone = if self.model.theme_mode == ThemeMode::Dark || self.model.window.immersive {
            MaterialTone::Dark
        } else {
            MaterialTone::Light
        };
        self.liquid_surface.update_params(LiquidGlassSurfaceParams {
            settings: LiquidGlassSettings::default(),
            app_tone: tone,
            ..LiquidGlassSurfaceParams::default()
        });
    }

    /// Resolves pixel-accurate rects and metrics for all shell regions (`TitleBar`, `SideMenu`, `ShellGrid`, `PlayerBar`, drawers).
    pub fn resolve_geometry(&self) -> ResolvedShellGeometry {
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
        let side_menu = resolve_side_menu_geometry(&self.model, painted_player_rect);

        let player_bottom_margin =
            if player_bar.presentation.mode == crate::player_bar::PlayerBarMode::Compact {
                0.0
            } else if player_bar.presentation.hidden || !self.model.window.has_player_bar {
                0.0
            } else {
                crate::player_bar::STANDARD_PLAYER_BOTTOM_PX
            };

        let frame = resolve_shell_frame_metrics(
            vw,
            vh,
            self.model.menu_open,
            side_menu.bounds.width,
            player_bar.bounds.height,
            player_bottom_margin,
            self.model.window.immersive,
            self.model.window.scroll_behind_caption,
        );

        let custom_grid = self.model.custom_layout.as_ref().and_then(|layout| {
            solve_shell_layout_grid(
                layout,
                ShellSize {
                    width: vw,
                    height: vh,
                },
                ShellGridSlotSizes {
                    titlebar_height: TITLEBAR_HEIGHT_PX,
                    navigation_width: side_menu.bounds.width,
                    navigation_open: self.model.menu_open,
                    playerbar_height: player_bar.bounds.height,
                    playerbar_visible: self.model.window.has_player_bar
                        && !player_bar.presentation.hidden,
                    immersive: self.model.window.immersive,
                },
            )
        });

        let content_rect = custom_grid
            .as_ref()
            .map(|grid| grid.content)
            .unwrap_or(frame.content_rect);

        let queue_drawer_rect = if self.model.queue.open {
            Some(resolve_queue_drawer_rect(
                vw,
                vh,
                player_bar.bounds,
                player_bar.visualizer_stage_height_px > 0.0,
            ))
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
            custom_grid,
            content_rect,
            queue_drawer_rect,
            hifi_panel_rect,
        }
    }

    fn sync_ui_metrics(&mut self) {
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
        self.sync_liquid_surface_tone();

        let geom = self.resolve_geometry();
        let preset_profile = resolve_preset_shell_profile(self.model.preset_id);
        let dark = self.model.theme_mode == ThemeMode::Dark || self.model.window.immersive;
        let page_ink = if dark { rgb(0xf4f4f8) } else { rgb(0x111827) };
        let page_muted = if dark { rgb(0x94a3b8) } else { rgb(0x64748b) };

        // Resolve true preset backdrop & content surface from ActiveThemeState when available.
        let theme_backdrop: Background = cx
            .try_global::<ActiveThemeState>()
            .map(|theme| {
                let tokens = &theme.tokens;
                match self.model.preset_id {
                    BuiltInThemePresetId::NeonGradient => {
                        let start =
                            tokens
                                .color_opt("background.gradientStart")
                                .unwrap_or_else(|| {
                                    if dark {
                                        rgb(0x4c0a6f).into()
                                    } else {
                                        rgb(0xffbfe6).into()
                                    }
                                });
                        let end = tokens
                            .color_opt("background.gradientEnd")
                            .unwrap_or_else(|| {
                                if dark {
                                    rgb(0x043c54).into()
                                } else {
                                    rgb(0xaaefff).into()
                                }
                            });
                        let angle = tokens.number("background.gradientAngle");
                        let deg = if angle > 0.0 { angle } else { 128.0 };
                        linear_gradient(
                            deg,
                            linear_color_stop(start, 0.0),
                            linear_color_stop(end, 1.0),
                        )
                    }
                    BuiltInThemePresetId::PaperLight => {
                        if dark {
                            rgb(0x171918).into()
                        } else {
                            rgb(0xf5f4ef).into()
                        }
                    }
                    BuiltInThemePresetId::ZenMinimal => {
                        if dark {
                            rgb(0x17191b).into()
                        } else {
                            rgb(0xf6f5f0).into()
                        }
                    }
                    BuiltInThemePresetId::StudioSplit => {
                        if dark {
                            rgb(0x101214).into()
                        } else {
                            rgb(0xe9ebec).into()
                        }
                    }
                    BuiltInThemePresetId::ObsidianGlass => {
                        if dark {
                            rgb(0x151917).into()
                        } else {
                            rgb(0xf8f9f7).into()
                        }
                    }
                    BuiltInThemePresetId::AuroraReference => {
                        if dark {
                            rgb(0x16171f).into()
                        } else {
                            rgb(0xfbfaf8).into()
                        }
                    }
                    BuiltInThemePresetId::TwilightEchoDefault => {
                        if dark {
                            rgb(0x121418).into()
                        } else {
                            rgb(0xf6f7fb).into()
                        }
                    }
                }
            })
            .unwrap_or_else(|| {
                if dark {
                    rgb(0x121418).into()
                } else {
                    rgb(0xf6f7fb).into()
                }
            });

        let content_surface_bg: Background = if self.model.window.immersive {
            rgba(0x00000000).into()
        } else if self.model.preset_id == BuiltInThemePresetId::NeonGradient {
            rgba(0x00000000).into()
        } else {
            theme_backdrop
        };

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
        let seek_drag_move = self.interaction.progress_dragging.clone();
        let seek_bounds_move = self.interaction.progress_track_bounds.clone();
        let seek_drag_up = self.interaction.progress_dragging.clone();
        let seek_drag_up_out = self.interaction.progress_dragging.clone();
        let vol_drag_move = self.interaction.volume_dragging.clone();
        let vol_bounds_move = self.interaction.volume_track_bounds.clone();
        let vol_drag_up = self.interaction.volume_dragging.clone();
        let vol_drag_up_out = self.interaction.volume_dragging.clone();
        let root_act_move = self.actions.clone();
        let shell_vw = vw;

        let mut root = div()
            .id("app-shell")
            .relative()
            .size_full()
            .bg(theme_backdrop)
            .text_color(page_ink)
            .overflow_hidden()
            .on_mouse_move(move |ev, _w, _cx| {
                if let Some((start_x, start_w)) =
                    *hifi_drag_move.lock().unwrap_or_else(|e| e.into_inner())
                {
                    let new_w =
                        clamp_hifi_panel_width(start_w, start_x, ev.position.x.as_f32(), shell_vw);
                    root_act_move.dispatch(&ShellAction::ResizeHifiPanel(new_w));
                }
                if *seek_drag_move.lock().unwrap_or_else(|e| e.into_inner()) {
                    if let Some(b) = *seek_bounds_move.lock().unwrap_or_else(|e| e.into_inner()) {
                        let width = b.size.width.as_f32().max(1.0);
                        let ratio = ((ev.position.x.as_f32() - b.origin.x.as_f32()) / width)
                            .clamp(0.0, 1.0);
                        root_act_move.dispatch(&ShellAction::SeekRatio(ratio));
                    }
                }
                if *vol_drag_move.lock().unwrap_or_else(|e| e.into_inner()) {
                    if let Some(b) = *vol_bounds_move.lock().unwrap_or_else(|e| e.into_inner()) {
                        let v = volume_from_vertical_pointer(
                            ev.position.y.as_f32() - b.origin.y.as_f32(),
                        );
                        root_act_move.dispatch(&ShellAction::SetVolume(v));
                    }
                }
            })
            .on_mouse_up(MouseButton::Left, move |_ev, _w, _cx| {
                *hifi_drag_up.lock().unwrap_or_else(|e| e.into_inner()) = None;
                *seek_drag_up.lock().unwrap_or_else(|e| e.into_inner()) = false;
                *vol_drag_up.lock().unwrap_or_else(|e| e.into_inner()) = false;
            })
            .on_mouse_up_out(MouseButton::Left, move |_ev, _w, _cx| {
                *hifi_drag_up_out.lock().unwrap_or_else(|e| e.into_inner()) = None;
                *seek_drag_up_out.lock().unwrap_or_else(|e| e.into_inner()) = false;
                *vol_drag_up_out.lock().unwrap_or_else(|e| e.into_inner()) = false;
            });

        // Main content area positioned by frame/grid metrics + left push clearance when >900px.
        let mut content_host = div()
            .id("app-shell-content")
            .absolute()
            .left(px(geom.content_rect.x))
            .top(px(geom.content_rect.y))
            .w(px(geom.content_rect.width))
            .h(px(geom.content_rect.height))
            .bg(content_surface_bg)
            .overflow_hidden();
        content_host.style().corner_radii = geom.frame.content_radii.to_gpui_refinement();

        if geom.custom_grid.is_none() && geom.frame.content_left_padding > 0.0 {
            content_host = content_host.pl(px(geom.frame.content_left_padding));
        }
        content_host = content_host.child(page_content);
        root = root.child(content_host);

        // Sidebar navigation (`SideMenu`) positioned over/alongside content.
        if !self.model.window.immersive && !self.model.window.close_only && self.model.menu_open {
            let sm = geom.side_menu;
            root = root.child(
                div()
                    .absolute()
                    .left(px(sm.bounds.x))
                    .top(px(sm.bounds.y))
                    .w(px(sm.bounds.width))
                    .h(px(sm.bounds.height))
                    .child(render_side_menu(&self.model, &sm, &self.actions)),
            );
        }

        // Fixed 40px custom chrome TitleBar at top edge.
        let show_titlebar = !(self.model.window.immersive
            && self.model.window.mv_cinema_active
            && !self.model.window.mv_cinema_revealed);
        if show_titlebar {
            root = root.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(TITLEBAR_HEIGHT_PX))
                    .child(render_title_bar(&self.model, &self.actions)),
            );
        }

        // Playback Queue drawer sitting directly above the player bar.
        if let Some(q_rect) = geom.queue_drawer_rect {
            root = root.child(
                div()
                    .absolute()
                    .left(px(q_rect.x))
                    .top(px(q_rect.y))
                    .w(px(q_rect.width))
                    .h(px(q_rect.height))
                    .child(render_library_queue_drawer(
                        &self.model,
                        q_rect,
                        &self.actions,
                    )),
            );
        }

        // Floating/attached/mini PlayerBar + anchored upward VolumeDrawer.
        if !geom.player_bar.presentation.hidden && self.model.window.has_player_bar {
            let pb_rect = geom.player_bar.bounds;
            let bar_hidden_offset =
                if geom.player_bar.presentation.auto_hide && !self.model.auto_hide_revealed {
                    geom.player_bar.hidden_translate_y_px
                } else {
                    0.0
                };
            root = root.child(
                div()
                    .absolute()
                    .left(px(pb_rect.x))
                    .top(px(pb_rect.y + bar_hidden_offset))
                    .w(px(pb_rect.width))
                    .h(px(pb_rect.height))
                    .child(render_player_bar_interactive(
                        &self.model,
                        &geom.player_bar,
                        Some(self.liquid_surface.clone()),
                        &self.actions,
                        &self.interaction,
                    )),
            );

            if self.model.volume_drawer_open && bar_hidden_offset == 0.0 {
                root = root.child(
                    div()
                        .absolute()
                        .right(px((vw - pb_rect.right() + 72.0).max(18.0)))
                        .bottom(px(
                            vh - pb_rect.y + crate::drawers::VOLUME_DRAWER_MARGIN_BOTTOM_PX
                        ))
                        .child(render_volume_drawer_interactive(
                            &self.model,
                            &self.actions,
                            &self.interaction,
                        )),
                );
            }
        }

        // Right-anchored drag-resizable HiFi signal panel (sits above PlayerBar matching Electron).
        if let Some(hifi_rect) = geom.hifi_panel_rect {
            root = root.child(
                div()
                    .absolute()
                    .left(px(hifi_rect.x))
                    .top(px(hifi_rect.y))
                    .w(px(hifi_rect.width))
                    .h(px(hifi_rect.height))
                    .child(render_hifi_panel_interactive(
                        &self.model,
                        hifi_rect,
                        &self.actions,
                        &self.interaction,
                    )),
            );
        }

        root
    }
}
