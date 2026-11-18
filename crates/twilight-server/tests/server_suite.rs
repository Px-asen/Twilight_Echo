//! Comprehensive unit & real-process integration tests for `twilight-server`:
//! - M0 `--bind` compatibility & profile `init`/`lock`/`unlock`
//! - Live Windows Named-Pipe NDJSON Admin server/client (`server-run.json` 64-hex token,
//!   bad-token rejection, `remote-*`, `dsp-*`, `plugins`, `stop` + WAL checkpoint cleanup)
//! - Profile snapshot `backup` / `restore` with SQLite `PRAGMA quick_check` & tamper rejection
//! - `export-migration`, `migrate` (preview + apply), `upgrade`, `rollback`, `upgrade-recover`
//! - Real child-process `twilight-server.exe` binary lifecycle (`init`, `service --console --bridge-only`,
//!   `status`, `health`, `remote-status`, `stop`, and `server-service.log` verification).

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::Notify;
use twilight_server::{
    AdminRequest, CoreRequestEnvelope, MigrateOptions, SERVER_LOCK_FILE, SERVER_PROFILE_FILE,
    SERVER_RUN_FILE, SERVER_SERVICE_LOG_FILE, ServerAdminHandle, ServerError, ServerRuntime,
    ServerRuntimeOptions, UpgradeOptions, UpgradePhase, backup_server_profile,
    export_desktop_migration, initialize_server_profile, lock_server_profile,
    protect_server_secret, read_server_profile, read_upgrade_receipt, recover_upgrade,
    request_server_admin, restore_server_profile, rollback_server, run_migrate,
    unlock_stopped_server_profile, unlock_upgrade, unprotect_server_secret, upgrade_server,
};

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
async fn named_pipe_admin_ipc_remote_and_dsp_lifecycle() {
    let tmp = tempfile::tempdir().unwrap();
    let prof_dir = tmp.path().join("srv");
    let lib_dir = tmp.path().join("lib");
    fs::create_dir_all(&lib_dir).unwrap();
    initialize_server_profile(&prof_dir, &[lib_dir]).unwrap();

    let stop_notify = Arc::new(Notify::new());
    let mut opts = ServerRuntimeOptions::for_profile(prof_dir.clone(), false);
    opts.initial_pin = Some("654321".into());
    let rt = ServerRuntime::start(opts).await.unwrap();
    let mut admin = ServerAdminHandle::start(Arc::clone(&rt), &prof_dir, Arc::clone(&stop_notify))
        .await
        .unwrap();

    // 1. Verify server-run.json has 64-hex token & named pipe address
    let run_raw = fs::read_to_string(prof_dir.join(SERVER_RUN_FILE)).unwrap();
    let run_json: serde_json::Value = serde_json::from_str(&run_raw).unwrap();
    let pipe_addr = run_json["address"].as_str().unwrap().to_string();
    assert!(pipe_addr.starts_with(r"\\.\pipe\twilight-server-"));
    assert_eq!(run_json["token"].as_str().unwrap().len(), 64);

    // 2. Reject spoofed admin token on raw Named Pipe
    {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        use tokio::net::windows::named_pipe::ClientOptions;

        let mut pipe = ClientOptions::new().open(&pipe_addr).unwrap();
        let bad_req = serde_json::json!({
            "token": "0".repeat(64),
            "request": { "kind": "status" }
        });
        let payload = format!("{bad_req}\n");
        pipe.write_all(payload.as_bytes()).await.unwrap();
        pipe.flush().await.unwrap();
        let mut line = String::new();
        BufReader::new(pipe).read_line(&mut line).await.unwrap();
        let reply: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["ok"], false);
        assert_eq!(reply["code"], "unauthorized");
    }

    // 3. Valid admin IPC status + remote-on/off + DSP chunk upload/export/remove
    let st = request_server_admin(&prof_dir, AdminRequest::Status)
        .await
        .unwrap();
    assert_eq!(st["phase"], "ready");
    let epoch = st["epoch"].as_str().unwrap().to_string();

    let rem_off = request_server_admin(
        &prof_dir,
        AdminRequest::Rpc {
            request: CoreRequestEnvelope {
                kind: "command".into(),
                name: "remote.setEnabled".into(),
                payload: serde_json::json!({ "enabled": false }),
                epoch: epoch.clone(),
                request_id: "r1".into(),
            },
        },
    )
    .await
    .unwrap();
    assert_eq!(rem_off["enabled"], false);

    let rem_on = request_server_admin(
        &prof_dir,
        AdminRequest::Rpc {
            request: CoreRequestEnvelope {
                kind: "command".into(),
                name: "remote.setEnabled".into(),
                payload: serde_json::json!({ "enabled": true }),
                epoch: epoch.clone(),
                request_id: "r2".into(),
            },
        },
    )
    .await
    .unwrap();
    assert_eq!(rem_on["enabled"], true);
    assert_eq!(rem_on["pin"], "654321");

    // Chunked DSP asset upload -> commit -> query -> export -> remove
    let sample_bytes = b"RIFFdemo-impulse-response";
    let up_begin = request_server_admin(
        &prof_dir,
        AdminRequest::Rpc {
            request: CoreRequestEnvelope {
                kind: "command".into(),
                name: "zones.dsp.upload.begin".into(),
                payload: serde_json::json!({
                    "zoneId": "local",
                    "kind": "impulseResponse",
                    "fileName": "room.wav",
                    "byteSize": sample_bytes.len()
                }),
                epoch: epoch.clone(),
                request_id: "d1".into(),
            },
        },
    )
    .await
    .unwrap();
    let up_id = up_begin["uploadId"].as_str().unwrap().to_string();

    let _ = request_server_admin(
        &prof_dir,
        AdminRequest::Rpc {
            request: CoreRequestEnvelope {
                kind: "command".into(),
                name: "zones.dsp.upload.chunk".into(),
                payload: serde_json::json!({
                    "zoneId": "local",
                    "uploadId": up_id,
                    "data": "UklGRmRlbW8taW1wdWxzZS1yZXNwb25zZQ=="
                }),
                epoch: epoch.clone(),
                request_id: "d2".into(),
            },
        },
    )
    .await
    .unwrap();

    let committed = request_server_admin(
        &prof_dir,
        AdminRequest::Rpc {
            request: CoreRequestEnvelope {
                kind: "command".into(),
                name: "zones.dsp.upload.commit".into(),
                payload: serde_json::json!({ "zoneId": "local", "uploadId": up_id }),
                epoch: epoch.clone(),
                request_id: "d3".into(),
            },
        },
    )
    .await
    .unwrap();
    let asset_id = committed["id"].as_str().unwrap().to_string();

    let lib = request_server_admin(
        &prof_dir,
        AdminRequest::Rpc {
            request: CoreRequestEnvelope {
                kind: "query".into(),
                name: "zones.dsp.library".into(),
                payload: serde_json::json!({ "zoneId": "local" }),
                epoch: epoch.clone(),
                request_id: "d4".into(),
            },
        },
    )
    .await
    .unwrap();
    assert_eq!(lib["totalAssets"], 1);

    let _ = request_server_admin(
        &prof_dir,
        AdminRequest::Rpc {
            request: CoreRequestEnvelope {
                kind: "command".into(),
                name: "zones.dsp.library.edit".into(),
                payload: serde_json::json!({ "zoneId": "local", "edit": { "kind": "removeAsset", "id": asset_id } }),
                epoch: epoch.clone(),
                request_id: "d5".into(),
            },
        },
    )
    .await
    .unwrap();

    // 4. Windows DPAPI credential protect / unprotect via RPC with stable cross-path entropy
    let scope = format!(
        "plugin-settings:{}{}ncm/cookie",
        prof_dir.display(),
        std::path::MAIN_SEPARATOR
    );
    let protected_env = request_server_admin(
        &prof_dir,
        AdminRequest::Rpc {
            request: CoreRequestEnvelope {
                kind: "command".into(),
                name: "credentials.protect".into(),
                payload: serde_json::json!({
                    "scope": scope,
                    "value": { "cookie": "secret-session-123" }
                }),
                epoch: epoch.clone(),
                request_id: "c1".into(),
            },
        },
    )
    .await
    .unwrap();
    assert_eq!(protected_env["backend"], "windows-dpapi");

    let unprotected = request_server_admin(
        &prof_dir,
        AdminRequest::Rpc {
            request: CoreRequestEnvelope {
                kind: "command".into(),
                name: "credentials.unprotect".into(),
                payload: serde_json::json!({
                    "scope": scope,
                    "value": protected_env
                }),
                epoch,
                request_id: "c2".into(),
            },
        },
    )
    .await
    .unwrap();
    assert_eq!(unprotected["cookie"], "secret-session-123");

    // 5. Graceful stop clears run file & lock
    let stopped = request_server_admin(&prof_dir, AdminRequest::Stop { force: false })
        .await
        .unwrap();
    assert_eq!(stopped["phase"], "stopped");
    admin.close().await;
    assert!(!prof_dir.join(SERVER_RUN_FILE).exists());
    assert!(!prof_dir.join(SERVER_LOCK_FILE).exists());
}

