use gpui::prelude::*;
use gpui::{
    AnyElement, FontWeight, ObjectFit, PathBuilder, Pixels, Point, canvas, div, img, point, px,
    rgba,
};
use twilight_ui::{CoverImg, HeroDeckVariant, hero_deck_image_source, hsla_from_rgb_u8};

pub(super) fn format_mm_ss(sec: f64) -> String {
    if !sec.is_finite() || sec <= 0.0 {
        return "0:00".to_string();
    }
    let total = sec.floor() as u64;
    format!("{}:{:02}", total / 60, total % 60)
}

pub(super) fn circle_points(cx: f32, cy: f32, r: f32, segments: usize) -> Vec<Point<Pixels>> {
    (0..segments)
        .map(|i| {
            let a = (i as f32 / segments as f32) * std::f32::consts::TAU;
            point(px(cx + r * a.cos()), px(cy + r * a.sin()))
        })
        .collect()
}

pub(super) fn cover_accent_from_title(title: &str) -> u32 {
    if title.contains('夜') || title.to_lowercase().contains("nocturne") {
        return 0x2563eb;
    }
    let hash = title
        .bytes()
        .fold(0u32, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u32));
    const PALETTE: [u32; 6] = [0x2563eb, 0x0d9488, 0x7c3aed, 0xdb2777, 0xd97706, 0x0284c7];
    PALETTE[(hash as usize) % PALETTE.len()]
}

