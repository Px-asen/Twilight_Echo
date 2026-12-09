use super::*;
use gpui::{AnyElement, Div, FontWeight, Role, SharedString, Window, div, px, relative};
use std::rc::Rc;
use twilight_ui::{ActiveThemeState, BohrInput, BohrPalette, BohrSelect, SelectOption};

pub(super) const CATEGORIES: [(&str, &str); 10] = [
    ("track_tags", "歌曲必要标签"),
    ("track_cover", "歌曲封面"),
    ("track_genre", "文件流派标签"),
    ("artist_identity", "歌手身份"),
    ("artist_name", "歌手规范名"),
    ("artist_image", "歌手头像"),
    ("artist_intro", "歌手简介"),
    ("album_identity", "专辑作品身份"),
    ("album_intro", "专辑作品简介"),
    ("release_identity", "具体发行与版本"),
];
const STATES: [(&str, &str); 7] = [
    ("ready", "可自动补全"),
    ("processing", "后台处理中"),
    ("review", "待身份复核"),
    ("unavailable", "资料源暂无内容"),
    ("blocked", "资料源未就绪"),
    ("failed", "查询失败，可重试"),
    ("manual", "需手动整理"),
];
fn name<'a>(list: &[(&str, &'a str)], key: &str) -> &'a str {
    list.iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| *v)
        .unwrap_or("")
}
fn n(v: &Value) -> usize {
    v.as_u64().unwrap_or(0) as usize
}
fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}
fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
fn row() -> Div {
    div().flex().items_center().min_w_0()
}
fn text(value: impl Into<String>, size: f32, p: &BohrPalette, muted: bool) -> Div {
    div()
        .text_size(px(size))
        .line_height(px(size * 1.55))
        .text_color(if muted { p.neutral_500 } else { p.neutral_900 })
        .child(value.into())
}
fn audit(id: &str, element: impl IntoElement) -> Div {
    let id = format!("health-{id}");
    div()
        .flex()
        .min_w_0()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(id.clone(), b, cx))
        .child(element)
}
fn button(
    id: &str,
    title: impl Into<String>,
    enabled: bool,
    primary: bool,
    p: &BohrPalette,
    cx: &Context<Panel>,
    f: impl Fn(&mut Panel, &mut Window, &mut Context<Panel>) + 'static,
) -> AnyElement {
    let f = Rc::new(f);
    let key = f.clone();
    let title = title.into();
    let summary = matches!(id, "records" | "coverage");
    audit(
        id,
        div()
            .id(SharedString::from(format!("health-{id}")))
            .role(Role::Button)
            .aria_label(title.clone())
            .aria_disabled(!enabled)
            .px(px(10.))
            .py(px(7.))
            .border_1()
            .border_color(if primary {
                gpui::transparent_black()
            } else {
                p.card_border
            })
            .rounded(px(7.))
            .bg(if primary { p.primary } else { p.card_bg })
            .text_color(if primary { p.on_accent } else { p.neutral_900 })
            .text_size(px(12.))
            .line_height(px(18.6))
            .when(primary, |d| d.font_weight(FontWeight::SEMIBOLD))
            .when(summary, |d| {
                d.p_0()
                    .border_0()
                    .bg(gpui::transparent_black())
                    .text_color(p.neutral_500)
                    .text_size(px(13.))
                    .line_height(px(20.15))
            })
            .when(!enabled, |d| d.opacity(0.45))
            .when(enabled, |d| {
                d.tab_index(0)
                    .cursor_pointer()
                    .hover({
                        let bg = if primary { p.primary_hover } else { p.hover_bg };
                        move |d| d.bg(bg)
                    })
                    .on_click(cx.listener(move |s, _, w, cx| f(s, w, cx)))
                    .on_key_down(cx.listener(move |s, e: &gpui::KeyDownEvent, w, cx| {
                        if !e.is_held && matches!(e.keystroke.key.as_str(), "enter" | "space") {
                            key(s, w, cx);
                            w.prevent_default();
                            cx.stop_propagation();
                        }
                    }))
            })
            .child(title),
    )
    .into_any_element()
}
impl Panel {
    fn select(
        &self,
        id: &str,
        value: String,
        options: Vec<SelectOption>,
        p: &BohrPalette,
        cx: &Context<Self>,
        f: impl Fn(&mut Self, String, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let open = self.menu == id;
        let toggle = cx.weak_entity();
        let selected = toggle.clone();
        let key = id.to_string();
        audit(
            id,
            BohrSelect::new(
                SharedString::from(format!("health-select-{id}")),
                value,
                options,
            )
            .open(open)
            .inline_metrics(34., 12.)
            .min_w(px(126.))
            .max_w(px(200.))
            .bg(p.card_bg)
            .on_toggle(move |open, _, cx| {
                let _ = toggle.update(cx, |s, cx| {
                    s.menu = if open { key.clone() } else { String::new() };
                    cx.notify();
                });
            })
            .on_select(move |v, _, cx| {
                let _ = selected.update(cx, |s, cx| {
                    s.menu.clear();
                    f(s, v.to_string(), cx);
                    cx.notify();
                });
            }),
        )
        .into_any_element()
    }
    fn identity_view(&self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let actions = self.actions.clone();
        let send = Rc::new(move |intent| {
            actions.dispatch(&DialogsAction::M1Maintenance(
                MaintenanceDialogAction::HealthIdentity(intent),
            ))
        });
        crate::album_rating::entity_identity(
            &self.identity,
            None,
            "health-identity-",
            true,
            send,
            &self.scroll,
            w,
            cx,
        )
    }
    fn compact_inbox(&self, p: &BohrPalette, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut body = col();
        let total = n(&self.inbox["total"]);
        if self.inbox.is_null() {
            body = body.child(text("正在读取待确认条目…", 13., p, true));
        } else if total == 0 {
            body = body.child(
                col()
                    .items_center()
                    .px(px(16.))
                    .py(px(40.))
                    .child(div().mb(px(14.)).child(twilight_ui::icons::prime_icon(
                        "check",
                        px(22.),
                        p.neutral_500,
                    )))
                    .child(
                        text("暂时没有需要你决定的事", 15., p, false)
                            .font_weight(FontWeight::MEDIUM)
                            .line_height(px(18.75)),
                    )
                    .child(text("没有头像或简介，不影响听歌。", 13., p, true).mt(px(4.))),
            );
        } else {
            body = body.child(text(format!("{total} 个条目待确认"), 13., p, true));
            for (i, item) in list(&self.inbox["items"]).iter().enumerate() {
                let id = s(&item["entityId"]).to_owned();
                let active = self.identity_entity.as_ref() == Some(&id) && self.selected.is_null();
                let title = s(&item["name"]);
                let kind = match s(&item["kind"]) {
                    "artist" => "人物",
                    "album_project" => "专辑作品",
                    "release" => "具体发行",
                    _ => "录音",
                };
                let mut item_view = col()
                    .py(px(12.))
                    .border_b_1()
                    .border_color(p.card_border)
                    .child(
                        row()
                            .gap(px(12.))
                            .child(
                                div()
                                    .size(px(38.))
                                    .rounded(px(9.))
                                    .bg(p.subtle_bg)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(title.chars().next().unwrap_or('♪').to_string()),
                            )
                            .child(
                                col()
                                    .flex_1()
                                    .child(
                                        text(title, 14., p, false)
                                            .font_weight(FontWeight::SEMIBOLD),
                                    )
                                    .child(text(
                                        format!(
                                            "{kind} · {} · {} 个候选",
                                            s(&item["subtitle"]),
                                            n(&item["candidateCount"])
                                        ),
                                        12.,
                                        p,
                                        true,
                                    )),
                            )
                            .child(button(
                                &format!("inbox-{i}"),
                                if active {
                                    "收起候选"
                                } else {
                                    "查看候选"
                                },
                                true,
                                false,
                                p,
                                cx,
                                move |s, _, cx| {
                                    s.close_detail();
                                    if !active {
                                        s.load_identity(id.clone(), cx);
                                    }
                                    cx.notify();
                                },
                            )),
                    );
                if active {
                    item_view = item_view.child(self.identity_view(w, cx));
                }
                body = body.child(item_view);
            }
            if total > 6 {
                body = body.child(
                    row()
                        .gap(px(12.))
                        .justify_center()
                        .py(px(12.))
                        .child(button(
                            "inbox-prev",
                            "上一页条目",
                            self.inbox_offset > 0,
                            false,
                            p,
                            cx,
                            |s, _, cx| {
                                s.inbox_offset = s.inbox_offset.saturating_sub(6);
                                s.read_inbox(cx);
                            },
                        ))
                        .child(text(
                            format!(
                                "{}–{} / {total}",
                                self.inbox_offset + 1,
                                self.inbox_offset + list(&self.inbox["items"]).len()
                            ),
                            12.,
                            p,
                            true,
                        ))
                        .child(button(
                            "inbox-next",
                            "下一页条目",
                            self.inbox_offset + 6 < total,
                            false,
                            p,
                            cx,
                            |s, _, cx| {
                                s.inbox_offset += 6;
                                s.read_inbox(cx);
                            },
                        )),
                )
            }
        }
        body.into_any_element()
    }
    fn coverage_view(&self, p: &BohrPalette, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let report = &self.snapshot["report"];
        let busy = self.working();
        let mut body = col().pt(px(16.));
        body = body.child(
            row()
                .justify_between()
                .gap(px(12.))
                .mb(px(10.))
                .child(text(
                    "按资料字段统计；同一条目可能缺少多项资料。",
                    13.,
                    p,
                    true,
                ))
                .child(button(
                    "refresh",
                    "重新检查",
                    !busy,
                    false,
                    p,
                    cx,
                    |s, _, cx| s.read("start", json!({}), cx),
                )),
        );
        if report.is_null() {
            return body.into_any_element();
        }
        let mut shortcuts = row().flex_wrap().gap(px(6.)).mb(px(12.));
        for (key, title) in STATES {
            let count = n(&report["states"][key]);
            if count > 0 {
                shortcuts = shortcuts.child(button(
                    &format!("state-{key}"),
                    format!("{title} {count}"),
                    true,
                    false,
                    p,
                    cx,
                    move |s, _, cx| s.show_findings(String::new(), key.into(), cx),
                ));
            }
        }
        body = body.child(shortcuts).child(
            text(
                format!(
                    "{} 检查 · 补充资料会联网查询；手动介绍、图片与隐藏选择优先。",
                    report["checkedAt"]
                        .as_i64()
                        .and_then(chrono::DateTime::from_timestamp_millis)
                        .map(|t| t
                            .with_timezone(&chrono::Local)
                            .format("%Y/%m/%d %H:%M:%S")
                            .to_string())
                        .unwrap_or_default()
                ),
                12.,
                p,
                true,
            )
            .mb(px(18.)),
        );
        if self.snapshot["outdated"] == true && !busy {
            body = body.child(
                text(
                    "曲库或资料已更新，重新检查可查看最新覆盖情况。",
                    12.,
                    p,
                    true,
                )
                .mb(px(12.)),
            );
        }
        let narrow = w.viewport_size().width.as_f32() <= 640.;
        for (title, note, keys) in [
            (
                "歌手资料",
                "包含本地与已入库流媒体歌手",
                &[
                    "artist_identity",
                    "artist_name",
                    "artist_image",
                    "artist_intro",
                ][..],
            ),
            (
                "专辑与版本",
                "作品简介与具体发行分别检查",
                &["album_identity", "album_intro", "release_identity"][..],
            ),
            (
                "本地歌曲",
                "检查文件已有标签，不自动改写音频文件",
                &["track_tags", "track_cover", "track_genre"][..],
            ),
        ] {
            let mut grid = row().flex_wrap().items_stretch().gap(px(8.));
            for key in keys {
                let metric = &report["metrics"][*key];
                let missing = n(&metric["missing"]);
                let total = n(&metric["total"]);
                let present = n(&metric["present"]);
                let hidden = n(&metric["hidden"]);
                let repair = n(&metric["repairable"]);
                let key = key.to_string();
                let chosen = self.category == key;
                let picked = key.clone();
                let keyboard = key.clone();
                let mut footer = format!("已有 {present} / {total}");
                if hidden > 0 {
                    footer.push_str(&format!(" · 已隐藏 {hidden}"));
                }
                if repair > 0 {
                    footer.push_str(&format!(" · 可处理 {repair}"));
                }
                let card = col()
                    .id(SharedString::from(format!("health-metric-{key}")))
                    .role(Role::Button)
                    .tab_index(0)
                    .w_full()
                    .px(px(14.))
                    .py(px(12.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(if chosen { p.primary } else { p.card_border })
                    .bg(if chosen {
                        p.primary.opacity(0.07)
                    } else {
                        p.card_bg
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.show_findings(picked.clone(), String::new(), cx)
                    }))
                    .on_key_down(cx.listener(move |s, e: &gpui::KeyDownEvent, w, cx| {
                        if !e.is_held && matches!(e.keystroke.key.as_str(), "enter" | "space") {
                            s.show_findings(keyboard.clone(), String::new(), cx);
                            w.prevent_default();
                            cx.stop_propagation();
                        }
                    }))
                    .child(
                        row()
                            .justify_between()
                            .gap(px(8.))
                            .child(
                                text(name(&CATEGORIES, &key), 13., p, false)
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(text(
                                if missing > 0 {
                                    format!("缺 {missing} 项")
                                } else {
                                    "无缺项".into()
                                },
                                12.,
                                p,
                                true,
                            )),
                    )
                    .child(
                        div()
                            .h(px(3.))
                            .my(px(8.5))
                            .rounded(px(2.))
                            .bg(p.neutral_500.opacity(0.14))
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(if total > 0 {
                                        (present + hidden) as f32 / total as f32
                                    } else {
                                        0.
                                    }))
                                    .bg(p.neutral_500),
                            ),
                    )
                    .child(text(footer, 12., p, true));
                grid = grid.child(
                    div()
                        .w(if narrow { relative(1.) } else { relative(0.49) })
                        .flex_grow(1.)
                        .child(audit(&format!("metric-{key}"), card)),
                );
            }
            body = body.child(
                col()
                    .mb(px(18.))
                    .child(
                        row()
                            .when(narrow, |d| d.flex_col().items_start())
                            .gap(px(if narrow { 1. } else { 10. }))
                            .mb(px(8.))
                            .child(text(title, 14., p, false).font_weight(FontWeight::SEMIBOLD))
                            .child(text(note, 12., p, true)),
                    )
                    .child(grid),
            );
        }
        let repairable =
            !self.category.is_empty() && n(&report["metrics"][&self.category]["repairable"]) > 0;
        let mut heading = row().justify_between().gap(px(12.)).mb(px(10.)).child(
            text(
                format!("缺项明细 {} 项", n(&self.page["total"])),
                14.,
                p,
                false,
            )
            .font_weight(FontWeight::SEMIBOLD),
        );
        if repairable {
            heading = heading.child(button(
                "repair-category",
                "补全此类缺项",
                !busy && self.snapshot["phase"] == "ready",
                false,
                p,
                cx,
                |s, _, cx| {
                    s.read(
                        "repair",
                        json!({"id":s.snapshot["report"]["id"],"category":s.category}),
                        cx,
                    )
                },
            ));
        }
        let categories = std::iter::once(SelectOption::new("", "全部项目"))
            .chain(CATEGORIES.into_iter().map(|(k, v)| SelectOption::new(k, v)))
            .collect();
        let states =
            std::iter::once(SelectOption::new("", "全部状态"))
                .chain(STATES.into_iter().map(|(k, v)| {
                    SelectOption::new(k, format!("{v} · {}", n(&report["states"][k])))
                }))
                .collect();
        body = body
            .child(audit(
                "findings",
                heading
                    .id("health-findings-anchor")
                    .anchor_scroll(Some(self.findings_anchor.clone())),
            ))
            .child(
                row()
                    .flex_wrap()
                    .gap(px(12.))
                    .mb(px(8.))
                    .child(
                        row()
                            .gap(px(7.))
                            .child(text("检查项目", 12., p, false))
                            .child(self.select(
                                "category",
                                self.category.clone(),
                                categories,
                                p,
                                cx,
                                |s, v, cx| s.show_findings(v, s.filter.clone(), cx),
                            )),
                    )
                    .child(
                        row()
                            .gap(px(7.))
                            .child(text("处理状态", 12., p, false))
                            .child(self.select(
                                "filter",
                                self.filter.clone(),
                                states,
                                p,
                                cx,
                                |s, v, cx| s.show_findings(s.category.clone(), v, cx),
                            )),
                    ),
            );
        if self.filter == "blocked" {
            body=body.child(text("请在设置 → 曲库管理检查音乐资料源、部署授权与账号状态。公共服务配置由应用部署方提供，用户不需要自己申请公共服务密钥。",13.,p,true).py(px(12.)));
        }
        if !self.page.is_null() && n(&self.page["total"]) == 0 {
            body = body.child(text("当前筛选没有缺项。", 13., p, true).py(px(12.)));
        }
        for (i, issue) in list(&self.page["items"]).iter().enumerate() {
            let entity = !issue["entity"].is_null();
            let value = issue.clone();
            let state = s(&issue["state"]);
            let mut actions = col().items_end().gap(px(8.));
            actions = actions.child(
                text(name(&STATES, state), 11., p, true)
                    .px(px(7.))
                    .py(px(2.))
                    .rounded(px(4.))
                    .bg(p.neutral_500.opacity(0.09)),
            );
            if entity {
                actions = actions.child(button(
                    &format!("inspect-{i}"),
                    if state == "review" {
                        "核对身份"
                    } else {
                        "查看与补充"
                    },
                    true,
                    false,
                    p,
                    cx,
                    move |s, _, cx| s.inspect(value.clone(), cx),
                ));
            } else {
                if issue["category"] == "track_genre" {
                    actions = actions.child(button(
                        &format!("genre-{i}"),
                        "整理流派",
                        true,
                        false,
                        p,
                        cx,
                        |s, _, _| {
                            s.actions.dispatch(&DialogsAction::M1Maintenance(
                                MaintenanceDialogAction::SetInboxSection("genres".into()),
                            ))
                        },
                    ));
                }
                let id = s(&issue["track"]["id"]).to_owned();
                let revision = report["libraryRevision"].as_i64().unwrap_or(0);
                actions = actions.child(button(
                    &format!("tags-{i}"),
                    "预览并编辑标签",
                    true,
                    false,
                    p,
                    cx,
                    move |s, _, _| {
                        s.actions.dispatch(&DialogsAction::M1Maintenance(
                            MaintenanceDialogAction::HealthTrack(id.clone(), revision),
                        ))
                    },
                ));
            }
            body = body.child(
                row()
                    .when(narrow, |d| d.flex_col().items_start())
                    .gap(px(14.))
                    .py(px(13.))
                    .border_b_1()
                    .border_color(p.card_border)
                    .child(
                        col()
                            .flex_1()
                            .child(
                                text(s(&issue["title"]), 13., p, false)
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(text(
                                format!(
                                    "{} · {}",
                                    s(&issue["subtitle"]),
                                    name(&CATEGORIES, s(&issue["category"]))
                                ),
                                12.,
                                p,
                                true,
                            ))
                            .child(text(s(&issue["reason"]), 12., p, false).mt(px(4.))),
                    )
                    .child(actions),
            );
        }
        let total = n(&self.page["total"]);
        if total > 20 {
            body = body.child(
                row()
                    .justify_center()
                    .gap(px(12.))
                    .py(px(14.))
                    .child(button(
                        "previous",
                        "上一页",
                        self.offset > 0,
                        false,
                        p,
                        cx,
                        |s, _, cx| {
                            s.offset = s.offset.saturating_sub(20);
                            s.read_page(cx);
                        },
                    ))
                    .child(text(
                        format!(
                            "{}–{} / {total}",
                            self.offset + 1,
                            self.offset + list(&self.page["items"]).len()
                        ),
                        13.,
                        p,
                        true,
                    ))
                    .child(button(
                        "next",
                        "下一页",
                        self.offset + 20 < total,
                        false,
                        p,
                        cx,
                        |s, _, cx| {
                            s.offset += 20;
                            s.read_page(cx);
                        },
                    )),
            )
        }
        if !self.selected.is_null() {
            body = body.child(self.detail_view(p, w, cx));
        }
        body.into_any_element()
    }
    fn detail_view(&self, p: &BohrPalette, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut body = col()
            .id("health-detail-anchor")
            .w_full()
            .anchor_scroll(Some(self.detail_anchor.clone()))
            .p(px(14.))
            .mt(px(16.))
            .border_1()
            .border_color(p.card_border)
            .rounded(px(10.));
        body = body.child(
            row()
                .justify_between()
                .gap(px(12.))
                .child(
                    text(
                        format!(
                            "{} · {}",
                            s(&self.selected["title"]),
                            name(&CATEGORIES, s(&self.selected["category"]))
                        ),
                        14.,
                        p,
                        false,
                    )
                    .font_weight(FontWeight::SEMIBOLD),
                )
                .child(button(
                    "close-detail",
                    "收起条目",
                    true,
                    false,
                    p,
                    cx,
                    |s, _, cx| {
                        s.close_detail();
                        cx.notify();
                    },
                )),
        );
        if self.selected["state"] == "review" {
            body = body.child(self.identity_view(w, cx));
        }
        if !self.detail_error.is_empty() {
            body = body.child(text(&self.detail_error, 13., p, false).text_color(p.danger));
        }
        if self.detail_busy {
            body = body.child(text("正在读取条目资料…", 13., p, true));
        }
        if !self.detail.is_null() {
            body = body.child(
                text(
                    self.detail["introduction"]["value"].as_str().unwrap_or(
                        "当前没有可展示的简介。可以手动填写，也可在确认身份后使用自动补全。",
                    ),
                    13.,
                    p,
                    false,
                )
                .my(px(14.)),
            );
            body = body.child(self.editor_view(p, cx));
        }
        audit("detail", body).into_any_element()
    }
    fn editor_view(&self, p: &BohrPalette, cx: &mut Context<Self>) -> AnyElement {
        let mut body = col().gap(px(10.));
        let saving = self.draft.as_ref().is_some_and(|d| d.saving);
        let enabled = !self.detail_busy && !saving;
        if let Some(d) = &self.draft {
            if d.operation == "text" && d.mode == "value" {
                let weak = cx.weak_entity();
                let input = BohrInput::new("health-intro-input", d.value.clone())
                    .multiline(7)
                    .max_length(20_000)
                    .row_metrics(24.5, 10.)
                    .w_full()
                    .disabled(saving)
                    .placeholder("填写自己的介绍；保存后优先显示，不会被后台补全覆盖。")
                    .on_change(move |v, _, cx| {
                        let _ = weak.update(cx, |s, cx| {
                            if let Some(d) = &mut s.draft {
                                d.value = v;
                            }
                            cx.notify();
                        });
                    });
                body = body
                    .child(text("手动介绍", 13., p, false))
                    .child(audit("intro-input", input));
                body = body.child(
                    row()
                        .justify_between()
                        .child(
                            row()
                                .gap(px(8.))
                                .child(text("介绍语言", 13., p, false))
                                .child(self.select(
                                    "language",
                                    d.language.clone(),
                                    vec![
                                        SelectOption::new("zh-Hans", "简体中文"),
                                        SelectOption::new("zh-Hant", "繁體中文"),
                                        SelectOption::new("en", "English"),
                                    ],
                                    p,
                                    cx,
                                    |s, v, _| {
                                        if let Some(d) = &mut s.draft {
                                            d.language = v;
                                        }
                                    },
                                )),
                        )
                        .child(text(
                            format!("{} / 20,000", d.value.encode_utf16().count()),
                            13.,
                            p,
                            true,
                        )),
                );
            } else if d.operation == "text" {
                body=body.child(text(if d.mode=="clear"{"清空后不再显示自动或历史介绍。以后可用“恢复自动”重新显示已有资料。"}else{"移除手动介绍或清空标记，重新显示已有自动或历史资料。此操作不会发起联网查询。"},13.,p,true));
            } else if d.operation == "artwork" {
                if let Some(image) = &d.preview {
                    body = body.child(
                        gpui::img(image.clone())
                            .w(px(144.))
                            .h(px(d
                                .image
                                .as_ref()
                                .map(|b| (144. * b.height() as f32 / b.width() as f32).min(180.))
                                .unwrap_or(144.)))
                            .object_fit(gpui::ObjectFit::Contain)
                            .rounded(px(8.)),
                    );
                } else {
                    body = body.child(text(
                        if saving {
                            "正在读取图片…"
                        } else if d.mode == "clear" {
                            "隐藏自动和手工资料图片。以后可恢复自动图片。"
                        } else {
                            "移除手工图片或隐藏标记，重新显示已有自动图片，不发起联网查询。"
                        },
                        13.,
                        p,
                        true,
                    ));
                }
            }
            let stale = self.detail["revision"].as_i64() != Some(d.revision);
            if stale {
                body = body
                    .child(text(
                        "资料已重新读取。请核对上方最新内容；草稿不会自动覆盖它。",
                        13.,
                        p,
                        true,
                    ))
                    .child(button(
                        "accept-latest",
                        "已核对最新资料，保留草稿",
                        enabled,
                        false,
                        p,
                        cx,
                        |s, _, cx| {
                            if let Some(d) = &mut s.draft {
                                d.revision = s.detail["revision"].as_i64().unwrap_or(0);
                            }
                            cx.notify();
                        },
                    ));
            }
            let valid = d.operation != "text" || d.mode != "value" || !d.value.trim().is_empty();
            let label = if saving {
                "正在保存…"
            } else {
                match (d.operation, d.mode) {
                    ("source", _) => "保存资料源首选",
                    ("text", "value") => "保存介绍",
                    ("text", "clear") => "确认清空",
                    ("text", _) => "确认恢复自动",
                    ("artwork", "clear") => "确认隐藏",
                    ("artwork", "reset") => "确认恢复自动图片",
                    _ => "保存图片",
                }
            };
            body = body.child(
                row()
                    .gap(px(10.))
                    .child(button(
                        "save",
                        label,
                        enabled && !stale && valid,
                        true,
                        p,
                        cx,
                        |s, _, cx| s.save(cx),
                    ))
                    .child(button(
                        "cancel-edit",
                        "取消",
                        !saving,
                        false,
                        p,
                        cx,
                        |s, _, cx| {
                            s.draft = None;
                            s.detail_error.clear();
                            cx.notify();
                        },
                    )),
            );
        } else {
            let mut actions = row()
                .flex_wrap()
                .gap(px(10.))
                .child(button(
                    "edit-intro",
                    "编辑介绍",
                    enabled,
                    false,
                    p,
                    cx,
                    |s, _, cx| s.begin("text", "value", cx),
                ))
                .child(button(
                    "hide-intro",
                    "清空介绍",
                    enabled,
                    false,
                    p,
                    cx,
                    |s, _, cx| s.begin("text", "clear", cx),
                ));
            if !self.detail["override"].is_null() {
                actions = actions.child(button(
                    "reset-intro",
                    "恢复自动",
                    enabled,
                    false,
                    p,
                    cx,
                    |s, _, cx| s.begin("text", "reset", cx),
                ));
            }
            body = body.child(actions);
        }
        if self.draft.as_ref().is_none_or(|d| d.operation == "source") {
            let current = self
                .draft
                .as_ref()
                .and_then(|d| d.provider.as_deref())
                .or_else(|| self.detail["sourcePreference"]["provider"].as_str())
                .unwrap_or("");
            let mut options = vec![SelectOption::new("", "自动选择")];
            for source in list(&self.detail["sourceOptions"]) {
                if let Some(v) = source.as_str() {
                    options.push(SelectOption::new(v, v.trim_start_matches("platform.")));
                }
            }
            body = body.child(
                row()
                    .flex_wrap()
                    .gap(px(10.))
                    .child(text("介绍资料源", 13., p, false))
                    .child(
                        self.select("source", current.into(), options, p, cx, |s, v, cx| {
                            if s.draft.is_none() {
                                s.begin("source", "value", cx);
                            }
                            if let Some(d) = &mut s.draft {
                                d.provider = (!v.is_empty()).then_some(v);
                            }
                        }),
                    ),
            );
            if self.detail["sourcePreference"]["available"] == false {
                body = body.child(text(
                    "首选资料源当前没有可用介绍，已使用其他可用资料。首选仍保留。",
                    13.,
                    p,
                    true,
                ));
            }
        }
        if self.draft.is_none() {
            let mut art = row()
                .flex_wrap()
                .gap(px(10.))
                .mt(px(12.))
                .child(button(
                    "pick-image",
                    if self.detail["manualArtwork"].is_null() {
                        "添加资料图片"
                    } else {
                        "替换资料图片"
                    },
                    enabled,
                    false,
                    p,
                    cx,
                    |s, _, cx| s.pick_image(cx),
                ))
                .child(text("静态 PNG、JPEG、WebP，最大 2 MiB", 12., p, true))
                .child(button(
                    "hide-image",
                    "隐藏资料图片",
                    enabled,
                    false,
                    p,
                    cx,
                    |s, _, cx| s.begin("artwork", "clear", cx),
                ));
            if !self.detail["artworkOverride"].is_null() {
                art = art.child(button(
                    "reset-image",
                    "恢复自动图片",
                    enabled,
                    false,
                    p,
                    cx,
                    |s, _, cx| s.begin("artwork", "reset", cx),
                ));
            }
            body = body.child(art);
        }
        if !self.notice.is_empty() {
            body = body.child(text(&self.notice, 13., p, true));
        }
        body.into_any_element()
    }
    fn records_view(&self, _p: &BohrPalette, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut model = self.archive.clone();
        if !model.review.is_empty() {
            model.identity = Some(Box::new(self.identity.clone()));
        }
        let actions = self.actions.clone();
        let bus = DialogsActions::with_handler(move |action| {
            if let DialogsAction::Archive(_, action) = action {
                actions.dispatch(&DialogsAction::M1Maintenance(
                    MaintenanceDialogAction::HealthArchive(action.clone()),
                ));
            }
        });
        crate::dialogs::task_archive::embedded_records(&model, bus, &self.scroll, w, cx)
    }
}
impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(detail) = self.scroll_target {
            if (detail && !self.detail_busy) || (!detail && !self.page.is_null()) {
                if detail {
                    self.detail_anchor.scroll_to(w, cx);
                } else {
                    self.findings_anchor.scroll_to(w, cx);
                }
                self.scroll_target = None;
            }
        }
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let busy = self.working();
        let narrow = w.viewport_size().width.as_f32() <= 640.;
        let activity = match s(&self.snapshot["phase"]) {
            "scanning" => "正在检查可补充的资料…",
            "repairing" => "正在后台补充资料，可以继续听歌",
            _ if self.snapshot["repair"]["stage"] == "completed" => "本轮查询已结束",
            _ => "只补充可用资料，保留手动修改",
        };
        let mut status = col();
        if !self.snapshot["report"].is_null() {
            status = status.child(text(
                format!(
                    "{} 首本地歌曲",
                    n(&self.snapshot["report"]["totals"]["tracks"])
                ),
                13.,
                &p,
                true,
            ));
        }
        status = status.child(
            row()
                .gap(px(10.))
                .mt(px(5.))
                .child(div().size(px(7.)).rounded_full().bg(p.neutral_500))
                .child(text(activity, 13., &p, true)),
        );
        let mut body = col()
            .w_full()
            .pr(px(4.))
            .pb(px(4.))
            .text_size(px(13.))
            .line_height(px(20.15))
            .text_color(p.neutral_900)
            .child(
                row()
                    .when(narrow, |d| d.flex_col().items_start())
                    .justify_between()
                    .gap(px(if narrow { 8. } else { 20. }))
                    .pt(px(2.))
                    .pb(px(18.))
                    .child(status)
                    .child(button(
                        "complete",
                        if self.snapshot["phase"] == "repairing" {
                            "补充中…"
                        } else {
                            "补充资料"
                        },
                        !busy,
                        true,
                        &p,
                        cx,
                        |s, _, cx| s.read("repair", json!({"refresh":true}), cx),
                    )),
            );
        let error = if self.error.is_empty() {
            s(&self.snapshot["error"])
        } else {
            &self.error
        };
        if !error.is_empty() {
            body = body.child(text(error, 13., &p, false).text_color(p.danger));
        }
        if n(&self.snapshot["repair"]["errors"]) > 0 {
            body = body.child(
                text(
                    format!(
                        "{} 项查询未能提交：{}",
                        n(&self.snapshot["repair"]["errors"]),
                        s(&self.snapshot["repair"]["lastError"])
                    ),
                    13.,
                    &p,
                    false,
                )
                .text_color(p.danger),
            );
        }
        body = body.child(self.compact_inbox(&p, w, cx));
        let mut records = col()
            .border_t_1()
            .border_color(p.card_border)
            .py(px(14.))
            .child(button(
                "records",
                if self.records {
                    "▾ 处理记录"
                } else {
                    "▸ 处理记录"
                },
                true,
                false,
                &p,
                cx,
                |s, _, cx| {
                    s.records = !s.records;
                    if s.records {
                        s.read_archive(cx);
                    }
                    cx.notify();
                },
            ));
        if self.records {
            records = records.child(self.records_view(&p, w, cx));
        }
        body = body.child(records);
        let mut coverage = col()
            .border_t_1()
            .border_color(p.card_border)
            .py(px(14.))
            .child(button(
                "coverage",
                if self.coverage {
                    "▾ 资料覆盖明细"
                } else {
                    "▸ 资料覆盖明细"
                },
                true,
                false,
                &p,
                cx,
                |s, _, cx| {
                    s.coverage = !s.coverage;
                    if s.coverage {
                        if s.snapshot["report"].is_null() && !s.working() {
                            s.read("start", json!({}), cx);
                        } else {
                            s.read_page(cx);
                        }
                    } else {
                        s.close_detail();
                    }
                    cx.notify();
                },
            ));
        if self.coverage {
            coverage = coverage.child(self.coverage_view(&p, w, cx));
        }
        body = body.child(coverage);
        audit("panel", body)
    }
}
