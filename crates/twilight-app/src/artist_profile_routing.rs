//! The grid and search reach one profile. The song tab keeps the live library selection lease.
use super::*;
use crate::artist_profile_controller::{ArtistContext, Signal, Tab};
impl TwilightDesktopApp {
    pub(super) fn sync_artist_profile(&mut self, cx: &mut Context<Self>) {
        if self.is_tour_mode {
            return;
        }
        let page = &self.local_pages.read(cx).model;
        let identity = page.detail_section == LibraryDetailSection::ArtistIdentity;
        let selected = (self.shell.read(cx).model.active_page_id == "artists"
            && page.route == LocalPageRoute::SongList
            && matches!(
                page.detail_section,
                LibraryDetailSection::ArtistDetail | LibraryDetailSection::ArtistIdentity
            ))
        .then(|| page.selected_artist.clone())
        .flatten();
        if let Some(a) = selected
            && let Some(rt) = &self.runtime
        {
            let language = if rt.app().resolved_locale() == twilight_core::AppLocale::EnUs {
                "en"
            } else {
                "zh-Hans"
            };
            let scroll = self.local_pages.read(cx).table_scroll.0.borrow().base_handle.clone();
            self.artist_profile.update(cx, |s, cx| {
                s.enter(
                    ArtistContext {
                        id: a.id,
                        name: a.name,
                        album_count: a.album_count,
                        track_count: a.track_count,
                        language: language.into(),
                    },
                    cx,
                );
                s.attach_host_scroll(scroll, cx);
                if identity { s.set_tab(Tab::Identity, cx); }
                else if s.tab() == Tab::Identity { s.set_tab(Tab::Overview, cx); }
            });
        } else {
            self.artist_profile.update(cx, |s, cx| s.leave(cx));
        }
        let songs = self.artist_profile.read(cx).tab() == Tab::Songs;
        self.local_pages.update(cx, |p, cx| {
            if p.artist_track_section != songs {
                p.artist_track_section = songs;
                cx.notify();
            }
        });
    }
    pub(super) fn set_artist_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.artist_profile.update(cx, |p, cx| p.set_tab(tab, cx));
        self.local_pages.update(cx, |p, cx| {
            p.artist_track_section = tab == Tab::Songs;
            p.model.detail_section = if tab == Tab::Identity { LibraryDetailSection::ArtistIdentity } else { LibraryDetailSection::ArtistDetail };
            cx.notify()
        });
        self.sync_shell_chrome(cx);
    }
    pub(super) fn open_artist_from_grid(
        &mut self,
        id: String,
        remember: bool,
        cx: &mut Context<Self>,
    ) {
        let previous = remember.then(|| self.current_history_entry(cx));
        let candidate = self
            .local_pages
            .read(cx)
            .model
            .artists
            .iter()
            .find(|a| a.id == id)
            .cloned()
            .or_else(|| {
                let rt = self.runtime.as_ref()?;
                rt.app()
                    .db()
                    .read(|c| {
                        let mut stmt = c.prepare_cached(
                            "SELECT name,album_count,track_count FROM artists WHERE artist_key=?1",
                        )?;
                        let mut rows = stmt.query([&id])?;
                        let Some(r) = rows.next()? else {
                            return Ok(None);
                        };
                        Ok(Some(twilight_pages::local_pages::ArtistProfileModel {
                            id: id.clone(),
                            name: r.get(0)?,
                            album_count: r.get::<_, i64>(1)? as usize,
                            track_count: r.get::<_, i64>(2)? as usize,
                            aliases: Vec::new(),
                            cover_url: None,
                            bio: String::new(),
                        }))
                    })
                    .ok()
                    .flatten()
            });
        let Some(artist) = candidate else {
            self.report_error("这位艺术家已不在当前曲库，请重新打开艺术家列表".into(), cx);
            return;
        };
        self.install_artist_page(artist,previous,cx);
    }
    pub(super) fn open_artist_by_name(&mut self,name:String,cx:&mut Context<Self>) {
        let Some(runtime)=self.runtime.as_ref() else{return};
        match crate::library_projection::artist_named(runtime,&name) {
            Ok(artist)=>{
                let previous=Some(self.current_history_entry(cx));
                self.install_artist_page(artist,previous,cx);
            }
            Err(error)=>self.report_error(error.to_string(),cx),
        }
    }
    fn install_artist_page(&mut self,artist:twilight_pages::local_pages::ArtistProfileModel,previous:Option<HistoryEntry>,cx:&mut Context<Self>) {
        self.navigate_page_root("artists", false, cx);
        self.prepare_collection_place(local_actions_controller::CollectionPlace::Artist(artist.id.clone()),cx);
        self.search_library_target = None;
        self.local_pages.update(cx, |p, cx| {
            p.model.album_detail_facts = None;
            p.model.selected_artist = Some(artist);
            p.model.route = LocalPageRoute::SongList;
            p.model.detail_section = LibraryDetailSection::ArtistDetail;
            p.model.song_display_mode = SongListDisplayMode::Table;
            p.model.sort_label = "名称 A-Z".into();
            cx.notify()
        });
        self.refresh_library_view(cx);
        self.settle_collection_place(cx);
        if let Some(prev) = previous {
            self.history_back.push(prev);
            self.history_forward.clear();
        }
        self.sync_shell_chrome(cx)
    }
    pub(super) fn artist_profile_back(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.artist_profile.read(cx).active() {
            return false;
        }
        let p = &self.local_pages.read(cx).model;
        if p.route != LocalPageRoute::SongList
            || !matches!(
                p.detail_section,
                LibraryDetailSection::ArtistDetail | LibraryDetailSection::ArtistIdentity
            )
        {
            return false;
        }
        if p.detail_section == LibraryDetailSection::ArtistIdentity {
            self.set_artist_tab(Tab::Overview, cx);
            self.refresh_library_view(cx);
            return true;
        }
        if self.artist_profile.update(cx, |s, cx| s.back(cx)) {
            return true;
        }
        if self.artist_profile.read(cx).tab() != Tab::Overview {
            self.set_artist_tab(Tab::Overview, cx);
            return true;
        }
        false
    }
    pub(super) fn artist_profile_action(&mut self, a: Signal, cx: &mut Context<Self>) {
        let p = &self.local_pages.read(cx).model;
        if p.route != LocalPageRoute::SongList
            || !matches!(
                p.detail_section,
                LibraryDetailSection::ArtistDetail | LibraryDetailSection::ArtistIdentity
            )
        {
            return;
        }
        match a {
            Signal::Back => {
                if matches!(self.history_back.last(),Some(HistoryEntry::Page(id)) if id=="artists")
                {
                    self.history_back.pop();
                    self.history_forward.push(self.current_history_entry(cx));
                }
                self.navigate_page_root("artists", true, cx);
                self.sync_shell_chrome(cx)
            }
            Signal::Play { shuffle } => self.play_artist_catalog(shuffle,cx),
            Signal::OpenAlbum(id) => self.handle_local_action(LocalPagesAction::OpenAlbum(id), cx),
            Signal::Albums => self.set_artist_tab(Tab::Albums, cx),
            Signal::Songs => self.set_artist_tab(Tab::Songs, cx),
            Signal::Overview => self.set_artist_tab(Tab::Overview, cx),
            Signal::Participation => self.set_artist_tab(Tab::Participation, cx),
            Signal::Identity(subject) => {
                self.set_artist_tab(Tab::Identity, cx);
                self.load_artist_identities(0, subject, 0, cx);
                self.sync_shell_chrome(cx);
            }
            Signal::RefreshIdentity => {
                if self.local_pages.read(cx).model.detail_section == LibraryDetailSection::ArtistIdentity {
                    let m = &self.local_pages.read(cx).model.artist_identity;
                    if !m.pending && !m.review.busy {
                        self.load_artist_identities(m.offset, m.selected.clone(), m.candidate_offset, cx);
                    }
                }
            }
        }
    }
}
