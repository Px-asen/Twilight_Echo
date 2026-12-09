//! No-window, no-speaker acceptance of the same secondary PCM path used by Rhine.
#[path = "../src/rhine_audio.rs"]
mod rhine_audio;
use rhine_audio::{Audio, OutputMode};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use twilight_core::tae::{Engine, OutputBackend, OutputConfig};
use twilight_pages::rhine::{RhinePreferences, RhineSoundCue};

fn wait(
    audio: &Audio,
    predicate: impl Fn(&rhine_audio::Status) -> bool,
) -> anyhow::Result<rhine_audio::Status> {
    let end = Instant::now() + Duration::from_secs(8);
    while Instant::now() < end {
        let s = audio.status();
        anyhow::ensure!(s.bgm_error.is_none() && s.sound_error.is_none(), "{s:?}");
        if predicate(&s) {
            return Ok(s);
        }
        std::thread::sleep(Duration::from_millis(12));
    }
    anyhow::bail!("audio state did not settle: {:?}", audio.status())
}
fn wav(path: &Path, samples: &[f32]) -> anyhow::Result<()> {
    let mut data = Vec::new();
    let bytes = (samples.len() * 4) as u32;
    data.extend_from_slice(b"RIFF");
    data.extend_from_slice(&(bytes + 36).to_le_bytes());
    data.extend_from_slice(b"WAVEfmt ");
    data.extend_from_slice(&16u32.to_le_bytes());
    data.extend_from_slice(&3u16.to_le_bytes());
    data.extend_from_slice(&2u16.to_le_bytes());
    data.extend_from_slice(&48_000u32.to_le_bytes());
    data.extend_from_slice(&384_000u32.to_le_bytes());
    data.extend_from_slice(&8u16.to_le_bytes());
    data.extend_from_slice(&32u16.to_le_bytes());
    data.extend_from_slice(b"data");
    data.extend_from_slice(&bytes.to_le_bytes());
    for v in samples {
        data.extend_from_slice(&v.to_le_bytes())
    }
    std::fs::write(path, data)?;
    Ok(())
}
fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let package = PathBuf::from(
        args.next()
            .ok_or_else(|| anyhow::anyhow!("package root required"))?,
    );
    let out = PathBuf::from(
        args.next()
            .ok_or_else(|| anyhow::anyhow!("output directory required"))?,
    );
    std::fs::create_dir_all(&out)?;
    let main = Engine::new()?;
    main.set_output_backend(&OutputBackend::from_wire("bridge-pcm"))?;
    main.set_output_device("48000/2")?;
    main.set_output_config(&OutputConfig {
        output: OutputBackend::from_wire("bridge-pcm"),
        device_id: "48000/2".into(),
        ..Default::default()
    })?;
    main.set_volume(0.37)?;
    let source = package.join("dist/audio/atmosphere.ogg");
    anyhow::ensure!(source.is_file());
    anyhow::ensure!(
        main.playback_info()?.output_info.actual_backend == "bridge-pcm",
        "primary probe is not Bridge PCM"
    );
    main.load(&source.to_string_lossy(), 1.)?;
    let main_before = main.playback_info()?;
    anyhow::ensure!(
        main_before.output_info.actual_backend == "bridge-pcm",
        "primary probe is not Bridge PCM"
    );
    let runtime = tokio::runtime::Runtime::new()?;
    let audio = Audio::new(package, OutputMode::Probe).map_err(anyhow::Error::msg)?;
    let mut prefs = RhinePreferences {
        sound: true,
        sound_volume: 0.22,
        bgm: true,
        bgm_volume: 0.18,
        ..Default::default()
    };
    audio.update(&prefs, "idle", true);
    std::thread::sleep(Duration::from_millis(100));
    anyhow::ensure!(!audio.status().unlocked && audio.probe_pcm().is_empty());
    let started = Instant::now();
    audio.unlock();
    let full = wait(&audio, |s| s.bgm_gain >= 0.1799 && s.bgm_position > 0.5)?;
    let fade_in_ms = started.elapsed().as_millis();
    anyhow::ensure!(fade_in_ms >= 650);
    let ambience = audio.probe_pcm();
    anyhow::ensure!(
        ambience.iter().any(|s| s.abs() > 0.00001),
        "decoded ambience is silent"
    );
    wav(&out.join("ambience-fade-in.wav"), &ambience)?;
    let started = Instant::now();
    let silence = audio.before_play();
    audio.update(&prefs, "idle", true);
    runtime.block_on(silence);
    let fade_out_ms = started.elapsed().as_millis();
    anyhow::ensure!(fade_out_ms >= 220);
    anyhow::ensure!(!audio.status().bgm_playing && audio.status().bgm_gain == 0.);
    wav(&out.join("ambience-fade-out.wav"), &audio.probe_pcm())?;
    audio.update(&prefs, "idle", true);
    std::thread::sleep(Duration::from_millis(100));
    anyhow::ensure!(
        !audio.status().bgm_playing,
        "old idle snapshot resumed ambience before play"
    );
    for transport in ["loading", "playing", "paused"] {
        audio.update(&prefs, transport, true);
        std::thread::sleep(Duration::from_millis(70));
        anyhow::ensure!(!audio.status().bgm_playing);
    }
    audio.update(&prefs, "error", true);
    let resumed = wait(&audio, |s| s.bgm_gain >= 0.1799)?;
    anyhow::ensure!(resumed.bgm_position > full.bgm_position);
    audio.update(&prefs, "error", false);
    let hidden = wait(&audio, |s| !s.bgm_playing && s.bgm_gain == 0.)?;
    audio.probe_pcm();
    std::thread::sleep(Duration::from_millis(100));
    anyhow::ensure!(audio.probe_pcm().is_empty());
    prefs.bgm = false;
    audio.update(&prefs, "playing", true);
    let mut cue_results = Vec::new();
    for (name, cue) in [
        ("tick", RhineSoundCue::Tick),
        ("column", RhineSoundCue::Column),
        ("open", RhineSoundCue::Open),
        ("back", RhineSoundCue::Back),
        ("ui-tick", RhineSoundCue::UiTick),
        ("page-open", RhineSoundCue::PageOpen),
    ] {
        audio.ui_sound(cue, 0.65, 1.);
        std::thread::sleep(Duration::from_millis(700));
        let pcm = audio.probe_pcm();
        anyhow::ensure!(!pcm.is_empty());
        let peak = pcm.iter().map(|v| v.abs()).fold(0f32, f32::max);
        anyhow::ensure!(peak > 0.001 && peak < 0.1);
        let left: f32 = pcm.iter().step_by(2).map(|v| v * v).sum();
        let right: f32 = pcm.iter().skip(1).step_by(2).map(|v| v * v).sum();
        anyhow::ensure!(right > 4. * left);
        wav(&out.join(format!("{name}.wav")), &pcm)?;
        cue_results.push(serde_json::json!({"cue":name,"frames":pcm.len()/2,"peak":peak,"rightToLeftPower":right/left}));
    }
    prefs.bgm = true;
    audio.update(&prefs, "idle", true);
    wait(&audio, |s| s.bgm_gain > 0.1)?;
    let pending = audio.before_play();
    let began = Instant::now();
    audio.stop();
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_millis(100), pending)
            .await
            .unwrap();
    });
    let exit = wait(&audio, |s| s.stopped)?;
    anyhow::ensure!(began.elapsed() < Duration::from_secs(2) && !exit.receiver_created);
    let main_after = main.playback_info()?;
    anyhow::ensure!(
        main_before.state == main_after.state
            && main_before.source == main_after.source
            && main_before.position == main_after.position
            && main_before.volume == main_after.volume
            && main_before.queue_revision == main_after.queue_revision,
        "secondary route changed primary engine"
    );
    std::fs::write(
        out.join("result.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"receiverCreated":false,"mainEngineUnchanged":true,"lockedSilent":true,"fadeInMs":fade_in_ms,"fadeOutMs":fade_out_ms,"oldIdleSuppressed":true,"playingLoadingPausedSilent":true,"errorResumed":resumed,"hidden":hidden,"cues":cue_results,"exit":exit,"source":"Twilight-Echo-plugins@08f3719"}),
        )?,
    )?;
    Ok(())
}
