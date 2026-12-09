//! The concrete release selected in AlbumVersionsPanel owns these controls.
//! Neither a rating nor the favorites of individual tracks describes a release preference.
use super::{AlbumRatingIntent, Panel};
use gpui::{AnyElement, App, Div, FontWeight, Hsla, Rgba, Window, div, prelude::*, px, rgb};
use serde::{Deserialize, Serialize};
use twilight_core::twilight_db::personal::PreferenceState;
use twilight_ui::{ActiveLocaleState, ActiveThemeState, UiLocale, l};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumPreferenceModel {
    pub generation: u64,
    pub entity_id: String,
    pub saved: Option<PreferenceState>,
    pub shared_identity: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub organization_only: bool,
    pub ready: bool,
    pub loading: bool,
    pub saving: bool,
    pub blocked: bool,
    pub draft: Option<PreferenceState>,
    pub error: Option<String>,
    pub notice: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlbumPreferenceIntent {
    Set(PreferenceState),
    Refresh,
    SaveDraft,
    DiscardDraft,
}

fn label_for(state: PreferenceState, organization_only: bool, locale: UiLocale) -> &'static str {
    match state {
        PreferenceState::None => l(locale, "无偏好", "None"),
        PreferenceState::Favorite => l(locale, "喜欢", "Favorite"),
        PreferenceState::Ban if organization_only => l(locale, "不推荐", "Dislike"),
        PreferenceState::Ban => l(locale, "禁播", "Ban"),
    }
}

#[cfg(test)]
fn label(state: PreferenceState, organization_only: bool) -> &'static str {
    label_for(state, organization_only, UiLocale::ZhCn)
}

impl AlbumPreferenceModel {
    fn editable(&self) -> bool {
        self.ready && !self.loading && !self.saving && !self.blocked
    }
    fn can_retry(&self) -> bool {
        self.editable()
            && self
                .draft
                .is_some_and(|v| v != self.saved.unwrap_or(PreferenceState::None))
    }
    fn toggle_for(
        &self,
        choice: PreferenceState,
        locale: UiLocale,
    ) -> (bool, &'static str, PreferenceState) {
        let selected = self.saved == Some(choice) && (self.ready || self.saving) && !self.blocked;
        match (choice, selected) {
            (PreferenceState::Favorite, true) => (
                true,
                l(locale, "取消喜欢", "Unfavorite"),
                PreferenceState::None,
            ),
            (PreferenceState::Ban, true) => (
                true,
                if self.organization_only {
                    l(locale, "取消不推荐", "Remove dislike")
                } else {
                    l(locale, "取消禁播", "Unban")
                },
                PreferenceState::None,
            ),
            _ => (false, label_for(choice, self.organization_only, locale), choice),
        }
    }
    #[cfg(test)]
    fn toggle(&self, choice: PreferenceState) -> (bool, &'static str, PreferenceState) {
        self.toggle_for(choice, UiLocale::ZhCn)
    }
    fn intent(&self, intent: AlbumPreferenceIntent) -> AlbumRatingIntent {
        AlbumRatingIntent::Preference {
            generation: self.generation,
            intent,
        }
    }
    fn scope_label_for(&self, locale: UiLocale) -> &'static str {
        if self.shared_identity {
            l(
                locale,
                "同一已确认身份共享此偏好。",
                "Shared across the same confirmed identity.",
            )
        } else {
            l(
                locale,
                "仅此曲库条目的偏好。",
                "Preference for this library item only.",
            )
        }
    }
    #[cfg(test)]
    fn scope_label(&self) -> &'static str {
        self.scope_label_for(UiLocale::ZhCn)
    }
}

