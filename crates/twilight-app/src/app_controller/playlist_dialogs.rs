use super::*;

impl TwilightDesktopApp {
    pub(super) fn open_queue_save_playlist_dialog(&mut self, cx: &mut Context<Self>) {
        self.queue_save_epoch = self.queue_save_epoch.wrapping_add(1);
        let count = self
            .runtime
            .as_ref()
            .and_then(|rt| rt.app().playback().snapshot().window)
            .map(|w| w.queue.total)
            .unwrap_or(0);
        self.dialogs_host.update(cx, |dh, cx| {
            dh.model.queue_track_count = count;
            dh.model.queue_save_pending = false;
            dh.model.queue_save_error.clear();
            dh.model.playlist_name_input.clear();
            dh.model.active_dialog = Some(DialogKind::QueueSavePlaylist);
            cx.notify();
        });
    }

    pub(super) fn confirm_queue_save_playlist_modal(&mut self, cx: &mut Context<Self>) {
        let dm = self.dialogs_host.read(cx).model.clone();
        if dm.active_dialog != Some(DialogKind::QueueSavePlaylist) || dm.queue_save_pending {
            return;
        }
        if self.is_tour_mode {
            self.dialogs_host.update(cx, |dh, cx| {
                dh.model.active_dialog = None;
                cx.notify();
            });
            return;
        }
        let name = dm.playlist_name_input.trim().to_string();
        if name.is_empty() {
            self.dialogs_host.update(cx, |dh, cx| {
                dh.model.queue_save_error = "请输入歌单名称".into();
                cx.notify();
            });
            return;
        }
        let Some(runtime) = self.runtime.clone() else {
            self.dialogs_host.update(cx, |dh, cx| {
                dh.model.queue_save_error = "播放服务尚未就绪".into();
                cx.notify();
            });
            return;
        };
        let Some(window) = runtime.app().playback().snapshot().window else {
            self.dialogs_host.update(cx, |dh, cx| {
                dh.model.queue_save_error = "当前队列为空".into();
                cx.notify();
            });
            return;
        };
        self.queue_save_epoch = self.queue_save_epoch.wrapping_add(1);
        let epoch = self.queue_save_epoch;
        self.dialogs_host.update(cx, |dh, cx| {
            dh.model.queue_save_pending = true;
            dh.model.queue_save_error.clear();
            cx.notify();
        });
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let res = tokio::task::spawn_blocking(move || -> Result<String, String> {
                twilight_core::twilight_db::personal::save_queue_as_playlist(
                    runtime.app().db(),
                    &window.queue.id,
                    window.queue.revision,
                    &name,
                )
                .map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
            push_event(&queue, AppEvent::QueuePlaylistSaved { epoch, result: res });
        })
        .detach();
    }

