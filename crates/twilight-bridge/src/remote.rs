//! Dual-protocol (single-socket HTTP/1.1 + TLSv1.2+) LAN Remote Control server,
//! 6-digit Web PIN auth, TLS `approval-v2` commit-reveal mobile device pairing,
//! SSE event fan-out, `/media/{token}` byte-range & ETag-fenced proxy, and mDNS responder.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::SeekFrom;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use socket2::{Domain, Protocol, Socket, Type};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use tokio::task::JoinHandle;
use tokio_rustls::TlsAcceptor;
use url::Url;

use crate::cast::{
    MDNS_MULTICAST_ADDR, build_twilight_core_mdns_response, is_twilight_core_mdns_query,
};
use crate::error::{BridgeError, BridgeResult};
use crate::tls::{RemoteTlsIdentity, constant_time_eq_str, remote_pairing_code};
use crate::wire::BoxFuture;

/// 6-digit Web PIN length.
pub const REMOTE_PIN_LENGTH: usize = 6;
/// Web PIN session bearer token size (bytes -> 32 base64url chars).
pub const REMOTE_TOKEN_BYTES: usize = 24;
/// Sliding-window command rate limit (`60 cmds / 60s`).
pub const REMOTE_MAX_COMMANDS_PER_WINDOW: usize = 60;
pub const REMOTE_COMMAND_WINDOW_MS: u64 = 60_000;
/// Sliding-window pairing attempt limit (`8 attempts / 5 min`).
pub const REMOTE_PAIR_MAX_ATTEMPTS: usize = 8;
pub const REMOTE_PAIR_WINDOW_MS: u64 = 5 * 60_000;
/// Default media grant token lifetime (`2 hours`).
pub const REMOTE_MEDIA_TOKEN_TTL_MS: u64 = 2 * 60 * 60_000;
/// SSE heartbeat period (`15s`).
pub const REMOTE_SSE_HEARTBEAT_MS: u64 = 15_000;
/// Maximum concurrent SSE event streams.
pub const REMOTE_MAX_SSE_CLIENTS: usize = 8;
/// Maximum stored trusted mobile devices + active pairing requests (`16`).
pub const REMOTE_MAX_TRUSTED_DEVICES: usize = 16;
/// Maximum concurrent in-flight pairing requests (`4`).
pub const REMOTE_MAX_PENDING_REQUESTS: usize = 4;
/// Original phone protocol chunk ceiling (256 KiB).
pub const REMOTE_STREAM_RANGE_BYTES: u64 = 256 * 1024;
/// Standard JSON body cap (64 KiB).
pub const REMOTE_JSON_BODY_MAX_BYTES: usize = 64 * 1024;
/// Larger Core RPC body cap (artwork upload headroom: 2 MiB + 64 KiB).
pub const REMOTE_CORE_RPC_BODY_BYTES: usize = 2 * 1024 * 1024 + 64 * 1024;
/// Pairing request lifetime (`120 seconds`).
pub const REMOTE_PAIR_TICKET_TTL_MS: u64 = 120_000;

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Checks whether an IP address belongs to RFC1918 private LAN, link-local, loopback, or IPv6 ULA (`fc00::/7`).
#[must_use]
pub fn is_private_or_local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return mapped.is_loopback() || mapped.is_private() || mapped.is_link_local();
            }
            v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00
        }
    }
}

/// Parses an IP string (`::ffff:...`, `localhost`, etc.) and checks [`is_private_or_local_ip`].
#[must_use]
pub fn is_private_or_local_ip_str(raw: &str) -> bool {
    let trimmed = raw.trim().trim_start_matches('[').trim_end_matches(']');
    let stripped = trimmed
        .strip_prefix("::ffff:")
        .or_else(|| trimmed.strip_prefix("::FFFF:"))
        .unwrap_or(trimmed);
    if stripped.eq_ignore_ascii_case("localhost") {
        return true;
    }
    stripped.parse::<IpAddr>().is_ok_and(is_private_or_local_ip)
}

/// Bounded sliding-window event rate limiter.
#[derive(Debug)]
pub struct SlidingWindowRateLimiter {
    max_events: usize,
    window_ms: u64,
    timestamps: Mutex<VecDeque<u64>>,
}

impl SlidingWindowRateLimiter {
    /// Creates a limiter permitting at most `max_events` inside any `window_ms` rolling window.
    #[must_use]
    pub const fn new(max_events: usize, window_ms: u64) -> Self {
        Self {
            max_events,
            window_ms,
            timestamps: Mutex::new(VecDeque::new()),
        }
    }

    /// Consumes one slot at `at_ms`. Returns `false` when the sliding window is exhausted.
    pub fn try_consume_at(&self, at_ms: u64) -> bool {
        let mut guard = self.timestamps.lock();
        let cutoff = at_ms.saturating_sub(self.window_ms);
        while guard.front().is_some_and(|&ts| ts < cutoff) {
            guard.pop_front();
        }
        if guard.len() >= self.max_events {
            return false;
        }
        guard.push_back(at_ms);
        true
    }

    /// Consumes one slot using current wall-clock milliseconds.
    pub fn try_consume(&self) -> bool {
        self.try_consume_at(now_epoch_ms())
    }

    /// Clears recorded timestamps (e.g., on PIN rotation).
    pub fn reset(&self) {
        self.timestamps.lock().clear();
    }
}

/// Generates a uniform random 6-digit pairing PIN string.
pub fn generate_remote_pin() -> BridgeResult<String> {
    let mut buf = [0u8; 4];
    getrandom::fill(&mut buf).map_err(|e| BridgeError::Tls(format!("entropy error: {e}")))?;
    let val = u32::from_be_bytes(buf) % 1_000_000;
    Ok(format!("{val:06}"))
}

/// Generates a random base64url credential of `byte_len` bytes.
pub fn random_base64url(byte_len: usize) -> BridgeResult<String> {
    let mut buf = vec![0u8; byte_len];
    getrandom::fill(&mut buf).map_err(|e| BridgeError::Tls(format!("entropy error: {e}")))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

/// Web browser PIN authentication session (`8` pairing attempts / 5m -> 24-byte Bearer token).
pub struct RemoteAuthSession {
    pin: RwLock<String>,
    token: RwLock<Option<String>>,
    token_generation: AtomicU64,
    pair_limiter: SlidingWindowRateLimiter,
    command_limiter: SlidingWindowRateLimiter,
}

impl RemoteAuthSession {
    /// Initializes a session with a fresh random 6-digit PIN (or deterministic override for tests).
    pub fn new(initial_pin: Option<String>) -> BridgeResult<Self> {
        let pin = match initial_pin {
            Some(p) => p,
            None => generate_remote_pin()?,
        };
        Ok(Self {
            pin: RwLock::new(pin),
            token: RwLock::new(None),
            token_generation: AtomicU64::new(0),
            pair_limiter: SlidingWindowRateLimiter::new(
                REMOTE_PAIR_MAX_ATTEMPTS,
                REMOTE_PAIR_WINDOW_MS,
            ),
            command_limiter: SlidingWindowRateLimiter::new(
                REMOTE_MAX_COMMANDS_PER_WINDOW,
                REMOTE_COMMAND_WINDOW_MS,
            ),
        })
    }

    #[must_use]
    pub fn pin(&self) -> String {
        self.pin.read().clone()
    }

    #[must_use]
    pub fn is_paired(&self) -> bool {
        self.token.read().is_some()
    }

    /// Rotates PIN, clears active token, and resets pairing brute-force limiter.
    pub fn rotate_pin(&self) -> BridgeResult<String> {
        let new_pin = generate_remote_pin()?;
        *self.pin.write() = new_pin.clone();
        *self.token.write() = None;
        self.token_generation.fetch_add(1, Ordering::AcqRel);
        self.pair_limiter.reset();
        Ok(new_pin)
    }

    /// Revokes the active browser Web PIN bearer token immediately.
    pub fn revoke_token(&self) {
        *self.token.write() = None;
        self.token_generation.fetch_add(1, Ordering::AcqRel);
    }

    /// Validates a 6-digit PIN attempt subject to sliding-window rate limit (`8 / 5m`).
    pub fn pair(&self, candidate_pin: &str) -> Result<String, &'static str> {
        self.pair_with_gen(candidate_pin).map(|(tok, _)| tok)
    }

    /// Validates a 6-digit PIN attempt and returns `(token, generation)`.
    pub fn pair_with_gen(&self, candidate_pin: &str) -> Result<(String, u64), &'static str> {
        if !self.pair_limiter.try_consume() {
            return Err("too_many_pair_attempts");
        }
        let expected = self.pin.read().clone();
        if !constant_time_eq_str(candidate_pin.trim(), &expected) {
            return Err("invalid_pin");
        }
        let token = random_base64url(REMOTE_TOKEN_BYTES).map_err(|_| "entropy_error")?;
        let next_gen = {
            let mut guard = self.token.write();
            *guard = Some(token.clone());
            self.token_generation.fetch_add(1, Ordering::AcqRel) + 1
        };
        Ok((token, next_gen))
    }

    /// Validates an incoming `Authorization: Bearer <token>` header in constant time.
    #[must_use]
    pub fn authorize_bearer(&self, auth_header: Option<&str>) -> bool {
        let Some(token) = extract_bearer_token(auth_header) else {
            return false;
        };
        self.authorize_token(token)
    }

    /// Validates a raw token string in constant time.
    #[must_use]
    pub fn authorize_token(&self, token: &str) -> bool {
        self.authorize_token_with_gen(token).is_some()
    }

    /// Validates a raw token string in constant time and returns its session generation.
    #[must_use]
    pub fn authorize_token_with_gen(&self, token: &str) -> Option<u64> {
        let guard = self.token.read();
        let expected = guard.as_deref()?;
        if constant_time_eq_str(token, expected) {
            Some(self.token_generation.load(Ordering::Acquire))
        } else {
            None
        }
    }

    /// Consumes one command rate-limit quota (`60 / 60s`).
    #[must_use]
    pub fn try_consume_command(&self) -> bool {
        self.command_limiter.try_consume()
    }
}

fn extract_bearer_token(header: Option<&str>) -> Option<&str> {
    let h = header?.trim();
    let (scheme, tok) = h.split_once(' ')?;
    if scheme.eq_ignore_ascii_case("Bearer") && !tok.trim().is_empty() {
        Some(tok.trim())
    } else {
        None
    }
}

/// Trusted mobile device stored inside [`RemoteTrustDocument`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteTrustedDeviceRecord {
    pub id: String,
    pub name: String,
    pub created_at: u64,
    pub token_hash: String,
}

/// Public trusted device descriptor (excludes `tokenHash`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteTrustedDevice {
    pub id: String,
    pub name: String,
    pub created_at: u64,
}

/// Pending mobile pairing ticket exposed to the desktop UI approval prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemotePairingRequest {
    pub id: String,
    pub device_name: String,
    pub address: String,
    pub expires_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification_code: Option<String>,
}

/// Persistent trusted mobile devices registry (`deviceTrust.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteTrustDocument {
    pub server_id: String,
    pub devices: Vec<RemoteTrustedDeviceRecord>,
}

