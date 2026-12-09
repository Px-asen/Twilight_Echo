//! Library Inbox (`LibraryInboxDialog`) & ReplayGain Loudness Analysis (`LibraryLoudnessDialog`)
//! modals with full Bohr theme styling, immediate local state mirroring via `cx.listener`,
//! and `DialogsAction::M1Maintenance` dispatch.

use super::*;
use crate::local_pages::maintenance::{
    IdentityInboxRowModel, MaintenanceDuplicateGroup, MaintenanceHealthRow, MaintenanceInboxRow,
    MaintenanceLoudnessRow, MaintenanceTool, format_file_size, format_finite_db,
    format_finite_lufs, health_category_label, health_state_label, identity_kind_label,
    inbox_kind_label, loudness_status_label,
};
use gpui::{Div, Hsla, relative};
use twilight_ui::{ActiveThemeState, hsla_from_rgb_u8};

fn default_inbox_section() -> String {
    "inbox".to_string()
}

fn default_all() -> String {
    "all".to_string()
}

fn default_pending() -> String {
    "pending".to_string()
}

fn default_track_mode() -> String {
    "track".to_string()
}

fn default_true() -> bool {
    true
}

/// Extensible M1c view model for `DialogKind::LibraryInbox` and `DialogKind::LibraryLoudness`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceDialogModel {
    #[serde(default)]
    pub files: super::inbox_files::Model,
    #[serde(default)]
    pub notice_section: Option<String>,
    #[serde(default)]
    pub error_section: Option<String>,
    // Existing M1a fields (preserved)
    #[serde(default)]
    pub inbox_pending_count: usize,
    #[serde(default)]
    pub loudness_running: bool,
    #[serde(default)]
    pub loudness_completed: usize,
    #[serde(default)]
    pub loudness_total: usize,
    #[serde(default)]
    pub status_notice: Option<String>,
    #[serde(default)]
    pub error: String,

    // LibraryInboxDialog multi-section & filter state
    #[serde(default = "default_inbox_section")]
    pub active_section: String,
    #[serde(default)]
    pub tools_open: bool,
    #[serde(default = "default_all")]
    pub inbox_kind_filter: String,
    #[serde(default = "default_pending")]
    pub inbox_status_filter: String,
    #[serde(default)]
    pub inbox_revision: i64,
    #[serde(default)]
    pub inbox_ignored_count: usize,
    #[serde(default)]
    pub inbox_done_count: usize,
    #[serde(default)]
    pub inbox_loading: bool,
    #[serde(default)]
    pub inbox_items: Vec<MaintenanceInboxRow>,

    // Embedded Health summary & findings
    #[serde(default)]
    pub health_issue_count: usize,
    #[serde(default)]
    pub health_missing_count: usize,
    #[serde(default)]
    pub health_tag_gap_count: usize,
    #[serde(default)]
    pub health_cover_gap_count: usize,
    #[serde(default)]
    pub health_loading: bool,
    #[serde(default)]
    pub health_findings: Vec<MaintenanceHealthRow>,

    // Embedded Files & Duplicates summary
    #[serde(default)]
    pub duplicate_group_count: usize,
    #[serde(default)]
    pub duplicate_loading: bool,
    #[serde(default)]
    pub duplicate_groups: Vec<MaintenanceDuplicateGroup>,

    // Embedded F9 Metadata / Identity Review Inbox
    #[serde(default = "default_all")]
    pub identity_inbox_kind: String,
    #[serde(default = "default_true")]
    pub identity_inbox_unresolved_only: bool,
    #[serde(default)]
    pub identity_inbox_total: usize,
    #[serde(default)]
    pub identity_inbox_loading: bool,
    #[serde(default)]
    pub identity_inbox_items: Vec<IdentityInboxRowModel>,

    // LibraryLoudnessDialog detailed state
    #[serde(default = "default_track_mode")]
    pub loudness_mode: String,
    #[serde(default)]
    pub loudness_write_tags: bool,
    #[serde(default)]
    pub loudness_measured: usize,
    #[serde(default)]
    pub loudness_cached: usize,
    #[serde(default)]
    pub loudness_skipped: usize,
    #[serde(default)]
    pub loudness_failed: usize,
    #[serde(default)]
    pub loudness_current_title: String,
    #[serde(default)]
    pub loudness_items: Vec<MaintenanceLoudnessRow>,
}

impl Default for MaintenanceDialogModel {
    fn default() -> Self {
        Self {
            files: Default::default(),
            notice_section: None,
            error_section: None,
            inbox_pending_count: 0,
            loudness_running: false,
            loudness_completed: 0,
            loudness_total: 0,
            status_notice: None,
            error: String::new(),
            active_section: default_inbox_section(),
            tools_open: false,
            inbox_kind_filter: default_all(),
            inbox_status_filter: default_pending(),
            inbox_revision: 0,
            inbox_ignored_count: 0,
            inbox_done_count: 0,
            inbox_loading: false,
            inbox_items: Vec::new(),
            health_issue_count: 0,
            health_missing_count: 0,
            health_tag_gap_count: 0,
            health_cover_gap_count: 0,
            health_loading: false,
            health_findings: Vec::new(),
            duplicate_group_count: 0,
            duplicate_loading: false,
            duplicate_groups: Vec::new(),
            identity_inbox_kind: default_all(),
            identity_inbox_unresolved_only: true,
            identity_inbox_total: 0,
            identity_inbox_loading: false,
            identity_inbox_items: Vec::new(),
            loudness_mode: default_track_mode(),
            loudness_write_tags: false,
            loudness_measured: 0,
            loudness_cached: 0,
            loudness_skipped: 0,
            loudness_failed: 0,
            loudness_current_title: String::new(),
            loudness_items: Vec::new(),
        }
    }
}

impl MaintenanceDialogModel {
    pub fn effective_section(&self) -> &str {
        match self.active_section.trim() {
            "health" => "health",
            "files" => "files",
            "metadata" => "metadata",
            "genres" => "genres",
            "versions" => "versions",
            _ => "inbox",
        }
    }

    pub fn effective_kind_filter(&self) -> &str {
        if self.inbox_kind_filter.trim().is_empty() {
            "all"
        } else {
            self.inbox_kind_filter.as_str()
        }
    }

    pub fn effective_status_filter(&self) -> &str {
        if self.inbox_status_filter.trim().is_empty() {
            "pending"
        } else {
            self.inbox_status_filter.as_str()
        }
    }

    pub fn effective_loudness_mode(&self) -> &str {
        if self.loudness_mode.eq_ignore_ascii_case("album") {
            "album"
        } else {
            "track"
        }
    }

    pub fn effective_identity_kind(&self) -> &str {
        if self.identity_inbox_kind.trim().is_empty() {
            "all"
        } else {
            self.identity_inbox_kind.as_str()
        }
    }

