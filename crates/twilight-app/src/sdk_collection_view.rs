use super::*;
use twilight_ui::{
    BohrSlider,
    settings_text_input::{InlineInputOptions, SettingsTextInput},
};
#[derive(Clone, Copy)]
struct C {
    bg: Hsla,
    surface: Hsla,
    ink: Hsla,
    muted: Hsla,
    line: Hsla,
    accent: Hsla,
    on: Hsla,
}
impl C {
    fn new(n: bool) -> Self {
        let a = if n {
            [
                0x191e19, 0x242c23, 0xedf0e5, 0xb0bba7, 0x3a4637, 0xc4d7a7, 0x1c2a19,
            ]
        } else {
            [
                0xf5f3ed, 0xeae7df, 0x292d26, 0x686d61, 0xd9d9cf, 0x3c5937, 0xffffff,
            ]
        }
        .map(|v| rgb(v).into());
        Self {
            bg: a[0],
            surface: a[1],
            ink: a[2],
            muted: a[3],
            line: a[4],
            accent: a[5],
            on: a[6],
        }
    }
}
fn word(s: impl Into<SharedString>, z: f32, c: Hsla) -> Div {
    div()
        .text_size(px(z))
        .line_height(px(z * 1.6))
        .text_color(c)
        .child(s.into())
}
fn ell(d: Div) -> Div {
    d.min_w_0()
        .overflow_hidden()
        .text_ellipsis()
        .whitespace_nowrap()
}
fn eyebrow(s: &'static str, p: C) -> Stateful<Div> {
    div()
        .flex()
        .h(px(24.))
        .items_end()
        .pb(px(1.))
        .gap(px(1.76))
        .id(SharedString::from(format!("sdk-eyebrow-{s}")))
        .aria_label(s)
        .children(s.chars().map(|ch| {
            word(
                if ch == ' ' {
                    "\u{a0}".to_owned()
                } else {
                    ch.to_string()
                },
                11.,
                p.muted,
            )
            .font_weight(FontWeight::SEMIBOLD)
        }))
}
fn range(
    key: &'static str,
    label: &'static str,
    method: &'static str,
    value: f64,
    max: f64,
    step: f64,
    on: bool,
    p: C,
    v: WeakEntity<View>,
) -> Stateful<Div> {
    div()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(key.into(), b, cx))
        .id(key)
        .role(Role::Slider)
        .aria_label(label)
        .when(on, |d| {
            d.focusable()
                .tab_stop(true)
                .focus_visible(move |s| s.border_1().border_color(p.accent))
                .on_key_down(move |ev, _, cx| {
                    let next = match ev.keystroke.key.as_str() {
                        "right" | "up" => value + step,
                        "left" | "down" => value - step,
                        "home" => 0.,
                        "end" => max,
                        "pageup" => value + (max / 10.).max(step),
                        "pagedown" => value - (max / 10.).max(step),
                        _ => return,
                    };
                    cx.stop_propagation();
                    let _ = v.update(cx, |v, cx| {
                        v.action(Task::Play(method, json!({"value":next.clamp(0.,max)})), cx)
                    });
                })
        })
}
fn button(
    id: String,
    label: &str,
    p: C,
    active: bool,
    primary: bool,
    z: f32,
    v: WeakEntity<View>,
    f: impl Fn(&mut View, &mut Context<View>) + 'static,
) -> Stateful<Div> {
    let audit = id.clone();
    let mut d = div()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(audit.clone(), b, cx))
        .id(SharedString::from(id))
        .role(Role::Button)
        .aria_label(label.to_owned())
        .px(px(if z < 15. { 9. } else { 12. }))
        .py(px(7.))
        .rounded(px(6.))
        .border_1()
        .border_color(if primary { p.accent } else { p.line })
        .bg(if primary { p.accent } else { p.bg })
        .text_size(px(z))
        .line_height(px(z * 1.6))
        .text_color(if primary { p.on } else { p.ink })
        .child(label.to_string());
    if active {
        d = d
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .focus_visible(move |s| s.border_color(p.accent))
            .hover(move |s| s.bg(if primary { p.accent } else { p.surface }))
            .on_click(move |_, _, cx| {
                let _ = v.update(cx, |v, cx| f(v, cx));
            })
    } else {
        d = d.opacity(0.45)
    }
    d
}
fn item(
    id: String,
    content: impl IntoElement,
    p: C,
    name: &str,
    v: WeakEntity<View>,
    f: Task,
) -> AnyElement {
    let audit = id.clone();
    div()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(audit.clone(), b, cx))
        .id(SharedString::from(id))
        .role(Role::Button)
        .aria_label(name.to_string())
        .focusable()
        .tab_stop(true)
        .cursor_pointer()
        .focus_visible(move |s| s.bg(p.surface))
        .on_click(move |_, _, cx| {
            let _ = v.update(cx, |v, cx| v.action(f.clone(), cx));
        })
        .child(content)
        .into_any_element()
}
impl View {
    pub(in crate::app_controller) fn night(&self) -> bool {
        self.night
    }
    fn track_list(&self, values: &[Value], queue: bool, p: C, v: WeakEntity<Self>) -> AnyElement {
        let mut list = div().flex().flex_col().w_full();
        let ids: Vec<_> = values.iter().map(|t| t["id"].clone()).collect();
        for (i, t) in values.iter().enumerate() {
            let title = txt(t, "title", "");
            let active = queue
                && t["queueEntryId"].is_string()
                && t["queueEntryId"] == self.player["currentTrack"]["queueEntryId"];
            let task = if queue {
                Task::Play("player.playQueue", json!({"entryId":t["queueEntryId"]}))
            } else if let Some(id) = &self.album_id {
                Task::Play("player.play", json!({"id":t["id"],"albumId":id}))
            } else {
                Task::Play("player.play", json!({"id":t["id"],"ids":ids}))
            };
            let row = div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(2.))
                .py(px(10.))
                .when(i > 0, |d| d.border_t_1().border_color(p.line))
                .child(word(format!("{:02}", i + 1), 12., p.muted).w(px(28.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            ell(word(
                                title.to_string(),
                                14.,
                                if active { p.accent } else { p.ink },
                            ))
                            .font_weight(FontWeight::MEDIUM),
                        )
                        .child(ell(word(
                            txt(t, "artist", "未知艺术家").to_string(),
                            12.5,
                            p.muted,
                        ))),
                )
                .child(word(
                    time(t["duration"].as_f64().unwrap_or(0.)),
                    12.,
                    p.muted,
                ));
            list = list.child(item(
                format!("sdk-{}-{i}", if queue { "queue" } else { "track" }),
                row,
                p,
                title,
                v.clone(),
                task,
            ));
        }
        list.into_any_element()
    }
}
// The SDK page lives in an ordinary scrollable document in Electron. Keep its
// native gutter in the layout, including drag, arrow and page-click behavior.
fn document_bar(
    sc: ScrollHandle,
    height: f32,
    night: bool,
    drag: Rc<std::cell::Cell<Option<(f32, f32)>>>,
) -> AnyElement {
    let total = sc.max_offset().y.as_f32().max(0.);
    let available = (height - 34.).max(1.);
    let thumb = (available * height / (height + total)).clamp(20., available.max(20.));
    let travel = (available - thumb).max(1.);
    let old = (-sc.offset().y.as_f32()).clamp(0., total);
    let y = 17. + old / total.max(1.) * travel;
    let tc = if night { 0x454545 } else { 0xfcfcfc };
    let ink = if night { 0xaaaaaa } else { 0x888888 };
    let moving = drag.clone();
    let h = sc.clone();
    let events = canvas(
        |_, _, _| (),
        move |_, _, w, _| {
            let (m, sc) = (moving.clone(), h.clone());
            w.on_mouse_event(move |e: &MouseMoveEvent, phase, w, _| {
                if phase == DispatchPhase::Capture
                    && let Some((start, off)) = m.get()
                {
                    sc.set_offset(point(
                        px(0.),
                        px(-(off + (e.position.y.as_f32() - start) * total / travel)
                            .clamp(0., total)),
                    ));
                    w.refresh();
                }
            });
            let m = moving.clone();
            w.on_mouse_event(move |_: &MouseUpEvent, phase, _, _| {
                if phase == DispatchPhase::Capture {
                    m.set(None);
                }
            });
        },
    )
    .absolute()
    .inset_0();
    div()
        .id("sdk-scrollbar")
        .role(Role::ScrollBar)
        .aria_label("滚动页面")
        .absolute()
        .right_0()
        .top_0()
        .bottom_0()
        .w(px(17.))
        .bg(rgb(tc))
        .child(
            div()
                .absolute()
                .top_0()
                .w_full()
                .h(px(17.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(9.))
                .text_color(rgb(ink))
                .child("▲"),
        )
        .child(
            div()
                .absolute()
                .top(px(y))
                .left(px(4.))
                .w(px(9.))
                .h(px(thumb))
                .rounded(px(5.))
                .bg(rgb(ink)),
        )
        .child(
            div()
                .absolute()
                .bottom_0()
                .w_full()
                .h(px(17.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(9.))
                .text_color(rgb(ink))
                .child("▼"),
        )
        .child(events)
        .on_mouse_down(MouseButton::Left, move |e, w, cx| {
            cx.stop_propagation();
            let at = e.position.y.as_f32();
            if at >= y && at <= y + thumb {
                drag.set(Some((at, old)));
            } else {
                let step = if at < 17. {
                    -40.
                } else if at > height - 17. {
                    40.
                } else if at < y {
                    -height
                } else {
                    height
                };
                sc.set_offset(point(px(0.), px(-(old + step).clamp(0., total))));
                w.refresh();
            }
        })
        .into_any_element()
}
impl Render for View {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = w.viewport_size().width.as_f32();
        let height = w.viewport_size().height.as_f32();
        let has_bar = self.scroll.max_offset().y > px(0.5);
        let gutter = if has_bar { 17. } else { 0. };
        let width = viewport - gutter;
        let narrow = viewport <= 1000.;
        let compact = viewport <= 620.;
        let pad = if narrow { 24. } else { 38. };
        let c = C::new(self.night);
        let weak = cx.weak_entity();
        let btn = |id: &str, label: &str, action: Task, on: bool, primary: bool, z: f32| {
            button(
                format!("sdk-{id}"),
                label,
                c,
                on,
                primary,
                z,
                weak.clone(),
                move |s, cx| s.action(action.clone(), cx),
            )
        };
        let title = div()
            .flex()
            .flex_col()
            .child(eyebrow("TWILIGHT ECHO / EXPERIENCE", c))
            .child(
                word("音乐，自成一境。", (width * 0.03).clamp(25., 38.), c.ink)
                    .mt(px(7.))
                    .font_weight(FontWeight::NORMAL),
            );
        let sz = if compact { 13. } else { 15. };
        let head = div()
            .mx(px(pad))
            .mt(px(18.))
            .pb(px(28.))
            .border_b_1()
            .border_color(c.line)
            .flex()
            .gap(px(24.))
            .when(narrow, |d| d.flex_col().items_start())
            .when(!narrow, |d| d.flex_row().justify_between().items_center())
            .child(title)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(btn("theme", "切换明暗", Task::Tone, self.ready, false, sz))
                    .child(btn(
                        "settings",
                        "宿主设置",
                        Task::Panel,
                        self.ready,
                        false,
                        sz,
                    ))
                    .child(btn(
                        "exit",
                        "返回默认界面",
                        Task::Exit,
                        self.ready,
                        false,
                        sz,
                    )),
            );
        let libw = (width - 2. * pad - if narrow { 0. } else { 302. }).max(1.);
        let input = self
            .input
            .get_or_insert_with(|| {
                cx.new(|c| SettingsTextInput::new("sdk-query-edit".into(), String::new(), w, c))
            })
            .clone();
        let q = self.query.clone();
        let edit = weak.clone();
        let enter = weak.clone();
        input.update(cx, |t, _| {
            t.set_inline_ink(Some((c.ink, c.muted)));
            t.set_max_length(Some(200));
            t.configure_inline(
                &q,
                InlineInputOptions {
                    placeholder: "搜索本地歌曲或专辑".into(),
                    font_size: 15.,
                    disabled: !self.ready,
                    masked: false,
                },
                Some(Rc::new(move |s, _, cx| {
                    let _ = edit.update(cx, |v, _| v.query = s);
                })),
                Some(Rc::new(move |s, _, cx| {
                    let _ = enter.update(cx, |v, cx| v.action(Task::Search(s), cx));
                })),
            )
        });
        let search = button(
            "sdk-search".into(),
            "搜索",
            c,
            self.ready,
            false,
            sz,
            weak.clone(),
            |s, cx| s.action(Task::Search(s.query.clone()), cx),
        );
        let refresh = button(
            "sdk-refresh".into(),
            "全部专辑",
            c,
            self.ready,
            false,
            sz,
            weak.clone(),
            |s, cx| {
                s.query.clear();
                s.action(Task::List(false), cx)
            },
        );
        let heading = div()
            .flex()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap(px(20.))
            .mb(px(18.))
            .child(
                div()
                    .child(eyebrow("YOUR COLLECTION", c))
                    .child(word("专辑库", 23., c.ink).font_weight(FontWeight::MEDIUM)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .items_center()
                    .when(compact, |d| d.w_full())
                    .child(
                        div()
                            .on_children_prepainted(|b, _, cx| {
                                twilight_ui::audit::record("sdk-query".into(), b, cx)
                            })
                            .w(px(if compact {
                                (libw - 155.).max(75.)
                            } else {
                                230.
                            }))
                            .h(px(42.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(c.line)
                            .bg(c.bg)
                            .text_color(c.ink)
                            .child(input),
                    )
                    .child(search)
                    .child(refresh),
            );
        let mut library = div()
            .w(px(libw))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .child(heading)
            .child(
                word(self.status.clone(), 14., c.muted)
                    .id("sdk-status")
                    .role(Role::Status)
                    .mb(px(18.)),
            );
        let error = if self.error.is_empty() {
            &self.queue_error
        } else {
            &self.error
        };
        if !error.is_empty() {
            library = library.child(
                div()
                    .bg(c.surface)
                    .px(px(14.))
                    .py(px(10.))
                    .mb(px(18.))
                    .border_l(px(3.))
                    .border_color(rgb(0xbc5749))
                    .id("sdk-alert")
                    .role(Role::Alert)
                    .child(error.clone()),
            );
        }
        let cols = if compact {
            2
        } else {
            ((libw + 18.) / 163.).floor().max(1.) as usize
        };
        let tile = (libw - 18. * (cols - 1) as f32) / cols as f32;
        let mut grid = div().flex().flex_col().gap(px(24.));
        for (row, group) in self.albums.chunks(cols).enumerate() {
            let mut band = div().flex().gap(px(18.));
            for (col, a) in group.iter().enumerate() {
                let title = txt(a, "title", "");
                let url = self.cover.resolve(a["coverUrl"].as_str());
                let mut cover = div()
                    .relative()
                    .w(px(tile))
                    .h(px(tile))
                    .overflow_hidden()
                    .rounded(px(5.))
                    .bg(c.surface)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(word("♫", 40., c.accent));
                if let Some(url) = url {
                    cover = cover.child(
                        img(twilight_ui::resolve_image_source(&url))
                            .absolute()
                            .inset_0()
                            .size_full()
                            .object_fit(ObjectFit::Cover),
                    );
                }
                let card = div()
                    .w(px(tile))
                    .flex()
                    .flex_col()
                    .child(cover)
                    .child(
                        ell(word(title.to_string(), 15., c.ink))
                            .mt(px(9.))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(ell(word(
                        format!(
                            "{} · {} 首",
                            txt(a, "artist", "未知艺术家"),
                            a["trackCount"].as_u64().unwrap_or(0)
                        ),
                        13.,
                        c.muted,
                    )));
                band = band.child(item(
                    format!("sdk-album-{}", row * cols + col),
                    card,
                    c,
                    title,
                    weak.clone(),
                    Task::Detail(txt(a, "id", "").into()),
                ));
            }
            grid = grid.child(band);
        }
        library = library.child(grid);
        if self.more {
            library = library.child(div().mt(px(24.)).flex().child(btn(
                "more",
                "加载更多专辑",
                Task::List(true),
                !self.busy_list,
                false,
                15.,
            )));
        }
        if !self.detail.is_empty() {
            let sc = self.scroll.clone();
            let jump = self.reveal;
            self.reveal = false;
            library = library.child(
                div()
                    .on_children_prepainted(move |b, w, _| {
                        if jump && let Some(b) = b.first() {
                            let y = sc.offset().y.as_f32() - b.origin.y.as_f32() + 24.;
                            let sc = sc.clone();
                            w.on_next_frame(move |_, cx| {
                                sc.set_offset(point(px(0.), px(y)));
                                cx.refresh_windows();
                            });
                        }
                    })
                    .mt(px(30.))
                    .border_t_1()
                    .border_color(c.line)
                    .pt(px(24.))
                    .child(
                        word(self.detail.clone(), 18., c.ink)
                            .font_weight(FontWeight::MEDIUM)
                            .mb(px(12.)),
                    )
                    .child(self.track_list(&self.tracks, false, c, weak.clone())),
            );
        }
        let queue = div()
            .when(narrow, |d| d.w_full().border_t_1().pt(px(24.)))
            .when(!narrow, |d| d.w(px(270.)).border_l_1().pl(px(24.)))
            .border_color(c.line)
            .child(eyebrow("UP NEXT", c))
            .child(
                word("播放队列", 23., c.ink)
                    .font_weight(FontWeight::MEDIUM)
                    .mb(px(18.)),
            )
            .when(self.queue.is_empty(), |d| {
                d.child(word("暂无队列", 15., c.muted))
            })
            .child(self.track_list(&self.queue, true, c, weak.clone()));
        let main = div()
            .min_h(px((w.viewport_size().height.as_f32() - 280.).max(0.)))
            .w_full()
            .px(px(pad))
            .pt(px(32.))
            .pb(px(if narrow { 200. } else { 160. }))
            .flex()
            .gap(px(32.))
            .when(narrow, |d| d.flex_col())
            .child(library)
            .child(queue);
        let player = &self.player;
        let current = player["currentTrack"].is_object();
        let duration = player["duration"].as_f64().unwrap_or(0.);
        let seek = self
            .seek
            .unwrap_or(player["currentTime"].as_f64().unwrap_or(0.));
        let volume = self
            .volume
            .unwrap_or(player["volume"].as_f64().unwrap_or(0.));
        let offset = if compact { 18. } else { pad };
        let gap = if compact {
            20.
        } else if narrow {
            20.
        } else {
            36.
        };
        let available = width - 2. * offset - 2. * gap;
        let now = div()
            .w(px(if compact {
                width - 2. * offset - 110.
            } else {
                available / 3.15
            }))
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                ell(word(
                    txt(&player["currentTrack"], "title", "尚未播放").to_string(),
                    15.,
                    c.ink,
                ))
                .font_weight(FontWeight::BOLD),
            )
            .child(ell(word(
                txt(&player["currentTrack"], "artist", "从专辑中选择一首歌曲").to_string(),
                13.,
                c.muted,
            )));
        let th = weak.clone();
        let slider = BohrSlider::new("sdk-seek", seek, 0., duration.max(1.))
            .disabled(!self.ready || duration <= 0.)
            .colors(c.accent, c.line, c.accent)
            .step(0.1)
            .on_change(move |value, done, _, cx| {
                let _ = th.update(cx, |v, cx| {
                    v.seek = Some(value);
                    if done {
                        v.action(Task::Play("player.seek", json!({"value":value})), cx)
                    }
                    cx.notify()
                });
            });
        let transport = div()
            .w(px(if compact {
                width - 2. * offset
            } else {
                available * 1.5 / 3.15
            }))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .justify_center()
                    .gap(px(7.))
                    .child(btn(
                        "previous",
                        "上一首",
                        Task::Play("player.previous", json!({})),
                        current,
                        false,
                        15.,
                    ))
                    .child(btn(
                        "toggle",
                        if player["loading"] == true {
                            "加载中"
                        } else if player["playing"] == true {
                            "暂停"
                        } else {
                            "播放"
                        },
                        Task::Play("player.toggle", json!({})),
                        current && player["loading"] != true,
                        true,
                        15.,
                    ))
                    .child(btn(
                        "next",
                        "下一首",
                        Task::Play("player.next", json!({})),
                        current,
                        false,
                        15.,
                    )),
            )
            .child(
                div()
                    .mt(px(7.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(word(time(seek), 12., c.muted).w(px(38.)))
                    .child(
                        range(
                            "sdk-seek-range",
                            "播放进度",
                            "player.seek",
                            seek,
                            duration,
                            0.1,
                            self.ready && duration > 0.,
                            c,
                            weak.clone(),
                        )
                        .flex_1()
                        .min_w_0()
                        .child(slider),
                    )
                    .child(
                        word(time(duration), 12., c.muted)
                            .w(px(38.))
                            .text_align(TextAlign::Right),
                    ),
            );
        let vh = weak.clone();
        let vol = div()
            .ml_auto()
            .w(px(if compact {
                90.
            } else {
                (available * 0.65 / 3.15).min(160.)
            }))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(word("音量", 12., c.muted))
                    .child(word(
                        if self.ready {
                            format!("{}%", (100. * volume).round())
                        } else {
                            "—".into()
                        },
                        12.,
                        c.muted,
                    )),
            )
            .child(
                range(
                    "sdk-volume-range",
                    "音量",
                    "player.volume",
                    volume,
                    1.,
                    0.01,
                    self.ready,
                    c,
                    weak.clone(),
                )
                .child(
                    BohrSlider::new("sdk-volume", volume, 0., 1.)
                        .step(0.01)
                        .disabled(!self.ready)
                        .colors(c.accent, c.line, c.accent)
                        .on_change(move |value, done, _, cx| {
                            let _ = vh.update(cx, |v, cx| {
                                v.volume = Some(value);
                                if done {
                                    v.action(
                                        Task::Play("player.volume", json!({"value":value})),
                                        cx,
                                    )
                                }
                                cx.notify()
                            });
                        }),
                ),
            );
        let mut foot = div()
            .absolute()
            .bottom_0()
            .left_0()
            .right(px(gutter))
            .px(px(offset))
            .py(px(if compact { 12. } else { 19. }))
            .bg(c.bg)
            .border_t_1()
            .border_color(c.line)
            .flex();
        if compact {
            foot = foot
                .flex_col()
                .gap(px(10.))
                .child(div().flex().gap(px(gap)).child(now).child(vol))
                .child(transport)
        } else {
            foot = foot
                .items_center()
                .gap(px(gap))
                .child(now)
                .child(transport)
                .child(vol);
        }
        div()
            .id("sdk-collection-page")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .font(gpui::Font {
                family: "Segoe UI".into(),
                fallbacks: Some(FontFallbacks::from_fonts(vec!["Microsoft YaHei".into()])),
                ..Default::default()
            })
            .bg(c.bg)
            .text_color(c.ink)
            .text_size(px(15.))
            .line_height(px(24.))
            .child(
                div()
                    .on_children_prepainted({
                        let sc = self.scroll.clone();
                        let v = weak.clone();
                        move |_, w, _| {
                            if (sc.max_offset().y > px(0.5)) != has_bar {
                                let v = v.clone();
                                w.on_next_frame(move |_, cx| {
                                    let _ = v.update(cx, |_, cx| cx.notify());
                                });
                            }
                        }
                    })
                    .id("sdk-viewport")
                    .w(px(width))
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(div().h(px(38.)))
                    .child(head)
                    .child(main),
            )
            .child(foot)
            .when(has_bar, |d| {
                d.child(document_bar(
                    self.scroll.clone(),
                    height,
                    self.night,
                    self.scroll_drag.clone(),
                ))
            })
    }
}