impl Default for RemoteTrustDocument {
    fn default() -> Self {
        Self {
            server_id: uuid::Uuid::new_v4().to_string(),
            devices: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
struct PairTicket {
    id: String,
    device_name: String,
    address: String,
    expires_at: u64,
    claim_secret: String,
    state: PairTicketState,
    token: Option<String>,
    commitment: Option<String>,
    server_nonce: Option<String>,
    verification_code: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PairTicketState {
    Pending,
    Approved,
    Rejected,
}

/// Response returned from `POST /api/pair/requests`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairRequestTicket {
    pub request_id: String,
    pub claim_secret: String,
    pub expires_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_nonce: Option<String>,
}

/// Response returned from `POST /api/pair/claim`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairClaimResponse {
    pub state: PairTicketState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

fn sha256_lower_hex(s: &str) -> String {
    let digest = Sha256::digest(s.as_bytes());
    crate::tls::bytes_to_lower_hex(&digest)
}

/// Manages `approval-v2` TLS commit-reveal pairing and persistent trusted mobile devices.
pub struct RemoteDevicePairing {
    document: Mutex<RemoteTrustDocument>,
    persist_path: Option<PathBuf>,
    tickets: Mutex<HashMap<String, PairTicket>>,
    limiter: SlidingWindowRateLimiter,
}

impl RemoteDevicePairing {
    /// Loads existing `RemoteTrustDocument` from `path` (if provided) or creates a new server ID.
    pub fn load_or_new(persist_path: Option<PathBuf>) -> BridgeResult<Self> {
        let doc = if let Some(path) = persist_path.as_ref().filter(|p| p.exists()) {
            let raw = fs::read_to_string(path)?;
            serde_json::from_str::<RemoteTrustDocument>(&raw)?
        } else {
            RemoteTrustDocument::default()
        };
        Ok(Self {
            document: Mutex::new(doc),
            persist_path,
            tickets: Mutex::new(HashMap::new()),
            limiter: SlidingWindowRateLimiter::new(REMOTE_PAIR_MAX_ATTEMPTS, REMOTE_PAIR_WINDOW_MS),
        })
    }

    #[must_use]
    pub fn server_id(&self) -> String {
        self.document.lock().server_id.clone()
    }

    #[must_use]
    pub fn trusted_devices(&self) -> Vec<RemoteTrustedDevice> {
        self.document
            .lock()
            .devices
            .iter()
            .map(|d| RemoteTrustedDevice {
                id: d.id.clone(),
                name: d.name.clone(),
                created_at: d.created_at,
            })
            .collect()
    }

    #[must_use]
    pub fn pending_requests(&self) -> Vec<RemotePairingRequest> {
        let now = now_epoch_ms();
        let mut tickets = self.tickets.lock();
        tickets.retain(|_, t| t.expires_at > now);
        tickets
            .values()
            .filter(|t| {
                t.state == PairTicketState::Pending
                    && (t.commitment.is_none() || t.verification_code.is_some())
            })
            .map(|t| RemotePairingRequest {
                id: t.id.clone(),
                device_name: t.device_name.clone(),
                address: t.address.clone(),
                expires_at: t.expires_at,
                verification_code: t.verification_code.clone(),
            })
            .collect()
    }

    /// Step 1 (`POST /api/pair/requests`): validates device name & commitment and returns serverNonce.
    pub fn create_request(
        &self,
        device_name: &str,
        address: &str,
        commitment: Option<&str>,
    ) -> BridgeResult<PairRequestTicket> {
        let trimmed = device_name.trim();
        if trimmed.is_empty()
            || trimmed.len() > 80
            || device_name.bytes().any(|b| b < 0x20 || b == 0x7f)
        {
            return Err(BridgeError::InvalidArgument("invalid_device_name".into()));
        }
        if let Some(c) = commitment {
            if c.len() != 43
                || !c
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                return Err(BridgeError::InvalidArgument("invalid_commitment".into()));
            }
        }

        let now = now_epoch_ms();
        let mut tickets = self.tickets.lock();
        tickets.retain(|_, t| t.expires_at > now);
        let doc = self.document.lock();
        let offered = tickets
            .values()
            .filter(|t| {
                t.state == PairTicketState::Pending
                    && (t.commitment.is_none() || t.verification_code.is_some())
            })
            .count();
        if !self.limiter.try_consume_at(now)
            || tickets.len() >= REMOTE_MAX_PENDING_REQUESTS
            || doc.devices.len() + offered >= REMOTE_MAX_TRUSTED_DEVICES
        {
            return Err(BridgeError::RateLimited("too_many_pair_requests"));
        }
        drop(doc);

        let id = uuid::Uuid::new_v4().to_string();
        let claim_secret = random_base64url(32)?;
        let server_nonce = if commitment.is_some() {
            Some(random_base64url(32)?)
        } else {
            None
        };
        let expires_at = now + REMOTE_PAIR_TICKET_TTL_MS;

        tickets.insert(
            id.clone(),
            PairTicket {
                id: id.clone(),
                device_name: trimmed.to_string(),
                address: address.to_string(),
                expires_at,
                claim_secret: claim_secret.clone(),
                state: PairTicketState::Pending,
                token: None,
                commitment: commitment.map(str::to_string),
                server_nonce: server_nonce.clone(),
                verification_code: None,
            },
        );

        Ok(PairRequestTicket {
            request_id: id,
            claim_secret,
            expires_at,
            server_nonce,
        })
    }

    /// Step 2 (`POST /api/pair/reveal`): verifies phone's commitment and generates 6-digit code.
    pub fn reveal(
        &self,
        request_id: &str,
        claim_secret: &str,
        phone_nonce: &str,
        cert_fingerprint: &str,
    ) -> Option<String> {
        let now = now_epoch_ms();
        let mut tickets = self.tickets.lock();
        tickets.retain(|_, t| t.expires_at > now);
        let ticket = tickets.get_mut(request_id)?;
        if !constant_time_eq_str(&ticket.claim_secret, claim_secret)
            || ticket.state != PairTicketState::Pending
            || ticket.verification_code.is_some()
        {
            return None;
        }
        let commitment = ticket.commitment.as_deref()?;
        let server_nonce = ticket.server_nonce.as_deref()?;
        let computed = URL_SAFE_NO_PAD.encode(Sha256::digest(phone_nonce.as_bytes()));
        if !constant_time_eq_str(&computed, commitment) {
            return None;
        }
        let code = remote_pairing_code(cert_fingerprint, phone_nonce, server_nonce);
        ticket.verification_code = Some(code.clone());
        Some(code)
    }

    /// Step 3 (Desktop UI decision): approves or rejects a pending request (fails if code not yet revealed on TLS).
    pub fn decide(&self, request_id: &str, allow: bool) -> bool {
        let now = now_epoch_ms();
        let mut tickets = self.tickets.lock();
        tickets.retain(|_, t| t.expires_at > now);
        let Some(ticket) = tickets.get_mut(request_id) else {
            return false;
        };
        if ticket.state != PairTicketState::Pending {
            return false;
        }
        if allow && ticket.commitment.is_some() && ticket.verification_code.is_none() {
            return false;
        }
        if allow {
            let Ok(token) = random_base64url(32) else {
                return false;
            };
            let hash = sha256_lower_hex(&token);
            let mut doc = self.document.lock();
            doc.devices.push(RemoteTrustedDeviceRecord {
                id: ticket.id.clone(),
                name: ticket.device_name.clone(),
                created_at: now,
                token_hash: hash,
            });
            if let Some(path) = self.persist_path.as_deref() {
                let _ = save_trust_doc_atomic(path, &doc);
            }
            ticket.token = Some(token);
            ticket.state = PairTicketState::Approved;
        } else {
            ticket.state = PairTicketState::Rejected;
        }
        true
    }

    /// Step 4 (`POST /api/pair/claim`): phone retrieves state and granted 32-byte Bearer token.
    #[must_use]
    pub fn claim(&self, request_id: &str, claim_secret: &str) -> Option<PairClaimResponse> {
        let now = now_epoch_ms();
        let mut tickets = self.tickets.lock();
        tickets.retain(|_, t| t.expires_at > now);
        let ticket = tickets.get(request_id)?;
        if !constant_time_eq_str(&ticket.claim_secret, claim_secret) {
            return None;
        }
        Some(PairClaimResponse {
            state: ticket.state,
            token: ticket.token.clone(),
        })
    }

    /// Revokes one device (by ID) or all trusted devices (when `None`).
    pub fn revoke(&self, device_id: Option<&str>) {
        let mut doc = self.document.lock();
        match device_id {
            Some(id) => doc.devices.retain(|d| d.id != id),
            None => doc.devices.clear(),
        }
        if let Some(path) = self.persist_path.as_deref() {
            let _ = save_trust_doc_atomic(path, &doc);
        }
    }

    /// Resolves device ID (`principal`) matching a paired Bearer token via constant-time hash comparison.
    #[must_use]
    pub fn principal(&self, token: &str) -> Option<String> {
        let candidate_hash = sha256_lower_hex(token);
        let doc = self.document.lock();
        let mut found = None;
        for d in &doc.devices {
            if constant_time_eq_str(&candidate_hash, &d.token_hash) {
                found = Some(d.id.clone());
            }
        }
        found
    }

    /// Clears all pending tickets cleanly on shutdown.
    pub fn clear_pending(&self) {
        self.tickets.lock().clear();
    }
}

fn save_trust_doc_atomic(path: &Path, doc: &RemoteTrustDocument) -> BridgeResult<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(doc)?)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Parses an HTTP `Range: bytes=start-end` header cleanly (exact parity with `byteRange.ts`).
#[must_use]
pub fn parse_byte_range(range_header: &str, total: u64) -> Option<(u64, u64)> {
    if total == 0 {
        return None;
    }
    let trimmed = range_header.trim();
    let rest = trimmed
        .strip_prefix("bytes=")
        .or_else(|| trimmed.strip_prefix("BYTES="))?;
    let (start_s, end_s) = rest.split_once('-')?;
    if start_s.is_empty() && end_s.is_empty() {
        return None;
    }
    if start_s.is_empty() {
        let suffix: u64 = end_s.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = if suffix >= total { 0 } else { total - suffix };
        return Some((start, total - 1));
    }
    let start: u64 = start_s.parse().ok()?;
    let end: u64 = if end_s.is_empty() {
        total - 1
    } else {
        end_s.parse().ok()?
    };
    if start >= total || end < start {
        return None;
    }
    Some((start, end.min(total - 1)))
}

/// Guesses audio MIME Content-Type from path extension or URL.
#[must_use]
pub fn guess_audio_content_type(path_or_url: &str) -> &'static str {
    let clean = path_or_url.split('?').next().unwrap_or(path_or_url);
    let ext = Path::new(clean)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("flac") => "audio/flac",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("m4a" | "mp4" | "aac") => "audio/mp4",
        Some("ogg" | "oga" | "opus") => "audio/ogg",
        Some("aif" | "aiff") => "audio/aiff",
        Some("dsf") => "audio/dsf",
        Some("dff") => "audio/dff",
        _ => "application/octet-stream",
    }
}

/// Current account/read permission is checked by the owning provider for each HTTP range.
pub trait CastMediaReader:std::fmt::Debug+Send+Sync {
    fn len(&self)->u64;
    fn read_at<'a>(&'a self,offset:u64,bytes:&'a mut[u8])->std::pin::Pin<Box<dyn std::future::Future<Output=std::io::Result<usize>>+Send+'a>>;
}
/// Active capability grant served at `/media/{token}`.
#[derive(Debug, Clone)]
pub enum MediaGrantTarget {
    CastReader{reader:Arc<dyn CastMediaReader>},
    File {
        path: PathBuf,
    },
    PhoneStream {
        path: PathBuf,
        principal: String,
        source_version: String,
    },
    RemoteUrl {
        url: String,
    },
}

/// Stored media token record.
#[derive(Debug, Clone)]
pub struct MediaStreamGrant {
    pub target: MediaGrantTarget,
    pub content_type: String,
    pub title: Option<String>,
    pub expires_at: u64,
}

/// Tokenized temporary `/media/{token}` store (`2 hour` TTL, 1024 max entries FIFO eviction).
pub struct MediaStreamGrantStore {
    cast_lease:Mutex<Option<(String,MediaStreamGrant)>>,
    grants: Mutex<VecDeque<(String, MediaStreamGrant)>>,
    ttl_ms: u64,
    max_grants: usize,
}

impl Default for MediaStreamGrantStore {
    fn default() -> Self {
        Self::new(REMOTE_MEDIA_TOKEN_TTL_MS)
    }
}

impl MediaStreamGrantStore {
    #[must_use]
    pub const fn new(ttl_ms: u64) -> Self {
        Self {
            grants: Mutex::new(VecDeque::new()),
            cast_lease:Mutex::new(None),
            ttl_ms,
            max_grants: 1024,
        }
    }

    /// Issues an unauthenticated LAN media grant pointing to a local file (`Cast`).
    pub fn issue_file(
        &self,
        path: impl Into<PathBuf>,
        content_type: Option<String>,
        title: Option<String>,
    ) -> BridgeResult<String> {
        let p = path.into();
        let ct = content_type
            .unwrap_or_else(|| guess_audio_content_type(&p.to_string_lossy()).to_string());
        self.insert(MediaGrantTarget::File { path: p }, ct, title)
    }

    /// Issues a phone-pinned bounded read grant bound to `principal` and `source_version` ETag.
    pub fn issue_phone_stream(
        &self,
        path: impl Into<PathBuf>,
        principal: String,
        source_version: String,
        content_type: Option<String>,
    ) -> BridgeResult<String> {
        let p = path.into();
        let ct = content_type
            .unwrap_or_else(|| guess_audio_content_type(&p.to_string_lossy()).to_string());
        self.insert_with_ttl(
            MediaGrantTarget::PhoneStream {
                path: p,
                principal,
                source_version,
            },
            ct,
            None,
            self.ttl_ms.min(15 * 60_000),
        )
    }

    /// Issues a LAN proxy grant forwarding an upstream HTTP/HTTPS stream without exposing its URL.
    pub fn issue_remote(
        &self,
        remote_url: impl Into<String>,
        content_type: Option<String>,
        title: Option<String>,
    ) -> BridgeResult<String> {
        let url = remote_url.into();
        let ct = content_type.unwrap_or_else(|| "audio/*".to_string());
        self.insert(MediaGrantTarget::RemoteUrl { url }, ct, title)
    }

    fn insert(
        &self,
        target: MediaGrantTarget,
        content_type: String,
        title: Option<String>,
    ) -> BridgeResult<String> {
        self.insert_with_ttl(target, content_type, title, self.ttl_ms)
    }

    fn insert_with_ttl(&self, target: MediaGrantTarget, content_type: String, title: Option<String>, ttl_ms: u64) -> BridgeResult<String> {
        let token = random_base64url(18)?;
        let now = now_epoch_ms();
        let mut guard = self.grants.lock();
        guard.retain(|(_, g)| now < g.expires_at);
        while guard.len() >= self.max_grants {
            guard.pop_front();
        }
        guard.push_back((
            token.clone(),
            MediaStreamGrant {
                target,
                content_type,
                title,
                expires_at: now + ttl_ms,
            },
        ));
        Ok(token)
    }

    /// A receiver can still issue Range reads after the ordinary public token TTL.
    /// Caller owns this grant until the exact receiver acknowledges STOP.
    pub fn issue_cast_lease(&self,target:MediaGrantTarget,content_type:String,title:String)->BridgeResult<String>{
        if let MediaGrantTarget::RemoteUrl{url}=&target {crate::cast_media::authorize_cast_upstream(url)?;}
        let token=random_base64url(18)?;
        if matches!(target,MediaGrantTarget::PhoneStream{..}){return Err(BridgeError::InvalidArgument("手机文件使用独立的授权路径".into()))}
        let mut lease=self.cast_lease.lock(); if lease.is_some(){return Err(BridgeError::Protocol("上一个投送授权尚未释放".into()))}
        *lease=Some((token.clone(),MediaStreamGrant{target,content_type,title:Some(title),expires_at:u64::MAX}));
        Ok(token)
    }
    /// Resolves a valid unexpired grant.
    #[must_use]
    pub fn resolve(&self, token: &str) -> Option<MediaStreamGrant> {
        if let Some((_,g))=self.cast_lease.lock().as_ref().filter(|(t,_)|t==token){return Some(g.clone());}
        let now = now_epoch_ms();
        let mut guard = self.grants.lock();
        guard.retain(|(_, g)| now < g.expires_at);
        guard
            .iter()
            .find(|(k, _)| k == token)
            .map(|(_, g)| g.clone())
    }

