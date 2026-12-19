use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, Notify};
use twilight_plugins::ncm::gateway::{NcmGatewayConfig, PureRustNcmGateway};
use twilight_plugins::proxy::{ProxyAwareHttpClient, ProxyConfig, ProxyMode};
use twilight_plugins::runtime::host_api::async_trait_shim::{BoxFuture, HostServices};
use twilight_plugins::runtime::manager::{PluginManager, PluginManagerConfig};
use twilight_plugins::runtime::worker_protocol::{
    ChildToParent, MAX_LARGE_FRAME_BYTES, ParentToChild, WireErrorKind, WorkerInitConfig,
    read_framed_json, write_framed_json,
};
use twilight_plugins::{
    PluginError, PluginIsolationMode, PluginStatePersistence, PluginWorkerHealthState,
    ProviderCallOptions, TwilightPluginManifest, TwilightPluginStateRecord, TwilightPluginStatus,
    TwilightUiContribution, locate_plugin_host_exe,
};

#[derive(Default)]
struct TestHostServices {
    player_calls: Mutex<Vec<String>>,
    clipboard: Mutex<String>,
    ui_contribs: Mutex<Vec<TwilightUiContribution>>,
    app_settings: Mutex<serde_json::Map<String, Value>>,
}

impl HostServices for TestHostServices {
    fn player_get_state(&self) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async {
            self.player_calls.lock().await.push("getState".into());
            Ok(json!({ "isPlaying": true, "position": 42.0 }))
        })
    }

    fn clipboard_write_text(&self, text: String) -> BoxFuture<'_, twilight_plugins::Result<()>> {
        Box::pin(async move {
            *self.clipboard.lock().await = text;
            Ok(())
        })
    }

    fn clipboard_read_text(&self) -> BoxFuture<'_, twilight_plugins::Result<String>> {
        Box::pin(async move { Ok(self.clipboard.lock().await.clone()) })
    }

    fn app_settings_update(&self, patch: Value) -> BoxFuture<'_, twilight_plugins::Result<Value>> {
        Box::pin(async move {
            let mut map = self.app_settings.lock().await;
            if let Some(obj) = patch.as_object() {
                for (k, v) in obj {
                    map.insert(k.clone(), v.clone());
                }
            }
            Ok(Value::Object(map.clone()))
        })
    }

    fn register_ui_contribution(
        &self,
        _plugin_id: &str,
        contribution: TwilightUiContribution,
    ) -> BoxFuture<'_, twilight_plugins::Result<()>> {
        Box::pin(async move {
            self.ui_contribs.lock().await.push(contribution);
            Ok(())
        })
    }
}

fn write_test_plugin(root: &Path, id: &str, main_js: &str, permissions: &[&str]) {
    fs::create_dir_all(root).unwrap();
    fs::write(
        root.join("plugin.json"),
        json!({
            "id": id,
            "name": "Isolation Probe",
            "version": "1.0.0",
            "description": "Worker isolation test plugin",
            "author": "Echo",
            "license": "MIT",
            "type": ["provider", "tool", "ui"],
            "main": "index.js",
            "engines": { "twilightEcho": "^0.1.0" },
            "apiVersion": 4,
            "permissions": permissions
        })
        .to_string(),
    )
    .unwrap();
    fs::write(root.join("index.js"), main_js).unwrap();
}

fn persist_enabled(state_file: &Path, id: &str) {
    PluginStatePersistence::new(state_file)
        .save(&BTreeMap::from([(
            id.to_string(),
            TwilightPluginStateRecord {
                enabled: true,
                installed_at: "2026-11-25T00:00:00Z".into(),
                updated_at: "2026-11-25T00:00:00Z".into(),
                source: twilight_plugins::types::TwilightPluginSource::Directory,
                active_version: Some("1.0.0".into()),
                last_error: None,
                native_dsp_parameters: None,
            },
        )]))
        .unwrap();
}

fn make_manager(
    tmp: &TempDir,
    host_services: Option<Arc<dyn HostServices>>,
    mode: PluginIsolationMode,
) -> PluginManager {
    default_manager(tmp, host_services).with_isolation_mode(mode)
}

fn default_manager(tmp: &TempDir, host_services: Option<Arc<dyn HostServices>>) -> PluginManager {
    let http = ProxyAwareHttpClient::new(ProxyConfig {
        mode: ProxyMode::Off,
        ..Default::default()
    })
    .unwrap();
    let gw = PureRustNcmGateway::new(http.clone(), NcmGatewayConfig::default());
    PluginManager::new(
        PluginManagerConfig {
            plugins_dir: tmp.path().join("plugins"),
            bundled_plugins_dir: None,
            data_root: tmp.path().join("data"),
            state_file: tmp.path().join("states.json"),
            host_version: "0.1.0".into(),
            allow_loopback_http: true,
            idle_hibernate_ms: 60_000,
            official_ncm_login_available: false,
        },
        http,
        gw,
        host_services,
    )
}

#[cfg(windows)]
fn kill_pid(pid: u32) {
    use std::ffi::c_void;
    const PROCESS_TERMINATE: u32 = 0x0001;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32)
            -> *mut c_void;
        fn TerminateProcess(h_process: *mut c_void, u_exit_code: u32) -> i32;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if !h.is_null() {
            let _ = TerminateProcess(h, 137);
            let _ = CloseHandle(h);
        }
    }
}

#[cfg(not(windows))]
fn kill_pid(pid: u32) {
    let _ = std::process::Command::new("kill")
        .args(["-9", &pid.to_string()])
        .status();
}

