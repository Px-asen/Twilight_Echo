//! Cover, credits, progress and transport of the Apple Music style page, with its corner
//! buttons and popovers. Measures come from Apple Music for Windows in a 1996x1248 window.
use super::super::stage::LyricReadState;
use super::super::*;
use super::icons;
use gpui::{ClickEvent, Div, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, SharedString, Stateful};
use std::time::Instant;
use twilight_core::NowPlayingLayout;
use twilight_gpu_fx::lyric_spring::LyricSpringParams;
use twilight_ui::{ActiveLocaleState, l};

const PAGE: (f32, f32) = (1996., 1248.);
const COVER: f32 = 623.;
const TRACK: f32 = 302.;
const VOLUME_TRACK: f32 = 128.;
/// Side of the cover while paused, relative to playing.
const PAUSED_COVER: f64 = 0.82;
/// The springs come to rest within a hundredth of a unit, which must not be a visible step.
const UNIT: f64 = 1000.;
const SKIP_SECS: f32 = 0.45;
const COVER_FADE_SECS: f32 = 0.5;
/// Lyrics may arrive just after the track does; the cover waits this long before it takes the
/// middle of the page.
const EMPTY_SECS: f32 = 0.7;

const COVER_SPRING: LyricSpringParams = LyricSpringParams { mass: 1., stiffness: 170., damping: 19., soft: false };
const SLIDE_SPRING: LyricSpringParams = LyricSpringParams { mass: 1., stiffness: 120., damping: 21., soft: false };

#[derive(Debug, Clone, Copy)]
pub(super) struct Layout {
    pub width: f32,
    pub height: f32,
    /// Page scale for the panel, which stays usable in small windows.
    unit: f32,
    centre: f32,
    cover_top: f32,
    pub lyric_left: f32,
    pub lyric_width: f32,
    pub em: f32,
    /// Middle of the cover, on which the current line is centred.
    pub anchor: f32,
}

impl Layout {
    /// `centred` moves the panel from its place beside the lyrics (0) to the middle (1).
    pub fn resolve(width: f32, height: f32, centred: f32) -> Self {
        let page = (width / PAGE.0).min(height / PAGE.1);
        let unit = page.max(0.5);
        let side = (width * 0.2806).max(COVER * 0.5 * unit + 24.);
        let cover_top = height * 0.531 - 442. * unit;
        let em = (46.3 * page).clamp(22., 84.);
        let lyric_left = (width * 0.529).max(side + COVER * 0.5 * unit + 1.2 * em);
        Self {
            width,
            height,
            unit,
            centre: side + (width * 0.5 - side) * centred,
            cover_top,
            lyric_left,
            lyric_width: (width * 0.962 - lyric_left).max(em * 4.),
            em,
            anchor: cover_top + COVER * 0.5 * unit,
        }
    }

    fn below_cover(&self, offset: f32) -> f32 {
        self.cover_top + (COVER + offset) * self.unit
    }

    fn track_left(&self) -> f32 {
        self.centre - TRACK * 0.5 * self.unit
    }

