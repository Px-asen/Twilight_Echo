//! Twilight Echo primary window shell (`TitleBar`, `SideMenu`, floating `PlayerBar`, and router outlet).

use gpui::{Context, IntoElement, ParentElement, Render, SharedString, Styled, Window, div, rgb};
use twilight_core::CoreRuntimeInfo;
use twilight_ui::ShellMetrics;

pub struct AppShellView {
    pub metrics: ShellMetrics,
    pub status_label: SharedString,
}

impl AppShellView {
    pub fn new(runtime: &CoreRuntimeInfo) -> Self {
        Self {
            metrics: ShellMetrics::default(),
            status_label: format!(
                "Twilight Echo GPUI v{} (TAE {})",
                runtime.app_version, runtime.audio_engine_version
            )
            .into(),
        }
    }
}

impl Render for AppShellView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(twilight_ui::surface_backdrop_color())
            .text_color(rgb(0xf4f4f8))
            .items_center()
            .justify_center()
            .child(self.status_label.clone())
    }
}
