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

/// Parses an arbitrary JSON `Value` or binds `$item.<field>` keys cleanly.
fn resolve_bound_text(
    template: &str,
    bind_key: Option<&str>,
    state: &BTreeMap<String, Value>,
) -> String {
    if let Some(key) = bind_key
        && let Some(val) = lookup_state_path(state, key)
    {
        return json_scalar_string(val);
    }
    template.to_string()
}

fn lookup_state_path<'a>(state: &'a BTreeMap<String, Value>, path: &str) -> Option<&'a Value> {
    let mut parts = path.split('.');
    let first = parts.next()?;
    let mut current = state.get(first)?;
    for part in parts {
        current = current.get(part)?;
    }
    Some(current)
}

fn json_scalar_string(val: &Value) -> String {
    match val {
        Value::Null => String::new(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        _ => val.to_string(),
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

// ============================================================================
// 1. StreamingPageView (5 Tabs + Toplists + Daily Recs + Personal FM + Cloud)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum StreamingTab {
    #[default]
    Home,
    Discover,
    Library,
    Cloud,
    Search,
}

impl StreamingTab {
    pub const fn all() -> [Self; 5] {
        [
            Self::Home,
            Self::Discover,
            Self::Library,
            Self::Cloud,
            Self::Search,
        ]
    }

    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Home, UiLocale::EnUs) => "Home",
            (Self::Home, UiLocale::ZhCn) => "推荐首页",
            (Self::Discover, UiLocale::EnUs) => "Discover",
            (Self::Discover, UiLocale::ZhCn) => "发现广场",
            (Self::Library, UiLocale::EnUs) => "My Library",
            (Self::Library, UiLocale::ZhCn) => "我的音乐库",
            (Self::Cloud, UiLocale::EnUs) => "Music Cloud",
            (Self::Cloud, UiLocale::ZhCn) => "音乐云盘",
            (Self::Search, UiLocale::EnUs) => "Search",
            (Self::Search, UiLocale::ZhCn) => "搜索",
        }
    }

    pub const fn icon(self) -> ThemeIconSlot {
        match self {
            Self::Home => ThemeIconSlot::NavigationHome,
            Self::Discover => ThemeIconSlot::NavigationStreaming,
            Self::Library => ThemeIconSlot::LibraryPlaylist,
            Self::Cloud => ThemeIconSlot::NavigationCloud,
            Self::Search => ThemeIconSlot::NavigationSearch,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum StreamingSearchKind {
    #[default]
    Songs,
    Albums,
    Playlists,
    Artists,
}

impl StreamingSearchKind {
    pub const fn all() -> [Self; 4] {
        [Self::Songs, Self::Albums, Self::Playlists, Self::Artists]
    }

    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Songs, UiLocale::EnUs) => "Songs",
            (Self::Songs, UiLocale::ZhCn) => "歌曲",
            (Self::Albums, UiLocale::EnUs) => "Albums",
            (Self::Albums, UiLocale::ZhCn) => "专辑",
            (Self::Playlists, UiLocale::EnUs) => "Playlists",
            (Self::Playlists, UiLocale::ZhCn) => "歌单",
            (Self::Artists, UiLocale::EnUs) => "Artists",
            (Self::Artists, UiLocale::ZhCn) => "歌手",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum StreamingSortField {
    #[default]
    Default,
    Title,
    Artist,
    Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StreamingDetailKind {
    DailyMix,
    Playlist,
    Album,
    Toplist,
    Liked,
    Artist,
    Recent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingProviderOption {
    pub id: String,
    pub name: String,
    pub accent_color: Option<String>,
    pub available: bool,
    pub logged_in: bool,
    pub supports_home: bool,
    pub supports_discovery: bool,
    pub supports_library: bool,
    pub supports_cloud: bool,
    pub supports_albums: bool,
    pub supports_artists: bool,
    pub user_display: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingTrackItem {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub artist_id: Option<String>,
    pub album: String,
    pub album_id: Option<String>,
    pub duration_sec: f64,
    pub cover_url: Option<String>,
    pub explicit: bool,
    pub liked: bool,
    pub downloadable: bool,
    pub mv_id: Option<String>,
    pub source_label: Option<String>,
    pub cloud_song_id: Option<String>,
    pub bitrate_kbps: Option<u32>,
    pub file_size_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingPlaylistCard {
    pub id: String,
    pub title: String,
    pub creator: String,
    pub cover_url: Option<String>,
    pub track_count: usize,
    pub play_count_text: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingAlbumCard {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub artist_id: Option<String>,
    pub cover_url: Option<String>,
    pub year: Option<String>,
    pub release_type: Option<String>,
    pub track_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingArtistCard {
    pub id: String,
    pub name: String,
    pub avatar_url: Option<String>,
    pub alias: Option<String>,
    pub track_count: usize,
    pub album_count: usize,
    pub followed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingToplistCard {
    pub id: String,
    pub name: String,
    pub cover_url: Option<String>,
    pub update_frequency: String,
    pub preview_tracks: Vec<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingRecSection {
    pub key: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub tracks: Vec<StreamingTrackItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingDiscoveryCategory {
    pub id: String,
    pub name: String,
    pub group: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudPendingFile {
    pub handle: String,
    pub name: String,
    pub format: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudTransferTaskItem {
    pub transfer_id: String,
    pub kind: String,
    pub handle: Option<String>,
    pub cloud_song_id: Option<String>,
    pub file_name: String,
    pub stage: String,
    pub percent: Option<f32>,
    pub bytes_transferred: u64,
    pub bytes_total: Option<u64>,
    pub message: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingDetailState {
    pub kind: StreamingDetailKind,
    pub item_id: String,
    pub title: String,
    pub subtitle: String,
    pub cover_url: Option<String>,
    pub description: Option<String>,
    pub tracks: Vec<StreamingTrackItem>,
    pub artist_albums: Vec<StreamingAlbumCard>,
    pub sort: StreamingSortField,
    pub ascending: bool,
    pub filter_query: String,
    pub loading: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StreamingPageModel {
    #[serde(default)]
    pub search_status: StreamingSearchStatus,
    pub active_provider_id: String,
    pub providers: Vec<StreamingProviderOption>,
    pub active_tab: StreamingTab,
    pub search_query: String,
    pub search_kind: StreamingSearchKind,
    pub search_source_filter: String,
    pub search_source_options: Vec<String>,
    pub search_loading: bool,
    pub search_error: Option<String>,
    pub search_total: usize,
    pub search_has_more: bool,
    pub search_tracks: Vec<StreamingTrackItem>,
    pub search_albums: Vec<StreamingAlbumCard>,
    pub search_playlists: Vec<StreamingPlaylistCard>,
    pub search_artists: Vec<StreamingArtistCard>,
    pub daily_tracks: Vec<StreamingTrackItem>,
    pub personal_fm_track: Option<StreamingTrackItem>,
    pub personal_fm_active: bool,
    pub rec_sections: Vec<StreamingRecSection>,
    pub recommend_playlists: Vec<StreamingPlaylistCard>,
    pub toplists: Vec<StreamingToplistCard>,
    pub toplists_expanded: bool,
    pub discovery_categories: Vec<StreamingDiscoveryCategory>,
    pub selected_category: String,
    pub discovery_order: String,
    pub discovery_high_quality: bool,
    pub discovery_playlists: Vec<StreamingPlaylistCard>,
    pub discovery_has_more: bool,
    pub liked_tracks: Vec<StreamingTrackItem>,
    pub user_playlists: Vec<StreamingPlaylistCard>,
    pub cloud_songs: Vec<StreamingTrackItem>,
    pub cloud_total: usize,
    pub cloud_has_more: bool,
    pub cloud_pending_files: Vec<CloudPendingFile>,
    pub cloud_transfers: Vec<CloudTransferTaskItem>,
    pub detail: Option<StreamingDetailState>,
    pub selected_track_ids: BTreeSet<String>,
    pub current_playing_track_id: Option<String>,
    pub loading: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchDownloadTaskSummary {
    pub id: String,
    pub provider_id: String,
    pub title: String,
    pub artist: String,
    pub requested_quality: String,
    pub actual_quality: Option<String>,
    pub quality_verified: bool,
    pub status: String,
    pub progress: f64,
    pub file_size: Option<u64>,
    pub error: Option<String>,
    pub warning: Option<String>,
    pub indexed: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StreamingSearchStatus {
    #[serde(default)]
    pub can_manage_ncm_playlists: bool,
    /// The original search range is page-relative. Navigation history copies it with the results.
    #[serde(skip)]
    pub selection_anchor: Option<usize>,
    #[serde(skip)]
    pub selection_context: Option<(String, StreamingSearchKind, String)>,
    pub native: bool,
    pub offset: usize,
    pub source_open: bool,
    #[serde(default)]
    pub available_kinds: Vec<StreamingSearchKind>,
    #[serde(default)]
    pub unavailable_sources: Vec<String>,
    #[serde(default)]
    pub display_offset: usize,
    #[serde(default)]
    pub double_click_to_play: bool,
    pub sources: Vec<(String, String)>,
    #[serde(default)]
    pub source_icons: std::collections::BTreeMap<String, String>,
    pub warnings: Vec<String>,
    pub busy: bool,
    pub notice: Option<String>,
    pub action_error: Option<String>,
    #[serde(default)]
    pub collections: Vec<StreamingCollectionItem>,
    #[serde(default)]
    pub metadata_links: std::collections::BTreeMap<String, SearchMetadataLinks>,
    #[serde(default)]
    pub detail: Option<StreamingCollectionItem>,
    #[serde(default)]
    pub total_unknown: bool,
    #[serde(default)]
    pub context_menu_row: Option<usize>,
    #[serde(default)]
    pub context_menu_pos: Option<[f32; 2]>,
    #[serde(default)]
    pub context_menu_track_ids: Vec<String>,
    #[serde(default)]
    pub context_menu_has_mv: bool,
    #[serde(default)]
    pub context_menu_has_local: bool,
    #[serde(default)]
    pub context_menu_can_like_provider: bool,
    #[serde(default)]
    pub context_menu_can_download: bool,
    #[serde(default)]
    pub context_menu_local_playlists: Vec<(String, String)>,
    #[serde(default)]
    pub context_menu_aggregate_playlists: Vec<(String, String)>,
    #[serde(default)]
    pub context_menu_provider_playlists: Vec<(String, String)>,
    #[serde(default)]
    pub downloads_panel_open: bool,
    #[serde(default)]
    pub download_tasks: Vec<SearchDownloadTaskSummary>,
    #[serde(skip)]
    pub pending_open_mv: Option<(u64, String)>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchMetadataLinks {
    pub artist: bool,
    pub album: bool,
    pub artists: Vec<SearchArtistLink>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchArtistLink {
    pub id: Option<String>,
    pub name: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingCollectionItem {
    pub key: String,
    pub kind: StreamingSearchKind,
    pub title: String,
    pub subtitle: String,
    pub cover: Option<String>,
    pub count: Option<usize>,
    pub provider: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StreamingAction {
    SelectTab(StreamingTab),
    SelectProvider(String),
    RequestLogin(String),
    UpdateSearchQuery(String),
    SubmitSearch(String),
    SetSearchKind(StreamingSearchKind),
    SetSearchSource(String),
    ToggleSearchSource(bool),
    PreviousSearchPage,
    RetrySearch,
    CancelSearch,
    LoadMoreSearch,
    PlayTrack {
        row:usize,
        track_id: String,
        context_key: String,
    },
    PlayAll(String),
    ToggleLikeTrack(String),
    EnqueueTrack(String),
    AddTrackToPlaylist(String),
    DownloadTrack(String),
    OpenMv(String),
    RefreshDaily,
    StartPersonalFm,
    NextPersonalFm,
    TrashPersonalFm(String),
    RefreshToplists,
    OpenToplist(String),
    ToggleToplistsExpanded,
    SelectDiscoveryCategory(String),
    SetDiscoveryOrder(String),
    ToggleDiscoveryHighQuality,
    LoadMoreDiscovery,
    OpenPlaylist(String),
    OpenAlbum(String),
    OpenArtist(String),
    RefreshCloud,
    ChooseCloudFiles,
    UploadCloudHandle(String),
    RemoveCloudHandle(String),
    DownloadCloudSong(String),
    CancelCloudTransfer(String),
    CloseDetail,
    SetDetailSort(StreamingSortField),
    ToggleDetailSortDirection,
    UpdateDetailFilter(String),
    ToggleSelectTrack(String),
    SearchTrackClick { row: usize, track_id: String, count: usize, control: bool, shift: bool },
    SelectSearchPage,
    ClearSelection,
    BatchFavoriteSelected,
    PickSearchNcmPlaylist,
    PlayNextTrack(String),
    CopyTrackNames(Vec<String>),
    OpenTrackArtist {
        track_id: String,
        artist_id: Option<String>,
        artist_name: String,
    },
    OpenTrackAlbum {
        track_id: String,
        album_id: Option<String>,
        album_name: String,
    },
    OpenTrackInfo(String),
    LikeProviderTrack(Vec<String>),
    AddTracksToPlaylist {
        track_ids: Vec<String>,
        playlist_id: Option<String>,
        new_name: Option<String>,
    },
    AddTracksToProviderPlaylist {
        track_ids: Vec<String>,
        playlist_id: String,
    },
    AddTracksToAggregate {
        track_ids: Vec<String>,
        aggregate_id: Option<String>,
        new_name: Option<String>,
    },
    DownloadTrackWithQuality {
        track_id: String,
        quality: String,
    },
    BatchDeleteLocalSelected,
    OpenTrackContextMenu {
        row: usize,
        track_id: String,
        pos_x: f32,
        pos_y: f32,
    },
    CloseTrackContextMenu,
    OpenDownloadsPanel,
    CloseDownloadsPanel,
    RetryDownloadTask(String),
    CancelDownloadTask(String),
    PlayDownloadedTask(String),
    AddDownloadedToLibrary(String),
    RevealDownloadedTask(String),
}

pub type StreamingActions = ActionBus<StreamingAction>;

/// Filters and sorts a detail view track slice deterministically by query and sort key.
pub fn filtered_sorted_detail_tracks(detail: &StreamingDetailState) -> Vec<&StreamingTrackItem> {
    let q = detail.filter_query.trim().to_ascii_lowercase();
    let mut rows: Vec<&StreamingTrackItem> = detail
        .tracks
        .iter()
        .filter(|t| {
            q.is_empty()
                || t.title.to_ascii_lowercase().contains(&q)
                || t.artist.to_ascii_lowercase().contains(&q)
                || t.album.to_ascii_lowercase().contains(&q)
        })
        .collect();

    if detail.sort != StreamingSortField::Default {
        rows.sort_by(|a, b| {
            let ord = match detail.sort {
                StreamingSortField::Default => std::cmp::Ordering::Equal,
                StreamingSortField::Title => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
                StreamingSortField::Artist => a.artist.to_lowercase().cmp(&b.artist.to_lowercase()),
                StreamingSortField::Duration => a
                    .duration_sec
                    .partial_cmp(&b.duration_sec)
                    .unwrap_or(std::cmp::Ordering::Equal),
            };
            if detail.ascending { ord } else { ord.reverse() }
        });
    }
    rows
}

#[derive(Clone, IntoElement)]
pub struct StreamingPageView {
    search_player_rect:Option<crate::metrics::ShellRect>,
    available_width: Option<f32>,
    pub model: StreamingPageModel,
    pub actions: StreamingActions,
}

impl StreamingPageView {
    pub fn search_player_rect(mut self,rect:Option<crate::metrics::ShellRect>)->Self{self.search_player_rect=rect;self}
    pub fn available_width(mut self, width: f32) -> Self {
        self.available_width = Some(width);
        self
    }

    pub fn new(model: StreamingPageModel, actions: StreamingActions) -> Self {
        Self {
            model,
            actions,
            available_width: None,
            search_player_rect:None,
        }
    }

    fn active_provider(&self) -> Option<&StreamingProviderOption> {
        self.model
            .providers
            .iter()
            .find(|p| p.id == self.model.active_provider_id)
            .or_else(|| self.model.providers.first())
    }
}

impl RenderOnce for StreamingPageView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = HubPalette::resolve(cx);
        let locale = ActiveLocaleState::current(cx);
        if self.model.active_tab == StreamingTab::Search && self.model.search_status.native {
            let width = self
                .available_width
                .unwrap_or(window.viewport_size().width.as_f32());
            return search_page::render(&self.model, &self.actions, width,self.search_player_rect, window, cx, &pal);
        }
        let provider = self.active_provider().cloned();
        let provider_name = provider
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| l(locale, "网易云音乐", "NetEase Cloud Music").to_string());
        let logged_in = provider.as_ref().is_some_and(|p| p.logged_in);

        let body: AnyElement = if let Some(detail) = &self.model.detail {
            render_streaming_detail(detail, &self.model, &self.actions, locale, window, cx, &pal)
        } else {
            match self.model.active_tab {
                StreamingTab::Home => render_streaming_home(
                    &self.model,
                    logged_in,
                    &provider_name,
                    &self.actions,
                    locale,
                    &pal,
                ),
                StreamingTab::Discover => {
                    render_streaming_discover(&self.model, &self.actions, locale, &pal)
                }
                StreamingTab::Library => {
                    render_streaming_library(&self.model, logged_in, &self.actions, locale, &pal)
                }
                StreamingTab::Cloud => {
                    render_streaming_cloud(&self.model, logged_in, &self.actions, locale, &pal)
                }
                StreamingTab::Search => {
                    render_streaming_search(&self.model, &self.actions, locale, &pal)
                }
            }
        };

        let is_search = self.model.active_tab == StreamingTab::Search;
        let show_providers = matches!(
            self.model.active_tab,
            StreamingTab::Home | StreamingTab::Discover | StreamingTab::Library
        );

        let search_focus = make_focus_handle("streaming-search-bar", window, cx);
        let bus_search_chg = self.actions.clone();
        let bus_search_sub = self.actions.clone();
        let bus_search_clr = self.actions.clone();
        let top_search =
            SearchField::new("streaming-unified-search", self.model.search_query.clone())
                .placeholder(l(
                    locale,
                    "搜索歌曲、歌单、歌手",
                    "Search songs, playlists, artists",
                ))
                .track_focus(search_focus)
                .on_change(move |q, win, _| {
                    bus_search_chg.emit(&StreamingAction::UpdateSearchQuery(q));
                    win.refresh();
                })
                .on_submit(move |q, _, _| {
                    bus_search_sub.emit(&StreamingAction::SubmitSearch(q.to_string()));
                })
                .on_clear(move |win, _| {
                    bus_search_clr.emit(&StreamingAction::UpdateSearchQuery(String::new()));
                    win.refresh();
                })
                .w(px(340.0));

        let page_title = match self.model.active_tab {
            StreamingTab::Home => l(locale, "推荐主页", "Recommended Home"),
            StreamingTab::Discover => l(locale, "发现歌单", "Discover Playlists"),
            StreamingTab::Library => l(locale, "音乐库", "Music Library"),
            StreamingTab::Cloud => l(locale, "音乐云盘", "Music Cloud"),
            StreamingTab::Search => l(locale, "搜索", "Search"),
        };
        let header_row = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(14.0))
            .pb(px(14.0))
            .border_b_1()
            .border_color(pal.card_border.opacity(0.6))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(28.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(pal.fg)
                            .child(page_title),
                    )
                    .when(self.model.active_tab == StreamingTab::Home, |this| {
                        this.child(
                            div()
                                .text_size(px(12.5))
                                .text_color(pal.fg_muted)
                                .child(l(locale, "夜深了", "Late night")),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .when(is_search, |this| this.child(top_search))
                    .when(show_providers, |this| {
                        this.children(self.model.providers.iter().enumerate().map(|(idx, opt)| {
                            let is_active = opt.id == self.model.active_provider_id;
                            let bus = self.actions.clone();
                            let pid = opt.id.clone();
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "stream-prov-pill-{idx}-{}",
                                    opt.id
                                ))))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .px(px(14.0))
                                .py(px(7.0))
                                .rounded_full()
                                .bg(if is_active {
                                    pal.card_bg
                                } else {
                                    Hsla::transparent_black()
                                })
                                .border_1()
                                .border_color(pal.card_border)
                                .cursor_pointer()
                                .on_click(move |_, _, _| {
                                    bus.emit(&StreamingAction::SelectProvider(pid.clone()))
                                })
                                .child(
                                    ThemeIcon::new(ThemeIconSlot::NavigationCloud)
                                        .size(px(14.0))
                                        .color(rgb(0xef4444)),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if is_active { pal.fg } else { pal.fg_muted })
                                        .child(opt.name.clone()),
                                )
                        }))
                    }),
            );

        scrollable_page_frame(
            "streaming-page-scroll",
            window,
            cx,
            div()
                .flex()
                .flex_col()
                .gap(px(18.0))
                .child(header_row)
                .when_some(self.model.error.clone(), |this, err| {
                    this.child(hub_banner(err, true, &pal))
                })
                .child(body),
        )
    }
}

fn render_streaming_track_row(
    idx: usize,
    track: &StreamingTrackItem,
    context_key: &str,
    playing_id: Option<&str>,
    selected_ids: &BTreeSet<String>,
    show_cloud_download: bool,
    actions: &StreamingActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let is_playing = playing_id == Some(track.id.as_str());
    let is_selected = selected_ids.contains(&track.id);
    let tid_play = track.id.clone();
    let tid_like = track.id.clone();
    let tid_enq = track.id.clone();
    let tid_sel = track.id.clone();
    let tid_dl = track
        .cloud_song_id
        .clone()
        .unwrap_or_else(|| track.id.clone());
    let ctx_k = context_key.to_string();

    let bus_play = actions.clone();
    let bus_like = actions.clone();
    let bus_enq = actions.clone();
    let bus_sel = actions.clone();
    let bus_dl = actions.clone();

    div()
        .id(ElementId::Name(SharedString::from(format!(
            "stream-row-{context_key}-{idx}-{}",
            track.id
        ))))
        .flex()
        .items_center()
        .gap(px(12.0))
        .w_full()
        .px(px(12.0))
        .py(px(8.0))
        .rounded(pal.radius_md)
        .bg(if is_playing {
            pal.primary_soft
        } else if is_selected {
            pal.active_bg
        } else {
            Hsla::transparent_black()
        })
        .border_1()
        .border_color(if is_playing {
            pal.primary_line
        } else {
            Hsla::transparent_black()
        })
        .hover(move |s| s.bg(pal.hover_bg))
        .child(
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "stream-sel-{context_key}-{idx}"
                ))))
                .w(px(28.0))
                .cursor_pointer()
                .text_size(px(12.0))
                .text_color(if is_playing {
                    pal.primary
                } else {
                    pal.fg_muted
                })
                .on_click(move |_, _, _| {
                    bus_sel.emit(&StreamingAction::ToggleSelectTrack(tid_sel.clone()))
                })
                .child(format!("{:02}", idx + 1)),
        )
        .child(CoverImg::new(track.cover_url.clone(), px(42.0), px(8.0)))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .gap(px(2.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_shrink(1.0)
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if is_playing { pal.primary } else { pal.fg })
                                .child(track.title.clone()),
                        )
                        .when(track.explicit, |this| {
                            this.child(div().flex_shrink_0().child(ExplicitBadge::new()))
                        })
                        .when_some(track.bitrate_kbps, |this, kbps| {
                            this.child(hub_badge(format!("{kbps}k"), HubBadgeTone::Neutral, pal))
                        }),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(12.0))
                        .text_color(pal.fg_muted)
                        .child(format!("{} · {}", track.artist, track.album)),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .flex_shrink_0()
                .when_some(track.mv_id.clone(), |this, mv_id| {
                    let bus_mv = actions.clone();
                    this.child(
                        BohrButton::new(format!("stream-mv-{context_key}-{idx}"), "MV")
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Ghost)
                            .on_click(move |_, _, _| {
                                bus_mv.emit(&StreamingAction::OpenMv(mv_id.clone()))
                            }),
                    )
                })
                .child(
                    div()
                        .whitespace_nowrap()
                        .text_size(px(12.0))
                        .text_color(pal.fg_muted)
                        .child(format_duration_mmss(track.duration_sec)),
                )
                .child(
                    BohrIconButton::new(
                        format!("stream-like-{context_key}-{idx}"),
                        if track.liked {
                            ThemeIconSlot::PlaybackFavoriteActive
                        } else {
                            ThemeIconSlot::PlaybackFavorite
                        },
                    )
                    .size(px(28.0), px(14.0))
                    .active(track.liked)
                    .on_click(move |_, _, _| {
                        bus_like.emit(&StreamingAction::ToggleLikeTrack(tid_like.clone()))
                    }),
                )
                .child(
                    BohrIconButton::new(
                        format!("stream-enq-{context_key}-{idx}"),
                        ThemeIconSlot::LibraryAdd,
                    )
                    .size(px(28.0), px(14.0))
                    .on_click(move |_, _, _| {
                        bus_enq.emit(&StreamingAction::EnqueueTrack(tid_enq.clone()))
                    }),
                )
                .when(show_cloud_download || track.downloadable, |this| {
                    let bus_d = bus_dl.clone();
                    let id_d = tid_dl.clone();
                    this.child(
                        BohrButton::new(
                            format!("stream-dl-{context_key}-{idx}"),
                            l(locale, "下载", "Download"),
                        )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .on_click(move |_, _, _| {
                                let act = if show_cloud_download {
                                    StreamingAction::DownloadCloudSong(id_d.clone())
                                } else {
                                    StreamingAction::DownloadTrack(id_d.clone())
                                };
                                bus_d.emit(&act);
                            }),
                    )
                })
                .child(
                    BohrIconButton::new(
                        format!("stream-play-{context_key}-{idx}"),
                        ThemeIconSlot::PlaybackPlay,
                    )
                    .size(px(30.0), px(14.0))
                    .variant(BohrButtonVariant::Soft)
                    .on_click(move |_, _, _| {
                        bus_play.emit(&StreamingAction::PlayTrack {
                            row:idx,
                            track_id: tid_play.clone(),
                            context_key: ctx_k.clone(),
                        });
                    }),
                ),
        )
        .into_any_element()
}

fn render_streaming_home(
    model: &StreamingPageModel,
    logged_in: bool,
    provider_name: &str,
    actions: &StreamingActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let daily_count = model.daily_tracks.len();
    let bus_play_daily = actions.clone();
    let bus_ref_daily = actions.clone();
    let bus_fm_start = actions.clone();
    let bus_fm_next = actions.clone();
    let bus_fm_trash = actions.clone();
    let bus_ref_top = actions.clone();
    let bus_exp_top = actions.clone();
    let bus_login = actions.clone();
    let active_pid = model.active_provider_id.clone();

    let hero_section: AnyElement = if !logged_in {
        div()
            .relative()
            .w_full()
            .h(px(330.0))
            .rounded(px(22.0))
            .overflow_hidden()
            .border_1()
            .border_color(pal.card_border)
            .bg(linear_gradient(
                135.0,
                linear_color_stop(rgb(0x132038), 0.0),
                linear_color_stop(rgb(0x0f2424), 1.0),
            ))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(14.0))
            .child(
                div()
                    .w(px(58.0))
                    .h(px(58.0))
                    .rounded(px(16.0))
                    .bg(rgba(0x3b82f624))
                    .border_1()
                    .border_color(rgba(0x3b82f63d))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ui_svg_icon(ui_svgs::HEADPHONES, px(26.0), rgb(0x60a5fa))),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(pal.fg_muted)
                    .child(provider_name.to_string()),
            )
            .child(
                div()
                    .text_size(px(34.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(0xffffff))
                    .child(l(locale, "登录后查看推荐", "Sign in to view recommendations")),
            )
            .child(
                div()
                    .id("stream-hero-login-cta")
                    .mt(px(6.0))
                    .px(px(22.0))
                    .py(px(10.0))
                    .rounded_full()
                    .bg(rgb(0xf8fafc))
                    .hover(|s| s.bg(rgb(0xffffff)))
                    .cursor_pointer()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .on_click(move |_, _, _| {
                        bus_login.emit(&StreamingAction::RequestLogin(active_pid.clone()))
                    })
                    .child(
                        ThemeIcon::new(ThemeIconSlot::NavigationPerson)
                            .size(px(15.0))
                            .color(rgb(0x0f172a)),
                    )
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0x0f172a))
                            .child(if locale.is_en() {
                                format!("Sign in to {provider_name}")
                            } else {
                                format!("登录 {provider_name}")
                            }),
                    ),
            )
            .into_any_element()
    } else {
        div()
            .grid()
            .grid_cols(2)
            .gap(px(16.0))
            .w_full()
            .child(
                hub_card(pal)
                    .bg(pal.primary_soft)
                    .border_color(pal.primary_line)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(hub_badge(
                                l(locale, "DAILY MIX · 每日推荐", "DAILY MIX"),
                                HubBadgeTone::Accent,
                                pal,
                            ))
                            .child(
                                BohrIconButton::new(
                                    "stream-daily-refresh",
                                    ThemeIconSlot::NavigationRefresh,
                                )
                                .size(px(28.0), px(14.0))
                                .on_click(move |_, _, _| {
                                    bus_ref_daily.emit(&StreamingAction::RefreshDaily)
                                }),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(20.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(pal.fg)
                            .child(if locale.is_en() {
                                format!("{daily_count} tracks recommended for you today")
                            } else {
                                format!("今日为你推荐 {daily_count} 首歌曲")
                            }),
                    )
                    .child(
                        div().flex().items_center().gap(px(10.0)).child(
                            BohrButton::new(
                                "stream-play-daily",
                                l(locale, "播放每日推荐", "Play Daily Mix"),
                            )
                                .variant(BohrButtonVariant::Primary)
                                .icon(ThemeIconSlot::PlaybackPlay)
                                .disabled(model.daily_tracks.is_empty())
                                .on_click(move |_, _, _| {
                                    bus_play_daily.emit(&StreamingAction::PlayAll("daily".into()));
                                }),
                        ),
                    )
                    .child(div().flex().flex_col().gap(px(4.0)).children(
                        model.daily_tracks.iter().take(5).enumerate().map(|(i, t)| {
                            render_streaming_track_row(
                                i,
                                t,
                                "daily",
                                model.current_playing_track_id.as_deref(),
                                &model.selected_track_ids,
                                false,
                                actions,
                                locale,
                                pal,
                            )
                        }),
                    )),
            )
            .child(
                hub_card(pal)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(hub_badge(
                                if model.personal_fm_active {
                                    l(locale, "PERSONAL FM · 正在漫游", "PERSONAL FM · LIVE")
                                } else {
                                    l(locale, "PERSONAL FM · 私人雷达", "PERSONAL FM · RADAR")
                                },
                                if model.personal_fm_active {
                                    HubBadgeTone::Success
                                } else {
                                    HubBadgeTone::Info
                                },
                                pal,
                            )),
                    )
                    .when_some(model.personal_fm_track.clone(), |this, fm| {
                        let trash_id = fm.id.clone();
                        let b_next = bus_fm_next.clone();
                        let b_trash = bus_fm_trash.clone();
                        let b_start = bus_fm_start.clone();
                        this.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(14.0))
                                .child(CoverImg::new(fm.cover_url.clone(), px(72.0), px(12.0)))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.0))
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .text_size(px(17.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(pal.fg)
                                                .text_ellipsis()
                                                .child(fm.title),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .text_color(pal.fg_muted)
                                                .text_ellipsis()
                                                .child(format!("{} · {}", fm.artist, fm.album)),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    BohrButton::new(
                                        "fm-start",
                                        if model.personal_fm_active {
                                            l(locale, "继续私人 FM", "Resume Personal FM")
                                        } else {
                                            l(locale, "启动私人 FM", "Start Personal FM")
                                        },
                                    )
                                    .variant(BohrButtonVariant::Primary)
                                    .icon(ThemeIconSlot::PlaybackPlay)
                                    .on_click(
                                        move |_, _, _| {
                                            b_start.emit(&StreamingAction::StartPersonalFm)
                                        },
                                    ),
                                )
                                .child(
                                    BohrButton::new("fm-next", l(locale, "下一首", "Next"))
                                        .variant(BohrButtonVariant::Secondary)
                                        .icon(ThemeIconSlot::PlaybackNext)
                                        .on_click(move |_, _, _| {
                                            b_next.emit(&StreamingAction::NextPersonalFm)
                                        }),
                                )
                                .child(
                                    BohrButton::new("fm-trash", l(locale, "不喜欢", "Dislike"))
                                        .variant(BohrButtonVariant::Danger)
                                        .size(BohrButtonSize::Sm)
                                        .on_click(move |_, _, _| {
                                            b_trash.emit(&StreamingAction::TrashPersonalFm(
                                                trash_id.clone(),
                                            ))
                                        }),
                                ),
                        )
                    })
                    .when(model.personal_fm_track.is_none(), |this| {
                        let b_start = bus_fm_start.clone();
                        this.child(hub_empty_state(
                            ThemeIconSlot::NavigationStreaming,
                            l(locale, "私人 FM 待命", "Personal FM Ready"),
                            l(
                                locale,
                                "根据你的红心和听歌偏好即时生成流式电台",
                                "Instant personalized radio generated from your favorites and listening history",
                            ),
                            Some(
                                BohrButton::new(
                                    "fm-boot",
                                    l(locale, "启动私人 FM", "Start Personal FM"),
                                )
                                    .variant(BohrButtonVariant::Primary)
                                    .on_click(move |_, _, _| {
                                        b_start.emit(&StreamingAction::StartPersonalFm)
                                    }),
                            ),
                            pal,
                        ))
                    }),
            )
            .into_any_element()
    };

    let visible_toplists: Vec<&StreamingToplistCard> = if model.toplists_expanded {
        model.toplists.iter().collect()
    } else {
        model.toplists.iter().take(4).collect()
    };

    let toplist_gradients: [(u32, u32); 4] = [
        (0x6366f1, 0x8b5cf6),
        (0x10b981, 0x34d399),
        (0x0ea5e9, 0x38bdf8),
        (0xef4444, 0xf97316),
    ];

    let toplists_section = div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            div()
                .flex()
                .items_end()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.primary)
                                .child("NETEASE CLOUD MUSIC"),
                        )
                        .child(
                            div()
                                .text_size(px(22.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(l(locale, "网易云排行榜", "NetEase Charts")),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(pal.fg_muted)
                                .child(l(
                                    locale,
                                    "听见此刻，正在流行的好音乐。",
                                    "Hear what is trending right now.",
                                )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            BohrIconButton::new("top-refresh", ThemeIconSlot::NavigationRefresh)
                                .size(px(32.0), px(14.0))
                                .on_click(move |_, _, _| {
                                    bus_ref_top.emit(&StreamingAction::RefreshToplists)
                                }),
                        )
                        .child(
                            BohrButton::new(
                                "top-expand",
                                if model.toplists_expanded {
                                    l(locale, "收起榜单", "Collapse Charts")
                                } else {
                                    l(locale, "全部榜单 ↗", "All Charts ↗")
                                },
                            )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .on_click(move |_, _, _| {
                                bus_exp_top.emit(&StreamingAction::ToggleToplistsExpanded)
                            }),
                        ),
                ),
        )
        .child(div().grid().grid_cols(4).gap(px(14.0)).children(
            visible_toplists.into_iter().enumerate().map(|(i, chart)| {
                let cid = chart.id.clone();
                let bus = actions.clone();
                let (c1, c2) = toplist_gradients[i % toplist_gradients.len()];
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "toplist-{i}-{}",
                        chart.id
                    ))))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .p(px(16.0))
                    .rounded(px(16.0))
                    .bg(pal.card_bg)
                    .border_1()
                    .border_color(pal.card_border)
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.hover_bg))
                    .on_click(move |_, _, _| bus.emit(&StreamingAction::OpenToplist(cid.clone())))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(12.0))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .w(px(52.0))
                                            .h(px(52.0))
                                            .rounded(px(12.0))
                                            .flex_shrink_0()
                                            .bg(linear_gradient(
                                                135.0,
                                                linear_color_stop(rgb(c1), 0.0),
                                                linear_color_stop(rgb(c2), 1.0),
                                            ))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(0xffffff))
                                            .child(chart.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .min_w_0()
                                            .gap(px(3.0))
                                            .child(
                                                div()
                                                    .text_size(px(15.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(pal.fg)
                                                    .text_ellipsis()
                                                    .child(chart.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .text_color(pal.fg_muted)
                                                    .child(chart.update_frequency.clone()),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(pal.fg_muted)
                                    .child("↗"),
                            ),
                    )
                    .children(
                        chart
                            .preview_tracks
                            .iter()
                            .take(3)
                            .enumerate()
                            .map(|(ti, line)| {
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .w(px(18.0))
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(if ti == 0 {
                                                pal.primary
                                            } else {
                                                pal.fg_muted
                                            })
                                            .child(format!("{:02}", ti + 1)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .text_size(px(12.0))
                                            .text_color(pal.fg)
                                            .child(line.clone()),
                                    )
                            }),
                    )
            }),
        ));

    let rec_playlists_section = (!model.recommend_playlists.is_empty()).then(|| {
        hub_card(pal)
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(pal.fg)
                    .child(l(locale, "推荐歌单", "Recommended Playlists")),
            )
            .child(render_playlist_card_grid(
                &model.recommend_playlists,
                "rec-pl",
                actions,
                locale,
                pal,
            ))
    });

    let extra_rec_sections: Vec<AnyElement> = model
        .rec_sections
        .iter()
        .filter(|s| s.key != "daily" && !s.tracks.is_empty())
        .map(|sec| {
            let sec_key = sec.key.clone();
            let bus_sec = actions.clone();
            hub_card(pal)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(16.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(pal.fg)
                                        .child(sec.title.clone()),
                                )
                                .when_some(sec.subtitle.clone(), |d, sub| {
                                    d.child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(pal.fg_muted)
                                            .child(sub),
                                    )
                                }),
                        )
                        .child(
                            BohrButton::new(
                                format!("rec-sec-play-{}", sec.key),
                                l(locale, "播放推荐", "Play Mix"),
                            )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Soft)
                                .on_click(move |_, _, _| {
                                    bus_sec.emit(&StreamingAction::PlayAll(sec_key.clone()));
                                }),
                        ),
                )
                .child(div().flex().flex_col().gap(px(4.0)).children(
                    sec.tracks.iter().take(6).enumerate().map(|(ti, tr)| {
                        render_streaming_track_row(
                            ti,
                            tr,
                            &sec.key,
                            model.current_playing_track_id.as_deref(),
                            &model.selected_track_ids,
                            false,
                            actions,
                            locale,
                            pal,
                        )
                    }),
                ))
                .into_any_element()
        })
        .collect();

    div()
        .flex()
        .flex_col()
        .gap(px(22.0))
        .child(hero_section)
        .child(toplists_section)
        .when(logged_in, |this| this.children(extra_rec_sections))
        .when_some(
            if logged_in {
                rec_playlists_section
            } else {
                None
            },
            |this, el| this.child(el),
        )
        .into_any_element()
}

