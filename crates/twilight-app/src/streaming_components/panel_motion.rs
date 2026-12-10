//! Only the streaming body changes: search controls, masthead and shell stay stationary.
use gpui::{AnyElement, App, WeakEntity, Window};
use twilight_shell::AppShellView;
use twilight_ui::content_switch::{Direction, Page, Transition, present};

pub(crate) fn panel(
    id: &'static str,
    detail: Option<String>,
    depth: usize,
    child: AnyElement,
    shell: Option<&WeakEntity<AppShellView>>,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let mode = shell
        .and_then(|v| v.upgrade())
        .map(|v| v.read(cx).model.bar_motion_ms)
        .unwrap_or(280);
    present(
        id,
        Page {
            id: id.into(),
            detail,
            order: Some(depth),
        },
        (0, false),
        mode,
        false,
        child,
        |old, new, _| {
            let mut transition = Transition::standard(if new.order < old.order {
                Direction::Back
            } else {
                Direction::Forward
            });
            transition.pin_after_source = true;
            transition
        },
        w,
        cx,
    )
}
