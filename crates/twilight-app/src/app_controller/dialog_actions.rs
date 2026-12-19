use super::*;

impl TwilightDesktopApp {
    pub(super) fn handle_dialog_action(&mut self, action: DialogsAction, cx: &mut Context<Self>) {
        match action {
            DialogsAction::FileTags(action) => self.handle_file_tags(action, cx),
            DialogsAction::DismissModal if self.dialogs_host.read(cx).model.file_tags.is_some() => {
                self.handle_file_tags(twilight_pages::dialogs::file_tags::Action::Close, cx)
            }
            a @ (DialogsAction::Versions(_)
            | DialogsAction::AlbumRating(_)
            | DialogsAction::RetryPlaylistMigration
            | DialogsAction::ResolvePlaylistMigration { .. }
            | DialogsAction::RestorePlaylistMigration(_)
            | DialogsAction::M1Analytics(_)
            | DialogsAction::M1Curation(_)
            | DialogsAction::M1Maintenance(_)
            | DialogsAction::M1MusicMetadataSetupChoose(_)) => {
                self.handle_local_dialog_action(a, cx)
            }
            a @ (DialogsAction::WorkspaceName(_)
            | DialogsAction::WorkspaceSelect(_)
            | DialogsAction::WorkspaceDeleteReview(_)
            | DialogsAction::WorkspaceCancelRestore
            | DialogsAction::WorkspaceSave(_)
            | DialogsAction::WorkspaceRename
            | DialogsAction::WorkspaceDelete
            | DialogsAction::WorkspaceRestore(_)
            | DialogsAction::WorkspaceReload
            | DialogsAction::QueueUndo { .. }
            | DialogsAction::QueueHistoryTab(_)
            | DialogsAction::ToggleNavigationPage(_)
            | DialogsAction::MoveNavigationPage { .. }
            | DialogsAction::StepNavigationPage { .. }
            | DialogsAction::ResetNavigationPages
            | DialogsAction::SetCommandQuery(_)
            | DialogsAction::CommandCompositionStarted
            | DialogsAction::CommandCompositionUpdated(_)
            | DialogsAction::CommandCompositionEnded(_)
            | DialogsAction::CommandHover(_)
            | DialogsAction::CommandKey(_)
            | DialogsAction::CommandPage(_)
            | DialogsAction::CommandRetry
            | DialogsAction::ExecuteCommand(_)) => self.handle_window_dialog_action(a, cx),
            DialogsAction::ConfirmModal(kind) => match kind {
                DialogKind::NavigationPages => self.confirm_window_modal(kind, cx),
                DialogKind::QueueSavePlaylist => self.confirm_queue_save_playlist_modal(cx),
                DialogKind::ZoneCreate => self.confirm_zones_modal(cx),
                DialogKind::LoginDisclaimer => self.confirm_login_disclaimer_modal(cx),
                DialogKind::WorkshopDelete => self.confirm_workshop_delete_modal(cx),
                DialogKind::ZoneConnect
                | DialogKind::ZoneHandoff
                | DialogKind::ZoneRemove
                | DialogKind::SyncGroupComposer
                | DialogKind::SyncGroupDissolve => self.confirm_m13_zone_modal(kind, cx),
                DialogKind::Import
                | DialogKind::PlaylistAction
                | DialogKind::CreateAggregatePlaylist
                | DialogKind::ListeningStatsClear
                | DialogKind::TrackInfo
                | DialogKind::LibraryInbox
                | DialogKind::LibraryLoudness => self.confirm_local_modal(kind, cx),
                _ => self
                    .dialogs_host
                    .update(cx, |dh, _| dh.model.active_dialog = None),
            },
            DialogsAction::QueueAddToPlaylist(act) => self.handle_queue_add_to_playlist(act, cx),
            DialogsAction::NcmPlaylist(act) => self.handle_ncm_playlist(act, cx),
            DialogsAction::ZoneModal(act) => self.handle_zone_modal_action(act, cx),
            DialogsAction::CloseExperienceFlyout => self.close_experience_flyout(cx),
            DialogsAction::ExperienceFlyoutDispatch {
                plugin_id,
                experience_id,
                action_id,
                bind_key,
                value_json,
            } => self.dispatch_experience_flyout_action(
                plugin_id,
                experience_id,
                action_id,
                bind_key,
                value_json,
                cx,
            ),
            DialogsAction::RefreshExperienceFlyout => self.refresh_experience_flyout_command(cx),
            DialogsAction::SetPlaylistMoveTarget(value) => {
                self.dialogs_host.update(cx, |host, cx| {
                    host.model.playlist_move_target = value;
                    cx.notify();
                });
            }
            DialogsAction::SetInputText { dialog, value } => {
                self.dialogs_host.update(cx, |host, _| match dialog {
                    DialogKind::QueueSavePlaylist
                    | DialogKind::PlaylistAction
                    | DialogKind::CreateAggregatePlaylist => host.model.playlist_name_input = value,
                    DialogKind::AlbumMetadata => host.model.album_edit_title = value,
                    DialogKind::ZoneCreate
                    | DialogKind::ZoneConnect
                    | DialogKind::SyncGroupComposer => host.model.selected_zone_name = value,
                    _ => {}
                });
            }
            DialogsAction::DismissModal => {
                if self.dialogs_host.read(cx).model.active_dialog
                    == Some(DialogKind::QueueAddToPlaylist)
                    && !self.dismiss_queue_playlist(cx)
                {
                    return;
                }
                if self.dialogs_host.read(cx).model.active_dialog == Some(DialogKind::Import)
                    && self
                        .dialogs_host
                        .read(cx)
                        .model
                        .import_dialog
                        .choosing_folder
                {
                    return;
                }

                if self.dialogs_host.read(cx).model.active_dialog
                    == Some(DialogKind::ExternalPlaylistImport)
                {
                    self.close_importer(cx);
                    return;
                }
                if self.dialogs_host.read(cx).model.active_dialog == Some(DialogKind::MusicVersions)
                {
                    if self.close_embedded_versions(cx) {
                        return;
                    }
                    if self.versions.saving() {
                        return;
                    }
                    let back = self.versions.returns_to_release()
                        && self.dialogs_host.read(cx).model.album_rating.is_some();
                    self.versions.clear();
                    if back {
                        self.dialogs_host.update(cx, |host, cx| {
                            host.model.active_dialog = Some(DialogKind::AlbumMetadata);
                            cx.notify()
                        });
                        return;
                    }
                }
                if self.dialogs_host.read(cx).model.active_dialog == Some(DialogKind::TrackInfo) {
                    self.recording_personal.tags.clear();
                    self.recording_personal.scope = None;
                    self.dialogs_host
                        .update(cx, |host, _| host.track_exploration = None);
                }
                self.dismiss_rating_details(cx);
                if self.dialogs_host.read(cx).model.active_dialog
                    == Some(DialogKind::CommandPalette)
                {
                    self.palette_request += 1;
                    if let Some(cancel) = self.palette_cancel.take() {
                        cancel.store(true, std::sync::atomic::Ordering::Release);
                    }
                }

                if let Some(cancel) = self.workspace_cancel.take() {
                    cancel.store(true, std::sync::atomic::Ordering::Release);
                }
                self.workspace_request += 1;
                self.dialogs_host.update(cx, |host, _| {
                    host.model.queue_workspace.pending = false;
                    host.model.queue_workspace.restoring = false;
                });
                if self.dialogs_host.read(cx).model.navigation_editor.pending
                    || self.dialogs_host.read(cx).model.playlist_migration.pending
                {
                    return;
                }
                self.dismiss_album_dialog(cx);
                self.dismiss_manual_create();
                self.playlist_edit_target = None;
                if let Some(cancel) = self.playlist_create_cancel.take() {
                    cancel.store(true, std::sync::atomic::Ordering::Release);
                }
                if let Some(cancel) = self.ncm_playlist_cancel.take() {
                    cancel.store(true, std::sync::atomic::Ordering::Release);
                }
                self.ncm_playlist_draft = None;
                self.playlist_create_request += 1;
                self.dialogs_host.update(cx, |host, _| {
                    host.model.playlist_save_pending = false;
                    host.model.queue_save_pending = false;
                    host.model.queue_save_error.clear();
                });
                self.queue_save_epoch = self.queue_save_epoch.wrapping_add(1);
                self.playlist_create_tracks.clear();
                self.local_domain.reset_curation_modal_guards();
                self.dialogs_host.update(cx, |dh, _| {
                    dh.model.import_dialog.pending_commands.clear();
                    dh.model.track_info.pending_commands.clear();
                    dh.model.track_info.saving = false;
                    dh.model.active_dialog = None;
                });
            }
            DialogsAction::SetOnboardingStep(step) => {
                self.dialogs_host
                    .update(cx, |dh, _| dh.model.onboarding_step = step);
            }
            DialogsAction::ToggleTaskCenter => self.toggle_task_archive(cx),
            DialogsAction::MetadataConsent(enabled) => self.choose_metadata_consent(enabled, cx),
            DialogsAction::Archive(g, a) => self.archive_intent(g, a, cx),
            DialogsAction::ToggleDoNotDisturb => self.archive_dnd(cx),
            DialogsAction::ClearNotifications => {
                self.dialogs_host.update(cx, |dh, _| dh.model.tasks.clear());
            }
            _ => {}
        }
    }

