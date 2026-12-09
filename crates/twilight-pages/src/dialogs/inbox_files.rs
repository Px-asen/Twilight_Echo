//! The source LibraryInbox file review: selection and inspection are separate actions.
use super::*;
use gpui::Div;
use twilight_core::twilight_db::{
    inbox_files::Counts,
    inbox_store::{InboxKind, InboxStatus},
};
use twilight_ui::{BohrSelect, SelectOption};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub index: usize,
    pub kind: InboxKind,
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub reason: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub optional: bool,
    pub kind: Option<InboxKind>,
    pub status: InboxStatus,
    pub page: usize,
    pub total: usize,
    pub rows: Vec<Row>,
    pub selected: Vec<usize>,
    pub inspected: Option<Row>,
    pub inspected_index: Option<usize>,
    pub counts: Counts,
    pub loading: bool,
    pub marking: bool,
    pub detecting: bool,
    pub rescanning: bool,
    pub error: String,
    pub notice: String,
    pub menu: Option<String>,
}
impl Default for Model {
    fn default() -> Self {
        Self {
            optional: false,
            kind: Some(InboxKind::Enrichment),
            status: InboxStatus::Pending,
            page: 0,
            total: 0,
            rows: vec![],
            selected: vec![],
            inspected: None,
            inspected_index: None,
            counts: Counts::default(),
            loading: false,
            marking: false,
            detecting: false,
            rescanning: false,
            error: String::new(),
            notice: String::new(),
            menu: None,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Optional,
    Kind(String),
    Status(String),
    Menu(Option<String>),
    Inspect(usize),
    Toggle(usize),
    SelectPage,
    Clear,
    Page(usize),
    Mark(InboxStatus),
    Refresh,
    Detect,
    Rescan,
    EditSelected,
}
pub fn kind_label(k: InboxKind) -> &'static str {
    kind_label_for(k, UiLocale::ZhCn)
}
pub fn kind_label_for(k: InboxKind, locale: UiLocale) -> &'static str {
    match k {
        InboxKind::Cover => l(locale, "缺封面", "Missing Cover"),
        InboxKind::Tags => l(locale, "必要标签待检查", "Tags Need Check"),
        InboxKind::Enrichment => l(locale, "补全结果待确认", "Enrichment Review"),
        InboxKind::Duplicate => l(locale, "疑似重复", "Possible Duplicate"),
    }
}
pub fn kind_key(k: Option<InboxKind>) -> &'static str {
    match k {
        None => "all",
        Some(InboxKind::Cover) => "cover",
        Some(InboxKind::Tags) => "tags",
        Some(InboxKind::Enrichment) => "enrichment",
        Some(InboxKind::Duplicate) => "duplicate",
    }
}
pub fn parse_kind(k: &str) -> Option<InboxKind> {
    match k {
        "cover" => Some(InboxKind::Cover),
        "tags" => Some(InboxKind::Tags),
        "enrichment" => Some(InboxKind::Enrichment),
        "duplicate" => Some(InboxKind::Duplicate),
        _ => None,
    }
}
fn emit(bus: &DialogsActions, action: Action) {
    bus.dispatch(&DialogsAction::M1Maintenance(
        super::maintenance::MaintenanceDialogAction::Files(action),
    ))
}
fn audited(id: impl Into<String>, child: impl IntoElement) -> Div {
    let id = id.into();
    div()
        .flex()
        .min_w_0()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(id.clone(), bounds, cx)
        })
        .child(child)
}
fn button(
    id: &str,
    label: &str,
    enabled: bool,
    primary: bool,
    action: Action,
    bus: &DialogsActions,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let key = format!("inbox-files-{id}");
    let focus = w
        .use_keyed_state(format!("{key}-focus"), cx, |_, cx| {
            cx.focus_handle().tab_stop(true)
        })
        .read(cx)
        .clone()
        .tab_stop(enabled);
    let bus = bus.clone();
    let keyboard = bus.clone();
    let key_action = action.clone();
    audited(
        key.clone(),
        div()
            .id(SharedString::from(key))
            .track_focus(&focus)
            .px(px(10.))
            .py(px(6.))
            .border_1()
            .rounded(px(6.))
            .border_color(if primary {
                p.primary.opacity(0.45)
            } else {
                p.card_border
            })
            .bg(if primary {
                p.primary.opacity(0.14)
            } else {
                p.glass_bg
            })
            .text_size(px(12.5))
            .line_height(px(20.625))
            .text_color(p.neutral_900)
            .when(primary, |d| d.font_weight(FontWeight::SEMIBOLD))
            .when(!enabled, |d| d.opacity(0.5))
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(move |s| s.bg(p.hover_bg))
                    .focus_visible(move |s| s.border_color(p.primary))
                    .on_click(move |_, _, cx| {
                        emit(&bus, action.clone());
                        cx.stop_propagation();
                    })
                    .on_key_down(move |e, w, cx| {
                        if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                            emit(&keyboard, key_action.clone());
                            w.prevent_default();
                            cx.stop_propagation();
                        }
                    })
            })
            .child(label.to_owned()),
    )
    .into_any_element()
}
fn row() -> Div {
    div().flex().flex_wrap().items_center().gap(px(8.))
}
pub fn render(m: &Model, bus: &DialogsActions, w: &mut Window, cx: &mut App) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let muted = cx
        .global::<ActiveThemeState>()
        .tokens
        .color_opt("--te-neutral-600")
        .unwrap_or(p.neutral_500);
    let narrow = w.viewport_size().width.as_f32() <= 900.;
    let has_selection = m.inspected_index.is_some() || !m.selected.is_empty();
    let mut root = div()
        .flex()
        .flex_col()
        .w_full()
        .min_h_0()
        .flex_1()
        .gap(px(12.))
        .text_size(px(14.))
        .text_color(p.neutral_900);
    let key = "inbox-files-optional";
    let focus = w
        .use_keyed_state("inbox-files-optional-focus", cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone()
        .tab_stop(!m.marking);
    let toggle = bus.clone();
    let keyboard = bus.clone();
    let options = audited(
        key.to_owned(),
        div()
            .id(key)
            .track_focus(&focus)
            .text_size(px(12.5))
            .text_color(muted)
            .text_size(px(13.))
            .line_height(px(21.45))
            .when(!m.marking, |d| {
                d.cursor_pointer()
                    .on_click(move |_, _, cx| {
                        emit(&toggle, Action::Optional);
                        cx.stop_propagation();
                    })
                    .on_key_down(move |e, w, cx| {
                        if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                            emit(&keyboard, Action::Optional);
                            w.prevent_default();
                            cx.stop_propagation();
                        }
                    })
            })
            .child(if m.optional {
                l(locale, "▾ 可选整理", "▾ Optional Cleanup")
            } else {
                l(locale, "▸ 可选整理", "▸ Optional Cleanup")
            }),
    );
    let mut optional = div().flex().flex_col().child(options);
    if m.optional {
        let problem = vec![
            SelectOption::new(
                "all",
                if locale.is_en() {
                    format!("All Items · {}", m.counts.total())
                } else {
                    format!("全部整理项 · {}", m.counts.total())
                },
            ),
            SelectOption::new(
                "cover",
                if locale.is_en() {
                    format!("Missing Cover · {}", m.counts.cover)
                } else {
                    format!("缺封面 · {}", m.counts.cover)
                },
            ),
            SelectOption::new(
                "tags",
                if locale.is_en() {
                    format!("Tags Need Check · {}", m.counts.tags)
                } else {
                    format!("必要标签待检查 · {}", m.counts.tags)
                },
            ),
            SelectOption::new(
                "enrichment",
                if locale.is_en() {
                    format!("Enrichment Review · {}", m.counts.enrichment)
                } else {
                    format!("补全结果待确认 · {}", m.counts.enrichment)
                },
            ),
            SelectOption::new(
                "duplicate",
                if locale.is_en() {
                    format!("Possible Duplicate · {}", m.counts.duplicate)
                } else {
                    format!("疑似重复 · {}", m.counts.duplicate)
                },
            ),
        ];
        let mut filters = row().gap(px(10.));
        for (key, label, value, choices) in [
            ("kind", l(locale, "问题", "Issue"), kind_key(m.kind), problem),
            (
                "status",
                l(locale, "状态", "Status"),
                match m.status {
                    InboxStatus::Pending => "pending",
                    InboxStatus::Ignored => "ignored",
                    InboxStatus::Done => "done",
                },
                vec![
                    SelectOption::new("pending", l(locale, "待处理", "Pending")),
                    SelectOption::new("ignored", l(locale, "已忽略", "Ignored")),
                    SelectOption::new("done", l(locale, "已处理", "Done")),
                ],
            ),
        ] {
            let change = bus.clone();
            let toggle = bus.clone();
            let keyboard = bus.clone();
            let selected = value.to_owned();
            let choices_keys = choices.iter().map(|o| o.id.to_string()).collect::<Vec<_>>();
            let field_focus = w
                .use_keyed_state(format!("inbox-files-{key}-focus"), cx, |_, cx| {
                    cx.focus_handle().tab_stop(true)
                })
                .read(cx)
                .clone()
                .tab_stop(!m.marking);
            let click_focus = field_focus.clone();
            let enabled = !m.marking;
            let menu = key.to_string();
            let control = BohrSelect::new(
                SharedString::from(format!("inbox-files-{key}")),
                value,
                choices,
            )
            .open(m.menu.as_deref() == Some(key))
            .disabled(m.marking)
            .on_toggle(move |open, _, _| emit(&toggle, Action::Menu(open.then(|| menu.clone()))))
            .on_select(move |value, _, _| {
                emit(
                    &change,
                    if key == "kind" {
                        Action::Kind(value.to_string())
                    } else {
                        Action::Status(value.to_string())
                    },
                )
            })
            .compact_surface(p.glass_bg, p.neutral_500, p.card_border)
            .w(px(if key == "kind" {
                if locale.is_en() { 196. } else { 149. }
            } else if locale.is_en() {
                112.
            } else {
                80.
            }));
            filters = filters.child(
                div()
                    .id(SharedString::from(format!("inbox-files-{key}-field")))
                    .track_focus(&field_focus)
                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                        if enabled {
                            click_focus.focus(w, cx);
                        }
                    })
                    .on_key_down(move |e, w, cx| {
                        if !enabled {
                            return;
                        }
                        let at = choices_keys
                            .iter()
                            .position(|v| v == &selected)
                            .unwrap_or(0);
                        let next = match e.keystroke.key.as_str() {
                            "down" => (at + 1).min(choices_keys.len().saturating_sub(1)),
                            "up" => at.saturating_sub(1),
                            "home" => 0,
                            "end" => choices_keys.len().saturating_sub(1),
                            _ => return,
                        };
                        if let Some(value) = choices_keys.get(next) {
                            emit(
                                &keyboard,
                                if key == "kind" {
                                    Action::Kind(value.clone())
                                } else {
                                    Action::Status(value.clone())
                                },
                            );
                        }
                        w.prevent_default();
                        cx.stop_propagation();
                    })
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .text_size(px(12.))
                    .line_height(px(19.8))
                    .text_color(p.neutral_500)
                    .child(label)
                    .child(control),
            );
        }
        optional = optional
            .child(
                div()
                    .border_t_1()
                    .border_color(p.card_border)
                    .pt(px(12.))
                    .child(filters),
            )
            .child(
                row()
                    .mt(px(12.))
                    .child(button(
                        "detect",
                        if m.detecting {
                            l(locale, "检查中…", "Checking…")
                        } else {
                            l(locale, "检查疑似重复", "Check Possible Duplicates")
                        },
                        !m.detecting,
                        false,
                        Action::Detect,
                        bus,
                        w,
                        cx,
                    ))
                    .child(button(
                        "rescan",
                        if m.rescanning {
                            l(locale, "重扫中…", "Rescanning…")
                        } else {
                            l(locale, "全库后台重扫与补全", "Background Full Rescan & Enrich")
                        },
                        !m.rescanning,
                        false,
                        Action::Rescan,
                        bus,
                        w,
                        cx,
                    )),
            );
    }
    root = root.child(optional);
    if m.loading {
        root = root.child(
            div()
                .text_size(px(12.5))
                .text_color(p.neutral_500)
                .child(l(locale, "正在读取文件资料…", "Loading file details…")),
        )
    }
    let mut list_col = div().flex_1().min_w_0().min_h_0().flex().flex_col();
    if !m.error.is_empty() {
        list_col = list_col.child(
            row()
                .mb(px(6.))
                .text_color(p.danger)
                .child(m.error.clone())
                .child(button(
                    "refresh",
                    l(locale, "重新读取", "Reload"),
                    !m.loading,
                    false,
                    Action::Refresh,
                    bus,
                    w,
                    cx,
                )),
        )
    }
    if !m.notice.is_empty() {
        list_col = list_col.child(
            div()
                .mb(px(6.))
                .text_size(px(12.5))
                .text_color(p.neutral_500)
                .child(m.notice.clone()),
        )
    }
    if !m.rows.is_empty() {
        list_col = list_col.child(
            row()
                .mt(px(6.))
                .mb(px(10.))
                .child(button(
                    "select-page",
                    l(locale, "选择本页", "Select Page"),
                    !m.marking,
                    false,
                    Action::SelectPage,
                    bus,
                    w,
                    cx,
                ))
                .child(button(
                    "clear",
                    l(locale, "清空选择", "Clear Selection"),
                    !m.marking,
                    false,
                    Action::Clear,
                    bus,
                    w,
                    cx,
                ))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .px(px(8.))
                        .py(px(2.))
                        .rounded_full()
                        .text_color(p.neutral_900)
                        .bg(p.primary.opacity(0.12))
                        .child(if locale.is_en() {
                            format!("{} selected", m.selected.len())
                        } else {
                            format!("{} 首已选", m.selected.len())
                        }),
                ),
        )
    }
    if !m.loading && m.error.is_empty() && m.rows.is_empty() {
        list_col = list_col.child(div().my(px(14.)).text_color(p.neutral_500).child(
            if m.optional {
                l(
                    locale,
                    "当前筛选没有待展示的整理项。",
                    "No items match the current filter.",
                )
            } else {
                l(
                    locale,
                    "没有待确认的文件资料。封面和标签可在“可选整理”中按需补充。",
                    "No file details pending confirmation. Covers and tags can be filled in Optional Cleanup as needed.",
                )
            },
        ))
    }
    let mut list = div()
        .id(SharedString::from(format!(
            "inbox-files-list-{}-{}-{}",
            kind_key(m.kind),
            m.page,
            m.status as u8
        )))
        .flex_1()
        .min_h(px(80.))
        .when(narrow && has_selection, |d| d.max_h(px(300.)))
        .overflow_y_scroll();
    for item in &m.rows {
        let index = item.index;
        let inspect = bus.clone();
        let key = format!("inbox-files-row-{index}");
        let checked = m.selected.contains(&index);
        let check_id = format!("inbox-files-check-{index}");
        let check_focus = w
            .use_keyed_state(format!("{check_id}-focus"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone()
            .tab_stop(!m.marking);
        let selection = bus.clone();
        let keyboard = bus.clone();
        // As in the source <label>, the checkbox, title and kind pill toggle a check.
        // Clicking the description or the rest of the row only inspects it.
        let line = div().flex().child(
            div()
                .id(SharedString::from(format!("inbox-files-label-{index}")))
                .track_focus(&check_focus)
                .flex()
                .items_center()
                .gap(px(4.))
                .when(!m.marking, |label| {
                    label
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            emit(&selection, Action::Toggle(index));
                            cx.stop_propagation();
                        })
                        .on_key_down(move |e, w, cx| {
                            if e.keystroke.key == "space" {
                                emit(&keyboard, Action::Toggle(index));
                                w.prevent_default();
                                cx.stop_propagation();
                            }
                        })
                })
                .child(audited(
                    check_id,
                    div()
                        .size(px(14.))
                        .mr(px(4.))
                        .flex()
                        .justify_center()
                        .items_center()
                        .rounded(px(3.))
                        .border_1()
                        .border_color(if checked { p.primary } else { p.card_border })
                        .bg(if checked { p.primary } else { p.glass_bg })
                        .text_size(px(10.))
                        .text_color(gpui::white())
                        .child(if checked { "✓" } else { "" }),
                ))
                .child(
                    div()
                        .font_weight(FontWeight::NORMAL)
                        .child(if item.title.is_empty() {
                            item.id.clone()
                        } else {
                            item.title.clone()
                        }),
                )
                .child("·")
                .child(
                    div()
                        .px(px(7.))
                        .py(px(1.))
                        .rounded_full()
                        .text_size(px(11.5))
                        .text_color(p.neutral_900)
                        .bg(p.primary.opacity(0.12))
                        .child(kind_label_for(item.kind, locale)),
                ),
        );
        list = list.child(audited(
            key.clone(),
            div()
                .id(SharedString::from(key))
                .w_full()
                .px(px(12.))
                .py(px(10.))
                .rounded(px(8.))
                .border_b_1()
                .border_color(p.card_border)
                .cursor_pointer()
                .when(
                    m.inspected.as_ref().is_some_and(|r| r.index == index),
                    |d| d.bg(p.primary.opacity(0.08)),
                )
                .hover(move |s| s.bg(p.primary.opacity(0.08)))
                .on_click(move |_, _, _| emit(&inspect, Action::Inspect(index)))
                .child(line)
                .child(
                    div()
                        .my(px(4.))
                        .text_size(px(12.5))
                        .text_color(p.neutral_500)
                        .child(format!(
                            "{} · {} · {}",
                            item.artist, item.album, item.reason
                        )),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(p.neutral_500)
                        .child(item.id.clone()),
                ),
        ));
    }
    list_col = list_col.child(list);
    if m.total > 0 {
        list_col = list_col.child(
            row()
                .pt(px(10.))
                .border_t_1()
                .border_color(p.card_border)
                .justify_between()
                .child(button(
                    "prev",
                    l(locale, "上一页", "Previous"),
                    m.page > 0,
                    false,
                    Action::Page(m.page.saturating_sub(1)),
                    bus,
                    w,
                    cx,
                ))
                .child(if locale.is_en() {
                    format!(
                        "Page {} / {} · {} items",
                        m.page + 1,
                        m.total.div_ceil(50),
                        m.total
                    )
                } else {
                    format!(
                        "第 {} / {} 页 · {} 项",
                        m.page + 1,
                        m.total.div_ceil(50),
                        m.total
                    )
                })
                .child(button(
                    "next",
                    l(locale, "下一页", "Next"),
                    (m.page + 1) * 50 < m.total,
                    false,
                    Action::Page(m.page + 1),
                    bus,
                    w,
                    cx,
                )),
        )
    }
    let mut grid = div()
        .flex()
        .when(narrow, |d| d.flex_col())
        .gap(px(18.))
        .min_h_0()
        .flex_1()
        .child(list_col);
    if has_selection {
        let mut evidence = div()
            .p(px(16.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.card_border)
            .bg(p.neutral_500.opacity(0.05))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .line_height(px(16.52))
                    .mb(px(2.))
                    .child(l(locale, "所选条目", "Selected Item")),
            );
        let mut facts = vec![(
            l(locale, "发生了什么", "What Happened"),
            m.inspected.as_ref().map_or_else(
                || {
                    l(
                        locale,
                        "请从左侧列表勾选或点击要核对的曲目",
                        "Select or click a track from the list on the left to verify",
                    )
                    .to_string()
                },
                |r| {
                    let title = if r.title.is_empty() { &r.id } else { &r.title };
                    let kind = kind_label_for(r.kind, locale);
                    if locale.is_en() {
                        format!("{title} ({kind})")
                    } else {
                        format!("{title}（{kind}）")
                    }
                },
            ),
        )];
        if let Some(r) = &m.inspected {
            let unknown = l(locale, "未知", "Unknown");
            let artist = if r.artist.is_empty() { unknown } else { &r.artist };
            let album = if r.album.is_empty() { unknown } else { &r.album };
            facts.push((
                l(locale, "依据是什么", "Evidence"),
                if locale.is_en() {
                    format!("{} · Artist: {artist} · Album: {album}", r.reason)
                } else {
                    format!("{} · 艺人：{artist} · 专辑：{album}", r.reason)
                },
            ))
        }
        facts.push((
            l(locale, "操作范围与影响", "Scope & Impact"),
            if locale.is_en() {
                format!(
                    "{} track(s) explicitly selected ({} on this page). Marking \"Done\" or \"Ignored\" only saves review status without modifying tracks or audio files; editing tags shows a per-file preview before writing.",
                    m.selected.len(),
                    m.rows.len()
                )
            } else {
                format!(
                    "当前明确选择 {} 首曲目（本页共 {} 项）。标记“已处理”或“忽略”仅保存复核状态，不会修改歌曲或音频文件；编辑标签会在写入前展示逐文件预览。",
                    m.selected.len(),
                    m.rows.len()
                )
            },
        ));
        for (label, value) in facts {
            evidence = evidence.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.neutral_900)
                            .line_height(px(19.8))
                            .child(label),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .line_height(px(19.375))
                            .text_color(p.neutral_700)
                            .child(value),
                    ),
            )
        }
        let enabled = !m.marking && !m.selected.is_empty();
        evidence = evidence.child(
            row()
                .mt(px(4.))
                .child(button(
                    "edit",
                    l(locale, "预览并编辑标签", "Preview & Edit Tags"),
                    enabled,
                    true,
                    Action::EditSelected,
                    bus,
                    w,
                    cx,
                ))
                .child(button(
                    "done",
                    l(locale, "标记已处理", "Mark Done"),
                    enabled,
                    false,
                    Action::Mark(InboxStatus::Done),
                    bus,
                    w,
                    cx,
                ))
                .child(button(
                    "ignore",
                    l(locale, "忽略", "Ignore"),
                    enabled,
                    false,
                    Action::Mark(InboxStatus::Ignored),
                    bus,
                    w,
                    cx,
                ))
                .child(button(
                    "reopen",
                    l(locale, "重新打开", "Reopen"),
                    enabled,
                    false,
                    Action::Mark(InboxStatus::Pending),
                    bus,
                    w,
                    cx,
                )),
        );
        grid = grid.child(
            div()
                .id("inbox-files-evidence-scroll")
                .when(!narrow, |d| {
                    d.w(px(((w.viewport_size().width.as_f32() - 32.).min(1180.)
                        - 68.)
                        * 0.4))
                })
                .when(narrow, |d| d.w_full())
                .min_w(px(280.))
                .min_h_0()
                .overflow_y_scroll()
                .child(evidence),
        );
    }
    root.child(grid).into_any_element()
}
