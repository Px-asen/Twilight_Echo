//! Pure-Rust SFTP and SCP source adapter implemented with `russh` + `russh-sftp`,
//! supporting password auth, OpenSSH private keys with optional passphrases, and ranged seeks.

use std::io::SeekFrom;
use std::sync::Arc;
use std::time::Duration;

use russh::keys::{PrivateKeyWithHashAlg, load_secret_key, ssh_key};
use russh::{ChannelId, client};
use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::StatusCode;
use tokio::io::AsyncSeekExt;
use tokio::sync::Mutex;

use crate::adapters::{BoxFuture, NetworkByteStream, NetworkSourceAdapter, NetworkSourceSession};
use crate::error::{NetworkError, NetworkResult, NetworkSourceErrorCode};
use crate::types::{
    NetworkAuth, NetworkEntry, NetworkProtocol, NetworkSourceProfile, build_network_entry_id,
    infer_entry_kind, infer_mime_type_from_name, join_remote_path, normalize_remote_path,
    parent_remote_path,
};

/// Pure-Rust SSH/SFTP adapter serving both `sftp` and `scp` profiles over the SFTP subsystem.
#[derive(Debug, Clone, Copy)]
pub struct SshAdapter {
    protocol: NetworkProtocol,
}

impl SshAdapter {
    /// Creates an SSH adapter tagged with either `NetworkProtocol::Sftp` or `NetworkProtocol::Scp`.
    #[must_use]
    pub const fn new(protocol: NetworkProtocol) -> Self {
        Self { protocol }
    }
}

impl NetworkSourceAdapter for SshAdapter {
    fn protocol(&self) -> NetworkProtocol {
        self.protocol
    }

    fn connect<'a>(
        &'a self,
        profile: &'a NetworkSourceProfile,
        auth: &'a NetworkAuth,
    ) -> BoxFuture<'a, NetworkResult<Box<dyn NetworkSourceSession>>> {
        self.connect_with_trust(profile, auth, known_host_files())
    }
}
impl SshAdapter {
    fn connect_with_trust<'a>(
        &'a self,
        profile: &'a NetworkSourceProfile,
        auth: &'a NetworkAuth,
        known_hosts: Vec<std::path::PathBuf>,
    ) -> BoxFuture<'a, NetworkResult<Box<dyn NetworkSourceSession>>> {
        Box::pin(async move {
            let host = profile.host.trim();
            if host.is_empty() {
                return Err(NetworkError::source(
                    NetworkSourceErrorCode::InvalidProfile,
                    format!("{} profile requires host", self.protocol),
                ));
            }
            let port = profile.port.unwrap_or(22);
            let timeout =
                Duration::from_millis(profile.options.connect_timeout_ms.clamp(1_000, 120_000));

            let config = Arc::new(client::Config {
                inactivity_timeout: Some(Duration::from_millis(
                    profile.options.transfer_timeout_ms.clamp(5_000, 3_600_000),
                )),
                ..client::Config::default()
            });

            let mut handle = tokio::time::timeout(
                timeout,
                client::connect(
                    config,
                    (host, port),
                    SshClientHandler {
                        host: host.to_owned(),
                        port,
                        known_hosts,
                    },
                ),
            )
            .await
            .map_err(|_| {
                NetworkError::source(
                    NetworkSourceErrorCode::Timeout,
                    format!("SSH connect timed out for '{host}:{port}'"),
                )
            })?
            .map_err(map_russh_error)?;

            authenticate_ssh(&mut handle, auth).await?;

            let channel = handle
                .channel_open_session()
                .await
                .map_err(map_russh_error)?;
            channel
                .request_subsystem(true, "sftp")
                .await
                .map_err(map_russh_error)?;
            let sftp = SftpSession::new(channel.into_stream())
                .await
                .map_err(map_sftp_error)?;
            sftp.set_timeout(
                profile
                    .options
                    .transfer_timeout_ms
                    .div_ceil(1000)
                    .clamp(5, 3600),
            );

            let session = SshSession {
                profile_id: profile.id.clone(),
                protocol: self.protocol,
                sftp,
                handle: Mutex::new(Some(handle)),
            };

            let probe_path = normalize_remote_path(&profile.base_path)?;
            session.stat(&probe_path).await?;
            Ok(Box::new(session) as Box<dyn NetworkSourceSession>)
        })
    }
}

struct SshClientHandler {
    host: String,
    port: u16,
    known_hosts: Vec<std::path::PathBuf>,
}

