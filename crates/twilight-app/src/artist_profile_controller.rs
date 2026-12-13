//! The identity-aware biography, portrait and editor on a local artist collection page.
mod sections;
mod view;
mod editors;
use editors::{Draft, Editor, Editors, Kind, Mode};
use gpui::{Context, prelude::*};
pub use sections::Tab;
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};
use twilight_core::{
    TwilightRuntime,
    hub::artist_profile::{
        ArtistProfileChange as Change, ArtistProfileDocument as Doc, ArtistProfileQuery as Query,
        ArtistProfileReceipt as Receipt,
    },
    twilight_db::personal_artwork::{Bitmap, FILE_TYPE_ERROR, MAX_BYTES},
};
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtistContext {
    pub id: String,
    pub name: String,
    pub album_count: usize,
    pub track_count: usize,
    pub language: String,
}
#[derive(Debug, Clone)]
pub enum Signal {
    Back,
    Identity(Option<String>),
    Play { shuffle: bool },
    Overview,
    Albums,
    Songs,
    Participation,
    RefreshIdentity,
    OpenAlbum(String),
}
pub struct Profile {
    rt: Option<Arc<TwilightRuntime>>,
    signal: Arc<dyn Fn(Signal) + Send + Sync>,
    artist: Option<ArtistContext>,
    query: Option<Query>,
    doc: Option<Doc>,
    manual_photo: Option<gpui::ImageSource>,
    generation: u64,
    read_id: u64,
    job_id: u64,
    manager: bool,
    expanded: bool,
    choices: bool,
    credit_open: bool,
    participation: Option<(String, gpui::Entity<twilight_pages::local_pages::people_search::Panel>)>,
    host_scroll: gpui::ScrollHandle,
    /// The local pages hosting the profile: whether they draw Echo, and what is playing.
    pages: Option<gpui::WeakEntity<twilight_pages::local_pages::LocalPagesView>>,
    editors: Editors,
    pref_draft: Option<(
        Receipt,
        twilight_core::twilight_db::personal::PreferenceState,
    )>,
    busy: bool,
    saving: bool,
    updating: bool,
    task_view: Value,
    sections: sections::Sections,
    error: String,
    notice: String,
    preference_error: String,
    preference_notice: String,
}
impl Profile {
    pub fn new(
        rt: Option<Arc<TwilightRuntime>>,
        signal: Arc<dyn Fn(Signal) + Send + Sync>,
    ) -> Self {
        Self {
            rt,
            signal,
            artist: None,
            query: None,
            doc: None,
            manual_photo: None,
            generation: 0,
            read_id: 0,
            job_id: 0,
            manager: false,
            expanded: false,
            choices: false,
            credit_open: false,
            participation: None,
            host_scroll: gpui::ScrollHandle::new(),
            pages: None,
            editors: Editors::default(),
            pref_draft: None,
            busy: false,
            saving: false,
            updating: false,
            task_view: Value::Null,
            sections: Default::default(),
            error: String::new(),
            notice: String::new(),
            preference_error: String::new(),
            preference_notice: String::new(),
        }
    }
    pub fn enter(&mut self, a: ArtistContext, cx: &mut Context<Self>) {
        if self
            .artist
            .as_ref()
            .is_some_and(|v| v.id == a.id && v.name == a.name && v.language == a.language)
        {
            if self.artist.as_ref() != Some(&a) {
                self.artist = Some(a);
                cx.notify()
            }
            return;
        }
        self.leave(cx);
        self.query = Some(Query {
            collection: a.id.clone(),
            name: a.name.clone(),
            language: a.language.clone(),
            subject: None,
            offset: 0,
        });
        self.artist = Some(a);
        self.sections = Default::default();
        self.load(false, cx);
        self.shelf(0, cx);
        self.watch_profile(cx);
    }
    fn watch_profile(&self, cx: &mut Context<Self>) {
        let Some(rt) = self.rt.clone() else { return };
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let mut previous = None;
            loop {
                let alive = this
                    .update(cx, |s, _| s.generation == generation && s.artist.is_some())
                    .unwrap_or(false);
                if !alive {
                    break;
                }
                let worker = rt.clone();
                let job = cx.update(|cx| {
                    gpui_tokio::Tokio::spawn(cx, async move {
                        worker
                            .artist_profile_version()
                            .await
                            .map_err(|e| e.to_string())
                    })
                });
                let version = job.await.map_err(|e| e.to_string()).and_then(|v| v);
                if previous.as_ref().is_some_and(|last| last != &version) {
                    let _ = this.update(cx, |s, cx| {
                        if s.generation == generation && !s.writing() {
                            if let Err(e) = &version {
                                s.doc = None;
                                s.error = e.clone();
                                cx.notify();
                            } else {
                                s.load(false, cx);
                                let off = s.sections.page["offset"].as_u64().unwrap_or(0) as usize;
                                s.shelf(off, cx);
                                (s.signal)(Signal::RefreshIdentity);
                            }
                        }
                    });
                }
                previous = Some(version);
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(2))
                    .await;
            }
        })
        .detach()
    }
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        if self.artist.is_none() {
            return;
        }
        self.generation += 1;
        self.read_id += 1;
        self.job_id += 1;
        self.editors.reset();
        self.pref_draft = None;
        self.artist = None;
        self.manual_photo = None;
        self.doc = None;
        self.query = None;
        self.sections = Default::default();
        self.task_view = Value::Null;
        self.manager = false;
        self.expanded = false;
        self.choices = false;
        self.credit_open = false;
        self.participation = None;
        self.busy = false;
        self.saving = false;
        self.updating = false;
        self.notice.clear();
        self.error.clear();
        self.preference_error.clear();
        self.preference_notice.clear();
        cx.notify()
    }
    pub fn back(&mut self, cx: &mut Context<Self>) -> bool {
        if self.artist.is_none() {
            return false;
        }
        let editing = self.editors.last.filter(|kind| self.editors.get(*kind).draft.is_some())
            .or_else(|| self.editors.introduction.draft.is_some().then_some(Kind::Introduction))
            .or_else(|| self.editors.personal.draft.is_some().then_some(Kind::Personal));
        if let Some(kind) = editing {
            self.cancel(kind, cx);
            return true;
        }
        if self.manager {
            self.manager = false;
            cx.notify();
            return true;
        }
        false
    }
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.artist.is_some() && !self.writing() {
            self.load(false, cx)
        }
    }
    pub fn artwork_changed(&self, cx: &mut Context<Self>) {
        if self.artist.is_some() {
            cx.notify()
        }
    }
    pub fn select_subject(&mut self, id: String, cx: &mut Context<Self>) {
        if self.writing() {
            return;
        }
        if let Some(q) = self.query.as_mut() {
            if q.subject.as_deref() == Some(&id) { return; }
            self.pref_draft = None;
            self.preference_error.clear();
            self.preference_notice.clear();
            q.subject = Some(id);
            self.job_id += 1;
            self.updating = false;
            self.editors.reset();
            self.choices = false;
            self.notice.clear();
            self.task_view = Value::Null;
            self.load(true, cx)
        }
    }
    pub fn active(&self) -> bool {
        self.artist.is_some()
    }
    fn writing(&self) -> bool {
        self.saving || self.editors.saving()
    }
    pub fn attach_host_scroll(&mut self, scroll: gpui::ScrollHandle, cx: &mut Context<Self>) {
        self.host_scroll = scroll.clone();
        if let Some((_, panel)) = &self.participation {
            panel.update(cx, |p, _| p.attach_host_scroll(scroll));
        }
    }
    pub fn attach_pages(&mut self, pages: gpui::WeakEntity<twilight_pages::local_pages::LocalPagesView>) {
        self.pages = Some(pages);
    }
    fn ensure_participation(&mut self, cx: &mut Context<Self>) {
        let id = self.doc.as_ref().and_then(|doc| doc.data["participationId"].as_str()).map(str::to_owned);
        if self.participation.as_ref().is_some_and(|(current, _)| Some(current) != id.as_ref()) {
            self.participation = None;
        }
        if self.sections.tab != Tab::Participation || self.participation.is_some() { return; }
        let (Some(id), Some(rt), Some(artist)) = (id, self.rt.clone(), &self.artist) else { return };
        let scope = json!(["artist-page", artist.name, artist.language, self.generation]).to_string();
        let reference = json!({"provider":"musicbrainz","kind":"artist","idType":"mbid","value":id});
        let scroll = self.host_scroll.clone();
        let panel = cx.new(|cx| {
            let mut p = twilight_pages::local_pages::people_search::Panel::for_reference_in_scope(rt, reference, scope, cx);
            p.attach_host_scroll(scroll);
            p
        });
        self.participation = Some((id, panel));
    }
    pub fn observed(&self) -> Value {
        let mode = |editor: &Editor| editor.draft.as_ref().map(|d| format!("{:?}", d.mode));
        let receipt = self.doc.as_ref().and_then(Doc::receipt);
        let review = |editor: &Editor| editor.draft.as_ref().is_some_and(|d| d.needs_review(receipt.as_ref()));
        json!({
            "collection":self.artist.as_ref().map(|a|&a.id),"name":self.artist.as_ref().map(|a|&a.name),
            "subject":self.doc.as_ref().map(|d|&d.data["subject"]),"shared":self.doc.as_ref().map(|d|&d.data["shared"]),
            "revision":self.doc.as_ref().map(|d|&d.data["revision"]),"portrait":self.doc.as_ref().map(|d|&d.data["photo"]["origin"]),
            "introOrigin":self.doc.as_ref().map(|d|&d.data["introduction"]["origin"]),"manager":self.manager,"expanded":self.expanded,
            "tab":self.sections.tab.index(),"albums":self.sections.page,
            "editing":self.editors.last.and_then(|k|mode(self.editors.get(k))),
            "introductionEditing":mode(&self.editors.introduction),"personalEditing":mode(&self.editors.personal),
            "introductionNeedsReview":review(&self.editors.introduction),"personalNeedsReview":review(&self.editors.personal),
            "introductionLength":self.editors.introduction.draft.as_ref().map(|d|d.value.encode_utf16().count()),
            "personalReading":self.editors.personal.reading,
            "busy":self.busy||self.writing()||self.editors.personal.reading,"error":self.error,"notice":self.notice
        })
    }
    fn load(&mut self, clear: bool, cx: &mut Context<Self>) {
        let (Some(rt), Some(q)) = (self.rt.clone(), self.query.clone()) else {
            return;
        };
        self.read_id += 1;
        let n = self.read_id;
        if clear {
            self.doc = None;
            self.expanded = false
        }
        self.busy = true;
        self.error.clear();
        let job = gpui_tokio::Tokio::spawn(cx, async move { rt.read_artist_profile(&q).await });
        cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |s, cx| {
                if n != s.read_id {
                    return;
                }
                s.busy = false;
                match res {
                    Ok(Ok(v)) => s.install(v, cx),
                    Ok(Err(e)) => {
                        s.error = e.to_string();
                        s.doc = None
                    }
                    Err(e) => {
                        s.error = e.to_string();
                        s.doc = None
                    }
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    fn install(&mut self, doc: Doc, cx: &mut Context<Self>) {
        if let (Some(current), Some(incoming)) = (self.doc.as_ref().and_then(Doc::receipt), doc.receipt())
            && current.entity_id == incoming.entity_id && current.target_id == incoming.target_id
            && current.revision > incoming.revision
        {
            return;
        }
        let expiry = doc.data["expiresAt"].as_i64();
        if self
            .doc
            .as_ref()
            .and_then(Doc::receipt)
            .map(|r| r.entity_id)
            != doc.receipt().map(|r| r.entity_id)
        {
            self.expanded = false;
            self.credit_open = false;
        }
        self.manual_photo = doc
            .photo
            .as_ref()
            .filter(|u| u.starts_with("data:"))
            .map(|u| twilight_ui::resolve_image_source(u));
        self.doc = Some(doc);
        self.error.clear();
        if let Some(t) = expiry {
            let n = self.read_id;
            let ms = t
                .saturating_sub(chrono::Utc::now().timestamp_millis())
                .max(1) as u64;
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(ms))
                    .await;
                let _ = this.update(cx, |s, cx| {
                    if n == s.read_id {
                        s.load(true, cx)
                    }
                });
            })
            .detach();
        }
        if self.manager {
            self.tasks(false, cx)
        }
    }
    fn toggle_manager(&mut self, cx: &mut Context<Self>) {
        self.manager = !self.manager;
        if self.manager {
            self.tasks(false, cx)
        }
        cx.notify()
    }
    fn tasks(&mut self, update: bool, cx: &mut Context<Self>) {
        let (Some(rt), Some(doc), Some(q)) = (self.rt.clone(), &self.doc, &self.query) else {
            return;
        };
        let Some(receipt) = doc.receipt() else { return };
        if receipt.target_id.is_none() {
            self.task_view = Value::Null;
            return;
        }
        if self.updating {
            return;
        }
        self.job_id += 1;
        let j = self.job_id;
        let query = q.clone();
        let lang = q.language.clone();
        self.updating = update;
        let task = gpui_tokio::Tokio::spawn(cx, async move {
            if update {
                rt.update_artist_profile_metadata(&query, &receipt).await
            } else {
                rt.requested_metadata_view(&receipt.entity_id, &lang).await
            }
        });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |s, cx| {
                if s.job_id != j {
                    return;
                }
                s.updating = false;
                s.task_view = match res {
                    Ok(Ok(v)) => v,
                    Ok(Err(e)) => json!({"error":e.to_string()}),
                    Err(e) => json!({"error":e.to_string()}),
                };
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    fn choose(&mut self, reset: bool, cx: &mut Context<Self>) {
        let expected = if reset {
            None
        } else {
            self.doc.as_ref().and_then(Doc::receipt)
        };
        if !reset && expected.is_none() {
            return;
        }
        self.choose_receipt(expected, cx)
    }
    pub fn saved_subject(&self) -> Option<&str> {
        self.doc.as_ref()?.data["savedChoice"]["entityId"].as_str()
    }
    pub fn current_subject(&self) -> Option<&str> {
        self.doc.as_ref()?.data["subject"].as_str()
    }
    pub fn shared_profile(&self) -> bool {
        self.doc.as_ref().is_some_and(|doc| doc.data["shared"] == true)
    }
    pub fn choose_receipt(&mut self, expected: Option<Receipt>, cx: &mut Context<Self>) {
        if self.writing() {
            return;
        }
        let (Some(rt), Some(q)) = (self.rt.clone(), self.query.clone()) else {
            return;
        };
        let reset = expected.is_none();
        self.saving = true;
        self.read_id += 1;
        let n = self.read_id;
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            rt.remember_artist_profile(&q, expected.as_ref()).await
        });
        cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |s, cx| {
                if n != s.read_id {
                    return;
                }
                s.saving = false;
                match res {
                    Ok(Ok(doc)) => {
                        if let Some(q) = &mut s.query {
                            q.subject = None
                        }
                        s.notice = if reset {
                            "已恢复自动选择"
                        } else {
                            "已用于艺术家资料"
                        }
                        .into();
                        s.install(doc, cx);
                        (s.signal)(Signal::RefreshIdentity);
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
    fn begin(&mut self, mode: Mode, cx: &mut Context<Self>) {
        let Some(doc) = &self.doc else { return };
        if self.saving || self.busy || doc.data["editor"].is_null() {
            return;
        }
        let kind = mode.kind();
        if !self.editors.get_mut(kind).begin(mode, doc) { return; }
        self.editors.last = Some(kind);
        self.editors.focus = Some(match mode {
            Mode::Text => "bio-input",
            Mode::HideText | Mode::ResetText => "confirm",
            Mode::Picture => "pick-image",
            Mode::Source => "source",
            _ => "personal-confirm",
        }.into());
        cx.notify()
    }
    fn cancel(&mut self, kind: Kind, cx: &mut Context<Self>) {
        if !self.editors.get_mut(kind).cancel() { return; }
        match kind {
            Kind::Introduction => self.editors.language_open = false,
            Kind::Personal => self.editors.source_open = false,
        }
        self.editors.focus = Some(if kind == Kind::Introduction { "text" } else { "pick-image" }.into());
        cx.notify()
    }
    fn accept(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let receipt = self.doc.as_ref().and_then(Doc::receipt);
        self.editors.get_mut(kind).accept(receipt);
        cx.notify()
    }
    fn save(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let editor = self.editors.get(kind);
        if self.saving || self.busy || editor.saving || editor.reading { return; }
        let (Some(rt), Some(q), Some(d)) = (self.rt.clone(), self.query.clone(), &editor.draft)
        else {
            return;
        };
        let e = d.receipt.clone();
        if d.needs_review(self.doc.as_ref().and_then(Doc::receipt).as_ref()) {
            return;
        }
        let Some(change) = d.change() else { return };
        let mode = d.mode;
        let token = editor.generation;
        let generation = self.generation;
        let editor = self.editors.get_mut(kind);
        editor.saving = true;
        editor.notice.clear();
        if let Some(draft) = &mut editor.draft { draft.error.clear(); }
        self.read_id += 1;
        let job =
            gpui_tokio::Tokio::spawn(
                cx,
                async move { rt.write_artist_profile(&q, &e, change).await },
            );
        cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |s, cx| {
                if s.generation != generation || s.editors.get(kind).generation != token {
                    return;
                }
                match res {
                    Ok(Ok(v)) => {
                        s.editors.get_mut(kind).saved(mode);
                        s.editors.focus = Some(if kind == Kind::Introduction { "text" } else { "pick-image" }.into());
                        s.install(v, cx)
                    }
                    err => {
                        let error = match err {
                            Ok(Err(e)) => e.to_string(), Err(e) => e.to_string(), _ => unreachable!(),
                        };
                        s.editors.get_mut(kind).failed(error);
                        s.load(false, cx)
                    }
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    fn pick(&mut self, cx: &mut Context<Self>) {
        if self.editors.personal.reading || self.editors.personal.saving || self.saving {
            return;
        }
        let new_draft = self.editors.personal.draft.as_ref().is_none_or(|d| d.mode != Mode::Picture);
        if new_draft {
            self.begin(Mode::Picture, cx)
        }
        if self.editors.personal.draft.as_ref().is_none_or(|d| d.mode != Mode::Picture) {
            return;
        }
        let picker = cx.prompt_for_filtered_paths(
            gpui::PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("选择资料图片".into()),
            },
            (
                "静态图片 (PNG、JPEG、WebP)",
                "*.png;*.jpg;*.jpeg;*.jfif;*.jpe;*.webp",
            ),
        );
        self.editors.personal.reading = true;
        let n = self.editors.personal.generation;
        let generation = self.generation;
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            let p = picker
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())?;
            let Some(path) = p.and_then(|mut p| p.pop()) else {
                return Ok(None);
            };
            tokio::task::spawn_blocking(move || read_image(&path))
                .await
                .map_err(|e| e.to_string())?
                .map(Some)
        });
        cx.spawn(async move |this, cx| {
            let r = job.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = this.update(cx, |s, cx| {
                s.finish_picture(r, new_draft, generation, n, cx);
            });
        })
        .detach();
        cx.notify()
    }
    fn finish_picture(&mut self, result: Result<Option<Bitmap>, String>, new_draft: bool,
        generation: u64, token: u64, cx: &mut Context<Self>) {
        if self.generation != generation || self.editors.personal.generation != token { return; }
        self.editors.personal.reading = false;
        if let Some(draft) = &mut self.editors.personal.draft {
            match result {
                Ok(Some(bitmap)) => {
                    draft.preview = Some(twilight_ui::resolve_image_source(bitmap.data_url()));
                    draft.image = Some(bitmap); draft.error.clear();
                }
                Ok(None) if new_draft => self.editors.personal.reset(),
                Ok(None) => {}, Err(error) => draft.error = error,
            }
        }
        self.editors.focus = Some("pick-image".into()); cx.notify();
    }
    /// Delivers a file-selection receipt inside the hidden fixture process. The
    /// production decoder and generation fences run without opening a picker.
    #[cfg(feature = "visual-tests")]
    pub(crate) fn pick_for_probe(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        if self.editors.personal.reading || self.editors.personal.saving || self.saving { return; }
        let new_draft = self.editors.personal.draft.as_ref().is_none_or(|d| d.mode != Mode::Picture);
        if new_draft { self.begin(Mode::Picture, cx); }
        if self.editors.personal.draft.as_ref().is_none_or(|d| d.mode != Mode::Picture) { return; }
        self.editors.personal.reading = true;
        let (generation, token) = (self.generation, self.editors.personal.generation);
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            tokio::task::spawn_blocking(move || read_image(&path)).await.map_err(|e| e.to_string()).and_then(|v| v).map(Some)
        });
        cx.spawn(async move |this, cx| {
            let result = job.await.map_err(|e| e.to_string()).and_then(|v| v);
            let _ = this.update(cx, |s, cx| s.finish_picture(result, new_draft, generation, token, cx));
        }).detach();
        cx.notify();
    }
}
fn read_image(path: &Path) -> Result<Bitmap, String> {
    use std::io::Read;
    let mime = match path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" | "jfif" | "jpe" => "image/jpeg",
        "webp" => "image/webp",
        _ => return Err(FILE_TYPE_ERROR.into()),
    };
    let mut b = Vec::new();
    std::fs::File::open(path)
        .map_err(|_| "无法读取图片")?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut b)
        .map_err(|_| "无法读取图片")?;
    Bitmap::decode(&b, mime).map_err(str::to_owned)
}