    fn type_size(&self, at_reference: f32) -> f32 {
        (at_reference * self.unit).max(13.)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Popover {
    Volume,
    More,
    Translate,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Drag {
    /// Share of the song under the pointer.
    Song(f64),
    Volume,
}

pub(super) struct Panel {
    lyrics_on: bool,
    alpha: f32,
    slide: LyricSpring,
    cover: LyricSpring,
    empty_for: f32,
    playing: f32,
    skipped: [Option<Instant>; 2],
    art: Option<Option<String>>,
    old_art: Option<(Option<String>, f32)>,
    popover: Option<(Popover, f32)>,
    drag: Option<Drag>,
    track_hover: bool,
    track_grow: f32,
    started: bool,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            lyrics_on: true,
            alpha: 0.,
            slide: LyricSpring::new(0., SLIDE_SPRING),
            cover: LyricSpring::new(UNIT, COVER_SPRING),
            empty_for: 0.,
            playing: 0.,
            skipped: [None; 2],
            art: None,
            old_art: None,
            popover: None,
            drag: None,
            track_hover: false,
            track_grow: 0.,
            started: false,
        }
    }
}

fn approach(value: &mut f32, target: f32, step: f32) -> bool {
    let before = *value;
    *value = if target > before { (before + step).min(target) } else { (before - step).max(target) };
    *value != before
}

fn smooth(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}

impl Panel {
    pub fn tick(&mut self, model: &PlayingMusicViewModel, read: &LyricReadState, has_lyrics: bool, dt: f64, still: bool, now: Instant) -> bool {
        let step = dt as f32;
        let first = !std::mem::replace(&mut self.started, true);
        let waiting = *read == LyricReadState::Loading;
        self.empty_for = if has_lyrics { 0. } else { self.empty_for + step };
        let empty = !has_lyrics && !waiting && (first || self.empty_for > EMPTY_SECS);
        let centred = !self.lyrics_on || empty;
        let slide = if centred { UNIT } else { 0. };
        let cover = if model.is_playing { UNIT } else { PAUSED_COVER * UNIT };
        if first || still {
            self.slide.set_position(slide);
            self.cover.set_position(cover);
            self.playing = f32::from(u8::from(model.is_playing));
            self.alpha = f32::from(u8::from(!centred));
        } else {
            self.slide.set_target_position(slide, 0.);
            self.cover.set_target_position(cover, 0.);
        }
        let mut moving = !has_lyrics && !waiting && !empty;
        for spring in [&mut self.slide, &mut self.cover] {
            if !spring.arrived() {
                spring.update(dt);
                moving = true;
            }
        }
        moving |= approach(&mut self.alpha, f32::from(u8::from(!centred)), step / 0.3);
        moving |= approach(&mut self.playing, f32::from(u8::from(model.is_playing)), step / 0.22);
        let grown = self.track_hover || matches!(self.drag, Some(Drag::Song(_)));
        moving |= approach(&mut self.track_grow, f32::from(u8::from(grown)), step / 0.18);
        if let Some((_, shown)) = &mut self.popover {
            moving |= approach(shown, 1., if still { 1. } else { step / 0.16 });
        }
        for skip in &mut self.skipped {
            if skip.is_some_and(|at| still || (now - at).as_secs_f32() >= SKIP_SECS) {
                *skip = None;
            }
            moving |= skip.is_some();
        }
        if self.art.as_ref() != Some(&model.cover_url) {
            let old = self.art.replace(model.cover_url.clone());
            self.old_art = old.filter(|_| !still).map(|url| (url, 0.));
        }
        if let Some((_, t)) = &mut self.old_art {
            *t += step / COVER_FADE_SECS;
            moving = true;
        }
        if self.old_art.as_ref().is_some_and(|(_, t)| *t >= 1.) {
            self.old_art = None;
        }
        moving
    }

