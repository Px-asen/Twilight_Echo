//! Discord Rich Presence IPC client (`\\?\pipe\discord-ipc-0..9`).
//!
//! Implements the binary Discord IPC framing protocol `[u32_le opcode][u32_le len][json]` with
//! `ActivityType::Listening` (`type = 2`), album/artist/timestamps metadata, non-blocking clear/update
//! state, active pipe disconnect detection, and `15s` (disconnect) / `30s` (connect failure)
//! background reconnect supervision matching `src/main/integrations/discord.ts`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadHalf, WriteHalf};
#[cfg(windows)]
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};
#[cfg(unix)]
use tokio::net::UnixStream as NamedPipeClient;
use tokio::sync::{Mutex as AsyncMutex, Notify};

use crate::error::{Win32Error, Win32Result};
use crate::locale::active_locale;

pub const DISCORD_CLIENT_ID: &str = "1390521943809896488";
pub const DISCORD_RECONNECT_AFTER_DISCONNECT_MS: u64 = 15_000;
pub const DISCORD_RECONNECT_AFTER_FAILURE_MS: u64 = 30_000;
pub const DISCORD_MAX_FRAME_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum DiscordOpcode {
    Handshake = 0,
    Frame = 1,
    Close = 2,
    Ping = 3,
    Pong = 4,
}

impl DiscordOpcode {
    pub fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(Self::Handshake),
            1 => Some(Self::Frame),
            2 => Some(Self::Close),
            3 => Some(Self::Ping),
            4 => Some(Self::Pong),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordActivityData {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub playing: bool,
    pub start_time_ms: Option<i64>,
    pub end_time_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordRpcStatus {
    pub enabled: bool,
    pub connected: bool,
    pub last_error: Option<String>,
}

/// Encodes a Discord IPC frame as `[u32_le opcode][u32_le len][utf8_json]`.
pub fn encode_discord_frame(opcode: DiscordOpcode, payload: &Value) -> Win32Result<Vec<u8>> {
    let json_bytes = serde_json::to_vec(payload)?;
    if json_bytes.len() > DISCORD_MAX_FRAME_BYTES {
        return Err(Win32Error::InvalidArgument(
            "Discord IPC frame exceeds 1 MiB".into(),
        ));
    }
    let mut out = Vec::with_capacity(8 + json_bytes.len());
    out.extend_from_slice(&(opcode as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&json_bytes);
    Ok(out)
}

/// Reads a single Discord IPC frame `[u32_le opcode][u32_le len][json]` from an async stream.
pub async fn read_discord_frame<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> Win32Result<(DiscordOpcode, Value)> {
    let mut header = [0u8; 8];
    reader.read_exact(&mut header).await?;
    let op_raw = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    let opcode = DiscordOpcode::from_raw(op_raw)
        .ok_or_else(|| Win32Error::Message(format!("unexpected Discord IPC opcode: {op_raw}")))?;
    if len > DISCORD_MAX_FRAME_BYTES {
        return Err(Win32Error::Message(format!(
            "Discord IPC frame too large: {len} bytes"
        )));
    }
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body).await?;
    let val: Value = serde_json::from_slice(&body)?;
    Ok((opcode, val))
}

/// Writes a single Discord IPC frame to an async stream.
pub async fn write_discord_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    opcode: DiscordOpcode,
    payload: &Value,
) -> Win32Result<()> {
    let encoded = encode_discord_frame(opcode, payload)?;
    writer.write_all(&encoded).await?;
    writer.flush().await?;
    Ok(())
}

/// Builds the `SET_ACTIVITY` JSON payload matching `src/main/integrations/discord.ts`.
pub fn build_set_activity_payload(pid: u32, nonce: &str, data: &DiscordActivityData) -> Value {
    let details = if data.title.is_empty() {
        "Unknown track".to_string()
    } else {
        data.title.clone()
    };
    let state = if data.artist.is_empty() {
        String::new()
    } else {
        format!("by {}", data.artist)
    };
    let mut activity = serde_json::Map::new();
    activity.insert("details".into(), json!(details));
    activity.insert("state".into(), json!(state));
    activity.insert("instance".into(), json!(false));

    if let Some(album) = data
        .album
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        activity.insert("assets".into(), json!({ "large_text": album }));
    }
    if data.playing
        && let Some(start_ms) = data.start_time_ms
        && start_ms > 0
    {
        let mut ts = serde_json::Map::new();
        ts.insert("start".into(), json!(start_ms / 1000));
        if let Some(end_ms) = data.end_time_ms
            && end_ms > start_ms
        {
            ts.insert("end".into(), json!(end_ms / 1000));
        }
        activity.insert("timestamps".into(), Value::Object(ts));
        // ActivityType.Listening = 2
        activity.insert("type".into(), json!(2));
    }

