//! Cinema overlays from PlayingMvBackdrop: the caption stays with the film while
//! the recording badge, title controls and transport reveal only on demand.
use super::*;
use gpui::{div, px, rgb, rgba};
fn glass(id: &'static str, r: f32) -> gpui::Div {
    div()
        .absolute()
        .inset_0()
        .rounded(px(r))
        .overflow_hidden()
        .child(twilight_ui::BackdropBlur::new(id, px(18.)).rounded_filter(px(r), 1.3))
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(px(r))
                .bg(rgba(0x0000008a))
                .border_1()
                .border_color(rgba(0xffffff24)),
        )
}
impl PlayingMusicView {
    pub(super) fn movie_dock(
        &self,
        w: f32,
        active: usize,
        pose: super::cinema::DockPose,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let locale = twilight_ui::ActiveLocaleState::current(cx);
        let m = &self.model;
        let narrow = w <= 860.;
        let inset = if narrow { 16. } else { 42. };
        let mut dock = div()
            .absolute()
            .left(px(inset))
            .right(px(inset))
            .bottom(px(pose.bottom))
            .flex()
            .gap(px(if narrow { 10. } else { 24. }))
            .when(narrow, |d| d.flex_col().items_start())
            .when(!narrow, |d| d.flex_row().justify_between().items_end());
        let line = m.lines.get(active).filter(|l| {
            !l.text.trim().is_empty()
                && l.start_sec.unwrap_or(0.) <= m.position_sec + m.lyric_offset_seconds
        });
        if let Some(line) = line {
            let mut card = div()
                .border_1()
                .border_color(rgba(0))
                .relative()
                .min_w_0()
                .max_w(px(if narrow {
                    w - 2. * inset
                } else {
                    (w * 0.64).min(680.)
                }))
                .px(px(20.))
                .py(px(14.))
                .child(glass("mv-cinema-lyric-blur", 16.))
                .child(
                    div()
                        .relative()
                        .text_size(px(20.))
                        .line_height(px(27.6))
                        .font_weight(FontWeight(650.))
                        .text_color(rgb(0xffffff))
                        .child(
                            crate::home_text::TrackedText::new(
                                "cinema-caption-primary",
                                line.text.clone(),
                            )
                            .tracking(px(-0.2))
                            .with_kerning()
                            .fractional_line_height()
                            .wrap_all(),
                        ),
                );
            if m.show_translation
                && let Some(t) = line.translation.as_ref().filter(|s| !s.is_empty())
            {
                card = card.child(
                    div()
                        .relative()
                        .mt(px(4.))
                        .text_size(px(14.))
                        .line_height(px(19.04))
                        .font_weight(FontWeight(450.))
                        .text_color(rgba(0xffffffbd))
                        .child(t.clone()),
                );
            }
            dock = dock.child(super::stage::audit("pm-cinema-caption", card));
        } else {
            dock = dock.child(div().flex_1());
        }
        {
            let mut pill = div()
                .id("mv-cinema-pill")
                .relative()
                .flex_none()
                .min_h(px(42.))
                .border_1()
                .border_color(rgba(0))
                .max_w(px((w * 0.9).min(520.)))
                .pl(px(16.))
                .pr(px(8.))
                .py(px(6.))
                .flex()
                .items_center()
                .gap(px(10.))
                .child(glass("mv-cinema-meta-blur", 24.))
                .when(pose.controls, |d| {
                    d.on_hover(cx.listener(|v, inside, _, _| v.movie_pill_hover = *inside))
                })
                .child(
                    div()
                        .relative()
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(13.))
                        .child(
                            div()
                                .min_w_0()
                                .max_w(px(200.))
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(0xffffff))
                                .child(m.track_title.clone()),
                        )
                        .when(!m.track_artist.is_empty(), |d| {
                            d.child(div().flex_none().text_color(rgba(0xffffff7a)).child("·"))
                                .child(
                                    div()
                                        .min_w_0()
                                        .max_w(px(150.))
                                        .truncate()
                                        .text_color(rgba(0xffffffb8))
                                        .text_color(rgba(0xffffffb8))
                                        .child(m.track_artist.clone()),
                                )
                        }),
                );
            let provider = match m.movie.provider_id.as_str() {
                "bili" => twilight_ui::l(locale, "B站", "Bilibili"),
                "ncm" => twilight_ui::l(locale, "网易云", "NetEase"),
                _ => "",
            };
            for badge in [provider, m.movie.quality_badge.as_str()]
                .into_iter()
                .filter(|s| !s.is_empty())
            {
                pill = pill.child(
                    div()
                        .relative()
                        .flex_none()
                        .rounded_full()
                        .border_1()
                        .border_color(rgba(0xffffff2e))
                        .bg(rgba(0xffffff1a))
                        .px(px(7.))
                        .py(px(2.))
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgba(0xffffffdb))
                        .child(badge.to_owned()),
                )
            }
            let actions = self.actions.clone();
            pill = pill.child(super::stage::audit(
                "pm-mv-exit",
                div().child(
                    div()
                        .id("mv-return-to-lyrics")
                        .h(px(30.))
                        .flex_none()
                        .px(px(12.))
                        .rounded_full()
                        .bg(gpui::Hsla::white().opacity(0.12 + 0.10 * pose.hover))
                        .border_1()
                        .border_color(gpui::Hsla::white().opacity(0.18 + 0.10 * pose.hover))
                        .flex()
                        .gap(px(6.))
                        .items_center()
                        .text_size(px(12.))
                        .font_weight(FontWeight(550.))
                        .text_color(rgb(0xffffff))
                        .when(pose.controls, |b| {
                            b.role(gpui::Role::Button)
                                .aria_label(twilight_ui::l(
                                    locale,
                                    "退出纯享画面，返回封面与歌词",
                                    "Exit cinema and return to lyrics",
                                ))
                                .focusable()
                                .tab_stop(true)
                                .cursor_pointer()
                                .on_hover(cx.listener(|v, inside, _, cx| {
                                    v.movie_exit_hover = *inside;
                                    cx.notify();
                                }))
                                .focus_visible(|s| {
                                    s.shadow(vec![gpui::BoxShadow {
                                        color: gpui::Hsla::white(),
                                        offset: Default::default(),
                                        blur_radius: px(0.),
                                        spread_radius: px(3.),
                                        inset: false,
                                    }])
                                })
                                .on_click(move |_, _, cx| {
                                    actions.dispatch(&PlayingMusicAction::SetMvMode(
                                        MvDisplayMode::Ambient,
                                    ));
                                    cx.stop_propagation();
                                })
                        })
                        .child(
                            div()
                                .font_family("Phosphor")
                                .text_size(px(12.))
                                .child("\u{e1ce}"),
                        )
                        .child(twilight_ui::l(locale, "返回歌词", "Back to Lyrics")),
                ),
            ));
            // visibility:hidden still occupies its flex slot, especially on narrow screens.
            let pill =
                super::stage::audit("pm-cinema-pill", div().relative().flex_none().child(pill));
            dock = dock.child(twilight_ui::css_motion::translated_target(
                pill,
                gpui::point(px(0.), px(pose.pill_y)),
                pose.pill_opacity,
            ));
        }
        dock
    }
    pub fn reset_movie_hover(&mut self) {
        self.movie_pill_hover = false;
    }
    pub fn holds_movie_chrome(&self) -> bool {
        self.context_menu.is_some() || self.movie_pill_hover
    }
}
