//! Single-line settings editor with a draft and commit-on-blur/Enter semantics.
//! Native text services own printable input, including Windows IME composition.

use gpui::prelude::*;
use gpui::{
    App, Bounds, ClipboardItem, Context, ElementId, ElementInputHandler, EntityInputHandler,
    FocusHandle, KeyDownEvent, MouseButton, Pixels, Point, Render, ShapedLine, Subscription,
    TextAlign, TextRun, UTF16Selection, Window, canvas, div, fill, point, px, rgb, size,
};
use std::{collections::VecDeque, ops::Range, rc::Rc};

#[path = "wrapped_editor.rs"]
mod wrapped;
use wrapped::Wrapped;

use unicode_segmentation::UnicodeSegmentation;
type Commit = Rc<dyn Fn(String, &mut Window, &mut App)>;

#[derive(Clone, Copy)]
pub(crate) struct InputTextStyle {
    pub placeholder: gpui::Hsla,
    pub selection: gpui::Hsla,
    pub selected_foreground: gpui::Hsla,
    pub caret: gpui::Hsla,
}
fn selected_runs(run: &TextRun, selection: Option<(Range<usize>, gpui::Hsla)>) -> Vec<TextRun> {
    let Some((range, color)) = selection.filter(|(r, _)| !r.is_empty()) else { return vec![run.clone()]; };
    let start = range.start.min(run.len);
    let end = range.end.min(run.len).max(start);
    [(0..start,run.color),(start..end,color),(end..run.len,run.color)].into_iter()
        .filter(|(r,_)|!r.is_empty()).map(|(r,color)|TextRun{len:r.len(),color,..run.clone()}).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompositionEvent {
    Started,
    Updated(String),
    Ended(String),
}
pub type CompositionCallback = Rc<dyn Fn(CompositionEvent, &mut Window, &mut App)>;

#[derive(Default)]
struct CompositionState {
    active: bool,
    text: Option<String>,
}
impl CompositionState {
    fn update(&mut self, marked: bool) -> Option<bool> {
        if self.active == marked {
            return None;
        }
        self.active = marked;
        self.text = None;
        Some(marked)
    }

    fn update_text(&mut self, text: &str) -> bool {
        if !self.active || self.text.as_deref() == Some(text) {
            return false;
        }
        self.text = Some(text.into());
        true
    }
}

#[derive(Default)]
struct SettingsInputFocus(Vec<gpui::WeakFocusHandle>);
impl gpui::Global for SettingsInputFocus {}

pub fn is_editing(window: &Window, cx: &App) -> bool {
    cx.try_global::<SettingsInputFocus>().is_some_and(|inputs| {
        inputs
            .0
            .iter()
            .filter_map(|focus| focus.upgrade())
            .any(|focus| focus.is_focused(window))
    })
}

#[derive(Default)]
struct KeyOwners(Vec<gpui::WeakFocusHandle>);
impl gpui::Global for KeyOwners {}

/// Marks a focus target that reads plain keys without being a text field, such as a
/// shortcut recorder or an embedded web page.
pub fn own_plain_keys(focus: &FocusHandle, cx: &mut App) {
    let owners = cx.default_global::<KeyOwners>();
    owners.0.retain(|focus| focus.upgrade().is_some());
    let focus = focus.downgrade();
    if !owners.0.contains(&focus) {
        owners.0.push(focus);
    }
}

/// Whether plain keys, Space included, belong to the focused element.
pub fn takes_plain_keys(window: &Window, cx: &App) -> bool {
    is_editing(window, cx)
        || cx.try_global::<KeyOwners>().is_some_and(|owners| {
            owners
                .0
                .iter()
                .filter_map(|focus| focus.upgrade())
                .any(|focus| focus.is_focused(window))
        })
}

struct Draft {
    multiline: bool,
    undo: Vec<(String, Range<usize>, bool)>,
    redo: Vec<(String, Range<usize>, bool)>,
    max_utf16: usize,
    text: String,
    selection: Range<usize>, // UTF-8, converted only at the native input boundary.
    marked: Option<Range<usize>>,
    reversed: bool,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            multiline: false,
            undo: Vec::new(),
            redo: Vec::new(),
            max_utf16: 32,
            text: String::new(),
            selection: 0..0,
            marked: None,
            reversed: false,
        }
    }
}

impl Draft {
    fn byte_offset(&self, utf16: usize) -> usize {
        let mut count = 0;
        for (byte, ch) in self.text.char_indices() {
            if count + ch.len_utf16() > utf16 {
                return byte;
            }
            count += ch.len_utf16();
        }
        self.text.len()
    }

    fn native_range(&self, bytes: Range<usize>) -> Range<usize> {
        self.text[..bytes.start].encode_utf16().count()
            ..self.text[..bytes.end].encode_utf16().count()
    }

    fn byte_range(&self, native: Range<usize>) -> Range<usize> {
        let start = self.byte_offset(native.start);
        start..self.byte_offset(native.end).max(start)
    }

