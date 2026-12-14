//! The purpose-built player preview from AppearancePreviewScene.vue.
use super::*;
use gpui::{prelude::*, *};
use twilight_gpu_fx::{
    FluidBackdropState, FluidBackdropSurface, MaterialTone, WallpaperBackdropCache,
    WallpaperBackdropParams, WallpaperBackdropSurface,
};
use twilight_theme::*;

const COVER: &[u8] = include_bytes!("../../../../resources/appearance-preview-cover.svg");

fn cover_bitmap(cx: &App) -> Option<&'static image::RgbaImage> {
    static BITMAP: std::sync::OnceLock<Option<image::RgbaImage>> = std::sync::OnceLock::new();
    BITMAP
        .get_or_init(|| {
            let rendered = cx.svg_renderer().render_single_frame(COVER, 1.).ok()?;
            let size = rendered.size(0);
            let mut bytes = rendered.as_bytes(0)?.to_vec();
            for pixel in bytes.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
            image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, bytes)
        })
        .as_ref()
}

fn number(theme: &ActiveThemeState, key: &str, fallback: f32) -> f32 {
    theme
        .tokens
        .get(key)
        .map_or(fallback, |_| theme.tokens.number(key))
}
fn color(theme: &ActiveThemeState, key: &str, fallback: &str) -> Hsla {
    theme
        .tokens
        .color_opt(key)
        .unwrap_or_else(|| theme.tokens.color(fallback))
}