    json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": pid,
            "activity": Value::Object(activity)
        },
        "nonce": nonce
    })
}

/// Builds a `SET_ACTIVITY` payload with `activity: null` to clear the current presence.
pub fn build_clear_activity_payload(pid: u32, nonce: &str) -> Value {
    json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": pid
        },
        "nonce": nonce
    })
}

/// Returns candidate Windows Discord IPC named pipe paths `\\?\pipe\discord-ipc-0..9`.
#[cfg(windows)]
pub fn discord_ipc_pipe_paths() -> Vec<String> {
    (0..10)
        .map(|idx| format!(r"\\?\pipe\discord-ipc-{idx}"))
        .collect()
}

#[cfg(unix)]
pub fn discord_ipc_pipe_paths() -> Vec<String> {
    let root = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    [root.clone(), root.join("app/com.discordapp.Discord"), root.join("snap.discord")]
        .into_iter()
        .flat_map(|dir| (0..10).map(move |i| dir.join(format!("discord-ipc-{i}"))))
        .filter_map(|path| path.into_os_string().into_string().ok())
        .collect()
}

/// Active connection handle to a single Discord IPC named pipe.
pub struct DiscordPipeSession {
    writer: WriteHalf<NamedPipeClient>,
    reader: Option<ReadHalf<NamedPipeClient>>,
    client_id: String,
    nonce_seq: AtomicU64,
}

impl DiscordPipeSession {
    /// Connects to the first responsive pipe in `candidates` (defaults to `discord-ipc-0..9`)
    /// and completes the `op=0` Discord IPC handshake.
    pub async fn connect_any(client_id: &str, candidates: &[String]) -> Win32Result<Self> {
        let mut last_err = None;
        for pipe_path in candidates {
            match Self::connect_pipe(client_id, pipe_path).await {
                Ok(sess) => return Ok(sess),
                Err(e) => last_err = Some(e),
            }
        }
        Err(last_err.unwrap_or_else(|| {
            Win32Error::Message(
                active_locale()
                    .l(
                        "Discord 未运行或 IPC 不可用",
                        "Discord is not running or IPC is unavailable",
                    )
                    .into(),
            )
        }))
    }

    pub async fn connect_pipe(client_id: &str, pipe_path: &str) -> Win32Result<Self> {
        #[cfg(unix)]
        let mut client = NamedPipeClient::connect(pipe_path).await?;
        #[cfg(windows)]
        const ERROR_PIPE_BUSY: i32 = 231;
        #[cfg(windows)]
        let mut client = loop {
            match ClientOptions::new().open(pipe_path) {
                Ok(c) => break c,
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                Err(e) => return Err(Win32Error::Io(e)),
            }
        };
        Self::handshake_pipe(&mut client, client_id).await?;
        let (reader, writer) = tokio::io::split(client);
        Ok(Self {
            writer,
            reader: Some(reader),
            client_id: client_id.to_string(),
            nonce_seq: AtomicU64::new(1),
        })
    }

    fn take_reader(&mut self) -> Option<ReadHalf<NamedPipeClient>> {
        self.reader.take()
    }

    fn next_nonce(&self) -> String {
        let seq = self.nonce_seq.fetch_add(1, Ordering::Relaxed);
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        format!("te-{ms}-{seq}")
    }

    async fn handshake_pipe(client: &mut NamedPipeClient, client_id: &str) -> Win32Result<()> {
        let hello = json!({
            "v": 1,
            "client_id": client_id
        });
        write_discord_frame(client, DiscordOpcode::Handshake, &hello).await?;
        let (op, frame) = tokio::time::timeout(Duration::from_secs(5), read_discord_frame(client))
            .await
            .map_err(|_| Win32Error::Timeout("Discord IPC handshake timed out".into()))??;
        if op == DiscordOpcode::Close {
            return Err(Win32Error::Message(format!(
                "Discord IPC closed during handshake: {frame}"
            )));
        }
        Ok(())
    }

    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    pub async fn set_activity(&mut self, data: &DiscordActivityData) -> Win32Result<()> {
        let nonce = self.next_nonce();
        let payload = build_set_activity_payload(std::process::id(), &nonce, data);
        write_discord_frame(&mut self.writer, DiscordOpcode::Frame, &payload).await?;
        Ok(())
    }

    pub async fn clear_activity(&mut self) -> Win32Result<()> {
        let nonce = self.next_nonce();
        let payload = build_clear_activity_payload(std::process::id(), &nonce);
        write_discord_frame(&mut self.writer, DiscordOpcode::Frame, &payload).await?;
        Ok(())
    }
}