fn known_host_files() -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    if let Some(home) = std::env::home_dir() {
        files.push(home.join(".ssh").join("known_hosts"));
    }
    #[cfg(windows)]
    if let Some(program_data) = std::env::var_os("ProgramData") {
        files.push(std::path::PathBuf::from(program_data).join("ssh/ssh_known_hosts"));
    }
    #[cfg(not(windows))]
    files.push("/etc/ssh/ssh_known_hosts".into());
    files
}

// Public host identity must be verified before sending a password or proving
// possession of a private key. Do not learn or replace keys without user verification.
fn trusted_host_key(
    host: &str,
    port: u16,
    key: &ssh_key::PublicKey,
    files: &[std::path::PathBuf],
) -> bool {
    use ssh_key::known_hosts::{KnownHosts, Marker};
    let mut known = false;
    for file in files {
        let text = match std::fs::read_to_string(file) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return false,
        };
        if KnownHosts::new(&text).flatten().any(|e| {
            e.marker() == Some(&Marker::Revoked) && e.public_key().key_data() == key.key_data()
        }) {
            return false;
        }
        match russh::keys::check_known_hosts_path(host, port, key, file) {
            Ok(v) => known |= v,
            Err(_) => return false,
        }
    }
    known
}

impl client::Handler for SshClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &ssh_key::PublicKey,
    ) -> Result<bool, Self::Error> {
        let host = self.host.clone();
        let port = self.port;
        let key = server_public_key.clone();
        let known_hosts = self.known_hosts.clone();
        Ok(
            tokio::task::spawn_blocking(move || trusted_host_key(&host, port, &key, &known_hosts))
                .await
                .unwrap_or(false),
        )
    }

    async fn data(
        &mut self,
        _channel: ChannelId,
        _data: &[u8],
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        Ok(())
    }
}

async fn authenticate_ssh(
    handle: &mut client::Handle<SshClientHandler>,
    auth: &NetworkAuth,
) -> NetworkResult<()> {
    let result = match auth {
        NetworkAuth::Anonymous => handle
            .authenticate_none("anonymous")
            .await
            .map_err(map_russh_error)?,
        NetworkAuth::Password { username, password } => {
            if username.trim().is_empty() {
                return Err(NetworkError::source(
                    NetworkSourceErrorCode::Auth,
                    "SSH password authentication requires username",
                ));
            }
            handle
                .authenticate_password(username, password)
                .await
                .map_err(map_russh_error)?
        }
        NetworkAuth::PrivateKey {
            username,
            private_key_path,
            passphrase,
        } => {
            if username.trim().is_empty() {
                return Err(NetworkError::source(
                    NetworkSourceErrorCode::Auth,
                    "SSH privateKey authentication requires username",
                ));
            }
            let key = load_secret_key(private_key_path, passphrase.as_deref()).map_err(|err| {
                NetworkError::source(
                    NetworkSourceErrorCode::Auth,
                    format!("failed to load SSH private key '{private_key_path}': {err}"),
                )
            })?;
            let hash_alg = match key.algorithm() {
                ssh_key::Algorithm::Rsa { .. } => handle
                    .best_supported_rsa_hash()
                    .await
                    .map_err(map_russh_error)?
                    .flatten(),
                _ => None,
            };
            handle
                .authenticate_publickey(
                    username,
                    PrivateKeyWithHashAlg::new(Arc::new(key), hash_alg),
                )
                .await
                .map_err(map_russh_error)?
        }
    };

    if result.success() {
        Ok(())
    } else {
        Err(NetworkError::source(
            NetworkSourceErrorCode::Auth,
            "SSH authentication rejected by remote server",
        ))
    }
}

struct SshSession {
    profile_id: String,
    protocol: NetworkProtocol,
    sftp: SftpSession,
    handle: Mutex<Option<client::Handle<SshClientHandler>>>,
}

impl SshSession {
    fn build_entry(
        &self,
        remote_path: String,
        name: String,
        is_dir: bool,
        size_bytes: Option<u64>,
        mtime_secs: Option<u32>,
    ) -> NetworkResult<NetworkEntry> {
        let mime = (!is_dir)
            .then(|| infer_mime_type_from_name(&name).map(ToOwned::to_owned))
            .flatten();
        let kind = infer_entry_kind(is_dir, &name, mime.as_deref());
        let id = build_network_entry_id(self.protocol, &self.profile_id, &remote_path)?;
        let parent_path = parent_remote_path(&remote_path);
        Ok(NetworkEntry {
            id,
            profile_id: self.profile_id.clone(),
            protocol: self.protocol,
            remote_path,
            parent_path,
            name,
            kind,
            size_bytes: if is_dir { None } else { size_bytes },
            mtime_ms: mtime_secs.map(|s| i64::from(s) * 1_000),
            mime_type: mime,
            metadata: None,
            playback_url: None,
        })
    }
}

