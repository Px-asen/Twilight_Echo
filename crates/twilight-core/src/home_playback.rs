//! Home tiles start their original, revision-fenced library query without navigating away.
use super::*;
impl TwilightRuntime {
    pub async fn play_home_shelf(
        &self,
        album: Option<String>,
        track: Option<String>,
        revision: i64,
        expected: crate::PlaybackCoordinatorState,
    ) -> CoreResult<crate::PlaybackCoordinatorState> {
        let app = self.app.clone();
        tokio::task::spawn_blocking(move || {
            let mode = if expected.play_mode == PlaybackOrderMode::Heart {
                PlaybackOrderMode::Sequential
            } else {
                expected.play_mode
            };
            let cancel = std::sync::atomic::AtomicBool::new(false);
            app.playback()
                .play_prepared_list(&expected, &cancel, mode, |db| {
                    twilight_db::queue::create_home_shelf_queue(
                        db,
                        revision,
                        album.as_deref(),
                        track.as_deref(),
                        crate::playback::to_queue_play_mode(mode),
                    )
                })
        })
        .await
        .map_err(|e| CoreError::Conflict(e.to_string()))?
    }
}
