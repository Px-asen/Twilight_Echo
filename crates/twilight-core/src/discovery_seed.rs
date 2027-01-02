//! Seed Portable Core with the exact recommendation batch the user saw, including repeated recordings.
use super::{
    AtomicBool, CoreError, CoreResult, ProviderBrowse, ProviderBrowseWindow, TwilightRuntime,
    Value, json,
};
impl TwilightRuntime {
    pub(in crate::hub) async fn seed_discovery(
        &self,
        provider: &str,
        expected: &str,
        tracks: &[Value],
        cancel: &AtomicBool,
    ) -> CoreResult<ProviderBrowseWindow> {
        let locale = self.app.resolved_locale();
        let (p, context) = self
            .plugin_manager
            .browse_identity(provider)
            .await?
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "音源不可用", "Audio source is unavailable").into(),
                )
            })?;
        if context != expected {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "账号或音源已变化，请重新打开页面",
                    "Account or audio source changed; please reopen the page",
                )
                .into(),
            ));
        }
        let scope = ProviderBrowse {
            id: String::new(),
            provider: provider.to_owned(),
            plugin: p.plugin_id,
            context,
            owner: uuid::Uuid::new_v4().to_string(),
            local_history: None,
            playlist_id: None,
            station: None,
        };
        self.seed_browse_rows(scope, tracks, cancel).await
    }

    pub(in crate::hub) async fn seed_recent_history(
        &self,
        tracks: &[Value],
        revision: [i64; 2],
        query: Value,
        cancel: &AtomicBool,
    ) -> CoreResult<ProviderBrowseWindow> {
        let owner = uuid::Uuid::new_v4().to_string();
        let scope = ProviderBrowse {
            id: String::new(),
            provider: "local".into(),
            plugin: String::new(),
            context: owner.clone(),
            owner,
            local_history: Some((revision, query)),
            playlist_id: None,
            station: None,
        };
        self.seed_browse_rows(scope, tracks, cancel).await
    }

    async fn seed_browse_rows(
        &self,
        mut scope: ProviderBrowse,
        tracks: &[Value],
        cancel: &AtomicBool,
    ) -> CoreResult<ProviderBrowseWindow> {
        let locale = self.app.resolved_locale();
        let session = self
            .browse_call(
                &scope,
                "browse.open",
                json!({"providerId":scope.provider}),
                cancel,
            )
            .await?;
        scope.id = session["id"]
            .as_str()
            .ok_or_else(|| {
                CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "无法打开推荐分区",
                        "Unable to open recommendation section",
                    )
                    .into(),
                )
            })?
            .to_string();
        let result = async {
            for rows in tracks.chunks(200) {
                if rows.iter().any(|v| v["id"].as_str().is_none()) {
                    return Err(CoreError::Conflict(
                        crate::i18n::pick(
                            locale,
                            "推荐歌曲缺少标识",
                            "Recommended track is missing an ID",
                        )
                        .into(),
                    ));
                }
                self.browse_call(
                    &scope,
                    "browse.append",
                    json!({"id":scope.id,"items":rows,"complete":true}),
                    cancel,
                )
                .await?;
            }
            self.provider_browse_window(&scope, 0, 200, &json!({}), cancel)
                .await
        }
        .await;
        if result.is_err() {
            let _ = self.close_provider_browse(&scope).await;
        }
        result
    }
}
