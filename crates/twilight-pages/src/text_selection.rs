//! Optional selection over the exact shaped rows used by TrackedText.
use gpui::{Bounds, FocusHandle, LineLayout, Pixels, Point, TextAlign, point, px, size};
use std::{cell::RefCell, ops::Range, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy)]
pub(crate) struct Colors {
    pub background: gpui::Hsla,
    pub foreground: gpui::Hsla,
}
impl Colors {
    pub fn system() -> Self {
        #[cfg(windows)]
        {
            use windows::Win32::Graphics::Gdi::{COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, GetSysColor};
            // Read when painting so a system color change is reflected on the next frame.
            Self {
                background: colorref(unsafe { GetSysColor(COLOR_HIGHLIGHT) }),
                foreground: colorref(unsafe { GetSysColor(COLOR_HIGHLIGHTTEXT) }),
            }
        }
        #[cfg(not(windows))]
        Self { background: gpui::rgb(0x0078d7).into(), foreground: gpui::white() }
    }
    pub fn audit(self) -> serde_json::Value {
        let bytes = |color: gpui::Hsla| {
            let color: gpui::Rgba = color.into();
            [color.r, color.g, color.b, color.a].map(|channel| (channel * 255.).round() as u8)
        };
        serde_json::json!({"background":bytes(self.background),"foreground":bytes(self.foreground)})
    }
}
#[cfg(any(windows, test))]
fn colorref(value: u32) -> gpui::Hsla {
    gpui::rgb((value & 0xff) << 16 | value & 0xff00 | (value >> 16) & 0xff).into()
}

pub(crate) fn decorate(runs: &[gpui::DecorationRun], selected: Range<usize>, colors: Colors) -> Vec<gpui::DecorationRun> {
    let mut result = Vec::with_capacity(runs.len() + 2);
    let mut start = 0;
    for run in runs {
        let end = start + run.len as usize;
        let cuts = [start, selected.start.clamp(start, end), selected.end.clamp(start, end), end];
        for pair in cuts.windows(2).filter(|pair| pair[0] < pair[1]) {
            let mut part = run.clone();
            part.len = (pair[1] - pair[0]) as u32;
            if pair[0] >= selected.start && pair[1] <= selected.end {
                part.background_color = Some(colors.background);
                part.color = colors.foreground;
            }
            result.push(part);
        }
        start = end;
    }
    result
}

