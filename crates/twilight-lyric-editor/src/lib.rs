//! Playing-page lyric appearance drawer.
//!
//! One draft owns the live page and the stage preview; the settings store
//! receives the debounced appearance and the (independently named) preset
//! collection together. The drawer is four chapters (方案 / 文字 / 版面 /
//! 动效) under an always-visible lyric stage whose lines double as the layer
//! picker: click a line and its layer opens in 文字.
mod profile;
use gpui::prelude::*;
use gpui::{
    AnyElement, App, BoxShadow, ClickEvent, Context, ElementId, Entity, FocusHandle, FontWeight,
    Hsla, ImageSource, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ObjectFit, Render, Role, ScrollHandle, Task, Toggled, WeakEntity, Window, canvas, div, img,
    linear_color_stop, linear_gradient, point, px, relative, rgb, uniform_list,
};
use profile::*;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    f32::consts::PI,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use twilight_core::TwilightRuntime;
use twilight_pages::local_pages::echo_kit::{
    HEI, Hover, Mo, arc_pts, back, circle_pts, clear_of_corners, cubic_io, dot, figure,
    fill_polys, glide, glyph, hei, hover, mix, posed, rise, stroke_line, track_hover,
};
use twilight_pages::playing_music::{
    self as pm, LyricWordItem, LyricsAlign as Align, LyricsAppearanceSettings as Appearance,
    LyricsBackgroundStyle as Bg, LyricsColorMode as Ink, LyricsFocusLineCount as Focus,
    LyricsFontFamily as Font, LyricsHighlightEffect as Mark, LyricsStyleTarget as Target,
    LyricsTextStyle, PlayingMusicView,
};
use twilight_ui::{ActiveThemeState, BohrInput, BohrPalette};

#[derive(Clone, Debug)]
pub enum Signal {
    Close,
    RefreshLyrics,
}
#[derive(Clone)]
enum Cmd {
    Close,
    Chapter(Chapter),
    /// A stage line was clicked: edit that layer in 文字.
    Pick(Target),
    Target(Target),
    Apply(String),
    Delete(String),
    Naming(bool),
    SavePreset,
    Name(String),
    ResetAll,
    ResetLayer,
    FontMenu,
    SearchFont(String),
    Font(Font, String),
    CustomName(String),
    SyncFont,
    SyncSize,
    Italic(bool),
    Align(Align),
    Ink(Ink),
    Surface(Bg),
    Highlight(Mark),
    Color(Color),
    SetColor(Color, String),
    Focus(Focus),
    Karaoke,
    Hide,
    Roman,
}
#[derive(Clone, Copy, PartialEq)]
enum Status {
    Idle,
    Pending,
    Saved,
    Error,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Chapter {
    Presets,
    Text,
    Layout,
    Motion,
}
const CHAPTERS: [(Chapter, &str, &str); 4] = [
    (Chapter::Presets, "presets", "方案"),
    (Chapter::Text, "text", "文字"),
    (Chapter::Layout, "layout", "版面"),
    (Chapter::Motion, "motion", "动效"),
];
thread_local! {
    /// Reopening the drawer returns to the chapter it was closed on.
    static LAST_CHAPTER: Cell<Chapter> = const { Cell::new(Chapter::Presets) };
}

const STAGE_H: f32 = 236.;
const PAD: f32 = 28.;
const SYL: f64 = 0.38;
const LEAD_IN: f64 = 0.5;
const HOLD: f64 = 1.8;
const SUNG: &str = "旋律穿过夜色";
const VERSE: [(Target, &str); 6] = [
    (Target::Normal, "晚风吹过旧街口"),
    (Target::Active, SUNG),
    (Target::Harmony, "（穿过夜色）"),
    (Target::Translation, "The melody crosses the night"),
    (Target::Romanization, "xuán lǜ chuān guò yè sè"),
    (Target::Normal, "把未说的话留给风"),
];
const SHORT: [&str; 5] = ["普通", "当前", "附属", "翻译", "罗马音"];
const FONTS: &[(Font, &str, Option<&str>)] = &[
    (Font::Inherit, "跟随界面", None),
    (Font::System, "系统默认", Some("Segoe UI")),
    (Font::Inter, "Inter / Roboto", Some("Inter")),
    (Font::Lxgw, "霞鹜文楷", Some("LXGW WenKai")),
    (Font::Sarasa, "更纱黑体", Some("Sarasa Gothic SC")),
    (Font::Comic, "Comic Sans", Some("Comic Sans MS")),
];
const TEXT_SWATCHES: [&str; 6] = [
    "#ffffff", "#fff4d6", "#ffd6e0", "#cfe8ff", "#d9f99d", "#c4b5fd",
];
const SURFACE_SWATCHES: [&str; 6] = [
    "#0f172a", "#000000", "#1e1b4b", "#3b0764", "#052e16", "#7f1d1d",
];
const GLOW_SWATCHES: [&str; 6] = [
    "#ffffff", "#fff8df", "#fde68a", "#f9a8d4", "#93c5fd", "#86efac",
];

/// Records the first-run hint as seen without touching the rest of the
/// preset collection.
pub fn mark_intro_seen(rt: &TwilightRuntime) {
    let _ = rt.app().update_settings(|s| {
        let mut value = s
            .lyrics_presets
            .take()
            .filter(|v| v.is_object())
            .unwrap_or_else(|| serde_json::json!({}));
        value["introSeen"] = serde_json::Value::Bool(true);
        s.lyrics_presets = Some(value);
    });
}

pub struct Editor {
    page: Entity<PlayingMusicView>,
    runtime: Option<Arc<TwilightRuntime>>,
    signal: Arc<dyn Fn(Signal) + Send + Sync>,
    draft: Appearance,
    profiles: Profiles,
    profiles_dirty: bool,
    target: Target,
    name: String,
    font_query: String,
    font_open: bool,
    fonts: Rc<Vec<String>>,
    fonts_loaded: bool,
    status: Status,
    error: String,
    timer: Option<Task<()>>,
    dirty: bool,
    color_pending: bool,
    roman: bool,
    focus: FocusHandle,
    close_focus: FocusHandle,
    name_focus: FocusHandle,
    font_focus: FocusHandle,
    previous: Option<FocusHandle>,
    first: bool,
    scroll: ScrollHandle,
    chapter: Chapter,
    chapter_from: Chapter,
    chapter_at: Instant,
    target_at: Instant,
    naming: bool,
    naming_at: Instant,
    want_name_focus: bool,
    want_font_focus: bool,
    font_at: Instant,
    confirm_reset: Option<Instant>,
    confirm_task: Option<Task<()>>,
    drag: Option<Number>,
    /// Slider tracks and the font trigger, as painted last frame.
    tracks: Rc<RefCell<HashMap<&'static str, gpui::Bounds<gpui::Pixels>>>>,
    /// Stage lines 0..6 and the column (index 6): window y and height.
    verse: Rc<RefCell<[(f32, f32); 7]>>,
    opened: Instant,
    closing: Option<Instant>,
    close_task: Option<Task<()>>,
    saved_at: Option<Instant>,
    wash: (Hsla, ImageSource),
    words: Arc<[LyricWordItem]>,
}

impl Editor {
    pub fn new(
        page: Entity<PlayingMusicView>,
        runtime: Option<Arc<TwilightRuntime>>,
        signal: Arc<dyn Fn(Signal) + Send + Sync>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut profiles = runtime
            .as_ref()
            .map(|r| Profiles::read(r.app().settings().snapshot().lyrics_presets.as_ref()))
            .unwrap_or_default();
        if !profiles.intro_seen {
            if let Some(r) = &runtime {
                mark_intro_seen(r);
            }
            profiles.intro_seen = true;
        }
        let draft = page.read(cx).model.appearance.clone();
        let (target, name) = page
            .read(cx)
            .stage
            .lyric_editor_resume
            .clone()
            .unwrap_or((Target::Normal, String::new()));
        let roman = runtime
            .as_ref()
            .map(|r| r.app().lyrics().display_preferences().1)
            .unwrap_or(page.read(cx).model.show_romanization);
        let accent = ActiveThemeState::global(cx).palette.primary;
        let now = Instant::now();
        let chapter = LAST_CHAPTER.with(Cell::get);
        let words: Arc<[LyricWordItem]> = SUNG
            .chars()
            .enumerate()
            .map(|(i, ch)| {
                let start = LEAD_IN + i as f64 * SYL;
                LyricWordItem {
                    text: ch.to_string(),
                    start_sec: start,
                    end_sec: start + SYL,
                }
            })
            .collect();
        Self {
            page,
            runtime,
            signal,
            draft,
            profiles,
            profiles_dirty: false,
            target,
            name,
            font_query: String::new(),
            font_open: false,
            fonts: Rc::new(vec![]),
            fonts_loaded: false,
            status: Status::Idle,
            error: String::new(),
            timer: None,
            dirty: false,
            color_pending: false,
            roman,
            focus: cx.focus_handle(),
            close_focus: cx.focus_handle(),
            name_focus: cx.focus_handle(),
            font_focus: cx.focus_handle(),
            previous: None,
            first: true,
            scroll: ScrollHandle::new(),
            chapter,
            chapter_from: chapter,
            // Chapter content waits for the panel to land.
            chapter_at: now + Duration::from_millis(240),
            target_at: now,
            naming: false,
            naming_at: now,
            want_name_focus: false,
            want_font_focus: false,
            font_at: now,
            confirm_reset: None,
            confirm_task: None,
            drag: None,
            tracks: Rc::default(),
            verse: Rc::new(RefCell::new([(0., 0.); 7])),
            opened: now,
            closing: None,
            close_task: None,
            saved_at: None,
            wash: (accent, stage_wash(accent)),
            words,
        }
    }

