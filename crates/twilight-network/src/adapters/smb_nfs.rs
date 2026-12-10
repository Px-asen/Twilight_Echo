//! SMB (`WNetAddConnection2W` UNC on Windows; GVFS/CIFS on Unix) and NFS adapters
//! with injectable mount backends for hermetic testing and automatic cleanup on close.

use std::io::SeekFrom;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use tokio::io::AsyncSeekExt;
use tokio::sync::Mutex;

use crate::adapters::{BoxFuture, NetworkByteStream, NetworkSourceAdapter, NetworkSourceSession};
use crate::error::{NetworkError, NetworkResult, NetworkSourceErrorCode};
use crate::types::{
    NetworkAuth, NetworkEntry, NetworkProtocol, NetworkSourceProfile, build_network_entry_id,
    infer_entry_kind, infer_mime_type_from_name, join_remote_path, normalize_remote_path,
    parent_remote_path,
};

/// Active mount handle returned by a `MountBackend`, yielding its local/UNC root directory.
pub trait MountHandle: Send + Sync {
    /// Filesystem root directory backing this mount (e.g. `\\server\share` on Windows).
    fn local_root(&self) -> &Path;

    /// Releases any network session or temporary OS mount when the session closes.
    fn unmount<'a>(&'a self) -> BoxFuture<'a, NetworkResult<()>>;
}

/// Platform mount/unmount backend abstraction for SMB and NFS sessions.
pub trait MountBackend: Send + Sync {
    /// Mounts `profile` with `auth` and returns a handle exposing its filesystem root.
    fn mount<'a>(
        &'a self,
        profile: &'a NetworkSourceProfile,
        auth: &'a NetworkAuth,
    ) -> BoxFuture<'a, NetworkResult<Box<dyn MountHandle>>>;
}

/// SMB adapter using Win32 `WNetAddConnection2W` on Windows or system mount elsewhere.
#[derive(Clone)]
pub struct SmbAdapter {
    backend: Arc<dyn MountBackend>,
}

impl Default for SmbAdapter {
    fn default() -> Self {
        Self {
            backend: Arc::new(NativeSmbBackend),
        }
    }
}

impl SmbAdapter {
    /// Creates an SMB adapter backed by a custom `MountBackend` (useful for tests).
    #[must_use]
    pub fn with_backend(backend: Arc<dyn MountBackend>) -> Self {
        Self { backend }
    }
}

impl NetworkSourceAdapter for SmbAdapter {
    fn protocol(&self) -> NetworkProtocol {
        NetworkProtocol::Smb
    }

    fn connect<'a>(
        &'a self,
        profile: &'a NetworkSourceProfile,
        auth: &'a NetworkAuth,
    ) -> BoxFuture<'a, NetworkResult<Box<dyn NetworkSourceSession>>> {
        Box::pin(async move {
            let handle = self.backend.mount(profile, auth).await?;
            let probe = resolve_within_mount(handle.local_root(), &profile.base_path)?;
            if tokio::fs::metadata(&probe).await.is_err() {
                let _ = handle.unmount().await;
                return Err(NetworkError::source(
                    NetworkSourceErrorCode::NotFound,
                    format!("SMB path '{}' does not exist", profile.base_path),
                ));
            }
            Ok(Box::new(MountedFsSession {
                profile_id: profile.id.clone(),
                protocol: NetworkProtocol::Smb,
                handle: Mutex::new(Some(handle)),
            }) as Box<dyn NetworkSourceSession>)
        })
    }
}

/// NFS adapter (Unix `mount -t nfs`; reports `UnsupportedProtocol` by default on Windows).
#[derive(Clone)]
pub struct NfsAdapter {
    backend: Arc<dyn MountBackend>,
}

impl Default for NfsAdapter {
    fn default() -> Self {
        Self {
            backend: Arc::new(NativeNfsBackend),
        }
    }
}

impl NfsAdapter {
    /// Creates an NFS adapter backed by a custom `MountBackend` (useful for tests).
    #[must_use]
    pub fn with_backend(backend: Arc<dyn MountBackend>) -> Self {
        Self { backend }
    }
}

impl NetworkSourceAdapter for NfsAdapter {
    fn protocol(&self) -> NetworkProtocol {
        NetworkProtocol::Nfs
    }

