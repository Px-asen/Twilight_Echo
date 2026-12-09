#[path = "../src/rhine_audio.rs"]
mod rhine_audio;
use rhine_audio::{Audio, OutputMode};
use std::time::{Duration, Instant};
use twilight_pages::rhine::{RhinePreferences, RhineSoundCue};

#[test]
fn interface_sound_unlock_visibility_volume_and_shutdown_without_receiver() {
    let audio = Audio::new(std::path::PathBuf::new(), OutputMode::Probe).unwrap();
    let prefs = RhinePreferences {
        bgm: false,
        sound: true,
        sound_volume: 0.22,
        ..Default::default()
    };
    audio.update(&prefs, "idle", true);
    audio.ui_sound(RhineSoundCue::Open, 0., 1.);
    std::thread::sleep(Duration::from_millis(100));
    assert!(audio.probe_pcm().is_empty());
    audio.unlock();
    audio.ui_sound(RhineSoundCue::Open, 0.65, 1.);
    let deadline = Instant::now() + Duration::from_secs(3);
    while audio.status().rendered_frames < 6000 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let samples = audio.probe_pcm();
    assert!(!samples.is_empty());
    let left: f32 = samples.iter().step_by(2).map(|v| v * v).sum();
    let right: f32 = samples.iter().skip(1).step_by(2).map(|v| v * v).sum();
    assert!(right > left * 4.);
    let io = tokio::runtime::Runtime::new().unwrap();
    let ready = audio.before_play();
    audio.update(&prefs, "playing", true);
    io.block_on(async {
        tokio::time::timeout(Duration::from_millis(500), ready)
            .await
            .unwrap();
    });
    audio.update(&prefs, "idle", false);
    std::thread::sleep(Duration::from_millis(60));
    audio.probe_pcm();
    audio.ui_sound(RhineSoundCue::Open, 0., 1.);
    std::thread::sleep(Duration::from_millis(100));
    assert!(audio.probe_pcm().is_empty());
    assert_eq!(audio.status().voices, 0);
    let pending = audio.before_play();
    audio.stop();
    io.block_on(async {
        tokio::time::timeout(Duration::from_millis(100), pending)
            .await
            .unwrap();
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    while !audio.status().stopped && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(audio.status().stopped);
    assert!(!audio.status().receiver_created);
}
