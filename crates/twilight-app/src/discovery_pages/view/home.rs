use super::*;
use super::flow_section::Controls;
fn field<'a>(record:&'a Value,key:&str)->&'a str {record[key].as_str().unwrap_or_default()}
impl Pages {
    pub(super) fn home_view(&self, width: f32, viewport:f32,p: &BohrPalette, cx: &mut Context<Self>) -> Div {
        let mut root = col().w_full().gap(px(44.));
        let c = self.scope.as_ref().expect("home provider");
        let active = c.active.as_ref().expect("selected");
        let present = active
            .ui
            .as_ref()
            .and_then(|u| u.streaming_home.as_ref())
            .is_some();
        if present {
            return self.provider_music_home(width, p, cx);
        }
        if c.home_locked() {
            root = root.child(
                status("登录后查看推荐", if present { "" } else { &active.name }, p).child(action(
                    "disc-login",
                    format!("登录 {}", active.name),
                    "user",
                    true,
                    p,
                    Box::new(cx.listener(|s, _, _, _| s.login())),
                )),
            );
        } else if self.loading && self.home.sections.is_empty() {
            return root.child(self.skeleton(p, width));
        } else {
            if let Some(err) = &self.home.error {
                let notice = if present {
                    row().gap(px(10.)).child(txt(err, 14., p.fg_muted, false))
                } else {
                    status("推荐加载失败", err, p)
                };
                root = root.child(notice.child(action(
                    "disc-home-retry",
                    "重新加载",
                    "refresh",
                    false,
                    p,
                    Box::new(cx.listener(|s, _, _, cx| s.load_home(true, cx))),
                )));
                if !present {
                    return self.rankings(root, width, p, cx);
                }
            }
            let main = if present {
                0
            } else {
                self.home
                    .sections
                    .iter()
                    .position(|s| s.definition.id == "daily")
                    .unwrap_or(0)
            };
            let hero=self.home.sections.get(main);
            let stations=self.legacy_station_indices(main);
            let duo=!stations.is_empty();
            let chart=hero.is_some_and(|s| !s.tracks.is_empty());
            // Only the actual section siblings in .home-flow count. Rankings and
            // the locked, loading or error branches live outside this subtree.
            let count=1 + usize::from(hero.is_some()) + usize::from(duo) + usize::from(chart);
            let policy=self.shell.as_ref().and_then(|s|s.upgrade()).map(|s|s.read(cx).model.bar_motion_ms).unwrap_or(280);
            let mut index=0;
            if hero.is_some() {
                let ctl=Controls::default(); index+=1;
                root=root.child(ctl.section("hero",index,count,policy,self.legacy_hero(main,width,viewport,&ctl,p,cx)));
            }
            if duo {
                let ctl=Controls::default(); index+=1;
                root=root.child(ctl.section("duo",index,count,policy,self.legacy_stations(stations,width,viewport,&ctl,p,cx)));
            }
            if chart {
                let ctl=Controls::default(); index+=1;
                root=root.child(ctl.section("chart",index,count,policy,self.chart(main,width,viewport,&ctl,p,cx)));
            }
            let shelf_controls=Controls::default();
            let actions = present && c.supports("fetchDiscoveryPlaylists");
            let title = if present {
                "把喜欢，听成一张歌单  /  CURATED PLAYLISTS".into()
            } else {
                format!("{} 精选歌单", active.name)
            };
            let mut shelf = col().gap(px(16.)).child(
                row()
                    .justify_between()
                    .child(col().gap(px(4.)).child(txt(title, 22., p.fg, true)).when(
                        !present,
                        |d| {
                            d.child(txt(
                                format!("为你挑选 {} 份歌单", self.home.playlists.len()),
                                14.,
                                p.fg_muted,
                                false,
                            ))
                        },
                    ))
                    .when(actions, |d| {
                        d.child(action(
                            "disc-open-discover",
                            "发现更多",
                            "arrow-right",
                            false,
                            p,
                            Box::new(cx.listener(|s, _, _, _| (s.signal)(Signal::Discovery))),
                        ))
                    }),
            );
            let cols = (width / 155.).floor().max(2.) as usize;
            let sz = (width - 16. * (cols - 1) as f32) / cols as f32;
            let len = if present {
                self.home.playlists.len().min(12)
            } else {
                self.home.playlists.len()
            };
            for part in self.home.playlists[..len].chunks(cols) {
                let mut r = row().gap(px(16.)).items_start();
                for card in part {
                    r = r.child(shelf_controls.target(format!("disc-card-{}",id(card)),sec_card(self, card, sz, p, cx)))
                }
                shelf = shelf.child(r)
            }
            if len == 0 {
                shelf = shelf.child(txt(
                    if present {
                        "暂时没有推荐歌单"
                    } else {
                        "暂无推荐歌单，稍后再来看看"
                    },
                    14.,
                    p.fg_muted,
                    false,
                ))
            }
            root = root.child(shelf_controls.section("shelf",index+1,count,policy,shelf));
        }
        self.rankings(root, width, p, cx)
    }
    fn provider_music_home(&self, width: f32, p: &BohrPalette, cx: &mut Context<Self>) -> Div {
        use crate::streaming_components::{
            Document,
            home::{Action, Home, Playlist, Section, Track},
        };
        let scope = self.scope.as_ref().expect("home provider");
        let active = scope.active.as_ref().expect("selected provider");
        let resolver = self
            .rt
            .as_deref()
            .map(crate::library_projection::CoverResolver::new);
        let cover = |v: &Value| {
            resolver.as_ref().and_then(|r| {
                r.provider_reference(
                    v,
                    &[
                        "coverSmallSource",
                        "coverSmall",
                        "coverSource",
                        "cover",
                        "coverUrl",
                    ],
                )
                .and_then(|origin| r.display(&origin, twilight_core::ArtworkSize::Grid))
            })
        };
        let sections = self
            .home
            .sections
            .iter()
            .map(|s| Section {
                title: s.definition.title.clone(),
                eyebrow: s.definition.eyebrow.clone().unwrap_or_default(),
                description: s.definition.description.clone().unwrap_or_default(),
                icon: s.definition.icon.clone(),
                requires_login: s.definition.requires_login == Some(true),
                error: s.error.clone().unwrap_or_default(),
                // StreamingPage passes its first 24 hydrated tracks to ProviderMusicHome;
                // opening a section still uses the complete native browse session.
                tracks: s
                    .tracks
                    .iter()
                    .take(24)
                    .map(|t| Track {
                        id: id(t),
                        title: field(t, "title").into(),
                        artist: field(t, "artist").into(),
                        album: field(t, "album").into(),
                        duration: t["duration"].as_f64().unwrap_or_default(),
                        cover: cover(t),
                    })
                    .collect(),
            })
            .collect();
        let playlists = self
            .home
            .playlists
            .iter()
            .take(12)
            .map(|v| Playlist {
                id: id(v),
                name: string(v, "name"),
                creator: string(v, "creatorName"),
                cover: cover(v),
                play_count: v["playCount"].as_u64().unwrap_or_default(),
                track_count: v["trackCount"].as_u64().unwrap_or_default(),
            })
            .collect();
        let entity = cx.entity();
        let on_action = std::rc::Rc::new(
            move |action: Action, _: &ClickEvent, _: &mut Window, cx: &mut App| {
                entity.update(cx, |s, cx| match action {
                    Action::Login => s.login(),
                    Action::Reload => s.load_home(true, cx),
                    Action::Section(n) => s.section(n, cx),
                    Action::Play(n, i) => s.play(n, i, false, cx),
                    Action::Discover => (s.signal)(Signal::Discovery),
                    Action::Playlist(i) => {
                        if let Some(card) = s.home.playlists.get(i).cloned() {
                            s.show_detail(card, None, cx)
                        }
                    }
                })
            },
        );
        let rankings = if active.id == "ncm" && scope.supports("fetchToplists") {
            Some(self.rankings(col(), width, p, cx).into_any_element())
        } else {
            None
        };
        let theme = cx.global::<ActiveThemeState>().clone();
        div().w_full().child(Document {
            fill: false,
            has_player: true,
            theme,
            child: Home {
                label: active.name.clone(),
                accent: active
                    .ui
                    .as_ref()
                    .and_then(|u| u.color.clone())
                    .unwrap_or_default(),
                logged_in: scope.logged_in,
                locked: scope.home_locked(),
                loading: self.loading,
                error: self.home.error.clone().unwrap_or_default(),
                sections,
                playlists,
                current: self.current.as_ref().map(|(id, _)| id.clone()),
                supports_discovery: scope.supports("fetchDiscoveryPlaylists"),
                width,
                dark: p.is_dark,
                on_action: Some(on_action),
                rankings,
            }
            .into_any_element(),
        })
    }
    fn chart(
        &self,
        n: usize,
        width: f32,
        viewport:f32,
        controls:&Controls,
        p: &BohrPalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let tracks = &self.home.sections[n].tracks;
        let mut out = col().gap(px(6.));
        if tracks.is_empty() {
            return out;
        };
        let label=format!("{} 为你精选",name(self));
        out=out.child(row().justify_between().mb(px(12.)).items_center().child(col().gap(px(4.))
            .child(txt(label,22.,p.fg,true)).child(txt("点一首就开始 · 队列自动接上整份推荐",13.,p.fg_muted,false)))
            .child(controls.target("disc-view-all", action("disc-view-all","完整歌单","chevron-right",false,p,Box::new(cx.listener(move|s,_,_,cx|s.section(n,cx)))))));
        let per = if viewport>1100. {2} else {1};
        let sz = (width - 28. * (per - 1) as f32) / per as f32;
        for (chunk, rows) in tracks
            .iter()
            .take(8)
            .collect::<Vec<_>>()
            .chunks(per)
            .enumerate()
        {
            let mut r = row().gap(px(28.));
            for (i, t) in rows.iter().enumerate() {
                let ix = chunk * per + i;
                let dur = t["duration"].as_f64().unwrap_or_default() as u32;
                let current = self
                    .current
                    .as_ref()
                    .is_some_and(|(id, _)| t["id"] == id.as_str());
                let key = format!("disc-quick-{ix}");
                let mut credits = row().gap(px(4.)).min_w_0().overflow_hidden();
                for (j,artist) in provider_library::Library::home_artist_credits(t).into_iter().enumerate(){
                    let Some(label)=artist["name"].as_str().filter(|n|!n.trim().is_empty()).map(str::to_owned)else{continue};
                    if j>0{credits=credits.child(txt("/",12.,p.fg_muted,false));}
                    let id=format!("disc-credit-{ix}-{j}");
                    let link=div().id(SharedString::from(id.clone())).role(gpui::Role::Button).aria_label(label.clone()).focusable().tab_index(0)
                        .cursor_pointer().min_w_0().hover(|d|d.underline()).focus_visible(|d|d.underline())
                        .on_click(cx.listener(move |s,_,_,cx|{cx.stop_propagation();s.open_chart_artist(artist.clone(),cx)}))
                        .child(txt(label,12.,p.fg_muted,false).truncate());
                    credits=credits.child(controls.target(id,link));
                }

                let b = row()
                    .id(SharedString::from(key.clone()))
                    .focusable()
                    .tab_index(0)
                    .focus_visible(|b| b.border_2())
                    .w(px(sz))
                    .h(px(66.))
                    .px(px(12.))
                    .gap(px(14.))
                    .rounded(px(10.))
                    .when(current, |d| d.bg(p.primary_soft))
                    .cursor_pointer()
                    .hover(|d| d.bg(p.glass_bg_strong))
                    .on_click(cx.listener(move |s, _, _, cx| s.play(n, ix, false, cx)))
                    .child(txt(format!("{:02}", ix + 1), 16., p.fg_muted, true).w(px(34.)))
                    .child(div().size(px(48.)).flex_shrink_0().child(crate::streaming_components::css::Cover{component:"data-v-te-streaming-home",source:display_cover(self,t),classes:vec![],dark:p.is_dark}.thumbnail(8.,format!("station-thumb-chart-{ix}"))))
                    .child(
                        col()
                            .flex_1()
                            .child(txt(field(t, "title"), 14., p.fg, true).truncate())
                            .child(credits),
                    )
                    .child(txt(
                        if dur == 0 {
                            "—".into()
                        } else {
                            format!("{}:{:02}", dur / 60, dur % 60)
                        },
                        12.,
                        p.fg_muted,
                        false,
                    ));
                r = r.child(controls.target(&key, audit(&key, b)))
            }
            out = out.child(r)
        }
        out
    }
}
