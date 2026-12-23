//! Home typography with native shaping, cluster tracking and a measured two-line clamp.
use gpui::{
    App, AvailableSpace, Bounds, ContentMask, DecorationRun, Element, ElementId, GlobalElementId,
    FontFeatures, GlyphPaintEffect, Hsla, InspectorElementId, IntoElement, LayoutId, LineLayout, Pixels, Point,
    Role, SharedString, Size,
    TextAlign, TextStyle, Window, div, point, prelude::*, px, size,
};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, LazyLock},
};
use twilight_ui::tracked_glyphs::tracked_layout;
#[path = "text_selection.rs"]
pub(crate) mod selection;

#[derive(IntoElement)]
pub(crate) struct TrackedText {
    id: SharedString,
    text: SharedString,
    tracking: Pixels,
    clamp: Option<usize>,
    css_tracking: bool,
    css_clamp: bool,
    fractional_line_height: bool,
    pre_line: bool,
    wrap_before_ellipsis: bool,
    kerning: bool,
    terminal_color: Option<(char, Hsla)>,
    selection: Option<selection::Span>,
    zoom: f32,
    decorative: bool,
}

impl TrackedText {
    pub(crate) fn new(id: impl Into<SharedString>, text: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            tracking: px(0.),
            clamp: None,
            css_tracking: false,
            css_clamp: false,
            fractional_line_height: false,
            pre_line: false,
            wrap_before_ellipsis: false,
            kerning: false,
            terminal_color: None,
            selection: None,
            zoom: 1.,
            decorative: false,
        }
    }
    /// Draws the text at this multiple of its font size, wrapping at the drawn width. An
    /// animated size must go here: every distinct font size adds glyph bitmaps to the atlas.
    /// Zoomed text has one color. A Workshop stylesheet sets its own size and is not zoomed.
    pub(crate) fn zoom(mut self, zoom: f32) -> Self {
        self.zoom = zoom;
        self
    }
    /// A copy drawn behind the real text, hidden from assistive technology.
    pub(crate) fn decorative(mut self) -> Self {
        self.decorative = true;
        self
    }
    pub(crate) fn tracking(mut self, spacing: Pixels) -> Self {
        self.tracking = spacing;
        self
    }
    /// Opt-in read-only selection; shaping, measurement and all default callers stay unchanged.
    pub(crate) fn selectable(mut self, span: selection::Span) -> Self {
        self.selection=Some(span);self
    }
    pub(crate) fn css_tracking(mut self) -> Self {
        self.css_tracking = true;
        self
    }
    pub(crate) fn css_clamp(mut self) -> Self {
        self.css_clamp = true;
        self
    }
    /// Legacy block clamping ellipsizes the last wrapped line, not the rest of
    /// the paragraph. Single-line text-overflow labels keep their own behavior.
    pub(crate) fn wrap_before_ellipsis(mut self) -> Self {
        self.wrap_before_ellipsis = true;
        self
    }
    pub(crate) fn with_kerning(mut self) -> Self {
        self.kerning = true;
        self
    }
    /// Color a terminal character at paint time without dividing the shaping run.
    pub(crate) fn terminal_color(mut self, glyph: char, color: Hsla) -> Self {
        self.terminal_color = Some((glyph, color));
        self
    }
    /// Lyric row measurement retains CSS fractions before the controller rounds
    /// the complete row; ordinary labels keep their existing pixel snapping.
    pub(crate) fn fractional_line_height(mut self) -> Self {
        self.fractional_line_height = true;
        self
    }
    /// Preserve explicit line breaks while collapsing spaces within each line,
    /// as CSS white-space: pre-line does for imported or edited introductions.
    pub(crate) fn pre_line(mut self) -> Self {
        self.pre_line = true;
        self
    }
    /// Omit for an intrinsic-width, single-line label; use two for the hero title.
    pub(crate) fn wrap_all(mut self) -> Self {
        self.clamp = Some(usize::MAX);
        self
    }
    pub(crate) fn line_clamp(mut self, lines: usize) -> Self {
        self.clamp = Some(lines.max(1));
        self
    }
}

