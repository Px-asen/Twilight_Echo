//! HiFi lyric source controls and the per-recording editor share one draft. The
//! active source is a resolver result, never inferred from a preference or label.
mod arranger;
mod view;
use arranger::{Arranger, Voice};
use gpui::{Context, prelude::*};
use serde_json::Value;
use std::{path::Path, sync::Arc};
use twilight_core::twilight_media::lyrics::{
    self, LyricLayerSourceSelection as Sel, LyricSourcePreference as Source,
    LyricTrackOverride as Entry, ManagedLyricsProjection as Raw,
};
use twilight_core::{
    LyricsSessionController, OnlineLyricCandidate, ResolvedTrackLyricsSession, TwilightRuntime,
};
#[derive(Clone, Debug)]
pub enum Signal {
    Reload,
    Desktop,
    Style,
    Settings,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Quick(usize),
    Layer(usize),
    Source,
    VoiceRole,
    Speakers,
}
#[derive(Clone, Debug)]
enum Cmd {
    Voice(Voice),
    Select(Field, Sel),
    Prefer(Source),
    Show(usize),
    Expand,
    Global(String),
    Offset(String),
    Text(usize, String),
    Save,
    Discard,
    Restore,
    Import,
    Export,
    Search,
    Pick(usize),
    Convert,
    Blank,
    Signal(Signal),
}
const LAYERS: [&str; 3] = ["原文", "翻译", "音译"];
fn selection(e: &Entry, i: usize) -> Sel {
    [
        e.original_selection,
        e.translation_selection,
        e.romanization_selection,
    ][i]
        .unwrap_or(if e.source == Source::Manual {
            Sel::Manual
        } else {
            Sel::Automatic
        })
}
fn assign(e: &mut Entry, i: usize, s: Sel) {
    match i {
        0 => e.original_selection = Some(s),
        1 => e.translation_selection = Some(s),
        _ => e.romanization_selection = Some(s),
    }
}
fn quick_selection(e: &Entry, i: usize) -> Sel {
    [
        e.original_selection,
        e.translation_selection,
        e.romanization_selection,
    ][i]
        .unwrap_or(match e.source {
            Source::Auto => Sel::Automatic,
            Source::Local => Sel::Local,
            Source::Amll => Sel::Amll,
            Source::Provider => Sel::Provider,
            Source::Manual => Sel::Manual,
        })
}
fn text_slot(e: &mut Entry, i: usize) -> &mut Option<String> {
    match i {
        0 => &mut e.original,
        1 => &mut e.translation,
        _ => &mut e.romanization,
    }
}
fn source(s: Sel) -> Source {
    match s {
        Sel::Automatic => Source::Auto,
        Sel::Local => Source::Local,
        Sel::Provider => Source::Provider,
        Sel::Amll => Source::Amll,
        Sel::Manual => Source::Manual,
    }
}
fn is_ttml(s: Option<&str>) -> bool {
    s.is_some_and(|s| {
        let b = s.trim_start().as_bytes();
        b.get(..3).is_some_and(|p| p.eq_ignore_ascii_case(b"<tt"))
            && b.get(3)
                .is_some_and(|c| c.is_ascii_whitespace() || *c == b'>')
    })
}
#[derive(Default)]
struct Draft {
    owner: String,
    title: String,
    expected: Option<Entry>,
    seed: Entry,
    value: Entry,
}
impl Draft {
    fn from_track(id: &str, title: &str, saved: &Option<Entry>, raw: &Raw) -> Self {
        let mut e = saved.clone().unwrap_or_default();
        for (i, r) in [&raw.original, &raw.translation, &raw.romanization]
            .into_iter()
            .enumerate()
        {
            let sel = selection(&e, i);
            assign(&mut e, i, sel);
            let slot = text_slot(&mut e, i);
            if slot.is_none() {
                slot.clone_from(r);
            }
        }
        Self {
            owner: id.into(),
            title: title.into(),
            expected: saved.clone(),
            seed: e.clone(),
            value: e,
        }
    }
    fn dirty(&self) -> bool {
        self.seed != self.value
    }
    fn saved(&self) -> Entry {
        let mut e = self.value.clone();
        e.source = if (0..3).all(|i| selection(&e, i) == Sel::Manual) {
            Source::Manual
        } else if e.source == Source::Manual {
            Source::Auto
        } else {
            e.source
        };
        for i in 0..3 {
            let slot = text_slot(&mut e, i);
            *slot = slot
                .take()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
        }
        e
    }
}
enum Write {
    Track(Option<Entry>, Box<Entry>),
    Global(i32),
    Layer(usize),
}
pub(super) struct Deck {
    pub(super) shell: Option<gpui::WeakEntity<twilight_shell::AppShellView>>,
    rt: Option<Arc<TwilightRuntime>>,
    signal: Arc<dyn Fn(Signal) + Send + Sync>,
    info: Value,
    raw: Raw,
    saved: Option<Entry>,
    visible: [bool; 3],
    offset: i32,
    pub(super) desktop: bool,
    loading: bool,
    busy: bool,
    expanded: bool,
    menu: Option<Field>,
    draft: Draft,
    notice: String,
    error: String,
    hits: Vec<OnlineLyricCandidate>,
    voice: Arranger,
}
impl Deck {
    pub(super) fn new(
        rt: Option<Arc<TwilightRuntime>>,
        signal: Arc<dyn Fn(Signal) + Send + Sync>,
    ) -> Self {
        Self {
            shell: None,
            rt,
            signal,
            info: Value::Null,
            raw: Default::default(),
            saved: None,
            visible: [true, true, false],
            offset: 0,
            desktop: false,
            loading: false,
            busy: false,
            expanded: false,
            menu: None,
            draft: Default::default(),
            notice: String::new(),
            error: String::new(),
            hits: vec![],
            voice: Default::default(),
        }
    }
    fn id(&self) -> &str {
        self.info["id"].as_str().unwrap_or("")
    }
    fn reseed(&mut self) {
        let old_owner = self.draft.owner.clone();
        self.draft = Draft::from_track(
            self.id(),
            self.info["title"].as_str().unwrap_or(""),
            &self.saved,
            &self.raw,
        );
        self.hits.clear();
        self.voice.reset(
            self.draft.value.original.as_deref().unwrap_or(""),
            old_owner != self.id(),
        );
    }
    pub(super) fn project(
        &mut self,
        info: Value,
        session: Option<&ResolvedTrackLyricsSession>,
        loading: bool,
        cx: &mut Context<Self>,
    ) {
        let changed = self.info["id"] != info["id"];
        if changed {
            self.menu = None;
            self.hits.clear();
            self.notice.clear();
            self.error.clear();
        }
        self.info = info;
        self.loading = loading;
        if changed || !loading {
            self.raw = session.map(|s| s.raw.clone()).unwrap_or_default();
        }
        if let Some(rt) = &self.rt {
            (self.saved, self.visible, self.offset) =
                rt.app().lyrics().track_preferences(self.id());
        }
        // Playback needs the resolved lines, but the closed editor does not need a
        // second draft and a parsed voice row for every line of a large TTML file.
        if !self.draft.dirty() {
            if self.expanded {
                self.reseed();
            } else if changed {
                self.draft = Draft::default();
                self.voice = Arranger::default();
            }
        }
        cx.notify();
    }
    pub(super) fn audit(&self) -> Value {
        serde_json::json!({"id":self.id(),"expanded":self.expanded,"busy":self.busy,"dirty":self.draft.dirty(),"mismatch":self.mismatch(),"menu":self.menu.map(|s|format!("{s:?}")),"visible":self.visible,"effective":[self.raw.original_source,self.raw.translation_source,self.raw.romanization_source],"selected":self.voice.selected,"draftFirst":self.draft.value.original.as_deref().and_then(|s|s.lines().next()).map(|s|s.chars().take(150).collect::<String>()),"notice":self.notice,"error":self.error})
    }
    fn mismatch(&self) -> bool {
        self.draft.dirty() && self.draft.owner != self.id()
    }
    fn commit(
        &mut self,
        write: Write,
        note: &'static str,
        accept_draft: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.rt.clone() else { return };
        let id = self.id().to_owned();
        let owner = id.clone();
        self.busy = true;
        let task = cx.background_executor().spawn(async move {
            let l = rt.app().lyrics();
            match write {
                Write::Track(expected, next) => l.edit_track_lyrics(&id, expected.as_ref(), *next),
                Write::Global(ms) => l.set_global_offset_ms(ms).map(|_| ()),
                Write::Layer(i) => l.toggle_display_layer(i).map(|_| ()),
            }
            .map_err(|e| e.to_string())
        });
        cx.spawn(async move |weak, cx| {
            let result = task.await;
            let _ = weak.update(cx, |d, cx| {
                d.busy = false;
                if d.id() == owner {
                    match result {
                        Ok(()) => {
                            if accept_draft {
                                d.draft.seed = d.draft.value.clone();
                            }
                            d.notice = note.into();
                            (d.signal)(Signal::Reload);
                        }
                        Err(e) => d.error = e,
                    }
                } else if result.is_ok() {
                    (d.signal)(Signal::Reload);
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn manual_original(&mut self, s: String, note: &str) {
        self.voice.reset(&s, false);
        self.draft.value.original = Some(s);
        assign(&mut self.draft.value, 0, Sel::Manual);
        self.draft.value.source = Source::Manual;
        self.notice = note.into();
    }
    fn cmd(&mut self, cmd: Cmd, cx: &mut Context<Self>) {
        self.menu = None;
        match cmd {
            Cmd::Expand => {
                self.expanded = !self.expanded;
                if !self.draft.dirty() {
                    if self.expanded {
                        self.reseed();
                    } else {
                        self.draft = Draft::default();
                        self.voice = Arranger::default();
                    }
                }
                cx.notify();
                return;
            }
            Cmd::Signal(s) => {
                (self.signal)(s);
                return;
            }
            Cmd::Discard => {
                if !self.busy {
                    self.reseed();
                    self.error.clear();
                    self.notice.clear();
                    cx.notify();
                }
                return;
            }
            _ => {}
        }
        if self.busy || self.id().is_empty() {
            return;
        }
        self.notice.clear();
        self.error.clear();
        match cmd {
            Cmd::Select(Field::Quick(i), s) => {
                let mut e = self.saved.clone().unwrap_or_default();
                let prev = [
                    quick_selection(&e, 0),
                    quick_selection(&e, 1),
                    quick_selection(&e, 2),
                ];
                e.source = Source::Auto;
                for (j, old) in prev.into_iter().enumerate() {
                    assign(&mut e, j, if i == j { s } else { old });
                }
                self.commit(Write::Track(self.saved.clone(), Box::new(e)), "", false, cx);
            }
            Cmd::Prefer(p) => {
                let mut e = self.saved.clone().unwrap_or_default();
                e.source = p;
                self.commit(Write::Track(self.saved.clone(), Box::new(e)), "", false, cx);
            }
            Cmd::Show(i) => self.commit(Write::Layer(i), "", false, cx),
            _ if self.mismatch() => {
                self.error = format!(
                    "未保存的草稿来自「{}」，当前曲目已切换。可撤销草稿，或切回原曲目后保存。",
                    self.draft.title
                )
            }
            Cmd::Voice(v) => self.voice_command(v),
            Cmd::Select(Field::Layer(i), s) => assign(&mut self.draft.value, i, s),
            Cmd::Select(Field::Source, s) => self.draft.value.source = source(s),
            Cmd::Global(v) => {
                if let Ok(ms) = v.trim().parse() {
                    self.commit(Write::Global(ms), "", false, cx)
                } else {
                    self.error = "请输入毫秒数".into()
                }
            }
            Cmd::Offset(v) => {
                if let Ok(ms) = v.trim().parse::<i32>() {
                    self.draft.value.offset_ms = ms.clamp(-120000, 120000)
                } else {
                    self.error = "请输入毫秒数".into()
                }
            }
            Cmd::Text(i, v) => {
                if i != 0 || !is_ttml(self.draft.value.original.as_deref()) {
                    if i == 0 {
                        self.voice.reset(&v, false);
                    }
                    *text_slot(&mut self.draft.value, i) = Some(v);
                    assign(&mut self.draft.value, i, Sel::Manual);
                }
            }
            Cmd::Save
                if self.draft.dirty()
                    && !(is_ttml(self.draft.value.original.as_deref())
                        && selection(&self.draft.value, 0) == Sel::Manual) =>
            {
                self.commit(
                    Write::Track(self.draft.expected.clone(), Box::new(self.draft.saved())),
                    "歌词组合已保存",
                    true,
                    cx,
                )
            }
            Cmd::Restore => {
                let mut e = Entry {
                    offset_ms: self.saved.as_ref().map_or(0, |e| e.offset_ms),
                    ..Default::default()
                };
                for i in 0..3 {
                    assign(&mut e, i, Sel::Automatic);
                }
                self.commit(
                    Write::Track(self.draft.expected.clone(), Box::new(e)),
                    "已恢复自动歌词",
                    true,
                    cx,
                );
            }
            Cmd::Convert => {
                let lines = self
                    .draft
                    .value
                    .original
                    .as_deref()
                    .and_then(|s| lyrics::parse_amll_playback_rows(s).ok())
                    .unwrap_or_default();
                let lrc = lines
                    .iter()
                    .filter_map(|l| {
                        let t = (l.time? * 100.).round().max(0.) as u64;
                        let text = l.text.trim();
                        (!text.is_empty()).then(|| {
                            format!("[{:02}:{:02}.{:02}]{text}", t / 6000, t / 100 % 60, t % 100)
                        })
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                if lrc.is_empty() {
                    self.error = "AMLL TTML 无法转换为可编辑 LRC".into()
                } else {
                    self.manual_original(lrc, "已转换为可编辑 LRC 草稿，声部布局将以合并文本导出");
                }
            }
            Cmd::Blank => self.manual_original(String::new(), "已新建空白手写 LRC 草稿"),
            Cmd::Pick(i) => {
                if let Some(hit) = self.hits.get(i) {
                    self.manual_original(
                        hit.text().into(),
                        &format!("已填入：{} - {}", hit.title, hit.artist),
                    );
                }
            }
            Cmd::Search => {
                let Some(rt) = self.rt.clone() else { return };
                let info = self.info.clone();
                let owner = self.id().to_owned();
                self.hits.clear();
                self.busy = true;
                let task =
                    gpui_tokio::Tokio::spawn(
                        cx,
                        async move { rt.search_online_lyrics(&info).await },
                    );
                cx.spawn(async move |weak, cx| {
                    let result = task.await.map_err(|e| e.to_string()).and_then(|v| v);
                    let _ = weak.update(cx, |d, cx| {
                        d.busy = false;
                        if d.id() == owner {
                            match result {
                                Ok(h) => {
                                    d.notice = if h.is_empty() {
                                        "未找到匹配歌词".into()
                                    } else {
                                        format!("找到 {} 条候选", h.len())
                                    };
                                    d.hits = h;
                                }
                                Err(e) => d.error = e,
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Cmd::Import | Cmd::Export => self.file(matches!(cmd, Cmd::Import), cx),
            _ => {}
        }
        cx.notify();
    }
    fn file(&mut self, import: bool, cx: &mut Context<Self>) {
        let id = self.id().to_string();
        let text = self.draft.value.original.clone().unwrap_or_default();
        if !import && is_ttml(Some(&text)) {
            return;
        }
        let open = import.then(|| {
            cx.prompt_for_paths(gpui::PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("导入 LRC".into()),
            })
        });
        let save = (!import).then(|| cx.prompt_for_new_path(Path::new("."), Some("lyrics.lrc")));
        self.busy = true;
        let bg = cx.background_executor().clone();
        cx.spawn(async move |weak, cx| {
            let res = async {
                let path = if let Some(p) = open {
                    p.await
                        .map_err(|e| e.to_string())?
                        .map_err(|e| e.to_string())?
                        .and_then(|p| p.into_iter().next())
                } else {
                    save.unwrap()
                        .await
                        .map_err(|e| e.to_string())?
                        .map_err(|e| e.to_string())?
                };
                let Some(path) = path else { return Ok(None) };
                bg.spawn(async move {
                    if import {
                        LyricsSessionController::read_lyrics_file(&path)
                            .map_err(|e| e.to_string())
                            .and_then(|s| {
                                lyrics::validate_imported_lyrics(&path, &s)
                                    .map(Some)
                                    .map_err(|e| e.to_string())
                            })
                    } else {
                        lyrics::write_lyrics_atomically(&path, &text)
                            .map(|s| Some(s.file_path.display().to_string()))
                            .map_err(|e| e.to_string())
                    }
                })
                .await
            }
            .await;
            let _ = weak.update(cx, |d, cx| {
                d.busy = false;
                if d.id() == id {
                    match res {
                        Ok(Some(v)) if import => d.manual_original(v, "已导入到原文草稿"),
                        Ok(Some(v)) => d.notice = format!("已导出：{v}"),
                        Ok(None) => {}
                        Err(e) => d.error = e,
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saving_one_layer_keeps_automatic_auxiliary_layers_and_offset() {
        let raw = Raw {
            original: Some("[00:01]resolved".into()),
            translation: Some("译".into()),
            ..Default::default()
        };
        let old = Entry {
            offset_ms: 250,
            ..Default::default()
        };
        let mut d = Draft::from_track("a", "A", &Some(old.clone()), &raw);
        assert!(!d.dirty());
        d.value.original = Some(" [00:01]edit ".into());
        d.value.source = Source::Manual;
        assign(&mut d.value, 0, Sel::Manual);
        assert!(d.dirty());
        let e = d.saved();
        assert_eq!(e.source, Source::Auto);
        assert_eq!(e.translation_selection, Some(Sel::Automatic));
        assert_eq!(e.offset_ms, 250);
        assert_eq!(e.original.as_deref(), Some("[00:01]edit"));
        assert_eq!(d.expected, Some(old));
    }
    #[test]
    fn arranger_undo_restores_selection_source_and_original_text() {
        let mut d = Deck::new(None, Arc::new(|_| {}));
        let s = "[00:01.00]<00:01.00>夜\n[00:03.00]灯";
        d.raw.original = Some(s.into());
        d.info = serde_json::json!({"id":"a","title":"A"});
        d.reseed();
        d.voice_command(Voice::Pick(0));
        d.voice_command(Voice::Group);
        assert!(d.draft.dirty());
        assert!(
            d.draft
                .value
                .original
                .as_ref()
                .unwrap()
                .contains("group=verse-")
        );
        d.info["id"] = "b".into();
        assert!(d.mismatch());
        d.info["id"] = "a".into();
        d.voice_command(Voice::Undo);
        assert!(!d.draft.dirty());
        assert_eq!(d.draft.value.original.as_deref(), Some(s));
    }
}
