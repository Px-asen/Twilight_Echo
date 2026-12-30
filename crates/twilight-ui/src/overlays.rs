//! Overlay shells (`ModalDialogShell`, `PopoverSurface`, `ContextMenuOverlay`, `ToastBanner`)
//! and osu!lazer-style exponential frame smoother (`SmoothedValue`).

use crate::gpu_surfaces::LiquidGlassBox;
use crate::icons::{ThemeIcon, ui_svg_icon, ui_svgs};
use crate::theme_cx::{ActiveThemeState, hsla_from_rgb_u8};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, BoxShadow, ClickEvent, ElementId, Hsla, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, Pixels, RenderOnce, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, StyleRefinement, Styled, Window, anchored, deferred, div,
    point, px,
};
use std::rc::Rc;
use std::sync::Arc;
use twilight_theme::ThemeIconSlot;

/// Keep diagnostic text out of the normal reading path.
#[derive(IntoElement)]
pub struct TechnicalDetails {
    pub id: &'static str,
    pub text: String,
}

impl RenderOnce for TechnicalDetails {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = crate::ActiveLocaleState::current(cx);
        let state = window.use_keyed_state(self.id, cx, |_, _| false);
        let open = *state.read(cx);
        let title = if open {
            crate::l(locale, "收起技术详情", "Hide technical details")
        } else {
            crate::l(locale, "展开技术详情", "Show technical details")
        };
        let toggle = move |w: &mut Window, cx: &mut App| {
            state.update(cx, |value, _| *value = !*value);
            w.refresh();
        };
        let click = toggle.clone();
        let audit_id = self.id;
        div().min_w_0().flex().flex_col().gap(px(4.))
            .text_size(px(12.)).line_height(px(18.))
            .child(div()
                .on_children_prepainted(move |b, _, cx| crate::audit::record(audit_id.to_string(), b, cx))
                .id(self.id).role(gpui::Role::Button).aria_label(title)
                .tab_index(0).cursor_pointer().underline()
                .on_click(move |_, w, cx| { cx.stop_propagation(); click(w, cx) })
                .on_key_down(move |e, w, cx| {
                    if e.keystroke.key == "enter" {
                        cx.stop_propagation();
                        toggle(w, cx);
                    }
                }).child(title))
            .when(open, |d| d.child(div().id(ElementId::Name(format!("{}-body", self.id).into()))
                .max_h(px(108.)).overflow_y_scroll().whitespace_normal().child(self.text)))
    }
}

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
    motion: Option<crate::dialog_motion::DialogPlanes>,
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
            motion: None,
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

    pub fn motion(mut self, motion: Option<crate::dialog_motion::DialogPlanes>) -> Self {
        self.motion = motion;
        self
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
            .p(px(24.0));
        let (shade,panel) = if let Some(planes)=self.motion {
            (planes.backdrop(div().absolute().inset_0().bg(backdrop)),planes.panel(panel))
        } else {
            (div().absolute().inset_0().bg(backdrop).into_any_element(),panel)
        };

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

        overlay.child(shade).child(panel)
    }
}

/// Anchored popover panel supporting optional Liquid Glass optics and elevation shadow.
#[derive(IntoElement)]
pub struct PopoverSurface {
    id: ElementId,
    radius: Pixels,
    padding: Pixels,
    use_glass: Option<bool>,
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
            use_glass: None,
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
        self.use_glass = Some(use_glass);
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
        use gpui::Refineable;
        content.style().refine(&self.style);
        for child in self.children {
            content = content.child(child);
        }