impl NetworkSourceSession for SshSession {
    fn list<'a>(&'a self, remote_path: &'a str) -> BoxFuture<'a, NetworkResult<Vec<NetworkEntry>>> {
        Box::pin(async move {
            let norm = normalize_remote_path(remote_path)?;
            let dir_entries = self.sftp.read_dir(&norm).await.map_err(map_sftp_error)?;
            let mut entries = Vec::new();
            for entry in dir_entries {
                let name = entry.file_name();
                if name == "." || name == ".." || name.is_empty() {
                    continue;
                }
                let child_path = join_remote_path(&norm, &name)?;
                let mut meta = entry.metadata();
                if entry.file_type().is_symlink()
                    && let Ok(target_meta) = self.sftp.metadata(&child_path).await
                {
                    meta = target_meta;
                }
                let is_dir = meta.file_type().is_dir();
                entries.push(self.build_entry(child_path, name, is_dir, meta.size, meta.mtime)?);
            }
            Ok(entries)
        })
    }

    fn stat<'a>(&'a self, remote_path: &'a str) -> BoxFuture<'a, NetworkResult<NetworkEntry>> {
        Box::pin(async move {
            let norm = normalize_remote_path(remote_path)?;
            let meta = self.sftp.metadata(&norm).await.map_err(map_sftp_error)?;
            let name = norm
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("/")
                .to_owned();
            let is_dir = meta.file_type().is_dir();
            self.build_entry(norm, name, is_dir, meta.size, meta.mtime)
        })
    }

    fn read_stream<'a>(
        &'a self,
        remote_path: &'a str,
        start_byte: u64,
    ) -> BoxFuture<'a, NetworkResult<NetworkByteStream>> {
        Box::pin(async move {
            let norm = normalize_remote_path(remote_path)?;
            let mut file = self.sftp.open(&norm).await.map_err(map_sftp_error)?;
            if start_byte > 0 {
                file.seek(SeekFrom::Start(start_byte))
                    .await
                    .map_err(|err| {
                        NetworkError::source(NetworkSourceErrorCode::Network, err.to_string())
                    })?;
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
            let _ = self.sftp.close().await;
            if let Some(handle) = self.handle.lock().await.take() {
                let _ = handle
                    .disconnect(russh::Disconnect::ByApplication, "", "en")
                    .await;
            }
            Ok(())
        })
    }
}

fn map_russh_error(err: russh::Error) -> NetworkError {
    let msg = err.to_string();
    match err {
        russh::Error::UnknownKey => NetworkError::source(
            NetworkSourceErrorCode::Auth,
            "SSH 服务器身份未获信任或公钥已变更。请向服务器管理员核对指纹，确认后更新 OpenSSH 的 known_hosts，再重试。",
        ),
        russh::Error::IO(io_err) if io_err.kind() == std::io::ErrorKind::TimedOut => {
            NetworkError::source(NetworkSourceErrorCode::Timeout, msg)
        }
        russh::Error::Disconnect | russh::Error::NotAuthenticated => {
            NetworkError::source(NetworkSourceErrorCode::Auth, msg)
        }
        _ => NetworkError::source(NetworkSourceErrorCode::Network, msg),
    }
}

fn map_sftp_error(err: SftpError) -> NetworkError {
    match &err {
        SftpError::Status(status) => match status.status_code {
            StatusCode::NoSuchFile => {
                NetworkError::source(NetworkSourceErrorCode::NotFound, err.to_string())
            }
            StatusCode::PermissionDenied => {
                NetworkError::source(NetworkSourceErrorCode::Denied, err.to_string())
            }
            _ => NetworkError::source(NetworkSourceErrorCode::Network, err.to_string()),
        },
        SftpError::Timeout => {
            NetworkError::source(NetworkSourceErrorCode::Timeout, err.to_string())
        }
        SftpError::IO(msg) => NetworkError::source(NetworkSourceErrorCode::Network, msg.clone()),
        _ => NetworkError::source(NetworkSourceErrorCode::Network, err.to_string()),
    }
}

#[cfg(test)]
#[path = "nas_ssh_test.rs"]
mod nas_ssh_test;
