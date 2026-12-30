//! The live provider detail keeps its browse lease and virtual list; its boxes
//! and controls are the same scoped components used by the Workshop preview.
use super::*;
use crate::streaming_components::{
    css, detail as stage,
    toolbar::{Action, Toolbar},
};
use gpui::{AnyElement, ClickEvent, MouseButton, Window, div};
use std::rc::Rc;
use twilight_ui::BohrPalette;

fn string(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_owned()
}
impl Library {
    pub(super) fn css_detail_kind(&self) -> &'static str {
        match self.sections.songs {
            Some(twilight_core::NcmSongs::Liked(_)) => "liked",
            Some(twilight_core::NcmSongs::Recent(_)) => "recent",
            Some(twilight_core::NcmSongs::Ranking) => "ranking",
            Some(twilight_core::NcmSongs::Album) => "album",
            Some(twilight_core::NcmSongs::Artist) => "artist",
            _ if self
                .detail
                .as_ref()
                .is_some_and(|d| d.card["section"] == true) =>
            {
                "rec"
            }
            _ => "playlist",
        }
    }
    pub(super) fn css_cover(
        &self,
        value: &Value,
        size: twilight_core::ArtworkSize,
    ) -> Option<String> {
        let resolver = crate::library_projection::CoverResolver::new(self.rt.as_deref()?);
        let source = resolver.provider_reference(
            value,
            &["coverSource", "cover", "coverUrl", "picUrlSource", "picUrl"],
        )?;
        resolver.display(&source, size)
    }
    pub(super) fn css_header(
        &mut self,
        p: &BohrPalette,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(d) = &self.detail else {
            return div().into_any_element();
        };
        let width = w.viewport_size().width.as_f32();
        let count = if d.scope.is_some() {
            d.count
        } else {
            d.card["trackCount"].as_u64().unwrap_or(0) as usize
        };
        let kind = self.css_detail_kind();
        let description = match kind {
            "playlist" | "rec" => {
                let external = d
                    .scope
                    .as_ref()
                    .map(|lease| lease.scope.provider.as_str())
                    .or_else(|| self.external.as_ref().and_then(|s| s.active()).map(|p| p.id.as_str()))
                    .or_else(|| self.home.as_ref().and_then(|h| h.active.as_ref()).map(|p| p.id.as_str()))
                    .is_some_and(|id| id != "ncm" && id != "local");
                let unit = if external {
                    "项"
                } else {
                    "首歌曲"
                };
                format!("共 {count} {unit}")
            }
            "liked" | "ranking" => format!("共 {count} 首歌曲"),
            _ => string(&d.card, "description"),
        };
        let disabled = self.busy || d.total == 0;
        let mut actions = vec![
            stage::button(
                "stream-play-all",
                &["stage-btn", "stage-btn-primary"],
                "播放全部",
                "play",
                disabled,
                Some(Rc::new(
                    cx.listener(|s, _, _, cx| s.play_all(cx)),
                )),
            ),
            stage::button(
                "stream-shuffle",
                &["stage-btn", "stage-btn-ghost"],
                "随机",
                "arrow-right-arrow-left",
                disabled,
                Some(Rc::new(cx.listener(|s, _, _, cx| s.play_collection(true, cx)))),
            ),
        ];
        if matches!(self.sections.songs, Some(twilight_core::NcmSongs::Liked(_)))
            && self.active_supports("fetchIntelligenceList")
        {
            actions.push(stage::button(
                "stream-heart-mode",
                &["stage-btn", "stage-btn-ghost"],
                "心动模式",
                "heart",
                disabled,
                Some(Rc::new(
                    cx.listener(|s, _, _, cx| s.start_heart_mode(None, cx)),
                )),
            ));
        }
        if self.active_supports("createDownload")
            || self
                .rt
                .as_ref()
                .is_some_and(|r| r.downloads().counts().0 > 0)
        {
            let count = self
                .rt
                .as_ref()
                .map(|r| r.downloads().counts().0)
                .unwrap_or(0);
            let label = if count == 0 {
                "下载".into()
            } else {
                format!("下载 ({count})")
            };
            actions.push(stage::button(
                "stream-detail-downloads",
                &["stage-btn", "stage-btn-ghost"],
                &label,
                "download",
                false,
                Some(Rc::new(cx.listener(|s, _, _, cx| s.toggle_downloads(cx)))),
            ));
        }
        actions.push(stage::button(
            "stream-batch-actions", &["stage-btn","stage-btn-ghost"],
            if d.selection.managing {"退出批量"}else{"批量管理"}, "list-check", disabled,
            Some(Rc::new(cx.listener(|s,_,_,cx|s.manage(cx)))),
        ));
        let hero = stage::Hero {
            kind: kind.into(),
            title: string(&d.card, "name"),
            explicit: d.card["isExplicit"] == true,
            count_label: format!("{count} 首"),
            count: d.total,
            duration: d.duration,
            description: d.progress().unwrap_or(description),
            intro: string(&d.card, "intro"),
            cover: self.css_cover(
                if kind == "ranking" {
                    d.row(0).unwrap_or(&d.card)
                } else {
                    &d.card
                },
                twilight_core::ArtworkSize::Grid,
            ),
            glyph: match kind {
                "artist" => "user",
                "ranking" => "chart-bar",
                "album" => "image",
                _ => "list",
            }
            .into(),
            dark: p.is_dark,
            viewport: width,
            actions,
        };
        let target = cx.entity();
        let toolbar = Toolbar {
            id: "stream-detail".into(),
            query: d.query.clone(),
            sort: d.sort,
            descending: d.desc,
            count: d.total,
            total: count,
            refreshing: self.busy,
            on_change: Some(Rc::new(move |action, _, cx| {
                target.update(cx, |s, cx| {
                    let Some(d) = &s.detail else { return };
                    match action {
                        Action::Query(q) => s.reorder(q, d.sort, d.desc, cx),
                        Action::Sort(sort) => s.reorder(d.query.clone(), sort, d.desc, cx),
                        Action::Direction => s.reorder(d.query.clone(), d.sort, !d.desc, cx),
                        Action::Refresh => s.open_with(d.card.clone(), true, cx),
                    }
                })
            })),
        };
        let mut root = stage::column()
            .w_full()
            // Standard shell ends at y=44; the source's headerless scroller
            // starts the body at y=104 and adds its own 14px top padding.
            .pt(px(74.))
            .gap(px(22.))
            .child(hero);
        if let Some(extra) = self.section_header(p, cx) {
            root = root.child(extra);
        }
        root = root.child(super::view::audit("stream-filter", toolbar));
        if !self.error.is_empty() {
            root = root.child(self.failure(p, cx));
        }
        let no_like = !self.shows_track_hearts();
        if d.total == 0 {
            root = root.child(if self.busy || !d.pending.is_empty() {
                stage::skeleton(width, no_like)
            } else {
                stage::empty(!d.query.is_empty(), kind)
            });
        } else {
            let mut head = stage::column();
            if d.selection.len() > 0 || d.selection.managing {
                head = head.child(self.css_selection(cx));
            }
            head = head.child(stage::heading(width, no_like));
            let classes = if no_like {
                vec!["stage-list", "no-like"]
            } else {
                vec!["stage-list"]
            };
            root = root.child(
                css::surface(head, css::DETAIL, "div", &classes)
                    .resolve_style(|e, _, _, _| e.rounded_b(px(0.)).border_b_0()),
            );
        }
        root.into_any_element()
    }
    fn css_selection(&self, cx: &mut Context<Self>) -> AnyElement {
        let d = self.detail.as_ref().unwrap();
        let known = d.batch.favorite;
        let mut actions = stage::row().flex_wrap().child(stage::button(
            "stream-batch-favorite",
            &["stage-mini-btn"],
            if known == Some(true) {
                "移出应用收藏"
            } else {
                "加入应用收藏"
            },
            if known == Some(true) {
                "heart-fill"
            } else {
                "heart"
            },
            known.is_none() && !d.batch.failed,
            Some(Rc::new(cx.listener(|s, _, _, cx| s.batch_favorite(cx)))),
        ));
        actions=actions
            .child(stage::button("stream-select-all",&["stage-mini-btn"],"全选","list-check",false,Some(Rc::new(cx.listener(|s,_,_,cx|s.batch_select(false,cx))))))
            .child(stage::button("stream-invert",&["stage-mini-btn"],"反选","list",false,Some(Rc::new(cx.listener(|s,_,_,cx|s.batch_select(true,cx))))))
            .child(stage::button("stream-append",&["stage-mini-btn"],"加入队列","list",d.selection.len()==0,Some(Rc::new(cx.listener(|s,_,_,cx|s.enqueue_batch(false,cx))))))
            .child(stage::button("stream-next",&["stage-mini-btn"],"下一首播放","list",d.selection.len()==0,Some(Rc::new(cx.listener(|s,_,_,cx|s.enqueue_batch(true,cx))))))
            .child(stage::button("stream-pick",&["stage-mini-btn"],"添加到歌单","plus",d.selection.len()==0,Some(Rc::new(cx.listener(|s,_,_,cx|s.batch_pick(cx))))));
        if self.ncm_enabled() && self.active_supports("addTracksToPlaylist") {
            actions = actions.child(stage::button(
                "stream-ncm-batch-add",
                &["stage-mini-btn"],
                "管理网易云歌单",
                "plus",
                false,
                Some(Rc::new(
                    cx.listener(|s, _, w, cx| s.ncm_batch(false, w, cx)),
                )),
            ));
        }
        actions = actions
            .child(stage::button(
                "stream-batch-remove",
                &["stage-mini-btn", "danger"],
                if self.ncm_owned_detail() {
                    "从歌单移除"
                } else {
                    "移除"
                },
                "minus-circle",
                false,
                Some(Rc::new(cx.listener(|s, _, w, cx| s.batch_remove(w, cx)))),
            ))
            .child(stage::button(
                "stream-selection-clear",
                &["stage-mini-btn", "ghost"],
                "取消",
                "times",
                false,
                Some(Rc::new(cx.listener(|s, _, _, cx| {
                    if let Some(d) = &mut s.detail {
                        d.selection = Default::default();
                        d.batch = Default::default();
                    }
                    cx.notify();
                }))),
            ));
        stage::surface(
            stage::row()
                .id("stream-selection-toolbar")
                .role(gpui::Role::Toolbar)
                .aria_label("批量操作")
                .child(stage::surface(
                    stage::row()
                        .child(stage::surface(div(), "span", &["stage-selection-dot"]))
                        .child(stage::text(
                            "span",
                            &[],
                            format!("已选 {} 首", d.selection.len()),
                        )),
                    "div",
                    &["stage-selection-left"],
                ))
                .child(stage::surface(actions, "div", &["stage-selection-actions"])),
            "div",
            &["stage-selection"],
        )
        .into_any_element()
    }
    pub(super) fn css_track(
        &mut self,
        i: usize,
        p: &BohrPalette,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let heart = self.row_heart(i, p, cx);
        let no_like = !self.shows_track_hearts();
        let Some(d) = &self.detail else {
            return div().into_any_element();
        };
        let display = d.parts.track_display(i).unwrap_or(i);
        let last = display + 1 == d.parts.len(d.total);
        let Some(track) = d.row(i).cloned() else {
            self.fetch(i, false, cx);
            return self.css_list_row(div().h(px(64.)).into_any_element(), display == 0, last, no_like);
        };
        let id = string(&track, "id");
        let part = d
            .parts
            .grouped(i)
            .then(|| track["mediaPart"]["index"].as_u64().unwrap_or(1) as usize);
        let title = if part.is_some() {
            string(&track["mediaPart"], "title")
        } else {
            string(&track, "title")
        };
        let current = self.current.as_ref().is_some_and(|(key, _)| key == &id);
        let selected = d.selection.contains(i);
        let element = div().id(("stream-row", i)).h(px(64.)).cursor_pointer();
        let focus_key = format!("streaming-focus-{}", gpui::Element::id(&element).unwrap());
        let focus = w
            .use_keyed_state(focus_key, cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let key_focus = focus.clone();
        let element = element
            .aria_label(format!(
                "{} · {}，按回车播放，空格选择",
                title,
                string(&track, "artist")
            ))
            .on_key_down(cx.listener(move |s, e: &gpui::KeyDownEvent, w, cx| {
                s.row_key(i,&key_focus,e,w,cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, e: &gpui::MouseDownEvent, w, cx| {
                    s.row_menu(i, e.position, w, cx);
                    cx.stop_propagation();
                }),
            )
            .on_click(cx.listener(move |s, e: &ClickEvent, _, cx|s.row_click(i,e,cx)));
        let play = Some(Rc::new(cx.listener(move |s, _, _, cx| {
            cx.stop_propagation();
            s.play(i, false, false, cx);
        })) as css::Click);
        let album_track = track.clone();
        let mut info_track = track.clone();
        if info_track["source"].as_str().is_none_or(str::is_empty) {
            if let Some(scope) = &d.scope {
                info_track["source"] = json!(scope.scope.provider);
            }
        }
        let open_title = Some(Rc::new(cx.listener(move |s, _, _, cx| {
            cx.stop_propagation();
            (s.signal)(Signal::TrackInfo(info_track.clone()));
        })) as css::Click);
        let artists = super::ncm_sections::track_artists(&track)
            .into_iter()
            .map(|artist| {
                let name = string(&artist, "name");
                let click = Rc::new(cx.listener(move |s, _, _, cx| {
                    cx.stop_propagation();
                    s.open_track_artist_ref(artist.clone(), cx);
                })) as css::Click;
                (name, Some(click))
            })
            .collect();
        let open_album = Some(Rc::new(cx.listener(move |s, _, _, cx| {
            cx.stop_propagation();
            s.open_track_album(&album_track, cx);
        })) as css::Click);
        let animate = self.rt.as_ref().is_some_and(|r| {
            match r.app().settings().snapshot().motion_preference {
                twilight_core::MotionPreference::Off | twilight_core::MotionPreference::Reduced => {
                    false
                }
                twilight_core::MotionPreference::System => !crate::app_controller::reduced_motion(),
                _ => true,
            }
        });
        let row = stage::TrackRow {
            element,
            focus: Some(focus),
            index: i,
            id,
            title: if d.selection.managing {format!("{}  {title}",if selected{"☑"}else{"☐"})}else{title},
            artists,
            album: string(&track, "album"),
            duration: track["duration"].as_f64().unwrap_or(0.),
            cover: self.css_cover(&track, twilight_core::ArtworkSize::Row),
            current,
            selected,
            part,
            previous_is_part: d.parts.previous_is_part(i),
            viewport: w.viewport_size().width.as_f32(),
            dark: p.is_dark,
            no_like,
            inert: false,
            animate,
            play,
            open_title,
            open_album,
            heart,
        };
        self.css_list_row(
            super::view::audit(&format!("stream-row-{i}"), row).into_any_element(),
            display == 0,
            last,
            no_like,
        )
    }
    pub(super) fn css_list_row(
        &self,
        row: AnyElement,
        first: bool,
        last: bool,
        no_like: bool,
    ) -> AnyElement {
        let content = div()
            .w_full()
            .when(first, |e| e.pt(px(6.)))
            .when(last, |e| e.pb(px(8.)))
            .child(row);
        let row = stage::list_strip(
            stage::rows_context(content.into_any_element()).into_any_element(),
            no_like,
            last,
        )
        .into_any_element();
        if last {
            div().w_full().child(row).child(stage::BottomSpace).into_any_element()
        } else {
            row
        }
    }
}
