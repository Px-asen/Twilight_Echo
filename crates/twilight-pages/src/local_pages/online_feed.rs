//! State owned by the mounted OnlineDashboard, not by the separate Streaming Home tab.
use super::{LocalPagesAction, LocalPagesActions, LocalPagesView};
use gpui::{prelude::*, *};
use serde_json::Value;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use twilight_core::{DiscoveryContext, TwilightRuntime};
use twilight_ui::{ActiveLocaleState, l};
fn fresh(f: &mut Arc<AtomicBool>) -> Arc<AtomicBool> {
    f.store(true, Ordering::Release);
    *f = Arc::new(AtomicBool::new(false));
    f.clone()
}
pub(super) fn val(v: &Value, k: &str) -> String {
    v[k].as_str()
        .map(str::to_owned)
        .or_else(|| v[k].as_i64().map(|x| x.to_string()))
        .unwrap_or_default()
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Rail {
    Recent,
    Songs,
    Lists,
}
pub(super) struct Feed {
    rt: Arc<TwilightRuntime>,
    actions: LocalPagesActions,
    pub ctx: Option<DiscoveryContext>,
    load: Arc<AtomicBool>,
    act: Arc<AtomicBool>,
    pub recent: Vec<Value>,
    pub recent_error: String,
    rev: [i64; 2],
    pub songs: (String, Vec<Value>),
    pub lists: (String, Vec<Value>),
    pub from_library: bool,
    pub loading: bool,
    pub error: String,
    pub pending: String,
    pub picker: bool,
    preferred: String,
    playback: (Option<String>, bool),
    current: Option<Value>,
    reading_recent: bool,
}
impl Drop for Feed {
    fn drop(&mut self) {
        self.load.store(true, Ordering::Release);
        self.act.store(true, Ordering::Release);
    }
}
impl LocalPagesView {
    pub fn unmount_online_dashboard(&mut self) {
        self.online_feed = None;
    }
    pub(super) fn mount_online_dashboard(&mut self, online: bool, cx: &mut Context<Self>) {
        if !online {
            self.online_feed = None;
            return;
        }
        if self.online_feed.is_none()
            && let Some(rt) = self.online_runtime.clone()
        {
            let e = cx.new(|cx| Feed::new(rt, self.actions.clone(), cx));
            cx.observe(&e, |_, _, cx| cx.notify()).detach();
            self.online_feed = Some(e);
        }
        if let Some(e) = &self.online_feed {
            let key = (&self.model.active_track_id, self.model.playback.is_playing);
            let old = &e.read(cx).playback;
            if key.0 != &old.0 || key.1 != old.1 {
                e.update(cx, |s, _| s.sync_playback(key.0.clone(), key.1));
            }
        }
    }
}
impl Feed {
    fn new(rt: Arc<TwilightRuntime>, actions: LocalPagesActions, cx: &mut Context<Self>) -> Self {
        let preferred = rt.app().settings().snapshot().streaming_active_provider;
        let mut s = Self {
            rt,
            actions,
            ctx: None,
            load: Default::default(),
            act: Default::default(),
            recent: vec![],
            recent_error: String::new(),
            rev: [-1, -1],
            songs: Default::default(),
            lists: Default::default(),
            from_library: false,
            loading: false,
            error: String::new(),
            pending: String::new(),
            picker: false,
            preferred,
            playback: (None, false),
            current: None,
            reading_recent: false,
        };
        s.read_recent(cx);
        s.reload(cx);
        s.watch(cx);
        s
    }
    fn clear_owner(&mut self) {
        fresh(&mut self.act);
        self.pending.clear();
        self.ctx = None;
        self.songs = Default::default();
        self.lists = Default::default();
        self.from_library = false;
    }
    pub fn select(&mut self, id: String, cx: &mut Context<Self>) {
        self.picker = false;
        if let Err(e) = self
            .rt
            .app()
            .update_settings(|s| s.streaming_active_provider = id.clone())
        {
            self.error = e.to_string();
            cx.notify();
            return;
        }
        if id != self.preferred {
            self.preferred = id;
            self.clear_owner();
            self.reload(cx)
        } else {
            cx.notify()
        }
    }
    pub fn read_recent(&mut self, cx: &mut Context<Self>) {
        if self.reading_recent {
            return;
        }
        self.reading_recent = true;
        let rt = self.rt.clone();
        let job = cx
            .background_executor()
            .spawn(async move { rt.online_dashboard_recent() });
        cx.spawn(async move |w, cx| {
            let res = job.await;
            let _ = w.update(cx, |s, cx| {
                s.reading_recent = false;
                match res {
                    Ok((rows, rev)) => {
                        s.recent = rows;
                        s.rev = rev;
                        s.recent_error.clear()
                    }
                    Err(e) => s.recent_error = e.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn watch(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let Ok((rt, context, loading, revision)) =
                    weak.update(cx, |s, _| (s.rt.clone(), s.ctx.clone(), s.loading, s.rev))
                else {
                    break;
                };
                let job = gpui_tokio::Tokio::spawn(cx, async move {
                    let pref = rt.app().settings().snapshot().streaming_active_provider;
                    let changed = if !loading && let Some(c) = context {
                        rt.online_dashboard_changed(&c).await
                    } else {
                        false
                    };
                    (
                        pref,
                        changed,
                        rt.recent_history_stamp()
                            .ok()
                            .is_some_and(|x| x != revision),
                    )
                });
                if let Ok((pref, changed, hist)) = job.await {
                    let _ = weak.update(cx, |s, cx| {
                        if hist {
                            s.read_recent(cx);
                            cx.notify()
                        }
                        if pref != s.preferred || changed {
                            s.preferred = pref;
                            s.clear_owner();
                            s.reload(cx)
                        }
                    });
                }
            }
        })
        .detach();
    }
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let f = fresh(&mut self.load);
        self.error.clear();
        self.loading = true;
        let (rt, p, c) = (self.rt.clone(), self.preferred.clone(), f.clone());
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            rt.online_dashboard_context(Some(p), c)
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |w, cx| {
            let result = job.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = w.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                match result {
                    Err(e) => {
                        s.clear_owner();
                        s.loading = false;
                        s.error = e
                    }
                    Ok(context) => {
                        if !s
                            .ctx
                            .as_ref()
                            .is_some_and(|old| old.same_dashboard_owner(&context))
                        {
                            s.clear_owner()
                        }
                        s.ctx = Some(context.clone());
                        if context.active.is_some() {
                            s.fetch(context, cx)
                        } else {
                            s.loading = false;
                            s.error = context.warning.unwrap_or_default();
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn fetch(&self, context: DiscoveryContext, cx: &mut Context<Self>) {
        let (rt, f) = (self.rt.clone(), self.load.clone());
        let c = f.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            rt.online_dashboard_feed(&context, &c)
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |w, cx| {
            let res = job.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = w.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                s.loading = false;
                match res {
                    Err(e) => s.error = e,
                    Ok(r) => {
                        let mut err = r.warning;
                        if s.from_library != r.from_library {
                            s.songs = Default::default();
                            s.lists = Default::default();
                        }
                        s.from_library = r.from_library;
                        match r.songs {
                            Ok(v) => s.songs = v,
                            Err(e) => {
                                err.get_or_insert(e);
                            }
                        }
                        match r.playlists {
                            Ok(v) => s.lists = v,
                            Err(e) => {
                                err.get_or_insert(e);
                            }
                        }
                        s.error = err.unwrap_or_default();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub fn play(&mut self, rail: Rail, idx: usize, cx: &mut Context<Self>) {
        let locale = ActiveLocaleState::current(cx);
        let source_changed_err = l(locale, "音源已变化", "Audio source changed");
        let empty_playlist_err = l(locale, "歌单没有可播放的歌曲", "Playlist has no playable tracks");
        let rows = match rail {
            Rail::Recent => &self.recent,
            Rail::Songs => &self.songs.1,
            Rail::Lists => &self.lists.1,
        };
        let Some(card) = rows.get(idx).cloned() else {
            return;
        };
        let rows = rows.clone();
        let id = val(&card, "id");
        let expected = self.rt.app().playback().snapshot();
        let f = fresh(&mut self.act);
        self.pending.clear();
        self.error.clear();
        self.recent_error.clear();
        if rail != Rail::Lists
            && expected
                .window
                .as_ref()
                .and_then(|w| w.current.as_ref())
                .is_some_and(|t| t.track_id == id)
        {
            self.actions
                .dispatch(&LocalPagesAction::ToggleDashboardCurrent(id));
            cx.notify();
            return;
        }
        let context = self.ctx.clone();
        let rev = self.rev;
        let rt = self.rt.clone();
        let c = f.clone();
        if rail == Rail::Lists {
            self.pending = id.clone();
        }
        let source = if rail == Rail::Lists {
            context
                .as_ref()
                .and_then(|c| c.active.as_ref())
                .map(|p| p.id.clone())
                .unwrap_or_default()
        } else {
            val(&card, "source")
        };
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            let source = if source.is_empty() {
                id.split_once(':')
                    .map(|p| p.0)
                    .unwrap_or("local")
                    .to_owned()
            } else {
                source
            };
            if rt
                .online_dashboard_needs_login(&source, &c)
                .await
                .map_err(|e| e.to_string())?
            {
                return Ok::<_, String>(Some(source));
            }
            let batch = match rail {
                Rail::Recent => {
                    rt.open_dashboard_history(
                        rev,
                        &rows.iter().map(|v| val(v, "id")).collect::<Vec<_>>(),
                        &c,
                    )
                    .await
                }
                Rail::Songs => {
                    rt.open_discovery_section(
                        context.as_ref().ok_or(source_changed_err)?,
                        &rows,
                        &c,
                    )
                    .await
                }
                Rail::Lists => {
                    rt.open_discovery_card(
                        context.as_ref().ok_or(source_changed_err)?,
                        &card,
                        false,
                        &c,
                    )
                    .await
                }
            }
            .map_err(|e| e.to_string())?;
            let (index, key) = if rail == Rail::Lists {
                (
                    0,
                    batch
                        .items
                        .first()
                        .map(|v| val(v, "id"))
                        .unwrap_or_default(),
                )
            } else {
                (idx, id)
            };
            let result = if key.is_empty() {
                Err(empty_playlist_err.to_owned())
            } else {
                rt.play_dashboard_recording(expected, batch.scope.clone(), index, key, c)
                    .await
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            };
            let _ = rt.close_provider_browse(&batch.scope).await;
            result.map(|_| None)
        });
        cx.spawn(async move |w, cx| {
            let result = job.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = w.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                s.pending.clear();
                match result {
                    Ok(Some(source)) => s
                        .actions
                        .dispatch(&LocalPagesAction::OpenOnlineLogin(source)),
                    Err(e) if rail == Rail::Recent => s.recent_error = e,
                    Err(e) => s.error = e,
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn sync_playback(&mut self, id: Option<String>, playing: bool) {
        fresh(&mut self.act);
        self.pending.clear();
        self.playback = (id, playing);
        if self.current.as_ref().and_then(|v| v["id"].as_str()) == self.playback.0.as_deref() {
            return;
        }
        self.current = None;
        if let Some(cur) = self
            .rt
            .app()
            .playback()
            .snapshot()
            .window
            .and_then(|w| w.current)
        {
            let mut row = cur
                .snapshot_json
                .as_deref()
                .and_then(|v| serde_json::from_str::<Value>(v).ok())
                .or_else(|| cur.track.and_then(|t| serde_json::to_value(t).ok()))
                .unwrap_or_else(|| serde_json::json!({}));
            if self.playback.0.as_deref() == Some(&cur.track_id) {
                row["id"] = cur.track_id.into();
                self.current = Some(row);
            }
        }
    }
    pub fn hero(&self) -> Option<Value> {
        if let Some(mut row) = self.current.clone() {
            if let Some(found) = self
                .recent
                .iter()
                .chain(&self.songs.1)
                .find(|v| v["id"] == row["id"])
            {
                for key in ["title", "artist", "album", "cover", "coverSource"] {
                    if row[key].is_null() {
                        row[key] = found[key].clone();
                    }
                }
            }
            return Some(row);
        }
        self.recent.first().or(self.songs.1.first()).cloned()
    }
}
