//! Album header actions capture one ordered library query; scrolling never changes their scope.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use twilight_core::twilight_db::{
    album_actions::{AlbumMembers, FavoriteSummary},
    library::get_browse_revision,
};

fn describe_error(error: twilight_core::twilight_db::DbError) -> String {
    use twilight_core::twilight_db::DbError;
    match error {
        DbError::StaleRevision { .. } => "曲库或曲序已变化。请刷新专辑后重试。".into(),
        DbError::InvalidArgument(message) => message,
        DbError::Sqlite(error) => format!("曲库读写失败：{error}"),
        other => other.to_string(),
    }
}

#[derive(Debug, Clone)]
pub enum AlbumEvent {
    Summary(u64, Result<FavoriteSummary, String>),
    Favorite(u64, Result<(bool, usize), String>),
    Playlist(u64, Result<usize, String>),
}

#[derive(Default)]
pub(super) struct AlbumActionState {
    generation: u64,
    cancel: Option<Arc<AtomicBool>>,
    lease: Option<Arc<AlbumMembers>>,
    dialog_revision: Option<i64>,
}

impl AlbumActionState {
    pub(super) fn count(&self) -> usize {
        self.lease.as_ref().map_or(0, |lease| lease.ids.len())
    }

    fn invalidate(&mut self) {
        if let Some(flag) = self.cancel.take() {
            flag.store(true, Ordering::Release);
        }
        self.generation += 1;
    }
    fn begin(&mut self) -> (u64, Arc<AtomicBool>) {
        self.invalidate();
        let flag = Arc::new(AtomicBool::new(false));
        self.cancel = Some(flag.clone());
        (self.generation, flag)
    }
}

impl Drop for AlbumActionState {
    fn drop(&mut self) {
        self.invalidate();
    }
}

impl TwilightDesktopApp {
    pub(super) fn invalidate_album_actions(&mut self, cx: &mut Context<Self>) {
        self.album_actions.invalidate();
        self.album_actions.lease = None;
        if self.album_actions.dialog_revision.take().is_some() {
            self.dialogs_host.update(cx, |host, cx| {
                if host.model.active_dialog == Some(DialogKind::PlaylistAction)
                    && host.model.playlist_dialog_mode == PlaylistDialogMode::CreateAlbum
                {
                    host.model.active_dialog = None;
                    host.model.playlist_save_pending = false;
                    cx.notify();
                }
            });
        }
        self.local_pages.update(cx, |v, _| {
            v.model.album_action_pending = false;
            v.model.album_all_favorited = None;
            v.model.album_action_message = None;
            v.model.album_action_error = false;
        });
    }

