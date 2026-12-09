//! Native Rhine uses the installed experience's authorization and the shared library.
use super::TwilightRuntime;
use crate::{CoreError, CoreResult};
use std::path::PathBuf;
use twilight_db::rhine_library::{Page, Reader, Root, Scan};
use twilight_plugins::{PluginError, TwilightPluginDescriptor, TwilightPluginPermission};
#[path = "rhine_documents.rs"] mod documents;
pub(super) use documents::Documents;

pub const PLUGIN_ID: &str = "com.twilightecho.experience.rhine-lab";
pub const EXPERIENCE_ID: &str = "rhine-lab";

impl TwilightRuntime {
    pub async fn authorize_experience(&self, plugin_id: &str, permission: TwilightPluginPermission) -> CoreResult<TwilightPluginDescriptor> {
        if plugin_id == PLUGIN_ID { return self.authorize_rhine(permission).await; }
        let descriptor = self.plugin_manager.list_descriptors().await.into_iter()
            .find(|d| d.enabled && d.manifest.id == plugin_id)
            .ok_or_else(|| CoreError::invalid_arg("扩展已停用或移除"))?;
        if !descriptor.manifest.permissions.contains(&permission) {
            return Err(CoreError::invalid_arg(format!("体验缺少 {} 权限", permission.as_str())));
        }
        if !self.plugin_manager.list_experiences().await.iter().any(|(id, _)| id == plugin_id) {
            return Err(CoreError::invalid_arg("插件未声明体验入口"));
        }
        Ok(descriptor)
    }
    pub async fn authorize_rhine(
        &self,
        permission: TwilightPluginPermission,
    ) -> CoreResult<TwilightPluginDescriptor> {
        let desc = self.plugin_manager.list_descriptors().await.into_iter()
            .find(|d| d.manifest.id == PLUGIN_ID)
            .ok_or_else(|| CoreError::Plugin(PluginError::NotFound("莱茵生命插件尚未安装".into())))?;
        if !desc.enabled {
            return Err(CoreError::Plugin(PluginError::InvalidInput("莱茵生命插件当前已停用".into())));
        }
        if !desc.manifest.permissions.contains(&permission) {
            return Err(CoreError::Plugin(PluginError::InvalidInput(format!("莱茵生命缺少 {} 权限", permission.as_str()))));
        }
        let experience = self.plugin_manager.list_experiences().await.into_iter()
            .find(|(id,e)| id == PLUGIN_ID && e.id == EXPERIENCE_ID && e.entry.is_some());
        if experience.is_none() {
            return Err(CoreError::Plugin(PluginError::InvalidInput("插件未声明莱茵生命完整界面".into())));
        }
        Ok(desc)
    }

    /// Assets remain in the installed plugin package with its own NOTICE and licenses.
    pub async fn rhine_package_root(&self) -> CoreResult<PathBuf> {
        let desc = self.authorize_rhine(TwilightPluginPermission::UiInject).await?;
        let root = desc.paths.version_root.canonicalize()?;
        for relative in ["dist/index.html", "dist/assets/music-case-v043.glb"] {
            let asset = root.join(relative).canonicalize()?;
            if !asset.starts_with(&root) || !asset.is_file() {
                return Err(CoreError::invalid_arg("莱茵生命资源无效，请重新安装插件"));
            }
        }
        Ok(root)
    }

    pub async fn rhine_library_page(
        &self,
        offset: usize,
        limit: usize,
        revision: Option<i64>,
    ) -> CoreResult<Page> {
        self.experience_library_page(PLUGIN_ID, offset, limit, revision).await
    }

    pub async fn experience_library_page(&self, plugin_id:&str, offset:usize, limit:usize, revision:Option<i64>) -> CoreResult<Page> {
        self.experience_library_page_authorized(plugin_id, offset, limit, revision, TwilightPluginPermission::LibraryRead).await
    }

    async fn experience_library_page_authorized(&self, plugin_id:&str, offset:usize, limit:usize, revision:Option<i64>, permission:TwilightPluginPermission) -> CoreResult<Page> {
        self.authorize_experience(plugin_id, permission).await?;
        let reader = Reader::with_index(self.app.db().clone(), self.collection_index.clone());
        let mut page = tokio::task::spawn_blocking(move || reader.page(offset, limit, revision))
            .await.map_err(CoreError::invalid_arg)??;
        // Revocation while the database read was queued cannot publish new plugin data.
        self.authorize_experience(plugin_id, permission).await?;
        let settings = self.app.settings().snapshot();
        page.roots = settings.library_folders.into_iter().map(|path| Root {
            path, status: "online".into(), error: None,
        }).collect();
        let scan = self.app.scan_service().snapshot();
        page.scan = Scan { running: scan.state.is_active(), error: scan.error, ..Default::default() };
        Ok(page)
    }

