//! Paints a web page drawn by the Linux browser process and gives it the input it cannot receive
//! itself. Everything here works in the page's picture pixels, which match the display's.
use gpui::{prelude::*, *};
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
    sync::Arc,
};
use twilight_gpu_fx::{
    MvDisplayMode, MvVideoSurface,
    mv_video::{MvDecodedPixels, WallpaperFit, WallpaperPresentation},
};
use twilight_win32::remote_view::{self as remote, Input, Menu, RemoteView};

pub struct RemotePage {
    view: Arc<RemoteView>,
    surface: Arc<MvVideoSurface>,
    bounds: Cell<Bounds<Pixels>>,
    scale: Cell<f32>,
    focused: Cell<bool>,
    /// Buttons pressed inside the page; it keeps the pointer until they are released.
    held: Cell<u32>,
    hovered: Cell<bool>,
    composing: Cell<usize>,
    pressed: Cell<bool>,
    menu_item: Cell<Option<usize>>,
    menu: RefCell<Option<Menu>>,
}

impl RemotePage {
    pub fn new(view: Arc<RemoteView>) -> Rc<Self> {
        let surface = Arc::new(MvVideoSurface::new(MvDisplayMode::Wallpaper));
        surface.set_wallpaper_layout(WallpaperPresentation {
            fit: WallpaperFit::Fill,
            darkening: 0.,
            x: 0.,
            y: 0.,
            z: 0.,
            zoom: 1.,
            raster_height: 0,
        });
        Rc::new(Self {
            view,
            surface,
            bounds: Cell::default(),
            scale: Cell::new(1.),
            focused: Cell::new(false),
            held: Cell::new(0),
            hovered: Cell::new(false),
            composing: Cell::new(0),
            pressed: Cell::new(false),
            menu_item: Cell::new(None),
            menu: RefCell::new(None),
        })
    }
    pub fn shows(&self, view: &Arc<RemoteView>) -> bool {
        Arc::ptr_eq(&self.view, view)
    }
    /// True once after the page was focused by a click rather than from the keyboard.
    pub fn take_pressed(&self) -> bool {
        self.pressed.replace(false)
    }
    fn locate(&self, at: Point<Pixels>) -> (f64, f64) {
        let at = (at - self.bounds.get().origin).map(|v| f64::from(v.as_f32() * self.scale.get()));
        (at.x, at.y)
    }
    fn receive(&self, cx: &mut App) {
        if let Some(frame) = self.view.take_frame() {
            self.surface.set_picture(Some(MvDecodedPixels::Rgba(SurfaceRgbaFrame {
                width: frame.width,
                height: frame.height,
                pixels: frame.bgra,
                is_bgra: true,
                opacity: 1.,
                uv_origin: [0.; 2],
                uv_size: [1.; 2],
            })));
        }
        if let Some(text) = self.view.take_clipboard() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        let menu = self.view.menu();
        if *self.menu.borrow() != menu {
            self.menu_item.set(menu.as_ref().and_then(|m| m.items.iter().position(|i| i.selected)));
            *self.menu.borrow_mut() = menu;
        }
    }
    fn set_focus(&self, on: bool) {
        if self.focused.replace(on) != on {
            self.view.input(Input::Focus(on));
        }
    }
    fn choose(&self, item: Option<usize>) {
        self.view.input(Input::Choose(item.map(|i| i as u32)));
        self.menu.borrow_mut().take();
    }
    /// Menus take the keyboard before the page does.
    fn menu_key(&self, key: &str) -> bool {
        let Some(menu) = self.menu.borrow().clone() else { return false };
        let usable = |i: &usize| menu.items[*i].enabled && !menu.items[*i].heading;
        let at = self.menu_item.get();
        match key {
            "down" => {
                let next = (at.map_or(0, |i| i + 1)..menu.items.len()).find(usable);
                self.menu_item.set(next.or(at));
            }
            "up" => {
                let next = (0..at.unwrap_or(menu.items.len())).rev().find(usable);
                self.menu_item.set(next.or(at));
            }
            "enter" | "space" | "tab" => self.choose(at),
            "escape" => self.choose(None),
            _ => {}
        }
        true
    }
    fn key(&self, stroke: &Keystroke, down: bool, cx: &mut App) -> bool {
        if down && self.menu_key(&stroke.key) {
            return true;
        }
        let held = modifiers(stroke.modifiers);
        if stroke.modifiers.control && !stroke.modifiers.alt && !stroke.modifiers.platform {
            match stroke.key.as_str() {
                // The page's process has no clipboard of its own on Wayland.
                "v" if self.view.editing() => {
                    if down && let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.view.input(Input::Commit(text));
                    }
                    return true;
                }
                "c" | "x" if down => self.view.input(Input::Copy),
                _ => {}
            }
        }
        let shifted = (stroke.key_char.is_none() && stroke.modifiers.shift && stroke.key.len() == 1)
            .then(|| stroke.key.to_uppercase());
        let typed = stroke.key_char.as_deref().or(shifted.as_deref());
        let Some(keysym) = remote::keysym(&stroke.key, typed) else { return false };
        self.view.input(Input::Key { keysym, down, modifiers: held });
        true
    }
}

