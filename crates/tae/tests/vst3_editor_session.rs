use std::path::PathBuf;
use std::time::{Duration, Instant};
use tae::{Vst3CatalogService, Vst3EditorOpenRequest};

const FIXTURE_CLASS_ID: &str = "A1B2C3D4E5F647899ABCDEF012345678";

fn msvc_build_dir() -> PathBuf {
    if let Some(val) = std::env::var_os("TAE_VST3_MSVC_BUILD_DIR") {
        let p = PathBuf::from(val);
        if p.exists() {
            return p;
        }
    }
    PathBuf::from(r"D:\TwilightEchoDependencies\builds\vst3-msvc")
}

#[test]
fn vst3_editor_session_lifecycle_inspect_and_gating() {
    let build_dir = msvc_build_dir();
    let bin_dir = build_dir.join("bin").join("Release");
    let fixture = build_dir.join("tests").join("Vst3EditorFixture.vst3");
    if !bin_dir.join("twilight-vst3-host.exe").is_file()
        || !bin_dir.join("twilight-vst3-scanner.exe").is_file()
        || !fixture.exists()
    {
        panic!(
            "VST3 MSVC binaries/fixture missing under {} (run node scripts/run-vst3-msvc.cjs build && test first)",
            build_dir.display()
        );
    }

    let catalog = Vst3CatalogService::new(vec![bin_dir]);
    catalog.set_allowed_roots(vec![fixture.parent().unwrap().to_path_buf()]);

    // 1. Scan reports has_editor = true for Vst3EditorFixture.
    let scanned = catalog.scan_module(&fixture).expect("scan Vst3EditorFixture");
    assert_eq!(scanned.len(), 1);
    assert_eq!(scanned[0].class_id, FIXTURE_CLASS_ID);
    assert!(scanned[0].has_editor, "fixture must report has_editor = true");
    assert!(scanned[0].parameters.iter().any(|p| p.id == 1));

    // 2. inspect_module_in_host passes valid `--inspect <module-path>` CLI args.
    let inspected = catalog
        .inspect_module_in_host(&fixture, FIXTURE_CLASS_ID)
        .expect("inspect_module_in_host");
    assert_eq!(inspected.get("status").and_then(|v| v.as_str()), Some("loaded"));
    assert_eq!(
        inspected
            .get("firstAudioEffect")
            .and_then(|v| v.get("hasEditor"))
            .and_then(|v| v.as_bool()),
        Some(true)
    );

    // 3. Global disable / per-plugin disable / quarantine block open_editor_session.
    let make_req = || Vst3EditorOpenRequest {
        module_path: fixture.clone(),
        class_id: FIXTURE_CLASS_ID.into(),
        node_id: "vst-test-1".into(),
        sample_rate: 48_000,
        channels: 2,
        parameters_json: Some(r#"{"1":0.25}"#.into()),
        ..Default::default()
    };

    catalog.set_enabled(false);
    assert!(catalog.open_editor_session(make_req()).is_err());
    catalog.set_enabled(true);

    catalog.set_plugin_enabled(FIXTURE_CLASS_ID, false);
    assert!(catalog.open_editor_session(make_req()).is_err());
    catalog.set_plugin_enabled(FIXTURE_CLASS_ID, true);

    catalog.quarantine(FIXTURE_CLASS_ID, "test quarantine");
    assert!(catalog.open_editor_session(make_req()).is_err());
    catalog.unquarantine(FIXTURE_CLASS_ID);

    // 4. Open live out-of-process editor session & verify round-trip events.
    let mut session = catalog
        .open_editor_session(make_req())
        .expect("open_editor_session");
    assert!(session.is_alive());
    assert_ne!(session.child_hwnd_raw(), 0);
    assert_eq!(session.initial_size_physical(), Some((420, 260)));
    assert!(session.can_resize());

    session.notify_host_resized(500, 320).expect("notify_host_resized");

    // Trigger plugin IPlugFrame::resizeView -> take_resize_request().
    session.set_parameter(2, 1.0).expect("trigger resizeView");
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut got_resize = None;
    while Instant::now() < deadline {
        if let Some(sz) = session.take_resize_request() {
            got_resize = Some(sz);
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(got_resize, Some((540, 360)));

    // Trigger plugin IComponentHandler::beginEdit/performEdit/endEdit -> drain_parameter_edits().
    session.set_parameter(3, 1.0).expect("trigger performEdit");
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut got_edit = None;
    while Instant::now() < deadline {
        for edit in session.drain_parameter_edits() {
            if edit.param_id == 1 && !edit.editing {
                got_edit = Some(edit);
            }
        }
        if got_edit.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let edit = got_edit.expect("expected paramChanged for param 1");
    assert!((edit.value - 0.77).abs() < 1e-6);

    session.close();
    assert!(!session.is_alive());

    // 5. Verify Drop also cleans up cleanly without calling close().
    let session2 = catalog
        .open_editor_session(make_req())
        .expect("open_editor_session 2");
    assert!(session2.is_alive());
    drop(session2);
}
