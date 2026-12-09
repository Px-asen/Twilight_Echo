//! Original AlbumDetailHeader selector tree over the live album actions.
use super::*;
use super::super::library_css as css;
use twilight_theme::native_style::Element;
use twilight_ui::native_style_scope::{NativeStyleScope, scope};

const COMPONENT:&str="data-v-te-album-header";
#[derive(IntoElement)]
pub(super) struct Icon(pub &'static str,pub f32,pub f32);
impl gpui::RenderOnce for Icon {
    fn render(self,w:&mut Window,_:&mut gpui::App)->impl IntoElement {
        let color=w.text_style().color.opacity(self.2);
        match self.0 {
            "shuffle"=>gpui::svg().data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6h2c5 0 9 12 14 12h2m-4-4 4 4-4 4M3 18h2c1.8 0 3.5-1.6 5.2-4M14 9c1.7-1.9 3.3-3 5-3h2m-4-4 4 4-4 4"/></svg>"#).size(px(self.1)).flex_shrink_0().text_color(color).into_any_element(),
            name=>prime_icon(name,px(self.1),color),
        }
    }
}
pub(super) fn semantic(tag:&str,classes:&[&str])->Element {
    Element::new(tag,classes).attribute(COMPONENT,"")
}
pub(super) fn surface<E:gpui::Element+gpui::Styled>(element:E,tag:&str,classes:&[&str])->NativeStyleScope<E> {
    let audit=format!("album-box-{}",classes.first().copied().unwrap_or(tag));
    scope(element,semantic(tag,classes)).observe_bounds(move|bounds,_,cx|twilight_ui::audit::record(audit.clone(),vec![bounds],cx))
}
pub(super) fn text(id:impl Into<gpui::SharedString>,value:impl Into<gpui::SharedString>)->crate::home_text::TrackedText {
    crate::home_text::TrackedText::new(id,value).css_tracking().fractional_line_height()
}

/// The original inline-flex artist sits on the information block's inherited
/// text strut. Retain its upper half-leading before the following block starts.
#[derive(IntoElement)]
struct ArtistLine(AnyElement);
impl gpui::RenderOnce for ArtistLine {
    fn render(self,w:&mut Window,cx:&mut gpui::App)->impl IntoElement {
        let inherited=w.text_style();
        let inherited_font=inherited.font_size.to_pixels(w.rem_size());
        let inherited_height=inherited.line_height.to_pixels(inherited.font_size,w.rem_size());
        let mut label=div().text_size(inherited_font).line_height(gpui::relative(1.5));
        if let Some(context)=twilight_ui::native_style_scope::current(w,cx) {
            let computed=context.compute(semantic("button",&["album-detail-artist"]));
            label=twilight_ui::native_style_paint::apply(label,&computed.patch,twilight_ui::native_style_paint::StyleMetrics {
                viewport:[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()],
                font_px:inherited_font.as_f32(),root_font_px:w.rem_size().as_f32(),current_color:inherited.color,
            });
        }
        let font=label.style().text.font_size.unwrap_or(inherited.font_size);
        let height=label.style().text.line_height.unwrap().to_pixels(font,w.rem_size());
        div().pt((inherited_height-height).max(px(0.))/2.).mb(px(8.)).child(self.0)
    }
}
fn action(
    id:&'static str,classes:&[&str],enabled:bool,pressed:Option<bool>,action:LocalPagesAction,
    view:&LocalPagesView,window:&mut Window,cx:&mut Context<LocalPagesView>,element:impl FnOnce(Stateful<Div>)->Stateful<Div>,
)->AnyElement {
    let mut node=semantic("button",classes);
    node.state.disabled=!enabled;
    if !enabled {node=node.attribute("disabled","");}
    if let Some(pressed)=pressed {node=node.attribute("aria-pressed",if pressed{"true"}else{"false"});}
    let raw=button(id,enabled,action,&view.actions,window,cx);
    let focus=window.use_keyed_state(format!("{id}-kbd"),cx,|_,cx|cx.focus_handle()).read(cx).clone();
    let hover=ActiveThemeState::for_window(window,cx).map(|t|t.palette.subtle_bg);
    css::interactive_defaults(element(raw),node,Some(focus),hover,gpui::rgb(0x8386de).into()).into_any_element()
}

pub(super) fn render(view:&LocalPagesView,album:&AlbumSummaryItem,count:usize,width:f32,p:Colors,window:&mut Window,cx:&mut Context<LocalPagesView>)->AnyElement {
    let locale=ActiveLocaleState::current(cx);
    let theme=ActiveThemeState::for_window(window,cx).cloned().unwrap_or_default();
    let compact=width<=640.;
    let edge=if compact{160.}else if width<=1000.{168.}else{192.};
    let gap=if compact{22.}else if width<=1000.{26.}else{32.};
    let title_size=if compact{27.}else if width<=1000.{29.}else{(window.viewport_size().width.as_f32()*0.025).clamp(28.,38.)};
    let facts=view.model.album_detail_facts.as_ref();
    let duration=facts.and_then(|f|duration_label_for(f.duration_sec,locale));
    let format=if count==0 {String::new()}else{album_sample(view).map(|s|s.quality_label.clone()).unwrap_or_else(||facts.and_then(|f|f.quality_label.clone())).unwrap_or_default()};
    let ty=album.type_text(locale);
    let preview=view.model.album_metadata.as_ref().filter(|p|p.current(view.model.album_rating.as_ref()));
    let local_date=album.release_date.as_deref().and_then(date_label);
    let fallback=preview.and_then(|p|p.date.as_ref()).filter(|_|local_date.is_none());
    let release=local_date.or_else(||fallback.and_then(|f|date_label(&f.value)));
    let mut stats=vec![if locale.is_en(){format!("{} {}",album.track_count,if album.track_count==1{"track"}else{"tracks"})}else{format!("{} 首",album.track_count)}];
    if let Some(duration)=duration{stats.push(duration)}
    if !format.is_empty(){stats.push(format)}
    let tint=album.cover_url.as_deref().filter(|s|!s.is_empty()).and_then(|s|twilight_ui::cover_sampling::cover_average_accent(s,window,cx));
    let light=!p.dark;
    let fallback_image=move||gpui::img(crate::playing_music::stage::default_art(light)).size_full().rounded(px(10.)).object_fit(gpui::ObjectFit::Cover);
    let image=match album.cover_url.as_deref().filter(|s|!s.is_empty()) {
        Some(s)=>gpui::img(twilight_ui::resolve_image_source(s)).size_full().rounded(px(10.)).object_fit(gpui::ObjectFit::Cover)
            .with_fallback(move||fallback_image().into_any_element()).into_any_element(),
        None=>fallback_image().into_any_element(),
    };
    let artwork=scope(div().size(px(edge)).flex_shrink_0().rounded(px(10.)).overflow_hidden().bg(p.soft)
        .shadow(vec![gpui::BoxShadow{color:tint.map(|t|gpui::Hsla::from(gpui::rgb(t))).unwrap_or(p.muted).opacity(0.14),offset:gpui::point(px(0.),px(8.)),blur_radius:px(22.),spread_radius:px(0.),inset:false}])
        .child(image),
        semantic("div",&["album-artwork","album-detail-artwork"]).attribute("data-v-te-album-artwork", ""));
    let artist_name=if album.artist.is_empty(){l(locale,"未知歌手","Unknown artist")}else{&album.artist};
    let artist_enabled=!album.artist.is_empty()&&album.artist!="未知歌手";
    let artist=action("album-detail-artist",&["album-detail-artist"],artist_enabled,None,
        LocalPagesAction::OpenArtistByName(album.artist.clone()),view,window,cx,
        |d|d.justify_start().gap(px(5.)).text_size(px(14.)).line_height(px(21.)).font_weight(FontWeight::MEDIUM)
            .text_color(if artist_enabled{p.text}else{p.muted})
            .child(artist_name.to_owned()).when(artist_enabled,|d|d.child(Icon("angle-right",11.,0.65))));
    let genres=album_genres(view,album);
    let pills=surface(div().flex().flex_wrap().items_center().gap(px(6.)).children(genres.into_iter().take(6).enumerate().map(|(i,genre)|{
        let bus=view.actions.clone();let chosen=genre.clone();let key=genre.clone();let keys=view.actions.clone();let audit=format!("album-genre-{i}");
        css::interactive_defaults(div().on_children_prepainted(move|bounds,_,cx|twilight_ui::audit::record(audit.clone(),bounds,cx))
            .id(gpui::SharedString::from(format!("album-genre-{i}"))).focusable().tab_stop(true).cursor_pointer().px(px(8.)).py(px(1.))
            .border_1().border_color(p.line).rounded(px(4.)).text_size(px(11.2)).line_height(px(16.8)).text_color(p.text)
            .child(text(format!("album-genre-text-{i}"),genre))
            .on_click(move|_,_,_|bus.dispatch(&LocalPagesAction::SelectGenre(chosen.clone())))
            .on_key_down(move|e,_,cx|{if matches!(e.keystroke.key.as_str(),"enter"|"space"){keys.dispatch(&LocalPagesAction::SelectGenre(key.clone()));cx.stop_propagation();}}),semantic("button",&["genre-pill"]).attribute("role","listitem"),None,Some(p.soft),p.accent)
    })),"div",&["album-genre-pills"]);
    let enabled=count>0;
    let base=|d:Stateful<Div>|d.min_h(px(38.)).px(px(if compact{9.}else{11.})).gap(px(7.)).border_1().border_color(gpui::transparent_black()).rounded(px(7.)).text_size(px(13.02)).font_weight(FontWeight::MEDIUM).text_color(p.sub);
    let play=action("sl-album-play",&["album-play-primary"],enabled,None,LocalPagesAction::PlayAllTracks,view,window,cx,
        |d|base(d).px(px(17.)).mr(px(3.)).bg(p.accent).text_color(theme.palette.on_accent).font_weight(FontWeight::SEMIBOLD)
            .child(twilight_ui::ThemeIcon::new(ThemeIconSlot::PlaybackPlay).size(px(16.)).color(theme.palette.on_accent)).child(l(locale,"播放全部","Play all")));
    let shuffle=action("sl-album-shuffle",&["album-play-secondary"],enabled,None,LocalPagesAction::ShuffleAllTracks,view,window,cx,
        |d|base(d).child(Icon("shuffle",16.,1.)).child(l(locale,"随机播放","Shuffle")));
    let favorited=view.model.album_all_favorited==Some(true);
    let favorite=action("sl-album-favorite",if favorited{&["album-favorite-btn","is-favorited"]}else{&["album-favorite-btn"]},enabled&&!view.model.album_action_pending,Some(favorited),LocalPagesAction::FavoriteAlbumTracks,view,window,cx,
        |d|base(d).when(favorited,|d|d.text_color(theme.tokens.color("color.favorite")))
            .child(Icon(if favorited{"heart-fill"}else{"heart"},14.,1.))
            .child(if favorited{l(locale,"已收藏","Favorited")}else{l(locale,"收藏","Favorite")}));
    let playlist=action("sl-album-create-playlist",&["album-playlist-btn"],enabled&&!view.model.album_action_pending,None,LocalPagesAction::CreateAlbumPlaylist,view,window,cx,
        |d|base(d).child(Icon("plus",14.,1.)).child(l(locale,"加入歌单","Add to playlist")));
    let actions=surface(div().mt(px(if compact{16.}else{20.})).flex().flex_wrap().items_center().gap(px(if compact{5.}else{7.}))
        .child(play).child(shuffle).child(favorite).child(playlist).child(album_more(view,&album.id,p,window,cx)),"div",&["album-detail-actions"]);
    let info=surface(div().flex_1().min_w_0().when(compact,|d|d.w_full()).flex().flex_col()
        .child(surface(div().mb(px(10.)).flex().flex_wrap().items_center().gap(px(8.)).text_size(px(12.04)).line_height(px(18.06)).text_color(p.muted)
            .child(surface(div().font_weight(FontWeight::MEDIUM).child(text("album-type-text",ty)),"span",&["album-type-label"]))
            .child(surface(div().opacity(0.6).child(text("album-kicker-text","·")),"span",&["album-kicker-dot"]))
            .child(surface(div().child(text("album-release-text",release.unwrap_or_else(||l(locale,"发行时间未知","Unknown release date").into())))
                .when_some(fallback,|d,f|d.child(" · ").child(credit_line("album-date",&f.attribution,None,std::rc::Rc::new(|u,cx|cx.open_url(&u)),window,cx))),"p",&["album-detail-release"])),"div",&["album-kicker-row"]))
        .child(scope(div().mb(px(10.)).min_w_0().text_size(px(title_size)).line_height(px(title_size*1.22)).font_weight(FontWeight::BOLD).text_color(p.text).child(text("album-title-text",album.title.clone()).tracking(px(-title_size*0.035)).line_clamp(usize::MAX)),{let mut node=semantic("h2",&["album-detail-title"]);node.id="local-album-title".into();node}))
        .child(ArtistLine(artist))
        .child(surface(div().flex().flex_wrap().items_center().gap_x(px(12.)).gap_y(px(6.))
            .child(surface(div().text_size(px(13.02)).line_height(px(20.832)).text_color(p.muted).child(text("album-stats-text",stats.join(" · ")).line_clamp(usize::MAX)),"p",&["album-detail-stats"]))
            .child(pills),"div",&["album-meta-row"]))
        .child(actions),"div",&["album-detail-information"]);
    let mut root=semantic("section",&["album-detail-header"]).attribute(css::COMPONENT,"");
    if let Some(tint)=tint { root.inline.insert("--album-tint".into(),format!("#{tint:06x}")); }
    scope(div().w_full().mb(px(if compact{22.}else{26.})).text_color(p.text)
        .child(surface(div().w_full().flex().items_center().gap(px(gap)).when(compact,|d|d.flex_col().items_start()).child(artwork).child(info),"div",&["album-header-grid"])),root).into_any_element()
}