struct DiscordClientInner {
    enabled: bool,
    connected: bool,
    last_error: Option<String>,
    last_activity: Option<DiscordActivityData>,
    session: Option<DiscordPipeSession>,
    session_id: u64,
    reader_abort: Option<tokio::task::AbortHandle>,
    reconnect_at: Option<tokio::time::Instant>,
}

struct DiscordClientShared {
    client_id: String,
    candidates: Vec<String>,
    reconnect_after_disconnect: Duration,
    reconnect_after_failure: Duration,
    inner: Mutex<DiscordClientInner>,
    connect_lock: AsyncMutex<()>,
    io_lock: AsyncMutex<()>,
    notify: Arc<Notify>,
    supervisor_started: AtomicBool,
}

impl Drop for DiscordClientShared {
    fn drop(&mut self) {
        if let Some(abort) = self.inner.lock().reader_abort.take() {
            abort.abort();
        }
        self.notify.notify_waiters();
    }
}

impl DiscordClientShared {
    fn spawn_supervisor_if_needed(self: &Arc<Self>, handle: &tokio::runtime::Handle) {
        if self.supervisor_started.swap(true, Ordering::AcqRel) {
            return;
        }
        let weak = Arc::downgrade(self);
        let loop_handle = handle.clone();
        handle.spawn(async move {
            loop {
                let Some(shared) = weak.upgrade() else {
                    break;
                };
                let (enabled, connected, reconnect_at, notify) = {
                    let g = shared.inner.lock();
                    (g.enabled, g.connected, g.reconnect_at, Arc::clone(&shared.notify))
                };
                if !enabled || connected {
                    let notified = notify.notified();
                    tokio::pin!(notified);
                    notified.as_mut().enable();
                    drop(shared);
                    notified.await;
                    continue;
                }
                if let Some(deadline) = reconnect_at {
                    let now = tokio::time::Instant::now();
                    if deadline > now {
                        let notified = notify.notified();
                        tokio::pin!(notified);
                        notified.as_mut().enable();
                        drop(shared);
                        tokio::select! {
                            _ = tokio::time::sleep_until(deadline) => {},
                            _ = &mut notified => continue,
                        }
                    } else {
                        drop(shared);
                    }
                    if let Some(shared) = weak.upgrade() {
                        let _ = shared.connect_with_handle(Some(&loop_handle)).await;
                    }
                } else {
                    let notified = notify.notified();
                    tokio::pin!(notified);
                    notified.as_mut().enable();
                    drop(shared);
                    notified.await;
                }
            }
        });
    }

