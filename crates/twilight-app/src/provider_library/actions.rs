//! The menu acts on the clicked occurrence, or on the existing visible-order selection.
use super::*;
use gpui::{
    AnyElement, ClipboardItem, Context, FocusHandle, KeyDownEvent, Pixels, Point, Window, div, px,
};
use std::ops::Range;
use std::time::{Duration, Instant};
use twilight_core::{BrowseCommand as Cmd, BrowseMenuInfo, BrowseReceipt, BrowseSelection};
use twilight_ui::{
    BohrInput, BohrPalette, ContextMenuEntry as Entry, ContextMenuOverlay, ToastKind,
    overlays::{GlobalNoticeBus, GlobalNoticeRequest},
};

#[derive(Default)]
pub(super) struct RangeSelection {
    pub(super) managing:bool,
    bands: Vec<Range<usize>>,
    anchor: Option<usize>,
    last_selection_click: Option<Instant>,
    pub(super) version: u64,
}
impl RangeSelection {
    pub(super) fn ranges(&self) -> &[Range<usize>] { &self.bands }
    pub(super) fn changed(&mut self) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        self.version=NEXT.fetch_add(1,Ordering::Relaxed);
    }
    pub(super) fn all(&mut self,n:usize) {
        if n>0 {self.bands=vec![0..n];self.anchor=Some(0);self.changed();}
    }
    pub(super) fn contains(&self, i: usize) -> bool {
        self.bands.iter().any(|r| r.contains(&i))
    }
    pub(super) fn len(&self) -> usize {
        self.bands.iter().map(Range::len).sum()
    }
    fn add(&mut self, r: Range<usize>) {
        self.bands.push(r);
        self.bands.sort_unstable_by_key(|r| r.start);
        let mut joined: Vec<Range<usize>> = vec![];
        for r in self.bands.drain(..) {
            if let Some(last) = joined.last_mut()
                && r.start <= last.end
            {
                last.end = last.end.max(r.end)
            } else {
                joined.push(r)
            }
        }
        self.bands = joined;
    }
    pub(super) fn click(&mut self, i: usize, ctrl: bool, shift: bool) {
        self.changed();
        if shift {
            let a = self.anchor.unwrap_or(i);
            if !ctrl {
                self.bands.clear()
            }
            self.add(a.min(i)..a.max(i) + 1);
            self.anchor = Some(a);
        } else if ctrl && self.contains(i) {
            let mut v = vec![];
            for r in self.bands.drain(..) {
                if r.contains(&i) {
                    if i > r.start {
                        v.push(r.start..i)
                    }
                    if i + 1 < r.end {
                        v.push(i + 1..r.end)
                    }
                } else {
                    v.push(r)
                }
            }
            self.bands = v;
            self.anchor = Some(i);
        } else {
            if !ctrl {
                self.bands.clear()
            }
            self.add(i..i + 1);
            self.anchor = Some(i)
        }
    }
    fn row_click(&mut self, i:usize, count:usize, control:bool, shift:bool, single:bool, now:Instant)->bool {
        if count>1 {
            if single || count%2!=0 || control || shift || self.len()!=0 {return false}
            return !self.last_selection_click.take().is_some_and(|at|now.duration_since(at)<Duration::from_secs(1));
        }
        if shift&&self.anchor.is_some()&&self.len()>0 {
            self.click(i,true,true);
        } else if control||self.len()>0 {
            self.click(i,true,false);
        } else {
            self.last_selection_click=None;
            return single;
        }
        self.last_selection_click=Some(now);
        false
    }
}
#[cfg(test)]
mod row_input_tests {
    use super::*;
    #[test]
    fn shift_extends_query_ranges_and_deselect_double_click_does_not_play() {
        let now=Instant::now();
        let mut selected=RangeSelection::default();
        assert!(selected.row_click(1,1,false,true,true,now));
        assert_eq!(selected.len(),0);
        for index in [0,4] {assert!(!selected.row_click(index,1,true,false,false,now));}
        assert!(!selected.row_click(6,1,false,true,false,now));
        assert_eq!(selected.ranges(), &[0..1,4..7]);
        let mut selected=RangeSelection::default();
        assert!(!selected.row_click(1,1,true,false,false,now));
        assert!(!selected.row_click(1,1,false,false,false,now));
        assert_eq!(selected.len(),0);
        assert!(!selected.row_click(1,2,false,false,false,now));
        assert!(selected.row_click(1,2,false,false,false,now));
    }
}
struct Popup {
    pos: Point<Pixels>,
    scope: ProviderBrowse,
    selection: BrowseSelection,
    has_mv: bool,
    can_download: bool,
    info: Option<BrowseMenuInfo>,
}
struct Prompt {
    scope: ProviderBrowse,
    selection: BrowseSelection,
    name: String,
    error: String,
    pending: bool,
}
pub(super) struct Commands {
    pub(super) picker:Option<gpui::Entity<crate::playlist_picker::Picker>>,
    pub(super) removal: Option<super::batch::Removal>,
    popup: Option<Popup>,
    prompt: Option<Prompt>,
    pub(super) downloads_open: bool,
    probe: Flag,
    pub(super) action: Flag,
    pub(super) recent_job: Option<(RecentTicket,Flag)>,
    pub(super) recent_status: String,
    focus: Option<FocusHandle>,
    notice: Option<(String, bool)>,
    notice_epoch: u64,
}
impl Default for Commands {
    fn default() -> Self {
        Self {
            picker:None,
            removal: None,
            popup: None,
            prompt: None,
            downloads_open: false,
            probe: flag(),
            action: flag(),
            recent_job: None,
            recent_status: String::new(),
            focus: None,
            notice: None,
            notice_epoch: 0,
        }
    }
}
impl Commands {
    pub(super) fn observed(&self) -> Value {
        json!({"row":self.popup.as_ref().map(|p|p.selection.row),"ready":self.popup.as_ref().is_some_and(|p|p.info.is_some()),"favorite":self.popup.as_ref().and_then(|p|p.info.as_ref()).map(|v|v.favorite),"lists":self.popup.as_ref().and_then(|p|p.info.as_ref()).map(|v|&v.aggregates),"creating":self.prompt.is_some(),"downloadsOpen":self.downloads_open,"receipt":self.notice_epoch,"notice":self.notice,"recentStatus":self.recent_status})
    }
    pub(super) fn clear(&mut self) {
        self.picker=None;
        self.recent_status.clear();
        if let Some((_,cancel))=self.recent_job.take(){cancel.store(true,Ordering::Release);}
        invalidate(&mut self.probe);
        invalidate(&mut self.action);
        self.popup = None;
        self.prompt = None;
        self.notice = None;
        self.removal = None;
    }
    pub(super) fn focus(&mut self, w: &mut Window, cx: &mut Context<Library>) {
        w.focus(self.focus.get_or_insert_with(|| cx.focus_handle()), cx)
    }
    pub(super) fn handle(&mut self, cx: &mut Context<Library>) -> FocusHandle {
        self.focus.get_or_insert_with(|| cx.focus_handle()).clone()
    }
}
impl Library {
    pub(super) fn row_key(&mut self,i:usize,focus:&FocusHandle,e:&KeyDownEvent,w:&mut Window,cx:&mut Context<Self>) {
        if w.default_prevented(){return}
        // Row descendants share the list shortcuts, but only the row itself owns
        // Enter/Space. A title or heart retains its native button activation.
        if self.selection_shortcut(e,w,cx){return}
        let m=e.keystroke.modifiers;
        if !focus.is_focused(w)||m.alt||m.platform||m.shift{return}
        let play=match e.keystroke.key.as_str(){"enter" if !m.control=>true,"space"|" "=>false,_=>return};
        w.prevent_default();cx.stop_propagation();
        if e.is_held{return}
        if play {self.play(i,false,false,cx)} else if let Some(d)=&mut self.detail {
            d.selection.click(i,true,false);cx.notify();
        }
    }
    pub(super) fn row_click(&mut self,i:usize,e:&gpui::ClickEvent,cx:&mut Context<Self>) {
        // GPUI also emits a click on keyup. These li/tr rows already handled
        // keydown, unlike their nested native buttons.
        if matches!(e,gpui::ClickEvent::Keyboard(_)){cx.stop_propagation();return}
        let single=self.rt.as_ref().is_some_and(|r|r.app().settings().snapshot().track_activation_mode==twilight_core::TrackActivationMode::SingleClick);
        let m=e.modifiers();
        let Some(d)=&mut self.detail else{return};
        if d.selection.managing {d.selection.click(i,true,m.shift);cx.notify();return;}
        let play=d.selection.row_click(i,e.click_count(),m.control||m.platform,m.shift,single,Instant::now());
        d.selected=Some(i);cx.notify();
        if play {self.play(i,false,false,cx)}
    }
    fn selection_shortcut(&mut self,e:&KeyDownEvent,w:&mut Window,cx:&mut Context<Self>)->bool {
        if w.default_prevented()||self.commands.popup.is_some()||self.commands.prompt.is_some()||self.commands.removal.is_some(){return false}
        let Some(d)=&mut self.detail else{return false};
        match e.keystroke.key.as_str(){
            "a" if (e.keystroke.modifiers.control||e.keystroke.modifiers.platform)&&d.total>0=>{
                if !e.is_held {self.batch_select(false,cx);}
            }
            "escape" if d.selection.len()>0||d.selection.managing=>{d.selection=Default::default();}
            _=>return false,
        }
        w.prevent_default();cx.stop_propagation();cx.notify();true
    }
    pub(super) fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if !self
            .commands
            .focus
            .as_ref()
            .is_some_and(|f| f.is_focused(w))
        {
            return;
        }
        if self.selection_shortcut(e,w,cx){return}
        let Some(d) = &mut self.detail else { return };
        match e.keystroke.key.as_str() {
            "escape" => {
                if self.commands.removal.as_ref().is_some_and(|r| r.pending) { return; }
                self.commands.removal = None;
                self.commands.popup = None;
                self.commands.prompt = None;
                d.selection = Default::default();
            }
            _ => return,
        };
        cx.stop_propagation();
        cx.notify();
    }
    pub(super) fn manage(&mut self,cx:&mut Context<Self>){
        if let Some(d)=&mut self.detail{
            if d.selection.managing {d.selection=Default::default()}else{d.selection.managing=true}
            cx.notify()
        }
    }
    pub(super) fn batch_select(&mut self,invert:bool,cx:&mut Context<Self>){
        let Some(d)=&mut self.detail else{return};
        if d.more && d.loaded>=d.total {
            let Some(lease)=d.scope.clone() else{return};
            let id=lease.scope.id.clone();
            let version=d.selection.version;
            let original=d.order.clone();
            let mut query=original.clone();
            query["complete"]=true.into();
            let cancel=self.query_cancel.clone();
            self.notice("正在读取全部歌曲…".into(),false,cx);
            let job=gpui_tokio::Tokio::spawn(cx,async move{
                lease.rt.provider_browse_window(&lease.scope,0,200,&query,&cancel).await
            });
            cx.spawn(async move|weak,cx|{
                let result=job.await;
                let _=weak.update(cx,|s,cx|{
                    let Some(d)=s.detail.as_mut().filter(|d|d.scope.as_ref().is_some_and(|x|x.scope.id==id)
                        && d.selection.version==version && d.order==original)else{return};
                    match result{
                        Ok(Ok(w)) if w.complete=>{d.receive(w);s.batch_select(invert,cx);}
                        Ok(Err(e))=>s.notice(e.to_string(),true,cx),
                        _=>s.notice("未能读取完整歌单，请重试".into(),true,cx),
                    }
                });
            }).detach();
            return;
        }
        let n=d.total;
        if invert {
            let mut start=0;
            let mut result=Vec::new();
            for r in &d.selection.bands{
                if start<r.start {result.push(start..r.start);}
                start=r.end;
            }
            if start<n {result.push(start..n);}
            d.selection.bands=result; d.selection.anchor=None; d.selection.changed();
        }else{d.selection.all(n)}
        d.selection.managing=true;
        cx.notify()
    }
    pub(super) fn enqueue_batch(&mut self,next:bool,cx:&mut Context<Self>){
        if let Some((scope,sel))=self.batch_selection(){self.queue_selection(scope,sel,next,cx);}
    }
    fn queue_selection(&mut self,scope:ProviderBrowse,sel:BrowseSelection,next:bool,cx:&mut Context<Self>){
        let Some(rt)=self.rt.clone()else{return};
        invalidate(&mut self.commands.action);
        let cancel=self.commands.action.clone();
        let check=cancel.clone();
        let ranges=sel.ranges.clone();
        let id=scope.id.clone();
        let task=gpui_tokio::Tokio::spawn(cx,async move{rt.enqueue_browse_selection(&scope,&sel,next,cancel).await});
        cx.spawn(async move|weak,cx|{
            let result=task.await;
            let _=weak.update(cx,|s,cx|{
                if check.load(Ordering::Acquire){return}
                match result{
                    Ok(Ok(n))=>{
                        if let Some(d)=&mut s.detail && d.scope.as_ref().is_some_and(|l|l.scope.id==id) && d.selection.ranges()==ranges{
                            d.selection=Default::default();d.batch=Default::default();
                        }
                        s.notice(format!("已将 {n} 首歌曲加入播放队列"),false,cx)
                    }
                    Ok(Err(e))=>s.notice(e.to_string(),true,cx),
                    Err(e)=>s.notice(e.to_string(),true,cx),
                }
            });
        }).detach();
    }
    pub(super) fn batch_pick(&mut self,cx:&mut Context<Self>){
        if let Some((scope,selection))=self.batch_selection(){
            self.pick_tracks(scope,selection,cx);
        }else if let Some(index)=self.detail.as_ref().and_then(|d|d.selection.ranges().first()).map(|r|r.start){
            self.fetch(index,false,cx);
            self.notice("正在加载选区，请稍后再试".into(),false,cx);
        }
    }
    fn pick_tracks(&mut self,scope:ProviderBrowse,selection:BrowseSelection,cx:&mut Context<Self>){
        let Some(rt)=self.rt.clone()else{return};
        let id=scope.id.clone();
        let ranges=selection.ranges.clone();
        let picker=crate::playlist_picker::Picker::open(rt,crate::playlist_picker::Input::Browse(scope,selection),cx);
        cx.subscribe(&picker,move|s,_,event:&crate::playlist_picker::Closed,cx|{
            s.commands.picker=None;
            if event.complete && let Some(d)=&mut s.detail && d.scope.as_ref().is_some_and(|l|l.scope.id==id)
                && d.selection.ranges()==ranges {d.selection=Default::default();d.batch=Default::default();}
            cx.notify()
        }).detach();
        self.commands.picker=Some(picker);
        cx.notify();
    }
    pub(super) fn row_menu(
        &mut self,
        i: usize,
        pos: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(d) = &self.detail else { return };
        let Some(t) = d.row(i) else { return };
        let Some(l) = &d.scope else { return };
        let scope = l.scope.clone();
        let rt = l.rt.clone();
        let selection = BrowseSelection {
            row: i,
            track_id: t["id"].as_str().unwrap_or_default().into(),
            order: d.order.clone(),
            ranges: if d.selection.contains(i) {
                d.selection.bands.clone()
            } else {
                std::iter::once(i..i + 1).collect()
            },
        };
        let has_mv = selection.ranges.iter().map(Range::len).sum::<usize>() == 1
            && !matches!(t["source"].as_str(), Some("radio" | "podcast"));
        let can_download = self.active_supports("createDownload")
            && !matches!(t["source"].as_str(), Some("radio" | "podcast"))
            && t["downloadable"] != false;
        invalidate(&mut self.commands.probe);
        let f = self.commands.probe.clone();
        let cancel = f.clone();
        self.commands.popup = Some(Popup {
            pos,
            scope: scope.clone(),
            selection: selection.clone(),
            has_mv,
            can_download,
            info: None,
        });
        self.menu = Menu::None;
        self.commands.prompt = None;
        self.commands.focus(w, cx);
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            rt.browse_menu_info(&scope, &selection, &cancel).await
        });
        cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                match res {
                    Ok(Ok(info)) => {
                        if let Some(p) = s.commands.popup.as_mut() {
                            p.info = Some(info)
                        }
                    }
                    Ok(Err(e)) => s.notice(e.to_string(), true, cx),
                    Err(e) => s.notice(e.to_string(), true, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify()
    }
    fn close_popup(&mut self, cx: &mut Context<Self>) {
        self.commands.popup = None;
        invalidate(&mut self.commands.probe);
        cx.notify()
    }
    pub(super) fn notice(&mut self, message: String, error: bool, cx: &mut Context<Self>) {
        self.commands.notice_epoch = self.commands.notice_epoch.wrapping_add(1);
        let epoch = self.commands.notice_epoch;
        self.commands.notice = Some((message.clone(), error));
        GlobalNoticeBus::dispatch(
            cx,
            GlobalNoticeRequest::new(
                if error {
                    ToastKind::Error
                } else {
                    ToastKind::Success
                },
                message,
            ),
        );
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(if error {
                    5000
                } else {
                    2500
                }))
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.commands.notice_epoch == epoch {
                    s.commands.notice = None;
                    cx.notify()
                }
            });
        })
        .detach();
    }
    pub(super) fn run(
        &mut self,
        scope: ProviderBrowse,
        selection: BrowseSelection,
        cmd: Cmd,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.rt.clone() else { return };
        let f = self.commands.action.clone();
        let cancel = f.clone();
        let creating = matches!(&cmd, Cmd::Aggregate { target: None, .. });
        let changes_favorite = matches!(&cmd, Cmd::Favorite(_));
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            rt.run_browse_command(scope, selection, cmd, cancel).await
        });
        cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                match res {
                    Ok(Ok(BrowseReceipt::Copy(text))) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        s.notice("已复制歌曲名和作者".into(), false, cx)
                    }
                    Ok(Ok(BrowseReceipt::Notice(n))) => {
                        if changes_favorite { s.invalidate_batch_info(); }
                        if creating {
                            s.commands.prompt = None
                        }
                        s.notice(n, false, cx)
                    }
                    Ok(Err(e)) => s.command_error(e.to_string(), creating, cx),
                    Err(e) => s.command_error(e.to_string(), creating, cx),
                }
            });
        })
        .detach()
    }
    fn command_error(&mut self, error: String, creating: bool, cx: &mut Context<Self>) {
        if creating && let Some(p) = &mut self.commands.prompt {
            p.pending = false;
            p.error = error;
            cx.notify()
        } else {
            self.notice(error, true, cx)
        }
    }
    fn dispatch(&mut self, id: &str,w:&mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.commands.popup.take() else {
            return;
        };
        invalidate(&mut self.commands.probe);
        let row = p.selection.row;
        let command = match id {
            "play" | "mv" => {
                self.play(row, false, id == "mv", cx);
                return;
            }
            "playlist-pick"=>{self.pick_tracks(p.scope,p.selection,cx);return;}
            "enqueue"|"next"=>{self.queue_selection(p.scope,p.selection,id=="next",cx);return;}
            "copy" => Cmd::Copy,
            "favorite" => {
                let Some(info) = p.info else { return };
                Cmd::Favorite(!info.favorite)
            }
            "new-aggregate" => {
                self.commands.prompt = Some(Prompt {
                    scope: p.scope,
                    selection: p.selection,
                    name: String::new(),
                    error: String::new(),
                    pending: false,
                });
                cx.notify();
                return;
            }
            _ if id.starts_with("aggregate:") => Cmd::Aggregate {
                target: Some(id["aggregate:".len()..].into()),
                name: String::new(),
            },
            "provider-like" | "provider-unlike" => {
                self.write_source_like(p.scope, p.selection, id=="provider-like", false, cx);
                return;
            }
            _ if id.starts_with("dl:") => {
                let Ok(quality) =
                    twilight_core::hub::provider_downloads::ProviderDownloadQuality::parse(
                        &id["dl:".len()..],
                    )
                else {
                    return;
                };
                self.start_browse_download(p.scope, p.selection, quality, cx);
                return;
            }
            "ncm-create"|"ncm-picker"|"ncm-remove"=>{use super::ncm_management::Request;
                let req=match id{"ncm-create"=>Request::Create,"ncm-picker"=>Request::Pick,_=>{if !self.ncm_owned_detail(){return}let Some(d)=self.detail.as_ref()else{return};Request::Remove(d.card.clone())}};
                self.ncm_begin(req,Some((p.scope,p.selection)),w,cx);return;
            }
            _ if id.starts_with("ncm:") => {
                let Ok(v) = serde_json::from_str::<Value>(&id["ncm:".len()..]) else {return};
                let Some(t)=self.home.as_ref().and_then(|h|h.playlists.iter().find(|p|p["owned"]==true && p["id"]==v)).cloned()else{return};
                self.ncm_begin(super::ncm_management::Request::Add(t),Some((p.scope,p.selection)),w,cx);return;
            }
            _ => return,
        };
        self.run(p.scope, p.selection, command, cx);
        cx.notify()
    }
    pub(super) fn toggle_downloads(&mut self, cx: &mut Context<Self>) {
        self.commands.downloads_open = !self.commands.downloads_open;
        if self.commands.downloads_open {
            self.schedule_downloads_poll(cx);
        }
        cx.notify();
    }
    fn schedule_downloads_poll(&mut self, cx: &mut Context<Self>) {
        if !self.commands.downloads_open {
            return;
        }
        let active = self
            .rt
            .as_ref()
            .is_some_and(|r| r.downloads().counts().1 > 0);
        if !active {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(600))
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.commands.downloads_open {
                    cx.notify();
                    s.schedule_downloads_poll(cx);
                }
            });
        })
        .detach();
    }
    fn start_browse_download(
        &mut self,
        scope: ProviderBrowse,
        selection: BrowseSelection,
        quality: twilight_core::hub::provider_downloads::ProviderDownloadQuality,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.rt.clone() else { return };
        let cancel = self.commands.action.clone();
        let f = cancel.clone();
        self.commands.downloads_open = true;
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            rt.browse_provider_download(&scope, &selection, quality, &cancel)
                .await
        });
        cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                match res {
                    Ok(Ok(n)) => {
                        s.notice(format!("已加入 {n} 个下载任务"), false, cx);
                        s.schedule_downloads_poll(cx);
                    }
                    Ok(Err(e)) => s.notice(e.to_string(), true, cx),
                    Err(e) => s.notice(e.to_string(), true, cx),
                }
            });
        })
        .detach();
        cx.notify();
    }
    fn download_panel_action(&mut self, kind: &str, task_id: String, cx: &mut Context<Self>) {
        let Some(rt) = self.rt.clone() else { return };
        let kind = kind.to_string();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            let dl = rt.downloads();
            match kind.as_str() {
                "play" => dl
                    .play_downloaded(&task_id)
                    .await
                    .map(|_| "已开始播放下载歌曲".to_string())
                    .map_err(|e| e.to_string()),
                "library" => dl
                    .add_to_library(&task_id)
                    .await
                    .map(|_| "已添加到本地曲库".to_string())
                    .map_err(|e| e.to_string()),
                "reveal" => {
                    let path = dl.reveal_path(&task_id).map_err(|e| e.to_string())?;
                    #[cfg(target_os = "windows")]
                    {
                        std::process::Command::new("explorer.exe")
                            .arg(format!("/select,{}", path.display()))
                            .spawn()
                            .map_err(|e| format!("打开文件管理器失败：{e}"))?;
                    }
                    #[cfg(target_os = "macos")]
                    {
                        std::process::Command::new("open")
                            .arg("-R")
                            .arg(&path)
                            .spawn()
                            .map_err(|e| format!("打开文件管理器失败：{e}"))?;
                    }
                    #[cfg(all(unix, not(target_os = "macos")))]
                    {
                        let parent = path.parent().unwrap_or(&path);
                        std::process::Command::new("xdg-open")
                            .arg(parent)
                            .spawn()
                            .map_err(|e| format!("打开文件管理器失败：{e}"))?;
                    }
                    Ok("已定位下载文件".to_string())
                }
                "cancel" => dl
                    .cancel(&task_id)
                    .await
                    .map(|_| "已取消下载".to_string())
                    .map_err(|e| e.to_string()),
                "retry" => dl
                    .retry(&task_id)
                    .await
                    .map(|_| "已重新加入下载队列".to_string())
                    .map_err(|e| e.to_string()),
                _ => Ok(String::new()),
            }
        });
        cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |s, cx| match res {
                Ok(Ok(msg)) => {
                    if !msg.is_empty() {
                        s.notice(msg, false, cx);
                    }
                    s.schedule_downloads_poll(cx);
                    cx.notify();
                }
                Ok(Err(e)) => s.notice(e.to_string(), true, cx),
                Err(e) => s.notice(e.to_string(), true, cx),
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn overlays(
        &self,
        p: &BohrPalette,
        viewport: gpui::Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut out = vec![];
        if let Some(pop) = &self.commands.popup {
            let action = Entry::action;
            let number = pop.selection.ranges.iter().map(Range::len).sum::<usize>();
            let suffix = if number > 1 {
                format!("（{number} 首）")
            } else {
                String::new()
            };
            let mut entries = vec![action("play", "播放"), Entry::action("next",format!("下一首播放{suffix}")),Entry::action("enqueue",format!("加入队列{suffix}"))];
            if pop.has_mv {
                entries.push(action("mv", "播放 MV"))
            }
            entries.push(Entry::action("copy", format!("复制歌曲名-作者{suffix}")));
            let status = pop.info.as_ref();
            let fav = status.is_some_and(|v| v.favorite);
            entries.push(
                Entry::action(
                    "favorite",
                    format!(
                        "{}{suffix}",
                        if fav {
                            "移出应用收藏"
                        } else {
                            "加入应用收藏"
                        }
                    ),
                )
                .disabled(status.is_none()),
            );
            if self.active_supports("likeTrack") {
                entries.push(Entry::action(
                    "provider-like",
                    format!(
                        "{}{suffix}",
                        if self.ncm_enabled() {
                            "网易云喜欢"
                        } else {
                            "在来源喜欢"
                        }
                    ),
                ));
                entries.push(Entry::action(
                    "provider-unlike",
                    format!(
                        "{}{suffix}",
                        if self.ncm_enabled() {
                            "网易云取消喜欢"
                        } else {
                            "在来源取消喜欢"
                        }
                    ),
                ));
            }
            entries.push(Entry::action("playlist-pick",format!("添加到歌单{suffix}")));
            if pop.can_download {
                entries.push(Entry::Submenu {
                    id: "provider-download".into(),
                    label: format!("下载到本地{suffix}").into(),
                    entries: vec![
                        Entry::action("dl:hi-res", "Hi-Res 高解析"),
                        Entry::action("dl:lossless", "无损 (Lossless)"),
                        Entry::action("dl:aac", "AAC / 标准"),
                    ],
                });
            }
            if self.ncm_owned_detail() && self.active_supports("removeTracksFromPlaylist") {
                entries.push(Entry::action("ncm-remove", format!("从歌单移除{suffix}")));
            }
            let v = cx.entity();
            let close = v.clone();
            out.push(
                ContextMenuOverlay::new(format!("stream-menu-{}", pop.selection.row), entries)
                    .position(pop.pos)
                    .min_width(px(172.))
                    .on_select(move |id, w, cx| v.update(cx, |s, cx| s.dispatch(id,w,cx)))
                    .on_dismiss(move |_, cx| close.update(cx, |s, cx| s.close_popup(cx)))
                    .into_any_element(),
            );
        }
        if let Some(prompt) = &self.commands.prompt {
            let input = cx.entity();
            let submit = cx.entity();
            let exit = cx.entity();
            let scrim = cx.entity();
            let count = prompt
                .selection
                .ranges
                .iter()
                .map(Range::len)
                .sum::<usize>();
            out.push(
                gpui::deferred(
                    gpui::anchored()
                        .position(gpui::point(px(0.), px(0.)))
                        .child(
                            div()
                                .id("stream-create-scrim")
                                .relative()
                                .w(viewport.width)
                                .h(viewport.height)
                                .occlude()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(twilight_ui::BackdropBlur::new("stream-create-blur", px(4.)))
                                .child(
                                    div()
                                        .absolute()
                                        .inset_0()
                                        .bg(p.fg.opacity(0.44))
                                        .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
                                            scrim.update(cx, |s, cx| {
                                                if s.commands
                                                    .prompt
                                                    .as_ref()
                                                    .is_some_and(|p| !p.pending)
                                                {
                                                    s.commands.prompt = None;
                                                    cx.notify();
                                                }
                                            });
                                            cx.stop_propagation();
                                        }),
                                )
                                .child(
                                    super::view::col()
                                        .relative()
                                        .occlude()
                                        .w(px(400.).min(viewport.width - px(48.)))
                                        .p(px(22.))
                                        .gap(px(14.))
                                        .rounded(px(16.))
                                        .bg(p.card_bg)
                                        .border_1()
                                        .border_color(p.card_border)
                                        .child(super::view::ink(
                                            if count > 1 {
                                                format!("新建歌单，并加入 {count} 首歌曲")
                                            } else {
                                                "新建歌单".into()
                                            },
                                            16.,
                                            p.fg,
                                            true,
                                        ))
                                        .child(super::view::audit(
                                            "stream-new-list-name",
                                            BohrInput::new(
                                                "stream-aggregate-name",
                                                prompt.name.clone(),
                                            )
                                            .select_on_mount(true)
                                            .disabled(prompt.pending)
                                            .placeholder("歌单名称")
                                            .on_cancel(move |_, cx| {
                                                exit.update(cx, |s, cx| {
                                                    if s.commands
                                                        .prompt
                                                        .as_ref()
                                                        .is_some_and(|p| !p.pending)
                                                    {
                                                        s.commands.prompt = None;
                                                        cx.notify()
                                                    }
                                                })
                                            })
                                            .on_change(move |name, _, cx| {
                                                input.update(cx, |s, cx| {
                                                    if let Some(p) = &mut s.commands.prompt {
                                                        p.name = name;
                                                    }
                                                    cx.notify()
                                                })
                                            })
                                            .on_submit(move |_, _, cx| {
                                                submit.update(cx, |s, cx| s.create_aggregate(cx))
                                            }),
                                        ))
                                        .when(!prompt.error.is_empty(), |d| {
                                            d.child(super::view::ink(
                                                prompt.error.clone(),
                                                13.,
                                                p.danger,
                                                false,
                                            ))
                                        })
                                        .child(
                                            super::view::row()
                                                .justify_end()
                                                .gap(px(10.))
                                                .child(super::view::button(
                                                    "stream-cancel-create",
                                                    "",
                                                    "取消",
                                                    34.,
                                                    p.card_bg,
                                                    p.fg,
                                                    p.card_border,
                                                    cx.listener(|s, _, _, cx| {
                                                        if s.commands
                                                            .prompt
                                                            .as_ref()
                                                            .is_some_and(|p| !p.pending)
                                                        {
                                                            s.commands.prompt = None;
                                                            cx.notify()
                                                        }
                                                    }),
                                                ))
                                                .child(super::view::button(
                                                    "stream-confirm-create",
                                                    "",
                                                    if prompt.pending {
                                                        "创建中…"
                                                    } else {
                                                        "创建"
                                                    },
                                                    34.,
                                                    if prompt.pending {
                                                        p.subtle_bg
                                                    } else {
                                                        p.primary
                                                    },
                                                    p.on_accent,
                                                    p.primary,
                                                    cx.listener(|s, _, _, cx| {
                                                        s.create_aggregate(cx)
                                                    }),
                                                )),
                                        ),
                                ),
                        ),
                )
                .with_priority(35)
                .into_any_element(),
            );
        }
        if self.commands.downloads_open {
            out.push(self.downloads_panel_overlay(p, viewport, cx));
        }
        out
    }
    fn create_aggregate(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &mut self.commands.prompt else {
            return;
        };
        if p.pending {
            return;
        }
        if p.name.trim().is_empty() {
            p.error = "请输入歌单名称".into();
            cx.notify();
            return;
        }
        p.pending = true;
        p.error.clear();
        let (scope, sel, name) = (p.scope.clone(), p.selection.clone(), p.name.clone());
        self.run(scope, sel, Cmd::Aggregate { target: None, name }, cx);
        cx.notify();
    }
    fn downloads_panel_overlay(
        &self,
        p: &BohrPalette,
        viewport: gpui::Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use gpui::prelude::*;
        let tasks = self
            .rt
            .as_ref()
            .map(|r| r.downloads().list())
            .unwrap_or_default();
        let mut list_col = super::view::col().gap(px(10.));
        if tasks.is_empty() {
            list_col = list_col.child(
                super::view::row()
                    .py(px(28.))
                    .justify_center()
                    .child(super::view::ink("暂无下载任务", 13., p.fg_muted, false)),
            );
        } else {
            use twilight_core::hub::provider_downloads::ProviderDownloadStatus;
            for t in tasks {
                let tid_play = t.id.clone();
                let tid_lib = t.id.clone();
                let tid_rev = t.id.clone();
                let tid_retry = t.id.clone();
                let tid_cancel = t.id.clone();
                let pct = (t.progress.clamp(0., 1.) * 100.).round() as u64;
                let status_text = match t.status {
                    ProviderDownloadStatus::Queued => "排队中".to_string(),
                    ProviderDownloadStatus::Preparing => "准备中".to_string(),
                    ProviderDownloadStatus::Downloading => format!("下载中 {pct}%"),
                    ProviderDownloadStatus::Completed => "已完成".to_string(),
                    ProviderDownloadStatus::Cancelled => "已取消".to_string(),
                    ProviderDownloadStatus::Failed => {
                        t.error.clone().unwrap_or_else(|| "下载失败".to_string())
                    }
                };
                let mut btns = super::view::row().gap(px(6.));
                if t.status == ProviderDownloadStatus::Completed {
                    btns = btns
                        .child(super::view::button(
                            format!("stream-dl-play-{}", t.id),
                            "play",
                            "播放",
                            28.,
                            p.primary_soft,
                            p.primary,
                            p.primary_line,
                            cx.listener(move |s, _, _, cx| {
                                s.download_panel_action("play", tid_play.clone(), cx)
                            }),
                        ))
                        .child(super::view::button(
                            format!("stream-dl-lib-{}", t.id),
                            "plus",
                            if t.added_to_library { "已入库" } else { "加入曲库" },
                            28.,
                            p.subtle_bg,
                            p.fg,
                            p.card_border,
                            cx.listener(move |s, _, _, cx| {
                                s.download_panel_action("library", tid_lib.clone(), cx)
                            }),
                        ))
                        .child(super::view::button(
                            format!("stream-dl-reveal-{}", t.id),
                            "folder",
                            "定位",
                            28.,
                            p.subtle_bg,
                            p.fg_muted,
                            p.card_border,
                            cx.listener(move |s, _, _, cx| {
                                s.download_panel_action("reveal", tid_rev.clone(), cx)
                            }),
                        ));
                } else if matches!(
                    t.status,
                    ProviderDownloadStatus::Failed | ProviderDownloadStatus::Cancelled
                ) {
                    btns = btns.child(super::view::button(
                        format!("stream-dl-retry-{}", t.id),
                        "refresh",
                        "重试",
                        28.,
                        p.primary_soft,
                        p.primary,
                        p.primary_line,
                        cx.listener(move |s, _, _, cx| {
                            s.download_panel_action("retry", tid_retry.clone(), cx)
                        }),
                    ));
                } else {
                    btns = btns.child(super::view::button(
                        format!("stream-dl-cancel-{}", t.id),
                        "times",
                        "取消",
                        28.,
                        p.subtle_bg,
                        p.fg_muted,
                        p.card_border,
                        cx.listener(move |s, _, _, cx| {
                            s.download_panel_action("cancel", tid_cancel.clone(), cx)
                        }),
                    ));
                }
                list_col = list_col.child(
                    super::view::col()
                        .gap(px(6.))
                        .p(px(12.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(p.card_border)
                        .bg(p.subtle_bg)
                        .child(
                            super::view::row()
                                .justify_between()
                                .gap(px(10.))
                                .child(
                                    super::view::col()
                                        .flex_1()
                                        .gap(px(2.))
                                        .child(super::view::ink(
                                            t.track.title.clone(),
                                            13.,
                                            p.fg,
                                            true,
                                        ))
                                        .child(super::view::ink(
                                            format!(
                                                "{} · {}",
                                                t.track.artist,
                                                t.actual_quality
                                                    .unwrap_or(t.requested_quality)
                                                    .label()
                                            ),
                                            11.,
                                            p.fg_muted,
                                            false,
                                        )),
                                )
                                .child(super::view::ink(
                                    status_text,
                                    11.,
                                    if t.status == ProviderDownloadStatus::Failed {
                                        p.danger
                                    } else if t.status == ProviderDownloadStatus::Completed {
                                        p.primary
                                    } else {
                                        p.fg_muted
                                    },
                                    true,
                                )),
                        )
                        .child(btns),
                );
            }
        }
        gpui::deferred(
            gpui::anchored()
                .position(gpui::point(px(0.), px(0.)))
                .child(
                    div()
                        .id("stream-downloads-scrim")
                        .w(viewport.width)
                        .h(viewport.height)
                        .occlude()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(gpui::rgba(0x0f172a6b))
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.commands.downloads_open = false;
                            cx.notify();
                        }))
                        .child(
                            super::view::col()
                                .id("stream-downloads-panel")
                                .w(px(520.).min(viewport.width - px(48.)))
                                .max_h(viewport.height * 0.78)
                                .overflow_y_scroll()
                                .p(px(20.))
                                .gap(px(12.))
                                .rounded(px(18.))
                                .border_1()
                                .border_color(p.card_border)
                                .bg(p.card_bg)
                                .shadow_lg()
                                .on_click(|_, _, cx| cx.stop_propagation())
                                .child(
                                    super::view::row()
                                        .justify_between()
                                        .child(super::view::ink("下载任务", 17., p.fg, true))
                                        .child(super::view::button(
                                            "stream-downloads-close",
                                            "times",
                                            "关闭",
                                            30.,
                                            p.subtle_bg,
                                            p.fg,
                                            p.card_border,
                                            cx.listener(|s, _, _, cx| {
                                                s.commands.downloads_open = false;
                                                cx.notify();
                                            }),
                                        )),
                                )
                                .child(list_col),
                        ),
                ),
        )
        .with_priority(34)
        .into_any_element()
    }
}
