//! Main library table: activation, selection and metadata links are separate targets.
use super::{LibraryTrackItem, LocalPagesAction, LocalPagesActions, SelectionLeaseManager};
use super::library_css as css;
use gpui::{prelude::*, *};
use std::time::{Duration, Instant};
use twilight_theme::ThemeIconSlot;
use twilight_ui::{ActiveLocaleState, ActiveThemeState, CoverImg, ThemeIcon, l};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    Click {
        count: usize,
        control: bool,
        shift: bool,
    },
    Toggle,
    Play,
    Info,
    Artist,
    Album,
}

#[derive(Clone)]
pub(crate) struct ManualDrag {
    pub generation: u64,
    pub index: usize,
    pub ranges: Vec<(usize, usize)>,
    pub title: String,
}
impl Render for ManualDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = &cx.global::<ActiveThemeState>().palette;
        div()
            .px(px(12.))
            .py(px(8.))
            .rounded(px(8.))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.card_border)
            .shadow_md()
            .text_size(px(13.))
            .child(self.title.clone())
    }
}

#[derive(Default)]
pub struct ClickSequence {
    selected_at: Option<Instant>,
}

impl ClickSequence {
    /// Returns true only when the source row would start playback. A second click
    /// must not play a row whose first click removed the last selected item.
    pub fn activate(
        &mut self,
        selection: &mut SelectionLeaseManager,
        index: usize,
        gesture: Gesture,
        double: bool,
        now: Instant,
    ) -> bool {
        if index >= selection.total_items {
            return false;
        }
        match gesture {
            Gesture::Play => true,
            Gesture::Toggle => {
                selection.toggle_index(index);
                false
            }
            Gesture::Click {
                count: 1,
                control,
                shift,
            } => {
                if shift && selection.selected_count() != 0 && selection.anchor_index.is_some() {
                    let anchor = selection.anchor_index.unwrap();
                    selection.add_range(anchor, index);
                } else if control || selection.selected_count() != 0 {
                    selection.toggle_index(index);
                } else {
                    self.selected_at = None;
                    return !double;
                }
                self.selected_at = Some(now);
                false
            }
            Gesture::Click {
                count: 2,
                control: false,
                shift: false,
            } if double && selection.selected_count() == 0 => !self
                .selected_at
                .take()
                .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_secs(1)),
            _ => false,
        }
    }
}

