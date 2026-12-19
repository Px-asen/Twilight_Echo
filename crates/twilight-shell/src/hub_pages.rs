//! Hub pages for Streaming, Login, Radio & Podcasts, Network Sources, Zones & Cast,
//! Extensions / Plugins, Declarative Experience UI Trees (`ExperienceUiSchema`), and the
//! native 3D GPUI Rhine Lab Archive & Provenance Inspector.
//!
//! All views are callback- and model-driven (`*PageModel` + `*Actions`) so M4 `twilight-app`
//! binds them directly to `twilight-core`, `twilight-network`, `twilight-plugins`, and
//! `twilight-bridge` without cross-worker crate coupling.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Context, ElementId, FontWeight, Hsla, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, PathBuilder, Pixels,
    Point, Render, RenderOnce, ScrollHandle, SharedString, Window, canvas, div, img,
    linear_color_stop, linear_gradient, point, px, rgb, rgba, size,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use twilight_theme::ThemeIconSlot;
use twilight_ui::{
    ActiveLocaleState, ActiveThemeState, BohrButton, BohrButtonSize, BohrButtonVariant,
    BohrIconButton, BohrInput, BohrSlider, BohrSwitch, ContextMenuEntry, ContextMenuOverlay,
    CoverImg, ExplicitBadge, FluidBackdropView, LiquidGlassBox, OverlayScrollbar, ProgressScrubBar,
    SearchField, ThemeIcon, UiLocale, l, resolve_image_source, ui_svg_icon, ui_svgs,
};

mod experience;
mod login;
mod network;
mod plugins;
mod radio;
mod rhine_archive;
mod streaming;
mod zones;

pub use experience::*;
pub use login::*;
pub use network::*;
pub use plugins::*;
pub use radio::*;
pub use rhine_archive::*;
pub use streaming::*;
pub use zones::*;

#[path = "network_form.rs"]
mod network_form;
#[path = "network_view.rs"]
mod network_view;

#[path = "search_page.rs"]
pub(crate) mod search_page;
#[path = "zone_dialogs.rs"]
pub mod zone_dialogs;
pub use zone_dialogs::*;
#[path = "plugin_modals.rs"]
pub mod plugin_modals;
pub use plugin_modals::*;

#[path="podcast_page.rs"]
mod podcast_page;

#[path="zone_group_card.rs"] mod zone_group_card;
#[path="zone_visuals.rs"] mod zone_visuals;
#[path="zone_processing.rs"] mod zone_processing;
#[path="zone_signal.rs"] mod zone_signal;
#[path="zone_queue.rs"] mod zone_queue;
#[path="zones_nova.rs"] mod zones_nova;

/// Generic `Render` host wrapper for mounting any [`IntoElement`] hub view as a stateful GPUI `Entity`.
pub struct HubPageHost<V: Clone + IntoElement + 'static> {
    pub view: V,
}

impl<V: Clone + IntoElement + 'static> HubPageHost<V> {
    pub fn new(view: V) -> Self {
        Self { view }
    }
}

impl<V: Clone + IntoElement + 'static> Render for HubPageHost<V> {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.view.clone()
    }
}

/// Thread-safe callback bus shared across interactive sub-controls inside a hub view.
#[derive(Clone)]
pub struct ActionBus<A> {
    handler: Option<Arc<dyn Fn(&A) + Send + Sync>>,
}

impl<A> Default for ActionBus<A> {
    fn default() -> Self {
        Self { handler: None }
    }
}

impl<A> std::fmt::Debug for ActionBus<A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActionBus")
            .field("attached", &self.handler.is_some())
            .finish()
    }
}

impl<A> ActionBus<A> {
    pub fn with_handler(handler: impl Fn(&A) + Send + Sync + 'static) -> Self {
        Self {
            handler: Some(Arc::new(handler)),
        }
    }

    pub fn emit(&self, action: &A) {
        if let Some(cb) = &self.handler {
            cb(action);
        }
    }
}

// ============================================================================
// Shared Theme & Layout Helpers
// ============================================================================

#[derive(Clone, Copy)]
struct HubPalette {
    embedded: bool,
    primary: Hsla,
    primary_soft: Hsla,
    primary_line: Hsla,
    card_bg: Hsla,
    card_border: Hsla,
    subtle_bg: Hsla,
    hover_bg: Hsla,
    active_bg: Hsla,
    fg: Hsla,
    fg_muted: Hsla,
    danger: Hsla,
    danger_soft: Hsla,
    success: Hsla,
    warning: Hsla,
    info: Hsla,
    radius_sm: Pixels,
    radius_md: Pixels,
    radius_lg: Pixels,
}

