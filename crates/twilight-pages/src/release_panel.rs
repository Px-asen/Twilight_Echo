use super::*;
use twilight_core::twilight_db::album_browse::metadata::{Detail, Edit};
use twilight_ui::{ActiveLocaleState, UiLocale, l};
#[path = "album_prose.rs"]
mod prose;
pub(crate) use prose::credit_line;
#[path = "album_identity.rs"]
mod identity_view;
pub use identity_view::{IdentityEditor, IdentityIntent};
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MetadataIntent {
    Begin(Edit),
    Text(String),
    Language(String),
    Languages(bool),
    Providers(bool),
    PickArtwork,
    Review,
    Submit,
    Cancel,
    Expand(bool),
    Link(String),
    Refresh,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetadataEditor {
    pub edit: Option<Edit>,
    pub entity: String,
    pub revision: i64,
    pub display_language: String,
    pub saving: bool,
    pub reading: bool,
    pub review: bool,
    pub error: String,
    pub notice: String,
    pub languages: bool,
    pub providers: bool,
    pub expanded: bool,
    pub focus_serial: u64,
    pub return_focus: bool,
    pub return_to_artwork: bool,
}
impl MetadataEditor {
    pub fn valid(&self) -> bool {
        use twilight_core::twilight_db::personal_artwork::ArtworkEdit;
        !self.reading && !matches!(self.edit,Some(Edit::Artwork(ArtworkEdit::Value(None)))) && self.edit.as_ref().is_some_and(|e|!matches!(e,Edit::Value{value,..} if value.trim().is_empty() || value.contains('\0') || value.encode_utf16().count()>20000))
    }
}
use twilight_core::{
    hub::ReleasePlayback,
    twilight_db::{
        album_browse::{Releases, Sources},
        music_identity::{CandidatePage, IdentityDetail, IdentityHistoryPage},
    },
};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tab {
    Overview,
    #[default]
    Sources,
    Curation,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReleaseIntent {
    Tab(Tab),
    Layer(bool),
    Refresh,
    ReleasePage(usize),
    Pick(String),
    SourcePage(usize),
    OrderMenu(bool),
    Order(String),
    Play(String, bool),
    Cancel,
    Attempts,
    Review(String),
    CloseReview,
    Subject(String),
    SubjectPage(usize),
    Metadata(MetadataIntent),
    Identity(IdentityIntent),
    History(Option<usize>),
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReleaseModel {
    pub generation: u64,
    pub tab: Tab,
    pub project_layer: bool,
    pub parent: String,
    pub layer_state: String,
    pub release_offset: usize,
    pub scope_entity: String,
    pub busy: bool,
    pub blocked: bool,
    pub error: String,
    pub page: Option<Releases>,
    pub sources: Option<Sources>,
    pub playing: Option<String>,
    pub result: Option<ReleasePlayback>,
    pub notice: String,
    pub order: String,
    pub order_open: bool,
    pub attempts: bool,
    pub identity: Option<IdentityDetail>,
    pub review_title: Option<String>,
    pub candidates: Option<CandidatePage>,
    pub history: Option<IdentityHistoryPage>,
    pub identity_editor: IdentityEditor,
    pub metadata: Option<Detail>,
    pub requested_metadata: Option<serde_json::Value>,
    pub update_notice: String,
    pub update_error: String,
    pub task_revision: i64,
    pub subjects: twilight_core::twilight_db::album_browse::metadata::SubjectPage,
    pub subject_token: Option<twilight_core::twilight_db::album_browse::Token>,
    pub editor: MetadataEditor,
    pub source_editor: MetadataEditor,
    pub artwork_mode: Option<String>,
    pub summary: String,
    pub album_type: String,
    pub duration: String,
    pub format: String,
}
impl Panel<'_> {
    pub(super) fn inspector(
        &self,
        m: &ReleaseModel,
        title: &str,
        scroll: &gpui::ScrollHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> (AnyElement, AnyElement) {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let line = p.card_border;
        let muted = p.neutral_500;
        let ink = p.neutral_900;
        let accent = p.primary;
        let row = || div().flex().flex_wrap().items_center().gap(px(8.));
        let col = || div().flex().flex_col().gap(px(8.));
        let small = |s: String| {
            div()
                .text_size(px(12.))
                .line_height(px(17.))
                .text_color(muted)
                .child(s)
        };
        let head = |s: String| {
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ink)
                .child(s)
        };
        let idle = !m.busy && m.playing.is_none();
        let ready = idle && !m.blocked;
        let intent = |i| AlbumRatingIntent::Release(m.generation, i);
        let btn =
            |id: &str, label: String, i: ReleaseIntent, on: bool, w: &mut Window, cx: &mut App| {
                self.button(id, label, intent(i), on, w, cx)
            };
        let mut tabs = row()
            .id(self.id("metadata-tabs"))
            .role(gpui::Role::TabList)
            .gap(px(26.))
            .border_b_1()
            .border_color(line);
        let entries = [
            (Tab::Overview, "overview", l(locale, "专辑资料", "Album Details")),
            (Tab::Sources, "sources", l(locale, "发行与音源", "Releases & Sources")),
            (Tab::Curation, "curation", l(locale, "身份与整理", "Identity & Curation")),
        ]
        .into_iter()
        .filter(|(t, _, _)| {
            *t != Tab::Sources || !m.parent.is_empty() || m.busy && m.tab == Tab::Sources
        })
        .map(|(tab, id, label)| {
            let id = self.id(&format!("source-tab-{id}"));
            let fh = window
                .use_keyed_state(format!("{id}-focus"), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone();
            (tab, id, label, fh)
        })
        .collect::<Vec<_>>();
        let previous = window.use_keyed_state("metadata-active-tab", cx, |_, _| m.tab);
        let moved = *previous.read(cx) != m.tab;
        if moved {
            previous.update(cx, |t, _| *t = m.tab);
        }
        let stops = Rc::new(
            entries
                .iter()
                .map(|(t, _, _, f)| (*t, f.clone()))
                .collect::<Vec<_>>(),
        );
        for (n, (tab, id, label, fh)) in entries.into_iter().enumerate() {
            let selected = tab == m.tab;
            if selected && moved {
                fh.focus(window, cx)
            }
            let click_focus = fh.clone();
            let g = m.generation;
            let click = self.send.clone();
            let keys = click.clone();
            if selected && let Some(order) = &self.focus_order {
                order.borrow_mut().push(fh.clone())
            }
            let keyboard = stops.clone();
            let observed = id.clone();
            tabs = tabs.child(
                div()
                    .flex()
                    .on_children_prepainted(move |b, _, cx| {
                        twilight_ui::audit::record(observed.clone(), b, cx)
                    })
                    .child(
                        div()
                            .id(id.clone())
                            .role(gpui::Role::Tab)
                            .accessibility_id(id)
                            .aria_label(label)
                            .aria_selected(selected)
                            .track_focus(&fh)
                            .tab_stop(selected)
                            .cursor_pointer()
                            .py(px(10.))
                            .px(px(3.))
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .border_b_2()
                            .border_color(if selected {
                                accent
                            } else {
                                gpui::transparent_black()
                            })
                            .text_color(if selected { ink } else { muted })
                            .on_click(move |_, w, cx| {
                                click_focus.focus(w, cx);
                                click(AlbumRatingIntent::Release(g, ReleaseIntent::Tab(tab)))
                            })
                            .on_key_down(move |e, w, cx| {
                                let len = keyboard.len();
                                let next = match e.keystroke.key.as_str() {
                                    "right" => (n + 1) % len,
                                    "left" => (n + len - 1) % len,
                                    "home" => 0,
                                    "end" => len - 1,
                                    "space" | "enter" => n,
                                    _ => return,
                                };
                                keyboard[next].1.focus(w, cx);
                                keys(AlbumRatingIntent::Release(
                                    g,
                                    ReleaseIntent::Tab(keyboard[next].0),
                                ));
                                w.prevent_default();
                                cx.stop_propagation();
                            })
                            .child(label),
                    ),
            );
        }
        let tier = if m.project_layer {
            l(locale, "专辑作品", "Album work")
        } else {
            l(locale, "具体发行", "Release")
        };
        let layer_confirmed = m.layer_state == "confirmed";
        let layer = row()
            .justify_between()
            .child(
                row()
                    .child(head(
                        if m.project_layer {
                            l(locale, "专辑作品资料", "Album work metadata")
                        } else {
                            l(locale, "发行资料", "Release metadata")
                        }
                        .into(),
                    ))
                    .child(small(if m.layer_state == "detached" {
                        l(locale, "身份已解除", "Identity detached").into()
                    } else if layer_confirmed {
                        if m.project_layer {
                            l(locale, "项目身份已确认", "Work identity confirmed").into()
                        } else {
                            l(locale, "发行身份已确认", "Release identity confirmed").into()
                        }
                    } else {
                        match locale {
                            UiLocale::ZhCn => format!("{tier}待确认"),
                            UiLocale::EnUs => format!("{tier} pending confirmation"),
                        }
                    }))
                    .child(btn(
                        "layer-release",
                        l(locale, "具体发行", "Release").into(),
                        ReleaseIntent::Layer(false),
                        !m.busy,
                        window,
                        cx,
                    ))
                    .child(btn(
                        "layer-project",
                        l(locale, "专辑作品", "Album work").into(),
                        ReleaseIntent::Layer(true),
                        !m.busy,
                        window,
                        cx,
                    )),
            )
            .when(m.tab != Tab::Overview, |d| {
                d.child(btn(
                    "scope-refresh",
                    l(locale, "重新读取", "Reload").into(),
                    ReleaseIntent::Refresh,
                    idle,
                    window,
                    cx,
                ))
            });
        let mut body = col().gap(px(24.));
        let mut layer = Some(layer);
        if m.tab != Tab::Overview {
            body = body.child(layer.take().unwrap());
        }
        if !m.error.is_empty() {
            body = body.child(row().child(small(m.error.clone())).child(btn(
                "retry-sources",
                l(locale, "重新读取版本", "Reload versions").into(),
                ReleaseIntent::Refresh,
                idle,
                window,
                cx,
            )))
        }
        if m.busy {
            body = body.child(small(
                l(locale, "正在读取专辑发行…", "Loading album releases…").into(),
            ))
        }
        if m.subjects.total > 1 && m.tab != Tab::Overview {
            body = body.child(self.subject_list(
                &m.subjects,
                &m.scope_entity,
                Some(m.generation),
                ready,
                window,
                cx,
            ));
        }
        if m.tab == Tab::Sources && !m.parent.is_empty() {
            let mut box_ = col()
                .gap(px(14.))
                .mt(px(12.))
                .p(px(20.))
                .rounded(px(12.))
                .border_1()
                .border_color(line);
            box_ = box_.child(
                row()
                    .justify_between()
                    .pb(px(12.))
                    .border_b_1()
                    .border_color(line)
                    .child(
                        col()
                            .child(head(l(locale, "发行与音源", "Releases & Sources").into()))
                            .child(small(
                                l(
                                    locale,
                                    "具体发行与人工播放版本分开显示。",
                                    "Concrete releases and manual playback versions are shown separately.",
                                )
                                .into(),
                            )),
                    )
                    .child(
                        row()
                            .child(btn(
                                "version-refresh",
                                l(locale, "重新读取版本", "Reload versions").into(),
                                ReleaseIntent::Refresh,
                                idle,
                                window,
                                cx,
                            ))
                            .child(self.button(
                                "manage-versions",
                                l(locale, "管理播放版本关系", "Manage playback versions"),
                                AlbumRatingIntent::ManageVersions,
                                idle,
                                window,
                                cx,
                            )),
                    ),
            );
            if let Some(page) = &m.page {
                let mut project = col()
                    .p(px(14.))
                    .border_1()
                    .border_color(line)
                    .relative()
                    .overflow_hidden()
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .bottom_0()
                            .w(px(4.))
                            .bg(accent),
                    )
                    .rounded(px(8.))
                    .bg(accent.opacity(0.035))
                    .child(
                        row().child(
                            div()
                                .rounded_full()
                                .px(px(8.))
                                .py(px(2.))
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .bg(accent.opacity(0.12))
                                .child(l(locale, "专辑项目", "Album work")),
                        ),
                    );
                project = if let Some(pr) = &page.project {
                    project.child(head(pr.title.clone())).child(format!(
                        "{} · {}",
                        pr.artist,
                        if pr.identity == "confirmed" {
                            l(locale, "项目身份已确认", "Work identity confirmed")
                        } else {
                            l(locale, "项目身份待确认", "Work identity unconfirmed")
                        }
                    ))
                } else {
                    project.child(if page.project_count > 1 {
                        match locale {
                            UiLocale::ZhCn => format!(
                                "此人工播放关系包含 {} 个独立专辑项目，发行分别保留。",
                                page.project_count
                            ),
                            UiLocale::EnUs => format!(
                                "This manual playback group spans {} independent album works; releases remain separate.",
                                page.project_count
                            ),
                        }
                    } else {
                        l(locale, "尚无已关联的专辑项目", "No linked album work yet").into()
                    })
                };
                box_ = box_.child(project).child(
                    row()
                        .justify_between()
                        .child(head(l(locale, "库内发行", "Library releases").into()))
                        .child(match locale {
                            UiLocale::ZhCn => format!("{} 个", page.total),
                            UiLocale::EnUs => format!(
                                "{} {}",
                                page.total,
                                if page.total == 1 { "release" } else { "releases" }
                            ),
                        }),
                );
                let available = (window.viewport_size().width.as_f32() - 48.).min(1040.) - 106.;
                let cols =
                    (((available + 10.) / 240.).floor() as usize).clamp(1, page.items.len().max(1));
                let mut releases = div().w_full().grid().grid_cols(cols as u16).gap(px(10.));
                for (n, r) in page.items.iter().enumerate() {
                    let selected = m
                        .sources
                        .as_ref()
                        .and_then(|s| s.release.as_ref())
                        .is_some_and(|s| s.id == r.id);
                    let id = format!("release-row-{n}");
                    let b = div()
                        .id(self.id(&id))
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .p(px(13.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(if selected { accent } else { line })
                        .when(selected, |d| d.bg(accent.opacity(0.09)))
                        .child(head(r.title.clone()))
                        .child(r.artist.clone())
                        .child(format!(
                            "{}{}",
                            if r.current {
                                l(locale, "当前发行 · ", "Current release · ")
                            } else {
                                ""
                            },
                            if r.identity == "confirmed" {
                                l(locale, "资料发行已确认", "Metadata release confirmed")
                            } else {
                                l(locale, "发行待识别", "Release pending identification")
                            }
                        ))
                        .child(match locale {
                            UiLocale::ZhCn => format!(
                                "{} 个音源 · {} 个人工播放版本",
                                r.source_count, r.playback_version_count
                            ),
                            UiLocale::EnUs => format!(
                                "{} {} · {} manual playback {}",
                                r.source_count,
                                if r.source_count == 1 { "source" } else { "sources" },
                                r.playback_version_count,
                                if r.playback_version_count == 1 {
                                    "version"
                                } else {
                                    "versions"
                                }
                            ),
                        });
                    releases = releases.child(self.action_button(
                        &id,
                        b,
                        intent(ReleaseIntent::Pick(r.id.clone())),
                        ready,
                        window,
                        cx,
                    ));
                }
                box_ = box_.child(releases);
                if page.total > 6 {
                    box_ = box_.child(
                        row()
                            .child(btn(
                                "release-prev",
                                l(locale, "上一页发行", "Previous releases").into(),
                                ReleaseIntent::ReleasePage(page.offset.saturating_sub(6)),
                                ready && page.offset > 0,
                                window,
                                cx,
                            ))
                            .child(format!(
                                "{}–{} / {}",
                                page.offset + 1,
                                page.offset + page.items.len(),
                                page.total
                            ))
                            .child(btn(
                                "release-next",
                                l(locale, "下一页发行", "Next releases").into(),
                                ReleaseIntent::ReleasePage(page.offset + 6),
                                ready && page.offset + page.items.len() < page.total,
                                window,
                                cx,
                            )),
                    )
                }
                box_ = box_.child(small(
                    l(
                        locale,
                        "仅列出实际入库的发行；外部发行目录尚未接入。",
                        "Only releases present in your library are listed; external release catalogs are not connected.",
                    )
                    .into(),
                ));
            }
            if let Some(s) = &m.sources {
                box_ = box_
                    .child(
                        row()
                            .justify_between()
                            .child(head(match locale {
                                UiLocale::ZhCn => format!(
                                    "{} · 音源",
                                    s.release.as_ref().map_or("所选发行", |r| &r.title)
                                ),
                                UiLocale::EnUs => format!(
                                    "{} · Sources",
                                    s.release.as_ref().map_or("Selected release", |r| &r.title)
                                ),
                            }))
                            .child(match locale {
                                UiLocale::ZhCn => format!("{} 个", s.total),
                                UiLocale::EnUs => format!(
                                    "{} {}",
                                    s.total,
                                    if s.total == 1 { "source" } else { "sources" }
                                ),
                            }),
                    )
                    .child(small(
                        l(
                            locale,
                            "统一播放此曲按歌曲版本偏好选源；专辑版本关系不会自动建立歌曲对应关系。明确播放只使用点击的音源。",
                            "Unified playback picks sources by track version preference; album version links do not auto-link tracks. Exact playback uses only the clicked source.",
                        )
                        .into(),
                    ));
                let opts = [
                    ("default", l(locale, "默认", "Default")),
                    ("local-first", l(locale, "本地优先", "Local first")),
                    ("streaming-first", l(locale, "流媒体优先", "Streaming first")),
                ];
                let mut orders = row()
                    .child(l(locale, "来源顺序", "Source order"))
                    .child(btn(
                        "order",
                        format!(
                            "{}  ⌄",
                            opts.iter()
                                .find(|(o, _)| *o == m.order)
                                .map_or(l(locale, "默认", "Default"), |(_, s)| *s)
                        ),
                        ReleaseIntent::OrderMenu(!m.order_open),
                        ready,
                        window,
                        cx,
                    ));
                if m.order_open {
                    for (i, (k, lbl)) in opts.iter().enumerate() {
                        orders = orders.child(btn(
                            &format!("order-{i}"),
                            (*lbl).to_string(),
                            ReleaseIntent::Order(k.to_string()),
                            ready
                                && (*k != "streaming-first"
                                    || s.providers.len() == s.provider_count),
                            window,
                            cx,
                        ))
                    }
                }
                box_ = box_.child(orders).child(small(
                    l(
                        locale,
                        "仅用于本页统一播放，人工首选音源仍优先。",
                        "Applies only to unified playback on this page; manual preferred sources still take priority.",
                    )
                    .into(),
                ));
                for (n, r) in s.items.iter().enumerate() {
                    let mut info = col().child(head(r.title.clone())).child(format!(
                        "{} · {} · {}{}",
                        r.artist,
                        if r.provider == "local" {
                            l(locale, "本地", "Local")
                        } else {
                            &r.provider
                        },
                        match r.availability.as_str() {
                            "indexed" => l(locale, "已索引，播放时检查", "Indexed, checked on play"),
                            "missing" => l(locale, "来源已缺失", "Source missing"),
                            _ => l(locale, "播放时检查", "Checked on play"),
                        },
                        if r.preferred {
                            l(locale, " · 偏好音源", " · Preferred source")
                        } else {
                            ""
                        }
                    ));
                    if let Some(v) = &r.playback_version {
                        info = info.child(small(format!(
                            "{}{}{}{}",
                            l(locale, "人工专辑播放版本：", "Manual album playback version: "),
                            v.label,
                            if v.family_id.is_some() {
                                l(locale, " · 已关联版本族", " · Linked family")
                            } else {
                                ""
                            },
                            if v.preferred_version_id.as_ref() == Some(&v.id) {
                                l(locale, " · 偏好版本", " · Preferred version")
                            } else {
                                ""
                            }
                        )));
                        if v.metadata_target_id.is_some() || v.project_metadata_target_id.is_some()
                        {
                            info = info.child(small(
                                l(
                                    locale,
                                    "人工播放版本自身另有资料关联",
                                    "Manual playback version has its own metadata link",
                                )
                                .into(),
                            ))
                        }
                    } else {
                        info = info.child(small(
                            l(
                                locale,
                                "未设置人工专辑播放版本",
                                "No manual album playback version set",
                            )
                            .into(),
                        ))
                    }
                    if r.identity_conflict {
                        info = info.child(small(
                            l(
                                locale,
                                "人工播放版本的资料身份与此音源发行不同，请复核关联。",
                                "Manual playback version identity differs from this source's release. Review the link.",
                            )
                            .into(),
                        ))
                    }
                    let mut acts = row()
                        .child(btn(
                            &format!("unified-{n}"),
                            l(locale, "统一播放此曲", "Play unified").into(),
                            ReleaseIntent::Play(r.source_id.clone(), true),
                            ready,
                            window,
                            cx,
                        ))
                        .child(btn(
                            &format!("exact-{n}"),
                            l(locale, "明确播放此音源", "Play exact source").into(),
                            ReleaseIntent::Play(r.source_id.clone(), false),
                            ready,
                            window,
                            cx,
                        ));
                    if let Some(v) = &r.playback_version {
                        acts = acts.child(btn(
                            &format!("review-{n}"),
                            l(locale, "复核播放版本身份", "Review version identity").into(),
                            ReleaseIntent::Review(v.entity_id.clone()),
                            ready,
                            window,
                            cx,
                        ))
                    }
                    box_ = box_.child(
                        row()
                            .justify_between()
                            .py(px(12.))
                            .px(px(10.))
                            .border_b_1()
                            .border_color(line)
                            .child(info)
                            .child(acts),
                    );
                }
                if s.total == 0 {
                    box_ = box_.child(small(
                        l(
                            locale,
                            "此发行暂无可读取的库内音源。",
                            "No readable library sources for this release.",
                        )
                        .into(),
                    ))
                }
                if s.total > 20 {
                    box_ = box_.child(
                        row()
                            .child(btn(
                                "source-prev",
                                l(locale, "上一页音源", "Previous sources").into(),
                                ReleaseIntent::SourcePage(s.offset.saturating_sub(20)),
                                ready && s.offset > 0,
                                window,
                                cx,
                            ))
                            .child(format!(
                                "{}–{} / {}",
                                s.offset + 1,
                                s.offset + s.items.len(),
                                s.total
                            ))
                            .child(btn(
                                "source-next",
                                l(locale, "下一页音源", "Next sources").into(),
                                ReleaseIntent::SourcePage(s.offset + 20),
                                ready && s.offset + s.items.len() < s.total,
                                window,
                                cx,
                            )),
                    )
                }
            }
            if m.playing.is_some() {
                box_ = box_.child(
                    row()
                        .child(l(locale, "正在准备播放…", "Preparing playback…"))
                        .child(btn(
                            "cancel-play",
                            l(locale, "取消播放准备", "Cancel").into(),
                            ReleaseIntent::Cancel,
                            true,
                            window,
                            cx,
                        )),
                )
            }
            if !m.notice.is_empty() {
                box_ = box_.child(small(m.notice.clone()))
            }
            if let Some(r) = &m.result {
                let chosen = r.attempts.iter().find(|a| a.status == "selected");
                let song = m.sources.as_ref().and_then(|s| {
                    s.items
                        .iter()
                        .find(|i| Some(&i.source_id) == r.source_id.as_ref())
                });
                box_ = box_.child(head(chosen.map_or_else(
                    || {
                        l(
                            locale,
                            "当前发行内没有可播放的等价音源，请查看原因或明确选择其他音源。",
                            "No playable equivalent source in this release. Check reasons or pick a specific source.",
                        )
                        .into()
                    },
                    |a| {
                        let prov = if a.provider == "local" {
                            l(locale, "本地", "Local")
                        } else {
                            &a.provider
                        };
                        let fallback_title = l(locale, "已选等价音源", "Selected source");
                        let track_title = song.map_or(fallback_title, |s| &s.title);
                        match locale {
                            UiLocale::ZhCn => format!("实际音源：{prov} {track_title}"),
                            UiLocale::EnUs => format!("Actual source: {prov} {track_title}"),
                        }
                    },
                )));
                for a in r.attempts.iter().filter(|a| a.status == "failed") {
                    box_ = box_.child(small(format!(
                        "{}{}{}",
                        a.provider,
                        l(locale, "：", ": "),
                        a.message
                            .as_deref()
                            .unwrap_or(l(locale, "音源准备失败", "Source preparation failed"))
                    )))
                }
                box_ = box_.child(btn(
                    "attempts",
                    l(locale, "选源明细", "Selection details").into(),
                    ReleaseIntent::Attempts,
                    true,
                    window,
                    cx,
                ));
                if m.attempts {
                    for a in &r.attempts {
                        box_ = box_.child(small(format!(
                            "{} · {} · {}",
                            if a.provider == "local" {
                                l(locale, "本地", "Local")
                            } else {
                                &a.provider
                            },
                            a.source_id,
                            if a.status == "selected" {
                                l(locale, "已选择", "Selected")
                            } else {
                                l(locale, "失败", "Failed")
                            }
                        )))
                    }
                }
            }
            body = body.child(box_);
        } else if m.tab == Tab::Overview {
            let wide = window.viewport_size().width.as_f32() >= 820.;
            let prose = col()
                .flex_1()
                .min_w_0()
                .gap(px(16.))
                .child(layer.take().unwrap())
                .when(m.subjects.total > 1, |d| {
                    d.child(self.subject_list(
                        &m.subjects,
                        &m.scope_entity,
                        Some(m.generation),
                        ready,
                        window,
                        cx,
                    ))
                })
                .when(
                    m.metadata.as_ref().is_some_and(|d| {
                        d.introduction.is_none()
                            && d.manual.is_none()
                            && !d.hint.contains("隐藏")
                            && !d.hint.starts_with("历史")
                            && !d.hint.contains("hidden")
                            && !d.hint.starts_with("Historical")
                    }),
                    |col| {
                        col.child(div().text_size(px(14.)).line_height(px(23.)).child(
                            if m.summary.is_empty() {
                                title.to_owned()
                            } else {
                                m.summary.clone()
                            },
                        ))
                    },
                )
                .child(self.prose(m, window, cx));
            let spec = |key: &str, value: String| {
                row()
                    .min_h(px(28.))
                    .child(
                        div()
                            .w(px(68.))
                            .text_size(px(12.))
                            .text_color(muted)
                            .child(key.to_owned()),
                    )
                    .child(head(value))
            };
            let album_type_display = match (locale, m.album_type.as_str()) {
                (UiLocale::EnUs, "专辑") => "Album".to_owned(),
                (UiLocale::EnUs, "单曲 / EP") => "Single / EP".to_owned(),
                _ => m.album_type.clone(),
            };
            let mut specs = col()
                .when(wide, |d| {
                    d.w(px(((window.viewport_size().width.as_f32() - 48.)
                        .min(1040.)
                        - 94.)
                        / 2.45))
                        .flex_shrink_0()
                })
                .child(spec(l(locale, "时长", "Duration"), m.duration.clone()));
            if !m
                .metadata
                .as_ref()
                .is_some_and(|d| d.facts.iter().any(|f| f.field == "primaryType"))
            {
                specs = specs.child(spec(l(locale, "类型", "Type"), album_type_display));
            }
            if !m.format.is_empty() {
                specs = specs.child(spec(
                    l(locale, "格式", "Format"),
                    format!("✦ {}", m.format),
                ))
            }
            if let Some(d) = &m.metadata {
                for (n, f) in d.facts.iter().enumerate() {
                    let key = match f.field.as_str() {
                        "primaryType" => l(locale, "类型", "Type"),
                        "releaseDate" => l(locale, "发行日期", "Release date"),
                        "firstReleaseDate" => l(locale, "首次发行", "First release"),
                        "country" => l(locale, "地区", "Country"),
                        "barcode" => l(locale, "条形码", "Barcode"),
                        _ => continue,
                    };
                    specs = specs.child(
                        row()
                            .min_h(px(26.))
                            .items_start()
                            .child(
                                div()
                                    .w(px(68.))
                                    .text_size(px(12.))
                                    .text_color(muted)
                                    .child(key),
                            )
                            .child(
                                row()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(4.))
                                    .child(head(f.value.clone()))
                                    .child(self.attribution(
                                        m,
                                        &format!("fact-{n}"),
                                        &f.attribution,
                                        window,
                                        cx,
                                    )),
                            ),
                    );
                }
            }
            if !m.busy
                && !m.blocked
                && m.sources
                    .as_ref()
                    .and_then(|p| p.release.as_ref())
                    .is_some_and(|r| Some(&r.entity_id) == self.model.selected_id.as_ref())
            {
                let personal = Panel {
                    subject: None,
                    prefix: self.prefix,
                    model: self.model,
                    send: self.send.clone(),
                    compact: true,
                    source_identity: false,
                    focus_order: self.focus_order.clone(),
                };
                specs = specs.child(personal.render(window, cx));
            }
            body = body.child(
                div()
                    .flex()
                    .when(!wide, |d| d.flex_col())
                    .gap(px(28.))
                    .child(prose)
                    .child(specs),
            );
        }
        if m.tab == Tab::Curation
            && let Some(d) = &m.metadata
        {
            if let Some(v) = &m.requested_metadata {
                body = body.child(self.update_controls(m, v, window, cx));
            }
            body = body.child(self.provider_editor(m, d, window, cx));
        }
        if m.review_title.is_some() {
            body = body.child(btn(
                "close-review",
                l(locale, "关闭复核", "Close review").into(),
                ReleaseIntent::CloseReview,
                ready,
                window,
                cx,
            ));
        }
        if (m.tab == Tab::Curation || m.review_title.is_some()) && m.identity.is_some() {
            body = body.child(self.identity_review(m, scroll, window, cx));
        }
        if m.tab == Tab::Sources
            && !m.busy
            && !m.blocked
            && m.sources
                .as_ref()
                .and_then(|p| p.release.as_ref())
                .is_some_and(|r| Some(&r.entity_id) == self.model.selected_id.as_ref())
        {
            body = body.child(self.render(window, cx));
        }
        (
            tabs.h(px(40.)).bg(p.card_bg).into_any_element(),
            body.text_size(px(13.)).text_color(ink).into_any_element(),
        )
    }
}
