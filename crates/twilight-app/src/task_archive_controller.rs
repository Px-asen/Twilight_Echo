//! The popup owns only its read cursor and drafts. Network jobs outlive its lifetime.
use super::release_controller::Event as ReviewEvent;
use super::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use twilight_core::twilight_db::{
    inbox_store::{self, IdentityInboxPage, IdentityInboxQuery},
    metadata_work as dbwork, music_identity as identity,
};
use twilight_pages::{
    album_rating::{ReleaseIntent, ReleaseModel, ReleaseTab},
    dialogs::task_archive::{
        Action, DownloadIndexState, DownloadStatus, DownloadTaskCard, EnrichmentJobCard,
        IdentityInboxEntry, Model, NoticeKind, ScanAction, ScanCard,
        TaskNoticeRecord, UpdaterJobCard, UpdaterPhase,
    },
};
#[path = "task_loudness.rs"]
mod task_loudness;
use task_loudness::LoudnessRun;

#[derive(Default)]
pub(super) struct State {
    pub(super) model: Model,
    pub(super) review: release_controller::State,
    scan: Option<ScanCard>,
    scan_notice: Option<ScanCard>,
    scan_notice_time: String,
    scan_seen: bool,
    cleared_scan: Option<u64>,
    metadata_active: usize,
    badge_pending: bool,
    badge_revision: Option<i64>,
    badge_last: Option<std::time::Instant>,
    badge_changed: bool,
    downloads_rev: Option<u64>,
    downloads_poll_pending: bool,
    cleared_enrichment_sig: Option<String>,
    cleared_loudness_sig: Option<String>,
    cleared_downloads: BTreeMap<String, String>,
    cleared_notices: BTreeSet<String>,
    notices: Vec<TaskNoticeRecord>,
    last_updater_notice_sig: Option<String>,
    loudness_run: LoudnessRun,
    seq: u64,
    read: u64,
    write_req: Option<u64>,
    identity_inbox_req: u64,
    identity_inbox_initialized: bool,
    probe: Option<u64>,
    stamp: Option<[i64; 6]>,
    history: Option<usize>,
}
#[derive(Debug, Clone)]
pub enum Event {
    Read(u64, Result<([i64; 6], Value), String>),
    Badge(Result<(i64, Option<usize>, Option<bool>), String>),
    Probe(u64, Result<[i64; 6], String>),
    Changed(u64, Result<String, String>),
    StoppedAll(Result<twilight_core::maintenance::StopEnrichmentReport, String>),
    AutoFlagsUpdated(Result<twilight_core::maintenance::AutoEnrichmentStatus, String>),
    IdentityInboxLoaded(u64, Result<IdentityInboxPage, String>),
    DownloadsLoaded(u64, Vec<DownloadTaskCard>),
    DownloadActionFinished {
        id: String,
        refresh: bool,
        refresh_library: bool,
        err: Option<String>,
    },
    DownloadPlayFinished(Result<twilight_core::PlaybackCoordinatorState, String>),
}
impl TwilightDesktopApp {
    fn archive_open(&self, cx: &Context<Self>) -> bool {
        self.dialogs_host.read(cx).model.task_center_open
    }
    pub(super) fn publish_archive(&mut self, cx: &mut Context<Self>) {
        let a = &mut self.archive;
        a.model.scan = a
            .scan
            .as_ref()
            .filter(|s| {
                s.active
                    || a.cleared_scan != Some(s.id)
                        && a.scan_notice.as_ref().is_none_or(|n| n.id != s.id)
            })
            .cloned();
        a.model.scan_notice = a.scan_notice.clone();
        a.model.scan_notice_time.clone_from(&a.scan_notice_time);
        a.model.identity = (!a.model.review.is_empty()).then(|| Box::new(a.review.model.clone()));
        self.dialogs_host.update(cx, |d, cx| {
            d.model.task_archive = a.model.clone();
            cx.notify()
        });
    }
    fn sync_archive_auto_flags(&mut self) {
        if let Some(rt) = &self.runtime
            && let Ok(status) = rt.auto_enrichment_status()
        {
            self.archive.model.auto_new_imports = status.new_imports;
            self.archive.model.auto_history = status.history;
        }
    }
    pub(super) fn toggle_task_archive(&mut self, cx: &mut Context<Self>) {
        let open = !self.archive_open(cx);
        let origin=open.then(||{let shell=self.shell.read(cx);let title=twilight_shell::title_bar::compute_title_bar_layout(shell.model.window.width,&shell.model);
            title.find(&twilight_shell::title_bar::TitleBarItemKind::Notification).map(|r|r.hitbox.x+r.hitbox.width/2.)}).flatten();
        self.dialogs_host.update(cx, |d, cx| {if open{d.center_origin=origin;}
            d.model.task_center_open = open;
            cx.notify()
        });
        self.shell.update(cx, |s, cx| {
            s.model.notifications_open = open;
            cx.notify()
        });
        let a = &mut self.archive;
        a.seq += 1;
        a.read += 1;
        a.write_req = None;
        a.identity_inbox_req += 1;
        a.probe = None;
        a.stamp = None;
        a.review.clear();
        a.history = None;
        let previous = std::mem::take(&mut a.model);
        let unresolved_only = if a.identity_inbox_initialized {
            previous.identity_inbox_unresolved_only
        } else {
            a.identity_inbox_initialized = true;
            true
        };
        a.model = Model {
            generation: a.seq,
            filter: previous.filter,
            batch: previous.batch,
            offset: previous.offset,
            identity_inbox_kind: previous.identity_inbox_kind,
            identity_inbox_unresolved_only: unresolved_only,
            downloads: previous.downloads,
            ..Default::default()
        };
        if open {
            self.sync_archive_auto_flags();
            self.sync_cards_and_badge(cx);
            self.archive.downloads_rev = None;
            self.observe_downloads_card(cx);
            self.read_task_archive(cx);
            self.load_archive_identity_inbox(cx);
        } else {
            self.sync_cards_and_badge(cx);
            self.publish_archive(cx)
        }
    }
    pub(super) fn open_archive_identity_entity(
        &mut self,
        entity_id: String,
        cx: &mut Context<Self>,
    ) {
        if !self.archive_open(cx) {
            self.toggle_task_archive(cx);
        }
        let a = &mut self.archive;
        a.review.clear();
        a.history = None;
        a.model.identity_inbox_open = true;
        a.model.review = entity_id.clone();
        a.review.model = ReleaseModel {
            tab: ReleaseTab::Curation,
            scope_entity: entity_id.clone(),
            identity_editor: twilight_pages::album_rating::IdentityEditor {
                entity: entity_id,
                ..Default::default()
            },
            ..Default::default()
        };
        self.load_archive_identity_inbox(cx);
        self.read_archive_identity(cx);
    }
    fn load_archive_identity_inbox(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            self.publish_archive(cx);
            return;
        };
        let a = &mut self.archive;
        a.identity_inbox_req += 1;
        let req = a.identity_inbox_req;
        let kind_raw = a.model.identity_inbox_kind().to_string();
        let kind = (kind_raw != "all").then_some(kind_raw);
        let unresolved_only = a.model.identity_inbox_unresolved_only;
        let offset = a.model.identity_inbox_offset;
        a.model.identity_inbox_loading = true;
        let events = self.event_queue.clone();
        self.publish_archive(cx);
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                inbox_store::query_identity_inbox(
                    rt.app().db(),
                    &IdentityInboxQuery {
                        kind,
                        state: Some("candidate".to_string()),
                        unresolved_only,
                        offset,
                        limit: 10,
                    },
                )
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &events,
                AppEvent::Archive(Box::new(Event::IdentityInboxLoaded(req, result))),
            );
        })
        .detach();
    }
    fn read_task_archive(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            self.publish_archive(cx);
            return;
        };
        let a = &mut self.archive;
        a.read += 1;
        let request = a.read;
        let m = &mut a.model;
        m.loading = true;
        a.probe = None;
        let q = json!({"filter":m.filter(),"batch":m.batch,"offset":m.offset,"demands":m.demands,"demandOffset":m.demand_offset,
       "sources":if m.choosing{Some(m.requery.as_str())}else{None},"sourceOffset":m.source_offset});
        let events = self.event_queue.clone();
        self.publish_archive(cx);
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                let db = rt.app().db();
                let stamp = dbwork::archive_stamp(db)?;
                let page = dbwork::execute(db, dbwork::Command::Archive, json!([q]))?;
                Ok::<_, twilight_core::twilight_db::DbError>((stamp, page))
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &events,
                AppEvent::Archive(Box::new(Event::Read(request, result))),
            );
        })
        .detach()
    }
    pub(super) fn observe_task_archive(&mut self, cx: &mut Context<Self>) {
        self.observe_scan_card(cx);
        self.observe_archive_badge(cx);
        self.observe_downloads_card(cx);
        let changed = self.sync_cards_and_badge(cx);
        if changed && self.archive_open(cx) {
            self.publish_archive(cx);
        }
        if !self.archive_open(cx)
            || self.archive.probe.is_some()
            || self.archive.model.loading
            || self.archive.model.writing
            || self.archive.review.model.busy
            || self.archive.stamp.is_none()
        {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let g = self.archive.read;
        self.archive.probe = Some(g);
        let events = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let r = tokio::task::spawn_blocking(move || dbwork::archive_stamp(rt.app().db()))
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(&events, AppEvent::Archive(Box::new(Event::Probe(g, r))));
        })
        .detach()
    }
    fn update_task_badge(&mut self, cx: &mut Context<Self>) {
        let active = compute_badge_active_count(&self.archive.model, self.archive.metadata_active);
        if self.shell.read(cx).model.active_tasks != active {
            self.shell.update(cx, |s, cx| {
                s.model.active_tasks = active;
                cx.notify()
            });
        }
    }

    fn observe_downloads_card(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let rev = rt.downloads().revision();
        if self.archive.downloads_rev == Some(rev) || self.archive.downloads_poll_pending {
            return;
        }
        self.archive.downloads_poll_pending = true;
        let events = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let items = rt.downloads().list();
            let mut cards = Vec::with_capacity(items.len());
            for task in items {
                let index_state = if task.status == twilight_core::hub::provider_downloads::ProviderDownloadStatus::Completed {
                    match rt.downloads().is_indexed(&task.id).await {
                        Ok(true) => DownloadIndexState::Indexed,
                        Ok(false) => DownloadIndexState::Missing,
                        Err(_) => DownloadIndexState::Error,
                    }
                } else {
                    DownloadIndexState::Unknown
                };
                cards.push(map_download_task(&task, index_state));
            }
            push_event(
                &events,
                AppEvent::Archive(Box::new(Event::DownloadsLoaded(rev, cards))),
            );
        })
        .detach();
    }

    fn sync_cards_and_badge(&mut self, cx: &mut Context<Self>) -> bool {
        let prev_enrichment = self.archive.model.enrichment.clone();
        let prev_loudness = self.archive.model.loudness.clone();
        let prev_updater = self.archive.model.updater.clone();
        let prev_notices = self.archive.model.notices.clone();

        // 1. Enrichment card
        let enr_card = build_enrichment_card(
            &self.archive.model.data["counts"],
            self.archive.metadata_active,
            self.archive.cleared_enrichment_sig.as_deref(),
        );
        self.archive.model.enrichment = enr_card;

        // A maintenance preview and an unrelated maintenance failure are not loudness jobs.
        self.archive.model.loudness = self.archive.loudness_run.card.clone().map(|mut c|{
            if c.is_terminal(){
                c.cleared=self.archive.cleared_loudness_sig.as_deref()==Some(&c.id) ||
                    self.archive.notices.iter().any(|n|n.dedupe_key=="task-result:loudness");
            }
            c
        });

        // 3. Updater card + notice
        let upd_snap = crate::desktop_session::update_snapshot(cx);
        let updater_card = map_updater_snapshot(&upd_snap);
        if let Some(ref card) = updater_card {
            let sig = format!("{}:{}:{}", card.phase.as_state_str(), card.version, card.error);
            if self.archive.last_updater_notice_sig.as_ref() != Some(&sig)
                && matches!(card.phase, UpdaterPhase::Ready | UpdaterPhase::Error)
            {
                self.archive.last_updater_notice_sig = Some(sig.clone());
                let key = format!("notice:updater:{sig}");
                if !self.archive.cleared_notices.contains(&key) {
                    self.push_notice(TaskNoticeRecord {
                        id: key.clone(),
                        dedupe_key: key,
                        kind: if card.phase == UpdaterPhase::Error {
                            NoticeKind::Error
                        } else {
                            NoticeKind::Success
                        },
                        title: if card.phase == UpdaterPhase::Ready {
                            format!("更新 {} 已就绪", card.version)
                        } else {
                            "应用更新失败".into()
                        },
                        message: card.detail_text(),
                        time_label: chrono::Local::now().format("%H:%M").to_string(),
                        action_label: Some("打开更新设置".into()),
                        action_pending: false,
                        download_task_id: None,
                        attention: card.phase == UpdaterPhase::Error,
                        unread: true,
                    });
                }
            }
        }
        self.archive.model.updater = updater_card;

        // Match the original notice host: only records actually shown under the current filter become read.
        if self.archive_open(cx) {
            let filter=self.archive.model.filter().to_owned();
            for notice in &mut self.archive.notices { if notice.matches_filter(&filter) { notice.unread=false; } }
        }
        // 4. Notices
        self.archive.model.notices = self
            .archive
            .notices
            .iter()
            .filter(|n| !self.archive.cleared_notices.contains(&n.dedupe_key))
            .cloned()
            .collect();

        // 5. Re-apply download tombstones
        for d in &mut self.archive.model.downloads {
            let sig = download_terminal_sig(d);
            if d.is_terminal()
                && self
                    .archive
                    .cleared_downloads
                    .get(&d.id)
                    .is_some_and(|s| s == &sig)
            {
                d.cleared = true;
            }
        }

        self.update_task_badge(cx);
        prev_enrichment != self.archive.model.enrichment
            || prev_loudness != self.archive.model.loudness
            || prev_updater != self.archive.model.updater
            || prev_notices != self.archive.model.notices
    }

    pub(super) fn begin_loudness_task(&mut self) {
        self.archive.loudness_run.begin();
        if let Some(old)=self.archive.notices.iter_mut().find(|n|n.dedupe_key=="task-result:loudness") {
            old.action_label=None;
        }
    }
    pub(super) fn progress_loudness_task(&mut self,p:&twilight_core::maintenance::LoudnessScanProgress){
        self.archive.loudness_run.progress(p);
    }
    pub(super) fn cancelling_loudness_task(&mut self){self.archive.loudness_run.cancelling();}
    pub(super) fn finish_loudness_task(&mut self,result:&Result<twilight_core::maintenance::LoudnessScanSummary,String>){
        let Some(c)=self.archive.loudness_run.finish(result) else{return};
        let (label,kind,attention)=match c.effective_state(){
            "failed"=>("失败",NoticeKind::Error,true),
            "cancelled"=>("已取消",NoticeKind::Info,false),
            _=>("已完成",NoticeKind::Success,false),
        };
        let n=TaskNoticeRecord{id:format!("notice:library:{}",c.id),dedupe_key:"task-result:loudness".into(),kind,
            title:format!("响度分析：{label}"),message:c.detail_text(),
            time_label:chrono::Local::now().format("%H:%M").to_string(),action_label:Some("查看曲库".into()),
            action_pending:false,download_task_id:None,attention,unread:true};
        self.archive.cleared_notices.remove(&n.dedupe_key);self.push_notice(n);
    }
    pub(super) fn publish_podcast_notice(&mut self, event: super::network_controller::PodcastNoticeEvent, cx:&mut Context<Self>) {
        use super::network_controller::PodcastNoticeEvent::*;
        let record=match event {
            Removed{subscription,title,token}=>TaskNoticeRecord{
                id:format!("notice:podcast-undo:{token}"),dedupe_key:format!("podcast-unsubscribe:{subscription}"),
                kind:NoticeKind::Info,title:String::new(),message:format!("已取消订阅「{title}」，可在本次使用的通知记录中撤销并恢复收听进度。"),
                time_label:chrono::Local::now().format("%H:%M").to_string(),action_label:Some("撤销取消订阅".into()),unread:true,..Default::default()
            },
            result=>{
                let (token,kind,title,message,label)=match result{
                    Restored{token,title}=>(token,NoticeKind::Success,"",format!("已恢复订阅「{title}」及收听进度"),None),
                    Rejected{token,reason,expired}=>(token,NoticeKind::Error,"恢复订阅失败",reason,(!expired).then(||"重试恢复".into())),
                    Removed{..}=>unreachable!()
                };
                let id=format!("notice:podcast-undo:{token}");
                let Some(prior)=self.archive.notices.iter().find(|n|n.id==id) else{return;};
                TaskNoticeRecord{id,dedupe_key:prior.dedupe_key.clone(),kind,title:title.into(),message,action_label:label,
                    time_label:chrono::Local::now().format("%H:%M").to_string(),unread:true,..Default::default()}
            }
        };
        self.archive.cleared_notices.remove(&record.dedupe_key);self.push_notice(record);
        self.sync_cards_and_badge(cx);self.publish_archive(cx);
    }

    pub(super) fn publish_global_notice_record(&mut self,id:u64,req:&twilight_ui::overlays::GlobalNoticeRequest,changed:bool,cx:&mut Context<Self>){
        use twilight_ui::overlays::ToastKind;
        let key=format!("global-notice:{id}");
        let rec=TaskNoticeRecord{id:key.clone(),dedupe_key:key.clone(),kind:match req.kind{ToastKind::Info=>NoticeKind::Info,ToastKind::Success=>NoticeKind::Success,ToastKind::Warning=>NoticeKind::Warning,ToastKind::Error=>NoticeKind::Error},
            title:req.title.as_ref().map(ToString::to_string).unwrap_or_default(),message:req.message.trim().to_string(),action_label:req.action.as_ref().map(|a|a.label.to_string()),action_pending:false,download_task_id:None,
            time_label:chrono::Local::now().format("%H:%M").to_string(),attention:false,unread:true};
        if let Some(old)=self.archive.notices.iter_mut().find(|n|n.id==key){let unread=old.unread;let time=old.time_label.clone();*old=rec;if !changed{old.unread=unread;old.time_label=time;}}
        else if changed{self.archive.cleared_notices.remove(&key);self.push_notice(rec);}
        self.sync_cards_and_badge(cx);if self.archive_open(cx){self.publish_archive(cx);}
    }
    pub(super) fn complete_global_notice_record(&mut self,id:u64,cx:&mut Context<Self>){
        let key=format!("global-notice:{id}");if let Some(n)=self.archive.notices.iter_mut().find(|n|n.id==key){n.action_label=None;n.action_pending=false;}
        self.sync_cards_and_badge(cx);if self.archive_open(cx){self.publish_archive(cx);}
    }
    fn push_notice(&mut self, record: TaskNoticeRecord) {
        if self.archive.cleared_notices.contains(&record.dedupe_key) {
            return;
        }
        self.archive
            .notices
            .retain(|n| n.dedupe_key != record.dedupe_key);
        self.archive.notices.insert(0, record);
        retain_notice_history(&mut self.archive.notices);
    }
    fn observe_scan_card(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = &self.runtime else { return };
        let scan = rt.app().scan_service().snapshot();
        use twilight_core::ScanJobState::*;
        let card = (!matches!(scan.state, Idle)).then(|| ScanCard {
            id: scan.job_id,
            label: match scan.state {
                Running => "进行中",
                PauseRequested => "正在暂停",
                Paused => "已暂停",
                Cancelling => "正在取消",
                Interrupting => "正在保存进度",
                Interrupted => "已中断",
                Cancelled => "已取消",
                Completed => "已完成",
                Failed => "失败",
                Idle => "待命",
            }
            .into(),
            detail: scan
                .error
                .clone()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    format!(
                        "{} / {} 个文件",
                        scan.progress.checked_files, scan.progress.total_files
                    )
                }),
            current: scan.progress.checked_files,
            total: scan.progress.total_files,
            active: scan.state.is_active(),
            attention: matches!(scan.state, Failed | Interrupted),
            pause: scan.state == Running,
            resume: matches!(scan.state, Paused | Interrupted),
            cancel: matches!(scan.state, Running | Paused | PauseRequested | Interrupted),
            retry: matches!(scan.state, Failed | Cancelled),
        });
        let a = &mut self.archive;
        let was_seen = std::mem::replace(&mut a.scan_seen, true);
        if a.scan == card {
            return;
        }
        if let Some(c) = &card
            && was_seen
            && !c.active
            && c.label != "已中断"
            && a.scan
                .as_ref()
                .is_none_or(|s| s.id != c.id || s.label != c.label)
        {
            a.scan_notice = Some(c.clone());
            a.scan_notice_time = chrono::Local::now().format("%H:%M").to_string();
            a.cleared_scan = None;
        }
        a.scan = card;
        self.update_task_badge(cx);
        if self.archive_open(cx) {
            self.publish_archive(cx)
        }
    }
    fn scan_card_action(&mut self, id: u64, action: ScanAction, cx: &mut Context<Self>) {
        if action == ScanAction::Library {
            self.toggle_task_archive(cx);
            self.set_active_tool(None, cx);
            self.navigate_to_page("allSongs", cx);
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let service = rt.app().scan_service();
        let current = service.snapshot();
        if current.job_id != id {
            self.observe_scan_card(cx);
            return;
        }
        let result = match action {
            ScanAction::Pause => service.pause(id),
            ScanAction::Resume => service.resume(id),
            ScanAction::Cancel => service.cancel(id),
            ScanAction::Retry
                if matches!(
                    current.state,
                    twilight_core::ScanJobState::Failed | twilight_core::ScanJobState::Cancelled
                ) =>
            {
                service.scan_configured(ScanMode::Full).map(|_| ())
            }
            _ => return,
        };
        self.archive.model.scan_error = result.err().map_or_else(String::new, |e| e.to_string());
        self.observe_scan_card(cx);
        self.publish_archive(cx);
    }
    fn observe_archive_badge(&mut self, cx: &mut Context<Self>) {
        let a = &mut self.archive;
        if a.badge_pending
            || a.badge_last
                .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(1200))
        {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        a.badge_pending = true;
        a.badge_last = Some(std::time::Instant::now());
        let old = a.badge_revision;
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx,async move{let r=tokio::task::spawn_blocking(move||{
     let db=rt.app().db();let rev=twilight_core::twilight_db::library::get_browse_revision(db,"metadataTasks")?;
     let count=if old!=Some(rev){Some(db.read(|c|Ok(c.query_row("SELECT count(*) FROM metadata_jobs WHERE state IN ('queued','running','retry_wait')",[],|r|r.get::<_,usize>(0))?))?)}else{None};
     let quiet=if old.is_none(){Some(twilight_core::twilight_db::personal::get_app_kv_domain(db,"twilight-echo:notice-do-not-disturb")?.is_some_and(|(_,v)|v=="true"))}else{None};
     Ok::<_,twilight_core::twilight_db::DbError>((rev,count,quiet))}).await.map_err(|e|e.to_string()).and_then(|r|r.map_err(|e|e.to_string()));
     push_event(&queue,AppEvent::Archive(Box::new(Event::Badge(r))));
    }).detach()
    }
    pub(super) fn archive_dnd(&mut self, cx: &mut Context<Self>) {
        let quiet = !self.dialogs_host.read(cx).model.do_not_disturb;
        if quiet{self.notice_store.clear_active_for_dnd();}
        self.archive.badge_changed = true;
        self.dialogs_host.update(cx, |d, cx| {
            d.model.do_not_disturb = quiet;
            cx.notify()
        });
        self.shell.update(cx, |s, cx| {
            s.model.do_not_disturb = quiet;
            cx.notify()
        });
        if let Some(rt) = &self.runtime
            && let Err(e) = twilight_core::twilight_db::personal::upsert_app_kv_domain(
                rt.app().db(),
                "twilight-echo:notice-do-not-disturb",
                1,
                if quiet { "true" } else { "false" },
            )
        {
            self.report_error(format!("勿扰模式仅在本次会话生效：{e}"), cx);
        }
    }
    fn clear_archive_context(&mut self) {
        let a = &mut self.archive;
        a.review.clear();
        a.history = None;
        let m = &mut a.model;
        m.technical.clear();
        m.demands.clear();
        m.demand_offset = 0;
        m.choosing = false;
        m.requery.clear();
        m.review.clear();
        m.source_offset = 0;
        m.selected = None;
        m.message.clear();
        m.error.clear();
        m.data = Value::Null;
    }
    pub(super) fn finish_archive(&mut self, e: Event, cx: &mut Context<Self>) {
        match e {
            Event::Badge(r) => {
                self.archive.badge_pending = false;
                if let Ok((rev, count, quiet)) = r {
                    self.archive.badge_revision = Some(rev);
                    if let Some(n) = count {
                        self.archive.metadata_active = n;
                        self.sync_cards_and_badge(cx);
                    }
                    if let Some(v) = quiet
                        && !self.archive.badge_changed
                    {
                        self.dialogs_host
                            .update(cx, |d, _| d.model.do_not_disturb = v);
                        self.shell.update(cx, |s, _| s.model.do_not_disturb = v);
                    }
                }
                return;
            }
            Event::DownloadsLoaded(rev, mut cards) => {
                self.archive.downloads_poll_pending = false;
                self.archive.downloads_rev = Some(rev);
                for card in &mut cards {
                    if card.is_terminal()
                        && self
                            .archive
                            .cleared_downloads
                            .get(&card.id)
                            .is_some_and(|s| s == &download_terminal_sig(card))
                    {
                        card.cleared = true;
                    }
                }
                self.archive.model.downloads = cards;
                self.archive.model.downloads_error.clear();
                self.sync_cards_and_badge(cx);
                if self.archive_open(cx) {
                    self.publish_archive(cx);
                }
                return;
            }
            Event::DownloadActionFinished {
                id,
                refresh,
                refresh_library,
                err,
            } => {
                if let Some(d) = self.archive.model.downloads.iter_mut().find(|d| d.id == id) {
                    d.pending = false;
                    d.action_error = err.clone().unwrap_or_default();
                }
                if let Some(err) = err {
                    self.archive.model.action_error = err;
                } else {
                    self.archive.model.action_error.clear();
                }
                if refresh_library {
                    self.refresh_library(cx);
                }
                if refresh {
                    self.archive.downloads_rev = None;
                    self.observe_downloads_card(cx);
                }
                self.sync_cards_and_badge(cx);
                if self.archive_open(cx) {
                    self.publish_archive(cx);
                }
                return;
            }
            Event::DownloadPlayFinished(res) => {
                match res {
                    Ok(state) => {
                        if let Some(rt) = self.runtime.clone() {
                            self.project_playback(&rt, &state, cx);
                        }
                    }
                    Err(err) => {
                        self.archive.model.action_error = format!("播放已下载曲目失败：{err}");
                        if self.archive_open(cx) {
                            self.publish_archive(cx);
                        }
                    }
                }
                return;
            }
            Event::StoppedAll(res) => {
                self.archive.model.stopping_all = false;
                self.archive.model.writing = false;
                match res {
                    Ok(report) => {
                        self.archive.model.message = if report.cancelled_demands > 0 {
                            format!(
                                "已停止全部补全任务（取消 {} 项需求）",
                                report.cancelled_demands
                            )
                        } else {
                            "已停止全部补全任务".to_string()
                        };
                    }
                    Err(err) => {
                        self.archive.model.message = format!("停止补全任务失败：{err}");
                    }
                }
                self.sync_archive_auto_flags();
                let (new_imports, history) = (
                    self.archive.model.auto_new_imports,
                    self.archive.model.auto_history,
                );
                let active_jobs = self
                    .runtime
                    .as_ref()
                    .and_then(|rt| rt.auto_enrichment_status().ok())
                    .map(|s| s.active_jobs)
                    .unwrap_or(0);
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.maintenance.auto_new_imports = new_imports;
                    lp.model.maintenance.auto_history = history;
                    lp.model.maintenance.active_enrichment_jobs = active_jobs;
                    lp.model.maintenance.enrichment_stopping = false;
                    cx.notify();
                });
                self.refresh_settings_projection();
                if self.archive_open(cx) {
                    self.read_task_archive(cx);
                }
                return;
            }
            Event::AutoFlagsUpdated(res) => {
                self.archive.model.writing = false;
                match res {
                    Ok(status) => {
                        self.archive.model.auto_new_imports = status.new_imports;
                        self.archive.model.auto_history = status.history;
                        self.archive.model.error.clear();
                        self.local_pages.update(cx, |lp, cx| {
                            lp.model.maintenance.auto_new_imports = status.new_imports;
                            lp.model.maintenance.auto_history = status.history;
                            lp.model.maintenance.active_enrichment_jobs = status.active_jobs;
                            cx.notify();
                        });
                    }
                    Err(err) => {
                        self.sync_archive_auto_flags();
                        self.archive.model.message = format!("更新自动补全开关失败：{err}");
                    }
                }
                self.refresh_settings_projection();
                if self.archive_open(cx) {
                    self.publish_archive(cx);
                }
                return;
            }
            other => {
                if !self.archive_open(cx) {
                    return;
                }
                let a = &mut self.archive;
                match other {
                    Event::Read(id, result) if id == a.read => {
                        a.model.loading = false;
                        a.seq += 1;
                        a.model.generation = a.seq;
                        match result {
                            Ok((stamp, data)) => {
                                let m = &mut a.model;
                                m.offset = data["offset"].as_u64().unwrap_or(0) as usize;
                                if let Some(v) = data["demands"]["offset"].as_u64() {
                                    m.demand_offset = v as usize
                                }
                                if let Some(v) = data["sources"]["offset"].as_u64() {
                                    m.source_offset = v as usize
                                }
                                let prev = std::mem::replace(&mut m.data, data);
                                let rows =
                                    m.data["items"].as_array().map(Vec::as_slice).unwrap_or(&[]);
                                m.technical
                                    .retain(|id| rows.iter().any(|v| v["id"] == id.as_str()));
                                if !m.technical.contains(&m.demands) {
                                    m.demands.clear();
                                }
                                let kept_by_inbox = m.identity_inbox_open
                                    && m.review == a.review.model.scope_entity;
                                if !m.review.is_empty()
                                    && !kept_by_inbox
                                    && !m.row(&m.review).is_some_and(|v| {
                                        v["entity"].is_object()
                                            && a.review.model.scope_entity
                                                == v["entity"]["id"].as_str().unwrap_or("")
                                    })
                                {
                                    m.review.clear();
                                    a.review.clear();
                                    a.history = None;
                                }
                                if !m.requery.is_empty() {
                                    let r = m.row(&m.requery);
                                    let old = prev["items"]
                                        .as_array()
                                        .into_iter()
                                        .flatten()
                                        .find(|v| v["id"] == m.requery);
                                    if r.is_none_or(|v| {
                                        v["requery"] != true
                                            || old.is_some_and(|o| {
                                                o["state"] != v["state"]
                                                    || o["generation"] != v["generation"]
                                            })
                                    }) {
                                        m.requery.clear();
                                        m.choosing = false;
                                        m.selected = None;
                                    }
                                }
                                // A new job state need not close an identity comparison. Catalog, metadata
                                // or personal data changes invalidate its receipt, just as in the album.
                                if a.stamp.is_some_and(|s| s[1..] != stamp[1..])
                                    && !m.review.is_empty()
                                    && !a.review.model.busy
                                {
                                    a.review.model.identity_editor.invalid = true;
                                    a.review.model.identity_editor.close_comparison();
                                }
                                m.error.clear();
                                a.stamp = Some(stamp);
                            }
                            Err(e) => {
                                a.model.error = e;
                                a.stamp = None;
                            }
                        }
                        self.sync_archive_auto_flags();
                    }
                    Event::Probe(id, r) if a.probe == Some(id) && id == a.read => {
                        a.probe = None;
                        match r {
                            Ok(s) if Some(s) != a.stamp => {
                                self.read_task_archive(cx);
                                return;
                            }
                            Err(e) => {
                                a.model.error = e;
                                a.stamp = None;
                            }
                            _ => return,
                        }
                    }
                    Event::Changed(id, r) if a.write_req == Some(id) => {
                        a.write_req = None;
                        a.model.writing = false;
                        match r {
                            Ok(v) => a.model.message = v,
                            Err(e) => {
                                a.model.message = format!("操作结果尚未确认，请刷新记录后核对：{e}")
                            }
                        };
                        a.model.selected = None;
                        a.model.choosing = false;
                        self.read_task_archive(cx);
                        return;
                    }
                    Event::IdentityInboxLoaded(req, result) if req == a.identity_inbox_req => {
                        a.model.identity_inbox_loading = false;
                        match result {
                            Ok(page) => {
                                a.model.identity_inbox_total = page.total;
                                a.model.identity_inbox_offset = page.offset;
                                a.model.identity_inbox_items = page
                                    .items
                                    .into_iter()
                                    .map(|item| IdentityInboxEntry {
                                        entity_id: item.entity_id,
                                        kind: item.kind,
                                        name: item.name,
                                        subtitle: item.subtitle,
                                        link_state: item.link_state,
                                        candidate_count: item.candidate_count,
                                        sample_provider: item
                                            .sample
                                            .as_ref()
                                            .map(|s| s.provider.clone())
                                            .unwrap_or_default(),
                                        sample_title: item
                                            .sample
                                            .as_ref()
                                            .map(|s| s.title.clone())
                                            .unwrap_or_default(),
                                        sample_album: item
                                            .sample
                                            .as_ref()
                                            .map(|s| s.album.clone())
                                            .unwrap_or_default(),
                                    })
                                    .collect();
                            }
                            Err(err) => {
                                a.model.message = format!("读取身份复核收件箱失败：{err}");
                            }
                        }
                    }
                    _ => return,
                }
                self.publish_archive(cx)
            }
        }
    }
    fn change_archive(&mut self, name: &'static str, req: Value, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let a = &mut self.archive;
        a.read += 1;
        let job = a.read;
        a.write_req = Some(job);
        a.probe = None;
        a.model.writing = true;
        a.model.message.clear();
        let events = self.event_queue.clone();
        self.publish_archive(cx);
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = rt
                .change_metadata_task(name, req)
                .await
                .map_err(|e| e.to_string());
            push_event(
                &events,
                AppEvent::Archive(Box::new(Event::Changed(job, result))),
            );
        })
        .detach()
    }
    pub(super) fn archive_intent(&mut self, g: u64, act: Action, cx: &mut Context<Self>) {
        if !self.archive_open(cx) {
            return;
        }
        let a = &mut self.archive;
        let m = &mut a.model;
        if g != m.generation {
            return;
        }
        let available = !m.writing && !m.loading && m.error.is_empty();
        let query = match act {
            Action::Close => {
                self.toggle_task_archive(cx);
                return;
            }
            Action::Dnd => {
                self.handle_dialog_action(DialogsAction::ToggleDoNotDisturb, cx);
                return;
            }
            Action::Scan(id, c) => {
                self.scan_card_action(id, c, cx);
                return;
            }
            Action::Clear => {
                a.scan_notice = None;
                if let Some(s) = &a.scan
                    && !s.active
                {
                    a.cleared_scan = Some(s.id);
                }
                if let Some(enr) = &a.model.enrichment
                    && enr.is_terminal()
                {
                    a.cleared_enrichment_sig = Some(enrichment_terminal_sig(enr));
                }
                if let Some(loud) = &a.model.loudness
                    && loud.is_terminal()
                {
                    a.cleared_loudness_sig = Some(loud.id.clone());
                }
                for d in &a.model.downloads {
                    if d.is_terminal() {
                        a.cleared_downloads
                            .insert(d.id.clone(), download_terminal_sig(d));
                    }
                }
                for n in &a.notices {
                    a.cleared_notices.insert(n.dedupe_key.clone());
                }
                a.notices.clear();
                self.notice_store.clear_history();
                a.model.clear_completed();
                self.handle_dialog_action(DialogsAction::ClearNotifications, cx);
                self.update_task_badge(cx);
                self.publish_archive(cx);
                return;
            }
            _ if m.writing => return,
            Action::Refresh => true,
            Action::Filter(filter) if matches!(filter.as_str(), "all" | "active" | "attention") => {
                let leaving_inbox = m.identity_inbox_open;
                m.identity_inbox_open = false;
                if !leaving_inbox && filter == m.filter() {
                    return;
                }
                m.filter = filter;
                m.offset = 0;
                self.clear_archive_context();
                true
            }
            Action::Page(off)
                if available && off < m.data["total"].as_u64().unwrap_or(0) as usize =>
            {
                m.offset = off;
                self.clear_archive_context();
                true
            }
            Action::Records => {
                m.records = !m.records;
                false
            }
            Action::Technical(id) if m.row(&id).is_some() => {
                if !m.technical.remove(&id) {
                    m.technical.insert(id);
                }
                false
            }
            Action::Demands(id)
                if available && m.row(&id).is_some() && m.technical.contains(&id) =>
            {
                if m.demands == id {
                    m.demands.clear();
                } else {
                    m.demands = id;
                }
                m.demand_offset = 0;
                true
            }
            Action::DemandPage(off)
                if available
                    && m.data["demands"]["jobId"] == m.demands
                    && off < m.data["demands"]["total"].as_u64().unwrap_or(0) as usize =>
            {
                m.demand_offset = off;
                true
            }
            Action::Batch(batch)
                if batch.is_none()
                    || m.data["demands"]["items"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|v| v["batchId"].as_str() == batch.as_deref()) =>
            {
                m.batch = batch;
                m.offset = 0;
                self.clear_archive_context();
                true
            }
            Action::Retry(id) if available => {
                let Some(t) = m.row(&id).filter(|t| t["restart"] == true) else {
                    return;
                };
                let req = json!({"entityId":t["entity"]["id"]});
                self.change_archive("retry", req, cx);
                return;
            }
            Action::Cancel(id, batch)
                if available
                    && m.demands == id
                    && m.data["demands"]["jobId"] == id
                    && m.data["demands"]["items"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|v| v["batchId"] == batch && v["canCancel"] == true) =>
            {
                let Some(t) = m.row(&id) else { return };
                let req = json!({"jobId":id,"generation":t["generation"],"batchId":batch});
                self.change_archive("cancel", req, cx);
                return;
            }
            Action::Requery(id)
                if available && m.row(&id).is_some_and(|v| v["requery"] == true) =>
            {
                m.requery = if m.requery == id { String::new() } else { id };
                m.choosing = false;
                m.selected = None;
                m.data["sources"] = Value::Null;
                false
            }
            Action::Sources(id, off) if available && id == m.requery => {
                m.choosing = true;
                m.source_offset = off;
                true
            }
            Action::SelectSource(id, ent)
                if available && id == m.requery && m.data["sources"]["jobId"] == id =>
            {
                let Some(source) = m.data["sources"]["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|s| s["entity"]["id"] == ent)
                else {
                    return;
                };
                m.selected = if m
                    .selected
                    .as_ref()
                    .is_some_and(|s| s["entity"]["id"] == ent)
                {
                    None
                } else {
                    Some(source.clone())
                };
                false
            }
            Action::Submit(id) if available && id == m.requery => {
                let Some(t) = m.row(&id).filter(|v| v["requery"] == true) else {
                    return;
                };
                let Some(s) = &m.selected else { return };
                let mut req = json!({"items":[{"jobId":id,"generation":t["generation"],"entityId":s["entity"]["id"],"linkRevision":s["linkRevision"],"inputVersion":s["inputVersion"]}]});
                if let Some(b) = &m.batch {
                    req["batchId"] = json!(b)
                }
                self.change_archive("requery", req, cx);
                return;
            }
            Action::Review(id) if available => {
                let Some(ent) = m
                    .row(&id)
                    .and_then(|t| t["entity"]["id"].as_str())
                    .map(str::to_owned)
                else {
                    return;
                };
                a.review.clear();
                a.history = None;
                if m.review == id {
                    m.review.clear();
                    false
                } else {
                    m.review = id;
                    a.review.model = ReleaseModel {
                        tab: ReleaseTab::Curation,
                        scope_entity: ent.clone(),
                        identity_editor: twilight_pages::album_rating::IdentityEditor {
                            entity: ent,
                            ..Default::default()
                        },
                        ..Default::default()
                    };
                    self.read_archive_identity(cx);
                    return;
                }
            }
            Action::Identity(job, intent)
                if !m.review.is_empty() && a.review.job == job && !a.review.model.busy =>
            {
                match intent {
                    ReleaseIntent::Identity(twilight_pages::album_rating::IdentityIntent::Read)
                        if a.review.model.identity.is_none() =>
                    {
                        self.read_archive_identity(cx)
                    }
                    ReleaseIntent::Identity(i) => self.identity_in_surface(true, i, cx),
                    ReleaseIntent::History(off) => {
                        a.history = off;
                        self.read_archive_identity(cx)
                    }
                    _ => {}
                }
                return;
            }
            Action::StopAllEnrichment => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                if m.stopping_all {
                    return;
                }
                m.stopping_all = true;
                m.writing = true;
                m.message.clear();
                let events = self.event_queue.clone();
                self.publish_archive(cx);
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = rt.stop_all_metadata_enrichment(false).await;
                    push_event(
                        &events,
                        AppEvent::Archive(Box::new(Event::StoppedAll(result))),
                    );
                })
                .detach();
                return;
            }
            Action::ToggleAutoNewImports => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let next = !m.auto_new_imports;
                m.auto_new_imports = next;
                m.writing = true;
                m.message.clear();
                let events = self.event_queue.clone();
                self.publish_archive(cx);
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = rt.set_auto_enrichment_flags(Some(next), None).await;
                    push_event(
                        &events,
                        AppEvent::Archive(Box::new(Event::AutoFlagsUpdated(result))),
                    );
                })
                .detach();
                return;
            }
            Action::ToggleAutoHistory => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let next = !m.auto_history;
                m.auto_history = next;
                m.writing = true;
                m.message.clear();
                let events = self.event_queue.clone();
                self.publish_archive(cx);
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = rt.set_auto_enrichment_flags(None, Some(next)).await;
                    push_event(
                        &events,
                        AppEvent::Archive(Box::new(Event::AutoFlagsUpdated(result))),
                    );
                })
                .detach();
                return;
            }
            Action::ToggleIdentityInbox => {
                let opening = !m.identity_inbox_open;
                m.identity_inbox_open = opening;
                m.review.clear();
                a.review.clear();
                a.history = None;
                if opening {
                    self.load_archive_identity_inbox(cx);
                    return;
                }
                false
            }
            Action::IdentityInboxKind(kind) => {
                m.identity_inbox_kind = kind;
                m.identity_inbox_offset = 0;
                m.review.clear();
                a.review.clear();
                a.history = None;
                self.load_archive_identity_inbox(cx);
                return;
            }
            Action::ToggleIdentityInboxUnresolved => {
                m.identity_inbox_unresolved_only = !m.identity_inbox_unresolved_only;
                m.identity_inbox_offset = 0;
                m.review.clear();
                a.review.clear();
                a.history = None;
                self.load_archive_identity_inbox(cx);
                return;
            }
            Action::IdentityInboxPage(off) if off < m.identity_inbox_total => {
                m.identity_inbox_offset = off;
                m.review.clear();
                a.review.clear();
                a.history = None;
                self.load_archive_identity_inbox(cx);
                return;
            }
            Action::IdentityInboxReview(entity_id) => {
                a.review.clear();
                a.history = None;
                if m.review == entity_id {
                    m.review.clear();
                    false
                } else {
                    m.review = entity_id.clone();
                    a.review.model = ReleaseModel {
                        tab: ReleaseTab::Curation,
                        scope_entity: entity_id.clone(),
                        identity_editor: twilight_pages::album_rating::IdentityEditor {
                            entity: entity_id,
                            ..Default::default()
                        },
                        ..Default::default()
                    };
                    self.read_archive_identity(cx);
                    return;
                }
            }
            Action::OpenLibrary => {
                if self.archive_open(cx) {
                    self.toggle_task_archive(cx);
                }
                self.navigate_to_page("allSongs", cx);
                return;
            }
            Action::RefreshDownloads => {
                self.archive.downloads_rev = None;
                self.observe_downloads_card(cx);
                return;
            }
            Action::DownloadCancel(id) => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                if let Some(d) = m.downloads.iter_mut().find(|d| d.id == id) {
                    d.pending = true;
                    d.action_error.clear();
                }
                let events = self.event_queue.clone();
                self.publish_archive(cx);
                gpui_tokio::Tokio::spawn(cx, async move {
                    let err = rt.downloads().cancel(&id).await.err().map(|e| e.to_string());
                    push_event(
                        &events,
                        AppEvent::Archive(Box::new(Event::DownloadActionFinished {
                            id,
                            refresh: true,
                            refresh_library: false,
                            err,
                        })),
                    );
                })
                .detach();
                return;
            }
            Action::DownloadRetry(id) => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                if let Some(d) = m.downloads.iter_mut().find(|d| d.id == id) {
                    d.pending = true;
                    d.action_error.clear();
                }
                let events = self.event_queue.clone();
                self.publish_archive(cx);
                gpui_tokio::Tokio::spawn(cx, async move {
                    let err = rt.downloads().retry(&id).await.err().map(|e| e.to_string());
                    push_event(
                        &events,
                        AppEvent::Archive(Box::new(Event::DownloadActionFinished {
                            id,
                            refresh: true,
                            refresh_library: false,
                            err,
                        })),
                    );
                })
                .detach();
                return;
            }
            Action::DownloadPlay(id) => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let events = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let res = rt
                        .downloads()
                        .play_downloaded(&id)
                        .await
                        .map_err(|e| e.to_string());
                    push_event(
                        &events,
                        AppEvent::Archive(Box::new(Event::DownloadPlayFinished(res))),
                    );
                })
                .detach();
                return;
            }
            Action::DownloadReveal(id) => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                match rt
                    .downloads()
                    .reveal_path(&id)
                    .map_err(|e| e.to_string())
                    .and_then(|path| {
                        twilight_win32::window_ops::reveal_file_in_explorer(&path)
                            .map_err(|e| e.to_string())
                    }) {
                    Ok(()) => {
                        m.action_error.clear();
                    }
                    Err(err) => {
                        m.action_error = err;
                        self.publish_archive(cx);
                    }
                }
                return;
            }
            Action::DownloadAddToLibrary(id) => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                if let Some(d) = m.downloads.iter_mut().find(|d| d.id == id) {
                    d.pending = true;
                    d.action_error.clear();
                }
                let events = self.event_queue.clone();
                self.publish_archive(cx);
                gpui_tokio::Tokio::spawn(cx, async move {
                    let err = rt
                        .downloads()
                        .add_to_library(&id)
                        .await
                        .err()
                        .map(|e| e.to_string());
                    push_event(
                        &events,
                        AppEvent::Archive(Box::new(Event::DownloadActionFinished {
                            id,
                            refresh: true,
                            refresh_library: err.is_none(),
                            err,
                        })),
                    );
                })
                .detach();
                return;
            }
            Action::CancelLoudness(id) => {
                if !self.archive.loudness_run.card.as_ref().is_some_and(|c|c.id==id && c.state=="running"){return;}

                self.handle_dialog_action(
                    DialogsAction::M1Maintenance(
                        twilight_pages::dialogs::maintenance::MaintenanceDialogAction::StopLoudnessScan,
                    ),
                    cx,
                );
                return;
            }
            Action::CancelEnrichment => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                if m.stopping_all {
                    return;
                }
                m.stopping_all = true;
                m.writing = true;
                m.message.clear();
                let events = self.event_queue.clone();
                self.publish_archive(cx);
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = rt.stop_all_metadata_enrichment(false).await;
                    push_event(
                        &events,
                        AppEvent::Archive(Box::new(Event::StoppedAll(result))),
                    );
                })
                .detach();
                return;
            }
            Action::UpdaterCancel => {
                crate::desktop_session::request(cx, SessionCommand::CancelAppUpdateDownload);
                self.sync_cards_and_badge(cx);
                self.publish_archive(cx);
                return;
            }
            Action::UpdaterRetry => {
                crate::desktop_session::request(cx, SessionCommand::DownloadAppUpdate);
                self.sync_cards_and_badge(cx);
                self.publish_archive(cx);
                return;
            }
            Action::UpdaterInstall => {
                crate::desktop_session::request(cx, SessionCommand::InstallAppUpdate);
                self.sync_cards_and_badge(cx);
                self.publish_archive(cx);
                return;
            }
            Action::NoticeAction(id) => {
                if let Some(token)=id.strip_prefix("notice:podcast-undo:") {
                    let Some(record)=a.notices.iter_mut().find(|n|n.id==id && !n.action_pending && n.action_label.is_some()) else{return;};
                    record.action_pending=true;
                    self.handle_radio_action(twilight_shell::hub_pages::RadioPodcastAction::RestoreUnsubscribe(token.to_owned()),cx);
                    self.sync_cards_and_badge(cx);self.publish_archive(cx);
                    return;
                }
                if id.starts_with("notice:updater:") {
                    if self.archive_open(cx) {
                        self.toggle_task_archive(cx);
                    }
                    push_event(
                        &self.event_queue,
                        AppEvent::SettingsTarget(
                            twilight_ui::workspaces::settings_workspace::SettingsSectionKey::Updates,
                            Some("app-update".into()),
                        ),
                    );
                } else if id.starts_with("notice:library:") {
                    if self.archive_open(cx) {
                        self.toggle_task_archive(cx);
                    }
                    self.navigate_to_page("allSongs", cx);
                } else {
                    a.cleared_notices.insert(id.clone());
                    a.notices.retain(|n| n.id != id);
                    self.sync_cards_and_badge(cx);
                    self.publish_archive(cx);
                }
                return;
            }
            _ => return,
        };
        if query {
            self.read_task_archive(cx)
        } else {
            self.publish_archive(cx)
        }
    }
    pub(super) fn read_archive_identity(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let a = &mut self.archive;
        let job = a.review.advance();
        let history = a.history;
        let m = &mut a.review.model;
        m.busy = true;
        m.error.clear();
        m.identity_editor.close_comparison();
        let mut model = m.clone();
        let id = model.scope_entity.clone();
        let events = self.event_queue.clone();
        self.publish_archive(cx);
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                let db = rt.app().db();
                model.identity = Some(identity::detail(db, &id)?);
                let ed = &mut model.identity_editor;
                ed.personal_stamp = Some(identity::review::personal_stamp(db)?);
                let mut page = identity::candidates(db, &id, Some(ed.filter()), ed.offset, 6)?;
                if ed.offset > 0 && ed.offset >= page.total {
                    ed.offset = 0;
                    page = identity::candidates(db, &id, Some(ed.filter()), 0, 6)?
                }
                model.candidates = Some(page);
                model.history = history
                    .map(|off| identity::history(db, &id, off, 6))
                    .transpose()?;
                model.busy = false;
                Ok::<_, twilight_core::twilight_db::DbError>(Box::new(model))
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &events,
                AppEvent::ArchiveIdentity(Box::new(ReviewEvent::Read(job, result))),
            );
        })
        .detach()
    }
    pub(super) fn finish_archive_identity(&mut self, e: ReviewEvent, cx: &mut Context<Self>) {
        if !self.archive_open(cx) || self.archive.model.review.is_empty() {
            return;
        }
        let s = &mut self.archive.review;
        let m = &mut s.model;
        match e {
            ReviewEvent::Read(g, r) if g == s.job => match r {
                Ok(v) => *m = *v,
                Err(e) => {
                    m.busy = false;
                    m.identity = None;
                    m.error = e;
                }
            },
            ReviewEvent::IdentityPreview(g, r) if g == s.job => {
                m.busy = false;
                match r {
                    Ok(p) => {
                        m.identity_editor.preview = Some(p);
                        m.identity_editor.focus("compare");
                    }
                    Err(e) => {
                        m.identity_editor.invalid = true;
                        m.identity_editor.message = e;
                    }
                }
            }
            ReviewEvent::Requested(g, false, r) if g == s.job => {
                m.identity_editor.saving = false;
                m.identity_editor.message = r
                    .map(|v| v.0)
                    .unwrap_or_else(|e| format!("操作结果未确认，请核对：{e}"));
                let inbox_open = self.archive.model.identity_inbox_open;
                self.read_archive_identity(cx);
                self.read_task_archive(cx);
                if inbox_open {
                    self.load_archive_identity_inbox(cx);
                }
                return;
            }
            ReviewEvent::IdentityWritten(g, r) if g == s.job => {
                m.identity_editor.saving = false;
                m.identity_editor.invalid = true;
                m.identity_editor.message =
                    r.unwrap_or_else(|e| format!("操作结果未确认，请核对：{e}"));
                m.identity_editor.focus("read");
                let inbox_open = self.archive.model.identity_inbox_open;
                self.read_archive_identity(cx);
                self.read_task_archive(cx);
                if inbox_open {
                    self.load_archive_identity_inbox(cx);
                }
                return;
            }
            _ => return,
        }
        self.publish_archive(cx)
    }
}

