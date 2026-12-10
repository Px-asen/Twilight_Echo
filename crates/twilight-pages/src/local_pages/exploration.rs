use super::LocalPagesView;
use super::types::*;
use gpui::prelude::*;
use gpui::{
    AnyElement, Context, FontWeight, MouseButton, SharedString, Window, div, px, rgb, rgba,
};
use twilight_ui::{ActiveLocaleState, BohrInput, UiLocale, l};

/// 8 exploration kind filter pills (`all` + 8 browsable entity categories).
pub const EXPLORATION_KINDS: [(&str, &str); 9] = [
    ("all", "全部"),
    ("artist", "艺人"),
    ("work", "作品"),
    ("performance", "演绎"),
    ("recording", "录音"),
    ("release", "发行"),
    ("label", "厂牌"),
    ("place", "地点"),
    ("instrument", "乐器"),
];

/// Canonical 12 credit roles (+ `all` filter) matching `musicCreditsView.ts` and `exploration_store.rs`.
pub const EXPLORATION_ROLES: [(&str, &str); 13] = [
    ("all", "全部角色"),
    ("primary_artist", "主要艺人"),
    ("vocal", "演唱"),
    ("composer", "作曲"),
    ("lyricist", "作词"),
    ("arranger", "编曲"),
    ("producer", "制作"),
    ("conductor", "指挥"),
    ("instrument", "演奏"),
    ("recording_engineer", "录音工程"),
    ("mix", "混音"),
    ("mastering", "母带"),
    ("other", "其他关系"),
];

pub fn exploration_kind_label(kind: &str) -> &'static str {
    exploration_kind_label_for(kind, UiLocale::ZhCn)
}

pub fn exploration_kind_label_for(kind: &str, locale: UiLocale) -> &'static str {
    match kind {
        "artist" => l(locale, "艺人", "Artist"),
        "work" => l(locale, "作品", "Work"),
        "recording" => l(locale, "录音", "Recording"),
        "release" => l(locale, "发行", "Release"),
        "performance" => l(locale, "演绎", "Performance"),
        "album_project" => l(locale, "专辑项目", "Album Project"),
        "label" => l(locale, "厂牌", "Label"),
        "place" => l(locale, "地点", "Place"),
        "instrument" => l(locale, "乐器", "Instrument"),
        _ => l(locale, "全部", "All"),
    }
}

pub fn exploration_role_label(role: &str) -> &'static str {
    exploration_role_label_for(role, UiLocale::ZhCn)
}

pub fn exploration_role_label_for(role: &str, locale: UiLocale) -> &'static str {
    match role {
        "all" => l(locale, "全部角色", "All Roles"),
        "primary_artist" => l(locale, "主要艺人", "Primary Artist"),
        "vocal" => l(locale, "演唱", "Vocal"),
        "composer" => l(locale, "作曲", "Composer"),
        "lyricist" => l(locale, "作词", "Lyricist"),
        "arranger" => l(locale, "编曲", "Arranger"),
        "producer" => l(locale, "制作", "Producer"),
        "conductor" => l(locale, "指挥", "Conductor"),
        "instrument" => l(locale, "演奏", "Instrument"),
        "recording_engineer" => l(locale, "录音工程", "Recording Engineer"),
        "mix" => l(locale, "混音", "Mix"),
        "mastering" => l(locale, "母带", "Mastering"),
        _ => l(locale, "其他关系", "Other"),
    }
}

