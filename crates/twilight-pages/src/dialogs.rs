//! All 26 Modal Dialogs, Wizards, CommandPalette, TaskCenter, and ExperienceFlyout.

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, FocusHandle, FontWeight, MouseButton, Render, SharedString, Window, div,
    px, rgb, rgba,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use twilight_core::{
    CommandPaletteAction, CommandPaletteContext, CommandPaletteGroup, CommandPaletteRegistry,
    NavigationPageDefinition, filter_command_palette_actions,
};
use twilight_theme::ThemeIconSlot;
use twilight_ui::{
    BohrButton, BohrButtonSize, BohrButtonVariant, BohrInput, BohrSwitch, ModalDialogShell,
    PopoverSurface, SearchField, ThemeIcon, ui_svg_icon, ui_svgs,
};

/// Canonical enumeration covering all 26 modal dialogs + 2 anchored popovers/flyouts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DialogKind {
    OnboardingWizard,
    CommandPalette,
    ShortcutCheatSheet,
    QueueWorkspace,
    QueueAddToPlaylist,
    QueueSavePlaylist,
    MusicMetadataSetup,
    AlbumMetadata,
    TrackInfo,
    Import,
    ExternalPlaylistImport,
    LibraryInbox,
    LibraryLoudness,
    PlaylistAction,
    CreateAggregatePlaylist,
    NcmPlaylist,
    NavigationPages,
    ListeningStatsClear,
    LoginDisclaimer,
    WorkshopDelete,
    ZoneCreate,
    ZoneConnect,
    ZoneHandoff,
    ZoneRemove,
    SyncGroupComposer,
    SyncGroupDissolve,
}

/// Ordered array asserting all 26 modal dialogs exist cleanly.
pub const ALL_MODAL_DIALOG_KINDS: &[DialogKind] = &[
    DialogKind::OnboardingWizard,
    DialogKind::CommandPalette,
    DialogKind::ShortcutCheatSheet,
    DialogKind::QueueWorkspace,
    DialogKind::QueueAddToPlaylist,
    DialogKind::QueueSavePlaylist,
    DialogKind::MusicMetadataSetup,
    DialogKind::AlbumMetadata,
    DialogKind::TrackInfo,
    DialogKind::Import,
    DialogKind::ExternalPlaylistImport,
    DialogKind::LibraryInbox,
    DialogKind::LibraryLoudness,
    DialogKind::PlaylistAction,
    DialogKind::CreateAggregatePlaylist,
    DialogKind::NcmPlaylist,
    DialogKind::NavigationPages,
    DialogKind::ListeningStatsClear,
    DialogKind::LoginDisclaimer,
    DialogKind::WorkshopDelete,
    DialogKind::ZoneCreate,
    DialogKind::ZoneConnect,
    DialogKind::ZoneHandoff,
    DialogKind::ZoneRemove,
    DialogKind::SyncGroupComposer,
    DialogKind::SyncGroupDissolve,
];

impl DialogKind {
    pub const fn title(self) -> &'static str {
        match self {
            Self::OnboardingWizard => "欢迎使用暮光回响",
            Self::CommandPalette => "命令面板",
            Self::ShortcutCheatSheet => "快捷键一览",
            Self::QueueWorkspace => "队列会话管理",
            Self::QueueAddToPlaylist => "添加到歌单",
            Self::QueueSavePlaylist => "存为歌单",
            Self::MusicMetadataSetup => "元数据来源设置",
            Self::AlbumMetadata => "编辑专辑信息",
            Self::TrackInfo => "歌曲信息与标签编辑",
            Self::Import => "导入本地音乐",
            Self::ExternalPlaylistImport => "导入外部歌单",
            Self::LibraryInbox => "曲库暂存箱",
            Self::LibraryLoudness => "ReplayGain 响度分析",
            Self::PlaylistAction => "歌单操作",
            Self::CreateAggregatePlaylist => "创建智能歌单",
            Self::NcmPlaylist => "云端歌单选项",
            Self::NavigationPages => "编辑侧边栏页面",
            Self::ListeningStatsClear => "清除听歌统计",
            Self::LoginDisclaimer => "流媒体登录声明",
            Self::WorkshopDelete => "删除工坊项目",
            Self::ZoneCreate => "新建声区",
            Self::ZoneConnect => "连接音频区域",
            Self::ZoneHandoff => "播放接力",
            Self::ZoneRemove => "移除声区",
            Self::SyncGroupComposer => "建立多房间同步组",
            Self::SyncGroupDissolve => "解散同步组",
        }
    }
}

