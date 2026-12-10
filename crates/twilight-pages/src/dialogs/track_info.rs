//! 3-Tab `TrackInfoDialog`, `TrackSourcePicker`, and F9 `TrackCreditsPanel`.

use super::*;
use twilight_core::recording_editor::{RecordingEdit, RecordingEditor};
#[path = "recording_rating_view.rs"]
pub mod recording_rating_view;
#[path = "track_metadata_view.rs"]
pub mod track_metadata_view;
use crate::dialogs::persistent_focus;
use gpui::Hsla;
use std::collections::VecDeque;
use twilight_core::exploration::{
    CANONICAL_CREDIT_ROLES, TrackCreditEntry, TrackSourceOption, normalize_credit_role,
};
use twilight_ui::{ActiveThemeState, CoverImg, hsla_from_rgb_u8};

/// Shared 8-color palette for personal tag color swatches (matches `album_tags::TAG_COLOR_SWATCHES`).
pub const TAG_COLOR_SWATCHES: &[&str] = &[
    "#ef4444", "#f97316", "#eab308", "#22c55e", "#06b6d4", "#3b82f6", "#8b5cf6", "#ec4899",
];

/// Playable / catalog source row displayed in `TrackSourcePicker`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrackInfoSourceItem {
    pub source_id: String,
    #[serde(default)]
    pub track_id: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub codec: String,
    #[serde(default)]
    pub sample_rate: Option<i64>,
    #[serde(default)]
    pub bit_depth: Option<i64>,
    #[serde(default)]
    pub bitrate: Option<i64>,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub availability: String,
    #[serde(default)]
    pub is_current: bool,
    #[serde(default)]
    pub is_preferred: bool,
}

impl From<&TrackSourceOption> for TrackInfoSourceItem {
    fn from(opt: &TrackSourceOption) -> Self {
        Self {
            source_id: opt.source_id.clone(),
            track_id: opt.track_id.clone(),
            provider: opt.provider.clone(),
            label: opt.label.clone(),
            codec: opt.codec.clone(),
            sample_rate: opt.sample_rate,
            bit_depth: opt.bit_depth,
            bitrate: opt.bitrate,
            duration_ms: if opt.duration_sec.is_finite() && opt.duration_sec > 0.0 {
                (opt.duration_sec * 1000.0).round() as u64
            } else {
                0
            },
            availability: opt.availability.clone(),
            is_current: opt.is_current,
            is_preferred: opt.is_preferred,
        }
    }
}

/// Personal tag chip entry displayed in `TrackInfoDialog` Tab 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrackInfoTagItem {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub assigned: bool,
    #[serde(default)]
    pub member_count: usize,
}

/// Structured 12-role credit row displayed in `TrackCreditsPanel` (Tab 2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrackInfoCreditItem {
    #[serde(default)]
    pub ord: i64,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub raw_role: String,
    #[serde(default)]
    pub person_name: String,
    #[serde(default)]
    pub artist_key: String,
    #[serde(default)]
    pub attributes: Vec<String>,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub target_kind: String,
    #[serde(default)]
    pub target_id: String,
}

impl From<&TrackCreditEntry> for TrackInfoCreditItem {
    fn from(entry: &TrackCreditEntry) -> Self {
        Self {
            ord: entry.ord,
            role: entry.role.clone(),
            raw_role: entry.raw_role.clone(),
            person_name: entry.person_name.clone(),
            artist_key: entry.artist_key.clone(),
            attributes: entry.attributes.clone(),
            provider: entry.provider.clone(),
            target_kind: entry.target_kind.clone(),
            target_id: entry.target_id.clone(),
        }
    }
}

/// Live-action bridge commands queued in FIFO order on [`TrackInfoDialogModel::pending_commands`]
/// and executed by `confirm_curation_modal` without dismissing the modal (unless navigating away).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackInfoCommand {
    SetRating(Option<u8>),
    SetPreference(String),
    ToggleTag {
        tag_id: String,
        present: bool,
    },
    CreateTag {
        name: String,
        color: Option<String>,
    },
    AddCredit {
        role: String,
        person_name: String,
        attributes: Vec<String>,
    },
    DeleteCredit {
        ord: i64,
        role: String,
    },
    OpenVersions,
    SelectSource(String),
    PreferSource(String),
    RevealFile,
    OpenExploration(String),
}

/// Extensible M1b view model for `DialogKind::TrackInfo` (3-tab state, sources, curation, credits).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrackInfoDialogModel {
    #[serde(default)]
    pub version_source_key: Option<String>,
    #[serde(default)]
    pub metadata: track_metadata_view::Model,
    pub active_tab: u8,
    /// Compare the physical sources of a local recording, without entering a tag-write form.
    #[serde(default)]
    pub show_sources: bool,
    #[serde(default)]
    pub editing_tags: bool,
    #[serde(default, skip_serializing)]
    pub original_tag_editor: Option<TrackTagEditorModel>,
    #[serde(default)]
    pub managing_tags: bool,
    #[serde(default)]
    pub personal_preference: Option<crate::album_rating::AlbumPreferenceModel>,
    #[serde(default)]
    pub personal_tags: Option<crate::album_rating::AlbumTagsModel>,
    pub saving: bool,
    pub status_notice: Option<String>,
    pub error: String,
    #[serde(default)]
    pub disc_number: String,
    #[serde(default)]
    pub file_path: String,
    #[serde(default)]
    pub file_size_bytes: u64,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub bitrate_kbps: u32,
    #[serde(default)]
    pub cover_url: Option<String>,
    #[serde(default)]
    pub sources: Vec<TrackInfoSourceItem>,
    #[serde(default)]
    pub rating_steps: Option<u8>,
    #[serde(default)]
    pub recording: RecordingEditor,
    #[serde(default)]
    pub rating_scope_note: String,
    #[serde(default)]
    pub rating_conflict: Option<String>,
    #[serde(default)]
    pub preference_state: String,
    #[serde(default)]
    pub preference_scope_note: String,
    #[serde(default)]
    pub available_tags: Vec<TrackInfoTagItem>,
    #[serde(default)]
    pub new_tag_name: String,
    #[serde(default)]
    pub new_tag_color: Option<String>,
    #[serde(default)]
    pub tag_filter: String,
    #[serde(default)]
    pub credits: Vec<TrackInfoCreditItem>,
    #[serde(default)]
    pub credits_truncated: bool,
    #[serde(default)]
    pub new_credit_role: String,
    #[serde(default)]
    pub new_credit_person: String,
    #[serde(default)]
    pub new_credit_attrs: String,
    #[serde(default)]
    pub identity_summary: String,
    #[serde(default)]
    pub recording_key: String,
    #[serde(default)]
    pub version_count: usize,
    #[serde(default)]
    pub pending_commands: VecDeque<TrackInfoCommand>,
}