    fn replace(&mut self, range: Range<usize>, text: &str) -> Range<usize> {
        // HTML maxlength counts UTF-16 code units, not bytes/scalars.
        let remaining = self.max_utf16.saturating_sub(
            self.text[..range.start].encode_utf16().count()
                + self.text[range.end..].encode_utf16().count(),
        );
        let normalized;
        let text = if self.multiline && text.contains('\r') {
            normalized = text.replace("\r\n", "\n").replace('\r', "\n");
            &normalized
        } else {
            text
        };
        let mut used = 0;
        let text: String = text
            .chars()
            .filter(|c| {
                if self.multiline {
                    *c != '\0'
                } else {
                    !matches!(c, '\r' | '\n' | '\t')
                }
            })
            .take_while(|ch| {
                used += ch.len_utf16();
                used <= remaining
            })
            .collect();
        let inserted = range.start..range.start + text.len();
        if self.multiline && self.marked.is_none() && self.text[range.clone()] != text {
            self.undo
                .push((self.text.clone(), self.selection.clone(), self.reversed));
            if self.undo.len() > 64 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        self.text.replace_range(range, &text);
        self.selection = inserted.end..inserted.end;
        self.reversed = false;
        inserted
    }

    fn next_boundary(&self, at: usize, right: bool, word: bool) -> usize {
        if word {
            if right {
                self.text[at..]
                    .unicode_word_indices()
                    .next()
                    .map_or(self.text.len(), |(n, s)| at + n + s.len())
            } else {
                self.text[..at]
                    .unicode_word_indices()
                    .next_back()
                    .map_or(0, |(n, _)| n)
            }
        } else if right {
            self.text[at..]
                .graphemes(true)
                .next()
                .map_or(at, |s| at + s.len())
        } else {
            self.text[..at]
                .grapheme_indices(true)
                .next_back()
                .map_or(0, |(n, _)| n)
        }
    }
    fn word_at(&self, at: usize) -> Range<usize> {
        self.text
            .split_word_bound_indices()
            .find(|(n, s)| *n <= at && at < n + s.len())
            .map_or(at..at, |(n, s)| n..n + s.len())
    }
    fn cursor(&self) -> usize {
        if self.reversed {
            self.selection.start
        } else {
            self.selection.end
        }
    }
    fn select_to(&mut self, anchor: usize, cursor: usize) {
        self.selection = anchor.min(cursor)..anchor.max(cursor);
        self.reversed = cursor < anchor;
    }

    fn display_index(&self, index: usize, masked: bool) -> usize {
        if masked {
            self.text[..index].chars().count() * '•'.len_utf8()
        } else {
            index
        }
    }

    fn source_index(&self, index: usize, masked: bool) -> usize {
        if masked {
            self.text
                .char_indices()
                .nth(index / '•'.len_utf8())
                .map_or(self.text.len(), |(byte, _)| byte)
        } else {
            index.min(self.text.len())
        }
    }

    fn clipboard_text(&self, masked: bool) -> Option<String> {
        (!masked && !self.selection.is_empty()).then(|| self.text[self.selection.clone()].into())
    }
}

/// Model callbacks can acknowledge an earlier keystroke after newer native input arrived.
#[derive(Default)]
struct InputEchoes(VecDeque<String>);

impl InputEchoes {
    fn acknowledge(&mut self, value: &str) -> bool {
        if let Some(index) = self.0.iter().position(|pending| pending == value) {
            self.0.drain(..=index);
            true
        } else {
            self.0.clear();
            false
        }
    }
}

/// Inline mode is used by ordinary inputs; settings drafts keep commit-on-blur semantics.
#[derive(Clone)]
pub struct InlineInputOptions {
    pub placeholder: String,
    pub masked: bool,
    pub disabled: bool,
    pub font_size: f32,
}

pub struct SettingsTextInput {
    id: String,
    focus: FocusHandle,
    draft: Draft,
    external: String,
    submitted: String,
    commit_on_blur: bool,
    read_only:bool,
    field_width: f32,
    numeric: Option<(u32, u32)>,
    range: Option<(f64, f64, f64)>,
    range_snap: bool,
    range_live: bool,
    revision: u64,
    commit: Option<Commit>,
    live_change: Option<Commit>,
    composition_callback: Option<CompositionCallback>,
    composition: CompositionState,
    enter: Option<Commit>,
    navigation: Option<Commit>,
    cancel: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    last_emitted: String,
    echoes: InputEchoes,
    inline: Option<InlineInputOptions>,
    inline_ink: Option<(gpui::Hsla,gpui::Hsla)>,
    text_css: Option<InputTextStyle>,
    css_text_style: Option<gpui::TextStyleRefinement>,
    css_pointer_events: Option<bool>,
    css_displayed: bool,
    css_visibility: Option<gpui::Visibility>,
    resize: Option<(Pixels, Pixels)>,
    custom_height: Option<Pixels>,
    wrapped: Wrapped,
    line: Option<ShapedLine>,
    presentation: Option<gpui::PreparedCssText>,
    name_motion: Option<Rc<std::cell::RefCell<crate::name_entry_motion::Mirror>>>,
    origin: Point<Pixels>,
    scroll_x: Pixels,
    _blur: Subscription,
}

impl SettingsTextInput {
    pub(crate) fn set_text_css(&mut self, style: InputTextStyle) { self.text_css = Some(style); }
    pub(crate) fn set_css_text_style(&mut self, style:Option<gpui::TextStyleRefinement>) { self.css_text_style=style; }
    pub(crate) fn set_css_interaction(&mut self, pointer_events:Option<bool>, displayed:bool, visible:Option<bool>) {
        self.css_pointer_events=pointer_events;self.css_displayed=displayed;
        self.css_visibility=visible.map(|v|if v{gpui::Visibility::Visible}else{gpui::Visibility::Hidden});
    }
    pub(crate) fn accepts_pointer(&self)->bool { self.css_displayed && self.css_pointer_events!=Some(false) && self.css_visibility!=Some(gpui::Visibility::Hidden) }
    pub(crate) fn set_name_motion(&mut self, enabled:bool){
        if enabled { self.name_motion.get_or_insert_with(Default::default); } else { self.name_motion=None; }
    }
    pub fn new(id: String, value: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_with_focus(id, value, None, window, cx)
    }

    pub fn new_with_focus(
        id: String,
        value: String,
        focus: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = focus.unwrap_or_else(|| cx.focus_handle());
        let blur = cx.on_blur(&focus, window, |this, window, cx| this.submit(window, cx));
        Self {
            id,
            focus,
            draft: Draft {
                selection: value.len()..value.len(),
                text: value.clone(),
                ..Default::default()
            },
            external: value.clone(),
            submitted: value.clone(),
            commit_on_blur: false,
            read_only:false,
            field_width: 200.,
            numeric: None,
            range: None,
            range_snap: true,
            range_live: false,
            last_emitted: value,
            echoes: InputEchoes::default(),
            live_change: None,
            composition_callback: None,
            composition: CompositionState::default(),
            enter: None,
            navigation: None,
            cancel: None,
            inline: None,
            inline_ink: None,
            text_css: None,
            css_text_style: None,
            css_pointer_events: None,
            css_displayed: true,
            css_visibility: None,
            name_motion: None,
            revision: 0,
            commit: None,
            wrapped: Wrapped::default(),
            custom_height: None,
            resize: None,
            line: None,
            presentation: None,
            origin: point(px(0.), px(0.)),
            scroll_x: px(0.),
            _blur: blur,
        }
    }

