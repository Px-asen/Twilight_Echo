//! Transient playback controls owned by the desktop session, not the main window.
use super::{DesktopSession, Transport, TrayEvent, TrayMenuState, TrayPlayMode};
use gpui::{
    AnyElement, App, Bounds, Context, Div, FocusHandle, Hsla, Pixels, Render, Window,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, div, point, prelude::*,
    px, size,
};
use twilight_theme::{ThemeIconFamily, ThemeIconSlot as Slot};
use twilight_ui::{ActiveThemeState, BohrPalette, BohrSlider, ThemeIcon, icons::contribution_icon};

const WIDTH: f32 = 196.;
const HEIGHT: f32 = 364.;
const SHADOW: f32 = 8.;

#[cfg(test)]
mod tests;

fn panel_bounds(work: Bounds<Pixels>) -> Bounds<Pixels> {
    let width = px(WIDTH + 2. * SHADOW).min(work.size.width);
    let height = px(HEIGHT + 2. * SHADOW).min(work.size.height);
    Bounds::new(
        point(work.right() - width, work.bottom() - height),
        size(width, height),
    )
}

#[derive(Debug, PartialEq)]
enum Command {
    Menu(TrayEvent),
    Volume(f64),
}

pub(super) struct Panel {
    dispatch: Box<dyn Fn(Command, &mut App)>,
    focus: FocusHandle,
    menu: TrayMenuState,
    modes: bool,
    volume: f64,
    dragging: bool,
}

fn window_options(display: &dyn gpui::PlatformDisplay) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(panel_bounds(
            display.visible_bounds(),
        ))),
        display_id: Some(display.id()),
        kind: WindowKind::PopUp,
        window_background: WindowBackgroundAppearance::Transparent,
        titlebar: None,
        focus: true,
        show: true,
        is_movable: false,
        is_resizable: false,
        ..Default::default()
    }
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
        let opts = window_options(display.as_ref());
        let owner = cx.weak_entity();
        let menu = self.playback_poll.tray.clone();
        let volume = self
            .context
            .runtime
            .as_ref()
            .and_then(|rt| rt.app().playback().try_shared_snapshot())
            .map_or(0., |state| state.volume);
        match cx.open_window_sync(opts, move |window, cx| {
            cx.new(|cx| {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                cx.observe_window_activation(window, |_, w, _| {
                    if !w.is_window_active() {
                        w.remove_window()
                    }
                })
                .detach();
                let dispatch = Box::new(move |cmd, cx: &mut App| {
                    let _ = owner.update(cx, |session, cx| match cmd {
                        Command::Volume(v) => session.transport(cx, Transport::Volume(v)),
                        Command::Menu(event) => {
                            if let Some(runtime) = session.context.runtime.clone() {
                                session.handle_tray_event(event, &runtime, cx);
                            }
                        }
                    });
                });
                Panel {
                    dispatch,
                    focus,
                    menu,
                    modes: false,
                    volume,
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
    pub(super) fn sync(&mut self, menu: &TrayMenuState, volume: f64, cx: &mut Context<Self>) {
        if self.menu != *menu || (!self.dragging && volume != self.volume) {
            if !self.dragging {
                self.volume = volume;
            }
            self.menu.clone_from(menu);
            cx.notify()
        }
    }

    fn send(&mut self, event: TrayEvent, w: &mut Window, cx: &mut Context<Self>) {
        match event {
            TrayEvent::SetPlayMode(_) => {
                self.modes = false;
                cx.notify();
            }
            TrayEvent::OpenMiniPlayer
            | TrayEvent::OpenSettings
            | TrayEvent::RestoreMainWindow
            | TrayEvent::ToggleAfterglow
            | TrayEvent::Quit => w.remove_window(),
            _ => {}
        }
        (self.dispatch)(Command::Menu(event), cx);
    }

    fn volume_row(&self, ink: Hsla, p: &BohrPalette, cx: &Context<Self>) -> Div {
        let panel = cx.weak_entity();
        let speaker = if self.volume == 0. {
            Slot::PlaybackMuted
        } else {
            Slot::PlaybackVolume
        };
        line()
            .px(px(10.))
            .h(px(32.))
            .child(icon(speaker, 18., ink))
            .child(
                div().flex_1().mx(px(5.)).child(
                    BohrSlider::new("tray-volume", self.volume, 0., 1.)
                        .step(0.01)
                        .colors(ink, ink.opacity(0.19), p.card_bg)
                        .on_change(move |v, done, _, cx| {
                            let _ = panel.update(cx, |panel, cx| {
                                panel.dragging = !done;
                                panel.volume = v;
                                (panel.dispatch)(Command::Volume(v), cx);
                                cx.notify();
                            });
                        }),
                ),
            )
            .child(
                div()
                    .w(px(35.))
                    .text_right()
                    .text_size(px(12.))
                    .child(format!("{:.0}%", self.volume * 100.)),
            )
    }
}

fn mode_icon(mode: TrayPlayMode) -> Slot {
    match mode {
        TrayPlayMode::Sequential => Slot::PlaybackSequential,
        TrayPlayMode::ListLoop => Slot::PlaybackListLoop,
        TrayPlayMode::Repeat => Slot::PlaybackRepeat,
        TrayPlayMode::Shuffle => Slot::PlaybackShuffle,
        TrayPlayMode::Heart => Slot::PlaybackHeart,
    }
}

fn icon(slot: Slot, size: f32, ink: Hsla) -> AnyElement {
    ThemeIcon::new(slot)
        .family(ThemeIconFamily::Outline)
        .size(px(size))
        .color(ink)
        .into_any_element()
}

fn line() -> Div {
    div().flex().items_center().gap(px(10.))
}

struct Hint(String);
impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(WIDTH - 20.))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(4.))
            .bg(gpui::rgba(0x303542f5))
            .text_color(gpui::white())
            .text_size(px(12.))
            .child(self.0.clone())
    }
}

impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = ActiveThemeState::for_window(w, cx)
            .map(|t| t.palette.clone())
            .unwrap_or_else(|| ActiveThemeState::default().palette);
        let ink = p.fg.opacity(if p.is_dark { 0.89 } else { 0.64 });
        let hover = p.fg.opacity(0.065);
        let s = &self.menu;
        let l = s.locale;
        let glyph = |name: &'static str| contribution_icon(name, px(18.), ink);
        let divider = || div().mx(px(8.)).h(px(1.)).bg(ink.opacity(0.095));
        let item =
            |key: &'static str, label: &'static str, enabled: bool, action: Option<TrayEvent>| {
                line()
                    .id(key)
                    .aria_label(label)
                    .role(gpui::Role::Button)
                    .rounded(px(5.))
                    .when(!enabled, |d| d.opacity(0.4))
                    .when(enabled, |d| {
                        d.cursor_pointer()
                            .hover(move |d| d.bg(hover))
                            .on_click(cx.listener(move |panel, _, w, cx| {
                                if let Some(event) = &action {
                                    panel.send(event.clone(), w, cx);
                                } else {
                                    panel.modes = !panel.modes;
                                    cx.notify();
                                }
                            }))
                    })
            };
        let row = |key, label, icon: AnyElement, enabled, action| {
            item(key, label, enabled, action)
                .px(px(10.))
                .h(px(32.))
                .child(icon)
                .child(div().flex_1().min_w_0().truncate().child(label))
        };
        let button = |key, label: &'static str, icon, enabled, action| {
            item(key, label, enabled, Some(action))
                .size(px(36.))
                .justify_center()
                .tooltip(move |_, cx| cx.new(|_| Hint(label.into())).into())
                .child(icon)
        };
        let track = s.has_track();
        let title = s
            .track_title
            .as_deref()
            .filter(|title| !title.is_empty())
            .unwrap_or(l.l("暂无播放", "Nothing Playing"));
        let full = s.tooltip();
        let (play, play_icon) = if s.is_playing {
            (l.l("暂停", "Pause"), Slot::PlaybackPause)
        } else {
            (l.l("播放", "Play"), Slot::PlaybackPlay)
        };
        let (like, heart) = if s.favorite_liked {
            (
                l.l("取消喜欢", "Remove Favorite"),
                icon(Slot::PlaybackFavoriteActive, 23., p.danger),
            )
        } else {
            (
                l.l("喜欢", "Favorite"),
                icon(Slot::PlaybackFavorite, 23., ink),
            )
        };
        let header = item(
            "track",
            l.l("显示主窗口", "Show Window"),
            true,
            Some(TrayEvent::RestoreMainWindow),
        )
        .px(px(10.))
        .h(px(34.))
        .tooltip(move |_, cx| cx.new(|_| Hint(full.clone())).into())
        .child(icon(Slot::NavigationSongs, 18., ink))
        .child(div().flex_1().min_w_0().truncate().child(title.to_owned()));
        let controls = div()
            .flex()
            .items_center()
            .justify_between()
            .px(px(3.))
            .h(px(44.))
            .child(button(
                "prev",
                l.l("上一首", "Previous"),
                icon(Slot::PlaybackPrevious, 25., ink),
                track,
                TrayEvent::Previous,
            ))
            .child(button(
                "play",
                play,
                icon(play_icon, 24., ink),
                track,
                TrayEvent::TogglePlay,
            ))
            .child(button(
                "next",
                l.l("下一首", "Next"),
                icon(Slot::PlaybackNext, 25., ink),
                track,
                TrayEvent::Next,
            ))
            .child(button(
                "like",
                like,
                heart,
                track && s.favorite_available && !s.favorite_loading,
                TrayEvent::ToggleFavorite,
            ));

        let body = div().flex().flex_col().flex_1().justify_between();
        let body = if self.modes {
            body.child(row(
                "back",
                l.l("播放模式", "Play Mode"),
                glyph("ph ph-caret-left"),
                true,
                None,
            ))
            .child(divider().my(px(4.)))
            .children(TrayPlayMode::ALL.map(|(mode, key, _)| {
                let active = mode == s.play_mode;
                row(
                    key,
                    mode.localized_label(l),
                    icon(mode_icon(mode), 18., ink),
                    s.can_set_mode(mode),
                    Some(TrayEvent::SetPlayMode(mode)),
                )
                .flex_1()
                .when(active, |d| d.child(glyph("ph ph-check")))
            }))
        } else {
            let lyrics = if s.desktop_lyrics_enabled {
                l.l("关闭桌面歌词", "Hide Lyrics")
            } else {
                l.l("打开桌面歌词", "Desktop Lyrics")
            };
            let (lock, lock_icon) = if s.desktop_lyrics_locked {
                (l.l("解锁桌面歌词", "Unlock Lyrics"), "ph ph-lock-simple")
            } else {
                (l.l("锁定桌面歌词", "Lock Lyrics"), "ph ph-lock-simple-open")
            };
            let glow = if s.afterglow_active {
                l.l("恢复界面", "Restore Window")
            } else {
                l.l("进入余晖模式", "Afterglow Mode")
            };
            body.child(
                div()
                    .child(
                        row(
                            "mode",
                            s.play_mode.localized_label(l),
                            icon(mode_icon(s.play_mode), 18., ink),
                            true,
                            None,
                        )
                        .child(glyph("ph ph-caret-right")),
                    )
                    .child(self.volume_row(ink, &p, cx)),
            )
            .child(divider())
            .child(
                div()
                    .child(row(
                        "mini",
                        l.l("迷你播放器", "Mini Player"),
                        icon(Slot::PlaybackMiniPlayer, 18., ink),
                        !s.afterglow_active,
                        Some(TrayEvent::OpenMiniPlayer),
                    ))
                    .child(row(
                        "afterglow",
                        glow,
                        glyph("ph ph-moon-stars"),
                        s.afterglow_active || track,
                        Some(TrayEvent::ToggleAfterglow),
                    )),
            )
            .child(divider())
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        row(
                            "lyrics",
                            lyrics,
                            glyph("ph ph-subtitles"),
                            !s.afterglow_active,
                            Some(TrayEvent::ToggleDesktopLyrics),
                        )
                        .min_w_0()
                        .flex_1(),
                    )
                    .when(s.desktop_lyrics_enabled && !s.afterglow_active, |d| {
                        d.child(
                            button(
                                "lock",
                                lock,
                                glyph(lock_icon),
                                true,
                                TrayEvent::ToggleDesktopLyricsLock,
                            )
                            .size(px(32.)),
                        )
                    }),
            )
            .child(divider())
            .child(row(
                "settings",
                l.l("设置", "Settings"),
                icon(Slot::NavigationSettings, 18., ink),
                true,
                Some(TrayEvent::OpenSettings),
            ))
            .child(divider())
            .child(row(
                "quit",
                l.l("退出", "Quit"),
                glyph("ph ph-power"),
                true,
                Some(TrayEvent::Quit),
            ))
        };
        div()
            .size_full()
            .p(px(SHADOW))
            .track_focus(&self.focus)
            .on_mouse_down(gpui::MouseButton::Left, |ev, w, _| {
                if ev.position.x < px(SHADOW)
                    || ev.position.y < px(SHADOW)
                    || ev.position.x > w.viewport_size().width - px(SHADOW)
                    || ev.position.y > w.viewport_size().height - px(SHADOW)
                {
                    w.remove_window();
                }
            })
            .on_key_down(cx.listener(|panel, ev: &gpui::KeyDownEvent, w, cx| {
                match ev.keystroke.key.as_str() {
                    "escape" | "left" if panel.modes => {
                        panel.modes = false;
                        cx.notify();
                    }
                    "escape" => w.remove_window(),
                    _ => {}
                }
            }))
            .child(
                div()
                    .size_full()
                    .p(px(5.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(ink.opacity(0.20))
                    .bg(p.card_bg)
                    .shadow_md()
                    .flex()
                    .flex_col()
                    .font_family(p.font_family)
                    .text_size(px(13.5))
                    .line_height(px(20.))
                    .text_color(ink)
                    .child(header)
                    .child(divider())
                    .child(controls)
                    .child(divider())
                    .child(body.mt(px(6.))),
            )
    }
}