impl TrackInfoDialogModel {
    /// Returns the effective canonical credit role for the manual credit editor (defaults to `"composer"`).
    pub fn effective_credit_role(&self) -> &'static str {
        if self.new_credit_role.trim().is_empty() {
            "composer"
        } else {
            normalize_credit_role(&self.new_credit_role)
        }
    }

    /// Cycles [`Self::new_credit_role`] through the 12 canonical credit roles in display order.
    pub fn cycle_new_credit_role(&mut self) -> &'static str {
        let cur = self.effective_credit_role();
        let idx = CANONICAL_CREDIT_ROLES
            .iter()
            .position(|(role, _)| *role == cur)
            .unwrap_or(0);
        let next = CANONICAL_CREDIT_ROLES[(idx + 1) % CANONICAL_CREDIT_ROLES.len()].0;
        self.new_credit_role = next.to_string();
        next
    }

    /// Parses comma/semicolon/slash-separated credit attributes or instrument qualifiers.
    pub fn parse_credit_attributes(raw: &str) -> Vec<String> {
        raw.split([',', '，', ';', '；', '/'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .collect()
    }

    /// Groups [`Self::credits`] in exact 12-role [`CANONICAL_CREDIT_ROLES`] order while preserving
    /// each credit's global item index for stable `track-credits-item-{idx}` audit IDs.
    pub fn grouped_credits(
        &self,
    ) -> Vec<(
        &'static str,
        &'static str,
        Vec<(usize, &TrackInfoCreditItem)>,
    )> {
        let mut groups = Vec::new();
        for &(role_key, role_label) in CANONICAL_CREDIT_ROLES {
            let mut items = Vec::new();
            for (idx, item) in self.credits.iter().enumerate() {
                if normalize_credit_role(&item.role) == role_key {
                    items.push((idx, item));
                }
            }
            if !items.is_empty() {
                groups.push((role_key, role_label, items));
            }
        }
        groups
    }

    /// Filters [`Self::available_tags`] by [`Self::tag_filter`] (case-insensitive), keeping original indices.
    pub fn filtered_tags(&self) -> Vec<(usize, &TrackInfoTagItem)> {
        let needle = self.tag_filter.trim().to_lowercase();
        self.available_tags
            .iter()
            .enumerate()
            .filter(|(_, tag)| needle.is_empty() || tag.name.to_lowercase().contains(&needle))
            .collect()
    }

    pub fn push_pending_command(&mut self, cmd: TrackInfoCommand) {
        self.pending_commands.push_back(cmd);
    }

    pub fn pop_pending_command(&mut self) -> Option<TrackInfoCommand> {
        self.pending_commands.pop_front()
    }

    pub fn has_pending_commands(&self) -> bool {
        !self.pending_commands.is_empty()
    }

    pub fn take_pending_command(&mut self) -> Option<TrackInfoCommand> {
        self.pop_pending_command()
    }

    pub fn format_duration(duration_ms: u64) -> String {
        if duration_ms == 0 {
            return "--:--".to_string();
        }
        let total_sec = (duration_ms + 500) / 1000;
        let hours = total_sec / 3600;
        let mins = (total_sec % 3600) / 60;
        let secs = total_sec % 60;
        if hours > 0 {
            format!("{hours}:{mins:02}:{secs:02}")
        } else {
            format!("{mins}:{secs:02}")
        }
    }

    pub fn format_file_size(bytes: u64) -> String {
        const KB: f64 = 1024.0;
        const MB: f64 = 1024.0 * 1024.0;
        const GB: f64 = 1024.0 * 1024.0 * 1024.0;
        let b = bytes as f64;
        if bytes == 0 {
            "0 B".to_string()
        } else if b >= GB {
            format!("{:.2} GB", b / GB)
        } else if b >= MB {
            format!("{:.1} MB", b / MB)
        } else if b >= KB {
            format!("{:.0} KB", b / KB)
        } else {
            format!("{bytes} B")
        }
    }

    pub fn format_rating_label(steps: Option<u8>) -> String {
        match steps {
            Some(s @ 1..=10) => format!("{:.1} 星", f32::from(s) / 2.0),
            _ => "未评分".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordingPersonalEdit {
    Preference(u64, crate::album_rating::AlbumPreferenceIntent),
    Tags(u64, crate::album_rating::TagIntent),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CurationDialogAction {
    Metadata {
        provider: String,
        track: String,
        generation: u64,
        edit: track_metadata_view::Action,
    },
    Personal {
        provider: String,
        track: String,
        entity: String,
        edit: RecordingPersonalEdit,
    },
    Recording {
        provider: String,
        track: String,
        entity: Option<String>,
        edit: RecordingEdit,
    },
    SelectTab(u8),
    UpdateDraft(TrackTagEditorModel),
    SaveTrackTags(TrackTagEditorModel),
    PickImportFolder,
    RemoveImportFolder(String),
    ToggleFolderWatch(String),
    ToggleMetadataAutoEnrich(bool),
    RestoreExclusion(String),
    ClearExclusions,
}

fn provider_badge(provider: &str, locale: UiLocale) -> String {
    match provider.trim().to_ascii_lowercase().as_str() {
        "local" => l(locale, "本地", "Local").to_string(),
        "ncm" | "netease" => "NCM".to_string(),
        "qq" | "qqmusic" => "QQ".to_string(),
        "webdav" => "WebDAV".to_string(),
        "subsonic" | "navidrome" => "Subsonic".to_string(),
        "" => l(locale, "本地", "Local").to_string(),
        other => other.to_ascii_uppercase(),
    }
}

fn filename_stem(path: &str) -> Option<String> {
    let trimmed = path.trim().trim_end_matches(['/', '\\']);
    let file_name = trimmed.rsplit(['/', '\\']).next()?;
    let stem = file_name
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or(file_name)
        .trim();
    (!stem.is_empty()).then(|| stem.to_string())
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

fn audited_flex1(id: impl Into<String>, child: impl IntoElement) -> gpui::Div {
    let key = id.into();
    div()
        .flex_1()
        .min_w_0()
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
    cmd: TrackInfoCommand,
    cx: &mut gpui::App,
) {
    let _ = weak.update(cx, |host, cx| {
        host.model.track_info.push_pending_command(cmd);
        cx.notify();
    });
    actions.dispatch(&DialogsAction::ConfirmModal(DialogKind::TrackInfo));
}

pub(super) fn render_modal(
    host: &DialogsHostView,
    window: &mut Window,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    let act_dismiss = host.actions.clone();
    let weak_cancel = cx.entity().downgrade();
    let act_save = host.actions.clone();
    let saving = host.model.track_info.saving;

    let edit = host.model.track_info.editing_tags;
    if !edit {
        let theme = cx.global::<ActiveThemeState>().palette.clone();
        let (focus, close_focus) = window
            .use_keyed_state("ti-reading-focus", cx, |w, cx| {
                let scope = cx.focus_handle();
                let close = cx.focus_handle().tab_stop(true);
                close.focus(w, cx);
                (scope, close)
            })
            .read(cx)
            .clone();
        // Removing a focused conditional control (for example "收起探索") leaves
        // its handle outside the next dispatch tree. Restore a live modal target
        // so Escape and subsequent Tab input still reach this dialog.
        if host.model.file_tags.is_none() && !focus.contains_focused(window, cx) {
            close_focus.focus(window, cx);
        }
        let w = (f32::from(window.viewport_size().width) - 40.)
            .max(200.)
            .min(920.);
        let h = (f32::from(window.viewport_size().height) - 56.).max(200.);
        let scope = focus.clone();
        let fallback = close_focus.clone();
        let scroll = window
            .use_keyed_state("ti-reading-scroll-handle", cx, |_, _| {
                gpui::ScrollHandle::new()
            })
            .read(cx)
            .clone();
        let overflow = scroll.max_offset().y > px(0.);
        let activity =
            window.use_keyed_state(
                "ti-scrollbar-activity",
                cx,
                |_, _| None::<std::time::Instant>,
            );
        let active = activity
            .read(cx)
            .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(700));
        let wheel_activity = activity.clone();
        let near = window.mouse_position().x > px(w - 14.) && window.mouse_position().x < px(w);
        let content = render(host, &close_focus, window, cx);
        let content = div()
            .id("ti-reading-scroll")
            .w_full()
            .track_scroll(&scroll)
            .max_h(px(h))
            .pl(px(28.))
            .pr(px(if overflow { 38. } else { 28. }))
            .py(px(24.))
            .overflow_y_scroll()
            .child(content)
            .on_scroll(move |_, _, cx| {
                wheel_activity.update(cx, |v, cx| {
                    *v = Some(std::time::Instant::now());
                    cx.notify();
                });
            });
        let card = div()
            .id("ti-reading-card")
            .relative()
            .w(px(w))
            .max_h(px(h))
            .bg(theme.card_bg)
            .text_color(theme.fg)
            .text_size(px(14.))
            .line_height(px(23.1))
            .border_1()
            .border_color(theme.card_border)
            .rounded(theme.dialog_radius)
            .shadow_lg()
            .overflow_hidden()
            .child(content)
            .when(overflow, |d| {
                d.child(
                    div().absolute().top_0().right_0().bottom_0().child(
                        twilight_ui::OverlayScrollbar::from_scroll_handle(
                            "ti-reading-scrollbar",
                            &scroll,
                        )
                        .near(near)
                        .active(active),
                    ),
                )
            });
        let shade=div().absolute().inset_0().child(twilight_ui::BackdropBlur::new("ti-backdrop-blur",px(4.)))
            .child(div().absolute().inset_0().bg(theme.neutral_900.opacity(0.4)));
        let (shade,card)=if let Some(planes)=host.motion.planes(){(planes.backdrop(shade),planes.panel(card))}
            else{(shade.into_any_element(),card.into_any_element())};
        return div()
            .id("modal-track-info")
            .absolute()
            .inset_0()
            .size_full()
            .occlude()
            .child(shade)
            .track_focus(&focus)
            .on_key_down(move |ev, w, cx| {
                if ev.keystroke.key == "escape" {
                    act_dismiss.dispatch(&DialogsAction::DismissModal);
                    cx.stop_propagation();
                } else if ev.keystroke.key == "tab" {
                    let mut visited = Vec::new();
                    loop {
                        if ev.keystroke.modifiers.shift {
                            w.focus_prev(cx);
                        } else {
                            w.focus_next(cx);
                        }
                        if scope.contains_focused(w, cx) {
                            break;
                        }
                        let current = w.focused(cx);
                        if current.is_none() || visited.contains(&current) {
                            fallback.focus(w, cx);
                            break;
                        }
                        visited.push(current);
                    }
                    w.prevent_default();
                    cx.stop_propagation();
                }
            })
            .child(card)
            .into_any_element();
    }
    let locale = ActiveLocaleState::current(cx);
    let weak = cx.entity().downgrade();
    ModalDialogShell::new("modal-track-info").motion(host.motion.planes())
        .width(px(
            (f32::from(window.viewport_size().width) - 40.).clamp(240., 940.)
        ))
        .corner_radius(px(14.0))
        .on_dismiss(move |_w, cx| {
            let _ = weak.update(cx, |h, cx| {
                if let Some(editor) = h.model.track_info.original_tag_editor.take() {
                    h.model.track_editor = editor;
                }
                h.model.track_info.editing_tags = false;
                cx.notify();
            });
        })
        .title(l(locale, "编辑歌曲信息", "Edit Track Info"))
        .footer(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .child(
                    BohrButton::new("dlg-cancel", l(locale, "取消", "Cancel"))
                        .size(BohrButtonSize::Md)
                        .variant(BohrButtonVariant::Secondary)
                        .on_click(move |_ev, _w, cx| {
                            let _ = weak_cancel.update(cx, |h, cx| {
                                if let Some(editor) = h.model.track_info.original_tag_editor.take()
                                {
                                    h.model.track_editor = editor;
                                }
                                h.model.track_info.editing_tags = false;
                                cx.notify();
                            });
                        }),
                )
                .child(
                    BohrButton::new(
                        "ti-save",
                        if saving {
                            l(locale, "正在保存…", "Saving…")
                        } else {
                            l(locale, "保存标签", "Save Tags")
                        },
                    )
                    .disabled(saving)
                    .size(BohrButtonSize::Md)
                    .variant(BohrButtonVariant::Primary)
                    .on_click(move |_ev, _w, _cx| {
                        act_save.dispatch(&DialogsAction::ConfirmModal(DialogKind::TrackInfo));
                    }),
                ),
        )
        .child(
            div()
                .id("track-tag-edit-scroll")
                .overflow_y_scroll()
                .max_h(px(
                    (f32::from(window.viewport_size().height) - 220.).max(200.)
                ))
                .when(!host.model.track_info.error.is_empty(), |d| d.child(
                    div().id("legacy-file-tag-error").role(gpui::Role::Alert).px(px(12.)).py(px(8.))
                        .text_color(Palette::from_cx(cx).danger).child(host.model.track_info.error.clone())
                ))
                .child(render_overview_tab(host, &Palette::from_cx(cx), window, cx)),
        )
        .into_any_element()
}

struct Palette {
    fg: Hsla,
    muted: Hsla,
    primary: Hsla,
    danger: Hsla,
    card_border: Hsla,
    subtle_bg: Hsla,
    hover_bg: Hsla,
}

impl Palette {
    fn from_cx(cx: &gpui::App) -> Self {
        let theme = ActiveThemeState::try_global(cx);
        Self {
            fg: theme.map(|t| t.palette.fg).unwrap_or_else(Hsla::white),
            muted: theme
                .map(|t| t.palette.fg_muted)
                .unwrap_or_else(|| rgb(0x94a3b8).into()),
            primary: theme
                .map(|t| t.palette.primary)
                .unwrap_or_else(|| rgb(0x3b6df6).into()),
            danger: theme
                .map(|t| t.palette.danger)
                .unwrap_or_else(|| rgb(0xef4444).into()),
            card_border: theme
                .map(|t| t.palette.card_border)
                .unwrap_or_else(|| rgba(0xffffff18).into()),
            subtle_bg: theme
                .map(|t| t.palette.subtle_bg)
                .unwrap_or_else(|| rgba(0xffffff0a).into()),
            hover_bg: theme
                .map(|t| t.palette.hover_bg)
                .unwrap_or_else(|| rgba(0xffffff14).into()),
        }
    }
}

fn reader_button(
    id: &'static str,
    label: &'static str,
    w: &mut Window,
    cx: &mut Context<DialogsHostView>,
    f: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let focus = persistent_focus(id, w, cx).tab_stop(true);
    audited(
        id,
        div()
            .id(id)
            .role(gpui::Role::Button)
            .aria_label(label)
            .track_focus(&focus)
            .tab_stop(true)
            .px(px(12.))
            .py(px(6.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.card_border)
            .bg(p.neutral_500.opacity(0.08))
            .text_size(px(12.5))
            .line_height(px(20.625))
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .hover(move |s| s.bg(p.hover_bg))
            .focus_visible(move |s| s.border_color(p.primary))
            .on_click(f)
            .child(label),
    )
    .into_any_element()
}
fn render(
    host: &DialogsHostView,
    close_focus: &FocusHandle,
    window: &mut Window,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let pal = Palette::from_cx(cx);
    let active_tab = host.model.track_info.active_tab.min(2);

    // Always-mounted 3-tab navigation bar.
    let tabs = [
        (0u8, "ti-tab-overview", l(locale, "双栏总览", "Overview")),
        (
            1u8,
            "ti-tab-curation",
            l(locale, "评分 · 偏好 · 标签", "Rating · Preference · Tags"),
        ),
        (
            2u8,
            "ti-tab-credits",
            l(locale, "参与人员 · 探索 · 身份", "Credits · Explore · Identity"),
        ),
    ];
    let mut tab_bar = div().flex().flex_wrap().items_center().gap(px(8.));
    for (idx, tab_id, label) in tabs {
        let is_active = active_tab == idx;
        let weak_tab = cx.entity().downgrade();
        let act_tab = host.actions.clone();
        let hover_bg = pal.hover_bg;
        let focus = persistent_focus(tab_id, window, cx).tab_stop(true);
        let btn = div()
            .id(tab_id)
            .track_focus(&focus)
            .tab_stop(true)
            .role(gpui::Role::Tab)
            .aria_label(label)
            .flex_shrink_0()
            .px(px(10.0))
            .py(px(5.0))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(12.))
            .line_height(px(19.8))
            .font_weight(if is_active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            })
            .bg(if is_active {
                pal.primary.opacity(0.14)
            } else {
                cx.global::<ActiveThemeState>()
                    .palette
                    .neutral_500
                    .opacity(0.08)
            })
            .border_1()
            .border_color(if is_active {
                pal.primary.opacity(0.40)
            } else {
                gpui::transparent_black()
            })
            .text_color(if is_active { pal.fg } else { pal.muted })
            .cursor_pointer()
            .when(!is_active, |d| d.hover(move |s| s.bg(hover_bg)))
            .focus_visible({
                let primary = pal.primary;
                move |s| s.border_color(primary)
            })
            .on_click(move |_ev, _w, cx| {
                let _ = weak_tab.update(cx, |host, cx| {
                    host.model.track_info.active_tab = idx;
                    cx.notify();
                });
                act_tab.dispatch(&DialogsAction::M1Curation(CurationDialogAction::SelectTab(
                    idx,
                )));
            })
            .child(label);
        tab_bar = tab_bar.child(audited(tab_id, btn));
    }

    let ti = &host.model.track_info;
    let te = &host.model.track_editor;
    let weak = cx.entity().downgrade();
    let act = host.actions.clone();
    let weak_versions = weak.clone();
    let mut toolbar = div().flex().flex_wrap().items_center().gap(px(8.));
    if ti.recording.selection.provider == "local" {
        let edit = host.actions.clone();
        toolbar = toolbar.child(reader_button(
            "ti-edit-tags",
            l(locale, "编辑歌曲信息", "Edit Track Info"),
            window,
            cx,
            move |_, _, _| edit.dispatch(&DialogsAction::FileTags(super::file_tags::Action::OpenTrackInfo)),
        ));
    }
    toolbar = toolbar.child(reader_button(
        "ti-open-versions",
        l(locale, "歌曲与专辑版本", "Track & Album Versions"),
        window,
        cx,
        move |_, _, cx| dispatch_command(&weak_versions, &act, TrackInfoCommand::OpenVersions, cx),
    ));
    if host.track_info_resume_versions {
        persistent_focus("ti-open-versions", window, cx).focus(window, cx);
    }
    let toolbar = div()
        .w_full()
        .flex()
        .flex_wrap()
        .justify_between()
        .items_center()
        .gap(px(10.))
        .mt(px(2.))
        .child(toolbar)
        .child(tab_bar);
    let mut facts = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(20.))
        .gap_y(px(8.))
        .text_size(px(13.))
        .line_height(px(21.45));
    for (is_source, k, v) in [
        (false, l(locale, "艺人", "Artist"), te.artist.as_str()),
        (false, l(locale, "专辑", "Album"), te.album.as_str()),
        (
            false,
            l(locale, "时长", "Duration"),
            &TrackInfoDialogModel::format_duration(ti.duration_ms),
        ),
        (
            true,
            l(locale, "来源", "Source"),
            ti.recording.selection.provider.as_str(),
        ),
    ] {
        facts = facts.child(
            div()
                .flex()
                .gap(px(6.))
                .child(div().text_size(px(12.)).text_color(pal.muted).child(k))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .when(is_source, |d| {
                            d.px(px(8.))
                                .py(px(1.))
                                .rounded_full()
                                .text_size(px(11.5))
                                .line_height(px(18.975))
                                .bg(pal.primary.opacity(0.12))
                        })
                        .child(v.to_owned()),
                ),
        );
    }
    let close = host.actions.clone();
    let hero = div()
        .flex()
        .gap(px(if window.viewport_size().width <= px(680.) {
            14.
        } else {
            20.
        }))
        .pb(px(18.))
        .border_b_1()
        .border_color(pal.card_border)
        .child({
            let side = px(if window.viewport_size().width < px(680.) {
                76.
            } else {
                108.
            });
            if ti.cover_url.as_ref().is_some_and(|s| !s.is_empty()) {
                CoverImg::new(ti.cover_url.clone(), side, px(12.)).into_any_element()
            } else {
                gpui::img(crate::playing_music::stage::default_art(
                    !cx.global::<ActiveThemeState>().palette.is_dark,
                ))
                .size(side)
                .rounded(px(12.))
                .border_1()
                .border_color(pal.card_border)
                .flex_shrink_0()
                .into_any_element()
            }
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(
                    div()
                        .flex()
                        .items_start()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(18.9))
                                .line_height(px(24.57))
                                .font_weight(FontWeight::BOLD)
                                .child(te.title.clone()),
                        )
                        .child(
                            div()
                                .on_children_prepainted(|b,_,cx|twilight_ui::audit::record("ti-close".into(),b,cx))
                                .id("ti-close")
                                .track_focus(close_focus)
                                .tab_stop(true)
                                .role(gpui::Role::Button)
                                .aria_label(l(locale, "关闭歌曲信息", "Close track info"))
                                .cursor_pointer()
                                .text_size(px(22.))
                                .line_height(px(22.))
                                .px(px(8.))
                                .py(px(4.))
                                .rounded(px(6.))
                                .hover({
                                    let bg = pal.hover_bg;
                                    move |s| s.bg(bg)
                                })
                                .focus_visible({
                                    let bg = pal.hover_bg;
                                    move |s| s.bg(bg)
                                })
                                .text_color(pal.muted)
                                .child("×")
                                .on_click(move |_, _, cx| {
                                    close.dispatch(&DialogsAction::DismissModal)
                                }),
                        ),
                )
                .child(facts)
                .child(toolbar),
        );
    let mut root = div().w_full().flex().flex_col().gap(px(8.)).child(hero);

    // Status / error banners
    if !host.model.track_info.error.trim().is_empty() {
        root = root.child(
            div()
                .w_full()
                .px(px(11.0))
                .py(px(7.0))
                .rounded(px(9.0))
                .bg(pal.danger.opacity(0.14))
                .border_1()
                .border_color(pal.danger.opacity(0.32))
                .text_size(px(12.0))
                .text_color(pal.danger)
                .child(host.model.track_info.error.clone()),
        );
    }
    if let Some(notice) = host
        .model
        .track_info
        .status_notice
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        root = root.child(
            div()
                .w_full()
                .px(px(11.0))
                .py(px(7.0))
                .rounded(px(9.0))
                .bg(pal.primary.opacity(0.12))
                .border_1()
                .border_color(pal.primary.opacity(0.28))
                .text_size(px(12.0))
                .text_color(pal.fg)
                .child(notice.to_string()),
        );
    }

    if host.model.track_info.show_sources {
        root = root.child(render_source_picker(host, &pal, cx));
    }
    let body = match active_tab {
        0 => div()
            .w_full()
            .flex()
            .items_start()
            .gap(px(24.))
            .when(window.viewport_size().width <= px(680.), |v| v.flex_col())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(render_curation_tab(host, &pal, window, cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(render_credits_tab(host, &pal, window, cx)),
            )
            .into_any_element(),
        1 => render_curation_tab(host, &pal, window, cx),
        _ => render_credits_tab(host, &pal, window, cx),
    };

    root.child(
        div()
            .id("ti-tab-scroll")
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(body),
    )
    .into_any_element()
}

pub(super) fn render_versions(
    host: &DialogsHostView,
    w: &mut Window,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let content =
        crate::version_manager::render_embedded(&host.model.versions, &host.actions, w, cx);
    div()
        .absolute()
        .inset_0()
        .occlude()
        .child(twilight_ui::BackdropBlur::new("ti-versions-blur", px(4.)))
        .child(div().absolute().inset_0().bg(p.neutral_900.opacity(0.4)))
        .child(
            div()
                .relative()
                .w(px(
                    (w.viewport_size().width.as_f32() - 40.).clamp(200., 940.)
                ))
                .max_h(px((w.viewport_size().height.as_f32() - 56.).max(200.)))
                .border_1()
                .border_color(p.card_border)
                .rounded(p.dialog_radius)
                .bg(p.card_bg)
                .overflow_hidden()
                .shadow_lg()
                .child(content),
        )
        .into_any_element()
}

fn render_labeled_input(
    id: &'static str,
    focus_key: &'static str,
    label: &'static str,
    placeholder: &'static str,
    value: String,
    disabled: bool,
    pal: &Palette,
    window: &mut Window,
    cx: &mut Context<DialogsHostView>,
    on_change: impl Fn(String, &mut Window, &mut gpui::App) + 'static,
) -> gpui::Div {
    let focus = persistent_focus(focus_key, window, cx);
    let input = BohrInput::new(id, value)
        .placeholder(placeholder)
        .track_focus(focus)
        .disabled(disabled)
        .font_size(12.5)
        .h(px(32.0))
        .on_change(on_change);

    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(pal.muted)
                .child(label),
        )
        .child(audited_full(id, input))
}