    pub fn configure(&mut self, value: &str, revision: u64, commit: Option<Commit>) {
        if self.external != value || self.revision != revision {
            self.revision = revision;
            self.external = value.into();
            self.submitted = value.into();
            self.draft.text = value.into();
            self.draft.selection = value.len()..value.len();
            self.draft.marked = None;
            self.draft.reversed = false;
        }
        self.commit = commit;
    }

    pub fn set_navigation(&mut self, callback: Option<Commit>) {
        self.navigation = callback;
    }

    pub fn set_composition_callback(&mut self, callback: Option<CompositionCallback>) {
        self.composition_callback = callback;
    }

    /// Decimal range drafts commit on Enter or blur; invalid input restores the confirmed value.
    pub fn configure_range(&mut self, value: &str, bounds: (f64,f64,f64), disabled: bool, commit: Option<Commit>) {
        self.range=Some(bounds);
        self.range_snap=true;
        self.configure_inline(value,InlineInputOptions{placeholder:String::new(),masked:false,disabled,font_size:12.},None,commit);
        self.commit_on_blur=true;
    }
    /// Number fields retain typed fractional values; `step` controls keyboard increments only.
    pub fn configure_decimal_number(&mut self,value:&str,bounds:(f64,f64,f64),disabled:bool,commit:Option<Commit>) {
        self.configure_range(value,bounds,disabled,commit);
        self.range_snap=false;
    }
    /// The advanced audio fields publish finite input while retaining decimal drafts through echoes.
    pub fn configure_live_decimal_number(&mut self,value:&str,bounds:(f64,f64,f64),disabled:bool,change:Option<Commit>) {
        self.range=Some(bounds);
        self.range_snap=false;
        self.range_live=true;
        self.commit_on_blur=true;
        self.configure_inline(value,InlineInputOptions{placeholder:String::new(),masked:false,disabled,font_size:12.},change,None);
    }
    pub fn restore_confirmed_number(&mut self,value:&str) {
        self.external=value.into();self.submitted=value.into();self.last_emitted=value.into();
        self.echoes.0.clear();self.reset_number_text(value.into());
    }
    pub fn set_inline_font_size(&mut self,size:f32) {
        if let Some(options)=&mut self.inline {options.font_size=size;}
    }
    fn range_value(&self) -> String {
        let (min,max,step)=self.range.expect("range editor");
        let value=self.draft.text.trim().parse::<f64>().ok().filter(|v|v.is_finite());
        value.map(|v|{
            if !self.range_snap { return v.clamp(min,max).to_string(); }
            let value=crate::controls::normalize_range_value(v,min,max,step);
            let precision=crate::controls::step_precision(step).min(8);
            format!("{value:.precision$}")
        }).unwrap_or_else(||self.external.clone())
    }
    pub fn set_cancel(&mut self, callback: Option<Rc<dyn Fn(&mut Window, &mut App)>>) {
        self.cancel = callback;
    }

    /// Mirror an HTML number field: publish a valid value while typing, keep a draft
    /// through model echoes, and use Up/Down for a one-unit step.
    pub fn configure_number(
        &mut self,
        value: &str,
        revision: u64,
        bounds: (u32, u32),
        change: Option<Commit>,
    ) {
        self.numeric = Some(bounds);
        self.field_width = 66.;
        if self.revision != revision || (self.external != value && !self.echoes.acknowledge(value))
        {
            self.configure(value, revision, None);
            self.last_emitted = value.into();
            self.echoes.0.clear();
        }
        self.external = value.into();
        self.live_change = change;
    }
    fn number_value(&self) -> Option<String> {
        let (min, max) = self.numeric?;
        let raw = self.draft.text.trim();
        let value = if raw.is_empty() {
            0.
        } else {
            raw.parse::<f64>().ok()?
        };
        value
            .is_finite()
            .then(|| (value.trunc().clamp(min.into(), max.into()) as u32).to_string())
    }
    fn reset_number_text(&mut self, value: String) {
        self.draft.text = value;
        let end = self.draft.text.len();
        self.draft.selection = end..end;
        self.draft.reversed = false;
    }

    pub fn set_row_metrics(&mut self,metrics:Option<(f32,f32)>){self.wrapped.metrics=metrics;}
    pub fn rows_height(&self, rows: usize) -> Pixels {
        self.custom_height
            .unwrap_or_else(|| self.wrapped.line_height()*rows as f32+px(self.wrapped.metrics.map_or(22.,|m|m.1*2.+2.)))
    }
    pub fn begin_resize(&mut self, y: Pixels, rows: usize) {
        self.resize = Some((y, self.rows_height(rows)))
    }
    pub fn multiline(&mut self, on: bool) {
        self.draft.multiline = on;
    }
    fn point_index(&self, pos: Point<Pixels>) -> Option<usize> {
        if self.draft.multiline {
            return Some(
                self.wrapped
                    .index(pos - self.origin)
                    .min(self.draft.text.len()),
            );
        }
        self.line
            .as_ref()
            .map(|line| self.source_index(line.closest_index_for_x(pos.x - self.origin.x)))
    }
    pub fn set_max_length(&mut self, limit: Option<usize>) {
        self.draft.max_utf16 = limit.unwrap_or(usize::MAX);
    }
    pub fn set_read_only(&mut self,value:bool){self.read_only=value;}
    pub fn focus_native_range(&mut self,r:Range<usize>,window:&mut Window,cx:&mut Context<Self>){
        let r=self.draft.byte_range(r);self.draft.select_to(r.start,r.end);self.draft.marked=None;self.wrapped.follow_cursor=true;window.focus(&self.focus,cx);cx.notify();
    }
    pub fn focus_and_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.draft.selection = 0..self.draft.text.len();
        self.draft.reversed = false;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub fn set_inline_ink(&mut self, colors:Option<(gpui::Hsla,gpui::Hsla)>){self.inline_ink=colors;}

    pub fn configure_inline(
        &mut self,
        value: &str,
        options: InlineInputOptions,
        change: Option<Commit>,
        enter: Option<Commit>,
    ) {
        if self.external != value {
            self.external = value.into();
            if self.commit_on_blur {
                self.submitted = value.into();
            }
            if !self.echoes.acknowledge(value) && self.draft.text != value {
                self.draft.text = value.into();
                self.draft.selection = value.len()..value.len();
                self.draft.marked = None;
                self.draft.reversed = false;
                self.last_emitted = value.into();
            }
        }
        self.draft.max_utf16 = usize::MAX;
        self.inline = Some(options);
        self.live_change = change;
        self.enter = enter;
    }

