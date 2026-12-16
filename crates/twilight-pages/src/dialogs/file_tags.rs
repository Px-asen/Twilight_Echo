//! Shared physical-file tag editor used by TrackInfo and the file inbox.
use super::*;
use gpui::{Div, Hsla};
use twilight_core::file_tags::{Patch, Receipt};
use twilight_core::twilight_db::file_tags::File;
use twilight_core::twilight_media::duplicates::{
    DuplicateConfidence, DuplicateDetectionResult, DuplicateEvidenceKind, DuplicatePlanAction,
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub generation: u64,
    pub embedded_track: bool,
    pub local_tracks: usize,
    pub files: Vec<File>,
    pub form: Patch,
    /// The single captured file's values the form was prefilled with; only differences are written.
    #[serde(default)]
    pub original: Patch,
    pub preview: Option<Patch>,
    pub preview_page: usize,
    pub receipt: Receipt,
    pub results_open: bool,
    pub results_page: usize,
    pub busy: bool,
    pub selection_ready: bool,
    pub error: String,
    pub cover_error: String,
    pub duplicates_view: bool,
    pub duplicates: Option<DuplicateDetectionResult>,
    pub duplicate_error: String,
    pub duplicate_group: usize,
    pub duplicate_page: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    OpenTrackInfo,
    Close,
    Field(&'static str, String),
    Cover,
    Preview(bool),
    Write,
    Restore,
    PreviewPage(usize),
    ResultsPage(usize),
    ToggleResults,
    View(bool),
    Detect,
    DuplicateGroup(usize),
    DuplicatePage(usize),
}
fn emit(bus: &DialogsActions, action: Action) {
    bus.dispatch(&DialogsAction::FileTags(action));
}
fn focus(key: impl Into<SharedString>, w: &mut Window, cx: &mut App) -> FocusHandle {
    let key: SharedString = key.into();
    w.use_keyed_state(key, cx, |_, cx| cx.focus_handle().tab_stop(true))
        .read(cx)
        .clone()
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
    label: impl Into<SharedString>,
    enabled: bool,
    primary: bool,
    action: Action,
    bus: &DialogsActions,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let file_input = id == "cover";
    let disclosure = id == "results";
    let id = format!("file-tags-{id}");
    let f = focus(format!("{id}-focus"), w, cx).tab_stop(enabled);
    let click = bus.clone();
    let keyboard = bus.clone();
    let key_action = action.clone();
    audited(
        id.clone(),
        div()
            .id(SharedString::from(id))
            .track_focus(&f)
            .min_h(px(36.))
            .px(px(12.))
            .py(px(7.))
            .rounded(px(5.))
            .border_1()
            .border_color(if primary {
                Hsla::from(rgb(0x6845de))
            } else {
                Hsla::from(rgba(0x6845de5c))
            })
            .bg(if primary {
                Hsla::from(rgb(0x6845de))
            } else {
                gpui::transparent_black()
            })
            .text_color(if primary {
                Hsla::white()
            } else {
                Hsla::from(rgb(0x5635bb))
            })
            .when(file_input, |d| {
                d.min_h(px(22.))
                    .rounded(px(2.))
                    .px(px(6.))
                    .py(px(1.))
                    .line_height(px(18.))
                    .bg(p.neutral_100)
                    .border_color(p.neutral_500)
                    .text_color(p.neutral_900)
            })
            .when(disclosure, |d| {
                d.min_h(px(0.))
                    .p_0()
                    .border_0()
                    .bg(gpui::transparent_black())
                    .text_color(p.neutral_900)
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .when(!enabled, |d| d.opacity(0.55))
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(move |s| s.bg(p.primary.opacity(0.18)))
                    .focus_visible(move |s| s.border_color(p.primary))
                    .on_click(move |_, _, _| emit(&click, action.clone()))
                    .on_key_down(move |e, w, cx| {
                        if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                            emit(&keyboard, key_action.clone());
                            w.prevent_default();
                            cx.stop_propagation();
                        }
                    })
            })
            .child(label.into()),
    )
    .into_any_element()
}
fn row() -> Div {
    div().flex().flex_wrap().items_center().gap(px(12.))
}
fn field(
    key: &'static str,
    label: &'static str,
    value: &str,
    busy: bool,
    bus: &DialogsActions,
    w: &mut Window,
    cx: &mut App,
) -> Div {
    let id = format!("file-tags-{key}");
    let f = focus(format!("{id}-focus"), w, cx).tab_stop(!busy);
    let submit = bus.clone();
    let bus = bus.clone();
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(5.))
        .text_size(px(12.))
        .line_height(px(19.8))
        .font_weight(FontWeight::SEMIBOLD)
        .child(label)
        .child(audited(
            id.clone(),
            BohrInput::new(SharedString::from(id), value.to_owned())
                .w_full()
                .track_focus(f)
                .disabled(busy)
                .max_length(1024)
                .font_size(12.)
                .h(px(34.))
                .px(px(8.))
                .rounded(px(4.))
                .on_change(move |value, _, _| emit(&bus, Action::Field(key, value)))
                .on_submit(move |_, _, _| emit(&submit, Action::Preview(false))),
        ))
}
fn patch_label(label: &str, locale: UiLocale) -> &str {
    if !locale.is_en() {
        return label;
    }
    match label {
        "标题" => "Title",
        "歌手" => "Artist",
        "专辑" => "Album",
        "专辑歌手" => "Album Artist",
        "曲目号" => "Track",
        "碟号" => "Disc",
        "年份" => "Year",
        "流派" => "Genre",
        "封面" => "Cover",
        other => other,
    }
}
fn before(file: &File, label: &str, locale: UiLocale) -> String {
    let key = match label {
        "标题" | "Title" => "title",
        "歌手" | "Artist" => "artist",
        "专辑" | "Album" => "album",
        "专辑歌手" | "Album Artist" => "albumArtist",
        "曲目号" | "Track" => "trackNumber",
        "碟号" | "Disc" => "discNumber",
        "年份" | "Year" => "year",
        "流派" | "Genre" => "genre",
        _ => return l(locale, "曲库封面", "Library cover").into(),
    };
    match &file.before[key] {
        serde_json::Value::Null => l(locale, "未记录", "Not recorded").into(),
        serde_json::Value::String(s) => s.clone(),
        v => v.to_string(),
    }
}
fn edit(m: &Model, bus: &DialogsActions, w: &mut Window, cx: &mut App) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let muted = cx
        .global::<ActiveThemeState>()
        .tokens
        .color_opt("--te-neutral-600")
        .unwrap_or(p.neutral_500);
    let mut form = div().flex().flex_col().gap(px(12.)).child(
        div()
            .text_size(px(12.))
            .text_color(muted)
            .child(l(
                locale,
                "批量写入只会覆盖填写的字段。每次写入都先创建可恢复备份。",
                "Batch writes only overwrite filled fields. A recoverable backup is created before each write.",
            )),
    );
    let mut grid = div().flex().flex_col().gap(px(10.));
    for pair in [
        [
            ("title", l(locale, "标题", "Title"), m.form.title.as_str()),
            ("artist", l(locale, "歌手", "Artist"), m.form.artist.as_str()),
        ],
        [
            ("album", l(locale, "专辑", "Album"), m.form.album.as_str()),
            (
                "albumArtist",
                l(locale, "专辑歌手", "Album Artist"),
                m.form.album_artist.as_str(),
            ),
        ],
        [
            ("track", l(locale, "曲目号", "Track"), m.form.track.as_str()),
            ("disc", l(locale, "碟号", "Disc"), m.form.disc.as_str()),
        ],
        [
            ("year", l(locale, "年份", "Year"), m.form.year.as_str()),
            ("genre", l(locale, "流派", "Genre"), m.form.genre.as_str()),
        ],
    ] {
        let mut fields = div()
            .flex()
            .gap(px(10.))
            .when(w.viewport_size().width.as_f32() <= 560., |d| d.flex_col());
        for (key, label, value) in pair {
            fields = fields.child(field(key, label, value, m.busy, bus, w, cx));
        }
        grid = grid.child(fields);
    }
    form = form.child(
        grid.child(
            div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(px(19.8))
                .child(l(locale, "封面", "Cover"))
                .child(
                    row()
                        .w_full()
                        .h(px(38.))
                        .px(px(8.))
                        .gap(px(4.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(p.card_border)
                        .child(button(
                            "cover",
                            l(locale, "选择文件", "Choose File"),
                            !m.busy,
                            false,
                            Action::Cover,
                            bus,
                            w,
                            cx,
                        ))
                        .child(
                            m.form
                                .cover
                                .as_ref()
                                .map(|(n, _)| n.clone())
                                .unwrap_or_else(|| l(locale, "未选择文件", "No file selected").into()),
                        ),
                ),
        ),
    );
    if !m.cover_error.is_empty() {
        form = form.child(
            div()
                .text_size(px(12.))
                .text_color(p.danger)
                .child(m.cover_error.clone()),
        );
    }
    let failed = m.receipt.rows.iter().any(|r| r.status != "success");
    let mut actions = row()
        .when(w.viewport_size().width.as_f32() <= 560., |d| {
            d.flex_col().items_stretch()
        })
        .mt(px(8.))
        .justify_between()
        .child(button(
            "restore",
            l(locale, "从恢复日志还原", "Restore from Recovery Log"),
            !m.busy,
            false,
            Action::Restore,
            bus,
            w,
            cx,
        ))
        .child(button(
            "preview",
            if m.busy {
                l(locale, "正在写入", "Writing…").into()
            } else if locale.is_en() {
                format!("Preview changes for {} tracks", m.local_tracks)
            } else {
                format!("预览 {} 首的修改", m.local_tracks)
            },
            !m.busy
                && m.selection_ready
                && !m.files.is_empty()
                && !m.form.changes_from(&m.original).values().is_empty()
                && m.cover_error.is_empty(),
            true,
            Action::Preview(false),
            bus,
            w,
            cx,
        ));
    if failed {
        actions = actions.child(button(
            "retry",
            l(locale, "预览失败项并重试", "Preview Failed & Retry"),
            !m.busy,
            false,
            Action::Preview(true),
            bus,
            w,
            cx,
        ));
    }
    form = form.child(actions);
    if let Some(patch) = &m.preview {
        let mut preview = div().flex().flex_col().gap(px(10.)).child(
            div()
                .text_size(px(14.))
                .child(l(
                    locale,
                    "请核对前后值。只写入改动过的字段，未改动或未填写的字段保持原值；封面写入后请后台重扫刷新。",
                    "Review before/after values. Only changed fields are written; unchanged or blank fields keep their original values. Rescan in background after writing covers to refresh.",
                )),
        );
        for file in m.files.iter().skip(m.preview_page * 50).take(50) {
            let text = |k| file.before[k].as_str().unwrap_or("");
            let mut card = div().flex().flex_col().gap(px(4.)).child(
                div().font_weight(FontWeight::BOLD).child(format!(
                    "{} · {} · {}",
                    text("title"),
                    text("artist"),
                    text("album")
                )),
            );
            for (label, value) in patch.values() {
                let shown_label = patch_label(label, locale);
                let sep = if locale.is_en() { ": " } else { "：" };
                card = card.child(div().child(format!(
                    "{shown_label}{sep}{} → {value}",
                    before(file, label, locale)
                )));
            }
            preview = preview.child(card);
        }
        preview = preview.child(
            row()
                .child(button(
                    "preview-prev",
                    l(locale, "上一页预览", "Prev Preview"),
                    m.preview_page > 0 && !m.busy,
                    false,
                    Action::PreviewPage(m.preview_page.saturating_sub(1)),
                    bus,
                    w,
                    cx,
                ))
                .child(if locale.is_en() {
                    format!("Page {} · {} files", m.preview_page + 1, m.files.len())
                } else {
                    format!("第 {} 页 · {} 个文件", m.preview_page + 1, m.files.len())
                })
                .child(button(
                    "preview-next",
                    l(locale, "下一页预览", "Next Preview"),
                    (m.preview_page + 1) * 50 < m.files.len() && !m.busy,
                    false,
                    Action::PreviewPage(m.preview_page + 1),
                    bus,
                    w,
                    cx,
                ))
                .child(button(
                    "write",
                    if locale.is_en() {
                        format!("Confirm write to {} files", m.files.len())
                    } else {
                        format!("确认写入 {} 个文件", m.files.len())
                    },
                    !m.busy,
                    true,
                    Action::Write,
                    bus,
                    w,
                    cx,
                )),
        );
        form = form.child(audited("file-tags-preview-table", preview));
    }
    form.into_any_element()
}
fn duplicates(m: &Model, bus: &DialogsActions, w: &mut Window, cx: &mut App) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let muted = cx
        .global::<ActiveThemeState>()
        .tokens
        .color_opt("--te-neutral-600")
        .unwrap_or(p.neutral_500);
    let mut root = div().flex().flex_col().gap(px(14.)).child(
        row()
            .justify_between()
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(px(19.8))
                    .text_color(muted)
                    .child(l(
                        locale,
                        "仅展示建议，不会删除文件、合并条目或修改标签。",
                        "Suggestions only. No files will be deleted, entries merged, or tags modified.",
                    )),
            )
            .child(button(
                "detect",
                l(locale, "重新检查", "Recheck"),
                !m.busy,
                false,
                Action::Detect,
                bus,
                w,
                cx,
            )),
    );
    if !m.duplicate_error.is_empty() {
        root = root.child(div().text_color(p.danger).child(m.duplicate_error.clone()));
    } else if m.busy {
        root = root.child(l(
            locale,
            "正在读取本地音乐库并计算重复项。",
            "Reading local library and detecting duplicates.",
        ));
    } else if let Some(result) = &m.duplicates {
        if let Some(group) = result.groups.get(m.duplicate_group) {
            let kind = match group.kind {
                DuplicateEvidenceKind::Path => l(locale, "相同路径", "Same Path"),
                DuplicateEvidenceKind::ContentHash => l(locale, "相同文件 hash", "Same File Hash"),
                DuplicateEvidenceKind::AudioFingerprint => {
                    l(locale, "相同音频指纹", "Same Audio Fingerprint")
                }
                DuplicateEvidenceKind::MetadataCandidate => {
                    l(locale, "相近元数据", "Similar Metadata")
                }
                DuplicateEvidenceKind::LogicalTrack => l(locale, "相同曲目", "Same Track"),
            };
            let confidence = match group.confidence {
                DuplicateConfidence::Exact => l(locale, "精确", "Exact"),
                DuplicateConfidence::Probable => l(locale, "较高", "Probable"),
                DuplicateConfidence::Possible => l(locale, "待确认", "Possible"),
            };
            let action = if result.suggestions.iter().any(|s| {
                s.group.key == group.key && s.action == DuplicatePlanAction::MergeSuggestion
            }) {
                l(locale, "精确匹配建议", "Exact Match Suggestion")
            } else {
                l(locale, "仅供复核", "Review Only")
            };
            root = root.child(
                row()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .child(if locale.is_en() {
                                format!("{kind} · {confidence} confidence")
                            } else {
                                format!("{kind} · {confidence}置信度")
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(muted)
                            .child(if locale.is_en() {
                                format!("{} candidates · {action}", group.items.len())
                            } else {
                                format!("{} 个候选 · {action}", group.items.len())
                            }),
                    ),
            );
            for item in group.items.iter().skip(m.duplicate_page * 50).take(50) {
                let name = item
                    .file_path
                    .rsplit(['\\', '/'])
                    .next()
                    .unwrap_or(&item.file_path);
                root = root.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .border_1()
                        .border_color(p.card_border)
                        .rounded(px(6.))
                        .p(px(12.))
                        .child(if item.title.is_empty() {
                            name.to_owned()
                        } else {
                            item.title.clone()
                        })
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(muted)
                                .child(format!("{} · {name}", item.artist)),
                        ),
                );
            }
            root = root.child(
                row()
                    .child(button(
                        "duplicate-prev-page",
                        l(locale, "上一页候选", "Prev Candidates"),
                        m.duplicate_page > 0,
                        false,
                        Action::DuplicatePage(m.duplicate_page.saturating_sub(1)),
                        bus,
                        w,
                        cx,
                    ))
                    .child(format!(
                        "{}–{} / {}",
                        m.duplicate_page * 50 + 1,
                        ((m.duplicate_page + 1) * 50).min(group.items.len()),
                        group.items.len()
                    ))
                    .child(button(
                        "duplicate-next-page",
                        l(locale, "下一页候选", "Next Candidates"),
                        (m.duplicate_page + 1) * 50 < group.items.len(),
                        false,
                        Action::DuplicatePage(m.duplicate_page + 1),
                        bus,
                        w,
                        cx,
                    ))
                    .child(button(
                        "duplicate-prev-group",
                        l(locale, "上一组", "Prev Group"),
                        m.duplicate_group > 0,
                        false,
                        Action::DuplicateGroup(m.duplicate_group.saturating_sub(1)),
                        bus,
                        w,
                        cx,
                    ))
                    .child(if locale.is_en() {
                        format!(
                            "Group {} / {}",
                            m.duplicate_group + 1,
                            result.groups.len()
                        )
                    } else {
                        format!("第 {} / {} 组", m.duplicate_group + 1, result.groups.len())
                    })
                    .child(button(
                        "duplicate-next-group",
                        l(locale, "下一组", "Next Group"),
                        m.duplicate_group + 1 < result.groups.len(),
                        false,
                        Action::DuplicateGroup(m.duplicate_group + 1),
                        bus,
                        w,
                        cx,
                    )),
            );
        } else {
            root = root.child(l(
                locale,
                "未发现需要复核的重复歌曲。",
                "No duplicate tracks found for review.",
            ));
        }
    }
    root.into_any_element()
}
#[derive(Clone)]
struct FocusState {
    scope: FocusHandle,
    close: FocusHandle,
    restore: Option<FocusHandle>,
}
pub fn render(m: &Model, bus: &DialogsActions, w: &mut Window, cx: &mut App) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let muted = cx
        .global::<ActiveThemeState>()
        .tokens
        .color_opt("--te-neutral-600")
        .unwrap_or(p.neutral_500);
    let f = w
        .use_keyed_state(format!("file-tags-scope-{}", m.generation), cx, |w, cx| {
            FocusState {
                scope: cx.focus_handle(),
                close: cx.focus_handle().tab_stop(true),
                restore: w.focused(cx),
            }
        })
        .read(cx)
        .clone();
    if !f.scope.contains_focused(w, cx) {
        f.close.focus(w, cx);
    }
    let close = bus.clone();
    let restore = f.restore.clone();
    let enabled = !m.busy;
    let header = row()
        .justify_between()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_size(px(18.))
                        .font_weight(FontWeight::BOLD)
                        .child(l(locale, "标签与重复歌曲", "Tags & Duplicate Tracks")),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(muted)
                        .child(if locale.is_en() {
                            format!("{} local tracks selected", m.local_tracks)
                        } else {
                            format!("{} 首本地歌曲已选中", m.local_tracks)
                        }),
                ),
        )
        .child(audited(
            "file-tags-close",
            div()
                .id("file-tags-close")
                .track_focus(&f.close)
                .w(px(32.))
                .h(px(32.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(20.))
                .child("×")
                .when(enabled, |d| {
                    d.cursor_pointer().on_click(move |_, w, cx| {
                        if let Some(f) = &restore {
                            f.focus(w, cx);
                        }
                        emit(&close, Action::Close);
                    })
                }),
        ));
    let mut tabs = div()
        .flex()
        .gap(px(4.))
        .mt(px(18.))
        .mb(px(10.))
        .border_b_1()
        .border_color(p.card_border);
    let tab_accent = cx
        .global::<ActiveThemeState>()
        .tokens
        .color_opt("--te-primary-600")
        .unwrap_or_else(|| Hsla::from(rgb(0x6345d5)));
    let edit_focus =
        focus("file-tags-tab-edit-focus", w, cx).tab_stop(!m.duplicates_view && !m.busy);
    let duplicates_focus =
        focus("file-tags-tab-duplicates-focus", w, cx).tab_stop(m.duplicates_view && !m.busy);
    for (dupes, label) in [
        (false, l(locale, "编辑标签", "Edit Tags")),
        (true, l(locale, "重复检查", "Duplicate Check")),
    ] {
        let keys = bus.clone();
        let bus = bus.clone();
        let key = if dupes { "duplicates" } else { "edit" };
        let selected = m.duplicates_view == dupes;
        let tab_focus = if dupes {
            duplicates_focus.clone()
        } else {
            edit_focus.clone()
        };
        let tab_edit = edit_focus.clone();
        let tab_duplicates = duplicates_focus.clone();
        tabs = tabs.child(audited(
            format!("file-tags-tab-{key}"),
            div()
                .id(SharedString::from(format!("file-tags-tab-{key}")))
                .track_focus(&tab_focus)
                .px(px(10.))
                .py(px(8.))
                .border_b_2()
                .border_color(if selected {
                    p.primary
                } else {
                    gpui::transparent_black()
                })
                .text_color(if selected { tab_accent } else { p.neutral_900 })
                .when(selected, |d| d.font_weight(FontWeight::BOLD))
                .cursor_pointer()
                .on_click(move |_, _, _| emit(&bus, Action::View(dupes)))
                .on_key_down(move |e, w, cx| match e.keystroke.key.as_str() {
                    "left" | "right" | "home" | "end" => {
                        let target = match e.keystroke.key.as_str() {
                            "home" => false,
                            "end" => true,
                            _ => !dupes,
                        };
                        emit(&keys, Action::View(target));
                        if target {
                            tab_duplicates.focus(w, cx)
                        } else {
                            tab_edit.focus(w, cx)
                        }
                        w.prevent_default();
                        cx.stop_propagation();
                    }
                    "enter" | "space" => {
                        emit(&keys, Action::View(dupes));
                        w.prevent_default();
                        cx.stop_propagation();
                    }
                    _ => {}
                })
                .child(label),
        ));
    }
    let count = |s| m.receipt.rows.iter().filter(|r| r.status == s).count();
    let live = if m.busy {
        l(
            locale,
            "正在处理，请勿关闭此窗口。",
            "Processing, please do not close this window.",
        )
        .into()
    } else if !m.error.is_empty() {
        m.error.clone()
    } else if !m.receipt.rows.is_empty() {
        if locale.is_en() {
            format!(
                "Succeeded: {}; Failed: {}; Rolled back: {}; Not attempted: {}.",
                count("success"),
                count("failed"),
                count("rolledBack"),
                count("notAttempted")
            )
        } else {
            format!(
                "已成功 {} 项；失败 {} 项；已回滚 {} 项；未执行 {} 项。",
                count("success"),
                count("failed"),
                count("rolledBack"),
                count("notAttempted")
            )
        }
    } else {
        String::new()
    };
    let mut content = div()
        .flex()
        .flex_col()
        .child(header)
        .child(tabs)
        .child(
            div()
                .min_h(px(18.))
                .my(px(8.))
                .text_size(px(12.))
                .text_color(if m.error.is_empty() { muted } else { p.danger })
                .line_height(px(19.8))
                .when(!live.is_empty(), |d| d.child(live)),
        )
        .child(if m.duplicates_view {
            duplicates(m, bus, w, cx)
        } else {
            edit(m, bus, w, cx)
        });
    if !m.receipt.warning.is_empty() {
        content = content.child(
            div()
                .text_size(px(12.))
                .text_color(p.danger)
                .child(m.receipt.warning.clone()),
        );
    }
    if !m.receipt.rows.is_empty() {
        let mut details = div()
            .mt(px(16.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(button(
                "results",
                if m.results_open {
                    l(locale, "▾ 查看逐项结果", "▾ View Itemized Results")
                } else {
                    l(locale, "▸ 查看逐项结果", "▸ View Itemized Results")
                },
                true,
                false,
                Action::ToggleResults,
                bus,
                w,
                cx,
            ));
        if m.results_open {
            for result in m.receipt.rows.iter().skip(m.results_page * 50).take(50) {
                details = details.child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            div()
                                .w(px(96.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(match result.status.as_str() {
                                    "success" => Hsla::from(rgb(0x18794e)),
                                    "notAttempted" => Hsla::from(rgb(0x875a00)),
                                    _ => Hsla::from(rgb(0xb42318)),
                                })
                                .child(result.status.clone()),
                        )
                        .child(
                            div().flex_1().min_w_0().child(result.name.clone()).child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(muted)
                                    .child(result.message.clone()),
                            ),
                        ),
                );
            }
            details = details.child(
                row()
                    .child(button(
                        "results-prev",
                        l(locale, "上一页结果", "Prev Results"),
                        m.results_page > 0,
                        false,
                        Action::ResultsPage(m.results_page.saturating_sub(1)),
                        bus,
                        w,
                        cx,
                    ))
                    .child(button(
                        "results-next",
                        l(locale, "下一页结果", "Next Results"),
                        (m.results_page + 1) * 50 < m.receipt.rows.len(),
                        false,
                        Action::ResultsPage(m.results_page + 1),
                        bus,
                        w,
                        cx,
                    )),
            );
        }
        content = content.child(details);
    }
    let key = bus.clone();
    let scope = f.scope.clone();
    let fallback = f.close.clone();
    let restore = f.restore;
    let card = div()
        .id("file-tags-dialog")
        .relative()
        .track_focus(&f.scope)
        .w(px((w.viewport_size().width.as_f32() - 32.).min(760.)))
        .max_h(px((w.viewport_size().height.as_f32() - 48.).min(780.)))
        .overflow_y_scroll()
        .p(px(20.))
        .border_1()
        .border_color(p.card_border)
        .rounded(px(8.))
        .bg(p.card_bg)
        .text_color(p.neutral_900)
        .text_size(px(14.))
        .line_height(px(23.1))
        .shadow_lg()
        .on_key_down(move |e, w, cx| match e.keystroke.key.as_str() {
            "escape" => {
                if enabled {
                    if let Some(f) = &restore {
                        f.focus(w, cx);
                    }
                    emit(&key, Action::Close);
                }
                cx.stop_propagation();
            }
            "tab" => {
                let mut seen = vec![];
                loop {
                    if e.keystroke.modifiers.shift {
                        w.focus_prev(cx)
                    } else {
                        w.focus_next(cx)
                    }
                    if scope.contains_focused(w, cx) {
                        break;
                    }
                    let current = w.focused(cx);
                    if current.is_none() || seen.contains(&current) {
                        fallback.focus(w, cx);
                        break;
                    }
                    seen.push(current);
                }
                w.prevent_default();
                cx.stop_propagation();
            }
            "enter" | "space" if fallback.is_focused(w) && enabled => {
                if let Some(f) = &restore {
                    f.focus(w, cx);
                }
                emit(&key, Action::Close);
                w.prevent_default();
                cx.stop_propagation();
            }
            _ => {}
        })
        .child(content);
    let card = if m.embedded_track {
        div()
            .id("file-tags-track-frame")
            .relative()
            .w(px((w.viewport_size().width.as_f32() - 40.).min(940.)))
            .max_h(px(w.viewport_size().height.as_f32() - 56.))
            .overflow_y_scroll()
            .border_1()
            .border_color(p.card_border)
            .rounded(p.dialog_radius)
            .bg(p.card_bg)
            .shadow_lg()
            .child(card)
            .into_any_element()
    } else {
        card.into_any_element()
    };
    div()
        .absolute()
        .inset_0()
        .flex()
        .when(!m.embedded_track, |d| d.items_center().justify_center())
        .when(m.embedded_track, |d| d.items_start().justify_start())
        .occlude()
        .child(twilight_ui::BackdropBlur::new("file-tags-blur", px(4.)))
        .child(div().absolute().inset_0().bg(p.neutral_900.opacity(0.4)))
        .child(card)
        .into_any_element()
}