fn render_overview_tab(
    host: &DialogsHostView,
    pal: &Palette,
    window: &mut Window,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let te = &host.model.track_editor;
    let ti = &host.model.track_info;
    let saving = ti.saving;

    let display_title = if !te.title.trim().is_empty() {
        te.title.clone()
    } else {
        filename_stem(&ti.file_path)
            .unwrap_or_else(|| l(locale, "未命名曲目", "Untitled Track").to_string())
    };
    let display_artist = if !te.artist.trim().is_empty() {
        te.artist.clone()
    } else {
        l(locale, "未知歌手", "Unknown Artist").to_string()
    };

    // Audio technical summary line
    let mut specs = Vec::new();
    let codec = te.codec_summary.trim();
    if !codec.is_empty() {
        specs.push(codec.to_string());
    }
    if te.sample_rate_hz > 0 {
        specs.push(format!("{} Hz", te.sample_rate_hz));
    }
    if te.bit_depth > 0 {
        specs.push(format!("{}-bit", te.bit_depth));
    }
    if ti.bitrate_kbps > 0 {
        specs.push(format!("{} kbps", ti.bitrate_kbps));
    }
    if ti.duration_ms > 0 {
        specs.push(TrackInfoDialogModel::format_duration(ti.duration_ms));
    }
    if ti.file_size_bytes > 0 {
        specs.push(TrackInfoDialogModel::format_file_size(ti.file_size_bytes));
    }
    let spec_line = if specs.is_empty() {
        l(locale, "音频元数据未解析", "Audio metadata not parsed").to_string()
    } else {
        specs.join(" · ")
    };

    let mut header_info = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(
            div()
                .text_size(px(14.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.fg)
                .text_ellipsis()
                .child(display_title),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(pal.muted)
                .text_ellipsis()
                .child(if te.album.trim().is_empty() {
                    display_artist
                } else {
                    format!("{display_artist} · {}", te.album.trim())
                }),
        )
        .child(
            div()
                .text_size(px(11.0))
                .text_color(pal.muted)
                .text_ellipsis()
                .child(spec_line),
        );

    if !ti.file_path.trim().is_empty() {
        let weak_reveal = cx.entity().downgrade();
        let act_reveal = host.actions.clone();
        header_info = header_info.child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .pt(px(2.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(10.5))
                        .text_color(pal.muted)
                        .text_ellipsis()
                        .child(ti.file_path.clone()),
                )
                .child(
                    BohrButton::new("ti-reveal-file", l(locale, "打开文件位置", "Show in Folder"))
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Ghost)
                        .on_click(move |_ev, _w, cx| {
                            dispatch_command(
                                &weak_reveal,
                                &act_reveal,
                                TrackInfoCommand::RevealFile,
                                cx,
                            );
                        }),
                ),
        );
    }

    let header_card = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .p(px(10.0))
        .rounded(px(12.0))
        .bg(pal.subtle_bg)
        .border_1()
        .border_color(pal.card_border)
        .child(CoverImg::new(ti.cover_url.clone(), px(56.0), px(10.0)))
        .child(header_info);

    let mut content = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(header_card);

    // Embedded TrackSourcePicker when sources are populated.
    if !ti.sources.is_empty() {
        content = content.child(render_source_picker(host, pal, cx));
    }

    // All 9 editable tag fields (mutating DialogsHostView live + dispatching actions).
    macro_rules! make_editor_cb {
        ($field:ident) => {{
            let weak = cx.entity().downgrade();
            let act = host.actions.clone();
            move |val: String, _w: &mut Window, cx: &mut gpui::App| {
                let mut next = None;
                let _ = weak.update(cx, |host, cx| {
                    host.model.track_editor.$field = val;
                    next = Some(host.model.track_editor.clone());
                    cx.notify();
                });
                if let Some(ed) = next {
                    act.dispatch(&DialogsAction::UpdateTrackEditor(ed.clone()));
                    act.dispatch(&DialogsAction::M1Curation(
                        CurationDialogAction::UpdateDraft(ed),
                    ));
                }
            }
        }};
    }

    let weak_disc = cx.entity().downgrade();
    let disc_cb = move |val: String, _w: &mut Window, cx: &mut gpui::App| {
        let _ = weak_disc.update(cx, |host, cx| {
            host.model.track_info.disc_number = val;
            cx.notify();
        });
    };

    let f_title = render_labeled_input(
        "ti-title",
        "ti-title-focus",
        l(locale, "标题", "Title"),
        l(locale, "未命名曲目", "Untitled Track"),
        te.title.clone(),
        saving,
        pal,
        window,
        cx,
        make_editor_cb!(title),
    );
    let f_artist = render_labeled_input(
        "ti-artist",
        "ti-artist-focus",
        l(locale, "艺术家", "Artist"),
        l(locale, "未知歌手", "Unknown Artist"),
        te.artist.clone(),
        saving,
        pal,
        window,
        cx,
        make_editor_cb!(artist),
    );
    let f_album = render_labeled_input(
        "ti-album",
        "ti-album-focus",
        l(locale, "专辑", "Album"),
        l(locale, "未知专辑", "Unknown Album"),
        te.album.clone(),
        saving,
        pal,
        window,
        cx,
        make_editor_cb!(album),
    );
    let f_album_artist = render_labeled_input(
        "ti-album-artist",
        "ti-album-artist-focus",
        l(locale, "专辑艺术家", "Album Artist"),
        l(locale, "专辑艺术家", "Album Artist"),
        te.album_artist.clone(),
        saving,
        pal,
        window,
        cx,
        make_editor_cb!(album_artist),
    );
    let f_genre = render_labeled_input(
        "ti-genre",
        "ti-genre-focus",
        l(locale, "流派", "Genre"),
        l(locale, "例如：Rock / Electronic", "e.g. Rock / Electronic"),
        te.genre.clone(),
        saving,
        pal,
        window,
        cx,
        make_editor_cb!(genre),
    );
    let f_year = render_labeled_input(
        "ti-year",
        "ti-year-focus",
        l(locale, "年份", "Year"),
        "YYYY",
        te.year.clone(),
        saving,
        pal,
        window,
        cx,
        make_editor_cb!(year),
    );
    let f_track_no = render_labeled_input(
        "ti-track-number",
        "ti-track-number-focus",
        l(locale, "音轨号", "Track #"),
        "1",
        te.track_number.clone(),
        saving,
        pal,
        window,
        cx,
        make_editor_cb!(track_number),
    );
    let f_disc_no = render_labeled_input(
        "ti-disc-number",
        "ti-disc-number-focus",
        l(locale, "碟号", "Disc #"),
        "1",
        ti.disc_number.clone(),
        saving,
        pal,
        window,
        cx,
        disc_cb,
    );
    let f_comment = render_labeled_input(
        "ti-comment",
        "ti-comment-focus",
        l(locale, "注释", "Comment"),
        l(locale, "添加曲目注释…", "Add track comment…"),
        te.comment.clone(),
        saving,
        pal,
        window,
        cx,
        make_editor_cb!(comment),
    );

    content
        .child(f_title)
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .gap(px(10.0))
                .child(f_artist)
                .child(f_album),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .gap(px(10.0))
                .child(f_album_artist)
                .child(f_genre),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .gap(px(10.0))
                .child(f_year)
                .child(f_track_no)
                .child(f_disc_no),
        )
        .child(f_comment)
        .into_any_element()
}

