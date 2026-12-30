//! Controls shared by the real application playlist shelf. The collection type belongs to
//! the DB descriptor; importing or aggregating a playlist never changes the ordinary entry point.
use crate::local_pages::playlist_css::{self as css, PlaylistElement};
use crate::{
    dialogs::{DialogKind, DialogsAction, DialogsActions, DialogsHostView, PlaylistDialogMode},
    local_pages::{LocalPagesAction, LocalPagesActions, PlaylistCardItem},
};
use gpui::{
    AnyElement, Context, Div, FocusHandle, FontWeight, KeyDownEvent, Role, SharedString, Window,
    div, prelude::*, px,
};
use twilight_ui::{
    ActiveLocaleState, ActiveThemeState, BohrInput, BohrPalette, icons::prime_icon, l,
};

const COVER_SIDE: f32 = 58.;

fn observed(key: String, child: impl IntoElement) -> Div {
    div()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(key.clone(), bounds, cx)
        })
        .child(child)
}

#[derive(gpui::IntoElement)]
struct ShelfCover {
    reference: Option<String>,
    broker: Option<std::sync::Arc<twilight_core::ArtworkBroker>>,
    aggregate: bool,
    key: String,
}
pub(crate) fn cover(
    p: &PlaylistCardItem,
    broker: Option<&std::sync::Arc<twilight_core::ArtworkBroker>>,
) -> AnyElement {
    ShelfCover {
        reference: p.cover_url.clone(),
        broker: broker.cloned(),
        aggregate: p.is_aggregate,
        key: format!("shelf-art-{}", p.id),
    }
    .into_any_element()
}
impl RenderOnce for ShelfCover {
    fn render(self, w: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let theme = ActiveThemeState::for_window(w, cx)
            .cloned()
            .unwrap_or_default();
        let p = &theme.palette;
        let bg = p.subtle_bg;
        let ink = p.primary;
        let glyph = if self.aggregate { "sitemap" } else { "list" };
        let placeholder_key = self.key.clone();
        let placeholder = move || {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(ink)
                .child(css::icon(glyph, 22., format!("{placeholder_key}-icon")))
                .into_any_element()
        };
        let frame = div()
            .relative()
            .size(px(COVER_SIDE))
            .flex_shrink_0()
            .rounded(px(6.))
            .overflow_hidden()
            .bg(bg);
        let Some(reference) = self.reference else {
            return frame
                .child(placeholder())
                .shelf("div", &["card-cover"], self.key)
                .into_any_element();
        };
        let remote = reference.starts_with("twilight-media://image/native-");
        let mut image = Some(reference.clone());
        let mut frame = frame;
        if remote {
            let Some(broker) = self.broker else {
                return frame
                    .child(placeholder())
                    .shelf("div", &["card-cover"], self.key)
                    .into_any_element();
            };
            let key = SharedString::from(format!("{}-{}", self.key, reference));
            let ready = w.use_keyed_state(key, cx, |_, _| None::<std::sync::Arc<str>>);
            image = ready.read(cx).as_ref().map(ToString::to_string);
            // A large shelf may lay out every row; only the visible part requests network art.
            frame = frame.on_children_prepainted(move |bounds, w, cx| {
                if !bounds
                    .iter()
                    .any(|r| r.intersects(&w.content_mask().bounds))
                {
                    return;
                }
                if let Some(uri) = broker.observe(&reference, twilight_core::ArtworkSize::Grid)
                    && !ready
                        .read(cx)
                        .as_ref()
                        .is_some_and(|old| std::sync::Arc::ptr_eq(old, &uri))
                {
                    ready.update(cx, |slot, cx| {
                        *slot = Some(uri);
                        cx.notify();
                    });
                }
            });
        }
        frame
            .child(if let Some(uri) = image {
                gpui::img(twilight_ui::resolve_image_source(&uri))
                    .size_full()
                    .object_fit(gpui::ObjectFit::Cover)
                    .cached_thumbnail(px(COVER_SIDE))
                    .with_fallback(placeholder.clone())
                    .with_loading(placeholder)
                    .shelf("img", &[], format!("{}-image", self.key))
                    .prepare(|image, _, window, cx| {
                        let radius = twilight_ui::native_style_scope::current(window, cx)
                            .and_then(|parent| {
                                parent
                                    .current_style()
                                    .properties
                                    .get("border-top-left-radius")
                                    .cloned()
                            })
                            .and_then(|value| {
                                twilight_ui::parse_css_length_px(
                                    &value,
                                    window
                                        .text_style()
                                        .font_size
                                        .to_pixels(window.rem_size())
                                        .as_f32(),
                                )
                            })
                            .unwrap_or(6.);
                        image.rounded(px(radius))
                    })
                    .resolve_style(|image, style, _, _| {
                        let fit = style
                            .and_then(|style| style.properties.get("object-fit"))
                            .map(String::as_str)
                            .unwrap_or("cover");
                        image.object_fit(match fit {
                            "contain" => gpui::ObjectFit::Contain,
                            "fill" => gpui::ObjectFit::Fill,
                            "none" => gpui::ObjectFit::None,
                            "scale-down" => gpui::ObjectFit::ScaleDown,
                            _ => gpui::ObjectFit::Cover,
                        })
                    })
                    .into_any_element()
            } else {
                placeholder()
            })
            .shelf("div", &["card-cover"], self.key)
            .into_any_element()
    }
}
struct ShelfTip(&'static str, &'static str);
impl gpui::Render for ShelfTip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = ActiveLocaleState::current(cx);
        let p = &cx.global::<ActiveThemeState>().palette;
        div()
            .px(px(8.))
            .py(px(5.))
            .rounded(px(5.))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.card_border)
            .text_size(px(12.))
            .text_color(p.fg)
            .child(l(locale, self.0, self.1))
    }
}