    pub fn filtered_inbox_items(&self) -> Vec<(usize, &MaintenanceInboxRow)> {
        let kind = self.effective_kind_filter();
        let status = self.effective_status_filter();
        self.inbox_items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                let kind_ok = kind == "all" || item.kind.eq_ignore_ascii_case(kind);
                let status_ok = item.status.eq_ignore_ascii_case(status)
                    || (status == "pending" && item.status.trim().is_empty());
                kind_ok && status_ok
            })
            .collect()
    }

    /// Mirrors a local inbox status decision immediately in the dialog model and recounts buckets.
    pub fn apply_local_inbox_decision(&mut self, issue_key: &str, new_status: &str) {
        if let Some(row) = self
            .inbox_items
            .iter_mut()
            .find(|r| r.issue_key == issue_key)
        {
            row.status = new_status.to_string();
        }
        self.recount_inbox_buckets();
    }

    /// Mirrors clearing ignored items back to pending locally.
    pub fn apply_local_clear_ignored(&mut self) {
        for row in &mut self.inbox_items {
            if row.status.eq_ignore_ascii_case("ignored") {
                row.status = "pending".to_string();
            }
        }
        self.recount_inbox_buckets();
    }

    fn recount_inbox_buckets(&mut self) {
        if self.inbox_items.is_empty() {
            return;
        }
        let mut pending = 0usize;
        let mut ignored = 0usize;
        let mut done = 0usize;
        for row in &self.inbox_items {
            match row.status.as_str() {
                "ignored" => ignored += 1,
                "done" => done += 1,
                _ => pending += 1,
            }
        }
        self.inbox_pending_count = pending;
        self.inbox_ignored_count = ignored;
        self.inbox_done_count = done;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum MaintenanceDialogAction {
    HealthIdentity(crate::album_rating::ReleaseIntent),
    HealthArchive(super::task_archive::Action),
    HealthTrack(String,i64),
    Files(super::inbox_files::Action),
    // Existing M1a variants (preserved)
    RefreshInbox,
    SetInboxDecision {
        issue_key: String,
        status: String,
    },
    ScanLoudness {
        write_tags: bool,
    },
    StopLoudnessScan,

    // Extended M1c variants
    SetInboxSection(String),
    SetInboxKindFilter(String),
    SetInboxStatusFilter(String),
    SetInboxDecisionWithFingerprint {
        issue_key: String,
        fingerprint: String,
        status: String,
    },
    ClearIgnoredInbox,
    ScanHealth,
    RepairHealthMissing,
    ScanDuplicates,
    ExcludeDuplicate {
        track_id: String,
        file_path: String,
    },
    RefreshIdentityInbox,
    SetIdentityInboxKind(String),
    ToggleIdentityInboxUnresolved,
    OpenIdentityEntity(String),
    OpenMaintenanceWorkspace(MaintenanceTool),
    SetLoudnessMode(String),
    ToggleLoudnessWriteTags,
    ClearLoudnessCache,
}

struct ModalPalette {
    fg: Hsla,
    muted: Hsla,
    primary: Hsla,
    primary_soft: Hsla,
    danger: Hsla,
    danger_soft: Hsla,
    card_bg: Hsla,
    card_border: Hsla,
    subtle_bg: Hsla,
}

impl ModalPalette {
    fn from_cx(cx: &gpui::App) -> Self {
        let theme = ActiveThemeState::try_global(cx);
        let primary = theme
            .map(|t| t.palette.primary)
            .unwrap_or_else(|| hsla_from_rgb_u8(59, 130, 246, 1.0));
        let danger = theme
            .map(|t| t.palette.danger)
            .unwrap_or_else(|| hsla_from_rgb_u8(239, 68, 68, 1.0));
        Self {
            fg: theme.map(|t| t.palette.fg).unwrap_or_else(Hsla::white),
            muted: theme
                .map(|t| t.palette.fg_muted)
                .unwrap_or_else(|| rgb(0x94a3b8).into()),
            primary,
            primary_soft: theme
                .map(|t| t.palette.primary_soft)
                .unwrap_or_else(|| primary.opacity(0.14)),
            danger,
            danger_soft: danger.opacity(0.14),
            card_bg: theme
                .map(|t| t.palette.card_bg)
                .unwrap_or_else(|| rgba(0x161922e0).into()),
            card_border: theme
                .map(|t| t.palette.card_border)
                .unwrap_or_else(|| rgba(0xffffff1a).into()),
            subtle_bg: theme
                .map(|t| t.palette.subtle_bg)
                .unwrap_or_else(|| rgba(0xffffff0b).into()),
        }
    }
}

fn audited(id: impl Into<String>, child: impl IntoElement) -> Div {
    let key = id.into();
    div()
        .flex()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(key.clone(), bounds, cx);
        })
        .child(child)
}

fn audited_col(id: impl Into<String>, child: impl IntoElement) -> Div {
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

/// Maps a `LibraryInboxDialog` active section tab (`health`, `files`, `metadata`, `inbox`)
/// to its corresponding full-page [`MaintenanceTool`].
pub fn inbox_section_to_maintenance_tool(section: &str) -> MaintenanceTool {
    match section.trim() {
        "health" => MaintenanceTool::Health,
        "files" => MaintenanceTool::Duplicates,
        "metadata" => MaintenanceTool::IdentityInbox,
        _ => MaintenanceTool::Inbox,
    }
}

/// Computes the primary footer button (`dlg-confirm`) label for `DialogKind::LibraryLoudness`,
/// matching `confirm_maintenance_modal` behavior exactly.
pub fn loudness_confirm_label(m: &MaintenanceDialogModel) -> &'static str {
    loudness_confirm_label_for(m, UiLocale::ZhCn)
}

pub fn loudness_confirm_label_for(m: &MaintenanceDialogModel, locale: UiLocale) -> &'static str {
    let running = m.loudness_running;
    let completed_all = !running
        && m.loudness_total > 0
        && m.loudness_completed >= m.loudness_total
        && !m.loudness_items.is_empty();
    if running {
        l(locale, "停止分析", "Stop Analysis")
    } else if completed_all {
        l(locale, "完成", "Done")
    } else {
        l(locale, "开始离线扫描", "Start Offline Scan")
    }
}

fn inbox_kind_label_for(kind: &str, locale: UiLocale) -> &'static str {
    if !locale.is_en() {
        return inbox_kind_label(kind);
    }
    match kind {
        "cover" => "Missing Cover",
        "tags" => "Tag Gap",
        "enrichment" => "Enrichment Review",
        "duplicate" => "Duplicate Track",
        _ => "All",
    }
}

fn health_category_label_for(cat: &str, locale: UiLocale) -> &'static str {
    if !locale.is_en() {
        return health_category_label(cat);
    }
    match cat {
        "missing_file" => "Missing File",
        "track_tags" => "Basic Tags",
        "track_cover" => "Missing Cover",
        "track_genre" => "Missing Genre",
        "artist_identity" => "Artist Identity",
        "artist_name" => "Artist Name",
        "artist_image" => "Artist Image",
        "artist_intro" => "Artist Bio",
        "album_identity" => "Album Identity",
        "album_intro" => "Album Bio",
        "release_identity" => "Release Identity",
        _ => "All Categories",
    }
}

fn health_state_label_for(state: &str, locale: UiLocale) -> &'static str {
    if !locale.is_en() {
        return health_state_label(state);
    }
    match state {
        "ready" => "Ready to Enrich",
        "processing" => "Processing",
        "review" => "Needs Review",
        "unavailable" => "Unavailable",
        "blocked" => "Source Blocked",
        "failed" => "Failed",
        "manual" => "Manual Action Needed",
        _ => "All States",
    }
}

fn identity_kind_label_for(kind: &str, locale: UiLocale) -> &'static str {
    if !locale.is_en() {
        return identity_kind_label(kind);
    }
    match kind {
        "album_project" => "Album",
        "release" => "Release",
        "artist" => "Artist",
        "recording" => "Recording",
        _ => "All Types",
    }
}

