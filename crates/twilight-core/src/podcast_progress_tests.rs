use super::*;
use crate::{hub::TwilightRuntimeConfig, TwilightRuntime};
use serde_json::json;

fn sample(guid: &str, occurrence: &str, position: f64, state: PlaybackTransportState) -> Sample {
    Sample {
        episode: Some(Episode {
            subscription: "sub".into(), guid: guid.into(), track: format!("podcast:sub:{guid}"),
            occurrence: occurrence.into(), duration: 120.,
        }), position, state,
    }
}

fn observed(state: &mut Observations, position: f64, transport: PlaybackTransportState, now: i64) -> Vec<f64> {
    state.observe(sample("one", "occurrence-1", position, transport), now)
        .into_iter().map(|p| p.seconds).collect()
}

#[test]
fn source_throttle_pause_stop_and_restored_pause() {
    use PlaybackTransportState::{Idle, Paused, Playing};
    let mut state = Observations::default();
    // The same observations and elapsed times as Portable Core streams/service.test.ts.
    assert!(observed(&mut state, 7., Paused, 0).is_empty());
    assert_eq!(observed(&mut state, 10., Playing, 0), [10.]);
    assert!(observed(&mut state, 20., Playing, 3_000).is_empty());
    assert!(observed(&mut state, 11., Playing, 4_000).is_empty());
    assert_eq!(observed(&mut state, 11., Playing, 8_000), [11.]);
    assert_eq!(observed(&mut state, 12., Paused, 8_000), [12.]);
    assert!(observed(&mut state, 13., Playing, 8_000).is_empty());
    assert_eq!(observed(&mut state, 0., Idle, 8_000), [13.]);
    assert_eq!(state.flush(8_000, true)[0].seconds, 13.);
    assert!(observed(&mut state, 20., Playing, 20_000).is_empty());
}

#[test]
fn source_repeated_occurrences_departure_and_natural_boundary() {
    use PlaybackTransportState::Playing;
    let mut state = Observations::default();
    state.observe(sample("one", "first", 30., Playing), 0);
    let writes = state.observe(sample("one", "second", 0., Playing), 0);
    assert_eq!(writes.iter().map(|p| p.seconds).collect::<Vec<_>>(), [30.]);
    state.observe(sample("one", "second", 47., Playing), 0);
    let writes = state.observe(sample("two", "third", 20., Playing), 0);
    assert_eq!(writes.iter().map(|p| (&*p.guid, p.seconds)).collect::<Vec<_>>(), [("one", 47.), ("two", 20.)]);
    let final_sample = sample("two", "third", 20., Playing);
    let completed = state.finish(final_sample, true, 0);
    assert_eq!(completed[0].seconds, 120.);
    assert!(completed[0].completed);
    state.observe(sample("two", "third", 0., PlaybackTransportState::Ended), 0);
    assert_eq!(state.flush(0, true)[0].seconds, 120.);
}

#[test]
fn final_hook_keeps_exact_stop_position_and_backwards_seek() {
    use PlaybackTransportState::{Idle, Playing};
    let mut state = Observations::default();
    observed(&mut state, 47., Playing, 0);
    // Stop may arrive between presentation ticks, and a seek may have moved backwards.
    let writes = state.finish(sample("one", "occurrence-1", 12.9, Playing), false, 1_000);
    assert_eq!(writes[0].seconds, 12.);
    assert!(!writes[0].completed);
    observed(&mut state, 0., Idle, 1_000);
    assert_eq!(state.flush(1_000, false)[0].seconds, 12.);
}

fn document() -> serde_json::Value {
    json!({"schemaVersion":1,"defaultPlaybackRate":1,"subscriptions":[{
        "id":"sub","title":"Fixture","feedUrl":"http://127.0.0.1/feed.xml",
        "episodes":[{"id":"podcast:sub:one","guid":"one","title":"One",
            "audioUrl":"http://127.0.0.1/one.wav","durationSecs":120,"progressSecs":7}]
    }]})
}

fn write_document(path: &std::path::Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, serde_json::to_vec(&document()).unwrap()).unwrap();
}