#[derive(Clone)]
pub(crate) struct CardDrag(pub String,pub String);
impl gpui::Render for CardDrag {
    fn render(&mut self,_:&mut Window,_:&mut Context<Self>)->impl IntoElement{
        div().bg(gpui::rgb(0x26292d)).text_color(gpui::white()).px(px(14.)).py(px(9.)).rounded(px(8.)).child(self.1.clone())
    }
}

#[derive(gpui::IntoElement)]
struct CardActions {
    item: PlaylistCardItem,
    pal: BohrPalette,
    actions: LocalPagesActions,
}

impl RenderOnce for CardActions {
    fn render(self, _: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let locale = ActiveLocaleState::current(cx);
        let p = &self.item;
        let pal = &self.pal;
        let a = &self.actions;
        let button = |kind: &str,
                      glyph: &str,
                      zh: &'static str,
                      en: &'static str,
                      active: bool,
                      action: LocalPagesAction| {
            let id = format!("pl-{kind}-{}", p.id);
            let click = a.clone();
            let icon = if active { pal.primary } else { pal.fg_muted };
            let bg = pal.subtle_bg;
            let focus = pal.primary;
            css::interactive(
                div()
                    .id(SharedString::from(id.clone()))
                    .role(Role::Button)
                    .aria_label(l(locale, zh, en))
                    .tooltip(move |_, cx| cx.new(|_| ShelfTip(zh, en)).into())
                    .tab_index(0)
                    .size(px(28.))
                    .text_color(icon)
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(bg))
                    .focus_visible(move |s| s.border_1().border_color(focus))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        click.dispatch(&action);
                    })
                    .child(css::icon(
                        if glyph == "trash" {
                            "trash"
                        } else {
                            "thumbtack"
                        },
                        13.,
                        format!("{id}-icon"),
                    )),
                css::shelf_node("button", &[]),
                id,
            )
        };
        div()
            .absolute()
            .top(px(12.))
            .right(px(8.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .map(|d| {
                let (zh, en) = if p.pinned {
                    ("取消置顶", "Unpin")
                } else {
                    ("置顶", "Pin")
                };
                d.child(button(
                    "pin",
                    "thumbtack",
                    zh,
                    en,
                    p.pinned,
                    LocalPagesAction::ShelfPin {
                        id: p.id.clone(),
                        pinned: !p.pinned,
                    },
                ))
            })
            .child(button(
                "delete",
                "trash",
                "删除歌单",
                "Delete Playlist",
                false,
                LocalPagesAction::EditPlaylist {
                    id: p.id.clone(),
                    mode: PlaylistDialogMode::Delete,
                },
            ))
            .shelf("div", &["card-actions"], format!("pl-actions-{}", p.id))
    }
}