    fn confirm_login_disclaimer_modal(&mut self, cx: &mut Context<Self>) {
        if let Ok(mut g) = self.shared.lock() {
            g.login.disclaimer_accepted = true;
        }
        self.dialogs_host.update(cx, |dh, cx| {
            if dh.model.active_dialog == Some(DialogKind::LoginDisclaimer) {
                dh.model.active_dialog = None;
            }
            cx.notify();
        });
        cx.notify();
    }

    fn confirm_workshop_delete_modal(&mut self, cx: &mut Context<Self>) {
        let (project_id, busy) = {
            let m = &self.dialogs_host.read(cx).model.workshop_delete;
            (m.project_id.clone(), m.busy)
        };
        if busy {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            self.dialogs_host.update(cx, |dh, cx| {
                dh.model.workshop_delete.error = "应用服务尚未就绪".into();
                cx.notify();
            });
            return;
        };
        let sanitized: String = project_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        if sanitized.trim_matches('-').is_empty() {
            self.dialogs_host.update(cx, |dh, cx| {
                dh.model.workshop_delete.error = "无效的工坊项目标识".into();
                cx.notify();
            });
            return;
        }
        let project_path = rt
            .app()
            .paths()
            .data_dir
            .join("theme-workshop")
            .join("projects")
            .join(format!("{sanitized}.json"));
        if project_path.exists()
            && let Err(err) = fs::remove_file(&project_path)
        {
            self.dialogs_host.update(cx, |dh, cx| {
                dh.model.workshop_delete.error = format!("删除工坊项目失败：{err}");
                cx.notify();
            });
            return;
        }
        self.dialogs_host.update(cx, |dh, cx| {
            dh.model.workshop_delete.busy = false;
            dh.model.workshop_delete.error.clear();
            if dh.model.active_dialog == Some(DialogKind::WorkshopDelete) {
                dh.model.active_dialog = None;
            }
            cx.notify();
        });
        self.hydrate_appearance_from_runtime(cx);
    }

