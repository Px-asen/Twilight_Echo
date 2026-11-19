//! Pixel-accurate TitleBar geometry, hitbox solver, and GPUI chrome renderer.

use crate::metrics::{ShellRect, TITLEBAR_HEIGHT_PX};
use crate::view_model::{ShellAction, ShellActions, ShellViewModel};
use gpui::prelude::*;
use gpui::{AnyElement, Hsla, MouseButton, WindowControlArea, div, px, rgb, rgba, svg};
use serde::{Deserialize, Serialize};
use twilight_theme::{ThemeIconFamily, ThemeIconSlot, ThemeMode};
use twilight_ui::{ThemeIcon, phosphor_glyph_svg};

/// Hitbox width of each interactive titlebar button (`--te-titlebar-control-width: 46px`).
pub const TITLEBAR_CONTROL_WIDTH_PX: f32 = 46.0;
/// Hitbox height of each interactive titlebar button (`height: 100%` of `40px`).
pub const TITLEBAR_CONTROL_HEIGHT_PX: f32 = TITLEBAR_HEIGHT_PX;
/// Vertical inset of visual pill (`inset: 5px 7px`).
pub const TITLEBAR_PILL_INSET_Y_PX: f32 = 5.0;
/// Horizontal inset of visual pill (`inset: 5px 7px`).
pub const TITLEBAR_PILL_INSET_X_PX: f32 = 7.0;
/// Inner visual pill width (`46 - 7 * 2 = 32px`).
pub const TITLEBAR_PILL_WIDTH_PX: f32 = TITLEBAR_CONTROL_WIDTH_PX - TITLEBAR_PILL_INSET_X_PX * 2.0;
/// Inner visual pill height (`40 - 5 * 2 = 30px`).
pub const TITLEBAR_PILL_HEIGHT_PX: f32 =
    TITLEBAR_CONTROL_HEIGHT_PX - TITLEBAR_PILL_INSET_Y_PX * 2.0;
/// Inner visual pill border radius (`border-radius: 9px`).
pub const TITLEBAR_PILL_RADIUS_PX: f32 = 9.0;
/// Notification unread/busy indicator diameter (`5px x 5px`).
pub const TITLEBAR_NOTIFICATION_DOT_SIZE_PX: f32 = 5.0;
/// Notification dot right inset inside its `46x40` button (`right: 12px`).
pub const TITLEBAR_NOTIFICATION_DOT_RIGHT_PX: f32 = 12.0;
/// Notification dot top offset (`top: calc(50% - 9px) = 11px`).
pub const TITLEBAR_NOTIFICATION_DOT_TOP_PX: f32 = TITLEBAR_HEIGHT_PX * 0.5 - 9.0;
/// Divider rule width between tool buttons and window controls (`width: 1px`).
pub const TITLEBAR_TOOLS_RULE_WIDTH_PX: f32 = 1.0;
/// Divider rule height between tool buttons and window controls (`height: 16px`).
pub const TITLEBAR_TOOLS_RULE_HEIGHT_PX: f32 = 16.0;
/// Left margin before minimize/maximize/close (`margin-left: 12px`).
pub const TITLEBAR_WINDOW_CONTROLS_MARGIN_LEFT_PX: f32 = 12.0;
/// Standard icon width/height inside toolbuttons (`16px` / `18px`).
pub const TITLEBAR_ICON_SIZE_PX: f32 = 16.0;
pub const TITLEBAR_TOOL_ICON_SIZE_PX: f32 = 18.0;
/// Windows close hover fill (`#e81123`).
pub const TITLEBAR_CLOSE_HOVER_RGB: u32 = 0xe81123;

/// Active tool button highlighted in the titlebar tool cluster.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TitleBarTool {
    Dsp,
    Zones,
    Appearance,
    Plugins,
    Settings,
}

/// Visual surface classification applied behind the title strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum TitleSurfaceKind {
    #[default]
    Default,
    Settings,
    Streaming,
}

/// Window maximize button action behavior configured in settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum MaximizeBehavior {
    #[default]
    Maximize,
    Fullscreen,
}

