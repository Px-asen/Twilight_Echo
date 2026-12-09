use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn render(
    target_id: &str, is_group: bool, items: &[ZoneQueueItemModel], total: usize,
    current_index: Option<usize>, search_input: &str, busy: bool, open: bool,
    can_load: bool, playing: bool, actions: &ZonesActions, locale: UiLocale,
    window: &mut Window, cx: &mut App, pal: &HubPalette,
) -> AnyElement {
    let bus = actions.clone();
    let target = target_id.to_owned();
    let index = current_index.unwrap_or(0);
    let rows = items.iter().enumerate().take(6).collect::<Vec<_>>();
    let remaining = total.saturating_sub(index + rows.len());
    let caption = if total == 0 { l(locale,"尚未载入音乐","No music loaded").into() }
        else if locale.is_en() { format!("Track {} / {total}", (index+1).min(total)) }
        else { format!("第 {} / {total} 首", (index+1).min(total)) };
    let mut card = hub_card(pal).flex_1().w_full().child(div().flex().items_start().justify_between().gap(px(12.))
        .child(div().flex().flex_col().gap(px(4.))
            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(l(locale,"队列","Queue")))
            .child(div().text_size(px(12.)).text_color(pal.fg_muted).child(caption)))
        .when(can_load && !open, |d| d.child(zone_audit("zone-queue-open-btn",
            BohrButton::new("zone-queue-open", l(locale,"从曲库载入","Load from Library"))
                .size(BohrButtonSize::Sm).variant(BohrButtonVariant::Ghost)
                .on_click(move |_,w,_| { bus.emit(&ZonesAction::OpenQueueLoader(target.clone())); w.refresh(); })))));
    if rows.is_empty() {
        card = card.child(div().py(px(28.)).flex().flex_col().items_center().gap(px(8.))
            .child(ThemeIcon::new(ThemeIconSlot::PlaybackQueue).size(px(26.)).color(pal.fg_muted))
            .child(div().text_size(px(13.)).child(if is_group { l(locale,"组队列为空","The group queue is empty") } else { l(locale,"这个声区还没有队列","This zone has no queue yet") }))
            .child(div().text_size(px(12.)).text_color(pal.fg_muted).child(l(locale,"每个声区的队列彼此独立，载入后保持暂停待播。","Each zone has its own queue; loading leaves it paused."))));
    } else {
        card = card.child(div().flex().flex_col().gap(px(2.)).children(rows.iter().map(|(position,item)| {
            let current = *position == 0;
            div().px(px(8.)).py(px(8.)).rounded(px(10.)).flex().items_center().gap(px(10.))
                .when(current, |d| d.bg(pal.subtle_bg))
                .child(CoverImg::new(item.cover_url.clone(),px(36.),px(8.)).fallback_slot(ThemeIconSlot::PlaybackQueue))
                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.))
                    .child(div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_ellipsis().child(item.title.clone()))
                    .child(div().text_size(px(11.5)).text_color(pal.fg_muted).text_ellipsis().child(if item.artist.is_empty() { l(locale,"未知艺术家","Unknown Artist").into() } else { item.artist.clone() })))
                .child(div().flex_none().text_size(px(11.)).text_color(if current { pal.primary } else { pal.fg_muted })
                    .flex().items_center().gap(px(5.))
                    .when(current && playing, |d| d.child(zone_visuals::Bars { id: format!("queue-{target_id}"), color: pal.primary }))
                    .child(if current { l(locale,if playing {"正在播放"} else {"当前"},if playing {"Playing"} else {"Current"}).into() } else { format_duration_mmss(item.duration) }))
        })));
    }
    if remaining > 0 {
        card = card.child(div().text_size(px(12.)).text_color(pal.fg_muted).child(if locale.is_en() { format!("{remaining} more tracks") } else { format!("之后还有 {remaining} 首") }));
    }
    if can_load && open {
        let focus = make_focus_handle("zone-queue-search", window, cx);
        let mounted = window.use_keyed_state("zone-queue-open-focus", cx, |_,_|None::<String>);
        if mounted.read(cx).as_deref() != Some(target_id) {
            focus.focus(window,cx);
            mounted.update(cx, |v,_|*v=Some(target_id.into()));
        }
        let reveal = zone_pick_request(window,cx);
        let target = target_id.to_owned();
        let scroll = window.use_keyed_state("zones-page-scroll-handle",cx,|_,_|ScrollHandle::new()).read(cx).clone();
        let b_change = actions.clone();
        let load = if is_group { ZonesAction::LoadGroupQueue { group_id: target_id.into(), query: search_input.into() } }
            else { ZonesAction::LoadZoneQueue { zone_id: target_id.into(), query: search_input.into() } };
        let b_submit = actions.clone(); let keyboard_load = load.clone();
        let b_load = actions.clone(); let b_cancel = actions.clone();
        card = card.child(div().pt(px(16.)).border_t_1().border_color(pal.card_border).flex().flex_col().gap(px(10.))
            .child(div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).child(l(locale,"从曲库载入新队列","Load a new queue from Library")))
            .child(div().flex().flex_wrap().gap(px(8.))
                .child(div().flex_1().min_w(px(180.)).on_children_prepainted(move|bounds,w,cx| {
                    if reveal.borrow().as_deref()==Some(target.as_str()) && let Some(b)=bounds.first() {
                        reveal.borrow_mut().take();let off=scroll.offset();scroll.set_offset(point(off.x,off.y+scroll.bounds().origin.y+px(70.)-b.origin.y));w.refresh();
                    }
                    let _=cx;
                }).child(zone_audit("zone-queue-search-in",BohrInput::new("zone-queue-search-input",search_input.to_owned())
                    .placeholder(l(locale,"曲名、艺术家或专辑；留空使用整个曲库","Title, artist or album; leave blank for all music"))
                    .track_focus(focus).disabled(busy)
                    .on_change(move|value,w,_|{b_change.emit(&ZonesAction::UpdateQueueSearch(value));w.refresh();})
                    .on_submit(move|_,_,_|{if !busy {b_submit.emit(&keyboard_load);}}))))
                .child(zone_audit("zone-queue-load-btn",BohrButton::new("zone-queue-load",l(locale,"载入并暂停","Load and Pause"))
                    .size(BohrButtonSize::Sm).variant(BohrButtonVariant::Primary).disabled(busy)
                    .on_click(move|_,_,_|b_load.emit(&load))))
                .child(zone_audit("zone-queue-cancel-btn",BohrButton::new("zone-queue-cancel",l(locale,"取消","Cancel"))
                    .size(BohrButtonSize::Sm).variant(BohrButtonVariant::Secondary).disabled(busy)
                    .on_click(move|_,_,_|b_cancel.emit(&ZonesAction::CloseQueueLoader)))))
            .child(div().text_size(px(12.)).text_color(pal.fg_muted).child(if is_group {
                l(locale,"替换整个同步组的队列，载入后保持暂停，不影响其他声区。","Replace the group queue and leave it paused; other zones are unaffected.")
            } else {l(locale,"替换此声区的队列，载入后保持暂停，不影响其他声区。","Replace this zone's queue and leave it paused; other zones are unaffected.")})));
    } else {
        let mounted = window.use_keyed_state("zone-queue-open-focus",cx,|_,_|None::<String>);
        mounted.update(cx, |v,_|*v=None);
        if !can_load { card=card.child(div().text_size(px(12.)).text_color(pal.fg_muted).child(l(locale,"此声区正在同步组中，请在同步组里更换队列。","This zone belongs to a sync group. Change its queue from the group."))); }
    }
    card.into_any_element()
}
