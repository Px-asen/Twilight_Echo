//! Provider-backed recommendation home and playlist discovery, sharing the native track detail.
mod hero_art;
mod rankings;
mod view;
#[cfg(feature="visual-tests")] pub(crate) use view::flow_section::Capture as FlowCapture;
#[cfg(feature="visual-tests")] pub(crate) use view::legacy_stations::Capture as StationCapture;
use crate::provider_library;
use gpui::{Context, Entity, ScrollHandle, prelude::*};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use twilight_core::{DiscoveryContext, DiscoveryKind, DiscoveryListing, HomeFeed, TwilightRuntime};
#[derive(Clone, Debug)]
pub enum Signal {
    Chrome,
    Login(String),
    Discovery,
    Error(String),
    Movie(String),
    TrackInfo(Value),
    LocalLibraryLink(provider_library::Signal),
}
type Flag = Arc<AtomicBool>;
fn flag() -> Flag {
    Arc::new(AtomicBool::new(false))
}
fn renew(old: &mut Flag) -> Flag {
    old.store(true, Ordering::Release);
    *old = flag();
    old.clone()
}
pub struct Pages {
    rt: Option<Arc<TwilightRuntime>>,
    signal: Arc<dyn Fn(Signal) + Send + Sync>,
    kind: Option<DiscoveryKind>,
    scope: Option<Arc<DiscoveryContext>>,
    home: HomeFeed,
    catalogue: Value,
    list: DiscoveryListing,
    detail: Option<Entity<provider_library::Library>>,
    retained_detail: Option<(String, Entity<provider_library::Library>)>,
    detail_key: Option<String>,
    shell: Option<gpui::WeakEntity<twilight_shell::AppShellView>>,
    tag: String,
    newest: bool,
    hq: bool,
    atlas: bool,
    sources: view::SourceSwitcher,
    loading: bool,
    more: bool,
    error: String,
    catalogue_error: String,
    opening: bool,
    station_pending: Option<String>,
    artist_lookup: Flag,
    nav: Flag,
    pages: Flag,
    play: Flag,
    scroll: ScrollHandle,
    body_width: f32,
    collage: usize,
    collage_hovered:bool,
    collage_job:Option<gpui::Task<()>>,
    current: Option<(String, usize)>,
    ranks: rankings::Rankings,
    hero: hero_art::Hero,
}
impl Drop for Pages {
    fn drop(&mut self) {
        for f in [&self.nav, &self.pages, &self.play, &self.artist_lookup] {
            f.store(true, Ordering::Release)
        }
    }
}
impl Pages {
    pub fn new(
        rt: Option<Arc<TwilightRuntime>>,
        signal: Arc<dyn Fn(Signal) + Send + Sync>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            rt,
            signal,
            kind: None,
            scope: None,
            home: Default::default(),
            catalogue: Value::Null,
            list: Default::default(),
            detail: None,
            retained_detail: None,
            detail_key: None,
            shell: None,
            tag: "全部".into(),
            newest: false,
            hq: false,
            atlas: false,
            sources: view::SourceSwitcher::new(cx),
            loading: false,
            more: false,
            error: String::new(),
            catalogue_error: String::new(),
            opening: false,
            station_pending:None,
            artist_lookup:flag(),
            nav: flag(),
            pages: flag(),
            play: flag(),
            scroll: ScrollHandle::new(),
            body_width: 0.,
            collage: 0,
            collage_hovered:false,
            collage_job:None,
            current: None,
            ranks: Default::default(),
            hero: Default::default(),
        }
    }
    pub(crate) fn attach_shell(&mut self, shell: gpui::WeakEntity<twilight_shell::AppShellView>) {
        self.shell = Some(shell);
    }
    pub fn enter(&mut self, route: &str, cx: &mut Context<Self>) {
        let kind = match route {
            "discover" => DiscoveryKind::Discover,
            "streaming-home" => DiscoveryKind::Home,
            _ => return,
        };
        if self.kind != Some(kind) {
            self.kind = Some(kind);
            self.load(None, false, cx)
        }
    }
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.load(None, true, cx);
    }
    pub(crate) fn start_fm(&mut self, cx: &mut Context<Self>) {
        if let Some(idx) = self
            .home
            .sections
            .iter()
            .position(|s| matches!(s.definition.id.as_str(), "fm" | "radar"))
        {
            self.play(idx, 0, true, cx);
            return;
        }
        let (Some(rt), Some(scope)) = (self.rt.clone(), self.scope.clone()) else {
            self.load(None, true, cx);
            return;
        };
        if !scope.logged_in {
            self.login();
            return;
        }
        let f = renew(&mut self.play);
        let c = f.clone();
        self.opening = true;
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            rt.start_discovery_station(scope, false, None, c).await
        });
        cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                s.opening = false;
                match res {
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => (s.signal)(Signal::Error(e.to_string())),
                    Err(e) => (s.signal)(Signal::Error(e.to_string())),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        if self.kind.take().is_none() {
            return;
        }
        self.reset(cx);
        cx.notify()
    }
    pub fn has_detail(&self) -> bool {
        self.detail.is_some() || self.ranks.open()
    }
    pub fn back(&mut self, cx: &mut Context<Self>) -> bool {
        if self.ranks.open() {
            self.ranks.close();
            (self.signal)(Signal::Chrome);
            cx.notify();
            return true;
        }
        if self.detail.as_ref().is_some_and(|d|d.update(cx,|s,cx|s.close_discovery_edit(cx))){return true;}
        if let Some(d) = self.detail.take() {
            self.detail_key=None;
            if let Some(fresh)=d.update(cx,|s,_|s.take_verified_discovery_scope()){self.scope=Some(fresh);}
            d.update(cx, |s, _| s.leave());
            (self.signal)(Signal::Chrome);
            cx.notify();
            true
        } else if self.sources.open || self.atlas {
            self.sources.open = false;
            self.atlas = false;
            cx.notify();
            true
        } else {
            false
        }
    }
    pub fn observed(&self) -> Value {
        json!({"kind":self.kind.map(|k|if k==DiscoveryKind::Home{"home"}else{"discover"}),"provider":self.scope.as_ref().and_then(|s|s.active.as_ref()).map(|p|&p.id),"busy":self.loading||self.opening||self.more,"tag":self.tag,"hq":self.hq,"newest":self.newest,"items":self.list.items.len(),"offset":self.list.offset,"total":self.list.total,"hasMore":self.list.has_more,"sections":self.home.sections.len(),"hero":self.home.sections.first().map(|s|&s.definition.title),"detail":self.has_detail(),"error":self.error})
    }
    #[cfg(feature="visual-tests")]
    pub(crate) fn observed_scroll(&self)->f32 { -self.scroll.offset().y.as_f32() }
    #[cfg(feature="visual-tests")]
    pub(crate) fn observed_detail(&self,cx:&gpui::App)->Value {
        self.detail.as_ref().map(|d|d.read(cx).observed()).unwrap_or(Value::Null)
    }
    pub fn playback(&mut self, id: Option<(&str, usize)>, cx: &mut Context<Self>) {
        if self.current.as_ref().map(|(s, i)| (s.as_str(), *i)) == id {
            return;
        }
        self.current = id.map(|(s, i)| (s.to_owned(), i));
        if let Some(d) = &self.detail {
            d.update(cx, |s, cx| s.playback(id, cx));
        }
        if self.kind.is_some() {
            cx.notify()
        }
    }
    pub fn artwork_changed(&mut self, cx: &mut Context<Self>) {
        if self.kind.is_some() {
            if let Some(d) = &self.detail {
                d.update(cx, |_, cx| cx.notify());
            }
            cx.notify()
        }
    }
    fn reset(&mut self, cx: &mut Context<Self>) {
        renew(&mut self.artist_lookup);
        renew(&mut self.nav);
        renew(&mut self.pages);
        renew(&mut self.play);
        if let Some(d) = self.detail.take() {
            self.detail_key=None;
            d.update(cx, |s, _| s.leave());
        }
        self.ranks = Default::default();
        self.hero = Default::default();
        self.scope = None;
        self.home = Default::default();
        self.catalogue = Value::Null;
        self.list = Default::default();
        self.newest = false;
        self.hq = false;
        self.tag = "全部".into();
        self.atlas = false;
        self.sources.open = false;
        self.loading = false;
        self.more = false;
        self.error.clear();
        self.catalogue_error.clear();
        self.opening = false;self.station_pending=None;
        self.collage = 0;self.collage_hovered=false;self.collage_job=None;
        self.scroll = ScrollHandle::new()
    }
    fn select(&mut self, id: String, cx: &mut Context<Self>) {
        self.sources.open = false;
        if self.scope.as_ref().and_then(|s| s.active.as_ref()).is_some_and(|p| p.id == id) {
            cx.notify();
            return;
        }
        if let Some(r) = &self.rt
            && let Err(e) = r
                .app()
                .update_settings(|s| s.streaming_active_provider = id.clone())
        {
            self.error = e.to_string();
            cx.notify();
            return;
        }
        self.load(Some(id), false, cx)
    }
    fn load(&mut self, preferred: Option<String>, force: bool, cx: &mut Context<Self>) {
        let (Some(rt), Some(k)) = (self.rt.clone(), self.kind) else {
            return;
        };
        self.reset(cx);
        self.loading = true;
        let f = self.nav.clone();
        let c = f.clone();
        let job =
            gpui_tokio::Tokio::spawn(
                cx,
                async move { rt.discovery_context(k, preferred, c).await },
            );
        cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                match res {
                    Ok(Ok(scope)) => {
                        s.error = scope.warning.clone().unwrap_or_default();
                        let has = scope.active.is_some();
                        s.scope = Some(Arc::new(scope));
                        if has && s.error.is_empty() {
                            if k == DiscoveryKind::Home {
                                s.load_home(force, cx)
                            } else {
                                s.load_catalogue(cx);
                                s.load_discovery_landing(force, cx)
                            }
                        } else {
                            s.loading = false
                        }
                    }
                    Ok(Err(e)) => {
                        s.loading = false;
                        s.error = e.to_string()
                    }
                    Err(e) => {
                        s.loading = false;
                        s.error = e.to_string()
                    }
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    fn load_home(&mut self, force: bool, cx: &mut Context<Self>) {
        let (Some(rt), Some(scope)) = (self.rt.clone(), self.scope.clone()) else {
            return;
        };
        let f = renew(&mut self.pages);
        let c = f.clone();
        self.loading = true;
        let job =
            gpui_tokio::Tokio::spawn(cx, async move { rt.discovery_home(&scope, force, c).await });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                s.loading = false;
                match result {
                    Ok(Ok(feed)) => {
                        s.error.clear();
                        s.home = feed;
                        s.rotate(cx)
                    }
                    Ok(Err(e)) => s.error = e.to_string(),
                    Err(e) => s.error = e.to_string(),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    fn hover_collage(&mut self,hovered:bool,cx:&mut Context<Self>){
        if self.collage_hovered!=hovered{self.collage_hovered=hovered;self.rotate(cx);}
    }
    fn rotate(&mut self, cx: &mut Context<Self>) {
        self.collage_job=None;if self.collage_hovered{return;}
        if self
            .scope
            .as_ref()
            .and_then(|c| c.active.as_ref()?.ui.as_ref()?.streaming_home.as_ref())
            .is_some()
            || self.home.sections.first().is_none_or(|s| {
                s.tracks
                    .iter()
                    .filter_map(|t| t["cover"].as_str())
                    .collect::<std::collections::HashSet<_>>()
                    .len()
                    <= 3
            })
        {
            return;
        }
        if self
            .rt
            .as_ref()
            .is_some_and(|r| match r.app().settings().snapshot().motion_preference {
                twilight_core::MotionPreference::Reduced | twilight_core::MotionPreference::Off => {
                    true
                }
                twilight_core::MotionPreference::System => crate::app_controller::reduced_motion(),
                twilight_core::MotionPreference::Full => false,
            })
        {
            return;
        }
        let f = self.pages.clone();
        self.collage_job=Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(7))
                    .await;
                if f.load(Ordering::Acquire) {
                    break;
                }
                if this
                    .update(cx, |s, cx| {
                        if s.detail.is_none() {
                            if s.collage_hovered||s.rt.as_ref().is_some_and(|rt|match rt.app().settings().snapshot().motion_preference{
                                twilight_core::MotionPreference::Full=>false,twilight_core::MotionPreference::System=>crate::app_controller::reduced_motion(),_=>true,
                            }){return;}
                            s.collage = s.collage.wrapping_add(3);
                            cx.notify()
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }
    fn load_catalogue(&mut self, cx: &mut Context<Self>) {
        let (Some(rt), Some(scope)) = (self.rt.clone(), self.scope.clone()) else {
            return;
        };
        let f = self.nav.clone();
        let c = f.clone();
        let task =
            gpui_tokio::Tokio::spawn(cx, async move { rt.discovery_catalogue(&scope, &c).await });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                match res {
                    Ok(Ok(v)) => {
                        s.catalogue = v;
                        s.catalogue_error.clear()
                    }
                    Ok(Err(e)) => s.catalogue_error = e.to_string(),
                    Err(e) => s.catalogue_error = e.to_string(),
                }
                cx.notify()
            });
        })
        .detach()
    }
    fn load_discovery_landing(&mut self, force: bool, cx: &mut Context<Self>) {
        self.load_list_page(0, false, Some(force), cx);
    }

    fn list_page(&mut self, cursor: usize, append: bool, cx: &mut Context<Self>) {
        self.load_list_page(cursor, append, None, cx);
    }

    fn load_list_page(
        &mut self,
        cursor: usize,
        append: bool,
        landing: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        let (Some(rt), Some(scope)) = (self.rt.clone(), self.scope.clone()) else {
            return;
        };
        if append && (self.loading || self.more || !self.list.has_more) {
            return;
        }
        let (f, tag, hq, newest) = (
            renew(&mut self.pages),
            self.tag.clone(),
            self.hq,
            self.newest,
        );
        let c = f.clone();
        self.loading = !append;
        self.more = append;
        self.error.clear();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            if let Some(force) = landing {
                rt.discovery_landing(&scope, force, &c).await
            } else {
                rt.discovery_page(&scope, &tag, newest, hq, cursor, &c).await
            }
        });
        cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                s.loading = false;
                s.more = false;
                match res {
                    Ok(Ok(v)) => {
                        if append {
                            s.list.append(v)
                        } else {
                            s.list = v;
                            s.scroll.set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
                        }
                    }
                    r => {
                        s.error = match r {
                            Ok(Err(e)) => e.to_string(),
                            Err(e) => e.to_string(),
                            _ => unreachable!(),
                        };
                        if !append {
                            s.list = Default::default()
                        }
                    }
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    fn detail_child(&mut self,id:String,cx:&mut Context<Self>)->Entity<provider_library::Library>{
        if let Some((provider, child)) = &self.retained_detail && provider == &id {
            return child.clone();
        }
        let provider = id.clone();
        let cb=self.signal.clone();
        let rt = self.rt.clone();
        let child = cx.new(|_| {
            provider_library::Library::new(
                rt,
                Arc::new(move |event| {
                    cb(match event {
                        provider_library::Signal::Chrome => Signal::Chrome,
                        provider_library::Signal::Login => Signal::Login(id.clone()),
                        provider_library::Signal::Error(e) => Signal::Error(e),
                        provider_library::Signal::Movie(id) => Signal::Movie(id),
                        provider_library::Signal::TrackInfo(track) => Signal::TrackInfo(track),
                        link @ (provider_library::Signal::HistoryArtist { .. } | provider_library::Signal::HistoryAlbum { .. } | provider_library::Signal::ProviderCredit { .. } | provider_library::Signal::RecentEdit { .. }) =>
                            Signal::LocalLibraryLink(link),
                    })
                }),
            )
        });
        self.retained_detail = Some((provider, child.clone()));
        child
    }
    fn open_chart_artist(&mut self,artist:Value,cx:&mut Context<Self>){
        let (Some(scope),Some(rt),Some(kind))=(self.scope.clone(),self.rt.clone(),self.kind) else{return};
        let cancel=renew(&mut self.artist_lookup);let generation=cancel.clone();let lookup=scope.clone();
        let name=artist["name"].as_str().unwrap_or_default().trim().to_owned();if name.is_empty(){return}
        let job=gpui_tokio::Tokio::spawn(cx,async move{provider_library::Library::resolve_home_credit(&rt,lookup,kind,&artist,&cancel).await});
        cx.spawn(async move |this,cx|{let result=job.await;let _=this.update(cx,|s,cx|{if generation.load(Ordering::Acquire){return}match result{
         Ok(Ok((entity,ambiguous)))=>{let id=scope.active.as_ref().map(|p|p.id.clone()).unwrap_or_default();s.detail_key=Some(format!("{id}:artist:{}",entity["id"]));let child=s.detail_child(id,cx);
          child.update(cx,|v,cx|{if let Some(shell)=&s.shell{v.attach_shell(shell.clone());}v.playback(s.current.as_ref().map(|(id,i)|(id.as_str(),*i)),cx);v.present_home_artist(scope,kind,entity,ambiguous.then_some(name),cx);});s.detail=Some(child);
          cx.notify();}
         Ok(Err(e))=>(s.signal)(Signal::Error(e)),Err(e)=>(s.signal)(Signal::Error(e.to_string())),
        }});}).detach();
    }
    fn show_detail(&mut self, card: Value, rows: Option<Arc<[Value]>>, cx: &mut Context<Self>) {
        let Some(scope) = self.scope.clone() else {
            return;
        };
        renew(&mut self.artist_lookup);
        let id = scope
            .active
            .as_ref()
            .map(|p| p.id.clone())
            .unwrap_or_default();
        // Preserve the card identity across back transitions.
        self.detail_key=Some(format!("{}:{}:{}",id,
            if card["section"]==true {"section"} else {"playlist"},card["id"]));
        let child=self.detail_child(id,cx);
        child.update(cx, |s, cx| {
            if let Some(shell) = &self.shell {
                s.attach_shell(shell.clone());
            }
            s.playback(self.current.as_ref().map(|(id, i)| (id.as_str(), *i)), cx);
            s.present_discovery(scope,self.kind.expect("active discovery route"), card, rows, cx)
        });
        self.detail = Some(child);
        cx.notify()
    }
    fn section(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(s) = self.home.sections.get(index) {
            let cover = s.tracks.iter().find(|t| t["cover"].is_string());
            let card = json!({"id":s.definition.id,"name":s.definition.title,"trackCount":s.tracks.len(),"description":format!("共 {} 项",s.tracks.len()),"cover":cover.map(|t|&t["cover"]),"coverSource":cover.map(|t|&t["coverSource"]),"section":true});
            self.show_detail(card, Some(s.tracks.clone()), cx)
        }
    }
    fn login(&self) {
        if let Some(p) = self.scope.as_ref().and_then(|s| s.active.as_ref()) {
            (self.signal)(Signal::Login(p.id.clone()))
        }
    }
    fn play(&mut self, section: usize, index: usize, station: bool, cx: &mut Context<Self>) {
        let (Some(rt), Some(scope), Some(s)) = (
            self.rt.clone(),
            self.scope.clone(),
            self.home.sections.get(section),
        ) else {
            return;
        };
        if !scope.logged_in {
            self.login();
            return;
        }
        let radar = s.definition.id == "radar";
        let personalized = matches!(s.definition.id.as_str(), "fm" | "radar");
        if station && self.station_pending.is_some(){return;}
        self.station_pending=station.then(||s.definition.id.clone());
        let rows = s.tracks.clone();
        let explicit = if station {
            None
        } else {
            rows.get(index)
                .and_then(|v| v["id"].as_str())
                .map(str::to_owned)
        };
        let f = renew(&mut self.play);
        let c = f.clone();
        self.opening = true;
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            if personalized {
                return rt.start_discovery_station(scope, radar, explicit, c).await;
            }
            let id = rows
                .get(index)
                .and_then(|v| v["id"].as_str())
                .ok_or_else(|| twilight_core::CoreError::NotFound("本次暂无推荐歌曲".into()))?
                .to_string();
            let batch = rt.open_discovery_section(&scope, &rows, &c).await?;
            let res = rt
                .play_browse_recording(batch.scope.clone(), index, id, json!({}), false, c)
                .await;
            let _ = rt.close_provider_browse(&batch.scope).await;
            res
        });
        cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |s, cx| {
                if f.load(Ordering::Acquire) {
                    return;
                }
                s.opening = false;s.station_pending=None;
                match res {
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => (s.signal)(Signal::Error(e.to_string())),
                    Err(e) => (s.signal)(Signal::Error(e.to_string())),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
}
