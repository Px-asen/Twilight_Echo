//! Dragging and restoring companion windows across monitors. Each monitor has its own logical
//! pixels, so a window is always placed in the coordinates of the monitor it belongs to.
use crate::common::LogicalRect;
#[cfg(windows)]
use crate::common::{extract_win32_hwnd, move_win32_window};
use gpui::{
    App, Bounds, Context, Entity, IntoElement, MouseMoveEvent, Pixels, PlatformDisplay, Point,
    Styled as _, Window, canvas,
};
use std::{
    rc::Rc,
    sync::{Arc, atomic::AtomicU64},
};

/// The monitor under the pointer.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DragScreen {
    pub bounds: LogicalRect,
    pub work_area: LogicalRect,
    pub scale: f32,
    pub display: Option<String>,
    pointer: (f32, f32),
}

impl DragScreen {
    pub(crate) fn at(window: &Window, local: Point<Pixels>, cx: &App) -> Option<Self> {
        #[cfg(windows)]
        let (display, scale, pointer) = {
            use windows::Win32::{
                Foundation::POINT,
                Graphics::Gdi::{ClientToScreen, MONITOR_DEFAULTTONEAREST, MonitorFromPoint},
            };
            let mut origin = POINT::default();
            if !unsafe { ClientToScreen(extract_win32_hwnd(window)?, &mut origin) }.as_bool() {
                return None;
            }
            let physical = |v: Pixels| (v.as_f32() * window.scale_factor()).round() as i32;
            let pointer = POINT {
                x: origin.x + physical(local.x),
                y: origin.y + physical(local.y),
            };
            let monitor = unsafe { MonitorFromPoint(pointer, MONITOR_DEFAULTTONEAREST) };
            let display = cx.find_display((monitor.0 as u64).into())?;
            let scale = scale(display.as_ref());
            (
                display,
                scale,
                (pointer.x as f32 / scale, pointer.y as f32 / scale),
            )
        };
        #[cfg(unix)]
        let (display, scale, pointer) = {
            let at = window.bounds().origin + local;
            let pointer = (at.x.as_f32(), at.y.as_f32());
            // A Wayland layer surface cannot leave its output, and X11 reports one display.
            #[cfg(target_os = "linux")]
            let display = window.display(cx)?;
            #[cfg(not(target_os = "linux"))]
            let display = {
                let displays = cx.displays();
                let areas: Vec<_> = displays.iter().map(|d| logical(d.bounds())).collect();
                let (x, y) = (pointer.0.round() as i32, pointer.1.round() as i32);
                let found = best_area(LogicalRect::new(x, y, 1, 1), &areas)?;
                displays.get(found)?.clone()
            };
            (display, 1., pointer)
        };
        Some(Self {
            bounds: logical(display.bounds()),
            work_area: logical(display.visible_bounds()),
            scale,
            display: display_name(display.as_ref()),
            pointer,
        })
    }

    /// Where a window held at `grab` follows the pointer, before it is kept inside the work area.
    pub(crate) fn follow(&self, grab: (f32, f32), width: i32, height: i32) -> LogicalRect {
        LogicalRect::new(
            (self.pointer.0 - grab.0).round() as i32,
            (self.pointer.1 - grab.1).round() as i32,
            width,
            height,
        )
    }
}

pub(crate) fn logical(b: Bounds<Pixels>) -> LogicalRect {
    LogicalRect::new(
        b.origin.x.as_f32().round() as i32,
        b.origin.y.as_f32().round() as i32,
        b.size.width.as_f32().round() as i32,
        b.size.height.as_f32().round() as i32,
    )
}

/// Physical pixels per logical pixel of a monitor. Only Windows places windows in physical pixels.
pub(crate) fn scale(display: &dyn PlatformDisplay) -> f32 {
    #[cfg(windows)]
    {
        use windows::Win32::{
            Graphics::Gdi::HMONITOR,
            UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        };
        let monitor = HMONITOR(u64::from(display.id()) as _);
        let (mut dpi, mut dpi_y) = (96, 96);
        if let Err(error) =
            unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y) }
        {
            tracing::warn!(%error, "could not read monitor scale");
        }
        dpi as f32 / 96.
    }
    #[cfg(unix)]
    {
        let _ = display;
        1.
    }
}

