#![cfg(feature = "full")]
use std::sync::Arc;
use twilight_app::playback_settings::{apply, read};
use twilight_core::{
    AppCore, AppCorePaths,
    tae::{ChannelRouting, Engine, OutputBackend},
};
use twilight_ui::workspaces::settings_workspace::PlaybackSettingsCommand as C;

fn isolated(path: &std::path::Path) -> Arc<AppCore> {
    let app = AppCore::bootstrap(AppCorePaths::isolated(path), None, false).unwrap();
    app.update_settings(|s| {
        s.watch_library = false;
        s.audio_output = OutputBackend::from_wire("bridge-pcm");
        s.audio_device = "48000/2".into();
        s.audio_output_config
            .device_parameters
            .insert("asioOutputChannelStart".into(), serde_json::json!(6));
    })
    .unwrap();
    app.attach_native_engine(Arc::new(Engine::new().unwrap()))
        .unwrap();
    // Negotiated Bridge endpoints are not hardware inventory entries. Commit the isolated
    // route explicitly after bootstrap's disconnected-device check.
    app.playback().edit_output_parameter(app.settings(),twilight_core::playback::OutputChange::BufferFrames(0)).unwrap();
    assert_eq!(
        app.playback()
            .native()
            .unwrap()
            .engine
            .playback_info()
            .unwrap()
            .output_info
            .actual_backend,
        "bridge-pcm"
    );
    app
}

#[test]
fn continuity_reroute_preserves_a_paused_track_and_position_without_a_sound_device() {
    let dir=tempfile::tempdir().unwrap();let app=isolated(dir.path());
    let file=dir.path().join("isolated.wav");
    let rate=48000u32;let bytes=rate*4*6;
    let mut wav=b"RIFF".to_vec();wav.extend((bytes+36).to_le_bytes());wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());wav.extend(1u16.to_le_bytes());wav.extend(2u16.to_le_bytes());
    wav.extend(rate.to_le_bytes());wav.extend((rate*4).to_le_bytes());wav.extend(4u16.to_le_bytes());wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");wav.extend(bytes.to_le_bytes());wav.resize(bytes as usize+44,0);
    std::fs::write(&file,wav).unwrap();
    let engine=&app.playback().native().unwrap().engine;
    engine.play(file.to_str().unwrap(),2.).unwrap();engine.pause().unwrap();
    let before=engine.playback_info().unwrap();assert_eq!(before.output_info.actual_backend,"bridge-pcm");
    select(&app,"playbackPolicy","continuity-first");select(&app,"continuitySampleRate","96000");
    let after=engine.playback_info().unwrap();
    assert_eq!(after.state,twilight_core::tae::PlaybackState::Paused);assert_eq!(after.source,before.source);
    assert!((after.position-before.position).abs()<0.05,"{} -> {}",before.position,after.position);
    assert_eq!(after.output_info.actual_backend,"bridge-pcm");engine.stop().unwrap();
}
fn select(app: &AppCore, key: &str, value: &str) {
    apply(app, &C::Select(key.into(), value.into())).unwrap();
}

#[test]
fn master_and_direct_bypass_preserve_the_saved_fade_without_running_it() {
    let dir=tempfile::tempdir().unwrap();let app=isolated(dir.path());
    apply(&app,&C::CrossfadeSeconds(4.25)).unwrap();
    let native=app.playback().native().unwrap();
    assert_eq!(native.engine.playback_info().unwrap().crossfade_seconds,0.);
    assert_eq!(app.settings().snapshot().audio_processing.crossfade_seconds,4.25);
    let base=native.dsp.rack_state();let mut enabled=base.clone();
    enabled.processing.dsp_enabled=true;enabled.processing.direct_mode=false;enabled.graph.bypass_all=false;
    app.save_dsp_rack(&base,enabled).unwrap();
    assert_eq!(native.engine.playback_info().unwrap().crossfade_seconds,4.25);
    for direct in [false,true] {
        let base=native.dsp.rack_state();let mut disabled=base.clone();
        disabled.processing.dsp_enabled=false;disabled.processing.direct_mode=direct;
        app.save_dsp_rack(&base,disabled).unwrap();
        assert_eq!(native.engine.playback_info().unwrap().crossfade_seconds,0.);
        assert_eq!(app.settings().snapshot().audio_processing.crossfade_seconds,4.25);
    }
}

