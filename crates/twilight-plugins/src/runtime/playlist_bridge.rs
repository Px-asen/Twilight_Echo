//! Reviewed Playlist Bridge 2.0.0/2.0.1 adapter, restricted to identical pinned modules.
//! The original bundled program owns scanning, parsing, settings and import lifecycle. This host
//! exposes bounded directory entries, discovered playlist bytes, and existence metadata only.
use crate::{PluginError, Result, TwilightPluginManifest, TwilightPluginPermission as Permission};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use serde_json::{Value, json};
use rquickjs::{Ctx, Exception, Function, TypedArray, promise::Promised};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::Read,
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex},
};

#[cfg(all(test, target_os = "windows"))]
#[path = "playlist_bridge_tests.rs"]
mod runtime_tests;

pub const ID: &str = "com.github.iris-sci.playlist-bridge";
const VERSIONS: &[&str] = &["2.0.0", "2.0.1"];
const MAX_FILE_BYTES: usize = 8 * 1024 * 1024;
const MAX_DIRECTORY_ENTRIES: usize = 100_000;

pub(super) fn entry(manifest: &TwilightPluginManifest, root: &Path) -> Result<Option<(PathBuf, String)>> {
    if manifest.id != ID || !VERSIONS.contains(&manifest.version.as_str()) || manifest.main.as_deref() != Some("index.mjs")
        || ![Permission::FilesystemRead, Permission::Settings, Permission::LibraryWrite, Permission::UiInject]
            .iter().all(|permission| manifest.permissions.contains(permission))
    {
        return Ok(None);
    }
    let root = root.canonicalize()?;
    let pins: BTreeMap<String, String> = serde_json::from_str(include_str!("playlist_bridge_pins.json"))?;
    for (name, expected) in pins {
        let path = root.join(name).canonicalize()?;
        if !path.starts_with(&root) {
            return Err(PluginError::Security("playlist bridge module is outside its package".into()));
        }
        let bytes = fs::read(path)?;
        if format!("{:x}", Sha256::digest(bytes)) != expected {
            return Ok(None);
        }
    }
    Ok(Some((root.join("index.mjs"), include_str!("playlist_bridge_program.mjs").to_owned())))
}

#[derive(Default)]
struct Grants {
    generation: u64,
    roots: Vec<PathBuf>,
    directories: HashSet<PathBuf>,
    files: HashSet<PathBuf>,
}

#[derive(Clone)]
pub(super) struct Filesystem {
    cwd: PathBuf,
    grants: Arc<Mutex<Grants>>,
}

impl Filesystem {
    pub fn new(cwd: PathBuf) -> Self {
        Self { cwd, grants: Arc::default() }
    }

    pub fn from_settings(settings: &crate::package::PluginSettingsRepository) -> Result<Self> {
        let filesystem = Self::new(std::env::current_dir()?);
        filesystem.authorize_config(&settings.get(ID, "config")?.unwrap_or(Value::Null))?;
        Ok(filesystem)
    }

    pub fn install(&self, ctx: &Ctx<'_>) -> Result<()> {
        install_codecs(ctx)?;
        let error = |error: rquickjs::Error| PluginError::Runtime(error.to_string());
        let filesystem = self.clone();
        ctx.globals().set("__playlist_bridge_expand", Function::new(ctx.clone(), move |path: String| filesystem.expand(&path)).map_err(error)?).map_err(error)?;
        let filesystem = self.clone();
        ctx.globals().set("__playlist_bridge_call", Function::new(ctx.clone(), move |op: String, path: String| {
            let filesystem = filesystem.clone();
            Promised::from(async move { filesystem.call_async(op, path).await })
        }).map_err(error)?).map_err(error)?;
        Ok(())
    }

    pub async fn call_async(&self, op: String, path: String) -> String {
        let filesystem = self.clone();
        match tokio::task::spawn_blocking(move || filesystem.call(&op, &path)).await {
            Ok(Ok(value)) => json!({"ok":true,"value":value}),
            Ok(Err(error)) => json!({"ok":false,"error":error.to_string()}),
            Err(error) => json!({"ok":false,"error":error.to_string()}),
        }.to_string()
    }

