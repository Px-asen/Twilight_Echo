use super::*;
use crate::provider_library::view::{art, audit, button, col, ink, label, row};
use gpui::{AnyElement, Div, SharedString, div, rgb};
use twilight_ui::{BohrPalette, icons::prime_icon};

pub(super) fn classify(v: &Value) -> &str {
    v["releaseType"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("__unclassified__")
}
pub(super) fn class_label(id: &str) -> &str {
    match id {
        "__unclassified__" => "未标注",
        "Single" => "单曲",
        "EP/Single" => "EP / 单曲",
        "" => "全部",
        other => other,
    }
}
fn caption<'a>(v: &'a Value, key: &str, fallback: &'a str) -> &'a str {
    v[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
}
fn plate(p: &BohrPalette) -> Div {
    row()
        .min_w_0()
        .rounded(px(24.))
        .border_1()
        .border_color(p.card_border)
        .bg(p.glass_bg_strong)
}
fn action(
    id: impl Into<String>,
    title: impl Into<String>,
    active: bool,
    p: &BohrPalette,
    cb: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let id = id.into();
    audit(
        &id,
        row()
            .id(SharedString::from(id.clone()))
            .h(px(44.))
            .px(px(14.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.card_border)
            .bg(if active { p.primary_soft } else { p.card_bg })
            .text_color(if active { p.primary } else { p.fg })
            .text_size(px(14.))
            .cursor_pointer()
            .hover(|s| s.opacity(0.82))
            .on_click(move |e, w, cx| {
                cx.stop_propagation();
                cb(e, w, cx)
            })
            .child(title.into()),
    )
    .into_any_element()
}
impl Library {
    pub(in crate::provider_library) fn ncm_home(
        &self,
        p: &BohrPalette,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(l) = &self.home else { return col() };
        let rt = self.rt.as_deref();
        let stack = width <= 1080.;
        let small = width <= 720.;
        let pad = if small { 20. } else { 32. };

        let mut stats = row().gap(px(12.)).mt(px(12.));
        for (kind, key, title) in [
            (Stage::Follows, "follows", "关注"),
            (Stage::Followers, "followeds", "粉丝"),
        ] {
            let count = l.profile[key].as_u64().unwrap_or(0);
            stats = stats.child(button(
                format!("ncm-{key}"),
                "",
                &format!("{count}  {title}"),
                35.,
                p.card_bg,
                p.fg_muted,
                p.card_border,
                cx.listener(move |s, _, _, cx| s.stage(kind, Value::Null, cx)),
            ))
        }
        let profile = plate(p)
            .flex_1()
            .when(stack, |d| d.w_full().flex_none())
            .when(small, |d| d.flex_col().items_start())
            .h(px(if small { 292. } else { 236. }))
            .px(px(pad))
            .gap(px(24.))
            .child(
                row()
                    .size(px(104.))
                    .rounded_full()
                    .justify_center()
                    .bg(gpui::linear_gradient(
                        135.,
                        gpui::linear_color_stop(rgb(0xf5c66a), 0.),
                        gpui::linear_color_stop(rgb(0xa8b7aa), 1.),
                    ))
                    .child(art(
                        &l.profile,
                        &["avatarUrl"],
                        96.,
                        48.,
                        "user",
                        if p.is_dark {
                            rgb(0x242016).into()
                        } else {
                            p.primary_soft
                        },
                        p.primary,
                        rt,
                    )),
            )
            .child(
                col()
                    .gap(px(4.))
                    .child(ink("网易云音乐个人音乐库", 13., p.fg_muted, true))
                    .child(ink(
                        caption(&l.profile, "nickname", "未登录用户"),
                        28.,
                        p.fg,
                        true,
                    ))
                    .child(ink(
                        caption(&l.profile, "signature", "暂无个人简介"),
                        14.,
                        p.fg_muted,
                        false,
                    ))
                    .child(stats),
            );
        let mut top = if stack { col() } else { row() }
            .gap(px(if stack { 20. } else { 30. }))
            .child(profile);
        let mut card = if l.liked.is_object() {
            l.liked.clone()
        } else {
            json!({"id":"liked","trackCount":0})
        };
        card["name"] = "我喜欢".into();
        let liked = Some(card);
        let card_click = liked.clone();
        let card_play = liked.clone();
        let heart = art(
            liked.as_ref().unwrap_or(&Value::Null),
            &["coverSource", "cover", "coverUrl"],
            if small { 96. } else { 140. },
            20.,
            "heart",
            p.primary_soft,
            p.primary,
            rt,
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    row()
                        .size(px(50.))
                        .rounded_full()
                        .justify_center()
                        .bg(gpui::rgba(0x211c20ea))
                        .child(prime_icon("heart-fill", px(21.), gpui::rgb(0xffffff))),
                ),
        );
        top = top.child(
            plate(p)
                .id("ncm-liked-card")
                .flex_1()
                .when(stack, |d| d.flex_none().w_full())
                .when(small, |d| d.flex_col().items_start())
                .h(px(if small { 292. } else { 236. }))
                .px(px(pad))
                .justify_between()
                .cursor_pointer()
                .on_click(cx.listener(move |s, _, _, cx| {
                    if let Some(v) = &card_click {
                        s.section_songs(NcmSongs::Liked(false), v.clone(), cx)
                    }
                }))
                .child(
                    col()
                        .gap(px(6.))
                        .items_start()
                        .child(
                            div()
                                .rounded(px(7.))
                                .px(px(10.))
                                .py(px(5.))
                                .bg(p.primary_soft)
                                .child(ink("我的收藏", 12., p.primary, true)),
                        )
                        .child(ink("我喜欢", 26., p.fg, true))
                        .child(ink(
                            format!("{} 首歌曲", l.liked["trackCount"].as_u64().unwrap_or(0)),
                            14.,
                            p.fg_muted,
                            false,
                        ))
                        .child(
                            row()
                                .mt(px(20.))
                                .gap(px(10.))
                                .child(button(
                                    "ncm-liked-play",
                                    "play",
                                    "播放全部",
                                    48.,
                                    p.primary,
                                    p.on_accent,
                                    p.primary,
                                    cx.listener(move |s, _, _, cx| {
                                        if let Some(c) = &card_play {
                                            s.sections.play_first = true;
                                            s.section_songs(NcmSongs::Liked(false), c.clone(), cx)
                                        }
                                    }),
                                ))
                                .when(self.active_supports("fetchIntelligenceList"), |r| {
                                    r.child(button(
                                        "ncm-heart-mode",
                                        "heart",
                                        "心动模式",
                                        48.,
                                        p.primary_soft,
                                        p.primary,
                                        p.primary_line,
                                        cx.listener(|s, _, _, cx| {
                                            cx.stop_propagation();
                                            s.start_heart_mode(None, cx);
                                        }),
                                    ))
                                }),
                        ),
                )
                .child(heart),
        );
        let mut features = if stack { col() } else { row() }.gap(px(if stack { 20. } else { 30. }));
        for (rank, name, icon, sub) in [
            (false, "最近播放", "history", "回顾您最近的音乐足迹"),
            (true, "听歌排行", "chart-bar", "探索您的最常播放榜单"),
        ] {
            let id = if rank { "ncm-ranking" } else { "ncm-recent" };
            features = features.child(
                audit(
                    id,
                    plate(p)
                        .id(id)
                        .w_full()
                        .h(px(152.))
                        .px(px(pad))
                        .justify_between()
                        .cursor_pointer()
                        .hover(|d| d.border_color(p.primary.opacity(0.45)))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.section_songs(
                                if rank {
                                    NcmSongs::Ranking
                                } else {
                                    NcmSongs::Recent(
                                        s.active_provider_id().unwrap_or_else(|| "ncm".into()),
                                    )
                                },
                                json!({"id":if rank{"ranking"}else{"recent"},"name":name}),
                                cx,
                            )
                        }))
                        .child(
                            col()
                                .gap(px(4.))
                                .child(
                                    row()
                                        .size(px(38.))
                                        .mb(px(6.))
                                        .rounded(px(12.))
                                        .bg(p.card_bg)
                                        .justify_center()
                                        .child(prime_icon(
                                            icon,
                                            px(19.),
                                            if rank {
                                                rgb(0xf06a8b).into()
                                            } else {
                                                p.primary
                                            },
                                        )),
                                )
                                .child(ink(name, 20., p.fg, true))
                                .child(ink(sub, 14., p.fg_muted, false)),
                        )
                        .child(
                            row()
                                .size(px(48.))
                                .rounded_full()
                                .bg(p.card_bg)
                                .justify_center()
                                .child(prime_icon("chevron-right", px(16.), p.fg_muted)),
                        ),
                )
                .when(!stack, |d| d.flex_1().min_w_0()),
            )
        }

        col()
            .pt(px(14.))
            .child(top)
            .child(div().mt(px(30.)).child(features))
            .child(div().mt(px(40.)).child(self.saved_view(p, width, cx)))
    }
    pub(in crate::provider_library) fn saved_view(&self, p: &BohrPalette, width: f32, cx: &mut Context<Self>) -> Div {
        let s = &self.sections;
        let albums = s.saved == Shelf::Albums;
        let mut header = row().gap(px(12.)).child(ink("我收藏的", 20., p.fg, true));
        for (k, title) in [(Shelf::Albums, "专辑"), (Shelf::Artists, "歌手")] {
            header = header.child(action(
                format!("ncm-saved-{k:?}"),
                title,
                s.saved == k,
                p,
                cx.listener(move |s, _, _, cx| {
                    if s.sections.saved != k {
                        s.load_saved(k, cx)
                    }
                }),
            ))
        }
        let tab = s.saved;
        header = header.child(action(
            "ncm-saved-refresh",
            "刷新",
            false,
            p,
            cx.listener(move |s, _, _, cx| {
                if !s.sections.saved_busy {
                    s.load_saved(tab, cx)
                }
            }),
        ));
        let mut body = col().gap(px(16.)).child(header);
        if s.saved_busy {
            return body.child(ink("正在加载收藏…", 14., p.fg_muted, false));
        }
        if !s.saved_error.is_empty() {
            return body.child(ink(&s.saved_error, 14., p.fg, false));
        }
        let filtered: Vec<_> = s
            .saved_rows
            .iter()
            .filter(|c| !albums || s.release.is_empty() || classify(c) == s.release)
            .collect();
        if albums && !s.saved_rows.is_empty() {
            let mut counts = BTreeMap::new();
            for album in &s.saved_rows {
                *counts.entry(classify(album)).or_insert(0usize) += 1
            }
            let rank = |k: &str| {
                ["专辑", "EP", "Single", "EP/Single"]
                    .iter()
                    .position(|v| *v == k)
                    .unwrap_or(if k == "__unclassified__" { 5 } else { 4 })
            };
            let mut options: Vec<_> = counts.into_iter().collect();
            options.sort_by_key(|(k, _)| rank(k));
            options.insert(0, ("", s.saved_rows.len()));
            let mut row = row().flex_wrap().gap(px(8.));
            for (k, n) in options {
                let filter = k.to_string();
                row = row.child(action(
                    format!("ncm-release-{k}"),
                    format!("{}（{n}）", class_label(k)),
                    k == s.release,
                    p,
                    cx.listener(move |s, _, _, cx| {
                        s.sections.release = filter.clone();
                        s.sections.saved_limit = 40;
                        cx.notify()
                    }),
                ))
            }
            body = body.child(
                col()
                    .gap(px(6.))
                    .child(ink("发行类型", 13., p.fg_muted, false))
                    .child(row)
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(ink(
                                format!("{} / {} 张", filtered.len(), s.saved_rows.len()),
                                13.,
                                p.fg_muted,
                                false,
                            ))
                            .child(ink("按网易云标注", 13., p.fg_muted, false)),
                    ),
            )
        }
        if filtered.is_empty() {
            return body.child(ink(
                if !s.saved_rows.is_empty() {
                    "没有符合筛选条件的专辑"
                } else if albums {
                    "暂无收藏专辑"
                } else {
                    "暂无收藏歌手"
                },
                14.,
                p.fg,
                false,
            ));
        }
        body = body.child(self.entity_grid(
            &filtered[..filtered.len().min(s.saved_limit)],
            if albums { "album" } else { "artist" },
            width,
            p,
            cx,
        ));
        if filtered.len() > s.saved_limit {
            body = body.child(action(
                "ncm-saved-more",
                "显示更多",
                false,
                p,
                cx.listener(|s, _, _, cx| {
                    s.sections.saved_limit += 40;
                    cx.notify()
                }),
            ))
        }
        body
    }
    fn entity_grid(
        &self,
        cards: &[&Value],
        kind: &'static str,
        width: f32,
        p: &BohrPalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let people = kind == "people";
        let min = if people { 176. } else { 130. };
        let gap = if people { 18. } else { 16. };
        let columns = self.sections.grid_columns.clone();
        let n = columns.get().max(1);
        // Only avatars have a fixed size. For covers this is a thumbnail and icon size hint.
        let size = if people && width <= 640. { 88. } else { 104. };
        let mut grid = div()
            .w_full()
            .grid()
            .grid_cols(n)
            .items_start()
            .gap(px(gap));
        for card in cards {
            let v = (*card).clone();
            let id = format!("ncm-{kind}-{}", label(&v["id"]));
            let capture = v.clone();
            let mut tile = col()
                .id(SharedString::from(id.clone()))
                .w_full()
                .p(px(14.))
                .when(people, |d| d.items_center().min_h(px(212.)).pt(px(24.)))
                .gap(px(if people { 14. } else { 7. }))
                .rounded(px(if people { 16. } else { 12. }))
                .border_1()
                .border_color(p.card_border)
                .bg(p.card_bg)
                .cursor_pointer()
                .hover(|d| d.border_color(p.primary))
                .on_click(cx.listener(move |s, _, _, cx| {
                    let mut v = capture.clone();
                    match kind {
                        "album" => { s.remember_entity_origin();s.section_songs(NcmSongs::Album, v, cx) },
                        "artist" => s.stage(Stage::Artist, v, cx),
                        "people" if [2, 4, 6].contains(&v["userType"].as_i64().unwrap_or(0)) => {
                            v["linkedUserId"] = v["id"].clone();
                            if !v["artistId"].is_null() {
                                v["id"] = v["artistId"].clone()
                            }
                            s.stage(Stage::Artist, v, cx)
                        }
                        "people" => s.stage(Stage::User, v, cx),
                        _ => {
                            if s.sections.artist_collection() {
                                s.remember_entity_origin();
                            }
                            s.sections.songs = None;
                            s.open(v, cx)
                        }
                    }
                }))
                .child(art(
                    &v,
                    &[
                        "coverSource",
                        "cover",
                        "picUrlSource",
                        "picUrlSmall",
                        "picUrl",
                    ],
                    size,
                    if people { size / 2. } else { 8. },
                    if matches!(kind, "people" | "artist") {
                        "user"
                    } else {
                        "image"
                    },
                    p.primary_soft,
                    p.primary,
                    self.rt.as_deref(),
                ).when(!people, |d| d.w_full().h_auto().aspect_square()))
                .child(ink(caption(&v, "name", ""), 14., p.fg, true));
            if kind == "album" {
                if v["isExplicit"] == true {
                    tile = tile.child(ink("E", 12., p.fg_muted, true));
                }
                if classify(&v) != "__unclassified__" {
                    tile = tile.child(ink(class_label(classify(&v)), 12., p.fg_muted, false));
                }
            }
            grid = grid.child(audit(&id, tile))
        }
        // The sidebar can change the usable width without resizing the window.
        div()
            .w_full()
            .on_children_prepainted(move |bounds, window, _| {
                let available = bounds[0].size.width.as_f32();
                let count = ((available + gap) / (min + gap)).floor().max(1.) as u16;
                if count != n {
                    columns.set(count);
                    window.request_layout_retry();
                }
            })
            .child(grid)
    }
    pub(in crate::provider_library) fn social_view(
        &self,
        p: &BohrPalette,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(f) = self.sections.frames.last() else {
            return col();
        };
        let name = match f.kind {
            Stage::Follows => "关注",
            Stage::Followers => "粉丝",
            _ => caption(&f.entity, "name", ""),
        };
        // The scroll parent measures this direct child, not the overflowing grid.
        let mut page = col().w_full().pt(px(69.)).pb(px(100.)).gap(px(22.));
        if matches!(f.kind, Stage::User | Stage::Artist) {
            let is_user = f.kind == Stage::User;
            let size = if width < 800. { 132. } else { 168. };
            let title = if is_user {
                format!("{name} 的歌单")
            } else {
                name.into()
            };
            let desc = if is_user {
                format!("共 {} 个歌单", f.rows.len())
            } else {
                format!("{} 张专辑 · {} 个歌单", f.rows.len(), f.lists.len())
            };
            page = page
                .child(
                    row()
                        .px(px(4.))
                        .gap(px(28.))
                        .child(art(
                            &f.entity,
                            &["picUrlSource", "picUrl", "cover"],
                            size,
                            size / 2.,
                            "user",
                            p.primary_soft,
                            p.primary,
                            self.rt.as_deref(),
                        ))
                        .child(
                            col()
                                .gap(px(8.))
                                .child(ink(
                                    if is_user { "用户" } else { "歌手" },
                                    12.,
                                    p.fg_muted,
                                    true,
                                ))
                                .child(ink(title, 40., p.fg, true))
                                .child(ink(desc, 14., p.fg_muted, false)),
                        ),
                )
                .child(self.stage_tools(p, cx))
        } else {
            page = page.child(
                col()
                    .gap(px(8.))
                    .pt(px(8.))
                    .child(ink(name, 40., p.fg, true))
                    .child(ink(
                        format!("共 {} 人", f.rows.len()),
                        14.,
                        p.fg_muted,
                        false,
                    )),
            );
        }

        page.child(self.section_collection(p, width, cx))
    }
    pub(in crate::provider_library) fn section_collection(
        &self,
        p: &BohrPalette,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut page = col().w_full().gap(px(22.));
        let Some(f) = self.sections.frames.last() else { return page };
        let content = if f.kind == Stage::Artist && f.tab == Tab::Playlists {
            &f.lists
        } else {
            &f.rows
        };
        if f.busy {
            return page.child(ink("正在加载…", 14., p.fg_muted, false));
        }
        if !f.error.is_empty() {
            page = page.child(ink(&f.error, 14., p.fg, false)).child(action(
                "ncm-stage-retry",
                "重试",
                false,
                p,
                cx.listener(|s, _, _, cx| s.load_stage(cx)),
            ))
        }
        let kind = match f.kind {
            Stage::Follows | Stage::Followers => "people",
            Stage::Artist if f.tab == Tab::Albums => "album",
            _ => "playlist",
        };
        if content.is_empty() {
            return page.child(ink(
                match f.kind {
                    Stage::Follows | Stage::Followers => "暂无用户",
                    Stage::Artist if f.tab == Tab::Albums => "这个艺人目前没有可展示的专辑",
                    _ => "目前没有公开创建的歌单",
                },
                14.,
                p.fg_muted,
                false,
            ));
        }
        page.child(self.entity_grid(&content.iter().collect::<Vec<_>>(), kind, width, p, cx))
    }
    fn stage_tools(&self, p: &BohrPalette, cx: &mut Context<Self>) -> Div {
        let mut block = col().gap(px(12.));
        let Some(f) = self.sections.frames.last() else {
            return block;
        };
        if !f.intro.is_empty() {
            block = block.child(ink(&f.intro, 14., p.fg_muted, false))
        }
        if let Some(on) = f.followed {
            block = block.child(row().child(action(
                "ncm-stage-follow",
                if f.writing {
                    "处理中…"
                } else if on {
                    "取消关注"
                } else {
                    "关注"
                },
                on,
                p,
                cx.listener(|s, _, _, cx| s.follow_subject(cx)),
            )))
        }
        if f.kind == Stage::Artist {
            let mut tabs = row().flex_wrap().gap(px(8.));
            for (t, label) in [
                (Tab::Songs, "全部歌曲"),
                (Tab::Albums, "专辑"),
                (Tab::Playlists, "创建的歌单"),
            ] {
                tabs = tabs.child(action(
                    format!("ncm-artist-{t:?}"),
                    label,
                    t == f.tab,
                    p,
                    cx.listener(move |s, _, _, cx| s.artist_tab(t, cx)),
                ))
            }
            if self.echo.frame.is_some() && !f.busy && f.error.is_empty() {
                tabs = tabs.child(ink(
                    format!("{} 张专辑 · {} 个歌单", f.rows.len(), f.lists.len()),
                    13., p.fg_muted, false,
                ).ml(px(8.)));
            }
            block = block.child(tabs)
        }
        block
    }
    pub(in crate::provider_library) fn section_header(
        &self,
        p: &BohrPalette,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        match self.sections.songs.as_ref()? {
            NcmSongs::Artist => Some(self.stage_tools(p, cx)),
            _ => None,
        }
    }
}
