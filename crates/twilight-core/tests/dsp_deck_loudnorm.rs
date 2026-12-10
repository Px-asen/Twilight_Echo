//! Real analysis pool, SQLite two-slot binding, native rebind meter and durable cache.
use std::{
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use twilight_core::{
    AppCore, AppCorePaths, PlaybackOrderMode,
    tae::{Engine, ReplayGainMode},
    twilight_db::queue::QueueInsertItem,
};
fn tone(p: &std::path::Path) {
    let rate = 48000u32;
    let n = rate * 8 * 4;
    let mut b = Vec::new();
    b.extend(b"RIFF");
    b.extend((n + 36).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(rate.to_le_bytes());
    b.extend((4 * rate).to_le_bytes());
    b.extend(4u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(n.to_le_bytes());
    for t in 0..rate * 8 {
        let v =
            (1300. * (std::f64::consts::TAU * 997. * f64::from(t) / f64::from(rate)).sin()) as i16;
        b.extend(v.to_le_bytes());
        b.extend(v.to_le_bytes())
    }
    std::fs::write(p, b).unwrap()
}
#[test]
fn local_measurement_is_applied_to_the_same_occurrence_and_its_cache_survives_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("private-tone.wav");
    tone(&source);
    let paths = AppCorePaths::isolated(tmp.path());
    for attempt in 0..2 {
        let e = Arc::new(Engine::new().unwrap());
        let core = AppCore::bootstrap(paths.clone(), Some(e.clone()), false).unwrap();
        core.playback().set_volume(0.).unwrap();
        let rack = &core.playback().native().unwrap().dsp;
        let base = rack.rack_state();
        let mut r = base.clone();
        r.processing.dsp_enabled = true;
        r.processing.direct_mode = false;
        r.processing.volume_normalization = ReplayGainMode::Loudnorm;
        r.processing.replay_gain_fallback = -4.;
        r.graph=serde_json::from_value(serde_json::json!({"version":3,"enabled":true,"nodes":[{"id":"rg","type":"replayGain","enabled":true,"params":{"mode":"loudnorm","targetLufs":-23,"truePeakCeilingDb":-1,"fallbackDb":-4}}]})).unwrap();
        if base != r {
            core.save_dsp_rack(&base, r).unwrap();
        }
        let item = QueueInsertItem {
            track_id: "synthetic".into(),
            snapshot_json: Some(
                serde_json::json!({"source":source,"duration":8,"title":"isolated measurement"})
                    .to_string(),
            ),
        };
        core.playback()
            .load_tracks(&[item], 0, PlaybackOrderMode::Sequential, "test", true)
            .unwrap();
        let begin = Instant::now();
        loop {
            core.playback()
                .tick(
                    SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap()
                        .as_millis() as i64,
                )
                .unwrap();
            let meter = e.playback_info().unwrap();
            let status = core.playback().loudnorm_status();
            if status.contains("已用缓存") {
                assert!(meter.loudnorm_active);
                assert!((meter.replay_gain_db - 5.034).abs() < 0.13, "{meter:?}");
                assert_eq!(meter.queue_index, 0);
                println!(
                    "pass {attempt}: actual {} dB from measured -28.034 LUFS, {}",
                    meter.replay_gain_db, status
                );
                break;
            }
            assert!(
                begin.elapsed() < Duration::from_secs(6),
                "measurement not applied: {status}; gain {}",
                meter.replay_gain_db
            );
            std::thread::sleep(Duration::from_millis(40));
        }
        core.playback().pause().unwrap();
        drop(core);
        drop(e);
    }
}