fn modifiers(m: Modifiers) -> remote::Modifiers {
    remote::Modifiers { shift: m.shift, control: m.control, alt: m.alt, logo: m.platform }
}
fn button(b: MouseButton) -> u8 {
    match b {
        MouseButton::Left => 1,
        MouseButton::Middle => 2,
        MouseButton::Right => 3,
        MouseButton::Navigate(NavigationDirection::Back) => 8,
        MouseButton::Navigate(NavigationDirection::Forward) => 9,
    }
}
fn cursor(name: &str) -> CursorStyle {
    match name {
        "pointer" => CursorStyle::PointingHand,
        "text" => CursorStyle::IBeam,
        "vertical-text" => CursorStyle::IBeamCursorForVerticalLayout,
        "crosshair" | "cell" => CursorStyle::Crosshair,
        "grab" | "move" | "all-scroll" => CursorStyle::OpenHand,
        "grabbing" => CursorStyle::ClosedHand,
        "not-allowed" | "no-drop" => CursorStyle::OperationNotAllowed,
        "col-resize" => CursorStyle::ResizeColumn,
        "row-resize" => CursorStyle::ResizeRow,
        "ew-resize" | "e-resize" | "w-resize" => CursorStyle::ResizeLeftRight,
        "ns-resize" | "n-resize" | "s-resize" => CursorStyle::ResizeUpDown,
        "nwse-resize" | "nw-resize" | "se-resize" => CursorStyle::ResizeUpLeftDownRight,
        "nesw-resize" | "ne-resize" | "sw-resize" => CursorStyle::ResizeUpRightDownLeft,
        _ => CursorStyle::Arrow,
    }
}
/// WebKitGTK scrolls each wheel step by the two-thirds power of the view's extent.
fn wheel(delta: ScrollDelta, scale: f32, view: Size<Pixels>) -> (f64, f64) {
    let steps = |pixels: Pixels, extent: Pixels| {
        f64::from(-pixels.as_f32() * scale / (extent.as_f32() * scale).max(1.).powf(2. / 3.))
    };
    match delta {
        // GPUI reports three lines for one notch.
        ScrollDelta::Lines(lines) => (f64::from(-lines.x / 3.), f64::from(-lines.y / 3.)),
        ScrollDelta::Pixels(pixels) => (steps(pixels.x, view.width), steps(pixels.y, view.height)),
    }
}

