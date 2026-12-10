//! Import Local Music & Folder Management modal (F5 live scan status & exclusions).

use super::*;
use gpui::{Animation, AnimationExt, Hsla};
use std::collections::VecDeque;
use twilight_ui::{ActiveThemeState, hsla_from_rgb_u8};

/// Single removed/excluded library path displayed in the ImportDialog exclusions drawer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImportExclusionItem {
    pub path: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub created_at: i64,
}

impl ImportExclusionItem {
    /// Returns `label` if non-empty, otherwise derives the file/folder basename from `path`.
    pub fn display_label(&self) -> String {
        if !self.label.trim().is_empty() {
            return self.label.trim().to_string();
        }
        let trimmed = self.path.trim().trim_end_matches(['/', '\\']);
        trimmed
            .rsplit(['/', '\\'])
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(trimmed)
            .to_string()
    }
}

/// Live-action bridge commands queued in FIFO order on [`ImportDialogModel::pending_commands`]
/// and executed by `confirm_curation_modal` without dismissing the dialog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ImportDialogCommand {
    PickFolder,
    RemoveFolder(String),
    PauseScan,
    ResumeScan,
    CancelScan,
    ToggleAutoEnrich(bool),
    RefreshExclusions,
    RestoreExclusion(String),
    RestoreAllExclusions,
    ClearExclusions,
}

/// Extensible M1b view model for `DialogKind::Import` (live scan counts, folder watch, exclusions).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImportDialogModel {
    pub scanning: bool,
    #[serde(default)]
    pub has_job: bool,
    #[serde(default)]
    pub can_continue: bool,
    pub auto_enrich: bool,
    #[serde(default)]
    pub choosing_folder: bool,
    #[serde(default)]
    pub metadata_pending: bool,
    #[serde(default)]
    pub available_sources: Vec<(String, String)>,
    #[serde(default)]
    pub metadata_read_failed: bool,
    #[serde(default)]
    pub metadata_refreshing: bool,
    #[serde(default)]
    pub opening_serial: u64,
    #[serde(default)]
    pub form_error: Option<String>,
    pub exclusion_count: usize,
    pub status_notice: Option<String>,
    #[serde(default)]
    pub selected_folders: Vec<String>,
    #[serde(default)]
    pub folder_selection_initialized: bool,
    #[serde(default)]
    pub scan_state: String,
    #[serde(default)]
    pub scan_phase: String,
    #[serde(default)]
    pub checked_files: usize,
    #[serde(default)]
    pub parsed_files: usize,
    #[serde(default)]
    pub indexed_tracks: usize,
    #[serde(default)]
    pub failed_files: usize,
    #[serde(default)]
    pub progress_percent: u8,
    #[serde(default)]
    pub current_path: String,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub exclusions_open: bool,
    #[serde(default)]
    pub exclusions: Vec<ImportExclusionItem>,
    #[serde(default)]
    pub pending_commands: VecDeque<ImportDialogCommand>,
}

impl ImportDialogModel {
    /// Resolves selected folders; when uninitialized and `selected_folders` is empty,
    /// treats all configured `import_folders` as selected.
    pub fn effective_selected_folders(&self, import_folders: &[String]) -> Vec<String> {
        if import_folders.is_empty() {
            return Vec::new();
        }
        if !self.folder_selection_initialized && self.selected_folders.is_empty() {
            return import_folders.to_vec();
        }
        import_folders
            .iter()
            .filter(|folder| self.selected_folders.contains(folder))
            .cloned()
            .collect()
    }

    pub fn is_folder_selected(&self, folder: &str, import_folders: &[String]) -> bool {
        if !self.folder_selection_initialized && self.selected_folders.is_empty() {
            return import_folders.iter().any(|f| f == folder);
        }
        self.selected_folders.iter().any(|f| f == folder)
    }

    pub fn toggle_folder_selection(&mut self, folder: &str, import_folders: &[String]) {
        if !self.folder_selection_initialized && self.selected_folders.is_empty() {
            self.selected_folders = import_folders.to_vec();
        }
        self.folder_selection_initialized = true;
        if let Some(pos) = self.selected_folders.iter().position(|f| f == folder) {
            self.selected_folders.remove(pos);
        } else {
            self.selected_folders.push(folder.to_string());
        }
    }