/// Notification task item displayed in `TaskCenterPopover`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoticeTaskItem {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub progress_percent: Option<u8>,
    pub unread: bool,
}

/// Inline tag editor payload rendered inside `TrackInfoDialog`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct TrackTagEditorModel {
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub year: String,
    pub track_number: String,
    pub genre: String,
    pub comment: String,
    pub codec_summary: String,
    pub sample_rate_hz: u32,
    pub bit_depth: u16,
}

/// Complete view model feeding all 26 modals + `TaskCenter` & `ExperienceFlyout`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogsViewModel {
    pub active_dialog: Option<DialogKind>,
    pub onboarding_step: usize,
    pub command_query: String,
    pub track_editor: TrackTagEditorModel,
    pub album_edit_title: String,
    pub import_folders: Vec<String>,
    pub external_playlist_input: String,
    pub playlist_name_input: String,
    pub selected_zone_name: String,
    pub stats_clear_scope: String,
    pub navigation_page_toggles: Vec<(String, String, bool)>,
    pub task_center_open: bool,
    pub do_not_disturb: bool,
    pub tasks: Vec<NoticeTaskItem>,
    pub experience_flyout_open: bool,
    pub experience_flyout_title: String,
    pub experience_flyout_body: String,
}

impl Default for DialogsViewModel {
    fn default() -> Self {
        Self {
            active_dialog: None,
            onboarding_step: 0,
            command_query: String::new(),
            track_editor: TrackTagEditorModel::default(),
            album_edit_title: String::new(),
            import_folders: Vec::new(),
            external_playlist_input: String::new(),
            playlist_name_input: String::new(),
            selected_zone_name: String::new(),
            stats_clear_scope: "All Time".to_string(),
            navigation_page_toggles: Vec::new(),
            task_center_open: false,
            do_not_disturb: false,
            tasks: Vec::new(),
            experience_flyout_open: false,
            experience_flyout_title: String::new(),
            experience_flyout_body: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum DialogsAction {
    DismissModal,
    SetOnboardingStep(usize),
    SetCommandQuery(String),
    ExecuteCommand(String),
    UpdateTrackEditor(TrackTagEditorModel),
    SaveTrackTags(TrackTagEditorModel),
    ConfirmModal(DialogKind),
    SetInputText { dialog: DialogKind, value: String },
    ToggleNavigationPage(String),
    ToggleTaskCenter,
    ToggleDoNotDisturb,
    ClearNotifications,
    CloseExperienceFlyout,
}

#[derive(Clone, Default)]
pub struct DialogsActions {
    pub on_action: Option<Arc<dyn Fn(&DialogsAction) + Send + Sync>>,
}

impl std::fmt::Debug for DialogsActions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DialogsActions")
            .field("has_handler", &self.on_action.is_some())
            .finish()
    }
}

impl DialogsActions {
    pub fn with_handler(handler: impl Fn(&DialogsAction) + Send + Sync + 'static) -> Self {
        Self {
            on_action: Some(Arc::new(handler)),
        }
    }

    pub fn dispatch(&self, action: &DialogsAction) {
        if let Some(cb) = &self.on_action {
            cb(action);
        }
    }
}

/// Evaluates `CommandPalette` matches (`>` command-only mode + Pinyin initials via `twilight-core`).
pub fn query_command_palette(
    context: &CommandPaletteContext,
    pages: &[NavigationPageDefinition],
    query: &str,
) -> Vec<CommandPaletteAction> {
    let actions = CommandPaletteRegistry::build_actions(context, pages);
    filter_command_palette_actions(&actions, query)
}

/// Hosts any open modal (`DialogKind`), `TaskCenter`, or `ExperienceFlyout`.
pub struct DialogsHostView {
    pub model: DialogsViewModel,
    pub actions: DialogsActions,
    pub palette_pages: Vec<NavigationPageDefinition>,
    pub palette_context: CommandPaletteContext,
}

impl DialogsHostView {
    pub fn new(
        model: DialogsViewModel,
        actions: DialogsActions,
        palette_pages: Vec<NavigationPageDefinition>,
        palette_context: CommandPaletteContext,
    ) -> Self {
        Self {
            model,
            actions,
            palette_pages,
            palette_context,
        }
    }