fn loudness_status_label_for(status: &str, locale: UiLocale) -> &'static str {
    if !locale.is_en() {
        return loudness_status_label(status);
    }
    match status {
        "measured" => "Measured",
        "cached" => "Cached",
        "skipped" => "Skipped",
        "failed" => "Failed",
        _ => "Pending",
    }
}

fn render_inbox_frame(
    host: &DialogsHostView,
    window: &mut Window,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let section = host.model.maintenance.effective_section();
    let embedded = host.model.active_dialog == Some(DialogKind::MusicVersions);
    let files = &host.model.maintenance.files;
    let workspace = matches!(section, "metadata" | "genres" | "versions")
        || section == "files" && (files.optional || !files.rows.is_empty());
    let focus = persistent_focus("library-inbox-close-focus", window, cx).tab_stop(true);
    let bus = host.actions.clone();
    let key = bus.clone();
    let close_action = if embedded {
        DialogsAction::Versions(crate::version_manager::Intent::CloseParent)
    } else {
        DialogsAction::DismissModal
    };
    let key_action = close_action.clone();
    let close_key_bus = bus.clone();
    let close_key_action = close_action.clone();
    let title = div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .text_size(px(21.))
                .font_weight(FontWeight::BOLD)
                .child(l(locale, "音乐库整理", "Library Organization")),
        )
        .when(matches!(section, "genres" | "versions" | "metadata"), |d| {
            d.child(
                div()
                    .text_size(px(12.5))
                    .text_color(p.neutral_500)
                    .child(match section {
                        "genres" => l(locale, "流派映射与层级", "Genre Mapping & Hierarchy"),
                        "versions" => l(locale, "播放版本管理", "Playback Versions"),
                        _ => l(locale, "音乐资料复核记录", "Music Metadata Review Log"),
                    }),
            )
        });
    let header = div()
        .flex()
        .items_start()
        .justify_between()
        .gap(px(16.))
        .pb(px(14.))
        .child(title)
        .child(audited(
            "library-inbox-close",
            div()
                .id("library-inbox-close")
                .text_size(px(12.5)).line_height(px(20.625))
                .track_focus(&focus)
                .cursor_pointer()
                .px(px(10.))
                .py(px(6.))
                .border_1()
                .border_color(p.card_border)
                .rounded(px(6.))
                .child(l(locale, "关闭", "Close"))
                .on_click(move |_, _, _| bus.dispatch(&close_action))
                .on_key_down(move |e, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                        close_key_bus.dispatch(&close_key_action);
                        w.prevent_default();
                        cx.stop_propagation();
                    }
                }),
        ));
    let body = render_inbox_dialog(host, &ModalPalette::from_cx(cx), window, cx);
    let backdrop=div().absolute().inset_0().child(twilight_ui::BackdropBlur::new("library-inbox-blur",px(4.)))
        .child(div().absolute().inset_0().bg(p.neutral_900.opacity(0.4)));
    let panel=            div()
                .id("library-inbox-workbench")
                .relative()
                .flex()
                .flex_col()
                .w(px((window.viewport_size().width.as_f32() - 32.)
                    .min(if workspace { 1180. } else { 820. })))
                .max_h(px((window.viewport_size().height.as_f32() - 40.).min(840.)))
                .when(workspace, |d| {
                    d.h(px((window.viewport_size().height.as_f32() - 40.).min(840.)))
                })
                .px(px(24.))
                .py(px(20.))
                .border_1()
                .border_color(p.card_border)
                .rounded(px(14.))
                .bg(p.card_bg)
                .text_color(p.neutral_900)
                .text_size(px(14.))
                .line_height(px(23.1))
                .shadow_lg()
                .overflow_hidden()
                .on_key_down(move |e, _, cx| {
                    if e.keystroke.key == "escape" {
                        key.dispatch(&key_action);
                        cx.stop_propagation();
                    }
                })
                .child(header)
                .child(body);
    let (backdrop,panel)=if let Some(planes)=host.motion.planes(){(planes.backdrop(backdrop),planes.panel(panel))}
        else{(backdrop.into_any_element(),panel.into_any_element())};
    div().absolute().inset_0().flex().items_center().justify_center().occlude()
        .child(backdrop).child(panel).into_any_element()
}

pub(super) fn render_modal(
    host: &DialogsHostView,
    kind: DialogKind,
    window: &mut Window,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    if kind == DialogKind::LibraryInbox {
        return render_inbox_frame(host, window, cx);
    }
    let locale = ActiveLocaleState::current(cx);
    let width_px = match kind {
        DialogKind::LibraryInbox => 740.0,
        DialogKind::LibraryLoudness => 660.0,
        _ => 560.0,
    };
    let act_dismiss = host.actions.clone();
    let act_cancel = host.actions.clone();
    let act_confirm = host.actions.clone();
    let running = host.model.maintenance.loudness_running;

    let (cancel_label, confirm_label) = match kind {
        DialogKind::LibraryInbox => (
            l(locale, "关闭", "Close"),
            l(locale, "打开完整维护页", "Open Maintenance Page"),
        ),
        DialogKind::LibraryLoudness => (
            l(locale, "关闭", "Close"),
            loudness_confirm_label_for(&host.model.maintenance, locale),
        ),
        _ => (l(locale, "取消", "Cancel"), l(locale, "确认", "Confirm")),
    };

    ModalDialogShell::new(format!("modal-{}", kind.title())).motion(host.motion.planes())
        .title(kind.localized_title(locale))
        .width(px(width_px))
        .corner_radius(px(16.0))
        .on_dismiss(move |_w, _cx| {
            act_dismiss.dispatch(&DialogsAction::DismissModal);
        })
        .footer(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap(px(8.0))
                .child(
                    BohrButton::new("dlg-cancel", cancel_label)
                        .size(BohrButtonSize::Md)
                        .variant(BohrButtonVariant::Secondary)
                        .on_click(move |_ev, _w, _cx| {
                            act_cancel.dispatch(&DialogsAction::DismissModal);
                        }),
                )
                .child(
                    BohrButton::new("dlg-confirm", confirm_label)
                        .size(BohrButtonSize::Md)
                        .variant(if kind == DialogKind::LibraryLoudness && running {
                            BohrButtonVariant::Danger
                        } else {
                            BohrButtonVariant::Primary
                        })
                        .on_click(move |_ev, _w, _cx| {
                            act_confirm.dispatch(&DialogsAction::ConfirmModal(kind));
                        }),
                ),
        )
        .child(render(host, kind, window, cx))
        .into_any_element()
}

fn render(
    host: &DialogsHostView,
    kind: DialogKind,
    window: &mut Window,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let pal = ModalPalette::from_cx(cx);
    match kind {
        DialogKind::LibraryInbox => render_inbox_dialog(host, &pal, window, cx),
        DialogKind::LibraryLoudness => render_loudness_dialog(host, &pal, cx),
        _ => div()
            .text_size(px(13.0))
            .text_color(pal.muted)
            .child(if locale.is_en() {
                format!("{} — Ready", kind.localized_title(locale))
            } else {
                format!("{} — 准备就绪", kind.title())
            })
            .into_any_element(),
    }
}