    pub fn phase_label(&self) -> &'static str {
        self.phase_label_for(UiLocale::ZhCn)
    }

    pub fn phase_label_for(&self, locale: UiLocale) -> &'static str {
        match self.scan_state.trim().to_ascii_lowercase().as_str() {
            "running" | "scanning" | "queued" => {
                l(locale, "正在扫描文件夹", "Scanning folders")
            }
            "paused" => l(locale, "扫描已暂停", "Scan paused"),
            "cancelling" => l(locale, "正在取消扫描", "Cancelling scan"),
            "completed" => l(
                locale,
                "扫描已完成，曲库已更新",
                "Scan complete, library updated",
            ),
            "cancelled" => l(locale, "扫描已取消", "Scan cancelled"),
            "failed" => l(locale, "扫描失败", "Scan failed"),
            _ if self.scanning => l(locale, "正在扫描文件夹", "Scanning folders"),
            _ => l(locale, "等待扫描", "Waiting to scan"),
        }
    }

    pub fn is_active_scan(&self) -> bool {
        self.scanning
            || matches!(
                self.scan_state.trim().to_ascii_lowercase().as_str(),
                "running" | "scanning" | "queued" | "paused" | "cancelling"
            )
    }

    pub fn is_paused(&self) -> bool {
        self.scan_state.trim().eq_ignore_ascii_case("paused")
    }

    pub fn is_cancelling(&self) -> bool {
        self.scan_state.trim().eq_ignore_ascii_case("cancelling")
    }

    pub fn display_exclusion_count(&self) -> usize {
        self.exclusion_count.max(self.exclusions.len())
    }

    pub fn push_pending_command(&mut self, cmd: ImportDialogCommand) {
        self.pending_commands.push_back(cmd);
    }

    pub fn pop_pending_command(&mut self) -> Option<ImportDialogCommand> {
        self.pending_commands.pop_front()
    }

    pub fn has_pending_commands(&self) -> bool {
        !self.pending_commands.is_empty()
    }

    pub fn take_pending_command(&mut self) -> Option<ImportDialogCommand> {
        self.pop_pending_command()
    }
}

struct FolderPathTip(String);
impl gpui::Render for FolderPathTip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = &cx.global::<ActiveThemeState>().palette;
        div()
            .max_w(px(510.))
            .px(px(10.))
            .py(px(6.))
            .rounded(px(6.))
            .bg(p.card_bg)
            .text_color(p.fg)
            .text_size(px(12.))
            .child(self.0.clone())
    }
}
fn audited(id: impl Into<String>, child: impl IntoElement) -> gpui::Div {
    let key = id.into();
    div()
        .flex()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(key.clone(), bounds, cx);
        })
        .child(child)
}

fn audited_full(id: impl Into<String>, child: impl IntoElement) -> gpui::Div {
    let key = id.into();
    div()
        .w_full()
        .flex()
        .flex_col()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(key.clone(), bounds, cx);
        })
        .child(child)
}

fn dispatch_command(
    weak: &gpui::WeakEntity<DialogsHostView>,
    actions: &DialogsActions,
    cmd: ImportDialogCommand,
    curation_action: Option<track_info::CurationDialogAction>,
    cx: &mut gpui::App,
) {
    let _ = weak.update(cx, |host, cx| {
        host.model.import_dialog.push_pending_command(cmd);
        cx.notify();
    });
    if let Some(ca) = curation_action {
        actions.dispatch(&DialogsAction::M1Curation(ca));
    }
    actions.dispatch(&DialogsAction::ConfirmModal(DialogKind::Import));
}