#[tokio::test]
async fn strict_worker_runs_in_distinct_pid_with_reverse_rpc_and_eval_hooks() {
    assert!(
        locate_plugin_host_exe().is_some(),
        "twilight-plugin-host binary must be built for isolation tests"
    );

    let tmp = TempDir::new().unwrap();
    let pid_str = "com.example.worker.probe";
    write_test_plugin(
        &tmp.path().join("plugins").join(pid_str),
        pid_str,
        r#"
let stateCounter = 10;
module.exports = {
  async activate(ctx) {
    await ctx.twilight.ui.register({
      id: 'probe-sidebar',
      kind: 'sidebarPage',
      title: 'Probe Page'
    });
    ctx.twilight.commands.register('probe.ping', async (arg) => {
      stateCounter += 1;
      const p = await ctx.twilight.player.getState();
      await ctx.twilight.clipboard.writeText('from-worker:' + (arg || 'ok'));
      const clip = await ctx.twilight.clipboard.readText();
      await ctx.twilight.appSettings.update({ workerVisited: true });
      return { counter: stateCounter, player: p, clip };
    });
    await ctx.twilight.mediaProviders.register({
      id: 'probe',
      name: 'Probe',
      async searchSongs(q) {
        await ctx.twilight.settings.set('lastQuery', q);
        const saved = await ctx.twilight.settings.get('lastQuery');
        return { query: q, saved, counter: stateCounter };
      }
    });
  }
};
"#,
        &[
            "network",
            "settings",
            "player:observe",
            "clipboard",
            "app:settings",
            "ui:inject",
        ],
    );
    persist_enabled(&tmp.path().join("states.json"), pid_str);

    let host_svc = Arc::new(TestHostServices::default());
    let mgr = make_manager(&tmp, Some(host_svc.clone()), PluginIsolationMode::StrictWorker);
    mgr.discover_plugins().await.unwrap();
    mgr.ensure_plugin_active(pid_str).await.unwrap();

    let diags = mgr.worker_diagnostics(Some(pid_str)).await;
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].isolation_mode, "subprocess");
    assert_eq!(diags[0].health_state, PluginWorkerHealthState::Running);
    assert!(diags[0].alive);
    let worker_pid = diags[0].pid.expect("worker must report OS PID");
    assert_ne!(worker_pid, std::process::id(), "worker must be in a separate OS process");

    // HostServices reverse-RPC + command execution
    let cmd_res = mgr
        .invoke_command(pid_str, "probe.ping", &[json!("hello")])
        .await
        .unwrap();
    assert_eq!(cmd_res["counter"], 11);
    assert_eq!(cmd_res["player"]["isPlaying"], true);
    assert_eq!(cmd_res["clip"], "from-worker:hello");
    assert_eq!(host_svc.player_calls.lock().await.as_slice(), &["getState"]);
    assert_eq!(host_svc.ui_contribs.lock().await.len(), 1);
    assert_eq!(mgr.list_ui_contributions().await.len(), 1);
    assert_eq!(mgr.list_registered_providers().await.len(), 1);

    // Settings reverse-RPC visible in parent settings repository
    let search_res = mgr
        .invoke_provider(pid_str, "probe", "searchSongs", &[json!("debussy")], None)
        .await
        .unwrap();
    assert_eq!(search_res["saved"], "debussy");
    assert_eq!(
        mgr.settings_repository().get(pid_str, "lastQuery").unwrap(),
        Some(json!("debussy"))
    );

    // M4-3 clean eval hooks inside isolated worker & ephemeral worker
    let eval_res = mgr
        .eval_plugin_js(pid_str, "Promise.resolve(6 * 7)", Some(Duration::from_secs(3)))
        .await
        .unwrap();
    assert_eq!(eval_res, json!(42));

    let eph_res = mgr
        .eval_ephemeral_js("ytm-decipher", "(() => ({ sig: 'abc' + 123 }))()", Duration::from_secs(3))
        .await
        .unwrap();
    assert_eq!(eph_res["sig"], "abc123");

    mgr.shutdown_all().await;
    let diags_after = mgr.worker_diagnostics(Some(pid_str)).await;
    assert!(!diags_after[0].alive);
}