fn cell(share: f32) -> Div {
    div()
        .flex_basis(px(0.))
        .flex_grow(share)
        .min_w_0()
        .px(px(14.))
}
fn fixed(width: f32) -> Div {
    div().w(px(width)).flex_shrink_0().px(px(14.))
}
pub(crate) fn heading(selecting: bool, dark: bool, cx: &App) -> impl IntoElement {
    heading_height(selecting,dark,40.,cx)
}
pub(super) fn heading_height(selecting:bool,dark:bool,height:f32,cx:&App)->impl IntoElement {
    let locale = ActiveLocaleState::current(cx);
    css::surface(div()
        .flex()
        .items_center()
        .w_full()
        .h(px(height))
        .rounded_b(px(12.))
        .border_b_1()
        .border_color(if dark {
            rgba(0xffffff14)
        } else {
            rgba(0x5646a014)
        })
        .text_size(px(11.))
        .font_weight(FontWeight::BOLD)
        .text_color(if dark { rgb(0xaeb3c3) } else { rgb(0x596070) })
        .child(css::surface(fixed(46.).h_full().flex().items_center().text_color(if dark{rgba(0x94a3b8b8)}else{rgba(0x5058749e)}).when(dark,|d|d.bg(rgb(0x101623))).child("#"),"th",&["col-index"]))
        .child(css::surface(fixed(if selecting { 104. } else { 80. }).h_full().when(dark,|d|d.bg(rgb(0x101623))),"th",&["col-cover-header"]))
        .child(css::surface(cell(1.25).h_full().flex().items_center().when(dark,|d|d.bg(rgb(0x101623))).child(l(locale, "标题", "Title")),"th",&["col-info"]))
        .child(css::surface(cell(0.65).h_full().flex().items_center().when(dark,|d|d.bg(rgb(0x101623))).child(l(locale, "专辑", "Album")),"th",&["col-album"]))
        .child(css::surface(fixed(160.).h_full().when(dark,|d|d.bg(rgb(0x101623))).flex().items_center().justify_end().child(l(locale, "时长", "Duration")),"th",&["col-duration"])),"tr",&[])
}
pub(crate) fn control(
    id: String,
    action: LocalPagesAction,
    bus: &LocalPagesActions,
) -> Stateful<Div> {
    control_raw(id,action,bus).focus_visible(|s|s.border_1().border_color(rgb(0x8386de)))
}
pub(super) fn control_raw(id:String,action:LocalPagesAction,bus:&LocalPagesActions)->Stateful<Div> {
    let kb = bus.clone();
    let mouse = bus.clone();
    let key = action.clone();
    let checkbox = matches!(&action, LocalPagesAction::CatalogRow { gesture: Gesture::Toggle, .. });
    let audit = id.clone();
    div()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(audit.clone(), b, cx))
        .id(SharedString::from(id))
        .focusable()
        .tab_stop(true)
        .cursor_pointer()
        .on_click(move |event, _, cx| {
            // KeyDown already owns Enter/Space, including held-key suppression.
            // GPUI also synthesizes a KeyUp click for this focused element.
            if matches!(event, ClickEvent::Keyboard(_)) {
                cx.stop_propagation();
                return;
            }
            mouse.dispatch(&action);
            cx.stop_propagation();
        })
        .on_key_down(move |e, w, cx| {
            if checkbox && e.keystroke.key == "enter" {
                w.prevent_default();
                cx.stop_propagation();
                return;
            }
            if matches!(e.keystroke.key.as_str(), "space" | " ")
                || (!checkbox && e.keystroke.key == "enter") {
                if !e.is_held {
                    kb.dispatch(&key);
                }
                w.prevent_default();
                cx.stop_propagation();
            }
        })
}
/// Delimiters are ordinary text: only the individual name accepts a click or tab stop.
pub(super) fn local_artist_names(
    track: &LibraryTrackItem, display: usize, bus: &LocalPagesActions, color: Hsla,
) -> AnyElement {
    let mut names = div().flex().items_center().min_w_0().max_w_full().overflow_hidden()
        .mt(px(2.)).line_height(px(16.8)).text_size(px(12.)).font_weight(FontWeight::MEDIUM)
        .text_color(color);
    for (i, (key, name)) in track.local_artist_links.iter().enumerate() {
        if i != 0 { names = names.child(div().flex_shrink_0().child(" / ")); }
        let id = if i == 0 { format!("sl-row-{display}-artist") } else { format!("sl-row-{display}-artist-{i}") };
        let target = control_raw(id, LocalPagesAction::OpenArtist(key.clone()), bus)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .aria_label(name.clone()).min_w_0().truncate().child(name.clone());
        names = names.child(css::interactive(target, css::semantic("button",&["track-artist","metadata-link"]), None));
    }
    names.into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn row(
    t: &LibraryTrackItem,
    display: usize,
    index: usize,
    selecting: bool,
    selected: bool,
    playing: bool,
    dark: bool,
    source_label: Option<String>,
    drag: Option<ManualDrag>,
    bus: &LocalPagesActions,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    row_layout(t,display,index,selecting,selected,playing,dark,source_label,drag,bus,w,cx,None)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn album_row(t:&LibraryTrackItem,display:usize,index:usize,selecting:bool,selected:bool,playing:bool,dark:bool,bus:&LocalPagesActions,w:&mut Window,cx:&mut App,compact:bool)->AnyElement {
    row_layout(t,display,index,selecting,selected,playing,dark,None,None,bus,w,cx,Some(compact))
}

#[allow(clippy::too_many_arguments)]
fn row_layout(
    t:&LibraryTrackItem,display:usize,index:usize,selecting:bool,selected:bool,playing:bool,
    dark:bool,source_label:Option<String>,drag:Option<ManualDrag>,bus:&LocalPagesActions,
    w:&mut Window,cx:&mut App,album:Option<bool>,
) -> AnyElement {
    let is_album=album.is_some();
    let compact=album==Some(true);
    let theme = ActiveThemeState::for_window(w,cx).cloned().unwrap_or_default();
    let p = &theme.palette;
    let accent = p.primary;
    let selected_bg = theme.tokens
        .color("library.selection.surface");
    let selected_indicator = theme.tokens
        .color("library.selection.indicator");
    let soft = p.subtle_bg;
    let ink = if dark { rgb(0xf0f2f8) } else { rgb(0x0f172a) };
    let row_text=theme.tokens.color("library.row.text");
    let artist_color=if dark{rgba(0x94a3b8d1)}else{rgba(0x475070ad)};
    let index_color=if dark{rgba(0x94a3b8b8)}else{rgba(0x5058749e)};
    let id = &t.id;
    let action = |gesture| LocalPagesAction::CatalogRow {
        id: id.clone(),
        index,
        gesture,
    };
    let keys = bus.clone();
    let right = bus.track_context_handler(id.clone(), Some(index));
    let keyboard_id = id.clone();
    let manual = drag.is_some();
    let row_semantic = css::row_semantic(selected,playing,manual);
    let row_height = css::row_height(&row_semantic,w,cx);
    let hovered=*w.use_keyed_state(format!("library-css-hover-catalog-row-{index}-{id}"),cx,|_,_|false).read(cx);
    let radius=twilight_ui::native_style_scope::current(w,cx).and_then(|c|c.compute(row_semantic.clone()).patch.radii[0]).and_then(|r|if let twilight_theme::native_style::Length::Px(n)=r{Some(n)}else{None}).unwrap_or(if is_album{8.}else{10.});
    let click_bus = bus.clone();
    let click_id = id.clone();
    let fh = w
        .use_keyed_state(
            SharedString::from(format!("catalog-focus-{index}-{id}")),
            cx,
            |_, cx| cx.focus_handle(),
        )
        .read(cx)
        .clone();
    let key_focus = fh.clone();
    let audit = format!("sl-row-{display}");
    let row = div()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(audit.clone(), b, cx))
        .id(SharedString::from(format!("catalog-row-{index}-{id}")))
        .track_focus(&fh)
        .role(Role::Row)
        .aria_label(format!("{} · {}，按回车播放，空格选择",t.title,t.artist))
        .aria_selected(selected)
        .tab_stop(true)
        .flex()
        .relative()
        .items_center()
        .w_full()
        .h(px(64.))
        .rounded(px(10.))
        .when(is_album,|d|d.rounded(px(8.)).border_b_1().border_color(theme.tokens.color("color.neutral.500").opacity(0.07)))
        .when(playing || selected, |d| {
            d.bg(if selected {
                selected_bg
            } else {
                if dark {accent.opacity(0.16)}else{rgba(0x7c4dff14).into()}
            })
        })
        .cursor_pointer()
        .on_mouse_down(MouseButton::Right, right)
        // SongList activates on release for ordinary, album and draggable rows.
        // Native focus on press is owned by the deepest focusable control.
        .on_click(move |event, _, cx| {
                if matches!(event, ClickEvent::Keyboard(_)) {
                    cx.stop_propagation();
                    return;
                }
                click_bus.dispatch(&LocalPagesAction::CatalogRow {
                    id: click_id.clone(),
                    index,
                    gesture: Gesture::Click {
                        count: event.click_count(),
                        control: event.modifiers().control || event.modifiers().platform,
                        shift: event.modifiers().shift,
                    },
                })
        })
        .when_some(drag, |el, drag| {
            let drop = bus.clone();
            let generation = drag.generation;
            el.on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                .drag_over::<ManualDrag>(move |style, drag, _, _| {
                    if drag.generation == generation {
                        if drag.index < index {
                            style.border_b_2().border_color(accent)
                        } else {
                            style.border_t_2().border_color(accent)
                        }
                    } else {
                        style
                    }
                })
                .on_drop(move |drag: &ManualDrag, _, _| {
                    if drag.generation == generation {
                        drop.dispatch(&LocalPagesAction::ReorderManualDrag {
                            generation,
                            source: drag.index,
                            target: index,
                            ranges: drag.ranges.clone(),
                        });
                    }
                })
        })
        .on_key_down(move |e, w, cx| {
            let m = e.keystroke.modifiers;
            if !key_focus.is_focused(w) || m.alt || m.platform || m.shift {
                return;
            }
            if e.keystroke.key == "a" && m.control {
                if !e.is_held {
                    keys.dispatch(&LocalPagesAction::SelectWholeCatalog);
                }
                w.prevent_default();
                cx.stop_propagation();
                return;
            }
            let gesture = match e.keystroke.key.as_str() {
                "enter" if !m.control => Gesture::Play,
                "space" | " " => Gesture::Toggle,
                _ => return,
            };
            if !e.is_held {
                keys.dispatch(&LocalPagesAction::CatalogRow {
                    id: keyboard_id.clone(),
                    index,
                    gesture,
                });
            }
            w.prevent_default();
            cx.stop_propagation();
        });
    let sub = |name: &str, g| control_raw(format!("sl-row-{display}-{name}"), action(g), bus);
    let seconds = t.duration_sec.max(0.) as u64;
    let quality = twilight_core::twilight_db::album_view::quality_label(
        &t.format_badge,
        t.sample_rate_hz,
        t.bit_depth,
    );
    let index_cell = css::surface(fixed(if is_album{40.}else{46.})
        .when(is_album,|d|d.px(px(8.)).text_center())
        .whitespace_nowrap()
        .text_size(px(13.))
        .text_color(index_color)
        .child(if playing {
            ThemeIcon::new(ThemeIconSlot::LibraryPlaying)
                .size(px(15.))
                .color(accent)
                .into_any_element()
        } else {
            div().child((display + 1).to_string()).into_any_element()
        }),"td",&["col-index"]);
    let cover = css::surface(fixed(if is_album{38.}else if selecting { 104. } else { 80. }).when(is_album,|d|d.px(px(0.))).child(css::surface(div()
        .w(px(if is_album{32.}else if selecting{76.}else{52.})).h(px(52.)).flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(6.))
        .when(selecting, |d| {
            d.child(
                css::interactive(sub("check", Gesture::Toggle)
                    .role(Role::CheckBox).aria_toggled(selected.into())
                    .size(px(18.))
                    .flex_shrink_0()
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(css::surface(div().size(px(16.)).flex_shrink_0().rounded(px(4.)).border(px(1.5))
                        .border_color(if selected{accent}else{rgba(0x7c4dff73).into()})
                        .bg(if selected{accent}else if dark{rgba(0x1c2030eb).into()}else{rgba(0xffffffeb).into()})
                        .flex().items_center().justify_center()
                        .when(selected,|d|d.child(
                            ThemeIcon::new(ThemeIconSlot::LibrarySelected)
                                .size(px(9.))
                                .color(rgb(0xffffff)),
                        )),"span",&["track-select-box"])),{
                        let mut semantic=css::semantic("input",&["track-select-checkbox"]).attribute("type","checkbox");
                        semantic.state.checked=selected;semantic
                    },None),
            )
        })
        .when(!is_album,|d|d.child({
            let radius = theme.tokens.length(
                "playback.artwork.listRadius",
                w.viewport_size().width.as_f32(),
            );
            css::surface(div()
                .size(px(52.))
                .rounded(radius)
                .border_1()
                .border_color(rgba(0x0f172a14))
                .shadow(vec![BoxShadow {
                    color: rgba(0x5646a01a).into(),
                    offset: point(px(0.), px(3.)),
                    blur_radius: px(8.),
                    spread_radius: px(0.),
                    inset: false,
                }])
                .child(match &t.cover_url {
                    Some(_) => {
                        CoverImg::new(t.cover_url.clone(), px(50.), radius)
                            .cached_thumbnail()
                            .into_any_element()
                    }
                    None => img(crate::playing_music::stage::default_art(!dark))
                        .size(px(50.))
                        .rounded(radius)
                        .object_fit(ObjectFit::Cover)
                        .into_any_element(),
                }),"img",&["cover-img"])
        })),"div",if selecting{&["track-cover-cell","has-selection"]}else{&["track-cover-cell"]})),"td",&["col-cover"]);
    div()
        .w_full()
        .h(px(row_height+4.))
        .py(px(2.))
        .child(
            css::interactive_defaults(row
                .when(playing,|d|d.child(twilight_ui::BackdropBlur::new(SharedString::from(format!("library-row-material-{index}-{id}")),px(18.)).rounded_filter(px(radius),1.6).clamp_to_bounds()))
                .when(playing || hovered || selected,|d|d.child({
                    let overlay=div().absolute().inset_0().rounded(px(radius));
                    if selected {
                        overlay.when(!playing,|d|d.top(px(3.)).bottom(px(3.))).border_l(px(3.)).border_color(selected_indicator)
                            .when(playing,|d|d.bg(linear_gradient(180.,linear_color_stop(if dark{rgba(0xffffff1f)}else{rgba(0xffffff61)},0.),linear_color_stop(if dark{rgba(0xffffff0d)}else{rgba(0xffffff33)},1.))))
                    }else{overlay.bg(if dark{rgba(0x1e293bbd)}else{rgba(0x0f172a0e)}).border_1().border_color(if dark{rgba(0x94a3b847)}else{rgba(0x0f172a1a)})}
                }))
                .child(index_cell)
                .when(!is_album || selecting,|d|d.child(cover))
                .child(
                    css::surface(cell(1.25)
                        .when(is_album,|d|d.pl(px(12.)).pr(px(14.)))
                        .flex()
                        .flex_col()
                        .items_start()
                        .justify_center()
                        .child({
                            let title = css::interactive(sub("title", Gesture::Info)
                                .max_w_full()
                                .truncate()
                                .text_size(px(14.))
                                .line_height(relative(1.4))
                                .font_weight(if playing{FontWeight::BLACK}else{FontWeight::BOLD})
                                .text_color(ink)
                                .child(t.title.clone()),css::semantic("button",&["track-title","metadata-link"]),None);
                            css::surface(div().w_full().min_w_0().child(match source_label.or_else(||t.metadata_match_label.clone()) {
                                None => title.into_any_element(),
                                Some(label) => div()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.))
                                    .child(title)
                                    .child(
                                        div()
                                            .max_w(px(150.))
                                            .text_ellipsis()
                                            .flex_shrink_0()
                                            .text_size(px(11.))
                                            .font_weight(FontWeight::EXTRA_BOLD)
                                            .line_height(px(14.85))
                                            .py(px(2.))
                                            .px(px(7.))
                                            .rounded_full()
                                            .border_1()
                                            .border_color(rgba(0x7c4dff2e))
                                            .bg(rgba(0x7c4dff14))
                                            .text_color(rgb(0x6f4ee8))
                                            .child(label),
                                    )
                                    .into_any_element(),
                            }),"div",&["track-title-row"])
                        })
                        .child(if !t.local_artist_links.is_empty() {
                            local_artist_names(t, display, bus, artist_color.into())
                        } else {
                            css::interactive(sub("artist", Gesture::Artist)
                                .max_w_full()
                                .truncate()
                                .mt(px(2.)).line_height(px(16.8))
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(artist_color)
                                .child(t.artist.clone()),css::semantic("button",&["track-artist","metadata-link"]),None).into_any_element()
                        }),"td",&["col-info"]),
                )
                .when(!is_album,|d|d.child(
                    css::surface(cell(0.65).child(
                        css::interactive(sub("album", Gesture::Album)
                            .truncate()
                            .text_size(px(13.))
                            .text_color(row_text)
                            .child(t.album.clone()),css::semantic("button",&["metadata-link"]),None),
                    ),"td",&["col-album"]),
                ))
                .child(
                    css::surface(fixed(if is_album{if compact{105.}else{150.}}else{160.})
                        .when(is_album,|d|d.pr(px(if compact{6.}else{12.})))
                        .flex()
                        .flex_col()
                        .items_end()
                        .gap(px(2.))
                        .text_color(row_text)
                        .text_size(px(13.))
                        .child(css::surface(div().child(format!("{:02}:{:02}", seconds / 60, seconds % 60)),"span",&["duration-time"]))
                        .when(!quality.is_empty(), |d| {
                            d.child(css::surface(div().text_size(px(if is_album&&!compact{11.}else{10.})).text_color(if dark{theme.tokens.color("color.neutral.500").opacity(0.8)}else{rgba(0x5058748c).into()}).child(quality),"span",&["duration-quality"]))
                        }),"td",&["col-duration"]),
                ),row_semantic,Some(fh),Some(if selected{selected_bg}else{soft}),accent),
        )
        .into_any_element()
}

