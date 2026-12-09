//! Native GPUI controls with the original generation-, cancellation- and expiry-aware presenter.
mod session;
mod view;
use gpui::{Context, EventEmitter};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
#[derive(Clone)]
pub enum Event {
    Call {
        id: u64,
        op: String,
        args: Value,
        cancel: Arc<AtomicBool>,
    },
    Observe,
    Changed,
}
pub struct Panel {
    vm: Option<session::Session>,
    pub frame: Value,
    pub vm_error: String,
    pub menu: String,
    pub edits: [String; 3],
    pub visible: bool,
    pub polling: bool,
    pending: HashMap<u64, Arc<AtomicBool>>,
}
impl EventEmitter<Event> for Panel {}
impl Drop for Panel {
    fn drop(&mut self) {
        for c in self.pending.values() {
            c.store(true, Ordering::Release)
        }
    }
}
impl Panel {
    pub fn new() -> Self {
        let (vm, e) = match session::Session::new() {
            Ok(vm) => (Some(vm), String::new()),
            Err(e) => (None, e),
        };
        Self {
            vm,
            vm_error: e,
            frame: Value::Null,
            menu: String::new(),
            edits: Default::default(),
            visible: true,
            polling: false,
            pending: HashMap::new(),
        }
    }
    pub fn start(&mut self, cx: &mut Context<Self>) {
        self.act("setScope", json!(["library"]), cx);
        cx.spawn(async move |h, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(850))
                    .await;
                if h.update(cx, |v, cx| {
                    if !v.visible {
                        return;
                    }
                    if v.frame["state"]["token"]["expiresAt"]
                        .as_i64()
                        .is_some_and(|at| at <= chrono::Utc::now().timestamp_millis())
                    {
                        v.act("clock", json!([]), cx);
                    }
                    if !v.polling
                        && v.frame["state"]["token"].is_object()
                        && !v.frame["state"]["saving"].as_bool().unwrap_or(false)
                    {
                        v.polling = true;
                        cx.emit(Event::Observe);
                    }
                })
                .is_err()
                {
                    break;
                }
            }
        })
        .detach()
    }
    pub fn observed(
        &mut self,
        status: Result<Value, String>,
        context_changed: bool,
        cx: &mut Context<Self>,
    ) {
        self.polling = false;
        if !self.visible {
            return;
        }
        if context_changed {
            self.act("invalidate", json!([]), cx);
            return;
        }
        match status {
            Ok(s) => {
                let t = &self.frame["state"]["token"];
                if let Some(t) = t.as_object()
                    && s.as_object()
                        .is_some_and(|m| m.iter().any(|(k, v)| Some(v) != t.get(k)))
                {
                    self.act("invalidate", json!([]), cx);
                }
            }
            Err(_) => self.act("invalidate", json!([]), cx),
        }
    }
    pub fn reply(
        &mut self,
        id: u64,
        result: Result<Value, (String, bool)>,
        cx: &mut Context<Self>,
    ) {
        if self.pending.remove(&id).is_none() {
            return;
        }
        match result {
            Ok(v) => self.act("resolve", json!([id, v]), cx),
            Err((e, stale)) => self.act("reject", json!([id, e, stale]), cx),
        }
    }
    pub fn act(&mut self, name: &str, args: Value, cx: &mut Context<Self>) {
        let Some(vm) = &self.vm else { return };
        self.menu.clear();
        let prev_tree = self.frame["state"]["treeSearch"]
            .as_str()
            .map(str::to_owned);
        let prev_facet = self.frame["state"]["facetSearch"]
            .as_str()
            .map(str::to_owned);
        match vm.call(name, args) {
            Err(e) => self.vm_error = e,
            Ok(mut f) => {
                if f["state"]["treeSearch"].as_str() != prev_tree.as_deref() {
                    self.edits[0] = f["state"]["treeSearch"].as_str().unwrap_or("").into()
                }
                if f["state"]["facetSearch"].as_str() != prev_facet.as_deref() {
                    self.edits[2] = f["state"]["facetSearch"].as_str().unwrap_or("").into()
                }
                if let Some(rs) = f["cancelled"].as_array() {
                    for id in rs.iter().filter_map(Value::as_u64) {
                        if let Some(c) = self.pending.remove(&id) {
                            c.store(true, Ordering::Release)
                        }
                    }
                }
                let events = f["events"].take();
                self.frame = f;
                for e in events.as_array().into_iter().flatten() {
                    if e["op"] == "changed" {
                        cx.emit(Event::Changed);
                        continue;
                    }
                    let id = e["id"].as_u64().unwrap();
                    let c = Arc::new(AtomicBool::new(false));
                    self.pending.insert(id, c.clone());
                    cx.emit(Event::Call {
                        id,
                        op: e["op"].as_str().unwrap().into(),
                        args: e["q"].clone(),
                        cancel: c,
                    });
                }
            }
        }
        cx.notify();
    }
}