    pub(super) fn refresh_album_actions(&mut self, cx: &mut Context<Self>) {
        self.invalidate_album_actions(cx);
        if self.is_tour_mode
            || self.local_pages.read(cx).model.detail_section != LibraryDetailSection::AlbumDetail
        {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let Some(lease) = self.library_view.as_ref().and_then(|view| {
            let view = view.lock().ok()?;
            let (ids, versions) = view.collection_queue()?;
            Some(Arc::new(AlbumMembers {
                ids: ids.into(),
                versions: versions.clone(),
                history_revision: view.history_revision(),
                library_revision: view.revision(),
            }))
        }) else {
            return;
        };
        self.album_actions.lease = Some(lease.clone());
        let (req, cancel) = self.album_actions.begin();
        let events = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result =
                tokio::task::spawn_blocking(move || lease.summarize(rt.app().db(), &cancel))
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r.map_err(describe_error));
            push_event(
                &events,
                AppEvent::AlbumAction(AlbumEvent::Summary(req, result)),
            );
        })
        .detach();
    }

    fn album_message(&mut self, message: String, error: bool, cx: &mut Context<Self>) {
        self.local_pages.update(cx, |v, cx| {
            v.model.album_action_message = Some(message);
            v.model.album_action_error = error;
            cx.notify();
        });
    }

    fn album_selection(&self, cx: &Context<Self>) -> Option<Arc<AlbumMembers>> {
        let model = &self.local_pages.read(cx).model;
        if model.detail_section != LibraryDetailSection::AlbumDetail || model.album_action_pending {
            return None;
        }
        self.album_actions
            .lease
            .clone()
            .filter(|s| !s.ids.is_empty())
    }

    pub(super) fn toggle_album_favorites(&mut self, cx: &mut Context<Self>) {
        let Some(lease) = self.album_selection(cx) else {
            return;
        };
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let Ok(revision) = get_browse_revision(rt.app().db(), "playlists")
            .map_err(|e| self.album_message(e.to_string(), true, cx))
        else {
            return;
        };
        let (req, cancel) = self.album_actions.begin();
        let events = self.event_queue.clone();
        self.local_pages.update(cx, |v, cx| {
            v.model.album_action_pending = true;
            v.model.album_action_message = None;
            v.model.album_action_error = false;
            cx.notify();
        });
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                lease.toggle_favorites(rt.app().db(), revision, &cancel)
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(describe_error));
            push_event(
                &events,
                AppEvent::AlbumAction(AlbumEvent::Favorite(req, result)),
            );
        })
        .detach();
    }

    pub(super) fn open_album_playlist(&mut self, cx: &mut Context<Self>) {
        if self.album_selection(cx).is_none() {
            return;
        }
        let Some(rt) = self.runtime.as_ref() else {
            return;
        };
        match get_browse_revision(rt.app().db(), "playlists") {
            Ok(stamp) => self.album_actions.dialog_revision = Some(stamp),
            Err(e) => {
                self.album_message(e.to_string(), true, cx);
                return;
            }
        }
        self.dialogs_host.update(cx, |h, cx| {
            h.model.active_dialog = Some(DialogKind::PlaylistAction);
            h.model.playlist_dialog_mode = PlaylistDialogMode::CreateAlbum;
            h.model.playlist_name_input.clear();
            h.model.playlist_dialog_error.clear();
            h.model.playlist_save_pending = false;
            cx.notify();
        });
    }

    pub(super) fn dismiss_album_dialog(&mut self, cx: &mut Context<Self>) {
        if self.album_actions.dialog_revision.take().is_some()
            && self.dialogs_host.read(cx).model.playlist_save_pending
        {
            self.album_actions.invalidate();
            self.local_pages.update(cx, |v, cx| {
                v.model.album_action_pending = false;
                cx.notify();
            });
        }
    }

    pub(super) fn commit_album_playlist(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(lease) = self.album_selection(cx) else {
            return;
        };
        let Some(revision) = self.album_actions.dialog_revision else {
            return;
        };
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let (req, cancel) = self.album_actions.begin();
        self.dialogs_host.update(cx, |h, cx| {
            h.model.playlist_save_pending = true;
            h.model.playlist_dialog_error.clear();
            cx.notify();
        });
        self.local_pages.update(cx, |v, cx| {
            v.model.album_action_pending = true;
            cx.notify();
        });
        let events = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                lease.create_playlist(rt.app().db(), &name, revision, &cancel)
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map(|(_, added)| added).map_err(describe_error));
            push_event(
                &events,
                AppEvent::AlbumAction(AlbumEvent::Playlist(req, result)),
            );
        })
        .detach();
    }

    pub(super) fn finish_album_action(&mut self, event: AlbumEvent, cx: &mut Context<Self>) {
        match event {
            AlbumEvent::Summary(req, result) if req == self.album_actions.generation => {
                self.local_pages.update(cx, |v, cx| {
                    match result {
                        Ok(s) => v.model.album_all_favorited = s.all,
                        Err(e) => {
                            v.model.album_action_message = Some(e);
                            v.model.album_action_error = true;
                        },
                    }
                    cx.notify();
                });
            }
            AlbumEvent::Favorite(req, result) if req == self.album_actions.generation => {
                match result {
                    Ok((favorite, count)) => {
                        self.refresh_library_preserving_selection(cx);
                        self.local_pages.update(cx, |v, cx| {
                            v.model.album_action_pending = false;
                            v.model.album_all_favorited = Some(favorite);
                            v.model.album_action_error = false;
                            v.model.album_action_message = Some(format!(
                                "{}（{} 首）",
                                if favorite {
                                    "已收藏专辑"
                                } else {
                                    "已取消收藏专辑"
                                },
                                count
                            ));
                            cx.notify();
                        });
                        // The transaction confirmed the complete result, including members outside the preview.
                        self.album_actions.invalidate();
                    }
                    Err(e) => {
                        self.refresh_album_actions(cx);
                        self.album_message(e, true, cx);
                    }
                }
            }
            AlbumEvent::Playlist(req, result) if req == self.album_actions.generation => {
                self.local_pages.update(cx, |v, cx| {
                    v.model.album_action_pending = false;
                    cx.notify();
                });
                self.dialogs_host.update(cx, |h, cx| {
                    h.model.playlist_save_pending = false;
                    cx.notify();
                });
                match result {
                    Ok(n) => {
                        self.album_actions.dialog_revision = None;
                        self.dialogs_host.update(cx, |h, cx| {
                            h.model.active_dialog = None;
                            cx.notify();
                        });
                        self.refresh_library_preserving_selection(cx);
                        self.album_message(
                            if n == 0 {
                                "歌单里已经有这些歌了".into()
                            } else {
                                format!("已加入歌单 {n} 首")
                            },
                            false,
                            cx,
                        );
                    }
                    Err(e) => {
                        self.dialogs_host.update(cx, |h, cx| {
                            h.model.playlist_dialog_error = e;
                            cx.notify();
                        });
                    }
                }
            }
            _ => {}
        }
    }
}