#[test]
fn transition_controls_commit_real_dsp_revisions_and_restore_on_write_failure() {
    let dir = tempfile::tempdir().unwrap();
    let app = isolated(dir.path());
    let native = app.playback().native().unwrap();
    let before = native.dsp.rack_state();
    apply(&app, &C::Gapless(false)).unwrap();
    apply(&app, &C::CrossfadeSeconds(4.5)).unwrap();
    select(&app, "crossfadeCurve", "equal-power");
    select(&app, "crossfadeContent", "all");
    let (rack, ack) = native.dsp.confirmed_rack().unwrap();
    assert!(!rack.processing.gapless);
    assert_eq!(rack.processing.crossfade_seconds, 4.5);
    assert_eq!(rack.processing.crossfade_curve, "equal-power");
    assert_eq!(rack.processing.crossfade_content, "all");
    assert_eq!(rack.graph, before.graph);
    assert!(ack.revision > 0);
    assert_eq!(app.settings().snapshot().audio_processing, rack.processing);
    assert!(apply(&app, &C::CrossfadeSeconds(f64::NAN)).is_err());
    assert!(apply(&app, &C::Select("crossfadeCurve".into(), "invalid".into())).is_err());
    let blocker = app.paths().settings_path.with_extension("json.tmp");
    std::fs::create_dir(&blocker).unwrap();
    assert!(apply(&app, &C::Gapless(true)).is_err());
    assert_eq!(native.dsp.confirmed_rack().unwrap().0, rack);
    assert_eq!(app.settings().snapshot().audio_processing, rack.processing);
    std::fs::remove_dir(blocker).unwrap();
    apply(&app, &C::Gapless(true)).unwrap();
    let values = read(&app).unwrap().transitions;
    assert!(values.gapless);
    assert_eq!(values.crossfade_seconds, 4.5);
    app.prepare_shutdown().unwrap();
    drop(app);
    let restored = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();
    assert_eq!(
        read(&restored).unwrap().transitions.crossfade_curve,
        "equal-power"
    );
}

#[test]
fn continuity_policy_requires_engine_acceptance_preserves_fields_and_rolls_back() {
    let dir = tempfile::tempdir().unwrap();
    let app = isolated(dir.path());
    select(&app, "playbackPolicy", "continuity-first");
    select(&app, "continuitySampleRate", "96000");
    let previous = app.settings().snapshot().audio_output_config;
    assert_eq!(previous.device_parameters["asioOutputChannelStart"], 6);
    let blocker = app.paths().settings_path.with_extension("json.tmp");
    std::fs::create_dir(&blocker).unwrap();
    assert!(
        apply(
            &app,
            &C::Select("continuitySampleRate".into(), "44100".into())
        )
        .is_err()
    );
    assert_eq!(app.settings().snapshot().audio_output_config, previous);
    assert_eq!(
        app.playback()
            .native()
            .unwrap()
            .router
            .committed_config()
            .device_parameters["continuitySampleRate"],
        96000
    );
    std::fs::remove_dir(blocker).unwrap();
    select(&app, "continuitySampleRate", "44100");
    assert!(
        apply(
            &app,
            &C::Select("continuitySampleRate".into(), "192000".into())
        )
        .is_err()
    );
    assert!(apply(&app, &C::Select("playbackPolicy".into(), "invalid".into())).is_err());
    // The native continuity policy requires automatic routing; rejection must retain the last receipt.
    assert!(
        app.playback()
            .edit_output_parameter(
                app.settings(),
                twilight_core::playback::OutputChange::Routing(ChannelRouting::Stereo)
            )
            .is_err()
    );
    assert_eq!(
        app.settings().snapshot().audio_output_config.routing_mode,
        ChannelRouting::Auto
    );
    let model = read(&app).unwrap();
    assert_eq!(model.transitions.playback_policy, "continuity-first");
    assert_eq!(model.transitions.continuity_sample_rate, 44100);
    let info = app
        .playback()
        .native()
        .unwrap()
        .engine
        .playback_info()
        .unwrap();
    assert_eq!(info.output_info.actual_backend, "bridge-pcm");
    assert_eq!(info.state, twilight_core::tae::PlaybackState::Stopped);
}

