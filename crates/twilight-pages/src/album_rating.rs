//! Presentation of the concrete release's personal rating. The controller owns the
//! target list, optimistic-concurrency receipt, unsaved draft and paged history.
use crate::dialogs::{DialogsAction, DialogsActions};
use crate::local_pages::{LocalPagesAction, LocalPagesActions};
use gpui::{
    AnyElement, App, Div, FocusHandle, FontWeight, Hsla, MouseButton, Window, div, prelude::*, px,
    rgba, svg,
};
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, rc::Rc};
use twilight_ui::{ActiveLocaleState, ActiveThemeState, UiLocale, icons::prime_icon, l};
#[path = "album_preference.rs"]
mod preferences;
#[path = "album_tags.rs"]
mod tags;
pub use preferences::{AlbumPreferenceIntent, AlbumPreferenceModel};
pub use tags::{AlbumTagsModel, TagEdit, TagIntent, TagPageKind};
#[path = "release_panel.rs"]
mod release_panel;
pub(crate) use release_panel::credit_line;
pub use release_panel::{
    IdentityEditor, IdentityIntent, MetadataEditor, MetadataIntent, ReleaseIntent, ReleaseModel,
    Tab as ReleaseTab,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumPreview {
    pub project: bool,
    pub has_release: bool,
    /// (Effective album subject, concrete release group, representative physical entity.)
    pub rating_subject: Option<(String, String, String)>,
    pub album: String,
    pub entity: String,
    pub detail: Option<twilight_core::twilight_db::album_browse::metadata::Detail>,
    pub subjects: twilight_core::twilight_db::album_browse::metadata::SubjectPage,
    pub date: Option<twilight_core::twilight_db::album_browse::metadata::Fact>,
    pub expires: Option<i64>,
}
impl AlbumPreview {
    pub fn current(&self, r: Option<&AlbumRatingModel>) -> bool {
        r.is_some_and(|r| r.album_id == self.album)
            && self.expires.is_none_or(|t| {
                t > std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as i64
            })
    }
}
pub fn duration_label_for(seconds: f64, locale: UiLocale) -> Option<String> {
    if !seconds.is_finite() || seconds <= 0. {
        return None;
    }
    let n = (seconds / 60.).round() as u64;
    Some(match locale {
        UiLocale::ZhCn => {
            if n == 0 {
                "不足 1 分钟".into()
            } else if n >= 60 {
                format!("{} 小时 {} 分钟", n / 60, n % 60)
            } else {
                format!("{n} 分钟")
            }
        }
        UiLocale::EnUs => {
            if n == 0 {
                "Under 1 min".into()
            } else if n >= 60 {
                format!("{} hr {} min", n / 60, n % 60)
            } else {
                format!("{n} min")
            }
        }
    })
}
pub fn duration_label(seconds: f64) -> Option<String> {
    duration_label_for(seconds, UiLocale::ZhCn)
}
pub fn concise_album_for(
    a: &crate::local_pages::AlbumSummaryItem,
    kind: &str,
    date: Option<&str>,
    duration: Option<&str>,
    locale: UiLocale,
) -> String {
    let genres = a.genre.as_deref().map(twilight_core::twilight_db::identity::split_genre_values).unwrap_or_default();
    concise_album_with_genres_for(a, kind, date, duration, &genres, locale)
}
pub fn concise_album_with_genres_for(
    a: &crate::local_pages::AlbumSummaryItem,
    kind: &str,
    date: Option<&str>,
    duration: Option<&str>,
    genres: &[String],
    locale: UiLocale,
) -> String {
    let artist = if a.artist.is_empty() {
        l(locale, "未知歌手", "Unknown Artist")
    } else {
        a.artist.as_str()
    };
    let genres = &genres[..genres.len().min(3)];
    match locale {
        UiLocale::ZhCn => {
            let mut s = format!("《{}》由 {artist} 演绎", a.title);
            if let Some(d) = date {
                s.push_str(&format!("，发行于 {d}"))
            }
            s.push_str(&format!("。本{kind}共收录 {} 首曲目", a.track_count));
            if let Some(d) = duration {
                s.push_str(&format!("，总时长 {d}"))
            }
            if !genres.is_empty() {
                s.push_str(&format!("，流派涵盖 {}", genres.join(" / ")))
            }
            s.push('。');
            s
        }
        UiLocale::EnUs => {
            let mut s = format!("\"{}\" by {artist}", a.title);
            if let Some(d) = date {
                s.push_str(&format!(", released {d}"))
            }
            let unit = if a.track_count == 1 {
                "track"
            } else {
                "tracks"
            };
            s.push_str(&format!(
                ". This {} includes {} {unit}",
                kind.to_ascii_lowercase(),
                a.track_count
            ));
            if let Some(d) = duration {
                s.push_str(&format!(", total duration {d}"))
            }
            if !genres.is_empty() {
                s.push_str(&format!(", genres {}", genres.join(" / ")))
            }
            s.push('.');
            s
        }
    }
}
pub fn concise_album(
    a: &crate::local_pages::AlbumSummaryItem,
    kind: &str,
    date: Option<&str>,
    duration: Option<&str>,
) -> String {
    concise_album_for(a, kind, date, duration, UiLocale::ZhCn)
}
pub const PAGE_SIZE: usize = 6;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumRatingTarget {
    pub id: String,
    pub title: String,
    pub artist: String,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumRatingHistory {
    pub offset: usize,
    pub total: usize,
    pub rows: Vec<String>,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumRatingModel {
    pub album_id: String,
    pub generation: u64,
    pub targets: Vec<AlbumRatingTarget>,
    pub target_offset: usize,
    pub target_total: usize,
    pub selected_id: Option<String>,
    pub saved_steps: Option<u8>,
    #[serde(default)]
    pub shared_identity: bool,
    pub ready: bool,
    pub busy: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_draft"
    )]
    pub draft: Option<Option<u8>>,
    pub error: Option<String>,
    pub history: Option<AlbumRatingHistory>,
    #[serde(default)]
    pub preference: Option<AlbumPreferenceModel>,
    #[serde(default)]
    pub tags: Option<AlbumTagsModel>,
    #[serde(default)]
    pub detail_tags: Option<AlbumTagsModel>,
}

fn present_draft<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<u8>>, D::Error> {
    Option::<u8>::deserialize(d).map(Some)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumRatingAction {
    pub album_id: String,
    pub generation: u64,
    pub intent: AlbumRatingIntent,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlbumRatingIntent {
    ManageVersions,
    Release(u64, ReleaseIntent),
    Tags {
        detail: bool,
        generation: u64,
        intent: TagIntent,
    },
    Pick(String),
    Targets(usize),
    Set(Option<u8>),
    Draft(u8),
    SaveDraft,
    DiscardDraft,
    Refresh,
    OpenDetails,
    OpenOverview,
    OpenIntroduction,
    OpenCuration,
    MetadataPick(String),
    MetadataPage(usize),
    MetadataRetry,
    PreviewProject,
    History(Option<usize>),
    Preference {
        generation: u64,
        intent: AlbumPreferenceIntent,
    },
}

impl AlbumRatingModel {
    fn current(&self) -> Option<&AlbumRatingTarget> {
        let id = self.selected_id.as_ref()?;
        self.targets.iter().find(|target| &target.id == id)
    }
    fn editable(&self) -> bool {
        self.ready && !self.busy && self.current().is_some()
    }
    fn scope_hint_for(&self, compact: bool, locale: UiLocale) -> Option<&'static str> {
        (!compact && self.ready && self.current().is_some()).then_some(if self.shared_identity {
            l(
                locale,
                "同一已确认身份共享个人评分。",
                "Personal rating is shared across the same confirmed identity.",
            )
        } else {
            l(
                locale,
                "仅此曲库条目的个人评分。",
                "Personal rating for this library item only.",
            )
        })
    }
    #[cfg(test)]
    fn scope_hint(&self, compact: bool) -> Option<&'static str> {
        self.scope_hint_for(compact, UiLocale::ZhCn)
    }
    fn action(&self, intent: AlbumRatingIntent) -> AlbumRatingAction {
        AlbumRatingAction {
            album_id: self.album_id.clone(),
            generation: self.generation,
            intent,
        }
    }
}

fn label_for(steps: Option<u8>, locale: UiLocale) -> String {
    match steps {
        Some(s @ 1..=10) => match locale {
            UiLocale::ZhCn => format!("{} 星", f32::from(s) / 2.),
            UiLocale::EnUs => format!("{} ★", f32::from(s) / 2.),
        },
        _ => l(locale, "未评分", "Unrated").into(),
    }
}
#[cfg(test)]
fn label(steps: Option<u8>) -> String {
    label_for(steps, UiLocale::ZhCn)
}
fn key_draft(key: &str, current: Option<u8>) -> Option<u8> {
    Some(match key {
        "right" | "up" => current.unwrap_or(0).saturating_add(1).min(10),
        "left" | "down" => current.unwrap_or(2).saturating_sub(1).max(1),
        "home" => 1,
        "end" => 10,
        _ => return None,
    })
}

type SendIntent = Rc<dyn Fn(AlbumRatingIntent)>;

struct Panel<'a> {
    subject: Option<&'static str>,
    prefix: &'static str,
    model: &'a AlbumRatingModel,
    send: SendIntent,
    compact: bool,
    /// ArtistIdentityPage consumes the original IdentityReviewPanel cascade.
    /// Existing recording, album, and task callers keep their current defaults.
    source_identity: bool,
    focus_order: Option<Rc<RefCell<Vec<FocusHandle>>>>,
}