async fn seconds(service: &PodcastService) -> f64 {
    service.list_subscriptions().await.unwrap()[0].episodes[0].progress_secs
}

#[tokio::test]
async fn ordered_writer_retries_latest_failed_value_and_survives_unsubscribe() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("progress.json");
    write_document(&path);
    let service = PodcastService::new(&path).unwrap();
    let (sender, receiver) = mpsc::unbounded_channel();
    let observer = Observer { observations: Mutex::new(Observations::default()), sender };
    let task = tokio::spawn(write_progress(service.clone(), receiver));
    let progress = |seconds| Progress { subscription:"sub".into(), guid:"one".into(), seconds, completed:false };
    observer.send(vec![progress(10.), progress(12.)]);
    observer.flush().await.unwrap();
    assert_eq!(seconds(&service).await, 12.);
    let saved = std::fs::read(&path).unwrap();
    // Same value is a no-op, including the document revision.
    observer.send(vec![progress(12.)]);
    observer.flush().await.unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    observer.send(vec![progress(13.), progress(15.)]);
    assert!(observer.flush().await.is_err());
    std::fs::remove_dir(&path).unwrap();
    std::fs::write(&path, saved).unwrap();
    observer.flush().await.unwrap();
    assert_eq!(seconds(&service).await, 15.);
    observer.send(vec![Progress { subscription:"removed".into(), ..progress(30.) }]);
    observer.flush().await.unwrap();
    drop(observer);
    task.await.unwrap();
}

#[tokio::test]
async fn coordinator_pause_stop_and_shutdown_flush_real_podcast_store() {
    let temp = tempfile::tempdir().unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(temp.path(), None);
    cfg.bundled_plugins_dir = Some(temp.path().join("none"));
    cfg.auto_activate_bundled_providers = false;
    let runtime = TwilightRuntime::new(cfg).unwrap();
    write_document(runtime.podcasts().store_path());
    let sub = runtime.podcasts().list_subscriptions().await.unwrap().remove(0);
    runtime.play_podcast_episode(&sub, &sub.episodes[0], true).await.unwrap();
    runtime.app().playback().seek(12.8).unwrap();
    runtime.app().playback().pause().unwrap();
    runtime.flush_podcast_progress().await.unwrap();
    assert_eq!(seconds(runtime.podcasts()).await, 12.);
    runtime.app().playback().play().unwrap();
    runtime.app().playback().seek(13.8).unwrap();
    runtime.app().playback().stop().unwrap();
    runtime.flush_podcast_progress().await.unwrap();
    assert_eq!(seconds(runtime.podcasts()).await, 13.);
    runtime.shutdown_async().await.unwrap();
    let reopened = PodcastService::new(runtime.podcasts().store_path()).unwrap();
    assert_eq!(seconds(&reopened).await, 13.);
}

#[tokio::test]
async fn coordinator_shutdown_captures_playing_position_without_prior_flush() {
    let temp = tempfile::tempdir().unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(temp.path(), None);
    cfg.bundled_plugins_dir = Some(temp.path().join("none"));
    cfg.auto_activate_bundled_providers = false;
    let runtime = TwilightRuntime::new(cfg).unwrap();
    write_document(runtime.podcasts().store_path());
    let sub = runtime.podcasts().list_subscriptions().await.unwrap().remove(0);
    runtime.play_podcast_episode(&sub, &sub.episodes[0], true).await.unwrap();
    runtime.app().playback().seek(19.2).unwrap();
    runtime.app().playback().stop().unwrap();
    runtime.flush_podcast_progress().await.unwrap();
    assert_eq!(seconds(runtime.podcasts()).await, 19.);
    runtime.app().playback().play().unwrap();
    let state = runtime.app().playback().seek(23.2).unwrap();
    assert_eq!(state.clock.state, PlaybackTransportState::Playing);
    runtime.shutdown_async().await.unwrap();
    let reopened = PodcastService::new(runtime.podcasts().store_path()).unwrap();
    assert_eq!(seconds(&reopened).await, 23.);
}
