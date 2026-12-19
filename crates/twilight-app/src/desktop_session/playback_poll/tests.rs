use super::*;
use twilight_core::{
    PlaybackSessionClock,
    twilight_db::queue::{LibraryQueueSnapshot, QueueOrder, QueuePlaybackWindow},
};

fn sample() -> PlaybackCoordinatorState {
    let mut clock = PlaybackSessionClock::new(0).snapshot().clone();
    clock.track_id = "station".into();
    clock.duration = 120.;
    clock.state = PlaybackTransportState::Playing;
    PlaybackCoordinatorState {
        window: Some(QueuePlaybackWindow {
            queue: LibraryQueueSnapshot {
                id: "queue".into(), state: "ready".into(), ordering: QueueOrder::Original,
                play_mode: None, selected_entry_id: Some("one".into()), index: 0,
                total: 1, revision: 7, can_undo: false, undo_label: None, source_kind: "test".into(),
            },
            current: Some(QueueEntryView {
                entry_id: "one".into(), track_id: clock.track_id.clone(),
                position: 0, original_position: 0, track: None,
                snapshot_json: Some(serde_json::json!({
                    "title":"Station", "artist":"Host", "album":" Show ", "cover":"cover://show.png"
                }).to_string()),
            }),
            next: None,
        }),
        play_mode: PlaybackOrderMode::Sequential,
        clock,
        volume: 1., sleep_fade_gain: 1., sleep_timer: None, stream_title: None,
    }
}

#[derive(Default)]
struct Media {
    probes: usize,
    cover: Option<&'static str>,
    updates: Vec<SmtcUpdate>,
}

#[test]
fn only_stable_idle_transport_slows_down_host_ticks() {
    let start = Instant::now();
    let mut state = sample();
    for transport in [PlaybackTransportState::Idle, PlaybackTransportState::Paused, PlaybackTransportState::Ended] {
        let mut poll = PlaybackPoll::default();
        state.clock.state = transport;
        let mut ticks = Vec::new();
        for ms in (0..1000).step_by(50) {
            poll.observe(&state);
            if poll.host_tick_due(start + Duration::from_millis(ms)) {
                ticks.push(ms);
            }
        }
        assert_eq!(ticks, [0, 200, 400, 600, 800]);
        state.clock.epoch += 1;
        poll.observe(&state);
        assert!(poll.host_tick_due(start + Duration::from_millis(975)));
        state.volume *= 0.5;
        poll.observe(&state);
        assert!(poll.host_tick_due(start + Duration::from_millis(1000)));
        for active in [PlaybackTransportState::Loading, PlaybackTransportState::Playing, PlaybackTransportState::Stalled] {
            state.clock.state = active;
            poll.observe(&state);
            assert!(poll.host_tick_due(start + Duration::from_millis(1050)));
            assert!(poll.host_tick_due(start + Duration::from_millis(1100)));
        }
    }
    let mut poll = PlaybackPoll::default();
    state.clock.state = PlaybackTransportState::Paused;
    poll.observe(&state);
    assert!(poll.host_tick_due(start));
    state.sleep_timer = Some(twilight_core::SleepTimerController::new().configure(
        twilight_core::SleepTimerMode::Minutes, 1, Default::default(), false, 0,
    ));
    poll.observe(&state);
    assert!(poll.host_tick_due(start + Duration::from_millis(50)));
    assert!(poll.host_tick_due(start + Duration::from_millis(100)));
}

impl Media {
    fn step(&mut self, poll: &mut PlaybackPoll, state: &PlaybackCoordinatorState,
            enabled: bool, revision: u64, at: Instant) {
        poll.observe(state);
        poll.publish_smtc(state, enabled, revision, at, |_, _| {
            self.probes += 1;
            self.cover.map(str::to_owned)
        }, |update| {
            self.updates.push(update);
            true
        });
    }
}

