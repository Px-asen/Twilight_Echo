// Echo assistant icons by Pxasen, Apache-2.0 (plugins/compat/echo-assistant/NOTICE).
pub(super) fn icon(name: &str, size: f32, ink: gpui::Hsla) -> gpui::AnyElement {
    let bytes: &'static [u8] = match name {
        "plus" => include_bytes!("../assets/echo-compat/plus.svg"),
        "history" => include_bytes!("../assets/echo-compat/history.svg"),
        "settings" => include_bytes!("../assets/echo-compat/settings.svg"),
        "close" => include_bytes!("../assets/echo-compat/close.svg"),
        "send" => include_bytes!("../assets/echo-compat/send.svg"),
        "stop" => include_bytes!("../assets/echo-compat/stop.svg"),
        "check" => include_bytes!("../assets/echo-compat/check.svg"),
        "copy" => include_bytes!("../assets/echo-compat/copy.svg"),
        "quality" => include_bytes!("../assets/echo-compat/quality.svg"),
        "duplicates" => include_bytes!("../assets/echo-compat/duplicates.svg"),
        "playlist" => include_bytes!("../assets/echo-compat/playlist.svg"),
        "sound" => include_bytes!("../assets/echo-compat/sound.svg"),
        "edit" => include_bytes!("../assets/echo-compat/edit.svg"),
        "down" => include_bytes!("../assets/echo-compat/down.svg"),
        "trash" => include_bytes!("../assets/echo-compat/trash.svg"),
        "arrow" => include_bytes!("../assets/echo-compat/arrow.svg"),
        _ => include_bytes!("../assets/echo-compat/sound.svg"),
    };
    twilight_ui::icons::ui_svg_icon(bytes, gpui::px(size), ink)
}