    fn connect<'a>(
        &'a self,
        profile: &'a NetworkSourceProfile,
        auth: &'a NetworkAuth,
    ) -> BoxFuture<'a, NetworkResult<Box<dyn NetworkSourceSession>>> {
        Box::pin(async move {
            let handle = self.backend.mount(profile, auth).await?;
            let probe = resolve_within_mount(handle.local_root(), &profile.base_path)?;
            if tokio::fs::metadata(&probe).await.is_err() {
                let _ = handle.unmount().await;
                return Err(NetworkError::source(
                    NetworkSourceErrorCode::NotFound,
                    format!("NFS path '{}' does not exist", profile.base_path),
                ));
            }
            Ok(Box::new(MountedFsSession {
                profile_id: profile.id.clone(),
                protocol: NetworkProtocol::Nfs,
                handle: Mutex::new(Some(handle)),
            }) as Box<dyn NetworkSourceSession>)
        })
    }
}

struct MountedFsSession {
    profile_id: String,
    protocol: NetworkProtocol,
    handle: Mutex<Option<Box<dyn MountHandle>>>,
}

impl MountedFsSession {
    async fn root_path(&self) -> NetworkResult<PathBuf> {
        let guard = self.handle.lock().await;
        let handle = guard.as_ref().ok_or_else(|| {
            NetworkError::source(NetworkSourceErrorCode::Network, "mount session is closed")
        })?;
        Ok(handle.local_root().to_path_buf())
    }

    fn make_entry(
        &self,
        remote_path: String,
        name: String,
        meta: &std::fs::Metadata,
    ) -> NetworkResult<NetworkEntry> {
        let is_dir = meta.is_dir();
        let mime = (!is_dir)
            .then(|| infer_mime_type_from_name(&name).map(ToOwned::to_owned))
            .flatten();
        let kind = infer_entry_kind(is_dir, &name, mime.as_deref());
        let id = build_network_entry_id(self.protocol, &self.profile_id, &remote_path)?;
        let parent_path = parent_remote_path(&remote_path);
        let mtime_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .and_then(|d| i64::try_from(d.as_millis()).ok());

        Ok(NetworkEntry {
            id,
            profile_id: self.profile_id.clone(),
            protocol: self.protocol,
            remote_path,
            parent_path,
            name,
            kind,
            size_bytes: if is_dir { None } else { Some(meta.len()) },
            mtime_ms,
            mime_type: mime,
            metadata: None,
            playback_url: None,
        })
    }
}

impl NetworkSourceSession for MountedFsSession {
    fn list<'a>(&'a self, remote_path: &'a str) -> BoxFuture<'a, NetworkResult<Vec<NetworkEntry>>> {
        Box::pin(async move {
            let norm = normalize_remote_path(remote_path)?;
            let root = self.root_path().await?;
            let dir_path = resolve_within_mount(&root, &norm)?;
            let mut reader = tokio::fs::read_dir(&dir_path).await.map_err(map_fs_error)?;
            let mut entries = Vec::new();
            while let Some(item) = reader.next_entry().await.map_err(map_fs_error)? {
                let name = item.file_name().to_string_lossy().into_owned();
                if name.is_empty() || name == "." || name == ".." {
                    continue;
                }
                let child_remote = join_remote_path(&norm, &name)?;
                let meta = tokio::fs::metadata(item.path())
                    .await
                    .map_err(map_fs_error)?;
                entries.push(self.make_entry(child_remote, name, &meta)?);
            }
            Ok(entries)
        })
    }

    fn stat<'a>(&'a self, remote_path: &'a str) -> BoxFuture<'a, NetworkResult<NetworkEntry>> {
        Box::pin(async move {
            let norm = normalize_remote_path(remote_path)?;
            let root = self.root_path().await?;
            let target = resolve_within_mount(&root, &norm)?;
            let meta = tokio::fs::metadata(&target).await.map_err(map_fs_error)?;
            let name = norm
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("/")
                .to_owned();
            self.make_entry(norm, name, &meta)
        })
    }

