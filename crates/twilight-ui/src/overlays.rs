//! Overlay shells (`ModalDialogShell`, `PopoverSurface`, `ContextMenuOverlay`, `ToastBanner`)
//! and osu!lazer-style exponential frame smoother (`SmoothedValue`).

use crate::gpu_surfaces::LiquidGlassBox;
use crate::icons::ThemeIcon;
use crate::theme_cx::{ActiveThemeState, hsla_from_rgb_u8};
use gpui::{
    AnyElement, App, BoxShadow, ClickEvent, ElementId, Hsla, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, Pixels, RenderOnce, SharedString,
    StatefulInteractiveElement as _, StyleRefinement, Styled, Window, anchored, deferred, div,
    point, px,
};
use std::rc::Rc;
use twilight_theme::ThemeIconSlot;

/// Exponential per-frame value smoother (`Interpolation.ValueAt` semantics from `useSmoothedValue.ts`).
///
/// Turns stepped playback or spectrum updates into continuous motion while snapping large jumps
/// (`snap_threshold`) immediately and stopping as soon as the delta falls within `epsilon`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SmoothedValue {
    current: f64,
    target: f64,
    tau_ms: f64,
    snap_threshold: f64,
    epsilon: f64,
    settling: bool,
}

impl Default for SmoothedValue {
    fn default() -> Self {
        Self::new(0.0, 120.0, f64::INFINITY, 0.0005)
    }
}

impl SmoothedValue {
    /// Creates a new smoother initialized at `initial` with custom `tau_ms`, `snap_threshold`, and `epsilon`.
    pub const fn new(initial: f64, tau_ms: f64, snap_threshold: f64, epsilon: f64) -> Self {
        Self {
            current: initial,
            target: initial,
            tau_ms: if tau_ms > 0.0 { tau_ms } else { 1.0 },
            snap_threshold: if snap_threshold > 0.0 {
                snap_threshold
            } else {
                0.0
            },
            epsilon: if epsilon > 0.0 { epsilon } else { 1e-6 },
            settling: false,
        }
    }

    /// Creates the standard playback progress bar smoother (`tau = 160ms`, `snap = 2.5%`, `eps = 0.01%`).
    pub const fn for_progress(initial_percent: f64) -> Self {
        Self::new(initial_percent, 160.0, 2.5, 0.01)
    }

    /// Updates the target value. Snaps immediately when `can_animate == false` or jump exceeds `snap_threshold`.
    pub fn set_target(&mut self, next: f64, can_animate: bool) {
        self.target = next;
        let diff = (next - self.current).abs();
        if !can_animate || diff > self.snap_threshold || diff <= self.epsilon {
            self.current = next;
            self.settling = false;
        } else {
            self.settling = true;
        }
    }

    /// Immediately jumps both current and target to `value` without animating.
    pub fn snap_to(&mut self, value: f64) {
        self.current = value;
        self.target = value;
        self.settling = false;
    }

    /// Advances by `dt_ms` milliseconds; returns `true` if further animation frames are required.
    pub fn step(&mut self, dt_ms: f64, can_animate: bool) -> bool {
        if !can_animate {
            self.current = self.target;
            self.settling = false;
            return false;
        }
        let gap = self.target - self.current;
        if gap.abs() <= self.epsilon {
            self.current = self.target;
            self.settling = false;
            return false;
        }
        let dt = dt_ms.max(0.0);
        let alpha = 1.0 - (-dt / self.tau_ms).exp();
        self.current += gap * alpha;
        if (self.target - self.current).abs() <= self.epsilon {
            self.current = self.target;
            self.settling = false;
        } else {
            self.settling = true;
        }
        self.settling
    }

    #[inline]
    pub const fn value(&self) -> f64 {
        self.current
    }

    #[inline]
    pub const fn target(&self) -> f64 {
        self.target
    }

    #[inline]
    pub const fn is_settling(&self) -> bool {
        self.settling
    }
}