pub(super) fn render(
    theme: &ActiveThemeState,
    width: f32,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    use twilight_ui::l;
    let locale = twilight_ui::ActiveLocaleState::current(cx);
    let tokens = &theme.tokens;
    let player = theme
        .runtime
        .modes
        .player
        .as_ref()
        .cloned()
        .unwrap_or_default();
    let artwork = theme
        .runtime
        .modes
        .artwork
        .as_ref()
        .cloned()
        .unwrap_or_default();
    let layout = player.layout.unwrap_or_default();
    let frame = artwork.frame.unwrap_or_default();
    let backdrop = player.backdrop.unwrap_or_default();
    let custom_background = theme
        .resolved_page_background(Some(AppBackgroundPage::Player))
        .custom_background;
    let fluid = !custom_background
        && (backdrop == ThemePlayerBackdrop::Fluid
            || (backdrop == ThemePlayerBackdrop::Follow
                && theme.now_playing_background == "fluid"));
    let blur = !custom_background
        && (backdrop == ThemePlayerBackdrop::CoverBlur
            || (backdrop == ThemePlayerBackdrop::Follow && theme.now_playing_background == "blur"));
    let bg = color(theme, "surface.player", "surface.app");
    let ink = tokens.color("color.neutral.900");
    let gap = number(
        theme,
        "--te-lyric-cover-gap",
        number(theme, "playback.stage.spread", 44.),
    );
    let span = number(
        theme,
        "--te-lyric-max-width",
        number(theme, "playback.stage.span", 640.),
    );
    let left_width = match layout {
        ThemePlayerLayout::FullCover => 420.,
        ThemePlayerLayout::LyricsFocus => 210.,
        ThemePlayerLayout::Minimal => 420.,
        _ => 320.,
    };
    let total = if layout == ThemePlayerLayout::FullCover {
        1040.
    } else if layout == ThemePlayerLayout::Minimal {
        420.
    } else {
        left_width + gap + span
    };
    let grid_width = (width - 80.).min(total).max(240.);
    let left_width = if layout == ThemePlayerLayout::Minimal {
        grid_width
    } else {
        left_width.min((grid_width - gap - 260.).max(150.))
    };
    let cover_size = (260.
        * number(
            theme,
            "--te-playback-cover-size",
            number(theme, "playback.cover.scale", 100.),
        )
        / 100.)
        .min(left_width);
    let radius = number(theme, "--te-playback-cover-radius", 20.);
    let frame_border = color(theme, "--te-playback-cover-border", "surface.cardBorder");
    let cover_surface = color(theme, "--te-playback-cover-surface", "surface.card");
    let image = cx.svg_renderer().render_single_frame(COVER, 1.).ok();
    let round = frame == ThemeArtworkFrame::Vinyl;
    let image_round = round || artwork.spin == Some(ThemeArtworkSpin::On);
    let mut cover = div()
        .relative()
        .size(px(cover_size))
        .rounded(px(if round { 999. } else { radius }))
        .overflow_hidden()
        .border_1()
        .border_color(frame_border)
        .bg(cover_surface)
        .when(artwork.shadow != Some(ThemeArtworkShadow::Off), |d| {
            d.shadow(tokens.shadows("playback.cover.shadow"))
        });
    cover = match frame {
        ThemeArtworkFrame::SubtleRing => cover.border_2(),
        ThemeArtworkFrame::GlassFrame => cover
            .p(px(10.))
            .bg(tokens.color("surface.card").opacity(0.45)),
        ThemeArtworkFrame::Polaroid => cover.p(px(12.)).pb(px(34.)).bg(cover_surface.opacity(0.75)),
        ThemeArtworkFrame::Vinyl => cover.p(px(28.)).border_2().bg(ink.blend(bg.opacity(0.18))),
        _ => cover,
    };
    if let Some(image) = image {
        cover = cover.child(
            img(image)
                .size_full()
                .object_fit(ObjectFit::Cover)
                .rounded(px(if image_round {
                    999.
                } else {
                    match frame {
                        ThemeArtworkFrame::GlassFrame => (radius - 6.).max(0.),
                        ThemeArtworkFrame::Polaroid => (radius - 8.).max(0.),
                        _ => radius,
                    }
                })),
        );
    }
    cover = cover.child(
        canvas(
            |bounds, _, _| bounds,
            |bounds, _, _, cx| {
                twilight_ui::audit::record("appearance-player-cover".into(), vec![bounds], cx);
            },
        )
        .absolute()
        .inset_0(),
    );
    let centered = player.title_align == Some(ThemePlayerTitleAlign::Center);
    let metadata = div()
        .w_full()
        .max_w(px(260.))
        .when(centered, |d| d.text_center())
        .child(
            div()
                .text_size(px(22.))
                .font_weight(FontWeight::BOLD)
                .text_color(ink)
                .mb(px(6.))
                .child(l(locale, "夜空中的旋律", "Midnight Melody")),
        )
        .child(
            div()
                .text_size(px(13.))
                .text_color(tokens.color("color.neutral.600"))
                .child(l(locale, "示例歌手 · 青色回忆", "Sample Artist · Blue Memories")),
        );
    let left = div()
        .w(px(left_width))
        .flex_none()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(18.))
        .child(cover)
        .child(metadata);
    let align = player.lyrics_align.unwrap_or_default();
    let center_lyrics = align == ThemePlayerLyricsAlign::Center
        || (align == ThemePlayerLyricsAlign::Follow && centered);
    let right_lyrics = align == ThemePlayerLyricsAlign::Right;
    let lyric_scale = number(theme, "--te-playback-lyric-scale", 100.) / 100.;
    let density = number(theme, "--te-playback-lyric-density", 14.);
    let inactive = color(theme, "--te-playback-lyric-text", "color.neutral.500")
        .opacity(number(theme, "--te-playback-lyric-inactive-opacity", 66.) / 100.);
    let active = color(
        theme,
        "--te-playback-lyric-active-text",
        "color.neutral.900",
    );
    let karaoke = color(theme, "--te-playback-lyric-karaoke", "color.neutral.900");
    let time_style = player.time_style.unwrap_or_default();
    let mut lyrics = div()
        .relative()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(density))
        .when(center_lyrics, |d| d.text_center().items_center())
        .when(right_lyrics, |d| d.text_right().items_end())
        .when(layout == ThemePlayerLayout::Split, |d| {
            d.py(px(24.))
                .px(px(28.))
                .rounded(px(number(theme, "--te-radius-lg", 18.)))
                .bg(tokens.color("surface.card").opacity(0.72))
                .border_1()
                .border_color(tokens.color("surface.cardBorder"))
        })
        .child(
            div()
                .flex()
                .when(center_lyrics, |d| d.justify_center())
                .when(right_lyrics, |d| d.justify_end())
                .child(
                    div()
                        .px(px(if time_style == ThemePlayerTimeStyle::Minimal {
                            0.
                        } else {
                            12.
                        }))
                        .py(px(4.))
                        .rounded(px(999.))
                        .text_size(px(12.))
                        .text_color(color(
                            theme,
                            "--te-playback-control-text",
                            "color.neutral.700",
                        ))
                        .bg(if time_style == ThemePlayerTimeStyle::Minimal {
                            transparent_black()
                        } else {
                            color(
                                theme,
                                "--te-player-time-surface",
                                "playback.control.surface",
                            )
                        })
                        .border_1()
                        .border_color(if time_style == ThemePlayerTimeStyle::Minimal {
                            transparent_black()
                        } else if time_style == ThemePlayerTimeStyle::Glass {
                            frame_border
                        } else {
                            tokens.color("playback.control.border")
                        })
                        .child("01:28 / 03:45"),
                ),
        );
    let inactive_line = |text: &'static str| {
        div()
            .px(px(12.))
            .py(px(6.))
            .rounded(px(12.))
            .text_size(px(16. * lyric_scale))
            .line_height(px(24. * lyric_scale))
            .text_color(inactive)
            .child(text)
    };
    let highlight = player.lyric_highlight.unwrap_or_default();
    let active_line = div()
        .px(px(12.))
        .py(px(6.))
        .rounded(px(12.))
        .font_weight(FontWeight::BOLD)
        .when(highlight != ThemePlayerLyricHighlight::Minimal, |d| {
            d.bg(color(
                theme,
                "--te-playback-lyric-active-surface",
                "playback.accent",
            ))
            .border_1()
            .border_color(color(
                theme,
                "--te-playback-lyric-active-border",
                "playback.control.border",
            ))
        })
        .when(highlight == ThemePlayerLyricHighlight::Glow, |d| {
            d.shadow(tokens.shadows("--te-playback-lyric-active-shadow"))
        })
        .child(
            div()
                .flex()
                .when(center_lyrics, |d| d.justify_center())
                .when(right_lyrics, |d| d.justify_end())
                .text_size(px(21.
                    * lyric_scale
                    * number(theme, "--te-playback-lyric-active-scale", 102.)
                    / 100.))
                .line_height(px(31.5 * lyric_scale))
                .child(div().text_color(karaoke).child(l(locale, "在夜色中听见", "In the night I hear ")))
                .child(div().text_color(active).child(l(locale, "遥远的回响", "a distant echo"))),
        )
        .child(
            div()
                .mt(px(4.))
                .text_size(px(13. * lyric_scale))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color(
                    theme,
                    "--te-playback-lyric-translation",
                    "color.neutral.500",
                ))
                .child("Hearing the distant echo in the night"),
        );
    lyrics = lyrics
        .child(inactive_line(l(locale, "穿过静谧的星河与微光", "Through silent stars and fading light")))
        .child(active_line)
        .child(inactive_line(l(locale, "每一颗微尘都点亮航向", "Each speck of dust lights up the way")))
        .child(inactive_line(l(locale, "直到黎明漫过天际线", "Until the dawn spills over the skyline")))
        .child(
            canvas(
                |bounds, _, _| bounds,
                |bounds, _, _, cx| {
                    twilight_ui::audit::record("appearance-player-lyrics".into(), vec![bounds], cx);
                },
            )
            .absolute()
            .inset_0(),
        );
    let mut stage = div()
        .relative()
        .size_full()
        .min_h(px(460.))
        .pt(px(28.))
        .px(px(40.))
        .pb(px(96.))
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .bg(if custom_background {
            transparent_black()
        } else {
            bg
        });
    if fluid {
        let tone = if theme.tone == ThemeTone::Dark {
            MaterialTone::Dark
        } else {
            MaterialTone::Light
        };
        if let Ok(cover) = twilight_gpu_fx::master_fluid_cover_cached(
            "appearance-fallback-cover",
            cover_bitmap(cx),
            tone,
            "#3567b5",
        ) {
            let surface: Arc<dyn CustomGpuSurface> =
                Arc::new(FluidBackdropSurface::new(FluidBackdropState {
                    prev_cover: cover.clone(),
                    curr_cover: cover,
                    // PlayingFluidBackdrop starts its paused preview integrator at 0.65.
                    phase: 0.65,
                    swell: 0.,
                    transition: 1.,
                    tone,
                    opacity: 1.,
                }));
            stage = stage
                .child(gpui::surface(surface).absolute().inset_0().size_full())
                .child(div().absolute().inset_0().bg(bg.opacity(0.14)));
        }
    } else if blur {
        if let Some(bitmap) = cover_bitmap(cx) {
            let surface: Arc<dyn CustomGpuSurface> = Arc::new(WallpaperBackdropSurface::new(
                WallpaperBackdropParams {
                    image: Some(WallpaperImageBitmap {
                        cache_key: "appearance-fallback-cover".into(),
                        width: bitmap.width(),
                        height: bitmap.height(),
                        rgba_pixels: Arc::from(bitmap.as_raw().as_slice()),
                    }),
                    blur_px: 30.,
                    scale: 1.12,
                    opacity: 0.62,
                    ..Default::default()
                },
                window.scale_factor(),
                WallpaperBackdropCache::default(),
            ));
            stage = stage
                .child(gpui::surface(surface).absolute().inset_0().size_full())
                .child(div().absolute().inset_0().bg(bg.opacity(0.42)));
        }
    }
    stage
        .child(
            div()
                .relative()
                .w(px(grid_width))
                .flex()
                .gap(px(gap))
                .items_center()
                .when(
                    player.stage_align == Some(ThemePlayerStageAlign::Top),
                    |d| d.items_start(),
                )
                .when(
                    player.stage_align == Some(ThemePlayerStageAlign::Bottom),
                    |d| d.items_end(),
                )
                .child(left)
                .when(layout != ThemePlayerLayout::Minimal, |d| d.child(lyrics)),
        )
        .into_any_element()
}
