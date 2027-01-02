use super::*;
use gpui::{
    AnyElement, App, ClickEvent, Div, FontWeight, Hsla, MouseButton,
    ObjectFit, Render, SharedString, Window, div, img, list, rgb, rgba,
};
use twilight_ui::{ActiveThemeState, BohrInput, BohrPalette, icons::prime_icon};
fn gutter(width: f32) -> f32 {
    if width <= 640. {
        22.
    } else if width <= 900. {
        24.
    } else {
        (width * 0.06).clamp(36., 84.)
    }
}
fn detail_gutter(viewport: f32, scroll_gutter: f32) -> f32 {
    // The streaming container excludes the shell's two 4px edges and the
    // classic 10px scrollbar. Its query switches to --te-page-gutter.
    if viewport - 8. - scroll_gutter <= 900. {
        (viewport * 0.03).clamp(16., 32.)
    } else {
        (viewport * 0.06).clamp(36., 84.)
    }
}
fn paper(p: &BohrPalette) -> Hsla {
    if p.is_dark {
        rgb(0x171513)
    } else {
        rgb(0xfaf8f5)
    }
    .into()
}
fn raised(p: &BohrPalette) -> Hsla {
    if p.is_dark {
        rgb(0x1c1917)
    } else {
        rgb(0xffffff)
    }
    .into()
}
fn muted(p: &BohrPalette) -> Hsla {
    if p.is_dark {
        rgb(0xa8a29e)
    } else {
        rgb(0x57534e)
    }
    .into()
}
pub(super) fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
pub(super) fn row() -> Div {
    div().flex().items_center().min_w_0()
}
pub(super) fn ink(text: impl Into<String>, size: f32, color: Hsla, bold: bool) -> Div {
    div()
        .min_w_0()
        .text_size(px(size))
        .text_color(color)
        .when(bold, |d| d.font_weight(FontWeight::BOLD))
        .child(text.into())
}
fn field<'a>(v: &'a Value, key: &str, otherwise: &'a str) -> &'a str {
    v[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(otherwise)
}
pub(super) fn label(v: &Value) -> String {
    v.as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| v.to_string())
}
pub(super) fn audit(id: &str, inner: impl IntoElement) -> Div {
    let id = id.to_owned();
    div()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(id.clone(), b, cx))
        .child(inner)
}
pub(super) fn button(
    id: impl Into<String>,
    icon: &str,
    title: &str,
    height: f32,
    bg: Hsla,
    fg: Hsla,
    edge: Hsla,
    cb: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let id = id.into();
    audit(
        &id,
        row()
            .id(SharedString::from(id.clone()))
            .justify_center()
            .h(px(height))
            .px(px(if title.is_empty() { 9. } else { 14. }))
            .gap(px(7.))
            .rounded_full()
            .border_1()
            .border_color(edge)
            .bg(bg)
            .text_color(fg)
            .text_size(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .hover(|d| d.opacity(0.82))
            .on_click(move |e, w, cx| {
                cx.stop_propagation();
                cb(e, w, cx)
            })
            .when(!icon.is_empty(), |d| d.child(prime_icon(icon, px(14.), fg)))
            .when(!title.is_empty(), |d| d.child(title.to_owned())),
    )
    .into_any_element()
}
pub(super) fn art(
    v: &Value,
    keys: &[&str],
    size: f32,
    round: f32,
    icon: &str,
    bg: Hsla,
    fg: Hsla,
    rt: Option<&TwilightRuntime>,
) -> Div {
    let uri = rt.and_then(|rt| {
        let resolver = crate::library_projection::CoverResolver::new(rt);
        let origin = resolver.provider_reference(v, keys)?;
        resolver.display(
            &origin,
            if size <= 64. {
                twilight_core::ArtworkSize::Row
            } else {
                twilight_core::ArtworkSize::Grid
            },
        )
    });
    row()
        .relative()
        .size(px(size))
        .flex_shrink_0()
        .justify_center()
        .rounded(px(round))
        .overflow_hidden()
        .bg(bg)
        .when(icon == "note", |d| {
            d.child(ink("♪", size * 0.41, fg, false).font_family("Segoe UI Symbol"))
        })
        .when(icon != "note", |d| {
            d.child(prime_icon(icon, px((size * 0.31).min(44.)), fg))
        })
        .when_some(uri, |d, u| {
            d.child(
                div()
                    .absolute()
                    .inset_0()
                    .size_full()
                    .on_children_prepainted({
                        let key = format!("stream-cover-{}-{}", icon, v["id"]);
                        move |b, _, cx| twilight_ui::audit::record(key.clone(), b, cx)
                    })
                    .child(
                        img(twilight_ui::resolve_image_source(&u))
                            .size_full()
                            .rounded(px(round))
                            .object_fit(ObjectFit::Cover),
                    ),
            )
        })
}
fn tag(s: String, p: &BohrPalette) -> Div {
    row()
        .px(px(10.))
        .h(px(26.))
        .rounded_full()
        .border_1()
        .border_color(p.card_border)
        .child(ink(s, 12., p.fg_muted, true))
}
pub(super) fn accepts(category: Category, v: &Value) -> bool {
    match category {
        Category::All => true,
        Category::Created => v["owned"] == true,
        Category::Saved => v["owned"] == false,
    }
}
#[derive(Clone)]
pub(super) struct DraggedPlaylist {
    pub(super) id: String,
    pub(super) name: String,
}
impl Render for DraggedPlaylist {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = &cx.global::<ActiveThemeState>().palette;
        ink(self.name.clone(), 14., p.fg, true)
            .px(px(12.))
            .py(px(6.))
            .rounded(px(8.))
            .bg(p.card_bg)
    }
}
const SORTS: [(&str, &str); 5] = [
    ("default", "默认顺序"),
    ("title", "歌曲名称"),
    ("artist", "歌手"),
    ("album", "专辑"),
    ("duration", "时长"),
];
pub(super) fn table_head(p: &BohrPalette, small: bool, sticky: bool) -> Div {
    row()
        .w_full()
        .h(px(46.))
        .px(px(22.))
        .gap(px(16.))
        .when(!sticky, |v| v.rounded_t(px(17.)))
        .bg(paper(p))
        .border_1()
        .border_color(p.card_border)
        .child(ink("#", 12., p.fg_muted, true).w(px(56.)).text_center())
        .child(ink("曲目", 12., p.fg_muted, true).flex_1())
        .when(!small, |d| {
            d.child(ink("专辑", 12., p.fg_muted, true).w(gpui::relative(0.30)))
        })
        .child(ink("时长", 12., p.fg_muted, true).w(px(72.)).text_right())
}
pub(super) fn recent_table_head(p:&BohrPalette,small:bool,selecting:bool)->Div {
    row().w_full().h(px(44.)).px(px(28.)).gap(px(16.)).border_b_1().border_color(p.card_border)
        .child(ink("#",12.,p.fg_muted,true).w(px(30.)))
        .child(row().flex_1().pl(px(if selecting{104.}else{80.})).child(ink("标题",12.,p.fg_muted,true)))
        .when(!small,|r|r.child(ink("专辑",12.,p.fg_muted,true).w(gpui::relative(0.30))))
        .child(ink("时长",12.,p.fg_muted,true).w(px(72.)).text_right())
}
impl Render for Library {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.cancel_changed_recent_job();
        let p = cx.global::<ActiveThemeState>().palette.clone();
        if self.search_editor_only {
            return match self.search_editor_layer(&p,w,cx) {
                Some(layer)=>div().absolute().inset_0().child(layer).into_any_element(),
                None=>div().absolute().into_any_element(),
            };
        }
        let width = w.viewport_size().width.as_f32();
        let artist_collection = self.sections.artist_collection();
        let is_recent = self.detail.is_some() && matches!(self.sections.songs, Some(twilight_core::NcmSongs::Recent(_)));
        let migrated_detail = self.detail.is_some() && !artist_collection && !is_recent;
        // The selection still changes when item zero (the batch-action
        // toolbar) is outside the virtual window.
        if migrated_detail {
            self.refresh_batch_info(cx);
        }
        let scroll_gutter = if migrated_detail {
            // Match Chromium's thin scrollbar: a grouped playlist can have
            // hundreds of tracks yet fit while collapsed or in a tall window.
            let list = &self.detail.as_ref().unwrap().list;
            let overflow = if list.viewport_bounds().size.height > px(0.) {
                list.max_offset_for_scrollbar().y > px(0.)
            } else {
                self.detail.as_ref().is_some_and(|d| d.total > 4)
            };
            if overflow { 10. } else { 0. }
        } else if self.detail.as_ref().is_some_and(|d| d.total > 4)
            || (self.detail.is_none() && w.viewport_size().height.as_f32() < 830.)
        {
            10.
        } else {
            0.
        };
        let echo = self.echo_list_on(cx);
        self.echo_prepare(echo, scroll_gutter, w, cx);
        // The library home draws in the Echo language with the default preset.
        let echo_home = self.detail.is_none() && !self.sections.has_frame() && self.echo_theme_on(cx);
        let echo_page = self
            .echo
            .frame
            .as_ref()
            .map(|f| f.page())
            .or_else(|| echo_home.then(|| super::echo_detail::Kit::new(w, cx).page));
        let pad = if echo || echo_home {
            0.
        } else if migrated_detail {
            detail_gutter(width, scroll_gutter)
        } else if matches!(self.sections.songs, Some(twilight_core::NcmSongs::Recent(_))) {
            (width * 0.044).min(48.)
        } else {
            gutter(width)
        };
        let focus = self.commands.handle(cx);
        let mut body = col()
            .relative()
            .size_full()
            .pl(px(pad))
            .pr(px(pad + scroll_gutter))
            .text_color(p.fg)
            .when(self.main_recent && !p.is_dark,|d|d.bg(p.card_bg))
            .when_some(echo_page, |d, page| d.bg(twilight_ui::nova::page_paper(page, w, cx)));
        if echo {
            // Both the song list and the cover grid use the actual panel width.
            let host = self.echo.host_w.clone();
            body = body.child(
                gpui::canvas(
                    move |b, w, _| {
                        let width = b.size.width.as_f32();
                        if (host.get() - width).abs() > 0.5 {
                            host.set(width);
                            w.request_layout_retry();
                        }
                    },
                    |_, _, _, _| {},
                ).absolute().inset_0(),
            );
        }
        if artist_collection {
            let content = if echo {
                self.echo_header(w, cx)
            } else {
                self.social_view(&p, width, cx).into_any_element()
            };
            body = body.child(
                div().id("provider-artist-scroll").size_full().overflow_y_scroll()
                    .track_scroll(self.sections.frame_scroll().unwrap()).child(content),
            );
        } else if let Some(d) = &self.detail {
            let state = d.list.clone();
            let scroll = state.clone();
            let sticky_palette = p.clone();
            let view = cx.entity();
            let p = p.clone();
            body = body.child(
                list(state, move |ix, w, cx| {
                    view.update(cx, |s, cx| {
                        if ix == 0 {
                            s.header(&p, w, cx)
                        } else {
                            let Some(d) = &s.detail else { return div().into_any_element() };
                            let i = ix - 1;
                            if !d.parts.enabled && d.row(i).is_none() {
                                let page = i / 200 * 200;
                                if d.failed.contains(&page) {
                                    return row().id(("retry-page", i)).h(px(64.)).justify_center()
                                        .cursor_pointer().role(gpui::Role::Button).aria_label("重新加载歌曲")
                                        .child(ink("加载失败，点击重试", 14., p.primary, true))
                                        .on_click(cx.listener(move |s, _, _, cx| {
                                            if let Some(d) = &mut s.detail { d.failed.remove(&page); }
                                            s.error.clear();
                                            s.fetch(i, false, cx);
                                            cx.notify();
                                        })).into_any_element();
                                }
                                if i == d.total && d.more {
                                    s.fetch(i, false, cx);
                                    return row().h(px(64.)).justify_center()
                                        .child(ink("正在加载更多歌曲…", 14., p.fg_muted, false))
                                        .into_any_element();
                                }
                            }
                            if d.parts.enabled {
                                match s.detail.as_ref().unwrap().parts.row(ix-1) {
                                    Some(super::part_groups::PartRow::Track{index,..})=>s.track(index,&p,w,cx),
                                    Some(other)=>s.part_group(other,ix-1,&p,w,cx),
                                    None=>{
                                        s.fetch_parts(ix-1,cx);
                                        s.css_list_row(div().h(px(64.)).into_any_element(),
                                            ix == 1, false, !s.shows_track_hearts())
                                    }
                                }
                            } else {s.track(ix-1,&p,w,cx)}
                        }
                    })
                })
                .w_full()
                .when(!migrated_detail && !echo, |v| v.max_w(px(1320.)))
                .mx_auto()
                .flex_1()
                .min_h_0(),
            );
            if migrated_detail {
                let measured = scroll.clone();
                let gutter_visible = scroll_gutter > 0.;
                body = body.child(
                    gpui::canvas(
                        move |_, w, _| {
                            if (measured.max_offset_for_scrollbar().y > px(0.)) != gutter_visible {
                                w.request_layout_retry();
                            }
                        },
                        |_, _, _, _| {},
                    ).absolute().size_0(),
                );
            }
            let vh = scroll.viewport_bounds().size.height;
            let off = -scroll.scroll_px_offset_for_scrollbar().y;
            let max = scroll.max_offset_for_scrollbar().y;
            let sticky = max > px(0.) && vh > px(0.)
                && (echo || !is_recent)
                && scroll_controls::has_sticky_heading(&scroll);
            if max > px(0.) && vh > px(0.) {
                if sticky && echo && is_recent {
                    body = body.children(self.echo_recent_sticky(scroll_gutter));
                } else if sticky && echo {
                    body = body.children(self.echo_sticky(scroll_gutter));
                } else if sticky {
                    body = body.child(
                        div()
                            .absolute()
                            .top_0()
                            .left(px(pad))
                            .right(px(pad + scroll_gutter))
                            .flex()
                            .justify_center()
                            .child(div().max_w(px(1320.)).w_full().occlude().child(audit(
                                "stream-sticky-heading",
                                crate::streaming_components::detail::heading(width, !self.shows_track_hearts()),
                            ))),
                    );
                }
                let target = scroll.clone();
                let view = cx.entity();
                let sb = twilight_ui::OverlayScrollbar::new("stream-detail-bar", vh, vh + max, off)
                    .near(w.mouse_position().x.as_f32() > width - 24.)
                    .on_scroll_ratio(move |ratio, w, cx| {
                        let max = target.max_offset_for_scrollbar().y;
                        target.set_offset_from_scrollbar(gpui::point(px(0.), -max * ratio));
                        view.update(cx, |page, cx| {
                            page.scroll_drag = Some(ratio);
                            cx.notify()
                        });
                        w.refresh()
                    });
                body = body.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right_0()
                        .w(px(10.))
                        .on_children_prepainted(|b, _, cx| {
                            twilight_ui::audit::record("stream-scrollbar".into(), b, cx)
                        })
                        .child(sb),
                );
            }
            if migrated_detail {
                body = self.detail_scroll_controls(body, scroll_gutter, &sticky_palette, w, cx);
            } else if self.main_recent {
                let viewport=scroll.viewport_bounds();
                let show_locator=self.recent_anchor.is_some_and(|i|!scroll.bounds_for_item(i+1).is_some_and(|r|r.bottom()>viewport.top() && r.top()<viewport.bottom()));
                for (visible,id,glyph,name,bottom) in [
                    (show_locator,"recent-locate","bullseye","定位正在播放的歌曲",18.),
                    (off>px(160.),"recent-top","arrow-up","回到顶部",if show_locator{66.}else{18.}),
                ]{
                    if visible {
                        let target=scroll.clone();
                        // Over the Echo history the buttons take the page's surface and accent.
                        let (bg,hover,edge,tint,shadow)=self.echo_float_colors().map_or(
                            (sticky_palette.card_bg,sticky_palette.card_bg,sticky_palette.card_border,sticky_palette.primary,None),
                            |(bg,hover,edge,tint,shadow)|(bg,hover,edge,tint,Some(shadow)));
                        let (side,right)=if shadow.is_some(){(44.,28.+scroll_gutter)}else{(40.,28.)};
                        body=body.child(div().absolute().right(px(right)).bottom(px(bottom)).child(audit(id,
                            row().id(id).role(gpui::Role::Button).aria_label(name).focusable().tab_stop(true).occlude()
                                .size(px(side)).justify_center().rounded_full().bg(bg).border_1().border_color(edge).cursor_pointer()
                                .map(|d| match shadow { Some(css)=>d.shadow(twilight_ui::parse_css_shadows(css)).hover(move|b|b.bg(hover)).focus_visible(move|b|b.border_color(tint)), None=>d.shadow_md() })
                                .child(prime_icon(glyph,px(if shadow.is_some(){17.}else{15.}),tint))
                                .on_click(cx.listener(move|s,_,_,cx|{if id=="recent-locate"{s.locate_recent(cx)}else{target.scroll_to(gpui::ListOffset{item_ix:0,offset_in_item:px(0.)});cx.notify();}}))
                        )));
                    }
                }
            }
        }
        let mut key=self.sections.frame_key();
        let mut depth=self.sections.motion_depth();
        let panel=if let Some(detail)=&self.detail {
            depth+=1;
            key=Some(match self.css_detail_kind() { kind @ ("recent"|"ranking"|"liked")=>kind.to_owned(), kind=>format!("{kind}:{}",detail.card["id"]) });
            let content=if migrated_detail {
                let theme=ActiveThemeState::for_window(w,cx).cloned().unwrap_or_default();
                crate::streaming_components::Document {
                    fill:true,has_player:true,theme,
                    child:crate::streaming_components::detail::root(body,self.css_detail_kind()).paint_self(false).into_any_element()
                }.into_any_element()
            } else {body.into_any_element()};
            if self.main_recent {content} else {
                crate::streaming_components::panel_motion::panel("streaming-library-motion",key,depth,content,self.shell.as_ref(),w,cx)
            }
        } else {
            if echo_home {
                let content=self.echo_home(w,cx);
                let content=crate::streaming_components::panel_motion::panel("streaming-library-motion",key,depth,
                    content,self.shell.as_ref(),w,cx);
                body.child(div().id("provider-library-scroll").size_full().overflow_y_scroll()
                    .track_scroll(&self.library_scroll).child(content)).into_any_element()
            } else {
            let loading=self.home.is_none()&&self.busy&&!self.sections.has_frame();
            let mut page=col().w_full().max_w(px(1320.)).mx_auto().pt(px(if loading&&width>900.{16.}else{13.})).pb(px(110.));
            let content=if self.sections.has_frame() {self.social_view(&p,width,cx)} else {
                page=page.child(self.home_header(&p,cx));
                self.home_view(&p,width,cx)
            };
            let content=crate::streaming_components::panel_motion::panel("streaming-library-motion",key,depth,
                content.into_any_element(),self.shell.as_ref(),w,cx);
            // The social frame has its own original margins and heading.
            let content=if self.sections.has_frame(){content}else{page.child(content).into_any_element()};
            body.child(div().id("provider-library-scroll").size_full().overflow_y_scroll()
                .track_scroll(self.sections.frame_scroll().unwrap_or(&self.library_scroll)).child(content)).into_any_element()
            }
        };
        div().size_full().relative()
            .track_focus(&focus)
            .when(!artist_collection, |d| d.on_key_down(cx.listener(|s,e,w,cx|s.key(e,w,cx))))
            .child(panel)
            .children(self.overlays(&p,w.viewport_size(),cx))
            .children(self.ncm_overlay(&p,w,cx))
            .children(self.batch_remove_overlay(&p,w,cx)).children(self.commands.picker.clone().map(|picker|div().absolute().inset_0().child(picker))).into_any_element()
    }
}
impl Library {
    fn home_header(&self, p: &BohrPalette,cx: &mut Context<Self>) -> Div {
        let mut root=col().w_full();
        let active = self.home.as_ref().or(self.pending_catalog.as_ref()).and_then(|l| l.active.as_ref());
        let signed_ncm=self.ncm_enabled();
        let name = active.map(|p| if signed_ncm{"网易云音乐"}else{p.name.as_str()}).unwrap_or("");
        root = root.child(
            row()
                .justify_between()
                .h(px(76.))
                .border_b_1()
                .border_color(p.card_border)
                .child(
                    col()
                        .gap(px(4.))
                        .child(ink("音乐库", 26., p.fg, true))
                        .when(!signed_ncm,|d|d.child(ink("已登录账号的音乐库", 14., p.fg_muted, false))),
                )
                .when(!name.is_empty(), |d| {
                    let dl_count = self
                        .rt
                        .as_ref()
                        .map(|r| r.downloads().counts().0)
                        .unwrap_or(0);
                    d.child(
                        row()
                            .gap(px(8.))
                            .when(dl_count > 0 || self.active_supports("createDownload"), |r| {
                                r.child(button(
                                    "stream-library-downloads",
                                    "download",
                                    &if dl_count > 0 {
                                        format!("下载任务 ({dl_count})")
                                    } else {
                                        "下载任务".to_string()
                                    },
                                    38.,
                                    p.glass_bg_strong,
                                    p.fg,
                                    p.glass_border,
                                    cx.listener(|s, _, _, cx| s.toggle_downloads(cx)),
                                ))
                            })
                            .child(button(
                                "stream-library-source",
                                if signed_ncm { "cloud" } else { "" },
                                name,
                                38.,
                                p.glass_bg_strong,
                                p.fg,
                                p.glass_border,
                                cx.listener(|s, _, _, cx| {
                                    if s.ncm_enabled()
                                        && s.home.as_ref().is_some_and(|h| h.options.len() < 2)
                                    {
                                        return;
                                    }
                                    s.menu = if s.menu == Menu::Sources {
                                        Menu::None
                                    } else {
                                        Menu::Sources
                                    };
                                    cx.notify();
                                }),
                            )),
                    )
                }),
        );
        if let Some(l) = self.home.as_ref().or(self.pending_catalog.as_ref())
            && self.menu == Menu::Sources
        {
            let mut m = col().items_end();
            for opt in &l.options {
                let id = opt.id.clone();
                m = m.child(button(
                    format!("stream-source-{id}"),
                    if Some(&id) == active.map(|a| &a.id) {
                        "check"
                    } else {
                        ""
                    },
                    &opt.name,
                    34.,
                    p.card_bg,
                    p.fg,
                    p.card_border,
                    cx.listener(move |s, _, _, cx| s.select_source(id.clone(), cx)),
                ))
            }
            root = root.child(m);
        }
        root
    }
    fn home_view(&self,p:&BohrPalette,width:f32,cx:&mut Context<Self>)->Div {
        let mut root=col().w_full();
        let active=self.home.as_ref().or(self.pending_catalog.as_ref()).and_then(|l|l.active.as_ref());
        let signed_ncm=self.ncm_enabled();
        let name=active.map(|p|if signed_ncm{"网易云音乐"}else{p.name.as_str()}).unwrap_or("");
        if !self.error.is_empty() {
            return root.child(self.failure(p, cx));
        }
        let Some(l) = &self.home else {
            return root.pt(px(14.)).child(crate::streaming_components::loading::Stage{
                policy:self.shell.as_ref().and_then(|v|v.upgrade()).map(|s|s.read(cx).model.bar_motion_ms).unwrap_or(280),
                provider:name.to_owned(),
            });
        };
        if active.is_none() {
            return root.child(ink("暂无可用的音乐库音源", 16., p.fg_muted, false));
        }
        if !l.logged_in {
            return root.child(
                col()
                    .gap(px(12.))
                    .child(ink(format!("登录{name}以查看音乐库"), 20., p.fg, true))
                    .child(button(
                        "stream-login",
                        "user",
                        "去登录",
                        36.,
                        p.primary,
                        p.on_accent,
                        p.primary,
                        cx.listener(|s, _, _, _| (s.signal)(Signal::Login)),
                    )),
            );
        }
        let has_liked = !l.liked.is_null();
        let rt = self.rt.as_deref();
        if !has_liked && !signed_ncm {
            root = root.child(div().mt(px(14.)).child(ink(
                "这个平台未提供“我喜欢”列表。",
                14.,
                p.fg_muted,
                false,
            )));
        }
        let profile = row()
            .flex_1()
            .min_h(px(169.))
            .gap(px(24.))
            .px(px(32.))
            .rounded(px(24.))
            .bg(p.glass_bg_strong)
            .border_1()
            .border_color(p.glass_border)
            .child(
                row()
                    .size(px(104.))
                    .rounded_full()
                    .justify_center()
                    .bg(gpui::linear_gradient(
                        135.,
                        gpui::linear_color_stop(rgb(0xf6d365), 0.),
                        gpui::linear_color_stop(rgb(0xa8edea), 1.),
                    ))
                    .child(art(
                        &l.profile,
                        &["avatarUrl", "avatar"],
                        96.,
                        48.,
                        "user",
                        if p.is_dark {
                            rgb(0x242016).into()
                        } else {
                            rgb(0xfef3e2).into()
                        },
                        p.primary,
                        rt,
                    )),
            )
            .child(
                col()
                    .gap(px(4.))
                    .child(ink(format!("{name}个人音乐库"), 13., p.fg_muted, true))
                    .child(ink(
                        field(&l.profile, "nickname", "未登录用户"),
                        28.,
                        p.fg,
                        true,
                    ))
                    .child(div().mt(px(5.)).child(ink(
                        field(&l.profile, "signature", "暂无个人简介"),
                        14.,
                        p.fg_muted,
                        false,
                    ))),
            );
        let mut top = row().items_stretch().gap(px(30.)).child(profile);
        if has_liked {
            let card=l.liked.clone();let key_card=card.clone();let play_card=card.clone();let key_play=card.clone();
            let heading=row().gap(px(8.)).flex_wrap().child(ink("我的收藏",12.,p.primary,true).bg(p.primary_soft).rounded(px(6.)).px(px(10.)).py(px(4.))).when(l.liked_playlists.len() > 1, |c| {
                                let mut switcher = row().flex_wrap().gap(px(6.)).mt(px(4.));
                                for (idx, folder) in l.liked_playlists.iter().enumerate() {
                                    let selected = folder["id"] == l.liked["id"];
                                    let fname = folder["name"]
                                        .as_str()
                                        .unwrap_or("默认收藏夹")
                                        .to_owned();
                                    switcher = switcher.child(
                                        button(
                                            format!("stream-liked-picker-{idx}"),
                                            "",
                                            &fname,
                                            26.,
                                            if selected { p.primary_soft } else { p.card_bg },
                                            if selected { p.primary } else { p.fg_muted },
                                            if selected {
                                                p.primary_line
                                            } else {
                                                p.card_border
                                            },
                                            cx.listener(move |s, _, _, cx| {
                                                cx.stop_propagation();
                                                if let Some(home) = &mut s.home {
                                                    Arc::make_mut(home).select_liked_playlist(idx);
                                                    cx.notify();
                                                }
                                            }),
                                        ),
                                    );
                                }
                                c.child(switcher)
});
            let theme=cx.global::<ActiveThemeState>();let dark=theme.tone==twilight_theme::ThemeTone::Dark;
            let button_text=if dark{rgb(0x111111).into()}else{Hsla::white()};
            let button_end=if dark{theme.tokens.color_opt("--te-primary-400").unwrap_or(p.primary)}else{rgb(0x818cf8).into()};
            let play=audit("stream-liked-play",row().id("stream-liked-play").focusable().tab_stop(true).role(gpui::Role::Button).aria_label("播放全部")
                .h(px(46.)).px(px(32.)).gap(px(8.)).rounded_full().bg(gpui::linear_gradient(135.,gpui::linear_color_stop(p.primary,0.),gpui::linear_color_stop(button_end,1.)))
                .shadow(vec![gpui::BoxShadow{color:p.primary.opacity(if dark{0.22}else{0.3}),offset:gpui::point(px(0.),px(10.)),blur_radius:px(24.),spread_radius:px(0.),inset:false}]).cursor_pointer().hover(|d|d.opacity(0.88))
                .on_click(cx.listener(move|s,_,_,cx|{cx.stop_propagation();s.sections.play_first=true;s.open(play_card.clone(),cx);}))
                .on_key_down(cx.listener(move|s,e:&gpui::KeyDownEvent,w,cx|{if matches!(e.keystroke.key.as_str(),"enter"|"space"){cx.stop_propagation();w.prevent_default();s.sections.play_first=true;s.open(key_play.clone(),cx);}}))
                .child(prime_icon("play",px(14.),button_text)).child(ink("播放全部",14.,button_text,true)));
            let info=col().flex_1().min_w_0().items_start().child(heading)
                .child(div().mt(px(12.)).child(audit("stream-liked-open",ink(field(&l.liked,"name","我喜欢的音乐"),26.,p.fg,true))))
                .child(div().mt(px(6.)).child(ink(format!("{} 首歌曲",l.liked["trackCount"].as_u64().unwrap_or(0)),14.,p.fg_muted,false)))
                .child(div().mt(px(24.)).child(play));
            let edge=if width<780.{96.}else{140.};let has_cover=["coverSource","cover","coverUrl"].iter().any(|k|l.liked[*k].as_str().is_some_and(|s|!s.is_empty()));
            let cover=if has_cover{art(&l.liked,&["coverSource","cover","coverUrl"],edge,20.,"heart",p.primary_soft,p.primary,rt)}
                else{row().size(px(edge)).flex_shrink_0().justify_center().rounded(px(20.)).bg(p.primary_soft).child(row().size(px(48.)).justify_center().rounded_full().bg(p.danger_soft).child(prime_icon("heart-fill",px(21.),p.on_accent)))};
            top=top.child(row().id("stream-liked-list").focusable().tab_stop(true).role(gpui::Role::Button).aria_label("打开收藏歌单")
                .flex_1().min_w_0().min_h(px(237.)).px(px(32.)).py(px(22.)).gap(px(12.)).rounded(px(24.)).border_1().border_color(p.glass_border).bg(p.glass_bg_strong).cursor_pointer()
                .on_click(cx.listener(move|s,_,_,cx|s.open(card.clone(),cx)))
                .on_key_down(cx.listener(move|s,e:&gpui::KeyDownEvent,w,cx|{if matches!(e.keystroke.key.as_str(),"enter"|"space"){cx.stop_propagation();w.prevent_default();s.open(key_card.clone(),cx);}}))
                .child(info).child(cover));
        }
        root = root.child(if signed_ncm{self.ncm_home(p,width,cx)}else{top}).child(
            row().mt(px(30.)).justify_between().child(col()
                .gap(px(4.))
                .child(ink("我的歌单", 22., p.fg, true))
                .child(ink(
                    format!("{} 个在线列表", l.playlists.len()),
                    14.,
                    p.fg_muted,
                    false,
                ))).when(self.active_supports("createPlaylist"),|r|r.child(self.ncm_create_button(p,cx))),
        );
        let mut tabs = row()
            .gap(px(4.))
            .p(px(4.))
            .rounded_full()
            .border_1()
            .border_color(p.card_border);
        for (cat, n, count) in [
            (Category::All, "全部", l.playlists.len()),
            (
                Category::Created,
                "我创建的",
                l.playlists.iter().filter(|v| v["owned"] == true).count(),
            ),
            (
                Category::Saved,
                "我收藏的",
                l.playlists.iter().filter(|v| v["owned"] == false).count(),
            ),
        ] {
            let on = self.category == cat;
            tabs = tabs.child(button(
                format!("stream-tab-{n}"),
                "",
                &format!("{n}  {count}"),
                39.,
                if on { p.primary_soft } else { rgba(0).into() },
                if on { p.primary } else { p.fg_muted },
                rgba(0).into(),
                cx.listener(move |s, _, _, cx| {
                    s.category = cat;
                    s.visible = 48;
                    cx.notify()
                }),
            ));
        }
        root =
            root.child(row().mt(px(16.)).child(tabs))
                .child(div().mt(px(10.)).mb(px(16.)).child(ink(
                    "拖动歌单排序（触屏需长按）；键盘可用 Alt + ↑ / ↓ 调整。",
                    12.,
                    p.fg_muted,
                    false,
                )));
        let avail = (width - 8. - 2. * gutter(width) - 10.).clamp(160., 1320.);
        let cols = ((avail + 24.) / (if width < 900. { 258. } else { 304. }))
            .floor()
            .max(1.);
        let mut grid = row().flex_wrap().gap(px(24.));
        let mut count = 0;
        for card in &l.playlists {
            if !accepts(self.category, card) {
                continue;
            }
            if count >= self.visible {
                count += 1;
                continue;
            }
            let id = format!("stream-card-{}", label(&card["id"]));
            let item = card.clone();
            let context_card=card.clone();
            let source = label(&card["id"]);
            let key_id = source.clone();
            let target = source.clone();
            count += 1;
            grid = grid.child(audit(
                &id,
                row().relative().group("ncm-playlist-card")
                    .id(SharedString::from(id.clone()))
                    .w(px((avail - 24. * (cols - 1.)) / cols))
                    .tab_stop(true)
                    .on_drag(
                        DraggedPlaylist {
                            id: source,
                            name: field(card, "name", "").into(),
                        },
                        |drag, _, _, cx| cx.new(|_| drag.clone()),
                    )
                    .drag_over::<DraggedPlaylist>(|d, _, _, cx| {
                        d.border_2()
                            .border_color(cx.global::<ActiveThemeState>().palette.primary)
                    })
                    .on_drop(cx.listener(move |s, drag: &DraggedPlaylist, _, cx| {
                        s.move_card(&drag.id, &target, cx)
                    }))
                    .on_key_down(cx.listener(move |s, e: &gpui::KeyDownEvent, _, cx| {
                        if e.keystroke.modifiers.alt
                            && matches!(e.keystroke.key.as_str(), "up" | "down")
                        {
                            s.step_card(&key_id, if e.keystroke.key == "up" { -1 } else { 1 }, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .h(px(126.))
                    .px(px(18.))
                    .gap(px(18.))
                    .border_1()
                    .border_color(p.glass_border)
                    .rounded(px(20.))
                    .bg(p.glass_bg_strong)
                    .cursor_pointer()
                    .hover(|d| d.bg(p.hover_bg))
                    .on_click(cx.listener(move |s, _, _, cx| s.open(item.clone(), cx)))
                    .when(self.ncm_enabled(),|d|d.on_mouse_down(MouseButton::Right,cx.listener(move |s,e:&gpui::MouseDownEvent,_,cx|{
                        s.ncm_menu(context_card.clone(),e.position,cx);cx.stop_propagation();
                    })))
                    .child(art(
                        card,
                        &["coverSource", "cover", "coverUrl"],
                        88.,
                        14.,
                        "list",
                        if p.is_dark {
                            rgb(0x242016).into()
                        } else {
                            rgb(0xf3f0ff).into()
                        },
                        p.primary,
                        rt,
                    ))
                    .child(
                        col()
                            .flex_1()
                            .gap(px(4.))
                            .child(ink(field(card, "name", ""), 16., p.fg, true).truncate())
                            .child(ink(
                                format!("{} 首{}", card["trackCount"].as_u64().unwrap_or_default(),match card["owned"].as_bool(){Some(true)=>" · 创建",Some(false)=>" · 收藏",None=>""}),
                                13.,
                                p.fg_muted,
                                false,
                            )),
                    )
                    .when(self.active_supports("deletePlaylist"),|d|d.child(self.ncm_more_button(card,p,cx)))
                    .child(prime_icon("angle-right", px(14.), p.fg_muted)),
            ));
        }
        root.child(grid)
            .when_some(l.order_error.as_ref(), |d, e| {
                d.child(ink(e.clone(), 13., p.danger, false))
            })
            .when(count > self.visible, |d| {
                d.child(row().justify_center().child(button(
                    "stream-more-cards",
                    "",
                    "加载更多",
                    34.,
                    p.card_bg,
                    p.fg,
                    p.card_border,
                    cx.listener(|s, _, _, cx| {
                        s.visible += 48;
                        cx.notify();
                    }),
                )))
            })
            .when(count == 0, |d| {
                d.child(
                    col()
                        .items_center()
                        .gap(px(6.))
                        .py(px(30.))
                        .child(ink("暂无在线歌单", 16., p.fg, true))
                        .child(ink(
                            if self.active_supports("createPlaylist"){"点击右上角「创建歌单」开始整理在线音乐"}else{"当前账号还没有可展示的在线歌单"},
                            13.,
                            p.fg_muted,
                            false,
                        )),
                )
            })
            .when_some(
                if signed_ncm {
                    self.rt.as_ref().map(|r| r.ncm_listening_sync_status())
                } else {
                    None
                },
                |d, st| {
                    let status_text = if !st.available {
                        "网易云音源未启用，或此设备暂不支持听歌同步。".into()
                    } else if !st.enabled {
                        "已关闭".into()
                    } else if let Some(err) = &st.last_error {
                        err.clone()
                    } else if let Some(title) = &st.last_submitted_title {
                        format!(
                            "最近已提交：{} · {} 秒",
                            title,
                            st.last_submitted_seconds.unwrap_or(0)
                        )
                    } else {
                        "已开启，登录后播放的歌曲会在切歌或结束时提交。".into()
                    };
                    let enabled = st.enabled;
                    d.child(
                        row()
                            .mt(px(28.))
                            .px(px(20.))
                            .py(px(16.))
                            .justify_between()
                            .gap(px(16.))
                            .rounded(px(20.))
                            .border_1()
                            .border_color(p.glass_border)
                            .bg(p.glass_bg_strong)
                            .child(
                                col()
                                    .flex_1()
                                    .gap(px(4.))
                                    .child(ink("同步听歌记录到网易云", 15., p.fg, true))
                                    .child(ink(
                                        "将开启后实际收听的歌曲和时长同步至当前网易云账号。本地歌曲需已关联网易云歌曲。",
                                        12.,
                                        p.fg_muted,
                                        false,
                                    ))
                                    .child(ink(
                                        status_text,
                                        12.,
                                        if st.last_error.is_some() {
                                            p.danger
                                        } else if enabled {
                                            p.primary
                                        } else {
                                            p.fg_muted
                                        },
                                        false,
                                    )),
                            )
                            .child(audit(
                                "ncm-listening-sync-toggle",
                                button(
                                    "stream-ncm-listening-sync-toggle",
                                    if enabled { "check" } else { "power-off" },
                                    if enabled { "听歌同步：已开启" } else { "听歌同步：已关闭" },
                                    36.,
                                    if enabled { p.primary } else { p.card_bg },
                                    if enabled { p.on_accent } else { p.fg },
                                    if enabled { p.primary } else { p.card_border },
                                    cx.listener(|s, _, _, cx| s.toggle_ncm_listening_sync(cx)),
                                ),
                            )),
                    )
                },
            )
            .when(
                !signed_ncm
                    && (self.active_supports("fetchSavedAlbums")
                        || self.active_supports("fetchSavedArtists")),
                |d| d.child(div().mt(px(36.)).child(self.saved_view(p, width, cx))),
            )
    }
    pub(super) fn failure(&self, p: &BohrPalette, cx: &mut Context<Self>) -> Div {
        row()
            .gap(px(12.))
            .py(px(12.))
            .child(ink(self.error.clone(), 14., p.danger, false))
            .child(button(
                "stream-retry",
                "refresh",
                "重试",
                32.,
                p.card_bg,
                p.fg,
                p.card_border,
                cx.listener(|s, _, _, cx| {
                    if let Some(d) = &s.detail {
                        s.open(d.card.clone(), cx)
                    } else {
                        s.load(None, true, cx)
                    }
                }),
            ))
    }
    fn header(&mut self, p: &BohrPalette, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(twilight_core::NcmSongs::Recent(src))=&self.sections.songs {
            if self.echo.frame.is_some() {
                let src=src.clone();
                return self.echo_recent_header(&src,w,cx);
            }
            return self.recent_header(src,p,w,cx).into_any_element();
        }
        if self.echo.frame.is_some() {
            return self.echo_header(w,cx);
        }
        self.css_header(p,w,cx)
    }
    fn track(
        &mut self,
        i: usize,
        p: &BohrPalette,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !matches!(self.sections.songs,Some(twilight_core::NcmSongs::Recent(_))) {
            if self.echo.frame.is_some() {
                return self.echo_track(i,w,cx);
            }
            return self.css_track(i,p,w,cx);
        }
        if self.echo.frame.is_some() {
            return self.echo_recent_track(i,w,cx);
        }
        let heart=self.row_heart(i,p,cx);
        let recent=matches!(self.sections.songs,Some(twilight_core::NcmSongs::Recent(_)));
        let small = w.viewport_size().width.as_f32() < 800.;
        let Some(d) = &self.detail else {
            return div().into_any_element();
        };
        let Some(t) = d.row(i) else {
            self.fetch(i, false, cx);
            return div().h(px(64.)).into_any_element();
        };
        let part=d.parts.grouped(i);
        let id = field(t, "id", "");
        let sec = t["duration"].as_f64().unwrap_or(0.).max(0.) as u64;
        let now = self.current.as_ref().is_some_and(|(key, _)| key == id);
        let focus=w.use_keyed_state(format!("recent-row-focus-{i}"),cx,|_,cx|cx.focus_handle()).read(cx).clone();
        let key_focus=focus.clone();
        let selected=d.selection.contains(i);
        let motion=super::recent_motion::resolve(&format!("row-{i}-{id}"),super::recent_motion::Part::Row{selected,playing:now},p,w,cx);
        let selected_edge=motion.paint.edge;
        let mut r = row()
            .id(("stream-row", i))
            .group("stream-stage-row")
            .track_focus(&focus)
            .tab_stop(true)
            .role(gpui::Role::Row)
            .aria_selected(selected)
            .aria_label(format!(
                "{} · {}，按回车播放，空格选择",
                field(t, "title", ""),
                field(t, "artist", "")
            ))
            .on_key_down(cx.listener(move |s, e: &gpui::KeyDownEvent, w, cx|s.row_key(i,&key_focus,e,w,cx)))
            .w_full()
            .h(px(64.))
            .px(px(if recent{14.}else{22.}))
            .gap(px(16.))
            .when(!recent,|d|d.border_x_1())
            .border_color(p.card_border)
            .when(i + 1 == d.total, |r| r.rounded_b(px(18.)).border_b_1())
            .relative().bg(motion.paint.fill).shadow(motion.paint.shadow.clone())
            .when(now&&motion.paint.underlay>0., |r|r.child(
                div().absolute().inset_0().opacity(motion.paint.underlay).child(
                    twilight_ui::BackdropBlur::new(gpui::SharedString::from(format!("recent-current-glass-{i}")),px(18.)).rounded_filter(px(10.),1.6))))
            .when(!selected&&motion.paint.show_underlay&&motion.paint.underlay>0.,|r|r.child(div().absolute().inset_0().rounded(px(10.))
                .bg(if p.is_dark{rgb(0x1e293b).opacity(0.74*motion.paint.underlay)}else{rgb(0x0f172a).opacity(0.055*motion.paint.underlay)})
                .border_1().border_color(if p.is_dark{rgb(0x94a3b8).opacity(0.16*motion.paint.underlay)}else{rgb(0x0f172a).opacity(0.06*motion.paint.underlay)})))
            .when(selected&&now,|r|r.child(div().absolute().inset_0().opacity(motion.paint.underlay).rounded(px(10.)).border_1().border_color(rgba(0x7c4dff2e))
                .bg(gpui::linear_gradient(180.,gpui::linear_color_stop(if p.is_dark{rgba(0xffffff1f)}else{rgba(0xffffff61)},0.),
                    gpui::linear_color_stop(if p.is_dark{rgba(0xffffff0d)}else{rgba(0xffffff33)},1.)))))
            .when(selected,|r|r.relative().child(div().absolute().left_0().right_0().opacity(motion.paint.underlay)
                .top(px(if now{0.}else{3.})).bottom(px(if now{0.}else{3.})).rounded(px(10.)).border_l(px(3.)).border_color(selected_edge)))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, e: &gpui::MouseDownEvent, w, cx| {
                    s.row_menu(i, e.position, w, cx);
                    cx.stop_propagation()
                }),
            )
            .on_click(cx.listener(move |s, e: &ClickEvent, _, cx|s.row_click(i,e,cx)));
        r=motion.observe(r);
        // SongList's history index is part of its row, not a nested playback button.
        let mark = if now {prime_icon("volume-up",px(15.),p.primary)}
            else {ink((i+1).to_string(),13.,p.fg_muted,false).into_any_element()};
        r = r
            .child(audit(&format!("recent-index-{i}"),row().w(px(30.)).child(mark)))
            .child(
                row()
                    .flex_1()
                    .gap(px(if recent{28.}else{12.}))
                    .when(!part,|r|r.child(row().gap(px(6.))
                        .when(d.selection.len()>0,|c|c.child(self.recent_checkbox(i,d.selection.contains(i),p,w,cx)))
                        .child(art(
                        t,
                        &["coverSource", "cover", "coverUrl", "picUrl"],
                        if recent{52.}else{42.},
                        6.,
                        "note",
                        if p.is_dark {
                            rgb(0x26272b).into()
                        } else {
                            p.subtle_bg
                        },
                        muted(p),
                        self.rt.as_deref(),
                    ))))
                    .child(
                        col()
                            .flex_1()
                            .gap(px(2.))
                            .child({
                                let track=t.clone();
                                audit(&format!("stream-row-title-{i}"),div()
                                    .id(("stream-row-title",i)).role(gpui::Role::Button)
                                    .focusable().tab_stop(true).cursor_pointer()
                                    .hover(|s|s.opacity(0.75)).focus_visible(|s|s.underline())
                                    .on_click(cx.listener(move|s,_,_,cx|{cx.stop_propagation();(s.signal)(Signal::TrackInfo(track.clone()));}))
                                    .child(ink(
                                    if part{field(&t["mediaPart"],"title","").to_string()}else{field(t,"title","").to_string()},
                                    14.,
                                    p.fg,
                                    true,
                                ).truncate()))
                            })
                            .when(!part,|r|r.child({
                                let source = field(t, "source", "local");
                                let artists = if source == "network" { vec![json!({"name":field(t,"artist","")})] } else { super::track_artists(t) };
                                let mut credits = row().overflow_hidden();
                                for (at, artist) in artists.into_iter().enumerate() {
                                    let Some(name) = artist["name"].as_str().filter(|s|!s.trim().is_empty()) else {continue;};
                                    let link = if matches!(source, "local" | "network") { Signal::HistoryArtist {
                                        key: artist["localArtistKey"].as_str().map(str::to_owned), name: name.trim().to_owned()
                                    } }
                                        else { Signal::ProviderCredit {track:t.clone(), artist:Some(artist.clone())} };
                                    if at>0 {credits=credits.child(ink(" / ",12.,p.fg_muted,false));}
                                    let key = format!("stream-row-artist-{i}-{at}");
                                    credits=credits.child(audit(&key,div().id(SharedString::from(key.clone())).min_w_0()
                                        .role(gpui::Role::Button).focusable().tab_stop(true).cursor_pointer()
                                        .hover(|s|s.opacity(0.75)).focus_visible(|s|s.underline())
                                        .on_click(cx.listener(move |s,_,_,cx|{cx.stop_propagation();(s.signal)(link.clone());}))
                                        .child(ink(name,12.,p.fg_muted,false).truncate())));
                                }
                                audit(&format!("stream-row-artist-{i}"),credits)
                            })),
                    ),
            )
            .children(heart)
            .when(recent && t["source"].as_str().is_some_and(|s|s!="local"), |r|r.child(
                ink(source_word(t["source"].as_str().unwrap_or_default(), true),11.,p.primary,true).max_w(px(94.)).truncate()
                    .px(px(6.)).rounded_full().bg(p.primary_soft).border_1().border_color(p.primary_line)))
            .when(!small && !part, |d| {
                let album_track = t.clone();
                let can_album = !field(t, "album", "").trim().is_empty();
                d.child(
                    audit(&format!("stream-row-album-{i}"),div()
                        .id(("stream-row-album", i))
                        .w(gpui::relative(0.30))
                        .when(can_album, |a| {
                            a.role(gpui::Role::Button).focusable().tab_stop(true).cursor_pointer()
                                .hover(|s| s.opacity(0.75))
                                .focus_visible(|s|s.underline())
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    cx.stop_propagation();
                                    let source = field(&album_track, "source", "local");
                                    (s.signal)(if matches!(source,"local"|"network") {
                                        Signal::HistoryAlbum { source:source.into(), track_id:field(&album_track,"id","").into() }
                                    } else {
                                        Signal::ProviderCredit {track:album_track.clone(), artist:None}
                                    });
                                }))
                        })
                        .child(ink(field(t, "album", ""), 13., p.fg_muted, false).truncate())).w(gpui::relative(0.30)),
                )
            })
            .child(
                col().w(px(72.)).items_end().gap(px(2.)).child(ink(
                    if recent {format!("{:02}:{:02}",sec/60,sec%60)}else{format!("{}:{:02}",sec/60,sec%60)},13.,p.fg,false))
                    .when(recent,|d|d.child(ink(t["format"].as_str().or(t["codec"].as_str()).unwrap_or_default().to_uppercase(),11.,p.fg_muted,false))),
            );
        if recent {div().py(px(2.)).px(px(14.)).child(audit(&format!("stream-row-{i}"),r.rounded(px(10.)))).into_any_element()} else {audit(&format!("stream-row-{i}"),r).into_any_element()}
    }
}

/// A source as people say it: providers register English names, the page speaks Chinese.
/// `short` is the tag-sized form used beside a row's artist.
pub(in crate::provider_library) fn source_word(name: &str, short: bool) -> String {
    match name.trim().to_ascii_lowercase().as_str() {
        "ncm" | "netease cloud music" | "netease" => (if short { "网易云" } else { "网易云音乐" }).into(),
        "bili" | "bilibili" => "哔哩哔哩".into(),
        "radio" => "电台".into(),
        "network" => "网络源".into(),
        "local" => (if short { "本地" } else { "本地音乐" }).into(),
        _ => name.to_owned(),
    }
}
