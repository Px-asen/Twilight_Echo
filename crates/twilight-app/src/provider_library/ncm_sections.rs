//! The library owns a small navigation stack: returning from a fan's playlist
//! or an artist album should restore the same tab, people and saved cards.
use super::*;
use twilight_core::{NcmShelf as Shelf, NcmSongs};
#[path = "entity_navigation.rs"]
mod entity_navigation;
#[path = "echo_library.rs"]
mod echo_library;
#[path = "ncm_recent_page.rs"]
mod recent_page;
#[path = "ncm_section_view.rs"]
mod view;
use entity_navigation::EntityOrigin;
pub(crate) use entity_navigation::track_artists;
pub(super) use entity_navigation::lookup_discovery_credit;
#[derive(Clone, Copy, PartialEq, Debug)]
enum Stage {
    Follows,
    Followers,
    User,
    Artist,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Tab {
    Songs,
    Albums,
    Playlists,
}
struct Frame {
    scroll:gpui::ScrollHandle,
    kind: Stage,
    entity: Value,
    rows: Vec<Value>,
    lists: Vec<Value>,
    intro: String,
    followed: Option<bool>,
    tab: Tab,
    load: Flag,
    error: String,
    busy: bool,
    writing: bool,
}
pub(super) struct Sections {
    history: Vec<EntityOrigin>,
    grid_columns: std::rc::Rc<std::cell::Cell<u16>>,
    pub(super) recent: twilight_core::RecentViewOptions,
    saved: Shelf,
    saved_rows: Vec<Value>,
    saved_limit: usize,
    release: String,
    saved_error: String,
    saved_busy: bool,
    saved_load: Flag,
    frames: Vec<Frame>,
    pub(super) songs: Option<NcmSongs>,
    pub(super) play_first: bool,
}
impl Default for Sections {
    fn default() -> Self {
        Self {
            history: Vec::new(),
            grid_columns: Default::default(),
            recent: Default::default(),
            saved: Shelf::Albums,
            saved_rows: vec![],
            saved_limit: 40,
            release: String::new(),
            saved_error: String::new(),
            saved_busy: false,
            saved_load: flag(),
            frames: vec![],
            songs: None,
            play_first: false,
        }
    }
}
impl Sections {
    pub(super) fn reset(&mut self) {
        self.saved_load.store(true, Ordering::Release);
        for frame in &self.frames {
            frame.load.store(true, Ordering::Release)
        }
        *self = Self::default()
    }
    pub(super) fn frame_scroll(&self)->Option<&gpui::ScrollHandle>{self.frames.last().map(|v|&v.scroll)}
    pub(super) fn frame_key(&self)->Option<String>{self.frames.last().map(|v|format!("{:?}:{}",v.kind,v.entity["id"]))}
    pub(super) fn motion_depth(&self)->usize {self.frames.len()+self.history.len()}
    pub(super) fn has_frame(&self) -> bool {
        !self.frames.is_empty()
    }
    pub(super) fn artist_collection(&self) -> bool {
        // A nested album or playlist still has the artist frame underneath it.
        self.songs == Some(NcmSongs::Artist)
            && self.frames.last().is_some_and(|f| f.kind == Stage::Artist && f.tab != Tab::Songs)
    }
    pub(super) fn observed(&self) -> Value {
        json!({"saved":format!("{:?}",self.saved),"savedCount":self.saved_rows.len(),"savedVisible":self.saved_limit,"savedBusy":self.saved_busy,"savedError":self.saved_error,"filter":self.release,"frames":self.frames.iter().map(|f|format!("{:?}",f.kind)).collect::<Vec<_>>(),"stage":self.frames.last().map(|f|json!({"id":f.entity["id"],"rows":f.rows.len(),"lists":f.lists.len(),"tab":format!("{:?}",f.tab),"busy":f.busy,"error":f.error,"followed":f.followed})),"songs":self.songs.as_ref().map(|k|format!("{k:?}"))})
    }
}
#[derive(Default)]
struct ResultSet {
    artist: Option<Value>,
    issues: Vec<String>,
    rows: Vec<Value>,
    lists: Vec<Value>,
    intro: String,
    followed: Option<bool>,
}
fn array(v: Value) -> twilight_core::CoreResult<Vec<Value>> {
    serde_json::from_value(v).map_err(Into::into)
}
impl Library {
    pub(super) fn active_supports(&self, method: &str) -> bool {
        // These four Bilibili methods exist only to give RPC consumers a clear unsupported
        // error. Registration alone must not expose playlist mutation buttons.
        if self.active_provider_id().as_deref() == Some("bili")
            && matches!(
                method,
                "createPlaylist"
                    | "deletePlaylist"
                    | "addTracksToPlaylist"
                    | "removeTracksFromPlaylist"
            )
        {
            return false;
        }

        self.external.as_ref().map_or_else(
            || {
                self.home
                    .as_ref()
                    .is_some_and(|h| h.active_supports(method))
            },
            |source| source.supports(method),
        )
    }
    pub(super) fn load_saved(&mut self, shelf: Shelf, cx: &mut Context<Self>) {
        let needed = match shelf {
            Shelf::Albums => "fetchSavedAlbums",
            Shelf::Artists => "fetchSavedArtists",
            _ => "fetchSavedAlbums",
        };
        if !self.active_supports(needed) {
            return;
        }
        let (Some(rt), Some(lib)) = (self.rt.clone(), self.home.clone()) else {
            return;
        };
        let s = &mut self.sections;
        invalidate(&mut s.saved_load);
        s.saved = shelf;
        s.saved_busy = true;
        s.saved_rows.clear();
        s.saved_error.clear();
        s.release.clear();
        s.saved_limit = 40;
        let f = s.saved_load.clone();
        let cancel = f.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            array(lib.ncm_read(&rt, shelf, &Value::Null, &cancel).await?)
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                s.sections.saved_busy = false;
                match result {
                    Ok(Ok(v)) => s.sections.saved_rows = v,
                    Ok(Err(e)) => s.sections.saved_error = e.to_string(),
                    Err(e) => s.sections.saved_error = e.to_string(),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    fn sections_clear_detail(&mut self) {
        self.commands.clear();
        self.ncm.reset();
        invalidate(&mut self.nav);
        invalidate(&mut self.play_cancel);
        invalidate(&mut self.query_cancel);
        self.detail = None;
        self.menu = Menu::None;
        self.error.clear();
        self.busy = false;
        self.sections.songs = None;
        self.sections.play_first = false;
    }
    pub(super) fn sections_back(&mut self, cx: &mut Context<Self>) -> bool {
        if self.restore_entity_origin(cx) {
            return true;
        }
        if self.sections.frames.is_empty() {
            self.sections.songs = None;
            self.sections.play_first = false;
            return false;
        }
        let is_stage = self.detail.is_none() || self.sections.songs == Some(NcmSongs::Artist);
        self.sections_clear_detail();
        if is_stage && let Some(f) = self.sections.frames.pop() {
            f.load.store(true, Ordering::Release)
        }
        if let Some(f) = self.sections.frames.last()
            && f.kind == Stage::Artist
            && f.tab == Tab::Songs
        {
            self.section_songs(NcmSongs::Artist, f.entity.clone(), cx);
        }
        (self.signal)(Signal::Chrome);
        cx.notify();
        true
    }
    pub(super) fn section_songs(&mut self, kind: NcmSongs, entity: Value, cx: &mut Context<Self>) {
        if matches!(&kind, NcmSongs::Recent(_))
            && !matches!(&self.sections.songs, Some(NcmSongs::Recent(_)))
        {
            self.sections.recent = self
                .rt
                .as_ref()
                .map(|r| r.recent_view_preferences())
                .unwrap_or_else(twilight_core::RecentViewOptions::history_defaults);
        }
        self.sections.songs = Some(kind);
        self.open_with(entity, false, cx)
    }
    pub(super) fn open_track_album(&mut self, track: &Value, cx: &mut Context<Self>) {
        let aid = &track["albumId"];
        if aid.is_null() || aid.as_str().is_some_and(|s| s.is_empty()) {
            self.notice("这首歌曲没有可用的专辑详情标识".into(), false, cx);
            return;
        }
        if !self.active_supports("fetchAlbumTracks") {
            self.notice("当前音源暂不支持这首歌曲的专辑详情".into(), false, cx);
            return;
        }
        let entity = json!({
            "id": aid,
            "name": track["album"].as_str().unwrap_or("专辑"),
            "artist":track["albumArtist"].as_str().or_else(||track["artist"].as_str()).unwrap_or(""),
            "cover":track["cover"],"coverSource":track["coverSource"],"picUrl": track["coverUrl"]
        });
        self.remember_entity_origin();
        self.section_songs(NcmSongs::Album, entity, cx);
    }
    pub(super) fn start_heart_mode(&mut self, song_id: Option<String>, cx: &mut Context<Self>) {
        let Some(rt) = self.rt.clone() else { return };
        let pid = self.active_provider_id();
        invalidate(&mut self.play_cancel);
        let f = self.play_cancel.clone();
        let cancel = f.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            rt.start_heart_mode(pid, song_id, cancel).await
        });
        cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                match res {
                    Ok(Ok(_)) => s.notice("已开启心动模式".into(), false, cx),
                    Ok(Err(e)) => s.notice(e.to_string(), true, cx),
                    Err(e) => s.notice(e.to_string(), true, cx),
                }
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn stage_home_artist(&mut self,entity:Value,cx:&mut Context<Self>){self.stage(Stage::Artist,entity,cx)}
    fn stage(&mut self, kind: Stage, entity: Value, cx: &mut Context<Self>) {
        self.sections_clear_detail();
        self.sections.frames.push(Frame {
            scroll:gpui::ScrollHandle::new(),
            kind,
            followed: matches!(kind, Stage::User | Stage::Artist)
                .then(|| entity["followed"] == true),
            entity: entity.clone(),
            rows: vec![],
            lists: vec![],
            intro: String::new(),
            tab: Tab::Songs,
            load: flag(),
            error: String::new(),
            busy: true,
            writing: false,
        });
        self.load_stage(cx);
        if kind == Stage::Artist && entity["linkedUserId"].is_null() {
            self.section_songs(NcmSongs::Artist, entity, cx)
        }
        (self.signal)(Signal::Chrome);
        cx.notify()
    }
    fn load_stage(&mut self, cx: &mut Context<Self>) {
        let source = self.entity_source();
        let (Some(f), Some(rt), Some(source)) =
            (self.sections.frames.last_mut(), self.rt.clone(), source)
        else {
            return;
        };
        invalidate(&mut f.load);
        let flag = f.load.clone();
        let cancel = flag.clone();
        f.busy = true;
        f.error.clear();
        let kind = f.kind;
        let entity = f.entity.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            let mut entity = entity;
            let linked = kind == Stage::Artist && !entity["linkedUserId"].is_null();
            if linked
                && let Ok(matches) = source
                    .read(&rt, Shelf::ArtistLookup, &entity, &cancel)
                    .await
            {
                let norm = |s: &str| s.split_whitespace().collect::<String>().to_lowercase();
                let name = norm(entity["name"].as_str().unwrap_or(""));
                if let Some(m) = matches["items"].as_array().and_then(|rows| {
                    rows.iter().find(|v| {
                        !name.is_empty() && v["name"].as_str().is_some_and(|n| norm(n) == name)
                    })
                }) {
                    entity["id"] = m["id"].clone();
                    if !m["picUrl"].is_null() {
                        entity["picUrl"] = m["picUrl"].clone();
                    }
                }
            }
            let read = |k| source.read(&rt, k, &entity, &cancel);
            let mut set = ResultSet::default();
            if kind == Stage::Artist {
                let (albums, lists, intro, sub) = tokio::join!(
                    read(Shelf::ArtistAlbums),
                    read(Shelf::ArtistPlaylists),
                    read(Shelf::ArtistIntro),
                    read(Shelf::ArtistFollowed)
                );
                match albums.and_then(array) {
                    Ok(v) => set.rows = v,
                    Err(e) if !source.public() => set.issues.push(format!("专辑：{e}")),
                    Err(_) => {}
                }
                match lists.and_then(array) {
                    Ok(v) => set.lists = v,
                    Err(e) if !source.public() => set.issues.push(format!("创建的歌单：{e}")),
                    Err(_) => {}
                }
                if linked && let Ok(extra) = read(Shelf::LinkedUserPlaylists).await.and_then(array)
                {
                    for card in extra {
                        if !set.lists.iter().any(|v| v["id"] == card["id"]) {
                            set.lists.push(card)
                        }
                    }
                }
                if let Ok(text) = intro {
                    set.intro = text.as_str().unwrap_or("").to_owned()
                }
                set.followed = if source.public() {
                    sub.ok().and_then(|v| v.as_bool())
                } else {
                    Some(sub.ok().and_then(|v| v.as_bool()).unwrap_or(false))
                };
                if linked {
                    set.artist = Some(entity.clone())
                }
            } else {
                set.rows = array(
                    read(match kind {
                        Stage::Follows => Shelf::Follows,
                        Stage::Followers => Shelf::Followers,
                        Stage::User => Shelf::UserPlaylists,
                        _ => unreachable!(),
                    })
                    .await?,
                )?;
            }
            Ok::<_, twilight_core::CoreError>(set)
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |s, cx| {
                if flag.load(Ordering::Acquire) {
                    return;
                }
                let at_top = s
                    .sections
                    .frames
                    .last()
                    .is_some_and(|f| Arc::ptr_eq(&f.load, &flag));
                let Some(f) = s
                    .sections
                    .frames
                    .iter_mut()
                    .find(|f| Arc::ptr_eq(&f.load, &flag))
                else {
                    return;
                };
                f.busy = false;
                match result {
                    Ok(Ok(set)) => {
                        f.rows = set.rows;
                        f.lists = set.lists;
                        f.intro = set.intro;
                        if kind == Stage::Artist {
                            f.followed = set.followed;
                            f.error = set.issues.join("；");
                            if let Some(card) = set.artist {
                                f.entity = card.clone();
                                if at_top && s.detail.is_none() {
                                    let scroll = (f.tab == Tab::Songs).then(|| f.scroll.clone());
                                    s.section_songs(NcmSongs::Artist, card, cx);
                                    if let (Some(scroll), Some(detail)) = (scroll, &s.detail) {
                                        detail.inherit_artist_scroll(&scroll);
                                    }
                                }
                            }
                        }
                    }
                    Ok(Err(e)) => f.error = e.to_string(),
                    Err(e) => f.error = e.to_string(),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    fn artist_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        let Some(f) = self.sections.frames.last_mut() else {
            return;
        };
        if f.tab == tab {
            return;
        }
        // The shared stage still plays the artist's songs while browsing covers.
        // Keep the browse lease and the song list's own scroll position alive.
        f.tab = tab;
        f.scroll = gpui::ScrollHandle::new();
        self.menu = Menu::None;
        self.commands.clear();
        if self.detail.is_none() && !f.busy {
            let entity = f.entity.clone();
            self.section_songs(NcmSongs::Artist, entity, cx);
        }
        cx.notify()
    }
    fn follow_subject(&mut self, cx: &mut Context<Self>) {
        let source = self.entity_source();
        let (Some(f), Some(rt), Some(source)) =
            (self.sections.frames.last_mut(), self.rt.clone(), source)
        else {
            return;
        };
        if f.writing {
            return;
        }
        let Some(next) = f.followed.map(|v| !v) else {
            return;
        };
        let artist = f.kind == Stage::Artist;
        let id = f.entity["id"].clone();
        let flag = f.load.clone();
        let cancel = flag.clone();
        f.writing = true;
        f.error.clear();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            source.follow(&rt, artist, &id, next, cancel).await
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |s, cx| {
                if flag.load(Ordering::Acquire) {
                    return;
                }
                let at_top = s
                    .sections
                    .frames
                    .last()
                    .is_some_and(|f| Arc::ptr_eq(&f.load, &flag));
                let Some(f) = s
                    .sections
                    .frames
                    .iter_mut()
                    .find(|f| Arc::ptr_eq(&f.load, &flag))
                else {
                    return;
                };
                f.writing = false;
                match result {
                    Ok(Ok(source)) => {
                        f.followed = Some(next);
                        f.entity["followed"] = next.into();
                        let card = f.entity.clone();
                        let public = source.public();
                        s.apply_entity_source(source);
                        if !public {
                            let saved = s.sections.saved;
                            s.load_saved(saved, cx);
                        }
                        if at_top && s.sections.songs == Some(NcmSongs::Artist) {
                            s.section_songs(NcmSongs::Artist, card, cx)
                        }
                    }
                    Ok(Err(e)) => f.error = e.to_string(),
                    Err(e) => f.error = e.to_string(),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
}
