#![cfg(feature = "full")]

use twilight_app::seed::build_production_state_bundle;

#[test]
fn normal_startup_does_not_invent_library_playback_devices_or_dsp_scenes() {
    let state = build_production_state_bundle();
    assert!(state.local_pages.tracks.is_empty());
    assert!(state.local_pages.albums.is_empty());
    assert!(state.local_pages.artists.is_empty());
    assert!(state.local_pages.playlists.is_empty());
    assert_eq!(state.local_pages.total_library_tracks, 0);
    assert_eq!(state.shell_queue.total, 0);
    assert!(state.shell_playback.track_id.is_none());
    assert!(state.shell_playback.title.is_empty());
    assert!(!state.shell_playback.is_playing);
    assert!(state.shell_playback.spectrum.is_empty());
    assert!(state.playing_music.track_title.is_empty());
    assert!(state.playing_music.track_artist.is_empty());
    assert!(state.playing_music.quality_badge.is_empty());
    assert!(state.playing_music.lines.is_empty());
    assert!(state.mini_player_snapshot.track.is_none());
    assert!(state.desktop_lyrics_session.track.is_none());
    assert!(state.dsp_workspace.nodes.is_empty());
    assert!(state.dsp_workspace.scenes.is_empty());
    assert!(!state.dsp_workspace.eq_enabled);
    assert_eq!(state.shell_hifi.sample_rate_hz, 0);
    assert_eq!(state.shell_hifi.bit_depth, 0);
    assert!(state.shell_hifi.output_device.is_empty());
    assert!(state.streaming.daily_tracks.is_empty());
    assert!(state.plugins.installed.is_empty());
    assert!(state.settings_workspace.library_folders.is_empty());
}