fn render_playlist_card_grid(
    playlists: &[StreamingPlaylistCard],
    prefix: &str,
    actions: &StreamingActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    div()
        .grid()
        .grid_cols(4)
        .gap(px(14.0))
        .children(playlists.iter().enumerate().map(|(i, pl)| {
            let pid = pl.id.clone();
            let bus = actions.clone();
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "{prefix}-{i}-{}",
                    pl.id
                ))))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .p(px(12.0))
                .rounded(pal.radius_md)
                .bg(pal.subtle_bg)
                .border_1()
                .border_color(pal.card_border)
                .cursor_pointer()
                .hover(move |s| s.bg(pal.hover_bg))
                .on_click(move |_, _, _| bus.emit(&StreamingAction::OpenPlaylist(pid.clone())))
                .child(CoverImg::new(pl.cover_url.clone(), px(110.0), px(12.0)))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.fg)
                        .text_ellipsis()
                        .child(pl.title.clone()),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(pal.fg_muted)
                        .text_ellipsis()
                        .child(if locale.is_en() {
                            format!("{} · {} tracks", pl.creator, pl.track_count)
                        } else {
                            format!("{} · {} 首", pl.creator, pl.track_count)
                        }),
                )
        }))
        .into_any_element()
}

fn render_streaming_discover(
    model: &StreamingPageModel,
    actions: &StreamingActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let bus_hq = actions.clone();
    let bus_more = actions.clone();
    let is_hot = model.discovery_order != "new";
    let b_hot = actions.clone();
    let b_new = actions.clone();

    let header_bar = div()
        .flex()
        .flex_row()
        .items_end()
        .justify_between()
        .gap(px(16.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(div().size(px(6.0)).rounded_full().bg(rgb(0x3b82f6)))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg_muted)
                                .child(l(
                                    locale,
                                    "发现歌单 · PLAYLIST DISCOVERY",
                                    "PLAYLIST DISCOVERY",
                                )),
                        ),
                )
                .child(
                    div()
                        .text_size(px(30.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(pal.fg)
                        .child(l(locale, "全部歌单", "All Playlists")),
                )
                .child(div().text_size(px(12.5)).text_color(pal.fg_muted).child(
                    if model.discovery_playlists.is_empty() {
                        l(locale, "正在为你整理歌单...", "Curating playlists for you...").to_string()
                    } else if locale.is_en() {
                        format!("Curated {} online playlists", model.discovery_playlists.len())
                    } else {
                        format!("精选 {} 张在线歌单", model.discovery_playlists.len())
                    },
                )),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .p(px(3.0))
                        .rounded_full()
                        .bg(pal.card_bg)
                        .border_1()
                        .border_color(pal.card_border)
                        .flex()
                        .flex_row()
                        .items_center()
                        .child(
                            div()
                                .id("disc-ord-hot")
                                .px(px(14.0))
                                .py(px(5.0))
                                .rounded_full()
                                .bg(if is_hot {
                                    rgb(0xf8fafc).into()
                                } else {
                                    Hsla::transparent_black()
                                })
                                .text_size(px(12.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(if is_hot {
                                    rgb(0x0f172a).into()
                                } else {
                                    pal.fg_muted
                                })
                                .cursor_pointer()
                                .on_click(move |_, _, _| {
                                    b_hot.emit(&StreamingAction::SetDiscoveryOrder("hot".into()));
                                })
                                .child(l(locale, "最热", "Hot")),
                        )
                        .child(
                            div()
                                .id("disc-ord-new")
                                .px(px(14.0))
                                .py(px(5.0))
                                .rounded_full()
                                .bg(if !is_hot {
                                    rgb(0xf8fafc).into()
                                } else {
                                    Hsla::transparent_black()
                                })
                                .text_size(px(12.0))
                                .font_weight(if !is_hot {
                                    FontWeight::BOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(if !is_hot {
                                    rgb(0x0f172a).into()
                                } else {
                                    pal.fg_muted
                                })
                                .cursor_pointer()
                                .on_click(move |_, _, _| {
                                    b_new.emit(&StreamingAction::SetDiscoveryOrder("new".into()));
                                })
                                .child(l(locale, "最新", "Latest")),
                        ),
                )
                .child(
                    div()
                        .id("disc-hq")
                        .px(px(14.0))
                        .py(px(6.0))
                        .rounded_full()
                        .bg(if model.discovery_high_quality {
                            pal.primary_soft
                        } else {
                            pal.card_bg
                        })
                        .border_1()
                        .border_color(pal.card_border)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(12.0))
                        .text_color(pal.fg)
                        .cursor_pointer()
                        .on_click(move |_, _, _| {
                            bus_hq.emit(&StreamingAction::ToggleDiscoveryHighQuality);
                        })
                        .child(ui_svg_icon(ui_svgs::CROWN, px(13.0), pal.fg_muted))
                        .child(l(locale, "精品", "High Quality")),
                ),
        );

    let cat_row = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            div().flex().flex_row().items_center().gap(px(8.0)).child(
                div()
                    .px(px(16.0))
                    .py(px(6.0))
                    .rounded_full()
                    .bg(rgb(0xf8fafc))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(0x0f172a))
                    .child(l(locale, "全部", "All")),
            ),
        )
        .child(
            div()
                .px(px(14.0))
                .py(px(6.0))
                .rounded_full()
                .bg(pal.card_bg)
                .border_1()
                .border_color(pal.card_border)
                .text_size(px(12.0))
                .text_color(pal.fg)
                .child(l(locale, "全部分类  ⌄", "All Categories  ⌄")),
        );

    let grid_body: AnyElement = if model.discovery_playlists.is_empty() {
        let skel_tile = || {
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .w_full()
                        .h(px(184.0))
                        .rounded(px(14.0))
                        .bg(rgba(0xffffff0d)),
                )
                .child(
                    div()
                        .w(gpui::relative(0.72))
                        .h(px(10.0))
                        .rounded_full()
                        .bg(rgba(0xffffff0b)),
                )
                .child(
                    div()
                        .w(gpui::relative(0.45))
                        .h(px(9.0))
                        .rounded_full()
                        .bg(rgba(0xffffff08)),
                )
        };
        div()
            .flex()
            .flex_row()
            .items_stretch()
            .gap(px(16.0))
            .w_full()
            .child(
                div()
                    .w(px(390.0))
                    .h(px(460.0))
                    .flex_shrink_0()
                    .rounded(px(18.0))
                    .bg(rgba(0xffffff0d)),
            )
            .child(
                div()
                    .flex_1()
                    .grid()
                    .grid_cols(4)
                    .gap(px(16.0))
                    .child(skel_tile())
                    .child(skel_tile())
                    .child(skel_tile())
                    .child(skel_tile())
                    .child(skel_tile())
                    .child(skel_tile())
                    .child(skel_tile())
                    .child(skel_tile()),
            )
            .into_any_element()
    } else {
        hub_card(pal)
            .child(render_playlist_card_grid(
                &model.discovery_playlists,
                "disc-pl",
                actions,
                locale,
                pal,
            ))
            .when(model.discovery_has_more, |this| {
                this.child(
                    BohrButton::new(
                        "disc-more",
                        l(locale, "加载更多歌单", "Load More Playlists"),
                    )
                        .variant(BohrButtonVariant::Secondary)
                        .on_click(move |_, _, _| {
                            bus_more.emit(&StreamingAction::LoadMoreDiscovery)
                        }),
                )
            })
            .into_any_element()
    };

    div()
        .flex()
        .flex_col()
        .gap(px(18.0))
        .child(header_bar)
        .child(cat_row)
        .child(grid_body)
        .into_any_element()
}

fn render_streaming_library(
    model: &StreamingPageModel,
    logged_in: bool,
    actions: &StreamingActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    if !logged_in {
        let bus = actions.clone();
        let pid = model.active_provider_id.clone();
        return div()
            .w_full()
            .py(px(58.0))
            .rounded(px(18.0))
            .bg(pal.card_bg)
            .border_1()
            .border_color(pal.card_border)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .child(ui_svg_icon(ui_svgs::USER_OUTLINE, px(44.0), pal.fg_muted))
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(pal.fg)
                    .child(l(
                        locale,
                        "请先登录网易云音乐",
                        "Sign in to NetEase Cloud Music first",
                    )),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(pal.fg_muted)
                    .child(l(
                        locale,
                        "登录后即可加载我收藏的歌曲和在线歌单",
                        "Sign in to load your liked tracks and online playlists",
                    )),
            )
            .child(
                div()
                    .id("lib-login")
                    .mt(px(4.0))
                    .px(px(20.0))
                    .py(px(9.0))
                    .rounded(px(10.0))
                    .bg(rgb(0x2563eb))
                    .hover(|s| s.bg(rgb(0x3b82f6)))
                    .cursor_pointer()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .on_click(move |_, _, _| bus.emit(&StreamingAction::RequestLogin(pid.clone())))
                    .child(ui_svg_icon(ui_svgs::USER_OUTLINE, px(14.5), rgb(0xffffff)))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0xffffff))
                            .child(l(locale, "账号登录", "Account Login")),
                    ),
            )
            .into_any_element();
    }

    let bus_play_liked = actions.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            hub_card(pal)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(16.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(format!(
                                    "{} ({})",
                                    l(locale, "我喜欢的音乐", "Liked Songs"),
                                    model.liked_tracks.len()
                                )),
                        )
                        .child(
                            BohrButton::new("lib-play-all", l(locale, "播放全部", "Play All"))
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Primary)
                                .icon(ThemeIconSlot::PlaybackPlay)
                                .disabled(model.liked_tracks.is_empty())
                                .on_click(move |_, _, _| {
                                    bus_play_liked.emit(&StreamingAction::PlayAll("liked".into()));
                                }),
                        ),
                )
                .child(
                    div().flex().flex_col().gap(px(4.0)).children(
                        model
                            .liked_tracks
                            .iter()
                            .take(20)
                            .enumerate()
                            .map(|(i, t)| {
                                render_streaming_track_row(
                                    i,
                                    t,
                                    "liked",
                                    model.current_playing_track_id.as_deref(),
                                    &model.selected_track_ids,
                                    false,
                                    actions,
                                    locale,
                                    pal,
                                )
                            }),
                    ),
                ),
        )
        .when(!model.user_playlists.is_empty(), |this| {
            this.child(
                hub_card(pal)
                    .child(
                        div()
                            .text_size(px(16.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(pal.fg)
                            .child(format!(
                                "{} ({})",
                                l(locale, "收藏与创建的歌单", "Saved & Created Playlists"),
                                model.user_playlists.len()
                            )),
                    )
                    .child(render_playlist_card_grid(
                        &model.user_playlists,
                        "usr-pl",
                        actions,
                        locale,
                        pal,
                    )),
            )
        })
        .into_any_element()
}

fn render_streaming_cloud(
    model: &StreamingPageModel,
    logged_in: bool,
    actions: &StreamingActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    if !logged_in {
        let bus = actions.clone();
        let pid = model.active_provider_id.clone();
        return div()
            .w_full()
            .py(px(58.0))
            .rounded(px(18.0))
            .bg(pal.card_bg)
            .border_1()
            .border_color(pal.card_border)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .child(ui_svg_icon(ui_svgs::USER_OUTLINE, px(44.0), pal.fg_muted))
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(pal.fg)
                    .child(l(
                        locale,
                        "请先登录网易云音乐",
                        "Sign in to NetEase Cloud Music first",
                    )),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(pal.fg_muted)
                    .child(l(
                        locale,
                        "登录后即可管理音乐云盘中的歌曲和传输任务",
                        "Sign in to manage cloud songs and transfer tasks",
                    )),
            )
            .child(
                div()
                    .id("cloud-login")
                    .mt(px(4.0))
                    .px(px(20.0))
                    .py(px(9.0))
                    .rounded(px(10.0))
                    .bg(rgb(0x2563eb))
                    .hover(|s| s.bg(rgb(0x3b82f6)))
                    .cursor_pointer()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .on_click(move |_, _, _| bus.emit(&StreamingAction::RequestLogin(pid.clone())))
                    .child(ui_svg_icon(ui_svgs::USER_OUTLINE, px(14.5), rgb(0xffffff)))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0xffffff))
                            .child(l(locale, "账号登录", "Account Login")),
                    ),
            )
            .into_any_element();
    }

    let bus_refresh = actions.clone();
    let bus_choose = actions.clone();
    let bus_play_all = actions.clone();

    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            hub_card(pal).child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(pal.fg)
                                    .child(if locale.is_en() {
                                        format!("My Music Cloud · {} tracks", model.cloud_total)
                                    } else {
                                        format!("我的音乐云盘 · {} 首", model.cloud_total)
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(pal.fg_muted)
                                    .child(l(
                                        locale,
                                        "支持无损 FLAC / MP3 / M4A 断点分片上传与校验下载",
                                        "Supports resumable FLAC / MP3 / M4A chunked uploads & verified downloads",
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                BohrButton::new("cloud-refresh", l(locale, "刷新", "Refresh"))
                                    .size(BohrButtonSize::Sm)
                                    .icon(ThemeIconSlot::NavigationRefresh)
                                    .on_click(move |_, _, _| {
                                        bus_refresh.emit(&StreamingAction::RefreshCloud)
                                    }),
                            )
                            .child(
                                BohrButton::new(
                                    "cloud-choose",
                                    l(locale, "选择本地音频上传", "Upload Local Audio"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Primary)
                                    .icon(ThemeIconSlot::LibraryAdd)
                                    .on_click(move |_, _, _| {
                                        bus_choose.emit(&StreamingAction::ChooseCloudFiles)
                                    }),
                            )
                            .child(
                                BohrButton::new(
                                    "cloud-play-all",
                                    l(locale, "播放全部", "Play All"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Soft)
                                    .disabled(model.cloud_songs.is_empty())
                                    .on_click(move |_, _, _| {
                                        bus_play_all
                                            .emit(&StreamingAction::PlayAll("cloud".into()));
                                    }),
                            ),
                    ),
            ),
        )
        .when(!model.cloud_pending_files.is_empty(), |this| {
            this.child(
                hub_card(pal)
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.fg)
                            .child(l(locale, "待上传队列", "Pending Uploads")),
                    )
                    .children(model.cloud_pending_files.iter().enumerate().map(|(i, f)| {
                        let h_up = f.handle.clone();
                        let h_rm = f.handle.clone();
                        let b_up = actions.clone();
                        let b_rm = actions.clone();
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .p(px(10.0))
                            .rounded(pal.radius_md)
                            .bg(pal.subtle_bg)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(pal.fg)
                                            .child(f.name.clone()),
                                    )
                                    .child(
                                        div().text_size(px(11.0)).text_color(pal.fg_muted).child(
                                            format!(
                                                "{} · {}",
                                                f.format.to_ascii_uppercase(),
                                                format_byte_size(f.size_bytes)
                                            ),
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        BohrButton::new(
                                            format!("cloud-up-{i}"),
                                            l(locale, "上传", "Upload"),
                                        )
                                            .size(BohrButtonSize::Sm)
                                            .variant(BohrButtonVariant::Primary)
                                            .on_click(move |_, _, _| {
                                                b_up.emit(&StreamingAction::UploadCloudHandle(
                                                    h_up.clone(),
                                                ));
                                            }),
                                    )
                                    .child(
                                        BohrButton::new(
                                            format!("cloud-rm-{i}"),
                                            l(locale, "移除", "Remove"),
                                        )
                                            .size(BohrButtonSize::Sm)
                                            .variant(BohrButtonVariant::Ghost)
                                            .on_click(move |_, _, _| {
                                                b_rm.emit(&StreamingAction::RemoveCloudHandle(
                                                    h_rm.clone(),
                                                ));
                                            }),
                                    ),
                            )
                    })),
            )
        })
        .when(!model.cloud_transfers.is_empty(), |this| {
            this.child(
                hub_card(pal)
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.fg)
                            .child(l(locale, "传输任务", "Transfers")),
                    )
                    .children(model.cloud_transfers.iter().enumerate().map(|(i, task)| {
                        let pct = f64::from(task.percent.unwrap_or(0.0).clamp(0.0, 100.0));
                        let active =
                            !matches!(task.stage.as_str(), "completed" | "failed" | "cancelled");
                        let tid = task.transfer_id.clone();
                        let b_cancel = actions.clone();
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .p(px(10.0))
                            .rounded(pal.radius_md)
                            .bg(pal.subtle_bg)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(pal.fg)
                                            .child(format!(
                                                "[{}] {}",
                                                task.kind.to_ascii_uppercase(),
                                                task.file_name
                                            )),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(hub_badge(
                                                task.message.clone(),
                                                if task.error.is_some() || task.stage == "failed" {
                                                    HubBadgeTone::Danger
                                                } else if task.stage == "completed" {
                                                    HubBadgeTone::Success
                                                } else {
                                                    HubBadgeTone::Info
                                                },
                                                pal,
                                            ))
                                            .when(active, |this| {
                                                this.child(
                                                    BohrButton::new(
                                                        format!("cloud-cx-{i}"),
                                                        l(locale, "取消", "Cancel"),
                                                    )
                                                    .size(BohrButtonSize::Sm)
                                                    .variant(BohrButtonVariant::Danger)
                                                    .on_click(move |_, _, _| {
                                                        b_cancel.emit(
                                                            &StreamingAction::CancelCloudTransfer(
                                                                tid.clone(),
                                                            ),
                                                        );
                                                    }),
                                                )
                                            }),
                                    ),
                            )
                            .child(
                                ProgressScrubBar::new(format!("cloud-prog-{i}"), pct)
                                    .disabled(true),
                            )
                            .when_some(task.error.clone(), |this, err| {
                                this.child(
                                    div().text_size(px(11.0)).text_color(pal.danger).child(err),
                                )
                            })
                    })),
            )
        })
        .child(if model.cloud_songs.is_empty() {
            hub_empty_state(
                ThemeIconSlot::NavigationCloud,
                l(locale, "云盘暂时为空", "Music Cloud is Empty"),
                l(
                    locale,
                    "点击右上角“选择本地音频上传”即可将曲目备份至网易云音乐云盘",
                    "Click \"Upload Local Audio\" in the top right to back up tracks to your Music Cloud",
                ),
                None,
                pal,
            )
        } else {
            hub_card(pal)
                .child(div().flex().flex_col().gap(px(4.0)).children(
                    model.cloud_songs.iter().enumerate().map(|(i, s)| {
                        render_streaming_track_row(
                            i,
                            s,
                            "cloud",
                            model.current_playing_track_id.as_deref(),
                            &model.selected_track_ids,
                            true,
                            actions,
                            locale,
                            pal,
                        )
                    }),
                ))
                .into_any_element()
        })
        .into_any_element()
}

fn render_streaming_search(
    model: &StreamingPageModel,
    actions: &StreamingActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let kind_strip = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .children(
            StreamingSearchKind::all()
                .into_iter()
                .enumerate()
                .map(|(i, kind)| {
                    let active = model.search_kind == kind;
                    let bus = actions.clone();
                    let lbl = match kind {
                        StreamingSearchKind::Songs => l(locale, "单曲", "Songs"),
                        _ => kind.label_for(locale),
                    };
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "search-kind-{i}"
                        ))))
                        .px(px(16.0))
                        .py(px(7.0))
                        .rounded_full()
                        .bg(if active {
                            rgb(0xf8fafc).into()
                        } else {
                            pal.card_bg
                        })
                        .border_1()
                        .border_color(if active {
                            rgb(0xf8fafc).into()
                        } else {
                            pal.card_border
                        })
                        .text_size(px(12.5))
                        .font_weight(if active {
                            FontWeight::BOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active {
                            rgb(0x0f172a).into()
                        } else {
                            pal.fg_muted
                        })
                        .cursor_pointer()
                        .on_click(move |_, _, _| bus.emit(&StreamingAction::SetSearchKind(kind)))
                        .child(lbl)
                }),
        );

    let source_pills = div()
        .px(px(14.0))
        .py(px(7.0))
        .rounded_full()
        .bg(pal.card_bg)
        .border_1()
        .border_color(pal.card_border)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(pal.fg)
        .child(ui_svg_icon(ui_svgs::BOLT, px(13.0), pal.fg_muted))
        .child(l(locale, "全部音源  ⌄", "All Sources  ⌄"));

    let results_view: AnyElement = if model.search_query.trim().is_empty() {
        div()
            .w_full()
            .py(px(74.0))
            .rounded(px(18.0))
            .bg(pal.card_bg)
            .border_1()
            .border_color(pal.card_border)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .child(
                ThemeIcon::new(ThemeIconSlot::LibrarySearch)
                    .size(px(44.0))
                    .color(pal.fg_muted),
            )
            .child(
                div()
                    .text_size(px(17.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(pal.fg)
                    .child(l(
                        locale,
                        "搜索歌曲、专辑、歌单和歌手",
                        "Search songs, albums, playlists, and artists",
                    )),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(pal.fg_muted)
                    .child(l(
                        locale,
                        "输入关键词，可搜索全部来源、本地或指定平台。",
                        "Enter keywords to search across all sources, local library, or a specific provider.",
                    )),
            )
            .into_any_element()
    } else {
        match model.search_kind {
            StreamingSearchKind::Songs => {
                if model.search_tracks.is_empty() {
                    hub_empty_state(
                        ThemeIconSlot::LibrarySearch,
                        l(locale, "未找到匹配歌曲", "No matching tracks found"),
                        l(
                            locale,
                            "换一个关键词或切换音源平台重试",
                            "Try a different keyword or switch audio source",
                        ),
                        None,
                        pal,
                    )
                } else {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .children(model.search_tracks.iter().enumerate().map(|(i, t)| {
                            render_streaming_track_row(
                                i,
                                t,
                                "search",
                                model.current_playing_track_id.as_deref(),
                                &model.selected_track_ids,
                                false,
                                actions,
                                locale,
                                pal,
                            )
                        }))
                        .into_any_element()
                }
            }
            StreamingSearchKind::Albums => div()
                .grid()
                .grid_cols(4)
                .gap(px(14.0))
                .children(model.search_albums.iter().enumerate().map(|(i, alb)| {
                    let aid = alb.id.clone();
                    let bus = actions.clone();
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "salb-{i}-{}",
                            alb.id
                        ))))
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .p(px(12.0))
                        .rounded(pal.radius_md)
                        .bg(pal.subtle_bg)
                        .border_1()
                        .border_color(pal.card_border)
                        .cursor_pointer()
                        .hover(move |s| s.bg(pal.hover_bg))
                        .on_click(move |_, _, _| bus.emit(&StreamingAction::OpenAlbum(aid.clone())))
                        .child(CoverImg::new(alb.cover_url.clone(), px(110.0), px(10.0)))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.fg)
                                .text_ellipsis()
                                .child(alb.title.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(pal.fg_muted)
                                .child(if locale.is_en() {
                                    format!("{} · {} tracks", alb.artist, alb.track_count)
                                } else {
                                    format!("{} · {} 首", alb.artist, alb.track_count)
                                }),
                        )
                }))
                .into_any_element(),
            StreamingSearchKind::Playlists => {
                render_playlist_card_grid(&model.search_playlists, "search-pl", actions, locale, pal)
            }
            StreamingSearchKind::Artists => {
                div()
                    .grid()
                    .grid_cols(4)
                    .gap(px(14.0))
                    .children(model.search_artists.iter().enumerate().map(|(i, art)| {
                        let aid = art.id.clone();
                        let bus = actions.clone();
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "sart-{i}-{}",
                                art.id
                            ))))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(8.0))
                            .p(px(14.0))
                            .rounded(pal.radius_md)
                            .bg(pal.subtle_bg)
                            .border_1()
                            .border_color(pal.card_border)
                            .cursor_pointer()
                            .hover(move |s| s.bg(pal.hover_bg))
                            .on_click(move |_, _, _| {
                                bus.emit(&StreamingAction::OpenArtist(aid.clone()))
                            })
                            .child(CoverImg::new(art.avatar_url.clone(), px(88.0), px(999.0)))
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.fg)
                                    .child(art.name.clone()),
                            )
                            .child(div().text_size(px(11.0)).text_color(pal.fg_muted).child(
                                if locale.is_en() {
                                    format!(
                                        "{} tracks · {} albums",
                                        art.track_count, art.album_count
                                    )
                                } else {
                                    format!(
                                        "{} 首单曲 · {} 张专辑",
                                        art.track_count, art.album_count
                                    )
                                },
                            ))
                    }))
                    .into_any_element()
            }
        }
    };

    let bus_more = actions.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(kind_strip)
                .child(source_pills),
        )
        .when_some(model.search_error.clone(), |this, err| {
            this.child(hub_banner(err, true, pal))
        })
        .child(results_view)
        .when(model.search_has_more, |this| {
            this.child(
                BohrButton::new("search-more", l(locale, "加载更多结果", "Load More Results"))
                    .variant(BohrButtonVariant::Secondary)
                    .on_click(move |_, _, _| bus_more.emit(&StreamingAction::LoadMoreSearch)),
            )
        })
        .into_any_element()
}

