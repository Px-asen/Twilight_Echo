//! Standard bar details that depend on the active font and runtime control state.
use super::*;

pub(super) fn rounded_tint(color: Hsla, corners: ShellCornerRadii) -> gpui::Div {
    let mut tint = div().absolute().inset_0().bg(color);
    tint.style().corner_radii = corners.to_gpui_refinement();
    tint
}

pub(super) fn outset_shadow(
    shadows: Vec<gpui::BoxShadow>,
    corners: ShellCornerRadii,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            window.paint_css_outset_shadows(bounds, corners.to_gpui(), &shadows);
        },
    )
    .absolute()
    .inset_0()
}

pub(super) fn control_hover(dark: bool, custom: Option<Hsla>, action: &ShellAction) -> Hsla {
    if matches!(
        action,
        ShellAction::ToggleFavorite
            | ShellAction::ToggleOccurrenceFavorite(_)
            | ShellAction::ToggleDesktopLyrics
    ) {
        gpui::transparent_black().into()
    } else if let Some(ink) = custom {
        ink.opacity(0.14)
    } else if dark {
        rgba(0xffffff1a).into()
    } else {
        rgba(0x2563eb14).into()
    }
}

/// Chromium clips the original text if the entire ellipsis cannot fit. Retain
/// GPUI's ordinary text shaping/ellipsis and only switch that tiny-width case.
#[derive(IntoElement)]
pub(super) struct ClippedLabel(pub String);
impl RenderOnce for ClippedLabel {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let state = window.use_keyed_state("standard-label-clip", cx, |_, _| false);
        let clip = *state.read(cx);
        let style = window.text_style();
        let size = style.font_size.to_pixels(window.rem_size());
        let ellipsis = window
            .text_system()
            .shape_line("…".into(), size, &[style.to_run("…".len())], None)
            .width;
        div()
            .relative()
            .min_w_0()
            .whitespace_nowrap()
            .overflow_hidden()
            .when(!clip, |d| d.text_ellipsis())
            .child(self.0)
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let next = bounds.size.width < ellipsis;
                        if *state.read(cx) != next {
                            state.update(cx, |value, _| *value = next);
                            window.request_layout_retry();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
    }
}

pub(super) fn font_features(tabular: bool) -> gpui::FontFeatures {
    let mut tags = vec!["kern", "liga", "calt", "ss01"];
    if tabular {
        tags.push("tnum");
    }
    gpui::FontFeatures(Arc::new(
        tags.into_iter().map(|tag| (tag.to_owned(), 1)).collect(),
    ))
}

pub(super) fn control_color(
    dark: bool,
    glass: bool,
    custom: Option<Hsla>,
    action: &ShellAction,
) -> Hsla {
    if let Some(ink) = custom {
        return ink;
    }
    if glass {
        return rgba(0xffffffb3).into();
    }
    if dark {
        return rgba(0xcbd5e1d1).into();
    }
    rgb(match action {
        ShellAction::PreviousTrack | ShellAction::NextTrack => 0x555555,
        ShellAction::CyclePlayMode => 0x999999,
        _ => 0x888888,
    })
    .into()
}

/// CSS uses max(36px, timeCharacters * 1ch + 12px). Shape the current zero glyph
/// so custom fonts and long durations retain the original label spacing.
#[derive(IntoElement)]
pub(super) struct TimeLabel {
    pub id: &'static str,
    pub text: String,
    pub characters: usize,
    pub color: Hsla,
}
impl RenderOnce for TimeLabel {
    fn render(self, window: &mut gpui::Window, _: &mut gpui::App) -> impl IntoElement {
        let mut style = window.text_style();
        style.font_weight = FontWeight::NORMAL;
        // CSS ch uses the nominal zero advance even when the displayed text
        // requests tabular figures (Chromium 1ch differs from the tnum zero).
        style.font_features = font_features(false);
        let zero = window
            .text_system()
            .shape_line("0".into(), px(11.), &[style.to_run(1)], None);
        let width = (zero.width.as_f32() * self.characters.max(4) as f32 + 12.).max(36.);
        let id = self.id;
        div()
            .on_children_prepainted(move |bounds, _, cx| {
                twilight_ui::audit::record(id.into(), bounds, cx)
            })
            .id(id)
            .flex_shrink_0()
            .min_w(px(width))
            .flex()
            .justify_center()
            .text_size(px(11.))
            .font_weight(FontWeight::NORMAL)
            .line_height(px(18.15))
            .font_features(font_features(true))
            .text_color(self.color)
            .child(self.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn standard_frame_matches_original_app_responsive_shell() {
        for (width, height, x, bar_width) in [
            (1264., 727., 42., 1180.),
            (860., 900., 0., 842.),
            (700., 900., 0., 682.),
            (600., 900., 0., 582.),
        ] {
            let mut model = ShellViewModel::default();
            model.window.width = width;
            model.window.height = height;
            let geometry = resolve_player_bar_geometry(&model);
            assert_eq!(geometry.bounds.x, x);
            assert_eq!(geometry.bounds.width, bar_width);
            assert!((geometry.bounds.y - (height - 14. - 72.15)).abs() < 0.02);
            assert_eq!(geometry.padding_x_px, 10.);
            assert_eq!(
                geometry.column_gap_px,
                if width <= 900. { 12. } else { 22. }
            );
        }
    }
}
