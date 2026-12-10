use super::LocalPagesView;
use super::types::*;
use gpui::prelude::*;
use gpui::{
    AnyElement, Context, FontWeight, MouseButton, SharedString, Window, div, px, rgb, rgba,
};
use twilight_ui::{ActiveLocaleState, BohrInput, UiLocale, l};

/// 8-swatch personal tag palette matching Electron `LocalLibraryTagManager.vue`.
pub const TAG_COLOR_SWATCHES: [&str; 8] = [
    "#ef4444", "#f97316", "#eab308", "#22c55e", "#06b6d4", "#3b82f6", "#8b5cf6", "#ec4899",
];

pub fn parse_tag_hex_color(hex: &str) -> Option<gpui::Rgba> {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() != 6 {
        return None;
    }
    u32::from_str_radix(clean, 16).ok().map(rgb)
}

pub fn next_tag_swatch_color(current: Option<&str>) -> Option<String> {
    let Some(cur) = current.map(str::trim).filter(|s| !s.is_empty()) else {
        return Some(TAG_COLOR_SWATCHES[0].to_string());
    };
    let idx = TAG_COLOR_SWATCHES
        .iter()
        .position(|s| s.eq_ignore_ascii_case(cur));
    match idx {
        Some(i) if i + 1 < TAG_COLOR_SWATCHES.len() => {
            Some(TAG_COLOR_SWATCHES[i + 1].to_string())
        }
        Some(_) => None,
        None => Some(TAG_COLOR_SWATCHES[0].to_string()),
    }
}