impl HubPalette {
    fn resolve(cx: &App) -> Self {
        Self::from_theme(ActiveThemeState::try_global(cx))
    }
    fn from_theme(theme: Option<&ActiveThemeState>) -> Self {
        if let Some(t) = theme {
            let p = &t.palette;
            Self {
                embedded: false,
                primary: p.primary,
                primary_soft: p.primary_soft,
                primary_line: p.primary_line,
                card_bg: p.card_bg,
                card_border: p.card_border,
                subtle_bg: p.subtle_bg,
                hover_bg: p.hover_bg,
                active_bg: p.active_bg,
                fg: p.fg,
                fg_muted: p.fg_muted,
                danger: p.danger,
                danger_soft: p.danger_soft,
                success: p.success,
                warning: p.warning,
                info: p.info,
                radius_sm: p.control_radius_sm,
                radius_md: p.control_radius_md,
                radius_lg: p.control_radius_lg,
            }
        } else {
            let primary: Hsla = rgb(0x3b82f6).into();
            let danger: Hsla = rgb(0xef4444).into();
            Self {
                embedded: false,
                primary,
                primary_soft: primary.opacity(0.14),
                primary_line: primary.opacity(0.28),
                card_bg: rgba(0xffffff0f).into(),
                card_border: rgba(0xffffff1c).into(),
                subtle_bg: rgba(0xffffff09).into(),
                hover_bg: rgba(0xffffff16).into(),
                active_bg: rgba(0xffffff22).into(),
                fg: rgb(0xf4f4f8).into(),
                fg_muted: rgb(0x94a3b8).into(),
                danger,
                danger_soft: danger.opacity(0.14),
                success: rgb(0x22c55e).into(),
                warning: rgb(0xf59e0b).into(),
                info: rgb(0x38bdf8).into(),
                radius_sm: px(8.0),
                radius_md: px(12.0),
                radius_lg: px(16.0),
            }
        }
    }

