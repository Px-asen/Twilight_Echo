use crate::dialogs::{DialogsAction, DialogsActions};
use gpui::prelude::*;
use gpui::{AnyElement, App, FontWeight, Window, div, px};
use serde::{Deserialize, Serialize};
use twilight_core::twilight_db::playlist_migration::PlaylistMigrationConflict;
use twilight_ui::{ActiveLocaleState, ActiveThemeState, BohrButton, BohrButtonVariant, ModalDialogShell, UiLocale, l};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationDialogModel {
    pub conflicts: Vec<PlaylistMigrationConflict>,
    pub error: String,
    pub pending: bool,
    pub replacements: Vec<twilight_core::twilight_db::playlist_migration::PlaylistReplacement>,
}

/// Formats a concise track-count delta summary between GPUI local count and legacy Electron source.
pub fn format_conflict_delta(local_exists: bool, local_count: usize, source_count: Option<usize>) -> String {
    format_conflict_delta_for(local_exists, local_count, source_count, UiLocale::ZhCn)
}

/// Localized variant of [`format_conflict_delta`].
pub fn format_conflict_delta_for(
    local_exists: bool,
    local_count: usize,
    source_count: Option<usize>,
    locale: UiLocale,
) -> String {
    match (local_exists, source_count) {
        (true, Some(src)) => {
            let delta = src as isize - local_count as isize;
            if delta == 0 {
                l(locale, "曲目数量一致，内容存在差异", "Same track count, contents differ")
                    .to_string()
            } else if delta > 0 {
                if locale.is_en() {
                    format!(
                        "Original has {delta} more {}",
                        if delta == 1 { "track" } else { "tracks" }
                    )
                } else {
                    format!("原版比 GPUI 多 {delta} 首")
                }
            } else {
                let n = delta.unsigned_abs();
                if locale.is_en() {
                    format!(
                        "GPUI has {n} more {}",
                        if n == 1 { "track" } else { "tracks" }
                    )
                } else {
                    format!("GPUI 比原版多 {n} 首")
                }
            }
        }
        (false, Some(src)) => {
            if locale.is_en() {
                format!(
                    "Deleted in GPUI; original keeps {src} {}",
                    if src == 1 { "track" } else { "tracks" }
                )
            } else {
                format!("GPUI 已删除，原版保留 {src} 首")
            }
        }
        (true, None) => {
            if locale.is_en() {
                format!(
                    "Deleted in original; GPUI keeps {local_count} {}",
                    if local_count == 1 { "track" } else { "tracks" }
                )
            } else {
                format!("原版已删除，GPUI 保留 {local_count} 首")
            }
        }
        (false, None) => l(locale, "两侧均已移除", "Removed on both sides").to_string(),
    }
}

