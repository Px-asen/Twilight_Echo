//! The library staging page shares Electron's Core health service and native identity editors.
mod editors;
mod identity;
mod request;
mod tasks;
mod view;
use crate::album_rating::{ReleaseIntent, ReleaseModel};
use crate::dialogs::{DialogsAction, DialogsActions, maintenance::MaintenanceDialogAction};
use gpui::{Context, prelude::*};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use twilight_core::TwilightRuntime;

pub struct Panel {
    rt: Arc<TwilightRuntime>,
    actions: DialogsActions,
    snapshot: Value,
    page: Value,
    category: String,
    filter: String,
    offset: usize,
    coverage: bool,
    records: bool,
    archive: crate::dialogs::task_archive::Model,
    inbox: Value,
    inbox_offset: usize,
    selected: Value,
    detail: Value,
    identity: ReleaseModel,
    identity_entity: Option<String>,
    draft: Option<editors::Draft>,
    menu: String,
    busy: bool,
    page_busy: bool,
    detail_busy: bool,
    error: String,
    detail_error: String,
    notice: String,
    request: u64,
    detail_request: u64,
    poll: Option<gpui::Task<()>>,
    scroll: gpui::ScrollHandle,
    findings_anchor: gpui::ScrollAnchor,
    detail_anchor: gpui::ScrollAnchor,
    scroll_target: Option<bool>,
}
impl Panel {
    pub fn new(rt: Arc<TwilightRuntime>, actions: DialogsActions, cx: &mut Context<Self>) -> Self {
        let scroll = gpui::ScrollHandle::new();
        let mut s = Self {
            rt,
            actions,
            snapshot: Value::Null,
            page: Value::Null,
            category: String::new(),
            filter: String::new(),
            offset: 0,
            coverage: false,
            records: false,
            archive: Default::default(),
            inbox: Value::Null,
            inbox_offset: 0,
            selected: Value::Null,
            detail: Value::Null,
            identity: ReleaseModel::default(),
            identity_entity: None,
            draft: None,
            menu: String::new(),
            busy: false,
            page_busy: false,
            detail_busy: false,
            error: String::new(),
            detail_error: String::new(),
            notice: String::new(),
            request: 0,
            detail_request: 0,
            poll: None,
            findings_anchor: gpui::ScrollAnchor::for_handle(scroll.clone()),
            detail_anchor: gpui::ScrollAnchor::for_handle(scroll.clone()),
            scroll,
            scroll_target: None,
        };
        s.read("status", json!({}), cx);
        s.read_inbox(cx);
        s
    }
    pub fn observed(&self) -> Value {
        let b = self.scroll.bounds();
        json!({"snapshot":self.snapshot,"page":self.page,"coverage":self.coverage,"records":self.records,"archive":self.archive,"category":self.category,"filter":self.filter,"offset":self.offset,"inbox":self.inbox,"selected":self.selected,"detail":self.detail,"busy":self.working(),"detailBusy":self.detail_busy,"error":self.error,"detailError":self.detail_error,"draft":self.draft.as_ref().map(|d|json!({"operation":d.operation,"mode":d.mode,"value":d.value})),"notice":self.notice,"scrollBounds":[b.origin.x.as_f32(),b.origin.y.as_f32(),b.size.width.as_f32(),b.size.height.as_f32()]})
    }
    pub fn scroll_handle(&self) -> gpui::ScrollHandle {
        self.scroll.clone()
    }
    fn working(&self) -> bool {
        self.busy
            || (self.coverage && self.page_busy)
            || matches!(
                self.snapshot["phase"].as_str(),
                Some("scanning" | "repairing")
            )
    }
    fn read(&mut self, action: &'static str, q: Value, cx: &mut Context<Self>) {
        self.poll = None;
        self.request += 1;
        let request = self.request;
        self.busy = true;
        self.error.clear();
        let rt = self.rt.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            request::read(action, q, |action, q| {
                let rt = rt.clone();
                async move {
                    rt.library_health(action, q)
                        .await
                        .map_err(|e| e.to_string())
                }
            })
            .await
        });
        cx.spawn(async move |this, cx| {
            let reply = job
                .await
                .unwrap_or_else(|e| request::Reply::failed(e.to_string()));
            let _ = this.update(cx, |s, cx| {
                if s.request != request {
                    return;
                }
                s.busy = false;
                let retry_status = reply.snapshot.is_none();
                if let Some(snapshot) = reply.snapshot {
                    let changed = snapshot["report"]["id"] != s.snapshot["report"]["id"];
                    s.snapshot = snapshot;
                    if changed {
                        s.page = Value::Null;
                        s.offset = 0;
                    }
                    if s.coverage && !s.snapshot["report"].is_null() {
                        s.read_page(cx)
                    }
                    if !matches!(s.snapshot["phase"].as_str(), Some("scanning" | "repairing")) {
                        s.read_inbox(cx);
                    }
                }
                s.error = reply.error.unwrap_or_default();
                if retry_status {
                    s.schedule_poll(Duration::from_millis(2500), cx);
                } else if matches!(s.snapshot["phase"].as_str(), Some("scanning" | "repairing")) {
                    s.schedule_poll(Duration::from_millis(1200), cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn schedule_poll(&mut self, delay: Duration, cx: &mut Context<Self>) {
        self.poll = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |s, cx| {
                s.read("status", json!({}), cx);
            });
        }));
    }
    fn read_page(&mut self, cx: &mut Context<Self>) {
        self.page_busy = true;
        let q = json!({"id":self.snapshot["report"]["id"],"category":if self.category.is_empty(){Value::Null}else{json!(self.category)},"state":if self.filter.is_empty(){Value::Null}else{json!(self.filter)},"offset":self.offset,"limit":20});
        let request = self.request;
        let filter = (self.category.clone(), self.filter.clone(), self.offset);
        let rt = self.rt.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            rt.library_health("page", q)
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let r = job.await.map_err(|e| e.to_string()).and_then(|v| v);
            let _ = this.update(cx, |s, cx| {
                if request != s.request
                    || filter != (s.category.clone(), s.filter.clone(), s.offset)
                    || !s.coverage
                {
                    return;
                }
                match r {
                    Ok(v) => s.page = v,
                    Err(e) => s.error = e,
                }
                s.page_busy = false;
                cx.notify();
            });
        })
        .detach();
    }
    fn show_findings(&mut self, category: String, filter: String, cx: &mut Context<Self>) {
        self.category = category;
        self.filter = filter;
        self.offset = 0;
        self.page = Value::Null;
        self.close_detail();
        self.read_page(cx);
        self.scroll_target = Some(false);
        cx.notify();
    }
    fn read_inbox(&mut self, cx: &mut Context<Self>) {
        let db = self.rt.app().db().clone();
        let offset = self.inbox_offset;
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            twilight_core::twilight_db::inbox_store::query_identity_inbox(
                &db,
                &twilight_core::twilight_db::inbox_store::IdentityInboxQuery {
                    offset,
                    limit: 6,
                    unresolved_only: true,
                    ..Default::default()
                },
            )
            .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let r = job.await.map_err(|e| e.to_string()).and_then(|v| v);
            let _ = this.update(cx, |s, cx| {
                match r {
                    Ok(v) => s.inbox = serde_json::to_value(v).unwrap(),
                    Err(e) => s.error = e,
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn close_detail(&mut self) {
        self.detail_request += 1;
        self.selected = Value::Null;
        self.detail = Value::Null;
        self.detail_busy = false;
        self.detail_error.clear();
        self.draft = None;
        self.identity_entity = None;
    }
    fn inspect(&mut self, issue: Value, cx: &mut Context<Self>) {
        self.close_detail();
        self.selected = issue;
        self.read_detail(cx);
        self.scroll_target = Some(true);
        if self.selected["state"] == "review" {
            if let Some(id) = self.selected["entity"]["id"].as_str() {
                self.load_identity(id.to_owned(), cx);
            }
        }
    }
    fn read_detail(&mut self, cx: &mut Context<Self>) {
        let Some(entity) = self.selected["entity"]["id"].as_str().map(str::to_owned) else {
            return;
        };
        self.detail_request += 1;
        let request = self.detail_request;
        self.detail_busy = true;
        self.detail_error.clear();
        let rt = self.rt.clone();
        let q = json!({"entityId":entity,"language":self.snapshot["report"]["language"].as_str().unwrap_or("zh-Hans")});
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            rt.library_health("detail", q)
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let r = job.await.map_err(|e| e.to_string()).and_then(|v| v);
            let _ = this.update(cx, |s, cx| {
                if request != s.detail_request {
                    return;
                }
                s.detail_busy = false;
                match r {
                    Ok(v) => s.detail = v,
                    Err(e) => s.detail_error = e,
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub fn identity_action(&mut self, intent: ReleaseIntent, cx: &mut Context<Self>) {
        self.handle_identity(intent, cx)
    }
}
