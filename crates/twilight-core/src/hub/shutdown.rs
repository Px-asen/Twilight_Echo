use super::*;

impl TwilightRuntime {
    // Keep the live decks and services intact until all retryable saves succeed.
    fn prepare_shutdown(&self) -> CoreResult<()> {
        self.app.prepare_shutdown()?;
        let groups: Vec<_> = self
            .zones
            .sync_group_runtime
            .read()
            .keys()
            .cloned()
            .collect();
        for id in groups {
            self.persist_group_cursor(&id)?;
        }
        let decks = self
            .zones
            .independent_decks
            .lock()
            .iter()
            .map(|(id, deck)| (id.clone(), deck.snapshot()))
            .collect::<Vec<_>>();
        if !decks.is_empty() {
            let mut current = self.zones.zone_sessions.write();
            let mut next = current.clone();
            for (id, state) in decks {
                if let Some(zone) = next.zones.iter_mut().find(|z| z.id == id) {
                    zone.queue_index = (!zone.queue.is_empty()).then_some(state.index);
                    zone.position_secs = state.position;
                    zone.playing = false;
                    zone.revision = zone.revision.saturating_add(1);
                }
            }
            next.revision = next.revision.saturating_add(1);
            next.save_atomic(&self.zones.zones_store_path)?;
            *current = next;
        }
        Ok(())
    }

    /// A rejected shutdown leaves the runtime available for continued use and retry.
    pub async fn shutdown_async(&self) -> CoreResult<()> {
        let groups = self.zones.group_lane.lock().await;
        let independent = self.zones.independent_lane.lock().await;
        let _cast = self.zones.cast_lane.lock().await;
        self.prepare_shutdown()?;
        self.app.playback().capture_podcast_progress(true);
        if let Err(error) = self.podcast_progress.flush().await {
            self.podcast_progress.resume();
            return Err(error);
        }
        self.zones.next_cast_intent();
        if let Err(error) = self.zones.release_remote_zone_transports().await {
            self.podcast_progress.resume();
            return Err(error);
        }
        // Commit: no more fallible saves. Stop producers before closing their sockets.
        let decks: Vec<_> = self.zones.independent_decks.lock().drain().collect();
        for (_, mut deck) in decks {
            let _ = deck.stop().await;
        }
        {
            let mut engines = self.zones.sync_group_engines.lock().await;
            for (_, mut engine) in engines.drain() {
                let _ = engine.pause().await;
            }
        }
        drop(independent);
        drop(groups);
        self.remote_plugins.lock().await.clear();
        self.remote_dsp.lock().await.clear();
        self.metadata_stopped.store(true, Ordering::Release);
        if let Some(task) = self.discovery_station_task.lock().take() {
            task.abort();
        }
        self.artwork.shutdown();
        if let Some(service) = self.provider_browse.lock().await.take() {
            service.shutdown().await;
        }
        if let Some(service) = self.movie_lookup.lock().await.take() {
            service.shutdown().await;
        }
        let _ = self.podcast_shutdown.send(true);
        let podcast = self.podcast_scheduler.lock().take();
        if let Some(task) = podcast {
            task.abort();
            let _ = task.await;
        }
        let listening = self.scrobble_watch.lock().take();
        if let Some(watch) = listening {
            watch.finish().await;
        }
        self.downloads.shutdown().await;
        let observer = self.metadata_watch.lock().take();
        if let Some(observer) = observer {
            observer.abort();
            let _ = observer.await;
        }
        self.apple_identity.lock().abort();
        if let Some(owner) = self.requested_metadata.lock().await.take() {
            owner.realm.shutdown().await;
        }
        if let Some(mut adv) = self.zones.discovery_advertiser.lock().await.take() {
            adv.stop();
        }
        if let Some(mut srv) = self.zones.remote_server.lock().await.take() {
            srv.shutdown().await;
        }
        {
            let mut senders = self.zones.zone_senders.lock().await;
            for (_, sender) in senders.drain() {
                sender.close_session().await;
            }
        }
        self.zones.bridge_host.lock().await.shutdown().await;

        self.plugin_manager.shutdown_all().await;
        let _ = self.app.playback().set_input_provider(None);
        self.app.finish_shutdown();
        Ok(())
    }
}