struct Composition(Rc<RemotePage>);
impl InputHandler for Composition {
    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut App) -> Option<UTF16Selection> {
        let at = self.0.composing.get();
        Some(UTF16Selection { range: at..at, reversed: false })
    }
    fn marked_text_range(&mut self, _: &mut Window, _: &mut App) -> Option<Range<usize>> {
        Some(0..self.0.composing.get()).filter(|r| !r.is_empty())
    }
    fn text_for_range(&mut self, _: Range<usize>, _: &mut Option<Range<usize>>, _: &mut Window, _: &mut App) -> Option<String> {
        None
    }
    fn replace_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: &mut Window, _: &mut App) {
        self.0.composing.set(0);
        self.0.view.input(Input::Commit(text.into()));
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        _: &mut App,
    ) {
        let length = text.encode_utf16().count();
        self.0.composing.set(length);
        let end = selected.map_or(length, |r| r.end);
        let mut units = 0;
        let cursor = text.chars().take_while(|c| { units += c.len_utf16(); units <= end }).count() as u32;
        self.0.view.input(Input::Preedit { text: text.into(), cursor });
    }
    fn unmark_text(&mut self, _: &mut Window, _: &mut App) {
        if self.0.composing.replace(0) > 0 {
            self.0.view.input(Input::Preedit { text: String::new(), cursor: 0 });
        }
    }
    fn bounds_for_range(&mut self, _: Range<usize>, _: &mut Window, _: &mut App) -> Option<Bounds<Pixels>> {
        let [x, y, w, h] = self.0.view.caret().map(|v| px(v as f32 / self.0.scale.get()));
        Some(Bounds::new(self.0.bounds.get().origin + point(x, y), size(w, h)))
    }
    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut App) -> Option<usize> {
        None
    }
}

/// Sends what is typed into the focused element to the page instead of the interface.
pub fn keyboard<E: InteractiveElement>(element: E, page: &Rc<RemotePage>) -> E {
    let (down, up) = (page.clone(), page.clone());
    element
        .on_key_down(move |event, window, cx| {
            if down.focused.get() && down.key(&event.keystroke, true, cx) {
                cx.stop_propagation();
                window.prevent_default();
                window.refresh();
            }
        })
        .on_key_up(move |event, _, cx| {
            if up.focused.get() && up.key(&event.keystroke, false, cx) {
                cx.stop_propagation();
            }
        })
}

/// The page itself. `focus` must be tracked by the element given to [`keyboard`].
pub fn picture(page: &Rc<RemotePage>, focus: &FocusHandle, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
    page.receive(cx);
    twilight_ui::settings_text_input::own_plain_keys(focus, cx);
    let key = SharedString::from(format!("remote-page-{:p}", Arc::as_ptr(&page.view)));
    window.use_keyed_state(key, cx, |_, cx: &mut Context<Task<()>>| {
        let (view, surface) = (page.view.clone(), page.surface.clone());
        cx.on_release(move |_, cx| surface.release(cx)).detach();
        cx.spawn(async move |this, cx| {
            loop {
                view.changed().await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
    });
    let surface: Arc<dyn CustomGpuSurface> = page.surface.clone();
    let (layout, paint, focus) = (page.clone(), page.clone(), focus.clone());
    div()
        .absolute()
        .inset_0()
        .overflow_hidden()
        .bg(white())
        .child(gpui::surface(surface).absolute().inset_0().size_full())
        .child(
            canvas(
                move |bounds, window, _| {
                    let scale = window.scale_factor();
                    layout.bounds.set(bounds);
                    layout.scale.set(scale);
                    let pixels = bounds.size.map(|v| (v.as_f32() * scale).round().max(1.) as u32);
                    layout.view.resize(pixels.width, pixels.height, scale);
                    window.insert_hitbox(bounds, HitboxBehavior::Normal)
                },
                move |_, hitbox, window, cx| paint.listen(&focus, hitbox, window, cx),
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
        .children(options(page))
}

impl RemotePage {
    fn listen(self: &Rc<Self>, focus: &FocusHandle, hitbox: Hitbox, window: &mut Window, cx: &mut App) {
        let focused = focus.is_focused(window) && window.is_window_active();
        self.set_focus(focused);
        if focused && self.view.editing() {
            window.handle_input(focus, Composition(self.clone()), cx);
        }
        window.set_cursor_style(cursor(&self.view.cursor()), &hitbox);

        let (page, focus, area) = (self.clone(), focus.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture || !area.is_hovered(window) {
                return;
            }
            if page.menu.borrow().is_some() {
                return;
            }
            page.pressed.set(!focus.is_focused(window));
            window.focus(&focus, cx);
            page.set_focus(true);
            let ((x, y), button) = (page.locate(event.position), button(event.button));
            page.held.set(page.held.get() | 1 << button);
            page.view.input(Input::Button { x, y, button, down: true, modifiers: modifiers(event.modifiers) });
            cx.stop_propagation();
            window.prevent_default();
        });
        let page = self.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            let button = button(event.button);
            if phase != DispatchPhase::Capture || page.held.get() & 1 << button == 0 {
                return;
            }
            let (x, y) = page.locate(event.position);
            page.held.set(page.held.get() & !(1 << button));
            page.view.input(Input::Button { x, y, button, down: false, modifiers: modifiers(event.modifiers) });
            cx.stop_propagation();
        });
        let (page, area) = (self.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, _| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            let inside = area.is_hovered(window) || page.held.get() != 0;
            if inside {
                let (x, y) = page.locate(event.position);
                page.view.input(Input::Move { x, y, modifiers: modifiers(event.modifiers) });
            }
            if page.hovered.replace(inside) && !inside {
                page.view.input(Input::Leave);
            }
        });
        let page = self.clone();
        window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || !hitbox.should_handle_scroll(window) || page.menu.borrow().is_some() {
                return;
            }
            let ((x, y), (dx, dy)) = (page.locate(event.position), wheel(event.delta, page.scale.get(), page.bounds.get().size));
            page.view.input(Input::Wheel { x, y, dx, dy, modifiers: modifiers(event.modifiers) });
            cx.stop_propagation();
        });
    }
}

