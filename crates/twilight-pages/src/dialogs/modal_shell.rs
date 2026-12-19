use super::*;

impl DialogKind {
    fn shell_dimensions(self) -> (f32, f32) {
        match self {
            Self::NcmPlaylist => (420., 20.),
            Self::WorkshopDelete => (420., 16.),
            Self::LoginDisclaimer => (480., 22.),
            Self::ListeningStatsClear => (500., 20.),
            Self::ExternalPlaylistImport => (560., 20.),
            Self::ZoneCreate
            | Self::ZoneConnect
            | Self::ZoneHandoff
            | Self::ZoneRemove
            | Self::SyncGroupDissolve => (560., 16.),
            Self::SyncGroupComposer => (640., 16.),
            Self::OnboardingWizard | Self::ShortcutCheatSheet => (640., 14.),
            _ => (480., 14.),
        }
    }
}

impl DialogsViewModel {
    fn modal_title(&self, kind: DialogKind, locale: UiLocale) -> String {
        match kind {
            DialogKind::NcmPlaylist => match self.ncm_playlist.mode {
                NcmPlaylistMode::Create => {
                    l(locale, "创建网易云歌单", "Create NetEase Playlist").into()
                }
                NcmPlaylistMode::Add => {
                    l(locale, "添加到网易云歌单", "Add to NetEase Playlist").into()
                }
            },
            DialogKind::LoginDisclaimer => l(locale, "免责声明", "Disclaimer").into(),
            DialogKind::WorkshopDelete => {
                let name = self.workshop_delete.project_name.trim();
                if name.is_empty() {
                    l(locale, "删除工坊项目？", "Delete Workshop Project?").into()
                } else if locale.is_en() {
                    format!("Delete \"{name}\"?")
                } else {
                    format!("删除「{name}」？")
                }
            }
            DialogKind::ZoneConnect => {
                let reconnect = self
                    .zone_modal
                    .effective_target_zone()
                    .and_then(|z| z.peer_name.as_ref())
                    .is_some();
                if reconnect {
                    l(locale, "重新连接输出桥", "Reconnect Output Bridge").into()
                } else {
                    l(locale, "连接输出桥", "Connect Output Bridge").into()
                }
            }
            DialogKind::ZoneHandoff => {
                l(locale, "接力到另一个声区", "Handoff to Another Zone").into()
            }
            DialogKind::ZoneRemove => {
                let name = self
                    .zone_modal
                    .effective_target_zone()
                    .map(|z| z.name.as_str())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| l(locale, "声区", "Zone"));
                if locale.is_en() {
                    format!("Remove \"{name}\"?")
                } else {
                    format!("移除「{name}」？")
                }
            }
            DialogKind::SyncGroupComposer => l(locale, "建立同步组", "Create Sync Group").into(),
            DialogKind::SyncGroupDissolve => {
                let name = self
                    .zone_modal
                    .effective_target_group()
                    .map(|g| g.name.as_str())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| l(locale, "同步组", "Sync Group"));
                if locale.is_en() {
                    format!("Dissolve \"{name}\"?")
                } else {
                    format!("解除「{name}」？")
                }
            }
            _ => kind.localized_title(locale).into(),
        }
    }

    fn modal_subtitle(&self, kind: DialogKind, locale: UiLocale) -> Option<String> {
        match kind {
            DialogKind::LoginDisclaimer => {
                let pname = self.login_disclaimer.provider_name.trim();
                (!pname.is_empty()).then(|| {
                    if locale.is_en() {
                        format!("Sign in to {pname}")
                    } else {
                        format!("登录 {pname}")
                    }
                })
            }
            _ => None,
        }
    }

    fn single_close_footer(&self, kind: DialogKind) -> bool {
        matches!(
            kind,
            DialogKind::ShortcutCheatSheet | DialogKind::OnboardingWizard
        ) || (kind == DialogKind::NcmPlaylist && self.ncm_playlist.mode == NcmPlaylistMode::Add)
            || (kind == DialogKind::AlbumMetadata && self.album_rating.is_none())
    }

    fn button_labels(
        &self,
        kind: DialogKind,
        locale: UiLocale,
        single_close_footer: bool,
    ) -> (&'static str, &'static str) {
        match kind {
            DialogKind::NcmPlaylist => (
                l(locale, "取消", "Cancel"),
                if self.ncm_playlist.create_completed {
                    if self.ncm_playlist.create_busy {
                        l(locale, "添加中…", "Adding…")
                    } else {
                        l(locale, "重试添加歌曲", "Retry Adding Tracks")
                    }
                } else if self.ncm_playlist.create_busy {
                    l(locale, "创建中…", "Creating…")
                } else {
                    l(locale, "创建", "Create")
                },
            ),
            DialogKind::LoginDisclaimer => (
                l(locale, "取消", "Cancel"),
                l(locale, "同意并继续", "Agree & Continue"),
            ),
            DialogKind::WorkshopDelete => (
                l(locale, "取消", "Cancel"),
                if self.workshop_delete.busy {
                    l(locale, "正在删除…", "Deleting…")
                } else {
                    l(locale, "删除编辑项目", "Delete Project")
                },
            ),
            DialogKind::ZoneCreate => {
                let valid_inv =
                    parse_bridge_invitation_preview(&self.zone_modal.invitation_input).valid;
                (
                    l(locale, "取消", "Cancel"),
                    if self.zone_modal.busy {
                        l(locale, "正在创建", "Creating")
                    } else if valid_inv {
                        l(locale, "创建并连接", "Create & Connect")
                    } else {
                        l(locale, "创建", "Create")
                    },
                )
            }
            DialogKind::ZoneConnect => {
                let reconnect = self
                    .zone_modal
                    .effective_target_zone()
                    .and_then(|z| z.peer_name.as_ref())
                    .is_some();
                (
                    l(locale, "取消", "Cancel"),
                    if self.zone_modal.busy {
                        l(locale, "正在连接", "Connecting")
                    } else if reconnect {
                        l(locale, "重新连接", "Reconnect")
                    } else {
                        l(locale, "连接", "Connect")
                    },
                )
            }
            DialogKind::ZoneHandoff => (
                l(locale, "取消", "Cancel"),
                if self.zone_modal.busy {
                    l(locale, "正在接力", "Handing Off")
                } else {
                    l(locale, "接力", "Handoff")
                },
            ),
            DialogKind::ZoneRemove => (
                l(locale, "取消", "Cancel"),
                if self.zone_modal.busy {
                    l(locale, "正在移除", "Removing")
                } else {
                    l(locale, "移除", "Remove")
                },
            ),
            DialogKind::SyncGroupComposer => (
                l(locale, "取消", "Cancel"),
                if self.zone_modal.busy {
                    l(locale, "正在建立", "Creating")
                } else {
                    l(locale, "建立同步组", "Create Sync Group")
                },
            ),
            DialogKind::SyncGroupDissolve => (
                l(locale, "取消", "Cancel"),
                if self.zone_modal.busy {
                    l(locale, "正在解除", "Dissolving")
                } else {
                    l(locale, "停止并解除", "Stop & Dissolve")
                },
            ),
            DialogKind::ExternalPlaylistImport => (
                l(locale, "关闭", "Close"),
                l(locale, "保存到歌单", "Save to Playlist"),
            ),
            DialogKind::ListeningStatsClear => (
                l(locale, "取消", "Cancel"),
                if self.analytics_clear.preset == analytics_clear::ClearPreset::All {
                    l(locale, "确认清除全部数据", "Confirm Clear All Data")
                } else {
                    l(locale, "确认清除", "Confirm Clear")
                },
            ),
            _ if single_close_footer => (l(locale, "关闭", "Close"), ""),
            _ => (l(locale, "取消", "Cancel"), l(locale, "确认", "Confirm")),
        }
    }

    fn cancel_disabled(&self, kind: DialogKind) -> bool {
        match kind {
            DialogKind::NcmPlaylist => self.ncm_playlist.create_busy || self.ncm_playlist.add_busy,
            DialogKind::WorkshopDelete => self.workshop_delete.busy,
            DialogKind::ZoneCreate
            | DialogKind::ZoneConnect
            | DialogKind::ZoneHandoff
            | DialogKind::ZoneRemove
            | DialogKind::SyncGroupComposer
            | DialogKind::SyncGroupDissolve => self.zone_modal.busy,
            _ => false,
        }
    }

    fn confirm_disabled(&self, kind: DialogKind) -> bool {
        match kind {
            DialogKind::ListeningStatsClear => {
                self.analytics_clear.busy || !self.analytics_clear.can_clear()
            }
            DialogKind::NcmPlaylist => {
                self.ncm_playlist.create_busy || self.ncm_playlist.new_name.trim().is_empty()
            }
            DialogKind::WorkshopDelete => self.workshop_delete.busy,
            DialogKind::ZoneCreate => {
                self.zone_modal.busy
                    || self
                        .zone_modal
                        .validate_create(&self.selected_zone_name)
                        .is_err()
            }
            DialogKind::ZoneConnect => {
                self.zone_modal.busy || self.zone_modal.validate_connect().is_err()
            }
            DialogKind::ZoneHandoff => {
                self.zone_modal.busy || self.zone_modal.validate_handoff().is_err()
            }
            DialogKind::ZoneRemove => {
                self.zone_modal.busy || self.zone_modal.validate_remove().is_err()
            }
            DialogKind::SyncGroupComposer => {
                self.zone_modal.busy
                    || self
                        .zone_modal
                        .validate_composer(&self.selected_zone_name)
                        .is_err()
            }
            DialogKind::SyncGroupDissolve => {
                self.zone_modal.busy || self.zone_modal.effective_target_group().is_none()
            }
            DialogKind::ExternalPlaylistImport => {
                self.playlist_save_pending
                    || (self.external_playlist_input.trim().is_empty()
                        && self.playlist_name_input.trim().is_empty())
            }
            _ => self.playlist_save_pending,
        }
    }
}

