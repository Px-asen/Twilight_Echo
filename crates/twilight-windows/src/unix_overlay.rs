use crate::LogicalRect;
use gpui::{App, Window, WindowOptions};
use std::sync::{Arc, atomic::AtomicU64};

pub(crate) fn options(mut options: WindowOptions, above: bool, taskbar: bool) -> WindowOptions {
    #[cfg(target_os = "linux")]
    {
        options.kind = gpui::WindowKind::DesktopOverlay { above, taskbar };
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (above, taskbar);
    options
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn place(window: &mut Window, bounds: LogicalRect, _: &App, _: &Arc<AtomicU64>) {
    window.set_overlay_bounds(bounds.to_gpui_bounds());
}

#[cfg(target_os = "macos")]
#[path = "appkit_overlay.rs"]
mod appkit;

#[cfg(target_os = "macos")]
pub(crate) fn place(window: &mut Window, bounds: LogicalRect, cx: &App, token: &Arc<AtomicU64>) {
    use std::sync::atomic::Ordering;
    let Some(native) = appkit::Native::from_window(window) else {
        return;
    };
    let revision = token.fetch_add(1, Ordering::Relaxed) + 1;
    let weak = Arc::downgrade(token);
    // AppKit can synchronously call back into GPUI from setFrame:display:.
    cx.foreground_executor()
        .spawn(async move {
            if !weak
                .upgrade()
                .is_some_and(|t| t.load(Ordering::Relaxed) == revision)
            {
                return;
            }
            native.place(bounds.x, bounds.y, bounds.width, bounds.height);
        })
        .detach();
}

pub(crate) fn level(window: &Window, above: bool, taskbar: bool) {
    #[cfg(target_os = "macos")]
    if let Some(native) = appkit::Native::from_window(window) {
        native.level(above, taskbar);
    }
    #[cfg(not(target_os = "macos"))]
    window.set_overlay_level(above, taskbar);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Input {
    Full,
    Empty,
    Rounded(LogicalRect, i32),
}

impl Input {
    fn strips(self) -> Vec<LogicalRect> {
        let Self::Rounded(rect, radius) = self else {
            return Vec::new();
        };
        let r = radius.min(rect.width / 2).min(rect.height / 2).max(0);
        let mut rows = Vec::<LogicalRect>::with_capacity((r * 2 + 1) as usize);
        for y in 0..rect.height {
            let dy = (r - y.min(rect.height - 1 - y)) as f32 - 0.5;
            let inset = if dy > 0. {
                (r as f32 - ((r * r) as f32 - dy * dy).sqrt()).round() as i32
            } else {
                0
            };
            let x = rect.x + inset;
            if let Some(last) = rows.last_mut().filter(|row| row.x == x) {
                last.height += 1;
            } else {
                rows.push(LogicalRect::new(x, rect.y + y, rect.width - inset * 2, 1));
            }
        }
        rows
    }
}

#[derive(Default)]
pub(crate) struct InputRegion {
    #[cfg(not(target_os = "macos"))]
    applied: Option<(Input, f32)>,
    #[cfg(target_os = "macos")]
    ignores: Option<bool>,
}

impl InputRegion {
    pub(crate) fn apply(&mut self, window: &Window, input: Input) {
        #[cfg(not(target_os = "macos"))]
        {
            let key = (input, window.scale_factor());
            if self.applied == Some(key) {
                return;
            }
            self.applied = Some(key);
            match input {
                Input::Full => window.set_input_region(None),
                Input::Empty => window.set_input_region(Some(&[])),
                Input::Rounded(..) => {
                    let rects: Vec<_> = input
                        .strips()
                        .into_iter()
                        .map(LogicalRect::to_gpui_bounds)
                        .collect();
                    window.set_input_region(Some(&rects));
                }
            }
        }
        #[cfg(target_os = "macos")]
        {
            let ignore = match input {
                Input::Full => false,
                Input::Empty => true,
                Input::Rounded(rect, radius) => {
                    let p = window.platform_mouse_position();
                    let x = p.x.as_f32() - rect.x as f32;
                    let y = p.y.as_f32() - rect.y as f32;
                    let (w, h) = (rect.width as f32, rect.height as f32);
                    let r = (radius as f32).clamp(0., w.min(h) * 0.5);
                    x < 0.
                        || x >= w
                        || y < 0.
                        || y >= h
                        || (x - x.clamp(r, w - r)).hypot(y - y.clamp(r, h - r)) > r
                }
            };
            if self.ignores != Some(ignore)
                && let Some(native) = appkit::Native::from_window(window)
            {
                native.ignore_mouse(ignore);
                self.ignores = Some(ignore);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_hit_area_leaves_only_the_transparent_corners_out() {
        let rect = LogicalRect::new(80, 0, 212, 40);
        assert_eq!(Input::Rounded(rect, 0).strips(), vec![rect]);
        let rows = Input::Rounded(rect, 20).strips();
        assert!(rows.len() < 40);
        assert_eq!(rows.first().unwrap().width, rows.last().unwrap().width);
        for y in 0..40 {
            let covering: Vec<_> = rows
                .iter()
                .filter(|r| y >= r.y && y < r.y + r.height)
                .collect();
            assert_eq!(covering.len(), 1);
            let row = covering[0];
            assert_eq!(2 * row.x + row.width, 372);
            assert_eq!(row.width == 212, (16..24).contains(&y));
        }
    }
}