fn compute_badge_active_count(model: &Model, metadata_active: usize) -> usize {
    let meta_in_model = ["queued", "running", "retry_wait"]
        .iter()
        .map(|k| model.data["counts"][k].as_u64().unwrap_or(0) as usize)
        .sum::<usize>();
    model
        .active_job_count()
        .saturating_sub(meta_in_model)
        .saturating_add(metadata_active.max(meta_in_model))
}

fn enrichment_terminal_sig(card: &EnrichmentJobCard) -> String {
    format!(
        "{}:{}:{}:{}:{}",
        card.effective_state(),
        card.completed,
        card.failed,
        card.skipped,
        card.total
    )
}

fn retain_notice_history(notices:&mut Vec<TaskNoticeRecord>){
    // Native order is newest first. Actionable results survive even when there are more than fifty.
    while notices.len()>50 {
        let ordinary=notices.iter().rposition(|n|n.action_label.is_none() && matches!(n.kind,NoticeKind::Info|NoticeKind::Success));
        let Some(i)=ordinary.or_else(||notices.iter().rposition(|n|n.action_label.is_none())) else {break};
        notices.remove(i);
    }
}

fn download_terminal_sig(card: &DownloadTaskCard) -> String {
    format!("{}:{}", card.status.as_state_str(), card.index_label())
}