type LayoutCache = Rc<RefCell<Option<(LayoutKey, Rc<TextLayout>)>>>;

impl RenderOnce for TrackedText {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.css_clamp {
            if let Some(context) = twilight_ui::native_style_scope::current(window, cx) {
                let style = context.current_style();
                self.clamp = style.properties.get("-webkit-line-clamp")
                    .or_else(|| style.properties.get("line-clamp"))
                    .and_then(|value| value.parse::<usize>().ok()).filter(|n| *n > 0)
                    .or_else(|| style.properties.get("text-overflow").is_some_and(|v| v == "ellipsis").then_some(1))
                    .or(self.clamp);
            }
        }
        if self.css_tracking {
            if let Some(context) = twilight_ui::native_style_scope::current(window, cx) {
                use twilight_theme::native_style::Length;
                let style=context.current_style();
                if let Some(value)=style.properties.get("letter-spacing") {
                    let font=window.text_style().font_size.to_pixels(window.rem_size()).as_f32();
                    self.tracking=px(match Length::parse(value) {
                        Some(Length::Px(n))=>n, Some(Length::Em(n))=>n*font,
                        Some(Length::Rem(n))=>n*window.rem_size().as_f32(),
                        _=>if value=="normal"{0.}else{self.tracking.as_f32()},
                    });
                }
            }
        }
        if self.zoom != 1. && twilight_ui::native_style_scope::current(window, cx).is_some() {
            self.zoom = 1.;
        }
        let cache = window
            .use_keyed_state(format!("{}-tracked-cache", self.id), cx, |_, _| {
                Rc::new(RefCell::new(None))
            })
            .read(cx)
            .clone();
        div()
            .id(self.id.clone())
            .when(!self.decorative, |d| d.role(Role::Label).aria_label(self.text.clone()))
            .min_w(px(0.))
            .child(TrackedLeaf {
                id: self.id,
                text: self.text,
                tracking: self.tracking,
                clamp: self.clamp,
                fractional_line_height: self.fractional_line_height,
                pre_line: self.pre_line,
                wrap_before_ellipsis: self.wrap_before_ellipsis,
                kerning: self.kerning,
                terminal_color: self.terminal_color,
                selection: self.selection,
                zoom: self.zoom,
                cache,
            })
    }
}

#[derive(PartialEq)]
struct LayoutKey {
    text: SharedString,
    style: TextStyle,
    font_size: Pixels,
    line_height: Pixels,
    tracking: Pixels,
    width: Option<Pixels>,
    clamp: Option<usize>,
    pre_line: bool,
    wrap_before_ellipsis: bool,
    kerning: bool,
    zoom: f32,
}

struct TextLayout {
    rows: Vec<(String, LineLayout)>,
    height: Pixels,
    size: Size<Pixels>,
    ink: Hsla,
    align: TextAlign,
    measurement_audit: Option<serde_json::Value>,
}

struct TrackedLeaf {
    id: SharedString,
    text: SharedString,
    tracking: Pixels,
    clamp: Option<usize>,
    fractional_line_height: bool,
    pre_line: bool,
    wrap_before_ellipsis: bool,
    kerning: bool,
    terminal_color: Option<(char, Hsla)>,
    selection: Option<selection::Span>,
    zoom: f32,
    cache: LayoutCache,
}

