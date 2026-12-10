use super::{
    view::{Palette, UiAction},
    *,
};
use gpui::{prelude::*, *};
use twilight_gpu_fx::rhine::ArchiveTone;

macro_rules! icon {($path:literal)=>{concat!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\">",$path,"</svg>").as_bytes()}}
const WORKSPACE: &[u8] = icon!(
    "<rect x=\"4\" y=\"4\" width=\"6\" height=\"6\"/><rect x=\"14\" y=\"4\" width=\"6\" height=\"6\"/><rect x=\"4\" y=\"14\" width=\"6\" height=\"6\"/><rect x=\"14\" y=\"14\" width=\"6\" height=\"6\"/>"
);
const FOLDER: &[u8] = icon!("<path d=\"M3 7V5h6l2 2h10v13H3Z\"/>");
const SETTINGS: &[u8] = icon!(
    "<path d=\"M4 7h2.5m5 0H20M4 17h8.5m5 0H20\"/><circle cx=\"9\" cy=\"7\" r=\"2.5\"/><circle cx=\"15\" cy=\"17\" r=\"2.5\"/>"
);
const LYRICS: &[u8] = icon!("<path d=\"M8 5h13M8 12h13M8 19h8M3 5h.01M3 12h.01M3 19h.01\"/>");
const PLAY: &[u8] = icon!("<path d=\"m9 5 11 7-11 7Z\" fill=\"currentColor\" stroke=\"none\"/>");
const PAUSE: &[u8] =
    icon!("<path d=\"M7 5h3v14H7zM14 5h3v14h-3z\" fill=\"currentColor\" stroke=\"none\"/>");
const STOP: &[u8] = icon!("<rect x=\"6\" y=\"6\" width=\"12\" height=\"12\" rx=\"1\"/>");
const FADE_OUT: &[u8] = icon!("<path d=\"M3 6h3c6 0 6 12 12 12h3\"/>");
const FADE_BOTH: &[u8] = icon!("<path d=\"M3 6h3c6 0 6 12 12 12h3M3 18h3c6 0 6-12 12-12h3\"/>");
const GAPLESS: &[u8] = icon!("<path d=\"M3 12h18M12 8v8\"/>");

