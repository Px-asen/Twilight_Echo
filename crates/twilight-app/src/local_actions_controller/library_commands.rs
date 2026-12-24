//! Ordinary library context choices. The menu captures all selected database rows, not its viewport.
use super::*;
use crate::library_context::TrackContext;
use std::sync::atomic::{AtomicBool, Ordering};
use twilight_core::twilight_db::browse_actions::AggregateTarget;

#[derive(Default, Debug)]
pub(super) struct Commands {
    pending_view_play:Option<u64>,
    job: Option<Arc<AtomicBool>>,
    pub(super) draft: Option<(Arc<TrackContext>, u64)>,
}
impl TwilightDesktopApp {
    pub(crate) fn start_view_play_request(&mut self,request:u64){self.local_domain.library_commands.pending_view_play=Some(request);}
    pub(crate) fn finish_view_play_request(&mut self,request:u64){if self.local_domain.library_commands.pending_view_play==Some(request){self.local_domain.library_commands.pending_view_play=None;}}
    pub(crate) fn cancel_library_command(&mut self) {
        if self.local_domain.library_commands.pending_view_play.take()==Some(self.search_request) {self.cancel_search_work();}
        if let Some(c) = self.local_domain.library_commands.job.take() {
            c.store(true, Ordering::Release);
        }
    }
    pub(super) fn try_library_command(
        &mut self,
        cmd: &str,
        context: Arc<TrackContext>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !cmd.starts_with("library:") {
            return false;
        }
        let Some(scope) = context.library.as_ref() else {
            return true;
        };
        let Some(rt) = self.runtime.clone() else {
            return true;
        };
        if self.local_domain.library_commands.job.is_some() {
            return true;
        }
        let lease = self.local_pages.read(cx).selection.lease_id;
        self.dismiss_track_context(cx);
        if cmd == "library:aggregate-create" {
            let count = context.tracks.len();
            self.local_domain.library_commands.draft = Some((context, lease));
            self.playlist_edit_target = None;
            self.playlist_create_tracks.clear();
            self.dialogs_host.update(cx, |host, cx| {
                let m = &mut host.model;
                m.playlist_dialog_mode = PlaylistDialogMode::CreateAggregateMembers;
                m.playlist_member_count = count;
                m.playlist_name_input.clear();
                m.playlist_dialog_error.clear();
                m.playlist_save_pending = false;
                m.active_dialog = Some(DialogKind::PlaylistAction);
                cx.notify();
            });
            return true;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let job = if let Some(id) = cmd.strip_prefix("library:aggregate:") {
            if !scope.aggregates.iter().any(|(i, _)| i == id) {
                return true;
            }
            let id = id.to_string();
            let stop = cancel.clone();
            let fence = scope.fence.clone();
            gpui_tokio::Tokio::spawn(cx, async move {
                tokio::task::spawn_blocking(move || {
                    AggregateTarget::capture(rt.app().db(), Some(&id), "")?
                        .append_library_query(rt.app().db(), &context.tracks, &fence, &stop)
                        .map(|(_, n)| {
                            if n == 0 {
                                "歌单里已经有这些歌了".into()
                            } else {
                                format!("已加入歌单 {n} 首")
                            }
                        })
                })
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())
            })
        } else if cmd == "library:bookmark" {
            let Some(mark) = scope.bookmark.clone() else {
                return true;
            };
            let seen = rt.app().playback().try_snapshot();
            let flag = cancel.clone();
            gpui_tokio::Tokio::spawn(cx, async move {
                tokio::task::spawn_blocking(move || {
                    if flag.load(Ordering::Acquire) {
                        return Err("操作已取消".into());
                    }
                    let scope=context.library.as_ref().unwrap();
                    let expected = seen.unwrap_or_else(|| rt.app().playback().snapshot());
                    rt.app()
                        .playback()
                        .play_displayed_bookmark(
                            &expected,
                            &scope.view, &scope.fence, scope.index,
                            &context.clicked,
                            &mark, &flag,
                        )
                        .map(|_| "已从书签继续".into())
                        .map_err(|e| e.to_string())
                })
                .await
                .map_err(|e| e.to_string())?
            })
        } else if matches!(cmd, "library:rematch" | "library:clear-match")
            && context.tracks.len() == 1
            && context.clicked.source == "local"
        {
            let Some(service) = self.external_import.read(cx).service() else {
                return true;
            };
            let clear = cmd == "library:clear-match";
            if clear && !scope.matched {
                return true;
            }
            let id = context.clicked.id.clone();
            let version = context.clicked.version;
            let flag = cancel.clone();
            self.local_pages.update(cx, |p, cx| {
                p.model.catalog_notice = if clear {
                    "正在取消流媒体匹配".into()
                } else {
                    format!("正在匹配 {} 的流媒体元数据", context.clicked.title)
                };
                cx.notify();
            });
            gpui_tokio::Tokio::spawn(cx, async move {
                if clear {
                    service
                        .clear_metadata_match(id, version, flag)
                        .await
                        .map(|_| "已取消流媒体匹配".into())
                } else {
                    service.rematch_metadata(id, version, flag).await.map(|v| {
                        v.map_or_else(
                            || "未找到可匹配的流媒体元数据".into(),
                            |t| format!("已匹配 {t}"),
                        )
                    })
                }
            })
        } else {
            return true;
        };
        let refresh = matches!(cmd, "library:rematch" | "library:clear-match");
        self.local_domain.library_commands.job = Some(cancel.clone());
        cx.spawn(async move |weak, cx| {
            let result = job.await.map_err(|e| e.to_string()).and_then(|v| v);
            let _ = weak.update(cx, |s, cx| {
                if !s
                    .local_domain
                    .library_commands
                    .job
                    .as_ref()
                    .is_some_and(|c| Arc::ptr_eq(c, &cancel))
                {
                    return;
                }
                s.local_domain.library_commands.job = None;
                let success = result.is_ok();
                let message = result.unwrap_or_else(|e| e);
                if refresh && success {
                    s.refresh_library_preserving_selection(cx);
                } else if success {
                    s.refresh_playlist_shelf(cx);
                }
                s.local_pages.update(cx, |p, cx| {
                    p.model.catalog_notice = message;
                    cx.notify();
                });
                cx.notify();
            });
        })
        .detach();
        true
    }
    pub(super) fn confirm_library_aggregate(
        &mut self,
        kind: DialogKind,
        cx: &mut Context<Self>,
    ) -> bool {
        let dm = &self.dialogs_host.read(cx).model;
        if kind != DialogKind::PlaylistAction
            || dm.active_dialog != Some(kind)
            || dm.playlist_dialog_mode != PlaylistDialogMode::CreateAggregateMembers
        {
            return false;
        }
        let Some((draft, lease)) = self.local_domain.library_commands.draft.clone() else {
            return false;
        };
        if dm.playlist_save_pending || dm.playlist_name_input.trim().is_empty() {
            return true;
        }
        let Some(rt) = self.runtime.clone() else {
            return true;
        };
        if lease!=self.local_pages.read(cx).selection.lease_id {
            self.dialogs_host.update(cx,|h,cx|{h.model.playlist_dialog_error="列表或选择已变化，请重新选择曲目".into();cx.notify();});
            return true;
        }
        let name = dm.playlist_name_input.clone();
        self.playlist_create_request += 1;
        let request = self.playlist_create_request;
        let cancel = Arc::new(AtomicBool::new(false));
        self.playlist_create_cancel = Some(cancel.clone());
        self.dialogs_host.update(cx, |h, cx| {
            h.model.playlist_save_pending = true;
            h.model.playlist_dialog_error.clear();
            cx.notify();
        });
        let events = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                AggregateTarget::capture(rt.app().db(), None, &name)?.append_library_query(
                    rt.app().db(),
                    &draft.tracks,
                    &draft.library.as_ref().unwrap().fence,
                    &cancel,
                )
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map(|(id, _)| id).map_err(|e| e.to_string()));
            push_event(&events, AppEvent::PlaylistCreated(request, result));
        })
        .detach();
        true
    }
}
