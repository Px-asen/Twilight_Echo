//! A playlist picker is bound to the clicked occurrence, never to the moving playhead.
use crate::{CoreError, CoreResult, TwilightRuntime};
use serde_json::{Value, json};
use twilight_db::QueueEntryView;
use twilight_plugins::types::TwilightMediaProviderCapability as Capability;

#[derive(Clone, Debug)]
pub struct Target {
    pub queue_id: String,
    pub revision: i64,
    pub entry: QueueEntryView,
    pub snapshot: Value,
}
impl Target {
    pub fn capture(
        rt: &TwilightRuntime,
        queue: &str,
        revision: i64,
        entry: &str,
    ) -> CoreResult<Self> {
        let entry = rt
            .app()
            .playback()
            .queue_entry_fenced(queue, revision, entry)?;
        let snapshot = rt
            .app()
            .db()
            .read(|conn| twilight_db::queue_playlist::snapshot(conn, &entry))?;
        Ok(Self {
            queue_id: queue.into(),
            revision,
            entry,
            snapshot,
        })
    }
    pub fn label(&self) -> String {
        let title = self.snapshot["title"]
            .as_str()
            .unwrap_or(&self.entry.track_id);
        match self.snapshot["artist"].as_str().filter(|s| !s.is_empty()) {
            Some(artist) => format!("{title} · {artist}"),
            None => title.into(),
        }
    }
    pub fn append_local(
        &self,
        rt: &TwilightRuntime,
        id: Option<&str>,
        name: &str,
    ) -> CoreResult<(String, usize)> {
        Ok(twilight_db::queue_playlist::append(
            rt.app().db(),
            &self.queue_id,
            self.revision,
            &self.entry.entry_id,
            id,
            name,
        )?)
    }
    pub fn source(&self) -> Option<String> {
        let raw = self.snapshot["source"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                let id = &self.entry.track_id;
                if id.starts_with(['/', '\\'])
                    || (id.as_bytes().get(1) == Some(&b':')
                        && matches!(id.as_bytes().get(2), Some(b'/' | b'\\')))
                {
                    return None;
                }
                id.split_once(':').map(|s| s.0)
            })?;
        let id = raw.trim().to_lowercase();
        (id != "local" && !id.is_empty()).then_some(id)
    }
    pub fn remote_id(&self, provider: &str) -> CoreResult<Value> {
        self.remote_id_for(provider, crate::i18n::AppLocale::ZhCn)
    }
    pub fn remote_id_for(
        &self,
        provider: &str,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<Value> {
        Self::snapshot_id(&self.snapshot, &self.entry.track_id, provider, locale)
    }
    fn snapshot_id(snapshot:&Value, track_id:&str, provider:&str, locale:crate::i18n::AppLocale) -> CoreResult<Value> {
        if provider == "ncm" {
            if let Some(id) = snapshot["ncmSongId"]
                .as_u64()
                .or_else(|| snapshot["ncmSongId"].as_str()?.parse().ok())
                .or_else(|| track_id.strip_prefix("ncm:")?.parse().ok())
                .filter(|n| *n > 0 && *n <= 9_007_199_254_740_991)
            {
                return Ok(id.into());
            }
        } else if let Some(id) = track_id
            .strip_prefix(&format!("{provider}:"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Ok(id.into());
        }
        Err(CoreError::invalid_arg(crate::i18n::pick(
            locale,
            "该曲目缺少可写入云端歌单的歌曲 ID",
            "This track is missing a song ID writable to a cloud playlist",
        )))
    }
}

#[derive(Clone, Debug)]
pub struct Provider {
    pub id: String,
    pub plugin: String,
    pub name: String,
    pub writable: bool,
    pub can_create: bool,
    pub can_read_tracks: bool,
    pub playlists: Vec<Value>,
    pub error: Option<String>,
    generation: u64,
}
impl Provider {
    pub fn same_account(&self, other: &Self) -> bool {
        self.id == other.id && self.plugin == other.plugin && self.generation == other.generation
    }
    /// Whether this list still belongs to the account that is signed in now.
    pub async fn is_current(&self, rt: &TwilightRuntime) -> bool {
        rt.plugin_manager()
            .account_generation(&self.plugin, &self.id)
            .await
            == Some(self.generation)
    }
    async fn live(&self, rt: &TwilightRuntime) -> CoreResult<()> {
        if !self.is_current(rt).await {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    rt.app().resolved_locale(),
                    "音源或账号已变化，请重新打开歌单",
                    "Audio source or account changed; please reopen the playlist",
                )
                .into(),
            ));
        }
        Ok(())
    }
    pub async fn load(rt: &TwilightRuntime, target: &Target) -> CoreResult<Option<Self>> {
        let Some(source) = target.source() else {return Ok(None)};
        Self::for_source(rt,source).await
    }
    pub async fn for_source(rt:&TwilightRuntime,source:String)->CoreResult<Option<Self>> {
        let locale=rt.app().resolved_locale();
        let Some(reg) = rt
            .plugin_manager()
            .list_registered_providers()
            .await
            .into_iter()
            .find(|p| p.id == source)
        else {
            return Ok(None);
        };
        let has = |method: &str| reg.supported_methods.iter().any(|m| m == method);
        let writable = has("fetchUserLibrary") && has("addTracksToPlaylist");
        let can_create = writable && has("createPlaylist");
        let can_read_tracks = has("fetchPlaylistTracks");
        let has_account = reg.capabilities.contains(&Capability::Login) && has("checkLogin");
        let generation = rt
            .plugin_manager()
            .account_generation(&reg.plugin_id, &reg.id)
            .await
            .ok_or_else(|| {
                CoreError::Conflict(
                    crate::i18n::pick(locale, "音源已停用", "Audio source is disabled").into(),
                )
            })?;
        let mut p = Self {
            id: reg.id,
            plugin: reg.plugin_id,
            name: reg.name,
            writable,
            can_create,
            can_read_tracks,
            playlists: Vec::new(),
            error: None,
            generation,
        };
        if writable {
            let result: CoreResult<Vec<Value>> = async {
                let args = [json!(false)];
                let read = |method, args| {
                    rt.plugin_manager().invoke_account_provider(
                        &p.plugin,
                        &p.id,
                        p.generation,
                        method,
                        args,
                    )
                };
                // The account only decides the order, so its failure does not hide the list.
                let (v, profile) = tokio::join!(read("fetchUserLibrary", &args), async {
                    if !has_account {
                        return Some(Value::Null);
                    }
                    let auth = read("checkLogin", &[]).await.ok()?;
                    (auth["loggedIn"] == true).then(|| auth["profile"].clone())
                });
                let v = v?;
                p.live(rt).await?;
                let mut rows: Vec<Value> = v["playlists"]
                    .as_array()
                    .ok_or_else(|| {
                        CoreError::Conflict(
                            crate::i18n::pick(
                                locale,
                                "音源歌单响应不完整",
                                "Provider playlist response is incomplete",
                            )
                            .into(),
                        )
                    })?
                    .iter()
                    .filter(|v| v["owned"] == true)
                    .cloned()
                    .collect();
                if let Some(profile) = profile {
                    let _ = crate::hub::apply_saved_order(
                        rt.app(),
                        &p.id,
                        &profile,
                        &mut rows,
                    );
                }
                Ok(rows)
            }
            .await;
            match result {
                Ok(rows) => p.playlists = rows,
                Err(e) => p.error = Some(e.to_string()),
            }
        }
        Ok(Some(p))
    }
    pub async fn missing_tracks(&self, rt:&TwilightRuntime, playlist:&Value, tracks:&[Value])->CoreResult<Vec<Value>> {
        self.live(rt).await?;
        let list = rt.plugin_manager().invoke_account_provider(&self.plugin,&self.id,self.generation,
            "fetchPlaylistTracks",&[playlist.clone(),json!(true)]).await?;
        let rows = list.as_array().ok_or_else(||CoreError::Conflict("无法核对目标歌单".into()))?;
        missing(&self.id, rows, tracks, rt.app().resolved_locale())
    }
    pub async fn add_snapshots(&self,rt:&TwilightRuntime,playlist:&Value,tracks:&[Value])->CoreResult<()> {
        self.live(rt).await?;
        if !self.writable || !self.playlists.iter().any(|p|p["owned"]==true && &p["id"]==playlist){
            return Err(CoreError::invalid_arg("目标歌单不可写"))
        }
        let mut ids=Vec::with_capacity(tracks.len());
        for t in tracks {
            let id=t["id"].as_str().unwrap_or_default();
            if t["source"]!=self.id && !id.starts_with(&format!("{}:",self.id)){
                return Err(CoreError::invalid_arg("所选歌曲并非全部来自目标平台"))
            }
            ids.push(Target::snapshot_id(t,id,&self.id,rt.app().resolved_locale())?);
        }
        let reply=rt.plugin_manager().invoke_account_provider(&self.plugin,&self.id,self.generation,
            "addTracksToPlaylist",&[playlist.clone(),Value::Array(ids)]).await?;
        if reply==false {return Err(CoreError::Conflict("音源未确认写入".into()))}
        Ok(())
    }
    pub async fn add(
        &self,
        rt: &TwilightRuntime,
        target: &Target,
        playlist: Value,
    ) -> CoreResult<()> {
        let locale = rt.app().resolved_locale();
        self.live(rt).await?;
        if !self.writable {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "音源不支持写入歌单",
                "Provider does not support writing to playlists",
            )));
        }
        let track = target.remote_id_for(&self.id, locale)?;
        let reply = rt
            .plugin_manager()
            .invoke_account_provider(
                &self.plugin,
                &self.id,
                self.generation,
                "addTracksToPlaylist",
                &[playlist, json!([track])],
            )
            .await?;
        if reply == false {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "音源未确认添加歌单操作",
                    "Provider did not confirm adding to playlist",
                )
                .into(),
            ));
        }
        Ok(())
    }
    pub async fn create(
        &self,
        rt: &TwilightRuntime,
        target: &Target,
        name: &str,
    ) -> CoreResult<Value> {
        let locale = rt.app().resolved_locale();
        self.live(rt).await?;
        target.remote_id_for(&self.id, locale)?;
        if !self.can_create {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "音源不支持创建歌单",
                "Provider does not support creating playlists",
            )));
        }
        let created = rt
            .plugin_manager()
            .invoke_account_provider(
                &self.plugin,
                &self.id,
                self.generation,
                "createPlaylist",
                &[json!(name)],
            )
            .await?;
        if !created["id"].is_string() && !created["id"].is_number() {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "创建歌单响应缺少标识",
                    "Create playlist response is missing ID",
                )
                .into(),
            ));
        }
        Ok(created)
    }
}

fn missing(provider:&str, rows:&[Value], tracks:&[Value], locale:crate::i18n::AppLocale) -> CoreResult<Vec<Value>> {
    let key = |t:&Value|Target::snapshot_id(t,t["id"].as_str().unwrap_or_default(),provider,locale);
    let present=rows.iter().map(key).collect::<CoreResult<std::collections::HashSet<_>>>()?;
    let mut pending=Vec::new();
    for t in tracks {
        if !present.contains(&key(t)?) { pending.push(t.clone()); }
    }
    Ok(pending)
}

#[test]
fn partial_cloud_write_keeps_only_unconfirmed_tracks() {
    let selected=[json!({"id":"ncm:1"}),json!({"id":"ncm:2"}),json!({"id":"ncm:3"})];
    let found=[json!({"ncmSongId":1}),json!({"ncmSongId":"3"})];
    assert_eq!(missing("ncm",&found,&selected,crate::i18n::AppLocale::ZhCn).unwrap(), vec![selected[1].clone()]);
}
