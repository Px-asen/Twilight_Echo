use super::LocalPagesView;
use super::helpers::circle_points;
use super::types::*;
use chrono::{Datelike, NaiveDate, Utc};
use gpui::prelude::*;
use gpui::{
    AnyElement, Context, FontWeight, PathBuilder, SharedString, Window, canvas, div,
    point, px,
};
use std::collections::HashMap;
use twilight_core::{
    ListeningDayTotal, PeriodTrendDirection, epoch_days_from_day_key, utc_day_key_from_epoch_ms,
};
use twilight_theme::ThemeIconSlot;
use twilight_ui::presence_motion::{disclosure_chevron, inline_disclosure};
use twilight_ui::{ActiveLocaleState, ActiveThemeState, CoverImg, ThemeIcon, UiLocale, hsla_from_rgb_u8, l};

fn journal_cover(cover: Option<String>, size: f32, radius: f32) -> AnyElement {
    if cover.as_deref().is_some_and(|s| !s.trim().is_empty()) {
        return CoverImg::new(cover,px(size),px(radius)).into_any_element();
    }
    static ICON: std::sync::OnceLock<std::sync::Arc<gpui::Image>> = std::sync::OnceLock::new();
    let icon=ICON.get_or_init(||std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png,include_bytes!("../../../../resources/icon.png").to_vec())));
    gpui::img(icon.clone()).size(px(size)).rounded(px(radius)).flex_shrink_0().into_any_element()
}

fn format_duration_text(seconds: f64, locale: UiLocale) -> String {
    let rounded = if seconds.is_finite() && seconds > 0.0 {
        seconds.round() as u64
    } else {
        0
    };
    if rounded < 60 {
        return if locale.is_en() {
            format!("{rounded}s")
        } else {
            format!("{rounded}秒")
        };
    }
    let minutes = rounded / 60;
    if minutes < 60 {
        return if locale.is_en() {
            format!("{minutes}m")
        } else {
            format!("{minutes}分钟")
        };
    }
    let hours = minutes / 60;
    let rem = minutes % 60;
    if rem == 0 {
        if locale.is_en() {
            format!("{hours}h")
        } else {
            format!("{hours}小时")
        }
    } else if locale.is_en() {
        format!("{hours}h {rem}m")
    } else {
        format!("{hours}小时{rem}分钟")
    }
}