/// Semantic identity of every button/indicator laid out inside `TitleBar`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TitleBarItemKind {
    Back,
    Forward,
    Menu,
    Login,
    PageDock(String),
    PluginButton(String),
    Tool(TitleBarTool),
    Notification,
    Minimize,
    MaximizeOrRestore,
    Close,
}

/// Resolved hitbox (`46x40`) and optional inner pill (`32x30`) for a titlebar control.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TitleBarButtonRect {
    pub kind: TitleBarItemKind,
    pub hitbox: ShellRect,
    pub visual_pill: Option<ShellRect>,
    pub pressed: bool,
}

/// Exact geometry layout produced for a `TitleBar` width and model state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TitleBarLayout {
    pub bounds: ShellRect,
    pub buttons: Vec<TitleBarButtonRect>,
    pub drag_region: ShellRect,
    pub divider_rule: Option<ShellRect>,
    pub notification_dot: Option<ShellRect>,
}

impl TitleBarLayout {
    /// Looks up a laid-out control by kind.
    pub fn find(&self, kind: &TitleBarItemKind) -> Option<&TitleBarButtonRect> {
        self.buttons.iter().find(|b| &b.kind == kind)
    }
}

fn pill_inside(hitbox: ShellRect) -> ShellRect {
    ShellRect::new(
        hitbox.x + TITLEBAR_PILL_INSET_X_PX,
        hitbox.y + TITLEBAR_PILL_INSET_Y_PX,
        TITLEBAR_PILL_WIDTH_PX,
        TITLEBAR_PILL_HEIGHT_PX,
    )
}

