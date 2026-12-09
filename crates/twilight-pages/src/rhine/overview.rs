//! Projected overview cards preserve the original physical anchors. Only the
//! card lifetime animates; collision forecasts never move a label away from CD.
use super::{
    view::{Palette, UiAction},
    *,
};
use gpui::{prelude::*, *};
use twilight_gpu_fx::rhine::{ArchiveFrame, ArchiveOverviewColumn};

#[derive(Clone, Copy)]
struct Rect {
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
}
fn metrics(width: f32) -> (f32, f32) {
    if width < 600. {
        (104., 42.)
    } else {
        (144., 46.)
    }
}
fn rects(c: &ArchiveOverviewColumn, width: f32) -> [Rect; 2] {
    let (w, h) = metrics(width);
    [
        Rect {
            left: c.x - w / 2.,
            right: c.x + w / 2. + 32.,
            top: c.y - h,
            bottom: c.y,
        },
        Rect {
            left: c.x,
            right: c.x + 1.,
            top: c.y,
            bottom: c.y + 18.,
        },
    ]
}
fn rect_clearance(a: Rect, b: Rect) -> f32 {
    (b.left - a.right)
        .max(a.left - b.right)
        .max(b.top - a.bottom)
        .max(a.top - b.bottom)
}
fn separation(a: &ArchiveOverviewColumn, b: &ArchiveOverviewColumn, width: f32) -> f32 {
    rects(a, width)
        .into_iter()
        .flat_map(|a| rects(b, width).map(|b| rect_clearance(a, b)))
        .fold(f32::INFINITY, f32::min)
}
fn edge(w: f32, portrait: bool) -> f32 {
    if portrait || w <= 700. {
        20.
    } else if w <= 1100. {
        25.
    } else if w >= 1700. {
        48.
    } else {
        33.
    }
}
fn view_top(w: f32, portrait: bool) -> f32 {
    if portrait {
        114.
    } else if w <= 700. {
        75.
    } else if w <= 1100. {
        79.
    } else if w >= 1700. {
        121.
    } else {
        95.
    }
}
fn controls_bottom(h: f32) -> f32 {
    13. + if h <= 650. { 40. } else { 56. }
}
fn boundary(c: &ArchiveOverviewColumn, w: f32, h: f32, portrait: bool) -> f32 {
    if !c.x.is_finite() || !c.y.is_finite() {
        return f32::NEG_INFINITY;
    }
    let (width, height) = metrics(w);
    let e = edge(w, portrait);
    let top = e + if portrait { 78. } else { 47. } + 16.;
    let mut distance = (c.x - width / 2. - 12.)
        .min(w - 12. - c.x - width / 2. - 32.)
        .min(c.y - height - top)
        .min(h - controls_bottom(h) - 32. - 24. - c.y - 18.);
    if h > 380. {
        let obstacle = Rect {
            left: e,
            right: (e + 300.).min(w - e),
            top: view_top(w, portrait) + 24.,
            bottom: view_top(w, portrait) + if h <= 650. { 62. } else { 91. },
        };
        for r in rects(c, w) {
            distance = distance.min(rect_clearance(r, obstacle) - 16.);
        }
    }
    distance
}
#[derive(Clone)]
struct Card {
    column: ArchiveOverviewColumn,
    shown: bool,
    age: f32,
    alpha: f32,
    expansion: f32,
}
#[derive(Default)]
pub(super) struct OverviewState {
    cards: Vec<Card>,
    previous: HashMap<i32, ArchiveOverviewColumn>,
    pending: HashMap<i32, (i32, f32)>,
    size: [f32; 2],
    grid: bool,
}
impl OverviewState {
    fn update(
        &mut self,
        frame: &ArchiveFrame,
        active: bool,
        expanded: Option<i32>,
        grid: bool,
        reduced: bool,
        dt: f32,
    ) {
        let [w, h] = frame.logical_size;
        let portrait = w / h < 1.05;
        if self.size != [w, h] || self.grid != grid {
            self.cards.clear();
            self.previous.clear();
            self.pending.clear();
        }
        self.size = [w, h];
        self.grid = grid;
        if grid {
            return;
        }
        let projections = &frame.overview_columns;
        let future = |c: &ArchiveOverviewColumn, seconds: f32| -> ArchiveOverviewColumn {
            let Some(old) = self.previous.get(&c.lane).filter(|old| {
                old.physical_lane == c.physical_lane && !reduced && dt > 0. && dt <= 0.15
            }) else {
                return c.clone();
            };
            let mut next = c.clone();
            next.x += (c.x - old.x) * seconds / dt;
            next.y += (c.y - old.y) * seconds / dt;
            next.extent += (c.extent - old.extent) * seconds / dt;
            if c.copy_clearance.is_finite() {
                next.copy_clearance += (c.copy_clearance - old.copy_clearance) * seconds / dt;
            }
            next
        };
        self.cards.retain(|card| {
            projections.iter().any(|c| {
                c.lane == card.column.lane
                    && c.physical_lane == card.column.physical_lane
                    && c.extent > 0.
                    && boundary(c, w, h, portrait) > 0.
            })
        });
        let retained = |lane| {
            self.cards
                .iter()
                .any(|card| card.column.lane == lane && card.shown)
        };
        let mut ordered = projections
            .iter()
            .filter(|c| {
                self.cards
                    .iter()
                    .find(|card| card.column.lane == c.lane)
                    .is_none_or(|card| card.shown)
            })
            .collect::<Vec<_>>();
        ordered.sort_by(|a, b| {
            (b.lane == expanded.unwrap_or(-1))
                .cmp(&(a.lane == expanded.unwrap_or(-1)))
                .then(b.selected.cmp(&a.selected))
                .then(retained(b.lane).cmp(&retained(a.lane)))
                .then_with(|| {
                    if retained(a.lane) && retained(b.lane) {
                        a.lane.cmp(&b.lane)
                    } else {
                        (a.x - w / 2.).abs().total_cmp(&(b.x - w / 2.).abs())
                    }
                })
        });
        let mut desired: Vec<ArchiveOverviewColumn> = Vec::new();
        if active && frame.overview > 0.75 {
            for c in ordered {
                let keep = retained(c.lane);
                if c.extent <= if keep { 0.98 } else { 0.995 }
                    || boundary(c, w, h, portrait) <= if keep { 4. } else { 8. }
                {
                    continue;
                }
                if [0.2, 0.5].iter().any(|s| {
                    let f = future(c, *s);
                    f.extent <= if keep { 0.98 } else { 0.995 }
                        || f.copy_clearance <= 0.
                        || boundary(&f, w, h, portrait) <= 0.
                }) {
                    continue;
                }
                if desired.iter().any(|other| {
                    separation(c, other, w) <= if keep { 8. } else { 10. }
                        || [0.2, 0.5]
                            .iter()
                            .any(|s| separation(&future(c, *s), &future(other, *s), w) <= 0.)
                }) {
                    continue;
                }
                desired.push(c.clone());
            }
        }
        let retiring = self
            .cards
            .iter()
            .filter(|card| !desired.iter().any(|c| c.lane == card.column.lane))
            .filter_map(|card| projections.iter().find(|c| c.lane == card.column.lane))
            .collect::<Vec<_>>();
        desired.retain(|c| {
            retained(c.lane)
                || !retiring.iter().any(|other| {
                    separation(c, other, w) <= 10.
                        || [0.2, 0.5]
                            .iter()
                            .any(|s| separation(&future(c, *s), &future(other, *s), w) <= 10.)
                })
        });
        let retained_lanes = self
            .cards
            .iter()
            .filter(|c| c.shown)
            .map(|c| c.column.lane)
            .collect::<Vec<_>>();
        let mut pending = HashMap::new();
        desired.retain(|c| {
            if retained_lanes.contains(&c.lane) || reduced || dt == 0. {
                return true;
            }
            let age = self
                .pending
                .get(&c.lane)
                .filter(|p| p.0 == c.physical_lane)
                .map_or(0., |p| p.1)
                + dt;
            pending.insert(c.lane, (c.physical_lane, age));
            age >= 0.12
        });
        self.pending = pending;
        for card in &mut self.cards {
            if let Some(c) = projections.iter().find(|c| c.lane == card.column.lane) {
                card.column = c.clone();
            }
            if card.shown && !desired.iter().any(|c| c.lane == card.column.lane) {
                card.shown = false;
                card.age = 0.;
            }
        }
        for c in desired {
            if !self.cards.iter().any(|card| card.column.lane == c.lane) {
                self.cards.push(Card {
                    column: c,
                    shown: true,
                    age: 0.,
                    alpha: 0.,
                    expansion: 0.,
                });
            }
        }
        for card in &mut self.cards {
            card.age += dt.max(0.);
            card.alpha = if reduced {
                if card.shown { 1. } else { 0. }
            } else if card.shown {
                (card.age / 0.46).clamp(0., 1.)
            } else {
                (card.alpha - dt / 0.24).max(0.)
            };
            let target = if card.shown && expanded == Some(card.column.lane) {
                1.
            } else {
                0.
            };
            card.expansion = if reduced {
                target
            } else {
                card.expansion + (target - card.expansion) * (1. - (-12. * dt).exp())
            };
        }
        self.cards.retain(|c| c.shown || c.alpha > 0.);
        self.previous = projections.iter().map(|c| (c.lane, c.clone())).collect();
    }
}
impl RhineView {
    pub(super) fn select_overview_column(
        &mut self,
        lane: i32,
        enter: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.scene.overview || lane < 0 || lane as usize >= self.scene.columns.len() {
            return;
        }
        let count = self.scene.columns.len() as i32;
        if self.scene.selected.lane.rem_euclid(count) != lane {
            let column = &self.scene.columns[lane as usize];
            let remembered = if self.preferences.remember_column_position {
                self.preferences.column_positions.get(&column.id)
            } else {
                None
            };
            let row = remembered
                .and_then(|id| column.albums.iter().position(|a| a == id))
                .map(|r| r as i32 + 12)
                .unwrap_or_else(|| self.scene.browsing_row(lane).round() as i32);
            self.scene.select_column(lane, row);
            self.remember_selection(cx);
        }
        self.expanded_lane = if enter { None } else { Some(lane) };
        if enter {
            self.scene.overview = false;
        }
        cx.notify();
    }
    pub(super) fn select_overview_artist(&mut self, key: &str, cx: &mut Context<Self>) {
        let artist_key = twilight_core::twilight_db::rhine_library::artist_key;
        let current_matches = self
            .selected_album()
            .is_some_and(|a| artist_key(&a.artist) == key);
        if !current_matches {
            if let Some(id) = self
                .albums
                .iter()
                .find(|a| artist_key(&a.artist) == key)
                .map(|a| a.id.clone())
            {
                if self.preferences.sort_mode == SortMode::Artist {
                    if let Some(lane) = self
                        .scene
                        .columns
                        .iter()
                        .position(|c| c.albums.contains(&id))
                    {
                        self.select_overview_column(lane as i32, false, cx);
                    }
                } else {
                    self.scene.select_album(&id);
                    self.remember_selection(cx);
                }
            }
        }
        self.scene.overview = false;
        self.expanded_lane = None;
        cx.notify();
    }
    pub(super) fn overview(
        &mut self,
        w: f32,
        h: f32,
        _s: f32,
        frame: &ArchiveFrame,
        dt: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::from_tone(self.preferences.theme);
        let portrait = w / h < 1.05;
        let grid = portrait || self.preferences.artist_grid_all_ratios;
        self.overview_state.update(
            frame,
            self.scene.overview,
            self.expanded_lane,
            grid,
            self.preferences.reduced,
            dt * self.preferences.motion_speed,
        );
        let e = edge(w, portrait);
        let top = view_top(w, portrait);
        let bottom = controls_bottom(h);
        let chrome = if self.preferences.reduced {
            1.
        } else {
            ((frame.overview - 0.12) / 0.55).clamp(0., 1.)
        };
        let mut layer = div().absolute().inset_0();
        let mut artists: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
        if grid {
            for album in &self.albums {
                let key = twilight_core::twilight_db::rhine_library::artist_key(&album.artist);
                let label = twilight_core::twilight_db::rhine_library::artist_label(&album.artist);
                let entry = artists.entry(key).or_insert((label, Vec::new()));
                if !entry.1.contains(&album.id) {
                    entry.1.push(album.id.clone());
                }
            }
            let mut rows = artists.iter().collect::<Vec<_>>();
            rows.sort_by(|(a, _), (b, _)| {
                twilight_core::twilight_db::pinyin::compare_zh_numeric(a, b).then(a.cmp(b))
            });
            let columns = if w < 600. {
                2
            } else if w < 900. {
                3
            } else {
                4
            };
            let tile_width = (w - e * 2. - (columns - 1) as f32 * 8. - 8.) / columns as f32;
            let selected = self.selected_album().map(|a| a.id.as_str());
            layer = layer
                .child(div().absolute().inset_0().bg(p.panel.opacity(0.05)))
                .child(
                    div()
                        .id("rhine-overview-artists")
                        .absolute()
                        .left(px(e))
                        .right(px(e))
                        .top(px(if h <= 380. {
                            e + 65.
                        } else {
                            top + if h <= 650. { 84. } else { 104. }
                        }))
                        .bottom(px(bottom + 52.))
                        .overflow_y_scroll()
                        .track_scroll(&self.overview_scroll)
                        .opacity(chrome)
                        .on_scroll(|_, _, cx| cx.stop_propagation())
                        .child(div().flex().flex_wrap().gap(px(8.)).children(
                            rows.into_iter().enumerate().map(|(i, (key, (name, ids)))| {
                                let current =
                                    selected.is_some_and(|id| ids.iter().any(|a| a == id));
                                self.button(
                                    format!("rhine-overview-artist-{i}"),
                                    "",
                                    UiAction::OverviewArtist(key.clone()),
                                    cx,
                                )
                                .w(px(tile_width))
                                .min_h(px(68.))
                                .p(px(12.))
                                .rounded_none()
                                .bg(p.panel.opacity(0.64))
                                .border_1()
                                .border_color(if current {
                                    p.accent
                                } else {
                                    p.line.opacity(0.65)
                                })
                                .flex()
                                .flex_col()
                                .justify_center()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .line_height(px(17.4))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(9.))
                                        .text_color(p.muted)
                                        .child(format!("{} 张专辑", ids.len())),
                                )
                            }),
                        )),
                );
        } else {
            for card in &self.overview_state.cards {
                let c = &card.column;
                let (width, height) = metrics(w);
                let mut surface = div()
                    .absolute()
                    .left(px(c.x - width / 2.))
                    .top(px(c.y - height + (1. - card.alpha) * 6.))
                    .opacity(card.alpha)
                    .child(
                        div()
                            .absolute()
                            .left(px(width / 2.))
                            .top(px(height))
                            .w(px(1.))
                            .h(px(18.))
                            .bg(p.line),
                    );
                let label = self
                    .button(
                        format!("rhine-overview-{}", c.lane),
                        "",
                        UiAction::OverviewColumn(c.lane, false),
                        cx,
                    )
                    .w(px(width))
                    .h(px(height))
                    .px(px(if w < 600. { 8. } else { 10. }))
                    .py(px(if w < 600. { 5. } else { 6. }))
                    .rounded_none()
                    .child(
                        div()
                            .overflow_hidden()
                            .text_ellipsis()
                            .text_size(px(if w < 600. { 11. } else { 12. }))
                            .line_height(px(15.6))
                            .font_weight(FontWeight::MEDIUM)
                            .child(c.name.clone()),
                    )
                    .child(
                        div()
                            .mt(px(4.))
                            .text_size(px(9.))
                            .line_height(px(11.7))
                            .text_color(p.muted)
                            .child(format!("{:02} / {} 张专辑", c.lane + 1, c.count)),
                    );
                let mut row = div()
                    .flex()
                    .h(px(height))
                    .bg(p.panel.opacity(0.87))
                    .border_t_1()
                    .border_color(if c.selected { p.accent } else { p.line })
                    .child(label);
                if card.expansion > 0.001 {
                    row = row.child(
                        div()
                            .w(px(32. * card.expansion))
                            .h_full()
                            .overflow_hidden()
                            .opacity(card.expansion)
                            .child(
                                self.button(
                                    format!("rhine-overview-enter-{}", c.lane),
                                    "→",
                                    UiAction::OverviewColumn(c.lane, true),
                                    cx,
                                )
                                .w(px(32.))
                                .h_full()
                                .rounded_none()
                                .border_l_1()
                                .border_color(p.line)
                                .text_color(p.accent),
                            ),
                    );
                }
                surface = surface.child(row);
                layer = layer.child(surface);
            }
        }
        let heading = if grid {
            "选择歌手"
        } else {
            match self.preferences.sort_mode {
                SortMode::Genre => "流派浏览收藏",
                SortMode::Artist => "歌手浏览收藏",
                SortMode::Album => "专辑浏览收藏",
            }
        };
        if h > 380. {
            layer = layer.child(
                div()
                    .absolute()
                    .left(px(e))
                    .top(px(top + 24.))
                    .opacity(chrome)
                    .child(
                        div()
                            .text_size(px(9.))
                            .line_height(px(13.5))
                            .text_color(p.muted)
                            .child("C O L L E C T I O N  /  O V E R V I E W"),
                    )
                    .child(
                        div()
                            .mt(px(if h <= 650. { 5. } else { 7. }))
                            .text_size(px(if h <= 650. { 13. } else { 15. }))
                            .line_height(px(21.))
                            .child(heading),
                    )
                    .when(h > 650., |d| {
                        d.child(
                            div()
                                .mt(px(8.))
                                .text_size(px(10.))
                                .line_height(px(15.))
                                .text_color(p.muted)
                                .child(if grid {
                                    format!("{} 位歌手 · 点击返回近景", artists.len())
                                } else {
                                    "点击列名切换到该列 · 点击箭头返回近景".into()
                                }),
                        )
                    }),
            );
        }
        layer = layer.child(
            self.button(
                "rhine-overview-return",
                "← 返回近景   V",
                UiAction::Overview,
                cx,
            )
            .absolute()
            .left(px(e))
            .bottom(px(bottom))
            .h(px(32.))
            .px_0()
            .border_b_1()
            .border_color(p.line)
            .text_size(px(10.))
            .opacity(chrome),
        );
        if !grid {
            layer = layer.child(
                div()
                    .absolute()
                    .right(px(e))
                    .bottom(px(bottom))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .opacity(chrome)
                    .when(h > 650., |d| {
                        d.child(div().text_size(px(10.)).text_color(p.muted).child("切换列"))
                    })
                    .children([(-1, "←"), (1, "→")].into_iter().map(|(step, label)| {
                        self.button(
                            format!("rhine-overview-step-{step}"),
                            label,
                            UiAction::Navigate(step, 0),
                            cx,
                        )
                        .w(px(32.))
                        .h(px(28.))
                        .border_1()
                        .border_color(p.line)
                    })),
            );
        }
        layer.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Rect, rect_clearance, separation};
    use twilight_gpu_fx::rhine::ArchiveOverviewColumn;
    fn column(lane: i32, x: f32, y: f32) -> ArchiveOverviewColumn {
        ArchiveOverviewColumn {
            lane,
            physical_lane: lane,
            name: String::new(),
            count: 1,
            x,
            y,
            selected: false,
            extent: 1.,
            copy_clearance: f32::INFINITY,
        }
    }
    #[test]
    fn leader_is_not_a_full_width_collision_rectangle() {
        let a = column(0, 300., 300.);
        let b = column(1, 470., 350.);
        assert!(separation(&a, &b, 1440.) > 0.);
        assert!(separation(&a, &column(1, 350., 310.), 1440.) < 0.);
        assert_eq!(
            rect_clearance(
                Rect {
                    left: 0.,
                    right: 5.,
                    top: 0.,
                    bottom: 5.
                },
                Rect {
                    left: 8.,
                    right: 9.,
                    top: 0.,
                    bottom: 5.
                }
            ),
            3.
        );
    }
}