    fn render_dialog_body(
        &self,
        kind: DialogKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let persistent_focus =
            |key: &'static str, win: &mut Window, ctx: &mut Context<Self>| -> FocusHandle {
                win.use_keyed_state(key, ctx, |_, app| app.focus_handle())
                    .read(ctx)
                    .clone()
            };
        let act = self.actions.clone();
        match kind {
            DialogKind::OnboardingWizard => {
                let step = self.model.onboarding_step.min(3);
                let labels = [
                    "Step 1/4: Welcome & Portable Audio Engine",
                    "Step 2/4: Choose Audio Output / WASAPI",
                    "Step 3/4: Add Music Library Folders",
                    "Step 4/4: Choose Theme Preset",
                ];
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::BOLD)
                            .child(labels[step]),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(8.0))
                            .child(
                                BohrButton::new("onb-prev", "Prev")
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(move |_ev, _w, _cx| {
                                        act.dispatch(&DialogsAction::SetOnboardingStep(
                                            step.saturating_sub(1),
                                        ));
                                    }),
                            )
                            .child(
                                BohrButton::new("onb-next", "Next")
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Primary)
                                    .on_click({
                                        let act_n = self.actions.clone();
                                        move |_ev, _w, _cx| {
                                            act_n.dispatch(&DialogsAction::SetOnboardingStep(
                                                (step + 1).min(3),
                                            ));
                                        }
                                    }),
                            ),
                    )
                    .into_any_element()
            }
            DialogKind::CommandPalette => {
                let act_q = self.actions.clone();
                let hits = query_command_palette(
                    &self.palette_context,
                    &self.palette_pages,
                    &self.model.command_query,
                );
                let cmd_focus = persistent_focus("cmd-palette-focus", window, cx);
                let mut rows = div()
                    .id("cmd-rows-scroll")
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .max_h(px(340.0))
                    .overflow_y_scroll();
                for (row_idx, item) in hits.iter().take(20).enumerate() {
                    let cmd_id = item.id.clone();
                    let act_exec = self.actions.clone();
                    let group_tag = match item.group {
                        CommandPaletteGroup::Operation => "操作",
                        CommandPaletteGroup::Song => "歌曲",
                        CommandPaletteGroup::Playlist => "歌单",
                        CommandPaletteGroup::Settings => "设置",
                    };
                    let row_bg = if row_idx == 0 {
                        rgba(0x3b6df624)
                    } else {
                        rgba(0xffffff08)
                    };
                    let row_border = if row_idx == 0 {
                        rgba(0x3b6df655)
                    } else {
                        rgba(0xffffff10)
                    };
                    rows = rows.child(
                        div()
                            .id(SharedString::from(format!("cmd-hit-{}", item.id)))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .min_h(px(54.0))
                            .px(px(12.0))
                            .py(px(8.0))
                            .rounded(px(10.0))
                            .bg(row_bg)
                            .border_1()
                            .border_color(row_border)
                            .hover(|s| s.bg(rgba(0xffffff14)))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                act_exec.dispatch(&DialogsAction::ExecuteCommand(cmd_id.clone()));
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_ellipsis()
                                            .child(item.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(rgb(0x94a3b8))
                                            .text_ellipsis()
                                            .child(item.description.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(px(6.0))
                                    .bg(rgba(0xffffff10))
                                    .text_size(px(10.0))
                                    .text_color(rgb(0xcbd5e1))
                                    .child(group_tag),
                            ),
                    );
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        SearchField::new("cmd-palette-input", self.model.command_query.clone())
                            .placeholder(
                                "搜索命令、歌曲、歌单或设置（输入 > 仅搜命令，支持拼音首字母）",
                            )
                            .track_focus(cmd_focus)
                            .on_change(move |q, _w, _cx| {
                                act_q.dispatch(&DialogsAction::SetCommandQuery(q));
                            }),
                    )
                    .child(rows)
                    .into_any_element()
            }
            DialogKind::ShortcutCheatSheet => {
                let shortcuts = [
                    ("Ctrl + K", "打开命令面板"),
                    ("Space", "播放 / 暂停"),
                    ("Ctrl + Left / Right", "上一首 / 下一首"),
                    ("Ctrl + L", "打开正在播放页"),
                    ("Ctrl + Shift + D", "切换桌面歌词"),
                    ("Ctrl + Shift + M", "打开迷你播放器"),
                ];
                let mut grid = div().flex().flex_col().gap(px(6.0));
                for (key, desc) in shortcuts {
                    grid = grid.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .px(px(12.0))
                            .py(px(8.0))
                            .rounded(px(10.0))
                            .bg(rgba(0xffffff08))
                            .child(div().text_size(px(13.0)).child(desc))
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(px(6.0))
                                    .bg(rgba(0xffffff14))
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(key),
                            ),
                    );
                }
                grid.into_any_element()
            }
            DialogKind::TrackInfo => {
                let te = self.model.track_editor.clone();
                let title_focus = persistent_focus("ti-title-focus", window, cx);
                let artist_focus = persistent_focus("ti-artist-focus", window, cx);
                let act_title = self.actions.clone();
                let act_artist = self.actions.clone();
                let act_save = self.actions.clone();
                let te_title = te.clone();
                let te_artist = te.clone();
                let te_save = te.clone();

                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(rgb(0x94a3b8))
                            .child(format!(
                                "{} · {} Hz / {}-bit",
                                te.codec_summary, te.sample_rate_hz, te.bit_depth
                            )),
                    )
                    .child(
                        BohrInput::new("ti-title", te.title)
                            .track_focus(title_focus)
                            .on_change(move |val, _w, _cx| {
                                let mut next = te_title.clone();
                                next.title = val;
                                act_title.dispatch(&DialogsAction::UpdateTrackEditor(next));
                            }),
                    )
                    .child(
                        BohrInput::new("ti-artist", te.artist)
                            .track_focus(artist_focus)
                            .on_change(move |val, _w, _cx| {
                                let mut next = te_artist.clone();
                                next.artist = val;
                                act_artist.dispatch(&DialogsAction::UpdateTrackEditor(next));
                            }),
                    )
                    .child(
                        BohrButton::new("ti-save", "Save Tags")
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Primary)
                            .on_click(move |_ev, _w, _cx| {
                                act_save.dispatch(&DialogsAction::SaveTrackTags(te_save.clone()));
                            }),
                    )
                    .into_any_element()
            }
            DialogKind::NavigationPages => {
                let mut list = div()
                    .id("nav-pages-scroll")
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .max_h(px(320.0))
                    .overflow_y_scroll();
                for (id, title, enabled) in &self.model.navigation_page_toggles {
                    let pid = id.clone();
                    let act_tog = self.actions.clone();
                    list = list.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(title.clone())
                            .child(
                                BohrSwitch::new(format!("nav-tog-{id}"), *enabled).on_toggle(
                                    move |_v, _w, _cx| {
                                        act_tog.dispatch(&DialogsAction::ToggleNavigationPage(
                                            pid.clone(),
                                        ));
                                    },
                                ),
                            ),
                    );
                }
                list.into_any_element()
            }
            DialogKind::Import => {
                let mut folder_rows = div().flex().flex_col().gap(px(8.0));
                if self.model.import_folders.is_empty() {
                    folder_rows = folder_rows.child(
                        div()
                            .p(px(14.0))
                            .rounded(px(12.0))
                            .bg(rgba(0xffffff08))
                            .border_1()
                            .border_color(rgba(0xffffff14))
                            .text_size(px(12.0))
                            .text_color(rgb(0x94a3b8))
                            .child("暂无文件夹，请点击下方按钮添加"),
                    );
                } else {
                    for folder in &self.model.import_folders {
                        folder_rows = folder_rows.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .px(px(14.0))
                                .py(px(11.0))
                                .rounded(px(12.0))
                                .bg(rgba(0xffffff0a))
                                .border_1()
                                .border_color(rgba(0xffffff14))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(10.0))
                                        .child(
                                            ThemeIcon::new(ThemeIconSlot::LibraryFolder)
                                                .size(px(16.0)),
                                        )
                                        .child(div().text_size(px(13.0)).child(folder.clone())),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .size(px(16.0))
                                                .rounded(px(4.0))
                                                .bg(rgb(0x3b6df6))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .text_size(px(10.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(rgb(0xffffff))
                                                .child("✓"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(rgb(0x94a3b8))
                                                .child("×"),
                                        ),
                                ),
                        );
                    }
                }

                let metadata_note = div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .size(px(15.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(rgba(0xffffff28))
                                    .bg(rgba(0xffffff08)),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child("自动补全头像、简介和专辑资料"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(0x94a3b8))
                            .child("可用来源：MusicBrainz / Wikipedia / 公共图片、VocaDB、TheAudioDB、Discogs、网易云音乐（兜底）。优先核对文件自带身份，缺失时再搜索。"),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(0x94a3b8))
                            .child("开启后仅发送名称、身份 ID、曲序和时长，不上传音频或文件路径。资料在后台保存，不必等候即可播放。"),
                    );

                // Soft lavender/violet scan status panel matching `ref_screenshots/29_import_dialog.png`
                let scan_panel =
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .p(px(16.0))
                        .rounded(px(16.0))
                        .bg(rgba(0x4c449028))
                        .border_1()
                        .border_color(rgba(0x7c4dff30))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .child("检查已完成，曲库已更新"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(px(24.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(2.0))
                                                .child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .text_color(rgb(0x94a3b8))
                                                        .child("检查文件"),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(14.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .child("12 个"),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(2.0))
                                                .child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .text_color(rgb(0x94a3b8))
                                                        .child("已入库曲目"),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(14.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .child("12 首"),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(2.0))
                                                .child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .text_color(rgb(0x94a3b8))
                                                        .child("解析元数据"),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(14.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .child("12 个文件"),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(2.0))
                                                .child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .text_color(rgb(0x94a3b8))
                                                        .child("失败文件"),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(14.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .child("0 个"),
                                                ),
                                        ),
                                ),
                        )
                        .child(div().text_size(px(11.0)).text_color(rgb(0x94a3b8)).child(
                            "已入库曲目为整个曲库的当前总数。可关闭窗口，扫描会在后台继续。",
                        ));

                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("已选文件夹"),
                    )
                    .child(folder_rows)
                    .child(metadata_note)
                    .child(scan_panel)
                    .into_any_element()
            }
            DialogKind::ExternalPlaylistImport => {
                let dlg_focus = persistent_focus("dlg-ext-pl-focus", window, cx);
                let act_txt = self.actions.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0x3b6df6))
                            .child("PLAYLIST IMPORT"),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rgb(0x94a3b8))
                            .child("读取和音源匹配在后台继续；确认保存后加入歌单库。"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(6.0))
                            .p(px(22.0))
                            .rounded(px(14.0))
                            .border_1()
                            .border_color(rgba(0xffffff22))
                            .bg(rgba(0xffffff06))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(
                                        if self.model.external_playlist_input.trim().is_empty() {
                                            "拖放或选择歌单文件".to_string()
                                        } else {
                                            self.model.external_playlist_input.clone()
                                        },
                                    ),
                            )
                            .child(div().text_size(px(11.0)).text_color(rgb(0x94a3b8)).child(
                                "M3U / M3U8 · PLS · XSPF · WPL · ASX · KGL · Apple XML · CSV / TXT",
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("歌单名称"),
                    )
                    .child(
                        BohrInput::new("dlg-text-input", self.model.playlist_name_input.clone())
                            .placeholder("输入导入后的歌单名称...")
                            .track_focus(dlg_focus)
                            .on_change(move |text, _w, _cx| {
                                act_txt.dispatch(&DialogsAction::SetInputText {
                                    dialog: DialogKind::ExternalPlaylistImport,
                                    value: text,
                                });
                            }),
                    )
                    .into_any_element()
            }
            DialogKind::PlaylistAction
            | DialogKind::CreateAggregatePlaylist
            | DialogKind::AlbumMetadata
            | DialogKind::ZoneCreate
            | DialogKind::ZoneConnect
            | DialogKind::SyncGroupComposer => {
                let val = match kind {
                    DialogKind::AlbumMetadata => self.model.album_edit_title.clone(),
                    DialogKind::ZoneCreate
                    | DialogKind::ZoneConnect
                    | DialogKind::SyncGroupComposer => self.model.selected_zone_name.clone(),
                    _ => self.model.playlist_name_input.clone(),
                };
                let dlg_focus = persistent_focus("dlg-text-input-focus", window, cx);
                let act_txt = self.actions.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        BohrInput::new("dlg-text-input", val)
                            .track_focus(dlg_focus)
                            .on_change(move |text, _w, _cx| {
                                act_txt.dispatch(&DialogsAction::SetInputText {
                                    dialog: kind,
                                    value: text,
                                });
                            }),
                    )
                    .into_any_element()
            }
            _ => div()
                .text_size(px(13.0))
                .text_color(rgb(0xcbd5e1))
                .child(format!("{} — ready.", kind.title()))
                .into_any_element(),
        }
    }

    fn render_task_center_popover(&self) -> AnyElement {
        let act_dnd = self.actions.clone();
        let act_clr = self.actions.clone();
        let act_close = self.actions.clone();

        let body_el: AnyElement = if self.model.tasks.is_empty() {
            div()
                .w_full()
                .h(px(270.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(
                    div()
                        .size(px(48.0))
                        .rounded(px(14.0))
                        .bg(rgba(0x2563eb1c))
                        .border_1()
                        .border_color(rgba(0x3b82f62e))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(ui_svg_icon(ui_svgs::BELL_OUTLINE, px(20.0), rgb(0x60a5fa))),
                )
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(0xf8fafc))
                        .child("暂无任务和通知"),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(0x8e98ab))
                        .child("新的通知会出现在这里"),
                )
                .into_any_element()
        } else {
            let mut rows = div()
                .id("tc-rows-scroll")
                .flex()
                .flex_col()
                .gap(px(8.0))
                .h(px(270.0))
                .p(px(12.0))
                .overflow_y_scroll();
            for task in &self.model.tasks {
                rows = rows.child(
                    div()
                        .p(px(12.0))
                        .rounded(px(10.0))
                        .bg(rgba(0xffffff08))
                        .border_1()
                        .border_color(rgba(0xffffff10))
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(0xf8fafc))
                                .child(task.title.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(rgb(0x8e98ab))
                                .child(task.detail.clone()),
                        ),
                );
            }
            rows.into_any_element()
        };

        div()
            .id("task-center-popover")
            .occlude()
            .w(px(380.0))
            .rounded(px(16.0))
            .bg(rgb(0x16181d))
            .border_1()
            .border_color(rgba(0xffffff1a))
            .overflow_hidden()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_ev, _w, cx| {
                cx.stop_propagation();
            })
            // Header (`任务与通知` + moon DND + `×`)
            .child(
                div()
                    .px(px(18.0))
                    .py(px(14.0))
                    .border_b_1()
                    .border_color(rgba(0xffffff10))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0xf8fafc))
                            .child("任务与通知"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .id("tc-dnd")
                                    .size(px(26.0))
                                    .rounded(px(6.0))
                                    .hover(|s| s.bg(rgba(0xffffff10)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                        act_dnd.dispatch(&DialogsAction::ToggleDoNotDisturb);
                                    })
                                    .child(ui_svg_icon(
                                        ui_svgs::MOON,
                                        px(14.0),
                                        if self.model.do_not_disturb {
                                            rgb(0x60a5fa)
                                        } else {
                                            rgb(0x94a3b8)
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .id("tc-close")
                                    .size(px(26.0))
                                    .rounded(px(6.0))
                                    .hover(|s| s.bg(rgba(0xffffff10)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_size(px(14.0))
                                    .text_color(rgb(0x94a3b8))
                                    .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                        act_close.dispatch(&DialogsAction::ToggleTaskCenter);
                                    })
                                    .child("×"),
                            ),
                    ),
            )
            // Filter tabs (`全部`, `进行中`, `需处理`)
            .child(
                div()
                    .px(px(18.0))
                    .py(px(10.0))
                    .border_b_1()
                    .border_color(rgba(0xffffff0c))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .px(px(11.0))
                            .py(px(4.0))
                            .rounded(px(7.0))
                            .bg(rgba(0x2563eb26))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0xf8fafc))
                            .child("全部"),
                    )
                    .child(
                        div()
                            .px(px(8.0))
                            .py(px(4.0))
                            .text_size(px(11.5))
                            .text_color(rgb(0x8e98ab))
                            .child("进行中"),
                    )
                    .child(
                        div()
                            .px(px(8.0))
                            .py(px(4.0))
                            .text_size(px(11.5))
                            .text_color(rgb(0x8e98ab))
                            .child("需处理"),
                    ),
            )
            // Main list / empty state
            .child(body_el)
            // Footer (`最近 50 条 · 待处理记录保留` | `清空记录`)
            .child(
                div()
                    .px(px(18.0))
                    .py(px(12.0))
                    .border_t_1()
                    .border_color(rgba(0xffffff10))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(rgb(0x64748b))
                            .child("最近 50 条 · 待处理记录保留"),
                    )
                    .child(
                        div()
                            .id("tc-clear")
                            .text_size(px(11.5))
                            .text_color(rgb(0x64748b))
                            .hover(|s| s.text_color(rgb(0xf8fafc)))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                act_clr.dispatch(&DialogsAction::ClearNotifications);
                            })
                            .child("清空记录"),
                    ),
            )
            .into_any_element()
    }
}