#[tokio::test]
async fn worker_crash_auto_recovers_and_crash_loop_trips_until_explicit_restart() {
    let tmp = TempDir::new().unwrap();
    let pid_str = "com.example.worker.crash";
    write_test_plugin(
        &tmp.path().join("plugins").join(pid_str),
        pid_str,
        r#"
module.exports = {
  activate(ctx) {
    ctx.twilight.mediaProviders.register({
      id: 'crash',
      name: 'Crash',
      searchSongs(v) { return { ok: true, echo: v }; }
    });
  }
};
"#,
        &["network"],
    );
    persist_enabled(&tmp.path().join("states.json"), pid_str);

    let mgr = make_manager(&tmp, None, PluginIsolationMode::StrictWorker);
    mgr.discover_plugins().await.unwrap();
    mgr.ensure_plugin_active(pid_str).await.unwrap();

    let pid1 = mgr.worker_diagnostics(Some(pid_str)).await[0]
        .pid
        .expect("worker pid1");
    let rev0 = mgr.runtime_revision();

    // Crash 1: kill worker externally and wait for crash notification
    let mut rx = mgr.subscribe_runtime_events();
    kill_pid(pid1);
    let ev1 = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(e) = rx.recv().await
                && e.plugin_id == pid_str
                && e.kind == "crashed"
            {
                break e;
            }
        }
    })
    .await
    .expect("expected crash event");
    assert_eq!(ev1.kind, "crashed");
    assert!(mgr.runtime_revision() > rev0);
    // Immediately upon receiving the crash event (with zero sleep), descriptors must already
    // reflect Failed + error so UI runtime_revision pollers never see stale Enabled state.
    let desc_crashed = mgr.list_descriptors().await;
    assert_eq!(desc_crashed[0].status, TwilightPluginStatus::Failed);
    assert!(desc_crashed[0].error.is_some());

    let d1 = mgr.worker_diagnostics(Some(pid_str)).await;
    assert_eq!(d1[0].crash_count, 1);
    assert!(!d1[0].alive);
    assert!(!d1[0].crash_loop_tripped);

    // Next call auto-recovers into a new PID!
    let recovered = mgr
        .invoke_provider(pid_str, "crash", "searchSongs", &[json!("wake")], None)
        .await
        .unwrap();
    assert_eq!(recovered["echo"], "wake");
    let pid2 = mgr.worker_diagnostics(Some(pid_str)).await[0]
        .pid
        .expect("worker pid2");
    assert_ne!(pid1, pid2);
    assert_eq!(mgr.worker_diagnostics(Some(pid_str)).await[0].restart_count, 1);

    // Crash 2 + Crash 3 within 60s -> trips crash-loop protection!
    kill_pid(pid2);
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(e) = rx.recv().await
                && e.plugin_id == pid_str
                && e.kind == "crashed"
            {
                break;
            }
        }
    })
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    mgr.ensure_plugin_active(pid_str).await.unwrap();
    let pid3 = mgr.worker_diagnostics(Some(pid_str)).await[0].pid.unwrap();
    kill_pid(pid3);
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(e) = rx.recv().await
                && e.plugin_id == pid_str
                && e.kind == "crash-loop"
            {
                break;
            }
        }
    })
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;

    let d_loop = mgr.worker_diagnostics(Some(pid_str)).await;
    assert_eq!(d_loop[0].crash_count, 3);
    assert!(d_loop[0].crash_loop_tripped);
    assert_eq!(d_loop[0].health_state, PluginWorkerHealthState::CrashLoop);

    // Auto-restart is now blocked by crash-loop guard
    let blocked_err = mgr
        .invoke_provider(pid_str, "crash", "searchSongs", &[json!("blocked")], None)
        .await
        .unwrap_err();
    assert!(
        matches!(blocked_err, PluginError::CircuitOpen(_)),
        "expected CircuitOpen when crash-loop tripped, got: {blocked_err}"
    );

    // Explicit restart_plugin clears crash-loop and spawns a healthy worker PID
    let restarted_desc = mgr.restart_plugin(pid_str).await.unwrap();
    assert_eq!(restarted_desc.status, TwilightPluginStatus::Enabled);
    assert!(restarted_desc.error.is_none());
    let after_restart = mgr
        .invoke_provider(pid_str, "crash", "searchSongs", &[json!("healthy")], None)
        .await
        .unwrap();
    assert_eq!(after_restart["echo"], "healthy");
    let pid4 = mgr.worker_diagnostics(Some(pid_str)).await[0].pid.unwrap();
    assert_ne!(pid4, pid3);

    mgr.shutdown_all().await;
}

