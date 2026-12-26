//! Server transactional package/profile upgrade, rollback, recovery, live candidate health-probe,
//! Windows SCM reconfiguration, and multi-directory stale lock cleanup.
//!
//! Direct Rust parity with `src/main/server/upgrade.ts` & `upgradeConfiguration.ts`.

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::admin::{AdminRequest, request_server_admin_sync};
use crate::error::{ServerError, ServerResult};
use crate::maintenance::{new_destination, restore_server_profile, snapshot_locked_server_profile};
use crate::profile::{
    SERVER_LOCK_FILE, SERVER_PROFILE_FILE, SERVER_RUN_FILE, is_process_alive, lock_server_profile,
    read_server_profile, require_absolute_path, unlock_stopped_server_profile,
};
use crate::runtime::CoreRequestEnvelope;
use crate::service::{
    build_service_binary_path, query_windows_service_scm, reconfigure_windows_service_scm,
    validate_service_name,
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Upgrade transaction lifecycle phases (`upgrade.ts:39`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpgradePhase {
    Preparing,
    Prepared,
    Active,
    Failed,
    RecoveryRequired,
    RolledBack,
}

/// Application + Profile tuple stored in `upgrade.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerInstanceRef {
    pub application: PathBuf,
    pub data: PathBuf,
    pub application_version: String,
}

/// Optional Windows SCM service tracking metadata in `upgrade.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeServiceRef {
    pub name: String,
    pub original_binary_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_binary_path: Option<String>,
}

/// Pending cutover journal entry written before modifying Windows SCM (`upgrade.ts:49-54`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingTransition {
    pub kind: String,
    pub from: ServerInstanceRef,
    pub to: ServerInstanceRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_binary_path: Option<String>,
}

/// Receipt persisted atomically to `<work>/upgrade.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeReceipt {
    pub format: String,
    pub version: u32,
    pub id: String,
    pub created_at: String,
    pub phase: UpgradePhase,
    pub owner_pid: u32,
    pub source: ServerInstanceRef,
    pub target: ServerInstanceRef,
    pub active: ServerInstanceRef,
    pub snapshot: PathBuf,
    pub rollback_data: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<UpgradeServiceRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<PendingTransition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Parameters for `twilight-server upgrade`.
pub struct UpgradeOptions {
    pub source_application: PathBuf,
    pub target_application: PathBuf,
    pub data: PathBuf,
    pub work: PathBuf,
    pub service_name: Option<String>,
    pub apply: bool,
}

/// Validated package metadata parsed from `server-package.json` / `package.json`.
#[derive(Debug, Clone)]
pub struct ValidatedServerPackage {
    pub application: PathBuf,
    pub application_version: String,
    pub binary_path: Option<PathBuf>,
}

/// RAII child guard guaranteeing temporary probe processes never leak on error.
struct ChildGuard {
    child: Option<Child>,
}

impl ChildGuard {
    fn new(child: Child) -> Self {
        Self { child: Some(child) }
    }
    fn as_mut(&mut self) -> &mut Child {
        self.child.as_mut().expect("child present")
    }
    fn disarm(&mut self) {
        self.child = None;
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

fn iso8601_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format!("{secs}Z")
}

fn current_platform_tag() -> &'static str {
    if cfg!(windows) {
        "win32"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    }
}

fn current_arch_tag() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    }
}

/// Validates `<app>/server-package.json` when present (checking format, version, platform, arch,
/// matching `package.json` version, and declared binary existence), or falls back cleanly to
/// `<app>/package.json` / current crate version for non-packaged directories.
pub fn validate_server_package(app_dir: &Path) -> ServerResult<ValidatedServerPackage> {
    require_absolute_path(app_dir, "--from/--to")?;
    let canonical = fs::canonicalize(app_dir)?;
    if !canonical.is_dir() {
        return Err(ServerError::InvalidArgument(format!(
            "package path is not a directory: {}",
            app_dir.display()
        )));
    }

    let pkg_version = match fs::read(canonical.join("package.json")) {
        Ok(bytes) => serde_json::from_slice::<Value>(&bytes)?
            .get("version").and_then(Value::as_str).map(str::to_string),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };

    let manifest_path = canonical.join("server-package.json");
    if manifest_path.try_exists()? {
        let raw = fs::read_to_string(&manifest_path)?;
        let m: Value = serde_json::from_str(&raw)?;
        let fmt = m.get("format").and_then(Value::as_str).unwrap_or("");
        let ver = m.get("version").and_then(Value::as_u64).unwrap_or(0);
        let plat = m.get("platform").and_then(Value::as_str).unwrap_or("");
        let arch = m.get("arch").and_then(Value::as_str).unwrap_or("");
        let app_ver = m
            .get("applicationVersion")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        if fmt != "twilight-server-package" || ver != 1 || app_ver.is_empty() {
            return Err(ServerError::InvalidArgument(format!(
                "invalid server-package.json schema in {}",
                canonical.display()
            )));
        }
        if !plat.is_empty() && plat != current_platform_tag() {
            return Err(ServerError::InvalidArgument(format!(
                "server-package.json platform `{plat}` does not match host `{}`",
                current_platform_tag()
            )));
        }
        if !arch.is_empty() && arch != current_arch_tag() {
            return Err(ServerError::InvalidArgument(format!(
                "server-package.json arch `{arch}` does not match host `{}`",
                current_arch_tag()
            )));
        }
        if let Some(ref pv) = pkg_version
            && pv != &app_ver
        {
            return Err(ServerError::InvalidArgument(format!(
                "server-package.json applicationVersion `{app_ver}` mismatches package.json `{pv}`"
            )));
        }

        // Verify declared binary/service/entry paths exist if specified in manifest.
        let mut resolved_bin = None;
        for key in ["binary", "service", "entry"] {
            if let Some(value) = m.get(key) {
                let rel = value.as_str().ok_or_else(|| ServerError::InvalidArgument(format!(
                    "server-package.json field `{key}` must be a relative file path"
                )))?;
                let candidate = package_file(&canonical, Path::new(rel))?;
                let executable = is_executable_file(&candidate);
                if key == "binary" && !executable {
                    return Err(ServerError::InvalidArgument("declared server binary must be an executable".into()));
                }
                if resolved_bin.is_none() && executable {
                    resolved_bin = Some(candidate);
                }
            }
        }
        return Ok(ValidatedServerPackage {
            application: canonical,
            application_version: app_ver,
            binary_path: resolved_bin,
        });
    }

    let mut binary_path = None;
    for name in ["twilight-server", "twilight-server.exe"] {
        let candidate = canonical.join(name);
        if candidate.is_file() {
            let path = package_file(&canonical, Path::new(name))?;
            if is_executable_file(&path) {
                binary_path = Some(path);
                break;
            }
        }
    }
    Ok(ValidatedServerPackage {
        application: canonical,
        application_version: pkg_version.unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string()),
        binary_path,
    })
}

