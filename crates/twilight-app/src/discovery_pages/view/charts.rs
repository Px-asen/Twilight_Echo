use super::*;
fn updated(v: &Value) -> String {
    if let Some(s) = v["updateFrequency"].as_str().filter(|s| !s.is_empty()) {
        return s.to_owned();
    }
    v["updatedAt"]
        .as_i64()
        .and_then(chrono::DateTime::<chrono::Utc>::from_timestamp_millis)
        .map(|t| {
            let t = t.with_timezone(&Local);
            format!("{}月{}日更新", t.month(), t.day())
        })
        .unwrap_or_else(|| "网易云音乐".into())
}
impl Pages {
    pub(super) fn rankings(
        &self,
        root: Div,
        width: f32,
        p: &BohrPalette,
        cx: &mut Context<Self>,
    ) -> Div {
        if self.scope.as_ref().is_none_or(|c| {
            c.active.as_ref().is_none_or(|a| a.id != "ncm") || !c.supports("fetchToplists")
        }) {
            return root;
        }
        let all = &self.home.charts;
        let mut featured = all.iter().collect::<Vec<_>>();
        if !self.ranks.expanded {
            let ids = ["19723756", "3779629", "2884035", "3778678"];
            featured.sort_by_key(|v| {
                ids.iter()
                    .position(|s| *s == id(v))
                    .unwrap_or(if v["featured"] == true { 4 } else { 5 })
            });
            featured.truncate(4);
        }
        let mut controls = row().gap(px(8.)).child(action(
            "disc-charts-reload",
            "",
            "refresh",
            false,
            p,
            Box::new(cx.listener(|s, _, _, cx| {
                if !s.ranks.refreshing {
                    s.refresh_charts(cx)
                }
            })),
        ));
        if all.len() > 4 {
            controls = controls.child(action(
                "disc-charts-expand",
                if self.ranks.expanded {
                    "收起榜单"
                } else {
                    "全部榜单"
                },
                "arrow-up-right",
                false,
                p,
                Box::new(cx.listener(|s, _, _, cx| {
                    s.ranks.expanded = !s.ranks.expanded;
                    cx.notify()
                })),
            ))
        }
        let mut shelf = col().gap(px(18.)).child(
            row()
                .justify_between()
                .gap(px(10.))
                .child(
                    col()
                        .gap(px(4.))
                        .child(txt("NETEASE CLOUD MUSIC", 11., p.primary, true))
                        .child(txt("网易云排行榜", 24., p.fg, true))
                        .child(txt("听见此刻，正在流行的好音乐。", 13., p.fg_muted, false)),
                )
                .child(controls),
        );
        if let Some(e) = &self.home.chart_error {
            shelf = shelf.child(txt(e, 14., p.fg_muted, false))
        }
        if featured.is_empty() {
            shelf = shelf.child(txt(
                if self.loading {
                    "正在加载排行榜"
                } else {
                    "暂时没有榜单，稍后再来看看。"
                },
                13.,
                p.fg_muted,
                false,
            ))
        }
        let cols = if width <= 460. {
            1
        } else if width <= 800. {
            2
        } else {
            4
        };
        let sz = (width - (cols - 1) as f32 * 14.) / cols as f32;
        for part in featured.chunks(cols) {
            let mut r = row().items_start().gap(px(14.));
            for v in part {
                let c1 = (*v).clone();
                let c2 = c1.clone();
                let key = format!("disc-chart-{}", id(v));
                let h = row()
                    .id(SharedString::from(key.clone()))
                    .focusable()
                    .tab_index(0)
                    .focus_visible(|b| b.border_2())
                    .gap(px(10.))
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |s, _, w, cx| s.open_chart(c1.clone(), false, w, cx)),
                    )
                    .child(cover(self, v, 48., 10., p, "chart-bar"))
                    .child(
                        col()
                            .flex_1()
                            .child(txt(string(v, "name"), 15., p.fg, true).truncate())
                            .child(txt(updated(v), 11., p.fg_muted, false)),
                    )
                    .child(prime_icon("arrow-up-right", px(12.), p.fg_muted));
                let mut item = col()
                    .w(px(sz))
                    .gap(px(12.))
                    .p(px(14.))
                    .border_1()
                    .border_color(p.card_border)
                    .rounded(px(16.))
                    .bg(p.card_bg)
                    .child(audit(&key, h));
                if let Some(songs) = v["previewTracks"].as_array().filter(|v| !v.is_empty()) {
                    for (j, t) in songs.iter().take(3).enumerate() {
                        item = item.child(
                            row()
                                .gap(px(9.))
                                .h(px(31.))
                                .child(txt(
                                    format!("{:02}", j + 1),
                                    12.,
                                    if j == 0 { p.primary } else { p.fg_muted },
                                    true,
                                ))
                                .child(
                                    col()
                                        .flex_1()
                                        .child(txt(string(t, "title"), 12., p.fg, true).truncate())
                                        .child(
                                            txt(string(t, "artist"), 11., p.fg_muted, false)
                                                .truncate(),
                                        ),
                                ),
                        )
                    }
                } else {
                    item = item.child(txt(
                        v["description"]
                            .as_str()
                            .unwrap_or("打开榜单，发现更多好音乐。"),
                        13.,
                        p.fg_muted,
                        false,
                    ))
                }
                item = item.child(
                    row()
                        .justify_between()
                        .border_t_1()
                        .border_color(p.card_border)
                        .pt(px(9.))
                        .gap(px(5.))
                        .flex_wrap()
                        .child(txt(
                            format!("{} 首歌曲", v["trackCount"].as_u64().unwrap_or_default()),
                            11.,
                            p.fg_muted,
                            false,
                        ))
                        .child(action(
                            format!("{key}-play"),
                            "播放榜单",
                            "play",
                            false,
                            p,
                            Box::new(cx.listener(move |s, _, w, cx| {
                                s.open_chart(c2.clone(), true, w, cx)
                            })),
                        )),
                );
                r = r.child(item)
            }
            shelf = shelf.child(r)
        }
        root.child(shelf)
    }
    pub(super) fn chart_dialog(
        &self,
        p: &BohrPalette,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let v = self.ranks.card.as_ref().expect("chart dialog");
        let rows = self.ranks.rows.clone();
        let playing = self
            .rt
            .as_ref()
            .and_then(|r| r.app().playback().try_snapshot())
            .is_some_and(|s| s.clock.state == twilight_core::PlaybackTransportState::Playing);
        let height = (w.viewport_size().height.as_f32() - 160.).clamp(230., 780.);
        let backdrop = div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(0x100e0f85))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|s, _, _, cx| {
                    s.back(cx);
                }),
            );
        let mut panel = col()
            .relative()
            .w(px(720.))
            .max_w_full()
            .max_h(px(height))
            .rounded(px(24.))
            .overflow_hidden()
            .occlude()
            .border_1()
            .border_color(p.card_border)
            .shadow_lg()
            .bg(p.card_bg)
            .when_some(self.ranks.focus.as_ref(), |b, h| {
                b.track_focus(h).tab_group().tab_index(0).tab_stop(false)
            })
            .on_key_down(cx.listener(|s, e: &gpui::KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" {
                    cx.stop_propagation();
                    s.back(cx);
                } else if e.keystroke.key == "tab" {
                    let reverse = e.keystroke.modifiers.shift;
                    if reverse {
                        w.focus_prev(cx)
                    } else {
                        w.focus_next(cx)
                    }
                    if let Some(root) = &s.ranks.focus
                        && !root.contains_focused(w, cx)
                    {
                        root.focus(w, cx);
                        if reverse {
                            w.focus_prev(cx)
                        } else {
                            w.focus_next(cx)
                        }
                    }
                    cx.stop_propagation();
                }
            }))
            .child(
                row()
                    .p(px(24.))
                    .gap(px(16.))
                    .bg(p.primary_soft)
                    .child(cover(self, v, 74., 14., p, "chart-bar"))
                    .child(
                        col()
                            .flex_1()
                            .gap(px(4.))
                            .child(txt(
                                format!("网易云排行榜 · {}", updated(v)),
                                11.,
                                p.primary,
                                true,
                            ))
                            .child(txt(string(v, "name"), 25., p.fg, true))
                            .child(txt(
                                v["description"]
                                    .as_str()
                                    .filter(|v| !v.is_empty())
                                    .unwrap_or("跟着榜单，发现好音乐。"),
                                13.,
                                p.fg_muted,
                                false,
                            )),
                    )
                    .child(action(
                        "disc-chart-close",
                        "",
                        "times",
                        false,
                        p,
                        Box::new(cx.listener(|s, _, _, cx| {
                            s.back(cx);
                        })),
                    )),
            );
        panel = panel.child(
            row()
                .px(px(22.))
                .py(px(10.))
                .justify_between()
                .child(txt(
                    if rows.is_empty() {
                        "榜单歌曲".into()
                    } else {
                        format!("共 {} 首歌曲", rows.len())
                    },
                    13.,
                    p.fg_muted,
                    true,
                ))
                .child(action(
                    "disc-chart-play",
                    if self.ranks.pending {
                        "正在准备…"
                    } else {
                        "播放全部"
                    },
                    "play",
                    true,
                    p,
                    Box::new(cx.listener(|s, _, _, cx| {
                        if !s.ranks.pending {
                            s.chart_play(0, true, cx)
                        }
                    })),
                )),
        );
        if !self.ranks.error.is_empty() {
            let card = v.clone();
            panel = panel.child(
                row()
                    .px(px(22.))
                    .gap(px(9.))
                    .child(txt(&self.ranks.error, 13., p.fg_muted, false))
                    .when(rows.is_empty(), |b| {
                        b.child(action(
                            "disc-chart-retry",
                            "重试",
                            "refresh",
                            false,
                            p,
                            Box::new(cx.listener(move |s, _, w, cx| {
                                s.open_chart(card.clone(), false, w, cx)
                            })),
                        ))
                    }),
            )
        }
        if self.ranks.loading {
            panel = panel.child(txt("正在读取榜单歌曲…", 14., p.fg_muted, false).p(px(24.)))
        } else if !rows.is_empty() {
            let this = cx.entity();
            let palette = p.clone();
            let curr = self.current.as_ref().map(|v| v.0.clone());
            let n = rows.len();
            let list = gpui::uniform_list("discovery-chart-songs", n, move |range, _, cx| {
                this.update(cx, |s, cx| {
                    range
                        .map(|i| {
                            let t = &rows[i];
                            let current = curr.as_deref().is_some_and(|id| t["id"] == id);
                            let key = format!("disc-chart-row-{i}");
                            let duration = t["duration"].as_f64().unwrap_or(0.) as usize;
                            audit(
                                &key,
                                row()
                                    .id(SharedString::from(key.clone()))
                                    .focusable()
                                    .tab_index(0)
                                    .focus_visible(|b| b.border_2())
                                    .h(px(54.))
                                    .w_full()
                                    .px(px(20.))
                                    .gap(px(11.))
                                    .when(current, |r| r.bg(palette.primary_soft))
                                    .cursor_pointer()
                                    .hover(|r| r.bg(palette.glass_bg_strong))
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        if !s.ranks.pending {
                                            s.chart_play(i, false, cx)
                                        }
                                    }))
                                    .child(txt(
                                        format!("{:02}", i + 1),
                                        12.,
                                        if i < 3 {
                                            palette.primary
                                        } else {
                                            palette.fg_muted
                                        },
                                        true,
                                    ))
                                    .child(cover(s, t, 38., 6., &palette, "volume-up"))
                                    .child(
                                        col()
                                            .flex_1()
                                            .child(
                                                txt(string(t, "title"), 14., palette.fg, true)
                                                    .truncate(),
                                            )
                                            .child(
                                                txt(
                                                    string(t, "artist"),
                                                    12.,
                                                    palette.fg_muted,
                                                    false,
                                                )
                                                .truncate(),
                                            ),
                                    )
                                    .child(txt(
                                        format!("{}:{:02}", duration / 60, duration % 60),
                                        12.,
                                        palette.fg_muted,
                                        false,
                                    ))
                                    .child(prime_icon(
                                        if current && playing { "pause" } else { "play" },
                                        px(14.),
                                        palette.fg_muted,
                                    )),
                            )
                            .into_any_element()
                        })
                        .collect::<Vec<_>>()
                })
            })
            .w_full()
            .h(px(((n as f32) * 54.).min((height - 185.).max(54.))));
            panel = panel.child(list)
        }
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .px(px(18.))
            .child(backdrop)
            .child(panel)
            .into_any_element()
    }
}
