//! Album and artist collections share the source grid's responsive geometry.
//! The alphabet rail scrolls within the complete result instead of filtering it.
#[path = "collection_content.rs"]
mod content;
#[path = "collection_css.rs"]
pub(super) mod css;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Albums,
    Artists,
    Folders,
}

use super::song_list::initial_letter_bucket;
use gpui::{prelude::*, *};
use twilight_theme::native_style::ComputedStyle;
use twilight_ui::{ActiveThemeState, UiLocale, l};

/// SongList's pure-white surface sits above the app canvas. Authored backgrounds
/// retain ownership, and an explicit library surface uses its resolved gradient.
pub(crate) fn page_background(theme: &ActiveThemeState) -> Option<Background> {
    use twilight_theme::{AppBackgroundPage, AppearanceLayerScope, ThemeSelection, ThemeTone};
    if theme.window_transparency.enabled
        || theme
            .resolved_page_background(Some(AppBackgroundPage::Local))
            .custom_background
        || theme.workshop_runtime.is_some()
        || [
            AppearanceLayerScope::InnerPanel,
            AppearanceLayerScope::OuterPanel,
        ]
        .into_iter()
        .any(|scope| theme.layer_for(scope).body_fill.is_some())
    {
        return None;
    }
    let explicit = theme
        .user_profile
        .as_ref()
        .map(|profile| profile.overrides.for_tone(theme.tone));
    if explicit.is_some_and(|overrides| overrides.contains_key("library.page.surface")) {
        return theme
            .tokens
            .gradient("library.page.surface")
            .map(|g| g.to_gpui_background());
    }
    if theme.selection != ThemeSelection::default()
        || explicit
            .is_some_and(|o| o.contains_key("surface.local") || o.contains_key("surface.app"))
        || theme.tone != ThemeTone::PureWhite
    {
        return None;
    }
    // base.css's pureWhite SongList rule makes this default white surface opaque.
    let mut color = theme
        .tokens
        .gradient("library.page.surface")?
        .stops
        .first()?
        .color;
    color.a = 1.;
    Some(color.into())
}

pub(super) fn retain_white_workshop_fill<E: Styled>(
    e: E,
    s: Option<&ComputedStyle>,
    enabled: bool,
) -> E {
    if let Some(style) = s.filter(|s| enabled && s.patch.background.is_none())
        && let Some(color) = style.properties.get("background-color")
            .and_then(|v| twilight_ui::parse_css_color(v))
            .filter(|color| color.a == 1.)
    {
        e.bg(color)
    } else {
        e
    }
}
#[derive(Default)]
pub(super) struct GridState {
    pub(super) width: f32,
    pub(super) header_height: f32,
    key: String,
    grid_top: f32,
    grid_left: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridGeometry {
    pub columns: usize,
    pub card_width: f32,
    pub column_gap: f32,
    pub row_gap: f32,
    pub card_padding: f32,
    pub name_size: f32,
    pub count_size: f32,
}

/// CSS container queries can shrink the grid even with a wide main window.
pub fn geometry(content_width: f32, viewport_width: f32, compact: bool) -> GridGeometry {
    let breakpoint = content_width.min(viewport_width);
    let (minimum, column_gap, row_gap, padding, name_size, count_size) = if breakpoint <= 640. {
        (128., 10., 12., 8., 12., 10.5)
    } else if breakpoint <= 900. {
        (160., 14., 16., 10., 13., 11.)
    } else if compact {
        (154., 10., 10., 10., 14., 11.5)
    } else {
        (192., 20., 22., 13., 14., 11.5)
    };
    let rail = if breakpoint <= 640. { 25. } else { 34. };
    // Collection grids override the base card grid's horizontal padding.
    let width = (content_width - rail).max(1.);
    let columns = (((width + column_gap) / (minimum + column_gap)).floor() as usize).max(1);
    GridGeometry {
        columns,
        card_width: ((width - column_gap * columns.saturating_sub(1) as f32) / columns as f32)
            .max(1.),
        column_gap,
        row_gap,
        card_padding: padding,
        name_size,
        count_size,
    }
}

/// Find the first matching collection while preserving the query's complete order.
pub fn letter_offset<'a>(names: impl IntoIterator<Item = &'a str>, letter: char) -> Option<usize> {
    names
        .into_iter()
        .position(|name| initial_letter_bucket(name) == letter)
}

