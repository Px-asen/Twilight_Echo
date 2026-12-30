//! Bounded framed IPC protocol between the parent `PluginManager` supervisor (`worker_host`)
//! and the isolated child process (`twilight-plugin-host`).

use crate::error::PluginError;
use crate::experience::ExperienceUiSchema;
use crate::runtime::host_api::PluginRuntimeRegistrations;
use crate::types::{
    OverlayNotification, TwilightDecoderRegistration, TwilightMediaProviderRegistration, TwilightPluginManifest,
    TwilightUiContribution,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Maximum framed payload size for control messages (`4 MiB`).
pub const MAX_CONTROL_FRAME_BYTES: usize = 4 * 1024 * 1024;
/// Maximum framed payload size for large responses/fetches (`64 MiB`).
pub const MAX_LARGE_FRAME_BYTES: usize = 64 * 1024 * 1024;

pub const FRAME_TAG_JSON: u8 = 1;

/// Writes a 4-byte LE length-prefixed JSON frame `[len: u32 LE][tag: u8][payload...]`.
pub async fn write_framed_json<W, T>(writer: &mut W, msg: &T, max_bytes: usize) -> io::Result<()>
where
    W: AsyncWrite + Unpin,
    T: Serialize,
{
    let payload = serde_json::to_vec(msg)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    let total_len = payload
        .len()
        .checked_add(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "IPC frame length overflow"))?;
    if total_len > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("IPC frame size {total_len} exceeds limit {max_bytes}"),
        ));
    }
    let len_u32 = u32::try_from(total_len)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "IPC frame size exceeds u32"))?;
    writer.write_all(&len_u32.to_le_bytes()).await?;
    writer.write_all(&[FRAME_TAG_JSON]).await?;
    writer.write_all(&payload).await?;
    writer.flush().await
}