fn render_inbox_dialog(
    host: &DialogsHostView,
    pal: &ModalPalette,
    window: &mut Window,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let m = &host.model.maintenance;
    let active_section = m.effective_section().to_string();

    let mut section_tabs = div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(20.))
        .border_b_1()
        .border_color(pal.card_border);
    let mut tools = div()
        .id("inbox-tools-list")
        .absolute()
        .right_0()
        .top_full()
        .w(px(if locale.is_en() { 216. } else { 180. }))
        .p(px(6.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .border_1()
        .border_color(pal.card_border)
        .rounded(px(9.))
        .bg(pal.card_bg)
        .shadow_lg()
        .occlude();
    for (sec_key, label) in [
        ("health", l(locale, "需要你决定", "Needs Your Decision")),
        ("files", l(locale, "文件问题", "File Issues")),
        ("metadata", l(locale, "音乐资料复核", "Metadata Review")),
        ("genres", l(locale, "流派映射与层级", "Genre Mapping & Hierarchy")),
        ("versions", l(locale, "播放版本管理", "Playback Versions")),
        ("inbox", l(locale, "暂存箱与工具", "Staging & Tools")),
    ] {
        let selected = active_section == sec_key;
        let sec = sec_key.to_string();
        let audit_id = format!("library-inbox-tab-{sec_key}");
        let focus = window
            .use_keyed_state(format!("{audit_id}-focus"), cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let primary = matches!(sec_key, "health" | "files");
        let section_key = sec.clone();
        let entry = audited(
            audit_id.clone(),
            div()
                .id(SharedString::from(audit_id))
                .track_focus(&focus)
                .when(primary, |d| {
                    d.py(px(10.)).border_b_2().border_color(if selected {
                        pal.primary
                    } else {
                        gpui::transparent_black()
                    })
                })
                .when(!primary, |d| {
                    d.px(px(10.)).py(px(7.)).w_full().rounded(px(6.)).hover({
                        let fill = pal.subtle_bg;
                        move |s| s.bg(fill)
                    })
                })
                .text_size(px(13.)).line_height(px(21.45))
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if selected { pal.fg } else { pal.muted })
                .cursor_pointer()
                .on_click(cx.listener(move |host, _ev, _w, cx| {
                    host.model.maintenance.tools_open = false;
                    host.actions.dispatch(&DialogsAction::M1Maintenance(
                        MaintenanceDialogAction::SetInboxSection(sec.clone()),
                    ));
                    cx.notify();
                }))
                .on_key_down(cx.listener(move |host, e: &gpui::KeyDownEvent, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                        host.model.maintenance.tools_open = false;
                        host.actions.dispatch(&DialogsAction::M1Maintenance(
                            MaintenanceDialogAction::SetInboxSection(section_key.clone()),
                        ));
                        cx.notify(); w.prevent_default(); cx.stop_propagation();
                    }
                }))
                .child(label),
        );
        if primary {
            section_tabs = section_tabs.child(entry);
        } else {
            tools = tools.child(entry);
        }
    }
    // The shelf itself mirrors the three Electron actions. Cross-playlist repair
    // remains available in the existing library workbench alongside the scoped
    // repair control in each manual playlist.
    let repair = host.actions.clone();
    let repair_keys = repair.clone();
    let repair_focus = persistent_focus("library-inbox-repair-focus", window, cx).tab_stop(true);
    tools = tools.child(audited("playlist-repair-open", div().id("playlist-repair-open")
        .role(gpui::Role::Button).aria_label(l(locale, "修复歌单缺失文件", "Repair Missing Playlist Tracks")).track_focus(&repair_focus)
        .px(px(10.)).py(px(7.)).text_size(px(13.)).w_full().cursor_pointer()
        .on_click(move |_, _, _| repair.dispatch(&DialogsAction::M1Maintenance(MaintenanceDialogAction::OpenMaintenanceWorkspace(MaintenanceTool::PlaylistRepair))))
        .on_key_down(move |e,w,cx| { if matches!(e.keystroke.key.as_str(),"enter"|"space"){repair_keys.dispatch(&DialogsAction::M1Maintenance(MaintenanceDialogAction::OpenMaintenanceWorkspace(MaintenanceTool::PlaylistRepair)));w.prevent_default();cx.stop_propagation();}})
        .child(l(locale, "修复歌单缺失文件", "Repair Missing Playlist Tracks"))
    ));
    let menu_focus = persistent_focus("library-inbox-tools-focus", window, cx).tab_stop(true);
    let menu = div().relative().ml_auto().child(audited(
        "library-inbox-tools",
        div()
            .id("library-inbox-tools")
            .track_focus(&menu_focus)
            .cursor_pointer()
            .py(px(10.))
            .text_size(px(13.))
            .text_color(pal.muted)
            .child(if m.tools_open {
                l(locale, "▾ 更多工具", "▾ More Tools")
            } else {
                l(locale, "▸ 更多工具", "▸ More Tools")
            })
            .on_key_down(cx.listener(|host, e: &gpui::KeyDownEvent, w, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                    host.model.maintenance.tools_open = !host.model.maintenance.tools_open;
                    cx.notify(); w.prevent_default(); cx.stop_propagation();
                }
            }))
            .on_click(cx.listener(|h, _, _, cx| {
                h.model.maintenance.tools_open = !h.model.maintenance.tools_open;
                cx.notify();
            })),
    ));
    section_tabs = section_tabs.child(menu.when(m.tools_open, |d| d.child(tools)));

    let section_body: AnyElement = match active_section.as_str() {
        "health" => host.library_health.clone().map(|v|v.into_any_element()).unwrap_or_else(||render_inbox_health_section(host, pal, cx)),
        "files" => super::inbox_files::render(&m.files, &host.actions, window, cx),
        "metadata" => render_inbox_metadata_section(host, pal, cx),
        "genres" => host
            .genre_workspace
            .clone()
            .map(|p| p.into_any_element())
            .unwrap_or_else(|| {
                div()
                    .child(l(locale, "正在连接音乐库…", "Connecting to library…"))
                    .into_any_element()
            }),
        "versions" => {
            crate::version_manager::render_embedded(&host.model.versions, &host.actions, window, cx)
        }
        _ => render_inbox_items_section(host, pal, cx),
    };

    let mut root = div()
        .id("library-inbox-dialog")
        .w_full()
        .min_h_0()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .text_color(pal.fg)
        .child(section_tabs);

    if m.notice_section.as_deref() == Some(active_section.as_str()) && let Some(notice) = &m.status_notice
        && !notice.trim().is_empty()
    {
        root = root.child(
            div()
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(8.0))
                .bg(pal.primary_soft)
                .text_size(px(12.0))
                .text_color(pal.primary)
                .child(notice.clone()),
        );
    }
    if m.error_section.as_deref() == Some(active_section.as_str()) && !m.error.trim().is_empty() {
        root = root.child(
            div()
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(8.0))
                .bg(pal.danger_soft)
                .text_size(px(12.0))
                .text_color(pal.danger)
                .child(m.error.clone()),
        );
    }

    root = root.child(
        div()
            .id("library-inbox-dialog-scroll")
            .flex_1()
            .min_h_0()
            .max_h(px((window.viewport_size().height.as_f32() - 190.).max(120.)))
            .overflow_y_scroll()
            .when(active_section == "health", |d| {
                if let Some(panel) = &host.library_health {
                    d.track_scroll(&panel.read(cx).scroll_handle())
                } else { d }
            })
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(section_body),
    );

    audited_col("library-inbox-dialog", root).into_any_element()
}

