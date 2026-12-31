//! The original bridge-v2 experience keeps a transparent host caption above its content.
use gpui::{prelude::*, *};
use std::sync::Arc;
use twilight_gpu_fx::rhine::ArchiveTone;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Back,
    Minimize,
    Maximize,
    Close,
}

pub(super) fn render(tone: ArchiveTone, action: Arc<dyn Fn(Command) + Send + Sync>) -> AnyElement {
    let ink = rgb(if tone == ArchiveTone::Night {
        0xe8edf2
    } else {
        0x232722
    });
    let button = |id: &'static str, label: &'static str, icon: &'static str, command| {
        let action = action.clone();
        div()
            .id(id)
            .relative()
            .role(Role::Button)
            .aria_label(label)
            .focusable()
            .tab_stop(true)
            .w(px(42.))
            .h(px(30.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|style| style.bg(rgba(0x88888833)))
            .focus_visible(|style| style.border_1().border_color(ink))
            .on_click(move |_, _, cx| {
                action(command);
                cx.stop_propagation();
            })
            .child(twilight_ui::icons::prime_icon(icon, px(11.), ink))
            .child(
                canvas(
                    move |bounds, _, cx| {
                        twilight_ui::audit::record(id.into(), vec![bounds], cx);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
    };
    let mut caption = div()
        .id("rhine-host-caption")
        .occlude()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(px(30.))
        .pl(px(twilight_shell::title_bar::TITLEBAR_LEADING_INSET_PX))
        .flex()
        .items_center()
        .text_color(ink)
        .child(button(
            "rhine-host-back",
            "返回 Twilight Echo",
            "arrow-left",
            Command::Back,
        ))
        .child(
            div()
                .id("rhine-host-drag")
                .flex_1()
                .h_full()
                .map(twilight_shell::title_bar::caption_drag_area),
        );
    // macOS keeps its native traffic lights instead of custom caption controls.
    if !twilight_shell::title_bar::TITLEBAR_USES_NATIVE_WINDOW_CONTROLS {
        caption = caption
            .child(button(
                "rhine-host-minimize",
                "最小化",
                "minus",
                Command::Minimize,
            ))
            .child(button(
                "rhine-host-maximize",
                "最大化 / 还原",
                "window-maximize",
                Command::Maximize,
            ))
            .child(button(
                "rhine-host-close",
                "关闭窗口",
                "times",
                Command::Close,
            ));
    }
    caption.into_any_element()
}
