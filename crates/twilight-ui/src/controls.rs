//! Exact Bohr Design System UI primitives (`base.css`, `bohr.css`, `PlayerBar.css`):
//! - [`BohrButton`], [`BohrIconButton`], [`BohrSwitch`]
//! - [`BohrSlider`], [`ProgressScrubBar`], [`EditableRangeValue`]
//! - [`BohrInput`], [`SearchField`], [`BohrSelect`]
//! - [`ExplicitBadge`], [`CoverImg`], [`OverlayScrollbar`]

use crate::icons::{ThemeIcon, resolve_image_source};
use crate::overlays::{PopoverSurface, SmoothedValue};
use crate::theme_cx::{ActiveThemeState, hsla_from_rgb_u8};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    Anchor, App, Background, Bounds, ClickEvent, DispatchPhase, ElementId, FocusHandle, Hsla,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement, Pixels, RenderOnce, ScrollHandle,
    SharedString, Stateful, StatefulInteractiveElement as _, StyleRefinement, Styled,
    StyledImage as _, Window, anchored, canvas, deferred, div, img, linear_color_stop,
    linear_gradient, point, px,
};
use parking_lot::Mutex;
use std::rc::Rc;
use std::sync::Arc;
use twilight_theme::ThemeIconSlot;

#[derive(Default)]
struct PersistentDragState {
    bounds: Arc<Mutex<Bounds<Pixels>>>,
    dragging: Arc<Mutex<bool>>,
}

fn use_persistent_drag_state(
    id: &ElementId,
    window: &mut Window,
    cx: &mut App,
) -> (Arc<Mutex<Bounds<Pixels>>>, Arc<Mutex<bool>>) {
    let key = ElementId::Name(SharedString::from(format!("{id}-drag-state")));
    let entity = window.use_keyed_state(key, cx, |_, _| PersistentDragState::default());
    let state = entity.read(cx);
    (state.bounds.clone(), state.dragging.clone())
}

fn wire_track_drag(
    el: Stateful<gpui::Div>,
    bounds_slot: Arc<Mutex<Bounds<Pixels>>>,
    dragging_slot: Arc<Mutex<bool>>,
    on_update: Rc<dyn Fn(&Bounds<Pixels>, gpui::Point<Pixels>, bool, &mut Window, &mut App)>,
) -> Stateful<gpui::Div> {
    let b_canvas = bounds_slot.clone();
    let d_canvas = dragging_slot.clone();
    let cb_move = on_update.clone();

    let b_down = bounds_slot.clone();
    let d_down = dragging_slot.clone();
    let cb_down = on_update.clone();

    let b_up = bounds_slot.clone();
    let d_up = dragging_slot.clone();
    let cb_up = on_update.clone();

    let b_out = bounds_slot;
    let d_out = dragging_slot;
    let cb_out = on_update;

    el.child(
        canvas(
            move |bounds, _, _| bounds,
            move |bounds, _, win, _| {
                *b_canvas.lock() = bounds;
                let b_evt = b_canvas.clone();
                let d_evt = d_canvas.clone();
                let cb_evt = cb_move.clone();
                win.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && *d_evt.lock() && ev.dragging() {
                        let rect = *b_evt.lock();
                        cb_evt(&rect, ev.position, false, window, cx);
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .size_full(),
    )
    .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, win, cx| {
        *d_down.lock() = true;
        let rect = *b_down.lock();
        cb_down(&rect, ev.position, false, win, cx);
    })
    .on_mouse_up(MouseButton::Left, move |ev: &MouseUpEvent, win, cx| {
        if *d_up.lock() {
            *d_up.lock() = false;
            let rect = *b_up.lock();
            cb_up(&rect, ev.position, true, win, cx);
        }
    })
    .on_mouse_up_out(MouseButton::Left, move |ev: &MouseUpEvent, win, cx| {
        if *d_out.lock() {
            *d_out.lock() = false;
            let rect = *b_out.lock();
            cb_out(&rect, ev.position, true, win, cx);
        }
    })
}

// Exact Bohr CSS geometry constants (`base.css` lines 151-200 & `PlayerBar.css` 880-950).
pub const CONTROL_HEIGHT_SM_PX: f32 = 28.0;
pub const CONTROL_HEIGHT_MD_PX: f32 = 34.0;
pub const CONTROL_HEIGHT_FIELD_PX: f32 = 36.0;
pub const CONTROL_HEIGHT_LG_PX: f32 = 40.0;
pub const CONTROL_PAD_X_SM_PX: f32 = 10.0;
pub const CONTROL_PAD_X_MD_PX: f32 = 14.0;
pub const CONTROL_PAD_X_LG_PX: f32 = 18.0;
pub const SWITCH_WIDTH_MD_PX: f32 = 40.0;
pub const SWITCH_HEIGHT_MD_PX: f32 = 22.0;
pub const SWITCH_INSET_MD_PX: f32 = 3.0;
pub const SWITCH_THUMB_MD_PX: f32 = 16.0;
pub const SWITCH_TRAVEL_MD_PX: f32 = 18.0;
pub const SWITCH_WIDTH_LG_PX: f32 = 48.0;
pub const SWITCH_HEIGHT_LG_PX: f32 = 28.0;
pub const SWITCH_INSET_LG_PX: f32 = 4.0;
pub const SWITCH_THUMB_LG_PX: f32 = 20.0;
pub const SWITCH_TRAVEL_LG_PX: f32 = 20.0;
pub const PROGRESS_HIT_HEIGHT_PX: f32 = 22.0;
pub const PROGRESS_IDLE_HEIGHT_PX: f32 = 3.0;
pub const PROGRESS_HOVER_HEIGHT_PX: f32 = 7.0;
pub const SCROLLBAR_TRACK_WIDTH_PX: f32 = 10.0;
pub const SCROLLBAR_THUMB_IDLE_PX: f32 = 4.0;
pub const SCROLLBAR_THUMB_HOVER_PX: f32 = 6.0;

/// Visual variant for [`BohrButton`] and [`BohrIconButton`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BohrButtonVariant {
    Primary,
    #[default]
    Secondary,
    Ghost,
    Soft,
    Danger,
    DangerSolid,
}

/// Standardized button heights & corner radii from `--te-control-height-*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BohrButtonSize {
    Sm,
    #[default]
    Md,
    Field,
    Lg,
    Pill,
}

impl BohrButtonSize {
    pub const fn height(self) -> Pixels {
        match self {
            Self::Sm => px(CONTROL_HEIGHT_SM_PX),
            Self::Md | Self::Pill => px(CONTROL_HEIGHT_MD_PX),
            Self::Field => px(CONTROL_HEIGHT_FIELD_PX),
            Self::Lg => px(CONTROL_HEIGHT_LG_PX),
        }
    }

    pub const fn pad_x(self) -> Pixels {
        match self {
            Self::Sm => px(CONTROL_PAD_X_SM_PX),
            Self::Md | Self::Field | Self::Pill => px(CONTROL_PAD_X_MD_PX),
            Self::Lg => px(CONTROL_PAD_X_LG_PX),
        }
    }

    pub const fn radius(self, md_radius: Pixels) -> Pixels {
        match self {
            Self::Sm => px(8.0),
            Self::Md | Self::Field => md_radius,
            Self::Lg => px(12.0),
            Self::Pill => px(999.0),
        }
    }

