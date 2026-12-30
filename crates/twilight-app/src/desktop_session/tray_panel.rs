//! Transient playback controls owned by the desktop session, not the main window.
use super::{DesktopSession, Transport, TrayMenuState};
use gpui::{
    Bounds, Context, FontWeight, Render, WeakEntity, Window, WindowBounds, WindowKind,
    WindowOptions, div, point, prelude::*, px, size,
};
use twilight_theme::ThemeIconSlot;
use twilight_ui::{ActiveThemeState, BohrSlider, CoverImg, ThemeIcon};

pub(super) struct Panel {
    owner: WeakEntity<DesktopSession>,
    menu: TrayMenuState,
    cover: Option<String>,
    revision: Option<u64>,
    volume: f64,
    dragging: bool,
}

impl DesktopSession {
    pub(super) fn open_tray_panel(&mut self, cx: &mut Context<Self>) {
        if let Some(panel) = self.tray_panel
            && panel.update(cx, |_, win, _| win.activate_window()).is_ok()
        {
            return;
        }
        let Some(display) = cx.primary_display() else {
            return self.tray.native_menu();
        };
        let work = display.visible_bounds();
        let bounds = Bounds::new(
            point(work.right() - px(368.), work.bottom() - px(244.)),
            size(px(356.), px(232.)),
        );
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id: Some(display.id()),
            kind: WindowKind::PopUp,
            titlebar: None,
            focus: true,
            show: true,
            is_movable: false,
            is_resizable: false,
            ..Default::default()
        };
        let owner = cx.weak_entity();
        let menu = self.playback_poll.tray.clone();
        match cx.open_window_sync(opts, move |window, cx| {
            cx.new(|cx| {
                cx.observe_window_activation(window, |_, w, _| {
                    if !w.is_window_active() {
                        w.remove_window()
                    }
                })
                .detach();
                Panel {
                    owner,
                    menu,
                    cover: None,
                    revision: None,
                    volume: 0.,
                    dragging: false,
                }
            })
        }) {
            Ok(handle) => self.tray_panel = Some(handle),
            Err(_) => self.tray.native_menu(),
        }
    }
}