fn render_streaming_detail(
    detail: &StreamingDetailState,
    model: &StreamingPageModel,
    actions: &StreamingActions,
    locale: UiLocale,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> AnyElement {
    let bus_back = actions.clone();
    let bus_play = actions.clone();
    let bus_filter = actions.clone();
    let bus_clear = actions.clone();
    let bus_batch_fav = actions.clone();
    let filter_focus = make_focus_handle("streaming-detail-filter", window, cx);
    let rows = filtered_sorted_detail_tracks(detail);

    hub_card(pal)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(16.0))
                .child(
                    BohrButton::new("detail-back", l(locale, "返回", "Back"))
                        .size(BohrButtonSize::Sm)
                        .icon(ThemeIconSlot::NavigationBack)
                        .on_click(move |_, _, _| bus_back.emit(&StreamingAction::CloseDetail)),
                )
                .child(CoverImg::new(detail.cover_url.clone(), px(96.0), px(14.0)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .gap(px(4.0))
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(20.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(detail.title.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(pal.fg_muted)
                                .child(detail.subtitle.clone()),
                        )
                        .when_some(detail.description.clone(), |this, desc| {
                            this.child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(pal.fg_muted)
                                    .text_ellipsis()
                                    .child(desc),
                            )
                        }),
                )
                .child(
                    BohrButton::new("detail-play-all", l(locale, "播放全部", "Play All"))
                        .variant(BohrButtonVariant::Primary)
                        .icon(ThemeIconSlot::PlaybackPlay)
                        .disabled(detail.tracks.is_empty())
                        .on_click(move |_, _, _| {
                            bus_play.emit(&StreamingAction::PlayAll("detail".into()));
                        }),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    SearchField::new("detail-filter-input", detail.filter_query.clone())
                        .placeholder(l(
                            locale,
                            "在当前列表中筛选曲目...",
                            "Filter tracks in this list...",
                        ))
                        .track_focus(filter_focus)
                        .on_change(move |q, win, _| {
                            bus_filter.emit(&StreamingAction::UpdateDetailFilter(q));
                            win.refresh();
                        })
                        .on_clear(move |win, _| {
                            bus_clear.emit(&StreamingAction::UpdateDetailFilter(String::new()));
                            win.refresh();
                        })
                        .w(px(260.0)),
                )
                .when(!model.selected_track_ids.is_empty(), |this| {
                    this.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(hub_badge(
                                if locale.is_en() {
                                    format!("{} selected", model.selected_track_ids.len())
                                } else {
                                    format!("已选 {} 首", model.selected_track_ids.len())
                                },
                                HubBadgeTone::Accent,
                                pal,
                            ))
                            .child(
                                BohrButton::new(
                                    "batch-fav",
                                    l(locale, "批量收藏", "Favorite Selected"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Soft)
                                    .on_click(move |_, _, _| {
                                        bus_batch_fav.emit(&StreamingAction::BatchFavoriteSelected);
                                    }),
                            ),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .children(rows.into_iter().enumerate().map(|(i, t)| {
                    render_streaming_track_row(
                        i,
                        t,
                        "detail",
                        model.current_playing_track_id.as_deref(),
                        &model.selected_track_ids,
                        false,
                        actions,
                        locale,
                        pal,
                    )
                })),
        )
        .into_any_element()
}

// ============================================================================
// 2. LoginPageView (QR 801/802/800/803 + Phone Captcha + Password + Cookie)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum LoginMethod {
    #[default]
    QrCode,
    PhoneCaptcha,
    Password,
    Cookie,
    Server,
}

impl LoginMethod {
    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::QrCode, UiLocale::EnUs) => "QR Code",
            (Self::QrCode, UiLocale::ZhCn) => "扫码登录",
            (Self::PhoneCaptcha, UiLocale::EnUs) => "SMS Code",
            (Self::PhoneCaptcha, UiLocale::ZhCn) => "手机验证码",
            (Self::Password, UiLocale::EnUs) => "Password",
            (Self::Password, UiLocale::ZhCn) => "账号密码",
            (Self::Cookie, UiLocale::EnUs) => "Cookie Import",
            (Self::Cookie, UiLocale::ZhCn) => "Cookie 导入",
            (Self::Server, UiLocale::EnUs) => "Server Auth",
            (Self::Server, UiLocale::ZhCn) => "服务器认证",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum QrLoginStatus {
    #[default]
    Idle,
    Loading,
    Ready,
    Scanned,
    Expired,
    Success,
    Error,
}

impl QrLoginStatus {
    /// Maps NetEase QR polling response codes (`800/801/802/803`) to UI states.
    pub const fn from_ncm_code(code: i32) -> Self {
        match code {
            800 => Self::Expired,
            801 => Self::Ready,
            802 => Self::Scanned,
            803 => Self::Success,
            _ => Self::Error,
        }
    }

    pub const fn status_text(self) -> &'static str {
        self.status_text_for(UiLocale::ZhCn)
    }

    pub const fn status_text_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Idle, UiLocale::EnUs) => "Click to generate QR code",
            (Self::Idle, UiLocale::ZhCn) => "点击生成二维码",
            (Self::Loading, UiLocale::EnUs) => "Generating QR code…",
            (Self::Loading, UiLocale::ZhCn) => "正在生成二维码…",
            (Self::Ready, UiLocale::EnUs) => "Waiting for scan (801) · Scan with the mobile app",
            (Self::Ready, UiLocale::ZhCn) => "等待扫码 (801) · 打开手机端 App 扫描",
            (Self::Scanned, UiLocale::EnUs) => "Scanned (802) · Confirm on your phone",
            (Self::Scanned, UiLocale::ZhCn) => "已扫码待确认 (802) · 请在手机上点击授权",
            (Self::Expired, UiLocale::EnUs) => "QR code expired (800) · Click refresh",
            (Self::Expired, UiLocale::ZhCn) => "二维码已过期 (800) · 点击刷新",
            (Self::Success, UiLocale::EnUs) => "Login authorized (803)",
            (Self::Success, UiLocale::ZhCn) => "授权登录成功 (803)",
            (Self::Error, UiLocale::EnUs) => "QR status error · Please retry",
            (Self::Error, UiLocale::ZhCn) => "二维码状态异常 · 请重试",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginProviderCardModel {
    pub id: String,
    pub name: String,
    pub description: String,
    pub available: bool,
    pub logged_in: bool,
    pub user_nickname: Option<String>,
    pub user_id: Option<String>,
    pub avatar_url: Option<String>,
    pub supports_qr: bool,
    pub supports_phone_captcha: bool,
    pub supports_password: bool,
    pub supports_cookie: bool,
    pub supports_server: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginPageModel {
    pub providers: Vec<LoginProviderCardModel>,
    pub selected_provider_id: Option<String>,
    pub active_method: LoginMethod,
    pub qr_status: QrLoginStatus,
    pub qr_image_data_uri: Option<String>,
    pub qr_key: Option<String>,
    pub phone: String,
    pub country_code: String,
    pub captcha_code: String,
    pub captcha_cooldown_sec: u32,
    pub account_identifier: String,
    pub password_input: String,
    pub cookie_input: String,
    pub server_url: String,
    pub server_username: String,
    pub server_password: String,
    pub disclaimer_accepted: bool,
    pub uid_copied: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub status_message: Option<String>,
}

impl Default for LoginPageModel {
    fn default() -> Self {
        Self {
            providers: Vec::new(),
            selected_provider_id: None,
            active_method: LoginMethod::QrCode,
            qr_status: QrLoginStatus::Idle,
            qr_image_data_uri: None,
            qr_key: None,
            phone: String::new(),
            country_code: "86".to_string(),
            captcha_code: String::new(),
            captcha_cooldown_sec: 0,
            account_identifier: String::new(),
            password_input: String::new(),
            cookie_input: String::new(),
            server_url: String::new(),
            server_username: String::new(),
            server_password: String::new(),
            disclaimer_accepted: true,
            uid_copied: false,
            busy: false,
            error: None,
            status_message: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginAction {
    SelectProvider(String),
    BackToProviders,
    SelectMethod(LoginMethod),
    AcceptDisclaimer,
    RefreshQr,
    PollQrStatus,
    UpdatePhone(String),
    UpdateCountryCode(String),
    UpdateCaptcha(String),
    SendPhoneCaptcha,
    SubmitPhoneCaptcha,
    UpdateIdentifier(String),
    UpdatePassword(String),
    SubmitPasswordLogin,
    UpdateCookie(String),
    SubmitCookieImport,
    UpdateServerUrl(String),
    UpdateServerUsername(String),
    UpdateServerPassword(String),
    SubmitServerLogin,
    CopyUid(String),
    Logout(String),
    ContinueAfterSuccess,
}

pub type LoginActions = ActionBus<LoginAction>;

#[derive(Clone, IntoElement)]
pub struct LoginPageView {
    pub model: LoginPageModel,
    pub actions: LoginActions,
}

impl LoginPageView {
    pub fn new(model: LoginPageModel, actions: LoginActions) -> Self {
        Self { model, actions }
    }
}

impl RenderOnce for LoginPageView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = HubPalette::resolve(cx);
        let locale = ActiveLocaleState::current(cx);
        let active_provider = self
            .model
            .selected_provider_id
            .as_ref()
            .and_then(|id| self.model.providers.iter().find(|p| &p.id == id));

        if let Some(prov) = active_provider {
            if !prov.logged_in && !self.model.disclaimer_accepted {
                let bus_acc = self.actions.clone();
                let bus_can = self.actions.clone();
                return div()
                    .size_full()
                    .bg(linear_gradient(
                        135.0,
                        linear_color_stop(rgb(0x0d121d), 0.0),
                        linear_color_stop(rgb(0x10141c), 1.0),
                    ))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .w(px(480.0))
                            .p(px(28.0))
                            .rounded(px(22.0))
                            .bg(rgb(0x181a1f))
                            .border_1()
                            .border_color(rgba(0xffffff18))
                            .flex()
                            .flex_col()
                            .gap(px(14.0))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(pal.fg_muted)
                                    .child(if locale.is_en() {
                                        format!("Sign in to {}", prov.name)
                                    } else {
                                        "登录 NetEase Cloud Music".to_string()
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(22.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(0xf8fafc))
                                    .child(l(locale, "免责声明", "Disclaimer")),
                            )
                            .child(
                                div()
                                    .mt(px(4.0))
                                    .text_size(px(13.0))
                                    .line_height(px(22.0))
                                    .text_color(rgb(0xe2e8f0))
                                    .child(l(
                                        locale,
                                        "Twilight Echo 提供插件接入能力，音源服务与内容由对应平台提供。",
                                        "Twilight Echo provides plugin integration only; audio services and content are provided by the respective platforms.",
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .line_height(px(22.0))
                                    .text_color(rgb(0xe2e8f0))
                                    .child(l(
                                        locale,
                                        "使用插件须遵守对应平台的服务条款，仅访问你有权使用的内容。登录不会授予额外的会员或版权权限。",
                                        "Using plugins must comply with the platform's Terms of Service. Sign-in does not grant additional membership or licensing rights.",
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .line_height(px(22.0))
                                    .text_color(rgb(0xe2e8f0))
                                    .child(l(
                                        locale,
                                        "第三方接口可能变更或限制访问。请自行判断并承担账号授权及使用插件的相关风险。",
                                        "Third-party APIs may change or restrict access. You assume responsibility for authorizing accounts and using plugins.",
                                    )),
                            )
                            .child(
                                div()
                                    .mt(px(10.0))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_end()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .id("login-disclaimer-cancel")
                                            .px(px(20.0))
                                            .py(px(10.0))
                                            .rounded(px(12.0))
                                            .bg(rgba(0xffffff08))
                                            .border_1()
                                            .border_color(rgb(0x3b82f6))
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(0xf8fafc))
                                            .cursor_pointer()
                                            .on_click(move |_, _, _| {
                                                bus_can.emit(&LoginAction::BackToProviders)
                                            })
                                            .child(l(locale, "取消", "Cancel")),
                                    )
                                    .child(
                                        div()
                                            .id("login-accept-disclaimer")
                                            .px(px(22.0))
                                            .py(px(10.0))
                                            .rounded(px(12.0))
                                            .bg(rgb(0x2563eb))
                                            .hover(|s| s.bg(rgb(0x3b82f6)))
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(0xffffff))
                                            .cursor_pointer()
                                            .on_click(move |_, _, _| {
                                                bus_acc.emit(&LoginAction::AcceptDisclaimer)
                                            })
                                            .child(l(locale, "同意并继续", "Agree & Continue")),
                                    ),
                            ),
                    )
                    .into_any_element();
            }
        }

        let header = hub_header(
            "ACCOUNT CENTER",
            active_provider
                .map(|p| {
                    if locale.is_en() {
                        format!("Connect {}", p.name)
                    } else {
                        format!("连接 {}", p.name)
                    }
                })
                .unwrap_or_else(|| {
                    l(locale, "选择音乐平台账号", "Choose Music Platform Account").to_string()
                }),
            Some(
                l(
                    locale,
                    "凭据仅保留在本机 DPAPI / AES-256-GCM 加密存储中，不上传外部服务器",
                    "Credentials are stored locally using DPAPI / AES-256-GCM encryption and never uploaded",
                )
                .into(),
            ),
            active_provider.map(|_| {
                let bus = self.actions.clone();
                BohrButton::new("login-back-list", l(locale, "全部平台", "All Platforms"))
                    .size(BohrButtonSize::Sm)
                    .icon(ThemeIconSlot::NavigationBack)
                    .on_click(move |_, _, _| bus.emit(&LoginAction::BackToProviders))
                    .into_any_element()
            }),
            &pal,
        );

        let content: AnyElement = if let Some(prov) = active_provider {
            if prov.logged_in {
                let pid_out = prov.id.clone();
                let uid_str = prov.user_id.clone().unwrap_or_default();
                let bus_out = self.actions.clone();
                let bus_copy = self.actions.clone();
                let bus_cont = self.actions.clone();
                hub_card(&pal)
                    .max_w(px(560.0))
                    .mx_auto()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(16.0))
                            .child(CoverImg::new(prov.avatar_url.clone(), px(76.0), px(999.0)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .text_size(px(20.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(pal.fg)
                                                    .child(
                                                        prov.user_nickname
                                                            .clone()
                                                            .unwrap_or_else(|| prov.name.clone()),
                                                    ),
                                            )
                                            .child(hub_badge(
                                                l(locale, "已连接", "Connected"),
                                                HubBadgeTone::Success,
                                                &pal,
                                            )),
                                    )
                                    .when(!uid_str.is_empty(), |this| {
                                        this.child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(pal.fg_muted)
                                                .child(format!("UID: {uid_str}")),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(10.0))
                            .child(
                                BohrButton::new(
                                    "login-continue",
                                    l(locale, "进入在线音乐库", "Open Streaming Library"),
                                )
                                    .variant(BohrButtonVariant::Primary)
                                    .on_click(move |_, _, _| {
                                        bus_cont.emit(&LoginAction::ContinueAfterSuccess);
                                    }),
                            )
                            .when(!uid_str.is_empty(), |this| {
                                let u_cp = uid_str.clone();
                                this.child(
                                    BohrButton::new(
                                        "login-copy-uid",
                                        if self.model.uid_copied {
                                            l(locale, "已复制 UID", "UID Copied")
                                        } else {
                                            l(locale, "复制 UID", "Copy UID")
                                        },
                                    )
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(
                                        move |_, _, _| {
                                            bus_copy.emit(&LoginAction::CopyUid(u_cp.clone()));
                                        },
                                    ),
                                )
                            })
                            .child(
                                BohrButton::new("login-logout", l(locale, "退出登录", "Log Out"))
                                    .variant(BohrButtonVariant::Danger)
                                    .on_click(move |_, _, _| {
                                        bus_out.emit(&LoginAction::Logout(pid_out.clone()));
                                    }),
                            ),
                    )
                    .into_any_element()
            } else if !self.model.disclaimer_accepted {
                let bus = self.actions.clone();
                hub_card(&pal)
                    .max_w(px(560.0))
                    .mx_auto()
                    .child(
                        div()
                            .text_size(px(16.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(pal.fg)
                            .child(l(
                                locale,
                                "第三方平台账号免责声明",
                                "Third-Party Account Disclaimer",
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(pal.fg_muted)
                            .child(l(
                                locale,
                                "登录过程仅与官方音源接口通信，所有会话 Cookie 使用本机加密存储，请勿向他人泄露凭据或 QR 授权凭证。",
                                "Login communicates only with official provider APIs. Session cookies are stored locally encrypted—never share credentials or QR tokens.",
                            )),
                    )
                    .child(
                        BohrButton::new(
                            "login-accept-disclaimer",
                            l(locale, "已知晓并继续登录", "Acknowledge & Continue"),
                        )
                            .variant(BohrButtonVariant::Primary)
                            .on_click(move |_, _, _| bus.emit(&LoginAction::AcceptDisclaimer)),
                    )
                    .into_any_element()
            } else {
                render_login_method_stage(prov, &self.model, &self.actions, locale, window, cx, &pal)
            }
        } else if self.model.providers.is_empty() {
            hub_empty_state(
                ThemeIconSlot::NavigationPlugin,
                l(locale, "暂无支持登录的音源插件", "No Login-Capable Source Plugins"),
                l(
                    locale,
                    "请在“扩展中心”启用网易云音乐或其它在线音源插件",
                    "Enable NetEase Cloud Music or another online source plugin in Extensions",
                ),
                None,
                &pal,
            )
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .children(self.model.providers.iter().enumerate().map(|(i, card)| {
                    let pid = card.id.clone();
                    let bus = self.actions.clone();
                    hub_card(&pal)
                        .id(ElementId::Name(SharedString::from(format!(
                            "login-card-{i}-{}",
                            card.id
                        ))))
                        .cursor_pointer()
                        .hover(move |s| s.bg(pal.hover_bg))
                        .on_click(move |_, _, _| {
                            bus.emit(&LoginAction::SelectProvider(pid.clone()))
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(14.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(12.0))
                                        .child(CoverImg::new(
                                            card.avatar_url.clone(),
                                            px(48.0),
                                            px(12.0),
                                        ))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(2.0))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(8.0))
                                                        .child(
                                                            div()
                                                                .text_size(px(15.0))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(pal.fg)
                                                                .child(card.name.clone()),
                                                        )
                                                        .child(hub_badge(
                                                            if card.logged_in {
                                                                l(locale, "已连接", "Connected")
                                                            } else if card.available {
                                                                l(locale, "可登录", "Available")
                                                            } else {
                                                                l(locale, "不可用", "Unavailable")
                                                            },
                                                            if card.logged_in {
                                                                HubBadgeTone::Success
                                                            } else if card.available {
                                                                HubBadgeTone::Accent
                                                            } else {
                                                                HubBadgeTone::Warning
                                                            },
                                                            &pal,
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(12.0))
                                                        .text_color(pal.fg_muted)
                                                        .child(
                                                            card.user_nickname
                                                                .clone()
                                                                .unwrap_or_else(|| {
                                                                    card.description.clone()
                                                                }),
                                                        ),
                                                ),
                                        ),
                                )
                                .child(
                                    BohrButton::new(
                                        format!("login-open-{i}"),
                                        if card.logged_in {
                                            l(locale, "管理", "Manage")
                                        } else {
                                            l(locale, "登录", "Sign In")
                                        },
                                    )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Soft),
                                ),
                        )
                }))
                .into_any_element()
        };

        scrollable_page_frame(
            "login-page-scroll",
            window,
            cx,
            div()
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(header)
                .when_some(self.model.error.clone(), |this, err| {
                    this.child(hub_banner(err, true, &pal))
                })
                .when_some(self.model.status_message.clone(), |this, msg| {
                    this.child(hub_banner(msg, false, &pal))
                })
                .child(content),
        )
    }
}

fn render_login_method_stage(
    prov: &LoginProviderCardModel,
    model: &LoginPageModel,
    actions: &LoginActions,
    locale: UiLocale,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> AnyElement {
    let mut supported = Vec::new();
    if prov.supports_qr {
        supported.push(LoginMethod::QrCode);
    }
    if prov.supports_phone_captcha {
        supported.push(LoginMethod::PhoneCaptcha);
    }
    if prov.supports_password {
        supported.push(LoginMethod::Password);
    }
    if prov.supports_cookie {
        supported.push(LoginMethod::Cookie);
    }
    if prov.supports_server {
        supported.push(LoginMethod::Server);
    }
    if supported.is_empty() {
        supported.push(LoginMethod::QrCode);
    }

    let tabs =
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .children(supported.into_iter().enumerate().map(|(i, method)| {
                let active = model.active_method == method;
                let bus = actions.clone();
                BohrButton::new(format!("login-meth-{i}"), method.label_for(locale))
                    .size(BohrButtonSize::Sm)
                    .variant(if active {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Secondary
                    })
                    .on_click(move |_, _, _| bus.emit(&LoginAction::SelectMethod(method)))
            }));

    let form_body: AnyElement = match model.active_method {
        LoginMethod::QrCode => {
            let bus_ref = actions.clone();
            let bus_poll = actions.clone();
            let qr_box = render_qr_preview_box(
                "login-qr-code-box",
                model.qr_image_data_uri.as_deref(),
                model.qr_key.as_deref().unwrap_or("twilight-echo-qr"),
                192.0,
                pal,
            );
            let tone = match model.qr_status {
                QrLoginStatus::Success => HubBadgeTone::Success,
                QrLoginStatus::Scanned => HubBadgeTone::Info,
                QrLoginStatus::Expired | QrLoginStatus::Error => HubBadgeTone::Danger,
                _ => HubBadgeTone::Accent,
            };
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(14.0))
                .py(px(12.0))
                .child(qr_box)
                .child(hub_badge(
                    model.qr_status.status_text_for(locale),
                    tone,
                    pal,
                ))
                .when_some(model.qr_key.clone(), |this, k| {
                    this.child(
                        div()
                            .text_size(px(11.0))
                            .text_color(pal.fg_muted)
                            .child(format!("Key: {k}")),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            BohrButton::new(
                                "login-qr-refresh",
                                l(locale, "刷新二维码", "Refresh QR Code"),
                            )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Secondary)
                                .icon(ThemeIconSlot::NavigationRefresh)
                                .on_click(move |_, _, _| bus_ref.emit(&LoginAction::RefreshQr)),
                        )
                        .child(
                            BohrButton::new(
                                "login-qr-poll",
                                l(locale, "检查扫码状态", "Check Scan Status"),
                            )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Soft)
                                .on_click(move |_, _, _| bus_poll.emit(&LoginAction::PollQrStatus)),
                        ),
                )
                .into_any_element()
        }
        LoginMethod::PhoneCaptcha => {
            let f_cc = make_focus_handle("login-cc", window, cx);
            let f_ph = make_focus_handle("login-phone", window, cx);
            let f_cap = make_focus_handle("login-captcha", window, cx);
            let b_cc = actions.clone();
            let b_ph = actions.clone();
            let b_cap = actions.clone();
            let b_send = actions.clone();
            let b_sub = actions.clone();
            let cooldown = model.captcha_cooldown_sec;
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(
                            BohrInput::new("login-country-code", model.country_code.clone())
                                .placeholder("86")
                                .track_focus(f_cc)
                                .on_change(move |v, win, _| {
                                    b_cc.emit(&LoginAction::UpdateCountryCode(v));
                                    win.refresh();
                                })
                                .w(px(82.0)),
                        )
                        .child(
                            BohrInput::new("login-phone-input", model.phone.clone())
                                .placeholder(l(locale, "输入手机号码", "Enter phone number"))
                                .track_focus(f_ph)
                                .on_change(move |v, win, _| {
                                    b_ph.emit(&LoginAction::UpdatePhone(v));
                                    win.refresh();
                                })
                                .flex_1(),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(
                            BohrInput::new("login-captcha-input", model.captcha_code.clone())
                                .placeholder(l(locale, "短信验证码", "SMS verification code"))
                                .track_focus(f_cap)
                                .on_change(move |v, win, _| {
                                    b_cap.emit(&LoginAction::UpdateCaptcha(v));
                                    win.refresh();
                                })
                                .flex_1(),
                        )
                        .child(
                            BohrButton::new(
                                "login-send-captcha",
                                if cooldown > 0 {
                                    if locale.is_en() {
                                        format!("Resend in {cooldown}s")
                                    } else {
                                        format!("{cooldown}s 后重发")
                                    }
                                } else {
                                    l(locale, "发送验证码", "Send Code").to_string()
                                },
                            )
                            .disabled(model.busy || cooldown > 0 || model.phone.trim().is_empty())
                            .on_click(move |_, _, _| b_send.emit(&LoginAction::SendPhoneCaptcha)),
                        ),
                )
                .child(
                    BohrButton::new(
                        "login-captcha-submit",
                        l(locale, "验证码登录", "Sign In with Code"),
                    )
                        .variant(BohrButtonVariant::Primary)
                        .disabled(
                            model.busy
                                || model.phone.trim().is_empty()
                                || model.captcha_code.trim().is_empty(),
                        )
                        .on_click(move |_, _, _| b_sub.emit(&LoginAction::SubmitPhoneCaptcha)),
                )
                .into_any_element()
        }
        LoginMethod::Password => {
            let f_id = make_focus_handle("login-acc-id", window, cx);
            let f_pw = make_focus_handle("login-acc-pw", window, cx);
            let b_id = actions.clone();
            let b_pw = actions.clone();
            let b_sub = actions.clone();
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    BohrInput::new("login-id-input", model.account_identifier.clone())
                        .placeholder(l(locale, "手机号或邮箱账号", "Phone number or email"))
                        .track_focus(f_id)
                        .on_change(move |v, win, _| {
                            b_id.emit(&LoginAction::UpdateIdentifier(v));
                            win.refresh();
                        }),
                )
                .child(render_secret_input(
                    "login-pw-input",
                    model.password_input.clone(),
                    l(locale, "输入密码", "Enter password"),
                    model.busy,
                    f_pw,
                    pal,
                    window,
                    move |v, win, _| {
                        b_pw.emit(&LoginAction::UpdatePassword(v));
                        win.refresh();
                    },
                    None,
                ))
                .child(
                    BohrButton::new("login-pw-submit", l(locale, "登录", "Sign In"))
                        .variant(BohrButtonVariant::Primary)
                        .disabled(model.busy || model.account_identifier.trim().is_empty())
                        .on_click(move |_, _, _| b_sub.emit(&LoginAction::SubmitPasswordLogin)),
                )
                .into_any_element()
        }
        LoginMethod::Cookie => {
            let f_ck = make_focus_handle("login-cookie", window, cx);
            let b_ck = actions.clone();
            let b_sub = actions.clone();
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div().text_size(px(12.0)).text_color(pal.fg_muted).child(l(
                        locale,
                        "粘贴浏览器或桌面客户端的完整 Cookie（如包含 MUSIC_U=...; __csrf=...）",
                        "Paste the full Cookie from your browser or desktop client (e.g. MUSIC_U=...; __csrf=...)",
                    )),
                )
                .child(
                    BohrInput::new("login-cookie-input", model.cookie_input.clone())
                        .placeholder("MUSIC_U=...; __csrf=...")
                        .track_focus(f_ck)
                        .clearable(true)
                        .on_change(move |v, win, _| {
                            b_ck.emit(&LoginAction::UpdateCookie(v));
                            win.refresh();
                        }),
                )
                .child(
                    BohrButton::new(
                        "login-cookie-submit",
                        l(locale, "导入并验证 Cookie", "Import & Verify Cookie"),
                    )
                        .variant(BohrButtonVariant::Primary)
                        .disabled(model.busy || model.cookie_input.trim().is_empty())
                        .on_click(move |_, _, _| b_sub.emit(&LoginAction::SubmitCookieImport)),
                )
                .into_any_element()
        }
        LoginMethod::Server => {
            let f_url = make_focus_handle("login-srv-url", window, cx);
            let f_u = make_focus_handle("login-srv-user", window, cx);
            let f_p = make_focus_handle("login-srv-pw", window, cx);
            let b_url = actions.clone();
            let b_u = actions.clone();
            let b_p = actions.clone();
            let b_sub = actions.clone();
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    BohrInput::new("login-srv-url-in", model.server_url.clone())
                        .placeholder("https://music.example.com/jellyfin")
                        .track_focus(f_url)
                        .on_change(move |v, win, _| {
                            b_url.emit(&LoginAction::UpdateServerUrl(v));
                            win.refresh();
                        }),
                )
                .child(
                    BohrInput::new("login-srv-u-in", model.server_username.clone())
                        .placeholder(l(locale, "用户名", "Username"))
                        .track_focus(f_u)
                        .on_change(move |v, win, _| {
                            b_u.emit(&LoginAction::UpdateServerUsername(v));
                            win.refresh();
                        }),
                )
                .child(render_secret_input(
                    "login-srv-p-in",
                    model.server_password.clone(),
                    l(locale, "密码", "Password"),
                    model.busy,
                    f_p,
                    pal,
                    window,
                    move |v, win, _| {
                        b_p.emit(&LoginAction::UpdateServerPassword(v));
                        win.refresh();
                    },
                    None,
                ))
                .child(
                    BohrButton::new(
                        "login-srv-submit",
                        l(locale, "连接服务器", "Connect Server"),
                    )
                        .variant(BohrButtonVariant::Primary)
                        .disabled(model.busy || model.server_url.trim().is_empty())
                        .on_click(move |_, _, _| b_sub.emit(&LoginAction::SubmitServerLogin)),
                )
                .into_any_element()
        }
    };

    hub_card(pal)
        .max_w(px(580.0))
        .mx_auto()
        .child(tabs)
        .child(form_body)
        .into_any_element()
}

// ============================================================================
// 3. RadioPodcastPageView (RadioBrowser + M3U/PLS Import + RSS Podcasts)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum RadioPodcastTab {
    #[default]
    Radio,
    Podcast,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RadioStationItem {
    pub id: String,
    pub name: String,
    pub stream_url: String,
    pub homepage: Option<String>,
    pub country_code: Option<String>,
    pub codec: Option<String>,
    pub bitrate_kbps: Option<u32>,
    pub tags: Vec<String>,
    pub allow_insecure_http: bool,
    pub favicon_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RadioBrowserResult {
    #[serde(default)]
    pub homepage: Option<String>,
    pub station_uuid: String,
    pub name: String,
    pub stream_url: String,
    pub country_code: Option<String>,
    pub codec: Option<String>,
    pub bitrate_kbps: Option<u32>,
    pub tags: Vec<String>,
    pub votes: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PodcastEpisodeItem {
    pub guid: String,
    pub title: String,
    pub duration_sec: f64,
    pub progress_sec: f64,
    pub playback_rate: f32,
    pub published_at: Option<String>,
    pub completed: bool,
    pub summary: Option<String>,
    pub audio_url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PodcastSubscriptionItem {
    pub id: String,
    pub title: String,
    pub author: Option<String>,
    pub feed_url: String,
    pub cover_url: Option<String>,
    pub episode_count: usize,
    pub last_error: Option<String>,
    pub episodes: Vec<PodcastEpisodeItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RadioPodcastPageModel {
    pub tab: RadioPodcastTab,
    pub station_name_input: String,
    pub station_url_input: String,
    pub allow_insecure_http: bool,
    pub m3u_pls_input: String,
    pub directory_query: String,
    #[serde(skip)]
    pub directory_generation: u64,
    #[serde(default)]
    pub directory_error: Option<String>,
    pub directory_busy: bool,
    pub directory_results: Vec<RadioBrowserResult>,
    pub stations: Vec<RadioStationItem>,
    pub active_station_id: Option<String>,
    pub podcast_feed_input: String,
    pub podcast_busy: bool,
    pub subscriptions: Vec<PodcastSubscriptionItem>,
    pub selected_podcast_id: Option<String>,
    pub active_episode_guid: Option<String>,
    pub playback_rate: f32,
    pub form_busy: bool,
    #[serde(default)]
    pub notice: Option<String>,
    #[serde(default)]
    pub undo_token: Option<String>,
    pub error: Option<String>,
}

impl Default for RadioPodcastPageModel {
    fn default() -> Self {
        Self {
            tab: RadioPodcastTab::Radio,
            station_name_input: String::new(),
            station_url_input: String::new(),
            allow_insecure_http: false,
            m3u_pls_input: String::new(),
            directory_query: String::new(),
            directory_generation: 0,
            directory_error: None,
            directory_busy: false,
            directory_results: Vec::new(),
            stations: Vec::new(),
            active_station_id: None,
            podcast_feed_input: String::new(),
            podcast_busy: false,
            subscriptions: Vec::new(),
            selected_podcast_id: None,
            active_episode_guid: None,
            playback_rate: 1.0,
            form_busy: false,
            notice: None,
            undo_token: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum RadioPodcastAction {
    RefreshStations,
    SelectTab(RadioPodcastTab),
    UpdateStationName(String),
    UpdateStationUrl(String),
    ToggleAllowHttp(bool),
    AddStation,
    UpdatePlaylistImport(String),
    ImportM3uOrPls,
    UpdateDirectoryQuery(String),
    SearchDirectory,
    AddDirectoryStation(String),
    PlayStation(String),
    RemoveStation(String),
    UpdateFeedUrl(String),
    SubscribeFeed,
    RefreshAllFeeds,
    RefreshFeed(String),
    SelectPodcast(String),
    UnsubscribeFeed(String),
    RestoreUnsubscribe(String),
    PlayEpisode {
        podcast_id: String,
        guid: String,
    },
    ToggleEpisodeCompleted {
        podcast_id: String,
        guid: String,
    },
    SeekEpisodeProgress {
        podcast_id: String,
        guid: String,
        position_sec: f64,
    },
    SetPlaybackRate(f32),
}

pub type RadioPodcastActions = ActionBus<RadioPodcastAction>;

/// Computes normalized episode progress (`0.0..=100.0`) and remaining label (`剩余 MM:SS`).
pub fn format_episode_progress(episode: &PodcastEpisodeItem) -> (f64, String) {
    format_episode_progress_for(episode, UiLocale::ZhCn)
}

pub fn format_episode_progress_for(
    episode: &PodcastEpisodeItem,
    locale: UiLocale,
) -> (f64, String) {
    if episode.completed {
        return (100.0, l(locale, "已播完", "Played").to_string());
    }
    if episode.progress_sec <= 0.5 {
        return (0.0, format_duration_mmss(episode.duration_sec));
    }
    if episode.duration_sec.is_finite() && episode.duration_sec > 0.0 {
        let pct = ((episode.progress_sec / episode.duration_sec) * 100.0).clamp(0.0, 100.0);
        let rem = (episode.duration_sec - episode.progress_sec).max(0.0);
        let label = if locale.is_en() {
            format!("{} left", format_duration_mmss(rem))
        } else {
            format!("剩余 {}", format_duration_mmss(rem))
        };
        (pct, label)
    } else {
        let label = if locale.is_en() {
            format!("{} played", format_duration_mmss(episode.progress_sec))
        } else {
            format!("已听 {}", format_duration_mmss(episode.progress_sec))
        };
        (0.0, label)
    }
}

/// Counts stream URLs discoverable in pasted M3U/PLS playlist text prior to import.
pub fn parse_m3u_pls_preview_count(raw: &str) -> usize {
    raw.lines()
        .filter(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                return false;
            }
            if let Some((_, val)) = trimmed.split_once('=') {
                let low = trimmed.to_ascii_lowercase();
                return low.starts_with("file")
                    && (val.contains("http://") || val.contains("https://"));
            }
            trimmed.starts_with("http://") || trimmed.starts_with("https://")
        })
        .count()
}

#[derive(Clone, IntoElement)]
pub struct RadioPodcastPageView {
    pub model: RadioPodcastPageModel,
    pub actions: RadioPodcastActions,
}

impl RadioPodcastPageView {
    pub fn new(model: RadioPodcastPageModel, actions: RadioPodcastActions) -> Self {
        Self { model, actions }
    }
}

impl RenderOnce for RadioPodcastPageView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = HubPalette::resolve(cx);
        podcast_page::page(&self.model,&self.actions,window,cx,&pal)
    }
}

fn render_radio_workspace(
    model: &RadioPodcastPageModel,
    actions: &RadioPodcastActions,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
    width: f32,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let f_sname = make_focus_handle("rp-st-name", window, cx);
    let f_surl = make_focus_handle("rp-st-url", window, cx);
    let f_m3u = make_focus_handle("rp-m3u", window, cx);
    let f_dir = make_focus_handle("rp-dir-q", window, cx);

    let b_sn = actions.clone();
    let b_su = actions.clone();
    let b_http = actions.clone();
    let b_add = actions.clone();
    let b_m3u = actions.clone();
    let b_imp = actions.clone();
    let b_dq = actions.clone();
    let b_dsub = actions.clone();
    let b_dsearch = actions.clone();
    let narrow = width <= 680.;
    let medium = width <= 880.;

    let badge_title = |icon_el: AnyElement, title: &'static str, subtitle: Option<&'static str>| {
        div()
            .flex()
            .flex_row()
            .items_start()
            .gap(px(10.0))
            .child(
                div()
                    .size(px(32.0))
                    .rounded(px(8.0))
                    .bg(pal.primary.opacity(0.12))
                    .border_1()
                    .border_color(pal.primary.opacity(0.2))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon_el),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .text_size(px(14.5))
                    .font_weight(FontWeight::BOLD)
                    .text_color(pal.fg)
                    .child(title)
                    .when_some(subtitle, |v, sub| {
                        v.child(
                            div()
                                .font_weight(FontWeight::NORMAL)
                                .text_size(px(12.))
                                .text_color(pal.fg_muted)
                                .child(sub),
                        )
                    }),
            )
    };
    let next_http = !model.allow_insecure_http;
    let tools_col = div()
        .when(medium && !narrow, |v| v.grid().grid_cols(2))
        .when(!medium || narrow, |v| v.flex().flex_col())
        .gap(px(14.0))
        .when(medium, |v| v.w_full())
        .when(!medium, |v| v.w(px(340.0)))
        .flex_shrink_0()
        .child(
            podcast_page::card(pal)
                .flex()
                .flex_col()
                .gap(px(12.))
                .p(px(18.))
                .child(badge_title(
                    ThemeIcon::new(ThemeIconSlot::LibraryAdd)
                        .size(px(14.0))
                        .color(pal.primary)
                        .into_any_element(),
                    l(locale, "添加电台", "Add Station"),
                    None,
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(pal.fg_muted)
                                .child(l(locale, "电台名称", "Station Name")),
                        )
                        .child(
                            BohrInput::new("rp-name-in", model.station_name_input.clone())
                                .max_length(120)
                                .placeholder(l(locale, "例如：BBC Radio 1", "e.g. BBC Radio 1"))
                                .track_focus(f_sname)
                                .on_change(move |v, win, _| {
                                    b_sn.emit(&RadioPodcastAction::UpdateStationName(v));
                                    win.refresh();
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(pal.fg_muted)
                                .child(l(locale, "流地址", "Stream URL")),
                        )
                        .child(
                            BohrInput::new("rp-url-in", model.station_url_input.clone())
                                .max_length(2048)
                                .placeholder(l(locale, "https:// 或 http://", "https:// or http://"))
                                .track_focus(f_surl)
                                .on_change(move |v, win, _| {
                                    b_su.emit(&RadioPodcastAction::UpdateStationUrl(v));
                                    win.refresh();
                                }),
                        ),
                )
                .child(
                    div()
                        .on_children_prepainted(|b, _, cx| {
                            twilight_ui::audit::record("rp-allow-http".into(), b, cx)
                        })
                        .child(
                            div()
                                .id("rp-allow-http")
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .cursor_pointer()
                                .on_click(move |_, _, _| {
                                    b_http.emit(&RadioPodcastAction::ToggleAllowHttp(next_http));
                                })
                                .child(
                                    div()
                                        .size(px(15.0))
                                        .rounded(px(4.0))
                                        .bg(if model.allow_insecure_http {
                                            pal.primary
                                        } else {
                                            Hsla::transparent_black()
                                        })
                                        .border_1()
                                        .border_color(if model.allow_insecure_http {
                                            pal.primary
                                        } else {
                                            rgba(0xffffff38).into()
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(10.0))
                                        .text_color(rgb(0xffffff))
                                        .when(model.allow_insecure_http, |this| this.child("✓")),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(pal.fg_muted)
                                        .child(l(locale, "允许 HTTP 流地址", "Allow HTTP stream URLs")),
                                ),
                        ),
                )
                .child(
                    BohrButton::new("rp-add-station", l(locale, "添加到我的电台", "Add to My Radio"))
                        .variant(BohrButtonVariant::Primary)
                        .disabled(model.form_busy)
                        .on_click(move |_, _, _| b_add.emit(&RadioPodcastAction::AddStation)),
                ),
        )
        .child(
            podcast_page::card(pal)
                .flex()
                .flex_col()
                .gap(px(12.))
                .p(px(18.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(badge_title(
                            ui_svg_icon(ui_svgs::UPLOAD, px(14.0), pal.primary),
                            l(locale, "导入播放列表", "Import Playlist"),
                            Some(l(
                                locale,
                                "粘贴 M3U 或 PLS 内容，批量导入电台。",
                                "Paste M3U or PLS content to batch import stations.",
                            )),
                        )),
                )
                .child(
                    BohrInput::new("rp-m3u-in", model.m3u_pls_input.clone())
                        .multiline(4)
                        .placeholder("#EXTM3U\n#EXTINF:-1,Station\nhttps://example/stream")
                        .track_focus(f_m3u)
                        .on_change(move |v, win, _| {
                            b_m3u.emit(&RadioPodcastAction::UpdatePlaylistImport(v));
                            win.refresh();
                        }),
                )
                .child(
                    BohrButton::new("rp-import-m3u", l(locale, "导入列表", "Import Playlist"))
                        .variant(BohrButtonVariant::Secondary)
                        .disabled(model.form_busy || model.m3u_pls_input.trim().is_empty())
                        .on_click(move |_, _, _| b_imp.emit(&RadioPodcastAction::ImportM3uOrPls)),
                ),
        )
        .child(
            podcast_page::card(pal)
                .flex()
                .flex_col()
                .gap(px(12.))
                .p(px(18.))
                .when(medium && !narrow, |v| v.col_span(2))
                .child(badge_title(
                    ThemeIcon::new(ThemeIconSlot::LibrarySearch)
                        .size(px(14.0))
                        .color(pal.primary)
                        .into_any_element(),
                    l(locale, "发现电台", "Discover Radio"),
                    None,
                ))
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(
                            BohrInput::new("rp-dir-in", model.directory_query.clone())
                                .max_length(120)
                                .placeholder(l(locale, "jazz / 中文 / BBC", "jazz / lo-fi / BBC"))
                                .track_focus(f_dir)
                                .on_change(move |v, win, _| {
                                    b_dq.emit(&RadioPodcastAction::UpdateDirectoryQuery(v));
                                    win.refresh();
                                })
                                .on_submit(move |_, _, _| {
                                    b_dsub.emit(&RadioPodcastAction::SearchDirectory);
                                })
                                .flex_1(),
                        )
                        .child(
                            BohrButton::new(
                                "rp-dir-search",
                                if model.directory_busy {
                                    l(locale, "搜索中…", "Searching…")
                                } else {
                                    l(locale, "搜索", "Search")
                                },
                            )
                            .variant(BohrButtonVariant::Primary)
                            .disabled(
                                model.directory_busy || model.directory_query.trim().is_empty(),
                            )
                            .on_click(move |_, _, _| {
                                b_dsearch.emit(&RadioPodcastAction::SearchDirectory)
                            }),
                        ),
                )
                .children(model.directory_results.iter().enumerate().map(|(i, row)| {
                    let uuid = row.station_uuid.clone();
                    let bus = actions.clone();
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .p(px(8.0))
                        .rounded(pal.radius_sm)
                        .bg(pal.subtle_bg)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(pal.fg)
                                        .text_ellipsis()
                                        .child(row.name.clone()),
                                )
                                .child(div().text_size(px(11.0)).text_color(pal.fg_muted).child({
                                    let mut parts = Vec::new();
                                    if let Some(v) = &row.country_code {
                                        parts.push(v.clone());
                                    }
                                    if let Some(v) = row.bitrate_kbps {
                                        parts.push(format!("{v} kbps"));
                                    }
                                    if let Some(v) = &row.codec {
                                        parts.push(v.clone());
                                    }
                                    parts.extend(row.tags.iter().take(3).cloned());
                                    parts.join(" · ")
                                })),
                        )
                        .child(
                            BohrButton::new(
                                format!("rp-dir-add-{i}"),
                                l(locale, "收藏", "Save"),
                            )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Soft)
                                .disabled(model.form_busy)
                                .on_click(move |_, _, _| {
                                    bus.emit(&RadioPodcastAction::AddDirectoryStation(
                                        uuid.clone(),
                                    ));
                                }),
                        )
                })),
        );

    let stations_col = podcast_page::card(pal)
        .flex()
        .flex_col()
        .gap(px(12.))
        .p(px(18.))
        .flex_1()
        .min_w_0()
        .when(medium, |v| v.w_full())
        .min_h(px(470.0))
        .p(px(if narrow { 18. } else { 30. }))
        .gap(px(14.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.primary)
                                .child("MY LIBRARY"),
                        )
                        .child(
                            div()
                                .text_size(px(20.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(l(locale, "我的电台", "My Radio")),
                        ),
                )
                .child(hub_badge(
                    if locale.is_en() {
                        format!("{} stations", model.stations.len())
                    } else {
                        format!("{} 个电台", model.stations.len())
                    },
                    HubBadgeTone::Accent,
                    pal,
                )),
        )
        .child(if model.stations.is_empty() {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(
                    div()
                        .w(px(40.0))
                        .h(px(40.0))
                        .rounded(px(12.0))
                        .bg(pal.primary_soft)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            ThemeIcon::new(ThemeIconSlot::NavigationRadio)
                                .size(px(18.0))
                                .color(pal.primary),
                        ),
                )
                .child(
                    div()
                        .text_size(px(15.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(pal.fg)
                        .child(l(locale, "还没有收藏的电台", "No Saved Radio Stations")),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(pal.fg_muted)
                        .child(l(
                            locale,
                            "添加或导入电台。",
                            "Add a station URL or import a playlist.",
                        )),
                )
                .into_any_element()
        } else {
            div()
                .grid()
                .grid_cols(if narrow {
                    1
                } else {
                    (((if medium { width } else { width - 374. }) - 60. + 12.) / 230.)
                        .floor()
                        .max(1.) as u16
                })
                .gap(px(12.0))
                .children(model.stations.iter().enumerate().map(|(i, st)| {
                    div().border_1().bg(pal.card_bg.opacity(0.82))
                        .flex()
                        .flex_col()
                        .min_h(px(144.))
                        .gap(px(16.))
                        .p(px(15.))
                        .rounded(px(15.))
                        .justify_between()
                        .border_color(pal.card_border)
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap(px(10.))
                                .child(
                                    div()
                                        .size(px(30.))
                                        .flex_shrink_0()
                                        .rounded(px(9.))
                                        .bg(pal.primary_soft)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            ThemeIcon::new(ThemeIconSlot::NavigationRadio)
                                                .size(px(15.))
                                                .color(pal.primary),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .items_start()
                                        .gap(px(4.))
                                        .child(
                                            div()
                                                .text_size(px(14.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(pal.fg)
                                                .text_ellipsis()
                                                .child(st.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .w_full()
                                                .text_size(px(11.))
                                                .text_color(pal.fg_muted)
                                                .text_ellipsis()
                                                .child(st.homepage.clone().unwrap_or_else(|| {
                                                    if st.tags.is_empty() {
                                                        l(locale, "网络电台", "Internet Radio").into()
                                                    } else {
                                                        st.tags
                                                            .iter()
                                                            .take(3)
                                                            .cloned()
                                                            .collect::<Vec<_>>()
                                                            .join(", ")
                                                    }
                                                })),
                                        )
                                        .when(st.allow_insecure_http, |v| {
                                            v.child(div().mt(px(3.)).rounded(px(99.)).px(px(7.)).py(px(2.))
                                                .bg(Hsla::from(rgb(0xf59e0b)).opacity(0.15)).text_color(rgb(0xb45309))
                                                .text_size(px(11.)).line_height(px(16.)).font_weight(FontWeight::SEMIBOLD).child("HTTP"))
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_start()
                                .gap(px(8.0))
                                .child(podcast_page::button(
                                    format!("rp-play-st-{i}"),
                                    l(locale, "播放", "Play"),
                                    Some(ThemeIconSlot::PlaybackPlay),
                                    true,
                                    34.,
                                    false,
                                    RadioPodcastAction::PlayStation(st.id.clone()),
                                    actions,
                                    pal,
                                ))
                                .child(podcast_page::button(
                                    format!("rp-del-st-{i}"),
                                    l(locale, "删除", "Delete"),
                                    None,
                                    false,
                                    34.,
                                    model.form_busy,
                                    RadioPodcastAction::RemoveStation(st.id.clone()),
                                    actions,
                                    pal,
                                )),
                        )
                }))
                .into_any_element()
        });

    div()
        .flex()
        .when(medium, |v| v.flex_col())
        .items_start()
        .gap(px(if narrow { 18. } else { 34. }))
        .child(tools_col)
        .child(stations_col)
        .into_any_element()
}
#[path="podcast_page.rs"]
mod podcast_page;

// ============================================================================
// 4. NetworkSourcesPageView (8 Protocols + Browser + Bookmarks + Cache)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum NetworkProtocolKind {
    #[default]
    WebDav,
    Ftp,
    Ftps,
    Sftp,
    Scp,
    Smb,
    Nfs,
    Dlna,
}

impl NetworkProtocolKind {
    pub const fn all() -> [Self; 8] {
        [
            Self::WebDav,
            Self::Ftp,
            Self::Ftps,
            Self::Sftp,
            Self::Scp,
            Self::Smb,
            Self::Dlna,
            Self::Nfs,
        ]
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::WebDav => "WebDAV",
            Self::Ftp => "FTP",
            Self::Ftps => "FTPS",
            Self::Sftp => "SFTP",
            Self::Scp => "SCP",
            Self::Smb => "SMB",
            Self::Nfs => "NFS",
            Self::Dlna => "DLNA",
        }
    }

    /// Picker wording explains transport and platform limits without changing protocol identifiers.
    pub const fn choice_label(self) -> &'static str {
        self.choice_label_for(UiLocale::ZhCn)
    }

    pub const fn choice_label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Ftps, UiLocale::EnUs) => "FTPS (Explicit TLS)",
            (Self::Ftps, UiLocale::ZhCn) => "FTPS（显式 TLS）",
            (Self::Scp, UiLocale::EnUs) => "SCP (over SFTP)",
            (Self::Scp, UiLocale::ZhCn) => "SCP（SFTP 传输）",
            (Self::Smb, UiLocale::EnUs) => "SMB (OS Mount)",
            (Self::Smb, UiLocale::ZhCn) => "SMB（系统挂载）",
            (Self::Nfs, UiLocale::EnUs) => "NFS (Linux, root required)",
            (Self::Nfs, UiLocale::ZhCn) => "NFS（Linux，需 root）",
            (Self::Dlna, UiLocale::EnUs) => "DLNA (Media Server Browse)",
            (Self::Dlna, UiLocale::ZhCn) => "DLNA（媒体服务器浏览）",
            _ => self.label(),
        }
    }

    pub const fn default_port(self) -> u16 {
        match self {
            Self::WebDav => 80,
            Self::Ftp | Self::Ftps => 21,
            Self::Sftp | Self::Scp => 22,
            Self::Smb => 445,
            Self::Nfs => 2049,
            Self::Dlna => 1900,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum NetworkAuthKind {
    #[default]
    Anonymous,
    Password,
    PrivateKey,
}

impl NetworkAuthKind {
    pub const fn all() -> [Self; 3] {
        [Self::Anonymous, Self::Password, Self::PrivateKey]
    }

    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Anonymous, UiLocale::EnUs) => "Anonymous",
            (Self::Anonymous, UiLocale::ZhCn) => "匿名连接",
            (Self::Password, UiLocale::EnUs) => "Username + Password",
            (Self::Password, UiLocale::ZhCn) => "用户名 + 密码",
            (Self::PrivateKey, UiLocale::EnUs) => "SSH Private Key",
            (Self::PrivateKey, UiLocale::ZhCn) => "SSH 私钥",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum NetworkViewMode {
    #[default]
    Profiles,
    Library,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum NetworkEntryKind {
    Directory,
    Audio,
    #[default]
    File,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkProfileItem {
    pub id: String,
    pub name: String,
    pub protocol: NetworkProtocolKind,
    pub host: String,
    pub port: Option<u16>,
    pub root_path: String,
    pub credential_kind: NetworkAuthKind,
    pub bookmarks: Vec<String>,
    pub connected: bool,
    pub latency_ms: Option<u32>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkDirEntryItem {
    pub id: String,
    pub profile_id: String,
    pub profile_name: String,
    pub name: String,
    pub path: String,
    pub kind: NetworkEntryKind,
    pub size_bytes: u64,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub duration_sec: Option<f64>,
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NetworkCacheStatus {
    pub total_bytes: u64,
    pub entry_count: usize,
    pub max_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkProfileForm {
    pub show_create_form: bool,
    pub name: String,
    pub protocol: NetworkProtocolKind,
    pub host: String,
    pub port_input: String,
    pub root_path: String,
    pub auth_kind: NetworkAuthKind,
    pub username: String,
    #[serde(skip)]
    pub password: String,
    pub key_path: String,
    #[serde(skip)]
    pub passphrase: String,
}

impl Default for NetworkProfileForm {
    fn default() -> Self {
        Self {
            show_create_form: false,
            name: String::new(),
            protocol: NetworkProtocolKind::WebDav,
            host: String::new(),
            port_input: String::new(),
            root_path: "/".to_string(),
            auth_kind: NetworkAuthKind::Anonymous,
            username: String::new(),
            password: String::new(),
            key_path: String::new(),
            passphrase: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NetworkSourcesPageModel {
    #[serde(default)] pub confirmation: Option<NetworkConfirmation>,
    pub view_mode: NetworkViewMode,
    pub profiles: Vec<NetworkProfileItem>,
    pub browsing_profile_id: Option<String>,
    pub current_path: String,
    pub entries: Vec<NetworkDirEntryItem>,
    pub total_entries: usize,
    pub has_more_entries: bool,
    pub library_query: String,
    #[serde(default)]
    pub library_has_more: bool,
    #[serde(default)]
    pub library_total: usize,
    pub library_entries: Vec<NetworkDirEntryItem>,
    pub cache_status: NetworkCacheStatus,
    pub form: NetworkProfileForm,
    pub loading: bool,
    pub browsing_busy: bool,
    pub scanning_busy: bool,
    pub enriching_busy: bool,
    pub error: Option<String>,
    pub notice: Option<String>,
}

#[derive(Debug,Clone,PartialEq,Eq,Serialize,Deserialize)]
#[serde(tag="kind",rename_all="camelCase")]
pub enum NetworkConfirmation {
    DeleteProfile { id:String, name:String },
    ClearCache,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkSourcesAction {
    ConfirmPending,
    CancelPending,
    SwitchView(NetworkViewMode),
    ToggleCreateForm,
    SelectProtocol(NetworkProtocolKind),
    SelectAuthKind(NetworkAuthKind),
    UpdateFormField { field: &'static str, value: String },
    RefreshProfiles,
    SaveProfile,
    TestProfile(String),
    DeleteProfile(String),
    EnterBrowse(String),
    LeaveBrowse,
    NavigatePath(String),
    LoadMoreEntries,
    ToggleBookmark(String),
    RemoveBookmark(String),
    PlayEntry(String),
    EnqueueEntry(String),
    PlayAllDirectory,
    ImportDirectoryToLibrary,
    UpdateLibraryQuery(String),
    LoadMoreLibrary,
    EnrichLibraryMetadata,
    RemoveLibraryEntry(String),
    ClearCache,
}

pub type NetworkSourcesActions = ActionBus<NetworkSourcesAction>;

/// Splits a remote POSIX path into clickable `(label, full_path)` breadcrumb segments.
pub fn normalize_breadcrumbs(path: &str) -> Vec<(String, String)> {
    let mut crumbs = vec![("/".to_string(), "/".to_string())];
    let mut acc = String::new();
    for seg in path.split('/').filter(|s| !s.is_empty() && *s != ".") {
        acc.push('/');
        acc.push_str(seg);
        crumbs.push((seg.to_string(), acc.clone()));
    }
    crumbs
}

/// Computes bounded `[0.0..=1.0]` cache storage utilization ratio.
pub fn network_cache_utilization(status: &NetworkCacheStatus) -> f32 {
    if status.max_bytes == 0 {
        return 0.0;
    }
    (status.total_bytes as f64 / status.max_bytes as f64).clamp(0.0, 1.0) as f32
}

#[derive(Clone, IntoElement)]
pub struct NetworkSourcesPageView {
    pub model: NetworkSourcesPageModel,
    pub actions: NetworkSourcesActions,
    pub caption_padding: f32,
}

impl NetworkSourcesPageView {
    pub fn new(model: NetworkSourcesPageModel, actions: NetworkSourcesActions) -> Self {
        Self { model, actions, caption_padding: 52. }
    }
}

impl RenderOnce for NetworkSourcesPageView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        network_view::render(self, window, cx)
    }
}

fn network_confirmation(ask:NetworkConfirmation,actions:NetworkSourcesActions,locale:UiLocale,window:&mut Window,cx:&mut App,pal:&HubPalette)->impl IntoElement{
    let (title,message,accept)=match ask{
        NetworkConfirmation::DeleteProfile{name,..}=>(
            if locale.is_en(){format!("Delete \"{name}\"?")}else{format!("删除「{name}」？")},
            l(locale,"将移除此网络源的配置、凭据及已入库索引。不会删除远程文件。","Removes this network source profile, credentials, and library index. Remote files are untouched."),
            l(locale,"删除网络源","Delete Source"),
        ),
        NetworkConfirmation::ClearCache=>(
            l(locale,"清空网络源下载缓存？","Clear network download cache?").into(),
            l(locale,"已入库条目不受影响，下次播放会重新下载。当前播放和已预载的文件将保留。","Indexed library items are preserved and will re-download on next play. Active and preloaded files remain."),
            l(locale,"清空缓存","Clear Cache"),
        ),
    };
    let cancel=make_focus_handle("net-confirm-cancel",window,cx);
    let commit=make_focus_handle("net-confirm-commit",window,cx);
    if !cancel.is_focused(window) && !commit.is_focused(window){cancel.focus(window,cx);}
    let key_cancel=cancel.clone();let key_commit=commit.clone();let esc=actions.clone();let no=actions.clone();
    div().id("net-confirm-backdrop").absolute().inset_0().occlude().flex().items_center().justify_center().bg(rgba(0x080b1080))
        .capture_key_down(move|e,w,cx|match e.keystroke.key.as_str(){
            "escape"=>{w.prevent_default();cx.stop_propagation();esc.emit(&NetworkSourcesAction::CancelPending)},
            "tab"=>{w.prevent_default();cx.stop_propagation();if key_cancel.is_focused(w){key_commit.focus(w,cx)}else{key_cancel.focus(w,cx)}},
            _=>{}
        })
        .child(div().w(px(424.)).max_w_full().p(px(24.)).flex().flex_col().gap(px(14.)).rounded(px(18.)).border_1().border_color(pal.card_border).bg(pal.card_bg)
            .child(div().text_size(px(20.)).font_weight(FontWeight::BOLD).text_color(pal.fg).child(title))
            .child(div().text_size(px(14.)).line_height(px(22.)).text_color(pal.fg_muted).child(message))
            .child(div().mt(px(6.)).flex().justify_end().gap(px(8.))
                .child(BohrButton::new("net-confirm-cancel",l(locale,"取消","Cancel")).track_focus(cancel).on_click(move|_,_,_|no.emit(&NetworkSourcesAction::CancelPending)))
                .child(BohrButton::new("net-confirm-commit",accept).track_focus(commit).variant(BohrButtonVariant::DangerSolid).on_click(move|_,_,_|actions.emit(&NetworkSourcesAction::ConfirmPending)))))
}

// ============================================================================
// 5. ZonesPageView (Bridge/Cast + PI Telemetry + SyncGroups + LAN Remote)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ZoneKind {
    #[default]
    Local,
    Bridge,
    DlnaCast,
    Chromecast,
}

impl ZoneKind {
    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Local, UiLocale::EnUs) => "Local Output",
            (Self::Local, UiLocale::ZhCn) => "本机输出",
            (Self::Bridge, _) => "Audio Bridge",
            (Self::DlnaCast, UiLocale::EnUs) => "DLNA Cast",
            (Self::DlnaCast, UiLocale::ZhCn) => "DLNA 投送",
            (Self::Chromecast, _) => "Chromecast",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SyncPhaseKind {
    #[default]
    Idle,
    Preparing,
    Armed,
    Playing,
    Rebuffering,
    Completed,
    Failed,
}

impl SyncPhaseKind {
    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Idle, UiLocale::EnUs) => "Paused",
            (Self::Idle, UiLocale::ZhCn) => "已暂停",
            (Self::Preparing, UiLocale::EnUs) => "Pre-buffering",
            (Self::Preparing, UiLocale::ZhCn) => "共同预缓冲",
            (Self::Armed, UiLocale::EnUs) => "Scheduled",
            (Self::Armed, UiLocale::ZhCn) => "已调度起播",
            (Self::Playing, UiLocale::EnUs) => "Sync Playing",
            (Self::Playing, UiLocale::ZhCn) => "同步播放中",
            (Self::Rebuffering, UiLocale::EnUs) => "Rebuffering",
            (Self::Rebuffering, UiLocale::ZhCn) => "共同重缓冲",
            (Self::Completed, UiLocale::EnUs) => "Queue Ended",
            (Self::Completed, UiLocale::ZhCn) => "队列已结束",
            (Self::Failed, UiLocale::EnUs) => "Recovery Needed",
            (Self::Failed, UiLocale::ZhCn) => "需要恢复",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneOutputTelemetry {
    pub clock_offset_ms: Option<f64>,
    pub rtt_ms: Option<f64>,
    pub drift_ppm: Option<f64>,
    pub pi_rate_correction_ppm: f64,
    pub buffer_fill_ms: f64,
    pub dsp_delay_ms: f64,
    pub wire_format: String,
    pub sample_rate_hz: u32,
    pub channels: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneDeviceCard {
    pub id: String,
    pub name: String,
    pub kind: ZoneKind,
    pub selected: bool,
    pub connected: bool,
    pub playing: bool,
    #[serde(default)] pub transport_error: Option<String>,
    /// Live transport position and duration; absent when the device does not publish them.
    #[serde(default)]
    pub transport_clock: Option<(f64, f64)>,
    pub group_id: Option<String>,
    pub track_title: Option<String>,
    pub track_artist: Option<String>,
    pub cover_url: Option<String>,
    pub volume: f32,
    pub volume_trim_db: f32,
    pub peer_name: Option<String>,
    pub telemetry: Option<ZoneOutputTelemetry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncGroupMemberModel {
    pub zone_id: String,
    pub name: String,
    pub output_label: String,
    pub connected: bool,
    #[serde(default)]
    pub adaptive_supported: bool,
    pub volume_trim: f32,
    pub downstream_delay_ms: f64,
    pub dsp_delay_ms: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncGroupCard {
    pub id: String,
    pub name: String,
    pub revision: u64,
    pub phase: SyncPhaseKind,
    #[serde(default)]pub mix_state:String, #[serde(default)]pub mix_reason:String,
    pub skew_ms: Option<f64>,
    pub range_ms: Option<f64>,
    pub tolerance_ms: f64,
    pub playing: bool,
    #[serde(default)]pub transport_clock:Option<(f64,f64)>,
    pub volume: f32,
    pub track_title: Option<String>,
    pub track_artist: Option<String>,
    #[serde(default)]pub cover_url:Option<String>,
    #[serde(default)]pub format_line:Option<String>,
    pub automix_enabled: bool,
    pub members: Vec<SyncGroupMemberModel>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemotePairingRequestItem {
    pub id: String,
    pub device_name: String,
    pub address: String,
    pub verification_code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteTrustedDeviceItem {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RemoteControlStatusModel {
    pub enabled: bool,
    pub running: bool,
    pub server_name: String,
    pub port: Option<u16>,
    pub pin: Option<String>,
    pub discovery_status: String,
    pub paired: bool,
    pub client_count: usize,
    pub urls: Vec<String>,
    pub qr_data_uri: Option<String>,
    pub pairing_requests: Vec<RemotePairingRequestItem>,
    pub trusted_devices: Vec<RemoteTrustedDeviceItem>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneBridgeHostSettings {
    pub supported: bool,
    pub hosting: bool,
    pub receiving: bool,
    pub wire_format: String,
    pub sample_rate_hz: u32,
    pub channels: u8,
    pub invitation_uri: Option<String>,
    pub invitation_revealed: bool,
}

impl Default for ZoneBridgeHostSettings {
    fn default() -> Self {
        Self {
            supported: true,
            hosting: false,
            receiving: false,
            wire_format: "float32-le".to_string(),
            sample_rate_hz: 48_000,
            channels: 2,
            invitation_uri: None,
            invitation_revealed: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncGroupComposerState {
    pub open: bool,
    pub name_input: String,
    pub selected_member_ids: BTreeSet<String>,
    pub tolerance_ms: f64,
}

impl Default for SyncGroupComposerState {
    fn default() -> Self {
        Self {
            open: false,
            name_input: "客厅同步组".to_string(),
            selected_member_ids: BTreeSet::new(),
            tolerance_ms: 8.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ZonesPageModel {
    pub ready: bool,
    pub selected_zone_id: Option<String>,
    pub selected_group_id: Option<String>,
    pub zones: Vec<ZoneDeviceCard>,
    pub sync_groups: Vec<SyncGroupCard>,
    pub bridge_connect_input: String,
    pub bridge_host: ZoneBridgeHostSettings,
    pub composer: SyncGroupComposerState,
    pub remote: RemoteControlStatusModel,
    pub busy: bool,
    pub error: Option<String>,
    #[serde(default)]
    pub zone_details: BTreeMap<String, ZoneDetailModel>,
    #[serde(default)]
    pub group_details: BTreeMap<String, SyncGroupDetailModel>,
    #[serde(default)]
    pub bridge_main_output: String,
    #[serde(default)]
    pub bridge_paired_peer: Option<String>,
    #[serde(default)]
    pub cast_devices: Vec<CastDeviceModel>,
    #[serde(default)]
    pub cast_scanning: bool,
    #[serde(default)]
    pub active_cast_usn: Option<String>,
    #[serde(default)]
    pub active_dialog: Option<ZoneDialogState>,
    #[serde(default)]
    pub notice: Option<String>,
    #[serde(default)]
    pub queue_search_input: String,
    #[serde(default)]
    pub queue_loader_target: Option<String>,
    #[serde(default)]
    pub queue_loading: bool,
    #[serde(default)]
    pub selected_signal_node_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ZonesAction {
    SelectZone(String),
    SelectGroup(String),
    ToggleZonePlayPause(String),
    ZonePrevious(String),
    ZoneNext(String),
    SeekZone { zone_id:String, position:f64 },
    SetZoneVolume { zone_id: String, volume: f32 },
    SetZoneVolumeTrim { zone_id: String, trim: f32 },
    ToggleGroupPlayPause(String),
    GroupPrevious(String),
    GroupNext(String),
    SeekGroup{group_id:String,position:f64},
    SetGroupVolume { group_id: String, volume: f32 },
    ToggleGroupAutoMix(String),
    SetGroupAutoMixMode { group_id: String, mode: String },
    InspectGroupMember { group_id: String, member_id: String },
    DissolveGroup(String),
    OpenComposer,
    CloseComposer,
    UpdateComposerName(String),
    ToggleComposerMember(String),
    SubmitComposeGroup,
    UpdateBridgeConnectUri(String),
    ConnectBridge,
    ToggleBridgeHost(bool),
    SetBridgeFormat(String),
    SetBridgeRate(u32),
    SetBridgeChannels(u8),
    SelectMainOutput(bool),
    ToggleRevealInvitation,
    CopyInvitation,
    ToggleRemoteEnabled(bool),
    RotateRemotePin,
    RefreshRemoteStatus,
    DecidePairing { request_id: String, allow: bool },
    RevokeRemoteDevice(String),
    CopyRemoteUrl(String),
    ScanCastDevices,
    CastToDevice(String),
    CastToOccurrence {usn:String, occurrence:String},
    DisconnectCast,
    CreateZone,
    RemoveZone(String),
    SelectSignalPathNode(String),
    UpdateQueueSearch(String),
    OpenQueueLoader(String),
    CloseQueueLoader,
    LoadZoneQueue { zone_id: String, query: String },
    LoadGroupQueue { group_id: String, query: String },
    ApplyZoneDspScene { zone_id: String, scene_id: Option<String> },
    UpdateZoneDsp {
        zone_id: String,
        dsp_enabled: Option<bool>,
        direct_mode: Option<bool>,
        eq_enabled: Option<bool>,
        eq_preamp_db: Option<f32>,
        loudnorm_enabled: Option<bool>,
        crossfeed_enabled: Option<bool>,
        limiter_enabled: Option<bool>,
    },
    OpenZoneDialog(ZoneDialogOpen),
    CloseZoneDialog,
    DialogUpdateName(String),
    DialogPickSuggestion(String),
    DialogUpdateInvitation(String),
    DialogSelectHandoffTarget(String),
    DialogToggleHandoffReplace(bool),
    DialogToggleHandoffResume(bool),
    DialogToggleComposerMember(String),
    DialogSetComposerDelay { zone_id: String, delay_ms: u16 },
    DialogSelectComposerSource(String),
    SubmitZoneDialog,
}

pub type ZonesActions = ActionBus<ZonesAction>;

/// Computed alignment meter summary (`skew_pct`, `tolerance_pct`, `aligned`) for SyncGroup UI.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SyncAlignmentMetrics {
    pub measured: bool,
    pub skew_ms: f64,
    pub scale_ms: f64,
    pub skew_percent: f64,
    pub tolerance_percent: f64,
    pub aligned: bool,
}

pub fn compute_sync_alignment_metrics(group: &SyncGroupCard) -> SyncAlignmentMetrics {
    let tol = group.tolerance_ms.max(1.0);
    let skew = group.skew_ms.unwrap_or(0.0).max(0.0);
    let scale = (tol * 2.5).max(skew * 1.25).max(16.0);
    let measured = group.skew_ms.is_some();
    SyncAlignmentMetrics {
        measured,
        skew_ms: skew,
        scale_ms: scale,
        skew_percent: ((skew / scale) * 100.0).clamp(0.0, 100.0),
        tolerance_percent: ((tol / scale) * 100.0).clamp(0.0, 100.0),
        aligned: measured && skew <= tol,
    }
}

/// Allowed sample rates per Bridge wire format (`float32-le`, `dop-int24-le`, `dsd-*`).
pub fn allowed_bridge_sample_rates(wire_format: &str) -> &'static [u32] {
    if wire_format.starts_with("dop") {
        &[
            176_400, 192_000, 352_800, 384_000, 705_600, 768_000, 1_411_200, 1_536_000,
        ]
    } else if wire_format.starts_with("dsd") {
        &[
            2_822_400, 3_072_000, 5_644_800, 6_144_800, 11_289_600, 12_288_000, 22_579_200,
            24_576_000,
        ]
    } else {
        &[
            44_100, 48_000, 88_200, 96_000, 176_400, 192_000, 352_800, 384_000, 705_600, 768_000,
        ]
    }
}

#[derive(Clone, IntoElement)]
pub struct ZonesPageView {
    pub model: ZonesPageModel,
    pub actions: ZonesActions,
    pub caption_padding: f32,
}

impl ZonesPageView {
    pub fn new(model: ZonesPageModel, actions: ZonesActions) -> Self {
        Self { model, actions, caption_padding: 52. }
    }
}

fn zone_audit(id: impl Into<String>, el: impl IntoElement) -> gpui::Div {
    let audit_id = id.into();
    div()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(audit_id.clone(), bounds, cx);
        })
        .child(el)
}

fn zone_pick_request(window:&mut Window,cx:&mut App)->std::rc::Rc<std::cell::RefCell<Option<String>>>{
    window.use_keyed_state(ElementId::Name("zones-queue-reveal-request".into()),cx,|_,_|std::rc::Rc::new(std::cell::RefCell::new(None::<String>))).read(cx).clone()
}

impl RenderOnce for ZonesPageView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if crate::echo::nova(window, cx) {
            return zones_nova::page(self, window, cx);
        }
        let pal = HubPalette::resolve(cx);
        let viewport = window.viewport_size().width.as_f32();
        let observed = window.use_keyed_state("zones-page-width", cx, |_, _| viewport);
        let inset = (viewport * 0.034).clamp(22., 48.);
        let available = (*observed.read(cx) - inset * 2.).clamp(200., 1320.);
        let columns = if available >= 1140. { 4. } else if available >= 820. { 3. } else if available >= 560. { 2. } else { 1. };
        let slot = (available - 18. * (columns - 1.)) / columns;
        let locale = ActiveLocaleState::current(cx);
        let b_comp = self.actions.clone();
        let b_new = self.actions.clone();
        let b_new2 = self.actions.clone();
        let ungrouped_count = self
            .model
            .zones
            .iter()
            .filter(|z| z.group_id.is_none())
            .count();
        let playing_count = self.model.zones.iter().filter(|z| z.playing).count()
            + self.model.sync_groups.iter().filter(|g| g.playing).count();
        let mut caption_parts = vec![if locale.is_en() {
            format!("{} zones", self.model.zones.len())
        } else {
            format!("{} 个声区", self.model.zones.len())
        }];
        if playing_count > 0 {
            caption_parts.push(if locale.is_en() {
                format!("{playing_count} playing")
            } else {
                format!("{playing_count} 处在播")
            });
        } else {
            caption_parts.push(l(locale, "暂无在播", "Nothing playing").to_string());
        }
        if !self.model.sync_groups.is_empty() {
            caption_parts.push(if locale.is_en() {
                format!("{} sync groups", self.model.sync_groups.len())
            } else {
                format!("{} 个同步组", self.model.sync_groups.len())
            });
        }
        let summary_caption = caption_parts.join(" · ");

        let remaining_slots = ZONE_MAX_LIMIT.saturating_sub(self.model.zones.len());
        let header = div()
            .flex()
            .flex_row()
            .items_end()
            .justify_between()
            .flex_wrap()
            .gap(px(16.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(pal.fg_muted)
                            .child(summary_caption),
                    )
                    .child(
                        div()
                            .text_size(px((viewport * 0.024).clamp(22., 30.)))
                            .line_height(gpui::relative(1.15))
                            .font_weight(FontWeight(650.))
                            .text_color(pal.fg)
                            .child(l(locale, "声区", "Zones")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(zone_audit(
                        "zone-compose",
                        BohrButton::new(
                            "zone-compose-btn",
                            l(locale, "建立同步组", "Create Sync Group"),
                        )
                            .size(BohrButtonSize::Pill).h(px(40.)).px(px(18.)).text_size(px(12.5))
                            .variant(BohrButtonVariant::Secondary)
                            .disabled(!self.model.ready || ungrouped_count < 2)
                            .on_click(move |_, _, _| {
                                b_comp.emit(&ZonesAction::OpenZoneDialog(
                                    ZoneDialogOpen::ComposeGroup,
                                ));
                            }),
                    ))
                    .child(zone_audit(
                        "zone-create-white",
                        div()
                            .id("zone-create-white-btn")
                            .px(px(18.0))
                            .h(px(40.0))
                            .rounded_full()
                            .bg(pal.fg)
                            .when(remaining_slots == 0, |d| d.opacity(0.42))
                            .hover(|s| s.opacity(0.86))
                            .cursor_pointer()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .on_click(move |_, _, _| {
                                if remaining_slots > 0 {
                                    b_new.emit(&ZonesAction::OpenZoneDialog(
                                        ZoneDialogOpen::Create,
                                    ));
                                }
                            })
                            .child(
                                ThemeIcon::new(ThemeIconSlot::LibraryAdd)
                                    .size(px(13.0))
                                    .color(pal.card_bg),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(pal.card_bg)
                                    .child(l(locale, "新建声区", "New Zone")),
                            ),
                    )),
            );

        let selected_group = self
            .model
            .selected_group_id
            .as_deref()
            .and_then(|gid| self.model.sync_groups.iter().find(|g| g.id == gid))
            .cloned();
        let selected_zone = if selected_group.is_some() {
            None
        } else {
            self.model
                .selected_zone_id
                .as_deref()
                .and_then(|sid| self.model.zones.iter().find(|z| z.id == sid))
                .or_else(|| self.model.zones.first())
                .cloned()
        };

        let mut zones_row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_stretch()
            .gap(px(18.0));

        // 2. Render ungrouped Zone window cards (`ZoneWindowCard`)
        for (i, z) in self
            .model
            .zones
            .iter()
            .enumerate()
            .filter(|(_, z)| z.group_id.is_none())
        {
            let is_sel = selected_zone.as_ref().is_some_and(|s| s.id == z.id);
            let hover = zone_visuals::card_motion(&z.id, is_sel, &pal, window, cx);
            let zid_sel = z.id.clone();
            let pick=zone_pick_request(window,cx);let pick_zone=z.id.clone();let b_pick=self.actions.clone();
            let offline=z.id!="local"&&!z.connected;let empty=z.track_title.is_none();
            let zid_prev = z.id.clone();
            let zid_pp = z.id.clone();
            let zid_seek=z.id.clone(); let b_seek=self.actions.clone();
            let playable=z.track_title.is_some() && (z.id=="local"||z.connected);
            let zid_next = z.id.clone();
            let zid_vol = z.id.clone();
            let zid_conn = z.id.clone();
            let b_sel = self.actions.clone();
            let b_prev = self.actions.clone();
            let b_pp = self.actions.clone();
            let b_next = self.actions.clone();
            let b_vol = self.actions.clone();
            let b_conn = self.actions.clone();
            let vol_pct = (z.volume * 100.0).round() as u32;
            let detail = self.model.zone_details.get(&z.id);
            let chain_line=if z.track_title.is_some(){detail.and_then(|d|d.signal_path.as_ref()).and_then(|p|p.nodes.iter().find(|n|n.id=="source")).map(|n|n.value.clone()).unwrap_or_else(||"—".into())}else{"—".into()};

            zones_row = zones_row.child(zone_audit(
                format!("zone-card-{i}"),
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "zone-card-{i}-{}",
                        z.id
                    ))))
                    .w(px(slot)).h_full()
                    .p(px(10.0))
                    .rounded(px(20.0))
                    .bg(pal.card_bg)
                    .border_1()
                    .border_color(hover.border)
                    .when(is_sel, |d| d.shadow(vec![gpui::BoxShadow { inset: false, color: pal.primary, offset: gpui::point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(1.) }]))
                    .on_hover({ let state = hover.hover.clone(); move |v,w,cx| { state.update(cx, |s,_| *s = *v); w.refresh(); } })
                    .flex()
                    .flex_col()
                    .cursor_pointer()
                    .on_click(move |_, _, _| b_sel.emit(&ZonesAction::SelectZone(zid_sel.clone())))
                    .child(
                        div()
                            .w_full()
                            .h(px((slot - 22.) * if columns == 1. { 9. / 16. } else { 3. / 4. }))
                            .relative()
                            .rounded(px(14.0))
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(pal.subtle_bg)
                            .when(!offline && !empty,|v|v.child(zone_visuals::Cover { id: z.id.clone(), source: z.cover_url.clone(), playing: z.playing, hovered: hover.hovered }))
                            .when(offline||empty,|v|v.flex_col().gap(px(8.)).px(px(14.)).child(ThemeIcon::new(ThemeIconSlot::NavigationZones).size(px(26.)).color(pal.fg_muted))
                                .when(offline,|c|c.child(div().text_center().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(z.peer_name.as_ref().map(|p|if locale.is_en(){format!("\"{p}\" is not responding")}else{format!("「{p}」没有响应")}).unwrap_or_else(||l(locale,"还没有声音出口","No audio output yet").into())))
                                    .child(div().text_center().text_size(px(11.5)).text_color(pal.fg_muted).child(if z.peer_name.is_some(){l(locale,"不会改用本机输出","Will not fall back to local speakers")}else{l(locale,"连接另一台电脑的输出桥后即可播放","Connect an output bridge on another PC to play")}))
                                    .child(zone_audit(format!("zone-card-connect-{i}"),BohrButton::new(format!("zone-card-conn-btn-{i}"),if z.peer_name.is_some(){l(locale,"重新连接","Reconnect")}else{l(locale,"连接输出桥","Connect Bridge")}).size(BohrButtonSize::Sm).variant(BohrButtonVariant::Secondary)
                                        .on_click(move|_,_,cx|{cx.stop_propagation();b_conn.emit(&ZonesAction::OpenZoneDialog(ZoneDialogOpen::Connect(zid_conn.clone())));}))))
                                .when(!offline&&empty,|c|c.child(zone_audit(format!("zone-card-music-{i}"),BohrButton::new(format!("zone-card-music-btn-{i}"),l(locale,"选择音乐","Choose Music")).size(BohrButtonSize::Sm).variant(BohrButtonVariant::Secondary)
                                    .on_click(move|_,w,cx|{cx.stop_propagation();*pick.borrow_mut()=Some(pick_zone.clone());b_pick.emit(&ZonesAction::SelectZone(pick_zone.clone()));b_pick.emit(&ZonesAction::OpenQueueLoader(pick_zone.clone()));w.refresh();}))))),
                    )
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(px(14.)).px(px(8.)).pt(px(14.)).pb(px(4.))
                    .child(div().flex().items_start().justify_between().gap(px(10.))
                        .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.))
                            .child(div().text_size(px(16.)).line_height(px(20.8)).font_weight(FontWeight(650.)).text_ellipsis().child(z.name.clone()))
                            .child(div().flex().items_center().gap(px(5.)).text_size(px(12.)).text_color(pal.fg_muted)
                                .child(ui_svg_icon(ui_svgs::MONITOR,px(13.),pal.fg_muted))
                                .child(div().min_w_0().text_ellipsis().child(z.peer_name.clone().map(|p|format!("{} · {p}",l(locale,"输出桥","Bridge"))).unwrap_or_else(||z.kind.label_for(locale).into())))))
                        .child(hub_badge(if z.transport_error.is_some(){l(locale,"需要处理","Action Needed")}else if offline{if z.peer_name.is_some(){l(locale,"输出桥离线","Bridge Offline")}else{l(locale,"待配对","Unpaired")}}else if empty{l(locale,"队列为空","Queue Empty")}else if z.playing{l(locale,"播放中","Playing")}else{l(locale,"已暂停","Paused")},
                            if z.transport_error.is_some()||(offline&&z.peer_name.is_some()){HubBadgeTone::Danger}else if z.playing{HubBadgeTone::Success}else{HubBadgeTone::Neutral},&pal)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(pal.fg)
                                    .text_ellipsis()
                                    .child(
                                        z.track_title
                                            .clone()
                                            .unwrap_or_else(|| l(locale, "尚未载入音乐", "No music loaded").into()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(16.8))
                                    .text_color(pal.fg_muted)
                                    .text_ellipsis()
                                    .child(
                                        z.track_artist
                                            .clone()
                                            .unwrap_or_else(||if z.kind==ZoneKind::Local{z.name.clone()}else{l(locale,"此声区有自己的队列，与其他声区互不影响","This zone has its own independent queue").into()}),
                                    ),
                            ),
                    )
                    .when_some(z.transport_error.clone(),|card,error|card.child(div().text_size(px(12.)).text_color(rgb(0xf09880)).child(error)))
                    .child({ let (pos,duration)=z.transport_clock.unwrap_or((0.,0.));
                        div()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(zone_audit(format!("zone-seek-{i}"),zone_visuals::Range::new(format!("zone-seek-sl-{i}"),pos,0.,duration.max(1.)).progress(z.playing)
                                    .step(0.1).disabled(!playable||duration<=0.)
                                    .on_change(move|value,committed,_,_|{if committed{b_seek.emit(&ZonesAction::SeekZone{zone_id:zid_seek.clone(),position:value});}})))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .justify_between()
                                        .text_size(px(10.5))
                                        .text_color(pal.fg_muted)
                                        .child(if pos > 0. {
                                            format_duration_mmss(pos)
                                        } else {
                                            "0:00".into()
                                        })
                                        .child(if duration>0.{format_duration_mmss(duration)}else{"--:--".into()}),
                                )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .child(zone_audit(
                                format!("zone-prev-{i}"),
                                div()
                                    .id(ElementId::Name(SharedString::from(format!(
                                        "zone-prev-btn-{i}"
                                    ))))
                                    .w(px(32.0))
                                    .h(px(32.0))
                                    .rounded_full()
                                    .hover(|s| s.bg(pal.hover_bg))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(!playable, |b|b.opacity(0.32)).when(playable, |b|b.cursor_pointer())
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();if !playable{return;}
                                        b_prev.emit(&ZonesAction::ZonePrevious(zid_prev.clone()));
                                    })
                                    .child(
                                        ThemeIcon::new(ThemeIconSlot::PlaybackPrevious)
                                            .size(px(14.0))
                                            .color(pal.fg_muted),
                                    ),
                            ))
                            .child(zone_audit(
                                format!("zone-pp-{i}"),
                                div()
                                    .id(ElementId::Name(SharedString::from(format!(
                                        "zone-pp-btn-{i}"
                                    ))))
                                    .w(px(40.0))
                                    .h(px(40.0))
                                    .rounded_full()
                                    .bg(pal.fg)
                                    .hover(|s| s.opacity(0.86))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(!playable, |b|b.opacity(0.32)).when(playable, |b|b.cursor_pointer())
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();if !playable{return;}
                                        b_pp.emit(&ZonesAction::ToggleZonePlayPause(
                                            zid_pp.clone(),
                                        ));
                                    })
                                    .child(
                                        ThemeIcon::new(if z.playing {
                                            ThemeIconSlot::PlaybackPause
                                        } else {
                                            ThemeIconSlot::PlaybackPlay
                                        })
                                        .size(px(15.0))
                                        .color(pal.card_bg),
                                    ),
                            ))
                            .child(zone_audit(
                                format!("zone-next-{i}"),
                                div()
                                    .id(ElementId::Name(SharedString::from(format!(
                                        "zone-next-btn-{i}"
                                    ))))
                                    .w(px(32.0))
                                    .h(px(32.0))
                                    .rounded_full()
                                    .hover(|s| s.bg(pal.hover_bg))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(!playable, |b|b.opacity(0.32)).when(playable, |b|b.cursor_pointer())
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();if !playable{return;}
                                        b_next.emit(&ZonesAction::ZoneNext(zid_next.clone()));
                                    })
                                    .child(
                                        ThemeIcon::new(ThemeIconSlot::PlaybackNext)
                                            .size(px(14.0))
                                            .color(pal.fg_muted),
                                    ),
                            ))
                            .child(
                                ThemeIcon::new(ThemeIconSlot::PlaybackVolume)
                                    .size(px(13.0))
                                    .color(pal.fg_muted),
                            )
                            .child(
                                div().flex_1().min_w(px(40.0)).child(zone_audit(
                                    format!("zone-vol-{i}"),
                                    zone_visuals::Range::new(
                                        format!("zone-vol-sl-{i}"),
                                        f64::from(z.volume) * 100.0,
                                        0.0,
                                        100.0,
                                    )
                                    .step(1.0)
                                    .on_change(move |v, _, _, _| {
                                        b_vol.emit(&ZonesAction::SetZoneVolume {
                                            zone_id: zid_vol.clone(),
                                            volume: (v / 100.0) as f32,
                                        });
                                    }),
                                )),
                            )
                            .child(
                                div()
                                    .w(px(22.0))
                                    .text_size(px(11.0))
                                    .text_color(pal.fg_muted)
                                    .child(format!("{vol_pct}")),
                            ),
                    )
                    .child(
                        div()
                            .pt(px(8.0))
                            .border_t_1()
                            .border_color(pal.card_border)
                            .text_size(px(10.5))
                            .text_color(pal.fg_muted)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(chain_line),
                    )),
            ).flex());
        }

        if remaining_slots > 0 {
            zones_row = zones_row.child(zone_audit(
                "zone-add-dashed-card",
                div()
                    .id("zone-add-dashed-btn")
                    .w(px(slot)).h_full()
                    .min_h(px(260.0))
                    .p(px(24.0))
                    .rounded(px(20.0))
                    .border_1()
                    .border_dashed()
                    .border_color(pal.card_border)
                    .hover(move |s| s.bg(pal.hover_bg))
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(10.0))
                    .on_click(move |_, _, _| {
                        b_new2.emit(&ZonesAction::OpenZoneDialog(ZoneDialogOpen::Create));
                    })
                    .child(
                        div()
                            .w(px(42.0))
                            .h(px(42.0))
                            .rounded_full()
                            .bg(pal.subtle_bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                ThemeIcon::new(ThemeIconSlot::LibraryAdd)
                                    .size(px(16.0))
                                    .color(pal.fg),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(14.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(pal.fg)
                            .child(l(locale, "新建声区", "New Zone")),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.fg_muted)
                            .child(if locale.is_en() {
                                format!(
                                    "{remaining_slots} more available; each zone connects to an output bridge"
                                )
                            } else {
                                format!(
                                    "还可新建 {remaining_slots} 个，每个声区连接一个输出桥"
                                )
                            }),
                    ),
            ).flex());
        }

        // 1. Render SyncGroup frames on the wall (`ZoneGroupFrame`)
        for (gi, grp) in self.model.sync_groups.iter().enumerate() {
            let is_sel = selected_group.as_ref().is_some_and(|g| g.id == grp.id);
            zones_row = zones_row.child(zone_group_card::render(
                locale,
                gi,
                grp,
                is_sel,
                &self.actions,
                &pal,
                (slot * grp.members.len() as f32 + 18. * grp.members.len().saturating_sub(1) as f32).min(available),
                window, cx,
            ));
        }

        // Detail section (either selected SyncGroup OR selected Zone)
        let selected_detail = if let Some(ref grp) = selected_group {
            Some(render_selected_group_detail(
                &self.model,
                grp,
                &self.actions,
                locale,
                window,
                cx,
                &pal,
            ))
        } else {
            selected_zone.as_ref().map(|z| {
                render_selected_zone_detail(
                    &self.model,
                    z,
                    &self.actions,
                    locale,
                    window,
                    cx,
                    &pal,
                )
            })
        };

        let bottom_grid = div()
            .grid()
            .grid_cols(if available < 820. { 1 } else { 2 })
            .gap(px(18.0))
            .child(render_bridge_host_card(
                &self.model,
                &self.actions,
                locale,
                window,
                cx,
                &pal,
            ))
            .child(render_remote_pairing_card(
                &self.model.remote,
                &self.actions,
                locale,
                &pal,
            ));

        let cast_card = render_cast_devices_card(&self.model, &self.actions, locale, &pal);

        let scroll = window.use_keyed_state("zones-page-scroll-handle", cx, |_, _| ScrollHandle::new()).read(cx).clone();
        div().relative().size_full()
            .on_children_prepainted(move |bounds, w, cx| {
                if let Some(b) = bounds.first() {
                    let width = b.size.width.as_f32();
                    if (*observed.read(cx) - width).abs() > 0.5 {
                        observed.update(cx, |v, _| *v = width); w.refresh();
                    }
                }
            })
            .child(div().id("zones-page-scroll").size_full().overflow_y_scroll().track_scroll(&scroll)
                .px(px(inset)).pt(px(self.caption_padding)).pb(px(132.))
                .child(div().w_full().max_w(px(1320.)).mx_auto().flex().flex_col().gap(px(32.))
                    .child(header)
                    .when_some(self.model.error.clone(), |d, e| d.child(hub_banner(e, true, &pal)))
                    .when_some(self.model.notice.clone(), |d, n| d.child(hub_banner(n, false, &pal)))
                    .child(zones_row)
                    .when_some(selected_detail, |d, e| d.child(e))
                    .child(bottom_grid).child(cast_card)))
            .child(div().absolute().top(px(8.)).bottom(px(8.)).right(px(2.))
                .child(OverlayScrollbar::from_scroll_handle("zones-page-scroll-bar", &scroll).near(true)))
            .into_any_element()
    }
}

#[derive(Clone, IntoElement)]
pub struct ZonesDialogOverlayView {
    pub model: ZonesPageModel,
    pub actions: ZonesActions,
}

impl ZonesDialogOverlayView {
    pub fn new(model: ZonesPageModel, actions: ZonesActions) -> Self {
        Self { model, actions }
    }
}

impl RenderOnce for ZonesDialogOverlayView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = HubPalette::resolve(cx);
        render_zone_dialog_overlay(&self.model, &self.actions, window, cx, &pal)
            .unwrap_or_else(|| div().into_any_element())
    }
}

#[path="zone_group_card.rs"] mod zone_group_card;
#[path="zone_visuals.rs"] mod zone_visuals;
#[path="zone_processing.rs"] mod zone_processing;
#[path="zone_signal.rs"] mod zone_signal;
#[path="zone_queue.rs"] mod zone_queue;
#[path="zones_nova.rs"] mod zones_nova;

fn render_selected_zone_detail(
    model: &ZonesPageModel,
    z: &ZoneDeviceCard,
    actions: &ZonesActions,
    locale: UiLocale,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> AnyElement {
    let detail = model.zone_details.get(&z.id);
    let queue_total = detail.map_or(0, |d| d.queue_total);
    let other_ungrouped = model
        .zones
        .iter()
        .any(|o| o.id != z.id && o.group_id.is_none());
    let handoff_disabled = z.group_id.is_some() || queue_total == 0 || !other_ungrouped;
    let zid_handoff = z.id.clone();
    let zid_conn = z.id.clone();
    let zid_rem = z.id.clone();
    let b_handoff = actions.clone();
    let b_conn = actions.clone();
    let b_rem = actions.clone();
    let is_bridge = z.id != "local";

    let fallback_path = ZoneSignalPathModel {
        zone_id: z.id.clone(),
        owner_name: z.name.clone(),
        verdict_label: if z.connected {
            l(locale, "等待播放", "Waiting for Playback").to_string()
        } else {
            l(locale, "未配对输出桥", "No Bridge Paired").to_string()
        },
        verdict_tone: if z.connected {
            ZoneSignalToneKind::Idle
        } else {
            ZoneSignalToneKind::Fault
        },
        nodes: vec![
            ZoneSignalNodeModel {
                id: "source".into(),
                stage_id: "core".into(),
                stage_label: "Core".into(),
                label: l(locale, "音源解码", "Source Decode").into(),
                value: z
                    .track_title
                    .clone()
                    .unwrap_or_else(|| l(locale, "空闲待播", "Idle").into()),
                tone: if z.track_title.is_some() {
                    ZoneSignalToneKind::Exact
                } else {
                    ZoneSignalToneKind::Idle
                },
                detail: vec![l(
                    locale,
                    "实时信号链追踪就绪",
                    "Live signal path tracking ready",
                )
                .into()],
            },
            ZoneSignalNodeModel {
                id: "output".into(),
                stage_id: "output".into(),
                stage_label: l(locale, "输出设备", "Output Device").into(),
                label: z.kind.label_for(locale).into(),
                value: z
                    .telemetry
                    .as_ref()
                    .map(|t| format!("{} · {} kHz / {} ch", t.wire_format, t.sample_rate_hz / 1000, t.channels))
                    .unwrap_or_else(|| "48.0 kHz / 2 ch".into()),
                tone: if z.connected {
                    ZoneSignalToneKind::Exact
                } else {
                    ZoneSignalToneKind::Fault
                },
                detail: vec![l(
                    locale,
                    "输出终端状态由驱动与输出桥实时回报",
                    "Output status reported live by audio driver and bridge",
                )
                .into()],
            },
        ],
    };
    let signal_path = detail
        .and_then(|d| d.signal_path.as_ref())
        .unwrap_or(&fallback_path);
    let dsp = detail.map(|d| d.dsp.clone()).unwrap_or_default();
    let queue_items = detail.map(|d| d.queue_items.as_slice()).unwrap_or(&[]);
    let queue_index = detail.and_then(|d| d.queue_index);

    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .pt(px(6.0))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(18.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(z.name.clone()),
                        )
                        .child(div().text_size(px(12.0)).text_color(pal.fg_muted).child(
                            format!(
                                "{} · {}",
                                z.peer_name
                                    .as_deref()
                                    .map(|p| format!("{} · {p}", l(locale, "输出桥", "Bridge")))
                                    .unwrap_or_else(|| z.kind.label_for(locale).to_string()),
                                if z.playing {
                                    l(locale, "播放中", "Playing")
                                } else if z.connected {
                                    l(locale, "已暂停", "Paused")
                                } else {
                                    l(locale, "离线 / 未连接", "Offline / Disconnected")
                                }
                            ),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(zone_audit(
                            "zone-handoff-btn",
                            BohrButton::new(
                                "zone-handoff-action",
                                l(locale, "↗ 接力到...", "↗ Hand Off..."),
                            )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Secondary)
                                .disabled(handoff_disabled)
                                .on_click(move |_, _, _| {
                                    b_handoff.emit(&ZonesAction::OpenZoneDialog(
                                        ZoneDialogOpen::Handoff(zid_handoff.clone()),
                                    ));
                                }),
                        ))
                        .when(is_bridge, |row| {
                            row.child(zone_audit(
                                "zone-connect-open-btn",
                                BohrButton::new(
                                    "zone-connect-open",
                                    if z.peer_name.is_some() {
                                        l(locale, "重新连接", "Reconnect")
                                    } else {
                                        l(locale, "连接输出桥", "Connect Bridge")
                                    },
                                )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Secondary)
                                .on_click(move |_, _, _| {
                                    b_conn.emit(&ZonesAction::OpenZoneDialog(
                                        ZoneDialogOpen::Connect(zid_conn.clone()),
                                    ));
                                }),
                            ))
                            .child(zone_audit(
                                "zone-remove-open-btn",
                                BohrButton::new(
                                    "zone-remove-open",
                                    l(locale, "移除声区", "Remove Zone"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Danger)
                                    .on_click(move |_, _, _| {
                                        b_rem.emit(&ZonesAction::OpenZoneDialog(
                                            ZoneDialogOpen::Remove(zid_rem.clone()),
                                        ));
                                    }),
                            ))
                        }),
                ),
        )
        .child(zone_signal::render(
            signal_path,
            model.selected_signal_node_id.as_deref(),
            false,
            actions,
            locale,
            window, cx,
            pal,
        ))
        .child(
            div().flex().items_stretch()
                .when(window.viewport_size().width.as_f32()-2.*(window.viewport_size().width.as_f32()*0.034).clamp(22.,48.) < 980.,|d|d.flex_col())
                .gap(px(18.0))
                .child(div().min_w_0().flex().flex_col().flex_basis(px(0.)).flex_grow(1.12).child(zone_queue::render(
                    &z.id,
                    false,
                    queue_items,
                    queue_total,
                    queue_index,
                    &model.queue_search_input,
                    model.queue_loading,
                    model.queue_loader_target.as_deref() == Some(z.id.as_str()),
                    z.group_id.is_none(),
                    z.playing,
                    actions,
                    locale,
                    window,
                    cx,
                    pal,
                )))
                .child(div().min_w_0().flex().flex_col().flex_basis(px(0.)).flex_grow(0.88).child(zone_processing::render(
                    &z.id,
                    &z.name,
                    &dsp,
                    z.group_id.is_some(),
                    model.busy,
                    actions,
                    locale,
                    pal,
                ))),
        )
        .into_any_element()
}

fn render_selected_group_detail(
    model: &ZonesPageModel,
    grp: &SyncGroupCard,
    actions: &ZonesActions,
    locale: UiLocale,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> AnyElement {
    let gid_dis = grp.id.clone();
    let b_dis = actions.clone();
    let detail = model.group_details.get(&grp.id);let queue_total=detail.map_or(0,|d|d.queue_total);
    let automix_mode = detail.map_or("off", |d| d.automix_mode.as_str());
    let inspected_id = detail
        .and_then(|d| d.inspected_member_id.as_deref())
        .or_else(|| grp.members.first().map(|m| m.zone_id.as_str()))
        .unwrap_or("local");
    let inspected_zone = model.zones.iter().find(|z| z.id == inspected_id);
    let inspected_detail = model.zone_details.get(inspected_id);
    let inspected_dsp = inspected_detail.map(|d| d.dsp.clone()).unwrap_or_default();
    let queue_items = detail.map(|d| d.queue_items.as_slice()).unwrap_or(&[]);
    let queue_index = detail.and_then(|d| d.queue_index);

    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .pt(px(6.0))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(18.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(grp.name.clone()),
                        )
                        .child(div().text_size(px(12.0)).text_color(pal.fg_muted).child(
                            if locale.is_en() {
                                format!(
                                    "Sync Group · {} zones · {}",
                                    grp.members.len(),
                                    grp.phase.label_for(locale)
                                )
                            } else {
                                format!(
                                    "同步组 · {} 个声区 · {}",
                                    grp.members.len(),
                                    grp.phase.label_for(locale)
                                )
                            },
                        )),
                )
                .child(zone_audit(
                    "zone-dissolve-open-btn",
                    BohrButton::new(
                        "zone-dissolve-open",
                        l(locale, "解除编组…", "Dissolve Group…"),
                    )
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Danger)
                        .on_click(move |_, _, _| {
                            b_dis.emit(&ZonesAction::OpenZoneDialog(
                                ZoneDialogOpen::DissolveGroup(gid_dis.clone()),
                            ));
                        }),
                )),
        )
        .child(render_group_alignment_panel(
            grp,
            inspected_id,
            actions,
            locale,
            pal,
        ))
        .child(render_group_automix_panel(
            grp,
            automix_mode,
            model.busy,
            actions,
            locale,
            pal,
        ))
        .when_some(
            detail
                .and_then(|d| d.signal_path.as_ref())
                .or_else(|| inspected_detail.and_then(|d| d.signal_path.as_ref())),
            |col, sp| {
                col.child(zone_signal::render(
                    sp,
                    model.selected_signal_node_id.as_deref(),
                    true,
                    actions,
                    locale,
                    window, cx,
                    pal,
                ))
            },
        )
        .child(
            div().flex().items_stretch()
                .when(window.viewport_size().width.as_f32()-2.*(window.viewport_size().width.as_f32()*0.034).clamp(22.,48.) < 980.,|d|d.flex_col())
                .gap(px(18.0))
                .child(div().min_w_0().flex().flex_col().flex_basis(px(0.)).flex_grow(1.12).child(zone_queue::render(
                    &grp.id,
                    true,
                    queue_items,
                    queue_total,
                    queue_index,
                    &model.queue_search_input,
                    model.queue_loading,
                    model.queue_loader_target.as_deref() == Some(grp.id.as_str()),
                    true,
                    grp.playing,
                    actions,
                    locale,
                    window,
                    cx,
                    pal,
                )))
                .child(div().min_w_0().flex().flex_col().flex_basis(px(0.)).flex_grow(0.88).child(zone_processing::render(
                    inspected_id,
                    inspected_zone.map_or(l(locale, "成员声区", "Member Zone"), |z| z.name.as_str()),
                    &inspected_dsp,
                    true,
                    model.busy,
                    actions,
                    locale,
                    pal,
                ))),
        )
        .into_any_element()
}

fn render_group_alignment_panel(
    grp: &SyncGroupCard,
    inspected_member_id: &str,
    actions: &ZonesActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let align = compute_sync_alignment_metrics(grp);
    let step_idx: usize = match grp.phase {
        SyncPhaseKind::Idle | SyncPhaseKind::Completed | SyncPhaseKind::Failed => 0,
        SyncPhaseKind::Preparing | SyncPhaseKind::Rebuffering => 1,
        SyncPhaseKind::Armed => 2,
        SyncPhaseKind::Playing => 3,
    };
    let steps = [
        l(locale, "暂停待播", "Paused"),
        l(locale, "缓冲准备", "Pre-buffering"),
        l(locale, "定时对齐", "Timed Sync"),
        l(locale, "同步播放", "Sync Playing"),
    ];
    let range_ms = grp.range_ms.unwrap_or(0.0);

    hub_card(pal)
        .border_color(pal.primary_line)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(l(locale, "同步对齐", "Sync Alignment")),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(pal.fg_muted)
                                .child(l(
                                    locale,
                                    "所有成员在同一时刻起播，持续测量彼此的偏差与观测不确定度",
                                    "All members start on the exact same schedule while continuously measuring skew and uncertainty",
                                )),
                        ),
                )
                .child(hub_badge(
                    if align.measured {
                        if locale.is_en() {
                            format!(
                                "Skew {:.2} ms · Range ±{:.2} ms · Tol {:.1} ms",
                                align.skew_ms, range_ms, grp.tolerance_ms
                            )
                        } else {
                            format!(
                                "偏差 {:.2} ms · 观测范围 ±{:.2} ms · 容差 {:.1} ms",
                                align.skew_ms, range_ms, grp.tolerance_ms
                            )
                        }
                    } else if locale.is_en() {
                        format!("Tolerance {:.1} ms · Waiting for playback", grp.tolerance_ms)
                    } else {
                        format!("容差 {:.1} ms · 等待起播测量", grp.tolerance_ms)
                    },
                    if align.aligned || !align.measured {
                        HubBadgeTone::Success
                    } else {
                        HubBadgeTone::Warning
                    },
                    pal,
                )),
        )
        .child(
            div().flex().flex_row().gap(px(8.0)).children(
                steps.into_iter().enumerate().map(|(idx, label)| {
                    let done = idx < step_idx;
                    let active = idx == step_idx;
                    div()
                        .flex_1()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(pal.radius_sm)
                        .bg(if active {
                            pal.primary_soft
                        } else if done {
                            pal.subtle_bg
                        } else {
                            rgba(0xffffff08).into()
                        })
                        .border_1()
                        .border_color(if active {
                            pal.primary_line
                        } else {
                            pal.card_border
                        })
                        .text_size(px(11.5))
                        .font_weight(if active {
                            FontWeight::BOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active || done {
                            pal.fg
                        } else {
                            pal.fg_muted
                        })
                        .child(format!("{}. {label}", idx + 1))
                }),
            ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(pal.fg_muted)
                        .child(if locale.is_en() {
                            format!("Sync skew {:.0}%", align.skew_percent)
                        } else {
                            format!("同步偏移 {:.0}%", align.skew_percent)
                        }),
                )
                .child(
                    div().flex_1().min_w_0().child(
                        ProgressScrubBar::new("grp-align-skew-rail", align.skew_percent)
                            .disabled(true),
                    ),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .children(grp.members.iter().enumerate().map(|(mi, m)| {
                    let picked = m.zone_id == inspected_member_id;
                    let gid_pick = grp.id.clone();
                    let mid_pick = m.zone_id.clone();
                    let zid_trim = m.zone_id.clone();
                    let b_pick = actions.clone();
                    let b_trim = actions.clone();
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .p(px(10.0))
                        .rounded(pal.radius_md)
                        .bg(if picked {
                            pal.primary_soft
                        } else {
                            pal.subtle_bg
                        })
                        .border_1()
                        .border_color(if picked {
                            pal.primary_line
                        } else {
                            pal.card_border
                        })
                        .child(zone_audit(
                            format!("grp-member-inspect-{mi}"),
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "grp-member-btn-{mi}"
                                ))))
                                .flex()
                                .flex_col()
                                .cursor_pointer()
                                .on_click(move |_, _, _| {
                                    b_pick.emit(&ZonesAction::InspectGroupMember {
                                        group_id: gid_pick.clone(),
                                        member_id: mid_pick.clone(),
                                    });
                                })
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(pal.fg)
                                        .child(m.name.clone()),
                                )
                                .child(div().text_size(px(11.0)).text_color(pal.fg_muted).child(
                                    if locale.is_en() {
                                        format!(
                                            "{} · Delay {} · DSP {:.1} ms",
                                            m.output_label,
                                            format_downstream_delay_for(
                                                m.downstream_delay_ms.round() as u16,
                                                locale
                                            ),
                                            m.dsp_delay_ms.unwrap_or(0.0)
                                        )
                                    } else {
                                        format!(
                                            "{} · 下游延迟 {} · DSP {:.1} ms",
                                            m.output_label,
                                            format_downstream_delay_for(
                                                m.downstream_delay_ms.round() as u16,
                                                locale
                                            ),
                                            m.dsp_delay_ms.unwrap_or(0.0)
                                        )
                                    },
                                )),
                        ))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(pal.fg_muted)
                                        .child(if locale.is_en() {
                                            format!("Trim {:+.1} dB", m.volume_trim)
                                        } else {
                                            format!("成员微调 {:+.1} dB", m.volume_trim)
                                        }),
                                )
                                .child(
                                    div().w(px(150.0)).child(zone_audit(
                                        format!("grp-trim-{mi}"),
                                        BohrSlider::new(
                                            format!("grp-trim-sl-{mi}"),
                                            f64::from(m.volume_trim),
                                            -12.0,
                                            12.0,
                                        )
                                        .step(0.5)
                                        .on_change(move |v, _, _, _| {
                                            b_trim.emit(&ZonesAction::SetZoneVolumeTrim {
                                                zone_id: zid_trim.clone(),
                                                trim: v as f32,
                                            });
                                        }),
                                    )),
                                ),
                        )
                })),
        )
        .when_some(grp.error.clone(), |this, err| {
            this.child(hub_banner(err, true, pal))
        })
        .into_any_element()
}