impl Panel<'_> {
    fn id(&self, key: &str) -> String {
        format!("{}{key}", self.prefix)
    }

    fn button(
        &self,
        key: &str,
        text: impl Into<String>,
        intent: AlbumRatingIntent,
        available: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let palette = &cx.global::<ActiveThemeState>().palette;
        let (line, hover) = (palette.card_border, palette.hover_bg);
        let text = text.into();
        let button = div()
            .id(self.id(key))
            .aria_label(text.clone())
            .when(available, |b| b.hover(move |s| s.bg(hover)))
            .px(px(8.))
            .py(px(3.))
            .rounded(px(6.))
            .border_1()
            .border_color(line)
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .child(text);
        self.action_button(key, button, intent, available, window, cx)
    }

    fn action_button(
        &self,
        key: &str,
        button: gpui::Stateful<Div>,
        intent: AlbumRatingIntent,
        available: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let id = self.id(key);
        let observed = id.clone();
        let colors = &cx.global::<ActiveThemeState>().palette;
        let accent = colors.primary;
        let mut button = button.role(gpui::Role::Button).accessibility_id(id.clone());
        let mut source_focus = None;
        if available {
            let fh = window
                .use_keyed_state(format!("{id}-focus"), cx, |_, cx| {
                    cx.focus_handle().tab_stop(true)
                })
                .read(cx)
                .clone();
            let on_click = self.send.clone();
            source_focus = Some(fh.clone());
            if let Some(order) = &self.focus_order {
                order.borrow_mut().push(fh.clone());
            }
            let on_key = self.send.clone();
            let key_intent = intent.clone();
            button = button
                .track_focus(&fh)
                .tab_stop(true)
                .cursor_pointer()
                .focus_visible(move |s| s.border_color(accent))
                .on_click(move |event, _, _| {
                    if !matches!(event, gpui::ClickEvent::Keyboard(_)) {
                        on_click(intent.clone());
                    }
                })
                .on_key_down(move |event, _, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        on_key(key_intent.clone());
                        cx.stop_propagation();
                    }
                });
        } else {
            button = button.opacity(0.45);
        }
        if self.source_identity {
            use crate::local_pages::artist_style as css;
            let focus = source_focus.unwrap_or_else(|| window.use_keyed_state(format!("{id}-focus"), cx,
                |_, cx| cx.focus_handle()).read(cx).clone().tab_stop(false));
            let mut node = twilight_theme::native_style::Element::new("button", &[])
                .attribute("data-v-te-identity-review", "");
            node.state.disabled = !available;
            return div().on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(observed.clone(), b, cx))
                .child(css::control(button, node, focus)).into_any_element();
        }
        div()
            .flex()
            .on_children_prepainted(move |b, _, cx| {
                twilight_ui::audit::record(observed.clone(), b, cx)
            })
            .child(button)
            .into_any_element()
    }

    fn stars(&self, window: &mut Window, cx: &mut App) -> AnyElement {
        let m = self.model;
        let set = self.send.clone();
        let draft = self.send.clone();
        rating_stars(
            self.prefix,
            &format!("{}-{:?}", m.album_id, m.selected_id),
            m.draft.unwrap_or(m.saved_steps),
            m.editable(),
            if self.compact { 20. } else { 24. },
            self.focus_order.as_ref(),
            None,
            Rc::new(move |s| set(AlbumRatingIntent::Set(Some(s)))),
            Rc::new(move |s| draft(AlbumRatingIntent::Draft(s))),
            window,
            cx,
        )
    }

    fn render(&self, window: &mut Window, cx: &mut App) -> Div {
        let locale = ActiveLocaleState::current(cx);
        let m = self.model;
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let mut root = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(if self.compact { 10. } else { 8. }))
            .text_size(px(13.))
            .text_color(p.neutral_700);
        if m.target_total > 1 {
            let mut list = div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(5.))
                .child(l(locale, "请选择具体发行", "Select release"));
            for (n, t) in m.targets.iter().enumerate() {
                let selected = m.selected_id.as_ref() == Some(&t.id);
                let b = self.button(
                    &format!("target-{n}"),
                    format!("{} · {} · {}", t.title, t.artist, t.id),
                    AlbumRatingIntent::Pick(t.id.clone()),
                    !m.busy,
                    window,
                    cx,
                );
                list = list.child(
                    div()
                        .max_w_full()
                        .when(selected, |d| d.text_color(p.primary))
                        .child(b),
                );
            }
            if m.target_total > PAGE_SIZE {
                list = list.child(
                    div()
                        .flex()
                        .gap(px(5.))
                        .child(self.button(
                            "targets-prev",
                            l(locale, "上一组评分条目", "Previous targets"),
                            AlbumRatingIntent::Targets(m.target_offset.saturating_sub(PAGE_SIZE)),
                            !m.busy && m.target_offset > 0,
                            window,
                            cx,
                        ))
                        .child(self.button(
                            "targets-next",
                            l(locale, "下一组评分条目", "Next targets"),
                            AlbumRatingIntent::Targets(m.target_offset + PAGE_SIZE),
                            !m.busy && m.target_offset + m.targets.len() < m.target_total,
                            window,
                            cx,
                        )),
                );
            }
            root = root.child(list);
        }
        let mut row = div()
            .min_w_0()
            .when(self.compact, |d| d.min_h(px(28.)))
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .w(px(if self.compact { 64. } else { 82. }))
                    .flex_shrink_0()
                    .text_size(px(12.5))
                    .text_color(p.neutral_500)
                    .child(if self.compact {
                        l(locale, "评分", "Rating")
                    } else {
                        l(locale, "具体发行评分", "Release rating")
                    }),
            );
        if m.current().is_some() && (m.ready || m.draft.is_some()) {
            let observed = self.id("saved");
            let mut editor = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(self.stars(window, cx));
            if m.ready {
                editor = editor.child(
                    div()
                        .flex()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .on_children_prepainted(move |b, _, cx| {
                            twilight_ui::audit::record(observed.clone(), b, cx)
                        })
                        .child(label_for(m.saved_steps, locale)),
                );
            }
            if self.compact && m.ready && m.saved_steps.is_some() {
                let clear_label = l(locale, "清除", "Clear");
                editor = editor.child(
                    self.action_button(
                        "clear",
                        div()
                            .id(self.id("clear"))
                            .aria_label(clear_label)
                            .when(m.editable(), |b| b.hover(move |s| s.bg(p.hover_bg)))
                            .rounded_full()
                            .px(px(8.))
                            .py(px(1.))
                            .border_1()
                            .border_color(p.card_border)
                            .text_size(px(11.5))
                            .line_height(px(18.4))
                            .text_color(p.neutral_500)
                            .child(clear_label),
                        AlbumRatingIntent::Set(None),
                        m.editable(),
                        window,
                        cx,
                    ),
                );
            }
            row = row.child(editor);
        } else {
            row = row.child(if m.busy {
                l(locale, "正在读取具体发行…", "Loading releases…")
            } else if m.error.is_some() {
                l(locale, "无法读取评分条目", "Unable to load rating targets")
            } else if m.target_total > 1 {
                l(locale, "尚未选择具体发行", "No release selected")
            } else {
                l(locale, "暂无可评分的具体发行", "No ratable release available")
            });
        }
        root = root.child(row);
        if let Some(scope) = m.scope_hint_for(self.compact, locale) {
            root = root.child(
                div()
                    .text_size(px(12.5))
                    .text_color(p.neutral_500)
                    .child(scope),
            );
        }
        if let Some(error) = &m.error {
            root = root.child(div().text_color(p.danger).child(error.clone()));
        }
        if m.error.is_some() || !self.compact {
            root = root.child(self.button(
                "refresh",
                l(locale, "重新读取评分", "Reload rating"),
                AlbumRatingIntent::Refresh,
                !m.busy,
                window,
                cx,
            ));
        }
        if !self.compact && m.current().is_some() && m.ready {
            let mut choices = div().flex().flex_wrap().items_center().gap(px(5.));
            let current = m.draft.unwrap_or(m.saved_steps);
            for step in 1..=10 {
                let choice = self.button(
                    &format!("choice-{step}"),
                    label_for(Some(step), locale),
                    AlbumRatingIntent::Draft(step),
                    m.editable(),
                    window,
                    cx,
                );
                choices = choices.child(
                    div()
                        .when(current == Some(step), |b| {
                            b.rounded(px(6.)).bg(p.primary_soft).text_color(p.primary)
                        })
                        .child(choice),
                );
            }
            root = root.child(choices);
        }
        if let Some(draft) = m.draft {
            root = root.child(format!(
                "{}{}",
                l(locale, "未保存草稿：", "Unsaved draft: "),
                if draft.is_none() {
                    l(locale, "清除评分", "Clear rating").to_string()
                } else {
                    label_for(draft, locale)
                }
            ));
        }
        if m.draft.is_some() || (!self.compact && m.ready && m.current().is_some()) {
            let mut actions = div().flex().flex_wrap().gap(px(6.)).child(self.button(
                "save",
                l(locale, "保存评分", "Save rating"),
                AlbumRatingIntent::SaveDraft,
                m.editable() && m.draft.is_some_and(|draft| draft != m.saved_steps),
                window,
                cx,
            ));
            if !self.compact {
                actions = actions.child(self.button(
                    "clear",
                    l(locale, "清除评分", "Clear rating"),
                    AlbumRatingIntent::Set(None),
                    m.editable() && m.saved_steps.is_some(),
                    window,
                    cx,
                ));
            }
            if m.draft.is_some() {
                actions = actions.child(self.button(
                    "discard",
                    l(locale, "放弃草稿", "Discard draft"),
                    AlbumRatingIntent::DiscardDraft,
                    !m.busy,
                    window,
                    cx,
                ));
            }
            root = root.child(actions);
        }
        if let Some(pref) = m
            .preference
            .as_ref()
            .filter(|p| m.current().is_some_and(|t| t.id == p.entity_id))
        {
            root = root.child(self.preference_panel(pref, window, cx));
        }
        if let Some(tags) = (if self.focus_order.is_none() {
            &m.tags
        } else {
            &m.detail_tags
        })
        .as_ref()
        .filter(|v| m.current().is_some_and(|t| t.id == v.entity_id))
        {
            root = root.child(self.tags_panel(tags, window, cx));
        }
        if !self.compact && m.current().is_some() {
            root = root.child(self.button(
                "history",
                if m.history.is_some() {
                    l(locale, "收起评分历史", "Hide rating history")
                } else {
                    l(locale, "查看评分历史", "View rating history")
                },
                AlbumRatingIntent::History(m.history.is_none().then_some(0)),
                m.editable(),
                window,
                cx,
            ));
            if let Some(h) = &m.history {
                if h.total == 0 {
                    root = root.child(l(locale, "暂无评分历史。", "No rating history yet."));
                }
                for (n, row) in h.rows.iter().enumerate() {
                    let id = self.id(&format!("history-row-{n}"));
                    root = root.child(
                        div()
                            .text_size(px(13.))
                            .on_children_prepainted(move |b, _, cx| {
                                twilight_ui::audit::record(id.clone(), b, cx)
                            })
                            .child(row.clone()),
                    );
                }
                if h.total > PAGE_SIZE {
                    root = root.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(self.button(
                                "history-prev",
                                l(locale, "上一页评分", "Previous ratings"),
                                AlbumRatingIntent::History(Some(
                                    h.offset.saturating_sub(PAGE_SIZE),
                                )),
                                m.editable() && h.offset > 0,
                                window,
                                cx,
                            ))
                            .child(format!(
                                "{}–{} / {}",
                                h.offset + 1,
                                h.offset + h.rows.len(),
                                h.total
                            ))
                            .child(self.button(
                                "history-next",
                                l(locale, "下一页评分", "Next ratings"),
                                AlbumRatingIntent::History(Some(h.offset + PAGE_SIZE)),
                                m.editable() && h.offset + h.rows.len() < h.total,
                                window,
                                cx,
                            )),
                    );
                }
            }
        }
        root
    }
}

