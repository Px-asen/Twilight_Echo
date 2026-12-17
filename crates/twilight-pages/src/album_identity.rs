use super::*;
#[path = "album_identity_source.rs"]
mod source;
use serde_json::Value;
use twilight_core::twilight_db::music_identity::{
    ExternalReference,
    review::{Choices, Decision, Impact, Origin, Preview},
};
use twilight_ui::{ActiveLocaleState, UiLocale, l};
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum IdentityIntent {
    OpenReference(ExternalReference),
    Read,
    Identify,
    UpdateMetadata,
    Menu(bool),
    Highlight(usize),
    Filter(String),
    Page(usize),
    Candidate(usize),
    Historical(i64),
    Choice(bool, String),
    Cancel,
    Commit(Decision),
    Detach,
    DetachNow,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentityEditor {
    pub entity: String,
    pub filter: String,
    pub offset: usize,
    pub menu: bool,
    pub highlight: usize,
    pub invalid: bool,
    pub saving: bool,
    pub message: String,
    pub detaching: bool,
    pub personal_stamp: Option<(i64, i64)>,
    pub preview: Option<Box<Preview>>,
    pub choices: Choices,
    pub focus_serial: u64,
    pub focus_target: String,
}
impl IdentityEditor {
    pub fn filter(&self) -> &str {
        if self.filter.is_empty() {
            "candidate"
        } else {
            &self.filter
        }
    }
    pub fn focus(&mut self, target: &str) {
        self.focus_serial += 1;
        self.focus_target = target.into();
    }
    pub fn close_comparison(&mut self) {
        self.menu = false;
        self.preview = None;
        self.detaching = false;
        self.choices = Choices::default();
    }
    pub fn can_confirm(&self) -> bool {
        self.preview.as_ref().is_some_and(|p| {
            p.can_confirm()
                && (!p.rating.as_ref().is_some_and(|i| i.conflict) || self.choices.rating.is_some())
                && (!p.preference.as_ref().is_some_and(|i| i.conflict)
                    || self.choices.preference.is_some())
        })
    }
}
fn row() -> Div {
    div().flex().flex_wrap().items_center().gap(px(10.))
}
fn col() -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .w_full()
        .gap(px(10.))
        .text_size(px(14.))
        .line_height(px(23.8))
}
fn heading(s: impl Into<String>) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(s.into())
}
fn value_label(rating: bool, v: Option<&Value>, locale: UiLocale) -> String {
    if rating {
        v.and_then(|v| v["steps"].as_i64()).map_or_else(
            || l(locale, "未评分", "Unrated").into(),
            |s| match locale {
                UiLocale::ZhCn => format!("{} 星", s as f32 / 2.),
                UiLocale::EnUs => format!("{} ★", s as f32 / 2.),
            },
        )
    } else {
        match v.and_then(|v| v["state"].as_str()) {
            Some("favorite") => l(locale, "喜欢", "Favorite"),
            Some("ban") => l(locale, "禁播", "Ban"),
            _ => l(locale, "无偏好", "None"),
        }
        .into()
    }
}
fn state_label(s: &str, locale: UiLocale) -> &str {
    match s {
        "candidate" => l(locale, "待复核", "Pending review"),
        "confirmed" => l(locale, "已确认", "Confirmed"),
        "rejected" => l(locale, "已拒绝", "Rejected"),
        "detached" => l(locale, "已解除关联", "Detached"),
        x => x,
    }
}
fn evidence_label(s: &str, locale: UiLocale) -> &str {
    match s {
        "file_native_id" => l(locale, "文件内网易云身份 ID", "Embedded NetEase identity ID"),
        "apple_file_song_id" => l(locale, "文件内 Apple Music 歌曲 ID", "Embedded Apple Music song ID"),
        "apple_file_album_id" => l(locale, "文件内 Apple Music 专辑 ID", "Embedded Apple Music album ID"),
        "apple_file_artist_id" => l(
            locale,
            "文件内 Apple Music 主艺人 ID（署名拼写一致）",
            "Embedded Apple Music primary artist ID (same credit spelling)",
        ),
        "apple_song_credit" => l(
            locale,
            "Apple Music 歌曲页署名完全一致",
            "Exact credit on the Apple Music song page",
        ),
        "ncm_song_credit" => l(
            locale,
            "网易云歌曲署名一致（歌名与时长均匹配）",
            "Same credit on matching NetEase songs (title and duration)",
        ),
        "name" => l(locale, "名称", "Name"),
        "title" => l(locale, "标题", "Title"),
        "artist_credit" => l(locale, "艺人署名", "Artist credit"),
        "artist_alias" => l(locale, "艺人别名", "Artist alias"),
        "artist_bracket_alias" => l(
            locale,
            "艺人名一致（不计名字后括号里的别名或所属团体）",
            "Artist name, apart from an alias or group in brackets after it",
        ),
        "apple_song_credit_alias" => l(
            locale,
            "Apple Music 歌曲页署名一致（不计名字后括号里的别名）",
            "Credit on the Apple Music song page, apart from an alias in brackets",
        ),
        "artist_spelling" => l(
            locale,
            "艺人名写法一致（不计标点、语序与繁简日字形）",
            "Artist name, apart from punctuation, word order or script",
        ),
        "duration" => l(locale, "时长", "Duration"),
        "isrc" => "ISRC",
        "acoustid" => l(locale, "AcoustID 音频指纹", "AcoustID audio fingerprint"),
        "track_duration" => l(locale, "曲目时长（误差不超过 2 秒）", "Track duration (within 2s)"),
        "track_title" => l(locale, "曲目标题完全一致", "Identical track title"),
        "track_position" => l(
            locale,
            "碟号、曲序与该碟曲目数一致",
            "Same disc, track number and disc track count",
        ),
        "apple_album_link" => l(
            locale,
            "MusicBrainz 发行链接到同一 Apple Music 专辑",
            "MusicBrainz release links the same Apple Music album",
        ),
        "barcode" => l(locale, "条形码", "Barcode"),
        "catalog_number" => l(locale, "目录号", "Catalog number"),
        "verified_identity" => l(locale, "已校验身份", "Verified identity"),
        "provider_native_id" => l(locale, "平台原生 ID", "Provider native ID"),
        "explicit_id" => l(locale, "明确外部 ID", "Explicit external ID"),
        "cross_reference" => l(locale, "交叉引用", "Cross-reference"),
        "complete_track_validation" => l(locale, "完整曲目校验", "Complete track validation"),
        "track_positions" => l(locale, "碟号与曲序", "Disc and track positions"),
        "full_titles" => l(locale, "完整曲名", "Full track titles"),
        "all_track_artists" => l(locale, "全部曲目艺人", "All track artists"),
        "recording_titles" => l(locale, "歌曲标题交叉核验", "Track title cross-check"),
        "raw_duration_2s" => l(
            locale,
            "原始时长（误差不超过 2 秒）",
            "Raw duration (within 2s)",
        ),
        "recording_album" => l(locale, "歌曲所属专辑", "Track album"),
        "distinct_recordings" => l(
            locale,
            "不同歌曲指向同一艺人",
            "Distinct recordings match same artist",
        ),
        "partial_album_project" => l(
            locale,
            "已导入歌曲属于该专辑作品",
            "Imported tracks belong to this album work",
        ),
        "project_track_witness" => l(locale, "专辑曲目交叉证据", "Album track cross-evidence"),
        "pressing_disambiguation" => l(locale, "具体发行区分依据", "Release disambiguation"),
        "external_references_belong_to_different_targets" => l(
            locale,
            "外部引用分属不同身份",
            "External references belong to different targets",
        ),
        "conflicting_ids_in_same_namespace" => l(
            locale,
            "同一来源存在冲突 ID",
            "Conflicting IDs from the same source",
        ),
        "history_confirmation_snapshot_unavailable" => l(
            locale,
            "此记录缺少可恢复的确认快照，请重新识别",
            "This entry lacks a recoverable confirmation snapshot; please re-identify",
        ),
        "history_target_unavailable" => l(
            locale,
            "历史身份已不可用，请重新识别",
            "Historical identity unavailable; please re-identify",
        ),
        "history_references_changed" => l(
            locale,
            "历史外部引用已变化，请重新识别",
            "Historical external references changed; please re-identify",
        ),
        _ => s,
    }
}
fn time(t: i64) -> String {
    chrono::DateTime::from_timestamp_millis(t)
        .map(|v| {
            v.with_timezone(&chrono::Local)
                .format("%Y/%-m/%-d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_default()
}
struct Controls<'p, 'a> {
    panel: &'p Panel<'a>,
    m: &'p ReleaseModel,
}
impl Controls<'_, '_> {
    fn refs(&self, section: &str, list: &[ExternalReference], w: &mut Window, cx: &mut App) -> Div {
        let locale = ActiveLocaleState::current(cx);
        let sep = l(locale, "：", ": ");
        let mut r = col().gap(px(3.));
        for (n, v) in list.iter().enumerate() {
            let mut line = row()
                .gap(px(3.))
                .child(format!("{} · {}{sep}", v.provider, v.id_type));
            if v.public_url().is_some() {
                let key = format!("identity-ref-{section}-{n}");
                let button = div()
                    .id(self.panel.id(&key))
                    .role(gpui::Role::Link)
                    .aria_label(v.value.clone())
                    .underline()
                    .text_color(cx.global::<ActiveThemeState>().palette.neutral_900)
                    .child(v.value.clone());
                line = line.child(self.panel.action_button(
                    &key,
                    button,
                    AlbumRatingIntent::Release(
                        self.m.generation,
                        ReleaseIntent::Identity(IdentityIntent::OpenReference(v.clone())),
                    ),
                    !self.m.busy,
                    w,
                    cx,
                ));
            } else {
                line = line.child(v.value.clone());
            }
            r = r.child(line)
        }
        r
    }

    #[allow(clippy::too_many_arguments)]
    fn act(
        &self,
        id: &str,
        label: &str,
        i: ReleaseIntent,
        on: bool,
        selected: bool,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let key = self.panel.id(id);
        let ed = &self.m.identity_editor;
        if on
            && matches!(
                (ed.focus_target.as_str(), id),
                ("read", "read-identity")
                    | ("detach", "identity-detach-now")
                    | ("history", "identity-history")
            )
        {
            let fh = w
                .use_keyed_state(format!("{key}-focus"), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone();
            w.use_keyed_state(format!("{key}-visit-{}", ed.focus_serial), cx, |w, cx| {
                fh.focus(w, cx);
                true
            });
        }
        let button = div()
            .id(key)
            .role(gpui::Role::Button)
            .aria_label(label.to_owned())
            .when(
                matches!(
                    i,
                    ReleaseIntent::Identity(IdentityIntent::Choice(..) | IdentityIntent::Filter(_))
                ),
                |b| {
                    b.aria_toggled(if selected {
                        gpui::Toggled::True
                    } else {
                        gpui::Toggled::False
                    })
                },
            )
            .px(px(10.))
            .py(px(6.))
            .text_size(px(14.))
            .rounded(px(6.))
            .border_1()
            .border_color(if selected { p.primary } else { p.card_border })
            .when(selected, |e| e.bg(p.hover_bg))
            .when(on, |e| e.hover(|s| s.bg(p.hover_bg)))
            .child(label.to_owned());
        self.panel.action_button(
            id,
            button,
            AlbumRatingIntent::Release(self.m.generation, i),
            on,
            w,
            cx,
        )
    }
    fn button(
        &self,
        id: &str,
        label: &str,
        a: IdentityIntent,
        on: bool,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.act(id, label, ReleaseIntent::Identity(a), on, false, w, cx)
    }
    fn filter(&self, ready: bool, w: &mut Window, cx: &mut App) -> AnyElement {
        use IdentityIntent as A;
        const OPTIONS: [&str; 3] = ["candidate", "rejected", "confirmed"];
        let e = &self.m.identity_editor;
        let id = self.panel.id("identity-filter");
        let open = e.menu;
        let selected = OPTIONS.iter().position(|s| *s == e.filter()).unwrap_or(0);
        let cursor = if open { e.highlight.min(2) } else { selected };
        let owner = w
            .use_keyed_state(format!("{id}-focus"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        if ready && let Some(order) = &self.panel.focus_order {
            order.borrow_mut().push(owner.clone());
        }
        let focus = owner.clone();
        let g = self.m.generation;
        let bus = self.panel.send.clone();
        let send = move |a| (bus)(AlbumRatingIntent::Release(g, ReleaseIntent::Identity(a)));
        let toggle = send.clone();
        let choose = send.clone();
        let outside = send.clone();
        let locale = ActiveLocaleState::current(cx);
        let select = twilight_ui::BohrSelect::new(
            gpui::SharedString::from(id),
            OPTIONS[cursor],
            OPTIONS
                .iter()
                .map(|s| twilight_ui::SelectOption::new(*s, state_label(s, locale)))
                .collect(),
        )
        .w(px(92.))
        .open(open)
        .disabled(!ready)
        .on_toggle(move |v, w, cx| {
            focus.focus(w, cx);
            toggle(A::Menu(v));
        })
        .on_select(move |v, _, _| choose(A::Filter(v.to_string())))
        .on_menu_outside(move |_, _, _| outside(A::Menu(false)));
        div()
            .id(self.panel.id("identity-select"))
            .track_focus(&owner)
            .tab_stop(ready)
            .role(gpui::Role::ComboBox)
            .aria_label(l(locale, "候选状态", "Candidate status"))
            .aria_expanded(open)
            .on_key_down(move |ev, w, cx| {
                if !ready {
                    return;
                }
                let action = match ev.keystroke.key.as_str() {
                    "escape" if open => A::Menu(false),
                    "enter" | "space" if open => A::Filter(OPTIONS[cursor].into()),
                    "enter" | "space" => A::Menu(true),
                    k @ ("up" | "down" | "home" | "end") => {
                        let next = match k {
                            "up" => cursor.saturating_sub(1),
                            "down" => (cursor + 1).min(2),
                            "home" => 0,
                            _ => 2,
                        };
                        if open {
                            A::Highlight(next)
                        } else {
                            A::Filter(OPTIONS[next].into())
                        }
                    }
                    _ => return,
                };
                send(action);
                w.prevent_default();
                cx.stop_propagation();
            })
            .child(select)
            .into_any_element()
    }
    fn impact(&self, rating: bool, i: &Impact, on: bool, w: &mut Window, cx: &mut App) -> Div {
        use IdentityIntent as A;
        let locale = ActiveLocaleState::current(cx);
        let prefix = if rating { "rating" } else { "pref" };
        let mut block = col()
            .py(px(12.))
            .border_y_1()
            .border_color(cx.global::<ActiveThemeState>().palette.card_border)
            .child(heading(if rating {
                l(locale, "个人评分影响", "Personal rating impact")
            } else {
                l(locale, "喜欢与禁播影响", "Favorite & ban impact")
            }));
        let own = value_label(rating, i.current.as_ref(), locale);
        let target = value_label(rating, i.target.as_ref(), locale);
        block = block.child(if rating {
            match locale {
                UiLocale::ZhCn => format!("当前条目：{own} · 目标身份：{target}"),
                UiLocale::EnUs => format!("Current item: {own} · Target identity: {target}"),
            }
        } else {
            match locale {
                UiLocale::ZhCn => format!(
                    "{}：{own} · 目标偏好：{target}",
                    if i.related.is_empty() {
                        "当前偏好"
                    } else {
                        "当前／关联条目偏好"
                    }
                ),
                UiLocale::EnUs => format!(
                    "{}: {own} · Target preference: {target}",
                    if i.related.is_empty() {
                        "Current preference"
                    } else {
                        "Current / related preference"
                    }
                ),
            }
        });
        if i.conflict {
            block = block.child(if rating {
                l(
                    locale,
                    "两边评分不同，确认关联前请选择。所选结果将用于目标身份及其关联条目。",
                    "Ratings differ on the two sides. Choose one before confirming; the selected value applies to the target identity and its linked items.",
                )
            } else {
                l(
                    locale,
                    "明确同一身份的条目有不同偏好，确认关联前请选择。所选结果用于目标身份及其关联条目。",
                    "Items sharing this identity have different preferences. Choose one before confirming; the selected value applies to the target identity and its linked items.",
                )
            });
            let name = if rating {
                l(locale, "评分", "rating")
            } else {
                l(locale, "偏好", "preference")
            };
            let selected = if rating {
                &self.m.identity_editor.choices.rating
            } else {
                &self.m.identity_editor.choices.preference
            };
            let mut actions = row();
            let mut opts = vec![(
                "current".to_owned(),
                match locale {
                    UiLocale::ZhCn => format!("采用当前{name}（{own}）"),
                    UiLocale::EnUs => format!("Use current {name} ({own})"),
                },
            )];
            for related in &i.related {
                let rel_val = value_label(false, Some(&related.value), locale);
                opts.push((
                    format!("related:{}", related.entity),
                    match locale {
                        UiLocale::ZhCn => format!("采用“{}”偏好（{rel_val}）", related.title),
                        UiLocale::EnUs => format!("Use \"{}\" preference ({rel_val})", related.title),
                    },
                ));
            }
            opts.extend([
                (
                    "target".into(),
                    match locale {
                        UiLocale::ZhCn => format!("采用目标{name}（{target}）"),
                        UiLocale::EnUs => format!("Use target {name} ({target})"),
                    },
                ),
                (
                    "clear".into(),
                    match locale {
                        UiLocale::ZhCn => format!("清除目标{name}"),
                        UiLocale::EnUs => format!("Clear target {name}"),
                    },
                ),
            ]);
            for (ch, label) in opts {
                let pressed = Some(&ch) == selected.as_ref();
                actions = actions.child(self.act(
                    &format!("identity-{prefix}-{ch}"),
                    &label,
                    ReleaseIntent::Identity(A::Choice(rating, ch)),
                    on,
                    pressed,
                    w,
                    cx,
                ));
            }
            block = block.child(actions)
        } else {
            block = block.child(match (rating, i.action.as_str()) {
                (true, "carry") => l(
                    locale,
                    "确认后把当前评分带入目标身份，并与同身份条目共享。",
                    "Confirming will carry the current rating to the target identity and share it with linked items.",
                ),
                (true, "share") => l(
                    locale,
                    "确认后使用目标身份已有的共享评分。",
                    "Confirming will adopt the existing shared rating on the target identity.",
                ),
                (true, _) => l(
                    locale,
                    "此次关联不改变个人评分。",
                    "This link does not change personal ratings.",
                ),
                (false, "carry") => l(
                    locale,
                    "确认后把当前／关联条目偏好带入目标身份，并与同身份条目共享。",
                    "Confirming will carry the current / related preference to the target identity and share it with linked items.",
                ),
                (false, "share") => l(
                    locale,
                    "确认后使用目标身份已有的偏好。",
                    "Confirming will adopt the existing preference on the target identity.",
                ),
                _ => l(
                    locale,
                    "此次关联不改变喜欢与禁播。",
                    "This link does not change Favorite or Ban.",
                ),
            });
        }
        if !rating {
            block = block.child(l(
                locale,
                "禁播只影响自动选曲，手动播放仍可用。",
                "Ban only affects automatic track selection; manual playback remains available.",
            ))
        }
        block
    }
    fn compare(
        &self,
        p: &Preview,
        scroll: &gpui::ScrollHandle,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        use IdentityIntent as A;
        let locale = ActiveLocaleState::current(cx);
        let e = &self.m.identity_editor;
        let ready = !self.m.busy && !self.m.blocked && !e.invalid;
        let hist = matches!(p.request.origin, Origin::History { .. });
        let anchor = w
            .use_keyed_state(self.panel.id("identity-preview-anchor"), cx, |_, _| {
                gpui::ScrollAnchor::for_handle(scroll.clone())
            })
            .read(cx)
            .clone();
        let fh = w
            .use_keyed_state(self.panel.id("identity-preview-focus"), cx, |_, cx| {
                cx.focus_handle()
            })
            .read(cx)
            .clone();
        if e.focus_target == "compare" {
            w.use_keyed_state(
                self.panel.id(&format!(
                    "identity-visit-{}-{}",
                    self.m.generation, e.focus_serial
                )),
                cx,
                |w, cx| {
                    fh.focus(w, cx);
                    anchor.scroll_to(w, cx);
                    true
                },
            );
        }
        let colors = cx.global::<ActiveThemeState>().palette.clone();
        let mut block = col()
            .py(px(if hist { 12. } else { 16. }))
            .border_y_1()
            .border_color(colors.card_border)
            .id(self.panel.id("identity-preview"))
            .relative()
            .child(
                div()
                    .id(self.panel.id("identity-reading-anchor"))
                    .absolute()
                    .top(px(-40.))
                    .left_0()
                    .size(px(1.))
                    .anchor_scroll(Some(anchor)),
            )
            .track_focus(&fh)
            .focus_visible(|s| s.border_2().border_color(colors.primary))
            .aria_label(if hist {
                l(
                    locale,
                    "历史与当前关联比较",
                    "Compare historical and current link",
                )
            } else {
                l(
                    locale,
                    "候选与当前关联比较",
                    "Compare candidate and current link",
                )
            });
        if let Origin::History { seq, .. } = p.request.origin {
            let t = self
                .m
                .history
                .as_ref()
                .and_then(|h| h.items.iter().find(|i| i.seq == seq))
                .map(|v| time(v.changed_at))
                .unwrap_or_default();
            block = block
                .child(match locale {
                    UiLocale::ZhCn => format!("历史确认 #{seq} · {t}"),
                    UiLocale::EnUs => format!("Historical confirmation #{seq} · {t}"),
                })
                .child(heading(l(locale, "当前关联", "Current link")));
            if p.current
                .link
                .as_ref()
                .is_none_or(|l| l.state != "confirmed")
            {
                block = block.child(l(
                    locale,
                    "当前未关联外部身份",
                    "No external identity linked right now",
                ))
            }
            block = block
                .child(self.refs("compare-current", &p.current.references, w, cx))
                .child(heading(l(locale, "恢复后的关联", "Restored link")))
                .child(self.refs("compare-proposed", &p.references, w, cx));
        } else {
            block = block.child(heading(p.evidence["name"].as_str().unwrap_or("")));
            if let Some(s) = p.evidence["summary"].as_str() {
                block = block.child(s.to_owned())
            }
            block = block.child(self.refs("compare-proposed", &p.references, w, cx));
            let ev = &p.evidence["evidence"];
            let ev_sep = l(locale, "、", ", ");
            for (k, heading_label) in [
                ("matches", l(locale, "相符依据", "Matching evidence")),
                ("missing", l(locale, "缺少依据", "Missing evidence")),
                ("conflicts", l(locale, "候选矛盾", "Conflicts")),
            ] {
                if let Some(list) = ev[k].as_array().filter(|x| !x.is_empty()) {
                    block = block.child(
                        col().gap(px(0.)).child(heading(heading_label)).child(
                            list.iter()
                                .filter_map(Value::as_str)
                                .map(|item| evidence_label(item, locale))
                                .collect::<Vec<_>>()
                                .join(ev_sep),
                        ),
                    )
                }
            }
            if let Some(s) = ev["provenance"].as_str() {
                block = block.child(
                    col()
                        .gap(px(0.))
                        .child(heading(l(locale, "证据来源", "Evidence provenance")))
                        .child(s.to_owned()),
                )
            }
            if ev["incomplete"] == true {
                block = block.child(l(
                    locale,
                    "来源结果或判断依据不完整，请结合当前音源核对。",
                    "Source results or evidence are incomplete. Verify against your current source.",
                ))
            }
        }
        if p.stale {
            block = block.child(if hist {
                l(
                    locale,
                    "此历史依据或来源已变化，请联网重新识别后复核。",
                    "Historical evidence or source changed. Re-identify online before reviewing.",
                )
            } else {
                l(
                    locale,
                    "候选依据已过期，请联网重新识别后再复核。",
                    "Candidate evidence expired. Re-identify online before reviewing.",
                )
            })
        }
        for c in &p.conflicts {
            block = block.child(evidence_label(c, locale).to_owned())
        }
        if hist {
            block = block.child(if p.action == "keep" {
                l(
                    locale,
                    "当前已使用此身份，无需恢复。",
                    "This identity is already active; no restore needed.",
                )
            } else {
                l(
                    locale,
                    "确认后按此身份重新读取自动资料；手动内容与播放来源保留。",
                    "Confirming reloads automatic metadata for this identity while preserving manual edits and playback sources.",
                )
            })
        } else if p.action == "replace" {
            block = block.child(l(
                locale,
                "“确认替换关联”会替换上方当前身份；介绍、图片和人员信息会按新身份重新读取。",
                "\"Confirm replace link\" replaces the current identity above; introductions, artwork, and credits will reload for the new identity.",
            ))
        }
        if p.attach {
            block = block.child(l(
                locale,
                "若确认这是同一人物或同一具体发行，可补充网易云引用而不替换原身份。补充后，共享此身份的曲库条目均可使用网易云兜底资料。",
                "If this is the same artist or release, you can attach the NetEase reference without replacing the current identity. Linked library items can then use NetEase fallback metadata.",
            ))
        }
        if !hist && p.evidence["suppressed"] == true {
            block = block.child(l(
                locale,
                "此身份曾被拒绝或解除；手动确认会允许再次关联。",
                "This identity was previously rejected or detached; manual confirmation allows linking again.",
            ))
        }
        if let Some(i) = &p.rating {
            block = block.child(self.impact(true, i, ready, w, cx))
        }
        if let Some(i) = &p.preference {
            block = block.child(self.impact(false, i, ready, w, cx))
        }
        let mut buttons = row();
        if p.attach {
            buttons = buttons.child(self.button(
                "identity-attach",
                l(
                    locale,
                    "确认同一身份，补充网易云引用",
                    "Confirm same identity & attach NetEase ref",
                ),
                A::Commit(Decision::Attach),
                ready,
                w,
                cx,
            ))
        }
        buttons = buttons.child(self.button(
            "identity-confirm",
            if hist {
                l(locale, "确认恢复此关联", "Confirm restore link")
            } else if p.action == "replace" {
                l(locale, "确认替换关联", "Confirm replace link")
            } else {
                l(locale, "确认关联", "Confirm link")
            },
            A::Commit(Decision::Confirm),
            ready && e.can_confirm(),
            w,
            cx,
        ));
        if !hist {
            buttons = buttons.child(self.button(
                "identity-reject",
                l(locale, "拒绝此候选", "Reject candidate"),
                A::Commit(Decision::Reject),
                ready && p.can_reject(),
                w,
                cx,
            ))
        }
        block
            .child(buttons.child(self.button(
                "identity-cancel",
                if hist {
                    l(locale, "取消恢复", "Cancel restore")
                } else {
                    l(locale, "取消复核", "Cancel review")
                },
                A::Cancel,
                ready,
                w,
                cx,
            )))
            .into_any_element()
    }
}
impl Panel<'_> {
    pub(super) fn update_controls(
        &self,
        m: &ReleaseModel,
        v: &Value,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let ui = Controls { panel: self, m };
        let available = v["providers"].as_array().is_some_and(|a| !a.is_empty());
        let action = row().gap(px(4.)).child(ui.button(
            "metadata-update",
            l(locale, "更新资料", "Update metadata"),
            IdentityIntent::UpdateMetadata,
            available && !m.busy && !m.blocked,
            w,
            cx,
        ));
        let action = if m.update_notice.is_empty() {
            action
        } else {
            action.child(
                div()
                    .id(self.id("metadata-update-status"))
                    .role(gpui::Role::Status)
                    .child(m.update_notice.clone()),
            )
        };
        let mut body = col().gap_0().line_height(px(23.1)).child(action);
        if let Some(e) = (!m.update_error.is_empty())
            .then_some(m.update_error.as_str())
            .or_else(|| v["error"].as_str().filter(|s| !s.is_empty()))
        {
            body = body.child(
                div()
                    .id(self.id("metadata-update-error"))
                    .role(gpui::Role::Alert)
                    .child(e.to_owned()),
            );
        } else if !available {
            body = body.child(div().mt(px(4.)).child(
                if v["references"].as_u64().unwrap_or(0) > 0 {
                    l(
                        locale,
                        "当前资料源不可用，请在音乐库资料设置中查看原因。",
                        "Current metadata sources are unavailable. Check Library Metadata Settings for details.",
                    )
                } else {
                    l(
                        locale,
                        "当前身份尚无可用的资料源 ID，请先在身份复核中关联资料源。",
                        "No metadata source ID is linked to this identity yet. Link a source in Identity Review first.",
                    )
                },
            ));
        }
        if let Some(jobs) = v["jobs"].as_array() {
            for j in jobs {
                if let Some(label) = j["label"].as_str() {
                    body = body.child(div().pl(px(4.)).child(format!("•  {label}")));
                }
            }
        }
        body.into_any_element()
    }
    pub(in crate::album_rating) fn identity_review(
        &self,
        m: &ReleaseModel,
        scroll: &gpui::ScrollHandle,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        if self.source_identity { return self.source_identity_review(m, scroll, w, cx); }
        use IdentityIntent as A;
        let locale = ActiveLocaleState::current(cx);
        let ui = Controls { panel: self, m };
        let e = &m.identity_editor;
        let d = m.identity.as_ref().unwrap();
        let active = !m.busy && !m.blocked;
        let ready = active && !e.invalid;
        let border = cx.global::<ActiveThemeState>().palette.card_border;
        let mut body = col()
            .text_color(cx.global::<ActiveThemeState>().palette.neutral_900)
            .pt(px(16.))
            .border_t_1()
            .border_color(border)
            .child(
                row()
                    .justify_between()
                    .child(heading(
                        m.review_title.as_deref().unwrap_or(l(
                            locale,
                            "身份与候选复核",
                            "Identity & Candidate Review",
                        )),
                    ))
                    .child(ui.button(
                        "read-identity",
                        l(locale, "读取最新身份", "Reload identity"),
                        A::Read,
                        active,
                        w,
                        cx,
                    )),
            );
        let invalid_notice = l(
            locale,
            "身份、评分、偏好或曲库已变化，请读取最新身份后再复核。",
            "Identity, rating, preference, or library changed. Reload the latest identity before reviewing.",
        );
        if !e.message.is_empty()
            && (!e.invalid
                || (e.message != invalid_notice
                    && e.message != "身份、评分、偏好或曲库已变化，请读取最新身份后再复核。"))
        {
            body = body.child(e.message.clone());
        }
        if e.saving {
            body = body.child(l(
                locale,
                "正在提交并核对结果…",
                "Submitting and verifying…",
            ));
        }
        if e.invalid {
            body = body.child(invalid_notice);
        } else {
            let kind = match d.kind.as_str() {
                "artist" => l(locale, "人物", "Artist"),
                "recording" => l(locale, "录音", "Recording"),
                "release" => l(locale, "具体发行", "Release"),
                _ => l(locale, "专辑作品", "Album work"),
            };
            let linked = d.link.as_ref().is_some_and(|l| l.state == "confirmed");
            let status = match &d.link {
                Some(lk)
                    if linked
                        && lk
                            .confirmation
                            .as_ref()
                            .is_some_and(|c| c.mode == "automatic") =>
                {
                    l(locale, "已自动确认", "Auto-confirmed")
                }
                Some(lk) if linked || lk.state == "detached" => state_label(&lk.state, locale),
                _ => l(locale, "尚未确认", "Unconfirmed"),
            };
            body = body.child(format!("{kind} · {status}"));
            if !d.references.is_empty() {
                body = body.child(ui.refs("current", &d.references, w, cx));
            }
            if !linked {
                body = body.child(if m.candidates.as_ref().is_some_and(|c| c.total > 0) {
                    l(
                        locale,
                        "已找到候选，但名称相同不足以自动确认。请核对人物、曲目与外部引用，再选择“复核此候选”。",
                        "Candidates found, but matching names alone are not enough to auto-confirm. Check artists, tracks, and external references, then select \"Review candidate\".",
                    )
                } else {
                    l(
                        locale,
                        "尚无已保存候选。可先联网重新识别；若资料源仍未收录，请使用手动图片和介绍。",
                        "No saved candidates yet. Try identifying online; if unavailable from sources, use manual artwork and introduction.",
                    )
                });
            }
            let mut actions = row().child(ui.button(
                "identity-online",
                l(locale, "联网重新识别", "Identify online"),
                A::Identify,
                ready,
                w,
                cx,
            ));
            if linked {
                actions = actions.child(ui.button(
                    "identity-detach",
                    l(locale, "解除关联", "Detach link"),
                    A::Detach,
                    ready,
                    w,
                    cx,
                ));
            }
            actions = actions.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(l(locale, "候选状态", "Candidate status"))
                    .child(ui.filter(ready, w, cx)),
            );
            body = body.child(actions);
            if e.detaching {
                body = body.child(l(
                    locale,
                    "解除后不再使用此身份的自动资料，也不会再次自动关联到它；手动介绍和原播放来源保留。",
                    "Detaching stops using automatic metadata for this identity and prevents automatic re-linking; manual introductions and playback sources are kept.",
                ));
                if matches!(d.kind.as_str(), "release" | "recording") {
                    body = body
                        .child(l(
                            locale,
                            "若此前共享个人评分，解除后恢复此曲库条目关联前的原评分；关联期间写入的共享评分留在原身份，不会复制到此条目。",
                            "If personal rating was shared, detaching restores this item's prior rating; shared ratings written while linked remain on the original identity.",
                        ))
                        .child(l(
                            locale,
                            "解除后恢复此条目关联前的喜欢或禁播；关联期间写入的共享偏好留在原身份，不会复制到此条目。",
                            "Detaching restores this item's prior Favorite/Ban state; shared preferences written while linked remain on the original identity.",
                        ))
                } else if d.kind.as_str() == "artist" {
                    body = body.child(l(
                        locale,
                        "解除后此条目不再沿用原艺人身份的喜欢与禁播；共享偏好仍保留在原身份。",
                        "Detaching stops inheriting Favorite/Ban from this artist identity; shared preferences remain on the original identity.",
                    ))
                }
                body = body.child(
                    row()
                        .child(ui.button(
                            "identity-detach-now",
                            l(locale, "确认解除关联", "Confirm detach"),
                            A::DetachNow,
                            ready,
                            w,
                            cx,
                        ))
                        .child(ui.button(
                            "identity-detach-cancel",
                            l(locale, "取消", "Cancel"),
                            A::Cancel,
                            ready,
                            w,
                            cx,
                        )),
                );
            }
            if let Some(c) = &m.candidates {
                if c.items.is_empty() {
                    body = body.child(l(
                        locale,
                        "此状态下暂无已保存候选。",
                        "No saved candidates in this state.",
                    ));
                }
                for (n, v) in c.items.iter().enumerate() {
                    let mut item = col().py(px(10.)).border_b_1().border_color(border).child(
                        row()
                            .child(heading(v["name"].as_str().unwrap_or("")))
                            .child(v["provider"].as_str().unwrap_or("").to_owned())
                            .child(div().ml_auto().child(ui.button(
                                &format!("identity-candidate-{n}"),
                                l(locale, "复核此候选", "Review candidate"),
                                A::Candidate(n),
                                ready,
                                w,
                                cx,
                            ))),
                    );
                    if let Some(s) = v["summary"].as_str() {
                        item = item.child(s.to_owned())
                    }
                    body = body.child(item)
                }
                if c.total > 6 {
                    body = body.child(
                        row()
                            .child(ui.button(
                                "identity-candidates-prev",
                                l(locale, "上一页候选", "Previous candidates"),
                                A::Page(e.offset.saturating_sub(6)),
                                ready && e.offset > 0,
                                w,
                                cx,
                            ))
                            .child(format!(
                                "{}–{} / {}",
                                e.offset + 1,
                                e.offset + c.items.len(),
                                c.total
                            ))
                            .child(ui.button(
                                "identity-candidates-next",
                                l(locale, "下一页候选", "Next candidates"),
                                A::Page(e.offset + 6),
                                ready && e.offset + c.items.len() < c.total,
                                w,
                                cx,
                            )),
                    )
                }
            }
            if let Some(p) = &e.preview
                && matches!(p.request.origin, Origin::Candidate { .. })
            {
                body = body.child(ui.compare(p, scroll, w, cx))
            }
        }
        let mut history = col().pt(px(12.)).border_t_1().border_color(border);
        let mut toolbar = row().child(ui.act(
            "identity-history",
            if m.history.is_some() {
                l(locale, "收起关联历史", "Hide link history")
            } else {
                l(locale, "查看关联历史", "View link history")
            },
            ReleaseIntent::History(if m.history.is_some() { None } else { Some(0) }),
            active,
            false,
            w,
            cx,
        ));
        if let Some(h) = &m.history {
            toolbar = toolbar.child(ui.act(
                "identity-reload-history",
                l(locale, "重新读取历史", "Reload history"),
                ReleaseIntent::History(Some(h.offset)),
                active,
                false,
                w,
                cx,
            ))
        }
        history = history.child(toolbar);
        if let Some(h) = &m.history {
            if h.total == 0 {
                history = history.child(l(
                    locale,
                    "暂无已保存的关联历史。",
                    "No saved link history yet.",
                ))
            }
            for item in &h.items {
                let mut line = row()
                    .child(heading(format!(
                        "{}{}",
                        match item.state.as_str() {
                            "detached" => l(locale, "解除关联", "Detached"),
                            "confirmed" => l(locale, "确认关联", "Confirmed"),
                            "rejected" => l(locale, "拒绝候选", "Rejected"),
                            "replaced" => l(locale, "被替换", "Replaced"),
                            s => s,
                        },
                        if item.name.is_empty() {
                            String::new()
                        } else {
                            format!(" · {}", item.name)
                        }
                    )))
                    .child(time(item.changed_at));
                if item.has_snapshot {
                    line = line.child(ui.button(
                        &format!("identity-restore-{}", item.seq),
                        l(locale, "比较并恢复", "Compare & restore"),
                        A::Historical(item.seq),
                        ready,
                        w,
                        cx,
                    ))
                }
                history = history.child(line);
                if let Some(seq) = item.restored_from {
                    history = history.child(match locale {
                        UiLocale::ZhCn => format!("恢复自历史记录 #{seq}"),
                        UiLocale::EnUs => format!("Restored from history #{seq}"),
                    });
                }
                if !item.references.is_empty() {
                    history = history.child(ui.refs(
                        &format!("history-{}", item.seq),
                        &item.references,
                        w,
                        cx,
                    ))
                }
            }
            if h.total > 6 {
                history = history.child(
                    row()
                        .child(ui.act(
                            "identity-prev",
                            l(locale, "上一页历史", "Previous history"),
                            ReleaseIntent::History(Some(h.offset.saturating_sub(6))),
                            active && h.offset > 0,
                            false,
                            w,
                            cx,
                        ))
                        .child(format!(
                            "{}–{} / {}",
                            h.offset + 1,
                            h.offset + h.items.len(),
                            h.total
                        ))
                        .child(ui.act(
                            "identity-next",
                            l(locale, "下一页历史", "Next history"),
                            ReleaseIntent::History(Some(h.offset + 6)),
                            active && h.offset + h.items.len() < h.total,
                            false,
                            w,
                            cx,
                        )),
                )
            }
            if !e.invalid
                && let Some(p) = &e.preview
                && matches!(p.request.origin, Origin::History { .. })
            {
                history = history.child(ui.compare(p, scroll, w, cx))
            }
        }
        body.child(history).into_any_element()
    }
}
