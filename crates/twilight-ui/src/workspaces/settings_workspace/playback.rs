use super::super::WorkspacePalette;
use crate::native_style_scope::NativeStyleElement as _;
use super::helpers::SectionColors;
use super::{SettingsPageView, types::PlaybackSettingsCommand as Command};
use crate::controls::{BohrSelect, SelectOption};
use gpui::prelude::FluentBuilder as _;
use gpui::{AnyElement, App, IntoElement, ParentElement, Styled, Window, div, px, rgb};
use std::rc::Rc;

impl SettingsPageView {
    pub(super) fn render_playback(
        &self,
        mut pane: gpui::Div,
        pal: &WorkspacePalette,
        sc: &SectionColors,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Div {
        let m = &self.model;
        let locale = crate::ActiveLocaleState::current(cx);
        let border_c = sc.border_c;
        let card_bg = if sc.dark {
            rgb(0x181818)
        } else {
            rgb(0xffffff)
        };
        let ink = sc.ink;
        let muted = sc.muted;
        let row_item = |title: &str, sub: &str, right: AnyElement, has_border: bool| {
            super::helpers::settings_row(super::helpers::row_copy(title, sub, ink, muted), right)
                .when(has_border, |d| d.border_b_1().border_color(border_c))
        };
        let select = |key: &'static str,
                      value: &str,
                      options: Vec<SelectOption>,
                      width: f32,
                      disabled: bool| {
            let toggle = self.actions.on_playback.clone();
            let chosen = self.actions.on_playback.clone();
            BohrSelect::new(
                format!("settings-playback-{key}"),
                value.to_owned(),
                options,
            )
            .settings_style()
            .w(px(width))
            .open(m.playback.menu.as_deref() == Some(key))
            .disabled(disabled || m.playback.pending)
            .on_toggle(move |open, w, a| {
                if let Some(cb) = &toggle {
                    cb(Command::Menu(key.into(), open), w, a)
                }
            })
            .on_select(move |v, w, a| {
                if let Some(cb) = &chosen {
                    cb(Command::Select(key.into(), v.to_string()), w, a)
                }
            })
            .into_any_element()
        };
        let options = |items: &[(&str, &str)]| {
            items
                .iter()
                .map(|(v, l)| SelectOption::new(v.to_string(), l.to_string()))
                .collect()
        };
        let mut sleep_fields = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .text_size(px(11.5))
            .text_color(muted);
        for (idx, (id, label)) in [
            ("settings-sleep-minutes", crate::l(locale, "默认分钟", "Default minutes")),
            ("settings-sleep-fade", crate::l(locale, "淡出秒数", "Fade-out seconds")),
        ]
        .into_iter()
        .enumerate()
        {
            let value = m.sleep_values[idx].to_string();
            let editor = window.use_keyed_state(id, cx, |window, cx| {
                crate::settings_text_input::SettingsTextInput::new(
                    id.into(),
                    value.clone(),
                    window,
                    cx,
                )
            });
            if idx == 0
                && let Some(scroll) = &self.scroll_state
            {
                let focus = editor.read(cx).focus_handle();
                scroll.update(cx, |state, _| {
                    state.focus.insert("sleep-timer".into(), focus);
                });
            }
            editor.update(cx, |input, _| {
                let cb = self.actions.on_sleep_default.clone();
                input.configure_number(
                    &value,
                    m.sleep_input_revisions[idx],
                    if idx == 0 { (1, 720) } else { (0, 120) },
                    cb.map(|f| {
                        Rc::new(move |v: String, w: &mut Window, c: &mut App| f(idx, v, w, c)) as _
                    }),
                );
            });
            sleep_fields = sleep_fields.child(label).child(editor);
        }
        pane = pane.child(
                    div()
                        .w_full()
                        .p(px(24.0))
                        .rounded(px(20.0))
                        .bg(card_bg)
                        .border_1()
                        .border_color(border_c)
                        .flex()
                        .flex_col()
                        .gap_0()
                        .css_scope("section", &["glass-card","preview-section"]).css_id("playback")
                        .child(super::helpers::group_heading(crate::l(locale, "日常播放", "Daily Playback"), ink).mb(px(8.)))
                        .child(self.target("playback-resume",row_item(
                            crate::l(locale, "启动时恢复播放", "Restore playback on startup"),
                            crate::l(locale, "恢复队列和曲目，可选记住进度。启动后不会自动播放。", "Restore the queue, track and optionally the position without starting playback."),
                            select("playbackResumeMode",&m.playback.resume,options(&[("off",crate::l(locale, "关闭", "Off")),("track",crate::l(locale, "记住曲目", "Track")),("trackAndPosition",crate::l(locale, "曲目和位置", "Track & position"))]),200.,false),
                            true,
                        )))
                        .child(self.target("previous-action",row_item(
                            crate::l(locale, "上一首按钮行为", "Previous button behavior"),
                            crate::l(locale, "前 3 秒内始终切到上一首，之后按此设置操作。", "During the first 3 seconds, Previous always skips back one track. After that, use this action."),
                            select("previousButtonAction",&m.playback.previous,options(&[("restart",crate::l(locale, "重播当前歌曲", "Restart track")),("previous",crate::l(locale, "切换到上一首", "Previous track"))]),200.,false),
                            true,
                        )))
                        .child(self.target("sleep-timer",row_item(
                            crate::l(locale, "睡眠定时器", "Sleep timer"),
                            crate::l(locale, "播放器可按默认时长停止，或等待当前曲目、队列结束。", "Stop after default duration, or wait until the current track or queue finishes."),
                            sleep_fields.into_any_element(),
                            true,
                        )))
                        .child(self.target("streaming-quality",row_item(
                            crate::l(locale, "网易云播放音质", "NetEase streaming quality"),
                            crate::l(locale, "自动按 Hi-Res、无损、极高和标准依次回退；也可固定为其中一档。", "Auto falls back from Hi-Res, Lossless, Very High, to Standard; or lock to a fixed tier."),
                            select("ncmPlaybackQuality",&m.playback.quality,options(&[("auto",crate::l(locale, "自动（最高可用）", "Auto (best available)")),("standard",crate::l(locale, "标准", "Standard")),("exhigh",crate::l(locale, "极高", "Very High")),("lossless",crate::l(locale, "无损", "Lossless")),("hires","Hi-Res")]),200.,false),
                            false,
                        )))
                        .when(!m.playback.error.is_empty(),|d|d.child(div().text_size(px(13.)).text_color(rgb(0xfca5a5)).child(m.playback.error.clone())))
                        .when(!m.playback.warning.is_empty(),|d|d.child(div().text_size(px(13.)).text_color(rgb(0xfbbf24)).child(m.playback.warning.clone())))
                        .child(self.playback_output(sc, pal, window.viewport_size().width.as_f32(), locale))
                        .child(div().mt(px(24.)).child(self.playback_transitions(pal,sc,window,cx)))
                        .child(self.playback_dsp(pal,sc,window,cx))
                        .child(div().mt(px(24.)).child(self.playback_dsd(sc,window,cx)))
                        .child(div().mt(px(24.)).child(self.playback_engine(sc,window,cx)))
                        .child(self.playback_recovery(pal,sc,window,cx)),
                )
                  .children(self.audio_panels.as_ref().map(|v|v[1].clone()));
        pane
    }
}
