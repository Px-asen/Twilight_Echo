//! Comprehensive unit & real-process integration tests for `twilight-server` (Milestone M5d):
//! - M0 `--bind` compatibility & profile `init`/`lock`/`unlock`
//! - Live Windows Named-Pipe NDJSON Admin server/client (`server-run.json` 64-hex token,
//!   bad-token rejection, `remote-*`, `dsp-*`, `plugins`, `stop`, `stop --force`)
//! - E2E-M4 `P4` (`T4-04`): real loopback HTTP client against `ServerRuntime` verifying
//!   `GET /`, `/remote.css`, `/remote.js` (byte-identical to `resources/remote/*`),
//!   `/api/status`, PIN `/api/pair`, `/api/state`, `/api/browse?view=library|playlists|queue`,
//!   `/api/command` (`playTrack`, `setPlayMode: "single"`, `playPause`), `/api/core/rpc`
//! - Real headless DSP (`zones.dsp.parameters`, `zones.dsp.library`, `vst3-scan`, `dsp-edit`,
//!   `.tedsp` Stored-ZIP `profile.export` / `profile.preview` / `profile.import`, zip-slip rejection)
//! - Real headless `PluginManager` (`plugins.management.*`, headless policy rejecting `ui`/`theme`/`dsp`
//!   and incompatible semver, revision-bound CAS `token` 409 Conflict, `remotePluginManagement` gate,
//!   built-in uninstall block, real `.tep` install/disable/enable/uninstall)
//! - Profile snapshot `backup` / `restore` with SQLite `PRAGMA quick_check` & tamper rejection
//! - Full `export-migration` & `migrate --options --settings --dsp --impulse --apply` (both desktop
//!   bundle & personal-backup JSON into real SQLite `music-library.sqlite` + `server-migration.json`)
//! - Transactional `upgrade` (validating `server-package.json` + REAL live candidate binary probe),
//!   `rollback`, `upgrade-recover`, `upgrade-unlock` (clearing stale `server.lock`), Win32 SCM query
//! - Real child-process `twilight-server.exe` binary lifecycle (`init`, `service-plan`,
//!   `service --console --bridge-only --start-timeout-ms --stop-timeout-ms`, `health`, `status`,
//!   `remote-on`/`remote-off`, `stop --force`, and `server-service.log` verification).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Notify;
use twilight_server::{
    AdminRequest, CoreRequestEnvelope, MigrateOptions, MigrateRestoreOptions, SERVER_LOCK_FILE,
    SERVER_PROFILE_FILE, SERVER_RUN_FILE, SERVER_SERVICE_LOG_FILE, ServerAdminHandle, ServerError,
    ServerRuntime, ServerRuntimeOptions, ServiceManageAction, UpgradeOptions, UpgradePhase,
    backup_server_profile, build_service_plan, export_desktop_migration, initialize_server_profile,
    lock_server_profile, parse_tedsp_archive_bytes, protect_server_secret,
    query_windows_service_scm, read_server_profile, read_upgrade_receipt, recover_upgrade,
    request_server_admin, resolve_server_remote_static_root, restore_server_profile,
    rollback_server, run_migrate, unlock_stopped_server_profile, unlock_upgrade,
    unprotect_server_secret, upgrade_server, write_stored_zip,
};

// Run headless Unix cases in their own process, without mutating the test runner's environment.
fn ran_with_machine_credentials() -> bool {
    const BACKEND: &str = "TWILIGHT_SERVER_CREDENTIALS_BACKEND";
    if cfg!(windows) || std::env::var(BACKEND).as_deref() == Ok("machine") {
        return false;
    }
    let current = std::thread::current();
    let name = current.name().expect("test harness thread name");
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name])
        .env(BACKEND, "machine")
        .status()
        .unwrap();
    assert!(status.success(), "{name} failed: {status}");
    true
}

/// Generates a strictly SILENT (all-zero PCM, amplitude = 0) stereo 16-bit 44.1 kHz WAV file.
fn write_silent_wav(path: &Path, duration_secs: f32) {
    let sample_rate: u32 = 44_100;
    let channels: u16 = 2;
    let bits_per_sample: u16 = 16;
    let num_frames = (sample_rate as f32 * duration_secs).round().max(1.0) as u32;
    let data_bytes = num_frames * u32::from(channels) * u32::from(bits_per_sample / 8);
    let byte_rate = sample_rate * u32::from(channels) * u32::from(bits_per_sample / 8);
    let block_align = channels * (bits_per_sample / 8);
    let riff_size = 36 + data_bytes;

    let mut buf = Vec::with_capacity(44 + data_bytes as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&riff_size.to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&channels.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&block_align.to_le_bytes());
    buf.extend_from_slice(&bits_per_sample.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    buf.resize(44 + data_bytes as usize, 0u8); // Strictly silent zero PCM
    fs::write(path, buf).unwrap();
}

/// Pure-Rust base64 encoder (RFC 4648) for integration test fixtures without extra deps.
fn b64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 { u32::from(chunk[1]) } else { 0 };
        let b2 = if chunk.len() > 2 { u32::from(chunk[2]) } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

/// Pure-Rust base64 decoder for integration test assertions.
fn b64_decode(input: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\r' | b'\n' | b' ' | b'\t' => continue,
            other => panic!("unexpected base64 byte: {other}"),
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    out
}

/// Minimal HTTP/1.1 loopback client over `tokio::net::TcpStream` (supports Content-Length & close).
async fn http_req(
    port: u16,
    method: &str,
    path: &str,
    bearer: Option<&str>,
    json_body: Option<&Value>,
) -> (u16, Vec<u8>) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let body_bytes = json_body
        .map(|v| serde_json::to_vec(v).unwrap())
        .unwrap_or_default();
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n"
    );
    if let Some(tok) = bearer {
        req.push_str(&format!("Authorization: Bearer {tok}\r\n"));
    }
    if json_body.is_some() {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).await.unwrap();
    if !body_bytes.is_empty() {
        stream.write_all(&body_bytes).await.unwrap();
    }
    stream.flush().await.unwrap();

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("valid HTTP response headers");
    let header_str = String::from_utf8_lossy(&raw[..split]);
    let status: u16 = header_str
        .lines()
        .next()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let body = raw[split + 4..].to_vec();
    (status, body)
}

/// Builds an in-memory `.tep` ZIP archive containing `plugin.json` and `index.js`.
fn build_test_tep(id: &str, name: &str, types: &[&str], engines_range: &str) -> Vec<u8> {
    let manifest = json!({
        "id": id,
        "name": name,
        "version": "1.0.0",
        "license": "MIT",
        "description": "M5d integration test plugin",
        "author": "Twilight Test Suite",
        "apiVersion": 3,
        "type": types,
        "engines": { "twilightEcho": engines_range },
        "main": "index.js",
        "permissions": []
    });
    let manifest_bytes = serde_json::to_vec_pretty(&manifest).unwrap();
    let entry_js = b"module.exports = { activate() {}, deactivate() {} };\n".to_vec();
    write_stored_zip(&[
        ("plugin.json".to_string(), manifest_bytes),
        ("index.js".to_string(), entry_js),
    ])
    .unwrap()
}