/// Renders the signature Twilight Echo `-6deg` tilted album sleeve + grooved vinyl record,
/// matching Electron's `LocalHome.vue` / `NightHarborHome.vue` (`01,02,03,23,25,26,27`).
/// When `cover_url` is present, renders the real album artwork in front of a grooved vinyl disc.
pub(super) fn render_hero_vinyl_deck(
    title: &str,
    cover_url: Option<&str>,
    variant: HeroDeckVariant,
    size_scale: f32,
) -> AnyElement {
    let box_w = 344.0 * size_scale;
    let box_h = 264.0 * size_scale;
    let initial = title
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "♪".to_string());
    let is_obsidian = matches!(variant, HeroDeckVariant::ObsidianDarkVinyl { .. });

    if let Some(src) = cover_url.map(str::trim).filter(|s| !s.is_empty()) {
        let accent_rgb = match variant {
            HeroDeckVariant::TrackCover { accent_rgb, .. }
            | HeroDeckVariant::ObsidianDarkVinyl { accent_rgb } => accent_rgb,
            HeroDeckVariant::LocalFallback{..} | HeroDeckVariant::EmptyOnlineSleeve { .. }
            | HeroDeckVariant::WorkshopDarkSleeve { .. } => 0x2563eb,
        };
        let lr = ((accent_rgb >> 16) & 0xff) as u8;
        let lg = ((accent_rgb >> 8) & 0xff) as u8;
        let lb = (accent_rgb & 0xff) as u8;
        let vinyl_canvas = canvas(
            |bounds, _, _| bounds,
            move |bounds, _, win, _| {
                let cx_p = f32::from(bounds.origin.x) + 224.0 * size_scale;
                let cy_p = f32::from(bounds.origin.y) + 132.0 * size_scale;
                let r = 96.0 * size_scale;

                let outer_pts = circle_points(cx_p, cy_p, r, 64);
                let mut disc = PathBuilder::fill();
                disc.add_polygon(&outer_pts, true);
                if let Ok(path) = disc.build() {
                    win.paint_path(
                        path,
                        if is_obsidian {
                            hsla_from_rgb_u8(20, 22, 28, 1.0)
                        } else {
                            hsla_from_rgb_u8(242, 245, 249, 1.0)
                        },
                    );
                }

                let mut rim = PathBuilder::stroke(px(1.0));
                rim.add_polygon(&outer_pts, true);
                if let Ok(path) = rim.build() {
                    win.paint_path(
                        path,
                        if is_obsidian {
                            hsla_from_rgb_u8(255, 255, 255, 0.14)
                        } else {
                            hsla_from_rgb_u8(15, 23, 42, 0.14)
                        },
                    );
                }

                let groove_col = if is_obsidian {
                    hsla_from_rgb_u8(255, 255, 255, 0.09)
                } else {
                    hsla_from_rgb_u8(15, 23, 42, 0.08)
                };
                for i in 0..8 {
                    let gr = r * (0.48 + (i as f32) * 0.06);
                    let pts = circle_points(cx_p, cy_p, gr, 56);
                    let mut pb = PathBuilder::stroke(px(1.0));
                    pb.add_polygon(&pts, true);
                    if let Ok(path) = pb.build() {
                        win.paint_path(path, groove_col);
                    }
                }

                let label_pts = circle_points(cx_p, cy_p, r * 0.34, 40);
                let mut lbl = PathBuilder::fill();
                lbl.add_polygon(&label_pts, true);
                if let Ok(path) = lbl.build() {
                    win.paint_path(
                        path,
                        if is_obsidian {
                            hsla_from_rgb_u8(37, 99, 235, 1.0)
                        } else {
                            hsla_from_rgb_u8(lr, lg, lb, 1.0)
                        },
                    );
                }

                let hole_pts = circle_points(cx_p, cy_p, r * 0.075, 20);
                let mut hole = PathBuilder::fill();
                hole.add_polygon(&hole_pts, true);
                if let Ok(path) = hole.build() {
                    win.paint_path(
                        path,
                        if is_obsidian {
                            hsla_from_rgb_u8(20, 22, 28, 1.0)
                        } else {
                            hsla_from_rgb_u8(242, 245, 249, 1.0)
                        },
                    );
                }
            },
        )
        .w(px(box_w))
        .h(px(box_h));

        return div()
            .relative()
            .w(px(box_w))
            .h(px(box_h))
            .flex_shrink_0()
            .child(vinyl_canvas)
            .child(
                div()
                    .absolute()
                    .left(px(26.0 * size_scale))
                    .top(px(32.0 * size_scale))
                    .child(CoverImg::new(
                        Some(src.to_string()),
                        px(200.0 * size_scale),
                        px(14.0 * size_scale),
                    )),
            )
            .into_any_element();
    }

    div()
        .relative()
        .w(px(box_w))
        .h(px(box_h))
        .flex_shrink_0()
        .child(
            img(hero_deck_image_source(if let HeroDeckVariant::TrackCover{dark,..}=variant{HeroDeckVariant::LocalFallback{dark}}else{variant}))
                .w(px(box_w))
                .h(px(box_h))
                .object_fit(ObjectFit::Contain),
        )
        .when(matches!(variant,HeroDeckVariant::TrackCover{..}),|d|d.child(
            div().absolute().left(px(96.*size_scale)).top(px(87.*size_scale)).text_size(px(72.*size_scale)).text_color(if matches!(variant,HeroDeckVariant::TrackCover{dark:true,..}){gpui::rgba(0xffffff80)}else{gpui::rgba(0x11111162)}).child("♪")))
        .when(is_obsidian, |d| {
            d.child(
                div()
                    .absolute()
                    .left(px(34.0 * size_scale))
                    .top(px(40.0 * size_scale))
                    .w(px(184.0 * size_scale))
                    .h(px(184.0 * size_scale))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_between()
                    .py(px(14.0 * size_scale))
                    .child(div())
                    .child(
                        div()
                            .font_family("Georgia")
                            .text_size(px(62.0 * size_scale))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgba(0xffffffe8))
                            .child(initial),
                    )
                    .child(
                        div()
                            .text_size(px(9.0 * size_scale))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgba(0xffffff90))
                            .child("TWILIGHT RECORDS"),
                    ),
            )
        })
        .into_any_element()
}
