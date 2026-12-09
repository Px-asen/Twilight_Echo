//! Album line covers follow the source's 350 ms hold and 950 ms ordered reveal.
use gpui::{prelude::*, *};
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Copy, Debug)]
struct Cover {
    order: usize,
    row: usize,
    bounds: Bounds<Pixels>,
}
#[derive(Default)]
struct Data {
    elapsed: f32,
    active: bool,
    covers: Vec<Cover>,
}
#[derive(Clone, Default)]
pub(super) struct Redaction(Rc<RefCell<Data>>);

fn ink_height(font: f32) -> f32 {
    // Pinned MiSans hhea is 1044/-282 at 1000 upem. Chromium rounds the
    // ascent and descent independently when forming DOM Range line boxes.
    (font * 1.044).round() + (font * 0.282).round()
}

fn reveal(progress: f32, order: usize, total: usize) -> f32 {
    let delay = order as f32 / total.saturating_sub(1).max(1) as f32 * 0.22;
    let t = ((progress - delay) / 0.78).clamp(0., 1.);
    if t < 0.2 {
        0.4 * (t / 0.2).powi(2)
    } else {
        1. - 0.6 * ((1. - t) / 0.8).powf(16. / 3.)
    }
}
impl Redaction {
    pub fn reset(&self, reduced: bool) {
        *self.0.borrow_mut() = Data {
            active: !reduced,
            ..Default::default()
        };
    }
    pub fn finish(&self) {
        self.0.borrow_mut().active = false;
    }
    pub fn begin_frame(&self, dt: f32, visible: bool, reduced: bool) {
        let mut data = self.0.borrow_mut();
        data.covers.clear();
        if reduced {
            data.active = false;
        }
        if data.active && visible {
            data.elapsed += dt;
            if data.elapsed >= 1.3 {
                data.active = false;
            }
        }
    }
    pub fn text(&self, order: usize, text: impl Into<SharedString>) -> RedactedText {
        let text = text.into();
        RedactedText {
            inner: StyledText::new(text.clone()),
            order,
            redaction: self.clone(),
            font_size: px(12.),
        }
    }
    pub fn fractional_text(
        &self,
        order: usize,
        text: impl Into<SharedString>,
        pre_line: bool,
    ) -> FractionalText {
        let text = text.into();
        let collapse = |s: &str| s.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
        let text = if pre_line {
            text.replace("\r\n", "\n")
                .replace('\r', "\n")
                .split('\n')
                .map(collapse)
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            collapse(&text)
        };
        FractionalText {
            text: text.into(),
            order,
            redaction: self.clone(),
        }
    }
    pub fn title_rows(
        &self,
        order: usize,
        bounds: Bounds<Pixels>,
        text: &str,
        font: f32,
        line: f32,
        tracking: f32,
        window: &Window,
    ) {
        if !self.0.borrow().active {
            return;
        }
        let rows = super::title_layout::lines(text, bounds.size.width.as_f32(), |s| {
            super::title_layout::shape(s, font, tracking, FontWeight::SEMIBOLD, window)
                .width
                .as_f32()
        });
        for (i, row) in rows.iter().enumerate() {
            let width =
                super::title_layout::shape(row, font, tracking, FontWeight::SEMIBOLD, window)
                    .width
                    .as_f32();
            self.add(
                order,
                i,
                bounds.origin + point(px(0.), px(i as f32 * line)),
                width,
                font,
                line,
                bounds.size.width,
            );
        }
    }
    fn add(
        &self,
        order: usize,
        row: usize,
        origin: Point<Pixels>,
        width: f32,
        font: f32,
        line: f32,
        limit: Pixels,
    ) {
        // Chromium Range covers the font's em ascent/descent, independently of
        // CSS line-height, then the authored mask adds one pixel on each side.
        let ink = ink_height(font);
        self.0.borrow_mut().covers.push(Cover {
            order,
            row,
            bounds: Bounds::new(
                origin + point(px(0.), px((line - ink) * 0.5 - 1.)),
                size(px((width + 1.).min(limit.as_f32())), px(ink + 2.)),
            ),
        });
    }
    pub fn layer(&self, ink: Hsla) -> AnyElement {
        let state = self.clone();
        canvas(|_,_,_|{},move|bounds,_,window,cx| {
            let data=state.0.borrow();
            let mut covers=data.covers.clone();covers.sort_by_key(|c|(c.order,c.row));
            let progress=((data.elapsed-0.35)/0.95).clamp(0.,1.);
            if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
                cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("rhine-redaction".into(),serde_json::json!({"active":data.active,"elapsed":data.elapsed,"progress":progress,"covers":covers.iter().enumerate().map(|(i,c)|serde_json::json!({"order":c.order,"row":c.row,"box":[c.bounds.left().as_f32(),c.bounds.top().as_f32(),c.bounds.size.width.as_f32(),c.bounds.size.height.as_f32()],"reveal":reveal(progress,i,covers.len())})).collect::<Vec<_>>()} ).to_string());
            }
            if !data.active {return;}
            window.with_content_mask(Some(ContentMask{bounds}),|window| {
                for (i,cover) in covers.iter().enumerate() {
                    let shift=cover.bounds.size.width*reveal(progress,i,covers.len())*1.01;
                    let width=(cover.bounds.size.width-shift).max(px(0.));
                    if width>px(0.) {window.paint_quad(fill(Bounds::new(cover.bounds.origin+point(shift,px(0.)),size(width,cover.bounds.size.height)),ink));}
                }
            });
        }).absolute().inset_0().into_any_element()
    }
}

