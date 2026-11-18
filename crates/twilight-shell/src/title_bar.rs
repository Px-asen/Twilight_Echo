//! Pixel-accurate TitleBar geometry, hitbox solver, and GPUI chrome renderer.

use crate::metrics::{ShellRect, TITLEBAR_HEIGHT_PX};
use crate::view_model::{ShellAction, ShellActions, ShellViewModel};
use gpui::prelude::*;
use gpui::{AnyElement, FontWeight, Hsla, MouseButton, WindowControlArea, div, px, rgb, rgba};
use serde::{Deserialize, Serialize};
use twilight_theme::ThemeMode;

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
    } else if model.liquid_glass_chrome {
        if dark {
            rgba(0x17181ab8).into()
        } else {
            rgba(0xf4f4f7cc).into()
        }
    } else if dark {
        rgba(0x16181de0).into()
    } else {
        rgba(0xf4f4f7d8).into()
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
        rgba(0xffffff20).into()
    } else {
        rgba(0x1118271f).into()
    };
    let accent: Hsla = if dark {
        rgb(0xa885f7).into()
    } else {
        rgb(0x7c4dff).into()
    };
    let rule_color: Hsla = if dark {
        rgba(0xffffff1f).into()
    } else {
        rgba(0x1118271f).into()
    };
    (bg, ink, hover_pill, active_pill, accent, rule_color)
}

fn render_pill_button(
    id: impl Into<gpui::ElementId>,
    glyph: &'static str,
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
                .text_size(px(13.0))
                .font_weight(FontWeight::MEDIUM)
                .child(glyph),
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

fn render_win32_caption_button(
    id: &'static str,
    glyph: &'static str,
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
        .text_size(px(12.0))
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
        .child(glyph)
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
            root = root.child(render_pill_button(
                "tb-back",
                "<",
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
            root = root.child(render_pill_button(
                "tb-forward",
                ">",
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
        root = root.child(render_pill_button(
            "tb-menu",
            "=",
            model.menu_open,
            ink,
            hover_pill,
            active_pill,
            accent,
            None,
            ShellAction::ToggleMenu,
            actions.clone(),
        ));
        root = root.child(render_pill_button(
            "tb-login",
            if model.logged_in_label.is_some() {
                "@"
            } else {
                "U"
            },
            false,
            ink,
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
        for dock in &model.page_dock_actions {
            root = root.child(render_pill_button(
                gpui::SharedString::from(format!("tb-dock-{}", dock.id)),
                "*",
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
            root = root.child(render_pill_button(
                gpui::SharedString::from(format!(
                    "tb-plug-{}-{}",
                    plugin.plugin_id, plugin.button_id
                )),
                "+",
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
            ("tb-dsp", "DSP", TitleBarTool::Dsp),
            ("tb-zones", "ZN", TitleBarTool::Zones),
            ("tb-appearance", "TH", TitleBarTool::Appearance),
            ("tb-plugins", "PL", TitleBarTool::Plugins),
            ("tb-settings", "ST", TitleBarTool::Settings),
        ];
        for (id, label, tool) in tools {
            root = root.child(render_pill_button(
                id,
                label,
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
        root = root.child(render_pill_button(
            "tb-notifications",
            if model.do_not_disturb { "Z" } else { "!" },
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
            "_",
            WindowControlArea::Min,
            false,
            ink,
            hover_pill,
            ShellAction::WindowMinimize,
            actions.clone(),
        ));
        let max_glyph = if model.window.fullscreen {
            "[]"
        } else if model.window.maximized {
            "=="
        } else {
            "[ ]"
        };
        root = root.child(render_win32_caption_button(
            "tb-max",
            max_glyph,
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
        "X",
        WindowControlArea::Close,
        true,
        ink,
        hover_pill,
        ShellAction::WindowClose,
        actions.clone(),
    ));

    root.into_any_element()
}