pub(crate) fn card_actions(
    p: &PlaylistCardItem,
    pal: &BohrPalette,
    a: &LocalPagesActions,
) -> AnyElement {
    CardActions {
        item: p.clone(),
        pal: pal.clone(),
        actions: a.clone(),
    }
    .into_any_element()
}

fn dialog_button(
    id: &'static str,
    title: &'static str,
    primary: bool,
    p: &BohrPalette,
    enabled: bool,
    focus: FocusHandle,
    a: DialogsActions,
) -> Div {
    let press = if primary {
        DialogsAction::ConfirmModal(DialogKind::CreateAggregatePlaylist)
    } else {
        DialogsAction::DismissModal
    };
    let border = if primary { p.primary } else { p.card_border };
    let fg = if primary { p.on_accent } else { p.neutral_900 };
    observed(
        id.into(),
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(title)
            .track_focus(&focus)
            .h(px(34.))
            .px(px(18.))
            .rounded(p.control_radius_md)
            .border_1()
            .border_color(border)
            .text_size(px(13.))
            .text_color(fg)
            .font_weight(FontWeight::SEMIBOLD)
            .flex()
            .items_center()
            .justify_center()
            .when(primary, |d| d.bg(p.primary))
            .when(!enabled, |d| d.opacity(0.6))
            .when(enabled, |d| {
                d.tab_index(0)
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.82))
                    .focus_visible(move |s| s.border_2().border_color(border))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        a.dispatch(&press);
                    })
            })
            .child(title),
    )
}
/// CreateAggregatePlaylistDialog.vue is a top-level, focused modal. It has its own
/// pending/error state and copies neither the queue nor a handwritten smart rule.
pub(crate) fn create_dialog(
    d: &DialogsHostView,
    w: &mut Window,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let handles = w
        .use_keyed_state("shelf-create-aggregate-focus", cx, |w, cx| {
            let h = [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
            h[0].focus(w, cx);
            h
        })
        .read(cx)
        .clone();
    let trap = handles.clone();
    let esc = d.actions.clone();
    let dismiss = d.actions.clone();
    let submit = d.actions.clone();
    let edit = d.actions.clone();
    let pending = d.model.playlist_save_pending;
    let panel = div()
        .id("shelf-create-aggregate")
        .role(Role::Dialog)
        .aria_label(l(locale, "新建歌单", "New Playlist"))
        .tab_group()
        .occlude()
        .w(px(400.))
        .max_w(px((w.viewport_size().width.as_f32() - 48.).max(100.)))
        .p(px(22.))
        .rounded(p.dialog_radius)
        .border_1()
        .border_color(p.card_border)
        .bg(p.card_bg)
        .shadow(p.glass_shadow.clone())
        .text_color(p.neutral_900)
        .flex()
        .flex_col()
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .mb(px(16.))
                .text_size(px(16.))
                .font_weight(FontWeight::BOLD)
                .child(l(locale, "新建歌单", "New Playlist")),
        )
        .child(observed(
            "shelf-aggregate-name".into(),
            BohrInput::new("dlg-text-input", d.model.playlist_name_input.clone()).playlist_name_motion(true)
                .track_focus(handles[0].clone())
                .disabled(pending)
                .placeholder(l(locale, "歌单名称", "Playlist name"))
                .on_change(move |value, _, _| {
                    edit.dispatch(&DialogsAction::SetInputText {
                        dialog: DialogKind::CreateAggregatePlaylist,
                        value,
                    })
                })
                .on_submit(move |_, _, _| {
                    if !pending {
                        submit.dispatch(&DialogsAction::ConfirmModal(
                            DialogKind::CreateAggregatePlaylist,
                        ))
                    }
                }),
        ))
        .when(!d.model.playlist_dialog_error.is_empty(), |c| {
            c.child(
                div()
                    .mt(px(10.))
                    .text_size(px(12.))
                    .text_color(p.danger)
                    .child(d.model.playlist_dialog_error.clone()),
            )
        })
        .child(
            div()
                .mt(px(20.))
                .flex()
                .justify_end()
                .gap(px(10.))
                .child(dialog_button(
                    "dlg-cancel",
                    l(locale, "取消", "Cancel"),
                    false,
                    &p,
                    true,
                    handles[1].clone(),
                    d.actions.clone(),
                ))
                .child(dialog_button(
                    "dlg-confirm",
                    l(locale, "创建", "Create"),
                    true,
                    &p,
                    !pending,
                    handles[2].clone(),
                    d.actions.clone(),
                )),
        )
        .capture_key_down(move |e: &KeyDownEvent, w, cx| {
            if e.keystroke.key == "escape" {
                cx.stop_propagation();
                w.prevent_default();
                esc.dispatch(&DialogsAction::DismissModal);
            } else if e.keystroke.key == "tab" {
                cx.stop_propagation();
                w.prevent_default();
                let active = trap.iter().position(|h| h.is_focused(w)).unwrap_or(0);
                let next = if pending {
                    1
                } else if e.keystroke.modifiers.shift {
                    (active + 2) % 3
                } else {
                    (active + 1) % 3
                };
                trap[next].focus(w, cx);
            }
        });
    div()
        .id("shelf-create-aggregate-overlay")
        .occlude()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .child(twilight_ui::BackdropBlur::new(
            "shelf-aggregate-backdrop",
            px(4.),
        ))
        .child(div().absolute().inset_0().bg(p.neutral_900.opacity(0.44)))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            dismiss.dispatch(&DialogsAction::DismissModal);
        })
        .child(panel)
        .into_any_element()
}