fn package_file(root: &Path, relative: &Path) -> ServerResult<PathBuf> {
    use std::path::Component;
    if relative.components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir)) {
        return Err(ServerError::InvalidArgument(format!(
            "package path must be relative to {}: {}", root.display(), relative.display()
        )));
    }
    let path = fs::canonicalize(root.join(relative))?;
    if !path.starts_with(root) || !path.is_file() {
        return Err(ServerError::InvalidArgument(format!(
            "package file is outside {} or is not a file: {}", root.display(), path.display()
        )));
    }
    Ok(path)
}

fn is_executable_file(path: &Path) -> bool {
    #[cfg(windows)]
    {
        path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path)
            .is_ok_and(|meta| meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(any(windows, unix)))]
    {
        path.is_file()
    }
}

fn package_executable(pkg: &ValidatedServerPackage) -> ServerResult<PathBuf> {
    if let Some(bin) = &pkg.binary_path {
        return Ok(bin.clone());
    }
    for rel in [
        "twilight-server",
        "twilight-server.exe",
        "bin/twilight-server",
        "bin/twilight-server.exe",
        "out/server-service/twilight-server",
        "out/server-service/twilight-server.exe",
    ] {
        if pkg.application.join(rel).is_file() {
            let path = package_file(&pkg.application, Path::new(rel))?;
            if is_executable_file(&path) {
                return Ok(path);
            }
        }
    }
    Err(ServerError::NotFound(format!(
        "missing executable twilight-server in candidate package {}", pkg.application.display()
    )))
}

/// Resolves a live probe executable strictly inside the validated package.
pub fn resolve_candidate_executable(app_dir: &Path) -> ServerResult<PathBuf> {
    package_executable(&validate_server_package(app_dir)?)
}

/// Launches a candidate `twilight-server.exe service --console --bridge-only --data <dir>`,
/// waits for `STATE RUNNING`, verifies `status`, `state.snapshot`, `zones.state`, `zones.list`,
/// `groups.list` over the authenticated Named Pipe, sends `stop`, verifies clean exit `0`,
/// and asserts zero lingering `server.lock` or `server-run.json` (`upgrade.ts:235-354` parity).
pub fn probe_server_instance(instance: &ServerInstanceRef) -> ServerResult<Value> {
    let exe = resolve_candidate_executable(&instance.application)?;
    probe_executable(instance, &exe)
}