#[test]
fn automix_and_stems_commands_persist_project_live_snapshot_and_handle_rejections() {
    use twilight_app::playback_settings::{project, project_runtime};
    use twilight_core::playback::AutoMixUiSnapshot;
    use twilight_core::tae::types::AutoMixMode;

    let dir = tempfile::tempdir().unwrap();
    let app = isolated(dir.path());

    // Default projection includes AutoMix snapshot + localized copy keys.
    let initial = read(&app).unwrap();
    let initial_snap: AutoMixUiSnapshot = serde_json::from_str(
        initial
            .recovery
            .copy
            .get("automix.snapshot")
            .expect("automix.snapshot key"),
    )
    .unwrap();
    assert_eq!(initial_snap.mode, AutoMixMode::Off);
    assert_eq!(initial_snap.stem_mode, "auto");
    assert_eq!(initial_snap.stem_device, "auto");
    assert_eq!(initial_snap.stem_cache_mib, 512);
    assert_eq!(initial_snap.capabilities.status, "missing");
    assert!(!initial.recovery.copy["automix.djNotice.title"].is_empty());

    // Switch AutoMix mode natural -> dj -> off, verifying native engine & projection.
    select(&app, "autoMixMode", "natural");
    let after_nat = read(&app).unwrap();
    let nat_snap: AutoMixUiSnapshot =
        serde_json::from_str(&after_nat.recovery.copy["automix.snapshot"]).unwrap();
    assert_eq!(nat_snap.mode, AutoMixMode::SmartTransition);
    assert_eq!(
        app.playback()
            .native()
            .unwrap()
            .engine
            .playback_info()
            .unwrap()
            .auto_mix_mode,
        "natural"
    );

    select(&app, "autoMixMode", "dj");
    assert_eq!(
        app.playback()
            .native()
            .unwrap()
            .engine
            .playback_info()
            .unwrap()
            .auto_mix_mode,
        "dj"
    );

    // Invalid AutoMix mode is rejected and preserves persisted DJ mode + native state.
    assert!(apply(&app, &C::Select("autoMixMode".into(), "bogus".into())).is_err());
    assert_eq!(app.settings().snapshot().auto_mix_mode, AutoMixMode::AiDJ);

    // Disk write failure rolls back engine AutoMix mode cleanly.
    let blocker = app.paths().settings_path.with_extension("json.tmp");
    std::fs::create_dir(&blocker).unwrap();
    assert!(apply(&app, &C::Select("autoMixMode".into(), "off".into())).is_err());
    assert_eq!(app.settings().snapshot().auto_mix_mode, AutoMixMode::AiDJ);
    assert_eq!(
        app.playback()
            .native()
            .unwrap()
            .engine
            .playback_info()
            .unwrap()
            .auto_mix_mode,
        "dj"
    );
    std::fs::remove_dir(blocker).unwrap();

    // Stem mode, device, cache capacity, probe, and clear cache roundtrip.
    select(&app, "autoMixStemMode", "off");
    select(&app, "autoMixStemDevice", "cpu");
    select(&app, "autoMixStemCacheMiB", "1024");
    assert!(apply(&app, &C::Select("autoMixStemMode".into(), "bad".into())).is_err());
    assert!(apply(&app, &C::Select("autoMixStemDevice".into(), "tpu".into())).is_err());
    assert!(apply(&app, &C::Select("autoMixStemCacheMiB".into(), "128".into())).is_err());
    select(&app, "autoMixStemProbe", "");

    let cache_dir = app
        .paths()
        .playback_session_path
        .with_file_name("automix-stems-v2");
    std::fs::create_dir_all(&cache_dir).unwrap();
    std::fs::write(cache_dir.join("sample.npy"), vec![1u8; 32]).unwrap();
    let with_cache = read(&app).unwrap();
    let cache_snap: AutoMixUiSnapshot =
        serde_json::from_str(&with_cache.recovery.copy["automix.snapshot"]).unwrap();
    assert!(cache_snap.stem_cache_bytes >= 32);
    select(&app, "autoMixStemCacheClear", "");
    let cleared = read(&app).unwrap();
    let cleared_snap: AutoMixUiSnapshot =
        serde_json::from_str(&cleared.recovery.copy["automix.snapshot"]).unwrap();
    assert_eq!(cleared_snap.stem_cache_bytes, 0);

    // project_runtime updates live AutoMix status fields on telemetry tick without clobbering active preparing overlay.
    let mut model = twilight_ui::workspaces::settings_workspace::PlaybackSettingsModel::default();
    project(&app, &mut model);
    let mut live_info = app
        .playback()
        .native()
        .unwrap()
        .engine
        .playback_info()
        .unwrap();
    live_info.auto_mix_mode = "dj".into();
    live_info.auto_mix_state = "degraded".into();
    live_info.auto_mix_reason = "new_preparation".into();
    if let Ok(mut prep_snap) = serde_json::from_str::<AutoMixUiSnapshot>(&model.recovery.copy["automix.snapshot"]) {
        prep_snap.phase = "preparing".into();
        prep_snap.reason = String::new();
        model.recovery.copy.insert("automix.snapshot".into(), serde_json::to_string(&prep_snap).unwrap());
    }
    project_runtime(&live_info, &mut model);
    let prep_kept: AutoMixUiSnapshot =
        serde_json::from_str(&model.recovery.copy["automix.snapshot"]).unwrap();
    assert_eq!(prep_kept.phase, "preparing");

    live_info.auto_mix_state = "ready".into();
    live_info.auto_mix_reason.clear();
    live_info.auto_mix_strategy = "beat-aligned".into();
    live_info.auto_mix_duration_seconds = 6.5;
    live_info.auto_mix_stem_enhanced = true;
    project_runtime(&live_info, &mut model);
    let live_snap: AutoMixUiSnapshot =
        serde_json::from_str(&model.recovery.copy["automix.snapshot"]).unwrap();
    assert_eq!(live_snap.phase, "ready");
    assert_eq!(live_snap.strategy, "beat-aligned");
    assert!(model.recovery.copy["automix.statusText"].contains("6.5s"));
}