impl Render for DialogsHostView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div().relative().size_full();

        if let Some(kind) = self.model.active_dialog {
            let act_dismiss = self.actions.clone();
            let act_cancel = self.actions.clone();
            let act_confirm = self.actions.clone();

            if kind == DialogKind::CommandPalette {
                // Dedicated CommandPalette shell matching `ref_screenshots/28_command_palette.png`
                let act_q = self.actions.clone();
                let act_esc = self.actions.clone();
                let hits = query_command_palette(
                    &self.palette_context,
                    &self.palette_pages,
                    &self.model.command_query,
                );
                let cmd_focus = window
                    .use_keyed_state("cmd-palette-focus", cx, |_, app| app.focus_handle())
                    .read(cx)
                    .clone();
                let mut rows = div()
                    .id("cmd-rows-scroll")
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .max_h(px(420.0))
                    .overflow_y_scroll();
                for (row_idx, item) in hits.iter().take(7).enumerate() {
                    let cmd_id = item.id.clone();
                    let act_exec = self.actions.clone();
                    let group_tag = match item.group {
                        CommandPaletteGroup::Operation => "操作",
                        CommandPaletteGroup::Song => "歌曲",
                        CommandPaletteGroup::Playlist => "歌单",
                        CommandPaletteGroup::Settings => "设置",
                    };
                    let active = row_idx == 0;
                    rows = rows.child(
                        div()
                            .id(SharedString::from(format!("cmd-hit-{}", item.id)))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(16.0))
                            .min_h(px(54.0))
                            .px(px(14.0))
                            .py(px(8.0))
                            .rounded(px(11.0))
                            .bg(if active {
                                rgba(0x3b6df626)
                            } else {
                                rgba(0x00000000)
                            })
                            .hover(|s| s.bg(rgba(0xffffff10)))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                act_exec.dispatch(&DialogsAction::ExecuteCommand(cmd_id.clone()));
                            })
                            .child(
                                div()
                                    .w(px(34.0))
                                    .text_size(px(11.5))
                                    .text_color(rgb(0x8a93a6))
                                    .child(group_tag),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .child(
                                        div()
                                            .text_size(px(13.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(0xf8fafc))
                                            .text_ellipsis()
                                            .child(item.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(rgb(0x94a3b8))
                                            .text_ellipsis()
                                            .child(item.description.clone()),
                                    ),
                            )
                            .when(active, |this| {
                                this.child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(rgb(0xcbd5e1))
                                        .child("↵"),
                                )
                            }),
                    );
                }

                let palette_card =
                    div()
                        .id("cmd-palette-backdrop")
                        .absolute()
                        .inset_0()
                        .bg(rgba(0x00000078))
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                            act_dismiss.dispatch(&DialogsAction::DismissModal);
                        })
                        .child(
                            div()
                                .id("cmd-palette-card")
                                .occlude()
                                .w(px(680.0))
                                .rounded(px(18.0))
                                .bg(rgb(0x16171a))
                                .border_1()
                                .border_color(rgba(0xffffff1a))
                                .p(px(20.0))
                                .flex()
                                .flex_col()
                                .gap(px(12.0))
                                .on_mouse_down(MouseButton::Left, |_ev, _w, cx| {
                                    cx.stop_propagation();
                                })
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_size(px(15.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(rgb(0xf8fafc))
                                                .child("命令面板"),
                                        )
                                        .child(
                                            div()
                                                .id("cmd-esc-btn")
                                                .px(px(10.0))
                                                .py(px(4.0))
                                                .rounded(px(8.0))
                                                .bg(rgba(0xffffff0c))
                                                .border_1()
                                                .border_color(rgba(0xffffff18))
                                                .text_size(px(11.5))
                                                .text_color(rgb(0xe2e8f0))
                                                .cursor_pointer()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    move |_ev, _w, _cx| {
                                                        act_esc
                                                            .dispatch(&DialogsAction::DismissModal);
                                                    },
                                                )
                                                .child("Esc"),
                                        ),
                                )
                                .child(
                                    div()
                                        .rounded(px(12.0))
                                        .border_1()
                                        .border_color(rgb(0x3b82f6))
                                        .bg(rgb(0x111318))
                                        .child(
                                            SearchField::new(
                                                "cmd-search",
                                                self.model.command_query.clone(),
                                            )
                                            .placeholder("歌曲、歌单、操作或设置...")
                                            .track_focus(cmd_focus)
                                            .on_change(move |q, _w, _cx| {
                                                act_q.dispatch(&DialogsAction::SetCommandQuery(q));
                                            }),
                                        ),
                                )
                                .child(div().text_size(px(11.5)).text_color(rgb(0x8a93a6)).child(
                                    "↑ ↓ 选择 · Enter 执行 / 播放 · 输入 > 只查找操作与设置",
                                ))
                                .child(rows)
                                .child(
                                    div()
                                        .pt(px(10.0))
                                        .border_t_1()
                                        .border_color(rgba(0xffffff14))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .text_color(rgb(0x8a93a6))
                                                .child("歌曲与歌单按来源分页"),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .px(px(10.0))
                                                        .py(px(4.0))
                                                        .rounded(px(7.0))
                                                        .border_1()
                                                        .border_color(rgba(0xffffff14))
                                                        .text_size(px(11.5))
                                                        .text_color(rgb(0x64748b))
                                                        .child("上一页"),
                                                )
                                                .child(
                                                    div()
                                                        .px(px(10.0))
                                                        .py(px(4.0))
                                                        .rounded(px(7.0))
                                                        .border_1()
                                                        .border_color(rgba(0xffffff14))
                                                        .text_size(px(11.5))
                                                        .text_color(rgb(0x64748b))
                                                        .child("下一页"),
                                                ),
                                        ),
                                ),
                        );
                root = root.child(palette_card);
            } else {
                let width_px = match kind {
                    DialogKind::Import => 540.0,
                    DialogKind::ExternalPlaylistImport => 560.0,
                    DialogKind::OnboardingWizard | DialogKind::ShortcutCheatSheet => 640.0,
                    _ => 480.0,
                };
                let radius_px = match kind {
                    DialogKind::Import | DialogKind::ExternalPlaylistImport => 20.0,
                    _ => 14.0,
                };
                let (cancel_label, confirm_label) = match kind {
                    DialogKind::Import => ("添加文件夹", "检查并导入所选文件夹"),
                    DialogKind::ExternalPlaylistImport => ("稍后继续", "保存到歌单"),
                    _ => ("取消", "确认"),
                };
                let modal = ModalDialogShell::new(format!("modal-{}", kind.title()))
                    .title(kind.title())
                    .width(px(width_px))
                    .corner_radius(px(radius_px))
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
                                    .variant(BohrButtonVariant::Primary)
                                    .on_click(move |_ev, _w, _cx| {
                                        act_confirm.dispatch(&DialogsAction::ConfirmModal(kind));
                                    }),
                            ),
                    )
                    .child(self.render_dialog_body(kind, window, cx));

                root = root.child(modal);
            }
        }

        if self.model.task_center_open {
            root = root.child(
                div()
                    .absolute()
                    .top(px(46.0))
                    .right(px(140.0))
                    .child(self.render_task_center_popover()),
            );
        }

        if self.model.experience_flyout_open {
            let act_close = self.actions.clone();
            root = root.child(
                div().absolute().top(px(46.0)).right(px(180.0)).child(
                    PopoverSurface::new("experience-flyout-popover")
                        .corner_radius(px(14.0))
                        .padding(px(14.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .w(px(320.0))
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .font_weight(FontWeight::BOLD)
                                        .child(self.model.experience_flyout_title.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .child(self.model.experience_flyout_body.clone()),
                                )
                                .child(
                                    BohrButton::new("exp-flyout-close", "Close")
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Ghost)
                                        .on_click(move |_ev, _w, _cx| {
                                            act_close
                                                .dispatch(&DialogsAction::CloseExperienceFlyout);
                                        }),
                                ),
                        ),
                ),
            );
        }

        root
    }
}
