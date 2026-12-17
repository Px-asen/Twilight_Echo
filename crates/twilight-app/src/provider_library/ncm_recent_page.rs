//! A platform shortcut opens the same local listening history with its source
//! preselected. No online recent-play feed is queried.
use super::*;
use crate::provider_library::view::{audit, button, col, ink, row};
use gpui::{BoxShadow, Div, Hsla, SharedString, Window, point, rgba};
use twilight_ui::{BohrInput, BohrPalette, icons::prime_icon};
impl Library {
    pub(in crate::provider_library) fn find_recent_anchor(&mut self, cx: &mut Context<Self>) {
        self.recent_anchor = None;
        let Some((id, _)) = self.current.clone() else {
            return;
        };
        let Some(detail) = &self.detail else { return };
        let Some(lease) = &detail.scope else { return };
        let (rt, scope, order, token) = (
            lease.rt.clone(),
            lease.scope.clone(),
            detail.order.clone(),
            self.nav.clone(),
        );
        let expected = id.clone();
        let guard = token.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            rt.locate_browse_track(&scope, &id, &order, &token).await
        });
        cx.spawn(async move |weak, cx| {
            let result = job.await;
            let _ = weak.update(cx, |s, cx| {
                if !guard.load(Ordering::Acquire)
                    && s.current.as_ref().is_some_and(|(id, _)| id == &expected)
                {
                    s.recent_anchor = result.ok().and_then(Result::ok).flatten();
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(in crate::provider_library) fn locate_recent(&mut self, cx: &mut Context<Self>) {
        let Some(i) = self.recent_anchor else { return };
        let Some(d) = self.detail.as_ref() else {
            return;
        };
        if i >= d.total {
            return;
        }
        let list = d.list.clone();
        let h = list.viewport_bounds().size.height;
        list.scroll_to(gpui::ListOffset {
            item_ix: i + 1,
            offset_in_item: px(0.),
        });
        let off = list.scroll_px_offset_for_scrollbar();
        // Centre the row's slot (the painted row plus 4px; the look scales the row).
        let slot = px(twilight_ui::nova::row(64.) + 4.);
        list.set_offset_from_scrollbar(gpui::point(px(0.), off.y + (h - slot) * 0.5));
        self.fetch(i, false, cx);
        cx.notify();
    }
    pub(in crate::provider_library) fn reopen_recent(&mut self, keep_menu: bool, cx: &mut Context<Self>) {
        let Some(kind @ NcmSongs::Recent(_)) = self.sections.songs.clone() else {
            return;
        };
        if keep_menu
            && let Some(rt) = &self.rt
            && let Err(e) = rt.save_recent_view_preferences(&self.sections.recent)
        {
            tracing::warn!(error=%e,"recent view preferences not persisted");
        }
        self.section_songs(kind, json!({"id":"recent","name":"最近播放"}), cx);
        if keep_menu {
            self.menu = Menu::RecentFilters
        }
    }
    /// The history's filters. `look` carries the Echo page's colours (surface, hairline, ink,
    /// muted ink, accent, ink on accent, dark) when the panel opens from the Echo page; the panel
    /// then draws in its language and leaves closing to the Echo menu around it.
    pub(in crate::provider_library) fn recent_filter_panel(
        &self,
        p: &BohrPalette,
        look: Option<(Hsla, Hsla, Hsla, Hsla, Hsla, Hsla, bool)>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        use twilight_ui::{BohrSelect, SelectOption};
        let opt = &self.sections.recent;
        let muted = look.map_or(p.fg_muted, |l| l.3);
        let choose =
            |field: &'static str, title: &'static str, current: &str, opts: &[(&str, &str)]| {
                let a = cx.entity();
                let b = a.clone();
                let menu = BohrSelect::new(
                    format!("recent-sort-control-{field}"),
                    current.to_owned(),
                    opts.iter()
                        .map(|(id, name)| SelectOption::new((*id).to_owned(), (*name).to_owned()))
                        .collect(),
                )
                .settings_style()
                .w(px(160.))
                .open(self.recent_select == Some(field))
                .on_toggle(move |open, _, cx| {
                    a.update(cx, |s, cx| {
                        s.recent_select = open.then_some(field);
                        cx.notify();
                    })
                })
                .on_select(move |v, _, cx| {
                    b.update(cx, |s, cx| {
                        if field == "sort" {
                            s.sections.recent.sort = v.to_string();
                        } else {
                            s.sections.recent.descending = v.as_ref() == "desc";
                        }
                        s.recent_select = None;
                        s.reopen_recent(true, cx);
                    })
                });
                col()
                    .w(px(160.))
                    .gap(px(4.))
                    .child(ink(title, 12., muted, false))
                    .child(audit(&format!("recent-filter-{field}"), menu))
            };
        let sorts = choose(
            "sort",
            "排序",
            if opt.sort.is_empty() {
                "playlist"
            } else {
                &opt.sort
            },
            &[
                ("playlist", "歌单顺序"),
                ("title", "标题"),
                ("artist", "歌手"),
                ("album", "专辑"),
                ("trackNumber", "曲目号"),
                ("duration", "时长"),
                ("format", "格式"),
                ("sampleRate", "采样率"),
                ("addedAt", "加入时间"),
                ("lastPlayed", "最近播放"),
            ],
        );
        let dir = choose(
            "direction",
            "顺序",
            if opt.descending { "desc" } else { "asc" },
            &[("asc", "升序"), ("desc", "降序")],
        );
        let check = |field: &'static str, title: &'static str, on: bool| {
            let id = format!("ncm-recent-{field}");
            let toggle = cx.listener(move |s, _, _, cx| {
                if field == "dsd" {
                    s.sections.recent.dsd = !on
                } else {
                    s.sections.recent.lossless = !on
                };
                s.reopen_recent(true, cx);
            });
            if let Some((_, hair, fg, mute, accent, on_accent, dark)) = look {
                let rest = fg.opacity(if dark { 0.06 } else { 0.045 });
                return audit(
                    &id,
                    row()
                        .id(SharedString::from(id.clone()))
                        .role(gpui::Role::CheckBox)
                        .aria_toggled(on.into())
                        .aria_label(title)
                        .w(px(163.))
                        .h(px(38.))
                        .px(px(14.))
                        .gap(px(10.))
                        .rounded_full()
                        .bg(if on { accent } else { rest })
                        .border_1()
                        .border_color(if on { accent } else { hair })
                        .cursor_pointer()
                        .hover(move |v| v.bg(if on { accent.opacity(0.86) } else { accent.opacity(0.12) }))
                        .child(
                            row()
                                .size(px(16.))
                                .rounded_full()
                                .justify_center()
                                .border(px(1.5))
                                .border_color(if on { on_accent } else { mute })
                                .when(on, |v| v.bg(on_accent).child(gpui::div().size(px(6.)).rounded_full().bg(accent))),
                        )
                        .child(ink(title, 13., if on { on_accent } else { fg }, true))
                        .on_click(toggle),
                );
            }
            audit(
                &id,
                row()
                    .id(SharedString::from(id.clone()))
                    .w(px(160.))
                    .h(px(32.))
                    .px(px(9.))
                    .gap(px(6.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.card_border)
                    .cursor_pointer()
                    .child(
                        row()
                            .size(px(13.))
                            .rounded(px(3.))
                            .justify_center()
                            .border_1()
                            .border_color(if on { p.primary } else { p.card_border })
                            .when(on, |v| {
                                v.bg(p.primary)
                                    .child(prime_icon("check", px(9.), p.on_accent))
                            }),
                    )
                    .child(ink(title, 12., p.fg, false))
                    .on_click(toggle),
            )
        };
        let field = |key: &'static str, name: &'static str, value: &str| {
            let a = cx.entity();
            let input = BohrInput::new(format!("ncm-recent-input-{key}"), value.to_owned())
                .w(px(160.))
                .placeholder("全部")
                .commit_on_blur()
                .on_change(move |v, _, cx| {
                    a.update(cx, |s, cx| {
                        let o = &mut s.sections.recent;
                        match key {
                            "rate" => o.sample_rate = v,
                            "depth" => o.bit_depth = v,
                            "folder" => o.folder = v,
                            _ => o.provider = v,
                        };
                        s.reopen_recent(true, cx);
                    })
                });
            col()
                .w(px(160.))
                .gap(px(4.))
                .child(ink(name, 12., muted, false))
                .child(audit(&format!("recent-field-{key}"), input))
        };
        let panel = col().id("history-filter-panel").occlude();
        let (panel, heading, reset_bg, reset_fg) = match look {
            Some((lift, hair, fg, mute, accent, _, dark)) => (
                panel
                    .w(px(380.))
                    .p(px(18.))
                    .gap(px(14.))
                    .rounded(px(24.))
                    .bg(lift)
                    .border_1()
                    .border_color(hair)
                    .shadow(vec![BoxShadow {
                        color: gpui::hsla(0., 0., 0., if dark { 0.42 } else { 0.12 }),
                        offset: point(px(0.), px(18.)),
                        blur_radius: px(44.),
                        spread_radius: px(-10.),
                        inset: false,
                    }]),
                ink("筛选", 15., fg, true),
                if opt.filter_count() == 0 { rgba(0).into() } else { accent.opacity(if dark { 0.2 } else { 0.12 }) },
                if opt.filter_count() == 0 { mute.opacity(0.6) } else { accent },
            ),
            None => (
                panel
                    .w(px(360.))
                    .p(px(12.))
                    .gap(px(8.))
                    .rounded(px(14.))
                    .bg(p.card_bg)
                    .border_1()
                    .border_color(p.card_border)
                    .shadow_lg()
                    .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                        if s.recent_select.is_none() {
                            s.menu = Menu::None;
                            cx.notify();
                        }
                    })),
                ink("筛选器", 13., p.fg, true),
                rgba(0).into(),
                if opt.filter_count() == 0 { p.fg_muted.opacity(0.5) } else { p.primary },
            ),
        };
        panel
            .child(
                row()
                    .justify_between()
                    .child(heading)
                    .child(button(
                        "ncm-recent-reset",
                        "",
                        "重置",
                        if look.is_some() { 30. } else { 26. },
                        reset_bg,
                        reset_fg,
                        rgba(0).into(),
                        cx.listener(|s, _, _, cx| {
                            if s.sections.recent.filter_count() > 0 {
                                let q = std::mem::take(&mut s.sections.recent.text);
                                s.sections.recent =
                                    twilight_core::RecentViewOptions::history_defaults();
                                s.sections.recent.text = q;
                                s.reopen_recent(true, cx);
                            }
                        }),
                    )),
            )
            .child(row().justify_between().child(sorts).child(dir))
            .child(
                row()
                    .justify_between()
                    .child(check("lossless", "无损", opt.lossless))
                    .child(check("dsd", "DSD", opt.dsd)),
            )
            .child(
                row()
                    .justify_between()
                    .child(field("rate", "采样率", &opt.sample_rate))
                    .child(field("depth", "位深", &opt.bit_depth)),
            )
            .child(
                row()
                    .justify_between()
                    .child(field("folder", "文件夹", &opt.folder))
                    .child(field("provider", "来源", &opt.provider)),
            )
            .into_any_element()
    }
    pub(in crate::provider_library) fn recent_header(
        &self,
        source: &str,
        p: &BohrPalette,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let width = w.viewport_size().width.as_f32();
        let small = width <= 1000.;
        let total = self.detail.as_ref().map_or(0, |d| d.total);
        let seconds = self.detail.as_ref().map_or(0., |d| d.duration);
        let minutes = (seconds / 60.).round() as u64;
        let stats = if total == 0 {
            String::new()
        } else if seconds <= 0. {
            format!("{total} 首")
        } else if minutes == 0 {
            format!("{total} 首 · 不足 1 分钟")
        } else if minutes >= 60 {
            format!("{total} 首 · {} 小时 {} 分钟", minutes / 60, minutes % 60)
        } else {
            format!("{total} 首 · {minutes} 分钟")
        };
        let opt = &self.sections.recent;
        let opts = [
            (
                "local".to_owned(),
                "本地音乐".to_owned(),
                "pi pi-desktop".to_owned(),
            ),
            (
                "all".to_owned(),
                "全平台".to_owned(),
                "pi pi-bolt".to_owned(),
            ),
        ]
        .into_iter()
        .chain(self.recent_sources.iter().cloned())
        .collect::<Vec<_>>();
        let (_, name, icon) = opts
            .iter()
            .find(|(id, _, _)| id == source)
            .cloned()
            .unwrap_or_else(|| (source.into(), source.into(), "pi pi-cloud".into()));
        let e = cx.entity();
        let search = BohrInput::new("ncm-recent-query", opt.text.clone())
            .w(px(if small { 210. } else { 264. }))
            .placeholder("搜索歌曲、歌手、专辑或文件夹")
            .clearable(true)
            .prefix_prime_icon("search", 14.)
            .on_change(move |q, _, cx| {
                e.update(cx, |s, cx| {
                    s.sections.recent.text = q;
                    s.reopen_recent(false, cx)
                })
            });
        let controls = row()
            .flex_wrap()
            .gap(px(12.))
            .child(button(
                "stream-refresh",
                "refresh",
                "",
                36.,
                rgba(0).into(),
                p.fg_muted,
                rgba(0).into(),
                cx.listener(|s, _, _, cx| s.reopen_recent(false, cx)),
            ))
            .child({
                let mut anchor = gpui::div().relative().child(button(
                    "ncm-recent-source",
                    icon.split_whitespace()
                        .last()
                        .unwrap_or("bolt")
                        .trim_start_matches("pi-"),
                    &format!("{name}  ⌄"),
                    36.,
                    p.card_bg,
                    p.fg,
                    p.card_border,
                    cx.listener(|s, _, _, cx| {
                        s.menu = if s.menu == Menu::RecentSource {
                            Menu::None
                        } else {
                            Menu::RecentSource
                        };
                        cx.notify();
                    }),
                ));
                if self.menu == Menu::RecentSource {
                    let mut menu = col()
                        .id("recent-source-popup")
                        .occlude()
                        .w(px(158.))
                        .p(px(4.))
                        .gap(px(2.))
                        .rounded(px(12.))
                        .bg(p.card_bg)
                        .border_1()
                        .border_color(p.card_border)
                        .shadow_lg()
                        .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                            s.menu = Menu::None;
                            cx.notify();
                        }));
                    for (id, label, icon) in opts {
                        let on = id == source;
                        let key = format!("ncm-recent-{id}");
                        let glyph = icon
                            .split_whitespace()
                            .last()
                            .unwrap_or("cloud")
                            .trim_start_matches("pi-");
                        menu = menu.child(audit(
                            &key,
                            row()
                                .id(SharedString::from(key.clone()))
                                .w_full()
                                .h(px(32.))
                                .px(px(9.))
                                .gap(px(8.))
                                .rounded(px(7.))
                                .cursor_pointer()
                                .when(on, |v| v.bg(p.primary.opacity(0.09)))
                                .hover(|v| v.bg(p.primary.opacity(0.10)))
                                .child(prime_icon(
                                    glyph,
                                    px(13.),
                                    if on { p.primary } else { p.fg_muted },
                                ))
                                .child(
                                    ink(label, 13., if on { p.primary } else { p.fg }, true)
                                        .flex_1(),
                                )
                                .when(on, |v| v.child(prime_icon("check", px(12.), p.primary)))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    cx.stop_propagation();
                                    s.section_songs(
                                        NcmSongs::Recent(id.clone()),
                                        json!({"id":"recent","name":"最近播放"}),
                                        cx,
                                    );
                                })),
                        ));
                    }
                    anchor = anchor.child(
                        gpui::deferred(gpui::div().absolute().top(px(42.)).right_0().child(menu))
                            .with_priority(2),
                    );
                }
                anchor
            })
            .child({
                let active = opt.filter_count();
                let label = if active > 0 {
                    format!("筛选器  {active}  ⌄")
                } else {
                    "筛选器  ⌄".into()
                };
                let mut anchor = gpui::div().relative().child(button(
                    "ncm-recent-filter",
                    "filter",
                    &label,
                    36.,
                    p.card_bg,
                    p.fg,
                    p.card_border,
                    cx.listener(|s, _, _, cx| {
                        s.menu = if s.menu == Menu::RecentFilters {
                            Menu::None
                        } else {
                            Menu::RecentFilters
                        };
                        s.recent_select = None;
                        cx.notify();
                    }),
                ));
                if self.menu == Menu::RecentFilters {
                    let panel = self.recent_filter_panel(p, None, cx);
                    let placement = gpui::div().absolute().top(px(44.));
                    // In the stacked header the trigger is near the left edge; keep the whole panel on screen.
                    let placement = if small {
                        placement.left(px(-90.))
                    } else {
                        placement.right_0()
                    };
                    anchor = anchor.child(gpui::deferred(placement.child(panel)).with_priority(2));
                }
                anchor
            })
            .child(audit("ncm-recent-query", search));
        let title = col()
            .gap(px(10.))
            .child(
                row()
                    .gap(px(14.))
                    .child(ink("最近播放", (width*0.028).clamp(28.,36.), p.fg, true).font_weight(gpui::FontWeight::EXTRA_BOLD))
                    .child(ink(stats, 13., p.fg_muted, false)),
            )
            .when(!self.commands.recent_status.is_empty(), |title| title.child(
                audit("recent-selection-status", ink(&self.commands.recent_status,12.,p.fg_muted,false)
                    .max_w(px((width*0.52).min(620.))).line_height(px(16.8)).truncate())
            ))
            .child(
                row()
                    .gap(px(8.))
                    .when(total == 0, |d| d.opacity(0.4))
                    .child(button(
                        "stream-play-all",
                        "play",
                        "播放全部",
                        36.,
                        p.card_bg,
                        p.fg,
                        p.card_border,
                        cx.listener(|s, _, _, cx| s.play(0, false, false, cx)),
                    ))
                    .child(button(
                        "stream-shuffle",
                        "sort-alt",
                        "随机播放",
                        36.,
                        p.card_bg,
                        p.fg,
                        p.card_border,
                        cx.listener(|s, _, _, cx| {
                            if let Some(d) = &s.detail
                                && d.total > 0
                            {
                                s.play(
                                    (uuid::Uuid::new_v4().as_u128() % d.total as u128) as usize,
                                    true,
                                    false,
                                    cx,
                                )
                            }
                        }),
                    )),
            );
        let header = if small {
            col()
        } else {
            row().justify_between()
        }
        .gap(px(12.))
        .px(px(if width <= 640. { 10. } else { 32. }))
        .child(title)
        .child(controls);
        let root = col().w_full().pt(px(24.)).gap(px(20.)).child(header);
        if !self.error.is_empty() {
            return root.child(
                col()
                    .gap(px(12.))
                    .items_center()
                    .py(px(55.))
                    .child(ink(&self.error, 14., p.danger, false))
                    .child(button(
                        "recent-retry",
                        "refresh",
                        "重试",
                        34.,
                        p.card_bg,
                        p.fg,
                        p.card_border,
                        cx.listener(|s, _, _, cx| s.reopen_recent(false, cx)),
                    )),
            );
        }
        if total > 0 {
            let selecting=self.detail.as_ref().is_some_and(|d|d.selection.len()>0);
            return root.child(col().pt(px(16.))
                .when(selecting,|d|d.child(self.recent_selection_toolbar(p,w,cx)))
                .child(super::super::view::recent_table_head(p,width < 800.,selecting)));
        }
        let msg = if self.busy {
            "正在加载播放记录…"
        } else if opt.filter_count() > 0 || !opt.text.is_empty() {
            "没有匹配的歌曲"
        } else {
            "暂无播放记录"
        };
        root.child(
            col()
                .mt(px(8.))
                .w_full()
                .h(px((w.viewport_size().height.as_f32() - 320.).max(270.)))
                .min_h(px(270.))
                .items_center()
                .justify_center()
                .gap(px(15.))
                .rounded(px(18.))
                .bg(p.card_bg)
                .border_1()
                .border_color(p.card_border)
                .child(prime_icon("wave-pulse", px(37.), p.fg_muted))
                .child(ink(msg, 18., p.fg_muted, true))
                .child(ink(
                    "播放歌曲后，记录会显示在这里。",
                    14.,
                    p.fg_muted,
                    false,
                )),
        )
    }
}