/// The source's fractional CSS line-height applies to each wrapped row. Use the
/// same native wrap boundaries for painting, height and the reveal covers.
pub(super) struct FractionalText {
    text: SharedString,
    order: usize,
    redaction: Redaction,
}
pub(super) struct FractionalLayout {
    lines: Vec<WrappedLine>,
    height: Pixels,
    font: Pixels,
    align: TextAlign,
}
impl Element for FractionalText {
    type RequestLayoutState = Rc<RefCell<Option<FractionalLayout>>>;
    type PrepaintState = ();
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
        _: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let state = Rc::new(RefCell::new(None));
        let output = state.clone();
        let text = self.text.clone();
        let style = window.text_style();
        let font = style.font_size.to_pixels(window.rem_size());
        let height = style.line_height.to_pixels(font.into(), window.rem_size());
        let id = window.request_measured_layout_with_fractional_height(
            Default::default(),
            move |known: Size<Option<Pixels>>, available: Size<AvailableSpace>, window, _| {
                let width = known.width.or(match available.width {
                    AvailableSpace::Definite(w) => Some(w),
                    AvailableSpace::MinContent => Some(px(0.)),
                    AvailableSpace::MaxContent => None,
                });
                let mut run = style.to_run(text.len());
                run.font.features = FontFeatures(std::sync::Arc::new(vec![("kern".into(), 1)]));
                // CSS excludes a collapsible trailing space from line fitting.
                // GPUI's generic word wrapper includes it and can move a final
                // word to the next row even when its visible glyphs fit.
                let mut lines = Vec::new();
                for paragraph in text.split('\n') {
                    let rows = if paragraph.is_empty() {
                        vec![String::new()]
                    } else if let Some(width) = width {
                        super::title_layout::lines(paragraph, width.as_f32(), |s| {
                            let mut row_run = run.clone();
                            row_run.len = s.len();
                            window
                                .text_system()
                                .shape_line(s.to_owned().into(), font, &[row_run], None)
                                .width
                                .as_f32()
                        })
                    } else {
                        vec![paragraph.to_owned()]
                    };
                    for row in rows {
                        let mut row_run = run.clone();
                        row_run.len = row.len();
                        lines.extend(
                            window
                                .text_system()
                                .shape_text(row.into(), font, &[row_run], None, None)
                                .unwrap_or_default(),
                        );
                    }
                }
                let mut size: Size<Pixels> = Size::default();
                for line in &lines {
                    let s = line.size(height);
                    size.width = size.width.max(s.width);
                    size.height += s.height;
                }
                *output.borrow_mut() = Some(FractionalLayout {
                    lines,
                    height,
                    font,
                    align: style.text_align,
                });
                size
            },
        );
        (id, state)
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        _: &mut Window,
        cx: &mut App,
    ) {
        let data = state.borrow();
        let Some(layout) = data.as_ref() else {
            return;
        };
        let mut row = 0;
        let mut rows = Vec::new();
        for wrapped in &layout.lines {
            let native = &wrapped.unwrapped_layout;
            let mut start = 0;
            for end in wrapped
                .wrap_boundaries
                .iter()
                .map(|b| native.runs[b.run_ix].glyphs[b.glyph_ix].index)
                .chain(std::iter::once(native.len))
            {
                let width = (native.x_for_index(end) - native.x_for_index(start)).as_f32();
                let origin = bounds.origin + point(px(0.), layout.height * row as f32);
                rows.push(serde_json::json!({"row":row,"width":width,"y":origin.y.as_f32()}));
                if width > 0. && self.redaction.0.borrow().active {
                    self.redaction.add(
                        self.order,
                        row,
                        origin,
                        width,
                        layout.font.as_f32(),
                        layout.height.as_f32(),
                        bounds.size.width,
                    );
                }
                start = end;
                row += 1;
            }
        }
        if cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
        {
            let a = cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
            a.values.insert(format!("rhine-album-text-{}",self.order),serde_json::json!({"text":self.text,"lineHeight":layout.height.as_f32(),"box":[bounds.left().as_f32(),bounds.top().as_f32(),bounds.size.width.as_f32(),bounds.size.height.as_f32()],"rows":rows}).to_string());
        }
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let data = state.borrow();
        let Some(layout) = data.as_ref() else {
            return;
        };
        let mut origin = bounds.origin;
        for line in &layout.lines {
            let _ = line.paint(
                origin,
                layout.height,
                layout.align,
                Some(bounds),
                window,
                cx,
            );
            origin.y += line.size(layout.height).height;
        }
    }
}

