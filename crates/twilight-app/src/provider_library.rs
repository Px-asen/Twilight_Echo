//! The signed-in streaming library and its account-scoped collection view.
#[path="discovery_pages/detail_adapter.rs"] mod discovery_adapter;
mod actions;
mod ncm_management;
mod source_hearts;
mod css_detail;
mod echo_detail;
mod batch;
mod recent_selection;
mod recent_motion;
pub use recent_selection::{RecentLocalAction, RecentTicket};
mod ncm_sections;
pub(crate) use ncm_sections::track_artists;
mod scroll_controls;
mod playlist_cache;
mod view;
use gpui::{Context, ListAlignment, ListState, prelude::*, px};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use twilight_core::{ProviderBrowse, ProviderBrowseWindow, ProviderLibrary, TwilightRuntime};
#[derive(Clone, Debug)]
pub enum Signal {
    Chrome,
    Movie(String),
    TrackInfo(Value),
    HistoryArtist { key: Option<String>, name: String },
    HistoryAlbum { source: String, track_id: String },
    /// A provider recording selected in a mixed-source table. None selects its album.
    ProviderCredit { track: Value, artist: Option<Value> },
    RecentEdit { action: RecentLocalAction, ticket: RecentTicket, rows: Vec<twilight_core::twilight_db::library::TrackRecord>, revision: i64 },
    Error(String),
    Login,
}
type Flag = Arc<AtomicBool>;
fn flag() -> Flag {
    Arc::new(AtomicBool::new(false))
}
fn invalidate(f: &mut Flag) {
    f.store(true, Ordering::Release);
    *f = flag()
}
// The display owns its scope. Navigating away while an open request finishes must
// also release the newly created session, not just the one currently on screen.
struct Lease {
    rt: Arc<TwilightRuntime>,
    scope: ProviderBrowse,
    io: tokio::runtime::Handle,
}
impl Drop for Lease {
    fn drop(&mut self) {
        let r = self.rt.clone();
        let s = self.scope.clone();
        self.io.spawn(async move {
            let _ = r.close_provider_browse(&s).await;
        });
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Menu {
    None,
    Sources,
    RecentSource,
    RecentFilters,
    Sort,
}
#[derive(Clone, Copy, PartialEq)]
enum Category {
    All,
    Created,
    Saved,
}
#[path="provider_library/part_groups.rs"]mod part_groups;
struct Detail {
    batch: batch::State,
    hearts:source_hearts::Hearts,
    parts:part_groups::PartView,
    card: Value,
    scope: Option<Arc<Lease>>,
    order: Value,
    query: String,
    sort: &'static str,
    desc: bool,
    total: usize,
    loaded: usize,
    more: bool,
    key: Option<playlist_cache::Key>,
    count: usize,
    duration: f64,
    pages: BTreeMap<usize, Vec<Value>>,
    pending: BTreeSet<usize>,
    list: ListState,
    selected: Option<usize>,
    selection: actions::RangeSelection,
    failed: BTreeSet<usize>,
    loaded_at: Instant,
}
impl Detail {
    fn new(card: Value) -> Self {
        Self {
            batch: Default::default(),
            hearts:Default::default(),
            parts:Default::default(),
            card,
            scope: None,
            order: json!({}),
            query: String::new(),
            sort: "default",
            desc: false,
            total: 0,
            loaded: 0,
            more: false,
            key: None,
            count: 0,
            duration: 0.,
            pages: Default::default(),
            pending: Default::default(),
            list: ListState::new(1, ListAlignment::Top, px(150.)),
            selected: None,
            selection: Default::default(),
            failed: Default::default(),
            loaded_at: Instant::now(),
        }
    }
    fn row(&self, i: usize) -> Option<&Value> {
        self.parts.track(i).or_else(||self.pages.get(&(i / 200 * 200)).and_then(|p|p.get(i % 200)))
    }
    fn inherit_artist_scroll(&self, scroll: &gpui::ScrollHandle) {
        let offset = -scroll.offset().y;
        if offset > px(0.) {
            self.list.scroll_to(gpui::ListOffset { item_ix: 0, offset_in_item: offset });
        }
    }
    fn refresh_list_len(&mut self, old: usize, new: usize) {
        if old == 0 && new > 0 {
            // The header is already scrollable while we wait for the first rows.
            let at = self.list.logical_scroll_top();
            let height = if self.card["id"] == "recent" { 68. } else { 64. };
            self.list.reset_with_uniform_height(new + 1, px(height));
            if at != gpui::ListOffset::default() {
                self.list.scroll_to(at);
            }
        } else if old != new {
            self.list.splice(old.min(new) + 1..old + 1, new.saturating_sub(old));
        }
    }
    fn display_len(&self) -> usize {
        self.parts.len(self.total) + usize::from(self.more && (self.parts.enabled || self.loaded >= self.total))
    }
    fn receive_parts(&mut self, rows: twilight_core::ProviderBrowseRows) {
        if rows.loaded < self.loaded { return; }
        let old = self.display_len();
        self.total = rows.filtered_total;
        self.loaded = rows.loaded;
        self.count = rows.loaded;
        self.more = !rows.complete;
        self.duration = if rows.complete { rows.duration } else { 0. };
        self.parts.receive(rows);
        self.refresh_list_len(old, self.display_len());
    }
    fn receive(&mut self, w: ProviderBrowseWindow) {
        // Windows for the same immutable session can finish out of order.
        if w.loaded >= self.loaded && (self.more || self.loaded == 0 || w.complete) {
            let old = self.display_len();
            self.loaded = w.loaded;
            self.more = !w.complete;
            self.count = if w.complete { w.loaded } else { w.total.max(w.loaded) };
            self.total = if w.complete { w.total } else { self.count };
            self.duration = if w.complete { w.duration } else { 0. };
            self.refresh_list_len(old, self.display_len());
        }
        self.pending.remove(&w.offset);
        self.failed.remove(&w.offset);
        if self.pages.len() >= 5
            && !self.pages.contains_key(&w.offset)
            && let Some(k) = self
                .pages
                .keys()
                .max_by_key(|k| k.abs_diff(w.offset))
                .copied()
        {
            self.pages.remove(&k);
        }
        self.pages.insert(w.offset, w.items);
    }
}
#[cfg(test)]
mod detail_tests {
    use super::*;

    #[test]
    fn first_rows_keep_header_scroll_but_new_details_start_at_top() {
        let mut d = Detail::new(json!({"id": "artist"}));
        let at = gpui::ListOffset { item_ix: 0, offset_in_item: px(87.) };
        d.list.scroll_to(at);
        d.refresh_list_len(0, 200);
        assert_eq!(d.list.logical_scroll_top(), at);
        assert_eq!(d.list.item_count(), 201);

        let mut other = Detail::new(json!({"id": "album"}));
        other.refresh_list_len(0, 10);
        assert_eq!(other.list.logical_scroll_top(), gpui::ListOffset::default());
    }

    #[test]
    fn artist_scroll_transfers_then_yields_to_new_input() {
        let frame = gpui::ScrollHandle::new();
        frame.set_offset(gpui::point(px(0.), px(-45.)));
        let mut d = Detail::new(json!({"id": "artist"}));
        d.inherit_artist_scroll(&frame);
        assert_eq!(d.list.logical_scroll_top().offset_in_item, px(45.));
        let latest = gpui::ListOffset { item_ix: 0, offset_in_item: px(65.) };
        d.list.scroll_to(latest);
        d.refresh_list_len(0, 10);
        assert_eq!(d.list.logical_scroll_top(), latest);
    }
}

pub struct Library {
    search_editor_only: bool,
    search_editor_motion:twilight_ui::dialog_motion::DialogTransition,
    search_editor_opener:Option<gpui::FocusHandle>,
    external: Option<discovery_adapter::Source>,
    shell: Option<gpui::WeakEntity<twilight_shell::AppShellView>>,
    rt: Option<Arc<TwilightRuntime>>,
    commands: actions::Commands,
    ncm:ncm_management::Management,
    sections:ncm_sections::Sections,
    scroll_drag: Option<f32>,
    library_scroll: gpui::ScrollHandle,
    signal: Arc<dyn Fn(Signal) + Send + Sync>,
    home: Option<Arc<ProviderLibrary>>,
    pending_catalog: Option<Arc<ProviderLibrary>>,
    /// The last library of each source, shown while a fresh one is read.
    kept: BTreeMap<String, Arc<ProviderLibrary>>,
    shelf_dirty: bool,
    main_recent: bool,
    recent_revision: Option<[i64;2]>,
    recent_anchor: Option<usize>,
    recent_select: Option<&'static str>,
    recent_sources: Vec<(String,String,String)>,
    detail: Option<Detail>,
    detail_cache: playlist_cache::Cache,
    current: Option<(String, usize)>,
    nav: Flag,
    query_cancel: Flag,
    play_cancel: Flag,
    active: bool,
    menu: Menu,
    category: Category,
    visible: usize,
    error: String,
    busy: bool,
    echo: echo_detail::Slot,
}
pub(crate) struct RecentLocation {
    source: String,
    options: twilight_core::RecentViewOptions,
    scroll: gpui::ListOffset,
}
impl Drop for Library {
    fn drop(&mut self) {
        self.sections.reset();self.ncm.reset();
        self.commands.clear();
        for f in [&self.nav, &self.query_cancel, &self.play_cancel] {
            f.store(true, Ordering::Release);
        }
    }
}
impl Library {
    pub fn new(
        rt: Option<Arc<TwilightRuntime>>,
        signal: Arc<dyn Fn(Signal) + Send + Sync>,
    ) -> Self {
        Self {
            rt,
            search_editor_only:false,search_editor_motion:Default::default(),search_editor_opener:None,
            external: None,
            shell: None,
            commands: Default::default(),
            ncm:Default::default(),
            sections:Default::default(),
            scroll_drag: None,
            library_scroll: gpui::ScrollHandle::new(),
            signal,
            home: None,
            pending_catalog:None,
            kept: Default::default(),
            shelf_dirty: false,
            main_recent: false,
            recent_revision: None,
            recent_anchor: None,
            recent_select: None,
            recent_sources: vec![],
            detail: None,
            detail_cache: Default::default(),
            current: None,
            nav: flag(),
            query_cancel: flag(),
            play_cancel: flag(),
            active: false,
            menu: Menu::None,
            category: Category::All,
            visible: 48,
            error: String::new(),
            busy: false,
            echo: Default::default(),
        }
    }
    pub(crate) fn attach_shell(&mut self, shell: gpui::WeakEntity<twilight_shell::AppShellView>) {
        self.shell = Some(shell);
    }
    pub fn playback(&mut self, id: Option<(&str, usize)>, cx: &mut Context<Self>) {
        if self.current.as_ref().map(|c| (c.0.as_str(), c.1)) != id {
            self.current = id.map(|(s, i)| (s.into(), i));
            if self.main_recent {self.find_recent_anchor(cx);cx.notify();}
            if self.has_detail() {
                cx.notify()
            }
        }
    }
    #[cfg(feature="visual-tests")]
    pub(crate) fn displayed_history_track(&self,index:usize)->Option<String>{
        self.detail.as_ref()?.row(index)?["id"].as_str().map(str::to_owned)
    }
    #[cfg(feature="visual-tests")]
    pub(crate) fn displayed_playing_row(&self)->Option<(&str,usize)> {
        let (id,_)=self.current.as_ref()?;
        self.detail.as_ref()?.pages.iter().find_map(|(start,page)|{
            page.iter().position(|v|v["id"].as_str()==Some(id.as_str())).map(|n|(id.as_str(),start+n))
        })
    }
    pub fn observed(&self) -> Value {
        let d = self.detail.as_ref();
        let sync = self.rt.as_ref().map(|r| {
            let s = r.ncm_listening_sync_status();
            json!({
                "enabled": s.enabled,
                "available": s.available,
                "lastSubmittedTitle": s.last_submitted_title,
                "lastSubmittedSeconds": s.last_submitted_seconds,
                "lastError": s.last_error,
            })
        });
        json!({"parts":d.map(|d|d.parts.observed()),"recentAnchor":self.recent_anchor,"sections":self.sections.observed(),"ncm":self.ncm.observed(),"listeningSync":sync,"scroll":d.map(|v|json!({"first":v.list.logical_scroll_top().item_ix,"offset":f32::from(v.list.scroll_px_offset_for_scrollbar().y),"max":f32::from(v.list.max_offset_for_scrollbar().y),"dragRatio":self.scroll_drag})),"actions":self.commands.observed(),"selectedCount":d.map_or(0,|v|v.selection.len()),"batchFavorite":d.and_then(|v|v.batch.favorite),"provider":self.home.as_ref().and_then(|h|h.active.as_ref()).map(|p|&p.id),"detail":d.map(|d|&d.card["id"]),"count":d.map(|d|d.count),"filtered":d.map(|d|d.total),"query":d.map(|d|&d.query),"sort":d.map(|d|d.sort),"duration":d.map(|d|d.duration),"selected":d.and_then(|d|d.selected),"busy":self.busy,"error":self.error})
    }
    pub(super) fn toggle_ncm_listening_sync(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.rt.as_ref() else {
            return;
        };
        let next = !rt.ncm_listening_sync_status().enabled;
        match rt.set_ncm_listening_sync_enabled(next) {
            Ok(_) => self.notice(
                if next {
                    "已开启网易云听歌记录同步".into()
                } else {
                    "已关闭网易云听歌记录同步".into()
                },
                false,
                cx,
            ),
            Err(err) => self.notice(err.to_string(), true, cx),
        }
    }
    pub fn active_provider_id(&self)->Option<String>{self.external.as_ref().and_then(|s|s.active()).or_else(||self.home.as_ref().and_then(|h|h.active.as_ref())).map(|p|p.id.clone())}
    pub(crate) fn owned_playlists_summary(&self) -> Vec<(String, String)> {
        let Some(home) = self.home.as_ref() else {
            return Vec::new();
        };
        home.playlists
            .iter()
            .filter(|p| p["owned"] == true)
            .filter_map(|p| {
                let id = if let Some(s) = p["id"].as_str() {
                    s.to_owned()
                } else if p["id"].is_null() {
                    return None;
                } else {
                    p["id"].to_string()
                };
                let name = p["name"].as_str().unwrap_or("未命名歌单").to_owned();
                Some((id, name))
            })
            .collect()
    }
    pub fn has_detail(&self) -> bool {
        self.active && !self.main_recent && (self.detail.is_some() || self.sections.has_frame())
    }
    pub fn history_changed(&mut self, observed:[i64;2],cx:&mut Context<Self>) {
        if self.main_recent && !self.busy && self.recent_revision.is_some_and(|previous|previous!=observed) {
            self.recent_revision=Some(observed);
            self.refresh_recent(cx);
        }
    }
    pub fn refresh_recent(&mut self,cx:&mut Context<Self>) {
        if self.main_recent && let Some(d)=self.detail.as_ref() { self.open_with(d.card.clone(),true,cx); }
    }
    pub fn enter_recent(&mut self, cx: &mut Context<Self>) {
        if !self.main_recent {
            self.leave();
            self.active = true;
            self.main_recent = true;

            self.section_songs(twilight_core::NcmSongs::Recent("all".into()), json!({"id":"recent","name":"最近播放"}),cx);
        }
    }
    pub(crate) fn recent_location(&self) -> Option<RecentLocation> {
        if !self.main_recent { return None; }
        let twilight_core::NcmSongs::Recent(source) = self.sections.songs.as_ref()? else {return None};
        Some(RecentLocation {
            source: source.clone(),
            options: self.sections.recent.clone(),
            scroll: self.detail.as_ref()?.list.logical_scroll_top(),
        })
    }
    pub(crate) fn restore_recent_location(&mut self, place:RecentLocation,cx:&mut Context<Self>) {
        self.leave();
        self.active=true;
        self.main_recent=true;
        self.sections.songs=Some(twilight_core::NcmSongs::Recent(place.source));
        self.sections.recent=place.options;
        self.open_with_scroll(json!({"id":"recent","name":"最近播放"}),false,Some(place.scroll),cx);
    }
    pub fn enter(&mut self, cx: &mut Context<Self>) {
        if self.main_recent { self.leave(); }
        if !self.active {
            self.active = true;
            self.load(None, false, cx)
        }
    }
    pub fn leave(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        self.main_recent=false;
        self.recent_revision=None;
        self.recent_anchor=None;self.recent_select=None;
        self.recent_sources.clear();
        self.external=None;
        self.sections.reset();
        self.ncm.reset();
        self.commands.clear();
        invalidate(&mut self.nav);
        invalidate(&mut self.query_cancel);
        invalidate(&mut self.play_cancel);
        self.keep_home();
        self.pending_catalog=None;
        self.keep_detail();
        self.menu = Menu::None;
    }
    fn keep_home(&mut self) {
        if let Some(home) = self.home.take()
            && home.logged_in && home.error.is_none()
            && let Some(p) = &home.active
        {
            self.kept.insert(p.id.clone(), home);
        }
    }
    /// Puts the last library on screen at once if the source and account are still the same.
    fn show_kept(&self, rt: &Arc<TwilightRuntime>, id: Option<&str>, cx: &mut Context<Self>) {
        let id = id.map_or_else(|| rt.app().settings().snapshot().streaming_active_provider, str::to_owned);
        let Some(kept) = self.kept.get(&id).cloned() else { return };
        let (rt, lib, f) = (rt.clone(), kept.clone(), self.nav.clone());
        let check = gpui_tokio::Tokio::spawn(cx, async move { rt.library_is_current(&lib).await });
        cx.spawn(async move |this, cx| {
            if !matches!(check.await, Ok(true)) { return }
            let _ = this.update(cx, |s, cx| {
                if !f.load(Ordering::Acquire) && s.busy && s.home.is_none() {
                    s.home = Some(kept);
                    cx.notify();
                }
            });
        }).detach();
    }
    fn load(&mut self, id: Option<String>, force: bool, cx: &mut Context<Self>) {
        self.load_library(id, force, None, cx);
    }

    pub(crate) fn return_to_playlist(&mut self, provider: String, id: Value, cx: &mut Context<Self>) {
        if self.main_recent { self.leave(); }
        self.active = true;
        if self.active_provider_id().as_ref() == Some(&provider) && self.external.is_none()
            && !self.busy && self.home.as_ref().is_some_and(|lib| lib.error.is_none())
        {
            if self.detail.as_ref().is_some_and(|d| d.card["id"] == id)
                && self.sections.songs.is_none()
            {
                return;
            }
            self.open_origin_card(id, cx);
        } else {
            self.load_library(Some(provider), false, Some(id), cx);
        }
    }

    fn open_origin_card(&mut self, id: Value, cx: &mut Context<Self>) {
        let Some(lib) = self.home.as_ref() else { return };
        let card = lib.playlists.iter().chain(&lib.liked_playlists).chain(std::iter::once(&lib.liked))
            .find(|card| card["id"] == id).cloned()
            .unwrap_or_else(|| json!({"id":id,"name":"来源歌单"}));
        self.sections.reset();
        self.open(card, cx);
    }

    fn load_library(&mut self, id: Option<String>, force: bool, origin: Option<Value>, cx: &mut Context<Self>) {
        self.shelf_dirty = false;
        self.library_scroll=gpui::ScrollHandle::new();
        let Some(rt) = self.rt.clone() else { return };
        if force{rt.artwork().retry_failed();}
        self.external=None;
        self.sections.reset();
        self.ncm.reset();
        self.commands.clear();
        invalidate(&mut self.nav);
        invalidate(&mut self.query_cancel);
        invalidate(&mut self.play_cancel);
        self.keep_home();
        self.pending_catalog=None;
        if force {
            self.detail_cache.clear();
            self.detail = None;
        } else {
            self.keep_detail();
        }
        self.error.clear();
        self.menu = Menu::None;
        self.busy = true;
        self.category = Category::All;
        self.visible = 48;
        if !force { self.show_kept(&rt, id.as_deref(), cx); }
        let target = id.clone().zip(origin);
        let f = self.nav.clone();
        let cancel = f.clone();
        let (send,recv)=tokio::sync::oneshot::channel();
        let next=f.clone();
        cx.spawn(async move|this,cx|{if let Ok(data)=recv.await{let _=this.update(cx,|s,cx|{
            if !next.load(Ordering::Acquire)&&s.busy{s.pending_catalog=Some(data);cx.notify();}
        });}}).detach();
        let job=gpui_tokio::Tokio::spawn(cx,async move{rt.provider_library_with_selection(id,force,cancel,
            move|lib|{let _=send.send(Arc::new(lib.clone()));}).await});
        cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                s.busy = false;
                s.pending_catalog=None;
                match res {
                    // A failed refresh does not take away the library already on screen.
                    Ok(Ok(lib)) if target.as_ref().is_some_and(|(provider, _)|
                        lib.active.as_ref().map(|p| &p.id) != Some(provider)) => {
                        s.error = "来源歌单的音源不可用".into();
                    }
                    Ok(Ok(lib)) if s.home.is_some() && lib.error.is_some() => {
                        s.notice(lib.error.unwrap_or_default(), true, cx);
                    }
                    Ok(Err(e)) if s.home.is_some() => s.notice(e.to_string(), true, cx),
                    Ok(Ok(lib)) => {
                        s.detail_cache.retain_context(lib.playlist_cache_context().as_deref());
                        s.error = lib.error.clone().unwrap_or_default();
                        s.home = Some(Arc::new(lib));
                        if let Some((_, id)) = target && s.error.is_empty() {
                            s.open_origin_card(id, cx);
                        } else {
                            s.load_saved(twilight_core::NcmShelf::Albums,cx);
                        }
                    }
                    Ok(Err(e)) => s.error = e.to_string(),
                    Err(e) => s.error = e.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn select_source(&mut self, id: String, cx: &mut Context<Self>) {
        if let Some(r) = &self.rt
            && let Err(e) = r
                .app()
                .update_settings(|s| s.streaming_active_provider = id.clone())
        {
            self.error = e.to_string();
            cx.notify();
            return;
        }
        self.detail_cache.clear();
        self.detail = None;
        self.load(Some(id), false, cx)
    }
    pub fn back(&mut self, cx: &mut Context<Self>) -> bool {
        if self.main_recent { if self.menu!=Menu::None {self.menu=Menu::None; cx.notify(); return true;} return false; }
        if self.ncm_dismiss(cx) || self.sections_back(cx){return true}
        if !self.has_detail() {
            return false;
        }
        if self.shelf_dirty {
            self.load(self.active_provider_id(),true,cx);
            (self.signal)(Signal::Chrome);
            return true;
        }
        self.ncm.reset();
        self.commands.clear();
        invalidate(&mut self.nav);
        invalidate(&mut self.query_cancel);
        invalidate(&mut self.play_cancel);
        self.keep_detail();
        self.menu = Menu::None;
        self.error.clear();
        self.busy = false;
        (self.signal)(Signal::Chrome);
        cx.notify();
        true
    }
    fn move_card(&mut self, id: &str, to: &str, cx: &mut Context<Self>) {
        if let (Some(r), Some(home)) = (&self.rt, &mut self.home) {
            Arc::make_mut(home).move_playlist(r, id, to);
            cx.notify();
        }
    }
    fn step_card(&mut self, id: &str, step: isize, cx: &mut Context<Self>) {
        let Some(home) = &self.home else { return };
        let ids = home
            .playlists
            .iter()
            .filter(|p| view::accepts(self.category, p))
            .map(|p| view::label(&p["id"]))
            .collect::<Vec<_>>();
        if let Some(to) = ids
            .iter()
            .position(|s| s == id)
            .and_then(|i| i.checked_add_signed(step))
            .and_then(|i| ids.get(i))
        {
            self.move_card(id, to, cx);
        }
    }
    fn open(&mut self, card: Value, cx: &mut Context<Self>) {
        self.open_with(card, false, cx)
    }
    fn open_with(&mut self, card: Value, force: bool, cx: &mut Context<Self>) {
        self.open_with_scroll(card,force,None,cx)
    }
    fn open_with_scroll(&mut self, card: Value, force: bool, scroll: Option<gpui::ListOffset>, cx: &mut Context<Self>) {
        // Associate autoplay with this navigation request; a failed or canceled open
        // must not start the next, unrelated playlist.
        let play_first = std::mem::take(&mut self.sections.play_first);
        let Some(rt) = self.rt.clone() else { return };
        if !self.main_recent && self.home.is_none() && self.external.is_none() { return }
        let key = self.playlist_key(&card);
        let background = force && self.detail.as_ref().is_some_and(|d| {
            d.scope.is_some() && (self.main_recent || (key.is_some() && key == d.key))
        });
        invalidate(&mut self.nav);
        self.menu = Menu::None;
        self.error.clear();
        if !background {
            self.recent_anchor = None;
            self.recent_select = None;
            self.ncm.reset();
            self.commands.clear();
            invalidate(&mut self.play_cancel);
            invalidate(&mut self.query_cancel);
            self.keep_detail();
            self.detail = Some(Detail::new(card.clone()));
            self.detail.as_mut().unwrap().key = key.clone();
        }
        self.busy = !background || self.main_recent;
        (self.signal)(Signal::Chrome);
        cx.notify();
        if !force && let Some(key) = &key {
            self.detail_cache.retain_context(Some(&key.context));
            if let Some(mut cached) = self.detail_cache.take(key) {
                let lease = cached.scope.as_ref().unwrap().clone();
                let f = self.nav.clone();
                let cancel = f.clone();
                let check = gpui_tokio::Tokio::spawn(cx, async move {
                    rt.cached_browse_is_current(&lease.scope, &cancel).await
                });
                cx.spawn(async move |this, cx| {
                    let valid = matches!(check.await, Ok(true));
                    let _ = this.update(cx, |s, cx| {
                        if f.load(Ordering::Acquire) { return; }
                        if !valid {
                            s.detail_cache.clear();
                            s.request_detail(card, false, scroll, play_first, cx);
                            return;
                        }
                        let stale = cached.loaded_at.elapsed() >= Duration::from_secs(300);
                        if let Some(src) = &s.external {
                            src.mark_opened(&cached.scope.as_ref().unwrap().scope);
                        }
                        cached.card = card.clone();
                        s.detail = Some(cached);
                        s.busy = false;
                        cx.notify();
                        if play_first { s.play_all(cx); }
                        s.request_detail(card, stale, None, false, cx);
                    });
                }).detach();
                return;
            }
        }
        self.request_detail(card, force, scroll, play_first, cx);
    }

    fn request_detail(&mut self, card: Value, force: bool, scroll: Option<gpui::ListOffset>, play_first: bool, cx: &mut Context<Self>) {
        let Some(r) = self.rt.clone() else { return };
        let (home, external) = (self.home.clone(), self.external.clone());
        let recent_opts = self.sections.recent.clone();
        let kind = self.sections.songs.as_ref().map(|v| match v {
            twilight_core::NcmSongs::Liked(_) => twilight_core::NcmSongs::Liked(force),
            other => other.clone()
        });
        let main_recent = self.main_recent;
        let prior = self.detail.as_ref().filter(|d| d.scope.is_some());
        let refresh = prior.is_some() && !main_recent;
        let order = prior.filter(|_| refresh).map(|d| d.order.clone()).unwrap_or_else(|| json!({}));
        let expected_order = order.clone();
        let display = prior.filter(|_| refresh).map_or(0, |d| d.list.logical_scroll_top().item_ix.saturating_sub(1));
        let offset = display / 200 * 200;
        let cached_pages: Vec<_> = prior.filter(|d| refresh && !d.parts.enabled)
            .into_iter().flat_map(|d| d.pages.iter().map(|(&start, rows)| (start, rows.len()))).collect();
        let groups = prior.filter(|d| refresh && d.parts.enabled).map(|d| d.parts.preferences());
        let expected_groups = groups.clone();
        let f = self.nav.clone();
        let cancel = f.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            let sources = if matches!(kind,Some(twilight_core::NcmSongs::Recent(_))) {
                r.recent_source_options().await
            } else { Vec::new() };
            let mut revision=None;
            let w = if main_recent {
                let Some(twilight_core::NcmSongs::Recent(source))=&kind else {return Err(twilight_core::CoreError::Conflict("历史页面已切换".into()));};
                let (w, stamp)=r.open_recent_history(source,&recent_opts,&cancel).await?;revision=Some(stamp);w
            } else {match (external, home) {
                (Some(src), _) => src.open(&r, &card, kind.as_ref(), force, &cancel).await?,
                (None,Some(lib))=>match kind.as_ref(){
                    Some(twilight_core::NcmSongs::Recent(src))=>lib.ncm_recent(&r,src,&recent_opts,&cancel).await?,
                    Some(k)=>lib.ncm_songs(&r,k,&card,&cancel).await?,
                    None=>r.open_library_playlist(&lib,&card,force,&cancel).await?
                },
                _ => unreachable!(),
            }};
            let lease = Lease {
                rt: r.clone(),
                scope: w.scope.clone(),
                io: tokio::runtime::Handle::current(),
            };
            let mut parts = None;
            let mut page = w;
            let mut extra = Vec::new();
            if let Some(prefs) = groups {
                let mut rows = r.visible_browse_rows(&lease.scope, display, &order, &prefs, &cancel).await?;
                if offset > 0 && rows.rows.is_empty() && rows.total_rows > 0 {
                    let end = (rows.total_rows - 1) / 200 * 200;
                    rows = r.provider_browse_rows(&lease.scope, end, &order, &prefs, &cancel).await?;
                }
                parts = Some(rows);
            } else if refresh {
                let projected = !order["query"].as_str().unwrap_or("").trim().is_empty()
                    || order["sort"].as_str().is_some_and(|sort| sort != "default");
                if offset != 0 || projected || display >= page.items.len()
                    || cached_pages.iter().any(|&(start, len)| start == 0 && len > page.items.len()) {
                    page = r.provider_browse_window(&lease.scope, offset, 200, &order, &cancel).await?;
                }
                if offset > 0 && page.items.is_empty() && page.total > 0 {
                    let end = (page.total - 1) / 200 * 200;
                    page = r.provider_browse_window(&lease.scope, end, 200, &order, &cancel).await?;
                }
                // Rehydrate only pages already local to the new lease, without
                // pulling the rest of the remote playlist for comparison.
                for (start, len) in cached_pages {
                    if start != page.offset && start < page.total && start < page.loaded && len > 0 {
                        extra.push(r.provider_browse_window(&lease.scope, start,
                            len.min(page.loaded - start), &order, &cancel).await?);
                    }
                }
            }
            Ok::<_, twilight_core::CoreError>((lease, page, parts, extra, sources, revision))
        });
        cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) { return; }
                s.busy = false;
                match res {
                    Ok(Ok((lease, page, parts, extra, sources, revision))) => {
                        let Some(old) = s.detail.as_ref() else { return };
                        if refresh && (old.order != expected_order || old.selection.len() != 0
                            || expected_groups.is_some_and(|prefs| prefs != old.parts.preferences())) {
                            if old.selection.len() != 0 {
                                s.notice("已保留选区，结束多选后可刷新歌单".into(), false, cx);
                            }
                            return;
                        }
                        s.recent_sources = sources;
                        s.recent_revision = revision;
                        let mut d = Detail::new(old.card.clone());
                        d.key = old.key.clone();
                        if refresh {
                            d.query = old.query.clone();
                            d.sort = old.sort;
                            d.desc = old.desc;
                            d.order = old.order.clone();
                            d.parts.inherit_preferences(&old.parts);
                        }
                        d.parts.enabled = lease.scope.provider == "bili"
                            && !matches!(s.sections.songs,Some(twilight_core::NcmSongs::Artist));
                        d.scope = Some(Arc::new(lease));
                        let need_parts = d.parts.enabled && parts.is_none();
                        if let Some(rows) = parts {
                            d.receive_parts(rows);
                        } else {
                            d.receive(page);
                            for window in extra { d.receive(window); }
                        }
                        if refresh {
                            let latest = old.list.logical_scroll_top().item_ix.saturating_sub(1);
                            if display != latest && latest < old.parts.len(old.total)
                                && (if d.parts.enabled { d.parts.row(latest).is_none() } else { d.row(latest).is_none() }) {
                                // Scrolling while a refresh is pending must never
                                // replace visible rows with a shorter prefix.
                                return;
                            }
                            if !d.parts.enabled && old.total == d.total && old.count == d.count
                                && old.more == d.more && old.loaded == d.loaded && old.pages == d.pages {
                                d.list = old.list.clone();
                                d.pages = std::mem::take(&mut s.detail.as_mut().unwrap().pages);
                            }
                        }
                        let old = s.detail.as_ref().unwrap();
                        if let Some(src) = &s.external { src.mark_opened(&d.scope.as_ref().unwrap().scope); }
                        if refresh || (main_recent && old.scope.is_some()) {
                            d.restore_position(old);
                        } else if let Some(mut at) = scroll {
                            at.item_ix = at.item_ix.min(d.total);
                            d.list.scroll_to(at);
                        } else if old.scope.is_none() {
                            d.restore_position(old);
                        }
                        invalidate(&mut s.query_cancel);
                        s.detail = Some(d);
                        if need_parts { s.fetch_parts(0, cx); }
                        if main_recent { s.find_recent_anchor(cx); }
                        if play_first { s.play_all(cx); }
                    }
                    Ok(Err(e)) => s.detail_failed(e.to_string(), cx),
                    Err(e) => s.detail_failed(e.to_string(), cx),
                }
                cx.notify();
            });
        }).detach();
    }
    fn detail_failed(&mut self, message: String, cx: &mut Context<Self>) {
        self.error = message;
        let Some(lease) = self.detail.as_ref().and_then(|d| d.scope.clone()) else { return };
        if self.main_recent { return; }
        let f = self.nav.clone();
        let cancel = f.clone();
        let scope = lease.scope.clone();
        let rt = lease.rt.clone();
        let check = gpui_tokio::Tokio::spawn(cx, async move {
            rt.cached_browse_is_current(&scope, &cancel).await
        });
        cx.spawn(async move |this, cx| {
            if matches!(check.await, Ok(true)) { return; }
            let _ = this.update(cx, |s, cx| {
                if !f.load(Ordering::Acquire) && let Some(d) = &mut s.detail
                    && d.scope.as_ref().is_some_and(|current| Arc::ptr_eq(current, &lease)) {
                    invalidate(&mut s.query_cancel);
                    invalidate(&mut s.play_cancel);
                    s.commands.clear();
                    s.detail_cache.clear();
                    *d = Detail::new(d.card.clone());
                    cx.notify();
                }
            });
        }).detach();
    }
    fn fetch(&mut self, offset: usize, header: bool, cx: &mut Context<Self>) {
        let Some(d) = self.detail.as_mut() else {
            return;
        };
        let Some(lease) = &d.scope else { return };
        let off = offset / 200 * 200;
        if (!header && (d.row(offset).is_some() || d.failed.contains(&off)))
            || !d.pending.insert(off)
        {
            return;
        }
        let (r, scope) = (lease.rt.clone(), lease.scope.clone());
        let mut order = d.order.clone();
        if header {
            order["complete"] = true.into();
        }
        let f = self.query_cancel.clone();
        let cancel = f.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            r.provider_browse_window(&scope, off, 200, &order, &cancel)
                .await
        });
        cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                let Some(d) = s.detail.as_mut() else { return };
                d.pending.remove(&off);
                match res {
                    Ok(Ok(w)) => d.receive(w),
                    e => {
                        d.failed.insert(off);
                        let message = match e {
                            Ok(Err(e)) => e.to_string(),
                            Err(e) => e.to_string(),
                            _ => unreachable!(),
                        };
                        s.detail_failed(message, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn reorder(&mut self, query: String, sort: &'static str, desc: bool, cx: &mut Context<Self>) {
        let Some(d) = self.detail.as_mut() else {
            return;
        };
        invalidate(&mut self.query_cancel);
        invalidate(&mut self.play_cancel);
        d.query = query;
        d.sort = sort;
        d.desc = desc;
        d.order = json!({"query":d.query,"sort":sort,"direction":if desc{"desc"}else{"asc"}});
        self.ncm.reset();
        self.commands.clear();
        d.selection = Default::default();
        d.selected = None;
        d.pages.clear();
        d.parts.clear();
        d.pending.clear();
        d.failed.clear();
        d.list.reset(1);
        d.total = 0;
        d.loaded = 0;
        d.more = false;
        self.error.clear();
        self.menu = Menu::None;
        if d.parts.enabled {self.fetch_parts(0,cx)}else{self.fetch(0, false, cx)};
        cx.notify();
    }
    fn play_all(&mut self, cx: &mut Context<Self>) {
        self.play_collection(false, cx);
    }
    fn play_collection(&mut self, shuffle: bool, cx: &mut Context<Self>) {
        let random = shuffle || self.rt.as_ref().is_some_and(|r| r.app().playback().play_mode() == twilight_core::PlaybackOrderMode::Shuffle);
        let Some(d) = &self.detail else { return };
        if !random || !d.more {
            let first = if random && d.total > 1 { (uuid::Uuid::new_v4().as_u128() % d.total as u128) as usize } else { 0 };
            self.play(first, shuffle, false, cx);
            return;
        }
        let Some(lease) = d.scope.clone() else { return };
        let mut order = d.order.clone();
        order["complete"] = true.into();
        invalidate(&mut self.play_cancel);
        let f = self.play_cancel.clone();
        let cancel = f.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            lease.rt.provider_browse_window(&lease.scope, 0, 200, &order, &cancel).await
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) { return; }
                match result {
                    Ok(Ok(w)) => {
                        let Some(d) = s.detail.as_mut().filter(|d|
                            d.scope.as_ref().is_some_and(|l| l.scope.id == w.scope.id)) else { return; };
                        d.receive(w);
                        s.play_collection(shuffle, cx);
                    }
                    Ok(Err(e)) => s.detail_failed(e.to_string(), cx),
                    Err(e) => s.error = e.to_string(),
                }
                cx.notify();
            });
        }).detach();
    }
    fn play(&mut self, i: usize, shuffle: bool, movie: bool, cx: &mut Context<Self>) {
        let Some(d) = self.detail.as_mut() else {
            return;
        };
        let Some(lease) = &d.scope else { return };
        if i >= d.total {
            return;
        }
        let id = d
            .row(i)
            .and_then(|v| v["id"].as_str())
            .unwrap_or("")
            .to_owned();
        if movie && id.is_empty() {
            return;
        }
        let keep_lease=lease.clone();
        let r = lease.rt.clone();
        let scope = lease.scope.clone();
        let order = d.order.clone();
        d.selected = Some(i);
        self.menu = Menu::None;
        self.error.clear();
        if movie
            && r.app()
                .playback()
                .snapshot()
                .window
                .as_ref()
                .and_then(|w| w.current.as_ref())
                .is_some_and(|e| e.track_id == id && e.position == i)
        {
            let signal = self.signal.clone();
            let job = gpui_tokio::Tokio::spawn(cx, async move {
                tokio::task::spawn_blocking(move || {
                    if !r
                        .app()
                        .playback()
                        .snapshot()
                        .window
                        .as_ref()
                        .and_then(|w| w.current.as_ref())
                        .is_some_and(|e| e.track_id == id)
                    {
                        return;
                    }
                    if r.app().playback().snapshot().clock.state
                        != twilight_core::PlaybackTransportState::Playing
                        && let Err(e) = r.app().playback().play()
                    {
                        signal(Signal::Error(e.to_string()));
                        return;
                    }
                    signal(Signal::Movie(id));
                })
                .await
            });
            job.detach();
            cx.notify();
            return;
        }
        invalidate(&mut self.play_cancel);
        let f = self.play_cancel.clone();
        let cancel = f.clone();
        let chosen = if order["sort"] == "random" {
            String::new()
        } else {
            id.clone()
        };
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            let result=r.play_browse_recording(scope, i, chosen, order, shuffle, cancel).await;
            drop(keep_lease);
            result
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                match result {
                    Ok(Ok(_)) => {
                        if movie {
                            (s.signal)(Signal::Movie(id));
                        }
                    }
                    Ok(Err(e)) => {
                        s.error = e.to_string();
                        (s.signal)(Signal::Error(s.error.clone()))
                    }
                    Err(e) => s.error = e.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