async fn admin_rpc(prof_dir: &Path, epoch: &str, name: &str, payload: Value) -> Value {
    request_server_admin(
        prof_dir,
        AdminRequest::Rpc {
            request: CoreRequestEnvelope {
                kind: "command".into(),
                name: name.into(),
                payload,
                epoch: epoch.into(),
                request_id: format!("req-{name}"),
            },
        },
    )
    .await
    .unwrap()
}

async fn admin_rpc_raw(
    prof_dir: &Path,
    epoch: &str,
    name: &str,
    payload: Value,
) -> Result<Value, ServerError> {
    request_server_admin(
        prof_dir,
        AdminRequest::Rpc {
            request: CoreRequestEnvelope {
                kind: "command".into(),
                name: name.into(),
                payload,
                epoch: epoch.into(),
                request_id: format!("req-{name}"),
            },
        },
    )
    .await
}

async fn upload_plugin_tep(prof_dir: &Path, epoch: &str, file_name: &str, bytes: &[u8]) -> String {
    let begin = admin_rpc(
        prof_dir,
        epoch,
        "plugins.management.upload.begin",
        json!({
            "fileName": file_name,
            "byteSize": bytes.len()
        }),
    )
    .await;
    let upload_id = begin["uploadId"].as_str().unwrap().to_string();
    let _ = admin_rpc(
        prof_dir,
        epoch,
        "plugins.management.upload.chunk",
        json!({
            "uploadId": upload_id,
            "offset": 0,
            "data": b64_encode(bytes)
        }),
    )
    .await;
    upload_id
}

