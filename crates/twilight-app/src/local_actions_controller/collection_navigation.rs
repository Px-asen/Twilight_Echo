//! SongList keeps the query per classification and the offset per ordered result.
//! A loading collection has no usable viewport: restore its offset only after
//! the matching grid generation delivers the actual rows.
use super::*;
use std::collections::{HashMap, VecDeque};
#[derive(Clone,Debug,Eq,PartialEq,Hash)]
pub(in crate::app_controller) enum Place { Tracks, Albums, Artists, Folders, Album(String),Artist(String), Folder(String) }
impl Place {pub fn grid(&self)->bool{matches!(self,Self::Albums|Self::Artists|Self::Folders)}}
#[derive(Default)]
pub(super) struct Memory{
    queries:HashMap<Place,String>,
    offsets:VecDeque<(Place,String,gpui::Point<gpui::Pixels>)>,
    pending:Option<(Place,String)>,
    departed:Option<Place>,
}
impl TwilightDesktopApp{
    fn collection_place(&self,cx:&App)->Option<Place>{
        let m=&self.local_pages.read(cx).model;
        if m.route!=LocalPageRoute::SongList{return None}
        match self.shell.read(cx).model.active_page_id.as_str(){
            "allSongs" if m.detail_section==LibraryDetailSection::Tracks=>Some(Place::Tracks),
            "albums" if m.detail_section==LibraryDetailSection::AlbumDetail=>Some(Place::Album(m.selected_album.as_ref()?.id.clone())),
            "artists" if matches!(m.detail_section,LibraryDetailSection::ArtistDetail|LibraryDetailSection::ArtistIdentity)=>Some(Place::Artist(m.selected_artist.as_ref()?.id.clone())),
            "albums" if m.song_display_mode==SongListDisplayMode::AlbumGrid=>Some(Place::Albums),
            "artists" if m.song_display_mode==SongListDisplayMode::ArtistGrid=>Some(Place::Artists),
            "folders"=>Some(m.curation.active_folder.clone().map(Place::Folder).unwrap_or(Place::Folders)),
            _=>None,
        }
    }
    fn collection_order(&self,key:&Place,cx:&App)->String{
        let m=&self.local_pages.read(cx).model;
        let order=match key{
            Place::Albums|Place::Artists=>m.collection_grid.as_ref().map(|grid|serde_json::to_string(&grid.state).unwrap_or_default()).unwrap_or_default(),
            Place::Tracks=>serde_json::to_string(&m.catalog_view).unwrap_or_default(),
            Place::Album(_)=>serde_json::to_string(&m.album_view).unwrap_or_default(),
            Place::Folder(_)=>serde_json::to_string(&m.curation.folder_view).unwrap_or_default(),
            Place::Artist(_)=>format!("{:?}",self.artist_profile.read(cx).tab()),Place::Folders=>String::new(),
        };format!("{}\0{order}",m.search_query)
    }
    pub(in crate::app_controller) fn remember_collection_place(&mut self,cx:&App){
        let key=self.collection_place(cx);self.local_domain.nav_places.departed=key.clone();
        let Some(key)=key else{return};
        let loading_rows = self.local_domain.library_row_target.as_ref()
            .is_some_and(|target| *target == super::library_refresh::Owner::current(self, cx));
        let p=self.local_pages.read(cx);
        let q=p.model.search_query.clone();
        let order=self.collection_order(&key,cx);
        let scroll=if key.grid(){&p.grid_scroll}else{&p.table_scroll};
        let offset=scroll.0.borrow().base_handle.offset();
        let memory=&mut self.local_domain.nav_places;
        memory.queries.insert(key.clone(),q.clone());
        if loading_rows || memory.pending.as_ref()==Some(&(key.clone(),q)) || matches!(key,Place::Albums|Place::Artists)&&p.model.collection_grid.as_ref().is_none_or(|v|v.loading||v.search!=p.model.search_query) {return;}
        memory.offsets.retain(|(place,stamp,_)|place!=&key||stamp!=&order);
        memory.offsets.push_back((key,order,offset));
        if memory.offsets.len()>100{memory.offsets.pop_front();}
    }
    pub(in crate::app_controller) fn saved_collection_query(&self,key:&Place)->String{self.local_domain.nav_places.queries.get(key).cloned().unwrap_or_default()}
    pub(in crate::app_controller) fn prepare_collection_place(&mut self,key:Place,cx:&mut Context<Self>){
        let q=self.saved_collection_query(&key);
        let changed=self.local_domain.nav_places.departed.as_ref()!=Some(&key);
        self.local_domain.nav_places.pending=Some((key,q.clone()));
        self.local_pages.update(cx,|p,_|{p.model.search_query=q;if changed{p.selection.clear();}});
    }
    pub(in crate::app_controller) fn settle_collection_place(&mut self,cx:&mut Context<Self>){
        if self.local_domain.library_row_target.as_ref().is_some_and(|target| *target == super::library_refresh::Owner::current(self, cx)){return}
        let Some((key,query))=self.local_domain.nav_places.pending.take()else{return};
        if self.collection_place(cx)!=Some(key.clone()){return}
        let page=self.local_pages.read(cx);
        if page.model.search_query!=query{return}
        let stamp=self.collection_order(&key,cx);
        let pos=self.local_domain.nav_places.offsets.iter().rev().find(|(p,s,_)|p==&key&&s==&stamp).map(|x|x.2).unwrap_or_default();
        let scroll=if key.grid(){&page.grid_scroll}else{&page.table_scroll};scroll.0.borrow().base_handle.set_offset(pos);
    }
    pub(in crate::app_controller) fn open_history_folder(&mut self,path:Option<String>,record:bool,cx:&mut Context<Self>){
        let folder_view=match (&self.runtime,&path){
            (Some(rt),Some(p))=>match twilight_core::twilight_db::album_view::AlbumViewState::read_folder(rt.app().db(),p){Ok(s)=>s,Err(e)=>{self.report_error(e.to_string(),cx);return;}},
            _=>twilight_core::twilight_db::album_view::AlbumViewState::catalog_default(),
        };
        let previous=self.current_history_entry(cx);
        self.remember_collection_place(cx);
        if self.shell.read(cx).model.active_page_id!="folders"{self.navigate_page_root("folders",false,cx);}
        if record{
            if path.is_some(){self.history_back.push(previous);self.history_forward.clear();}
            else if matches!(self.history_back.last(),Some(HistoryEntry::Page(p)) if p=="folders"){self.history_back.pop();self.history_forward.push(previous);}
        }
        self.prepare_collection_place(path.clone().map(Place::Folder).unwrap_or(Place::Folders),cx);
        self.local_pages.update(cx,|p,cx|{
            p.model.route=LocalPageRoute::SongList;p.model.detail_section=LibraryDetailSection::Tracks;
            p.model.song_display_mode=if path.is_some(){SongListDisplayMode::Table}else{SongListDisplayMode::FolderGrid};
            p.model.curation.active_folder=path;p.model.curation.folder_view=folder_view;cx.notify();
        });
        self.refresh_library_view(cx);self.settle_collection_place(cx);self.sync_shell_chrome(cx);
    }
}