/// Unlike a config readback, opposite-channel inputs tell us if and how PCM actually overlapped.
#[test]
fn requested_crossfade_curve_reaches_the_decoded_pcm_and_live_policy_keeps_the_boundary_clean(){
    use twilight_core::twilight_db::{library::{TrackInput,upsert_tracks},queue::QueueInsertItem};
    use twilight_core::PlaybackOrderMode;
    let dir=tempfile::tempdir().unwrap();let app=isolated(dir.path());let native=app.playback().native().unwrap();
    let base=native.dsp.rack_state();let mut enabled=base.clone();enabled.processing.dsp_enabled=true;enabled.processing.direct_mode=false;enabled.graph.bypass_all=false;
    app.save_dsp_rack(&base,enabled).unwrap();apply(&app,&C::Gapless(true)).unwrap();apply(&app,&C::CrossfadeSeconds(1.)).unwrap();
    let mut items=Vec::new();
    for channel in 0..2{
        let title=format!("deck-{channel}");let file=dir.path().join(format!("{title}.wav"));let len=3*48000u32*4;
        let mut data=b"RIFF".to_vec();data.extend((36+len).to_le_bytes());data.extend(b"WAVEfmt ");data.extend(16_u32.to_le_bytes());data.extend(1_u16.to_le_bytes());data.extend(2_u16.to_le_bytes());data.extend(48000_u32.to_le_bytes());data.extend(192000_u32.to_le_bytes());data.extend(4_u16.to_le_bytes());data.extend(16_u16.to_le_bytes());data.extend(b"data");data.extend(len.to_le_bytes());
        let mut frame=[0u8;4];frame[channel*2..channel*2+2].copy_from_slice(&8192_i16.to_le_bytes());for _ in 0..len/4{data.extend(frame);}
        std::fs::write(&file,data).unwrap();upsert_tracks(app.db(),&[TrackInput{id:title.clone(),file_key:title.clone(),title:title.clone(),file_path:file.to_string_lossy().into_owned(),source:"local".into(),duration:3.,sample_rate:Some(48000),channels:Some(2),bits_per_sample:Some(16),codec:"WAV".into(),..Default::default()}]).unwrap();items.push(QueueInsertItem{track_id:title,snapshot_json:None});
    }
    for (curve,content,expected_mid) in [("linear","all",Some(0.5)),("equal-power","all",Some(std::f32::consts::FRAC_1_SQRT_2)),("linear","live",None)]{
        select(&app,"crossfadeCurve",curve);select(&app,"crossfadeContent",content);
        app.playback().load_tracks(&items,0,PlaybackOrderMode::Sequential,"transition-verification",true).unwrap();
        let info=native.engine.playback_info().unwrap();assert_eq!(info.output_info.actual_backend,"bridge-pcm");
        let mut overlap=0;let mut max_left=0f32;let mut equal=(f32::INFINITY,0f32);let mut has_right=false;let mut blocked=false;
        for _ in 0..800{
            if let Some(p)=native.engine.pull_bridge_pcm_timeline(1024,2,16384).unwrap(){
                for frame in p.pcm_samples.chunks_exact(2){let l=frame[0].abs();let r=frame[1].abs();max_left=max_left.max(l);has_right|=r>0.08;
                    if l>0.005&&r>0.005{overlap+=1;if (l-r).abs()<equal.0{equal=((l-r).abs(),(l+r)*0.5);}}
                }
            }
            let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
            app.playback().tick(now).unwrap();let i=native.engine.playback_info().unwrap();assert_eq!(i.output_info.actual_backend,"bridge-pcm");blocked|=i.crossfade_blocked_reason=="live";
            if has_right&&i.source.ends_with("deck-1.wav"){break}std::thread::sleep(std::time::Duration::from_millis(3));
        }
        assert!(has_right);if let Some(target)=expected_mid{assert!(overlap>30000,"{curve}: only {overlap} mixed PCM frames");assert!((equal.1/max_left-target).abs()<0.03,"{curve}: midpoint {}, expected {target}",equal.1/max_left);}else{assert_eq!(overlap,0);assert!(blocked);}
        eprintln!("curve={curve} content={content} actual mixed frames={overlap}, sampled equal-gain ratio {:.4}",equal.1/max_left);app.playback().stop().unwrap();
    }
    app.shutdown().unwrap();
}
