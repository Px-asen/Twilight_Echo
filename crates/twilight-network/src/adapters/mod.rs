//! Protocol adapter abstractions, registry, and shared HTTP/XML/URL helpers
//! across WebDAV, FTP/FTPS, SFTP/SCP, SMB, NFS, and DLNA.

pub mod dlna;
pub mod ftp;
pub mod sftp;
pub mod smb_nfs;
pub mod webdav;

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::AsyncRead;
use url::Url;

use crate::error::{NetworkError, NetworkResult, NetworkSourceErrorCode};
use crate::types::{NetworkAuth, NetworkEntry, NetworkProtocol, NetworkSourceProfile};

/// Asynchronous byte stream yielded by protocol adapters for playback or metadata reads.
pub type NetworkByteStream = Pin<Box<dyn AsyncRead + Unpin + Send>>;

/// Boxed `Send` future alias used by object-safe async adapter and session traits.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Active authenticated session to one remote network source.
pub trait NetworkSourceSession: Send + Sync {
    /// Lists immediate children of `remote_path`.
    fn list<'a>(&'a self, remote_path: &'a str) -> BoxFuture<'a, NetworkResult<Vec<NetworkEntry>>>;

    /// Fetches metadata for a single file or directory at `remote_path`.
    fn stat<'a>(&'a self, remote_path: &'a str) -> BoxFuture<'a, NetworkResult<NetworkEntry>>;

    /// Opens an asynchronous read stream starting at `start_byte`.
    fn read_stream<'a>(
        &'a self,
        remote_path: &'a str,
        start_byte: u64,
    ) -> BoxFuture<'a, NetworkResult<NetworkByteStream>>;

    /// Returns a direct player-consumable URL if safe without secret headers (e.g. anonymous WebDAV / DLNA).
    fn resolve_playback_url<'a>(
        &'a self,
        entry: &'a NetworkEntry,
    ) -> BoxFuture<'a, NetworkResult<Option<String>>>;

    /// Cleanly tears down any network connection or OS mount held by this session.
    fn close<'a>(&'a self) -> BoxFuture<'a, NetworkResult<()>>;
}

/// Factory connecting to a `NetworkSourceProfile` using one `NetworkProtocol`.
pub trait NetworkSourceAdapter: Send + Sync {
    /// Protocol implemented by this adapter.
    fn protocol(&self) -> NetworkProtocol;

    /// Establishes and validates a session with `profile` and decrypted `auth`.
    fn connect<'a>(
        &'a self,
        profile: &'a NetworkSourceProfile,
        auth: &'a NetworkAuth,
    ) -> BoxFuture<'a, NetworkResult<Box<dyn NetworkSourceSession>>>;
}

/// Dispatch registry mapping every `NetworkProtocol` to its adapter implementation.
#[derive(Clone, Default)]
pub struct AdapterRegistry {
    adapters: HashMap<NetworkProtocol, Arc<dyn NetworkSourceAdapter>>,
}

impl AdapterRegistry {
    /// Builds the default registry containing all 8 protocol adapters.
    #[must_use]
    pub fn with_defaults() -> Self {
        let mut reg = Self::default();
        reg.register(Arc::new(webdav::WebdavAdapter));
        reg.register(Arc::new(ftp::FtpAdapter::new(false)));
        reg.register(Arc::new(ftp::FtpAdapter::new(true)));
        reg.register(Arc::new(sftp::SshAdapter::new(NetworkProtocol::Sftp)));
        reg.register(Arc::new(sftp::SshAdapter::new(NetworkProtocol::Scp)));
        reg.register(Arc::new(smb_nfs::SmbAdapter::default()));
        reg.register(Arc::new(smb_nfs::NfsAdapter::default()));
        reg.register(Arc::new(dlna::DlnaAdapter));
        reg
    }

    /// Registers or overrides the adapter handling `adapter.protocol()`.
    pub fn register(&mut self, adapter: Arc<dyn NetworkSourceAdapter>) {
        self.adapters.insert(adapter.protocol(), adapter);
    }