#[tokio::test]
async fn infinite_js_loop_and_memory_ceiling_are_contained_in_worker() {
    let tmp = TempDir::new().unwrap();
    let pid_str = "com.example.worker.limits";
    write_test_plugin(
        &tmp.path().join("plugins").join(pid_str),
        pid_str,
        r#"
module.exports = {
  activate(ctx) {
    ctx.twilight.mediaProviders.register({
      id: 'limits',
      name: 'Limits',
      searchSongs(mode) {
        if (mode === 'loop') {
          while (true) {}
        }
        if (mode === 'oom') {
          const arrays = [];
          while (true) {
            arrays.push(new Uint8Array(8 * 1024 * 1024));
          }
        }
        return { ok: true };
      }
    });
  }
};
"#,
        &["network"],
    );
    persist_enabled(&tmp.path().join("states.json"), pid_str);

    let mgr = make_manager(&tmp, None, PluginIsolationMode::StrictWorker);
    mgr.discover_plugins().await.unwrap();
    mgr.ensure_plugin_active(pid_str).await.unwrap();

    // 1. Infinite loop hits timeout watchdog cleanly without hanging parent
    let t0 = std::time::Instant::now();
    let timeout_err = mgr
        .invoke_provider_with_options(
            pid_str,
            "limits",
            "searchSongs",
            &[json!("loop")],
            ProviderCallOptions {
                timeout_override: Some(Duration::from_millis(180)),
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
    assert!(
        matches!(timeout_err, PluginError::Timeout(_)),
        "expected Timeout error, got: {timeout_err}"
    );
    assert!(t0.elapsed() < Duration::from_secs(3));

    // 2. Unbounded memory allocation fails cleanly inside worker without crashing parent
    let oom_err = mgr
        .invoke_provider_with_options(
            pid_str,
            "limits",
            "searchSongs",
            &[json!("oom")],
            ProviderCallOptions {
                timeout_override: Some(Duration::from_secs(5)),
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
    assert!(
        matches!(oom_err, PluginError::Runtime(_) | PluginError::Timeout(_)),
        "expected contained OOM error, got: {oom_err}"
    );

    // 3. Parent remains completely healthy and subsequent valid RPC works (resetting circuit if needed)
    let _ = mgr.reset_plugin_circuit(pid_str).await;
    let ok = mgr
        .invoke_provider(pid_str, "limits", "searchSongs", &[json!("ok")], None)
        .await
        .unwrap();
    assert_eq!(ok["ok"], true);

    mgr.shutdown_all().await;
}

#[tokio::test]
async fn metadata_rpc_drop_propagates_cancel_rpc_across_worker_ipc() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let started = Arc::new(Notify::new());
    let disconnected = Arc::new(Notify::new());
    let st_cl = Arc::clone(&started);
    let dc_cl = Arc::clone(&disconnected);

    let srv = tokio::spawn(async move {
        if let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            st_cl.notify_one();
            let mut probe = [0u8; 16];
            loop {
                match sock.read(&mut probe).await {
                    Ok(0) | Err(_) => {
                        dc_cl.notify_one();
                        break;
                    }
                    _ => {}
                }
            }
            let _ = sock.write_all(b"").await;
        }
    });

    let tmp = TempDir::new().unwrap();
    let pid_str = "com.example.worker.cancel";
    write_test_plugin(
        &tmp.path().join("plugins").join(pid_str),
        pid_str,
        &format!(
            r#"
module.exports = {{
  activate(ctx) {{
    ctx.twilight.mediaProviders.register({{
      id: 'cancel',
      name: 'Cancel',
      async searchSongs(_q, opts) {{
        const res = await fetch('http://{addr}/slow', {{ signal: opts && opts.signal }});
        return await res.json();
      }}
    }});
  }}
}};
"#
        ),
        &["network"],
    );
    persist_enabled(&tmp.path().join("states.json"), pid_str);

    let mgr = make_manager(&tmp, None, PluginIsolationMode::StrictWorker);
    mgr.discover_plugins().await.unwrap();
    mgr.ensure_plugin_active(pid_str).await.unwrap();

    let args = [json!("probe")];
    let mut pending = Box::pin(mgr.invoke_metadata_provider(pid_str, "cancel", "searchSongs", &args));
    tokio::select! {
        r = &mut pending => panic!("unexpectedly finished: {r:?}"),
        r = tokio::time::timeout(Duration::from_secs(5), started.notified()) => r.unwrap(),
    }
    drop(pending);
    tokio::time::timeout(Duration::from_secs(3), disconnected.notified())
        .await
        .expect("CancelRpc did not abort worker fetch socket");

    mgr.shutdown_all().await;
    srv.abort();
}

#[tokio::test]
async fn auto_mode_falls_back_when_binary_missing_while_strict_worker_errors() {
    let tmp = TempDir::new().unwrap();
    let pid_str = "com.example.worker.fallback";
    write_test_plugin(
        &tmp.path().join("plugins").join(pid_str),
        pid_str,
        r#"
module.exports = {
  activate(ctx) {
    ctx.twilight.mediaProviders.register({
      id: 'fb',
      name: 'Fallback',
      searchSongs(v) { return { modeOk: true, v }; }
    });
  }
};
"#,
        &["network"],
    );
    persist_enabled(&tmp.path().join("states.json"), pid_str);

    // 1. StrictWorker with missing worker binary -> must return Runtime error, never degrade!
    let strict_mgr = make_manager(&tmp, None, PluginIsolationMode::StrictWorker)
        .with_worker_exe_override(Some(PathBuf::from("nonexistent_twilight_plugin_host.exe")));
    strict_mgr.discover_plugins().await.unwrap();
    let err = strict_mgr.ensure_plugin_active(pid_str).await.unwrap_err();
    assert!(strict_mgr.eval_ephemeral_js("missing", "1", Duration::from_secs(1)).await.is_err());
    let status = strict_mgr.worker_diagnostics(Some(pid_str)).await;
    assert!(!status[0].alive && status[0].pid.is_none());
    assert!(status[0].last_error.as_deref().unwrap().contains("repair"));
    let default = default_manager(&tmp, None).with_worker_exe_override(None);
    if cfg!(debug_assertions) {
        assert_eq!(default.isolation_mode(), PluginIsolationMode::Auto);
    } else {
        assert_eq!(default.isolation_mode(), PluginIsolationMode::StrictWorker);
        default.discover_plugins().await.unwrap();
        assert!(default.ensure_plugin_active(pid_str).await.is_err());
        assert!(default.eval_ephemeral_js("missing", "1", Duration::from_secs(1)).await.is_err());
    }
    default.shutdown_all().await;
    assert!(
        matches!(err, PluginError::Runtime(_)),
        "StrictWorker must fail with Runtime when worker binary missing, got: {err}"
    );
    strict_mgr.shutdown_all().await;

    // 2. Auto with missing worker binary -> cleanly falls back to in-process
    let auto_mgr = make_manager(&tmp, None, PluginIsolationMode::Auto)
        .with_worker_exe_override(None);
    auto_mgr.discover_plugins().await.unwrap();
    let out = auto_mgr
        .invoke_provider(pid_str, "fb", "searchSongs", &[json!("ok")], None)
        .await
        .unwrap();
    assert_eq!(out["modeOk"], true);
    let diags = auto_mgr.worker_diagnostics(Some(pid_str)).await;
    assert_eq!(diags[0].isolation_mode, "in-process");
    assert_eq!(diags[0].health_state, PluginWorkerHealthState::InProcessFallback);
    assert!(diags[0].pid.is_none());

    let eph = auto_mgr
        .eval_ephemeral_js("fb-eph", "10 + 25", Duration::from_secs(2))
        .await
        .unwrap();
    assert_eq!(eph, json!(35));

    auto_mgr.shutdown_all().await;
}

#[tokio::test]
async fn strict_worker_idle_hibernation_and_lazy_wake_into_new_pid() {
    let tmp = TempDir::new().unwrap();
    let pid_str = "com.example.worker.hibernate";
    write_test_plugin(
        &tmp.path().join("plugins").join(pid_str),
        pid_str,
        r#"
module.exports = {
  activate(ctx) {
    ctx.twilight.mediaProviders.register({
      id: 'hib',
      name: 'Hibernate',
      searchSongs() { return { awake: true }; }
    });
  }
};
"#,
        &["network"],
    );
    persist_enabled(&tmp.path().join("states.json"), pid_str);

    let mgr = make_manager(&tmp, None, PluginIsolationMode::StrictWorker);
    mgr.discover_plugins().await.unwrap();
    let r1 = mgr
        .invoke_provider(pid_str, "hib", "searchSongs", &[], None)
        .await
        .unwrap();
    assert_eq!(r1["awake"], true);
    let pid1 = mgr.worker_diagnostics(Some(pid_str)).await[0].pid.unwrap();

    let far_future = (chrono::Utc::now().timestamp_millis() as u64) + 1_000_000;
    let hibernated = mgr.hibernate_idle_plugins(far_future).await;
    assert_eq!(hibernated, vec![pid_str]);
    let d_hib = mgr.worker_diagnostics(Some(pid_str)).await;
    assert_eq!(d_hib[0].health_state, PluginWorkerHealthState::Hibernated);
    assert!(!d_hib[0].alive);

    let r2 = mgr
        .invoke_provider(pid_str, "hib", "searchSongs", &[], None)
        .await
        .unwrap();
    assert_eq!(r2["awake"], true);
    let pid2 = mgr.worker_diagnostics(Some(pid_str)).await[0].pid.unwrap();
    assert_ne!(pid1, pid2);

    mgr.shutdown_all().await;
}

#[tokio::test]
async fn post_crash_explicit_restart_increments_restart_count_once() {
    let tmp = TempDir::new().unwrap();
    let pid_str = "com.example.worker.restartonce";
    write_test_plugin(
        &tmp.path().join("plugins").join(pid_str),
        pid_str,
        r#"
module.exports = {
  activate(ctx) {
    ctx.twilight.mediaProviders.register({
      id: 'rst',
      name: 'Restart',
      searchSongs() { return { ok: true }; }
    });
  }
};
"#,
        &["network"],
    );
    persist_enabled(&tmp.path().join("states.json"), pid_str);

    let mgr = make_manager(&tmp, None, PluginIsolationMode::StrictWorker);
    mgr.discover_plugins().await.unwrap();
    mgr.ensure_plugin_active(pid_str).await.unwrap();

    let pid1 = mgr.worker_diagnostics(Some(pid_str)).await[0].pid.unwrap();
    let mut rx = mgr.subscribe_runtime_events();
    kill_pid(pid1);
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(e) = rx.recv().await
                && e.plugin_id == pid_str
                && e.kind == "crashed"
            {
                break;
            }
        }
    })
    .await
    .unwrap();

    let desc = mgr.restart_plugin(pid_str).await.unwrap();
    assert_eq!(desc.status, TwilightPluginStatus::Enabled);
    let diags = mgr.worker_diagnostics(Some(pid_str)).await;
    assert_eq!(diags[0].crash_count, 1);
    assert_eq!(
        diags[0].restart_count, 1,
        "1 post-crash restart_plugin() must increment restart_count by 1, not 2"
    );

    mgr.shutdown_all().await;
}

