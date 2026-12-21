use super::*;

impl Render for DialogsHostView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let opening_palette = self.update_palette_focus(window, cx);
        self.update_modal_motion(window, cx);
        if self.model.active_dialog == Some(DialogKind::OnboardingWizard)
            && let Some(model) = &self.model.onboarding
        {
            return div()
                .size_full()
                .child(onboarding::render(model, &self.actions, window, cx));
        }
        let mut root = div().relative().size_full();
        if let Some(leaving) = self.motion.leaving() {
            root = root.child(leaving);
        }
        if let Some(kind) = self.model.active_dialog {
            if kind == DialogKind::MusicVersions {
                if self.model.versions.embedded
                    == Some(crate::version_manager::EmbeddedHost::TrackInfo)
                {
                    return root.child(track_info::render_versions(self, window, cx));
                }
                if self.model.versions.embedded
                    == Some(crate::version_manager::EmbeddedHost::LibraryInbox)
                {
                    return root.child(maintenance::render_modal(
                        self,
                        DialogKind::LibraryInbox,
                        window,
                        cx,
                    ));
                }
            }
            root = self.render_active_dialog(root, kind, opening_palette, window, cx);
        }
        if let Some(planes) = self.motion.grouped_planes() {
            root = div().relative().size_full().child(planes.composite(root));
        }
        root = self.render_task_center(root, window, cx);
        self.flyout_motion.update(
            self.model.experience_flyout_open,
            self.motion_tier,
            window,
            cx,
        );
        if self.model.experience_flyout_open {
            root = root.child(self.render_experience_flyout(window, cx));
        } else {
            root = root.children(self.flyout_motion.departure());
            let was_open = window.use_keyed_state("experience-flyout-was-open", cx, |_, _| false);
            if *was_open.read(cx) {
                was_open.update(cx, |v, _| *v = false);
            }
        }

        if self.model.metadata_consent.visible {
            root = root.child(metadata_consent::render(self, window, cx));
        }
        if let Some(editor) = self.model.file_tags.as_ref() {
            root = root.child(file_tags::render(editor, &self.actions, window, cx));
        }
        root
    }
}

