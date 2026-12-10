//! Shared input routes for fixtures that use the real StreamingSearch row.
use crate::app_controller::TwilightDesktopApp;
use gpui::{
    AppContext, AsyncApp, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput,
    WindowHandle, point, px,
};

fn pointer(
    h: WindowHandle<TwilightDesktopApp>,
    index: usize,
    right: bool,
    clicks: usize,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        let b = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get(&format!("search-result-{index}-hit"))
            .and_then(|b| b.first())
            .copied()
            .ok_or_else(|| anyhow::anyhow!("missing search row {index}"))?;
        let position = point(px(b[0] + b[2] - 18.), px(b[1] + 12.));
        let button = if right {
            MouseButton::Right
        } else {
            MouseButton::Left
        };
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                ..Default::default()
            }),
            cx,
        );
        for click_count in 1..=clicks {
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position,
                    button,
                    click_count,
                    ..Default::default()
                }),
                cx,
            );
            w.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position,
                    button,
                    click_count,
                    ..Default::default()
                }),
                cx,
            );
        }
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
pub(super) fn activate_song(
    h: WindowHandle<TwilightDesktopApp>,
    index: usize,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let double = h.update(cx, |a, _, _| {
        a.shared
            .lock()
            .unwrap()
            .streaming
            .search_status
            .double_click_to_play
    })?;
    pointer(h, index, false, if double { 2 } else { 1 }, cx)
}
pub(super) fn context_row(
    h: WindowHandle<TwilightDesktopApp>,
    index: usize,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    pointer(h, index, true, 1, cx)
}