        let use_glass = self.use_glass.unwrap_or_else(|| {
            theme.is_some_and(|t| t.surface_material == twilight_theme::SurfaceMaterial::LiquidGlass)
        });
        let card = if use_glass {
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
    Submenu {
        id: SharedString,
        label: SharedString,
        entries: Vec<ContextMenuEntry>,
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
            Self::Separator | Self::Submenu { .. } => {}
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
    nested: bool,
    observed_bounds: Option<Rc<std::cell::Cell<Option<gpui::Bounds<Pixels>>>>>,
    on_back: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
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
            nested: false,
            observed_bounds: None,
            on_back: None,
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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window
            .use_keyed_state((self.id.clone(), "focus"), cx, |window, cx| {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                focus
            })
            .read(cx)
            .clone();
        let selected =
            window.use_keyed_state((self.id.clone(), "selection"), cx, |_, _| None::<usize>);
        let active = *selected.read(cx);
        let submenu =
            window.use_keyed_state((self.id.clone(), "submenu"), cx, |_, _| None::<usize>);
        let open_submenu = *submenu.read(cx);
        // Anchor a cascade to its row, not to the bounding box of the two menus:
        // opening a taller submenu at the bottom must not move the row under the cursor.
        let row_rects = window
            .use_keyed_state((self.id.clone(), "row-anchors"), cx, |_, _| {
                Rc::new(std::cell::RefCell::new(std::collections::HashMap::<
                    usize,
                    gpui::Bounds<Pixels>,
                >::new()))
            })
            .read(cx)
            .clone();
        let child_bounds = window
            .use_keyed_state((self.id.clone(), "child-bounds"), cx, |_, _| {
                Rc::new(std::cell::Cell::new(None::<gpui::Bounds<Pixels>>))
            })
            .read(cx)
            .clone();
        let submenu_entries = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                if let ContextMenuEntry::Submenu { entries, .. } = entry {
                    Some((index, entries.clone()))
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        let enabled: Vec<_> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                if let ContextMenuEntry::Action {
                    id,
                    disabled: false,
                    ..
                } = entry
                {
                    Some((index, id.clone()))
                } else if let ContextMenuEntry::Submenu { id, .. } = entry {
                    Some((index, id.clone()))
                } else {
                    None
                }
            })
            .collect();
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

        let scroll = window
            .use_keyed_state((self.id.clone(), "scroll"), cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let margin = px(8.);
        let padding = px(6.);
        // The surface padding and 1px border sit outside the scrolling rows.
        let inset = window.client_inset().unwrap_or_default() + margin + padding + px(1.);
        let mut list = div()
            .id(SharedString::from(format!("{}-rows", self.id)))
            .flex()
            .flex_col()
            .gap(px(2.))
            .max_h((window.viewport_size().height - inset * 2.).max(px(0.)))
            .overflow_y_scroll()
            .track_scroll(&scroll);

        for (idx, entry) in self.entries.into_iter().enumerate() {
            match entry {
                ContextMenuEntry::Submenu {
                    id: sub_id,
                    label,
                    entries: _,
                } => {
                    let opened = submenu.clone();
                    let picked = selected.clone();
                    list = list.child(
                        div()
                            .on_children_prepainted({
                                let key = format!("{}-submenu-{idx}", self.id);
                                let semantic = (!self.nested && !sub_id.trim().is_empty())
                                    .then(|| format!("{}-submenu-{sub_id}", self.id));
                                let anchors = row_rects.clone();
                                move |b, _, cx| {
                                    if let Some(inner) =
                                        b.iter().copied().reduce(|a, b| a.union(&b))
                                    {
                                        // Content padding 6 + border 1 + row padding 10.
                                        let padded = gpui::Bounds::new(
                                            point(
                                                inner.left() - px(17.),
                                                inner.center().y - px(15.),
                                            ),
                                            gpui::size(inner.size.width + px(34.), px(30.)),
                                        );
                                        anchors.borrow_mut().insert(idx, padded);
                                    }
                                    crate::audit::record(key.clone(), b.clone(), cx);
                                    if let Some(ref sem) = semantic
                                        && sem != &key
                                    {
                                        crate::audit::record(sem.clone(), b, cx);
                                    }
                                }
                            })
                            .id(SharedString::from(format!("{}-submenu-{idx}", self.id)))
                            .flex_shrink_0()
                            .h(px(30.))
                            .px(px(10.))
                            .rounded(px(7.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(18.))
                            .text_size(px(13.))
                            .text_color(fg)
                            .bg(if active == Some(idx) {
                                hover_bg
                            } else {
                                Hsla::transparent_black()
                            })
                            .cursor_pointer()
                            .on_hover(move |hover, window, cx| {
                                if *hover {
                                    opened.update(cx, |value, _| *value = Some(idx));
                                    picked.update(cx, |value, _| *value = Some(idx));
                                    window.refresh();
                                }
                            })
                            .on_click({
                                let opened = submenu.clone();
                                move |_, window, cx| {
                                    opened.update(cx, |value, _| *value = Some(idx));
                                    window.refresh();
                                }
                            })
                            .child(label)
                            .child("›"),
                    );
                }
                ContextMenuEntry::Separator => {
                    list = list.child(
                        div()
                            .flex_shrink_0()
                            .h(px(1.))
                            .mx(px(6.))
                            .my(px(4.))
                            .bg(border),
                    );
                }
                ContextMenuEntry::SubmenuHeader { label, icon } => {
                    let mut row = div()
                        .flex_shrink_0()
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
                        .on_children_prepainted({
                            let id = el_id.to_string();
                            let semantic = (!self.nested && !item_id.trim().is_empty())
                                .then(|| format!("{}-item-{item_id}", self.id));
                            move |bounds, _, cx| {
                                crate::audit::record(id.clone(), bounds.clone(), cx);
                                if let Some(ref sem) = semantic
                                    && sem != &id
                                {
                                    crate::audit::record(sem.clone(), bounds, cx);
                                }
                            }
                        })
                        .id(el_id)
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .h(px(30.0))
                        .px(px(10.0))
                        .rounded(px(7.0))
                        .text_size(px(13.0))
                        .text_color(text_col)
                        .when(active == Some(idx), |row| row.bg(row_hover));

                    if disabled {
                        row = row.opacity(0.42);
                    } else {
                        let on_sel = self.on_select.clone();
                        let on_dis = self.on_dismiss.clone();
                        let action_id = item_id.clone();
                        row = row
                            .cursor_pointer()
                            .on_hover({
                                let submenu = submenu.clone();
                                let selected = selected.clone();
                                move |hover, window, cx| {
                                    if *hover {
                                        submenu.update(cx, |value, _| *value = None);
                                        selected.update(cx, |value, _| *value = Some(idx));
                                        window.refresh();
                                    }
                                }
                            })
                            .hover(move |s| s.bg(row_hover))
                            .on_click(move |_: &ClickEvent, window, cx| {
                                cx.stop_propagation();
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

        let scrollbar = crate::OverlayScrollbar::from_scroll_handle(
            SharedString::from(format!("{}-scrollbar", self.id)),
            &scroll,
        )
        .near(true);
        let surface = PopoverSurface::new(SharedString::from(format!("{}-surface", self.id)))
            .corner_radius(px(10.))
            .padding(padding)
            .use_glass(false)
            .min_w(self.min_width)
            .relative()
            .child(list)
            .child(
                div()
                    .absolute()
                    .top(padding)
                    .bottom(padding)
                    .right_0()
                    .child(scrollbar),
            );
        let dismiss_out = self.on_dismiss.clone();
        let dismiss_key = self.on_dismiss.clone();
        let select_key = self.on_select.clone();
        let back = self.on_back.clone();
        let child = open_submenu
            .and_then(|index| {
                submenu_entries
                    .iter()
                    .find(|(i, _)| *i == index)
                    .map(|(_, entries)| (index, entries.clone()))
            })
            .and_then(|(index, entries)| {
                let row = *row_rects.borrow().get(&index)?;
                let open = submenu.clone();
                let parent_focus = focus.clone();
                let mut child = ContextMenuOverlay::new(
                    SharedString::from(format!("{}-child-{index}", self.id)),
                    entries,
                );
                child.nested = true;
                child.observed_bounds = Some(child_bounds.clone());
                child.on_select = self.on_select.clone();
                child.on_dismiss = self.on_dismiss.clone();
                child.on_back = Some(Rc::new(move |window, cx| {
                    open.update(cx, |value, _| *value = None);
                    window.focus(&parent_focus, cx);
                    window.refresh();
                }));
                Some(
                    deferred(
                        anchored()
                            .attach(row, gpui::Anchor::TopRight)
                            .offset(point(px(2.), px(0.)))
                            .snap_to_window_with_margin(margin)
                            .child(child),
                    )
                    .with_priority(21)
                    .into_any_element(),
                )
            });
        let root = div()
            .on_children_prepainted({
                let id = format!("{}-surface", self.id);
                let bounds = self.observed_bounds.clone();
                move |b, _, cx| {
                    if let Some(bounds) = &bounds {
                        bounds.set(b.first().copied());
                    }
                    crate::audit::record(id.clone(), b, cx)
                }
            })
            .id(self.id.clone())
            .occlude()
            .track_focus(&focus)
            .flex()
            .items_start()
            .gap(px(2.))
            .when(!self.nested, |root| {
                root.on_mouse_down_out(move |event, window, cx| {
                    if open_submenu.is_some()
                        && child_bounds
                            .get()
                            .is_some_and(|bounds| bounds.contains(&event.position))
                    {
                        return;
                    }
                    if let Some(dismiss) = &dismiss_out {
                        dismiss(window, cx);
                    }
                })
            })
            .on_key_down(move |event, window, cx| {
                let key = event.keystroke.key.as_str();
                match key {
                    "escape" => {
                        if let Some(back) = &back {
                            back(window, cx);
                        } else if let Some(dismiss) = &dismiss_key {
                            dismiss(window, cx);
                        }
                    }
                    "left" if back.is_some() => {
                        if let Some(back) = &back {
                            back(window, cx);
                        }
                    }
                    "up" | "down" if !enabled.is_empty() => {
                        let current = selected
                            .read(cx)
                            .and_then(|index| enabled.iter().position(|(row, _)| *row == index));
                        let next = match (current, key) {
                            (Some(index), "up") => (index + enabled.len() - 1) % enabled.len(),
                            (Some(index), _) => (index + 1) % enabled.len(),
                            (None, "up") => enabled.len() - 1,
                            (None, _) => 0,
                        };
                        scroll.scroll_to_item(enabled[next].0);
                        selected.update(cx, |value, cx| {
                            *value = Some(enabled[next].0);
                            cx.notify();
                        });
                        submenu.update(cx, |value, _| *value = None);
                        window.refresh();
                    }
                    "enter" | "space" | "right" => {
                        if let Some((index, id)) = enabled
                            .iter()
                            .find(|(index, _)| Some(*index) == *selected.read(cx))
                        {
                            if submenu_entries.iter().any(|(i, _)| i == index) {
                                submenu.update(cx, |value, _| *value = Some(*index));
                                window.refresh();
                            } else if key != "right" {
                                if let Some(select) = &select_key {
                                    select(id, window, cx);
                                }
                                if let Some(dismiss) = &dismiss_key {
                                    dismiss(window, cx);
                                }
                            }
                        }
                    }
                    _ => return,
                }
                cx.stop_propagation();
            })
            .child(surface)
            .children(child);
        if let Some(position) = self.position {
            deferred(
                anchored()
                    .position(position)
                    .snap_to_window_with_margin(margin)
                    .child(root),
            )
            .with_priority(20)
            .into_any_element()
        } else {
            root.into_any_element()
        }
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

impl ToastKind {
    /// Default Chinese intent label matching `AppNoticeHost.vue` (`NOTICE_KIND_META`).
    pub const fn default_label(self) -> &'static str {
        self.localized_label(crate::UiLocale::ZhCn)
    }

    /// Localized intent label for [`ToastBanner`] matching `AppNoticeHost.vue`.
    pub const fn localized_label(self, locale: crate::UiLocale) -> &'static str {
        match self {
            Self::Info => crate::l(locale, "提示", "Notice"),
            Self::Success => crate::l(locale, "已完成", "Done"),
            Self::Warning => crate::l(locale, "请留意", "Warning"),
            Self::Error => crate::l(locale, "需要处理", "Action needed"),
        }
    }
}

/// Optional interactive action button attached to a [`GlobalNoticeRequest`].
#[derive(Clone)]
pub struct GlobalNoticeAction {
    pub label: SharedString,
    pub on_run: Arc<dyn Fn(&mut Window, &mut App) + Send + Sync>,
}

/// Cross-crate notice payload emitted into [`GlobalNoticeBus`].
#[derive(Clone)]
pub struct GlobalNoticeRequest {
    pub kind: ToastKind,
    pub title: Option<SharedString>,
    pub message: SharedString,
    pub dedupe_key: Option<String>,
    pub sticky: Option<bool>,
    pub duration_ms: Option<u64>,
    pub fresh: bool,
    pub action: Option<GlobalNoticeAction>,
}

impl GlobalNoticeRequest {
    pub fn new(kind: ToastKind, message: impl Into<SharedString>) -> Self {
        Self {
            kind,
            title: None,
            message: message.into(),
            dedupe_key: None,
            sticky: None,
            duration_ms: None,
            fresh: false,
            action: None,
        }
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn dedupe_key(mut self, key: impl Into<String>) -> Self {
        self.dedupe_key = Some(key.into());
        self
    }

    pub fn sticky(mut self, sticky: bool) -> Self {
        self.sticky = Some(sticky);
        self
    }

    pub fn duration_ms(mut self, duration_ms: u64) -> Self {
        self.duration_ms = Some(duration_ms);
        self
    }

    pub fn fresh(mut self, fresh: bool) -> Self {
        self.fresh = fresh;
        self
    }

    pub fn action(
        mut self,
        label: impl Into<SharedString>,
        on_run: impl Fn(&mut Window, &mut App) + Send + Sync + 'static,
    ) -> Self {
        self.action = Some(GlobalNoticeAction {
            label: label.into(),
            on_run: Arc::new(on_run),
        });
        self
    }
}

/// GPUI global bus allowing any UI crate to push floating notices into `AppNoticeHost`.
#[derive(Clone, Default)]
pub struct GlobalNoticeBus {
    pub emit: Option<Arc<dyn Fn(GlobalNoticeRequest, &mut App) + Send + Sync>>,
}

impl gpui::Global for GlobalNoticeBus {}

impl GlobalNoticeBus {
    pub fn dispatch(cx: &mut App, req: GlobalNoticeRequest) -> bool {
        let emit = cx.try_global::<Self>().and_then(|bus| bus.emit.clone());
        if let Some(cb) = emit {
            cb(req, cx);
            true
        } else {
            false
        }
    }
}

/// Non-blocking toast notification banner (`max(12px, --te-toast-radius)`) with optional action & dismiss.
#[derive(IntoElement)]
pub struct ToastBanner {
    id: ElementId,
    kind: ToastKind,
    title: Option<SharedString>,
    message: SharedString,
    action_label: Option<SharedString>,
    action_disabled: bool,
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
            action_disabled: false,
            on_action: None,
            on_dismiss: None,
            max_width: px(400.0),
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

    pub fn action_disabled(mut self, disabled: bool) -> Self {
        self.action_disabled = disabled;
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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::for_window(window,cx);
        let css=|key:&str|theme.and_then(|t| t.runtime.css_variables.get(key)).and_then(|s|crate::parse_css_color(s));
        let radius = theme
            .map(|t| t.palette.toast_radius)
            .unwrap_or_else(|| px(8.0))
            .max(px(12.0));
        let surface_bg=css("--te-surface").or_else(||css("--te-app-bg"))
            .or_else(||theme.map(|t|t.palette.app_bg)).unwrap_or_else(gpui::white).opacity(0.96);
        let border=css("--te-border").unwrap_or_else(||gpui::rgb(0x9ca3af).into()).opacity(0.28);
        let fg = css("--te-text")
            .or_else(|| css("--color-text"))
            .or_else(|| theme.map(|t| t.palette.fg))
            .unwrap_or_else(|| gpui::rgb(0x172033).into());
        let muted=css("--te-settings-text-muted").or_else(||css("--te-text-secondary")).unwrap_or_else(||gpui::rgb(0x626b78).into());
        let hover_bg=fg.opacity(0.07);
        let (color,fallback,glyph)=match self.kind{
            ToastKind::Info=>("--te-primary-500",0x7c4dff,"info-circle"),
            ToastKind::Success=>("--te-success-500",0x20c65e,"check-circle"),
            ToastKind::Warning=>("--te-warning-500",0xf59e0b,"exclamation-triangle"),
            ToastKind::Error=>("--te-danger-500",0xe25565,"exclamation-circle"),
        };
        let intent=css(color).unwrap_or_else(||gpui::rgb(fallback).into());
        let shadows = vec![
            BoxShadow {
                color: hsla_from_rgb_u8(0, 0, 0, 0.04),
                offset: point(px(0.0), px(3.0)),
                blur_radius: px(12.0),
                spread_radius: px(0.0),
                inset: false,
            },
            BoxShadow {
                color: hsla_from_rgb_u8(0, 0, 0, 0.02),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(3.0),
                spread_radius: px(0.0),
                inset: false,
            },
        ];

        let locale = crate::ActiveLocaleState::current(cx);
        let label_text: SharedString = self
            .title
            .unwrap_or_else(|| SharedString::from(self.kind.localized_label(locale)));

        let mut content = div().flex().flex_col().flex_1().min_w_0();
        content = content
            .child(
                div()
                    .text_size(px(12.0))
                    .h(px(23.1)).flex().flex_col().justify_center().line_height(px(20.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .child(label_text),
            )
            .child(
                div()
                    .mt(px(4.0))
                    .text_size(px(13.0))
                    .line_height(px(21.45))
                    .text_color(fg)
                    .child(self.message),
            );

        if let Some(action_label) = self.action_label {
            let act_id = ElementId::Name(SharedString::from(format!("{}-action", self.id)));
            let cb = self.on_action;
            let disabled = self.action_disabled;
            let audit_id=format!("notice-action-{}",self.id);
            let mut btn = div().on_children_prepainted(move |b,_,cx|crate::audit::record(audit_id.clone(),b,cx))
                .id(act_id).role(gpui::Role::Button).aria_label(action_label.clone()).focusable().tab_stop(!disabled)
                .mt(px(10.0))
                .self_start()
                .flex()
                .items_center()
                .gap(px(8.0))
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(7.0))
                .bg(intent.opacity(0.10))
                .text_size(px(12.0)).line_height(px(19.8))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(fg)
                .child(action_label)
                .child(crate::icons::prime_icon("arrow-right",px(10.),fg));
            if disabled {
                btn = btn.opacity(0.6);
            } else {
                btn = btn
                    .cursor_pointer()
                    .hover(move |s| s.bg(intent.opacity(0.18)))
                    .on_click(move |_, window, cx| {
                        if let Some(ref f) = cb {
                            f(window, cx);
                        }
                    });
            }
            content = content.child(btn);
        }

        let mut card = div()
            .id(self.id.clone()).role(if matches!(self.kind,ToastKind::Error){gpui::Role::Alert}else{gpui::Role::Status})
            .flex()
            .items_start()
            .gap(px(12.0))
            .w_full()
            .max_w(self.max_width)
            .p(px(16.0))
            .rounded(radius)
            .relative().border_1().border_color(gpui::transparent_black())
            .shadow(shadows)
            .child(crate::BackdropBlur::new(SharedString::from(format!("toast-backdrop-{}",self.id)),px(20.)).rounded_filter(radius,1.))
            .child(div().absolute().inset_0().bg(surface_bg).rounded(radius).border_1().border_color(border))
            .child(
                div()
                    .size(px(32.0))
                    .flex_shrink_0()
                    .rounded(px(10.0))
                    .bg(intent.opacity(0.11))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(crate::icons::prime_icon(glyph,px(16.),intent)),
            )
            .child(content);

        if let Some(dismiss) = self.on_dismiss {
            let close_id = ElementId::Name(SharedString::from(format!("{}-dismiss", self.id)));
            let audit_id=format!("notice-dismiss-{}",self.id);
            card = card.child(
                div().on_children_prepainted(move |b,_,cx|crate::audit::record(audit_id.clone(),b,cx))
                    .id(close_id).role(gpui::Role::Button).aria_label(crate::l(locale,"关闭通知","Dismiss notification")).focusable().tab_stop(true)
                    .size(px(32.0))
                    .flex_shrink_0()
                    .rounded(px(8.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(move |_, window, cx| {
                        dismiss(window, cx);
                    })
                    .child(
                        crate::icons::prime_icon("times",px(12.),muted),
                    ),
            );
        }

        card
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_notice_request_builders_and_toast_kind_labels() {
        assert_eq!(ToastKind::Info.default_label(), "提示");
        assert_eq!(ToastKind::Success.default_label(), "已完成");
        assert_eq!(ToastKind::Warning.default_label(), "请留意");
        assert_eq!(ToastKind::Error.default_label(), "需要处理");

        let req = GlobalNoticeRequest::new(ToastKind::Error, "音频设备离线")
            .title("错误")
            .dedupe_key("runtime-error")
            .sticky(true)
            .duration_ms(9000)
            .fresh(true)
            .action("重试", |_, _| {});
        assert_eq!(req.kind, ToastKind::Error);
        assert_eq!(req.title.as_deref(), Some("错误"));
        assert_eq!(req.message, "音频设备离线");
        assert_eq!(req.dedupe_key.as_deref(), Some("runtime-error"));
        assert_eq!(req.sticky, Some(true));
        assert_eq!(req.duration_ms, Some(9000));
        assert!(req.fresh);
        assert!(req.action.is_some());
    }
}
