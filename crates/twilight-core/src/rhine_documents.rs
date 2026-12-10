//! The installed experience's original JSON is retained; publication transfers writes to SQLite.
use super::*;
use serde_json::{Value,json};
use std::{fs::{self,File,OpenOptions},io::{Read,Write},path::Path};
use twilight_db::{TwilightDb,rhine_metadata as docs};

#[derive(Default)]
pub(crate) struct Documents { errors:std::collections::HashMap<String,String> }
fn validate(document:&Value)->CoreResult<()> {
    docs::validate(document).map_err(Into::into)
}
fn read_file(dir:&Path)->CoreResult<Value> {
    let file=match File::open(dir.join("music-metadata.json")) {
        Ok(f)=>f,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(json!({"revision":0,"value":{}})),
        Err(e)=>return Err(e.into())
    };
    let mut bytes=Vec::new();file.take(16*1024*1024+1024).read_to_end(&mut bytes)?;
    let document:Value=serde_json::from_slice(&bytes)?;validate(&document)?;Ok(document)
}
fn backup(dir:&Path,document:&Value,prefix:&str)->CoreResult<()> {
    fs::create_dir_all(dir)?;
    let path=dir.join(format!("music-metadata.{prefix}-{}.json",document["revision"].as_u64().unwrap()));
    match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut f)=>f.write_all(&serde_json::to_vec(document)?)?,
        Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>{},
        Err(e)=>return Err(e.into())
    }
    Ok(())
}
fn open(db:&TwilightDb,plugin_id:&str,dir:&Path,ready:bool,state:&mut Documents)->CoreResult<(Value,bool)> {
    // A database failure after publication must not reactivate stale file authority.
    if let Some(document)=docs::read(db,plugin_id)? {state.errors.remove(plugin_id);return Ok((document,true))}
    let source=read_file(dir)?;
    if !ready {return Ok((source,false))}
    let publish=(|| {
        if source["revision"]!=0 || source["value"].as_object().is_some_and(|m|!m.is_empty()) {
            backup(dir,&source,"before-main-library")?;
        }
        if read_file(dir)?!=source {return Err(CoreError::Conflict("旧资料在迁移期间变化，请重新读取".into()))}
        Ok(docs::open(db,plugin_id,source.clone())?)
    })();
    match publish {
        Ok(v)=>{state.errors.remove(plugin_id);Ok((v,true))},
        Err(e)=>{
            state.errors.insert(plugin_id.to_owned(),e.to_string());
            if docs::read(db,plugin_id)?.is_some(){return Err(e)}
            Ok((source,false))
        }
    }
}
fn update_file(dir:&Path,current:&Value,update:&Value)->CoreResult<Value> {
    backup(dir,current,"backup")?;
    let next=json!({"revision":current["revision"].as_u64().unwrap()+1,"value":update["value"]});
    validate(&next)?;
    let tmp=dir.join(format!("music-metadata.{}.tmp",uuid::Uuid::new_v4()));
    let result=(||{fs::write(&tmp,serde_json::to_vec(&next)?)?;fs::rename(&tmp,dir.join("music-metadata.json"))?;Ok(next)})();
    if result.is_err(){let _=fs::remove_file(tmp);}result
}

impl TwilightRuntime {
    pub async fn rhine_music_operation(&self,operation:&str,args:Value)->CoreResult<Value> {
        self.experience_music_operation(PLUGIN_ID,operation,args).await
    }
    pub async fn experience_music_operation(&self,plugin_id:&str,operation:&str,args:Value)->CoreResult<Value> {
        self.authorize_experience(plugin_id,TwilightPluginPermission::LibraryWrite).await?;
        if !matches!(operation,"status"|"cancel") && self.app.scan_service().snapshot().state.is_active(){
            return Err(CoreError::Conflict("曲库正在扫描，请完成后重试资料操作".into()));
        }
        self.experience_document(plugin_id,None,None,false).await?;
        self.metadata_owner().await?.act("rhine",json!({"pluginId":plugin_id,"operation":operation,"args":args})).await.map_err(Into::into)
    }

