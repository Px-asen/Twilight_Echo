//! Exact recording metadata and identity review inside the song information dialog.
use super::*;
use crate::album_rating::{ReleaseIntent, ReleaseModel};
use serde_json::Value;
use std::rc::Rc;
use twilight_core::twilight_db::music_ratings::RecordingSelection;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub selection: RecordingSelection,
    pub samples: std::collections::HashMap<String, String>,
    pub stamp: Option<[i64; 5]>,
    pub language: String,
    pub detail: Value,
    pub credits: Value,
    pub review: ReleaseModel,
    pub error: String,
    pub exploration: Option<Value>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Refresh,
    Targets(usize),
    Select(String),
    Credits(usize),
    Review(ReleaseIntent),
    Explore(Value),
    CloseExploration,
}
fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}
fn n(v: &Value) -> usize {
    v.as_u64().unwrap_or(0) as usize
}
fn reference_url(r: &Value) -> Option<String> {
    let (p, k, t, v) = (
        text(r, "provider"),
        text(r, "kind"),
        text(r, "idType"),
        text(r, "value"),
    );
    if k == "work"
        && p == "musicbrainz"
        && t == "mbid"
        && v.len() == 36
        && v.bytes().enumerate().all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
    {
        return Some(format!("https://musicbrainz.org/work/{v}"));
    }
    serde_json::from_value::<twilight_core::twilight_db::music_identity::ExternalReference>(
        r.clone(),
    )
    .ok()?
    .public_url()
}
fn safe_url(s: &str) -> bool {
    (s.starts_with("https://") || s.starts_with("http://")) && !s.chars().any(char::is_control)
}
fn button(
    id: String,
    label: String,
    enabled: bool,
    send: Rc<dyn Fn()>,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let mut b = div()
        .id(id.clone())
        .accessibility_id(id.clone())
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .px(px(10.))
        .py(px(6.))
        .rounded(px(6.))
        .text_size(px(14.))
        .line_height(px(23.1));
    if let Some((title, sample)) = label.split_once('\n') {
        b = b.w_full().child(
            div()
                .flex()
                .flex_col()
                .items_start()
                .child(div().font_weight(FontWeight::BOLD).child(title.to_owned()))
                .child(sample.to_owned()),
        );
    } else {
        b = b.child(label)
    }
    if enabled {
        let f = w
            .use_keyed_state(format!("{id}-focus"), cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        b = b
            .track_focus(&f)
            .tab_stop(true)
            .cursor_pointer()
            .hover(move |s| s.bg(p.hover_bg))
            .focus_visible(move |s| s.bg(p.primary.opacity(0.14)))
            .on_click(move |_, _, _| send());
    } else {
        b = b.opacity(0.45)
    }
    audited(id, b).into_any_element()
}
fn link(id: String, label: String, url: String, w: &mut Window, cx: &mut App) -> AnyElement {
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let f = w
        .use_keyed_state(format!("{id}-focus"), cx, |_, cx| {
            cx.focus_handle().tab_stop(true)
        })
        .read(cx)
        .clone();
    audited(
        id.clone(),
        div()
            .id(id)
            .role(gpui::Role::Link)
            .track_focus(&f)
            .tab_stop(true)
            .cursor_pointer()
            .underline()
            .focus_visible(move |s| s.bg(p.primary.opacity(0.14)))
            .child(label)
            .on_click(move |_, _, cx| {
                if safe_url(&url) {
                    cx.open_url(&url)
                }
            }),
    )
    .into_any_element()
}
pub fn render(
    host: &DialogsHostView,
    w: &mut Window,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    let locale = twilight_ui::ActiveLocaleState::current(cx);
    let m = &host.model.track_info.metadata;
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let bus = host.actions.clone();
    let provider = m.selection.provider.clone();
    let track = m.selection.track.clone();
    let generation = m.review.generation;
    let send: Rc<dyn Fn(Action)> = Rc::new(move |edit| {
        bus.dispatch(&DialogsAction::M1Curation(CurationDialogAction::Metadata {
            provider: provider.clone(),
            track: track.clone(),
            generation,
            edit,
        }))
    });
    let btn = |id: &str, label: &str, edit: Action, on: bool, w: &mut Window, cx: &mut App| {
        let send = send.clone();
        button(
            format!("ti-credits-{id}"),
            label.into(),
            on,
            Rc::new(move || send(edit.clone())),
            w,
            cx,
        )
    };
    let mut root = div()
        .id("track-credits-panel")
        .w_full()
        .min_w_0()
        .mt(px(20.))
        .pt(px(16.))
        .border_t_1()
        .border_color(p.card_border)
        .text_size(px(14.))
        .line_height(px(23.1))
        .text_color(p.fg)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(15.4))
                        .font_weight(FontWeight::BOLD)
                        .child(twilight_ui::l(locale, "参与人员", "Credits")),
                )
                .child(btn(
                    "refresh",
                    twilight_ui::l(locale, "重新读取", "Reload"),
                    Action::Refresh,
                    !m.review.busy,
                    w,
                    cx,
                )),
        );
    let paragraph = |s: String| div().my(px(8.)).child(s);
    if !m.error.is_empty() {
        root = root.child(paragraph(m.error.clone()).text_color(p.danger));
    } else if m.selection.total == 0 {
        root = root.child(
            paragraph(
                twilight_ui::l(
                    locale,
                    "曲库暂无此歌曲的录音资料引用。",
                    "No recording metadata references for this track in library.",
                )
                .into(),
            )
            .text_color(p.neutral_500),
        );
    } else {
        if m.selection.total > 1 {
            root = root.child(paragraph(if locale.is_en() {
                format!(
                    "This track links to {} recording entries. Select one first.",
                    m.selection.total
                )
            } else {
                format!(
                    "此歌曲关联 {} 个录音条目，请先选择。",
                    m.selection.total
                )
            }));
            for (i, t) in m.selection.items.iter().enumerate() {
                root = root.child(btn(
                    &format!("target-{i}"),
                    &format!(
                        "{}\n{}",
                        t.title,
                        m.samples.get(&t.entity_id).unwrap_or(&t.artist)
                    ),
                    Action::Select(t.entity_id.clone()),
                    true,
                    w,
                    cx,
                ));
            }
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(btn(
                        "targets-prev",
                        twilight_ui::l(locale, "上一组", "Previous"),
                        Action::Targets(m.selection.offset.saturating_sub(6)),
                        m.selection.offset > 0,
                        w,
                        cx,
                    ))
                    .child(format!(
                        "{}–{} / {}",
                        m.selection.offset + 1,
                        m.selection.offset + m.selection.items.len(),
                        m.selection.total
                    ))
                    .child(btn(
                        "targets-next",
                        twilight_ui::l(locale, "下一组", "Next"),
                        Action::Targets(m.selection.offset + 6),
                        m.selection.offset + m.selection.items.len() < m.selection.total,
                        w,
                        cx,
                    )),
            );
        }
        if !m.detail.is_null() {
            if m.detail["link"]["state"] != "confirmed" {
                root = root.child(
                    paragraph(
                        twilight_ui::l(
                            locale,
                            "尚未确认录音身份，暂不展示外部人员名单。",
                            "Recording identity is not confirmed yet; external credits are hidden.",
                        )
                        .into(),
                    )
                    .text_color(p.neutral_500),
                );
            } else if !m.credits.is_null() {
                root = root.child(
                    paragraph(
                        twilight_ui::l(
                            locale,
                            "按已确认录音读取；作品级关系单独标明。",
                            "Loaded from confirmed recording; work-level credits are marked separately.",
                        )
                        .into(),
                    )
                    .text_color(p.neutral_500),
                );
                if m.credits["truncated"] == true {
                    root = root.child(paragraph(
                        twilight_ui::l(
                            locale,
                            "来源名单不完整，以下为已取得的人员信息。",
                            "Source credits list is incomplete; showing retrieved entries.",
                        )
                        .into(),
                    ));
                }
                if n(&m.credits["total"]) == 0 {
                    root = root.child(
                        paragraph(
                            twilight_ui::l(
                                locale,
                                "录音身份已确认，暂无已保存的人员信息。",
                                "Recording identity confirmed; no saved credits yet.",
                            )
                            .into(),
                        )
                        .text_color(p.neutral_500),
                    );
                }
                let mut list = div().my(px(12.)).w_full();
                for (i, c) in m.credits["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                {
                    let role = if text(c, "direction") == "forward" || text(c, "role") == "other" {
                        text(c, "rawRole")
                    } else {
                        match text(c, "role") {
                            "primary_artist" => twilight_ui::l(locale, "主要艺人", "Primary Artist"),
                            "producer" => twilight_ui::l(locale, "制作", "Producer"),
                            "arranger" => twilight_ui::l(locale, "编曲", "Arranger"),
                            "mix" => twilight_ui::l(locale, "混音", "Mixing"),
                            "mastering" => twilight_ui::l(locale, "母带", "Mastering"),
                            "recording_engineer" => twilight_ui::l(locale, "录音工程", "Recording Engineer"),
                            "vocal" => twilight_ui::l(locale, "演唱", "Vocal"),
                            "instrument" => twilight_ui::l(locale, "演奏", "Instrument"),
                            "composer" => twilight_ui::l(locale, "作曲", "Composer"),
                            "lyricist" => twilight_ui::l(locale, "作词", "Lyricist"),
                            "conductor" => twilight_ui::l(locale, "指挥", "Conductor"),
                            _ => twilight_ui::l(locale, "其他关系", "Other"),
                        }
                    };
                    let mut person =
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(12.))
                            .child(btn(
                                &format!("person-{i}"),
                                text(c, "name"),
                                Action::Explore(c["personRef"].clone()),
                                true,
                                w,
                                cx,
                            ));
                    if let Some(url) = reference_url(&c["personRef"]) {
                        person = person.child(div().font_weight(FontWeight::SEMIBOLD).child(link(
                            format!("ti-credits-source-{i}"),
                            twilight_ui::l(locale, "来源", "Source").into(),
                            url,
                            w,
                            cx,
                        )));
                    }
                    person = person.child(role.to_owned());
                    let target = &c["targetRef"];
                    let kind = match text(target, "kind") {
                        "work" => twilight_ui::l(locale, "作品", "Work"),
                        "recording" => twilight_ui::l(locale, "录音", "Recording"),
                        "artist" => twilight_ui::l(locale, "人物", "Artist"),
                        "release" => twilight_ui::l(locale, "具体发行", "Release"),
                        _ => twilight_ui::l(locale, "专辑作品", "Release Group"),
                    };
                    let relation_label = if locale.is_en() {
                        format!("{kind}-level")
                    } else {
                        format!("{kind}级关系")
                    };
                    let mut details = div()
                        .my(px(8.))
                        .flex()
                        .flex_wrap()
                        .text_color(p.neutral_500);
                    if text(target, "kind") == "work" {
                        details = details.child(btn(
                            &format!("work-{i}"),
                            twilight_ui::l(locale, "探索作品", "Explore Work"),
                            Action::Explore(target.clone()),
                            true,
                            w,
                            cx,
                        ));
                    }
                    if let Some(url) = reference_url(target) {
                        details = details.child(link(
                            format!("ti-credits-target-{i}"),
                            relation_label,
                            url,
                            w,
                            cx,
                        ));
                    } else {
                        details =
                            details.child(format!("{relation_label} · {}", text(target, "value")));
                    }
                    let mut suffix = String::new();
                    if !text(c, "rawRole").is_empty() {
                        suffix.push_str(&format!(" · {}", text(c, "rawRole")))
                    }
                    if !text(c, "direction").is_empty() {
                        suffix.push_str(if text(c, "direction") == "forward" {
                            twilight_ui::l(locale, " · 正向关系", " · Forward")
                        } else {
                            twilight_ui::l(locale, " · 反向关系", " · Backward")
                        });
                    }
                    for a in c["attributes"].as_array().into_iter().flatten() {
                        suffix.push_str(&format!(" · {}", text(a, "name")));
                        if !text(a, "value").is_empty() {
                            suffix.push_str(&format!(
                                "{}{}",
                                twilight_ui::l(locale, "：", ": "),
                                text(a, "value")
                            ));
                        }
                    }
                    if !text(c, "begin").is_empty() || !text(c, "end").is_empty() {
                        suffix.push_str(&format!(
                            " · {} — {}",
                            if text(c, "begin").is_empty() {
                                twilight_ui::l(locale, "起始未知", "Unknown start")
                            } else {
                                text(c, "begin")
                            },
                            if text(c, "end").is_empty() {
                                twilight_ui::l(locale, "结束未知", "Unknown end")
                            } else {
                                text(c, "end")
                            }
                        ));
                    }
                    if !text(c, "joinphrase").is_empty() {
                        if locale.is_en() {
                            suffix.push_str(&format!(
                                " · Join phrase: \"{}\"",
                                text(c, "joinphrase")
                            ));
                        } else {
                            suffix.push_str(&format!(" · 署名连接符：“{}”", text(c, "joinphrase")));
                        }
                    }
                    details = details.child(suffix);
                    let a = &c["attribution"];
                    let provider = match text(a, "provider") {
                        "musicbrainz" => twilight_ui::l(
                            locale,
                            "MusicBrainz / Wikipedia / 公共图片",
                            "MusicBrainz / Wikipedia / Public Images",
                        ),
                        "musicbrainz-wiki" | "musicbrainz-details" => "MusicBrainz / Wikipedia",
                        "public-artwork" => "Commons / Cover Art Archive",
                        "vocadb" => "VocaDB",
                        "theaudiodb" => "TheAudioDB",
                        "discogs" => "Discogs",
                        "platform.ncm" => twilight_ui::l(locale, "网易云音乐", "NetEase Cloud Music"),
                        x => x,
                    };
                    let mut attribution = div()
                        .flex()
                        .flex_wrap()
                        .text_color(p.neutral_500)
                        .line_height(px(22.4));
                    attribution = if safe_url(text(a, "url")) {
                        attribution.child(link(
                            format!("ti-credits-attribution-{i}"),
                            provider.into(),
                            text(a, "url").into(),
                            w,
                            cx,
                        ))
                    } else {
                        attribution.child(provider.to_owned())
                    };
                    if !text(a, "attribution").is_empty() && text(a, "attribution") != provider {
                        attribution = attribution.child(format!(" · {}", text(a, "attribution")));
                    }
                    if !text(a, "license").is_empty() {
                        attribution = attribution.child(" · ");
                        attribution = if safe_url(text(a, "licenseUrl")) {
                            attribution.child(link(
                                format!("ti-credits-license-{i}"),
                                text(a, "license").into(),
                                text(a, "licenseUrl").into(),
                                w,
                                cx,
                            ))
                        } else {
                            attribution.child(text(a, "license").to_owned())
                        };
                    }
                    if !text(a, "revision").is_empty() {
                        attribution = attribution.child(if locale.is_en() {
                            format!(" · Rev {}", text(a, "revision"))
                        } else {
                            format!(" · 版本 {}", text(a, "revision"))
                        });
                    }
                    list = list.child(
                        div()
                            .mb(px(16.))
                            .child(person)
                            .child(details)
                            .child(attribution),
                    );
                }
                root = root.child(list);
                let offset = n(&m.credits["offset"]);
                let total = n(&m.credits["total"]);
                if total > 20 {
                    root = root.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(btn(
                                "prev",
                                twilight_ui::l(locale, "上一页", "Previous"),
                                Action::Credits(offset.saturating_sub(20)),
                                offset > 0,
                                w,
                                cx,
                            ))
                            .child(format!(
                                "{}–{} / {total}",
                                offset + 1,
                                (offset + 20).min(total)
                            ))
                            .child(btn(
                                "next",
                                twilight_ui::l(locale, "下一页", "Next"),
                                Action::Credits(offset + 20),
                                offset + 20 < total,
                                w,
                                cx,
                            )),
                    );
                }
            }
        }
    }
    if m.review.identity.is_some() {
        let scroll = w
            .use_keyed_state("ti-identity-scroll", cx, |_, _| gpui::ScrollHandle::new())
            .read(cx)
            .clone();
        let send = send.clone();
        root = root.child(crate::album_rating::recording_identity(
            &m.review,
            Rc::new(move |i| send(Action::Review(i))),
            &scroll,
            w,
            cx,
        ));
    }
    if let Some(panel) = &host.track_exploration {
        root = root
            .child(btn(
                "exploration-close",
                twilight_ui::l(locale, "收起探索", "Close Explorer"),
                Action::CloseExploration,
                true,
                w,
                cx,
            ))
            .child(panel.clone());
    }
    audited_full("track-credits-panel", root).into_any_element()
}
