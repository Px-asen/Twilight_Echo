use super::*;
use super::focus::CurationAction;
use gpui::{AnyElement,FontWeight,MouseButton,SharedString,px};
use twilight_ui::{ActiveLocaleState,UiLocale};
impl LocalPagesView {
    pub(super) fn render_original_focus_panel(&self,bg:gpui::Rgba,border:gpui::Rgba,pill:gpui::Rgba,muted:gpui::Rgba,cx:&mut Context<Self>)->AnyElement{
        let locale=ActiveLocaleState::current(cx);let en=locale.is_en();let c=&self.model.curation;let page=&c.original_focus_page;
        let total=page["total"].as_u64().unwrap_or(0) as usize;let offset=page["offset"].as_u64().unwrap_or(0) as usize;
        let mut body=div().id("original-focus-results").flex().flex_col().gap(px(8.)).p(px(16.)).bg(bg).rounded(px(12.)).border_1().border_color(border);
        let actions=self.actions.clone();let play=self.actions.clone();
        body=body.child(div().flex().justify_between().items_center().child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(if c.original_focus_loading{if en{"Loading saved Focus…".into()}else{"正在读取已保存的 Focus…".into()}}else if en{format!("{total} matching items")}else{format!("匹配 {total} 个音乐条目")})).child(div().flex().gap(px(8.)).child(div().id("original-focus-play").px(px(12.)).py(px(7.)).rounded(px(8.)).bg(pill).cursor_pointer().on_mouse_down(MouseButton::Left,move|_,_,_|play.dispatch(&LocalPagesAction::Curation(CurationAction::FocusPlay))).child(if en{"Play results"}else{"播放筛选结果"})).child(div().id("original-focus-clear").px(px(12.)).py(px(7.)).cursor_pointer().on_mouse_down(MouseButton::Left,move|_,_,_|actions.dispatch(&LocalPagesAction::Curation(CurationAction::FocusClear))).child(if en{"Clear"}else{"清除"}))));
        if let Some(error)=&c.focus_error {body=body.child(div().text_color(rgb(0xf87171)).child(error.clone()));}
        for row in page["items"].as_array().into_iter().flatten(){let source=row["sourceId"].as_str().map(str::to_owned);let actions=self.actions.clone();let id=row["id"].as_str().unwrap_or("").to_owned();
            body=body.child(div().id(SharedString::from(format!("original-focus-{id}"))).flex().items_center().justify_between().gap(px(12.)).py(px(7.)).border_b_1().border_color(border).child(div().flex_1().min_w_0().child(div().text_size(px(13.)).child(row["title"].as_str().unwrap_or("").to_owned())).child(div().text_size(px(12.)).text_color(muted).child(row["artist"].as_str().unwrap_or("").to_owned()))).when_some(source,|d,source|d.child(div().id(SharedString::from(format!("original-focus-play-{id}"))).px(px(10.)).py(px(6.)).rounded(px(6.)).bg(pill).cursor_pointer().on_mouse_down(MouseButton::Left,move|_,_,_|actions.dispatch(&LocalPagesAction::Curation(CurationAction::OriginalFocusPlaySource(source.clone())))).child(if en{"Play"}else{"播放"}))));
        }
        let prev=self.actions.clone();let next=self.actions.clone();
        body.child(div().flex().justify_between().items_center().child(div().id("original-focus-prev").cursor_pointer().on_mouse_down(MouseButton::Left,move|_,_,_|prev.dispatch(&LocalPagesAction::Curation(CurationAction::OriginalFocusPage(offset.saturating_sub(50))))).child(if en{"Previous"}else{"上一页"})).child(format!("{}–{} / {total}",if total==0{0}else{offset+1},(offset+50).min(total))).child(div().id("original-focus-next").cursor_pointer().on_mouse_down(MouseButton::Left,move|_,_,_|{if offset+50<total{next.dispatch(&LocalPagesAction::Curation(CurationAction::OriginalFocusPage(offset+50)))}}).child(if en{"Next"}else{"下一页"}))).into_any_element()
    }
}