    fn display_index(&self, index: usize) -> usize {
        let index=self.draft.display_index(index,self.is_masked());
        if self.draft.multiline {index}else{self.presentation.as_ref().map_or(index,|p|p.rendered_index(index))}
    }

    fn source_index(&self, index: usize) -> usize {
        let index=self.presentation.as_ref().map_or(index,|p|p.source_index(index));
        self.draft.source_index(index,self.is_masked())
    }

    fn is_masked(&self) -> bool {
        self.inline.as_ref().is_some_and(|options| options.masked)
    }

    fn is_disabled(&self) -> bool {
        self.inline.as_ref().is_some_and(|options| options.disabled)
    }

    pub fn set_commit_on_blur(&mut self, on: bool) {
        self.commit_on_blur = on;
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.draft.marked = None;
        if self.range.is_some() {
            self.reset_number_text(self.range_value());
        }
        if self.numeric.is_some() {
            self.reset_number_text(self.number_value().unwrap_or_else(|| self.external.clone()));
            self.changed(window, cx);
            return;
        }
        if self.inline.is_some() {
            if self.commit_on_blur && self.submitted != self.draft.text {
                self.submitted = self.draft.text.clone();
                if let Some(enter) = &self.enter {
                    enter(self.draft.text.clone(), window, cx);
                }
            }
            self.changed(window, cx);
            return;
        }
        if self.submitted != self.draft.text {
            self.submitted = self.draft.text.clone();
            if let Some(commit) = &self.commit {
                commit(self.draft.text.clone(), window, cx);
            }
        }
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let transition = self.composition.update(self.draft.marked.is_some());
        if transition == Some(true) && let Some(callback) = &self.composition_callback {
            callback(CompositionEvent::Started, window, cx);
        }
        if self.composition.update_text(&self.draft.text)
            && let Some(callback) = &self.composition_callback
        {
            // Preedit echoes may arrive after a newer marked-text update.
            self.echoes.0.push_back(self.draft.text.clone());
            callback(CompositionEvent::Updated(self.draft.text.clone()), window, cx);
        }
        self.publish_change(window, cx);
        // Publish the committed text before ending composition. Consumers can update
        // their query during composition and schedule exactly once on Ended.
        if transition == Some(false) && let Some(callback) = &self.composition_callback {
            callback(CompositionEvent::Ended(self.draft.text.clone()), window, cx);
        }
    }