/// Shared half-star editor. Clicking commits; arrows change only the keyboard draft.
#[allow(clippy::too_many_arguments)]
pub(crate) fn rating_stars(
    prefix: &'static str,
    scope: &str,
    current: Option<u8>,
    editable: bool,
    side: f32,
    focus_order: Option<&Rc<RefCell<Vec<FocusHandle>>>>,
    choice_buttons: Option<Div>,
    on_set: Rc<dyn Fn(u8)>,
    on_draft: Rc<dyn Fn(u8)>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let hover = window.use_keyed_state(format!("{prefix}-preview-{scope}"), cx, |_, _| None::<u8>);
    let display = hover.read(cx).filter(|_| editable).or(current).unwrap_or(0);
    let palette = cx.global::<ActiveThemeState>().palette.clone();
    let dim = palette.neutral_500.opacity(0.4);
    let mut bar = div()
        .flex()
        .items_center()
        .gap(px(4.))
        .rounded(px(4.));
    for n in 1..=5 {
        let full = n * 2;
        let half = full - 1;
        let mut unit = div().size(px(side)).relative().flex_shrink_0().child(star(
            side,
            if display >= half {
                palette.warning
            } else {
                dim
            },
            display >= full,
        ));
        if display == half {
            unit = unit.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .w(px(side / 2.))
                    .h(px(side))
                    .overflow_hidden()
                    .child(star(side, palette.warning, true)),
            );
        }
        if editable {
            let mut hits = div().absolute().inset_0().flex();
            for step in [half, full] {
                let id = format!("{prefix}step-{step}");
                let observed = id.clone();
                let hovered = hover.clone();
                let send = on_set.clone();
                hits = hits.child(
                    div()
                        .on_children_prepainted(move |b, _, cx| {
                            twilight_ui::audit::record(observed.clone(), b, cx)
                        })
                        .id(id)
                        .size_full()
                        .flex_1()
                        .min_w_0()
                        .cursor_pointer()
                        .on_hover(move |inside, _, cx| {
                            hovered.update(cx, |value, cx| {
                                let next = if *inside {
                                    Some(step)
                                } else if *value == Some(step) {
                                    None
                                } else {
                                    *value
                                };
                                if *value != next {
                                    *value = next;
                                    cx.notify();
                                }
                            })
                        })
                        .on_click(move |_, _, _| send(step))
                        .child(div().size_full()),
                );
            }
            unit = unit.child(hits);
        }
        bar = bar.child(unit);
    }

    let locale = ActiveLocaleState::current(cx);
    let has_choices = choice_buttons.is_some();
    let mut slider = match choice_buttons {
        Some(choices) => div().flex().flex_col().gap(px(10.)).px(px(12.)).py(px(10.))
            .rounded(px(10.)).border_1().border_color(palette.card_border.opacity(0.7))
            .bg(palette.neutral_500.opacity(0.06)).child(bar).child(choices),
        None => bar,
    }.id(format!("{prefix}slider"))
        .role(gpui::Role::Slider).aria_label(if has_choices {
            l(locale, "录音评分半星滑块", "Recording half-star rating slider")
        } else {
            l(locale, "发行评分半星滑块", "Release half-star rating slider")
        })
        .aria_min_numeric_value(0.5).aria_max_numeric_value(5.0).aria_numeric_value_step(0.5)
        .aria_numeric_value(f64::from(current.unwrap_or(0))/2.);
    if editable {
        let fh = window
            .use_keyed_state(format!("{prefix}slider-focus"), cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let send = on_draft.clone();
        if let Some(order) = focus_order {
            order.borrow_mut().push(fh.clone());
        }
        slider = slider
            .track_focus(&fh)
            .tab_stop(true)
            .focus_visible(move |s| {
                if has_choices {
                    s.border_2().border_color(palette.primary)
                } else { s.border_1().border_color(palette.primary) }
            })
            .on_key_down(move |e, _, cx| {
                if let Some(s) = key_draft(&e.keystroke.key, current) {
                    send(s);
                    cx.stop_propagation();
                }
            });
    }
    slider.into_any_element()
}
pub(crate) fn recording_personal(
    pref: Option<&AlbumPreferenceModel>,
    tags: Option<&AlbumTagsModel>,
    send: Rc<dyn Fn(AlbumRatingIntent)>,
    w: &mut Window,
    cx: &mut App,
) -> Div {
    let model = AlbumRatingModel::default();
    let panel = Panel {
        subject: Some("录音"),
        prefix: "ti-personal-",
        model: &model,
        send,
        compact: false,
        source_identity: false,
        focus_order: None,
    };
    let mut root = div().w_full().min_w_0().flex().flex_col().gap(px(10.));
    if let Some(pref) = pref {
        root = root.child(panel.preference_panel(pref, w, cx).mt(px(2.)));
    }
    if let Some(tags) = tags {
        root = root.child(panel.tags_panel(tags, w, cx).gap(px(2.)));
    }
    root
}
pub(crate) fn exploration_personal(
    subject: &'static str,
    pref: &AlbumPreferenceModel,
    tags: &AlbumTagsModel,
    send: SendIntent,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let model = AlbumRatingModel::default();
    let panel = Panel {
        subject: Some(subject),
        prefix: "people-personal-",
        model: &model,
        send,
        compact: false,
        source_identity: false,
        focus_order: None,
    };
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .child(panel.tags_panel(tags, window, cx))
        .child(panel.preference_panel(pref, window, cx))
}