fn display_name(display: &dyn PlatformDisplay) -> Option<String> {
    display.uuid().ok().map(|id| id.to_string())
}

/// The area holding most of `rect`, or the nearest one when it is outside all of them.
fn best_area(rect: LogicalRect, areas: &[LogicalRect]) -> Option<usize> {
    let score = |area: &LogicalRect| {
        let span = |a: i32, a_len: i32, b: i32, b_len: i32| {
            i64::from((a + a_len).min(b + b_len)) - i64::from(a.max(b))
        };
        let w = span(rect.x, rect.width, area.x, area.width);
        let h = span(rect.y, rect.height, area.y, area.height);
        if w > 0 && h > 0 {
            w * h
        } else {
            let (dx, dy) = (w.min(0), h.min(0));
            -(dx * dx + dy * dy)
        }
    };
    // `max_by_key` keeps the last of equals; the first display wins instead.
    (0..areas.len()).rev().max_by_key(|&i| score(&areas[i]))
}

/// The monitor a saved window belongs to. Logical coordinates of monitors with different scaling
/// can overlap, so the remembered monitor decides while it is still connected.
pub fn saved_display(
    name: Option<&str>,
    rect: LogicalRect,
    cx: &App,
) -> Option<Rc<dyn PlatformDisplay>> {
    let displays = cx.displays();
    if let Some(found) = name.and_then(|name| {
        displays
            .iter()
            .find(|d| display_name(d.as_ref()).as_deref() == Some(name))
    }) {
        return Some(found.clone());
    }
    let areas: Vec<_> = displays
        .iter()
        .map(|d| logical(d.visible_bounds()))
        .collect();
    displays.get(best_area(rect, &areas)?).cloned()
}

/// Moves the window's client area to `rect`, given in logical pixels of the target monitor.
#[cfg_attr(unix, allow(unused_variables))]
pub(crate) fn place(
    window: &mut Window,
    rect: LogicalRect,
    scale: f32,
    placement: &Arc<AtomicU64>,
    cx: &App,
) {
    #[cfg(unix)]
    crate::unix_overlay::place(window, rect, cx, placement);
    #[cfg(windows)]
    if let Some(hwnd) = extract_win32_hwnd(window) {
        use std::sync::atomic::Ordering;
        use windows::Win32::{
            Foundation::{HWND, POINT, RECT},
            Graphics::Gdi::ClientToScreen,
            UI::WindowsAndMessaging::{GetClientRect, GetWindowRect},
        };
        let revision = placement.fetch_add(1, Ordering::Relaxed) + 1;
        let life = Arc::downgrade(placement);
        let raw = hwnd.0 as isize;
        let px = move |n: i32| (n as f32 * scale).round() as i32;
        let wanted = LogicalRect::new(px(rect.x), px(rect.y), px(rect.width), px(rect.height));
        // SetWindowPos synchronously reenters GPUI; run it outside the current view update.
        cx.foreground_executor()
            .spawn(async move {
                if !life
                    .upgrade()
                    .is_some_and(|token| token.load(Ordering::Relaxed) == revision)
                {
                    return;
                }
                let h = HWND(raw as _);
                // Entering a monitor with another scale replaces the size with the one Windows
                // suggests for the old scale, so state the wanted bounds once more.
                for _ in 0..2 {
                    let (mut outer, mut client, mut origin) =
                        (RECT::default(), RECT::default(), POINT::default());
                    unsafe {
                        if GetWindowRect(h, &mut outer).is_err()
                            || GetClientRect(h, &mut client).is_err()
                            || !ClientToScreen(h, &mut origin).as_bool()
                        {
                            return;
                        }
                    }
                    if wanted == LogicalRect::new(origin.x, origin.y, client.right, client.bottom) {
                        return;
                    }
                    let next = LogicalRect::new(
                        wanted.x + outer.left - origin.x,
                        wanted.y + outer.top - origin.y,
                        wanted.width + outer.right - outer.left - client.right,
                        wanted.height + outer.bottom - outer.top - client.bottom,
                    );
                    if let Err(error) = move_win32_window(h, next) {
                        tracing::warn!(%error, "could not place companion window");
                        return;
                    }
                }
            })
            .detach();
    }
}