    /// Flush pending appearance and preset edits together. A failed write
    /// leaves the draft dirty so the host can keep the editor open for retry.
    pub fn save(&mut self) -> bool {
        if !self.dirty {
            return true;
        }
        let result = self
            .runtime
            .as_ref()
            .map(|rt| {
                let appearance = serde_json::to_value(&self.draft).map_err(|e| e.to_string())?;
                let profiles = self
                    .profiles_dirty
                    .then(|| serde_json::to_value(&self.profiles))
                    .transpose()
                    .map_err(|e| e.to_string())?;
                rt.app()
                    .update_settings(|s| {
                        s.lyrics_appearance = Some(appearance);
                        if let Some(p) = profiles {
                            s.lyrics_presets = Some(p);
                        }
                    })
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })
            .unwrap_or(Ok(()));
        match result {
            Ok(()) => {
                self.dirty = false;
                self.profiles_dirty = false;
                self.status = Status::Saved;
                self.saved_at = Some(Instant::now());
                true
            }
            Err(e) => {
                self.status = Status::Error;
                self.error = e;
                false
            }
        }
    }
    fn edit(&mut self, immediate: bool, cx: &mut Context<Self>) {
        self.draft.normalize();
        self.dirty = true;
        self.status = Status::Pending;
        self.error.clear();
        self.page.update(cx, |p, cx| {
            p.set_lyric_appearance(self.draft.clone());
            cx.notify()
        });
        self.timer.take();
        if immediate {
            self.save();
        } else {
            self.timer = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(180))
                    .await;
                let _ = this.update(cx, |e, cx| {
                    e.save();
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }
    fn font(&mut self, f: Font, name: Option<String>) {
        let prev = self.draft.styles.get(self.target).clone();
        let name = name.unwrap_or_else(|| prev.custom_font_family.clone());
        for t in pm::ALL_LYRICS_STYLE_TARGETS {
            let style = self.draft.styles.get_mut(*t);
            if *t == self.target
                || (self.target == Target::Normal
                    && style.font_family == prev.font_family
                    && (prev.font_family != Font::Custom
                        || style.custom_font_family == prev.custom_font_family))
            {
                style.font_family = f;
                style.custom_font_family = name.clone();
            }
        }
        if self.target == Target::Normal {
            self.draft.font_family = f;
        }
    }
    fn set_target(&mut self, t: Target) {
        if t != self.target {
            self.target = t;
            self.target_at = Instant::now();
        }
        self.font_open = false;
    }
    fn go(&mut self, c: Chapter, cx: &mut Context<Self>) {
        if c == self.chapter {
            return;
        }
        self.chapter_from = self.chapter;
        self.chapter = c;
        self.chapter_at = Instant::now();
        self.font_open = false;
        self.naming = false;
        self.scroll.set_offset(point(px(0.), px(0.)));
        LAST_CHAPTER.with(|l| l.set(c));
        cx.notify();
    }
    fn close(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.save() {
            cx.notify();
            return;
        }
        self.page.update(cx, |p, _| {
            p.stage.lyric_editor_resume = Some((self.target, self.name.clone()))
        });
        LAST_CHAPTER.with(|l| l.set(self.chapter));
        if let Some(f) = self.previous.take() {
            f.focus(w, cx)
        }
        if cx.reduce_motion() {
            (self.signal)(Signal::Close);
            cx.notify();
            return;
        }
        self.closing = Some(Instant::now());
        self.font_open = false;
        self.close_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(210))
                .await;
            let _ = this.update(cx, |e, _| (e.signal)(Signal::Close));
        }));
        cx.notify();
    }
    fn cmd(&mut self, c: Cmd, w: &mut Window, cx: &mut Context<Self>) {
        if self.closing.is_some() {
            return;
        }
        let target = self.target;
        match c {
            Cmd::Close => {
                self.close(w, cx);
                return;
            }
            Cmd::Chapter(ch) => {
                self.go(ch, cx);
                return;
            }
            Cmd::Pick(t) => {
                self.set_target(t);
                self.go(Chapter::Text, cx);
                cx.notify();
                return;
            }
            Cmd::Target(t) => {
                self.set_target(t);
                cx.notify();
                return;
            }
            Cmd::Naming(on) => {
                self.naming = on;
                self.naming_at = Instant::now();
                if on {
                    self.want_name_focus = true;
                    self.scroll.scroll_to_bottom();
                } else {
                    self.name.clear();
                }
                cx.notify();
                return;
            }
            Cmd::Name(s) => {
                self.name = s;
                cx.notify();
                return;
            }
            Cmd::SearchFont(q) => {
                self.font_query = q;
                cx.notify();
                return;
            }
            Cmd::FontMenu => {
                self.font_open = !self.font_open;
                if self.font_open {
                    self.font_at = Instant::now();
                    self.want_font_focus = true;
                    if !self.fonts_loaded {
                        let mut fonts = w.text_system().all_font_names();
                        fonts.sort_by_cached_key(|s| s.to_lowercase());
                        fonts.dedup();
                        self.fonts = Rc::new(fonts);
                        self.fonts_loaded = true;
                    }
                } else {
                    self.font_query.clear();
                }
                cx.notify();
                return;
            }
            Cmd::Apply(id) => {
                if let Some(a) = self.profiles.apply(&id) {
                    self.draft = a;
                    self.profiles_dirty = true;
                    self.edit(true, cx)
                }
                return;
            }
            Cmd::SavePreset => {
                if self.profiles.add(
                    format!("custom-{}", uuid::Uuid::new_v4()),
                    &self.name,
                    &self.draft,
                ) {
                    self.name.clear();
                    self.naming = false;
                    self.profiles_dirty = true;
                    self.edit(true, cx)
                }
                return;
            }
            Cmd::Delete(id) => {
                if self.profiles.delete(&id) {
                    self.profiles_dirty = true;
                    self.edit(true, cx)
                }
                return;
            }
            Cmd::ResetAll => {
                // Two-step: the first press arms for three seconds.
                if self
                    .confirm_reset
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(3))
                {
                    self.confirm_reset = None;
                    self.confirm_task = None;
                    self.draft = Appearance::default();
                    self.edit(true, cx);
                } else {
                    self.confirm_reset = Some(Instant::now());
                    self.confirm_task = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(Duration::from_secs(3)).await;
                        let _ = this.update(cx, |e, cx| {
                            e.confirm_reset = None;
                            cx.notify();
                        });
                    }));
                    cx.notify();
                }
                return;
            }
            Cmd::ResetLayer => {
                *self.draft.styles.get_mut(target) =
                    Appearance::default().styles.get(target).clone();
            }
            Cmd::SyncFont => {
                let s = self.draft.styles.get(target).clone();
                self.draft.font_family = s.font_family;
                for t in pm::ALL_LYRICS_STYLE_TARGETS {
                    let l = self.draft.styles.get_mut(*t);
                    l.font_family = s.font_family;
                    l.custom_font_family = s.custom_font_family.clone();
                }
            }
            Cmd::SyncSize => {
                let n = self.draft.styles.get(target).font_size;
                self.draft.font_size = n;
                for t in pm::ALL_LYRICS_STYLE_TARGETS {
                    self.draft.styles.get_mut(*t).font_size = n;
                }
            }
            Cmd::Font(f, name) => {
                self.font(f, (!name.is_empty()).then_some(name));
                self.font_open = false;
                self.font_query.clear();
            }
            Cmd::CustomName(n) => self.font(Font::Custom, Some(n)),
            Cmd::Italic(b) => self.draft.styles.get_mut(target).italic = b,
            Cmd::Align(a) => self.draft.styles.get_mut(target).align = a,
            Cmd::Ink(i) => self.draft.styles.get_mut(target).color_mode = i,
            Cmd::Surface(b) => self.draft.styles.get_mut(target).background_style = b,
            Cmd::Highlight(m) => self.draft.styles.get_mut(target).highlight_effect = m,
            Cmd::SetColor(field, v) => field.set(self.draft.styles.get_mut(target), v),
            Cmd::Focus(f) => self.draft.focus_line_count = f,
            Cmd::Karaoke => self.draft.karaoke_enabled = !self.draft.karaoke_enabled,
            Cmd::Hide => self.draft.hide_passed_lines = !self.draft.hide_passed_lines,
            Cmd::Roman => {
                let v = !self.roman;
                if let Some(r) = &self.runtime {
                    let d = r.app().lyrics().snapshot_management();
                    if let Err(e) =
                        r.app()
                            .lyrics()
                            .set_display_layers(d.show_original, d.show_translation, v)
                    {
                        self.error = e.to_string();
                        self.status = Status::Error;
                        cx.notify();
                        return;
                    }
                }
                self.roman = v;
                self.page.update(cx, |page, cx| {
                    page.model.show_romanization = v;
                    cx.notify();
                });
                (self.signal)(Signal::RefreshLyrics);
                cx.notify();
                return;
            }
            Cmd::Color(field) => {
                #[cfg(windows)]
                if !self.color_pending
                    && let Some(hwnd) = twilight_windows::common::extract_win32_hwnd(w)
                {
                    self.color_pending = true;
                    let raw = hwnd.0 as isize;
                    let seed = field.value(self.draft.styles.get(target)).to_string();
                    cx.spawn(async move |this, cx| {
                        let result =
                            cx.background_executor()
                                .spawn(async move {
                                    twilight_windows::common::choose_rgb_color(raw, &seed)
                                })
                                .await;
                        let _ = this.update(cx, |e, cx| {
                            e.color_pending = false;
                            match result {
                                Ok(Some(v)) => {
                                    field.set(e.draft.styles.get_mut(target), v);
                                    e.edit(false, cx)
                                }
                                Ok(None) => {}
                                Err(err) => {
                                    e.status = Status::Error;
                                    e.error = err;
                                }
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                }
                return;
            }
        }
        self.edit(false, cx);
    }
    fn set_number(&mut self, n: Number, v: f64, cx: &mut Context<Self>) {
        let before = n.get(&self.draft, self.target);
        n.set(&mut self.draft, self.target, v);
        if (n.get(&self.draft, self.target) - before).abs() > 1e-9 {
            self.edit(false, cx)
        }
    }
    fn slide(&mut self, n: Number, x: f32, cx: &mut Context<Self>) {
        let (key, _, min, max, _, _) = n.spec();
        let bounds = self.tracks.borrow().get(key).copied();
        let Some(b) = bounds else { return };
        let width = f32::from(b.size.width);
        let r = ((x - f32::from(b.origin.x) - 4.5) / (width - 12.).max(1.)).clamp(0., 1.);
        self.set_number(n, min + (max - min) * r as f64, cx);
    }
    fn press(&mut self, n: Number, x: f32, double: bool, cx: &mut Context<Self>) {
        if self.closing.is_some() {
            return;
        }
        if double {
            // Double-click restores the default for this one value.
            self.drag = None;
            let d = n.get(&Appearance::default(), self.target);
            self.set_number(n, d, cx);
        } else {
            self.drag = Some(n);
            self.slide(n, x, cx);
        }
        cx.notify();
    }
    fn end_drag(&mut self, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            cx.notify()
        }
    }
    fn slider_key(&mut self, n: Number, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let (_, _, min, max, step, _) = n.spec();
        let big = if ev.keystroke.modifiers.shift { 10. } else { 1. };
        let cur = n.get(&self.draft, self.target);
        let v = match ev.keystroke.key.as_str() {
            "left" | "down" => cur - step * big,
            "right" | "up" => cur + step * big,
            "home" => min,
            "end" => max,
            _ => return false,
        };
        self.set_number(n, v, cx);
        true
    }
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        match e.keystroke.key.as_str() {
            "escape" => {
                if self.font_open {
                    self.font_open = false;
                    self.font_query.clear();
                    cx.notify()
                } else if self.naming {
                    self.naming = false;
                    self.name.clear();
                    cx.notify()
                } else if self.confirm_reset.is_some() {
                    self.confirm_reset = None;
                    self.confirm_task = None;
                    cx.notify()
                } else {
                    self.cmd(Cmd::Close, w, cx)
                }
                cx.stop_propagation();
            }
            "tab" => {
                if e.keystroke.modifiers.shift {
                    w.focus_prev(cx)
                } else {
                    w.focus_next(cx)
                }
                if !self.focus.contains_focused(w, cx) {
                    self.focus.focus(w, cx)
                }
                cx.stop_propagation();
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------------------------

fn on(v: &WeakEntity<Editor>, cmd: Cmd) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let v = v.clone();
    move |_, w, cx| {
        let _ = v.update(cx, |e, cx| e.cmd(cmd.clone(), w, cx));
    }
}
fn ph(name: &str, size: f32, c: Hsla) -> AnyElement {
    twilight_ui::icons::contribution_icon(&format!("ph ph-{name}"), px(size), c)
}
/// Audit anchor: records the parent's painted bounds under `id`.
fn mark(id: impl Into<String>) -> impl IntoElement {
    let id = id.into();
    canvas(
        move |b, _, cx| twilight_ui::audit::record(id, vec![b], cx),
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}
fn sh(color: Hsla, x: f32, y: f32, blur: f32, spread: f32) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(x), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    }
}
fn ring(c: Hsla) -> Vec<BoxShadow> {
    vec![sh(c.alpha(0.38), 0., 0., 0., 3.)]
}
/// Selection halo: an accent ring separated from the element by a hairline of page colour.
fn halo(p: &BohrPalette, k: f32) -> Vec<BoxShadow> {
    if k < 0.01 {
        return vec![];
    }
    vec![
        sh(p.primary, 0., 0., 0., 4.5 * k),
        sh(p.app_bg, 0., 0., 0., 2.5 * k),
    ]
}
fn rgbh(v: u32) -> Hsla {
    rgb(v).into()
}
fn to_hex(c: Hsla) -> String {
    let c: gpui::Rgba = c.into();
    format!(
        "#{:02x}{:02x}{:02x}",
        (c.r.clamp(0., 1.) * 255.).round() as u8,
        (c.g.clamp(0., 1.) * 255.).round() as u8,
        (c.b.clamp(0., 1.) * 255.).round() as u8
    )
}
fn parse_hex(s: &str) -> Option<Hsla> {
    let s = s.trim().trim_start_matches('#');
    if !s.is_ascii() {
        return None;
    }
    let full: String = match s.len() {
        3 => s.chars().flat_map(|c| [c, c]).collect(),
        6 => s.to_string(),
        8 => s[..6].to_string(),
        _ => return None,
    };
    u32::from_str_radix(&full, 16).ok().map(rgbh)
}
fn hash(n: f32) -> f32 {
    ((n * 12.9898).sin() * 43758.547).fract().abs()
}
fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Vec<(f32, f32)> {
    let r = r.min(w / 2.).min(h / 2.).max(0.);
    if r < 0.5 {
        return vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
    }
    let mut p = arc_pts(x + r, y + r, r, PI, 1.5 * PI);
    p.extend(arc_pts(x + w - r, y + r, r, -0.5 * PI, 0.));
    p.extend(arc_pts(x + w - r, y + h - r, r, 0., 0.5 * PI));
    p.extend(arc_pts(x + r, y + h - r, r, 0.5 * PI, PI));
    p
}
fn capsule(x0: f32, x1: f32, y: f32, r: f32) -> Vec<(f32, f32)> {
    let x1 = x1.max(x0);
    let mut p = arc_pts(x1, y, r, -0.5 * PI, 0.5 * PI);
    p.extend(arc_pts(x0, y, r, 0.5 * PI, 1.5 * PI));
    p
}
fn idx(c: Chapter) -> usize {
    CHAPTERS.iter().position(|x| x.0 == c).unwrap_or(0)
}
fn line_of(t: Target) -> usize {
    match t {
        Target::Normal => 0,
        Target::Active => 1,
        Target::Harmony => 2,
        Target::Translation => 3,
        Target::Romanization => 4,
    }
}
fn layer_label(t: Target) -> &'static str {
    TARGETS.iter().find(|x| x.0 == t).map_or("", |x| x.2)
}
fn weight_name(w: u16) -> &'static str {
    match w {
        ..=300 => "细体",
        301..=400 => "常规",
        401..=500 => "中等",
        501..=600 => "半粗",
        601..=700 => "粗体",
        701..=800 => "特粗",
        _ => "黑体",
    }
}
fn tagline(id: &str) -> &'static str {
    match id {
        "default" => "均衡清晰，适合大多数歌曲",
        "apple-music" => "大字号与柔光，沉浸聚焦",
        "minimal" => "纤细留白，安静克制",
        "large-type" => "超大字号，远处也看得清",
        "focus" => "只留眼前几行，专心跟唱",
        _ => "我的方案",
    }
}
/// A layer style re-set for a 26px specimen glyph.
fn specimen(s: &LyricsTextStyle) -> LyricsTextStyle {
    let mut x = s.clone();
    x.font_size = 26.;
    x.line_height = 1.25;
    x.letter_spacing = 0.;
    x.align = Align::Center;
    x.background_style = Bg::None;
    x.highlight_effect = Mark::None;
    x
}
/// The stage backdrop: a deep wash lit by the accent from the top right and its
/// neighbouring hue from the bottom left.
fn stage_wash(accent: Hsla) -> ImageSource {
    let base0 = to_hex(mix(rgbh(0x070910), accent, 0.12));
    let base1 = to_hex(mix(rgbh(0x030407), accent, 0.04));
    let acc = to_hex(accent);
    let alt = to_hex(Hsla {
        h: (accent.h + 0.13).fract(),
        a: 1.,
        ..accent
    });
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="472" viewBox="0 0 400 236" preserveAspectRatio="none"><defs><linearGradient id="b" x1="0" y1="0" x2="1" y2="1"><stop stop-color="{base0}"/><stop offset="1" stop-color="{base1}"/></linearGradient><radialGradient id="g1" gradientUnits="userSpaceOnUse" cx="330" cy="18" r="210"><stop stop-color="{acc}" stop-opacity=".46"/><stop offset="1" stop-color="{acc}" stop-opacity="0"/></radialGradient><radialGradient id="g2" gradientUnits="userSpaceOnUse" cx="30" cy="236" r="190"><stop stop-color="{alt}" stop-opacity=".30"/><stop offset="1" stop-color="{alt}" stop-opacity="0"/></radialGradient><radialGradient id="v" cx=".5" cy=".5" r=".75"><stop offset=".55" stop-color="#000" stop-opacity="0"/><stop offset="1" stop-color="#000" stop-opacity=".45"/></radialGradient></defs><rect width="400" height="236" fill="url(#b)"/><rect width="400" height="236" fill="url(#g1)"/><rect width="400" height="236" fill="url(#g2)"/><rect width="400" height="236" fill="url(#v)"/></svg>"##
    );
    ImageSource::Image(Arc::new(gpui::Image::from_bytes(
        gpui::ImageFormat::Svg,
        svg.into_bytes(),
    )))
}