fn duration_hero_parts(seconds: f64, locale: UiLocale) -> (String, &'static str) {
    let rounded = if seconds.is_finite() && seconds > 0.0 {
        seconds.round() as u64
    } else {
        0
    };
    if rounded < 60 {
        return (rounded.to_string(), l(locale, "秒", "sec"));
    }
    if rounded < 3600 {
        return ((rounded / 60).to_string(), l(locale, "分钟", "min"));
    }
    let hours = (rounded as f64) / 3600.0;
    let text = format!("{hours:.1}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.').to_string();
    (trimmed, l(locale, "小时", "hrs"))
}

fn format_day_cn(day_key: &str, locale: UiLocale) -> String {
    let mut parts = day_key.split('-');
    let _y = parts.next();
    let m = parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(1);
    let d = parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(1);
    if locale.is_en() {
        const MONTHS: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun",
            "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        format!("{} {d}", MONTHS[(m.saturating_sub(1) as usize) % 12])
    } else {
        format!("{m}月{d}日")
    }
}

fn rhythm_ceiling(max: f64) -> f64 {
    let step = if max <= 300. {60.} else if max <= 1800. {300.} else if max <= 7200. {1800.} else {3600.};
    ((max / (2. * step)).ceil().max(1.)) * step * 2.
}

fn navigate_day(index: usize, len: usize, key: &str, calendar: bool) -> Option<usize> {
    if len == 0 { return None; }
    let end = len - 1;
    let delta = match key {
        "home" => return Some(0), "end" => return Some(end),
        "left" => if calendar {-7} else {-1}, "right" => if calendar {7} else {1},
        "up" => if calendar {-1} else {1}, "down" => if calendar {1} else {-1},
        _ => return None,
    };
    Some(index.saturating_add_signed(delta).min(end))
}

/// Evaluates whether listening analytics has any non-zero history (ignoring zero-activity days).
pub fn analytics_has_history_data(v2: &AnalyticsV2Model, legacy: &ListeningAnalyticsModel) -> bool {
    let total_seconds = if v2.total_seconds > 0.0 {
        v2.total_seconds
    } else {
        (legacy.total_minutes as f64) * 60.0
    };
    let total_plays = if v2.total_plays > 0 {
        v2.total_plays
    } else {
        legacy.total_plays
    };
    let distinct_tracks = if v2.distinct_tracks > 0 {
        v2.distinct_tracks
    } else {
        legacy.distinct_tracks
    };
    total_seconds > 0.0
        || total_plays > 0
        || distinct_tracks > 0
        || v2
            .ranked_tracks
            .iter()
            .any(|t| t.seconds > 0.0 || t.plays > 0)
        || v2
            .ranked_artists
            .iter()
            .any(|a| a.seconds > 0.0 || a.plays > 0)
        || v2.footprint_active_days > 0
        || v2
            .footprint_days
            .iter()
            .any(|d| d.seconds > 0.0 || d.plays > 0)
}

impl LocalPagesView {
    pub(super) fn render_analytics(
        &mut self,
        dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = cx.global::<ActiveThemeState>().palette.clone();
        let ink = palette.neutral_900;
        let secondary = palette.neutral_700;
        let muted = palette.neutral_500;
        let surface = palette.card_bg;
        let line = palette.card_border;
        let soft = palette.subtle_bg;
        let locale = ActiveLocaleState::current(cx);
        let accent = palette.primary;

        let viewport_width = window.viewport_size().width.as_f32();
        let padding = if viewport_width <= 700. {16.} else if viewport_width <= 1100. {28.} else {44.};
        let inner = (self.analytics_width - 2. * padding - 10.).min(1240.);
        let compact = inner <= 800.;
        let narrow = inner <= 580.;
        let weak = cx.weak_entity();
        let v2 = &self.model.analytics_v2;
        let legacy = &self.model.analytics;

        // Anchor header date, rhythm chart, and footprint calendar to the exact same UTC day.
        let (utc_year, utc_month, utc_day, today_key) = if !v2.today_key.is_empty() {
            (v2.utc_year, v2.utc_month, v2.utc_day, v2.today_key.clone())
        } else if let Some(clock) = self.home_visual_clock {
            let u = clock.with_timezone(&Utc);
            (
                u.year(),
                u.month(),
                u.day(),
                format!("{:04}-{:02}-{:02}", u.year(), u.month(), u.day()),
            )
        } else {
            let u = Utc::now();
            (
                u.year(),
                u.month(),
                u.day(),
                format!("{:04}-{:02}-{:02}", u.year(), u.month(), u.day()),
            )
        };

        let total_seconds = if v2.total_seconds > 0.0 {
            v2.total_seconds
        } else {
            (legacy.total_minutes as f64) * 60.0
        };
        let total_plays = if v2.total_plays > 0 {
            v2.total_plays
        } else {
            legacy.total_plays
        };
        let distinct_tracks = if v2.distinct_tracks > 0 {
            v2.distinct_tracks
        } else {
            legacy.distinct_tracks
        };
        let has_data = analytics_has_history_data(v2, legacy);

        let act_clear = self.actions.clone();
        let act_go_lib = self.actions.clone();

        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .pb(px(28.0))
            .border_b_1()
            .border_color(line)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_baseline()
                            .child(
                                div()
                                    .text_size(px(if narrow {30.} else {36.}))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(ink)
                                    .child(l(locale, "听歌统计", "Listening Journal")),
                            )
                            .child(
                                div()
                                    .text_size(px(if narrow {30.} else {36.}))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(accent)
                                    .child("."),
                            ),
                    )
                    .when_some(v2.clear_notice.clone(), |d, note| {
                        d.child(
                            div()
                                .id("analytics-clear-notice")
                                .px(px(10.0))
                                .py(px(4.0))
                                .rounded(px(8.0))
                                .bg(accent.opacity(0.12))
                                .text_size(px(12.0))
                                .text_color(accent)
                                .child(note),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_baseline()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_size(px(26.0))
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(ink)
                                    .child(utc_year.to_string()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted.opacity(0.5))
                                    .child("|"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child(format!("{utc_month:02} / {utc_day:02}")),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(muted)
                            .child(l(locale, "记录保存在本机", "Stored locally on this device")),
                    )
                    .child(
                        div()
                            .on_children_prepainted(|bounds, _, cx| {
                                twilight_ui::audit::record("analytics-clear".into(), bounds, cx)
                            })
                            .id("analytics-clear")
                            .mt(px(6.0))
                            .px(px(14.0))
                            .py(px(7.0))
                            .rounded(px(9.0))
                            .bg(surface)
                            .border_1()
                            .border_color(line)
                            .text_size(px(12.0))
                            .text_color(muted)
                            .when(!has_data, |d| d.opacity(0.45))
                            .when(has_data, |d| {
                                d.cursor_pointer()
                                    .hover(|s| {
                                        s.border_color(palette.danger.opacity(0.6))
                                            .text_color(palette.danger)
                                    })
                                    .focusable().tab_stop(true).role(gpui::Role::Button).on_click(move |_ev, _w, _cx| {
                                        act_clear.dispatch(&LocalPagesAction::OpenAnalyticsClear);
                                    })
                            })
                            .child(l(locale, "清除数据", "Clear Data")),
                    ),
            );

        let body: AnyElement = if !has_data {
            let vinyl_ring_canvas = canvas(
                |bounds, _, _| bounds,
                move |bounds, _, win, _| {
                    let cx_p = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                    let cy_p = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                    let max_r =
                        f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.48;
                    let groove_col = if dark {
                        hsla_from_rgb_u8(255, 255, 255, 0.085)
                    } else {
                        hsla_from_rgb_u8(15, 23, 42, 0.12)
                    };
                    for i in 0..9 {
                        let r = max_r * (0.44 + (i as f32) * 0.07);
                        let pts = circle_points(cx_p, cy_p, r, 64);
                        let mut pb = PathBuilder::stroke(px(1.0));
                        pb.add_polygon(&pts, true);
                        if let Ok(path) = pb.build() {
                            win.paint_path(path, groove_col);
                        }
                    }
                    let inner_pts = circle_points(cx_p, cy_p, max_r * 0.36, 48);
                    let mut fill_pb = PathBuilder::fill();
                    fill_pb.add_polygon(&inner_pts, true);
                    if let Ok(path) = fill_pb.build() {
                        win.paint_path(
                            path,
                            if dark {
                                hsla_from_rgb_u8(255, 255, 255, 0.04)
                            } else {
                                hsla_from_rgb_u8(15, 23, 42, 0.05)
                            },
                        );
                    }
                    let mut stroke_pb = PathBuilder::stroke(px(1.0));
                    stroke_pb.add_polygon(&inner_pts, true);
                    if let Ok(path) = stroke_pb.build() {
                        win.paint_path(path, groove_col);
                    }
                },
            )
            .size(px(148.0));

            div()
                .flex_1()
                .min_h(px(460.0))
                .flex()
                .flex_col()
                .justify_between()
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(16.0))
                        .child(
                            div()
                                .relative()
                                .size(px(148.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(vinyl_ring_canvas)
                                .child(
                                    div()
                                        .absolute()
                                        .inset_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            ThemeIcon::new(ThemeIconSlot::NavigationSongs)
                                                .size(px(22.0))
                                                .color(secondary),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .mt(px(8.0))
                                .text_size(px(26.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .child(l(locale, "暂无听歌记录", "No Listening History Yet")),
                        )
                        .child(
                            div()
                                .id("analytics-go-library")
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .px(px(22.0))
                                .py(px(10.0))
                                .rounded_full()
                                .bg(ink)
                                .text_color(surface)
                                .cursor_pointer()
                                .focusable().tab_stop(true).role(gpui::Role::Button).on_click(move |_, _, _| {
                                    act_go_lib.dispatch(&LocalPagesAction::NavigateRoute(
                                        LocalPageRoute::SongList,
                                    ));
                                })
                                .child(
                                    ThemeIcon::new(ThemeIconSlot::PlaybackPlay)
                                        .size(px(12.0))
                                        .color(surface),
                                )
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::BOLD)
                                        .child(l(locale, "去音乐库，听一首", "Go Listen in Library")),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(muted)
                                .child(l(
                                    locale,
                                    "不需要打卡，也没有目标。只管享受音乐。",
                                    "No streaks required, no targets. Just enjoy the music.",
                                )),
                        )
                        ,
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .text_size(px(10.5))
                        .text_color(muted.opacity(0.75))
                        .child(l(
                            locale,
                            "汇总本机各音源的聆听记录 · 每日时长保留 730 天，曲目记录最多 10,000 首。",
                            "Aggregated local listening across sources · daily totals kept for 730 days, up to 10,000 tracks.",
                        ))
                        .child(l(
                            locale,
                            "累计榜单不随时长范围变化；记录可能因保留策略而不完整。",
                            "All-time rankings do not depend on the selected range; records may be incomplete per retention policy.",
                        )),
                )
                .into_any_element()
        } else {
            // 1. Journal Hero
            let (hero_val, hero_unit) = duration_hero_parts(total_seconds, locale);
            let art = if narrow {90.} else if inner <= 800. {90.} else if inner <= 1050. {112.} else {140.};
            let fav_card = if let Some(fav) = &v2.favorite_track {
                let mut copy = div().flex_1().min_w_0().flex().flex_col().gap(px(5.))
                    .child(div().text_size(px(10.)).font_weight(FontWeight::SEMIBOLD).text_color(muted).child("ON REPEAT / 01"))
                    .child(div().text_size(px(12.)).text_color(secondary).child(l(locale, "播放最多", "Most Played")))
                    .child(div().text_size(px(if inner > 1050. {20.} else {16.})).font_weight(FontWeight::SEMIBOLD).text_ellipsis().child(fav.title.clone()))
                    .child(div().text_size(px(12.)).text_color(muted).text_ellipsis().child(fav.artist.clone()));
                if fav.resolved_track_id.is_some() {
                    let key = fav.stat_key.clone();
                    let actions = self.actions.clone();
                    copy = copy.child(div().flex().child(div().id("analytics-hero-replay").role(gpui::Role::Button).focusable().tab_stop(true)
                        .on_click(move |_, _, _| actions.dispatch(&LocalPagesAction::Analytics(AnalyticsAction::PlayTrack(key.clone()))))
                        .mt(px(7.)).px(px(12.)).py(px(6.)).rounded_full().bg(soft).cursor_pointer().flex().items_center().gap(px(8.))
                        .child(ThemeIcon::new(ThemeIconSlot::PlaybackPlay).size(px(11.)).color(ink))
                        .child(div().text_size(px(12.)).child(l(locale, "再听一次", "Listen Again")))
                        .child(div().text_size(px(11.)).text_color(muted).child(format_duration_text(fav.seconds, locale)))));
                } else {
                    copy = copy.child(div().text_size(px(11.)).text_color(muted).child(l(locale, "音源暂不可用 · 回响仍在", "Source unavailable · echo remains")));
                }
                div().min_w_0().when(narrow, |d| d.w_full()).when(!narrow, |d| d.flex_1())
                    .flex().items_center().gap(px(if compact {18.} else {28.})).p(px(if compact {16.} else {24.})).rounded(px(16.))
                    .bg(gpui::linear_gradient(115.,gpui::linear_color_stop(accent.opacity(0.),0.),gpui::linear_color_stop(accent.opacity(if dark {0.04} else {0.06}),1.)))
                    .child(div().relative().flex_shrink_0().w(px(art+22.)).h(px(art+8.))
                        .child(div().absolute().left(px(22.)).top(px(3.)).size(px(art)).rounded_full()
                          .bg(if dark {palette.neutral_100} else {ink}).flex().items_center().justify_center()
                          .child(div().size(px(art * 0.36)).rounded_full().bg(muted)))
                        .child(div().absolute().top(px(3.)).child(journal_cover(fav.cover_url.clone(), art, 3.))))
                    .child(copy)
            } else {
                div().flex_1().text_color(muted).text_size(px(12.)).child(l(
                    locale,
                    "下一首喜欢的歌，正在路上。",
                    "Your next favorite track is on its way.",
                ))
            };

            let journal_hero = div()
                .flex()
                .when(narrow, |d| d.flex_col()).when(!narrow, |d| d.flex_row())
                .items_center()
                .justify_between()
                .gap(px(if inner <= 1050. {20.} else {36.}))
                .py(px(12.0))
                .child(
                    div().when(narrow, |d| d.w_full()).when(!narrow, |d| d.flex_1())
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(muted)
                                .child(l(locale, "与音乐相处了", "Time Spent with Music")),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_baseline()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(if narrow {72.} else {(inner * 0.065).clamp(56., 88.)}))
                                        .font_weight(FontWeight::MEDIUM)
                                        .line_height(px(if narrow {76.} else {(inner * 0.065).clamp(56., 88.) * 1.05}))
                                        .text_color(ink)
                                        .child(hero_val),
                                )
                                .child(
                                    div()
                                        .text_size(px(15.0))
                                        .text_color(secondary)
                                        .child(hero_unit),
                                ),
                        )
                        .child(div().flex().items_baseline().gap(px(9.))
                            .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(if compact {18.} else {21.})).child(total_plays.to_string()))
                            .child(div().text_size(px(11.)).text_color(muted).child(l(locale, "次播放", "plays")))
                            .child(div().mx(px(10.)).h(px(20.)).w(px(1.)).bg(line))
                            .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(if compact {18.} else {21.})).child(distinct_tracks.to_string()))
                            .child(div().text_size(px(11.)).text_color(muted).child(l(locale, "首留下回响", "tracks echoed")))
                        ).child(div().text_size(px(10.)).text_color(muted).child(l(locale, "现存记录累计", "Total across saved records"))),
                )
                .child(fav_card);

            // 2. Left Column: ListeningRhythm + Sound Shape
            let rhythm_section = self.render_rhythm_section(
                &palette,
                window,
                cx,
            );
            let formats_section = self.render_formats_section(&palette, window, cx);

            // 3. Right Column: ListeningRankings
            let rankings_section = self.render_rankings_section(&palette, window, cx);

            let content_grid = div()
                .flex()
                .when(compact, |d| d.flex_col()).when(!compact, |d| d.flex_row())
                .items_stretch()
                .gap(px(24.0))
                .w_full()
                .child(
                    div()
                        .when(compact, |d| d.w_full()).when(!compact, |d| d.flex_1())
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .gap(px(20.0))
                        .child(rhythm_section)
                        .child(formats_section),
                )
                .child(
                    div()
                        .when(compact, |d| d.w_full()).when(!compact, |d| d.w(px((inner - 24.) / if inner <= 1050. {2.15} else {2.36})))
                        .flex_shrink_0()
                        .child(rankings_section),
                );

            // 4. ListeningFootprint (365-day heatmap)
            let footprint_section = self.render_footprint_section(&palette, &today_key, window, cx);

            let footer = div()
                .pt(px(14.0))
                .border_t_1()
                .border_color(line)
                .flex()
                .flex_col()
                .gap(px(3.0))
                .text_size(px(10.5))
                .text_color(muted.opacity(0.8))
                .child(l(
                    locale,
                    "汇总本机各音源的聆听记录 · 每日时长保留 730 天，曲目记录最多 10,000 首。",
                    "Aggregated local listening across sources · daily totals kept for 730 days, up to 10,000 tracks.",
                ))
                .child(l(
                    locale,
                    "累计榜单不随时长范围变化；记录可能因保留策略而不完整。",
                    "All-time rankings do not depend on the selected range; records may be incomplete per retention policy.",
                ));

            div()
                .flex()
                .flex_col()
                .gap(px(22.0))
                .child(journal_hero)
                .child(content_grid)
                .child(footprint_section)
                .child(footer)
                .into_any_element()
        };

        div()
            .relative().id("lp-analytics-scroll")
            .child(canvas(move |b,_,cx| { let w=b.size.width.as_f32(); let _ = weak.update(cx, |v,cx| { if (v.analytics_width - w).abs()>0.5 {v.analytics_width=w; cx.notify();} }); }, |_,_,_,_|{}).absolute().size_full())
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(20.0))
                    .max_w(px(1240. + 2. * padding))
                    .w_full()
                    .mx_auto()
                    .pl(px(padding)).pr(px(padding + 10.))
                    .pt(px(48.0))
                    .pb(px(140.0))
                    .child(header)
                    .child(body),
            )
            .into_any_element()
    }

    fn render_analytics_range_pills(
        &self,
        p: &twilight_ui::BohrPalette,
        range: u32,
        locale: UiLocale,
    ) -> AnyElement {
        let mut range_pills = div()
            .flex()
            .flex_row()
            .gap(px(4.0))
            .p(px(3.0))
            .rounded(px(9.0))
            .bg(p.subtle_bg)
            .border_1()
            .border_color(p.card_border);
        for (d, label, audit_id) in [
            (7u32, l(locale, "7 天", "7D"), "analytics-range-7d"),
            (30u32, l(locale, "30 天", "30D"), "analytics-range-30d"),
            (90u32, l(locale, "90 天", "90D"), "analytics-range-90d"),
        ] {
            let active = range == d;
            let act = self.actions.clone();
            let audit_key = audit_id.to_string();
            range_pills = range_pills.child(
                div()
                    .on_children_prepainted(move |bounds, _, cx| {
                        twilight_ui::audit::record(audit_key.clone(), bounds, cx);
                    })
                    .id(SharedString::from(format!("rhythm-range-{d}")))
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .when(active, |el| {
                        el.bg(p.card_bg).border_1().border_color(p.card_border)
                    })
                    .text_size(px(11.5))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if active { p.neutral_900 } else { p.neutral_500 })
                    .cursor_pointer()
                    .focusable().tab_stop(true).role(gpui::Role::Button).on_click(move |_, _, _| {
                        act.dispatch(&LocalPagesAction::Analytics(
                            AnalyticsAction::SetRhythmRange(d),
                        ));
                    })
                    .child(label),
            );
        }
        range_pills.into_any_element()
    }

    fn render_rhythm_section(
        &mut self,
        p: &twilight_ui::BohrPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let v2 = &self.model.analytics_v2;
        let range = v2.rhythm_range_days;
        let display_days = if range == 0 { 365 } else { range };
        let summary = v2.rhythm_summary.as_ref();

        let (period_total_sec, avg_sec, active_days, streak, trend_text) = if let Some(s) = summary
        {
            let fmt_pct = |v: f64| {
                let raw = format!("{:.1}", v.abs());
                raw.trim_end_matches('0').trim_end_matches('.').to_string()
            };
            let trend = match s.trend_direction {
                PeriodTrendDirection::Up => {
                    let pct = fmt_pct(s.delta_percent.unwrap_or(0.0));
                    if locale.is_en() {
                        format!("+{pct}% vs prior {display_days} days")
                    } else {
                        format!("多 {pct}% 比前 {display_days} 天")
                    }
                }
                PeriodTrendDirection::Down => {
                    let pct = fmt_pct(s.delta_percent.unwrap_or(0.0));
                    if locale.is_en() {
                        format!("-{pct}% vs prior {display_days} days")
                    } else {
                        format!("少 {pct}% 比前 {display_days} 天")
                    }
                }
                PeriodTrendDirection::Same => {
                    if s.total_seconds > 0.0 {
                        l(locale, "与前期持平", "Same as prior period").to_string()
                    } else {
                        l(locale, "暂无记录", "No records").to_string()
                    }
                }
                PeriodTrendDirection::New => l(locale, "前期暂无记录", "No prior records").to_string(),
            };
            (
                s.total_seconds,
                s.average_seconds,
                s.active_days,
                s.longest_streak,
                trend,
            )
        } else {
            (
                0.0,
                0.0,
                0,
                0,
                l(locale, "暂无记录", "No records").to_string(),
            )
        };
        let (period_val, period_unit) = duration_hero_parts(period_total_sec, locale);

        let range_pills = self.render_analytics_range_pills(p, range, locale);

        let days: Vec<ListeningDayTotal> = summary.map(|s| s.days.clone()).unwrap_or_default();
        let max_sec = days
            .iter()
            .map(|d| d.seconds)
            .fold(0.0f64, f64::max)
            .max(60.0);
        let ceiling = rhythm_ceiling(max_sec);
        let hover_idx = self.analytics_hover_rhythm_idx;
        let line_color = p.primary;
        let fill_color = p.primary.opacity(0.08);
        let grid_color = p.card_border;
        let days_for_canvas = days.clone();

        let chart_canvas = canvas(
            |bounds, _, _| bounds,
            move |bounds, _, win, _| {
                if days_for_canvas.is_empty() {
                    return;
                }
                let x0 = f32::from(bounds.origin.x);
                let y0 = f32::from(bounds.origin.y);
                let w = f32::from(bounds.size.width).max(1.0);
                let h = f32::from(bounds.size.height).max(1.0);

                // Horizontal baseline & mid guide lines
                for frac in [0.0f32, 0.5, 1.0] {
                    let y = y0 + h * (12. + 144. * frac) / 168.;
                    let mut pb = PathBuilder::stroke(px(1.0));
                    pb.move_to(point(px(x0), px(y)));
                    pb.line_to(point(px(x0 + w), px(y)));
                    if let Ok(path) = pb.build() {
                        win.paint_path(path, grid_color);
                    }
                }

                let n = days_for_canvas.len();
                let mut pts = Vec::with_capacity(n);
                for (i, d) in days_for_canvas.iter().enumerate() {
                    let tx = if n <= 1 {
                        0.5
                    } else {
                        i as f32 / (n - 1) as f32
                    };
                    let ratio = (d.seconds / ceiling).clamp(0.0, 1.0) as f32;
                    let px_x = x0 + (8. + tx * 624.) * w / 640.;
                    let px_y = y0 + h * (156. - ratio * 144.) / 168.;
                    pts.push(point(px(px_x), px(px_y)));
                }

                if pts.len() >= 2 {
                    let mut area = PathBuilder::fill();
                    area.move_to(point(pts[0].x, px(y0 + h * 156. / 168.)));
                    for pt in &pts {
                        area.line_to(*pt);
                    }
                    area.line_to(point(pts[pts.len() - 1].x, px(y0 + h * 156. / 168.)));
                    area.close();
                    if let Ok(path) = area.build() {
                        win.paint_path(path, fill_color);
                    }

                    let mut line = PathBuilder::stroke(px(2.0));
                    line.move_to(pts[0]);
                    for pt in &pts[1..] {
                        line.line_to(*pt);
                    }
                    if let Ok(path) = line.build() {
                        win.paint_path(path, line_color);
                    }
                }

                if let Some(hi) = hover_idx
                    && let Some(pt) = pts.get(hi)
                {
                    let mut guide = PathBuilder::stroke(px(1.0));
                    guide.move_to(point(pt.x, px(y0)));
                    guide.line_to(point(pt.x, px(y0 + h)));
                    if let Ok(path) = guide.build() {
                        win.paint_path(path, line_color.opacity(0.45));
                    }
                    let dot_pts = circle_points(f32::from(pt.x), f32::from(pt.y), 4.0, 16);
                    let mut dot = PathBuilder::fill();
                    dot.add_polygon(&dot_pts, true);
                    if let Ok(path) = dot.build() {
                        win.paint_path(path, line_color);
                    }
                }
            },
        )
        .w_full()
        .h(px(168.0));

        // Interactive hover hit-bands over the chart
        let count = days.len();
        let mut hover_strips = div().on_children_prepainted(|bounds,_,cx|twilight_ui::audit::record("analytics-rhythm-chart".into(),bounds,cx)).id("analytics-rhythm-chart").focusable().tab_stop(true)
            .on_key_down(cx.listener(move |v,e:&gpui::KeyDownEvent,_,cx| {
                if let Some(n)=navigate_day(v.analytics_hover_rhythm_idx.unwrap_or(count.saturating_sub(1)),count,&e.keystroke.key,false) {
                    v.analytics_hover_rhythm_idx=Some(n);cx.stop_propagation();cx.notify();
                } else if e.keystroke.key=="escape" {v.analytics_hover_rhythm_idx=None;cx.notify();}
            })).absolute().inset_0().flex().flex_row();
        for (i, _) in days.iter().enumerate() {
            hover_strips = hover_strips.child(
                div()
                    .id(SharedString::from(format!("rhythm-band-{i}")))
                    .flex_1()
                    .h_full()
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered {
                            this.analytics_hover_rhythm_idx = Some(i);
                            cx.notify();
                        } else if this.analytics_hover_rhythm_idx == Some(i) {
                            this.analytics_hover_rhythm_idx = None;
                            cx.notify();
                        }
                    })),
            );
        }

        let hover_label = hover_idx.and_then(|i| days.get(i)).map(|d| {
            let day = format_day_cn(&d.day_key, locale);
            let dur = format_duration_text(d.seconds, locale);
            if locale.is_en() {
                format!("{day} · {dur} ({} plays)", d.plays)
            } else {
                format!("{day} · {dur} ({}次)", d.plays)
            }
        });

        let x_start = days
            .first()
            .map(|d| format_day_cn(&d.day_key, locale))
            .unwrap_or_default();
        let x_mid = days
            .get(days.len() / 2)
            .map(|d| format_day_cn(&d.day_key, locale))
            .unwrap_or_default();
        let x_end = days
            .last()
            .map(|d| format_day_cn(&d.day_key, locale))
            .unwrap_or_default();

        let expanded = self.analytics_rhythm_expanded;
        let days_table = expanded.then(|| {
            let mut rows = div().on_children_prepainted(|b,_,cx|twilight_ui::audit::record("journal-daily-rows".into(),b,cx)).id("analytics-rhythm-days").max_h(px(280.)).overflow_y_scroll().flex().flex_col().gap(px(4.0)).pt(px(4.0)).child(div().text_size(px(11.)).text_color(p.neutral_500).child({
                let from = days.first().map(|d| d.day_key.as_str()).unwrap_or("");
                let to = days.last().map(|d| d.day_key.as_str()).unwrap_or("");
                if locale.is_en() {
                    format!("{from} to {to} · UTC")
                } else {
                    format!("{from} 至 {to} · UTC")
                }
            }));
            for d in &days {
                rows = rows.child(
                    div().min_h(px(28.)).flex_shrink_0()
                        .flex()
                        .flex_row()
                        .justify_between()
                        .py(px(4.0))
                        .border_b_1()
                        .border_color(p.card_border)
                        .text_size(px(11.5))
                        .child(div().text_color(p.neutral_700).child(d.day_key.clone()))
                        .child(
                            div()
                                .text_color(p.neutral_500)
                                .child(format_duration_text(d.seconds, locale)),
                        ),
                );
            }
            rows.into_any_element()
        });
        let (fraction, days_table) = inline_disclosure("journal-rhythm", days_table, self.catalog_motion_ms, 14., window, cx);
        let card = div()
            .on_children_prepainted(|bounds, _, cx| {
                twilight_ui::audit::record("analytics-rhythm".to_string(), bounds, cx);
            })
            .id("analytics-rhythm")
            .p(px(if self.analytics_width > 1138. {26.} else {20.}))
            .rounded(px(16.0))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.card_border)
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.neutral_500)
                                    .child("01 / YOUR RHYTHM"),
                            )
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.neutral_900)
                                    .child(l(locale, "聆听的节奏", "Listening Rhythm")),
                            ),
                    )
                    .child(range_pills),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .gap(px(20.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_baseline()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(36.0))
                                    .line_height(px(38.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.neutral_900)
                                    .child(period_val),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(p.neutral_500)
                                    .child(period_unit),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(p.neutral_700)
                            .child(trend_text),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(px(58.0))
                            .h(px(168.0))
                            .flex()
                            .flex_col()
                            .justify_between()
                            .text_size(px(10.0))
                            .text_color(p.neutral_500)
                            .child(format_duration_text(ceiling, locale))
                            .child(format_duration_text(ceiling * 0.5, locale))
                            .child("0"),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .h(px(168.0))
                            .child(chart_canvas)
                            .child(hover_strips)
                            .when_some(hover_label, |d,lbl|d.child(div().absolute().top(px(-18.)).left(gpui::relative((hover_idx.unwrap_or(0) as f32/count.saturating_sub(1).max(1) as f32*0.72).clamp(0.,0.72))).rounded(px(10.)).border_1().border_color(p.card_border).bg(p.card_bg).px(px(9.)).py(px(5.)).text_size(px(11.)).text_color(p.neutral_900).child(lbl)))
                            .when(period_total_sec <= 0.0 && hover_idx.is_none(), |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .inset_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            div()
                                                .px(px(12.0))
                                                .py(px(5.0))
                                                .rounded(px(8.0))
                                                .bg(p.card_bg.opacity(0.85))
                                                .text_size(px(12.0))
                                                .text_color(p.neutral_500)
                                                .child(l(locale, "所选时间内暂无记录", "No records in selected period")),
                                        ),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .pl(px(66.0))
                    .flex()
                    .flex_row()
                    .justify_between()
                    .text_size(px(10.5))
                    .text_color(p.neutral_500)
                    .child(x_start)
                    .child(x_mid)
                    .child(x_end),
            )
            .child(
                div()
                    .pt(px(12.0))
                    .border_t_1()
                    .border_color(p.card_border)
                    .flex()
                    .flex_row()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(div().text_size(px(11.0)).text_color(p.neutral_500).child(l(locale, "每天平均", "Daily Average")))
                            .child(div().text_size(px(14.0)).font_weight(FontWeight::BOLD).child(format_duration_text(avg_sec, locale))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(div().text_size(px(11.0)).text_color(p.neutral_500).child(l(locale, "有音乐的日子", "Active Days")))
                            .child(div().text_size(px(14.0)).font_weight(FontWeight::BOLD).child(if locale.is_en() {
                                format!("{active_days} / {range} days")
                            } else {
                                format!("{active_days} / {range} 天")
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(div().text_size(px(11.0)).text_color(p.neutral_500).child(l(locale, "连续聆听最长", "Longest Streak")))
                            .child(div().text_size(px(14.0)).font_weight(FontWeight::BOLD).child(if locale.is_en() {
                                format!("{streak} days")
                            } else {
                                format!("{streak} 天")
                            })),
                    ),
            )
            .child(
                div()
                    .on_children_prepainted(|bounds,_,cx|twilight_ui::audit::record("rhythm-toggle-table".into(),bounds,cx)).id("rhythm-toggle-table")
                    .aria_expanded(expanded)
                    .flex().items_center().gap(px(4.))
                    .text_size(px(11.5))
                    .text_color(p.primary)
                    .cursor_pointer()
                    .focusable().tab_stop(true).role(gpui::Role::Button).on_click(cx.listener(|this, _, _, cx| {
                            this.analytics_rhythm_expanded = !this.analytics_rhythm_expanded;
                            cx.notify();
                        }),
                    )
                    .child(if expanded {
                        l(locale, "收起每日明细", "Hide Daily Details")
                    } else {
                        l(locale, "查看每日明细", "Show Daily Details")
                    })
                    .child(disclosure_chevron(fraction, px(10.), p.primary, false)),
            );

        card.children(days_table).child(div().text_size(px(11.)).text_color(p.neutral_500).child(l(
            locale,
            "仅切换本区时长 · UTC 日期，含尚未结束的今天",
            "Applies to this section only · UTC dates, including today",
        )))
        .into_any_element()
    }

    fn render_formats_section(
        &mut self,
        p: &twilight_ui::BohrPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let formats = &self.model.analytics_v2.formats;
        let expanded = self.analytics_formats_expanded;
        let distribution = (expanded && !formats.is_empty()).then(|| {
            let mut tbl = div().flex().flex_col().gap(px(4.0)).pt(px(6.0)).border_t_1().border_color(p.card_border);
            for f in formats {
                tbl = tbl.child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_between()
                        .text_size(px(11.5))
                        .child(div().text_color(p.neutral_700).child(f.label.clone()))
                        .child(div().text_color(p.neutral_500).child(if locale.is_en() {
                            format!("{} tracks · {:.1}%", f.count, f.percent)
                        } else {
                            format!("{} 首 · {:.1}%", f.count, f.percent)
                        })),
                );
            }
            tbl.into_any_element()
        });
        let (fraction, distribution) = inline_disclosure("journal-formats", distribution, self.catalog_motion_ms, 12., window, cx);
        let mut grid = div().grid().grid_cols(2).gap(px(12.0)).w_full();
        for f in formats {
            let ratio = (f.percent as f32 / 100.0).clamp(0.03, 1.0);
            grid = grid.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_between()
                            .text_size(px(12.0))
                            .child(div().font_weight(FontWeight::MEDIUM).text_color(p.neutral_900).child(f.label.clone()))
                            .child(div().text_color(p.neutral_500).child(if locale.is_en() {
                                format!("{} ({:.0}%)", f.count, f.percent)
                            } else {
                                format!("{} 首 ({:.0}%)", f.count, f.percent)
                            })),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(6.0))
                            .rounded_full()
                            .bg(p.subtle_bg)
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(ratio))
                                    .rounded_full()
                                    .bg(p.primary),
                            ),
                    ),
            );
        }

        let mut card = div()
            .on_children_prepainted(|bounds, _, cx| {
                twilight_ui::audit::record("analytics-formats".to_string(), bounds, cx);
            })
            .id("analytics-formats")
            .p(px(if self.analytics_width > 1138. {26.} else {20.}))
            .rounded(px(16.0))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.card_border)
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.primary)
                                    .child("THE SOUND COLLECTION"),
                            )
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.neutral_900)
                                    .child(l(locale, "声音的形状", "Shape of Sound")),
                            ),
                    )
                    .child(
                        div()
                            .id("formats-toggle-table")
                            .aria_expanded(expanded)
                            .flex().items_center().gap(px(4.))
                            .text_size(px(11.5))
                            .text_color(p.primary)
                            .cursor_pointer()
                            .focusable().tab_stop(true).role(gpui::Role::Button).on_click(cx.listener(|this, _, _, cx| {
                                    this.analytics_formats_expanded = !this.analytics_formats_expanded;
                                    cx.notify();
                                }),
                            )
                            .child(if expanded {
                                l(locale, "收起分布", "Hide Distribution")
                            } else {
                                l(locale, "详细分布", "Detailed Breakdown")
                            })
                            .child(disclosure_chevron(fraction, px(10.), p.primary, false)),
                    ),
            )
            .child(grid);

        card = card.children(distribution);

        card.when(formats.is_empty(), |d|d.child(div().text_size(px(11.)).text_color(p.neutral_500).child(l(locale, "还没有可统计的曲目格式", "No track formats recorded yet")))).child(div().text_size(px(11.)).text_color(p.neutral_500).child(l(locale, "按已听曲目快照计数，不代表实际输出音质。", "Counted from played track snapshots; does not reflect output hardware quality."))).into_any_element()
    }

    fn render_rankings_section(
        &mut self,
        p: &twilight_ui::BohrPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let v2 = &self.model.analytics_v2;
        let tab = v2.rankings_tab;
        let sort = v2.rankings_sort;
        let expanded = self.analytics_rankings_expanded;
        let limit = if expanded { 10 } else { 5 };

        let can_play = v2.ranked_tracks.iter().any(|t|t.resolved_track_id.is_some());
        let act_play_all = self.actions.clone();
        let act_tab_t = self.actions.clone();
        let act_tab_a = self.actions.clone();
        let act_sort_sec = self.actions.clone();
        let act_sort_plays = self.actions.clone();

        let mut list = div().flex().flex_col().gap(px(6.0));
        let mut rows = Vec::with_capacity(limit);
        match tab {
            AnalyticsRankingsTab::Tracks => {
                if v2.ranked_tracks.is_empty() {
                    list = list.child(
                        div()
                            .py(px(24.0))
                            .text_size(px(12.5))
                            .text_color(p.neutral_500)
                            .child(l(locale, "暂无曲目排行记录", "No track ranking records")),
                    );
                } else {
                    let leader_val = v2
                        .ranked_tracks
                        .first()
                        .map(|t| {
                            if sort == AnalyticsRankingsSort::Seconds {
                                t.seconds
                            } else {
                                t.plays as f64
                            }
                        })
                        .unwrap_or(0.0);
                    for (idx, tr) in v2.ranked_tracks.iter().take(limit).enumerate() {
                        let resolved_id = tr.resolved_track_id.clone();
                        let stat_key = tr.stat_key.clone();
                        let is_playing = resolved_id
                            .as_deref()
                            .is_some_and(|id| self.model.active_track_id.as_deref() == Some(id));
                        let act_tr = self.actions.clone();
                        let val = if sort == AnalyticsRankingsSort::Seconds {
                            tr.seconds
                        } else {
                            tr.plays as f64
                        };
                        let meter_ratio = if leader_val > 0.0 {
                            (val / leader_val).clamp(0.0, 1.0) as f32
                        } else {
                            0.0
                        };
                        rows.push(
                            div()
                                .id(SharedString::from(format!("rank-track-{idx}")))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .p(px(8.0))
                                .rounded(px(10.0))
                                .when(is_playing, |d| d.bg(p.primary.opacity(0.12)))
                                .when_some(resolved_id, |d, _| {
                                    d.cursor_pointer().hover(|s| s.bg(p.subtle_bg)).focusable().tab_stop(true).role(gpui::Role::Button).on_click(move |_, _, _| {
                                            act_tr.dispatch(&LocalPagesAction::Analytics(
                                                AnalyticsAction::PlayTrack(stat_key.clone()),
                                            ));
                                        },
                                    )
                                })
                                .child(
                                    div()
                                        .w(px(20.0))
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(if idx == 0 { p.primary } else { p.neutral_500 })
                                        .child(format!("{:02}", idx + 1)),
                                )
                                .child(journal_cover(tr.cover_url.clone(), 44., 5.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(if is_playing { p.primary } else { p.neutral_900 })
                                                .text_ellipsis()
                                                .child(tr.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(p.neutral_500)
                                                .text_ellipsis()
                                                .child(tr.artist.clone()),
                                        )
                                        .child(
                                            div()
                                                .w_full()
                                                .h(px(3.0))
                                                .mt(px(2.0))
                                                .rounded_full()
                                                .bg(p.subtle_bg)
                                                .child(
                                                    div()
                                                        .h_full()
                                                        .w(gpui::relative(meter_ratio))
                                                        .rounded_full()
                                                        .bg(p.primary),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .items_end()
                                        .text_size(px(11.0))
                                        .text_color(p.neutral_500)
                                        .child(if sort == AnalyticsRankingsSort::Seconds {
                                            format_duration_text(tr.seconds, locale)
                                        } else if locale.is_en() {
                                            format!("{} plays", tr.plays)
                                        } else {
                                            format!("{} 次", tr.plays)
                                        })
                                        .child(if sort == AnalyticsRankingsSort::Seconds {
                                            if locale.is_en() {
                                                format!("{} plays", tr.plays)
                                            } else {
                                                format!("{} 次播放", tr.plays)
                                            }
                                        } else {
                                            format_duration_text(tr.seconds, locale)
                                        }),
                                ),
                        );
                    }
                }
            }
            AnalyticsRankingsTab::Artists => {
                if v2.ranked_artists.is_empty() {
                    list = list.child(
                        div()
                            .py(px(24.0))
                            .text_size(px(12.5))
                            .text_color(p.neutral_500)
                            .child(l(locale, "暂无艺人排行记录", "No artist ranking records")),
                    );
                } else {
                    let leader_plays = v2
                        .ranked_artists
                        .first()
                        .map(|a| a.plays as f64)
                        .unwrap_or(0.0);
                    for (idx, ar) in v2.ranked_artists.iter().take(limit).enumerate() {
                        let act_ar = self.actions.clone();
                        let target = ar.local_artist_key.clone().map(AnalyticsAction::OpenArtist)
                            .or_else(|| ar.provider_id.clone().map(|id|AnalyticsAction::OpenProviderArtist(id,ar.name.clone())));
                        let meter_ratio = if leader_plays > 0.0 {
                            (ar.plays as f64 / leader_plays).clamp(0.0, 1.0) as f32
                        } else {
                            0.0
                        };
                        rows.push(
                            div()
                                .id(SharedString::from(format!("rank-artist-{idx}")))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .p(px(8.0))
                                .rounded(px(10.0))
                                .when_some(target, |d,target| {
                                    d.cursor_pointer().hover(|s| s.bg(p.subtle_bg)).focusable().tab_stop(true).role(gpui::Role::Button).on_click(move |_, _, _| {
                                            act_ar.dispatch(&LocalPagesAction::Analytics(
                                                target.clone(),
                                            ));
                                        },
                                    )
                                })
                                .child(
                                    div()
                                        .w(px(20.0))
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(if idx == 0 { p.primary } else { p.neutral_500 })
                                        .child(format!("{:02}", idx + 1)),
                                )
                                .child(journal_cover(ar.cover_url.clone(), 44., 22.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.neutral_900)
                                                .text_ellipsis()
                                                .child(ar.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(p.neutral_500)
                                                .child(if locale.is_en() {
                                                    format!("{} tracks", ar.track_count)
                                                } else {
                                                    format!("{} 首曲目", ar.track_count)
                                                }),
                                        )
                                        .child(
                                            div()
                                                .w_full()
                                                .h(px(3.0))
                                                .mt(px(2.0))
                                                .rounded_full()
                                                .bg(p.subtle_bg)
                                                .child(
                                                    div()
                                                        .h_full()
                                                        .w(gpui::relative(meter_ratio))
                                                        .rounded_full()
                                                        .bg(p.primary),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .items_end()
                                        .text_size(px(11.0))
                                        .text_color(p.neutral_500)
                                        .child(if locale.is_en() {
                                            format!("{} plays", ar.plays)
                                        } else {
                                            format!("{} 次", ar.plays)
                                        })
                                        .child(format_duration_text(ar.seconds, locale)),
                                ),
                        );
                    }
                }
            }
        }

        let item_count = match tab {
            AnalyticsRankingsTab::Tracks => v2.ranked_tracks.len(),
            AnalyticsRankingsTab::Artists => v2.ranked_artists.len(),
        };
        let more = (rows.len() > 5).then(|| {
            div().flex().flex_col().gap(px(6.)).children(rows.split_off(5)).into_any_element()
        });
        let (fraction, more) = inline_disclosure("journal-top-ten", more, self.catalog_motion_ms, 6., window, cx);
        list = list.children(rows).children(more);

        div()
            .p(px(if self.analytics_width > 1138. {26.} else {20.}))
            .rounded(px(16.0))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.card_border)
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.neutral_500)
                                    .child("02 / ON REPEAT"),
                            )
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.neutral_900)
                                    .child(l(locale, "反复回响", "On Repeat")),
                            ),
                    )
                    .when(tab == AnalyticsRankingsTab::Tracks, |d| {
                        d.child(
                            div()
                                .on_children_prepainted(|bounds, _, cx| {
                                    twilight_ui::audit::record(
                                        "analytics-rank-play-all".to_string(),
                                        bounds,
                                        cx,
                                    );
                                })
                                .id("rankings-play-all")
                                .size(px(34.)).flex().items_center().justify_center()
                                .rounded_full()
                                .bg(p.neutral_900)
                                .border_1()
                                .border_color(p.card_border)
                                .text_size(px(11.5))
                                .text_color(p.neutral_900)
                                .when(!can_play, |d|d.opacity(0.4))
                                .when(can_play,|d| d.cursor_pointer().focusable().tab_stop(true).role(gpui::Role::Button).on_click(move |_, _, _| {
                                    act_play_all.dispatch(&LocalPagesAction::Analytics(
                                        AnalyticsAction::PlayRanking,
                                    ));
                                }))
                                .child(ThemeIcon::new(ThemeIconSlot::PlaybackPlay).size(px(12.)).color(p.card_bg)),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(4.0))
                            .p(px(3.0))
                            .rounded(px(8.0))
                            .bg(p.subtle_bg)
                            .child(
                                div()
                                    .on_children_prepainted(|bounds, _, cx| {
                                        twilight_ui::audit::record(
                                            "analytics-rank-tracks".to_string(),
                                            bounds,
                                            cx,
                                        );
                                    })
                                    .id("rankings-tab-tracks")
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(px(6.0))
                                    .when(tab == AnalyticsRankingsTab::Tracks, |d| d.bg(p.card_bg))
                                    .text_size(px(11.5))
                                    .font_weight(if tab == AnalyticsRankingsTab::Tracks { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                    .text_color(if tab == AnalyticsRankingsTab::Tracks { p.neutral_900 } else { p.neutral_500 })
                                    .cursor_pointer()
                                    .focusable().tab_stop(true).role(gpui::Role::Button).on_click(move |_, _, _| {
                                        act_tab_t.dispatch(&LocalPagesAction::Analytics(
                                            AnalyticsAction::SetRankingsTab(AnalyticsRankingsTab::Tracks),
                                        ));
                                    })
                                    .child(l(locale, "歌曲", "Tracks")),
                            )
                            .child(
                                div()
                                    .on_children_prepainted(|bounds, _, cx| {
                                        twilight_ui::audit::record(
                                            "analytics-rank-artists".to_string(),
                                            bounds,
                                            cx,
                                        );
                                    })
                                    .id("rankings-tab-artists")
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(px(6.0))
                                    .when(tab == AnalyticsRankingsTab::Artists, |d| d.bg(p.card_bg))
                                    .text_size(px(11.5))
                                    .font_weight(if tab == AnalyticsRankingsTab::Artists { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                    .text_color(if tab == AnalyticsRankingsTab::Artists { p.neutral_900 } else { p.neutral_500 })
                                    .cursor_pointer()
                                    .focusable().tab_stop(true).role(gpui::Role::Button).on_click(move |_, _, _| {
                                        act_tab_a.dispatch(&LocalPagesAction::Analytics(
                                            AnalyticsAction::SetRankingsTab(AnalyticsRankingsTab::Artists),
                                        ));
                                    })
                                    .child(l(locale, "艺人", "Artists")),
                            ),
                    )
                    .when(tab == AnalyticsRankingsTab::Tracks, |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(px(6.0))
                                .text_size(px(11.0))
                                .child(
                                    div()
                                        .on_children_prepainted(|bounds, _, cx| {
                                            twilight_ui::audit::record(
                                                "analytics-rank-sort-seconds".to_string(),
                                                bounds,
                                                cx,
                                            );
                                        })
                                        .id("rankings-sort-sec")
                                        .cursor_pointer()
                                        .text_color(if sort == AnalyticsRankingsSort::Seconds { p.primary } else { p.neutral_500 })
                                        .focusable().tab_stop(true).role(gpui::Role::Button).on_click(move |_, _, _| {
                                            act_sort_sec.dispatch(&LocalPagesAction::Analytics(
                                                AnalyticsAction::SetRankingsSort(AnalyticsRankingsSort::Seconds),
                                            ));
                                        })
                                        .child(l(locale, "按时长", "By Time")),
                                )
                                .child(div().text_color(p.neutral_500).child("·"))
                                .child(
                                    div()
                                        .on_children_prepainted(|bounds, _, cx| {
                                            twilight_ui::audit::record(
                                                "analytics-rank-sort-plays".to_string(),
                                                bounds,
                                                cx,
                                            );
                                        })
                                        .id("rankings-sort-plays")
                                        .cursor_pointer()
                                        .text_color(if sort == AnalyticsRankingsSort::Plays { p.primary } else { p.neutral_500 })
                                        .focusable().tab_stop(true).role(gpui::Role::Button).on_click(move |_, _, _| {
                                            act_sort_plays.dispatch(&LocalPagesAction::Analytics(
                                                AnalyticsAction::SetRankingsSort(AnalyticsRankingsSort::Plays),
                                            ));
                                        })
                                        .child(l(locale, "按次数", "By Plays")),
                                ),
                        )
                    }),
            )
            .child(list)
            .when(item_count > 5, |d| {
                d.child(
                    div()
                        .id("rankings-expand")
                        .aria_expanded(expanded)
                        .flex().items_center().gap(px(4.))
                        .text_size(px(11.5))
                        .text_color(p.primary)
                        .cursor_pointer()
                        .focusable().tab_stop(true).role(gpui::Role::Button).on_click(cx.listener(|this, _, _, cx| {
                                this.analytics_rankings_expanded = !this.analytics_rankings_expanded;
                                cx.notify();
                            }),
                        )
                        .child(if expanded {
                            l(locale, "收起 Top 10", "Collapse Top 10")
                        } else {
                            l(locale, "展开 Top 10", "Expand Top 10")
                        })
                        .child(disclosure_chevron(fraction, px(10.), p.primary, false)),
                )
            })
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(p.neutral_500)
                    .child(l(
                        locale,
                        "∞  累计历史榜单，不随上方周期切换变化",
                        "∞  All-time rankings; unaffected by the period toggle above",
                    )),
            )
            .into_any_element()
    }

    fn render_footprint_section(
        &mut self,
        p: &twilight_ui::BohrPalette,
        today_key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let v2 = &self.model.analytics_v2;
        let by_day: HashMap<&str, &ListeningDayTotal> = v2
            .footprint_days
            .iter()
            .map(|d| (d.day_key.as_str(), d))
            .collect();

        let now_naive = chrono::Utc::now().date_naive();
        let fallback_epoch = now_naive
            .signed_duration_since(NaiveDate::from_ymd_opt(1970, 1, 1).unwrap())
            .num_days();
        let anchor_epoch = epoch_days_from_day_key(today_key).unwrap_or(fallback_epoch);
        let start_epoch = anchor_epoch - 364;
        let start_day_str = utc_day_key_from_epoch_ms(start_epoch * 86_400 * 1000);
        let start_naive = NaiveDate::parse_from_str(&start_day_str, "%Y-%m-%d")
            .unwrap_or_else(|_| now_naive - chrono::Duration::days(364));
        let leading = start_naive.weekday().num_days_from_monday() as i64;
        let total_cells = leading + 365;
        let weeks = ((total_cells + 6) / 7) as usize;
        let max_sec = v2
            .footprint_best_day
            .as_ref()
            .map(|d| d.seconds)
            .unwrap_or(0.0)
            .max(1.0);

        // Build week columns (each 7 days Mon..Sun)
        let mut month_labels = Vec::new();
        let mut prev_month = String::new();
        let mut grid_cols = div().flex().flex_row().gap(px(3.0));

        for w_idx in 0..weeks {
            let mut col = div().flex().flex_col().gap(px(3.0));
            for dow in 0..7i64 {
                let idx = (w_idx as i64) * 7 + dow;
                let in_range = idx >= leading && idx < leading + 365;
                let cell_epoch = start_epoch + (idx - leading);
                let day_key = utc_day_key_from_epoch_ms(cell_epoch * 86_400 * 1000);
                if in_range {
                    let ym = &day_key[0..7];
                    if ym != prev_month {
                        let m_num = day_key[5..7].parse::<u32>().unwrap_or(1);
                        month_labels.push((
                            w_idx,
                            if locale.is_en() {
                                const MONTHS: [&str; 12] = [
                                    "Jan", "Feb", "Mar", "Apr", "May", "Jun",
                                    "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
                                ];
                                MONTHS[(m_num.saturating_sub(1) as usize) % 12].to_string()
                            } else {
                                format!("{m_num}月")
                            },
                        ));
                        prev_month = ym.to_string();
                    }
                }
                let sec = if in_range {
                    by_day.get(day_key.as_str()).map(|d| d.seconds).unwrap_or(0.0)
                } else {
                    0.0
                };
                let level = if !in_range || sec <= 0.0 {
                    0u8
                } else {
                    (((sec / max_sec) * 4.0).ceil() as u8).clamp(1, 4)
                };
                let bg = match level {
                    0 => p.subtle_bg,
                    1 => p.primary.opacity(0.24),
                    2 => p.primary.opacity(0.46),
                    3 => p.primary.opacity(0.74),
                    _ => p.primary,
                };
                let is_today = in_range && day_key == today_key;
                let selected = self.analytics_selected_day.as_deref().unwrap_or(today_key);
                let selected = in_range && selected == day_key;
                let dk_click = day_key.clone();
                let dk_hover = day_key.clone();
                col = col.child(
                    div()
                        .id(SharedString::from(format!("fp-cell-{w_idx}-{dow}")))
                        .size(px(11.0))
                        .rounded(px(2.5))
                        .bg(if in_range { bg } else { p.subtle_bg.opacity(0.35) })
                        .when(is_today, |d| d.border_1().border_color(p.neutral_900))
                        .when(selected, |d| d.border_2().border_color(p.primary))
                        .when(in_range, |d| {
                            d.cursor_pointer().on_click(cx.listener(move |this,_,_,cx| {this.analytics_selected_day=Some(dk_click.clone());this.analytics_hover_footprint_key=None;cx.notify();})).on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                                if *hovered {
                                    this.analytics_hover_footprint_key = Some(dk_hover.clone());
                                    cx.notify();
                                } else if this.analytics_hover_footprint_key.as_deref()
                                    == Some(dk_hover.as_str())
                                {
                                    this.analytics_hover_footprint_key = None;
                                    cx.notify();
                                }
                            }))
                        }),
                );
            }
            grid_cols = grid_cols.child(col);
        }

        let mut month_row = div()
            .relative()
            .h(px(16.0))
            .w(px((weeks as f32) * 14.0));
        for (i, (w_idx, label)) in month_labels.iter().enumerate() {
            let next_ok = month_labels
                .get(i + 1)
                .is_none_or(|(next_w, _)| *next_w >= w_idx + 3);
            if next_ok && *w_idx + 1 < weeks {
                month_row = month_row.child(
                    div()
                        .absolute()
                        .left(px((*w_idx as f32) * 14.0))
                        .top(px(0.0))
                        .text_size(px(10.0))
                        .text_color(p.neutral_500)
                        .child(label.clone()),
                );
            }
        }

        let inspected = self.analytics_hover_footprint_key.as_deref().or(self.analytics_selected_day.as_deref()).filter(|k| *k >= start_day_str.as_str() && *k <= today_key).unwrap_or(today_key);
        let seconds = by_day.get(inspected).map_or(0., |d|d.seconds);
        let readout = format!(
            "{}{}  {}",
            format_day_cn(inspected, locale),
            if inspected == today_key {
                l(locale, " · 今天", " · Today")
            } else {
                ""
            },
            if seconds > 0. {
                let dur = format_duration_text(seconds, locale);
                if locale.is_en() {
                    format!("Logged {dur}")
                } else {
                    format!("已记录 {dur}")
                }
            } else {
                l(locale, "暂无聆听记录", "No listening records").into()
            }
        );

        let best_label = v2
            .footprint_best_day
            .as_ref()
            .map(|d| format!("{} ({})", format_day_cn(&d.day_key, locale), format_duration_text(d.seconds, locale)))
            .unwrap_or_else(|| l(locale, "暂无", "None").to_string());

        let expanded = self.analytics_footprint_expanded;
        let daily_rows: Vec<&ListeningDayTotal> = v2
            .footprint_days
            .iter()
            .rev()
            .collect();
        let page_size = 31usize;
        let total_pages = daily_rows.len().div_ceil(page_size).max(1);
        let page = self.analytics_footprint_page.min(total_pages - 1);

        let card = div()
            .on_children_prepainted(|bounds, _, cx| {
                twilight_ui::audit::record("analytics-footprint".to_string(), bounds, cx);
            })
            .id("analytics-footprint")
            .p(px(if self.analytics_width > 1138. {26.} else {20.}))
            .rounded(px(16.0))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.card_border)
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.primary)
                                    .child("03 / DAYS WITH MUSIC"),
                            )
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.neutral_900)
                                    .child(l(locale, "日子里，有音乐", "Days with Music")),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.neutral_500)
                            .child(if locale.is_en() {
                                format!("{} / 365 days active", v2.footprint_active_days)
                            } else {
                                format!("{} / 365 天留下足迹", v2.footprint_active_days)
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(22.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .w(px(16.0))
                                            .mt(px(20.0))
                                            .h(px(95.0))
                                            .flex()
                                            .flex_col()
                                            .justify_between()
                                            .text_size(px(9.5))
                                            .text_color(p.neutral_500)
                                            .child(l(locale, "一", "M"))
                                            .child(l(locale, "三", "W"))
                                            .child(l(locale, "五", "F"))
                                            .child(l(locale, "日", "S")),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .on_children_prepainted(|bounds,_,cx|twilight_ui::audit::record("analytics-calendar".into(),bounds,cx)).id("analytics-calendar").overflow_x_scroll().focusable().tab_stop(true)
                                            .on_key_down(cx.listener(move |v,e:&gpui::KeyDownEvent,_,cx| {
                                                let i=v.analytics_selected_day.as_deref().and_then(epoch_days_from_day_key).map_or(364,|d|(d-start_epoch).clamp(0,364) as usize);
                                                if let Some(n)=navigate_day(i,365,&e.keystroke.key,true) {
                                                    v.analytics_selected_day=Some(utc_day_key_from_epoch_ms((start_epoch+n as i64)*86_400_000));v.analytics_hover_footprint_key=None;cx.stop_propagation();cx.notify();
                                                } else if e.keystroke.key=="escape" {v.analytics_hover_footprint_key=None;cx.notify();}
                                            }))
                                            .flex()
                                            .flex_col()
                                            .gap(px(4.0))
                                            .child(month_row)
                                            .child(grid_cols),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .text_size(px(11.0))
                                    .text_color(p.neutral_500)
                                    .child(
                                        readout,
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(4.0))
                                            .child(l(locale, "少", "Less"))
                                            .child(div().size(px(9.0)).rounded(px(2.0)).bg(p.subtle_bg))
                                            .child(div().size(px(9.0)).rounded(px(2.0)).bg(p.primary.opacity(0.24)))
                                            .child(div().size(px(9.0)).rounded(px(2.0)).bg(p.primary.opacity(0.46)))
                                            .child(div().size(px(9.0)).rounded(px(2.0)).bg(p.primary.opacity(0.74)))
                                            .child(div().size(px(9.0)).rounded(px(2.0)).bg(p.primary))
                                            .child(l(locale, "多", "More")),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .w(px(210.0))
                            .flex_shrink_0()
                            .p(px(14.0))
                            .rounded(px(12.0))
                            .bg(p.subtle_bg)
                            .border_1()
                            .border_color(p.card_border)
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(div().text_size(px(11.0)).text_color(p.neutral_500).child(l(locale, "最长连续", "Longest Streak")))
                                    .child(
                                        div()
                                            .text_size(px(16.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(p.neutral_900)
                                            .child(if locale.is_en() {
                                                format!("{} days", v2.footprint_longest_streak)
                                            } else {
                                                format!("{} 天", v2.footprint_longest_streak)
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(div().text_size(px(11.0)).text_color(p.neutral_500).child(l(locale, "最投入的一天", "Most Dedicated Day")))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.neutral_900)
                                            .child(best_label),
                                    ),
                            ),
                    ),
            )
            .child(div().text_size(px(11.)).text_color(p.neutral_500).child(format!("{start_day_str} — {today_key} · UTC")))
            .child(
                div()
                    .on_children_prepainted(|bounds,_,cx|twilight_ui::audit::record("footprint-toggle-table".into(),bounds,cx)).id("footprint-toggle-table")
                    .aria_expanded(expanded)
                    .text_size(px(11.5))
                    .text_color(p.primary)
                    .cursor_pointer()
                    .focusable().tab_stop(true).role(gpui::Role::Button).on_click(cx.listener(|this, _, _, cx| {
                            this.analytics_footprint_expanded = !this.analytics_footprint_expanded;
                            cx.notify();
                        }),
                    )
                    .child(if expanded {
                        l(locale, "收起数据", "Hide Data")
                    } else {
                        l(locale, "查看每日数据", "View Daily Data")
                    }),
            );

        let details = expanded.then(|| {
            let mut details = div().flex().flex_col().gap(px(14.));
            let mut tbl = div().on_children_prepainted(move |b,_,cx|twilight_ui::audit::record(format!("journal-calendar-page-{}",page+1),b,cx)).id("footprint-days").max_h(px(280.)).overflow_y_scroll().flex().flex_col().gap(px(4.0)).pt(px(6.0)).border_t_1().border_color(p.card_border);
            for d in daily_rows.iter().skip(page * page_size).take(page_size) {
                tbl = tbl.child(
                    div().min_h(px(28.)).flex_shrink_0()
                        .flex()
                        .flex_row()
                        .justify_between()
                        .py(px(3.0))
                        .text_size(px(11.5))
                        .child(div().text_color(p.neutral_700).child(d.day_key.clone()))
                        .child(div().text_color(p.neutral_500).child(format_duration_text(d.seconds, locale))),
                );
            }
            if total_pages > 1 {
                details = details.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_end()
                        .gap(px(10.0))
                        .pt(px(6.0))
                        .child(
                            div()
                                .id("fp-prev")
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(p.primary)
                                .focusable().tab_stop(true).role(gpui::Role::Button).on_click(cx.listener(|this, _, _, cx| {
                                        this.analytics_footprint_page = this.analytics_footprint_page.saturating_sub(1);
                                        cx.notify();
                                    }),
                                )
                                .child(l(locale, "上一页", "Previous")),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(p.neutral_500)
                                .child(format!("{} / {}", page + 1, total_pages)),
                        )
                        .child(
                            div()
                                .on_children_prepainted(|bounds,_,cx|twilight_ui::audit::record("fp-next".into(),bounds,cx)).id("fp-next")
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(p.primary)
                                .focusable().tab_stop(true).role(gpui::Role::Button).on_click(cx.listener(move |this, _, _, cx| {
                                        if this.analytics_footprint_page + 1 < total_pages {
                                            this.analytics_footprint_page += 1;
                                            cx.notify();
                                        }
                                    }),
                                )
                                .child(l(locale, "下一页", "Next")),
                        ),
                );
            }
            details.child(tbl).into_any_element()
        });
        let (_, details) = inline_disclosure("journal-footprint", details, self.catalog_motion_ms, 14., window, cx);
        card.children(details).into_any_element()
    }
}
#[cfg(test)]
mod journal_tests {
    use super::{navigate_day,rhythm_ceiling};
    #[test]
    fn journal_axis_uses_full_pairs_of_source_steps() {
        for (peak, ceiling) in [(0.,120.),(60.,120.),(300.,360.),(301.,600.),(1800.,1800.),(1801.,3600.),(7200.,7200.),(7201.,14400.)] {
            assert_eq!(rhythm_ceiling(peak),ceiling);
        }
    }
    #[test]
    fn journal_keyboard_inspects_days_and_weeks_within_the_visible_utc_interval() {
        assert_eq!(navigate_day(29,30,"home",false),Some(0));
        assert_eq!(navigate_day(1,30,"up",false),Some(2));
        assert_eq!(navigate_day(0,30,"down",false),Some(0));
        assert_eq!(navigate_day(364,365,"left",true),Some(357));
        assert_eq!(navigate_day(357,365,"down",true),Some(358));
        assert_eq!(navigate_day(360,365,"right",true),Some(364));
        assert_eq!(navigate_day(1,365,"end",true),Some(364));
    }
}