    fn handle_zone_modal_action(
        &mut self,
        act: twilight_pages::dialogs::ZoneDialogAction,
        cx: &mut Context<Self>,
    ) {
        use twilight_pages::dialogs::ZoneDialogAction as A;
        self.dialogs_host.update(cx, |dh, cx| {
            let zm = &mut dh.model.zone_modal;
            zm.error.clear();
            match act {
                A::UpdateName(name) => {
                    dh.model.selected_zone_name = name;
                }
                A::UpdateInvitation(inv) => {
                    zm.invitation_input = inv;
                }
                A::PickSuggestion(name) => {
                    dh.model.selected_zone_name = name;
                }
                A::SelectHandoffTarget(tid) => {
                    zm.handoff_target_id = Some(tid);
                    zm.replace_confirmed = false;
                }
                A::ToggleReplace(val) => {
                    zm.replace_confirmed = val;
                }
                A::ToggleResume(val) => {
                    zm.resume_playback = val;
                }
                A::ToggleComposerMember(zid) => {
                    if let Some(pos) = zm.selected_member_ids.iter().position(|id| id == &zid) {
                        zm.selected_member_ids.remove(pos);
                    } else {
                        zm.selected_member_ids.push(zid);
                    }
                }
                A::SetComposerDelay(zid, ms) => {
                    zm.delays_ms.insert(zid, ms);
                }
                A::SelectComposerSource(zid) => {
                    zm.source_zone_id = Some(zid);
                }
            }
            cx.notify();
        });
    }