fn probe_executable(instance: &ServerInstanceRef, exe: &Path) -> ServerResult<Value> {
    let mut cmd = Command::new(exe);
    cmd.args([
        "service",
        "--console",
        "--bridge-only",
        "--data",
        &instance.data.to_string_lossy(),
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let child = cmd.spawn().map_err(|e| {
        ServerError::Runtime(format!(
            "failed spawning candidate server `{}`: {e}",
            exe.display()
        ))
    })?;
    let mut guard = ChildGuard::new(child);

    let stdout = guard
        .as_mut()
        .stdout
        .take()
        .ok_or_else(|| ServerError::Runtime("candidate stdout unavailable".into()))?;
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });

    // Wait up to 30 seconds for `STATE RUNNING ` + `server-run.json`.
    let ready_deadline = Instant::now() + Duration::from_secs(30);
    let mut saw_running = false;
    while Instant::now() < ready_deadline {
        if let Some(status) = guard.as_mut().try_wait()? {
            return Err(ServerError::Runtime(format!(
                "candidate server exited prematurely with status {status}"
            )));
        }
        if let Ok(line) = rx.recv_timeout(Duration::from_millis(50))
            && line.starts_with("STATE RUNNING ")
        {
            saw_running = true;
        }
        if saw_running && instance.data.join(SERVER_RUN_FILE).is_file() {
            break;
        }
    }
    if !saw_running || !instance.data.join(SERVER_RUN_FILE).is_file() {
        return Err(ServerError::Runtime(
            "candidate server did not reach STATE RUNNING within 30s".into(),
        ));
    }

    let pipe_timeout = Duration::from_secs(15);
    let health = request_server_admin_sync(&instance.data, AdminRequest::Status, pipe_timeout)?;
    if health.get("phase").and_then(Value::as_str) != Some("ready") {
        return Err(ServerError::Runtime(format!(
            "candidate server phase is not ready: {health}"
        )));
    }
    let epoch = health
        .get("epoch")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let query = |name: &str| -> ServerResult<Value> {
        request_server_admin_sync(
            &instance.data,
            AdminRequest::Rpc {
                request: CoreRequestEnvelope {
                    kind: "query".into(),
                    name: name.into(),
                    payload: json!({}),
                    epoch: epoch.clone(),
                    request_id: Uuid::new_v4().to_string(),
                },
            },
            pipe_timeout,
        )
    };

    let state = query("state.snapshot")?;
    if state.get("migrationRequired").and_then(Value::as_bool) != Some(false)
        || state.pointer("/playback/state").and_then(Value::as_str) == Some("playing")
    {
        return Err(ServerError::Runtime(
            "candidate server reported migrationRequired or auto-playing state".into(),
        ));
    }

    let output = query("zones.state")?;
    if output.get("selectedOutputId").and_then(Value::as_str) != Some("bridge")
        || output.get("connected").and_then(Value::as_bool) != Some(false)
    {
        return Err(ServerError::Runtime(format!(
            "candidate server did not stay disconnected on bridge output: {output}"
        )));
    }

    let zones = query("zones.list")?;
    if !zones.get("error").is_none_or(Value::is_null) {
        return Err(ServerError::Runtime(format!(
            "candidate zones.list returned error: {zones}"
        )));
    }
    let zone_items = zones
        .get("zones")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if zone_items.iter().any(|z| {
        z.pointer("/playback/state").and_then(Value::as_str) == Some("playing")
            || z.pointer("/output/connected").and_then(Value::as_bool) == Some(true)
    }) {
        return Err(ServerError::Runtime(
            "candidate zones did not boot in paused disconnected state".into(),
        ));
    }

    let groups = query("groups.list")?;
    if !groups.get("error").is_none_or(Value::is_null) {
        return Err(ServerError::Runtime(format!(
            "candidate groups.list returned error: {groups}"
        )));
    }
    let group_items = groups
        .get("groups")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if group_items
        .iter()
        .any(|g| !g.get("error").is_none_or(Value::is_null))
    {
        return Err(ServerError::Runtime(
            "candidate sync group reported recovery error".into(),
        ));
    }

    // Request graceful stop via Named Pipe (falling back to stdin `stop\n`).
    let stop_rpc = request_server_admin_sync(
        &instance.data,
        AdminRequest::Stop { force: false },
        pipe_timeout,
    );
    if stop_rpc.is_err()
        && let Some(mut stdin) = guard.as_mut().stdin.take()
    {
        let _ = stdin.write_all(b"stop\n");
        let _ = stdin.flush();
    }

    let exit_deadline = Instant::now() + Duration::from_secs(20);
    let exit_status = loop {
        if let Some(st) = guard.as_mut().try_wait()? {
            break st;
        }
        if Instant::now() >= exit_deadline {
            return Err(ServerError::Runtime(
                "candidate server did not exit cleanly within 20s".into(),
            ));
        }
        std::thread::sleep(Duration::from_millis(30));
    };
    guard.disarm();

    if !exit_status.success() {
        return Err(ServerError::Runtime(format!(
            "candidate server exited non-zero: {exit_status}"
        )));
    }
    for leftover in [SERVER_LOCK_FILE, SERVER_RUN_FILE] {
        if instance.data.join(leftover).exists() {
            return Err(ServerError::Runtime(format!(
                "candidate server left behind transient file `{leftover}`"
            )));
        }
    }

    Ok(json!({
        "phase": "ready",
        "executable": exe,
        "playback": state.pointer("/playback/state").cloned().unwrap_or(json!("stopped")),
        "selectedOutputId": "bridge",
        "connected": false,
        "zones": zone_items.len(),
        "groups": group_items.len(),
        "cleanStop": true,
    }))
}

/// Validates and reads `<work>/upgrade.json`.
pub fn read_upgrade_receipt(work: &Path) -> ServerResult<UpgradeReceipt> {
    require_absolute_path(work, "--work")?;
    let path = work.join("upgrade.json");
    if !path.exists() {
        return Err(ServerError::NotFound(format!(
            "upgrade receipt missing at {}",
            path.display()
        )));
    }
    let raw = fs::read_to_string(&path)?;
    let receipt: UpgradeReceipt = serde_json::from_str(&raw)?;
    if receipt.format != "twilight-server-upgrade" || receipt.version != 1 {
        return Err(ServerError::InvalidArgument(
            "invalid upgrade.json receipt".into(),
        ));
    }
    Ok(receipt)
}