    /// Retires the single media URL owned by the stopped Cast session.
    pub fn revoke_media_token(&self, token: &str) {
        let mut lease=self.cast_lease.lock();if lease.as_ref().is_some_and(|(t,_)|t==token){lease.take();}drop(lease);
        self.grants.lock().retain(|(key,_)| key != token);
    }

    /// Revokes phone stream grants for a specific device (`principal`) or all phone streams.
    pub fn revoke_streams(&self, principal: Option<&str>) {
        let mut guard = self.grants.lock();
        guard.retain(|(_, g)| match &g.target {
            MediaGrantTarget::PhoneStream { principal: p, .. } => {
                principal.is_some_and(|target| target != p)
            }
            _ => true,
        });
    }

    pub fn clear(&self) {
        self.grants.lock().clear();
    }
}

/// Computes ETag source version fingerprint for a local file (`<size>:<mtime_ns>`).
pub fn file_source_version(meta: &fs::Metadata) -> String {
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0u128, |d| d.as_nanos());
    format!("{}:{mtime_ns}", meta.len())
}

/// Server surface operating mode (`full` remote + media vs `mediaOnly` cast tokens).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RemoteServerMode {
    Full,
    MediaOnly,
}

/// Remote browse view enum matching `shared/remoteControl.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RemoteBrowseView {
    Library,
    Playlists,
    Queue,
}

/// Validated browse query request from `/api/browse`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteBrowseRequest {
    pub view: RemoteBrowseView,
    pub query: String,
    pub offset: usize,
    pub limit: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist_id: Option<String>,
}

/// Playback command validated by `POST /api/command`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum PlayerRemoteCommand {
    PlayPause,
    Play,
    Pause,
    Previous,
    Next,
    Seek {
        #[serde(rename = "positionSeconds")]
        position_seconds: f64,
    },
    SetVolume {
        volume: f64,
    },
    JumpQueue {
        index: usize,
        revision: u64,
    },
    RemoveQueue {
        index: usize,
        revision: u64,
    },
    PlayTrack {
        id: String,
    },
    EnqueueTrack {
        id: String,
    },
    SetPlayMode {
        mode: String,
    },
}

/// Pluggable handlers wired by the desktop shell or server daemon.
pub type RemoteCommandHandler =
    Arc<dyn Fn(PlayerRemoteCommand) -> BoxFuture<'static, BridgeResult<()>> + Send + Sync>;
pub type RemoteBrowseHandler = Arc<
    dyn Fn(RemoteBrowseRequest) -> BoxFuture<'static, BridgeResult<serde_json::Value>>
        + Send
        + Sync,
>;
pub type RemoteCoreRpcHandler = Arc<
    dyn Fn(
            serde_json::Value,
            Option<String>,
            bool,
        ) -> BoxFuture<'static, BridgeResult<serde_json::Value>>
        + Send
        + Sync,
>;
pub type RemoteConfirmDeviceHandler =
    Arc<dyn Fn(RemotePairingRequest) -> BoxFuture<'static, bool> + Send + Sync>;

/// Dual-protocol (HTTP + TLS on one socket) LAN Remote Control & Cast Media server.
pub struct RemoteHttpServer {
    local_addr: SocketAddr,
    state: Arc<RemoteServerShared>,
    shutdown: Arc<AtomicBool>,
    tasks: Vec<JoinHandle<()>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SseClientPrincipal {
    PinSession(u64),
    Device(String),
}

#[derive(Debug, Clone)]
enum SseMessage {
    Event {
        name: String,
        payload: serde_json::Value,
    },
    RevokeAll,
    RevokePinExcept(u64),
    RevokeDevice(String),
}

const REMOTE_CORE_QUERIES: &[&str] = &[
    "core.getSnapshot",
    "state.snapshot",
    "playback.getQueueWindow",
    "queue.page",
    "search.songs",
    "playlists.list",
    "zones.list",
    "zones.state",
    "zones.dsp",
    "zones.signalPath",
    "zones.queue.page",
    "groups.list",
    "groups.signalPath",
    "audio.dsp",
    "audio.signalPath",
    "bridge.invitation",
    "providers.session",
];

const REMOTE_CORE_COMMANDS: &[&str] = &[
    "playback.play",
    "playback.pause",
    "playback.stop",
    "playback.seek",
    "playback.next",
    "playback.previous",
    "playback.setVolume",
    "playback.setPlayMode",
    "playback.selectQueueIndex",
    "zones.select",
    "zones.transport",
    "zones.dsp.edit",
    "zones.handoff",
    "zones.queue.load",
    "groups.create",
    "groups.remove",
    "groups.transport",
    "groups.settings.edit",
    "audio.dsp.edit",
    "bridge.host",
    "bridge.connect",
];

struct RemoteServerShared {
    server_name: String,
    mode: RwLock<RemoteServerMode>,
    auth: Arc<RemoteAuthSession>,
    pairing: Arc<RemoteDevicePairing>,
    grants: Arc<MediaStreamGrantStore>,
    tls: Option<RemoteTlsIdentity>,
    snapshot: RwLock<serde_json::Value>,
    core_state: RwLock<Option<serde_json::Value>>,
    sse_tx: broadcast::Sender<SseMessage>,
    sse_clients: AtomicUsize,
    static_root: Option<PathBuf>,
    on_command: RwLock<Option<RemoteCommandHandler>>,
    on_browse: RwLock<Option<RemoteBrowseHandler>>,
    on_core_rpc: RwLock<Option<RemoteCoreRpcHandler>>,
    core_capabilities: RwLock<Option<serde_json::Value>>,
    on_confirm_device: RwLock<Option<RemoteConfirmDeviceHandler>>,
    on_revoke: RwLock<Option<Arc<dyn Fn(Option<String>) + Send + Sync>>>,
    http_proxy_client: reqwest::Client,
}

/// Configuration for [`RemoteHttpServer::start`].
pub struct RemoteHttpServerConfig {
    pub bind_addr: SocketAddr,
    pub server_name: String,
    pub mode: RemoteServerMode,
    pub tls: Option<RemoteTlsIdentity>,
    pub trust_store_path: Option<PathBuf>,
    pub static_root: Option<PathBuf>,
    pub initial_pin: Option<String>,
}

impl RemoteHttpServer {
    /// Starts the multiplexed TCP listener (first-byte `0x16` -> TLS, else HTTP/1.1) and optional mDNS announcer.
    pub async fn start(config: RemoteHttpServerConfig) -> BridgeResult<Self> {
        let auth = Arc::new(RemoteAuthSession::new(config.initial_pin)?);
        let pairing = Arc::new(RemoteDevicePairing::load_or_new(config.trust_store_path)?);
        let grants = Arc::new(MediaStreamGrantStore::default());
        let (sse_tx, _) = broadcast::channel::<SseMessage>(128);
        let http_proxy_client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        let tls_acceptor = match &config.tls {
            Some(id) => Some(TlsAcceptor::from(id.server_config()?)),
            None => None,
        };

        let listener = TcpListener::bind(config.bind_addr).await?;
        let local_addr = listener.local_addr()?;

        let shared = Arc::new(RemoteServerShared {
            server_name: config.server_name,
            mode: RwLock::new(config.mode),
            auth,
            pairing,
            grants,
            tls: config.tls,
            snapshot: RwLock::new(serde_json::json!({
                "state": "stopped",
                "title": "",
                "artist": "",
                "album": "",
                "position": 0,
                "duration": 0,
                "volume": 1.0,
                "muted": false,
                "queueIndex": -1,
                "queueLength": 0,
                "queueRevision": 0,
                "coverUrl": null,
                "isLive": false,
                "castTarget": null,
                "playMode": "sequence",
                "updatedAt": now_epoch_ms()
            })),
            core_state: RwLock::new(None),
            sse_tx,
            sse_clients: AtomicUsize::new(0),
            static_root: config.static_root,
            on_command: RwLock::new(None),
            on_browse: RwLock::new(None),
            on_core_rpc: RwLock::new(None),
            core_capabilities: RwLock::new(None),
            on_confirm_device: RwLock::new(None),
            on_revoke: RwLock::new(None),
            http_proxy_client,
        });

        let shutdown = Arc::new(AtomicBool::new(false));
        let stop_accept = Arc::clone(&shutdown);
        let shared_accept = Arc::clone(&shared);
        let accept_task = tokio::spawn(async move {
            let mut clients = tokio::task::JoinSet::new();
            while !stop_accept.load(Ordering::Acquire) {
                while clients.try_join_next().is_some() {}
                let res = tokio::time::timeout(Duration::from_millis(250), listener.accept()).await;
                let Ok(Ok((stream, peer_addr))) = res else {
                    continue;
                };
                let _ = stream.set_nodelay(true);
                let s = Arc::clone(&shared_accept);
                let acc = tls_acceptor.clone();
                clients.spawn(async move {
                    let _ = handle_tcp_client(stream, peer_addr, acc, s).await;
                });
            }
        });

        let stop_hb = Arc::clone(&shutdown);
        let shared_hb = Arc::clone(&shared);
        let hb_task = tokio::spawn(async move {
            let mut interval =
                tokio::time::interval(Duration::from_millis(REMOTE_SSE_HEARTBEAT_MS));
            while !stop_hb.load(Ordering::Acquire) {
                interval.tick().await;
                if *shared_hb.mode.read() == RemoteServerMode::Full {
                    let _ = shared_hb.sse_tx.send(SseMessage::Event {
                        name: "ping".into(),
                        payload: serde_json::json!({ "t": now_epoch_ms() }),
                    });
                }
            }
        });

        Ok(Self {
            local_addr,
            state: shared,
            shutdown,
            tasks: vec![accept_task, hb_task],
        })
    }

    #[must_use]
    pub fn status(&self) -> (String, RemoteServerMode, usize) {
        (
            self.state.server_name.clone(),
            *self.state.mode.read(),
            self.state.sse_clients.load(Ordering::Acquire),
        )
    }

    /// Rotates PIN, revokes trusted devices & phone streams, and immediately drops active SSE streams.
    pub fn rotate_pin(&self) -> BridgeResult<String> {
        self.state.pairing.clear_pending();
        self.state.pairing.revoke(None);
        self.state.grants.revoke_streams(None);
        let pin = self.state.auth.rotate_pin()?;
        if let Some(handler) = self.state.on_revoke.read().clone() { handler(None); }
        let _ = self.state.sse_tx.send(SseMessage::RevokeAll);
        Ok(pin)
    }

    /// Revokes one trusted device (by ID) or all trusted devices (when `None`), revokes its phone streams,
    /// and immediately closes matching active SSE streams after emitting `event: auth`.
    pub fn revoke_device(&self, id: Option<&str>) {
        self.state.pairing.revoke(id);
        self.state.grants.revoke_streams(id);
        if let Some(handler) = self.state.on_revoke.read().clone() { handler(id.map(str::to_owned)); }
        match id {
            Some(device_id) => {
                let _ = self
                    .state
                    .sse_tx
                    .send(SseMessage::RevokeDevice(device_id.to_string()));
            }
            None => {
                let _ = self.state.sse_tx.send(SseMessage::RevokeAll);
            }
        }
    }

    #[must_use]
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    #[must_use]
    pub fn pin(&self) -> String {
        self.state.auth.pin()
    }

    #[must_use]
    pub fn is_paired(&self)->bool { self.state.auth.is_paired() || !self.state.pairing.trusted_devices().is_empty() }

    #[must_use]
    pub fn server_id(&self) -> String {
        self.state.pairing.server_id()
    }

    #[must_use]
    pub fn tls_fingerprint(&self) -> Option<String> {
        self.state.tls.as_ref().map(|t| t.fingerprint.clone())
    }

    #[must_use]
    pub fn pairing(&self) -> Arc<RemoteDevicePairing> {
        Arc::clone(&self.state.pairing)
    }

    #[must_use]
    pub fn media_grants(&self) -> Arc<MediaStreamGrantStore> {
        Arc::clone(&self.state.grants)
    }

    pub fn set_command_handler(&self, handler: RemoteCommandHandler) {
        *self.state.on_command.write() = Some(handler);
    }

    pub fn set_browse_handler(&self, handler: RemoteBrowseHandler) {
        *self.state.on_browse.write() = Some(handler);
    }

    pub fn set_core_rpc_handler(&self, handler: RemoteCoreRpcHandler) {
        *self.state.on_core_rpc.write() = Some(handler);
    }

    /// A desktop adapter advertises only the original Core methods it can execute.
    /// Standalone server adapters retain their existing capability contract.
    pub fn set_core_capabilities(&self, queries: &[&str], commands: &[&str]) {
        *self.state.core_capabilities.write() = Some(serde_json::json!({"queries":queries,"commands":commands}));
    }

    pub fn set_confirm_device_handler(&self, handler: RemoteConfirmDeviceHandler) {
        *self.state.on_confirm_device.write() = Some(handler);
    }

    /// Retires owner-scoped staged resources when trust is withdrawn, including phone logout.
    pub fn set_revoke_handler(&self, handler: Arc<dyn Fn(Option<String>) + Send + Sync>) {
        *self.state.on_revoke.write() = Some(handler);
    }

    /// Updates playback snapshot and broadcasts `event: state` to subscribed SSE clients.
    pub fn update_snapshot(&self, snapshot: serde_json::Value) {
        *self.state.snapshot.write() = snapshot.clone();
        let _ = self.state.sse_tx.send(SseMessage::Event {
            name: "state".into(),
            payload: snapshot,
        });
    }