pub fn release_date_label(value: Option<&str>) -> String {
    release_date_label_for(value, UiLocale::ZhCn)
}

pub fn release_date_label_for(value: Option<&str>, locale: UiLocale) -> String {
    let unknown = || l(locale, "发行时间未知", "Release Date Unknown").into();
    let parts = value
        .unwrap_or("")
        .trim()
        .split('T')
        .next()
        .unwrap_or("")
        .split(['-', '/'])
        .collect::<Vec<_>>();
    let year = parts
        .first()
        .filter(|s| s.len() == 4)
        .and_then(|s| s.parse::<i32>().ok())
        .filter(|y| *y > 0);
    let Some(year) = year else {
        return unknown();
    };
    let mut label = if locale.is_en() {
        format!("{year:04}")
    } else {
        format!("{year:04}年")
    };
    if parts.len() > 1 {
        let Some(month) = parts
            .get(1)
            .filter(|s| s.len() == 2)
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|m| (1..=12).contains(m))
        else {
            return unknown();
        };
        if locale.is_en() {
            label.push_str(&format!("-{month:02}"));
        } else {
            label.push_str(&format!("{month}月"));
        }
        if parts.len() > 2 {
            let Some(day) = parts
                .get(2)
                .filter(|s| s.len() == 2)
                .and_then(|s| s.parse::<u32>().ok())
                .filter(|d| chrono::NaiveDate::from_ymd_opt(year, month, *d).is_some())
            else {
                return unknown();
            };
            if locale.is_en() {
                label.push_str(&format!("-{day:02}"));
            } else {
                label.push_str(&format!("{day}日"));
            }
        }
    }
    if parts.len() > 3 {
        return unknown();
    }
    label
}

#[cfg(test)]
mod tests {
    use super::{geometry, letter_offset, page_background, release_date_label};
    #[test]
    fn default_library_surface_yields_to_transparency_and_authored_backgrounds() {
        let mut theme = twilight_ui::ActiveThemeState::default();
        theme.mode = twilight_theme::ThemeMode::Light;
        theme.recompute();
        assert!(page_background(&theme).is_some());
        theme.window_transparency.enabled = true;
        assert!(page_background(&theme).is_none());
        theme.window_transparency.enabled = false;
        theme.app_background.global.customized = Some(true);
        assert!(page_background(&theme).is_none());
    }
    #[test]
    fn release_labels_keep_available_precision_and_validate_dates() {
        assert_eq!(release_date_label(Some("2024")), "2024年");
        assert_eq!(release_date_label(Some(" 2024-09 ")), "2024年9月");
        assert_eq!(release_date_label(Some("2024-09-12")), "2024年9月12日");
        assert_eq!(release_date_label(Some("2024/02/29")), "2024年2月29日");
        assert_eq!(release_date_label(Some("2023-02-29")), "发行时间未知");
        assert_eq!(release_date_label(None), "发行时间未知");
    }
    #[test]
    fn cards_fit_narrow_and_wide_containers() {
        for width in [280., 480., 640., 820., 1100., 1600.] {
            let g = geometry(width, 1600., false);
            let rail = if width <= 640. { 25. } else { 34. };
            assert!(g.card_width > 0.);
            assert!(
                (g.card_width * g.columns as f32 + g.column_gap * (g.columns - 1) as f32 + rail
                    - width)
                    .abs()
                    < 0.01
            );
        }
        assert_eq!(geometry(480., 1600., false).columns, 3);
        assert_eq!(geometry(820., 1600., false).columns, 4);
        assert_eq!(geometry(1100., 1600., false).columns, 5);
    }
    #[test]
    fn alphabet_position_uses_the_complete_order_and_unicode_buckets() {
        let names = ["Arrival", "Borealis", "Borealis", "Cello", "中原", "1984"];
        assert_eq!(letter_offset(names, 'B'), Some(1));
        assert_eq!(letter_offset(names, 'Z'), Some(4));
        assert_eq!(letter_offset(names, '#'), Some(5));
        assert_eq!(letter_offset(names, 'D'), None);
    }
}