    /// Connects to `profile` through the registered adapter for `profile.protocol`.
    pub async fn connect(
        &self,
        profile: &NetworkSourceProfile,
        auth: &NetworkAuth,
    ) -> NetworkResult<Box<dyn NetworkSourceSession>> {
        let adapter = self.adapters.get(&profile.protocol).ok_or_else(|| {
            NetworkError::source(
                NetworkSourceErrorCode::UnsupportedProtocol,
                format!("no adapter registered for {}", profile.protocol),
            )
        })?;
        adapter.connect(profile, auth).await
    }
}

/// Validates an HTTP/HTTPS URL, rejecting control characters and embedded userinfo (`user:pass@`).
pub fn validate_http_url(raw: &str, allow_insecure_http: bool) -> NetworkResult<Url> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(NetworkError::InvalidInput("URL cannot be empty".to_owned()));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(NetworkError::InvalidInput(
            "URL contains control characters".to_owned(),
        ));
    }
    let parsed = Url::parse(trimmed)
        .map_err(|err| NetworkError::InvalidInput(format!("invalid URL '{trimmed}': {err}")))?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(NetworkError::InvalidInput(
            "URL must not contain embedded userinfo credentials".to_owned(),
        ));
    }
    match parsed.scheme() {
        "https" => {}
        "http" if allow_insecure_http => {}
        "http" => {
            return Err(NetworkError::InvalidInput(
                "insecure http:// URL blocked by policy".to_owned(),
            ));
        }
        other => {
            return Err(NetworkError::InvalidInput(format!(
                "unsupported URL scheme '{other}'"
            )));
        }
    }
    if parsed.host_str().is_none() {
        return Err(NetworkError::InvalidInput(
            "HTTP URL missing host".to_owned(),
        ));
    }
    Ok(parsed)
}

/// Builds a configured `reqwest::Client` with consistent timeouts, redirect policy, and TLS settings.
pub(crate) fn build_http_client(
    connect_timeout_ms: u64,
    request_timeout_ms: u64,
    allow_self_signed: bool,
    follow_redirects: bool,
) -> NetworkResult<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_millis(
            connect_timeout_ms.clamp(500, 120_000),
        ))
        .timeout(Duration::from_millis(
            request_timeout_ms.clamp(1_000, 3_600_000),
        ))
        .danger_accept_invalid_certs(allow_self_signed);
    if !follow_redirects {
        builder = builder.redirect(reqwest::redirect::Policy::none());
    }
    builder
        .build()
        .map_err(|err| NetworkError::source(NetworkSourceErrorCode::Network, err.to_string()))
}

