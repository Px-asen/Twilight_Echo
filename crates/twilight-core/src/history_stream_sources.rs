//! Library-query rows are identities, not current media grants. Resolve only against the
//! user's saved stations/subscriptions or the registered provider; never reuse imported URLs.
use super::*;
use std::collections::HashMap;
#[derive(Default)]
pub(super) struct LiveHistory {
    stations: Option<HashMap<String, QueueInsertItem>>,
    episodes: Option<HashMap<String, QueueInsertItem>>,
}
impl TwilightRuntime {
    async fn history_stream(
        &self,
        track: &Value,
        source: &str,
        cache: &mut LiveHistory,
    ) -> CoreResult<QueueInsertItem> {
        let locale = self.app.resolved_locale();
        let id = track["id"]
            .as_str()
            .ok_or_else(|| {
                CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "历史记录缺少录音标识",
                    "History entry is missing a recording ID",
                ))
            })?;
        let map = if source == "radio" {
            if cache.stations.is_none() {
                let mut entries = HashMap::new();
                for s in self.radio().list_stations().await? {
                    let Ok(url) = twilight_network::adapters::validate_http_url(
                        &s.url,
                        s.allow_insecure_http,
                    ) else {
                        continue;
                    };
                    if !url.username().is_empty() || url.password().is_some() {
                        continue;
                    }
                    let id = format!("radio:{}", s.id);
                    let dto = json!({"id":id,"source":"radio","radioStationId":s.id,"streamUrl":s.url,"title":s.name,
                        "artist":s.country.as_deref().unwrap_or("Live Radio"),"album":s.codec,"duration":0.,"cover":s.favicon_url});
                    entries.insert(
                        id.clone(),
                        QueueInsertItem {
                            track_id: id,
                            snapshot_json: Some(dto.to_string()),
                        },
                    );
                }
                cache.stations = Some(entries);
            }
            cache.stations.as_ref().unwrap()
        } else {
            if cache.episodes.is_none() {
                let mut entries = HashMap::new();
                for sub in self.podcasts().list_subscriptions().await? {
                    for ep in &sub.episodes {
                        let Ok(url) = twilight_network::adapters::validate_http_url(
                            &ep.audio_url,
                            sub.allow_insecure_http,
                        ) else {
                            continue;
                        };
                        if !url.username().is_empty() || url.password().is_some() {
                            continue;
                        }
                        let duration = ep
                            .portable_duration_seconds
                            .unwrap_or(ep.duration_secs.unwrap_or_default() as f64);
                        let item = Self::podcast_queue_item(&sub, ep, duration.max(0.));
                        if item.track_id
                            == twilight_network::build_podcast_track_id(&sub.id, &ep.guid)
                        {
                            entries.insert(item.track_id.clone(), item);
                        }
                    }
                }
                cache.episodes = Some(entries);
            }
            cache.episodes.as_ref().unwrap()
        };
        map.get(id)
            .cloned()
            .ok_or_else(|| {
                CoreError::NotFound(match locale {
                    crate::i18n::AppLocale::ZhCn => {
                        format!("原电台或播客已不在收藏中：{id}")
                    }
                    crate::i18n::AppLocale::EnUs => {
                        format!("Original radio or podcast is no longer in favorites: {id}")
                    }
                })
            })
    }
    pub(super) async fn member_queue_item(
        &self,
        scope: &ProviderBrowse,
        track: &Value,
        sources: &mut Sources,
        selected: bool,
    ) -> CoreResult<(QueueInsertItem, bool)> {
        if scope.local_history.is_none() {
            return self.browse_item(&scope.provider, track, sources).await;
        }
        self.history_member_queue_item(track,sources,selected).await
    }

    pub(super) async fn history_member_queue_item(&self, track: &Value, sources:&mut Sources, selected:bool)->CoreResult<(QueueInsertItem,bool)> {
        let src = track["source"].as_str().unwrap_or("local");
        let found = match src {
            "local" | "network" => self.browse_item("local", track, sources).await,
            "radio" | "podcast" => self
                .history_stream(track, src, &mut sources.live)
                .await
                .map(|item| (item, false)),
            _ => {
                return Ok((
                    provider_audio::history_queue_item(track, src, sources.quality)?,
                    true,
                ));
            }
        };
        // A missing, unselected recording keeps its ordinal. Its private audio binding cannot
        // fall through to an old file path/URL or to a plugin claiming a built-in source.
        match found {
            Err(CoreError::NotFound(_)) if !selected => Ok((
                provider_audio::history_queue_item(track, src, sources.quality)?,
                true,
            )),
            other => other,
        }
    }
}
