use super::*;
use gpui::{AnyElement, Div, FontWeight, SharedString, Window, div, prelude::*, px};
use twilight_ui::{ActiveLocaleState, ActiveThemeState, BohrInput, UiLocale, l};
impl Workspace {
    fn button(
        &self,
        id: impl Into<String>,
        label: impl Into<SharedString>,
        act: Act,
        enabled: bool,
        selected: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let mut id = id.into();
        if self.inbox {
            id = format!("inbox-{id}")
        }
        let label = label.into();
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let handle = w
            .use_keyed_state(format!("genre-focus-{id}"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let mark = id.clone();
        let tile = matches!(&act, Act::Select(_) | Act::Raw(_));
        let include = matches!(&act, Act::Include);
        let caption = label.to_string();
        let mut d = div()
            .id(id)
            .role(gpui::Role::Button)
            .aria_label(label.clone())
            .flex()
            .items_center()
            .min_h(px(30.))
            .px(px(10.))
            .py(px(4.))
            .rounded(px(7.))
            .border_1()
            .border_color(if selected {
                p.primary.opacity(0.45)
            } else {
                gpui::transparent_black()
            })
            .bg(p.primary.opacity(if selected { 0.24 } else { 0.10 }))
            .text_color(p.fg)
            .text_size(px(13.))
            .font_weight(if selected {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            });
        if tile {
            let (name, detail) = caption.split_once('\n').unwrap_or((&caption, ""));
            d = d
                .w_full()
                .items_start()
                .justify_center()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name.to_owned()),
                );
            if !detail.is_empty() {
                d = d.child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.fg.opacity(0.7))
                        .child(detail.to_owned()),
                );
            }
        } else if include {
            let show_ignored = l(locale, "显示已忽略", "Show ignored");
            d = d
                .role(gpui::Role::CheckBox)
                .aria_label(show_ignored)
                .aria_toggled(selected.into())
                .rounded_full()
                .bg(gpui::transparent_black())
                .border_color(p.card_border)
                .gap(px(5.))
                .child(
                    div()
                        .size(px(13.))
                        .rounded(px(3.))
                        .border_1()
                        .border_color(if selected { p.primary } else { p.card_border })
                        .when(selected, |d| d.bg(p.primary).text_size(px(10.)).child("✓")),
                )
                .child(show_ignored);
        } else {
            if matches!(&act, Act::Toggle) {
                d = d
                    .rounded_full()
                    .px(px(14.))
                    .aria_expanded(self.state.opened)
                    .font_weight(FontWeight::SEMIBOLD);
            }
            d = d.child(label);
        }
        if enabled {
            let key = act.clone();
            d = d
                .track_focus(&handle)
                .tab_stop(true)
                .cursor_pointer()
                .focus_visible(move |s| s.border_color(p.primary))
                .hover(move |s| s.bg(p.primary.opacity(0.18)))
                .on_click(cx.listener(move |v, _, _, cx| v.act(act.clone(), cx)))
                .on_key_down(cx.listener(move |v, e: &gpui::KeyDownEvent, _, cx| {
                    if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                        v.act(key.clone(), cx);
                        cx.stop_propagation()
                    }
                }));
        } else {
            d = d.opacity(0.48)
        }
        div()
            .flex()
            .when(tile, |r| r.flex_1().min_w(px(0.)))
            .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(mark.clone(), b, cx))
            .child(d)
            .into_any_element()
    }
    fn field(
        &self,
        id: &'static str,
        label: &'static str,
        val: &str,
        ph: &'static str,
        kind: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let handle = w
            .use_keyed_state(format!("genre-input-focus-{id}"), cx, |_, cx| {
                cx.focus_handle()
            })
            .read(cx)
            .clone();
        let audit_id = if self.inbox {
            format!("inbox-{id}")
        } else {
            id.into()
        };
        let change = cx.entity().downgrade();
        let submit = change.clone();
        let mut i = BohrInput::new(id, val.to_owned())
            .placeholder(ph)
            .font_size(13.)
            .max_length(512)
            .h(px(34.))
            .w_full()
            .track_focus(handle)
            .on_change(move |val, _, cx| {
                let _ = change.update(cx, |v, cx| {
                    v.act(
                        match kind {
                            0 => Act::TreeInput(val),
                            1 => Act::RawInput(val),
                            2 => Act::Name(false, val),
                            _ => Act::Name(true, val),
                        },
                        cx,
                    )
                });
            })
            .on_submit(move |_, _, cx| {
                let _ = submit.update(cx, |v, cx| {
                    v.act(
                        if kind < 2 {
                            Act::Search(kind == 0)
                        } else {
                            Act::Save
                        },
                        cx,
                    )
                });
            });
        if self.state.saving || (kind < 2 && self.state.busy) {
            i = i.disabled(true)
        }
        div()
            .flex_1()
            .min_w(px(116.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(label)
            .child(
                div()
                    .w_full()
                    .on_children_prepainted(move |b, _, cx| {
                        twilight_ui::audit::record(audit_id.clone(), b, cx)
                    })
                    .child(i),
            )
    }
    fn pager(
        &self,
        tree: bool,
        total: usize,
        offset: usize,
        len: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let locale = ActiveLocaleState::current(cx);
        let ready = !self.state.busy && !self.state.saving;
        let k = if tree { "tree" } else { "raw" };
        let label = if tree {
            l(locale, "流派", "genres")
        } else {
            l(locale, "原词", "terms")
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(self.button(
                format!("genre-{k}-prev"),
                match locale {
                    UiLocale::ZhCn => format!("上一页{label}"),
                    UiLocale::EnUs => format!("Previous {label}"),
                },
                Act::Page(tree, offset.saturating_sub(20)),
                ready && offset > 0,
                false,
                w,
                cx,
            ))
            .child(format!("{}–{} / {total}", offset + 1, offset + len))
            .child(self.button(
                format!("genre-{k}-next"),
                match locale {
                    UiLocale::ZhCn => format!("下一页{label}"),
                    UiLocale::EnUs => format!("Next {label}"),
                },
                Act::Page(tree, offset + 20),
                ready && offset + len < total,
                false,
                w,
                cx,
            ))
    }
}
impl Render for Workspace {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = ActiveLocaleState::current(cx);
        let s = &self.state;
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let available = !s.saving && !s.busy;
        let ready = s.ready();
        let body = p.fg;
        let muted = p.fg.opacity(0.71);
        let line = || div().flex().items_center().flex_wrap().gap(px(8.));
        let stack = || div().flex().flex_col().gap(px(8.));
        let info = |text: String| div().text_color(muted).text_size(px(12.)).child(text);
        let heading = |s: &'static str| {
            div()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(s)
        };
        let mut root = stack()
            .id("genre-workspace")
            .role(gpui::Role::Group)
            .aria_label(l(locale, "流派整理", "Genre curation"))
            .w_full()
            .px(px(20.))
            .py(px(16.))
            .rounded(px(14.))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.card_border)
            .text_size(px(13.))
            .text_color(body)
            .child(self.button(
                "genre-workspace-toggle",
                if s.opened {
                    l(locale, "收起流派整理", "Hide genre workspace")
                } else {
                    l(
                        locale,
                        "整理流派与未映射原词",
                        "Curate genres & unmapped terms",
                    )
                },
                Act::Toggle,
                !s.saving,
                false,
                w,
                cx,
            ));
        if !s.opened {
            return root;
        }
        root = root.child(
            line()
                .justify_between()
                .child(info(
                    l(
                        locale,
                        "维护层级，并把不同来源的原词归入同一流派。",
                        "Maintain hierarchy and map raw terms from different sources to canonical genres.",
                    )
                    .into(),
                ))
                .child(self.button(
                    "genre-workspace-refresh",
                    l(locale, "重新读取分类", "Reload genres"),
                    Act::Refresh,
                    available,
                    false,
                    w,
                    cx,
                )),
        );
        if !s.error.is_empty() {
            root = root.child(
                div()
                    .text_color(p.danger)
                    .on_children_prepainted(|b, _, cx| {
                        twilight_ui::audit::record("genre-workspace-error".into(), b, cx)
                    })
                    .child(s.error.clone()),
            )
        }
        if !s.notice.is_empty() {
            root = root.child(info(s.notice.clone()))
        }
        if s.saving {
            root = root.child(info(
                l(locale, "正在保存分类…", "Saving genres…").into(),
            ))
        }
        let narrow = w.viewport_size().width < px(760.);
        let column = || {
            stack()
                .flex_1()
                .when(narrow, |d| d.w_full().flex_none())
                .min_w(px(0.))
                .p(px(14.))
                .rounded(px(12.))
                .border_1()
                .border_color(p.card_border)
                .bg(p.fg.opacity(0.035))
        };
        let mut tree = column()
            .on_children_prepainted(|b, _, cx| {
                twilight_ui::audit::record("genre-workspace-hierarchy-tree".into(), b, cx)
            })
            .child(
                line()
                    .justify_between()
                    .child(heading(l(locale, "流派层级", "Genre hierarchy")))
                    .child(self.button(
                        "genre-workspace-create",
                        l(locale, "新增流派", "Add genre"),
                        Act::Create(false),
                        ready,
                        false,
                        w,
                        cx,
                    )),
            );
        let mut search = line()
            .items_end()
            .child(self.field(
                "genre-tree-search",
                l(locale, "查找流派", "Find genre"),
                &s.tree_input,
                l(locale, "名称或英文名", "Name or English name"),
                0,
                w,
                cx,
            ))
            .child(self.button(
                "genre-tree-find",
                l(locale, "查找", "Find"),
                Act::Search(true),
                available,
                false,
                w,
                cx,
            ));
        if !s.tree_search.is_empty() {
            search = search.child(self.button(
                "genre-tree-clear",
                l(locale, "清除查找", "Clear"),
                Act::Clear,
                available,
                false,
                w,
                cx,
            ));
        }
        let mut crumbs = line()
            .px(px(10.))
            .py(px(6.))
            .rounded(px(8.))
            .bg(p.primary.opacity(0.06))
            .child(self.button(
                "genre-root",
                l(locale, "根流派", "Root genres"),
                Act::Root,
                available,
                false,
                w,
                cx,
            ));
        for (i, (_, name)) in s.crumbs.iter().enumerate() {
            crumbs = crumbs.child("/").child(self.button(
                format!("genre-crumb-{i}"),
                name.clone(),
                Act::Crumb(i),
                available,
                false,
                w,
                cx,
            ))
        }
        if !s.tree_search.is_empty() {
            crumbs = crumbs.child(l(locale, "/ 全层级查找", "/ All levels"));
        }
        tree = tree.child(search).child(crumbs);
        if s.picking {
            tree = tree.child(info(
                l(
                    locale,
                    "在下方选择上级，可进入子流派或查找名称。",
                    "Choose a parent genre below; browse subgenres or search by name.",
                )
                .into(),
            ));
        }
        if s.busy {
            tree = tree.child(info(l(locale, "正在读取流派…", "Loading genres…").into()))
        }
        if let Some(pages) = &s.pages {
            if pages.tree.total == 0 && !s.busy {
                tree = tree.child(info(
                    l(locale, "此层级暂无流派。", "No genres at this level.").into(),
                ))
            }
            for n in &pages.tree.items {
                let mut row = line().justify_between();
                let label = if n.name != n.name_en {
                    format!(
                        "{}
{}",
                        n.name, n.name_en
                    )
                } else {
                    n.name.clone()
                };
                row = row.child(self.button(
                    format!("genre-node-{}", n.id),
                    label,
                    Act::Select(n.clone()),
                    available,
                    s.draft.as_ref().and_then(|d| d.id.as_ref()) == Some(&n.id),
                    w,
                    cx,
                ));
                if n.child_count > 0 {
                    row = row.child(self.button(
                        format!("genre-down-{}", n.id),
                        match locale {
                            UiLocale::ZhCn => format!("下一级（{}）", n.child_count),
                            UiLocale::EnUs => format!("Sub ({})", n.child_count),
                        },
                        Act::Branch(n.clone()),
                        available,
                        false,
                        w,
                        cx,
                    ))
                }
                let mut item = stack()
                    .p(px(8.))
                    .border_b_1()
                    .border_color(p.card_border)
                    .child(row);
                if !s.tree_search.is_empty() || n.user_modified || s.picking || s.raw.is_some() {
                    let mut bar = line();
                    if !s.tree_search.is_empty() {
                        bar = bar.child(info(match locale {
                            UiLocale::ZhCn => format!("第 {} 层", n.ancestor_ids.len() + 1),
                            UiLocale::EnUs => format!("Level {}", n.ancestor_ids.len() + 1),
                        }))
                    }
                    if n.user_modified {
                        bar = bar.child(info(l(locale, "已自定义", "Customized").into()))
                    }
                    if s.picking {
                        bar = bar.child(self.button(
                            format!("genre-parent-{}", n.id),
                            l(locale, "用作上级", "Set as parent"),
                            Act::Parent(Some(n.clone())),
                            ready && s.parent_allowed(n),
                            false,
                            w,
                            cx,
                        ))
                    }
                    if s.raw.is_some() {
                        bar = bar.child(self.button(
                            format!("genre-target-{}", n.id),
                            l(locale, "用作映射目标", "Set as target"),
                            Act::Target(n.clone()),
                            ready,
                            s.target.as_ref() == Some(n),
                            w,
                            cx,
                        ))
                    }
                    item = item.child(bar)
                }
                tree = tree.child(item);
            }
            if pages.tree.total > 20 {
                tree = tree.child(self.pager(
                    true,
                    pages.tree.total,
                    pages.tree.offset,
                    pages.tree.items.len(),
                    w,
                    cx,
                ))
            }
        }
        if let Some(d) = &s.draft {
            let parent_disp = match (locale, d.parent_label.as_str()) {
                (UiLocale::EnUs, "无上级（根流派）") => "None (Root genre)",
                (UiLocale::EnUs, "当前上级（未更改）") => "Current parent (unchanged)",
                _ => d.parent_label.as_str(),
            };
            tree = tree.child(
                stack()
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(p.card_border)
                    .child(heading(match d.mode {
                        Mode::Update => l(locale, "编辑流派", "Edit genre"),
                        Mode::Create => l(locale, "新增流派", "New genre"),
                        Mode::CreateMap => l(locale, "新建并映射原词", "Create & map term"),
                    }))
                    .child(self.field(
                        "genre-workspace-name",
                        l(locale, "显示名称", "Display name"),
                        &d.name,
                        "",
                        2,
                        w,
                        cx,
                    ))
                    .child(self.field(
                        "genre-workspace-name-en",
                        l(locale, "英文名称", "English name"),
                        &d.en,
                        "",
                        3,
                        w,
                        cx,
                    ))
                    .child(info(format!(
                        "{}{parent_disp}",
                        l(locale, "上级：", "Parent: ")
                    )))
                    .child(
                        line()
                            .child(self.button(
                                "genre-workspace-override-parent",
                                l(locale, "选择上级", "Choose parent"),
                                Act::Pick,
                                ready,
                                false,
                                w,
                                cx,
                            ))
                            .child(self.button(
                                "genre-parent-none",
                                l(locale, "不设上级", "No parent"),
                                Act::Parent(None),
                                ready,
                                false,
                                w,
                                cx,
                            ))
                            .child(self.button(
                                "genre-save",
                                if d.mode == Mode::CreateMap {
                                    l(locale, "创建并映射", "Create & map")
                                } else {
                                    l(locale, "保存流派", "Save genre")
                                },
                                Act::Save,
                                s.can_save(),
                                false,
                                w,
                                cx,
                            ))
                            .child(self.button(
                                "genre-cancel",
                                l(locale, "取消编辑", "Cancel"),
                                Act::Cancel,
                                !s.saving,
                                false,
                                w,
                                cx,
                            )),
                    ),
            );
        }
        let mut raw = column()
            .child(
                line()
                    .justify_between()
                    .child(heading(l(locale, "未映射原词", "Unmapped raw terms")))
                    .when_some(s.pages.as_ref(), |r, p| {
                        r.child(match locale {
                            UiLocale::ZhCn => format!("{} 项", p.unmapped.total),
                            UiLocale::EnUs => format!("{} terms", p.unmapped.total),
                        })
                    }),
            )
            .child(
                line()
                    .items_end()
                    .child(self.field(
                        "genre-raw-search",
                        l(locale, "查找原词", "Find term"),
                        &s.raw_input,
                        l(locale, "保留的原始分类", "Preserved raw genre"),
                        1,
                        w,
                        cx,
                    ))
                    .child(self.button(
                        "genre-raw-find",
                        l(locale, "查找原词", "Find"),
                        Act::Search(false),
                        available,
                        false,
                        w,
                        cx,
                    )),
            )
            .child(self.button(
                "genre-raw-ignored",
                if s.include_ignored {
                    l(locale, "☑ 显示已忽略", "☑ Show ignored")
                } else {
                    l(locale, "☐ 显示已忽略", "☐ Show ignored")
                },
                Act::Include,
                available,
                s.include_ignored,
                w,
                cx,
            ));
        if s.busy {
            raw = raw.child(info(
                l(locale, "正在读取原词…", "Loading raw terms…").into(),
            ))
        }
        if let Some(page) = s.pages.as_ref().map(|p| &p.unmapped) {
            if page.total == 0 && !s.busy {
                raw = raw.child(info(
                    l(
                        locale,
                        "此筛选下没有待整理原词。",
                        "No pending raw terms match this filter.",
                    )
                    .into(),
                ))
            }
            for (i, r) in page.items.iter().enumerate() {
                let label = match locale {
                    UiLocale::ZhCn => format!(
                        "{}\n来源：{} · {} 个条目{}",
                        r.value,
                        r.provider,
                        r.target_count,
                        if r.ignored { " · 已忽略" } else { "" }
                    ),
                    UiLocale::EnUs => format!(
                        "{}\nSource: {} · {} items{}",
                        r.value,
                        r.provider,
                        r.target_count,
                        if r.ignored { " · Ignored" } else { "" }
                    ),
                };
                raw = raw.child(
                    div()
                        .p(px(8.))
                        .border_b_1()
                        .border_color(p.card_border)
                        .child(self.button(
                            format!("genre-raw-{i}"),
                            label,
                            Act::Raw(r.clone()),
                            ready,
                            s.raw.as_ref().is_some_and(|a| {
                                a.provider == r.provider && a.normalized == r.normalized
                            }),
                            w,
                            cx,
                        )),
                )
            }
            if page.total > 20 {
                raw = raw.child(self.pager(false, page.total, page.offset, page.items.len(), w, cx))
            }
        }
        if let Some(r) = &s.raw {
            raw = raw.child(
                stack()
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(p.card_border)
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(match locale {
                                UiLocale::ZhCn => format!("整理「{}」", r.value),
                                UiLocale::EnUs => format!("Curate \"{}\"", r.value),
                            }),
                    )
                    .child(info(match locale {
                        UiLocale::ZhCn => format!("仅应用于来源 {}，不改写原始标签。", r.provider),
                        UiLocale::EnUs => format!(
                            "Applies only to source {}; original tags are preserved.",
                            r.provider
                        ),
                    }))
                    .child(info(s.target.as_ref().map_or_else(
                        || {
                            l(
                                locale,
                                "在流派列表中选择映射目标。",
                                "Select a target genre from the hierarchy list.",
                            )
                            .into()
                        },
                        |n| match locale {
                            UiLocale::ZhCn => format!("映射目标：{}", n.name),
                            UiLocale::EnUs => format!("Target genre: {}", n.name),
                        },
                    )))
                    .child(
                        line()
                            .child(self.button(
                                "genre-map",
                                l(locale, "确认映射", "Confirm mapping"),
                                Act::Map,
                                ready && s.target.is_some(),
                                false,
                                w,
                                cx,
                            ))
                            .child(self.button(
                                "genre-create-map",
                                l(locale, "以原词新建流派", "Create genre from term"),
                                Act::Create(true),
                                ready,
                                false,
                                w,
                                cx,
                            ))
                            .child(self.button(
                                "genre-ignore",
                                if r.ignored {
                                    l(locale, "恢复待整理", "Unignore term")
                                } else {
                                    l(locale, "忽略此原词", "Ignore term")
                                },
                                Act::Ignore(!r.ignored),
                                ready,
                                false,
                                w,
                                cx,
                            )),
                    ),
            );
        }
        root.child(
            div()
                .w_full()
                .flex()
                .items_start()
                .gap(px(24.))
                .when(w.viewport_size().width < px(760.), |d| d.flex_col())
                .child(tree)
                .child(raw),
        )
    }
}
