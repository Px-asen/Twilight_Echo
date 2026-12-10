use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use twilight_app::debug_session_controller::DebugSessionHost;
use twilight_core::debug_session::DebugSessionState;
use twilight_core::telemetry::{
    TelemetryClient, TelemetryClientOptions, TelemetryTransport,
};
use twilight_win32::crash_capture::{clear_in_process_capture, configure_debug_env};

#[test]
fn debug_session_host_lifecycle_ui_status_and_crash_capture_state() {
    let dir = tempfile::tempdir().expect("tempdir");
    let data_dir = dir.path();

    let host = DebugSessionHost::boot(data_dir);
    assert!(host.current().is_none());
    assert!(host.notice_snapshot().is_none());

    let ui_status_path = data_dir
        .join("logs")
        .join("debug-sessions")
        .join("ui-status.json");
    assert!(ui_status_path.is_file(), "boot writes compact ui-status.json");
    let initial_ui: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&ui_status_path).unwrap()).unwrap();
    assert_eq!(initial_ui["telemetryEnabled"], true);
    assert!(initial_ui["debug"].is_null());

    // Start non-crash-capture session -> immediately Active + visible in Notice + ui-status.json.
    let s1 = host
        .start_session(false, None)
        .expect("start normal debug session");
    assert_eq!(s1.state, DebugSessionState::Active);
    assert_eq!(
        std::env::var("TWILIGHT_DEBUG_SESSION_ID").ok().as_deref(),
        Some(s1.id.as_str())
    );
    assert!(
        std::env::var("TWILIGHT_DEBUG_CRASHES").is_err(),
        "non-crash session should not set TWILIGHT_DEBUG_CRASHES"
    );

    host.mark_problem("audio glitch at 01:23");
    host.collect_evidence(None);
    assert!(
        PathBuf::from(&s1.directory)
            .join("windows")
            .join("application-errors.json")
            .is_file()
    );

    let snap = host.notice_snapshot().expect("notice visible when active");
    assert_eq!(snap.id, s1.id);
    assert_eq!(snap.state, DebugSessionState::Active);

    let active_ui: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&ui_status_path).unwrap()).unwrap();
    assert_eq!(active_ui["debug"]["id"], s1.id);
    assert_eq!(active_ui["debug"]["state"], "active");

    let stopped = host.stop_session().expect("stop normal session");
    assert_eq!(stopped.state, DebugSessionState::Ended);
    assert!(host.notice_snapshot().is_none());

    // Start crash-capture session -> RestartRequired -> simulated reboot -> Active + attach-<pid>.json -> stop -> Stopping -> queue_export -> reboot -> Ended.
    let s2 = host
        .start_session(true, None)
        .expect("start crash capture session");
    assert_eq!(s2.state, DebugSessionState::RestartRequired);
    let restart_notice = host
        .notice_snapshot()
        .expect("notice visible when RestartRequired");
    assert_eq!(restart_notice.state, DebugSessionState::RestartRequired);

    let rebooted = DebugSessionHost::boot(data_dir);
    let active2 = rebooted.current().expect("boot transitions RestartRequired -> Active");
    assert_eq!(active2.id, s2.id);
    assert_eq!(active2.state, DebugSessionState::Active);
    assert_eq!(
        std::env::var("TWILIGHT_DEBUG_CRASHES").ok().as_deref(),
        Some("1")
    );
    let attach_file = PathBuf::from(&active2.directory)
        .join("crashes")
        .join(format!("attach-{}.json", std::process::id()));
    assert!(attach_file.is_file(), "reboot into crash capture writes attach-<pid>.json");

    let stopping = rebooted.stop_session().expect("stop crash capture");
    assert_eq!(stopping.state, DebugSessionState::Stopping);
    let export_dest = dir.path().join("post-reboot-debug.zip");
    rebooted
        .queue_export(&export_dest, true)
        .expect("queue export");

    let rebooted2 = DebugSessionHost::boot(data_dir);
    let ended2 = rebooted2.current().expect("boot transitions Stopping -> Ended");
    assert_eq!(ended2.state, DebugSessionState::Ended);
    assert_eq!(
        ended2.pending_export.as_ref().map(|p| p.destination.as_str()),
        Some(export_dest.to_string_lossy().as_ref())
    );
    rebooted2.export_result(None);
    assert!(rebooted2.current().unwrap().pending_export.is_none());

    // Clean global process hooks/env vars for sibling tests in same binary.
    clear_in_process_capture();
    configure_debug_env(None, None, false);
}

#[tokio::test]
async fn telemetry_http_post_delivers_real_batch_over_localhost_when_enabled() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let addr = listener.local_addr().unwrap();
    let endpoint = format!("http://{addr}/v1/events");

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let n = socket.read(&mut chunk).await.unwrap();
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            let text = String::from_utf8_lossy(&buf);
            if let Some(split) = text.find("\r\n\r\n") {
                let headers = &text[..split];
                let content_len = headers
                    .lines()
                    .find_map(|l| {
                        let lower = l.to_ascii_lowercase();
                        lower
                            .strip_prefix("content-length:")
                            .and_then(|v| v.trim().parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                if buf.len() >= split + 4 + content_len {
                    break;
                }
            }
        }
        let _ = socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .await;
        String::from_utf8_lossy(&buf).into_owned()
    });

    let dir = tempfile::tempdir().expect("tempdir");
    let transport: TelemetryTransport = Arc::new(|url, body, timeout| {
        Box::pin(async move { twilight_win32::telemetry_http_post(&url, &body, timeout).await })
    });
    let mut opts = TelemetryClientOptions::desktop_default(
        dir.path().to_path_buf(),
        true,
        Some(transport),
    );
    opts.endpoint_url = endpoint;
    opts.request_timeout = Duration::from_secs(5);

    let client = TelemetryClient::new(opts);
    assert!(client.start());
    assert!(client.end_session().await);

    let raw_req = server.await.expect("server join");
    let body = raw_req
        .split_once("\r\n\r\n")
        .map(|(_, b)| b)
        .unwrap_or_default();
    let parsed: serde_json::Value = serde_json::from_str(body).expect("json body");
    assert_eq!(parsed["schemaVersion"], 1);
    assert_eq!(parsed["events"][0]["type"], "app_start");
    assert_eq!(parsed["events"][1]["type"], "session_summary");
}
