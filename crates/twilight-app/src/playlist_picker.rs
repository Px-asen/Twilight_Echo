//! One picker for saved playlists, provider selections and search results.
use gpui::{
    Context, Entity, EventEmitter, FontWeight, Render, SharedString, Window, div, prelude::*, px,
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
use twilight_core::{
    BrowseSelection, ProviderBrowse, TwilightRuntime,
    queue_playlist::Provider,
    twilight_db::{manual_members::Members, playlist_batch as db, playlist_view::PlaylistSnapshot},
};
use twilight_ui::{ActiveThemeState, BohrInput};
#[cfg(all(test, windows))]
mod tests;

pub enum Input {
    Tracks(Vec<Value>),
    Members(Arc<Members>, bool),
    Imported(Arc<Members>, bool, usize),
    Browse(ProviderBrowse, BrowseSelection),
    Clean(Arc<PlaylistSnapshot>),
}
pub struct Closed {
    pub complete: bool,
    pub changed: bool,
}
impl EventEmitter<Closed> for Picker {}

#[derive(Clone)]
enum Write {
    Saved(db::Target),
    Cloud(Arc<Provider>, Value),
    Clean(Arc<PlaylistSnapshot>, HashSet<String>),
}
#[derive(Clone)]
struct Job {
    name: String,
    write: Write,
    rows: Arc<Vec<Value>>,
}
impl Job {
    fn count(&self) -> usize {
        match &self.write {
            Write::Clean(_, ids) => ids.len(),
            _ => self.rows.len(),
        }
    }
}
pub struct Picker {
    unmatched: usize,
    checking: HashSet<String>,
    check_failed: HashSet<String>,
    progress: Arc<AtomicUsize>,
    total: usize,
    rt: Arc<TwilightRuntime>,
    members: Option<Arc<Members>>,
    moving: bool,
    clean: Option<Arc<PlaylistSnapshot>>,
    browse: Option<ProviderBrowse>,
    duplicates: Vec<db::Duplicate>,
    lists: Vec<db::Destination>,
    cloud: Option<Arc<Provider>>,
    tracks: Arc<Vec<Value>>,
    hits: HashMap<String, usize>,
    query: String,
    name: String,
    creating: bool,
    checked: HashSet<String>,
    ready: bool,
    busy: bool,
    complete: bool,
    status: String,
    problems: Vec<(Job, String)>,
    added: usize,
    skipped: usize,
    submitted: usize,
    cancel: Arc<AtomicBool>,
}
impl Drop for Picker {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release)
    }
}