fn sample_source_titles(conflict: &PlaylistMigrationConflict) -> Vec<String> {
    let Some(doc) = conflict.source_document.as_ref() else {
        return Vec::new();
    };
    let arr = doc["imported"]["entries"]
        .as_array()
        .or_else(|| doc["tracks"].as_array());
    arr.into_iter()
        .flatten()
        .filter_map(|item| {
            item["raw"]["title"]
                .as_str()
                .or_else(|| item["title"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
        })
        .take(3)
        .collect()
}

pub fn render(
    model: &MigrationDialogModel,
    actions: &DialogsActions,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let palette = cx.global::<ActiveThemeState>().palette.clone();
    let mut body = div()
        .id("playlist-migration-list")
        .max_h(px(440.))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(14.));
    if model.pending {
        body = body.child(
            div()
                .px(px(10.))
                .py(px(7.))
                .rounded(px(8.))
                .bg(palette.primary_soft)
                .text_size(px(12.))
                .text_color(palette.primary)
                .child(l(
                    locale,
                    "正在处理歌单迁移操作，请稍候…",
                    "Processing playlist migration, please wait…",
                )),
        );
    }
    if model.conflicts.is_empty() {
        body = body.child(l(
            locale,
            "没有待处理的歌单冲突",
            "No pending playlist conflicts",
        ));
    }
    for (index, conflict) in model.conflicts.iter().enumerate() {
        let name = conflict
            .source_document
            .as_ref()
            .and_then(|v| v["name"].as_str())
            .unwrap_or(&conflict.playlist_id);
        let source = conflict.source_document.as_ref().map(|v| {
            v["imported"]["entries"]
                .as_array()
                .or_else(|| v["trackIds"].as_array())
                .or_else(|| v["tracks"].as_array())
                .map_or(0, Vec::len)
        });
        let local = conflict
            .local_name
            .as_ref()
            .map(|name| {
                if locale.is_en() {
                    format!(
                        "GPUI \"{name}\" · {} {}",
                        conflict.local_count,
                        if conflict.local_count == 1 {
                            "track"
                        } else {
                            "tracks"
                        }
                    )
                } else {
                    format!("GPUI「{name}」· {} 首", conflict.local_count)
                }
            })
            .unwrap_or_else(|| l(locale, "GPUI 中已删除", "Deleted in GPUI").into());
        let delta_summary = format_conflict_delta_for(
            conflict.local_name.is_some(),
            conflict.local_count,
            source,
            locale,
        );
        let samples = sample_source_titles(conflict);
        let mut row = div()
            .p(px(12.))
            .rounded(px(8.))
            .border_1()
            .border_color(palette.card_border)
            .when(model.pending, |d| d.opacity(0.65))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name.to_owned()),
                    )
                    .child(
                        div()
                            .px(px(7.))
                            .py(px(2.))
                            .rounded(px(5.))
                            .bg(palette.subtle_bg)
                            .text_size(px(11.))
                            .text_color(palette.fg_muted)
                            .child(delta_summary),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(palette.fg_muted)
                    .child(format!(
                        "{} · {}",
                        local,
                        source
                            .map(|count| {
                                if locale.is_en() {
                                    format!(
                                        "Original {count} {}",
                                        if count == 1 { "track" } else { "tracks" }
                                    )
                                } else {
                                    format!("原版 {count} 首")
                                }
                            })
                            .unwrap_or_else(|| l(locale, "原版已删除", "Deleted in original").into())
                    )),
            )
            .when(!samples.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(palette.fg_muted)
                        .child(if locale.is_en() {
                            format!("Original track preview: {}", samples.join(" / "))
                        } else {
                            format!("原版曲目预览：{}", samples.join(" / "))
                        }),
                )
            })
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(palette.warning)
                    .child(conflict.reason.clone()),
            );
        let mut buttons = div().flex().justify_end().gap(px(8.));
        for (label, use_source) in [
            (l(locale, "保留 GPUI", "Keep GPUI"), false),
            (
                if source.is_some() {
                    l(locale, "使用原版内容", "Use Original")
                } else {
                    l(locale, "按原版删除", "Delete as Original")
                },
                true,
            ),
        ] {
            let dispatch = actions.clone();
            let token = conflict.clone();
            let btn_id = format!(
                "migration-{}-{index}",
                if use_source { "source" } else { "local" }
            );
            let audit_id = btn_id.clone();
            buttons = buttons.child(
                div()
                    .on_children_prepainted(move |bounds, _, cx| {
                        twilight_ui::audit::record(audit_id.clone(), bounds, cx);
                    })
                    .child(
                        BohrButton::new(btn_id, label)
                            .disabled(model.pending)
                            .on_click(move |_, _, _| {
                                dispatch.dispatch(&DialogsAction::ResolvePlaylistMigration {
                                    conflict: token.clone(),
                                    use_source,
                                })
                            }),
                    ),
            );
        }
        row = row.child(buttons);
        body = body.child(row);
    }
    if !model.error.is_empty() {
        body = body.child(
            div()
                .text_size(px(13.))
                .text_color(palette.danger)
                .child(model.error.clone()),
        );
    }
    if !model.replacements.is_empty() {
        body = body.child(div().text_size(px(13.)).child(l(
            locale,
            "最近替换的恢复记录",
            "Recent replacement restore history",
        )));
        for replacement in &model.replacements {
            let actions = actions.clone();
            let id = replacement.id;
            let btn_id = format!("migration-restore-{id}");
            let audit_id = btn_id.clone();
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .when(model.pending, |d| d.opacity(0.65))
                    .child(div().flex_1().child(replacement.name.clone()))
                    .child(
                        div()
                            .on_children_prepainted(move |bounds, _, cx| {
                                twilight_ui::audit::record(audit_id.clone(), bounds, cx);
                            })
                            .child(
                                BohrButton::new(
                                    btn_id,
                                    if replacement.can_restore {
                                        l(locale, "恢复替换前版本", "Restore Previous Version")
                                    } else {
                                        l(locale, "此后已有修改", "Modified Since")
                                    },
                                )
                                .disabled(model.pending || !replacement.can_restore)
                                .on_click(move |_, _, _| {
                                    actions
                                        .dispatch(&DialogsAction::RestorePlaylistMigration(id))
                                }),
                            ),
                    ),
            );
        }
    }
    let close = actions.clone();
    let retry = actions.clone();
    let dismiss = actions.clone();
    ModalDialogShell::new("playlist-migration-dialog")
        .title(l(locale, "原版歌单迁移", "Original Playlist Migration"))
        .width(px(600.))
        .on_dismiss(move |_, _| dismiss.dispatch(&DialogsAction::DismissModal))
        .child(
            div()
                .w_full()
                .on_children_prepainted(|bounds, _, cx| {
                    twilight_ui::audit::record("playlist-migration-dialog".into(), bounds, cx);
                })
                .child(body),
        )
        .footer(
            div()
                .flex()
                .justify_end()
                .gap(px(8.))
                .child(
                    div()
                        .on_children_prepainted(|bounds, _, cx| {
                            twilight_ui::audit::record("migration-retry".into(), bounds, cx);
                        })
                        .child(
                            BohrButton::new(
                                "migration-retry",
                                if model.pending {
                                    l(locale, "正在处理…", "Processing…")
                                } else {
                                    l(locale, "重新读取原版", "Reload Original")
                                },
                            )
                            .disabled(model.pending)
                            .variant(BohrButtonVariant::Primary)
                            .on_click(move |_, _, _| {
                                retry.dispatch(&DialogsAction::RetryPlaylistMigration)
                            }),
                        ),
                )
                .child(
                    div()
                        .on_children_prepainted(|bounds, _, cx| {
                            twilight_ui::audit::record("dlg-cancel".into(), bounds, cx);
                        })
                        .child(
                            BohrButton::new("dlg-cancel", l(locale, "关闭", "Close"))
                                .disabled(model.pending)
                                .on_click(move |_, _, _| {
                                    close.dispatch(&DialogsAction::DismissModal)
                                }),
                        ),
                ),
        )
        .into_any_element()
}