    fn tone_color(&self, tone: HubBadgeTone) -> (Hsla, Hsla, Hsla) {
        match tone {
            HubBadgeTone::Neutral => (self.subtle_bg, self.fg_muted, self.card_border),
            HubBadgeTone::Accent => (self.primary_soft, self.primary, self.primary_line),
            HubBadgeTone::Success => (
                self.success.opacity(0.14),
                self.success,
                self.success.opacity(0.30),
            ),
            HubBadgeTone::Warning => (
                self.warning.opacity(0.15),
                self.warning,
                self.warning.opacity(0.32),
            ),
            HubBadgeTone::Danger => (self.danger_soft, self.danger, self.danger.opacity(0.32)),
            HubBadgeTone::Info => (self.info.opacity(0.14), self.info, self.info.opacity(0.30)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HubBadgeTone {
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
    Info,
}

fn hub_badge(label: impl Into<SharedString>, tone: HubBadgeTone, pal: &HubPalette) -> AnyElement {
    let (bg, fg, border) = pal.tone_color(tone);
    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .whitespace_nowrap()
        .gap(px(4.0))
        .px(px(8.0))
        .py(px(2.0))
        .rounded(px(999.0))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_size(px(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .child(label.into())
        .into_any_element()
}

fn hub_card(pal: &HubPalette) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .p(px(16.0))
        .rounded(pal.radius_lg)
        .bg(pal.card_bg)
        .border_1()
        .border_color(pal.card_border)
        .when(pal.embedded, |d| d.rounded_none().bg(gpui::Hsla::transparent_black()).border_0().border_b_1())
}

fn hub_header(
    kicker: &str,
    title: impl Into<SharedString>,
    subtitle: Option<SharedString>,
    trailing: Option<AnyElement>,
    pal: &HubPalette,
) -> AnyElement {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .w_full()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .min_w_0()
                .child(
                    div()
                        .text_size(px(10.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(pal.primary)
                        .child(kicker.to_string()),
                )
                .child(
                    div()
                        .text_size(px(26.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(pal.fg)
                        .child(title.into()),
                )
                .when_some(subtitle, |this, sub| {
                    this.child(
                        div()
                            .text_size(px(13.0))
                            .text_color(pal.fg_muted)
                            .child(sub),
                    )
                }),
        )
        .when_some(trailing, |this, right| this.child(right))
        .into_any_element()
}

fn hub_banner(message: impl Into<SharedString>, is_error: bool, pal: &HubPalette) -> AnyElement {
    let (bg, fg, border) = if is_error {
        pal.tone_color(HubBadgeTone::Danger)
    } else {
        pal.tone_color(HubBadgeTone::Info)
    };
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .w_full()
        .px(px(14.0))
        .py(px(10.0))
        .rounded(pal.radius_md)
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_size(px(13.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(
            ThemeIcon::new(if is_error {
                ThemeIconSlot::NavigationNotification
            } else {
                ThemeIconSlot::NavigationRefresh
            })
            .size(px(15.0))
            .color(fg),
        )
        .child(div().flex_1().min_w_0().child(message.into()))
        .into_any_element()
}

fn hub_empty_state(
    slot: ThemeIconSlot,
    title: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    action: Option<BohrButton>,
    pal: &HubPalette,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(10.0))
        .w_full()
        .py(px(48.0))
        .px(px(24.0))
        .rounded(pal.radius_lg)
        .bg(pal.subtle_bg)
        .border_1()
        .border_color(pal.card_border)
        .child(ThemeIcon::new(slot).size(px(36.0)).color(pal.fg_muted))
        .child(
            div()
                .text_size(px(16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.fg)
                .child(title.into()),
        )
        .child(
            div()
                .text_size(px(13.0))
                .text_color(pal.fg_muted)
                .child(hint.into()),
        )
        .when_some(action, |this, btn| this.child(btn))
        .into_any_element()
}

fn scrollable_page_frame(
    scroll_id: &'static str,
    window: &mut Window,
    cx: &mut App,
    content: impl IntoElement,
) -> AnyElement {
    let handle_entity = window.use_keyed_state(
        ElementId::Name(SharedString::from(format!("{scroll_id}-handle"))),
        cx,
        |_, _| ScrollHandle::new(),
    );
    let scroll_handle = handle_entity.read(cx).clone();
    div()
        .relative()
        .size_full()
        .child(
            div()
                .id(ElementId::Name(SharedString::from(scroll_id)))
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&scroll_handle)
                .px(px(32.0))
                .pt(px(28.0))
                .pb(px(124.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(20.0))
                        .w_full()
                        .max_w(px(1180.0))
                        .mx_auto()
                        .child(content),
                ),
        )
        .child(
            div()
                .absolute()
                .top(px(8.0))
                .bottom(px(8.0))
                .right(px(2.0))
                .child(
                    OverlayScrollbar::from_scroll_handle(
                        ElementId::Name(SharedString::from(format!("{scroll_id}-bar"))),
                        &scroll_handle,
                    )
                    .near(true),
                ),
        )
        .into_any_element()
}

fn make_focus_handle(id: &str, window: &mut Window, cx: &mut App) -> gpui::FocusHandle {
    let ent = window.use_keyed_state(
        ElementId::Name(SharedString::from(format!("{id}-focus"))),
        cx,
        |_, cx| cx.focus_handle(),
    );
    ent.read(cx).clone()
}

/// Builds a masked [`BohrInput`] backed by `SettingsTextInput` (`EntityInputHandler` / `WM_CHAR` / IME).
fn build_secret_input(
    id: impl Into<SharedString>,
    raw_value: String,
    placeholder: impl Into<SharedString>,
    disabled: bool,
    focus_handle: Option<gpui::FocusHandle>,
    pal: &HubPalette,
    on_change: impl Fn(String, &mut Window, &mut App) + 'static,
    on_submit: Option<Arc<dyn Fn(&str, &mut Window, &mut App)>>,
) -> BohrInput {
    let mut input = BohrInput::new(ElementId::Name(id.into()), raw_value)
        .masked(true)
        .placeholder(placeholder)
        .disabled(disabled)
        .h(px(36.0))
        .w_full()
        .rounded(pal.radius_md)
        .on_change(on_change);
    if let Some(fh) = focus_handle {
        input = input.track_focus(fh);
    }
    if let Some(sub) = on_submit {
        input = input.on_submit(move |val, win, app| sub(val, win, app));
    }
    input
}

/// Renders a masked password/secret text input that edits the real unmasked string cleanly
/// via [`BohrInput`] (`SettingsTextInput` `EntityInputHandler` for `WM_CHAR` / IME) and records
/// its bounds in [`twilight_ui::audit`].
fn render_secret_input(
    id: impl Into<SharedString>,
    raw_value: String,
    placeholder: impl Into<SharedString>,
    disabled: bool,
    focus_handle: gpui::FocusHandle,
    pal: &HubPalette,
    _window: &Window,
    on_change: impl Fn(String, &mut Window, &mut App) + 'static,
    on_submit: Option<Arc<dyn Fn(&str, &mut Window, &mut App)>>,
) -> AnyElement {
    let id_str: SharedString = id.into();
    let audit_id = id_str.to_string();
    let input = build_secret_input(
        id_str,
        raw_value,
        placeholder,
        disabled,
        Some(focus_handle),
        pal,
        on_change,
        on_submit,
    );
    div()
        .w_full()
        .min_w_0()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(audit_id.clone(), bounds, cx);
        })
        .child(input)
        .into_any_element()
}

/// Formats seconds cleanly as `MM:SS` or `H:MM:SS`.
pub fn format_duration_mmss(seconds: f64) -> String {
    if !seconds.is_finite() || seconds <= 0.0 {
        return "--:--".to_string();
    }
    let total = seconds.floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Formats byte sizes cleanly (`B`, `KB`, `MB`, `GB`, `TB`).
pub fn format_byte_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut val = bytes as f64 / 1024.0;
    let mut unit = UNITS[0];
    for next in &UNITS[1..] {
        if val < 1024.0 {
            break;
        }
        val /= 1024.0;
        unit = next;
    }
    if val >= 100.0 {
        format!("{val:.0} {unit}")
    } else {
        format!("{val:.1} {unit}")
    }
}

fn deterministic_hash_u64(input: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in input.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Renders either an authentic `data:image/...` QR PNG or a crisp deterministic QR-style preview matrix.
fn render_qr_preview_box(
    id: &str,
    data_uri: Option<&str>,
    seed_url: &str,
    size_px: f32,
    pal: &HubPalette,
) -> AnyElement {
    if let Some(uri) = data_uri
        && !uri.trim().is_empty()
    {
        return div()
            .id(ElementId::Name(SharedString::from(id.to_string())))
            .size(px(size_px))
            .p(px(8.0))
            .rounded(pal.radius_md)
            .bg(Hsla::white())
            .border_1()
            .border_color(pal.card_border)
            .child(
                img(resolve_image_source(uri))
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            )
            .into_any_element();
    }

    let seed = seed_url.to_string();
    div()
        .id(ElementId::Name(SharedString::from(id.to_string())))
        .size(px(size_px))
        .p(px(10.0))
        .rounded(pal.radius_md)
        .bg(Hsla::white())
        .border_1()
        .border_color(pal.card_border)
        .child(
            canvas(
                move |bounds, _, _| bounds,
                move |bounds, _, win, _| {
                    let grid = 15usize;
                    let cell = f32::from(bounds.size.width).min(f32::from(bounds.size.height))
                        / grid as f32;
                    let ink = rgb(0x0f172a);
                    let h0 = deterministic_hash_u64(&seed);
                    for row in 0..grid {
                        for col in 0..grid {
                            let in_tl = row < 5 && col < 5;
                            let in_tr = row < 5 && col >= grid - 5;
                            let in_bl = row >= grid - 5 && col < 5;
                            let finder_on = |r: usize, c: usize| -> bool {
                                r == 0 || r == 4 || c == 0 || c == 4 || (r == 2 && c == 2)
                            };
                            let filled = if in_tl {
                                finder_on(row, col)
                            } else if in_tr {
                                finder_on(row, col - (grid - 5))
                            } else if in_bl {
                                finder_on(row - (grid - 5), col)
                            } else {
                                let idx = (row * grid + col) as u64;
                                ((h0.rotate_left((idx % 63) as u32) ^ idx.wrapping_mul(0x9e3779b9))
                                    & 1)
                                    == 1
                            };
                            if filled {
                                let bx = bounds.origin.x + px(col as f32 * cell);
                                let by = bounds.origin.y + px(row as f32 * cell);
                                win.paint_quad(gpui::fill(
                                    Bounds::new(
                                        point(bx, by),
                                        size(px(cell * 0.9), px(cell * 0.9)),
                                    ),
                                    ink,
                                ));
                            }
                        }
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests;
