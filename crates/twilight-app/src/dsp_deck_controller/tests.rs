use super::{Controller, edits::edit};
use serde_json::json;
use twilight_core::tae::{ReplayGainMode, dsp::RackState};
use twilight_shell::hifi_dsp::{Action as A, Deck};
#[test]
fn queued_drag_retains_mouse_up_and_does_not_cross_discrete_edits() {
    let mut w = Controller {
        flight: Some(A::Width(0.5)),
        ..Default::default()
    };
    for a in [
        A::Width(0.6),
        A::Width(0.7),
        A::Mode(ReplayGainMode::Album),
        A::Width(0.9),
        A::Width(1.7),
    ] {
        w.push(a)
    }
    assert_eq!(
        w.pending.into_iter().collect::<Vec<_>>(),
        [A::Width(0.7), A::Mode(ReplayGainMode::Album), A::Width(1.7)]
    );
}
#[test]
fn patching_stereo_does_not_zero_per_channel_processing_or_duplicate_the_sign() {
    let graph = json!({"version":3,"enabled":true,"outputStage":{"targetSampleRate":96000},"nodes":[{"id":"tail","type":"vst3Plugin","enabled":false,"params":{"private":"keep"}},
 {"id":"personal-pan","type":"stereoField","params":{"width":1.3,"midGainDb":2,"sideGainDb":-1,"mono":true,"invertLeft":true,"future":{"a":3}}},
 {"id":"six-ch","type":"channelStrip","params":{"channels":[{"gainDb":-2,"delayMs":2.5,"muted":true,"polarity":true},{"gainDb":3,"delayMs":3},{"gainDb":6,"polarityInverted":true}],"layout":"private"}}]});
    let mut r = RackState {
        scene_id: Some("test".into()),
        processing: Default::default(),
        graph: serde_json::from_value(graph).unwrap(),
    };
    let base = r.clone();
    edit(&mut r, &A::InvertLeft(true)).unwrap();
    assert_eq!(r.graph.nodes[1].params["invertLeft"], false);
    assert_eq!(
        r.graph.nodes[2].params["channels"][0]["polarityInverted"],
        true
    );
    for a in [
        A::Balance(-0.31),
        A::Width(1.8),
        A::InvertRight(true),
        A::Reset,
    ] {
        edit(&mut r, &a).unwrap();
    }
    assert!(!Deck::project(&r).stereo_active());
    assert_eq!(r.graph.nodes[0], base.graph.nodes[0]);
    assert_eq!(r.scene_id, base.scene_id);
    assert_eq!(r.graph.output_stage, base.graph.output_stage);
    assert_eq!(r.graph.nodes[1].id, base.graph.nodes[1].id);
    assert_eq!(r.graph.nodes[1].params["future"], json!({"a":3}));
    assert_eq!(r.graph.nodes[2].params["layout"], "private");
    let channels = &r.graph.nodes[2].params["channels"];
    assert_eq!(
        channels[0],
        json!({"gainDb":-2,"delayMs":2.5,"muted":true,"polarityInverted":false})
    );
    assert_eq!(
        channels[1],
        json!({"gainDb":3,"delayMs":3,"polarityInverted":false})
    );
    assert_eq!(channels[2], base.graph.nodes[2].params["channels"][2]);
    assert_eq!(r.processing, base.processing)
}
#[test]
fn classic_controls_create_only_their_node_and_keep_opaque_eq_data() {
    let mut r=RackState{scene_id:None,processing:Default::default(),graph:serde_json::from_value(json!({"version":3,"enabled":true,"nodes":[{"id":"eq","type":"equalizer","params":{"bands":[{"frequency":80,"channelMask":42,"opaque":"custom"}]}}]})).unwrap()};
    let eq = r.graph.nodes[0].params.clone();
    for a in [
        A::Master(false),
        A::Equalizer(true),
        A::Crossfeed(true),
        A::Strength(0.63),
        A::Mode(ReplayGainMode::Loudnorm),
        A::Preamp(1.3),
        A::Clip(false),
        A::SetIr("approved.wav".into()),
        A::SetIr(String::new()),
    ] {
        edit(&mut r, &a).unwrap()
    }
    let d = Deck::project(&r);
    assert!(d.loaded && d.master && d.eq && d.crossfeed);
    assert_eq!(d.strength, 0.63);
    assert_eq!(d.mode, ReplayGainMode::Loudnorm);
    assert_eq!(d.preamp, 1.3);
    assert!(!d.clip && !d.convolver && d.ir.is_empty());
    assert_eq!(r.graph.nodes[0].params, eq);
    assert_eq!(r.graph.nodes.len(), 4);
    let good = r.clone();
    assert!(edit(&mut r, &A::Width(f64::NAN)).is_err());
    assert_eq!(r, good)
}

#[test]
fn ir_choice_decodes_into_the_engine_and_an_invalid_choice_keeps_it_bound() {
    use std::{fs, sync::Arc};
    use twilight_core::{AppCore, AppCorePaths, tae::Engine};
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("response.wav");
    let pcm = 2048u32;
    let mut bytes = Vec::new();
    bytes.extend(b"RIFF");
    bytes.extend((36 + pcm).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(48000u32.to_le_bytes());
    bytes.extend(96000u32.to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(pcm.to_le_bytes());
    bytes.extend(30000i16.to_le_bytes());
    bytes.resize(44 + pcm as usize, 0);
    fs::write(&file, bytes).unwrap();
    let path = file.to_string_lossy().into_owned();
    let engine = Arc::new(Engine::new().unwrap());
    let app = AppCore::bootstrap(
        AppCorePaths::isolated(tmp.path()),
        Some(engine.clone()),
        false,
    )
    .unwrap();
    super::apply(&app, &A::Master(true)).unwrap();
    super::apply(&app, &A::SetIr(path.clone())).unwrap();
    let actual = engine.convolver_info().unwrap();
    assert!(actual.loaded, "{actual:?}");
    assert!(actual.length_frames > 0);
    assert_eq!(actual.channels, 1);
    let invalid = tmp.path().join("broken.wav");
    fs::write(&invalid, b"no audio header").unwrap();
    assert!(super::apply(&app, &A::SetIr(invalid.to_string_lossy().into_owned())).is_err());
    let rack = &app.playback().native().unwrap().dsp;
    assert_eq!(Deck::project(&rack.rack_state()).ir, path);
    super::apply(&app, &A::SetIr(String::new())).unwrap();
    let cleared = Deck::project(&rack.rack_state());
    assert!(!cleared.convolver && cleared.ir.is_empty());
    assert!(!engine.convolver_info().unwrap().active);
}
