//! Electron RadioPodcastPage's podcast workspace (including its container breakpoints).
use super::*;
use RadioPodcastAction as A;

fn marker(label: &'static str, p: &HubPalette) -> gpui::Div {
    div()
        .text_size(px(10.))
        .line_height(px(12.))
        .font_weight(FontWeight::BOLD)
        .text_color(p.primary)
        .child(label)
}
fn heading(label: impl Into<SharedString>, sz: f32, p: &HubPalette) -> gpui::Div {
    div()
        .text_size(px(sz))
        .line_height(px(sz * 1.18))
        .font_weight(FontWeight::BOLD)
        .text_color(p.fg)
        .child(label.into())
}
pub(super) fn card(p: &HubPalette) -> gpui::Div {
    div()
        .border_1()
        .border_color(p.card_border)
        .rounded(px(20.))
        .bg(p.card_bg.opacity(0.82))
        .shadow(vec![gpui::BoxShadow {
            color: p.fg.opacity(0.05),
            offset: point(px(0.), px(14.)),
            blur_radius: px(36.),
            spread_radius: px(0.),
            inset: false,
        }])
}
fn icon(slot: ThemeIconSlot, size: f32, p: &HubPalette) -> AnyElement {
    ThemeIcon::new(slot)
        .size(px(size))
        .color(p.primary)
        .into_any_element()
}
fn audited(id: impl Into<String>, content: impl IntoElement) -> gpui::Div {
    let id = id.into();
    div()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(id.clone(), b, cx))
        .child(content)
}
pub(super) fn button(
    id: impl Into<String>,
    label: impl Into<SharedString>,
    glyph: Option<ThemeIconSlot>,
    primary: bool,
    h: f32,
    disabled: bool,
    a: A,
    actions: &RadioPodcastActions,
    p: &HubPalette,
) -> AnyElement {
    let id = id.into();
    let cb = actions.clone();
    let keys = cb.clone();
    let key_action = a.clone();
    let fg = if primary { gpui::white() } else { p.fg };
    let (bg, border, hover) = (p.card_bg, p.card_border, p.primary.opacity(0.38));
    let quiet_tab = id.starts_with("rp-tab-") && !primary;
    let gold = p.primary;
    let action = div()
        .id(SharedString::from(id.clone()))
        .role(gpui::Role::Button)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(7.))
        .min_h(px(h))
        .px(px(if h <= 28. { 8. } else { 12. }))
        .rounded(px(10.))
        .border_1()
        .border_color(if primary {
            gold
        } else if quiet_tab {
            gpui::transparent_black()
        } else {
            border
        })
        .bg(if primary {
            gold
        } else if quiet_tab {
            gpui::transparent_black()
        } else {
            bg
        })
        .when(primary, |v| {
            v.shadow(vec![gpui::BoxShadow {
                color: gold.opacity(0.20),
                offset: point(px(0.), px(7.)),
                blur_radius: px(18.),
                spread_radius: px(0.),
                inset: false,
            }])
        })
        .text_color(fg)
        .text_size(px(if h <= 28. { 11. } else { 13. }))
        .font_weight(FontWeight::SEMIBOLD)
        .when(!disabled, |v| {
            v.cursor_pointer()
                .focusable()
                .tab_stop(true)
                .focus_visible(move |s| s.border_color(hover))
                .on_key_down(move |e, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "space" | "enter") {
                        w.prevent_default();
                        cx.stop_propagation();
                        keys.emit(&key_action);
                    }
                })
                .hover(move |s| s.border_color(hover))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    cb.emit(&a);
                })
        })
        .when(disabled, |v| v.opacity(0.52))
        .when_some(glyph, |v, g| {
            v.child(ThemeIcon::new(g).size(px(14.)).color(fg))
        })
        .child(label.into());
    audited(id, action).into_any_element()
}
fn duration(s: f64) -> String {
    if !s.is_finite() || s <= 0. {
        return "—".into();
    }
    let n = s.floor() as u64;
    if n >= 3600 {
        format!("{}:{:02}:{:02}", n / 3600, (n / 60) % 60, n % 60)
    } else {
        format!("{}:{:02}", n / 60, n % 60)
    }
}
fn badge(locale: twilight_ui::UiLocale, ep: &PodcastEpisodeItem) -> Option<String> {
    if !(ep.duration_sec.is_finite()
        && ep.duration_sec > 0.
        && ep.progress_sec.is_finite()
        && ep.progress_sec > 0.)
    {
        return None;
    }
    let ratio = ep.progress_sec / ep.duration_sec;
    Some(if ratio >= 0.95 {
        twilight_ui::l(locale, "已听完", "Played").into()
    } else if locale.is_en() {
        format!("{:0.0}%", (ratio * 100.).round())
    } else {
        format!("进度 {:0.0}%", (ratio * 100.).round())
    })
}
fn pill(label: impl Into<SharedString>, p: &HubPalette) -> gpui::Div {
    div()
        .flex_shrink_0()
        .rounded(px(99.))
        .px(px(7.))
        .py(px(2.))
        .bg(p.primary.opacity(0.11))
        .text_color(p.primary)
        .text_size(px(11.))
        .line_height(px(16.5))
        .font_weight(FontWeight::SEMIBOLD)
        .child(label.into())
}
fn advanced(
    locale: twilight_ui::UiLocale,
    ep: &PodcastEpisodeItem,
    sid: &str,
    i: usize,
    model: &RadioPodcastPageModel,
    actions: &RadioPodcastActions,
    p: &HubPalette,
) -> AnyElement {
    let progress = if ep.duration_sec > 0. {
        (ep.progress_sec / ep.duration_sec * 100.).clamp(0., 100.)
    } else {
        0.
    };
    let target = sid.to_owned();
    let guid = ep.guid.clone();
    let dur = ep.duration_sec;
    let bus = actions.clone();
    let bar = ProgressScrubBar::new(format!("pod-prog-{i}"), progress).on_scrub(
        move |v, commit, _, _| {
            if commit && dur > 0. {
                bus.emit(&A::SeekEpisodeProgress {
                    podcast_id: target.clone(),
                    guid: guid.clone(),
                    position_sec: v * dur / 100.,
                });
            }
        },
    );
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .p(px(10.))
        .rounded(px(10.))
        .border_1()
        .border_color(p.card_border)
        .bg(p.subtle_bg)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.))
                .child(div().text_size(px(12.)).child(twilight_ui::l(
                    locale,
                    "播放速度",
                    "Playback Speed",
                )))
                .children(
                    [0.75, 1., 1.25, 1.5, 2.]
                        .into_iter()
                        .enumerate()
                        .map(|(j, r)| {
                            button(
                                format!("pod-rate-{j}"),
                                format!("{r}×"),
                                None,
                                (r - model.playback_rate).abs() < 0.01,
                                28.,
                                false,
                                A::SetPlaybackRate(r),
                                actions,
                                p,
                            )
                        }),
                )
                .child(button(
                    format!("pod-done-{i}"),
                    if ep.completed {
                        twilight_ui::l(locale, "标记未听", "Mark Unplayed")
                    } else {
                        twilight_ui::l(locale, "标记为已听完", "Mark Played")
                    },
                    None,
                    false,
                    28.,
                    false,
                    A::ToggleEpisodeCompleted {
                        podcast_id: sid.into(),
                        guid: ep.guid.clone(),
                    },
                    actions,
                    p,
                )),
        )
        .when(dur > 0., |v| v.child(audited(format!("pod-prog-{i}"), bar)))
        .into_any_element()
}