    /// QQ's first-party cache adapter has no general filesystem capability.
    pub(in crate::hub) async fn rhine_cache_file(&self,q:Value)->CoreResult<Value> {
        let path=PathBuf::from(q["args"][0].as_str().ok_or_else(||CoreError::invalid_arg("Invalid cache path"))?);
        let owner=self.list_plugins().await.into_iter().find(|p| p.enabled && (path==p.paths.data_dir || path.parent()==Some(p.paths.data_dir.as_path())))
            .ok_or_else(||CoreError::invalid_arg("Cache path outside experience directory"))?;
        let desc=self.authorize_experience(&owner.manifest.id,TwilightPluginPermission::LibraryWrite).await?;
        let root=desc.paths.data_dir;
        tokio::task::spawn_blocking(move||{
            let operation=q["operation"].as_str().ok_or_else(||CoreError::invalid_arg("Invalid cache operation"))?;
            let args=&q["args"];
            let target=|v:&Value,dir:bool|->CoreResult<PathBuf>{
                let input=PathBuf::from(v.as_str().ok_or_else(||CoreError::invalid_arg("Invalid cache path"))?);
                if dir&&input==root{return Ok(input)}
                if input.parent()!=Some(root.as_path()){return Err(CoreError::invalid_arg("Cache path outside experience directory"))}
                let name=input.file_name().and_then(|s|s.to_str()).unwrap_or("");
                if name!="qq-credits-cache.json" && !name.strip_prefix("qq-credits-cache.json.").and_then(|s|s.strip_suffix(".tmp")).is_some_and(|s|uuid::Uuid::parse_str(s).is_ok()) {return Err(CoreError::invalid_arg("Unsupported experience cache file"))}
                Ok(input)
            };
            match operation {
                "readFile"=>match fs::read_to_string(target(&args[0],false)?) {
                    Ok(s)=>Ok(json!(s)),Err(e)if e.kind()==std::io::ErrorKind::NotFound=>Ok(json!({"missing":true})),Err(e)=>Err(e.into())
                },
                "mkdir"=>{fs::create_dir_all(target(&args[0],true)?)?;Ok(Value::Null)},
                "writeFile"=>{let text=args[1].as_str().filter(|s|s.len()<=32*1024*1024).ok_or_else(||CoreError::invalid_arg("Invalid credit cache"))?;fs::write(target(&args[0],false)?,text)?;Ok(Value::Null)},
                "rename"=>{fs::rename(target(&args[0],false)?,target(&args[1],false)?)?;Ok(Value::Null)},
                "rm"=>{match fs::remove_file(target(&args[0],false)?){Ok(())=>{},Err(e)if e.kind()==std::io::ErrorKind::NotFound=>{},Err(e)=>return Err(e.into())}Ok(Value::Null)},
                _=>Err(CoreError::invalid_arg("Unsupported credit cache operation"))
            }
        }).await.map_err(CoreError::invalid_arg)?
    }

    pub async fn rhine_document(&self,update:Option<Value>,restore_revision:Option<i64>,automatic:bool)->CoreResult<Value> {
        self.experience_document(PLUGIN_ID,update,restore_revision,automatic).await
    }
    pub async fn experience_document(&self,plugin_id:&str,update:Option<Value>,restore_revision:Option<i64>,automatic:bool)->CoreResult<Value> {
        if let Some(v)=&update {validate(v)?}
        if restore_revision.is_some_and(|r|r<0) || (restore_revision.is_some()&&update.is_none()) {
            return Err(CoreError::invalid_arg("Invalid history revision"));
        }
        let desc=self.authorize_experience(plugin_id,TwilightPluginPermission::LibraryWrite).await?;
        let db=self.app.db().clone();let lane=self.rhine_documents.clone();
        let owner=plugin_id.to_owned();
        let ready=!self.app.scan_service().snapshot().state.is_active() && matches!(self.app.catalog_index_status(),crate::catalog_index::CatalogIndexStatus::Ready);
        let result=tokio::task::spawn_blocking(move || {
            let mut state=lane.lock();let dir=desc.paths.data_dir;
            let (current,published)=open(&db,&owner,&dir,ready,&mut state)?;
            let Some(update)=update else{return Ok(current)};
            if current["revision"]!=update["revision"] {
                return Err(CoreError::Conflict("资料或曲库已发生变化，请重新读取并预览后再保存".into()));
            }
            if published {
                backup(&dir,&current,"backup")?;
                Ok(match restore_revision {
                    Some(r)=>docs::restore(&db,&owner,r,current["revision"].as_i64().unwrap())?,
                    None=>docs::edit(&db,&owner,update,automatic)?
                })
            } else if restore_revision.is_some() {
                Err(CoreError::Conflict("主库资料尚未迁移完成".into()))
            } else {update_file(&dir,&current,&update)}
        }).await.map_err(CoreError::invalid_arg)?;
        self.authorize_experience(plugin_id,TwilightPluginPermission::LibraryWrite).await?;
        result
    }

    pub async fn rhine_document_inspect(&self,operation:&str,args:Value)->CoreResult<Value> {
        self.experience_document_inspect(PLUGIN_ID,operation,args).await
    }
    pub async fn experience_document_inspect(&self,plugin_id:&str,operation:&str,args:Value)->CoreResult<Value> {
        self.experience_document(plugin_id,None,None,false).await?;
        let owner=plugin_id.to_owned();
        let db=self.app.db().clone();let lane=self.rhine_documents.clone();let operation=operation.to_owned();
        let result=tokio::task::spawn_blocking(move || {
            let state=lane.lock();
            if operation=="migrationStatus" {
                return Ok(json!({"migration":docs::inspect(&db,&owner,"status",json!({}))?,"error":state.errors.get(&owner)}));
            }
            if docs::read(&db,&owner)?.is_none() {return Err(CoreError::Conflict("主库资料尚未迁移完成".into()))}
            Ok(docs::inspect(&db,&owner,&operation,args)?)
        }).await.map_err(CoreError::invalid_arg)?;
        self.authorize_experience(plugin_id,TwilightPluginPermission::LibraryWrite).await?;
        result
    }
}