fn render_inbox_items_section(
    host: &DialogsHostView,
    pal: &ModalPalette,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let m = &host.model.maintenance;
    let active_kind = m.effective_kind_filter().to_string();
    let active_status = m.effective_status_filter().to_string();
    let filtered = m.filtered_inbox_items();

    let mut kind_bar = div().flex().flex_row().flex_wrap().gap(px(6.0));
    for (key, label) in [
        ("all", l(locale, "全部", "All")),
        ("cover", l(locale, "封面", "Cover")),
        ("tags", l(locale, "标签", "Tags")),
        ("enrichment", l(locale, "资料审核", "Metadata Review")),
        ("duplicate", l(locale, "重复", "Duplicate")),
    ] {
        let sel = active_kind == key;
        let k = key.to_string();
        let audit_id = format!("library-inbox-tab-{key}");
        kind_bar = kind_bar.child(audited(
            audit_id.clone(),
            div()
                .id(SharedString::from(audit_id))
                .px(px(9.0))
                .py(px(4.0))
                .rounded(px(7.0))
                .bg(if sel { pal.primary_soft } else { pal.subtle_bg })
                .border_1()
                .border_color(if sel { pal.primary } else { pal.card_border })
                .text_size(px(11.5))
                .text_color(if sel { pal.primary } else { pal.fg })
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |host, _ev, _w, cx| {
                        host.model.maintenance.inbox_kind_filter = k.clone();
                        host.actions.dispatch(&DialogsAction::M1Maintenance(
                            MaintenanceDialogAction::SetInboxKindFilter(k.clone()),
                        ));
                        cx.notify();
                    }),
                )
                .child(label),
        ));
    }

    let mut status_bar = div().flex().flex_row().flex_wrap().gap(px(6.0));
    for (key, label, count) in [
        ("pending", l(locale, "待处理", "Pending"), m.inbox_pending_count),
        ("ignored", l(locale, "已忽略", "Ignored"), m.inbox_ignored_count),
        ("done", l(locale, "已完成", "Done"), m.inbox_done_count),
    ] {
        let sel = active_status == key;
        let k = key.to_string();
        let audit_id = format!("library-inbox-filter-{key}");
        status_bar = status_bar.child(audited(
            audit_id.clone(),
            div()
                .id(SharedString::from(audit_id))
                .px(px(9.0))
                .py(px(3.5))
                .rounded_full()
                .bg(if sel { pal.primary_soft } else { pal.subtle_bg })
                .border_1()
                .border_color(if sel { pal.primary } else { pal.card_border })
                .text_size(px(11.0))
                .text_color(if sel { pal.primary } else { pal.muted })
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |host, _ev, _w, cx| {
                        host.model.maintenance.inbox_status_filter = k.clone();
                        host.actions.dispatch(&DialogsAction::M1Maintenance(
                            MaintenanceDialogAction::SetInboxStatusFilter(k.clone()),
                        ));
                        cx.notify();
                    }),
                )
                .child(format!("{label} ({count})")),
        ));
    }

    let mut rows = div().flex().flex_col().gap(px(6.0));
    if m.inbox_loading {
        rows = rows.child(
            div()
                .p(px(16.0))
                .text_size(px(12.5))
                .text_color(pal.muted)
                .child(l(locale, "正在读取暂存箱条目…", "Loading staging items…")),
        );
    } else if filtered.is_empty() {
        rows = rows.child(
            div()
                .p(px(20.0))
                .rounded(px(10.0))
                .bg(pal.subtle_bg)
                .text_size(px(12.5))
                .text_color(pal.muted)
                .child(l(
                    locale,
                    "当前筛选条件下没有暂存箱条目。",
                    "No staging items match the current filter.",
                )),
        );
    } else {
        for (idx, (_, item)) in filtered.iter().take(40).enumerate() {
            let is_pending = item.status.is_empty() || item.status == "pending";
            let key_done = item.issue_key.clone();
            let fp_done = item.fingerprint.clone();
            let key_ign = item.issue_key.clone();
            let fp_ign = item.fingerprint.clone();
            let key_res = item.issue_key.clone();
            let fp_res = item.fingerprint.clone();

            let mut btns = div().flex().flex_row().gap(px(6.0));
            if is_pending {
                btns = btns
                    .child(audited(
                        format!("library-inbox-done-{idx}"),
                        div()
                            .id(SharedString::from(format!("library-inbox-done-{idx}")))
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(6.0))
                            .bg(pal.primary_soft)
                            .border_1()
                            .border_color(pal.primary)
                            .text_size(px(11.0))
                            .text_color(pal.primary)
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |host, _ev, _w, cx| {
                                    host.model
                                        .maintenance
                                        .apply_local_inbox_decision(&key_done, "done");
                                    host.actions.dispatch(&DialogsAction::M1Maintenance(
                                        MaintenanceDialogAction::SetInboxDecisionWithFingerprint {
                                            issue_key: key_done.clone(),
                                            fingerprint: fp_done.clone(),
                                            status: "done".to_string(),
                                        },
                                    ));
                                    cx.notify();
                                }),
                            )
                            .child(l(locale, "完成", "Done")),
                    ))
                    .child(audited(
                        format!("library-inbox-ignore-{idx}"),
                        div()
                            .id(SharedString::from(format!("library-inbox-ignore-{idx}")))
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(6.0))
                            .bg(pal.subtle_bg)
                            .border_1()
                            .border_color(pal.card_border)
                            .text_size(px(11.0))
                            .text_color(pal.muted)
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |host, _ev, _w, cx| {
                                    host.model
                                        .maintenance
                                        .apply_local_inbox_decision(&key_ign, "ignored");
                                    host.actions.dispatch(&DialogsAction::M1Maintenance(
                                        MaintenanceDialogAction::SetInboxDecisionWithFingerprint {
                                            issue_key: key_ign.clone(),
                                            fingerprint: fp_ign.clone(),
                                            status: "ignored".to_string(),
                                        },
                                    ));
                                    cx.notify();
                                }),
                            )
                            .child(l(locale, "忽略", "Ignore")),
                    ));
            } else {
                btns = btns.child(audited(
                    format!("library-inbox-restore-{idx}"),
                    div()
                        .id(SharedString::from(format!("library-inbox-restore-{idx}")))
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(px(6.0))
                        .bg(pal.subtle_bg)
                        .border_1()
                        .border_color(pal.card_border)
                        .text_size(px(11.0))
                        .text_color(pal.fg)
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |host, _ev, _w, cx| {
                                host.model
                                    .maintenance
                                    .apply_local_inbox_decision(&key_res, "pending");
                                host.actions.dispatch(&DialogsAction::M1Maintenance(
                                    MaintenanceDialogAction::SetInboxDecisionWithFingerprint {
                                        issue_key: key_res.clone(),
                                        fingerprint: fp_res.clone(),
                                        status: "pending".to_string(),
                                    },
                                ));
                                cx.notify();
                            }),
                        )
                        .child(l(locale, "恢复", "Restore")),
                ));
            }

            rows = rows.child(audited_col(
                format!("library-inbox-row-{idx}"),
                div()
                    .id(SharedString::from(format!("library-inbox-row-{idx}")))
                    .p(px(10.0))
                    .rounded(px(9.0))
                    .bg(pal.subtle_bg)
                    .border_1()
                    .border_color(pal.card_border)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .px(px(5.0))
                                            .py(px(1.0))
                                            .rounded(px(4.0))
                                            .bg(pal.primary_soft)
                                            .text_size(px(10.0))
                                            .text_color(pal.primary)
                                            .child(inbox_kind_label_for(&item.kind, locale)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_ellipsis()
                                            .child(item.title.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(pal.muted)
                                    .child(item.detail.clone()),
                            ),
                    )
                    .child(btns),
            ));
        }
    }

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(kind_bar)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.0))
                        .child(audited(
                            "library-inbox-refresh",
                            div()
                                .id("library-inbox-refresh")
                                .px(px(9.0))
                                .py(px(4.0))
                                .rounded(px(7.0))
                                .bg(pal.subtle_bg)
                                .border_1()
                                .border_color(pal.card_border)
                                .text_size(px(11.5))
                                .text_color(pal.fg)
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|host, _ev, _w, cx| {
                                        host.model.maintenance.inbox_loading = true;
                                        host.actions.dispatch(&DialogsAction::M1Maintenance(
                                            MaintenanceDialogAction::RefreshInbox,
                                        ));
                                        cx.notify();
                                    }),
                                )
                                .child(l(locale, "刷新", "Refresh")),
                        ))
                        .child(audited(
                            "library-inbox-clear-ignored",
                            div()
                                .id("library-inbox-clear-ignored")
                                .px(px(9.0))
                                .py(px(4.0))
                                .rounded(px(7.0))
                                .bg(pal.subtle_bg)
                                .border_1()
                                .border_color(pal.card_border)
                                .text_size(px(11.5))
                                .text_color(pal.muted)
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|host, _ev, _w, cx| {
                                        host.model.maintenance.apply_local_clear_ignored();
                                        host.actions.dispatch(&DialogsAction::M1Maintenance(
                                            MaintenanceDialogAction::ClearIgnoredInbox,
                                        ));
                                        cx.notify();
                                    }),
                                )
                                .child(l(locale, "清空已忽略", "Clear Ignored")),
                        )),
                ),
        )
        .child(status_bar)
        .child(rows)
        .into_any_element()
}