/// CSS color-mix(in srgb, accent <weight>, border), including translucent borders.
fn accent_border(accent: Hsla, border: Hsla, weight: f32) -> Hsla {
    let accent = accent.to_rgb();
    let border = border.to_rgb();
    let a = accent.a * weight;
    let b = border.a * (1. - weight);
    let alpha = a + b;
    if alpha == 0. {
        return Hsla::transparent_black();
    }
    Rgba {
        r: (accent.r * a + border.r * b) / alpha,
        g: (accent.g * a + border.g * b) / alpha,
        b: (accent.b * a + border.b * b) / alpha,
        a: alpha,
    }
    .into()
}
impl Panel<'_> {
    fn preference_toggle(
        &self,
        pref: &AlbumPreferenceModel,
        choice: PreferenceState,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let theme = cx.global::<ActiveThemeState>();
        let p = &theme.palette;
        let active_color = if choice == PreferenceState::Ban {
            theme
                .tokens
                .color_opt("--te-danger")
                .unwrap_or_else(|| rgb(0xd9534f).into())
        } else {
            p.primary
        };
        let active_ink = if choice == PreferenceState::Ban {
            active_color
        } else {
            theme
                .tokens
                .color_opt("--te-primary-600")
                .unwrap_or(p.neutral_900)
        };
        let locale = ActiveLocaleState::current(cx);
        let hover = p.hover_bg;
        let (selected, text, next) = pref.toggle_for(choice, locale);
        let key = if choice == PreferenceState::Ban {
            "pref-ban"
        } else {
            "pref-favorite"
        };
        let button = div()
            .id(self.id(key))
            .aria_label(text)
            .aria_toggled(selected.into())
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .rounded_full()
            .border_1()
            .border_color(p.card_border)
            .text_color(p.neutral_900)
            .text_size(px(if self.compact { 12. } else { 12.5 }))
            .line_height(px(if self.compact { 19.2 } else { 20. }))
            .py(px(if self.compact { 2. } else { 5. }))
            .px(px(if self.compact { 11. } else { 12. }))
            .when(selected, |d| {
                d.font_weight(FontWeight::SEMIBOLD)
                    .text_color(active_ink)
                    .bg(active_color.opacity(if choice == PreferenceState::Ban {
                        0.14
                    } else {
                        0.16
                    }))
                    .border_color(accent_border(
                        active_color,
                        p.card_border,
                        if choice == PreferenceState::Ban {
                            0.45
                        } else {
                            0.50
                        },
                    ))
            })
            .when(!selected && pref.editable(), |b| {
                b.hover(move |s| s.bg(hover))
            })
            .child(text);
        self.action_button(
            key,
            button,
            pref.intent(AlbumPreferenceIntent::Set(next)),
            pref.editable(),
            window,
            cx,
        )
    }

    pub(super) fn preference_panel(
        &self,
        pref: &AlbumPreferenceModel,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let locale = ActiveLocaleState::current(cx);
        let theme = cx.global::<ActiveThemeState>();
        let p = theme.palette.clone();
        let favorite_ink = theme
            .tokens
            .color_opt("--te-primary-600")
            .unwrap_or(p.neutral_900);
        let danger_ink = theme
            .tokens
            .color_opt("--te-danger")
            .unwrap_or_else(|| rgb(0xd9534f).into());
        let controls = || {
            div()
                .min_w_0()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
        };
        let mut body = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(8.))
            .text_size(px(13.))
            .line_height(px(20.))
            .text_color(p.neutral_700);
        let title = div()
            .text_color(if self.compact {
                p.neutral_500
            } else {
                p.neutral_900
            })
            .font_weight(if self.compact {
                FontWeight::MEDIUM
            } else {
                FontWeight::SEMIBOLD
            })
            .text_size(px(if self.compact { 12.5 } else { 14. }))
            .when(self.compact, |d| d.w(px(64.)).flex_shrink_0())
            .child(if self.compact {
                l(locale, "偏好", "Preference")
            } else {
                match self.subject {
                    Some("人物") => l(locale, "人物偏好", "Artist preference"),
                    Some("作品") => l(locale, "作品偏好", "Work preference"),
                    Some(_) => l(locale, "录音偏好", "Recording preference"),
                    None => l(locale, "具体发行偏好", "Release preference"),
                }
            });
        let want_reload = !self.compact || pref.blocked || pref.error.is_some();
        let mut reload = want_reload.then(|| {
            let reload_label = l(locale, "重新读取偏好", "Reload preference");
            self.action_button(
                "pref-refresh",
                div()
                    .id(self.id("pref-refresh"))
                    .aria_label(reload_label)
                    .when(!pref.loading && !pref.saving, |b| {
                        b.hover(move |s| s.bg(p.hover_bg))
                    })
                    .px(px(10.))
                    .py(px(4.))
                    .rounded(px(6.))
                    .text_size(px(12.5))
                    .text_color(favorite_ink)
                    .child(reload_label),
                pref.intent(AlbumPreferenceIntent::Refresh),
                !pref.loading && !pref.saving,
                window,
                cx,
            )
        });
        let buttons = controls()
            .child(self.preference_toggle(pref, PreferenceState::Favorite, window, cx))
            .child(self.preference_toggle(pref, PreferenceState::Ban, window, cx));
        if self.compact {
            body = body.child(
                div()
                    .min_h(px(28.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(title)
                    .child(buttons),
            );
        } else {
            body = body
                .mt(px(6.))
                .pt(px(12.))
                .border_t_1()
                .border_color(p.card_border)
                .child(
                    controls()
                        .justify_between()
                        .child(title)
                        .children(reload.take()),
                );
            if self.subject.is_some()
                && let Some(notice) = &pref.notice
            {
                body = body.child(
                    div()
                        .text_size(px(12.5))
                        .text_color(favorite_ink)
                        .child(notice.clone()),
                );
            }
            if pref.ready && !pref.blocked {
                let state = pref.saved.unwrap_or(PreferenceState::None);
                let saved_id = self.id("pref-saved");
                let scope_id = self.id("pref-scope");
                body = body.child(
                    controls()
                        .justify_between()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(match state {
                                    PreferenceState::Favorite => favorite_ink,
                                    PreferenceState::Ban => danger_ink,
                                    PreferenceState::None => p.neutral_900,
                                })
                                .on_children_prepainted(move |b, _, cx| {
                                    twilight_ui::audit::record(saved_id.clone(), b, cx)
                                })
                                .child(format!(
                                    "{}{}",
                                    l(locale, "已保存：", "Saved: "),
                                    label_for(state, pref.organization_only, locale)
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(p.neutral_500)
                                .on_children_prepainted(move |b, _, cx| {
                                    twilight_ui::audit::record(scope_id.clone(), b, cx)
                                })
                                .child(pref.scope_label_for(locale)),
                        ),
                );
            }
            if pref.loading || pref.saving {
                body = body.child(div().text_size(px(12.5)).text_color(favorite_ink).child(
                    if pref.saving {
                        l(
                            locale,
                            "正在保存并核对偏好…",
                            "Saving and verifying preference…",
                        )
                    } else {
                        l(locale, "正在读取偏好…", "Loading preference…")
                    },
                ));
            }
            if pref.blocked
                && (pref.error.is_none() || matches!(self.subject, Some("人物" | "作品")))
            {
                body = body.child(
                    div()
                        .text_size(px(12.5))
                        .text_color(favorite_ink)
                        .child(l(
                            locale,
                            "偏好、身份或曲库已变化，请重新读取偏好。",
                            "Preference, identity, or library changed. Reload preference.",
                        )),
                );
            }
            if self.subject.is_none()
                && let Some(notice) = &pref.notice
            {
                body = body.child(
                    div()
                        .text_size(px(12.5))
                        .text_color(favorite_ink)
                        .child(notice.clone()),
                );
            }
            if pref.ready && !pref.blocked || pref.saving {
                if !matches!(self.subject, Some("人物" | "作品")) || (pref.ready && !pref.blocked)
                {
                    body = body.child(buttons);
                }
            }
        }
        if let Some(error) = &pref.error {
            body = body.child(
                div()
                    .text_size(px(12.5))
                    .text_color(p.danger)
                    .child(error.clone()),
            );
        }
        if let Some(reload) = reload {
            body = body.child(reload);
        }
        if let Some(draft) = pref.draft {
            body = body.child(
                div()
                    .w_full()
                    .p(px(8.))
                    .rounded(px(8.))
                    .bg(p.primary.opacity(0.08))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(format!(
                        "{}{}",
                        l(locale, "保留的操作：", "Retained action: "),
                        label_for(draft, pref.organization_only, locale)
                    ))
                    .child(
                        controls()
                            .child(self.button(
                                "pref-save",
                                l(locale, "保存保留的偏好", "Save retained preference"),
                                pref.intent(AlbumPreferenceIntent::SaveDraft),
                                pref.can_retry(),
                                window,
                                cx,
                            ))
                            .child(self.button(
                                "pref-discard",
                                l(locale, "放弃保留的操作", "Discard retained action"),
                                pref.intent(AlbumPreferenceIntent::DiscardDraft),
                                !pref.saving,
                                window,
                                cx,
                            )),
                    ),
            );
        }
        if !self.compact {
            body = body.child(div().text_size(px(12.5)).text_color(p.neutral_500).child(
                if pref.organization_only {
                    l(
                        locale,
                        "喜欢与不推荐互斥；此整理状态不影响参与歌曲的自动选曲。",
                        "Favorite and Dislike are mutually exclusive; this curation state does not affect automatic track selection.",
                    )
                } else {
                    l(
                        locale,
                        "喜欢与禁播互斥。禁播只影响自动选曲，手动播放仍可用。",
                        "Favorite and Ban are mutually exclusive. Ban only affects automatic track selection; manual playback remains available.",
                    )
                },
            ));
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PreferenceState::{Ban, Favorite, None as Neutral};

    #[test]
    fn saved_state_alone_drives_the_two_mutually_exclusive_toggles() {
        let mut p = AlbumPreferenceModel {
            ready: true,
            ..Default::default()
        };
        for (saved, favorite, ban) in [
            (None, (false, "喜欢", Favorite), (false, "禁播", Ban)),
            (
                Some(Neutral),
                (false, "喜欢", Favorite),
                (false, "禁播", Ban),
            ),
            (
                Some(Favorite),
                (true, "取消喜欢", Neutral),
                (false, "禁播", Ban),
            ),
            (
                Some(Ban),
                (false, "喜欢", Favorite),
                (true, "取消禁播", Neutral),
            ),
        ] {
            p.saved = saved;
            p.draft = Some(Ban);
            assert_eq!(p.toggle(Favorite), favorite);
            assert_eq!(p.toggle(Ban), ban);
        }
    }
    #[test]
    fn a_retained_clear_needs_a_new_receipt_and_never_replays_if_already_applied() {
        let mut p = AlbumPreferenceModel {
            generation: 8,
            saved: Some(Favorite),
            draft: Some(Neutral),
            ready: true,
            blocked: true,
            ..Default::default()
        };
        assert!(!p.editable());
        assert!(!p.can_retry());
        assert_eq!(p.toggle(Favorite), (false, "喜欢", Favorite));
        p.blocked = false;
        p.loading = true;
        assert!(!p.can_retry());
        p.loading = false;
        assert!(p.can_retry());
        assert_eq!(p.scope_label(), "仅此曲库条目的偏好。");
        assert_eq!(
            p.intent(AlbumPreferenceIntent::Set(Neutral)),
            AlbumRatingIntent::Preference {
                generation: 8,
                intent: AlbumPreferenceIntent::Set(Neutral)
            }
        );
        p.shared_identity = true;
        p.saved = Some(Neutral);
        assert!(!p.can_retry());
        assert_eq!(p.scope_label(), "同一已确认身份共享此偏好。");
        let value = serde_json::to_value(&p).unwrap();
        assert_eq!(value["saved"], "none");
        assert_eq!(value["draft"], "none");
    }
}
