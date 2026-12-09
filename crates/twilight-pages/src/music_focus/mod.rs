//! Native controls over the original Focus presenter and its cancellation/CAS rules.
mod conditions;
mod controls;
#[cfg(test)]
mod tests;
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
        request_id: Option<String>,
        cancel: Arc<AtomicBool>,
    },
    Observe,
}
pub struct Panel {
    vm: Option<crate::view_session::ViewSession>,
    pub frame: Value,
    pub error: String,
    pub visible: bool,
    pub polling: bool,
    pub menu: String,
    pub inputs: HashMap<String, String>,
    pub additions: HashMap<String, String>,
    pub scroll: gpui::ScrollHandle,
    pub loaded: Option<String>,
    initialized: bool,
    queued_load: Option<Value>,
    pending: HashMap<u64, Arc<AtomicBool>>,
}
impl EventEmitter<Event> for Panel {}
impl Drop for Panel {
    fn drop(&mut self) {
        for c in self.pending.values() {
            c.store(true, Ordering::Release);
        }
    }
}
impl Panel {
    pub fn new() -> Self {
        let (vm, error) = match crate::view_session::ViewSession::with(
            include_str!("../../assets/focus-view.js"),
            "focusAction",
            "focusFrame",
        ) {
            Ok(v) => (Some(v), String::new()),
            Err(e) => (None, e),
        };
        Self {
            vm,
            frame: Value::Null,
            error,
            visible: true,
            polling: false,
            menu: String::new(),
            inputs: HashMap::new(),
            additions: HashMap::new(),
            scroll: gpui::ScrollHandle::new(),
            loaded: None,
            initialized: false,
            queued_load: None,
            pending: HashMap::new(),
        }
    }
    pub fn start(&mut self, cx: &mut Context<Self>) {
        self.polling = true;
        cx.emit(Event::Observe);
        cx.spawn(async move |h, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(750))
                    .await;
                if h.update(cx, |p, cx| {
                    if p.visible {
                        p.act("clock", json!([]), cx);
                        if !p.polling {
                            p.polling = true;
                            cx.emit(Event::Observe);
                        }
                    }
                })
                .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }
    pub fn observe(&mut self, result: Result<Value, String>, cx: &mut Context<Self>) {
        self.polling = false;
        if !self.visible {
            return;
        }
        match result {
            Ok(value) => {
                let first = !self.initialized;
                self.initialized = true;
                self.error.clear();
                self.act("observe", json!([value, "music-focus"]), cx);
                if first {
                    self.act("toggle", json!([]), cx);
                    if let Some(args) = self.queued_load.take() {
                        self.act("load", args, cx);
                    }
                }
            }
            Err(e) => {
                self.error = e;
                self.act("invalidate", json!([]), cx);
            }
        }
    }
    pub fn load(&mut self, query: Value, key: String, name: String, cx: &mut Context<Self>) {
        let args = json!([query,{"id":key,"name":name}]);
        self.loaded = Some(key);
        self.inputs.clear();
        if !self.initialized {
            self.queued_load = Some(args);
            return;
        }
        self.act("load", args, cx);
    }
    pub fn reply(
        &mut self,
        id: u64,
        result: Result<Value, (String, String)>,
        cx: &mut Context<Self>,
    ) {
        if self.pending.remove(&id).is_none() {
            return;
        }
        match result {
            Ok(v) => self.act("resolve", json!([id, v]), cx),
            Err((message, code)) => self.act("reject", json!([id, message, code]), cx),
        }
    }
    pub fn act(&mut self, name: &str, args: Value, cx: &mut Context<Self>) {
        let Some(vm) = &self.vm else { return };
        if !matches!(name, "observe" | "clock" | "resolve" | "reject") {
            self.menu.clear();
        }
        match vm.call(name, args) {
            Err(e) => self.error = e,
            Ok(mut frame) => {
                for id in frame["cancelled"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_u64)
                {
                    if let Some(c) = self.pending.remove(&id) {
                        c.store(true, Ordering::Release);
                    }
                }
                let events = frame["events"].take();
                self.frame = frame;
                for e in events.as_array().into_iter().flatten() {
                    let id = e["id"].as_u64().unwrap();
                    let cancel = Arc::new(AtomicBool::new(false));
                    self.pending.insert(id, cancel.clone());
                    cx.emit(Event::Call {
                        id,
                        op: e["op"].as_str().unwrap().into(),
                        args: e["q"].clone(),
                        request_id: e["requestId"].as_str().map(str::to_owned),
                        cancel,
                    });
                }
            }
        }
        cx.notify();
    }
}