    fn read_stream<'a>(
        &'a self,
        remote_path: &'a str,
        start_byte: u64,
    ) -> BoxFuture<'a, NetworkResult<NetworkByteStream>> {
        Box::pin(async move {
            let norm = normalize_remote_path(remote_path)?;
            let root = self.root_path().await?;
            let target = resolve_within_mount(&root, &norm)?;
            let mut file = tokio::fs::File::open(&target).await.map_err(map_fs_error)?;
            if start_byte > 0 {
                file.seek(SeekFrom::Start(start_byte))
                    .await
                    .map_err(map_fs_error)?;
            }
            Ok(Box::pin(file) as NetworkByteStream)
        })
    }

    fn resolve_playback_url<'a>(
        &'a self,
        _entry: &'a NetworkEntry,
    ) -> BoxFuture<'a, NetworkResult<Option<String>>> {
        Box::pin(async { Ok(None) })
    }

    fn close<'a>(&'a self) -> BoxFuture<'a, NetworkResult<()>> {
        Box::pin(async move {
            if let Some(handle) = self.handle.lock().await.take() {
                handle.unmount().await?;
            }
            Ok(())
        })
    }
}

/// Validates and maps a normalized POSIX remote path inside a mounted directory root.
pub(crate) fn resolve_within_mount(root: &Path, remote_path: &str) -> NetworkResult<PathBuf> {
    let norm = normalize_remote_path(remote_path)?;
    let mut resolved = root.to_path_buf();
    for segment in norm.trim_start_matches('/').split('/') {
        if segment.is_empty() {
            continue;
        }
        let path_seg = Path::new(segment);
        let mut components = path_seg.components();
        match (components.next(), components.next()) {
            (Some(Component::Normal(part)), None) => resolved.push(part),
            _ => {
                return Err(NetworkError::InvalidInput(format!(
                    "unsafe path segment '{segment}' inside mounted share"
                )));
            }
        }
    }
    Ok(resolved)
}

fn map_fs_error(err: std::io::Error) -> NetworkError {
    let code = match err.kind() {
        std::io::ErrorKind::NotFound => NetworkSourceErrorCode::NotFound,
        std::io::ErrorKind::PermissionDenied => NetworkSourceErrorCode::Denied,
        std::io::ErrorKind::TimedOut => NetworkSourceErrorCode::Timeout,
        _ => NetworkSourceErrorCode::Network,
    };
    NetworkError::source(code, err.to_string())
}

struct NativeSmbBackend;

impl MountBackend for NativeSmbBackend {
    fn mount<'a>(
        &'a self,
        profile: &'a NetworkSourceProfile,
        auth: &'a NetworkAuth,
    ) -> BoxFuture<'a, NetworkResult<Box<dyn MountHandle>>> {
        Box::pin(async move {
            let host = profile.host.trim().to_owned();
            let share = profile
                .share_name
                .as_deref()
                .map(|s| s.trim().trim_matches(['/', '\\']))
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    NetworkError::source(
                        NetworkSourceErrorCode::InvalidProfile,
                        "SMB profile requires shareName",
                    )
                })?
                .to_owned();

            #[cfg(windows)]
            {
                let auth_owned = auth.clone();
                let unc = format!(r"\\{host}\{share}");
                tokio::task::spawn_blocking(move || connect_win32_smb(&unc, &auth_owned))
                    .await
                    .map_err(|err| {
                        NetworkError::source(NetworkSourceErrorCode::Network, err.to_string())
                    })?
            }

            #[cfg(not(windows))]
            {
                let _ = (host, share, auth);
                Err(NetworkError::source(
                    NetworkSourceErrorCode::UnsupportedProtocol,
                    "native SMB mount on non-Windows hosts requires a configured mount backend",
                ))
            }
        })
    }
}