/// Computes exact pixel hitboxes, pill rects (`32x30` @ inset `5px 7px`), rule (`1x16`), and dot (`5x5`).
pub fn compute_title_bar_layout(width: f32, model: &ShellViewModel) -> TitleBarLayout {
    let w = width.max(0.0);
    let bounds = ShellRect::new(0.0, 0.0, w, TITLEBAR_HEIGHT_PX);
    let close_only = model.window.close_only;
    let mut buttons = Vec::new();

    // Left cluster: back/forward + menu + login.
    let mut left_cursor = 0.0f32;
    if !close_only {
        if model.can_go_back {
            let hitbox = ShellRect::new(
                left_cursor,
                0.0,
                TITLEBAR_CONTROL_WIDTH_PX,
                TITLEBAR_CONTROL_HEIGHT_PX,
            );
            buttons.push(TitleBarButtonRect {
                kind: TitleBarItemKind::Back,
                hitbox,
                visual_pill: Some(pill_inside(hitbox)),
                pressed: false,
            });
            left_cursor += TITLEBAR_CONTROL_WIDTH_PX;
        }
        if model.can_go_forward {
            let hitbox = ShellRect::new(
                left_cursor,
                0.0,
                TITLEBAR_CONTROL_WIDTH_PX,
                TITLEBAR_CONTROL_HEIGHT_PX,
            );
            buttons.push(TitleBarButtonRect {
                kind: TitleBarItemKind::Forward,
                hitbox,
                visual_pill: Some(pill_inside(hitbox)),
                pressed: false,
            });
            left_cursor += TITLEBAR_CONTROL_WIDTH_PX;
        }
        for (kind, pressed) in [
            (TitleBarItemKind::Menu, model.menu_open),
            (TitleBarItemKind::Login, false),
        ] {
            let hitbox = ShellRect::new(
                left_cursor,
                0.0,
                TITLEBAR_CONTROL_WIDTH_PX,
                TITLEBAR_CONTROL_HEIGHT_PX,
            );
            buttons.push(TitleBarButtonRect {
                kind,
                hitbox,
                visual_pill: Some(pill_inside(hitbox)),
                pressed,
            });
            left_cursor += TITLEBAR_CONTROL_WIDTH_PX;
        }
    }

    // Right cluster laid out right-to-left: Close, [Max, Min, 12px margin, 1x16 rule, Notification, Tools...].
    let mut right_cursor = w;
    let mut push_win_ctrl = |kind: TitleBarItemKind| {
        right_cursor -= TITLEBAR_CONTROL_WIDTH_PX;
        let hitbox = ShellRect::new(
            right_cursor,
            0.0,
            TITLEBAR_CONTROL_WIDTH_PX,
            TITLEBAR_CONTROL_HEIGHT_PX,
        );
        buttons.push(TitleBarButtonRect {
            kind,
            hitbox,
            visual_pill: None,
            pressed: false,
        });
    };

    push_win_ctrl(TitleBarItemKind::Close);
    if !close_only {
        push_win_ctrl(TitleBarItemKind::MaximizeOrRestore);
        push_win_ctrl(TitleBarItemKind::Minimize);
    }

    let mut divider_rule = None;
    let mut notification_dot = None;

    if !close_only {
        right_cursor -= TITLEBAR_WINDOW_CONTROLS_MARGIN_LEFT_PX;
        right_cursor -= TITLEBAR_TOOLS_RULE_WIDTH_PX;
        divider_rule = Some(ShellRect::new(
            right_cursor,
            (TITLEBAR_HEIGHT_PX - TITLEBAR_TOOLS_RULE_HEIGHT_PX) * 0.5,
            TITLEBAR_TOOLS_RULE_WIDTH_PX,
            TITLEBAR_TOOLS_RULE_HEIGHT_PX,
        ));

        let mut push_tool_btn = |kind: TitleBarItemKind, pressed: bool| -> ShellRect {
            right_cursor -= TITLEBAR_CONTROL_WIDTH_PX;
            let hitbox = ShellRect::new(
                right_cursor,
                0.0,
                TITLEBAR_CONTROL_WIDTH_PX,
                TITLEBAR_CONTROL_HEIGHT_PX,
            );
            buttons.push(TitleBarButtonRect {
                kind,
                hitbox,
                visual_pill: Some(pill_inside(hitbox)),
                pressed,
            });
            hitbox
        };

        let notif_hitbox = push_tool_btn(TitleBarItemKind::Notification, model.notifications_open);
        if !model.do_not_disturb && (model.unread_notices > 0 || model.active_tasks > 0) {
            notification_dot = Some(ShellRect::new(
                notif_hitbox.right()
                    - TITLEBAR_NOTIFICATION_DOT_RIGHT_PX
                    - TITLEBAR_NOTIFICATION_DOT_SIZE_PX,
                TITLEBAR_NOTIFICATION_DOT_TOP_PX,
                TITLEBAR_NOTIFICATION_DOT_SIZE_PX,
                TITLEBAR_NOTIFICATION_DOT_SIZE_PX,
            ));
        }

        // Built-in right tools in reverse push order matching `TitleBar.vue` visual L->R order:
        // [PageDock] -> [PluginButtons] -> DSP -> Zones -> Appearance -> Plugins -> Settings -> Notification
        push_tool_btn(
            TitleBarItemKind::Tool(TitleBarTool::Settings),
            model.active_tool == Some(TitleBarTool::Settings),
        );
        push_tool_btn(
            TitleBarItemKind::Tool(TitleBarTool::Plugins),
            model.active_tool == Some(TitleBarTool::Plugins),
        );
        push_tool_btn(
            TitleBarItemKind::Tool(TitleBarTool::Appearance),
            model.active_tool == Some(TitleBarTool::Appearance),
        );
        push_tool_btn(
            TitleBarItemKind::Tool(TitleBarTool::Zones),
            model.active_tool == Some(TitleBarTool::Zones),
        );
        push_tool_btn(
            TitleBarItemKind::Tool(TitleBarTool::Dsp),
            model.active_tool == Some(TitleBarTool::Dsp),
        );

        for btn in model.plugin_title_buttons.iter().rev() {
            push_tool_btn(
                TitleBarItemKind::PluginButton(format!("{}:{}", btn.plugin_id, btn.button_id)),
                btn.active,
            );
        }
        for dock in model.page_dock_actions.iter().rev() {
            push_tool_btn(TitleBarItemKind::PageDock(dock.id.clone()), dock.active);
        }
    }

    let drag_region = ShellRect::new(
        left_cursor,
        0.0,
        (right_cursor - left_cursor).max(0.0),
        TITLEBAR_HEIGHT_PX,
    );

    TitleBarLayout {
        bounds,
        buttons,
        drag_region,
        divider_rule,
        notification_dot,
    }
}