fn write_receipt_atomic(work: &Path, receipt: &UpgradeReceipt) -> ServerResult<()> {
    let path = work.join("upgrade.json");
    let tmp = work.join("upgrade.json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(receipt)?)?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

/// Acquires `<work>/upgrade.lock` exclusively.
fn lock_upgrade_work(work: &Path) -> ServerResult<PathBuf> {
    fs::create_dir_all(work)?;
    let lock_path = work.join("upgrade.lock");
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&lock_path)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                ServerError::Locked(format!("upgrade lock active at {}", lock_path.display()))
            } else {
                ServerError::Io(e)
            }
        })?;
    f.write_all(serde_json::to_vec(&json!({ "pid": std::process::id() }))?.as_slice())?;
    Ok(lock_path)
}

fn parse_lock_pid(raw: &str) -> Option<u32> {
    if let Ok(v) = serde_json::from_str::<Value>(raw)
        && let Some(pid) = v.get("pid").and_then(Value::as_u64)
    {
        return u32::try_from(pid).ok().filter(|&p| p > 0);
    }
    raw.trim().parse::<u32>().ok().filter(|&p| p > 0)
}

/// Unlocks `<work>/upgrade.lock` AND stale `server.lock` on source, target, rollback, and
/// pending data directories after verifying PID liveness (`upgrade.ts:116-157`).
pub fn unlock_upgrade(work: &Path) -> ServerResult<()> {
    require_absolute_path(work, "--work")?;
    let lock_path = work.join("upgrade.lock");
    let mut operation_pid = None;
    if lock_path.exists() {
        let text = fs::read_to_string(&lock_path)?;
        let Some(pid) = parse_lock_pid(&text) else {
            return Err(ServerError::InvalidArgument(
                "corrupt upgrade.lock PID".into(),
            ));
        };
        if is_process_alive(pid) {
            return Err(ServerError::Locked(format!(
                "upgrade owner process {pid} is still alive; cannot unlock"
            )));
        }
        operation_pid = Some(pid);
    }

    if let Ok(receipt) = read_upgrade_receipt(work) {
        // Unlock source profile lock ONLY if owned by the dead upgrade process (never steal live server lock).
        let source_lock = receipt.source.data.join(SERVER_LOCK_FILE);
        if source_lock.is_file()
            && let Ok(raw) = fs::read_to_string(&source_lock)
            && let Some(spid) = parse_lock_pid(&raw)
            && spid == operation_pid.unwrap_or(receipt.owner_pid)
        {
            let _ = unlock_stopped_server_profile(&receipt.source.data)?;
        }

        // Unlock stale `server.lock` across target, rollback, and pending directories.
        let mut dirs: BTreeSet<PathBuf> = BTreeSet::new();
        dirs.insert(receipt.target.data.clone());
        dirs.insert(receipt.rollback_data.clone());
        if let Some(ref pend) = receipt.pending {
            dirs.insert(pend.from.data.clone());
            dirs.insert(pend.to.data.clone());
        }
        dirs.remove(&receipt.source.data);

        for dir in dirs {
            if dir.join(SERVER_LOCK_FILE).is_file() {
                let _ = unlock_stopped_server_profile(&dir)?;
            }
        }
    }

    if lock_path.exists() {
        fs::remove_file(lock_path)?;
    }
    Ok(())
}

fn same_service_command(left: &str, right: &str) -> bool {
    // SCM stores the quoted command produced by service-manage. canonicalize() can add
    // a verbatim prefix to either path, including the UNC form for a network share.
    let normalize = |cmd: &str| cmd
        .to_ascii_lowercase()
        .replace("\\\\?\\unc\\", "\\\\")
        .replace("\\\\?\\", "");
    normalize(left) == normalize(right)
}

fn require_service_command(name: &str, current: &str, expected: &[&str]) -> ServerResult<()> {
    if expected.iter().any(|cmd| same_service_command(current, cmd)) {
        Ok(())
    } else {
        Err(ServerError::Conflict(format!(
            "Windows service {name} points to a different application or profile"
        )))
    }
}

fn instance_command(instance: &ServerInstanceRef, name: &str) -> ServerResult<String> {
    let exe = resolve_candidate_executable(&instance.application)?;
    Ok(build_service_binary_path(&exe, &instance.data, name))
}

#[cfg(test)]
mod package_tests {
    use super::*;

