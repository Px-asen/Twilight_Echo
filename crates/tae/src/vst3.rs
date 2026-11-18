//! External ASIO & VST3 helper process runners (`twilight-asio-helper.exe`,
//! `twilight-vst3-scanner.exe`, `twilight-vst3-host.exe`) and `Vst3CatalogService`.

use crate::error::{TaeError, TaeResult};
use crate::types::DspNode;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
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

/// Parameter descriptor parsed from `twilight-vst3-scanner.exe` / `twilight-vst3-host.exe`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Vst3ParameterDescriptor {
    #[serde(default)]
    pub id: u32,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub short_title: String,
    #[serde(default)]
    pub units: String,
    #[serde(default)]
    pub default_normalized_value: f64,
    #[serde(default)]
    pub step_count: u32,
    #[serde(default)]
    pub is_bypass: bool,
    #[serde(default)]
    pub is_automatable: bool,
    #[serde(default)]
    pub is_read_only: bool,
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

/// Discovers, fingerprints, quarantines, and resolves VST3 DSP modules.
pub struct Vst3CatalogService {
    search_dirs: RwLock<Vec<PathBuf>>,
    scan_roots: RwLock<Vec<PathBuf>>,
    entries: RwLock<BTreeMap<(PathBuf, String), Vst3PluginEntry>>,
    quarantined_modules: RwLock<BTreeMap<String, String>>,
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
            search_dirs: RwLock::new(helper_search_dirs),
            scan_roots: RwLock::new(scan_roots),
            entries: RwLock::new(BTreeMap::new()),
            quarantined_modules: RwLock::new(BTreeMap::new()),
            allowed_roots: RwLock::new(Vec::new()),
            timeout: Duration::from_secs(10),
        }
    }

    /// Configures allowed root directories for strict path security checks.
    /// When empty, any valid existing `.vst3` file/bundle passes root restriction.
    pub fn set_allowed_roots(&self, roots: Vec<PathBuf>) {
        *self.allowed_roots.write() = roots;
    }

    /// Adds a VST3 plugin scan directory.
    pub fn add_scan_root(&self, root: PathBuf) {
        let mut roots = self.scan_roots.write();
        if !roots.contains(&root) {
            roots.push(root);
        }
    }

    /// Registers helper executable search directories.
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

        let val: Value = serde_json::from_str(stdout.trim())?;
        let raw_plugins = val
            .get("plugins")
            .or_else(|| val.get("classes"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        let mut scanned = Vec::new();
        for p in raw_plugins {
            let mut entry: Vst3PluginEntry = serde_json::from_value(p)?;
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
        Ok(scanned)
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
        let (stdout, _) = run_helper_command(
            &host,
            &["--inspect", "--module", mod_str, "--class-id", class_id],
            self.timeout,
        )?;
        Ok(serde_json::from_str(stdout.trim())?)
    }

    /// Validates module path security, fingerprint consistency, and quarantine status before loading.
    pub fn resolve_available_module(
        &self,
        module_path: &Path,
        class_id: &str,
    ) -> TaeResult<Vst3PluginEntry> {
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
        let mod_path_str = node
            .params
            .get("vst3ModulePath")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let class_id = node
            .params
            .get("vst3ClassId")
            .and_then(Value::as_str)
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
}