fn titlebar_colors(model: &ShellViewModel) -> (Hsla, Hsla, Hsla, Hsla, Hsla, Hsla) {
    let dark = model.theme_mode == ThemeMode::Dark || model.window.immersive;
    let bg = if model.window.immersive || model.window.close_only {
        rgba(0x00000000).into()
    } else if model.preset_id == twilight_theme::presets::BuiltInThemePresetId::NeonGradient {
        if dark {
            rgba(0x160928cc).into()
        } else {
            rgba(0xfdf2fce6).into()
        }
    } else if dark {
        rgb(0x101216).into()
    } else {
        rgb(0xffffff).into()
    };

    let ink: Hsla = if dark {
        rgb(0xf4f7fb).into()
    } else {
        rgb(0x111827).into()
    };
    let hover_pill: Hsla = if dark {
        rgba(0xffffff14).into()
    } else {
        rgba(0x11182710).into()
    };
    let active_pill: Hsla = if dark {
        rgba(0x3b82f626).into()
    } else {
        rgba(0x2563eb1a).into()
    };
    let accent: Hsla = if dark {
        rgb(0x60a5fa).into()
    } else {
        rgb(0x2563eb).into()
    };
    let rule_color: Hsla = if dark {
        rgba(0xffffff1f).into()
    } else {
        rgba(0x1118271f).into()
    };
    (bg, ink, hover_pill, active_pill, accent, rule_color)
}

const CAPTION_MINIMIZE_SVG: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="currentColor"><path d="M2.5 7.5h11v1h-11z"/></svg>"#;
const CAPTION_MAXIMIZE_SVG: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="currentColor"><path d="M2.5 2.5h11v1h-11zM2.5 12.5h11v1h-11zM2.5 3.5h1v9h-1zM12.5 3.5h1v9h-1z"/></svg>"#;
const CAPTION_RESTORE_SVG: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="currentColor"><path d="M2.5 4.5h9v1h-9zM2.5 12.5h9v1h-9zM2.5 5.5h1v7h-1zM10.5 5.5h1v7h-1zM4.5 2.5h9v1h-9zM12.5 3.5h1v8h-1zM11.5 10.5h1v1h-1zM4.5 3.5h1v1h-1z"/></svg>"#;
const CAPTION_FULLSCREEN_EXIT_SVG: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="currentColor"><path d="M2 5.2h3.2V2h1v4.2H2V5.2zm7.8-3.2h1v3.2H14v1H9.8V2zM2 9.8h4.2V14h-1v-3.2H2v-1zm7.8 0H14v1h-3.2V14h-1V9.8z"/></svg>"#;
const CAPTION_CLOSE_SVG: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="currentColor"><path d="M3.2 2.5 8 7.3l4.8-4.8.7.7L8.7 8l4.8 4.8-.7.7L8 8.7l-4.8 4.8-.7-.7L7.3 8 2.5 3.2z"/></svg>"#;

fn dock_icon_slot(id: &str) -> ThemeIconSlot {
    let lower = id.to_ascii_lowercase();
    if lower.contains("search") {
        ThemeIconSlot::NavigationSearch
    } else if lower.contains("refresh") || lower.contains("sync") {
        ThemeIconSlot::NavigationRefresh
    } else if lower.contains("cloud") {
        ThemeIconSlot::NavigationCloud
    } else if lower.contains("filter") {
        ThemeIconSlot::LibrarySearch
    } else {
        ThemeIconSlot::NavigationLayers
    }
}

fn render_svg_icon(bytes: &'static [u8], size_px: f32, color: Hsla) -> AnyElement {
    svg()
        .data(bytes)
        .size(px(size_px))
        .flex_shrink_0()
        .text_color(color)
        .into_any_element()
}