/// Modal dialog container matching Twilight Echo's `--te-dialog-radius: 8px` + scrim backdrop.
#[derive(IntoElement)]
pub struct ModalDialogShell {
    id: ElementId,
    title: Option<SharedString>,
    subtitle: Option<SharedString>,
    width: Pixels,
    max_height: Option<Pixels>,
    radius: Option<Pixels>,
    use_glass: bool,
    close_on_backdrop: bool,
    on_dismiss: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    children: Vec<AnyElement>,
    footer: Option<AnyElement>,
}

impl ModalDialogShell {
    /// Creates a centered modal dialog shell with default width `460px` and `--te-dialog-radius` (`8px`).
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            title: None,
            subtitle: None,
            width: px(460.0),
            max_height: None,
            radius: None,
            use_glass: false,
            close_on_backdrop: true,
            on_dismiss: None,
            children: Vec::new(),
            footer: None,
        }
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn width(mut self, width: Pixels) -> Self {
        self.width = width;
        self
    }

    pub fn max_height(mut self, max_height: Pixels) -> Self {
        self.max_height = Some(max_height);
        self
    }

    pub fn corner_radius(mut self, radius: Pixels) -> Self {
        self.radius = Some(radius);
        self
    }

    pub fn use_glass(mut self, use_glass: bool) -> Self {
        self.use_glass = use_glass;
        self
    }

    pub fn close_on_backdrop(mut self, close: bool) -> Self {
        self.close_on_backdrop = close;
        self
    }

    pub fn on_dismiss(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }

    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }
}

impl ParentElement for ModalDialogShell {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ModalDialogShell {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::try_global(cx);
        let mut backdrop = theme
            .map(|t| t.palette.dialog_backdrop)
            .unwrap_or_else(|| hsla_from_rgb_u8(0, 0, 0, 0.58));
        backdrop.a = backdrop.a.max(0.58);
        let card_bg = theme
            .map(|t| t.palette.card_bg)
            .unwrap_or_else(|| hsla_from_rgb_u8(24, 24, 28, 1.0));
        let card_border = theme
            .map(|t| t.palette.card_border)
            .unwrap_or_else(|| Hsla::white().opacity(0.12));
        let fg = theme.map(|t| t.palette.fg).unwrap_or_else(Hsla::white);
        let muted = theme
            .map(|t| t.palette.fg_muted)
            .unwrap_or_else(|| Hsla::white().opacity(0.65));
        let hover_bg = theme
            .map(|t| t.palette.hover_bg)
            .unwrap_or_else(|| Hsla::white().opacity(0.08));
        let radius = self
            .radius
            .or_else(|| theme.map(|t| t.palette.dialog_radius))
            .unwrap_or_else(|| px(8.0));

        let shadows = vec![BoxShadow {
            color: hsla_from_rgb_u8(0, 0, 0, 0.28),
            offset: point(px(0.0), px(18.0)),
            blur_radius: px(48.0),
            spread_radius: px(0.0),
            inset: false,
        }];

        let modal_id = self.id.clone();
        let modal_focus = window
            .use_keyed_state(
                ElementId::Name(SharedString::from(format!("{modal_id}-focus"))),
                cx,
                |win, app| {
                    let fh = app.focus_handle();
                    fh.focus(win, app);
                    fh
                },
            )
            .read(cx)
            .clone();

        let panel_id = ElementId::Name(SharedString::from(format!("{modal_id}-panel")));
        let mut panel_inner = div()
            .id(panel_id)
            .flex()
            .flex_col()
            .w(self.width)
            .max_w_full()
            .p(px(20.0))
            .gap(px(14.0))
            .text_color(fg)
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_click(|_, _, cx| {
                cx.stop_propagation();
            });

        if let Some(mh) = self.max_height {
            panel_inner = panel_inner.max_h(mh);
        }

