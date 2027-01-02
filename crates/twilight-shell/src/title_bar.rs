//! TitleBar baseline geometry and CSS-driven GPUI chrome renderer.

use crate::metrics::{ShellRect, TITLEBAR_HEIGHT_PX};
use crate::view_model::{ShellAction, ShellActions, ShellViewModel};
use gpui::prelude::*;
use gpui::{AnyElement, Hsla, WindowControlArea, div, px, rgb, rgba};
use serde::{Deserialize, Serialize};
use twilight_theme::{ThemeIconSlot, ThemeMode};
#[path = "title_bar_css.rs"]
mod css;
#[path = "title_bar_motion.rs"]
mod motion;

/// macOS draws the native traffic lights in the top-left corner instead of custom caption
/// controls; the title bar then skips the Win32 min/max/close cluster and shifts its leading
/// cluster (back / menu / account) clear of the traffic lights.
pub const TITLEBAR_USES_NATIVE_WINDOW_CONTROLS: bool = cfg!(target_os = "macos");
/// Leading inset that keeps the left caption cluster clear of the macOS traffic lights
/// (three 12px buttons ending near x = 66px, plus breathing room).
pub const TITLEBAR_LEADING_INSET_PX: f32 = if TITLEBAR_USES_NATIVE_WINDOW_CONTROLS {
    78.0
} else {
    0.0
};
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

/// Platform caption convention: macOS enters fullscreen; Windows and Linux maximize.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum MaximizeBehavior {
    #[cfg_attr(not(target_os = "macos"), default)]
    Maximize,
    #[cfg_attr(target_os = "macos", default)]
    Fullscreen,
}

#[derive(Debug, PartialEq)]
enum CaptionPress {
    Move,
    ToggleFullscreen,
}

fn macos_caption_press(click_count: usize, fullscreen: bool) -> Option<CaptionPress> {
    match click_count {
        1 if !fullscreen => Some(CaptionPress::Move),
        2 => Some(CaptionPress::ToggleFullscreen),
        _ => None,
    }
}

