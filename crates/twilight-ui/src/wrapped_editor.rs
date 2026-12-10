//! Text, selection and native IME rectangles use the same shaped paragraphs.
use super::*;
use gpui::{Hsla, WrappedLine};
#[derive(Default)]
pub(super) struct Wrapped {
    lines: Vec<(usize, Pixels, WrappedLine)>,
    height: Pixels,
    pub(super) metrics: Option<(f32, f32)>,
    pub(super) width: Pixels,
    pub(super) view_height: Pixels,
    pub(super) scroll_y: Pixels,
    pub(super) follow_cursor: bool,
    align: TextAlign,
    presentation: Option<gpui::PreparedCssText>,
}
impl Wrapped {
    pub(super) fn line_height(&self) -> Pixels {
        px(self.metrics.map_or(24.5, |m| m.0))
    }
    pub(super) fn shape(
        &mut self,
        text: &str,
        mut run: TextRun,
        font: Pixels,
        bounds: Bounds<Pixels>,
        cursor: usize,
        selection: Option<(Range<usize>, Hsla)>,
        w: &Window,
    ) {
        let h = self.line_height();
        let width = bounds.size.width.max(px(1.));
        self.lines.clear();
        let text_style=w.text_style();
        self.align=text_style.text_align;
        self.presentation=text_style.css_text.as_ref().map(|css|css.prepare(text,std::slice::from_ref(&run)));
        let selection=selection.map(|(range,color)|(self.presentation.as_ref().map_or(range.clone(),|p|p.rendered_index(range.start)..p.rendered_index(range.end)),color));
        let text=self.presentation.as_ref().map_or(text,|p|p.text.as_ref());
        let mut offset = 0;
        let mut y = px(0.);
        for paragraph in text.split('\n') {
            run.len = paragraph.len();
            let selected = selection.as_ref().map(|(r,color)|(r.start.saturating_sub(offset).min(paragraph.len())..r.end.saturating_sub(offset).min(paragraph.len()),*color));
            let runs = selected_runs(&run,selected);
            if let Ok(mut lines) = w.text_system().shape_text(
                paragraph.to_owned().into(),
                font,
                &runs,
                if text_style.css_text.is_some(){None}else{Some(width)},
                None,
            ) && let Some(mut line) = lines.pop()
            {
                if let Some(css)=&text_style.css_text && css.wraps() {
                    line.rewrap_css(width,None,css);
                }
                let top = y;
                y += line.size(h).height;
                self.lines.push((offset, top, line));
            }
            offset += paragraph.len() + 1;
        }
        self.view_height = bounds.size.height;
        self.width = width;
        self.height = y;
        if self.follow_cursor {
            let y = self.position(cursor).y;
            self.scroll_y = self.scroll_y.min(y).max(y + h - self.view_height);
            self.follow_cursor = false;
        }
        self.scroll(px(0.));
    }
    pub(super) fn scroll(&mut self, delta: Pixels) -> bool {
        let y = (self.scroll_y + delta)
            .max(px(0.))
            .min((self.height - self.view_height).max(px(0.)));
        let changed = self.scroll_y != y;
        self.scroll_y = y;
        changed
    }
    pub(super) fn position(&self, index: usize) -> Point<Pixels> {
        let index=self.presentation.as_ref().map_or(index,|p|p.rendered_index(index));
        let n = self
            .lines
            .partition_point(|(o, _, _)| *o <= index)
            .saturating_sub(1);
        self.lines.get(n).map_or_else(
            || point(px(0.), px(0.)),
            |(o, y, l)| {
                let mut position=l.position_for_index(
                        index.saturating_sub(*o).min(l.len()),
                        self.line_height(),
                    )
                    .unwrap_or_default();
                position.x+=l.alignment_offset((position.y/self.line_height()) as usize,self.width,self.align);
                point(px(0.),*y)+position
            },
        )
    }
    pub(super) fn index(&self, p: Point<Pixels>) -> usize {
        if p.y < px(0.) {
            return 0;
        }
        let n = self
            .lines
            .partition_point(|(_, y, _)| *y <= p.y)
            .saturating_sub(1);
        let index=self.lines.get(n).map_or(0, |(o, y, l)| {
            o + if p.y >= self.height {
                l.len()
            } else {
                let row=((p.y-*y)/self.line_height()) as usize;
                l.closest_index_for_position(point(p.x-l.alignment_offset(row,self.width,self.align), p.y - *y), self.line_height())
                    .unwrap_or_else(|i| i)
                    .min(l.len())
            }
        });
        self.presentation.as_ref().map_or(index,|p|p.source_index(index))
    }
    fn highlight(
        &self,
        r: Range<usize>,
        origin: Point<Pixels>,
        bounds: Bounds<Pixels>,
        color: Hsla,
        underline: bool,
        w: &mut Window,
    ) {
        if r.is_empty() {
            return;
        }
        let h = self.line_height();
        let start = self.position(r.start);
        let end = self.position(r.end);
        let mut top = start
            .y
            .max(self.scroll_y - px(self.scroll_y.as_f32() % h.as_f32()));
        while top <= end.y && origin.y + top < bounds.bottom() {
            let paragraph=self.lines.partition_point(|(_,y,_)|*y<=top).saturating_sub(1);
            let (row_left,row_right)=self.lines.get(paragraph).map_or((px(0.),self.width),|(_,y,line)| {
                let row=((top-*y)/h) as usize;
                let left=line.alignment_offset(row,self.width,self.align);
                let width=match self.align {TextAlign::Left=>self.width,TextAlign::Center=>self.width-left*2.,TextAlign::Right=>self.width-left};
                (left,left+width)
            });
            let x = if top == start.y { start.x } else { row_left };
            let right = if top == end.y { end.x } else { row_right };
            if right > x {
                w.paint_quad(fill(
                    Bounds::new(
                        origin + point(x, top + if underline { h - px(1.) } else { px(0.) }),
                        size(right - x, if underline { px(1.) } else { h }),
                    ),
                    color,
                ))
            }
            top += h;
        }
    }
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    pub(super) fn paint(
        &self,
        origin: Point<Pixels>,
        bounds: Bounds<Pixels>,
        caret: Option<(Range<usize>, usize, Option<Range<usize>>)>,
        fg: Hsla,
        accent: Hsla,
        caret_color: Hsla,
        w: &mut Window,
        cx: &mut App,
    ) {
        let h = self.line_height();
        if let Some((sel, _, _)) = &caret {
            self.highlight(sel.clone(), origin, bounds, accent, false, w)
        }
        for (_, y, line) in &self.lines {
            let p = origin + point(px(0.), *y);
            if p.y >= bounds.bottom() {
                break;
            }
            if p.y + line.size(h).height > bounds.top() {
                let _ = line.paint(p, h, self.align, Some(bounds), w, cx);
                if let Some(decoration)=&w.text_style().css_decoration {
                    decoration.paint_wrapped(line,p,self.width,h,self.align,w);
                }
            }
        }
        if let Some((_, i, marked)) = caret {
            w.paint_quad(fill(
                Bounds::new(
                    origin + self.position(i) + point(px(0.), px(1.)),
                    size(px(1.), h - px(2.)),
                ),
                caret_color,
            ));
            if let Some(r) = marked {
                self.highlight(r, origin, bounds, fg, true, w);
            }
        }
        if self.height > self.view_height {
            let track = self.view_height.as_f32();
            let ratio = track / self.height.as_f32();
            w.paint_quad(fill(
                Bounds::new(
                    point(
                        bounds.right() - px(3.),
                        bounds.top() + self.scroll_y * ratio,
                    ),
                    size(px(3.), px(track * ratio)),
                ),
                fg.opacity(0.28),
            ));
        }
    }
}