    pub async fn rhine_catalog(&self) -> CoreResult<Page> {
        let mut page=self.rhine_raw_catalog().await?;
        let document=self.rhine_document(None,None,false).await?;
        apply_metadata(&mut page,&document)?;
        Ok(page)
    }
    pub(in crate::hub) async fn rhine_raw_catalog(&self) -> CoreResult<Page> {
        self.experience_raw_catalog(PLUGIN_ID, TwilightPluginPermission::LibraryRead).await
    }

    pub(in crate::hub) async fn experience_raw_catalog(&self, plugin_id:&str, permission:TwilightPluginPermission) -> CoreResult<Page> {
        // Whole-library publication retries only a concurrent library revision change.
        for attempt in 0..3 {
            let mut first=self.experience_library_page_authorized(plugin_id,0,100,None,permission).await?;
            let mut stale=false;
            while first.albums.len()<first.total {
                match self.experience_library_page_authorized(plugin_id,first.albums.len(),100,Some(first.revision),permission).await {
                    Ok(next) if !next.albums.is_empty()=>first.albums.extend(next.albums),
                    Ok(_)=>return Err(CoreError::Conflict("专辑分页中断，请刷新音乐库".into())),
                    Err(CoreError::Db(twilight_db::DbError::StaleRevision{..})) if attempt<2=>{stale=true;break},
                    Err(e)=>return Err(e)
                }
            }
            if stale {continue}
            return Ok(first)
        }
        Err(CoreError::Conflict("音乐库持续变化，请在扫描完成后重试".into()))
    }

    pub async fn rhine_play_album(&self,album_id:&str,track_id:&str)->CoreResult<()> {
        self.authorize_rhine(TwilightPluginPermission::PlayerControl).await?;
        let mut offset=0;let mut revision=None;
        loop {
            let page=self.rhine_library_page(offset,100,revision).await?;
            revision=Some(page.revision);offset+=page.albums.len();
            if let Some(album)=page.albums.into_iter().find(|a|a.id==album_id) {
                let index=album.tracks.iter().position(|t|t.id==track_id)
                    .ok_or_else(||CoreError::Conflict("曲目已不在当前专辑中".into()))?;
                self.authorize_rhine(TwilightPluginPermission::PlayerControl).await?;
                let app=self.app.clone();
                tokio::task::spawn_blocking(move||{
                    let items=album.tracks.into_iter().map(|t|twilight_db::queue::QueueInsertItem{track_id:t.id,snapshot_json:None}).collect::<Vec<_>>();
                    app.playback().load_tracks(&items,index,app.playback().snapshot().play_mode,"rhine-lab",true)
                }).await.map_err(CoreError::invalid_arg)??;
                return Ok(())
            }
            if offset>=page.total{return Err(CoreError::Conflict("专辑已不在当前音乐库中".into()))}
        }
    }
}

/// Same protected fields and genre selection as the installed music-api adapter.
fn apply_metadata(page:&mut Page,document:&serde_json::Value)->CoreResult<()> {
    let value=&document["value"];let rules=&value["rules"];
    if let Some(nodes)=rules["genres"].as_array() {
        page.genres=nodes.iter().cloned().map(serde_json::from_value).collect::<Result<_,_>>()?;
    }
    for album in &mut page.albums {
        let genre=rules["albumOverrides"][&album.id].as_str().map(str::to_owned)
            .or_else(||page.genres.iter().find(|g|g.name==album.genre_id||g.aliases.contains(&album.genre_id)).map(|g|g.id.clone()))
            .unwrap_or_else(||album.genre_id.clone());
        if let Some(metadata)=value["albums"][&album.id].as_object() {
            let mut wire=serde_json::to_value(&*album)?;
            for (key,v) in metadata {if !matches!(key.as_str(),"id"|"tracks"|"coverUrl"|"genreId"){wire[key]=v.clone()}}
            let mut merged:twilight_db::rhine_library::Album=serde_json::from_value(wire)?;
            merged.collection_id=album.collection_id.clone();*album=merged;
        }
        album.genre_id=genre;
        if !page.genres.iter().any(|g|g.id==album.genre_id) {
            page.genres.push(twilight_db::rhine_library::Genre{id:album.genre_id.clone(),name:album.genre_id.clone(),..Default::default()});
        }
    }
    page.online_enabled=value["config"]["onlineEnabled"]==true;
    Ok(())
}