impl LocalPagesView {
    pub(super) fn render_tags_utility_card(
        &self,
        dark: bool,
        card_bg: gpui::Rgba,
        border_subtle: gpui::Rgba,
        pill_bg: gpui::Rgba,
        muted: gpui::Rgba,
        tags_open: bool,
        locale: UiLocale,
    ) -> gpui::Div {
        let curation = &self.model.curation;
        let act_create = self.actions.clone();
        let act_assign = self.actions.clone();
        let act_reread = self.actions.clone();
        let act_tags = self.actions.clone();

        let has_draft_name = !curation.tag_create_name.trim().is_empty();
        let active_filter_id = curation.active_tag_filter_id.clone();
        let total_tags = curation.tags.len().max(self.model.tags.len());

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

        // Filter chip strip: guarantees `music-tags-filter-0` ALWAYS mounts even on fresh DB!
        let mut filter_chips = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.0));

        if !curation.tags.is_empty() {
            for (idx, tag) in curation.tags.iter().take(12).enumerate() {
                let audit_id = format!("music-tags-filter-{idx}");
                let tid = tag.id.clone();
                let is_active = active_filter_id.as_deref() == Some(tag.id.as_str());
                let act_filter = self.actions.clone();
                let dot_color = tag
                    .color
                    .as_deref()
                    .and_then(parse_tag_hex_color)
                    .unwrap_or(rgb(0x60a5fa));

                filter_chips = filter_chips.child(
                    div()
                        .on_children_prepainted(move |bounds, _, cx| {
                            twilight_ui::audit::record(audit_id.clone(), bounds, cx);
                        })
                        .id(SharedString::from(format!("music-tags-filter-{idx}")))
                        .px(px(9.0))
                        .py(px(3.5))
                        .rounded_full()
                        .bg(if is_active { accent_bg } else { pill_bg })
                        .border_1()
                        .border_color(if is_active {
                            accent_border
                        } else {
                            border_subtle
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(5.0))
                        .text_size(px(11.0))
                        .font_weight(if is_active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            act_filter.dispatch(&LocalPagesAction::Curation(
                                CurationAction::TagToggleFilter(if is_active {
                                    None
                                } else {
                                    Some(tid.clone())
                                }),
                            ));
                        })
                        .child(div().size(px(7.0)).rounded_full().bg(dot_color))
                        .child(format!("{} ({})", tag.name, tag.member_count)),
                );
            }
            if active_filter_id.is_some() {
                let act_clear = self.actions.clone();
                filter_chips = filter_chips.child(
                    div()
                        .on_children_prepainted(|bounds, _, cx| {
                            twilight_ui::audit::record(
                                "music-tags-filter-clear".to_string(),
                                bounds,
                                cx,
                            );
                        })
                        .id("music-tags-filter-clear")
                        .px(px(8.0))
                        .py(px(3.5))
                        .rounded_full()
                        .bg(pill_bg)
                        .border_1()
                        .border_color(border_subtle)
                        .text_size(px(11.0))
                        .text_color(muted)
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            act_clear.dispatch(&LocalPagesAction::Curation(
                                CurationAction::TagToggleFilter(None),
                            ));
                        })
                        .child(l(locale, "清除筛选", "Clear Filter")),
                );
            }
        } else if !self.model.tags.is_empty() {
            for (idx, (tag_name, count)) in self.model.tags.iter().take(12).enumerate() {
                let audit_id = format!("music-tags-filter-{idx}");
                let tname = tag_name.clone();
                let is_active = active_filter_id.as_deref() == Some(tag_name.as_str());
                let act_filter = self.actions.clone();
                filter_chips = filter_chips.child(
                    div()
                        .on_children_prepainted(move |bounds, _, cx| {
                            twilight_ui::audit::record(audit_id.clone(), bounds, cx);
                        })
                        .id(SharedString::from(format!("music-tags-filter-{idx}")))
                        .px(px(9.0))
                        .py(px(3.5))
                        .rounded_full()
                        .bg(if is_active { accent_bg } else { pill_bg })
                        .border_1()
                        .border_color(if is_active {
                            accent_border
                        } else {
                            border_subtle
                        })
                        .text_size(px(11.0))
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            act_filter.dispatch(&LocalPagesAction::Curation(
                                CurationAction::TagToggleFilter(if is_active {
                                    None
                                } else {
                                    Some(tname.clone())
                                }),
                            ));
                        })
                        .child(format!("{tag_name} ({count})")),
                );
            }
        } else {
            let act_all = self.actions.clone();
            filter_chips = filter_chips.child(
                div()
                    .on_children_prepainted(|bounds, _, cx| {
                        twilight_ui::audit::record(
                            "music-tags-filter-0".to_string(),
                            bounds,
                            cx,
                        );
                    })
                    .id("music-tags-filter-0")
                    .px(px(9.0))
                    .py(px(3.5))
                    .rounded_full()
                    .bg(if active_filter_id.is_none() {
                        accent_bg
                    } else {
                        pill_bg
                    })
                    .border_1()
                    .border_color(if active_filter_id.is_none() {
                        accent_border
                    } else {
                        border_subtle
                    })
                    .text_size(px(11.0))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        act_all.dispatch(&LocalPagesAction::Curation(
                            CurationAction::TagToggleFilter(None),
                        ));
                    })
                    .child(l(locale, "全部标签", "All Tags")),
            );
        }

        let assign_tag_id = active_filter_id.or_else(|| curation.tags.first().map(|t| t.id.clone()));

        div()
            .flex_1()
            .min_w(px(300.0))
            .px(px(16.0))
            .py(px(12.0))
            .rounded(px(12.0))
            .bg(card_bg)
            .border_1()
            .border_color(border_subtle)
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::BOLD)
                                    .child(l(locale, "音乐库标签", "Library Tags")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(format!("({total_tags})")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .on_children_prepainted(|bounds, _, cx| {
                                        twilight_ui::audit::record(
                                            "music-tags-create".to_string(),
                                            bounds,
                                            cx,
                                        );
                                    })
                                    .id("music-tags-create")
                                    .px(px(9.0))
                                    .py(px(5.0))
                                    .rounded(px(8.0))
                                    .bg(accent_bg)
                                    .border_1()
                                    .border_color(accent_border)
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        if has_draft_name {
                                            act_create.dispatch(&LocalPagesAction::Curation(
                                                CurationAction::TagCreate,
                                            ));
                                        } else {
                                            act_create.dispatch(&LocalPagesAction::SetDetailSection(
                                                LibraryDetailSection::MusicTags,
                                            ));
                                        }
                                    })
                                    .child(l(locale, "+ 新建标签", "+ New Tag")),
                            )
                            .child(
                                div()
                                    .on_children_prepainted(|bounds, _, cx| {
                                        twilight_ui::audit::record(
                                            "music-tags-assign".to_string(),
                                            bounds,
                                            cx,
                                        );
                                    })
                                    .id("music-tags-assign")
                                    .px(px(9.0))
                                    .py(px(5.0))
                                    .rounded(px(8.0))
                                    .bg(pill_bg)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_assign.dispatch(&LocalPagesAction::Curation(
                                            CurationAction::TagAssignSelected(
                                                assign_tag_id.clone(),
                                            ),
                                        ));
                                    })
                                    .child(l(locale, "打标签", "Tag Selected")),
                            )
                            .child(
                                div()
                                    .on_children_prepainted(|bounds, _, cx| {
                                        twilight_ui::audit::record(
                                            "sl-reread-tags".to_string(),
                                            bounds,
                                            cx,
                                        );
                                    })
                                    .id("sl-reread-tags")
                                    .px(px(6.0))
                                    .py(px(4.0))
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_reread.dispatch(&LocalPagesAction::RefreshLibrary);
                                    })
                                    .child(l(locale, "重新读取标签", "Reread Tags")),
                            )
                            .child(
                                div()
                                    .on_children_prepainted(|bounds, _, cx| {
                                        twilight_ui::audit::record(
                                            "sl-manage-tags".to_string(),
                                            bounds,
                                            cx,
                                        );
                                    })
                                    .id("sl-manage-tags")
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(8.0))
                                    .bg(pill_bg)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_tags.dispatch(&LocalPagesAction::SetDetailSection(
                                            if tags_open {
                                                LibraryDetailSection::Tracks
                                            } else {
                                                LibraryDetailSection::MusicTags
                                            },
                                        ));
                                    })
                                    .child(if tags_open {
                                        l(locale, "收起标签", "Collapse Tags")
                                    } else {
                                        l(locale, "管理标签", "Manage Tags")
                                    }),
                            ),
                    ),
            )
            .child(filter_chips)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_tags_panel(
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
        let act_name_change = self.actions.clone();
        let act_name_submit = self.actions.clone();
        let act_create_btn = self.actions.clone();

        let create_focus = window
            .use_keyed_state("music-tags-create-focus", cx, |_, app| app.focus_handle())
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
        let danger_bg = if dark {
            rgba(0xef444424)
        } else {
            rgba(0xef444414)
        };

        // Create form row with 8 color swatches
        let mut swatches = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(5.0));
        for (c_idx, hex) in TAG_COLOR_SWATCHES.iter().enumerate() {
            let is_picked = curation
                .tag_create_color
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(hex));
            let audit_id = format!("music-tags-create-color-{c_idx}");
            let act_col = self.actions.clone();
            let hex_owned = (*hex).to_string();
            let swatch_rgb = parse_tag_hex_color(hex).unwrap_or(rgb(0x3b82f6));
            swatches = swatches.child(
                div()
                    .on_children_prepainted(move |bounds, _, cx| {
                        twilight_ui::audit::record(audit_id.clone(), bounds, cx);
                    })
                    .id(SharedString::from(format!(
                        "music-tags-create-color-{c_idx}"
                    )))
                    .size(px(18.0))
                    .rounded_full()
                    .bg(swatch_rgb)
                    .border_2()
                    .border_color(if is_picked {
                        rgb(0xffffff)
                    } else {
                        rgba(0x00000000)
                    })
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        act_col.dispatch(&LocalPagesAction::Curation(
                            CurationAction::TagCreateColorDraft(if is_picked {
                                None
                            } else {
                                Some(hex_owned.clone())
                            }),
                        ));
                    })
                    .child(div().size_full()),
            );
        }

        let create_row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .w(px(220.0))
                    .on_children_prepainted(|bounds, _, cx| {
                        twilight_ui::audit::record(
                            "music-tags-create-input".to_string(),
                            bounds,
                            cx,
                        );
                    })
                    .child(
                        BohrInput::new(
                            "music-tags-create-input",
                            curation.tag_create_name.clone(),
                        )
                        .placeholder(l(locale, "输入新标签名称…", "Enter new tag name…"))
                        .max_length(80)
                        .font_size(12.0)
                        .h(px(30.0))
                        .track_focus(create_focus)
                        .on_change(move |v, _, _| {
                            act_name_change.dispatch(&LocalPagesAction::Curation(
                                CurationAction::TagCreateNameDraft(v),
                            ));
                        })
                        .on_submit(move |_, _, _| {
                            act_name_submit.dispatch(&LocalPagesAction::Curation(
                                CurationAction::TagCreate,
                            ));
                        }),
                    ),
            )
            .child(swatches)
            .child(
                div()
                    .on_children_prepainted(|bounds, _, cx| {
                        twilight_ui::audit::record(
                            "music-tags-create-submit".to_string(),
                            bounds,
                            cx,
                        );
                    })
                    .id("music-tags-create-submit")
                    .px(px(12.0))
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .bg(accent_bg)
                    .border_1()
                    .border_color(accent_border)
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        act_create_btn.dispatch(&LocalPagesAction::Curation(
                            CurationAction::TagCreate,
                        ));
                    })
                    .child(l(locale, "创建标签", "Create Tag")),
            );

        let mut root = div()
            .id("sl-tags-panel-scroll")
            .flex_shrink_0()
            .max_h(px(280.0))
            .overflow_y_scroll()
            .p(px(14.0))
            .rounded(px(12.0))
            .bg(card_bg)
            .border_1()
            .border_color(border_subtle)
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if locale.is_en() {
                                format!(
                                    "Personal Tags · {} total · {} selected",
                                    curation.tags.len().max(self.model.tags.len()),
                                    self.selection.selected_count()
                                )
                            } else {
                                format!(
                                    "个人标签管理 · 共 {} 个 · 已选 {} 首歌曲",
                                    curation.tags.len().max(self.model.tags.len()),
                                    self.selection.selected_count()
                                )
                            }),
                    ),
            )
            .child(create_row);

        if let Some(notice) = &curation.status_notice
            && !notice.is_empty()
        {
            root = root.child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(0x60a5fa))
                    .child(notice.clone()),
            );
        }

        if let Some(src_id) = &curation.tag_merge_source_id {
            let src_name = curation
                .tags
                .iter()
                .find(|t| &t.id == src_id)
                .map_or(src_id.as_str(), |t| t.name.as_str());
            let act_cancel_merge = self.actions.clone();
            root = root.child(
                div()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .bg(accent_bg)
                    .border_1()
                    .border_color(accent_border)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(11.5))
                            .child(if locale.is_en() {
                                format!("Merging \"{src_name}\": click \"Merge Here\" on the target tag")
                            } else {
                                format!("正在合并「{src_name}」：请点击目标标签的「合并到此」")
                            }),
                    )
                    .child(
                        div()
                            .on_children_prepainted(|bounds, _, cx| {
                                twilight_ui::audit::record(
                                    "music-tags-merge-cancel".to_string(),
                                    bounds,
                                    cx,
                                );
                            })
                            .id("music-tags-merge-cancel")
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(6.0))
                            .bg(pill_bg)
                            .text_size(px(11.0))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                act_cancel_merge.dispatch(&LocalPagesAction::Curation(
                                    CurationAction::TagStartMerge(None),
                                ));
                            })
                            .child(l(locale, "取消合并", "Cancel Merge")),
                    ),
            );
        }

        if curation.tags.is_empty() {
            root = root.child(
                div()
                    .py(px(6.0))
                    .text_size(px(12.0))
                    .text_color(muted)
                    .child(l(
                        locale,
                        "还没有自定义标签，请在上方输入名称创建一个。",
                        "No custom tags yet. Enter a name above to create one.",
                    )),
            );
        } else {
            let mut list = div().flex().flex_col().gap(px(6.0));
            for (idx, tag) in curation.tags.iter().enumerate() {
                let is_active_filter =
                    curation.active_tag_filter_id.as_deref() == Some(tag.id.as_str());
                let is_renaming = curation.tag_rename_id.as_deref() == Some(tag.id.as_str());
                let is_confirm_del =
                    curation.tag_delete_confirm_id.as_deref() == Some(tag.id.as_str());
                let merge_src = curation.tag_merge_source_id.clone();

                let dot_color = tag
                    .color
                    .as_deref()
                    .and_then(parse_tag_hex_color)
                    .unwrap_or(rgb(0x60a5fa));

                let color_audit = format!("music-tags-color-{idx}");
                let filter_audit = format!("music-tags-row-filter-{idx}");
                let assign_audit = format!("music-tags-assign-{idx}");
                let play_audit = format!("music-tags-play-{idx}");
                let rename_audit = format!("music-tags-rename-{idx}");
                let merge_audit = format!("music-tags-merge-{idx}");
                let delete_audit = format!("music-tags-delete-{idx}");

                let tid_color = tag.id.clone();
                let tid_filter = tag.id.clone();
                let tid_assign = tag.id.clone();
                let tid_play = tag.id.clone();
                let tid_rename = tag.id.clone();
                let tid_merge = tag.id.clone();
                let tid_delete = tag.id.clone();

                let act_color = self.actions.clone();
                let act_filter = self.actions.clone();
                let act_assign = self.actions.clone();
                let act_play = self.actions.clone();
                let act_rename = self.actions.clone();
                let act_merge = self.actions.clone();
                let act_delete = self.actions.clone();

                let is_merge_target = merge_src
                    .as_deref()
                    .is_some_and(|src| src != tag.id.as_str());

                let row = div()
                    .px(px(10.0))
                    .py(px(7.0))
                    .rounded(px(8.0))
                    .bg(if is_active_filter { accent_bg } else { pill_bg })
                    .border_1()
                    .border_color(if is_active_filter {
                        accent_border
                    } else {
                        border_subtle
                    })
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .on_children_prepainted(move |bounds, _, cx| {
                                        twilight_ui::audit::record(color_audit.clone(), bounds, cx);
                                    })
                                    .id(SharedString::from(format!("music-tags-color-{idx}")))
                                    .px(px(6.0))
                                    .py(px(3.0))
                                    .rounded(px(6.0))
                                    .bg(card_bg)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(4.0))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_color.dispatch(&LocalPagesAction::Curation(
                                            CurationAction::TagCycleColor(tid_color.clone()),
                                        ));
                                    })
                                    .child(div().size(px(10.0)).rounded_full().bg(dot_color))
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(muted)
                                            .child(l(locale, "换色", "Color")),
                                    ),
                            )
                            .child(
                                div()
                                    .on_children_prepainted(move |bounds, _, cx| {
                                        twilight_ui::audit::record(
                                            filter_audit.clone(),
                                            bounds,
                                            cx,
                                        );
                                    })
                                    .id(SharedString::from(format!(
                                        "music-tags-row-filter-{idx}"
                                    )))
                                    .flex()
                                    .flex_row()
                                    .items_baseline()
                                    .gap(px(6.0))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_filter.dispatch(&LocalPagesAction::Curation(
                                            CurationAction::TagToggleFilter(if is_active_filter {
                                                None
                                            } else {
                                                Some(tid_filter.clone())
                                            }),
                                        ));
                                    })
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(tag.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(muted)
                                            .child(if locale.is_en() {
                                                format!("{} tracks", tag.member_count)
                                            } else {
                                                format!("{} 首", tag.member_count)
                                            }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .on_children_prepainted(move |bounds, _, cx| {
                                        twilight_ui::audit::record(
                                            assign_audit.clone(),
                                            bounds,
                                            cx,
                                        );
                                    })
                                    .id(SharedString::from(format!("music-tags-assign-{idx}")))
                                    .px(px(8.0))
                                    .py(px(3.5))
                                    .rounded(px(6.0))
                                    .bg(card_bg)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .text_size(px(11.0))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_assign.dispatch(&LocalPagesAction::Curation(
                                            CurationAction::TagAssignSelected(Some(
                                                tid_assign.clone(),
                                            )),
                                        ));
                                    })
                                    .child(l(locale, "应用到所选", "Apply")),
                            )
                            .child(
                                div()
                                    .on_children_prepainted(move |bounds, _, cx| {
                                        twilight_ui::audit::record(play_audit.clone(), bounds, cx);
                                    })
                                    .id(SharedString::from(format!("music-tags-play-{idx}")))
                                    .px(px(8.0))
                                    .py(px(3.5))
                                    .rounded(px(6.0))
                                    .bg(card_bg)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .text_size(px(11.0))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_play.dispatch(&LocalPagesAction::Curation(
                                            CurationAction::TagPlay(tid_play.clone()),
                                        ));
                                    })
                                    .child(l(locale, "播放", "Play")),
                            )
                            .child(
                                div()
                                    .on_children_prepainted(move |bounds, _, cx| {
                                        twilight_ui::audit::record(
                                            rename_audit.clone(),
                                            bounds,
                                            cx,
                                        );
                                    })
                                    .id(SharedString::from(format!("music-tags-rename-{idx}")))
                                    .px(px(8.0))
                                    .py(px(3.5))
                                    .rounded(px(6.0))
                                    .bg(card_bg)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .text_size(px(11.0))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_rename.dispatch(&LocalPagesAction::Curation(
                                            CurationAction::TagBeginRename(Some(
                                                tid_rename.clone(),
                                            )),
                                        ));
                                    })
                                    .child(l(locale, "重命名", "Rename")),
                            )
                            .child(
                                div()
                                    .on_children_prepainted(move |bounds, _, cx| {
                                        twilight_ui::audit::record(merge_audit.clone(), bounds, cx);
                                    })
                                    .id(SharedString::from(format!("music-tags-merge-{idx}")))
                                    .px(px(8.0))
                                    .py(px(3.5))
                                    .rounded(px(6.0))
                                    .bg(if is_merge_target { accent_bg } else { card_bg })
                                    .border_1()
                                    .border_color(if is_merge_target {
                                        accent_border
                                    } else {
                                        border_subtle
                                    })
                                    .text_size(px(11.0))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        if let Some(src) = merge_src.clone()
                                            && src != tid_merge
                                        {
                                            act_merge.dispatch(&LocalPagesAction::Curation(
                                                CurationAction::TagCommitMerge {
                                                    source_id: src,
                                                    target_id: tid_merge.clone(),
                                                },
                                            ));
                                        } else {
                                            act_merge.dispatch(&LocalPagesAction::Curation(
                                                CurationAction::TagStartMerge(Some(
                                                    tid_merge.clone(),
                                                )),
                                            ));
                                        }
                                    })
                                    .child(if is_merge_target {
                                        l(locale, "合并到此", "Merge Here")
                                    } else {
                                        l(locale, "合并", "Merge")
                                    }),
                            )
                            .child(
                                div()
                                    .on_children_prepainted(move |bounds, _, cx| {
                                        twilight_ui::audit::record(
                                            delete_audit.clone(),
                                            bounds,
                                            cx,
                                        );
                                    })
                                    .id(SharedString::from(format!("music-tags-delete-{idx}")))
                                    .px(px(8.0))
                                    .py(px(3.5))
                                    .rounded(px(6.0))
                                    .bg(danger_bg)
                                    .border_1()
                                    .border_color(rgba(0xef444455))
                                    .text_size(px(11.0))
                                    .text_color(rgb(0xf87171))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_delete.dispatch(&LocalPagesAction::Curation(
                                            CurationAction::TagDeleteConfirm(Some(
                                                tid_delete.clone(),
                                            )),
                                        ));
                                    })
                                    .child(l(locale, "删除", "Delete")),
                            ),
                    );

                list = list.child(row);

                if is_renaming {
                    let rename_focus = window
                        .use_keyed_state("music-tags-rename-focus", cx, |_, app| {
                            app.focus_handle()
                        })
                        .read(cx)
                        .clone();
                    let act_rdraft = self.actions.clone();
                    let act_rsub = self.actions.clone();
                    let act_rsave = self.actions.clone();
                    let act_rcancel = self.actions.clone();
                    list = list.child(
                        div()
                            .ml(px(16.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .w(px(200.0))
                                    .on_children_prepainted(|bounds, _, cx| {
                                        twilight_ui::audit::record(
                                            "music-tags-rename-input".to_string(),
                                            bounds,
                                            cx,
                                        );
                                    })
                                    .child(
                                        BohrInput::new(
                                            "music-tags-rename-input",
                                            curation.tag_rename_name.clone(),
                                        )
                                        .placeholder(l(
                                            locale,
                                            "输入新标签名称…",
                                            "Enter new tag name…",
                                        ))
                                        .max_length(80)
                                        .font_size(11.5)
                                        .h(px(28.0))
                                        .track_focus(rename_focus)
                                        .on_change(move |v, _, _| {
                                            act_rdraft.dispatch(&LocalPagesAction::Curation(
                                                CurationAction::TagRenameDraft(v),
                                            ));
                                        })
                                        .on_submit(move |_, _, _| {
                                            act_rsub.dispatch(&LocalPagesAction::Curation(
                                                CurationAction::TagCommitRename,
                                            ));
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .on_children_prepainted(|bounds, _, cx| {
                                        twilight_ui::audit::record(
                                            "music-tags-rename-save".to_string(),
                                            bounds,
                                            cx,
                                        );
                                    })
                                    .id("music-tags-rename-save")
                                    .px(px(9.0))
                                    .py(px(4.0))
                                    .rounded(px(6.0))
                                    .bg(accent_bg)
                                    .border_1()
                                    .border_color(accent_border)
                                    .text_size(px(11.5))
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_rsave.dispatch(&LocalPagesAction::Curation(
                                            CurationAction::TagCommitRename,
                                        ));
                                    })
                                    .child(l(locale, "保存", "Save")),
                            )
                            .child(
                                div()
                                    .on_children_prepainted(|bounds, _, cx| {
                                        twilight_ui::audit::record(
                                            "music-tags-rename-cancel".to_string(),
                                            bounds,
                                            cx,
                                        );
                                    })
                                    .id("music-tags-rename-cancel")
                                    .px(px(9.0))
                                    .py(px(4.0))
                                    .rounded(px(6.0))
                                    .bg(pill_bg)
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_rcancel.dispatch(&LocalPagesAction::Curation(
                                            CurationAction::TagBeginRename(None),
                                        ));
                                    })
                                    .child(l(locale, "取消", "Cancel")),
                            ),
                    );
                }

                if is_confirm_del {
                    let del_id = tag.id.clone();
                    let act_dconfirm = self.actions.clone();
                    let act_dcancel = self.actions.clone();
                    list = list.child(
                        div()
                            .ml(px(16.0))
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(8.0))
                            .bg(danger_bg)
                            .border_1()
                            .border_color(rgba(0xef444466))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(rgb(0xfca5a5))
                                    .child(if locale.is_en() {
                                        format!(
                                            "Delete tag \"{}\"? Only removes tag assignments; local audio files are kept.",
                                            tag.name
                                        )
                                    } else {
                                        format!(
                                            "确认删除标签「{}」？仅移除标签引用，不删除本地音频文件。",
                                            tag.name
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
                                            .on_children_prepainted(|bounds, _, cx| {
                                                twilight_ui::audit::record(
                                                    "music-tags-delete-confirm".to_string(),
                                                    bounds,
                                                    cx,
                                                );
                                            })
                                            .id("music-tags-delete-confirm")
                                            .px(px(9.0))
                                            .py(px(4.0))
                                            .rounded(px(6.0))
                                            .bg(rgb(0xdc2626))
                                            .text_color(rgb(0xffffff))
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_dconfirm.dispatch(&LocalPagesAction::Curation(
                                                    CurationAction::TagDeleteCommit(del_id.clone()),
                                                ));
                                            })
                                            .child(l(locale, "确认删除", "Confirm Delete")),
                                    )
                                    .child(
                                        div()
                                            .on_children_prepainted(|bounds, _, cx| {
                                                twilight_ui::audit::record(
                                                    "music-tags-delete-cancel".to_string(),
                                                    bounds,
                                                    cx,
                                                );
                                            })
                                            .id("music-tags-delete-cancel")
                                            .px(px(9.0))
                                            .py(px(4.0))
                                            .rounded(px(6.0))
                                            .bg(pill_bg)
                                            .text_size(px(11.0))
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_dcancel.dispatch(&LocalPagesAction::Curation(
                                                    CurationAction::TagDeleteConfirm(None),
                                                ));
                                            })
                                            .child(l(locale, "保留", "Keep")),
                                    ),
                            ),
                    );
                }
            }
            root = root.child(list);
        }

        root.into_any_element()
    }
}