struct Seg {
    id: String,
    label: &'static str,
    aria: String,
    icon: Option<&'static str>,
    cmd: Cmd,
}

struct Ui<'a> {
    e: &'a Editor,
    p: BohrPalette,
    v: WeakEntity<Editor>,
    mo: Mo,
    inner: f32,
    ttml: bool,
}

impl Ui<'_> {
    fn hv(&self, key: impl Into<ElementId>, w: &mut Window, cx: &mut App) -> (Entity<Hover>, f32) {
        hover(key, &self.mo, w, cx)
    }
    fn gl(&self, key: impl Into<ElementId>, target: f32, dur: f32, w: &mut Window, cx: &mut App) -> f32 {
        glide(key, target, dur, &self.mo, w, cx)
    }

    // ---- header ---------------------------------------------------------------------------

    fn header(&self, w: &mut Window, cx: &mut App) -> gpui::Div {
        let e = self.e;
        let p = &self.p;
        let beat = self.mo.beat(Some(self.mo.enter));
        let colors = [p.primary, p.fg, p.fg, p.primary];
        let mut cluster = div()
            .flex_none()
            .w(px(34.))
            .h(px(34.))
            .flex()
            .flex_wrap()
            .gap(px(4.));
        for (i, c) in colors.into_iter().enumerate() {
            let s = back(beat.lin(0.1 + 0.06 * i as f32, 0.5));
            cluster = cluster.child(posed(glyph(i, c, 15.), s, 0., 0.));
        }
        let recent = e
            .saved_at
            .is_some_and(|t| t.elapsed().as_secs_f32() < 2.4);
        let pulse = 0.45 + 0.55 * (0.5 + 0.5 * (self.mo.clock * 6.).sin());
        let (dot_c, text, tc): (Option<Hsla>, String, Hsla) = match e.status {
            Status::Pending => (
                Some(p.primary.alpha(pulse)),
                "正在保存…".into(),
                p.fg_muted,
            ),
            Status::Saved if recent => (Some(p.success), "已保存".into(), p.fg_muted),
            Status::Error => (
                Some(p.danger),
                if e.error.is_empty() {
                    "保存失败".into()
                } else {
                    format!("保存失败：{}", e.error)
                },
                p.danger,
            ),
            _ => (None, "改动即时生效，并自动保存".into(), p.fg_muted),
        };
        let status = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .children(dot_c.map(|c| div().flex_none().size(px(6.)).rounded_full().bg(c)))
            .child(hei(12.5, FontWeight::NORMAL).text_color(tc).truncate().child(text));
        let (hs, hk) = self.hv("lyr-close-h", w, cx);
        let pr = p.primary;
        let close = div()
            .id("lyric-close")
            .role(Role::Button)
            .aria_label("关闭歌词个性化")
            .track_focus(&e.close_focus)
            .tab_stop(true)
            .cursor_pointer()
            .relative()
            .flex_none()
            .size(px(36.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(mix(p.hover_bg.alpha(0.), p.hover_bg, hk))
            .focus_visible(move |s| s.shadow(ring(pr)))
            .on_hover(track_hover(&hs))
            .on_click(on(&self.v, Cmd::Close))
            .child(mark("lyric-close"))
            .child(ph("x", 17., mix(p.fg_muted, p.fg, hk)));
        div()
            .flex_none()
            .w_full()
            .px(px(PAD))
            .pt(px(24.))
            .pb(px(18.))
            .flex()
            .items_center()
            .gap(px(14.))
            .child(cluster)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        hei(22., FontWeight::BOLD)
                            .text_color(p.fg)
                            .child("歌词个性化"),
                    )
                    .child(status),
            )
            .child(close)
    }

    // ---- stage ----------------------------------------------------------------------------

    fn stage(&self, w: &mut Window, cx: &mut App) -> gpui::Div {
        let e = self.e;
        let p = &self.p;
        let a = &e.draft;
        let styles = a.styles.for_format(self.ttml);
        let clock = self.mo.clock;
        let text = e.chapter == Chapter::Text;
        let focus = if text { line_of(e.target) } else { 1 };
        let verse = *e.verse.borrow();
        let rows: [(f32, f32); 6] = if verse[6].1 > 0. {
            std::array::from_fn(|i| (verse[i].0 - verse[6].0, verse[i].1))
        } else {
            let mut est = [(0., 0.); 6];
            let mut y = 0.;
            for (i, (t, _)) in VERSE.iter().enumerate() {
                if i == 3 {
                    y += a.translation_spacing as f32;
                }
                let s = styles.get(*t);
                let h = (s.font_size * s.line_height) as f32 + 8.;
                est[i] = (y, h);
                y += h;
            }
            est
        };
        let (fy, fh) = rows[focus];
        let col_top = self.gl("lyr-stage-col", STAGE_H / 2. - (fy + fh / 2.), 0.6, w, cx);
        let period = LEAD_IN + SUNG.chars().count() as f64 * SYL + HOLD;
        let t_song = if self.mo.on {
            (clock as f64) % period
        } else {
            1e3
        };
        let dip = if self.mo.on {
            let edge = t_song.min(period - t_song) as f32;
            0.6 + 0.4 * (edge / 0.22).clamp(0., 1.)
        } else {
            1.
        };
        let hide_k = self.gl(
            "lyr-stage-hide",
            if a.hide_passed_lines { 0.22 } else { 1. },
            0.5,
            w,
            cx,
        );
        let roman_k = self.gl("lyr-stage-roman", if e.roman { 1. } else { 0.32 }, 0.4, w, cx);
        let inactive = a.inactive_opacity as f32 / 100.;
        let one = a.focus_line_count == Focus::One;
        let column = e.verse.clone();
        let mut col = div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(col_top))
            .px(px(12.))
            .flex()
            .flex_col()
            .child(
                canvas(
                    move |b, _, _| {
                        column.borrow_mut()[6] = (f32::from(b.origin.y), f32::from(b.size.height))
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            );
        for (i, (t, line)) in VERSE.iter().enumerate() {
            let t = *t;
            let style = styles.get(t);
            let label = if t == Target::Active {
                pm::lyric_singing_label(
                    "lyr-stage-sing".into(),
                    line,
                    e.words.clone(),
                    style,
                    a,
                    t_song,
                )
            } else {
                pm::lyric_styled_label(format!("lyr-stage-l{i}"), line, style, Hsla::white(), false)
            };
            let (ry, rh) = rows[i];
            let dist = ((ry + rh / 2.) - (fy + fh / 2.)).abs();
            let mut op = 1. - 0.8 * ((dist - 56.) / 64.).clamp(0., 1.);
            if t == Target::Normal {
                op *= inactive * 0.72 * if one { 0.45 } else { 1. };
            }
            if i == 0 {
                op *= hide_k;
            }
            if t == Target::Romanization {
                op *= roman_k;
            }
            if t == Target::Active {
                op *= dip;
            }
            let (hs, hk) = self.hv(format!("lyr-stageh-{i}"), w, cx);
            let measure = e.verse.clone();
            col = col.child(
                div()
                    .id(format!("lyric-stage-{i}"))
                    .role(Role::Button)
                    .aria_label(format!("调整{}", layer_label(t)))
                    .cursor_pointer()
                    .relative()
                    .w_full()
                    .py(px(4.))
                    .px(px(8.))
                    .rounded(px(10.))
                    .when(i == 3, |d| d.mt(px(a.translation_spacing as f32)))
                    .bg(Hsla::white().alpha(0.07 * hk))
                    .on_hover(track_hover(&hs))
                    .on_click(on(&self.v, Cmd::Pick(t)))
                    .child(
                        canvas(
                            move |b, _, cx| {
                                measure.borrow_mut()[i] =
                                    (f32::from(b.origin.y), f32::from(b.size.height));
                                twilight_ui::audit::record(format!("lyric-stage-{i}"), vec![b], cx)
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .child(div().opacity(op.clamp(0., 1.)).child(label)),
            );
        }
        let band_k = self.gl("lyr-band-k", if text { 1. } else { 0. }, 0.3, w, cx);
        let band_h = self.gl("lyr-band-h", fh, 0.5, w, cx);
        let accent = p.primary;
        let dots = mix(accent, Hsla::white(), 0.15).alpha(0.5);
        let halftone = canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                let o = (f32::from(b.origin.x), f32::from(b.origin.y));
                let (bw, bh) = (f32::from(b.size.width), f32::from(b.size.height));
                let (step, reach) = (9.5f32, 190f32);
                let row = step * 0.866;
                let mut polys = Vec::with_capacity(420);
                let mut j = 0;
                let mut y = bh;
                while y > bh - reach {
                    let mut x = bw - if j % 2 == 1 { step / 2. } else { 0. };
                    while x > bw - reach {
                        let d = ((bw - x).powi(2) + (bh - y).powi(2)).sqrt();
                        if d < reach {
                            let fall = 1. - d / reach;
                            let r = 2.9
                                * fall.powf(1.4)
                                * (0.72 + 0.28 * (clock * 1.3 - d * 0.045).sin());
                            if r > 0.35 && clear_of_corners(x, y, r, bw, bh, 24.) {
                                polys.push(circle_pts(x, y, r, 10));
                            }
                        }
                        x -= step;
                    }
                    y -= row;
                    j += 1;
                }
                fill_polys(w, o, &polys, dots);
            },
        )
        .absolute()
        .inset_0();
        let pulse = 0.55 + 0.45 * (0.5 + 0.5 * (clock * 3.2).sin());
        let tip = if text {
            format!("正在调整 · {}", layer_label(e.target))
        } else {
            "点按歌词，直接调整那一层".into()
        };
        let black = gpui::black();
        div()
            .flex_none()
            .relative()
            .mx(px(20.))
            .h(px(STAGE_H))
            .rounded(px(24.))
            .overflow_hidden()
            .bg(rgbh(0x05070c))
            .child(
                img(e.wash.1.clone())
                    .absolute()
                    .inset_0()
                    .size_full()
                    .rounded(px(24.))
                    .object_fit(ObjectFit::Fill),
            )
            .child(halftone)
            .child(
                div()
                    .absolute()
                    .left(px(10.))
                    .right(px(10.))
                    .top(px((STAGE_H - band_h) / 2.))
                    .h(px(band_h))
                    .rounded(px(12.))
                    .bg(Hsla::white().alpha(0.06))
                    .opacity(band_k)
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top(px(10.))
                            .bottom(px(10.))
                            .w(px(3.))
                            .rounded_full()
                            .bg(accent),
                    ),
            )
            .child(col)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(48.))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(black.alpha(0.5), 0.),
                        linear_color_stop(black.alpha(0.), 1.),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .h(px(36.))
                    .bg(linear_gradient(
                        0.,
                        linear_color_stop(black.alpha(0.42), 0.),
                        linear_color_stop(black.alpha(0.), 1.),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .top(px(14.))
                    .left(px(16.))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(
                        div()
                            .size(px(6.))
                            .rounded_full()
                            .bg(mix(accent, Hsla::white(), 0.35).alpha(pulse)),
                    )
                    .child(
                        hei(11.5, FontWeight::MEDIUM)
                            .text_color(Hsla::white().alpha(0.72))
                            .child("实时预览"),
                    ),
            )
            .child(
                div().absolute().top(px(14.)).right(px(16.)).child(
                    hei(11.5, FontWeight::NORMAL)
                        .text_color(Hsla::white().alpha(0.5))
                        .child(tip),
                ),
            )
    }

    // ---- chapter tabs ---------------------------------------------------------------------

    fn tabs(&self, w: &mut Window, cx: &mut App) -> gpui::Stateful<gpui::Div> {
        let e = self.e;
        let p = &self.p;
        let tw = self.inner / 4.;
        let sel = idx(e.chapter);
        let right = sel >= idx(e.chapter_from);
        let c = (sel as f32 + 0.5) * tw;
        // The leading edge runs ahead, the trailing edge catches up: a liquid underline.
        let l = self.gl("lyr-ul-l", c - 18., if right { 0.46 } else { 0.28 }, w, cx);
        let r = self.gl("lyr-ul-r", c + 18., if right { 0.28 } else { 0.46 }, w, cx);
        let mut row = div()
            .flex_none()
            .relative()
            .mx(px(PAD))
            .mt(px(10.))
            .h(px(46.))
            .flex()
            .id("lyric-chapters")
            .role(Role::TabList)
            .aria_label("歌词个性化分类");
        for (i, (ch, id, label)) in CHAPTERS.into_iter().enumerate() {
            let k = self.gl(format!("lyr-tab-{id}"), if i == sel { 1. } else { 0. }, 0.3, w, cx);
            let (hs, hk) = self.hv(format!("lyr-tabh-{id}"), w, cx);
            let ink = mix(mix(p.fg_muted, p.fg, hk * 0.6), p.fg, k);
            let gc = mix(p.fg_muted.alpha(0.45), p.primary, k.max(hk * 0.5));
            let key = format!("lyric-chapter-{id}");
            let pr = p.primary;
            row = row.child(
                div()
                    .id(key.clone())
                    .role(Role::Tab)
                    .aria_label(label)
                    .aria_selected(i == sel)
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .relative()
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(7.))
                    .rounded(px(12.))
                    .focus_visible(move |s| s.shadow(ring(pr)))
                    .on_hover(track_hover(&hs))
                    .on_click(on(&self.v, Cmd::Chapter(ch)))
                    .child(mark(key))
                    .child(posed(glyph(i, gc, 11.), 1. + 0.15 * hk * (1. - k), 0., 0.))
                    .child(
                        hei(
                            15.,
                            if i == sel {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            },
                        )
                        .text_color(ink)
                        .child(label),
                    ),
            );
        }
        row.child(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .h(px(1.))
                .bg(p.card_border),
        )
        .child(
            div()
                .absolute()
                .bottom_0()
                .left(px(l))
                .w(px((r - l).max(6.)))
                .h(px(3.))
                .rounded_full()
                .bg(p.primary),
        )
    }

    // ---- body -----------------------------------------------------------------------------

    fn body(&self, w: &mut Window, cx: &mut App) -> AnyElement {
        let e = self.e;
        let beat = self.mo.beat(Some(e.chapter_at.elapsed().as_secs_f32()));
        let kc = beat.out(0., 0.42);
        let dir = if idx(e.chapter) >= idx(e.chapter_from) {
            1.
        } else {
            -1.
        };
        let blocks = match e.chapter {
            Chapter::Presets => self.presets(w, cx),
            Chapter::Text => self.text(w, cx),
            Chapter::Layout => self.layout(w, cx),
            Chapter::Motion => self.motion(w, cx),
        };
        let mut col = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(28.))
            .px(px(PAD))
            .pt(px(22.))
            .pb(px(32.));
        for (i, b) in blocks.into_iter().enumerate() {
            col = col.child(rise(
                div().w_full().child(b),
                beat.out(0.03 + 0.05 * i as f32, 0.55),
                14.,
            ));
        }
        posed(col, 1., dir * 28. * (1. - kc), 0.)
    }

    fn heading(&self, kind: usize, title: &str, aside: Option<AnyElement>) -> gpui::Div {
        let p = &self.p;
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(glyph(kind, p.primary, 10.))
            .child(
                hei(14., FontWeight::SEMIBOLD)
                    .flex_none()
                    .text_color(p.fg)
                    .child(title.to_string()),
            )
            .child(div().flex_1().h(px(1.)).bg(p.card_border))
            .children(aside)
    }
    fn lead(&self, text: &str) -> gpui::Div {
        hei(12.5, FontWeight::NORMAL)
            .text_color(self.p.fg_muted)
            .child(text.to_string())
    }

    // ---- controls -------------------------------------------------------------------------

    fn chip(&self, id: &str, icon: &str, label: &str, cmd: Cmd, w: &mut Window, cx: &mut App) -> AnyElement {
        let p = &self.p;
        let (hs, hk) = self.hv(format!("lyr-chip-{id}"), w, cx);
        let ink = mix(p.fg_muted, p.primary, hk);
        let pr = p.primary;
        div()
            .id(id.to_string())
            .role(Role::Button)
            .aria_label(label.to_string())
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .relative()
            .flex_none()
            .h(px(28.))
            .px(px(11.))
            .rounded_full()
            .flex()
            .items_center()
            .gap(px(6.))
            .bg(mix(p.subtle_bg, p.primary_soft, hk))
            .focus_visible(move |s| s.shadow(ring(pr)))
            .on_hover(track_hover(&hs))
            .on_click(on(&self.v, cmd))
            .child(mark(id.to_string()))
            .child(ph(icon, 13., ink))
            .child(
                hei(12., FontWeight::MEDIUM)
                    .text_color(ink)
                    .child(label.to_string()),
            )
            .into_any_element()
    }

    fn button(
        &self,
        id: &str,
        label: &str,
        primary: bool,
        enabled: bool,
        cmd: Cmd,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let p = &self.p;
        let (hs, hk) = self.hv(format!("lyr-btn-{id}"), w, cx);
        let (bg, ink) = if primary {
            (mix(p.primary, p.primary_hover, hk), p.on_accent)
        } else {
            (
                mix(p.app_bg.alpha(0.), p.app_bg.alpha(0.7), hk),
                mix(p.fg_muted, p.fg, hk),
            )
        };
        let pr = p.primary;
        div()
            .id(id.to_string())
            .role(Role::Button)
            .aria_label(label.to_string())
            .focusable()
            .tab_stop(true)
            .relative()
            .h(px(34.))
            .px(px(18.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(bg)
            .focus_visible(move |s| s.shadow(ring(pr)))
            .child(mark(id.to_string()))
            .child(
                hei(13., FontWeight::SEMIBOLD)
                    .text_color(ink)
                    .child(label.to_string()),
            )
            .when(enabled, |d| {
                d.cursor_pointer()
                    .on_hover(track_hover(&hs))
                    .on_click(on(&self.v, cmd))
            })
            .when(!enabled, |d| d.opacity(0.45))
            .into_any_element()
    }

    fn segment(
        &self,
        key: &str,
        aria: &str,
        width: f32,
        items: Vec<Seg>,
        sel: usize,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let p = &self.p;
        let n = items.len().max(1) as f32;
        let cw = (width - 8.) / n;
        let g = self.gl(format!("lyr-seg-{key}"), sel as f32, 0.34, w, cx);
        let mut row = div()
            .relative()
            .flex_none()
            .w(px(width))
            .h(px(42.))
            .p(px(4.))
            .rounded(px(14.))
            .bg(p.subtle_bg)
            .flex()
            .id(format!("lyr-segrow-{key}"))
            .role(Role::Group)
            .aria_label(aria.to_string())
            .child(
                div()
                    .absolute()
                    .top(px(4.))
                    .left(px(4. + g * cw))
                    .w(px(cw))
                    .h(px(34.))
                    .rounded(px(10.))
                    .bg(p.primary)
                    .shadow(vec![sh(p.primary.alpha(0.35), 0., 4., 12., 0.)]),
            );
        for (i, s) in items.into_iter().enumerate() {
            let near = (1. - (g - i as f32).abs()).clamp(0., 1.);
            let (hs, hk) = self.hv(format!("lyr-segh-{}", s.id), w, cx);
            let ink = mix(mix(p.fg_muted, p.fg, hk), p.on_accent, near);
            let pr = p.primary;
            row = row.child(
                div()
                    .id(s.id.clone())
                    .role(Role::RadioButton)
                    .aria_label(s.aria)
                    .aria_selected(i == sel)
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .relative()
                    .flex_none()
                    .w(px(cw))
                    .h_full()
                    .rounded(px(10.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .focus_visible(move |st| st.shadow(ring(pr)))
                    .on_hover(track_hover(&hs))
                    .on_click(on(&self.v, s.cmd))
                    .child(mark(s.id))
                    .children(s.icon.map(|ic| ph(ic, 15., ink)))
                    .child(
                        hei(
                            13.,
                            if i == sel {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            },
                        )
                        .text_color(ink)
                        .child(s.label),
                    ),
            );
        }
        row.into_any_element()
    }

    fn slider(&self, n: Number, w: &mut Window, cx: &mut App) -> AnyElement {
        let e = self.e;
        let p = &self.p;
        let (key, label, min, max, step, unit) = n.spec();
        let val = n.get(&e.draft, e.target);
        let r = (((val - min) / (max - min)) as f32).clamp(0., 1.);
        let dragging = e.drag == Some(n);
        let rg = self.gl(
            format!("lyr-sl-{key}"),
            r,
            if dragging { 0.06 } else { 0.28 },
            w,
            cx,
        );
        let (hs, hk) = self.hv(format!("lyr-slh-{key}"), w, cx);
        let dk = self.gl(format!("lyr-sld-{key}"), if dragging { 1. } else { 0. }, 0.2, w, cx);
        let fill = 12. + (self.inner - 12.) * rg;
        let vc = mix(p.fg, p.primary, dk.max(hk * 0.5));
        let value: AnyElement = if n == Number::Weight {
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .child(
                    hei(12.5, FontWeight::MEDIUM)
                        .text_color(p.fg_muted)
                        .child(weight_name(val as u16)),
                )
                .child(
                    figure(13., FontWeight::SEMIBOLD)
                        .text_color(vc)
                        .child(format!("{}", val as u16)),
                )
                .into_any_element()
        } else {
            figure(13., FontWeight::SEMIBOLD)
                .text_color(vc)
                .child(if step < 1. {
                    format!("{val:.2}{unit}")
                } else {
                    format!("{val:.0}{unit}")
                })
                .into_any_element()
        };
        let tracks = e.tracks.clone();
        let v = self.v.clone();
        let v_down = self.v.clone();
        let v_key = self.v.clone();
        let pr = p.primary;
        let track = div()
            .id(format!("lyric-key-{key}"))
            .role(Role::Slider)
            .aria_label(label)
            .aria_numeric_value(val)
            .aria_min_numeric_value(min)
            .aria_max_numeric_value(max)
            .aria_numeric_value_step(step)
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .relative()
            .w_full()
            .h(px(30.))
            .rounded(px(10.))
            .bg(mix(p.subtle_bg, p.hover_bg, hk * 0.7))
            .focus_visible(move |s| s.shadow(ring(pr)))
            .on_hover(track_hover(&hs))
            .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, _, cx| {
                let _ = v_down.update(cx, |e, cx| {
                    e.press(n, f32::from(ev.position.x), ev.click_count >= 2, cx)
                });
            })
            .on_key_down(move |ev: &KeyDownEvent, _, cx| {
                let handled = v_key
                    .update(cx, |e, cx| e.slider_key(n, ev, cx))
                    .unwrap_or(false);
                if handled {
                    cx.stop_propagation()
                }
            })
            .child(
                canvas(
                    move |b, _, cx| {
                        tracks.borrow_mut().insert(key, b);
                        twilight_ui::audit::record(format!("lyric-slider-{key}"), vec![b], cx)
                    },
                    move |_, _, w, _| {
                        if !dragging {
                            return;
                        }
                        let v1 = v.clone();
                        w.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                            if !phase.bubble() {
                                return;
                            }
                            let _ = v1.update(cx, |e, cx| {
                                if ev.dragging() {
                                    e.slide(n, f32::from(ev.position.x), cx)
                                } else {
                                    e.end_drag(cx)
                                }
                            });
                        });
                        let v2 = v.clone();
                        w.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                            if phase.bubble() {
                                let _ = v2.update(cx, |e, cx| e.end_drag(cx));
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(px(fill))
                    .rounded(px(10.))
                    .bg(linear_gradient(
                        90.,
                        linear_color_stop(mix(p.primary, p.app_bg, 0.22), 0.),
                        linear_color_stop(p.primary, 1.),
                    ))
                    .shadow(if dk > 0.01 {
                        vec![sh(p.primary.alpha(0.4 * dk), 0., 3., 12., 0.)]
                    } else {
                        vec![]
                    }),
            )
            .child(
                div()
                    .absolute()
                    .left(px(fill - 9.))
                    .top(px(9.))
                    .bottom(px(9.))
                    .w(px(3.))
                    .rounded_full()
                    .bg(p.on_accent.alpha(0.92)),
            );
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        hei(13., FontWeight::NORMAL)
                            .text_color(p.fg_muted)
                            .child(label),
                    )
                    .child(value),
            )
            .child(track)
            .into_any_element()
    }

    fn switch(
        &self,
        id: &'static str,
        title: &str,
        help: &str,
        state: bool,
        cmd: Cmd,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let p = &self.p;
        let k = self.gl(format!("lyr-sw-{id}"), if state { 1. } else { 0. }, 0.32, w, cx);
        let (hs, hk) = self.hv(format!("lyr-swh-{id}"), w, cx);
        let tw = 22. + 7. * (PI * k).sin();
        let left = 3. + (40. - tw) * k;
        let pr = p.primary;
        div()
            .id(id)
            .role(Role::Switch)
            .aria_label(title.to_string())
            .aria_toggled(if state { Toggled::True } else { Toggled::False })
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .relative()
            .w_full()
            .flex()
            .items_center()
            .gap(px(14.))
            .px(px(16.))
            .py(px(14.))
            .rounded(px(16.))
            .bg(mix(p.subtle_bg, p.hover_bg, hk * 0.6))
            .focus_visible(move |s| s.shadow(ring(pr)))
            .on_hover(track_hover(&hs))
            .on_click(on(&self.v, cmd))
            .child(mark(id))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        hei(14., FontWeight::MEDIUM)
                            .text_color(p.fg)
                            .child(title.to_string()),
                    )
                    .child(
                        hei(12., FontWeight::NORMAL)
                            .text_color(p.fg_muted)
                            .child(help.to_string()),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w(px(46.))
                    .h(px(28.))
                    .rounded_full()
                    .bg(mix(p.fg.alpha(0.16), p.primary, k))
                    .child(
                        div()
                            .absolute()
                            .top(px(3.))
                            .left(px(left))
                            .w(px(tw))
                            .h(px(22.))
                            .rounded_full()
                            .bg(Hsla::white())
                            .shadow(vec![sh(gpui::black().alpha(0.2), 0., 1., 3., 0.)]),
                    ),
            )
            .into_any_element()
    }

    fn colors(&self, field: Color, id: &'static str, w: &mut Window, cx: &mut App) -> AnyElement {
        let e = self.e;
        let p = &self.p;
        let cur = field
            .value(e.draft.styles.get(e.target))
            .trim()
            .to_lowercase();
        let base: &[&str] = match field {
            Color::Text => &TEXT_SWATCHES,
            Color::Surface => &SURFACE_SWATCHES,
            Color::Highlight => &GLOW_SWATCHES,
        };
        let mut list = vec![to_hex(p.primary)];
        for s in base {
            if !list.iter().any(|x| x.eq_ignore_ascii_case(s)) {
                list.push(s.to_string());
            }
        }
        let matched = list.iter().any(|s| s.eq_ignore_ascii_case(&cur));
        let mut row = div().w_full().flex().items_center().gap(px(8.));
        for (i, hx) in list.into_iter().enumerate() {
            let sel = hx.eq_ignore_ascii_case(&cur);
            let sk = self.gl(format!("lyr-cs-{id}-{i}"), if sel { 1. } else { 0. }, 0.3, w, cx);
            let (hs, hk) = self.hv(format!("lyr-csh-{id}-{i}"), w, cx);
            let color = parse_hex(&hx).unwrap_or(Hsla::white());
            let sid = format!("{id}-swatch-{i}");
            let pr = p.primary;
            let swatch = div()
                .id(sid.clone())
                .role(Role::RadioButton)
                .aria_label(format!("颜色 {}", hx.to_uppercase()))
                .aria_selected(sel)
                .focusable()
                .tab_stop(true)
                .cursor_pointer()
                .relative()
                .flex_none()
                .size(px(26.))
                .rounded_full()
                .bg(color)
                .border_1()
                .border_color(p.fg.alpha(0.14))
                .shadow(halo(p, sk))
                .focus_visible(move |s| s.shadow(ring(pr)))
                .on_hover(track_hover(&hs))
                .on_click(on(&self.v, Cmd::SetColor(field, hx)))
                .child(mark(sid));
            row = row.child(posed(swatch, 1. + 0.12 * hk, 0., 0.));
        }
        let (hs, hk) = self.hv(format!("lyr-cpk-{id}"), w, cx);
        let pk = self.gl(format!("lyr-cpks-{id}"), if matched { 0. } else { 1. }, 0.3, w, cx);
        let pr = p.primary;
        let pill = div()
            .id(id)
            .role(Role::Button)
            .aria_label("选择自定义颜色")
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .relative()
            .flex_none()
            .h(px(30.))
            .pl(px(4.))
            .pr(px(10.))
            .rounded_full()
            .flex()
            .items_center()
            .gap(px(7.))
            .bg(mix(p.subtle_bg, p.hover_bg, hk))
            .shadow(halo(p, pk))
            .focus_visible(move |s| s.shadow(ring(pr)))
            .on_hover(track_hover(&hs))
            .on_click(on(&self.v, Cmd::Color(field)))
            .child(mark(id))
            .child(
                div()
                    .size(px(22.))
                    .rounded_full()
                    .bg(parse_hex(&cur).unwrap_or(Hsla::white()))
                    .border_1()
                    .border_color(p.fg.alpha(0.14)),
            )
            .child(
                figure(11.5, FontWeight::MEDIUM)
                    .text_color(p.fg)
                    .child(cur.to_uppercase()),
            )
            .child(ph("eyedropper", 13., p.fg_muted));
        row.child(div().flex_1()).child(pill).into_any_element()
    }

    fn tiles(
        &self,
        items: Vec<(String, &'static str, Cmd, bool, LyricsTextStyle)>,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let p = &self.p;
        let tw = ((self.inner - 30.) / 4.).floor();
        let mut row = div().w_full().flex().gap(px(10.));
        for (id, label, cmd, sel, style) in items {
            let sk = self.gl(format!("lyr-tile-{id}"), if sel { 1. } else { 0. }, 0.3, w, cx);
            let (hs, hk) = self.hv(format!("lyr-tileh-{id}"), w, cx);
            let pr = p.primary;
            let boxed = div()
                .relative()
                .w(px(tw))
                .h(px(66.))
                .rounded(px(14.))
                .bg(linear_gradient(
                    155.,
                    linear_color_stop(mix(rgbh(0x0b0e16), p.primary, 0.18), 0.),
                    linear_color_stop(rgbh(0x06080c), 1.),
                ))
                .shadow(halo(p, sk))
                .flex()
                .items_center()
                .justify_center()
                .child(div().w(px(46.)).child(pm::lyric_styled_label(
                    format!("lyr-spec-{id}"),
                    "歌",
                    &style,
                    Hsla::white(),
                    false,
                )));
            row = row.child(
                div()
                    .id(id.clone())
                    .role(Role::RadioButton)
                    .aria_label(label)
                    .aria_selected(sel)
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .relative()
                    .flex_none()
                    .w(px(tw))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(14.))
                    .focus_visible(move |s| s.shadow(ring(pr)))
                    .on_hover(track_hover(&hs))
                    .on_click(on(&self.v, cmd))
                    .child(mark(id))
                    .child(posed(boxed, 1., 0., -3. * hk))
                    .child(
                        hei(
                            12.5,
                            if sel {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            },
                        )
                        .text_color(mix(p.fg_muted, p.fg, sk.max(hk * 0.6)))
                        .child(label),
                    ),
            );
        }
        row.into_any_element()
    }

    // ---- 方案 -------------------------------------------------------------------------------

    fn presets(&self, w: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        let e = self.e;
        let head = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(self.heading(0, "外观方案", None))
            .child(self.lead("从一个方案开始，再到「文字」里细细调整。"));
        let mut cards: Vec<AnyElement> = BUILTINS
            .iter()
            .chain(&e.profiles.custom)
            .map(|pr| self.preset_card(pr, w, cx))
            .collect();
        cards.push(self.new_card(w, cx));
        let mut grid = div().w_full().flex().flex_col().gap(px(12.));
        let mut it = cards.into_iter();
        while let Some(a) = it.next() {
            grid = grid.child(
                div()
                    .w_full()
                    .flex()
                    .gap(px(12.))
                    .child(a)
                    .children(it.next()),
            );
        }
        let mut out = vec![head.into_any_element(), grid.into_any_element()];
        if let Some(n) = self.naming_panel(w, cx) {
            out.push(n);
        }
        out
    }

    fn preset_card(&self, pr: &Preset, w: &mut Window, cx: &mut App) -> AnyElement {
        let e = self.e;
        let p = &self.p;
        let cw = ((self.inner - 12.) / 2.).floor();
        let sel = e.profiles.active_id == pr.id;
        let sk = self.gl(format!("lyr-pc-{}", pr.id), if sel { 1. } else { 0. }, 0.34, w, cx);
        let (hs, hk) = self.hv(format!("lyr-pch-{}", pr.id), w, cx);
        let a = &pr.appearance;
        let st = a.styles.for_format(self.ttml);
        let mini = |t: Target| {
            let mut s = st.get(t).clone();
            s.font_size *= 0.36;
            s
        };
        let id = format!("lyric-preset-{}", pr.id);
        let white = Hsla::white();
        let lines = div()
            .absolute()
            .inset_0()
            .px(px(12.))
            .flex()
            .flex_col()
            .justify_center()
            .child(
                div()
                    .opacity((a.inactive_opacity as f32 / 100.) * 0.7)
                    .child(pm::lyric_styled_label(
                        format!("{id}-n"),
                        VERSE[0].1,
                        &mini(Target::Normal),
                        white,
                        false,
                    )),
            )
            .child(pm::lyric_styled_label(
                format!("{id}-a"),
                SUNG,
                &mini(Target::Active),
                white,
                true,
            ))
            .child(pm::lyric_styled_label(
                format!("{id}-t"),
                VERSE[3].1,
                &mini(Target::Translation),
                white,
                false,
            ));
        let stage = div()
            .relative()
            .w_full()
            .h(px(92.))
            .rounded_t(px(18.))
            .overflow_hidden()
            .child(
                img(e.wash.1.clone())
                    .absolute()
                    .inset_0()
                    .size_full()
                    .rounded_t(px(18.))
                    .object_fit(ObjectFit::Fill),
            )
            .child(lines);
        let meta = div()
            .h(px(62.))
            .px(px(14.))
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(1.))
            .child(
                hei(14., FontWeight::SEMIBOLD)
                    .text_color(mix(p.fg, p.primary, sk))
                    .truncate()
                    .child(pr.name.clone()),
            )
            .child(
                hei(11.5, FontWeight::NORMAL)
                    .text_color(p.fg_muted)
                    .truncate()
                    .child(tagline(&pr.id)),
            );
        let bs = sk * (1. + 0.25 * (PI * sk).sin());
        let badge = div()
            .absolute()
            .top(px(10.))
            .right(px(10.))
            .opacity(sk.clamp(0., 1.))
            .child(posed(
                div()
                    .size(px(22.))
                    .rounded_full()
                    .bg(p.primary)
                    .flex()
                    .items_center()
                    .justify_center()
                    .shadow(vec![sh(gpui::black().alpha(0.25), 0., 2., 6., 0.)])
                    .child(ph("check", 13., p.on_accent)),
                bs.max(0.01),
                0.,
                0.,
            ));
        let prc = p.primary;
        let mut card = div()
            .id(id.clone())
            .role(Role::RadioButton)
            .aria_label(pr.name.clone())
            .aria_selected(sel)
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .relative()
            .flex_none()
            .w(px(cw))
            .rounded(px(18.))
            .bg(mix(p.subtle_bg, p.hover_bg, hk * 0.6))
            .shadow(if sk > 0.01 {
                halo(p, sk)
            } else if hk > 0.01 {
                vec![sh(gpui::black().alpha(0.16 * hk), 0., 8., 22., 0.)]
            } else {
                vec![]
            })
            .focus_visible(move |s| s.shadow(ring(prc)))
            .on_hover(track_hover(&hs))
            .on_click(on(&self.v, Cmd::Apply(pr.id.clone())))
            .child(mark(id))
            .child(stage)
            .child(meta)
            .child(badge);
        if !pr.builtin {
            let rid = format!("lyric-remove-{}", pr.id);
            let (rs, rk) = self.hv(format!("lyr-rmh-{}", pr.id), w, cx);
            let v = self.v.clone();
            let del = pr.id.clone();
            card = card.child(
                div()
                    .id(rid.clone())
                    .role(Role::Button)
                    .aria_label(format!("删除方案 {}", pr.name))
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .absolute()
                    .top(px(10.))
                    .left(px(10.))
                    .size(px(26.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(mix(gpui::black().alpha(0.42), p.danger, rk))
                    .focus_visible(move |s| s.shadow(ring(prc)))
                    .on_hover(track_hover(&rs))
                    .on_click(move |_, w, cx| {
                        cx.stop_propagation();
                        let _ = v.update(cx, |e, cx| e.cmd(Cmd::Delete(del.clone()), w, cx));
                    })
                    .child(mark(rid))
                    .child(ph("trash", 13., Hsla::white())),
            );
        }
        posed(card, 1., 0., -3. * hk)
    }

    fn new_card(&self, w: &mut Window, cx: &mut App) -> AnyElement {
        let e = self.e;
        let p = &self.p;
        let cw = ((self.inner - 12.) / 2.).floor();
        let full = e.profiles.custom.len() >= MAX_CUSTOM;
        let (hs, hk) = self.hv("lyr-new-h", w, cx);
        let nk = self.gl("lyr-new-k", if e.naming { 1. } else { 0. }, 0.3, w, cx);
        let lit = if full { 0. } else { hk.max(nk) };
        let pr = p.primary;
        let card = div()
            .id("lyric-preset-new")
            .role(Role::Button)
            .aria_label("保存当前样式为方案")
            .aria_expanded(e.naming)
            .focusable()
            .tab_stop(true)
            .relative()
            .flex_none()
            .w(px(cw))
            .h(px(154.))
            .rounded(px(18.))
            .bg(mix(p.subtle_bg, p.primary_soft, lit))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .focus_visible(move |s| s.shadow(ring(pr)))
            .child(mark("lyric-preset-new"))
            .child(
                div()
                    .size(px(44.))
                    .mb(px(6.))
                    .rounded_full()
                    .bg(mix(p.primary_soft, p.primary, lit))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ph(
                        if e.naming { "x" } else { "plus" },
                        20.,
                        mix(p.primary, p.on_accent, lit),
                    )),
            )
            .child(
                hei(14., FontWeight::SEMIBOLD)
                    .text_color(p.fg)
                    .child(if full { "方案已满" } else { "保存当前样式" }),
            )
            .child(
                hei(11.5, FontWeight::NORMAL)
                    .text_color(p.fg_muted)
                    .child(format!("已有 {} / {}", e.profiles.custom.len(), MAX_CUSTOM)),
            )
            .when(!full, |d| {
                d.cursor_pointer()
                    .on_hover(track_hover(&hs))
                    .on_click(on(&self.v, Cmd::Naming(!e.naming)))
            })
            .when(full, |d| d.opacity(0.55));
        posed(card, 1., 0., if full { 0. } else { -3. * hk })
    }

    fn naming_panel(&self, w: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let e = self.e;
        if !e.naming {
            return None;
        }
        let p = &self.p;
        let k = self
            .mo
            .beat(Some(e.naming_at.elapsed().as_secs_f32()))
            .out(0., 0.45);
        let can = !e.name.trim().is_empty();
        let (v1, v2, v3) = (self.v.clone(), self.v.clone(), self.v.clone());
        let input = BohrInput::new("lyric-preset-name", e.name.clone())
            .placeholder("例如：深夜电台")
            .max_length(48)
            .track_focus(e.name_focus.clone())
            .on_change(move |s, w, cx| {
                let _ = v1.update(cx, |e, cx| e.cmd(Cmd::Name(s), w, cx));
            })
            .on_submit(move |_, w, cx| {
                let _ = v2.update(cx, |e, cx| e.cmd(Cmd::SavePreset, w, cx));
            })
            .on_cancel(move |w, cx| {
                let _ = v3.update(cx, |e, cx| e.cmd(Cmd::Naming(false), w, cx));
            });
        let panel = div()
            .w_full()
            .p(px(16.))
            .rounded(px(18.))
            .bg(p.primary_soft)
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(glyph(0, p.primary, 8.))
                    .child(
                        hei(13.5, FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .child("给当前样式起个名字"),
                    ),
            )
            .child(
                div()
                    .relative()
                    .w_full()
                    .child(mark("lyric-name-field"))
                    .child(input),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(self.button(
                        "lyric-cancel-preset",
                        "取消",
                        false,
                        true,
                        Cmd::Naming(false),
                        w,
                        cx,
                    ))
                    .child(self.button(
                        "lyric-save-preset",
                        "保存",
                        true,
                        can,
                        Cmd::SavePreset,
                        w,
                        cx,
                    )),
            );
        Some(rise(panel, k, 10.))
    }

    // ---- 文字 -------------------------------------------------------------------------------

    fn text(&self, w: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        let e = self.e;
        let p = &self.p;
        let s = e.draft.styles.get(e.target);
        let sel = TARGETS.iter().position(|x| x.0 == e.target).unwrap_or(0);
        let segs = TARGETS
            .iter()
            .enumerate()
            .map(|(i, (t, id, label, _))| Seg {
                id: format!("lyric-target-{id}"),
                label: SHORT[i],
                aria: label.to_string(),
                icon: None,
                cmd: Cmd::Target(*t),
            })
            .collect();
        let help = TARGETS[sel].3;
        let kd = self
            .mo
            .beat(Some(e.target_at.elapsed().as_secs_f32()))
            .out(0., 0.4);
        let desc = format!(
            "{help} · {}px · {}",
            s.font_size.round(),
            weight_name(s.font_weight)
        );
        let layer = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.heading(1, "调整哪一层", None))
            .child(self.segment("target", "歌词层", self.inner, segs, sel, w, cx))
            .child(rise(self.lead(&desc), kd, 6.));
        let mut out = vec![layer.into_any_element()];
        if e.target == Target::Romanization {
            out.push(self.switch(
                "lyric-romanization",
                "显示罗马音",
                "独立显示或隐藏歌词中的音译层",
                e.roman,
                Cmd::Roman,
                w,
                cx,
            ));
        }
        out.push(self.fonts(w, cx));

        let half = ((self.inner - 10.) * 0.4).floor();
        let rest = self.inner - 10. - half;
        let align = if self.ttml && s.align == Align::Right {
            Align::Center
        } else {
            s.align
        };
        let aligns: Vec<(Align, &'static str, &'static str)> = [
            (Align::Left, "居左", "text-align-left"),
            (Align::Center, "居中", "text-align-center"),
            (Align::Right, "居右", "text-align-right"),
        ]
        .into_iter()
        .filter(|(a, ..)| !self.ttml || *a != Align::Right)
        .collect();
        let asel = aligns.iter().position(|x| x.0 == align).unwrap_or(0);
        let align_segs = aligns
            .into_iter()
            .map(|(a, l, i)| Seg {
                id: format!("lyric-align-{a:?}"),
                label: l,
                aria: format!("对齐：{l}"),
                icon: Some(i),
                cmd: Cmd::Align(a),
            })
            .collect();
        let italic_segs = vec![
            Seg {
                id: "lyric-upright".into(),
                label: "常规",
                aria: "常规字形".into(),
                icon: Some("text-t"),
                cmd: Cmd::Italic(false),
            },
            Seg {
                id: "lyric-italic".into(),
                label: "斜体",
                aria: "斜体".into(),
                icon: Some("text-italic"),
                cmd: Cmd::Italic(true),
            },
        ];
        let sync = self.chip("lyric-sync-size", "ruler", "统一全部层字号", Cmd::SyncSize, w, cx);
        let mut sizes = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(self.heading(2, "字号与字形", Some(sync)));
        for n in [
            Number::Size,
            Number::Weight,
            Number::Leading,
            Number::Tracking,
            Number::Opacity,
        ] {
            sizes = sizes.child(self.slider(n, w, cx));
        }
        sizes = sizes.child(
            div()
                .w_full()
                .flex()
                .gap(px(10.))
                .child(self.segment(
                    "italic",
                    "字形",
                    half,
                    italic_segs,
                    if s.italic { 1 } else { 0 },
                    w,
                    cx,
                ))
                .child(self.segment("align", "对齐方式", rest, align_segs, asel, w, cx)),
        );
        out.push(sizes.into_any_element());

        let ink_segs = vec![
            Seg {
                id: "lyric-ink-theme".into(),
                label: "跟随主题",
                aria: "颜色跟随主题".into(),
                icon: Some("palette"),
                cmd: Cmd::Ink(Ink::Theme),
            },
            Seg {
                id: "lyric-ink-custom".into(),
                label: "自定义",
                aria: "自定义颜色".into(),
                icon: Some("eyedropper"),
                cmd: Cmd::Ink(Ink::Custom),
            },
        ];
        let custom = s.color_mode == Ink::Custom;
        let mut color = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(self.heading(0, "颜色", None))
            .child(self.segment(
                "ink",
                "颜色来源",
                self.inner,
                ink_segs,
                if custom { 1 } else { 0 },
                w,
                cx,
            ));
        color = if custom {
            color.child(self.colors(Color::Text, "lyric-text-color", w, cx))
        } else {
            color.child(self.lead("颜色随播放页的主题与封面自动变化。"))
        };
        out.push(color.into_any_element());

        let surfaces = [
            (Bg::None, "无"),
            (Bg::Solid, "纯色"),
            (Bg::Glass, "磨砂"),
            (Bg::Gradient, "渐变"),
        ]
        .into_iter()
        .map(|(b, l)| {
            let mut st = specimen(s);
            st.background_style = b;
            st.background_opacity = st.background_opacity.max(60.);
            (
                format!("lyric-bg-{b:?}"),
                l,
                Cmd::Surface(b),
                s.background_style == b,
                st,
            )
        })
        .collect();
        let mut surface = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(self.heading(3, "衬底", None))
            .child(self.tiles(surfaces, w, cx));
        if s.background_style != Bg::None {
            surface = surface
                .child(self.colors(Color::Surface, "lyric-bg-color", w, cx))
                .child(self.slider(Number::BgOpacity, w, cx));
        }
        out.push(surface.into_any_element());

        let effects = [
            (Mark::None, "无"),
            (Mark::Shadow, "投影"),
            (Mark::Glow, "柔光"),
            (Mark::Outline, "描边"),
        ]
        .into_iter()
        .map(|(m, l)| {
            let mut st = specimen(s);
            st.highlight_effect = m;
            st.highlight_intensity = st.highlight_intensity.max(55.);
            (
                format!("lyric-effect-{m:?}"),
                l,
                Cmd::Highlight(m),
                s.highlight_effect == m,
                st,
            )
        })
        .collect();
        let mut effect = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(self.heading(1, "高亮效果", None))
            .child(self.tiles(effects, w, cx));
        if s.highlight_effect != Mark::None {
            effect = effect
                .child(self.colors(Color::Highlight, "lyric-effect-color", w, cx))
                .child(self.slider(Number::Highlight, w, cx));
        }
        out.push(effect.into_any_element());
        let _ = p;
        out
    }

    fn fonts(&self, w: &mut Window, cx: &mut App) -> AnyElement {
        let e = self.e;
        let p = &self.p;
        let s = e.draft.styles.get(e.target);
        let custom = s.font_family == Font::Custom;
        let builtin = FONTS.iter().find(|f| f.0 == s.font_family);
        let name: String = if custom {
            if s.custom_font_family.trim().is_empty() {
                "输入本机字体名称".into()
            } else {
                s.custom_font_family.clone()
            }
        } else {
            builtin.map_or("跟随界面", |f| f.1).into()
        };
        let family: String = if custom && !s.custom_font_family.trim().is_empty() {
            s.custom_font_family.clone()
        } else {
            builtin.and_then(|f| f.2).unwrap_or(HEI).into()
        };
        let (hs, hk) = self.hv("lyr-font-h", w, cx);
        let open = e.font_open;
        let tracks = e.tracks.clone();
        let pr = p.primary;
        let trigger = div()
            .id("lyric-font-menu")
            .role(Role::ComboBox)
            .aria_label("选择字体")
            .aria_expanded(open)
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .relative()
            .w_full()
            .h(px(62.))
            .pl(px(10.))
            .pr(px(16.))
            .rounded(px(16.))
            .flex()
            .items_center()
            .gap(px(12.))
            .bg(mix(p.subtle_bg, p.hover_bg, hk))
            .when(open, |d| d.shadow(vec![sh(pr.alpha(0.55), 0., 0., 0., 1.5)]))
            .focus_visible(move |st| st.shadow(ring(pr)))
            .on_hover(track_hover(&hs))
            .on_click(on(&self.v, Cmd::FontMenu))
            .child(
                canvas(
                    move |b, _, cx| {
                        tracks.borrow_mut().insert("font-trigger", b);
                        twilight_ui::audit::record("lyric-font-menu".into(), vec![b], cx)
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .flex_none()
                    .size(px(42.))
                    .rounded(px(12.))
                    .bg(p.app_bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .font_family(family)
                            .text_size(px(22.))
                            .line_height(px(26.))
                            .text_color(p.fg)
                            .child("永"),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        hei(14., FontWeight::SEMIBOLD)
                            .text_color(p.fg)
                            .truncate()
                            .child(name),
                    )
                    .child(
                        hei(11.5, FontWeight::NORMAL)
                            .text_color(p.fg_muted)
                            .child(if custom { "本机字体" } else { "内置字体" }),
                    ),
            )
            .child(ph(
                if open { "caret-up" } else { "caret-down" },
                14.,
                p.fg_muted,
            ));
        let sync = self.chip("lyric-sync-font", "stack", "应用到全部层", Cmd::SyncFont, w, cx);
        let mut col = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.heading(1, "字体", Some(sync)))
            .child(trigger);
        if open {
            col = col.child(
                div().w_full().h_0().child(
                    gpui::deferred(
                        gpui::anchored()
                            .snap_to_window()
                            .anchor(gpui::Anchor::TopLeft)
                            .child(self.font_menu()),
                    )
                    .with_priority(10),
                ),
            );
        }
        if custom {
            let v = self.v.clone();
            col = col.child(
                div()
                    .relative()
                    .w_full()
                    .child(mark("lyric-custom-font"))
                    .child(
                        BohrInput::new("lyric-custom-font", s.custom_font_family.clone())
                            .placeholder("输入本机字体名称")
                            .on_change(move |n, w, cx| {
                                let _ = v.update(cx, |e, cx| e.cmd(Cmd::CustomName(n), w, cx));
                            }),
                    ),
            );
            let wanted = s.custom_font_family.trim();
            if e.fonts_loaded
                && !wanted.is_empty()
                && !e.fonts.iter().any(|n| n.eq_ignore_ascii_case(wanted))
            {
                col = col.child(
                    div()
                        .w_full()
                        .px(px(12.))
                        .py(px(10.))
                        .rounded(px(12.))
                        .bg(p.danger_soft)
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(ph("warning-circle", 14., p.danger))
                        .child(
                            hei(12.5, FontWeight::NORMAL)
                                .text_color(p.danger)
                                .child("系统中未找到该字体，歌词会回退到界面字体。"),
                        ),
                );
            }
        }
        col.into_any_element()
    }

    fn font_menu(&self) -> AnyElement {
        let e = self.e;
        let p = &self.p;
        let s = e.draft.styles.get(e.target);
        let k = self
            .mo
            .beat(Some(e.font_at.elapsed().as_secs_f32()))
            .out(0., 0.32);
        let q = e.font_query.trim().to_lowercase();
        let v = self.v.clone();
        let search = BohrInput::new("lyric-font-search", e.font_query.clone())
            .placeholder("搜索字体")
            .prefix_prime_icon("search", 14.)
            .clearable(true)
            .track_focus(e.font_focus.clone())
            .on_change(move |s, w, cx| {
                let _ = v.update(cx, |e, cx| e.cmd(Cmd::SearchFont(s), w, cx));
            });
        let caption = |text: String, count: Option<usize>| {
            div()
                .w_full()
                .mt(px(6.))
                .px(px(12.))
                .h(px(24.))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    hei(11.5, FontWeight::MEDIUM)
                        .text_color(p.fg_muted)
                        .child(text),
                )
                .children(count.map(|n| {
                    figure(11.5, FontWeight::MEDIUM)
                        .text_color(p.fg_muted)
                        .child(n.to_string())
                }))
        };
        let mut menu = div()
            .w(px(self.inner))
            .p(px(8.))
            .rounded(px(18.))
            .bg(p.app_bg)
            .border_1()
            .border_color(p.card_border)
            .shadow(vec![sh(
                gpui::black().alpha(if p.is_dark { 0.42 } else { 0.14 }),
                0.,
                18.,
                44.,
                0.,
            )])
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .relative()
                    .w_full()
                    .child(mark("lyric-font-search"))
                    .child(search),
            );
        let builtins: Vec<_> = FONTS
            .iter()
            .enumerate()
            .filter(|(_, f)| q.is_empty() || f.1.to_lowercase().contains(&q))
            .collect();
        if !builtins.is_empty() {
            menu = menu.child(caption("内置字体".into(), None));
        }
        for (i, (f, label, fam)) in builtins {
            let sel = s.font_family == *f;
            let id = format!("lyric-font-builtin-{i}");
            let hb = p.hover_bg;
            let pr = p.primary;
            menu = menu.child(
                div()
                    .id(id.clone())
                    .role(Role::ListBoxOption)
                    .aria_label(*label)
                    .aria_selected(sel)
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .relative()
                    .w_full()
                    .h(px(40.))
                    .px(px(12.))
                    .rounded(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .when(sel, |d| d.bg(p.primary_soft))
                    .hover(move |st| st.bg(hb))
                    .focus_visible(move |st| st.shadow(ring(pr)))
                    .on_click(on(&self.v, Cmd::Font(*f, String::new())))
                    .child(mark(id))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(fam.unwrap_or(HEI))
                            .text_size(px(14.))
                            .text_color(if sel { p.primary } else { p.fg })
                            .child(*label),
                    )
                    .when(sel, |d| d.child(ph("check", 14., p.primary))),
            );
        }
        let fonts = e.fonts.clone();
        let found: Rc<Vec<usize>> = Rc::new(
            fonts
                .iter()
                .enumerate()
                .filter(|(_, n)| q.is_empty() || n.to_lowercase().contains(&q))
                .map(|(i, _)| i)
                .collect(),
        );
        menu = menu.child(caption("本机字体".into(), Some(found.len())));
        if found.is_empty() {
            menu = menu.child(
                div()
                    .w_full()
                    .h(px(64.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(self.lead(if fonts.is_empty() {
                        "未读取到本机字体"
                    } else {
                        "没有匹配的本机字体"
                    })),
            );
        } else {
            let list_h = found.len().min(6) as f32 * 36.;
            let chosen = if s.font_family == Font::Custom {
                s.custom_font_family.clone()
            } else {
                String::new()
            };
            let v = self.v.clone();
            let (fg, muted, pr, soft, hb) = (p.fg, p.fg_muted, p.primary, p.primary_soft, p.hover_bg);
            let count = found.len();
            menu = menu.child(
                uniform_list("lyric-font-list", count, move |range, _, _| {
                    range
                        .map(|j| {
                            let i = found[j];
                            let name = fonts[i].clone();
                            let sel = name == chosen;
                            let id = format!("lyric-font-local-{i}");
                            let v = v.clone();
                            let cmd = Cmd::Font(Font::Custom, name.clone());
                            div()
                                .id(id.clone())
                                .role(Role::ListBoxOption)
                                .aria_label(name.clone())
                                .aria_selected(sel)
                                .cursor_pointer()
                                .relative()
                                .w_full()
                                .h(px(36.))
                                .px(px(12.))
                                .rounded(px(9.))
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .when(sel, |d| d.bg(soft))
                                .hover(move |st| st.bg(hb))
                                .on_click(move |_, w, cx| {
                                    let _ = v.update(cx, |e, cx| e.cmd(cmd.clone(), w, cx));
                                })
                                .child(mark(id))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .font_family(twilight_ui::nova::hei())
                                        .text_size(px(13.))
                                        .text_color(if sel { pr } else { fg })
                                        .child(name.clone()),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .font_family(name)
                                        .text_size(px(15.))
                                        .text_color(muted)
                                        .child("永 Aa"),
                                )
                                .when(sel, |d| d.child(ph("check", 13., pr)))
                        })
                        .collect::<Vec<_>>()
                })
                .w_full()
                .h(px(list_h)),
            );
        }
        let tracks = e.tracks.clone();
        let v = self.v.clone();
        div()
            .occlude()
            .on_mouse_down_out(move |ev, _, cx| {
                // The trigger toggles the menu itself.
                if tracks
                    .borrow()
                    .get("font-trigger")
                    .is_some_and(|b| b.contains(&ev.position))
                {
                    return;
                }
                let _ = v.update(cx, |e, cx| {
                    e.font_open = false;
                    e.font_query.clear();
                    cx.notify();
                });
            })
            .child(posed(menu.opacity(k), 1., 0., -8. * (1. - k)))
            .into_any_element()
    }

    // ---- 版面 -------------------------------------------------------------------------------

    fn group(&self, kind: usize, title: &str, nums: &[Number], w: &mut Window, cx: &mut App) -> AnyElement {
        let mut col = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(self.heading(kind, title, None));
        for n in nums {
            col = col.child(self.slider(*n, w, cx));
        }
        col.into_any_element()
    }

    fn layout(&self, w: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        let e = self.e;
        let a = &e.draft;
        let focus = [
            (Focus::All, "全部"),
            (Focus::One, "1 行"),
            (Focus::Three, "3 行"),
            (Focus::Five, "5 行"),
        ];
        let fsel = focus
            .iter()
            .position(|x| x.0 == a.focus_line_count)
            .unwrap_or(0);
        let segs = focus
            .into_iter()
            .map(|(f, l)| Seg {
                id: format!("lyric-focus-{f:?}"),
                label: l,
                aria: format!("聚焦范围：{l}"),
                icon: None,
                cmd: Cmd::Focus(f),
            })
            .collect();
        let focus_block = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(self.heading(2, "聚焦", None))
            .child(self.lead("让视线停在当前句，其余歌词向后退。"))
            .child(self.segment("focus", "聚焦范围", self.inner, segs, fsel, w, cx))
            .child(self.slider(Number::Inactive, w, cx));
        vec![
            self.schematic(w, cx),
            self.group(0, "封面", &[Number::Cover, Number::Radius, Number::Gap], w, cx),
            self.group(
                1,
                "歌词区域",
                &[Number::Width, Number::Offset, Number::TranslationGap],
                w,
                cx,
            ),
            focus_block.into_any_element(),
        ]
    }

    /// A live miniature of the playing page: cover, gap and lyric column follow every slider.
    fn schematic(&self, w: &mut Window, cx: &mut App) -> AnyElement {
        let e = self.e;
        let p = &self.p;
        let a = &e.draft;
        let side = self.gl(
            "lyr-sc-side",
            40. + 30. * ((a.cover_size as f32 - 60.) / 50.).clamp(0., 1.),
            0.4,
            w,
            cx,
        );
        let rad = self.gl("lyr-sc-rad", (a.cover_radius as f32 / 64.).clamp(0., 1.), 0.4, w, cx);
        let gap = self.gl("lyr-sc-gap", a.cover_gap as f32 * 0.3, 0.4, w, cx);
        let wr = self.gl(
            "lyr-sc-w",
            ((a.lyrics_max_width as f32 - 420.) / 780.).clamp(0., 1.),
            0.4,
            w,
            cx,
        );
        let off = self.gl("lyr-sc-off", a.lyrics_offset_x as f32 / 400. * 18., 0.4, w, cx);
        let tg = self.gl("lyr-sc-tg", a.translation_spacing as f32 * 0.4, 0.4, w, cx);
        let inactive = self.gl("lyr-sc-in", a.inactive_opacity as f32 / 100., 0.4, w, cx);
        let dim = self.gl(
            "lyr-sc-one",
            if a.focus_line_count == Focus::One { 0.45 } else { 1. },
            0.4,
            w,
            cx,
        );
        let align = a.styles.for_format(self.ttml).get(Target::Active).align;
        let (primary, fg) = (p.primary, p.fg);
        let (on, clock, karaoke) = (self.mo.on, self.mo.clock, a.karaoke_enabled);
        let hgt = 150.;
        let cover_x = 20.;
        let art = canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                let o = (f32::from(b.origin.x), f32::from(b.origin.y));
                let bw = f32::from(b.size.width);
                let cy = f32::from(b.size.height) / 2.;
                let top_cover = cy - side / 2. - 6.;
                fill_polys(
                    w,
                    o,
                    &[rounded_rect(cover_x, top_cover, side, side, rad * side * 0.5)],
                    primary.alpha(0.9),
                );
                dot(
                    w,
                    o,
                    (cover_x + side * 0.7, top_cover + side * 0.3),
                    side * 0.12,
                    Hsla::white().alpha(0.22),
                );
                let x0 = cover_x + side + gap;
                let avail = (bw - 20. - x0).max(24.);
                let span = avail * (0.5 + 0.5 * wr);
                let place = |len: f32| match align {
                    Align::Left => x0 + off,
                    Align::Right => x0 + avail - len + off,
                    Align::Center => x0 + (avail - len) / 2. + off,
                };
                // (length, thickness, kind: 0 line / 1 current / 2 translation)
                let rows: [(f32, f32, u8); 5] = [
                    (0.78, 6., 0),
                    (0.62, 6., 0),
                    (0.94, 9., 1),
                    (0.7, 4., 2),
                    (0.56, 6., 0),
                ];
                let mut ys = [0f32; 5];
                let mut y = 0.;
                for (i, r) in rows.iter().enumerate() {
                    if i > 0 {
                        y += if r.2 == 2 { 9. + tg } else { 17. };
                    }
                    ys[i] = y;
                }
                let top = cy - y / 2. - 6.;
                let region = place(span);
                stroke_line(
                    w,
                    o,
                    &rounded_rect(region - 8., top - 12., span + 16., y + 24., 10.),
                    true,
                    1.,
                    fg.alpha(0.1),
                );
                let prog = if on {
                    ((clock % 2.6) / 2.).min(1.)
                } else {
                    0.6
                };
                for (i, (frac, th, kind)) in rows.iter().enumerate() {
                    let len = span * frac;
                    let x = place(len);
                    let yy = top + ys[i];
                    let r = th / 2.;
                    let color = match kind {
                        1 if karaoke => primary.alpha(0.42),
                        1 => primary,
                        2 => fg.alpha(0.28 * dim.max(0.6)),
                        _ => fg.alpha((0.16 + 0.34 * inactive) * dim),
                    };
                    fill_polys(w, o, &[capsule(x + r, x + len - r, yy, r)], color);
                    if *kind == 1 && karaoke {
                        let sweep = x + r + (len - th) * prog;
                        fill_polys(w, o, &[capsule(x + r, sweep, yy, r)], primary);
                    }
                }
                if gap > 2. {
                    let my = top_cover + side + 14.;
                    let c = fg.alpha(0.4);
                    stroke_line(w, o, &[(cover_x + side, my), (x0, my)], false, 1., c);
                    stroke_line(
                        w,
                        o,
                        &[(cover_x + side, my - 4.), (cover_x + side, my + 4.)],
                        false,
                        1.,
                        c,
                    );
                    stroke_line(w, o, &[(x0, my - 4.), (x0, my + 4.)], false, 1., c);
                }
            },
        )
        .absolute()
        .inset_0();
        let label_top = hgt / 2. - side / 2. - 6. + side + 20.;
        let label_x = cover_x + side + gap / 2.;
        div()
            .relative()
            .w_full()
            .h(px(hgt))
            .rounded(px(18.))
            .bg(p.subtle_bg)
            .overflow_hidden()
            .child(art)
            .child(
                div()
                    .absolute()
                    .left(px(label_x - 24.))
                    .w(px(48.))
                    .top(px(label_top))
                    .flex()
                    .justify_center()
                    .opacity(if gap > 2. { 1. } else { 0. })
                    .child(
                        figure(10.5, FontWeight::MEDIUM)
                            .text_color(p.fg_muted)
                            .child(format!("{}px", a.cover_gap.round() as i32)),
                    ),
            )
            .into_any_element()
    }

    // ---- 动效 -------------------------------------------------------------------------------

    fn motion(&self, w: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        let e = self.e;
        let a = &e.draft;
        let toggles = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(self.heading(0, "逐字与显示", None))
            .child(self.switch(
                "lyric-karaoke",
                "逐字高亮",
                "随演唱进度逐字点亮，需歌词含逐字时间",
                a.karaoke_enabled,
                Cmd::Karaoke,
                w,
                cx,
            ))
            .child(self.switch(
                "lyric-hide-past",
                "隐藏已唱歌词",
                "当前行之前的歌词逐渐淡出",
                a.hide_passed_lines,
                Cmd::Hide,
                w,
                cx,
            ));
        vec![
            self.demo(w, cx),
            toggles.into_any_element(),
            self.group(3, "滚动手感", &[Number::Scale, Number::Blur, Number::Cascade], w, cx),
        ]
    }

    /// Capsule lyrics scrolling on a loop, driven by the motion sliders.
    fn demo(&self, w: &mut Window, cx: &mut App) -> AnyElement {
        let e = self.e;
        let p = &self.p;
        let a = &e.draft;
        let scale = self.gl("lyr-dm-s", a.scale_intensity as f32 / 100., 0.4, w, cx);
        let blur = self.gl("lyr-dm-b", a.blur_intensity as f32 / 100., 0.4, w, cx);
        let cascade = self.gl("lyr-dm-c", a.cascade_speed as f32 / 100., 0.4, w, cx);
        let hide = self.gl("lyr-dm-h", if a.hide_passed_lines { 1. } else { 0. }, 0.4, w, cx);
        let (karaoke, primary, fg, on, clock) =
            (a.karaoke_enabled, p.primary, p.fg, self.mo.on, self.mo.clock);
        let art = canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                const PERIOD: f32 = 2.2;
                let o = (f32::from(b.origin.x), f32::from(b.origin.y));
                let bw = f32::from(b.size.width);
                let bh = f32::from(b.size.height);
                let cy = bh / 2.;
                let row_h = 26.;
                let (t, n) = if on {
                    (clock % PERIOD, (clock / PERIOD).floor())
                } else {
                    (1.6, 0.)
                };
                let stagger = 0.02 + 0.08 * (1. - cascade);
                let dur = 0.42 + 0.4 * (1. - cascade);
                for s in -3i32..=4 {
                    let m = n + s as f32;
                    let delay = (s + 2).clamp(0, 6) as f32 * stagger;
                    let k = cubic_io(((t - delay) / dur).clamp(0., 1.));
                    let y = cy + (s as f32 + 1. - k) * row_h;
                    let act = match s {
                        0 => k,
                        -1 => 1. - k,
                        _ => 0.,
                    };
                    let len = (bw - 64.) * (0.42 + 0.42 * hash(m + 7.)) * (1. + 0.12 * scale * act);
                    let th = 6. + 3. * act * (0.5 + 0.5 * scale);
                    let r = th / 2.;
                    let x0 = (bw - len) / 2.;
                    let x1 = x0 + len;
                    let edge = (1. - ((y - cy).abs() / (bh / 2.)).powi(2)).clamp(0., 1.);
                    let passed = match s {
                        -1 => k,
                        s if s < -1 => 1.,
                        _ => 0.,
                    };
                    let fade = 1. - hide * passed;
                    let base = (0.2 + 0.1 * (1. - blur)) * edge * fade;
                    if blur > 0.01 && act < 0.99 {
                        fill_polys(
                            w,
                            o,
                            &[capsule(x0 + r, x1 - r, y, r + 4. * blur)],
                            fg.alpha(0.05 * blur * edge * fade * (1. - act)),
                        );
                    }
                    let color = if s == 0 && karaoke {
                        mix(fg.alpha(base), primary.alpha(0.42), act)
                    } else {
                        mix(fg.alpha(base), primary, act * edge.max(0.6))
                    };
                    fill_polys(w, o, &[capsule(x0 + r, x1 - r, y, r)], color);
                    if s == 0 && karaoke && k >= 1. {
                        let prog =
                            ((t - delay - dur) / (PERIOD - delay - dur - 0.25).max(0.1)).clamp(0., 1.);
                        let xs = x0 + r + (len - th) * prog;
                        fill_polys(w, o, &[capsule(x0 + r, xs, y, r)], primary);
                    }
                }
            },
        )
        .absolute()
        .inset_0();
        div()
            .relative()
            .w_full()
            .h(px(140.))
            .rounded(px(18.))
            .bg(p.subtle_bg)
            .overflow_hidden()
            .child(art)
            .into_any_element()
    }

    // ---- footer ---------------------------------------------------------------------------

    fn footer(&self, w: &mut Window, cx: &mut App) -> gpui::Div {
        let e = self.e;
        let p = &self.p;
        let left: AnyElement = match e.chapter {
            Chapter::Text => self.chip(
                "lyric-reset-layer",
                "arrow-counter-clockwise",
                "恢复本层默认",
                Cmd::ResetLayer,
                w,
                cx,
            ),
            c => self
                .lead(match c {
                    Chapter::Presets => "点选即应用，所有改动都会自动保存",
                    Chapter::Layout => "双击滑杆可恢复该项默认值",
                    _ => "逐字高亮需要歌词带逐字时间",
                })
                .truncate()
                .into_any_element(),
        };
        let armed = e
            .confirm_reset
            .filter(|t| t.elapsed().as_secs_f32() < 3.);
        let ak = self.gl("lyr-reset-k", if armed.is_some() { 1. } else { 0. }, 0.26, w, cx);
        let (hs, hk) = self.hv("lyr-reset-h", w, cx);
        let ink = mix(mix(p.fg_muted, p.fg, hk), p.danger, ak);
        let bg = mix(mix(p.subtle_bg.alpha(0.), p.subtle_bg, hk), p.danger_soft, ak);
        let label = if armed.is_some() {
            "再点一次，恢复全部"
        } else {
            "恢复全部默认"
        };
        let pr = p.primary;
        let button = div()
            .id("lyric-reset-all")
            .role(Role::Button)
            .aria_label(label)
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .relative()
            .flex_none()
            .h(px(34.))
            .px(px(14.))
            .rounded_full()
            .flex()
            .items_center()
            .gap(px(7.))
            .bg(bg)
            .focus_visible(move |s| s.shadow(ring(pr)))
            .on_hover(track_hover(&hs))
            .on_click(on(&self.v, Cmd::ResetAll))
            .child(mark("lyric-reset-all"))
            .child(ph(
                if armed.is_some() {
                    "warning-circle"
                } else {
                    "arrow-counter-clockwise"
                },
                14.,
                ink,
            ))
            .child(hei(12.5, FontWeight::MEDIUM).text_color(ink).child(label))
            .when_some(armed, |d, t| {
                let left = (1. - t.elapsed().as_secs_f32() / 3.).clamp(0., 1.);
                d.child(
                    div()
                        .absolute()
                        .bottom(px(4.))
                        .left(px(14.))
                        .right(px(14.))
                        .h(px(2.))
                        .child(
                            div()
                                .h_full()
                                .w(relative(left))
                                .rounded_full()
                                .bg(p.danger),
                        ),
                )
            });
        div()
            .flex_none()
            .w_full()
            .h(px(64.))
            .px(px(PAD))
            .border_t_1()
            .border_color(p.card_border)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(div().flex_1().min_w_0().flex().child(left))
            .child(button)
    }
}

