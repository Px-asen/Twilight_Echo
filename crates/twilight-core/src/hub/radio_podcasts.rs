use super::*;

impl TwilightRuntime {
    /// Plays a saved [`RadioStation`] via [`PlaybackCoordinator`].
    pub async fn play_radio_station(
        &self,
        station: &RadioStation,
        auto_play: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let snap = json!({
            "source": "radio",
            "streamUrl": station.url,
            "url": station.url,
            "title": station.name,
            "artist": station.country.clone().unwrap_or_else(|| "Live Radio".to_string()),
            "album": station.codec.clone().unwrap_or_default(),
            "duration": 0.0,
            "radioStationId": station.id,
        });
        let item = QueueInsertItem {
            track_id: format!("radio:{}", station.id),
            snapshot_json: Some(snap.to_string()),
        };
        let state = self.app.playback().enqueue_items(&[item], auto_play)?;
        self.refresh_remote_snapshot().await;
        Ok(state)
    }

    /// Selecting a saved station replaces the current queue (unlike explicit enqueue).
    pub async fn play_saved_radio_station(&self, id: &str) -> CoreResult<PlaybackCoordinatorState> {
        let locale = self.app.resolved_locale();
        let station = self
            .radio
            .list_stations()
            .await?
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "电台已不存在", "Radio station no longer exists")
                        .into(),
                )
            })?;
        let url = twilight_network::adapters::validate_http_url(
            &station.url,
            station.allow_insecure_http,
        )?;
        let item = QueueInsertItem {
            track_id: format!("radio:{}",station.id),
            snapshot_json: Some(json!({"source":"radio","radioStationId":station.id,"streamUrl":url.as_str(),
                "title":station.name,"artist":crate::i18n::pick(locale, "网络电台", "Internet Radio"),"album":"Radio","cover":station.favicon_url,"duration":0}).to_string()),
        };
        let state = self.app.playback().play_stream_page_window(
            &[item],
            0,
            0.,
            0.,
            crate::playback::StreamPage::Radio,
        );
        self.refresh_remote_snapshot().await;
        state
    }

    pub(super) fn podcast_queue_item(
        subscription: &PodcastSubscription,
        episode: &PodcastEpisode,
        duration: f64,
    ) -> QueueInsertItem {
        let track_id = if episode.id.starts_with("podcast:") {
            episode.id.clone()
        } else {
            twilight_network::build_podcast_track_id(&subscription.id, &episode.guid)
        };
        let cover = episode
            .image_url
            .as_ref()
            .or(subscription.image_url.as_ref());
        let snap = json!({
            "id": track_id,
            "source": "podcast",
            "streamUrl": episode.audio_url,
            "url": episode.audio_url,
            "sourceUrl": episode.audio_url,
            "title": episode.title,
            "artist": subscription.author.clone().unwrap_or_else(|| subscription.title.clone()),
            "album": subscription.title,
            "duration": duration,
            "cover": cover,
            "coverUrl": cover,
            "podcastSubscriptionId": subscription.id,
            "podcastEpisodeId": episode.id,
            "podcastGuid": episode.guid,
        });
        QueueInsertItem {
            track_id,
            snapshot_json: Some(snap.to_string()),
        }
    }

    /// The page supplies the exact ordered GUIDs it showed. Resolve only through the
    /// selected subscription; a refreshed-away row must never select a different episode.
    pub async fn play_podcast_page(
        &self,
        subscription_id: &str,
        displayed: &[String],
        selected_guid: &str,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let locale = self.app.resolved_locale();
        let sub = self
            .podcasts
            .list_subscriptions()
            .await?
            .into_iter()
            .find(|s| s.id == subscription_id)
            .ok_or_else(|| {
                CoreError::InvalidArgument(
                    crate::i18n::pick(
                        locale,
                        "播客订阅不存在",
                        "Podcast subscription does not exist",
                    )
                    .into(),
                )
            })?;
        let by_guid: std::collections::HashMap<_, _> =
            sub.episodes.iter().map(|e| (e.guid.as_str(), e)).collect();
        let mut seen = std::collections::HashSet::new();
        let mut items = Vec::with_capacity(displayed.len());
        let mut picked = None;
        for guid in displayed {
            if guid.is_empty() || !seen.insert(guid.as_str()) {
                return Err(CoreError::InvalidArgument(
                    crate::i18n::pick(
                        locale,
                        "播客列表中有重复或空的剧集标识",
                        "Podcast list contains duplicate or empty episode IDs",
                    )
                    .into(),
                ));
            }
            let ep = by_guid.get(guid.as_str()).ok_or_else(|| {
                CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "播客列表已刷新，请重新选择剧集",
                        "Podcast list refreshed; please select the episode again",
                    )
                    .into(),
                )
            })?;
            let url = twilight_network::adapters::validate_http_url(
                &ep.audio_url,
                sub.allow_insecure_http,
            )?;
            if !url.username().is_empty() || url.password().is_some() {
                return Err(CoreError::InvalidArgument(
                    crate::i18n::pick(
                        locale,
                        "播客音频地址不能携带登录凭据",
                        "Podcast audio URL must not contain login credentials",
                    )
                    .into(),
                ));
            }
            let duration = ep
                .portable_duration_seconds
                .unwrap_or(ep.duration_secs.unwrap_or_default() as f64)
                .max(0.);
            let item = Self::podcast_queue_item(&sub, ep, duration);
            let canonical = twilight_network::build_podcast_track_id(&sub.id, &ep.guid);
            if item.track_id != canonical {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "播客剧集不属于此订阅",
                        "Podcast episode does not belong to this subscription",
                    )
                    .into(),
                ));
            }
            if guid == selected_guid {
                let resume = podcast_page_start_position(ep.progress_secs, duration);
                picked = Some((items.len(), resume, duration));
            }
            items.push(item);
        }
        let (index, pos, duration) = picked.ok_or_else(|| {
            CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "所选剧集不在当前显示列表中",
                    "Selected episode is not in the currently displayed list",
                )
                .into(),
            )
        })?;
        let rate = self.podcasts.get_default_playback_rate().await?;
        let state = self.app.playback().play_stream_page_window(
            &items,
            index,
            pos,
            duration,
            crate::playback::StreamPage::Podcast {
                rate: f64::from(rate),
            },
        )?;
        self.refresh_remote_snapshot().await;
        Ok(state)
    }

    /// Queues or plays a specific [`PodcastEpisode`] from `subscription`.
    pub async fn play_podcast_episode(
        &self,
        subscription: &PodcastSubscription,
        episode: &PodcastEpisode,
        auto_play: bool,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let item = Self::podcast_queue_item(
            subscription,
            episode,
            episode.duration_secs.unwrap_or(0) as f64,
        );
        let mut state = self.app.playback().enqueue_items(&[item], auto_play)?;
        let near_end = episode
            .duration_secs
            .is_some_and(|d| d > 0 && episode.progress_secs >= (d as f64) * 0.95);
        if auto_play && !episode.completed && episode.progress_secs >= 5.0 && !near_end {
            if let Ok(sought) = self.app.playback().seek(episode.progress_secs) {
                state = sought;
            }
        }
        if let Some(native) = self.app.playback().native() {
            let rate = self
                .podcasts
                .get_default_playback_rate()
                .await
                .unwrap_or(1.0);
            let _ = native.dsp.request_playback_rate(f64::from(rate));
        }
        self.refresh_remote_snapshot().await;
        Ok(state)
    }

    /// Saves the current observed podcast position and awaits its durable write.
    pub async fn flush_podcast_progress(&self) -> CoreResult<()> {
        self.app.playback().capture_podcast_progress(false);
        self.podcast_progress.flush().await
    }
}

/// Match the Electron page: ignore very short progress and restart episodes at 95%.
fn podcast_page_start_position(progress: f64, duration: f64) -> f64 {
    if progress.is_finite() && progress >= 5.0 && (duration <= 0.0 || progress < duration * 0.95) {
        progress
    } else {
        0.0
    }
}

#[cfg(test)]
mod podcast_page_resume_tests {
    use super::podcast_page_start_position;

    #[test]
    fn honors_exact_resume_boundaries_and_fractional_duration() {
        for (progress, duration, start) in [
            (4.999, 20.0, 0.0),
            (5.0, 20.0, 5.0),
            (18.999, 20.0, 18.999),
            (19.0, 20.0, 0.0),
            (19.0, 20.5, 19.0),
            (25.0, 0.0, 25.0),
            (f64::NAN, 20.0, 0.0),
        ] {
            assert_eq!(podcast_page_start_position(progress, duration), start);
        }
    }
}
