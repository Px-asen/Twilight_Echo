//! Playing-page lyric appearance drawer. One draft owns the immediate page and
//! sample preview; the settings store receives the debounced appearance and the
//! (independently named) preset collection together.
mod profile;
use gpui::prelude::*;
use gpui::{
    AnyElement, Context, Div, Entity, FocusHandle, FontWeight, Hsla, KeyDownEvent, MouseButton,
    Render, ScrollHandle, Window, div, px, rgb, rgba,
};
use profile::*;
use std::{sync::Arc, time::Duration};
use twilight_core::TwilightRuntime;
use twilight_pages::playing_music::{
    self as pm, LyricsAlign as Align, LyricsAppearanceSettings as Appearance,
    LyricsBackgroundStyle as Bg, LyricsColorMode as Ink, LyricsFocusLineCount as Focus,
    LyricsFontFamily as Font, LyricsHighlightEffect as Mark, LyricsStyleTarget as Target,
    PlayingMusicView,
};
use twilight_ui::{ActiveThemeState, BohrInput, BohrPalette, BohrSlider};

#[derive(Clone, Debug)]
pub enum Signal {
    Close,
    RefreshLyrics,
}
#[derive(Clone)]
enum Cmd {
    Close,
    Target(Target),
    Apply(String),
    Delete(String),
    SavePreset,
    Name(String),
    ResetAll,
    ResetLayer,
    Number(Number, f64),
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
const FONTS: &[(Font, &str)] = &[
    (Font::Inherit, "跟随界面"),
    (Font::System, "系统默认"),
    (Font::Inter, "Inter / Roboto"),
    (Font::Lxgw, "霞鹜文楷"),
    (Font::Sarasa, "更纱黑体"),
    (Font::Comic, "Comic Sans"),
];
pub(super) struct Editor {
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
    fonts: Vec<String>,
    fonts_loaded: bool,
    status: Status,
    error: String,
    timer: Option<gpui::Task<()>>,
    dirty: bool,
    color_pending: bool,
    roman: bool,
    focus: FocusHandle,
    close_focus: FocusHandle,
    preview_surface: gpui::ImageSource,
    previous: Option<FocusHandle>,
    first: bool,
    scroll: ScrollHandle,
}
impl Editor {
    pub(super) fn new(
        page: Entity<PlayingMusicView>,
        runtime: Option<Arc<TwilightRuntime>>,
        signal: Arc<dyn Fn(Signal) + Send + Sync>,
        cx: &mut Context<Self>,
    ) -> Self {
        let profiles = runtime
            .as_ref()
            .map(|r| Profiles::read(r.app().settings().snapshot().lyrics_presets.as_ref()))
            .unwrap_or_default();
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
            fonts: vec![],
            fonts_loaded: false,
            status: Status::Idle,
            error: String::new(),
            timer: None,
            dirty: false,
            color_pending: false,
            roman,
            focus: cx.focus_handle(),
            close_focus: cx.focus_handle(),
            preview_surface: preview_wash(ActiveThemeState::global(cx).palette.primary),
            previous: None,
            first: true,
            scroll: ScrollHandle::new(),
        }
    }
    pub(super) fn save(&mut self) -> bool {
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
    fn cmd(&mut self, c: Cmd, w: &mut Window, cx: &mut Context<Self>) {
        let target = self.target;
        match c {
            Cmd::Close => {
                if self.save() {
                    self.page.update(cx, |p, _| {
                        p.stage.lyric_editor_resume = Some((self.target, self.name.clone()))
                    });
                    if let Some(f) = self.previous.take() {
                        f.focus(w, cx)
                    }
                    (self.signal)(Signal::Close)
                }
                cx.notify();
                return;
            }
            Cmd::Target(t) => {
                self.target = t;
                self.font_open = false;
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
                if self.font_open && !self.fonts_loaded {
                    self.fonts = w.text_system().all_font_names();
                    self.fonts.sort_by_cached_key(|s| s.to_lowercase());
                    self.fonts.dedup();
                    self.fonts_loaded = true;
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
                self.draft = Appearance::default();
                self.edit(true, cx);
                return;
            }
            Cmd::ResetLayer => {
                *self.draft.styles.get_mut(target) =
                    Appearance::default().styles.get(target).clone();
            }
            Cmd::Number(n, v) => n.set(&mut self.draft, target, v),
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
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        match e.keystroke.key.as_str() {
            "escape" => {
                if self.font_open {
                    self.font_open = false;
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
fn preview_wash(accent: Hsla) -> gpui::ImageSource {
    let c: gpui::Rgba = accent.into();
    let hex = format!(
        "#{:02x}{:02x}{:02x}",
        (c.r * 255.).round() as u8,
        (c.g * 255.).round() as u8,
        (c.b * 255.).round() as u8
    );
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="440" height="98" viewBox="0 0 440 98"><defs><linearGradient id="base" x1="0" x2="1" y1="0" y2="1" gradientUnits="objectBoundingBox"><stop stop-color="#0a1120"/><stop offset="1" stop-color="#040710"/></linearGradient><radialGradient id="light" gradientUnits="userSpaceOnUse" cx="352" cy="10" r="126"><stop stop-color="{hex}" stop-opacity=".26"/><stop offset="1" stop-color="{hex}" stop-opacity="0"/></radialGradient></defs><rect width="440" height="98" fill="url(#base)"/><rect width="440" height="98" fill="url(#light)"/></svg>"##
    );
    gpui::ImageSource::Image(Arc::new(gpui::Image::from_bytes(
        gpui::ImageFormat::Svg,
        svg.into_bytes(),
    )))
}
fn audit(id: String, d: Div) -> Div {
    d.relative().child(
        gpui::canvas(
            move |b, _, cx| twilight_ui::audit::record(id.clone(), vec![b], cx),
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0(),
    )
}
fn title(s: &str, p: &BohrPalette) -> Div {
    div()
        .text_size(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.fg)
        .child(s.to_owned())
}
fn hint(s: &str, p: &BohrPalette) -> Div {
    div()
        .text_size(px(12.))
        .text_color(p.fg_muted)
        .child(s.to_owned())
}
fn section(label: &str, head: Option<AnyElement>, p: &BohrPalette) -> Div {
    let mut h = div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .child(title(label, p));
    if let Some(x) = head {
        h = h.child(x);
    }
    div()
        .w_full()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(14.))
        .py(px(18.))
        .border_t_1()
        .border_color(p.card_border)
        .child(h)
}
fn hex(s: &str) -> Hsla {
    rgb(u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0xffffff)).into()
}
struct Ui<'a> {
    e: &'a Editor,
    p: BohrPalette,
    v: gpui::WeakEntity<Editor>,
}
impl Ui<'_> {
    fn btn(&self, id: impl Into<String>, label: &str, cmd: Cmd, selected: bool) -> AnyElement {
        let id = id.into();
        let text = label.to_owned();
        let v = self.v.clone();
        let p = &self.p;
        let segment = matches!(
            &cmd,
            Cmd::Align(_) | Cmd::Focus(_) | Cmd::Italic(_) | Cmd::Ink(_)
        );
        let grid = matches!(&cmd, Cmd::Surface(_) | Cmd::Highlight(_));
        let preset = matches!(&cmd, Cmd::Apply(_));
        let font_row = matches!(&cmd, Cmd::Font(..));
        let trigger = matches!(&cmd, Cmd::FontMenu);
        let close = matches!(&cmd, Cmd::Close);
        let foreground = if (grid || segment) && selected {
            p.on_accent
        } else if preset && selected {
            p.primary
        } else if (grid || segment) && !selected {
            p.fg_muted
        } else {
            p.fg
        };
        let bg = if (grid || segment) && selected {
            p.primary
        } else if selected {
            p.primary_soft
        } else if segment || font_row {
            Hsla::transparent_black()
        } else {
            p.card_bg
        };
        let mut key = div()
            .id(id.clone())
            .role(gpui::Role::Button)
            .aria_label(if close {
                "关闭歌词个性化".into()
            } else {
                text.clone()
            })
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .h(px(if close {
                40.
            } else if trigger || matches!(&cmd, Cmd::SyncSize | Cmd::SyncFont | Cmd::SavePreset) {
                38.
            } else {
                34.
            }))
            .px(px(if segment || grid { 4. } else { 10. }))
            .rounded(px(if preset {
                999.
            } else if close {
                12.
            } else {
                9.
            }))
            .when(!segment && !font_row, |d| {
                d.border_1().border_color(if selected {
                    p.primary_line
                } else {
                    p.card_border
                })
            })
            .bg(bg)
            .text_size(px(if close {
                23.
            } else if font_row {
                14.
            } else {
                12.
            }))
            .text_color(foreground)
            .when(!selected, |d| d.hover(|s| s.bg(p.hover_bg)))
            .focus(|s| s.border_2().border_color(p.primary));
        if close {
            key = key.track_focus(&self.e.close_focus).w(px(40.));
        }
        if trigger {
            key = key
                .justify_between()
                .aria_expanded(self.e.font_open)
                .child(text)
                .child("⌄");
        } else if font_row {
            key = key.justify_start().child(text);
        } else {
            key = key.child(text);
        }
        key = key.on_click(move |_, w, cx| {
            let _ = v.update(cx, |e, cx| e.cmd(cmd.clone(), w, cx));
        });
        let shell = div()
            .min_w_0()
            .when(segment || grid, |d| d.flex_1())
            .when(font_row, |d| d.w_full())
            .child(key);
        audit(id, shell).into_any_element()
    }
    fn link(&self, id: &str, label: &str, cmd: Cmd) -> AnyElement {
        let v = self.v.clone();
        audit(
            id.into(),
            div().child(
                div()
                    .id(id.to_string())
                    .role(gpui::Role::Button)
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .text_size(px(12.))
                    .text_color(self.p.primary)
                    .on_click(move |_, w, cx| {
                        let _ = v.update(cx, |e, cx| e.cmd(cmd.clone(), w, cx));
                    })
                    .child(label.to_string()),
            ),
        )
        .into_any_element()
    }
    fn field(&self, n: Number) -> AnyElement {
        let (key, label, min, max, step, unit) = n.spec();
        let val = n.get(&self.e.draft, self.e.target);
        let v = self.v.clone();
        let value = if step < 1. {
            format!("{val:.2}{unit}")
        } else {
            format!("{val:.0}{unit}")
        };
        let mut slider = div().w_full().child(
            BohrSlider::new(format!("lyric-range-{key}"), val, min, max)
                .colors(self.p.primary, rgb(0xefefef).into(), self.p.primary)
                .step(step)
                .on_change(move |number, _, w, cx| {
                    let _ = v.update(cx, |e, cx| e.cmd(Cmd::Number(n, number), w, cx));
                }),
        );
        let v = self.v.clone();
        slider = slider.child(
            div().absolute().inset_0().child(
                gpui::canvas(
                    move |b, _, cx| {
                        twilight_ui::audit::record(format!("lyric-slider-{key}"), vec![b], cx)
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            ),
        );
        let f = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(3.))
                    .child(hint(label, &self.p))
                    .child(div().text_size(px(12.)).text_color(self.p.fg).child(value)),
            )
            .child(
                div()
                    .id(format!("lyric-key-{key}"))
                    .relative()
                    .focusable()
                    .tab_stop(true)
                    .on_key_down(move |ev, w, cx| {
                        let delta = match ev.keystroke.key.as_str() {
                            "left" | "down" => -step,
                            "right" | "up" => step,
                            _ => return,
                        };
                        let _ = v.update(cx, |e, cx| {
                            e.cmd(Cmd::Number(n, n.get(&e.draft, e.target) + delta), w, cx)
                        });
                        cx.stop_propagation();
                    })
                    .child(slider),
            );
        f.into_any_element()
    }
    fn grid(&self, fields: Vec<AnyElement>) -> Div {
        let mut grid = div().w_full().flex().flex_col().gap(px(14.));
        let mut it = fields.into_iter();
        while let Some(a) = it.next() {
            let mut r = div()
                .w_full()
                .flex()
                .items_end()
                .gap(px(18.))
                .child(div().flex_1().min_w_0().child(a));
            r = r.child(div().flex_1().min_w_0().children(it.next()));
            grid = grid.child(r);
        }
        grid
    }
    fn options(&self, label: &str, choices: Vec<AnyElement>) -> Div {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(hint(label, &self.p))
            .child(
                div()
                    .w_full()
                    .p(px(3.))
                    .rounded(px(11.))
                    .border_1()
                    .border_color(self.p.card_border)
                    .bg(self.p.card_bg)
                    .flex()
                    .children(choices),
            )
    }
    fn color(&self, id: &str, label: &str, field: Color) -> Div {
        let value = field.value(self.e.draft.styles.get(self.e.target));
        let v = self.v.clone();
        div()
            .w_full()
            .flex()
            .justify_between()
            .items_center()
            .child(hint(label, &self.p))
            .child(audit(
                id.into(),
                div().child(
                    div()
                        .id(id.to_owned())
                        .focusable()
                        .tab_stop(true)
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .on_click(move |_, w, cx| {
                            let _ = v.update(cx, |e, cx| e.cmd(Cmd::Color(field), w, cx));
                        })
                        .child(
                            div()
                                .w(px(42.))
                                .h(px(32.))
                                .p(px(4.))
                                .rounded(px(8.))
                                .border_1()
                                .border_color(self.p.card_border)
                                .child(div().size_full().bg(hex(value))),
                        )
                        .child(hint(value, &self.p)),
                ),
            ))
    }
    fn presets(&self) -> Div {
        let e = self.e;
        let mut chips = div().w_full().flex().flex_wrap().gap(px(7.));
        for p in BUILTINS.iter().chain(&e.profiles.custom) {
            let mut chip = div().flex().items_center().gap(px(2.)).child(self.btn(
                format!("lyric-preset-{}", p.id),
                &p.name,
                Cmd::Apply(p.id.clone()),
                p.id == e.profiles.active_id,
            ));
            if !p.builtin {
                let id = p.id.clone();
                let key = format!("lyric-preset-{id}");
                let delete = format!("lyric-remove-{id}");
                let v = self.v.clone();
                let remove = self.v.clone();
                let apply_id = id.clone();
                let selected = e.profiles.active_id == id;
                chip = div()
                    .flex()
                    .h(px(34.))
                    .items_center()
                    .gap(px(6.))
                    .px(px(10.))
                    .rounded_full()
                    .border_1()
                    .border_color(if selected {
                        self.p.primary_line
                    } else {
                        self.p.card_border
                    })
                    .bg(if selected {
                        self.p.primary_soft
                    } else {
                        self.p.card_bg
                    })
                    .child(audit(
                        key.clone(),
                        div().child(
                            div()
                                .id(key)
                                .focusable()
                                .tab_stop(true)
                                .cursor_pointer()
                                .text_size(px(12.))
                                .text_color(if selected { self.p.primary } else { self.p.fg })
                                .on_click(move |_, w, cx| {
                                    let _ = v.update(cx, |e, cx| {
                                        e.cmd(Cmd::Apply(apply_id.clone()), w, cx)
                                    });
                                })
                                .child(p.name.clone()),
                        ),
                    ))
                    .child(audit(
                        delete.clone(),
                        div().child(
                            div()
                                .id(delete)
                                .role(gpui::Role::Button)
                                .aria_label(format!("删除方案 {}", p.name))
                                .focusable()
                                .tab_stop(true)
                                .cursor_pointer()
                                .on_click(move |_, w, cx| {
                                    let _ = remove
                                        .update(cx, |e, cx| e.cmd(Cmd::Delete(id.clone()), w, cx));
                                })
                                .child(twilight_ui::icons::prime_icon(
                                    "trash",
                                    px(11.),
                                    self.p.fg_muted,
                                )),
                        ),
                    ));
            }
            chips = chips.child(chip);
        }
        let v = self.v.clone();
        let enter = self.v.clone();
        let can = !e.name.trim().is_empty() && e.profiles.custom.len() < MAX_CUSTOM;
        section("外观方案", None, &self.p)
            .child(chips)
            .child(
                div()
                    .w_full()
                    .flex()
                    .gap(px(8.))
                    .child(
                        div().flex_1().min_w_0().child(audit(
                            "lyric-name-field".into(),
                            div().child(
                                BohrInput::new("lyric-preset-name", e.name.clone())
                                    .disabled(e.profiles.custom.len() >= MAX_CUSTOM)
                                    .placeholder("方案名称")
                                    .on_change(move |s, w, cx| {
                                        let _ = v.update(cx, |e, cx| e.cmd(Cmd::Name(s), w, cx));
                                    })
                                    .on_submit(move |_, w, cx| {
                                        let _ =
                                            enter.update(cx, |e, cx| e.cmd(Cmd::SavePreset, w, cx));
                                    }),
                            ),
                        )),
                    )
                    .child(if can {
                        self.btn("lyric-save-preset", "存为方案", Cmd::SavePreset, false)
                    } else {
                        div()
                            .opacity(0.45)
                            .px(px(12.))
                            .py(px(8.))
                            .rounded(px(9.))
                            .bg(self.p.card_bg)
                            .child(hint("存为方案", &self.p))
                            .into_any_element()
                    }),
            )
            .when(e.profiles.custom.len() >= MAX_CUSTOM, |d| {
                d.child(hint("自定义方案已达上限，请先删除一个。", &self.p))
            })
    }
    fn fonts(&self, ttml: bool) -> Div {
        let e = self.e;
        let s = e.draft.styles.get(e.target);
        let font = if s.font_family == Font::Custom {
            if s.custom_font_family.is_empty() {
                "自定义字体名"
            } else {
                s.custom_font_family.as_str()
            }
        } else {
            FONTS
                .iter()
                .find(|f| f.0 == s.font_family)
                .map_or("跟随界面", |f| f.1)
        };
        let mut d = section(
            "字体与排版",
            Some(self.link("lyric-reset-layer", "恢复本项默认", Cmd::ResetLayer)),
            &self.p,
        )
        .child(hint("字体", &self.p))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().flex_1().child(self.btn(
                    "lyric-font-menu",
                    font,
                    Cmd::FontMenu,
                    e.font_open,
                )))
                .child(self.btn("lyric-sync-font", "同步到全部", Cmd::SyncFont, false)),
        );
        if e.font_open {
            let v = self.v.clone();
            let q = e.font_query.to_lowercase();
            let mut menu = div()
                .w_full()
                .p(px(8.))
                .bg(self.p.subtle_bg)
                .rounded(px(10.))
                .child(
                    BohrInput::new("lyric-font-search", e.font_query.clone())
                        .placeholder("搜索字体")
                        .on_change(move |s, w, cx| {
                            let _ = v.update(cx, |e, cx| e.cmd(Cmd::SearchFont(s), w, cx));
                        }),
                );
            let mut found = div()
                .id("lyric-font-list")
                .max_h(px(208.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(4.))
                .child(hint("内置", &self.p));
            for (i, (f, name)) in FONTS
                .iter()
                .enumerate()
                .filter(|(_, (_, n))| q.is_empty() || n.to_lowercase().contains(&q))
            {
                found = found.child(self.btn(
                    format!("lyric-font-builtin-{i}"),
                    name,
                    Cmd::Font(*f, String::new()),
                    s.font_family == *f,
                ))
            }
            let count = e
                .fonts
                .iter()
                .filter(|n| q.is_empty() || n.to_lowercase().contains(&q))
                .count();
            found = found.child(
                div()
                    .w_full()
                    .px(px(8.))
                    .mt(px(8.))
                    .flex()
                    .justify_between()
                    .child(hint("本机字体", &self.p))
                    .child(hint(
                        if count == 0 {
                            "无匹配".into()
                        } else {
                            count.to_string()
                        }
                        .as_str(),
                        &self.p,
                    )),
            );
            for (i, name) in e
                .fonts
                .iter()
                .enumerate()
                .filter(|(_, n)| q.is_empty() || n.to_lowercase().contains(&q))
            {
                found = found.child(self.btn(
                    format!("lyric-font-local-{i}"),
                    name,
                    Cmd::Font(Font::Custom, name.clone()),
                    s.custom_font_family == *name,
                ));
            }
            menu = menu.child(found);
            // Anchor to the font trigger, without pushing every following range down.
            let v = self.v.clone();
            d = d.child(
                div().w_full().h_0().child(
                    gpui::deferred(
                        gpui::anchored()
                            .snap_to_window()
                            .anchor(gpui::Anchor::TopLeft)
                            .child(
                                div()
                                    .w(px(406.))
                                    .max_w_full()
                                    .occlude()
                                    .on_mouse_down_out(move |_, _, cx| {
                                        let _ = v.update(cx, |e, cx| {
                                            e.font_open = false;
                                            cx.notify();
                                        });
                                    })
                                    .child(menu),
                            ),
                    )
                    .with_priority(10),
                ),
            );
        }
        if s.font_family == Font::Custom {
            let v = self.v.clone();
            d = d.child(hint("本机字体名称", &self.p)).child(
                BohrInput::new("lyric-custom-font", s.custom_font_family.clone())
                    .placeholder("输入字体名称")
                    .on_change(move |s, w, cx| {
                        let _ = v.update(cx, |e, cx| e.cmd(Cmd::CustomName(s), w, cx));
                    }),
            );
            if e.fonts_loaded
                && !s.custom_font_family.trim().is_empty()
                && !e
                    .fonts
                    .iter()
                    .any(|n| n.eq_ignore_ascii_case(&s.custom_font_family))
            {
                d = d.child(hint("系统中未找到该字体，歌词会回退到界面字体。", &self.p));
            }
        }
        let align = if ttml && s.align == Align::Right {
            Align::Center
        } else {
            s.align
        };
        let align_buttons = [
            (Align::Left, "左"),
            (Align::Center, "中"),
            (Align::Right, "右"),
        ]
        .into_iter()
        .filter(|(a, _)| !ttml || *a != Align::Right)
        .map(|(a, n)| self.btn(format!("lyric-align-{a:?}"), n, Cmd::Align(a), align == a))
        .collect();
        d.child(self.grid(vec![
            self.field(Number::Size),
            self.btn("lyric-sync-size", "同步到全部", Cmd::SyncSize, false),
            self.field(Number::Weight),
            self.field(Number::Leading),
            self.field(Number::Opacity),
            self.field(Number::Tracking),
        ]))
        .child(self.options(
            "字形",
            vec![
                self.btn("lyric-upright", "常规", Cmd::Italic(false), !s.italic),
                self.btn("lyric-italic", "斜体", Cmd::Italic(true), s.italic),
            ],
        ))
        .child(self.options("对齐方式", align_buttons))
    }
    fn rest(&self) -> Vec<Div> {
        let e = self.e;
        let a = &e.draft;
        let s = a.styles.get(e.target);
        let mut ink = section("文字颜色", None, &self.p).child(self.options(
            "颜色来源",
            vec![
                self.btn(
                    "lyric-ink-theme",
                    "跟随主题",
                    Cmd::Ink(Ink::Theme),
                    s.color_mode == Ink::Theme,
                ),
                self.btn(
                    "lyric-ink-custom",
                    "自定义",
                    Cmd::Ink(Ink::Custom),
                    s.color_mode == Ink::Custom,
                ),
            ],
        ));
        if s.color_mode == Ink::Custom {
            ink = ink.child(self.color("lyric-text-color", "文字颜色", Color::Text));
        }
        let mut bg = section("背景样式", None, &self.p).child(
            div().flex().flex_wrap().gap(px(6.)).children(
                [
                    (Bg::None, "无背景"),
                    (Bg::Solid, "纯色"),
                    (Bg::Glass, "磨砂"),
                    (Bg::Gradient, "渐变"),
                ]
                .into_iter()
                .map(|(v, n)| {
                    self.btn(
                        format!("lyric-bg-{v:?}"),
                        n,
                        Cmd::Surface(v),
                        s.background_style == v,
                    )
                }),
            ),
        );
        if s.background_style != Bg::None {
            bg = bg
                .child(self.color("lyric-bg-color", "背景颜色", Color::Surface))
                .child(self.field(Number::BgOpacity));
        }
        let mut mark = section("高亮效果", None, &self.p).child(
            div().flex().flex_wrap().gap(px(6.)).children(
                [
                    (Mark::None, "无"),
                    (Mark::Shadow, "阴影"),
                    (Mark::Glow, "柔光"),
                    (Mark::Outline, "描边"),
                ]
                .into_iter()
                .map(|(v, n)| {
                    self.btn(
                        format!("lyric-effect-{v:?}"),
                        n,
                        Cmd::Highlight(v),
                        s.highlight_effect == v,
                    )
                }),
            ),
        );
        if s.highlight_effect != Mark::None {
            mark = mark
                .child(self.color("lyric-effect-color", "效果颜色", Color::Highlight))
                .child(self.field(Number::Highlight));
        }
        let mut behavior = section("显示行为", None, &self.p)
            .child(self.field(Number::Inactive))
            .child(
                self.options(
                    "聚焦范围",
                    [
                        (Focus::All, "全部"),
                        (Focus::One, "1行"),
                        (Focus::Three, "3行"),
                        (Focus::Five, "5行"),
                    ]
                    .into_iter()
                    .map(|(f, n)| {
                        self.btn(
                            format!("lyric-focus-{f:?}"),
                            n,
                            Cmd::Focus(f),
                            a.focus_line_count == f,
                        )
                    })
                    .collect(),
                ),
            );
        for (id, label, help, cmd, on) in [
            (
                "lyric-karaoke",
                "逐字高亮",
                "仅在歌词含逐字时间戳时生效",
                Cmd::Karaoke,
                a.karaoke_enabled,
            ),
            (
                "lyric-hide-past",
                "隐藏已唱歌词",
                "播放时淡出当前行之前的内容",
                Cmd::Hide,
                a.hide_passed_lines,
            ),
            (
                "lyric-romanization",
                "显示罗马音",
                "独立显示或隐藏歌词中的音译层",
                Cmd::Roman,
                e.roman,
            ),
        ] {
            let v = self.v.clone();
            behavior = behavior.child(audit(
                id.into(),
                div().w_full().child(
                    div()
                        .id(id)
                        .role(gpui::Role::Button)
                        .aria_label(label)
                        .focusable()
                        .tab_stop(true)
                        .cursor_pointer()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(px(13.))
                        .py(px(12.))
                        .rounded(px(12.))
                        .bg(self.p.card_bg)
                        .border_1()
                        .border_color(self.p.card_border)
                        .on_click(move |_, w, cx| {
                            let _ = v.update(cx, |e, cx| e.cmd(cmd.clone(), w, cx));
                        })
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(3.))
                                .child(title(label, &self.p))
                                .child(hint(help, &self.p)),
                        )
                        .child(
                            div()
                                .text_size(px(17.))
                                .text_color(if on { self.p.primary } else { self.p.fg_muted })
                                .child(if on { "☑" } else { "○" }),
                        ),
                ),
            ));
        }
        vec![
            ink,
            bg,
            mark,
            behavior,
            section("布局与几何", None, &self.p).child(
                self.grid(
                    [
                        Number::Gap,
                        Number::Width,
                        Number::Offset,
                        Number::Cover,
                        Number::Radius,
                        Number::TranslationGap,
                    ]
                    .into_iter()
                    .map(|n| self.field(n))
                    .collect(),
                ),
            ),
            section("动效", None, &self.p).child(
                self.grid(
                    [Number::Scale, Number::Blur, Number::Cascade]
                        .into_iter()
                        .map(|n| self.field(n))
                        .collect(),
                ),
            ),
        ]
    }
}
impl Render for Editor {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.first {
            self.first = false;
            self.previous = w.focused(cx);
            self.close_focus.focus(w, cx);
        }
        let p = ActiveThemeState::global(cx).palette.clone();
        let v = cx.weak_entity();
        let sw = f32::from(w.viewport_size().width).min(460.);
        let ui = Ui {
            p: p.clone(),
            e: self,
            v: v.clone(),
        };
        let head=div().w_full().flex_none().px(px(24.)).pt(px(24.)).pb(px(18.)).flex().items_start().justify_between().gap(px(20.)).child(div().flex_1().min_w_0().child(div().text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(p.primary).child("歌词外观")).child(div().mt(px(5.)).text_size(px(24.)).line_height(px(31.)).font_weight(FontWeight::BOLD).child("歌词个性化")).child(div().mt(px(4.)).text_size(px(13.)).line_height(px(20.8)).text_color(p.fg_muted).child("分别调整普通、当前、附属、翻译与罗马音歌词，所有更改实时应用并自动保存。"))).child(ui.btn("lyric-close","×",Cmd::Close,false));
        let status = match self.status {
            Status::Idle => "实时预览",
            Status::Pending => "保存中…",
            Status::Saved => "已保存",
            Status::Error => "保存失败",
        };
        let mut bar = div()
            .w_full()
            .flex_none()
            .px(px(24.))
            .py(px(9.))
            .border_y_1()
            .border_color(p.card_border)
            .flex()
            .justify_between()
            .items_center()
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(match self.status {
                        Status::Saved => p.success,
                        Status::Error => p.danger,
                        _ => p.fg_muted,
                    })
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(twilight_ui::icons::prime_icon(
                        match self.status {
                            Status::Idle => "eye",
                            Status::Saved => "check-circle",
                            Status::Pending => "clock",
                            Status::Error => "exclamation-circle",
                        },
                        px(12.),
                        p.fg_muted,
                    ))
                    .child(status),
            )
            .child(ui.link("lyric-reset-all", "恢复全部默认", Cmd::ResetAll));
        if self.status == Status::Error && !self.error.is_empty() {
            bar = bar.child(hint(&self.error, &p))
        }
        let cols = if sw >= 410. {
            3
        } else if sw >= 296. {
            2
        } else {
            1
        };
        let tabs = div()
            .flex_none()
            .w_full()
            .grid()
            .grid_cols(cols)
            .gap(px(8.))
            .px(px(24.))
            .py(px(16.))
            .children(TARGETS.iter().map(|(target, id, label, help)| {
                let key = format!("lyric-target-{id}");
                let selected = self.target == *target;
                let v = v.clone();
                let t = *target;
                audit(
                    key.clone(),
                    div().min_w_0().child(
                        div()
                            .id(key)
                            .role(gpui::Role::Tab)
                            .aria_label(*label)
                            .aria_selected(selected)
                            .w_full()
                            .focusable()
                            .tab_stop(true)
                            .cursor_pointer()
                            .border_1()
                            .border_color(if selected {
                                p.primary_line
                            } else {
                                p.card_border
                            })
                            .rounded(px(12.))
                            .bg(if selected { p.primary_soft } else { p.card_bg })
                            .px(px(10.))
                            .py(px(11.))
                            .on_click(move |_, w, cx| {
                                let _ = v.update(cx, |e, cx| e.cmd(Cmd::Target(t), w, cx));
                            })
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .line_height(px(18.2))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(if selected { p.fg } else { p.fg_muted })
                                    .child(*label),
                            )
                            .child(
                                div()
                                    .mt(px(3.))
                                    .text_size(px(10.))
                                    .line_height(px(12.))
                                    .text_color(if selected { p.fg } else { p.fg_muted })
                                    .truncate()
                                    .child(*help),
                            ),
                    ),
                )
            }));
        let mut preview = div()
            .mx(px(24.))
            .mb(px(16.))
            .relative()
            .px(px(16.))
            .py(px(16.))
            .border_1()
            .border_color(p.card_border)
            .min_h_0()
            .flex_shrink_1()
            .overflow_hidden()
            .rounded(px(14.))
            .child(
                gpui::img(self.preview_surface.clone())
                    .rounded(px(14.))
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(gpui::ObjectFit::Fill),
            )
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(rgba(0xffffff88))
                    .child("实时预览"),
            );
        let samples = [
            (Target::Normal, "在暮色里听见回声"),
            (Target::Translation, "I hear an echo in the twilight"),
            (Target::Active, "此刻旋律正穿过夜色"),
            (Target::Translation, "The melody is crossing the night"),
            (Target::Harmony, "I'll see you again"),
            (Target::Romanization, "cǐ kè xuán lǜ zhèng chuān guò yè sè"),
        ];
        let preview_styles = self
            .draft
            .styles
            .for_format(self.page.read(cx).stage.is_ttml);
        for (i, (t, text)) in samples.into_iter().enumerate() {
            preview = preview.child(
                div()
                    .when(i == 0, |v| v.mt(px(12.)))
                    .px(px(9.))
                    .py(px(5.))
                    .child(pm::lyric_styled_label(
                        format!(
                            "preview-{i}-{}",
                            if t == Target::Active {
                                "active"
                            } else {
                                "layer"
                            }
                        ),
                        text,
                        preview_styles.get(t),
                        Hsla::white(),
                        t == Target::Active,
                    )),
            );
        }
        let body = audit("lyric-editor-scroll".into(), div())
            .id("lyric-customizer-scroll")
            .w_full()
            .flex_shrink_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(px(24.))
            .pb(px(28.))
            .child(ui.presets())
            .child(ui.fonts(self.page.read(cx).stage.is_ttml))
            .children(ui.rest());
        let drawer = audit(
            "lyric-customizer-panel".into(),
            div()
                .w(px(sw))
                .h_full()
                .flex_none()
                .flex()
                .flex_col()
                .bg(p.app_bg)
                .border_r_1()
                .border_color(p.card_border)
                .text_color(p.fg)
                .shadow_xl()
                .child(head)
                .child(bar)
                .child(tabs)
                .child(preview)
                .child(body),
        );
        let v = cx.weak_entity();
        div()
            .id("lyric-customizer")
            .role(gpui::Role::Dialog)
            .aria_label("歌词个性化")
            .absolute()
            .inset_0()
            .occlude()
            .track_focus(&self.focus)
            .tab_group()
            .on_key_down(cx.listener(Self::key))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                        let _ = v.update(cx, |e, cx| e.cmd(Cmd::Close, w, cx));
                        cx.stop_propagation();
                    }),
            )
            .child(drawer.occlude())
    }
}