fn render_group_automix_panel(
    grp: &SyncGroupCard,
    current_mode: &str,
    busy: bool,
    actions: &ZonesActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let modes = [
        (
            "off",
            l(locale, "关闭", "Off"),
            l(locale, "按原曲顺序衔接", "Play tracks in order"),
        ),
        (
            "natural",
            l(locale, "自然", "Natural"),
            l(
                locale,
                "柔和衔接，保留歌曲节奏",
                "Smooth crossfade preserving song tempo",
            ),
        ),
        (
            "dj",
            "DJ",
            l(
                locale,
                "节拍对齐与混音过渡",
                "Beat-matched mix transitions",
            ),
        ),
    ];
    hub_card(pal)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(l(locale, "同步组 AutoMix", "Sync Group AutoMix")),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(pal.fg_muted)
                                .child(l(
                                    locale,
                                    "全组采用同一过渡，成员一起切换；更改后全组暂停",
                                    "Shares the same transition across members; changing pauses the group",
                                )),
                        ),
                )
                .child(hub_badge(
                    if current_mode == "off" {
                        l(locale, "已关闭", "Off")
                    } else if !grp.playing {
                        l(locale, "暂停待播", "Paused")
                    } else {
                        match grp.mix_state.as_str() {
                            "mixing" => l(locale, "正在过渡", "Mixing"),
                            "ready" => l(locale, "已就绪", "Ready"),
                            "degraded" => l(locale, "普通衔接", "Standard Fade"),
                            "off" => l(locale, "等待下一曲", "Waiting"),
                            _ => l(locale, "正在准备", "Preparing"),
                        }
                    },
                    if current_mode == "off" {
                        HubBadgeTone::Neutral
                    } else {
                        HubBadgeTone::Accent
                    },
                    pal,
                )),
        )
        .when(grp.playing&&grp.mix_state=="degraded"&&!grp.mix_reason.is_empty(),|panel|panel.child(div().text_size(px(12.)).text_color(pal.fg_muted).child(format!("{} · {}",l(locale,"普通衔接","Standard Fade"),grp.mix_reason))))
        .child(
            div()
                .grid()
                .grid_cols(3)
                .gap(px(10.0))
                .children(modes.into_iter().map(|(mode_key, label, hint)| {
                    let active = current_mode == mode_key;
                    let gid = grp.id.clone();
                    let mk = mode_key.to_string();
                    let bus = actions.clone();
                    zone_audit(
                        format!("grp-automix-{mode_key}"),
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "grp-automix-btn-{mode_key}"
                            ))))
                            .p(px(12.0))
                            .rounded(pal.radius_md)
                            .bg(if active {
                                pal.primary_soft
                            } else {
                                pal.subtle_bg
                            })
                            .border_1()
                            .border_color(if active {
                                pal.primary_line
                            } else {
                                pal.card_border
                            })
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .on_click(move |_, _, _| {
                                if !busy && !active {
                                    bus.emit(&ZonesAction::SetGroupAutoMixMode {
                                        group_id: gid.clone(),
                                        mode: mk.clone(),
                                    });
                                }
                            })
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(pal.fg)
                                    .child(label),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(pal.fg_muted)
                                    .child(hint),
                            ),
                    )
                })),
        )
        .into_any_element()
}