fn star(side: f32, color: Hsla, filled: bool) -> AnyElement {
    const OUTLINE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 2l3.09 6.26L22 9.27l-5 4.87 1.18 6.88L12 17.77l-6.18 3.25L7 14.14 2 9.27l6.91-1.01L12 2z" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linejoin="round"/></svg>"#;
    const FILLED: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 2l3.09 6.26L22 9.27l-5 4.87 1.18 6.88L12 17.77l-6.18 3.25L7 14.14 2 9.27l6.91-1.01L12 2z" fill="currentColor" stroke="currentColor" stroke-width="1.75" stroke-linejoin="round"/></svg>"#;
    svg()
        .data(if filled { FILLED } else { OUTLINE })
        .size(px(side))
        .flex_shrink_0()
        .text_color(color)
        .into_any_element()
}

pub(crate) fn compact_subjects(
    model: &AlbumRatingModel,
    preview: &AlbumPreview,
    actions: &LocalPagesActions,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let scope = model.action(AlbumRatingIntent::Refresh);
    let bus = actions.clone();
    let send = Rc::new(move |intent| {
        bus.dispatch(&LocalPagesAction::AlbumRating(AlbumRatingAction {
            intent,
            ..scope.clone()
        }))
    });
    Panel {
        subject: None,
        prefix: "album-rating-",
        model,
        send,
        compact: true,
        source_identity: false,
        focus_order: None,
    }
    .subject_list(&preview.subjects, &preview.entity, None, true, window, cx)
}
impl Panel<'_> {
    fn subject_list(
        &self,
        page: &twilight_core::twilight_db::album_browse::metadata::SubjectPage,
        selected: &str,
        g: Option<u64>,
        ready: bool,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let mut list = div().flex().flex_col().gap(px(10.)).w_full().child(
            div()
                .text_size(px(12.))
                .text_color(p.neutral_500)
                .child(match locale {
                    UiLocale::ZhCn => format!(
                        "此分组包含 {} 个独立条目，选择要查看的资料。",
                        page.total
                    ),
                    UiLocale::EnUs => format!(
                        "This group contains {} distinct items. Select one to inspect metadata.",
                        page.total
                    ),
                }),
        );
        let mut grid = div()
            .grid()
            .grid_cols(if self.compact || w.viewport_size().width.as_f32() < 780. {
                1
            } else {
                2
            })
            .gap(px(8.))
            .w_full();
        for (n, item) in page.items.iter().enumerate() {
            let key = format!("meta-subject-{n}");
            let active = item.id == selected;
            let b = div()
                .id(self.id(&key))
                .flex()
                .flex_col()
                .w_full()
                .min_w_0()
                .gap(px(3.))
                .p(px(10.))
                .rounded(px(8.))
                .border_1()
                .border_color(if active { p.primary } else { p.card_border })
                .when(active, |d| d.bg(p.primary.opacity(0.08)))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(item.title.clone()),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.neutral_500)
                        .child(match locale {
                            UiLocale::ZhCn => format!(
                                "{} · {} 个音源",
                                if item.sample.is_empty() {
                                    &item.artist
                                } else {
                                    &item.sample
                                },
                                item.count
                            ),
                            UiLocale::EnUs => format!(
                                "{} · {} {}",
                                if item.sample.is_empty() {
                                    &item.artist
                                } else {
                                    &item.sample
                                },
                                item.count,
                                if item.count == 1 { "source" } else { "sources" }
                            ),
                        }),
                );
            let intent = g.map_or_else(
                || AlbumRatingIntent::MetadataPick(item.id.clone()),
                |g| AlbumRatingIntent::Release(g, ReleaseIntent::Subject(item.id.clone())),
            );
            grid = grid.child(self.action_button(&key, b, intent, ready, w, cx));
        }
        list = list.child(grid);
        if page.total > 6 {
            let nav = |i| {
                g.map_or(AlbumRatingIntent::MetadataPage(i), |g| {
                    AlbumRatingIntent::Release(g, ReleaseIntent::SubjectPage(i))
                })
            };
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(self.button(
                        "meta-subject-prev",
                        l(locale, "上一页", "Previous"),
                        nav(page.offset.saturating_sub(6)),
                        ready && page.offset > 0,
                        w,
                        cx,
                    ))
                    .child(format!(
                        "{}–{} / {}",
                        page.offset + 1,
                        page.offset + page.items.len(),
                        page.total
                    ))
                    .child(self.button(
                        "meta-subject-next",
                        l(locale, "下一页", "Next"),
                        nav(page.offset + 6),
                        ready && page.offset + page.items.len() < page.total,
                        w,
                        cx,
                    )),
            );
        }
        if selected.is_empty() {
            list = list.child(
                div()
                    .text_size(px(12.))
                    .text_color(p.neutral_500)
                    .child(l(
                        locale,
                        "请选择要查看的资料条目。",
                        "Select an item to view metadata.",
                    )),
            );
        }
        list.into_any_element()
    }
}
pub(crate) fn overview(
    model: &AlbumRatingModel,
    actions: &LocalPagesActions,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let bus = actions.clone();
    let scope = model.action(AlbumRatingIntent::Refresh);
    let send = Rc::new(move |intent| {
        bus.dispatch(&LocalPagesAction::AlbumRating(AlbumRatingAction {
            intent,
            ..scope.clone()
        }))
    });
    Panel {
        subject: None,
        prefix: "album-rating-",
        model,
        send,
        compact: true,
        source_identity: false,
        focus_order: None,
    }
    .render(window, cx)
}

