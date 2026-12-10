use super::wallpaper_movie::webview_experience as host;
use super::*;
use gpui::{prelude::*, *};
use serde_json::{Value, json};
use std::{path::PathBuf, rc::Rc, sync::Arc};
pub(super) const ID: &str = "com.example.full-interface";
const METHODS: &[&str] = &[
    "library.list",
    "library.album",
    "library.search",
    "player.state",
    "player.queue",
    "player.play",
    "player.playQueue",
    "player.toggle",
    "player.previous",
    "player.next",
    "player.seek",
    "player.volume",
    "preferences.read",
    "preferences.write",
    "host.environment",
    "host.exit",
    "host.panel",
];
#[derive(Debug, Clone)]
pub enum Command {
    Exit,
    Settings,
}
#[derive(Clone)]
struct Service {
    rt: Arc<TwilightRuntime>,
    data: PathBuf,
    perms: Vec<String>,
    eq: SharedEventQueue,
    collection: Arc<super::rhine_library_bridge::QueueState>,
}
impl Service {
    async fn call(&self, method: &'static str, args: Value) -> Result<Value, String> {
        let desc = self
            .rt
            .plugin_manager()
            .list_descriptors()
            .await
            .into_iter()
            .find(|p| p.manifest.id == ID && p.enabled && p.manifest.version == "1.0.0")
            .ok_or("扩展已停用或卸载")?;
        let effective = self
            .perms
            .iter()
            .filter(|p| {
                desc.manifest
                    .permissions
                    .iter()
                    .any(|v| v.as_str() == p.as_str())
            })
            .cloned()
            .collect::<Vec<_>>();
        twilight_win32::webview_host::authorize_bridge_request(
            method,
            args.to_string().len(),
            &effective,
            0,
        )
        .map_err(|e| e.message)?;
        if super::rhine_library_bridge::METHODS.contains(&method) {
            let s = self.clone();
            return tokio::task::spawn_blocking(move || {
                super::rhine_library_bridge::dispatch(
                    &s.rt,
                    &s.collection,
                    method,
                    &args,
                    &mut Vec::new(),
                )
                .unwrap()
            })
            .await
            .map_err(|e| e.to_string())?;
        }
        if method == "host.exit" || method == "host.panel" {
            return Ok(Value::Null);
        }
        host::dispatch_bridge_rpc(
            &self.rt,
            ID,
            Some(&self.data),
            2,
            &effective,
            method,
            args,
            &self.eq,
        )
        .await
    }
}
#[derive(Clone)]
enum Task {
    List(bool),
    Search(String),
    Detail(String),
    Play(&'static str, Value),
    Queue,
    Tone,
    Panel,
    Exit,
}
pub(super) struct View {
    pub(super) focus: FocusHandle,
    service: Service,
    ready: bool,
    night: bool,
    prefs: Value,
    status: String,
    error: String,
    queue_error: String,
    query: String,
    input: Option<Entity<twilight_ui::settings_text_input::SettingsTextInput>>,
    albums: Vec<Value>,
    tracks: Vec<Value>,
    detail: String,
    album_id: Option<String>,
    queue: Vec<Value>,
    player: Value,
    total: usize,
    more: bool,
    busy_list: bool,
    lg: u64,
    dg: u64,
    qg: u64,
    queue_revision: Option<(String, i64)>,
    library_revision: Option<i64>,
    last_tick: Option<Instant>,
    polling: bool,
    scroll: ScrollHandle,
    scroll_drag: Rc<std::cell::Cell<Option<(f32, f32)>>>,
    reveal: bool,
    seek: Option<f64>,
    volume: Option<f64>,
    cover: crate::library_projection::CoverResolver,
}
impl View {
    pub(super) fn new(
        rt: Arc<TwilightRuntime>,
        data: PathBuf,
        perms: Vec<String>,
        eq: SharedEventQueue,
        cx: &mut Context<Self>,
    ) -> Self {
        let missing: Vec<_> = METHODS
            .iter()
            .copied()
            .filter(|m| {
                !twilight_win32::webview_host::allowed_methods_for_permissions(&perms).contains(m)
            })
            .collect();
        let cover = crate::library_projection::CoverResolver::new(&rt);
        let service = Service {
            rt,
            data,
            perms,
            eq,
            collection: Default::default(),
        };
        let mut v = Self {
            focus: cx.focus_handle(),
            service,
            cover,
            ready: false,
            night: false,
            prefs: json!({}),
            status: "正在连接 Twilight Echo…".into(),
            error: String::new(),
            queue_error: String::new(),
            query: String::new(),
            input: None,
            albums: vec![],
            tracks: vec![],
            detail: String::new(),
            album_id: None,
            queue: vec![],
            player: Value::Null,
            total: 0,
            more: false,
            busy_list: false,
            lg: 0,
            dg: 0,
            qg: 0,
            queue_revision: None,
            library_revision: None,
            last_tick: None,
            polling: false,
            scroll: ScrollHandle::new(),
            scroll_drag: Rc::default(),
            reveal: false,
            seek: None,
            volume: None,
        };
        if !missing.is_empty() {
            v.status = "界面未能完成加载。可使用宿主顶部返回按钮退出。".into();
            v.error = format!(
                "宿主缺少接口，请更新宿主或检查插件权限：{}",
                missing.join(", ")
            );
            return v;
        }
        let s = v.service.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            let queue_revision =
                s.rt.app()
                    .playback()
                    .snapshot()
                    .window
                    .map(|w| (w.queue.id, w.queue.revision));
            Ok::<_, String>((
                queue_revision,
                s.call("preferences.read", json!({})).await?,
                s.call("player.state", json!({})).await?,
                twilight_core::twilight_db::library::get_browse_revision(
                    s.rt.app().db(),
                    "library",
                )
                .map_err(|e| e.to_string())?,
            ))
        });
        cx.spawn(async move |v, cx| {
            let res = job.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = v.update(cx, |v, cx| {
                match res {
                    Ok((queue_revision, p, st, revision)) => {
                        v.queue_revision = queue_revision;
                        v.library_revision = Some(revision);
                        v.night = p["tone"] == "night";
                        v.prefs = p;
                        v.player = st;
                        v.ready = true;
                        v.action(Task::List(false), cx);
                        v.action(Task::Queue, cx)
                    }
                    Err(e) => {
                        v.error = e;
                        v.status = "界面未能完成加载。可使用宿主顶部返回按钮退出。".into();
                    }
                }
                cx.notify()
            });
        })
        .detach();
        v
    }
    fn action(&mut self, task: Task, cx: &mut Context<Self>) {
        if !self.ready {
            return;
        }
        // Host queue notifications share no request lifetime with a user's catalog
        // operation. Refreshing playback must not acknowledge a failed album request.
        if matches!(task, Task::Queue) {
            self.queue_error.clear();
        } else {
            self.error.clear();
        }
        let (method, args, generation) = match &task {
            Task::List(append) => {
                self.lg += 1;
                self.dg += 1;
                self.detail.clear();
                self.album_id = None;
                self.busy_list = true;
                if !append {
                    self.albums.clear();
                }
                self.status = "正在读取专辑…".into();
                (
                    "library.list",
                    json!({"offset":self.albums.len(),"limit":24}),
                    self.lg,
                )
            }
            Task::Search(q) => {
                if q.trim().is_empty() {
                    self.action(Task::List(false), cx);
                    return;
                }
                self.lg += 1;
                self.dg += 1;
                self.detail.clear();
                self.more = false;
                self.album_id = None;
                self.status = "正在搜索…".into();
                ("library.search", json!({"query":q.trim()}), self.lg)
            }
            Task::Detail(id) => {
                self.dg += 1;
                ("library.album", json!({"id":id}), self.dg)
            }
            Task::Queue => {
                self.qg += 1;
                ("player.queue", json!({}), self.qg)
            }
            Task::Play(m, a) => (*m, a.clone(), 0),
            Task::Tone => {
                let mut p = self.prefs.clone();
                p["tone"] = if self.night { "day" } else { "night" }.into();
                ("preferences.write", json!({"value":p}), 0)
            }
            Task::Panel => ("host.panel", json!({"name":"settings"}), 0),
            Task::Exit => ("host.exit", json!({}), 0),
        };
        let s = self.service.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move { s.call(method, args).await });
        cx.spawn(async move |weak, cx| {
            let r = job.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = weak.update(cx, |v, cx| {
                if match &task {
                    Task::List(_) | Task::Search(_) => generation != v.lg,
                    Task::Detail(_) => generation != v.dg,
                    Task::Queue => generation != v.qg,
                    _ => false,
                } {
                    return;
                }
                if matches!(task, Task::List(_) | Task::Search(_)) {
                    v.busy_list = false;
                }
                if let Task::Play(m, _) = &task {
                    if *m == "player.seek" {
                        v.seek = None;
                    }
                    if *m == "player.volume" {
                        v.volume = None;
                    }
                    v.last_tick = None;
                }
                match r {
                    Err(e) if matches!(task, Task::Queue) => v.queue_error = e,
                    Err(e) => v.error = e,
                    Ok(a) => match task {
                        Task::List(_) => {
                            let x = arr(&a["albums"]);
                            let n = x.len();
                            v.albums.extend(x);
                            v.total = a["total"].as_u64().unwrap_or(0) as usize;
                            v.more = v.albums.len() < v.total && n > 0;
                            v.status = if v.total == 0 {
                                "曲库为空。返回默认界面导入歌曲后，点击「全部专辑」。".into()
                            } else {
                                format!("已显示 {} / {} 张专辑", v.albums.len(), v.total)
                            }
                        }
                        Task::Search(_) => {
                            v.albums = arr(&a["albums"]);
                            v.tracks = arr(&a["tracks"]);
                            v.detail = if v.tracks.is_empty() {
                                String::new()
                            } else {
                                "歌曲搜索结果".into()
                            };
                            v.status = format!(
                                "找到 {} 张专辑、{} 首歌曲（当前接口最多返回 80 张 / 100 首）",
                                v.albums.len(),
                                v.tracks.len()
                            )
                        }
                        Task::Detail(id) => {
                            v.tracks = arr(&a["tracks"]);
                            v.album_id = Some(id);
                            v.detail = format!("{} · {} 首", txt(&a, "title", ""), v.tracks.len());
                            v.reveal = true;
                        }
                        Task::Queue => v.queue = arr(&a),
                        Task::Play(_, _) => {
                            if a.get("currentTrack").is_some() {
                                v.player = a;
                            }
                            v.poll(cx);
                        }
                        Task::Tone => {
                            v.night = a["tone"] == "night";
                            v.prefs = a;
                        }
                        Task::Exit => {
                            push_event(&v.service.eq, AppEvent::SdkCollection(Command::Exit))
                        }
                        Task::Panel => {
                            push_event(&v.service.eq, AppEvent::SdkCollection(Command::Settings))
                        }
                    },
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn poll(&mut self, cx: &mut Context<Self>) {
        if !self.ready
            || self.polling
            || self
                .last_tick
                .is_some_and(|t| t.elapsed() < Duration::from_millis(220))
        {
            return;
        }
        self.polling = true;
        self.last_tick = Some(Instant::now());
        let rt = self.service.rt.clone();
        let job = cx.background_executor().spawn(async move {
            let snap = rt.app().playback().snapshot();
            let seq = snap
                .window
                .as_ref()
                .map(|w| (w.queue.id.clone(), w.queue.revision));
            (
                seq,
                twilight_core::twilight_db::library::get_browse_revision(rt.app().db(), "library")
                    .ok(),
                host::build_player_state_dto(&rt, &snap),
            )
        });
        cx.spawn(async move |weak, cx| {
            let (seq, rev, player) = job.await;
            let _ = weak.update(cx, |v, cx| {
                v.polling = false;
                if v.queue_revision != seq {
                    v.queue_revision = seq;
                    v.action(Task::Queue, cx);
                }
                if v.library_revision.is_some() && rev != v.library_revision {
                    v.status = "曲库已更新。点击「全部专辑」或重新搜索以刷新。".into();
                    cx.notify();
                }
                v.library_revision = rev;
                if v.player != player {
                    v.player = player;
                    if let Some(err) = v.player["error"].as_str().filter(|s| !s.is_empty()) {
                        v.error = err.into();
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
fn arr(v: &Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}
fn txt<'a>(v: &'a Value, k: &str, default: &'a str) -> &'a str {
    v[k].as_str().filter(|s| !s.is_empty()).unwrap_or(default)
}
fn time(s: f64) -> String {
    let s = s.max(0.).floor() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}
#[path = "sdk_collection_view.rs"]
mod layout;

#[cfg(feature = "visual-tests")]
#[path = "sdk_collection_probe.rs"]
pub mod probe;
