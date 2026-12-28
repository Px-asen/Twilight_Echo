//! Interactive check: `cargo run -p twilight-app --example color_picker -- '#2468ac'`.
use gpui::{prelude::*, App, Empty, WindowOptions};

fn main() {
    let seed = std::env::args().nth(1).unwrap_or_else(|| "#2468ac".into());
    gpui_platform::application().run(move |cx: &mut App| {
        twilight_app::fonts::register_bundled_fonts(cx).unwrap();
        twilight_ui::ActiveThemeState::init_global(cx);
        let owner = cx.open_window_sync(WindowOptions::default(), |_, cx| cx.new(|_| Empty)).unwrap();
        let picker = owner.update(cx, |_, w, cx| twilight_windows::color_picker::pick(w, seed, cx)).unwrap();
        cx.spawn(async move |cx| {
            println!("{:?}", picker.await);
            cx.update(|cx| cx.quit());
        }).detach();
    });
}
