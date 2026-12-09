//! Turn stored selections into real queue entries. Only the selected item is primed
//! when starting an empty queue; other provider tracks resolve just in time.
use super::*;
fn stored_locator(dto: &Value, source: &str) -> bool {
    if ["streamUrl", "url"]
        .iter()
        .any(|k| dto[*k].as_str().is_some_and(|v| !v.is_empty()))
    {
        return true;
    }
    dto["filePath"].as_str().is_some_and(|v| {
        if v.is_empty() {
            return false;
        }
        // Some older playlists intentionally keep a direct URL/file path. A portable
        // provider's placeholder "source:id" (including its raw id) is not one.
        v.starts_with("https://")
            || v.starts_with("http://")
            || (dto["id"].as_str() != Some(v)
                && !v.strip_prefix(source).is_some_and(|p| p.starts_with(':')))
    })
}
impl TwilightRuntime {
    pub(super) async fn prepare_saved_row(
        &self,
        row: &twilight_db::playlist_view::PlaylistRow,
        aggregate: bool,
        sources: &mut Sources,
    ) -> CoreResult<(QueueInsertItem, bool)> {
        let original = row.queue_item()?;
        let dto: Value = serde_json::from_str(original.snapshot_json.as_deref().unwrap_or("{}"))?;
        let source = dto["source"].as_str().unwrap_or("local");
        if source == "local"
            || source.is_empty()
            || (!aggregate && dto["nativeProviderAudio"].is_null() && stored_locator(&dto, source))
        {
            return Ok((original, false));
        }
        self.browse_item(source, &dto, sources).await
    }
    pub async fn enqueue_saved_members(
        self: &Arc<Self>,
        members: Arc<twilight_db::manual_members::Members>,
        next: bool,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let before = self.app.playback().snapshot();
        let empty = before.window.as_ref().is_none_or(|w| w.queue.total == 0);
        let mut sources = Sources {
            live:Default::default(),
            identities: Default::default(),
            network: None,
            quality: crate::hub::ncm_quality_str(
                self.app.settings().snapshot().ncm_playback_quality,
            ),
        };
        let locale = self.app.resolved_locale();
        let mut items = Vec::with_capacity(members.tracks.len());
        for row in members.tracks.iter() {
            if cancel.load(Ordering::Acquire) {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(locale, "歌单操作已取消", "Playlist operation cancelled")
                        .into(),
                ));
            }
            let (item, granted) = self.prepare_saved_row(row, false, &mut sources).await?;
            if items.is_empty() && empty && granted {
                let host = self
                    .network_input_provider
                    .provider_audio
                    .get()
                    .ok_or_else(|| {
                        CoreError::NotFound(
                            crate::i18n::pick(
                                locale,
                                "音频服务未就绪",
                                "Audio service is not ready",
                            )
                            .into(),
                        )
                    })?;
                tokio::select! {biased;_=cancellation(&cancel)=>return Err(CoreError::Conflict(crate::i18n::pick(locale, "歌单操作已取消", "Playlist operation cancelled").into())),r=host.prime(&item)=>r?}
            }
            items.push(item);
        }
        let app = self.app.clone();
        tokio::task::spawn_blocking(move || {
            let state = app
                .playback()
                .insert_saved_member_items(&items, next, &before, &cancel)?;
            app.playback()
                .save_playback_session(app.settings().snapshot().playback_resume_mode)?;
            Ok(state)
        })
        .await
        .map_err(|e| CoreError::Conflict(e.to_string()))?
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn provider_id_is_not_an_audio_file() {
        for (id, path, want) in [
            ("qq:1", "qq:1", false),
            ("123", "qq:123", false),
            ("qq:1", "C:/Music/track.wav", true),
            ("qq:1", "file:///C:/Music/track.wav", true),
            ("https://stream.example/t", "https://stream.example/t", true),
        ] {
            assert_eq!(
                stored_locator(&serde_json::json!({"id":id,"filePath":path}), "qq"),
                want
            );
        }
    }
}