pub(super) fn render_modal(
    host: &DialogsHostView,
    window: &mut Window,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let choosing = host.model.import_dialog.choosing_folder;
    let scanning = host.model.import_dialog.scanning || choosing;
    let selected = host
        .model
        .import_dialog
        .effective_selected_folders(&host.model.import_folders);
    let can_confirm = !scanning && !selected.is_empty();

    let act_dismiss = host.actions.clone();
    let act_add = host.actions.clone();
    let act_confirm = host.actions.clone();
    let weak_add = cx.entity().downgrade();

    let palette = ActiveThemeState::try_global(cx).map(|t| t.palette.clone());
    let dark =
        ActiveThemeState::try_global(cx).is_none_or(|t| t.tone == twilight_theme::ThemeTone::Dark);
    let fg = palette.as_ref().map(|p| p.fg).unwrap_or_else(Hsla::white);
    let muted = palette
        .as_ref()
        .map(|p| p.fg_muted)
        .unwrap_or(fg.opacity(0.65));
    let bg = palette
        .as_ref()
        .map(|p| p.card_bg)
        .unwrap_or(rgb(0x101621).into());
    let border = palette
        .as_ref()
        .map(|p| p.card_border)
        .unwrap_or(fg.opacity(0.18));
    let bg = if dark { rgb(0x0d1320).into() } else { bg };
    let border = if dark {
        hsla_from_rgb_u8(148, 163, 184, 0.16)
    } else {
        border
    };
    let focus = window
        .use_keyed_state("local-import-focus", cx, |w, app| {
            let f = app.focus_handle();
            f.focus(w, app);
            f
        })
        .read(cx)
        .clone();
    let first = window
        .use_keyed_state("import-tab-first", cx, |_, app| app.focus_handle())
        .read(cx)
        .clone();
    let last = window
        .use_keyed_state("import-tab-last", cx, |_, app| app.focus_handle())
        .read(cx)
        .clone();
    let scope = focus.clone();
    if !choosing && !focus.contains_focused(window, cx) {
        focus.focus(window, cx);
    }
    let close = act_dismiss.clone();
    let backdrop = act_dismiss.clone();
    let header = div()
        .w_full()
        .h(px(49.))
        .flex_shrink_0()
        .px(px(20.))
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg)
                .child(l(locale, "导入本地音乐", "Import Local Music")),
        )
        .child(audited(
            "import-close",
            div()
                .id("import-close")
                .role(gpui::Role::Button)
                .aria_label(l(locale, "关闭导入窗口", "Close import dialog"))
                .track_focus(&first)
                .tab_stop(!choosing)
                .size(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(21.))
                .text_color(muted)
                .when(!choosing, |d| {
                    d.cursor_pointer()
                        .on_click(move |_, _, _| close.dispatch(&DialogsAction::DismissModal))
                })
                .child("×"),
        ));
    let footer = div()
        .w_full()
        .flex_shrink_0()
        .px(px(20.))
        .py(px(16.))
        .flex()
        .items_center()
        .justify_end()
        .gap(px(12.))
        .child(
            BohrButton::new(
                "import-add-folder",
                l(locale, "添加文件夹", "Add Folder"),
            )
            .disabled(scanning)
            .when(!scanning && !can_confirm, |b| b.track_focus(last.clone()))
            .size(BohrButtonSize::Lg)
            .variant(BohrButtonVariant::Secondary)
            .on_click(move |_, _, cx| {
                dispatch_command(
                    &weak_add,
                    &act_add,
                    ImportDialogCommand::PickFolder,
                    Some(track_info::CurationDialogAction::PickImportFolder),
                    cx,
                )
            }),
        )
        .child(
            BohrButton::new(
                "dlg-confirm",
                l(
                    locale,
                    "检查并导入所选文件夹",
                    "Check & Import Selected Folders",
                ),
            )
            .disabled(!can_confirm)
            .when(can_confirm, |b| b.track_focus(last.clone()))
            .size(BohrButtonSize::Lg)
            .variant(BohrButtonVariant::Primary)
            .on_click(move |_, _, _| {
                act_confirm.dispatch(&DialogsAction::ConfirmModal(DialogKind::Import))
            }),
        );
    let panel = div()
        .id("import-dialog")
        .role(gpui::Role::Dialog)
        .aria_label(l(locale, "导入本地音乐", "Import Local Music"))
        .w(px(
            (window.viewport_size().width.as_f32() - 48.).clamp(240., 520.)
        ))
        .max_h(px((window.viewport_size().height.as_f32() - 48.).max(180.)))
        .bg(bg)
        .border_1()
        .border_color(border)
        .rounded(px(8.))
        .overflow_hidden()
        .shadow_xl()
        .flex()
        .flex_col()
        .occlude()
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(header)
        .child(render(host, window, cx, &last))
        .child(footer);
    div()
        .id("local-import-overlay")
        .absolute()
        .inset_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(hsla_from_rgb_u8(6, 10, 21, 0.66))
        .track_focus(&focus)
        .when(!choosing, |d| {
            d.on_click(move |_, _, _| backdrop.dispatch(&DialogsAction::DismissModal))
                .on_key_down(move |e: &gpui::KeyDownEvent, w, cx| {
                    if e.keystroke.key == "tab" {
                        if e.keystroke.modifiers.shift {
                            if scope.is_focused(w) || first.is_focused(w) {
                                last.focus(w, cx)
                            } else {
                                w.focus_prev(cx)
                            }
                        } else if scope.is_focused(w) || last.is_focused(w) {
                            first.focus(w, cx)
                        } else {
                            w.focus_next(cx)
                        }
                        if !scope.contains_focused(w, cx) {
                            first.focus(w, cx)
                        }
                        w.prevent_default();
                        cx.stop_propagation();
                    } else if e.keystroke.key == "escape" {
                        act_dismiss.dispatch(&DialogsAction::DismissModal);
                        cx.stop_propagation()
                    }
                })
        })
        .child(audited("import-panel", panel))
        .into_any_element()
}