fn render_bridge_host_card(
    model: &ZonesPageModel,
    actions: &ZonesActions,
    locale: UiLocale,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> AnyElement {
    let f_uri = make_focus_handle("zone-bridge-uri", window, cx);
    let b_uri = actions.clone();
    let b_conn = actions.clone();
    let b_host = actions.clone();
    let b_rev = actions.clone();
    let b_copy = actions.clone();
    let b_out_local = actions.clone();
    let b_out_bridge = actions.clone();

    let rates = allowed_bridge_sample_rates(&model.bridge_host.wire_format);
    let using_bridge = model.bridge_main_output == "bridge";

    hub_card(pal)
        .min_w_0()
        .overflow_hidden()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(16.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(pal.fg)
                        .child(l(
                            locale,
                            "本机输出与 Audio Bridge 输出桥",
                            "Local Output & Audio Bridge",
                        )),
                )
                .child(hub_badge(
                    if model.bridge_host.hosting {
                        if model.bridge_host.receiving {
                            l(locale, "正在接收", "Receiving")
                        } else {
                            l(locale, "等待连接", "Awaiting Connection")
                        }
                    } else if using_bridge {
                        l(locale, "输出桥已连接", "Bridge Connected")
                    } else {
                        l(locale, "本机输出", "Local Output")
                    },
                    if model.bridge_host.hosting || using_bridge {
                        HubBadgeTone::Success
                    } else {
                        HubBadgeTone::Neutral
                    },
                    pal,
                )),
        )
        .when(!model.bridge_host.hosting, |card| {
            card.child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.0))
                    .child(zone_audit(
                        "zone-main-out-local",
                        BohrButton::new(
                            "zone-main-out-local-btn",
                            l(locale, "主会话：本机输出", "Main Session: Local Output"),
                        )
                            .size(BohrButtonSize::Sm)
                            .variant(if !using_bridge {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .disabled(model.busy)
                            .on_click(move |_, _, _| {
                                b_out_local.emit(&ZonesAction::SelectMainOutput(false));
                            }),
                    ))
                    .when_some(model.bridge_paired_peer.clone(), |row, peer| {
                        row.child(zone_audit(
                            "zone-main-out-bridge",
                            BohrButton::new(
                                "zone-main-out-bridge-btn",
                                if locale.is_en() {
                                    format!("Main Session: Bridge · {peer}")
                                } else {
                                    format!("主会话：输出桥 · {peer}")
                                },
                            )
                            .size(BohrButtonSize::Sm)
                            .variant(if using_bridge {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .disabled(model.busy)
                            .on_click(move |_, _, _| {
                                b_out_bridge.emit(&ZonesAction::SelectMainOutput(true));
                            }),
                        ))
                    }),
            )
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(div().flex_1().min_w_0().child(render_secret_input(
                    "zone-peer-in",
                    model.bridge_connect_input.clone(),
                    "twilight-bridge://host:port?token=...&fp=...",
                    model.busy || model.bridge_host.hosting,
                    f_uri,
                    pal,
                    window,
                    move |v, win, _| {
                        b_uri.emit(&ZonesAction::UpdateBridgeConnectUri(v));
                        win.refresh();
                    },
                    None,
                )))
                .child(zone_audit(
                    "zone-peer-connect",
                    BohrButton::new("zone-peer-connect-btn", l(locale, "连接", "Connect"))
                        .variant(BohrButtonVariant::Primary)
                        .disabled(
                            model.busy
                                || model.bridge_host.hosting
                                || model.bridge_connect_input.trim().is_empty(),
                        )
                        .on_click(move |_, _, _| b_conn.emit(&ZonesAction::ConnectBridge)),
                )),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(pal.fg)
                        .child(l(
                            locale,
                            "允许此电脑作为输出桥接收端",
                            "Allow this PC as Output Bridge receiver",
                        )),
                )
                .child(zone_audit(
                    "zone-host-switch",
                    BohrSwitch::new("zone-host-sw", model.bridge_host.hosting)
                        .disabled(model.busy || !model.bridge_host.supported)
                        .on_toggle(move |next, _, _| {
                            b_host.emit(&ZonesAction::ToggleBridgeHost(next))
                        }),
                )),
        )
        .child(
            div().flex().flex_wrap().gap(px(6.0)).children(
                [
                    ("float32-le", "PCM Float32"),
                    ("dop-int24-le", "DoP"),
                    ("dsd-int8-lsb1", "Native DSD"),
                ]
                .into_iter()
                .enumerate()
                .map(|(i, (fmt, label))| {
                    let active = model.bridge_host.wire_format == fmt;
                    let bus = actions.clone();
                    zone_audit(
                        format!("br-fmt-{i}"),
                        BohrButton::new(format!("br-fmt-btn-{i}"), label)
                            .size(BohrButtonSize::Sm)
                            .variant(if active {
                                BohrButtonVariant::Soft
                            } else {
                                BohrButtonVariant::Ghost
                            })
                            .disabled(model.busy || model.bridge_host.hosting)
                            .on_click(move |_, _, _| {
                                bus.emit(&ZonesAction::SetBridgeFormat(fmt.to_string()))
                            }),
                    )
                }),
            ),
        )
        .child(
            div().flex().flex_wrap().gap(px(6.0)).children(
                [
                    (1u8, l(locale, "单声道", "Mono")),
                    (2u8, l(locale, "双声道", "Stereo")),
                    (6u8, l(locale, "5.1 环绕", "5.1 Surround")),
                    (8u8, "7.1"),
                ]
                    .into_iter()
                    .enumerate()
                    .map(|(i, (ch, label))| {
                        let active = model.bridge_host.channels == ch;
                        let bus = actions.clone();
                        zone_audit(
                            format!("br-ch-{i}"),
                            BohrButton::new(format!("br-ch-btn-{i}"), label)
                                .size(BohrButtonSize::Sm)
                                .variant(if active {
                                    BohrButtonVariant::Soft
                                } else {
                                    BohrButtonVariant::Ghost
                                })
                                .disabled(model.busy || model.bridge_host.hosting)
                                .on_click(move |_, _, _| {
                                    bus.emit(&ZonesAction::SetBridgeChannels(ch))
                                }),
                        )
                    }),
            ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.0))
                .children(rates.iter().enumerate().map(|(i, &rate)| {
                    let active = model.bridge_host.sample_rate_hz == rate;
                    let bus = actions.clone();
                    let label = if rate >= 1_000_000 {
                        format!("{:.2}MHz", rate as f64 / 1_000_000.0)
                    } else if rate % 1000 == 0 {
                        format!("{}kHz", rate / 1000)
                    } else {
                        format!("{:.1}kHz", rate as f64 / 1000.0)
                    };
                    zone_audit(
                        format!("br-rate-{i}"),
                        BohrButton::new(format!("br-rate-btn-{i}"), label)
                            .size(BohrButtonSize::Sm)
                            .variant(if active {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .disabled(model.busy || model.bridge_host.hosting)
                            .on_click(move |_, _, _| bus.emit(&ZonesAction::SetBridgeRate(rate))),
                    )
                })),
        )
        .when_some(model.bridge_host.invitation_uri.clone(), |this, uri| {
            let shown = if model.bridge_host.invitation_revealed {
                uri
            } else {
                "twilight-bridge://••••••••••••••••".to_string()
            };
            this.child(
                div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .p(px(10.0))
                    .rounded(pal.radius_md)
                    .bg(pal.subtle_bg)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(12.0))
                            .text_color(pal.fg)
                            .child(shown),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(zone_audit(
                                "br-inv-rev",
                                BohrButton::new(
                                    "br-inv-rev-btn",
                                    if model.bridge_host.invitation_revealed {
                                        l(locale, "隐藏", "Hide")
                                    } else {
                                        l(locale, "显示", "Show")
                                    },
                                )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Ghost)
                                .on_click(move |_, _, _| {
                                    b_rev.emit(&ZonesAction::ToggleRevealInvitation)
                                }),
                            ))
                            .child(zone_audit(
                                "br-inv-cp",
                                BohrButton::new("br-inv-cp-btn", l(locale, "复制", "Copy"))
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Soft)
                                    .on_click(move |_, _, _| {
                                        b_copy.emit(&ZonesAction::CopyInvitation)
                                    }),
                            )),
                    ),
            )
        })
        .into_any_element()
}

fn render_cast_devices_card(
    model: &ZonesPageModel,
    actions: &ZonesActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let b_scan = actions.clone();
    let b_disc = actions.clone();
    hub_card(pal)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(16.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(l(
                                    locale,
                                    "局域网投送设备 (DLNA / Chromecast)",
                                    "LAN Cast Devices (DLNA / Chromecast)",
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(pal.fg_muted)
                                .child(l(
                                    locale,
                                    "通过 SSDP 与 mDNS 发现同一局域网内的 DLNA / Chromecast 音箱与功放",
                                    "Discover DLNA / Chromecast speakers and receivers on your LAN via SSDP & mDNS",
                                )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .when(model.active_cast_usn.is_some(), |row| {
                            row.child(zone_audit(
                                "zone-cast-disconnect",
                                BohrButton::new(
                                    "zone-cast-disc-btn",
                                    l(locale, "断开投送", "Disconnect Cast"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Danger)
                                    .on_click(move |_, _, _| {
                                        b_disc.emit(&ZonesAction::DisconnectCast);
                                    }),
                            ))
                        })
                        .child(zone_audit(
                            "zone-cast-scan",
                            BohrButton::new(
                                "zone-cast-scan-btn",
                                if model.cast_scanning {
                                    l(locale, "正在扫描…", "Scanning…")
                                } else {
                                    l(locale, "扫描局域网投送设备", "Scan LAN Cast Devices")
                                },
                            )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .disabled(model.busy || model.cast_scanning)
                            .on_click(move |_, _, _| b_scan.emit(&ZonesAction::ScanCastDevices)),
                        )),
                ),
        )
        .child(if model.cast_devices.is_empty() {
            div()
                .p(px(12.0))
                .rounded(pal.radius_sm)
                .bg(pal.subtle_bg)
                .text_size(px(12.0))
                .text_color(pal.fg_muted)
                .child(l(
                    locale,
                    "尚未发现投送设备，点击「扫描局域网投送设备」重新探测。",
                    "No cast devices discovered yet. Click \"Scan LAN Cast Devices\" to probe again.",
                ))
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .children(model.cast_devices.iter().enumerate().map(|(i, dev)| {
                    let usn = dev.usn.clone();
                    let bus = actions.clone();
                    div()
                        .p(px(10.0))
                        .rounded(pal.radius_md)
                        .bg(if dev.active {
                            pal.primary_soft
                        } else {
                            pal.subtle_bg
                        })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(pal.fg)
                                                .child(dev.friendly_name.clone()),
                                        )
                                        .child(hub_badge(
                                            dev.protocol.to_uppercase(),
                                            HubBadgeTone::Info,
                                            pal,
                                        )),
                                )
                                .child(div().text_size(px(11.5)).text_color(pal.fg_muted).child(
                                    format!(
                                        "{} {}",
                                        dev.manufacturer,
                                        if dev.model_name.is_empty() {
                                            dev.host.as_deref().unwrap_or("")
                                        } else {
                                            &dev.model_name
                                        }
                                    ),
                                )),
                        )
                        .child(zone_audit(
                            format!("zone-cast-play-{i}"),
                            BohrButton::new(
                                format!("zone-cast-play-btn-{i}"),
                                if dev.active {
                                    l(locale, "投送中", "Casting")
                                } else {
                                    l(locale, "投送当前曲目", "Cast Current Track")
                                },
                            )
                            .size(BohrButtonSize::Sm)
                            .variant(if dev.active {
                                BohrButtonVariant::Soft
                            } else {
                                BohrButtonVariant::Primary
                            })
                            .disabled(model.busy || dev.active)
                            .on_click(move |_, _, _| {
                                bus.emit(&ZonesAction::CastToDevice(usn.clone()));
                            }),
                        ))
                }))
        })
        .into_any_element()
}