impl DialogsHostView {
    pub(super) fn render_standard_modal(
        &self,
        kind: DialogKind,
        body: AnyElement,
        cx: &App,
    ) -> ModalDialogShell {
        let act_dismiss = self.actions.clone();
        let act_cancel = self.actions.clone();
        let act_confirm = self.actions.clone();
        let locale = ActiveLocaleState::current(cx);
        let (width_px, radius_px) = kind.shell_dimensions();
        let title_str = self.model.modal_title(kind, locale);
        let subtitle_str = self.model.modal_subtitle(kind, locale);
        let single_close_footer = self.model.single_close_footer(kind);
        let (cancel_label, confirm_label) =
            self.model.button_labels(kind, locale, single_close_footer);
        let cancel_disabled = self.model.cancel_disabled(kind);
        let confirm_disabled = self.model.confirm_disabled(kind);
        let confirm_variant = if matches!(
            kind,
            DialogKind::WorkshopDelete
                | DialogKind::ZoneRemove
                | DialogKind::SyncGroupDissolve
                | DialogKind::ListeningStatsClear
        ) {
            BohrButtonVariant::Danger
        } else {
            BohrButtonVariant::Primary
        };
        let mut footer = div().flex().flex_row().justify_end().gap(px(8.0)).child(
            BohrButton::new("dlg-cancel", cancel_label)
                .disabled(cancel_disabled)
                .size(BohrButtonSize::Md)
                .variant(BohrButtonVariant::Secondary)
                .on_click(move |_ev, _w, _cx| {
                    act_cancel.dispatch(&DialogsAction::DismissModal);
                }),
        );
        if !single_close_footer {
            footer = footer.child(
                BohrButton::new("dlg-confirm", confirm_label)
                    .disabled(confirm_disabled)
                    .size(BohrButtonSize::Md)
                    .variant(confirm_variant)
                    .on_click(move |_ev, _w, _cx| {
                        if kind == DialogKind::NcmPlaylist {
                            act_confirm.dispatch(&DialogsAction::NcmPlaylist(
                                NcmPlaylistAction::ConfirmCreate,
                            ));
                        } else {
                            act_confirm.dispatch(&DialogsAction::ConfirmModal(kind));
                        }
                    }),
            );
        }
        let mut modal = ModalDialogShell::new(format!("modal-{}", kind.title()))
            .motion(self.motion.planes())
            .title(title_str)
            .width(px(width_px))
            .corner_radius(px(radius_px))
            .close_on_backdrop(!cancel_disabled)
            .on_dismiss(move |_w, _cx| {
                if !cancel_disabled {
                    act_dismiss.dispatch(&DialogsAction::DismissModal);
                }
            })
            .footer(footer);
        if let Some(sub) = subtitle_str {
            modal = modal.subtitle(sub);
        }
        modal.child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zone_creation_checks_the_draft_and_blocks_dismissal_while_busy() {
        let mut model = DialogsViewModel::default();
        let kind = DialogKind::ZoneCreate;
        assert!(model.confirm_disabled(kind));
        model.selected_zone_name = "Studio".into();
        assert!(!model.confirm_disabled(kind));
        assert!(!model.cancel_disabled(kind));
        model.zone_modal.busy = true;
        assert!(model.confirm_disabled(kind));
        assert!(model.cancel_disabled(kind));
        assert!(!model.cancel_disabled(DialogKind::LoginDisclaimer));
    }

    #[test]
    fn ncm_retry_and_add_modes_keep_distinct_footers() {
        let mut model = DialogsViewModel::default();
        let kind = DialogKind::NcmPlaylist;
        assert!(model.single_close_footer(kind));
        model.ncm_playlist.mode = NcmPlaylistMode::Create;
        model.ncm_playlist.new_name = "Favorites".into();
        model.ncm_playlist.create_completed = true;
        assert!(!model.single_close_footer(kind));
        assert_eq!(
            model.button_labels(kind, UiLocale::EnUs, false).1,
            "Retry Adding Tracks"
        );
        model.ncm_playlist.create_busy = true;
        assert_eq!(
            model.button_labels(kind, UiLocale::ZhCn, false).1,
            "添加中…"
        );
        assert!(model.confirm_disabled(kind));
        assert!(model.cancel_disabled(kind));
        model.ncm_playlist.create_busy = false;
        model.ncm_playlist.mode = NcmPlaylistMode::Add;
        assert!(model.single_close_footer(kind));
        assert!(!model.cancel_disabled(kind));
        model.ncm_playlist.add_busy = true;
        assert!(model.cancel_disabled(kind));
    }
}
