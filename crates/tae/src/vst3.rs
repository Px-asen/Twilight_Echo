//! External ASIO & VST3 helper process runners (`twilight-asio-helper.exe`,
//! `twilight-vst3-scanner.exe`, `twilight-vst3-host.exe`) and `Vst3CatalogService`.

use crate::error::{TaeError, TaeResult};
use crate::types::DspNode;
use parking_lot::{Condvar, Mutex, RwLock};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Helper executable metadata for diagnostics & tests.
pub const ASIO_HELPER_EXE: &str = if cfg!(windows) {
    "twilight-asio-helper.exe"
} else {
    "twilight-asio-helper"
};
pub const VST3_SCANNER_EXE: &str = if cfg!(windows) {
    "twilight-vst3-scanner.exe"
} else {
    "twilight-vst3-scanner"
};
pub const VST3_HOST_EXE: &str = if cfg!(windows) {
    "twilight-vst3-host.exe"
} else {
    "twilight-vst3-host"
};

/// Raw parameter descriptor emitted by `twilight-vst3-scanner.exe` (`unit` + `flags` bitmask).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Vst3ScannerParameter {
    #[serde(default)]
    pub id: u32,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub short_title: String,
    #[serde(default, alias = "units")]
    pub unit: String,
    #[serde(default)]
    pub default_normalized_value: f64,
    #[serde(default)]
    pub step_count: u32,
    #[serde(default)]
    pub flags: i32,
    #[serde(default)]
    pub is_bypass: bool,
    #[serde(default)]
    pub is_automatable: bool,
    #[serde(default)]
    pub is_read_only: bool,
}

impl Vst3ScannerParameter {
    /// Hidden parameter flag (`flags & 16 != 0`, matching `Vst3ParameterEditor.vue`).
    #[must_use]
    pub const fn is_hidden(&self) -> bool {
        (self.flags & 16) != 0
    }

    /// Read-only parameter flag (`flags & 2 != 0` or `is_read_only`).
    #[must_use]
    pub const fn is_read_only(&self) -> bool {
        self.is_read_only || (self.flags & 2) != 0
    }

    #[must_use]
    pub fn into_descriptor(self) -> Vst3ParameterDescriptor {
        let read_only = self.is_read_only();
        let automatable = self.is_automatable || (self.flags & 1) != 0;
        let bypass = self.is_bypass || (self.flags & 8) != 0;
        Vst3ParameterDescriptor {
            id: self.id,
            title: self.title,
            short_title: self.short_title,
            units: self.unit,
            default_normalized_value: self.default_normalized_value,
            step_count: self.step_count,
            is_bypass: bypass,
            is_automatable: automatable,
            is_read_only: read_only,
        }
    }
}

/// Parameter descriptor parsed from `twilight-vst3-scanner.exe` / `twilight-vst3-host.exe`.
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Vst3ParameterDescriptor {
    pub id: u32,
    pub title: String,
    pub short_title: String,
    pub units: String,
    pub default_normalized_value: f64,
    pub step_count: u32,
    pub is_bypass: bool,
    pub is_automatable: bool,
    pub is_read_only: bool,
}

impl<'de> Deserialize<'de> for Vst3ParameterDescriptor {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = Vst3ScannerParameter::deserialize(deserializer)?;
        Ok(raw.into_descriptor())
    }
}

/// Parses `twilight-vst3-scanner.exe --module` output (single-object, array, or `plugins`/`classes` wrapper),
/// preserving `flags` and filtering hidden (`flags & 16 != 0`) parameters when converting to descriptors.
pub fn parse_vst3_scanner_output(raw_json: &str) -> TaeResult<Vec<Vst3PluginEntry>> {
    let val: Value = serde_json::from_str(raw_json.trim())?;
    if let Some(err_val) = val.get("error").filter(|v| !v.is_null()) {
        let msg = err_val
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| err_val.to_string());
        if !msg.is_empty() && msg != "false" {
            return Err(TaeError::EngineOperation(format!(
                "VST3 scanner reported error: {msg}"
            )));
        }
    }
    let raw_plugins: Vec<Value> = if let Some(arr) = val
        .get("plugins")
        .or_else(|| val.get("classes"))
        .and_then(Value::as_array)
    {
        arr.clone()
    } else if let Some(arr) = val.as_array() {
        arr.clone()
    } else if val.is_object() && val.get("classId").is_some() {
        vec![val]
    } else {
        Vec::new()
    };

    let mut out = Vec::with_capacity(raw_plugins.len());
    for mut p in raw_plugins {
        if let Some(params) = p.get("parameters").and_then(Value::as_array) {
            let mut visible_params = Vec::new();
            for item in params {
                let raw_param: Vst3ScannerParameter = serde_json::from_value(item.clone())?;
                if !raw_param.is_hidden() {
                    visible_params.push(serde_json::to_value(raw_param.into_descriptor())?);
                }
            }
            if let Some(obj) = p.as_object_mut() {
                obj.insert("parameters".into(), Value::Array(visible_params));
            }
        }
        out.push(serde_json::from_value(p)?);
    }
    Ok(out)
}

/// Discovered VST3 component metadata stored in [`Vst3CatalogService`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Vst3PluginEntry {
    pub class_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub vendor: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub sub_categories: String,
    #[serde(default)]
    pub has_editor: bool,
    #[serde(default)]
    pub latency_samples: u32,
    #[serde(default)]
    pub parameters: Vec<Vst3ParameterDescriptor>,
    #[serde(default)]
    pub module_path: PathBuf,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub quarantined: bool,
    #[serde(default)]
    pub quarantine_reason: String,
}

/// Self-test JSON / status returned by helper executables.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct HelperSelfTestResult {
    pub binary: String,
    pub path: PathBuf,
    pub ok: bool,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub protocol_version: Option<u32>,
    #[serde(default)]
    pub raw_json: Value,
}