    /// Updates Core multi-zone/group state and broadcasts `event: core_state` to subscribed SSE clients.
    pub fn update_core_state(&self, state: serde_json::Value) {
        *self.state.core_state.write() = Some(state.clone());
        let _ = self.state.sse_tx.send(SseMessage::Event {
            name: "core_state".into(),
            payload: state,
        });
    }

    /// Refreshes the original Core event while preserving legacy zone fields.
    pub fn update_core_snapshot(&self, snapshot: serde_json::Value) {
        let mut state = self.state.core_state.write();
        let event = state.get_or_insert_with(|| serde_json::json!({}));
        event["kind"] = "state".into();
        event["epoch"] = snapshot["epoch"].clone();
        event["sequence"] = snapshot["sequence"].clone();
        event["snapshot"] = snapshot;
        let _ = self.state.sse_tx.send(SseMessage::Event {
            name: "core_state".into(),
            payload: event.clone(),
        });
    }

    /// Approves or rejects a pending `approval-v2` mobile device pairing request.
    pub fn decide_pairing(&self, request_id: &str, allow: bool) -> bool {
        self.state.pairing.decide(request_id, allow)
    }

    /// Switches mode between `Full` and `MediaOnly`; demotion revokes remote tokens/SSE cleanly.
    pub fn apply_mode(&self, desired: RemoteServerMode) {
        let mut mode = self.state.mode.write();
        let prev = *mode;
        *mode = desired;
        drop(mode);
        if desired == RemoteServerMode::MediaOnly && prev == RemoteServerMode::Full {
            self.state.auth.revoke_token();
            self.state.grants.revoke_streams(None);
            self.state.pairing.clear_pending();
            if let Some(handler) = self.state.on_revoke.read().clone() { handler(None); }
            let _ = self.state.sse_tx.send(SseMessage::RevokeAll);
        }
    }

    /// Stops listener and background SSE heartbeat cleanly.
    pub async fn shutdown(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        let _ = self.state.sse_tx.send(SseMessage::RevokeAll);
        for task in self.tasks.drain(..) {
            task.abort();
            let _ = task.await;
        }
    }
}

impl Drop for RemoteHttpServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        let _ = self.state.sse_tx.send(SseMessage::RevokeAll);
        for task in self.tasks.drain(..) {
            task.abort();
        }
    }
}

async fn handle_tcp_client(
    stream: TcpStream,
    peer_addr: SocketAddr,
    tls_acceptor: Option<TlsAcceptor>,
    shared: Arc<RemoteServerShared>,
) -> BridgeResult<()> {
    // First-byte peek multiplexes TLS ClientHello (0x16) and HTTP/1.1 on one socket.
    let mut first = [0u8; 1];
    let n = tokio::time::timeout(Duration::from_secs(5), stream.peek(&mut first))
        .await
        .map_err(|_| BridgeError::Timeout("remote peek timeout".into()))??;
    if n == 0 {
        return Ok(());
    }

    let is_tls = first[0] == 0x16;
    if is_tls {
        let Some(acceptor) = tls_acceptor else {
            return Err(BridgeError::Tls(
                "TLS connection attempted without identity".into(),
            ));
        };
        let tls_stream = acceptor
            .accept(stream)
            .await
            .map_err(|e| BridgeError::Tls(format!("remote TLS handshake error: {e}")))?;
        serve_http_connection(tls_stream, peer_addr, true, shared).await
    } else {
        serve_http_connection(stream, peer_addr, false, shared).await
    }
}

async fn serve_http_connection<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    peer_addr: SocketAddr,
    encrypted: bool,
    shared: Arc<RemoteServerShared>,
) -> BridgeResult<()> {
    let res = serve_http_inner(&mut stream, peer_addr, encrypted, shared).await;
    let _ = stream.shutdown().await;
    res
}

fn cors_headers(allowed_origin: Option<&str>) -> Vec<(&'static str, &str)> {
    let mut hdrs = Vec::new();
    if let Some(o) = allowed_origin {
        hdrs.push(("access-control-allow-origin", o));
        hdrs.push((
            "access-control-allow-headers",
            "authorization, content-type, if-match, range",
        ));
        hdrs.push(("access-control-allow-methods", "GET, POST, HEAD, OPTIONS"));
        hdrs.push(("vary", "origin"));
    }
    hdrs
}

fn map_handler_error_to_http(err: BridgeError) -> (u16, serde_json::Value) {
    match err {
        BridgeError::InvalidArgument(msg) => (400, serde_json::json!({ "error": msg })),
        BridgeError::Unauthorized(msg) => {
            let code = if msg.trim().is_empty() {
                "unauthorized"
            } else {
                msg.as_str()
            };
            (401, serde_json::json!({ "error": code }))
        }
        BridgeError::NotFound(msg) => (404, serde_json::json!({ "error": msg })),
        BridgeError::Conflict(msg) => {
            let lower = msg.to_ascii_lowercase();
            let code = if lower.contains("queue") || lower.contains("revision") {
                "queue_changed"
            } else {
                msg.as_str()
            };
            (409, serde_json::json!({ "error": code }))
        }
        BridgeError::RateLimited(code) => (429, serde_json::json!({ "error": code })),
        BridgeError::Timeout(msg) => {
            let code = if msg.trim().is_empty() {
                "request_timeout"
            } else {
                msg.as_str()
            };
            (504, serde_json::json!({ "error": code }))
        }
        other => {
            let msg = other.to_string();
            let lower = msg.to_ascii_lowercase();
            if lower.contains("queue revision mismatch") || lower.contains("queue_changed") {
                (409, serde_json::json!({ "error": "queue_changed" }))
            } else {
                (500, serde_json::json!({ "error": msg }))
            }
        }
    }
}

