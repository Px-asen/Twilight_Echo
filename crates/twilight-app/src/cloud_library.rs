//! Native rendering of the NetEase cloud panel. Navigation detaches the page, not accepted transfers.
use gpui::{prelude::*, *};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use twilight_core::{
    TwilightRuntime,
    cloud_drive::{self, Access, Board, CloudSong, Session, Snapshot},
};
mod view;
// Three source text lines (14/11/11 at 1.65), two 4-DIP gaps, padding and borders.
const SONG_HEIGHT: f32 = 87.;
const SONG_PITCH: f32 = SONG_HEIGHT + 8.;
#[derive(Clone, Debug)]
pub enum Signal {
    Login,
    PlayingChanged,
}
pub struct CloudLibrary {
    rt: Option<Arc<TwilightRuntime>>,
    signal: Arc<dyn Fn(Signal) + Send + Sync>,
    board: Arc<Board>,
    access: Option<Access>,
    transfer: Snapshot,
    songs: Arc<Vec<CloudSong>>,
    total: usize,
    next: usize,
    more: bool,
    busy: bool,
    dialog: bool,
    active: bool,
    generation: u64,
    observing: bool,
    error: String,
    current: Option<String>,
    current_rows: Vec<usize>,
    notice: Option<(u64, String)>,
    notice_epoch: u64,
    play_cancel: Arc<AtomicBool>,
    list: ListState,
}
impl CloudLibrary {
    pub fn new(
        rt: Option<Arc<TwilightRuntime>>,
        signal: Arc<dyn Fn(Signal) + Send + Sync>,
    ) -> Self {
        Self {
            rt,
            signal,
            board: Default::default(),
            access: None,
            transfer: Default::default(),
            songs: Default::default(),
            total: 0,
            next: 0,
            more: false,
            busy: false,
            dialog: false,
            active: false,
            generation: 0,
            observing: false,
            error: String::new(),
            current: None,
            current_rows: vec![],
            notice: None,
            notice_epoch: 0,
            play_cancel: Default::default(),
            list: ListState::new(3, ListAlignment::Top, px(160.)),
        }
    }
    pub fn observed(&self) -> Value {
        json!({"access":match &self.access{Some(Access::Ready(_))=>"ready",Some(Access::Guest)=>"guest",Some(Access::Disabled)=>"disabled",None=>"pending"},"busy":self.busy,"count":self.songs.len(),"total":self.total,"hasMore":self.more,"error":self.error,"files":self.transfer.files,"tasks":self.transfer.tasks,"current":self.current})
    }
    pub fn enter(&mut self, cx: &mut Context<Self>) {
        if !self.active {
            self.active = true;
            self.open(cx)
        }
    }
    pub fn leave(&mut self, _cx: &mut Context<Self>) {
        self.active = false;
        self.generation += 1;
        self.busy = false;
        self.dialog = false;
        self.play_cancel.store(true, Ordering::Release);
    }
    pub fn playback(&mut self, track: Option<&str>, cx: &mut Context<Self>) {
        if self.current.as_deref() != track {
            self.current = track.map(str::to_owned);
            self.find_current_rows();
            if self.active {
                cx.notify()
            }
        }
    }
    pub fn locate_current(&mut self, cx: &mut Context<Self>) -> bool {
        let height = self.list.viewport_bounds().size.height;
        let center =
            self.list.logical_scroll_top().item_ix + (height.as_f32() / (2. * SONG_PITCH)) as usize;
        if let Some(&i) = self.current_rows.iter().min_by_key(|i| i.abs_diff(center)) {
            self.list.scroll_to(ListOffset {
                item_ix: i,
                offset_in_item: px(0.),
            });
            let offset = self.list.scroll_px_offset_for_scrollbar();
            self.list.set_offset_from_scrollbar(point(
                px(0.),
                offset.y + (height - px(SONG_PITCH)) * 0.5,
            ));
            cx.notify();
            true
        } else {
            false
        }
    }
    fn find_current_rows(&mut self) {
        self.current_rows.clear();
        if let Some(id) = &self.current {
            self.current_rows.extend(
                self.songs
                    .iter()
                    .enumerate()
                    .filter_map(|(i, s)| (s.track["id"].as_str() == Some(id)).then_some(i + 2)),
            );
        }
    }
    fn alert(&mut self, text: String, cx: &mut Context<Self>) {
        self.notice_epoch += 1;
        let n = self.notice_epoch;
        self.notice = Some((n, text));
        cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            let _ = weak.update(cx, |s, cx| {
                if s.notice.as_ref().is_some_and(|(id, _)| *id == n) {
                    s.notice = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify()
    }
    fn session(&self) -> Option<Session> {
        match &self.access {
            Some(Access::Ready(s)) => Some(s.clone()),
            _ => None,
        }
    }
    fn open(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.rt.clone() else { return };
        self.generation += 1;
        let epoch = self.generation;
        self.error.clear();
        self.busy = true;
        self.access = None;
        self.songs = Default::default();
        self.total = 0;
        self.next = 0;
        self.more = false;
        self.current_rows.clear();
        self.notice = None;
        self.list.reset(3);
        self.transfer = Snapshot::default();
        let job = gpui_tokio::Tokio::spawn(cx, async move { Session::open(&rt).await });
        cx.spawn(async move |weak, cx| {
            let res = job.await;
            let _ = weak.update(cx, |s, cx| {
                if epoch != s.generation {
                    return;
                }
                s.busy = false;
                match res {
                    Ok(Ok(v)) => {
                        s.access = Some(v);
                        let session = s.session();
                        s.board.bind(session.as_ref());
                        if session.is_some() {
                            s.transfer = s.board.snapshot();
                            s.load(false, cx);
                            s.observe(cx)
                        }
                    }
                    Ok(Err(e)) => s.error = e.to_string(),
                    Err(e) => s.error = e.to_string(),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    fn load(&mut self, more: bool, cx: &mut Context<Self>) {
        let (Some(scope), Some(rt)) = (self.session(), self.rt.clone()) else {
            return;
        };
        if self.busy || more && !self.more {
            return;
        }
        self.busy = true;
        self.error.clear();
        let epoch = self.generation;
        let offset = if more { self.next } else { 0 };
        let job = gpui_tokio::Tokio::spawn(cx, async move { scope.page(&rt, offset).await });
        cx.spawn(async move |weak, cx| {
            let res = job.await;
            let _ = weak.update(cx, |s, cx| {
                if s.generation != epoch {
                    return;
                }
                s.busy = false;
                match res {
                    Ok(Ok(page)) => {
                        let old = s.songs.len();
                        if more {
                            Arc::make_mut(&mut s.songs).extend(page.items);
                            s.list.splice(old + 2..old + 2, s.songs.len() - old)
                        } else {
                            s.songs = Arc::new(page.items);
                            s.list
                                .reset_with_uniform_height(s.songs.len() + 3, px(SONG_PITCH));
                        }
                        s.find_current_rows();
                        s.total = page.total;
                        s.next = page.next_offset;
                        s.more = page.has_more;
                    }
                    Ok(Err(e)) => {
                        let msg = e.to_string();
                        if msg.contains("请先登录")
                            || msg.contains("未登录")
                            || msg.contains("登录状态已失效")
                        {
                            s.board.bind(None);
                            s.access = Some(Access::Guest);
                            s.songs = Default::default();
                            s.transfer = Default::default();
                            s.current_rows.clear();
                            s.list.reset(3);
                        } else if msg.contains("账号已变化") {
                            s.open(cx);
                            return;
                        } else {
                            s.error = msg
                        }
                    }
                    Err(e) => s.error = e.to_string(),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify();
    }
    fn play(&mut self, i: usize, cx: &mut Context<Self>) {
        let (Some(scope), Some(rt)) = (self.session(), self.rt.clone()) else {
            return;
        };
        self.play_cancel.store(true, Ordering::Release);
        self.play_cancel = Default::default();
        let cancel = self.play_cancel.clone();
        let task_cancel = cancel.clone();
        let songs = self.songs.clone();
        let job =
            gpui_tokio::Tokio::spawn(
                cx,
                async move { scope.play(&rt, &songs, i, task_cancel).await },
            );
        cx.spawn(async move |weak, cx| {
            let res = job.await;
            let _ = weak.update(cx, |s, cx| {
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                match res {
                    Ok(Ok(state)) => {
                        s.current = state.window.and_then(|w| w.current).map(|t| t.track_id);
                        s.find_current_rows();
                        (s.signal)(Signal::PlayingChanged);
                    }
                    Ok(Err(e)) => s.alert(e.to_string(), cx),
                    Err(e) => s.alert(e.to_string(), cx),
                }
                cx.notify()
            });
        })
        .detach();
    }
    fn choose(&mut self, cx: &mut Context<Self>) {
        let Some(scope) = self.session() else { return };
        if self.dialog {
            return;
        }
        self.dialog = true;
        let epoch = self.generation;
        static FILTER: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        let globs = FILTER.get_or_init(|| {
            cloud_drive::EXTENSIONS
                .iter()
                .map(|ext| format!("*.{ext}"))
                .collect::<Vec<_>>()
                .join(";")
        });
        let pick = cx.prompt_for_filtered_paths(
            PathPromptOptions {
                files: true,
                directories: false,
                multiple: true,
                prompt: Some("选择音频".into()),
            },
            ("音频文件", globs.as_str()),
        );
        cx.spawn(async move |weak, cx| {
            let picked = pick.await;
            let _ = weak.update(cx, |s, cx| {
                if s.generation != epoch {
                    return;
                }
                s.dialog = false;
                match picked {
                    Ok(Ok(Some(paths))) => {
                        let board = s.board.clone();
                        let job = cx
                            .background_executor()
                            .spawn(async move { board.select(&scope, paths) });
                        cx.spawn(async move |weak, cx| {
                            let r = job.await;
                            let _ = weak.update(cx, |s, cx| {
                                if s.generation != epoch {
                                    return;
                                }
                                if let Err(e) = r {
                                    s.alert(e.to_string(), cx)
                                }
                                s.transfer = s.board.snapshot();
                                cx.notify()
                            });
                        })
                        .detach();
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(e)) => s.alert(e.to_string(), cx),
                    Err(e) => s.alert(e.to_string(), cx),
                }
                cx.notify()
            });
        })
        .detach()
    }
    fn download(&mut self, i: usize, cx: &mut Context<Self>) {
        let (Some(scope), Some(rt), Some(song)) =
            (self.session(), self.rt.clone(), self.songs.get(i).cloned())
        else {
            return;
        };
        if self.dialog {
            return;
        }
        self.dialog = true;
        let epoch = self.generation;
        let name = cloud_drive::safe_filename(&song.file_name);
        let pick = cx.prompt_for_new_path(Path::new("."), Some(&name));
        cx.spawn(async move |weak, cx| {
            let dest = pick.await;
            let _ = weak.update(cx, |s, cx| {
                if epoch != s.generation {
                    return;
                }
                s.dialog = false;
                match dest {
                    Ok(Ok(Some(dest))) => {
                        let b = s.board.clone();
                        s.start(async move { b.download(rt, scope, &song, dest).await }, cx);
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(e)) => s.alert(e.to_string(), cx),
                    Err(e) => s.alert(e.to_string(), cx),
                }
                cx.notify()
            });
        })
        .detach()
    }
    fn start(
        &mut self,
        work: impl std::future::Future<Output = twilight_core::CoreResult<String>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let epoch = self.generation;
        let job = gpui_tokio::Tokio::spawn(cx, work);
        cx.spawn(async move |weak, cx| {
            let r = job.await;
            let _ = weak.update(cx, |s, cx| {
                if s.generation != epoch {
                    return;
                }
                match r {
                    Ok(Ok(_)) => s.observe(cx),
                    Ok(Err(e)) => s.alert(e.to_string(), cx),
                    Err(e) => s.alert(e.to_string(), cx),
                }
                cx.notify()
            });
        })
        .detach();
    }
    fn upload(&mut self, id: String, cx: &mut Context<Self>) {
        let (Some(scope), Some(rt)) = (self.session(), self.rt.clone()) else {
            return;
        };
        let b = self.board.clone();
        self.start(async move { b.upload(rt, scope, &id).await }, cx)
    }
    fn observe(&mut self, cx: &mut Context<Self>) {
        if self.observing {
            return;
        }
        self.observing = true;
        cx.spawn(async move |weak, cx| {
            loop {
                let Ok(again) = weak.update(cx, |s, cx| {
                    let old = s.transfer.uploads_completed;
                    s.transfer = s.board.snapshot();
                    let refresh = old != s.transfer.uploads_completed;
                    if refresh && s.active {
                        s.refresh_pending(cx)
                    }
                    let another = s.active && s.transfer.tasks.iter().any(|t| t.active());
                    s.observing = another;
                    if s.active {
                        cx.notify()
                    }
                    another
                }) else {
                    break;
                };
                if !again {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
            }
        })
        .detach()
    }
    fn refresh_pending(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            let epoch = self.generation;
            cx.spawn(async move |weak, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(200))
                        .await;
                    let ok = weak.update(cx, |s, cx| {
                        if epoch != s.generation || !s.active {
                            return false;
                        }
                        if s.busy {
                            return true;
                        }
                        s.load(false, cx);
                        false
                    });
                    if !matches!(ok, Ok(true)) {
                        break;
                    }
                }
            })
            .detach();
        } else {
            self.load(false, cx)
        }
    }
}
impl Drop for CloudLibrary {
    fn drop(&mut self) {
        self.play_cancel.store(true, Ordering::Release);
        self.board.bind(None);
    }
}