/// Resolves an audio helper executable by checking optional override dir, exe directory,
/// `resources/audio-engine`, and `PATH`.
#[must_use]
pub fn locate_helper_binary(binary_name: &str, search_dirs: &[PathBuf]) -> Option<PathBuf> {
    for dir in search_dirs {
        let candidate = dir.join(binary_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join(binary_name);
            if sibling.is_file() {
                return Some(sibling);
            }
            let res = dir.join("resources").join("audio-engine").join(binary_name);
            if res.is_file() {
                return Some(res);
            }
            if let Some(parent_dir) = dir.parent() {
                let parent_sibling = parent_dir.join(binary_name);
                if parent_sibling.is_file() {
                    return Some(parent_sibling);
                }
                let parent_res = parent_dir
                    .join("resources")
                    .join("audio-engine")
                    .join(binary_name);
                if parent_res.is_file() {
                    return Some(parent_res);
                }
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        for rel in [
            Path::new("resources").join("audio-engine"),
            Path::new("..").join("resources").join("audio-engine"),
            Path::new("..")
                .join("..")
                .join("resources")
                .join("audio-engine"),
        ] {
            let candidate = cwd.join(rel).join(binary_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(binary_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Runs a helper binary synchronously with a strict timeout and captures stdout/stderr.
pub fn run_helper_command(
    binary_path: &Path,
    args: &[&str],
    timeout: Duration,
) -> TaeResult<(String, String)> {
    let mut cmd = Command::new(binary_path);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd.spawn()?;
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            let output = child.wait_with_output()?;
            let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
            let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
            if status.success() {
                return Ok((stdout, stderr));
            }
            return Err(TaeError::ProcessFailed {
                binary: binary_path.display().to_string(),
                status: status.code(),
                stderr: if stderr.trim().is_empty() {
                    stdout
                } else {
                    stderr
                },
            });
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(TaeError::ProcessFailed {
                binary: binary_path.display().to_string(),
                status: None,
                stderr: format!("timed out after {}ms", timeout.as_millis()),
            });
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Executes `--self-test` on a Twilight helper binary (`twilight-asio-helper.exe`,
/// `twilight-vst3-scanner.exe`, or `twilight-vst3-host.exe`).
pub fn run_helper_self_test(
    binary_name: &str,
    search_dirs: &[PathBuf],
    timeout: Duration,
) -> TaeResult<HelperSelfTestResult> {
    let path =
        locate_helper_binary(binary_name, search_dirs).ok_or_else(|| TaeError::ProcessFailed {
            binary: binary_name.to_string(),
            status: None,
            stderr: "binary not found in search paths or PATH".to_string(),
        })?;
    let (stdout, _stderr) = run_helper_command(&path, &["--self-test"], timeout)?;
    let parsed: Value = serde_json::from_str(stdout.trim()).unwrap_or_else(|_| {
        json!({
            "raw": stdout.trim(),
            "ok": true
        })
    });
    let ok = parsed
        .get("ok")
        .and_then(Value::as_bool)
        .or_else(|| parsed.get("available").and_then(Value::as_bool))
        .unwrap_or(true);
    let version = parsed
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let protocol_version = parsed
        .get("protocolVersion")
        .and_then(Value::as_u64)
        .map(|n| n as u32);
    Ok(HelperSelfTestResult {
        binary: binary_name.to_string(),
        path,
        ok,
        version,
        protocol_version,
        raw_json: parsed,
    })
}

/// Computes lowercase hex SHA-256 digest of a file using buffered streaming.
pub fn sha256_file_hex(path: &Path) -> TaeResult<String> {
    let mut file = BufReader::new(File::open(path)?);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex_encode(&hasher.finalize()))
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Resolves the actual binary payload file inside a Windows/macOS `.vst3` bundle directory or file.
#[must_use]
pub fn resolve_vst3_binary_file(module_path: &Path) -> Option<PathBuf> {
    if module_path.is_file() {
        return Some(module_path.to_path_buf());
    }
    if module_path.is_dir() {
        let stem = module_path.file_stem()?.to_str()?;
        let win_bin = module_path
            .join("Contents")
            .join("x86_64-win")
            .join(format!("{stem}.vst3"));
        if win_bin.is_file() {
            return Some(win_bin);
        }
        let mac_bin = module_path.join("Contents").join("MacOS").join(stem);
        if mac_bin.is_file() {
            return Some(mac_bin);
        }
    }
    None
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Vst3CatalogFile {
    #[serde(default = "default_vst3_enabled")]
    enabled: bool,
    #[serde(default)]
    scan_roots: Option<Vec<PathBuf>>,
    #[serde(default)]
    entries: Vec<Vst3PluginEntry>,
    #[serde(default)]
    quarantined_modules: BTreeMap<String, String>,
    #[serde(default)]
    disabled_plugins: HashSet<String>,
}

fn default_vst3_enabled() -> bool {
    true
}

/// Discovers, fingerprints, quarantines, and resolves VST3 DSP modules.
pub struct Vst3CatalogService {
    write_lane: parking_lot::Mutex<()>,
    enabled: RwLock<bool>,
    storage_path: RwLock<Option<PathBuf>>,
    search_dirs: RwLock<Vec<PathBuf>>,
    scan_roots: RwLock<Vec<PathBuf>>,
    entries: RwLock<BTreeMap<(PathBuf, String), Vst3PluginEntry>>,
    quarantined_modules: RwLock<BTreeMap<String, String>>,
    disabled_plugins: RwLock<HashSet<String>>,
    allowed_roots: RwLock<Vec<PathBuf>>,
    timeout: Duration,
}

impl Default for Vst3CatalogService {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl Vst3CatalogService {
    /// Creates a catalog service using `helper_search_dirs` for scanner/host binaries.
    #[must_use]
    pub fn new(helper_search_dirs: Vec<PathBuf>) -> Self {
        let mut scan_roots = Vec::new();
        if cfg!(windows) {
            if let Some(cf) = std::env::var_os("CommonProgramFiles") {
                scan_roots.push(PathBuf::from(cf).join("VST3"));
            }
        }
        Self {
            write_lane:parking_lot::Mutex::new(()),
            enabled: RwLock::new(true),
            storage_path: RwLock::new(None),
            search_dirs: RwLock::new(helper_search_dirs),
            scan_roots: RwLock::new(scan_roots),
            entries: RwLock::new(BTreeMap::new()),
            quarantined_modules: RwLock::new(BTreeMap::new()),
            disabled_plugins: RwLock::new(HashSet::new()),
            allowed_roots: RwLock::new(Vec::new()),
            timeout: Duration::from_secs(10),
        }
    }

    /// Binds a persistent `vst3-catalog.json` directory and loads any stored catalog state.
    pub fn bind_storage_dir(&self, dir: impl AsRef<Path>) -> TaeResult<()> {
        let catalog_path = dir.as_ref().join("vst3-catalog.json");
        if catalog_path.is_file() {
            let text = std::fs::read_to_string(&catalog_path)?;
            if let Ok(file) = serde_json::from_str::<Vst3CatalogFile>(&text) {
                *self.enabled.write() = file.enabled;
                if let Some(roots)=file.scan_roots {
                    *self.scan_roots.write() = roots;
                }
                let mut entries = self.entries.write();
                entries.clear();
                for entry in file.entries {
                    entries.insert((entry.module_path.clone(), entry.class_id.clone()), entry);
                }
                *self.quarantined_modules.write() = file.quarantined_modules;
                *self.disabled_plugins.write() = file.disabled_plugins;
            }
        }
        *self.storage_path.write() = Some(catalog_path);
        Ok(())
    }

    fn persist_configuration(&self,enabled:bool,roots:&[PathBuf])->TaeResult<()> {
        let Some(path)=self.storage_path.read().clone() else{return Ok(())};
        if let Some(parent)=path.parent(){std::fs::create_dir_all(parent)?;}
        let payload=Vst3CatalogFile{enabled,scan_roots:Some(roots.to_vec()),entries:self.entries.read().values().cloned().collect(),quarantined_modules:self.quarantined_modules.read().clone(),disabled_plugins:self.disabled_plugins.read().clone()};
        let tmp=path.with_extension("json.tmp");
        std::fs::write(&tmp,serde_json::to_vec_pretty(&payload)?)?;
        std::fs::rename(tmp,path)?;Ok(())
    }
    fn save_if_bound(&self) {
        let _write=self.write_lane.lock();
        if let Err(error)=self.persist_configuration(*self.enabled.read(),&self.scan_roots.read()){
            tracing::warn!(%error,"failed to persist VST3 catalog");
        }
    }
    pub fn set_enabled_checked(&self,on:bool)->TaeResult<()>{
        let _write=self.write_lane.lock();self.persist_configuration(on,&self.scan_roots.read())?;*self.enabled.write()=on;Ok(())
    }
    pub fn edit_root_checked(&self,path:&Path,add:bool)->TaeResult<()>{
        let _write=self.write_lane.lock();let mut roots=self.scan_roots.read().clone();
        if add {if roots.iter().any(|p|p==path){return Ok(())}roots.push(path.to_owned());}
        else {roots.retain(|p|p!=path);}
        self.persist_configuration(*self.enabled.read(),&roots)?;*self.scan_roots.write()=roots;Ok(())
    }
    /// Returns whether VST3 plugin hosting & scanning are globally enabled.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        *self.enabled.read()
    }

    /// Enables or disables VST3 plugin hosting & scanning and persists the catalog state.
    pub fn set_enabled(&self, enabled: bool) {
        if let Err(e)=self.set_enabled_checked(enabled){tracing::warn!(%e,"could not set VST3 enabled");}
    }

    /// Configures allowed root directories for strict path security checks.
    /// When empty, any valid existing `.vst3` file/bundle passes root restriction.
    pub fn set_allowed_roots(&self, roots: Vec<PathBuf>) {
        *self.allowed_roots.write() = roots;
    }

    /// Returns configured VST3 scan root directories.
    #[must_use]
    pub fn scan_roots(&self) -> Vec<PathBuf> {
        self.scan_roots.read().clone()
    }

    /// Adds a VST3 plugin scan directory.
    pub fn add_scan_root(&self, root: PathBuf) {
        if let Err(e)=self.edit_root_checked(&root,true){tracing::warn!(%e,"could not add VST3 scan root");}
    }

    /// Removes a VST3 plugin scan directory.
    pub fn remove_scan_root(&self, root: &Path) {
        if let Err(e)=self.edit_root_checked(root,false){tracing::warn!(%e,"could not remove VST3 scan root");}
    }

    /// Marks a plugin (`class_id` or `sha256`) enabled or disabled.
    pub fn set_plugin_enabled(&self, key: &str, enabled: bool) {
        let mut disabled = self.disabled_plugins.write();
        if enabled {
            disabled.remove(key);
        } else {
            disabled.insert(key.to_string());
        }
        drop(disabled);
        self.save_if_bound();
    }

    /// Returns whether a plugin (`class_id` / `sha256`) is enabled.
    #[must_use]
    pub fn is_plugin_enabled(&self, class_id: &str, sha256: &str) -> bool {
        let disabled = self.disabled_plugins.read();
        !disabled.contains(class_id) && (sha256.is_empty() || !disabled.contains(sha256))
    }

    /// Registers helper executable search directories.
    pub fn helpers_present(&self)->bool {
        let dirs=self.search_dirs.read();
        locate_helper_binary(VST3_SCANNER_EXE,&dirs).is_some() && locate_helper_binary(VST3_HOST_EXE,&dirs).is_some()
    }
    pub fn set_helper_search_dirs(&self, dirs: Vec<PathBuf>) {
        *self.search_dirs.write() = dirs;
    }

    /// Directly registers a pre-scanned plugin entry (primarily for persistence restore or tests).
    pub fn register_entry(&self, entry: Vst3PluginEntry) {
        self.entries
            .write()
            .insert((entry.module_path.clone(), entry.class_id.clone()), entry);
    }

    /// Marks a module path or `sha256` hash as quarantined with a diagnostic reason.
    pub fn quarantine(&self, key: impl Into<String>, reason: impl Into<String>) {
        let key = key.into();
        let reason = reason.into();
        self.quarantined_modules
            .write()
            .insert(key.clone(), reason.clone());
        let mut entries = self.entries.write();
        for entry in entries.values_mut() {
            if entry.module_path.to_string_lossy() == key
                || entry.class_id == key
                || (!entry.sha256.is_empty() && entry.sha256 == key)
            {
                entry.quarantined = true;
                entry.quarantine_reason = reason.clone();
            }
        }
        drop(entries);
        self.save_if_bound();
    }

    /// Lifts quarantine for `key` (module path, class ID, or SHA-256 digest).
    pub fn unquarantine(&self, key: &str) {
        self.quarantined_modules.write().remove(key);
        let mut entries = self.entries.write();
        for entry in entries.values_mut() {
            if entry.module_path.to_string_lossy() == key
                || entry.class_id == key
                || entry.sha256 == key
            {
                entry.quarantined = false;
                entry.quarantine_reason.clear();
            }
        }
        drop(entries);
        self.save_if_bound();
    }

    /// Lists all cataloged VST3 plugin components.
    #[must_use]
    pub fn list_entries(&self) -> Vec<Vst3PluginEntry> {
        self.entries.read().values().cloned().collect()
    }

    /// Collects candidate `.vst3` files/bundles across configured scan roots.
    #[must_use]
    pub fn discover_module_paths(&self) -> Vec<PathBuf> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for root in self.scan_roots.read().iter() {
            collect_vst3_paths(root, 4, &mut seen, &mut out);
        }
        out.sort();
        out
    }

    /// Probes a single `.vst3` module via `twilight-vst3-scanner.exe --module <path>`.
    pub fn scan_module(&self, module_path: &Path) -> TaeResult<Vec<Vst3PluginEntry>> {
        if !self.is_enabled() {
            return Err(TaeError::Vst3Blocked("VST3 hosting is disabled".into()));
        }
        self.validate_security_path(module_path)?;
        let bin_file = resolve_vst3_binary_file(module_path).ok_or_else(|| {
            TaeError::Vst3Blocked(format!(
                "missing VST3 binary inside `{}`",
                module_path.display()
            ))
        })?;
        let sha256 = sha256_file_hex(&bin_file)?;

        if let Some(reason) = self.find_quarantine_reason(module_path, "", &sha256) {
            return Err(TaeError::Vst3Blocked(reason));
        }

        let scanner = {
            let dirs = self.search_dirs.read();
            locate_helper_binary(VST3_SCANNER_EXE, &dirs).ok_or_else(|| {
                TaeError::ProcessFailed {
                    binary: VST3_SCANNER_EXE.into(),
                    status: None,
                    stderr: "scanner binary not found".into(),
                }
            })?
        };
        let mod_str = module_path.to_str().ok_or(TaeError::InvalidArgument)?;
        let (stdout, _stderr) =
            match run_helper_command(&scanner, &["--module", mod_str], self.timeout) {
                Ok(out) => out,
                Err(err) => {
                    self.quarantine(sha256.clone(), format!("scanner failed: {err}"));
                    return Err(err);
                }
            };

        let parsed = match parse_vst3_scanner_output(&stdout) {
            Ok(p) => p,
            Err(err) => {
                self.quarantine(sha256, format!("scanner error: {err}"));
                return Err(err);
            }
        };
        let mut scanned = Vec::new();
        for mut entry in parsed {
            entry.module_path = module_path.to_path_buf();
            entry.sha256 = sha256.clone();
            if let Some(reason) = self.find_quarantine_reason(module_path, &entry.class_id, &sha256)
            {
                entry.quarantined = true;
                entry.quarantine_reason = reason;
            }
            self.register_entry(entry.clone());
            scanned.push(entry);
        }
        self.save_if_bound();
        Ok(scanned)
    }

    /// Scans all `.vst3` modules discovered across configured `scan_roots`.
    pub fn scan_all_discovered(&self) -> Vec<(PathBuf, TaeResult<Vec<Vst3PluginEntry>>)> {
        if !self.is_enabled() {
            return Vec::new();
        }
        self.discover_module_paths()
            .into_iter()
            .map(|p| {
                let res = self.scan_module(&p);
                (p, res)
            })
            .collect()
    }

    /// Inspects a live plugin instance using `twilight-vst3-host.exe --inspect`.
    pub fn inspect_module_in_host(&self, module_path: &Path, class_id: &str) -> TaeResult<Value> {
        let entry = self.resolve_available_module(module_path, class_id)?;
        let host = {
            let dirs = self.search_dirs.read();
            locate_helper_binary(VST3_HOST_EXE, &dirs).ok_or_else(|| TaeError::ProcessFailed {
                binary: VST3_HOST_EXE.into(),
                status: None,
                stderr: "host binary not found".into(),
            })?
        };
        let mod_str = entry
            .module_path
            .to_str()
            .ok_or(TaeError::InvalidArgument)?;
        let (stdout, _) = run_helper_command(&host, &["--inspect", mod_str], self.timeout)?;
        Ok(serde_json::from_str(stdout.trim())?)
    }

    /// Opens an out-of-process `IPlugView` GUI editor session via `twilight-vst3-host.exe --editor`.
    pub fn open_editor_session(
        &self,
        mut request: Vst3EditorOpenRequest,
    ) -> TaeResult<Vst3EditorSession> {
        let entry = self.resolve_available_module(&request.module_path, &request.class_id)?;
        if !self.is_plugin_enabled(&entry.class_id, &entry.sha256) {
            return Err(TaeError::Vst3Blocked("VST3 plugin is disabled".into()));
        }
        request.module_path = entry.module_path;
        let host = {
            let dirs = self.search_dirs.read();
            locate_helper_binary(VST3_HOST_EXE, &dirs).ok_or_else(|| TaeError::ProcessFailed {
                binary: VST3_HOST_EXE.into(),
                status: None,
                stderr: "host binary not found".into(),
            })?
        };
        Vst3EditorSession::open(&host, request)
    }

    /// Validates module path security, fingerprint consistency, and quarantine status before loading.
    pub fn resolve_available_module(
        &self,
        module_path: &Path,
        class_id: &str,
    ) -> TaeResult<Vst3PluginEntry> {
        if !self.is_enabled() {
            return Err(TaeError::Vst3Blocked("VST3 hosting is disabled".into()));
        }
        self.validate_security_path(module_path)?;
        let bin_file = resolve_vst3_binary_file(module_path).ok_or_else(|| {
            TaeError::Vst3Blocked(format!(
                "VST3 binary not found for `{}`",
                module_path.display()
            ))
        })?;
        let current_sha = sha256_file_hex(&bin_file)?;
        if let Some(reason) = self.find_quarantine_reason(module_path, class_id, &current_sha) {
            return Err(TaeError::Vst3Blocked(reason));
        }

        let entries = self.entries.read();
        let key = (module_path.to_path_buf(), class_id.to_string());
        if let Some(existing) = entries.get(&key) {
            if existing.quarantined {
                return Err(TaeError::Vst3Blocked(existing.quarantine_reason.clone()));
            }
            if !existing.sha256.is_empty() && existing.sha256 != current_sha {
                return Err(TaeError::Vst3Blocked(
                    "VST3 module SHA-256 fingerprint changed since scan; re-scan required".into(),
                ));
            }
            return Ok(existing.clone());
        }

        Ok(Vst3PluginEntry {
            class_id: class_id.to_string(),
            module_path: module_path.to_path_buf(),
            sha256: current_sha,
            ..Default::default()
        })
    }

    /// Materializes `vst3ModulePath` / `vst3ClassId` / `vst3BypassReason` fields on a `vst3Plugin` node
    /// prior to sending `TAE_ApplyDspState`.
    pub fn materialize_dsp_node(&self, node: &mut DspNode) {
        let vst3_extra = node.extra.get("vst3").and_then(Value::as_object);
        let mod_path_str = node
            .params
            .get("vst3ModulePath")
            .and_then(Value::as_str)
            .or_else(|| {
                vst3_extra
                    .and_then(|o| o.get("modulePath"))
                    .and_then(Value::as_str)
            })
            .unwrap_or("")
            .trim()
            .to_string();
        let class_id = node
            .params
            .get("vst3ClassId")
            .and_then(Value::as_str)
            .or_else(|| node.params.get("vst3CatalogId").and_then(Value::as_str))
            .or_else(|| node.params.get("classId").and_then(Value::as_str))
            .or_else(|| node.params.get("catalogId").and_then(Value::as_str))
            .or_else(|| {
                vst3_extra
                    .and_then(|o| o.get("classId"))
                    .and_then(Value::as_str)
            })
            .unwrap_or("")
            .trim()
            .to_string();

        if !node.enabled || node.bypassed {
            return;
        }
        if mod_path_str.is_empty() || class_id.is_empty() {
            node.bypassed = true;
            node.params.insert(
                "vst3BypassReason".into(),
                Value::String("missing vst3ModulePath or vst3ClassId".into()),
            );
            return;
        }
        let path = Path::new(&mod_path_str);
        match self.resolve_available_module(path, &class_id) {
            Ok(entry) => {
                if !self.is_plugin_enabled(&entry.class_id, &entry.sha256) {
                    node.bypassed = true;
                    node.params.insert(
                        "vst3BypassReason".into(),
                        Value::String("VST3 plugin is disabled".into()),
                    );
                    return;
                }
                if let Some(state_path) = node
                    .params
                    .get("vst3StatePath")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let sp = Path::new(state_path);
                    let has_parent = sp
                        .components()
                        .any(|c| matches!(c, std::path::Component::ParentDir));
                    if has_parent || !sp.is_file() {
                        node.bypassed = true;
                        node.params.insert(
                            "vst3BypassReason".into(),
                            Value::String(format!("missing or invalid vst3StatePath `{state_path}`")),
                        );
                        return;
                    }
                    if !node.params.contains_key("vst3StateFormat") {
                        let fmt = if sp
                            .extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|e| e.eq_ignore_ascii_case("vstpreset"))
                        {
                            "preset"
                        } else {
                            "componentState"
                        };
                        node.params
                            .insert("vst3StateFormat".into(), Value::String(fmt.into()));
                    }
                }
                node.params.remove("vst3BypassReason");
                node.params.insert(
                    "vst3ModulePath".into(),
                    Value::String(entry.module_path.to_string_lossy().into_owned()),
                );
                node.params
                    .insert("vst3ClassId".into(), Value::String(entry.class_id));
            }
            Err(err) => {
                node.bypassed = true;
                node.params
                    .insert("vst3BypassReason".into(), Value::String(err.to_string()));
            }
        }
    }

    fn validate_security_path(&self, module_path: &Path) -> TaeResult<()> {
        if module_path.as_os_str().is_empty() {
            return Err(TaeError::Vst3Blocked("empty VST3 module path".into()));
        }
        let is_vst3_ext = module_path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("vst3"));
        if !is_vst3_ext {
            return Err(TaeError::Vst3Blocked(format!(
                "path `{}` does not end in .vst3",
                module_path.display()
            )));
        }
        for comp in module_path.components() {
            if matches!(comp, std::path::Component::ParentDir) {
                return Err(TaeError::Vst3Blocked(
                    "path traversal (`..`) rejected in VST3 module path".into(),
                ));
            }
        }
        let allowed = self.allowed_roots.read();
        if !allowed.is_empty() {
            let canon =
                std::fs::canonicalize(module_path).unwrap_or_else(|_| module_path.to_path_buf());
            let inside_allowed = allowed.iter().any(|root| {
                let canon_root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
                canon.starts_with(&canon_root)
            });
            if !inside_allowed {
                return Err(TaeError::Vst3Blocked(format!(
                    "module `{}` is outside configured VST3 scan roots",
                    module_path.display()
                )));
            }
        }
        Ok(())
    }

    fn find_quarantine_reason(&self, path: &Path, class_id: &str, sha256: &str) -> Option<String> {
        let q = self.quarantined_modules.read();
        let path_str = path.to_string_lossy();
        q.get(path_str.as_ref())
            .or_else(|| (!class_id.is_empty()).then(|| q.get(class_id)).flatten())
            .or_else(|| (!sha256.is_empty()).then(|| q.get(sha256)).flatten())
            .cloned()
    }
}

fn collect_vst3_paths(
    dir: &Path,
    depth: usize,
    seen: &mut HashSet<PathBuf>,
    out: &mut Vec<PathBuf>,
) {
    if depth == 0 || !dir.is_dir() {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let is_vst3 = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("vst3"));
        if is_vst3 {
            if seen.insert(path.clone()) {
                out.push(path);
            }
            continue;
        }
        if path.is_dir() {
            collect_vst3_paths(&path, depth - 1, seen, out);
        }
    }
}

/// Request parameters for spawning an out-of-process VST3 `IPlugView` editor session.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Vst3EditorOpenRequest {
    pub module_path: PathBuf,
    pub class_id: String,
    pub node_id: String,
    pub sample_rate: u32,
    pub channels: u32,
    pub parameters_json: Option<String>,
    pub state_path: Option<PathBuf>,
    pub state_format: Option<String>,
    pub parent_hwnd: Option<isize>,
}

/// Parameter edit emitted by an open `IPlugView` (`IComponentHandler::beginEdit/performEdit/endEdit`).
#[derive(Debug, Clone, PartialEq)]
pub struct Vst3EditorParamEdit {
    pub param_id: u32,
    pub value: f64,
    pub editing: bool,
}

/// JSON-RPC event emitted on stdout by `twilight-vst3-host.exe --editor`.
#[derive(Debug, Clone, PartialEq)]
pub enum Vst3EditorEvent {
    EditorReady {
        child_hwnd: isize,
        width: i32,
        height: i32,
        can_resize: bool,
    },
    ResizeRequested {
        width: i32,
        height: i32,
    },
    ParamChanged(Vst3EditorParamEdit),
    StateChanged {
        state_base64: String,
        format: String,
    },
    RestartComponent {
        flags: i32,
    },
    EditorClosed,
    Error(String),
}

/// Parses one newline-delimited JSON-RPC line from `twilight-vst3-host.exe --editor`.
pub fn parse_vst3_editor_event(line: &str) -> TaeResult<Vst3EditorEvent> {
    let val: Value = serde_json::from_str(line.trim())?;
    let event = val
        .get("event")
        .and_then(Value::as_str)
        .ok_or_else(|| TaeError::EngineOperation("VST3 editor event missing `event` field".into()))?;
    match event {
        "editorReady" => {
            let child_hwnd = val
                .get("childHwnd")
                .and_then(Value::as_i64)
                .ok_or_else(|| TaeError::EngineOperation("editorReady missing childHwnd".into()))?
                as isize;
            let width = val.get("width").and_then(Value::as_i64).unwrap_or(640).max(1) as i32;
            let height = val.get("height").and_then(Value::as_i64).unwrap_or(480).max(1) as i32;
            let can_resize = val
                .get("canResize")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Ok(Vst3EditorEvent::EditorReady {
                child_hwnd,
                width,
                height,
                can_resize,
            })
        }
        "resizeRequested" => {
            let width = val.get("width").and_then(Value::as_i64).unwrap_or(1).max(1) as i32;
            let height = val.get("height").and_then(Value::as_i64).unwrap_or(1).max(1) as i32;
            Ok(Vst3EditorEvent::ResizeRequested { width, height })
        }
        "paramChanged" => {
            let param_id = val
                .get("paramId")
                .and_then(Value::as_u64)
                .ok_or_else(|| TaeError::EngineOperation("paramChanged missing paramId".into()))?
                as u32;
            let value = val
                .get("value")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())
                .unwrap_or(0.0)
                .clamp(0.0, 1.0);
            let editing = val
                .get("editing")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Ok(Vst3EditorEvent::ParamChanged(Vst3EditorParamEdit {
                param_id,
                value,
                editing,
            }))
        }
        "stateChanged" => Ok(Vst3EditorEvent::StateChanged {
            state_base64: val
                .get("stateBase64")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            format: val
                .get("format")
                .and_then(Value::as_str)
                .unwrap_or("componentState")
                .to_string(),
        }),
        "restartComponent" => Ok(Vst3EditorEvent::RestartComponent {
            flags: val.get("flags").and_then(Value::as_i64).unwrap_or(0) as i32,
        }),
        "editorClosed" => Ok(Vst3EditorEvent::EditorClosed),
        "error" => Ok(Vst3EditorEvent::Error(
            val.get("message")
                .and_then(Value::as_str)
                .unwrap_or("VST3 editor host error")
                .to_string(),
        )),
        other => Err(TaeError::EngineOperation(format!(
            "unknown VST3 editor event `{other}`"
        ))),
    }
}

#[derive(Default)]
struct EditorSessionState {
    ready: bool,
    alive: bool,
    child_hwnd_raw: isize,
    initial_size_physical: Option<(i32, i32)>,
    can_resize: bool,
    pending_resize_request: Option<(i32, i32)>,
    pending_param_edits: Vec<Vst3EditorParamEdit>,
    last_error: Option<String>,
}

/// Supervised out-of-process Win32 `IPlugView` editor session backed by `twilight-vst3-host.exe --editor`.
pub struct Vst3EditorSession {
    child: Mutex<Option<Child>>,
    stdin: Mutex<Option<ChildStdin>>,
    state: Arc<(Mutex<EditorSessionState>, Condvar)>,
    reader_thread: Option<std::thread::JoinHandle<()>>,
    stderr_thread: Option<std::thread::JoinHandle<String>>,
}

impl Vst3EditorSession {
    /// Spawns `twilight-vst3-host.exe --editor` and waits for `editorReady` (or startup failure).
    pub fn open(host_binary: &Path, request: Vst3EditorOpenRequest) -> TaeResult<Self> {
        let mod_str = request
            .module_path
            .to_str()
            .ok_or(TaeError::InvalidArgument)?;
        if request.class_id.trim().is_empty() {
            return Err(TaeError::InvalidArgument);
        }

        let mut args: Vec<String> = vec![
            "--editor".into(),
            "--module".into(),
            mod_str.into(),
            "--class-id".into(),
            request.class_id.clone(),
        ];
        if !request.node_id.trim().is_empty() {
            args.push("--node-id".into());
            args.push(request.node_id.clone());
        }
        if request.sample_rate > 0 {
            args.push("--sample-rate".into());
            args.push(request.sample_rate.to_string());
        }
        if matches!(request.channels, 1 | 2 | 6 | 8) {
            args.push("--channels".into());
            args.push(request.channels.to_string());
        }
        if let (Some(sp), Some(sf)) = (&request.state_path, &request.state_format) {
            if let Some(s) = sp.to_str() {
                args.push("--state".into());
                args.push(s.into());
                args.push("--state-format".into());
                args.push(sf.clone());
            }
        }
        if let Some(params) = &request.parameters_json {
            args.push("--parameters".into());
            args.push(params.clone());
        }
        if let Some(parent_hwnd) = request.parent_hwnd.filter(|&h| h != 0) {
            args.push("--parent-hwnd".into());
            args.push(parent_hwnd.to_string());
        }

        let mut cmd = Command::new(host_binary);
        cmd.args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd.spawn()?;
        let child_stdin = child.stdin.take();
        let child_stdout = child
            .stdout
            .take()
            .ok_or_else(|| TaeError::EngineOperation("VST3 editor stdout pipe missing".into()))?;
        let child_stderr = child.stderr.take();

        let state = Arc::new((
            Mutex::new(EditorSessionState {
                alive: true,
                ..Default::default()
            }),
            Condvar::new(),
        ));
        let state_reader = Arc::clone(&state);
        let reader_thread = std::thread::Builder::new()
            .name("vst3-editor-stdout".into())
            .spawn(move || {
                let reader = BufReader::new(child_stdout);
                for line_res in reader.lines() {
                    let Ok(line) = line_res else {
                        break;
                    };
                    if line.trim().is_empty() {
                        continue;
                    }
                    if let Ok(ev) = parse_vst3_editor_event(&line) {
                        let (lock, cv) = &*state_reader;
                        let mut st = lock.lock();
                        match ev {
                            Vst3EditorEvent::EditorReady {
                                child_hwnd,
                                width,
                                height,
                                can_resize,
                            } => {
                                st.child_hwnd_raw = child_hwnd;
                                st.initial_size_physical = Some((width, height));
                                st.can_resize = can_resize;
                                st.ready = true;
                                cv.notify_all();
                            }
                            Vst3EditorEvent::ResizeRequested { width, height } => {
                                st.pending_resize_request = Some((width, height));
                            }
                            Vst3EditorEvent::ParamChanged(edit) => {
                                if let Some(existing) = st
                                    .pending_param_edits
                                    .iter_mut()
                                    .find(|e| e.param_id == edit.param_id)
                                {
                                    *existing = edit;
                                } else {
                                    st.pending_param_edits.push(edit);
                                }
                            }
                            Vst3EditorEvent::StateChanged { .. }
                            | Vst3EditorEvent::RestartComponent { .. } => {}
                            Vst3EditorEvent::EditorClosed => {
                                st.alive = false;
                                cv.notify_all();
                            }
                            Vst3EditorEvent::Error(msg) => {
                                st.last_error = Some(msg);
                                cv.notify_all();
                            }
                        }
                    }
                }
                let (lock, cv) = &*state_reader;
                let mut st = lock.lock();
                st.alive = false;
                cv.notify_all();
            })?;

        let stderr_thread = child_stderr.map(|stderr| {
            std::thread::Builder::new()
                .name("vst3-editor-stderr".into())
                .spawn(move || {
                    // Not `read_to_string`: on Windows it reads this overlapped pipe as a
                    // plain file, and a read that wakes early aborts the process.
                    let mut stderr = stderr;
                    let mut out = Vec::new();
                    let mut chunk = [0u8; 4096];
                    while let Ok(n @ 1..) = stderr.read(&mut chunk) {
                        out.extend_from_slice(&chunk[..n]);
                    }
                    String::from_utf8_lossy(&out).into_owned()
                })
                .ok()
        }).flatten();

        let mut session = Self {
            child: Mutex::new(Some(child)),
            stdin: Mutex::new(child_stdin),
            state,
            reader_thread: Some(reader_thread),
            stderr_thread,
        };

        // Wait up to 10s for editorReady, error, or early process exit.
        let deadline = Instant::now() + Duration::from_secs(10);
        let ready_err: Option<String> = {
            let (lock, cv) = &*session.state;
            let mut st = lock.lock();
            while !st.ready && st.alive && st.last_error.is_none() {
                if cv.wait_until(&mut st, deadline).timed_out() {
                    break;
                }
            }
            if st.ready {
                None
            } else if let Some(err) = st.last_error.clone() {
                Some(err)
            } else if !st.alive {
                Some("VST3 editor host exited before reporting editorReady".into())
            } else {
                Some("timed out waiting for VST3 editorReady".into())
            }
        };

        if let Some(err) = ready_err {
            session.close();
            let stderr = session
                .stderr_thread
                .take()
                .and_then(|h| h.join().ok())
                .unwrap_or_default();
            let detail = if stderr.trim().is_empty() {
                err
            } else {
                format!("{err}: {}", stderr.trim())
            };
            return Err(TaeError::ProcessFailed {
                binary: host_binary.display().to_string(),
                status: None,
                stderr: detail,
            });
        }

        Ok(session)
    }

    #[must_use]
    pub fn child_hwnd_raw(&self) -> isize {
        self.state.0.lock().child_hwnd_raw
    }

    #[must_use]
    pub fn initial_size_physical(&self) -> Option<(i32, i32)> {
        self.state.0.lock().initial_size_physical
    }

    #[must_use]
    pub fn can_resize(&self) -> bool {
        self.state.0.lock().can_resize
    }

    #[must_use]
    pub fn take_resize_request(&self) -> Option<(i32, i32)> {
        self.state.0.lock().pending_resize_request.take()
    }

    pub fn notify_host_resized(&self, width: i32, height: i32) -> TaeResult<()> {
        let w = width.max(1);
        let h = height.max(1);
        self.send_json_command(&json!({
            "cmd": "resizeHost",
            "width": w,
            "height": h
        }))
    }

    pub fn set_parameter(&self, param_id: u32, normalized_value: f64) -> TaeResult<()> {
        if !normalized_value.is_finite() {
            return Err(TaeError::InvalidArgument);
        }
        let val = normalized_value.clamp(0.0, 1.0);
        self.send_json_command(&json!({
            "cmd": "setParam",
            "paramId": param_id,
            "value": val
        }))
    }

    pub fn apply_parameters_json(&self, parameters_json: &str) -> TaeResult<()> {
        self.send_json_command(&json!({
            "cmd": "applyParameters",
            "json": parameters_json
        }))
    }

    pub fn request_state(&self) -> TaeResult<()> {
        self.send_json_command(&json!({ "cmd": "getState" }))
    }

    #[must_use]
    pub fn drain_parameter_edits(&self) -> Vec<Vst3EditorParamEdit> {
        std::mem::take(&mut self.state.0.lock().pending_param_edits)
    }

    #[must_use]
    pub fn is_alive(&self) -> bool {
        let mut child_guard = self.child.lock();
        if let Some(child) = child_guard.as_mut() {
            if let Ok(Some(_)) = child.try_wait() {
                self.state.0.lock().alive = false;
                return false;
            }
        } else {
            return false;
        }
        self.state.0.lock().alive
    }

    #[must_use]
    pub fn last_error(&self) -> Option<String> {
        self.state.0.lock().last_error.clone()
    }

    fn send_json_command(&self, payload: &Value) -> TaeResult<()> {
        let mut stdin_guard = self.stdin.lock();
        let Some(stdin) = stdin_guard.as_mut() else {
            return Err(TaeError::EngineOperation(
                "VST3 editor session is closed".into(),
            ));
        };
        let line = format!("{payload}\n");
        if let Err(err) = stdin.write_all(line.as_bytes()).and_then(|_| stdin.flush()) {
            self.state.0.lock().alive = false;
            return Err(TaeError::Io(err));
        }
        Ok(())
    }

    pub fn close(&mut self) {
        if let Some(mut stdin) = self.stdin.lock().take() {
            let _ = stdin.write_all(b"{\"cmd\":\"close\"}\n");
            let _ = stdin.flush();
        }
        if let Some(mut child) = self.child.lock().take() {
            let deadline = Instant::now() + Duration::from_millis(1500);
            let mut exited = false;
            while Instant::now() < deadline {
                if let Ok(Some(_)) = child.try_wait() {
                    exited = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            if !exited {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        if let Some(handle) = self.reader_thread.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stderr_thread.take() {
            let _ = handle.join();
        }
        self.state.0.lock().alive = false;
    }
}

impl Drop for Vst3EditorSession {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::DspNodeType;
    use serde_json::Map;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    struct TempVst3File(PathBuf);
    impl TempVst3File {
        fn new(bytes: &[u8]) -> Self {
            let id = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir =
                std::env::temp_dir().join(format!("tae_vst3_test_{}_{}", std::process::id(), id));
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join("MockPlugin.vst3");
            std::fs::write(&file, bytes).unwrap();
            Self(file)
        }
        fn dir(&self) -> &Path {
            self.0.parent().unwrap()
        }
    }
    impl Drop for TempVst3File {
        fn drop(&mut self) {
            if let Some(dir) = self.0.parent() {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }

    #[test]
    fn quarantine_and_sha256_drift_block_vst3_node_materialization() {
        let tmp = TempVst3File::new(b"mock-vst3-binary-v1");
        let sha = sha256_file_hex(&tmp.0).unwrap();

        let catalog = Vst3CatalogService::default();
        catalog.set_allowed_roots(vec![tmp.dir().to_path_buf()]);
        catalog.register_entry(Vst3PluginEntry {
            class_id: "ABCDEF123456".into(),
            name: "MockEQ".into(),
            module_path: tmp.0.clone(),
            sha256: sha.clone(),
            ..Default::default()
        });

        let mut params = Map::new();
        params.insert(
            "vst3ModulePath".into(),
            Value::String(tmp.0.to_string_lossy().into_owned()),
        );
        params.insert("vst3ClassId".into(), Value::String("ABCDEF123456".into()));
        let mut node = DspNode {
            extra: Default::default(),
            id: "vst-1".into(),
            node_type: DspNodeType::Vst3Plugin,
            enabled: true,
            bypassed: false,
            params: params.clone(),
            label: None,
        };
        catalog.materialize_dsp_node(&mut node);
        assert!(!node.bypassed);
        assert!(!node.params.contains_key("vst3BypassReason"));

        // Mutate file bytes -> SHA mismatch blocks loading!
        std::fs::write(&tmp.0, b"tampered-binary").unwrap();
        let mut node_tampered = node.clone();
        catalog.materialize_dsp_node(&mut node_tampered);
        assert!(node_tampered.bypassed);
        assert!(
            node_tampered
                .params
                .get("vst3BypassReason")
                .and_then(Value::as_str)
                .unwrap_or("")
                .contains("SHA-256")
        );

        // Restore bytes, then quarantine -> blocked with quarantine reason!
        std::fs::write(&tmp.0, b"mock-vst3-binary-v1").unwrap();
        catalog.quarantine(sha, "crashed audio callback");
        let mut node_q = DspNode {
            extra: Default::default(),
            id: "vst-1".into(),
            node_type: DspNodeType::Vst3Plugin,
            enabled: true,
            bypassed: false,
            params,
            label: None,
        };
        catalog.materialize_dsp_node(&mut node_q);
        assert!(node_q.bypassed);
        assert!(
            node_q
                .params
                .get("vst3BypassReason")
                .and_then(Value::as_str)
                .unwrap_or("")
                .contains("crashed")
        );
    }

    #[test]
    fn parses_scanner_single_object_json_with_unit_and_flags_bitmask() {
        let json = r#"{
            "classId": "C1234567890",
            "name": "ProEQ",
            "vendor": "Fab",
            "version": "1.0",
            "category": "Fx|EQ",
            "parameters": [
                { "id": 0, "title": "Gain", "unit": "dB", "defaultNormalizedValue": 0.5, "stepCount": 0, "flags": 1 },
                { "id": 1, "title": "HiddenInternal", "unit": "", "defaultNormalizedValue": 0.0, "stepCount": 0, "flags": 16 },
                { "id": 2, "title": "MeterOut", "unit": "dB", "defaultNormalizedValue": 0.0, "stepCount": 0, "flags": 2 }
            ]
        }"#;
        let parsed = parse_vst3_scanner_output(json).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].class_id, "C1234567890");
        // Hidden parameter (flags & 16) is excluded, visible ones retain unit & read-only flags.
        assert_eq!(parsed[0].parameters.len(), 2);
        assert_eq!(parsed[0].parameters[0].units, "dB");
        assert!(parsed[0].parameters[0].is_automatable);
        assert!(!parsed[0].parameters[0].is_read_only);
        assert_eq!(parsed[0].parameters[1].id, 2);
        assert!(parsed[0].parameters[1].is_read_only);
    }

    #[test]
    fn scanner_error_json_is_rejected_and_extra_vst3_fallback_materializes() {
        let err_json = r#"{"error":"The VST3 module does not expose an audio-effect class"}"#;
        let err = parse_vst3_scanner_output(err_json).unwrap_err();
        assert!(err.to_string().contains("does not expose an audio-effect class"));

        let tmp = TempVst3File::new(b"mock-vst3-binary-fallback");
        let sha = sha256_file_hex(&tmp.0).unwrap();
        let entry = Vst3PluginEntry {
            class_id: "CID-FALLBACK".into(),
            name: "FallbackEQ".into(),
            module_path: tmp.0.clone(),
            sha256: sha,
            ..Default::default()
        };
        let catalog = Vst3CatalogService::default();
        catalog.set_allowed_roots(vec![tmp.dir().to_path_buf()]);
        catalog.register_entry(entry.clone());

        let mut params = Map::new();
        params.insert("catalogId".into(), Value::String("CID-FALLBACK".into()));
        let mut extra = Map::new();
        extra.insert("vst3".into(), serde_json::json!(entry));
        let mut node = DspNode {
            extra,
            id: "vst-fallback".into(),
            node_type: DspNodeType::Vst3Plugin,
            enabled: true,
            bypassed: false,
            params,
            label: None,
        };
        catalog.materialize_dsp_node(&mut node);
        assert!(!node.bypassed);
        assert_eq!(
            node.params.get("vst3ClassId").and_then(Value::as_str),
            Some("CID-FALLBACK")
        );
        assert_eq!(
            node.params.get("vst3ModulePath").and_then(Value::as_str),
            Some(tmp.0.to_string_lossy().as_ref())
        );
    }

    #[test]
    fn vst3_enabled_persists_in_catalog_and_gates_scan_and_materialization() {
        let tmp = TempVst3File::new(b"mock-vst3-enabled-test");
        let sha = sha256_file_hex(&tmp.0).unwrap();
        let store_dir = tmp.dir().join("vst3-store");

        let catalog = Vst3CatalogService::default();
        catalog.bind_storage_dir(&store_dir).unwrap();
        assert!(catalog.is_enabled());
        catalog.set_allowed_roots(vec![tmp.dir().to_path_buf()]);
        catalog.register_entry(Vst3PluginEntry {
            class_id: "CID-EN-1".into(),
            name: "EnabledEQ".into(),
            module_path: tmp.0.clone(),
            sha256: sha,
            ..Default::default()
        });

        catalog.set_enabled(false);
        assert!(!catalog.is_enabled());
        assert!(catalog.scan_module(&tmp.0).is_err());
        assert!(catalog.scan_all_discovered().is_empty());

        let mut params = Map::new();
        params.insert(
            "vst3ModulePath".into(),
            Value::String(tmp.0.to_string_lossy().into_owned()),
        );
        params.insert("vst3ClassId".into(), Value::String("CID-EN-1".into()));
        let mut node = DspNode {
            extra: Default::default(),
            id: "vst-en".into(),
            node_type: DspNodeType::Vst3Plugin,
            enabled: true,
            bypassed: false,
            params: params.clone(),
            label: None,
        };
        catalog.materialize_dsp_node(&mut node);
        assert!(node.bypassed);
        assert!(
            node.params
                .get("vst3BypassReason")
                .and_then(Value::as_str)
                .unwrap_or("")
                .contains("VST3 hosting is disabled")
        );

        // Reload from disk -> disabled state persists, then re-enable -> materializes cleanly.
        let reloaded = Vst3CatalogService::default();
        reloaded.bind_storage_dir(&store_dir).unwrap();
        assert!(!reloaded.is_enabled());
        reloaded.set_enabled(true);
        let reloaded2 = Vst3CatalogService::default();
        reloaded2.bind_storage_dir(&store_dir).unwrap();
        assert!(reloaded2.is_enabled());
        let mut node_ok = DspNode {
            extra: Default::default(),
            id: "vst-en-2".into(),
            node_type: DspNodeType::Vst3Plugin,
            enabled: true,
            bypassed: false,
            params,
            label: None,
        };
        reloaded2.materialize_dsp_node(&mut node_ok);
        assert!(!node_ok.bypassed);
    }

    #[test]
    fn parses_vst3_editor_json_rpc_events_and_rejects_malformed_lines() {
        let ready = parse_vst3_editor_event(
            r#"{"event":"editorReady","childHwnd":123456,"width":420,"height":260,"canResize":true}"#,
        )
        .unwrap();
        assert_eq!(
            ready,
            Vst3EditorEvent::EditorReady {
                child_hwnd: 123456,
                width: 420,
                height: 260,
                can_resize: true,
            }
        );

        let resize =
            parse_vst3_editor_event(r#"{"event":"resizeRequested","width":540,"height":360}"#)
                .unwrap();
        assert_eq!(
            resize,
            Vst3EditorEvent::ResizeRequested {
                width: 540,
                height: 360
            }
        );

        let param = parse_vst3_editor_event(
            r#"{"event":"paramChanged","paramId":7,"value":1.5,"editing":true}"#,
        )
        .unwrap();
        assert_eq!(
            param,
            Vst3EditorEvent::ParamChanged(Vst3EditorParamEdit {
                param_id: 7,
                value: 1.0,
                editing: true,
            })
        );

        let state = parse_vst3_editor_event(
            r#"{"event":"stateChanged","stateBase64":"AAAA","format":"componentState"}"#,
        )
        .unwrap();
        assert_eq!(
            state,
            Vst3EditorEvent::StateChanged {
                state_base64: "AAAA".into(),
                format: "componentState".into(),
            }
        );

        assert_eq!(
            parse_vst3_editor_event(r#"{"event":"editorClosed"}"#).unwrap(),
            Vst3EditorEvent::EditorClosed
        );
        assert_eq!(
            parse_vst3_editor_event(r#"{"event":"error","message":"boom"}"#).unwrap(),
            Vst3EditorEvent::Error("boom".into())
        );

        assert!(parse_vst3_editor_event(r#"{"event":"unknown"}"#).is_err());
        assert!(parse_vst3_editor_event(r#"{"notEvent":1}"#).is_err());
    }

    #[test]
    fn scanner_parser_preserves_has_editor_flag() {
        let json = r#"{
            "classId": "A1B2C3D4E5F647899ABCDEF012345678",
            "name": "Vst3EditorFixture",
            "vendor": "TwilightEchoTests",
            "version": "1.0.0",
            "category": "Fx",
            "hasEditor": true,
            "parameters": []
        }"#;
        let parsed = parse_vst3_scanner_output(json).unwrap();
        assert_eq!(parsed.len(), 1);
        assert!(parsed[0].has_editor);
    }
}