pub(super) struct RedactedText {
    inner: StyledText,
    order: usize,
    redaction: Redaction,
    font_size: Pixels,
}
impl Element for RedactedText {
    type RequestLayoutState = <StyledText as Element>::RequestLayoutState;
    type PrepaintState = <StyledText as Element>::PrepaintState;
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.font_size = window.text_style().font_size.to_pixels(window.rem_size());
        self.inner.request_layout(id, inspector, window, cx)
    }
    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let result = self
            .inner
            .prepaint(id, inspector, bounds, state, window, cx);
        if self.redaction.0.borrow().active {
            let layout = self.inner.layout();
            let line = layout.line_height().as_f32();
            let mut row = 0;
            for wrapped in layout.line_layouts() {
                let native = &wrapped.unwrapped_layout;
                let mut start = 0;
                for end in wrapped
                    .wrap_boundaries
                    .iter()
                    .map(|b| native.runs[b.run_ix].glyphs[b.glyph_ix].index)
                    .chain(std::iter::once(native.len))
                {
                    let width = (native.x_for_index(end) - native.x_for_index(start)).as_f32();
                    if width > 0. {
                        self.redaction.add(
                            self.order,
                            row,
                            bounds.origin + point(px(0.), px(row as f32 * line)),
                            width,
                            self.font_size.as_f32(),
                            line,
                            bounds.size.width,
                        );
                    }
                    start = end;
                    row += 1;
                }
            }
        }
        result
    }
    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner
            .paint(id, inspector, bounds, state, prepaint, window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::{Redaction, ink_height, reveal};
    #[test]
    fn reveal_holds_staggers_and_finishes_without_restart_on_resize() {
        assert_eq!(ink_height(10.), 13.);
        assert_eq!(ink_height(11.), 14.);
        assert_eq!(ink_height(12.), 16.);
        assert_eq!(ink_height(24.), 32.);
        let s = Redaction::default();
        s.reset(false);
        s.begin_frame(0.2, true, false);
        assert!(s.0.borrow().active);
        assert_eq!(reveal(0., 0, 4), 0.);
        assert!(reveal(0.3, 0, 4) > reveal(0.3, 3, 4));
        s.begin_frame(0.2, false, false);
        assert!((s.0.borrow().elapsed - 0.2).abs() < 0.0001);
        s.begin_frame(1.1, true, false);
        assert!(!s.0.borrow().active);
        s.reset(false);
        s.begin_frame(0., true, true);
        assert!(!s.0.borrow().active);
        assert_eq!(reveal(1., 3, 4), 1.);
    }
}
