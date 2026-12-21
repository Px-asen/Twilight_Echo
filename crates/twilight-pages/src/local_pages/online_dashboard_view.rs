//! LocalHome's online layout; this is not the provider's separate Streaming Home page.
#[path = "online_record.rs"]
mod record;
use super::{
    LocalPagesAction as A, LocalPagesView,
    online_feed::{Rail, val},
};
use gpui::{prelude::*, *};
use serde_json::Value;
use twilight_ui::{
    ActiveLocaleState, ActiveThemeState, CoverImg, UiLocale, l, ui_svg_icon, ui_svgs,
};
fn control(id: String, d: Div) -> Stateful<Div> {
    let mark = id.clone();
    d.relative()
        .child(
            canvas(
                move |b, _, cx| twilight_ui::audit::record(mark.clone(), vec![b], cx),
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
        .id(SharedString::from(id))
        .role(Role::Button)
        .focusable()
        .cursor_pointer()
        .tab_stop(true)
        .focus_visible(|s| s.border_2().border_color(rgb(0x668df8)))
}
fn online_cover(
    source: Option<String>,
    side: f32,
    r: f32,
    playlist: bool,
    card: Hsla,
    ink: Hsla,
    muted: Hsla,
    line: Hsla,
    accent: Hsla,
) -> AnyElement {
    if let Some(src) = source {
        return CoverImg::new(Some(src), px(side), px(r)).into_any_element();
    }
    let mut d = div()
        .relative()
        .flex_none()
        .size(px(side))
        .rounded(px(r))
        .bg(card)
        .flex()
        .items_center()
        .justify_center();
    if playlist {
        d = d
            .border_1()
            .border_color(line)
            .bg(linear_gradient(
                135.,
                linear_color_stop(card.blend(accent.opacity(0.07)), 0.),
                linear_color_stop(card, 1.),
            ))
            .child(
                div()
                    .absolute()
                    .right(px(9.))
                    .bottom(px(9.))
                    .size(px(30.))
                    .rounded_full()
                    .bg(card)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(10.))
                    .text_color(ink)
                    .child("▶"),
            );
    }
    d.child(ui_svg_icon(
        ui_svgs::HEADPHONES,
        px(if playlist { 32. } else { 15. }),
        muted,
    ))
    .into_any_element()
}
#[derive(Clone)]
struct FeedHandle(Option<Entity<super::online_feed::Feed>>);
impl FeedHandle {
    fn update(
        &self,
        cx: &mut App,
        update: impl FnOnce(&mut super::online_feed::Feed, &mut Context<super::online_feed::Feed>),
    ) {
        if let Some(feed) = &self.0 {
            feed.update(cx, update);
        }
    }
}
#[derive(Default)]
struct DisplayFeed {
    ctx: Option<twilight_core::DiscoveryContext>,
    recent: Vec<Value>,
    recent_error: String,
    songs: (String, Vec<Value>),
    lists: (String, Vec<Value>),
    from_library: bool,
    hero: Option<Value>,
    loading: bool,
    error: String,
    pending: String,
    picker: bool,
    reference: bool,
}

/// Reuses the live online home presentation with inert local sample data.
#[derive(IntoElement)]
pub struct AppearanceDashboard {
    pub theme: ActiveThemeState,
    pub width: f32,
}
impl RenderOnce for AppearanceDashboard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = ActiveLocaleState::current(cx);
        let samples = (0..12)
            .map(|i| {
                serde_json::json!({
                    "id":format!("appearance-sample-{i}"),
                    "title": if locale.is_en() {
                        ["Midnight Melody","Early Summer Breeze","Twilight Echo","Distant Starlight"][i%4]
                    } else {
                        ["夜空中的旋律","初夏的风","Twilight Echo","遥远的星光"][i%4]
                    },
                    "artist": if i%2==0 { l(locale, "示例歌手", "Sample Artist") } else { "Hatsune Miku" },
                    "album": l(locale, "示例专辑", "Sample Album"), "duration":180+i*3, "source":"local"
                })
            })
            .collect::<Vec<_>>();
        let feed = DisplayFeed {
            recent: samples[..6].to_vec(),
            hero: samples.first().cloned(),
            reference: true,
            ..Default::default()
        };
        let mut view = LocalPagesView::new(Default::default(), Default::default());
        view.home_host_width = Some(self.width);
        div()
            .w_full()
            .px(px((self.width * 0.034).clamp(22., 48.)))
            .pt(px(64.))
            .pb(px(124.))
            .child(view.dashboard_content(
                l(locale, "下午好", "Good afternoon"),
                window,
                &self.theme,
                &feed,
                FeedHandle(None),
                cx,
            ))
    }
}