        if self.title.is_some() || self.on_dismiss.is_some() {
            let mut header = div().flex().items_center().justify_between().gap(px(12.0));
            let mut title_col = div().flex().flex_col().gap(px(2.0)).flex_1().min_w_0();
            if let Some(title) = self.title {
                title_col = title_col.child(
                    div()
                        .text_size(px(16.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .text_ellipsis()
                        .child(title),
                );
            }
            if let Some(sub) = self.subtitle {
                title_col = title_col.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(muted)
                        .text_ellipsis()
                        .child(sub),
                );
            }
            header = header.child(title_col);

            if let Some(ref dismiss) = self.on_dismiss {
                let dismiss_cb = dismiss.clone();
                let close_id = ElementId::Name(SharedString::from(format!("{}-close", self.id)));
                header = header.child(
                    div()
                        .id(close_id)
                        .size(px(28.0))
                        .rounded(px(8.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .on_click(move |_, window, cx| {
                            dismiss_cb(window, cx);
                        })
                        .child(
                            ThemeIcon::new(ThemeIconSlot::LibraryClear)
                                .size(px(14.0))
                                .color(muted),
                        ),
                );
            }
            panel_inner = panel_inner.child(header);
        }

        let mut body = div().flex().flex_col().gap(px(10.0)).min_h_0();
        for child in self.children {
            body = body.child(child);
        }
        panel_inner = panel_inner.child(body);

        if let Some(footer) = self.footer {
            panel_inner = panel_inner.child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .pt(px(4.0))
                    .child(footer),
            );
        }

        let panel = if self.use_glass {
            LiquidGlassBox::new()
                .id(SharedString::from(format!("{modal_id}-glass")))
                .corner_radius(radius)
                .border_color(card_border)
                .box_shadows(shadows)
                .child(panel_inner)
                .into_any_element()
        } else {
            div()
                .bg(card_bg)
                .border_1()
                .border_color(card_border)
                .rounded(radius)
                .shadow(shadows)
                .overflow_hidden()
                .child(panel_inner)
                .into_any_element()
        };

        let mut overlay = div()
            .id(modal_id)
            .track_focus(&modal_focus)
            .absolute()
            .inset_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.0))
            .bg(backdrop);

        if let Some(ref dismiss) = self.on_dismiss {
            let escape_cb = dismiss.clone();
            overlay = overlay.on_key_down(move |ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "escape" {
                    escape_cb(window, cx);
                    cx.stop_propagation();
                }
            });
            if self.close_on_backdrop {
                let backdrop_cb = dismiss.clone();
                overlay = overlay.on_click(move |_, window, cx| {
                    backdrop_cb(window, cx);
                });
            }
        }

        overlay.child(panel)
    }
}

/// Anchored popover panel supporting optional Liquid Glass optics and elevation shadow.
#[derive(IntoElement)]
pub struct PopoverSurface {
    id: ElementId,
    radius: Pixels,
    padding: Pixels,
    use_glass: bool,
    position: Option<gpui::Point<Pixels>>,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl PopoverSurface {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            radius: px(12.0),
            padding: px(8.0),
            use_glass: true,
            position: None,
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }

    pub fn corner_radius(mut self, radius: Pixels) -> Self {
        self.radius = radius;
        self
    }

    pub fn padding(mut self, padding: Pixels) -> Self {
        self.padding = padding;
        self
    }

    pub fn use_glass(mut self, use_glass: bool) -> Self {
        self.use_glass = use_glass;
        self
    }

    /// Anchors the popover at an explicit window coordinate inside a deferred GPUI portal.
    pub fn anchored_at(mut self, position: gpui::Point<Pixels>) -> Self {
        self.position = Some(position);
        self
    }
}

impl ParentElement for PopoverSurface {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for PopoverSurface {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for PopoverSurface {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::try_global(cx);
        let bg = theme
            .map(|t| t.palette.glass_bg_strong)
            .unwrap_or_else(|| hsla_from_rgb_u8(29, 29, 32, 0.96));
        let border = theme
            .map(|t| t.palette.glass_border)
            .unwrap_or_else(|| Hsla::white().opacity(0.14));
        let shadows = theme
            .map(|t| t.palette.glass_shadow.clone())
            .unwrap_or_else(|| {
                vec![BoxShadow {
                    color: hsla_from_rgb_u8(0, 0, 0, 0.26),
                    offset: point(px(0.0), px(12.0)),
                    blur_radius: px(36.0),
                    spread_radius: px(0.0),
                    inset: false,
                }]
            });

        let pop_id = self.id;
        let mut content = div().id(pop_id.clone()).flex().flex_col().p(self.padding);
        *content.style() = self.style;
        for child in self.children {
            content = content.child(child);
        }

