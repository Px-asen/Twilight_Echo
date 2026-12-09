//! Tempo controls use the original playback/storage anchors, including navigation
//! from settings search. Expanding a group does not change the saved preference.
use super::{SettingsPageView, WorkspacePalette};
use super::super::workspace_card;
use crate::controls::{BohrButton, BohrButtonSize, BohrButtonVariant};
use crate::icons::prime_icon;
use gpui::{App, FontWeight, InteractiveElement as _, ParentElement, StatefulInteractiveElement as _, Styled, Window, div, px};
pub fn bytes(n: u64) -> String {
    if n == 0 {
        return "0 B".into();
    }
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut value = n as f64;
    let mut i = 0;
    while value >= 1024. && i + 1 < units.len() {
        value /= 1024.;
        i += 1
    }
    if i == 0 {
        format!("{n} B")
    } else {
        if value >= 10. {
            format!("{value:.1} {}", units[i])
        } else {
            format!("{value:.2} {}", units[i])
        }
    }
}
impl SettingsPageView {
    pub(super) fn tempo_group(
        &self,
        pal: &WorkspacePalette,
        window: &mut Window,
        cx: &mut App,
        storage: bool,
    ) -> gpui::Div {
        let locale = crate::ActiveLocaleState::current(cx);
        let m = &self.model;
        let (group, target, heading, caption) = if storage {
            (
                "cache-details",
                "cache-bpm",
                crate::l(locale, "缓存策略与分析数据", "Cache Policy & Analysis Data"),
                format!("BPM {}", bytes(m.bpm_cache_bytes)),
            )
        } else {
            (
                "playback-transitions",
                "bpm-analysis",
                crate::l(locale, "歌曲衔接", "Playback Transitions"),
                if locale.is_en() {
                    format!(
                        "Auto-analyze BPM: {}",
                        if m.auto_analyze_bpm { "On" } else { "Off" }
                    )
                } else {
                    format!(
                        "BPM 自动分析{}",
                        if m.auto_analyze_bpm {
                            "已开启"
                        } else {
                            "已关闭"
                        }
                    )
                },
            )
        };
        let state = window.use_keyed_state(group, cx, |_, _| (false, None::<u64>));
        if m.active_anchor.as_deref() == Some(target) && state.read(cx).1 != Some(m.anchor_revision)
        {
            state.update(cx, |s, _| *s = (true, Some(m.anchor_revision)));
        }
        let open = state.read(cx).0;
        let head = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.fg)
                            .child(heading),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(pal.fg_muted)
                            .child(caption),
                    ),
            )
            .child(prime_icon(
                if open { "chevron-up" } else { "chevron-down" },
                px(14.),
                pal.fg_muted,
            ));
        let mut card = workspace_card(group, pal).child(
            div()
                .id(group)
                .cursor_pointer()
                .child(self.target(group, head))
                .on_click(move |_, w, a| {
                    state.update(a, |s, _| s.0 = !s.0);
                    w.refresh()
                }),
        );
        if open && storage {
            let action = self.actions.on_request_bpm_clear.clone();
            let button = BohrButton::new(
                "settings-clear-bpm",
                if m.bpm_clear_pending {
                    crate::l(locale, "清理中…", "Clearing…")
                } else {
                    crate::l(locale, "清理 BPM 缓存", "Clear BPM cache")
                },
            )
            .size(BohrButtonSize::Sm)
            .variant(BohrButtonVariant::Danger)
            .disabled(m.bpm_clear_pending)
            .on_click(move |_, w, a| {
                if let Some(cb) = &action {
                    cb(w, a)
                }
            });
            let row = div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .border_t_1()
                .border_color(pal.card_border)
                .pt(px(12.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(13.))
                                .child(crate::l(locale, "BPM 分析缓存", "BPM analysis cache")),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(pal.fg_muted)
                                .child(if locale.is_en() {
                                    format!("Current estimate: {}", bytes(m.bpm_cache_bytes))
                                } else {
                                    format!("当前估算：{}", bytes(m.bpm_cache_bytes))
                                }),
                        ),
                )
                .child(
                    div()
                        .w(px(126.))
                        .flex_none()
                        .child(self.target("bpm-clear-button", div().child(button))),
                );
            card = card.child(self.target(target, row));
        } else if open {
            card = card.child(self.bool_toggle(
                pal,
                "autoAnalyzeBpm",
                crate::l(locale, "BPM 自动分析", "Auto-analyze BPM"),
                crate::l(
                    locale,
                    "首次播放本地歌曲时在后台分析节拍，并保存结果供下次使用。",
                    "Analyze tempo in the background the first time a local track plays and save it for later.",
                ),
                m.auto_analyze_bpm,
            ));
        }
        card
    }
}