impl Element for TrackedLeaf {
    type RequestLayoutState = Rc<RefCell<Option<Rc<TextLayout>>>>;
    type PrepaintState = Option<gpui::Hitbox>;
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let state = Rc::new(RefCell::new(None));
        let output = state.clone();
        let cache = self.cache.clone();
        let text = self.text.clone();
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = style.line_height.to_pixels(font_size.into(), window.rem_size());
        let line_height = if self.fractional_line_height { line_height } else { window.pixel_snap(line_height) };
        let tracking = self.tracking;
        let clamp = self.clamp;
        let pre_line = self.pre_line;
        let wrap_before_ellipsis = self.wrap_before_ellipsis;
        let kerning = self.kerning;
        let zoom = self.zoom;
        let audit = cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some();
        let measure = move |known: Size<Option<Pixels>>, available: Size<AvailableSpace>, window: &mut Window, _: &mut App| {
                let width = clamp.and_then(|_| {
                    known.width.or(match available.width {
                        AvailableSpace::Definite(width) => Some(width),
                        AvailableSpace::MinContent => Some(px(0.)),
                        AvailableSpace::MaxContent => None,
                    })
                });
                let key = LayoutKey {
                    text: text.clone(),
                    style: style.clone(),
                    font_size,
                    line_height,
                    tracking,
                    width,
                    clamp,
                    pre_line,
                    wrap_before_ellipsis,
                    kerning,
                    zoom,
                };
                let existing = cache
                    .borrow()
                    .as_ref()
                    .filter(|(previous, _)| previous == &key)
                    .map(|(_, layout)| layout.clone());
                let layout = existing.unwrap_or_else(|| {
                    let measurements = RefCell::new(Vec::new());
                    let mut font_run = style.to_run(0);
                    if kerning {
                        static KERN: LazyLock<FontFeatures> =
                            LazyLock::new(|| FontFeatures(Arc::new(vec![("kern".into(), 1)])));
                        font_run.font.features = KERN.clone();
                    }
                    let shape = |value: &str| {
                        let mut run = font_run.clone();
                        run.len = value.len();
                        let native = window.text_system().shape_line(
                            value.to_owned().into(),
                            font_size,
                            &[run],
                            None,
                        );
                        let (tracked, boundaries) = tracked_layout(value, &native, tracking);
                        if audit {
                            measurements.borrow_mut().push(serde_json::json!({
                                "text": value, "nativeWidth": native.width.as_f32(),
                                "trackedWidth": tracked.width.as_f32(), "boundaries": boundaries,
                                "glyphs": native.runs.iter().flat_map(|run| run.glyphs.iter().map(|glyph| {
                                    serde_json::json!({"font": run.font_id.0, "index": glyph.index,
                                        "x": glyph.position.x.as_f32(), "id": glyph.id.0})
                                })).collect::<Vec<_>>()
                            }));
                        }
                        (tracked, boundaries)
                    };
                    let lines = plan_text_lines(
                        &text, width.map(|v| unzoomed(v.as_f32(), zoom)), clamp, pre_line, wrap_before_ellipsis, |value| {
                            let (layout, boundaries) = shape(value);
                            Metrics {
                                width: layout.width.as_f32(),
                                tracking: tracking.as_f32(),
                                boundaries,
                            }
                        });
                    let rows: Vec<_> = lines
                        .into_iter()
                        .map(|line| {
                            let layout = shape(&line).0;
                            (line, layout)
                        })
                        .collect();
                    let natural = rows
                        .iter()
                        .map(|(_, line)| line.width.as_f32() * zoom)
                        .fold(0., f32::max);
                    let size = size(
                        px(width.map_or(natural, |w| natural.min(w.as_f32()))),
                        line_height * rows.len() as f32,
                    );
                    let layout = Rc::new(TextLayout {
                        rows,
                        height: line_height,
                        size,
                        ink: style.color,
                        align: style.text_align,
                        measurement_audit: audit.then(|| serde_json::json!({
                            "budget": width.map(|v| v.as_f32()), "fontSize": font_size.as_f32(),
                            "font": format!("{:?}", font_run.font),
                            "measurements": measurements.into_inner(),
                        })),
                    });
                    *cache.borrow_mut() = Some((key, layout.clone()));
                    layout
                });
                *output.borrow_mut() = Some(layout.clone());
                layout.size
            };
        let id = if self.fractional_line_height {
            window.request_measured_layout_with_fractional_height(Default::default(), measure)
        } else {
            window.request_measured_layout(Default::default(), measure)
        };
        (id, state)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if let (Some(span),Some(layout))=(&self.selection,state.borrow().as_ref()) {
            span.document.borrow_mut().set_rows(span.index,bounds,layout.height,layout.align,&layout.rows);
        }
        if let Some(layout) = state.borrow().as_ref()
            && cx
                .try_global::<twilight_ui::audit::NativeUiAudit>()
                .is_some()
        {
            let data = serde_json::json!({"lines": layout.rows.iter().map(|(text, line)| {
                serde_json::json!({"text": text, "width": line.width.as_f32()})
            }).collect::<Vec<_>>(), "tracking": self.tracking.as_f32(),
                "lineHeight": layout.height.as_f32(), "width": bounds.size.width.as_f32(),
                "measurement": layout.measurement_audit});
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
                .values
                .insert(format!("{}-layout", self.id), data.to_string());
        }
        self.selection.as_ref().map(|_|window.insert_hitbox(bounds,gpui::HitboxBehavior::Normal))
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let borrowed = state.borrow();
        let Some(layout) = borrowed.as_ref() else {
            return;
        };
        let mask = ContentMask { bounds };
        let selection_colors = self.selection.as_ref().map(|_|selection::Colors::system());
        if let (Some(span),Some(hitbox))=(&self.selection,hitbox.as_ref()) {
            let view=window.current_view();
            window.set_cursor_style(span.cursor,hitbox);
            let down=span.clone();let down_hitbox=hitbox.clone();
            window.on_mouse_event(move |e:&gpui::MouseDownEvent,phase,w,cx| {
                if phase==gpui::DispatchPhase::Bubble && down_hitbox.is_hovered(w) && e.button==gpui::MouseButton::Left {
                    down.document.borrow_mut().begin(down.index,e.position,e.click_count);
                    w.focus(&down.focus,cx);cx.notify(view);
                }
            });
            let drag=span.clone();
            window.on_mouse_event(move |e:&gpui::MouseMoveEvent,phase,_,cx| {
                if phase==gpui::DispatchPhase::Capture && e.dragging() && drag.document.borrow_mut().drag(drag.index,e.position) {cx.notify(view);}
            });
            let up=span.clone();
            window.on_mouse_event(move |e:&gpui::MouseUpEvent,phase,_,_| {
                if phase==gpui::DispatchPhase::Bubble && e.button==gpui::MouseButton::Left {up.document.borrow_mut().end(up.index);}
            });
            if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
                let mut audit=span.document.borrow().audit();
                audit["colors"]=selection_colors.unwrap().audit();
                cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("playing-metadata-selection".into(),audit.to_string());
            }
        }
        window.with_content_mask(Some(mask), |window| {
            for (index, (text, line)) in layout.rows.iter().enumerate() {
                if self.zoom != 1. {
                    let row = Bounds::new(
                        bounds.origin + point(px(0.), layout.height * index as f32),
                        size(bounds.size.width, layout.height),
                    );
                    paint_zoomed(line, row, layout.align, self.zoom, layout.ink, window);
                    continue;
                }
                let terminal = if index + 1 == layout.rows.len() { self.terminal_color } else { None };
                let (mut decorations, count) = text_decorations(text, layout.ink, terminal);
                if self.selection.is_some() {
                    let style=window.text_style();
                    for run in &mut decorations[..count] {run.underline=style.underline;run.strikethrough=style.strikethrough;}
                }
                let selected_decorations=self.selection.as_ref()
                    .and_then(|span|span.document.borrow().row_selection(span.index,index))
                    .zip(selection_colors)
                    .map(|(selected,colors)|selection::decorate(&decorations[..count],selected,colors));
                let decorations=selected_decorations.as_deref().unwrap_or(&decorations[..count]);
                if selected_decorations.is_some() {
                    let _=line.paint_background(bounds.origin+point(px(0.),layout.height*index as f32),layout.height,layout.align,Some(bounds.size.width),decorations,window,cx);
                }
                let _ = line.paint(
                    bounds.origin + point(px(0.), layout.height * index as f32),
                    layout.height,
                    layout.align,
                    Some(bounds.size.width),
                    decorations,
                    window,
                    cx,
                );
            }
        });
    }
}