async fn serve_http_inner<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    peer_addr: SocketAddr,
    encrypted: bool,
    shared: Arc<RemoteServerShared>,
) -> BridgeResult<()> {
    let mut buf = Vec::with_capacity(8192);
    let req = read_http_request(&mut stream, &mut buf).await?;

    // Strict RFC1918 / loopback / link-local / IPv6 ULA filter (`403 lan_only`).
    if !is_private_or_local_ip(peer_addr.ip()) {
        write_json_response_cors(
            &mut stream,
            403,
            &serde_json::json!({ "error": "lan_only" }),
            None,
        )
        .await?;
        return Ok(());
    }

    let host = req
        .headers
        .get("host")
        .map_or_else(|| "127.0.0.1".to_string(), Clone::clone);
    let url = Url::parse(&format!("http://{host}{}", req.path))
        .map_err(|e| BridgeError::Protocol(format!("malformed HTTP target URL: {e}")))?;
    let path = url.path().to_string();
    let method = req.method.to_ascii_uppercase();
    let origin = req.headers.get("origin").cloned();
    let allowed_origin = resolve_allowed_origin(origin.as_deref(), &host);
    let cors = allowed_origin.as_deref();

    if method == "OPTIONS" {
        let hdrs = cors_headers(cors);
        write_http_response(&mut stream, 204, "text/plain", &hdrs, &[]).await?;
        return Ok(());
    }

    // Media-only mode exposes ONLY `/media/{token}`.
    let mode = *shared.mode.read();
    if mode == RemoteServerMode::MediaOnly {
        if (method == "GET" || method == "HEAD") && path.starts_with("/media/") {
            let tok = &path["/media/".len()..];
            return serve_media_route(&mut stream, &method, &req, encrypted, &shared, tok).await;
        }
        write_json_response_cors(
            &mut stream,
            404,
            &serde_json::json!({ "error": "media_only" }),
            cors,
        )
        .await?;
        return Ok(());
    }

    // Static Web Remote App assets (`/`, `/index.html`, `/remote.js`, `/remote.css`)
    if method == "GET" && (path == "/" || path == "/index.html") {
        let mut hdrs = vec![("cache-control", "no-cache")];
        hdrs.extend(cors_headers(cors));
        if let Some(root) = &shared.static_root {
            let file = root.join("index.html");
            if let Ok(bytes) = fs::read(&file) {
                return write_http_response(
                    &mut stream,
                    200,
                    "text/html; charset=utf-8",
                    &hdrs,
                    &bytes,
                )
                .await;
            }
        }
        let body = format!(
            "<!doctype html><html><head><title>{}</title></head><body><h1>{}</h1></body></html>",
            shared.server_name, shared.server_name
        );
        return write_http_response(
            &mut stream,
            200,
            "text/html; charset=utf-8",
            &hdrs,
            body.as_bytes(),
        )
        .await;
    }

    if method == "GET" && path == "/remote.js" {
        let mut hdrs = vec![("cache-control", "no-cache")];
        hdrs.extend(cors_headers(cors));
        if let Some(root) = &shared.static_root {
            let file = root.join("remote.js");
            if let Ok(bytes) = fs::read(&file) {
                return write_http_response(
                    &mut stream,
                    200,
                    "application/javascript; charset=utf-8",
                    &hdrs,
                    &bytes,
                )
                .await;
            }
        }
        return write_json_response_cors(
            &mut stream,
            404,
            &serde_json::json!({ "error": "not_found" }),
            cors,
        )
        .await;
    }

    if method == "GET" && path == "/remote.css" {
        let mut hdrs = vec![("cache-control", "no-cache")];
        hdrs.extend(cors_headers(cors));
        if let Some(root) = &shared.static_root {
            let file = root.join("remote.css");
            if let Ok(bytes) = fs::read(&file) {
                return write_http_response(
                    &mut stream,
                    200,
                    "text/css; charset=utf-8",
                    &hdrs,
                    &bytes,
                )
                .await;
            }
        }
        return write_json_response_cors(
            &mut stream,
            404,
            &serde_json::json!({ "error": "not_found" }),
            cors,
        )
        .await;
    }

    if method == "GET" && path == "/api/status" {
        let pairing_mode = if shared.tls.is_some() {
            "approval-v2"
        } else {
            "approval-v1"
        };
        let has_core_rpc = shared.on_core_rpc.read().is_some();
        let capabilities = if let Some(custom) = shared.core_capabilities.read().clone().filter(|_|has_core_rpc) {
            custom
        } else if has_core_rpc {
            let queries: Vec<&str> = REMOTE_CORE_QUERIES
                .iter()
                .copied()
                .filter(|&q| q != "providers.session" || encrypted)
                .collect();
            serde_json::json!({
                "queries": queries,
                "commands": REMOTE_CORE_COMMANDS,
            })
        } else {
            serde_json::Value::Null
        };
        return write_json_response_cors(
            &mut stream,
            200,
            &serde_json::json!({
                "requiresPairing": true,
                "paired": shared.auth.is_paired() || !shared.pairing.trusted_devices().is_empty(),
                "serverId": shared.pairing.server_id(),
                "serverName": shared.server_name,
                "pairingMode": pairing_mode,
                "tls": shared.tls.is_some(),
                "app": "Twilight Echo",
                "coreBridge": has_core_rpc,
                "protocolVersion": 1,
                "protocolVersions": { "min": 1, "max": 1 },
                "coreBridgeVersion": 1,
                "zones": true,
                "capabilities": capabilities,
            }),
            cors,
        )
        .await;
    }

    if method == "POST" && path == "/api/pair" {
        let json: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
        let pin = json
            .get("pin")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        match shared.auth.pair_with_gen(pin) {
            Ok((token, generation)) => {
                let _ = shared.sse_tx.send(SseMessage::RevokePinExcept(generation));
                return write_json_response_cors(
                    &mut stream,
                    200,
                    &serde_json::json!({ "token": token }),
                    cors,
                )
                .await;
            }
            Err(reason) => {
                return write_json_response_cors(
                    &mut stream,
                    401,
                    &serde_json::json!({ "error": reason }),
                    cors,
                )
                .await;
            }
        }
    }

    if method == "POST" && path == "/api/pair/requests" {
        if origin.is_some() && allowed_origin.is_none() {
            return write_json_response_cors(
                &mut stream,
                403,
                &serde_json::json!({ "error": "origin_not_allowed" }),
                cors,
            )
            .await;
        }
        if shared.tls.is_some() && !encrypted {
            return write_json_response_cors(
                &mut stream,
                403,
                &serde_json::json!({ "error": "tls_required" }),
                cors,
            )
            .await;
        }
        let json: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
        let dev_name = json
            .get("deviceName")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let commitment = if shared.tls.is_some() {
            Some(
                json.get("commitment")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or(""),
            )
        } else {
            None
        };
        match shared
            .pairing
            .create_request(dev_name, &peer_addr.ip().to_string(), commitment)
        {
            Ok(ticket) => {
                let req_id = ticket.request_id.clone();
                write_json_response_cors(&mut stream, 202, &ticket, cors).await?;
                if shared.tls.is_none() {
                    spawn_approval_confirm(&shared, &req_id);
                }
                return Ok(());
            }
            Err(BridgeError::InvalidArgument(code)) => {
                return write_json_response_cors(
                    &mut stream,
                    400,
                    &serde_json::json!({ "error": code }),
                    cors,
                )
                .await;
            }
            Err(BridgeError::RateLimited(code)) => {
                return write_json_response_cors(
                    &mut stream,
                    429,
                    &serde_json::json!({ "error": code }),
                    cors,
                )
                .await;
            }
            Err(err) => {
                return write_json_response_cors(
                    &mut stream,
                    400,
                    &serde_json::json!({ "error": err.to_string() }),
                    cors,
                )
                .await;
            }
        }
    }

    if method == "POST" && path == "/api/pair/reveal" {
        let Some(tls) = &shared.tls else {
            return write_json_response_cors(
                &mut stream,
                404,
                &serde_json::json!({ "error": "not_found" }),
                cors,
            )
            .await;
        };
        if !encrypted {
            return write_json_response_cors(
                &mut stream,
                403,
                &serde_json::json!({ "error": "tls_required" }),
                cors,
            )
            .await;
        }
        let json: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
        let request_id = json
            .get("requestId")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let claim_secret = json
            .get("claimSecret")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let nonce = json
            .get("nonce")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        if request_id.len() > 64 || claim_secret.len() > 128 || nonce.len() > 128 {
            return write_json_response_cors(
                &mut stream,
                404,
                &serde_json::json!({ "error": "pair_request_expired" }),
                cors,
            )
            .await;
        }
        if shared
            .pairing
            .reveal(request_id, claim_secret, nonce, &tls.fingerprint)
            .is_none()
        {
            return write_json_response_cors(
                &mut stream,
                404,
                &serde_json::json!({ "error": "pair_request_expired" }),
                cors,
            )
            .await;
        }
        write_json_response_cors(
            &mut stream,
            200,
            &serde_json::json!({ "state": "pending" }),
            cors,
        )
        .await?;
        spawn_approval_confirm(&shared, request_id);
        return Ok(());
    }

    if method == "POST" && path == "/api/pair/claim" {
        let json: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
        let request_id = json
            .get("requestId")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let claim_secret = json
            .get("claimSecret")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        return match shared.pairing.claim(request_id, claim_secret) {
            Some(claim) => write_json_response_cors(&mut stream, 200, &claim, cors).await,
            None => {
                write_json_response_cors(
                    &mut stream,
                    404,
                    &serde_json::json!({ "error": "pair_request_expired" }),
                    cors,
                )
                .await
            }
        };
    }

    if method == "POST" && path == "/api/pair/cancel" {
        let json: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
        let request_id = json
            .get("requestId")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let claim_secret = json
            .get("claimSecret")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let cancelled = match shared.pairing.claim(request_id, claim_secret) {
            Some(c) if c.state == PairTicketState::Pending => {
                shared.pairing.decide(request_id, false)
            }
            Some(_) => true,
            None => false,
        };
        let status = if cancelled { 200 } else { 404 };
        return write_json_response_cors(
            &mut stream,
            status,
            &serde_json::json!({ "cancelled": cancelled }),
            cors,
        )
        .await;
    }

    if method == "POST" && path == "/api/pair/forget" {
        let bearer = extract_bearer_token(req.headers.get("authorization").map(String::as_str));
        let principal = bearer.and_then(|t| device_principal(&shared, t, encrypted));
        let Some(device_id) = principal else {
            return write_json_response_cors(
                &mut stream,
                401,
                &serde_json::json!({ "error": "unauthorized" }),
                cors,
            )
            .await;
        };
        shared.pairing.revoke(Some(&device_id));
        shared.grants.revoke_streams(Some(&device_id));
        if let Some(handler) = shared.on_revoke.read().clone() { handler(Some(device_id.clone())); }
        let _ = shared.sse_tx.send(SseMessage::RevokeDevice(device_id));
        return write_json_response_cors(
            &mut stream,
            200,
            &serde_json::json!({ "forgotten": true }),
            cors,
        )
        .await;
    }

    if method == "GET" && path == "/api/state" {
        if authorize_request(&shared, &req, &url, encrypted, false).is_none() {
            return write_json_response_cors(
                &mut stream,
                401,
                &serde_json::json!({ "error": "unauthorized" }),
                cors,
            )
            .await;
        }
        let snap = shared.snapshot.read().clone();
        return write_json_response_cors(&mut stream, 200, &snap, cors).await;
    }

    if method == "GET" && (path == "/api/events" || path == "/api/core/events") {
        let Some(principal) = authorize_request(&shared, &req, &url, encrypted, true) else {
            return write_json_response_cors(
                &mut stream,
                401,
                &serde_json::json!({ "error": "unauthorized" }),
                cors,
            )
            .await;
        };
        return serve_sse_stream(&mut stream, &shared, principal, cors).await;
    }

    if method == "GET" && path == "/api/browse" {
        if authorize_request(&shared, &req, &url, encrypted, false).is_none() {
            return write_json_response_cors(
                &mut stream,
                401,
                &serde_json::json!({ "error": "unauthorized" }),
                cors,
            )
            .await;
        }
        let Some(browse) = parse_browse_query(&url) else {
            return write_json_response_cors(
                &mut stream,
                400,
                &serde_json::json!({ "error": "invalid_browse_request" }),
                cors,
            )
            .await;
        };
        let handler = shared.on_browse.read().clone();
        let Some(handler) = handler else {
            return write_json_response_cors(
                &mut stream,
                503,
                &serde_json::json!({ "error": "browse_handler_missing" }),
                cors,
            )
            .await;
        };
        return match handler(browse).await {
            Ok(res) => write_json_response_cors(&mut stream, 200, &res, cors).await,
            Err(err) => {
                let (status, body) = map_handler_error_to_http(err);
                write_json_response_cors(&mut stream, status, &body, cors).await
            }
        };
    }

    if method == "POST" && path == "/api/command" {
        if authorize_request(&shared, &req, &url, encrypted, false).is_none() {
            return write_json_response_cors(
                &mut stream,
                401,
                &serde_json::json!({ "error": "unauthorized" }),
                cors,
            )
            .await;
        }
        if !shared.auth.try_consume_command() {
            return write_json_response_cors(
                &mut stream,
                429,
                &serde_json::json!({ "error": "rate_limited" }),
                cors,
            )
            .await;
        }
        let Ok(cmd) = serde_json::from_slice::<PlayerRemoteCommand>(&req.body) else {
            return write_json_response_cors(
                &mut stream,
                400,
                &serde_json::json!({ "error": "invalid_command" }),
                cors,
            )
            .await;
        };
        let handler = shared.on_command.read().clone();
        let Some(handler) = handler else {
            return write_json_response_cors(
                &mut stream,
                503,
                &serde_json::json!({ "error": "command_handler_missing" }),
                cors,
            )
            .await;
        };
        return match handler(cmd).await {
            Ok(()) => {
                write_json_response_cors(
                    &mut stream,
                    200,
                    &serde_json::json!({ "ok": true }),
                    cors,
                )
                .await
            }
            Err(err) => {
                let (status, body) = map_handler_error_to_http(err);
                write_json_response_cors(&mut stream, status, &body, cors).await
            }
        };
    }

    if method == "POST" && path == "/api/core/rpc" {
        if authorize_request(&shared, &req, &url, encrypted, false).is_none() {
            return write_json_response_cors(
                &mut stream,
                401,
                &serde_json::json!({ "error": "unauthorized" }),
                cors,
            )
            .await;
        }
        let Ok(envelope) = serde_json::from_slice::<serde_json::Value>(&req.body) else {
            return write_json_response_cors(
                &mut stream,
                400,
                &serde_json::json!({ "error": "invalid_core_envelope" }),
                cors,
            )
            .await;
        };
        if !envelope
            .get("requestId")
            .is_some_and(serde_json::Value::is_string)
            || !envelope
                .get("name")
                .is_some_and(serde_json::Value::is_string)
        {
            return write_json_response_cors(
                &mut stream,
                400,
                &serde_json::json!({ "error": "invalid_core_envelope" }),
                cors,
            )
            .await;
        }
        if !shared.auth.try_consume_command() {
            return write_json_response_cors(
                &mut stream,
                429,
                &serde_json::json!({ "error": "rate_limited" }),
                cors,
            )
            .await;
        }
        let handler = shared.on_core_rpc.read().clone();
        let Some(handler) = handler else {
            return write_json_response_cors(
                &mut stream,
                503,
                &serde_json::json!({ "error": "core_rpc_handler_missing" }),
                cors,
            )
            .await;
        };
        let principal = req
            .headers
            .get("authorization")
            .and_then(|h| extract_bearer_token(Some(h)))
            .and_then(|t| device_principal(&shared, t, encrypted));
        return match handler(envelope, principal, encrypted).await {
            Ok(reply) => write_json_response_cors(&mut stream, 200, &reply, cors).await,
            Err(err) => {
                let (status, body) = map_handler_error_to_http(err);
                write_json_response_cors(&mut stream, status, &body, cors).await
            }
        };
    }

    if (method == "GET" || method == "HEAD") && path.starts_with("/media/") {
        let tok = &path["/media/".len()..];
        return serve_media_route(&mut stream, &method, &req, encrypted, &shared, tok).await;
    }

    write_json_response_cors(
        &mut stream,
        404,
        &serde_json::json!({ "error": "not_found" }),
        cors,
    )
    .await
}

fn spawn_approval_confirm(shared: &Arc<RemoteServerShared>, request_id: &str) {
    let confirm = shared.on_confirm_device.read().clone();
    let Some(confirm) = confirm else {
        return;
    };
    let Some(req_item) = shared
        .pairing
        .pending_requests()
        .into_iter()
        .find(|p| p.id == request_id)
    else {
        return;
    };
    let pairing = Arc::clone(&shared.pairing);
    let id = request_id.to_string();
    tokio::spawn(async move {
        let allow = confirm(req_item).await;
        pairing.decide(&id, allow);
    });
}

fn device_principal(shared: &RemoteServerShared, token: &str, encrypted: bool) -> Option<String> {
    if encrypted || shared.tls.is_none() {
        shared.pairing.principal(token)
    } else {
        None
    }
}

fn authorize_request(
    shared: &RemoteServerShared,
    req: &ParsedHttpRequest,
    url: &Url,
    encrypted: bool,
    allow_query_token: bool,
) -> Option<SseClientPrincipal> {
    let auth_hdr = req.headers.get("authorization").map(String::as_str);
    if let Some(tok) = extract_bearer_token(auth_hdr) {
        if let Some(generation) = shared.auth.authorize_token_with_gen(tok) {
            return Some(SseClientPrincipal::PinSession(generation));
        }
        if let Some(dev_id) = device_principal(shared, tok, encrypted) {
            return Some(SseClientPrincipal::Device(dev_id));
        }
    }
    if allow_query_token {
        if let Some((_, v)) = url.query_pairs().find(|(k, _)| k == "token") {
            if let Some(generation) = shared.auth.authorize_token_with_gen(&v) {
                return Some(SseClientPrincipal::PinSession(generation));
            }
            if let Some(dev_id) = device_principal(shared, &v, encrypted) {
                return Some(SseClientPrincipal::Device(dev_id));
            }
        }
    }
    None
}

async fn serve_sse_stream<S: AsyncWrite + Unpin>(
    stream: &mut S,
    shared: &Arc<RemoteServerShared>,
    principal: SseClientPrincipal,
    allowed_origin: Option<&str>,
) -> BridgeResult<()> {
    struct SseGuard<'a>(&'a AtomicUsize);
    impl Drop for SseGuard<'_> {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::AcqRel);
        }
    }
    let prev = shared.sse_clients.fetch_add(1, Ordering::AcqRel);
    if prev >= REMOTE_MAX_SSE_CLIENTS {
        shared.sse_clients.fetch_sub(1, Ordering::AcqRel);
        return write_json_response_cors(
            stream,
            429,
            &serde_json::json!({ "error": "too_many_event_connections" }),
            allowed_origin,
        )
        .await;
    }
    let _guard = SseGuard(&shared.sse_clients);
    let mut rx = shared.sse_tx.subscribe();

    let mut hdr = String::from(
        "HTTP/1.1 200 OK\r\n\
         content-type: text/event-stream; charset=utf-8\r\n\
         cache-control: no-cache, no-transform\r\n\
         connection: keep-alive\r\n",
    );
    for (k, v) in cors_headers(allowed_origin) {
        hdr.push_str(&format!("{k}: {v}\r\n"));
    }
    hdr.push_str("\r\n");
    stream.write_all(hdr.as_bytes()).await?;
    let snap = shared.snapshot.read().clone();
    let initial = format!("event: state\ndata: {}\n\n", serde_json::to_string(&snap)?);
    stream.write_all(initial.as_bytes()).await?;
    let core_state = shared.core_state.read().clone();
    if let Some(core_state) = core_state {
        let core_msg = format!(
            "event: core_state\ndata: {}\n\n",
            serde_json::to_string(&core_state)?
        );
        stream.write_all(core_msg.as_bytes()).await?;
    }
    stream.flush().await?;

    loop {
        match rx.recv().await {
            Ok(SseMessage::Event { name, payload }) => {
                let msg = format!(
                    "event: {name}\ndata: {}\n\n",
                    serde_json::to_string(&payload)?
                );
                if stream.write_all(msg.as_bytes()).await.is_err() || stream.flush().await.is_err()
                {
                    break;
                }
            }
            Ok(SseMessage::RevokeAll) => {
                let _ = stream
                    .write_all(b"event: auth\ndata: {\"paired\":false}\n\n")
                    .await;
                let _ = stream.flush().await;
                break;
            }
            Ok(SseMessage::RevokePinExcept(keep_gen)) => {
                if matches!(principal, SseClientPrincipal::PinSession(g) if g != keep_gen) {
                    let _ = stream
                        .write_all(b"event: auth\ndata: {\"paired\":false}\n\n")
                        .await;
                    let _ = stream.flush().await;
                    break;
                }
            }
            Ok(SseMessage::RevokeDevice(ref target_id)) => {
                if matches!(&principal, SseClientPrincipal::Device(id) if id == target_id) {
                    let _ = stream
                        .write_all(b"event: auth\ndata: {\"paired\":false}\n\n")
                        .await;
                    let _ = stream.flush().await;
                    break;
                }
            }
            Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(broadcast::error::RecvError::Closed) => break,
        }
    }
    Ok(())
}

