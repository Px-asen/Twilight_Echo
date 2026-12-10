use std::fs::{self, File};
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use serde_json::{Value, json};
use twilight_core::audio_diagnostics::{redact, redact_with_options};
use twilight_core::debug_session::{
    DebugSessionController, DebugSessionState, write_debug_bundle,
};
use twilight_core::telemetry::{
    DEFAULT_MAX_QUEUED_EVENTS, MAX_SEGMENT_SECONDS, TelemetryBatchRequest, TelemetryClient,
    TelemetryClientOptions, TelemetryEventType, TelemetryTransport, is_allowed_telemetry_endpoint,
    is_telemetry_id,
};

#[test]
fn debug_session_preserves_local_paths_redacts_secrets_and_gates_dumps() {
    let dir = tempfile::tempdir().expect("tempdir");
    let data_dir = dir.path().join("userdata");
    let root = data_dir.join("logs").join("debug-sessions");
    fs::create_dir_all(&data_dir).unwrap();

    // Verify `redact` strips local paths while `redact_with_options(..., true)` keeps them.
    let sample = json!({
        "audioPath": "C:\\Users\\Alice\\Music\\Track.flac",
        "token": "Bearer secret-jwt-123",
        "cookie": "MUSIC_U=deadbeef",
        "remoteUrl": "https://user:pass@api.example.com/v1/stream?token=xyz",
        "exceptionAddress": "0x7ff912340010",
    });
    let strict = redact(sample.clone(), "");
    assert_eq!(strict["audioPath"], "[redacted-path]");
    assert_eq!(strict["token"], "[redacted]");
    assert_eq!(strict["cookie"], "[redacted]");
    assert_eq!(strict["remoteUrl"], "[redacted-url]");

    let debug_view = redact_with_options(sample, "", true);
    assert_eq!(debug_view["audioPath"], "C:\\Users\\Alice\\Music\\Track.flac");
    assert_eq!(debug_view["exceptionAddress"], "0x7ff912340010");
    assert_eq!(debug_view["token"], "[redacted]");
    assert_eq!(debug_view["cookie"], "[redacted]");
    assert_eq!(debug_view["remoteUrl"], "[redacted-url]");

    let mut ctrl = DebugSessionController::new(&root);
    let session = ctrl.start(true).expect("start crash-capture session");
    assert_eq!(session.state, DebugSessionState::RestartRequired);

    // Simulate restart into Active session.
    let mut active_ctrl = DebugSessionController::new(&root);
    let active = active_ctrl.boot().expect("boot active session");
    assert_eq!(active.state, DebugSessionState::Active);

    active_ctrl.record_event(
        "audio",
        "problem.marked",
        "warn",
        json!({
            "note": "Dropout on D:\\HiRes\\Sym.dsf",
            "accessToken": "secret-access-token",
        }),
    );
    active_ctrl
        .write_attachment(
            "directories.json",
            json!({
                "logs": data_dir.join("logs").to_string_lossy(),
                "password": "my-secret-password",
            }),
            true,
        )
        .expect("write directories");
    active_ctrl
        .write_attachment(
            "processes/audio-host.json",
            json!({
                "role": "twilight-audio-host",
                "processId": 8842,
                "alive": true,
                "captureState": "active",
                "snapshot": { "collectedAt": "2026-11-27T04:00:00.000Z" }
            }),
            true,
        )
        .expect("write audio-host");

    let crashes_dir = PathBuf::from(&active.directory).join("crashes");
    fs::create_dir_all(&crashes_dir).unwrap();
    fs::write(crashes_dir.join("crash-1-100.dmp"), b"MDMP_FAKE_PAYLOAD").unwrap();
    active_ctrl.maintain();

    let stopped = active_ctrl.stop().expect("stop into Stopping");
    assert_eq!(stopped.state, DebugSessionState::Stopping);
    let zip_with_dumps = dir.path().join("with-dumps.zip");
    active_ctrl
        .queue_export(&zip_with_dumps, true)
        .expect("queue export");

    let mut ended_ctrl = DebugSessionController::new(&root);
    let ended = ended_ctrl.boot().expect("boot into Ended");
    assert_eq!(ended.state, DebugSessionState::Ended);
    assert_eq!(
        ended.pending_export.as_ref().map(|p| p.include_crashes),
        Some(true)
    );

    // Export WITHOUT dumps (`include_crashes = false`).
    let zip_without_dumps = dir.path().join("without-dumps.zip");
    let attachments_no_dumps = ended_ctrl
        .attachments_for(&ended.id, false)
        .expect("attachments without dumps");
    assert!(
        !attachments_no_dumps
            .iter()
            .any(|(_, name)| name.ends_with(".dmp")),
        "include_crashes=false must omit .dmp attachments"
    );
    write_debug_bundle(
        &data_dir,
        &ended,
        &attachments_no_dumps,
        &json!({ "debug": ended }),
        &zip_without_dumps,
        vec![json!({ "name": "core", "status": "ok", "durationMs": 2, "data": { "ok": true } })],
    )
    .expect("export without dumps");

    // Export WITH dumps (`include_crashes = true`).
    let attachments_with_dumps = ended_ctrl
        .attachments_for(&ended.id, true)
        .expect("attachments with dumps");
    assert!(
        attachments_with_dumps
            .iter()
            .any(|(_, name)| name == "debug/crashes/crash-1-100.dmp")
    );
    let manifest = write_debug_bundle(
        &data_dir,
        &ended,
        &attachments_with_dumps,
        &json!({ "debug": ended }),
        &zip_with_dumps,
        vec![json!({ "name": "core", "status": "ok", "durationMs": 2, "data": { "ok": true } })],
    )
    .expect("export with dumps");
    assert_eq!(manifest["privacy"]["fullPathsCaptured"], true);
    assert_eq!(manifest["privacy"]["crashDumpsIncluded"], true);
    assert_eq!(
        manifest["privacy"]["credentialsCaptured"],
        "possible-in-crash-dumps"
    );

    let archive_file = File::open(&zip_with_dumps).expect("open zip");
    let mut zip = zip::ZipArchive::new(archive_file).expect("read zip");
    let mut has_dump = false;
    let mut readme_text = String::new();
    let mut timeline_text = String::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).unwrap();
        let name = entry.name().to_string();
        if name == "debug/crashes/crash-1-100.dmp" {
            has_dump = true;
        } else if name == "README.md" {
            entry.read_to_string(&mut readme_text).unwrap();
        } else if name == "timeline.jsonl" {
            entry.read_to_string(&mut timeline_text).unwrap();
        }
    }
    assert!(has_dump, "ZIP must include .dmp when include_crashes=true");
    assert!(readme_text.contains("twilight-audio-host"));
    assert!(timeline_text.contains("D:\\\\HiRes\\\\Sym.dsf") || timeline_text.contains("D:\\HiRes\\Sym.dsf"));
    assert!(!timeline_text.contains("secret-access-token"));
}

