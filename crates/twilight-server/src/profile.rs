//! Server profile (`server.json`) validation and exclusive `server.lock` `{ pid }` guard.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{ServerError, ServerResult};

/// File name storing persistent profile identity & library roots inside `--data`.
pub const SERVER_PROFILE_FILE: &str = "server.json";
/// File name holding exclusive advisory + OS lock (`{ "pid": <pid> }`).
pub const SERVER_LOCK_FILE: &str = "server.lock";
/// Transient NDJSON named pipe endpoint & 64-hex token file.
pub const SERVER_RUN_FILE: &str = "server-run.json";
/// Transient service lifecycle log file.
pub const SERVER_SERVICE_LOG_FILE: &str = "server-service.log";

/// Persistent configuration stored in `<data>/server.json` (`profile.ts` parity).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerProfile {
    pub version: u32,
    pub id: String,
    pub library_roots: Vec<PathBuf>,
    pub vst3_roots: Vec<PathBuf>,
    #[serde(default)]
    pub remote_plugin_management: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct LockPayload {
    pid: u32,
}

/// Active exclusive lock handle holding `<data>/server.lock`.
#[derive(Debug)]
pub struct ServerProfileLock {
    path: PathBuf,
    _file: fs::File,
}

impl Drop for ServerProfileLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Validates that `dir` is an absolute path as required for all server profile operations.
pub fn require_absolute_path(dir: &Path, flag_name: &str) -> ServerResult<()> {
    if !dir.is_absolute() {
        return Err(ServerError::InvalidArgument(format!(
            "{flag_name} must be an absolute path: {}",
            dir.display()
        )));
    }
    Ok(())
}

/// Initializes an empty Server profile directory (`server.json` created exclusively via `O_CREAT|O_EXCL`).
pub fn initialize_server_profile(
    directory: &Path,
    library_roots: &[PathBuf],
) -> ServerResult<ServerProfile> {
    require_absolute_path(directory, "--data")?;
    let mut canonical_roots = Vec::with_capacity(library_roots.len());
    for root in library_roots {
        require_absolute_path(root, "--library")?;
        let real = fs::canonicalize(root)?;
        if !real.is_dir() {
            return Err(ServerError::InvalidArgument(format!(
                "library root is not a directory: {}",
                root.display()
            )));
        }
        canonical_roots.push(real);
    }

    fs::create_dir_all(directory)?;
    if fs::read_dir(directory)?.next().is_some() {
        return Err(ServerError::InvalidArgument(
            "initialization requires an empty directory; never reuse desktop data directory".into(),
        ));
    }

    let profile = ServerProfile {
        version: 1,
        id: Uuid::new_v4().to_string(),
        library_roots: canonical_roots,
        vst3_roots: Vec::new(),
        remote_plugin_management: false,
    };

    let path = directory.join(SERVER_PROFILE_FILE);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    let mut json = serde_json::to_vec_pretty(&profile)?;
    json.push(b'\n');
    file.write_all(&json)?;
    file.sync_all()?;
    Ok(profile)
}

/// Loads and validates `<data>/server.json`.
pub fn read_server_profile(directory: &Path) -> ServerResult<ServerProfile> {
    require_absolute_path(directory, "--data")?;
    let path = directory.join(SERVER_PROFILE_FILE);
    if !path.exists() {
        return Err(ServerError::NotFound(format!(
            "missing profile descriptor {}",
            path.display()
        )));
    }
    let raw = fs::read_to_string(&path)?;
    let profile: ServerProfile = serde_json::from_str(&raw)?;
    if profile.version != 1 || Uuid::parse_str(&profile.id).is_err() {
        return Err(ServerError::InvalidArgument(
            "invalid server.json format".into(),
        ));
    }
    for root in profile.library_roots.iter().chain(&profile.vst3_roots) {
        if !root.is_absolute() {
            return Err(ServerError::InvalidArgument(format!(
                "profile path root must be absolute: {}",
                root.display()
            )));
        }
    }
    Ok(profile)
}

/// Atomically claims `<data>/server.lock` with current PID (`create_new(true)`).
pub fn lock_server_profile(directory: &Path) -> ServerResult<ServerProfileLock> {
    require_absolute_path(directory, "--data")?;
    let lock_path = directory.join(SERVER_LOCK_FILE);
    let mut file = match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&lock_path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(ServerError::Locked(format!(
                "profile is already locked ({})",
                lock_path.display()
            )));
        }
        Err(e) => return Err(ServerError::Io(e)),
    };
    let payload = serde_json::to_vec(&LockPayload {
        pid: std::process::id(),
    })?;
    file.write_all(&payload)?;
    file.sync_all()?;
    Ok(ServerProfileLock {
        path: lock_path,
        _file: file,
    })
}

/// Removes a stale `<data>/server.lock` ONLY if its recorded PID is no longer alive.
pub fn unlock_stopped_server_profile(directory: &Path) -> ServerResult<u32> {
    let _ = read_server_profile(directory)?;
    let lock_path = directory.join(SERVER_LOCK_FILE);
    if !lock_path.exists() {
        return Err(ServerError::NotFound("server.lock is not present".into()));
    }
    let raw = fs::read_to_string(&lock_path)?;
    let LockPayload { pid } = serde_json::from_str(&raw)
        .map_err(|_| ServerError::InvalidArgument("corrupt server.lock PID".into()))?;
    if pid == 0 {
        return Err(ServerError::InvalidArgument("invalid lock PID 0".into()));
    }
    if is_process_alive(pid) {
        return Err(ServerError::Locked(format!(
            "server process {pid} is still alive; cannot unlock"
        )));
    }
    fs::remove_file(&lock_path)?;
    let run_path = directory.join(SERVER_RUN_FILE);
    if run_path.exists() {
        let _ = fs::remove_file(run_path);
    }
    Ok(pid)
}

/// Only a confirmed missing process permits stale lock removal.
#[must_use]
pub fn is_process_alive(pid: u32) -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{
            GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        const STILL_ACTIVE: u32 = 259;

        // SAFETY: Valid PID passed to `OpenProcess`; handle is always closed via `CloseHandle`.
        unsafe {
            let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return false;
            };
            let mut exit_code = 0u32;
            let ok = GetExitCodeProcess(handle, &mut exit_code).is_ok();
            let _ = CloseHandle(handle);
            ok && exit_code == STILL_ACTIVE
        }
    }
    #[cfg(unix)]
    {
        unsafe extern "C" { fn kill(pid: i32, signal: i32) -> i32; }
        let Ok(pid) = i32::try_from(pid) else { return false };
        // Signal 0 checks existence without delivering a signal. EPERM also
        // means the process exists, but belongs to another user.
        pid > 0 && (unsafe { kill(pid, 0) } == 0
            || std::io::Error::last_os_error().kind() == std::io::ErrorKind::PermissionDenied)
    }
}