    fn publish_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.range_live && self.draft.marked.is_none() {
            let raw=self.draft.text.trim();
            if let Some(number)=if raw.is_empty(){Some(0.)}else{raw.parse::<f64>().ok()}.filter(|v|v.is_finite()) {
                let (min,max,_)=self.range.expect("live numeric range");
                let value=number.clamp(min,max).to_string();
                if value!=self.last_emitted && let Some(change)=&self.live_change {
                    self.last_emitted=value.clone();self.submitted=value.clone();
                    self.echoes.0.push_back(value.clone());change(value,window,cx);
                }
            }
            self.wrapped.follow_cursor=true;window.notify_text_input_changed(&self.focus);cx.notify();return;
        }
        if self.numeric.is_some()
            && self.draft.marked.is_none()
            && let Some(value) = self.number_value()
            && value != self.last_emitted
            && let Some(change) = &self.live_change
        {
            self.last_emitted = value.clone();
            self.echoes.0.push_back(value.clone());
            change(value, window, cx);
        }
        if self.inline.is_some()
            && self.draft.marked.is_none()
            && self.last_emitted != self.draft.text
        {
            self.last_emitted = self.draft.text.clone();
            if let Some(change) = &self.live_change {
                self.echoes.0.push_back(self.draft.text.clone());
                change(self.draft.text.clone(), window, cx);
            }
        }
        self.wrapped.follow_cursor = true;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.inline.as_ref().is_some_and(|options| options.disabled) {
            return;
        }
        let ctrl = ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform;
        let key = ev.keystroke.key.as_str();
        if self.read_only && (matches!(key,"enter"|"backspace"|"delete")||ctrl&&matches!(key,"v"|"x"|"z"|"y")){
            window.prevent_default();cx.stop_propagation();return;
        }
        // Let the native composition service handle cancellation and candidate selection.
        if self.draft.marked.is_some() {
            if ctrl && key.eq_ignore_ascii_case("k") {
                cx.stop_propagation();
            }
            return;
        }
        if let Some((min,max,step))=self.range && matches!(key,"up"|"down"|"pageup"|"pagedown") {
            let old=self.range_value().parse::<f64>().unwrap_or(min);
            let delta=match key {"up"=>step,"down"=>-step,"pageup"=>step*10.,_=>-step*10.};
            let candidate=if self.range_snap {old+delta}else{
                let units=(old-min)/step;
                let base=if delta>0. {units.floor()}else{units.ceil()};
                min+(base+delta/step)*step
            };
            let value=crate::controls::normalize_range_value(candidate,min,max,step);
            self.reset_number_text(value.to_string());
            self.submit(window,cx);self.changed(window,cx);cx.stop_propagation();return;
        }
        if let Some((min, max)) = self.numeric
            && matches!(key, "up" | "down")
        {
            let old = self
                .number_value()
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(min);
            let new = if key == "up" {
                old.saturating_add(1).min(max)
            } else {
                old.saturating_sub(1).max(min)
            };
            self.reset_number_text(new.to_string());
            self.changed(window, cx);
            cx.stop_propagation();
            return;
        }
        if self.draft.multiline && ctrl && matches!(key, "z" | "y") {
            let redo = key == "y" || ev.keystroke.modifiers.shift;
            let d = &mut self.draft;
            let old = if redo { d.redo.pop() } else { d.undo.pop() };
            if let Some((text, selection, reverse)) = old {
                let state = (
                    std::mem::replace(&mut d.text, text),
                    std::mem::replace(&mut d.selection, selection),
                    std::mem::replace(&mut d.reversed, reverse),
                );
                if redo {
                    d.undo.push(state)
                } else {
                    d.redo.push(state)
                }
            }
        } else if ctrl && key.eq_ignore_ascii_case("a") {
            self.draft.selection = 0..self.draft.text.len();
            self.draft.reversed = false;
        } else if ctrl && (key.eq_ignore_ascii_case("c") || key.eq_ignore_ascii_case("x")) {
            if let Some(text) = self.draft.clipboard_text(self.is_masked()) {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                if key.eq_ignore_ascii_case("x") {
                    self.draft.replace(self.draft.selection.clone(), "");
                }
            }
        } else if ctrl && key.eq_ignore_ascii_case("v") {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                self.draft.replace(self.draft.selection.clone(), &text);
            }
        } else {
            match key {
                "tab" | "escape" if self.draft.multiline => return,
                "enter" if self.draft.multiline => {
                    self.draft.replace(self.draft.selection.clone(), "\n");
                }
                "up" | "down" | "pageup" | "pagedown" | "home" | "end" if self.draft.multiline => {
                    let cursor = self.draft.cursor();
                    let p = self.wrapped.position(cursor);
                    let h = self.wrapped.line_height();
                    let next = match key {
                        "home" if ctrl => 0,
                        "end" if ctrl => self.draft.text.len(),
                        "home" => self.wrapped.index(point(px(0.), p.y + h / 2.)),
                        "end" => self
                            .wrapped
                            .index(point(self.wrapped.width + px(1.), p.y + h / 2.)),
                        _ => {
                            let dy = match key {
                                "up" => -h,
                                "down" => h,
                                "pageup" => -self.wrapped.view_height,
                                _ => self.wrapped.view_height,
                            };
                            self.wrapped.index(point(p.x, p.y + dy + h / 2.))
                        }
                    }
                    .min(self.draft.text.len());
                    let anchor = if self.draft.reversed {
                        self.draft.selection.end
                    } else {
                        self.draft.selection.start
                    };
                    self.draft.select_to(
                        if ev.keystroke.modifiers.shift {
                            anchor
                        } else {
                            next
                        },
                        next,
                    );
                }
                "up" | "down" if self.navigation.is_some() => {
                    if let Some(callback) = &self.navigation {
                        callback(key.into(), window, cx);
                    }
                }
                "enter" if self.draft.marked.is_none() => {
                    self.submit(window, cx);
                    if self.range.is_some() { window.blur(cx); }
                    if !self.commit_on_blur
                        && let Some(enter) = &self.enter
                    {
                        enter(self.draft.text.clone(), window, cx);
                    }
                }
                "tab" if !ctrl && !ev.keystroke.modifiers.alt => {
                    self.submit(window, cx);
                    if ev.keystroke.modifiers.shift { window.focus_prev(cx); } else { window.focus_next(cx); }
                }
                "escape" => {
                    if self.draft.marked.is_none()
                        && let Some(cancel) = &self.cancel
                    {
                        cancel(window, cx);
                        cx.stop_propagation();
                        return;
                    }
                    self.draft.text = if self.inline.is_some() && !self.commit_on_blur {
                        String::new()
                    } else {
                        self.external.clone()
                    };
                    self.submitted = self.external.clone();
                    self.draft.selection = self.draft.text.len()..self.draft.text.len();
                    self.draft.marked = None;
                    window.blur(cx);
                }
                "backspace" | "delete" => {
                    let mut range = self.draft.selection.clone();
                    if range.is_empty() {
                        if key == "backspace" {
                            range.start = self.draft.next_boundary(range.start, false, ctrl);
                        } else {
                            range.end = self.draft.next_boundary(range.end, true, ctrl);
                        }
                    }
                    self.draft.replace(range, "");
                    self.draft.marked = None;
                }
                "left" | "right" | "home" | "end" => {
                    let old = self.draft.selection.clone();
                    let cursor = self.draft.cursor();
                    let anchor = if self.draft.reversed {
                        old.end
                    } else {
                        old.start
                    };
                    let next = match key {
                        "home" => 0,
                        "end" => self.draft.text.len(),
                        "left" if !ev.keystroke.modifiers.shift && !old.is_empty() => old.start,
                        "right" if !ev.keystroke.modifiers.shift && !old.is_empty() => old.end,
                        "left" | "right" => self.draft.next_boundary(cursor, key == "right", ctrl),
                        _ => {
                            cursor
                                + self.draft.text[cursor..]
                                    .chars()
                                    .next()
                                    .map_or(0, char::len_utf8)
                        }
                    };
                    self.draft.select_to(
                        if ev.keystroke.modifiers.shift {
                            anchor
                        } else {
                            next
                        },
                        next,
                    );
                }
                _ => {
                    // Windows TranslateMessage generates WM_CHAR only when the
                    // key remains unhandled. The desktop shortcut listener checks
                    // is_editing so printable space cannot toggle playback.
                    return;
                }
            }
        }
        cx.stop_propagation();
        self.changed(window, cx);
    }
}