fn render_inbox_health_section(
    host: &DialogsHostView,
    pal: &ModalPalette,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let m = &host.model.maintenance;
    let mut rows = div().flex().flex_col().gap(px(6.0));
    if m.health_findings.is_empty() {
        rows = rows.child(
            div()
                .p(px(18.0))
                .rounded(px(9.0))
                .bg(pal.subtle_bg)
                .text_size(px(12.5))
                .text_color(pal.muted)
                .child(l(
                    locale,
                    "点击「立即体检」检测缺失文件、标签缺口、封面与流派异常。",
                    "Click \"Run Health Check\" to detect missing files, tag gaps, covers, and genre issues.",
                )),
        );
    } else {
        for (idx, row) in m.health_findings.iter().take(25).enumerate() {
            rows = rows.child(audited_col(
                format!("library-health-row-{idx}"),
                div()
                    .p(px(9.0))
                    .rounded(px(8.0))
                    .bg(pal.subtle_bg)
                    .border_1()
                    .border_color(pal.card_border)
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(pal.primary_soft)
                                    .text_size(px(10.0))
                                    .text_color(pal.primary)
                                    .child(health_category_label_for(&row.category, locale)),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(pal.muted)
                                    .child(health_state_label_for(&row.state, locale)),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_ellipsis()
                                    .child(row.title.clone()),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(pal.muted)
                            .child(row.detail.clone()),
                    ),
            ));
        }
    }

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.0))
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
                        .text_size(px(12.5))
                        .text_color(pal.muted)
                        .child(if locale.is_en() {
                            format!(
                                "Issues: {} · Missing files: {} · Tag gaps: {} · Missing covers: {}",
                                m.health_issue_count,
                                m.health_missing_count,
                                m.health_tag_gap_count,
                                m.health_cover_gap_count
                            )
                        } else {
                            format!(
                                "异常总计：{} · 缺失文件 {} · 标签缺口 {} · 封面缺失 {}",
                                m.health_issue_count,
                                m.health_missing_count,
                                m.health_tag_gap_count,
                                m.health_cover_gap_count
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.0))
                        .child(audited(
                            "library-health-scan",
                            div()
                                .id("library-health-scan")
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded(px(7.0))
                                .bg(pal.primary_soft)
                                .border_1()
                                .border_color(pal.primary)
                                .text_size(px(11.5))
                                .text_color(pal.primary)
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|host, _ev, _w, cx| {
                                        host.model.maintenance.health_loading = true;
                                        host.actions.dispatch(&DialogsAction::M1Maintenance(
                                            MaintenanceDialogAction::ScanHealth,
                                        ));
                                        cx.notify();
                                    }),
                                )
                                .child(if m.health_loading {
                                    l(locale, "体检中…", "Checking…")
                                } else {
                                    l(locale, "立即体检", "Run Health Check")
                                }),
                        ))
                        .child(audited(
                            "library-health-repair-all",
                            div()
                                .id("library-health-repair-all")
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded(px(7.0))
                                .bg(pal.subtle_bg)
                                .border_1()
                                .border_color(pal.card_border)
                                .text_size(px(11.5))
                                .text_color(pal.fg)
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|host, _ev, _w, cx| {
                                        host.actions.dispatch(&DialogsAction::M1Maintenance(
                                            MaintenanceDialogAction::RepairHealthMissing,
                                        ));
                                        cx.notify();
                                    }),
                                )
                                .child(l(locale, "清理缺失记录", "Clean Missing Records")),
                        )),
                ),
        )
        .child(rows)
        .into_any_element()
}


