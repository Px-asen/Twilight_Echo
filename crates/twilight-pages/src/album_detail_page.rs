//! A single album scroll owner with sticky controls and virtualized shared rows.
use super::*;
use super::super::library_css as css;
use gpui::{App, Element, GlobalElementId, InspectorElementId, LayoutId, Bounds, Point, Pixels, ScrollHandle};
use std::{cell::{Cell,RefCell},rc::Rc};

fn probe_trace(message:impl FnOnce()->String){
    static COUNT:std::sync::atomic::AtomicUsize=std::sync::atomic::AtomicUsize::new(0);
    if std::env::var_os("TWILIGHT_GPUI_STUDIO_ALBUM_CSS").is_some()&&COUNT.fetch_add(1,std::sync::atomic::Ordering::Relaxed)<20 {
        eprintln!("album-layout: {}",message());
    }
}

pub(in crate::local_pages) fn width(window:&mut Window,cx:&mut App)->f32 {
    window.use_keyed_state("album-content-width",cx,|_,_|None::<f32>).read(cx).unwrap_or(window.viewport_size().width.as_f32()-106.)
}

struct Sticky {
    child:Option<AnyElement>,
    top:Rc<Cell<Pixels>>,
    measured:Option<Rc<Cell<Pixels>>>,
    scroll:ScrollHandle,
    layers:Rc<RefCell<Vec<StickyLayer>>>,
    priority:u8,
}
struct StickyLayer { child:AnyElement,offset:Point<Pixels>,mask:gpui::ContentMask<Pixels>,priority:u8 }
impl Sticky {
    fn new(child:impl IntoElement,scroll:ScrollHandle,top:Rc<Cell<Pixels>>,measured:Option<Rc<Cell<Pixels>>>,layers:Rc<RefCell<Vec<StickyLayer>>>,priority:u8)->Self {
        Self{child:Some(child.into_any_element()),top,measured,scroll,layers,priority}
    }
}
impl Element for Sticky {
    type RequestLayoutState=();type PrepaintState=();
    fn id(&self)->Option<gpui::ElementId>{None}
    fn source_location(&self)->Option<&'static std::panic::Location<'static>>{None}
    fn request_layout(&mut self,_:Option<&GlobalElementId>,_:Option<&InspectorElementId>,w:&mut Window,cx:&mut App)->(LayoutId,()) {
        probe_trace(||"sticky request_layout".into());
        (self.child.as_mut().unwrap().request_layout(w,cx),())
    }
    fn prepaint(&mut self,_:Option<&GlobalElementId>,_:Option<&InspectorElementId>,bounds:Bounds<Pixels>,_:&mut (),w:&mut Window,_:&mut App) {
        if let Some(height)=&self.measured{height.set(bounds.size.height);}
        let offset=(self.scroll.bounds().top()+px(68.)+self.top.get()-bounds.top()).max(px(0.));
        let position=w.element_offset()+Point::new(px(0.),offset);
        probe_trace(||format!("sticky prepaint bounds={bounds:?}, scroll={:?}, offset={position:?}",self.scroll.bounds()));
        self.layers.borrow_mut().push(StickyLayer {child:self.child.take().unwrap(),offset:position,mask:w.content_mask(),priority:self.priority});
    }
    fn paint(&mut self,_:Option<&GlobalElementId>,_:Option<&InspectorElementId>,_:Bounds<Pixels>,_:&mut (),_:&mut (),_:&mut Window,_:&mut App){}
}

/// Sticky content paints after this page's rows, inside its shell/modal stacking context.
struct AlbumLayers { child:AnyElement,layers:Rc<RefCell<Vec<StickyLayer>>> }
impl Element for AlbumLayers {
    type RequestLayoutState=();type PrepaintState=();
    fn id(&self)->Option<gpui::ElementId>{None}
    fn source_location(&self)->Option<&'static std::panic::Location<'static>>{None}
    fn request_layout(&mut self,_:Option<&GlobalElementId>,_:Option<&InspectorElementId>,w:&mut Window,cx:&mut App)->(LayoutId,()) {(self.child.request_layout(w,cx),())}
    fn prepaint(&mut self,_:Option<&GlobalElementId>,_:Option<&InspectorElementId>,_:Bounds<Pixels>,_:&mut (),w:&mut Window,cx:&mut App) {
        self.child.prepaint(w,cx);
        let mut layers=self.layers.borrow_mut();
        // Original sticky stacking: table header z=2, toolbar/selection z=5.
        layers.sort_by_key(|layer|layer.priority);
        for layer in layers.iter_mut(){w.with_content_mask(Some(layer.mask),|w|w.with_absolute_element_offset(layer.offset,|w|layer.child.prepaint(w,cx)));}
    }
    fn paint(&mut self,_:Option<&GlobalElementId>,_:Option<&InspectorElementId>,_:Bounds<Pixels>,_:&mut (),_:&mut (),w:&mut Window,cx:&mut App) {
        self.child.paint(w,cx);
        for layer in self.layers.borrow_mut().iter_mut(){w.with_content_mask(Some(layer.mask),|w|layer.child.paint(w,cx));}
    }
}