    /// Called by the parent from persisted config and explicit settings-panel submissions.
    /// The pinned plugin cannot authorize arbitrary file contents through an fs operation.
    pub fn authorize_config(&self, config: &Value) -> Result<()> {
        let entries = match config.get("playlistDirs") {
            Some(Value::Array(values)) => values.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
            Some(Value::String(value)) => value.split([';', '\n', '\r', '|']).map(str::to_owned).collect(),
            _ => Vec::new(),
        };
        let roots = entries.into_iter().map(|entry| self.expand(entry.trim_matches('"')))
            .filter(|entry| !entry.is_empty()).map(|entry| self.absolute(&entry)).collect::<Result<Vec<_>>>()?;
        let mut grants = self.grants.lock().unwrap();
        *grants = Grants { generation: grants.generation.wrapping_add(1), roots, ..Default::default() };
        Ok(())
    }

    pub fn authorize_command(&self, args: &[Value]) -> Result<()> {
        let Some(payload) = args.first().filter(|value| value.is_object()) else {
            return self.authorize_config(&json!({}));
        };
        if payload["source"] == "settingsPanel" {
            return Ok(());
        }
        if payload["action"] == "importNow" {
            return match payload.get("values").filter(|value| value.is_object()) {
                Some(values) => self.authorize_config(values),
                None => Ok(()),
            };
        }
        self.authorize_config(payload)
    }