    #[test]
    fn resolve_only_a_valid_executable_inside_the_package() {
        let temp = tempfile::tempdir().unwrap();
        let app = temp.path().join("candidate");
        fs::create_dir_all(app.join("bin")).unwrap();
        assert!(resolve_candidate_executable(&app).is_err());
        let exe = app.join(format!("bin/twilight-server{}", std::env::consts::EXE_SUFFIX));
        fs::write(&exe, []).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&exe, fs::Permissions::from_mode(0o644)).unwrap();
            assert!(resolve_candidate_executable(&app).is_err());
            fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(resolve_candidate_executable(&app).unwrap(), fs::canonicalize(exe).unwrap());
        let manifest = app.join("server-package.json");
        fs::write(&manifest, "{}").unwrap();
        assert!(resolve_candidate_executable(&app).is_err());
        fs::write(temp.path().join("outside.exe"), []).unwrap();
        fs::write(&manifest, json!({
            "format": "twilight-server-package", "version": 1, "applicationVersion": "1",
            "binary": "../outside.exe",
        }).to_string()).unwrap();
        assert!(resolve_candidate_executable(&app).is_err());
    }

    #[test]
    fn rebase_follows_a_linked_profile_even_after_the_source_is_gone() {
        let temp = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(temp.path()).unwrap();
        let (real, link) = (base.join("real"), base.join("link"));
        fs::create_dir_all(real.join("source")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real, &link).unwrap();
        #[cfg(windows)]
        {
            let plain = |path: &Path| path.to_string_lossy().trim_start_matches(r"\\?\").to_owned();
            let made = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J", &plain(&link), &plain(&real)])
                .output()
                .unwrap();
            assert!(made.status.success(), "{made:?}");
        }
        let target = base.join("target");
        fs::create_dir_all(&target).unwrap();
        let external = link.join("source-other/music");
        let check = || {
            fs::write(target.join("settings.json"), json!({
                "cachePath": link.join("source/cache"),
                "musicCachePath": external,
                "audioProcessing": {"convolverIrPath": link.join("source/dsp-assets/ir.wav")},
            }).to_string()).unwrap();
            rebase_upgraded_settings(&real.join("source"), &target).unwrap();
            let value: Value =
                serde_json::from_slice(&fs::read(target.join("settings.json")).unwrap()).unwrap();
            let path = |pointer: &str| PathBuf::from(value.pointer(pointer).unwrap().as_str().unwrap());
            assert_eq!(path("/cachePath"), target.join("cache"));
            assert_eq!(path("/musicCachePath"), external);
            assert_eq!(path("/audioProcessing/convolverIrPath"), target.join("dsp-assets/ir.wav"));
        };
        check();
        fs::remove_dir_all(real.join("source")).unwrap();
        check();
    }

    #[cfg(windows)]
    #[test]
    fn service_command_requires_both_the_recorded_exe_and_profile() {
        let cmd = |exe: &str, data: &str| build_service_binary_path(exe.as_ref(), data.as_ref(), "Music");
        let source = cmd(r"\\?\C:\Old App\server.exe", r"C:\music");
        let target = cmd(r"\\?\UNC\share\Server\new.exe", r"C:\next");
        let either = [source.as_str(), target.as_str()];
        assert!(require_service_command("Music", &cmd(r"c:\old APP\server.exe", r"C:\Music"), &either).is_ok());
        assert!(require_service_command("Music", &cmd(r"\\share\Server\new.exe", r"C:\next"), &either).is_ok());
        assert!(require_service_command("Music", &cmd(r"C:\other.exe", r"C:\music"), &either).is_err());
        assert!(require_service_command("Music", &cmd(r"C:\Old App\server.exe", r"C:\other"), &either).is_err());
    }
}

/// Executes transactional server upgrade preview or apply (`upgrade`) with manifest validation,
/// path rebasing, live candidate health-probing, and optional Windows SCM reconfiguration.
pub fn upgrade_server(opts: &UpgradeOptions) -> ServerResult<UpgradeReceipt> {
    require_absolute_path(&opts.source_application, "--from")?;
    require_absolute_path(&opts.target_application, "--to")?;
    require_absolute_path(&opts.data, "--data")?;
    require_absolute_path(&opts.work, "--work")?;

    let src_pkg = validate_server_package(&opts.source_application)?;
    let tgt_pkg = validate_server_package(&opts.target_application)?;
    let source_exe = package_executable(&src_pkg)?;
    let target_exe = package_executable(&tgt_pkg)?;
    if src_pkg
        .application
        .to_string_lossy()
        .eq_ignore_ascii_case(&tgt_pkg.application.to_string_lossy())
    {
        return Err(ServerError::InvalidArgument(
            "source and target application directories must be distinct".into(),
        ));
    }
    let _ = read_server_profile(&opts.data)?;

    let target_data = opts.work.join("target-data");
    let mut scm_ref = None;
    if let Some(ref svc_name) = opts.service_name {
        validate_service_name(svc_name)?;
        let current = query_windows_service_scm(svc_name)?;
        let expected = build_service_binary_path(&source_exe, &opts.data, svc_name);
        require_service_command(svc_name, &current.binary_path, &[&expected])?;
        if opts.apply && current.state != "Stopped" {
            return Err(ServerError::Conflict(format!(
                "Windows service `{svc_name}` must be stopped before upgrade (current state: {})",
                current.state
            )));
        }
        scm_ref = Some(UpgradeServiceRef {
            name: svc_name.clone(),
            original_binary_path: current.binary_path,
            target_binary_path: Some(build_service_binary_path(&target_exe, &target_data, svc_name)),
        });
    }

    let snapshot_dir = opts.work.join("snapshot");
    let rollback_data = opts.work.join("rollback-data");

    let mut receipt = UpgradeReceipt {
        format: "twilight-server-upgrade".into(),
        version: 1,
        id: Uuid::new_v4().to_string(),
        created_at: iso8601_now(),
        phase: UpgradePhase::Preparing,
        owner_pid: std::process::id(),
        source: ServerInstanceRef {
            application: src_pkg.application.clone(),
            data: opts.data.clone(),
            application_version: src_pkg.application_version.clone(),
        },
        target: ServerInstanceRef {
            application: tgt_pkg.application.clone(),
            data: target_data.clone(),
            application_version: tgt_pkg.application_version.clone(),
        },
        active: ServerInstanceRef {
            application: src_pkg.application.clone(),
            data: opts.data.clone(),
            application_version: src_pkg.application_version.clone(),
        },
        snapshot: snapshot_dir.clone(),
        rollback_data,
        service_name: opts.service_name.clone(),
        service: scm_ref.clone(),
        health: None,
        pending: None,
        error: None,
    };

    if !opts.apply {
        receipt.phase = UpgradePhase::Prepared;
        return Ok(receipt);
    }

    let lock_path = lock_upgrade_work(&opts.work)?;
    let res = (|| -> ServerResult<UpgradeReceipt> {
        write_receipt_atomic(&opts.work, &receipt)?;
        let _profile_lock = lock_server_profile(&opts.data)?;
        let dest_snap = new_destination(&opts.data, &snapshot_dir)?;
        let _manifest =
            snapshot_locked_server_profile(&opts.data, &dest_snap, &src_pkg.application_version)?;
        restore_server_profile(&dest_snap, &target_data, &src_pkg.application_version)?;
        rebase_upgraded_settings(&opts.data, &target_data)?;

        // Live candidate health probe (`service --console --bridge-only` -> Named Pipe checks -> clean stop).
        let candidate_health = probe_executable(&receipt.target, &target_exe)?;
        receipt.health = Some(json!({ "candidate": candidate_health }));
        receipt.phase = UpgradePhase::Prepared;
        receipt.pending = Some(PendingTransition {
            kind: "upgrade".into(),
            from: receipt.source.clone(),
            to: receipt.target.clone(),
            previous_binary_path: scm_ref.as_ref().map(|s| s.original_binary_path.clone()),
        });
        write_receipt_atomic(&opts.work, &receipt)?;

        if let Some(ref svc) = scm_ref {
            let next_bin = build_service_binary_path(&target_exe, &receipt.target.data, &svc.name);
            if let Err(err) =
                reconfigure_windows_service_scm(&svc.name, &svc.original_binary_path, &next_bin)
            {
                receipt.phase = UpgradePhase::RecoveryRequired;
                receipt.error = Some(err.to_string());
                let _ = write_receipt_atomic(&opts.work, &receipt);
                return Err(err);
            }
        }

        receipt.phase = UpgradePhase::Active;
        receipt.active = receipt.target.clone();
        receipt.pending = None;
        write_receipt_atomic(&opts.work, &receipt)?;
        Ok(receipt)
    })();

    let _ = fs::remove_file(lock_path);
    res
}

