use super::*;
impl Pages {
    pub(super) fn discover(
        &self,
        width: f32,
        viewport: f32,
        p: &BohrPalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let scope = self.scope.as_ref().expect("provider loaded");
        let sorting = scope
            .active
            .as_ref()
            .and_then(|p| p.ui.as_ref()?.streaming_discovery.as_ref()?.supports_sort)
            != Some(false);
        let title = if self.hq {
            "精品歌单"
        } else if self.tag == "全部" {
            "全部歌单"
        } else {
            &self.tag
        };
        let sub = if self.loading && self.list.items.is_empty() {
            "正在为你整理歌单…".into()
        } else if !self.error.is_empty() && self.list.items.is_empty() {
            "加载遇到了一点问题".into()
        } else if self.list.total == 0 {
            "每一张歌单，都是一次有主张的收藏".into()
        } else if self.hq {
            format!("{} 精选 · 共 {} 张", name(self), pager_num(self.list.total))
        } else if sorting {
            format!(
                "共 {} 张歌单 · 按{}排列",
                pager_num(self.list.total),
                if self.newest { "最新" } else { "最热" }
            )
        } else {
            format!("共 {} 张歌单", pager_num(self.list.total))
        };
        let mut tools = row().gap(px(7.));
        if !self.hq && sorting {
            let mut order = row()
                .rounded_full()
                .border_1()
                .border_color(p.card_border)
                .bg(p.card_bg)
                .p(px(3.))
                .gap(px(2.));
            for (newest, label) in [(false, "最热"), (true, "最新")] {
                order = order.child(action(
                    if newest {
                        "disc-sort-new"
                    } else {
                        "disc-sort-hot"
                    },
                    label,
                    "",
                    self.newest == newest,
                    p,
                    Box::new(cx.listener(move |s, _, _, cx| {
                        if s.newest != newest {
                            s.newest = newest;
                            s.list_page(0, false, cx)
                        }
                    })),
                ))
            }
            tools = tools.child(order);
        }
        if scope.supports("fetchHighQualityPlaylists") {
            tools = tools.child(action(
                "disc-hq",
                "精品",
                "crown",
                self.hq,
                p,
                Box::new(cx.listener(|s, _, _, cx| {
                    s.hq = !s.hq;
                    s.list = Default::default();
                    s.list_page(0, false, cx)
                })),
            ))
        }
        let mut root = col().gap(px(22.)).child(
            row()
                .items_end()
                .justify_between()
                .flex_wrap()
                .gap(px(8.))
                .child(
                    col()
                        .gap(px(6.))
                        .child(
                            row()
                                .gap(px(8.))
                                .child(div().size(px(7.)).rounded_full().bg(p.primary))
                                .child(txt("发现歌单 · PLAYLIST DISCOVERY", 11., p.fg_muted, true)),
                        )
                        .child(
                            txt(title, if viewport > 900. { 38. } else { 30. }, p.fg, true)
                                .line_height(px(44.)),
                        )
                        .child(txt(sub, 13., p.fg_muted, false)),
                )
                .child(tools),
        );
        if scope.supports("fetchPlaylistCategories") {
            let mut rail = row().flex_wrap().gap(px(7.));
            let mut tags = vec!["全部"];
            if let Some(hot) = self.catalogue["hotTags"].as_array() {
                tags.extend(
                    hot.iter()
                        .filter_map(Value::as_str)
                        .filter(|n| *n != "全部")
                        .take(12),
                );
            }
            if !tags.contains(&self.tag.as_str()) {
                tags.push(&self.tag)
            }
            for t in tags {
                rail = rail.child(self.tag_button(t, false, p, cx))
            }
            root = root.child(rail.child(div().flex_1()).child(action(
                "disc-atlas",
                "全部分类",
                "chevron-down",
                self.atlas,
                p,
                Box::new(cx.listener(|s, _, _, cx| {
                    s.atlas = !s.atlas;
                    cx.notify()
                })),
            )));
            if self.atlas {
                let mut atlas = col()
                    .p(px(18.))
                    .rounded(px(14.))
                    .border_1()
                    .border_color(p.card_border)
                    .gap(px(10.));
                if !self.catalogue_error.is_empty() {
                    atlas = atlas
                        .child(txt(&self.catalogue_error, 13., p.fg_muted, false))
                        .child(action(
                            "disc-atlas-retry",
                            "重试",
                            "refresh",
                            false,
                            p,
                            Box::new(cx.listener(|s, _, _, cx| s.load_catalogue(cx))),
                        ))
                } else if self.catalogue.is_null() {
                    atlas = atlas.child(txt("正在加载分类…", 13., p.fg_muted, false))
                } else if let Some(groups) = self.catalogue["groups"].as_array() {
                    for g in groups {
                        let mut tags = row().flex_1().flex_wrap().gap(px(6.));
                        if let Some(items) = g["tags"].as_array() {
                            for t in items.iter().filter_map(|v| v["name"].as_str()) {
                                tags = tags.child(self.tag_button(t, true, p, cx))
                            }
                        }
                        atlas = atlas.child(
                            row()
                                .items_start()
                                .gap(px(12.))
                                .child(txt(string(g, "name"), 13., p.fg_muted, true).w(px(64.)))
                                .child(tags),
                        )
                    }
                }
                root = root.child(atlas)
            }
        }
        let items = &self.list.items;
        let Some(first) = items.first() else {
            return if self.loading {
                root.child(self.skeleton(p, width))
            } else if !self.error.is_empty() {
                root.child(status("歌单加载失败", &self.error, p).child(action(
                    "disc-retry",
                    "再试一次",
                    "refresh",
                    true,
                    p,
                    Box::new(cx.listener(|s, _, _, cx| s.list_page(0, false, cx))),
                )))
            } else {
                root.child(status("这个频道还很安静", "换一个标签，也许就有惊喜", p))
            };
        };
        let gap = if viewport <= 640. {
            10.
        } else if viewport <= 900. {
            12.
        } else {
            18.
        };
        let min = if viewport <= 640. {
            116.
        } else if viewport <= 900. {
            148.
        } else {
            184.
        };
        let cols = (((width + gap) / (min + gap)).floor() as usize).max(1);
        let tile = ((width - gap * (cols - 1) as f32) / cols as f32).max(70.);
        let narrow = viewport <= 560.;
        let feature_width = if narrow { width } else if cols == 1 { tile } else { tile * 2. + gap };
        let room = if narrow { 0 } else { cols.saturating_sub(2) };
        let top_items = (room * 2).min(items.len() - 1);
        // The source grid spans two rows but only populated neighboring rows contribute height.
        // A lone featured playlist keeps the source's 340px minimum (240px below 560px).
        let feat_h = if narrow {
            240.
        } else if top_items > room {
            (2. * (tile + 49.) + 20.).max(340.)
        } else if top_items > 0 {
            (tile + 49. + 20.).max(340.)
        } else {
            340.
        };
        let key = format!("disc-card-{}", id(first));
        let card = first.clone();
        let ribbon = if self.hq {
            "编辑精选 · EDITOR'S PICK"
        } else if self.newest {
            "新鲜出炉 · FRESH"
        } else {
            "本页主打 · FEATURED"
        };
        let feature = col()
            .id(SharedString::from(key.clone()))
            .focusable()
            .tab_index(0)
            .focus_visible(|b| b.border_2())
            .relative()
            .w(px(feature_width))
            .h(px(feat_h))
            .flex_shrink_0()
            .justify_end()
            .overflow_hidden()
            .rounded(px(20.))
            .bg(p.primary_soft)
            .cursor_pointer()
            .hover(|d| d.opacity(0.94))
            .on_click(cx.listener(move |s, _, _, cx| s.show_detail(card.clone(), None, cx)))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .child(artwork(self, first, p, "list", 20.)),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(20.))
                    .bg(linear_gradient(
                        195.,
                        linear_color_stop(rgba(0x090b1400), 0.34),
                        linear_color_stop(rgba(0x090b14d1), 1.),
                    )),
            )
            .child(
                col()
                    .relative()
                    .p(px(23.))
                    .gap(px(8.))
                    .child(txt(ribbon, 11., rgb(0xf8e9cd).into(), true))
                    .child(txt(
                        string(first, "name"),
                        if feature_width > 330. { 28. } else { 22. },
                        rgb(0xffffff).into(),
                        true,
                    ))
                    .child(txt(
                        format!(
                            "{}    {} 首",
                            string(first, "creatorName"),
                            first["trackCount"].as_u64().unwrap_or_default()
                        ),
                        13.,
                        rgb(0xf7f5f1).into(),
                        false,
                    )),
            );
        let mut top = row().items_start().gap(px(gap)).child(audit(&key, feature));
        if top_items > 0 {
            let mut right = col().gap(px(20.));
            for part in items[1..=top_items].chunks(room) {
                let mut r = row().items_start().gap(px(gap));
                for item in part {
                    r = r.child(sec_card(self, item, tile, p, cx))
                }
                right = right.child(r)
            }
            top = top.child(right)
        }
        root = root.child(top);
        for rows in items[1 + top_items..].chunks(cols) {
            let mut r = row().items_start().gap(px(gap));
            for item in rows {
                r = r.child(sec_card(self, item, tile, p, cx))
            }
            root = root.child(r)
        }
        if !self.error.is_empty() {
            root = root.child(txt(&self.error, 13., p.fg_muted, false))
        }
        let mut pager = row().w_full().justify_center().gap(px(12.));
        if self.hq && self.list.has_more {
            pager = pager.child(action(
                "disc-more",
                if self.more {
                    "正在加载…"
                } else {
                    "继续发掘精品"
                },
                "",
                false,
                p,
                Box::new(
                    cx.listener(|s, _, _, cx| s.list_page(s.list.before.max(0) as usize, true, cx)),
                ),
            ));
        } else if !self.hq && (self.list.total > 30 || self.list.has_more || self.list.offset > 0) {
            let enabled = self.list.offset > 0;
            let next = self.list.has_more;
            pager = pager
                .child(div().when(!enabled, |b| b.opacity(0.4)).child(action(
                    "disc-prev",
                    "",
                    "arrow-left",
                    false,
                    p,
                    Box::new(cx.listener(move |s, _, _, cx| {
                        if enabled {
                            s.list_page(s.list.offset.saturating_sub(30), false, cx)
                        }
                    })),
                )))
                .child(txt(
                    format!(
                        "第 {} 页{}",
                        self.list.offset / 30 + 1,
                        if self.list.total > 0 {
                            format!(" · 共 {} 页", self.list.total.div_ceil(30))
                        } else {
                            String::new()
                        }
                    ),
                    13.,
                    p.fg_muted,
                    true,
                ))
                .child(div().when(!next, |b| b.opacity(0.4)).child(action(
                    "disc-next",
                    "",
                    "arrow-right",
                    false,
                    p,
                    Box::new(cx.listener(move |s, _, _, cx| {
                        if next {
                            s.list_page(s.list.offset + 30, false, cx)
                        }
                    })),
                )));
        }
        root.child(pager)
    }
    fn tag_button(
        &self,
        t: &str,
        atlas: bool,
        p: &BohrPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = t.to_owned();
        action(
            format!("disc-{}-{name}", if atlas { "atlas-tag" } else { "tag" }),
            t,
            "",
            self.tag == t && !self.hq,
            p,
            Box::new(cx.listener(move |s, _, _, cx| {
                s.atlas = false;
                if s.tag != name {
                    s.tag = name.clone();
                    s.list_page(0, false, cx)
                } else {
                    cx.notify()
                }
            })),
        )
    }
    pub(super) fn skeleton(&self, p: &BohrPalette, w: f32) -> Div {
        let h = |n| {
            div()
                .flex_1()
                .h(px(n))
                .rounded(px(18.))
                .bg(p.glass_bg_strong)
        };
        col()
            .w_full()
            .gap(px(18.))
            .child(h((w * 0.33).clamp(180., 320.)))
            .child(row().gap(px(18.)).child(h(128.)).child(h(128.)))
    }
}