    pub fn centred(&self) -> f32 {
        (self.slide.current_position() / UNIT) as f32
    }
    fn cover_scale(&self) -> f32 {
        (self.cover.current_position() / UNIT) as f32
    }
    pub fn lyrics_alpha(&self) -> f32 {
        smooth(self.alpha)
    }
    pub fn lyrics_shown(&self) -> bool {
        self.lyrics_on
    }
    pub fn open(&mut self, popover: Popover) {
        self.popover = Some((popover, 0.));
    }
    pub fn close(&mut self) -> bool {
        self.drag = None;
        self.popover.take().is_some()
    }
    fn toggle(&mut self, popover: Popover) {
        if self.popover.is_some_and(|(open, _)| open == popover) {
            self.popover = None;
        } else {
            self.open(popover);
        }
    }
    fn skip_progress(&self, forward: bool, now: Instant) -> f32 {
        let t = self.skipped[usize::from(forward)].map_or(0., |at| ((now - at).as_secs_f32() / SKIP_SECS).min(1.));
        1. - (1. - t).powi(3)
    }
}

pub(super) fn drag_strip(layout: &Layout) -> Div {
    div()
        .absolute()
        .left(px(0.))
        .top(px(0.))
        .w(px((layout.width - 150. * layout.unit.max(0.7)).max(0.)))
        .h(px(40.))
        .map(twilight_shell::title_bar::caption_drag_area)
}

fn picture(url: Option<&str>, radius: f32) -> AnyElement {
    let blank = move || {
        gpui::img(stage::default_art(false)).size_full().rounded(px(radius)).object_fit(ObjectFit::Cover)
    };
    match url.filter(|s| !s.is_empty()) {
        Some(url) => gpui::img(twilight_ui::resolve_image_source(url))
            .size_full()
            .rounded(px(radius))
            .object_fit(ObjectFit::Cover)
            .with_fallback(move || blank().into_any_element())
            .into_any_element(),
        None => blank().into_any_element(),
    }
}

fn glyph(bytes: &'static [u8], size: f32, alpha: f32) -> AnyElement {
    twilight_ui::icons::ui_svg_icon(bytes, px(size), Hsla::white().opacity(alpha))
}

/// A button centred on `x`, `y` whose plate only shows under the pointer.
fn key(id: &'static str, label: &'static str, x: f32, y: f32, size: (f32, f32), face: AnyElement) -> Stateful<Div> {
    div()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(id.into(), b, cx))
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label)
        .focusable()
        .tab_stop(true)
        .absolute()
        .left(px(x - size.0 * 0.5))
        .top(px(y - size.1 * 0.5))
        .w(px(size.0))
        .h(px(size.1))
        .rounded(px(size.1 * 0.22))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(Hsla::white().opacity(0.1)))
        .active(|s| s.bg(Hsla::white().opacity(0.05)))
        .focus_visible(|s| s.bg(Hsla::white().opacity(0.14)))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(face)
}