/// Inline task center review owns its own scope; it never changes the album behind the popover.
pub(crate) fn task_identity(
    m: &ReleaseModel,
    archive: u64,
    bus: DialogsActions,
    order: Rc<RefCell<Vec<FocusHandle>>>,
    scroll: &gpui::ScrollHandle,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let model = AlbumRatingModel::default();
    let send = Rc::new(move |i| {
        if let AlbumRatingIntent::Release(g, a) = i {
            bus.dispatch(&DialogsAction::Archive(
                archive,
                crate::dialogs::task_archive::Action::Identity(g, a),
            ))
        }
    });
    Panel {
        subject: None,
        prefix: "tc-identity-",
        model: &model,
        send,
        compact: false,
        source_identity: false,
        focus_order: Some(order),
    }
    .identity_review(m, scroll, w, cx)
}
pub(crate) fn recording_identity(
    m: &ReleaseModel,
    send: Rc<dyn Fn(ReleaseIntent)>,
    scroll: &gpui::ScrollHandle,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    entity_identity(m, Some("录音"), "ti-identity-", false, send, scroll, w, cx)
}

/// Reuse the same comparison, candidate/history, and personal-impact controls
/// for an explicitly scoped catalog entity, without changing recording callers.
pub(crate) fn entity_identity(
    m: &ReleaseModel,
    subject: Option<&'static str>,
    prefix: &'static str,
    source_identity: bool,
    send: Rc<dyn Fn(ReleaseIntent)>,
    scroll: &gpui::ScrollHandle,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let model = AlbumRatingModel::default();
    let send = Rc::new(move |i| {
        if let AlbumRatingIntent::Release(_, a) = i {
            send(a);
        }
    });
    Panel {
        subject,
        prefix,
        model: &model,
        send,
        compact: false,
        source_identity,
        focus_order: None,
    }
    .identity_review(m, scroll, w, cx)
}
pub(crate) fn dialog(
    model: &AlbumRatingModel,
    title: &str,
    releases: &ReleaseModel,
    active: bool,
    actions: &DialogsActions,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let bus = actions.clone();
    let scope = model.action(AlbumRatingIntent::Refresh);
    let send = Rc::new(move |intent| {
        bus.dispatch(&DialogsAction::AlbumRating(AlbumRatingAction {
            intent,
            ..scope.clone()
        }))
    });
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let (close_focus, return_to, modal_focus) = window
        .use_keyed_state("album-rating-dialog-focus", cx, |window, cx| {
            let old = window.focused(cx);
            let close = cx.focus_handle();
            close.focus(window, cx);
            (close, old, cx.focus_handle())
        })
        .read(cx)
        .clone();
    let order = Rc::new(RefCell::new(vec![close_focus.clone()]));
    let width = window.viewport_size().width.as_f32();
    let narrow = width <= 640.;
    let panel = Panel {
        subject: None,
        prefix: "album-rating-detail-",
        model,
        send,
        compact: false,
        source_identity: false,
        focus_order: Some(order.clone()),
    };
    let scroll = window
        .use_keyed_state("album-dialog-reading-position", cx, |_, _| {
            gpui::ScrollHandle::new()
        })
        .read(cx)
        .clone();
    let (tabs, body) = panel.inspector(releases, title, &scroll, window, cx);
    // An asynchronous read may replace the focused button. Keep Escape and Tab inside the
    // active modal; the version manager owns focus while it covers this backdrop.
    if active
        && !modal_focus.contains_focused(window, cx)
        && !window
            .focused(cx)
            .is_some_and(|h| order.borrow().contains(&h))
    {
        close_focus.focus(window, cx);
    }
    let bus = actions.clone();
    let dismiss = move |w: &mut Window, cx: &mut App| {
        bus.dispatch(&DialogsAction::DismissModal);
        if let Some(old) = &return_to {
            old.focus(w, cx);
        }
    };
    let click = dismiss.clone();
    let enter = dismiss.clone();
    let circle = div()
        .flex()
        .on_children_prepainted(|b, _, cx| {
            twilight_ui::audit::record("album-rating-detail-close".into(), b, cx)
        })
        .child(
            div()
                .id("album-rating-detail-close")
                .track_focus(&close_focus)
                .tab_stop(true)
                .size(px(36.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(p.subtle_bg)
                .cursor_pointer()
                .hover(move |s| s.bg(p.hover_bg))
                .focus_visible(move |s| s.border_2().border_color(p.primary))
                .on_click(move |_, w, cx| click(w, cx))
                .on_key_down(move |e, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                        enter(w, cx);
                        cx.stop_propagation();
                    }
                })
                .child(prime_icon("times", px(14.), p.neutral_700)),
        );
    let sides = px(if narrow { 20. } else { 32. });
    let heading = div()
        .flex()
        .items_start()
        .justify_between()
        .gap(px(24.))
        .px(sides)
        .pt(px(if narrow { 22. } else { 28. }))
        .pb(px(20.))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(15.))
                        .text_color(p.neutral_500)
                        .child(l(ActiveLocaleState::current(cx), "专辑资料", "Album Details")),
                )
                .child(
                    div()
                        .text_size(px(if narrow { 19. } else { 23. }))
                        .line_height(px(if narrow { 25.65 } else { 31.05 }))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title.to_owned()),
                ),
        )
        .child(circle);
    let measured = window
        .use_keyed_state("album-heading-height", cx, |_, _| {
            Rc::new(std::cell::Cell::new(px(if narrow { 89. } else { 102. })))
        })
        .read(cx)
        .clone();
    let tab_y = (measured.get() + scroll.offset().y).max(px(0.));
    let viewport =
        (window.viewport_size().height.as_f32() - if narrow { 24. } else { 64. }).max(120.);
    let header = div()
        .on_children_prepainted(move |b, w, _| {
            if let Some(b) = b.first()
                && measured.replace(b.size.height) != b.size.height
            {
                w.refresh()
            }
        })
        .child(heading);
    let content = div()
        .id("album-rating-detail-content")
        .track_scroll(&scroll)
        .overflow_y_scroll()
        .max_h(px(viewport))
        .child(header)
        .child(
            div()
                .px(sides)
                .pb(sides)
                .child(div().h(px(40.)))
                .child(div().pt(px(24.)).child(body)),
        );
    let wheel = scroll.clone();
    let strip = div()
        .absolute()
        .left(sides)
        .right(sides)
        .top(tab_y)
        .occlude()
        .bg(p.card_bg)
        .on_scroll(move |ev, w, cx| {
            let mut offset = wheel.offset();
            offset.y =
                (offset.y + ev.delta.pixel_delta(px(22.)).y).clamp(-wheel.max_offset().y, px(0.));
            wheel.set_offset(offset);
            w.refresh();
            cx.stop_propagation()
        })
        .on_children_prepainted(|b, _, cx| {
            twilight_ui::audit::record("album-rating-detail-tabs".into(), b, cx)
        })
        .child(tabs);
    let card = div()
        .id("album-rating-dialog-card")
        .relative()
        .occlude()
        .flex()
        .flex_col()
        .w(px((width - if narrow { 20. } else { 48. }).clamp(1., 1040.)))
        .rounded(px(if narrow { 14. } else { 20. }))
        .border_1()
        .border_color(p.card_border)
        .bg(p.card_bg)
        .text_color(p.neutral_900)
        .shadow_xl()
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .on_children_prepainted(|b, _, cx| {
                    twilight_ui::audit::record("album-rating-detail-viewport".into(), b, cx)
                })
                .child(content),
        )
        .child(strip)
        .when(scroll.max_offset().y > px(0.), |card| {
            card.child(
                div().absolute().right_0().top_0().bottom_0().child(
                    twilight_ui::OverlayScrollbar::from_scroll_handle(
                        "album-dialog-track",
                        &scroll,
                    )
                    .active(true),
                ),
            )
        });
    div()
        .id("album-rating-dialog-overlay")
        .track_focus(&modal_focus)
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x080c148c))
        .on_key_down(move |e, w, cx| match e.keystroke.key.as_str() {
            "escape" => {
                dismiss(w, cx);
                cx.stop_propagation();
            }
            "tab" => {
                let stops = order.borrow();
                let index = w
                    .focused(cx)
                    .and_then(|current| stops.iter().position(|fh| *fh == current));
                let next = match (index, e.keystroke.modifiers.shift) {
                    (Some(i), true) => (i + stops.len() - 1) % stops.len(),
                    (Some(i), false) => (i + 1) % stops.len(),
                    (None, true) => stops.len() - 1,
                    (None, false) => 0,
                };
                stops[next].focus(w, cx);
                w.prevent_default();
                cx.stop_propagation();
            }
            _ => {}
        })
        .child(card)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_selected_physical_id_on_the_current_page_enables_editing() {
        let target = |id: &str| AlbumRatingTarget {
            id: id.into(),
            title: "Same Name".into(),
            artist: "Same Artist".into(),
        };
        let mut model = AlbumRatingModel {
            targets: vec![target("second"), target("first")],
            target_total: 2,
            ready: true,
            ..Default::default()
        };
        assert!(!model.editable());
        model.selected_id = Some("Same Name".into());
        assert!(!model.editable());
        model.selected_id = Some("first".into());
        assert!(model.editable());
        assert_eq!(model.scope_hint(false), Some("仅此曲库条目的个人评分。"));
        model.shared_identity = true;
        assert_eq!(
            model.scope_hint(false),
            Some("同一已确认身份共享个人评分。")
        );
        assert_eq!(model.scope_hint(true), None);
        model.busy = true;
        assert!(!model.editable());
        model.busy = false;
        model.ready = false;
        assert!(!model.editable());
        assert_eq!(model.scope_hint(false), None);
    }
    #[test]
    fn keyboard_edits_and_labels_keep_half_stars_and_unrated_distinct() {
        assert_eq!(key_draft("down", None), Some(1));
        assert_eq!(key_draft("up", Some(6)), Some(7));
        assert_eq!(key_draft("left", Some(1)), Some(1));
        assert_eq!(key_draft("right", Some(10)), Some(10));
        assert_eq!(key_draft("home", Some(7)), Some(1));
        assert_eq!(key_draft("end", Some(7)), Some(10));
        assert_eq!(key_draft("space", Some(7)), None);
        assert_eq!(label(Some(7)), "3.5 星");
        assert_eq!(label(Some(10)), "5 星");
        assert_eq!(label(None), "未评分");
    }
    #[test]
    fn preserved_clear_and_no_draft_are_distinct_in_the_view_projection() {
        for draft in [None, Some(None), Some(Some(7))] {
            let model = AlbumRatingModel {
                album_id: "album".into(),
                generation: 11,
                draft,
                ..Default::default()
            };
            let roundtrip: AlbumRatingModel =
                serde_json::from_value(serde_json::to_value(&model).unwrap()).unwrap();
            assert_eq!(roundtrip.draft, draft);
            let action = model.action(AlbumRatingIntent::Set(None));
            assert_eq!((action.album_id, action.generation), ("album".into(), 11));
        }
    }
}