/// Width budget in unzoomed units. The slack keeps a line that exactly fills the drawn
/// width from wrapping on a rounding error.
fn unzoomed(width: f32, zoom: f32) -> f32 {
    if zoom == 1. { width } else { width / zoom + 0.01 }
}

/// Left end of the baseline, placed as `LineLayout::paint` would for a line shaped at `zoom`.
fn zoomed_origin(line: &LineLayout, row: Bounds<Pixels>, align: TextAlign, zoom: f32) -> Point<Pixels> {
    let spare = row.size.width - line.width * zoom;
    let x = match align {
        TextAlign::Left => px(0.),
        TextAlign::Center => spare * 0.5,
        TextAlign::Right => spare,
    };
    row.origin + point(x, (row.size.height + (line.ascent - line.descent) * zoom) * 0.5)
}

fn paint_zoomed(line: &LineLayout, row: Bounds<Pixels>, align: TextAlign, zoom: f32, ink: Hsla, window: &mut Window) {
    let origin = zoomed_origin(line, row, align, zoom);
    let effect = GlyphPaintEffect { zoom, ramp: None };
    window.paint_layer(|window| {
        for run in &line.runs {
            for glyph in &run.glyphs {
                let at = origin + glyph.position * zoom;
                let _ = if glyph.is_emoji {
                    window.paint_emoji_with_effect(at, run.font_id, glyph.id, line.font_size, effect)
                } else {
                    window.paint_glyph_with_effect(at, run.font_id, glyph.id, line.font_size, ink, effect)
                };
            }
        }
    });
}

