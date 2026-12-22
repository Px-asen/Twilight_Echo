use objc2::rc::Retained;
use objc2_app_kit::{NSFloatingWindowLevel, NSNormalWindowLevel, NSView, NSWindow};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub(super) struct Native(Retained<NSWindow>);

impl Native {
    pub(super) fn from_window(window: &impl HasWindowHandle) -> Option<Self> {
        let RawWindowHandle::AppKit(handle) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        objc2::MainThreadMarker::new()?;
        // GPUI owns this view for the lifetime of the borrowed handle on the main thread.
        let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
        view.window().map(Self)
    }

    pub(super) fn place(&self, x: i32, y: i32, width: i32, height: i32) {
        let Some(screen) = self.0.screen() else {
            return;
        };
        let screen = screen.frame();
        let size = NSSize::new(f64::from(width.max(1)), f64::from(height.max(1)));
        // GPUI coordinates are relative to the top left of the current screen in points.
        let origin = NSPoint::new(
            screen.origin.x + f64::from(x),
            screen.origin.y + screen.size.height - f64::from(y) - size.height,
        );
        self.0.setFrame_display(NSRect::new(origin, size), true);
    }

    pub(super) fn level(&self, above: bool, taskbar: bool) {
        self.0.setLevel(if above {
            NSFloatingWindowLevel
        } else {
            NSNormalWindowLevel
        });
        // The Dock is application-wide; this controls the individual Window menu entry.
        self.0.setExcludedFromWindowsMenu(!taskbar);
    }

    pub(super) fn ignore_mouse(&self, ignore: bool) {
        self.0.setIgnoresMouseEvents(ignore);
    }
}