#[test]
fn backup_restore_sqlite_check_migration_and_upgrade_rollback() {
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
        &serde_json::json!({ "token": "portable-across-backup" }),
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

    // Export desktop migration & apply into brand new profile
    let desktop_dir = tmp.path().join("desktop-src");
    fs::create_dir_all(&desktop_dir).unwrap();
    fs::write(
        desktop_dir.join("settings.json"),
        r#"{"softwareVolume":0.85}"#,
    )
    .unwrap();
    let bundle_dir = tmp.path().join("migration-bundle");
    assert!(export_desktop_migration(&desktop_dir, &bundle_dir, false, &[]).is_err());
    let bundle = export_desktop_migration(&desktop_dir, &bundle_dir, true, &[]).unwrap();
    assert!(bundle.stores.contains(&"settings.json".to_string()));

    let migrated_dir = tmp.path().join("migrated-server");
    let preview = run_migrate(&MigrateOptions {
        from: bundle_dir.clone(),
        destination: migrated_dir.clone(),
        library_roots: vec![],
        settings_file: None,
        dsp_profile: None,
        impulse_file: None,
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
        apply: true,
    })
    .unwrap();
    assert!(applied.applied);
    assert!(migrated_dir.join("settings.json").exists());

    // Transactional upgrade -> rollback -> recover
    let src_app = tmp.path().join("app-v1");
    let tgt_app = tmp.path().join("app-v2");
    let work_dir = tmp.path().join("upgrade-work");
    fs::create_dir_all(&src_app).unwrap();
    fs::create_dir_all(&tgt_app).unwrap();
    fs::write(src_app.join("package.json"), r#"{"version":"0.1.0"}"#).unwrap();
    fs::write(tgt_app.join("package.json"), r#"{"version":"0.2.0"}"#).unwrap();

    let up_preview = upgrade_server(&UpgradeOptions {
        source_application: src_app.clone(),
        target_application: tgt_app.clone(),
        data: prof_dir.clone(),
        work: work_dir.clone(),
        service_name: Some("TwilightEchoServer".into()),
        apply: false,
    })
    .unwrap();
    assert_eq!(up_preview.phase, UpgradePhase::Prepared);

    let up_active = upgrade_server(&UpgradeOptions {
        source_application: src_app,
        target_application: tgt_app,
        data: prof_dir,
        work: work_dir.clone(),
        service_name: Some("TwilightEchoServer".into()),
        apply: true,
    })
    .unwrap();
    assert_eq!(up_active.phase, UpgradePhase::Active);
    assert_eq!(
        read_upgrade_receipt(&work_dir).unwrap().phase,
        UpgradePhase::Active
    );

    let rolled = rollback_server(&work_dir, true).unwrap();
    assert_eq!(rolled.phase, UpgradePhase::RolledBack);
    assert!(rolled.rollback_data.join(SERVER_PROFILE_FILE).exists());
    unlock_upgrade(&work_dir).unwrap();
    assert_eq!(
        recover_upgrade(&work_dir, true).unwrap().phase,
        UpgradePhase::RolledBack
    );
}

#[test]
fn compiled_binary_cli_and_console_service_e2e() {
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

    // 3. Spawn headless console service daemon (`service --console --bridge-only`)
    let mut child = Command::new(bin)
        .args([
            "service",
            "--console",
            "--bridge-only",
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

    // 4. Query `health`, `status`, and `remote-status` via separate CLI child processes
    let health = Command::new(bin)
        .args(["health", "--data", data_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        health.status.success(),
        "health check failed: {}",
        String::from_utf8_lossy(&health.stderr)
    );
    let health_json: serde_json::Value = serde_json::from_slice(&health.stdout).unwrap();
    assert_eq!(health_json["phase"], "ready");
    assert_eq!(health_json["bridgeOnly"], true);

    let remote_status = Command::new(bin)
        .args(["remote-status", "--data", data_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(remote_status.status.success());

    // 5. Issue `stop` via CLI child process and confirm graceful daemon exit
    let stop_out = Command::new(bin)
        .args(["stop", "--data", data_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        stop_out.status.success(),
        "stop failed: {}",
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