impl DialogsHostView {
    fn update_palette_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let open = self.model.active_dialog == Some(DialogKind::CommandPalette);
        let opening_palette = open && !self.command_was_open;
        if opening_palette {
            self.command_opener = window.focused(cx);
        }
        if !open && self.command_was_open {
            // A command may transfer focus to a second modal. Normal dismissal
            // returns focus only when the original control is still mounted.
            if let Some(f) = self
                .command_opener
                .take()
                .filter(|f| self.model.active_dialog.is_none() && f.is_rendered(window))
            {
                window.focus(&f, cx);
            }
        }
        self.command_was_open = open;
        opening_palette
    }

    fn update_modal_motion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = match self.model.active_dialog {
            Some(DialogKind::TrackInfo) => Some("track-info"),
            Some(DialogKind::QueueWorkspace) => Some("queue-workspace"),
            Some(DialogKind::QueueAddToPlaylist) => Some("queue-playlist"),
            Some(DialogKind::LibraryLoudness) => Some("library-loudness"),
            Some(DialogKind::LibraryInbox) => Some("library-inbox"),
            Some(
                kind @ (DialogKind::ZoneCreate
                | DialogKind::ZoneConnect
                | DialogKind::ZoneHandoff
                | DialogKind::ZoneRemove
                | DialogKind::SyncGroupComposer
                | DialogKind::SyncGroupDissolve),
            ) => Some(kind.title()),
            Some(DialogKind::PlaylistAction) => match self.model.playlist_dialog_mode {
                PlaylistDialogMode::Create | PlaylistDialogMode::CreateAlbum => {
                    Some("create-playlist")
                }
                PlaylistDialogMode::Move
                | PlaylistDialogMode::Rename
                | PlaylistDialogMode::Copy => Some("playlist-action"),
                _ => None,
            },
            _ => None,
        };
        if target.is_none() && self.model.active_dialog.is_some() {
            self.motion.reset();
        }
        if target.is_some() || self.motion.mounted() {
            self.motion.update(
                target,
                self.motion_tier,
                self.motion_focus_fallback.as_ref(),
                window,
                cx,
            );
        }
        if self.model.active_dialog == Some(DialogKind::TrackInfo)
            && self.track_info_focus_generation != self.model.track_info.metadata.review.generation
        {
            self.track_info_focus_generation = self.model.track_info.metadata.review.generation;
            if !self.track_info_resume_versions {
                self.track_info_return_focus = window.focused(cx);
            }
        }
    }

    fn render_task_center(
        &mut self,
        mut root: gpui::Div,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let center_open = self.model.task_center_open;
        if center_open && !self.center_was_open {
            self.center_pointer_opened = !window.last_input_was_keyboard();
            self.center_opener = window.focused(cx);
            self.center_motion
                .popover_origin(self.center_origin.map(px));
        }
        self.center_was_open = center_open;
        let body = center_open.then(|| task_archive::panel(self, window, cx));
        let effect = twilight_ui::presence_motion::Effect::Popover;
        let timing = twilight_ui::presence_motion::Timing::new(
            if self.center_pointer_opened {
                self.motion_tier
            } else {
                0
            },
            effect,
            window,
            cx,
        );
        if let Some(panel) = self.center_motion.render(
            "task-center",
            body,
            effect,
            timing,
            None,
            self.center_opener.as_ref(),
            window,
            cx,
        ) {
            root = root.child(
                div()
                    .absolute()
                    .top(px(52.))
                    .right(px(16.))
                    .w(px(
                        (window.viewport_size().width.as_f32() - 32.).clamp(160., 392.)
                    ))
                    .child(panel),
            );
        }
        root
    }

    fn render_active_dialog(
        &mut self,
        mut root: gpui::Div,
        kind: DialogKind,
        opening_palette: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        // Dedicated views own their chrome. Only the remaining bodies use the shared shell.
        let body = match kind {
            DialogKind::MusicVersions => {
                if self.model.versions.from_release
                    && let Some(rating) = &self.model.album_rating
                {
                    root = root.child(crate::album_rating::dialog(
                        rating,
                        &self.model.album_rating_title,
                        &self.model.release_browser,
                        false,
                        &self.actions,
                        window,
                        cx,
                    ));
                }
                return root.child(crate::version_manager::render(
                    &self.model.versions,
                    &self.actions,
                    window,
                    cx,
                ));
            }
            DialogKind::AlbumMetadata => {
                if let Some(rating) = &self.model.album_rating {
                    return root.child(crate::album_rating::dialog(
                        rating,
                        &self.model.album_rating_title,
                        &self.model.release_browser,
                        true,
                        &self.actions,
                        window,
                        cx,
                    ));
                }
                self.render_album_metadata_fallback(cx)
            }
            DialogKind::ExternalPlaylistImport => {
                if let Some(view) = &self.external_import {
                    return root.child(view.clone());
                }
                self.render_external_playlist_import_fallback(window, cx)
            }
            DialogKind::CreateAggregatePlaylist => {
                return root.child(crate::playlist_shelf::create_dialog(self, window, cx));
            }
            DialogKind::QueueAddToPlaylist => {
                return root.child(queue_playlist::render(self, window, cx));
            }
            DialogKind::QueueSavePlaylist => {
                return root.child(queue_save::render(self, window, cx));
            }
            DialogKind::PlaylistAction => {
                return root.child(
                    if self.model.playlist_dialog_mode == PlaylistDialogMode::CreateLibrary {
                        crate::playlist_shelf::create_library_dialog(self, window, cx)
                    } else {
                        self.render_playlist_dialog(window, cx)
                    },
                );
            }
            DialogKind::QueueWorkspace => {
                return root.child(crate::queue_workspace::render_with_motion(
                    self.motion.planes(),
                    self.motion_tier,
                    &self.model.queue_workspace,
                    &self.actions,
                    window,
                    cx,
                ));
            }
            DialogKind::PlaylistMigration => {
                return root.child(crate::playlist_migration_dialog::render(
                    &self.model.playlist_migration,
                    &self.actions,
                    window,
                    cx,
                ));
            }
            DialogKind::NavigationPages => {
                return root.child(crate::navigation_editor::render_with_motion(
                    &self.model.navigation_editor,
                    &self.actions,
                    window,
                    cx,
                    self.motion_tier,
                ));
            }
            DialogKind::MusicMetadataSetup => {
                return root.child(metadata_setup::render_card(self, window, cx, true));
            }
            DialogKind::TrackInfo | DialogKind::LibraryInbox | DialogKind::LibraryLoudness => {
                let layer = div()
                    .absolute()
                    .inset_0()
                    .when(self.model.file_tags.is_some(), |parent| parent.invisible());
                let content = if kind == DialogKind::TrackInfo {
                    let view = track_info::render_modal(self, window, cx);
                    self.track_info_resume_versions = false;
                    view
                } else {
                    maintenance::render_modal(self, kind, window, cx)
                };
                return root.child(layer.child(content));
            }
            DialogKind::Import => return root.child(import_dialog::render_modal(self, window, cx)),
            DialogKind::CommandPalette => {
                return root.child(crate::command_palette::render(
                    &self.model.command_palette,
                    &self.model.command_query,
                    &self.actions,
                    self.command_scroll.clone(),
                    opening_palette,
                    self.motion_tier,
                    window,
                    cx,
                ));
            }
            DialogKind::ShortcutCheatSheet => self.render_shortcut_cheat_sheet(cx),
            DialogKind::ListeningStatsClear => analytics_clear::render(self, window, cx),
            DialogKind::NcmPlaylist => self.render_ncm_playlist(window, cx),
            DialogKind::LoginDisclaimer => self.render_login_disclaimer(cx),
            DialogKind::WorkshopDelete => self.render_workshop_delete(cx),
            DialogKind::ZoneCreate => self.render_zone_create(window, cx),
            DialogKind::ZoneConnect => self.render_zone_connect(window, cx),
            DialogKind::ZoneHandoff => self.render_zone_handoff(cx),
            DialogKind::ZoneRemove => self.render_zone_remove(cx),
            DialogKind::SyncGroupComposer => self.render_sync_group_composer(window, cx),
            DialogKind::SyncGroupDissolve => self.render_sync_group_dissolve(cx),
            DialogKind::OnboardingWizard => self.render_onboarding_fallback(cx),
        };
        root.child(self.render_standard_modal(kind, body, cx))
    }
}