fn render(
    host: &DialogsHostView,
    _window: &mut Window,
    cx: &mut Context<DialogsHostView>,
    last: &gpui::FocusHandle,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let theme = ActiveThemeState::try_global(cx);
    let fg = theme.map(|t| t.palette.fg).unwrap_or_else(Hsla::white);
    let muted = theme
        .map(|t| t.palette.fg_muted)
        .unwrap_or_else(|| rgb(0x94a3b8).into());
    let primary = theme
        .map(|t| t.palette.primary)
        .unwrap_or_else(|| rgb(0x3b6df6).into());
    let danger = theme
        .map(|t| t.palette.danger)
        .unwrap_or_else(|| rgb(0xef4444).into());
    let card_border = theme
        .map(|t| t.palette.card_border)
        .unwrap_or_else(|| rgba(0xffffff18).into());
    let subtle_bg = theme
        .map(|t| t.palette.subtle_bg)
        .unwrap_or_else(|| rgba(0xffffff0a).into());
    let hover_bg = theme
        .map(|t| t.palette.hover_bg)
        .unwrap_or_else(|| rgba(0xffffff14).into());

    let dark = theme.is_none_or(|t| t.tone == twilight_theme::ThemeTone::Dark);
    let card_border = if dark {
        hsla_from_rgb_u8(148, 163, 184, 0.16)
    } else {
        card_border
    };
    let panel_fg = if dark {
        hsla_from_rgb_u8(248, 250, 252, 0.92)
    } else {
        fg
    };
    let progress_bg = hsla_from_rgb_u8(124, 77, 255, 0.10);
    let model = &host.model.import_dialog;
    let folders = &host.model.import_folders;
    let scanning = model.scanning || model.choosing_folder;

    // 1. Folder list section
    let mut folder_rows = div()
        .id("import-folder-list")
        .max_h(px(200.))
        .flex_shrink_0()
        .flex()
        .flex_col()
        .rounded(px(14.))
        .border_1()
        .border_color(card_border)
        .overflow_y_scroll();
    if folders.is_empty() {
        folder_rows = folder_rows.child(
            div()
                .h(px(86.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(12.0))
                .bg(subtle_bg)
                .border_1()
                .border_color(card_border)
                .text_size(px(12.0))
                .text_color(muted)
                .child(l(
                    locale,
                    "暂无文件夹，请点击下方按钮添加",
                    "No folders yet. Click below to add one.",
                )),
        );
    } else {
        for (idx, folder) in folders.iter().enumerate() {
            let is_checked = model.is_folder_selected(folder, folders);
            let check_id = format!("import-folder-check-{idx}");
            let remove_id = format!("import-folder-remove-{idx}");
            let weak_check = cx.entity().downgrade();
            let act_check = host.actions.clone();
            let folder_for_check = folder.clone();

            let weak_rm = cx.entity().downgrade();
            let act_rm = host.actions.clone();
            let folder_for_rm = folder.clone();

            let weak_label = weak_check.clone();
            let label_path = folder.clone();
            let hover_path = folder.clone();
            let checkbox = audited(
                check_id.clone(),
                div()
                    .id(SharedString::from(check_id))
                    .role(gpui::Role::CheckBox)
                    .aria_label(if locale.is_en() {
                        format!("Scan folder {folder}")
                    } else {
                        format!("扫描文件夹 {folder}")
                    })
                    .focusable()
                    .tab_stop(!scanning)
                    .aria_toggled(is_checked.into())
                    .size(px(15.0))
                    .rounded(px(3.0))
                    .border_1()
                    .border_color(if is_checked { primary } else { card_border })
                    .bg(if is_checked { primary } else { subtle_bg })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(10.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(0xffffff))
                    .when(!scanning, |d| {
                        d.cursor_pointer().on_click(move |_ev, _w, cx| {
                            let _ = weak_check.update(cx, |host, cx| {
                                let all = host.model.import_folders.clone();
                                host.model
                                    .import_dialog
                                    .toggle_folder_selection(&folder_for_check, &all);
                                cx.notify();
                            });
                            act_check.dispatch(&DialogsAction::M1Curation(
                                track_info::CurationDialogAction::ToggleFolderWatch(
                                    folder_for_check.clone(),
                                ),
                            ));
                        })
                    })
                    .when(scanning, |d| d.opacity(0.5))
                    .child(if is_checked { "✓" } else { "" }),
            );

            let remove_btn = audited(
                remove_id.clone(),
                div()
                    .id(SharedString::from(remove_id))
                    .role(gpui::Role::Button)
                    .aria_label(if locale.is_en() {
                        format!("Remove folder {folder}")
                    } else {
                        format!("移除文件夹 {folder}")
                    })
                    .focusable()
                    .tab_stop(!scanning)
                    .size(px(24.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(13.0))
                    .text_color(muted)
                    .when(!scanning, |d| {
                        d.cursor_pointer()
                            .hover(move |s| s.bg(hover_bg).text_color(danger))
                            .on_click(move |_ev, _w, cx| {
                                dispatch_command(
                                    &weak_rm,
                                    &act_rm,
                                    ImportDialogCommand::RemoveFolder(folder_for_rm.clone()),
                                    Some(track_info::CurationDialogAction::RemoveImportFolder(
                                        folder_for_rm.clone(),
                                    )),
                                    cx,
                                );
                            })
                    })
                    .when(scanning, |d| d.opacity(0.4))
                    .child("×"),
            );

            folder_rows = folder_rows.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .px(px(12.0))
                    .py(px(7.0))
                    .h(px(48.))
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(card_border)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                ThemeIcon::new(ThemeIconSlot::LibraryFolder)
                                    .size(px(15.0))
                                    .color(muted),
                            )
                            .child(
                                div()
                                    .id(("import-select-label", idx))
                                    .tooltip(move |_, cx| {
                                        cx.new(|_| FolderPathTip(hover_path.clone())).into()
                                    })
                                    .when(!scanning, |d| {
                                        d.cursor_pointer().on_click(move |_, _, cx| {
                                            let _ = weak_label.update(cx, |h, cx| {
                                                let folders = h.model.import_folders.clone();
                                                h.model
                                                    .import_dialog
                                                    .toggle_folder_selection(&label_path, &folders);
                                                cx.notify()
                                            });
                                        })
                                    })
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.5))
                                    .text_color(fg)
                                    .text_ellipsis()
                                    .child(folder.clone()),
                            ),
                    )
                    .child(checkbox)
                    .child(remove_btn),
            );
        }
    }

    // 2. Metadata enrichment consent block
    let auto_enrich = model.auto_enrich;
    let enrich_enabled = !scanning
        && !model.metadata_pending
        && !model.metadata_refreshing
        && !model.available_sources.is_empty();
    let weak_enrich = cx.entity().downgrade();
    let act_enrich = host.actions.clone();
    let enrich_toggle = audited(
        "import-auto-enrich",
        div()
            .id("import-auto-enrich")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .role(gpui::Role::CheckBox)
            .aria_label(l(
                locale,
                "自动补全头像、简介和专辑资料",
                "Auto-enrich avatars, bios, and album info",
            ))
            .focusable()
            .tab_stop(enrich_enabled)
            .aria_toggled(auto_enrich.into())
            .when(enrich_enabled, |d| {
                d.cursor_pointer().on_click(move |_ev, _w, cx| {
                    let next = !auto_enrich;
                    let _ = weak_enrich.update(cx, |host, cx| {
                        host.model.import_dialog.auto_enrich = next;
                        host.model
                            .import_dialog
                            .push_pending_command(ImportDialogCommand::ToggleAutoEnrich(next));
                        cx.notify();
                    });
                    act_enrich.dispatch(&DialogsAction::M1Curation(
                        track_info::CurationDialogAction::ToggleMetadataAutoEnrich(next),
                    ));
                    act_enrich.dispatch(&DialogsAction::ConfirmModal(DialogKind::Import));
                })
            })
            .when(!enrich_enabled, |d| d.opacity(0.55))
            .child(
                div()
                    .size(px(16.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(if auto_enrich { primary } else { card_border })
                    .bg(if auto_enrich { primary } else { subtle_bg })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(10.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(0xffffff))
                    .child(if auto_enrich { "✓" } else { "" }),
            )
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(fg)
                    .child(l(
                        locale,
                        "自动补全头像、简介和专辑资料",
                        "Auto-enrich avatars, bios, and album info",
                    )),
            ),
    );

    let metadata_note = div()
        .flex()
        .flex_col()
        .gap(px(8.0)).my(px(5.))
        .child(enrich_toggle)
        .child(
            div()
                .text_size(px(13.))
                .text_color(panel_fg)
                .child(if model.available_sources.is_empty() {
                    if model.metadata_refreshing {
                        l(
                            locale,
                            "正在读取可用资料源…",
                            "Loading available metadata sources…",
                        )
                        .to_string()
                    } else if model.metadata_read_failed {
                        l(
                            locale,
                            "暂时无法读取资料源；仍可导入本地文件，稍后在音乐库资料中补全。",
                            "Unable to read metadata sources right now; you can still import local files and enrich them later in Library Info.",
                        )
                        .to_string()
                    } else {
                        l(
                            locale,
                            "当前没有可用的在线资料源。文件标签、内嵌封面与本地播放不受影响。",
                            "No online metadata sources currently available. File tags, embedded covers, and local playback are unaffected.",
                        )
                        .to_string()
                    }
                } else {
                    let sep = if locale.is_en() { ", " } else { "、" };
                    let sources = model
                        .available_sources
                        .iter()
                        .map(|(_, n)| n.as_str())
                        .collect::<Vec<_>>()
                        .join(sep);
                    if locale.is_en() {
                        format!(
                            "Available sources: {sources}. Matches file identity first, then searches if missing."
                        )
                    } else {
                        format!(
                            "可用来源：{sources}。优先核对文件自带身份，缺失时再搜索。"
                        )
                    }
                }),
        )
        .child(
            div()
                .text_size(px(13.))
                .text_color(panel_fg)
                .child(l(
                    locale,
                    "开启后仅发送名称、身份 ID、曲序和时长，不上传音频或文件路径。资料在后台保存，不必等候即可播放。",
                    "When enabled, only names, identity IDs, track numbers, and durations are sent—never audio or file paths. Data saves in the background so you can play immediately.",
                )),
        );

    // 3. Live Scan Status Card (zero hardcoded mock numbers)

    let active_scan = model.is_active_scan();
    let paused = model.is_paused() || model.can_continue && !active_scan;
    let cancelling = model.is_cancelling();

    let mut scan_card = div()
        .id("import-scan-status")
        .w_full()
        .flex()
        .flex_col()
        .gap(px(13.))
        .p(px(12.))
        .rounded(px(12.0))
        .bg(progress_bg)
        .border_1()
        .border_color(primary.opacity(0.24))
        .child(
            div()
                .text_size(px(14.))
                .text_color(fg)
                .child(match model.scan_state.as_str() {
                    "running" => match model.scan_phase.as_str() {
                        "parsing" => l(locale, "正在读取音频元数据", "Reading audio metadata"),
                        "writing" => l(locale, "正在提交扫描结果", "Committing scan results"),
                        "reconciling" => l(locale, "正在完成检查", "Finalizing check"),
                        _ => l(locale, "正在检查文件变化", "Checking file changes"),
                    },
                    "completed" => l(locale, "检查已完成，曲库已更新", "Check complete, library updated"),
                    "paused" => l(
                        locale,
                        "扫描已暂停，已入库曲目可继续浏览和播放",
                        "Scan paused; indexed tracks remain browsable and playable",
                    ),
                    "cancelled" => l(
                        locale,
                        "扫描已取消，已入库曲目保留；可继续扫描",
                        "Scan cancelled; indexed tracks kept and scan can resume",
                    ),
                    _ => model.phase_label_for(locale),
                }),
        )
        .when(active_scan, |d| {
            let sweep = div()
                .h_full()
                .w(gpui::relative(0.22))
                .rounded(px(5.))
                .bg(primary)
                .with_animation(
                    "import-indeterminate",
                    Animation::new(std::time::Duration::from_millis(1800))
                        .repeat()
                        .with_max_fps(24.),
                    |e, t| {
                        let offset = 0.78 * (1.0 - (2. * t - 1.).abs());
                        e.relative().left(gpui::relative(offset))
                    },
                );
            d.child(
                div()
                    .h(px(6.))
                    .w_full()
                    .overflow_hidden()
                    .rounded(px(5.))
                    .bg(card_border)
                    .child(sweep),
            )
        })
        .child(
            div()
                .flex()
                .flex_row()
                .my(px(7.))
                .gap(px(12.))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .text_color(panel_fg)
                                        .child(l(locale, "检查文件", "Checked Files")),
                                )
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(fg)
                                        .child(if locale.is_en() {
                                            format!("{}", model.checked_files)
                                        } else {
                                            format!("{} 个", model.checked_files)
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .text_color(panel_fg)
                                        .child(l(locale, "已入库曲目", "Indexed Tracks")),
                                )
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(fg)
                                        .child(if locale.is_en() {
                                            format!("{}", model.indexed_tracks)
                                        } else {
                                            format!("{} 首", model.indexed_tracks)
                                        }),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .text_color(panel_fg)
                                        .child(l(locale, "解析元数据", "Parsed Metadata")),
                                )
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(fg)
                                        .child(if locale.is_en() {
                                            format!("{} files", model.parsed_files)
                                        } else {
                                            format!("{} 个文件", model.parsed_files)
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .text_color(panel_fg)
                                        .child(l(locale, "失败文件", "Failed Files")),
                                )
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(if model.failed_files > 0 {
                                            danger
                                        } else {
                                            fg
                                        })
                                        .child(if locale.is_en() {
                                            format!("{}", model.failed_files)
                                        } else {
                                            format!("{} 个", model.failed_files)
                                        }),
                                ),
                        ),
                ),
        );

    if !model.current_path.trim().is_empty() {
        scan_card = scan_card.child(
            div()
                .w_full()
                .min_w_0()
                .text_size(px(11.0))
                .text_color(muted)
                .text_ellipsis()
                .child(if locale.is_en() {
                    format!("Current path: {}", model.current_path)
                } else {
                    format!("当前路径：{}", model.current_path)
                }),
        );
    }

    if let Some(err) = model.error.as_deref().filter(|s| !s.trim().is_empty()) {
        scan_card = scan_card.child(
            div()
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(8.0))
                .bg(danger.opacity(0.14))
                .border_1()
                .border_color(danger.opacity(0.32))
                .text_size(px(11.5))
                .text_color(danger)
                .child(err.to_string()),
        );
    }

    if let Some(notice) = model
        .status_notice
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        scan_card = scan_card.child(
            div()
                .text_size(px(11.5))
                .text_color(muted)
                .child(notice.to_string()),
        );
    }

    scan_card = scan_card.child(
        div()
            .text_size(px(13.))
            .text_color(panel_fg)
            .child(l(
                locale,
                "已入库曲目为整个曲库的当前总数。可关闭窗口，扫描会在后台继续。",
                "Indexed tracks shows the total across your entire library. You can close this window and scanning will continue in the background.",
            )),
    );
    if active_scan || model.can_continue {
        let weak_toggle = cx.entity().downgrade();
        let act_toggle = host.actions.clone();
        let weak_cancel = cx.entity().downgrade();
        let act_cancel = host.actions.clone();
        let toggle_btn = if paused {
            BohrButton::new("import-scan-resume", l(locale, "继续扫描", "Resume Scan"))
                .size(BohrButtonSize::Sm)
                .variant(BohrButtonVariant::Primary)
                .disabled(cancelling)
                .on_click(move |_ev, _w, cx| {
                    dispatch_command(
                        &weak_toggle,
                        &act_toggle,
                        ImportDialogCommand::ResumeScan,
                        None,
                        cx,
                    );
                })
        } else {
            BohrButton::new("import-scan-pause", l(locale, "暂停", "Pause"))
                .size(BohrButtonSize::Sm)
                .variant(BohrButtonVariant::Secondary)
                .disabled(cancelling)
                .on_click(move |_ev, _w, cx| {
                    dispatch_command(
                        &weak_toggle,
                        &act_toggle,
                        ImportDialogCommand::PauseScan,
                        None,
                        cx,
                    );
                })
        };

        let cancel_btn = BohrButton::new("import-scan-cancel", l(locale, "取消扫描", "Cancel Scan"))
            .track_focus(last.clone())
            .size(BohrButtonSize::Sm)
            .variant(BohrButtonVariant::Danger)
            .disabled(cancelling)
            .on_click(move |_ev, _w, cx| {
                dispatch_command(
                    &weak_cancel,
                    &act_cancel,
                    ImportDialogCommand::CancelScan,
                    None,
                    cx,
                );
            });

        scan_card = scan_card.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .pt(px(2.0))
                .child(toggle_btn)
                .when(active_scan, |d| d.child(cancel_btn)),
        );
    }

    let scan_panel = audited_full(
        "import-scan-status",
        if !model.has_job && !active_scan {
            div()
                .min_h(px(94.))
                .p(px(12.))
                .flex()
                .flex_col()
                .gap(px(12.))
                .rounded(px(14.))
                .bg(progress_bg)
                .text_size(px(14.))
                .text_color(panel_fg)
                .child(l(
                    locale,
                    "启动时仅核对 path、size 与 mtime；完整元数据重扫只由此处触发。",
                    "Startup checks only path, size, and mtime; full metadata rescans are triggered only from here.",
                ))
                .child(l(
                    locale,
                    "已入库曲目为整个曲库的当前总数。可关闭窗口，扫描会在后台继续。",
                    "Indexed tracks shows the total across your entire library. You can close this window and scanning will continue in the background.",
                ))
                .into_any_element()
        } else {
            scan_card.into_any_element()
        },
    );

    // 4. Exclusions drawer
    let excl_count = model.display_exclusion_count();
    let excl_open = model.exclusions_open;
    let weak_excl_toggle = cx.entity().downgrade();
    let act_excl_toggle = host.actions.clone();
    let excl_toggle = audited_full(
        "import-exclusions-toggle",
        div()
            .id("import-exclusions-toggle")
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px(px(12.0))
            .py(px(7.5))
            .rounded(px(10.0))
            .bg(subtle_bg)
            .border_1()
            .border_color(card_border)
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_click(move |_ev, _w, cx| {
                let next_open = !excl_open;
                let _ = weak_excl_toggle.update(cx, |host, cx| {
                    host.model.import_dialog.exclusions_open = next_open;
                    if next_open {
                        host.model
                            .import_dialog
                            .push_pending_command(ImportDialogCommand::RefreshExclusions);
                    }
                    cx.notify();
                });
                if next_open {
                    act_excl_toggle.dispatch(&DialogsAction::ConfirmModal(DialogKind::Import));
                }
            })
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(fg)
                    .child(if locale.is_en() {
                        format!("Removed from library ({excl_count} excluded)")
                    } else {
                        format!("已从音乐库移除 ({excl_count} 个排除项)")
                    }),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(muted)
                    .child(if excl_open {
                        l(locale, "收起 ▲", "Collapse ▲")
                    } else {
                        l(locale, "展开 ▼", "Expand ▼")
                    }),
            ),
    );

    let mut exclusions_section = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(excl_toggle);

    if excl_open {
        let mut drawer = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .p(px(10.0))
            .rounded(px(11.0))
            .bg(hsla_from_rgb_u8(15, 23, 42, 0.14))
            .border_1()
            .border_color(card_border);

        if model.exclusions.is_empty() {
            drawer = drawer.child(
                div()
                    .py(px(8.0))
                    .text_size(px(12.0))
                    .text_color(muted)
                    .child(l(locale, "暂无排除项", "No exclusions")),
            );
        } else {
            let mut rows = div()
                .id("import-exclusions-list")
                .flex()
                .flex_col()
                .gap(px(6.0))
                .max_h(px(150.0))
                .overflow_y_scroll();

            for (idx, item) in model.exclusions.iter().enumerate() {
                let row_id = format!("import-exclusion-row-{idx}");
                let restore_id = format!("import-exclusion-restore-{idx}");
                let path_clone = item.path.clone();
                let weak_restore = cx.entity().downgrade();
                let act_restore = host.actions.clone();

                let row_el = audited_full(
                    row_id.clone(),
                    div()
                        .id(SharedString::from(row_id))
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(8.0))
                        .bg(subtle_bg)
                        .border_1()
                        .border_color(card_border)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(fg)
                                        .text_ellipsis()
                                        .child(item.display_label()),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(muted)
                                        .text_ellipsis()
                                        .child(item.path.clone()),
                                ),
                        )
                        .child(
                            BohrButton::new(
                                SharedString::from(restore_id),
                                l(locale, "恢复", "Restore"),
                            )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Soft)
                            .disabled(scanning)
                            .on_click(move |_ev, _w, cx| {
                                dispatch_command(
                                    &weak_restore,
                                    &act_restore,
                                    ImportDialogCommand::RestoreExclusion(path_clone.clone()),
                                    Some(track_info::CurationDialogAction::RestoreExclusion(
                                        path_clone.clone(),
                                    )),
                                    cx,
                                );
                            }),
                        ),
                );
                rows = rows.child(row_el);
            }
            drawer = drawer.child(rows);
        }

        let has_exclusions = !model.exclusions.is_empty() || model.exclusion_count > 0;
        let weak_restore_all = cx.entity().downgrade();
        let act_restore_all = host.actions.clone();
        let weak_clear = cx.entity().downgrade();
        let act_clear = host.actions.clone();

        drawer = drawer.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .pt(px(2.0))
                .child(
                    BohrButton::new(
                        "import-exclusions-restore-all",
                        l(locale, "全部恢复", "Restore All"),
                    )
                    .size(BohrButtonSize::Sm)
                    .variant(BohrButtonVariant::Secondary)
                    .disabled(scanning || !has_exclusions)
                    .on_click(move |_ev, _w, cx| {
                        dispatch_command(
                            &weak_restore_all,
                            &act_restore_all,
                            ImportDialogCommand::RestoreAllExclusions,
                            None,
                            cx,
                        );
                    }),
                )
                .child(
                    BohrButton::new(
                        "import-exclusions-clear",
                        l(locale, "清除记录", "Clear Log"),
                    )
                    .size(BohrButtonSize::Sm)
                    .variant(BohrButtonVariant::Danger)
                    .disabled(scanning || !has_exclusions)
                    .on_click(move |_ev, _w, cx| {
                        dispatch_command(
                            &weak_clear,
                            &act_clear,
                            ImportDialogCommand::ClearExclusions,
                            Some(track_info::CurationDialogAction::ClearExclusions),
                            cx,
                        );
                    }),
                ),
        );

        exclusions_section = exclusions_section.child(drawer);
    }

    let handle = _window
        .use_keyed_state(
            ("import-body-scroll", model.opening_serial as usize),
            cx,
            |_, _| gpui::ScrollHandle::new(),
        )
        .read(cx)
        .clone();
    let overflow = handle.max_offset().y > px(0.);
    let content = div()
        .w_full()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(px(12.))
        .pl(px(20.))
        .pr(px(if overflow { 30. } else { 20. }))
        .pt(px(24.))
        .pb(px(20.))
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg)
                .child(l(locale, "已选文件夹", "Selected Folders")),
        )
        .child(folder_rows)
        .when(!model.metadata_pending, |d| d.child(metadata_note))
        .when_some(model.form_error.clone(), |d, msg| {
            d.child(div().text_size(px(13.)).text_color(danger).child(msg))
        })
        .child(div().mt(px(18.)).child(scan_panel))
        .when(model.display_exclusion_count() > 0, |d| {
            d.child(exclusions_section)
        });
    let viewport = div()
        .id("import-dialog-body")
        .w_full()
        .min_h_0()
        .max_h(px(
            (_window.viewport_size().height.as_f32() - 171.).max(100.)
        ))
        .overflow_y_scroll()
        .track_scroll(&handle)
        .child(content);
    div()
        .relative()
        .w_full()
        .min_h_0()
        .flex()
        .flex_col()
        .child(viewport)
        .when(overflow, |d| {
            d.child(
                div().absolute().top_0().bottom_0().right_0().child(
                    twilight_ui::OverlayScrollbar::from_scroll_handle("import-body-bar", &handle)
                        .near(true),
                ),
            )
        })
        .into_any_element()
}
