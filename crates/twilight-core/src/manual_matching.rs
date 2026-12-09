//! Manual source replacement and local streaming metadata enrichment use the original
//! Portable Core matcher. Captured revisions remain the commit authority after provider work.
use super::*;
use twilight_db::library::metadata_match;

fn metadata_error(error: twilight_db::DbError, locale: crate::i18n::AppLocale) -> String {
    match error {
        twilight_db::DbError::StaleRevision { .. } => crate::i18n::pick(
            locale,
            "曲目已变化，请重新打开元数据匹配",
            "Track changed; please reopen metadata match",
        )
        .into(),
        other => other.to_string(),
    }
}

fn check(cancel: &AtomicBool, locale: crate::i18n::AppLocale) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err(crate::i18n::pick(locale, "匹配已取消", "Match cancelled").into())
    } else {
        Ok(())
    }
}
async fn cancelled(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Acquire) {
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}
impl ExternalImports {
    pub async fn rematch_source(
        &self,
        revision: i64,
        source: Value,
        cancel: Arc<AtomicBool>,
    ) -> Result<Option<String>> {
        let locale = self.locale();
        check(&cancel, locale)?;
        let r = self.runtime()?;
        let query = ["title", "artist"]
            .into_iter()
            .filter_map(|k| source[k].as_str())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let page = r
            .search_songs(SongSearchRequest::new(query), cancel.clone())
            .await
            .map_err(|e| e.to_string())?;
        let next = self.act("track-best-match", json!({"source":source,"candidates":page.items.into_iter().map(|v|v.track).collect::<Vec<_>>()})).await?;
        check(&cancel, locale)?;
        if next.is_null() {
            return Ok(None);
        }
        let title = next["title"].as_str().unwrap_or("").to_owned();
        let old = source["id"]
            .as_str()
            .ok_or_else(|| crate::i18n::pick(locale, "缺少歌曲标识", "Missing track identifier"))?
            .to_owned();
        let next = self.act("track-snapshot", next).await?;
        tokio::task::spawn_blocking(move || {
            check(&cancel, locale)?;
            twilight_db::manual_members::replace_reference(r.app().db(), revision, &old, &next)
                .map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| e.to_string())??;
        Ok(Some(title))
    }

    pub async fn rematch_metadata(
        &self,
        id: String,
        version: i64,
        cancel: Arc<AtomicBool>,
    ) -> Result<Option<String>> {
        let locale = self.locale();
        check(&cancel, locale)?;
        let r = self.runtime()?;
        let read = r.clone();
        let track_id = id.clone();
        let source = tokio::task::spawn_blocking(move || {
            metadata_match::read(read.app().db(), &track_id, version)
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| metadata_error(e, locale))?;
        let queries = self.act("track-metadata-queries", source.clone()).await?;
        let mut candidates = Vec::new();
        let mut identities = std::collections::HashSet::new();
        for query in queries
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            check(&cancel, locale)?;
            for track in self.metadata_search(query, cancel.clone()).await? {
                if track["source"] == "local"
                    || track["id"]
                        .as_str()
                        .is_some_and(|id| id.starts_with("local:"))
                {
                    continue;
                }
                if identities.insert((
                    track["source"].clone().to_string(),
                    track["id"].clone().to_string(),
                )) {
                    candidates.push(track);
                }
            }
            let found = self
                .act(
                    "track-metadata-patch",
                    json!({"source":source,"candidates":candidates,"policy":r.app().settings().snapshot().cache_policy}),
                )
                .await?;
            check(&cancel, locale)?;
            if !found.is_null() {
                let title = found["title"].as_str().unwrap_or("").to_owned();
                tokio::task::spawn_blocking(move || {
                    metadata_match::apply(r.app().db(), &id, version, &found["patch"], &cancel)
                })
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| metadata_error(e, locale))?;
                return Ok(Some(title));
            }
        }
        // A stale local row must not be reported as an ordinary no-match outcome.
        tokio::task::spawn_blocking(move || metadata_match::read(r.app().db(), &id, version))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| metadata_error(e, locale))?;
        Ok(None)
    }

    async fn metadata_search(&self, query: &str, cancel: Arc<AtomicBool>) -> Result<Vec<Value>> {
        let r = self.runtime()?;
        let providers = r
            .plugin_manager()
            .list_providers_in_registration_order()
            .await;
        let mut work = tokio::task::JoinSet::new();
        let mut count = 0;
        let mut skipped = 0;
        for (index, provider) in providers.into_iter().enumerate() {
            if !provider
                .capabilities
                .contains(&twilight_plugins::types::TwilightMediaProviderCapability::Search)
                || !provider
                    .supported_methods
                    .iter()
                    .any(|m| m == "searchSongs")
                || provider
                    .health
                    .as_ref()
                    .is_some_and(|h| h["available"] == false)
            {
                continue;
            }
            if self
                .metadata_cooldowns
                .lock()
                .unwrap()
                .get(&provider.id)
                .is_some_and(|until| std::time::Instant::now() < *until)
            {
                skipped += 1;
                continue;
            }
            count += 1;
            let rt = r.clone();
            let query = query.to_owned();
            work.spawn(async move {
                let out = rt
                    .plugin_manager()
                    .invoke_metadata_provider(
                        &provider.plugin_id,
                        &provider.id,
                        "searchSongs",
                        &[json!(query), json!(30), json!(0)],
                    )
                    .await;
                (
                    index,
                    provider.id,
                    out.map_err(|e| twilight_plugins::redact_sensitive_text(&e.to_string())),
                )
            });
        }
        let locale = r.app().resolved_locale();
        let mut pages = Vec::new();
        while !work.is_empty() {
            tokio::select! {
                row=work.join_next()=>{if let Some(row)=row { pages.push(row.map_err(|e|e.to_string())?); }},
                _=cancelled(&cancel)=>{return Err(crate::i18n::pick(locale, "匹配已取消", "Match cancelled").into());}
            }
        }
        check(&cancel, locale)?;
        pages.sort_by_key(|(i, _, _)| *i);
        for (_, provider, result) in &pages {
            if let Err(error) = result
                && self
                    .act("track-rate-limited", json!(error))
                    .await?
                    .as_bool()
                    == Some(true)
            {
                self.metadata_cooldowns.lock().unwrap().insert(
                    provider.clone(),
                    std::time::Instant::now() + std::time::Duration::from_secs(60),
                );
            }
        }
        if count == 0 && skipped > 0 {
            return Err("NCM_METADATA_RATE_LIMITED".into());
        }
        if count > 0 && pages.iter().all(|(_, _, v)| v.is_err()) {
            return Err(pages
                .into_iter()
                .find_map(|(_, _, v)| v.err())
                .unwrap_or_else(|| {
                    crate::i18n::pick(
                        locale,
                        "在线元数据服务暂不可用",
                        "Online metadata service is temporarily unavailable",
                    )
                    .into()
                }));
        }
        Ok(pages
            .into_iter()
            .filter_map(|(_, _, v)| v.ok())
            .flat_map(|v| v["items"].as_array().cloned().unwrap_or_default())
            .collect())
    }

    pub async fn clear_metadata_match(
        &self,
        id: String,
        version: i64,
        cancel: Arc<AtomicBool>,
    ) -> Result<()> {
        let r = self.runtime()?;
        let locale = r.app().resolved_locale();
        tokio::task::spawn_blocking(move || {
            metadata_match::clear(r.app().db(), &id, version, &cancel)
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| metadata_error(e, locale))
    }
}
