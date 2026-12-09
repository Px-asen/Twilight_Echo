//! ProviderMusicHome.vue, used unchanged by the live route and inert preview.
use super::css::{self, Cover, HOME};
use gpui::{prelude::*, *};
use std::rc::Rc;

#[derive(Clone, Default)]
pub(crate) struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: f64,
    pub cover: Option<String>,
}
#[derive(Clone, Default)]
pub(crate) struct Section {
    pub title: String,
    pub eyebrow: String,
    pub description: String,
    pub icon: String,
    pub requires_login: bool,
    pub tracks: Vec<Track>,
    pub error: String,
}
#[derive(Clone, Default)]
pub(crate) struct Playlist {
    pub id: String,
    pub name: String,
    pub creator: String,
    pub cover: Option<String>,
    pub play_count: u64,
    pub track_count: u64,
}
#[derive(Clone, Debug)]
pub(crate) enum Action {
    Login,
    Reload,
    Section(usize),
    Play(usize, usize),
    Playlist(usize),
    Discover,
}
pub(crate) type OnAction = Rc<dyn Fn(Action, &ClickEvent, &mut Window, &mut App)>;
#[derive(IntoElement)]
pub(crate) struct Home {
    pub label: String,
    pub accent: String,
    pub logged_in: bool,
    pub locked: bool,
    pub loading: bool,
    pub error: String,
    pub sections: Vec<Section>,
    pub playlists: Vec<Playlist>,
    pub current: Option<String>,
    pub supports_discovery: bool,
    pub width: f32,
    pub dark: bool,
    pub on_action: Option<OnAction>,
    pub rankings: Option<AnyElement>,
}
fn row() -> Div {
    div().flex().items_center().min_w_0()
}
fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
fn text(
    tag: &str,
    classes: &[&str],
    value: impl Into<SharedString>,
) -> twilight_ui::native_style_scope::NativeStyleScope<Div> {
    css::text(HOME, tag, classes, value)
}
fn surface(
    element: Div,
    tag: &str,
    classes: &[&str],
) -> twilight_ui::native_style_scope::NativeStyleScope<Div> {
    css::surface(element, HOME, tag, classes)
}
fn icon(name: &str, classes: &[&str]) -> twilight_ui::native_style_scope::NativeStyleScope<Div> {
    css::icon(HOME, name, classes)
}
fn duration(seconds: f64) -> String {
    if !seconds.is_finite() || seconds <= 0. {
        "—".into()
    } else {
        let s = seconds.floor() as u64;
        format!("{}:{:02}", s / 60, s % 60)
    }
}
fn count(n: u64) -> String {
    if n >= 100_000_000 {
        format!("{:.1} 亿次播放", n as f64 / 100_000_000.)
    } else if n >= 10_000 {
        format!("{:.1} 万次播放", n as f64 / 10_000.)
    } else {
        format!("{n} 次播放")
    }
}
impl Home {
    fn button(
        &self,
        id: impl Into<SharedString>,
        classes: &[&str],
        disabled: bool,
        action: Action,
        element: Div,
    ) -> AnyElement {
        let mut node = css::semantic(HOME, "button", classes);
        node.state.disabled = disabled;
        if classes
            .iter()
            .any(|c| matches!(*c, "music-track" | "music-feature-track"))
        {
            if let Action::Play(section, index) = &action {
                if let Some(track) = self
                    .sections
                    .get(*section)
                    .and_then(|s| s.tracks.get(*index))
                {
                    node.attributes
                        .insert("data-te-track-id".into(), track.id.clone());
                }
            }
        }
        let label = match &action {
            Action::Play(section, index) => self.sections.get(*section).and_then(|section| {
                if classes.contains(&"music-feature-play") {
                    Some(format!("播放{}", section.title))
                } else if classes
                    .iter()
                    .any(|class| matches!(*class, "music-track" | "music-feature-track"))
                {
                    section
                        .tracks
                        .get(*index)
                        .map(|track| format!("播放 {} · {}", track.title, track.artist))
                } else {
                    None
                }
            }),
            _ => None,
        };
        if let Some(label) = &label {
            node.attributes.insert("aria-label".into(), label.clone());
        }
        let callback = self.on_action.as_ref().map(|callback| {
            let callback = callback.clone();
            Rc::new(move |e: &ClickEvent, w: &mut Window, cx: &mut App| {
                callback(action.clone(), e, w, cx)
            }) as css::Click
        });
        let id: SharedString = id.into();
        css::control(
            element
                .id(id)
                .role(Role::Button)
                .cursor_pointer()
                .when_some(label, |element, label| element.aria_label(label)),
            node,
            callback,
        )
        .into_any_element()
    }
    fn image(&self, source: Option<String>) -> Cover {
        Cover {
            component: HOME,
            source,
            classes: vec![],
            dark: self.dark,
        }
    }
    fn heading(
        &self,
        title: &str,
        secondary: &str,
        action: Option<(&str, Action, &str)>,
    ) -> AnyElement {
        let heading = row().items_baseline().child(title.to_owned()).child(text(
            "span",
            &[],
            format!(" / {secondary}"),
        ));
        let mut header = row().justify_between().child(surface(heading, "h2", &[]));
        if let Some((label, action, id)) = action {
            header = header.child(
                self.button(
                    id.to_owned(),
                    &[],
                    false,
                    action,
                    row()
                        .child(label.to_owned())
                        .child(icon("arrow-right", &[])),
                ),
            );
        }
        surface(header, "header", &["music-section-head"]).into_any_element()
    }
    fn hero(&self, hero: &Section) -> AnyElement {
        let locked = hero.requires_login && !self.logged_in;
        let label = if locked {
            "登录查看每日推荐"
        } else if hero.tracks.is_empty() {
            "重新加载"
        } else {
            "播放全部"
        };
        let action = if locked {
            Action::Login
        } else if hero.tracks.is_empty() {
            Action::Reload
        } else {
            Action::Play(0, 0)
        };
        let glyph = if locked {
            "user"
        } else if hero.tracks.is_empty() {
            "refresh"
        } else {
            "play"
        };
        let mut actions = row().child(
            self.button(
                "disc-hero-play",
                &["music-primary"],
                hero.tracks.is_empty() && !locked && self.loading,
                action,
                row()
                    .child(icon(
                        glyph,
                        if glyph == "play" {
                            &["playback-icon"]
                        } else {
                            &[]
                        },
                    ))
                    .child(label),
            ),
        );
        if !hero.tracks.is_empty() && !locked {
            actions = actions.child(self.button(
                "disc-hero-open",
                &["music-hero-open"],
                false,
                Action::Section(0),
                row().child("查看歌曲").child(icon("arrow-up-right", &[])),
            ));
        }
        let foot = if locked {
            "登录后查看每日推荐".to_owned()
        } else if !hero.error.is_empty() {
            hero.error.clone()
        } else if !hero.tracks.is_empty() {
            format!("{} 首 · {}", hero.tracks.len(), self.label)
        } else {
            "本次暂无推荐，稍后再来听听".into()
        };
        let copy = surface(
            col()
                .w(relative(if self.width <= 560. { 1. } else { 1.1/2.1 }))
                .flex_shrink_0()
                .items_start()
                .child(surface(
                    row()
                        .w_full()
                        .child(twilight_pages::css_tracked_label(
                            "streaming-hero-eyebrow-text",
                            if hero.eyebrow.is_empty() { "SELECTED FOR TODAY".to_owned() }
                            else { hero.eyebrow.clone() },
                        ))
                        .child(surface(
                            div().min_w_0().child(twilight_pages::css_tracked_label(
                                "streaming-hero-position-text",
                                format!("01 / {:02}", self.sections.len()),
                            )),
                            "span",
                            &[],
                        )),
                    "p",
                    &["music-eyebrow"],
                ))
                .child(surface(div().min_w_0().child(twilight_pages::css_wrapping_label("streaming-hero-title-text",hero.title.clone())), "h2",&[]))
                .child(surface(div().min_w_0().child(twilight_pages::css_wrapping_label("streaming-hero-description-text",
                    if hero.description.is_empty() {
                        format!("来自 {} 的音乐精选。", self.label)
                    } else {
                        hero.description.clone()
                    })), "p",&["music-hero-description"]))
                .child(surface(actions, "div", &["music-hero-actions"]))
                .child(text("p", &["music-hero-foot"], foot)),
            "div",
            &["music-hero-copy"],
        );
        let mut hero_element = row().relative().items_stretch().child(copy);
        if self.width > 560. {
            hero_element = hero_element.child(super::home_artwork::Artwork {
                tracks: hero.tracks.clone(),
                width: self.width / 2.1,
                home_width: self.width,
                dark: self.dark,
            });
        }
        surface(hero_element, "section", &["music-hero"]).into_any_element()
    }
    fn quick(&self, hero: &Section) -> AnyElement {
        let mut grid = div()
            .grid()
            .grid_cols(if self.width > 560. { 2 } else { 1 });
        for (i, track) in hero.tracks.iter().take(6).enumerate() {
            let mut classes = vec!["music-track"];
            if self.current.as_deref() == Some(&track.id) {
                classes.push("is-current")
            }
            let cover = surface(
                div()
                    .relative()
                    .flex_shrink_0()
                    .child(self.image(track.cover.clone()).thumbnail(6.,format!("station-thumb-quick-{i}")))
                    .child(surface(
                        row()
                            .absolute()
                            .inset_0()
                            .justify_center()
                            .child(icon("play", &["playback-icon"])),
                        "span",
                        &["music-track-play"],
                    )),
                "span",
                &["music-track-cover"],
            );
            let button = self.button(
                format!("disc-quick-{i}"),
                &classes,
                false,
                Action::Play(0, i),
                row()
                    .child(
                        css::text(
                            HOME,
                            "span",
                            &["music-track-number"],
                            format!("{:02}", i + 1),
                        )
                        .w(px(18.))
                        .flex_shrink_0(),
                    )
                    .child(cover)
                    .child(surface(
                        col()
                            .flex_1()
                            .child(css::text(HOME, "strong", &[], track.title.clone()).truncate())
                            .child(css::text(HOME, "span", &[], track.artist.clone()).truncate()),
                        "span",
                        &["music-track-meta"],
                    ))
                    .child(text(
                        "span",
                        &["music-track-duration"],
                        duration(track.duration),
                    )),
            );
            grid = grid.child(button);
        }
        surface(
            col()
                .child(self.heading(
                    "先听这几首",
                    if hero.eyebrow.is_empty() {
                        "QUICK LISTEN"
                    } else {
                        &hero.eyebrow
                    },
                    Some(("全部歌曲", Action::Section(0), "disc-view-all")),
                ))
                .child(surface(grid, "div", &["music-track-grid"])),
            "section",
            &["music-track-section"],
        )
        .into_any_element()
    }
    fn features(&self) -> AnyElement {
        let mut grid = div()
            .grid()
            .grid_cols(if self.width > 560. { 2 } else { 1 })
            .items_start();
        for (i, section) in self.sections.iter().enumerate().skip(1).take(2) {
            let mut heading = col();
            if !section.eyebrow.is_empty() {
                heading = heading.child(text("p", &["music-eyebrow"], section.eyebrow.clone()));
            }
            heading = heading.child(text("h2", &[], section.title.clone()));
            let mut feature = col()
                .child(surface(
                    row()
                        .justify_between()
                        .child(surface(heading, "div", &[]))
                        .child(
                            self.button(
                                format!("disc-feature-{i}"),
                                &["music-feature-play"],
                                section.tracks.is_empty(),
                                Action::Play(i, 0),
                                row().justify_center().child(icon(
                                    section
                                        .icon
                                        .split_whitespace()
                                        .last()
                                        .unwrap_or("compass")
                                        .trim_start_matches("pi-"),
                                    &[],
                                )),
                            ),
                        ),
                    "header",
                    &[],
                ))
                .child(text(
                    "p",
                    &["music-feature-description"],
                    section.description.clone(),
                ));
            if !section.error.is_empty() || section.tracks.is_empty() {
                feature = feature.child(surface(
                    row()
                        .justify_between()
                        .child(text(
                            "span",
                            &[],
                            if section.error.is_empty() {
                                "本次暂无歌曲".to_owned()
                            } else {
                                section.error.clone()
                            },
                        ))
                        .child(self.button(
                            format!("disc-feature-retry-{i}"),
                            &[],
                            self.loading,
                            Action::Reload,
                            div().child("重试"),
                        )),
                    "div",
                    &["music-feature-empty"],
                ));
            }
            for (j, track) in section.tracks.iter().take(3).enumerate() {
                let mut classes = vec!["music-feature-track"];
                if self.current.as_deref() == Some(&track.id) {
                    classes.push("is-current")
                }
                feature = feature.child(
                    self.button(
                        format!("disc-feature-{i}-track-{j}"),
                        &classes,
                        false,
                        Action::Play(i, j),
                        row()
                            .w_full()
                            .child(
                                css::text(HOME, "span", &[], format!("{:02}", j + 1))
                                    .w(px(17.))
                                    .flex_shrink_0(),
                            )
                            .child(surface(
                                div().flex_shrink_0().child(self.image(track.cover.clone()).thumbnail(5.,format!("station-thumb-feature-{i}-{j}"))),
                                "span",
                                &["music-feature-cover"],
                            ))
                            .child(surface(
                                col().flex_1().child(track.title.clone()).child(
                                    css::text(HOME, "small", &[], track.artist.clone()).truncate(),
                                ),
                                "strong",
                                &[],
                            ))
                            .child(icon("play", &["playback-icon"])),
                    ),
                );
            }
            if !section.tracks.is_empty() {
                feature = feature.child(
                    self.button(
                        format!("disc-section-{i}"),
                        &["music-feature-more"],
                        false,
                        Action::Section(i),
                        row()
                            .justify_between()
                            .child(format!("查看全部 {} 首", section.tracks.len()))
                            .child(icon("arrow-up-right", &[])),
                    ),
                );
            }
            grid = grid.child(surface(
                feature,
                "article",
                if i == 2 {
                    &["music-feature", "music-feature-alt"]
                } else {
                    &["music-feature"]
                },
            ));
        }
        surface(grid, "section", &["music-features"]).into_any_element()
    }
    fn playlists(&self) -> AnyElement {
        let mut section =
            col().child(self.heading(
                "把喜欢，听成一张歌单",
                "CURATED PLAYLISTS",
                self.supports_discovery.then_some((
                    "发现更多",
                    Action::Discover,
                    "disc-open-discover",
                )),
            ));
        if self.playlists.is_empty() {
            section = section.child(surface(
                row()
                    .justify_between()
                    .child(text("span", &[], "暂时没有推荐歌单"))
                    .child(self.button(
                        "disc-playlists-retry",
                        &[],
                        self.loading,
                        Action::Reload,
                        div().child("重新加载"),
                    )),
                "div",
                &["music-feature-empty"],
            ));
        } else {
            let mut grid = div().grid().grid_cols(if self.width <= 560. {
                3
            } else if self.width <= 800. {
                4
            } else {
                6
            });
            for (i, playlist) in self.playlists.iter().take(12).enumerate() {
                let mut art = div()
                    .relative()
                    .w_full()
                    .aspect_square()
                    .child(self.image(playlist.cover.clone()))
                    .child(surface(
                        row()
                            .absolute()
                            .justify_center()
                            .child(icon("play", &["playback-icon"])),
                        "span",
                        &["music-playlist-symbol"],
                    ));
                if playlist.play_count > 0 || playlist.track_count > 0 {
                    art = art.child(text(
                        "span",
                        &["music-playlist-count"],
                        if playlist.play_count > 0 {
                            count(playlist.play_count)
                        } else {
                            format!("{} 首", playlist.track_count)
                        },
                    ));
                }
                grid = grid.child(
                    self.button(
                        format!("disc-card-{}", playlist.id),
                        &["music-playlist"],
                        false,
                        Action::Playlist(i),
                        col()
                            .child(surface(art, "span", &["music-playlist-art"]))
                            .child(
                                css::text(HOME, "strong", &[], playlist.name.clone()).line_clamp(2),
                            )
                            .child(
                                css::text(
                                    HOME,
                                    "small",
                                    &[],
                                    if playlist.creator.is_empty() {
                                        format!("{}精选", self.label)
                                    } else {
                                        playlist.creator.clone()
                                    },
                                )
                                .truncate(),
                            ),
                    ),
                );
            }
            section = section.child(surface(grid, "div", &["music-playlist-grid"]));
        }
        surface(section, "section", &["music-playlists"]).into_any_element()
    }
}
impl RenderOnce for Home {
    fn render(mut self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let body = if self.locked {
            surface(
                col()
                    .items_center()
                    .child(icon("headphones", &[]))
                    .child(text("h2", &[], "登录后查看推荐"))
                    .child(self.button(
                        "disc-login",
                        &["music-primary"],
                        false,
                        Action::Login,
                        row().child(format!("登录 {}", self.label)),
                    )),
                "div",
                &["music-state"],
            )
            .into_any_element()
        } else if self.loading && self.sections.is_empty() && self.playlists.is_empty() {
            surface(
                col()
                    .gap(px(24.))
                    .child(surface(div(), "div", &["music-skeleton-hero"]))
                    .child(row().gap(px(24.)).children(
                        (0..2).map(|_| surface(div().flex_1(), "div", &["music-skeleton-card"])),
                    )),
                "div",
                &["music-skeleton"],
            )
            .into_any_element()
        } else {
            let mut body = col();
            if !self.error.is_empty() {
                body = body.child(surface(
                    row()
                        .child(icon("info-circle", &[]))
                        .child(css::text(HOME, "span", &[], self.error.clone()).flex_1())
                        .child(self.button(
                            "disc-home-retry",
                            &[],
                            self.loading,
                            Action::Reload,
                            div().child("重新加载"),
                        )),
                    "div",
                    &["music-notice"],
                ));
            }
            if let Some(hero) = self.sections.first() {
                body = body.child(self.hero(hero));
            }
            if !self.logged_in {
                body = body.child(surface(
                    row()
                        .justify_between()
                        .child(text("span", &[], "先发现喜欢的音乐，登录后开始收听。"))
                        .child(
                            self.button(
                                "disc-home-login",
                                &[],
                                false,
                                Action::Login,
                                row()
                                    .child(format!("登录 {}", self.label))
                                    .child(icon("arrow-right", &[])),
                            ),
                        ),
                    "div",
                    &["music-login-strip"],
                ));
            }
            if let Some(hero) = self.sections.first().filter(|s| !s.tracks.is_empty()) {
                body = body.child(self.quick(hero));
            }
            if self.sections.len() > 1 {
                body = body.child(self.features());
            }
            body = body.child(self.playlists());
            surface(body, "div", &["music-content", "te-content-arrival"]).into_any_element()
        };
        let mut root = col().w_full().child(body);
        if let Some(rankings) = self.rankings.take() {
            root = root.child(surface(div().child(rankings), "div", &["music-rankings"]));
        }
        let mut semantic = css::semantic(HOME, "div", &["music-home"]);
        semantic.inline.insert(
            "--provider-accent".into(),
            if self.accent.is_empty() {
                "var(--te-primary-500)".into()
            } else {
                self.accent
            },
        );
        semantic
            .attributes
            .insert("aria-busy".into(), self.loading.to_string());
        css::node(root, semantic)
    }
}
