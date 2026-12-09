//! Asynchronous FTP and explicit-TLS FTPS adapter powered by `suppaftp`.

use std::io;
use std::pin::Pin;
use std::str::FromStr;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::{Duration, UNIX_EPOCH};

use rustls::DigitallySignedStruct;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls_platform_verifier::BuilderVerifierExt;
use suppaftp::FtpError;
use suppaftp::list::File as FtpListFile;
use suppaftp::tokio::{
    AsyncFtpStream, AsyncNoTlsStream, AsyncRustlsConnector, AsyncRustlsFtpStream,
    AsyncRustlsStream, TokioTlsStream, TransferStream,
};
use suppaftp::types::FileType;
use tokio::io::{AsyncRead, ReadBuf};
use tokio::sync::Mutex;

use crate::adapters::{BoxFuture, NetworkByteStream, NetworkSourceAdapter, NetworkSourceSession};
use crate::error::{NetworkError, NetworkResult, NetworkSourceErrorCode};
use crate::types::{
    NetworkAuth, NetworkEntry, NetworkProtocol, NetworkSourceProfile, build_network_entry_id,
    infer_entry_kind, infer_mime_type_from_name, join_remote_path, normalize_remote_path,
    parent_remote_path,
};

/// FTP / FTPS adapter (`use_tls = false` for `ftp`, `true` for explicit TLS `ftps`).
#[derive(Debug, Clone, Copy)]
pub struct FtpAdapter {
    use_tls: bool,
}

impl FtpAdapter {
    /// Creates an FTP (`use_tls = false`) or FTPS (`use_tls = true`) adapter.
    #[must_use]
    pub const fn new(use_tls: bool) -> Self {
        Self { use_tls }
    }
}

impl NetworkSourceAdapter for FtpAdapter {
    fn protocol(&self) -> NetworkProtocol {
        if self.use_tls {
            NetworkProtocol::Ftps
        } else {
            NetworkProtocol::Ftp
        }
    }

    fn connect<'a>(
        &'a self,
        profile: &'a NetworkSourceProfile,
        auth: &'a NetworkAuth,
    ) -> BoxFuture<'a, NetworkResult<Box<dyn NetworkSourceSession>>> {
        Box::pin(async move {
            let conn = open_ftp_connection(profile, auth, self.use_tls).await?;
            let session = FtpSession {
                profile: profile.clone(),
                auth: auth.clone(),
                use_tls: self.use_tls,
                control: Mutex::new(Some(conn)),
            };
            Ok(Box::new(session) as Box<dyn NetworkSourceSession>)
        })
    }
}

enum FtpClientConn {
    Plain(AsyncFtpStream),
    Tls(AsyncRustlsFtpStream),
}

impl FtpClientConn {
    async fn list(&mut self, path: Option<&str>) -> Result<Vec<String>, FtpError> {
        match self {
            Self::Plain(s) => s.list(path).await,
            Self::Tls(s) => s.list(path).await,
        }
    }

    async fn size(&mut self, path: &str) -> Result<usize, FtpError> {
        match self {
            Self::Plain(s) => s.size(path).await,
            Self::Tls(s) => s.size(path).await,
        }
    }

    async fn mdtm_ms(&mut self, path: &str) -> Result<Option<i64>, FtpError> {
        let dt = match self {
            Self::Plain(s) => s.mdtm(path).await?,
            Self::Tls(s) => s.mdtm(path).await?,
        };
        let iso = dt.to_string();
        let naive = chrono::NaiveDateTime::parse_from_str(&iso, "%Y-%m-%dT%H:%M:%S%.f")
            .or_else(|_| chrono::NaiveDateTime::parse_from_str(&iso, "%Y-%m-%dT%H:%M:%S"))
            .ok();
        Ok(naive.map(|n| n.and_utc().timestamp_millis()))
    }

    async fn quit(&mut self) -> Result<(), FtpError> {
        match self {
            Self::Plain(s) => s.quit().await,
            Self::Tls(s) => s.quit().await,
        }
    }
}

struct FtpSession {
    profile: NetworkSourceProfile,
    auth: NetworkAuth,
    use_tls: bool,
    control: Mutex<Option<FtpClientConn>>,
}

impl FtpSession {
    fn protocol(&self) -> NetworkProtocol {
        if self.use_tls {
            NetworkProtocol::Ftps
        } else {
            NetworkProtocol::Ftp
        }
    }

    async fn with_conn<F, R>(&self, op: F) -> NetworkResult<R>
    where
        F: FnOnce(&mut FtpClientConn) -> BoxFuture<'_, NetworkResult<R>>,
    {
        let mut guard = self.control.lock().await;
        if guard.is_none() {
            let fresh = open_ftp_connection(&self.profile, &self.auth, self.use_tls).await?;
            *guard = Some(fresh);
        }
        let conn = guard.as_mut().ok_or_else(|| {
            NetworkError::source(
                NetworkSourceErrorCode::Network,
                "FTP session missing connection",
            )
        })?;
        op(conn).await
    }