/// Rolls back an active or failed upgrade back onto `rollbackData` from the immutable snapshot,
/// live-probing the restored instance and reconfiguring Windows SCM if configured.
pub fn rollback_server(work: &Path, apply: bool) -> ServerResult<UpgradeReceipt> {
    let mut receipt = read_upgrade_receipt(work)?;
    if receipt.phase == UpgradePhase::RolledBack {
        return Err(ServerError::Conflict(
            "this upgrade has already been rolled back".into(),
        ));
    }
    if receipt.pending.is_some() {
        return Err(ServerError::Conflict(
            "pending version transition exists; run upgrade-recover first".into(),
        ));
    }
    if !apply {
        return Ok(receipt);
    }

    let lock_path = lock_upgrade_work(work)?;
    let res = (|| -> ServerResult<UpgradeReceipt> {
        receipt.owner_pid = std::process::id();
        write_receipt_atomic(work, &receipt)?;

        let mut current_svc_bin = None;
        let mut previous_instance = receipt.active.clone();
        if let Some(ref svc) = receipt.service {
            let current = query_windows_service_scm(&svc.name)?;
            if current.state != "Stopped" {
                return Err(ServerError::Conflict(format!(
                    "Windows service `{}` must be stopped before rollback",
                    svc.name
                )));
            }
            previous_instance = if same_service_command(&current.binary_path, &svc.original_binary_path) {
                // Older receipts could record an unrelated SCM entry. Check its instance as well.
                let source = instance_command(&receipt.source, &svc.name)?;
                require_service_command(&svc.name, &current.binary_path, &[&source])?;
                receipt.source.clone()
            } else {
                let target = match &svc.target_binary_path {
                    Some(recorded) => recorded.clone(),
                    None => instance_command(&receipt.target, &svc.name)?,
                };
                require_service_command(&svc.name, &current.binary_path, &[&target])?;
                receipt.target.clone()
            };
            current_svc_bin = Some(current.binary_path);
        }

        let _src_lock = lock_server_profile(&receipt.source.data)?;
        let _tgt_lock = if receipt.target.data.is_dir() {
            Some(lock_server_profile(&receipt.target.data)?)
        } else {
            None
        };

        let _ = validate_server_package(&receipt.source.application)?;
        if !receipt.rollback_data.exists() {
            restore_server_profile(
                &receipt.snapshot,
                &receipt.rollback_data,
                &receipt.source.application_version,
            )?;
            rebase_upgraded_settings(&receipt.source.data, &receipt.rollback_data)?;
        }

        let mut restored_instance = receipt.source.clone();
        restored_instance.data = receipt.rollback_data.clone();
        let restored_exe = resolve_candidate_executable(&restored_instance.application)?;
        let probe_health = probe_executable(&restored_instance, &restored_exe)?;
        receipt.health = Some(json!({ "rollback": probe_health }));

        receipt.pending = Some(PendingTransition {
            kind: "rollback".into(),
            from: previous_instance,
            to: restored_instance.clone(),
            previous_binary_path: current_svc_bin.clone(),
        });
        receipt.phase = UpgradePhase::RecoveryRequired;
        write_receipt_atomic(work, &receipt)?;

        if let Some(ref svc) = receipt.service {
            let prev_bin = current_svc_bin.as_deref().unwrap_or(&svc.original_binary_path);
            let next_bin = build_service_binary_path(&restored_exe, &restored_instance.data, &svc.name);
            reconfigure_windows_service_scm(&svc.name, prev_bin, &next_bin)?;
        }

        receipt.phase = UpgradePhase::RolledBack;
        receipt.active = restored_instance;
        receipt.pending = None;
        receipt.error = None;
        write_receipt_atomic(work, &receipt)?;
        Ok(receipt)
    })();

    let _ = fs::remove_file(lock_path);
    res
}