    pub(super) fn finish_queue_save_playlist(
        &mut self,
        epoch: u64,
        res: Result<String, String>,
        cx: &mut Context<Self>,
    ) {
        if epoch != self.queue_save_epoch
            || self.dialogs_host.read(cx).model.active_dialog != Some(DialogKind::QueueSavePlaylist)
            || !self.dialogs_host.read(cx).model.queue_save_pending
        {
            if res.is_ok() {
                self.refresh_library(cx);
            }
            return;
        }
        match res {
            Ok(_) => {
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.queue_save_pending = false;
                    dh.model.queue_save_error.clear();
                    if dh.model.active_dialog == Some(DialogKind::QueueSavePlaylist) {
                        dh.model.active_dialog = None;
                    }
                    cx.notify();
                });
                self.refresh_library(cx);
                let locale = twilight_ui::ActiveLocaleState::current(cx);
                self.push_center_notice(
                    twilight_ui::overlays::GlobalNoticeRequest::new(
                        twilight_ui::overlays::ToastKind::Success,
                        twilight_ui::l(locale, "已将队列存为歌单", "Saved queue as playlist"),
                    ),
                    cx,
                );
            }
            Err(err) => {
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.queue_save_pending = false;
                    dh.model.queue_save_error = format!("保存歌单失败：{err}");
                    cx.notify();
                });
            }
        }
    }

    pub(super) fn handle_ncm_playlist(
        &mut self,
        act: twilight_pages::dialogs::NcmPlaylistAction,
        cx: &mut Context<Self>,
    ) {
        use twilight_pages::dialogs::{NcmPlaylistAction as A, NcmPlaylistMode};
        match act {
            A::UpdateName(name) => {
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.ncm_playlist.new_name = name;
                    dh.model.ncm_playlist.create_error.clear();
                    cx.notify();
                });
            }
            A::SwitchToCreate => {
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.ncm_playlist.mode = NcmPlaylistMode::Create;
                    dh.model.ncm_playlist.create_error.clear();
                    cx.notify();
                });
            }
            A::ConfirmCreate => {
                let (busy, name) = {
                    let m = &self.dialogs_host.read(cx).model.ncm_playlist;
                    (m.create_busy, m.new_name.trim().to_string())
                };
                if busy {
                    return;
                }
                if name.is_empty() {
                    self.dialogs_host.update(cx, |dh, cx| {
                        dh.model.ncm_playlist.create_error = "歌单名称须为 1 至 50 个字符".into();
                        cx.notify();
                    });
                    return;
                }
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.ncm_playlist.create_busy = true;
                    dh.model.ncm_playlist.create_error.clear();
                    cx.notify();
                });
                let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
                if let Some(prev) = self.ncm_playlist_cancel.replace(cancel.clone()) {
                    prev.store(true, std::sync::atomic::Ordering::Release);
                }
                let existing_draft = self.ncm_playlist_draft.clone();
                let queue = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let res = if let Some(mut draft) = existing_draft {
                        draft
                            .submit(&rt, &name, &cancel)
                            .await
                            .map_err(|e| e.to_string())
                    } else {
                        rt.plugin_manager()
                            .invoke_provider(
                                twilight_core::twilight_plugins::INTERNAL_NCM_PLUGIN_ID,
                                "ncm",
                                "createPlaylist",
                                &[
                                    serde_json::Value::String(name),
                                    serde_json::json!({"privacy": 0}),
                                ],
                                None,
                            )
                            .await
                            .map(|_| ())
                            .map_err(|e| e.to_string())
                    };
                    push_event(
                        &queue,
                        AppEvent::NcmPlaylistSubmitted {
                            is_create: true,
                            result: res,
                        },
                    );
                })
                .detach();
            }
            A::SelectPlaylist(playlist_id) => {
                if self.dialogs_host.read(cx).model.ncm_playlist.add_busy {
                    return;
                }
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.ncm_playlist.add_busy = true;
                    dh.model.ncm_playlist.add_error.clear();
                    cx.notify();
                });
                let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
                if let Some(prev) = self.ncm_playlist_cancel.replace(cancel.clone()) {
                    prev.store(true, std::sync::atomic::Ordering::Release);
                }
                let existing_draft = self.ncm_playlist_draft.clone();
                let queue = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let res = if let Some(mut draft) = existing_draft {
                        draft
                            .submit(&rt, "", &cancel)
                            .await
                            .map_err(|e| e.to_string())
                    } else {
                        let _ = playlist_id;
                        Err("请先在网易云曲目或歌单页选择要添加的歌曲".into())
                    };
                    push_event(
                        &queue,
                        AppEvent::NcmPlaylistSubmitted {
                            is_create: false,
                            result: res,
                        },
                    );
                })
                .detach();
            }
        }
    }

    pub(super) fn finish_ncm_playlist_submitted(
        &mut self,
        is_create: bool,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        self.dialogs_host.update(cx, |dh, cx| {
            let m = &mut dh.model.ncm_playlist;
            if is_create {
                m.create_busy = false;
            } else {
                m.add_busy = false;
            }
            match result {
                Ok(()) => {
                    m.create_error.clear();
                    m.add_error.clear();
                    if is_create {
                        m.create_completed = true;
                    }
                    if dh.model.active_dialog == Some(DialogKind::NcmPlaylist) {
                        dh.model.active_dialog = None;
                    }
                }
                Err(err) => {
                    if is_create {
                        m.create_error = err;
                    } else {
                        m.add_error = err;
                    }
                }
            }
            cx.notify();
        });
        if self.dialogs_host.read(cx).model.active_dialog.is_none() {
            self.ncm_playlist_draft = None;
        }
    }
}