async fn serve_media_route<S: AsyncWrite + Unpin>(
    stream: &mut S,
    method: &str,
    req: &ParsedHttpRequest,
    encrypted: bool,
    shared: &RemoteServerShared,
    token: &str,
) -> BridgeResult<()> {
    let Some(grant) = shared.grants.resolve(token) else {
        return write_json_response(
            stream,
            404,
            &serde_json::json!({ "error": "media_token_invalid" }),
        )
        .await;
    };

    match grant.target {
        MediaGrantTarget::PhoneStream {
            path,
            principal,
            source_version,
        } => {
            let caller = extract_bearer_token(req.headers.get("authorization").map(String::as_str))
                .and_then(|t| device_principal(shared, t, encrypted))
                .or_else(|| {
                    shared
                        .auth
                        .authorize_bearer(req.headers.get("authorization").map(String::as_str))
                        .then(|| "pin-session".to_string())
                });
            if caller.as_deref() != Some(principal.as_str()) {
                return write_json_response(
                    stream,
                    401,
                    &serde_json::json!({ "error": "unauthorized" }),
                )
                .await;
            }
            let Ok(mut file) = tokio::fs::File::open(&path).await else {
                return write_json_response(
                    stream,
                    404,
                    &serde_json::json!({ "error": "media_missing" }),
                )
                .await;
            };
            let Ok(meta) = file.metadata().await else {
                return write_json_response(
                    stream,
                    404,
                    &serde_json::json!({ "error": "media_missing" }),
                )
                .await;
            };
            if !meta.is_file() || file_source_version(&meta) != source_version {
                return write_json_response(
                    stream,
                    409,
                    &serde_json::json!({ "error": "source_changed" }),
                )
                .await;
            }
            let expected_etag = format!("\"{source_version}\"");
            if req
                .headers
                .get("if-match")
                .is_some_and(|v| v.trim() != expected_etag)
            {
                return write_json_response(
                    stream,
                    412,
                    &serde_json::json!({ "error": "source_changed" }),
                )
                .await;
            }
            if method == "HEAD" {
                let len_s = meta.len().to_string();
                return write_http_response(
                    stream,
                    200,
                    &grant.content_type,
                    &[
                        ("accept-ranges", "bytes"),
                        ("cache-control", "no-store"),
                        ("etag", &expected_etag),
                        ("content-length", &len_s),
                    ],
                    &[],
                )
                .await;
            }
            let Some((start, end)) = req
                .headers
                .get("range")
                .and_then(|r| parse_byte_range(r, meta.len()))
                .filter(|(s, e)| e - s < REMOTE_STREAM_RANGE_BYTES)
            else {
                let cr = format!("bytes */{}", meta.len());
                return write_http_response(
                    stream,
                    416,
                    &grant.content_type,
                    &[("content-range", &cr), ("etag", &expected_etag)],
                    &[],
                )
                .await;
            };
            let len = (end - start + 1) as usize;
            file.seek(SeekFrom::Start(start)).await?;
            let mut slice = vec![0u8; len];
            file.read_exact(&mut slice).await?;
            let after_meta = file.metadata().await?;
            if file_source_version(&after_meta) != source_version {
                return write_json_response(
                    stream,
                    409,
                    &serde_json::json!({ "error": "source_changed" }),
                )
                .await;
            }
            let cr = format!("bytes {start}-{end}/{}", meta.len());
            return write_http_response(
                stream,
                206,
                &grant.content_type,
                &[
                    ("accept-ranges", "bytes"),
                    ("cache-control", "no-store"),
                    ("etag", &expected_etag),
                    ("content-range", &cr),
                ],
                &slice,
            )
            .await;
        }
        MediaGrantTarget::CastReader{reader}=>{
            // Never expose the provider URL or auth headers, including in failure bodies.
            if reader.read_at(0,&mut[]).await.is_err(){return write_http_response(stream,403,"text/plain",&[],b"").await}
            let len=reader.len();let mut start=0;let mut size=len;let mut status=200;let cr;
            let mut fields=vec![("accept-ranges","bytes"),("cache-control","no-store")];
            if let Some(range)=req.headers.get("range"){
                let Some((a,b))=parse_byte_range(range,len)else{let unsat=format!("bytes */{len}");return write_http_response(stream,416,&grant.content_type,&[("content-range",&unsat)],&[]).await};
                start=a;size=b-a+1;status=206;cr=format!("bytes {a}-{b}/{len}");fields.push(("content-range",&cr));
            }
            let count=size.to_string();fields.push(("content-length",&count));write_http_head(stream,status,&grant.content_type,&fields).await?;
            if method!="HEAD"{let mut bytes=vec![0;64*1024];while size>0{
                if shared.grants.resolve(token).is_none(){return Ok(())}
                let max=(size.min(bytes.len()as u64))as usize;let n=reader.read_at(start,&mut bytes[..max]).await?;
                if n==0{break}stream.write_all(&bytes[..n]).await?;start+=n as u64;size-=n as u64;
            }}return Ok(())
        }
        MediaGrantTarget::File { path } => {
            let Ok(mut file) = tokio::fs::File::open(&path).await else {
                return write_json_response(
                    stream,
                    404,
                    &serde_json::json!({ "error": "media_missing" }),
                )
                .await;
            };
            let Ok(meta) = file.metadata().await else {
                return write_json_response(
                    stream,
                    404,
                    &serde_json::json!({ "error": "media_missing" }),
                )
                .await;
            };
            if !meta.is_file() {
                return write_json_response(
                    stream,
                    404,
                    &serde_json::json!({ "error": "media_missing" }),
                )
                .await;
            }
            let total = meta.len();
            if let Some(range_hdr) = req.headers.get("range") {
                let Some((start, end)) = parse_byte_range(range_hdr, total) else {
                    let cr = format!("bytes */{total}");
                    return write_http_response(
                        stream,
                        416,
                        &grant.content_type,
                        &[("content-range", &cr)],
                        &[],
                    )
                    .await;
                };
                let span = end - start + 1;
                let span_s = span.to_string();
                let cr = format!("bytes {start}-{end}/{total}");
                write_http_head(
                    stream,
                    206,
                    &grant.content_type,
                    &[
                        ("accept-ranges", "bytes"),
                        ("cache-control", "no-store"),
                        ("content-range", &cr),
                        ("content-length", &span_s),
                    ],
                )
                .await?;
                if method != "HEAD" {
                    stream_file_range(stream, &mut file, start, span).await?;
                }
                return Ok(());
            }
            let total_s = total.to_string();
            write_http_head(
                stream,
                200,
                &grant.content_type,
                &[
                    ("accept-ranges", "bytes"),
                    ("cache-control", "no-store"),
                    ("content-length", &total_s),
                ],
            )
            .await?;
            if method != "HEAD" {
                stream_file_range(stream, &mut file, 0, total).await?;
            }
            return Ok(());
        }
        MediaGrantTarget::RemoteUrl { url } => cast_proxy::serve(
            stream, &shared.http_proxy_client, method, &url,
            req.headers.get("range").map(String::as_str), &grant.content_type,
            || shared.grants.resolve(token).is_some()
        ).await
    }
}

fn resolve_allowed_origin(origin: Option<&str>, host: &str) -> Option<String> {
    let origin = origin?;
    let parsed = Url::parse(origin).ok()?;
    let o_host = parsed.host_str()?;
    let o_host_port = parsed
        .port()
        .map_or_else(|| o_host.to_string(), |p| format!("{o_host}:{p}"));
    if o_host_port == host || o_host == "localhost" || o_host == "127.0.0.1" {
        Some(origin.to_string())
    } else {
        None
    }
}

fn parse_browse_query(url: &Url) -> Option<RemoteBrowseRequest> {
    let mut view = None;
    let mut offset = 0usize;
    let mut limit = 40usize;
    let mut query = String::new();
    let mut playlist_id = None;
    for (k, v) in url.query_pairs() {
        match k.as_ref() {
            "view" => {
                view = match v.as_ref() {
                    "library" => Some(RemoteBrowseView::Library),
                    "playlists" => Some(RemoteBrowseView::Playlists),
                    "queue" => Some(RemoteBrowseView::Queue),
                    _ => return None,
                }
            }
            "offset" => offset = v.parse().ok()?,
            "limit" => limit = v.parse().ok()?,
            "query" => query = v.into_owned(),
            "playlistId" => playlist_id = Some(v.into_owned()),
            _ => {}
        }
    }
    if limit == 0 || query.len() > 120 {
        return None;
    }
    Some(RemoteBrowseRequest {
        view: view?,
        query,
        offset,
        limit: limit.min(100),
        playlist_id,
    })
}

struct ParsedHttpRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

async fn read_http_request<R: AsyncRead + Unpin>(
    reader: &mut R,
    buf: &mut Vec<u8>,
) -> BridgeResult<ParsedHttpRequest> {
    loop {
        if buf.len() > 16 * 1024 {
            return Err(BridgeError::Protocol("HTTP headers exceed 16 KiB".into()));
        }
        let mut headers_storage = [httparse::EMPTY_HEADER; 48];
        let mut req = httparse::Request::new(&mut headers_storage);
        match req.parse(buf) {
            Ok(httparse::Status::Complete(hdr_end)) => {
                let method = req.method.unwrap_or("GET").to_string();
                let path = req.path.unwrap_or("/").to_string();
                let mut headers = HashMap::new();
                for h in req.headers.iter() {
                    headers.insert(
                        h.name.to_ascii_lowercase(),
                        String::from_utf8_lossy(h.value).into_owned(),
                    );
                }
                let content_length = headers
                    .get("content-length")
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                let max_body = if path.starts_with("/api/core/rpc") {
                    REMOTE_CORE_RPC_BODY_BYTES
                } else {
                    REMOTE_JSON_BODY_MAX_BYTES
                };
                if content_length > max_body {
                    return Err(BridgeError::Protocol("HTTP body_too_large".into()));
                }
                let mut body = buf.split_off(hdr_end);
                while body.len() < content_length {
                    let mut tmp = [0u8; 4096];
                    let n = reader.read(&mut tmp).await?;
                    if n == 0 {
                        break;
                    }
                    body.extend_from_slice(&tmp[..n]);
                }
                body.truncate(content_length);
                return Ok(ParsedHttpRequest {
                    method,
                    path,
                    headers,
                    body,
                });
            }
            Ok(httparse::Status::Partial) => {
                let mut tmp = [0u8; 4096];
                let n = tokio::time::timeout(Duration::from_secs(5), reader.read(&mut tmp))
                    .await
                    .map_err(|_| BridgeError::Timeout("HTTP read timeout".into()))??;
                if n == 0 {
                    return Err(BridgeError::Protocol(
                        "unexpected EOF reading HTTP request".into(),
                    ));
                }
                buf.extend_from_slice(&tmp[..n]);
            }
            Err(e) => {
                return Err(BridgeError::Protocol(format!(
                    "malformed HTTP request: {e}"
                )));
            }
        }
    }
}

async fn write_json_response<W: AsyncWrite + Unpin, T: Serialize>(
    writer: &mut W,
    status: u16,
    value: &T,
) -> BridgeResult<()> {
    write_json_response_cors(writer, status, value, None).await
}

async fn write_json_response_cors<W: AsyncWrite + Unpin, T: Serialize>(
    writer: &mut W,
    status: u16,
    value: &T,
    allowed_origin: Option<&str>,
) -> BridgeResult<()> {
    let bytes = serde_json::to_vec(value)?;
    let mut hdrs = vec![("cache-control", "no-store")];
    hdrs.extend(cors_headers(allowed_origin));
    write_http_response(
        writer,
        status,
        "application/json; charset=utf-8",
        &hdrs,
        &bytes,
    )
    .await
}

async fn write_http_head<W: AsyncWrite + Unpin>(
    writer: &mut W,
    status: u16,
    content_type: &str,
    extra_headers: &[(&str, &str)],
) -> BridgeResult<()> {
    let reason = match status {
        200 => "OK",
        202 => "Accepted",
        204 => "No Content",
        206 => "Partial Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        412 => "Precondition Failed",
        416 => "Range Not Satisfiable",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "Error",
    };
    let mut header = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         content-type: {content_type}\r\n\
         connection: close\r\n"
    );
    for (k, v) in extra_headers {
        header.push_str(&format!("{k}: {v}\r\n"));
    }
    header.push_str("\r\n");
    writer.write_all(header.as_bytes()).await?;
    writer.flush().await?;
    Ok(())
}

async fn write_http_response<W: AsyncWrite + Unpin>(
    writer: &mut W,
    status: u16,
    content_type: &str,
    extra_headers: &[(&str, &str)],
    body: &[u8],
) -> BridgeResult<()> {
    let has_len = extra_headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("content-length"));
    let len_str = body.len().to_string();
    let mut headers = extra_headers.to_vec();
    if !has_len && status != 204 {
        headers.push(("content-length", &len_str));
    }
    write_http_head(writer, status, content_type, &headers).await?;
    if !body.is_empty() {
        writer.write_all(body).await?;
        writer.flush().await?;
    }
    Ok(())
}

/// Streams exactly `len` bytes starting at `start` using a fixed 64 KiB buffer (never buffers whole files).
async fn stream_file_range<W: AsyncWrite + Unpin>(
    writer: &mut W,
    file: &mut tokio::fs::File,
    start: u64,
    len: u64,
) -> BridgeResult<()> {
    file.seek(SeekFrom::Start(start)).await?;
    let mut remaining = len;
    // This future is nested in the shared HTTP router, including RPC requests.
    // Keep the bounded transfer buffer off that router's async polling stack.
    let mut chunk = vec![0u8; 64 * 1024];
    while remaining > 0 {
        let want = (remaining as usize).min(chunk.len());
        let n = file.read(&mut chunk[..want]).await?;
        if n == 0 {
            return Err(BridgeError::Io(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "media file truncated during streaming",
            )));
        }
        writer.write_all(&chunk[..n]).await?;
        remaining -= n as u64;
    }
    writer.flush().await?;
    Ok(())
}

