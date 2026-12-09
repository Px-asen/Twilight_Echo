use super::*;
use std::rc::Rc;
use twilight_core::recording_editor::{RecordingEdit as E, RecordingEditor};
use twilight_ui::{ActiveLocaleState, UiLocale, l};
type Send = Rc<dyn Fn(E)>;
fn label(v: Option<u8>, locale: UiLocale) -> String {
    v.map_or_else(
        || l(locale, "未评分", "Unrated").into(),
        |v| {
            let stars = f32::from(v) / 2.;
            if locale.is_en() {
                format!("{stars} ★")
            } else {
                format!("{stars} 星")
            }
        },
    )
}
fn button(
    id: String,
    text: String,
    edit: E,
    enabled: bool,
    pill: bool,
    selected: bool,
    send: &Send,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let pal = cx.global::<ActiveThemeState>().palette.clone();
    let ghost = matches!(edit, E::Refresh | E::History(_));
    let primary = matches!(edit, E::Save);
    let mut d = div()
        .id(id.clone())
        .accessibility_id(id.clone())
        .aria_label(text.clone())
        .role(gpui::Role::Button)
        .px(px(if pill { 8. } else { 10. }))
        .py(px(if pill { 3. } else { 5. }))
        .rounded(px(if pill { 99. } else { 6. }))
        .border_1()
        .border_color(if ghost {
            gpui::transparent_black()
        } else if primary {
            pal.primary.opacity(0.4)
        } else if selected {
            pal.warning.opacity(0.6)
        } else {
            pal.card_border
        })
        .text_size(px(if pill { 12. } else { 12.5 }))
        .line_height(px(if pill { 19.2 } else { 20. }))
        .when(primary, |d| {
            d.bg(pal.primary.opacity(0.12))
                .font_weight(FontWeight::SEMIBOLD)
        })
        .text_color(pal.fg)
        .child(text);
    if enabled {
        let focus = window
            .use_keyed_state(format!("rating-button-{id}"), cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let a = send.clone();
        d = d
            .track_focus(&focus)
            .tab_stop(true)
            .cursor_pointer()
            .hover(move |s| s.bg(pal.hover_bg))
            .focus_visible(move |s| s.border_color(pal.primary))
            .on_click(move |_, _, _| a(edit.clone()));
    } else {
        d = d.opacity(0.45);
    }
    audited(id, d).into_any_element()
}
pub fn panel(m: &RecordingEditor, send: Send, window: &mut Window, cx: &mut App) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let ready = m.ready();
    let s = &m.selection;
    let mut root = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.))
        .line_height(px(22.4))
        .text_color(p.fg)
        .text_size(px(14.));
    let mut btn = |key: &str, t: &str, e, enabled, pill, sel| {
        button(
            format!("ti-rating-{key}"),
            t.into(),
            e,
            enabled,
            pill,
            sel,
            &send,
            window,
            cx,
        )
    };
    if s.total > 1 {
        root = root.child(if locale.is_en() {
            format!(
                "This track matches {} separate recording entries. Choose one to rate or set preference.",
                s.total
            )
        } else {
            format!(
                "此歌曲对应 {} 个独立录音条目，请选择要评分或设置偏好的条目。",
                s.total
            )
        });
        for (i, t) in s.items.iter().enumerate() {
            root = root.child(btn(
                &format!("target-{i}"),
                &format!("{} · {} · {}", t.title, t.artist, t.entity_id),
                E::Select(t.entity_id.clone()),
                true,
                false,
                s.detail
                    .as_ref()
                    .is_some_and(|d| d.entity_id == t.entity_id),
            ));
        }
        root = root.child(
            div()
                .flex()
                .gap(px(8.))
                .child(btn(
                    "prev",
                    l(locale, "上一组录音", "Previous Recordings"),
                    E::Targets(s.offset.saturating_sub(6)),
                    s.offset > 0,
                    false,
                    false,
                ))
                .child(btn(
                    "next",
                    l(locale, "下一组录音", "Next Recordings"),
                    E::Targets(s.offset + 6),
                    s.offset + s.items.len() < s.total,
                    false,
                    false,
                )),
        );
    }
    if s.total == 0 && m.error.is_none() {
        return root
            .my(px(14.))
            .child(l(
                locale,
                "曲库暂无此歌曲的录音条目，暂不能评分或设置偏好。",
                "No recording entry for this track in library yet; rating and preference are unavailable.",
            ))
            .into_any_element();
    }
    if s.detail.is_none() && m.error.is_none() {
        return root.into_any_element();
    }
    root = root
        .mt(px(16.))
        .pt(px(16.))
        .border_t_1()
        .border_color(p.card_border);
    let hdr = div()
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .text_size(px(14.7))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(l(locale, "录音评分", "Recording Rating")),
                )
                .child(
                    div()
                        .rounded_full()
                        .px(px(8.))
                        .py(px(2.))
                        .bg(p.neutral_500.opacity(0.1))
                        .text_color(p.neutral_500)
                        .text_size(px(12.))
                        .child(l(
                            locale,
                            "资料评分：暂无资料评分",
                            "External rating: none",
                        )),
                ),
        )
        .child(btn(
            "refresh",
            l(locale, "重新读取评分", "Reload Rating"),
            E::Refresh,
            true,
            false,
            false,
        ));
    root = root.child(hdr.mb(px(2.)));
    if let Some(err) = &m.error {
        root = root.child(div().text_color(p.danger).child(err.clone()));
    }
    if let Some(note) = &m.notice {
        root = root.child(
            div()
                .text_color(p.primary)
                .text_size(px(12.5))
                .child(note.clone()),
        );
    }
    if !ready {
        if m.clear_draft || m.draft.is_some() {
            let val = if m.clear_draft {
                l(locale, "清除评分", "Clear rating").to_owned()
            } else {
                label(m.draft, locale)
            };
            root = root.child(if locale.is_en() {
                format!("Kept draft: {val}")
            } else {
                format!("保留的草稿：{val}")
            });
        }
        return root.into_any_element();
    }
    let d = s.detail.as_ref().unwrap();
    root = root.child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .min_h(px(32.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(if locale.is_en() {
                format!("Saved: {}", label(m.saved(), locale))
            } else {
                format!("已保存：{}", label(m.saved(), locale))
            }))
            .child(div().text_size(px(12.5)).text_color(p.neutral_500).child(
                if d.scope == "identity" {
                    l(
                        locale,
                        "同一已确认身份共享个人评分。",
                        "Personal rating is shared across the confirmed identity.",
                    )
                } else {
                    l(
                        locale,
                        "仅此曲库条目的个人评分。",
                        "Personal rating for this library entry only.",
                    )
                },
            )),
    );
    let cur = if m.clear_draft {
        None
    } else {
        m.draft.or(m.saved())
    };
    let mut choices = div().flex().flex_wrap().gap(px(8.));
    for i in 1..=10 {
        choices = choices.child(btn(
            &format!("choice-{i}"),
            &label(Some(i), locale),
            E::Draft(i),
            true,
            true,
            cur.is_some_and(|c| c >= i),
        ));
    }
    let mut actions = div()
        .mt(px(2.))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .child(btn(
            "save",
            l(locale, "保存评分", "Save Rating"),
            E::Save,
            (m.clear_draft || m.draft.is_some()) && m.draft != m.saved(),
            false,
            false,
        ))
        .child(btn(
            "clear",
            l(locale, "清除评分", "Clear Rating"),
            E::Set(None),
            m.saved().is_some(),
            false,
            false,
        ));
    if m.clear_draft || m.draft.is_some() {
        actions = actions.child(btn(
            "discard",
            l(locale, "放弃草稿", "Discard Draft"),
            E::Discard,
            true,
            false,
            false,
        ));
    }
    actions = actions.child(
        div()
            .text_color(p.neutral_500)
            .text_size(px(12.5))
            .child(l(
                locale,
                "清除评分不会取消“喜欢”状态",
                "Clearing rating does not remove Favorite status",
            )),
    );
    let a = send.clone();
    let b = send.clone();
    let stars = crate::album_rating::rating_stars(
        "ti-rating-",
        &d.entity_id,
        cur,
        ready,
        24.,
        None,
        Some(choices),
        Rc::new(move |v| a(E::Set(Some(v)))),
        Rc::new(move |v| b(E::Draft(v))),
        window,
        cx,
    );
    root = root.child(stars);
    if m.clear_draft || m.draft.is_some() {
        let val = if m.clear_draft {
            l(locale, "清除评分", "Clear rating").into()
        } else {
            label(m.draft, locale)
        };
        root = root.child(
            div()
                .self_start()
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(12.5))
                .px(px(10.))
                .py(px(3.))
                .rounded(px(6.))
                .bg(p.primary.opacity(0.1))
                .text_color(p.primary)
                .child(if locale.is_en() {
                    format!("Unsaved draft: {val}")
                } else {
                    format!("未保存草稿：{val}")
                }),
        );
    }
    root.child(actions).into_any_element()
}
pub fn history(m: &RecordingEditor, send: Send, window: &mut Window, cx: &mut App) -> AnyElement {
    if m.selection.detail.is_none() {
        return div().into_any_element();
    }
    let locale = ActiveLocaleState::current(cx);
    let date_color = cx.global::<ActiveThemeState>().palette.neutral_500;
    let mut btn = |id: &str, text: &str, e, enabled| {
        button(
            format!("ti-rating-{id}"),
            text.into(),
            e,
            enabled,
            false,
            false,
            &send,
            window,
            cx,
        )
    };
    let mut root = div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .items_start()
        .text_size(px(12.5))
        .child(btn(
            "history",
            if m.history.is_some() {
                l(locale, "收起评分历史", "Hide Rating History")
            } else {
                l(locale, "查看评分历史", "View Rating History")
            },
            E::History(m.history.is_none().then_some(0)),
            m.ready(),
        ));
    if let Some(h) = &m.history {
        if h.total == 0 {
            root = root.child(l(locale, "暂无评分历史。", "No rating history yet."));
        }
        for (index, row) in h.items.iter().enumerate() {
            let value = label(row.steps.and_then(|n| u8::try_from(n).ok()), locale);
            let why = match row.reason.as_str() {
                "set" => l(locale, "设置评分", "Rated"),
                "clear" => l(locale, "清除评分", "Cleared"),
                "identity_current" => l(locale, "采用当前评分", "Kept Current"),
                "identity_carry" => l(locale, "随身份带入", "Carried from Identity"),
                "identity_clear" => l(locale, "身份合并时清除", "Cleared on Merge"),
                r => r,
            };
            let date = chrono::DateTime::from_timestamp_millis(row.updated_at)
                .map(|d| {
                    d.with_timezone(&chrono::Local)
                        .format("%Y/%m/%d %H:%M:%S")
                        .to_string()
                })
                .unwrap_or_default();
            root = root.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .my(px(4.))
                    .child(
                        div()
                            .w(px(18.))
                            .text_right()
                            .pr(px(4.))
                            .child(format!("{}.", index + 1)),
                    )
                    .child(format!("{value} · {why}"))
                    .child(div().ml(px(8.)).text_color(date_color).child(date)),
            );
        }
        if h.total > 6 {
            root = root.child(
                div()
                    .flex()
                    .gap(px(8.))
                    .items_center()
                    .child(btn(
                        "history-prev",
                        l(locale, "上一页评分", "Previous"),
                        E::History(Some(h.offset.saturating_sub(6))),
                        h.offset > 0,
                    ))
                    .child(format!(
                        "{}–{} / {}",
                        h.offset + 1,
                        h.offset + h.items.len(),
                        h.total
                    ))
                    .child(btn(
                        "history-next",
                        l(locale, "下一页评分", "Next"),
                        E::History(Some(h.offset + 6)),
                        h.offset + h.items.len() < h.total,
                    )),
            );
        }
    }
    root.into_any_element()
}