fn build_enrichment_card(
    counts: &Value,
    metadata_active: usize,
    cleared_sig: Option<&str>,
) -> Option<EnrichmentJobCard> {
    let active = ["queued", "running", "retry_wait"]
        .iter()
        .map(|k| counts[k].as_u64().unwrap_or(0) as usize)
        .sum::<usize>()
        .max(metadata_active);
    let completed = counts["succeeded"].as_u64().unwrap_or(0) as usize;
    let failed = counts["failed"].as_u64().unwrap_or(0) as usize;
    let skipped = counts["skipped"].as_u64().unwrap_or(0) as usize;
    let total = active + completed + failed + skipped;
    if total == 0 {
        return None;
    }
    let state = if active > 0 {
        "running"
    } else if failed > 0 {
        "failed"
    } else {
        "completed"
    }
    .to_string();
    let mut card = EnrichmentJobCard {
        state,
        total,
        completed,
        failed,
        skipped,
        error: String::new(),
        cleared: false,
    };
    if card.is_terminal() && cleared_sig == Some(enrichment_terminal_sig(&card).as_str()) {
        card.cleared = true;
    }
    Some(card)
}

fn map_updater_snapshot(
    snap: &twilight_win32::updater::AppUpdateSnapshot,
) -> Option<UpdaterJobCard> {
    use twilight_win32::updater::AppUpdateProgressPhase as P;
    if !snap.checking && snap.progress.phase == P::Idle {
        return None;
    }
    let phase = match snap.progress.phase {
        P::Idle => UpdaterPhase::Idle,
        P::Resolving => UpdaterPhase::Resolving,
        P::Downloading | P::Paused => UpdaterPhase::Downloading,
        P::Retrying => UpdaterPhase::Retrying,
        P::Cancelling => UpdaterPhase::Cancelling,
        P::Cancelled => UpdaterPhase::Cancelled,
        P::Verifying => UpdaterPhase::Verifying,
        P::Ready => UpdaterPhase::Ready,
        P::Installing => UpdaterPhase::Installing,
        P::Error => UpdaterPhase::Error,
    };
    Some(UpdaterJobCard {
        checking: snap.checking,
        phase,
        version: snap
            .progress
            .version
            .clone()
            .or_else(|| snap.check.as_ref().and_then(|c| c.latest_version.clone()))
            .unwrap_or_default(),
        received_bytes: snap.progress.received_bytes,
        total_bytes: snap.progress.total_bytes,
        message: snap.progress.message.clone().unwrap_or_default(),
        error: snap.progress.error.clone().unwrap_or_default(),
        pending: false,
    })
}