fn text_decorations(
    text: &str,
    ink: Hsla,
    terminal: Option<(char, Hsla)>,
) -> ([DecorationRun; 2], usize) {
    let run = |len: usize, color| DecorationRun {
        len: len as u32,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    if let Some((glyph, color)) = terminal.filter(|(glyph, _)| text.ends_with(*glyph)) {
        let n = glyph.len_utf8();
        if text.len() == n {
            return ([run(n, color), run(0, ink)], 1);
        }
        return ([run(text.len() - n, ink), run(n, color)], 2);
    }
    ([run(text.len(), ink), run(0, ink)], 1)
}

struct Metrics {
    width: f32,
    tracking: f32,
    boundaries: Vec<usize>,
}

fn collapse_whitespace(text: &str) -> String {
    let mut result = String::new();
    let mut space = false;
    for c in text.chars() {
        if matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c') {
            space = !result.is_empty();
        } else {
            if space {
                result.push(' ');
            }
            result.push(c);
            space = false;
        }
    }
    result
}

fn plan_text_lines(
    text: &str,
    width: Option<f32>,
    clamp: Option<usize>,
    pre_line: bool,
    wrap_before_ellipsis: bool,
    mut measure: impl FnMut(&str) -> Metrics,
) -> Vec<String> {
    if !pre_line {
        return plan_lines(&collapse_whitespace(text), width, clamp, wrap_before_ellipsis, measure);
    }
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let paragraphs: Vec<_> = normalized.split_terminator('\n').collect();
    let mut lines = Vec::new();
    for (index, paragraph) in paragraphs.iter().enumerate() {
        let remaining = clamp.map(|limit| limit.saturating_sub(lines.len()));
        if remaining == Some(0) { break; }
        let mut block = plan_lines(&collapse_whitespace(paragraph), width, remaining, wrap_before_ellipsis, &mut measure);
        if index + 1 < paragraphs.len() && clamp == Some(lines.len() + block.len()) {
            let last = block.last_mut().unwrap();
            if !last.ends_with('…') {
                let end = width.map_or(last.len(), |width| {
                    let metrics = measure(last);
                    fit_prefix(last, width + if wrap_before_ellipsis { metrics.tracking } else { 0. }, "…", false, &metrics.boundaries, &mut measure)
                });
                *last = format!("{}…", last[..end].trim_end_matches(' '));
            }
        }
        lines.extend(block);
    }
    if lines.is_empty() { lines.push(String::new()); }
    lines
}

