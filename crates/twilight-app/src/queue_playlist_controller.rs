use super::*;
use serde_json::Value;
use twilight_core::queue_playlist::{Provider, Target};
use twilight_pages::dialogs::{
    QueueAddToPlaylistAction as Action, QueueAddToPlaylistModel, QueueAddToPlaylistProviderView,
    QueueLocalPlaylistRow, QueueProviderPlaylistRow,
};
use twilight_ui::overlays::{GlobalNoticeRequest, ToastKind};

#[derive(Default)]
pub(super) struct State {
    epoch: u64,
    request: u64,
    target: Option<Target>,
    provider: Option<Provider>,
    created: Option<(String, Value)>,
    /// The last list each source returned, shown at once while a fresh one is read.
    known: std::collections::BTreeMap<String, Provider>,
}
#[derive(Clone, Debug)]
pub enum Event {
    Opened(
        u64,
        Result<(Target, Vec<QueueLocalPlaylistRow>, Option<Provider>), String>,
    ),
    Provider(u64, u64, Result<Option<Provider>, String>),
    Written {
        epoch: u64,
        local: bool,
        created: Option<(String, Value)>,
        result: Result<Option<LocalWriteFeedback>, String>,
    },
}
#[derive(Clone, Debug)]
pub struct LocalWriteFeedback {
    pub playlist_name: String,
    pub track_title: String,
    pub created: bool,
    pub added: usize,
}
impl LocalWriteFeedback {
    fn notice(&self, locale: twilight_ui::UiLocale) -> GlobalNoticeRequest {
        let (kind, message) = if self.created {
            (ToastKind::Success, if locale.is_en() {
                format!("Created playlist \"{}\" and added track", self.playlist_name)
            } else {
                format!("已创建歌单「{}」并添加", self.playlist_name)
            })
        } else if self.added > 0 {
            (ToastKind::Success, if locale.is_en() {
                format!("Added to playlist \"{}\"", self.playlist_name)
            } else {
                format!("已添加到歌单「{}」", self.playlist_name)
            })
        } else {
            (ToastKind::Info, if locale.is_en() {
                format!("\"{}\" is already in playlist \"{}\"", self.track_title, self.playlist_name)
            } else {
                format!("「{}」已在歌单「{}」中", self.track_title, self.playlist_name)
            })
        };
        GlobalNoticeRequest::new(kind, message)
    }
}
fn provider_view(p: &Provider) -> QueueAddToPlaylistProviderView {
    QueueAddToPlaylistProviderView {
        name: p.name.clone(),
        writable: p.writable,
        can_create: p.can_create,
        loading: false,
        error: p.error.clone().unwrap_or_default(),
        playlists: p
            .playlists
            .iter()
            .filter_map(|v| {
                Some(QueueProviderPlaylistRow {
                    id: match &v["id"] {
                        Value::String(s) => s.clone(),
                        Value::Number(n) => n.to_string(),
                        _ => return None,
                    },
                    name: v["name"].as_str().unwrap_or("").into(),
                    track_count: v["trackCount"].as_u64().map(|n| n as usize),
                    cover: v["coverUrl"]
                        .as_str()
                        .or_else(|| v["cover"].as_str())
                        .map(str::to_owned),
                })
            })
            .collect(),
    }
}
impl TwilightDesktopApp {
    pub(super) fn dismiss_queue_playlist(&mut self, cx: &mut Context<Self>) -> bool {
        if self
            .dialogs_host
            .read(cx)
            .model
            .queue_add_to_playlist
            .busy_target
            .is_some()
        {
            return false;
        }
        self.queue_playlist.epoch += 1;
        self.queue_playlist.target = None;
        self.queue_playlist.provider = None;
        self.queue_playlist.created = None;
        self.dialogs_host.update(cx, |d, _| {
            d.model.queue_add_to_playlist = Default::default()
        });
        true
    }
    pub(super) fn open_queue_playlist(
        &mut self,
        queue_id: String,
        revision: u64,
        entry_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        if self
            .dialogs_host
            .read(cx)
            .model
            .queue_add_to_playlist
            .busy_target
            .is_some()
        {
            return;
        }
        self.queue_playlist.epoch += 1;
        let epoch = self.queue_playlist.epoch;
        self.queue_playlist.target = None;
        self.queue_playlist.provider = None;
        self.queue_playlist.created = None;
        self.shell.update(cx, |s, cx| {
            s.model.queue.busy = true;
            s.model.queue.error = None;
            cx.notify();
        });
        self.dialogs_host.update(cx, |d, cx| {
            d.model.queue_add_to_playlist = QueueAddToPlaylistModel {
                busy_target: Some("loading".into()),
                ..Default::default()
            };
            cx.notify();
        });
        let events = self.event_queue.clone();
        let mut known = self.queue_playlist.known.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let reader = rt.clone();
            let result = tokio::task::spawn_blocking(move || -> Result<_, String> {
                let target = Target::capture(&reader, &queue_id, revision as i64, &entry_id)
                    .map_err(|e| e.to_string())?;
                let rows = twilight_core::twilight_db::queue_playlist::destinations(
                    reader.app().db(),
                    &target.entry.track_id,
                )
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|p| QueueLocalPlaylistRow {
                    id: p.id,
                    name: p.name,
                    track_count: p.count,
                    contains: p.contains,
                })
                .collect();
                Ok((target, rows))
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
            let result: Result<(Target, Vec<_>), String> = result;
            let result = match result {
                Ok((target, rows)) => {
                    let mut last = target.source().and_then(|source| known.remove(&source));
                    if let Some(provider) = &last
                        && !provider.is_current(&rt).await
                    {
                        last = None;
                    }
                    Ok((target, rows, last))
                }
                Err(e) => Err(e),
            };
            push_event(
                &events,
                AppEvent::QueuePlaylist(Event::Opened(epoch, result)),
            );
        })
        .detach();
    }
    fn reload_queue_provider(&mut self, cx: &mut Context<Self>) {
        let (Some(rt), Some(target)) = (self.runtime.clone(), self.queue_playlist.target.clone())
        else {
            return;
        };
        self.queue_playlist.request += 1;
        let request = self.queue_playlist.request;
        let epoch = self.queue_playlist.epoch;
        self.dialogs_host.update(cx, |d, cx| {
            if let Some(p) = d.model.queue_add_to_playlist.provider.as_mut() {
                p.loading = true;
                p.error.clear();
            }
            cx.notify();
        });
        let events = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = Provider::load(&rt, &target)
                .await
                .map_err(|e| e.to_string());
            push_event(
                &events,
                AppEvent::QueuePlaylist(Event::Provider(epoch, request, result)),
            );
        })
        .detach();
    }
    pub(super) fn handle_queue_playlist_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Opened(epoch, result) if epoch == self.queue_playlist.epoch => {
                self.shell.update(cx, |s, cx| {
                    s.model.queue.busy = false;
                    cx.notify();
                });
                match result {
                    Ok((target, rows, last)) => {
                        self.dialogs_host.update(cx, |d, cx| {
                            d.model.active_dialog = Some(DialogKind::QueueAddToPlaylist);
                            let m = &mut d.model.queue_add_to_playlist;
                            m.target_label = target.label();
                            m.local_playlists = rows;
                            m.busy_target = None;
                            m.provider = last.as_ref().map(provider_view).or_else(|| {
                                target.source().map(|name| QueueAddToPlaylistProviderView {
                                    name,
                                    ..Default::default()
                                })
                            });
                            cx.notify();
                        });
                        self.queue_playlist.target = Some(target);
                        self.queue_playlist.provider = last;
                        self.reload_queue_provider(cx);
                    }
                    Err(e) => {
                        self.shell.update(cx, |s, cx| {
                            s.model.queue.error = Some(e.clone());
                            cx.notify();
                        });
                        self.queue_playlist_error(e, cx);
                    }
                }
            }
            Event::Provider(epoch, request, result)
                if epoch == self.queue_playlist.epoch && request == self.queue_playlist.request =>
            {
                match result {
                    Ok(mut provider) => {
                        let shown = self
                            .queue_playlist
                            .provider
                            .take()
                            .zip(provider.as_mut())
                            .filter(|(old, new)| old.same_account(new));
                        match shown {
                            // A failed refresh keeps the list that is already on screen.
                            Some((old, new)) if new.error.is_some() => {
                                new.playlists = old.playlists;
                            }
                            Some(_) => {}
                            None => self.queue_playlist.created = None,
                        }
                        if let Some(p) = provider.as_ref().filter(|p| p.error.is_none()) {
                            self.queue_playlist.known.insert(p.id.clone(), p.clone());
                        }
                        self.dialogs_host.update(cx, |d, cx| {
                            d.model.queue_add_to_playlist.provider =
                                provider.as_ref().map(provider_view);
                            cx.notify();
                        });
                        self.queue_playlist.provider = provider;
                    }
                    Err(e) => self.dialogs_host.update(cx, |d, cx| {
                        if let Some(p) = d.model.queue_add_to_playlist.provider.as_mut() {
                            p.loading = false;
                            p.error = e;
                        }
                        cx.notify();
                    }),
                }
            }
            Event::Written {
                epoch,
                local,
                created,
                result,
            } if epoch == self.queue_playlist.epoch => {
                if created.is_some() {
                    self.queue_playlist.created = created;
                }
                match result {
                    Ok(feedback) => {
                        self.queue_playlist.epoch += 1;
                        self.queue_playlist.target = None;
                        self.queue_playlist.provider = None;
                        self.queue_playlist.created = None;
                        self.dialogs_host.update(cx, |d, cx| {
                            d.model.queue_add_to_playlist = Default::default();
                            if d.model.active_dialog == Some(DialogKind::QueueAddToPlaylist) {
                                d.model.active_dialog = None;
                            }
                            cx.notify();
                        });
                        if local {
                            self.refresh_library(cx);
                        }
                        if let Some(feedback) = feedback {
                            self.push_center_notice(feedback.notice(twilight_ui::ActiveLocaleState::current(cx)), cx);
                        }
                    }
                    Err(e) => self.queue_playlist_error(e, cx),
                }
            }
            _ => {}
        }
    }
    fn queue_playlist_error(&mut self, error: String, cx: &mut Context<Self>) {
        self.dialogs_host.update(cx, |d, cx| {
            let m = &mut d.model.queue_add_to_playlist;
            m.busy_target = None;
            m.error_message = error;
            cx.notify();
        });
    }
    pub(super) fn handle_queue_add_to_playlist(&mut self, action: Action, cx: &mut Context<Self>) {
        if self
            .dialogs_host
            .read(cx)
            .model
            .queue_add_to_playlist
            .busy_target
            .is_some()
        {
            return;
        }
        match action {
            Action::UpdateNewName(value) => self.dialogs_host.update(cx, |d, cx| {
                d.model.queue_add_to_playlist.new_playlist_name = value;
                d.model.queue_add_to_playlist.error_message.clear();
                cx.notify();
            }),
            Action::StartCreate(scope) => self.dialogs_host.update(cx, |d, cx| {
                let m = &mut d.model.queue_add_to_playlist;
                m.create_scope = Some(scope);
                m.new_playlist_name.clear();
                m.error_message.clear();
                cx.notify();
            }),
            Action::CancelCreate => self.dialogs_host.update(cx, |d, cx| {
                let m = &mut d.model.queue_add_to_playlist;
                m.create_scope = None;
                m.new_playlist_name.clear();
                m.error_message.clear();
                cx.notify();
            }),
            Action::ReloadProvider => self.reload_queue_provider(cx),
            action => {
                let (Some(rt), Some(target)) =
                    (self.runtime.clone(), self.queue_playlist.target.clone())
                else {
                    return;
                };
                let m = &self.dialogs_host.read(cx).model.queue_add_to_playlist;
                let (local, id, name) = match action {
                    Action::AddLocal(id) => (true, Some(id), String::new()),
                    Action::AddProvider(id) => (false, Some(id), String::new()),
                    Action::ConfirmCreate => {
                        let Some(scope) = &m.create_scope else { return };
                        let name = m
                            .new_playlist_name
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ");
                        // Match the source's 80 UTF-16 code unit input normalization.
                        let mut units = 0;
                        let name: String = name
                            .chars()
                            .take_while(|c| {
                                units += c.len_utf16();
                                units <= 80
                            })
                            .collect();
                        if name.is_empty() {
                            self.queue_playlist_error("请输入歌单名称".into(), cx);
                            return;
                        }
                        (scope == "local", None, name)
                    }
                    _ => return,
                };
                let provider = self.queue_playlist.provider.clone();
                let feedback = local.then(|| LocalWriteFeedback {
                    playlist_name: id.as_ref().and_then(|id| m.local_playlists.iter().find(|p| &p.id == id))
                        .map_or_else(|| name.clone(), |p| p.name.clone()),
                    track_title: target.snapshot["title"].as_str().unwrap_or(&target.entry.track_id).to_owned(),
                    created: id.is_none(),
                    added: 0,
                });
                let mut created = self
                    .queue_playlist
                    .created
                    .clone()
                    .filter(|(n, _)| n == &name);
                let epoch = self.queue_playlist.epoch;
                self.dialogs_host.update(cx, |d, cx| {
                    let m = &mut d.model.queue_add_to_playlist;
                    m.busy_target = Some(format!(
                        "{}:{}",
                        if local { "local" } else { "provider" },
                        id.as_deref().unwrap_or("create")
                    ));
                    m.error_message.clear();
                    cx.notify();
                });
                let events = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = if local {
                        tokio::task::spawn_blocking(move || {
                            target
                                .append_local(&rt, id.as_deref(), &name)
                                .map(|(_, added)| feedback.map(|mut feedback| { feedback.added = added; feedback }))
                                .map_err(|e| e.to_string())
                        })
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r)
                    } else {
                        async {
                            let p = provider.ok_or_else(|| "请先读取音源歌单".to_string())?;
                            let playlist = if let Some(id) = id {
                                p.playlists
                                    .iter()
                                    .find(|v| {
                                        v["id"]
                                            .as_str()
                                            .map(str::to_string)
                                            .or_else(|| v["id"].as_u64().map(|n| n.to_string()))
                                            .as_deref()
                                            == Some(&id)
                                    })
                                    .map(|v| v["id"].clone())
                                    .ok_or_else(|| "目标歌单已变化，请刷新后重试".to_string())?
                            } else {
                                if created.is_none() {
                                    created = Some((
                                        name.clone(),
                                        p.create(&rt, &target, &name)
                                            .await
                                            .map_err(|e| e.to_string())?,
                                    ));
                                }
                                created.as_ref().unwrap().1["id"].clone()
                            };
                            p.add(&rt, &target, playlist).await.map(|_| None).map_err(|e| {
                                if created.is_some() {
                                    format!("歌单已创建，但添加歌曲失败：{e}。重试将继续添加。")
                                } else {
                                    e.to_string()
                                }
                            })
                        }
                        .await
                    };
                    push_event(
                        &events,
                        AppEvent::QueuePlaylist(Event::Written {
                            epoch,
                            local,
                            created,
                            result,
                        }),
                    );
                })
                .detach();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_write_feedback_distinguishes_added_created_and_existing_tracks() {
        let mut feedback = LocalWriteFeedback {
            playlist_name: "夜航".into(),
            track_title: "沿岸".into(),
            created: false,
            added: 1,
        };
        let added = feedback.notice(twilight_ui::UiLocale::ZhCn);
        assert_eq!(added.kind, ToastKind::Success);
        assert_eq!(added.message.as_ref(), "已添加到歌单「夜航」");
        feedback.added = 0;
        let duplicate = feedback.notice(twilight_ui::UiLocale::ZhCn);
        assert_eq!(duplicate.kind, ToastKind::Info);
        assert_eq!(duplicate.message.as_ref(), "「沿岸」已在歌单「夜航」中");
        feedback.created = true;
        let created = feedback.notice(twilight_ui::UiLocale::ZhCn);
        assert_eq!(created.kind, ToastKind::Success);
        assert_eq!(created.message.as_ref(), "已创建歌单「夜航」并添加");
    }
}
