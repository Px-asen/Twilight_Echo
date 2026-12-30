use super::{view::*, *};
use gpui::{
    AnyElement, ClipboardItem, Context, KeyDownEvent, MouseButton, Render, Role, SharedString,
    Window, div, px,
};
use std::{
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use twilight_ui::{ActiveThemeState, BohrPalette, BohrSelect, SelectOption};
mod batch;
#[cfg(all(test, windows))]
mod tests;
pub struct Detail {
    browsing: batch::Browsing,
    batch: batch::Batch,
    svc: Option<Arc<ExternalImports>>,
    covers: Option<crate::library_projection::CoverResolver>,
    art_rev: u64,
    signal: SendSignal,
    id: Option<String>,
    rev: u64,
    page: Value,
    query: String,
    sort: String,
    offset: usize,
    sort_open: bool,
    export_fmt: String,
    export_open: bool,
    request: Option<Task<()>>,
    listen: Option<Task<()>>,
    action: Option<Task<()>>,
    export_task: Option<Task<()>>,
    repair_task: Option<Task<()>>,
    cancel: Arc<AtomicBool>,
    pending: bool,
    repair_busy: bool,
    repair_plan: Option<twilight_core::maintenance::PlaylistRepairPlan>,
    error: String,
    notice: String,
    selected: Value,
    keywords: String,
    candidates: Vec<Value>,
    message: String,
    searching: bool,
    search: Option<Task<()>>,
    search_cancel: Arc<AtomicBool>,
}

fn direct_button(
    audit_id: &str,
    text: &str,
    primary: bool,
    enabled: bool,
    p: &BohrPalette,
    cx: &Context<Detail>,
    f: impl Fn(&mut Detail, &mut Context<Detail>) + 'static,
) -> AnyElement {
    let h = Rc::new(f);
    let k = h.clone();
    let audit_key = audit_id.to_owned();
    let body = row()
        .justify_center()
        .min_h(px(37.))
        .px(px(14.))
        .py(px(7.))
        .rounded(px(9.))
        .bg(if primary { p.primary } else { p.subtle_bg })
        .border_1()
        .border_color(if primary { p.primary } else { p.card_border })
        .child(label(
            text,
            14.,
            if primary { p.on_accent } else { p.neutral_900 },
            false,
        ))
        .id(SharedString::from(audit_key.clone()))
        .role(Role::Button)
        .aria_label(text.to_owned())
        .when(enabled, |d| {
            d.tab_index(0)
                .cursor_pointer()
                .hover(|d| d.opacity(0.84))
                .focus_visible(|d| d.border_2())
                .on_click(cx.listener(move |s, _, _, cx| {
                    cx.stop_propagation();
                    h(s, cx);
                }))
                .on_key_down(cx.listener(move |s, e: &KeyDownEvent, _, cx| {
                    if matches!(e.keystroke.key.as_str(), "space" | "enter") {
                        cx.stop_propagation();
                        k(s, cx);
                    }
                }))
        })
        .when(!enabled, |d| d.opacity(0.52));
    div()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(audit_key.clone(), b, cx))
        .child(body)
        .into_any_element()
}
fn source(e: &Value) -> &str {
    match e["resolution"]["state"].as_str().unwrap_or("") {
        "pending" => "等待匹配",
        "local" => "本地音乐",
        "streaming" => e["sourceName"].as_str().unwrap_or("流媒体"),
        "missing" => "无可用音源",
        "ambiguous" => "版本待确认",
        "login" => "待登录 / 授权",
        "network" => "网络错误",
        "rate-limit" => "请求限流",
        "cancelled" => "已取消",
        _ => "等待匹配",
    }
}
fn playable(e: &Value) -> bool {
    e["resolution"]["track"].is_object()
        && matches!(
            e["resolution"]["state"].as_str(),
            Some("local" | "streaming")
        )
}
fn clock(v: &Value) -> String {
    let t = v.as_f64().unwrap_or(0.) as usize;
    if t == 0 {
        "—".into()
    } else {
        format!("{}:{:02}", t / 60, t % 60)
    }
}
impl Detail {
    pub fn new(svc: Option<Arc<ExternalImports>>, signal: SendSignal) -> Self {
        let covers = svc
            .as_ref()
            .and_then(|s| s.runtime().ok())
            .map(|r| crate::library_projection::CoverResolver::new(&r));
        Self {
            browsing: Default::default(),
            batch: Default::default(),
            svc,
            covers,
            art_rev: 0,
            signal,
            id: None,
            rev: 0,
            page: Value::Null,
            query: String::new(),
            sort: "playlist".into(),
            offset: 0,
            sort_open: false,
            export_fmt: "m3u8".into(),
            export_open: false,
            request: None,
            listen: None,
            action: None,
            export_task: None,
            repair_task: None,
            cancel: Arc::default(),
            pending: false,
            repair_busy: false,
            repair_plan: None,
            error: String::new(),
            notice: String::new(),
            selected: Value::Null,
            keywords: String::new(),
            candidates: vec![],
            message: String::new(),
            searching: false,
            search: None,
            search_cancel: Arc::default(),
        }
    }
    pub fn observed(&self) -> Value {
        json!({"id":self.id,"rows":list(&self.page["rows"]).len(),"total":self.page["total"],"offset":self.offset,"counts":self.page["counts"],"matching":self.page["progress"]["running"],"selected":self.selected["entryId"],"candidates":self.candidates.len(),"pending":self.pending,"hasError":!self.error.is_empty()})
    }
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.rev += 1;
        self.remember();
        self.page = Value::Null;
        self.request = None;
        self.listen = None;
        self.action = None;
        self.export_task = None;
        self.repair_task = None;
        self.cancel.store(true, Ordering::Release);
        self.cancel = Arc::default();
        self.pending = false;
        self.repair_busy = false;
        self.repair_plan = None;
        self.export_open = false;
        self.error.clear();
        self.notice.clear();
        self.close_match();
        cx.notify();
    }
    pub fn enter(&mut self, id: String, cx: &mut Context<Self>) {
        self.leave(cx);
        self.restore_browse(&id);
        self.id = Some(id);
        self.sort_open = false;
        self.export_fmt = "m3u8".into();
        self.export_open = false;
        self.load(true, cx);
        let rev = self.rev;
        self.listen = Some(cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(750))
                    .await;
                if !weak
                    .update(cx, |s, cx| {
                        if s.rev != rev {
                            return false;
                        }
                        if let Some(r) = s.svc.as_ref().and_then(|v| v.runtime().ok()) {
                            let next = r.artwork().revision();
                            if next != s.art_rev {
                                s.art_rev = next;
                                cx.notify();
                            }
                        }
                        if s.request.is_none() && !s.pending && s.error.is_empty() {
                            s.load(false, cx);
                        }
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        }));
    }
    pub fn back(&mut self, cx: &mut Context<Self>) -> bool {
        if self.selected.is_object() {
            self.close_match();
            cx.notify();
            true
        } else if self.export_open {
            self.export_open = false;
            cx.notify();
            true
        } else if self.sort_open {
            self.sort_open = false;
            cx.notify();
            true
        } else if self.batch.active {
            self.batch = Default::default();
            cx.notify();
            true
        } else {
            false
        }
    }
    fn load(&mut self, first: bool, cx: &mut Context<Self>) {
        let (Some(svc), Some(id)) = (self.svc.clone(), self.id.clone()) else {
            return;
        };
        let rev = self.rev;
        let same = self.page["query"] == self.query
            && self.page["sort"] == self.sort
            && self.page["offset"].as_u64() == Some(self.offset as u64);
        let q = json!({"id":id,"query":self.query,"sort":self.sort,"offset":self.offset,"since":same.then_some(&self.page["revision"])});
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            svc.act(if first { "detail" } else { "rows" }, q).await
        });
        self.request = Some(cx.spawn(async move |this, cx| {
            let out = job.await.map_err(|e| e.to_string()).and_then(|v| v);
            let _ = this.update(cx, |s, cx| {
                if rev != s.rev {
                    return;
                }
                s.request = None;
                match out {
                    Ok(v) => {
                        if v["unchanged"] == true {
                            if s.page["progress"] != v["progress"] {
                                s.page["progress"] = v["progress"].clone();
                                cx.notify();
                            }
                            return;
                        }
                        s.offset = v["offset"].as_u64().unwrap_or(0) as usize;
                        if v != s.page {
                            s.page = v;
                            s.sync_browse();
                            cx.notify();
                        }
                    }
                    Err(e) => {
                        s.error = e;
                        cx.notify();
                    }
                }
            });
        }));
    }
    fn run(
        &mut self,
        cx: &mut Context<Self>,
        work: impl Future<Output = Result<Value>> + Send + 'static,
        done: impl FnOnce(&mut Self, Value, &mut Context<Self>) + 'static,
    ) {
        if self.pending {
            return;
        }
        self.pending = true;
        self.error.clear();
        self.message.clear();
        let rev = self.rev;
        let job = gpui_tokio::Tokio::spawn(cx, work);
        self.action = Some(cx.spawn(async move |weak, cx| {
            let out = job.await.map_err(|e| e.to_string()).and_then(|v| v);
            let _ = weak.update(cx, |s, cx| {
                if s.rev == rev {
                    s.pending = false;
                    match out {
                        Ok(value) => done(s, value, cx),
                        Err(e) if s.selected.is_object() => s.message = e,
                        Err(e) => s.error = e,
                    }
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }
    fn play(&mut self, entry: Option<String>, cx: &mut Context<Self>) {
        let (Some(id), Some(svc)) = (self.id.clone(), self.svc.clone()) else {
            return;
        };
        let c = self.cancel.clone();
        self.run(
            cx,
            async move {
                svc.play(id, entry, c).await?;
                Ok(Value::Null)
            },
            |s, _, _| (s.signal)(Signal::Playing),
        );
    }
    fn cmd(&mut self, op: &'static str, extra: Value, close: bool, cx: &mut Context<Self>) {
        let (Some(id), Some(svc)) = (self.id.clone(), self.svc.clone()) else {
            return;
        };
        let mut arg = extra;
        arg["id"] = id.into();
        self.run(cx, async move { svc.act(op, arg).await }, move |s, _, cx| {
            if close {
                s.close_match();
            }
            s.load(false, cx);
        });
    }
    fn close_match(&mut self) {
        self.selected = Value::Null;
        self.candidates.clear();
        self.keywords.clear();
        self.message.clear();
        self.search = None;
        self.searching = false;
        self.search_cancel.store(true, Ordering::Release);
        self.search_cancel = Arc::default();
    }
    fn open_match(&mut self, e: &Value, cx: &mut Context<Self>) {
        self.close_match();
        self.selected = e.clone();
        self.keywords = [
            val(&e["original"], "title", ""),
            val(&e["original"], "artist", ""),
        ]
        .join(" ")
        .trim()
        .into();
        cx.notify();
    }
    fn search(&mut self, cx: &mut Context<Self>) {
        let Some(svc) = self.svc.clone() else {
            return;
        };
        let q = self.keywords.trim().to_owned();
        if q.is_empty() {
            return;
        }
        self.search_cancel.store(true, Ordering::Release);
        self.search_cancel = Arc::default();
        let cancel = self.search_cancel.clone();
        self.searching = true;
        self.message.clear();
        self.candidates.clear();
        let io = gpui_tokio::Tokio::spawn(cx, async move { svc.candidates(&q, cancel).await });
        self.search = Some(cx.spawn(async move |w, cx| {
            let r = io.await.map_err(|e| e.to_string()).and_then(|v| v);
            let _ = w.update(cx, |s, cx| {
                s.searching = false;
                match r {
                    Ok(v) => s.candidates = list(&v).to_vec(),
                    Err(e) => s.message = e,
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn operate(&mut self, op: &'static str, choice: Option<String>, cx: &mut Context<Self>) {
        let arg = json!({"choice":choice,"generation":self.page["data"]["generation"],"entryRevision":self.selected["revision"],"entryId":self.selected["entryId"]});
        self.cmd(op, arg, true, cx)
    }
    fn copy(e: &Value, cx: &mut Context<Self>) {
        let s = ["title", "artist"]
            .iter()
            .filter_map(|k| e["original"][k].as_str().filter(|s| !s.is_empty()))
            .collect::<Vec<_>>()
            .join(" - ");
        cx.write_to_clipboard(ClipboardItem::new_string(s));
    }
    fn export(&mut self, cx: &mut Context<Self>) {
        if self.pending || self.repair_busy {
            return;
        }
        let (Some(id), Some(svc)) = (self.id.clone(), self.svc.clone()) else {
            return;
        };
        let fmt = self.export_fmt.clone();
        let format =
            twilight_core::twilight_media::playlists::PlaylistExportFormat::from_str_lossy(&fmt)
                .unwrap_or(twilight_core::twilight_media::playlists::PlaylistExportFormat::M3u8);
        let ext = format.extension().to_string();
        let raw_name = val(&self.page, "name", "playlist");
        let suggested =
            twilight_core::twilight_media::playlists::sanitize_playlist_filename(raw_name, format);
        let default_dir = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let picker = cx.prompt_for_new_path(&default_dir, Some(&suggested));
        self.pending = true;
        self.export_open = false;
        self.error.clear();
        self.notice.clear();
        let rev = self.rev;
        self.export_task = Some(cx.spawn(async move |this, cx| {
            let picked = picker
                .await
                .map_err(|e| e.to_string())
                .and_then(|v| v.map_err(|e| e.to_string()));
            let _ = this.update(cx, |s, cx| {
                if s.rev != rev {
                    return;
                }
                match picked {
                    Ok(Some(mut dest)) => {
                        if dest.extension().is_none() {
                            dest.set_extension(&ext);
                        }
                        let io = gpui_tokio::Tokio::spawn(cx, async move {
                            svc.export_playlist(id, fmt, dest, false).await
                        });
                        s.export_task = Some(cx.spawn(async move |weak, cx| {
                            let res = io.await.map_err(|e| e.to_string()).and_then(|v| v);
                            let _ = weak.update(cx, |s, cx| {
                                if s.rev != rev {
                                    return;
                                }
                                s.pending = false;
                                match res {
                                    Ok(msg) => s.notice = msg,
                                    Err(e) => s.error = e,
                                }
                                cx.notify();
                            });
                        }));
                    }
                    Ok(None) => {
                        s.pending = false;
                    }
                    Err(e) => {
                        s.pending = false;
                        s.error = e;
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn pick_repair_folder(&mut self, cx: &mut Context<Self>) {
        if self.pending || self.repair_busy {
            return;
        }
        let (Some(id), Some(svc)) = (self.id.clone(), self.svc.clone()) else {
            return;
        };
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择音乐文件夹以修复缺失歌曲".into()),
        });
        self.repair_busy = true;
        self.export_open = false;
        self.error.clear();
        self.notice.clear();
        let rev = self.rev;
        self.repair_task = Some(cx.spawn(async move |this, cx| {
            let picked = picker
                .await
                .map_err(|e| e.to_string())
                .and_then(|v| v.map_err(|e| e.to_string()))
                .map(|s| s.and_then(|p| p.into_iter().next()));
            let _ = this.update(cx, |s, cx| {
                if s.rev != rev {
                    return;
                }
                match picked {
                    Ok(Some(folder)) => {
                        let io = gpui_tokio::Tokio::spawn(cx, async move {
                            svc.preview_repair_folder(id, folder).await
                        });
                        s.repair_task = Some(cx.spawn(async move |weak, cx| {
                            let res = io.await.map_err(|e| e.to_string()).and_then(|v| v);
                            let _ = weak.update(cx, |s, cx| {
                                if s.rev != rev {
                                    return;
                                }
                                s.repair_busy = false;
                                match res {
                                    Ok(plan) => {
                                        s.notice = format!(
                                            "已扫描 {} 个文件：可修复 {} 首，存在歧义 {} 首，未解决 {} 首（缺失 {} 首）",
                                            plan.scanned_files,
                                            plan.relocations.len(),
                                            plan.ambiguous.len(),
                                            plan.unresolved.len(),
                                            plan.missing_count
                                        );
                                        s.repair_plan = Some(plan);
                                    }
                                    Err(e) => s.error = e,
                                }
                                cx.notify();
                            });
                        }));
                    }
                    Ok(None) => {
                        s.repair_busy = false;
                    }
                    Err(e) => {
                        s.repair_busy = false;
                        s.error = e;
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn commit_repair(&mut self, cx: &mut Context<Self>) {
        if self.pending || self.repair_busy {
            return;
        }
        let (Some(svc), Some(plan)) = (self.svc.clone(), self.repair_plan.take()) else {
            return;
        };
        self.repair_busy = true;
        self.error.clear();
        self.notice.clear();
        let rev = self.rev;
        let io = gpui_tokio::Tokio::spawn(cx, async move { svc.commit_repair_folder(plan).await });
        self.repair_task = Some(cx.spawn(async move |weak, cx| {
            let res = io.await.map_err(|e| e.to_string()).and_then(|v| v);
            let _ = weak.update(cx, |s, cx| {
                if s.rev != rev {
                    return;
                }
                s.repair_busy = false;
                match res {
                    Ok(msg) => {
                        s.notice = msg;
                        s.load(false, cx);
                    }
                    Err(e) => s.error = e,
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn head(&self, p: &BohrPalette, compact: bool, cx: &Context<Self>) -> gpui::Div {
        let counts = &self.page["counts"];
        let n = |k: &str| counts[k].as_i64().unwrap_or(0);
        let all = counts
            .as_object()
            .into_iter()
            .flat_map(|v| v.values())
            .filter_map(Value::as_i64)
            .sum::<i64>();
        let running = self.page["progress"]["running"] == true;
        let pending = ["login", "network", "rate-limit", "cancelled"]
            .iter()
            .map(|k| n(k))
            .sum::<i64>();
        let mut h = col()
            .gap(px(24.))
            .child(
                row().child(action(
                    "detail-back",
                    row()
                        .py(px(5.))
                        .child(label("← 返回歌单", 13., p.fg_muted, false)),
                    "返回歌单",
                    true,
                    cx,
                    |s, _| (s.signal)(Signal::Back),
                )),
            )
            .child(
                row()
                    .gap(px(26.))
                    .child(
                        col()
                            .size(px(if compact { 115. } else { 148. }))
                            .flex_shrink_0()
                            .rounded(px(18.))
                            .border_1()
                            .border_color(p.card_border)
                            .bg(gpui::linear_gradient(
                                145.,
                                gpui::linear_color_stop(p.card_bg.blend(p.primary.alpha(0.2)), 0.),
                                gpui::linear_color_stop(p.subtle_bg, 1.),
                            ))
                            .items_center()
                            .justify_center()
                            .child(
                                label("≋", 65., p.primary, false)
                                    .h(px(65.))
                                    .line_height(px(65.)),
                            )
                            .child(label("I M P O R T E D", 9., p.primary, false).mt(px(12.))),
                    )
                    .child(
                        col()
                            .flex_1()
                            .gap(px(10.))
                            .child(label(
                                format!(
                                    "外部歌单 · {}",
                                    val(&self.page["data"]["source"], "label", "")
                                ),
                                12.,
                                p.fg_muted,
                                false,
                            ))
                            .child(label(
                                val(&self.page, "name", "正在读取歌单…"),
                                if compact { 25. } else { 30. },
                                p.neutral_900,
                                true,
                            ))
                            .child(label(
                                format!(
                                    "{all} 首    已匹配 {}    未匹配 {}    失败 {pending}",
                                    n("local")+n("streaming"),
                                    n("missing")+n("ambiguous")+n("pending")
                                ),
                                13.,
                                p.fg_muted,
                                false,
                            ))
                            .child(
                                row()
                                    .gap(px(8.))
                                    .flex_wrap()
                                    .child(button(
                                        "detail-play",
                                        "▶ 播放可用歌曲",
                                        true,
                                        n("local") + n("streaming") > 0 && !self.pending,
                                        p,
                                        cx,
                                        |s, cx| s.play(None, cx),
                                    ))
                                    .child(button(
                                        "detail-update",
                                        "手动更新",
                                        false,
                                        !self.pending,
                                        p,
                                        cx,
                                        |s, _| {
                                            if let Some(id) = &s.id {
                                                (s.signal)(Signal::Refresh(id.clone()));
                                            }
                                        },
                                    ))
                                    .when(!running && self.page["retryIds"].as_array().is_some_and(|v|!v.is_empty()),|d|
                                        d.child(button("detail-retry-failed","重试失败和缺失项",false,!self.pending,p,cx,|s,cx|{
                                            let entries=s.page["retryIds"].clone();
                                            if entries.as_array().is_some_and(|v|!v.is_empty()){
                                                s.cmd("match",json!({"entries":entries}),false,cx)
                                            }
                                        })))
                                    .child(button(
                                        "detail-rematch",
                                        if running {
                                            "取消补全"
                                        } else {
                                            "重新匹配"
                                        },
                                        false,
                                        !self.pending,
                                        p,
                                        cx,
                                        move |s, cx| {
                                            s.cmd(
                                                if running { "pause" } else { "match" },
                                                json!({}),
                                                false,
                                                cx,
                                            )
                                        },
                                    ))
                                    .child({
                                        let fmt_toggle = cx.weak_entity();
                                        let fmt_select = fmt_toggle.clone();
                                        let export_select = BohrSelect::new(
                                            "import-detail-export-format",
                                            self.export_fmt.clone(),
                                            [
                                                ("m3u8", "M3U8"),
                                                ("m3u", "M3U"),
                                                ("pls", "PLS"),
                                                ("xspf", "XSPF"),
                                                ("csv", "CSV"),
                                            ]
                                            .into_iter()
                                            .map(|(v, t)| SelectOption::new(v, t))
                                            .collect(),
                                        )
                                        .open(self.export_open)
                                        .disabled(self.pending || self.repair_busy)
                                        .on_toggle(move |open, _, cx| {
                                            let _ = fmt_toggle.update(cx, |s, cx| {
                                                s.export_open = open;
                                                if open {
                                                    s.sort_open = false;
                                                }
                                                cx.notify();
                                            });
                                        })
                                        .on_select(move |v, _, cx| {
                                            let _ = fmt_select.update(cx, |s, cx| {
                                                s.export_fmt = v.to_string();
                                                s.export_open = false;
                                                cx.notify();
                                            });
                                        });
                                        audit("detail-export-format", export_select)
                                    })
                                    .child(button(
                                        "detail-export",
                                        "导出歌单",
                                        false,
                                        !self.pending && !self.repair_busy,
                                        p,
                                        cx,
                                        |s, cx| s.export(cx),
                                    ))
                                    .child(direct_button(
                                        "playlist-repair-imported",
                                        if self.repair_busy {
                                            "扫描修复中…"
                                        } else {
                                            "修复本地缺失"
                                        },
                                        false,
                                        !self.pending && !self.repair_busy,
                                        p,
                                        cx,
                                        |s, cx| s.pick_repair_folder(cx),
                                    )),
                            ),
                    ),
            );
        if self.page["data"]["complete"] == false {
            h = h.child(
                label(
                    format!(
                        "歌单尚未完整读取 · 已读取 {all} / {} 条。{}",
                        self.page["data"]["expectedTotal"],
                        val(&self.page["data"], "readError", "正在读取后续页面…")
                    ),
                    13.,
                    p.warning,
                    false,
                )
                .p(px(14.))
                .bg(p.subtle_bg),
            );
        }
        if running {
            h = h.child(label(
                format!(
                    "正在补全音源 {} / {}　仅关联播放来源，不下载音乐",
                    self.page["progress"]["done"], self.page["progress"]["total"]
                ),
                13.,
                p.primary,
                false,
            ));
        }
        h
    }
    fn chooser(
        &self,
        p: &BohrPalette,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let e = &self.selected;
        let trap = modal_focus(
            w,
            cx,
            format!("external-match-{}-{}", self.rev, val(e, "entryId", "")),
        );
        let mut d = col()
            .id("import-match-scroll")
            .track_focus(&trap)
            .tab_stop(false)
            .capture_key_down(move |e, w, cx| trap_tab(&trap, e, w, cx))
            .tab_group()
            .role(Role::Dialog)
            .aria_label("歌曲信息与手动选源")
            .overflow_y_scroll()
            .w(px((w.viewport_size().width.as_f32() - 56.).min(670.)))
            .max_h(px(w.viewport_size().height.as_f32() * 0.8))
            .p(px(26.))
            .gap(px(12.))
            .rounded(px(18.))
            .bg(p.card_bg)
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                row()
                    .justify_between()
                    .child(label("歌曲信息与手动选源", 19., p.neutral_900, true))
                    .child(button("match-close", "×", false, true, p, cx, |s, cx| {
                        s.close_match();
                        cx.notify();
                    })),
            )
            .child(label(
                val(&e["original"], "title", "信息缺失"),
                18.,
                p.neutral_900,
                true,
            ))
            .child(label(
                format!(
                    "{} · {} · {}",
                    val(&e["original"], "artist", "艺术家未提供"),
                    val(&e["original"], "album", "专辑未提供"),
                    clock(&e["original"]["duration"])
                ),
                13.,
                p.fg_muted,
                false,
            ))
            .child(label(
                ["platform", "platformId", "isrc"]
                    .iter()
                    .filter_map(|k| e["original"][k].as_str())
                    .collect::<Vec<_>>()
                    .join("　"),
                12.,
                p.fg_muted,
                false,
            ))
            .child(
                label(
                    val(&e["resolution"], "message", source(e)),
                    13.,
                    p.fg_muted,
                    false,
                )
                .p(px(12.))
                .rounded(px(8.))
                .bg(p.subtle_bg),
            )
            .child(
                row()
                    .gap(px(8.))
                    .child(div().flex_1().child(input(
                        "match-input",
                        "",
                        "输入歌名或艺术家",
                        &self.keywords,
                        false,
                        false,
                        p,
                        cx,
                        |s, v, _| s.keywords = v,
                        |s, cx| s.search(cx),
                    )))
                    .child(button(
                        "match-search",
                        if self.searching {
                            "搜索中…"
                        } else {
                            "搜索音源"
                        },
                        true,
                        !self.searching && !self.keywords.trim().is_empty(),
                        p,
                        cx,
                        |s, cx| s.search(cx),
                    )),
            );
        if !self.message.is_empty() {
            d = d.child(label(&self.message, 13., p.danger, false));
        }
        for (i, t) in self.candidates.iter().enumerate() {
            let choice = val(t, "choice", "").to_string();
            d = d.child(
                row()
                    .gap(px(10.))
                    .justify_between()
                    .child(
                        col()
                            .flex_1()
                            .child(label(val(t, "title", ""), 14., p.neutral_900, true))
                            .child(label(
                                format!(
                                    "{} · {} · {} · {}",
                                    val(t, "artist", ""),
                                    val(t, "album", ""),
                                    clock(&t["duration"]),
                                    val(t, "source", "本地")
                                ),
                                12.,
                                p.fg_muted,
                                false,
                            )),
                    )
                    .child(button(
                        &format!("bind-{i}"),
                        "绑定",
                        false,
                        !self.pending,
                        p,
                        cx,
                        move |s, cx| s.operate("bind", Some(choice.clone()), cx),
                    )),
            );
        }
        d = d.child(
            row()
                .gap(px(6.))
                .flex_wrap()
                .child(button(
                    "match-copy",
                    "复制歌名",
                    false,
                    true,
                    p,
                    cx,
                    |s, cx| Self::copy(&s.selected, cx),
                ))
                .child(button(
                    "unbind",
                    "清除绑定并重匹配",
                    false,
                    !self.pending,
                    p,
                    cx,
                    |s, cx| s.operate("bind", None, cx),
                ))
                .child(button(
                    "rematch-one",
                    "重试此条目",
                    false,
                    !self.pending,
                    p,
                    cx,
                    |s, cx| {
                        s.cmd(
                            "match",
                            json!({"entries":[s.selected["entryId"]]}),
                            true,
                            cx,
                        )
                    },
                ))
                .child(button(
                    "remove-one",
                    "移除此条目",
                    false,
                    !self.pending,
                    p,
                    cx,
                    |s, cx| s.operate("remove", None, cx),
                )),
        );
        col()
            .id("import-match-overlay")
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .bg(gpui::rgba(0x0000007a))
            .occlude()
            .on_click(cx.listener(|s, _, _, cx| {
                s.close_match();
                cx.notify();
            }))
            .child(d)
    }
}
impl Render for Detail {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let compact = w.viewport_size().width.as_f32() <= 900.;
        let handle = cx.weak_entity();
        let selected = handle.clone();
        let select = BohrSelect::new(
            "import-sort",
            self.sort.clone(),
            [
                ("playlist", "原始顺序"),
                ("unmatched","仅未匹配"),
                ("failed","仅失败"),
                ("title", "按歌名"),
                ("artist", "按艺术家"),
                ("album", "按专辑"),
                ("duration", "按时长"),
            ]
            .into_iter()
            .map(|(v, t)| SelectOption::new(v, t))
            .collect(),
        )
        .open(self.sort_open)
        .on_toggle(move |v, _, cx| {
            let _ = handle.update(cx, |s, cx| {
                s.sort_open = v;
                if v {
                    s.export_open = false;
                }
                cx.notify();
            });
        })
        .on_select(move |v, _, cx| {
            let _ = selected.update(cx, |s, cx| {
                s.sort = v.to_string();
                s.reset_page(0);
                s.sort_open = false;
                s.load(false, cx);
                cx.notify();
            });
        });
        let mut body = col()
            .id("import-detail-scroll")
            .track_scroll(&self.browsing.scroll)
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px((w.viewport_size().width.as_f32() * 0.044).min(48.)))
            .pt(px(24.))
            .pb(px(110.))
            .gap(px(18.))
            .child(self.head(&p, compact, cx))
            .child(
                row()
                    .gap(px(12.))
                    .justify_between()
                    .child(
                        div()
                            .w(px((w.viewport_size().width.as_f32() * 0.45).min(320.)))
                            .child(input(
                                "detail-query",
                                "",
                                "搜索歌名、艺术家或专辑",
                                &self.query,
                                false,
                                false,
                                &p,
                                cx,
                                |s, v, cx| {
                                    s.query = v;
                                    s.reset_page(0);
                                    s.load(false, cx);
                                },
                                |_, _| {},
                            )),
                    )
                    .when(!self.batch.active, |d| d.child(button(
                        "batch-start", "批量管理", false, !self.pending, &p, cx,
                        |s, cx| { s.batch.active = true; cx.notify(); },
                    )))
                    .child(select),
            );
        if !self.error.is_empty() {
            body = body.child(
                row()
                    .gap(px(6.))
                    .child(label(&self.error, 13., p.danger, false))
                    .child(button(
                        "detail-retry",
                        "重试",
                        false,
                        true,
                        &p,
                        cx,
                        |s, cx| {
                            s.error.clear();
                            s.load(true, cx);
                        },
                    )),
            );
        }
        if !self.notice.is_empty() {
            body = body.child(
                row()
                    .justify_between()
                    .gap(px(10.))
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(9.))
                    .bg(p.subtle_bg)
                    .border_1()
                    .border_color(p.card_border)
                    .child(label(&self.notice, 13., p.neutral_900, false).flex_1())
                    .child(button(
                        "detail-notice-dismiss",
                        "×",
                        false,
                        true,
                        &p,
                        cx,
                        |s, cx| {
                            s.notice.clear();
                            cx.notify();
                        },
                    )),
            );
        }
        if let Some(plan) = &self.repair_plan {
            let reloc_count = plan.relocations.len();
            let ambig_count = plan.ambiguous.len();
            let unres_count = plan.unresolved.len();
            body = body.child(
                row()
                    .justify_between()
                    .flex_wrap()
                    .gap(px(12.))
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(10.))
                    .bg(p.subtle_bg)
                    .border_1()
                    .border_color(p.primary)
                    .child(
                        col()
                            .flex_1()
                            .gap(px(4.))
                            .child(label(
                                format!(
                                    "修复预览：{} · 扫描 {} 个文件",
                                    plan.folder_path, plan.scanned_files
                                ),
                                13.,
                                p.neutral_900,
                                true,
                            ))
                            .child(label(
                                format!(
                                    "可修复 {reloc_count} 首 · 歧义 {ambig_count} 首 · 未解决 {unres_count} 首（缺失 {} 首）",
                                    plan.missing_count
                                ),
                                12.,
                                p.fg_muted,
                                false,
                            )),
                    )
                    .child(
                        row()
                            .gap(px(8.))
                            .child(direct_button(
                                "playlist-repair-imported-commit",
                                &format!("应用修复 ({reloc_count})"),
                                true,
                                !self.repair_busy && reloc_count > 0,
                                &p,
                                cx,
                                |s, cx| s.commit_repair(cx),
                            ))
                            .child(button(
                                "detail-repair-cancel",
                                "取消",
                                false,
                                !self.repair_busy,
                                &p,
                                cx,
                                |s, cx| {
                                    s.repair_plan = None;
                                    cx.notify();
                                },
                            )),
                    ),
            );
        }
        let head = row()
            .min_h(px(38.))
            .px(px(8.))
            .gap(px(if compact { 8. } else { 14. }))
            .pb(px(8.))
            .border_b_1()
            .border_color(p.card_border)
            .child(label(if self.batch.active { "选择" } else { "#" }, 12., p.fg_muted, true).w(px(if compact { 28. } else { 38. })))
            .child(label("歌曲 / 艺术家", 12., p.fg_muted, true).flex_1())
            .when(!compact, |d| {
                d.child(label("专辑", 12., p.fg_muted, true).w(gpui::relative(0.19)))
            })
            .child(
                label("来源 / 状态", 12., p.fg_muted, true).w(px(if compact {
                    126.
                } else {
                    142.
                })),
            )
            .child(label("时长", 12., p.fg_muted, true).w(px(if compact { 44. } else { 50. })))
            .child(label(if self.batch.active { "原始序号" } else { "操作" }, 12., p.fg_muted, true).w(px(if compact { 98. } else { 104. })));
        let mut table = col()
            .id("import-detail-table")
            .role(Role::Table)
            .aria_label("导入的歌单歌曲")
            .child(head);
        for (i, e) in list(&self.page["rows"]).iter().enumerate() {
            let id = val(e, "entryId", "").to_owned();
            let play = id.clone();
            let right = id.clone();
            let checked = self.batch.picked.contains(&id);
            let enabled = playable(e);
            let menu = e.clone();
            let match_e = e.clone();
            let info = e.clone();
            let title = val(&e["original"], "title", "信息缺失");
            let mut r = row()
                .id(gpui::SharedString::from(format!("import-detail-row-{i}")))
                .role(Role::Row)
                .min_h(px(64.))
                .px(px(8.))
                .py(px(4.))
                .gap(px(if compact { 8. } else { 14. }))
                .border_b_1()
                .border_color(p.card_border)
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |s, _, w, cx| {
                        if !s.batch.active {
                            s.open_match(&menu, cx);
                        } else if !s.pending {
                            s.focus_batch(w, cx);
                            if !s.batch.picked.contains(&right) {
                                s.batch.picked.clear();
                                s.toggle_entry(&right, false, cx);
                            }
                        }
                    }),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, e: &gpui::MouseDownEvent, w, cx| {
                        if s.pending { return; }
                        s.focus_batch(w, cx);
                        if s.batch.active || e.modifiers.control || e.modifiers.shift {
                            if e.click_count == 1 {
                                s.toggle_entry(&id, e.modifiers.shift, cx);
                            }
                        } else if e.click_count == 2 && enabled {
                            s.play(Some(id.clone()), cx)
                        }
                    }),
                )
                .when(checked, |r| r.bg(p.primary_soft))
                .when(self.batch.active, |r| r.cursor_pointer().hover(|d| d.bg(p.primary_soft)))
                .child(if self.batch.active {
                    row().child(div().size(px(17.)).rounded(px(4.)).border_1()
                        .border_color(if checked { p.primary } else { p.fg_muted })
                        .flex().items_center().justify_center()
                        .when(checked, |d| d.bg(p.primary).child(label("✓", 13., p.on_accent, true))))
                } else {
                    label(format!("{}", e["position"].as_u64().unwrap_or(0) + 1),
                          13., p.fg_muted, false)
                }.w(px(if compact { 28. } else { 38. })))
                .child(
                    row()
                        .flex_1()
                        .gap(px(10.))
                        .when(e["resolution"]["track"].is_object(), |r| {
                            let t = &e["resolution"]["track"];
                            let url = self.covers.as_ref().and_then(|r| {
                                let value = t["cover"].as_str()?;
                                if value.starts_with("cover://") {
                                    r.search_cover(value)
                                } else {
                                    r.display(value, twilight_core::ArtworkSize::Row)
                                }
                            });
                            r.child(twilight_ui::CoverImg::new(url, px(38.), px(6.)))
                        })
                        .child(
                            col()
                                .flex_1()
                                .child(action(
                                    &format!("play-row-{i}"),
                                    row().child(label(title, 14., p.neutral_900, true).truncate()),
                                    title,
                                    enabled,
                                    cx,
                                    move |s, cx| if !s.batch.active { s.play(Some(play.clone()), cx) },
                                ))
                                .child(
                                    label(
                                        val(&e["original"], "artist", "艺术家未提供"),
                                        12.,
                                        p.fg_muted,
                                        false,
                                    )
                                    .truncate(),
                                ),
                        ),
                );
            if !compact {
                r = r.child(
                    label(val(&e["original"], "album", "—"), 13., p.fg_muted, false)
                        .w(gpui::relative(0.19))
                        .truncate(),
                );
            }
            let dot = match e["resolution"]["state"].as_str() {
                Some("local") => gpui::rgb(0x4c9b7a).into(),
                Some("streaming") => p.primary,
                Some("login" | "network" | "rate-limit" | "ambiguous") => {
                    gpui::rgb(0xc39543).into()
                }
                _ => gpui::rgb(0x8c909a).into(),
            };
            table = table.child(
                r.child(
                    row()
                        .gap(px(7.))
                        .w(px(if compact { 126. } else { 142. }))
                        .child(div().size(px(6.)).flex_shrink_0().rounded_full().bg(dot))
                        .child(label(source(e), 12., p.fg_muted, false).truncate()),
                )
                .child(
                    label(clock(&e["original"]["duration"]), 12., p.fg_muted, false)
                        .w(px(if compact { 44. } else { 50. })),
                )
                .child(
                    row()
                        .gap(px(6.))
                        .w(px(if compact { 98. } else { 104. }))
                        .when(self.batch.active, |r| r.child(label(
                            format!("{}", e["position"].as_u64().unwrap_or(0) + 1), 13., p.fg_muted, false,
                        )))
                        .when(!self.batch.active, |r| r
                        .child(action(
                            &format!("choose-{i}"),
                            row()
                                .py(px(6.))
                                .px(px(8.))
                                .border_1()
                                .rounded(px(8.))
                                .border_color(p.card_border)
                                .child(label("选源", 11., p.neutral_900, false)),
                            "查看歌曲信息及手动选源",
                            true,
                            cx,
                            move |s, cx| s.open_match(&match_e, cx),
                        ))
                        .child(action(
                            &format!("copy-{i}"),
                            row()
                                .py(px(6.))
                                .px(px(8.))
                                .border_1()
                                .rounded(px(8.))
                                .border_color(p.card_border)
                                .child(label("复制", 11., p.neutral_900, false)),
                            "复制歌曲信息",
                            true,
                            cx,
                            move |_, cx| Self::copy(&info, cx),
                        ))),
                ),
            );
        }
        let total = self.page["total"].as_u64().unwrap_or(0) as usize;
        body = body
            .child(table)
            .when(list(&self.page["rows"]).is_empty(), |d| {
                d.child(
                    col()
                        .items_center()
                        .gap(px(10.))
                        .py(px(24.))
                        .child(label(
                            if self.query.is_empty() {
                                "歌单中暂无条目"
                            } else {
                                "没有找到符合条件的条目"
                            },
                            14.,
                            p.fg_muted,
                            false,
                        ))
                        .when(!self.query.is_empty(), |c| {
                            c.child(button(
                                "detail-clear-filter",
                                "清除筛选",
                                false,
                                true,
                                &p,
                                cx,
                                |s, cx| {
                                    s.query.clear();
                                    s.reset_page(0);
                                    s.load(false, cx);
                                    cx.notify();
                                },
                            ))
                        }),
                )
            })
            .child(
                row()
                    .justify_between()
                    .child(label(
                        format!("{total} 条结果 · 每页 200 条"),
                        12.,
                        p.fg_muted,
                        false,
                    ))
                    .child(
                        row()
                            .gap(px(8.))
                            .child(button(
                                "prev",
                                "上一页",
                                false,
                                self.offset > 0,
                                &p,
                                cx,
                                |s, cx| {
                                    s.reset_page(s.offset.saturating_sub(200));
                                    s.load(false, cx);
                                },
                            ))
                            .child(label(
                                format!(
                                    "{} / {}",
                                    self.offset / 200 + 1,
                                    total.div_ceil(200).max(1)
                                ),
                                13.,
                                p.neutral_900,
                                false,
                            ))
                            .child(button(
                                "next",
                                "下一页",
                                false,
                                self.offset + 200 < total,
                                &p,
                                cx,
                                |s, cx| {
                                    s.reset_page(s.offset + 200);
                                    s.load(false, cx);
                                },
                            )),
                    ),
            );
        div()
            .relative()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .track_focus(&self.focus_handle(cx))
            .on_key_down(cx.listener(|s, e: &KeyDownEvent, _, cx| s.batch_key(e, cx)))
            .when(self.batch.active, |d| d.child(self.toolbar(&p, cx)))
            .child(body)
            .when(self.selected.is_object(), |d| {
                d.child(self.chooser(&p, w, cx))
            })
    }
}