    pub const fn font_size(self) -> Pixels {
        match self {
            Self::Sm => px(12.0),
            Self::Md | Self::Field | Self::Lg | Self::Pill => px(14.0),
        }
    }
}

/// Bohr Design System button primitive (`sm=28`, `md=34`, `field=36`, `lg=40`, `pill`).
#[derive(IntoElement)]
pub struct BohrButton {
    id: ElementId,
    label: Option<SharedString>,
    icon: Option<ThemeIconSlot>,
    trailing_icon: Option<ThemeIconSlot>,
    variant: BohrButtonVariant,
    size: BohrButtonSize,
    active: bool,
    disabled: bool,
    full_width: bool,
    justify_start: bool,
    focus_handle: Option<FocusHandle>,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
    style: StyleRefinement,
}

impl BohrButton {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: Some(label.into()),
            icon: None,
            trailing_icon: None,
            variant: BohrButtonVariant::Secondary,
            size: BohrButtonSize::Md,
            active: false,
            disabled: false,
            full_width: false,
            justify_start: false,
            focus_handle: None,
            on_click: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn variant(mut self, variant: BohrButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: BohrButtonSize) -> Self {
        self.size = size;
        self
    }

    pub fn icon(mut self, slot: ThemeIconSlot) -> Self {
        self.icon = Some(slot);
        self
    }