/// Completes or cleans up an interrupted upgrade/rollback transaction (`upgrade-recover`),
/// live-probing any journaled pending target before finalizing cutover.
pub fn recover_upgrade(work: &Path, apply: bool) -> ServerResult<UpgradeReceipt> {
    let mut receipt = read_upgrade_receipt(work)?;
    if !apply {
        return Ok(receipt);
    }
    unlock_upgrade(work)?;

    if let Some(pending) = receipt.pending.clone() {
        let lock_path = lock_upgrade_work(work)?;
        let res = (|| -> ServerResult<UpgradeReceipt> {
            receipt.owner_pid = std::process::id();
            write_receipt_atomic(work, &receipt)?;
            let _from_lock = if pending.from.data.is_dir() {
                Some(lock_server_profile(&pending.from.data)?)
            } else {
                None
            };
            let exe = resolve_candidate_executable(&pending.to.application)?;
            let cutover = if let Some(ref svc) = receipt.service {
                let current = query_windows_service_scm(&svc.name)?;
                if current.state != "Stopped" {
                    return Err(ServerError::Conflict(format!(
                        "Windows service `{}` must be stopped before upgrade-recover",
                        svc.name
                    )));
                }
                let target = build_service_binary_path(&exe, &pending.to.data, &svc.name);
                if pending.kind == "upgrade" && let Some(recorded) = &svc.target_binary_path {
                    require_service_command(&svc.name, &target, &[recorded])?;
                }
                let previous = pending.previous_binary_path.as_deref().ok_or_else(||
                    ServerError::Conflict("pending service transition has no previous command".into())
                )?;
                let from = instance_command(&pending.from, &svc.name)?;
                require_service_command(&svc.name, previous, &[&from])?;
                require_service_command(&svc.name, &current.binary_path, &[previous, &target])?;
                Some((&svc.name, current.binary_path, target))
            } else {
                None
            };
            let probe_health = probe_executable(&pending.to, &exe)?;
            receipt.health = Some(json!({ "recovered": probe_health }));
            if let Some((name, before, target)) = cutover {
                if same_service_command(&before, &target) {
                    let current = query_windows_service_scm(name)?;
                    if current.state != "Stopped" {
                        return Err(ServerError::Conflict(format!("Windows service {name} restarted during recovery")));
                    }
                    require_service_command(name, &current.binary_path, &[&target])?;
                } else {
                    reconfigure_windows_service_scm(name, &before, &target)?;
                }
            }

            receipt.active = pending.to;
            receipt.phase = if pending.kind == "rollback" {
                UpgradePhase::RolledBack
            } else {
                UpgradePhase::Active
            };
            receipt.pending = None;
            receipt.error = None;
            write_receipt_atomic(work, &receipt)?;
            Ok(receipt)
        })();
        let _ = fs::remove_file(lock_path);
        return res;
    }

    if matches!(
        receipt.phase,
        UpgradePhase::Preparing | UpgradePhase::Prepared
    ) {
        receipt.phase = UpgradePhase::Failed;
        receipt.error = Some("interrupted prior to cutover; source remains active".into());
        write_receipt_atomic(work, &receipt)?;
    }
    Ok(receipt)
}

/// Rebinds owned cache, `dsp-assets`, and profile paths inside `settings.json` (+ `.bak`,
/// `zones/*/settings.json`, `groups/*/settings.json`) and `server.json` when moving profile paths.
pub fn rebase_upgraded_settings(source: &Path, destination: &Path) -> ServerResult<()> {
    rebase_upgraded_settings_at(source, destination, destination)
}

