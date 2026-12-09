use super::{AlbumRatingIntent, Panel};
use gpui::{AnyElement, App, Div, FontWeight, Window, div, prelude::*, px};
use serde::{Deserialize, Serialize};
use twilight_core::twilight_db::music_tags::{self, PAGE_SIZE, Snapshot, Tag};
use twilight_ui::{ActiveLocaleState, ActiveThemeState, BohrInput, UiLocale, l};

/// Shared 8-color palette for personal tag color swatches (`F07-T1-04`).
pub const TAG_COLOR_SWATCHES: &[&str] = &[
    "#ef4444", "#f97316", "#eab308", "#22c55e", "#06b6d4", "#3b82f6", "#8b5cf6", "#ec4899",
];

fn parse_tag_hex_color(hex: &str) -> Option<gpui::Rgba> {
    let trimmed = hex.trim().strip_prefix('#')?;
    if trimmed.len() != 6 {
        return None;
    }
    u32::from_str_radix(trimmed, 16).ok().map(gpui::rgb)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TagEdit {
    Create(String),
    Rename {
        id: String,
        name: String,
    },
    Delete {
        id: String,
        name: String,
    },
    Member {
        id: String,
        name: String,
        entity: String,
        present: bool,
    },
    Color {
        id: String,
        name: String,
        color: Option<String>,
    },
}
impl TagEdit {
    pub const COLOR_SWATCHES: &'static [&'static str] = TAG_COLOR_SWATCHES;

    pub fn next_color(current: Option<&str>) -> Option<String> {
        let Some(cur) = current.map(str::trim).filter(|s| !s.is_empty()) else {
            return Some(TAG_COLOR_SWATCHES[0].to_string());
        };
        match TAG_COLOR_SWATCHES
            .iter()
            .position(|swatch| swatch.eq_ignore_ascii_case(cur))
        {
            Some(idx) if idx + 1 < TAG_COLOR_SWATCHES.len() => {
                Some(TAG_COLOR_SWATCHES[idx + 1].to_string())
            }
            Some(_) => None,
            None => Some(TAG_COLOR_SWATCHES[0].to_string()),
        }
    }

    pub fn id(&self) -> Option<&str> {
        match self {
            Self::Create(_) => None,
            Self::Delete { id, .. }
            | Self::Rename { id, .. }
            | Self::Member { id, .. }
            | Self::Color { id, .. } => Some(id),
        }
    }
    pub fn label_for(&self, locale: UiLocale) -> String {
        match self {
            Self::Create(s) => match locale {
                UiLocale::ZhCn => format!("创建「{s}」"),
                UiLocale::EnUs => format!("Create \"{s}\""),
            },
            Self::Rename { name, .. } => match locale {
                UiLocale::ZhCn => format!("重命名为「{name}」"),
                UiLocale::EnUs => format!("Rename to \"{name}\""),
            },
            Self::Delete { name, .. } => match locale {
                UiLocale::ZhCn => format!("删除「{name}」"),
                UiLocale::EnUs => format!("Delete \"{name}\""),
            },
            Self::Member { name, present, .. } => match locale {
                UiLocale::ZhCn => format!("{}「{name}」", if *present { "加入" } else { "移出" }),
                UiLocale::EnUs => format!(
                    "{} \"{name}\"",
                    if *present { "Add to" } else { "Remove from" }
                ),
            },
            Self::Color { name, color, .. } => match (locale, color.as_deref()) {
                (UiLocale::ZhCn, Some(hex)) => format!("设置「{name}」颜色为 {hex}"),
                (UiLocale::EnUs, Some(hex)) => format!("Set \"{name}\" color to {hex}"),
                (UiLocale::ZhCn, None) => format!("清除「{name}」颜色"),
                (UiLocale::EnUs, None) => format!("Clear \"{name}\" color"),
            },
        }
    }
    pub fn label(&self) -> String {
        self.label_for(UiLocale::ZhCn)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TagPageKind {
    Assigned,
    List,
    Members,
    Recordings,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TagIntent {
    Toggle,
    Refresh,
    Select(Option<String>),
    Page(TagPageKind, usize),
    CreateName(String),
    RenameName(String),
    BeginRename(Option<String>),
    ConfirmDelete(Option<String>),
    Edit(TagEdit),
    Retry,
    Discard,
    Play(Option<String>),
    CancelPlay,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumTagsModel {
    pub detail: bool,
    pub generation: u64,
    pub entity_id: String,
    pub opened: bool,
    pub loading: bool,
    pub playing: bool,
    pub blocked: bool,
    pub snapshot: Option<Snapshot>,
    pub create_name: String,
    pub rename_id: Option<String>,
    pub rename_name: String,
    pub delete: Option<Tag>,
    pub retained: Option<TagEdit>,
    pub error: Option<String>,
    pub notice: Option<String>,
}
impl AlbumTagsModel {
    pub const TAG_COLOR_SWATCHES: &'static [&'static str] = TAG_COLOR_SWATCHES;

    pub fn materialize(&self, draft: &TagEdit) -> Option<(String, music_tags::Mutation)> {
        let get = |id: &str| self.find_tag(id);
        let mutation = match draft {
            TagEdit::Create(name) => music_tags::Mutation::Create {
                name: name.clone(),
                tags_revision: self.snapshot.as_ref()?.token.tags_revision,
            },
            TagEdit::Rename { id, name } => music_tags::Mutation::Rename {
                id: id.clone(),
                name: name.clone(),
                name_revision: get(id)?.name_revision,
            },
            TagEdit::Delete { id, .. } => {
                let t = get(id)?;
                music_tags::Mutation::Delete {
                    id: id.clone(),
                    name_revision: t.name_revision,
                    members_revision: t.members_revision,
                }
            }
            TagEdit::Member {
                id,
                entity,
                present,
                ..
            } => {
                return Some((
                    entity.clone(),
                    music_tags::Mutation::Member {
                        id: id.clone(),
                        present: *present,
                        members_revision: get(id)?.members_revision,
                    },
                ));
            }
            TagEdit::Color { id, color, .. } => {
                let _ = get(id)?;
                music_tags::Mutation::SetColor {
                    id: id.clone(),
                    color: color.clone(),
                }
            }
        };
        Some((self.entity_id.clone(), mutation))
    }
    pub fn find_tag(&self, id: &str) -> Option<&Tag> {
        let s = self.snapshot.as_ref()?;
        s.assigned
            .items
            .iter()
            .chain(s.list.iter().flat_map(|p| p.items.iter()))
            .chain(s.selected.iter().map(|d| &d.tag))
            .chain(s.retained.iter())
            .find(|t| t.id == id)
    }
    pub fn ready(&self) -> bool {
        self.snapshot.is_some() && !self.blocked && !self.loading
    }
    pub fn wrap(&self, intent: TagIntent) -> AlbumRatingIntent {
        AlbumRatingIntent::Tags {
            detail: self.detail,
            generation: self.generation,
            intent,
        }
    }
}
impl Panel<'_> {
    fn tag_btn(
        &self,
        m: &AlbumTagsModel,
        key: &str,
        label: &str,
        intent: TagIntent,
        enabled: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let theme = cx.global::<ActiveThemeState>();
        let p = &theme.palette;
        let primary = p.primary;
        let ink = theme.tokens.color_opt("--te-primary-600").unwrap_or(
            theme
                .tokens
                .color_opt("--te-neutral-800")
                .unwrap_or(p.neutral_900),
        );
        let danger = theme
            .tokens
            .color_opt("--te-danger")
            .unwrap_or(gpui::rgb(0xd9534f).into());
        let is_toggle = key == "tags-toggle";
        let chip = key.starts_with("tags-chip-");
        let remove = key.starts_with("tags-unassign-");
        let soft = is_toggle || key.starts_with("tags-assign-") || key.starts_with("tags-start-");
        let important = matches!(
            key,
            "tags-create" | "tags-save-name" | "tags-retry" | "tags-play"
        );
        let destructive = key == "tags-delete-confirm"
            || key.starts_with("tags-delete-") && key != "tags-delete-cancel";
        let locale = ActiveLocaleState::current(cx);
        let a11y = match &intent {
            TagIntent::Edit(TagEdit::Member {
                name,
                entity,
                present,
                ..
            }) if entity == &m.entity_id => match locale {
                UiLocale::ZhCn => format!(
                    "将当前条目{} {name}",
                    if *present { "加入" } else { "移出" }
                ),
                UiLocale::EnUs => format!(
                    "{} current item {} {name}",
                    if *present { "Add" } else { "Remove" },
                    if *present { "to" } else { "from" }
                ),
            },
            _ => label.to_string(),
        };
        let hover = p.hover_bg;
        let b = div()
            .id(self.id(key))
            .aria_label(a11y)
            .flex()
            .items_center()
            .justify_center()
            .px(px(if remove {
                8.
            } else if chip {
                10.
            } else {
                11.
            }))
            .py(px(if is_toggle && self.compact {
                2.
            } else if chip || remove {
                4.
            } else {
                6.
            }))
            .rounded(px(if is_toggle && self.compact { 24. } else { 8. }))
            .border_1()
            .border_color(if matches!(key, "tags-refresh" | "tags-close-selection") {
                gpui::Hsla::transparent_black()
            } else if destructive {
                p.card_border.blend(danger.opacity(0.35))
            } else if soft || important {
                p.card_border
                    .blend(primary.opacity(if important { 0.45 } else { 0.3 }))
            } else {
                p.card_border
            })
            .text_color(if destructive {
                danger
            } else if remove {
                p.neutral_500
            } else if important || soft || chip {
                ink
            } else {
                theme
                    .tokens
                    .color_opt("--te-neutral-800")
                    .unwrap_or(p.neutral_900)
            })
            .text_size(px(if is_toggle {
                12.
            } else if remove {
                11.5
            } else {
                12.5
            }))
            .line_height(px(if is_toggle {
                18.
            } else if remove {
                17.25
            } else {
                18.75
            }))
            .when(important, |d| {
                d.bg(primary.opacity(0.14))
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .when(chip || remove, |d| d.border_0().rounded_none())
            .when(remove, |d| {
                d.border_l_1().border_color(primary.opacity(0.25))
            })
            .when(is_toggle && m.opened, |d| d.bg(hover))
            .child(label.to_owned())
            .when(enabled, |d| d.hover(move |s| s.bg(hover)));
        self.action_button(key, b, m.wrap(intent), enabled, window, cx)
    }
    fn tag_field(
        &self,
        m: &AlbumTagsModel,
        rename: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let id = self.id(if rename {
            "tags-rename-input"
        } else {
            "tags-create-input"
        });
        let current = if rename {
            &m.rename_name
        } else {
            &m.create_name
        };
        let focus = window
            .use_keyed_state(format!("{id}-focus"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        if let Some(order) = &self.focus_order {
            order.borrow_mut().push(focus.clone());
        }
        let edit = self.send.clone();
        let submit = self.send.clone();
        let detail = m.detail;
        let rev = m.generation;
        let rename_id = m.rename_id.clone();
        let mark = id.clone();
        let locale = ActiveLocaleState::current(cx);
        let input = BohrInput::new(id, current.clone())
            .placeholder(if rename {
                l(locale, "标签新名称", "New tag name")
            } else {
                l(locale, "输入新标签名称…", "Enter new tag name…")
            })
            .max_length(80)
            .track_focus(focus)
            .disabled(!m.ready())
            .font_size(12.)
            .flex_1()
            .min_w_0()
            .h(px(32.))
            .on_change(move |v, _, _| {
                edit(AlbumRatingIntent::Tags {
                    detail,
                    generation: rev,
                    intent: if rename {
                        TagIntent::RenameName(v)
                    } else {
                        TagIntent::CreateName(v)
                    },
                })
            })
            .on_submit(move |v, _, _| {
                if music_tags::name_value(v).is_ok() {
                    let intent = if let Some(id) = rename_id.as_ref().filter(|_| rename) {
                        TagEdit::Rename {
                            id: id.clone(),
                            name: v.to_string(),
                        }
                    } else {
                        TagEdit::Create(v.to_string())
                    };
                    submit(AlbumRatingIntent::Tags {
                        detail,
                        generation: rev,
                        intent: TagIntent::Edit(intent),
                    });
                }
            });
        if self.subject.is_none() {
            return input.into_any_element();
        }
        div()
            .flex_1()
            .min_w_0()
            .on_children_prepainted(move |bounds, _, cx| {
                twilight_ui::audit::record(mark.clone(), bounds, cx)
            })
            .child(input)
            .into_any_element()
    }
    fn tag_pages(
        &self,
        m: &AlbumTagsModel,
        kind: TagPageKind,
        offset: usize,
        total: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Div> {
        if total <= PAGE_SIZE && offset == 0 {
            return None;
        }
        let locale = ActiveLocaleState::current(cx);
        let name = match kind {
            TagPageKind::Assigned => l(locale, "已加入标签", "assigned tags"),
            TagPageKind::List => l(locale, "标签", "tags"),
            TagPageKind::Members => l(locale, "引用", "references"),
            TagPageKind::Recordings => l(locale, "库内歌曲", "library tracks"),
        };
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(5.))
                .child(self.tag_btn(
                    m,
                    &format!("tags-{kind:?}-prev"),
                    &match locale {
                        UiLocale::ZhCn => format!("上一页{name}"),
                        UiLocale::EnUs => format!("Previous {name}"),
                    },
                    TagIntent::Page(kind, offset.saturating_sub(PAGE_SIZE)),
                    m.ready() && offset > 0,
                    window,
                    cx,
                ))
                .child(format!(
                    "{}–{} / {total}",
                    (offset + 1).min(total),
                    (offset + PAGE_SIZE).min(total)
                ))
                .child(self.tag_btn(
                    m,
                    &format!("tags-{kind:?}-next"),
                    &match locale {
                        UiLocale::ZhCn => format!("下一页{name}"),
                        UiLocale::EnUs => format!("Next {name}"),
                    },
                    TagIntent::Page(kind, offset + PAGE_SIZE),
                    m.ready() && offset + PAGE_SIZE < total,
                    window,
                    cx,
                )),
        )
    }
    pub(super) fn tags_panel(&self, m: &AlbumTagsModel, window: &mut Window, cx: &mut App) -> Div {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let ready = m.ready();
        let idle = !m.loading;
        let row = || div().flex().flex_wrap().items_center().gap(px(8.));
        let box_ = || {
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .p(px(12.))
                .rounded(px(10.))
                .border_1()
                .border_color(p.card_border)
                .bg(p.neutral_500.opacity(0.04))
        };
        let small = |s: String| {
            div()
                .text_size(px(12.5))
                .line_height(px(18.75))
                .text_color(p.neutral_500)
                .child(s)
        };
        let heading = |s: String| {
            div()
                .font_weight(FontWeight::BOLD)
                .text_size(px(14.))
                .line_height(px(21.))
                .child(s)
        };
        let mut root = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(12.))
            .text_size(px(12.5))
            .line_height(px(18.75))
            .text_color(p.neutral_900)
            .when(!self.compact, |d| {
                d.px(px(16.))
                    .py(px(10.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(p.card_border)
                    .bg(p.card_bg)
            });
        let mut body = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.));
        if let Some(s) = &m.snapshot {
            for (i, t) in s.assigned.items.iter().enumerate() {
                let chip_color = t.color.as_deref().and_then(parse_tag_hex_color);
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .rounded_full()
                        .border_1()
                        .border_color(p.card_border.blend(p.primary.opacity(0.35)))
                        .bg(p.primary.opacity(0.08))
                        .overflow_hidden()
                        .when_some(chip_color, |d, col| {
                            d.child(div().ml(px(8.)).size(px(8.)).rounded_full().bg(col))
                        })
                        .child(self.tag_btn(
                            m,
                            &format!("tags-chip-{i}"),
                            &t.name,
                            TagIntent::Select(Some(t.id.clone())),
                            ready,
                            window,
                            cx,
                        ))
                        .child(self.tag_btn(
                            m,
                            &format!("tags-unassign-{i}"),
                            l(locale, "移出", "Remove"),
                            TagIntent::Edit(TagEdit::Member {
                                id: t.id.clone(),
                                name: t.name.clone(),
                                entity: m.entity_id.clone(),
                                present: false,
                            }),
                            ready,
                            window,
                            cx,
                        )),
                );
            }
            if !self.compact && s.assigned.total == 0 {
                body = body.child(small(
                    l(locale, "此条目还没有标签。", "No tags on this item yet.").into(),
                ));
            }
        }
        if self.subject.is_some() {
            let subject_heading = match (locale, self.subject) {
                (UiLocale::EnUs, Some("人物")) => "Artist tags".to_string(),
                (UiLocale::EnUs, Some("作品")) => "Work tags".to_string(),
                (UiLocale::EnUs, _) => "Recording tags".to_string(),
                (UiLocale::ZhCn, _) => format!("{}标签", self.subject.unwrap_or("录音")),
            };
            root = root
                .child(
                    div()
                        .w_full()
                        .flex()
                        .justify_between()
                        .items_center()
                        .child(heading(subject_heading))
                        .child(
                            row()
                                .child(self.tag_btn(
                                    m,
                                    "tags-refresh",
                                    l(locale, "重新读取标签", "Reload tags"),
                                    TagIntent::Refresh,
                                    idle,
                                    window,
                                    cx,
                                ))
                                .child(self.tag_btn(
                                    m,
                                    "tags-toggle",
                                    if m.opened {
                                        l(locale, "收起标签管理", "Hide tag manager")
                                    } else {
                                        l(locale, "管理标签", "Manage tags")
                                    },
                                    TagIntent::Toggle,
                                    idle,
                                    window,
                                    cx,
                                )),
                        ),
                )
                .when_some(m.notice.as_ref(), |r, n| r.child(small(n.clone())))
                .child(body);
        } else {
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .min_h(px(28.))
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .w(px(if self.compact { 64. } else { 85. }))
                            .text_color(p.neutral_500)
                            .font_weight(FontWeight::MEDIUM)
                            .child(if self.compact {
                                l(locale, "标签", "Tags")
                            } else if self.subject.is_some() {
                                l(locale, "录音标签", "Recording tags")
                            } else {
                                l(locale, "具体发行标签", "Release tags")
                            }),
                    )
                    .child(body.child(self.tag_btn(
                        m,
                        "tags-toggle",
                        if m.opened {
                            l(locale, "收起标签管理", "Hide tag manager")
                        } else {
                            l(locale, "管理标签", "Manage tags")
                        },
                        TagIntent::Toggle,
                        idle,
                        window,
                        cx,
                    ))),
            );
            if !self.compact || m.blocked {
                root = root.child(self.tag_btn(
                    m,
                    "tags-refresh",
                    l(locale, "重新读取标签", "Reload tags"),
                    TagIntent::Refresh,
                    idle,
                    window,
                    cx,
                ));
            }
        }
        if matches!(self.subject, Some("人物" | "作品")) && m.blocked {
            root = root.child(small(
                l(
                    locale,
                    "标签或曲库已变化，请重新读取核对。",
                    "Tags or library changed. Reload to verify.",
                )
                .into(),
            ));
        }
        if let Some(e) = &m.error {
            root = root.child(div().text_color(gpui::rgb(0xcf685d)).child(e.clone()));
        }
        if !self.compact
            && self.subject.is_none()
            && let Some(n) = &m.notice
        {
            root = root.child(small(n.clone()));
        }
        if let Some(draft) = &m.retained {
            root = root.child(
                box_()
                    .child(format!(
                        "{}{}",
                        l(locale, "保留的操作：", "Retained action: "),
                        draft.label_for(locale)
                    ))
                    .child(
                        row()
                            .child(self.tag_btn(
                                m,
                                "tags-retry",
                                l(locale, "保存保留的标签操作", "Save retained tag action"),
                                TagIntent::Retry,
                                ready && draft.id().is_none_or(|id| m.find_tag(id).is_some()),
                                window,
                                cx,
                            ))
                            .child(self.tag_btn(
                                m,
                                "tags-discard",
                                l(locale, "放弃保留的操作", "Discard retained action"),
                                TagIntent::Discard,
                                idle,
                                window,
                                cx,
                            )),
                    ),
            );
        }
        let Some(s) = &m.snapshot else { return root };
        root = root.children(self.tag_pages(
            m,
            TagPageKind::Assigned,
            s.assigned.offset,
            s.assigned.total,
            window,
            cx,
        ));
        let wide = !self.compact && window.viewport_size().width.as_f32() >= 820.;
        let mut workspace = div()
            .w_full()
            .flex()
            .gap(px(16.))
            .items_stretch()
            .when(!wide, |d| d.flex_col());
        let mut detail_column = div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(12.))
            .when(wide, |d| d.flex_1())
            .when(!wide, |d| d.w_full());
        if m.opened
            && let Some(list) = &s.list
        {
            let mut manager = box_()
                .child(heading(match locale {
                    UiLocale::ZhCn => format!("全部标签 · {}", list.total),
                    UiLocale::EnUs => format!("All tags · {}", list.total),
                }))
                .child(
                    div()
                        .mt(px(10.))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(small(l(locale, "新标签名称", "New tag name").into()))
                        .child(row().child(self.tag_field(m, false, window, cx)).child(
                            self.tag_btn(
                                m,
                                "tags-create",
                                l(locale, "创建标签", "Create tag"),
                                TagIntent::Edit(TagEdit::Create(m.create_name.clone())),
                                ready && music_tags::name_value(&m.create_name).is_ok(),
                                window,
                                cx,
                            ),
                        )),
                );
            if list.total == 0 {
                manager = manager.child(
                    div()
                        .mt(px(2.))
                        .mb(px(8.))
                        .child(small(
                            l(
                                locale,
                                "还没有标签，先创建一个。",
                                "No tags yet. Create one first.",
                            )
                            .into(),
                        )),
                );
            }
            for (i, t) in list.items.iter().enumerate() {
                let key = format!("tags-show-{i}");
                let tag_color = t.color.as_deref().and_then(parse_tag_hex_color);
                let tag_name = div()
                    .id(self.id(&key))
                    .aria_label(t.name.clone())
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .py(px(4.))
                    .px(px(8.))
                    .rounded(px(8.))
                    .hover(move |d| d.bg(p.hover_bg))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .when_some(tag_color, |d, col| {
                                d.child(div().size(px(8.)).rounded_full().bg(col))
                            })
                            .child(div().font_weight(FontWeight::BOLD).child(t.name.clone())),
                    )
                    .child(small(match locale {
                        UiLocale::ZhCn => format!("{} 个引用", t.member_count),
                        UiLocale::EnUs => format!(
                            "{} {}",
                            t.member_count,
                            if t.member_count == 1 {
                                "reference"
                            } else {
                                "references"
                            }
                        ),
                    }));
                let tag_name = self.action_button(
                    &key,
                    tag_name,
                    m.wrap(TagIntent::Select(Some(t.id.clone()))),
                    ready,
                    window,
                    cx,
                );
                let color_key = format!("tags-color-{i}");
                let next_color = TagEdit::next_color(t.color.as_deref());
                let swatch_dot = div()
                    .size(px(12.))
                    .rounded_full()
                    .border_1()
                    .border_color(if tag_color.is_some() {
                        p.card_border
                    } else {
                        p.neutral_500
                    })
                    .when_some(tag_color, |d, col| d.bg(col));
                let color_btn = div()
                    .id(self.id(&color_key))
                    .aria_label(match locale {
                        UiLocale::ZhCn => format!("切换「{}」标签颜色", t.name),
                        UiLocale::EnUs => format!("Cycle color for tag \"{}\"", t.name),
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(5.))
                    .px(px(9.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.card_border)
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(p.neutral_900)
                    .when(ready, |d| d.hover(move |s| s.bg(p.hover_bg)))
                    .child(swatch_dot)
                    .child(l(locale, "颜色", "Color"));
                let color_btn = self.action_button(
                    &color_key,
                    color_btn,
                    m.wrap(TagIntent::Edit(TagEdit::Color {
                        id: t.id.clone(),
                        name: t.name.clone(),
                        color: next_color,
                    })),
                    ready,
                    window,
                    cx,
                );
                manager = manager.child(
                    div()
                        .when(i == 0, |d| d.mt(px(8.)))
                        .when(i + 1 == list.items.len(), |d| d.mb(px(8.)))
                        .py(px(7.))
                        .when(i + 1 < list.items.len(), |d| {
                            d.border_b_1().border_color(p.card_border)
                        })
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .child(tag_name)
                        .child(
                            row()
                                .when(self.subject.is_none(), |row| row.child(color_btn))
                                .child(self.tag_btn(
                                    m,
                                    &format!("tags-assign-{i}"),
                                    l(locale, "加入当前条目", "Add to current item"),
                                    TagIntent::Edit(TagEdit::Member {
                                        id: t.id.clone(),
                                        name: t.name.clone(),
                                        entity: m.entity_id.clone(),
                                        present: true,
                                    }),
                                    ready,
                                    window,
                                    cx,
                                ))
                                .child(self.tag_btn(
                                    m,
                                    &format!("tags-rename-{i}"),
                                    l(locale, "重命名", "Rename"),
                                    TagIntent::BeginRename(Some(t.id.clone())),
                                    ready,
                                    window,
                                    cx,
                                ))
                                .child(self.tag_btn(
                                    m,
                                    &format!("tags-delete-{i}"),
                                    l(locale, "删除", "Delete"),
                                    TagIntent::ConfirmDelete(Some(t.id.clone())),
                                    ready,
                                    window,
                                    cx,
                                )),
                        ),
                );
                if m.rename_id.as_ref() == Some(&t.id) {
                    manager = manager
                        .child(small(l(locale, "标签新名称", "New tag name").into()))
                        .child(
                            row()
                                .child(self.tag_field(m, true, window, cx))
                                .child(self.tag_btn(
                                    m,
                                    "tags-save-name",
                                    l(locale, "保存名称", "Save name"),
                                    TagIntent::Edit(TagEdit::Rename {
                                        id: t.id.clone(),
                                        name: m.rename_name.clone(),
                                    }),
                                    ready && music_tags::name_value(&m.rename_name).is_ok(),
                                    window,
                                    cx,
                                ))
                                .child(self.tag_btn(
                                    m,
                                    "tags-cancel-name",
                                    l(locale, "取消重命名", "Cancel rename"),
                                    TagIntent::BeginRename(None),
                                    idle,
                                    window,
                                    cx,
                                )),
                        );
                }
            }
            workspace = workspace.child(
                div()
                    .min_w_0()
                    .when(wide, |d| d.flex_1())
                    .when(!wide, |d| d.w_full())
                    .child(manager.children(self.tag_pages(
                        m,
                        TagPageKind::List,
                        list.offset,
                        list.total,
                        window,
                        cx,
                    ))),
            );
        }
        if let Some(t) = &m.delete {
            detail_column = detail_column.child(
                box_()
                    .child(match locale {
                        UiLocale::ZhCn => format!(
                            "删除“{}”？只删除标签及其引用，不删除歌曲、专辑、人物、作品或来源。",
                            t.name
                        ),
                        UiLocale::EnUs => format!(
                            "Delete \"{}\"? Only the tag and its references will be removed; tracks, albums, artists, works, and sources are kept.",
                            t.name
                        ),
                    })
                    .child(
                        row()
                            .child(self.tag_btn(
                                m,
                                "tags-delete-confirm",
                                l(locale, "确认删除标签", "Confirm delete tag"),
                                TagIntent::Edit(TagEdit::Delete {
                                    id: t.id.clone(),
                                    name: t.name.clone(),
                                }),
                                ready,
                                window,
                                cx,
                            ))
                            .child(self.tag_btn(
                                m,
                                "tags-delete-cancel",
                                l(locale, "保留标签", "Keep tag"),
                                TagIntent::ConfirmDelete(None),
                                idle,
                                window,
                                cx,
                            )),
                    ),
            );
        }
        if let Some(d) = &s.selected {
            let t = &d.tag;
            let title = row().child(heading(t.name.clone())).child(
                div()
                    .rounded_full()
                    .px(px(8.))
                    .py(px(2.))
                    .bg(p.neutral_500.opacity(0.1))
                    .text_color(p.neutral_500)
                    .text_size(px(12.))
                    .child(match locale {
                        UiLocale::ZhCn => format!("{} 个引用", t.member_count),
                        UiLocale::EnUs => format!(
                            "{} {}",
                            t.member_count,
                            if t.member_count == 1 {
                                "reference"
                            } else {
                                "references"
                            }
                        ),
                    }),
            );
            let list_row = |last: bool| {
                row()
                    .w_full()
                    .justify_between()
                    .py(px(7.))
                    .when(!last, |r| {
                        r.border_b_1().border_color(p.card_border.opacity(0.65))
                    })
            };
            let mut detail = box_()
                .child(
                    row().justify_between().child(title).child(self.tag_btn(
                        m,
                        "tags-close-selection",
                        l(locale, "收起标签内容", "Collapse tag details"),
                        TagIntent::Select(None),
                        idle,
                        window,
                        cx,
                    )),
                )
                .child(small(
                    l(
                        locale,
                        "专辑引用会动态包含它的库内曲目；人物与作品标签不自动展开歌曲。移除来源仍保留此处的引用。",
                        "Album references dynamically include their library tracks; artist and work tags do not auto-expand tracks. References remain even if sources are removed.",
                    )
                    .into(),
                ));
            for (i, member) in d.members.items.iter().enumerate() {
                let kind = match member.kind.as_str() {
                    "recording" => l(locale, "歌曲", "Track"),
                    "release" => l(locale, "具体发行", "Release"),
                    "artist" => l(locale, "人物", "Artist"),
                    _ => l(locale, "作品", "Work"),
                };
                let library = if member.source_count == 0 {
                    l(locale, "已不在库中", "Not in library").into()
                } else {
                    match locale {
                        UiLocale::ZhCn => format!("{} 个库内来源", member.source_count),
                        UiLocale::EnUs => format!(
                            "{} library {}",
                            member.source_count,
                            if member.source_count == 1 {
                                "source"
                            } else {
                                "sources"
                            }
                        ),
                    }
                };
                let artist = if member.artist.is_empty() {
                    l(locale, "未知艺人", "Unknown Artist")
                } else {
                    &member.artist
                };
                let description = div()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(member.title.clone()),
                    )
                    .child(small(format!("{kind} · {artist} · {library}")));
                detail = detail.child(
                    list_row(i + 1 == d.members.items.len())
                        .child(description)
                        .child(self.tag_btn(
                            m,
                            &format!("tags-remove-member-{i}"),
                            l(locale, "移出引用", "Remove reference"),
                            TagIntent::Edit(TagEdit::Member {
                                id: t.id.clone(),
                                name: t.name.clone(),
                                entity: member.id.clone(),
                                present: false,
                            }),
                            ready,
                            window,
                            cx,
                        )),
                );
            }
            detail = detail.children(self.tag_pages(
                m,
                TagPageKind::Members,
                d.members.offset,
                d.members.total,
                window,
                cx,
            ));
            let play = self.tag_btn(
                m,
                "tags-play",
                l(locale, "播放标签集合", "Play tag collection"),
                TagIntent::Play(None),
                ready && !m.playing && d.recordings.total > 0,
                window,
                cx,
            );
            let mut play_actions = row().child(play);
            if m.playing {
                play_actions = play_actions.child(self.tag_btn(
                    m,
                    "tags-cancel-play",
                    l(locale, "取消准备", "Cancel"),
                    TagIntent::CancelPlay,
                    true,
                    window,
                    cx,
                ));
            }
            detail = detail.child(
                row()
                    .justify_between()
                    .mt(px(12.))
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(p.card_border)
                    .child(heading(match locale {
                        UiLocale::ZhCn => format!(
                            "库内歌曲 · {} 首，按录音去重",
                            d.recordings.total
                        ),
                        UiLocale::EnUs => format!(
                            "Library tracks · {}, deduplicated by recording",
                            d.recordings.total
                        ),
                    }))
                    .child(play_actions),
            );
            if m.playing {
                detail = detail.child(small(
                    l(locale, "正在准备标签集合…", "Preparing tag collection…").into(),
                ));
            }
            if d.recordings.total == 0 {
                detail = detail.child(small(
                    l(
                        locale,
                        "此标签当前没有可展开的库内歌曲。",
                        "This tag has no expandable library tracks.",
                    )
                    .into(),
                ));
            }
            for (i, r) in d.recordings.items.iter().enumerate() {
                let description = div()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(r.title.clone()),
                    )
                    .child(small(match locale {
                        UiLocale::ZhCn => format!("{} · {} 个库内来源", r.artist, r.source_count),
                        UiLocale::EnUs => format!(
                            "{} · {} library {}",
                            r.artist,
                            r.source_count,
                            if r.source_count == 1 {
                                "source"
                            } else {
                                "sources"
                            }
                        ),
                    }));
                detail = detail.child(
                    list_row(i + 1 == d.recordings.items.len())
                        .child(description)
                        .child(self.tag_btn(
                            m,
                            &format!("tags-start-{i}"),
                            l(locale, "从此曲播放", "Play from here"),
                            TagIntent::Play(Some(r.source_id.clone())),
                            ready && !m.playing,
                            window,
                            cx,
                        )),
                );
            }
            detail_column = detail_column.child(detail.children(self.tag_pages(
                m,
                TagPageKind::Recordings,
                d.recordings.offset,
                d.recordings.total,
                window,
                cx,
            )));
        }
        if m.delete.is_some() || s.selected.is_some() {
            workspace = workspace.child(detail_column);
        }
        if m.opened || m.delete.is_some() || s.selected.is_some() {
            root = root.child(workspace);
        }
        root
    }
}