impl Render for SettingsTextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focus = self.focus.clone().tab_stop(
            self.inline.as_ref().is_none_or(|options| !options.disabled),
        );
        if cx.try_global::<SettingsInputFocus>().is_none() {
            cx.set_global(SettingsInputFocus::default());
        }
        let inputs = cx.global_mut::<SettingsInputFocus>();
        inputs.0.retain(|focus| focus.upgrade().is_some());
        if !inputs.0.contains(&focus.downgrade()) {
            inputs.0.push(focus.downgrade());
        }
        let focused = focus.is_focused(window);
        let entity = cx.entity();
        let prepaint = entity.clone();
        let id = self.id.clone();
        let theme = crate::ActiveThemeState::try_global(cx);
        let fg = theme
            .map(|t| t.palette.fg)
            .unwrap_or_else(|| rgb(0xf7f7f2).into());
        let muted = theme
            .map(|t| t.palette.fg_muted)
            .unwrap_or_else(|| rgb(0x888888).into());
        let (fg,muted)=self.inline_ink.unwrap_or((fg,muted));
        let bg = theme
            .map(|t| t.palette.card_bg)
            .unwrap_or_else(|| rgb(0x202020).into());
        let border = theme
            .map(|t| t.palette.card_border)
            .unwrap_or_else(|| rgb(0x454545).into());
        let accent = theme
            .map(|t| t.palette.primary)
            .unwrap_or_else(|| rgb(0xa6c0ff).into());
        let text_css = self.text_css.unwrap_or(InputTextStyle { placeholder: muted, selection: accent.opacity(0.3), selected_foreground: fg, caret: fg });
        div()
            .id(ElementId::Name(id.into()))
            .when_some(self.css_text_style.clone(),|mut field,style|{use gpui::Refineable;field.style().text.refine(&style);field})
            .when_some(self.css_pointer_events,|mut field,enabled|{field.style().pointer_events=Some(enabled);field})
            .when_some(self.css_visibility,|mut field,visibility|{field.style().css_visibility=Some(visibility);field})
            .when(!self.css_displayed,|mut field|{field.style().display=Some(gpui::Display::None);field})
            .min_w_0()
            .when(self.inline.is_none(), |field| {
                field
                    .w(px(self.field_width))
                    .h(px(36.))
                    .px(px(12.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if focused { accent } else { border })
                    .bg(bg)
            })
            .when(self.inline.is_some(), |field| field.w_full().h_full())
            .track_focus(&focus)
            .cursor_text()
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &gpui::MouseDownEvent, window, cx| {
                    if this.inline.as_ref().is_some_and(|options| options.disabled) {
                        return;
                    }
                    let first_focus=!this.focus.is_focused(window);
                    window.focus(&this.focus, cx);
                    if let Some(index) = this.point_index(ev.position) {
                        this.draft.selection = if this.draft.multiline && ev.click_count >= 3 {
                            let text = &this.draft.text;
                            text[..index].rfind('\n').map_or(0, |n| n + 1)
                                ..text[index..].find('\n').map_or(text.len(), |n| index + n)
                        } else if this.draft.multiline && ev.click_count == 2 {
                            this.draft.word_at(index)
                        } else if ev.click_count >= 2 {
                            0..this.draft.text.len()
                        } else {
                            index..index
                        };
                        this.draft.reversed = false;
                    }
                    if this.range.is_some() && first_focus { this.draft.selection=0..this.draft.text.len(); }
                    cx.stop_propagation();
                    this.changed(window, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, window, cx| {
                if ev.dragging()
                    && this.focus.is_focused(window)
                    && let Some(cursor) = this.point_index(ev.position)
                {
                    let anchor = if this.draft.reversed {
                        this.draft.selection.end
                    } else {
                        this.draft.selection.start
                    };
                    this.draft.select_to(anchor, cursor);
                    this.changed(window, cx);
                }
            }))
            .when(self.draft.multiline, |d| {
                d.on_scroll(cx.listener(|this, ev: &gpui::ScrollEvent, _, cx| {
                    if this.wrapped.scroll(-ev.delta.pixel_delta(px(22.)).y) {
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
            })
            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                // Commit before the clicked control replaces focus. GPUI can coalesce
                // focus changes within one dispatch, so a blur subscription alone is insufficient.
                if this.range.is_some() { this.submit(window,cx); }
                if this.focus.is_focused(window) {
                    window.blur(cx);
                }
            }))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        prepaint.update(cx, |this, cx| {
                            crate::audit::record(this.id.clone(), vec![bounds], cx);
                            let style = window.text_style();
                            this.presentation=None;
                            let text: gpui::SharedString = if this.draft.text.is_empty() {
                                this.inline
                                    .as_ref()
                                    .map(|options| options.placeholder.clone())
                                    .unwrap_or_else(|| ",，;；、/".into())
                                    .into()
                            } else if this.inline.as_ref().is_some_and(|options| options.masked) {
                                "•".repeat(this.draft.text.chars().count()).into()
                            } else {
                                this.draft.text.clone().into()
                            };
                            let mut font = style.font();
                            font.weight = if this.inline.is_some() {
                                style.font_weight
                            } else {
                                gpui::FontWeight::MEDIUM
                            };
                            let run = TextRun {
                                len: text.len(),
                                font,
                                color: if this.draft.text.is_empty() {
                                    text_css.placeholder
                                } else if this.inline.is_some() {
                                    style.color
                                } else {
                                    fg
                                },
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            };
                            let font_size = this
                                .inline
                                .as_ref()
                                .map_or(13., |options| options.font_size);
                            if cx.try_global::<crate::audit::NativeUiAudit>().is_some() {
                                let width = |text: &'static str| window.text_system().shape_line(
                                    text.into(), px(font_size), &[TextRun { len:text.len(), ..run.clone() }], None,
                                ).width.as_f32();
                                let resolved=window.text_system().get_font_for_id(window.text_system().resolve_font(&run.font));
                                let values = serde_json::json!({"family":run.font.family,"resolvedFamily":resolved.map(|font|font.family),"fontStyle":format!("{:?}",run.font.style),"fallbacks":run.font.fallbacks.as_ref().map(|f|f.fallback_list()),"features":run.font.features.tag_value_list(),"fontSize":font_size,"ones":width("111111"),"eights":width("888888"),"narrow":width("iiiiii"),"wide":width("WWWWWW")});
                                cx.global_mut::<crate::audit::NativeUiAudit>().values.insert(format!("{}-typography",this.id),values.to_string());
                            }
                            if this.draft.multiline {
                                this.wrapped.shape(
                                    &text,
                                    run,
                                    px(font_size),
                                    bounds,
                                    this.draft.cursor(),
                                    (focused && !this.draft.text.is_empty()).then_some((this.draft.selection.clone(),text_css.selected_foreground)),
                                    window,
                                );
                                this.origin =
                                    point(bounds.left(), bounds.top() - this.wrapped.scroll_y);
                                this.line = None;
                                return;
                            }
                            let runs = selected_runs(&run, (focused && !this.draft.text.is_empty()).then_some((this.display_index(this.draft.selection.start)..this.display_index(this.draft.selection.end),text_css.selected_foreground)));
                            let (text,runs)=if !this.is_masked() && let Some(css)=style.css_text.as_ref().filter(|css|css.transform.is_some()) {
                                let mut css=css.clone();css.white_space=Some("pre".into());
                                let prepared=css.prepare(&text,&runs);let text=prepared.text.clone();let runs=prepared.runs.clone();
                                this.presentation=Some(prepared);(text,runs)
                            } else {(text,runs)};
                            let line =
                                window
                                    .text_system()
                                    .shape_line(text, px(font_size), &runs, None);
                            if let Some(mirror)=&this.name_motion {
                                let mut mirror=mirror.borrow_mut();
                                if window.is_visible() && this.draft.marked.is_none() && cx.try_global::<crate::name_entry_motion::Policy>().is_none_or(|p|p.0) {
                                    mirror.update(&line.text,&line,&run,font_size,window,cx);
                                }else{mirror.reset();}
                            }
                            let cursor = line.x_for_index(this.display_index(this.draft.cursor()));
                            this.scroll_x = if focused {this
                                .scroll_x
                                .min(cursor)
                                .max(cursor - bounds.size.width + px(2.))
                                .max(px(0.))}else{px(0.)};
                            this.origin = point(
                                if line.width <= bounds.size.width {
                                    let align=if this.range.is_some() && this.css_text_style.as_ref().is_none_or(|s|s.text_align.is_none()) {TextAlign::Right}else{style.text_align};
                                    let extra=bounds.size.width-line.width;
                                    bounds.left()+match align {TextAlign::Left=>px(0.),TextAlign::Center=>extra/2.,TextAlign::Right=>extra}
                                } else { bounds.left() - this.scroll_x },
                                bounds.top() + (bounds.size.height - px(22.)) / 2.,
                            );
                            this.line = Some(line);
                            if cx.try_global::<crate::audit::NativeUiAudit>().is_some() {
                                let value=serde_json::json!({"align":format!("{:?}",style.text_align),"origin":[this.origin.x.as_f32(),this.origin.y.as_f32()],"bounds":[bounds.left().as_f32(),bounds.top().as_f32(),bounds.size.width.as_f32(),bounds.size.height.as_f32()],"width":this.line.as_ref().unwrap().width.as_f32(),"selection":[this.draft.selection.start,this.draft.selection.end]});
                                cx.global_mut::<crate::audit::NativeUiAudit>().values.insert(format!("{}-text-layout",this.id),value.to_string());
                            }
                        });
                    },
                    move |bounds, _, window, cx| {
                        let this = entity.read(cx);
                        let focus = this.focus.clone();
                        let line = this.line.clone();
                        let empty=this.draft.text.is_empty();
                        let name_mirror=this.name_motion.as_ref().filter(|m|m.borrow().active()).cloned();
                        let origin = this.origin;
                        let selection = this.display_index(this.draft.selection.start)
                            ..this.display_index(this.draft.selection.end);
                        let cursor = this.display_index(this.draft.cursor());
                        let marked = this.draft.marked.clone().map(|range| {
                            this.display_index(range.start)..this.display_index(range.end)
                        });
                        let disabled = this.inline.as_ref().is_some_and(|options| options.disabled);
                        if this.resize.is_some() {
                            let motion = entity.clone();
                            window.on_mouse_event(
                                move |ev: &gpui::MouseMoveEvent, phase, w, cx| {
                                    if phase == gpui::DispatchPhase::Capture {
                                        motion.update(cx, |this, cx| {
                                            if let Some((start, h)) = this.resize {
                                                this.custom_height =
                                                    Some((h + ev.position.y - start).max(px(160.)));
                                                w.refresh();
                                                cx.notify();
                                                cx.stop_propagation();
                                            }
                                        });
                                    }
                                },
                            );
                            let stop = entity.clone();
                            window.on_mouse_event(move |_: &gpui::MouseUpEvent, phase, _, cx| {
                                if phase == gpui::DispatchPhase::Capture {
                                    stop.update(cx, |this, cx| {
                                        this.resize = None;
                                        cx.notify();
                                    });
                                }
                            });
                        }
                        if this.draft.multiline {
                            window.with_content_mask(Some(gpui::ContentMask { bounds }), |w| {
                                entity.update(cx, |this, cx| {
                                    this.wrapped.paint(
                                        origin,
                                        bounds,
                                        if focused {
                                            Some((selection.clone(), cursor, marked.clone()))
                                        } else {
                                            None
                                        },
                                        fg,
                                        text_css.selection,
                                        text_css.caret,
                                        w,
                                        cx,
                                    )
                                });
                            })
                        }
                        if let Some(line) = line {
                            window.with_content_mask(
                                Some(gpui::ContentMask { bounds }),
                                |window| {
                                    if focused && !selection.is_empty() {
                                        let x = line.x_for_index(selection.start);
                                        let end = line.x_for_index(selection.end);
                                        window.paint_quad(fill(
                                            Bounds::new(
                                                origin + point(x, px(0.)),
                                                size(end - x, px(22.)),
                                            ),
                                            text_css.selection,
                                        ));
                                    }
                                    if name_mirror.is_none() || empty { let _ = line.paint(
                                        origin,
                                        px(22.),
                                        TextAlign::Left,
                                        None,
                                        window,
                                        cx,
                                    ); }
                                    if let Some(decoration)=&window.text_style().css_decoration {
                                        decoration.paint_line(origin,line.width,px(22.),line.ascent,line.descent,window);
                                    }
                                    if let Some(mirror)=&name_mirror{mirror.borrow().paint(origin,window,cx);}
                                    if focused {
                                        let x = line.x_for_index(cursor);
                                        window.paint_quad(fill(
                                            Bounds::new(
                                                origin + point(x, px(1.)),
                                                size(px(1.), px(20.)),
                                            ),
                                            text_css.caret,
                                        ));
                                        if let Some(marked) = marked {
                                            let x = line.x_for_index(marked.start);
                                            window.paint_quad(fill(
                                                Bounds::new(
                                                    origin + point(x, px(21.)),
                                                    size(line.x_for_index(marked.end) - x, px(1.)),
                                                ),
                                                fg,
                                            ));
                                        }
                                    }
                                },
                            );
                        }
                        if !disabled {
                            window.handle_input(
                                &focus,
                                ElementInputHandler::new(bounds, entity),
                                cx,
                            );
                        }
                    },
                )
                .size_full(),
            )
    }
}