/// Drains a `reqwest::Response` up to `max_bytes`, failing cleanly if the payload exceeds `max_bytes`.
pub(crate) async fn read_bounded_response_bytes(
    mut response: reqwest::Response,
    max_bytes: usize,
) -> NetworkResult<Vec<u8>> {
    if let Some(len) = response.content_length()
        && usize::try_from(len).is_ok_and(|n| n > max_bytes)
    {
        return Err(NetworkError::LimitExceeded(format!(
            "HTTP response Content-Length ({len} bytes) exceeds limit of {max_bytes} bytes"
        )));
    }
    let mut out = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|err| map_reqwest_error(&err))?
    {
        if out.len().saturating_add(chunk.len()) > max_bytes {
            return Err(NetworkError::LimitExceeded(format!(
                "HTTP response body exceeded {max_bytes} bytes"
            )));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// Maps `reqwest::Error` into `NetworkError::Source` (`Timeout` or `Network`).
pub(crate) fn map_reqwest_error(err: &reqwest::Error) -> NetworkError {
    let code = if err.is_timeout() {
        NetworkSourceErrorCode::Timeout
    } else {
        NetworkSourceErrorCode::Network
    };
    NetworkError::source(code, err.to_string())
}

/// Verifies HTTP `206 Partial Content` and `Content-Range` matching `start_byte` when `start_byte > 0`.
pub(crate) fn verify_http_range_response(
    response: &reqwest::Response,
    start_byte: u64,
) -> NetworkResult<()> {
    if start_byte == 0 {
        if response.status().is_success() {
            return Ok(());
        }
        return Err(NetworkError::source(
            NetworkError::code_from_http_status(response.status().as_u16()),
            format!("HTTP {} while opening stream", response.status()),
        ));
    }

    let status = response.status().as_u16();
    if status == 416 || status != 206 {
        return Err(NetworkError::ResumeUnsupported {
            requested_offset: start_byte,
            detail: format!("server returned HTTP {status} instead of 206 Partial Content"),
        });
    }

    let raw_range = response
        .headers()
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| NetworkError::ResumeUnsupported {
            requested_offset: start_byte,
            detail: "206 Partial Content response missing Content-Range header".to_owned(),
        })?;

    if !content_range_matches_start(raw_range, start_byte) {
        return Err(NetworkError::ResumeUnsupported {
            requested_offset: start_byte,
            detail: format!("Content-Range '{raw_range}' does not begin at {start_byte}"),
        });
    }
    Ok(())
}

fn content_range_matches_start(header: &str, expected_start: u64) -> bool {
    let trimmed = header.trim();
    let Some(rest) = trimmed
        .strip_prefix("bytes ")
        .or_else(|| trimmed.strip_prefix("BYTES "))
    else {
        return false;
    };
    let Some((range_part, _total)) = rest.split_once('/') else {
        return false;
    };
    let Some((start_str, _end)) = range_part.split_once('-') else {
        return false;
    };
    start_str.trim().parse::<u64>() == Ok(expected_start)
}

/// Converts a `reqwest::Response` into an `AsyncRead` stream.
pub(crate) fn response_to_async_read(response: reqwest::Response) -> NetworkByteStream {
    use futures_util::TryStreamExt;
    let stream = response
        .bytes_stream()
        .map_err(|err| std::io::Error::other(err.to_string()));
    Box::pin(tokio_util::io::StreamReader::new(stream))
}

/// Strips XML namespace prefix (e.g. `D:response` -> `response`) and lowercases for lookup.
#[must_use]
pub(crate) fn xml_local_name(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    let local = text.rsplit(':').next().unwrap_or(text.as_ref());
    local.to_ascii_lowercase()
}

/// Percent-decodes URL path segments lossily into UTF-8.
pub(crate) fn percent_decode_path(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

const fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Decodes and appends an XML `Event::Text` payload (including any inline entities).
pub(crate) fn push_xml_text_event(
    buf: &mut String,
    ev: &quick_xml::events::BytesText<'_>,
) -> NetworkResult<()> {
    let decoded = ev
        .decode()
        .map_err(|err| NetworkError::Parse(err.to_string()))?;
    let unescaped = quick_xml::escape::unescape(&decoded)
        .map_err(|err| NetworkError::Parse(err.to_string()))?;
    buf.push_str(&unescaped);
    Ok(())
}

/// Resolves and appends an XML `Event::GeneralRef` entity (`&lt;`, `&quot;`, `&#x...;`, etc.).
pub(crate) fn push_xml_general_ref(
    buf: &mut String,
    ev: &quick_xml::events::BytesRef<'_>,
) -> NetworkResult<()> {
    if let Some(ch) = ev
        .resolve_char_ref()
        .map_err(|err| NetworkError::Parse(err.to_string()))?
    {
        buf.push(ch);
        return Ok(());
    }
    let name = ev
        .decode()
        .map_err(|err| NetworkError::Parse(err.to_string()))?;
    if let Some(entity) = quick_xml::escape::resolve_predefined_entity(&name) {
        buf.push_str(entity);
    } else {
        buf.push('&');
        buf.push_str(&name);
        buf.push(';');
    }
    Ok(())
}
