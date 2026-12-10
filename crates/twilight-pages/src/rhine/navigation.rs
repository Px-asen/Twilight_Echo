use super::{
    view::{Palette, UiAction},
    *,
};
use crate::home_text::TrackedText;
use gpui::{prelude::*, *};
use twilight_gpu_fx::rhine::ArrayMode;

fn row_step(count: usize, row: i32, step: i32, realistic: bool) -> i32 {
    if count < 2 {
        0
    } else if realistic {
        (row + step).clamp(12, 11 + count as i32) - row
    } else {
        step
    }
}

impl RhineView {
    pub(super) fn row_navigation_step(&self, step: i32) -> i32 {
        let cell = if self.mode == ReadingMode::Album {
            self.detail_switch.pending.unwrap_or(self.scene.selected)
        } else {
            self.scene.selected
        };
        let Some(column) = self
            .scene
            .columns
            .get(cell.lane.rem_euclid(self.scene.columns.len().max(1) as i32) as usize)
        else {
            return 0;
        };
        row_step(
            column.albums.len(),
            cell.row,
            step,
            self.scene.array == ArrayMode::Realistic,
        )
    }
    pub(super) fn shelf_navigation(
        &mut self,
        w: f32,
        _h: f32,
        _s: f32,
        portrait: bool,
        dt: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::from_tone(self.preferences.theme);
        let Some(column) = self.scene.columns.get(
            self.scene
                .selected
                .lane
                .rem_euclid(self.scene.columns.len().max(1) as i32) as usize,
        ) else {
            return div().into_any_element();
        };
        let name = column.name.clone();
        let count = column.albums.len();
        let group = format!("{}\0{}", column.id, column.albums.join("\0"));
        let row = (self.scene.selected.row - 12).rem_euclid(count.max(1) as i32) as usize;
        let small = w <= 700.;
        let compact = w <= 1100.;
        let large = w >= 1700.;
        let number_size = if small {
            34.
        } else if compact {
            42.
        } else if large {
            65.
        } else {
            50.
        };
        // The source eyebrow is inline in a 16px line box. Preserve that
        // baseline space instead of shrinking it to the small label's ink.
        let eyebrow_box = if small {
            22.
        } else if large {
            23.09375
        } else {
            22.296875
        };
        let nav_height = eyebrow_box + 6. + number_size;
        let edge = if portrait || small {
            20.
        } else if w <= 1100. {
            25.
        } else if w >= 1700. {
            48.
        } else {
            33.
        };
        let bottom = 13.
            + if small {
                40.
            } else if w <= 1100. {
                32.
            } else if w >= 1700. {
                59.
            } else {
                35.
            };
        for (slot, handle) in self.ruler_focus.iter().enumerate() {
            self.ruler.focus(slot, handle.is_focused(window));
        }
        let frame = self.ruler.frame(
            &group,
            count,
            self.scene.selected.row - 12,
            self.preferences.array_mode == ArrayMode::Filled,
            small,
            dt * self.preferences.motion_speed,
            self.preferences.reduced,
        );
        let mut marks = div()
            .id("rhine-ruler")
            .relative()
            .w(px(frame.width))
            .h(px(frame.full_height))
            .overflow_hidden();
        for mark in frame.marks {
            let slot = mark.pool_slot;
            let color = if mark.highlighted && !mark.active {
                p.accent
            } else {
                p.ink
            };
            marks = marks.child(
                self.button(
                    format!("rhine-ruler-{}", mark.album_row),
                    "",
                    UiAction::Navigate(0, mark.step),
                    cx,
                )
                .track_focus(&self.ruler_focus[slot])
                .absolute()
                .left(px(mark.x - frame.gap * 0.5))
                .top_0()
                .w(px(frame.tick_width + frame.gap))
                .h(px(frame.full_height))
                .p_0()
                .rounded_none()
                .opacity(mark.presence)
                .on_hover(cx.listener(move |v, hovered, _, cx| {
                    v.ruler.hover(slot, *hovered);
                    cx.notify();
                }))
                .child(
                    div()
                        .absolute()
                        .left(px(frame.gap * 0.5))
                        .top(px((frame.full_height - mark.height) * 0.5))
                        .w(px(frame.tick_width))
                        .h(px(mark.height))
                        .bg(color.opacity(mark.opacity)),
                ),
            );
        }
        let enabled = self.ready && !self.preferences.reduced && !self.opening.active();
        let speed = self.preferences.motion_speed;
        let style = |size, line, tracking, weight, ink, tabular| super::rolling::Style {
            size,
            line,
            tracking,
            weight,
            ink,
            tabular,
        };
        let current = self.rolling.label(
            "rhine-selection-number",
            format!("{:02}", row + 1),
            style(number_size, number_size, -3., 300., p.ink, false),
            None,
            true,
            self.rolling.row_direction,
            enabled,
            speed,
            window,
        );
        let total = self.rolling.label(
            "rhine-selection-total",
            format!("{count:02}"),
            style(
                if small { 9. } else { 12. },
                if small { 12. } else { 16. },
                1.,
                300.,
                p.muted,
                true,
            ),
            None,
            true,
            self.rolling.lane_direction,
            enabled,
            speed,
            window,
        );
        let lane = self
            .scene
            .selected
            .lane
            .rem_euclid(self.scene.columns.len() as i32)
            + 1;
        let genre_style = style(
            if small { 6. } else { 8. },
            if small { 8. } else { 10. },
            1.3,
            400.,
            p.muted,
            false,
        );
        let genre_index = self.rolling.label(
            "rhine-genre-index",
            format!("{lane:02}"),
            genre_style,
            None,
            true,
            self.rolling.lane_direction,
            enabled,
            speed,
            window,
        );
        let genre_total = self.rolling.label(
            "rhine-genre-total",
            format!("{:02}", self.scene.columns.len()),
            super::rolling::Style {
                tabular: true,
                ..genre_style
            },
            None,
            true,
            0,
            enabled,
            speed,
            window,
        );
        let genre_name = self.rolling.label(
            "rhine-genre-name",
            name.clone(),
            style(
                if small { 11. } else { 14. },
                if small { 14. } else { 19. },
                1.,
                400.,
                p.ink,
                false,
            ),
            None,
            false,
            1,
            enabled,
            speed,
            window,
        );
        let counter = div()
            .w(px(if small {
                74.
            } else if compact {
                145.
            } else {
                210.
            }))
            .flex_shrink_0()
            .child(
                div()
                    .h(px(eyebrow_box))
                    .flex()
                    .items_end()
                    .font_family("Twilight Rhine Regular")
                    .text_size(px(if small {
                        6.
                    } else if large {
                        11.
                    } else {
                        9.
                    }))
                    .line_height(px(if small {
                        10.2
                    } else if large {
                        18.7
                    } else {
                        15.3
                    }))
                    .child(
                        TrackedText::new("rhine-counter-eyebrow", "ALBUM / SELECT")
                            .tracking(px(if small { 1. } else { 1.5 })),
                    ),
            )
            .child(
                div()
                    .mt(px(6.))
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .child(current)
                    .child(
                        div()
                            .mt(px((((number_size + (number_size * 1.044).round()
                                - (number_size * 0.282).round())
                                * 0.5)
                                - if small { 9. } else { 13. })
                            .floor()))
                            .font_family("Twilight Rhine Light")
                            .font_weight(FontWeight::LIGHT)
                            .text_size(px(if small { 9. } else { 12. }))
                            .line_height(px(if small { 12. } else { 16. }))
                            .text_color(p.muted)
                            .flex()
                            .child(TrackedText::new("rhine-counter-separator", "/\u{a0}"))
                            .child(div().ml(px(if small { 0. } else { 8. })).child(total)),
                    ),
            );
        let albums = div()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(if small { 14. } else { 21. }))
            .child(
                self.button("rhine-prev", "↑", UiAction::Navigate(0, -1), cx)
                    .p_0()
                    .text_size(px(if small { 21. } else { 25. })),
            )
            .child(marks)
            .child(
                self.button("rhine-next", "↓", UiAction::Navigate(0, 1), cx)
                    .p_0()
                    .text_size(px(if small { 21. } else { 25. })),
            );
        let (code, label) = match self.preferences.sort_mode {
            SortMode::Genre => ("GENRE", "流派"),
            SortMode::Artist => ("ARTIST", "歌手"),
            SortMode::Album => ("ALBUMS", "分组"),
        };
        let columns = div()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(if small {
                10.
            } else if compact {
                15.
            } else {
                28.
            }))
            .child(
                self.button("rhine-prev-column", "←", UiAction::Navigate(-1, 0), cx)
                    .p_0()
                    .text_size(px(if small { 20. } else { 25. })),
            )
            .child(
                div()
                    .min_w(px(if small { 64. } else { 118. }))
                    // Inline buttons in the original inherit a 16px parent
                    // strut. Its leading produces these 35/37px group boxes.
                    .h(px(if small { 35. } else { 37. }))
                    .text_center()
                    .child(
                        div()
                            .flex()
                            .justify_center()
                            .items_center()
                            .h(px(if small { 8. } else { 10. }))
                            .font_family("Twilight Rhine Regular")
                            .text_size(px(if small { 6. } else { 8. }))
                            .line_height(px(if small { 8. } else { 10. }))
                            .text_color(p.muted)
                            .child(
                                TrackedText::new("rhine-genre-code", format!("{code}\u{a0}"))
                                    .tracking(px(1.3)),
                            )
                            .child(genre_index)
                            .child(
                                TrackedText::new("rhine-genre-separator", "\u{a0}/\u{a0}")
                                    .tracking(px(1.3)),
                            )
                            .child(genre_total),
                    )
                    .child(
                        self.button("rhine-columns", "", UiAction::Overview, cx)
                            .aria_label(name)
                            .child(genre_name)
                            .p_0()
                            .w_full()
                            .flex()
                            .justify_center()
                            .h(px(if small { 14. } else { 19. }))
                            .mt(px(if small { 11. } else { 7. }))
                            .text_size(px(if small { 11. } else { 14. })),
                    ),
            )
            .child(
                self.button("rhine-next-column", "→", UiAction::Navigate(1, 0), cx)
                    .p_0()
                    .text_size(px(if small { 20. } else { 25. })),
            );
        let mut nav = div()
            .absolute()
            .left(px(edge))
            .right(px(edge))
            .bottom(px(bottom))
            .h(px(nav_height))
            .flex()
            .items_center()
            .gap(px(if small {
                12.
            } else if compact {
                20.
            } else {
                40.
            }))
            .child(counter);
        if portrait {
            nav = nav
                .child(div().flex_1().flex().justify_center().child(albums))
                .child(div().flex_1().child(columns));
        } else {
            // Original grid retains counter/ruler tracks, with column controls
            // independently centered under the right-hand album callout.
            nav = nav
                .child(div().flex_1().flex().justify_center().child(albums))
                .child(
                    div()
                        .flex_grow(if compact { 1. } else { 1.1 })
                        .flex_basis(relative(0.))
                        .relative(),
                );
            nav = nav.child(
                div()
                    .absolute()
                    .left(px(w * 0.68633333 - edge))
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(columns),
            );
        }
        div()
            .absolute()
            .inset_0()
            .child(nav)
            .when(!small, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(px(edge))
                        .right(px(edge))
                        .bottom(px(13.))
                        .text_center()
                        .text_size(px(if w <= 1100. { 7. } else { 8. }))
                        .text_color(p.muted)
                        .child(format!(
                            "← → {label}    ／    ↑ ↓ 或滚轮切专辑    ／    ENTER 打开专辑"
                        )),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::row_step;
    #[test]
    fn vertical_navigation_preserves_single_album_and_realistic_boundaries() {
        assert_eq!(row_step(0, 12, 1, false), 0);
        assert_eq!(row_step(1, 17, -3, false), 0);
        assert_eq!(row_step(1, 12, 1, true), 0);
        assert_eq!(row_step(2, 17, 3, false), 3);
        assert_eq!(row_step(2, 12, -1, true), 0);
        assert_eq!(row_step(2, 13, 1, true), 0);
        assert_eq!(row_step(2, 12, 3, true), 1);
        assert_eq!(row_step(2, 13, -3, true), -1);
    }
}
