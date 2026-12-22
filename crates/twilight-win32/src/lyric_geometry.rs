use crate::window_ops::Win32Rect;

/// Computes the Windows Taskbar band placement rectangle for Desktop Lyrics
/// (`src/shared/taskbarLyricsLayout.ts`).
pub fn taskbar_lyrics_bounds(
    bounds: Win32Rect,
    work_area: Win32Rect,
    width: i32,
    offset_percent: i32,
) -> Win32Rect {
    let bottom = bounds.y + bounds.height - work_area.y - work_area.height;
    let top = work_area.y - bounds.y;
    let raw_bar_height = if bottom > 0 {
        bottom
    } else if top > 0 {
        top
    } else {
        40
    };
    let height = raw_bar_height.clamp(28, 48);
    let safe_width = width.max(160).min(bounds.width.max(1));
    let clamped_offset = offset_percent.clamp(0, 100) as f64;
    let x = (f64::from(bounds.x) + (f64::from(bounds.width - safe_width) * clamped_offset) / 100.0)
        .round() as i32;
    let y = if bottom > 0 || top <= 0 {
        bounds.y + bounds.height - height
    } else {
        bounds.y
    };
    Win32Rect {
        x,
        y,
        width: safe_width,
        height,
    }
}

/// Constrains requested desktop lyrics bounds inside `area` (`desktopLyrics.ts`).
pub fn constrain_desktop_lyrics_bounds(requested: Win32Rect, area: Win32Rect) -> Win32Rect {
    let width = requested.width.max(1).min(area.width.max(1));
    let height = requested.height.max(1).min(area.height.max(1));
    let min_x = area.x;
    let max_x = (area.x + area.width - width).max(min_x);
    let min_y = area.y;
    let max_y = (area.y + area.height - height).max(min_y);
    Win32Rect {
        x: requested.x.clamp(min_x, max_x),
        y: requested.y.clamp(min_y, max_y),
        width,
        height,
    }
}