fn render_source_picker(
    host: &DialogsHostView,
    pal: &Palette,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let sources = &host.model.track_info.sources;
    let weak_ver = cx.entity().downgrade();
    let act_ver = host.actions.clone();

    let mut box_el = div()
        .id("track-source-picker")
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .p(px(10.0))
        .rounded(px(12.0))
        .bg(pal.subtle_bg)
        .border_1()
        .border_color(pal.card_border)
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.fg)
                        .child(if locale.is_en() {
                            format!("Sources ({})", sources.len())
                        } else {
                            format!("播放来源 ({} 个)", sources.len())
                        }),
                )
                .child(
                    BohrButton::new(
                        "track-source-open-versions",
                        l(locale, "打开版本管理", "Manage Versions"),
                    )
                    .size(BohrButtonSize::Sm)
                    .variant(BohrButtonVariant::Ghost)
                    .on_click(move |_ev, _w, cx| {
                        dispatch_command(
                            &weak_ver,
                            &act_ver,
                            TrackInfoCommand::OpenVersions,
                            cx,
                        );
                    }),
                ),
        );

    for (idx, src) in sources.iter().enumerate() {
        let item_id = format!("track-source-item-{idx}");
        let prefer_id = format!("track-source-prefer-{idx}");
        let available = !src.availability.eq_ignore_ascii_case("missing");

        let mut quality_parts = Vec::new();
        if !src.codec.trim().is_empty() {
            quality_parts.push(src.codec.trim().to_string());
        }
        if let Some(sr) = src.sample_rate
            && sr > 0
        {
            quality_parts.push(format!("{:.1}kHz", sr as f64 / 1000.0));
        }
        if let Some(bd) = src.bit_depth
            && bd > 0
        {
            quality_parts.push(format!("{bd}-bit"));
        }
        if let Some(br) = src.bitrate
            && br > 0
        {
            quality_parts.push(format!("{br}kbps"));
        }
        let quality_text = if !src.label.trim().is_empty() {
            src.label.clone()
        } else if !quality_parts.is_empty() {
            quality_parts.join(" · ")
        } else {
            src.source_id.clone()
        };

        let weak_sel = cx.entity().downgrade();
        let act_sel = host.actions.clone();
        let sel_source_id = src.source_id.clone();

        let weak_pref = cx.entity().downgrade();
        let act_pref = host.actions.clone();
        let pref_source_id = src.source_id.clone();
        let hover_bg = pal.hover_bg;

        let mut badges = div().flex().flex_row().items_center().gap(px(6.0));
        badges = badges.child(
            div()
                .px(px(6.0))
                .py(px(1.0))
                .rounded(px(5.0))
                .bg(pal.primary.opacity(0.16))
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.primary)
                .child(provider_badge(&src.provider, locale)),
        );
        if src.is_current {
            badges = badges.child(
                div()
                    .px(px(6.0))
                    .py(px(1.0))
                    .rounded(px(5.0))
                    .bg(rgb(0x22c55e).opacity(0.18))
                    .text_size(px(10.0))
                    .text_color(rgb(0x22c55e))
                    .child(l(locale, "当前来源", "Current")),
            );
        }
        if src.is_preferred {
            badges = badges.child(
                div()
                    .px(px(6.0))
                    .py(px(1.0))
                    .rounded(px(5.0))
                    .bg(pal.primary.opacity(0.14))
                    .text_size(px(10.0))
                    .text_color(pal.primary)
                    .child(l(locale, "偏好来源", "Preferred")),
            );
        }
        badges = badges.child(
            div()
                .text_size(px(10.0))
                .text_color(if available { pal.muted } else { pal.danger })
                .child(if available {
                    l(locale, "可用", "Available")
                } else {
                    l(locale, "不可用", "Unavailable")
                }),
        );

        let mut row = div()
            .id(SharedString::from(item_id.clone()))
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .px(px(9.0))
            .py(px(6.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(if src.is_current {
                pal.primary.opacity(0.45)
            } else {
                pal.card_border
            })
            .bg(if src.is_current {
                pal.primary.opacity(0.08)
            } else {
                hsla_from_rgb_u8(0, 0, 0, 0.08)
            })
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_click(move |_ev, _w, cx| {
                dispatch_command(
                    &weak_sel,
                    &act_sel,
                    TrackInfoCommand::SelectSource(sel_source_id.clone()),
                    cx,
                );
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(badges)
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.fg)
                            .text_ellipsis()
                            .child(if src.duration_ms > 0 {
                                format!(
                                    "{quality_text} · {}",
                                    TrackInfoDialogModel::format_duration(src.duration_ms)
                                )
                            } else {
                                quality_text
                            }),
                    ),
            );

        if sources.len() > 1 {
            row = row.child(audited(prefer_id.clone(),
                BohrButton::new(
                    SharedString::from(prefer_id),
                    if src.is_preferred {
                        l(locale, "已设为偏好", "Preferred")
                    } else {
                        l(locale, "设为偏好来源", "Set Preferred")
                    },
                )
                .size(BohrButtonSize::Sm)
                .variant(if src.is_preferred {
                    BohrButtonVariant::Soft
                } else {
                    BohrButtonVariant::Secondary
                })
                .disabled(src.is_preferred || !available)
                .on_click(move |_ev, _w, cx| {
                    cx.stop_propagation();
                    dispatch_command(
                        &weak_pref,
                        &act_pref,
                        TrackInfoCommand::PreferSource(pref_source_id.clone()),
                        cx,
                    );
                }),
            ));
        }

        box_el = box_el.child(audited_full(item_id, row));
    }

    audited_full("track-source-picker", box_el).into_any_element()
}