    fn confirm_m13_zone_modal(&mut self, kind: DialogKind, cx: &mut Context<Self>) {
        let (zm, name_input) = {
            let m = &self.dialogs_host.read(cx).model;
            (m.zone_modal.clone(), m.selected_zone_name.clone())
        };
        if zm.busy {
            return;
        }
        let dialog_state = match kind {
            DialogKind::ZoneConnect => {
                if let Err(err) = zm.validate_connect() {
                    self.dialogs_host.update(cx, |dh, cx| {
                        dh.model.zone_modal.attempted = true;
                        dh.model.zone_modal.error = err;
                        cx.notify();
                    });
                    return;
                }
                let zone_id = zm
                    .effective_target_zone()
                    .map(|z| z.id.clone())
                    .unwrap_or_else(|| zm.target_zone_id.clone());
                twilight_shell::hub_pages::ZoneDialogState::Connect {
                    zone_id,
                    invitation_input: zm.invitation_input.clone(),
                    attempted: true,
                    error: None,
                }
            }
            DialogKind::ZoneHandoff => {
                if let Err(err) = zm.validate_handoff() {
                    self.dialogs_host.update(cx, |dh, cx| {
                        dh.model.zone_modal.error = err;
                        cx.notify();
                    });
                    return;
                }
                let source_id = zm
                    .effective_target_zone()
                    .map(|z| z.id.clone())
                    .unwrap_or_else(|| zm.target_zone_id.clone());
                twilight_shell::hub_pages::ZoneDialogState::Handoff {
                    source_id,
                    target_id: zm.handoff_target_id.clone(),
                    replace_confirmed: zm.replace_confirmed,
                    resume_playback: zm.resume_playback,
                    error: None,
                }
            }
            DialogKind::ZoneRemove => {
                if let Err(err) = zm.validate_remove() {
                    self.dialogs_host.update(cx, |dh, cx| {
                        dh.model.zone_modal.error = err;
                        cx.notify();
                    });
                    return;
                }
                let zone_id = zm
                    .effective_target_zone()
                    .map(|z| z.id.clone())
                    .unwrap_or_else(|| zm.target_zone_id.clone());
                twilight_shell::hub_pages::ZoneDialogState::Remove {
                    zone_id,
                    error: None,
                }
            }
            DialogKind::SyncGroupComposer => match zm.validate_composer(&name_input) {
                Ok((final_name, src_id)) => {
                    twilight_shell::hub_pages::ZoneDialogState::ComposeGroup {
                        name_input: final_name,
                        selected_member_ids: zm.selected_member_ids.clone(),
                        delays_ms: zm.delays_ms.clone(),
                        source_zone_id: Some(src_id),
                        error: None,
                    }
                }
                Err(err) => {
                    self.dialogs_host.update(cx, |dh, cx| {
                        dh.model.zone_modal.error = err;
                        cx.notify();
                    });
                    return;
                }
            },
            DialogKind::SyncGroupDissolve => {
                let Some(group_id) =
                    zm.effective_target_group()
                        .map(|g| g.id.clone())
                        .or_else(|| {
                            (!zm.target_group_id.is_empty()).then(|| zm.target_group_id.clone())
                        })
                else {
                    self.dialogs_host.update(cx, |dh, cx| {
                        dh.model.zone_modal.error = "未找到目标同步组".into();
                        cx.notify();
                    });
                    return;
                };
                twilight_shell::hub_pages::ZoneDialogState::DissolveGroup {
                    group_id,
                    error: None,
                }
            }
            _ => return,
        };
        self.dialogs_host.update(cx, |dh, cx| {
            dh.model.zone_modal.error.clear();
            dh.model.active_dialog = None;
            cx.notify();
        });
        if let Ok(mut g) = self.shared.lock() {
            g.zones.active_dialog = Some(dialog_state);
        }
        self.handle_zones_action(twilight_shell::hub_pages::ZonesAction::SubmitZoneDialog, cx);
    }
}