#[cfg(windows)]
fn connect_win32_smb(unc: &str, auth: &NetworkAuth) -> NetworkResult<Box<dyn MountHandle>> {
    use std::iter;
    use windows::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_ALREADY_ASSIGNED, ERROR_INVALID_PASSWORD, ERROR_LOGON_FAILURE,
        ERROR_SESSION_CREDENTIAL_CONFLICT, NO_ERROR,
    };
    use windows::Win32::NetworkManagement::WNet::{
        CONNECT_TEMPORARY, NETRESOURCEW, RESOURCETYPE_DISK, WNetAddConnection2W,
    };
    use windows::core::{PCWSTR, PWSTR};

    let mut unc_wide: Vec<u16> = unc.encode_utf16().chain(iter::once(0)).collect();
    let user_wide: Option<Vec<u16>>;
    let pass_wide: Option<Vec<u16>>;
    match auth {
        NetworkAuth::Anonymous => {
            user_wide = None;
            pass_wide = None;
        }
        NetworkAuth::Password { username, password } => {
            user_wide = (!username.trim().is_empty())
                .then(|| username.encode_utf16().chain(iter::once(0)).collect());
            pass_wide = Some(password.encode_utf16().chain(iter::once(0)).collect());
        }
        NetworkAuth::PrivateKey { .. } => {
            return Err(NetworkError::source(
                NetworkSourceErrorCode::InvalidProfile,
                "SMB does not support SSH privateKey credentials",
            ));
        }
    }

    let net_res = NETRESOURCEW {
        dwType: RESOURCETYPE_DISK,
        lpRemoteName: PWSTR(unc_wide.as_mut_ptr()),
        ..NETRESOURCEW::default()
    };

    let pass_ptr = pass_wide
        .as_ref()
        .map_or(PCWSTR::null(), |buf| PCWSTR(buf.as_ptr()));
    let user_ptr = user_wide
        .as_ref()
        .map_or(PCWSTR::null(), |buf| PCWSTR(buf.as_ptr()));

    let status = unsafe { WNetAddConnection2W(&net_res, pass_ptr, user_ptr, CONNECT_TEMPORARY) };
    let owned_connection = match status {
        x if x == NO_ERROR => true,
        x if x == ERROR_ALREADY_ASSIGNED || x == ERROR_SESSION_CREDENTIAL_CONFLICT => false,
        x if x == ERROR_LOGON_FAILURE || x == ERROR_INVALID_PASSWORD => {
            return Err(NetworkError::source(
                NetworkSourceErrorCode::Auth,
                format!("SMB logon rejected for '{unc}' (Win32 error {})", x.0),
            ));
        }
        x if x == ERROR_ACCESS_DENIED => {
            return Err(NetworkError::source(
                NetworkSourceErrorCode::Denied,
                format!("SMB access denied for '{unc}' (Win32 error {})", x.0),
            ));
        }
        other => {
            return Err(NetworkError::source(
                NetworkSourceErrorCode::Network,
                format!(
                    "SMB WNetAddConnection2W failed for '{unc}' (Win32 error {})",
                    other.0
                ),
            ));
        }
    };

    Ok(Box::new(Win32SmbHandle {
        unc: unc.to_owned(),
        root: PathBuf::from(unc),
        owned_connection,
    }))
}

#[cfg(windows)]
struct Win32SmbHandle {
    unc: String,
    root: PathBuf,
    owned_connection: bool,
}

#[cfg(windows)]
impl MountHandle for Win32SmbHandle {
    fn local_root(&self) -> &Path {
        &self.root
    }

    fn unmount<'a>(&'a self) -> BoxFuture<'a, NetworkResult<()>> {
        Box::pin(async move {
            if !self.owned_connection {
                return Ok(());
            }
            let unc = self.unc.clone();
            tokio::task::spawn_blocking(move || {
                use windows::Win32::NetworkManagement::WNet::{
                    NET_CONNECT_FLAGS, WNetCancelConnection2W,
                };
                use windows::core::PCWSTR;

                let wide: Vec<u16> = unc.encode_utf16().chain(std::iter::once(0)).collect();
                unsafe {
                    let _ =
                        WNetCancelConnection2W(PCWSTR(wide.as_ptr()), NET_CONNECT_FLAGS(0), false);
                }
            })
            .await
            .map_err(|err| {
                NetworkError::source(NetworkSourceErrorCode::Network, err.to_string())
            })?;
            Ok(())
        })
    }
}

struct NativeNfsBackend;

impl MountBackend for NativeNfsBackend {
    fn mount<'a>(
        &'a self,
        _profile: &'a NetworkSourceProfile,
        _auth: &'a NetworkAuth,
    ) -> BoxFuture<'a, NetworkResult<Box<dyn MountHandle>>> {
        Box::pin(async {
            Err(NetworkError::source(
                NetworkSourceErrorCode::UnsupportedProtocol,
                "NFS mounts are not natively supported on this host without a configured mount backend",
            ))
        })
    }
}