fn audit(id: &'static str) -> AnyElement {
    canvas(
        move |bounds, _, cx| twilight_ui::audit::record(id.into(), vec![bounds], cx),
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .into_any_element()
}
pub(super) fn page_edge(w: f32, portrait: bool) -> f32 {
    if portrait || w <= 700. {
        20.
    } else if w <= 1100. {
        25.
    } else if w >= 1700. {
        48.
    } else {
        33.
    }
}
pub(super) fn view_top(w: f32, portrait: bool) -> f32 {
    if portrait {
        114.
    } else if w <= 700. {
        75.
    } else if w <= 1100. {
        79.
    } else if w >= 1700. {
        121.
    } else {
        95.
    }
}
impl RhineView {
    pub(super) fn overview_toggle(
        &self,
        w: f32,
        portrait: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = Palette::from_tone(self.preferences.theme);
        let label = super::rolling::Style {
            size: 11.,
            line: 14.,
            tracking: 0.66,
            weight: 400.,
            ink: p.ink,
            tabular: false,
        };
        self.button("rhine-overview-toggle", "", UiAction::Overview, cx)
            .aria_label("切换缩略图模式")
            .absolute()
            .left(px(page_edge(w, portrait)))
            .top(px(view_top(w, portrait)))
            .px_0()
            .py(px(8.))
            .min_h(px(34.))
            .rounded_none()
            .border_b_1()
            .border_color(p.line)
            .flex()
            .items_center()
            .gap(px(9.))
            .child(audit("rhine-overview-toggle-outer"))
            .child(twilight_ui::ui_svg_icon(WORKSPACE, px(16.), p.ink))
            .child(label.label("rhine-overview-toggle-label", "缩略图模式", window))
            .child(
                div()
                    // Chromium resolves this control's generic monospace to
                    // NSimSun. Keep its inherited .06em tracking and normal
                    // 11px line box; shape before rounding the complete control.
                    .font_family("NSimSun")
                    .font_weight(FontWeight::NORMAL)
                    .text_size(px(10.))
                    .line_height(px(11.))
                    .text_color(p.muted)
                    .child(
                        crate::home_text::TrackedText::new("rhine-overview-toggle-key", "V")
                            .tracking(px(0.66)),
                    ),
            )
            .when(self.albums.is_empty(), |d| d.invisible())
    }
    fn chrome_button(
        &self,
        id: &str,
        bytes: Option<&'static [u8]>,
        label: Option<(&'static str, f32)>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = Palette::from_tone(self.preferences.theme);
        self.button(id, "", action, cx)
            .p_0()
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .font_family("Twilight Rhine Regular")
            .gap(px(7.))
            .when_some(bytes, |d, bytes| {
                d.child(twilight_ui::ui_svg_icon(bytes, px(17.), p.ink))
            })
            .when_some(label, |d, (label, font)| {
                d.child(
                    div()
                        .text_size(px(font))
                        .line_height(px(if font == 14. {
                            19.
                        } else if font == 12. {
                            16.
                        } else {
                            14.
                        }))
                        .child(label),
                )
            })
    }
    pub(super) fn header(
        &self,
        w: f32,
        _s: f32,
        portrait: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::from_tone(self.preferences.theme);
        let edge = page_edge(w, portrait);
        let hidden = self.scene.overview;
        let small = portrait || w <= 700.;
        let compact = w <= 1100.;
        let font = if compact {
            11.
        } else if w >= 1700. {
            14.
        } else {
            12.
        };
        let nav_gap = if portrait {
            if w <= 359. { 4. } else { 6. }
        } else if w <= 700. {
            10.
        } else if compact {
            15.
        } else if w >= 1700. {
            30.
        } else {
            25.
        };
        let theme_width = if portrait {
            if w <= 359. { 98. } else { 104. }
        } else if compact {
            50.
        } else {
            108.
        };
        let style = |size, line, tracking, weight| super::rolling::Style {
            size,
            line,
            tracking,
            weight,
            ink: p.ink,
            tabular: false,
        };
        let mut nav = div()
            .relative()
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap(px(nav_gap))
            .when(portrait, |d| d.w_full())
            .when(!portrait, |d| d.pt(px(if compact { 3. } else { 7. })))
            .child(audit("rhine-header-nav"));
        nav = nav
            .child(
                self.chrome_button(
                    "rhine-workspace",
                    portrait.then_some(WORKSPACE),
                    (!small).then_some(("工作台", font)),
                    UiAction::Workspace(WorkspacePage::Queue),
                    cx,
                )
                .when(portrait, |d| d.w(px(28.)).h(px(32.)))
                .when(small && !portrait, |d| d.w(px(0.)).h(px(0.)))
                .when(hidden, |d| d.invisible()),
            )
            .child(
                self.chrome_button(
                    "rhine-library",
                    Some(FOLDER),
                    (!small).then_some(("音乐库", font)),
                    UiAction::Settings(super::settings::Action::Open(Some(
                        super::settings::Tab::Library,
                    ))),
                    cx,
                )
                .when(portrait, |d| d.w(px(28.)).h(px(32.)))
                .when(hidden, |d| d.invisible()),
            );
        if portrait || w > 700. {
            nav = nav.child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .p(px(3.))
                    .w(px(theme_width))
                    .h(px(if compact && !portrait { 23. } else { 31. }))
                    .flex_shrink_0()
                    .border_1()
                    .border_color(p.line)
                    .rounded_full()
                    .when(hidden, |d| d.invisible())
                    .child(audit("rhine-header-theme"))
                    .children(
                        [
                            (ArchiveTone::Day, "晨雾", 0xe9c492),
                            (ArchiveTone::Night, "月影", 0x415577),
                        ]
                        .into_iter()
                        .map(|(tone, label, dot)| {
                            self.button(
                                format!("rhine-tone-{tone:?}"),
                                "",
                                UiAction::Theme(tone),
                                cx,
                            )
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .px_0()
                            .py_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(if portrait { 4. } else { 5. }))
                            .rounded_full()
                            .text_size(px(10.))
                            .line_height(px(13.))
                            .font_family("Twilight Rhine Regular")
                            .when(self.preferences.theme == tone, |d| {
                                d.bg(p.ink).text_color(p.page)
                            })
                            .when(self.preferences.theme != tone, |d| d.opacity(0.6))
                            .child(div().size(px(7.)).rounded_full().bg(rgb(dot)))
                            .when(!compact || portrait, |d| d.child(label))
                        }),
                    ),
            );
        }
        nav = nav.child(
            self.chrome_button(
                "rhine-settings",
                Some(SETTINGS),
                None,
                UiAction::Workspace(WorkspacePage::Appearance),
                cx,
            )
            .w(px(if portrait { 28. } else { 17. }))
            .h(px(if portrait { 32. } else { 17. }))
            .flex_shrink_0()
            .when(hidden, |d| d.invisible()),
        );
        let playing = self
            .playback
            .clock
            .as_ref()
            .is_some_and(|c| c.state == PlaybackTransportState::Playing);
        let mut transport = div()
            .relative()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(if small { 1. } else { 6. }))
            .border_l_1()
            .border_color(p.line)
            .pl(px(if small { 7. } else { 12. }))
            .when(!portrait, |d| d.mt(px(-5.)))
            .when(portrait, |d| d.flex_1().min_w_0())
            .child(audit("rhine-header-transport"));
        if let Some(track) = &self.playback.current {
            let slot = if self.preferences.show_song_transition_control {
                if small { 25. } else { 35. }
            } else {
                0.
            };
            let cap = if portrait {
                (w - 320. - slot).clamp(0., 280.)
            } else if w <= 700. {
                (w - 340. - slot).clamp(0., 100.)
            } else if compact {
                (w - 610. - slot).clamp(0., 180.)
            } else {
                (w - 760. - slot).clamp(0., 240.)
            };
            if cap > 0. {
                let font = if small {
                    10.
                } else if compact {
                    11.
                } else {
                    12.
                };
                let text_style = style(font, 29., 0., 400.);
                let natural = text_style.shape(&track.title, window).width.as_f32();
                let label_width = (natural + 4.).min((cap - 14.).max(0.));
                transport = transport.child(
                    self.button("rhine-current", "", UiAction::LocateLyricTrack, cx)
                        .relative()
                        .p_0()
                        .flex_shrink_0()
                        .w(px((natural + 18.).min(cap)))
                        .h(px(29.))
                        .mr(px(if small { -1. } else { -6. }))
                        .aria_label(track.title.clone())
                        .overflow_hidden()
                        .child(
                            div()
                                .w(px(label_width))
                                .h(px(29.))
                                .px(px(2.))
                                .font_family("Twilight Rhine Regular")
                                .text_size(px(font))
                                .line_height(px(29.))
                                .child(
                                    crate::home_text::TrackedText::new(
                                        "rhine-current-label",
                                        track.title.clone(),
                                    )
                                    .fractional_line_height()
                                    .line_clamp(1),
                                ),
                        )
                        .child(audit("rhine-header-current")),
                );
            }
        }
        let mut controls = vec![("rhine-open-lyrics", LYRICS, UiAction::Lyrics)];
        if self.preferences.show_song_transition_control {
            let (glyph, next) = match self.preferences.song_transition.as_str() {
                "fade-out" => (FADE_OUT, "fade-in-out"),
                "fade-in-out" => (FADE_BOTH, "gapless"),
                _ => (GAPLESS, "fade-out"),
            };
            controls.push((
                "rhine-song-transition",
                glyph,
                UiAction::SongTransition(next.into()),
            ));
        }
        controls.push((
            "rhine-toggle-play",
            if playing { PAUSE } else { PLAY },
            UiAction::Emit(RhineAction::TogglePlayback),
        ));
        controls.push(("rhine-stop", STOP, UiAction::Emit(RhineAction::Stop)));
        transport = transport.children(controls.into_iter().map(|(id, glyph, action)| {
            let transition = id == "rhine-song-transition";
            self.button(id, "", action, cx)
                .p_0()
                .flex()
                .items_center()
                .justify_center()
                .w(px(if small { 24. } else { 29. }))
                .h(px(29.))
                .flex_shrink_0()
                .opacity(if transition { 0.68 } else { 0.8 })
                .child(twilight_ui::ui_svg_icon(
                    glyph,
                    px(if small {
                        if transition { 16. } else { 15. }
                    } else {
                        17.
                    }),
                    p.ink,
                ))
        }));
        nav = nav.child(transport);
        let brand_size = if small {
            24.
        } else if compact {
            25.
        } else if w >= 1700. {
            39.
        } else {
            31.
        };
        let subtitle_size = if compact || portrait {
            7.
        } else if w >= 1700. {
            11.
        } else {
            9.
        };
        let subtitle_tracking = if small { 1. } else { 1.8 };
        let subtitle = style(subtitle_size, subtitle_size * 1.5, subtitle_tracking, 400.);
        div()
            .relative()
            .absolute()
            .left(px(edge))
            .right(px(edge))
            .top(px(if portrait { 20. } else { edge }))
            .flex()
            .justify_between()
            .items_start()
            .when(portrait, |d| d.flex_col().gap(px(12.)))
            .child(audit("rhine-header"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .flex_shrink_0()
                    .child(style(brand_size, brand_size, 1., 700.).label(
                        "rhine-header-brand",
                        "TwilightEcho",
                        window,
                    ))
                    .child(subtitle.inline(
                        "rhine-header-subtitle",
                        &[
                            ("rhine-header-subtitle-prefix", "MUSIC ARCHIVE ", 0., 0.),
                            ("rhine-header-subtitle-slash", "／", 5., 5.),
                            ("rhine-header-subtitle-suffix", " 私人音乐终端", 0., 0.),
                        ],
                        window,
                    )),
            )
            .child(nav)
            .into_any_element()
    }
}