fn render_inbox_metadata_section(
    host: &DialogsHostView,
    pal: &ModalPalette,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let m = &host.model.maintenance;
    let active_kind = m.effective_identity_kind().to_string();
    let unresolved = m.identity_inbox_unresolved_only;

    let mut kind_bar = div().flex().flex_row().flex_wrap().gap(px(6.0));
    for kind in ["all", "album_project", "release", "artist", "recording"] {
        let sel = active_kind == kind;
        let k = kind.to_string();
        let audit_id = format!("identity-review-inbox-kind-{kind}");
        kind_bar = kind_bar.child(audited(
            audit_id.clone(),
            div()
                .id(SharedString::from(audit_id))
                .px(px(9.0))
                .py(px(4.0))
                .rounded(px(7.0))
                .bg(if sel { pal.primary_soft } else { pal.subtle_bg })
                .border_1()
                .border_color(if sel { pal.primary } else { pal.card_border })
                .text_size(px(11.5))
                .text_color(if sel { pal.primary } else { pal.fg })
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |host, _ev, _w, cx| {
                        host.model.maintenance.identity_inbox_kind = k.clone();
                        host.actions.dispatch(&DialogsAction::M1Maintenance(
                            MaintenanceDialogAction::SetIdentityInboxKind(k.clone()),
                        ));
                        cx.notify();
                    }),
                )
                .child(identity_kind_label_for(kind, locale)),
        ));
    }

    let mut rows = div().flex().flex_col().gap(px(6.0));
    if m.identity_inbox_loading {
        rows = rows.child(
            div()
                .p(px(16.0))
                .text_size(px(12.5))
                .text_color(pal.muted)
                .child(l(
                    locale,
                    "正在加载身份复核收件箱…",
                    "Loading identity review inbox…",
                )),
        );
    } else if m.identity_inbox_items.is_empty() {
        rows = rows.child(
            div()
                .p(px(18.0))
                .rounded(px(9.0))
                .bg(pal.subtle_bg)
                .text_size(px(12.5))
                .text_color(pal.muted)
                .child(l(
                    locale,
                    "当前筛选条件下没有待复核的身份候选。",
                    "No identity candidates pending review for this filter.",
                )),
        );
    } else {
        for (idx, item) in m.identity_inbox_items.iter().take(25).enumerate() {
            let eid = item.entity_id.clone();
            rows = rows.child(audited_col(
                format!("identity-review-inbox-row-{idx}"),
                div()
                    .id(SharedString::from(format!(
                        "identity-review-inbox-row-{idx}"
                    )))
                    .p(px(10.0))
                    .rounded(px(9.0))
                    .bg(pal.subtle_bg)
                    .border_1()
                    .border_color(pal.card_border)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |host, _ev, _w, cx| {
                            host.actions.dispatch(&DialogsAction::M1Maintenance(
                                MaintenanceDialogAction::OpenIdentityEntity(eid.clone()),
                            ));
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .px(px(5.0))
                                            .py(px(1.0))
                                            .rounded(px(4.0))
                                            .bg(pal.primary_soft)
                                            .text_size(px(10.0))
                                            .text_color(pal.primary)
                                            .child(identity_kind_label_for(&item.kind, locale)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_ellipsis()
                                            .child(item.name.clone()),
                                    ),
                            )
                            .when(!item.sample_provider.is_empty(), |d| {
                                d.child(div().text_size(px(11.0)).text_color(pal.muted).child(
                                    format!("{} · {}", item.sample_provider, item.sample_title),
                                ))
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.primary)
                            .child(if locale.is_en() {
                                format!("{} candidates · Review", item.candidate_count)
                            } else {
                                format!("{} 个候选 · 核对", item.candidate_count)
                            }),
                    ),
            ));
        }
    }

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(kind_bar)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.0))
                        .child(audited(
                            "identity-review-inbox-unresolved",
                            div()
                                .id("identity-review-inbox-unresolved")
                                .px(px(9.0))
                                .py(px(4.0))
                                .rounded(px(7.0))
                                .bg(if unresolved {
                                    pal.primary_soft
                                } else {
                                    pal.subtle_bg
                                })
                                .border_1()
                                .border_color(if unresolved {
                                    pal.primary
                                } else {
                                    pal.card_border
                                })
                                .text_size(px(11.0))
                                .text_color(if unresolved { pal.primary } else { pal.muted })
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|host, _ev, _w, cx| {
                                        host.model.maintenance.identity_inbox_unresolved_only =
                                            !host.model.maintenance.identity_inbox_unresolved_only;
                                        host.actions.dispatch(&DialogsAction::M1Maintenance(
                                            MaintenanceDialogAction::ToggleIdentityInboxUnresolved,
                                        ));
                                        cx.notify();
                                    }),
                                )
                                .child(if unresolved {
                                    l(locale, "☑ 仅看未解决", "☑ Unresolved Only")
                                } else {
                                    l(locale, "☐ 仅看未解决", "☐ Unresolved Only")
                                }),
                        ))
                        .child(audited(
                            "identity-review-inbox-refresh",
                            div()
                                .id("identity-review-inbox-refresh")
                                .px(px(9.0))
                                .py(px(4.0))
                                .rounded(px(7.0))
                                .bg(pal.subtle_bg)
                                .border_1()
                                .border_color(pal.card_border)
                                .text_size(px(11.0))
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|host, _ev, _w, cx| {
                                        host.model.maintenance.identity_inbox_loading = true;
                                        host.actions.dispatch(&DialogsAction::M1Maintenance(
                                            MaintenanceDialogAction::RefreshIdentityInbox,
                                        ));
                                        cx.notify();
                                    }),
                                )
                                .child(l(locale, "刷新", "Refresh")),
                        )),
                ),
        )
        .child(rows)
        .into_any_element()
}

