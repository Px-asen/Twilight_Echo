//! Artist and release links retain the public discovery provider generation.
//! A remembered signed-in library is never used as the target of a public link.
use super::*;
use crate::{NcmShelf, NcmSongs};

impl TwilightRuntime {
    pub async fn discovery_follow_artist(
        &self,
        context: &DiscoveryContext,
        id: &Value,
        next: bool,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<DiscoveryContext> {
        let provider = context.provider()?.clone();
        if !context.supports("followArtist") {
            return Err(CoreError::NotFound("当前音源不支持关注艺人".into()));
        }
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            return Err(CoreError::Conflict("页面已切换".into()));
        }
        let identity = self.plugin_manager.browse_identity(&provider.id).await?;
        if !identity
            .is_some_and(|(p, stamp)| p.plugin_id == provider.plugin_id && stamp == context.stamp)
        {
            return Err(CoreError::Conflict(
                "账号或音源已变化，请重新打开页面".into(),
            ));
        }
        if provider.id == "ncm" && provider.plugin_id == twilight_plugins::INTERNAL_NCM_PLUGIN_ID {
            let library = self
                .provider_library(Some(provider.id.clone()), false, cancel.clone())
                .await?;
            library
                .ncm_follow(
                    self,
                    true,
                    id,
                    next,
                    &uuid::Uuid::new_v4().to_string(),
                    cancel.clone(),
                )
                .await?;
        } else {
            let result = self
                .plugin_manager
                .invoke_provider(
                    &provider.plugin_id,
                    &provider.id,
                    "followArtist",
                    &[id.clone(), json!(next)],
                    Some(&uuid::Uuid::new_v4().to_string()),
                )
                .await?;
            if result == false {
                return Err(CoreError::Conflict(format!(
                    "{}未确认关注状态",
                    provider.name
                )));
            }
        }
        let current = self
            .discovery_context_for(Some(provider.id.clone()), cancel, false, |p| {
                p.id == provider.id
            })
            .await?;
        if current
            .active
            .as_ref()
            .is_none_or(|p| p.plugin_id != provider.plugin_id)
            || current.principal != context.principal
        {
            return Err(CoreError::Conflict(
                "账号或音源已变化，请重新打开页面".into(),
            ));
        }
        Ok(current)
    }
    pub async fn discovery_entity_read(
        &self,
        context: &DiscoveryContext,
        section: NcmShelf,
        entity: &Value,
        cancel: &AtomicBool,
    ) -> CoreResult<Value> {
        let (method, args) = match section {
            NcmShelf::ArtistLookup => (
                "searchArtists",
                vec![entity["name"].clone(), json!(8), json!(0)],
            ),
            NcmShelf::ArtistAlbums => ("fetchArtistAlbums", vec![entity["id"].clone()]),
            NcmShelf::ArtistPlaylists => ("fetchArtistPlaylists", vec![entity["id"].clone()]),
            NcmShelf::ArtistIntro => ("fetchArtistIntro", vec![entity["id"].clone()]),
            NcmShelf::ArtistFollowed => ("fetchArtistFollowState", vec![entity["id"].clone()]),
            _ => return Err(CoreError::invalid_arg("此入口仅用于艺人详情")),
        };
        self.discovery_read(context, method, &args, cancel).await
    }

    pub async fn open_discovery_entity(
        &self,
        context: &DiscoveryContext,
        kind: &NcmSongs,
        entity: &Value,
        cancel: &AtomicBool,
    ) -> CoreResult<ProviderBrowseWindow> {
        let kind = match kind {
            NcmSongs::Album => "albums",
            NcmSongs::Artist => "artists",
            _ => return Err(CoreError::invalid_arg("此入口仅用于艺人或专辑曲目")),
        };
        let id = &entity["id"];
        if !id.is_string() && !id.is_number() {
            return Err(CoreError::invalid_arg("详情标识无效"));
        }
        let locale = self.app.resolved_locale();
        let source = collection_source_for(context.provider_for(locale)?, kind, id, false, locale)?;
        self.open_browse_for(source, Some(&context.stamp), cancel)
            .await
    }
}