    fn make_entry(
        &self,
        remote_path: String,
        name: String,
        is_dir: bool,
        size_bytes: Option<u64>,
        mtime_ms: Option<i64>,
    ) -> NetworkResult<NetworkEntry> {
        let protocol = self.protocol();
        let mime = (!is_dir)
            .then(|| infer_mime_type_from_name(&name).map(ToOwned::to_owned))
            .flatten();
        let kind = infer_entry_kind(is_dir, &name, mime.as_deref());
        let id = build_network_entry_id(protocol, &self.profile.id, &remote_path)?;
        let parent_path = parent_remote_path(&remote_path);
        Ok(NetworkEntry {
            id,
            profile_id: self.profile.id.clone(),
            protocol,
            remote_path,
            parent_path,
            name,
            kind,
            size_bytes: if is_dir { None } else { size_bytes },
            mtime_ms,
            mime_type: mime,
            metadata: None,
            playback_url: None,
        })
    }
}

impl NetworkSourceSession for FtpSession {
    fn list<'a>(&'a self, remote_path: &'a str) -> BoxFuture<'a, NetworkResult<Vec<NetworkEntry>>> {
        Box::pin(async move {
            let norm = normalize_remote_path(remote_path)?;
            let lines = self
                .with_conn(|conn| {
                    let arg = (norm != "/").then(|| norm.clone());
                    Box::pin(async move { conn.list(arg.as_deref()).await.map_err(map_ftp_error) })
                })
                .await?;

            let mut entries = Vec::new();
            for line in lines {
                let Ok(parsed) = FtpListFile::from_str(&line) else {
                    continue;
                };
                let name = parsed.name().trim();
                if name.is_empty() || name == "." || name == ".." {
                    continue;
                }
                let child_path = join_remote_path(&norm, name)?;
                let is_dir = parsed.is_directory();
                let mtime_ms = parsed
                    .modified()
                    .duration_since(UNIX_EPOCH)
                    .ok()
                    .and_then(|d| i64::try_from(d.as_millis()).ok());
                entries.push(self.make_entry(
                    child_path,
                    name.to_owned(),
                    is_dir,
                    Some(parsed.size() as u64),
                    mtime_ms,
                )?);
            }
            Ok(entries)
        })
    }

    fn stat<'a>(&'a self, remote_path: &'a str) -> BoxFuture<'a, NetworkResult<NetworkEntry>> {
        Box::pin(async move {
            let norm = normalize_remote_path(remote_path)?;
            if norm == "/" {
                return self.make_entry("/".to_owned(), "/".to_owned(), true, None, None);
            }

            let target_name = norm
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("root")
                .to_owned();
            let parent = parent_remote_path(&norm);

            let (size_res, mtime_ms, parent_lines) = self
                .with_conn(|conn| {
                    let n = norm.clone();
                    let p = parent.clone();
                    Box::pin(async move {
                        let s = conn.size(&n).await;
                        let m = conn.mdtm_ms(&n).await.ok().flatten();
                        let arg = (p != "/").then_some(p.as_str());
                        let l = conn.list(arg).await;
                        Ok((s, m, l))
                    })
                })
                .await?;

            if let Ok(lines) = parent_lines {
                for line in lines {
                    if let Ok(parsed) = FtpListFile::from_str(&line)
                        && parsed.name().trim() == target_name
                    {
                        let list_mtime = parsed
                            .modified()
                            .duration_since(UNIX_EPOCH)
                            .ok()
                            .and_then(|d| i64::try_from(d.as_millis()).ok());
                        return self.make_entry(
                            norm,
                            target_name,
                            parsed.is_directory(),
                            Some(size_res.map_or_else(|_| parsed.size() as u64, |sz| sz as u64)),
                            mtime_ms.or(list_mtime),
                        );
                    }
                }
            }

            if let Ok(sz) = size_res {
                return self.make_entry(norm, target_name, false, Some(sz as u64), mtime_ms);
            }

            Err(NetworkError::source(
                NetworkSourceErrorCode::NotFound,
                format!("FTP path '{norm}' not found"),
            ))
        })
    }