#[tokio::test]
async fn js_stack_overflow_returns_runtime_error_across_ephemeral_strict_worker_and_in_process() {
    let tmp = TempDir::new().unwrap();
    let pid_str = "com.example.worker.stackoverflow";
    write_test_plugin(
        &tmp.path().join("plugins").join(pid_str),
        pid_str,
        "module.exports = { activate() {} };",
        &[],
    );
    persist_enabled(&tmp.path().join("states.json"), pid_str);

    let recursion_js = "function f(){ return f() + 1; } f();";

    // 1. Ephemeral worker
    let strict_mgr = make_manager(&tmp, None, PluginIsolationMode::StrictWorker);
    strict_mgr.discover_plugins().await.unwrap();
    let eph_err = strict_mgr
        .eval_ephemeral_js("stack-eph", recursion_js, Duration::from_secs(3))
        .await
        .unwrap_err();
    assert!(
        matches!(eph_err, PluginError::Runtime(_)),
        "expected Runtime stack error in ephemeral worker, got: {eph_err}"
    );
    assert!(
        !eph_err.to_string().contains("-1073741571")
            && !eph_err.to_string().contains("overflowed its stack"),
        "ephemeral worker must throw JS stack error instead of OS STATUS_STACK_OVERFLOW: {eph_err}"
    );

    // 2. Active StrictWorker plugin (must stay alive with crash_count == 0)
    strict_mgr.ensure_plugin_active(pid_str).await.unwrap();
    let plugin_err = strict_mgr
        .eval_plugin_js(pid_str, recursion_js, Some(Duration::from_secs(3)))
        .await
        .unwrap_err();
    assert!(
        matches!(plugin_err, PluginError::Runtime(_)),
        "expected Runtime stack error in StrictWorker, got: {plugin_err}"
    );
    let diags = strict_mgr.worker_diagnostics(Some(pid_str)).await;
    assert!(diags[0].alive, "StrictWorker must stay alive after JS stack overflow");
    assert_eq!(diags[0].crash_count, 0);
    assert_eq!(
        strict_mgr
            .eval_plugin_js(pid_str, "1 + 2", Some(Duration::from_secs(3)))
            .await
            .unwrap(),
        json!(3)
    );
    strict_mgr.shutdown_all().await;

    // 3. InProcess fallback mode (must NOT crash the host process!)
    let in_proc_mgr = make_manager(&tmp, None, PluginIsolationMode::InProcess);
    in_proc_mgr.discover_plugins().await.unwrap();
    let inproc_eph_err = in_proc_mgr
        .eval_ephemeral_js("stack-inproc", recursion_js, Duration::from_secs(3))
        .await
        .unwrap_err();
    assert!(
        matches!(inproc_eph_err, PluginError::Runtime(_)),
        "expected Runtime stack error in InProcess ephemeral eval, got: {inproc_eph_err}"
    );
    let inproc_plugin_err = in_proc_mgr
        .eval_plugin_js(pid_str, recursion_js, Some(Duration::from_secs(3)))
        .await
        .unwrap_err();
    assert!(
        matches!(inproc_plugin_err, PluginError::Runtime(_)),
        "expected Runtime stack error in InProcess plugin eval, got: {inproc_plugin_err}"
    );
    in_proc_mgr.shutdown_all().await;
}