impl LocalPagesView {
    pub(super) fn online_dashboard(&self, greeting: &str, window: &Window, cx: &App) -> AnyElement {
        let entity = self.online_feed.as_ref().unwrap();
        let live = entity.read(cx);
        let feed = DisplayFeed {
            ctx: live.ctx.clone(),
            recent: live.recent.clone(),
            recent_error: live.recent_error.clone(),
            songs: live.songs.clone(),
            lists: live.lists.clone(),
            from_library: live.from_library,
            hero: live.hero(),
            loading: live.loading,
            error: live.error.clone(),
            pending: live.pending.clone(),
            picker: live.picker,
            reference: false,
        };
        self.dashboard_content(
            greeting,
            window,
            cx.global::<ActiveThemeState>(),
            &feed,
            FeedHandle(Some(entity.clone())),
            cx,
        )
    }
    fn dashboard_content(
        &self,
        greeting: &str,
        window: &Window,
        theme: &ActiveThemeState,
        feed: &DisplayFeed,
        e: FeedHandle,
        cx: &App,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let scope = feed.ctx.as_ref();
        let p = scope.and_then(|c| c.active.as_ref());
        let name = |id: &str, n: &str| {
            if id == "ncm" {
                l(locale, "网易云音乐", "NetEase Cloud Music").to_owned()
            } else {
                n.to_owned()
            }
        };
        let label = p
            .map(|p| name(&p.id, &p.name))
            .unwrap_or_else(|| l(locale, "在线音乐", "Online Music").into());
        let has = |m: &str| scope.is_some_and(|c| c.supports(m));
        let discover = has("fetchDiscoveryPlaylists");
        let search = has("searchSongs");
        let library = scope.is_some_and(|c| c.dashboard_library_available());
        let recommendations = scope.is_some_and(|c| c.dashboard_has_recommendations());
        let bili = scope.is_some_and(|c| c.dashboard_uses_favorites());
        let login = scope.is_some_and(|c| c.active.is_some() && !c.logged_in);
        let id = p.map(|p| p.id.clone()).unwrap_or_default();
        let primary = if p.is_none() {
            (
                l(locale, "接入在线音源", "Connect online sources").into(),
                A::OpenPluginsTool,
            )
        } else if discover {
            (
                l(locale, "发现歌单", "Discover playlists").into(),
                A::NavigatePage("discover".into()),
            )
        } else if login {
            (
                match locale {
                    UiLocale::ZhCn => format!("登录 {label}"),
                    UiLocale::EnUs => format!("Sign in to {label}"),
                },
                A::OpenOnlineLogin(id.clone()),
            )
        } else if library && feed.from_library {
            (
                if bili {
                    l(locale, "全部收藏夹", "All favorites")
                } else {
                    l(locale, "我的音乐库", "My library")
                }
                .into(),
                A::NavigatePage("library".into()),
            )
        } else if search {
            (
                l(locale, "搜索在线音乐", "Search online music").into(),
                A::NavigatePage("search".into()),
            )
        } else if library {
            (
                l(locale, "打开我的音乐库", "Open my music library").into(),
                A::NavigatePage("library".into()),
            )
        } else {
            (
                l(locale, "打开电台与播客", "Open radio & podcasts").into(),
                A::NavigatePage("radio".into()),
            )
        };
        let t = &theme.tokens;
        let ink = t.color("color.neutral.900");
        let muted = t.color("color.neutral.500");
        let accent = t.color("color.primary.500");
        let card = t.color("surface.card");
        let line = t.color("surface.cardBorder");
        let width = self
            .home_host_width
            .unwrap_or(window.viewport_size().width.as_f32());
        let narrow = width <= 760.;
        let action = |key: &str, text: String, a: A, d: Div| {
            let actions = self.actions.clone();
            control(format!("od-{key}"), d.child(text))
                .on_click(move |_, _, _| actions.dispatch(&a))
        };
        let pill = || {
            div()
                .rounded_full()
                .px(px(17.))
                .py(px(9.))
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
        };
        let link = || {
            div()
                .px(px(4.))
                .py(px(6.))
                .text_size(px(13.))
                .text_color(muted)
        };
        let mask = |d: Div, max_width: Option<f32>, font_size: f32, line_h: f32| {
            let d = d
                .line_height(px(line_h))
                .when_some(max_width, |d, w| d.max_w(px(w)));
            if feed.reference {
                let bar_h = font_size * 0.7;
                let top = (line_h - bar_h) * 0.5;
                let radius = font_size * 0.25;
                d.relative().text_color(gpui::transparent_black()).child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(top))
                        .h(px(bar_h))
                        .rounded(px(radius))
                        .bg(muted.opacity(0.24)),
                )
            } else {
                d
            }
        };
        let heading = |s: String| {
            div()
                .text_size(px(22.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(s)
        };
        let linehead = || {
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
        };
        let mut out = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(if narrow { 26. } else { 32. }))
            .text_color(ink)
            .child(
                linehead()
                    .child(
                        div()
                            .text_size(px(28.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(greeting.to_string()),
                    )
                    .child(action(
                        "local",
                        l(locale, "添加本地音乐", "Add local music").into(),
                        A::OpenImportSettings,
                        link(),
                    )),
            );
        let hero = feed.hero.clone();
        let cur = self.model.active_track_id.as_deref().unwrap_or("");
        let playing = self.model.playback.is_playing;
        let mut copy = div()
            .flex_1()
            .min_w_0()
            .max_w(px(650.))
            .px(px(if narrow { 26. } else { 44. }))
            .py(px(32.))
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(12.));
        let mut buttons = div().flex().gap(px(10.)).items_center().mt(px(8.));
        if let Some(h) = &hero {
            let hid = val(h, "id");
            let location = feed
                .recent
                .iter()
                .position(|v| v["id"] == hid)
                .map(|i| (Rail::Recent, i))
                .or_else(|| {
                    feed.songs
                        .1
                        .iter()
                        .position(|v| v["id"] == hid)
                        .map(|i| (Rail::Songs, i))
                });
            copy = copy
                .child(mask(
                    div()
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(muted)
                        .child(if cur == hid {
                            if playing {
                                l(locale, "正在播放", "Now playing")
                            } else {
                                l(locale, "继续收听", "Continue listening")
                            }
                        } else if location.is_some_and(|(r, _)| r == Rail::Recent) {
                            l(locale, "最近播放", "Recently played")
                        } else if feed.from_library && bili {
                            l(locale, "收藏视频", "Saved videos")
                        } else {
                            l(locale, "推荐歌曲", "Recommended")
                        }),
                    None,
                    10.,
                    14.,
                ))
                .child(
                    div()
                        .text_size(px(40.))
                        .line_height(px(48.))
                        .font_weight(FontWeight::BOLD)
                        .child(val(h, "title")),
                )
                .child(mask(
                    div().text_size(px(13.)).text_color(muted).child(
                        [val(h, "artist"), val(h, "album")]
                            .into_iter()
                            .filter(|v| !v.is_empty())
                            .collect::<Vec<_>>()
                            .join(" · "),
                    ),
                    Some(400.),
                    13.,
                    24.7,
                ));
            let en = e.clone();
            let actions = self.actions.clone();
            let caption = if cur == hid && playing {
                l(locale, "Ⅱ  暂停播放", "Ⅱ  Pause")
            } else {
                l(locale, "▶  开始收听", "▶  Listen now")
            };
            buttons = buttons.child(
                control(
                    "od-hero-play".into(),
                    pill().bg(ink).text_color(card).child(caption),
                )
                .on_click(move |_, _, cx| {
                    if let Some((rail, i)) = location {
                        en.update(cx, |s, cx| s.play(rail, i, cx))
                    } else {
                        actions.dispatch(&A::ToggleDashboardCurrent(hid.clone()))
                    }
                }),
            );
        } else {
            copy = copy.child(
                div()
                    .text_size(px(42.))
                    .font_weight(FontWeight::BOLD)
                    .child(l(locale, "在线音乐", "Online Music")),
            );
            buttons = buttons.child(action(
                "primary",
                format!("{}  →", primary.0),
                primary.1.clone(),
                pill().bg(ink).text_color(card),
            ));
        }
        if search
            && (hero.is_some() || !matches!(&primary.1, A::NavigatePage(id) if id == "search"))
        {
            buttons = buttons.child(action(
                "search",
                l(locale, "搜一首歌", "Search tracks").into(),
                A::NavigatePage("search".into()),
                pill().border_1().border_color(line),
            ))
        }
        let stage_width =
            ((width - 10. - 2. * (window.viewport_size().width.as_f32() * 0.034).clamp(22., 48.))
                * 0.405)
                .clamp(240., 535.);
        let artwork = |row: &Value, size| {
            if feed.reference {
                return None;
            }
            self.online_artwork
                .as_ref()
                .and_then(|resolve| resolve(row, size))
        };
        let art = hero
            .as_ref()
            .and_then(|h| artwork(h, twilight_core::ArtworkSize::Grid));
        out = out.child(
            div()
                .w_full()
                .min_h(px(if narrow { 220. } else { 310. }))
                .flex()
                .when(narrow, |d| d.flex_col())
                .items_center()
                .justify_between()
                .overflow_hidden()
                .bg(linear_gradient(
                    115.,
                    linear_color_stop(card, 0.),
                    linear_color_stop(card.blend(accent.opacity(0.09)), 1.),
                ))
                .rounded(px(24.))
                .border_1()
                .border_color(line)
                .relative()
                .child(
                    gpui::canvas(
                        |b, _, cx| {
                            twilight_ui::audit::record("appearance-home-card".into(), vec![b], cx)
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(twilight_ui::appearance_skin::AppearanceSkin::new(
                    twilight_theme::AppearanceLayerScope::Card,
                ))
                .child(copy.child(buttons))
                .when(!narrow, |d| {
                    d.child(record::stage(
                        stage_width,
                        art,
                        hero.is_some(),
                        card,
                        theme
                            .runtime
                            .css_variables
                            .get("--te-card-bg-solid")
                            .and_then(|v| twilight_ui::parse_css_color(v)),
                        ink,
                        accent,
                        muted,
                    ))
                }),
        );
        let mut shortcuts = Vec::new();
        if discover {
            shortcuts.push((
                "discover",
                l(locale, "发现歌单", "Discover playlists"),
                A::NavigatePage("discover".into()),
            ))
        }
        if library {
            shortcuts.push((
                "library",
                l(locale, "我的在线音乐", "My online music"),
                if login {
                    A::OpenOnlineLogin(id.clone())
                } else {
                    A::NavigatePage("library".into())
                },
            ))
        }
        shortcuts.push((
            "radio",
            l(locale, "电台与播客", "Radio & podcasts"),
            A::NavigatePage("radio".into()),
        ));
        if !discover || !library {
            shortcuts.push((
                "plugins",
                l(locale, "接入更多音源", "Connect more sources"),
                A::OpenPluginsTool,
            ))
        }
        let mut nav = div()
            .grid()
            .grid_cols(shortcuts.len().min(if narrow {
                1
            } else {
                (((width - 80.) / 220.).floor() as usize).max(1)
            }) as u16)
            .gap(px(12.));
        for (k, title, intent) in shortcuts {
            let actions = self.actions.clone();
            let pict = match k {
                "discover" => ui_svgs::COMPASS,
                "radio" => ui_svgs::MIC,
                "plugins" => ui_svgs::PLUS_CIRCLE,
                _ => ui_svgs::HEADPHONES,
            };
            nav = nav.child(
                control(
                    format!("od-{k}"),
                    div()
                        .h(px(63.))
                        .bg(card)
                        .border_1()
                        .border_color(line)
                        .rounded(px(16.))
                        .px(px(20.))
                        .flex()
                        .items_center()
                        .gap(px(14.))
                        .child(ui_svg_icon(pict, px(21.), accent))
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .child(div().text_size(px(12.)).text_color(muted).child("↗")),
                )
                .aria_label(title)
                .on_click(move |_, _, _| actions.dispatch(&intent)),
            );
        }
        out = out.child(nav);
        let rows = |records: &[Value], which: Rail| {
            let cols = if width <= 760. {
                1
            } else if width <= 1050. {
                2
            } else {
                3
            };
            let mut grid = div().grid().grid_cols(cols).gap_x(px(18.)).gap_y(px(8.));
            for (i, row) in records.iter().take(6).enumerate() {
                let id = val(row, "id");
                let mut r = div()
                    .w_full()
                    .min_w_0()
                    .min_h(px(68.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(10.))
                    .py(px(10.))
                    .rounded(px(12.))
                    .when(id == cur, |d| d.bg(ink.opacity(0.06)))
                    .border_1()
                    .border_color(if id == cur {
                        accent
                    } else {
                        gpui::transparent_black()
                    })
                    .relative()
                    .child(self.home_track_marker(&id));
                if which == Rail::Songs {
                    r = r.child(
                        div()
                            .text_size(px(10.))
                            .text_color(muted)
                            .child(format!("{:02}", i + 1)),
                    );
                }
                let en = e.clone();
                grid = grid.child(
                    control(
                        format!(
                            "od-{}-{i}",
                            if which == Rail::Songs {
                                "song"
                            } else {
                                "recent"
                            }
                        ),
                        r.child(online_cover(
                            artwork(row, twilight_core::ArtworkSize::Row),
                            46.,
                            9.,
                            false,
                            card,
                            ink,
                            muted,
                            line,
                            accent,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(3.))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(val(row, "title")),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(12.))
                                        .text_color(muted)
                                        .child(val(row, "artist")),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(muted)
                                .child(if cur == id && playing { "Ⅱ" } else { "▶" }),
                        ),
                    )
                    .on_click(move |_, _, cx| en.update(cx, |s, cx| s.play(which, i, cx))),
                );
            }
            grid
        };
        let section = || div().w_full().flex().flex_col().gap(px(14.));
        if !feed.recent.is_empty() || !feed.recent_error.is_empty() {
            let mut r = section().child(
                linehead()
                    .child(heading(
                        if feed.reference {
                            l(locale, "最近听过", "Recently listened")
                        } else {
                            l(locale, "最近播放", "Recently played")
                        }
                        .into(),
                    ))
                    .child(action(
                        "history",
                        if feed.reference {
                            l(locale, "全部记录  →", "All history  →")
                        } else {
                            l(locale, "查看全部  →", "View all  →")
                        }
                        .into(),
                        A::NavigatePage("recent".into()),
                        link(),
                    )),
            );
            if !feed.recent_error.is_empty() {
                let en = e.clone();
                r = r.child(
                    control(
                        "od-history-retry".into(),
                        link().child(format!(
                            "{}   {}",
                            feed.recent_error,
                            l(locale, "重试", "Retry")
                        )),
                    )
                    .on_click(move |_, _, cx| {
                        en.update(cx, |s, cx| {
                            s.read_recent(cx);
                            cx.notify()
                        })
                    }),
                )
            }
            out = out.child(r.child(rows(&feed.recent, Rail::Recent)));
        }
        if let Some(provider) = p {
            let en = e.clone();
            let ef = e.clone();
            let mut section = section().child(
                linehead()
                    .child(heading(
                        l(locale, "今天，听什么", "What to listen today").into(),
                    ))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                control(
                                    "od-picker".into(),
                                    div()
                                        .h(px(34.))
                                        .flex()
                                        .items_center()
                                        .gap(px(7.))
                                        .px(px(12.))
                                        .rounded_full()
                                        .text_size(px(12.))
                                        .child(ui_svg_icon(ui_svgs::COMPASS, px(13.), muted))
                                        .border_1()
                                        .border_color(line)
                                        .child(format!("{label}  ⌄")),
                                )
                                .on_click(move |_, _, cx| {
                                    en.update(cx, |s, cx| {
                                        s.picker = !s.picker;
                                        cx.notify()
                                    })
                                }),
                            )
                            .child(
                                control(
                                    "od-refresh".into(),
                                    div()
                                        .size(px(34.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_full()
                                        .border_1()
                                        .border_color(line)
                                        .text_color(muted)
                                        .text_size(px(15.))
                                        .child("↻"),
                                )
                                .on_click(move |_, _, cx| {
                                    ef.update(cx, |s, cx| {
                                        if !s.loading {
                                            s.reload(cx)
                                        }
                                    })
                                }),
                            ),
                    ),
            );
            if feed.picker {
                let mut opts = div().flex().flex_wrap().gap_2();
                for opt in &scope.unwrap().options {
                    let key = opt.id.clone();
                    let en = e.clone();
                    opts = opts.child(
                        control(
                            format!("od-select-{key}"),
                            pill()
                                .bg(card)
                                .border_1()
                                .border_color(line)
                                .child(name(&key, &opt.name)),
                        )
                        .on_click(move |_, _, cx| en.update(cx, |s, cx| s.select(key.clone(), cx))),
                    )
                }
                section = section.child(opts);
            }
            let has_content = !feed.songs.1.is_empty() || !feed.lists.1.is_empty();
            if login && has_content {
                section = section.child(
                    linehead()
                        .child(match locale {
                            UiLocale::ZhCn => format!("登录 {label}，让推荐更懂你。"),
                            UiLocale::EnUs => {
                                format!("Sign in to {label} for personalized recommendations.")
                            }
                        })
                        .child(action(
                            "login",
                            l(locale, "去登录  →", "Sign in  →").into(),
                            A::OpenOnlineLogin(provider.id.clone()),
                            link(),
                        )),
                );
            }
            if !feed.error.is_empty() && has_content {
                section = section.child(
                    div()
                        .text_size(px(13.))
                        .text_color(muted)
                        .child(feed.error.clone()),
                );
            }
            if !feed.songs.1.is_empty() {
                section = section
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if provider.id == "ytm" && feed.songs.0 == "YouTube Music" {
                                l(locale, "为你推荐", "For you").to_owned()
                            } else {
                                feed.songs.0.clone()
                            })
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(muted)
                                    .child(format!("/  {label}")),
                            ),
                    )
                    .child(rows(&feed.songs.1, Rail::Songs));
            }
            if !feed.lists.1.is_empty() {
                let mut h = linehead().child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(feed.lists.0.clone()),
                );
                if feed.from_library {
                    h = h.child(action(
                        "more-library",
                        if bili {
                            l(locale, "全部收藏夹  →", "All favorites  →")
                        } else {
                            l(locale, "我的音乐库  →", "My library  →")
                        }
                        .into(),
                        A::NavigatePage("library".into()),
                        link(),
                    ))
                } else if discover {
                    h = h.child(action(
                        "more-playlists",
                        l(locale, "更多歌单  →", "More playlists  →").into(),
                        A::NavigatePage("discover".into()),
                        link(),
                    ))
                }
                let cols = if width <= 480. {
                    2
                } else if width <= 1050. {
                    3
                } else {
                    6
                };
                let mut g = div().grid().grid_cols(cols).gap(px(18.));
                for (i, v) in feed.lists.1.iter().enumerate() {
                    let en = e.clone();
                    let size = (((width
                        - 10.
                        - 2. * (window.viewport_size().width.as_f32() * 0.034).clamp(22., 48.))
                    .min(1320.)
                        - (cols - 1) as f32 * 18.)
                        / cols as f32)
                        .clamp(64., 300.);
                    let count = v["trackCount"].as_u64().unwrap_or(0);
                    let sub = if feed.pending == val(v, "id") {
                        l(locale, "正在准备播放…", "Preparing playback…").into()
                    } else if bili && feed.from_library {
                        match locale {
                            UiLocale::ZhCn => format!("{count} 个视频"),
                            UiLocale::EnUs => {
                                format!("{count} video{}", if count == 1 { "" } else { "s" })
                            }
                        }
                    } else if count > 0 {
                        match locale {
                            UiLocale::ZhCn => format!("{count} 首歌曲"),
                            UiLocale::EnUs => {
                                format!("{count} {}", if count == 1 { "track" } else { "tracks" })
                            }
                        }
                    } else {
                        label.clone()
                    };
                    g = g.child(
                        control(
                            format!("od-list-{i}"),
                            div()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(online_cover(
                                    artwork(v, twilight_core::ArtworkSize::Grid),
                                    size,
                                    14.,
                                    true,
                                    card,
                                    ink,
                                    muted,
                                    line,
                                    accent,
                                ))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(val(v, "name")),
                                )
                                .child(div().text_size(px(12.)).text_color(muted).child(sub)),
                        )
                        .on_click(move |_, _, cx| {
                            en.update(cx, |s, cx| s.play(Rail::Lists, i, cx))
                        }),
                    );
                }
                section = section.child(h).child(g);
            }
            if !has_content {
                section = section.child(if feed.loading {
                    div().text_color(muted).child(match locale {
                        UiLocale::ZhCn => format!("正在加载 {label} 的在线内容…"),
                        UiLocale::EnUs => format!("Loading online content from {label}…"),
                    })
                } else if !feed.error.is_empty() {
                    let retry = e.clone();
                    linehead()
                        .child(
                            div()
                                .min_w_0()
                                .text_size(px(13.))
                                .text_color(muted)
                                .child(feed.error.clone()),
                        )
                        .child(
                            control(
                                "od-retry".into(),
                                pill()
                                    .flex_none()
                                    .border_1()
                                    .border_color(line)
                                    .child(l(locale, "重试", "Retry")),
                            )
                            .on_click(move |_, _, cx| retry.update(cx, |s, cx| s.reload(cx))),
                        )
                } else {
                    linehead()
                        .child(if login && bili {
                            l(
                                locale,
                                "登录后查看收藏夹和收藏视频",
                                "Sign in to see your saved videos and folders",
                            )
                        } else if login && library && !recommendations {
                            l(
                                locale,
                                "登录后查看我的歌单",
                                "Sign in to see your playlists",
                            )
                        } else if login && library && scope.is_some_and(|c| !c.home_locked()) {
                            l(
                                locale,
                                "暂无公开推荐，登录后可查看我的歌单",
                                "No public recommendations. Sign in for your playlists.",
                            )
                        } else if login && recommendations {
                            l(locale, "登录后查看推荐", "Sign in to view recommendations")
                        } else if feed.from_library && bili {
                            l(locale, "还没有收藏夹", "No favorites folders yet")
                        } else if feed.from_library {
                            l(
                                locale,
                                "音乐库中还没有歌单",
                                "No playlists in your library yet",
                            )
                        } else if !recommendations && search {
                            l(locale, "搜索歌曲或歌手", "Search for a song or artist")
                        } else if !recommendations {
                            l(
                                locale,
                                "此音源不提供首页推荐",
                                "This source has no home feed",
                            )
                        } else {
                            l(locale, "暂无推荐内容", "No recommendations yet")
                        })
                        .child(action(
                            "empty",
                            primary.0,
                            primary.1,
                            pill().border_1().border_color(line),
                        ))
                })
            }
            out = out.child(section);
        } else if !feed.error.is_empty() {
            out = out.child(
                div()
                    .text_size(px(13.))
                    .text_color(muted)
                    .child(feed.error.clone()),
            );
        }
        out.child(
            div()
                .pt(px(20.))
                .border_t_1()
                .border_color(line)
                .flex()
                .justify_end()
                .child(action(
                    "manage",
                    l(locale, "管理音源  ↗", "Manage sources  ↗").into(),
                    A::OpenPluginsTool,
                    link(),
                )),
        )
        .into_any_element()
    }
}