impl Picker {
    pub fn open(rt: Arc<TwilightRuntime>, input: Input, cx: &mut gpui::App) -> Entity<Self> {
        cx.new(|cx: &mut Context<Self>| {
            let (members, moving, unmatched) = match &input {
                Input::Imported(m, moving, total) => (
                    Some(m.clone()),
                    *moving,
                    total.saturating_sub(m.tracks.len()),
                ),
                Input::Members(m, moving) => (Some(m.clone()), *moving, 0),
                _ => (None, false, 0),
            };
            let clean = if let Input::Clean(view) = &input {
                Some(view.clone())
            } else {
                None
            };
            let cancel = Arc::new(AtomicBool::new(false));
            let browse = match &input {
                Input::Browse(scope, _) => Some(scope.clone()),
                _ => None,
            };
            if clean.is_none() {
                let db = rt.app().db().clone();
                let lists = cx
                    .background_executor()
                    .spawn(async move { db::destinations(&db) });
                cx.spawn(async move |weak, cx| {
                    let result = lists.await;
                    let _ = weak.update(cx, |s, cx| {
                        match result {
                            Ok(lists) => s.lists = lists,
                            Err(e) => s.status = e.to_string(),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            let runtime = rt.clone();
            let flag = cancel.clone();
            let task = gpui_tokio::Tokio::spawn(cx, async move {
                let db = runtime.app().db();
                let tracks = match input {
                    Input::Clean(v) => {
                        return Ok::<_, anyhow::Error>((
                            vec![],
                            HashMap::new(),
                            db::duplicates(db, &v)?,
                        ));
                    }
                    Input::Members(m, _) | Input::Imported(m, ..) => m.snapshots()?,
                    Input::Tracks(rows) => rows,
                    Input::Browse(scope, sel) => {
                        runtime
                            .playlist_selection_snapshots(&scope, &sel, &flag)
                            .await?
                    }
                };
                let hits = db::overlap(db, &tracks)?;
                Ok((tracks, hits, vec![]))
            });
            cx.spawn(async move |weak, cx| {
                let result = task.await;
                let _ = weak.update(cx, |s, cx| {
                    match result {
                        Ok(Ok((tracks, hits, dups))) => {
                            s.tracks = Arc::new(tracks);
                            s.hits = hits;
                            s.duplicates = dups;
                            s.ready = true;
                            s.status.clear();
                            if s.clean.is_some() {
                                s.checked = s
                                    .duplicates
                                    .iter()
                                    .filter(|d| d.exact)
                                    .map(|d| d.entry.clone())
                                    .collect();
                                s.status = if s.duplicates.is_empty() {
                                    "没有发现重复歌曲".into()
                                } else {
                                    "保留首次出现的条目。同名版本需手动勾选。".into()
                                };
                            } else if !s.moving {
                                s.load_cloud(cx);
                            }
                        }
                        Ok(Err(e)) => s.status = e.to_string(),
                        Err(e) => s.status = e.to_string(),
                    }
                    cx.notify()
                });
            })
            .detach();
            Self {
                rt,
                members,
                moving,
                unmatched,
                checking: Default::default(),
                check_failed: Default::default(),
                progress: Default::default(),
                total: 0,
                clean,
                browse,
                duplicates: vec![],
                lists: vec![],
                cloud: None,
                tracks: Default::default(),
                hits: HashMap::new(),
                query: String::new(),
                name: String::new(),
                creating: false,
                checked: HashSet::new(),
                ready: false,
                busy: false,
                complete: false,
                status: "正在检查歌曲…".into(),
                problems: vec![],
                added: 0,
                skipped: 0,
                submitted: 0,
                cancel,
            }
        })
    }

    fn load_cloud(&mut self, cx: &mut Context<Self>) {
        let source = |v: &Value| {
            v["source"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| v["id"].as_str()?.split_once(':').map(|s| s.0))
                .map(str::to_owned)
        };
        let Some(id) = self
            .tracks
            .first()
            .and_then(source)
            .filter(|id| id != "local")
        else {
            return;
        };
        if !self.tracks.iter().all(|t| source(t).as_ref() == Some(&id)) {
            return;
        }
        let rt = self.rt.clone();
        let task = gpui_tokio::Tokio::spawn(cx, async move { Provider::for_source(&rt, id).await });
        cx.spawn(async move |weak, cx| {
            let result = task.await;
            let _ = weak.update(cx, |s, cx| {
                if !s.busy && !s.complete && s.problems.is_empty() {
                    match result {
                        Ok(Ok(Some(provider))) => {
                            if let Some(err) = &provider.error {
                                s.status = err.clone()
                            } else if !provider.writable {
                                s.status = format!("{} 不支持写入平台歌单", provider.name)
                            }
                            s.cloud = Some(Arc::new(provider));
                        }
                        Ok(Err(e)) => s.status = e.to_string(),
                        _ => {}
                    }
                    cx.notify()
                }
            });
        })
        .detach();
    }
    // Only visible destinations enter preflight. A completed request repaints the
    // viewport, so scrolling or filtering never leaves a stale queue of reads.
    fn preflight(&mut self, key: String, cx: &mut Context<Self>) {
        if self.busy
            || self.complete
            || !self.problems.is_empty()
            || self.checking.len() >= 2
            || self.hits.contains_key(&key)
            || self.check_failed.contains(&key)
            || self.checking.contains(&key)
        {
            return;
        }
        let Some(provider) = self
            .cloud
            .clone()
            .filter(|p| p.writable && p.can_read_tracks)
        else {
            return;
        };
        let Some(id) = provider
            .playlists
            .iter()
            .find(|v| format!("remote:{}", v["id"]) == key)
            .map(|v| v["id"].clone())
        else {
            return;
        };
        self.checking.insert(key.clone());
        let rows = self.tracks.clone();
        let rt = self.rt.clone();
        let p = provider.clone();
        let task = gpui_tokio::Tokio::spawn(cx, async move {
            let result = p.missing_tracks(&rt, &id, &rows).await.ok()?;
            p.is_current(&rt).await.then_some(rows.len() - result.len())
        });
        cx.spawn(async move |weak, cx| {
            let result = task.await.ok().flatten();
            let _ = weak.update(cx, |s, cx| {
                s.checking.remove(&key);
                if !s.busy
                    && !s.complete
                    && s.problems.is_empty()
                    && s.cloud.as_ref().is_some_and(|p| p.same_account(&provider))
                {
                    if let Some(count) = result {
                        s.hits.insert(key, count);
                    } else {
                        s.check_failed.insert(key);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn cloud_note(&self, key: &str, readable: bool) -> String {
        match self.hits.get(key) {
            Some(&n) if n == self.tracks.len() => "已全部包含".into(),
            Some(n) => format!("已有 {n} 首"),
            None if !readable => "不支持查重".into(),
            None if self.check_failed.contains(key) => "查重失败".into(),
            None => "正在查重…".into(),
        }
    }
    fn toggle(&mut self, key: String, cx: &mut Context<Self>) {
        if !self.checked.remove(&key) {
            if self.moving {
                self.checked.clear();
                self.creating = false;
                self.name.clear()
            }
            self.checked.insert(key.clone());
            if key.starts_with("remote:") {
                self.check_failed.remove(&key);
                self.preflight(key, cx);
            }
        }
        cx.notify();
    }
    fn jobs(&self) -> Vec<Job> {
        let mut jobs = vec![];
        let mut push = |name: String, write: Write| {
            jobs.push(Job {
                name,
                write,
                rows: self.tracks.clone(),
            })
        };
        if let Some(v) = &self.clean {
            if !self.checked.is_empty() {
                push(
                    v.playlist.name.clone(),
                    Write::Clean(v.clone(), self.checked.clone()),
                )
            }
            return jobs;
        }
        for item in &self.lists {
            if self.checked.contains(&item.id) {
                push(
                    item.name.clone(),
                    Write::Saved(db::Target::Existing(item.id.clone())),
                );
            }
        }
        if self.creating && !self.name.trim().is_empty() {
            push(
                self.name.trim().into(),
                Write::Saved(db::Target::New(self.name.trim().into())),
            );
        }
        if let Some(p) = &self.cloud {
            for item in &p.playlists {
                if self.checked.contains(&format!("remote:{}", item["id"])) {
                    push(
                        item["name"].as_str().unwrap_or(&p.name).into(),
                        Write::Cloud(p.clone(), item["id"].clone()),
                    );
                }
            }
        }
        jobs
    }

    fn close(&self, cx: &mut Context<Self>) {
        if !self.busy {
            cx.emit(Closed {
                complete: self.complete,
                changed: self.complete || self.added + self.submitted + self.skipped > 0,
            })
        }
    }
    fn retry_new(&self) -> bool {
        self.problems
            .iter()
            .any(|(job, _)| matches!(job.write, Write::Saved(db::Target::New(_))))
    }
    fn confirm(&mut self, cx: &mut Context<Self>) {
        if !self.ready || self.busy || (self.retry_new() && self.name.trim().is_empty()) {
            return;
        }
        if self.complete {
            self.close(cx);
            return;
        }
        let jobs = if self.problems.is_empty() {
            self.jobs()
        } else {
            self.problems
                .drain(..)
                .map(|(mut j, _)| {
                    if let Write::Saved(db::Target::New(name)) = &mut j.write {
                        *name = self.name.trim().to_owned();
                        j.name = name.clone();
                    }
                    j
                })
                .collect()
        };
        if jobs.is_empty() {
            return;
        }
        self.busy = true;
        self.total = jobs.iter().map(Job::count).sum();
        let mut processed = 0;
        let mut parts = Vec::new();
        for j in jobs {
            if matches!(j.write, Write::Cloud(..)) {
                let mut seen = HashSet::new();
                let rows = j
                    .rows
                    .iter()
                    .filter(|t| seen.insert(t["id"].clone()))
                    .cloned()
                    .collect::<Vec<_>>();
                processed += j.rows.len() - rows.len();
                for chunk in rows.chunks(200) {
                    parts.push(Job {
                        rows: Arc::new(chunk.to_vec()),
                        ..j.clone()
                    })
                }
            } else {
                parts.push(j)
            }
        }
        self.skipped += processed;
        self.progress = Arc::new(AtomicUsize::new(processed));
        let progress = self.progress.clone();
        let rt = self.rt.clone();
        let members = self.members.clone();
        let moving = self.moving;
        let total = parts.len();
        self.status = "正在保存…".into();
        let watch = progress.clone();
        cx.spawn(async move |weak, cx| {
            let mut shown = 0;
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(60))
                    .await;
                if !weak
                    .update(cx, |s, cx| {
                        if !s.busy || !Arc::ptr_eq(&s.progress, &watch) {
                            return false;
                        }
                        let n = watch.load(Ordering::Relaxed);
                        if n != shown {
                            shown = n;
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
        let scope = self.browse.clone();
        let flag = self.cancel.clone();
        cx.notify();
        cx.spawn(async move |weak, cx| {
            for (i, job) in parts.into_iter().enumerate() {
                let browse = scope.clone();
                let runtime = rt.clone();
                let source = members.clone();
                let request = job.clone();
                let cancel = flag.clone();
                let meter = progress.clone();
                let end = processed + job.count();
                if weak
                    .update(cx, |s, cx| {
                        s.status = format!("正在处理 · {}", job.name);
                        cx.notify()
                    })
                    .is_err()
                {
                    return;
                }
                let handle = cx.update(|cx| {
                    gpui_tokio::Tokio::spawn(cx, async move {
                        if let Some(scope) = browse
                            && !runtime.cached_browse_is_current(&scope, &cancel).await
                        {
                            anyhow::bail!("音源或账号已变化，请重新选择");
                        }
                        let db = runtime.app().db();
                        let rows = &request.rows;
                        match &request.write {
                            Write::Saved(target) => {
                                let (_, added) = db::save_with_progress(
                                    db,
                                    target,
                                    rows,
                                    source.as_deref(),
                                    moving,
                                    &|n| meter.store(processed + n, Ordering::Relaxed),
                                )?;
                                Ok::<_, anyhow::Error>((added, rows.len() - added, 0, None))
                            }
                            Write::Cloud(p, id) => {
                                if !p.can_read_tracks {
                                    p.add_snapshots(&runtime, id, rows).await?;
                                    return Ok((0, 0, rows.len(), None));
                                }
                                let pending = p.missing_tracks(&runtime, id, rows).await?;
                                let skipped = rows.len() - pending.len();
                                meter.store(processed + skipped, Ordering::Relaxed);
                                if pending.is_empty() {
                                    return Ok((0, skipped, 0, None));
                                }
                                let write = p.add_snapshots(&runtime, id, &pending).await;
                                let (missing, reason) =
                                    match p.missing_tracks(&runtime, id, &pending).await {
                                        Ok(v) => (
                                            v,
                                            write
                                                .err()
                                                .map(|e| e.to_string())
                                                .unwrap_or_else(|| "平台尚未确认".into()),
                                        ),
                                        Err(e) => (pending, format!("结果未确认：{e}")),
                                    };
                                let confirmed = rows.len() - skipped - missing.len();
                                Ok((
                                    confirmed,
                                    skipped,
                                    0,
                                    (!missing.is_empty()).then_some((missing, reason)),
                                ))
                            }
                            Write::Clean(view, ids) => {
                                db::clean(db, view, ids)?;
                                Ok((ids.len(), 0, 0, None))
                            }
                        }
                    })
                });
                let result = handle
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|v| v.map_err(|e| e.to_string()));
                processed = end;
                progress.store(processed, Ordering::Relaxed);
                let _ = weak.update(cx, |s, cx| {
                    match result {
                        Ok((added, skipped, submitted, remaining)) => {
                            if let Some((rows, reason)) = remaining {
                                s.problems.push((
                                    Job {
                                        rows: Arc::new(rows),
                                        ..job
                                    },
                                    reason,
                                ))
                            }
                            s.added += added;
                            s.skipped += skipped;
                            s.submitted += submitted
                        }
                        Err(e) => s.problems.push((job, e)),
                    }
                    if i + 1 == total {
                        s.busy = false;
                        s.complete = s.problems.is_empty();
                        let failed = s.problems.iter().map(|(j, _)| j.count()).sum::<usize>();
                        s.status = if s.clean.is_some() {
                            format!("已清理 {} 条 · 失败 {failed} 条", s.added)
                        } else if s.moving && s.complete {
                            format!("已移动 {} 首，去重 {} 首", s.tracks.len(), s.skipped)
                        } else {
                            format!(
                                "新增 {} · 跳过 {} · 仅提交 {} · 待重试 {failed}",
                                s.added, s.skipped, s.submitted
                            )
                        };
                    }
                    cx.notify()
                });
            }
        })
        .detach();
    }
}

impl Render for Picker {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = ActiveThemeState::for_window(w, cx)
            .cloned()
            .unwrap_or_default();
        let p = theme.palette;
        let clean = self.clean.is_some();
        let frozen = self.busy || self.complete || !self.problems.is_empty();
        let n = self.tracks.len();
        let title = if clean {
            "检查重复歌曲".into()
        } else if self.moving {
            format!("移动 {n} 首到歌单")
        } else if n == 0 {
            "添加到歌单".into()
        } else {
            format!("添加 {n} 首到歌单")
        };
        let search = cx.entity();
        let cancel = cx.entity();
        let new = cx.entity();
        let mut body = div()
            .id("picker-list")
            .w_full()
            .min_h_0()
            .flex_1()
            .overflow_y_scroll();
        let query = self.query.trim().to_lowercase();
        let row = |key: String, label: String, note: String| {
            let checked = self.checked.contains(&key);
            let hover = p.primary_soft;
            {
                let audit_key = format!("pl-pick:{key}");
                let check = key.starts_with("remote:")
                    && self.cloud.as_ref().is_some_and(|p| p.can_read_tracks)
                    && !self.hits.contains_key(&key)
                    && !self.check_failed.contains(&key)
                    && !self.checking.contains(&key)
                    && self.checking.len() < 2;
                let dest = key.clone();
                let weak = cx.weak_entity();
                div().on_children_prepainted(move |b, w, cx| {
                    if check && b.iter().any(|r| r.intersects(&w.content_mask().bounds)) {
                        let _ = weak.update(cx, |s, cx| s.preflight(dest.clone(), cx));
                    }
                    twilight_ui::audit::record(audit_key.clone(), b, cx)
                })
            }
            .id(SharedString::from(format!("pl-pick:{key}")))
            .role(gpui::Role::Button)
            .aria_label(format!("{label} {note}"))
            .cursor_pointer()
            .w_full()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(10.))
            .h(px(42.))
            .rounded(px(6.))
            .when(checked, |d| d.bg(hover))
            .hover(move |s| s.bg(hover))
            .child(
                div()
                    .size(px(17.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(if checked { p.primary } else { p.fg_muted })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(checked, |d| {
                        d.bg(p.primary).text_color(p.on_accent).child("✓")
                    }),
            )
            .child(div().min_w_0().flex_1().truncate().child(label))
            .child(div().text_size(px(12.)).text_color(p.fg_muted).child(note))
            .on_click(cx.listener(move |s, _, _, cx| s.toggle(key.clone(), cx)))
        };
        let group = |label: String| {
            div()
                .px(px(10.))
                .py(px(7.))
                .text_size(px(12.))
                .text_color(p.fg_muted)
                .child(label)
        };
        let mut shown = 0;
        if !frozen {
            if clean {
                for item in &self.duplicates {
                    if item.label.to_lowercase().contains(&query) {
                        body = body.child(row(
                            item.entry.clone(),
                            item.label.clone(),
                            if item.exact {
                                "完全重复"
                            } else {
                                "不同版本"
                            }
                            .into(),
                        ));
                        shown += 1;
                    }
                }
            } else {
                let mut names = HashSet::new();
                let same = self
                    .lists
                    .iter()
                    .filter_map(|v| (!names.insert(v.name.as_str())).then_some(v.name.as_str()))
                    .collect::<HashSet<_>>();
                let mut prev = "";
                for v in &self.lists {
                    if self.members.as_ref().is_some_and(|m| m.playlist_id == v.id)
                        || !v.name.to_lowercase().contains(&query)
                    {
                        continue;
                    }
                    let tag = if v.recent {
                        "最近使用"
                    } else {
                        "我的歌单"
                    };
                    if tag != prev {
                        body = body.child(group(tag.into()));
                        prev = tag;
                    }
                    let mut note = if v.imported {
                        "导入副本 · ".to_string()
                    } else {
                        String::new()
                    };
                    if same.contains(v.name.as_str()) {
                        note += &format!(
                            "{} · ",
                            v.id.chars()
                                .rev()
                                .take(6)
                                .collect::<String>()
                                .chars()
                                .rev()
                                .collect::<String>()
                        );
                    }
                    note += &format!("{} 首", v.size);
                    if let Some(h) = self.hits.get(&v.id) {
                        note += &format!(" · 已有 {h} 首");
                    }
                    body = body.child(row(v.id.clone(), v.name.clone(), note));
                    shown += 1;
                }
                if let Some(provider) = &self.cloud {
                    let mut first = true;
                    for item in &provider.playlists {
                        let name = item["name"].as_str().unwrap_or("");
                        if !name.to_lowercase().contains(&query) {
                            continue;
                        }
                        if first {
                            body = body.child(group(format!("{} · 同步到平台", provider.name)));
                            first = false
                        }
                        body = body.child(row(
                            format!("remote:{}", item["id"]),
                            name.into(),
                            self.cloud_note(
                                &format!("remote:{}", item["id"]),
                                provider.can_read_tracks,
                            ),
                        ));
                        shown += 1;
                    }
                }
            }
            if shown == 0 && self.ready && !clean {
                body = body.child(group(
                    if query.is_empty() {
                        "暂无可用歌单"
                    } else {
                        "没有匹配的歌单"
                    }
                    .into(),
                ))
            }
        } else {
            for (job, err) in &self.problems {
                let state = if matches!(job.write, Write::Cloud(..)) {
                    "待确认"
                } else {
                    "未写入"
                };
                body = body.child(div().py(px(6.)).text_color(p.danger).child(format!(
                    "{} · {} 首{}：{}",
                    job.name,
                    job.count(),
                    state,
                    err.trim_start_matches("invalid argument: ")
                )));
                if let Write::Clean(_, ids) = &job.write {
                    for d in self.duplicates.iter().filter(|d| ids.contains(&d.entry)) {
                        body = body.child(div().text_color(p.fg_muted).child(d.label.clone()));
                    }
                } else {
                    for track in job.rows.iter() {
                        body = body.child(
                            div().text_color(p.fg_muted).child(
                                track["title"]
                                    .as_str()
                                    .or_else(|| track["id"].as_str())
                                    .unwrap_or("未知歌曲")
                                    .to_owned(),
                            ),
                        );
                    }
                }
            }
        }
        let count = self.checked.len() + usize::from(self.creating && !self.name.trim().is_empty());
        let enabled = !self.busy
            && self.ready
            && (!self.retry_new() || !self.name.trim().is_empty())
            && (count > 0 || self.complete || !self.problems.is_empty());
        let action = if self.busy {
            "处理中…".into()
        } else if self.complete {
            "完成".into()
        } else if !self.problems.is_empty() {
            "重试失败项".into()
        } else if clean {
            format!("移除 {count} 条")
        } else if self.moving {
            "确认移动".into()
        } else {
            format!("确认添加 ({count})")
        };
        let size = w.viewport_size();
        let height = if self.complete || self.busy {
            px(218.)
        } else {
            px(500.)
        };
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::rgba(0x00000066))
            .on_key_down(cx.listener(|s, e: &gpui::KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" {
                    s.close(cx)
                }
                cx.stop_propagation()
            }))
            .child(
                div()
                    .occlude()
                    .flex()
                    .flex_col()
                    .w(px(504.).min(size.width - px(28.)))
                    .max_w_full()
                    .h(height.min(size.height - px(48.)))
                    .max_h_full()
                    .gap(px(12.))
                    .p(px(20.))
                    .rounded(px(16.))
                    .bg(p.card_bg)
                    .shadow_lg()
                    .text_color(p.fg)
                    .text_size(px(14.))
                    .child(
                        div()
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .when(self.unmatched > 0, |d| {
                        d.child(
                            div()
                                .text_color(p.fg_muted)
                                .text_size(px(13.))
                                .child(format!("{} 首未匹配，保留在导入副本中", self.unmatched)),
                        )
                    })
                    .when(!frozen, |d| {
                        d.child(
                            div()
                                .flex()
                                .gap(px(10.))
                                .items_center()
                                .child(
                                    div().flex_1().min_w_0().child(
                                        BohrInput::new(
                                            "playlist-picker-search",
                                            self.query.clone(),
                                        )
                                        .placeholder(if clean {
                                            "搜索歌曲"
                                        } else {
                                            "搜索歌单"
                                        })
                                        .on_change(move |v, _, cx| {
                                            search.update(cx, |s, cx| {
                                                s.query = v;
                                                cx.notify()
                                            })
                                        })
                                        .on_cancel(
                                            move |_, cx| cancel.update(cx, |s, cx| s.close(cx)),
                                        ),
                                    ),
                                )
                                .when(!clean, |d| {
                                    d.child(
                                        div()
                                            .id("playlist-picker-create")
                                            .cursor_pointer()
                                            .text_color(p.primary)
                                            .child(if self.creating {
                                                "取消新建"
                                            } else {
                                                "＋ 新建歌单"
                                            })
                                            .on_click(cx.listener(|s, _, _, cx| {
                                                s.creating = !s.creating;
                                                if s.moving {
                                                    s.checked.clear()
                                                }
                                                cx.notify()
                                            })),
                                    )
                                }),
                        )
                    })
                    .when((self.creating && !frozen) || self.retry_new(), |d| {
                        d.child(
                            BohrInput::new("playlist-picker-name", self.name.clone())
                                .placeholder("歌单名称")
                                .select_on_mount(true)
                                .on_change(move |v, _, cx| {
                                    new.update(cx, |s, cx| {
                                        s.name = v;
                                        cx.notify()
                                    })
                                }),
                        )
                    })
                    .child(body)
                    .when(self.busy, |d| {
                        let done = self.progress.load(Ordering::Relaxed);
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(12.))
                                .child(
                                    div().flex_1().rounded_full().bg(p.subtle_bg).child(
                                        div().h(px(6.)).rounded_full().bg(p.primary).w(
                                            gpui::relative(done as f32 / self.total.max(1) as f32),
                                        ),
                                    ),
                                )
                                .child(format!("{done} / {} 首", self.total)),
                        )
                    })
                    .when(!self.status.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(13.))
                                .text_color(p.fg_muted)
                                .child(self.status.clone()),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .items_center()
                            .gap(px(16.))
                            .when(!self.complete && !self.busy, |d| {
                                d.child(
                                    div()
                                        .id("playlist-picker-dismiss")
                                        .cursor_pointer()
                                        .child("取消")
                                        .on_click(cx.listener(|s, _, _, cx| s.close(cx))),
                                )
                            })
                            .child(
                                div()
                                    .on_children_prepainted(|b, _, cx| {
                                        twilight_ui::audit::record(
                                            "playlist-picker-confirm".into(),
                                            b,
                                            cx,
                                        )
                                    })
                                    .id("playlist-picker-confirm")
                                    .px(px(16.))
                                    .py(px(9.))
                                    .rounded(px(8.))
                                    .bg(p.primary)
                                    .text_color(gpui::rgb(0xffffff))
                                    .when(!enabled, |d| d.opacity(0.4))
                                    .when(enabled, |d| {
                                        d.cursor_pointer()
                                            .on_click(cx.listener(|s, _, _, cx| s.confirm(cx)))
                                    })
                                    .child(action),
                            ),
                    ),
            )
    }
}
