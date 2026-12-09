//! Album detail layout follows the pinned Rhine DOM and keeps its scroll state.
use super::{
    view::{Palette, UiAction, formats, time},
    *,
};
use crate::home_text::TrackedText;
use gpui::{prelude::*, *};

impl RhineView {
    pub(super) fn album_detail(
        &mut self,
        w: f32,
        h: f32,
        s: f32,
        portrait: bool,
        locate_ready: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::from_tone(self.preferences.theme);
        let narrow = w <= 700.;
        let compact = w <= 1100.;
        let large = w >= 1700.;
        let edge = super::chrome::page_edge(w, portrait);
        let left = if portrait { edge } else { w * 0.60 };
        let top = if portrait {
            h * 0.50
        } else if large {
            210.
        } else if compact {
            132.
        } else {
            170.
        };
        let bottom = if portrait {
            28.
        } else if large {
            75.
        } else if compact {
            40.
        } else {
            52.
        };
        // The source reserves a 10px thin scrollbar plus its 5/9px padding,
        // then extends the outer viewport to keep the text's right brand edge.
        let padding = if portrait { 5. } else { 9. };
        let body_width = w - left - edge;
        let viewport_width = body_width + padding + 10.;
        let title_size = (w * 0.0245).clamp(24., 39.);
        let fact_label_size = if narrow {
            6.
        } else if large {
            9.
        } else {
            7.
        };
        let fact_label_height = if narrow {
            8.
        } else if large {
            12.
        } else {
            9.
        };
        let fact_size = if compact {
            10.
        } else if large {
            13.
        } else {
            11.
        };
        let fact_gap_x = if narrow {
            16.
        } else if compact {
            14.
        } else {
            18.
        };
        let fact_gap_y = if narrow {
            11.
        } else if compact {
            12.
        } else {
            14.
        };
        let tab_height = if compact {
            46.
        } else if large {
            50.
        } else {
            47.
        };
        let locate_target = self.locate.target();
        let mut locate_index = None;
        let Some(album) = self.selected_album() else {
            return div().into_any_element();
        };
        let first = album.tracks.first();
        let index = self
            .albums
            .iter()
            .position(|a| a.id == album.id)
            .unwrap_or(0);
        let facts = [
            (
                "RELEASE / 发行年份",
                album.year.map(|v| v.to_string()).unwrap_or("未提供".into()),
            ),
            ("ARTIST / 歌手", album.artist.clone()),
            (
                "GENRE / 流派",
                self.genres
                    .iter()
                    .find(|g| g.id == album.genre_id)
                    .map_or_else(|| album.genre_id.clone(), |g| g.name.clone()),
            ),
            (
                "VOLUMES / 内含 CD",
                if self.demo.active {
                    "—".into()
                } else {
                    format!("{} CD · {} 首", album.disc_count, album.track_count)
                },
            ),
            (
                "FORMAT / 文件格式",
                if self.demo.active {
                    "封面演示".into()
                } else {
                    formats(album)
                },
            ),
            (
                "RESOLUTION / 位深与采样率",
                first.map_or("未提供 / 未提供".into(), |t| {
                    format!(
                        "{} bit / {} kHz",
                        t.bits_per_sample.unwrap_or(0),
                        t.sample_rate.unwrap_or(0) as f64 / 1000.
                    )
                }),
            ),
            (
                "BITRATE / 码率",
                first
                    .and_then(|t| t.bitrate)
                    .map(|v| format!("{} kbps", v / 1000))
                    .unwrap_or("未提供".into()),
            ),
            ("DURATION / 总时长", time(album.total_duration)),
        ];
        let mut contents = div()
            .id("rhine-album-scroll")
            .font_family("Twilight Rhine Regular")
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .flex_shrink_0()
                    .text_size(px(if narrow { 7. } else { 8. }))
                    .line_height(px(if narrow { 9. } else { 10. }))
                    .h(px(14.))
                    .child(
                        TrackedText::new("rhine-album-overline", format!("ALBUM {:03}", index + 1))
                            .tracking(px(1.6)),
                    )
                    .when(
                        (self.row_navigation_step(-1) != 0 || self.row_navigation_step(1) != 0)
                            && super::album_model::has_artist_peer(album, &self.albums),
                        |d| {
                            d.child(
                                div()
                                    .flex()
                                    .gap(px(20.))
                                    .child(
                                        self.button(
                                            "rhine-detail-prev",
                                            "↑ 上一张",
                                            UiAction::Navigate(0, -1),
                                            cx,
                                        )
                                        .text_size(px(9.))
                                        .line_height(px(12.))
                                        .p_0(),
                                    )
                                    .child(
                                        self.button(
                                            "rhine-detail-next",
                                            "下一张 ↓",
                                            UiAction::Navigate(0, 1),
                                            cx,
                                        )
                                        .text_size(px(9.))
                                        .line_height(px(12.))
                                        .p_0(),
                                    ),
                            )
                        },
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .mt(px(if narrow { 12. } else { 18. }))
                    .text_size(px(title_size))
                    .line_height(px(title_size * 1.22))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(super::title::album(
                        &album.title,
                        title_size,
                        p.muted,
                        self.redaction.clone(),
                    )),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .mt(px(10.))
                    .mb(px(if narrow { 16. } else { 22. }))
                    .text_size(px(if narrow {
                        12.
                    } else if large {
                        17.
                    } else {
                        14.
                    }))
                    .line_height(px(if narrow {
                        16.
                    } else if large {
                        23.
                    } else {
                        19.
                    }))
                    .child(
                        self.redaction
                            .fractional_text(2, album.artist.clone(), false),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(p.ink)
                    .child(
                        div()
                            .border_b_1()
                            .border_color(p.line)
                            .py(px(if narrow { 15. } else { 19. }))
                            .flex()
                            .flex_wrap()
                            .gap_x(px(fact_gap_x))
                            .gap_y(px(fact_gap_y))
                            .children(facts.into_iter().enumerate().map(|(i, (label, value))| {
                                div()
                                    .w(px((body_width - fact_gap_x) * 0.5))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_size(px(fact_label_size))
                                            .line_height(px(fact_label_height))
                                            .text_color(p.muted)
                                            .child(
                                                TrackedText::new(
                                                    format!("rhine-album-fact-{i}"),
                                                    label,
                                                )
                                                .tracking(px(0.6)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .mt(px(5.))
                                            .text_size(px(fact_size))
                                            .line_height(px(fact_size * 1.5))
                                            .child(self.redaction.fractional_text(
                                                3 + i,
                                                value,
                                                false,
                                            )),
                                    )
                            })),
                    ),
            )
            // The visible tabs are painted after the scroll contents, clamped
            // to this viewport's top. This slot preserves CSS sticky flow.
            .child(div().flex_shrink_0().h(px(tab_height)));
        if self.tab_about {
            contents = contents.child(self.album_about(&album, body_width, portrait, cx));
        } else {
            if album.tracks.is_empty() {
                contents=contents.child(div().pt(px(24.)).text_size(px(12.)).child(div().font_weight(FontWeight::SEMIBOLD).child(if self.demo.active{"这是一张封面演示卡片"}else{"这个专辑还没有可播放曲目"})).child(div().my(px(14.)).text_color(p.muted).line_height(px(21.6)).child(if self.demo.active{"用于检查封面原始比例与卡片材质。扫描本地音乐库后，这里会显示真实曲目。"}else{"请检查音乐文件是否完整，并重新扫描音乐库。"})).child(self.button("rhine-empty-tracks-library","打开音乐库设置 ↗",UiAction::Settings(super::settings::Action::Open(Some(super::settings::Tab::Library))),cx).px_0().text_size(px(11.))));
            }
            let mut disc = 0;
            let mut child_index = 5;
            for (i, track) in album.tracks.iter().enumerate() {
                let current_disc = track.disc_number.unwrap_or(1);
                if album.disc_count > 1 && disc != current_disc {
                    disc = current_disc;
                    contents = contents.child(
                        div()
                            .mt(px(20. * s))
                            .mb(px(8. * s))
                            .text_size(px(10. * s))
                            .text_color(p.muted)
                            .child(format!("DISC {disc:02}")),
                    );
                    child_index += 1;
                }
                let locating = locate_target.as_ref().filter(|(id, _)| id == &track.id);
                if locating.is_some() {
                    locate_index = Some(child_index);
                }
                child_index += 1;
                let highlight = self.locate.opacity(&track.id);
                let playing = self
                    .playback
                    .current
                    .as_ref()
                    .is_some_and(|t| t.id == track.id && t.source == track.source);
                let action = UiAction::Emit(RhineAction::PlayAlbum {
                    album_id: album.id.clone(),
                    track_id: track.id.clone(),
                });
                contents = contents.child(
                    self.button(format!("rhine-track-{}", track.id), "", action, cx)
                        .relative()
                        .when_some(locating, |d, (_, focus)| {
                            d.track_focus(focus)
                                .focus_visible(|style| style)
                                .child(super::locate::Locate::focus_ring(focus.clone(), p.accent))
                        })
                        .when(highlight > 0., |d| {
                            d.bg(p.accent.opacity(0.2 * highlight)).child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .top_0()
                                    .bottom_0()
                                    .w(px(3.))
                                    .bg(p.accent.opacity(highlight)),
                            )
                        })
                        .w_full()
                        .flex_shrink_0()
                        .px_0()
                        .py(px(if large { 14. } else { 11. }))
                        .border_b_1()
                        .border_color(p.line)
                        .flex()
                        .items_center()
                        .gap(px(if compact { 6. } else { 9. }))
                        .when(playing, |d| d.text_color(p.accent))
                        .when(album.offline, |d| d.opacity(0.38))
                        .child(
                            div()
                                .w(px(if narrow {
                                    21.
                                } else if compact {
                                    20.
                                } else {
                                    23.
                                }))
                                .flex_shrink_0()
                                .text_size(px(if large { 11. } else { 9. }))
                                .line_height(px(if large { 14. } else { 12. }))
                                .text_color(p.muted)
                                .child(format!(
                                    "{:02}",
                                    track.track_number.unwrap_or(i as i64 + 1)
                                )),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(if large {
                                            14.
                                        } else if compact && !narrow {
                                            10.
                                        } else {
                                            11.
                                        }))
                                        .line_height(px(if large {
                                            19.
                                        } else if compact && !narrow {
                                            13.
                                        } else {
                                            14.
                                        }))
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .font_weight(FontWeight(500.))
                                        .child(self.redaction.text(11 + i, track.title.clone())),
                                )
                                .child(
                                    div()
                                        .text_size(px(if large { 10. } else { 8. }))
                                        .line_height(px(if large { 13. } else { 10. }))
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .text_color(p.muted)
                                        .mt(px(5. * s))
                                        .child(track.artist.clone()),
                                ),
                        )
                        .child(
                            div()
                                .w(px(if narrow {
                                    31.
                                } else if compact {
                                    30.
                                } else {
                                    40.
                                }))
                                .flex_shrink_0()
                                .text_size(px(7.))
                                .line_height(px(9.))
                                .text_right()
                                .text_color(p.muted)
                                .child(track.format.clone()),
                        )
                        .child(
                            div()
                                .w(px(if compact { 34. } else { 38. }))
                                .flex_shrink_0()
                                .text_size(px(if large { 11. } else { 9. }))
                                .line_height(px(if large { 14. } else { 12. }))
                                .text_color(p.muted)
                                .text_right()
                                .child(time(track.duration)),
                        ),
                );
            }
        }
        let scroll = self.detail_scroll.clone();
        let locate = self.locate.clone();
        let tabs_scroll = scroll.clone();
        let about = self.tab_about;
        let mut tabs = self
            .album_tabs(w, body_width, tab_height, cx)
            .into_any_element();
        let tabs_layer = canvas(
            move |bounds, window, cx| {
                if locate_ready
                    && let Some(row) =
                        locate_index.and_then(|index| tabs_scroll.bounds_for_item(index))
                {
                    locate.resolve(
                        Bounds::new(row.origin + tabs_scroll.offset(), row.size),
                        &tabs_scroll,
                        tab_height,
                    );
                    if locate.active() {
                        window.request_animation_frame();
                    }
                }
                let natural = tabs_scroll
                    .bounds_for_item(4)
                    .map_or(bounds.top(), |b| b.top());
                let y = (natural + tabs_scroll.offset().y).max(bounds.top());
                let position = point(bounds.left(), y);
                tabs.layout_as_root(
                    size(
                        AvailableSpace::Definite(px(body_width)),
                        AvailableSpace::Definite(px(tab_height)),
                    ),
                    window,
                    cx,
                );
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    tabs.prepaint_at(position, window, cx)
                });
                if cx
                    .try_global::<twilight_ui::audit::NativeUiAudit>()
                    .is_some()
                {
                    let audit = cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
                    audit.elements.insert(
                        "rhine-album-viewport".into(),
                        vec![[
                            bounds.left().as_f32(),
                            bounds.top().as_f32(),
                            bounds.size.width.as_f32(),
                            bounds.size.height.as_f32(),
                        ]],
                    );
                    audit.elements.insert(
                        "rhine-album-tabs".into(),
                        vec![[
                            position.x.as_f32(),
                            position.y.as_f32(),
                            body_width,
                            tab_height,
                        ]],
                    );
                    audit.values.insert(
                        "rhine-album-scroll".into(),
                        (-tabs_scroll.offset().y.as_f32()).to_string(),
                    );
                    audit
                        .values
                        .insert("rhine-album-about".into(), about.to_string());
                    audit.elements.insert(
                        "rhine-album-content".into(),
                        (0..tabs_scroll.children_count())
                            .filter_map(|i| tabs_scroll.bounds_for_item(i))
                            .map(|b| {
                                [
                                    b.left().as_f32(),
                                    (b.top() + tabs_scroll.offset().y).as_f32(),
                                    b.size.width.as_f32(),
                                    b.size.height.as_f32(),
                                ]
                            })
                            .collect(),
                    );
                }
                tabs
            },
            |bounds, mut tabs, window, cx| {
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    tabs.paint(window, cx)
                });
            },
        )
        .absolute()
        .inset_0();
        div()
            .id("rhine-album-reader")
            .capture_any_mouse_down(cx.listener(|v, _, _, cx| {
                v.locate.cancel();
                cx.notify();
            }))
            .capture_key_down(cx.listener(|v, _, _, cx| {
                v.locate.cancel();
                cx.notify();
            }))
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(viewport_width))
            .h(px((h - top - bottom).max(0.)))
            .child(
                contents
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .on_scroll(cx.listener(|v, _, _, cx| {
                        v.locate.cancel();
                        cx.notify();
                    }))
                    .pr(px(padding + 10.)),
            )
            .child(self.redaction.layer(p.ink))
            .child(self.locate.input_layer())
            .child(tabs_layer)
            .child(
                div().absolute().right_0().top_0().bottom_0().child(
                    twilight_ui::OverlayScrollbar::from_scroll_handle(
                        "rhine-album-scrollbar",
                        &scroll,
                    )
                    .near(true),
                ),
            )
            .into_any_element()
    }

    fn album_tabs(&self, w: f32, width: f32, height: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = Palette::from_tone(self.preferences.theme);
        let small = w <= 1100.;
        let size = if small {
            10.
        } else if w >= 1700. {
            14.
        } else {
            11.
        };
        let line = if small {
            13.
        } else if w >= 1700. {
            17.
        } else {
            14.
        };
        let veil: Hsla = if self.preferences.theme == twilight_gpu_fx::rhine::ArchiveTone::Night {
            rgb(0x0a1525).opacity(0.75)
        } else {
            rgb(0xece9e1).opacity(0.75)
        }
        .into();
        let mut buttons = div()
            .relative()
            .flex()
            .items_center()
            .gap(px(if small { 14. } else { 22. }))
            .pt(px(6.))
            .h_full()
            .border_b_1()
            .border_color(p.line)
            .bg(veil);
        for (about, id, number, label) in [
            (false, "rhine-tab-tracks", "01", "歌单"),
            (true, "rhine-tab-about", "02", "专辑介绍"),
        ] {
            let focus = self.album_tab_focus(about, cx);
            buttons = buttons.child(
                self.button(id, "", UiAction::Tab(about), cx)
                    .track_focus(&focus)
                    .tab_stop(self.tab_about == about)
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        window.focus(&focus, cx)
                    })
                    .on_key_down(cx.listener(|v, e: &KeyDownEvent, window, cx| {
                        let next = match e.keystroke.key.as_str() {
                            "home" => Some(false),
                            "end" => Some(true),
                            "left" | "right" => Some(!v.tab_about),
                            _ => None,
                        };
                        if let Some(about) = next {
                            v.act(UiAction::Tab(about), cx);
                            window.focus(&v.album_tab_focus(about, cx), cx);
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    }))
                    .role(Role::Tab)
                    .aria_selected(self.tab_about == about)
                    .relative()
                    .px_0()
                    .pt(px(15.))
                    .pb(px(11.))
                    .flex()
                    .items_baseline()
                    .gap(px(8.))
                    .text_size(px(size))
                    .line_height(px(line))
                    .text_color(if self.tab_about == about {
                        p.ink
                    } else {
                        p.muted
                    })
                    .child(div().text_size(px(8.)).line_height(px(10.)).child(number))
                    .child(label)
                    .when(self.tab_about == about, |d| {
                        d.child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .bottom(px(-1.))
                                .h(px(2.))
                                .bg(p.ink),
                        )
                    }),
            );
        }
        let handle = self.detail_scroll.clone();
        let locate = self.locate.clone();
        div()
            .id("rhine-album-tab-bar")
            .relative()
            .w(px(width))
            .h(px(height))
            .occlude()
            .on_scroll(move |event, window, cx| {
                locate.cancel();
                let offset = handle.offset();
                let dy = event.delta.pixel_delta(px(16.)).y;
                handle.set_offset(point(
                    offset.x,
                    (offset.y + dy).clamp(-handle.max_offset().y, px(0.)),
                ));
                window.refresh();
                cx.stop_propagation();
            })
            .child(twilight_ui::BackdropBlur::new(
                "rhine-album-tabs-blur",
                px(18.),
            ))
            .child(buttons)
    }

    pub(super) fn album_caption(&self, w: f32, h: f32, portrait: bool, alpha: f32) -> AnyElement {
        let p = Palette::from_tone(self.preferences.theme);
        let index = self
            .albums
            .iter()
            .position(|a| Some(a.id.as_str()) == self.scene.album_at(self.scene.selected))
            .unwrap_or(0)
            + 1;
        div()
            .absolute()
            .opacity(alpha)
            .left(px(super::chrome::page_edge(w, portrait)))
            .when(portrait, |d| d.top(px(h * 0.43)))
            .when(!portrait, |d| d.bottom(px(82.)))
            .text_color(p.ink)
            .child(
                div()
                    .text_size(px(if w <= 700. { 9. } else { 12. }))
                    .line_height(px(if w <= 700. { 12. } else { 16. }))
                    .child(
                        TrackedText::new("rhine-album-caption", format!("ALBUM / {index:03}"))
                            .tracking(px(2.)),
                    ),
            )
            .when(!portrait && w > 700., |d| {
                d.child(
                    div()
                        .mt(px(10.))
                        .text_size(px(if w <= 1100. { 8. } else { 9. }))
                        .line_height(px(12.))
                        .text_color(p.muted)
                        .child("拖动卡片，查看完整封面"),
                )
            })
            .into_any_element()
    }
}
