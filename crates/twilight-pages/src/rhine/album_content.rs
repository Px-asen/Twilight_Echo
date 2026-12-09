//! Native About and credits, preserving the authored content and query scope.
use super::{
    album_model as model,
    view::{Palette, UiAction},
    *,
};
use crate::home_text::TrackedText;
use gpui::{prelude::*, *};
use std::{cell::RefCell, collections::HashSet};

#[derive(Default)]
pub(super) struct ContentState {
    pub expanded: HashSet<String>,
    controls: RefCell<HashMap<String, FocusHandle>>,
    control_ids: RefCell<HashMap<String, String>>,
    errors: HashMap<String, (String, String)>,
    notice: Option<(String, Instant)>,
}
impl RhineView {
    pub(super) fn album_tab_focus(&self, about: bool, cx: &mut Context<Self>) -> FocusHandle {
        self.album_content
            .controls
            .borrow_mut()
            .entry(
                if about {
                    "rhine-tab-about"
                } else {
                    "rhine-tab-tracks"
                }
                .into(),
            )
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    }
    fn album_metadata_busy(&self, operation: &str) -> bool {
        self.host_results
            .get("music.metadata.status")
            .is_some_and(|v| v[operation]["running"] == true)
            || self.pending_requests.contains_key("music.metadata.operate")
                && self
                    .request_params
                    .get("music.metadata.operate")
                    .is_some_and(|p| p["operation"] == operation)
    }
    pub(super) fn album_query_enabled(&self, operation: &str) -> bool {
        !self.demo.active
            && self.ready
            && self.error.is_none()
            && !self.album_metadata_busy(operation)
            && !self.pending_requests.contains_key("music.metadata.operate")
            && self
                .selected_album()
                .is_some_and(|a| operation != "credits" || !model::cooldown(a))
    }
    pub(super) fn album_query(&mut self, operation: &str, cx: &mut Context<Self>) {
        if !self.album_query_enabled(operation) {
            return;
        }
        let Some(album) = self.selected_album() else {
            return;
        };
        let force = operation == "introductions"
            || album
                .credits_lookup
                .as_ref()
                .is_some_and(|v| v["status"] != "unqueried");
        let id = album.id.clone();
        self.album_content.errors.remove(operation);
        self.host(
            "music.metadata.operate",
            serde_json::json!({"operation":operation,"body":{"albumIds":[id],"force":force}}),
            cx,
        );
        cx.notify();
    }
    pub(super) fn album_query_error(&mut self, method: &str, error: &str) {
        if method != "music.metadata.operate" {
            return;
        }
        if let Some(params) = self.request_params.get(method)
            && let (Some(op), Some(id)) = (
                params["operation"].as_str(),
                params["body"]["albumIds"][0].as_str(),
            )
            && matches!(op, "introductions" | "credits")
        {
            self.album_content
                .errors
                .insert(op.into(), (id.into(), error.into()));
            let message = if op == "credits" {
                format!("无法开始制作信息查询：{error}")
            } else {
                error.to_owned()
            };
            self.album_content.notice = Some((message, Instant::now()));
        }
    }
    pub(super) fn album_query_completed(&mut self, method: &str, value: &Value) {
        if method != "music.metadata.operate" {
            return;
        }
        let Some(params) = self.request_params.get(method) else {
            return;
        };
        let Some(op) = params["operation"].as_str() else {
            return;
        };
        if !matches!(op, "introductions" | "credits") || !params["body"]["albumIds"].is_array() {
            return;
        }
        let job = if value[op].is_object() {
            &value[op]
        } else {
            value
        };
        let n = |key: &str| job[key].as_u64().unwrap_or(0);
        let message = if job["running"] == true {
            if op == "credits" {
                "这张专辑的制作信息查询已开始，完成后自动显示；已有资料仍可阅读。".into()
            } else {
                "这张专辑的介绍查询已开始，可在设置的「音乐库设置」中查看进度。".into()
            }
        } else if let Some(error) = job["error"].as_str().filter(|s| !s.is_empty()) {
            if op == "credits" {
                format!("制作信息查询未完成：{error}")
            } else {
                error.into()
            }
        } else if n("total") > 0 {
            format!(
                "{}查询完成：更新 {} 张，未找到可靠资料 {} 张，查询失败 {} 张{}",
                if op == "credits" {
                    "制作信息"
                } else {
                    "专辑介绍"
                },
                n("updated"),
                n("notFound"),
                n("failed"),
                if op == "credits" {
                    "；曲目覆盖情况见各专辑。"
                } else {
                    "。"
                }
            )
        } else if op == "introductions" {
            "当前没有需要查询的专辑。".into()
        } else {
            "当前没有需要查询的制作信息，已有缓存和查询冷却期会保留。".into()
        };
        self.album_content.notice = Some((message, Instant::now()));
    }
    pub(super) fn album_notice_active(&self) -> bool {
        self.album_content
            .notice
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed().as_secs_f32() < 5.5)
    }
    pub(super) fn album_notice(&self, width: f32, portrait: bool) -> AnyElement {
        let p = Palette::from_tone(self.preferences.theme);
        let surface = if self.preferences.theme == twilight_gpu_fx::rhine::ArchiveTone::Night {
            rgb(0x162234)
        } else {
            rgb(0xefede7)
        };
        div()
            .absolute()
            .bottom(px(24.))
            .w_full()
            .flex()
            .justify_center()
            .child(
                div()
                    .max_w(px(580f32.min(width * 0.85)))
                    .on_children_prepainted(|bounds, _, cx| {
                        twilight_ui::audit::record("rhine-album-toast".into(), bounds, cx)
                    })
                    .px(px(18.))
                    .py(px(12.))
                    .bg(p.ink)
                    .text_color(surface)
                    .text_size(px(if portrait { 10. } else { 11. }))
                    .line_height(px(if portrait { 17. } else { 18.7 }))
                    .child(
                        self.album_content
                            .notice
                            .as_ref()
                            .map(|(text, _)| text.clone())
                            .unwrap_or_default(),
                    ),
            )
            .into_any_element()
    }
    pub(super) fn album_credit_toggle(&mut self, key: String, cx: &mut Context<Self>) {
        if !self.album_content.expanded.remove(&key) {
            self.album_content.expanded.insert(key);
        }
        cx.notify();
    }
    fn album_content_button(
        &self,
        id: impl Into<String>,
        label: impl Into<String>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = id.into();
        let enabled = match &action {
            UiAction::AlbumQuery(op) => self.album_query_enabled(op),
            _ => true,
        };
        let focus_key = match &action {
            UiAction::AlbumCredits(key) => format!("credits:{key}"),
            _ => id.clone(),
        };
        self.album_content
            .control_ids
            .borrow_mut()
            .insert(focus_key.clone(), id.clone());
        let focus = self
            .album_content
            .controls
            .borrow_mut()
            .entry(focus_key)
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone();
        self.button(id, label, action, cx)
            .track_focus(&focus)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                if enabled {
                    window.focus(&focus, cx);
                }
            })
            .tab_stop(enabled)
            .aria_disabled(!enabled)
            .px_0()
            .py_0()
            .text_size(px(11.))
            .line_height(px(18.7))
            .rounded_none()
            .when(!enabled, |d| d.opacity(0.45).cursor_default())
    }
    fn album_source(
        &self,
        id: String,
        entry: &twilight_core::twilight_db::rhine_library::Producer,
        album: &Album,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (label, url) = model::credit_source(entry, album);
        if let Some(url) = url {
            let color = if self.preferences.theme == twilight_gpu_fx::rhine::ArchiveTone::Night {
                rgb(0x8e9baa).into()
            } else {
                Palette::from_tone(self.preferences.theme).muted
            };
            self.album_content_button(
                id,
                format!("{label} ↗"),
                UiAction::Settings(super::settings::Action::Link(url)),
                cx,
            )
            .text_size(px(10.5))
            .line_height(px(15.75))
            .text_color(color)
            .into_any_element()
        } else {
            div().child(label).into_any_element()
        }
    }
    pub(super) fn album_about(
        &self,
        album: &Album,
        width: f32,
        portrait: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::from_tone(self.preferences.theme);
        let has = model::has_description(album);
        let external = model::external_ai(album);
        let references = model::references(album);
        let groups = model::groups(album);
        let intro_feedback =
            model::introduction_feedback(album, self.album_metadata_busy("introductions"));
        let credits_error = self
            .album_content
            .errors
            .get("credits")
            .filter(|(id, _)| id == &album.id)
            .map(|(_, e)| e.as_str());
        let credits_feedback = model::credits_feedback(
            album,
            self.ready && self.error.is_none(),
            self.album_metadata_busy("credits"),
            credits_error,
        );
        if cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
        {
            let content = serde_json::json!({"album":album.id,"description":album.description,"references":references.iter().map(|r|serde_json::json!({"name":r.name,"url":r.url,"metadata":r.metadata,"license":r.license})).collect::<Vec<_>>(),"introductionFeedback":intro_feedback,"creditsFeedback":credits_feedback,"overview":model::overview(&groups),"groups":groups.iter().map(|g|serde_json::json!({"key":g.key,"name":g.person.name,"source":g.person.source,"roles":g.roles,"unscoped":g.unscoped,"tracks":g.tracks.iter().map(|t|serde_json::json!({"key":t.key,"title":t.title,"roles":t.roles})).collect::<Vec<_>>()})).collect::<Vec<_>>(),"expanded":self.album_content.expanded,"introductionEnabled":self.album_query_enabled("introductions"),"creditsEnabled":self.album_query_enabled("credits"),"ai":external});
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
                .values
                .insert("rhine-album-content-state".into(), content.to_string());
        }
        let paragraph_order = std::cell::Cell::new(11);
        let paragraph = |text: String| {
            let order = paragraph_order.get();
            paragraph_order.set(order + 1);
            div()
                .my(px(12.))
                .text_size(px(12.))
                .line_height(px(23.4))
                .child(self.redaction.fractional_text(order, text, true))
        };
        let mut about = div()
            .flex_shrink_0()
            .pt(px(27.))
            .pb(px(20.))
            .text_size(px(12.))
            .line_height(px(23.4))
            .child(
                div()
                    .h(px(22.))
                    .pt(px(9.))
                    .text_size(px(8.))
                    .line_height(px(10.))
                    .text_color(p.muted)
                    .child(
                        TrackedText::new("rhine-album-about-label", "ABOUT THIS ALBUM")
                            .tracking(px(1.5)),
                    ),
            );
        if has {
            if external {
                about = about.child(
                    paragraph("本地导入 · 资料来源见下方".into())
                        .text_size(px(10.))
                        .line_height(px(19.5))
                        .my(px(10.))
                        .text_color(p.muted),
                );
            }
            about = about.child(paragraph(album.description.clone().unwrap_or_default()));
            if !references.is_empty() {
                let mut list = div().my(px(18.)).flex().flex_col().gap(px(10.));
                for (i, r) in references.iter().enumerate() {
                    list = list.child(
                        div()
                            .text_size(px(11.))
                            .line_height(px(18.7))
                            .child(self.album_content_button(
                                format!("rhine-album-reference-{i}"),
                                format!("{} · 阅读原文 ↗", r.name),
                                UiAction::Settings(super::settings::Action::Link(r.url.clone())),
                                cx,
                            ))
                            .when(!r.metadata.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_size(px(9.))
                                        .line_height(px(15.3))
                                        .text_color(p.muted)
                                        .child(r.metadata.clone()),
                                )
                            })
                            .when(!r.license.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_size(px(9.))
                                        .line_height(px(15.3))
                                        .text_color(p.muted)
                                        .child(r.license.clone()),
                                )
                            }),
                    );
                }
                about = about.child(list);
            }
        } else {
            about=about.child(div().mt(px(17.)).mb(px(10.)).text_size(px(14.)).line_height(px(18.)).font_weight(FontWeight(500.)).child("专辑介绍待补充"))
                .child(paragraph("可以让自己的 AI 优先寻找平台编辑导语和署名乐评，保留原文出处，再导入本机；也可尝试公开百科查询。无法核实的资料保留空白。".into()));
        }
        if !self.demo.active {
            about = about
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x(px(20.))
                        .gap_y(px(10.))
                        .child(
                            self.album_content_button(
                                "rhine-introduction-ai",
                                if external {
                                    "用自己的 AI 更新介绍 ↗"
                                } else {
                                    "用自己的 AI 补充介绍 ↗"
                                },
                                UiAction::AlbumAi,
                                cx,
                            )
                            .text_size(px(16.))
                            .line_height(px(22.))
                            .mt(px(10.))
                            .mr(px(20.))
                            .text_color(p.accent),
                        )
                        .when(!external, |d| {
                            d.child(
                                self.album_content_button(
                                    "rhine-introduction-query",
                                    if has {
                                        "更新百科介绍 ↗"
                                    } else {
                                        "查询百科介绍 ↗"
                                    },
                                    UiAction::AlbumQuery("introductions"),
                                    cx,
                                )
                                .text_size(px(16.))
                                .line_height(px(22.))
                                .mt(px(10.))
                                .mr(px(20.))
                                .text_color(p.accent),
                            )
                        }),
                )
                .child(paragraph(intro_feedback));
        }
        about = about
            .child(
                div()
                    .mt(px(25.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .text_color(p.muted)
                    .child(div().text_size(px(8.)).line_height(px(10.)).child(
                        TrackedText::new("rhine-album-folder-label", "本地目录").tracking(px(1.)),
                    ))
                    .child(
                        div()
                            .text_size(px(9.))
                            .line_height(px(14.4))
                            .child(album.folder.clone()),
                    ),
            )
            .child(div().mt(px(18.)).flex().flex_wrap().gap(px(7.)).children(
                album.raw_genres.iter().map(|genre| {
                    div()
                        .text_size(px(9.))
                        .line_height(px(12.))
                        .px(px(7.))
                        .py(px(4.))
                        .border_1()
                        .border_color(p.line)
                        .child(genre.clone())
                }),
            ));
        let retry = album
            .credits_lookup
            .as_ref()
            .is_some_and(|v| v["status"] != "unqueried");
        let mut credits = div()
            .mt(px(20.))
            .pt(px(24.))
            .pb(px(18.))
            .border_t_1()
            .border_color(p.line)
            .on_children_prepainted(|b, _, cx| {
                twilight_ui::audit::record("rhine-album-credits".into(), b, cx)
            })
            .child(
                div()
                    .flex()
                    .items_end()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .child(
                                div()
                                    .text_color(p.muted)
                                    .h(px(22.))
                                    .pt(px(8.))
                                    .text_size(px(9.))
                                    .line_height(px(12.))
                                    .child(
                                        TrackedText::new(
                                            "rhine-album-credits-label",
                                            "ALBUM CREDITS",
                                        )
                                        .tracking(px(1.4)),
                                    ),
                            )
                            .child(
                                div()
                                    .mt(px(6.))
                                    .text_size(px(16.))
                                    .line_height(px(22.))
                                    .font_weight(FontWeight(500.))
                                    .child(
                                        TrackedText::new("rhine-album-credits-title", "制作人员")
                                            .tracking(px(0.4)),
                                    ),
                            ),
                    )
                    .when(!self.demo.active, |d| {
                        d.child(
                            self.album_content_button(
                                "rhine-credits-query",
                                if retry {
                                    "重新查询 ↻"
                                } else {
                                    "查询制作信息 ↗"
                                },
                                UiAction::AlbumQuery("credits"),
                                cx,
                            )
                            .flex_shrink_0()
                            .text_color(p.accent),
                        )
                    }),
            );
        if groups.is_empty() {
            credits = credits.child(
                div()
                    .my(px(if portrait { 10. } else { 11. }))
                    .text_size(px(if portrait { 10. } else { 11. }))
                    .line_height(px(if portrait { 19. } else { 20.9 }))
                    .text_color(p.muted)
                    .child("暂无制作资料。可查询 QQ 音乐的曲目参与人员，并保存在本机。"),
            );
        } else {
            credits = credits.child(
                div()
                    .mt(px(13.))
                    .mb(px(20.))
                    .text_size(px(11.))
                    .line_height(px(20.9))
                    .text_color(p.muted)
                    .child(model::overview(&groups))
                    .child(div().child("职责按下方曲目记录")),
            );
            let cols = (((width + 26.) / 236.).floor() as usize)
                .max(1)
                .min(groups.len());
            let mut list = div()
                .grid()
                .grid_cols(cols as u16)
                .gap_x(px(26.))
                .gap_y(px(18.))
                .items_start();
            let source_color =
                if self.preferences.theme == twilight_gpu_fx::rhine::ArchiveTone::Night {
                    rgb(0x8e9baa).into()
                } else {
                    p.muted
                };
            for (i, g) in groups.iter().enumerate() {
                let key = serde_json::json!([album.id, g.key]).to_string();
                let expanded = self.album_content.expanded.contains(&key);
                let mut person = div()
                    .min_w_0()
                    .pb(px(15.))
                    .border_b_1()
                    .border_color(p.line)
                    .child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(22.4))
                            .font_weight(FontWeight(550.))
                            .child(g.person.name.clone()),
                    )
                    .child(
                        div()
                            .mt(px(4.))
                            .text_size(px(12.))
                            .line_height(px(20.4))
                            .child(g.roles.join(" · ")),
                    )
                    .child(
                        div()
                            .mt(px(4.))
                            .text_size(px(10.5))
                            .line_height(px(15.75))
                            .text_color(source_color)
                            .flex()
                            .flex_wrap()
                            .child("来源：")
                            .child(self.album_source(
                                format!("rhine-credit-source-{i}"),
                                &model::group_source(g),
                                album,
                                cx,
                            )),
                    );
                if g.tracks.len() > 1 {
                    let mut tracks = div()
                        .mt(px(8.))
                        .text_size(px(11.))
                        .line_height(px(18.7))
                        .child(
                            self.album_content_button(
                                format!("rhine-credit-group-{i}"),
                                "",
                                UiAction::AlbumCredits(key),
                                cx,
                            )
                            .aria_expanded(expanded)
                            .text_color(p.muted)
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(format!("参与 {} 首曲目", g.tracks.len()))
                            .child(if expanded { "×" } else { "＋" }),
                        );
                    if expanded {
                        let mut entries = div()
                            .mt(px(10.))
                            .pl(px(12.))
                            .border_l_1()
                            .border_color(p.line);
                        for (j, t) in g.tracks.iter().enumerate() {
                            let mut sources = div()
                                .mt(px(4.))
                                .text_size(px(10.5))
                                .line_height(px(15.75))
                                .text_color(source_color)
                                .flex()
                                .flex_wrap()
                                .child("来源：");
                            for (k, source) in model::track_sources(t).iter().enumerate() {
                                if k > 0 {
                                    sources = sources.child(" · ");
                                }
                                sources = sources.child(self.album_source(
                                    format!("rhine-credit-source-{i}-{j}-{k}"),
                                    source,
                                    album,
                                    cx,
                                ));
                            }
                            entries = entries.child(
                                div()
                                    .when(j > 0, |d| d.mt(px(10.)))
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .line_height(px(20.4))
                                            .font_weight(FontWeight(500.))
                                            .child(t.title.clone()),
                                    )
                                    .child(div().text_color(p.muted).child(t.roles.join(" · ")))
                                    .child(sources),
                            );
                        }
                        tracks = tracks.child(entries);
                    }
                    person = person.child(tracks);
                } else if let Some(t) = g.tracks.first() {
                    person = person.child(
                        div()
                            .mt(px(8.))
                            .text_size(px(11.))
                            .line_height(px(18.7))
                            .text_color(p.muted)
                            .child(format!("参与曲目 · {}", t.title))
                            .when(!g.unscoped.is_empty(), |d| {
                                d.child(div().child(t.roles.join(" · ")))
                            }),
                    );
                }
                if !g.unscoped.is_empty() {
                    person = person.child(
                        div()
                            .mt(px(8.))
                            .text_size(px(11.))
                            .line_height(px(18.7))
                            .text_color(p.muted)
                            .child(format!("未细分曲目的署名 · {}", g.unscoped.join(" · "))),
                    );
                }
                list = list.child(person);
            }
            credits = credits.child(list);
        }
        if !self.demo.active {
            credits = credits.child(
                div()
                    .mt(px(17.))
                    .text_size(px(11.))
                    .line_height(px(20.9))
                    .text_color(p.muted)
                    .child(credits_feedback),
            );
        }
        let controls = self.album_content.controls.borrow().clone();
        let control_ids = self.album_content.control_ids.borrow().clone();
        div()
            .flex_shrink_0()
            .child(about)
            .child(credits)
            .on_children_prepainted(move |_, window, cx| {
                if cx
                    .try_global::<twilight_ui::audit::NativeUiAudit>()
                    .is_some()
                {
                    let focused = controls
                        .iter()
                        .filter(|(_, f)| f.is_focused(window))
                        .filter_map(|(id, _)| control_ids.get(id).cloned())
                        .collect::<Vec<_>>();
                    cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
                        .values
                        .insert(
                            "rhine-album-focused".into(),
                            serde_json::to_string(&focused).unwrap_or_default(),
                        );
                }
            })
            .into_any_element()
    }
}