    fn read_stream<'a>(
        &'a self,
        remote_path: &'a str,
        start_byte: u64,
    ) -> BoxFuture<'a, NetworkResult<NetworkByteStream>> {
        Box::pin(async move {
            let norm = normalize_remote_path(remote_path)?;
            let offset = usize::try_from(start_byte).map_err(|_| {
                NetworkError::InvalidInput("FTP resume offset exceeds platform usize".to_owned())
            })?;
            let conn = open_ftp_connection(&self.profile, &self.auth, self.use_tls).await?;

            match conn {
                FtpClientConn::Plain(mut stream) => {
                    if offset > 0 {
                        stream
                            .resume_transfer(offset)
                            .await
                            .map_err(map_ftp_error)?;
                    }
                    let transfer = stream
                        .retr_as_stream(&norm)
                        .await
                        .map_err(|err| map_ftp_resume_error(err, start_byte))?;
                    Ok(Box::pin(FtpTransferReader::new(transfer)) as NetworkByteStream)
                }
                FtpClientConn::Tls(mut stream) => {
                    if offset > 0 {
                        stream
                            .resume_transfer(offset)
                            .await
                            .map_err(map_ftp_error)?;
                    }
                    let transfer = stream
                        .retr_as_stream(&norm)
                        .await
                        .map_err(|err| map_ftp_resume_error(err, start_byte))?;
                    Ok(Box::pin(FtpTransferReader::new(transfer)) as NetworkByteStream)
                }
            }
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
            if let Some(mut conn) = self.control.lock().await.take() {
                let _ = conn.quit().await;
            }
            Ok(())
        })
    }
}

async fn open_ftp_connection(
    profile: &NetworkSourceProfile,
    auth: &NetworkAuth,
    use_tls: bool,
) -> NetworkResult<FtpClientConn> {
    let host = profile.host.trim();
    if host.is_empty() {
        return Err(NetworkError::source(
            NetworkSourceErrorCode::InvalidProfile,
            "FTP profile requires host",
        ));
    }
    let port = profile.port.unwrap_or(21);
    let timeout = Duration::from_millis(profile.options.connect_timeout_ms.clamp(1_000, 120_000));

    let addr = tokio::time::timeout(timeout, tokio::net::lookup_host((host, port)))
        .await
        .map_err(|_| {
            NetworkError::source(
                NetworkSourceErrorCode::Timeout,
                format!("DNS lookup timed out for FTP host '{host}:{port}'"),
            )
        })?
        .map_err(|err| NetworkError::source(NetworkSourceErrorCode::Network, err.to_string()))?
        .next()
        .ok_or_else(|| {
            NetworkError::source(
                NetworkSourceErrorCode::Network,
                format!("could not resolve FTP host '{host}:{port}'"),
            )
        })?;

    let (username, password) = match auth {
        NetworkAuth::Anonymous => ("anonymous".to_owned(), "twilight@local".to_owned()),
        NetworkAuth::Password { username, password } => {
            if username.trim().is_empty() {
                ("anonymous".to_owned(), "twilight@local".to_owned())
            } else {
                (username.clone(), password.clone())
            }
        }
        NetworkAuth::PrivateKey { .. } => {
            return Err(NetworkError::source(
                NetworkSourceErrorCode::InvalidProfile,
                "FTP/FTPS does not support SSH privateKey authentication",
            ));
        }
    };

    if use_tls {
        let ftp = AsyncRustlsFtpStream::connect_timeout(addr, timeout)
            .await
            .map_err(map_ftp_error)?;
        let connector = build_rustls_connector(profile.options.allow_self_signed_tls)?;
        let mut ftp = ftp
            .into_secure(connector, host)
            .await
            .map_err(map_ftp_error)?;
        ftp.login(&username, &password)
            .await
            .map_err(map_ftp_error)?;
        ftp.transfer_type(FileType::Binary)
            .await
            .map_err(map_ftp_error)?;
        Ok(FtpClientConn::Tls(ftp))
    } else {
        let mut ftp = AsyncFtpStream::connect_timeout(addr, timeout)
            .await
            .map_err(map_ftp_error)?;
        ftp.login(&username, &password)
            .await
            .map_err(map_ftp_error)?;
        ftp.transfer_type(FileType::Binary)
            .await
            .map_err(map_ftp_error)?;
        Ok(FtpClientConn::Plain(ftp))
    }
}

#[cfg(all(test, windows))]
tokio::task_local! { static FTPS_TEST_ROOT: rustls::pki_types::CertificateDer<'static>; }

fn build_rustls_connector(allow_self_signed: bool) -> NetworkResult<AsyncRustlsConnector> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let base_builder = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|err| NetworkError::Crypto(format!("TLS protocol init failed: {err}")))?;

    // Test-only additive platform trust scoped to the current task. The same
    // Windows chain/name/signature verifier still checks control and data connections.
    #[cfg(all(test, windows))]
    if !allow_self_signed && let Ok(root) = FTPS_TEST_ROOT.try_with(Clone::clone) {
        let verifier =
            rustls_platform_verifier::Verifier::new_with_extra_roots([root], provider)
                .map_err(|err| NetworkError::Crypto(format!("test platform verifier: {err}")))?;
        let config = base_builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(verifier))
            .with_no_client_auth();
        return Ok(AsyncRustlsConnector::from(
            suppaftp::tokio_rustls::TlsConnector::from(Arc::new(config)),
        ));
    }
    let config = if allow_self_signed {
        base_builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AcceptAnyServerCert))
            .with_no_client_auth()
    } else {
        base_builder
            .with_platform_verifier()
            .map_err(|err| NetworkError::Crypto(format!("platform TLS verifier failed: {err}")))?
            .with_no_client_auth()
    };

    let tls = suppaftp::tokio_rustls::TlsConnector::from(Arc::new(config));
    Ok(AsyncRustlsConnector::from(tls))
}

