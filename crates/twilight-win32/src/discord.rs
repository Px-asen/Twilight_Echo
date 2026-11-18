//! Discord Rich Presence IPC client (`\\?\pipe\discord-ipc-0..9`).
//!
//! Implements the binary Discord IPC framing protocol `[u32_le opcode][u32_le len][json]` with
//! `ActivityType::Listening` (`type = 2`), album/artist/timestamps metadata, non-blocking clear/update
//! state, and `15s` (disconnect) / `30s` (connect failure) reconnect backoff constants matching
//! `src/main/integrations/discord.ts`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::windows::named_pipe::ClientOptions;

use crate::error::{Win32Error, Win32Result};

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
pub fn discord_ipc_pipe_paths() -> Vec<String> {
    (0..10)
        .map(|idx| format!(r"\\?\pipe\discord-ipc-{idx}"))
        .collect()
}

/// Active connection handle to a single Discord IPC named pipe.
pub struct DiscordPipeSession {
    pipe: tokio::net::windows::named_pipe::NamedPipeClient,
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
        Err(last_err.unwrap_or_else(|| Win32Error::Message("Discord 未运行或 IPC 不可用".into())))
    }

    pub async fn connect_pipe(client_id: &str, pipe_path: &str) -> Win32Result<Self> {
        const ERROR_PIPE_BUSY: i32 = 231;
        let client = loop {
            match ClientOptions::new().open(pipe_path) {
                Ok(c) => break c,
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                Err(e) => return Err(Win32Error::Io(e)),
            }
        };
        let mut session = Self {
            pipe: client,
            client_id: client_id.to_string(),
            nonce_seq: AtomicU64::new(1),
        };
        session.handshake().await?;
        Ok(session)
    }

    fn next_nonce(&self) -> String {
        let seq = self.nonce_seq.fetch_add(1, Ordering::Relaxed);
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        format!("te-{ms}-{seq}")
    }

    async fn handshake(&mut self) -> Win32Result<()> {
        let hello = json!({
            "v": 1,
            "client_id": self.client_id
        });
        write_discord_frame(&mut self.pipe, DiscordOpcode::Handshake, &hello).await?;
        let (op, frame) =
            tokio::time::timeout(Duration::from_secs(5), read_discord_frame(&mut self.pipe))
                .await
                .map_err(|_| Win32Error::Timeout("Discord IPC handshake timed out".into()))??;
        if op == DiscordOpcode::Close {
            return Err(Win32Error::Message(format!(
                "Discord IPC closed during handshake: {frame}"
            )));
        }
        Ok(())
    }

    pub async fn set_activity(&mut self, data: &DiscordActivityData) -> Win32Result<()> {
        let nonce = self.next_nonce();
        let payload = build_set_activity_payload(std::process::id(), &nonce, data);
        write_discord_frame(&mut self.pipe, DiscordOpcode::Frame, &payload).await?;
        Ok(())
    }

    pub async fn clear_activity(&mut self) -> Win32Result<()> {
        let nonce = self.next_nonce();
        let payload = build_clear_activity_payload(std::process::id(), &nonce);
        write_discord_frame(&mut self.pipe, DiscordOpcode::Frame, &payload).await?;
        Ok(())
    }
}

/// Stateful Discord Rich Presence client retaining cached activity and connection status across
/// reconnect cycles.
pub struct DiscordRpcClient {
    client_id: String,
    candidates: Vec<String>,
    inner: Arc<Mutex<DiscordClientInner>>,
}

struct DiscordClientInner {
    enabled: bool,
    connected: bool,
    last_error: Option<String>,
    last_activity: Option<DiscordActivityData>,
    session: Option<DiscordPipeSession>,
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
            client_id: client_id.into(),
            candidates,
            inner: Arc::new(Mutex::new(DiscordClientInner {
                enabled: false,
                connected: false,
                last_error: None,
                last_activity: None,
                session: None,
            })),
        }
    }

    pub fn status(&self) -> DiscordRpcStatus {
        let g = self.inner.lock();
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
        {
            self.inner.lock().enabled = true;
        }
        self.connect().await
    }

    pub async fn connect(&self) -> Win32Result<()> {
        let already = {
            let mut g = self.inner.lock();
            g.enabled = true;
            g.connected && g.session.is_some()
        };
        if already {
            return Ok(());
        }
        match DiscordPipeSession::connect_any(&self.client_id, &self.candidates).await {
            Ok(mut sess) => {
                let cached = self.inner.lock().last_activity.clone();
                if let Some(ref act) = cached
                    && let Err(e) = sess.set_activity(act).await
                {
                    let mut g = self.inner.lock();
                    g.connected = false;
                    g.session = None;
                    g.last_error = Some(e.to_string());
                    return Err(e);
                }
                let mut g = self.inner.lock();
                g.connected = true;
                g.last_error = None;
                g.session = Some(sess);
                Ok(())
            }
            Err(err) => {
                let mut g = self.inner.lock();
                g.connected = false;
                g.session = None;
                g.last_error = Some(err.to_string());
                Err(err)
            }
        }
    }

    pub async fn update_activity(&self, data: DiscordActivityData) -> Win32Result<()> {
        let mut session = {
            let mut g = self.inner.lock();
            g.last_activity = Some(data.clone());
            if !g.connected {
                return Ok(());
            }
            g.session.take()
        };
        let Some(ref mut sess) = session else {
            return Ok(());
        };
        match sess.set_activity(&data).await {
            Ok(()) => {
                self.inner.lock().session = session;
                Ok(())
            }
            Err(err) => {
                let mut g = self.inner.lock();
                g.connected = false;
                g.last_error = Some(format!("Discord 连接已断开，将自动重试: {err}"));
                Err(err)
            }
        }
    }

    pub async fn clear_activity(&self) -> Win32Result<()> {
        let mut session = {
            let mut g = self.inner.lock();
            g.last_activity = None;
            if !g.connected {
                return Ok(());
            }
            g.session.take()
        };
        if let Some(ref mut sess) = session {
            let res = sess.clear_activity().await;
            if res.is_ok() {
                self.inner.lock().session = session;
            } else {
                let mut g = self.inner.lock();
                g.connected = false;
                g.last_error = res.as_ref().err().map(|e| e.to_string());
            }
            return res;
        }
        Ok(())
    }

    pub async fn disconnect(&self) {
        let mut sess = {
            let mut g = self.inner.lock();
            g.enabled = false;
            g.connected = false;
            g.last_error = None;
            g.session.take()
        };
        if let Some(ref mut s) = sess {
            let _ = s.clear_activity().await;
        }
    }
}

#[cfg(test)]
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
}
