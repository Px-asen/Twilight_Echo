//! Original streaming component structure shared by provider routes and Workshop.
//! The caller owns provider requests, queue submission and virtual list lifetime.
pub(crate) mod css;
pub(crate) mod detail;
pub(crate) mod home;
pub(crate) mod parts;
pub(crate) mod panel_motion;
pub(crate) mod loading;
mod home_artwork;
pub(crate) mod station_artwork;
#[cfg(windows)]
pub(crate) mod legacy_collage;
pub(crate) mod toolbar;

use gpui::{prelude::*, *};
use twilight_ui::native_style_scope::{StyleContext, current};

#[derive(IntoElement)]
pub(crate) struct Document {
    pub child: AnyElement,
    pub theme: twilight_ui::ActiveThemeState,
    pub fill: bool,
    pub has_player: bool,
}
impl RenderOnce for Document {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        // The host owns scrolling and route geometry. The original component
        // ancestors still supply selector matching and local CSS variables.
        let body = twilight_ui::native_style_scope::scope(
            div().w_full().when(self.fill, |d| d.h_full()).child(self.child),
            css::semantic(css::PAGE, "div", &["streaming-content-body"]),
        ).paint_self(false);
        let content = twilight_ui::native_style_scope::scope(
            div()
                .w_full()
                .when(self.fill, |d| d.h_full())
                .child(body),
            css::semantic(css::PAGE, "div", &["streaming-content"]),
        )
        .paint_self(false);
        let root = twilight_ui::native_style_scope::scope(
            div()
                .w_full()
                .when(self.fill, |d| d.h_full())
                .child(content),
            css::semantic(css::PAGE, "div", if self.has_player {
                &["streaming-page", "has-player"]
            } else {
                &["streaming-page"]
            }),
        )
        .paint_self(false);
        if current(w, cx).is_some() {
            return root;
        }
        let context = StyleContext::from_theme(&self.theme).unwrap_or_else(|| {
            static SHEET: std::sync::OnceLock<
                std::sync::Arc<twilight_theme::native_style::NativeStylesheet>,
            > = std::sync::OnceLock::new();
            let sheet = SHEET
                .get_or_init(|| {
                    std::sync::Arc::new(
                        twilight_theme::native_style::NativeStylesheet::parse("")
                            .expect("streaming baseline"),
                    )
                })
                .clone();
            let mut attributes = self.theme.runtime.data_attributes.clone();
            attributes.insert(
                "data-theme".into(),
                if self.theme.tone == twilight_theme::ThemeTone::Dark {
                    "dark"
                } else {
                    "pureWhite"
                }
                .into(),
            );
            StyleContext::document(sheet, self.theme.runtime.css_variables.clone(), &attributes)
        });
        root.document(context)
    }
}


pub(super) fn motion_document(w:&Window,cx:&App)->StyleContext{
    let view=w.viewport_size();
    let theme=twilight_ui::ActiveThemeState::for_window(w,cx).cloned().unwrap_or_default();
    current(w,cx).or_else(||StyleContext::from_theme(&theme)).unwrap_or_else(||{
        static SHEET:std::sync::OnceLock<std::sync::Arc<twilight_theme::native_style::NativeStylesheet>>=std::sync::OnceLock::new();
        let sheet=SHEET.get_or_init(||std::sync::Arc::new(twilight_theme::native_style::NativeStylesheet::parse("").expect("native streaming baseline"))).clone();
        let mut attributes=theme.runtime.data_attributes.clone();attributes.insert("data-theme".into(),if theme.palette.is_dark{"dark"}else{"pureWhite"}.into());
        StyleContext::document(sheet,theme.runtime.css_variables.clone(),&attributes)
    }).with_viewport(view.width.as_f32(),view.height.as_f32())
}