fn map_download_task(
    task: &twilight_core::hub::provider_downloads::CoreDownloadTask,
    index_state: DownloadIndexState,
) -> DownloadTaskCard {
    use twilight_core::hub::provider_downloads::ProviderDownloadStatus as S;
    let status = match task.status {
        S::Queued => DownloadStatus::Queued,
        S::Preparing => DownloadStatus::Preparing,
        S::Downloading => DownloadStatus::Downloading,
        S::Completed => DownloadStatus::Completed,
        S::Failed => DownloadStatus::Failed,
        S::Cancelled => DownloadStatus::Cancelled,
    };
    let quality = task
        .actual_quality
        .unwrap_or(task.requested_quality)
        .label()
        .to_string();
    DownloadTaskCard {
        id: task.id.clone(),
        provider_id: task.provider_id.clone(),
        title: task.track.title.clone(),
        artist: task.track.artist.clone(),
        quality_label: quality,
        status,
        progress: task.progress,
        queue_position: task.queue_position,
        error: task.error.clone().unwrap_or_default(),
        warning: task.warning.clone().unwrap_or_default(),
        index_state,
        index_error: String::new(),
        action_error: String::new(),
        pending: false,
        cleared: false,
    }
}

#[cfg(test)]
mod task_archive_controller_m15_tests {
    use super::*;