pub(super) fn toolbar(
    view: &super::LocalPagesView,
    search: AnyElement,
    dark: bool,
    narrow: bool,
    w: &mut Window,
    cx: &mut Context<super::LocalPagesView>,
) -> AnyElement {
    use super::{
        LibraryDetailSection as Section, LocalPagesAction as A, MaintenanceAction as M,
        maintenance::MaintenanceTool as T,
    };
    use twilight_ui::icons::prime_icon;
    let locale = ActiveLocaleState::current(cx);
    let theme = ActiveThemeState::for_window(w,cx).cloned().unwrap_or_default();
    let p = &theme.palette;
    let line = theme.tokens.color("color.neutral.300");
    let soft = p.subtle_bg;
    let ink = theme.tokens.color("color.neutral.700");
    let surface = if dark { rgb(0x25262b) } else { rgb(0xffffff) };
    let title_size=(w.viewport_size().width.as_f32()*0.028).clamp(28.,36.);
    let pill = |id: &str, icon: &'static str, label: &'static str, action, enabled: bool| {
        let glyph=if id=="sl-play-all"{
            ThemeIcon::new(ThemeIconSlot::LibraryPlay).size(px(14.)).color(ink).into_any_element()
        }else if id=="sl-shuffle-all"{
            ThemeIcon::new(ThemeIconSlot::LibraryShuffle).size(px(14.)).color(ink).into_any_element()
        }else{prime_icon(icon,px(13.),ink)};
        let content = div()
            .flex()
            .items_center()
            .gap(px(7.))
            .child(glyph)
            .when(!label.is_empty(), |d| d.child(label));
        let d = control_raw(id.into(), action, &view.actions)
            .h(px(36.))
            .px(px(if label.is_empty(){8.}else{17.}))
            .flex()
            .items_center()
            .rounded_full()
            .border_1()
            .border_color(line)
            .text_size(px(12.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(ink);
        let d=if label.is_empty(){d.border_0()}else{d};
        if enabled {
            css::interactive_defaults(d.child(content),css::semantic("button",if id=="sl-play-all"{&["btn-play-all"]}else if id=="sl-shuffle-all"{&["btn-shuffle-all"]}else{&[]}),None,Some(soft),p.primary).into_any_element()
        } else {
            css::surface(div().h(px(36.)).px(px(17.)).flex().items_center().rounded_full().border_1().border_color(line).text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(ink).opacity(0.4).child(content),"button",if id=="sl-play-all"{&["btn-play-all"]}else{&["btn-shuffle-all"]}).into_any_element()
        }
    };
    let count = view
        .library_rows
        .as_ref()
        .map_or(view.model.tracks.len(), |r| r.total);
    if view.model.detail_section == Section::ArtistDetail && view.artist_track_section {
        let refresh = view.actions.clone();
        let control = div().id("sl-refresh").role(Role::Button).aria_label(l(locale, "刷新歌曲", "Refresh tracks"))
            .focusable().tab_stop(true).cursor_pointer().size(px(32.))
            .flex().items_center().justify_center().text_color(ink)
            .child(prime_icon("refresh", px(13.), ink))
            .on_click(move |_, _, _| refresh.dispatch(&A::RefreshLibrary));
        return css::surface(div().flex().flex_wrap().items_center().w_full().min_h(px(40.))
            .child(css::surface(div().w_full().min_w_0().flex().flex_wrap().items_center().justify_end().gap(px(12.))
                .child(css::interactive(control, css::semantic("button", &["song-list-refresh"]), None))
                .child(super::album_detail::catalog_filters(view, dark, w, cx)).child(search), "div", &["header-right"])),
            "div", &["song-list-header", "album-detail-toolbar"]).into_any_element();
    }
    let state = w.use_keyed_state("catalog-tools-open", cx, |_, _| false);
    let open = *state.read(cx);
    let m = state.clone();
    let esc = state.clone();
    let trigger = div()
        .on_children_prepainted(|b, _, cx| {
            twilight_ui::audit::record("catalog-tools-trigger".into(), b, cx)
        })
        .id("catalog-tools-trigger")
        .focusable()
        .tab_stop(true)
        .cursor_pointer()
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded_full()
        .bg(if dark{gpui::transparent_black()}else{rgb(0xffffff).into()})
        .border_1()
        .border_color(line)
        .h(px(36.))
        .px(px(12.))
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .on_click(move |_, w, cx| {
            m.update(cx, |b, _| *b = !*b);
            w.refresh();
        })
        .on_key_down(move |e, w, cx| {
            if matches!(e.keystroke.key.as_str(), "enter" | "space" | "escape") {
                esc.update(cx, |b, _| *b = e.keystroke.key != "escape" && !*b);
                w.refresh();
                cx.stop_propagation();
            }
        })
        .child(prime_icon("sitemap", px(13.), ink))
        .child(l(locale, "库管理", "Manage Library"))
        .when(view.model.catalog_removed_count > 0, |d| {
            d.child(
                div()
                    .px(px(5.))
                    .rounded_full()
                    .bg(soft)
                    .text_size(px(10.))
                    .child(view.model.catalog_removed_count.to_string()),
            )
        })
        .child(prime_icon("chevron-down", px(10.), ink));
    let tools = div()
        .relative()
        .flex()
        .flex_col()
        .items_end()
        .child(trigger)
        .when(open, |d| {
            let s = state.clone();
            let mut menu = div()
                .id("catalog-tools-menu")
                .occlude()
                .w(px(184.))
                .p(px(6.))
                .bg(surface)
                .rounded(px(12.))
                .border_1()
                .border_color(line)
                .shadow_md()
                .on_mouse_down_out(move |_, w, cx| {
                    s.update(cx, |b, _| *b = false);
                    w.refresh();
                });
            for (id_key, label, action) in [
                (
                    "歌曲与专辑版本",
                    l(locale, "歌曲与专辑版本", "Versions"),
                    A::SetDetailSection(Section::MusicVersions),
                ),
                (
                    "音乐库整理",
                    l(locale, "音乐库整理", "Library Organizer"),
                    A::Maintenance(M::OpenInbox),
                ),
                (
                    "响度分析与结果",
                    l(locale, "响度分析与结果", "Loudness Analysis"),
                    A::Maintenance(M::OpenLoudness),
                ),
                (
                    "重复检查",
                    l(locale, "重复检查", "Duplicate Check"),
                    A::Maintenance(M::OpenTool(T::Duplicates)),
                ),
                (
                    "已移除",
                    l(locale, "已移除", "Removed"),
                    A::Curation(super::CurationAction::OpenRemovedRecords),
                ),
                (
                    "音乐探索",
                    l(locale, "音乐探索", "Explore"),
                    A::SetDetailSection(Section::MusicExploration),
                ),
                (
                    "个人评分",
                    l(locale, "个人评分", "Ratings"),
                    A::SetDetailSection(Section::PersonalRatings),
                ),
                (
                    "偏好",
                    l(locale, "偏好", "Preferences"),
                    A::SetDetailSection(Section::PersonalPreferences),
                ),
                (
                    "导入音乐",
                    l(locale, "导入音乐", "Import Music"),
                    A::Curation(super::CurationAction::OpenImportDialog),
                ),
                (
                    "曲库设置",
                    l(locale, "曲库设置", "Library Settings"),
                    A::OpenImportSettings,
                ),
            ] {
                let bus = view.actions.clone();
                let s = state.clone();
                menu = menu.child(
                    div()
                        .on_children_prepainted(move |b, _, cx| {
                            twilight_ui::audit::record(format!("catalog-tools-{id_key}"), b, cx)
                        })
                        .id(id_key)
                        .focusable()
                        .tab_stop(true)
                        .cursor_pointer()
                        .px(px(8.))
                        .py(px(5.))
                        .rounded(px(6.))
                        .hover(move |s| s.bg(soft))
                        .text_size(px(13.))
                        .on_click(move |_, w, cx| {
                            s.update(cx, |b, _| *b = false);
                            bus.dispatch(&action);
                            w.refresh();
                        })
                        .child(if id_key == "已移除" {
                            format!("{label} {}", view.model.catalog_removed_count)
                        } else {
                            label.into()
                        }),
                );
            }
            d.child(
                div().absolute().right_0().top(px(38.)).child(
                    deferred(
                        anchored()
                            .anchor(Anchor::TopRight)
                            .snap_to_window_with_margin(px(8.))
                            .child(menu),
                    )
                    .with_priority(5),
                ),
            )
        });
    css::surface(div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .px(px(32.))
        .pt(px(4.))
        .when(w.viewport_size().width.as_f32()<=640.,|d|d.px(px(10.)).pt(px(6.)))
        .gap_x(px(24.)).gap_y(px(16.))
        .text_color(p.fg)
        .child(
            css::surface(div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(
                    css::surface(div().child(css::surface(div()
                        .text_size(px(title_size))
                        .font_weight(FontWeight::EXTRA_BOLD)
                        .line_height(px(title_size*1.1))
                        .child(l(locale, "本地音乐", "Local Music")),"h2",&["song-list-title"])),"div",&["title-line"]),
                )
                .when(!view.model.catalog_notice.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(12.))
                            .text_color(ink.opacity(0.75))
                            .child(view.model.catalog_notice.clone()),
                    )
                })
                .child(
                    css::surface(div()
                        .mt(px(7.))
                        .flex()
                        .gap(px(8.))
                        .child(pill(
                            "sl-play-all",
                            "play",
                            l(locale, "播放全部", "Play All"),
                            A::PlayAllTracks,
                            count > 0,
                        ))
                        .child(pill(
                            "sl-shuffle-all",
                            "shuffle",
                            l(locale, "随机播放", "Shuffle"),
                            A::ShuffleAllTracks,
                            count > 0,
                        )),"div",&["library-play-actions"]),
                ),
                "div",&["title-group"]),
        )
        .child(
            css::surface(div()
                .flex()
                .flex_wrap()
                .gap(px(10.))
                .items_center()
                .justify_end()
                .flex_grow(1.)
                .min_w_0()
                .max_w_full()
                .when(narrow,|d|d.w_full().flex_basis(relative(1.)))
                .when(!view.appearance_preview, |d| d.child(pill("sl-refresh", "refresh", "", A::RefreshLibrary, true)))
                .child(tools)
                .child(super::album_detail::catalog_filters(view, dark, w, cx))
                .child(search),"div",&["header-right"]),
        )
        ,"header",&["song-list-header"]).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{ClickSequence, Gesture, Instant, SelectionLeaseManager};
    #[test]
    fn row_clicks_do_not_turn_playback_into_selection_or_play_the_last_deselected_song() {
        let mut s = SelectionLeaseManager::new(1000, 4, 1);
        let mut g = ClickSequence::default();
        let t = Instant::now();
        let click = |count, control, shift| Gesture::Click {
            count,
            control,
            shift,
        };
        assert!(!g.activate(&mut s, 2, click(1, false, false), true, t));
        assert_eq!(s.selected_count(), 0);
        assert!(g.activate(&mut s, 2, click(2, false, false), true, t));
        assert!(g.activate(&mut s, 2, click(1, false, false), false, t));
        assert!(!g.activate(&mut s, 2, click(1, true, false), false, t));
        assert!(!g.activate(&mut s, 2, click(1, false, false), true, t));
        assert_eq!(s.selected_count(), 0);
        assert!(!g.activate(&mut s, 2, click(2, false, false), true, t));
        assert!(g.activate(&mut s, 2, Gesture::Play, true, t));
        assert_eq!(s.selected_count(), 0);
    }
    #[test]
    fn space_and_shift_preserve_disjoint_query_ranges_across_pages() {
        let mut s = SelectionLeaseManager::new(1000, 4, 1);
        let mut g = ClickSequence::default();
        let t = Instant::now();
        g.activate(&mut s, 1, Gesture::Toggle, false, t);
        g.activate(&mut s, 822, Gesture::Toggle, false, t);
        assert!(!g.activate(
            &mut s,
            828,
            Gesture::Click {
                count: 1,
                control: false,
                shift: true
            },
            false,
            t
        ));
        assert_eq!(s.selected_ranges, [(1, 2), (822, 829)]);
        g.activate(&mut s, 826, Gesture::Toggle, false, t);
        assert_eq!(s.selected_ranges, [(1, 2), (822, 826), (827, 829)]);
        assert!(!g.activate(&mut s, 5000, Gesture::Play, false, t));
    }
}