        let card = if self.use_glass {
            LiquidGlassBox::new()
                .id(SharedString::from(format!("{pop_id}-glass")))
                .corner_radius(self.radius)
                .border_color(border)
                .box_shadows(shadows)
                .child(content)
                .into_any_element()
        } else {
            div()
                .bg(bg)
                .border_1()
                .border_color(border)
                .rounded(self.radius)
                .shadow(shadows)
                .overflow_hidden()
                .child(content)
                .into_any_element()
        };

        if let Some(pos) = self.position {
            deferred(anchored().position(pos).snap_to_window().child(card))
                .with_priority(10)
                .into_any_element()
        } else {
            card
        }
    }
}

/// Declarative context menu entry item.
#[derive(Clone)]
pub enum ContextMenuEntry {
    Action {
        id: SharedString,
        label: SharedString,
        icon: Option<ThemeIconSlot>,
        shortcut: Option<SharedString>,
        disabled: bool,
        danger: bool,
    },
    Separator,
    SubmenuHeader {
        label: SharedString,
        icon: Option<ThemeIconSlot>,
    },
}

impl ContextMenuEntry {
    pub fn action(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self::Action {
            id: id.into(),
            label: label.into(),
            icon: None,
            shortcut: None,
            disabled: false,
            danger: false,
        }
    }

    pub fn with_icon(mut self, slot: ThemeIconSlot) -> Self {
        match &mut self {
            Self::Action { icon, .. } | Self::SubmenuHeader { icon, .. } => *icon = Some(slot),
            Self::Separator => {}
        }
        self
    }

    pub fn with_shortcut(mut self, shortcut_text: impl Into<SharedString>) -> Self {
        if let Self::Action { shortcut, .. } = &mut self {
            *shortcut = Some(shortcut_text.into());
        }
        self
    }

    pub fn disabled(mut self, value: bool) -> Self {
        if let Self::Action { disabled, .. } = &mut self {
            *disabled = value;
        }
        self
    }

    pub fn danger(mut self, value: bool) -> Self {
        if let Self::Action { danger, .. } = &mut self {
            *danger = value;
        }
        self
    }
}

/// Context menu overlay anchored near a cursor position with keyboard shortcut hints & icons.
#[derive(IntoElement)]
pub struct ContextMenuOverlay {
    id: ElementId,
    entries: Vec<ContextMenuEntry>,
    position: Option<gpui::Point<Pixels>>,
    min_width: Pixels,
    on_select: Option<Rc<dyn Fn(&SharedString, &mut Window, &mut App)>>,
    on_dismiss: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
}

impl ContextMenuOverlay {
    pub fn new(id: impl Into<ElementId>, entries: Vec<ContextMenuEntry>) -> Self {
        Self {
            id: id.into(),
            entries,
            position: None,
            min_width: px(196.0),
            on_select: None,
            on_dismiss: None,
        }
    }

    pub fn position(mut self, pos: gpui::Point<Pixels>) -> Self {
        self.position = Some(pos);
        self
    }

    pub fn min_width(mut self, width: Pixels) -> Self {
        self.min_width = width;
        self
    }