pub(in crate::local_pages) fn render(view:&LocalPagesView,album:&AlbumSummaryItem,rows:css::PageRows,count:usize,dark:bool,window:&mut Window,cx:&mut Context<LocalPagesView>)->AnyElement {
    let locale=ActiveLocaleState::current(cx);
    let theme=ActiveThemeState::for_window(window,cx).cloned().unwrap_or_default();
    let p=Colors{text:theme.tokens.color("color.neutral.900"),sub:theme.tokens.color("color.neutral.700"),muted:theme.tokens.color("color.neutral.500"),line:theme.palette.card_border,soft:theme.palette.subtle_bg,accent:theme.palette.primary,dark};
    let content_width=width(window,cx);
    probe_trace(||format!("render viewport={:?}, content={content_width}, rows={count}",window.viewport_size()));
    let compact=content_width<=640.;
    let facts=view.model.album_detail_facts.as_ref();
    let duration=facts.and_then(|f|duration_label_for(f.duration_sec,locale));
    let ty=album.type_text(locale);
    let release=album.release_date.as_deref().and_then(date_label);
    let summary=concise_album_with_genres_for(album,ty,release.as_deref(),duration.as_deref(),&album_genres(view,album),locale);
    let hero=super::header::render(view,album,count,content_width,p,window,cx);
    let overview=album_overview(view,album,&summary,p,content_width,window,cx);
    let search=view.actions.clone();let clear=view.actions.clone();
    let focus=window.use_keyed_state("sl-search-focus",cx,|_,cx|cx.focus_handle()).read(cx).clone();
    let input=css::surface(div().w_full().child(BohrInput::new("sl-search",view.model.search_query.clone())
        .prefix_icon(ThemeIconSlot::LibrarySearch).placeholder(l(locale,"搜索本专辑歌曲","Search tracks in this album"))
        .clearable(true).font_size(13.).track_focus(focus).h(px(34.)).w_full().rounded_none().bg(gpui::transparent_black())
        .border_0().px(px(12.))
        .on_change(move|q,_,_|search.dispatch(&LocalPagesAction::SetSearchQuery(q)))
        .on_clear(move|_,_|clear.dispatch(&LocalPagesAction::SetSearchQuery(String::new())))),"input",&["search-input"]);
    let input=css::surface(div().h(px(36.)).w(px(260.)).min_w(px(if compact{0.}else{140.})).when(compact,|d|d.flex_1()).rounded(px(8.)).bg(p.soft).border_1().border_color(p.muted.opacity(0.16)).child(input),"div",&["search-box"]);
    let refresh=css::interactive_defaults(button("sl-refresh",true,LocalPagesAction::RefreshLibrary,&view.actions,window,cx)
        .size(px(34.)).rounded(px(8.)).child(prime_icon("refresh",px(14.),p.muted)),css::semantic("button",&["song-list-refresh"]),None,Some(p.soft),p.accent);
    let toolbar=css::surface(div().w_full().min_h(px(52.)).flex().flex_wrap().items_center().gap_x(px(16.)).gap_y(px(10.)).pb(px(if compact{12.}else{14.})).bg(theme.palette.card_bg).occlude()
        .child(css::surface(div().flex().items_baseline().flex_wrap().gap(px(9.)).flex_shrink_0()
            .child(css::surface(div().text_size(px(19.)).line_height(px(26.6)).font_weight(FontWeight(650.)).text_color(p.text).child(super::header::text("album-tracks-heading-text",l(locale,"歌曲","Tracks"))),"h3",&[]))
            .child(css::surface(div().text_size(px(12.)).text_color(p.muted).child(if locale.is_en(){format!("{count} tracks")}else{format!("{count} 首")}),"span",&[])),"div",&["album-tracks-heading"]))
        .child(css::surface(div().flex_1().min_w_0().flex().items_center().justify_end().gap(px(8.)).when(compact,|d|d.w_full().flex_basis(gpui::relative(1.)))
            .child(refresh).child(view_filters(view,Some(&album.id),p,window,cx)).child(input),"div",&["header-right"])),"div",&["song-list-header","album-detail-toolbar"]);
    let scroll=view.table_scroll.0.borrow().base_handle.clone();
    let layers=Rc::new(RefCell::new(Vec::new()));
    let toolbar_height=Rc::new(Cell::new(px(52.)));
    let sticky_toolbar=Sticky::new(toolbar,scroll.clone(),Rc::new(Cell::new(px(0.))),Some(toolbar_height.clone()),layers.clone(),5);
    let selecting=view.selection.selected_count()>0;
    // Let the original 10px cell padding and fractional line boxes determine
    // the header height; an explicit height is rounded before the stack sums.
    let head=css::surface(div().w_full().flex().items_stretch().border_b_1().border_color(p.muted.opacity(0.14)).text_color(p.muted).text_size(px(12.)).font_weight(FontWeight::MEDIUM).bg(theme.palette.card_bg).occlude()
        .child(css::surface(div().w(px(40.)).flex_shrink_0().px(px(8.)).py(px(10.)).flex().items_center().justify_center().text_size(px(13.)).line_height(gpui::relative(1.65)).child(super::header::text("album-thead-index-text","#")),"th",&["col-index"]))
        .when(selecting,|d|d.child(css::surface(div().w(px(38.)).flex_shrink_0(),"th",&["col-cover-header"])))
        .child(css::surface(div().pl(px(12.)).py(px(10.)).flex_1().flex().items_center().line_height(gpui::relative(1.4)).child(super::header::text("album-thead-title-text",l(locale,"标题","Title"))),"th",&["col-info"]))
        .child(css::surface(div().w(px(if compact{105.}else{150.})).pr(px(if compact{6.}else{12.})).py(px(10.)).flex().items_center().justify_end().line_height(gpui::relative(1.65)).child(super::header::text("album-thead-duration-text",l(locale,"时长","Duration"))),"th",&["col-duration"])),"tr",&[]);
    let table=css::surface(div().w_full().flex().flex_col()
        .child(Sticky::new(css::surface(div().w_full().child(head),"thead",&[]),scroll.clone(),toolbar_height.clone(),None,layers.clone(),2))
        .child(css::surface(div().w_full().flex_shrink_0().child(rows),"tbody",&[])),"table",&["track-table"]);
    let tracks=if count==0 {
        css::surface(div().py(px(48.)).px(px(20.)).w_full().flex().flex_col().items_center().gap(px(8.)).rounded(px(16.)).bg(theme.palette.card_bg)
            .child(twilight_ui::ThemeIcon::new(ThemeIconSlot::LibraryEmpty).size(px(44.)).color(p.muted))
            .child(css::surface(div().text_size(px(18.)).font_weight(FontWeight::BOLD).text_color(p.sub).child(l(locale,"没有匹配的歌曲","No matching tracks")),"p",&["empty-text"]))
            .child(css::surface(div().text_size(px(13.)).text_color(p.muted).child(l(locale,"请更改搜索内容或清除筛选条件。","Change your search or clear the filters.")),"p",&["empty-hint"])),"div",&["empty-state"]).into_any_element()
    }else{
        css::surface(div().mt(px(8.)).w_full().flex().flex_col().when(selecting,|d|d.child(Sticky::new(super::super::catalog_table::selection_bar(view,window,cx),scroll.clone(),toolbar_height,None,layers.clone(),5))).child(table),"div",&["track-table-wrapper"]).into_any_element()
    };
    let unmounted = view.album_unmounted;
    let content=css::surface(div().w_full().max_w(px(1360.)).mx_auto()
        .child(hero).when_some(view.model.album_action_message.clone().filter(|_|view.model.album_action_error),|d,message|d.child(div().text_size(px(13.)).text_color(p.sub).child(message)))
        .child(css::surface(div().w_full().min_w_0().child(overview)
            .child(css::surface(div().w_full().min_w_0().child(sticky_toolbar).when_some(view.people_search.clone().filter(|_|!view.model.search_query.trim().is_empty()),|d,p|d.child(p)).child(tracks),"div",&["collection-tracks-main"])
                .observe_bounds(move |bounds, _, cx| { if unmounted { twilight_ui::audit::record("album-departure-tracks".into(),vec![bounds],cx); } })),"div",&["album-detail-layout"])),"div",&["album-detail-page"]);
    let width_state=window.use_keyed_state("album-content-width",cx,|_,_|None::<f32>);
    let gutter=(window.viewport_size().width.as_f32()*0.044).min(48.);
    // MotionTransition pins the whole departing SongList with overflow:hidden;
    // a table-only replacement retains the live scrollport's classic gutter.
    let scrollbar = if view.album_root_removed { 0. } else { 10. };
    // Keep delayed children inside the scroll owner's element-id and dispatch scope.
    let content=AlbumLayers {child:css::surface(div().w_full().child(content),"div",&["table-view"]).into_any_element(),layers};
    let page=css::surface(div().id("album-detail-scroll").size_full().track_scroll(&scroll).overflow_y_scroll().overflow_x_hidden()
        .pl(px(gutter)).pr(px(gutter+scrollbar)).pt(px(68.)).pb(px(132.)).bg(if dark{theme.palette.app_bg}else{rgb(0xffffff).into()})
        .child(content),"div",&["song-list","album-detail","has-player"])
        .css_baseline("container-name","te-song-list archive-library").css_baseline("container-type","inline-size")
        .observe_layout(move|size,w,cx|{let changed=width_state.update(cx,|old,_|{let changed=old.is_none_or(|v|(v-size.width).abs()>0.01);*old=Some(size.width);changed});if changed{w.request_layout_retry();}});
    let host=div().relative().size_full().child(page).when(!view.album_root_removed, |d| d.child(div().absolute().top_0().right_0().bottom_0().w(px(10.)).child(twilight_ui::OverlayScrollbar::from_scroll_handle("album-page-scrollbar",&scroll))));
    super::super::catalog_table::locator(host,view,window,cx).into_any_element()
}
