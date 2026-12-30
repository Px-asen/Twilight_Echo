use super::*;
use twilight_core::DiscoveryContext;
#[derive(Clone)]
pub(super) struct Source {
    context: Arc<DiscoveryContext>,
    kind: twilight_core::DiscoveryKind,
    rebound: bool,
    section: Option<Arc<[Value]>>,
    opened: Arc<parking_lot::Mutex<Option<String>>>,
}
impl Source {
    pub(super) fn playlist_cache_context(&self) -> Option<String> {
        self.context.playlist_cache_context()
    }
    pub(super) fn mark_opened(&self, scope: &ProviderBrowse) {
        *self.opened.lock() = Some(scope.id.clone());
    }
    pub(super) fn active(
        &self,
    ) -> Option<&twilight_core::twilight_plugins::types::TwilightMediaProviderRegistration> {
        self.context.active.as_ref()
    }
    pub(super) fn supports(&self, method: &str) -> bool {
        self.context.supports(method)
    }
    pub(super) async fn read_entity(
        &self,
        rt: &TwilightRuntime,
        section: twilight_core::NcmShelf,
        entity: &Value,
        cancel: &AtomicBool,
    ) -> twilight_core::CoreResult<Value> {
        rt.discovery_entity_read(&self.context, section, entity, cancel)
            .await
    }
    pub(super) async fn follow_artist(
        &self,
        rt: &TwilightRuntime,
        id: &Value,
        next: bool,
        cancel: Flag,
    ) -> twilight_core::CoreResult<Self> {
        let context = rt
            .discovery_follow_artist(&self.context, id, next, cancel)
            .await?;
        Ok(Self {
            context: Arc::new(context),
            rebound: true,
            ..self.clone()
        })
    }
    pub(super) async fn restamp_after_edit(
        &self,
        rt: &TwilightRuntime,
        account: &twilight_core::ncm_playlists::Account,
        proof: &twilight_core::ncm_playlists::TrackProof,
        cancel: Flag,
    ) -> twilight_core::CoreResult<Self> {
        let id = self
            .opened
            .lock()
            .clone()
            .ok_or_else(|| twilight_core::CoreError::Conflict("原浏览页面已关闭".into()))?;
        let fresh = account
            .refresh_discovery(rt, proof, &id, self.kind, cancel)
            .await?;
        Ok(Self {
            context: Arc::new(fresh),
            kind: self.kind,
            rebound: true,
            section: self.section.clone(),
            opened: Default::default(),
        })
    }
    pub(super) async fn open(
        &self,
        rt: &TwilightRuntime,
        card: &Value,
        kind: Option<&twilight_core::NcmSongs>,
        force: bool,
        cancel: &AtomicBool,
    ) -> twilight_core::CoreResult<ProviderBrowseWindow> {
        if let Some(
            kind @ (twilight_core::NcmSongs::Album | twilight_core::NcmSongs::Artist),
        ) = kind
        {
            rt.open_discovery_entity(&self.context, kind, card, cancel)
                .await
        } else if let Some(rows) = self.section.as_ref().filter(|_| card["section"] == true) {
            rt.open_discovery_section(&self.context, rows, cancel).await
        } else {
            rt.open_discovery_card(&self.context, card, force, cancel)
                .await
        }
    }
}
impl Library {
    pub(crate) fn close_discovery_edit(&mut self, cx: &mut Context<Self>) -> bool {
        if self.ncm_dismiss(cx) {
            return true;
        }
        self.has_entity_origin() && self.back(cx)
    }
    pub(crate) fn take_verified_discovery_scope(&mut self) -> Option<Arc<DiscoveryContext>> {
        let source = self.external.as_mut()?;
        if std::mem::take(&mut source.rebound) {
            Some(source.context.clone())
        } else {
            None
        }
    }
    pub(crate) fn present_discovery(
        &mut self,
        context: Arc<DiscoveryContext>,
        kind: twilight_core::DiscoveryKind,
        card: Value,
        section: Option<Arc<[Value]>>,
        cx: &mut Context<Self>,
    ) {
        self.bind_home_source(context.clone(),kind,section);
        self.open_with(card,false,cx);
        self.warm_home_library(context,cx);
    }
    fn bind_home_source(&mut self,context:Arc<DiscoveryContext>,kind:twilight_core::DiscoveryKind,section:Option<Arc<[Value]>>){
        self.active=true;self.external=Some(Source{context,kind,rebound:false,section,opened:Default::default()});
    }
    pub(crate) fn home_artist_credits(track:&Value)->Vec<Value>{
        use twilight_core::twilight_media::tags::{file_artist_credits,TrackIdentityTags};
        let credits:Vec<_>=track["artists"].as_array().into_iter().flatten().filter(|a|a["name"].as_str().is_some_and(|n|!n.trim().is_empty())).cloned().collect();
        if credits.len()>1 || credits.first().is_some_and(|a|!a["id"].is_null()){return credits}
        let tags=serde_json::from_value::<TrackIdentityTags>(track["identityTags"].clone()).ok();
        let file=tags.as_ref().map(file_artist_credits).unwrap_or_default();
        let copied=credits.len()==1&&file.len()==1&&credits[0]["name"].as_str().map(str::trim)==Some(file[0].name.as_str());
        if !credits.is_empty()&&!copied{return credits}
        if file.len()>1 || track["identityTags"]["ncm"]["artists"].as_array().is_some_and(|a|!a.is_empty()){return file.into_iter().map(|a|json!({"name":a.name,"id":a.id})).collect()}
        let text=file.first().map(|a|a.name.as_str()).or_else(||track["artist"].as_str()).unwrap_or_default();
        twilight_core::twilight_db::identity::library_artist_credits(text).into_iter().map(|name|json!({"name":name})).collect()
    }
    pub(crate) async fn resolve_home_credit(rt:&TwilightRuntime,context:Arc<DiscoveryContext>,kind:twilight_core::DiscoveryKind,artist:&Value,cancel:&AtomicBool)->Result<(Value,bool),String>{
      super::ncm_sections::lookup_discovery_credit(Source{context,kind,rebound:false,section:None,opened:Default::default()},rt,artist,cancel).await
    }
    pub(crate) fn present_home_artist(&mut self,context:Arc<DiscoveryContext>,kind:twilight_core::DiscoveryKind,entity:Value,ambiguous:Option<String>,cx:&mut Context<Self>){
        self.bind_home_source(context.clone(),kind,None);self.stage_home_artist(entity,cx);self.warm_home_library(context,cx);if let Some(name)=ambiguous{self.notice(format!("有多位歌手叫「{name}」，已打开搜索结果中排最前的一位"),false,cx);}
    }
    fn warm_home_library(&mut self,context:Arc<DiscoveryContext>,cx:&mut Context<Self>){
        if context.active.as_ref().is_some_and(|p| p.id == "ncm") && context.logged_in {
            let Some(rt) = self.rt.clone() else { return };
            let cancel = self.nav.clone();
            let f = cancel.clone();
            let job = gpui_tokio::Tokio::spawn(cx, async move {
                rt.provider_library(Some("ncm".into()), false, cancel).await
            });
            cx.spawn(async move |this, cx| {
                if let Ok(Ok(lib)) = job.await {
                    let _ = this.update(cx, |s, cx| {
                        if !f.load(Ordering::Acquire) {
                            s.home = Some(Arc::new(lib));
                            cx.notify()
                        }
                    });
                }
            })
            .detach();
        }
    }
}