impl LocalPagesView {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_exploration_panel(
        &self,
        dark: bool,
        card_bg: gpui::Rgba,
        border_subtle: gpui::Rgba,
        pill_bg: gpui::Rgba,
        muted: gpui::Rgba,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let curation = &self.model.curation;
        let active_kind = curation.effective_exploration_kind();
        let active_dir = curation.effective_exploration_direction();
        let active_role = curation.effective_exploration_role();

        let search_focus = window
            .use_keyed_state("exploration-search-focus", cx, |_, app| app.focus_handle())
            .read(cx)
            .clone();

        let accent_bg = if dark {
            rgba(0x2563eb2c)
        } else {
            rgba(0x2563eb18)
        };
        let accent_border = if dark {
            rgba(0x60a5fa55)
        } else {
            rgba(0x2563eb48)
        };
        let warn_bg = if dark {
            rgba(0xf59e0b22)
        } else {
            rgba(0xf59e0b16)
        };
        let danger_bg = if dark {
            rgba(0xef444424)
        } else {
            rgba(0xef444414)
        };

        let act_scope = self.actions.clone();
        let act_search = self.actions.clone();
        let act_close = self.actions.clone();

        let header = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(14.5))
                            .font_weight(FontWeight::BOLD)
                            .child(l(
                                locale,
                                "音乐探索 · 演职员、作品与关系图谱",
                                "Music Exploration · Credits, Works & Relationship Graph",
                            )),
                    )
                    .child(
                        div()
                            .on_children_prepainted(|bounds, _, cx| {
                                twilight_ui::audit::record(
                                    "exploration-scope-toggle".to_string(),
                                    bounds,
                                    cx,
                                );
                            })
                            .id("exploration-scope-toggle")
                            .px(px(10.0))
                            .py(px(4.0))
                            .rounded_full()
                            .bg(if curation.exploration_library_only {
                                accent_bg
                            } else {
                                pill_bg
                            })
                            .border_1()
                            .border_color(if curation.exploration_library_only {
                                accent_border
                            } else {
                                border_subtle
                            })
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                act_scope.dispatch(&LocalPagesAction::Curation(
                                    CurationAction::ExplorationToggleScope,
                                ));
                            })
                            .child(if curation.exploration_library_only {
                                l(locale, "范围：仅曲库", "Scope: Library Only")
                            } else {
                                l(locale, "范围：全部目录", "Scope: Full Catalog")
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(px(260.0))
                            .on_children_prepainted(|bounds, _, cx| {
                                twilight_ui::audit::record(
                                    "exploration-search".to_string(),
                                    bounds,
                                    cx,
                                );
                            })
                            .child(
                                BohrInput::new(
                                    "exploration-search",
                                    curation.exploration_query.clone(),
                                )
                                .placeholder(l(
                                    locale,
                                    "搜索艺人、作品、录音、发行、厂牌…",
                                    "Search artists, works, recordings, releases, labels…",
                                ))
                                .clearable(true)
                                .font_size(12.0)
                                .h(px(30.0))
                                .track_focus(search_focus)
                                .on_change(move |q, _, _| {
                                    act_search.dispatch(&LocalPagesAction::Curation(
                                        CurationAction::ExplorationSetQuery(q),
                                    ));
                                }),
                            ),
                    )
                    .child(
                        div()
                            .on_children_prepainted(|bounds, _, cx| {
                                twilight_ui::audit::record(
                                    "exploration-close".to_string(),
                                    bounds,
                                    cx,
                                );
                            })
                            .id("exploration-close")
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(px(8.0))
                            .bg(pill_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .text_size(px(11.5))
                            .text_color(muted)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                act_close.dispatch(&LocalPagesAction::SetDetailSection(
                                    LibraryDetailSection::Tracks,
                                ));
                            })
                            .child(l(locale, "收起", "Collapse")),
                    ),
            );

        // 8 kind filter pills
        let mut kind_pills = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.0));
        for (kind_key, _) in EXPLORATION_KINDS {
            let kind_label = exploration_kind_label_for(kind_key, locale);
            let is_active = active_kind == kind_key;
            let audit_id = format!("exploration-kind-{kind_key}");
            let k_owned = kind_key.to_string();
            let act_k = self.actions.clone();
            kind_pills = kind_pills.child(
                div()
                    .on_children_prepainted(move |bounds, _, cx| {
                        twilight_ui::audit::record(audit_id.clone(), bounds, cx);
                    })
                    .id(SharedString::from(format!("exploration-kind-{kind_key}")))
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded_full()
                    .bg(if is_active { accent_bg } else { pill_bg })
                    .border_1()
                    .border_color(if is_active {
                        accent_border
                    } else {
                        border_subtle
                    })
                    .text_size(px(11.5))
                    .font_weight(if is_active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        act_k.dispatch(&LocalPagesAction::Curation(
                            CurationAction::ExplorationSetKind(k_owned.clone()),
                        ));
                    })
                    .child(kind_label),
            );
        }

        // Left pane: search/browse results
        let selected_id = curation
            .exploration_selected
            .as_ref()
            .map(|d| d.id.as_str());
        let mut results_col = div()
            .w(px(320.0))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(muted)
                    .child(if locale.is_en() {
                        format!("Results · {} items", curation.exploration_results.len())
                    } else {
                        format!("检索结果 · {} 项", curation.exploration_results.len())
                    }),
            );

        if curation.exploration_results.is_empty() {
            results_col = results_col.child(
                div()
                    .p(px(12.0))
                    .rounded(px(8.0))
                    .bg(pill_bg)
                    .text_size(px(11.5))
                    .text_color(muted)
                    .child(l(
                        locale,
                        "暂无匹配的音乐实体，请调整关键词或切换「全部目录」。",
                        "No matching music entities. Try another keyword or switch to Full Catalog.",
                    )),
            );
        } else {
            for (idx, item) in curation.exploration_results.iter().take(24).enumerate() {
                let is_sel = selected_id == Some(item.id.as_str());
                let audit_id = format!("exploration-item-{idx}");
                let eid = item.id.clone();
                let act_sel = self.actions.clone();
                results_col = results_col.child(
                    div()
                        .on_children_prepainted(move |bounds, _, cx| {
                            twilight_ui::audit::record(audit_id.clone(), bounds, cx);
                        })
                        .id(SharedString::from(format!("exploration-item-{idx}")))
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(8.0))
                        .bg(if is_sel { accent_bg } else { pill_bg })
                        .border_1()
                        .border_color(if is_sel { accent_border } else { border_subtle })
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            act_sel.dispatch(&LocalPagesAction::Curation(
                                CurationAction::ExplorationSelectEntity(eid.clone()),
                            ));
                        })
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_ellipsis()
                                        .child(item.title.clone()),
                                )
                                .child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(1.5))
                                        .rounded_full()
                                        .bg(card_bg)
                                        .border_1()
                                        .border_color(border_subtle)
                                        .text_size(px(10.0))
                                        .text_color(muted)
                                        .child(exploration_kind_label_for(&item.kind, locale)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .text_size(px(11.0))
                                        .text_color(muted)
                                        .text_ellipsis()
                                        .child(if item.subtitle.is_empty() {
                                            l(locale, "本地曲库条目", "Local Library Item").to_string()
                                        } else {
                                            item.subtitle.clone()
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(4.0))
                                        .when(item.in_library, |d| {
                                            d.child(
                                                div()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(4.0))
                                                    .bg(accent_bg)
                                                    .text_size(px(9.5))
                                                    .text_color(rgb(0x60a5fa))
                                                    .child(l(locale, "曲库内", "In Library")),
                                            )
                                        })
                                        .when(item.source_count > 0, |d| {
                                            d.child(
                                                div()
                                                    .text_size(px(10.0))
                                                    .text_color(muted)
                                                    .child(if locale.is_en() {
                                                        format!("{} sources", item.source_count)
                                                    } else {
                                                        format!("{} 来源", item.source_count)
                                                    }),
                                            )
                                        }),
                                ),
                        ),
                );
            }
        }

        // Right pane: selected entity detail
        let mut detail_col = div()
            .flex_1()
            .min_w(px(0.0))
            .p(px(12.0))
            .rounded(px(10.0))
            .bg(pill_bg)
            .border_1()
            .border_color(border_subtle)
            .flex()
            .flex_col()
            .gap(px(10.0));

        if let Some(detail) = &curation.exploration_selected {
            let mut detail_head = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0));

            let mut left_head = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0));

            if !curation.exploration_history.is_empty() {
                let act_back = self.actions.clone();
                let depth = curation.exploration_history.len();
                left_head = left_head.child(
                    div()
                        .on_children_prepainted(|bounds, _, cx| {
                            twilight_ui::audit::record(
                                "exploration-back".to_string(),
                                bounds,
                                cx,
                            );
                        })
                        .id("exploration-back")
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(px(6.0))
                        .bg(card_bg)
                        .border_1()
                        .border_color(border_subtle)
                        .text_size(px(11.0))
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            act_back.dispatch(&LocalPagesAction::Curation(
                                CurationAction::ExplorationBack,
                            ));
                        })
                        .child(if locale.is_en() {
                            format!("← Back ({depth})")
                        } else {
                            format!("← 返回 ({depth})")
                        }),
                );
            }

            left_head = left_head
                .child(
                    div()
                        .text_size(px(15.0))
                        .font_weight(FontWeight::BOLD)
                        .child(detail.title.clone()),
                )
                .child(
                    div()
                        .px(px(7.0))
                        .py(px(2.0))
                        .rounded_full()
                        .bg(accent_bg)
                        .border_1()
                        .border_color(accent_border)
                        .text_size(px(10.5))
                        .child(exploration_kind_label_for(&detail.kind, locale)),
                );

            detail_head = detail_head.child(left_head);
            if !detail.subtitle.is_empty() {
                detail_head = detail_head.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(muted)
                        .child(detail.subtitle.clone()),
                );
            }
            detail_col = detail_col.child(detail_head);

            // External references
            if !detail.references.is_empty() {
                let mut refs = div().flex().flex_row().flex_wrap().gap(px(6.0));
                for (provider, value) in &detail.references {
                    refs = refs.child(
                        div()
                            .px(px(8.0))
                            .py(px(2.5))
                            .rounded_full()
                            .bg(card_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .text_size(px(10.5))
                            .text_color(muted)
                            .child(format!("{provider}: {value}")),
                    );
                }
                detail_col = detail_col.child(refs);
            }

            // Truncation notice
            if detail.truncated {
                detail_col = detail_col.child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(8.0))
                        .bg(warn_bg)
                        .border_1()
                        .border_color(rgba(0xf59e0b55))
                        .text_size(px(11.5))
                        .text_color(rgb(0xfbbf24))
                        .child(l(
                            locale,
                            "来源返回的演职员与关系列表可能不完整，仅展示已收录部分。",
                            "Credits and relations returned by the source may be partial; only collected entries are shown.",
                        )),
                );
            }

            // Relation direction + 12-role filter controls
            let mut dir_bar = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(muted)
                        .child(l(locale, "关系方向：", "Direction:")),
                );
            for (d_key, d_label) in [
                ("both", l(locale, "全部方向", "All")),
                ("outgoing", l(locale, "发出 →", "Outgoing →")),
                ("incoming", l(locale, "← 指向", "← Incoming")),
            ] {
                let active = active_dir == d_key;
                let audit_id = format!("exploration-dir-{d_key}");
                let d_owned = d_key.to_string();
                let act_d = self.actions.clone();
                dir_bar = dir_bar.child(
                    div()
                        .on_children_prepainted(move |bounds, _, cx| {
                            twilight_ui::audit::record(audit_id.clone(), bounds, cx);
                        })
                        .id(SharedString::from(format!("exploration-dir-{d_key}")))
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(6.0))
                        .bg(if active { accent_bg } else { card_bg })
                        .border_1()
                        .border_color(if active { accent_border } else { border_subtle })
                        .text_size(px(11.0))
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            act_d.dispatch(&LocalPagesAction::Curation(
                                CurationAction::ExplorationSetRelationDirection(d_owned.clone()),
                            ));
                        })
                        .child(d_label),
                );
            }

            let mut role_bar = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(5.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(muted)
                        .child(l(locale, "角色筛选：", "Role:")),
                );
            for (r_key, _) in EXPLORATION_ROLES {
                let r_label = exploration_role_label_for(r_key, locale);
                let active = active_role == r_key;
                let audit_id = format!("exploration-role-{r_key}");
                let r_owned = r_key.to_string();
                let act_r = self.actions.clone();
                role_bar = role_bar.child(
                    div()
                        .on_children_prepainted(move |bounds, _, cx| {
                            twilight_ui::audit::record(audit_id.clone(), bounds, cx);
                        })
                        .id(SharedString::from(format!("exploration-role-{r_key}")))
                        .px(px(7.0))
                        .py(px(2.5))
                        .rounded_full()
                        .bg(if active { accent_bg } else { card_bg })
                        .border_1()
                        .border_color(if active { accent_border } else { border_subtle })
                        .text_size(px(10.5))
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            act_r.dispatch(&LocalPagesAction::Curation(
                                CurationAction::ExplorationSetRelationRole(r_owned.clone()),
                            ));
                        })
                        .child(r_label),
                );
            }

            detail_col = detail_col.child(dir_bar).child(role_bar);

            // Filtered relation rows (traversable!)
            let visible_rels: Vec<&super::focus::CurationExplorationRelation> = detail
                .relations
                .iter()
                .filter(|rel| {
                    let dir_ok = active_dir == "both"
                        || rel.direction.is_empty()
                        || rel.direction == active_dir;
                    let role_ok = active_role == "all" || rel.role == active_role;
                    dir_ok && role_ok
                })
                .collect();

            let mut rels_box = div()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(if locale.is_en() {
                            format!("Credits & Relations ({})", visible_rels.len())
                        } else {
                            format!("演职与关联关系 ({})", visible_rels.len())
                        }),
                );

            if visible_rels.is_empty() {
                rels_box = rels_box.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(muted)
                        .child(l(
                            locale,
                            "当前筛选条件下暂无关联关系。",
                            "No relations under the current filter.",
                        )),
                );
            } else {
                for (idx, rel) in visible_rels.iter().take(20).enumerate() {
                    let audit_id = format!("exploration-rel-{idx}");
                    let tid = rel.target_id.clone();
                    let act_rel = self.actions.clone();
                    let role_disp = if rel.role.is_empty() || rel.role == "other" {
                        if rel.raw_role.is_empty() {
                            exploration_role_label_for(&rel.role, locale).to_string()
                        } else {
                            rel.raw_role.clone()
                        }
                    } else {
                        exploration_role_label_for(&rel.role, locale).to_string()
                    };
                    let dir_arrow = if rel.direction == "incoming" {
                        "←"
                    } else {
                        "→"
                    };

                    rels_box = rels_box.child(
                        div()
                            .on_children_prepainted(move |bounds, _, cx| {
                                twilight_ui::audit::record(audit_id.clone(), bounds, cx);
                            })
                            .id(SharedString::from(format!("exploration-rel-{idx}")))
                            .px(px(9.0))
                            .py(px(6.0))
                            .rounded(px(7.0))
                            .bg(card_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                act_rel.dispatch(&LocalPagesAction::Curation(
                                    CurationAction::ExplorationSelectEntity(tid.clone()),
                                ));
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(1.5))
                                            .rounded(px(5.0))
                                            .bg(accent_bg)
                                            .text_size(px(10.5))
                                            .child(format!("{dir_arrow} {role_disp}")),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(rel.target_title.clone()),
                                    )
                                    .when(!rel.attributes.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .text_size(px(10.5))
                                                .text_color(muted)
                                                .child(format!("[{}]", rel.attributes.join(", "))),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(muted)
                                            .child(exploration_kind_label_for(&rel.target_kind, locale)),
                                    )
                                    .when(!rel.provider.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .text_size(px(10.0))
                                                .text_color(muted)
                                                .child(rel.provider.clone()),
                                        )
                                    }),
                            ),
                    );
                }
            }
            detail_col = detail_col.child(rels_box);

            // Participation list
            if !detail.participation.is_empty() {
                let mut part_box = div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if locale.is_en() {
                                format!("Tracks & Releases ({})", detail.participation.len())
                            } else {
                                format!("参与曲目与发行 ({})", detail.participation.len())
                            }),
                    );
                for (idx, part) in detail.participation.iter().take(12).enumerate() {
                    let audit_id = format!("exploration-part-{idx}");
                    let pid = part.id.clone();
                    let act_p = self.actions.clone();
                    part_box = part_box.child(
                        div()
                            .on_children_prepainted(move |bounds, _, cx| {
                                twilight_ui::audit::record(audit_id.clone(), bounds, cx);
                            })
                            .id(SharedString::from(format!("exploration-part-{idx}")))
                            .px(px(9.0))
                            .py(px(5.0))
                            .rounded(px(7.0))
                            .bg(card_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                act_p.dispatch(&LocalPagesAction::Curation(
                                    CurationAction::ExplorationSelectEntity(pid.clone()),
                                ));
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(part.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(muted)
                                            .child(part.subtitle.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(muted)
                                    .child(exploration_kind_label_for(&part.kind, locale)),
                            ),
                    );
                }
                detail_col = detail_col.child(part_box);
            }

            // Performance Grouping Editor (for work entities)
            if detail.kind == "work" {
                let perf_focus = window
                    .use_keyed_state("exploration-perf-title-focus", cx, |_, app| {
                        app.focus_handle()
                    })
                    .read(cx)
                    .clone();
                let work_id_save = detail.id.clone();
                let work_id_sub = detail.id.clone();
                let draft_title = curation.exploration_perf_title_draft.clone();
                let act_pdraft = self.actions.clone();
                let act_psub = self.actions.clone();
                let act_psave = self.actions.clone();

                let existing_perfs: Vec<&super::focus::CurationExplorationRelation> = detail
                    .relations
                    .iter()
                    .filter(|r| {
                        r.relation_kind == "work_performance" || r.target_kind == "performance"
                    })
                    .collect();

                let mut perf_editor = div()
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(border_subtle)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(l(
                                locale,
                                "演绎/场次分组编辑器",
                                "Performance / Session Grouping Editor",
                            )),
                    );

                for (p_idx, perf) in existing_perfs.iter().enumerate() {
                    let del_audit = format!("exploration-perf-delete-{p_idx}");
                    let perf_id = perf.target_id.clone();
                    let act_pdel = self.actions.clone();
                    perf_editor = perf_editor.child(
                        div()
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(px(6.0))
                            .bg(card_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(div().text_size(px(11.5)).child(perf.target_title.clone()))
                            .child(
                                div()
                                    .on_children_prepainted(move |bounds, _, cx| {
                                        twilight_ui::audit::record(del_audit.clone(), bounds, cx);
                                    })
                                    .id(SharedString::from(format!(
                                        "exploration-perf-delete-{p_idx}"
                                    )))
                                    .px(px(8.0))
                                    .py(px(2.5))
                                    .rounded(px(6.0))
                                    .bg(danger_bg)
                                    .text_size(px(10.5))
                                    .text_color(rgb(0xf87171))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_pdel.dispatch(&LocalPagesAction::Curation(
                                            CurationAction::ExplorationDeletePerformance(
                                                perf_id.clone(),
                                            ),
                                        ));
                                    })
                                    .child(l(locale, "删除", "Delete")),
                            ),
                    );
                }

                perf_editor = perf_editor.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .on_children_prepainted(|bounds, _, cx| {
                                    twilight_ui::audit::record(
                                        "exploration-perf-title".to_string(),
                                        bounds,
                                        cx,
                                    );
                                })
                                .child(
                                    BohrInput::new(
                                        "exploration-perf-title",
                                        curation.exploration_perf_title_draft.clone(),
                                    )
                                    .placeholder(l(
                                        locale,
                                        "输入演绎场次名称（如：1981 维也纳现场）…",
                                        "Performance title (e.g. Live in Vienna 1981)…",
                                    ))
                                    .font_size(11.5)
                                    .h(px(28.0))
                                    .track_focus(perf_focus)
                                    .on_change(move |v, _, _| {
                                        act_pdraft.dispatch(&LocalPagesAction::Curation(
                                            CurationAction::ExplorationPerfTitleDraft(v),
                                        ));
                                    })
                                    .on_submit(move |v, _, _| {
                                        act_psub.dispatch(&LocalPagesAction::Curation(
                                            CurationAction::ExplorationSavePerformance {
                                                work_id: work_id_sub.clone(),
                                                title: v.to_string(),
                                            },
                                        ));
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .on_children_prepainted(|bounds, _, cx| {
                                    twilight_ui::audit::record(
                                        "exploration-perf-save".to_string(),
                                        bounds,
                                        cx,
                                    );
                                })
                                .id("exploration-perf-save")
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded(px(7.0))
                                .bg(accent_bg)
                                .border_1()
                                .border_color(accent_border)
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                    act_psave.dispatch(&LocalPagesAction::Curation(
                                        CurationAction::ExplorationSavePerformance {
                                            work_id: work_id_save.clone(),
                                            title: draft_title.clone(),
                                        },
                                    ));
                                })
                                .child(l(locale, "保存演绎组合", "Save Performance")),
                        ),
                );

                detail_col = detail_col.child(perf_editor);
            }
        } else {
            detail_col = detail_col
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .child(l(
                            locale,
                            "选择左侧实体以浏览演职员、作品与关联关系",
                            "Select an entity on the left to browse credits, works, and relations",
                        )),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(muted)
                        .child(if locale.is_en() {
                            format!(
                                "Navigate graph across artists, works, recordings, releases, labels, places & instruments (Shelves: {}).",
                                self.model.exploration_shelves.len()
                            )
                        } else {
                            format!(
                                "支持按艺人、作品、录音、发行、厂牌、地点与乐器进行图谱跳转（推荐架：{}）。",
                                self.model.exploration_shelves.len()
                            )
                        }),
                );
        }

        div()
            .id("sl-exploration-panel-scroll")
            .flex_shrink_0()
            .max_h(px(340.0))
            .overflow_y_scroll()
            .p(px(14.0))
            .rounded(px(12.0))
            .bg(card_bg)
            .border_1()
            .border_color(border_subtle)
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(header)
            .child(kind_pills)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(12.0))
                    .child(results_col)
                    .child(detail_col),
            )
            .into_any_element()
    }
}