/// Reports pointer moves for the whole window. A fast pointer leaves the window before it has
/// caught up, and an element only hears moves while it is hovered.
pub(crate) fn follow_pointer<T: 'static>(
    view: &Entity<T>,
    moved: impl Fn(&mut T, &MouseMoveEvent, &mut Window, &mut Context<T>) + 'static,
) -> impl IntoElement {
    let view = view.downgrade();
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase.bubble() {
                    let _ = view.update(cx, |view, cx| moved(view, event, window, cx));
                }
            });
        },
    )
    .absolute()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mini_player::clamp_mini_player_bounds_to_work_area;

    /// Physical monitors side by side: 1920x1080 at 100%, then 3840x2160 at 150%.
    fn screen(physical_x: f32, physical_y: f32) -> DragScreen {
        let (left, width, height, scale) = if physical_x < 1920. {
            (0., 1920., 1080., 1.)
        } else {
            (1920., 3840., 2160., 1.5)
        };
        let of = |v: f32| (v / scale).round() as i32;
        DragScreen {
            bounds: LogicalRect::new(of(left), 0, of(width), of(height)),
            work_area: LogicalRect::new(of(left), 0, of(width), of(height) - 48),
            scale,
            display: None,
            pointer: (physical_x / scale, physical_y / scale),
        }
    }

    #[test]
    fn a_dragged_window_moves_onto_the_monitor_under_the_pointer() {
        let grab = (200., 40.);
        let mut last = i32::MIN;
        for x in (1500..3000).step_by(7) {
            let s = screen(x as f32, 500.);
            let r = clamp_mini_player_bounds_to_work_area(s.follow(grab, 440, 184), s.work_area);
            assert_eq!((r.width, r.height), (440, 184));
            let left = (r.x as f32 * s.scale).round() as i32;
            let right = ((r.x + r.width) as f32 * s.scale).round() as i32;
            let (screen_left, screen_right) = if x < 1920 { (0, 1920) } else { (1920, 5760) };
            assert!(
                left >= screen_left && right <= screen_right,
                "{x}: {left}..{right}"
            );
            // The pointer never leaves the window, and the window never steps back.
            assert!((left..=right).contains(&x), "{x}: {left}..{right}");
            assert!(left >= last, "{x}: {left} after {last}");
            last = left;
        }
        // Clear of both edges, the grabbed spot stays under the pointer: 200 at 150% before 2998.
        assert!((last - (2998 - 300)).abs() <= 1, "{last}");
    }

    #[test]
    fn a_saved_window_returns_to_the_monitor_it_was_on() {
        let left = LogicalRect::new(-1600, 0, 1600, 860);
        let main = LogicalRect::new(0, 0, 1920, 1032);
        let above = LogicalRect::new(0, -900, 1600, 900);
        let areas = [main, left, above];
        let at = |x, y| best_area(LogicalRect::new(x, y, 440, 184), &areas);
        assert_eq!(at(1458, 826), Some(0));
        assert_eq!(at(-500, 300), Some(1));
        assert_eq!(at(300, -400), Some(2));
        // Mostly on one side of a shared edge, or on a monitor that has been unplugged.
        assert_eq!(at(-300, 300), Some(1));
        assert_eq!(at(-100, 300), Some(0));
        assert_eq!(at(2600, 300), Some(0));
        assert_eq!(best_area(main, &[]), None);
        assert_eq!(
            best_area(LogicalRect::new(10, 10, 20, 20), &[main, main]),
            Some(0)
        );
    }
}