/// Rewrite staged files to their final profile path before atomic publication.
pub(crate) fn rebase_upgraded_settings_at(source: &Path, destination: &Path, files: &Path) -> ServerResult<()> {
    fn rebase_path(raw: &str, from_root: &Path, to_root: &Path) -> Option<String> {
        let normalize = |text: &str| text.strip_prefix(r"\\?\").unwrap_or(text).to_owned();
        let normalized = normalize(raw);
        let source = normalize(&from_root.to_string_lossy());
        let candidate = Path::new(&normalized);
        if !candidate.is_absolute() {
            return None;
        }
        let source = Path::new(&source);
        let rel = match candidate.strip_prefix(source) {
            Ok(rel) => rel,
            // The same directory may be recorded through a link (macOS `/var` is
            // `/private/var`), while manifests keep the canonical root.
            Err(_) => {
                let real_source = resolve_existing_prefix(source);
                let owner = candidate
                    .ancestors()
                    .find(|dir| resolve_existing_prefix(dir) == real_source)?;
                candidate.strip_prefix(owner).ok()?
            }
        };
        Some(to_root.join(rel).to_string_lossy().into_owned())
    }

    /// Canonicalizes as much of `path` as still exists; the original profile may be gone.
    fn resolve_existing_prefix(path: &Path) -> PathBuf {
        path.ancestors()
            .find_map(|dir| {
                let real = fs::canonicalize(dir).ok()?;
                Some(real.join(path.strip_prefix(dir).ok()?))
            })
            .unwrap_or_else(|| path.to_path_buf())
    }

    // Rebase any self-owned paths inside `server.json` (e.g. profile-local library/vst3 roots).
    let profile_path = files.join(SERVER_PROFILE_FILE);
    if profile_path.is_file()
        && let Ok(raw) = fs::read_to_string(&profile_path)
        && let Ok(mut prof) = serde_json::from_str::<crate::profile::ServerProfile>(&raw)
    {
        let mut changed = false;
        for root in prof.library_roots.iter_mut().chain(&mut prof.vst3_roots) {
            if let Some(next) = rebase_path(&root.to_string_lossy(), source, destination) {
                *root = PathBuf::from(next);
                changed = true;
            }
        }
        if changed {
            fs::write(&profile_path, serde_json::to_vec_pretty(&prof)?)?;
        }
    }

    // Collect root + `zones/<id>` + `groups/<id>` subdirectories.
    let mut subdirs = vec![PathBuf::new()];
    if files.join("local").is_dir() { subdirs.push(PathBuf::from("local")); }
    for kind in ["zones", "groups"] {
        let dir = files.join(kind);
        if let Ok(rd) = fs::read_dir(&dir) {
            for entry in rd.flatten() {
                if entry.path().is_dir() {
                    subdirs.push(Path::new(kind).join(entry.file_name()));
                }
            }
        }
    }

    for sub in subdirs {
        let dst_dir = if sub.as_os_str().is_empty() {
            files.to_path_buf()
        } else {
            files.join(&sub)
        };
        let src_dir = if sub.as_os_str().is_empty() {
            source.to_path_buf()
        } else {
            source.join(&sub)
        };

        for suffix in ["", ".bak"] {
            let file = dst_dir.join(format!("settings.json{suffix}"));
            if !file.is_file() {
                continue;
            }
            let Ok(raw) = fs::read_to_string(&file) else {
                continue;
            };
            let Ok(mut value) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            let Some(obj) = value.as_object_mut() else {
                continue;
            };
            for key in ["cachePath", "musicCachePath"] {
                if let Some(s) = obj.get(key).and_then(Value::as_str)
                    && let Some(next) = rebase_path(s, source, destination)
                {
                    obj.insert(key.into(), Value::String(next));
                }
            }
            let old_assets = src_dir.join("dsp-assets");
            let new_assets = destination.join(&sub).join("dsp-assets");
            if let Some(ir) = obj
                .get("audioProcessing")
                .and_then(|v| v.get("convolverIrPath"))
                .and_then(Value::as_str)
                .map(str::to_string)
                && let Some(next) = rebase_path(&ir, &old_assets, &new_assets)
                && let Some(ap) = obj.get_mut("audioProcessing").and_then(Value::as_object_mut)
            {
                ap.insert("convolverIrPath".into(), Value::String(next));
            }
            if let Some(scenes) = obj.get_mut("dspScenes").and_then(Value::as_array_mut) {
                for scene in scenes {
                    if let Some(nodes) = scene
                        .pointer_mut("/graph/nodes")
                        .and_then(Value::as_array_mut)
                    {
                        for node in nodes {
                            if let Some(ir) = node
                                .pointer("/params/impulseResponsePath")
                                .and_then(Value::as_str)
                                .map(str::to_string)
                                && let Some(next) = rebase_path(&ir, &old_assets, &new_assets)
                                && let Some(params) =
                                    node.get_mut("params").and_then(Value::as_object_mut)
                            {
                                params.insert("impulseResponsePath".into(), Value::String(next));
                            }
                        }
                    }
                }
            }
            fs::write(&file, serde_json::to_vec(&value)?)?;
        }
        // Canonical DSP files contain retained absolute paths as well as IDs. Rebase
        // only paths owned by the original profile; external plugin/library paths stay intact.
        fn rewrite(value: &mut Value, source: &Path, destination: &Path) {
            match value {
                Value::String(raw) => { if let Some(next) = rebase_path(raw, source, destination) { *raw = next; } }
                Value::Array(items) => { for item in items { rewrite(item, source, destination); } }
                Value::Object(fields) => { for (key, item) in fields {
                    if matches!(key.as_str(), "path" | "modulePath" | "impulseResponsePath" | "convolverIrPath" | "vst3StatePath" | "vst3ModulePath" | "scanRoots") || item.is_object() || item.is_array() {
                        rewrite(item, source, destination);
                    }
                } }
                _ => {}
            }
        }
        for name in ["dsp-assets/assets.json", "dsp-assets/catalog.json", "dsp-vst3/vst3-catalog.json", "settings.json", "settings.json.bak"] {
            let path = dst_dir.join(name);
            if !path.is_file() { continue; }
            let mut value: Value = serde_json::from_slice(&fs::read(&path)?)?;
            rewrite(&mut value, source, destination);
            fs::write(path, serde_json::to_vec_pretty(&value)?)?;
        }
    }
    Ok(())
}