    #[test]
    fn fifty_record_limit_removes_ordinary_rows_but_keeps_actions() {
        let mut records:Vec<_>=(0..51).map(|n|TaskNoticeRecord{id:n.to_string(),kind:NoticeKind::Error,action_label:Some("重试".into()),..Default::default()}).collect();
        retain_notice_history(&mut records);assert_eq!(records.len(),51);
        records[0].action_label=None;records[0].kind=NoticeKind::Info;
        records[50].action_label=None;retain_notice_history(&mut records);
        assert_eq!(records.len(),50);assert_eq!(records[0].id,"1");assert_eq!(records.last().unwrap().id,"50");
    }
    #[test]
    fn badge_count_and_tombstones_project_all_task_domains() {
        let mut model = Model::default();
        model.enrichment = build_enrichment_card(&json!({"running": 1, "succeeded": 2}), 0, None);
        model.loudness = Some(twilight_pages::dialogs::task_archive::LoudnessJobCard {id:"run".into(),state:"running".into(),processed:3,total:10,current_title:"Track".into(),..Default::default()});
        model.updater = Some(UpdaterJobCard {
            checking: false,
            phase: UpdaterPhase::Downloading,
            ..Default::default()
        });
        model.downloads = vec![DownloadTaskCard {
            id: "dl-1".into(),
            status: DownloadStatus::Downloading,
            ..Default::default()
        }];
        assert_eq!(compute_badge_active_count(&model, 0), 4);
        assert_eq!(compute_badge_active_count(&model, 2), 6);

        let completed_enr =
            build_enrichment_card(&json!({"succeeded": 3, "failed": 0}), 0, None).unwrap();
        let sig = enrichment_terminal_sig(&completed_enr);
        let tombstoned =
            build_enrichment_card(&json!({"succeeded": 3, "failed": 0}), 0, Some(&sig)).unwrap();
        assert!(tombstoned.cleared);
        assert!(!tombstoned.is_visible("all"));
    }

    #[test]
    fn map_updater_snapshot_ignores_idle_non_checking_and_maps_ready_phase() {
        let idle = twilight_win32::updater::AppUpdateSnapshot::default();
        assert!(map_updater_snapshot(&idle).is_none());

        let mut ready = idle;
        ready.progress.phase = twilight_win32::updater::AppUpdateProgressPhase::Ready;
        ready.progress.version = Some("1.9.0".into());
        ready.progress.received_bytes = 500;
        ready.progress.total_bytes = 500;
        let card = map_updater_snapshot(&ready).expect("ready updater card");
        assert_eq!(card.phase, UpdaterPhase::Ready);
        assert_eq!(card.version, "1.9.0");
        assert!(card.can_install());
    }
}
