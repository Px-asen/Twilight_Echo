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
use twilight_ui::{
    BohrButton, BohrButtonSize, BohrButtonVariant, BohrInput, BohrSwitch, ModalDialogShell,
    PopoverSurface, SearchField,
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
            Self::OnboardingWizard => "Welcome to Twilight Echo",
            Self::CommandPalette => "Command Palette",
            Self::ShortcutCheatSheet => "Keyboard Shortcuts",
            Self::QueueWorkspace => "Queue Sessions Workspace",
            Self::QueueAddToPlaylist => "Add to Playlist",
            Self::QueueSavePlaylist => "Save Queue as Playlist",
            Self::MusicMetadataSetup => "Metadata Providers Setup",
            Self::AlbumMetadata => "Edit Album Metadata",
            Self::TrackInfo => "Track Info & Tag Editor",
            Self::Import => "Import Music Library",
            Self::ExternalPlaylistImport => "Import External Playlist",
            Self::LibraryInbox => "Library Staging Inbox",
            Self::LibraryLoudness => "ReplayGain Loudness Analysis",
            Self::PlaylistAction => "Playlist Action",
            Self::CreateAggregatePlaylist => "Create Smart Playlist",
            Self::NcmPlaylist => "Cloud Playlist Options",
            Self::NavigationPages => "Customize Sidebar Pages",
            Self::ListeningStatsClear => "Clear Listening Statistics",
            Self::LoginDisclaimer => "Streaming Login Terms",
            Self::WorkshopDelete => "Delete Workshop Project",
            Self::ZoneCreate => "Create Audio Zone",
            Self::ZoneConnect => "Connect Audio Zone",
            Self::ZoneHandoff => "Handoff Playback",
            Self::ZoneRemove => "Remove Audio Zone",
            Self::SyncGroupComposer => "Compose Multi-Room Sync Group",
            Self::SyncGroupDissolve => "Dissolve Sync Group",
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
                    .gap(px(4.0))
                    .max_h(px(300.0))
                    .overflow_y_scroll();
                for item in hits.iter().take(10) {
                    let cmd_id = item.id.clone();
                    let act_exec = self.actions.clone();
                    let group_tag = match item.group {
                        CommandPaletteGroup::Operation => "CMD",
                        CommandPaletteGroup::Song => "SONG",
                        CommandPaletteGroup::Playlist => "LIST",
                        CommandPaletteGroup::Settings => "SET",
                    };
                    rows = rows.child(
                        div()
                            .id(SharedString::from(format!("cmd-hit-{}", item.id)))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(8.0))
                            .bg(rgba(0xffffff0a))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                act_exec.dispatch(&DialogsAction::ExecuteCommand(cmd_id.clone()));
                            })
                            .child(item.title.clone())
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(rgb(0x94a3b8))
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
                            .track_focus(cmd_focus)
                            .on_change(move |q, _w, _cx| {
                                act_q.dispatch(&DialogsAction::SetCommandQuery(q));
                            }),
                    )
                    .child(rows)
                    .into_any_element()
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
            DialogKind::Import
            | DialogKind::ExternalPlaylistImport
            | DialogKind::PlaylistAction
            | DialogKind::CreateAggregatePlaylist
            | DialogKind::AlbumMetadata
            | DialogKind::ZoneCreate
            | DialogKind::ZoneConnect
            | DialogKind::SyncGroupComposer => {
                let val = match kind {
                    DialogKind::ExternalPlaylistImport => {
                        self.model.external_playlist_input.clone()
                    }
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
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rgb(0x94a3b8))
                            .child(format!(
                                "Folders staged: {}",
                                self.model.import_folders.len()
                            )),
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
        let mut rows = div()
            .id("tc-rows-scroll")
            .flex()
            .flex_col()
            .gap(px(6.0))
            .max_h(px(280.0))
            .overflow_y_scroll();
        for task in &self.model.tasks {
            rows = rows.child(
                div()
                    .p(px(8.0))
                    .rounded(px(8.0))
                    .bg(rgba(0xffffff0a))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(task.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(rgb(0x94a3b8))
                            .child(task.detail.clone()),
                    ),
            );
        }

        PopoverSurface::new("task-center-popover")
            .corner_radius(px(14.0))
            .padding(px(14.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(340.0))
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(div().font_weight(FontWeight::BOLD).child("Tasks & Notices"))
                            .child(
                                BohrSwitch::new("tc-dnd", self.model.do_not_disturb).on_toggle(
                                    move |_v, _w, _cx| {
                                        act_dnd.dispatch(&DialogsAction::ToggleDoNotDisturb);
                                    },
                                ),
                            ),
                    )
                    .child(rows)
                    .child(
                        BohrButton::new("tc-clear", "Clear")
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Ghost)
                            .on_click(move |_ev, _w, _cx| {
                                act_clr.dispatch(&DialogsAction::ClearNotifications);
                            }),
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
            let width_px = match kind {
                DialogKind::CommandPalette => 560.0,
                DialogKind::OnboardingWizard | DialogKind::ShortcutCheatSheet => 640.0,
                _ => 480.0,
            };
            let modal = ModalDialogShell::new(format!("modal-{}", kind.title()))
                .title(kind.title())
                .width(px(width_px))
                .corner_radius(px(8.0))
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
                            BohrButton::new("dlg-cancel", "Close")
                                .size(BohrButtonSize::Md)
                                .variant(BohrButtonVariant::Secondary)
                                .on_click(move |_ev, _w, _cx| {
                                    act_cancel.dispatch(&DialogsAction::DismissModal);
                                }),
                        )
                        .child(
                            BohrButton::new("dlg-confirm", "Confirm")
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