fn render_loudness_dialog(
    host: &DialogsHostView,
    pal: &ModalPalette,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let m = &host.model.maintenance;
    let mode = m.effective_loudness_mode().to_string();
    let write_tags = m.loudness_write_tags;
    let running = m.loudness_running;
    let pct = if m.loudness_total > 0 {
        (m.loudness_completed as f32 / m.loudness_total as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let mut rows = div()
        .id("library-loudness-rows-scroll")
        .max_h(px(260.0))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(6.0));
    if m.loudness_items.is_empty() {
        rows = rows.child(
            div()
                .p(px(16.0))
                .rounded(px(9.0))
                .bg(pal.subtle_bg)
                .text_size(px(12.5))
                .text_color(pal.muted)
                .child(l(
                    locale,
                    "离线计算 EBU R128 响度（LUFS / True Peak / ReplayGain 2.0），不会触发扬声器播放。静音或短于 0.4s 的文件会自动安全跳过。",
                    "Computes EBU R128 loudness offline (LUFS / True Peak / ReplayGain 2.0) without speaker playback. Silent files or tracks shorter than 0.4s are safely skipped.",
                )),
        );
    } else {
        for (idx, item) in m.loudness_items.iter().take(50).enumerate() {
            let rg_val = if mode == "album" {
                item.replaygain_album_db.or(item.replaygain_track_db)
            } else {
                item.replaygain_track_db
            };
            let is_skipped_or_failed = matches!(item.status.as_str(), "skipped" | "failed");
            rows = rows.child(audited_col(
                format!("library-loudness-row-{idx}"),
                div()
                    .id(SharedString::from(format!("library-loudness-row-{idx}")))
                    .px(px(10.0))
                    .py(px(7.0))
                    .rounded(px(8.0))
                    .bg(pal.subtle_bg)
                    .border_1()
                    .border_color(pal.card_border)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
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
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_ellipsis()
                                    .child(item.title.clone()),
                            )
                            .child(
                                div().text_size(px(10.5)).text_color(pal.muted).child(
                                    item.reason
                                        .clone()
                                        .filter(|s| !s.trim().is_empty())
                                        .unwrap_or_else(|| {
                                            format!("{} · {}", item.artist, item.album)
                                        }),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(px(11.0))
                            .text_color(pal.muted)
                            .child(format_finite_lufs(item.integrated_lufs))
                            .child(format_finite_db(item.true_peak_dbtp, "dBTP"))
                            .child(format_finite_db(rg_val, "dB"))
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.5))
                                    .rounded(px(4.0))
                                    .bg(if is_skipped_or_failed {
                                        pal.danger_soft
                                    } else {
                                        pal.primary_soft
                                    })
                                    .text_color(if is_skipped_or_failed {
                                        pal.danger
                                    } else {
                                        pal.primary
                                    })
                                    .child(loudness_status_label_for(&item.status, locale)),
                            ),
                    ),
            ));
        }
    }

    let mut root = div()
        .id("library-loudness-dialog")
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .text_color(pal.fg)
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
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(audited(
                            "library-loudness-mode-track",
                            div()
                                .id("library-loudness-mode-track")
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded(px(7.0))
                                .bg(if mode == "track" {
                                    pal.primary_soft
                                } else {
                                    pal.subtle_bg
                                })
                                .border_1()
                                .border_color(if mode == "track" {
                                    pal.primary
                                } else {
                                    pal.card_border
                                })
                                .text_size(px(12.0))
                                .text_color(if mode == "track" { pal.primary } else { pal.fg })
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|host, _ev, _w, cx| {
                                        host.model.maintenance.loudness_mode = "track".to_string();
                                        host.actions.dispatch(&DialogsAction::M1Maintenance(
                                            MaintenanceDialogAction::SetLoudnessMode(
                                                "track".to_string(),
                                            ),
                                        ));
                                        cx.notify();
                                    }),
                                )
                                .child(l(locale, "单曲模式 (Track)", "Track Mode")),
                        ))
                        .child(audited(
                            "library-loudness-mode-album",
                            div()
                                .id("library-loudness-mode-album")
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded(px(7.0))
                                .bg(if mode == "album" {
                                    pal.primary_soft
                                } else {
                                    pal.subtle_bg
                                })
                                .border_1()
                                .border_color(if mode == "album" {
                                    pal.primary
                                } else {
                                    pal.card_border
                                })
                                .text_size(px(12.0))
                                .text_color(if mode == "album" { pal.primary } else { pal.fg })
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|host, _ev, _w, cx| {
                                        host.model.maintenance.loudness_mode = "album".to_string();
                                        host.actions.dispatch(&DialogsAction::M1Maintenance(
                                            MaintenanceDialogAction::SetLoudnessMode(
                                                "album".to_string(),
                                            ),
                                        ));
                                        cx.notify();
                                    }),
                                )
                                .child(l(locale, "专辑模式 (Album)", "Album Mode")),
                        ))
                        .child(audited(
                            "library-loudness-write-tags-toggle",
                            div()
                                .id("library-loudness-write-tags-toggle")
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded(px(7.0))
                                .bg(if write_tags {
                                    pal.primary_soft
                                } else {
                                    pal.subtle_bg
                                })
                                .border_1()
                                .border_color(if write_tags {
                                    pal.primary
                                } else {
                                    pal.card_border
                                })
                                .text_size(px(11.5))
                                .text_color(if write_tags { pal.primary } else { pal.muted })
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|host, _ev, _w, cx| {
                                        host.model.maintenance.loudness_write_tags =
                                            !host.model.maintenance.loudness_write_tags;
                                        host.actions.dispatch(&DialogsAction::M1Maintenance(
                                            MaintenanceDialogAction::ToggleLoudnessWriteTags,
                                        ));
                                        cx.notify();
                                    }),
                                )
                                .child(if write_tags {
                                    l(locale, "☑ 写入音频文件标签", "☑ Write Audio File Tags")
                                } else {
                                    l(locale, "☐ 写入音频文件标签", "☐ Write Audio File Tags")
                                }),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.0))
                        .child(audited(
                            "library-loudness-start",
                            div()
                                .id("library-loudness-start")
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded(px(7.0))
                                .bg(pal.primary_soft)
                                .border_1()
                                .border_color(pal.primary)
                                .text_size(px(11.5))
                                .text_color(pal.primary)
                                .when(running, |d| d.opacity(0.45))
                                .when(!running, |d| {
                                    d.cursor_pointer().on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|host, _ev, _w, cx| {
                                            let wt = host.model.maintenance.loudness_write_tags;
                                            host.model.maintenance.loudness_running = true;
                                            host.actions.dispatch(&DialogsAction::M1Maintenance(
                                                MaintenanceDialogAction::ScanLoudness {
                                                    write_tags: wt,
                                                },
                                            ));
                                            cx.notify();
                                        }),
                                    )
                                })
                                .child(if running {
                                    l(locale, "扫描中…", "Scanning…")
                                } else {
                                    l(locale, "开始扫描", "Start Scan")
                                }),
                        ))
                        .child(audited(
                            "library-loudness-cancel",
                            div()
                                .id("library-loudness-cancel")
                                .px(px(9.0))
                                .py(px(5.0))
                                .rounded(px(7.0))
                                .bg(pal.danger_soft)
                                .border_1()
                                .border_color(pal.danger)
                                .text_size(px(11.5))
                                .text_color(pal.danger)
                                .when(!running, |d| d.opacity(0.45))
                                .when(running, |d| {
                                    d.cursor_pointer().on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|host, _ev, _w, cx| {
                                            host.model.maintenance.loudness_running = false;
                                            host.actions.dispatch(&DialogsAction::M1Maintenance(
                                                MaintenanceDialogAction::StopLoudnessScan,
                                            ));
                                            cx.notify();
                                        }),
                                    )
                                })
                                .child(l(locale, "取消", "Cancel")),
                        ))
                        .child(audited(
                            "library-loudness-clear-cache",
                            div()
                                .id("library-loudness-clear-cache")
                                .px(px(9.0))
                                .py(px(5.0))
                                .rounded(px(7.0))
                                .bg(pal.subtle_bg)
                                .border_1()
                                .border_color(pal.card_border)
                                .text_size(px(11.5))
                                .text_color(pal.muted)
                                .when(running, |d| d.opacity(0.45))
                                .when(!running, |d| {
                                    d.cursor_pointer().on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|host, _ev, _w, cx| {
                                            host.model.maintenance.loudness_items.clear();
                                            host.model.maintenance.loudness_cached = 0;
                                            host.actions.dispatch(&DialogsAction::M1Maintenance(
                                                MaintenanceDialogAction::ClearLoudnessCache,
                                            ));
                                            cx.notify();
                                        }),
                                    )
                                })
                                .child(l(locale, "清除缓存", "Clear Cache")),
                        )),
                ),
        )
        .child(audited_col(
            "library-loudness-progress",
            div()
                .id("library-loudness-progress")
                .p(px(10.0))
                .rounded(px(9.0))
                .bg(pal.subtle_bg)
                .border_1()
                .border_color(pal.card_border)
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_between()
                        .text_size(px(11.5))
                        .child(if locale.is_en() {
                            format!(
                                "Done {} / {} · Measured {} · Cached {} · Skipped {} · Failed {}",
                                m.loudness_completed,
                                m.loudness_total,
                                m.loudness_measured,
                                m.loudness_cached,
                                m.loudness_skipped,
                                m.loudness_failed
                            )
                        } else {
                            format!(
                                "已完成 {} / {} · 实测 {} · 缓存 {} · 跳过 {} · 失败 {}",
                                m.loudness_completed,
                                m.loudness_total,
                                m.loudness_measured,
                                m.loudness_cached,
                                m.loudness_skipped,
                                m.loudness_failed
                            )
                        })
                        .child(
                            div()
                                .text_color(pal.muted)
                                .child(m.loudness_current_title.clone()),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(6.0))
                        .rounded_full()
                        .bg(pal.card_border)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(relative(pct))
                                .rounded_full()
                                .bg(pal.primary),
                        ),
                ),
        ));

    if let Some(notice) = &m.status_notice
        && !notice.trim().is_empty()
    {
        root = root.child(
            div()
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(7.0))
                .bg(pal.primary_soft)
                .text_size(px(11.5))
                .text_color(pal.primary)
                .child(notice.clone()),
        );
    }
    if !m.error.trim().is_empty() {
        root = root.child(
            div()
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(7.0))
                .bg(pal.danger_soft)
                .text_size(px(11.5))
                .text_color(pal.danger)
                .child(m.error.clone()),
        );
    }

    root = root.child(rows);
    audited_col("library-loudness-dialog", root).into_any_element()
}