    pub fn trailing_icon(mut self, slot: ThemeIconSlot) -> Self {
        self.trailing_icon = Some(slot);
        self
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    pub fn justify_start(mut self, justify_start: bool) -> Self {
        self.justify_start = justify_start;
        self
    }

    pub fn track_focus(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl Styled for BohrButton {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for BohrButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::try_global(cx);
        let md_radius = theme
            .map(|t| t.palette.control_radius_md)
            .unwrap_or_else(|| px(10.0));
        let (bg, hover_bg, active_bg, fg, border_col) =
            resolve_button_colors(theme, self.variant, self.active);
        let focus_ring = theme
            .map(|t| t.palette.primary)
            .unwrap_or_else(|| hsla_from_rgb_u8(37, 99, 235, 1.0));

        let is_focused = self
            .focus_handle
            .as_ref()
            .is_some_and(|fh| fh.is_focused(window));

        let mut btn = div().id(self.id);
        *btn.style() = self.style;
        btn = btn
            .flex()
            .items_center()
            .gap(px(8.0))
            .min_h(self.size.height())
            .px(self.size.pad_x())
            .rounded(self.size.radius(md_radius))
            .bg(bg)
            .border_1()
            .border_color(if is_focused { focus_ring } else { border_col })
            .text_color(fg)
            .text_size(self.size.font_size())
            .font_weight(match self.variant {
                BohrButtonVariant::Primary | BohrButtonVariant::DangerSolid => {
                    gpui::FontWeight::SEMIBOLD
                }
                _ => gpui::FontWeight::MEDIUM,
            });
        btn = if self.justify_start {
            btn.justify_start()
        } else {
            btn.justify_center()
        };

        if self.full_width {
            btn = btn.w_full();
        }
        if let Some(ref fh) = self.focus_handle {
            btn = btn.track_focus(fh);
        }

        if self.disabled {
            btn = btn.opacity(0.5);
        } else {
            btn = btn
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .active(move |s| s.bg(active_bg));
            if let Some(cb) = self.on_click {
                btn = btn.on_click(move |ev, win, app| cb(ev, win, app));
            }
        }

        let icon_px = match self.size {
            BohrButtonSize::Sm => px(14.0),
            BohrButtonSize::Lg => px(18.0),
            _ => px(16.0),
        };
        if let Some(slot) = self.icon {
            btn = btn.child(ThemeIcon::new(slot).size(icon_px).color(fg));
        }
        if let Some(label) = self.label {
            btn = btn.child(div().text_ellipsis().child(label));
        }
        if let Some(slot) = self.trailing_icon {
            btn = btn.child(ThemeIcon::new(slot).size(icon_px).color(fg));
        }
        btn
    }
}

/// Square / circular Bohr icon button (`sm=28`, `md=34`, `player=32`, `play=44`).
#[derive(IntoElement)]
pub struct BohrIconButton {
    id: ElementId,
    slot: ThemeIconSlot,
    button_size: Pixels,
    icon_size: Pixels,
    rounded_pill: bool,
    variant: BohrButtonVariant,
    active: bool,
    disabled: bool,
    color_override: Option<Hsla>,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
}

impl BohrIconButton {
    pub fn new(id: impl Into<ElementId>, slot: ThemeIconSlot) -> Self {
        Self {
            id: id.into(),
            slot,
            button_size: px(CONTROL_HEIGHT_MD_PX),
            icon_size: px(16.0),
            rounded_pill: true,
            variant: BohrButtonVariant::Ghost,
            active: false,
            disabled: false,
            color_override: None,
            on_click: None,
        }
    }

    pub fn size(mut self, button_size: Pixels, icon_size: Pixels) -> Self {
        self.button_size = button_size;
        self.icon_size = icon_size;
        self
    }

    pub fn square_rounded(mut self) -> Self {
        self.rounded_pill = false;
        self
    }

    pub fn variant(mut self, variant: BohrButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn color(mut self, color: impl Into<Hsla>) -> Self {
        self.color_override = Some(color.into());
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for BohrIconButton {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::try_global(cx);
        let md_radius = theme
            .map(|t| t.palette.control_radius_md)
            .unwrap_or_else(|| px(10.0));
        let (bg, hover_bg, active_bg, default_fg, border_col) =
            resolve_button_colors(theme, self.variant, self.active);
        let fg = self.color_override.unwrap_or(default_fg);

        let radius = if self.rounded_pill {
            px(999.0)
        } else {
            md_radius
        };

        let mut btn = div()
            .id(self.id)
            .size(self.button_size)
            .flex_shrink_0()
            .rounded(radius)
            .bg(bg)
            .border_1()
            .border_color(border_col)
            .flex()
            .items_center()
            .justify_center();

        if self.disabled {
            btn = btn.opacity(0.45);
        } else {
            btn = btn
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .active(move |s| s.bg(active_bg));
            if let Some(cb) = self.on_click {
                btn = btn.on_click(move |ev, win, app| cb(ev, win, app));
            }
        }

        btn.child(ThemeIcon::new(self.slot).size(self.icon_size).color(fg))
    }
}

fn resolve_button_colors(
    theme: Option<&ActiveThemeState>,
    variant: BohrButtonVariant,
    active: bool,
) -> (Hsla, Hsla, Hsla, Hsla, Hsla) {
    let primary = theme
        .map(|t| t.palette.primary)
        .unwrap_or_else(|| hsla_from_rgb_u8(37, 99, 235, 1.0));
    let primary_hover = theme
        .map(|t| t.palette.primary_hover)
        .unwrap_or_else(|| hsla_from_rgb_u8(59, 130, 246, 1.0));
    let on_accent = theme
        .map(|t| t.palette.on_accent)
        .unwrap_or_else(Hsla::white);
    let primary_soft = theme
        .map(|t| t.palette.primary_soft)
        .unwrap_or_else(|| primary.opacity(0.12));
    let primary_line = theme
        .map(|t| t.palette.primary_line)
        .unwrap_or_else(|| primary.opacity(0.24));
    let card_bg = theme
        .map(|t| t.palette.card_bg)
        .unwrap_or_else(|| hsla_from_rgb_u8(32, 34, 40, 1.0));
    let hover_bg = theme
        .map(|t| t.palette.hover_bg)
        .unwrap_or_else(|| Hsla::white().opacity(0.08));
    let active_bg = theme
        .map(|t| t.palette.active_bg)
        .unwrap_or_else(|| Hsla::white().opacity(0.14));
    let border = theme
        .map(|t| t.palette.card_border)
        .unwrap_or_else(|| Hsla::white().opacity(0.14));
    let fg = theme.map(|t| t.palette.fg).unwrap_or_else(Hsla::white);
    let danger = theme
        .map(|t| t.palette.danger)
        .unwrap_or_else(|| hsla_from_rgb_u8(220, 38, 38, 1.0));
    let danger_soft = theme
        .map(|t| t.palette.danger_soft)
        .unwrap_or_else(|| danger.opacity(0.12));

    match variant {
        BohrButtonVariant::Primary => (
            primary,
            primary_hover,
            primary.opacity(0.88),
            on_accent,
            Hsla::transparent_black(),
        ),
        BohrButtonVariant::Secondary => (
            if active { active_bg } else { card_bg },
            hover_bg,
            active_bg,
            fg,
            border,
        ),
        BohrButtonVariant::Ghost => (
            if active {
                primary_soft
            } else {
                Hsla::transparent_black()
            },
            hover_bg,
            active_bg,
            if active { primary } else { fg },
            Hsla::transparent_black(),
        ),
        BohrButtonVariant::Soft => (
            if active {
                primary.opacity(0.20)
            } else {
                primary_soft
            },
            primary.opacity(0.18),
            primary.opacity(0.25),
            primary,
            primary_line,
        ),
        BohrButtonVariant::Danger => (
            danger_soft,
            danger.opacity(0.18),
            danger.opacity(0.24),
            danger,
            danger.opacity(0.28),
        ),
        BohrButtonVariant::DangerSolid => (
            danger,
            danger.opacity(0.88),
            danger.opacity(0.76),
            Hsla::white(),
            Hsla::transparent_black(),
        ),
    }
}

/// Size preset for [`BohrSwitch`] (`40x22` standard, `48x28` large).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BohrSwitchSize {
    #[default]
    Md,
    Lg,
}

impl BohrSwitchSize {
    pub const fn dimensions(self) -> (f32, f32, f32, f32, f32) {
        match self {
            Self::Md => (
                SWITCH_WIDTH_MD_PX,
                SWITCH_HEIGHT_MD_PX,
                SWITCH_INSET_MD_PX,
                SWITCH_THUMB_MD_PX,
                SWITCH_TRAVEL_MD_PX,
            ),
            Self::Lg => (
                SWITCH_WIDTH_LG_PX,
                SWITCH_HEIGHT_LG_PX,
                SWITCH_INSET_LG_PX,
                SWITCH_THUMB_LG_PX,
                SWITCH_TRAVEL_LG_PX,
            ),
        }
    }
}

/// Toggle switch matching `.toggle-switch` / `.deck-switch` geometry (`40x22` / `48x28`).
#[derive(IntoElement)]
pub struct BohrSwitch {
    id: ElementId,
    checked: bool,
    size: BohrSwitchSize,
    disabled: bool,
    subtle_off: bool,
    transition_progress: Option<f32>,
    on_toggle: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
}

impl BohrSwitch {
    pub fn new(id: impl Into<ElementId>, checked: bool) -> Self {
        Self {
            id: id.into(),
            checked,
            size: BohrSwitchSize::Md,
            disabled: false,
            subtle_off: false,
            transition_progress: None,
            on_toggle: None,
        }
    }

    pub fn size(mut self, size: BohrSwitchSize) -> Self {
        self.size = size;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Uses a low-contrast muted track & thumb when OFF (matching Electron DSP / EQ switches).
    pub fn subtle_off(mut self, subtle: bool) -> Self {
        self.subtle_off = subtle;
        self
    }

    /// Supplies smoothed transition progress (`0.0` off .. `1.0` on) for animated thumb motion.
    pub fn progress(mut self, t: f32) -> Self {
        self.transition_progress = Some(t.clamp(0.0, 1.0));
        self
    }

    pub fn on_toggle(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for BohrSwitch {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::try_global(cx);
        let track_inactive = theme
            .map(|t| t.palette.switch_track)
            .unwrap_or_else(|| hsla_from_rgb_u8(75, 85, 99, 1.0));
        let track_active = theme
            .map(|t| t.palette.switch_track_active)
            .unwrap_or_else(|| hsla_from_rgb_u8(37, 99, 235, 1.0));
        let thumb_bg = theme
            .map(|t| t.palette.switch_thumb_bg)
            .unwrap_or_else(Hsla::white);
        let thumb_shadow = theme
            .map(|t| t.palette.switch_thumb_shadow.clone())
            .unwrap_or_else(|| gpui::BoxShadow {
                color: hsla_from_rgb_u8(0, 0, 0, 0.14),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(3.0),
                spread_radius: px(0.0),
                inset: false,
            });

        let (w, h, inset, thumb, travel) = self.size.dimensions();
        let t = self
            .transition_progress
            .unwrap_or(if self.checked { 1.0 } else { 0.0 });
        let thumb_left = inset + travel * t;
        let is_on = self.checked || t >= 0.5;
        let track_bg = if is_on {
            track_active
        } else if self.subtle_off {
            hsla_from_rgb_u8(255, 255, 255, 0.05)
        } else {
            track_inactive
        };
        let resolved_thumb_bg = if !is_on && self.subtle_off {
            hsla_from_rgb_u8(148, 163, 184, 0.36)
        } else {
            thumb_bg
        };

        let mut root = div()
            .id(self.id)
            .relative()
            .w(px(w))
            .h(px(h))
            .flex_shrink_0()
            .rounded(px(999.0))
            .bg(track_bg)
            .when(!is_on && self.subtle_off, |this| {
                this.border_1()
                    .border_color(hsla_from_rgb_u8(255, 255, 255, 0.14))
            });

        if self.disabled {
            root = root.opacity(0.45);
        } else {
            root = root.cursor_pointer();
            if let Some(cb) = self.on_toggle {
                let next = !self.checked;
                root = root.on_click(move |_, window, cx| cb(next, window, cx));
            }
        }

        root.child(
            div()
                .absolute()
                .top(px(inset))
                .left(px(thumb_left))
                .size(px(thumb))
                .rounded(px(999.0))
                .bg(resolved_thumb_bg)
                .shadow(vec![thumb_shadow]),
        )
    }
}

/// Precision & step normalization helper mirroring `EditableRangeValue.vue`.
pub fn step_precision(step: f64) -> usize {
    if !step.is_finite() || step <= 0.0 {
        return 0;
    }
    let text = format!("{step}");
    text.split_once('.').map_or(0, |(_, frac)| frac.len())
}

/// Clamps and aligns `value` onto `[min..=max]` with `step` increments (`EditableRangeValue`).
pub fn normalize_range_value(value: f64, min: f64, max: f64, step: f64) -> f64 {
    let lo = min.min(max);
    let hi = min.max(max);
    let clamped = value.clamp(lo, hi);
    let safe_step = if step.is_finite() && step > 0.0 {
        step
    } else {
        1.0
    };
    let stepped = lo + ((clamped - lo) / safe_step).round() * safe_step;
    let clamped_stepped = stepped.clamp(lo, hi);
    let prec = step_precision(safe_step).min(8);
    let pow = 10_f64.powi(prec as i32);
    (clamped_stepped * pow).round() / pow
}

/// Converts a value in `[min..=max]` to normalized slider ratio `[0.0..=1.0]`.
#[inline]
pub fn range_value_to_ratio(value: f64, min: f64, max: f64) -> f64 {
    let span = (max - min).abs();
    if span <= 1e-12 {
        return 0.0;
    }
    ((value - min) / (max - min)).clamp(0.0, 1.0)
}

/// Converts a normalized ratio `[0.0..=1.0]` back into a stepped value in `[min..=max]`.
#[inline]
pub fn ratio_to_range_value(ratio: f64, min: f64, max: f64, step: f64) -> f64 {
    let u = ratio.clamp(0.0, 1.0);
    normalize_range_value(min + (max - min) * u, min, max, step)
}

/// Player seek scrub bar (`22px` hit box, `3px` idle -> `7px` hover/scrub track, optional A-B loop,
/// `SmoothedProgressFill` `tau=160ms`).
#[derive(IntoElement)]
pub struct ProgressScrubBar {
    id: ElementId,
    percent: f64,
    smoothed_percent: Option<f64>,
    ab_loop: Option<(f64, f64)>,
    live_stream: bool,
    disabled: bool,
    scrubbing: bool,
    on_scrub: Option<Rc<dyn Fn(f64, bool, &mut Window, &mut App)>>,
}

impl ProgressScrubBar {
    pub fn new(id: impl Into<ElementId>, percent: f64) -> Self {
        Self {
            id: id.into(),
            percent: percent.clamp(0.0, 100.0),
            smoothed_percent: None,
            ab_loop: None,
            live_stream: false,
            disabled: false,
            scrubbing: false,
            on_scrub: None,
        }
    }

    /// Passes a pre-smoothed fill percentage (from [`SmoothedValue::for_progress`]).
    pub fn smoothed_percent(mut self, smoothed_percent: f64) -> Self {
        self.smoothed_percent = Some(smoothed_percent.clamp(0.0, 100.0));
        self
    }

    /// Drives the fill directly from a [`SmoothedValue`] (snapping during active scrubbing).
    pub fn with_smoother(mut self, smoother: &SmoothedValue) -> Self {
        self.smoothed_percent = Some(smoother.value().clamp(0.0, 100.0));
        self
    }

    /// Renders A-B loop interval (`start_pct`, `end_pct` in `0.0..=100.0`).
    pub fn ab_loop(mut self, range: Option<(f64, f64)>) -> Self {
        self.ab_loop = range.map(|(a, b)| (a.clamp(0.0, 100.0), b.clamp(0.0, 100.0)));
        self
    }

    pub fn live_stream(mut self, live: bool) -> Self {
        self.live_stream = live;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn scrubbing(mut self, scrubbing: bool) -> Self {
        self.scrubbing = scrubbing;
        self
    }

    /// Fires `(percent_0_to_100, committed, window, cx)` on press, drag, and release.
    pub fn on_scrub(
        mut self,
        handler: impl Fn(f64, bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_scrub = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for ProgressScrubBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::try_global(cx);
        let track_bg = theme
            .map(|t| t.palette.player_progress_track)
            .unwrap_or_else(|| hsla_from_rgb_u8(37, 99, 235, 0.16));
        let fill_bg: Background = if self.live_stream {
            linear_gradient(
                90.0,
                linear_color_stop(hsla_from_rgb_u8(56, 189, 248, 1.0), 0.0),
                linear_color_stop(hsla_from_rgb_u8(99, 102, 241, 1.0), 1.0),
            )
        } else {
            theme
                .map(|t| t.palette.player_progress_fill)
                .unwrap_or_else(|| {
                    linear_gradient(
                        90.0,
                        linear_color_stop(hsla_from_rgb_u8(37, 99, 235, 1.0), 0.0),
                        linear_color_stop(hsla_from_rgb_u8(13, 148, 136, 1.0), 1.0),
                    )
                })
        };

        let fill_pct = if self.scrubbing {
            self.percent
        } else {
            self.smoothed_percent.unwrap_or(self.percent)
        }
        .clamp(0.0, 100.0) as f32;

        let (bounds_slot, dragging_slot) = use_persistent_drag_state(&self.id, window, cx);
        let is_scrubbing = self.scrubbing || *dragging_slot.lock();
        let track_h = if is_scrubbing {
            px(PROGRESS_HOVER_HEIGHT_PX)
        } else {
            px(PROGRESS_IDLE_HEIGHT_PX)
        };
        let bounds_cap = bounds_slot.clone();
        let group_name = SharedString::from(format!("progress-scrub-{}", self.id));

        let mut track = div()
            .relative()
            .w_full()
            .h(track_h)
            .rounded(px(999.0))
            .bg(track_bg)
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .w(gpui::relative(fill_pct * 0.01))
                    .rounded(px(999.0))
                    .bg(fill_bg),
            );

        if !self.disabled {
            track = track.group_hover(group_name.clone(), |s| s.h(px(PROGRESS_HOVER_HEIGHT_PX)));
        }

        if let Some((a, b)) = self.ab_loop {
            let start = a.min(b) as f32;
            let len = (b - a).abs() as f32;
            if len > 0.0 {
                track = track.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(gpui::relative(start * 0.01))
                        .w(gpui::relative(len * 0.01))
                        .rounded(px(999.0))
                        .bg(hsla_from_rgb_u8(245, 158, 11, 0.55)),
                );
            }
        }

        let mut wrap = div()
            .id(self.id)
            .relative()
            .w_full()
            .h(px(PROGRESS_HIT_HEIGHT_PX))
            .flex()
            .items_center()
            .child(track);

        if !self.disabled {
            wrap = wrap.cursor_pointer().group(group_name);
            let on_scrub = self.on_scrub;
            wrap = wire_track_drag(
                wrap,
                bounds_slot,
                dragging_slot,
                Rc::new(move |rect, pos, committed, window, cx| {
                    if let Some(ref cb) = on_scrub {
                        let pct = pointer_percent(rect, pos.x);
                        cb(pct, committed, window, cx);
                    }
                }),
            );
        } else {
            let _ = bounds_cap;
        }

        wrap
    }
}

fn pointer_percent(bounds: &Bounds<Pixels>, pointer_x: Pixels) -> f64 {
    if bounds.size.width <= px(0.0) {
        return 0.0;
    }
    let ratio = ((pointer_x - bounds.origin.x) / bounds.size.width).clamp(0.0, 1.0);
    f64::from(ratio) * 100.0
}

/// Interactive horizontal slider (`[min..=max]`, stepped/continuous, draggable thumb).
#[derive(IntoElement)]
pub struct BohrSlider {
    id: ElementId,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    disabled: bool,
    on_change: Option<Rc<dyn Fn(f64, bool, &mut Window, &mut App)>>,
}

impl BohrSlider {
    pub fn new(id: impl Into<ElementId>, value: f64, min: f64, max: f64) -> Self {
        Self {
            id: id.into(),
            value,
            min,
            max,
            step: 1.0,
            disabled: false,
            on_change: None,
        }
    }

    pub fn step(mut self, step: f64) -> Self {
        self.step = step;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_change(
        mut self,
        handler: impl Fn(f64, bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for BohrSlider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::try_global(cx);
        let accent = theme
            .map(|t| t.palette.primary)
            .unwrap_or_else(|| hsla_from_rgb_u8(37, 99, 235, 1.0));
        let track_bg = theme
            .map(|t| t.palette.neutral_300)
            .unwrap_or_else(|| Hsla::white().opacity(0.18));
        let thumb_bg = theme
            .map(|t| t.palette.switch_thumb_bg)
            .unwrap_or_else(Hsla::white);
        let shadow = theme
            .map(|t| t.palette.switch_thumb_shadow.clone())
            .unwrap_or_else(|| gpui::BoxShadow {
                color: hsla_from_rgb_u8(0, 0, 0, 0.2),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(4.0),
                spread_radius: px(0.0),
                inset: false,
            });

        let ratio = range_value_to_ratio(self.value, self.min, self.max) as f32;
        let (bounds_slot, dragging_slot) = use_persistent_drag_state(&self.id, window, cx);
        let bounds_cap = bounds_slot.clone();

        let track = div()
            .relative()
            .w_full()
            .h(px(4.0))
            .rounded(px(999.0))
            .bg(track_bg)
            .child(
                div()
                    .h_full()
                    .w(gpui::relative(ratio))
                    .rounded(px(999.0))
                    .bg(accent),
            )
            .child(
                div()
                    .absolute()
                    .top(px(-5.0))
                    .left(gpui::relative(ratio))
                    .ml(px(-7.0))
                    .size(px(14.0))
                    .rounded(px(999.0))
                    .bg(thumb_bg)
                    .border_2()
                    .border_color(accent)
                    .shadow(vec![shadow]),
            );

        let mut root = div()
            .id(self.id)
            .relative()
            .w_full()
            .h(px(22.0))
            .flex()
            .items_center()
            .child(track);

        if self.disabled {
            let _ = bounds_cap;
            root = root.opacity(0.45);
        } else {
            root = root.cursor_pointer();
            let (min, max, step) = (self.min, self.max, self.step);
            let on_change = self.on_change;
            root = wire_track_drag(
                root,
                bounds_slot,
                dragging_slot,
                Rc::new(move |rect, pos, committed, window, cx| {
                    if let Some(ref cb) = on_change {
                        let pct = pointer_percent(rect, pos.x) * 0.01;
                        cb(
                            ratio_to_range_value(pct, min, max, step),
                            committed,
                            window,
                            cx,
                        );
                    }
                }),
            );
        }

        root
    }
}

/// Inline editable numeric pill matching `EditableRangeValue.vue` (`step` precision, suffix,
/// keyboard steppers `ArrowUp`/`ArrowDown` & `PageUp`/`PageDown`).
#[derive(IntoElement)]
pub struct EditableRangeValue {
    id: ElementId,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    suffix: SharedString,
    disabled: bool,
    focus_handle: Option<FocusHandle>,
    on_change: Option<Rc<dyn Fn(f64, &mut Window, &mut App)>>,
}

impl EditableRangeValue {
    pub fn new(id: impl Into<ElementId>, value: f64, min: f64, max: f64) -> Self {
        Self {
            id: id.into(),
            value,
            min,
            max,
            step: 1.0,
            suffix: SharedString::default(),
            disabled: false,
            focus_handle: None,
            on_change: None,
        }
    }

    pub fn step(mut self, step: f64) -> Self {
        self.step = step;
        self
    }

    pub fn suffix(mut self, suffix: impl Into<SharedString>) -> Self {
        self.suffix = suffix.into();
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn track_focus(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    pub fn on_change(mut self, handler: impl Fn(f64, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Formats `value` according to `step` decimal precision with `suffix`.
    pub fn format_display(&self) -> String {
        let norm = normalize_range_value(self.value, self.min, self.max, self.step);
        let prec = step_precision(self.step).min(8);
        if prec > 0 {
            format!("{norm:.prec$}{}", self.suffix)
        } else {
            format!("{norm}{}", self.suffix)
        }
    }
}

impl RenderOnce for EditableRangeValue {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::try_global(cx);
        let bg = theme
            .map(|t| t.palette.subtle_bg)
            .unwrap_or_else(|| Hsla::white().opacity(0.06));
        let border = theme
            .map(|t| t.palette.card_border)
            .unwrap_or_else(|| Hsla::white().opacity(0.12));
        let fg = theme.map(|t| t.palette.fg).unwrap_or_else(Hsla::white);
        let focus_col = theme
            .map(|t| t.palette.primary)
            .unwrap_or_else(|| hsla_from_rgb_u8(37, 99, 235, 1.0));
        let focus_key = ElementId::Name(SharedString::from(format!("{}-focus", self.id)));
        let fh = match self.focus_handle {
            Some(ref fh) => fh.clone(),
            None => window
                .use_keyed_state(focus_key, cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone(),
        };
        let is_focused = fh.is_focused(window);

        let label = SharedString::from(self.format_display());
        let mut pill = div()
            .id(self.id)
            .flex()
            .items_center()
            .justify_center()
            .h(px(26.0))
            .px(px(8.0))
            .rounded(px(6.0))
            .bg(bg)
            .border_1()
            .border_color(if is_focused { focus_col } else { border })
            .text_size(px(12.0))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(fg)
            .child(label);

        pill = pill.track_focus(&fh);
        if !self.disabled {
            let fh_click = fh;
            pill = pill.on_mouse_down(MouseButton::Left, move |_, win, app| {
                win.focus(&fh_click, app);
            });
        }

        if self.disabled {
            pill = pill.opacity(0.5);
        } else if let Some(cb) = self.on_change {
            let (cur, min, max, step) = (self.value, self.min, self.max, self.step);
            pill = pill
                .cursor_pointer()
                .on_key_down(move |ev: &KeyDownEvent, win, app| {
                    let delta = match ev.keystroke.key.as_str() {
                        "up" | "arrowup" | "right" | "arrowright" => step,
                        "down" | "arrowdown" | "left" | "arrowleft" => -step,
                        "pageup" => step * 10.0,
                        "pagedown" => -step * 10.0,
                        _ => return,
                    };
                    let next = normalize_range_value(cur + delta, min, max, step);
                    if (next - cur).abs() > 1e-12 {
                        cb(next, win, app);
                    }
                    app.stop_propagation();
                });
        }

        pill
    }
}

/// Bohr text input box (`36px` field height, `10px` radius, focus ring, optional prefix/clear).
#[derive(IntoElement)]
pub struct BohrInput {
    id: ElementId,
    value: SharedString,
    placeholder: SharedString,
    prefix_icon: Option<ThemeIconSlot>,
    clearable: bool,
    masked: bool,
    disabled: bool,
    focus_handle: Option<FocusHandle>,
    on_change: Option<Rc<dyn Fn(String, &mut Window, &mut App)>>,
    on_submit: Option<Rc<dyn Fn(&str, &mut Window, &mut App)>>,
    on_clear: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    style: StyleRefinement,
}

impl BohrInput {
    pub fn new(id: impl Into<ElementId>, value: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            value: value.into(),
            placeholder: SharedString::default(),
            prefix_icon: None,
            clearable: false,
            masked: false,
            disabled: false,
            focus_handle: None,
            on_change: None,
            on_submit: None,
            on_clear: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn prefix_icon(mut self, slot: ThemeIconSlot) -> Self {
        self.prefix_icon = Some(slot);
        self
    }

    pub fn clearable(mut self, clearable: bool) -> Self {
        self.clearable = clearable;
        self
    }

    pub fn masked(mut self, masked: bool) -> Self {
        self.masked = masked;
        self
    }

    /// Computes rendered text (`•` bullets when masked and non-empty, or placeholder when empty).
    pub fn format_display_text(value: &str, placeholder: &str, masked: bool) -> SharedString {
        if value.is_empty() {
            SharedString::from(placeholder.to_string())
        } else if masked {
            SharedString::from("•".repeat(value.chars().count()))
        } else {
            SharedString::from(value.to_string())
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn track_focus(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    pub fn on_change(mut self, handler: impl Fn(String, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    pub fn on_submit(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_submit = Some(Rc::new(handler));
        self
    }

    pub fn on_clear(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_clear = Some(Rc::new(handler));
        self
    }
}

impl Styled for BohrInput {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for BohrInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::try_global(cx);
        let bg = theme
            .map(|t| t.palette.card_bg)
            .unwrap_or_else(|| hsla_from_rgb_u8(24, 24, 28, 1.0));
        let border = theme
            .map(|t| t.palette.card_border)
            .unwrap_or_else(|| Hsla::white().opacity(0.14));
        let focus_col = theme
            .map(|t| t.palette.primary)
            .unwrap_or_else(|| hsla_from_rgb_u8(37, 99, 235, 1.0));
        let fg = theme.map(|t| t.palette.fg).unwrap_or_else(Hsla::white);
        let muted = theme
            .map(|t| t.palette.fg_muted)
            .unwrap_or_else(|| Hsla::white().opacity(0.55));
        let hover_bg = theme
            .map(|t| t.palette.hover_bg)
            .unwrap_or_else(|| Hsla::white().opacity(0.08));
        let radius = theme
            .map(|t| t.palette.search_radius)
            .unwrap_or_else(|| px(10.0));

        let focus_key = ElementId::Name(SharedString::from(format!("{}-focus", self.id)));
        let fh = match self.focus_handle {
            Some(ref fh) => fh.clone(),
            None => window
                .use_keyed_state(focus_key, cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone(),
        };
        let is_focused = fh.is_focused(window);
        let show_placeholder = self.value.is_empty();
        let display_text =
            Self::format_display_text(self.value.as_ref(), self.placeholder.as_ref(), self.masked);

        let mut field = div().id(self.id.clone());
        *field.style() = self.style;
        field = field
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(px(CONTROL_HEIGHT_FIELD_PX))
            .px(px(12.0))
            .rounded(radius)
            .bg(bg)
            .border_1()
            .border_color(if is_focused { focus_col } else { border })
            .text_size(px(14.0))
            .track_focus(&fh);

        if !self.disabled {
            let fh_click = fh;
            field = field.on_mouse_down(MouseButton::Left, move |_, win, app| {
                win.focus(&fh_click, app);
            });
        }
        if is_focused {
            field = field.shadow(vec![gpui::BoxShadow {
                color: focus_col.opacity(0.16),
                offset: point(px(0.0), px(0.0)),
                blur_radius: px(0.0),
                spread_radius: px(3.0),
                inset: false,
            }]);
        }

        if let Some(slot) = self.prefix_icon {
            field = field.child(ThemeIcon::new(slot).size(px(15.0)).color(muted));
        }

        field = field.child(
            div()
                .flex_1()
                .min_w_0()
                .text_ellipsis()
                .text_color(if show_placeholder { muted } else { fg })
                .child(display_text),
        );

        if self.clearable && !show_placeholder && !self.disabled {
            let clear_id = ElementId::Name(SharedString::from(format!("{}-clear", self.id)));
            let on_clr = self.on_clear.clone();
            let on_chg = self.on_change.clone();
            field = field.child(
                div()
                    .id(clear_id)
                    .size(px(22.0))
                    .rounded(px(999.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(move |_, win, app| {
                        if let Some(ref f) = on_clr {
                            f(win, app);
                        } else if let Some(ref c) = on_chg {
                            c(String::new(), win, app);
                        }
                    })
                    .child(
                        ThemeIcon::new(ThemeIconSlot::LibraryClear)
                            .size(px(12.0))
                            .color(muted),
                    ),
            );
        }

        if self.disabled {
            field = field.opacity(0.5);
        } else {
            let current = self.value.to_string();
            let on_chg = self.on_change;
            let on_sub = self.on_submit;
            field = field.on_key_down(move |ev: &KeyDownEvent, win, app| {
                match ev.keystroke.key.as_str() {
                    "enter" => {
                        if let Some(ref sub) = on_sub {
                            sub(&current, win, app);
                        }
                    }
                    "backspace" => {
                        if let Some(ref chg) = on_chg {
                            let mut next = current.clone();
                            next.pop();
                            chg(next, win, app);
                        }
                    }
                    "escape" => {
                        if let Some(ref chg) = on_chg {
                            chg(String::new(), win, app);
                        }
                    }
                    _ => {
                        if let Some(ref key_char) = ev.keystroke.key_char {
                            if !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.alt {
                                if let Some(ref chg) = on_chg {
                                    let mut next = current.clone();
                                    next.push_str(key_char);
                                    chg(next, win, app);
                                }
                            }
                        }
                    }
                }
            });
        }

        field
    }
}

/// Bohr search bar built atop [`BohrInput`] with `ThemeIconSlot::LibrarySearch` & clear action.
#[derive(IntoElement)]
pub struct SearchField {
    inner: BohrInput,
}

impl SearchField {
    pub fn new(id: impl Into<ElementId>, query: impl Into<SharedString>) -> Self {
        Self {
            inner: BohrInput::new(id, query)
                .prefix_icon(ThemeIconSlot::LibrarySearch)
                .placeholder("搜索曲目、歌手或专辑...")
                .clearable(true),
        }
    }

    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.inner = self.inner.placeholder(placeholder);
        self
    }

    pub fn track_focus(mut self, handle: FocusHandle) -> Self {
        self.inner = self.inner.track_focus(handle);
        self
    }

    pub fn on_change(mut self, handler: impl Fn(String, &mut Window, &mut App) + 'static) -> Self {
        self.inner = self.inner.on_change(handler);
        self
    }

    pub fn on_submit(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.inner = self.inner.on_submit(handler);
        self
    }

    pub fn on_clear(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.inner = self.inner.on_clear(handler);
        self
    }
}

impl Styled for SearchField {
    fn style(&mut self) -> &mut StyleRefinement {
        self.inner.style()
    }
}

impl RenderOnce for SearchField {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        self.inner
    }
}

/// Option descriptor for [`BohrSelect`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectOption {
    pub id: SharedString,
    pub label: SharedString,
}

impl SelectOption {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
        }
    }
}

/// Dropdown select trigger + anchored [`PopoverSurface`] option list.
#[derive(IntoElement)]
pub struct BohrSelect {
    id: ElementId,
    selected_id: SharedString,
    options: Vec<SelectOption>,
    open: bool,
    disabled: bool,
    on_toggle: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
    on_select: Option<Rc<dyn Fn(&SharedString, &mut Window, &mut App)>>,
    style: StyleRefinement,
}

impl BohrSelect {
    pub fn new(
        id: impl Into<ElementId>,
        selected_id: impl Into<SharedString>,
        options: Vec<SelectOption>,
    ) -> Self {
        Self {
            id: id.into(),
            selected_id: selected_id.into(),
            options,
            open: false,
            disabled: false,
            on_toggle: None,
            on_select: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_toggle(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }

    pub fn on_select(
        mut self,
        handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl Styled for BohrSelect {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for BohrSelect {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::try_global(cx);
        let bg = theme
            .map(|t| t.palette.card_bg)
            .unwrap_or_else(|| hsla_from_rgb_u8(28, 30, 36, 1.0));
        let border = theme
            .map(|t| t.palette.card_border)
            .unwrap_or_else(|| Hsla::white().opacity(0.14));
        let fg = theme.map(|t| t.palette.fg).unwrap_or_else(Hsla::white);
        let muted = theme
            .map(|t| t.palette.fg_muted)
            .unwrap_or_else(|| Hsla::white().opacity(0.6));
        let hover_bg = theme
            .map(|t| t.palette.hover_bg)
            .unwrap_or_else(|| Hsla::white().opacity(0.08));
        let primary = theme
            .map(|t| t.palette.primary)
            .unwrap_or_else(|| hsla_from_rgb_u8(37, 99, 235, 1.0));
        let primary_soft = theme
            .map(|t| t.palette.primary_soft)
            .unwrap_or_else(|| primary.opacity(0.12));
        let radius = theme
            .map(|t| t.palette.control_radius_md)
            .unwrap_or_else(|| px(10.0));

        let selected_label = self
            .options
            .iter()
            .find(|opt| opt.id == self.selected_id)
            .map(|opt| opt.label.clone())
            .unwrap_or_else(|| self.selected_id.clone());

        let mut trigger = div()
            .id(ElementId::Name(SharedString::from(format!(
                "{}-trigger",
                self.id
            ))))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .h(px(CONTROL_HEIGHT_FIELD_PX))
            .px(px(12.0))
            .rounded(radius)
            .bg(bg)
            .border_1()
            .border_color(if self.open { primary } else { border })
            .text_size(px(13.0))
            .text_color(fg)
            .child(div().text_ellipsis().child(selected_label))
            .child(
                ThemeIcon::new(ThemeIconSlot::NavigationCollapse)
                    .size(px(12.0))
                    .color(muted),
            );

        if self.disabled {
            trigger = trigger.opacity(0.5);
        } else {
            trigger = trigger.cursor_pointer().hover(move |s| s.bg(hover_bg));
            if let Some(toggle_cb) = self.on_toggle.clone() {
                let next_open = !self.open;
                trigger = trigger.on_click(move |_, win, app| toggle_cb(next_open, win, app));
            }
        }

        let mut root = div().relative().flex().flex_col();
        *root.style() = self.style;
        root = root.child(trigger);

        if self.open && !self.options.is_empty() {
            let pop_id = ElementId::Name(SharedString::from(format!("{}-popover", self.id)));
            let mut pop = PopoverSurface::new(pop_id)
                .corner_radius(radius)
                .padding(px(4.0))
                .min_w(px(160.0))
                .gap(px(2.0));

            for (idx, opt) in self.options.into_iter().enumerate() {
                let is_selected = opt.id == self.selected_id;
                let item_id = ElementId::Name(SharedString::from(format!("{}-opt-{idx}", self.id)));
                let opt_id = opt.id;
                let on_sel = self.on_select.clone();
                let on_tog = self.on_toggle.clone();
                let mut item = div()
                    .id(item_id)
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(30.0))
                    .px(px(10.0))
                    .rounded(px(7.0))
                    .text_size(px(13.0))
                    .text_color(if is_selected { primary } else { fg })
                    .bg(if is_selected {
                        primary_soft
                    } else {
                        Hsla::transparent_black()
                    })
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(move |_, win, app| {
                        if let Some(ref sel) = on_sel {
                            sel(&opt_id, win, app);
                        }
                        if let Some(ref tog) = on_tog {
                            tog(false, win, app);
                        }
                    })
                    .child(div().text_ellipsis().child(opt.label));

                if is_selected {
                    item = item.child(
                        ThemeIcon::new(ThemeIconSlot::LibrarySelected)
                            .size(px(13.0))
                            .color(primary),
                    );
                }
                pop = pop.child(item);
            }

            let float_anchor = div().h_0().w_full().child(
                deferred(
                    anchored()
                        .snap_to_window()
                        .anchor(Anchor::TopLeft)
                        .offset(point(px(0.0), px(4.0)))
                        .child(div().occlude().child(pop)),
                )
                .with_priority(10),
            );
            root = root.child(float_anchor);
        }

        root
    }
}

/// Exact `ExplicitBadge.vue` indicator (`14px x 14px`, `2px` radius, `neutral-500` bg, `card-bg` fg, `10px` bold `"E"`).
#[derive(IntoElement)]
pub struct ExplicitBadge;

impl ExplicitBadge {
    pub const fn new() -> Self {
        Self
    }
}

impl Default for ExplicitBadge {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderOnce for ExplicitBadge {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::try_global(cx);
        let bg = theme
            .map(|t| t.palette.neutral_500)
            .unwrap_or_else(|| hsla_from_rgb_u8(100, 116, 139, 1.0));
        let fg = theme.map(|t| t.palette.card_bg).unwrap_or_else(Hsla::white);

        div()
            .size(px(14.0))
            .flex_shrink_0()
            .rounded(px(2.0))
            .bg(bg)
            .text_color(fg)
            .text_size(px(10.0))
            .font_weight(gpui::FontWeight::BOLD)
            .line_height(px(14.0))
            .flex()
            .items_center()
            .justify_center()
            .child("E")
    }
}

/// Single-layer rounded cover container (`CoverImg.vue` + `PlayerBarContour`) enforcing
/// single-pass clip contour and clean `scale(1.05)` hover magnification without nested radius seams.
#[derive(IntoElement)]
pub struct CoverImg {
    source: Option<String>,
    size: Pixels,
    corner_radius: Pixels,
    hover_scale: bool,
    hovered: bool,
    fallback_slot: ThemeIconSlot,
}

impl CoverImg {
    pub fn new(source: Option<String>, size: Pixels, corner_radius: Pixels) -> Self {
        Self {
            source: source.filter(|s| !s.trim().is_empty()),
            size,
            corner_radius,
            hover_scale: false,
            hovered: false,
            fallback_slot: ThemeIconSlot::NavigationAlbums,
        }
    }

    pub fn hover_scale(mut self, enabled: bool, hovered: bool) -> Self {
        self.hover_scale = enabled;
        self.hovered = hovered;
        self
    }

    pub fn fallback_slot(mut self, slot: ThemeIconSlot) -> Self {
        self.fallback_slot = slot;
        self
    }
}

impl RenderOnce for CoverImg {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::try_global(cx);
        let placeholder_bg = theme
            .map(|t| t.palette.subtle_bg)
            .unwrap_or_else(|| hsla_from_rgb_u8(30, 41, 59, 0.7));
        let border_col = theme
            .map(|t| t.palette.card_border)
            .unwrap_or_else(|| Hsla::white().opacity(0.08));
        let icon_col = theme
            .map(|t| t.palette.fg_muted)
            .unwrap_or_else(|| Hsla::white().opacity(0.45));

        let scale = if self.hover_scale && self.hovered {
            1.05_f32
        } else {
            1.0_f32
        };
        let size_px = f32::from(self.size);
        let inner_w = px(size_px * scale);
        let inner_h = px(size_px * scale);
        let offset = px(-0.5 * size_px * (scale - 1.0));
        let icon_px = px((size_px * 0.42).clamp(14.0, 44.0));
        let fallback_slot = self.fallback_slot;

        let mut frame = div()
            .relative()
            .size(self.size)
            .flex_shrink_0()
            .rounded(self.corner_radius)
            .overflow_hidden()
            .bg(placeholder_bg)
            .border_1()
            .border_color(border_col);

        if let Some(src) = self.source {
            let icon_c = icon_col;
            let bg_c = placeholder_bg;
            frame = frame.child(
                div()
                    .absolute()
                    .top(offset)
                    .left(offset)
                    .w(inner_w)
                    .h(inner_h)
                    .rounded(self.corner_radius)
                    .overflow_hidden()
                    .child(
                        img(resolve_image_source(&src))
                            .size_full()
                            .rounded(self.corner_radius)
                            .object_fit(ObjectFit::Cover)
                            .with_fallback(move || {
                                div()
                                    .size_full()
                                    .bg(bg_c)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        ThemeIcon::new(fallback_slot).size(icon_px).color(icon_c),
                                    )
                                    .into_any_element()
                            }),
                    ),
            );
        } else {
            frame = frame.child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ThemeIcon::new(fallback_slot).size(icon_px).color(icon_col)),
            );
        }

        frame
    }
}

/// Pure thumb geometry (`top_px`, `thumb_height_px`) for [`OverlayScrollbar`].
pub fn compute_scrollbar_thumb(
    track_len_px: f32,
    content_len_px: f32,
    scroll_offset_px: f32,
    min_thumb_px: f32,
) -> Option<(f32, f32)> {
    if track_len_px <= 0.0 || content_len_px <= track_len_px + 0.5 {
        return None;
    }
    let ratio = (track_len_px / content_len_px).clamp(0.0, 1.0);
    let thumb_h = (track_len_px * ratio).max(min_thumb_px).min(track_len_px);
    let max_scroll = (content_len_px - track_len_px).max(1.0);
    let progress = (scroll_offset_px / max_scroll).clamp(0.0, 1.0);
    let max_top = (track_len_px - thumb_h).max(0.0);
    Some((progress * max_top, thumb_h))
}

/// Auto-hiding translucent overlay scrollbar matching `base.css` (`10px` track, `4px -> 6px` thumb).
#[derive(IntoElement)]
pub struct OverlayScrollbar {
    id: ElementId,
    viewport_len: Pixels,
    content_len: Pixels,
    scroll_offset: Pixels,
    near: bool,
    active: bool,
    hovered_thumb: bool,
    scroll_handle: Option<ScrollHandle>,
    on_scroll_ratio: Option<Rc<dyn Fn(f32, &mut Window, &mut App)>>,
}

impl OverlayScrollbar {
    pub fn new(
        id: impl Into<ElementId>,
        viewport_len: Pixels,
        content_len: Pixels,
        scroll_offset: Pixels,
    ) -> Self {
        Self {
            id: id.into(),
            viewport_len,
            content_len,
            scroll_offset,
            near: false,
            active: false,
            hovered_thumb: false,
            scroll_handle: None,
            on_scroll_ratio: None,
        }
    }

    /// Reads current viewport, max offset, and scroll offset from a GPUI [`ScrollHandle`].
    pub fn from_scroll_handle(id: impl Into<ElementId>, handle: &ScrollHandle) -> Self {
        let bounds = handle.bounds();
        let viewport = bounds.size.height.max(px(0.0));
        let max_off = handle.max_offset().y.max(px(0.0));
        let offset = (-handle.offset().y).clamp(px(0.0), max_off);
        Self::new(id, viewport, viewport + max_off, offset).scroll_handle(handle.clone())
    }

    pub fn near(mut self, near: bool) -> Self {
        self.near = near;
        self
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn hovered_thumb(mut self, hovered: bool) -> Self {
        self.hovered_thumb = hovered;
        self
    }

    pub fn scroll_handle(mut self, handle: ScrollHandle) -> Self {
        self.scroll_handle = Some(handle);
        self
    }

    pub fn on_scroll_ratio(
        mut self,
        handler: impl Fn(f32, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_scroll_ratio = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for OverlayScrollbar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::try_global(cx);
        let thumb_idle = theme
            .map(|t| t.palette.scrollbar_thumb)
            .unwrap_or_else(|| hsla_from_rgb_u8(212, 212, 216, 0.28));
        let thumb_hover = theme
            .map(|t| t.palette.scrollbar_thumb_hover)
            .unwrap_or_else(|| hsla_from_rgb_u8(244, 244, 245, 0.50));

        let Some((top_px, height_px)) = compute_scrollbar_thumb(
            f32::from(self.viewport_len),
            f32::from(self.content_len),
            f32::from(self.scroll_offset),
            24.0,
        ) else {
            return div()
                .w(px(SCROLLBAR_TRACK_WIDTH_PX))
                .h_full()
                .into_any_element();
        };

        let (bounds_slot, dragging_slot) = use_persistent_drag_state(&self.id, window, cx);
        let is_dragging = *dragging_slot.lock();
        let visible = self.near || self.active || self.hovered_thumb || is_dragging;
        let thumb_w = if self.hovered_thumb || is_dragging {
            SCROLLBAR_THUMB_HOVER_PX
        } else {
            SCROLLBAR_THUMB_IDLE_PX
        };
        let thumb_left = (SCROLLBAR_TRACK_WIDTH_PX - thumb_w) * 0.5;
        let thumb_color = if !visible {
            Hsla::transparent_black()
        } else if self.hovered_thumb || is_dragging {
            thumb_hover
        } else {
            thumb_idle
        };

        let bounds_cap = bounds_slot.clone();

        let _ = bounds_cap;
        let track = div()
            .id(self.id)
            .relative()
            .w(px(SCROLLBAR_TRACK_WIDTH_PX))
            .h_full()
            .bg(Hsla::transparent_black())
            .child(
                div()
                    .absolute()
                    .top(px(top_px))
                    .left(px(thumb_left))
                    .w(px(thumb_w))
                    .h(px(height_px))
                    .rounded(px(999.0))
                    .bg(thumb_color),
            );

        let handle_opt = self.scroll_handle;
        let cb_opt = self.on_scroll_ratio;
        let track = wire_track_drag(
            track,
            bounds_slot,
            dragging_slot,
            Rc::new(move |rect, pos, _committed, window, app| {
                let ratio = pointer_vertical_ratio(rect, pos.y);
                if let Some(ref handle) = handle_opt {
                    let cur = handle.offset();
                    let max_y = f32::from(handle.max_offset().y).max(0.0);
                    handle.set_offset(point(cur.x, px(-(ratio * max_y))));
                    window.refresh();
                }
                if let Some(ref cb) = cb_opt {
                    cb(ratio, window, app);
                }
            }),
        );

        track.into_any_element()
    }
}

fn pointer_vertical_ratio(bounds: &Bounds<Pixels>, pointer_y: Pixels) -> f32 {
    if bounds.size.height <= px(0.0) {
        return 0.0;
    }
    ((pointer_y - bounds.origin.y) / bounds.size.height).clamp(0.0, 1.0)
}