pub(super) fn page(
    m: &RadioPodcastPageModel,
    actions: &RadioPodcastActions,
    w: &mut Window,
    cx: &mut App,
    p: &HubPalette,
) -> AnyElement {
    let locale = twilight_ui::ActiveLocaleState::current(cx);
    let viewport: f32 = w.viewport_size().width.into();
    let actual = w.use_keyed_state("podcast-pane-width", cx, |_, _| viewport);
    let available = *actual.read(cx);
    let pad = if viewport <= 680. {
        16.
    } else {
        (viewport * 0.05).clamp(24., 72.)
    };
    let inner = (available - 2. * pad).min(1180.).max(0.);
    let narrow = viewport <= 680. || inner <= 680.;
    let medium = viewport <= 880. || inner <= 880.;
    let opts = w.use_keyed_state(
        "podcast-episode-options",
        cx,
        |_, _| None::<(String, String)>,
    );
    let options = opts.read(cx).clone();
    let fh = make_focus_handle("pod-feed-in", w, cx);
    let input = actions.clone();
    let scroll = w
        .use_keyed_state("podcast-area-scroll", cx, |_, _| ScrollHandle::new())
        .read(cx)
        .clone();
    let tabs = div()
        .flex()
        .items_center()
        .p(px(4.))
        .gap(px(3.))
        .rounded(px(13.))
        .border_1()
        .border_color(p.card_border)
        .bg(p.card_bg.opacity(0.74))
        .child(button(
            "rp-tab-radio",
            twilight_ui::l(locale, "电台", "Radio"),
            None,
            m.tab==RadioPodcastTab::Radio,
            34.,
            false,
            A::SelectTab(RadioPodcastTab::Radio),
            actions,
            p,
        ))
        .child(button(
            "rp-tab-podcast",
            twilight_ui::l(locale, "播客", "Podcasts"),
            Some(ThemeIconSlot::NavigationArtists),
            m.tab==RadioPodcastTab::Podcast,
            34.,
            false,
            A::SelectTab(RadioPodcastTab::Podcast),
            actions,
            p,
        ));
    let header = div()
        .flex()
        .when(medium, |v| v.flex_col().items_start())
        .when(!medium, |v| v.items_center().justify_between())
        .gap(px(if narrow { 14. } else { 20. }))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(marker("ONLINE LISTENING", p))
                .child(heading(
                    twilight_ui::l(locale, "电台与播客", "Radio & Podcasts"),
                    (viewport * 0.03).clamp(25., 34.),
                    p,
                )),
        )
        .child(tabs);
    let mut body = div()
        .flex()
        .flex_col()
        .gap(px(18.))
        .min_w_0()
        .w_full()
        .max_w(px(1180.))
        .mx_auto()
        .text_color(p.fg)
        .child(div().mb(px(10.)).child(header));
    if m.tab==RadioPodcastTab::Radio {
        if let Some(msg)=m.error.as_ref().or(m.directory_error.as_ref()) {body=body.child(hub_banner(msg.clone(),true,p));}
        if let Some(msg)=&m.notice {body=body.child(hub_banner(msg.clone(),msg.starts_with("没有新增电台"),p));}
        let content=super::render_radio_workspace(m,actions,w,cx,p,inner);
        return frame_page(body.child(content),actual,scroll,pad,viewport);
    }
    let f = div()
        .flex()
        .when(narrow, |v| v.flex_col())
        .flex_1()
        .min_w_0()
        .gap(px(8.))
        .child(
            div().min_w_0().when(!narrow, |v| v.flex_1()).child(
                BohrInput::new("pod-feed-url", m.podcast_feed_input.clone())
                    .placeholder("https://example.com/feed.xml")
                    .track_focus(fh)
                    .w_full()
                    .on_change(move |v, w, _| {
                        input.emit(&A::UpdateFeedUrl(v));
                        w.refresh();
                    }),
            ),
        )
        .child(button(
            "pod-subscribe",
            twilight_ui::l(locale, "订阅", "Subscribe"),
            None,
            true,
            36.,
            m.form_busy || m.podcast_busy,
            A::SubscribeFeed,
            actions,
            p,
        ))
        .child(button(
            "pod-refresh-all",
            twilight_ui::l(locale, "刷新全部", "Refresh All"),
            None,
            false,
            36.,
            m.form_busy || m.podcast_busy,
            A::RefreshAllFeeds,
            actions,
            p,
        ));
    let subscribe = card(p)
        .flex()
        .when(medium, |v| v.flex_col())
        .when(!medium, |v| v.items_center())
        .gap(px(if medium { 16. } else { 24. }))
        .px(px(22.))
        .py(px(20.))
        .child(
            div()
                .flex()
                .gap(px(11.))
                .when(!medium, |v| v.w(px(((inner - 70.) * 0.4).max(220.))))
                .child(
                    div()
                        .size(px(32.))
                        .rounded(px(10.))
                        .bg(p.primary.opacity(0.13))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(ThemeIconSlot::NavigationRadio, 16., p)),
                )
                .child(heading(
                    twilight_ui::l(locale, "订阅播客", "Subscribe to Podcast"),
                    15.,
                    p,
                )),
        )
        .child(f);
    let mut library = card(p)
        .flex()
        .flex_col()
        .p(px(16.))
        .when(!narrow, |v| v.w(px(310.)).flex_shrink_0())
        .when(narrow, |v| v.w_full())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .pb(px(14.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .child(marker("SUBSCRIPTIONS", p))
                        .child(heading(
                            twilight_ui::l(locale, "我的订阅", "Subscriptions"),
                            17.,
                            p,
                        )),
                )
                .child(pill(m.subscriptions.len().to_string(), p)),
        );
    if m.subscriptions.is_empty() {
        library = library.child(
            div()
                .text_size(px(13.))
                .line_height(px(17.55))
                .text_color(p.fg_muted)
                .child(twilight_ui::l(locale, "暂无订阅", "No subscriptions yet")),
        )
    }
    for (i, s) in m.subscriptions.iter().enumerate() {
        let selected = m.selected_podcast_id.as_deref() == Some(s.id.as_str());
        let sid = s.id.clone();
        let cb = actions.clone();
        let hover = p.primary.opacity(0.06);
        let keys = cb.clone();
        let key_id = sid.clone();
        let id = format!("pod-open-{i}");
        let op = div()
            .flex_1()
            .min_w_0()
            .on_children_prepainted({
                let id = id.clone();
                move |b, _, cx| twilight_ui::audit::record(id.clone(), b, cx)
            })
            .child(
                div()
                    .id(SharedString::from(id))
                    .role(gpui::Role::Button)
                    .focusable()
                    .tab_stop(true)
                    .p(px(4.))
                    .flex()
                    .flex_col()
                    .cursor_pointer()
                    .gap(px(3.))
                    .on_click(move |_, _, _| cb.emit(&A::SelectPodcast(sid.clone())))
                    .on_key_down(move |e, w, cx| {
                        if matches!(e.keystroke.key.as_str(), "space" | "enter") {
                            w.prevent_default();
                            cx.stop_propagation();
                            keys.emit(&A::SelectPodcast(key_id.clone()));
                        }
                    })
                    .child(
                        div()
                            .text_size(px(13.))
                            .line_height(px(17.55))
                            .font_weight(FontWeight::BOLD)
                            .truncate()
                            .child(s.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .line_height(px(16.5))
                            .text_color(p.fg_muted)
                            .child(if locale.is_en() {
                                format!("{} episodes", s.episode_count)
                            } else {
                                format!("{} 集", s.episode_count)
                            }),
                    ),
            );
        library = library.child(
            div()
                .id(("pod-sub-item", i))
                .flex()
                .items_center()
                .gap(px(8.))
                .min_w_0()
                .p(px(11.))
                .rounded(px(11.))
                .border_1()
                .border_color(if selected {
                    p.primary.opacity(0.32)
                } else {
                    gpui::transparent_black()
                })
                .when(selected, |v| v.bg(p.primary.opacity(0.10)))
                .when(!selected, |v| v.hover(move |v| v.bg(hover)))
                .child(op)
                .child(button(
                    format!("pod-unsub-{i}"),
                    twilight_ui::l(locale, "取消订阅", "Unsubscribe"),
                    None,
                    false,
                    28.,
                    m.podcast_busy,
                    A::UnsubscribeFeed(s.id.clone()),
                    actions,
                    p,
                )),
        );
    }
    let selected = m
        .subscriptions
        .iter()
        .find(|s| Some(s.id.as_str()) == m.selected_podcast_id.as_deref());
    let panel = if let Some(s) = selected {
        let mut epanel = card(p)
            .flex()
            .flex_col()
            .min_h(px(390.))
            .min_w_0()
            .p(px((viewport * 0.03).clamp(18., 28.)))
            .child(
                div()
                    .flex()
                    .when(narrow, |v| v.flex_col().items_start())
                    .when(!narrow, |v| v.items_start().justify_between())
                    .gap(px(16.))
                    .mb(px(18.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(marker("EPISODES", p))
                            .child(heading(s.title.clone(), 22., p))
                            .when_some(s.author.clone(), |v, author| {
                                v.child(
                                    div()
                                        .text_size(px(13.))
                                        .line_height(px(17.55))
                                        .text_color(p.fg_muted)
                                        .child(author),
                                )
                            })
                            .when_some(s.last_error.clone(), |v, e| {
                                v.child(hub_banner(e, true, p))
                            }),
                    )
                    .child(button(
                        "pod-ref-one",
                        twilight_ui::l(locale, "刷新", "Refresh"),
                        Some(ThemeIconSlot::NavigationRefresh),
                        false,
                        36.,
                        m.podcast_busy,
                        A::RefreshFeed(s.id.clone()),
                        actions,
                        p,
                    )),
            );
        if s.episodes.is_empty() {
            epanel = epanel.child(
                div()
                    .text_size(px(13.))
                    .line_height(px(17.55))
                    .text_color(p.fg_muted)
                    .child(twilight_ui::l(
                        locale,
                        "这个播客还没有可播放的剧集",
                        "No playable episodes in this podcast yet",
                    )),
            )
        }
        for (i, ep) in s.episodes.iter().enumerate() {
            let sid = s.id.clone();
            let guid = ep.guid.clone();
            let key = (sid.clone(), guid.clone());
            let open = options.as_ref() == Some(&key);
            let toggle = {
                let opts = opts.clone();
                move |w: &mut Window, cx: &mut App| {
                    opts.update(cx, |a, _| {
                        *a = if a.as_ref() == Some(&key) {
                            None
                        } else {
                            Some(key.clone())
                        }
                    });
                    w.refresh();
                }
            };
            let keyboard = toggle.clone();
            let row = div()
                .id(("pod-episode", i))
                .focusable()
                .tab_stop(true)
                .on_mouse_down(MouseButton::Right, move |_, w, cx| {
                    cx.stop_propagation();
                    toggle(w, cx);
                })
                .on_key_down(move |e, w, cx| {
                    if e.keystroke.key == "contextmenu"
                        || (e.keystroke.key == "f10" && e.keystroke.modifiers.shift)
                    {
                        cx.stop_propagation();
                        keyboard(w, cx);
                    }
                })
                .py(px(13.))
                .when(i > 0, |v| {
                    v.mt(px(7.)).border_t_1().border_color(p.card_border)
                })
                .child(
                    div()
                        .flex()
                        .gap(px(14.))
                        .when(narrow, |v| v.flex_col().items_start())
                        .when(!narrow, |v| v.items_center().justify_between())
                        .child(
                            div()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(3.))
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .line_height(px(17.55))
                                        .line_height(px(18.))
                                        .font_weight(FontWeight::BOLD)
                                        .child(ep.title.clone()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(14.))
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .line_height(px(16.5))
                                                .text_color(p.fg_muted)
                                                .child(duration(ep.duration_sec)),
                                        )
                                        .when_some(badge(locale, ep), |v, text| v.child(pill(text, p))),
                                ),
                        )
                        .child(button(
                            format!("pod-play-{i}"),
                            twilight_ui::l(locale, "播放", "Play"),
                            Some(ThemeIconSlot::PlaybackPlay),
                            true,
                            34.,
                            false,
                            A::PlayEpisode {
                                podcast_id: sid,
                                guid,
                            },
                            actions,
                            p,
                        )),
                )
                .when(open, |v| v.child(advanced(locale, ep, &s.id, i, m, actions, p)));
            epanel = epanel.child(audited(format!("pod-row-{i}"), row));
        }
        epanel
    } else {
        div()
            .min_h(px(390.))
            .rounded(px(20.))
            .border_1()
            .border_dashed()
            .border_color(p.card_border)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .child(
                div()
                    .size(px(42.))
                    .rounded(px(13.))
                    .bg(p.primary.opacity(0.13))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(ThemeIconSlot::NavigationArtists, 20., p)),
            )
            .child(heading(
                twilight_ui::l(locale, "选择一个播客", "Select a Podcast"),
                17.,
                p,
            ))
    };
    let layout = div()
        .flex()
        .when(narrow, |v| v.flex_col())
        .when(!narrow, |v| v.items_start())
        .gap(px(18.))
        .child(library)
        .child(
            panel
                .when(!narrow, |v| v.flex_1())
                .when(narrow, |v| v.w_full()),
        );
    if let Some(err) = &m.error {
        body = body.child(hub_banner(err.clone(), true, p))
    }
    frame_page(body.child(subscribe).child(layout),actual,scroll,pad,viewport)
}
fn frame_page(body:gpui::Div, actual:gpui::Entity<f32>, scroll:ScrollHandle,pad:f32,viewport:f32)->AnyElement {
    let measure = actual.clone();
    div()
        .size_full()
        .relative()
        .on_children_prepainted(move |b, w, cx| {
            if let Some(bounds) = b.first() {
                let width = f32::from(bounds.size.width);
                if width > 1. && (width - *measure.read(cx)).abs() > 1. {
                    measure.update(cx, |v, _| *v = width);
                    w.refresh();
                }
            }
        })
        .child(
            div()
                .id("radio-podcast-scroll")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .px(px(pad))
                .pt(px(if viewport <= 680. { 90. } else { 52. }))
                .pb(px(132.))
                .child(body),
        )
        .child(
            div()
                .absolute()
                .right(px(2.))
                .top(px(8.))
                .bottom(px(8.))
                .child(OverlayScrollbar::from_scroll_handle("pod-scrollbar", &scroll).near(true)),
        )
        .into_any_element()
}