#[tokio::test]
async fn eval_js_non_json_serializable_values_fail_immediately_instead_of_hanging() {
    let tmp = TempDir::new().unwrap();
    let pid_str = "com.example.worker.jsonerr";
    write_test_plugin(
        &tmp.path().join("plugins").join(pid_str),
        pid_str,
        "module.exports = { activate() {} };",
        &[],
    );
    persist_enabled(&tmp.path().join("states.json"), pid_str);

    let cases = [
        ("circular", "(() => { const a = {}; a.self = a; return a; })()"),
        ("bigint", "123n"),
        ("toJSON", "({ toJSON() { throw new Error('boom'); } })"),
    ];

    let strict_mgr = make_manager(&tmp, None, PluginIsolationMode::StrictWorker);
    strict_mgr.discover_plugins().await.unwrap();
    strict_mgr.ensure_plugin_active(pid_str).await.unwrap();

    for (label, js) in cases {
        let t0 = std::time::Instant::now();
        let err = strict_mgr
            .eval_ephemeral_js(label, js, Duration::from_secs(5))
            .await
            .unwrap_err();
        assert!(
            matches!(err, PluginError::Runtime(_)),
            "ephemeral `{label}` expected Runtime, got: {err}"
        );
        assert!(
            t0.elapsed() < Duration::from_secs(1),
            "ephemeral `{label}` hung for {:?}",
            t0.elapsed()
        );

        let t1 = std::time::Instant::now();
        let err2 = strict_mgr
            .eval_plugin_js(pid_str, js, Some(Duration::from_secs(5)))
            .await
            .unwrap_err();
        assert!(
            matches!(err2, PluginError::Runtime(_)),
            "StrictWorker `{label}` expected Runtime, got: {err2}"
        );
        assert!(
            t1.elapsed() < Duration::from_secs(1),
            "StrictWorker `{label}` hung for {:?}",
            t1.elapsed()
        );
    }
    strict_mgr.shutdown_all().await;

    let inproc_mgr = make_manager(&tmp, None, PluginIsolationMode::InProcess);
    inproc_mgr.discover_plugins().await.unwrap();
    for (label, js) in cases {
        let t0 = std::time::Instant::now();
        let err = inproc_mgr
            .eval_ephemeral_js(label, js, Duration::from_secs(5))
            .await
            .unwrap_err();
        assert!(
            matches!(err, PluginError::Runtime(_)),
            "InProcess ephemeral `{label}` expected Runtime, got: {err}"
        );
        assert!(
            t0.elapsed() < Duration::from_secs(1),
            "InProcess ephemeral `{label}` hung for {:?}",
            t0.elapsed()
        );
    }
    inproc_mgr.shutdown_all().await;
}