fn render_remote_pairing_card(
    remote: &RemoteControlStatusModel,
    actions: &ZonesActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let b_en = actions.clone();
    let b_pin = actions.clone();
    let b_ref = actions.clone();

    hub_card(pal)
        .min_w_0()
        .overflow_hidden()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(16.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(l(
                                    locale,
                                    "手机与 Web 局域网遥控配对",
                                    "Mobile & Web LAN Remote Pairing",
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(pal.fg_muted)
                                .child(if locale.is_en() {
                                    format!(
                                        "{} · {} · {} connected",
                                        if remote.server_name.is_empty() {
                                            "This PC"
                                        } else {
                                            &remote.server_name
                                        },
                                        remote
                                            .port
                                            .map_or_else(|| "Stopped".into(), |p| format!("Port {p}")),
                                        remote.client_count
                                    )
                                } else {
                                    format!(
                                        "{} · {} · {} 已连接",
                                        if remote.server_name.is_empty() {
                                            "这台电脑"
                                        } else {
                                            &remote.server_name
                                        },
                                        remote
                                            .port
                                            .map_or_else(|| "未启动".into(), |p| format!("端口 {p}")),
                                        remote.client_count
                                    )
                                }),
                        ),
                )
                .child(zone_audit(
                    "remote-en-sw",
                    BohrSwitch::new("remote-en-sw-ctrl", remote.enabled).on_toggle(
                        move |next, _, _| b_en.emit(&ZonesAction::ToggleRemoteEnabled(next)),
                    ),
                )),
        )
        .when_some(remote.last_error.clone(), |row, err| {
            row.child(hub_banner(err, true, pal))
        })
        .when(remote.running, |row| {
            row.child(
                div()
                    .text_size(px(12.))
                    .text_color(pal.fg_muted)
                    .child(remote.discovery_status.clone()),
            )
        })
        .when(remote.running, |this| {
            this.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(14.0))
                    .when_some(remote.qr_data_uri.clone(), |row, uri| {
                        row.child(render_qr_preview_box(
                            "remote-pairing-qr",
                            Some(&uri),
                            "",
                            128.0,
                            pal,
                        ))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .gap(px(8.0))
                            .min_w_0()
                            .when_some(remote.pin.clone(), |col, pin| {
                                col.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(pal.fg_muted)
                                                .child(l(locale, "配对 PIN:", "Pairing PIN:")),
                                        )
                                        .child(
                                            div()
                                                .px(px(10.0))
                                                .py(px(4.0))
                                                .rounded(pal.radius_sm)
                                                .bg(pal.primary_soft)
                                                .border_1()
                                                .border_color(pal.primary_line)
                                                .text_size(px(18.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(pal.primary)
                                                .child(pin),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(6.0))
                                    .child(zone_audit(
                                        "rem-rot-pin",
                                        BohrButton::new(
                                            "rem-rot-pin-btn",
                                            l(locale, "轮换 PIN", "Rotate PIN"),
                                        )
                                            .size(BohrButtonSize::Sm)
                                            .variant(BohrButtonVariant::Secondary)
                                            .on_click(move |_, _, _| {
                                                b_pin.emit(&ZonesAction::RotateRemotePin);
                                            }),
                                    ))
                                    .child(zone_audit(
                                        "rem-ref",
                                        BohrButton::new(
                                            "rem-ref-btn",
                                            l(locale, "刷新状态", "Refresh Status"),
                                        )
                                            .size(BohrButtonSize::Sm)
                                            .variant(BohrButtonVariant::Ghost)
                                            .on_click(move |_, _, _| {
                                                b_ref.emit(&ZonesAction::RefreshRemoteStatus);
                                            }),
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_start()
                                    .gap(px(4.0))
                                    .children(remote.urls.iter().enumerate().map(|(i, url)| {
                                        let u = url.clone();
                                        let bus = actions.clone();
                                        zone_audit(
                                            format!("rem-url-{i}"),
                                            BohrButton::new(format!("rem-url-btn-{i}"), url.clone())
                                                .size(BohrButtonSize::Sm)
                                                .variant(BohrButtonVariant::Ghost)
                                                .on_click(move |_, _, _| {
                                                    bus.emit(&ZonesAction::CopyRemoteUrl(u.clone()));
                                                }),
                                        )
                                    })),
                            ),
                    ),
            )
            .children(remote.pairing_requests.iter().enumerate().map(|(i, req)| {
                let id_allow = req.id.clone();
                let id_deny = req.id.clone();
                let ba = actions.clone();
                let bd = actions.clone();
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .p(px(10.0))
                    .rounded(pal.radius_md)
                    .bg(pal.primary_soft)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.fg)
                                    .child(if locale.is_en() {
                                        format!("{} requested pairing", req.device_name)
                                    } else {
                                        format!("{} 请求配对", req.device_name)
                                    }),
                            )
                            .child(div().text_size(px(11.0)).text_color(pal.fg_muted).child(
                                format!(
                                        "{}{}",
                                        req.address,
                                        req.verification_code
                                            .as_ref()
                                            .map_or_else(String::new, |c| if locale.is_en() {
                                                format!(" · Code {c}")
                                            } else {
                                                format!(" · 验证码 {c}")
                                            })
                                    ),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(zone_audit(
                                format!("rem-allow-{i}"),
                                BohrButton::new(
                                    format!("rem-allow-btn-{i}"),
                                    l(locale, "允许", "Allow"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Primary)
                                    .on_click(move |_, _, _| {
                                        ba.emit(&ZonesAction::DecidePairing {
                                            request_id: id_allow.clone(),
                                            allow: true,
                                        });
                                    }),
                            ))
                            .child(zone_audit(
                                format!("rem-deny-{i}"),
                                BohrButton::new(
                                    format!("rem-deny-btn-{i}"),
                                    l(locale, "拒绝", "Deny"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Danger)
                                    .on_click(move |_, _, _| {
                                        bd.emit(&ZonesAction::DecidePairing {
                                            request_id: id_deny.clone(),
                                            allow: false,
                                        });
                                    }),
                            )),
                    )
            }))
            .children(remote.trusted_devices.iter().enumerate().map(|(i, dev)| {
                let did = dev.id.clone();
                let bus = actions.clone();
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(pal.radius_sm)
                    .bg(pal.subtle_bg)
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.fg)
                            .child(dev.name.clone()),
                    )
                    .child(zone_audit(
                        format!("rem-rev-{i}"),
                        BohrButton::new(format!("rem-rev-btn-{i}"), l(locale, "撤销", "Revoke"))
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Ghost)
                            .on_click(move |_, _, _| {
                                bus.emit(&ZonesAction::RevokeRemoteDevice(did.clone()));
                            }),
                    ))
            }))
        })
        .into_any_element()
}

// ============================================================================
// 6. PluginPageView (Installed / Market + Category Filter / Updates / .tep)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum PluginTab {
    #[default]
    Installed,
    Market,
    Updates,
}

impl PluginTab {
    pub const fn all() -> [Self; 3] {
        [Self::Installed, Self::Market, Self::Updates]
    }

    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Installed, UiLocale::EnUs) => "Installed",
            (Self::Installed, UiLocale::ZhCn) => "已安装",
            (Self::Market, UiLocale::EnUs) => "Discover Market",
            (Self::Market, UiLocale::ZhCn) => "发现市场",
            (Self::Updates, UiLocale::EnUs) => "Updates",
            (Self::Updates, UiLocale::ZhCn) => "可用更新",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum PluginCategoryFilter {
    #[default]
    All,
    Provider,
    Tool,
    Ui,
    Theme,
    Dsp,
}

impl PluginCategoryFilter {
    pub const fn all() -> [Self; 6] {
        [
            Self::All,
            Self::Provider,
            Self::Tool,
            Self::Ui,
            Self::Theme,
            Self::Dsp,
        ]
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::All => "",
            Self::Provider => "provider",
            Self::Tool => "tool",
            Self::Ui => "ui",
            Self::Theme => "theme",
            Self::Dsp => "dsp",
        }
    }

    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::All, UiLocale::EnUs) => "All Types",
            (Self::All, UiLocale::ZhCn) => "全部类型",
            (Self::Provider, UiLocale::EnUs) => "Audio Providers",
            (Self::Provider, UiLocale::ZhCn) => "音源 Provider",
            (Self::Tool, UiLocale::EnUs) => "Utilities",
            (Self::Tool, UiLocale::ZhCn) => "效率工具",
            (Self::Ui, UiLocale::EnUs) => "Experiences",
            (Self::Ui, UiLocale::ZhCn) => "界面体验",
            (Self::Theme, UiLocale::EnUs) => "Themes",
            (Self::Theme, UiLocale::ZhCn) => "主题视觉",
            (Self::Dsp, UiLocale::EnUs) => "Audio DSP",
            (Self::Dsp, UiLocale::ZhCn) => "音频 DSP",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum PluginTrustTone {
    Verified,
    Pinned,
    Community,
    #[default]
    Unverified,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledPluginItem {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub types: Vec<String>,
    pub built_in: bool,
    pub enabled: bool,
    pub status: String,
    pub has_settings: bool,
    pub has_experiences: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketPluginItem {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub types: Vec<String>,
    pub tags: Vec<String>,
    pub repository: Option<String>,
    pub install_state: String,
    pub signature_status: String,
    pub key_fingerprint_sha256: Option<String>,
    pub trust_tone: PluginTrustTone,
    pub permissions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PluginIndexStatusBanner {
    pub source_label: String,
    pub source_url: String,
    pub last_fetched_at: Option<String>,
    pub expires_at: Option<String>,
    pub stale: bool,
    pub expired: bool,
    pub origin_verified: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PluginPageModel {
    pub active_tab: PluginTab,
    pub search_query: String,
    pub category_filter: PluginCategoryFilter,
    pub author_filter: String,
    pub dev_mode: bool,
    pub installed: Vec<InstalledPluginItem>,
    pub market: Vec<MarketPluginItem>,
    pub index_status: Option<PluginIndexStatusBanner>,
    pub busy_ids: BTreeSet<String>,
    pub loading: bool,
    pub error: Option<String>,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginAction {
    SelectTab(PluginTab),
    UpdateSearch(String),
    SetCategory(PluginCategoryFilter),
    SetAuthor(String),
    TogglePluginEnabled { plugin_id: String, enabled: bool },
    OpenPluginSettings(String),
    OpenPluginLogs(String),
    OpenPluginExperience(String),
    UninstallPlugin(String),
    InstallTepPackage,
    InstallDevDirectory,
    ToggleDevMode(bool),
    RefreshMarket,
    InstallFromMarket(String),
    UpdateAllPlugins,
    LoadMoreMarket,
    ClosePluginModal,
    UpdateInstallPathInput(String),
    BrowseInstallPathNative(String),
    SubmitInstallPath { kind: String, path: String },
    ConfirmInstallPreview,
    UpdateSettingField { key: String, value_json: String },
    SavePluginSettings,
    ResetPluginSettings,
    RunSettingsPanelCommand { plugin_id: String, command: String },
    RunSettingsFormAction { plugin_id: String, key: String },
    RefreshPluginLogs(String),
    ClearPluginLogs(String),
    CopyPluginLogPath(String),
    ToggleUninstallRemoveData(bool),
    ConfirmUninstallPlugin,
    ClosePluginExperience,
    DispatchExperienceAction {
        plugin_id: String,
        experience_id: String,
        action_id: String,
        bind_key: Option<String>,
        value_json: Option<String>,
    },
    RefreshExtensionPage,
    ToggleExperienceConsole,
    UpdateConsoleInput(String),
    RunExperienceConsoleCommand,
    ClearExperienceConsole,
}

pub type PluginActions = ActionBus<PluginAction>;

/// Filters market entries by category (`provider|tool|ui|theme|dsp`), author, and search text.
pub fn filter_market_plugins(model: &PluginPageModel) -> Vec<&MarketPluginItem> {
    let q = model.search_query.trim().to_ascii_lowercase();
    let cat_key = model.category_filter.key();
    model
        .market
        .iter()
        .filter(|m| {
            let cat_ok = cat_key.is_empty() || m.types.iter().any(|t| t == cat_key);
            let auth_ok = model.author_filter.is_empty() || m.author == model.author_filter;
            let q_ok = q.is_empty()
                || m.name.to_ascii_lowercase().contains(&q)
                || m.author.to_ascii_lowercase().contains(&q)
                || m.description.to_ascii_lowercase().contains(&q)
                || m.tags.iter().any(|t| t.to_ascii_lowercase().contains(&q));
            cat_ok && auth_ok && q_ok
        })
        .collect()
}

/// Returns plugins whose `install_state == "update-available"`.
pub fn plugin_updates(model: &PluginPageModel) -> Vec<&MarketPluginItem> {
    model
        .market
        .iter()
        .filter(|m| m.install_state == "update-available")
        .collect()
}

#[derive(Clone, IntoElement)]
pub struct PluginPageView {
    pub model: PluginPageModel,
    pub actions: PluginActions,
    pub overlay: PluginOverlayState,
    embedded_console: bool,
}

impl PluginPageView {
    pub fn new(model: PluginPageModel, actions: PluginActions) -> Self {
        Self {
            model,
            actions,
            overlay: PluginOverlayState::default(),
            embedded_console: false,
        }
    }

    pub fn with_overlay(mut self, overlay: PluginOverlayState) -> Self {
        self.overlay = overlay;
        self
    }

    pub fn embedded_console(mut self, embedded: bool) -> Self {
        self.embedded_console = embedded;
        self
    }
}

impl RenderOnce for PluginPageView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = ActiveLocaleState::current(cx);
        let mut pal = HubPalette::from_theme(ActiveThemeState::for_window(window, cx));
        pal.embedded = self.embedded_console;
        let confirmed = ActiveThemeState::try_global(cx).map(|t| &t.palette);
        let content_bg = confirmed.filter(|p| p.is_dark).map_or(rgb(0xfafaf9).into(), |p| p.app_bg);
        if pal.embedded {
            // PluginPage uses the confirmed theme's primary-600, not the terminal's primary-500.
            if let Some(p) = confirmed { pal.primary = p.primary; }
            pal.primary_soft = rgba(0x6366f11a).into();
        }
        let updates = plugin_updates(&self.model);
        let update_count = updates.len();

        let b_tep = self.actions.clone();
        let b_dir = self.actions.clone();
        let b_ref = self.actions.clone();
        let b_dev = self.actions.clone();
        let b_q = self.actions.clone();
        let b_clr = self.actions.clone();
        let q_focus = make_focus_handle("plugin-search", window, cx);

        // Left fixed 236px sidebar (`扩展中心` + `已安装`/`发现市场`/`更新` + bottom `开发者模式`).
        let left_rail = div()
            .w(px(236.0))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(pal.card_border)
            .flex()
            .flex_col()
            .justify_between()
            .pb(px(108.0))
            .when(self.embedded_console, |d| d.w(px(240.)).pb_0())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .p(px(16.0))
                    .when(self.embedded_console, |d| d.pt(px(56.)).gap(px(24.)))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(9.0))
                            .px(px(6.0))
                            .py(px(4.0))
                            .child(
                                ThemeIcon::new(ThemeIconSlot::NavigationPlugin)
                                    .size(px(18.0))
                                    .color(pal.fg),
                            )
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(pal.fg)
                                    .child(l(locale, "扩展中心", "Extensions")),
                            ),
                    )
                    .child(div().flex().flex_col().gap(px(6.0)).children(
                        PluginTab::all().into_iter().enumerate().map(|(i, tab)| {
                            let active = self.model.active_tab == tab;
                            let bus = self.actions.clone();
                            let icon_svg = match tab {
                                PluginTab::Installed => ui_svgs::CHECK_CIRCLE,
                                PluginTab::Market => ui_svgs::COMPASS,
                                PluginTab::Updates => ui_svgs::CLOUD_DOWNLOAD,
                            };
                            let base_lbl = match tab {
                                PluginTab::Updates => l(locale, "更新", "Updates"),
                                _ => tab.label_for(locale),
                            };
                            let label = if tab == PluginTab::Updates && update_count > 0 {
                                format!("{base_lbl} ({update_count})")
                            } else {
                                base_lbl.to_string()
                            };
                            let tab_id = format!("plug-tab-{i}");
                            plugin_modals::record_plugin_audit(
                                tab_id.clone(),
                                div()
                                    .id(ElementId::Name(SharedString::from(tab_id)))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(10.0))
                                    .px(px(14.0))
                                    .h(px(40.0))
                                    .rounded(px(12.0))
                                    .bg(if active {
                                        pal.primary_soft
                                    } else {
                                        Hsla::transparent_black()
                                    })
                                    .hover(move |s| if active { s } else { s.bg(pal.hover_bg) })
                                    .cursor_pointer()
                                    .on_click(move |_, _, _| bus.emit(&PluginAction::SelectTab(tab)))
                                    .child(ui_svg_icon(
                                        icon_svg,
                                        px(15.5),
                                        if active { pal.primary } else { pal.fg_muted },
                                    ))
                                    .child(
                                        div()
                                            .text_size(px(13.5))
                                            .font_weight(if active {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::MEDIUM
                                            })
                                            .text_color(if active { pal.primary } else { pal.fg_muted })
                                            .child(label),
                                    ),
                            )
                        }),
                    )),
            )
            .child(
                div()
                    .px(px(18.0))
                    .py(px(16.0))
                    .border_t_1()
                    .border_color(pal.card_border)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(pal.fg_muted)
                            .child(l(locale, "开发者模式", "Developer Mode")),
                    )
                    .child(plugin_modals::record_plugin_audit(
                        "plug-dev-sw",
                        BohrSwitch::new("plug-dev-sw", self.model.dev_mode).on_toggle(
                            move |next, _, _| {
                                b_dev.emit(&PluginAction::ToggleDevMode(next));
                            },
                        ),
                    )),
            );

        let search_placeholder = match self.model.active_tab {
            PluginTab::Installed => l(
                locale,
                "搜索已安装插件名称或作者...",
                "Search installed plugin name or author...",
            ),
            PluginTab::Market => l(
                locale,
                "搜索名称、开发者、描述或标签...",
                "Search name, developer, description, or tags...",
            ),
            PluginTab::Updates => l(
                locale,
                "在可用更新中搜索...",
                "Search available updates...",
            ),
        };
        let top_bar = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .when(self.embedded_console, |d| d.h(px(104.)).pt(px(32.)).flex_shrink_0())
            .child(
                SearchField::new("plug-search-in", self.model.search_query.clone())
                    .placeholder(search_placeholder)
                    .track_focus(q_focus)
                    .on_change(move |v, win, _| {
                        b_q.emit(&PluginAction::UpdateSearch(v));
                        win.refresh();
                    })
                    .on_clear(move |win, _| {
                        b_clr.emit(&PluginAction::UpdateSearch(String::new()));
                        win.refresh();
                    })
                    .w(px(300.0)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .when(self.model.active_tab == PluginTab::Market, |this| {
                        this.child(plugin_modals::record_plugin_audit(
                            "plug-refresh-market",
                            BohrButton::new(
                                "plug-refresh-market",
                                if self.model.loading {
                                    l(locale, "刷新中…", "Refreshing…")
                                } else {
                                    l(locale, "刷新市场", "Refresh Market")
                                },
                            )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .disabled(self.model.loading)
                            .on_click(move |_, _, _| b_ref.emit(&PluginAction::RefreshMarket)),
                        ))
                    })
                    .when(self.model.active_tab == PluginTab::Installed, |this| {
                        this.child(plugin_modals::record_plugin_audit(
                            "plug-install-tep",
                            BohrButton::new(
                                "plug-install-tep",
                                l(locale, "从本地安装包 (.tep)", "Install from .tep Package"),
                            )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Secondary)
                                .icon(ThemeIconSlot::LibraryFolder)
                                .on_click(move |_, _, _| {
                                    b_tep.emit(&PluginAction::InstallTepPackage)
                                }),
                        ))
                        .when(self.model.dev_mode, |inner| {
                            inner.child(plugin_modals::record_plugin_audit(
                                "plug-install-dir",
                                BohrButton::new(
                                    "plug-install-dir",
                                    l(locale, "加载开发目录", "Load Dev Directory"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Soft)
                                    .on_click(move |_, _, _| {
                                        b_dir.emit(&PluginAction::InstallDevDirectory);
                                    }),
                            ))
                        })
                    }),
            );

        let section_title = match self.model.active_tab {
            PluginTab::Installed => (
                l(locale, "已安装扩展", "Installed Extensions"),
                self.model.installed.len(),
            ),
            PluginTab::Market => (
                l(locale, "发现市场", "Discover Market"),
                self.model.market.len(),
            ),
            PluginTab::Updates => (l(locale, "可用更新", "Available Updates"), update_count),
        };

        let body: AnyElement = match self.model.active_tab {
            PluginTab::Installed => {
                render_installed_plugins(&self.model, &self.overlay, &self.actions, locale, &pal)
            }
            PluginTab::Market => {
                render_market_plugins(&self.model, &self.overlay, &self.actions, locale, &pal)
            }
            PluginTab::Updates => {
                render_plugin_updates(&updates, &self.model, &self.actions, locale, &pal)
            }
        };

        let overlay_layers =
            plugin_modals::render_plugin_overlays(&self.overlay, &self.actions, window, cx, &pal);

        div()
            .relative()
            .flex()
            .flex_row()
            .size_full()
            .overflow_hidden()
            .when(self.embedded_console, |d| d.py(px(24.)))
            .child(left_rail)
            .child(
                div()
                    .id("plugins-page-scroll")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .px(px(28.0))
                    .pt(px(18.0))
                    .pb(px(if self.embedded_console { 24. } else { 120. }))
                    .flex()
                    .flex_col()
                    .gap(px(22.0))
                    .when(self.embedded_console, |d| d.bg(content_bg).px(px(32.)).pt_0().gap(px(28.)))
                    .child(top_bar)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_size(px(24.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(pal.fg)
                                    .child(section_title.0),
                            )
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded_full()
                                    .bg(pal.subtle_bg)
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.fg_muted)
                                    .child(format!("{}", section_title.1)),
                            ),
                    )
                    .when_some(self.model.error.clone(), |this, e| {
                        this.child(hub_banner(e, true, &pal))
                    })
                    .when_some(self.model.warning.clone(), |this, w| {
                        this.child(hub_banner(w, false, &pal))
                    })
                    .when_some(self.overlay.notice.clone(), |this, n| {
                        this.child(hub_banner(n, false, &pal))
                    })
                    .child(body),
            )
            .children(overlay_layers)
            .into_any_element()
    }
}

fn render_installed_plugins(
    model: &PluginPageModel,
    overlay: &PluginOverlayState,
    actions: &PluginActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let q = model.search_query.trim().to_ascii_lowercase();
    let list: Vec<&InstalledPluginItem> = model
        .installed
        .iter()
        .filter(|p| {
            q.is_empty()
                || p.name.to_ascii_lowercase().contains(&q)
                || p.author.to_ascii_lowercase().contains(&q)
                || p.id.to_ascii_lowercase().contains(&q)
        })
        .collect();

    if list.is_empty() {
        let cta = q.is_empty().then(|| {
            let b_go = actions.clone();
            BohrButton::new(
                "plug-empty-go-market",
                l(locale, "去发现插件", "Explore Plugins"),
            )
                .size(BohrButtonSize::Sm)
                .variant(BohrButtonVariant::Primary)
                .on_click(move |_, _, _| {
                    b_go.emit(&PluginAction::SelectTab(PluginTab::Market));
                })
        });
        return hub_empty_state(
            ThemeIconSlot::NavigationPlugin,
            if q.is_empty() {
                l(locale, "暂无已安装扩展", "No Extensions Installed")
            } else {
                l(locale, "没有匹配的已安装扩展", "No Matching Installed Extensions")
            },
            l(
                locale,
                "安装本地 .tep 包或前往发现市场浏览签名验证扩展",
                "Install a local .tep package or browse signed extensions in Discover Market",
            ),
            cta,
            pal,
        );
    }

    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(16.0))
        .children(list.into_iter().enumerate().map(|(i, p)| {
            let pid_t = p.id.clone();
            let pid_s = p.id.clone();
            let pid_e = p.id.clone();
            let pid_l = p.id.clone();
            let pid_u = p.id.clone();
            let b_t = actions.clone();
            let b_s = actions.clone();
            let b_e = actions.clone();
            let b_l = actions.clone();
            let b_u = actions.clone();
            let is_ncm = p.id.contains("ncm") || p.name.contains("网易云");
            let extras = overlay.plugin_meta.get(&p.id);
            let show_experience = !pal.embedded && p.enabled
                && (p.has_experiences
                    || extras.is_some_and(|x| x.has_ui_pages)
                    || p.id == "com.twilightecho.experience.rhine-lab"
                    || p.id == "rhine-archive-ui");

            hub_card(pal)
                .when(pal.embedded, |d| d.w_full())
                .when(!pal.embedded, |d| d.w(px(460.0)))
                .p(px(20.0))
                .when(pal.embedded, |d| d.p(px(24.)))
                .gap(px(14.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_start()
                                .gap(px(14.0))
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .w(px(48.0))
                                        .h(px(48.0))
                                        .rounded(px(12.0))
                                        .flex_shrink_0()
                                        .bg(if is_ncm { rgb(0xfee2e2) } else { rgb(0xe0e7ff) })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            ThemeIcon::new(if is_ncm {
                                                ThemeIconSlot::NavigationCloud
                                            } else {
                                                ThemeIconSlot::NavigationPlugin
                                            })
                                            .size(px(22.0))
                                            .color(
                                                if is_ncm { rgb(0xef4444) } else { rgb(0x4f46e5) },
                                            ),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(5.0))
                                        .min_w_0()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .text_size(px(15.0))
                                                        .font_weight(FontWeight::BOLD)
                                                        .text_color(pal.fg)
                                                        .child(p.name.clone()),
                                                )
                                                .child(hub_badge(
                                                    format!("v{}", p.version),
                                                    HubBadgeTone::Neutral,
                                                    pal,
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(pal.fg_muted)
                                                .child(p.author.clone()),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .gap(px(5.0))
                                                .children(p.types.iter().map(|t| {
                                                    hub_badge(
                                                        t.to_ascii_uppercase(),
                                                        HubBadgeTone::Accent,
                                                        pal,
                                                    )
                                                }))
                                                .when_some(
                                                    extras.and_then(|x| x.compatibility_badge.clone()),
                                                    |row, badge| {
                                                        row.child(hub_badge(
                                                            badge,
                                                            HubBadgeTone::Info,
                                                            pal,
                                                        ))
                                                    },
                                                ),
                                        ),
                                ),
                        )
                        .when(p.built_in, |this| {
                            this.child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(pal.fg_muted)
                                    .child(l(locale, "系统内置", "Built-in")),
                            )
                        }),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(pal.fg_muted)
                        .child(p.description.clone()),
                )
                .when_some(
                    extras.filter(|_| !pal.embedded).and_then(|x| x.compatibility_note.clone()),
                    |this, note| {
                        this.child(
                            div()
                                .px(px(10.0))
                                .py(px(6.0))
                                .rounded(pal.radius_sm)
                                .bg(pal.subtle_bg)
                                .text_size(px(11.5))
                                .text_color(pal.fg_muted)
                                .child(note),
                        )
                    },
                )
                .when_some(p.error.clone(), |this, err| {
                    this.child(hub_banner(err, true, pal))
                })
                .child(
                    div()
                        .pt(px(12.0))
                        .border_t_1()
                        .border_color(pal.card_border)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(plugin_modals::record_plugin_audit(
                                    format!("plug-sw-{}", p.id),
                                    BohrSwitch::new(format!("plug-sw-{i}"), p.enabled).on_toggle(
                                        move |next, _, _| {
                                            b_t.emit(&PluginAction::TogglePluginEnabled {
                                                plugin_id: pid_t.clone(),
                                                enabled: next,
                                            });
                                        },
                                    ),
                                ))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(pal.fg_muted)
                                        .child(if p.status == "failed" {
                                            l(locale, "启动失败", "Failed to Start")
                                        } else if p.enabled {
                                            l(locale, "已启用", "Enabled")
                                        } else {
                                            l(locale, "已禁用", "Disabled")
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .gap(px(6.0))
                                .when(show_experience, |this| {
                                    this.child(plugin_modals::record_plugin_audit(
                                        format!("plug-exp-{}", p.id),
                                        BohrButton::new(
                                            format!("plug-exp-{i}"),
                                            l(locale, "打开界面", "Open UI"),
                                        )
                                            .size(BohrButtonSize::Sm)
                                            .variant(BohrButtonVariant::Soft)
                                            .on_click(move |_, _, _| {
                                                b_e.emit(&PluginAction::OpenPluginExperience(
                                                    pid_e.clone(),
                                                ));
                                            }),
                                    ))
                                })
                                .when(p.has_settings, |this| {
                                    this.child(plugin_modals::record_plugin_audit(
                                        format!("plug-set-{}", p.id),
                                        BohrButton::new(
                                            format!("plug-set-{i}"),
                                            l(locale, "设置", "Settings"),
                                        )
                                            .size(BohrButtonSize::Sm)
                                            .variant(BohrButtonVariant::Secondary)
                                            .on_click(move |_, _, _| {
                                                b_s.emit(&PluginAction::OpenPluginSettings(
                                                    pid_s.clone(),
                                                 ));
                                            }),
                                    ))
                                })
                                .child(plugin_modals::record_plugin_audit(
                                    format!("plug-log-{}", p.id),
                                    BohrButton::new(
                                        format!("plug-log-{i}"),
                                        l(locale, "日志", "Logs"),
                                    )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Ghost)
                                        .on_click(move |_, _, _| {
                                            b_l.emit(&PluginAction::OpenPluginLogs(pid_l.clone()));
                                        }),
                                ))
                                .when(!p.built_in, |this| {
                                    this.child(plugin_modals::record_plugin_audit(
                                        format!("plug-del-{}", p.id),
                                        BohrButton::new(
                                            format!("plug-del-{i}"),
                                            l(locale, "卸载", "Uninstall"),
                                        )
                                            .size(BohrButtonSize::Sm)
                                            .variant(BohrButtonVariant::Danger)
                                            .on_click(move |_, _, _| {
                                                b_u.emit(&PluginAction::UninstallPlugin(
                                                    pid_u.clone(),
                                                ));
                                            }),
                                    ))
                                }),
                        ),
                )
        }))
        .into_any_element()
}

fn render_market_plugins(
    model: &PluginPageModel,
    overlay: &PluginOverlayState,
    actions: &PluginActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let entries = filter_market_plugins(model);
    let total_entries = entries.len();
    let visible_limit = overlay.visible_market_limit.max(1);
    let visible_entries: Vec<&MarketPluginItem> =
        entries.into_iter().take(visible_limit).collect();
    let has_more = total_entries > visible_entries.len();

    let cat_pills = div().flex().flex_wrap().gap(px(6.0)).children(
        PluginCategoryFilter::all()
            .into_iter()
            .enumerate()
            .map(|(i, cat)| {
                let active = model.category_filter == cat;
                let bus = actions.clone();
                BohrButton::new(format!("mkt-cat-{i}"), cat.label_for(locale))
                    .size(BohrButtonSize::Sm)
                    .variant(if active {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Secondary
                    })
                    .on_click(move |_, _, _| bus.emit(&PluginAction::SetCategory(cat)))
            }),
    );

    let mut authors = BTreeSet::new();
    for item in &model.market {
        if !item.author.trim().is_empty() {
            authors.insert(item.author.clone());
        }
    }
    let author_pills = (!authors.is_empty()).then(|| {
        let bus_all_a = actions.clone();
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .child(
                BohrButton::new("mkt-auth-all", l(locale, "全部作者", "All Authors"))
                    .size(BohrButtonSize::Sm)
                    .variant(if model.author_filter.is_empty() {
                        BohrButtonVariant::Soft
                    } else {
                        BohrButtonVariant::Ghost
                    })
                    .on_click(move |_, _, _| {
                        bus_all_a.emit(&PluginAction::SetAuthor(String::new()))
                    }),
            )
            .children(authors.into_iter().enumerate().map(|(ai, auth)| {
                let active = model.author_filter == auth;
                let a_val = auth.clone();
                let bus = actions.clone();
                BohrButton::new(format!("mkt-auth-{ai}"), auth)
                    .size(BohrButtonSize::Sm)
                    .variant(if active {
                        BohrButtonVariant::Soft
                    } else {
                        BohrButtonVariant::Ghost
                    })
                    .on_click(move |_, _, _| bus.emit(&PluginAction::SetAuthor(a_val.clone())))
            }))
    });

    let index_banner = model.index_status.as_ref().map(|idx| {
        hub_card(pal).p(px(12.0)).child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.fg)
                                .child(if locale.is_en() {
                                    format!("Index Source: {} ({})", idx.source_label, idx.source_url)
                                } else {
                                    format!("索引来源：{} ({})", idx.source_label, idx.source_url)
                                }),
                        )
                        .when_some(idx.last_fetched_at.clone(), |d, ts| {
                            d.child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(pal.fg_muted)
                                    .child(if locale.is_en() {
                                        format!("Last synced: {ts}")
                                    } else {
                                        format!("最近同步：{ts}")
                                    }),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .child({
                            let (badge_label, badge_tone) = if idx.origin_verified {
                                (
                                    l(locale, "官方来源已验证", "Official Verified Source"),
                                    HubBadgeTone::Success,
                                )
                            } else if idx.source_url.contains("127.0.0.1")
                                || idx.source_url.contains("localhost")
                                || idx.source_url.contains("[::1]")
                            {
                                (
                                    l(locale, "自定义测试索引", "Custom Test Index"),
                                    HubBadgeTone::Warning,
                                )
                            } else {
                                (l(locale, "自定义来源", "Custom Source"), HubBadgeTone::Warning)
                            };
                            hub_badge(badge_label, badge_tone, pal)
                        })
                        .when(idx.stale, |this| {
                            this.child(hub_badge(
                                l(locale, "回退缓存", "Cached Fallback"),
                                HubBadgeTone::Warning,
                                pal,
                            ))
                        })
                        .when(idx.expired, |this| {
                            this.child(hub_badge(
                                l(locale, "索引过期", "Index Expired"),
                                HubBadgeTone::Danger,
                                pal,
                            ))
                        }),
                ),
        )
    });

    let b_more = actions.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .when_some(index_banner, |this, el| this.child(el))
        .child(cat_pills)
        .when_some(author_pills, |this, el| this.child(el))
        .child(if visible_entries.is_empty() {
            hub_empty_state(
                ThemeIconSlot::NavigationPlugin,
                l(
                    locale,
                    "没有符合筛选条件的扩展",
                    "No extensions match your filter",
                ),
                l(
                    locale,
                    "切换分类标签或调整搜索关键字再试",
                    "Try a different category or search keyword",
                ),
                None,
                pal,
            )
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(
                    div()
                        .grid()
                        .grid_cols(if pal.embedded { 1 } else { 2 })
                        .gap(px(14.0))
                        .children(visible_entries.into_iter().enumerate().map(|(i, item)| {
                            render_market_plugin_card(
                                i,
                                item,
                                model.busy_ids.contains(&item.id),
                                actions,
                                locale,
                                pal,
                            )
                        })),
                )
                .when(has_more, |d| {
                    d.child(
                        div().flex().justify_center().child(
                            plugin_modals::record_plugin_audit(
                                "plug-market-load-more",
                                BohrButton::new(
                                    "plug-market-load-more-btn",
                                    if locale.is_en() {
                                        format!(
                                            "Load More (+40 · {} left)",
                                            total_entries.saturating_sub(visible_limit)
                                        )
                                    } else {
                                        format!(
                                            "加载更多 (+40 · 剩余 {} 项)",
                                            total_entries.saturating_sub(visible_limit)
                                        )
                                    },
                                )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Secondary)
                                .on_click(move |_, _, _| {
                                    b_more.emit(&PluginAction::LoadMoreMarket);
                                }),
                            ),
                        ),
                    )
                })
                .into_any_element()
        })
        .into_any_element()
}

fn render_market_plugin_card(
    i: usize,
    item: &MarketPluginItem,
    busy: bool,
    actions: &PluginActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let trust_tone = match item.trust_tone {
        PluginTrustTone::Verified | PluginTrustTone::Pinned => HubBadgeTone::Success,
        PluginTrustTone::Community => HubBadgeTone::Info,
        PluginTrustTone::Unverified => HubBadgeTone::Warning,
    };
    let pid = item.id.clone();
    let bus = actions.clone();
    let fp_short = item
        .key_fingerprint_sha256
        .as_deref()
        .map(|s| s.chars().take(12).collect::<String>())
        .unwrap_or_else(|| l(locale, "无指纹", "No Fingerprint").to_string());

    let btn_label = match item.install_state.as_str() {
        "installed" => l(locale, "已安装", "Installed"),
        "built-in-blocked" => l(locale, "系统内置", "Built-in"),
        "update-available" => {
            if busy {
                l(locale, "更新中…", "Updating…")
            } else {
                l(locale, "更新", "Update")
            }
        }
        "incompatible" => l(locale, "不兼容", "Incompatible"),
        _ => {
            if busy {
                l(locale, "校验中…", "Verifying…")
            } else {
                l(locale, "获取", "Get")
            }
        }
    };
    let can_click = matches!(
        item.install_state.as_str(),
        "not-installed" | "available" | "update-available"
    ) && !busy;

    hub_card(pal)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(item.name.clone()),
                        )
                        .child(hub_badge(
                            format!("v{}", item.version),
                            HubBadgeTone::Neutral,
                            pal,
                        )),
                )
                .child(plugin_modals::record_plugin_audit(
                    format!("mkt-inst-{}", item.id),
                    BohrButton::new(format!("mkt-inst-{i}-{}", item.id), btn_label)
                        .size(BohrButtonSize::Sm)
                        .variant(if can_click {
                            BohrButtonVariant::Primary
                        } else {
                            BohrButtonVariant::Secondary
                        })
                        .disabled(!can_click)
                        .on_click(move |_, _, _| {
                            bus.emit(&PluginAction::InstallFromMarket(pid.clone()));
                        }),
                )),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(pal.fg_muted)
                .child(item.description.clone()),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.0))
                .child(hub_badge(
                    format!(
                        "{}{} · {fp_short}",
                        l(locale, "签名 ", "Signature "),
                        item.signature_status
                    ),
                    trust_tone,
                    pal,
                ))
                .children(
                    item.types
                        .iter()
                        .map(|t| hub_badge(t.clone(), HubBadgeTone::Accent, pal)),
                ),
        )
        .into_any_element()
}