/// Reads a bounded 4-byte LE length-prefixed JSON frame.
pub async fn read_framed_json<R, T>(reader: &mut R, max_bytes: usize) -> io::Result<T>
where
    R: AsyncRead + Unpin,
    T: for<'de> Deserialize<'de>,
{
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf).await?;
    let total_len = u32::from_le_bytes(len_buf) as usize;
    if total_len == 0 || total_len > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid IPC frame length {total_len} (max {max_bytes})"),
        ));
    }
    let mut buf = vec![0u8; total_len];
    reader.read_exact(&mut buf).await?;
    if buf[0] != FRAME_TAG_JSON {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unexpected IPC frame tag {}", buf[0]),
        ));
    }
    serde_json::from_slice(&buf[1..])
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WireErrorKind {
    InvalidInput,
    PermissionDenied,
    Security,
    NotFound,
    CircuitOpen,
    Aborted,
    Timeout,
    Network,
    Runtime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireError {
    pub kind: WireErrorKind,
    pub message: String,
}

impl WireError {
    pub fn from_plugin_error(err: &PluginError) -> Self {
        let kind = match err {
            PluginError::InvalidInput(_) => WireErrorKind::InvalidInput,
            PluginError::PermissionDenied(_) => WireErrorKind::PermissionDenied,
            PluginError::Security(_) => WireErrorKind::Security,
            PluginError::NotFound(_) => WireErrorKind::NotFound,
            PluginError::CircuitOpen(_) => WireErrorKind::CircuitOpen,
            PluginError::Aborted(_) => WireErrorKind::Aborted,
            PluginError::Timeout(_) => WireErrorKind::Timeout,
            PluginError::Network(_) => WireErrorKind::Network,
            PluginError::Runtime(_)
            | PluginError::Json(_)
            | PluginError::Io(_)
            | PluginError::Zip(_)
            | PluginError::Other(_) => WireErrorKind::Runtime,
        };
        let message = match err {
            PluginError::PermissionDenied(perm) => perm.clone(),
            _ => err.to_string(),
        };
        Self { kind, message }
    }

    pub fn into_plugin_error(self) -> PluginError {
        match self.kind {
            WireErrorKind::InvalidInput => PluginError::InvalidInput(self.message),
            WireErrorKind::PermissionDenied => PluginError::PermissionDenied(self.message),
            WireErrorKind::Security => PluginError::Security(self.message),
            WireErrorKind::NotFound => PluginError::NotFound(self.message),
            WireErrorKind::CircuitOpen => PluginError::CircuitOpen(self.message),
            WireErrorKind::Aborted => PluginError::Aborted(self.message),
            WireErrorKind::Timeout => PluginError::Timeout(self.message),
            WireErrorKind::Network => PluginError::Network(self.message),
            WireErrorKind::Runtime => PluginError::Runtime(self.message),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginRuntimeRegistrationsSnapshot {
    pub providers: BTreeMap<String, TwilightMediaProviderRegistration>,
    pub decoders: BTreeMap<String, TwilightDecoderRegistration>,
    pub provider_order: Vec<String>,
    pub commands: BTreeMap<String, Value>,
    pub ui_contributions: Vec<TwilightUiContribution>,
    pub overlay_visible: bool,
    pub overlay_config: Option<Value>,
    pub overlay_notifications: Vec<OverlayNotification>,
    pub experience_schemas: BTreeMap<String, ExperienceUiSchema>,
    pub experience_events: Vec<(String, Value)>,
    pub emitted_events: Vec<(String, Value)>,
}

impl From<&PluginRuntimeRegistrations> for PluginRuntimeRegistrationsSnapshot {
    fn from(r: &PluginRuntimeRegistrations) -> Self {
        Self {
            providers: r.providers.clone(),
            decoders: r.decoders.clone(),
            provider_order: r.provider_order.clone(),
            commands: r.commands.clone(),
            ui_contributions: r.ui_contributions.clone(),
            overlay_visible: r.overlay_visible,
            overlay_config: r.overlay_config.clone(),
            overlay_notifications: r.overlay_notifications.clone(),
            experience_schemas: r.experience_schemas.clone(),
            experience_events: r.experience_events.clone(),
            emitted_events: r.emitted_events.clone(),
        }
    }
}

impl PluginRuntimeRegistrationsSnapshot {
    pub fn into_registrations(self) -> PluginRuntimeRegistrations {
        PluginRuntimeRegistrations {
            providers: self.providers,
            decoders: self.decoders,
            provider_order: self.provider_order,
            commands: self.commands,
            ui_contributions: self.ui_contributions,
            overlay_visible: self.overlay_visible,
            overlay_config: self.overlay_config,
            overlay_notifications: self.overlay_notifications,
            experience_schemas: self.experience_schemas,
            experience_events: self.experience_events,
            emitted_events: self.emitted_events,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CancelRequestScope {
    Ncm,
    QqLogin,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerInitConfig {
    pub ephemeral: bool,
    pub manifest: TwilightPluginManifest,
    pub plugin_root: PathBuf,
    pub data_dir: PathBuf,
    pub log_path: Option<PathBuf>,
    pub allow_loopback_http: bool,
    pub official_ncm_login_available: bool,
    pub enable_qqmusic_official_login: bool,
    #[serde(default)]
    pub external_qishui_qr_backend: bool,
    pub memory_limit_bytes: usize,
    pub max_stack_size_bytes: usize,
    pub activation_timeout_ms: u64,
    pub rpc_timeout_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ParentToChild {
    Init(Box<WorkerInitConfig>),
    CallBridge {
        id: u64,
        bridge_fn: String,
        params: Value,
        timeout_ms: u64,
    },
    EvalJs {
        id: u64,
        source: String,
        timeout_ms: u64,
    },
    EmitHostEvent {
        event: String,
        payload: Value,
    },
    CancelRpc {
        id: u64,
    },
    WsEvent {
        ws_id: u64,
        kind: String,
        payload_json: String,
    },
    HostResponse {
        id: u64,
        result: std::result::Result<Value, WireError>,
    },
    Ping {
        id: u64,
    },
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChildToParent {
    Ready {
        pid: u32,
        registrations: PluginRuntimeRegistrationsSnapshot,
    },
    FatalStartup {
        error: String,
    },
    RpcResponse {
        id: u64,
        result: std::result::Result<Value, WireError>,
        registrations: Option<PluginRuntimeRegistrationsSnapshot>,
    },
    HostRequest {
        id: u64,
        op: ReverseHostOp,
    },
    CancelHostRequest {
        scope: CancelRequestScope,
        req_id: u32,
    },
    CancelHostFetch {
        fetch_id: u64,
    },
    RegistrationsChanged {
        registrations: PluginRuntimeRegistrationsSnapshot,
    },
    LogLine {
        line: String,
    },
    Pong {
        id: u64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReverseHostOp {
    HostService {
        method: String,
        args: Value,
    },
    SettingsCall {
        op: String,
        key: Option<String>,
        val_json: Option<String>,
    },
    NcmInvoke {
        route: String,
        params_json: String,
    },
    NcmRequest {
        req_id: u32,
        path_with_query: String,
        cookie: Option<String>,
    },
    NcmOfficialLogin {
        req_id: u32,
    },
    NcmCache {
        op: String,
        track_id: String,
        quality: String,
        url_str: String,
    },
    QishuiAuth {
        op: String,
        args_json: String,
    },
    QqMusicOfficialLogin {
        req_id: u32,
    },
    IssueOfficialAudio {
        raw: String,
        cookie: String,
        ua: String,
    },
    WallpaperOp {
        op: String,
        arg: Option<String>,
    },
    PlaylistBridge {
        op: String,
        path: String,
    },
    FilesystemRead {
        op: String,
        path: String,
        offset: Option<u64>,
        length: Option<usize>,
    },
    HttpBodyRead { fetch_id: u64 },
    HttpFetch {
        fetch_id: u64,
        #[serde(default)]
        stream_response: bool,
        url: String,
        method: String,
        headers_json: String,
        body_b64: Option<String>,
    },
    KugouExternalFetch {
        fetch_id: u64,
        url: String,
        method: String,
        headers_json: String,
        body: Option<String>,
    },
    WsConnect {
        ws_id: u64,
        url: String,
        headers_json: String,
    },
    WsSend {
        ws_id: u64,
        is_binary: bool,
        data_b64: String,
    },
    WsClose {
        ws_id: u64,
        code: Option<u16>,
        reason: Option<String>,
    },
}