#[tokio::test]
async fn telemetry_client_enforces_endpoint_scheme_clamp_and_queue_bounds() {
    assert!(is_allowed_telemetry_endpoint("https://telemetry.aaapi.fun/v1/events"));
    assert!(is_allowed_telemetry_endpoint("http://127.0.0.1:4318/v1/events"));
    assert!(is_allowed_telemetry_endpoint("http://localhost:4318/v1/events"));
    assert!(!is_allowed_telemetry_endpoint("http://example.com/v1/events"));
    assert!(!is_allowed_telemetry_endpoint("ftp://127.0.0.1/events"));

    let dir = tempfile::tempdir().expect("tempdir");
    let clock = Arc::new(AtomicI64::new(1_000_000));
    let clock_ref = clock.clone();
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_ref = calls.clone();
    let sent: Arc<Mutex<Vec<TelemetryBatchRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let sent_ref = sent.clone();

    let transport: TelemetryTransport = Arc::new(move |_url, body, _timeout| {
        let calls = calls_ref.clone();
        let sent = sent_ref.clone();
        Box::pin(async move {
            calls.fetch_add(1, Ordering::Relaxed);
            let batch: TelemetryBatchRequest =
                serde_json::from_str(&body).map_err(|e| e.to_string())?;
            sent.lock().push(batch);
            Ok(())
        })
    });

    // 1. Insecure remote http:// endpoint is rejected and never posts.
    let mut bad_opts =
        TelemetryClientOptions::desktop_default(dir.path().join("bad"), true, Some(transport.clone()));
    bad_opts.endpoint_url = "http://remote.insecure.example/v1/events".into();
    let bad_client = TelemetryClient::new(bad_opts);
    assert!(bad_client.start());
    assert!(!bad_client.flush().await);
    assert_eq!(calls.load(Ordering::Relaxed), 0);

    // 2. Runtime enable/disable + MAX_SEGMENT_SECONDS clamp + queue cap at 120.
    let mut opts =
        TelemetryClientOptions::desktop_default(dir.path().join("ok"), false, Some(transport));
    opts.endpoint_url = "http://127.0.0.1:9999/v1/events".into();
    opts.now_ms = Arc::new(move || clock_ref.load(Ordering::Relaxed));
    let client = TelemetryClient::new(opts);

    assert!(!client.start());
    client.observe_playback(true);
    clock.fetch_add(100_000, Ordering::Relaxed);
    assert!(!client.checkpoint());
    assert_eq!(client.listening_seconds(), 0.0);

    // Enable at runtime -> starts app_start and tracks bounded segment.
    client.set_enabled(true);
    assert!(is_telemetry_id(client.install_id()));
    assert!(is_telemetry_id(client.session_id()));
    assert_eq!(client.queued_event_count(), 1);

    client.observe_playback(true);
    // Simulate 10 hours elapsed (> MAX_SEGMENT_SECONDS = 8h).
    clock.fetch_add(10 * 3600 * 1000, Ordering::Relaxed);
    assert!(client.checkpoint());
    assert!((client.listening_seconds() - MAX_SEGMENT_SECONDS).abs() < 1e-6);

    // Enqueue > DEFAULT_MAX_QUEUED_EVENTS checkpoints to verify cap at 120.
    for _ in 0..(DEFAULT_MAX_QUEUED_EVENTS + 15) {
        client.observe_playback(true);
        clock.fetch_add(2_000, Ordering::Relaxed);
        let _ = client.checkpoint();
    }
    assert_eq!(client.queued_event_count(), DEFAULT_MAX_QUEUED_EVENTS);

    // Disabling immediately clears open segment and blocks flush.
    client.observe_playback(true);
    clock.fetch_add(10_000, Ordering::Relaxed);
    client.set_enabled(false);
    assert!(!client.flush().await);
    assert_eq!(calls.load(Ordering::Relaxed), 0);

    // Re-enabling allows end_session() + flush() to deliver queued events without PII.
    client.set_enabled(true);
    assert!(client.end_session().await);
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert_eq!(client.queued_event_count(), 0);
    let batches = sent.lock();
    assert_eq!(batches.len(), 1);
    assert!(batches[0]
        .events
        .iter()
        .any(|e| e.event_type == TelemetryEventType::SessionSummary));
    for ev in &batches[0].events {
        let json = serde_json::to_string(ev).unwrap();
        assert!(!json.contains("title") && !json.contains("artist") && !json.contains("path"));
    }
}