/// The open `<select>`, in the page's own neutral colours.
fn options(page: &Rc<RemotePage>) -> Option<impl IntoElement + use<>> {
    let menu = page.menu.borrow().clone()?;
    let [x, y, w, h] = menu.anchor.map(|v| px(v as f32 / page.scale.get()));
    let at = page.menu_item.get();
    let rows = menu.items.into_iter().enumerate().map(|(i, item)| {
        let (choose, hover) = (page.clone(), page.clone());
        let usable = item.enabled && !item.heading;
        div()
            .id(("remote-option", i))
            .px_2()
            .py_1()
            .rounded_sm()
            .text_color(if usable { rgb(0x1b1b1f) } else { rgb(0x85858c) })
            .when(item.heading, |d| d.font_weight(FontWeight::BOLD))
            .when(usable && at == Some(i), |d| d.bg(rgb(0xdbe6fb)))
            .child(item.label)
            .when(usable, |d| {
                d.on_mouse_move(move |_, window, _| {
                    if hover.menu_item.replace(Some(i)) != Some(i) {
                        window.refresh();
                    }
                })
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    choose.choose(Some(i));
                    cx.stop_propagation();
                    window.prevent_default();
                    window.refresh();
                })
            })
    });
    let dismiss = page.clone();
    let list = div()
        .id("remote-options")
        .occlude()
        .min_w(w)
        .max_h(px(320.))
        .overflow_y_scroll()
        .p_1()
        .rounded_md()
        .bg(white())
        .border_1()
        .border_color(rgb(0xc9c9d1))
        .shadow_md()
        .text_size(px(13.))
        .children(rows)
        .on_mouse_down_out(move |_, window, _| {
            dismiss.choose(None);
            window.refresh();
        });
    Some(deferred(anchored().position(page.bounds.get().origin + point(x, y + h)).snap_to_window().child(list)).with_priority(3))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[core::prelude::v1::test]
    fn a_wheel_notch_is_one_step_and_scrolls_towards_the_end() {
        let view = size(px(400.), px(1000.));
        assert_eq!(wheel(ScrollDelta::Lines(point(0., -3.)), 1., view), (0., 1.));
        let (_, one) = wheel(ScrollDelta::Pixels(point(px(0.), px(-100.))), 1., view);
        assert!((one - 1.).abs() < 1e-5, "a thousand pixels scroll a hundred each step: {one}");
    }
    #[core::prelude::v1::test]
    fn css_cursors_map_to_the_desktop() {
        assert_eq!(cursor("pointer"), CursorStyle::PointingHand);
        assert_eq!(cursor("url(x), auto"), CursorStyle::Arrow);
    }
}