fn render_plugin_updates(
    updates: &[&MarketPluginItem],
    model: &PluginPageModel,
    actions: &PluginActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    if updates.is_empty() {
        return hub_empty_state(
            ThemeIconSlot::LibrarySelected,
            l(locale, "所有扩展均为最新版本", "All Extensions Up to Date"),
            l(
                locale,
                "稍后可通过“刷新市场”重新检查签名更新",
                "Check again later by clicking \"Refresh Market\"",
            ),
            None,
            pal,
        );
    }
    let bus_all = actions.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            hub_card(pal).child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(pal.fg)
                            .child(if locale.is_en() {
                                format!("{} updates available", updates.len())
                            } else {
                                format!("发现 {} 个可用更新", updates.len())
                            }),
                    )
                    .child(
                        BohrButton::new("plug-upd-all", l(locale, "全部更新", "Update All"))
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Primary)
                            .on_click(move |_, _, _| bus_all.emit(&PluginAction::UpdateAllPlugins)),
                    ),
            ),
        )
        .child(
            div()
                .grid()
                .grid_cols(2)
                .gap(px(14.0))
                .children(updates.iter().enumerate().map(|(i, item)| {
                    render_market_plugin_card(
                        i,
                        item,
                        model.busy_ids.contains(&item.id),
                        actions,
                        locale,
                        pal,
                    )
                })),
        )
        .into_any_element()
}

// ============================================================================
// 7. DeclarativeExperienceRenderer (All 21 ExperienceUiSchema Widgets)
// ============================================================================

pub const EXPERIENCE_MAX_TREE_DEPTH: usize = 16;
pub const EXPERIENCE_MAX_TREE_NODES: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ExperienceWidgetTone {
    Default,
    Muted,
    Accent,
    Success,
    Warning,
    Danger,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ExperienceAxisAlign {
    Start,
    Center,
    End,
    Stretch,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ExperienceAxisJustify {
    Start,
    Center,
    End,
    SpaceBetween,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExperienceSelectOption {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExperienceTabPane {
    pub id: String,
    pub label: String,
    pub content: Box<ExperienceUiWidget>,
}

/// Complete declarative widget tree matching `twilight_plugins::experience::ExperienceUiSchema` v1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExperienceUiDocument {
    pub version: u32,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub state: BTreeMap<String, Value>,
    pub root: ExperienceUiWidget,
}

impl ExperienceUiDocument {
    /// Parses & validates a JSON `ExperienceUiSchema` v1 document with depth/node limits.
    pub fn from_json(value: &Value) -> Result<Self, String> {
        let doc: Self = serde_json::from_value(value.clone())
            .map_err(|e| format!("invalid ExperienceUiSchema JSON: {e}"))?;
        doc.validate()?;
        Ok(doc)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!(
                "unsupported ExperienceUiSchema version {}",
                self.version
            ));
        }
        let mut count = 0usize;
        validate_experience_widget(&self.root, 1, &mut count)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ExperienceUiWidget {
    Column {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        gap: Option<u16>,
        #[serde(default)]
        padding: Option<u16>,
        #[serde(default)]
        align: Option<ExperienceAxisAlign>,
        #[serde(default)]
        justify: Option<ExperienceAxisJustify>,
        #[serde(default)]
        children: Vec<ExperienceUiWidget>,
    },
    Row {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        gap: Option<u16>,
        #[serde(default)]
        padding: Option<u16>,
        #[serde(default)]
        align: Option<ExperienceAxisAlign>,
        #[serde(default)]
        justify: Option<ExperienceAxisJustify>,
        #[serde(default)]
        wrap: bool,
        #[serde(default)]
        children: Vec<ExperienceUiWidget>,
    },
    Grid {
        #[serde(default)]
        id: Option<String>,
        columns: u16,
        #[serde(default)]
        gap: Option<u16>,
        #[serde(default)]
        padding: Option<u16>,
        #[serde(default)]
        children: Vec<ExperienceUiWidget>,
    },
    Stack {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        padding: Option<u16>,
        #[serde(default)]
        children: Vec<ExperienceUiWidget>,
    },
    Card {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        subtitle: Option<String>,
        #[serde(default)]
        padding: Option<u16>,
        #[serde(default)]
        tone: Option<ExperienceWidgetTone>,
        #[serde(default)]
        children: Vec<ExperienceUiWidget>,
    },
    ScrollView {
        #[serde(default)]
        id: Option<String>,
        #[serde(default, alias = "maxHeight")]
        max_height: Option<u16>,
        child: Box<ExperienceUiWidget>,
    },
    VirtualList {
        #[serde(default)]
        id: Option<String>,
        #[serde(alias = "bindItems")]
        bind_items: String,
        #[serde(default, alias = "itemHeight")]
        item_height: Option<u16>,
        #[serde(default, alias = "maxItems")]
        max_items: Option<u32>,
        #[serde(default, alias = "emptyText")]
        empty_text: Option<String>,
        #[serde(alias = "itemTemplate")]
        item_template: Box<ExperienceUiWidget>,
    },
    Text {
        #[serde(default)]
        id: Option<String>,
        value: String,
        #[serde(default, alias = "bindKey")]
        bind_key: Option<String>,
        #[serde(default)]
        size: Option<u16>,
        #[serde(default)]
        bold: bool,
        #[serde(default)]
        tone: Option<ExperienceWidgetTone>,
        #[serde(default)]
        truncate: bool,
    },
    Icon {
        #[serde(default)]
        id: Option<String>,
        name: String,
        #[serde(default)]
        size: Option<u16>,
        #[serde(default)]
        tone: Option<ExperienceWidgetTone>,
    },
    Badge {
        #[serde(default)]
        id: Option<String>,
        label: String,
        #[serde(default)]
        tone: Option<ExperienceWidgetTone>,
    },
    CoverImage {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        src: Option<String>,
        #[serde(default, alias = "bindKey")]
        bind_key: Option<String>,
        #[serde(default)]
        width: Option<u16>,
        #[serde(default)]
        height: Option<u16>,
        #[serde(default)]
        radius: Option<u16>,
    },
    Button {
        #[serde(default)]
        id: Option<String>,
        label: String,
        #[serde(alias = "actionId")]
        action_id: String,
        #[serde(default)]
        icon: Option<String>,
        #[serde(default)]
        tone: Option<ExperienceWidgetTone>,
        #[serde(default)]
        disabled: bool,
        #[serde(default)]
        payload: Option<Value>,
    },
    Toggle {
        #[serde(default)]
        id: Option<String>,
        label: String,
        #[serde(alias = "bindKey")]
        bind_key: String,
        #[serde(default, alias = "actionId")]
        action_id: Option<String>,
        #[serde(default)]
        checked: bool,
        #[serde(default)]
        disabled: bool,
    },
    Slider {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        label: Option<String>,
        #[serde(alias = "bindKey")]
        bind_key: String,
        #[serde(default, alias = "actionId")]
        action_id: Option<String>,
        min: f64,
        max: f64,
        #[serde(default)]
        step: Option<f64>,
        value: f64,
        #[serde(default)]
        disabled: bool,
    },
    TextInput {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        placeholder: Option<String>,
        #[serde(alias = "bindKey")]
        bind_key: String,
        #[serde(default, alias = "submitActionId")]
        submit_action_id: Option<String>,
        #[serde(default)]
        secret: bool,
        #[serde(default)]
        disabled: bool,
    },
    Select {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        label: Option<String>,
        #[serde(alias = "bindKey")]
        bind_key: String,
        #[serde(default, alias = "actionId")]
        action_id: Option<String>,
        options: Vec<ExperienceSelectOption>,
        #[serde(default)]
        disabled: bool,
    },
    Tabs {
        #[serde(default)]
        id: Option<String>,
        #[serde(alias = "bindKey")]
        bind_key: String,
        #[serde(default, alias = "actionId")]
        action_id: Option<String>,
        tabs: Vec<ExperienceTabPane>,
    },
    Progress {
        #[serde(default)]
        id: Option<String>,
        value: f64,
        #[serde(default)]
        max: Option<f64>,
        #[serde(default, alias = "bindKey")]
        bind_key: Option<String>,
        #[serde(default)]
        label: Option<String>,
    },
    Spacer {
        #[serde(default)]
        size: Option<u16>,
        #[serde(default)]
        flex: bool,
    },
    Divider {
        #[serde(default)]
        vertical: bool,
    },
    ShaderSlot {
        #[serde(default)]
        id: Option<String>,
        #[serde(alias = "effectId")]
        effect_id: String,
        #[serde(default)]
        width: Option<u16>,
        #[serde(default)]
        height: Option<u16>,
        #[serde(default)]
        uniforms: BTreeMap<String, f32>,
    },
}

fn validate_experience_widget(
    w: &ExperienceUiWidget,
    depth: usize,
    total_nodes: &mut usize,
) -> Result<(), String> {
    if depth > EXPERIENCE_MAX_TREE_DEPTH {
        return Err(format!(
            "ExperienceUiSchema depth > {EXPERIENCE_MAX_TREE_DEPTH}"
        ));
    }
    *total_nodes += 1;
    if *total_nodes > EXPERIENCE_MAX_TREE_NODES {
        return Err(format!(
            "ExperienceUiSchema nodes > {EXPERIENCE_MAX_TREE_NODES}"
        ));
    }
    match w {
        ExperienceUiWidget::Column { children, .. }
        | ExperienceUiWidget::Row { children, .. }
        | ExperienceUiWidget::Grid { children, .. }
        | ExperienceUiWidget::Stack { children, .. }
        | ExperienceUiWidget::Card { children, .. } => {
            for c in children {
                validate_experience_widget(c, depth + 1, total_nodes)?;
            }
        }
        ExperienceUiWidget::ScrollView { child, .. } => {
            validate_experience_widget(child, depth + 1, total_nodes)?;
        }
        ExperienceUiWidget::VirtualList {
            bind_items,
            item_template,
            ..
        } => {
            if bind_items.trim().is_empty() {
                return Err("VirtualList bindItems cannot be empty".to_string());
            }
            validate_experience_widget(item_template, depth + 1, total_nodes)?;
        }
        ExperienceUiWidget::Tabs { tabs, .. } => {
            for pane in tabs {
                validate_experience_widget(&pane.content, depth + 1, total_nodes)?;
            }
        }
        ExperienceUiWidget::Button { action_id, .. } if action_id.trim().is_empty() => {
            return Err("Button actionId cannot be empty".to_string());
        }
        _ => {}
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExperienceUiEvent {
    Action {
        action_id: String,
        payload: Option<Value>,
    },
    StateChange {
        bind_key: String,
        value: Value,
        action_id: Option<String>,
    },
}

pub type ExperienceUiActions = ActionBus<ExperienceUiEvent>;

fn map_experience_icon(name: &str) -> ThemeIconSlot {
    match name.trim() {
        "navigation.home" | "home" => ThemeIconSlot::NavigationHome,
        "navigation.songs" | "music" => ThemeIconSlot::NavigationSongs,
        "navigation.artists" | "artist" => ThemeIconSlot::NavigationArtists,
        "navigation.albums" | "album" => ThemeIconSlot::NavigationAlbums,
        "navigation.playlists" | "playlist" => ThemeIconSlot::NavigationPlaylists,
        "navigation.radio" | "radio" => ThemeIconSlot::NavigationRadio,
        "navigation.plugin" | "plugin" => ThemeIconSlot::NavigationPlugin,
        "navigation.settings" | "settings" => ThemeIconSlot::NavigationSettings,
        "navigation.search" | "search" => ThemeIconSlot::NavigationSearch,
        "navigation.refresh" | "refresh" => ThemeIconSlot::NavigationRefresh,
        "playback.play" | "play" => ThemeIconSlot::PlaybackPlay,
        "playback.pause" | "pause" => ThemeIconSlot::PlaybackPause,
        "playback.next" | "next" => ThemeIconSlot::PlaybackNext,
        "playback.previous" | "previous" => ThemeIconSlot::PlaybackPrevious,
        "playback.favorite" | "favorite" => ThemeIconSlot::PlaybackFavorite,
        "library.add" | "add" => ThemeIconSlot::LibraryAdd,
        _ => ThemeIconSlot::NavigationPlugin,
    }
}

fn map_experience_tone(tone: &Option<ExperienceWidgetTone>) -> HubBadgeTone {
    match tone.as_ref().unwrap_or(&ExperienceWidgetTone::Default) {
        ExperienceWidgetTone::Default | ExperienceWidgetTone::Muted => HubBadgeTone::Neutral,
        ExperienceWidgetTone::Accent => HubBadgeTone::Accent,
        ExperienceWidgetTone::Success => HubBadgeTone::Success,
        ExperienceWidgetTone::Warning => HubBadgeTone::Warning,
        ExperienceWidgetTone::Danger => HubBadgeTone::Danger,
    }
}

fn apply_axis_alignment(
    mut d: gpui::Div,
    align: &Option<ExperienceAxisAlign>,
    justify: &Option<ExperienceAxisJustify>,
) -> gpui::Div {
    if let Some(a) = align {
        d = match a {
            ExperienceAxisAlign::Start => d.items_start(),
            ExperienceAxisAlign::Center => d.items_center(),
            ExperienceAxisAlign::End => d.items_end(),
            ExperienceAxisAlign::Stretch => d.items_stretch(),
        };
    }
    if let Some(j) = justify {
        d = match j {
            ExperienceAxisJustify::Start => d.justify_start(),
            ExperienceAxisJustify::Center => d.justify_center(),
            ExperienceAxisJustify::End => d.justify_end(),
            ExperienceAxisJustify::SpaceBetween => d.justify_between(),
        };
    }
    d
}

/// Resolves virtual list item slice from `doc.state[bind_items]`, capping at `max_items`.
pub fn resolve_virtual_list_items<'a>(
    state: &'a BTreeMap<String, Value>,
    bind_items: &str,
    max_items: Option<u32>,
) -> Vec<&'a Value> {
    let Some(Value::Array(arr)) = lookup_state_path(state, bind_items) else {
        return Vec::new();
    };
    let cap = max_items.unwrap_or(500) as usize;
    arr.iter().take(cap).collect()
}

/// Renders an [`ExperienceUiDocument`] (`ExperienceUiSchema` v1) natively in GPUI without WebView2.
#[derive(Clone, IntoElement)]
pub struct DeclarativeExperienceRenderer {
    pub plugin_id: String,
    pub document: Option<ExperienceUiDocument>,
    pub raw_error: Option<String>,
    pub actions: ExperienceUiActions,
}

impl DeclarativeExperienceRenderer {
    pub fn from_document(
        plugin_id: impl Into<String>,
        document: ExperienceUiDocument,
        actions: ExperienceUiActions,
    ) -> Self {
        Self {
            plugin_id: plugin_id.into(),
            document: Some(document),
            raw_error: None,
            actions,
        }
    }

    pub fn from_json(
        plugin_id: impl Into<String>,
        json: &Value,
        actions: ExperienceUiActions,
    ) -> Self {
        match ExperienceUiDocument::from_json(json) {
            Ok(doc) => Self::from_document(plugin_id, doc, actions),
            Err(err) => Self {
                plugin_id: plugin_id.into(),
                document: None,
                raw_error: Some(err),
                actions,
            },
        }
    }
}

impl RenderOnce for DeclarativeExperienceRenderer {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = HubPalette::resolve(cx);
        let locale = ActiveLocaleState::current(cx);
        if let Some(err) = self.raw_error {
            return hub_banner(
                if locale.is_en() {
                    format!("Unable to render extension declarative UI: {err}")
                } else {
                    format!("无法渲染扩展声明式界面：{err}")
                },
                true,
                &pal,
            );
        }
        let Some(doc) = self.document else {
            return hub_empty_state(
                ThemeIconSlot::NavigationPlugin,
                l(locale, "扩展尚未提供界面树", "Extension Has Not Provided a UI Tree"),
                l(
                    locale,
                    "请在插件激活状态 emit ExperienceUiSchema v1 JSON",
                    "Emit ExperienceUiSchema v1 JSON while the plugin is active",
                ),
                None,
                &pal,
            );
        };
        if let Err(err) = doc.validate() {
            return hub_banner(
                if locale.is_en() {
                    format!("UI tree validation failed: {err}")
                } else {
                    format!("界面树校验失败：{err}")
                },
                true,
                &pal,
            );
        }
        let mut node_counter = 0usize;
        let rendered = render_experience_node(
            &doc.root,
            &doc.state,
            &self.plugin_id,
            &mut node_counter,
            &self.actions,
            window,
            cx,
            &pal,
        );

        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .w_full()
            .when_some(doc.title, |this, title| {
                this.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(18.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(title),
                        )
                        .child(hub_badge(
                            "Native GPUI Schema v1",
                            HubBadgeTone::Accent,
                            &pal,
                        )),
                )
            })
            .child(rendered)
            .into_any_element()
    }
}

fn render_experience_node(
    widget: &ExperienceUiWidget,
    state: &BTreeMap<String, Value>,
    ns: &str,
    counter: &mut usize,
    actions: &ExperienceUiActions,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> AnyElement {
    let idx = *counter;
    *counter += 1;

    match widget {
        ExperienceUiWidget::Column {
            gap,
            padding,
            align,
            justify,
            children,
            ..
        } => {
            let mut box_div = div()
                .flex()
                .flex_col()
                .gap(px(f32::from(gap.unwrap_or(8))))
                .when_some(*padding, |d, p| d.p(px(f32::from(p))));
            box_div = apply_axis_alignment(box_div, align, justify);
            box_div
                .children(children.iter().map(|c| {
                    render_experience_node(c, state, ns, counter, actions, window, cx, pal)
                }))
                .into_any_element()
        }
        ExperienceUiWidget::Row {
            gap,
            padding,
            align,
            justify,
            wrap,
            children,
            ..
        } => {
            let mut box_div = div()
                .flex()
                .gap(px(f32::from(gap.unwrap_or(8))))
                .when(*wrap, |d| d.flex_wrap())
                .when_some(*padding, |d, p| d.p(px(f32::from(p))));
            box_div = apply_axis_alignment(box_div, align, justify);
            box_div
                .children(children.iter().map(|c| {
                    render_experience_node(c, state, ns, counter, actions, window, cx, pal)
                }))
                .into_any_element()
        }
        ExperienceUiWidget::Grid {
            columns,
            gap,
            padding,
            children,
            ..
        } => {
            div()
                .grid()
                .grid_cols((*columns).clamp(1, 8))
                .gap(px(f32::from(gap.unwrap_or(10))))
                .when_some(*padding, |d, p| d.p(px(f32::from(p))))
                .children(children.iter().map(|c| {
                    render_experience_node(c, state, ns, counter, actions, window, cx, pal)
                }))
                .into_any_element()
        }
        ExperienceUiWidget::Stack {
            padding, children, ..
        } => {
            div()
                .relative()
                .when_some(*padding, |d, p| d.p(px(f32::from(p))))
                .children(children.iter().map(|c| {
                    render_experience_node(c, state, ns, counter, actions, window, cx, pal)
                }))
                .into_any_element()
        }
        ExperienceUiWidget::Card {
            title,
            subtitle,
            padding,
            tone,
            children,
            ..
        } => {
            let border = match map_experience_tone(tone) {
                HubBadgeTone::Accent => pal.primary_line,
                HubBadgeTone::Danger => pal.danger.opacity(0.35),
                HubBadgeTone::Success => pal.success.opacity(0.35),
                _ => pal.card_border,
            };
            hub_card(pal)
                .p(px(f32::from(padding.unwrap_or(14))))
                .border_color(border)
                .when_some(title.clone(), |d, t| {
                    d.child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(pal.fg)
                            .child(t),
                    )
                })
                .when_some(subtitle.clone(), |d, s| {
                    d.child(div().text_size(px(12.0)).text_color(pal.fg_muted).child(s))
                })
                .children(children.iter().map(|c| {
                    render_experience_node(c, state, ns, counter, actions, window, cx, pal)
                }))
                .into_any_element()
        }
        ExperienceUiWidget::ScrollView {
            max_height, child, ..
        } => {
            let handle_ent = window.use_keyed_state(
                ElementId::Name(SharedString::from(format!("exp-sv-{ns}-{idx}"))),
                cx,
                |_, _| ScrollHandle::new(),
            );
            let h = handle_ent.read(cx).clone();
            let inner = render_experience_node(child, state, ns, counter, actions, window, cx, pal);
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "exp-sv-box-{ns}-{idx}"
                ))))
                .w_full()
                .when_some(*max_height, |d, mh| d.max_h(px(f32::from(mh))))
                .overflow_y_scroll()
                .track_scroll(&h)
                .child(inner)
                .into_any_element()
        }
        ExperienceUiWidget::VirtualList {
            bind_items,
            max_items,
            empty_text,
            item_template,
            ..
        } => {
            let locale = ActiveLocaleState::current(cx);
            let items = resolve_virtual_list_items(state, bind_items, *max_items);
            if items.is_empty() {
                return div()
                    .text_size(px(12.0))
                    .text_color(pal.fg_muted)
                    .child(
                        empty_text
                            .clone()
                            .unwrap_or_else(|| l(locale, "暂无项目", "No items").to_string()),
                    )
                    .into_any_element();
            }
            let mut col = div().flex().flex_col().gap(px(6.0));
            for item_val in items {
                let mut row_state = state.clone();
                row_state.insert("$item".to_string(), item_val.clone());
                col = col.child(render_experience_node(
                    item_template,
                    &row_state,
                    ns,
                    counter,
                    actions,
                    window,
                    cx,
                    pal,
                ));
            }
            col.into_any_element()
        }
        ExperienceUiWidget::Text {
            value,
            bind_key,
            size: font_px,
            bold,
            tone,
            truncate,
            ..
        } => {
            let text = resolve_bound_text(value, bind_key.as_deref(), state);
            let color = match tone.as_ref().unwrap_or(&ExperienceWidgetTone::Default) {
                ExperienceWidgetTone::Muted => pal.fg_muted,
                ExperienceWidgetTone::Accent => pal.primary,
                ExperienceWidgetTone::Success => pal.success,
                ExperienceWidgetTone::Warning => pal.warning,
                ExperienceWidgetTone::Danger => pal.danger,
                ExperienceWidgetTone::Default => pal.fg,
            };
            div()
                .text_size(px(f32::from(font_px.unwrap_or(13))))
                .font_weight(if *bold {
                    FontWeight::BOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(color)
                .when(*truncate, |d| d.text_ellipsis())
                .child(text)
                .into_any_element()
        }
        ExperienceUiWidget::Icon {
            name,
            size: sz,
            tone,
            ..
        } => {
            let (_, color, _) = pal.tone_color(map_experience_tone(tone));
            ThemeIcon::new(map_experience_icon(name))
                .size(px(f32::from(sz.unwrap_or(16))))
                .color(if tone.is_some() { color } else { pal.fg })
                .into_any_element()
        }
        ExperienceUiWidget::Badge { label, tone, .. } => {
            hub_badge(label.clone(), map_experience_tone(tone), pal)
        }
        ExperienceUiWidget::CoverImage {
            src,
            bind_key,
            width,
            height,
            radius,
            ..
        } => {
            let url = bind_key
                .as_deref()
                .and_then(|k| lookup_state_path(state, k))
                .and_then(|v| v.as_str())
                .map(ToString::to_string)
                .or_else(|| src.clone());
            let side = f32::from(width.or(*height).unwrap_or(48));
            CoverImg::new(url, px(side), px(f32::from(radius.unwrap_or(8)))).into_any_element()
        }
        ExperienceUiWidget::Button {
            label,
            action_id,
            icon,
            tone,
            disabled,
            payload,
            ..
        } => {
            let variant = match tone.as_ref().unwrap_or(&ExperienceWidgetTone::Default) {
                ExperienceWidgetTone::Accent => BohrButtonVariant::Primary,
                ExperienceWidgetTone::Danger => BohrButtonVariant::Danger,
                _ => BohrButtonVariant::Secondary,
            };
            let aid = action_id.clone();
            let pl = payload.clone();
            let bus = actions.clone();
            let mut btn = BohrButton::new(format!("exp-btn-{ns}-{idx}"), label.clone())
                .size(BohrButtonSize::Sm)
                .variant(variant)
                .disabled(*disabled)
                .on_click(move |_, _, _| {
                    bus.emit(&ExperienceUiEvent::Action {
                        action_id: aid.clone(),
                        payload: pl.clone(),
                    });
                });
            if let Some(ic) = icon {
                btn = btn.icon(map_experience_icon(ic));
            }
            btn.into_any_element()
        }
        ExperienceUiWidget::Toggle {
            label,
            bind_key,
            action_id,
            checked,
            disabled,
            ..
        } => {
            let val = lookup_state_path(state, bind_key)
                .and_then(Value::as_bool)
                .unwrap_or(*checked);
            let bk = bind_key.clone();
            let aid = action_id.clone();
            let bus = actions.clone();
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(pal.fg)
                        .child(label.clone()),
                )
                .child(
                    BohrSwitch::new(format!("exp-sw-{ns}-{idx}"), val)
                        .disabled(*disabled)
                        .on_toggle(move |next, _, _| {
                            bus.emit(&ExperienceUiEvent::StateChange {
                                bind_key: bk.clone(),
                                value: Value::Bool(next),
                                action_id: aid.clone(),
                            });
                        }),
                )
                .into_any_element()
        }
        ExperienceUiWidget::Slider {
            label,
            bind_key,
            action_id,
            min,
            max,
            step,
            value,
            disabled,
            ..
        } => {
            let cur = lookup_state_path(state, bind_key)
                .and_then(Value::as_f64)
                .unwrap_or(*value);
            let bk = bind_key.clone();
            let aid = action_id.clone();
            let bus = actions.clone();
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .when_some(label.clone(), |d, lbl| {
                    d.child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(12.0))
                            .text_color(pal.fg_muted)
                            .child(lbl)
                            .child(format!("{cur:.1}")),
                    )
                })
                .child(
                    BohrSlider::new(format!("exp-sl-{ns}-{idx}"), cur, *min, *max)
                        .step(step.unwrap_or(1.0))
                        .disabled(*disabled)
                        .on_change(move |v, _, _, _| {
                            bus.emit(&ExperienceUiEvent::StateChange {
                                bind_key: bk.clone(),
                                value: Value::from(v),
                                action_id: aid.clone(),
                            });
                        }),
                )
                .into_any_element()
        }
        ExperienceUiWidget::TextInput {
            label,
            placeholder,
            bind_key,
            submit_action_id,
            secret,
            disabled,
            ..
        } => {
            let raw_val = lookup_state_path(state, bind_key)
                .map(json_scalar_string)
                .unwrap_or_default();
            let focus = make_focus_handle(&format!("exp-ti-{ns}-{idx}"), window, cx);
            let bk_c = bind_key.clone();
            let bk_s = bind_key.clone();
            let aid_s = submit_action_id.clone();
            let bus_c = actions.clone();
            let bus_s = actions.clone();
            let field_el: AnyElement = if *secret {
                let submit_cb: Option<Arc<dyn Fn(&str, &mut Window, &mut App)>> =
                    Some(Arc::new(move |next: &str, _, _| {
                        bus_s.emit(&ExperienceUiEvent::StateChange {
                            bind_key: bk_s.clone(),
                            value: Value::String(next.to_string()),
                            action_id: aid_s.clone(),
                        });
                    }));
                render_secret_input(
                    format!("exp-in-{ns}-{idx}"),
                    raw_val,
                    placeholder.clone().unwrap_or_default(),
                    *disabled,
                    focus,
                    pal,
                    window,
                    move |next, win, _| {
                        bus_c.emit(&ExperienceUiEvent::StateChange {
                            bind_key: bk_c.clone(),
                            value: Value::String(next),
                            action_id: None,
                        });
                        win.refresh();
                    },
                    submit_cb,
                )
            } else {
                BohrInput::new(format!("exp-in-{ns}-{idx}"), raw_val)
                    .placeholder(placeholder.clone().unwrap_or_default())
                    .disabled(*disabled)
                    .track_focus(focus)
                    .on_change(move |next, win, _| {
                        bus_c.emit(&ExperienceUiEvent::StateChange {
                            bind_key: bk_c.clone(),
                            value: Value::String(next),
                            action_id: None,
                        });
                        win.refresh();
                    })
                    .on_submit(move |next, _, _| {
                        bus_s.emit(&ExperienceUiEvent::StateChange {
                            bind_key: bk_s.clone(),
                            value: Value::String(next.to_string()),
                            action_id: aid_s.clone(),
                        });
                    })
                    .into_any_element()
            };
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .when_some(label.clone(), |d, lbl| {
                    d.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.fg_muted)
                            .child(lbl),
                    )
                })
                .child(field_el)
                .into_any_element()
        }
        ExperienceUiWidget::Select {
            label,
            bind_key,
            action_id,
            options,
            disabled,
            ..
        } => {
            let active_val = lookup_state_path(state, bind_key)
                .map(json_scalar_string)
                .unwrap_or_default();
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .when_some(label.clone(), |d, lbl| {
                    d.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.fg_muted)
                            .child(lbl),
                    )
                })
                .child(div().flex().flex_wrap().gap(px(6.0)).children(
                    options.iter().enumerate().map(|(oi, opt)| {
                        let active = opt.value == active_val;
                        let bk = bind_key.clone();
                        let val = opt.value.clone();
                        let aid = action_id.clone();
                        let bus = actions.clone();
                        BohrButton::new(format!("exp-opt-{ns}-{idx}-{oi}"), opt.label.clone())
                            .size(BohrButtonSize::Sm)
                            .variant(if active {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .disabled(*disabled)
                            .on_click(move |_, _, _| {
                                bus.emit(&ExperienceUiEvent::StateChange {
                                    bind_key: bk.clone(),
                                    value: Value::String(val.clone()),
                                    action_id: aid.clone(),
                                });
                            })
                    }),
                ))
                .into_any_element()
        }
        ExperienceUiWidget::Tabs {
            bind_key,
            action_id,
            tabs,
            ..
        } => {
            let active_tab_id = lookup_state_path(state, bind_key)
                .map(json_scalar_string)
                .filter(|s| !s.is_empty())
                .or_else(|| tabs.first().map(|t| t.id.clone()))
                .unwrap_or_default();
            let active_pane = tabs
                .iter()
                .find(|t| t.id == active_tab_id)
                .or_else(|| tabs.first());
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(tabs.iter().enumerate().map(|(ti, pane)| {
                            let active = pane.id == active_tab_id;
                            let bk = bind_key.clone();
                            let tid = pane.id.clone();
                            let aid = action_id.clone();
                            let bus = actions.clone();
                            BohrButton::new(format!("exp-tab-{ns}-{idx}-{ti}"), pane.label.clone())
                                .size(BohrButtonSize::Sm)
                                .variant(if active {
                                    BohrButtonVariant::Primary
                                } else {
                                    BohrButtonVariant::Ghost
                                })
                                .on_click(move |_, _, _| {
                                    bus.emit(&ExperienceUiEvent::StateChange {
                                        bind_key: bk.clone(),
                                        value: Value::String(tid.clone()),
                                        action_id: aid.clone(),
                                    });
                                })
                        })),
                )
                .when_some(active_pane, |this, pane| {
                    this.child(render_experience_node(
                        &pane.content,
                        state,
                        ns,
                        counter,
                        actions,
                        window,
                        cx,
                        pal,
                    ))
                })
                .into_any_element()
        }
        ExperienceUiWidget::Progress {
            value,
            max,
            bind_key,
            label,
            ..
        } => {
            let cur = bind_key
                .as_deref()
                .and_then(|k| lookup_state_path(state, k))
                .and_then(Value::as_f64)
                .unwrap_or(*value);
            let denom = max.unwrap_or(100.0).max(1e-6);
            let pct = ((cur / denom) * 100.0).clamp(0.0, 100.0);
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .when_some(label.clone(), |d, lbl| {
                    d.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.fg_muted)
                            .child(lbl),
                    )
                })
                .child(ProgressScrubBar::new(format!("exp-pr-{ns}-{idx}"), pct).disabled(true))
                .into_any_element()
        }
        ExperienceUiWidget::Spacer { size: sz, flex } => {
            let mut s = div();
            if *flex {
                s = s.flex_1();
            } else {
                s = s.size(px(f32::from(sz.unwrap_or(10))));
            }
            s.into_any_element()
        }
        ExperienceUiWidget::Divider { vertical } => {
            if *vertical {
                div()
                    .w(px(1.0))
                    .h_full()
                    .bg(pal.card_border)
                    .into_any_element()
            } else {
                div()
                    .h(px(1.0))
                    .w_full()
                    .bg(pal.card_border)
                    .into_any_element()
            }
        }
        ExperienceUiWidget::ShaderSlot {
            effect_id,
            width,
            height,
            ..
        } => {
            let w = f32::from(width.unwrap_or(280));
            let h = f32::from(height.unwrap_or(140));
            if effect_id.contains("fluid") {
                div()
                    .w(px(w))
                    .h(px(h))
                    .rounded(pal.radius_md)
                    .overflow_hidden()
                    .child(FluidBackdropView::new().corner_radius(pal.radius_md))
                    .into_any_element()
            } else {
                LiquidGlassBox::new()
                    .id(format!("exp-shader-{ns}-{idx}"))
                    .corner_radius(pal.radius_md)
                    .w(px(w))
                    .h(px(h))
                    .into_any_element()
            }
        }
    }
}

// ============================================================================
// 8. RhineLabArchiveView (3D GPUI Platter Canvas + Provenance Credits Inspector)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum RhineMediaKind {
    #[default]
    VinylLp,
    OpticalCd,
    MagneticReel,
}