impl Panel {
    pub(super) fn sync(
        &mut self,
        menu: &TrayMenuState,
        volume: f64,
        revision: u64,
        cover: impl FnOnce() -> Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.menu != *menu
            || self.revision != Some(revision)
            || (!self.dragging && volume != self.volume)
        {
            if self.revision != Some(revision)
                || self.menu.track_title != menu.track_title
                || self.menu.track_artist != menu.track_artist
            {
                self.cover = cover();
                self.revision = Some(revision);
            }
            if !self.dragging {
                self.volume = volume
            }
            self.menu = menu.clone();
            cx.notify()
        }
    }
}
impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = ActiveThemeState::for_window(w, cx)
            .cloned()
            .unwrap_or_default()
            .palette;
        let state = &self.menu;
        let owner = self.owner.clone();
        let button =
            |key: &'static str, title: &'static str, selected: bool, child: gpui::AnyElement| {
                let hover = p.subtle_bg;
                let weak = self.owner.clone();
                let disabled =
                    key == "like" && (!state.favorite_available || state.favorite_loading);
                div()
                    .id(key)
                    .aria_label(title)
                    .role(gpui::Role::Button)
                    .flex()
                    .items_center()
                    .justify_center()
                    .min_w(px(34.))
                    .h(px(34.))
                    .rounded(px(7.))
                    .px(px(7.))
                    .child(child)
                    .text_color(if selected { p.primary } else { p.fg })
                    .when(disabled, |d| d.opacity(0.4))
                    .when(!disabled, |d| {
                        d.cursor_pointer()
                            .hover(move |d| d.bg(hover))
                            .on_click(move |_, w, cx| {
                                if key == "more" {
                                    w.remove_window()
                                }
                                let _ = weak.update(cx, |s, cx| match key {
                                    "play" => s.transport(cx, Transport::Toggle),
                                    "next" => s.transport(cx, Transport::Next),
                                    "prev" => s.transport(cx, Transport::Previous),
                                    "mode" => s.transport(cx, Transport::CycleMode),
                                    "like" => s.transport(cx, Transport::Favorite),
                                    "lyrics" => {
                                        if let Some(rt) = s.context.runtime.clone() {
                                            s.toggle_desktop_lyrics(&rt, cx)
                                        }
                                    }
                                    "more" => s.tray.native_menu(),
                                    _ => {}
                                });
                            })
                    })
            };
        let row = || {
            div()
                .flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(10.))
        };
        let icon = |slot| {
            ThemeIcon::new(slot)
                .size(px(21.))
                .color(p.fg)
                .into_any_element()
        };
        let label = |title: String| div().child(title).into_any_element();
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_between()
            .p(px(16.))
            .bg(p.card_bg)
            .text_color(p.fg)
            .text_size(px(13.))
            .on_key_down(|ev, win, _| {
                if ev.keystroke.key == "escape" {
                    win.remove_window()
                }
            })
            .child(
                row()
                    .child(CoverImg::new(self.cover.clone(), px(56.), px(8.)).cached_thumbnail())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(
                                        state
                                            .track_title
                                            .clone()
                                            .unwrap_or_else(|| "Twilight Echo".into()),
                                    ),
                            )
                            .child(
                                div()
                                    .mt(px(4.))
                                    .truncate()
                                    .text_color(p.fg_muted)
                                    .child(state.track_artist.clone().unwrap_or_default()),
                            ),
                    )
                    .child(button(
                        "like",
                        "喜欢",
                        state.favorite_liked,
                        div()
                            .text_size(px(22.))
                            .child(if state.favorite_liked { "♥" } else { "♡" })
                            .into_any_element(),
                    )),
            )
            .child(
                row()
                    .justify_center()
                    .gap(px(24.))
                    .child(button(
                        "prev",
                        "上一首",
                        false,
                        icon(ThemeIconSlot::PlaybackPrevious),
                    ))
                    .child(button(
                        "play",
                        if state.is_playing { "暂停" } else { "播放" },
                        true,
                        ThemeIcon::new(if state.is_playing {
                            ThemeIconSlot::PlaybackPause
                        } else {
                            ThemeIconSlot::PlaybackPlay
                        })
                        .size(px(27.))
                        .color(p.primary)
                        .into_any_element(),
                    ))
                    .child(button(
                        "next",
                        "下一首",
                        false,
                        icon(ThemeIconSlot::PlaybackNext),
                    )),
            )
            .child(
                row()
                    .child("音量")
                    .child(div().flex_1().child({
                        let weak = cx.weak_entity();
                        BohrSlider::new("tray-volume", self.volume, 0., 1.)
                            .step(0.01)
                            .colors(p.primary, p.card_border, p.primary)
                            .on_change(move |v, done, _, cx| {
                                let _ = weak.update(cx, |s, cx| {
                                    s.dragging = !done;
                                    s.volume = v;
                                    cx.notify()
                                });
                                let _ =
                                    owner.update(cx, |s, cx| s.transport(cx, Transport::Volume(v)));
                            })
                    }))
                    .child(
                        div()
                            .w(px(40.))
                            .text_right()
                            .child(format!("{:.0}%", self.volume * 100.)),
                    ),
            )
            .child(
                row()
                    .border_t_1()
                    .border_color(p.card_border)
                    .pt(px(6.))
                    .child(button(
                        "mode",
                        "播放模式",
                        false,
                        label(state.play_mode.localized_label(state.locale).into()),
                    ))
                    .child(button(
                        "lyrics",
                        "桌面歌词",
                        state.desktop_lyrics_enabled,
                        label("桌面歌词".into()),
                    ))
                    .child(button("more", "更多", false, label("更多  ···".into()))),
            )
    }
}