/// How often a discovery responder checks whether it should stop.
const DISCOVERY_POLL: Duration = Duration::from_millis(250);
/// RFC 6762 allows a record to be multicast once per second, however many hosts ask for it.
const DISCOVERY_ANSWER_INTERVAL: Duration = Duration::from_secs(1);

/// Multicasts `response` to `group` when a query on `socket` asks for it, until told to stop.
///
/// The announcement is expected to have been sent already. Queries that arrive while an answer
/// is waiting to be sent share it.
fn answer_discovery_queries(
    socket: &UdpSocket,
    group: SocketAddr,
    server_id: &str,
    response: &[u8],
    stop: &AtomicBool,
) {
    let mut buf = [0u8; 2048];
    let mut last_sent = Instant::now();
    let mut due: Option<Instant> = None;
    while !stop.load(Ordering::Acquire) {
        let now = Instant::now();
        if due.is_some_and(|at| at <= now) {
            let _ = socket.send_to(response, group);
            last_sent = now;
            due = None;
        }
        // A zero timeout is an error.
        let wait = due
            .map_or(DISCOVERY_POLL, |at| at.duration_since(now))
            .clamp(Duration::from_millis(1), DISCOVERY_POLL);
        let _ = socket.set_read_timeout(Some(wait));
        if let Ok((len, _)) = socket.recv_from(&mut buf)
            && due.is_none()
            && is_twilight_core_mdns_query(&buf[..len], server_id)
        {
            // Hosts answering the same query spread out over 20-120 ms.
            let mut jitter = [0u8; 1];
            let _ = getrandom::fill(&mut jitter);
            let delay = Duration::from_millis(20 + u64::from(jitter[0]) % 101);
            due = Some((Instant::now() + delay).max(last_sent + DISCOVERY_ANSWER_INTERVAL));
        }
    }
}

/// Pure-Rust UDP multicast responder advertising `_twilight-core._tcp.local` on LAN.
pub struct CoreDiscoveryAdvertiser {
    shutdown: Arc<AtomicBool>,
    task: Option<JoinHandle<()>>,
}

impl CoreDiscoveryAdvertiser {
    /// Starts responding to `_twilight-core._tcp.local` PTR queries and sends an initial multicast announce.
    pub fn start(
        server_id: String,
        display_name: String,
        port: u16,
        pairing_mode: String,
        advertised_ipv4: Ipv4Addr,
    ) -> BridgeResult<Self> {
        let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        sock.set_reuse_address(true)?;
        sock.bind(&SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 5353).into())
            .or_else(|_| {
                sock.bind(&SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0).into())
            })?;
        let _ = sock.join_multicast_v4(&Ipv4Addr::new(224, 0, 0, 251), &Ipv4Addr::UNSPECIFIED);
        let std_sock: UdpSocket = sock.into();

        let response = build_twilight_core_mdns_response(
            &server_id,
            &display_name,
            port,
            &pairing_mode,
            advertised_ipv4,
        );
        let _ = std_sock.send_to(&response, MDNS_MULTICAST_ADDR);

        let shutdown = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&shutdown);
        let task = tokio::task::spawn_blocking(move || {
            answer_discovery_queries(
                &std_sock,
                MDNS_MULTICAST_ADDR,
                &server_id,
                &response,
                &stop_bg,
            );
        });

        Ok(Self {
            shutdown,
            task: Some(task),
        })
    }

    pub fn stop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        if let Some(t) = self.task.take() {
            t.abort();
        }
    }
}

impl Drop for CoreDiscoveryAdvertiser {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Checks whether a set of TXT key-value attributes contains valid `_twilight-core._tcp.local` keys.
#[must_use]
pub fn validate_core_discovery_txt(txt: &HashSet<&str>) -> bool {
    ["id", "name", "v", "bridge", "pair"]
        .iter()
        .all(|k| txt.contains(k))
}

/// Sends a fingerprint-pinned HTTPS/1.1 JSON request to a dual-protocol [`RemoteHttpServer`].
pub async fn tls_json_call(
    addr: SocketAddr,
    fingerprint_sha256: &str,
    method: &str,
    path: &str,
    bearer_token: Option<&str>,
    json_body: Option<&serde_json::Value>,
) -> BridgeResult<(u16, serde_json::Value)> {
    let cfg = crate::tls::pinned_client_config(fingerprint_sha256)?;
    let connector = tokio_rustls::TlsConnector::from(cfg);
    let tcp = TcpStream::connect(addr).await?;
    let sni = rustls_pki_types::ServerName::try_from("localhost")
        .map_err(|e| BridgeError::Tls(format!("invalid TLS SNI: {e}")))?;
    let mut tls = connector
        .connect(sni, tcp)
        .await
        .map_err(|e| BridgeError::Tls(format!("TLS connect failed: {e}")))?;
    let payload = match json_body {
        Some(v) => serde_json::to_vec(v)?,
        None => Vec::new(),
    };
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n",
        addr.port()
    );
    if let Some(tok) = bearer_token {
        req.push_str(&format!("Authorization: Bearer {tok}\r\n"));
    }
    if json_body.is_some() {
        req.push_str("Content-Type: application/json\r\n");
    }
    req.push_str(&format!("Content-Length: {}\r\n\r\n", payload.len()));
    tls.write_all(req.as_bytes()).await?;
    if !payload.is_empty() {
        tls.write_all(&payload).await?;
    }
    tls.flush().await?;

    let mut raw = Vec::new();
    let _ = tls.read_to_end(&mut raw).await;
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .unwrap_or(raw.len());
    let hdr_text = String::from_utf8_lossy(&raw[..split]);
    let status = hdr_text
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let body_slice = if split + 4 <= raw.len() {
        &raw[split + 4..]
    } else {
        &[]
    };
    let parsed = serde_json::from_slice(body_slice).unwrap_or(serde_json::Value::Null);
    Ok((status, parsed))
}

#[cfg(test)]
mod m5b_remote_tests {
    use super::*;
    use crate::tls::{pinned_client_config, remote_pairing_code};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn phone_media_preserves_original_chunk_and_ticket_lifetime() {
        assert_eq!(REMOTE_STREAM_RANGE_BYTES, 256 * 1024);
        let grants = MediaStreamGrantStore::default();
        let before = now_epoch_ms();
        let phone = grants.issue_phone_stream("fixture.flac", "phone".into(), "version".into(), None).unwrap();
        let cast = grants.issue_file("fixture.flac", None, None).unwrap();
        let phone = grants.resolve(&phone).unwrap();
        let cast = grants.resolve(&cast).unwrap();
        assert!((before + 900_000..=now_epoch_ms() + 900_000).contains(&phone.expires_at));
        assert!(cast.expires_at > phone.expires_at);
        let short = MediaStreamGrantStore::new(1000);
        let token = short.issue_phone_stream("fixture.flac", "phone".into(), "version".into(), None).unwrap();
        assert!(short.resolve(&token).unwrap().expires_at <= now_epoch_ms()+1000);
    }

    const SERVER_ID: &str = "12345678-90ab-cdef-1234-567890abcdef";

    fn discovery_response() -> Vec<u8> {
        build_twilight_core_mdns_response(
            SERVER_ID,
            "Desk",
            9443,
            "approval-v2",
            Ipv4Addr::new(192, 168, 1, 50),
        )
    }

    #[test]
    fn discovery_answers_only_questions_about_its_own_records() {
        let query = |name: &str, qtype: u8, qclass_hi: u8| {
            let mut packet = crate::cast::build_mdns_ptr_query(name);
            let tail = packet.len() - 4;
            packet[tail + 1] = qtype;
            packet[tail + 2] = qclass_hi;
            packet
        };
        let asks = |packet: &[u8]| is_twilight_core_mdns_query(packet, SERVER_ID);
        let service = "_twilight-core._tcp.local";
        let instance = "Twilight 12345678._twilight-core._tcp.local";
        let host = format!("twilight-{SERVER_ID}.local");

        assert!(asks(&query(service, 12, 0)));
        assert!(asks(&query("_Twilight-Core._TCP.local", 12, 0)));
        assert!(asks(&query(service, 255, 0)));
        assert!(asks(&query(service, 12, 0x80)), "unicast replies are only a preference");
        assert!(asks(&query(instance, 33, 0)));
        assert!(asks(&query(instance, 16, 0)));
        assert!(asks(&query(&host, 1, 0)));

        assert!(!asks(&discovery_response()));
        assert!(!asks(&query("_googlecast._tcp.local", 12, 0)));
        assert!(!asks(&query("Twilight 87654321._twilight-core._tcp.local", 33, 0)));
        assert!(!asks(&query(service, 28, 0)));

        // Another host browsing for something else can list this service as a known answer.
        let mut known_answer = query("_googlecast._tcp.local", 12, 0);
        known_answer[7] = 1;
        known_answer.extend_from_slice(&discovery_response()[12..]);
        assert!(!asks(&known_answer));

        // The question after an unrelated one still counts.
        let mut second = query("_googlecast._tcp.local", 12, 0);
        second[5] = 2;
        second.extend_from_slice(&query(service, 12, 0)[12..]);
        assert!(asks(&second));

        let complete = query(service, 12, 0);
        for len in 0..complete.len() {
            assert!(!asks(&complete[..len]), "truncated to {len} bytes");
        }
    }

    #[test]
    fn discovery_does_not_answer_its_own_multicasts() {
        let responder = UdpSocket::bind("127.0.0.1:0").unwrap();
        let responder_addr = responder.local_addr().unwrap();
        // Stands in for the multicast group, which returns every packet to its sender.
        let group = UdpSocket::bind("127.0.0.1:0").unwrap();
        let group_addr = group.local_addr().unwrap();
        group.set_read_timeout(Some(Duration::from_millis(100))).unwrap();

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let started = Instant::now();
        let thread = std::thread::spawn(move || {
            answer_discovery_queries(
                &responder,
                group_addr,
                SERVER_ID,
                &discovery_response(),
                &stop_bg,
            );
        });

        let query = crate::cast::build_mdns_ptr_query("_twilight-core._tcp.local");
        for _ in 0..20 {
            group.send_to(&query, responder_addr).unwrap();
        }
        let mut answers = Vec::new();
        let mut buf = [0u8; 2048];
        while started.elapsed() < Duration::from_millis(3500) {
            if let Ok((len, _)) = group.recv_from(&mut buf) {
                answers.push(started.elapsed());
                assert_eq!(buf[..len], discovery_response());
                group.send_to(&buf[..len], responder_addr).unwrap();
            }
        }
        stop.store(true, Ordering::Release);
        thread.join().unwrap();

        // One answer for all the queries, a second after the announcement.
        assert_eq!(answers.len(), 1, "{answers:?}");
        assert!(answers[0] >= Duration::from_millis(950), "{answers:?}");
    }

    async fn read_sse_until(stream: &mut (impl AsyncRead + Unpin), needle: &str) -> String {
        let mut out = String::new();
        let mut buf = [0u8; 1024];
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while tokio::time::Instant::now() < deadline {
            let res = tokio::time::timeout(Duration::from_millis(300), stream.read(&mut buf)).await;
            match res {
                Ok(Ok(0)) => break,
                Ok(Ok(n)) => {
                    out.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if out.contains(needle) {
                        return out;
                    }
                }
                _ => {}
            }
        }
        out
    }

    async fn wait_sse_eof(stream: &mut (impl AsyncRead + Unpin)) -> (String, bool) {
        let mut out = String::new();
        let mut buf = [0u8; 1024];
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while tokio::time::Instant::now() < deadline {
            match tokio::time::timeout(Duration::from_millis(250), stream.read(&mut buf)).await {
                Ok(Ok(0)) => return (out, true),
                Ok(Ok(n)) => out.push_str(&String::from_utf8_lossy(&buf[..n])),
                Ok(Err(_)) => return (out, true),
                Err(_) => {}
            }
        }
        (out, false)
    }