fn sheet(shown: f32) -> Div {
    div()
        .absolute()
        .occlude()
        .bg(rgba(0x2b2b2ef2))
        .border_1()
        .border_color(Hsla::white().opacity(0.1))
        .shadow(vec![gpui::BoxShadow {
            color: Hsla::black().opacity(0.4),
            offset: gpui::point(px(0.), px(10.)),
            blur_radius: px(18.),
            spread_radius: px(0.),
            inset: false,
        }])
        .opacity(smooth(shown))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

struct Choice {
    id: &'static str,
    icon: &'static str,
    label: String,
    checked: bool,
    action: PlayingMusicAction,
}

impl PlayingMusicView {
    pub(super) fn apple_panel(&self, layout: &Layout, song: f64, window: &Window, cx: &Context<Self>) -> Div {
        let (p, m) = (&self.apple.panel, &self.model);
        let locale = ActiveLocaleState::current(cx);
        let u = layout.unit;
        let now = Instant::now();
        let row = layout.below_cover(239.);
        let small = (44. * u).max(30.);
        let has_lyrics = !self.apple.column.is_empty();
        let skip = |forward: bool| {
            cx.listener(move |v: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                v.apple.panel.skipped[usize::from(forward)] = Some(Instant::now());
                v.actions.dispatch(&if forward { PlayingMusicAction::NextTrack } else { PlayingMusicAction::PreviousTrack });
                cx.stop_propagation();
                cx.notify();
            })
        };
        let toggle = |popover: Popover| {
            cx.listener(move |v: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                v.apple.panel.toggle(popover);
                cx.stop_propagation();
                cx.notify();
            })
        };
        let lyrics_tile = key(
            "apple-lyrics-toggle",
            l(locale, "歌词", "Lyrics"),
            layout.centre + 217. * u,
            row,
            ((60. * u).max(38.), small),
            glyph(icons::QUOTE, (27. * u).max(18.), if has_lyrics { 0.95 } else { 0.35 }),
        )
        .when(p.lyrics_on && has_lyrics, |d| d.bg(Hsla::white().opacity(0.16)))
        .on_click(cx.listener(|v, _, _, cx| {
            v.apple.panel.lyrics_on = !v.apple.panel.lyrics_on;
            cx.stop_propagation();
            cx.notify();
        }));
        let fullscreen = window.is_fullscreen();
        let corner = 37. * u.max(0.75);
        let corner_icon = (24. * u).max(17.);
        let column = &self.apple.column;
        let translatable = (column.translated || column.romanized) && p.lyrics_alpha() > 0.;
        div()
            .absolute()
            .inset_0()
            .size_full()
            .child(self.apple_cover(layout))
            .child(self.apple_credits(layout))
            .child(self.apple_progress(layout, song, cx))
            .child(
                key("apple-volume", l(locale, "音量", "Volume"), layout.centre - 214. * u, row, (small, small),
                    glyph(icons::speaker_for(self.stage.volume, self.stage.muted), (28. * u).max(18.), 0.95))
                    .on_click(toggle(Popover::Volume))
                    .on_scroll(cx.listener(|v, e: &gpui::ScrollEvent, _, cx| {
                        let notches = e.delta.pixel_delta(px(40.)).y.as_f32() / 40.;
                        v.set_apple_volume(v.stage.volume + f64::from(notches) * 0.04, cx);
                        cx.stop_propagation();
                    })),
            )
            .child(
                key("apple-more", l(locale, "更多", "More"), layout.centre - 163. * u, row, (small, small), glyph(icons::MORE, (26. * u).max(17.), 0.95))
                    .on_click(toggle(Popover::More)),
            )
            .child(
                key("apple-previous", l(locale, "上一首", "Previous"), layout.centre - 55. * u, row, (small, small),
                    icons::skip(false, (25. * u).max(17.), Hsla::white(), p.skip_progress(false, now)))
                    .on_click(skip(false)),
            )
            .child(
                key("apple-play", if m.is_playing { l(locale, "暂停", "Pause") } else { l(locale, "播放", "Play") },
                    layout.centre, row, (small, small), icons::play_pause((29. * u).max(20.), Hsla::white(), smooth(p.playing)))
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.actions.dispatch(&PlayingMusicAction::TogglePlayPause);
                        cx.stop_propagation();
                    })),
            )
            .child(
                key("apple-next", l(locale, "下一首", "Next"), layout.centre + 55. * u, row, (small, small),
                    icons::skip(true, (25. * u).max(17.), Hsla::white(), p.skip_progress(true, now)))
                    .on_click(skip(true)),
            )
            .child(lyrics_tile)
            .when(self.stage.playlist_origin.is_some(), |d| {
                d.child(
                    key("apple-source-playlist", l(locale, "返回来源歌单", "Go to source playlist"),
                        layout.width - 155. * u.max(0.75), corner, (small, small),
                        origin_icon(corner_icon, Hsla::white().opacity(0.9)))
                        .tooltip(|_, cx| cx.new(|_| PlaylistOriginTip).into())
                        .on_click(cx.listener(|v, _, window, cx| {
                            if window.is_fullscreen() {
                                window.toggle_fullscreen();
                            }
                            v.actions.dispatch(&PlayingMusicAction::OpenSourcePlaylist);
                            cx.stop_propagation();
                        })),
                )
            })
            .child(
                key("apple-fullscreen", if fullscreen { l(locale, "退出全屏", "Exit full screen") } else { l(locale, "全屏", "Full screen") },
                    layout.width - 95. * u.max(0.75), corner, (small, small),
                    glyph(if fullscreen { icons::COLLAPSE } else { icons::EXPAND }, corner_icon, 0.9))
                    .on_click(|_, window, cx| {
                        window.toggle_fullscreen();
                        cx.stop_propagation();
                    }),
            )
            .child(
                key("apple-close", l(locale, "关闭", "Close"), layout.width - 35. * u.max(0.75), corner, (small, small), glyph(icons::CLOSE, corner_icon, 0.9))
                    .on_click(cx.listener(|v, _, window, cx| {
                        // The rest of the app has no use for a full screen it did not ask for.
                        if window.is_fullscreen() {
                            window.toggle_fullscreen();
                        }
                        v.actions.dispatch(&PlayingMusicAction::Close);
                        cx.stop_propagation();
                    })),
            )
            .when(translatable, |d| {
                let on = (m.show_translation && column.translated) || (m.show_romanization && column.romanized);
                d.child(
                    key("apple-translate", l(locale, "翻译与发音", "Translation and pronunciation"),
                        layout.width - 99. * u.max(0.6), layout.height - 45. * u.max(0.75), ((60. * u).max(40.), small),
                        twilight_ui::icons::contribution_icon("ph ph-translate", px((29. * u).max(19.)), Hsla::white().opacity(0.9)))
                        .bg(Hsla::white().opacity(if on { 0.16 } else { 0.06 }))
                        .on_click(toggle(Popover::Translate)),
                )
            })
            .children(self.apple_popover(layout, cx))
            .children(self.apple_drag(layout, cx))
    }

    fn apple_cover(&self, layout: &Layout) -> Div {
        let p = &self.apple.panel;
        let side = COVER * layout.unit * p.cover_scale();
        let radius = 14. * layout.unit;
        let old = p.old_art.as_ref();
        let mut art = div().relative().size_full().rounded(px(radius)).shadow(vec![gpui::BoxShadow {
            color: Hsla::black().opacity(0.34),
            offset: gpui::point(px(0.), px(14. * layout.unit)),
            blur_radius: px(26. * layout.unit),
            spread_radius: px(-4. * layout.unit),
            inset: false,
        }]);
        if let Some((url, _)) = old {
            art = art.child(div().absolute().inset_0().child(picture(url.as_deref(), radius)));
        }
        art = art.child(
            div().absolute().inset_0().opacity(old.map_or(1., |(_, t)| smooth(t.min(1.)))).child(picture(self.model.cover_url.as_deref(), radius)),
        );
        div()
            .absolute()
            .left(px(layout.centre - side * 0.5))
            .top(px(layout.anchor - side * 0.5))
            .size(px(side))
            .child(twilight_ui::playback_surface_motion::cover(art, true, self.model.cover_url.clone(), radius))
    }

    fn apple_credits(&self, layout: &Layout) -> Div {
        let m = &self.model;
        let size = layout.type_size(25.);
        let width = COVER * layout.unit;
        let line = |text: SharedString, offset: f32, alpha: f32| {
            div()
                .absolute()
                .left(px(layout.centre - width * 0.5))
                .top(px(layout.below_cover(offset) - size * 0.7))
                .w(px(width))
                .text_size(px(size))
                .line_height(px(size * 1.4))
                .text_center()
                .text_color(Hsla::white().opacity(alpha))
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(text)
        };
        let artists = m.track_artist.split(" / ").map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
        let credit = [artists, m.track_album.trim().to_owned()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" — ");
        div().absolute().inset_0().child(line(m.track_title.clone().into(), 65., 0.96)).child(line(credit.into(), 106., 0.62))
    }

    fn apple_progress(&self, layout: &Layout, song: f64, cx: &Context<Self>) -> Div {
        let (p, u) = (&self.apple.panel, layout.unit);
        let duration = self.model.duration_sec.max(0.);
        let ratio = match p.drag {
            Some(Drag::Song(r)) => r,
            _ if duration > 0. => (song / duration).clamp(0., 1.),
            _ => 0.,
        };
        let at = ratio * duration;
        let (y, left, width) = (layout.below_cover(184.), layout.track_left(), TRACK * u);
        let grow = smooth(p.track_grow);
        let thick = (10. * u).max(6.) + 4. * u * grow;
        let size = (19. * u).max(12.);
        let label = |text: String, x: f32| {
            let w = 90. * u.max(0.7);
            div()
                .absolute()
                .left(px(x - w * 0.5))
                .top(px(y - size * 0.7))
                .w(px(w))
                .text_center()
                .text_size(px(size))
                .line_height(px(size * 1.4))
                .font_features(stage::metadata_font_features(true))
                .text_color(Hsla::white().opacity(0.62 + 0.3 * grow))
                .child(text)
        };
        let out = (205. * u).max(151. * u + 30.);
        div()
            .absolute()
            .inset_0()
            .child(label(format_time_sec(at), layout.centre - out))
            .child(label(format!("-{}", format_time_sec(duration.floor() - at.floor())), layout.centre + out))
            .child(
                div()
                    .id("apple-progress")
                    .role(gpui::Role::Slider)
                    .aria_label("progress")
                    .absolute()
                    .left(px(left))
                    .top(px(y - 13.))
                    .w(px(width))
                    .h(px(26.))
                    .cursor_pointer()
                    .on_hover(cx.listener(|v, over: &bool, _, cx| {
                        v.apple.panel.track_hover = *over;
                        cx.notify();
                    }))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                        if v.model.duration_sec > 0. {
                            v.apple.panel.drag = Some(Drag::Song(f64::from(((e.position.x.as_f32() - left) / width).clamp(0., 1.))));
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .child(
                        div()
                            .absolute()
                            .left(px(0.))
                            .top(px(13. - thick * 0.5))
                            .w_full()
                            .h(px(thick))
                            .rounded_full()
                            .overflow_hidden()
                            .bg(Hsla::white().opacity(0.24))
                            .child(twilight_ui::controls::rounded_progress_fill(
                                ratio as f32, Hsla::white().opacity(0.8 + 0.2 * grow),
                            )),
                    ),
            )
    }

    fn set_apple_volume(&mut self, volume: f64, cx: &mut Context<Self>) {
        let volume = volume.clamp(0., 1.);
        self.stage.volume = volume;
        self.stage.muted = false;
        self.actions.dispatch(&PlayingMusicAction::SetVolume(volume));
        cx.notify();
    }

    /// Left edge and length of the slider inside the volume popover, in window coordinates.
    fn volume_track(layout: &Layout) -> (f32, f32) {
        let u = layout.unit.max(0.75);
        (layout.centre - 214. * layout.unit + 24. * u - 12., VOLUME_TRACK * u)
    }

    fn apple_popover(&self, layout: &Layout, cx: &Context<Self>) -> Option<Div> {
        let (open, shown) = self.apple.panel.popover?;
        let (m, u) = (&self.model, layout.unit);
        let locale = ActiveLocaleState::current(cx);
        let row = layout.below_cover(239.);
        let rise = 6. * (1. - smooth(shown));
        let lift = layout.height - (row - 30. * u.max(0.75)) - rise;
        let body = match open {
            Popover::Volume => {
                let s = u.max(0.75);
                let (left, width) = Self::volume_track(layout);
                let level = if self.stage.muted { 0. } else { self.stage.volume.clamp(0., 1.) as f32 };
                sheet(shown)
                    .left(px(left - 46. * s))
                    .bottom(px(lift))
                    .w(px(width + 64. * s))
                    .h(px(46. * s))
                    .rounded(px(12. * s))
                    .child(
                        key("apple-mute", l(locale, "静音", "Mute"), 24. * s, 22. * s, (32. * s, 32. * s),
                            glyph(icons::speaker_for(self.stage.volume, self.stage.muted), 20. * s, 0.9))
                            .on_click(cx.listener(|v, _, _, cx| {
                                v.stage.muted = !v.stage.muted;
                                v.actions.dispatch(&PlayingMusicAction::ToggleMute);
                                cx.stop_propagation();
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("apple-volume-track")
                            .role(gpui::Role::Slider)
                            .aria_label(l(locale, "音量", "Volume"))
                            .absolute()
                            .left(px(45. * s))
                            .top(px(9. * s))
                            .w(px(width))
                            .h(px(26. * s))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                                v.apple.panel.drag = Some(Drag::Volume);
                                v.set_apple_volume(f64::from((e.position.x.as_f32() - left) / width), cx);
                                cx.stop_propagation();
                            }))
                            .child(
                                div().absolute().left(px(0.)).top(px(9. * s)).w_full().h(px(8. * s)).rounded_full().overflow_hidden()
                                    .bg(Hsla::white().opacity(0.22))
                                    .child(twilight_ui::controls::rounded_progress_fill(level, Hsla::white())),
                            ),
                    )
            }
            Popover::More => {
                let mut choices = vec![Choice {
                    id: "apple-favorite",
                    icon: if m.is_favorite { "ph-fill ph-heart" } else { "ph ph-heart" },
                    label: if m.is_favorite { l(locale, "取消喜欢", "Undo Favorite") } else { l(locale, "喜欢", "Favorite") }.into(),
                    checked: false,
                    action: PlayingMusicAction::ToggleFavorite,
                }];
                let ids = ["apple-artist-0", "apple-artist-1", "apple-artist-2", "apple-artist-3"];
                for (id, name) in ids.into_iter().zip(m.track_artist.split(" / ").map(str::trim).filter(|s| !s.is_empty())) {
                    choices.push(Choice {
                        id,
                        icon: "ph ph-user",
                        label: format!("{}{name}", l(locale, "前往歌手：", "Go to Artist: ")),
                        checked: false,
                        action: PlayingMusicAction::OpenArtist(name.to_owned()),
                    });
                }
                if !m.track_album.trim().is_empty() {
                    choices.push(Choice {
                        id: "apple-album",
                        icon: "ph ph-vinyl-record",
                        label: l(locale, "前往专辑", "Go to Album").into(),
                        checked: false,
                        action: PlayingMusicAction::OpenAlbum,
                    });
                }
                choices.push(Choice {
                    id: "apple-classic",
                    icon: "ph ph-layout",
                    label: l(locale, "切换到经典播放页", "Switch to Classic Page").into(),
                    checked: false,
                    action: PlayingMusicAction::SetLayout(NowPlayingLayout::Classic),
                });
                self.apple_menu(choices, shown, cx).left(px((layout.centre - 185. * u).max(12.))).bottom(px(lift))
            }
            Popover::Translate => {
                let column = &self.apple.column;
                let mut choices = vec![];
                if column.translated {
                    choices.push(Choice {
                        id: "apple-show-translation",
                        icon: "ph ph-translate",
                        label: l(locale, "显示翻译", "Show Translation").into(),
                        checked: m.show_translation,
                        action: PlayingMusicAction::ToggleTranslation,
                    });
                }
                if column.romanized {
                    choices.push(Choice {
                        id: "apple-show-romanization",
                        icon: "ph ph-text-aa",
                        label: l(locale, "显示发音", "Show Pronunciation").into(),
                        checked: m.show_romanization,
                        action: PlayingMusicAction::ToggleRomanization,
                    });
                }
                self.apple_menu(choices, shown, cx).right(px(69. * u.max(0.6))).bottom(px(78. * u.max(0.75) - rise))
            }
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .size_full()
                .child(div().absolute().inset_0().occlude().on_mouse_down(MouseButton::Left, cx.listener(|v, _, _, cx| {
                    v.apple.panel.close();
                    cx.stop_propagation();
                    cx.notify();
                })))
                .child(body),
        )
    }

    fn apple_menu(&self, choices: Vec<Choice>, shown: f32, cx: &Context<Self>) -> Div {
        sheet(shown).w(px(250.)).p(px(6.)).rounded(px(12.)).flex().flex_col().children(choices.into_iter().map(|c| {
            let Choice { id, icon, label, checked, action } = c;
            div()
                .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(id.into(), b, cx))
                .id(id)
                .role(gpui::Role::Button)
                .aria_label(label.clone())
                .focusable()
                .tab_stop(true)
                .w_full()
                .h(px(36.))
                .px(px(10.))
                .rounded(px(7.))
                .flex()
                .items_center()
                .gap(px(10.))
                .cursor_pointer()
                .text_size(px(14.))
                .hover(|s| s.bg(Hsla::white().opacity(0.12)))
                .focus_visible(|s| s.bg(Hsla::white().opacity(0.12)))
                .on_click(cx.listener(move |v, _, _, cx| {
                    // Translation and pronunciation are often switched together.
                    let stays = matches!(action, PlayingMusicAction::ToggleTranslation | PlayingMusicAction::ToggleRomanization);
                    if !stays {
                        v.apple.panel.close();
                    }
                    v.actions.dispatch(&action);
                    cx.stop_propagation();
                    cx.notify();
                }))
                .child(twilight_ui::icons::contribution_icon(icon, px(17.), Hsla::white().opacity(0.85)))
                .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(label))
                .when(checked, |d| d.child(twilight_ui::icons::contribution_icon("ph ph-check", px(15.), Hsla::white())))
        }))
    }

    /// Follows the pointer anywhere in the window until the button is let go.
    fn apple_drag(&self, layout: &Layout, cx: &Context<Self>) -> Option<Div> {
        let drag = self.apple.panel.drag?;
        let (left, width) = match drag {
            Drag::Song(_) => (layout.track_left(), TRACK * layout.unit),
            Drag::Volume => Self::volume_track(layout),
        };
        let share = move |x: gpui::Pixels| f64::from(((x.as_f32() - left) / width).clamp(0., 1.));
        let release = |v: &mut Self, at: Option<f64>, cx: &mut Context<Self>| {
            if let Some(Drag::Song(last)) = v.apple.panel.drag.take() {
                let position = at.unwrap_or(last) * v.model.duration_sec;
                v.preview_seek(position);
                v.apple.column.release();
                v.actions.dispatch(&PlayingMusicAction::SeekSeconds(position));
            }
            cx.notify();
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .size_full()
                .occlude()
                .cursor_pointer()
                .on_mouse_move(cx.listener(move |v, e: &MouseMoveEvent, _, cx| {
                    if e.pressed_button != Some(MouseButton::Left) {
                        // The button was let go outside the window.
                        return release(v, None, cx);
                    }
                    match drag {
                        Drag::Song(_) => {
                            v.apple.panel.drag = Some(Drag::Song(share(e.position.x)));
                            cx.notify();
                        }
                        Drag::Volume => v.set_apple_volume(share(e.position.x), cx),
                    }
                }))
                .on_mouse_up(MouseButton::Left, cx.listener(move |v, e: &MouseUpEvent, _, cx| {
                    release(v, Some(share(e.position.x)), cx);
                    cx.stop_propagation();
                })),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reference_window_reproduces_apple_musics_measures() {
        let l = Layout::resolve(1996., 1248., 0.);
        let near = |a: f32, b: f32| assert!((a - b).abs() < 2.5, "{a} is not {b}");
        near(l.centre, 560.);
        near(l.cover_top, 221.);
        near(l.anchor, 533.);
        near(l.below_cover(65.), 909.);
        near(l.below_cover(184.), 1028.);
        near(l.track_left(), 409.);
        near(l.lyric_left, 1056.);
        near(l.lyric_left + l.lyric_width, 1920.);
        near(l.em, 46.3);
    }

    #[test]
    fn the_cover_never_runs_into_the_lyrics() {
        for (w, h) in [(900., 1000.), (960., 640.), (1280., 720.), (1597., 998.), (2560., 1440.), (3440., 1440.)] {
            let l = Layout::resolve(w, h, 0.);
            assert!(l.lyric_left >= l.centre + COVER * 0.5 * l.unit + l.em, "{w}x{h}");
            assert!(l.lyric_left + l.lyric_width <= w, "{w}x{h}");
            assert!(l.cover_top >= 0. && l.below_cover(265.) <= h, "{w}x{h}: {l:?}");
        }
    }

    #[test]
    fn a_track_without_lyrics_centres_the_cover_only_after_a_moment() {
        let mut p = Panel::default();
        let m = PlayingMusicViewModel { is_playing: true, ..Default::default() };
        let run = |p: &mut Panel, lyrics: bool, read: LyricReadState, frames: usize| {
            for _ in 0..frames {
                p.tick(&m, &read, lyrics, 0.016, false, Instant::now());
            }
        };
        run(&mut p, true, LyricReadState::Ready, 2);
        run(&mut p, false, LyricReadState::Loading, 120);
        assert_eq!(p.centred(), 0., "still reading");
        p.empty_for = 0.;
        run(&mut p, false, LyricReadState::Ready, 10);
        assert_eq!(p.centred(), 0., "the next track may bring some");
        run(&mut p, false, LyricReadState::Ready, 200);
        assert!((p.centred() - 1.).abs() < 0.01);
    }
}
