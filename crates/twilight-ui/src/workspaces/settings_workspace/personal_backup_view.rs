use crate::{ActiveThemeState, BohrButton, BohrButtonSize, BohrButtonVariant};
use crate::presence_motion::{disclosure_chevron, inline_disclosure};
use gpui::{AnyElement, App, FontWeight, Window, div, prelude::*, px};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::rc::Rc;
const DOMAINS: [&str; 11] = [
    "library",
    "playlists",
    "queue",
    "playback",
    "lyrics",
    "bookmarks",
    "radio",
    "podcasts",
    "statistics",
    "versions",
    "music",
];
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mapping {
    pub from: String,
    pub to: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Options {
    pub domains: Vec<String>,
    pub mappings: Vec<Mapping>,
    pub conflict: String,
}
pub fn label(k: &str, v: u64) -> &'static str {
    label_for(k, v, crate::UiLocale::ZhCn)
}

pub fn label_for(k: &str, v: u64, locale: crate::UiLocale) -> &'static str {
    match k {
        "library" => crate::l(locale, "曲库索引与排除记录", "Library index & exclusions"),
        "playlists" if v == 1 => crate::l(locale, "歌单与收藏", "Playlists & Favorites"),
        "playlists" => crate::l(locale, "歌单", "Playlists"),
        "queue" => crate::l(locale, "命名队列与播放历史", "Named queues & play history"),
        "playback" => crate::l(locale, "当前播放队列与位置", "Current queue & position"),
        "lyrics" => crate::l(locale, "歌词编辑与偏移", "Lyrics edits & offsets"),
        "bookmarks" => crate::l(locale, "播放书签", "Playback bookmarks"),
        "radio" => crate::l(locale, "电台收藏", "Favorite radio stations"),
        "podcasts" => crate::l(locale, "播客订阅与进度", "Podcast subscriptions & progress"),
        "statistics" => crate::l(locale, "听歌统计", "Listening statistics"),
        "versions" => crate::l(locale, "曲目与专辑版本关系", "Track & album version links"),
        "music" => crate::l(locale, "收藏与音乐整理", "Favorites & Music Organization"),
        _ => crate::l(locale, "未知项目", "Unknown item"),
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Model {
    pub expanded: bool,
    pub provenance_open: bool,
    pub include_reviewed: bool,
    pub uncertain: bool,
    pub experiences: Vec<(String, String)>,
    pub experience: String,
    pub page: Option<Value>,
    pub stage_uncertain: bool,
    pub policy_open: bool,
    pub legacy_notice: String,
    pub export: Vec<String>,
    pub preview: Option<Value>,
    pub options: Options,
    pub confirmed: Options,
    pub busy: bool,
    pub staged: bool,
    pub review: bool,
    pub blocked: bool,
    pub notice: String,
    pub error: String,
}
impl Default for Model {
    fn default() -> Self {
        let o = Options {
            domains: vec![],
            mappings: vec![],
            conflict: "keep-local".into(),
        };
        Self {
            expanded: false,
            provenance_open: false,
            include_reviewed: false,
            uncertain: false,
            experiences: vec![],
            experience: String::new(),
            page: None,
            stage_uncertain: false,
            policy_open: false,
            legacy_notice: String::new(),
            export: DOMAINS.iter().map(|k| k.to_string()).collect(),
            preview: None,
            options: o.clone(),
            confirmed: o,
            busy: false,
            staged: false,
            review: false,
            blocked: false,
            notice: String::new(),
            error: String::new(),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Expand,
    Provenance,
    Load,
    Plugin(String),
    IncludeReviewed,
    Page(usize),
    Read(usize),
    Rights(usize, String),
    ExportDomain(String),
    Export,
    Select,
    Recover,
    Cancel,
    Domain(String),
    Policy(String),
    PolicyMenu(bool),
    Map(String),
    Refresh,
    Stage,
    Restart,
}
pub type Send = Rc<dyn Fn(Command, &mut Window, &mut App)>;
fn button(
    id: String,
    text: impl Into<gpui::SharedString>,
    action: Command,
    ok: bool,
    primary: bool,
    send: &Send,
) -> AnyElement {
    let bus = send.clone();
    let mark = id.clone();
    div()
        .flex()
        .on_children_prepainted(move |b, _, cx| crate::audit::record(mark.clone(), b, cx))
        .child(
            BohrButton::new(id, text)
                .size(BohrButtonSize::Sm)
                .variant(if primary {
                    BohrButtonVariant::Primary
                } else {
                    BohrButtonVariant::Secondary
                })
                .disabled(!ok)
                .on_click(move |_, w, cx| bus(action.clone(), w, cx)),
        )
        .into_any_element()
}
fn disclosure(
    id: &'static str,
    label: &'static str,
    expanded: bool,
    fraction: f32,
    cmd: Command,
    busy: bool,
    send: &Send,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let handle = w
        .use_keyed_state(format!("{id}-disclosure-focus"), cx, |_, cx| {
            cx.focus_handle()
        })
        .read(cx)
        .clone();
    let palette = cx.global::<ActiveThemeState>().palette.clone();
    let mut d = div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label)
        .aria_expanded(expanded)
        .text_size(px(14.))
        .flex().items_center().gap(px(5.))
        .child(disclosure_chevron(fraction, px(12.), palette.fg, true))
        .child(label);
    if !busy {
        let click = send.clone();
        let key = send.clone();
        let cmd2 = cmd.clone();
        d = d
            .track_focus(&handle)
            .tab_stop(true)
            .cursor_pointer()
            .focus_visible(move |r| r.border_1().border_color(palette.primary))
            .on_click(move |_, w, cx| click(cmd.clone(), w, cx))
            .on_key_down(move |e, w, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                    key(cmd2.clone(), w, cx);
                    cx.stop_propagation()
                }
            });
    }
    div()
        .flex()
        .on_children_prepainted(move |b, _, cx| crate::audit::record(id.into(), b, cx))
        .child(d)
        .into_any_element()
}
fn check(
    id: String,
    text: String,
    on: bool,
    cmd: Command,
    enabled: bool,
    send: &Send,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let mark = id.clone();
    let focus = w
        .use_keyed_state(format!("{id}-focus"), cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone();
    let mut d = div()
        .id(id)
        .role(gpui::Role::CheckBox)
        .aria_label(text.clone())
        .aria_toggled(on.into())
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(13.))
        .child(
            div()
                .size(px(15.))
                .border_1()
                .border_color(if on { p.primary } else { p.neutral_500 })
                .rounded(px(3.))
                .when(on, |b| {
                    b.bg(p.primary)
                        .text_color(gpui::white())
                        .text_size(px(11.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child("✓")
                }),
        )
        .child(text);
    if enabled {
        let click = send.clone();
        let key = send.clone();
        let c = cmd.clone();
        d = d
            .track_focus(&focus)
            .tab_stop(true)
            .cursor_pointer()
            .focus_visible(move |s| s.border_1().border_color(p.primary))
            .on_click(move |_, w, cx| click(c.clone(), w, cx))
            .on_key_down(move |e, w, cx| {
                if matches!(e.keystroke.key.as_str(), "space" | "enter") {
                    key(cmd.clone(), w, cx);
                    cx.stop_propagation();
                }
            });
    } else {
        d = d.opacity(0.45);
    }
    div()
        .flex()
        .on_children_prepainted(move |b, _, cx| crate::audit::record(mark.clone(), b, cx))
        .child(d)
        .into_any_element()
}
pub fn panel(m: &Model, send: Send, w: &mut Window, cx: &mut App) -> gpui::Div {
    panel_with_motion(m, send, 280, w, cx)
}

pub(super) fn panel_with_motion(m: &Model, send: Send, tier: u32, w: &mut Window, cx: &mut App) -> gpui::Div {
    let locale = crate::ActiveLocaleState::current(cx);
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let ready = !m.busy && !m.staged;
    let text = |s: &'static str| {
        div()
            .text_size(px(12.))
            .text_color(p.fg.opacity(0.70))
            .child(s)
    };
    let mut root=div().w_full().flex().flex_col().gap(px(4.)).px(px(16.)).py(px(14.)).border_t_1().border_color(p.card_border)
   .child(div().font_weight(FontWeight::MEDIUM).text_size(px(15.)).child(crate::l(locale, "个人数据备份与迁移", "Personal Data Backup & Migration")))
   .child(text(crate::l(locale, "将收藏、评分、标签、资料关联与其他个人数据迁到新电脑。音频文件、账号登录和插件不随备份迁移；设置可单独导出。", "Migrate favorites, ratings, tags, metadata links, and other personal data to a new PC. Audio files, account logins, and plugins are not included; settings can be exported separately.")));
    let options = m.expanded.then(|| {
        let mut grid = div().flex().flex_wrap().gap(px(8.));
        for k in DOMAINS {
            grid = grid.child(div().w(px(196.)).child(check(
                format!("backup-export-{k}"),
                label_for(k, 2, locale).into(),
                m.export.iter().any(|v| v == k),
                Command::ExportDomain(k.into()),
                ready,
                &send,
                w,
                cx,
            )));
        }
        div().flex().flex_col().gap(px(4.))
            .child(grid)
            .child(text(crate::l(
                locale,
                "总容量上限 180 MiB。超限时可减少导出项目，再次导出。",
                "Maximum total size is 180 MiB. Deselect items and export again if exceeded.",
            ))).into_any_element()
    });
    let (fraction, options) = inline_disclosure("backup-export", options, tier, 4., w, cx);
    root = root.child(disclosure(
        "backup-export-options",
        crate::l(locale, "选择导出项目（默认全部）", "Choose items to export (all by default)"),
        m.expanded, fraction, Command::Expand, m.busy, &send, w, cx,
    )).children(options);
    root = root
        .child(text(
            crate::l(
                locale,
                "新版备份使用 v2，需新版应用读取；回退旧版本请使用升级前快照。",
                "New backups use v2 and require a newer app version; use a pre-upgrade snapshot to roll back.",
            ),
        ))
        .child(text(
            crate::l(
                locale,
                "手工图片会随音乐整理备份；出处未确认的旧正文不会导出。迁移时请同时保留原库快照。",
                "Manual images are backed up with Music Organization; legacy descriptions without confirmed provenance are excluded. Keep the original snapshot when migrating.",
            ),
        ));
    let provenance = m.provenance_open.then(|| {
        let mut root = div().flex().flex_col().gap(px(4.));
        root=root.child(text(crate::l(locale, "旧正文可能沿用平台来源标记。仅将自己撰写或有权迁移的正文标为可迁移；平台受限正文应排除。当前正文与历史版本分别确认，原文不会被修改。", "Legacy descriptions may retain platform provenance markers. Only mark descriptions you wrote or have rights to migrate as portable; platform-restricted text should be excluded. Current and historical versions are reviewed separately without altering original text.")))
            .child(button("backup-provenance-load".into(),crate::l(locale, "读取旧正文清单", "Load Legacy Descriptions"),Command::Load,ready,false,&send));
        if !m.legacy_notice.is_empty() {
            root = root.child(
                div()
                    .text_color(p.neutral_500)
                    .child(m.legacy_notice.clone()),
            );
        }
        if !m.experiences.is_empty() {
            let mut row = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(crate::l(locale, "资料扩展", "Metadata Extension"));
            for (i, (id, name)) in m.experiences.iter().enumerate() {
                row = row.child(button(
                    format!("backup-experience-{i}"),
                    name.clone(),
                    Command::Plugin(id.clone()),
                    ready,
                    m.experience == *id,
                    &send,
                ));
            }
            root = root.child(row).child(check(
                "backup-reviewed".into(),
                crate::l(locale, "包含已处理正文", "Include reviewed descriptions").into(),
                m.include_reviewed,
                Command::IncludeReviewed,
                ready,
                &send,
                w,
                cx,
            ));
        }
        if m.uncertain {
            root = root.child(text(
                crate::l(
                    locale,
                    "操作结果或资料版本待确认。请重新读取清单核对，不要重复提交。",
                    "Operation result or metadata version is uncertain. Reload the list to verify instead of re-submitting.",
                ),
            ))
        }
        if let Some(page) = &m.page {
            let offset = page["offset"].as_u64().unwrap_or(0) as usize;
            let total = page["total"].as_u64().unwrap_or(0) as usize;
            root = root.child(if locale.is_en() {
                format!(
                    "{total} {} description(s)",
                    if m.include_reviewed { "matching" } else { "pending" }
                )
            } else {
                format!(
                    "{}正文 {total} 条",
                    if m.include_reviewed {
                        "符合条件的"
                    } else {
                        "待复核"
                    }
                )
            });
            for (i, item) in page["items"].as_array().into_iter().flatten().enumerate() {
                let disposition = item["disposition"].as_str().unwrap_or("pending");
                let cut = item["truncated"] == true;
                let mut actions = div().flex().flex_wrap().gap(px(8.));
                if cut {
                    actions = actions.child(button(
                        format!("backup-read-{i}"),
                        crate::l(locale, "展开全文", "Expand full text"),
                        Command::Read(i),
                        ready,
                        false,
                        &send,
                    ))
                }
                for (key, label) in [
                    ("manual", crate::l(locale, "确认有权迁移", "Confirm portable")),
                    ("excluded", crate::l(locale, "排除出备份", "Exclude from backup")),
                ]
                {
                    actions = actions.child(button(
                        format!("backup-rights-{key}-{i}"),
                        label,
                        Command::Rights(i, key.into()),
                        ready && !m.uncertain && !cut && disposition != key,
                        false,
                        &send,
                    ));
                }
                root = root
                    .child(
                        div()
                            .border_t_1()
                            .border_color(p.card_border)
                            .pt(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(item["title"].as_str().unwrap_or("").to_owned()),
                    )
                    .child(format!(
                        "{} · {} · {}",
                        if item["snapshotRevision"] == -1 {
                            crate::l(locale, "当前正文", "Current version").into()
                        } else if locale.is_en() {
                            format!("History rev {}", item["snapshotRevision"])
                        } else {
                            format!("历史版本 {}", item["snapshotRevision"])
                        },
                        item["sourceName"].as_str().unwrap_or(crate::l(
                            locale,
                            "旧来源未注明名称",
                            "Unnamed legacy source",
                        )),
                        match disposition {
                            "manual" => crate::l(locale, "可迁移", "Portable"),
                            "excluded" => crate::l(locale, "已排除", "Excluded"),
                            _ => crate::l(locale, "待复核", "Pending review"),
                        }
                    ))
                    .child(
                        div()
                            .id(format!("backup-body-{i}"))
                            .max_h(px(300.))
                            .overflow_y_scroll()
                            .child(item["description"].as_str().unwrap_or("").to_owned()),
                    )
                    .child(actions);
            }
            root = root.child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(button(
                        "backup-prev".into(),
                        crate::l(locale, "上一页", "Previous"),
                        Command::Page(offset.saturating_sub(20)),
                        ready && offset > 0,
                        false,
                        &send,
                    ))
                    .child(button(
                        "backup-next".into(),
                        crate::l(locale, "下一页", "Next"),
                        Command::Page(offset + 20),
                        ready && offset + 20 < total,
                        false,
                        &send,
                    ))
                    .child(button(
                        "backup-reread".into(),
                        crate::l(locale, "重新读取清单", "Reload List"),
                        Command::Page(0),
                        ready,
                        false,
                        &send,
                    )),
            );
        }
        root.into_any_element()
    });
    let (fraction, provenance) = inline_disclosure("backup-provenance", provenance, tier, 4., w, cx);
    root = root.child(div().mt(px(10.)).child(disclosure(
        "backup-provenance",
        crate::l(locale, "复核旧正文出处", "Review Legacy Description Provenance"),
        m.provenance_open, fraction, Command::Provenance, m.busy, &send, w, cx,
    ))).children(provenance);
    let mut controls = div()
        .flex()
        .flex_wrap()
        .gap(px(12.))
        .child(button(
            "backup-export".into(),
            crate::l(locale, "导出个人数据", "Export Personal Data"),
            Command::Export,
            ready && !m.export.is_empty(),
            false,
            &send,
        ))
        .child(button(
            "backup-select".into(),
            crate::l(locale, "选择备份并预览", "Select Backup & Preview"),
            Command::Select,
            ready,
            false,
            &send,
        ));
    if m.review {
        root = root.child(text(
            crate::l(
                locale,
                "上次恢复前音乐数据发生变化，尚未覆盖本机数据。请重新预览后确认。",
                "Music data changed before the last restore; local data was not overwritten. Preview again to confirm.",
            ),
        ));
        controls = controls.child(button(
            "backup-review".into(),
            crate::l(locale, "查看待复核恢复", "Review Pending Restore"),
            Command::Recover,
            ready,
            false,
            &send,
        ));
    }
    if m.staged {
        controls = controls.child(button(
            "backup-restart".into(),
            crate::l(locale, "现在重启恢复", "Restart & Restore Now"),
            Command::Restart,
            !m.busy,
            true,
            &send,
        ));
    }
    root.child(controls)
        .when(!m.notice.is_empty(), |r| {
            r.child(div().text_color(p.primary).child(m.notice.clone()))
        })
        .when(!m.error.is_empty() && m.preview.is_none(), |r| {
            r.child(div().text_color(p.danger).child(m.error.clone()))
        })
}
pub fn overlay(m: &Model, send: Send, w: &mut Window, cx: &mut App) -> AnyElement {
    let Some(v) = m.preview.as_ref() else {
        return div().into_any_element();
    };
    let locale = crate::ActiveLocaleState::current(cx);
    let ver = v["version"].as_u64().unwrap_or(2);
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let dirty = ver == 2 && (m.options != m.confirmed || m.stage_uncertain);
    let raw_date = v["createdAt"].as_str().unwrap_or("");
    let date = chrono::DateTime::parse_from_rfc3339(raw_date)
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%Y/%m/%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|_| raw_date.to_owned());
    let mut pane=div().id("personal-restore-scroll").w(px((w.viewport_size().width.as_f32()-48.).clamp(240.,740.))).max_h(px((w.viewport_size().height.as_f32()*0.85).max(200.))).overflow_y_scroll().p(px(24.)).rounded(px(16.)).bg(p.card_bg).border_1().border_color(p.card_border).shadow_lg().flex().flex_col().gap(px(5.)).text_size(px(13.)).text_color(p.fg)
   .child(div().text_size(px(22.)).font_weight(FontWeight::BOLD).child(crate::l(locale, "恢复预览", "Restore Preview"))).child(if locale.is_en() {
       format!("Backup time: {date} · Format v{ver}")
   } else {
       format!("备份时间：{date} · 格式版本 {ver}")
   })
   .child(crate::l(locale, "只恢复勾选的项目；未冲突的记录会合并保留。同一歌单、队列会话、播客订阅按整条记录处理。当前播放队列和版本关系按完整文档处理。", "Only checked items are restored; non-conflicting records are merged. Playlists, queue sessions, and podcast subscriptions are handled per record; current queue and version links are replaced as complete documents."));
    let cell = |val: String| div().w(px(85.)).child(val);
    pane = pane.child(
        div()
            .flex()
            .border_b_1()
            .border_color(p.card_border)
            .pb(px(6.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(div().flex_1().child(crate::l(locale, "恢复项目", "Restore Item")))
            .child(cell(crate::l(locale, "备份", "Backup").into()))
            .child(cell(crate::l(locale, "本机", "Local").into()))
            .child(cell(crate::l(locale, "身份重叠", "Overlaps").into())),
    );
    for row in v["rows"].as_array().into_iter().flatten() {
        let k = row["domain"].as_str().unwrap_or("");
        pane = pane.child(
            div()
                .flex()
                .items_center()
                .py(px(3.))
                .border_b_1()
                .border_color(p.card_border)
                .child(div().flex_1().child(check(
                    format!("backup-restore-{k}"),
                    label_for(k, ver, locale).into(),
                    m.options.domains.iter().any(|v| v == k),
                    Command::Domain(k.into()),
                    !m.busy,
                    &send,
                    w,
                    cx,
                )))
                .child(cell(row["incoming"].to_string()))
                .child(cell(
                    if ver == 2 && !m.options.domains.iter().any(|d| d == k) {
                        "—".into()
                    } else {
                        row["current"].to_string()
                    },
                ))
                .child(cell(
                    if ver == 2 && !m.options.domains.iter().any(|d| d == k) {
                        "—".into()
                    } else {
                        row["conflicts"].to_string()
                    },
                )),
        );
    }
    if let Some(music) = v
        .get("music")
        .filter(|_| m.options.domains.iter().any(|d| d == "music"))
    {
        pane = pane
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(crate::l(locale, "收藏与音乐整理", "Favorites & Music Organization")),
            )
            .child(crate::l(
                locale,
                "本项数量包含资料锚点、关联与历史记录，不代表歌曲数。",
                "Counts include metadata anchors, links, and history entries rather than track count.",
            ))
            .child(if locale.is_en() {
                format!(
                    "{} mapped entities, {} missing sources, {} unbound entities, {} overlapping records.",
                    music["mappedEntities"],
                    music["missingSources"],
                    music["unbound"],
                    music["conflicts"]
                )
            } else {
                format!(
                    "可映射实体 {}，缺少来源 {} 条，待绑定实体 {}，重叠记录 {}。",
                    music["mappedEntities"],
                    music["missingSources"],
                    music["unbound"],
                    music["conflicts"]
                )
            });
        for dep in music["dependencies"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if let Some(label) = match dep {
                "library:missing-sources" => {
                    Some(crate::l(
                        locale,
                        "部分歌曲来源尚未在本机入库，将保留离线资料，待来源可用后再绑定。",
                        "Some track sources are not yet in this library; offline metadata is preserved until sources become available.",
                    ))
                }
                "music:identity-reference-conflict" => {
                    Some(crate::l(
                        locale,
                        "存在身份引用、名称或流派层级冲突，请先修正对应对象。",
                        "Identity reference, name, or genre hierarchy conflicts exist; resolve those entries first.",
                    ))
                }
                "genres:dictionary" => Some(crate::l(
                    locale,
                    "流派字典及用户分类修改会一并核对。",
                    "Genre dictionary and custom category edits will be reconciled together.",
                )),
                "genres:cross-dictionary" => {
                    Some(crate::l(
                        locale,
                        "字典版本不同：本机内置定义保持不变，新增节点与修改按冲突策略恢复。",
                        "Dictionary version differs: built-in definitions remain unchanged; new nodes and edits restore according to conflict policy.",
                    ))
                }
                _ => None,
            } {
                pane = pane.child(label);
            }
        }
        for x in music["referenceConflicts"].as_array().into_iter().flatten() {
            pane = pane.child(div().text_color(p.danger).child(if locale.is_en() {
                format!(
                    "Reference conflict: {} · Backup {} · Local {}",
                    x["title"]
                        .as_str()
                        .or(x["incomingId"].as_str())
                        .unwrap_or(""),
                    x["incomingId"].as_str().unwrap_or(""),
                    x["targetIds"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            } else {
                format!(
                    "引用冲突：{} · 备份 {} · 本机 {}",
                    x["title"]
                        .as_str()
                        .or(x["incomingId"].as_str())
                        .unwrap_or(""),
                    x["incomingId"].as_str().unwrap_or(""),
                    x["targetIds"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join("、")
                )
            }));
        }
    }
    for dep in v["dependencies"].as_array().into_iter().flatten() {
        if dep["selected"] != true {
            pane = pane.child(
                div()
                    .text_color(p.neutral_500)
                    .child(dep["reason"].as_str().unwrap_or("").to_owned()),
            );
        }
    }
    let policy_send = send.clone();
    let menu_send = send.clone();
    let policy = div()
        .flex()
        .gap(px(8.))
        .items_center()
        .child(crate::l(locale, "冲突处理", "Conflict Resolution"))
        .child(
            crate::controls::BohrSelect::new(
                "backup-policy",
                m.options.conflict.clone(),
                vec![
                    crate::controls::SelectOption::new("keep-local", crate::l(locale, "保留本机记录", "Keep local records")),
                    crate::controls::SelectOption::new("use-backup", crate::l(locale, "使用备份记录", "Use backup records")),
                ],
            )
            .w(px(142.))
            .compact_surface(p.card_bg, p.fg, p.card_border)
            .open(m.policy_open)
            .disabled(m.busy)
            .on_toggle(move |open, w, cx| menu_send(Command::PolicyMenu(open), w, cx))
            .on_select(move |v, w, cx| policy_send(Command::Policy(v.to_string()), w, cx)),
        );
    pane=pane.child(policy).child(if ver==2{crate::l(locale, "音乐整理按稳定目标和字段处理冲突。预览后音乐数据再次变化时，恢复会暂停供你重新核对。统计按日期和曲目合并，不相加。", "Music organization resolves conflicts by stable targets and fields. If music data changes after preview, restore pauses for re-verification. Statistics merge by date and track rather than summing.")}else{crate::l(locale, "统计按日期和曲目合并，不相加。重启恢复时会按所选规则与最新保存记录合并。", "Statistics merge by date and track rather than summing. On restart, records merge with the latest saved state per the selected rule.")});
    if let Some(roots) = v["roots"].as_array().filter(|r| !r.is_empty()) {
        pane = pane
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(crate::l(locale, "音乐路径映射", "Music Path Mapping")),
            )
            .child(crate::l(locale, "这里只更新引用，不移动音频。", "Only updates references; audio files are not moved."));
        for (i, from) in roots.iter().filter_map(Value::as_str).enumerate() {
            pane = pane.child(
                div()
                    .flex()
                    .gap(px(10.))
                    .items_center()
                    .child(div().flex_1().child(from.to_owned()))
                    .child(button(
                        format!("backup-root-{i}"),
                        m.options
                            .mappings
                            .iter()
                            .find(|m| m.from == from)
                            .map_or_else(
                                || crate::l(locale, "选择此目录在本机的位置", "Select local folder").into(),
                                |m| m.to.clone(),
                            ),
                        Command::Map(from.into()),
                        !m.busy,
                        false,
                        &send,
                    )),
            );
        }
        if v["rootsTruncated"] == true {
            pane = pane.child(crate::l(
                locale,
                "这里只列出前 100 个目录；未映射的来源引用仍会保留为离线资料。",
                "Only the first 100 folders are shown; unmapped source references stay as offline metadata.",
            ));
        }
    }
    if dirty {
        pane = pane.child(
            div()
                .text_color(p.primary)
                .child(crate::l(
                    locale,
                    "选择已变化，请更新预览后再确认恢复。",
                    "Selection changed; refresh preview before confirming restore.",
                )),
        );
    }
    if !m.error.is_empty() {
        pane = pane.child(div().text_color(p.danger).child(m.error.clone()));
    }
    let mut row = div().flex().flex_wrap().gap(px(12.)).child(button(
        "backup-cancel".into(),
        crate::l(locale, "取消", "Cancel"),
        Command::Cancel,
        !m.busy,
        false,
        &send,
    ));
    if ver == 2 {
        row = row.child(button(
            "backup-refresh".into(),
            crate::l(locale, "更新预览", "Refresh Preview"),
            Command::Refresh,
            !m.busy && !m.options.domains.is_empty(),
            false,
            &send,
        ));
    }
    pane = pane.child(row.child(button(
        "backup-stage".into(),
        crate::l(locale, "确认，在下次启动时恢复", "Confirm & Restore on Next Launch"),
        Command::Stage,
        !m.busy
            && !m.options.domains.is_empty()
            && !dirty
            && (!m.blocked || !m.options.domains.iter().any(|k| k == "music")),
        true,
        &send,
    )));
    let key = send.clone();
    let focus = w
        .use_keyed_state("personal-restore-modal-focus", cx, |w, cx| {
            let f = cx.focus_handle();
            f.focus(w, cx);
            f
        })
        .read(cx)
        .clone();
    div()
        .id("personal-restore-overlay")
        .absolute()
        .inset_0()
        .size_full()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(p.dialog_backdrop)
        .track_focus(&focus)
        .on_key_down(move |e, w, cx| {
            if e.keystroke.key == "escape" {
                key(Command::Cancel, w, cx);
                cx.stop_propagation()
            }
        })
        .child(pane)
        .into_any_element()
}