/// Scrolling and locating never reissue the query or change the selection/queue.
pub(super) use super::catalog_locator::locator;

pub(super) fn closed_drawers(view: &super::LocalPagesView, window:&Window, cx: &App) -> AnyElement {
    use super::{LibraryDetailSection as S, LocalPagesAction as A};
    let locale = ActiveLocaleState::current(cx);
    let theme=ActiveThemeState::for_window(window,cx).cloned().unwrap_or_default();
    let p = &theme.palette;
    let button = |id: &str, text, action| {
        control(id.to_owned(), action, &view.actions)
            .h(px(34.))
            .px(px(11.))
            .flex_shrink_0()
            .border_1()
            .border_color(if id=="sl-manage-tags"{p.primary.opacity(0.4)}else{p.card_border})
            .when(id=="sl-reread-tags",|d|d.border_0())
            .rounded(px(7.))
            .flex()
            .items_center()
            .text_size(px(13.))
            .child(text)
    };
    let card = || {
        div()
            .flex_1()
            .flex_basis(px(320.))
            .min_w_0()
            .min_h(px(58.))
            .px(px(16.))
            .py(px(8.))
            .border_1()
            .border_color(p.card_border)
            .rounded(px(12.))
            .bg(p.card_bg)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
    };
    div()
        .mx(px(32.))
        .when(window.viewport_size().width.as_f32()<=640.,|d|d.mx(px(10.)))
        .flex()
        .flex_wrap()
        .gap(px(12.))
        .text_color(p.fg)
        .child(
            card()
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::BOLD)
                        .child(l(locale, "音乐库标签", "Library Tags")),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .items_center()
                        .child(button(
                            "sl-reread-tags",
                            l(locale, "重新读取标签", "Reread Tags"),
                            A::RefreshLibrary,
                        ))
                        .child(button(
                            "sl-manage-tags",
                            l(locale, "管理标签", "Manage Tags"),
                            A::SetDetailSection(S::MusicTags),
                        )),
                ),
        )
        .child(
            card()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(14.))
                                .line_height(px(18.))
                                .font_weight(FontWeight::BOLD)
                                .child("Focus"),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .text_color(p.fg_muted)
                                .child(l(
                                    locale,
                                    "组合音乐库条件，或打开保存的查询。",
                                    "Combine library filters or open a saved query.",
                                )),
                        ),
                )
                .child(button(
                    "sl-open-focus",
                    l(locale, "展开 Focus", "Open Focus"),
                    A::SetDetailSection(S::MusicFocus),
                )),
        )
        .into_any_element()
}