/// PlaylistLibraryPage's ordinary create dialog is distinct from the aggregate
/// editor and from queue-save, rename and copy dialogs.
pub(crate) fn create_library_dialog(
    d: &DialogsHostView,
    w: &mut Window,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let p = ActiveThemeState::for_window(w, cx).cloned().unwrap_or_default().palette;
    let handles = w.use_keyed_state("shelf-create-library-focus", cx, |w, cx| {
        let handles = [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
        handles[0].focus(w, cx);
        handles
    }).read(cx).clone();
    let pending = d.model.playlist_save_pending;
    let edit = d.actions.clone();
    let submit = d.actions.clone();
    let dismiss = d.actions.clone();
    let escape = d.actions.clone();
    let trap = handles.clone();
    let button = |id: &'static str, title: &'static str, primary: bool, focus: FocusHandle| {
        let actions = d.actions.clone();
        let enabled = !primary || !pending;
        let action = if primary { DialogsAction::ConfirmModal(DialogKind::PlaylistAction) }
            else { DialogsAction::DismissModal };
        let mut semantic = css::shelf_node("button", if primary { &["primary"] } else { &[] });
        semantic.state.disabled = !enabled;
        css::computed_interactive_focus(
            div().id(id).role(Role::Button).aria_label(title).track_focus(&focus)
                .tab_stop(enabled).aria_disabled(!enabled)
                .flex().items_center().justify_center().min_h(px(36.)).px(px(12.))
                .rounded(px(7.)).border_1().border_color(p.card_border)
                .bg(if primary { p.primary } else { p.subtle_bg })
                .text_color(if primary { gpui::white() } else { p.neutral_900 })
                .text_size(px(13.)).font_weight(FontWeight::SEMIBOLD)
                .when(enabled, |button| button.cursor_pointer().on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    actions.dispatch(&action);
                }))
                .child(css::label(format!("{id}-label"), title)),
            semantic, id, focus,
        )
    };
    let dialog = div().id("shelf-create-library").role(Role::Dialog)
        .aria_label(l(locale, "新建歌单", "New Playlist"))
        .tab_group().occlude().w(px(400.)).max_w_full().p(px(22.))
        .rounded(px(10.)).border_1().border_color(p.card_border).bg(p.card_bg)
        .text_color(p.neutral_900).shadow(p.glass_shadow.clone())
        .flex().flex_col()
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(div().text_size(px(19.)).mb(px(16.)).font_weight(FontWeight::BOLD)
            .child(css::label("shelf-create-title-label", l(locale, "新建歌单", "New Playlist")))
            .shelf("h2", &[], "shelf-create-title").css_attribute("id", "create-playlist-title"))
        .child(BohrInput::new("dlg-text-input", d.model.playlist_name_input.clone())
            .track_focus(handles[0].clone()).w_full().max_length(80).disabled(pending)
            .css_semantic(css::shelf_node("input", &[]).attribute("maxlength", "80").attribute("aria-label", "歌单名称"))
            .css_full_style().placeholder(l(locale, "歌单名称", "Playlist name"))
            .on_change(move |value, _, _| edit.dispatch(&DialogsAction::SetInputText {
                dialog: DialogKind::PlaylistAction, value,
            }))
            .on_submit(move |_, _, _| if !pending {
                submit.dispatch(&DialogsAction::ConfirmModal(DialogKind::PlaylistAction));
            }))
        .when(!d.model.playlist_dialog_error.is_empty(), |dialog| {
            dialog.child(div().mt(px(12.)).mb(px(12.)).text_size(px(12.)).text_color(p.danger)
                .child(css::label("shelf-create-error-label", d.model.playlist_dialog_error.clone()))
                .shelf("p", &[], "shelf-create-error").css_attribute("role", "alert"))
        })
        .child(div().flex().justify_end().gap(px(8.)).mt(px(20.))
            .child(button("dlg-cancel", l(locale, "取消", "Cancel"), false, handles[1].clone()))
            .child(button("dlg-confirm", l(locale, "创建", "Create"), true, handles[2].clone()))
            .shelf("footer", &[], "shelf-create-footer"))
        .capture_key_down(move |event: &KeyDownEvent, w, cx| {
            if event.keystroke.key == "escape" {
                w.prevent_default(); cx.stop_propagation();
                escape.dispatch(&DialogsAction::DismissModal);
            } else if event.keystroke.key == "tab" {
                w.prevent_default(); cx.stop_propagation();
                let active = trap.iter().position(|h| h.is_focused(w)).unwrap_or(0);
                let next = if pending { 1 } else if event.keystroke.modifiers.shift { (active + 2) % 3 } else { (active + 1) % 3 };
                trap[next].focus(w, cx);
            }
        })
        .shelf("section", &["create-dialog"], "shelf-create-dialog")
        .css_attribute("aria-modal", "true").css_attribute("aria-labelledby", "create-playlist-title");
    let overlay = div().id("shelf-create-library-overlay").absolute().inset_0().occlude().p(px(20.))
        .flex().items_center().justify_center().bg(gpui::rgba(0x00000077))
        .on_click(move |_, _, cx| { cx.stop_propagation(); dismiss.dispatch(&DialogsAction::DismissModal); })
        .child(dialog).shelf("div", &["create-overlay"], "shelf-create-overlay");
    // This modal is hosted above the shell rather than inside its scrollport,
    // but retains its real source component ancestry for scoped author CSS.
    div().absolute().inset_0().child(overlay)
        .shelf("main", &["playlist-library"], "shelf-create-context").paint_self(false)
        .into_any_element()
}