    fn spawn_pipe_reader(
        self: &Arc<Self>,
        handle: &tokio::runtime::Handle,
        mut reader: ReadHalf<NamedPipeClient>,
        session_id: u64,
    ) -> tokio::task::AbortHandle {
        let weak = Arc::downgrade(self);
        let join = handle.spawn(async move {
            loop {
                match read_discord_frame(&mut reader).await {
                    Ok((DiscordOpcode::Close, _)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            if let Some(shared) = weak.upgrade() {
                let mut wake = false;
                {
                    let mut g = shared.inner.lock();
                    if g.enabled && g.session_id == session_id {
                        g.session_id = g.session_id.wrapping_add(1);
                        g.connected = false;
                        g.session = None;
                        g.reader_abort = None;
                        g.last_error = Some(
                            active_locale()
                                .l(
                                    "Discord 连接已断开，将自动重试",
                                    "Discord connection lost; retrying automatically",
                                )
                                .into(),
                        );
                        g.reconnect_at =
                            Some(tokio::time::Instant::now() + shared.reconnect_after_disconnect);
                        wake = true;
                    }
                }
                if wake {
                    shared.notify.notify_one();
                }
            }
        });
        join.abort_handle()
    }

    async fn connect_with_handle(
        self: &Arc<Self>,
        handle: Option<&tokio::runtime::Handle>,
    ) -> Win32Result<()> {
        let _connect_guard = self.connect_lock.lock().await;
        let already = {
            let mut g = self.inner.lock();
            if !g.enabled {
                return Ok(());
            }
            g.reconnect_at = None;
            g.connected && g.session.is_some()
        };
        if already {
            return Ok(());
        }
        match DiscordPipeSession::connect_any(&self.client_id, &self.candidates).await {
            Ok(mut sess) => {
                let _io_guard = self.io_lock.lock().await;
                let cached = {
                    let g = self.inner.lock();
                    if !g.enabled {
                        return Ok(());
                    }
                    g.last_activity.clone()
                };
                if let Some(ref act) = cached
                    && let Err(e) = sess.set_activity(act).await
                {
                    let mut g = self.inner.lock();
                    g.connected = false;
                    g.session = None;
                    g.reader_abort = None;
                    g.last_error = Some(e.to_string());
                    if g.enabled {
                        g.reconnect_at =
                            Some(tokio::time::Instant::now() + self.reconnect_after_failure);
                        self.notify.notify_one();
                    }
                    return Err(e);
                }

                let reader = sess.take_reader();
                let mut session = Some(sess);
                let still_enabled = {
                    let mut g = self.inner.lock();
                    if !g.enabled {
                        false
                    } else {
                        g.session_id = g.session_id.wrapping_add(1);
                        let sid = g.session_id;
                        if let Some(prev_abort) = g.reader_abort.take() {
                            prev_abort.abort();
                        }
                        let current_handle =
                            handle.cloned().or_else(|| tokio::runtime::Handle::try_current().ok());
                        if let (Some(r), Some(rt)) = (reader, current_handle) {
                            g.reader_abort = Some(self.spawn_pipe_reader(&rt, r, sid));
                        }
                        g.connected = true;
                        g.last_error = None;
                        g.reconnect_at = None;
                        g.session = session.take();
                        true
                    }
                };
                if !still_enabled {
                    if cached.is_some()
                        && let Some(mut s) = session
                    {
                        let _ = s.clear_activity().await;
                    }
                    return Ok(());
                }
                Ok(())
            }
            Err(err) => {
                let mut g = self.inner.lock();
                g.connected = false;
                g.session = None;
                g.reader_abort = None;
                g.last_error = Some(err.to_string());
                if g.enabled {
                    g.reconnect_at =
                        Some(tokio::time::Instant::now() + self.reconnect_after_failure);
                    self.notify.notify_one();
                }
                Err(err)
            }
        }
    }
}

/// Stateful Discord Rich Presence client retaining cached activity and connection status across
/// reconnect cycles.
#[derive(Clone)]
pub struct DiscordRpcClient {
    shared: Arc<DiscordClientShared>,
}

impl DiscordRpcClient {
    pub fn new(client_id: impl Into<String>) -> Self {
        Self::with_pipe_candidates(client_id, discord_ipc_pipe_paths())
    }

    pub fn with_default_client() -> Self {
        Self::new(DISCORD_CLIENT_ID)
    }

    pub fn with_pipe_candidates(client_id: impl Into<String>, candidates: Vec<String>) -> Self {
        Self {
            shared: Arc::new(DiscordClientShared {
                client_id: client_id.into(),
                candidates,
                reconnect_after_disconnect: Duration::from_millis(
                    DISCORD_RECONNECT_AFTER_DISCONNECT_MS,
                ),
                reconnect_after_failure: Duration::from_millis(DISCORD_RECONNECT_AFTER_FAILURE_MS),
                inner: Mutex::new(DiscordClientInner {
                    enabled: false,
                    connected: false,
                    last_error: None,
                    last_activity: None,
                    session: None,
                    session_id: 0,
                    reader_abort: None,
                    reconnect_at: None,
                }),
                connect_lock: AsyncMutex::new(()),
                io_lock: AsyncMutex::new(()),
                notify: Arc::new(Notify::new()),
                supervisor_started: AtomicBool::new(false),
            }),
        }
    }

    /// Overrides the disconnect/failure reconnect delays (primarily for deterministic testing).
    pub fn with_reconnect_delays(
        self,
        after_disconnect: Duration,
        after_failure: Duration,
    ) -> Self {
        Self {
            shared: Arc::new(DiscordClientShared {
                client_id: self.shared.client_id.clone(),
                candidates: self.shared.candidates.clone(),
                reconnect_after_disconnect: after_disconnect,
                reconnect_after_failure: after_failure,
                inner: Mutex::new(DiscordClientInner {
                    enabled: false,
                    connected: false,
                    last_error: None,
                    last_activity: None,
                    session: None,
                    session_id: 0,
                    reader_abort: None,
                    reconnect_at: None,
                }),
                connect_lock: AsyncMutex::new(()),
                io_lock: AsyncMutex::new(()),
                notify: Arc::new(Notify::new()),
                supervisor_started: AtomicBool::new(false),
            }),
        }
    }

    /// Starts the background reconnect supervisor on `handle` (idempotent).
    pub fn spawn_supervisor(&self, handle: &tokio::runtime::Handle) {
        self.shared.spawn_supervisor_if_needed(handle);
    }

    pub fn status(&self) -> DiscordRpcStatus {
        let g = self.shared.inner.lock();
        DiscordRpcStatus {
            enabled: g.enabled,
            connected: g.connected,
            last_error: g.last_error.clone(),
        }
    }

    pub async fn set_enabled(&self, enabled: bool) -> Win32Result<()> {
        if !enabled {
            self.disconnect().await;
            return Ok(());
        }
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            self.shared.spawn_supervisor_if_needed(&handle);
        }
        {
            let mut g = self.shared.inner.lock();
            g.enabled = true;
            g.reconnect_at = None;
        }
        self.shared.notify.notify_one();
        self.connect().await
    }

    pub async fn connect(&self) -> Win32Result<()> {
        let handle = tokio::runtime::Handle::try_current().ok();
        if let Some(ref rt) = handle {
            self.shared.spawn_supervisor_if_needed(rt);
        }
        {
            self.shared.inner.lock().enabled = true;
        }
        self.shared.connect_with_handle(handle.as_ref()).await
    }

    pub async fn update_activity(&self, data: DiscordActivityData) -> Win32Result<()> {
        let _io_guard = self.shared.io_lock.lock().await;
        let (sid, session) = {
            let mut g = self.shared.inner.lock();
            g.last_activity = Some(data.clone());
            if !g.enabled || !g.connected {
                return Ok(());
            }
            (g.session_id, g.session.take())
        };
        let Some(mut sess) = session else {
            return Ok(());
        };
        match sess.set_activity(&data).await {
            Ok(()) => {
                enum PostWriteAction {
                    Restore,
                    ReplaySet(DiscordActivityData),
                    ReplayClear,
                    Disabled,
                }
                let action = {
                    let g = self.shared.inner.lock();
                    if g.enabled && g.connected && g.session_id == sid {
                        match &g.last_activity {
                            Some(latest) if latest != &data => {
                                PostWriteAction::ReplaySet(latest.clone())
                            }
                            None => PostWriteAction::ReplayClear,
                            Some(_) => PostWriteAction::Restore,
                        }
                    } else {
                        PostWriteAction::Disabled
                    }
                };
                match action {
                    PostWriteAction::Restore => {
                        let mut session = Some(sess);
                        let should_clear = {
                            let mut g = self.shared.inner.lock();
                            if g.enabled && g.connected && g.session_id == sid {
                                g.session = session.take();
                                false
                            } else {
                                true
                            }
                        };
                        if should_clear
                            && let Some(mut s) = session
                        {
                            let _ = s.clear_activity().await;
                        }
                        Ok(())
                    }
                    PostWriteAction::Disabled => {
                        let _ = sess.clear_activity().await;
                        Ok(())
                    }
                    PostWriteAction::ReplaySet(latest) => {
                        let res = sess.set_activity(&latest).await;
                        if res.is_ok() {
                            let mut session = Some(sess);
                            let should_clear = {
                                let mut g = self.shared.inner.lock();
                                if g.enabled && g.connected && g.session_id == sid {
                                    g.session = session.take();
                                    false
                                } else {
                                    true
                                }
                            };
                            if should_clear
                                && let Some(mut s) = session
                            {
                                let _ = s.clear_activity().await;
                            }
                            return Ok(());
                        }
                        let mut g = self.shared.inner.lock();
                        if g.session_id == sid {
                            g.connected = false;
                            if let Some(abort) = g.reader_abort.take() {
                                abort.abort();
                            }
                            g.last_error = res.as_ref().err().map(|e| {
                                if active_locale().is_en() {
                                    format!("Discord connection lost; retrying automatically: {e}")
                                } else {
                                    format!("Discord 连接已断开，将自动重试: {e}")
                                }
                            });
                            if g.enabled {
                                g.reconnect_at = Some(
                                    tokio::time::Instant::now()
                                        + self.shared.reconnect_after_disconnect,
                                );
                                self.shared.notify.notify_one();
                            }
                        }
                        res
                    }
                    PostWriteAction::ReplayClear => {
                        let res = sess.clear_activity().await;
                        if res.is_ok() {
                            let mut g = self.shared.inner.lock();
                            if g.enabled && g.connected && g.session_id == sid {
                                g.session = Some(sess);
                            }
                            return Ok(());
                        }
                        let mut g = self.shared.inner.lock();
                        if g.session_id == sid {
                            g.connected = false;
                            if let Some(abort) = g.reader_abort.take() {
                                abort.abort();
                            }
                            g.last_error = res.as_ref().err().map(|e| {
                                if active_locale().is_en() {
                                    format!("Discord connection lost; retrying automatically: {e}")
                                } else {
                                    format!("Discord 连接已断开，将自动重试: {e}")
                                }
                            });
                            if g.enabled {
                                g.reconnect_at = Some(
                                    tokio::time::Instant::now()
                                        + self.shared.reconnect_after_disconnect,
                                );
                                self.shared.notify.notify_one();
                            }
                        }
                        res
                    }
                }
            }
            Err(err) => {
                let mut g = self.shared.inner.lock();
                if g.session_id == sid {
                    g.connected = false;
                    if let Some(abort) = g.reader_abort.take() {
                        abort.abort();
                    }
                    g.last_error = Some(if active_locale().is_en() {
                        format!("Discord connection lost; retrying automatically: {err}")
                    } else {
                        format!("Discord 连接已断开，将自动重试: {err}")
                    });
                    if g.enabled {
                        g.reconnect_at =
                            Some(tokio::time::Instant::now() + self.shared.reconnect_after_disconnect);
                        self.shared.notify.notify_one();
                    }
                }
                Err(err)
            }
        }
    }

    pub async fn clear_activity(&self) -> Win32Result<()> {
        let _io_guard = self.shared.io_lock.lock().await;
        let (sid, session) = {
            let mut g = self.shared.inner.lock();
            g.last_activity = None;
            if !g.enabled || !g.connected {
                return Ok(());
            }
            (g.session_id, g.session.take())
        };
        if let Some(mut sess) = session {
            let res = sess.clear_activity().await;
            if res.is_ok() {
                enum PostClearAction {
                    Restore,
                    ReplaySet(DiscordActivityData),
                    Disabled,
                }
                let action = {
                    let g = self.shared.inner.lock();
                    if g.enabled && g.connected && g.session_id == sid {
                        if let Some(latest) = g.last_activity.clone() {
                            PostClearAction::ReplaySet(latest)
                        } else {
                            PostClearAction::Restore
                        }
                    } else {
                        PostClearAction::Disabled
                    }
                };
                match action {
                    PostClearAction::Restore => {
                        let mut g = self.shared.inner.lock();
                        if g.enabled && g.connected && g.session_id == sid {
                            g.session = Some(sess);
                        }
                    }
                    PostClearAction::Disabled => {}
                    PostClearAction::ReplaySet(latest) => {
                        let replay_res = sess.set_activity(&latest).await;
                        if replay_res.is_ok() {
                            let mut session = Some(sess);
                            let should_clear = {
                                let mut g = self.shared.inner.lock();
                                if g.enabled && g.connected && g.session_id == sid {
                                    g.session = session.take();
                                    false
                                } else {
                                    true
                                }
                            };
                            if should_clear
                                && let Some(mut s) = session
                            {
                                let _ = s.clear_activity().await;
                            }
                            return Ok(());
                        }
                        let mut g = self.shared.inner.lock();
                        if g.session_id == sid {
                            g.connected = false;
                            if let Some(abort) = g.reader_abort.take() {
                                abort.abort();
                            }
                            g.last_error = replay_res.as_ref().err().map(|e| e.to_string());
                            if g.enabled {
                                g.reconnect_at = Some(
                                    tokio::time::Instant::now()
                                        + self.shared.reconnect_after_disconnect,
                                );
                                self.shared.notify.notify_one();
                            }
                        }
                        return replay_res;
                    }
                }
            } else {
                let mut g = self.shared.inner.lock();
                if g.session_id == sid {
                    g.connected = false;
                    if let Some(abort) = g.reader_abort.take() {
                        abort.abort();
                    }
                    g.last_error = res.as_ref().err().map(|e| e.to_string());
                    if g.enabled {
                        g.reconnect_at =
                            Some(tokio::time::Instant::now() + self.shared.reconnect_after_disconnect);
                        self.shared.notify.notify_one();
                    }
                }
            }
            return res;
        }
        Ok(())
    }

    pub async fn disconnect(&self) {
        let (mut sess, mut abort) = {
            let mut g = self.shared.inner.lock();
            g.enabled = false;
            g.connected = false;
            g.last_error = None;
            g.reconnect_at = None;
            g.session_id = g.session_id.wrapping_add(1);
            (g.session.take(), g.reader_abort.take())
        };
        let _io_guard = self.shared.io_lock.lock().await;
        {
            let mut g = self.shared.inner.lock();
            if sess.is_none() {
                sess = g.session.take();
            }
            if abort.is_none() {
                abort = g.reader_abort.take();
            }
        }
        if let Some(ref mut s) = sess {
            let _ = s.clear_activity().await;
        }
        if let Some(handle) = abort {
            handle.abort();
        }
        self.shared.notify.notify_one();
    }
}

#[cfg(all(windows, test))]
mod tests {
    use super::*;
    use tokio::net::windows::named_pipe::ServerOptions;

    #[test]
    fn encodes_frame_and_builds_listening_activity_json() {
        let act = DiscordActivityData {
            title: "Starlight".into(),
            artist: "Muse".into(),
            album: Some("Black Holes".into()),
            playing: true,
            start_time_ms: Some(1_700_000_000_000),
            end_time_ms: Some(1_700_000_240_000),
        };
        let payload = build_set_activity_payload(42, "n-1", &act);
        assert_eq!(payload["cmd"], "SET_ACTIVITY");
        assert_eq!(payload["args"]["activity"]["type"], 2);
        assert_eq!(payload["args"]["activity"]["details"], "Starlight");
        assert_eq!(payload["args"]["activity"]["state"], "by Muse");
        assert_eq!(
            payload["args"]["activity"]["assets"]["large_text"],
            "Black Holes"
        );
        assert_eq!(
            payload["args"]["activity"]["timestamps"]["start"],
            1_700_000_000
        );
        assert_eq!(
            payload["args"]["activity"]["timestamps"]["end"],
            1_700_000_240
        );

        let bytes = encode_discord_frame(DiscordOpcode::Frame, &payload).expect("encode frame");
        assert_eq!(u32::from_le_bytes(bytes[0..4].try_into().unwrap()), 1);
        let len = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
        assert_eq!(len + 8, bytes.len());
    }

    #[tokio::test]
    async fn connects_handshakes_and_exchanges_frames_over_real_windows_named_pipe() {
        let pipe_name = format!(
            r"\\.\pipe\twilight-discord-ipc-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let mut server = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&pipe_name)
            .expect("create mock discord named pipe");

        let server_task = tokio::spawn(async move {
            server.connect().await.expect("pipe connect");
            let (op0, hello) = read_discord_frame(&mut server)
                .await
                .expect("read handshake");
            assert_eq!(op0, DiscordOpcode::Handshake);
            assert_eq!(hello["v"], 1);
            assert_eq!(hello["client_id"], DISCORD_CLIENT_ID);

            write_discord_frame(
                &mut server,
                DiscordOpcode::Frame,
                &json!({ "cmd": "DISPATCH", "evt": "READY" }),
            )
            .await
            .expect("write READY");

            let (op1, act_frame) = read_discord_frame(&mut server)
                .await
                .expect("read SET_ACTIVITY");
            assert_eq!(op1, DiscordOpcode::Frame);
            assert_eq!(act_frame["cmd"], "SET_ACTIVITY");
            assert_eq!(act_frame["args"]["activity"]["details"], "Clair de Lune");
            assert_eq!(act_frame["args"]["activity"]["type"], 2);

            let (op2, clear_frame) = read_discord_frame(&mut server)
                .await
                .expect("read CLEAR_ACTIVITY");
            assert_eq!(op2, DiscordOpcode::Frame);
            assert_eq!(clear_frame["cmd"], "SET_ACTIVITY");
            assert!(clear_frame["args"].get("activity").is_none());
        });

        let client = DiscordRpcClient::with_pipe_candidates(DISCORD_CLIENT_ID, vec![pipe_name]);
        client.set_enabled(true).await.expect("client connect");
        assert!(client.status().connected);

        client
            .update_activity(DiscordActivityData {
                title: "Clair de Lune".into(),
                artist: "Debussy".into(),
                album: Some("Suite bergamasque".into()),
                playing: true,
                start_time_ms: Some(1_700_000_000_000),
                end_time_ms: Some(1_700_000_300_000),
            })
            .await
            .expect("update_activity");

        client.disconnect().await;
        assert!(!client.status().connected);
        server_task.await.expect("server task finished cleanly");
    }

    #[tokio::test]
    async fn supervisor_detects_disconnect_reconnects_and_replays_cached_activity() {
        let pipe_name = format!(
            r"\\.\pipe\twilight-discord-reconnect-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let mut srv1 = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&pipe_name)
            .expect("create pipe 1");
        let pipe_name_srv = pipe_name.clone();
        let server_task = tokio::spawn(async move {
            // Session 1: accept, handshake, read initial activity, then drop pipe unexpectedly.
            {
                srv1.connect().await.expect("connect 1");
                let _ = read_discord_frame(&mut srv1).await.expect("handshake 1");
                write_discord_frame(
                    &mut srv1,
                    DiscordOpcode::Frame,
                    &json!({ "cmd": "DISPATCH", "evt": "READY" }),
                )
                .await
                .expect("ready 1");
                let _ = read_discord_frame(&mut srv1).await.expect("activity 1");
            }
            drop(srv1);
            // Wait briefly before binding Session 2 so client sees disconnect and schedules retry.
            tokio::time::sleep(Duration::from_millis(40)).await;
            let mut srv2 = ServerOptions::new()
                .first_pipe_instance(true)
                .create(&pipe_name_srv)
                .expect("create pipe 2");
            srv2.connect().await.expect("connect 2");
            let _ = read_discord_frame(&mut srv2).await.expect("handshake 2");
            write_discord_frame(
                &mut srv2,
                DiscordOpcode::Frame,
                &json!({ "cmd": "DISPATCH", "evt": "READY" }),
            )
            .await
            .expect("ready 2");
            let (op, replayed) = read_discord_frame(&mut srv2)
                .await
                .expect("replayed activity");
            assert_eq!(op, DiscordOpcode::Frame);
            assert_eq!(replayed["args"]["activity"]["details"], "Moonlight");
        });

        let client = DiscordRpcClient::with_pipe_candidates(DISCORD_CLIENT_ID, vec![pipe_name])
            .with_reconnect_delays(Duration::from_millis(80), Duration::from_millis(80));
        assert_eq!(DISCORD_RECONNECT_AFTER_DISCONNECT_MS, 15_000);
        assert_eq!(DISCORD_RECONNECT_AFTER_FAILURE_MS, 30_000);

        client.set_enabled(true).await.expect("initial connect");
        client
            .update_activity(DiscordActivityData {
                title: "Moonlight".into(),
                artist: "Beethoven".into(),
                album: None,
                playing: true,
                start_time_ms: Some(1_700_000_000_000),
                end_time_ms: None,
            })
            .await
            .expect("initial activity");

        // Wait for disconnect detection + supervisor reconnect + activity replay.
        server_task.await.expect("server reconnect scenario");
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while !client.status().connected && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(client.status().connected);
        assert!(client.status().last_error.is_none());
        client.disconnect().await;
    }

    #[tokio::test]
    async fn concurrent_update_and_clear_activity_delivers_all_frames_without_dropping() {
        let pipe_name = format!(
            r"\\.\pipe\twilight-discord-concurrent-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let mut server = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&pipe_name)
            .expect("create mock pipe");

        let server_task = tokio::spawn(async move {
            server.connect().await.expect("connect");
            let _ = read_discord_frame(&mut server).await.expect("handshake");
            write_discord_frame(
                &mut server,
                DiscordOpcode::Frame,
                &json!({ "cmd": "DISPATCH", "evt": "READY" }),
            )
            .await
            .expect("ready");

            let mut received = Vec::new();
            for _ in 0..3 {
                let (op, frame) = read_discord_frame(&mut server)
                    .await
                    .expect("read concurrent frame");
                assert_eq!(op, DiscordOpcode::Frame);
                if let Some(details) = frame["args"]["activity"]["details"].as_str() {
                    received.push(details.to_string());
                } else {
                    received.push("<CLEAR>".to_string());
                }
            }
            // Final disconnect clear
            let _ = read_discord_frame(&mut server).await;
            received
        });

        let client = DiscordRpcClient::with_pipe_candidates(DISCORD_CLIENT_ID, vec![pipe_name]);
        client.set_enabled(true).await.expect("connect");

        let act_a = DiscordActivityData {
            title: "Track A".into(),
            artist: "Artist".into(),
            album: None,
            playing: true,
            start_time_ms: Some(1_700_000_000_000),
            end_time_ms: None,
        };
        let act_b = DiscordActivityData {
            title: "Track B".into(),
            artist: "Artist".into(),
            album: None,
            playing: true,
            start_time_ms: Some(1_700_000_010_000),
            end_time_ms: None,
        };

        let (ra, rb, rc) = tokio::join!(
            client.update_activity(act_a),
            client.update_activity(act_b),
            client.clear_activity()
        );
        ra.expect("update A");
        rb.expect("update B");
        rc.expect("clear");

        client.disconnect().await;
        let received = server_task.await.expect("server finished");
        assert_eq!(
            received,
            vec!["Track A", "Track B", "<CLEAR>"],
            "all concurrent frames including final clear_activity must be delivered"
        );
    }

    #[tokio::test]
    async fn concurrent_update_activity_and_disconnect_never_retains_session_while_disabled() {
        let pipe_name = format!(
            r"\\.\pipe\twilight-discord-disconnect-race-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let mut server = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&pipe_name)
            .expect("create mock pipe");

        let server_task = tokio::spawn(async move {
            server.connect().await.expect("connect");
            let _ = read_discord_frame(&mut server).await.expect("handshake");
            write_discord_frame(
                &mut server,
                DiscordOpcode::Frame,
                &json!({ "cmd": "DISPATCH", "evt": "READY" }),
            )
            .await
            .expect("ready");
            while read_discord_frame(&mut server).await.is_ok() {}
        });

        let client = DiscordRpcClient::with_pipe_candidates(DISCORD_CLIENT_ID, vec![pipe_name]);
        client.set_enabled(true).await.expect("connect");

        let act = DiscordActivityData {
            title: "Race Track".into(),
            artist: "Artist".into(),
            album: None,
            playing: true,
            start_time_ms: Some(1_700_000_000_000),
            end_time_ms: None,
        };

        let (update_res, _) = tokio::join!(client.update_activity(act), client.disconnect());
        assert!(update_res.is_ok());

        let status = client.status();
        assert!(!status.enabled);
        assert!(!status.connected);
        assert!(
            client.shared.inner.lock().session.is_none(),
            "session must never be restored after disconnect()"
        );
        drop(client);
        let _ = server_task.await;
    }
}