fn render_pill_button(
    id: impl Into<gpui::ElementId>,
    icon: AnyElement,
    pressed: bool,
    ink: Hsla,
    hover_pill: Hsla,
    active_pill: Hsla,
    accent: Hsla,
    overlay_dot: Option<(bool, Hsla)>,
    action: ShellAction,
    actions: ShellActions,
) -> AnyElement {
    let pill_bg = if pressed {
        active_pill
    } else {
        rgba(0x00000000).into()
    };
    let label_color = if pressed { accent } else { ink };

    div()
        .id(id.into())
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .w(px(TITLEBAR_CONTROL_WIDTH_PX))
        .h(px(TITLEBAR_CONTROL_HEIGHT_PX))
        .flex_shrink_0()
        .cursor_pointer()
        .text_color(label_color)
        .on_mouse_down(MouseButton::Left, move |_ev, window, _cx| {
            let _ = window;
            actions.dispatch(&action);
        })
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .w(px(TITLEBAR_PILL_WIDTH_PX))
                .h(px(TITLEBAR_PILL_HEIGHT_PX))
                .rounded(px(TITLEBAR_PILL_RADIUS_PX))
                .bg(pill_bg)
                .hover(move |style| style.bg(hover_pill))
                .child(icon),
        )
        .when_some(overlay_dot, |this, (busy_only, dot_color)| {
            this.child(
                div()
                    .absolute()
                    .top(px(TITLEBAR_NOTIFICATION_DOT_TOP_PX))
                    .right(px(TITLEBAR_NOTIFICATION_DOT_RIGHT_PX))
                    .w(px(TITLEBAR_NOTIFICATION_DOT_SIZE_PX))
                    .h(px(TITLEBAR_NOTIFICATION_DOT_SIZE_PX))
                    .rounded_full()
                    .bg(if busy_only {
                        ink.opacity(0.55)
                    } else {
                        dot_color
                    }),
            )
        })
        .into_any_element()
}

fn render_slot_pill_button(
    id: impl Into<gpui::ElementId>,
    slot: ThemeIconSlot,
    icon_size_px: f32,
    pressed: bool,
    ink: Hsla,
    hover_pill: Hsla,
    active_pill: Hsla,
    accent: Hsla,
    overlay_dot: Option<(bool, Hsla)>,
    action: ShellAction,
    actions: ShellActions,
) -> AnyElement {
    let icon_color = if pressed { accent } else { ink };
    let icon = ThemeIcon::new(slot)
        .size(px(icon_size_px))
        .color(icon_color)
        .into_any_element();
    render_pill_button(
        id,
        icon,
        pressed,
        ink,
        hover_pill,
        active_pill,
        accent,
        overlay_dot,
        action,
        actions,
    )
}

fn render_win32_caption_button(
    id: &'static str,
    svg_bytes: &'static [u8],
    control_area: WindowControlArea,
    is_close: bool,
    ink: Hsla,
    hover_bg: Hsla,
    action: ShellAction,
    actions: ShellActions,
) -> AnyElement {
    let close_hover: Hsla = rgb(TITLEBAR_CLOSE_HOVER_RGB).into();
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .w(px(TITLEBAR_CONTROL_WIDTH_PX))
        .h(px(TITLEBAR_CONTROL_HEIGHT_PX))
        .flex_shrink_0()
        .cursor_pointer()
        .text_color(ink)
        .window_control_area(control_area)
        .hover(move |style| {
            if is_close {
                style.bg(close_hover).text_color(rgb(0xffffff))
            } else {
                style.bg(hover_bg)
            }
        })
        .on_mouse_down(MouseButton::Left, move |_ev, window, _cx| {
            let _ = window;
            actions.dispatch(&action);
        })
        .child(
            svg()
                .data(svg_bytes)
                .size(px(TITLEBAR_ICON_SIZE_PX))
                .flex_shrink_0()
                .text_color(ink),
        )
        .into_any_element()
}