#[derive(Clone)]
pub(crate) struct Span {
    pub document: Rc<RefCell<Document>>,
    pub index: usize,
    pub focus: FocusHandle,
    pub cursor: gpui::CursorStyle,
}
#[derive(Default)]
pub(crate) struct Document {
    parts: Vec<(String, String)>,
    rows: Vec<Vec<Row>>,
    anchor: Option<(usize, usize)>,
    head: Option<(usize, usize)>,
    pointer: Option<(usize, Point<Pixels>)>,
    dragged: bool,
    pub focus: Option<FocusHandle>,
}
struct Row {
    bounds: Bounds<Pixels>,
    start: usize,
    end: usize,
    line: LineLayout,
}
impl Document {
    pub fn sync(&mut self, parts: Vec<(String, String)>) {
        if self.parts != parts {
            self.rows = (0..parts.len()).map(|_|Vec::new()).collect();
            self.parts = parts;
            self.clear();
        }
    }
    pub fn clear(&mut self) {
        self.anchor = None; self.head = None; self.pointer = None; self.dragged = false;
    }
    pub fn selected_text(&self) -> Option<String> {
        let (start,end)=self.range()?;
        let mut text=String::new();
        for index in start.0..=end.0 {
            let (part,separator)=&self.parts[index];
            let a=if index==start.0 {start.1}else{0};
            let b=if index==end.0 {end.1}else{part.len()};
            text.push_str(&part[a..b]);
            if index<end.0 {text.push_str(separator);}
        }
        (!text.is_empty()).then_some(text)
    }
    fn range(&self) -> Option<((usize,usize),(usize,usize))> {
        let a=self.anchor?;let b=self.head?;
        (a!=b).then_some((a.min(b),a.max(b)))
    }
    pub fn allow_click(&self, index: usize) -> bool {
        !self.dragged && self.range().is_none_or(|(a,b)|index<a.0 || index>b.0)
    }
    pub fn row_selection(&self,index:usize,row:usize)->Option<Range<usize>> {
        let (a,b)=self.range()?;
        if index<a.0 || index>b.0 {return None;}
        let row=self.rows.get(index)?.get(row)?;
        let start=(if index==a.0 {a.1}else{0}).max(row.start).min(row.end);
        let end=(if index==b.0 {b.1}else{self.parts[index].0.len()}).max(row.start).min(row.end);
        (end>start).then_some(start-row.start..end-row.start)
    }
    pub fn set_rows(&mut self,index:usize,bounds:Bounds<Pixels>,height:Pixels,align:TextAlign,rows:&[(String,LineLayout)]) {
        let Some((source,_))=self.parts.get(index) else{return;};
        let mut cursor=0;
        self.rows[index]=rows.iter().enumerate().map(|(number,(text,line))| {
            let visible=text.strip_suffix('…').unwrap_or(text);
            let start=source[cursor..].find(visible).map_or(cursor,|offset|cursor+offset);
            let end=(start+visible.len()).min(source.len());cursor=end;
            let shift=match align {TextAlign::Center=>(bounds.size.width-line.width)/2.,TextAlign::Right=>bounds.size.width-line.width,_=>px(0.)};
            Row {bounds:Bounds::new(bounds.origin+point(shift,height*number as f32),size(line.width,height)),start,end,
                line:LineLayout {font_size:line.font_size,width:line.width,ascent:line.ascent,descent:line.descent,runs:line.runs.clone(),len:line.len}}
        }).collect();
    }
    fn hit(&self,p:Point<Pixels>)->Option<(usize,usize)> {
        let (index,row)=self.rows.iter().enumerate().flat_map(|(index,rows)|rows.iter().map(move |row|(index,row)))
            .min_by(|(_,a),(_,b)| {
                let distance=|row:&Row| {
                    let dx=(row.bounds.left()-p.x).max(px(0.)).max(p.x-row.bounds.right()).as_f32();
                    let dy=(row.bounds.top()-p.y).max(px(0.)).max(p.y-row.bounds.bottom()).as_f32();
                    dy*dy+dx*dx
                };
                distance(a).total_cmp(&distance(b))
            })?;
        let byte=(row.start+row.line.closest_index_for_x(p.x-row.bounds.left())).min(row.end);
        let source=&self.parts[index].0;
        let boundary=source.grapheme_indices(true).map(|(i,_)|i).chain(std::iter::once(source.len()))
            .min_by_key(|i|i.abs_diff(byte)).unwrap_or(0);
        Some((index,boundary))
    }
    pub fn begin(&mut self,index:usize,p:Point<Pixels>,clicks:usize) {
        let Some(at)=self.hit(p) else{return;};
        self.anchor=Some(at);self.head=Some(at);self.pointer=Some((index,p));self.dragged=false;
        if clicks>=2 {
            let text=&self.parts[at.0].0;
            let range=if clicks>=3 {0..text.len()} else {
                text.split_word_bound_indices().find(|(i,s)|*i<=at.1 && at.1<i+s.len())
                    .map_or(at.1..at.1,|(i,s)|i..i+s.len())
            };
            self.anchor=Some((at.0,range.start));self.head=Some((at.0,range.end));
        }
    }
    pub fn drag(&mut self,index:usize,p:Point<Pixels>) -> bool {
        let Some((owner,start))=self.pointer else{return false;};
        if owner!=index {return false;}
        if ((p.x-start.x).as_f32().powi(2)+(p.y-start.y).as_f32().powi(2)).sqrt()>4. {self.dragged=true;}
        if !self.dragged {return false;}
        let next=self.hit(p);
        let changed=next!=self.head;self.head=next;changed
    }
    pub fn end(&mut self,index:usize) {if self.pointer.is_some_and(|(owner,_)|owner==index){self.pointer=None;}}
    pub fn audit(&self)->serde_json::Value {
        serde_json::json!({"selected":self.selected_text(),"dragged":self.dragged,
            "parts":self.parts.iter().enumerate().map(|(index,(text,_))|serde_json::json!({"text":text,
                "rows":self.rows[index].iter().map(|row|serde_json::json!({"start":row.start,"end":row.end,
                    "bounds":[row.bounds.left().as_f32(),row.bounds.top().as_f32(),row.bounds.size.width.as_f32(),row.bounds.size.height.as_f32()]})).collect::<Vec<_>>()
            })).collect::<Vec<_>>()})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn system_colorref_preserves_rgb_order_and_opaque_alpha() {
        let color: gpui::Rgba = colorref(0x00d77800).into();
        assert_eq!([color.r, color.g, color.b, color.a].map(|channel| (channel * 255.).round() as u8), [0, 120, 215, 255]);
    }
    #[test]
    fn selection_copies_unicode_and_crosses_metadata_separators() {
        let mut doc=Document::default();
        doc.sync(vec![("Title 😀 中文".into(),"\n".into()),("Artist".into()," / ".into()),("歌手".into(),"\n".into()),("Album".into(),"".into())]);
        doc.anchor=Some((0,6));doc.head=Some((2,"歌手".len()));
        assert_eq!(doc.selected_text().as_deref(),Some("😀 中文\nArtist / 歌手"));
        assert!(!doc.allow_click(1));assert!(doc.allow_click(3));
        std::mem::swap(&mut doc.anchor,&mut doc.head);
        assert_eq!(doc.selected_text().as_deref(),Some("😀 中文\nArtist / 歌手"));
        doc.sync(vec![("New track".into(),"".into())]);
        assert_eq!(doc.selected_text(),None);
    }
}