impl Render for Editor {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.first {
            self.first = false;
            self.previous = w.focused(cx);
            self.close_focus.focus(w, cx);
        }
        if std::mem::take(&mut self.want_name_focus) {
            self.name_focus.focus(w, cx);
        }
        if std::mem::take(&mut self.want_font_focus) {
            self.font_focus.focus(w, cx);
        }
        let p = ActiveThemeState::global(cx).palette.clone();
        if self.wash.0 != p.primary {
            self.wash = (p.primary, stage_wash(p.primary));
        }
        let on = !cx.reduce_motion();
        let clock = self.opened.elapsed().as_secs_f32();
        let vp = w.viewport_size();
        let mo = Mo {
            on,
            enter: if on { clock } else { 100. },
            clock,
            vh: f32::from(vp.height),
            want: Rc::new(Cell::new(false)),
        };
        let sw = f32::from(vp.width).min(440.);
        let ttml = self.page.read(cx).stage.is_ttml;
        let v = cx.weak_entity();
        let ui = Ui {
            e: &*self,
            p: p.clone(),
            v: v.clone(),
            mo: mo.clone(),
            inner: sw - 2. * PAD,
            ttml,
        };
        let beat = mo.beat(Some(mo.enter));
        let k_open = beat.out(0., 0.55);
        let k_close = self.closing.map_or(0., |t| {
            let x = (t.elapsed().as_secs_f32() / 0.2).min(1.);
            x * x * x
        });
        let k = k_open * (1. - k_close);
        let header = rise(ui.header(w, cx), beat.out(0.08, 0.5), 10.);
        let stage = rise(ui.stage(w, cx), beat.out(0.14, 0.6), 14.);
        let tabs = rise(ui.tabs(w, cx), beat.out(0.2, 0.5), 10.);
        let body = div()
            .id("lyric-customizer-scroll")
            .relative()
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(mark("lyric-editor-scroll"))
            .child(ui.body(w, cx));
        let footer = rise(ui.footer(w, cx), beat.out(0.3, 0.5), 8.);
        let black = gpui::black();
        let panel = div()
            .relative()
            .w(px(sw))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(p.app_bg)
            .border_r_1()
            .border_color(p.card_border)
            .text_color(p.fg)
            .font_family(twilight_ui::nova::hei())
            .shadow(vec![sh(
                black.alpha(if p.is_dark { 0.45 } else { 0.14 }),
                12.,
                0.,
                48.,
                0.,
            )])
            .occlude()
            .opacity(k)
            .child(mark("lyric-customizer-panel"))
            .child(header)
            .child(stage)
            .child(tabs)
            .child(body)
            .child(footer);
        let close = v.clone();
        let scrim = div()
            .absolute()
            .inset_0()
            .bg(linear_gradient(
                90.,
                linear_color_stop(black.alpha(0.22 * k), 0.),
                linear_color_stop(black.alpha(0.), 0.5),
            ))
            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                let _ = close.update(cx, |e, cx| e.cmd(Cmd::Close, w, cx));
                cx.stop_propagation();
            });
        if on {
            // The stage sings and breathes continuously while the drawer is open.
            w.request_animation_frame();
        }
        div()
            .id("lyric-customizer")
            .role(Role::Dialog)
            .aria_label("歌词个性化")
            .absolute()
            .inset_0()
            .occlude()
            .track_focus(&self.focus)
            .tab_group()
            .on_key_down(cx.listener(Self::key))
            .child(scrim)
            .child(posed(
                panel,
                1.,
                -36. * (1. - k_open) - 28. * k_close,
                0.,
            ))
    }
}