/// Renders the exact 40px TitleBar element tree matching `TitleBar.vue`.
pub fn render_title_bar(model: &ShellViewModel, actions: &ShellActions) -> AnyElement {
    let (bg, ink, hover_pill, active_pill, accent, rule_color) = titlebar_colors(model);
    let close_only = model.window.close_only;
    let hidden_cinema =
        model.window.immersive && model.window.mv_cinema_active && !model.window.mv_cinema_revealed;

    let mut root = div()
        .id("title-bar")
        .occlude()
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .h(px(TITLEBAR_HEIGHT_PX))
        .bg(bg)
        .overflow_hidden();

    if hidden_cinema {
        root = root.opacity(0.0);
    }

    if !close_only {
        if model.can_go_back {
            root = root.child(render_slot_pill_button(
                "tb-back",
                ThemeIconSlot::NavigationBack,
                TITLEBAR_ICON_SIZE_PX,
                false,
                ink,
                hover_pill,
                active_pill,
                accent,
                None,
                ShellAction::NavigateBack,
                actions.clone(),
            ));
        }
        if model.can_go_forward {
            let forward_bytes =
                phosphor_glyph_svg("arrow-right", ThemeIconFamily::Outline).unwrap_or(b"<svg/>");
            root = root.child(render_pill_button(
                "tb-forward",
                render_svg_icon(forward_bytes, TITLEBAR_ICON_SIZE_PX, ink),
                false,
                ink,
                hover_pill,
                active_pill,
                accent,
                None,
                ShellAction::NavigateForward,
                actions.clone(),
            ));
        }
        root = root.child(render_slot_pill_button(
            "tb-menu",
            ThemeIconSlot::NavigationMenu,
            TITLEBAR_ICON_SIZE_PX,
            model.menu_open,
            ink,
            hover_pill,
            active_pill,
            accent,
            None,
            ShellAction::ToggleMenu,
            actions.clone(),
        ));
        let login_tint = if model.logged_in_label.is_some() {
            accent
        } else {
            ink
        };
        root = root.child(render_slot_pill_button(
            "tb-login",
            ThemeIconSlot::NavigationPerson,
            17.5,
            false,
            login_tint,
            hover_pill,
            active_pill,
            accent,
            None,
            ShellAction::OpenLogin,
            actions.clone(),
        ));
    }

    // Center drag region expands across all remaining space.
    root = root.child(
        div()
            .id("tb-drag-region")
            .flex_1()
            .h_full()
            .window_control_area(WindowControlArea::Drag),
    );

    if !close_only {
        if !model.title_center_pills.is_empty() {
            let mut pills_row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .mr(px(8.0));
            for pill in &model.title_center_pills {
                let id_clone = pill.id.clone();
                let act = actions.clone();
                let pill_bg: Hsla = if pill.active {
                    if model.theme_mode == ThemeMode::Dark {
                        rgba(0xffffff18).into()
                    } else {
                        rgba(0x0f172a12).into()
                    }
                } else {
                    rgba(0x00000000).into()
                };
                let pill_fg = if pill.active { ink } else { ink.opacity(0.78) };
                pills_row = pills_row.child(
                    div()
                        .id(gpui::SharedString::from(format!("tb-cpill-{}", pill.id)))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(5.0))
                        .h(px(26.0))
                        .px(px(10.0))
                        .rounded(px(8.0))
                        .bg(pill_bg)
                        .hover(move |s| s.bg(hover_pill))
                        .text_size(px(12.0))
                        .text_color(pill_fg)
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                            act.dispatch(&ShellAction::TriggerPageDock(id_clone.clone()));
                        })
                        .child(pill.title.clone()),
                );
            }
            pills_row = pills_row.child(div().w(px(1.0)).h(px(14.0)).ml(px(4.0)).bg(rule_color));
            root = root.child(pills_row);
        }

        for dock in &model.page_dock_actions {
            root = root.child(render_slot_pill_button(
                gpui::SharedString::from(format!("tb-dock-{}", dock.id)),
                dock_icon_slot(&dock.id),
                TITLEBAR_ICON_SIZE_PX,
                dock.active,
                ink,
                hover_pill,
                active_pill,
                accent,
                None,
                ShellAction::TriggerPageDock(dock.id.clone()),
                actions.clone(),
            ));
        }
        for plugin in &model.plugin_title_buttons {
            let pid = plugin.plugin_id.clone();
            root = root.child(render_slot_pill_button(
                gpui::SharedString::from(format!(
                    "tb-plug-{}-{}",
                    plugin.plugin_id, plugin.button_id
                )),
                ThemeIconSlot::NavigationPlugin,
                16.5,
                plugin.active,
                ink,
                hover_pill,
                active_pill,
                accent,
                None,
                ShellAction::TogglePluginFlyout(pid),
                actions.clone(),
            ));
        }

        let tools = [
            (
                "tb-dsp",
                ThemeIconSlot::PlaybackEqualizer,
                TitleBarTool::Dsp,
            ),
            (
                "tb-zones",
                ThemeIconSlot::NavigationZones,
                TitleBarTool::Zones,
            ),
            (
                "tb-appearance",
                ThemeIconSlot::NavigationAppearance,
                TitleBarTool::Appearance,
            ),
            (
                "tb-plugins",
                ThemeIconSlot::NavigationPlugin,
                TitleBarTool::Plugins,
            ),
            (
                "tb-settings",
                ThemeIconSlot::NavigationSettings,
                TitleBarTool::Settings,
            ),
        ];
        for (id, slot, tool) in tools {
            root = root.child(render_slot_pill_button(
                id,
                slot,
                17.0,
                model.active_tool == Some(tool),
                ink,
                hover_pill,
                active_pill,
                accent,
                None,
                ShellAction::OpenTool(tool),
                actions.clone(),
            ));
        }

        let show_dot =
            !model.do_not_disturb && (model.unread_notices > 0 || model.active_tasks > 0);
        let dot_payload =
            show_dot.then_some((model.unread_notices == 0 && model.active_tasks > 0, accent));
        let notif_slot = if model.do_not_disturb {
            ThemeIconSlot::NavigationQuiet
        } else {
            ThemeIconSlot::NavigationNotification
        };
        root = root.child(render_slot_pill_button(
            "tb-notifications",
            notif_slot,
            16.5,
            model.notifications_open,
            ink,
            hover_pill,
            active_pill,
            accent,
            dot_payload,
            ShellAction::ToggleNotifications,
            actions.clone(),
        ));

        // 1x16px hairline rule + 12px margin before Win32 caption controls.
        root = root.child(
            div()
                .w(px(TITLEBAR_TOOLS_RULE_WIDTH_PX))
                .h(px(TITLEBAR_TOOLS_RULE_HEIGHT_PX))
                .bg(rule_color),
        );
        root = root.child(
            div()
                .w(px(TITLEBAR_WINDOW_CONTROLS_MARGIN_LEFT_PX))
                .h_full(),
        );
    }

    if !close_only {
        root = root.child(render_win32_caption_button(
            "tb-min",
            CAPTION_MINIMIZE_SVG,
            WindowControlArea::Min,
            false,
            ink,
            hover_pill,
            ShellAction::WindowMinimize,
            actions.clone(),
        ));
        let max_svg = if model.window.fullscreen {
            CAPTION_FULLSCREEN_EXIT_SVG
        } else if model.window.maximized {
            CAPTION_RESTORE_SVG
        } else {
            CAPTION_MAXIMIZE_SVG
        };
        root = root.child(render_win32_caption_button(
            "tb-max",
            max_svg,
            WindowControlArea::Max,
            false,
            ink,
            hover_pill,
            ShellAction::WindowMaximizeOrRestore,
            actions.clone(),
        ));
    }

    root = root.child(render_win32_caption_button(
        "tb-close",
        CAPTION_CLOSE_SVG,
        WindowControlArea::Close,
        true,
        ink,
        hover_pill,
        ShellAction::WindowClose,
        actions.clone(),
    ));

    root.into_any_element()
}