fn render_curation_tab(
    host: &DialogsHostView,
    _pal: &Palette,
    window: &mut Window,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    let ti = &host.model.track_info;
    let state = &ti.recording;
    let actions = host.actions.clone();
    let provider = state.selection.provider.clone();
    let track = state.selection.track.clone();
    let entity = state.selection.detail.as_ref().map(|d| d.entity_id.clone());
    let send = std::rc::Rc::new(move |edit| {
        actions.dispatch(&DialogsAction::M1Curation(
            CurationDialogAction::Recording {
                provider: provider.clone(),
                track: track.clone(),
                entity: entity.clone(),
                edit,
            },
        ))
    });
    let rating_card = recording_rating_view::panel(state, send.clone(), window, cx);
    let history = recording_rating_view::history(state, send, window, cx);
    let mut root = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(rating_card);
    if let Some(d) = &state.selection.detail {
        let actions = host.actions.clone();
        let provider = state.selection.provider.clone();
        let track = state.selection.track.clone();
        let entity = d.entity_id.clone();
        let send = std::rc::Rc::new(move |intent| {
            use crate::album_rating::AlbumRatingIntent as Intent;
            let edit = match intent {
                Intent::Preference { generation, intent } => {
                    RecordingPersonalEdit::Preference(generation, intent)
                }
                Intent::Tags {
                    generation, intent, ..
                } => RecordingPersonalEdit::Tags(generation, intent),
                _ => return,
            };
            actions.dispatch(&DialogsAction::M1Curation(CurationDialogAction::Personal {
                provider: provider.clone(),
                track: track.clone(),
                entity: entity.clone(),
                edit,
            }));
        });
        root = root.child(crate::album_rating::recording_personal(
            ti.personal_preference.as_ref(),
            ti.personal_tags.as_ref(),
            send,
            window,
            cx,
        ));
    }
    root.child(history).into_any_element()
}

fn render_credits_tab(
    host: &DialogsHostView,
    _pal: &Palette,
    window: &mut Window,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    track_metadata_view::render(host, window, cx)
}