#[derive(Debug)]
struct AcceptAnyServerCert;

impl ServerCertVerifier for AcceptAnyServerCert {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        rustls::crypto::aws_lc_rs::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

enum ReaderState<T>
where
    T: TokioTlsStream + Send + 'static,
{
    Reading(Box<TransferStream<T>>),
    Finishing(Pin<Box<dyn std::future::Future<Output = suppaftp::FtpResult<()>> + Send>>),
    Done,
}

struct FtpTransferReader<T>
where
    T: TokioTlsStream + Send + 'static,
{
    state: ReaderState<T>,
}

impl<T> FtpTransferReader<T>
where
    T: TokioTlsStream + Send + 'static,
{
    fn new(stream: TransferStream<T>) -> Self {
        Self {
            state: ReaderState::Reading(Box::new(stream)),
        }
    }
}

impl<T> AsyncRead for FtpTransferReader<T>
where
    T: TokioTlsStream + Send + 'static,
{
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        loop {
            match &mut self.state {
                ReaderState::Reading(stream) => {
                    let before = buf.filled().len();
                    match Pin::new(&mut **stream).poll_read(cx, buf) {
                        Poll::Pending => return Poll::Pending,
                        Poll::Ready(Err(err)) => {
                            self.state = ReaderState::Done;
                            return Poll::Ready(Err(err));
                        }
                        Poll::Ready(Ok(())) => {
                            if buf.filled().len() > before || buf.remaining() == 0 {
                                return Poll::Ready(Ok(()));
                            }
                            let finished_stream =
                                match std::mem::replace(&mut self.state, ReaderState::Done) {
                                    ReaderState::Reading(s) => *s,
                                    _ => unreachable!(),
                                };
                            self.state = ReaderState::Finishing(Box::pin(finished_stream.finish()));
                        }
                    }
                }
                ReaderState::Finishing(fut) => match fut.as_mut().poll(cx) {
                    Poll::Pending => return Poll::Pending,
                    Poll::Ready(Ok(())) => {
                        self.state = ReaderState::Done;
                        return Poll::Ready(Ok(()));
                    }
                    Poll::Ready(Err(err)) => {
                        self.state = ReaderState::Done;
                        return Poll::Ready(Err(io::Error::other(err.to_string())));
                    }
                },
                ReaderState::Done => return Poll::Ready(Ok(())),
            }
        }
    }
}

fn map_ftp_resume_error(err: FtpError, requested_offset: u64) -> NetworkError {
    if requested_offset > 0
        && let FtpError::UnexpectedResponse(ref resp) = err
    {
        return NetworkError::ResumeUnsupported {
            requested_offset,
            detail: resp.to_string(),
        };
    }
    map_ftp_error(err)
}

fn map_ftp_error(err: FtpError) -> NetworkError {
    match &err {
        FtpError::UnexpectedResponse(resp) => {
            let code = match resp.status.code() {
                331 | 332 | 530 | 532 | 535 => NetworkSourceErrorCode::Auth,
                550 | 553 => NetworkSourceErrorCode::NotFound,
                421 => NetworkSourceErrorCode::Timeout,
                _ => NetworkSourceErrorCode::Network,
            };
            NetworkError::source(code, err.to_string())
        }
        FtpError::SecureError(msg) => {
            NetworkError::source(NetworkSourceErrorCode::Auth, msg.clone())
        }
        FtpError::ConnectionError(io_err) => {
            let code = if io_err.kind() == io::ErrorKind::TimedOut {
                NetworkSourceErrorCode::Timeout
            } else {
                NetworkSourceErrorCode::Network
            };
            NetworkError::source(code, io_err.to_string())
        }
        _ => NetworkError::source(NetworkSourceErrorCode::Network, err.to_string()),
    }
}

#[allow(dead_code)]
fn _assert_plain_send(_: AsyncNoTlsStream) {}
#[allow(dead_code)]
fn _assert_tls_send(_: AsyncRustlsStream) {}

#[cfg(all(test, windows))]
#[path = "nas_ftps_test.rs"]
mod nas_ftps_test;
