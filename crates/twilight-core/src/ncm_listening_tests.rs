use super::*;
use crate::TwilightRuntimeConfig;
use crate::settings::PlaybackOrderMode;
use serde_json::json;
use std::fs;
use std::sync::atomic::AtomicBool;
use twilight_db::{
    library::{self, TrackInput, metadata_match},
    queue::QueueInsertItem,
};
use twilight_plugins::INTERNAL_NCM_PLUGIN_ID;

fn link(id: Value) -> Value {
    json!({"providerId":"ncm", "confidence":"high", "trackId":id})
}

async fn fixture(root: &std::path::Path) -> Arc<TwilightRuntime> {
    let bundled = root.join("bundled");
    let provider = bundled.join("test-ncm");
    fs::create_dir_all(&provider).unwrap();
    fs::write(
        provider.join("plugin.json"),
        json!({
            "id":INTERNAL_NCM_PLUGIN_ID,"name":"Listening test","version":"1.0.0",
            "description":"Local-only NCM report capture","author":"Test","license":"MIT",
            "type":["provider"],"main":"index.js","engines":{"twilightEcho":">=0.20.0"},
            "apiVersion":4,"permissions":["network","library:read"]
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        provider.join("index.js"),
        r#"
        let reports = [], loggedIn = true, userId = 8848;
        module.exports = {async activate(ctx) {
            await ctx.twilight.mediaProviders.register({
                id: 'ncm', name: 'Listening test', capabilities: ['login','library'],
                async checkLogin(){ return {loggedIn, profile: {userId}}; },
                async loginByEmailPassword(){ loggedIn = true; userId = 8849; return {code:200}; },
                async logout(){ loggedIn = false; return true; },
                async reportListening(report){ reports.push(report); return true; },
                async fetchPlayRecords(){ return reports; }
            });
        }};
    "#,
    )
    .unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(root.join("profile"), None);
    cfg.bundled_plugins_dir = Some(bundled);
    let rt = TwilightRuntime::new(cfg).unwrap();
    rt.plugin_manager().discover_plugins().await.unwrap();
    rt
}

async fn reports(rt: &TwilightRuntime) -> Vec<Value> {
    rt.plugin_manager()
        .invoke_provider(INTERNAL_NCM_PLUGIN_ID, "ncm", "fetchPlayRecords", &[], None)
        .await
        .unwrap()
        .as_array()
        .unwrap()
        .clone()
}

fn queue(rt: &TwilightRuntime, id: &str) -> PlaybackCoordinatorState {
    rt.app()
        .playback()
        .load_tracks(
            &[QueueInsertItem {
                track_id: id.into(),
                snapshot_json: None,
            }],
            0,
            PlaybackOrderMode::Sequential,
            "library",
            false,
        )
        .unwrap()
}

async fn play_samples(
    observer: &mut Observer,
    rt: &Arc<TwilightRuntime>,
    state: &PlaybackCoordinatorState,
    times: impl IntoIterator<Item = u32>,
) {
    for pos in times {
        let mut state = state.clone();
        state.clock.state = PlaybackTransportState::Playing;
        state.clock.position = f64::from(pos);
        observer.poll(rt, || Some(state)).await.unwrap();
    }
}

#[tokio::test]
async fn matched_library_plays_reach_the_ncm_provider_once_with_consent_and_a_logged_in_account() {
    let temp = tempfile::tempdir().unwrap();
    let rt = fixture(temp.path()).await;
    let db = rt.app().db();
    let matched = link(json!("ncm:2079607271"));
    let track = |id: &str, payload| TrackInput {
        id: id.into(),
        source: "local".into(),
        title: "Tide".into(),
        artist: "Echo".into(),
        duration: 370.0,
        file_path: temp
            .path()
            .join(format!("{id}.flac"))
            .to_string_lossy()
            .into_owned(),
        source_payload_json: payload,
        ..Default::default()
    };
    library::upsert_tracks(
        db,
        &[
            track(
                "already-matched",
                Some(json!({"metadataMatch":matched}).to_string()),
            ),
            track("newly-matched", None),
        ],
    )
    .unwrap();
    let mut observer = Observer::default();
    let first = queue(&rt, "already-matched");
    assert!(
        first
            .window
            .as_ref()
            .unwrap()
            .current
            .as_ref()
            .unwrap()
            .snapshot_json
            .is_none()
    );

    rt.set_ncm_listening_sync_enabled(false).unwrap();
    observer
        .poll(&rt, || panic!("disabled sync must not sample playback"))
        .await
        .unwrap();
    assert!(
        rt.plugin_manager()
            .account_generation(INTERNAL_NCM_PLUGIN_ID, "ncm")
            .await
            .is_none(),
        "disabled sync must leave the lazy provider asleep"
    );
    rt.set_ncm_listening_sync_enabled(true).unwrap();
    play_samples(&mut observer, &rt, &first, (0..185).step_by(2)).await;
    assert!(
        reports(&rt).await.is_empty(),
        "half of the 370s recording has not played yet"
    );
    play_samples(&mut observer, &rt, &first, (186..=368).step_by(2)).await;
    assert!(
        reports(&rt).await.is_empty(),
        "wait for the listening boundary"
    );
    let mut ended = first.clone();
    ended.clock.state = PlaybackTransportState::Ended;
    ended.clock.position = 370.;
    observer.poll(&rt, || Some(ended.clone())).await.unwrap();
    observer.poll(&rt, || Some(ended)).await.unwrap();
    let submitted = reports(&rt).await;
    assert_eq!(submitted.len(), 1);
    assert_eq!(submitted[0]["id"], 2079607271);
    assert_eq!(submitted[0]["accountId"], 8848);
    assert_eq!(submitted[0]["name"], "Tide");
    assert_eq!(submitted[0]["time"], 370);
    assert_eq!(submitted[0]["end"], "playend");
    assert_eq!(submitted[0]["total"], 370);
    assert_eq!(
        rt.ncm_listening_sync_status()
            .last_submitted_title
            .as_deref(),
        Some("Tide")
    );

    let next = queue(&rt, "newly-matched");
    play_samples(&mut observer, &rt, &next, 0..=12).await;
    metadata_match::apply(
        db,
        "newly-matched",
        1,
        &json!({"metadataMatch":link(json!("ncm:91"))}),
        &AtomicBool::new(false),
    )
    .unwrap();
    play_samples(&mut observer, &rt, &next, 13..=198).await;
    let changing = queue(&rt, "newly-matched");
    play_samples(&mut observer, &rt, &changing, [0]).await;
    let submitted = reports(&rt).await;
    assert_eq!(submitted.len(), 2);
    assert_eq!(submitted[1]["end"], "interrupt");
    assert_eq!(submitted[1]["id"], 91);
    assert_eq!(
        submitted[1]["time"], 185,
        "unmatched listening time must not be reported"
    );

    play_samples(&mut observer, &rt, &changing, (0..=60).step_by(2)).await;
    metadata_match::clear(db, "newly-matched", 2, &AtomicBool::new(false)).unwrap();
    play_samples(&mut observer, &rt, &changing, 61..=62).await;
    assert_eq!(
        reports(&rt).await.len(),
        2,
        "clearing a match must discard its pending credit"
    );

    let switching = queue(&rt, "already-matched");
    play_samples(&mut observer, &rt, &switching, (0..=160).step_by(2)).await;
    rt.plugin_manager()
        .invoke_provider(
            INTERNAL_NCM_PLUGIN_ID,
            "ncm",
            "loginByEmailPassword",
            &[],
            None,
        )
        .await
        .unwrap();
    play_samples(&mut observer, &rt, &switching, (162..=200).step_by(2)).await;
    assert_eq!(
        reports(&rt).await.len(),
        2,
        "listening time cannot move to the new account"
    );
    play_samples(&mut observer, &rt, &switching, (202..=350).step_by(2)).await;
    observer.finish(&rt).await;
    observer.finish(&rt).await;
    let submitted = reports(&rt).await;
    assert_eq!(submitted.len(), 3);
    assert_eq!(submitted[2]["accountId"], 8849);
    assert_eq!(submitted[2]["time"], 188);

    rt.plugin_manager()
        .invoke_provider(
            INTERNAL_NCM_PLUGIN_ID,
            "ncm",
            "logout",
            &[],
            Some("sign-out"),
        )
        .await
        .unwrap();
    let replay = queue(&rt, "already-matched");
    play_samples(&mut observer, &rt, &replay, (0..=190).step_by(2)).await;
    observer.finish(&rt).await;
    assert_eq!(reports(&rt).await.len(), 3);
    assert!(rt.ncm_listening_sync_status().last_error.is_some());
    rt.shutdown_async().await.unwrap();
}

#[tokio::test]
async fn stream_pause_seek_stop_and_replay_account_for_each_play_once() {
    let temp = tempfile::tempdir().unwrap();
    let rt = fixture(temp.path()).await;
    library::upsert_tracks(
        rt.app().db(),
        &[TrackInput {
            id: "ncm:42".into(),
            source: "ncm".into(),
            source_track_id: Some("42".into()),
            title: "Stream".into(),
            duration: 180.,
            ..Default::default()
        }],
    )
    .unwrap();
    let mut state = queue(&rt, "ncm:42");
    let mut obs = Observer::default();
    play_samples(&mut obs, &rt, &state, [0, 2, 4, 6]).await;
    state.clock.state = PlaybackTransportState::Paused;
    state.clock.position = 6.;
    obs.poll(&rt, || Some(state.clone())).await.unwrap();
    assert!(reports(&rt).await.is_empty());
    state.clock.epoch += 1;
    play_samples(&mut obs, &rt, &state, [100, 102, 104, 106]).await;
    state.clock.state = PlaybackTransportState::Idle;
    state.clock.position = 0.;
    obs.poll(&rt, || Some(state.clone())).await.unwrap();
    play_samples(&mut obs, &rt, &state, [0, 2, 4, 6, 8]).await;
    obs.finish(&rt).await;
    play_samples(&mut obs, &rt, &state, (0..=12).step_by(2)).await;
    obs.finish(&rt).await;
    let result = reports(&rt).await;
    assert_eq!(result.len(), 2);
    for report in result {
        assert_eq!(report["time"], 12);
        assert_eq!(report["total"], 180);
    }
    rt.shutdown_async().await.unwrap();
}

#[test]
fn identity_requires_ncm_provenance_and_a_positive_safe_provider_id() {
    for valid in [json!("ncm:23"), json!("23"), json!(23)] {
        assert_eq!(ncm_track_id::matched(&link(valid)), Some(23));
    }
    for invalid in [
        json!("qqmusic:23"),
        json!("ncm:ncm:23"),
        json!(0),
        json!("ncm:-3"),
        json!("+23"),
        json!(2.5),
        json!("9007199254740992"),
        Value::Null,
    ] {
        assert_eq!(ncm_track_id::matched(&link(invalid)), None);
    }
    let db = TwilightDb::open_in_memory().unwrap();
    for (source, native, id, dto, expected) in [
        ("local", Some("71"), "file", json!({}), Some(71)),
        ("local", None, "file", json!({"ncmSongId":22}), Some(22)),
        (
            "local",
            None,
            "file",
            json!({"metadataMatch":link(json!("31"))}),
            Some(31),
        ),
        (
            "local",
            None,
            "file",
            json!({"metadataMatch":{"providerId":"ncm","confidence":"medium","trackId":"31"}}),
            None,
        ),
        (
            "local",
            None,
            "file",
            json!({"metadataMatch":{"providerId":"qqmusic","confidence":"high","trackId":"31"}}),
            None,
        ),
        (
            "qqmusic",
            Some("71"),
            "qqmusic:71",
            json!({"ncmSongId":71}),
            None,
        ),
        ("ncm", None, "ncm:31", json!({}), Some(31)),
        (
            "qqmusic",
            Some("71"),
            "71",
            json!({"source":"ncm","ncmSongId":71}),
            None,
        ),
        ("ncm", None, "key", json!({"ncmSongId":"51"}), Some(51)),
        ("ncm", Some("71"), "key", json!({}), Some(71)),
    ] {
        library::upsert_tracks(
            &db,
            &[TrackInput {
                id: id.into(),
                source: source.into(),
                source_track_id: native.map(str::to_owned),
                file_path: format!("C:/fixture/{id}"),
                source_payload_json: Some(dto.to_string()),
                ..Default::default()
            }],
        )
        .unwrap();
        let row = library::get_track_by_id(&db, id).unwrap();
        let entry = QueueEntryView {
            entry_id: "occurrence".into(),
            position: 0,
            original_position: 0,
            track_id: id.into(),
            snapshot_json: None,
            track: row,
        };
        assert_eq!(
            ncm_track_id::listening(&db, &entry, &dto).unwrap(),
            expected,
            "{source} {dto}"
        );
    }
}