    /// Expands only names embedded in the user-supplied path, retaining unknown variables.
    pub fn expand(&self, input: &str) -> String {
        let input = input.trim();
        if input == "." { return self.cwd.to_string_lossy().into_owned(); }
        let mut value = String::new();
        let mut remainder = input;
        while let Some(start) = remainder.find('%') {
            value.push_str(&remainder[..start]);
            let tail = &remainder[start + 1..];
            let Some(end) = tail.find('%') else { value.push_str(&remainder[start..]); remainder = ""; break; };
            let name = &tail[..end];
            let variable = (!name.is_empty() && !name.contains(['\\', '/', ';'])).then(|| {
                std::env::var_os(name).or_else(|| std::env::var_os(name.to_ascii_uppercase()))
            }).flatten().filter(|value| !value.is_empty());
            if let Some(variable) = variable { value.push_str(&variable.to_string_lossy()); }
            else { value.push_str(&remainder[start..start + end + 2]); }
            remainder = &tail[end + 1..];
        }
        value.push_str(remainder);
        if (value == "~" || value.starts_with("~/") || value.starts_with("~\\"))
            && let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))
        {
            return if value == "~" { PathBuf::from(home) } else { PathBuf::from(home).join(&value[2..]) }
                .to_string_lossy().into_owned();
        }
        value
    }

    fn absolute(&self, input: &str) -> Result<PathBuf> {
        if input.contains('\0') || input.is_empty() {
            return Err(PluginError::InvalidInput("invalid playlist path".into()));
        }
        let path = Path::new(input);
        let path = if path.is_absolute() { path.to_path_buf() } else { self.cwd.join(path) };
        let mut normalized = PathBuf::new();
        for part in path.components() {
            match part {
                Component::CurDir => {}
                Component::ParentDir => { normalized.pop(); }
                other => normalized.push(other.as_os_str()),
            }
        }
        Ok(normalized)
    }

    pub fn call(&self, op: &str, input: &str) -> Result<Value> {
        let path = self.absolute(input)?;
        match op {
            "stat" => {
                // Audio members can legitimately lie outside the playlist directory. Their
                // existence is metadata only; this never authorizes reading their bytes.
                let metadata = fs::metadata(path)?;
                Ok(json!({"file":metadata.is_file(),"directory":metadata.is_dir(),"size":metadata.len()}))
            }
            "readdir" => self.read_directory(path),
            "read" => self.read_file(path),
            _ => Err(PluginError::Security("unsupported playlist filesystem operation".into())),
        }
    }

    fn read_directory(&self, path: PathBuf) -> Result<Value> {
        let (roots, generation) = { let grants = self.grants.lock().unwrap(); (grants.roots.clone(), grants.generation) };
        let canonical = path.canonicalize()?;
        let allowed = roots.iter().filter_map(|root| root.canonicalize().ok()).any(|root| canonical.starts_with(root));
        if !allowed {
            return Err(PluginError::Security("playlist directory was not configured by the user".into()));
        }
        let mut entries = Vec::new();
        let mut discovered = Vec::new();
        for entry in fs::read_dir(&path)?.take(MAX_DIRECTORY_ENTRIES) {
            let entry = entry?;
            let kind = entry.file_type()?;
            entries.push(json!({"name":entry.file_name().to_string_lossy(),"file":kind.is_file(),"directory":kind.is_dir(),"symlink":kind.is_symlink()}));
            if kind.is_file() || kind.is_symlink() { discovered.push(entry.path()); }
        }
        let mut grants = self.grants.lock().unwrap();
        // A new settings submission revokes the earlier scan's capabilities while I/O runs.
        if grants.generation != generation {
            return Err(PluginError::Security("playlist directory configuration changed during scan".into()));
        }
        grants.directories.insert(path);
        grants.files.extend(discovered);
        Ok(entries.into())
    }

    fn read_file(&self, path: PathBuf) -> Result<Value> {
        let (allowed, generation) = {
            let grants = self.grants.lock().unwrap();
            (grants.files.contains(&path)
                || path.file_name().is_some_and(|name| name == "index.txt")
                    && path.parent().is_some_and(|parent| grants.directories.contains(parent)), grants.generation)
        };
        if !allowed {
            return Err(PluginError::Security("file was not discovered in a configured playlist directory".into()));
        }
        // File symlinks are intentionally followed, as in the original scanner; directory
        // symlinks are omitted by its Dirent rules and canonical root check above.
        let file = File::open(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES as u64 {
            return Err(PluginError::InvalidInput("playlist file exceeds 8 MiB or is not a regular file".into()));
        }
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        file.take(MAX_FILE_BYTES as u64 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > MAX_FILE_BYTES {
            return Err(PluginError::InvalidInput("playlist file exceeds 8 MiB".into()));
        }
        if self.grants.lock().unwrap().generation != generation {
            return Err(PluginError::Security("playlist directory configuration changed during read".into()));
        }
        Ok(BASE64.encode(bytes).into())
    }
}

/// Installed inside either runtime mode; pure text conversion needs no reverse filesystem RPC.
pub(super) fn install_codecs(ctx: &Ctx<'_>) -> Result<()> {
    let error = |error: rquickjs::Error| PluginError::Runtime(error.to_string());
    ctx.globals().set("__playlist_bridge_decode", Function::new(ctx.clone(),
        |ctx: Ctx<'_>, input: TypedArray<'_, u8>, label: String, ignore_bom: bool| -> rquickjs::Result<String> {
            let encoding = encoding_rs::Encoding::for_label(label.as_bytes())
                .ok_or_else(|| Exception::throw_type(&ctx, "unsupported playlist encoding"))?;
            let bytes = unsafe { input.as_bytes() }
                .ok_or_else(|| Exception::throw_type(&ctx, "invalid playlist bytes"))?;
            let text = if ignore_bom { encoding.decode_without_bom_handling(bytes).0 }
                else { encoding.decode_with_bom_removal(bytes).0 };
            Ok(text.into_owned())
        }).map_err(error)?).map_err(error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_scan_reads_playlists_and_index_but_not_member_contents() {
        let root = tempfile::tempdir().unwrap();
        let lists = root.path().join("lists");
        fs::create_dir(&lists).unwrap();
        fs::write(lists.join("one.m3u8"), "../member.flac").unwrap();
        fs::write(lists.join("index.txt"), "id:name").unwrap();
        fs::write(root.path().join("member.flac"), "audio").unwrap();
        let host = Filesystem::new(root.path().into());
        host.authorize_config(&json!({"playlistDirs":[lists]})).unwrap();
        assert!(host.call("read", lists.join("one.m3u8").to_str().unwrap()).is_err());
        assert_eq!(host.call("readdir", lists.to_str().unwrap()).unwrap().as_array().unwrap().len(), 2);
        assert!(host.call("read", lists.join("one.m3u8").to_str().unwrap()).is_ok());
        assert!(host.call("read", lists.join("index.txt").to_str().unwrap()).is_ok());
        let member = root.path().join("member.flac");
        assert_eq!(host.call("stat", member.to_str().unwrap()).unwrap()["file"], true);
        assert!(host.call("read", member.to_str().unwrap()).is_err());
        assert!(host.call("readdir", root.path().to_str().unwrap()).is_err());
        host.authorize_command(&[]).unwrap();
        assert!(host.call("read", lists.join("one.m3u8").to_str().unwrap()).is_err());
    }

    #[test]
    fn original_size_guard_and_unknown_environment_literal_are_retained() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("huge.m3u");
        File::create(&file).unwrap().set_len(MAX_FILE_BYTES as u64 + 1).unwrap();
        let host = Filesystem::new(root.path().into());
        host.authorize_config(&json!({"playlistDirs":[root.path()]})).unwrap();
        host.call("readdir", root.path().to_str().unwrap()).unwrap();
        assert!(host.call("read", file.to_str().unwrap()).is_err());
        assert_eq!(host.expand("%TWILIGHT_UNSET_PLAYLIST_ROOT%/x"), "%TWILIGHT_UNSET_PLAYLIST_ROOT%/x");
        assert!(host.call("write", file.to_str().unwrap()).is_err());
    }
}