#[test]
fn steady_clock_reuses_parsed_text_and_only_sends_visible_changes() {
    let mut poll = PlaybackPoll::default();
    let mut media = Media::default();
    let mut state = sample();
    let settings = AppSettings::default();
    let favorite = CurrentFavorite::default();
    let mut menus = Vec::new();
    let start = Instant::now();
    poll.observe(&state);
    let parsed = poll.text("title").as_ptr();
    let title = poll.tray.track_title.as_ref().unwrap().as_ptr();
    let entry = state.window.as_ref().unwrap().current.as_ref().unwrap();
    assert!(matches!(poll.audit_snapshot(entry), Some(Cow::Borrowed(_))));
    for i in 0..20 {
        state.clock.position = i as f64 / 20.;
        media.step(&mut poll, &state, true, 0, start + Duration::from_millis(i * 50));
        poll.publish_tray(&state, &settings, &favorite, false, "Ctrl+E", |menu| {
            menus.push(menu);
            true
        });
        assert_eq!(poll.text("title").as_ptr(), parsed);
        assert_eq!(poll.tray.track_title.as_ref().unwrap().as_ptr(), title);
        assert_eq!(matches!(poll.presence(&state, 50_000 + i as i64 * 50), Presence::Set(_)), i == 0);
    }
    assert_eq!(media.probes, 1);
    assert_eq!(menus.len(), 1);
    assert_eq!(menus[0].track_artist.as_deref(), Some("Host"));
    let positions: Vec<_> = media.updates.iter().map(|u| u.position_seconds).collect();
    assert_eq!(positions, [0., 0.25, 0.5, 0.75]);
}

#[test]
fn disabled_smtc_never_resolves_and_paused_covers_can_arrive_late() {
    let mut poll = PlaybackPoll::default();
    let mut media = Media::default();
    let mut state = sample();
    state.clock.state = PlaybackTransportState::Paused;
    let start = Instant::now();
    for i in 0..20 {
        media.step(&mut poll, &state, false, i, start + Duration::from_millis(i * 50));
    }
    assert_eq!(media.probes, 0);
    assert!(media.updates.is_empty());
    let at = start + Duration::from_secs(1);
    media.step(&mut poll, &state, true, 20, at);
    assert!(media.updates[0].cover_uri.is_empty());
    media.cover = Some("file:///remote.png");
    media.step(&mut poll, &state, true, 21, at + Duration::from_millis(50));
    assert_eq!(media.updates[1].cover_uri, "file:///remote.png");
    media.cover = Some("file:///local.png");
    media.step(&mut poll, &state, true, 21, at + Duration::from_millis(100));
    assert_eq!(media.probes, 2);
    media.step(&mut poll, &state, true, 21, at + Duration::from_millis(1050));
    assert_eq!(media.updates[2].cover_uri, "file:///local.png");
    media.step(&mut poll, &state, false, 22, at + Duration::from_secs(3));
    assert_eq!(media.probes, 3);
    media.cover = None;
    media.step(&mut poll, &state, true, 22, at + Duration::from_secs(3));
    assert!(media.updates[3].cover_uri.is_empty());
}

#[test]
fn same_occurrence_edits_live_title_duplicate_and_clear_reach_the_desktop() {
    let mut poll = PlaybackPoll::default();
    let mut media = Media::default();
    let mut state = sample();
    let at = Instant::now();
    media.step(&mut poll, &state, true, 0, at);
    let Presence::Set(first) = poll.presence(&state, 50_000) else { panic!("missing activity") };
    assert_eq!(first.album.as_deref(), Some("Show"));
    state.stream_title = Some("  Live title  ".into());
    media.step(&mut poll, &state, true, 0, at);
    assert_eq!(media.probes, 1);
    assert_eq!(media.updates[1].title, "Live title");
    let Presence::Set(live) = poll.presence(&state, 50_050) else { panic!("missing live title") };
    assert_eq!(live.title, "Live title");
    state.stream_title = None;
    media.step(&mut poll, &state, true, 0, at);
    assert_eq!(media.updates[2].title, "Station");
    state.window.as_mut().unwrap().current.as_mut().unwrap().snapshot_json =
        Some(serde_json::json!({"title":"Edited", "artist":"New"}).to_string());
    media.step(&mut poll, &state, true, 0, at);
    assert_eq!(media.updates[3].title, "Edited");
    assert_eq!(media.updates[3].artist, "New");
    assert_eq!(poll.tray.track_title.as_deref(), Some("Edited"));
    let window = state.window.as_mut().unwrap();
    window.queue.selected_entry_id = Some("two".into());
    window.current.as_mut().unwrap().entry_id = "two".into();
    media.step(&mut poll, &state, true, 0, at);
    assert_eq!(media.updates.len(), 5);
    assert!(matches!(poll.presence(&state, 50_100), Presence::Set(_)));
    state.window = None;
    media.step(&mut poll, &state, true, 0, at);
    assert!(!media.updates[5].has_track);
    assert!(media.updates[5].title.is_empty());
    assert!(poll.tray.track_id.is_none());
    assert!(matches!(poll.presence(&state, 50_150), Presence::Clear));
    assert!(matches!(poll.presence(&state, 50_200), Presence::Unchanged));
}