    async fn tls_post_json(
        port: u16,
        fp: &str,
        path: &str,
        bearer: Option<&str>,
        body: &serde_json::Value,
    ) -> (u16, serde_json::Value) {
        let cfg = pinned_client_config(fp).unwrap();
        let connector = tokio_rustls::TlsConnector::from(cfg);
        let tcp = TcpStream::connect(format!("127.0.0.1:{port}"))
            .await
            .unwrap();
        let sni = rustls_pki_types::ServerName::try_from("localhost").unwrap();
        let mut tls = connector.connect(sni, tcp).await.unwrap();
        let payload = serde_json::to_vec(body).unwrap();
        let mut req = format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
            payload.len()
        );
        if let Some(tok) = bearer {
            req.push_str(&format!("Authorization: Bearer {tok}\r\n"));
        }
        req.push_str("\r\n");
        tls.write_all(req.as_bytes()).await.unwrap();
        tls.write_all(&payload).await.unwrap();
        tls.flush().await.unwrap();
        let mut raw = Vec::new();
        let _ = tls.read_to_end(&mut raw).await;
        let text = String::from_utf8_lossy(&raw);
        let status = text
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(0);
        let body_str = text.split("\r\n\r\n").nth(1).unwrap_or("{}");
        let val = serde_json::from_str(body_str).unwrap_or_default();
        (status, val)
    }

    #[tokio::test]
    async fn m5b_static_assets_cors_status_errors_and_query_token_scope() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("index.html"), "<html>remote-web</html>").unwrap();
        fs::write(tmp.path().join("remote.js"), "console.log('ok');").unwrap();
        fs::write(tmp.path().join("remote.css"), "body{color:#fff;}").unwrap();

        let mut server = RemoteHttpServer::start(RemoteHttpServerConfig {
            bind_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            server_name: "M5b Remote".into(),
            mode: RemoteServerMode::Full,
            tls: None,
            trust_store_path: Some(tmp.path().join("trust.json")),
            static_root: Some(tmp.path().to_path_buf()),
            initial_pin: Some("654321".into()),
        })
        .await
        .unwrap();

        server.set_command_handler(Arc::new(|cmd| {
            Box::pin(async move {
                match cmd {
                    PlayerRemoteCommand::JumpQueue { .. } => {
                        Err(BridgeError::Conflict("queue revision mismatch".into()))
                    }
                    PlayerRemoteCommand::PlayTrack { id } if id == "missing" => {
                        Err(BridgeError::NotFound("track_not_found".into()))
                    }
                    _ => Ok(()),
                }
            })
        }));
        server.set_browse_handler(Arc::new(|req| {
            Box::pin(async move {
                if req.playlist_id.as_deref() == Some("missing") {
                    Err(BridgeError::NotFound("playlist_not_found".into()))
                } else {
                    Ok(serde_json::json!({ "offset": 0, "limit": 40, "total": 0, "items": [] }))
                }
            })
        }));
        server.set_core_rpc_handler(Arc::new(|env, _, _| {
            Box::pin(async move {
                if env["name"] == "boom" {
                    Err(BridgeError::InvalidArgument("bad_rpc_arg".into()))
                } else {
                    Ok(serde_json::json!({ "ok": true, "requestId": env["requestId"], "result": {} }))
                }
            })
        }));

        let port = server.local_addr().port();
        let base = format!("http://127.0.0.1:{port}");
        let client = reqwest::Client::new();
        let origin = format!("http://127.0.0.1:{port}");

        // 1. Static assets served with proper content-types, cache-control, and CORS
        for (path, expected_ct, expected_body) in [
            ("/", "text/html; charset=utf-8", "<html>remote-web</html>"),
            (
                "/index.html",
                "text/html; charset=utf-8",
                "<html>remote-web</html>",
            ),
            (
                "/remote.js",
                "application/javascript; charset=utf-8",
                "console.log('ok');",
            ),
            (
                "/remote.css",
                "text/css; charset=utf-8",
                "body{color:#fff;}",
            ),
        ] {
            let resp = client
                .get(format!("{base}{path}"))
                .header("origin", &origin)
                .send()
                .await
                .unwrap();
            assert_eq!(resp.status().as_u16(), 200, "path={path}");
            assert_eq!(
                resp.headers()
                    .get("content-type")
                    .and_then(|v| v.to_str().ok()),
                Some(expected_ct)
            );
            assert_eq!(
                resp.headers()
                    .get("cache-control")
                    .and_then(|v| v.to_str().ok()),
                Some("no-cache")
            );
            assert_eq!(
                resp.headers()
                    .get("access-control-allow-origin")
                    .and_then(|v| v.to_str().ok()),
                Some(origin.as_str())
            );
            assert_eq!(
                resp.headers().get("vary").and_then(|v| v.to_str().ok()),
                Some("origin")
            );
            assert_eq!(resp.text().await.unwrap(), expected_body);
        }

        // 2. /api/status completeness + CORS
        let status_resp = client
            .get(format!("{base}/api/status"))
            .header("origin", &origin)
            .send()
            .await
            .unwrap();
        assert_eq!(
            status_resp
                .headers()
                .get("access-control-allow-origin")
                .and_then(|v| v.to_str().ok()),
            Some(origin.as_str())
        );
        let status_json: serde_json::Value = status_resp.json().await.unwrap();
        assert_eq!(status_json["protocolVersion"], 1);
        assert_eq!(status_json["protocolVersions"]["min"], 1);
        assert_eq!(status_json["protocolVersions"]["max"], 1);
        assert_eq!(status_json["coreBridgeVersion"], 1);
        assert_eq!(status_json["zones"], true);
        assert!(status_json["capabilities"]["queries"].is_array());
        assert!(status_json["capabilities"]["commands"].is_array());

        // 3. Pair & check ?token= restriction (allowed ONLY on SSE, blocked on /api/state, /api/browse, /api/command, /api/core/rpc)
        let pair_json: serde_json::Value = client
            .post(format!("{base}/api/pair"))
            .json(&serde_json::json!({ "pin": "654321" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let token = pair_json["token"].as_str().unwrap().to_string();

        let state_q = client
            .get(format!("{base}/api/state?token={token}"))
            .send()
            .await
            .unwrap();
        assert_eq!(state_q.status().as_u16(), 401);
        let browse_q = client
            .get(format!("{base}/api/browse?view=library&token={token}"))
            .send()
            .await
            .unwrap();
        assert_eq!(browse_q.status().as_u16(), 401);

        // 4. Structured HTTP JSON errors (never dropped connections)
        let cas_err = client
            .post(format!("{base}/api/command"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "action": "jumpQueue", "index": 0, "revision": 99 }))
            .send()
            .await
            .unwrap();
        assert_eq!(cas_err.status().as_u16(), 409);
        assert_eq!(
            cas_err.json::<serde_json::Value>().await.unwrap()["error"],
            "queue_changed"
        );

        let nf_cmd = client
            .post(format!("{base}/api/command"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "action": "playTrack", "id": "missing" }))
            .send()
            .await
            .unwrap();
        assert_eq!(nf_cmd.status().as_u16(), 404);
        assert_eq!(
            nf_cmd.json::<serde_json::Value>().await.unwrap()["error"],
            "track_not_found"
        );

        let nf_browse = client
            .get(format!("{base}/api/browse?view=playlists&playlistId=missing"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(nf_browse.status().as_u16(), 404);
        assert_eq!(
            nf_browse.json::<serde_json::Value>().await.unwrap()["error"],
            "playlist_not_found"
        );

        let bad_rpc = client
            .post(format!("{base}/api/core/rpc"))
            .bearer_auth(&token)
            .json(&serde_json::json!({ "requestId": "r1", "name": "boom" }))
            .send()
            .await
            .unwrap();
        assert_eq!(bad_rpc.status().as_u16(), 400);
        assert_eq!(
            bad_rpc.json::<serde_json::Value>().await.unwrap()["error"],
            "bad_rpc_arg"
        );

        // 5. PIN brute-force rate limit returns exact "too_many_pair_attempts"
        for _ in 0..7 {
            let _ = client
                .post(format!("{base}/api/pair"))
                .json(&serde_json::json!({ "pin": "000000" }))
                .send()
                .await
                .unwrap();
        }
        let locked = client
            .post(format!("{base}/api/pair"))
            .json(&serde_json::json!({ "pin": "654321" }))
            .send()
            .await
            .unwrap();
        assert_eq!(locked.status().as_u16(), 401);
        assert_eq!(
            locked.json::<serde_json::Value>().await.unwrap()["error"],
            "too_many_pair_attempts"
        );

        server.shutdown().await;
    }

    #[tokio::test]
    async fn m5b_sse_core_state_tls_device_token_and_immediate_revocation_drops() {
        let tmp = tempfile::tempdir().unwrap();
        let identity = RemoteTlsIdentity::generate("M5b SSE Test").unwrap();
        let fp = identity.fingerprint.clone();

        let mut server = RemoteHttpServer::start(RemoteHttpServerConfig {
            bind_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            server_name: "M5b SSE".into(),
            mode: RemoteServerMode::Full,
            tls: Some(identity),
            trust_store_path: Some(tmp.path().join("trust.json")),
            static_root: None,
            initial_pin: Some("112233".into()),
        })
        .await
        .unwrap();

        server.update_core_state(serde_json::json!({ "zones": 1, "groups": 0 }));
        let port = server.local_addr().port();
        let base = format!("http://127.0.0.1:{port}");
        let client = reqwest::Client::new();

        // 1. Browser PIN SSE receives state + core_state + CORS, and drops when new /api/pair replaces token
        let p1: serde_json::Value = client
            .post(format!("{base}/api/pair"))
            .json(&serde_json::json!({ "pin": "112233" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let tok1 = p1["token"].as_str().unwrap().to_string();

        let mut sse1 = TcpStream::connect(format!("127.0.0.1:{port}"))
            .await
            .unwrap();
        let req1 = format!(
            "GET /api/events?token={tok1} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\n\r\n"
        );
        sse1.write_all(req1.as_bytes()).await.unwrap();
        let init1 = read_sse_until(&mut sse1, "event: core_state").await;
        assert!(init1.contains("access-control-allow-origin: http://127.0.0.1:"));
        assert!(init1.contains("event: state"));
        assert!(init1.contains("event: core_state"));

        // Re-pair with PIN -> replaces browser token and immediately closes sse1 with event: auth
        let p2: serde_json::Value = client
            .post(format!("{base}/api/pair"))
            .json(&serde_json::json!({ "pin": "112233" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let tok2 = p2["token"].as_str().unwrap().to_string();
        assert_ne!(tok1, tok2);
        let (tail1, closed1) = wait_sse_eof(&mut sse1).await;
        assert!(tail1.contains("event: auth"), "tail1={tail1}");
        assert!(tail1.contains("\"paired\":false"), "tail1={tail1}");
        assert!(closed1, "old PIN SSE stream must close immediately");

        // 2. TLS approval-v2 commit-reveal pairing -> SSE with ?token=<device_token> -> revoke_device closes SSE!
        let nonce_a = "nonce-device-a-123456";
        let commit_a = URL_SAFE_NO_PAD.encode(Sha256::digest(nonce_a.as_bytes()));
        let (st_req, ticket_a) = tls_post_json(
            port,
            &fp,
            "/api/pair/requests",
            None,
            &serde_json::json!({ "deviceName": "Phone A", "commitment": commit_a }),
        )
        .await;
        assert_eq!(st_req, 202);
        let req_id_a = ticket_a["requestId"].as_str().unwrap().to_string();
        let secret_a = ticket_a["claimSecret"].as_str().unwrap().to_string();
        let srv_nonce_a = ticket_a["serverNonce"].as_str().unwrap().to_string();
        let code_a = remote_pairing_code(&fp, nonce_a, &srv_nonce_a);
        let (st_rev, _) = tls_post_json(
            port,
            &fp,
            "/api/pair/reveal",
            None,
            &serde_json::json!({
                "requestId": req_id_a,
                "claimSecret": secret_a,
                "nonce": nonce_a
            }),
        )
        .await;
        assert_eq!(st_rev, 200);
        assert_eq!(
            server.pairing().pending_requests()[0]
                .verification_code
                .as_deref(),
            Some(code_a.as_str())
        );
        assert!(server.decide_pairing(&req_id_a, true));
        let (st_cl, claim_a) = tls_post_json(
            port,
            &fp,
            "/api/pair/claim",
            None,
            &serde_json::json!({ "requestId": req_id_a, "claimSecret": secret_a }),
        )
        .await;
        assert_eq!(st_cl, 200);
        let dev_tok_a = claim_a["token"].as_str().unwrap().to_string();

        // Connect TLS SSE using ?token=<dev_tok_a>
        let cfg = pinned_client_config(&fp).unwrap();
        let connector = tokio_rustls::TlsConnector::from(cfg);
        let tcp_tls = TcpStream::connect(format!("127.0.0.1:{port}"))
            .await
            .unwrap();
        let sni = rustls_pki_types::ServerName::try_from("localhost").unwrap();
        let mut sse_dev = connector.connect(sni, tcp_tls).await.unwrap();
        let req_dev = format!(
            "GET /api/core/events?token={dev_tok_a} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"
        );
        sse_dev.write_all(req_dev.as_bytes()).await.unwrap();
        let init_dev = read_sse_until(&mut sse_dev, "event: core_state").await;
        assert!(init_dev.contains("200 OK"), "init_dev={init_dev}");
        assert!(init_dev.contains("event: core_state"));

        // Also open PIN SSE for tok2 to verify revoke_device only drops Device A, NOT PIN session!
        let mut sse2 = TcpStream::connect(format!("127.0.0.1:{port}"))
            .await
            .unwrap();
        let req2 =
            format!("GET /api/events?token={tok2} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n");
        sse2.write_all(req2.as_bytes()).await.unwrap();
        let _ = read_sse_until(&mut sse2, "event: state").await;

        // Revoke Device A -> sse_dev drops immediately with event: auth
        server.revoke_device(Some(&req_id_a));
        let (tail_dev, closed_dev) = wait_sse_eof(&mut sse_dev).await;
        assert!(tail_dev.contains("event: auth"), "tail_dev={tail_dev}");
        assert!(closed_dev, "revoked device SSE must close immediately");
        assert!(server.pairing().trusted_devices().is_empty());

        // Now pair Device B and verify rotate_pin revokes Device B AND closes sse2!
        let nonce_b = "nonce-device-b-654321";
        let commit_b = URL_SAFE_NO_PAD.encode(Sha256::digest(nonce_b.as_bytes()));
        let (_, ticket_b) = tls_post_json(
            port,
            &fp,
            "/api/pair/requests",
            None,
            &serde_json::json!({ "deviceName": "Phone B", "commitment": commit_b }),
        )
        .await;
        let req_id_b = ticket_b["requestId"].as_str().unwrap().to_string();
        let secret_b = ticket_b["claimSecret"].as_str().unwrap().to_string();
        let _ = tls_post_json(
            port,
            &fp,
            "/api/pair/reveal",
            None,
            &serde_json::json!({
                "requestId": req_id_b,
                "claimSecret": secret_b,
                "nonce": nonce_b
            }),
        )
        .await;
        assert!(server.decide_pairing(&req_id_b, true));
        assert_eq!(server.pairing().trusted_devices().len(), 1);

        let _new_pin = server.rotate_pin().unwrap();
        assert!(
            server.pairing().trusted_devices().is_empty(),
            "rotate_pin must also revoke all trusted devices"
        );
        let (tail2, closed2) = wait_sse_eof(&mut sse2).await;
        assert!(tail2.contains("event: auth"), "tail2={tail2}");
        assert!(closed2, "rotate_pin must immediately close active SSE streams");

        server.shutdown().await;
    }
}

#[path="cast_proxy.rs"]
mod cast_proxy;