impl EntityInputHandler for SettingsTextInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let bytes = self.draft.byte_range(range);
        *adjusted = Some(self.draft.native_range(bytes.clone()));
        Some(self.draft.text[bytes].into())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.draft.native_range(self.draft.selection.clone()),
            reversed: self.draft.reversed,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.draft
            .marked
            .clone()
            .map(|r| self.draft.native_range(r))
    }
    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_disabled() {
            return;
        }
        self.draft.marked = None;
        self.changed(window, cx);
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_disabled() || self.read_only {
            return;
        }
        let range = range
            .map(|r| self.draft.byte_range(r))
            .or_else(|| self.draft.marked.clone())
            .unwrap_or_else(|| self.draft.selection.clone());
        self.draft.replace(range, text);
        self.draft.marked = None;
        self.changed(window, cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_disabled() || self.read_only {
            return;
        }
        let range = range
            .map(|r| self.draft.byte_range(r))
            .or_else(|| self.draft.marked.clone())
            .unwrap_or_else(|| self.draft.selection.clone());
        let inserted = self.draft.replace(range, text);
        if let Some(selected) = selected {
            let base = self.draft.native_range(inserted.clone()).start;
            let selection = self
                .draft
                .byte_range(base + selected.start..base + selected.end);
            self.draft.selection =
                selection.start.min(inserted.end)..selection.end.min(inserted.end);
        }
        self.draft.marked = (!inserted.is_empty()).then_some(inserted);
        self.changed(window, cx);
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.draft.byte_range(range);
        if self.draft.multiline {
            let p = self.wrapped.position(range.start);
            let q = self.wrapped.position(range.end);
            return Some(Bounds::new(
                self.origin + p,
                size(
                    if p.y == q.y {
                        (q.x - p.x).max(px(1.))
                    } else {
                        (self.wrapped.width - p.x).max(px(1.))
                    },
                    self.wrapped.line_height(),
                ),
            ));
        }
        let line = self.line.as_ref()?;
        let start = line.x_for_index(self.display_index(range.start));
        Some(Bounds::new(
            self.origin + point(start, px(0.)),
            size(
                (line.x_for_index(self.display_index(range.end)) - start).max(px(1.)),
                px(22.),
            ),
        ))
    }
    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let byte = self.point_index(point)?;
        Some(self.draft.native_range(byte..byte).start)
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.draft.text.encode_utf16().count())
    }
    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_disabled() {
            return;
        }
        self.draft.selection = self.draft.byte_range(range);
        self.changed(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_runs_keep_utf8_boundaries_and_unselected_foreground() {
        let text="汉字 AB";
        let base=TextRun {len:text.len(),font:gpui::Font::default(),color:rgb(0x123456).into(),background_color:None,underline:None,strikethrough:None};
        let selected=rgb(0xffffff).into();
        let runs=selected_runs(&base,Some((3..7,selected)));
        assert_eq!(runs.iter().map(|r|r.len).collect::<Vec<_>>(),vec![3,4,2]);
        assert_eq!(runs[0].color,base.color);
        assert_eq!(runs[1].color,selected);
        assert_eq!(runs[2].color,base.color);
        assert_eq!(selected_runs(&base,Some((3..3,selected))).len(),1);
    }
    #[test]
    fn composition_transitions_ignore_preedit_updates_and_repeated_unmark() {
        let mut composition = CompositionState::default();
        assert_eq!(composition.update(false), None);
        assert_eq!(composition.update(true), Some(true));
        assert!(composition.update_text("zh"));
        assert_eq!(composition.update(true), None);
        assert!(!composition.update_text("zh"));
        assert!(composition.update_text("zhong"));
        assert_eq!(composition.update(true), None);
        assert_eq!(composition.update(false), Some(false));
        assert!(!composition.update_text("中文"));
        assert_eq!(composition.update(false), None);
        assert_eq!(composition.update(true), Some(true));
        assert!(composition.update_text("zhong"));
        assert_eq!(composition.update(false), Some(false));
    }
    #[test]
    fn textarea_preserves_paragraphs_and_enforces_utf16_length() {
        let mut draft = Draft {
            multiline: true,
            max_utf16: 8,
            ..Default::default()
        };
        draft.replace(0..0, "A\r\n中文\r😀!xy");
        assert_eq!(draft.text, "A\n中文\n😀!");
        assert_eq!(draft.native_range(draft.selection.clone()), 8..8);
        let r = draft.byte_range(5..7);
        draft.replace(r, "\t");
        assert_eq!(draft.text, "A\n中文\n\t!");
        assert_eq!(draft.undo.len(), 2);
    }
    #[test]
    fn native_utf16_offsets_and_limits_preserve_unicode() {
        let mut draft = Draft::default();
        draft.replace(0..0, "，😀/|");
        assert_eq!(draft.byte_range(1..3), 3..7);
        let selected = draft.byte_range(1..3);
        draft.replace(selected, "；");
        assert_eq!(draft.text, "，；/|");
        draft.replace(0..draft.text.len(), &"😀".repeat(20));
        assert_eq!(draft.text.chars().count(), 16);
        assert_eq!(draft.text.encode_utf16().count(), 32);
    }

    #[test]
    fn ordinary_inputs_preserve_long_queries_and_unicode_caret_edits() {
        let mut draft = Draft {
            max_utf16: usize::MAX,
            ..Default::default()
        };
        let query = "音乐/😀".repeat(50);
        draft.replace(0..0, &query);
        assert_eq!(draft.text, query);
        let range = draft.byte_range(3..5);
        draft.replace(range, "新\r\n曲\t");
        assert_eq!(draft.text, format!("音乐/新曲{}", "音乐/😀".repeat(49)));
        assert_eq!(draft.native_range(draft.selection.clone()), 5..5);
    }

    #[test]
    fn masked_selection_maps_to_source_without_copying_secrets() {
        let mut draft = Draft::default();
        draft.replace(0..0, "密😀a");
        draft.selection = 3..7;
        assert_eq!(draft.display_index(7, true), 6);
        assert_eq!(draft.source_index(6, true), 7);
        assert_eq!(draft.clipboard_text(false).as_deref(), Some("😀"));
        assert_eq!(draft.clipboard_text(true), None);
    }

    #[test]
    fn delayed_input_acknowledgements_do_not_replace_newer_drafts() {
        let mut echoes = InputEchoes::default();
        echoes
            .0
            .extend(["中".into(), "中文".into(), "中文查询".into()]);
        assert!(echoes.acknowledge("中"));
        assert!(echoes.acknowledge("中文查询"));
        assert!(echoes.0.is_empty());
        echoes.0.push_back("中文查询二".into());
        assert!(
            !echoes.acknowledge(""),
            "an explicit clear replaces the draft"
        );
        assert!(echoes.0.is_empty());
    }
}
