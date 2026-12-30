//! Persistent first-party import session. Closing the modal drops only the form and its
//! short-lived credentials; a staged read remains available via "稍后继续".
mod detail;
pub(crate) mod view;
pub use detail::Detail;
use gpui::{Context, Task, prelude::*};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use twilight_core::{TwilightRuntime, external_import::ExternalImports};
#[derive(Clone, Debug)]
pub enum Signal {
    Close,
    Saved(String),
    Back,
    Refresh(String),
    Playing,
    Pick(Arc<twilight_core::twilight_db::manual_members::Members>, bool, usize),
    Changed,
}
pub(super) type SendSignal = Arc<dyn Fn(Signal) + Send + Sync>;
type Result<T> = std::result::Result<T, String>;
pub struct Importer {
    svc: Option<Arc<ExternalImports>>,
    signal: SendSignal,
    active: bool,
    epoch: u64,
    job: Option<Task<()>>,
    poll: Option<Task<()>>,
    identify: Option<Task<()>>,
    target: Value,
    target_id: Option<String>,
    stage: Value,
    mode_file: bool,
    url: String,
    name: String,
    platform: String,
    credential_origin: String,
    credentials: [String; 3],
    country: String,
    auth_open: bool,
    link_help: bool,
    columns_open: bool,
    mapping: Value,
    mapping_draft: bool,
    scroll:gpui::ScrollHandle,
    #[cfg(feature="visual-tests")] fixture_pick:Option<std::path::PathBuf>,
    playlist_index: usize,
    overwrite: bool,
    menu: String,
    busy: bool,
    error: String,
}
impl Importer {
    pub fn start_background(&self, cx: &mut Context<Self>) {
        if let Some(s) = &self.svc {
            gpui_tokio::Tokio::spawn(cx, ExternalImports::follow(Arc::downgrade(s))).detach();
        }
    }
    pub fn new(rt: Option<Arc<TwilightRuntime>>, signal: SendSignal) -> Self {
        Self {
            svc: rt.as_ref().map(ExternalImports::new),
            signal,
            active: false,
            epoch: 0,
            job: None,
            poll: None,
            identify: None,
            target: Value::Null,
            target_id: None,
            stage: Value::Null,
            mode_file: false,
            url: String::new(),
            name: String::new(),
            platform: String::new(),
            credential_origin: String::new(),
            credentials: Default::default(),
            country: "US".into(),
            auth_open: false,
            link_help: false,
            columns_open: false,
            mapping: json!({}),mapping_draft:false,scroll:Default::default(),
            #[cfg(feature="visual-tests")] fixture_pick:None,
            playlist_index: 0,
            overwrite: false,
            menu: String::new(),
            busy: false,
            error: String::new(),
        }
    }
    pub fn service(&self) -> Option<Arc<ExternalImports>> {
        self.svc.clone()
    }
    pub fn observed(&self) -> Value {
        json!({"open":self.active,"mode":if self.mode_file{"file"}else{"link"},"busy":self.busy,"hasError":!self.error.is_empty(),"previewCount":self.stage["preview"]["count"],"complete":self.stage["preview"]["complete"],"reading":self.stage["preview"]["reading"],"rows":self.stage["rows"].as_array().map(Vec::len),"columns":self.stage["preview"]["columnCount"],"lists":self.stage["preview"]["playlistCount"],"target":self.target_id,"overwrite":self.overwrite})
    }
    pub fn enter(&mut self, target: Option<String>, cx: &mut Context<Self>) {
        self.leave(cx);
        self.active = true;
        self.target_id = target.clone();
        self.mode_file = false;
        self.error.clear();
        self.url.clear();
        self.country = "US".into();
        self.platform.clear();
        let Some(svc) = self.svc.clone() else {
            self.error = "曲库服务尚未就绪".into();
            cx.notify();
            return;
        };
        self.run(
            cx,
            async move { svc.act("enter", json!({"target":target})).await },
            |s, out, cx| {
                s.target = out["target"].clone();
                s.url = s.target["source"]["url"].as_str().unwrap_or("").into();
                s.mode_file = s.target["source"]["kind"] == "file";
                s.detect(cx);
                s.receive(out["stage"].clone(), true);
                if s.url.is_empty() && let Some(url) = s.stage["preview"]["source"]["url"].as_str() {
                    s.url = url.to_owned();
                    s.detect(cx);
                }
                s.start_poll(cx);
            },
        );
    }
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.epoch += 1;
        self.active = false;
        self.job = None;
        self.poll = None;
        self.identify = None;
        self.busy = false;
        self.stage = Value::Null;
        self.target = Value::Null;
        self.target_id = None;
        self.credentials = Default::default();
        self.url.clear();
        self.name.clear();
        self.auth_open = false;
        self.link_help = false;
        self.columns_open = false;
        self.mapping = json!({});self.mapping_draft=false;self.scroll=Default::default();
        self.playlist_index = 0;
        self.overwrite = false;
        self.menu.clear();
        cx.notify();
    }
    #[cfg(feature="visual-tests")]
    pub(crate) fn choice_probe_state(&self)->Value{
        json!({"id":self.stage["preview"]["id"],"revision":self.stage["preview"]["revision"],"lease":self.stage["editLease"],"name":self.name,"mode":self.mode_file,
            "playlist":self.playlist_index,"mapping":self.mapping,"draft":self.mapping_draft,
            "configuration":self.stage["configuration"],"rows":self.stage["rows"],"busy":self.busy,
            "menu":self.menu,"columnsOpen":self.columns_open,"error":self.error,"active":self.active})
    }
    #[cfg(feature="visual-tests")]
    pub(crate) fn supply_probe_file(&mut self,path:std::path::PathBuf){self.fixture_pick=Some(path);}
    #[cfg(feature="visual-tests")]
    pub(crate) fn probe_scroll(&self)->gpui::ScrollHandle{self.scroll.clone()}
    #[cfg(feature="visual-tests")]
    pub(crate) fn probe_import_failure(&mut self, active: bool, cx: &mut Context<Self>) {
        self.url = if active { "https://music.163.com/playlist?id=77".into() } else { String::new() };
        self.stage = if active {
            json!({"preview":{"source":{"url":self.url},"page":2,"count":100,"total":205,
                "failedAt":chrono::Utc::now().timestamp_millis(),
                "error":"plugin circuit open: plugin com.twilightecho.provider.ncm playlist import circuit breaker open (82426ms remaining)\nfirst: network timeout\nlast: rate limited"}})
        } else { Value::Null };
        assert!(!self.can_read_link());
        if active {
            let at = self.stage["preview"]["failedAt"].as_i64().unwrap();
            self.stage["preview"]["failedAt"] = (at - 83_000).into();
            assert!(self.can_read_link());
            self.stage["preview"]["failedAt"] = at.into();
        }
        cx.notify();
    }
    fn close(&mut self, cx: &mut Context<Self>) {
        self.leave(cx);
        (self.signal)(Signal::Close);
    }
    fn run<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        work: impl Future<Output = Result<T>> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        self.busy = true;
        self.error.clear();
        let epoch = self.epoch;
        let job = gpui_tokio::Tokio::spawn(cx, work);
        self.job = Some(cx.spawn(async move |weak, cx| {
            let out = job.await.map_err(|e| e.to_string()).and_then(|v| v);
            let _ = weak.update(cx, |s, cx| {
                if !s.active || epoch != s.epoch {
                    return;
                }
                s.busy = false;
                match out {
                    Ok(v) => done(s, v, cx),
                    Err(e) => s.error = e,
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn receive(&mut self, v: Value, set_name: bool) {
        if set_name || v["preview"]["id"] != self.stage["preview"]["id"] {
            self.name = v["preview"]["name"].as_str().unwrap_or("").into();
        }
        if set_name || v["preview"]["id"] != self.stage["preview"]["id"] || !self.mapping_draft {
            self.mapping=v["configuration"]["columns"].as_object().cloned().unwrap_or_default().into();
            self.mapping_draft=false;
        }
        self.playlist_index=v["configuration"]["playlistIndex"].as_u64().unwrap_or(0) as usize;
        self.stage = v;
    }
    fn start_poll(&mut self, cx: &mut Context<Self>) {
        self.poll = None;
        let Some(id) = self.stage["preview"]["id"].as_str().map(str::to_owned) else {
            return;
        };
        let Some(svc) = self.svc.clone() else {
            return;
        };
        let epoch = self.epoch;
        self.poll = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(750))
                    .await;
                let (svc, id) = (svc.clone(), id.clone());
                let Some(since) = this
                    .read_with(cx, |s, _| s.stage["preview"]["revision"].as_u64())
                    .ok()
                else {
                    break;
                };
                let requested=id.clone();
                let io = cx.update(|cx| {
                    gpui_tokio::Tokio::spawn(cx, async move {
                        svc.act("status", json!({"id":requested,"since":since})).await
                    })
                });
                let out = io.await;
                if !this
                    .update(cx, |s, cx| {
                        if !s.active || s.epoch != epoch || s.stage["preview"]["id"].as_str()!=Some(id.as_str()) {
                            return false;
                        }
                        if !s.busy {
                            match out {
                                Ok(Ok(v)) if v["unchanged"] == true => {
                                    if s.stage["queued"] != v["queued"] {
                                        s.stage["queued"] = v["queued"].clone();
                                        cx.notify();
                                    }
                                    if s.stage["preview"]["error"].as_str().is_some_and(|e| e.contains("ms remaining)")) {
                                        cx.notify();
                                        if s.cooldown() == 0 { return false; }
                                    }
                                }
                                Ok(Ok(v)) if v.is_null() => {
                                    s.receive(v, true);
                                    cx.notify();
                                    return false;
                                }
                                Ok(Ok(v))
                                    if v["preview"]["revision"].as_u64() > s.stage["preview"]["revision"].as_u64() =>
                                {
                                    s.receive(v, false);
                                    cx.notify();
                                }
                                Ok(Err(e)) => {
                                    s.error = e;
                                    cx.notify();
                                    return false;
                                }
                                _ => {}
                            }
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
    fn detect(&mut self, cx: &mut Context<Self>) {
        self.identify = None;
        let old = std::mem::take(&mut self.platform);
        if !old.is_empty() {
            cx.notify();
        }
        let Some(svc) = self.svc.clone() else {
            return;
        };
        let link = share_link(&self.url);
        if link.trim().is_empty() {
            return;
        }
        self.identify = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            let work = cx.update(|cx| {
                gpui_tokio::Tokio::spawn(cx, async move {
                    svc.act("recognize", json!({"link":link})).await
                })
            });
            if let Ok(Ok(v)) = work.await {
                let _ = this.update(cx, |s, cx| {
                    let next = v.as_str().unwrap_or("");
                    if s.credential_origin != next {
                        s.credentials = Default::default();
                        s.auth_open = false;
                        s.credential_origin = next.into();
                    }
                    s.platform = next.into();
                    cx.notify();
                });
            }
        }));
    }
    // The link RPC returns a preview before the background reader finishes.
    // Keep busy separate so polling and cancellation can still run.
    fn source_locked(&self) -> bool {
        self.busy || self.stage["preview"]["reading"] == true
    }

    fn cooldown(&self) -> u64 {
        let preview = &self.stage["preview"];
        twilight_shell::user_notice::remaining(
            preview["error"].as_str().unwrap_or_default(),
            preview["failedAt"].as_i64().unwrap_or_default(),
            chrono::Utc::now().timestamp_millis(),
        )
    }

    fn can_read_link(&self) -> bool {
        !self.source_locked() && !self.url.trim().is_empty()
            && (self.cooldown() == 0 || self.stage["preview"]["source"]["url"] != share_link(&self.url))
    }

    fn can_cancel_read(&self) -> bool {
        !self.busy && self.stage["preview"]["reading"] == true
    }

    fn choose_file(&mut self, cx: &mut Context<Self>) {
        if self.source_locked() {
            return;
        }
        let Some(svc) = self.svc.clone() else {
            return;
        };
        #[cfg(feature="visual-tests")]
        if let Some(path)=self.fixture_pick.take(){self.accept_file(svc,path,cx);return}
        let picker = cx.prompt_for_filtered_paths(
            gpui::PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("打开".into()),
            },
            (
                "歌单文件",
                "*.m3u;*.m3u8;*.pls;*.xspf;*.wpl;*.asx;*.wax;*.kgl;*.xml;*.txt;*.csv;*.tsv",
            ),
        );
        self.busy = true;
        self.error.clear();
        let epoch = self.epoch;
        self.job = Some(cx.spawn(async move |this, cx| {
            let path = picker
                .await
                .map_err(|e| e.to_string())
                .and_then(|v| v.map_err(|e| e.to_string()))
                .map(|s| s.and_then(|p| p.into_iter().next()));
            let _ = this.update(cx, |s, cx| {
                if !s.active || s.epoch != epoch {
                    return;
                }
                s.busy = false;
                match path {
                    Ok(Some(p)) => s.accept_file(svc,p,cx),
                    Ok(None) => {}
                    Err(e) => s.error = e,
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn accept_file(&mut self,svc:Arc<ExternalImports>,p:std::path::PathBuf,cx:&mut Context<Self>){
        self.run(cx, async move { svc.selected_file(p).await }, |s, v, cx| {
                            s.reset_config();
                            s.receive(v, true);
                            s.start_poll(cx);
                        })
    }
    fn reset_config(&mut self) {
        self.mapping = json!({});
        self.menu.clear();
        self.playlist_index = 0;
        self.columns_open = false;
    }
    fn link(&mut self, cx: &mut Context<Self>) {
        let Some(svc) = self.svc.clone() else {
            return;
        };
        if !self.can_read_link() {
            return;
        }
        let [access, developer, user] = std::mem::take(&mut self.credentials);
        let link = share_link(&self.url);
        let origin = self.credential_origin.clone();
        let country = self.country.clone();
        self.run(
            cx,
            async move {
                let recognized = svc.act("recognize", json!({"link":link})).await?;
                let credentials = if recognized == origin && origin == "apple" {
                    json!({"developerToken":developer,"userToken":user,"country":country})
                } else if recognized == origin && matches!(origin.as_str(), "spotify" | "tidal") {
                    json!({"accessToken":access,"country":country})
                } else {
                    json!({})
                };
                svc.act("link", json!({"link":link,"credentials":credentials}))
                    .await
            },
            |s, v, cx| {
                s.reset_config();
                s.receive(v, true);
                s.start_poll(cx);
            },
        );
    }
    fn draft_action(&mut self, op: &'static str, extra: Value, cx: &mut Context<Self>) {
        if self.source_locked() && !(op == "cancel" && self.can_cancel_read()) {
            return;
        }
        let Some(svc) = self.svc.clone() else {
            return;
        };
        let p = &self.stage["preview"];
        if p.is_null() {
            return;
        }
        let mut arg = extra;
        arg["id"] = p["id"].clone();
        arg["revision"] = p["revision"].clone();
        arg["editLease"]=self.stage["editLease"].clone();
        self.run(
            cx,
            async move { svc.act(op, arg).await },
            move |s, v, cx| {
                s.receive(v, op == "configure");
                s.start_poll(cx);
            },
        );
    }
    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(svc) = self.svc.clone() else {
            return;
        };
        let p = self.stage["preview"].clone();
        let lease=self.stage["editLease"].clone();
        if self.source_locked() || p["complete"] != true {
            return;
        }
        let name = self.name.trim().to_owned();
        let target = self.target_id.as_ref().map(
            |id| json!({"id":id,"generation":self.target["generation"],"overwrite":self.overwrite}),
        );
        self.run(
            cx,
            async move {
                let mut rev = p["revision"].clone();
                if p["name"] != name {
                    let updated = svc
                        .act(
                            "configure",
                            json!({"id":p["id"],"revision":rev,"name":name,"editLease":lease}),
                        )
                        .await?;
                    rev = updated["preview"]["revision"].clone();
                }
                svc.act("save", json!({"id":p["id"],"revision":rev,"target":target,"editLease":lease}))
                    .await
            },
            |s, v, cx| {
                if let Some(id) = v["id"].as_str() {
                    s.leave(cx);
                    (s.signal)(Signal::Saved(id.into()));
                }
            },
        );
    }
}

fn share_link(input:&str)->String{
    let text=input.trim();
    if let Some((platform,id))=text.split_once([':', '：']) {
        let id=id.trim();
        if !id.is_empty() && id.len()<=20 && id.bytes().all(|v|v.is_ascii_digit()){
            match platform.trim().to_ascii_lowercase().as_str(){
                "qq"|"qq音乐"=>return format!("https://y.qq.com/n/ryqq/playlist/{id}"),
                "网易云"|"网易云音乐"|"ncm"=>return format!("https://music.163.com/playlist?id={id}"),
                _=>{}
            }
        }
    }
    let Some(start)=text.find("https://").or_else(||text.find("http://")) else{return text.to_owned()};
    text[start..].split(|c:char|c.is_whitespace()||"，。；！？）】》」”<>".contains(c)).next().unwrap_or_default()
        .trim_end_matches(['.',',',')',']','"']).to_owned()
}

#[test]
fn shared_playlist_text(){
    assert_eq!(share_link("分享《夏天》https://y.qq.com/n/ryqq/playlist/123。来自手机"),share_link("QQ：123"));
    assert_eq!(share_link("ncm:123"),"https://music.163.com/playlist?id=123");
    assert_eq!(share_link("123"),"123");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_stays_locked_between_start_and_the_last_poll() {
        let mut importer = Importer::new(None, Arc::new(|_| {}));
        importer.url = "https://example.org/list".into();
        assert!(importer.can_read_link());
        importer.busy = true;
        assert!(!importer.can_read_link());

        importer.busy = false;
        for count in [0, 100, 600] {
            importer.receive(
                json!({"preview":{"id":"list","reading":true,"count":count}}),
                false,
            );
            assert!(!importer.can_read_link());
            assert!(importer.source_locked());
            assert!(importer.can_cancel_read());
        }
        importer.busy = true;
        assert!(!importer.can_cancel_read());
        importer.busy = false;
        for complete in [false, true] {
            importer.receive(
                json!({"preview":{"reading":false,"complete":complete}}),
                false,
            );
            assert!(importer.can_read_link());
            assert!(!importer.can_cancel_read());
        }
        importer.url = " ".into();
        assert!(!importer.can_read_link());
    }
}