impl RhineMediaKind {
    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::VinylLp, UiLocale::EnUs) => "12\" Vinyl LP",
            (Self::VinylLp, UiLocale::ZhCn) => "12\" 黑胶 LP",
            (Self::OpticalCd, UiLocale::EnUs) => "12cm Audio CD",
            (Self::OpticalCd, UiLocale::ZhCn) => "12cm 激光 CD",
            (Self::MagneticReel, UiLocale::EnUs) => "Magnetic Reel Tape",
            (Self::MagneticReel, UiLocale::ZhCn) => "开盘母带 Reel",
        }
    }

    pub const fn rpm_spec(self) -> &'static str {
        match self {
            Self::VinylLp => "33⅓ RPM · STEREO",
            Self::OpticalCd => "CLV 1.2m/s · 16-BIT/44.1",
            Self::MagneticReel => "15 IPS · MASTER",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RhineTone {
    #[default]
    Day,
    Night,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum RhineMatchStatus {
    Matched,
    Uncertain,
    #[default]
    NotFound,
    Skipped,
    Error,
}

impl RhineMatchStatus {
    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Matched, UiLocale::EnUs) => "Verified Match",
            (Self::Matched, UiLocale::ZhCn) => "已核验匹配",
            (Self::Uncertain, UiLocale::EnUs) => "Multiple Candidates",
            (Self::Uncertain, UiLocale::ZhCn) => "候选不唯一",
            (Self::NotFound, UiLocale::EnUs) => "Not Found",
            (Self::NotFound, UiLocale::ZhCn) => "未检索到",
            (Self::Skipped, UiLocale::EnUs) => "Skipped",
            (Self::Skipped, UiLocale::ZhCn) => "已跳过",
            (Self::Error, UiLocale::EnUs) => "Lookup Error",
            (Self::Error, UiLocale::ZhCn) => "检索出错",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RhineCreditPerson {
    pub name: String,
    pub role: String,
    pub source: String,
    pub track_title: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RhineArchiveTrack {
    pub id: String,
    pub track_number: u32,
    pub title: String,
    pub artist: String,
    pub duration_sec: f64,
    pub format_badge: String,
    pub edition_tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RhineLabArchiveModel {
    pub album_title: String,
    pub artist: String,
    pub year: Option<u32>,
    pub label_company: Option<String>,
    pub catalog_number: Option<String>,
    pub cover_url: Option<String>,
    pub media_kind: RhineMediaKind,
    pub tone: RhineTone,
    pub playing: bool,
    pub progress_ratio: f32,
    pub spin_angle_rad: f32,
    pub yaw_deg: f32,
    pub tilt_deg: f32,
    pub tracks: Vec<RhineArchiveTrack>,
    pub active_track_id: Option<String>,
    pub musicbrainz_contact: String,
    pub mb_status: RhineMatchStatus,
    pub mb_release_id: Option<String>,
    pub mb_release_group_id: Option<String>,
    pub mb_source_url: Option<String>,
    pub wikidata_qid: Option<String>,
    pub wikipedia_title: Option<String>,
    pub wikipedia_url: Option<String>,
    pub wikipedia_license: Option<String>,
    pub description: Option<String>,
    pub genres: Vec<String>,
    pub edition_tags: Vec<String>,
    pub credits: Vec<RhineCreditPerson>,
    pub qq_status: RhineMatchStatus,
    pub checked_at: Option<String>,
    pub loading: bool,
    #[serde(default)]
    pub notice: Option<String>,
    pub error: Option<String>,
}

impl Default for RhineLabArchiveModel {
    fn default() -> Self {
        Self {
            album_title: "Rhine Lab Archive".to_string(),
            artist: "Twilight Echo".to_string(),
            year: None,
            label_company: None,
            catalog_number: None,
            cover_url: None,
            media_kind: RhineMediaKind::VinylLp,
            tone: RhineTone::Day,
            playing: false,
            progress_ratio: 0.25,
            spin_angle_rad: 0.35,
            yaw_deg: -14.0,
            tilt_deg: 28.0,
            tracks: Vec::new(),
            active_track_id: None,
            musicbrainz_contact: String::new(),
            mb_status: RhineMatchStatus::NotFound,
            mb_release_id: None,
            mb_release_group_id: None,
            mb_source_url: None,
            wikidata_qid: None,
            wikipedia_title: None,
            wikipedia_url: None,
            wikipedia_license: None,
            description: None,
            genres: Vec::new(),
            edition_tags: Vec::new(),
            credits: Vec::new(),
            qq_status: RhineMatchStatus::NotFound,
            checked_at: None,
            loading: false,
            notice: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum RhineLabAction {
    ExitArchive,
    ToggleTone,
    SwitchMediaKind(RhineMediaKind),
    TogglePlayPause,
    CameraOrbit { yaw_deg: f32, tilt_deg: f32 },
    ResetCamera,
    SelectTrack(String),
    LookupMusicBrainz,
    LookupWikipedia,
    LookupQqCredits,
    RefreshAllMetadata,
    ToggleConsole,
    UpdateConsoleInput(String),
    RunConsoleCommand,
    ClearConsole,
}

pub type RhineLabActions = ActionBus<RhineLabAction>;

/// 3D perspective ellipse geometry projected onto 2D viewport for the physical disc stage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlatterProjection {
    pub rx: f32,
    pub ry: f32,
    pub depth_offset_y: f32,
    pub specular_angle_rad: f32,
    pub scale_perspective: f32,
}

/// Projects a 3D circular platter of `radius` at camera `(yaw_deg, tilt_deg)` onto screen axes.
pub fn project_3d_platter_ellipse(radius: f32, yaw_deg: f32, tilt_deg: f32) -> PlatterProjection {
    let clamped_tilt = tilt_deg.clamp(5.0, 75.0).to_radians();
    let clamped_yaw = yaw_deg.clamp(-45.0, 45.0).to_radians();
    let cos_tilt = clamped_tilt.cos();
    let sin_tilt = clamped_tilt.sin();
    let rx = radius.max(12.0) * (1.0 - 0.08 * clamped_yaw.sin().abs());
    let ry = (radius.max(12.0) * cos_tilt).max(10.0);
    let depth_offset_y = (radius * 0.085 * sin_tilt).clamp(2.0, 14.0);
    PlatterProjection {
        rx,
        ry,
        depth_offset_y,
        specular_angle_rad: clamped_yaw * 1.4,
        scale_perspective: (1.0 - 0.04 * sin_tilt).clamp(0.85, 1.0),
    }
}

/// Computes tonearm sweep angle in radians (`-0.48 rad` parked, `-0.08..=+0.26 rad` playing).
pub fn resolve_tonearm_angle_rad(playing: bool, progress_ratio: f32) -> f32 {
    if !playing {
        -0.48
    } else {
        -0.08 + progress_ratio.clamp(0.0, 1.0) * 0.34
    }
}

fn ellipse_points(
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    yaw_rad: f32,
    steps: usize,
) -> Vec<Point<Pixels>> {
    let (sy, cy_yaw) = yaw_rad.sin_cos();
    (0..steps)
        .map(|i| {
            let theta = (i as f32 / steps as f32) * std::f32::consts::TAU;
            let x0 = rx * theta.cos();
            let y0 = ry * theta.sin();
            let px_rot = cx + x0 * cy_yaw - y0 * sy * 0.25;
            let py_rot = cy + x0 * sy * 0.18 + y0;
            point(px(px_rot), px(py_rot))
        })
        .collect()
}

#[derive(Default)]
struct RhineOrbitDragState {
    dragging: bool,
    last_x: f32,
    last_y: f32,
    yaw_deg: f32,
    tilt_deg: f32,
}

#[derive(Clone, IntoElement)]
pub struct RhineLabArchiveView {
    pub model: RhineLabArchiveModel,
    pub actions: RhineLabActions,
    pub console: Option<ExperienceConsoleState>,
}

impl RhineLabArchiveView {
    pub fn new(model: RhineLabArchiveModel, actions: RhineLabActions) -> Self {
        Self {
            model,
            actions,
            console: None,
        }
    }

    pub fn with_console(mut self, console: ExperienceConsoleState) -> Self {
        self.console = Some(console);
        self
    }
}

impl RenderOnce for RhineLabArchiveView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = ActiveLocaleState::current(cx);
        let is_night = self.model.tone == RhineTone::Night;
        let bg: Hsla = if is_night {
            rgb(0x080f19).into()
        } else {
            rgb(0xefede7).into()
        };
        let card_bg: Hsla = if is_night {
            rgb(0x162234).into()
        } else {
            rgb(0xe8e5e1).into()
        };
        let fg: Hsla = if is_night {
            rgb(0xe8edf2).into()
        } else {
            rgb(0x232722).into()
        };
        let muted: Hsla = if is_night {
            rgb(0x94a3b8).into()
        } else {
            rgb(0x646860).into()
        };
        let accent: Hsla = if is_night {
            rgb(0xd9ad7d).into()
        } else {
            rgb(0xb56834).into()
        };
        let border_col: Hsla = if is_night {
            rgba(0xffffff22).into()
        } else {
            rgba(0x0000001e).into()
        };

        let orbit_entity = window.use_keyed_state(
            ElementId::Name(SharedString::from("rhine-3d-orbit")),
            cx,
            |_, _| RhineOrbitDragState {
                dragging: false,
                last_x: 0.0,
                last_y: 0.0,
                yaw_deg: self.model.yaw_deg,
                tilt_deg: self.model.tilt_deg,
            },
        );
        let cur_orbit = orbit_entity.read(cx);
        let yaw_deg = if cur_orbit.dragging {
            cur_orbit.yaw_deg
        } else {
            self.model.yaw_deg
        };
        let tilt_deg = if cur_orbit.dragging {
            cur_orbit.tilt_deg
        } else {
            self.model.tilt_deg
        };

        let b_exit = self.actions.clone();
        let b_tone = self.actions.clone();
        let b_console = self.actions.clone();
        let b_play = self.actions.clone();
        let b_reset = self.actions.clone();
        let b_mb = self.actions.clone();
        let b_wiki = self.actions.clone();
        let b_qq = self.actions.clone();
        let b_ref = self.actions.clone();
        let console_open = self.console.as_ref().is_some_and(|c| c.open);

        let top_chrome = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .px(px(20.0))
            .py(px(10.0))
            .bg(card_bg)
            .border_b_1()
            .border_color(border_col)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(plugin_modals::record_plugin_audit(
                        "rhine-exit",
                        BohrButton::new(
                            "rhine-exit",
                            l(locale, "返回 Twilight Echo", "Return to Twilight Echo"),
                        )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .icon(ThemeIconSlot::NavigationBack)
                            .on_click(move |_, _, _| b_exit.emit(&RhineLabAction::ExitArchive)),
                    ))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(fg)
                            .child(l(
                                locale,
                                "RHINE LAB · 物理介质音频档案馆",
                                "RHINE LAB · Physical Media Audio Archive",
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .children(
                        [
                            RhineMediaKind::VinylLp,
                            RhineMediaKind::OpticalCd,
                            RhineMediaKind::MagneticReel,
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(i, mk)| {
                            let active = self.model.media_kind == mk;
                            let bus = self.actions.clone();
                            plugin_modals::record_plugin_audit(
                                format!("rhine-media-{i}"),
                                BohrButton::new(format!("rhine-media-{i}"), mk.label_for(locale))
                                    .size(BohrButtonSize::Sm)
                                    .variant(if active {
                                        BohrButtonVariant::Primary
                                    } else {
                                        BohrButtonVariant::Secondary
                                    })
                                    .on_click(move |_, _, _| {
                                        bus.emit(&RhineLabAction::SwitchMediaKind(mk))
                                    }),
                            )
                        }),
                    )
                    .child(plugin_modals::record_plugin_audit(
                        "rhine-tone-btn",
                        BohrButton::new(
                            "rhine-tone-btn",
                            if is_night {
                                l(locale, "昼间终端", "Day Terminal")
                            } else {
                                l(locale, "夜间终端", "Night Terminal")
                            },
                        )
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Secondary)
                        .on_click(move |_, _, _| b_tone.emit(&RhineLabAction::ToggleTone)),
                    ))
                    .child(plugin_modals::record_plugin_audit(
                        "rhine-console-toggle",
                        BohrButton::new(
                            "rhine-console-toggle",
                            if console_open {
                                l(locale, "隐藏控制台", "Hide Console")
                            } else {
                                l(locale, "档案控制台", "Archive Console")
                            },
                        )
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Secondary)
                        .on_click(move |_, _, _| b_console.emit(&RhineLabAction::ToggleConsole)),
                    )),
            );

        let orbit_down = orbit_entity.clone();
        let orbit_move = orbit_entity.clone();
        let orbit_up = orbit_entity.clone();
        let orbit_up_out = orbit_entity;
        let b_orbit_move = self.actions.clone();

        let media_kind = self.model.media_kind;
        let playing = self.model.playing;
        let spin_rad = self.model.spin_angle_rad;
        let progress_ratio = self.model.progress_ratio;

        let platter_canvas = canvas(
            move |bounds, _, _| bounds,
            move |bounds, _, win, _| {
                let bw = f32::from(bounds.size.width).max(120.0);
                let bh = f32::from(bounds.size.height).max(120.0);
                let cx_pt = f32::from(bounds.origin.x) + bw * 0.46;
                let cy_pt = f32::from(bounds.origin.y) + bh * 0.52;
                let radius = bw.min(bh) * 0.36;
                let proj = project_3d_platter_ellipse(radius, yaw_deg, tilt_deg);
                let yaw_rad = yaw_deg.to_radians();

                // 1. Cast shadow under tilted disc.
                let mut shadow_pb = PathBuilder::fill();
                let sh_pts = ellipse_points(
                    cx_pt + 4.0,
                    cy_pt + proj.depth_offset_y + 10.0,
                    proj.rx * 1.03,
                    proj.ry * 1.03,
                    yaw_rad,
                    48,
                );
                shadow_pb.add_polygon(&sh_pts, true);
                if let Ok(path) = shadow_pb.build() {
                    win.paint_path(path, rgba(0x00000044));
                }

                // 2. Extruded 3D platter sidewall thickness strata.
                let side_col: Hsla = if media_kind == RhineMediaKind::OpticalCd {
                    rgb(0x64748b).into()
                } else {
                    rgb(0x18181b).into()
                };
                for layer in (1..=6).rev() {
                    let dy = proj.depth_offset_y * (layer as f32 / 6.0);
                    let mut pb = PathBuilder::fill();
                    let pts = ellipse_points(cx_pt, cy_pt + dy, proj.rx, proj.ry, yaw_rad, 48);
                    pb.add_polygon(&pts, true);
                    if let Ok(path) = pb.build() {
                        win.paint_path(path, side_col);
                    }
                }

                // 3. Disc top face (matte vinyl vs metallic polycarbonate CD).
                let disc_col: Hsla = match media_kind {
                    RhineMediaKind::VinylLp => rgb(0x1e2024).into(),
                    RhineMediaKind::OpticalCd => rgb(0xcbd5e1).into(),
                    RhineMediaKind::MagneticReel => rgb(0x334155).into(),
                };
                let mut disc_pb = PathBuilder::fill();
                let disc_pts = ellipse_points(cx_pt, cy_pt, proj.rx, proj.ry, yaw_rad, 64);
                disc_pb.add_polygon(&disc_pts, true);
                if let Ok(path) = disc_pb.build() {
                    win.paint_path(path, disc_col);
                }

                // 4. Concentric micro-grooves + optical specular wedge.
                for g in 1..=10 {
                    let frac = 0.36 + (g as f32 / 11.0) * 0.60;
                    let mut gpb = PathBuilder::stroke(px(0.8));
                    let gpts =
                        ellipse_points(cx_pt, cy_pt, proj.rx * frac, proj.ry * frac, yaw_rad, 48);
                    gpb.add_polygon(&gpts, true);
                    if let Ok(path) = gpb.build() {
                        let gcol: Hsla = if media_kind == RhineMediaKind::OpticalCd {
                            rgba(0x38bdf844).into()
                        } else {
                            rgba(0xffffff1a).into()
                        };
                        win.paint_path(path, gcol);
                    }
                }

                // Rotating radial specular beam across platter.
                let spec_a = spin_rad + proj.specular_angle_rad;
                let mut spec_pb = PathBuilder::stroke(px(14.0));
                spec_pb.move_to(point(px(cx_pt), px(cy_pt)));
                spec_pb.line_to(point(
                    px(cx_pt + proj.rx * 0.92 * spec_a.cos()),
                    px(cy_pt + proj.ry * 0.92 * spec_a.sin()),
                ));
                if let Ok(path) = spec_pb.build() {
                    win.paint_path(
                        path,
                        if media_kind == RhineMediaKind::OpticalCd {
                            rgba(0xa78bfa48)
                        } else {
                            rgba(0xffffff22)
                        },
                    );
                }

                // 5. Center artwork label & metallic spindle boss.
                let mut lbl_pb = PathBuilder::fill();
                let lbl_pts =
                    ellipse_points(cx_pt, cy_pt, proj.rx * 0.34, proj.ry * 0.34, yaw_rad, 36);
                lbl_pb.add_polygon(&lbl_pts, true);
                if let Ok(path) = lbl_pb.build() {
                    win.paint_path(path, accent);
                }
                let mut sp_pb = PathBuilder::fill();
                let sp_pts =
                    ellipse_points(cx_pt, cy_pt, proj.rx * 0.06, proj.ry * 0.06, yaw_rad, 24);
                sp_pb.add_polygon(&sp_pts, true);
                if let Ok(path) = sp_pb.build() {
                    win.paint_path(path, rgb(0xe2e8f0));
                }

                // 6. Articulated Tonearm sweeping across grooves from progress_ratio.
                let pivot_x = cx_pt + proj.rx * 1.16;
                let pivot_y = cy_pt - proj.ry * 0.72;
                let arm_angle = resolve_tonearm_angle_rad(playing, progress_ratio);
                let arm_len = proj.rx * 1.05;
                let tip_x = pivot_x - arm_len * arm_angle.cos();
                let tip_y = pivot_y + arm_len * (0.48 + arm_angle.sin());
                let mut arm_pb = PathBuilder::stroke(px(4.5));
                arm_pb.move_to(point(px(pivot_x), px(pivot_y)));
                arm_pb.line_to(point(px(tip_x), px(tip_y)));
                if let Ok(path) = arm_pb.build() {
                    win.paint_path(path, rgb(0x94a3b8));
                }
                win.paint_quad(gpui::fill(
                    Bounds::new(
                        point(px(tip_x - 6.0), px(tip_y - 4.0)),
                        size(px(12.0), px(8.0)),
                    ),
                    accent,
                ));
            },
        )
        .size_full();

        let platter_stage = div()
            .id("rhine-3d-stage")
            .relative()
            .w_full()
            .h(px(340.0))
            .rounded(px(18.0))
            .bg(card_bg)
            .border_1()
            .border_color(border_col)
            .overflow_hidden()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, _, cx| {
                orbit_down.update(cx, |s, _| {
                    s.dragging = true;
                    s.last_x = f32::from(ev.position.x);
                    s.last_y = f32::from(ev.position.y);
                });
            })
            .on_mouse_move(move |ev: &MouseMoveEvent, win, cx| {
                let updated = orbit_move.update(cx, |s, _| {
                    if !s.dragging {
                        return None;
                    }
                    let nx = f32::from(ev.position.x);
                    let ny = f32::from(ev.position.y);
                    s.yaw_deg = (s.yaw_deg + (nx - s.last_x) * 0.35).clamp(-40.0, 40.0);
                    s.tilt_deg = (s.tilt_deg + (ny - s.last_y) * 0.25).clamp(10.0, 70.0);
                    s.last_x = nx;
                    s.last_y = ny;
                    Some((s.yaw_deg, s.tilt_deg))
                });
                if let Some((y, t)) = updated {
                    b_orbit_move.emit(&RhineLabAction::CameraOrbit {
                        yaw_deg: y,
                        tilt_deg: t,
                    });
                    win.refresh();
                }
            })
            .on_mouse_up(MouseButton::Left, move |_: &MouseUpEvent, _, cx| {
                orbit_up.update(cx, |s, _| s.dragging = false);
            })
            .on_mouse_up_out(MouseButton::Left, move |_: &MouseUpEvent, _, cx| {
                orbit_up_out.update(cx, |s, _| s.dragging = false);
            })
            .child(platter_canvas)
            .child(
                div()
                    .absolute()
                    .top(px(14.0))
                    .left(px(16.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(3.0))
                            .rounded(px(6.0))
                            .bg(accent.opacity(0.18))
                            .text_size(px(11.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(accent)
                            .child(self.model.media_kind.rpm_spec()),
                    )
                    .child(div().text_size(px(11.0)).text_color(muted).child(
                        if locale.is_en() {
                            format!("Drag to orbit · Yaw {:.0}° / Tilt {:.0}°", yaw_deg, tilt_deg)
                        } else {
                            format!("拖拽旋转视角 · Yaw {:.0}° / Tilt {:.0}°", yaw_deg, tilt_deg)
                        },
                    )),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(14.0))
                    .right(px(16.0))
                    .flex()
                    .gap(px(8.0))
                    .child(
                        BohrButton::new("rhine-reset-cam", l(locale, "重置视角", "Reset Camera"))
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .on_click(move |_, _, _| b_reset.emit(&RhineLabAction::ResetCamera)),
                    )
                    .child(
                        BohrButton::new(
                            "rhine-play-toggle",
                            if self.model.playing {
                                l(locale, "暂停唱针", "Lift Tonearm")
                            } else {
                                l(locale, "落针播放", "Drop Needle")
                            },
                        )
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Primary)
                        .on_click(move |_, _, _| b_play.emit(&RhineLabAction::TogglePlayPause)),
                    ),
            );

        let provenance_panel = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .p(px(16.0))
            .rounded(px(16.0))
            .bg(card_bg)
            .border_1()
            .border_color(border_col)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(CoverImg::new(self.model.cover_url.clone(), px(68.0), px(10.0)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(20.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(fg)
                                            .child(self.model.album_title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .text_color(muted)
                                            .child(format!(
                                                "{}{}{}",
                                                self.model.artist,
                                                self.model.year.map_or_else(String::new, |y| format!(" · {y}")),
                                                self.model
                                                    .catalog_number
                                                    .as_ref()
                                                    .map_or_else(String::new, |c| format!(" · CAT#{c}"))
                                            )),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(6.0))
                            .child(
                                BohrButton::new(
                                    "rhine-mb-fetch",
                                    l(locale, "检索 MusicBrainz", "Lookup MusicBrainz"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(move |_, _, _| b_mb.emit(&RhineLabAction::LookupMusicBrainz)),
                            )
                            .child(
                                BohrButton::new(
                                    "rhine-wiki-fetch",
                                    l(locale, "Wikidata / 维基百科", "Wikidata / Wikipedia"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(move |_, _, _| b_wiki.emit(&RhineLabAction::LookupWikipedia)),
                            )
                            .child(
                                BohrButton::new(
                                    "rhine-qq-fetch",
                                    l(locale, "QQ 制作人员", "QQ Credits"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(move |_, _, _| b_qq.emit(&RhineLabAction::LookupQqCredits)),
                            )
                            .child(
                                BohrButton::new(
                                    "rhine-all-fetch",
                                    l(locale, "全部核验", "Verify All"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Primary)
                                    .on_click(move |_, _, _| b_ref.emit(&RhineLabAction::RefreshAllMetadata)),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(
                        div()
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(6.0))
                            .bg(accent.opacity(0.16))
                            .text_size(px(11.0))
                            .text_color(accent)
                            .child(format!(
                                "MusicBrainz: {}",
                                self.model.mb_status.label_for(locale)
                            )),
                    )
                    .when_some(self.model.mb_release_id.clone(), |d, id| {
                        d.child(
                            div()
                                .text_size(px(11.0))
                                .text_color(muted)
                                .child(format!("MBID: {id}")),
                        )
                    })
                    .when_some(self.model.wikidata_qid.clone(), |d, qid| {
                        d.child(
                            div()
                                .text_size(px(11.0))
                                .text_color(muted)
                                .child(format!("Wikidata: {qid}")),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(muted)
                            .child(format!("QQ Credits: {}", self.model.qq_status.label_for(locale))),
                    ),
            )
            .when(self.model.musicbrainz_contact.trim().is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(accent)
                        .child(l(
                            locale,
                            "提示：配置 MusicBrainz 联系邮箱或项目网址（User-Agent: RhineLocalMusic/0.1）后可在线核验发行版次与制作人员。",
                            "Tip: Configure a MusicBrainz contact email or URL (User-Agent: RhineLocalMusic/0.1) to verify releases and credits online.",
                        )),
                )
            })
            .when_some(self.model.description.clone(), |d, intro| {
                d.child(
                    div()
                        .p(px(12.0))
                        .rounded(px(10.0))
                        .bg(bg)
                        .border_1()
                        .border_color(border_col)
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(div().text_size(px(13.0)).text_color(fg).child(intro))
                        .when_some(self.model.wikipedia_title.clone(), |inner, title| {
                            inner.child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(format!(
                                        "{}{} · {}",
                                        l(locale, "来源：", "Source: "),
                                        title,
                                        self.model
                                            .wikipedia_license
                                            .as_deref()
                                            .unwrap_or("CC BY-SA")
                                    )),
                            )
                        }),
                )
            });

        let credits_and_tracks = div()
            .grid()
            .grid_cols(2)
            .gap(px(14.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .p(px(14.0))
                    .rounded(px(16.0))
                    .bg(card_bg)
                    .border_1()
                    .border_color(border_col)
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(fg)
                            .child(format!(
                                "{} ({})",
                                l(locale, "制作人员档案", "Credits"),
                                self.model.credits.len()
                            )),
                    )
                    .children(self.model.credits.iter().map(|c| {
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(8.0))
                            .bg(bg)
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(fg)
                                    .child(c.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(format!("{} · {}", c.role, c.source)),
                            )
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .p(px(14.0))
                    .rounded(px(16.0))
                    .bg(card_bg)
                    .border_1()
                    .border_color(border_col)
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(fg)
                            .child(format!(
                                "{} ({})",
                                l(locale, "收录音轨", "Tracklist"),
                                self.model.tracks.len()
                            )),
                    )
                    .children(self.model.tracks.iter().enumerate().map(|(ti, tr)| {
                        let active = self.model.active_track_id.as_deref() == Some(tr.id.as_str());
                        let tid = tr.id.clone();
                        let bus = self.actions.clone();
                        plugin_modals::record_plugin_audit(
                            format!("rhine-tr-{ti}"),
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "rhine-tr-{ti}-{}",
                                    tr.id
                                ))))
                                .flex()
                                .items_center()
                                .justify_between()
                                .px(px(10.0))
                                .py(px(6.0))
                                .rounded(px(8.0))
                                .bg(if active { accent.opacity(0.18) } else { bg })
                                .cursor_pointer()
                                .on_click(move |_, _, _| {
                                    bus.emit(&RhineLabAction::SelectTrack(tid.clone()))
                                })
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(if active {
                                            FontWeight::BOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if active { accent } else { fg })
                                        .child(format!("{:02}. {}", tr.track_number, tr.title)),
                                )
                                .child(div().text_size(px(11.0)).text_color(muted).child(format!(
                                    "{} · {}",
                                    tr.format_badge,
                                    format_duration_mmss(tr.duration_sec)
                                ))),
                        )
                    })),
            );

        let pal = HubPalette::resolve(cx);
        let rhine_console_panel = self.console.as_ref().filter(|c| c.open).map(|console| {
            let b_in = self.actions.clone();
            let b_run = self.actions.clone();
            let b_clr = self.actions.clone();
            plugin_modals::render_experience_console_panel(
                console,
                move |v| b_in.emit(&RhineLabAction::UpdateConsoleInput(v)),
                move || b_run.emit(&RhineLabAction::RunConsoleCommand),
                move || b_clr.emit(&RhineLabAction::ClearConsole),
                window,
                cx,
                &pal,
            )
        });

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(bg)
            .child(top_chrome)
            .child(scrollable_page_frame(
                "rhine-archive-scroll",
                window,
                cx,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .pb(px(120.0))
                    .when_some(self.model.error.clone(), |d, err| {
                        d.child(hub_banner(err, true, &pal))
                    })
                    .when_some(self.model.notice.clone(), |d, msg| {
                        d.child(hub_banner(msg, false, &pal))
                    })
                    .child(platter_stage)
                    .child(provenance_panel)
                    .child(credits_and_tracks)
                    .when_some(rhine_console_panel, |d, el| d.child(el)),
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Mutex;

    #[test]
    fn streaming_filter_sort_and_duration_formatting_work() {
        assert_eq!(format_duration_mmss(0.0), "--:--");
        assert_eq!(format_duration_mmss(125.9), "2:05");
        assert_eq!(format_duration_mmss(3665.0), "1:01:05");
        assert_eq!(format_byte_size(512), "512 B");
        assert_eq!(format_byte_size(1536), "1.5 KB");
        assert_eq!(format_byte_size(120 * 1024 * 1024), "120 MB");

        let detail = StreamingDetailState {
            kind: StreamingDetailKind::Playlist,
            item_id: "pl-1".into(),
            title: "Daily".into(),
            subtitle: "30".into(),
            cover_url: None,
            description: None,
            tracks: vec![
                StreamingTrackItem {
                    id: "1".into(),
                    title: "Zebra".into(),
                    artist: "Beta".into(),
                    artist_id: None,
                    album: "Alb1".into(),
                    album_id: None,
                    duration_sec: 200.0,
                    cover_url: None,
                    explicit: false,
                    liked: false,
                    downloadable: true,
                    mv_id: None,
                    source_label: None,
                    cloud_song_id: None,
                    bitrate_kbps: None,
                    file_size_bytes: None,
                },
                StreamingTrackItem {
                    id: "2".into(),
                    title: "Alpha".into(),
                    artist: "Gamma".into(),
                    artist_id: None,
                    album: "Alb2".into(),
                    album_id: None,
                    duration_sec: 120.0,
                    cover_url: None,
                    explicit: true,
                    liked: true,
                    downloadable: false,
                    mv_id: None,
                    source_label: None,
                    cloud_song_id: None,
                    bitrate_kbps: None,
                    file_size_bytes: None,
                },
            ],
            artist_albums: vec![],
            sort: StreamingSortField::Title,
            ascending: true,
            filter_query: "".into(),
            loading: false,
        };
        let sorted = filtered_sorted_detail_tracks(&detail);
        assert_eq!(sorted.len(), 2);
        assert_eq!(sorted[0].id, "2");
        assert_eq!(sorted[1].id, "1");
    }

    #[test]
    fn login_qr_codes_and_action_bus_dispatch() {
        assert_eq!(QrLoginStatus::from_ncm_code(801), QrLoginStatus::Ready);
        assert_eq!(QrLoginStatus::from_ncm_code(802), QrLoginStatus::Scanned);
        assert_eq!(QrLoginStatus::from_ncm_code(800), QrLoginStatus::Expired);
        assert_eq!(QrLoginStatus::from_ncm_code(803), QrLoginStatus::Success);
        assert_eq!(QrLoginStatus::from_ncm_code(500), QrLoginStatus::Error);

        let log = Arc::new(Mutex::new(Vec::new()));
        let log_c = log.clone();
        let bus = LoginActions::with_handler(move |a| {
            log_c.lock().unwrap().push(a.clone());
        });
        bus.emit(&LoginAction::SelectMethod(LoginMethod::PhoneCaptcha));
        bus.emit(&LoginAction::PollQrStatus);
        assert_eq!(
            log.lock().unwrap().as_slice(),
            &[
                LoginAction::SelectMethod(LoginMethod::PhoneCaptcha),
                LoginAction::PollQrStatus
            ]
        );
    }

    #[test]
    fn radio_m3u_pls_and_podcast_progress_helpers() {
        let m3u = "#EXTM3U\n#EXTINF:-1,Jazz FM\nhttps://stream.example.com/jazz\n#EXTINF:-1,BBC\nhttp://stream.example.com/bbc";
        assert_eq!(parse_m3u_pls_preview_count(m3u), 2);
        let pls = "[playlist]\nFile1=https://stream.example.com/1\nTitle1=One\nFile2=http://stream.example.com/2";
        assert_eq!(parse_m3u_pls_preview_count(pls), 2);

        let ep = PodcastEpisodeItem {
            guid: "g1".into(),
            title: "Ep 1".into(),
            duration_sec: 1000.0,
            progress_sec: 250.0,
            playback_rate: 1.5,
            published_at: None,
            completed: false,
            summary: None,
            audio_url: "https://example.com/1.mp3".into(),
        };
        let (pct, label) = format_episode_progress(&ep);
        assert!((pct - 25.0).abs() < 1e-6);
        assert_eq!(label, "剩余 12:30");
    }

    #[test]
    fn network_protocols_breadcrumbs_and_cache_ratio() {
        assert_eq!(NetworkProtocolKind::all().len(), 8);
        assert_eq!(NetworkProtocolKind::Smb.default_port(), 445);
        assert_eq!(NetworkProtocolKind::Nfs.default_port(), 2049);
        assert_eq!(NetworkProtocolKind::Dlna.default_port(), 1900);

        let crumbs = normalize_breadcrumbs("/music/lossless/flac/");
        assert_eq!(
            crumbs,
            vec![
                ("/".into(), "/".into()),
                ("music".into(), "/music".into()),
                ("lossless".into(), "/music/lossless".into()),
                ("flac".into(), "/music/lossless/flac".into()),
            ]
        );
        let util = network_cache_utilization(&NetworkCacheStatus {
            total_bytes: 512,
            entry_count: 4,
            max_bytes: 1024,
        });
        assert!((util - 0.5).abs() < 1e-6);
    }

    #[test]
    fn zones_alignment_metrics_and_bridge_rates() {
        let grp = SyncGroupCard {
            id: "g1".into(),
            name: "Studio".into(),
            revision: 3,
            mix_state:"off".into(),mix_reason:String::new(),
            phase: SyncPhaseKind::Playing,
            skew_ms: Some(3.2),
            range_ms: Some(4.0),
            tolerance_ms: 8.0,
            transport_clock:None,
            playing: true,
            volume: 0.9,
            track_title: None,
            cover_url:None,
            format_line:None,
            track_artist: None,
            automix_enabled: true,
            members: vec![],
            error: None,
        };
        let m = compute_sync_alignment_metrics(&grp);
        assert!(m.measured);
        assert!(m.aligned);
        assert!((m.skew_percent - 16.0).abs() < 1e-5);
        assert!(allowed_bridge_sample_rates("dop-int24-le").contains(&352_800));
        assert!(allowed_bridge_sample_rates("dsd-int8-lsb1").contains(&2_822_400));
        assert!(allowed_bridge_sample_rates("float32-le").contains(&48_000));
    }

    #[test]
    fn plugin_market_filters_and_declarative_experience_schema_21_widgets() {
        let model = PluginPageModel {
            active_tab: PluginTab::Market,
            search_query: "lyric".into(),
            category_filter: PluginCategoryFilter::Ui,
            author_filter: String::new(),
            market: vec![
                MarketPluginItem {
                    id: "p1".into(),
                    name: "AMLL Lyric Lab".into(),
                    version: "1.2.0".into(),
                    author: "Echo".into(),
                    description: "Spring physics".into(),
                    types: vec!["ui".into()],
                    tags: vec![],
                    repository: None,
                    install_state: "update-available".into(),
                    signature_status: "verified".into(),
                    key_fingerprint_sha256: Some("abcdef1234567890".into()),
                    trust_tone: PluginTrustTone::Verified,
                    permissions: vec![],
                },
                MarketPluginItem {
                    id: "p2".into(),
                    name: "QQ Audio".into(),
                    version: "1.0.0".into(),
                    author: "Echo".into(),
                    description: "Provider".into(),
                    types: vec!["provider".into()],
                    tags: vec![],
                    repository: None,
                    install_state: "installed".into(),
                    signature_status: "verified".into(),
                    key_fingerprint_sha256: None,
                    trust_tone: PluginTrustTone::Pinned,
                    permissions: vec![],
                },
            ],
            ..Default::default()
        };
        let filtered = filter_market_plugins(&model);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].id, "p1");
        assert_eq!(plugin_updates(&model).len(), 1);

        let schema = json!({
            "version": 1,
            "title": "Demo Panel",
            "state": {
                "enabled": true,
                "gain": 3.5,
                "tab": "t1",
                "mode": "a",
                "query": "hello",
                "items": [
                    { "title": "Track One" },
                    { "title": "Track Two" }
                ]
            },
            "root": {
                "kind": "column",
                "gap": 8,
                "children": [
                    {
                        "kind": "row",
                        "wrap": true,
                        "children": [
                            { "kind": "text", "value": "Header", "bold": true, "tone": "accent" },
                            { "kind": "icon", "name": "music" },
                            { "kind": "badge", "label": "Hi-Res", "tone": "success" },
                            { "kind": "spacer", "flex": true },
                            { "kind": "divider", "vertical": true },
                            { "kind": "button", "label": "Run", "actionId": "run" }
                        ]
                    },
                    {
                        "kind": "grid",
                        "columns": 2,
                        "children": [
                            { "kind": "card", "title": "Controls", "children": [
                                { "kind": "toggle", "label": "Active", "bindKey": "enabled" },
                                { "kind": "slider", "label": "Gain", "bindKey": "gain", "min": -12.0, "max": 12.0, "value": 0.0 },
                                { "kind": "textInput", "placeholder": "Search", "bindKey": "query" },
                                { "kind": "select", "bindKey": "mode", "options": [{"label": "A", "value": "a"}, {"label": "B", "value": "b"}] },
                                { "kind": "progress", "value": 40.0, "max": 100.0 }
                            ]},
                            { "kind": "stack", "children": [
                                { "kind": "shaderSlot", "effectId": "liquid-glass" },
                                { "kind": "coverImage", "width": 48, "height": 48 }
                            ]}
                        ]
                    },
                    {
                        "kind": "tabs",
                        "bindKey": "tab",
                        "tabs": [
                            {
                                "id": "t1",
                                "label": "Queue",
                                "content": {
                                    "kind": "scrollView",
                                    "maxHeight": 200,
                                    "child": {
                                        "kind": "virtualList",
                                        "bindItems": "items",
                                        "itemTemplate": { "kind": "text", "value": "fallback", "bindKey": "$item.title" }
                                    }
                                }
                            }
                        ]
                    }
                ]
            }
        });
        let doc = ExperienceUiDocument::from_json(&schema).unwrap();
        let list_items = resolve_virtual_list_items(&doc.state, "items", None);
        assert_eq!(list_items.len(), 2);

        let snake_schema = json!({
            "version": 1,
            "state": { "items": [{ "title": "A" }] },
            "root": {
                "kind": "scrollView",
                "max_height": 180,
                "child": {
                    "kind": "virtualList",
                    "bind_items": "items",
                    "item_template": {
                        "kind": "button",
                        "label": "Go",
                        "action_id": "go"
                    }
                }
            }
        });
        assert!(ExperienceUiDocument::from_json(&snake_schema).is_ok());

        let renderer = DeclarativeExperienceRenderer::from_document(
            "com.example.demo",
            doc,
            ExperienceUiActions::default(),
        );
        assert_eq!(renderer.plugin_id, "com.example.demo");
    }

    #[test]
    fn rhine_lab_3d_projection_and_tonearm_angles() {
        let proj_flat = project_3d_platter_ellipse(120.0, 0.0, 60.0);
        assert!((proj_flat.rx - 120.0).abs() < 1e-4);
        assert!((proj_flat.ry - 60.0).abs() < 1e-4);
        assert!(proj_flat.depth_offset_y > 5.0);

        assert!((resolve_tonearm_angle_rad(false, 0.5) - (-0.48)).abs() < 1e-6);
        assert!((resolve_tonearm_angle_rad(true, 0.0) - (-0.08)).abs() < 1e-6);
        assert!((resolve_tonearm_angle_rad(true, 1.0) - 0.26).abs() < 1e-6);
    }

    #[test]
    fn secret_input_uses_masked_bohr_input_and_preserves_display_contract() {
        let pal = HubPalette {
            embedded:false,
            primary: gpui::white(),
            primary_soft: gpui::white(),
            primary_line: gpui::white(),
            card_bg: gpui::black(),
            card_border: gpui::white(),
            subtle_bg: gpui::black(),
            hover_bg: gpui::black(),
            active_bg: gpui::black(),
            fg: gpui::white(),
            fg_muted: gpui::white(),
            danger: gpui::white(),
            danger_soft: gpui::black(),
            success: gpui::white(),
            warning: gpui::white(),
            info: gpui::white(),
            radius_sm: px(6.0),
            radius_md: px(8.0),
            radius_lg: px(12.0),
        };
        let _input = build_secret_input(
            "net-in-pass",
            "s3cr3t!".to_string(),
            "密码",
            false,
            None,
            &pal,
            |_, _, _| {},
            Some(Arc::new(|_, _, _| {})),
        );
        assert_eq!(
            BohrInput::format_display_text("s3cr3t!", "密码", true),
            SharedString::from("•••••••")
        );
        assert_eq!(
            BohrInput::format_display_text("", "密码", true),
            SharedString::from("密码")
        );
        let _zone = build_secret_input(
            "zone-peer-in",
            "twilight-bridge://127.0.0.1:49321?token=abc".to_string(),
            "twilight-bridge://host:port?token=...&fp=...",
            false,
            None,
            &pal,
            |_, _, _| {},
            None,
        );
    }
}