#[test]
fn controls_and_favorites_refresh_without_a_metadata_change() {
    let mut poll = PlaybackPoll::default();
    let mut state = sample();
    let mut settings = AppSettings::default();
    let mut favorite = CurrentFavorite { available: true, ..Default::default() };
    let mut media = Media::default();
    let at = Instant::now();
    media.step(&mut poll, &state, true, 0, at);
    poll.publish_tray(&state, &settings, &favorite, false, "Ctrl+E", |_| false);
    assert!(poll.tray_dirty);
    poll.publish_tray(&state, &settings, &favorite, false, "Ctrl+E", |_| true);
    assert!(!poll.tray_dirty);
    favorite.liked = true;
    poll.publish_tray(&state, &settings, &favorite, false, "Ctrl+E", |menu| menu.favorite_liked);
    assert!(poll.tray.favorite_liked);
    assert!(poll.thumbbar(true, true, &favorite, false).favorite_liked);
    settings.desktop_lyrics = Some(serde_json::json!({"enabled":true, "locked":true}));
    poll.publish_tray(&state, &settings, &favorite, true, "Ctrl+R", |_| true);
    assert!(poll.tray.desktop_lyrics_enabled && poll.tray.desktop_lyrics_locked);
    assert!(poll.tray.afterglow_active);
    assert_eq!(poll.tray.afterglow_restore_accelerator, "Ctrl+R");

    state.play_mode = PlaybackOrderMode::Repeat;
    state.window.as_mut().unwrap().queue.total = 2;
    media.step(&mut poll, &state, true, 0, at);
    assert!(media.updates[1].can_next && media.updates[1].can_previous);
    assert_eq!(media.updates[1].auto_repeat_mode, SmtcRepeatMode::Track);
    state.clock.state = PlaybackTransportState::Loading;
    media.step(&mut poll, &state, true, 0, at);
    assert!(media.updates[2].is_loading);
    state.clock.rate = 1.5;
    media.step(&mut poll, &state, true, 0, at);
    assert_eq!(media.updates[3].playback_rate, 1.5);
    state.clock.epoch += 1;
    state.clock.position = 0.05;
    media.step(&mut poll, &state, true, 0, at);
    assert_eq!(media.updates[4].position_seconds, 0.05);
    assert_eq!(media.probes, 1);
}

#[test]
fn failed_smtc_post_retries_without_another_cover_lookup() {
    let mut poll = PlaybackPoll::default();
    let state = sample();
    let at = Instant::now();
    poll.observe(&state);
    poll.publish_smtc(&state, true, 1, at, |_, dto| {
        assert_eq!(dto.unwrap()["cover"], "cover://show.png");
        Some("file:///show.png".into())
    }, |_| false);
    let mut media = Media::default();
    media.step(&mut poll, &state, true, 1, at + Duration::from_millis(50));
    assert_eq!(media.probes, 0);
    assert_eq!(media.updates[0].cover_uri, "file:///show.png");
}

#[test]
fn discord_tracks_seeks_duration_pause_and_reenable() {
    let mut poll = PlaybackPoll::default();
    let mut state = sample();
    poll.observe(&state);
    assert!(matches!(poll.presence(&state, 50_000), Presence::Set(_)));
    state.clock.position = 10.;
    let Presence::Set(seek) = poll.presence(&state, 50_050) else { panic!("missing seek") };
    assert_eq!(seek.start_time_ms, Some(40_050));
    state.clock.duration = 90.;
    let Presence::Set(duration) = poll.presence(&state, 50_100) else { panic!("missing duration") };
    assert_eq!(duration.end_time_ms, Some(130_100));
    state.clock.state = PlaybackTransportState::Paused;
    assert!(matches!(poll.presence(&state, 50_150), Presence::Clear));
    assert!(matches!(poll.presence(&state, 50_200), Presence::Unchanged));
    state.clock.state = PlaybackTransportState::Playing;
    assert!(matches!(poll.presence(&state, 50_250), Presence::Set(_)));
    poll.reset_discord();
    assert!(matches!(poll.presence(&state, 50_300), Presence::Set(_)));
}