#[cfg(windows)]
#[tokio::test]
async fn call_bridge_on_ephemeral_worker_and_immediate_cancel_rpc_behave_cleanly() {
    use tokio::net::windows::named_pipe::ServerOptions;

    let exe = locate_plugin_host_exe().expect("twilight-plugin-host must exist");
    let pipe_name = format!(
        r"\\.\pipe\twilight-plugin-host-probe-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or(1)
    );
    let server = ServerOptions::new()
        .first_pipe_instance(true)
        .create(&pipe_name)
        .unwrap();

    let mut child = tokio::process::Command::new(&exe)
        .args(["--pipe", &pipe_name, "--parent-pid", &std::process::id().to_string()])
        .spawn()
        .unwrap();

    tokio::time::timeout(Duration::from_secs(5), server.connect())
        .await
        .unwrap()
        .unwrap();
    let (mut reader, mut writer) = tokio::io::split(server);

    let tmp = TempDir::new().unwrap();
    let manifest: TwilightPluginManifest = serde_json::from_value(json!({
        "id": "__ephemeral__.probe",
        "name": "Ephemeral",
        "version": "1.0.0",
        "description": "probe",
        "author": "test",
        "license": "MIT",
        "type": ["tool"],
        "engines": { "twilightEcho": ">=0.1.0" },
        "apiVersion": 4,
        "permissions": []
    }))
    .unwrap();

    write_framed_json(
        &mut writer,
        &ParentToChild::Init(Box::new(WorkerInitConfig {
            ephemeral: true,
            manifest,
            plugin_root: tmp.path().to_path_buf(),
            data_dir: tmp.path().to_path_buf(),
            log_path: None,
            allow_loopback_http: false,
            official_ncm_login_available: false,
            enable_qqmusic_official_login: false,
        external_qishui_qr_backend: false,
            memory_limit_bytes: 64 * 1024 * 1024,
            max_stack_size_bytes: 256 * 1024,
            activation_timeout_ms: 5_000,
            rpc_timeout_ms: 5_000,
        })),
        MAX_LARGE_FRAME_BYTES,
    )
    .await
    .unwrap();

    let ready: ChildToParent =
        tokio::time::timeout(Duration::from_secs(5), read_framed_json(&mut reader, MAX_LARGE_FRAME_BYTES))
            .await
            .unwrap()
            .unwrap();
    assert!(matches!(ready, ChildToParent::Ready { .. }));

    // 1. CallBridge on ephemeral runner must return an explicit InvalidInput error instead of panicking!
    write_framed_json(
        &mut writer,
        &ParentToChild::CallBridge {
            id: 42,
            bridge_fn: "__invokeProvider".into(),
            params: json!([]),
            timeout_ms: 1_000,
        },
        MAX_LARGE_FRAME_BYTES,
    )
    .await
    .unwrap();

    let resp: ChildToParent =
        tokio::time::timeout(Duration::from_secs(2), read_framed_json(&mut reader, MAX_LARGE_FRAME_BYTES))
            .await
            .unwrap()
            .unwrap();
    match resp {
        ChildToParent::RpcResponse { id, result, .. } => {
            assert_eq!(id, 42);
            let err = result.unwrap_err();
            assert_eq!(err.kind, WireErrorKind::InvalidInput);
        }
        other => panic!("expected RpcResponse error for CallBridge on ephemeral runner, got {other:?}"),
    }

    // 2. Immediate CancelRpc before EvalJs task runs must abort promptly with Aborted
    let t_imm = std::time::Instant::now();
    write_framed_json(
        &mut writer,
        &ParentToChild::EvalJs {
            id: 99,
            source: "while (true) {}".into(),
            timeout_ms: 10_000,
        },
        MAX_LARGE_FRAME_BYTES,
    )
    .await
    .unwrap();
    write_framed_json(&mut writer, &ParentToChild::CancelRpc { id: 99 }, MAX_LARGE_FRAME_BYTES)
        .await
        .unwrap();

    let cancel_resp: ChildToParent =
        tokio::time::timeout(Duration::from_secs(2), read_framed_json(&mut reader, MAX_LARGE_FRAME_BYTES))
            .await
            .unwrap()
            .unwrap();
    assert!(
        t_imm.elapsed() < Duration::from_secs(1),
        "immediate ephemeral CancelRpc took {:?}",
        t_imm.elapsed()
    );
    match cancel_resp {
        ChildToParent::RpcResponse { id, result, .. } => {
            assert_eq!(id, 99);
            let err = result.unwrap_err();
            assert_eq!(
                err.kind,
                WireErrorKind::Aborted,
                "cancelled ephemeral EvalJs must return Aborted, got {err:?}"
            );
        }
        other => panic!("expected RpcResponse for cancelled EvalJs, got {other:?}"),
    }

    // 3. Mid-loop CancelRpc (100ms after EvalJs starts) on ephemeral worker also returns Aborted promptly
    let t_mid = std::time::Instant::now();
    write_framed_json(
        &mut writer,
        &ParentToChild::EvalJs {
            id: 100,
            source: "while (true) {}".into(),
            timeout_ms: 10_000,
        },
        MAX_LARGE_FRAME_BYTES,
    )
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    write_framed_json(&mut writer, &ParentToChild::CancelRpc { id: 100 }, MAX_LARGE_FRAME_BYTES)
        .await
        .unwrap();

    let mid_resp: ChildToParent =
        tokio::time::timeout(Duration::from_secs(2), read_framed_json(&mut reader, MAX_LARGE_FRAME_BYTES))
            .await
            .unwrap()
            .unwrap();
    assert!(
        t_mid.elapsed() < Duration::from_secs(1),
        "mid-loop ephemeral CancelRpc took {:?}",
        t_mid.elapsed()
    );
    match mid_resp {
        ChildToParent::RpcResponse { id, result, .. } => {
            assert_eq!(id, 100);
            let err = result.unwrap_err();
            assert_eq!(err.kind, WireErrorKind::Aborted);
        }
        other => panic!("expected RpcResponse for mid-loop cancelled EvalJs, got {other:?}"),
    }

    // Follow-up normal eval on the same ephemeral runner still succeeds
    write_framed_json(
        &mut writer,
        &ParentToChild::EvalJs {
            id: 101,
            source: "20 + 22".into(),
            timeout_ms: 3_000,
        },
        MAX_LARGE_FRAME_BYTES,
    )
    .await
    .unwrap();
    let follow_resp: ChildToParent =
        tokio::time::timeout(Duration::from_secs(2), read_framed_json(&mut reader, MAX_LARGE_FRAME_BYTES))
            .await
            .unwrap()
            .unwrap();
    match follow_resp {
        ChildToParent::RpcResponse { id, result, .. } => {
            assert_eq!(id, 101);
            assert_eq!(result.unwrap(), json!(42));
        }
        other => panic!("expected RpcResponse for follow-up EvalJs, got {other:?}"),
    }

    let _ = write_framed_json(&mut writer, &ParentToChild::Shutdown, MAX_LARGE_FRAME_BYTES).await;
    let status = tokio::time::timeout(Duration::from_secs(3), child.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(status.success());
}

#[cfg(windows)]
#[tokio::test]
async fn cancel_rpc_interrupts_active_plugin_worker_sync_loop_promptly_and_recovers() {
    use tokio::net::windows::named_pipe::ServerOptions;

    let exe = locate_plugin_host_exe().expect("twilight-plugin-host must exist");
    let pipe_name = format!(
        r"\\.\pipe\twilight-plugin-host-cancel-plugin-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or(1)
    );
    let server = ServerOptions::new()
        .first_pipe_instance(true)
        .create(&pipe_name)
        .unwrap();

    let mut child = tokio::process::Command::new(&exe)
        .args(["--pipe", &pipe_name, "--parent-pid", &std::process::id().to_string()])
        .spawn()
        .unwrap();

    tokio::time::timeout(Duration::from_secs(5), server.connect())
        .await
        .unwrap()
        .unwrap();
    let (mut reader, mut writer) = tokio::io::split(server);

    let tmp = TempDir::new().unwrap();
    let plugin_root = tmp.path().join("plugin");
    write_test_plugin(
        &plugin_root,
        "com.example.worker.cancelplugin",
        r#"
module.exports = {
  activate(ctx) {
    ctx.twilight.mediaProviders.register({
      id: 'cancelprov',
      name: 'CancelProv',
      searchSongs(mode) {
        if (mode === 'loop') {
          while (true) {}
        }
        return { ok: true, mode };
      }
    });
  }
};
"#,
        &["network"],
    );
    let manifest: TwilightPluginManifest =
        serde_json::from_str(&fs::read_to_string(plugin_root.join("plugin.json")).unwrap()).unwrap();

    write_framed_json(
        &mut writer,
        &ParentToChild::Init(Box::new(WorkerInitConfig {
            ephemeral: false,
            manifest,
            plugin_root: plugin_root.clone(),
            data_dir: tmp.path().join("data"),
            log_path: None,
            allow_loopback_http: false,
            official_ncm_login_available: false,
            enable_qqmusic_official_login: false,
            external_qishui_qr_backend: false,
            memory_limit_bytes: 64 * 1024 * 1024,
            max_stack_size_bytes: 384 * 1024,
            activation_timeout_ms: 5_000,
            rpc_timeout_ms: 5_000,
        })),
        MAX_LARGE_FRAME_BYTES,
    )
    .await
    .unwrap();

    let ready: ChildToParent =
        tokio::time::timeout(Duration::from_secs(5), read_framed_json(&mut reader, MAX_LARGE_FRAME_BYTES))
            .await
            .unwrap()
            .unwrap();
    assert!(matches!(ready, ChildToParent::Ready { .. }));

    // 1. Immediate CancelRpc on active Plugin EvalJs `while (true) {}`
    let t_imm = std::time::Instant::now();
    write_framed_json(
        &mut writer,
        &ParentToChild::EvalJs {
            id: 201,
            source: "while (true) {}".into(),
            timeout_ms: 5_000,
        },
        MAX_LARGE_FRAME_BYTES,
    )
    .await
    .unwrap();
    write_framed_json(&mut writer, &ParentToChild::CancelRpc { id: 201 }, MAX_LARGE_FRAME_BYTES)
        .await
        .unwrap();

    let resp_imm: ChildToParent =
        tokio::time::timeout(Duration::from_secs(2), read_framed_json(&mut reader, MAX_LARGE_FRAME_BYTES))
            .await
            .unwrap()
            .unwrap();
    assert!(
        t_imm.elapsed() < Duration::from_secs(1),
        "immediate Plugin CancelRpc stalled for {:?}",
        t_imm.elapsed()
    );
    match resp_imm {
        ChildToParent::RpcResponse { id, result, .. } => {
            assert_eq!(id, 201);
            let err = result.unwrap_err();
            assert_eq!(
                err.kind,
                WireErrorKind::Aborted,
                "expected Aborted on immediate Plugin EvalJs CancelRpc, got {err:?}"
            );
        }
        other => panic!("expected RpcResponse, got {other:?}"),
    }

    // 2. Mid-loop CancelRpc (100ms after EvalJs starts) on active Plugin worker
    let t_mid = std::time::Instant::now();
    write_framed_json(
        &mut writer,
        &ParentToChild::EvalJs {
            id: 202,
            source: "while (true) {}".into(),
            timeout_ms: 5_000,
        },
        MAX_LARGE_FRAME_BYTES,
    )
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    write_framed_json(&mut writer, &ParentToChild::CancelRpc { id: 202 }, MAX_LARGE_FRAME_BYTES)
        .await
        .unwrap();

    let resp_mid: ChildToParent =
        tokio::time::timeout(Duration::from_secs(2), read_framed_json(&mut reader, MAX_LARGE_FRAME_BYTES))
            .await
            .unwrap()
            .unwrap();
    assert!(
        t_mid.elapsed() < Duration::from_secs(1),
        "mid-loop Plugin CancelRpc stalled for {:?}",
        t_mid.elapsed()
    );
    match resp_mid {
        ChildToParent::RpcResponse { id, result, .. } => {
            assert_eq!(id, 202);
            let err = result.unwrap_err();
            assert_eq!(
                err.kind,
                WireErrorKind::Aborted,
                "expected Aborted on mid-loop Plugin EvalJs CancelRpc, got {err:?}"
            );
        }
        other => panic!("expected RpcResponse, got {other:?}"),
    }

    // 3. Mid-loop CancelRpc (100ms after CallBridge starts) on active Plugin worker
    let t_bridge = std::time::Instant::now();
    write_framed_json(
        &mut writer,
        &ParentToChild::CallBridge {
            id: 203,
            bridge_fn: "__invokeProvider".into(),
            params: json!(["cancelprov", "searchSongs", "[\"loop\"]"]),
            timeout_ms: 5_000,
        },
        MAX_LARGE_FRAME_BYTES,
    )
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    write_framed_json(&mut writer, &ParentToChild::CancelRpc { id: 203 }, MAX_LARGE_FRAME_BYTES)
        .await
        .unwrap();

    let resp_bridge: ChildToParent =
        tokio::time::timeout(Duration::from_secs(2), read_framed_json(&mut reader, MAX_LARGE_FRAME_BYTES))
            .await
            .unwrap()
            .unwrap();
    assert!(
        t_bridge.elapsed() < Duration::from_secs(1),
        "mid-loop Plugin CallBridge CancelRpc stalled for {:?}",
        t_bridge.elapsed()
    );
    match resp_bridge {
        ChildToParent::RpcResponse { id, result, .. } => {
            assert_eq!(id, 203);
            let err = result.unwrap_err();
            assert_eq!(
                err.kind,
                WireErrorKind::Aborted,
                "expected Aborted on mid-loop Plugin CallBridge CancelRpc, got {err:?}"
            );
        }
        other => panic!("expected RpcResponse, got {other:?}"),
    }

    // 4. Follow-up normal EvalJs and CallBridge calls on the SAME active Plugin worker must succeed!
    write_framed_json(
        &mut writer,
        &ParentToChild::EvalJs {
            id: 204,
            source: "6 * 7".into(),
            timeout_ms: 3_000,
        },
        MAX_LARGE_FRAME_BYTES,
    )
    .await
    .unwrap();
    let resp_eval_ok: ChildToParent =
        tokio::time::timeout(Duration::from_secs(2), read_framed_json(&mut reader, MAX_LARGE_FRAME_BYTES))
            .await
            .unwrap()
            .unwrap();
    match resp_eval_ok {
        ChildToParent::RpcResponse { id, result, .. } => {
            assert_eq!(id, 204);
            assert_eq!(result.unwrap(), json!(42));
        }
        other => panic!("expected RpcResponse, got {other:?}"),
    }

    write_framed_json(
        &mut writer,
        &ParentToChild::CallBridge {
            id: 205,
            bridge_fn: "__invokeProvider".into(),
            params: json!(["cancelprov", "searchSongs", "[\"recovered\"]"]),
            timeout_ms: 3_000,
        },
        MAX_LARGE_FRAME_BYTES,
    )
    .await
    .unwrap();
    let resp_bridge_ok: ChildToParent =
        tokio::time::timeout(Duration::from_secs(2), read_framed_json(&mut reader, MAX_LARGE_FRAME_BYTES))
            .await
            .unwrap()
            .unwrap();
    match resp_bridge_ok {
        ChildToParent::RpcResponse { id, result, .. } => {
            assert_eq!(id, 205);
            assert_eq!(result.unwrap(), json!({ "ok": true, "mode": "recovered" }));
        }
        other => panic!("expected RpcResponse, got {other:?}"),
    }

    let _ = write_framed_json(&mut writer, &ParentToChild::Shutdown, MAX_LARGE_FRAME_BYTES).await;
    let status = tokio::time::timeout(Duration::from_secs(3), child.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(status.success());
}