pub(super) fn selection_bar(view: &super::LocalPagesView, window:&Window, cx: &App) -> AnyElement {
    use super::{CurationAction as C, LocalPagesAction as A, MaintenanceAction as M};
    let locale = ActiveLocaleState::current(cx);
    let theme = ActiveThemeState::for_window(window,cx).cloned().unwrap_or_default();
    let p = &theme.palette;
    let mut controls = div().flex().flex_wrap().items_center().gap(px(8.));
    for (id, text, icon, action) in [
        (
            "sl-bulk-all",
            l(locale, "选中全部查询结果", "Select All Matching"),
            "",
            A::SelectWholeCatalog,
        ),
        (
            "sl-bulk-queue-add",
            l(locale, "添加到播放队列", "Add to Queue"),
            "list",
            A::Curation(C::BulkQueueAdd),
        ),
        (
            "sl-bulk-loudness",
            l(locale, "响度分析", "Analyze Loudness"),
            "chart-bar",
            A::Maintenance(M::AnalyzeSelected),
        ),
        (
            "sl-bulk-favorite",
            l(locale, "切换应用收藏", "Toggle Favorite"),
            "heart",
            A::Curation(C::BulkFavorite),
        ),
        (
            "sl-bulk-tags",
            l(locale, "编辑标签", "Edit Tags"),
            "tag",
            A::Maintenance(M::EditSelectedTags),
        ),
        (
            "sl-bulk-remove",
            l(locale, "从音乐库移除", "Remove from Library"),
            "minus-circle",
            A::Curation(C::BulkRemoveFromLibrary),
        ),
        (
            "sl-bulk-trash",
            l(locale, "移到回收站", "Move to Trash"),
            "trash",
            A::Curation(C::BulkMoveToTrash),
        ),
        (
            "sl-bulk-clear",
            l(locale, "取消", "Cancel"),
            "times",
            A::Curation(C::BulkClearSelection),
        ),
    ] {
        let color = if id == "sl-bulk-trash" {
            p.danger
        } else {
            p.fg
        };
        controls = controls.child(
            css::interactive(control_raw(id.into(), action, &view.actions)
                .role(Role::Button)
                .aria_label(text)
                .h(px(28.))
                .px(px(9.))
                .flex()
                .items_center()
                .gap(px(5.))
                .rounded(px(7.))
                .border_1()
                .border_color(p.card_border)
                .bg(p.card_bg)
                .text_size(px(12.))
                .text_color(color)
                .when(!icon.is_empty(), |d| {
                    d.child(twilight_ui::icons::prime_icon(icon, px(12.), color))
                })
                .child(text),css::semantic("button",if id=="sl-bulk-trash" {&["selection-btn","danger"]}else if id=="sl-bulk-clear" {&["selection-btn","ghost"]}else{&["selection-btn"]}),None),
        );
    }
    let bar=css::surface(div()
        .on_children_prepainted(|b, _, cx| {
            twilight_ui::audit::record("sl-bulk-toolbar".into(), b, cx)
        })
        .id("sl-bulk-toolbar")
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .mx(px(12.)).mb(px(10.))
        .px(px(14.))
        .py(px(10.))
        .rounded(px(10.))
        .border_1()
        .border_color(p.primary_line)
        .bg(p.primary_soft)
        .child(
            css::surface(div()
                .font_weight(FontWeight::BOLD)
                .text_size(px(13.))
                .child(if locale.is_en() {
                    format!("{} selected", view.selection.selected_count())
                } else {
                    format!("已选择 {} 首", view.selection.selected_count())
                }),"span",&["selection-count"]),
        )
        .child(css::surface(controls,"div",&["selection-actions"])),"div",&["selection-toolbar"]);
    let album=view.model.detail_section==super::LibraryDetailSection::AlbumDetail;
    let native_blur=twilight_ui::native_style_scope::current(window,cx)
        .is_none_or(|context|context.compute(css::semantic("div",&["selection-toolbar"])).patch.backdrop_filter.is_none());
    if native_blur && twilight_ui::ActiveThemeState::for_window(window, cx)
        .is_some_and(twilight_ui::ActiveThemeState::floating_controls_glass) {
        bar.background_underlay(
            twilight_ui::LiquidGlassBox::reading_panel("library-selection-lens", px(10.))
                .size_full().box_shadows(Vec::new()).into_any_element()
        ).into_any_element()
    } else if album&&native_blur {
        bar.background_underlay(div().relative().size_full().child(
            twilight_ui::BackdropBlur::new("album-selection-backdrop",px(12.)).rounded_filter(px(10.),1.4)
        ).into_any_element()).into_any_element()
    }else{bar.into_any_element()}
}