    pub fn on_select(
        mut self,
        handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    pub fn on_dismiss(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for ContextMenuOverlay {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::try_global(cx);
        let fg = theme.map(|t| t.palette.fg).unwrap_or_else(Hsla::white);
        let muted = theme
            .map(|t| t.palette.fg_muted)
            .unwrap_or_else(|| Hsla::white().opacity(0.6));
        let danger = theme
            .map(|t| t.palette.danger)
            .unwrap_or_else(|| hsla_from_rgb_u8(220, 38, 38, 1.0));
        let hover_bg = theme
            .map(|t| t.palette.hover_bg)
            .unwrap_or_else(|| Hsla::white().opacity(0.08));
        let danger_hover = theme
            .map(|t| t.palette.danger_soft)
            .unwrap_or_else(|| hsla_from_rgb_u8(220, 38, 38, 0.14));
        let border = theme
            .map(|t| t.palette.card_border)
            .unwrap_or_else(|| Hsla::white().opacity(0.12));

        let mut list = PopoverSurface::new(ElementId::Name(SharedString::from(format!(
            "{}-surface",
            self.id
        ))))
        .corner_radius(px(10.0))
        .padding(px(6.0))
        .min_w(self.min_width)
        .gap(px(2.0));

        if let Some(pos) = self.position {
            list = list.anchored_at(pos);
        }

        for (idx, entry) in self.entries.into_iter().enumerate() {
            match entry {
                ContextMenuEntry::Separator => {
                    list = list.child(div().h(px(1.0)).mx(px(6.0)).my(px(4.0)).bg(border));
                }
                ContextMenuEntry::SubmenuHeader { label, icon } => {
                    let mut row = div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .px(px(10.0))
                        .py(px(5.0))
                        .text_size(px(11.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(muted);
                    if let Some(slot) = icon {
                        row = row.child(ThemeIcon::new(slot).size(px(13.0)).color(muted));
                    }
                    list = list.child(row.child(label));
                }
                ContextMenuEntry::Action {
                    id: item_id,
                    label,
                    icon,
                    shortcut,
                    disabled,
                    danger: is_danger,
                } => {
                    let text_col = if is_danger { danger } else { fg };
                    let row_hover = if is_danger { danger_hover } else { hover_bg };
                    let el_id =
                        ElementId::Name(SharedString::from(format!("{}-item-{idx}", self.id)));

                    let mut row = div()
                        .id(el_id)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .h(px(30.0))
                        .px(px(10.0))
                        .rounded(px(7.0))
                        .text_size(px(13.0))
                        .text_color(text_col);

                    if disabled {
                        row = row.opacity(0.42);
                    } else {
                        let on_sel = self.on_select.clone();
                        let on_dis = self.on_dismiss.clone();
                        let action_id = item_id.clone();
                        row = row
                            .cursor_pointer()
                            .hover(move |s| s.bg(row_hover))
                            .on_click(move |_: &ClickEvent, window, cx| {
                                if let Some(ref cb) = on_sel {
                                    cb(&action_id, window, cx);
                                }
                                if let Some(ref d) = on_dis {
                                    d(window, cx);
                                }
                            });
                    }

                    let mut left = div().flex().items_center().gap(px(8.0)).min_w_0();
                    if let Some(slot) = icon {
                        let icon_col = if is_danger { danger } else { muted };
                        left = left.child(ThemeIcon::new(slot).size(px(14.0)).color(icon_col));
                    }
                    left = left.child(div().text_ellipsis().child(label));
                    row = row.child(left);

                    if let Some(sc) = shortcut {
                        row = row.child(div().text_size(px(11.0)).text_color(muted).child(sc));
                    }

                    list = list.child(row);
                }
            }
        }

        list
    }
}

/// Visual severity for [`ToastBanner`] matching `AppNoticeHost.vue`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToastKind {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

/// Non-blocking toast notification banner (`--te-toast-radius: 8px` default) with optional action & dismiss.
#[derive(IntoElement)]
pub struct ToastBanner {
    id: ElementId,
    kind: ToastKind,
    title: Option<SharedString>,
    message: SharedString,
    action_label: Option<SharedString>,
    on_action: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    on_dismiss: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    max_width: Pixels,
}

impl ToastBanner {
    pub fn new(id: impl Into<ElementId>, message: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            kind: ToastKind::Info,
            title: None,
            message: message.into(),
            action_label: None,
            on_action: None,
            on_dismiss: None,
            max_width: px(392.0),
        }
    }

    pub fn kind(mut self, kind: ToastKind) -> Self {
        self.kind = kind;
        self
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn action(
        mut self,
        label: impl Into<SharedString>,
        handler: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.action_label = Some(label.into());
        self.on_action = Some(Rc::new(handler));
        self
    }

    pub fn on_dismiss(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }

    pub fn max_width(mut self, max_width: Pixels) -> Self {
        self.max_width = max_width;
        self
    }
}

impl RenderOnce for ToastBanner {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::try_global(cx);
        let radius = theme
            .map(|t| t.palette.toast_radius)
            .unwrap_or_else(|| px(8.0));
        let surface_bg = theme
            .map(|t| t.palette.card_bg.opacity(0.96))
            .unwrap_or_else(|| hsla_from_rgb_u8(28, 30, 36, 0.96));
        let border = theme
            .map(|t| t.palette.card_border)
            .unwrap_or_else(|| Hsla::white().opacity(0.14));
        let fg = theme.map(|t| t.palette.fg).unwrap_or_else(Hsla::white);
        let muted = theme
            .map(|t| t.palette.fg_muted)
            .unwrap_or_else(|| Hsla::white().opacity(0.66));
        let hover_bg = theme
            .map(|t| t.palette.hover_bg)
            .unwrap_or_else(|| Hsla::white().opacity(0.08));

        let intent = match self.kind {
            ToastKind::Info => theme
                .map(|t| t.palette.info)
                .unwrap_or_else(|| hsla_from_rgb_u8(56, 189, 248, 1.0)),
            ToastKind::Success => theme
                .map(|t| t.palette.success)
                .unwrap_or_else(|| hsla_from_rgb_u8(20, 184, 129, 1.0)),
            ToastKind::Warning => theme
                .map(|t| t.palette.warning)
                .unwrap_or_else(|| hsla_from_rgb_u8(245, 158, 11, 1.0)),
            ToastKind::Error => theme
                .map(|t| t.palette.danger)
                .unwrap_or_else(|| hsla_from_rgb_u8(220, 38, 38, 1.0)),
        };

        let symbol_slot = match self.kind {
            ToastKind::Info | ToastKind::Warning => ThemeIconSlot::NavigationNotification,
            ToastKind::Success => ThemeIconSlot::LibrarySelected,
            ToastKind::Error => ThemeIconSlot::NavigationQuiet,
        };

        let shadows = vec![
            BoxShadow {
                color: hsla_from_rgb_u8(0, 0, 0, 0.08),
                offset: point(px(0.0), px(3.0)),
                blur_radius: px(12.0),
                spread_radius: px(0.0),
                inset: false,
            },
            BoxShadow {
                color: hsla_from_rgb_u8(0, 0, 0, 0.04),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(3.0),
                spread_radius: px(0.0),
                inset: false,
            },
        ];

        let mut content = div().flex().flex_col().gap(px(4.0)).flex_1().min_w_0();
        if let Some(title) = self.title {
            content = content.child(
                div()
                    .text_size(px(13.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .child(title),
            );
        }
        content = content.child(
            div()
                .text_size(px(12.0))
                .text_color(muted)
                .child(self.message),
        );

        if let Some(action_label) = self.action_label {
            let act_id = ElementId::Name(SharedString::from(format!("{}-action", self.id)));
            let cb = self.on_action;
            content = content.child(
                div()
                    .id(act_id)
                    .mt(px(4.0))
                    .self_start()
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .bg(intent.opacity(0.12))
                    .text_size(px(12.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(intent)
                    .cursor_pointer()
                    .hover(move |s| s.bg(intent.opacity(0.20)))
                    .on_click(move |_, window, cx| {
                        if let Some(ref f) = cb {
                            f(window, cx);
                        }
                    })
                    .child(action_label),
            );
        }

        let mut card = div()
            .id(self.id.clone())
            .flex()
            .items_start()
            .gap(px(12.0))
            .w_full()
            .max_w(self.max_width)
            .p(px(16.0))
            .rounded(radius)
            .bg(surface_bg)
            .border_1()
            .border_color(border)
            .shadow(shadows)
            .child(
                div()
                    .size(px(32.0))
                    .flex_shrink_0()
                    .rounded(px(10.0))
                    .bg(intent.opacity(0.11))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ThemeIcon::new(symbol_slot).size(px(16.0)).color(intent)),
            )
            .child(content);

        if let Some(dismiss) = self.on_dismiss {
            let close_id = ElementId::Name(SharedString::from(format!("{}-dismiss", self.id)));
            card = card.child(
                div()
                    .id(close_id)
                    .size(px(24.0))
                    .flex_shrink_0()
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(move |_, window, cx| {
                        dismiss(window, cx);
                    })
                    .child(
                        ThemeIcon::new(ThemeIconSlot::LibraryClear)
                            .size(px(12.0))
                            .color(muted),
                    ),
            );
        }

        card
    }
}