/// Apply only to empty space in a main-window caption, never to its controls.
pub fn caption_drag_area<E: InteractiveElement>(area: E) -> E {
    // GPUI's macOS backend ignores Drag hit tests. With app_owns_titlebar_drag
    // enabled, AppKit needs the current mouse-down event to start a native move.
    let area = area.window_control_area(WindowControlArea::Drag);
    if !cfg!(target_os = "macos") {
        return area;
    }
    area.on_mouse_down(gpui::MouseButton::Left, |event, window, cx| {
        match macos_caption_press(event.click_count, window.is_fullscreen()) {
            Some(CaptionPress::Move) => window.start_window_move(),
            Some(CaptionPress::ToggleFullscreen) => window.toggle_fullscreen(),
            None => return,
        }
        cx.stop_propagation();
    })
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

/// Baseline caption geometry. CSS and content-sized PageDock bounds are recorded by the renderer.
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

/// Computes fixed baseline caption metrics. PageDock entries reserve a nominal
/// control width here; use the renderer's observed bounds for CSS-sensitive
/// geometry, content-sized labels, responsive clipping, or pointer dispatch.
pub fn compute_title_bar_layout(width: f32, model: &ShellViewModel) -> TitleBarLayout {
    let w = width.max(0.0);
    let bounds = ShellRect::new(0.0, 0.0, w, TITLEBAR_HEIGHT_PX);
    let close_only = model.window.close_only;
    let mut buttons = Vec::new();

    // Left cluster: back/forward + menu + login.
    let mut left_cursor = TITLEBAR_LEADING_INSET_PX;
    if !close_only {
        if model.can_go_back && !model.titlebar_preview && !model.appearance_reference_preview {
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
        for (kind, pressed) in [
            (TitleBarItemKind::Menu, model.menu_open),
            (TitleBarItemKind::Login, false),
        ] {
            if kind == TitleBarItemKind::Menu && !model.allows_primary_navigation() {
                continue;
            }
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

    if !TITLEBAR_USES_NATIVE_WINDOW_CONTROLS {
        push_win_ctrl(TitleBarItemKind::Close);
        if !close_only {
            push_win_ctrl(TitleBarItemKind::MaximizeOrRestore);
            push_win_ctrl(TitleBarItemKind::Minimize);
        }
    }

    let mut divider_rule = None;
    let mut notification_dot = None;

    if !close_only {
        if !TITLEBAR_USES_NATIVE_WINDOW_CONTROLS {
            right_cursor -= TITLEBAR_WINDOW_CONTROLS_MARGIN_LEFT_PX;
            right_cursor -= TITLEBAR_TOOLS_RULE_WIDTH_PX;
            divider_rule = Some(ShellRect::new(
                right_cursor,
                (TITLEBAR_HEIGHT_PX - TITLEBAR_TOOLS_RULE_HEIGHT_PX) * 0.5,
                TITLEBAR_TOOLS_RULE_WIDTH_PX,
                TITLEBAR_TOOLS_RULE_HEIGHT_PX,
            ));
        }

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

        for btn in model
            .plugin_title_buttons
            .iter()
            .rev()
            .filter(|_| !model.titlebar_preview && !model.appearance_reference_preview)
        {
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

fn titlebar_colors(model: &ShellViewModel, mode: ThemeMode) -> (Hsla, Hsla, Hsla, Hsla, Hsla, Hsla) {
    let dark = mode == ThemeMode::Dark || model.window.immersive;
    let bg = if model.window.immersive || model.window.close_only {
        rgba(0x00000000).into()
    } else if model.preset_id == twilight_theme::presets::BuiltInThemePresetId::NeonGradient {
        if dark {
            rgba(0x160928cc).into()
        } else {
            rgba(0xfdf2fce6).into()
        }
    } else if dark {
        rgb(0x111214).into()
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
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1"><path d="M2 8.5h12"/></svg>"#;
const CAPTION_MAXIMIZE_SVG: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1"><rect x="2.5" y="2.5" width="11" height="11"/></svg>"#;
const CAPTION_RESTORE_SVG: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1"><path d="M4.5 4.5v-2h9v9h-2M2.5 4.5h9v9h-9Z"/></svg>"#;
const CAPTION_FULLSCREEN_ENTER_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor"><path d="M6 2.5H2.5V6m7.5-3.5h3.5V6M2.5 10v3.5H6m7.5-3.5v3.5H10"/></svg>"#;
const CAPTION_FULLSCREEN_EXIT_SVG: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1"><path d="M2.5 6H6V2.5M10 2.5V6h3.5M6 13.5V10H2.5m11 0H10v3.5"/></svg>"#;
const CAPTION_CLOSE_SVG: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1"><path d="m2.5 2.5 11 11m0-11-11 11"/></svg>"#;

#[derive(Clone, Debug, PartialEq, Eq)]
struct ButtonCopy {
    name: String,
    hint: String,
}
impl ButtonCopy {
    fn same(text: impl Into<String>) -> Self {
        let name = text.into();
        Self {
            hint: name.clone(),
            name,
        }
    }
}

fn caption_copy(model: &ShellViewModel, kind: TitleBarItemKind) -> ButtonCopy {
    use twilight_core::i18n::{translate, translate_with};
    let tr = |key| translate(model.locale, key);
    let plain = |key| ButtonCopy::same(tr(key));
    match kind {
        TitleBarItemKind::Back => ButtonCopy {
            name: tr("titlebar.back"),
            hint: model
                .back_hint
                .clone()
                .unwrap_or_else(|| tr("titlebar.back")),
        },
        TitleBarItemKind::Forward => {
            ButtonCopy::same(model.forward_hint.clone().unwrap_or_else(|| {
                if model.locale == twilight_core::AppLocale::EnUs {
                    "Forward".into()
                } else {
                    "前进".into()
                }
            }))
        }
        TitleBarItemKind::Menu => ButtonCopy {
            name: tr("titlebar.menu"),
            hint: tr(if model.menu_open {
                "titlebar.menu.collapse"
            } else {
                "titlebar.menu.expand"
            }),
        },
        TitleBarItemKind::Login => {
            if model.titlebar_preview {
                return plain("titlebar.login.default");
            }
            ButtonCopy::same(model.logged_in_label.as_ref().cloned().unwrap_or_else(|| {
                if model.login_button_hint == "流媒体登录" {
                    tr("titlebar.login.default")
                } else {
                    model.login_button_hint.clone()
                }
            }))
        }
        TitleBarItemKind::Tool(tool) => plain(match tool {
            TitleBarTool::Dsp => "titlebar.dsp",
            TitleBarTool::Zones => "titlebar.zones",
            TitleBarTool::Appearance => "titlebar.appearance",
            TitleBarTool::Plugins => "titlebar.plugins",
            TitleBarTool::Settings => "titlebar.settings",
        }),
        TitleBarItemKind::Notification => {
            let base = tr("titlebar.notifications");
            let count = |key, n: usize| {
                if n == 0 {
                    String::new()
                } else {
                    translate_with(model.locale, key, &[("count", n.into())].into())
                }
            };
            let dnd = if model.do_not_disturb {
                tr("titlebar.notifications.dnd")
            } else {
                String::new()
            };
            let tasks = count("titlebar.notifications.tasks", model.active_tasks);
            let unread = count("titlebar.notifications.unread", model.unread_notices);
            ButtonCopy {
                hint: format!("{base}{}", if model.do_not_disturb { &dnd } else { &tasks }),
                name: format!("{base}{dnd}{tasks}{unread}"),
            }
        }
        TitleBarItemKind::Minimize => plain("titlebar.minimize"),
        TitleBarItemKind::MaximizeOrRestore => plain(if model.window.fullscreen {
            "titlebar.fullscreen.exit"
        } else if model.window.maximize_behavior == MaximizeBehavior::Fullscreen {
            "titlebar.fullscreen.enter"
        } else if model.window.maximized {
            "titlebar.window.restore"
        } else {
            "titlebar.window.maximize"
        }),
        TitleBarItemKind::Close => plain("titlebar.close"),
        TitleBarItemKind::PageDock(label) | TitleBarItemKind::PluginButton(label) => {
            ButtonCopy::same(label)
        }
    }
}

fn caption_button(
    button: gpui::Stateful<gpui::Div>,
    copy: ButtonCopy,
    _accent: Hsla,
    action: ShellAction,
    actions: ShellActions,
) -> gpui::Stateful<gpui::Div> {
    let hint = div()
        .id(gpui::SharedString::from(format!("tip:{}", copy.hint)))
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .tooltip(move |_, cx| cx.new(|_| CaptionHint(copy.hint.clone())).into());
    button
        .relative()
        .child(hint)
        .role(gpui::Role::Button)
        .aria_label(copy.name)
        .focusable()
        .tab_stop(true)
        .on_click(move |_, _, _| actions.dispatch(&action))
}

fn render_pill_button(
    id: impl Into<gpui::ElementId>,
    icon: AnyElement,
    copy: ButtonCopy,
    pressed: bool,
    disabled: bool,
    ink: Hsla,
    _hover_pill: Hsla,
    _active_pill: Hsla,
    accent: Hsla,
    overlay_dot: Option<(bool, Hsla)>,
    action: ShellAction,
    actions: ShellActions,
) -> twilight_ui::native_style_scope::NativeStyleScope<gpui::Stateful<gpui::Div>> {
    let label_color = if pressed { accent } else { ink };
    let id = id.into();
    let audit_id = id.to_string();
    let notification = audit_id == "tb-notifications";
    let generated_id = audit_id.clone();
    let mut node = button_semantic(&audit_id, pressed);
    node.state.disabled = disabled;
    let button = div()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(audit_id.clone(), bounds, cx)
        })
        .id(id);
    let button = if disabled {
        button
            .role(gpui::Role::Button)
            .aria_label(copy.name)
            .aria_disabled(true)
    } else {
        caption_button(button, copy, accent, action, actions)
    };
    css::control(
        button
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .w(px(TITLEBAR_CONTROL_WIDTH_PX))
            .h(px(TITLEBAR_CONTROL_HEIGHT_PX))
            .flex_shrink_0()
            .cursor_pointer()
            .text_color(label_color)
            .child(css::Generated(
                twilight_theme::native_style::PseudoElement::Before,
                generated_id.clone(),
            ))
            .child(icon)
            .child(css::Generated(
                twilight_theme::native_style::PseudoElement::After,
                generated_id,
            ))
            .when(notification, |this| {
                this.child(motion::NotificationDot {
                    payload: overlay_dot,
                    ink,
                })
            }),
        node,
    )
}

fn render_slot_pill_button(
    id: impl Into<gpui::ElementId>,
    slot: ThemeIconSlot,
    copy: ButtonCopy,
    icon_size_px: f32,
    pressed: bool,
    disabled: bool,
    ink: Hsla,
    hover_pill: Hsla,
    active_pill: Hsla,
    accent: Hsla,
    overlay_dot: Option<(bool, Hsla)>,
    action: ShellAction,
    actions: ShellActions,
) -> twilight_ui::native_style_scope::NativeStyleScope<gpui::Stateful<gpui::Div>> {
    let icon = css::Icon(slot, icon_size_px).into_any_element();
    render_pill_button(
        id,
        icon,
        copy,
        pressed,
        disabled,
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
    copy: ButtonCopy,
    svg_bytes: &'static [u8],
    control_area: Option<WindowControlArea>,
    _is_close: bool,
    disabled: bool,
    ink: Hsla,
    _hover_bg: Hsla,
    action: ShellAction,
    actions: ShellActions,
) -> AnyElement {
    let button = div()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(id.into(), b, cx))
        .id(id);
    let button = if disabled {
        button
            .role(gpui::Role::Button)
            .aria_label(copy.name)
            .aria_disabled(true)
    } else {
        // Keep the native hit target for Snap Layouts, but don't also run
        // the Win32 caption fallback after queuing the shell action.
        caption_button(button, copy, ink, action, actions)
            .on_click(|_, _, cx| cx.stop_propagation())
    };
    let mut node = button_semantic(id, false);
    node.state.disabled = disabled;
    css::window_control(
        button
            .flex()
            .items_center()
            .justify_center()
            .w(px(TITLEBAR_CONTROL_WIDTH_PX))
            .h(px(TITLEBAR_CONTROL_HEIGHT_PX))
            .flex_shrink_0()
            .cursor_pointer()
            .text_color(ink)
            .when_some(control_area.filter(|_| !disabled), |button, area| {
                button.window_control_area(area)
            })
            .relative()
            .child(css::WindowIcon(svg_bytes))
            .child(css::Generated(
                twilight_theme::native_style::PseudoElement::After,
                id.into(),
            )),
        node,
    )
    .into_any_element()
}

fn button_semantic(id: &str, pressed: bool) -> twilight_theme::native_style::Element {
    let classes: &[&str] = match id {
        "tb-back" => &["back-btn"],
        "tb-menu" => &["menu-btn"],
        "tb-login" => &["login-btn"],
        "tb-dsp" => &["settings-btn", "dsp-btn"],
        "tb-zones" => &["settings-btn", "zones-btn"],
        "tb-appearance" => &["settings-btn", "appearance-btn"],
        "tb-plugins" => &["plugins-btn"],
        "tb-settings" => &["settings-btn"],
        "tb-notifications" => &["control-btn", "notification-btn"],
        "tb-min" => &["control-btn", "minimize"],
        "tb-max" => &["control-btn", "maximize"],
        "tb-close" => &["control-btn", "close"],
        _ if id.starts_with("tb-plug-") => &["settings-btn", "plugin-titlebar-btn"],
        _ => &["page-dock-action"],
    };
    let mut node = css::semantic("button", classes);
    if matches!(id, "tb-menu" | "tb-notifications") {
        node = node.attribute("aria-expanded", if pressed { "true" } else { "false" });
    } else if !matches!(
        id,
        "tb-back" | "tb-login" | "tb-min" | "tb-max" | "tb-close"
    ) {
        node = node.attribute("aria-pressed", if pressed { "true" } else { "false" });
    }
    node
}

struct CaptionHint(String);
impl gpui::Render for CaptionHint {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let mut tip = div()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(4.))
            .border_1()
            .text_size(px(12.));
        if let Some(theme) = twilight_ui::ActiveThemeState::try_global(cx) {
            let p = &theme.palette;
            tip = tip
                .border_color(p.card_border)
                .bg(p.card_bg)
                .text_color(p.fg);
        } else {
            tip = tip.bg(rgb(0x26272b)).text_color(rgb(0xffffff));
        }
        tip.child(self.0.clone())
    }
}
/// Renders the exact 40px TitleBar element tree matching `TitleBar.vue`.
pub fn render_title_bar(model: &ShellViewModel, actions: &ShellActions) -> AnyElement {
    render_title_bar_with_theme(model, actions, None)
}

// Only chrome inputs belong here. In particular, retaining a ShellViewModel
// would keep the entire queue, spectrum, and playback state alive for a caption.
#[derive(PartialEq)]
struct CaptionInputs {
    wallpaper: Option<[bool; 2]>,
    maximized: bool,
    fullscreen: bool,
    maximize_behavior: MaximizeBehavior,
    close_only: bool,
    immersive: bool,
    dock_width: DockWidth,
    scale: f32,
    theme: u64,
    locale: twilight_core::AppLocale,
    preset: twilight_theme::presets::BuiltInThemePresetId,
    surface: TitleSurfaceKind,
    tool: Option<TitleBarTool>,
    navigation: bool,
    menu: bool,
    back: bool,
    back_hint: Option<String>,
    forward_hint: Option<String>,
    account: (Option<String>, Option<String>, String),
    notices: (usize, usize, bool, bool),
    dock: Vec<crate::view_model::PageDockActionItem>,
    center: Vec<crate::view_model::PageDockActionItem>,
    plugins: Vec<crate::view_model::PluginTitleButton>,
    motion: (u32, bool),
    keyboard: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum DockWidth {
    Narrow,
    Compact,
    Wide,
}

impl DockWidth {
    fn for_width(width: f32) -> Self {
        if width <= 640. {
            Self::Narrow
        } else if width <= 1020. {
            Self::Compact
        } else {
            Self::Wide
        }
    }
}

impl CaptionInputs {
    fn new(m: &ShellViewModel, theme: u64, scale: f32, keyboard: bool) -> Self {
        Self {
            // GPUI already invalidates the cached view on a resize. Rendering
            // uncached for every pixel would discard that frame's new cache.
            maximized: m.window.maximized,
            wallpaper: None,
            fullscreen: m.window.fullscreen,
            maximize_behavior: m.window.maximize_behavior,
            close_only: m.window.close_only,
            immersive: m.window.immersive,
            dock_width: DockWidth::for_width(m.window.width),
            scale, theme, locale: m.locale, preset: m.preset_id,
            surface: m.title_surface, tool: m.active_tool, navigation: m.allows_primary_navigation(),
            menu: m.menu_open, back: m.can_go_back, back_hint: m.back_hint.clone(),
            forward_hint: m.forward_hint.clone(),
            account: (m.logged_in_label.clone(), m.logged_in_avatar.clone(), m.login_button_hint.clone()),
            notices: (m.unread_notices, m.active_tasks, m.do_not_disturb, m.notifications_open),
            dock: m.page_dock_actions.clone(), center: m.title_center_pills.clone(),
            plugins: m.plugin_title_buttons.clone(), motion: (m.bar_motion_ms, m.system_reduced_motion),
            keyboard,
        }
    }
}

fn caption_light_ink(wall: twilight_ui::nova::Wallpaper<'_>) -> Option<[bool; 2]> {
    let width = wall.size[0];
    let left = wall.ink([0., 8., 88., 24.])?;
    let right = wall.ink([(width - 408.).max(0.), 8., width.min(408.), 24.])?;
    Some([left.light, right.light])
}

struct Caption {
    shell: gpui::WeakEntity<crate::AppShellView>,
    inputs: Option<CaptionInputs>,
    actions: ShellActions,
}

impl Render for Caption {
    fn render(&mut self, window: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let Some(shell) = self.shell.upgrade() else { return div().into_any_element() };
        let shell = shell.read(cx);
        render_caption(
            &shell.model, &shell.actions, twilight_ui::ActiveThemeState::for_window(window, cx),
            self.inputs.as_ref().and_then(|v| v.wallpaper),
        )
    }
}

pub(super) fn shell_caption(
    shell: &crate::AppShellView,
    theme: Option<&twilight_ui::ActiveThemeState>,
    w: &mut gpui::Window,
    cx: &mut gpui::Context<crate::AppShellView>,
) -> AnyElement {
    let model = &shell.model;
    let wallpaper = if model.window.immersive || model.window.close_only {
        None
    } else if let Some(wall) = twilight_ui::ActiveThemeState::nova_wallpaper(w, cx) {
        caption_light_ink(wall)
    } else if model.window.scroll_behind_caption && model.active_tool != Some(TitleBarTool::Settings) {
        caption_light_ink(twilight_ui::nova::Wallpaper {
            bitmap: shell.background_bitmap.as_ref(),
            effect: twilight_theme::AppBackgroundEffect { opacity: 100., ..shell.background_effect },
            size: [model.window.width, model.window.height],
            ground: if model.theme_mode == ThemeMode::Dark { Hsla::black() } else { Hsla::white() },
        })
    } else {
        None
    };
    let generation = twilight_ui::ActiveThemeState::window_theme_generation(w, cx);
    let Some(generation) = generation.filter(|_| {
        shell.preview_layer.is_none() && shell.theme_override.is_none()
            && !model.titlebar_preview && !model.appearance_reference_preview
            && theme.is_some_and(|t| t.workshop_runtime.is_none())
    }) else {
        return render_caption(model, &shell.actions, theme, wallpaper);
    };
    let owner = cx.weak_entity();
    let caption = w.use_keyed_state("shell-caption", cx, |_, _| Caption {
        shell: owner, inputs: None, actions: shell.actions.clone(),
    });
    let mut inputs = CaptionInputs::new(model, generation, w.scale_factor(), w.last_input_was_keyboard());
    inputs.wallpaper = wallpaper;
    let previous = caption.read(cx);
    let same_handler = match (&previous.actions.on_action, &shell.actions.on_action) {
        (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    };
    if !same_handler || previous.inputs.as_ref() != Some(&inputs) {
        caption.update(cx, |caption, _| {
            caption.inputs = Some(inputs);
            caption.actions = shell.actions.clone();
        });
        // A notification during layout would only invalidate the *next* frame.
        // Render the changed caption immediately, keeping the same entity ID.
        return caption.into_any_element();
    }
    if w.is_a11y_active() || cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
        // Keep the same Caption entity ID so element hover/tooltip state is never
        // dropped while emitting fresh accessibility nodes and per-frame audit bounds.
        return caption.into_any_element();
    }
    caption.cached(gpui::StyleRefinement::default().size_full()).into_any_element()
}

/// Renders the exact 40px TitleBar element tree honoring `ActiveThemeState` (`Material` scope).
pub fn render_title_bar_with_theme(
    model: &ShellViewModel,
    actions: &ShellActions,
    theme: Option<&twilight_ui::ActiveThemeState>,
) -> AnyElement {
    render_caption(model, actions, theme, None)
}

fn render_caption(
    model: &ShellViewModel,
    actions: &ShellActions,
    theme: Option<&twilight_ui::ActiveThemeState>,
    wallpaper: Option<[bool; 2]>,
) -> AnyElement {
    let mode = crate::presented_window_mode(theme, model.theme_mode);
    let (mut bg, mut ink, mut hover_pill, mut active_pill, mut accent, rule_color) =
        titlebar_colors(model, mode);
    let mut mat_shadow = None;
    let mut mat_skin = None;
    let mut lens = None;
    let mut clear = false;
    if let Some(th) = theme {
        accent = th.palette.primary;
        active_pill = th.palette.primary_soft;
        ink = th.palette.fg;
        let mat_layer = th.layer_for(twilight_theme::AppearanceLayerScope::Material);
        let inherited = th.surface_material != twilight_theme::SurfaceMaterial::Transparent
            && th.liquid_glass.titlebar_enabled;
        if !model.window.immersive && !model.window.close_only
            && mat_layer.uses_liquid_glass(inherited)
        {
            let params = twilight_ui::ActiveThemeState::chrome_glass_params(
                Some(th), th.material_tone(), true, Some(&mat_layer.raw.material),
            );
            lens = Some(twilight_ui::LiquidGlassBox::floating("title-lens", px(14.))
                .params(params)
                .box_shadows(Vec::new())
                .absolute().inset_0().size_full());
            bg = Hsla::transparent_black();
        } else if let Some(fill) = mat_layer.body_fill {
            bg = fill;
        } else if mat_layer.material_mode == twilight_theme::ComponentMaterialMode::Solid {
            bg = th.tokens.color("surface.card");
        } else if matches!(
            mat_layer.material_mode,
            twilight_theme::ComponentMaterialMode::Frosted
                | twilight_theme::ComponentMaterialMode::LiquidGlass
        ) {
            bg = th.palette.glass_bg;
        } else if !mat_layer.skin_enabled && (wallpaper.is_some()
            || th.surface_material == twilight_theme::SurfaceMaterial::LiquidGlass
            || th.liquid_glass.navigation_enabled || th.liquid_glass.playbar_enabled)
        {
            clear = true;
            bg = Hsla::transparent_black();
        }
        mat_shadow = mat_layer.effect_shadow.clone();
        if mat_layer.skin_enabled {
            mat_skin = Some(mat_layer);
        }
    }
    if model.window.immersive {
        // PlayingMusic paints one continuous backdrop, including this caption strip.
        bg = Hsla::transparent_black();
        ink = theme.map_or(ink, |theme| {
            crate::player_bar::custom_player_colors(theme).map_or_else(
                || theme.tokens.color("playback.text.page"),
                |(_, text, _)| text,
            )
        });
        hover_pill = ink.opacity(0.08);
        accent = ink;
        mat_shadow = None;
        mat_skin = None;
    }
    let close_only = model.window.close_only;
    let preview = model.titlebar_preview || model.appearance_reference_preview;
    let hidden_cinema = model.window.hides_chrome();
    let tones = wallpaper.filter(|_| clear && !model.window.immersive && !close_only);
    let color = |light| if light { Hsla::white() } else { gpui::rgb(0x151925).into() };
    let leading_ink = tones.map_or(ink, |v| color(v[0]));
    if let Some([_, right]) = tones {
        ink = color(right);
        hover_pill = ink.opacity(0.1);
    }

    let mut root = div()
        .id("title-bar")
        .relative()
        .occlude()
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .h(px(TITLEBAR_HEIGHT_PX))
        .pl(px(TITLEBAR_LEADING_INSET_PX))
        .bg(Hsla::transparent_black())
        .child(gpui::canvas(move |_, _, cx| {
            if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
                let bytes = |c: Hsla| { let c: gpui::Rgba = c.into(); [c.r, c.g, c.b, c.a].map(|v| (v * 255.).round() as u8) };
                cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("titlebar-colors".into(), serde_json::json!({"ink": bytes(ink), "background": bytes(bg), "hover": bytes(hover_pill)}).to_string());
            }
        }, |_, _, _, _| {}).absolute().inset_0())
        .overflow_hidden();

    let liquid = lens.is_some();
    if let Some(lens) = lens {
        root = root.child(lens);
    } else if !clear && !close_only && !model.window.immersive {
        root = root.child(
            css::surface(
                div().absolute().inset_0().size_full().bg(bg),
                "div",
                &["title-bar-background"],
            )
            .generated_paint(),
        );
    }

    if let Some(shadow) = mat_shadow {
        root = root.shadow(vec![shadow]);
    }
    if let Some(layer) = mat_skin {
        root = root.child(
            twilight_ui::appearance_skin::AppearanceSkin::new(
                twilight_theme::AppearanceLayerScope::Material,
            )
            .layer(layer),
        );
    }

    if hidden_cinema {
        root = root.opacity(0.0);
    }

    if !close_only {
        let ink = leading_ink;
        let leading_icon = move |slot| {
            if tones.is_some() {
                twilight_ui::ThemeIcon::new(slot).size(px(TITLEBAR_TOOL_ICON_SIZE_PX))
                    .color(ink).into_any_element()
            } else {
                css::Icon(slot, TITLEBAR_TOOL_ICON_SIZE_PX).into_any_element()
            }
        };
        if model.can_go_back && !preview {
            root = root.child(css::surface_with_ink(
                div().h_full().flex().items_center().flex_shrink_0().child(
                    render_pill_button(
                        "tb-back",
                        leading_icon(ThemeIconSlot::NavigationBack),
                        caption_copy(model, TitleBarItemKind::Back),
                        false,
                        false,
                        ink,
                        hover_pill,
                        active_pill,
                        accent,
                        None,
                        ShellAction::NavigateBack,
                        actions.clone(),
                    ),
                ),
                "div",
                &["title-bar-back", "no-drag"],
                tones.map(|v| v[0]),
            ));
        }
        let mut start = div().h_full().flex().flex_shrink_0();
        if model.allows_primary_navigation() {
            start = start.child(render_pill_button(
                "tb-menu",
                leading_icon(ThemeIconSlot::NavigationMenu),
                caption_copy(model, TitleBarItemKind::Menu),
                false,
                false,
                ink,
                hover_pill,
                active_pill,
                accent,
                None,
                ShellAction::ToggleMenu,
                actions.clone(),
            )
            .css_attribute(
                "aria-expanded",
                if model.menu_open { "true" } else { "false" },
            ));
        }
        let person = move || leading_icon(ThemeIconSlot::NavigationPerson);
        let icon = if let Some(src) = model
            .logged_in_avatar
            .as_deref()
            .filter(|_| !preview && model.logged_in_label.is_some())
        {
            css::surface(
                gpui::img(twilight_ui::resolve_image_source(src))
                    .size(px(18.))
                    .rounded_full()
                    .object_fit(gpui::ObjectFit::Cover)
                    .with_fallback(person)
                    .with_loading(person),
                "img",
                &["user-avatar"],
            )
            .generated_paint()
            .into_any_element()
        } else {
            person()
        };
        start = start.child(render_pill_button(
            "tb-login",
            icon,
            caption_copy(model, TitleBarItemKind::Login),
            false,
            false,
            ink,
            hover_pill,
            active_pill,
            accent,
            None,
            ShellAction::OpenLogin,
            actions.clone(),
        ));
        root = root.child(css::surface_with_ink(
            start, "div", &["title-bar-start", "no-drag"], tones.map(|v| v[0]),
        ));
    }

    // Center drag region expands across all remaining space.
    root = root.child(
        div()
            .id("tb-drag-region")
            .flex_1()
            .h_full()
            .when(!preview, caption_drag_area),
    );

    let mut controls = div()
        .h_full()
        .flex()
        .items_center()
        .min_w_0()
        .flex_shrink(1.);
    if !close_only {
        let mut tools_group = div()
            .id("tb-tools-group")
            .h_full()
            .min_w_0()
            .role(gpui::Role::Group)
            .aria_label(twilight_core::i18n::translate(
                model.locale,
                "titlebar.appTools",
            ))
            .flex()
            .items_center();
        if !model.title_center_pills.is_empty() || !model.page_dock_actions.is_empty() {
            let width = DockWidth::for_width(model.window.width);
            let compact = width != DockWidth::Wide;
            let narrow = width == DockWidth::Narrow;
            let mut row = div()
                .id("page-dock-actions-scroll")
                .flex()
                .items_center()
                .gap(px(2.))
                .min_w_0()
                .overflow_x_scroll();
            let dock = div()
                .id("appearance-page-dock")
                .role(gpui::Role::Toolbar)
                .aria_label(match model.locale {
                    twilight_core::AppLocale::EnUs => "Page Dock",
                    twilight_core::AppLocale::ZhCn => "页面 Dock",
                })
                .flex()
                .relative()
                .top(px(1.))
                .min_w_0()
                .flex_shrink(1.)
                .items_center()
                .gap(px(10.))
                .h(px(32.))
                .max_w(px(440.))
                .ml(px(if narrow { 4. } else { 12. }))
                .mr(px(if narrow { 6. } else { 4. }));
            for (pill, center) in model
                .title_center_pills
                .iter()
                .map(|p| (p, true))
                .chain(model.page_dock_actions.iter().map(|p| (p, false)))
            {
                let id = format!("tb-{}-{}", if center { "cpill" } else { "dock" }, pill.id);
                let item = div()
                    .on_children_prepainted({
                        let id = id.clone();
                        move |b, _, cx| twilight_ui::audit::record(id.clone(), b, cx)
                    })
                    .id(gpui::SharedString::from(id))
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .gap(px(6.))
                    .min_w(px(28.))
                    .h(px(30.))
                    .px(px(8.))
                    .rounded(px(7.))
                    .text_size(px(12.))
                    .line_height(gpui::relative(1.))
                    .whitespace_nowrap()
                    .when(pill.active, |s| s.bg(active_pill))
                    .child(crate::shell_css::Icon(pill.icon, 16.))
                    .when(!compact, |s| {
                        s.child(css::dock(
                            div().line_height(px(16.)).child(pill.title.clone()),
                            "span",
                            &["page-dock-action-label"],
                        ))
                    });
                let item = if pill.disabled {
                    item.role(gpui::Role::Button)
                        .aria_label(pill.title.clone())
                        .aria_disabled(true)
                        .opacity(0.4)
                } else {
                    caption_button(
                        item,
                        ButtonCopy::same(pill.title.clone()),
                        accent,
                        ShellAction::TriggerPageDock(pill.id.clone()),
                        actions.clone(),
                    )
                    .cursor_pointer()
                };
                let mut node = css::semantic("button", &["page-dock-action"])
                    .attribute(css::DOCK, "")
                    .attribute(
                        "data-dock-action",
                        match pill.id.as_str() {
                            "toggle-preview-tone" => "preview-tone",
                            "toggle-3d-preview" => "preview-3d",
                            id => id,
                        },
                    )
                    .attribute("aria-pressed", if pill.active { "true" } else { "false" });
                node.state.disabled = pill.disabled;
                row = row.child(css::control(
                    item.when(
                        matches!(
                            pill.id.as_str(),
                            "toggle-preview-tone" | "toggle-3d-preview"
                        ),
                        |s| s.aria_toggled(pill.active.into()),
                    ),
                    node,
                ));
            }
            tools_group = tools_group.child(css::PageDock(
                dock.child(css::DockActions(row)).child(css::dock(
                    div().w(px(1.)).h(px(16.)).bg(rule_color),
                    "span",
                    &["page-dock-divider"],
                )),
            ));
        }
        for plugin in model.plugin_title_buttons.iter().filter(|_| !preview) {
            let nav_target = format!("plugin-title-btn:{}:{}", plugin.plugin_id, plugin.button_id);
            tools_group = tools_group.child(render_pill_button(
                gpui::SharedString::from(format!(
                    "tb-plug-{}-{}",
                    plugin.plugin_id, plugin.button_id
                )),
                css::PluginIcon.into_any_element(),
                ButtonCopy::same(plugin.title.clone()),
                plugin.active,
                false,
                ink,
                hover_pill,
                active_pill,
                accent,
                None,
                ShellAction::SelectPage(nav_target),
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
            tools_group = tools_group.child(
                render_slot_pill_button(
                    id,
                    slot,
                    caption_copy(model, TitleBarItemKind::Tool(tool)),
                    TITLEBAR_TOOL_ICON_SIZE_PX,
                    model.active_tool == Some(tool),
                    false,
                    ink,
                    hover_pill,
                    active_pill,
                    accent,
                    None,
                    ShellAction::OpenTool(tool),
                    actions.clone(),
                )
                .css_attribute(
                    "aria-pressed",
                    if model.active_tool == Some(tool) {
                        "true"
                    } else {
                        "false"
                    },
                ),
            );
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
        tools_group = tools_group.child(
            render_slot_pill_button(
                "tb-notifications",
                notif_slot,
                caption_copy(model, TitleBarItemKind::Notification),
                TITLEBAR_TOOL_ICON_SIZE_PX,
                model.notifications_open,
                preview,
                ink,
                hover_pill,
                active_pill,
                accent,
                dot_payload,
                ShellAction::ToggleNotifications,
                actions.clone(),
            )
            .css_attribute(
                "aria-expanded",
                if model.notifications_open {
                    "true"
                } else {
                    "false"
                },
            ),
        );

        // The generated divider is a paint child of the tools group, matching
        // its original ::after instead of adding an ordinary semantic sibling.
        // macOS has no custom window controls to divide the tools from.
        if !TITLEBAR_USES_NATIVE_WINDOW_CONTROLS {
            tools_group = tools_group.child(css::Generated(
                twilight_theme::native_style::PseudoElement::After,
                "tools".into(),
            ));
        }
        controls = controls.child(css::surface(tools_group, "div", &["title-bar-tools"]));
    }

    if !TITLEBAR_USES_NATIVE_WINDOW_CONTROLS {
        let mut window_group = div()
            .id("tb-window-group")
            .h_full()
            .role(gpui::Role::Group)
            .aria_label(twilight_core::i18n::translate(
                model.locale,
                "titlebar.windowControls",
            ))
            .flex()
            .items_center()
            .flex_shrink_0();
        if !close_only {
            window_group = window_group.ml(px(TITLEBAR_WINDOW_CONTROLS_MARGIN_LEFT_PX));
        }
        if !close_only {
            window_group = window_group.child(render_win32_caption_button(
                "tb-min",
                caption_copy(model, TitleBarItemKind::Minimize),
                CAPTION_MINIMIZE_SVG,
                Some(WindowControlArea::Min),
                false,
                preview,
                ink,
                hover_pill,
                ShellAction::WindowMinimize,
                actions.clone(),
            ));
            let max_svg = if model.window.fullscreen {
                CAPTION_FULLSCREEN_EXIT_SVG
            } else if model.window.maximize_behavior == MaximizeBehavior::Fullscreen {
                CAPTION_FULLSCREEN_ENTER_SVG
            } else if model.window.maximized {
                CAPTION_RESTORE_SVG
            } else {
                CAPTION_MAXIMIZE_SVG
            };
            window_group = window_group.child(render_win32_caption_button(
                "tb-max",
                caption_copy(model, TitleBarItemKind::MaximizeOrRestore),
                max_svg,
                (!model.window.fullscreen
                    && model.window.maximize_behavior == MaximizeBehavior::Maximize)
                    .then_some(WindowControlArea::Max),
                false,
                preview,
                ink,
                hover_pill,
                ShellAction::WindowMaximizeOrRestore,
                actions.clone(),
            ));
        }

        window_group = window_group.child(render_win32_caption_button(
            "tb-close",
            caption_copy(model, TitleBarItemKind::Close),
            CAPTION_CLOSE_SVG,
            Some(WindowControlArea::Close),
            true,
            preview,
            ink,
            hover_pill,
            ShellAction::WindowClose,
            actions.clone(),
        ));

        controls = controls.child(css::surface(
            window_group,
            "div",
            &["title-bar-window-controls"],
        ));
    }
    root = root.child(css::surface_with_ink(
        controls,
        "div",
        &["title-bar-controls", "no-drag"],
        tones.map(|v| v[1]),
    ));
    let mut classes = vec!["title-bar", if preview { "no-drag" } else { "drag-region" }];
    if close_only {
        classes.push("title-bar-close-only");
    } else if model.window.immersive {
        classes.push("title-bar-immersive");
    } else {
        if liquid {
            classes.push("title-bar-liquid");
        }
        if model.menu_open {
            classes.push("title-bar-menu-open");
        }
        match model.title_surface {
            TitleSurfaceKind::Settings => classes.push("title-bar-settings"),
            TitleSurfaceKind::Streaming => classes.push("title-bar-streaming"),
            _ => {}
        }
    }
    css::Root {
        element: root,
        classes,
        theme: theme.cloned(),
    }
    .into_any_element()
}

#[cfg(test)]
mod caption_tests {
    use super::*;

    #[test]
    fn wallpaper_ink_tracks_crop_opacity_and_override() {
        let bitmap = twilight_gpu_fx::wallpaper_backdrop::WallpaperImageBitmap {
            cache_key: "split".into(), width: 2, height: 1,
            rgba_pixels: vec![0, 0, 0, 255, 255, 255, 255, 255].into(),
        };
        let mut wall = twilight_ui::nova::Wallpaper {
            bitmap: Some(&bitmap), effect: Default::default(), size: [1000., 500.], ground: Hsla::white(),
        };
        assert_eq!(caption_light_ink(wall), Some([true, false]));
        assert!(wall.ink([0., 0., 1000., 500.]).unwrap().backing.a > 0.45);
        wall.effect.opacity = 0.;
        assert_eq!(caption_light_ink(wall), Some([false, false]));
        wall.ground = Hsla::black();
        assert_eq!(caption_light_ink(wall), Some([true, true]));
        wall.effect.opacity = 100.;
        wall.effect.scale = 3.;
        wall.effect.position_x = 100.;
        assert_eq!(caption_light_ink(wall), Some([false, false]));
        wall.effect.text_tone = twilight_theme::BackgroundTextTone::Light;
        assert_eq!(caption_light_ink(wall), Some([true, true]));
    }

    #[test]
    fn macos_caption_double_click_toggles_once_in_either_direction() {
        assert_eq!(macos_caption_press(1, false), Some(CaptionPress::Move));
        assert_eq!(macos_caption_press(1, true), None);
        for fullscreen in [false, true] {
            assert_eq!(
                macos_caption_press(2, fullscreen),
                Some(CaptionPress::ToggleFullscreen)
            );
            assert_eq!(macos_caption_press(3, fullscreen), None);
        }
    }

    #[test]
    fn caption_inputs_track_layout_breakpoints_not_each_resize_or_sidebar_tick() {
        let mut m = ShellViewModel::default();
        let key = |m: &ShellViewModel| CaptionInputs::new(m, 1, 1.5, false);
        let wide = key(&m);
        m.window.width = 1020.5;
        m.window.height = 740.;
        m.window.player_inset_left = 126.;
        assert!(key(&m) == wide);
        m.window.width = 1020.;
        let compact = key(&m);
        assert!(compact != wide);
        m.window.width = 640.5;
        assert!(key(&m) == compact);
        m.window.width = 640.;
        let narrow = key(&m);
        assert!(narrow != compact);
        m.window.immersive = true;
        let immersive = key(&m);
        assert!(immersive != narrow);
        m.window.fullscreen = true;
        assert!(key(&m) != immersive);
    }

    #[test]
    fn caption_inputs_ignore_playback_but_follow_window_and_controls() {
        let mut m = ShellViewModel::default();
        let key = |m: &ShellViewModel| CaptionInputs::new(m, 1, 1.5, false);
        let initial = key(&m);
        m.playback.position_sec = 59.;
        m.playback.spectrum = vec![0.8; 256];
        m.queue.total = 10000;
        assert!(key(&m) == initial);
        assert!(CaptionInputs::new(&m, 2, 1.5, false) != initial);
        m.window.maximized = !m.window.maximized;
        assert!(key(&m) != initial);
        m.window.maximized = !m.window.maximized;
        m.logged_in_label = Some("user".into());
        assert!(key(&m) != initial);
    }
    use twilight_core::AppLocale;
    #[test]
    fn menu_and_caption_actions_use_live_state_and_language() {
        let mut m = ShellViewModel {
            locale: AppLocale::EnUs,
            menu_open: false,
            ..Default::default()
        };
        assert_eq!(
            caption_copy(&m, TitleBarItemKind::Menu),
            ButtonCopy {
                name: "Menu".into(),
                hint: "Expand Navigation".into()
            }
        );
        m.menu_open = true;
        assert_eq!(
            caption_copy(&m, TitleBarItemKind::Menu).hint,
            "Collapse Navigation"
        );
        m.back_hint = Some("Album A".into());
        assert_eq!(
            caption_copy(&m, TitleBarItemKind::Back),
            ButtonCopy {
                name: "Back".into(),
                hint: "Album A".into()
            }
        );
        for (max, full, beh, expected) in [
            (false, false, MaximizeBehavior::Maximize, "Maximize Window"),
            (true, false, MaximizeBehavior::Maximize, "Restore Window"),
            (true, true, MaximizeBehavior::Maximize, "Exit Fullscreen"),
            (
                false,
                false,
                MaximizeBehavior::Fullscreen,
                "Enter Fullscreen",
            ),
        ] {
            m.window.maximized = max;
            m.window.fullscreen = full;
            m.window.maximize_behavior = beh;
            assert_eq!(
                caption_copy(&m, TitleBarItemKind::MaximizeOrRestore).hint,
                expected
            );
        }
        m.locale = AppLocale::ZhCn;
        assert_eq!(caption_copy(&m, TitleBarItemKind::Close).name, "关闭窗口");
    }
    #[test]
    fn notification_hint_is_short_but_its_accessible_name_includes_unread_tasks() {
        let mut m = ShellViewModel {
            locale: AppLocale::EnUs,
            active_tasks: 2,
            unread_notices: 3,
            ..Default::default()
        };
        let n = caption_copy(&m, TitleBarItemKind::Notification);
        assert_eq!(n.hint, "Tasks & Notifications · 2 in progress");
        assert_eq!(n.name, "Tasks & Notifications · 2 in progress, 3 unread");
        m.do_not_disturb = true;
        let n = caption_copy(&m, TitleBarItemKind::Notification);
        assert_eq!(n.hint, "Tasks & Notifications · DND enabled");
        assert_eq!(
            n.name,
            "Tasks & Notifications · DND enabled · 2 in progress, 3 unread"
        );
    }
}