fn fit_prefix(
    text: &str,
    width: f32,
    suffix: &str,
    keep_interior_spaces: bool,
    boundaries: &[usize],
    measure: &mut impl FnMut(&str) -> Metrics,
) -> usize {
    let mut low = 0;
    let mut high = boundaries.len();
    while low < high {
        let middle = (low + high) / 2;
        let prefix=&text[..boundaries[middle]];
        let candidate=format!("{}{suffix}", if keep_interior_spaces {prefix} else {prefix.trim_end_matches(' ')});
        if measure(&candidate).width <= width {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    low.checked_sub(1).map_or(0, |i| boundaries[i])
}

fn plan_lines(
    text: &str,
    width: Option<f32>,
    clamp: Option<usize>,
    wrap_before_ellipsis: bool,
    mut measure: impl FnMut(&str) -> Metrics,
) -> Vec<String> {
    let (Some(width), Some(limit)) = (width, clamp) else {
        return vec![text.into()];
    };
    let segmenter = icu_segmenter::LineSegmenter::new_for_non_complex_scripts(Default::default());
    let mut remaining = text;
    let mut lines = Vec::new();
    while !remaining.is_empty() && lines.len() < limit {
        let metrics = measure(remaining);
        if metrics.width <= width {
            lines.push(remaining.into());
            break;
        }
        let last = lines.len() + 1 == limit;
        // The block-clamp marker occupies its natural advance. The shaped
        // candidate includes trailing CSS tracking on every cluster, even
        // the marker; remove that final spacing when deciding what fits.
        let budget = if last && wrap_before_ellipsis { width + metrics.tracking } else { width };
        let end = fit_prefix(
            remaining,
            budget,
            if last { "…" } else { "" },
            last && wrap_before_ellipsis,
            &metrics.boundaries,
            &mut measure,
        );
        let legal_break = |end| segmenter
            .segment_str(remaining)
            .filter(|i| *i > 0 && *i <= end && metrics.boundaries.binary_search(i).is_ok())
            .last();
        if last {
            let end = if wrap_before_ellipsis {
                let budget = fit_prefix(remaining, width, "", false, &metrics.boundaries, &mut measure);
                // Only spaces at the original line break collapse. A space
                // just before an elided word or dash remains in front of the marker.
                let wrapped=legal_break(budget).unwrap_or(budget);
                end.min(remaining[..wrapped].trim_end_matches(' ').len())
            } else {
                end
            };
            let prefix=&remaining[..end];
            lines.push(format!("{}…", if wrap_before_ellipsis {prefix} else {prefix.trim_end_matches(' ')}));
            break;
        }
        let end = legal_break(end)
            .unwrap_or_else(|| {
                if end > 0 {
                    end
                } else {
                    metrics
                        .boundaries
                        .iter()
                        .copied()
                        .find(|i| *i > 0)
                        .unwrap_or(remaining.len())
                }
            });
        lines.push(remaining[..end].trim_end_matches(' ').into());
        remaining = remaining[end..].trim_start_matches(' ');
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::{Metrics, collapse_whitespace, plan_lines, plan_text_lines, text_decorations, tracked_layout};
    use gpui::{FontId, GlyphId, LineLayout, ShapedGlyph, ShapedRun, point, px};
    use unicode_segmentation::UnicodeSegmentation;
    fn measure(spacing: f32) -> impl FnMut(&str) -> Metrics {
        move |text| Metrics {
            width: text.graphemes(true).count() as f32 * (10. + spacing),
            tracking: spacing,
            boundaries: text
                .grapheme_indices(true)
                .map(|(i, _)| i)
                .chain([text.len()])
                .collect(),
        }
    }
    #[test]
    fn tracked_text_native_clusters_keep_marks_emoji_and_ligatures() {
        let text = "e\u{301}🙂office";
        let indices = [0, 1, 3, 7, 8, 11, 12]; // e + mark, emoji, o, ffi, c, e
        let positions = [0., 0., 12., 24., 34., 55., 65.];
        let native = LineLayout {
            font_size: px(20.),
            width: px(75.),
            ascent: px(16.),
            descent: px(4.),
            len: text.len(),
            runs: vec![ShapedRun {
                font_id: FontId(1),
                glyphs: indices
                    .iter()
                    .zip(positions)
                    .enumerate()
                    .map(|(id, (index, x))| ShapedGlyph {
                        id: GlyphId(id as u32),
                        index: *index,
                        position: point(px(x), px(0.)),
                        is_emoji: *index == 3,
                    })
                    .collect(),
            }],
        };
        let (tracked, boundaries) = tracked_layout(text, &native, px(2.));
        assert_eq!(tracked.runs[0].glyphs.len(), native.runs[0].glyphs.len());
        assert_eq!(tracked.runs[0].glyphs[1].position.x, px(0.));
        assert_eq!(tracked.runs[0].glyphs[2].position.x, px(14.));
        assert_eq!(tracked.width, px(87.));
        assert_eq!(boundaries, [0, 3, 7, 8, 11, 12, 13]);
        assert!(!boundaries.contains(&1) && !boundaries.contains(&9));
    }
    #[test]
    fn tracked_text_latin_clamp_uses_tracked_width_and_word_breaks() {
        let text = "Alpha beta gamma delta epsilon";
        let lines = plan_lines(text, Some(100.), Some(2), false, measure(2.));
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], "Alpha");
        assert!(lines[1].ends_with('…'));
        assert!(lines.iter().all(|line| measure(2.)(line).width <= 100.));
        assert_ne!(lines, plan_lines(text, Some(100.), Some(2), false, measure(0.)));
    }
    #[test]
    fn tracked_text_cjk_clamp_respects_punctuation_and_graphemes() {
        let text = "暮色回声，音乐播放器长标题示例";
        let lines = plan_lines(text, Some(40.), Some(2), false, measure(0.));
        assert_eq!(lines.len(), 2);
        assert!(!lines[1].starts_with('，'));
        assert!(lines[1].ends_with('…'));
        let family = "👩‍👩‍👧‍👦e\u{301}🙂暮色回声";
        let lines = plan_lines(family, Some(25.), Some(2), false, measure(0.));
        assert_eq!(lines[0], "👩‍👩‍👧‍👦e\u{301}");
        assert_eq!(lines[1], "🙂…");
        assert_eq!(collapse_whitespace("  A\nB\tC\u{a0}D  "), "A B C\u{a0}D");
    }
    #[test]
    fn tracked_text_pre_line_preserves_breaks_and_clamps_the_complete_block() {
        let text = "  First  line\r\n\r\nSecond\nThird\n";
        assert_eq!(plan_text_lines(text, Some(200.), Some(10), true, false, measure(0.)), ["First line", "", "Second", "Third"]);
        assert_eq!(plan_text_lines(text, Some(200.), Some(3), true, false, measure(0.)), ["First line", "", "Second…"]);
        assert_eq!(plan_text_lines(text, Some(1000.), Some(3), false, false, measure(0.)), ["First line Second Third"]);
        assert_eq!(plan_text_lines("", Some(100.), Some(3), true, false, measure(0.)), [""]);
    }
    #[test]
    fn block_clamp_cannot_show_part_of_a_word_from_the_next_line() {
        assert_eq!(plan_lines("ABCD E", Some(27.5), Some(1), true, measure(-1.)), ["A…"]);
        let narrow_dash = |text:&str| Metrics {
            width: text.chars().map(|c| match c {' '=>4.,'—'=>3.,'…'=>11.,_=>10.}).sum(),
            tracking: 0.,
            boundaries: text.char_indices().map(|(i,_)|i).chain([text.len()]).collect(),
        };
        assert_eq!(plan_lines("AB — longword", Some(35.), Some(1), true, narrow_dash), ["AB …"]);
        let title = "After Rain — The Complete Observations";
        assert_eq!(plan_lines(title, Some(210.), Some(1), true, measure(0.)), ["After Rain — The…"]);
        assert_eq!(plan_lines(title, Some(210.), Some(1), false, measure(0.)), ["After Rain — The Com…"]);
        assert_eq!(plan_lines("Observation sequence", Some(60.), Some(1), true, measure(0.)), ["Obser…"]);
    }
    #[test]
    fn zoomed_lines_wrap_and_sit_where_text_shaped_at_that_size_would() {
        use gpui::{Bounds, TextAlign, size};
        // Ten clusters of 10 px fill 100 px, and 104 px once drawn at 104%.
        let text = "一二三四五六七八九十";
        let wrap = |width, zoom| plan_lines(text, Some(super::unzoomed(width, zoom)), Some(usize::MAX), false, measure(0.)).len();
        assert_eq!((wrap(100., 1.), wrap(100., 1.04), wrap(104., 1.04)), (1, 2, 1));
        let line = LineLayout { font_size: px(20.), width: px(100.), ascent: px(16.), descent: px(4.), len: text.len(), runs: vec![] };
        let row = Bounds::new(point(px(10.), px(50.)), size(px(200.), px(30.)));
        let at = |align, zoom| super::zoomed_origin(&line, row, align, zoom);
        // Unzoomed this is the ordinary baseline: half the leading plus the ascent.
        assert_eq!(at(TextAlign::Left, 1.), point(px(10.), px(50. + 5. + 16.)));
        assert_eq!(at(TextAlign::Left, 1.5), point(px(10.), px(50. + 0. + 24.)));
        assert_eq!(at(TextAlign::Center, 1.5).x, px(35.));
        assert_eq!(at(TextAlign::Right, 1.5).x, px(60.));
    }
    #[test]
    fn terminal_paint_uses_utf8_boundaries_and_ignores_a_clipped_suffix() {
        let ink = gpui::black();
        let accent = gpui::white();
        let (runs, count) = text_decorations("回声。", ink, Some(('。', accent)));
        assert_eq!(count, 2);
        assert_eq!((runs[0].len, runs[0].color), (6, ink));
        assert_eq!((runs[1].len, runs[1].color), (3, accent));
        let (runs, count) = text_decorations("回…", ink, Some(('。', accent)));
        assert_eq!((count, runs[0].len, runs[0].color), (1, 6, ink));
        let (runs, count) = text_decorations("。", ink, Some(('。', accent)));
        assert_eq!((count, runs[0].len, runs[0].color), (1, 3, accent));
    }
    #[test]
    fn selection_paint_preserves_unselected_utf8_runs_and_terminal_color() {
        let ink = gpui::black();
        let accent = gpui::rgb(0xff6600).into();
        let colors = super::selection::Colors { background: gpui::rgb(0x0078d7).into(), foreground: gpui::white() };
        let (runs, count) = text_decorations("回声。", ink, Some(('。', accent)));
        let selected = super::selection::decorate(&runs[..count], 3..6, colors);
        assert_eq!(selected.iter().map(|run|(run.len,run.color,run.background_color)).collect::<Vec<_>>(),
            [(3,ink,None),(3,colors.foreground,Some(colors.background)),(3,accent,None)]);
        let selected = super::selection::decorate(&runs[..count], 3..9, colors);
        assert_eq!(selected.iter().map(|run|run.len).sum::<u32>(), "回声。".len() as u32);
        assert_eq!((selected[2].color, selected[2].background_color), (colors.foreground, Some(colors.background)));
    }
}
