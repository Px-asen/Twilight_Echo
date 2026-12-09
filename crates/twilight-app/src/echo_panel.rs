//! Native renderer for the Echo compatibility package’s opt-in panel. The
//! plugin remains the sole owner of conversations, profiles, jobs and storage.
use super::*;
use gpui::{prelude::*, *};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc, time::Duration};
pub(super) const ID: &str = "com.twilightecho.compat.echo";
pub(super) fn accepts(id: &str, experience: &str, renderer: &Value) -> bool {
    id == ID && experience == "chat" && renderer == "echo-assistant-v1"
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sheet {
    Chat,
    History,
    Tasks,
    Shortcuts,
    Roles,
    Settings,
    Playlist,
}
#[derive(Clone)]
enum Action {
    Refresh,
    New,
    History,
    Load(String),
    AskDelete(String),
    Delete(String),
    CancelDelete,
    ToggleReport(String),
    Analyze(String),
    ComposePlaylist,
    Open(Sheet),
    Fill(String),
    Workflow(&'static str),
    Send,
    Stop,
    Confirm(String, bool),
    Role(String),
    SaveProfile,
    SelectProfile(String),
    EditProfile(String),
    Protocol(String),
}

#[derive(Clone, Copy)]
struct Hover {
    at: std::time::Instant,
    from: f32,
    to: f32,
}
impl Hover {
    fn value(self, t: std::time::Instant) -> (f32, bool) {
        let duration = 0.160 * (self.to - self.from).abs();
        if duration == 0. {
            return (self.to, false);
        }
        let x = t.saturating_duration_since(self.at).as_secs_f32() / duration;
        let ease = twilight_ui::CubicBezier {
            x1: 0.25,
            y1: 0.1,
            x2: 0.25,
            y2: 1.,
        };
        (self.from + (self.to - self.from) * ease.sample(x), x < 1.)
    }
}
pub(super) struct Panel {
    card_motion: HashMap<String, Hover>,
    rt: Arc<TwilightRuntime>,
    data: Value,
    session: Value,
    run: Value,
    sheet: Sheet,
    confirm: Option<String>,
    drafts: HashMap<String, String>,
    reports: std::collections::HashSet<String>,
    busy: bool,
    error: Option<String>,
    profile: Value,
    playlist: Value,
    job: Option<Task<()>>,
    poll: Option<Task<()>>,
}
#[path = "echo_panel_view.rs"]
mod view;
fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}
fn rows(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}
fn active(run: &Value) -> bool {
    matches!(
        text(run, "phase"),
        "preparing" | "generating" | "tool" | "confirming" | "scanning" | "stopping"
    )
}
async fn call(rt: &TwilightRuntime, req: Value) -> Result<Value, String> {
    rt.invoke_experience_request(ID, &req)
        .await
        .map_err(|e| twilight_core::twilight_plugins::redact_sensitive_text(&e.to_string()))
}
impl Panel {
    pub(super) fn new(rt: Arc<TwilightRuntime>, cx: &mut Context<Self>) -> Self {
        let mut v = Self {
            rt,
            data: Value::Null,
            session: Value::Null,
            run: Value::Null,
            sheet: Sheet::Chat,
            confirm: None,
            card_motion: HashMap::new(),
            drafts: HashMap::new(),
            reports: Default::default(),
            busy: false,
            error: None,
            profile: Value::Null,
            playlist: json!({"scene":"","style":"","count":"20"}),
            job: None,
            poll: None,
        };
        v.act(Action::Refresh, cx);
        v
    }
    fn current(&self) -> String {
        text(&self.session, "id").into()
    }
    fn profile_form(&mut self, id: Option<&str>) {
        let existing = id
            .and_then(|id| rows(&self.data["profiles"]).iter().find(|p| p["id"] == id))
            .cloned();
        self.profile=existing.unwrap_or_else(||json!({"label":"","baseUrl":"https://api.openai.com/v1","protocol":"openai-chat","model":""}));
        self.profile["apiKey"] = json!("");
        self.sheet = Sheet::Settings;
    }
    fn act(&mut self, action: Action, cx: &mut Context<Self>) {
        match &action {
            Action::Open(s) => {
                self.confirm = None;
                self.sheet = *s;
                if *s == Sheet::Settings {
                    let id = self.data["activeProfileId"].as_str().map(str::to_owned);
                    self.profile_form(id.as_deref())
                }
                cx.notify();
                return;
            }
            Action::Fill(v) => {
                self.drafts.insert(self.current(), v.clone());
                self.sheet = Sheet::Chat;
                cx.notify();
                return;
            }
            Action::AskDelete(k) => {
                self.confirm = Some(k.clone());
                cx.notify();
                return;
            }
            Action::ToggleReport(id) => {
                if !self.reports.remove(id) {
                    self.reports.insert(id.clone());
                }
                cx.notify();
                return;
            }
            Action::ComposePlaylist => {
                let scene = text(&self.playlist, "scene").trim();
                let style = text(&self.playlist, "style").trim();
                let count = text(&self.playlist, "count")
                    .parse::<u32>()
                    .ok()
                    .filter(|n| (1..=100).contains(n));
                if scene.is_empty() {
                    self.error = Some("写下一个场景或心情".into());
                } else if let Some(n) = count {
                    let prefix = if style.is_empty() {
                        String::new()
                    } else {
                        format!("，偏好风格：{style}")
                    };
                    let prompt = format!(
                        "请从我的本地曲库挑选 {n} 首适合「{scene}」的音乐{prefix}。兼顾曲目衔接，简要说明策展思路；实际曲目不足时说明数量，展示预览后让我确认创建歌单，不自动播放。"
                    );
                    self.drafts.insert(self.current(), prompt);
                    self.sheet = Sheet::Chat;
                    self.error = None;
                } else {
                    self.error = Some("曲目数量请填写 1–100 的整数".into());
                }
                cx.notify();
                return;
            }
            Action::Analyze(prompt) => {
                self.drafts.insert(self.current(), prompt.clone());
                self.sheet = Sheet::Chat;
                if rows(&self.data["profiles"]).is_empty() {
                    self.profile_form(None);
                    self.error = Some("接入 AI 后即可继续分析，报告与草稿已保留".into());
                }
                cx.notify();
                return;
            }
            Action::CancelDelete => {
                self.confirm = None;
                cx.notify();
                return;
            }
            Action::EditProfile(id) => {
                self.profile_form(Some(id));
                cx.notify();
                return;
            }
            Action::Protocol(p) => {
                self.profile["protocol"] = json!(p);
                cx.notify();
                return;
            }
            _ => {}
        }
        if self.busy {
            return;
        }
        let current = self.current();
        let draft = self
            .drafts
            .get(&current)
            .map(|s| s.trim().to_owned())
            .unwrap_or_default();
        if matches!(action, Action::Send) {
            if draft.is_empty() || active(&self.run) {
                return;
            }
            if rows(&self.data["profiles"]).is_empty() {
                self.profile_form(None);
                self.error = Some("先接入一个 AI 服务，草稿会保留".into());
                cx.notify();
                return;
            }
        }
        self.error = None;
        self.poll.take();
        self.busy = true;
        let rt = self.rt.clone();
        let profile = self.profile.clone();
        let run_id = text(&self.run, "id").to_owned();
        let update = action.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            let mut session_id = current;
            let mut delete_id = None;
            let mut result = Value::Null;
            match &action {
                Action::New => {
                    let v = call(&rt, json!({"type":"session.new"})).await?;
                    session_id = text(&v["session"], "id").into();
                }
                Action::Load(id) => session_id = id.clone(),
                Action::Delete(id) => {
                    call(&rt, json!({"type":"session.delete","id":id})).await?;
                    delete_id = Some(id.clone());
                    if session_id == *id {
                        session_id.clear();
                    }
                }
                Action::Workflow(_) | Action::Send | Action::Role(_) => {
                    if session_id.is_empty() {
                        let v = call(&rt, json!({"type":"session.new"})).await?;
                        session_id = text(&v["session"], "id").into();
                    }
                    let req = match &action {
                        Action::Workflow(kind) => {
                            json!({"type":"workflow.start","kind":kind,"sessionId":session_id})
                        }
                        Action::Role(id) => {
                            json!({"type":"session.prompt.set","sessionId":session_id,"presetId":id})
                        }
                        _ => json!({"type":"chat.send","sessionId":session_id,"text":draft}),
                    };
                    result = call(&rt, req).await?;
                }
                Action::Stop => {
                    call(
                        &rt,
                        json!({"type":"chat.cancel","sessionId":session_id,"runId":run_id}),
                    )
                    .await?;
                }
                Action::Confirm(id, yes) => {
                    call(&rt,json!({"type":"chat.confirm","cardId":id,"approved":yes,"sessionId":session_id})).await?;
                }
                Action::SaveProfile => {
                    call(&rt, json!({"type":"profile.save","profile":profile})).await?;
                }
                Action::SelectProfile(id) => {
                    call(&rt, json!({"type":"profile.activate","id":id})).await?;
                }
                _ => {}
            }
            let data = call(&rt, json!({"type":"state"})).await?;
            if session_id.is_empty() {
                if let Some(row) = rows(&data["sessions"]).first() {
                    session_id = text(row, "id").to_owned()
                }
            }
            if !session_id.is_empty() {
                result = call(&rt, json!({"type":"session.load","id":session_id})).await?;
            }
            Ok::<_, String>((data, result, delete_id))
        });
        self.job = Some(cx.spawn(async move |entity, cx| {
            let outcome = job.await.map_err(|e| e.to_string()).and_then(|x| x);
            let _ = entity.update(cx, |s, cx| {
                s.busy = false;
                match outcome {
                    Ok((data, res, deleted)) => {
                        let old = s.current();
                        s.data = data;
                        s.session = res["session"].clone();
                        s.run = res["run"].clone();
                        s.confirm = None;
                        if let Some(id) = deleted {
                            s.drafts.remove(&id);
                        }
                        if matches!(update, Action::Send) {
                            s.drafts.remove(&old);
                        }
                        match update {
                            Action::History | Action::Delete(_) => s.sheet = Sheet::History,
                            Action::Refresh => {}
                            Action::SaveProfile | Action::SelectProfile(_) => {
                                s.profile = Value::Null;
                                s.sheet = Sheet::Chat;
                            }
                            _ => s.sheet = Sheet::Chat,
                        }
                    }
                    Err(e) => s.error = Some(e),
                }
                if active(&s.run) && s.error.is_none() {
                    s.poll = Some(cx.spawn(async move |entity, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(180))
                            .await;
                        let _ = entity.update(cx, |s, cx| s.act(Action::Refresh, cx));
                    }));
                }
                cx.notify()
            });
        }));
        cx.notify();
    }
}
#[cfg(feature = "visual-tests")]
impl Panel {
    pub(super) fn observed(&self) -> Value {
        let report = rows(&self.session["messages"])
            .iter()
            .find_map(|m| m.get("report"));
        json!({"ready":self.data["ready"],"sessions":rows(&self.data["sessions"]).len(),"id":self.current(),"busy":self.busy,"active":active(&self.run),"error":self.error,"runError":self.run["error"],"sheet":match self.sheet{Sheet::Chat=>"chat",Sheet::History=>"history",_=>"other"},"scanned":report.and_then(|r|r["result"]["scanned"].as_u64())})
    }
}