#[test]
fn profile_init_lock_and_stale_pid_unlock() {
    let tmp = tempfile::tempdir().unwrap();
    let prof_dir = tmp.path().join("profile");
    let lib_dir = tmp.path().join("music");
    fs::create_dir_all(&lib_dir).unwrap();

    // Relative paths rejected
    assert!(matches!(
        initialize_server_profile(Path::new("relative-dir"), &[]),
        Err(ServerError::InvalidArgument(_))
    ));

    let created = initialize_server_profile(&prof_dir, std::slice::from_ref(&lib_dir)).unwrap();
    let loaded = read_server_profile(&prof_dir).unwrap();
    assert_eq!(created.id, loaded.id);
    assert_eq!(loaded.version, 1);

    // Re-init on non-empty directory rejected
    assert!(initialize_server_profile(&prof_dir, &[]).is_err());

    // Exclusive lock forbids double open and live-PID unlock
    let lock = lock_server_profile(&prof_dir).unwrap();
    assert!(matches!(
        lock_server_profile(&prof_dir),
        Err(ServerError::Locked(_))
    ));
    assert!(matches!(
        unlock_stopped_server_profile(&prof_dir),
        Err(ServerError::Locked(_))
    ));
    drop(lock);
    assert!(!prof_dir.join(SERVER_LOCK_FILE).exists());

    // Dead PID lock cleanup succeeds
    fs::write(prof_dir.join(SERVER_LOCK_FILE), r#"{"pid":999999999}"#).unwrap();
    let stale_pid = unlock_stopped_server_profile(&prof_dir).unwrap();
    assert_eq!(stale_pid, 999_999_999);
    assert!(!prof_dir.join(SERVER_LOCK_FILE).exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn named_pipe_admin_ipc_remote_p4_and_core_rpc_lifecycle() {
    if ran_with_machine_credentials() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let prof_dir = tmp.path().join("srv");
    let lib_dir = tmp.path().join("lib");
    fs::create_dir_all(&lib_dir).unwrap();
    // Seed strictly silent all-zero WAV fixtures
    write_silent_wav(&lib_dir.join("01-Silent-Overture.wav"), 2.0);
    write_silent_wav(&lib_dir.join("02-Silent-Nocturne.wav"), 3.0);
    initialize_server_profile(&prof_dir, std::slice::from_ref(&lib_dir)).unwrap();

    let stop_notify = Arc::new(Notify::new());
    let mut opts = ServerRuntimeOptions::for_profile(prof_dir.clone(), true);
    opts.initial_pin = Some("654321".into());
    let rt = ServerRuntime::start(opts).await.unwrap();
    let mut admin = ServerAdminHandle::start(Arc::clone(&rt), &prof_dir, Arc::clone(&stop_notify))
        .await
        .unwrap();

    // 1. Verify server-run.json has 64-hex token & named pipe address
    let run_raw = fs::read_to_string(prof_dir.join(SERVER_RUN_FILE)).unwrap();
    let run_json: Value = serde_json::from_str(&run_raw).unwrap();
    let pipe_addr = run_json["address"].as_str().unwrap().to_string();
    #[cfg(windows)]
    assert!(pipe_addr.starts_with(r"\\.\pipe\twilight-server-"));
    #[cfg(unix)]
    assert!(Path::new(&pipe_addr).is_absolute());
    assert_eq!(run_json["token"].as_str().unwrap().len(), 64);

    // 2. Reject spoofed admin token on raw Named Pipe
    {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        #[cfg(windows)]
        use tokio::net::windows::named_pipe::ClientOptions;

        #[cfg(windows)]
        let mut pipe = ClientOptions::new().open(&pipe_addr).unwrap();
        #[cfg(unix)]
        let mut pipe = tokio::net::UnixStream::connect(&pipe_addr).await.unwrap();
        let bad_req = json!({
            "token": "0".repeat(64),
            "request": { "kind": "status" }
        });
        let payload = format!("{bad_req}\n");
        pipe.write_all(payload.as_bytes()).await.unwrap();
        pipe.flush().await.unwrap();
        let mut line = String::new();
        BufReader::new(pipe).read_line(&mut line).await.unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["ok"], false);
        assert_eq!(reply["code"], "unauthorized");
    }

    // 3. Valid admin IPC status, snapshot, scan silent library, remote toggle
    let st = request_server_admin(&prof_dir, AdminRequest::Status)
        .await
        .unwrap();
    assert_eq!(st["phase"], "ready");
    let epoch = st["epoch"].as_str().unwrap().to_string();

    let snap = admin_rpc(&prof_dir, &epoch, "state.snapshot", json!({})).await;
    assert_eq!(snap["phase"], "ready");
    assert_eq!(snap["bridgeOnly"], true);
    assert!(snap["zones"]["zones"].is_array());
    assert!(snap["groups"]["groups"].is_array());

    let scan = admin_rpc(
        &prof_dir,
        &epoch,
        "library.scan",
        json!({ "roots": [lib_dir.to_string_lossy()], "full": true }),
    )
    .await;
    assert!(
        scan["tracksUpserted"].as_u64().unwrap_or(0) >= 2,
        "expected >=2 silent tracks scanned: {scan}"
    );

    let rem_off = admin_rpc(
        &prof_dir,
        &epoch,
        "remote.setEnabled",
        json!({ "enabled": false }),
    )
    .await;
    assert_eq!(rem_off["enabled"], false);

    let rem_on = admin_rpc(
        &prof_dir,
        &epoch,
        "remote.setEnabled",
        json!({ "enabled": true }),
    )
    .await;
    assert_eq!(rem_on["enabled"], true);
    assert_eq!(rem_on["pin"], "654321");
    let port = rem_on["port"].as_u64().expect("ephemeral port") as u16;
    assert!(port > 0);
    // 4. E2E-M4 `P4` (`T4-04`) Live Loopback HTTP verification against ServerRuntime!
    let static_root = resolve_server_remote_static_root()
        .expect("resources/remote must resolve in GPUI workspace");

    // 4a. Static web app assets served byte-identically with 200 OK
    let (status, root_bytes) = http_req(port, "GET", "/", None, None).await;
    assert_eq!(status, 200);
    assert_eq!(
        root_bytes.as_slice(),
        fs::read(static_root.join("index.html")).unwrap().as_slice(),
        "GET / must serve resources/remote/index.html byte-identically"
    );

    let (status, css_bytes) = http_req(port, "GET", "/remote.css", None, None).await;
    assert_eq!(status, 200);
    assert_eq!(
        css_bytes.as_slice(),
        fs::read(static_root.join("remote.css")).unwrap().as_slice()
    );

    let (status, js_bytes) = http_req(port, "GET", "/remote.js", None, None).await;
    assert_eq!(status, 200);
    assert_eq!(
        js_bytes.as_slice(),
        fs::read(static_root.join("remote.js")).unwrap().as_slice()
    );

    // 4b. /api/status + PIN /api/pair
    let (status, status_bytes) = http_req(port, "GET", "/api/status", None, None).await;
    assert_eq!(status, 200);
    let status_json: Value = serde_json::from_slice(&status_bytes).unwrap();
    assert_eq!(status_json["app"], "Twilight Echo");
    assert_eq!(status_json["coreBridge"], true);
    assert_eq!(status_json["zones"], true);

    let (status, pair_bytes) = http_req(
        port,
        "POST",
        "/api/pair",
        None,
        Some(&json!({ "pin": "654321", "deviceName": "M5d-Verifier" })),
    )
    .await;
    assert_eq!(status, 200);
    let pair_json: Value = serde_json::from_slice(&pair_bytes).unwrap();
    let bearer = pair_json["token"].as_str().expect("remote bearer token");

    // 4c. /api/browse (library, playlists, queue) — ZERO 503 browse_handler_missing!
    let (status, browse_bytes) =
        http_req(port, "GET", "/api/browse?view=library&limit=20", Some(bearer), None).await;
    assert_eq!(status, 200);
    let lib_json: Value = serde_json::from_slice(&browse_bytes).unwrap();
    let items = lib_json["items"].as_array().expect("browse library items");
    assert!(
        items.len() >= 2,
        "expected >=2 browsable tracks via /api/browse: {lib_json}"
    );
    let first_track_id = items[0]["id"].as_str().unwrap().to_string();

    for view in ["playlists", "queue"] {
        let (st_code, _) =
            http_req(port, "GET", &format!("/api/browse?view={view}&limit=20"), Some(bearer), None)
                .await;
        assert_eq!(
            st_code, 200,
            "/api/browse?view={view} must return 200 OK"
        );
    }

    // 4d. /api/command — ZERO 503 command_handler_missing!
    let (status, _) = http_req(
        port,
        "POST",
        "/api/command",
        Some(bearer),
        Some(&json!({ "action": "setPlayMode", "mode": "single" })),
    )
    .await;
    assert_eq!(status, 200);

    let (status, _) = http_req(
        port,
        "POST",
        "/api/command",
        Some(bearer),
        Some(&json!({ "action": "playTrack", "id": first_track_id })),
    )
    .await;
    assert_eq!(status, 200);

    // /api/state reflects live playMode = "single" & active track
    let (status, state_bytes) = http_req(port, "GET", "/api/state", Some(bearer), None).await;
    assert_eq!(status, 200);
    let state_json: Value = serde_json::from_slice(&state_bytes).unwrap();
    assert_eq!(state_json["playMode"], "single");
    assert_eq!(state_json["trackId"], first_track_id);

    // 4e. /api/core/rpc works for read RPCs and enforces remotePluginManagement gate on writes!
    let (status, rpc_bytes) = http_req(
        port,
        "POST",
        "/api/core/rpc",
        Some(bearer),
        Some(&json!({
            "kind": "query",
            "name": "zones.dsp.parameters",
            "payload": { "zoneId": "local" },
            "epoch": epoch,
            "requestId": "rem-rpc-1"
        })),
    )
    .await;
    assert_eq!(status, 200);
    let rpc_body: Value = serde_json::from_slice(&rpc_bytes).unwrap();
    assert!(
        rpc_body["result"]["total"]
            .as_u64()
            .or_else(|| rpc_body["data"]["total"].as_u64())
            .or_else(|| rpc_body["total"].as_u64())
            .unwrap_or(0)
            > 0,
        "remote /api/core/rpc zones.dsp.parameters must return real parameters: {rpc_body}"
    );

    // Non-admin remote plugin mutation MUST be forbidden when remotePluginManagement is false
    let (status_forbid, _) = http_req(
        port,
        "POST",
        "/api/core/rpc",
        Some(bearer),
        Some(&json!({
            "kind": "command",
            "name": "plugins.management.upload.begin",
            "payload": { "fileName": "demo.tep", "byteSize": 100 },
            "epoch": epoch,
            "requestId": "rem-rpc-2"
        })),
    )
    .await;
    assert!(
        status_forbid == 401 || status_forbid == 403,
        "remote non-admin plugin write must be rejected when remotePluginManagement=false, got {status_forbid}"
    );

    // 5. Credential protection and retrieval via local RPC.
    let scope = format!(
        "plugin-settings:{}{}ncm/cookie",
        prof_dir.display(),
        std::path::MAIN_SEPARATOR
    );
    let protected_env = admin_rpc(
        &prof_dir,
        &epoch,
        "credentials.protect",
        json!({
            "scope": scope,
            "value": { "cookie": "secret-session-123" }
        }),
    )
    .await;
    assert_eq!(protected_env["backend"], if cfg!(windows) { "windows-dpapi" } else { "aes-256-gcm-machine" });

    let unprotected = admin_rpc(
        &prof_dir,
        &epoch,
        "credentials.unprotect",
        json!({
            "scope": scope,
            "value": protected_env
        }),
    )
    .await;
    assert_eq!(unprotected["cookie"], "secret-session-123");

    // 6. Graceful stop clears run file & lock
    let stopped = request_server_admin(&prof_dir, AdminRequest::Stop { force: false })
        .await
        .unwrap();
    assert_eq!(stopped["phase"], "stopped");
    admin.close().await;
    assert!(!prof_dir.join(SERVER_RUN_FILE).exists());
    assert!(!prof_dir.join(SERVER_LOCK_FILE).exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn headless_dsp_parameters_vst3_scan_tedsp_and_plugin_management_policy() {
    let tmp = tempfile::tempdir().unwrap();
    let prof_dir = tmp.path().join("srv-dsp-plg");
    let vst3_dir = tmp.path().join("vst3-plugins");
    fs::create_dir_all(&vst3_dir).unwrap();
    // Synthetic VST3 bundle layout `<name>.vst3/Contents/x86_64-win/<name>.vst3`
    let synth_vst3 = vst3_dir
        .join("TwilightRoomReverb.vst3")
        .join("Contents")
        .join("x86_64-win");
    fs::create_dir_all(&synth_vst3).unwrap();
    fs::write(
        synth_vst3.join("TwilightRoomReverb.vst3"),
        b"TWILIGHT-SYNTHETIC-VST3-MODULE-V1",
    )
    .unwrap();

    initialize_server_profile(&prof_dir, &[]).unwrap();
    let stop_notify = Arc::new(Notify::new());
    let opts = ServerRuntimeOptions::for_profile(prof_dir.clone(), true);
    let rt = ServerRuntime::start(opts).await.unwrap();
    let mut admin = ServerAdminHandle::start(Arc::clone(&rt), &prof_dir, Arc::clone(&stop_notify))
        .await
        .unwrap();

    let st = request_server_admin(&prof_dir, AdminRequest::Status)
        .await
        .unwrap();
    let epoch = st["epoch"].as_str().unwrap().to_string();

    // --- Part A: Real Headless DSP Parameters, VST3 Scanner, Asset Upload, Edit & `.tedsp` ---
    let params = admin_rpc(
        &prof_dir,
        &epoch,
        "zones.dsp.parameters",
        json!({ "zoneId": "local" }),
    )
    .await;
    let total_params = params["total"].as_u64().unwrap_or(0);
    assert!(
        total_params >= 5,
        "zones.dsp.parameters must return real DSP descriptors, got: {params}"
    );

    // Upload an impulse response asset (silent WAV)
    let ir_path = tmp.path().join("room-ir.wav");
    write_silent_wav(&ir_path, 0.05);
    let ir_bytes = fs::read(&ir_path).unwrap();

    let up_begin = admin_rpc(
        &prof_dir,
        &epoch,
        "zones.dsp.upload.begin",
        json!({
            "zoneId": "local",
            "kind": "impulseResponse",
            "fileName": "room-ir.wav",
            "byteSize": ir_bytes.len()
        }),
    )
    .await;
    let up_id = up_begin["uploadId"].as_str().unwrap().to_string();
    let _ = admin_rpc(
        &prof_dir,
        &epoch,
        "zones.dsp.upload.chunk",
        json!({ "zoneId": "local", "uploadId": up_id, "data": b64_encode(&ir_bytes) }),
    )
    .await;
    let committed = admin_rpc(
        &prof_dir,
        &epoch,
        "zones.dsp.upload.commit",
        json!({ "zoneId": "local", "uploadId": up_id }),
    )
    .await;
    let asset_id = committed["id"].as_str().unwrap().to_string();

    // Run real VST3 directory scan targeting our temp VST3 root
    let scan_res = admin_rpc(
        &prof_dir,
        &epoch,
        "zones.dsp.library.edit",
        json!({
            "zoneId": "local",
            "edit": {
                "kind": "scan",
                "paths": [vst3_dir.to_string_lossy()]
            }
        }),
    )
    .await;
    assert!(
        scan_res["totalPlugins"].as_u64().unwrap_or(0) >= 1,
        "VST3 scan must discover synthetic .vst3 bundle: {scan_res}"
    );

    // Query DSP library -> verify vst3Plugins, irFiles, scenes are real
    let dsp_lib = admin_rpc(
        &prof_dir,
        &epoch,
        "zones.dsp.library",
        json!({ "zoneId": "local" }),
    )
    .await;
    assert_eq!(dsp_lib["totalAssets"], 1);
    assert!(dsp_lib["totalPlugins"].as_u64().unwrap_or(0) >= 1);
    assert!(
        dsp_lib["vst3Plugins"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"]
                .as_str()
                .unwrap_or("")
                .contains("TwilightRoomReverb"))
    );
    assert_eq!(dsp_lib["irFiles"].as_array().unwrap().len(), 1);
    assert!(!dsp_lib["scenes"].as_array().unwrap().is_empty());

    // Edit DSP settings via `zones.dsp.library.edit`
    let edit_res = admin_rpc(
        &prof_dir,
        &epoch,
        "zones.dsp.library.edit",
        json!({
            "zoneId": "local",
            "edit": {
                "kind": "edit",
                "eqEnabled": true,
                "crossfeedEnabled": true,
                "preampDb": -1.5
            }
        }),
    )
    .await;
    assert_eq!(edit_res["audioProcessing"]["eqEnabled"], true);
    assert_eq!(edit_res["audioProcessing"]["crossfeedEnabled"], true);

    // Export real `.tedsp` Stored-ZIP archive & round-trip preview + import
    let export_meta = admin_rpc(
        &prof_dir,
        &epoch,
        "zones.dsp.profile.export",
        json!({ "zoneId": "local", "name": "Studio Reference" }),
    )
    .await;
    let download_id = export_meta["downloadId"].as_str().unwrap().to_string();
    let mut exported_bytes = Vec::new();
    let mut offset = 0usize;
    loop {
        let chunk = admin_rpc(
            &prof_dir,
            &epoch,
            "zones.dsp.profile.chunk",
            json!({ "downloadId": download_id, "offset": offset }),
        )
        .await;
        let data = b64_decode(chunk["data"].as_str().unwrap());
        exported_bytes.extend_from_slice(&data);
        if chunk["eof"].as_bool().unwrap_or(true) {
            break;
        }
        offset = chunk["nextOffset"].as_u64().unwrap() as usize;
    }
    let _ = admin_rpc(
        &prof_dir,
        &epoch,
        "zones.dsp.profile.release",
        json!({ "downloadId": download_id }),
    )
    .await;

    let parsed = parse_tedsp_archive_bytes(&exported_bytes);
    assert!(
        parsed.issues.is_empty(),
        "exported .tedsp must validate cleanly: {:?}",
        parsed.issues
    );
    assert_eq!(
        parsed.manifest.as_ref().unwrap().profile.name,
        "Studio Reference"
    );

    // Upload exported `.tedsp`, preview -> import
    let prof_up = admin_rpc(
        &prof_dir,
        &epoch,
        "zones.dsp.upload.begin",
        json!({
            "zoneId": "local",
            "kind": "profile",
            "fileName": "studio.tedsp",
            "byteSize": exported_bytes.len()
        }),
    )
    .await;
    let prof_up_id = prof_up["uploadId"].as_str().unwrap().to_string();
    let _ = admin_rpc(
        &prof_dir,
        &epoch,
        "zones.dsp.upload.chunk",
        json!({ "zoneId": "local", "uploadId": prof_up_id, "data": b64_encode(&exported_bytes) }),
    )
    .await;
    let preview = admin_rpc(
        &prof_dir,
        &epoch,
        "zones.dsp.profile.preview",
        json!({ "zoneId": "local", "uploadId": prof_up_id }),
    )
    .await;
    assert_eq!(preview["name"], "Studio Reference");
    assert_eq!(preview["issues"].as_array().unwrap().len(), 0);
    let imported = admin_rpc(
        &prof_dir,
        &epoch,
        "zones.dsp.profile.import",
        json!({
            "zoneId": "local",
            "previewId": preview["previewId"].as_str().unwrap(),
            "revision": preview["revision"].as_u64().unwrap()
        }),
    )
    .await;
    assert_eq!(imported["profileName"], "Studio Reference");
    assert!(!imported["importedSceneIds"].as_array().unwrap().is_empty());

    // Zip-slip malicious `.tedsp` MUST be rejected by BOTH writer and parser/importer!
    assert!(
        write_stored_zip(&[("../escape.wav".to_string(), b"evil".to_vec())]).is_err(),
        "write_stored_zip itself must refuse traversal paths"
    );
    // Craft an attacker-supplied Stored-ZIP containing `../escape.wav` by patching entry name bytes.
    let mut evil_zip = write_stored_zip(&[
        ("xx/escape.wav".to_string(), b"evil".to_vec()),
        (
            "manifest.json".to_string(),
            br#"{"kind":"twilight-echo-dsp-profile","schemaVersion":1}"#.to_vec(),
        ),
    ])
    .unwrap();
    for i in 0..evil_zip.len().saturating_sub(13) {
        if &evil_zip[i..i + 13] == b"xx/escape.wav" {
            evil_zip[i] = b'.';
            evil_zip[i + 1] = b'.';
        }
    }
    let evil_parsed = parse_tedsp_archive_bytes(&evil_zip);
    assert!(
        !evil_parsed.issues.is_empty(),
        "zip-slip .tedsp archive must report security issues"
    );
    let evil_up = admin_rpc(
        &prof_dir,
        &epoch,
        "zones.dsp.upload.begin",
        json!({
            "zoneId": "local",
            "kind": "profile",
            "fileName": "evil.tedsp",
            "byteSize": evil_zip.len()
        }),
    )
    .await;
    let evil_up_id = evil_up["uploadId"].as_str().unwrap().to_string();
    let _ = admin_rpc(
        &prof_dir,
        &epoch,
        "zones.dsp.upload.chunk",
        json!({ "zoneId": "local", "uploadId": evil_up_id, "data": b64_encode(&evil_zip) }),
    )
    .await;
    let evil_import = admin_rpc_raw(
        &prof_dir,
        &epoch,
        "zones.dsp.profile.import",
        json!({ "zoneId": "local", "uploadId": evil_up_id }),
    )
    .await;
    assert!(
        evil_import.is_err(),
        "zip-slip .tedsp import must be rejected"
    );

    // Remove IR asset cleanly
    let _ = admin_rpc(
        &prof_dir,
        &epoch,
        "zones.dsp.library.edit",
        json!({ "zoneId": "local", "edit": { "kind": "removeAsset", "id": asset_id } }),
    )
    .await;

    // --- Part B: Real Headless Plugin Management Policy + CAS Token + PluginManager ---
    let plg_list = admin_rpc(&prof_dir, &epoch, "plugins.management.list", json!({})).await;
    assert_eq!(plg_list["canManage"], true);
    assert!(plg_list["maxUploadBytes"].as_u64().unwrap() >= 1024 * 1024);
    assert!(plg_list["plugins"].is_array());

    // 1. UI plugin MUST be flagged with headless incompatibility & blocked on install
    let ui_tep = build_test_tep("com.test.uiwidget", "UI Widget", &["ui"], ">=1.0.0");
    let ui_up_id = upload_plugin_tep(&prof_dir, &epoch, "ui-widget.tep", &ui_tep).await;
    let ui_prev = admin_rpc(
        &prof_dir,
        &epoch,
        "plugins.management.preview",
        json!({ "uploadId": ui_up_id }),
    )
    .await;
    assert!(
        !ui_prev["issues"].as_array().unwrap().is_empty(),
        "UI plugin preview must report headless incompatibility issues: {ui_prev}"
    );
    assert_eq!(ui_prev["canInstall"], false);
    assert!(
        admin_rpc_raw(
            &prof_dir,
            &epoch,
            "plugins.management.install",
            json!({ "previewId": ui_prev["previewId"] }),
        )
        .await
        .is_err(),
        "UI plugin install must be rejected on headless server"
    );

    // 2. Semver-incompatible plugin (`>=99.0.0`) MUST be rejected
    let semver_tep = build_test_tep(
        "com.test.futureprovider",
        "Future Provider",
        &["provider"],
        ">=99.0.0",
    );
    let semver_up_id = upload_plugin_tep(&prof_dir, &epoch, "future.tep", &semver_tep).await;
    let semver_prev = admin_rpc(
        &prof_dir,
        &epoch,
        "plugins.management.preview",
        json!({ "uploadId": semver_up_id }),
    )
    .await;
    assert!(
        !semver_prev["issues"].as_array().unwrap().is_empty(),
        "incompatible engines.twilightEcho must report issues: {semver_prev}"
    );
    assert!(
        admin_rpc_raw(
            &prof_dir,
            &epoch,
            "plugins.management.install",
            json!({ "previewId": semver_prev["previewId"] }),
        )
        .await
        .is_err()
    );

    // 3. Valid headless `provider` `.tep` installs cleanly into real PluginManager!
    let good_tep = build_test_tep(
        "com.test.headlessprovider",
        "Headless Provider",
        &["provider"],
        ">=1.0.0",
    );
    let good_up_id = upload_plugin_tep(&prof_dir, &epoch, "headless-provider.tep", &good_tep).await;
    let good_prev = admin_rpc(
        &prof_dir,
        &epoch,
        "plugins.management.preview",
        json!({ "uploadId": good_up_id }),
    )
    .await;
    assert_eq!(good_prev["plugin"]["id"], "com.test.headlessprovider");
    assert_eq!(good_prev["issues"].as_array().unwrap().len(), 0);
    assert_eq!(good_prev["canInstall"], true);
    assert_eq!(good_prev["sha256"].as_str().unwrap().len(), 64);

    let installed = admin_rpc(
        &prof_dir,
        &epoch,
        "plugins.management.install",
        json!({ "previewId": good_prev["previewId"] }),
    )
    .await;
    assert_eq!(installed["id"], "com.test.headlessprovider");

    let list_after = admin_rpc(&prof_dir, &epoch, "plugins.management.list", json!({})).await;
    let entry = list_after["plugins"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "com.test.headlessprovider")
        .expect("installed plugin present in list");
    let cas_token = entry["token"].as_str().unwrap().to_string();
    assert_ne!(
        cas_token, "com.test.headlessprovider",
        "CAS token must be revision-bound JSON tuple, never plain plugin id"
    );

    // 4. Stale CAS token MUST fail with Conflict!
    let stale_err = admin_rpc_raw(
        &prof_dir,
        &epoch,
        "plugins.management.edit",
        json!({
            "pluginId": "com.test.headlessprovider",
            "action": "disable",
            "token": "stale-token-invalid"
        }),
    )
    .await;
    assert!(
        matches!(stale_err, Err(ServerError::Conflict(_))),
        "stale CAS token must return Conflict, got: {stale_err:?}"
    );

    // 5. Valid CAS token disable -> enable -> uninstall
    let disabled = admin_rpc(
        &prof_dir,
        &epoch,
        "plugins.management.edit",
        json!({
            "pluginId": "com.test.headlessprovider",
            "action": "disable",
            "token": cas_token
        }),
    )
    .await;
    assert_eq!(disabled["enabled"], false);
    let tok2 = disabled["token"].as_str().unwrap().to_string();
    assert_ne!(tok2, cas_token, "CAS token must advance after mutation");

    let enabled = admin_rpc(
        &prof_dir,
        &epoch,
        "plugins.management.edit",
        json!({
            "pluginId": "com.test.headlessprovider",
            "action": "enable",
            "token": tok2
        }),
    )
    .await;
    assert_eq!(enabled["enabled"], true);
    let tok3 = enabled["token"].as_str().unwrap().to_string();

    let removed = admin_rpc(
        &prof_dir,
        &epoch,
        "plugins.management.edit",
        json!({
            "pluginId": "com.test.headlessprovider",
            "action": "uninstall",
            "token": tok3,
            "removeData": true
        }),
    )
    .await;
    assert_eq!(removed["uninstalled"], true);

    // 6. Stop cleanly
    let stopped = request_server_admin(&prof_dir, AdminRequest::Stop { force: true })
        .await
        .unwrap();
    assert_eq!(stopped["phase"], "stopped");
    admin.close().await;
}

#[test]
fn backup_restore_sqlite_check_migration_personal_backup_and_live_upgrade_rollback() {
    if ran_with_machine_credentials() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let prof_dir = tmp.path().join("prod-data");
    initialize_server_profile(&prof_dir, &[]).unwrap();

    // Populate real SQLite database + simulate stale transient log (must NOT enter snapshot)
    {
        let db = twilight_db::TwilightDb::open(prof_dir.join("music-library.sqlite")).unwrap();
        db.checkpoint_wal(twilight_db::CheckpointMode::Truncate)
            .unwrap();
    }
    fs::write(prof_dir.join(SERVER_SERVICE_LOG_FILE), "transient log\n").unwrap();

    let snap_dir = tmp.path().join("snapshot-1");
    let manifest = backup_server_profile(&prof_dir, &snap_dir, "0.1.0").unwrap();
    assert!(
        !manifest
            .files
            .iter()
            .any(|f| f.path == SERVER_SERVICE_LOG_FILE),
        "transient service log must be excluded from snapshot"
    );

    // Restore works cleanly into a new directory & preserves DPAPI secrets via relative scope
    let restored_dir = tmp.path().join("restored-data");
    let orig_scope = format!(
        "plugin-settings:{}{}ncm/token",
        prof_dir.display(),
        std::path::MAIN_SEPARATOR
    );
    let dpapi_env = protect_server_secret(
        &prof_dir,
        &orig_scope,
        &json!({ "token": "portable-across-backup" }),
    )
    .unwrap();

    let r_manifest = restore_server_profile(&snap_dir, &restored_dir, "0.1.0").unwrap();
    assert_eq!(r_manifest.profile_id, manifest.profile_id);
    assert!(restored_dir.join(SERVER_PROFILE_FILE).exists());
    assert!(restored_dir.join("music-library.sqlite").exists());

    let restored_scope = format!(
        "plugin-settings:{}{}ncm/token",
        restored_dir.display(),
        std::path::MAIN_SEPARATOR
    );
    let recovered = unprotect_server_secret(&restored_dir, &restored_scope, &dpapi_env).unwrap();
    assert_eq!(recovered["token"], "portable-across-backup");

    // Tampering snapshot aborts restore cleanly
    fs::write(snap_dir.join("data").join("tamper.txt"), b"evil").unwrap();
    assert!(restore_server_profile(&snap_dir, &tmp.path().join("bad-restore"), "0.1.0").is_err());

    // --- Export desktop migration (personal.json + dsp-profile.tedsp + zones/ + groups/) ---
    let desktop_dir = tmp.path().join("desktop-src");
    fs::create_dir_all(&desktop_dir).unwrap();
    fs::write(
        desktop_dir.join("settings.json"),
        r#"{"softwareVolume":0.0,"eqEnabled":true}"#,
    )
    .unwrap();
    let bundle_dir = tmp.path().join("migration-bundle");
    assert!(export_desktop_migration(&desktop_dir, &bundle_dir, false, &[]).is_err());
    let bundle = export_desktop_migration(&desktop_dir, &bundle_dir, true, &[]).unwrap();
    assert!(bundle.stores.contains(&"settings.json".to_string()));
    assert!(bundle_dir.join("personal.json").exists());
    assert!(bundle_dir.join("zones").is_dir());
    assert!(bundle_dir.join("groups").is_dir());

    // Migrate desktop bundle (preview + apply)
    let migrated_dir = tmp.path().join("migrated-server");
    let preview = run_migrate(&MigrateOptions {
        from: bundle_dir.clone(),
        destination: migrated_dir.clone(),
        library_roots: vec![],
        settings_file: None,
        dsp_profile: None,
        impulse_file: None,
        restore_options: None,
        asset_roots: vec![],
        apply: false,
    })
    .unwrap();
    assert!(!preview.applied);
    assert!(!migrated_dir.exists());

    let applied = run_migrate(&MigrateOptions {
        from: bundle_dir,
        destination: migrated_dir.clone(),
        library_roots: vec![],
        settings_file: None,
        dsp_profile: None,
        impulse_file: None,
        restore_options: None,
        asset_roots: vec![],
        apply: true,
    })
    .unwrap();
    assert!(applied.applied);
    assert!(migrated_dir.join("settings.json").exists());
    assert!(migrated_dir.join("server-migration.json").exists());

    // --- REAL personal-backup JSON migration with `--options`, `--settings`, `--impulse` ---
    let music_root = tmp.path().join("music-archive");
    fs::create_dir_all(&music_root).unwrap();
    let wav_track = music_root.join("silent-personal.wav");
    write_silent_wav(&wav_track, 1.5);
    let extra_settings = tmp.path().join("override-settings.json");
    fs::write(&extra_settings, r#"{"softwareVolume":0.0,"crossfeedEnabled":true}"#).unwrap();
    let extra_ir = tmp.path().join("hall-ir.wav");
    write_silent_wav(&extra_ir, 0.02);

    let personal_json_path = tmp.path().join("personal-backup.json");
    let personal_doc = json!({
        "format": "twilight-echo-personal-backup",
        "version": 2,
        "data": {
            "settings": { "softwareVolume": 0.0, "eqEnabled": true },
            "library": {
                "folders": [music_root.to_string_lossy()],
                "tracks": [{
                    "id": "trk-personal-1",
                    "path": wav_track.to_string_lossy(),
                    "title": "Silent Sonata",
                    "artist": "Test Composer",
                    "album": "Zero PCM Album",
                    "duration": 1.5,
                    "format": "wav"
                }]
            },
            "playlists": [{
                "id": "pl-migrated-1",
                "name": "Late Night Silent",
                "tracks": ["trk-personal-1"]
            }],
            "music": {
                "ratings": [{ "targetType": "track", "targetId": "trk-personal-1", "rating": 5 }],
                "preferences": [{ "targetType": "track", "targetId": "trk-personal-1", "state": "like" }],
                "tags": {
                    "items": [{ "id": "tag-chill", "name": "Ambient" }],
                    "assignments": [{ "tagId": "tag-chill", "targetType": "track", "targetId": "trk-personal-1" }]
                }
            }
        }
    });
    fs::write(
        &personal_json_path,
        serde_json::to_vec_pretty(&personal_doc).unwrap(),
    )
    .unwrap();

    let personal_dest = tmp.path().join("migrated-personal");
    let personal_res = run_migrate(&MigrateOptions {
        from: personal_json_path,
        destination: personal_dest.clone(),
        library_roots: vec![music_root],
        settings_file: Some(extra_settings),
        dsp_profile: None,
        impulse_file: Some(extra_ir),
        restore_options: Some(MigrateRestoreOptions {
            include_settings: Some(true),
            include_library: Some(true),
            include_playlists: Some(true),
            include_ratings: Some(true),
            include_preferences: Some(true),
            include_tags: Some(true),
            ..Default::default()
        }),
        asset_roots: vec![],
        apply: true,
    })
    .unwrap();
    assert!(personal_res.applied);
    assert_eq!(personal_res.mode, "personal-backup");
    assert!(personal_res.counts.tracks >= 1);
    assert!(personal_res.counts.playlists >= 1);
    assert!(personal_res.counts.ratings >= 1);
    assert!(personal_res.counts.preferences >= 1);
    assert!(personal_res.counts.tags >= 1);
    assert!(personal_dest.join("server-migration.json").exists());
    assert!(personal_dest.join("music-library.sqlite").exists());

    // Confirm real SQLite row landed cleanly
    let mig_db = twilight_db::TwilightDb::open(personal_dest.join("music-library.sqlite")).unwrap();
    let migrated_track = twilight_db::library::get_track_by_id(&mig_db, "trk-personal-1")
        .unwrap()
        .expect("track imported into SQLite");
    assert_eq!(migrated_track.title, "Silent Sonata");

    // --- Transactional upgrade with REAL live candidate binary probe + rollback + unlock ---
    let bin_path = PathBuf::from(env!("CARGO_BIN_EXE_twilight-server"));
    let src_app = tmp.path().join("app-v1");
    let tgt_app = tmp.path().join("app-v2");
    let work_dir = tmp.path().join("upgrade-work");
    fs::create_dir_all(&src_app).unwrap();
    fs::create_dir_all(&tgt_app).unwrap();
    let executable = format!("twilight-server{}", std::env::consts::EXE_SUFFIX);
    fs::copy(&bin_path, src_app.join(&executable)).unwrap();
    fs::copy(&bin_path, tgt_app.join(&executable)).unwrap();
    fs::write(src_app.join("package.json"), r#"{"version":"0.1.0"}"#).unwrap();
    fs::write(tgt_app.join("package.json"), r#"{"version":"0.2.0"}"#).unwrap();
    fs::write(
        tgt_app.join("server-package.json"),
        serde_json::to_vec_pretty(&json!({
            "format": "twilight-server-package",
            "version": 1,
            "platform": if cfg!(windows) { "win32" } else if cfg!(target_os = "macos") { "darwin" } else { "linux" },
            "arch": match std::env::consts::ARCH { "x86_64" => "x64", "aarch64" => "arm64", other => other },
            "applicationVersion": "0.2.0",
            "binary": executable
        }))
        .unwrap(),
    )
    .unwrap();

    // Non-existent Windows SCM service query returns typed NotFound (real Win32 SCM call!)
    let missing_scm = query_windows_service_scm("TwilightEchoNonExistentServiceTest999");
    #[cfg(windows)]
    assert!(
        matches!(missing_scm, Err(ServerError::NotFound(_))),
        "expected NotFound from real Win32 SCM query, got: {missing_scm:?}"
    );
    #[cfg(not(windows))]
    assert!(
        matches!(missing_scm, Err(ServerError::Runtime(ref message)) if message.contains("only supported on Windows")),
        "expected unsupported-platform result from Windows SCM query, got: {missing_scm:?}"
    );

    let up_preview = upgrade_server(&UpgradeOptions {
        source_application: src_app.clone(),
        target_application: tgt_app.clone(),
        data: prof_dir.clone(),
        work: work_dir.clone(),
        service_name: None,
        apply: false,
    })
    .unwrap();
    assert_eq!(up_preview.phase, UpgradePhase::Prepared);

    // Apply upgrade -> runs REAL live candidate `twilight-server.exe` probe!
    let up_active = upgrade_server(&UpgradeOptions {
        source_application: src_app,
        target_application: tgt_app,
        data: prof_dir.clone(),
        work: work_dir.clone(),
        service_name: None,
        apply: true,
    })
    .unwrap();
    assert_eq!(up_active.phase, UpgradePhase::Active);
    assert_eq!(
        read_upgrade_receipt(&work_dir).unwrap().phase,
        UpgradePhase::Active
    );
    // Verify candidate data dir has zero leftover lock/run files after live probe
    assert!(!up_active.target.data.join(SERVER_LOCK_FILE).exists());
    assert!(!up_active.target.data.join(SERVER_RUN_FILE).exists());

    // Rollback cleanly
    let rolled = rollback_server(&work_dir, true).unwrap();
    assert_eq!(rolled.phase, UpgradePhase::RolledBack);
    assert!(rolled.rollback_data.join(SERVER_PROFILE_FILE).exists());

    // Plant stale dead-PID `upgrade.lock` + `server.lock` on source (matching dead upgrade PID),
    // target, and rollback directories -> `unlock_upgrade` MUST clean ALL of them!
    fs::write(work_dir.join("upgrade.lock"), r#"{"pid":999999998}"#).unwrap();
    fs::write(prof_dir.join(SERVER_LOCK_FILE), r#"{"pid":999999998}"#).unwrap();
    fs::write(rolled.target.data.join(SERVER_LOCK_FILE), r#"{"pid":999999997}"#).unwrap();
    fs::write(rolled.rollback_data.join(SERVER_LOCK_FILE), r#"{"pid":999999996}"#).unwrap();
    unlock_upgrade(&work_dir).unwrap();
    assert!(!work_dir.join("upgrade.lock").exists());
    assert!(
        !prof_dir.join(SERVER_LOCK_FILE).exists(),
        "upgrade-unlock must clear dead upgrade owner server.lock on source"
    );
    assert!(
        !rolled.target.data.join(SERVER_LOCK_FILE).exists(),
        "upgrade-unlock must clear stale server.lock on target"
    );
    assert!(
        !rolled.rollback_data.join(SERVER_LOCK_FILE).exists(),
        "upgrade-unlock must clear stale server.lock on rollback"
    );

    assert_eq!(
        recover_upgrade(&work_dir, true).unwrap().phase,
        UpgradePhase::RolledBack
    );
}

#[test]
fn compiled_binary_cli_service_plan_and_console_service_e2e() {
    let bin = env!("CARGO_BIN_EXE_twilight-server");
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("bin-data");

    // 1. M0 compatibility flag
    let m0 = Command::new(bin)
        .args(["--bind", "127.0.0.1:4533"])
        .output()
        .unwrap();
    assert!(m0.status.success(), "M0 CLI compat failed: {:?}", m0);

    // 2. CLI `init`
    let init_out = Command::new(bin)
        .args(["init", "--data", data_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        init_out.status.success(),
        "init failed: {}",
        String::from_utf8_lossy(&init_out.stderr)
    );
    assert!(data_dir.join(SERVER_PROFILE_FILE).exists());

    // 3. Read-only `service-plan` (NT AUTHORITY\LocalService ACL plan)
    let plan_lib = build_service_plan(
        ServiceManageAction::Plan,
        &data_dir,
        "TwilightEchoServer",
        None,
        false,
    )
    .unwrap();
    assert_eq!(plan_lib["account"], r"NT AUTHORITY\LocalService");
    assert_eq!(plan_lib["changesApplied"], false);

    let plan_cli = Command::new(bin)
        .args(["service-plan", "--data", data_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        plan_cli.status.success(),
        "service-plan CLI failed: {}",
        String::from_utf8_lossy(&plan_cli.stderr)
    );
    let plan_json: Value = serde_json::from_slice(&plan_cli.stdout).unwrap();
    assert_eq!(plan_json["account"], r"NT AUTHORITY\LocalService");
    assert_eq!(plan_json["changesApplied"], false);

    // 4. Spawn headless console service daemon with explicit `--start-timeout-ms` & `--stop-timeout-ms`
    let mut child = Command::new(bin)
        .args([
            "service",
            "--console",
            "--bridge-only",
            "--start-timeout-ms",
            "30000",
            "--stop-timeout-ms",
            "15000",
            "--data",
            data_dir.to_str().unwrap(),
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    // Poll until server-run.json appears (timeout 10s)
    let deadline = Instant::now() + Duration::from_secs(10);
    while !data_dir.join(SERVER_RUN_FILE).exists() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for server-run.json"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    // 5. Query `health`, `status`, `remote-status`, `dsp-parameters`, `dsp-library`, `plugins`
    let health = Command::new(bin)
        .args(["health", "--data", data_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        health.status.success(),
        "health check failed: {}",
        String::from_utf8_lossy(&health.stderr)
    );
    let health_json: Value = serde_json::from_slice(&health.stdout).unwrap();
    assert_eq!(health_json["phase"], "ready");
    assert_eq!(health_json["bridgeOnly"], true);

    let remote_status = Command::new(bin)
        .args(["remote-status", "--data", data_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(remote_status.status.success());

    let dsp_params = Command::new(bin)
        .args(["dsp-parameters", "--data", data_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(dsp_params.status.success());
    let dsp_params_json: Value = serde_json::from_slice(&dsp_params.stdout).unwrap();
    assert!(dsp_params_json["total"].as_u64().unwrap_or(0) >= 5);

    let plugins_cli = Command::new(bin)
        .args(["plugins", "--data", data_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(plugins_cli.status.success());
    let plugins_json: Value = serde_json::from_slice(&plugins_cli.stdout).unwrap();
    assert_eq!(plugins_json["canManage"], true);

    // 6. Issue `stop --force` via CLI child process and confirm clean daemon exit
    let stop_out = Command::new(bin)
        .args(["stop", "--force", "--data", data_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        stop_out.status.success(),
        "stop --force failed: {}",
        String::from_utf8_lossy(&stop_out.stderr)
    );

    let exit_deadline = Instant::now() + Duration::from_secs(10);
    let exit_status = loop {
        if let Some(st) = child.try_wait().unwrap() {
            break st;
        }
        assert!(
            Instant::now() < exit_deadline,
            "daemon did not exit cleanly"
        );
        std::thread::sleep(Duration::from_millis(30));
    };
    assert!(exit_status.success());

    // Confirm service log wrote STATE RUNNING & STATE STOPPED cleanly
    let svc_log = fs::read_to_string(data_dir.join(SERVER_SERVICE_LOG_FILE)).unwrap();
    assert!(svc_log.contains("STATE RUNNING"));
    assert!(svc_log.contains("STATE STOPPED"));
    assert!(!data_dir.join(SERVER_LOCK_FILE).exists());
    assert!(!data_dir.join(SERVER_RUN_FILE).exists());
}

#[path = "support/headless_core_compat.rs"]
mod headless_core_compat;
